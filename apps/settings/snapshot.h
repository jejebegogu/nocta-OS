// Brücke zu nocta-snapshot (Wiederherstellungspunkte auf Btrfs, D-024). Alle Aufrufe laufen
// asynchron, weil nocta-snapshot sich die Rechte über pkexec holt (Passwortabfrage).
//   list → {"snapshots":[{id, kind, date, description, pre, cleanup}]}
//   create BESCHREIBUNG → {"id":N}
//   restore ID → {"ok":true,"reboot_required":true,…}
#pragma once
#include "i18n.h"
#include <QJsonDocument>
#include <QJsonObject>
#include <QObject>
#include <QProcess>
#include <QVariantList>

class Snapshots : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantList list READ list NOTIFY changed)
    Q_PROPERTY(bool loaded READ loaded NOTIFY changed)
    Q_PROPERTY(QString busy READ busy NOTIFY busyChanged)
    Q_PROPERTY(QString error READ error NOTIFY busyChanged)
    Q_PROPERTY(bool rebootRequired READ rebootRequired NOTIFY busyChanged)
public:
    using QObject::QObject;
    QVariantList list() const { return m_list; }
    bool loaded() const { return m_loaded; }
    QString busy() const { return m_busy; }
    QString error() const { return m_error; }
    bool rebootRequired() const { return m_reboot; }

    Q_INVOKABLE void refresh() {
        call("list", {"list"}, [this](const QJsonObject &o) {
            m_list = o.value("snapshots").toVariant().toList();
            std::reverse(m_list.begin(), m_list.end()); // neueste zuerst
            m_loaded = true;
            emit changed();
        });
    }
    Q_INVOKABLE void create(const QString &description) {
        call("create", {"create", description}, [this](const QJsonObject &) { refresh(); });
    }
    Q_INVOKABLE void restore(int id) {
        call("restore", {"restore", QString::number(id)}, [this](const QJsonObject &o) {
            m_reboot = o.value("reboot_required").toBool();
            emit busyChanged();
            refresh();
        });
    }
    Q_INVOKABLE void reboot() { QProcess::startDetached(QStringLiteral("systemctl"), {"reboot"}); }

signals:
    void changed();
    void busyChanged();

private:
    template <typename F> void call(const QString &what, const QStringList &args, F done) {
        if (!m_busy.isEmpty()) return;
        m_busy = what;
        m_error.clear();
        emit busyChanged();
        auto *p = new QProcess(this);
        connect(p, &QProcess::finished, this, [this, p, done](int code, QProcess::ExitStatus st) {
            const QByteArray out = p->readAllStandardOutput();
            QString err = QString::fromUtf8(p->readAllStandardError()).trimmed();
            err = err.mid(err.lastIndexOf('\n') + 1);
            if (err.startsWith(QLatin1String("nocta-snapshot: "))) err = err.mid(16);
            p->deleteLater();
            m_busy.clear();
            if (st != QProcess::NormalExit || code != 0) {
                m_error = code == 126 ? nocta::tr("Keine Berechtigung – das Administrator-Passwort wurde nicht bestätigt.")
                        : !err.isEmpty() ? err : nocta::tr("nocta-snapshot ist fehlgeschlagen (Code %1).").arg(code);
                emit busyChanged();
                return;
            }
            emit busyChanged();
            done(QJsonDocument::fromJson(out).object());
        });
        connect(p, &QProcess::errorOccurred, this, [this, p](QProcess::ProcessError e) {
            if (e != QProcess::FailedToStart) return;
            p->deleteLater();
            m_busy.clear();
            m_error = nocta::tr("nocta-snapshot wurde nicht gefunden.");
            emit busyChanged();
        });
        p->start(program(), args);
    }
    static QString program() {
        const QString env = qEnvironmentVariable("NOCTA_SNAPSHOT");
        return env.isEmpty() ? QStringLiteral("nocta-snapshot") : env;
    }
    QVariantList m_list;
    bool m_loaded = false;
    bool m_reboot = false;
    QString m_busy, m_error;
};
