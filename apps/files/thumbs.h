// Vorschaubilder (D-225): image://thumb/<Schlüssel> aus Fs::thumb(). Fotos liest Qt, alles andere und
// Videos ffmpeg. Fertige liegen im gemeinsamen Zwischenspeicher aller Programme (~/.cache/thumbnails,
// freedesktop). Alles in eigenen Threads; was aus dem Bild gescrollt ist, wird nicht mehr begonnen.
#pragma once
#include <QImage>
#include <QQuickAsyncImageProvider>
#include <QThreadPool>
#include <atomic>

namespace thumbs {
QString key(const QString &path, qint64 changed); // Änderungszeit im Schlüssel: Geändertes lädt neu
QString pathOf(const QString &key);
bool wanted(const QString &kind, const QString &path);
QImage make(const QString &path, bool video, const std::atomic<bool> &cancel); // höchstens 256 px, sonst leer
QImage framed(const QImage &img, const QSize &box, bool video);                // runde Ecken, Lichtkante, Abspielzeichen
}

class ThumbProvider : public QQuickAsyncImageProvider {
public:
    ThumbProvider();
    ~ThumbProvider() override;
    QQuickImageResponse *requestImageResponse(const QString &id, const QSize &size) override;

private:
    QThreadPool m_pool;
};
