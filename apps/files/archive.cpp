#include "archive.h"
#include "fs.h"
#include "i18n.h"
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QMimeDatabase>
#include <QStringDecoder>
#include <QTemporaryDir>
#include <QTemporaryFile>
#include <archive.h>
#include <archive_entry.h>
#include <cerrno>
#include <climits>
#include <cstdio>
#include <fcntl.h>
#include <linux/fs.h>
#include <memory>
#include <sched.h>
#include <sys/stat.h>
#include <thread>
#include <unistd.h>
#include <vector>

bool isArchive(const QString &path) {
    static const QStringList known = {
        "application/zip", "application/x-tar", "application/gzip", "application/x-compressed-tar", "application/x-bzip", "application/x-bzip2",
        "application/x-bzip-compressed-tar", "application/x-bzip2-compressed-tar", "application/x-xz", "application/x-xz-compressed-tar",
        "application/zstd", "application/x-zstd-compressed-tar", "application/x-lzma", "application/x-lzma-compressed-tar",
        "application/x-7z-compressed", "application/vnd.rar", "application/x-rar", "application/vnd.ms-cab-compressed", "application/x-lha",
        "application/x-cpio", "application/vnd.comicbook+zip", "application/vnd.comicbook-rar", "application/vnd.debian.binary-package",
        "application/x-cd-image", "application/vnd.efi.iso"};
    return QFileInfo(path).isFile() && known.contains(QMimeDatabase().mimeTypeForFile(path).name());
}

// Name ohne Archivendung: „fotos.tar.gz“ → „fotos“
static QString stem(const QString &path) {
    const QString name = QFileInfo(path).fileName();
    const QString suffix = QMimeDatabase().suffixForFileName(name);
    const int cut = suffix.isEmpty() ? name.lastIndexOf('.') : int(name.size() - suffix.size() - 1);
    return cut > 0 ? name.left(cut) : name;
}

// Auf einen freien Namen in dir umbenennen, ohne je etwas zu überschreiben; "" = gescheitert (errno)
static QString moveIn(const QString &from, const QString &dir, const QString &base, const QString &suffix) {
    for (int tries = 0; tries < 20; ++tries) {
        QString to = (dir == "/" ? QString() : dir) + "/" + base + suffix;
        if (QFileInfo::exists(to) || QFileInfo(to).isSymLink()) to = dir + "/" + Fs::freeName(dir, base, suffix);
        const QByteArray a = QFile::encodeName(from), b = QFile::encodeName(to);
        int r = ::renameat2(AT_FDCWD, a, AT_FDCWD, b, RENAME_NOREPLACE);
        if (r != 0 && errno == EINVAL) r = ::rename(a, b); // Dateisystem kennt NOREPLACE nicht; `to` ist eben geprüft
        if (r == 0) return to;
        if (errno != EEXIST) return QString();
    }
    return QString();
}

// ---- Entpacken ----------------------------------------------------------------------------------

using Reader = std::unique_ptr<struct archive, decltype(&archive_read_free)>;
using Writer = std::unique_ptr<struct archive, decltype(&archive_write_free)>;

// Alte ZIPs von Windows nennen ihre Dateien in der DOS-Codepage, alles andere ist UTF-8
static QString decodeName(const char *raw) {
    const QByteArray b(raw ? raw : "");
    QStringDecoder utf8(QStringDecoder::Utf8, QStringDecoder::Flag::Stateless);
    const QString s = utf8(b);
    if (!utf8.hasError()) return s;
    // Codepage 850, obere Hälfte
    static const QString high = QString::fromUtf8(
        "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜø£Ø×ƒáíóúñÑªº¿®¬½¼¡«»░▒▓│┤ÁÂÀ©╣║╗╝¢¥┐└┴┬├─┼ãÃ╚╔╩╦╠═╬¤ðÐÊËÈıÍÎÏ┘┌█▄¦Ì▀ÓßÔÒõÕµþÞÚÛÙýÝ¯´\u00AD±‗¾¶§÷¸°¨·¹³²■\u00A0");
    QString out;
    for (const char ch : b) {
        const auto c = uchar(ch);
        out += c < 128 ? QChar(c) : high.at(c - 128);
    }
    return out;
}

// Pfad im Archiv ohne führende Schrägstriche und „.“; "" bei „..“ oder leer: Nichts verlässt den Zielordner
static QString safePath(const QString &raw) {
    QStringList parts;
    for (const QString &p : raw.split('/', Qt::SkipEmptyParts)) {
        if (p == "..") return QString();
        if (p != ".") parts << p;
    }
    return parts.join('/');
}

bool ExtractJob::unpackInto(const QString &archive, const QString &temp) {
    Reader in(archive_read_new(), archive_read_free);
    archive_read_support_filter_all(in.get());
    archive_read_support_format_all(in.get());
    archive_read_support_format_raw(in.get()); // „bericht.txt.gz“: gepackt, aber ohne Archiv darin
    archive_entry *e = nullptr;
    const auto broken = [&](struct archive *a) {
        const QString text = QString::fromUtf8(archive_error_string(a));
        if (!error.isEmpty()) return false;
        if (archive_read_has_encrypted_entries(in.get()) > 0 || text.contains("assphrase") || text.contains("ncrypt"))
            error = nocta::tr("Mit Passwort geschützt. Zum Öffnen doppelklicken");
        else if (const int e = archive_errno(a); e == ENOSPC || e == EDQUOT || e == EACCES || e == EPERM || e == EROFS || e == EIO || e == EFBIG)
            fail(e);
        else
            error = nocta::tr("Das Archiv ist beschädigt oder unbekannt");
        return false;
    };
    if (archive_read_open_filename(in.get(), QFile::encodeName(archive), 1 << 18) != ARCHIVE_OK) return broken(in.get());

    Writer out(archive_write_disk_new(), archive_write_free);
    // Ohne EXTRACT_PERM gelten die üblichen Rechte des Nutzers, setuid fällt weg
    archive_write_disk_set_options(out.get(), ARCHIVE_EXTRACT_TIME | ARCHIVE_EXTRACT_SECURE_SYMLINKS | ARCHIVE_EXTRACT_SECURE_NODOTDOT | ARCHIVE_EXTRACT_SECURE_NOABSOLUTEPATHS);
    if (::chdir(QFile::encodeName(temp)) != 0) { fail(errno); return false; }

    const qint64 before = done;
    bool any = false;
    while (!cancel) {
        const int r = archive_read_next_header(in.get(), &e);
        if (r == ARCHIVE_EOF) break;
        if (r < ARCHIVE_WARN) return broken(in.get());
        const bool raw = archive_format(in.get()) == ARCHIVE_FORMAT_RAW;
        if (raw && archive_filter_count(in.get()) < 2) { error = nocta::tr("Das Archiv ist beschädigt oder unbekannt"); return false; }
        if (!raw && !archive_entry_pathname(e)) return broken(in.get()); // nie still etwas auslassen
        const QString path = raw ? stem(archive) : safePath(decodeName(archive_entry_pathname(e)));
        const char *hard = archive_entry_hardlink(e);
        const QString target = hard ? safePath(decodeName(hard)) : QString();
        const auto type = archive_entry_filetype(e);
        // Geräte, Pipes und alles, was aus dem Ordner hinauszeigt, bleibt draußen
        if (path.isEmpty() || (hard && target.isEmpty()) || (!hard && type != AE_IFREG && type != AE_IFDIR && type != AE_IFLNK)) continue;
        archive_entry_copy_pathname(e, QFile::encodeName(path));
        if (hard) archive_entry_copy_hardlink(e, QFile::encodeName(target));
        if (raw) archive_entry_set_perm(e, 0644);
        setName(path.section('/', -1));
        if (archive_write_header(out.get(), e) < ARCHIVE_WARN) return broken(out.get());
        any = true;
        const void *buf;
        size_t size;
        la_int64_t at;
        int d = ARCHIVE_OK;
        while (!cancel && (d = archive_read_data_block(in.get(), &buf, &size, &at)) >= ARCHIVE_WARN && d != ARCHIVE_EOF) {
            if (archive_write_data_block(out.get(), buf, size, at) < ARCHIVE_WARN) return broken(out.get());
            done = before + archive_filter_bytes(in.get(), -1);
        }
        if (cancel) break;
        if (d < ARCHIVE_WARN) return broken(in.get());
        if (archive_write_finish_entry(out.get()) < ARCHIVE_WARN) return broken(out.get());
        done = before + archive_filter_bytes(in.get(), -1);
    }
    if (cancel) return false;
    if (archive_write_close(out.get()) < ARCHIVE_WARN) return broken(out.get()); // setzt Ordnerzeiten
    if (!any && error.isEmpty()) error = nocta::tr("Das Archiv ist leer");
    return any;
}

bool ExtractJob::unpack(const QString &archive) {
    const QString target = QDir(dir).absolutePath();
    QTemporaryDir temp(target + "/.nocta-entpacken-XXXXXX");
    if (!temp.isValid()) { fail(QFileInfo(target).isWritable() ? EIO : EACCES); return false; }
    // libarchive prüft jeden Teil des Pfads auf Verknüpfungen. Damit das nur im Archiv geschieht, wird
    // relativ entpackt: in einem Thread mit eigenem Arbeitsordner, der Rest des Programms merkt nichts.
    bool ok = false;
    std::thread([&] {
        if (::unshare(CLONE_FS) != 0) { fail(errno); return; }
        ok = unpackInto(archive, temp.path());
    }).join();
    if (!ok) return false;
    const QStringList top = QDir(temp.path()).entryList(QDir::AllEntries | QDir::Hidden | QDir::System | QDir::NoDotAndDotDot);
    QString to;
    if (top.size() == 1) {
        const QFileInfo only(temp.path() + "/" + top.first());
        const QString name = top.first(), suffix = only.isDir() || only.completeSuffix().isEmpty() || name.startsWith('.') ? QString() : "." + only.completeSuffix();
        to = moveIn(only.filePath(), target, name.left(name.size() - suffix.size()), suffix);
    } else {
        ::chmod(QFile::encodeName(temp.path()), 0755); // QTemporaryDir legt mit 0700 an
        to = moveIn(temp.path(), target, stem(archive), QString());
        if (!to.isEmpty()) temp.setAutoRemove(false);
    }
    if (to.isEmpty()) { fail(errno); return false; }
    made << to;
    return true;
}

void ExtractJob::run() {
    qint64 all = 0;
    for (const QString &p : paths) all += QFileInfo(p).size();
    total = all;
    qint64 before = 0;
    for (const QString &p : paths) {
        if (cancel) return;
        setName(QFileInfo(p).fileName());
        if (unpack(p) && settle()) ++ok;
        done = before += QFileInfo(p).size();
    }
}

QString ExtractJob::verb() const { return nocta::tr("Entpacken: "); }

QString ExtractJob::summary() const {
    if (cancel && ok < paths.size()) return nocta::tr("Entpacken abgebrochen");
    if (ok < paths.size()) return nocta::tr("Nicht entpackt") + (error.isEmpty() ? QString() : ": " + error);
    return ok == 1 ? QString(nocta::tr("„%1“ entpackt")).arg(QFileInfo(made.value(0)).fileName()) : QString(nocta::tr("%1 Archive entpackt")).arg(ok);
}

// ---- Packen -------------------------------------------------------------------------------------

bool PackJob::add(struct archive *zip, const QString &path, const QString &name) {
    if (cancel) return false;
    const QByteArray p = QFile::encodeName(path);
    struct stat st {};
    if (::lstat(p, &st) != 0) { fail(errno); return false; }
    const bool dir = S_ISDIR(st.st_mode), link = S_ISLNK(st.st_mode);
    if (!dir && !link && !S_ISREG(st.st_mode)) return true; // Pipes und Geräte gehören in keine ZIP
    setName(QFileInfo(path).fileName());
    const int in = S_ISREG(st.st_mode) ? ::open(p, O_RDONLY | O_CLOEXEC | O_NONBLOCK) : -1;
    if (S_ISREG(st.st_mode) && (in < 0 || ::fstat(in, &st) != 0)) { fail(errno); if (in >= 0) ::close(in); return false; }
    // Schon gepackte Arten noch einmal zu packen kostet nur Zeit
    const QString mime = QMimeDatabase().mimeTypeForFile(path, QMimeDatabase::MatchExtension).name();
    static const QStringList packed = {"image/jpeg", "image/png", "image/webp", "image/heif", "image/avif", "application/zip", "application/gzip",
                                       "application/x-7z-compressed", "application/vnd.rar", "application/x-xz", "application/zstd"};
    if (mime.startsWith("video/") || packed.contains(mime)) archive_write_zip_set_compression_store(zip);
    else archive_write_zip_set_compression_deflate(zip);

    std::unique_ptr<archive_entry, decltype(&archive_entry_free)> e(archive_entry_new(), archive_entry_free);
    archive_entry_set_pathname_utf8(e.get(), name.toUtf8());
    archive_entry_copy_stat(e.get(), &st);
    if (link) {
        QByteArray target(PATH_MAX, 0); // wörtlich, nicht aufgelöst
        const ssize_t n = ::readlink(p, target.data(), size_t(target.size()));
        archive_entry_copy_symlink(e.get(), n > 0 ? target.left(int(n)).constData() : "");
    }
    if (!S_ISREG(st.st_mode)) archive_entry_set_size(e.get(), 0);
    const auto bad = [&] {
        const int err = archive_errno(zip);
        if (in >= 0) ::close(in);
        fail(err > 0 ? err : EIO);
        return false;
    };
    if (archive_write_header(zip, e.get()) < ARCHIVE_WARN) return bad();
    if (in >= 0) {
        std::vector<char> buf(1 << 18);
        for (qint64 left = st.st_size; left > 0 && !cancel;) {
            const ssize_t n = ::read(in, buf.data(), size_t(qMin<qint64>(left, qint64(buf.size()))));
            if (n < 0 && errno == EINTR) continue;
            if (n <= 0) { fail(n < 0 ? errno : EIO); ::close(in); return false; } // währenddessen gekürzt
            if (archive_write_data(zip, buf.data(), size_t(n)) < 0) return bad();
            left -= n;
            done += n;
        }
        ::close(in);
        if (cancel) return false;
    }
    if (!dir) return true;
    const QDir d(path);
    if (!d.isReadable()) { fail(EACCES); return false; }
    for (const QString &c : d.entryList(QDir::AllEntries | QDir::Hidden | QDir::System | QDir::NoDotAndDotDot, QDir::Name))
        if (!add(zip, path + "/" + c, name + "/" + c)) return false;
    return true;
}

void PackJob::run() {
    qint64 all = 0;
    for (const QString &p : paths) all += bytesOf(p, cancel);
    total = all;
    const QString target = QDir(dir).absolutePath();
    QTemporaryFile temp(target + "/.nocta-packen-XXXXXX");
    if (!temp.open()) { fail(QFileInfo(target).isWritable() ? EIO : EACCES); return; }
    Writer zip(archive_write_new(), archive_write_free);
    archive_write_set_format_zip(zip.get());
    archive_write_set_options(zip.get(), "zip:hdrcharset=UTF-8");
    if (archive_write_open_fd(zip.get(), temp.handle()) != ARCHIVE_OK) { fail(EIO); return; }
    for (const QString &p : paths)
        if (!add(zip.get(), p, QFileInfo(p).fileName())) return;
    if (archive_write_close(zip.get()) != ARCHIVE_OK) { fail(archive_errno(zip.get()) > 0 ? archive_errno(zip.get()) : EIO); return; }
    const QFileInfo one(paths.first());
    const QString base = paths.size() > 1 ? nocta::tr("Archiv") : one.isDir() || one.completeBaseName().isEmpty() ? one.fileName() : one.completeBaseName();
    ::fchmod(temp.handle(), 0644); // QTemporaryFile legt mit 0600 an
    const QString to = moveIn(temp.fileName(), target, base, ".zip");
    if (to.isEmpty()) { fail(errno); return; }
    temp.setAutoRemove(false);
    if (!settle()) return;
    made << to;
    ok = int(paths.size());
}

QString PackJob::verb() const { return nocta::tr("Packen: "); }

QString PackJob::summary() const {
    if (cancel && !ok) return nocta::tr("Packen abgebrochen");
    if (!ok) return nocta::tr("Nicht gepackt") + (error.isEmpty() ? QString() : ": " + error);
    return QString(nocta::tr("„%1“ gepackt")).arg(QFileInfo(made.first()).fileName());
}
