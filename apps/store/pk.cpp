#include "i18n.h"
#include "pk.h"
#include <QDBusConnection>
#include <QDBusConnectionInterface>
#include <QDBusInterface>
#include <QDBusReply>
#include <QFile>
#include <QProcess>

static const char *SVC = "org.freedesktop.PackageKit";
static const char *TX = "org.freedesktop.PackageKit.Transaction";
// Filter-Bits (1 << PkFilterEnum): keine Entwicklungs-/Quellpakete, nur neueste, eigene Architektur
static constexpr quint64 F_NONE = 1ull << 1, F_NOT_DEV = 1ull << 5, F_NEWEST = 1ull << 16, F_ARCH = 1ull << 18, F_NOT_SOURCE = 1ull << 21;
static constexpr quint64 SEARCH_FILTER = F_NOT_DEV | F_NEWEST | F_ARCH | F_NOT_SOURCE;
static constexpr quint64 ONLY_TRUSTED = 1ull << 1;
// PkErrorEnum
static constexpr uint E_NOT_AUTHORIZED = 48;
// Paket nicht gefunden, Download gescheitert, keine Quelle mehr übrig, Update nicht gefunden
static bool staleList(uint code) { return code == 8 || code == 10 || code == 43 || code == 49; }

QString infoName(uint info) {
    static const char *n[] = {"unknown", "installed", "available", "low", "enhancement", "normal", "bugfix", "important", "security", "blocked"};
    return info < sizeof(n) / sizeof(*n) ? n[info] : "other";
}

QVariantMap parsePackageId(const QString &id, uint info, const QString &summary) {
    const QStringList p = id.split(';');
    const QString data = p.value(3);
    const bool inst = info == 1 || data == "installed" || data.startsWith("installed:") || data.startsWith("manual:") || data.startsWith("auto:");
    return {{"id", id}, {"name", p.value(0)}, {"version", p.value(1)}, {"arch", p.value(2)},
            {"repo", data}, {"summary", summary}, {"info", infoName(info)}, {"installed", inst}};
}

Pk::Pk(QObject *parent) : QObject(parent) {
    auto bus = QDBusConnection::systemBus();
    m_available = bus.isConnected() && bus.interface() &&
                  (bus.interface()->isServiceRegistered(SVC) || bus.interface()->activatableServiceNames().value().contains(SVC));
    m_poll.setInterval(250);
    connect(&m_poll, &QTimer::timeout, this, &Pk::pollProgress);
}

bool Pk::start(const QString &action, const QString &method, const QVariantList &args, const QString &target) {
    if (busy() || !m_available) return false;
    auto bus = QDBusConnection::systemBus();
    QDBusInterface pk(SVC, "/org/freedesktop/PackageKit", SVC, bus);
    QDBusReply<QDBusObjectPath> tx = pk.call("CreateTransaction");
    if (!tx.isValid()) { m_error = tx.error().message(); emit errorChanged(); return false; }
    m_tx = tx.value();
    const QString path = m_tx.path();
    bus.connect(SVC, path, TX, "Package", this, SLOT(onPackage(uint, QString, QString)));
    bus.connect(SVC, path, TX, "ErrorCode", this, SLOT(onErrorCode(uint, QString)));
    bus.connect(SVC, path, TX, "Finished", this, SLOT(onFinished(uint, uint)));
    bus.connect(SVC, path, TX, "UpdateDetail", this,
                SLOT(onUpdateDetail(QString, QStringList, QStringList, QStringList, QStringList, QStringList, uint, QString, QString, uint, QString, QString)));
    bus.connect(SVC, path, TX, "Details", this, SLOT(onDetails(QVariantMap)));
    bus.connect(SVC, path, TX, "RequireRestart", this, SLOT(onRequireRestart(uint, QString)));
    QDBusInterface t(SVC, path, TX, bus);
    t.call("SetHints", QStringList{"locale=" + nocta::localeName(), "interactive=true", "background=false"});
    m_action = action; m_target = target; m_pct = -1; m_errorCode = 0; m_collect.clear();
    if (!m_error.isEmpty()) { m_error.clear(); emit errorChanged(); }
    const QDBusMessage r = t.callWithArgumentList(QDBus::Block, method, args);
    if (r.type() == QDBusMessage::ErrorMessage) {
        m_error = r.errorMessage(); m_tx = {}; emit errorChanged(); emit busyChanged(); return false;
    }
    m_poll.start();
    emit busyChanged();
    emit progressChanged();
    return true;
}

bool Pk::search(const QString &text) {
    const QStringList terms = text.split(' ', Qt::SkipEmptyParts);
    if (terms.isEmpty()) return false;
    return start("search", "SearchNames", {QVariant::fromValue(SEARCH_FILTER), terms});
}
bool Pk::resolve(const QStringList &names) { return start("resolve", "Resolve", {QVariant::fromValue(SEARCH_FILTER), names}); }
bool Pk::getUpdates() { return start("updates", "GetUpdates", {QVariant::fromValue(F_NONE)}); }
bool Pk::refreshCache() { return start("refresh", "RefreshCache", {false}); }
bool Pk::install(const QString &id) { return start("install", "InstallPackages", {QVariant::fromValue(ONLY_TRUSTED), QStringList{id}}, id); }
bool Pk::remove(const QString &id) { return start("remove", "RemovePackages", {QVariant::fromValue(ONLY_TRUSTED), QStringList{id}, true, false}, id); }
bool Pk::updateAll() { return updateOne({}); }
bool Pk::updateOne(const QString &name) {
    if (busy()) return false;
    m_only = name;
    m_retry = Retry::Allowed;
    return startUpdate();
}
bool Pk::startUpdate() {
    QStringList ids;
    for (const QVariant &u : m_updates)
        if (m_only.isEmpty() || u.toMap()["name"] == m_only) ids << u.toMap()["id"].toString();
    if (ids.isEmpty()) return false;
    return start("update", "UpdatePackages", {QVariant::fromValue(ONLY_TRUSTED), ids}, m_only.isEmpty() ? QString() : ids.first());
}
void Pk::snapshotThenUpdate() {
    if (m_snapBusy || busy()) return;
    m_snapBusy = true;
    m_snapNote.clear();
    m_snapWarn = false;
    emit snapshotChanged();
    const QString prog = qEnvironmentVariable("NOCTA_SNAPSHOT").isEmpty() ? QStringLiteral("nocta-snapshot") : qEnvironmentVariable("NOCTA_SNAPSHOT");
    auto *p = new QProcess(this);
    connect(p, &QProcess::finished, this, [this, p](int code, QProcess::ExitStatus st) {
        QString err = QString::fromUtf8(p->readAllStandardError()).trimmed();
        err = err.mid(err.lastIndexOf('\n') + 1);
        if (err.startsWith(QLatin1String("nocta-snapshot: "))) err = err.mid(16);
        p->deleteLater();
        m_snapBusy = false;
        m_snapWarn = st != QProcess::NormalExit || code != 0;
        if (st == QProcess::NormalExit && code == 0) {
            m_snapNote = nocta::tr("Wiederherstellungspunkt angelegt.");
        } else if (code == 126) {
            m_snapNote = nocta::tr("Abgebrochen: Ohne Passwort kein Wiederherstellungspunkt, es wurde nichts aktualisiert.");
            emit snapshotChanged();
            return;
        } else {
            m_snapNote = nocta::tr("Kein Wiederherstellungspunkt möglich (%1). Updates laufen trotzdem.").arg(err.isEmpty() ? nocta::tr("Code %1").arg(code) : err);
        }
        emit snapshotChanged();
        updateAll();
    });
    connect(p, &QProcess::errorOccurred, this, [this, p](QProcess::ProcessError e) {
        if (e != QProcess::FailedToStart) return;
        p->deleteLater();
        m_snapBusy = false;
        m_snapNote = nocta::tr("nocta-snapshot fehlt, Updates laufen ohne Wiederherstellungspunkt.");
        emit snapshotChanged();
        updateAll();
    });
    p->start(prog, {"create", nocta::tr("Vor Updates (Software)")});
}

void Pk::cancel() {
    if (busy()) QDBusInterface(SVC, m_tx.path(), TX, QDBusConnection::systemBus()).call("Cancel");
}

void Pk::onPackage(uint info, const QString &id, const QString &summary) {
    if (m_action == "search" || m_action == "resolve" || m_action == "updates") m_collect.append(parsePackageId(id, info, summary));
}

void Pk::onErrorCode(uint code, const QString &details) {
    m_errorCode = code;
    m_error = code == E_NOT_AUTHORIZED ? nocta::tr("Keine Berechtigung – Anmeldung als Administrator nötig") : details;
    emit errorChanged();
}

void Pk::onFinished(uint exit, uint) {
    auto bus = QDBusConnection::systemBus();
    const QString path = m_tx.path();
    bus.disconnect(SVC, path, TX, "Package", this, SLOT(onPackage(uint, QString, QString)));
    bus.disconnect(SVC, path, TX, "ErrorCode", this, SLOT(onErrorCode(uint, QString)));
    bus.disconnect(SVC, path, TX, "Finished", this, SLOT(onFinished(uint, uint)));
    bus.disconnect(SVC, path, TX, "UpdateDetail", this,
                   SLOT(onUpdateDetail(QString, QStringList, QStringList, QStringList, QStringList, QStringList, uint, QString, QString, uint, QString, QString)));
    bus.disconnect(SVC, path, TX, "Details", this, SLOT(onDetails(QVariantMap)));
    bus.disconnect(SVC, path, TX, "RequireRestart", this, SLOT(onRequireRestart(uint, QString)));
    m_poll.stop();
    const QString action = m_action;
    m_tx = {};
    if (action == "search" || action == "resolve") { m_results = m_collect; emit resultsChanged(); }
    if (action == "updates") { m_updates = m_collect; m_info.clear(); emit updatesChanged(); emit updateInfoChanged(); }
    // Ergebnisliste nach Installation/Entfernen aktuell halten
    if ((action == "install" || action == "remove") && exit == 1) {
        for (QVariant &v : m_results) {
            QVariantMap m = v.toMap();
            if (m["id"] == m_target) { m["installed"] = action == "install"; v = m; }
        }
        emit resultsChanged();
    }
    m_action.clear(); m_target.clear(); m_pct = -1;
    emit busyChanged();
    emit progressChanged();
    emit finished(action, exit == 1);
    if (action == "update") {
        const bool again = exit != 1 && m_retry == Retry::Allowed && staleList(m_errorCode);
        m_retry = again ? Retry::Running : Retry::None;
        if (again && refreshCache()) return;
    }
    if (m_retry == Retry::Running) {
        if (exit != 1) {
            m_retry = Retry::None;
        } else if (action == "updates") {
            m_retry = Retry::None;
            if (startUpdate()) return;
        }
    }
    if (action == "refresh" && exit == 1) getUpdates();
    if (action == "update") emit restartChanged();
    if (action == "update" && exit == 1) getUpdates();
    // Nach der Update-Liste die Größen (lokal, schnell). Änderungsnotizen lädt erst das Aufklappen
    // einer Zeile (updateDetail), weil apt sie je Paket aus dem Netz holt.
    QStringList ids;
    for (const QVariant &u : m_updates) ids << u.toMap()["id"].toString();
    if (action == "updates" && exit == 1 && !ids.isEmpty()) start("details", "GetDetails", {ids});
}

static QVariantMap infoFor(QVariantMap &all, const QString &id) { return all.value(id).toMap(); }

void Pk::onUpdateDetail(const QString &id, const QStringList &, const QStringList &, const QStringList &, const QStringList &,
                        const QStringList &cve, uint restart, const QString &text, const QString &changelog, uint,
                        const QString &issued, const QString &) {
    QVariantMap m = infoFor(m_info, id);
    m["text"] = text.trimmed();
    // Platzhalter des apt-Backends von PackageKit, wenn die Paketquelle keine Änderungsnotiz hat
    // (englisch, keine echte Notiz): leer lassen, die Oberfläche sagt es dann selbst auf Deutsch
    m["changelog"] = changelog.contains("Changelog for this version is not yet available") ? QString() : changelog.trimmed();
    m["restart"] = restart;
    m["cve"] = cve;
    m["issued"] = issued;
    m_info[id] = m;
    emit updateInfoChanged();
}

void Pk::onDetails(const QVariantMap &d) {
    const QString id = d.value("package-id").toString();
    if (id.isEmpty()) return;
    QVariantMap m = infoFor(m_info, id);
    // Bevorzugt die Download-Größe; der apt-Backend liefert teils nur „size“ (Paketgröße)
    const QVariant sz = d.contains("download-size") ? d.value("download-size") : d.value("size");
    if (sz.isValid()) m["size"] = sz.toULongLong();
    m_info[id] = m;
    emit updateInfoChanged();
}

void Pk::onRequireRestart(uint type, const QString &) {
    if (type > m_restart) { m_restart = type; emit restartChanged(); }
}

qlonglong Pk::downloadSize() const {
    qlonglong sum = 0;
    for (const QVariant &v : m_info) sum += v.toMap().value("size").toLongLong();
    return sum;
}

bool Pk::restartNeeded() const {
    // 4 = system, 6 = security-system (PkRestartEnum); Debian legt zusätzlich /run/reboot-required an
    return m_restart == 4 || m_restart == 6 || QFile::exists(QStringLiteral("/run/reboot-required"));
}

bool Pk::updateDetail(const QString &id) { return start("updatedetail", "GetUpdateDetail", {QStringList{id}}, id); }

bool Pk::reboot() {
    QDBusInterface login("org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager", QDBusConnection::systemBus());
    const QDBusMessage r = login.call("Reboot", true);
    if (r.type() == QDBusMessage::ErrorMessage) { m_error = r.errorMessage(); emit errorChanged(); return false; }
    return true;
}

void Pk::pollProgress() {
    if (!busy()) return;
    QDBusInterface props(SVC, m_tx.path(), "org.freedesktop.DBus.Properties", QDBusConnection::systemBus());
    QDBusReply<QVariant> r = props.call("Get", TX, "Percentage");
    const int p = r.isValid() ? int(r.value().toUInt()) : 101;
    const int v = p > 100 ? -1 : p;
    if (v != m_pct) { m_pct = v; emit progressChanged(); }
}
