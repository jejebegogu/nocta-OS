// Brücke zu nocta-winget (Windows-Programme aus dem offiziellen WinGet-Katalog, installiert
// über nocta-pe ohne Wine, D-032). Aufruf: nocta-winget --json search|show|install …
// Ausgabe: search = JSON-Liste, show = JSON-Objekt, install/update = JSON-Zeilen je Schritt
// ({"stage","progress","message"} bzw. {"error"}). NOCTA_WINGET ersetzt das Programm (Tests).
#pragma once
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QObject>
#include <QProcess>
#include <QStandardPaths>
#include <QVariant>

class WinGet : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool available READ available CONSTANT)
    Q_PROPERTY(bool busy READ busy NOTIFY changed)
    Q_PROPERTY(QString action READ action NOTIFY changed)
    Q_PROPERTY(QString target READ target NOTIFY changed)
    Q_PROPERTY(QVariantList results READ results NOTIFY changed)
    Q_PROPERTY(QVariantMap detail READ detail NOTIFY changed)
    Q_PROPERTY(QString stage READ stage NOTIFY changed)
    Q_PROPERTY(double progress READ progress NOTIFY changed)
    Q_PROPERTY(QString message READ message NOTIFY changed)
    Q_PROPERTY(QString error READ error NOTIFY changed)
    Q_PROPERTY(QStringList installed READ installed NOTIFY changed)
public:
    // Gleiche JSON-Schnittstelle bedienen nocta-winget (Windows-Apps) und nocta-flatpak
    // (Flathub, D-044); prog/envVar wählen das Programm.
    explicit WinGet(QObject *parent = nullptr, const QString &prog = "nocta-winget", const char *envVar = "NOCTA_WINGET")
        : QObject(parent), m_prog(prog) {
        m_bin = qEnvironmentVariable(envVar);
        if (m_bin.isEmpty()) m_bin = QStandardPaths::findExecutable(prog);
    }
    bool available() const { return !m_bin.isEmpty(); }
    bool busy() const { return m_proc != nullptr; }
    QString action() const { return m_action; }
    QString target() const { return m_target; }
    QVariantList results() const { return m_results; }
    QVariantMap detail() const { return m_detail; }
    QString stage() const { return m_stage; }
    double progress() const { return m_progress; }
    QString message() const { return m_message; }
    QString error() const { return m_error; }
    QStringList installed() const { return m_installed; }

    Q_INVOKABLE bool search(const QString &q) { return run("search", {"search", q}, q); }
    Q_INVOKABLE bool show(const QString &id) { return run("show", {"show", id}, id); }
    Q_INVOKABLE bool install(const QString &id) { return run("install", {"install", id}, id); }
    Q_INVOKABLE bool refresh() { return run("update", {"update"}, ""); }

    // Eine Zeile Fortschritt verarbeiten (öffentlich für Tests)
    void feedLine(const QByteArray &line) {
        const auto doc = QJsonDocument::fromJson(line.trimmed());
        if (!doc.isObject()) return;
        const auto o = doc.object();
        if (o.contains("error")) m_error = o["error"].toString();
        if (o.contains("stage")) m_stage = o["stage"].toString();
        if (o.contains("progress")) m_progress = o["progress"].toDouble();
        if (o.contains("message")) m_message = o["message"].toString();
        emit changed();
    }

signals:
    void changed();
    void finished(const QString &action, bool ok);

private:
    bool run(const QString &action, QStringList args, const QString &target) {
        if (!available() || m_proc) return false;
        m_action = action;
        m_target = target;
        m_error.clear();
        m_stage.clear();
        m_message.clear();
        m_progress = 0;
        m_buf.clear();
        m_proc = new QProcess(this);
        args.prepend("--json");
        connect(m_proc, &QProcess::readyReadStandardOutput, this, [this] {
            m_buf += m_proc->readAllStandardOutput();
            if (m_action != "install" && m_action != "update") return;
            int nl;
            while ((nl = m_buf.indexOf('\n')) >= 0) {
                feedLine(m_buf.left(nl));
                m_buf.remove(0, nl + 1);
            }
        });
        connect(m_proc, &QProcess::finished, this, [this](int code, QProcess::ExitStatus st) {
            const QByteArray err = m_proc->readAllStandardError().trimmed();
            bool ok = st == QProcess::NormalExit && code == 0;
            if (m_action == "search" && ok) {
                const auto doc = QJsonDocument::fromJson(m_buf);
                m_results = doc.isArray() ? doc.array().toVariantList() : QVariantList();
                ok = doc.isArray();
            } else if (m_action == "show" && ok) {
                const auto doc = QJsonDocument::fromJson(m_buf);
                m_detail = doc.isObject() ? doc.object().toVariantMap() : QVariantMap();
                ok = doc.isObject();
                if (ok && m_detail.value("installed").toBool() && !m_installed.contains(m_target)) m_installed << m_target;
            } else if (!m_buf.trimmed().isEmpty()) {
                feedLine(m_buf);
            }
            if (ok && m_action == "install" && !m_installed.contains(m_target)) m_installed << m_target;
            if (!ok && m_error.isEmpty())
                m_error = err.isEmpty() ? QStringLiteral("%1 ist mit Fehler %2 beendet").arg(m_prog).arg(code) : QString::fromUtf8(err.split('\n').last());
            m_proc->deleteLater();
            m_proc = nullptr;
            const QString a = m_action;
            emit changed();
            emit finished(a, ok);
        });
        m_proc->start(m_bin, args);
        emit changed();
        return true;
    }

    QString m_prog, m_bin, m_action, m_target, m_stage, m_message, m_error;
    QVariantList m_results;
    QVariantMap m_detail;
    QStringList m_installed;
    double m_progress = 0;
    QByteArray m_buf;
    QProcess *m_proc = nullptr;
};
