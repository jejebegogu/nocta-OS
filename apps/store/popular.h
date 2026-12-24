// Beliebte Apps mit eigener Installation (D-054): Steam (Debian contrib), Claude, ChatGPT,
// ArtCraft Launcher (Herstellerquellen), Discord, Spotify, Obsidian (Flathub, D-044) und
// WhatsApp als Web-App (D-057, keine offizielle Linux-App). Die Installation läuft in einem
// Terminalfenster (nocta-steam-install bzw. nocta-app-install): sudo braucht das Passwort,
// flatpak zeigt die Berechtigungen.
#pragma once
#include <QFile>
#include <QObject>
#include <QProcess>
#include <QStandardPaths>
#include <QVariantList>
#include <QVariantMap>

class Popular : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantList apps READ apps NOTIFY changed)
public:
    explicit Popular(QObject *parent = nullptr) : QObject(parent) {}

    QVariantList apps() const {
        QVariantList out;
        for (const auto &e : entries()) {
            QVariantMap m;
            m["id"] = e.id;
            m["name"] = e.name;
            m["summary"] = e.summary;
            m["installed"] = installed(e);
            out << m;
        }
        return out;
    }

    // Installiert oder (wenn schon da) startet die App.
    Q_INVOKABLE bool open(const QString &id) {
        for (const auto &e : entries()) {
            if (e.id != id) continue;
            bool ok;
            if (e.id == "whatsapp") {
                ok = QProcess::startDetached("nocta-webapp", {"whatsapp"});
            } else if (installed(e) && !e.flatpak.isEmpty()) {
                ok = QProcess::startDetached("flatpak", {"run", e.flatpak});
            } else if (installed(e)) {
                ok = QProcess::startDetached(QStandardPaths::findExecutable(e.cmd, path()), {});
            } else {
                const QString script = e.id == "steam" ? "/usr/bin/nocta-steam-install" : "/usr/bin/nocta-app-install";
                QStringList args{"--title", e.name + " installieren", script};
                if (e.id != "steam") args << e.id;
                ok = QProcess::startDetached("foot", args);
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
    struct Entry { QString id, name, summary, cmd, flatpak; };
    static QList<Entry> entries() {
        return {
            {"steam", "Steam", "Spiele von Valve, mit Proton für Windows-Spiele", "steam", {}},
            {"discord", "Discord", "Chat und Sprachkanäle · von Flathub", {}, "com.discordapp.Discord"},
            {"spotify", "Spotify", "Musik und Podcasts · von Flathub", {}, "com.spotify.Client"},
            {"whatsapp", "WhatsApp", "WhatsApp Web als eigenes Fenster (keine offizielle Linux-App)", "nocta-webapp", {}},
            {"obsidian", "Obsidian", "Notizen in Markdown · von Flathub", {}, "md.obsidian.Obsidian"},
            {"claude", "Claude", "KI von Anthropic · offizielle Linux-App (Beta)", "claude-desktop", {}},
            {"chatgpt", "ChatGPT", "KI von OpenAI · offizielle Linux-App (Vorschau)", "chatgpt", {}},
            {"artcraft", "ArtCraft", "Launcher für PhotoCraft, FilmCraft und die Craft-Apps", "artcraft-launcher", {}},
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
    static bool installed(const Entry &e) {
        if (!e.flatpak.isEmpty()) return flatpakInstalled(e.flatpak);
        return !QStandardPaths::findExecutable(e.cmd, path()).isEmpty();
    }
};
