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

    Q_INVOKABLE bool search(const QString &text);
    Q_INVOKABLE bool resolve(const QStringList &names);   // Empfehlungen: exakte Paketnamen
    Q_INVOKABLE bool getUpdates();
    Q_INVOKABLE bool refreshCache();                       // danach automatisch getUpdates
    Q_INVOKABLE bool install(const QString &id);
    Q_INVOKABLE bool remove(const QString &id);
    Q_INVOKABLE bool updateAll();
    Q_INVOKABLE void cancel();

signals:
    void busyChanged();
    void progressChanged();
    void resultsChanged();
    void updatesChanged();
    void errorChanged();
    void finished(const QString &action, bool ok);

private slots:
    void onPackage(uint info, const QString &id, const QString &summary);
    void onErrorCode(uint code, const QString &details);
    void onFinished(uint exit, uint runtime);
    void pollProgress();

private:
    bool start(const QString &action, const QString &method, const QVariantList &args, const QString &target = {});
    bool m_available = false;
    QDBusObjectPath m_tx;
    QString m_action, m_target, m_error;
    int m_pct = -1;
    QVariantList m_collect, m_results, m_updates;
    QTimer m_poll;
};
