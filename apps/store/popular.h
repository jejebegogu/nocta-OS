// Beliebte Apps mit eigener Installation (D-054): Steam (Debian contrib), Claude, ChatGPT,
// ArtCraft Launcher (Herstellerquellen), Discord, Spotify, Obsidian, OBS Studio, GIMP, Azahar (Flathub, D-044) und
// WhatsApp als Web-App (D-057, keine offizielle Linux-App). Installiert und entfernt wird im
// App-Center selbst über `nocta-app-install --json` (Fortschritt als JSON-Zeilen, Passwort
// über pkexec); nur Steam läuft im Terminal (nocta-steam-install fragt Lizenz und Passwort).
#pragma once
#include "i18n.h"
#include "appactions.h"
#include <QFile>
#include <QJsonDocument>
#include <QJsonObject>
#include <QObject>
#include <QProcess>
#include <QStandardPaths>
#include <QVariantList>
#include <QVariantMap>

class Popular : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantList apps READ apps NOTIFY changed)
public:
    explicit Popular(QObject *parent = nullptr) : QObject(parent) {
        // Echte Symbole (D-057): erst die zwischengespeicherten, dann im Hintergrund nachladen
        readBrands({}, false);
        readBrands({"fetch"}, true);
    }

    QVariantList apps() const {
        QVariantList out;
        for (const auto &e : entries()) {
            QVariantMap m;
            m["id"] = e.id;
            m["name"] = e.name;
            m["summary"] = e.summary;
            const bool inst = installed(e);
            m["installed"] = inst;
            m["desktop"] = inst ? desktopOf(e) : QString();
            // Herstellersymbol (zwischengespeichert), sonst Icon-Name aus dem Theme
            m["icon"] = m_brand.value(e.id).toString().isEmpty() ? e.icon : m_brand.value(e.id).toString();
            // Steam braucht Terminal (Lizenz, Passwort), WhatsApp ist Teil von Nocta
            m["terminal"] = e.id == "steam";
            m["removable"] = e.id != "steam" && e.id != "whatsapp";
            out << m;
        }
        return out;
    }

    // Startet eine installierte App; Steam ohne Installation: Installation im Terminal.
    Q_INVOKABLE bool open(const QString &id) {
        for (const auto &e : entries()) {
            if (e.id != id) continue;
            bool ok;
            const QString desk = desktopOf(e);
            if (installed(e) && !desk.isEmpty()) {
                ok = AppActions().launch(desk);
            } else if (installed(e) && !e.flatpak.isEmpty()) {
                ok = QProcess::startDetached("flatpak", {"run", e.flatpak});
            } else if (installed(e)) {
                ok = QProcess::startDetached(QStandardPaths::findExecutable(e.cmd, path()), {});
            } else if (e.id == "steam") {
                // Nocta-Terminal (D-140), foot nur als Rückfall
                const QString title = nocta::tr("%1 installieren").arg(e.name);
                ok = QProcess::startDetached("nocta-terminal", {"--title", title, "-e", "/usr/bin/nocta-steam-install"})
                     || QProcess::startDetached("foot", {"--title", title, "/usr/bin/nocta-steam-install"});
            } else {
                ok = false;
            }
            emit changed();
            return ok;
        }
        return false;
    }
    Q_INVOKABLE void refresh() { emit changed(); }

signals:
    void changed();

private:
    QVariantMap m_brand;
    // nocta-ctl icons [fetch] → {"claude": "/…/claude.png", "steam": null, …}
    void readBrands(const QStringList &args, bool async) {
        auto *p = new QProcess(this);
        connect(p, &QProcess::finished, this, [this, p] {
            const auto doc = QJsonDocument::fromJson(p->readAllStandardOutput());
            if (doc.isObject() && doc.object().toVariantMap() != m_brand) {
                m_brand = doc.object().toVariantMap();
                emit changed();
            }
            p->deleteLater();
        });
        p->start(qEnvironmentVariable("NOCTA_CTL", "nocta-ctl"), QStringList{"icons"} + args);
        if (!async) p->waitForFinished(2000);
    }
    struct Entry { QString id, name, summary, cmd, flatpak, icon; };
    static QList<Entry> entries() {
        return {
            {"steam", "Steam", nocta::tr("Spiele von Valve, mit Proton für Windows-Spiele"), "steam", {}, "steam"},
            {"discord", "Discord", nocta::tr("Chat und Sprachkanäle · von Flathub"), {}, "com.discordapp.Discord", "com.discordapp.Discord"},
            {"spotify", "Spotify", nocta::tr("Musik und Podcasts · von Flathub"), {}, "com.spotify.Client", "com.spotify.Client"},
            {"whatsapp", "WhatsApp", nocta::tr("WhatsApp Web als eigenes Fenster (keine offizielle Linux-App)"), "nocta-webapp", {}, "nocta-whatsapp"},
            {"obsidian", "Obsidian", nocta::tr("Notizen in Markdown · von Flathub"), {}, "md.obsidian.Obsidian", "md.obsidian.Obsidian"},
            {"obs", "OBS Studio", nocta::tr("Aufnehmen und streamen · von Flathub"), {}, "com.obsproject.Studio", "com.obsproject.Studio"},
            {"gimp", "GIMP", nocta::tr("Bildbearbeitung · von Flathub"), {}, "org.gimp.GIMP", "org.gimp.GIMP"},
            {"azahar", "Azahar", nocta::tr("Nintendo-3DS-Emulator · von Flathub"), {}, "org.azahar_emu.Azahar", "org.azahar_emu.Azahar"},
            {"claude", "Claude", nocta::tr("KI von Anthropic · offizielle Linux-App (Beta)"), "claude-desktop", {}, "claude-desktop"},
            {"chatgpt", "ChatGPT", nocta::tr("KI von OpenAI · offizielle Linux-App (Vorschau)"), "chatgpt", {}, "chatgpt"},
            {"artcraft", "ArtCraft", nocta::tr("Launcher für PhotoCraft, FilmCraft und die Craft-Apps"), "artcraft-launcher", {}, "artcraft-launcher"},
        };
    }
    // Flatpak-App installiert? Exportierte Desktop-Einträge (Konto oder System) reichen als Beleg.
    static bool flatpakInstalled(const QString &id) {
        const QString file = "/exports/share/applications/" + id + ".desktop";
        const QString user = QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation) + "/flatpak" + file;
        return QFile::exists(user) || QFile::exists("/var/lib/flatpak" + file);
    }
    static QStringList path() {
        QStringList p = qEnvironmentVariable("PATH").split(':', Qt::SkipEmptyParts);
        p << "/usr/games";
        return p;
    }
    static QString desktopOf(const Entry &e) {
        AppActions a;
        if (e.id == "whatsapp") {
            const QString d = "/usr/share/applications/nocta-whatsapp.desktop";
            return QFile::exists(d) ? d : QString();
        }
        if (!e.flatpak.isEmpty()) return a.desktopForFlatpak(e.flatpak);
        return a.desktopForCommand(e.cmd);
    }
    static bool installed(const Entry &e) {
        if (!e.flatpak.isEmpty()) return flatpakInstalled(e.flatpak);
        return !QStandardPaths::findExecutable(e.cmd, path()).isEmpty();
    }
};
