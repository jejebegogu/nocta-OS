// Brücke zu nocta-ctl (gemeinsames Backend mit dem Kontrollzentrum, siehe nocta-shell).
#pragma once
#include <QJsonDocument>
#include <QObject>
#include <QProcess>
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
signals:
    void stateChanged();

private:
    static QString program() {
        const QString env = qEnvironmentVariable("NOCTA_CTL");
        return env.isEmpty() ? QStringLiteral("nocta-ctl") : env;
    }
    QVariantMap m_state;
    bool m_available = false;
};
