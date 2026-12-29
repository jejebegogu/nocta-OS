#include "thumbs.h"
#include "fs.h"
#include <QCryptographicHash>
#include <QDateTime>
#include <QDir>
#include <QElapsedTimer>
#include <QFileInfo>
#include <QImageReader>
#include <QPainter>
#include <QPainterPath>
#include <QProcess>
#include <QSaveFile>
#include <QStandardPaths>
#include <QThread>
#include <QUrl>
#include <algorithm>
#include <memory>

static constexpr int kSize = 256;                   // „large“ der freedesktop-Spezifikation
static constexpr qint64 kMaxImage = 200LL << 20;    // größere Bilder behalten ihr Symbol

QString thumbs::key(const QString &path, qint64 changed) {
    return QString::number(changed) + "/" + QString::fromLatin1(path.toUtf8().toBase64(QByteArray::Base64UrlEncoding | QByteArray::OmitTrailingEquals));
}

QString thumbs::pathOf(const QString &key) {
    return QString::fromUtf8(QByteArray::fromBase64(key.section('/', 1).toLatin1(), QByteArray::Base64UrlEncoding));
}

bool thumbs::wanted(const QString &kind, const QString &path) {
    if (kind == "video") return true;
    return kind == "image" && QFileInfo(path).size() <= kMaxImage;
}

static QString cacheDir() { return QStandardPaths::writableLocation(QStandardPaths::GenericCacheLocation) + "/thumbnails"; }

// ffmpeg für Videos und Bildarten, die Qt nicht kennt (WebP, HEIC, AVIF)
static QImage viaFfmpeg(const QString &path, const QStringList &seek, const std::atomic<bool> &cancel) {
    QProcess p;
    p.setStandardErrorFile(QProcess::nullDevice());
    p.start("ffmpeg", QStringList{"-nostdin", "-v", "error", "-threads", "1", "-protocol_whitelist", "file"} + seek
        // file: davor, sonst wäre „a:b.mp4“ eine Adresse
        + QStringList{"-i", "file:" + path, "-an", "-sn", "-dn", "-frames:v", "1", "-vf",
                      QString("scale=w='min(%1,iw)':h='min(%1,ih)':force_original_aspect_ratio=decrease").arg(kSize), "-f", "image2pipe", "-c:v", "png", "pipe:1"}, QIODevice::ReadOnly);
    QElapsedTimer t;
    t.start();
    while (p.state() != QProcess::NotRunning && !p.waitForFinished(100))
        if (cancel || t.elapsed() > 10000 || p.error() == QProcess::FailedToStart) {
            p.kill();
            p.waitForFinished(1000);
            return {};
        }
    return QImage::fromData(p.readAllStandardOutput(), "PNG");
}

QImage thumbs::make(const QString &path, bool video, const std::atomic<bool> &cancel) {
    const QFileInfo fi(path);
    if (!fi.isReadable() || !fi.isFile()) return {};
    const QString mtime = QString::number(fi.lastModified().toSecsSinceEpoch());
    const QString uri = QString::fromLatin1(QUrl::fromLocalFile(fi.canonicalFilePath()).toEncoded());
    const QString cached = cacheDir() + "/large/" + QString::fromLatin1(QCryptographicHash::hash(uri.toUtf8(), QCryptographicHash::Md5).toHex()) + ".png";
    const bool store = !fi.canonicalFilePath().startsWith(QFileInfo(cacheDir()).canonicalFilePath() + "/") || !QFileInfo::exists(cacheDir());
    if (store) {
        QImageReader r(cached, "png");
        if (r.canRead() && r.text("Thumb::MTime") == mtime)
            if (const QImage img = r.read(); !img.isNull()) return img;
    }
    if (cancel) return {};
    QImage img;
    bool small = false;
    if (video) {
        // Ganz am Anfang ist oft alles schwarz. Kürzere Videos haben bei Sekunde 3 nichts mehr
        img = viaFfmpeg(path, {"-ss", "3"}, cancel);
        if (img.isNull() && !cancel) img = viaFfmpeg(path, {}, cancel);
    } else {
        QImageReader r(path);
        r.setDecideFormatFromContent(true);
        r.setAutoTransform(true);
        const QSize s = r.size();
        small = s.isValid() && s.width() <= kSize && s.height() <= kSize;
        if (s.isValid() && !small) r.setScaledSize(s.scaled(kSize, kSize, Qt::KeepAspectRatio).expandedTo(QSize(1, 1)));
        img = r.read();
        if (img.isNull() && !cancel) img = viaFfmpeg(path, {}, cancel);
        if (img.width() > kSize || img.height() > kSize) img = img.scaled(kSize, kSize, Qt::KeepAspectRatio, Qt::SmoothTransformation);
    }
    if (img.isNull() || !store || small || cancel) return img;
    QDir().mkpath(QFileInfo(cached).path());
    for (const QString &d : {cacheDir(), cacheDir() + "/large"}) QFile::setPermissions(d, QFile::ReadOwner | QFile::WriteOwner | QFile::ExeOwner);
    img.setText("Thumb::URI", uri);
    img.setText("Thumb::MTime", mtime);
    img.setText("Software", "nocta-files");
    QSaveFile f(cached);
    if (f.open(QIODevice::WriteOnly)) {
        f.setPermissions(QFile::ReadOwner | QFile::WriteOwner);
        if (img.save(&f, "PNG")) f.commit();
    }
    return img;
}

QImage thumbs::framed(const QImage &img, const QSize &size, bool video) {
    if (img.isNull()) return {};
    // Kleines nicht aufblasen, Pixelbilder und Symbole blieben sonst nur Matsch
    const QSize fit = img.width() <= size.width() && img.height() <= size.height() ? img.size() : img.size().scaled(size, Qt::KeepAspectRatio).expandedTo(QSize(1, 1));
    QImage out(size, QImage::Format_ARGB32_Premultiplied);
    out.fill(Qt::transparent);
    const QRectF box((size.width() - fit.width()) / 2, (size.height() - fit.height()) / 2, fit.width(), fit.height());
    QPainter p(&out);
    p.setRenderHints(QPainter::Antialiasing | QPainter::SmoothPixmapTransform);
    const qreal r = std::min({size.height() * 0.09, box.width() / 2, box.height() / 2});
    QPainterPath shape;
    shape.addRoundedRect(box, r, r);
    p.setClipPath(shape);
    p.drawImage(box, fit == img.size() ? img : img.scaled(fit, Qt::IgnoreAspectRatio, Qt::SmoothTransformation));
    p.setClipping(false);
    if (!img.hasAlphaChannel()) {
        p.setPen(QPen(QColor(255, 255, 255, 60), 1));
        p.drawRoundedRect(box.adjusted(.5, .5, -.5, -.5), r, r);
    }
    if (video) {
        const QPointF c = box.center();
        const qreal d = std::min(size.height(), fit.width()) * 0.19;
        p.setPen(Qt::NoPen);
        p.setBrush(QColor(0, 0, 0, 140));
        p.drawEllipse(c, d, d);
        p.setBrush(Qt::white);
        p.drawPolygon(QPolygonF{c + QPointF(-d * .32, -d * .5), c + QPointF(d * .55, 0), c + QPointF(-d * .32, d * .5)});
    }
    return out;
}

namespace {
class Response : public QQuickImageResponse {
public:
    explicit Response(QThreadPool *pool, const QString &path, const QSize &box) {
        pool->start([cancel = m_cancel, path, box, this] {
            QImage img;
            if (!*cancel) {
                const bool video = Fs().kind(path) == "video";
                img = thumbs::framed(thumbs::make(path, video, *cancel), box, video);
            }
            m_image = img;
            emit finished(); // erst danach räumt QML die Antwort weg, auch nach cancel()
        });
    }
    QQuickTextureFactory *textureFactory() const override { return QQuickTextureFactory::textureFactoryForImage(m_image); }
    QString errorString() const override { return m_image.isNull() ? QStringLiteral("keine Vorschau") : QString(); }
    void cancel() override { *m_cancel = true; }

private:
    std::shared_ptr<std::atomic<bool>> m_cancel = std::make_shared<std::atomic<bool>>(false);
    QImage m_image;
};
}

ThumbProvider::ThumbProvider() { m_pool.setMaxThreadCount(std::clamp(QThread::idealThreadCount() / 2, 1, 4)); }
ThumbProvider::~ThumbProvider() { m_pool.waitForDone(); }

QQuickImageResponse *ThumbProvider::requestImageResponse(const QString &id, const QSize &size) {
    return new Response(&m_pool, thumbs::pathOf(id), size.expandedTo(QSize(16, 16)).boundedTo(QSize(kSize, kSize)));
}
