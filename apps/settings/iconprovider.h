// App-Icons für QML: image://appicon/<Name> liefert das Icon aus dem Theme (Nocta, dann hicolor)
// oder aus /usr/share/pixmaps, auch als SVG (braucht qt6-svg-plugins). Ohne Treffer ein leeres
// Bild, die Oberfläche blendet das Icon dann aus.
#pragma once
#include <QFile>
#include <QIcon>
#include <QQuickImageProvider>

class AppIconProvider : public QQuickImageProvider {
public:
    AppIconProvider() : QQuickImageProvider(QQuickImageProvider::Pixmap) {
        if (QIcon::themeName().isEmpty() || QIcon::themeName() == "hicolor") QIcon::setThemeName("Nocta");
        QIcon::setFallbackThemeName("hicolor");
    }

    QPixmap requestPixmap(const QString &id, QSize *size, const QSize &requested) override {
        const int px = requested.isValid() && requested.width() > 0 ? requested.width() : 32;
        const QString name = id.section('/', -1);
        QIcon icon = name.isEmpty() ? QIcon() : QIcon::fromTheme(name);
        if (icon.isNull()) {
            for (const char *ext : {".png", ".svg"}) {
                const QString p = QStringLiteral("/usr/share/pixmaps/") + name + ext;
                if (QFile::exists(p)) { icon = QIcon(p); break; }
            }
        }
        QPixmap pm = icon.isNull() ? QPixmap() : icon.pixmap(px, px);
        if (size) *size = pm.size();
        return pm;
    }
};
