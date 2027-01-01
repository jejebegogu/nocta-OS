// Brücke zu nocta-ctl (gemeinsames Backend mit dem Kontrollzentrum, siehe nocta-shell).
#pragma once
#include "i18n.h"
#include <QJsonDocument>
#include <QJsonObject>
#include <QObject>
#include <QElapsedTimer>
#include <QHash>
#include <QPointer>
#include <QProcess>
#include <QDir>
#include <QStandardPaths>
#include <QTimer>
#include <QUrl>
#include <QVariantMap>
#include <memory>

class Ctl : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantMap state READ state NOTIFY stateChanged)
    Q_PROPERTY(bool available READ available NOTIFY stateChanged)
    Q_PROPERTY(bool loading READ loading NOTIFY stateChanged)
public:
    using QObject::QObject;
    // Ein laufendes WLAN-Verbinden überlebt das Schließen des Fensters: Nur nocta-ctl selbst räumt ein
    // Profil mit falschem Passwort wieder weg
    ~Ctl() override {
        for (QProcess *p : findChildren<QProcess *>(QStringLiteral("wifi-connect"))) {
            p->disconnect();
            p->setParent(nullptr);
        }
    }
    QVariantMap state() const { return m_state; }
    bool available() const { return m_available; }
    bool loading() const { return m_loading; } // noch nie eine Antwort

    // Zustand neu lesen und darauf warten, höchstens 3 s. Dauert es länger, kommt er nach
    // (stateChanged); der letzte bekannte Zustand bleibt so lange stehen (D-237).
    Q_INVOKABLE void refresh() {
        // Eine laufende Abfrage hat vielleicht noch den alten Wert gelesen
        if (QProcess *old = m_reader) {
            m_reader = nullptr;
            old->disconnect(this);
            connect(old, &QProcess::finished, old, &QObject::deleteLater);
            old->kill();
        }
        read();
        if (QPointer<QProcess> p = m_reader) p->waitForFinished(3000);
    }
    // Regelmäßige Abfrage, ohne das Fenster aufzuhalten. Immer nur eine zugleich, und danach viermal so
    // lange Pause, wie sie gedauert hat: Ein gebremster Rechner hätte sonst nur noch damit zu tun (D-237).
    Q_INVOKABLE void poll() {
        if (m_reader || (m_idle.isValid() && m_idle.elapsed() < 4 * m_took)) return;
        read();
    }
    // Wert setzen, danach Zustand neu lesen; false, wenn das Backend es ablehnt
    Q_INVOKABLE bool set(const QString &key, const QString &value) {
        QProcess p;
        p.start(program(), {"set", key, value});
        const bool ok = p.waitForFinished(5000) && p.exitCode() == 0;
        refresh();
        return ok;
    }
    // Beliebiger nocta-ctl-Aufruf mit JSON-Antwort auf stdout (z. B. „outputs apply …“).
    // Ohne lesbare Antwort: {ok: false, error: …}
    Q_INVOKABLE QVariantMap run(const QStringList &args) {
        QProcess p;
        p.start(program(), args);
        if (!p.waitForFinished(10000))
            return {{"ok", false}, {"error", nocta::tr("nocta-ctl antwortet nicht")}};
        const auto doc = QJsonDocument::fromJson(p.readAllStandardOutput());
        if (!doc.isObject())
            return {{"ok", false}, {"error", nocta::tr("nocta-ctl: keine Antwort")}};
        return doc.toVariant().toMap();
    }
    // Wie run, aber im Hintergrund (für Langsames wie WLAN-Verbinden); `input` geht auf stdin
    // (z. B. ein Passwort, das nicht in der Prozessliste stehen soll). Ergebnis über done(tag, …).
    Q_INVOKABLE void runAsync(const QString &tag, const QStringList &args, const QString &input = QString()) {
        auto *p = new QProcess(this);
        if (tag.startsWith(QLatin1String("wifi-connect:"))) p->setObjectName(QStringLiteral("wifi-connect"));
        connect(p, &QProcess::finished, this, [this, p, tag](int, QProcess::ExitStatus) {
            const auto doc = QJsonDocument::fromJson(p->readAllStandardOutput());
            emit done(tag, doc.isObject() ? doc.toVariant().toMap()
                                          : QVariantMap{{"ok", false}, {"error", nocta::tr("nocta-ctl: keine Antwort")}});
            p->deleteLater();
        });
        connect(p, &QProcess::errorOccurred, this, [this, p, tag](QProcess::ProcessError e) {
            if (e != QProcess::FailedToStart) return;
            emit done(tag, {{"ok", false}, {"error", nocta::tr("nocta-ctl nicht gefunden")}});
            p->deleteLater();
        });
        p->start(program(), args);
        p->write((input + "\n").toUtf8());
        p->closeWriteChannel();
    }
    // Wie runAsync, aber mit Zwischenfragen: Jede JSON-Zeile mit „event“ kommt sofort über
    // asked(tag, …), answer() schickt eine Zeile zurück, die letzte Zeile ist das Ergebnis (done).
    Q_INVOKABLE void converse(const QString &tag, const QStringList &args) {
        auto *p = new QProcess(this);
        m_talks[tag] = p;
        auto last = std::make_shared<QVariantMap>(QVariantMap{{"ok", false}, {"error", nocta::tr("nocta-ctl: keine Antwort")}});
        const auto lines = [this, p, tag, last] {
            while (p->canReadLine()) {
                const auto doc = QJsonDocument::fromJson(p->readLine());
                if (!doc.isObject()) continue;
                const QVariantMap v = doc.toVariant().toMap();
                if (v.contains("event")) emit asked(tag, v);
                else *last = v;
            }
        };
        connect(p, &QProcess::readyReadStandardOutput, this, lines);
        connect(p, &QProcess::finished, this, [this, p, tag, last, lines] {
            lines();
            m_talks.remove(tag);
            emit done(tag, *last);
            p->deleteLater();
        });
        connect(p, &QProcess::errorOccurred, this, [this, p, tag](QProcess::ProcessError e) {
            if (e != QProcess::FailedToStart) return;
            m_talks.remove(tag);
            emit done(tag, {{"ok", false}, {"error", nocta::tr("nocta-ctl nicht gefunden")}});
            p->deleteLater();
        });
        p->start(program(), args);
    }
    Q_INVOKABLE void answer(const QString &tag, const QString &text) {
        if (QProcess *p = m_talks.value(tag)) p->write((text + "\n").toUtf8());
    }
    // Klang probehören; ein noch laufender hört dabei auf. Leer = nur anhalten.
    // Fehler (z. B. „kein lesbarer Ton“) kommen über done("play", …).
    Q_INVOKABLE void play(const QStringList &args) {
        if (m_player) {
            // SIGTERM reicht bis zum Abspieler durch; das Objekt räumt sich nach dem Ende selbst weg
            m_player->disconnect(this);
            connect(m_player, &QProcess::finished, m_player, &QObject::deleteLater);
            m_player->terminate();
            m_player = nullptr;
        }
        if (args.isEmpty()) return;
        auto *p = m_player = new QProcess(this);
        connect(p, &QProcess::finished, this, [this, p] {
            m_player = nullptr;
            p->deleteLater();
            const auto doc = QJsonDocument::fromJson(p->readAllStandardOutput());
            emit done(QStringLiteral("play"), doc.isObject() ? doc.toVariant().toMap() : QVariantMap{{"ok", true}});
        });
        p->start(program(), args);
    }
    // Übliche Ordner für die Dateiauswahl, nur vorhandene: [{name, url}]
    Q_INVOKABLE QVariantList folders() const {
        QVariantList out;
        const auto add = [&out](const QString &name, QStandardPaths::StandardLocation where) {
            const QString dir = QStandardPaths::writableLocation(where);
            if (!dir.isEmpty() && QDir(dir).exists() && (where == QStandardPaths::HomeLocation || dir != QDir::homePath()))
                out << QVariantMap{{"name", name}, {"url", QUrl::fromLocalFile(dir)}};
        };
        add(nocta::tr("Musik"), QStandardPaths::MusicLocation);
        add(nocta::tr("Bilder"), QStandardPaths::PicturesLocation);
        add(nocta::tr("Downloads"), QStandardPaths::DownloadLocation);
        add(nocta::tr("Schreibtisch"), QStandardPaths::DesktopLocation);
        add(nocta::tr("Videos"), QStandardPaths::MoviesLocation);
        add(nocta::tr("Persönlicher Ordner"), QStandardPaths::HomeLocation);
        return out;
    }
    // Ordner mit der Dateiauswahl von Nocta wählen (nocta-files --pick, D-135). Antwort über
    // done(tag, {ok, path}); beim Abbrechen {ok: false} ohne error.
    Q_INVOKABLE void pickFolder(const QString &tag, const QString &title, const QString &start) {
        const QString env = qEnvironmentVariable("NOCTA_FILES");
        const QJsonObject ask{{"mode", "folder"}, {"title", title}, {"folder", start}};
        auto *p = new QProcess(this);
        connect(p, &QProcess::finished, this, [this, p, tag](int code) {
            const QString path = QJsonDocument::fromJson(p->readAllStandardOutput())["paths"][0].toString();
            const bool ok = code == 0 && !path.isEmpty();
            emit done(tag, ok ? QVariantMap{{"ok", true}, {"path", path}} : QVariantMap{{"ok", false}});
            p->deleteLater();
        });
        connect(p, &QProcess::errorOccurred, this, [this, p, tag](QProcess::ProcessError e) {
            if (e != QProcess::FailedToStart) return;
            emit done(tag, {{"ok", false}, {"error", nocta::tr("Dateiauswahl nicht gefunden")}});
            p->deleteLater();
        });
        p->start(env.isEmpty() ? QStringLiteral("nocta-files") : env,
                 {"--pick", QString::fromUtf8(QJsonDocument(ask).toJson(QJsonDocument::Compact))});
    }
    // Programm unabhängig starten (z. B. die Druckerverwaltung); false, wenn es fehlt
    Q_INVOKABLE bool launch(const QString &program) { return QProcess::startDetached(program, {}); }
    Q_INVOKABLE bool launchWith(const QString &program, const QStringList &args) { return QProcess::startDetached(program, args); }
    Q_INVOKABLE bool installed(const QString &program) { return !QStandardPaths::findExecutable(program).isEmpty(); }
signals:
    void stateChanged();
    void done(const QString &tag, const QVariantMap &result);
    void asked(const QString &tag, const QVariantMap &what);

private:
    void read() {
        auto *p = m_reader = new QProcess(this);
        m_clock.start();
        const auto finish = [this, p](bool ok) {
            if (m_reader != p) return;
            m_reader = nullptr;
            m_took = m_clock.elapsed();
            m_idle.start();
            m_available = ok;
            m_loading = false;
            m_state = ok ? QJsonDocument::fromJson(p->readAllStandardOutput()).toVariant().toMap() : QVariantMap{};
            p->deleteLater();
            emit stateChanged();
        };
        connect(p, &QProcess::finished, this, [finish](int code, QProcess::ExitStatus how) {
            finish(how == QProcess::NormalExit && code == 0);
        });
        connect(p, &QProcess::errorOccurred, this, [finish](QProcess::ProcessError e) {
            if (e == QProcess::FailedToStart) finish(false);
        });
        // Hängt nocta-ctl ganz, käme sonst nie wieder ein neuer Zustand
        QTimer::singleShot(30000, p, [p] { p->kill(); });
        p->start(program(), {"state", "settings"});
    }
    static QString program() {
        const QString env = qEnvironmentVariable("NOCTA_CTL");
        return env.isEmpty() ? QStringLiteral("nocta-ctl") : env;
    }
    QVariantMap m_state;
    bool m_available = false;
    bool m_loading = true;
    QProcess *m_player = nullptr;
    QProcess *m_reader = nullptr; // laufendes „nocta-ctl state“
    QElapsedTimer m_clock, m_idle; // seit Beginn der Abfrage, seit Ende der letzten
    qint64 m_took = 0;
    QHash<QString, QPointer<QProcess>> m_talks;
};
