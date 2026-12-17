#include "pk.h"
#include <QDBusConnection>
#include <QDBusConnectionInterface>
#include <QDBusInterface>
#include <QDBusReply>

static const char *SVC = "org.freedesktop.PackageKit";
static const char *TX = "org.freedesktop.PackageKit.Transaction";
// Filter-Bits (1 << PkFilterEnum): keine Entwicklungs-/Quellpakete, nur neueste, eigene Architektur
static constexpr quint64 F_NONE = 1ull << 1, F_NOT_DEV = 1ull << 5, F_NEWEST = 1ull << 16, F_ARCH = 1ull << 18, F_NOT_SOURCE = 1ull << 21;
static constexpr quint64 SEARCH_FILTER = F_NOT_DEV | F_NEWEST | F_ARCH | F_NOT_SOURCE;
static constexpr quint64 ONLY_TRUSTED = 1ull << 1;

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
    QDBusInterface t(SVC, path, TX, bus);
    t.call("SetHints", QStringList{"locale=de_DE.UTF-8", "interactive=true", "background=false"});
    m_action = action; m_target = target; m_pct = -1; m_collect.clear();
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
bool Pk::updateAll() {
    QStringList ids;
    for (const QVariant &u : m_updates) ids << u.toMap()["id"].toString();
    if (ids.isEmpty()) return false;
    return start("update", "UpdatePackages", {QVariant::fromValue(ONLY_TRUSTED), ids});
}
void Pk::cancel() {
    if (busy()) QDBusInterface(SVC, m_tx.path(), TX, QDBusConnection::systemBus()).call("Cancel");
}

void Pk::onPackage(uint info, const QString &id, const QString &summary) {
    if (m_action == "search" || m_action == "resolve" || m_action == "updates") m_collect.append(parsePackageId(id, info, summary));
}

void Pk::onErrorCode(uint code, const QString &details) {
    // 4 = not-authorized (polkit), sonst Klartext von PackageKit
    m_error = code == 4 ? QStringLiteral("Keine Berechtigung – Anmeldung als Administrator nötig") : details;
    emit errorChanged();
}

void Pk::onFinished(uint exit, uint) {
    auto bus = QDBusConnection::systemBus();
    const QString path = m_tx.path();
    bus.disconnect(SVC, path, TX, "Package", this, SLOT(onPackage(uint, QString, QString)));
    bus.disconnect(SVC, path, TX, "ErrorCode", this, SLOT(onErrorCode(uint, QString)));
    bus.disconnect(SVC, path, TX, "Finished", this, SLOT(onFinished(uint, uint)));
    m_poll.stop();
    const QString action = m_action;
    m_tx = {};
    if (action == "search" || action == "resolve") { m_results = m_collect; emit resultsChanged(); }
    if (action == "updates") { m_updates = m_collect; emit updatesChanged(); }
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
    if (action == "refresh" && exit == 1) getUpdates();
    if (action == "update" && exit == 1) getUpdates();
}

void Pk::pollProgress() {
    if (!busy()) return;
    QDBusInterface props(SVC, m_tx.path(), "org.freedesktop.DBus.Properties", QDBusConnection::systemBus());
    QDBusReply<QVariant> r = props.call("Get", TX, "Percentage");
    const int p = r.isValid() ? int(r.value().toUInt()) : 101;
    const int v = p > 100 ? -1 : p;
    if (v != m_pct) { m_pct = v; emit progressChanged(); }
}
