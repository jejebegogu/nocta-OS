#include "properties.h"
#include "fs.h"
#include "i18n.h"
#include <QDateTime>
#include <QDir>
#include <QElapsedTimer>
#include <QFile>
#include <QFileInfo>
#include <QImageReader>
#include <QLocale>
#include <QMimeDatabase>
#include <fts.h>
#include <sys/stat.h>

Properties::Properties(QObject *parent) : QObject(parent) { m_pool.setMaxThreadCount(1); }

Properties::~Properties() {
    stop();
    m_pool.waitForDone();
}

void Properties::stop() {
    if (m_cancel) *m_cancel = true;
    m_cancel.reset();
}

static QLocale locale() { return nocta::german() ? QLocale(QLocale::German) : QLocale(); }

QString Properties::exactBytes(qint64 b) {
    const QString exact = QString(nocta::tr("%1 Byte")).arg(locale().toString(b));
    return b < 1024 ? exact : Fs::humanBytes(b) + " (" + exact + ")";
}

Properties::Total Properties::measure(const QStringList &paths, const std::atomic<bool> &cancel, const std::function<void(const Total &)> &progress) {
    Total t;
    QElapsedTimer since;
    since.start();
    for (const QString &path : paths) {
        QByteArray p = QFile::encodeName(path);
        char *const roots[] = {p.data(), nullptr};
        FTS *tree = fts_open(roots, FTS_PHYSICAL | FTS_XDEV | FTS_NOCHDIR, nullptr);
        if (!tree) { ++t.unreadable; continue; }
        while (FTSENT *e = fts_read(tree)) {
            if (cancel) break;
            switch (e->fts_info) {
            case FTS_D: if (e->fts_level > 0) ++t.folders; break;
            case FTS_DP: break;
            case FTS_DNR: case FTS_ERR: case FTS_NS: ++t.unreadable; break;
            default:
                ++t.files;
                if (S_ISREG(e->fts_statp->st_mode)) t.bytes += e->fts_statp->st_size;
            }
            if (progress && since.elapsed() > 200) { progress(t); since.restart(); }
        }
        fts_close(tree);
        if (cancel) break;
    }
    return t;
}

void Properties::report(const Total &t, bool finished) {
    const auto n = [](qint64 v, const QString &one, const QString &many) { return v == 1 ? one : many.arg(locale().toString(v)); };
    QStringList parts{n(t.files, nocta::tr("1 Datei"), nocta::tr("%1 Dateien")), n(t.folders, nocta::tr("1 Ordner"), nocta::tr("%1 Ordner"))};
    if (t.unreadable) parts << n(t.unreadable, nocta::tr("1 nicht lesbar"), nocta::tr("%1 nicht lesbar"));
    emit total(exactBytes(t.bytes), parts.join(", "), finished);
}

static QString when(const QDateTime &t) {
    if (!t.isValid()) return {};
    const QDateTime l = t.toLocalTime();
    const qint64 days = l.date().daysTo(QDate::currentDate());
    const QString text = locale().toString(l, nocta::german() ? "d. MMMM yyyy, HH:mm:ss" : "MMMM d, yyyy, HH:mm:ss");
    return days == 0 ? QString(nocta::tr("Heute, %1")).arg(text) : days == 1 ? QString(nocta::tr("Gestern, %1")).arg(text) : text;
}

QVariantMap Properties::describe(const QStringList &paths) {
    stop();
    if (paths.isEmpty()) return {};
    QVariantList rows;
    const auto row = [&rows](const QString &label, const QString &value) {
        if (!value.isEmpty()) rows << QVariantMap{{"label", label}, {"value", value}};
    };
    const bool one = paths.size() == 1;
    const QFileInfo fi(paths.first());
    const bool folder = one && fi.isDir();
    const bool counting = folder || !one;
    const QString link = one && fi.isSymLink() ? fi.symLinkTarget() : QString();

    if (one) {
        const QMimeType mime = QMimeDatabase().mimeTypeForFile(fi);
        row(nocta::tr("Art"), folder ? nocta::tr("Ordner") : link.isEmpty() || fi.exists() ? mime.comment() : nocta::tr("Verknüpfung ins Leere"));
        row(nocta::tr("Verknüpft mit"), link);
        // isDir folgt der Verknüpfung, gezählt wird dann am Ziel
        if (!folder && fi.exists()) row(nocta::tr("Größe"), exactBytes(fi.size()));
        if (mime.name().startsWith("image/")) {
            const QSize s = QImageReader(fi.filePath()).size(); // liest nur den Kopf
            if (s.isValid()) row(nocta::tr("Maße"), QString("%1 × %2").arg(s.width()).arg(s.height()));
        }
        row(nocta::tr("Ort"), fi.absolutePath());
        row(nocta::tr("Geändert"), when(fi.lastModified()));
        row(nocta::tr("Erstellt"), when(fi.birthTime()));
        if (fi.exists()) {
            QStringList can;
            if (fi.isReadable()) can << nocta::tr("Lesen");
            if (fi.isWritable()) can << nocta::tr("Schreiben");
            if (!folder && fi.isExecutable()) can << nocta::tr("Ausführen");
            row(nocta::tr("Du darfst"), can.isEmpty() ? nocta::tr("Nichts") : can.join(", "));
            row(nocta::tr("Besitzer"), fi.owner());
        }
    } else {
        QStringList dirs;
        for (const QString &p : paths) dirs << QFileInfo(p).absolutePath();
        dirs.removeDuplicates();
        if (dirs.size() == 1) row(nocta::tr("Ort"), dirs.first());
    }

    if (counting) {
        auto cancel = m_cancel = std::make_shared<std::atomic<bool>>(false);
        const QStringList at = folder ? QStringList{fi.canonicalFilePath()} : paths;
        m_pool.start([this, cancel, at] {
            const auto send = [this, cancel](const Total &t, bool finished) {
                // Der Destruktor wartet auf den Thread, danach verfällt, was noch in der Schlange steht
                QMetaObject::invokeMethod(this, [this, cancel, t, finished] { if (!*cancel) report(t, finished); }, Qt::QueuedConnection);
            };
            const Total t = measure(at, *cancel, [&](const Total &now) { send(now, false); });
            if (!*cancel) send(t, true);
        });
    }
    return {{"name", one ? Fs::nameOf(paths.first()) : QString(nocta::tr("%1 Objekte")).arg(paths.size())},
            {"path", one ? fi.absoluteFilePath() : QString()},
            {"kind", one ? Fs().kind(paths.first()) : QString("other")},
            {"ext", one && !folder ? fi.suffix() : QString()},
            {"rows", rows}, {"counting", counting}};
}
