// Beliebte Apps mit eigener Installation (D-054): Steam (Debian contrib), Claude, ChatGPT,
// ArtCraft Launcher (Herstellerquellen). Die Installation läuft in einem Terminalfenster
// (nocta-steam-install bzw. nocta-app-install), weil sudo das Passwort braucht.
#pragma once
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
            if (installed(e)) {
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
    struct Entry { QString id, name, summary, cmd; };
    static QList<Entry> entries() {
        return {
            {"steam", "Steam", "Spiele von Valve, mit Proton für Windows-Spiele", "steam"},
            {"claude", "Claude", "KI von Anthropic · offizielle Linux-App (Beta)", "claude-desktop"},
            {"chatgpt", "ChatGPT", "KI von OpenAI · offizielle Linux-App (Vorschau)", "chatgpt"},
            {"artcraft", "ArtCraft", "Launcher für PhotoCraft, FilmCraft und die Craft-Apps", "artcraft-launcher"},
        };
    }
    static QStringList path() {
        QStringList p = qEnvironmentVariable("PATH").split(':', Qt::SkipEmptyParts);
        p << "/usr/games";
        return p;
    }
    static bool installed(const Entry &e) { return !QStandardPaths::findExecutable(e.cmd, path()).isEmpty(); }
};
