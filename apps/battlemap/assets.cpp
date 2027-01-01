#include "assets.h"
#include "i18n.h"
#include <QBuffer>
#include <QCryptographicHash>
#include <QDir>
#include <QFileInfo>
#include <QHash>
#include <QImageReader>
#include <QJsonDocument>
#include <QMutex>
#include <QPainter>
#include <QPainterPath>
#include <QRegularExpression>
#include <QStandardPaths>
#include <archive.h>
#include <archive_entry.h>

namespace assets {
QString dir() {
    static const QString d = [] {
        const QString p = QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation) + "/nocta/battlemap";
        QDir().mkpath(p + "/bilder");
        return p;
    }();
    return d;
}
bool okId(const QString &id) {
    static const QRegularExpression re("\\A[0-9a-f]{40}\\.[a-z0-9]{1,5}\\z");
    return re.match(id).hasMatch();
}
QString path(const QString &id) { return okId(id) ? dir() + "/bilder/" + id : QString(); }

static bool put(const QString &id, const QByteArray &data) {
    const QString p = path(id);
    if (QFileInfo(p).size() == data.size() && QFile::exists(p)) return true;
    QFile f(p + ".neu");
    if (!f.open(QIODevice::WriteOnly) || f.write(data) != data.size()) return false;
    f.close();
    QFile::remove(p);
    return QFile::rename(p + ".neu", p);
}
QString add(const QByteArray &data, const QString &) {
    QBuffer b;
    b.setData(data);
    b.open(QIODevice::ReadOnly);
    QImageReader r(&b);
    const QString type = QString::fromLatin1(r.format()).toLower(); // am Inhalt erkannt, die Endung kann lügen
    if (!r.canRead() || type.isEmpty() || !r.size().isValid()) return {};
    const QString id = QString::fromLatin1(QCryptographicHash::hash(data, QCryptographicHash::Sha1).toHex()) + "." + (type == "jpeg" ? "jpg" : type);
    return okId(id) && put(id, data) ? id : QString();
}
QString add(const QImage &img) {
    QByteArray b;
    QBuffer buf(&b);
    buf.open(QIODevice::WriteOnly);
    img.save(&buf, "PNG", 90);
    return add(b, "png");
}
QString addFile(const QString &file) {
    QFile f(file);
    return f.open(QIODevice::ReadOnly) ? add(f.readAll(), {}) : QString();
}
Info info(const QString &id) {
    static QHash<QString, Info> known;
    if (const auto it = known.constFind(id); it != known.constEnd()) return *it;
    Info i;
    QImageReader r(path(id));
    r.setAutoTransform(true);
    i.size = r.size();
    if (r.transformation() & QImageIOHandler::TransformationRotate90) i.size.transpose();
    i.anim = r.supportsAnimation() && r.imageCount() != 1;
    if (!i.size.isValid()) return i;
    const QImage small = r.read();
    i.opaque = true;
    if (small.hasAlphaChannel()) // Ecken durchsichtig: schon freigestellt
        for (const QPoint p : {QPoint(0, 0), QPoint(small.width() - 1, 0), QPoint(0, small.height() - 1), QPoint(small.width() - 1, small.height() - 1)})
            if (qAlpha(small.pixel(p)) < 200) i.opaque = false;
    known.insert(id, i);
    return i;
}
void clean(const QStringList &used) {
    QDir d(dir() + "/bilder");
    for (const QString &f : d.entryList(QDir::Files)) if (!used.contains(f)) d.remove(f);
}

static bool entry(archive *a, const QString &name, const QByteArray &data, bool pack) {
    archive_write_zip_set_compression_store(a);
    if (pack) archive_write_zip_set_compression_deflate(a);
    archive_entry *e = archive_entry_new();
    archive_entry_set_pathname(e, name.toUtf8().constData());
    archive_entry_set_size(e, data.size());
    archive_entry_set_filetype(e, AE_IFREG);
    archive_entry_set_perm(e, 0644);
    const bool ok = archive_write_header(a, e) == ARCHIVE_OK && archive_write_data(a, data.constData(), data.size()) == data.size();
    archive_entry_free(e);
    return ok;
}
QString writeFile(const QString &file, const State &s) {
    const QString tmp = file + ".teil";
    archive *a = archive_write_new();
    archive_write_set_format_zip(a);
    QString err;
    if (archive_write_open_filename(a, QFile::encodeName(tmp).constData()) != ARCHIVE_OK) err = QString::fromUtf8(archive_error_string(a));
    if (err.isEmpty() && !entry(a, "battlemap.json", QJsonDocument(toJson(s)).toJson(QJsonDocument::Compact), true)) err = QString::fromUtf8(archive_error_string(a));
    for (const QString &id : s.assets()) {
        if (!err.isEmpty()) break;
        QFile f(path(id));
        if (!f.open(QIODevice::ReadOnly)) { err = nocta::tr("Ein Bild fehlt: ") + id; break; }
        if (!entry(a, "bilder/" + id, f.readAll(), false)) err = QString::fromUtf8(archive_error_string(a));
    }
    if (archive_write_close(a) != ARCHIVE_OK && err.isEmpty()) err = QString::fromUtf8(archive_error_string(a));
    archive_write_free(a);
    if (err.isEmpty() && ::rename(QFile::encodeName(tmp).constData(), QFile::encodeName(file).constData()) != 0) err = qt_error_string();
    if (!err.isEmpty()) QFile::remove(tmp);
    return err;
}
QString readFile(const QString &file, State *s) {
    archive *a = archive_read_new();
    archive_read_support_format_zip(a);
    QString err;
    QByteArray json;
    if (archive_read_open_filename(a, QFile::encodeName(file).constData(), 1 << 16) != ARCHIVE_OK) err = QString::fromUtf8(archive_error_string(a));
    archive_entry *e = nullptr;
    int r = ARCHIVE_OK;
    while (err.isEmpty() && (r = archive_read_next_header(a, &e)) == ARCHIVE_OK) {
        const QString name = QString::fromUtf8(archive_entry_pathname(e));
        const QString id = name.startsWith("bilder/") ? name.mid(7) : QString();
        if (name != "battlemap.json" && !okId(id)) continue; // Fremdes nie auf die Platte
        QByteArray data;
        char buf[1 << 16];
        la_ssize_t n;
        while ((n = archive_read_data(a, buf, sizeof buf)) > 0) {
            data.append(buf, n);
            if (data.size() > qint64(1) << 30) { n = -1; break; }
        }
        if (n < 0) { err = nocta::tr("Die Datei ist beschädigt."); break; }
        if (id.isEmpty()) json = data;
        else if (QString::fromLatin1(QCryptographicHash::hash(data, QCryptographicHash::Sha1).toHex()) != id.section('.', 0, 0)) err = nocta::tr("Die Datei ist beschädigt.");
        else if (!put(id, data)) err = nocta::tr("Kein Platz mehr auf der Festplatte?");
    }
    if (err.isEmpty() && r != ARCHIVE_EOF) err = nocta::tr("Die Datei ist beschädigt.");
    archive_read_free(a);
    if (err.isEmpty() && !fromJson(QJsonDocument::fromJson(json).object(), s)) err = nocta::tr("Das ist keine Battlemap-Datei, oder sie stammt aus einer neueren Fassung.");
    return err;
}
} // namespace assets

QImage TokenImages::requestImage(const QString &id, QSize *size, const QSize &want) {
    const QString file = id.section('?', 0, 0), how = id.section('?', 1);
    QImageReader r(assets::path(file));
    r.setAutoTransform(true);
    QImage i = r.read();
    if (i.isNull()) { i = QImage(64, 64, QImage::Format_ARGB32_Premultiplied); i.fill(QColor(255, 255, 255, 40)); }
    const int most = qBound(32, qMax(want.width(), want.height()) > 0 ? qMax(want.width(), want.height()) : 1024, 2048);
    if (how.contains('r')) {
        const int n = qMin(i.width(), i.height());
        i = i.copy((i.width() - n) / 2, (i.height() - n) / 2, n, n);
    }
    if (qMax(i.width(), i.height()) > most) i = i.scaled(most, most, Qt::KeepAspectRatio, Qt::SmoothTransformation);
    i = i.convertToFormat(QImage::Format_ARGB32_Premultiplied);
    if (how.contains('r')) {
        QImage c(i.size(), QImage::Format_ARGB32_Premultiplied);
        c.fill(Qt::transparent);
        QPainter p(&c);
        p.setRenderHint(QPainter::Antialiasing);
        QPainterPath path;
        path.addEllipse(QRectF(c.rect()).adjusted(.5, .5, -.5, -.5));
        p.setBrush(i);
        p.setPen(Qt::NoPen);
        p.drawPath(path);
        const double w = c.width() * 0.035;
        p.setBrush(Qt::NoBrush);
        p.setPen(QPen(QColor(12, 18, 22), w));
        p.drawEllipse(QRectF(c.rect()).adjusted(w / 2, w / 2, -w / 2, -w / 2));
        p.end();
        i = c;
    }
    if (how.contains('g'))
        for (int y = 0; y < i.height(); ++y) {
            auto *l = reinterpret_cast<QRgb *>(i.scanLine(y));
            for (int x = 0; x < i.width(); ++x) { const int g = qGray(l[x]) * 6 / 10; l[x] = qRgba(g, g, g, qAlpha(l[x])); }
        }
    if (size) *size = i.size();
    return i;
}
