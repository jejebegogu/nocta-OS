#include "copy.h"
#include "archive.h"
#include "fs.h"
#include "i18n.h"
#include <QDir>
#include <QDirIterator>
#include <QFile>
#include <QFileInfo>
#include <QStorageInfo>
#include <cerrno>
#include <cstdio>
#include <cstring>
#include <fcntl.h>
#include <linux/fs.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <unistd.h>
#include <vector>

// ---- Ein Auftrag (läuft im Arbeits-Thread) ------------------------------------------------------

static dev_t deviceOf(const QString &p, bool follow) {
    struct stat st {};
    const QByteArray n = QFile::encodeName(p);
    return (follow ? ::stat(n, &st) : ::lstat(n, &st)) == 0 ? st.st_dev : 0;
}

qint64 CopyJob::bytesOf(const QString &path, const std::atomic<bool> &cancel) {
    const QFileInfo fi(path);
    if (fi.isSymLink()) return 0;
    if (!fi.isDir()) return fi.size();
    qint64 n = 0;
    QDirIterator it(path, QDir::Files | QDir::Hidden | QDir::System | QDir::NoSymLinks, QDirIterator::Subdirectories);
    while (it.hasNext() && !cancel) {
        it.next();
        n += it.fileInfo().size();
    }
    return n;
}

void CopyJob::fail(int err) {
    if (!error.isEmpty() || cancel) return;
    switch (err) {
    case ENOSPC:
    case EDQUOT: error = nocta::tr("Auf dem Ziel ist kein Platz mehr"); break;
    case EFBIG: error = nocta::tr("Die Datei ist zu groß für dieses Laufwerk (FAT32 fasst höchstens 4 GB je Datei)"); break;
    case EACCES:
    case EPERM: error = nocta::tr("Keine Berechtigung"); break;
    case EROFS: error = nocta::tr("Das Ziel ist schreibgeschützt"); break;
    case EIO:
    case ENODEV:
    case ENXIO: error = nocta::tr("Das Laufwerk antwortet nicht mehr"); break;
    default: error = QString::fromLocal8Bit(std::strerror(err));
    }
}

bool CopyJob::copyFile(const QString &from, const QString &to) {
    const QByteArray src = QFile::encodeName(from), dst = QFile::encodeName(to);
    // O_NONBLOCK: an einer Pipe nicht hängen bleiben
    const int in = ::open(src, O_RDONLY | O_CLOEXEC | O_NONBLOCK);
    if (in < 0) { fail(errno); return false; }
    struct stat st {};
    if (::fstat(in, &st) != 0 || !S_ISREG(st.st_mode)) {
        ::close(in);
        fail(EINVAL);
        return false;
    }
    const int out = ::open(dst, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0600);
    if (out < 0) { fail(errno); ::close(in); return false; }
    int err = 0;
    // Btrfs teilt die Daten beider Dateien, die Kopie ist sofort fertig
    if (::ioctl(out, FICLONE, in) == 0) {
        done += st.st_size;
    } else {
        constexpr qint64 kFlush = 32 << 20;
        std::vector<char> buf(1 << 20);
        qint64 written = 0, flushed = 0;
        while (!err && !cancel) {
            const ssize_t n = ::read(in, buf.data(), buf.size());
            if (n < 0 && errno == EINTR) continue;
            if (n < 0) err = errno;
            if (n <= 0) break;
            for (ssize_t at = 0; at < n;) {
                const ssize_t w = ::write(out, buf.data() + at, size_t(n - at));
                if (w < 0 && errno == EINTR) continue;
                if (w < 0) { err = errno; break; }
                at += w;
            }
            written += n;
            done += n;
            // Laufend wegschreiben: Sonst steht der Balken sofort auf 100 %, während der Stick noch
            // minutenlang schreibt. Fehler meldet spätestens fsync oder close.
            if (written - flushed >= kFlush) {
                if (flushed >= kFlush) ::sync_file_range(out, flushed - kFlush, kFlush, SYNC_FILE_RANGE_WAIT_BEFORE | SYNC_FILE_RANGE_WRITE | SYNC_FILE_RANGE_WAIT_AFTER);
                ::sync_file_range(out, flushed, written - flushed, SYNC_FILE_RANGE_WRITE);
                flushed = written;
            }
        }
    }
    ::close(in);
    // Rechte und Änderungsdatum mitnehmen; FAT kann das nur teilweise, das ist kein Fehler
    if (::fchmod(out, st.st_mode & 0777) != 0) errno = 0;
    const timespec times[2] = {st.st_atim, st.st_mtim};
    ::futimens(out, times);
    if (::close(out) != 0 && !err) err = errno;
    if (!err && !cancel) return true;
    ::unlink(dst);
    if (err) fail(err);
    return false;
}

bool CopyJob::copyItem(const QString &from, const QString &to) {
    if (cancel) return false;
    const QFileInfo fi(from);
    setName(fi.fileName());
    if (fi.isSymLink()) {
        if (::symlink(QFile::encodeName(fi.symLinkTarget()), QFile::encodeName(to)) == 0) return true;
        fail(errno);
        return false;
    }
    if (!fi.isDir()) return copyFile(from, to);
    if (::mkdir(QFile::encodeName(to), 0777) != 0) { fail(errno); return false; }
    const QDir d(from);
    if (!d.isReadable()) fail(EACCES);
    bool ok = d.isReadable();
    for (const QString &e : d.entryList(QDir::AllEntries | QDir::Hidden | QDir::System | QDir::NoDotAndDotDot))
        if (!(ok = ok && copyItem(from + "/" + e, to + "/" + e))) break;
    if (!ok) QDir(to).removeRecursively(); // eben selbst angelegt
    return ok;
}

bool CopyJob::settle() {
    const QString target = QDir(dir).absolutePath();
    if (!target.startsWith("/media/") && !target.startsWith("/run/media/")) return true;
    flushing = true;
    const int fd = ::open(QFile::encodeName(target), O_RDONLY | O_DIRECTORY | O_CLOEXEC);
    const int err = fd >= 0 && ::syncfs(fd) != 0 ? errno : 0;
    if (fd >= 0) ::close(fd);
    flushing = false;
    if (err) fail(err);
    return !err;
}

void CopyJob::run() {
    const QString target = QDir(dir).absolutePath();
    const dev_t targetDev = deviceOf(target, true);
    qint64 all = 0, foreign = 0;
    for (const QString &p : paths) {
        const bool other = deviceOf(p, false) != targetDev;
        if (move && !other) continue; // nur umbenennen
        const qint64 n = bytesOf(p, cancel);
        all += n;
        if (other) foreign += n;
    }
    total = all;
    const QStorageInfo space(target);
    if (space.isValid() && foreign > space.bytesAvailable()) {
        error = QString(nocta::tr("Zu wenig Platz: %1 nötig, %2 frei")).arg(Fs::humanBytes(foreign), Fs::humanBytes(space.bytesAvailable()));
        return;
    }
    for (const QString &p : paths) {
        if (cancel) return;
        const QFileInfo fi(p);
        if (!fi.exists() && !fi.isSymLink()) { fail(ENOENT); continue; }
        const bool dirItem = fi.isDir() && !fi.isSymLink();
        if (dirItem && (target + "/").startsWith(fi.absoluteFilePath() + "/")) {
            if (error.isEmpty()) error = nocta::tr("Ein Ordner passt nicht in sich selbst");
            continue;
        }
        if (move && fi.absolutePath() == target) { ++ok; continue; }
        QString name = fi.fileName();
        if (QFileInfo::exists(target + "/" + name)) {
            const QString suf = fi.isDir() || fi.completeSuffix().isEmpty() ? QString() : "." + fi.completeSuffix();
            name = Fs::freeName(target, name.left(name.size() - suf.size()) + nocta::tr(" (Kopie)"), suf);
        }
        const QString to = target + "/" + name;
        if (move) {
            const QByteArray a = QFile::encodeName(p), b = QFile::encodeName(to);
            int r = ::renameat2(AT_FDCWD, a, AT_FDCWD, b, RENAME_NOREPLACE);
            if (r != 0 && errno == EINVAL) r = ::rename(a, b); // Dateisystem kennt NOREPLACE nicht; `to` ist frei (oben geprüft)
            if (r == 0) { ++ok; moved.append({fi.absoluteFilePath(), to}); continue; }
            if (errno != EXDEV) { fail(errno); continue; }
        }
        if (!copyItem(p, to)) continue;
        if (!settle()) continue;
        // Einen Link auf einen Ordner nie wie den Ordner leeren
        if (move && !(dirItem ? QDir(p).removeRecursively() : QFile::remove(p))) {
            if (error.isEmpty()) error = nocta::tr("Kopiert, aber das Original ließ sich nicht löschen");
            continue;
        }
        if (move) moved.append({fi.absoluteFilePath(), to});
        ++ok;
    }
}

// ---- Warteschlange (Oberfläche) -----------------------------------------------------------------

Copier::Copier(QObject *parent) : QObject(parent) {
    m_pool.setMaxThreadCount(1);
    m_tick.setInterval(100);
    connect(&m_tick, &QTimer::timeout, this, &Copier::changed);
}

Copier::~Copier() {
    m_queue.clear();
    if (m_job) m_job->cancel = true;
    m_pool.waitForDone();
}

void Copier::start(const QStringList &paths, const QString &dir, bool move) {
    if (paths.isEmpty()) return;
    auto j = std::make_shared<CopyJob>();
    j->paths = paths;
    j->dir = dir;
    j->move = move;
    enqueue(j);
}

void Copier::extract(const QStringList &archives, const QString &dir) {
    if (archives.isEmpty()) return;
    auto j = std::make_shared<ExtractJob>();
    j->paths = archives;
    j->dir = dir;
    enqueue(j);
}

void Copier::pack(const QStringList &paths, const QString &dir) {
    if (paths.isEmpty()) return;
    auto j = std::make_shared<PackJob>();
    j->paths = paths;
    j->dir = dir;
    enqueue(j);
}

void Copier::enqueue(const std::shared_ptr<CopyJob> &j) {
    m_queue.push_back(j);
    if (!m_job) next();
    else emit changed();
}

void Copier::cancel() {
    m_queue.clear();
    if (m_job) m_job->cancel = true;
    emit changed();
}

void Copier::next() {
    m_job.reset();
    if (!m_queue.empty()) {
        m_job = m_queue.front();
        m_queue.pop_front();
        m_tick.start();
        m_pool.start([this, j = m_job] {
            j->run();
            QMetaObject::invokeMethod(this, [this, j] {
                for (const auto &m : j->moved) Fs::pinsFollow(m.first, m.second);
                next();
                emit finished(j->summary(), !j->cancel && j->ok == j->paths.size(), j->made);
            }, Qt::QueuedConnection);
        });
    } else {
        m_tick.stop();
    }
    emit changed();
}

QString CopyJob::verb() const { return move ? nocta::tr("Verschieben: ") : nocta::tr("Kopieren: "); }

QString CopyJob::summary() const {
    const int n = int(paths.size());
    if (cancel && ok < n) return move ? nocta::tr("Verschieben abgebrochen") : nocta::tr("Kopieren abgebrochen");
    if (ok < n) {
        const QString what = n == 1 ? (move ? nocta::tr("Nicht verschoben") : nocta::tr("Nicht kopiert"))
                                    : (move ? nocta::tr("%1 Objekte konnten nicht verschoben werden") : nocta::tr("%1 Objekte konnten nicht kopiert werden")).arg(n - ok);
        return error.isEmpty() ? what : what + ": " + error;
    }
    const QString what = n == 1 ? nocta::tr("„") + QFileInfo(paths.first()).fileName() + nocta::tr("“") : QString::number(n) + nocta::tr(" Objekte");
    return what + nocta::tr(" nach „") + Fs::nameOf(dir) + nocta::tr("“ ") + (move ? nocta::tr("verschoben") : nocta::tr("kopiert"));
}
