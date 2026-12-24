// Brücke zu nocta-ctl (gemeinsames Backend mit dem Kontrollzentrum, siehe nocta-shell).
#pragma once
#include <QJsonDocument>
#include <QObject>
#include <QProcess>
#include <QStandardPaths>
#include <QVariantMap>

class Ctl : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantMap state READ state NOTIFY stateChanged)
    Q_PROPERTY(bool available READ available NOTIFY stateChanged)
public:
    using QObject::QObject;
    QVariantMap state() const { return m_state; }
    bool available() const { return m_available; }

    // Zustand neu lesen (synchron, nocta-ctl braucht wenige Millisekunden)
    Q_INVOKABLE void refresh() {
        QProcess p;
        p.start(program(), {"state"});
        m_available = p.waitForFinished(3000) && p.exitStatus() == QProcess::NormalExit && p.exitCode() == 0;
        m_state = m_available ? QJsonDocument::fromJson(p.readAllStandardOutput()).toVariant().toMap() : QVariantMap{};
        emit stateChanged();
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
            return {{"ok", false}, {"error", QStringLiteral("nocta-ctl antwortet nicht")}};
        const auto doc = QJsonDocument::fromJson(p.readAllStandardOutput());
        if (!doc.isObject())
            return {{"ok", false}, {"error", QStringLiteral("nocta-ctl: keine Antwort")}};
        return doc.toVariant().toMap();
    }
    // Wie run, aber im Hintergrund (für Langsames wie WLAN-Verbinden); `input` geht auf stdin
    // (z. B. ein Passwort, das nicht in der Prozessliste stehen soll). Ergebnis über done(tag, …).
    Q_INVOKABLE void runAsync(const QString &tag, const QStringList &args, const QString &input = QString()) {
        auto *p = new QProcess(this);
        connect(p, &QProcess::finished, this, [this, p, tag](int, QProcess::ExitStatus) {
            const auto doc = QJsonDocument::fromJson(p->readAllStandardOutput());
            emit done(tag, doc.isObject() ? doc.toVariant().toMap()
                                          : QVariantMap{{"ok", false}, {"error", QStringLiteral("nocta-ctl: keine Antwort")}});
            p->deleteLater();
        });
        connect(p, &QProcess::errorOccurred, this, [this, p, tag](QProcess::ProcessError e) {
            if (e != QProcess::FailedToStart) return;
            emit done(tag, {{"ok", false}, {"error", QStringLiteral("nocta-ctl nicht gefunden")}});
            p->deleteLater();
        });
        p->start(program(), args);
        p->write((input + "\n").toUtf8());
        p->closeWriteChannel();
    }
    // Programm unabhängig starten (z. B. die Druckerverwaltung); false, wenn es fehlt
    Q_INVOKABLE bool launch(const QString &program) { return QProcess::startDetached(program, {}); }
    Q_INVOKABLE bool launchWith(const QString &program, const QStringList &args) { return QProcess::startDetached(program, args); }
    Q_INVOKABLE bool installed(const QString &program) { return !QStandardPaths::findExecutable(program).isEmpty(); }
signals:
    void stateChanged();
    void done(const QString &tag, const QVariantMap &result);

private:
    static QString program() {
        const QString env = qEnvironmentVariable("NOCTA_CTL");
        return env.isEmpty() ? QStringLiteral("nocta-ctl") : env;
    }
    QVariantMap m_state;
    bool m_available = false;
};
