#include "fs.h"
#include <QDesktopServices>
#include <QProcess>
#include <QDir>
#include <QFile>
#include <QFileInfo>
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
    add("Persönlicher Ordner", h, "home");
    auto std = [&](QStandardPaths::StandardLocation l, const QString &name, const QString &glyph) {
        const QString p = QStandardPaths::writableLocation(l);
        if (p != h) add(name, p, glyph); // ohne XDG-Ordner fällt Qt auf ~ zurück
    };
    std(QStandardPaths::DesktopLocation, "Schreibtisch", "desktop");
    std(QStandardPaths::DocumentsLocation, "Dokumente", "doc");
    std(QStandardPaths::DownloadLocation, "Downloads", "download");
    std(QStandardPaths::PicturesLocation, "Bilder", "image");
    std(QStandardPaths::MusicLocation, "Musik", "audio");
    std(QStandardPaths::MoviesLocation, "Videos", "video");
    add("Papierkorb", QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation) + "/Trash/files", "trash");
    add("Dateisystem", "/", "drive");
    for (const QStorageInfo &s : QStorageInfo::mountedVolumes()) {
        const QString r = s.rootPath();
        if (s.isValid() && s.isReady() && (r.startsWith("/media/") || r.startsWith("/run/media/")))
            add(s.displayName(), r, "drive");
    }
    return out;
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
    const QLocale de(QLocale::German);
    if (b < 1024) return QString("%1 Byte").arg(b);
    const char *u[] = {"KB", "MB", "GB", "TB"};
    double v = b;
    int i = -1;
    while (v >= 1024 && i < 3) { v /= 1024; ++i; }
    return de.toString(v, 'f', v < 10 ? 1 : 0) + " " + u[i];
}

QString Fs::size(const QString &path) const {
    const QFileInfo fi(path);
    if (fi.isDir()) {
        const qsizetype n = QDir(path).entryList(QDir::AllEntries | QDir::NoDotAndDotDot).size();
        return n == 1 ? QStringLiteral("1 Objekt") : QString("%1 Objekte").arg(n);
    }
    return humanBytes(fi.size());
}

QString Fs::freeSpace(const QString &path) const {
    const QStorageInfo s(path);
    return s.isValid() ? humanBytes(s.bytesAvailable()) + " frei" : QString();
}

QString Fs::parentOf(const QString &path) const {
    QDir d(path);
    return d.cdUp() ? d.absolutePath() : path;
}

QString Fs::nameOf(const QString &path) const {
    if (path == "/") return "Dateisystem";
    if (path == QDir::homePath()) return "Persönlicher Ordner";
    return QFileInfo(path).fileName();
}

QString Fs::freeName(const QString &dir, const QString &name, const QString &suffix) {
    QString cand = name + suffix;
    for (int i = 2; QFileInfo::exists(dir + "/" + cand); ++i) cand = QString("%1 %2%3").arg(name).arg(i).arg(suffix);
    return cand;
}

QString Fs::makeFolder(const QString &dir) const {
    const QString n = freeName(dir, "Neuer Ordner", "");
    return QDir(dir).mkdir(n) ? dir + "/" + n : QString();
}

QString Fs::rename(const QString &path, const QString &newName) const {
    const QString n = newName.trimmed();
    if (n.isEmpty() || n == "." || n == ".." || n.contains('/')) return {};
    const QFileInfo fi(path);
    const QString to = fi.absolutePath() + "/" + n;
    if (fi.fileName() == n) return path;
    if (QFileInfo::exists(to)) return {};
    return QFile::rename(path, to) ? to : QString();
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
            name = freeName(dir, base + " (Kopie)", suf);
        }
        const QString to = dir + "/" + name;
        bool ok = move ? QFile::rename(p, to) : false;
        if (!ok) { // anderes Dateisystem oder Kopie
            ok = copyRecursive(p, to);
            if (ok && move) ok = fi.isDir() ? QDir(p).removeRecursively() : QFile::remove(p);
        }
        done += ok;
    }
    return done;
}

bool Fs::open(const QString &path) const {
    // Windows-Programme direkt mit nocta-run starten (gleich wie die .desktop-Zuordnung,
    // aber unabhängig davon, ob xdg-open die Zuordnung kennt)
    const QString lower = path.toLower();
    if (lower.endsWith(".exe") || lower.endsWith(".com"))
        return QProcess::startDetached("nocta-run", {"--open", path});
    return QDesktopServices::openUrl(QUrl::fromLocalFile(path));
}
