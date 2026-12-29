// Brücke zu nocta-install (Backend des Kern-Threads, Schnittstelle siehe D-026).
//   disks  → Plattenliste (synchron, lesend)
//   check  → Plan prüfen, Plan über stdin, schreibt nichts
//   run    → Installation; Plan über stdin (Passwort landet nie in einer Datei oder Befehlszeile),
//            Fortschritt als JSON-Zeilen auf stdout
// Das Backend holt sich Rechte selbst über pkexec (polkit-Aktion org.nocta.install).
#pragma once
#include "i18n.h"
#include <QDir>
#include <QJsonDocument>
#include <QJsonObject>
#include <QFile>
#include <QObject>
#include <QProcess>
#include <QTimeZone>
#include <QVariantList>

class Installer : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantList disks READ disks NOTIFY disksChanged)
    Q_PROPERTY(QString diskError READ diskError NOTIFY disksChanged)
    Q_PROPERTY(bool canEncrypt READ canEncrypt NOTIFY disksChanged)
    Q_PROPERTY(bool running READ running NOTIFY progressChanged)
    Q_PROPERTY(QString step READ step NOTIFY progressChanged)
    Q_PROPERTY(int percent READ percent NOTIFY progressChanged)
    Q_PROPERTY(QString message READ message NOTIFY progressChanged)
    Q_PROPERTY(QString error READ error NOTIFY progressChanged)
    Q_PROPERTY(bool done READ done NOTIFY progressChanged)
public:
    using QObject::QObject;
    QVariantList disks() const { return m_disks; }
    QString diskError() const { return m_diskError; }
    bool canEncrypt() const { return m_canEncrypt; }
    bool running() const { return m_proc != nullptr; }
    QString step() const { return m_step; }
    int percent() const { return m_percent; }
    QString message() const { return m_message; }
    QString error() const { return m_error; }
    bool done() const { return m_done; }

    Q_INVOKABLE void refreshDisks() {
        QProcess p;
        p.start(program(), {"disks"});
        if (!p.waitForStarted(3000)) {
            m_disks.clear();
            m_diskError = nocta::tr("nocta-install wurde nicht gefunden.");
        } else if (!p.waitForFinished(15000) || p.exitStatus() != QProcess::NormalExit || p.exitCode() != 0) {
            m_disks.clear();
            const QString err = stripName(p.readAllStandardError());
            m_diskError = err.isEmpty() ? nocta::tr("Die Festplatten konnten nicht gelesen werden.") : err;
        } else {
            const QJsonObject o = QJsonDocument::fromJson(p.readAllStandardOutput()).object();
            m_disks = o.value("disks").toArray().toVariantList();
            m_canEncrypt = o.value("can_encrypt").toBool();
            m_diskError.clear();
        }
        emit disksChanged();
    }

    // Ergebnis über checked(ok, meldungen): ok=false bei Exit ≠ 0, Meldungen aus "error"/"warnings"
    Q_INVOKABLE void check(const QVariantMap &plan) {
        auto *p = new QProcess(this);
        connect(p, &QProcess::finished, this, [this, p](int code, QProcess::ExitStatus st) {
            const QJsonObject o = QJsonDocument::fromJson(p->readAllStandardOutput()).object();
            QStringList msgs;
            for (const auto &w : o.value("warnings").toArray()) msgs << w.toString();
            if (o.contains("error")) msgs.prepend(o.value("error").toString());
            const QString err = stripName(p->readAllStandardError());
            const bool ok = st == QProcess::NormalExit && code == 0;
            if (!ok && msgs.isEmpty()) msgs << (err.isEmpty() ? nocta::tr("Der Plan wurde abgelehnt.") : err);
            p->deleteLater();
            emit checked(ok, msgs);
        });
        connect(p, &QProcess::errorOccurred, this, [this, p](QProcess::ProcessError e) {
            if (e != QProcess::FailedToStart) return;
            p->deleteLater();
            emit checked(false, {nocta::tr("nocta-install wurde nicht gefunden.")});
        });
        p->start(program(), {"check"});
        p->write(QJsonDocument(QJsonObject::fromVariantMap(plan)).toJson(QJsonDocument::Compact));
        p->closeWriteChannel();
    }

    Q_INVOKABLE void run(const QVariantMap &plan) {
        if (m_proc) return;
        m_step = QStringLiteral("start");
        m_percent = 0;
        m_message.clear();
        m_error.clear();
        m_done = false;
        m_buf.clear();
        m_proc = new QProcess(this);
        connect(m_proc, &QProcess::readyReadStandardOutput, this, [this] {
            m_buf += m_proc->readAllStandardOutput();
            int nl;
            while ((nl = m_buf.indexOf('\n')) >= 0) {
                feed(m_buf.left(nl));
                m_buf.remove(0, nl + 1);
            }
        });
        connect(m_proc, &QProcess::finished, this, [this](int code, QProcess::ExitStatus st) {
            if (!m_buf.trimmed().isEmpty()) feed(m_buf);
            m_buf.clear();
            if (!m_done && m_error.isEmpty()) {
                const QString err = stripName(m_proc->readAllStandardError());
                m_error = code == 126 ? nocta::tr("Keine Berechtigung – das Administrator-Passwort wurde nicht bestätigt.")
                        : st != QProcess::NormalExit ? nocta::tr("Die Installation wurde abgebrochen.")
                        : !err.isEmpty() ? err
                        : nocta::tr("Die Installation ist ohne Meldung beendet worden (Code %1).").arg(code);
            }
            m_proc->deleteLater();
            m_proc = nullptr;
            emit progressChanged();
        });
        connect(m_proc, &QProcess::errorOccurred, this, [this](QProcess::ProcessError e) {
            if (e != QProcess::FailedToStart) return;
            m_error = nocta::tr("nocta-install wurde nicht gefunden.");
            m_proc->deleteLater();
            m_proc = nullptr;
            emit progressChanged();
        });
        m_proc->start(program(), {"run"});
        m_proc->write(QJsonDocument(QJsonObject::fromVariantMap(plan)).toJson(QJsonDocument::Compact));
        m_proc->write("\n");
        m_proc->closeWriteChannel();
        emit progressChanged();
    }

    // Eine Fortschrittszeile verarbeiten (öffentlich für den Test)
    void feed(const QByteArray &line) {
        const QJsonObject o = QJsonDocument::fromJson(line.trimmed()).object();
        if (o.isEmpty()) return;
        if (o.contains("error")) {
            m_error = o.value("error").toString();
        } else {
            m_step = o.value("step").toString(m_step);
            m_percent = qBound(0, o.value("percent").toInt(m_percent), 100);
            if (o.contains("message")) m_message = o.value("message").toString();
            if (m_step == QLatin1String("done")) m_done = true;
        }
        emit progressChanged();
    }

    // Zeitzonen (IANA) für die Auswahl
    Q_INVOKABLE QVariantList timezones() const {
        QVariantList out;
        for (const QByteArray &id : QTimeZone::availableTimeZoneIds()) {
            const QString s = QString::fromUtf8(id);
            if (!s.contains('/') || s.startsWith(QLatin1String("Etc/")) || s.startsWith(QLatin1String("SystemV/"))) continue;
            out << QVariantMap{{"value", s}, {"label", QString(s).replace('_', ' ')}};
        }
        return out;
    }

    // Tastaturbelegungen aus der XKB-Regeldatei (Abschnitt "! layout"), deutsche zuerst
    Q_INVOKABLE QVariantList keyboards() const {
        QVariantList out, first;
        QFile f(QStringLiteral("/usr/share/X11/xkb/rules/evdev.lst"));
        if (!f.open(QIODevice::ReadOnly | QIODevice::Text)) return out;
        bool in = false;
        while (!f.atEnd()) {
            const QString l = QString::fromUtf8(f.readLine()).trimmed();
            if (l.startsWith('!')) { in = l == QLatin1String("! layout"); continue; }
            if (!in || l.isEmpty()) continue;
            const int sp = l.indexOf(' ');
            if (sp < 0) continue;
            const QVariantMap m{{"value", l.left(sp)}, {"label", l.mid(sp).trimmed()}};
            if (l.left(sp) == QLatin1String("de") || l.left(sp) == QLatin1String("ch") || l.left(sp) == QLatin1String("at"))
                first << m;
            else
                out << m;
        }
        return first + out;
    }

    // Im Live-System gilt die gewählte Tastaturbelegung sofort. Sonst entstünden die Passwörter hier mit
    // einer anderen Belegung, als beim Start der Platte und bei der Anmeldung gilt. In einem installierten
    // Nocta (Installation auf eine zweite Platte) bleibt die eigene Einstellung unberührt.
    Q_INVOKABLE void setKeyboard(const QString &layout) {
        if (!QDir(QStringLiteral("/run/nocta-live")).exists() && !qEnvironmentVariableIsSet("NOCTA_SYSCONF")) return;
        const QString env = qEnvironmentVariable("NOCTA_SYSCONF");
        QProcess::startDetached(env.isEmpty() ? QStringLiteral("nocta-sysconf") : env, {"set", "input.keyboard_layout", layout});
    }

    // Neustart nach der Installation (logind, wie im Store)
    // Der Installer spricht ab der Auswahl die Sprache, in der Nocta installiert wird
    Q_INVOKABLE void setLanguage(const QString &locale) {
        nocta::setLanguage(locale);
        emit languageChanged();
    }
    Q_INVOKABLE void reboot() { QProcess::startDetached(QStringLiteral("systemctl"), {"reboot"}); }

signals:
    void languageChanged();
    void disksChanged();
    void progressChanged();
    void checked(bool ok, const QStringList &messages);

private:
    // „nocta-install: Meldung“ → „Meldung“ (letzte nicht leere Zeile von stderr)
    static QString stripName(const QByteArray &err) {
        QString s = QString::fromUtf8(err).trimmed();
        s = s.mid(s.lastIndexOf('\n') + 1);
        if (s.startsWith(QLatin1String("nocta-install: "))) s = s.mid(15);
        return s;
    }
    static QString program() {
        const QString env = qEnvironmentVariable("NOCTA_INSTALL");
        return env.isEmpty() ? QStringLiteral("nocta-install") : env;
    }
    QVariantList m_disks;
    QString m_diskError;
    bool m_canEncrypt = false;
    QProcess *m_proc = nullptr;
    QByteArray m_buf;
    QString m_step, m_message, m_error;
    int m_percent = 0;
    bool m_done = false;
};
