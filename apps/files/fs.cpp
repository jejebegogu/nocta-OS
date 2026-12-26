#include "i18n.h"
#include "fs.h"
#include "openwith.h"
#include <QProcess>
#include <QSaveFile>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QRegularExpression>
#include <functional>
#include <QLocale>
#include <QMimeDatabase>
#include <QStandardPaths>
#include <QStorageInfo>
#include <QUrl>

QString Fs::home() const { return QDir::homePath(); }

QVariantList Fs::places() const {
    QVariantList out;
    auto add = [&](const QString &name, const QString &path, const QString &glyph) {
        if (!path.isEmpty() && QFileInfo(path).isDir())
            out.append(QVariantMap{{"name", name}, {"path", path}, {"glyph", glyph}});
    };
    const QString h = QDir::homePath();
    add(nocta::tr("Persönlicher Ordner"), h, "home");
    auto std = [&](QStandardPaths::StandardLocation l, const QString &name, const QString &glyph) {
        const QString p = QStandardPaths::writableLocation(l);
        if (p != h) add(name, p, glyph); // ohne XDG-Ordner fällt Qt auf ~ zurück
    };
    std(QStandardPaths::DesktopLocation, nocta::tr("Schreibtisch"), "desktop");
    std(QStandardPaths::DocumentsLocation, nocta::tr("Dokumente"), "doc");
    std(QStandardPaths::DownloadLocation, nocta::tr("Downloads"), "download");
    std(QStandardPaths::PicturesLocation, nocta::tr("Bilder"), "image");
    std(QStandardPaths::MusicLocation, nocta::tr("Musik"), "audio");
    std(QStandardPaths::MoviesLocation, nocta::tr("Videos"), "video");
    add(nocta::tr("Papierkorb"), QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation) + "/Trash/files", "trash");
    add(nocta::tr("Dateisystem"), "/", "drive");
    return out;
}

// ---- Angeheftete Ordner (D-164) ----------------------------------------------------------------
// Eine Zeile je Lesezeichen: „file:///pfad Name“, der Name darf fehlen. Zeilen mit anderen Adressen
// (sftp:// …) gehören GTK-Programmen und bleiben unangetastet.

static QString bookmarkFile() {
    return QStandardPaths::writableLocation(QStandardPaths::GenericConfigLocation) + "/gtk-3.0/bookmarks";
}

static QString bookmarkPath(const QByteArray &line) {
    const QUrl u = QUrl::fromEncoded(line.split(' ').first());
    return u.isLocalFile() ? QDir::cleanPath(u.toLocalFile()) : QString();
}

static QByteArray bookmarkLine(const QString &path) { return QUrl::fromLocalFile(path).toEncoded(); }

static bool readBookmarks(QList<QByteArray> &lines) {
    QFile f(bookmarkFile());
    if (!f.exists()) return true;
    if (!f.open(QIODevice::ReadOnly)) return false;
    for (const QByteArray &l : f.readAll().split('\n'))
        if (!l.trimmed().isEmpty()) lines << l.trimmed();
    return true;
}

static bool writeBookmarks(const QList<QByteArray> &lines) {
    QDir().mkpath(QFileInfo(bookmarkFile()).path());
    QSaveFile f(bookmarkFile());
    if (!f.open(QIODevice::WriteOnly)) return false;
    for (const QByteArray &l : lines) f.write(l + '\n');
    return f.commit();
}

QVariantList Fs::pins() const {
    QList<QByteArray> lines;
    readBookmarks(lines);
    QVariantList out;
    QStringList seen;
    for (const QByteArray &l : lines) {
        const QString p = bookmarkPath(l);
        if (p.isEmpty() || seen.contains(p) || !QFileInfo(p).isDir()) continue;
        seen << p;
        const QString label = l.contains(' ') ? QString::fromUtf8(l.mid(l.indexOf(' ') + 1)).trimmed() : QString();
        out.append(QVariantMap{{"name", label.isEmpty() ? nameOf(p) : label}, {"path", p}, {"glyph", "folder"}});
    }
    return out;
}

QStringList Fs::pinnable(const QStringList &paths) const {
    QStringList taken, out;
    for (const QVariantList &l : {places(), pins()})
        for (const QVariant &v : l) taken << v.toMap()["path"].toString();
    for (const QString &p : paths)
        if (!taken.contains(p) && !out.contains(p) && QFileInfo(p).isDir()) out << p;
    return out;
}

bool Fs::pin(const QStringList &paths, const QString &before) const {
    QList<QByteArray> lines, moved;
    if (paths.contains(before) || !readBookmarks(lines)) return false;
    for (const QString &p : paths) {
        QByteArray line = bookmarkLine(p);
        for (int i = int(lines.size()) - 1; i >= 0; --i)
            if (bookmarkPath(lines[i]) == p) line = lines.takeAt(i); // mit seinem Namen umziehen
        moved << line;
    }
    int at = int(lines.size());
    for (int i = 0; i < lines.size() && !before.isEmpty(); ++i)
        if (bookmarkPath(lines[i]) == before) { at = i; break; }
    for (const QByteArray &l : moved) lines.insert(at++, l);
    return writeBookmarks(lines);
}

bool Fs::unpin(const QStringList &paths) const {
    QList<QByteArray> lines, keep;
    if (!readBookmarks(lines)) return false;
    for (const QByteArray &l : lines)
        if (!paths.contains(bookmarkPath(l))) keep << l;
    return keep.size() == lines.size() || writeBookmarks(keep);
}

// Umbenannte und verschobene Ordner bleiben angeheftet, auch wenn ein Ordner darüber umzieht
void Fs::pinsFollow(const QString &from, const QString &to) {
    QList<QByteArray> lines;
    if (!readBookmarks(lines)) return;
    bool changed = false;
    for (QByteArray &l : lines) {
        const QString p = bookmarkPath(l);
        if (p != from && !p.startsWith(from + "/")) continue;
        const int label = int(l.indexOf(' '));
        l = bookmarkLine(to + p.mid(from.size())) + (label < 0 ? QByteArray() : l.mid(label));
        changed = true;
    }
    if (changed) writeBookmarks(lines);
}

// GPT-Typen, die niemand im Dateimanager sehen will: EFI, Microsoft reserviert, Windows-
// Wiederherstellung, XBOOTLDR, Swap
static bool hiddenPartType(const QString &t) {
    static const QStringList hidden = {"c12a7328-f81f-11d2-ba4b-00a0c93ec93b", "e3c9e316-0b5c-4db8-817d-f92df00215ae",
                                       "de94bba4-06d1-4d40-a16a-bfd50179d6ac", "bc13c2ff-59e6-4262-a352-b275fd6f7172",
                                       "0657fd6d-a4ab-43c4-84e5-0933c84b4f4f"};
    return hidden.contains(t.toLower());
}

QVariantList Fs::parseDrives(const QByteArray &json) {
    static const QStringList fsTypes = {"vfat", "exfat", "ntfs", "ntfs3", "ext4", "ext3", "ext2", "btrfs", "xfs", "f2fs", "iso9660", "udf"};
    QVariantList out;
    std::function<void(const QJsonArray &, bool)> walk = [&](const QJsonArray &arr, bool parentRemovable) {
        for (const auto &v : arr) {
            const QJsonObject o = v.toObject();
            const bool rm = parentRemovable || o["rm"].toBool() || o["hotplug"].toBool();
            const QString fstype = o["fstype"].toString();
            QString mp = o["mountpoint"].toString();
            if (mp.isEmpty() && o["mountpoints"].isArray())
                for (const auto &m : o["mountpoints"].toArray())
                    if (!m.toString().isEmpty()) { mp = m.toString(); break; }
            const bool system = !mp.isEmpty() && !mp.startsWith("/media/") && !mp.startsWith("/run/media/") && !mp.startsWith("/mnt/");
            if (fsTypes.contains(fstype) && !system && !hiddenPartType(o["parttype"].toString())) {
                QString name = o["label"].toString();
                if (name.isEmpty()) name = fstype.startsWith("ntfs") ? nocta::tr("Windows-Laufwerk") : (rm ? nocta::tr("USB-Laufwerk") : nocta::tr("Laufwerk"));
                const QString size = o["size"].toVariant().toString();
                if (!size.isEmpty()) name += " (" + size + ")";
                out.append(QVariantMap{{"name", name}, {"path", mp}, {"glyph", "drive"}, {"device", o["path"].toString()},
                                       {"mounted", !mp.isEmpty()}, {"removable", rm}});
            }
            if (o["children"].isArray()) walk(o["children"].toArray(), rm);
        }
    };
    walk(QJsonDocument::fromJson(json).object()["blockdevices"].toArray(), false);
    return out;
}

QVariantList Fs::drives() const {
    QProcess p;
    p.start("lsblk", {"-J", "-o", "NAME,PATH,LABEL,FSTYPE,SIZE,MOUNTPOINTS,RM,HOTPLUG,TYPE,PARTTYPE"});
    if (!p.waitForFinished(3000) || p.exitCode() != 0) return {};
    return parseDrives(p.readAllStandardOutput());
}

QString Fs::mount(const QString &device) {
    m_error.clear();
    QProcess p;
    p.start("udisksctl", {"mount", "-b", device});
    // Interne Platten fragen per polkit nach dem Passwort: großzügig warten
    if (!p.waitForFinished(120000)) { m_error = nocta::tr("Einhängen dauert zu lange"); return {}; }
    const QString out = QString::fromUtf8(p.readAllStandardOutput()).trimmed();
    if (p.exitCode() != 0) {
        m_error = QString::fromUtf8(p.readAllStandardError()).trimmed().section('\n', -1);
        if (m_error.contains("hibernat", Qt::CaseInsensitive) || m_error.contains("dirty", Qt::CaseInsensitive))
            m_error = nocta::tr("Windows ist nicht ganz heruntergefahren (Schnellstart). In Windows „Schnellstart“ ausschalten oder neu starten.");
        if (m_error.isEmpty()) m_error = nocta::tr("Einhängen fehlgeschlagen");
        return {};
    }
    // „Mounted /dev/sdb1 at /media/nocta/STICK“
    const int at = out.lastIndexOf(" at ");
    return at >= 0 ? out.mid(at + 4).remove(QRegularExpression("\\.$")) : QString();
}

bool Fs::eject(const QString &device, bool powerOff) {
    m_error.clear();
    QProcess p;
    p.start("udisksctl", {"unmount", "-b", device});
    if (!p.waitForFinished(30000) || p.exitCode() != 0) {
        m_error = QString::fromUtf8(p.readAllStandardError()).trimmed();
        if (m_error.contains("busy", Qt::CaseInsensitive)) m_error = nocta::tr("Laufwerk wird noch benutzt");
        if (m_error.isEmpty()) m_error = nocta::tr("Aushängen fehlgeschlagen");
        return false;
    }
    if (powerOff) {
        // Ganze Platte ausschalten (Stick kann gezogen werden); scheitert harmlos bei Kartenlesern
        QProcess q;
        q.start("udisksctl", {"power-off", "-b", device});
        q.waitForFinished(15000);
    }
    return true;
}

QString Fs::kind(const QString &path) const {
    const QFileInfo fi(path);
    if (fi.isDir()) return "folder";
    static QMimeDatabase db;
    const QMimeType m = db.mimeTypeForFile(fi);
    const QString n = m.name();
    if (n.startsWith("image/")) return "image";
    if (n.startsWith("audio/")) return "audio";
    if (n.startsWith("video/")) return "video";
    if (n == "application/pdf") return "pdf";
    for (const char *a : {"application/zip", "application/x-tar", "application/gzip", "application/x-7z-compressed",
                          "application/x-xz", "application/x-bzip2", "application/zstd", "application/vnd.debian.binary-package"})
        if (m.inherits(a)) return "archive";
    for (const char *c : {"text/x-csrc", "text/x-c++src", "text/x-python", "text/x-rust", "application/javascript",
                          "application/json", "text/x-shellscript", "application/x-shellscript", "text/x-makefile", "application/toml"})
        if (m.inherits(c)) return "code";
    if (m.inherits("text/plain")) return "text";
    if (fi.isExecutable() || n == "application/x-executable" || n == "application/x-msdownload") return "exec";
    return "other";
}

QString Fs::humanBytes(qint64 b) const {
    if (b < 1024) return QString(nocta::tr("%1 Byte")).arg(b);
    const char *u[] = {"KB", "MB", "GB", "TB"};
    double v = b;
    int i = -1;
    while (v >= 1024 && i < 3) { v /= 1024; ++i; }
    return nocta::german() ? QLocale(QLocale::German).toString(v, 'f', v < 10 ? 1 : 0) + " " + u[i]
                           : QLocale().toString(v, 'f', v < 10 ? 1 : 0) + " " + u[i];
}

QString Fs::size(const QString &path) const {
    const QFileInfo fi(path);
    if (fi.isDir()) {
        const qsizetype n = QDir(path).entryList(QDir::AllEntries | QDir::NoDotAndDotDot).size();
        return n == 1 ? nocta::tr("1 Objekt") : QString(nocta::tr("%1 Objekte")).arg(n);
    }
    return humanBytes(fi.size());
}

QString Fs::freeSpace(const QString &path) const {
    const QStorageInfo s(path);
    return s.isValid() ? humanBytes(s.bytesAvailable()) + nocta::tr(" frei") : QString();
}

QString Fs::parentOf(const QString &path) const {
    QDir d(path);
    return d.cdUp() ? d.absolutePath() : path;
}

QString Fs::nameOf(const QString &path) const {
    if (path == "/") return nocta::tr("Dateisystem");
    if (path == QDir::homePath()) return nocta::tr("Persönlicher Ordner");
    return QFileInfo(path).fileName();
}

QString Fs::freeName(const QString &dir, const QString &name, const QString &suffix) {
    QString cand = name + suffix;
    for (int i = 2; QFileInfo::exists(dir + "/" + cand); ++i) cand = QString("%1 %2%3").arg(name).arg(i).arg(suffix);
    return cand;
}

QString Fs::makeFolder(const QString &dir) const {
    const QString n = freeName(dir, nocta::tr("Neuer Ordner"), "");
    return QDir(dir).mkdir(n) ? dir + "/" + n : QString();
}

QString Fs::rename(const QString &path, const QString &newName) const {
    const QString n = newName.trimmed();
    if (n.isEmpty() || n == "." || n == ".." || n.contains('/')) return {};
    const QFileInfo fi(path);
    const QString to = fi.absolutePath() + "/" + n;
    if (fi.fileName() == n) return path;
    if (QFileInfo::exists(to)) return {};
    if (!QFile::rename(path, to)) return {};
    pinsFollow(fi.absoluteFilePath(), to);
    return to;
}

bool Fs::trash(const QStringList &paths) const {
    // Fehlt ~/.local/share/Trash (frisches Konto), weicht Qt auf merkwürdige Orte aus –
    // also den Papierkorb im Home vorher anlegen.
    const QString t = QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation) + "/Trash";
    QDir().mkpath(t + "/files");
    QDir().mkpath(t + "/info");
    bool ok = !paths.isEmpty();
    for (const QString &p : paths) ok = QFile::moveToTrash(p) && ok;
    return ok;
}

bool Fs::copyRecursive(const QString &from, const QString &to) {
    const QFileInfo fi(from);
    if (fi.isSymLink()) return QFile::link(fi.symLinkTarget(), to);
    if (!fi.isDir()) return QFile::copy(from, to);
    if (!QDir().mkdir(to)) return false;
    for (const QString &e : QDir(from).entryList(QDir::AllEntries | QDir::Hidden | QDir::System | QDir::NoDotAndDotDot))
        if (!copyRecursive(from + "/" + e, to + "/" + e)) return false;
    return true;
}

int Fs::paste(const QStringList &paths, const QString &dir, bool move) const {
    int done = 0;
    for (const QString &p : paths) {
        const QFileInfo fi(p);
        if (!fi.exists()) continue;
        // Ordner nicht in sich selbst kopieren
        if (fi.isDir() && (QDir(dir).absolutePath() + "/").startsWith(fi.absoluteFilePath() + "/")) continue;
        QString name = fi.fileName();
        if (move && fi.absolutePath() == QDir(dir).absolutePath()) { ++done; continue; }
        if (QFileInfo::exists(dir + "/" + name)) {
            const QString suf = fi.isDir() || fi.completeSuffix().isEmpty() ? QString() : "." + fi.completeSuffix();
            const QString base = suf.isEmpty() ? name : name.left(name.size() - suf.size());
            name = freeName(dir, base + nocta::tr(" (Kopie)"), suf);
        }
        const QString to = dir + "/" + name;
        bool ok = move ? QFile::rename(p, to) : false;
        if (!ok) { // anderes Dateisystem oder Kopie
            ok = copyRecursive(p, to);
            // Einen Link auf einen Ordner nie wie den Ordner leeren
            if (ok && move) ok = fi.isDir() && !fi.isSymLink() ? QDir(p).removeRecursively() : QFile::remove(p);
        }
        if (ok && move) pinsFollow(fi.absoluteFilePath(), QDir::cleanPath(to));
        done += ok;
    }
    return done;
}

bool Fs::open(const QString &path) const {
    // Windows-Programme direkt mit nocta-run starten (gleich wie die .desktop-Zuordnung, aber
    // unabhängig davon, ob sie erkannt wird), außer der Nutzer hat etwas anderes eingestellt
    const QString lower = path.toLower();
    if (lower.endsWith(".exe") || lower.endsWith(".com")) {
        const QString app = OpenWith::defaultApp(path);
        if (app.isEmpty() || app == "nocta-run.desktop") return QProcess::startDetached("nocta-run", {"--open", path});
    }
    // Dieselbe Zuordnung wie „Öffnen mit“, nicht xdg-open: Das erkennt Dateiarten teils anders
    return OpenWith::openDefault(path);
}

void Fs::setWallpaper(const QString &path) {
    const QString env = qEnvironmentVariable("NOCTA_CTL");
    auto *p = new QProcess(this);
    connect(p, &QProcess::finished, this, [this, p] {
        const QJsonObject r = QJsonDocument::fromJson(p->readAllStandardOutput()).object();
        const QString error = r.value("error").toString(nocta::tr("Hintergrund konnte nicht gesetzt werden"));
        emit notice(r.value("ok").toBool() ? nocta::tr("Hintergrund gesetzt") : error);
        p->deleteLater();
    });
    connect(p, &QProcess::errorOccurred, this, [this, p](QProcess::ProcessError e) {
        if (e != QProcess::FailedToStart) return;
        emit notice(nocta::tr("nocta-ctl nicht gefunden"));
        p->deleteLater();
    });
    p->start(env.isEmpty() ? QStringLiteral("nocta-ctl") : env, {"wallpaper", "use", "all", path});
}
