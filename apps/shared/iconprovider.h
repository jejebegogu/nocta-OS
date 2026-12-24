// App-Icons für QML: image://appicon/<Name> liefert das Icon aus dem Theme (Nocta, dann hicolor)
// oder aus /usr/share/pixmaps, auch als SVG (braucht qt6-svg-plugins). Passt der Name nicht direkt
// (z. B. Prozessname „foot“), wird über die Desktop-Einträge gesucht: Desktop-ID,
// StartupWMClass oder Programmname aus Exec → Icon. Ohne Treffer ein 1×1-Bild, die Oberfläche
// zeigt dann ihren Ersatz (implicitWidth ≤ 1).
#pragma once
#include <QDir>
#include <QFile>
#include <QHash>
#include <QSettings>
#include <QStandardPaths>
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
        if (icon.isNull() && !name.isEmpty()) {
            const QString viaDesktop = desktopIcon(name);
            if (!viaDesktop.isEmpty()) icon = viaDesktop.startsWith('/') ? QIcon(viaDesktop) : QIcon::fromTheme(viaDesktop);
        }
        if (icon.isNull()) {
            for (const char *ext : {".png", ".svg"}) {
                const QString p = QStringLiteral("/usr/share/pixmaps/") + name + ext;
                if (QFile::exists(p)) { icon = QIcon(p); break; }
            }
        }
        // Ohne Treffer 1×1 durchsichtig statt leer: Qt meldet sonst bei jedem Abruf eine Warnung;
        // die Oberfläche erkennt das an implicitWidth ≤ 1
        QPixmap pm = icon.isNull() ? QPixmap() : icon.pixmap(px, px);
        if (pm.isNull()) { pm = QPixmap(1, 1); pm.fill(Qt::transparent); }
        if (size) *size = pm.size();
        return pm;
    }

private:
    QHash<QString, QString> m_desktop; // Name → Icon-Feld (leer = kein Eintrag), zwischengespeichert

    QString desktopIcon(const QString &name) {
        if (m_desktop.contains(name)) return m_desktop.value(name);
        QString found;
        const QStringList dirs = QStandardPaths::standardLocations(QStandardPaths::ApplicationsLocation);
        for (const QString &d : dirs) {
            const QStringList files = QDir(d).entryList({"*.desktop"}, QDir::Files);
            for (const QString &f : files) {
                QFile file(d + "/" + f);
                if (!file.open(QIODevice::ReadOnly | QIODevice::Text)) continue;
                QString icon, wm, bin;
                bool main = false;
                while (!file.atEnd()) {
                    const QString line = QString::fromUtf8(file.readLine()).trimmed();
                    if (line.startsWith('[')) { main = line == "[Desktop Entry]"; continue; }
                    if (!main) continue;
                    if (line.startsWith("Icon=")) icon = line.mid(5);
                    else if (line.startsWith("StartupWMClass=")) wm = line.mid(15);
                    else if (line.startsWith("Exec=")) bin = line.mid(5).section(' ', 0, 0).section('/', -1);
                }
                const QString id = f.chopped(8);
                for (const QString &c : {id, wm, bin}) {
                    if (!c.isEmpty() && c.compare(name, Qt::CaseInsensitive) == 0 && !icon.isEmpty()) { found = icon; break; }
                }
                if (!found.isEmpty()) break;
            }
            if (!found.isEmpty()) break;
        }
        m_desktop.insert(name, found);
        return found;
    }
};
