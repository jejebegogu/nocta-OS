// Brücke zu nocta-sysconf (systemweite, privilegierte Einstellungen, D-020).
// Lesen läuft ohne Rechte; Setzen ruft `nocta-sysconf set KEY WERT` asynchron auf, weil
// dahinter eine Polkit-Abfrage (Administrator-Passwort) stehen kann.
#pragma once
#include "i18n.h"
#include <QJsonDocument>
#include <QObject>
#include <QProcess>
#include <QSet>
#include <QTimeZone>
#include <QTimer>
#include <QVariantList>
#include <functional>

class SysConf : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantList settings READ settings NOTIFY changed)
    Q_PROPERTY(bool available READ available NOTIFY changed)
    Q_PROPERTY(QStringList busy READ busy NOTIFY busyChanged)
public:
    using QObject::QObject;
    QVariantList settings() const { return m_settings; }
    bool available() const { return m_available; }
    QStringList busy() const { return QStringList(m_busy.begin(), m_busy.end()); }

    // Zeitzonen für die Auswahlliste (IANA-Namen aus der Zeitzonendatenbank des Systems)
    Q_INVOKABLE QVariantList timezones() const {
        QVariantList out;
        for (const QByteArray &id : QTimeZone::availableTimeZoneIds()) {
            const QString s = QString::fromUtf8(id);
            if (!s.contains('/') && s != QLatin1String("UTC")) continue; // Altlasten wie "EST5EDT" weglassen
            out << QVariantMap{{"value", s}, {"label", QString(s).replace('_', ' ')}};
        }
        return out;
    }

    // Läuft im Hintergrund (D-236), die Werte kommen mit changed()
    Q_INVOKABLE void refresh() { read([] {}); }

    // Ergebnis kommt über finished(key, code, meldung); code wie nocta-sysconf:
    // 0 ok, 2 ungültig, 1 Anwenden fehlgeschlagen, 126 keine Berechtigung.
    Q_INVOKABLE void set(const QString &key, const QString &value) {
        if (m_busy.contains(key)) return;
        m_busy.insert(key);
        emit busyChanged();
        auto *p = new QProcess(this);
        connect(p, &QProcess::finished, this, [this, p, key](int code, QProcess::ExitStatus st) {
            if (st != QProcess::NormalExit) code = 1;
            QString msg = QString::fromUtf8(p->readAllStandardError()).trimmed();
            if (code == 126 && msg.isEmpty()) msg = nocta::tr("Keine Berechtigung – das Administrator-Passwort wurde nicht bestätigt.");
            p->deleteLater();
            read([this, key, code, msg] {
                m_busy.remove(key);
                emit busyChanged();
                emit finished(key, code, msg);
            });
        });
        connect(p, &QProcess::errorOccurred, this, [this, p, key](QProcess::ProcessError e) {
            if (e != QProcess::FailedToStart) return;
            p->deleteLater();
            m_busy.remove(key);
            emit busyChanged();
            emit finished(key, 1, nocta::tr("nocta-sysconf konnte nicht gestartet werden."));
        });
        p->start(program(), {"set", key, value});
    }
signals:
    void changed();
    void busyChanged();
    void finished(const QString &key, int code, const QString &message);

private:
    void read(std::function<void()> then) {
        auto *p = new QProcess(this);
        const quint64 turn = ++m_turn;
        const auto finish = [this, p, then, turn](bool ok) {
            // Nur die jüngste Abfrage zählt, eine ältere kennt den neuen Wert vielleicht noch nicht
            if (turn == m_turn) {
                m_available = ok;
                m_settings = ok ? QJsonDocument::fromJson(p->readAllStandardOutput()).toVariant().toMap().value("settings").toList()
                                : QVariantList{};
                emit changed();
            }
            p->deleteLater();
            then();
        };
        connect(p, &QProcess::finished, this, [finish](int code, QProcess::ExitStatus how) {
            finish(how == QProcess::NormalExit && code == 0);
        });
        connect(p, &QProcess::errorOccurred, this, [finish](QProcess::ProcessError e) {
            if (e == QProcess::FailedToStart) finish(false);
        });
        QTimer::singleShot(30000, p, [p] { p->kill(); });
        p->start(program(), {"get"});
    }
    static QString program() {
        const QString env = qEnvironmentVariable("NOCTA_SYSCONF");
        return env.isEmpty() ? QStringLiteral("nocta-sysconf") : env;
    }
    QVariantList m_settings;
    bool m_available = false;
    QSet<QString> m_busy;
    quint64 m_turn = 0;
};
