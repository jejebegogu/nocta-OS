// Schlanker PackageKit-Client über D-Bus (org.freedesktop.PackageKit). Eine Transaktion zur Zeit;
// Ergebnisse kommen als Liste von {id, name, version, arch, repo, summary, info}.
#pragma once
#include <QDBusObjectPath>
#include <QObject>
#include <QTimer>
#include <QVariantList>

// "name;version;arch;data" → Teile; data ist "installed", "auto:…" oder die Paketquelle
QVariantMap parsePackageId(const QString &id, uint info, const QString &summary);
// PackageKit-Infowert als Wort: installed, available, security, important, bugfix, normal, …
QString infoName(uint info);

class Pk : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool available READ available CONSTANT)
    Q_PROPERTY(bool busy READ busy NOTIFY busyChanged)
    Q_PROPERTY(int percentage READ percentage NOTIFY progressChanged)   // -1 = unbekannt
    Q_PROPERTY(QString action READ action NOTIFY busyChanged)           // search, install, remove, …
    Q_PROPERTY(QString target READ target NOTIFY busyChanged)           // betroffene Paket-ID
    Q_PROPERTY(QVariantList results READ results NOTIFY resultsChanged)
    Q_PROPERTY(QVariantList updates READ updates NOTIFY updatesChanged)
    Q_PROPERTY(QString error READ error NOTIFY errorChanged)
    // Zu Updates: Paket-ID → {text, changelog, restart, size}; Gesamtgröße zum Herunterladen
    Q_PROPERTY(QVariantMap updateInfo READ updateInfo NOTIFY updateInfoChanged)
    Q_PROPERTY(qlonglong downloadSize READ downloadSize NOTIFY updateInfoChanged)
    // Nach dem Aktualisieren: Neustart nötig (PackageKit RequireRestart oder /run/reboot-required)
    Q_PROPERTY(bool restartNeeded READ restartNeeded NOTIFY restartChanged)
    // Wiederherstellungspunkt vor „Alle aktualisieren“ (nocta-snapshot, D-024)
    Q_PROPERTY(bool snapshotBusy READ snapshotBusy NOTIFY snapshotChanged)
    Q_PROPERTY(bool snapshotWarning READ snapshotWarning NOTIFY snapshotChanged)
    Q_PROPERTY(QString snapshotNote READ snapshotNote NOTIFY snapshotChanged)
public:
    explicit Pk(QObject *parent = nullptr);
    bool available() const { return m_available; }
    bool busy() const { return !m_tx.path().isEmpty(); }
    int percentage() const { return m_pct; }
    QString action() const { return m_action; }
    QString target() const { return m_target; }
    QVariantList results() const { return m_results; }
    QVariantList updates() const { return m_updates; }
    QString error() const { return m_error; }
    QVariantMap updateInfo() const { return m_info; }
    qlonglong downloadSize() const;
    bool restartNeeded() const;

    Q_INVOKABLE bool search(const QString &text);
    Q_INVOKABLE bool resolve(const QStringList &names);   // Empfehlungen: exakte Paketnamen
    Q_INVOKABLE bool getUpdates();
    Q_INVOKABLE bool refreshCache();                       // danach automatisch getUpdates
    Q_INVOKABLE bool install(const QString &id);
    Q_INVOKABLE bool remove(const QString &id);
    // Ist die Paketliste veraltet (Quelle hat inzwischen ein neueres Paket), wird sie einmal neu
    // geladen und das Aktualisieren wiederholt
    Q_INVOKABLE bool updateAll();
    Q_INVOKABLE bool updateOne(const QString &name);       // nur dieses Paket und was es dafür braucht
    // Erst Wiederherstellungspunkt anlegen, dann aktualisieren. Abgelehntes Passwort bricht ab;
    // geht der Punkt aus anderen Gründen nicht (z. B. kein Btrfs), wird mit Hinweis aktualisiert.
    Q_INVOKABLE void snapshotThenUpdate();
    bool snapshotBusy() const { return m_snapBusy; }
    bool snapshotWarning() const { return m_snapWarn; }
    QString snapshotNote() const { return m_snapNote; }
    Q_INVOKABLE void cancel();
    Q_INVOKABLE bool reboot();
    Q_INVOKABLE bool updateDetail(const QString &id);      // Änderungsnotiz eines Updates laden                             // über logind (aktive Sitzung)

signals:
    void busyChanged();
    void snapshotChanged();
    void progressChanged();
    void resultsChanged();
    void updatesChanged();
    void errorChanged();
    void updateInfoChanged();
    void restartChanged();
    void finished(const QString &action, bool ok);

private slots:
    void onPackage(uint info, const QString &id, const QString &summary);
    void onErrorCode(uint code, const QString &details);
    void onFinished(uint exit, uint runtime);
    void onUpdateDetail(const QString &id, const QStringList &updates, const QStringList &obsoletes, const QStringList &vendor,
                        const QStringList &bugzilla, const QStringList &cve, uint restart, const QString &text,
                        const QString &changelog, uint state, const QString &issued, const QString &updated);
    void onDetails(const QVariantMap &d);
    void onRequireRestart(uint type, const QString &id);
    void pollProgress();

private:
    bool m_snapBusy = false;
    QString m_snapNote;
    bool m_snapWarn = false; // abgebrochen oder nicht möglich
    bool start(const QString &action, const QString &method, const QVariantList &args, const QString &target = {});
    bool startUpdate();
    enum class Retry { None, Allowed, Running }; // Running: Liste lädt neu, danach nochmal aktualisieren
    Retry m_retry = Retry::None;
    bool m_available = false;
    QDBusObjectPath m_tx;
    QString m_only; // updateOne: Paketname, sonst leer
    QString m_action, m_target, m_error;
    uint m_errorCode = 0; // PkErrorEnum
    int m_pct = -1;
    QVariantList m_collect, m_results, m_updates;
    QVariantMap m_info;
    uint m_restart = 0; // PackageKit-Restart-Wert: 0/1 keiner, 2 Anwendung, 3 Sitzung, 4 System …
    QTimer m_poll;
};
