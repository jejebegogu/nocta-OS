// Brücke zu nocta-winget (Windows-Programme aus dem offiziellen WinGet-Katalog, installiert
// über nocta-pe ohne Wine, D-032). Aufruf: nocta-winget --json search|show|install …
// Ausgabe: search = JSON-Liste, show = JSON-Objekt, install/update = JSON-Zeilen je Schritt
// ({"stage","progress","message"} bzw. {"error"}); die letzte Zeile (stage "done") kann
// "desktop" und "exec" der neuen App tragen. NOCTA_WINGET ersetzt das Programm (Tests).
// Geprüfte Programme (D-185) laufen über dasselbe Programm mit dem Vorsatz „verified“.
// Dieselbe Klasse bedient nocta-flatpak und nocta-app-install (beliebte Apps, D-054).
#pragma once
#include "i18n.h"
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
    Q_PROPERTY(QString desktop READ desktop NOTIFY changed)
    Q_PROPERTY(QVariantMap desktops READ desktops NOTIFY changed)
    Q_PROPERTY(bool canRemove READ canRemove CONSTANT)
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
    QString desktop() const { return m_desktop; }
    // Starter-Datei je Kennung, soweit die Quelle sie nennt (auch von früheren Installationen)
    QVariantMap desktops() const { return m_desktops; }
    bool canRemove() const { return m_canRemove; }

    // Aufrufform je Programm: nocta-app-install nimmt die ID ohne Verb und entfernt mit --remove;
    // nocta-winget kann (noch) nicht entfernen.
    void setVerbs(const QStringList &install, const QStringList &remove, bool canRemove) {
        m_installVerb = install;
        m_removeVerb = remove;
        m_canRemove = canRemove;
    }

    // Vorsatz für Suchen und Nachsehen, z. B. {"verified"}
    void setPrefix(const QStringList &prefix) { m_prefix = prefix; }

    Q_INVOKABLE bool search(const QString &q) { return run("search", m_prefix + QStringList{"search", q}, q); }
    Q_INVOKABLE bool show(const QString &id) { return run("show", m_prefix + QStringList{"show", id}, id); }
    Q_INVOKABLE bool install(const QString &id) { return run("install", m_installVerb + QStringList{id}, id); }
    Q_INVOKABLE bool remove(const QString &id) { return m_canRemove && run("remove", m_removeVerb + QStringList{id}, id); }
    // Was die Quelle bei einem Neustart als installiert meldet, ohne Programmaufruf (z. B. Flatpak-Exporte)
    Q_INVOKABLE void markInstalled(const QString &id, bool yes) {
        if (yes == m_installed.contains(id)) return;
        if (yes) m_installed << id; else m_installed.removeAll(id);
        emit changed();
    }
    // Dieselbe App über den anderen Weg installiert oder entfernt (Geprüft/WinGet teilen die Kennungen)
    void adopt(const WinGet &other, const QString &id, bool yes) {
        if (yes) m_desktops[id] = other.m_desktops.value(id); else m_desktops.remove(id);
        markInstalled(id, yes);
    }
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
        if (o.contains("desktop")) {
            // nocta-winget meldet nur den Dateinamen der Starter-Datei
            m_desktop = o["desktop"].toString();
            if (!m_desktop.isEmpty() && !m_desktop.startsWith('/')) {
                const QString name = m_desktop.endsWith(".desktop") ? m_desktop : m_desktop + ".desktop";
                m_desktop = QStandardPaths::locate(QStandardPaths::ApplicationsLocation, name);
            }
        }
        emit changed();
    }

signals:
    void changed();
    void finished(const QString &action, bool ok);

private:
    // Installationsstand aus einem Treffer übernehmen; Quellen ohne diese Angabe ändern nichts
    void learn(const QVariantMap &x) {
        const QString id = x.value("id").toString();
        if (id.isEmpty() || !x.contains("installed")) return;
        const bool yes = x.value("installed").toBool();
        if (yes && !m_installed.contains(id)) m_installed << id;
        if (!yes) m_installed.removeAll(id);
        const QString desk = x.value("desktop").toString();
        if (yes && !desk.isEmpty()) m_desktops[id] = desk;
        if (!yes) m_desktops.remove(id);
    }
    bool run(const QString &action, QStringList args, const QString &target) {
        if (!available() || m_proc) return false;
        m_action = action;
        m_target = target;
        m_error.clear();
        m_stage.clear();
        m_message.clear();
        m_progress = 0;
        m_desktop.clear();
        m_buf.clear();
        m_proc = new QProcess(this);
        args.prepend("--json");
        connect(m_proc, &QProcess::readyReadStandardOutput, this, [this] {
            m_buf += m_proc->readAllStandardOutput();
            if (m_action != "install" && m_action != "update" && m_action != "remove") return;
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
                for (const auto &x : std::as_const(m_results)) learn(x.toMap());
            } else if (m_action == "show" && ok) {
                const auto doc = QJsonDocument::fromJson(m_buf);
                m_detail = doc.isObject() ? doc.object().toVariantMap() : QVariantMap();
                ok = doc.isObject();
                if (ok) learn(m_detail);
            } else if (!m_buf.trimmed().isEmpty()) {
                feedLine(m_buf);
            }
            if (ok && m_action == "install" && !m_installed.contains(m_target)) m_installed << m_target;
            if (ok && m_action == "install" && !m_desktop.isEmpty()) m_desktops[m_target] = m_desktop;
            if (ok && m_action == "remove") {
                m_installed.removeAll(m_target);
                m_desktops.remove(m_target);
            }
            if (!ok && m_error.isEmpty())
                m_error = err.isEmpty() ? nocta::tr("%1 ist mit Fehler %2 beendet").arg(m_prog).arg(code) : QString::fromUtf8(err.split('\n').last());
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

    QString m_prog, m_bin, m_action, m_target, m_stage, m_message, m_error, m_desktop;
    QStringList m_prefix;
    QStringList m_installVerb{"install"}, m_removeVerb{"uninstall"};
    bool m_canRemove = false;
    QVariantList m_results;
    QVariantMap m_detail;
    QVariantMap m_desktops;
    QStringList m_installed;
    double m_progress = 0;
    QByteArray m_buf;
    QProcess *m_proc = nullptr;
};
