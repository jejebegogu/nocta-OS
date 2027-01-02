// Tests: Paket-IDs zerlegen; mit laufendem PackageKit zusätzlich eine echte Suche.
#include "pk.h"
#include <QDBusConnection>
#include <QDBusContext>
#include <QDBusMessage>
#include <QProcess>
#include <QSignalSpy>
#include <QThread>
#include <QtTest>

// Nachgebautes PackageKit: Die erste Liste nennt eine Version, die es nicht mehr gibt (404)
class FakePk : public QObject, protected QDBusContext {
    Q_OBJECT
    Q_CLASSINFO("D-Bus Interface", "org.freedesktop.PackageKit")
public:
    QStringList log;
    bool fresh = false;
    bool done = false;
    bool broken = false; // auch nach dem Neuladen nicht zu holen
    bool two = false; // dazu ein Update für Penumbra
    void reset() { log.clear(); fresh = done = broken = two = false; }
public slots:
    QDBusObjectPath CreateTransaction() { return QDBusObjectPath("/tx"); }
};
class FakeTx : public QObject, protected QDBusContext {
    Q_OBJECT
    Q_CLASSINFO("D-Bus Interface", "org.freedesktop.PackageKit.Transaction")
public:
    explicit FakeTx(FakePk *p) : pk(p) {}
    FakePk *pk;
signals:
    void Package(uint info, const QString &id, const QString &summary);
    void ErrorCode(uint code, const QString &details);
    void Finished(uint exit, uint runtime);
public slots:
    void SetHints(const QStringList &) {}
    void GetUpdates(qulonglong) {
        pk->log << "updates";
        if (!pk->done) emit Package(5, pk->fresh ? "nocta-desktop;0.138;amd64;nocta" : "nocta-desktop;0.135;amd64;nocta", "");
        if (!pk->done && pk->two) emit Package(5, "nocta-notes;0.31;amd64;nocta", "");
        emit Finished(1, 0);
    }
    void GetDetails(const QStringList &) { emit Finished(1, 0); }
    void RefreshCache(bool) { pk->log << "refresh"; pk->fresh = true; emit Finished(1, 0); }
    void UpdatePackages(qulonglong, const QStringList &ids) {
        pk->log << "update " + (ids.size() == 1 ? ids[0].section(';', 1, 1) : ids.join(','));
        if (!pk->fresh || pk->broken) {
            emit ErrorCode(10, "404  Not Found");
            emit Finished(2, 0);
        } else {
            pk->done = true;
            emit Finished(1, 0);
        }
    }
};

class PkTest : public QObject {
    Q_OBJECT
private slots:
    void packageIds() {
        auto a = parsePackageId("gimp;2.10.38-1;amd64;debian-trixie-main", 2, "GNU Image Manipulation Program");
        QCOMPARE(a["name"].toString(), QString("gimp"));
        QCOMPARE(a["repo"].toString(), QString("debian-trixie-main"));
        QVERIFY(!a["installed"].toBool());
        auto b = parsePackageId("fish;3.7.1-1;amd64;manual:debian-trixie-main", 1, "");
        QVERIFY(b["installed"].toBool());
        QCOMPARE(infoName(8), QString("security"));
    }
    // Veraltete Liste: einmal neu laden und die neue Version nehmen, aber nicht endlos
    void staleListIsRefreshedOnce() {
        QProcess bus;
        bus.start("dbus-daemon", {"--session", "--nofork", "--print-address=1"});
        if (!bus.waitForStarted() || !bus.waitForReadyRead()) QSKIP("kein dbus-daemon");
        const QString addr = QString::fromUtf8(bus.readLine()).trimmed();
        qputenv("DBUS_SYSTEM_BUS_ADDRESS", addr.toUtf8());
        // Bleiben bis zum Programmende: QtDBus stürzt ab, wenn exportierte Objekte eines anderen Threads weggehen
        FakePk &fake = *new FakePk;
        FakeTx &tx = *new FakeTx(&fake);
        QThread th;
        auto c = QDBusConnection::connectToBus(addr, "fake");
        const auto all = QDBusConnection::ExportAllSlots | QDBusConnection::ExportAllSignals;
        QVERIFY(c.registerObject("/org/freedesktop/PackageKit", &fake, all) && c.registerObject("/tx", &tx, all));
        QVERIFY(c.registerService("org.freedesktop.PackageKit"));
        fake.moveToThread(&th);
        tx.moveToThread(&th);
        th.start();
        {
            Pk pk;
            QVERIFY(pk.available());
            QVERIFY(pk.getUpdates());
            QTRY_VERIFY(!pk.busy() && pk.updates().size() == 1);
            QVERIFY(pk.updateAll());
            QTRY_VERIFY(!pk.busy() && pk.updates().isEmpty());
            QCOMPARE(pk.error(), QString());
            const QStringList want{"updates", "update 0.135", "refresh", "updates", "update 0.138", "updates"};
            QCOMPARE(fake.log, want);
        }
        // Nur eine App aktualisieren: die andere bleibt liegen, auch nach dem Neuladen der Liste
        fake.reset();
        fake.two = true;
        {
            Pk pk;
            QVERIFY(pk.getUpdates());
            QTRY_VERIFY(!pk.busy() && pk.updates().size() == 2);
            QVERIFY(!pk.updateOne("gibtesnicht"));
            QVERIFY(pk.updateOne("nocta-notes"));
            QTRY_VERIFY(!pk.busy() && pk.updates().isEmpty());
            const QStringList want{"updates", "update 0.31", "refresh", "updates", "update 0.31", "updates"};
            QCOMPARE(fake.log, want);
        }
        // Auch die neue Version lässt sich nicht laden: Fehler zeigen, nicht weiter versuchen
        fake.reset();
        fake.broken = true;
        {
            Pk pk;
            QVERIFY(pk.getUpdates());
            QTRY_VERIFY(!pk.busy() && pk.updates().size() == 1);
            QVERIFY(pk.updateAll());
            QTRY_COMPARE(pk.error(), QString("404  Not Found"));
            QTest::qWait(300);
            QVERIFY(!pk.busy());
            const QStringList want{"updates", "update 0.135", "refresh", "updates", "update 0.138"};
            QCOMPARE(fake.log, want);
        }
        th.quit();
        th.wait();
        c.unregisterObject("/org/freedesktop/PackageKit");
        c.unregisterObject("/tx");
        QDBusConnection::disconnectFromBus("fake");
        bus.kill();
        bus.waitForFinished();
    }
    void realSearchIfAvailable() {
        Pk pk;
        if (!pk.available()) QSKIP("PackageKit nicht erreichbar");
        QSignalSpy done(&pk, &Pk::finished);
        QVERIFY(pk.search("fish"));
        QVERIFY(done.wait(60000));
        QCOMPARE(done.first().at(1).toBool(), true);
        bool found = false;
        for (const QVariant &v : pk.results()) found |= v.toMap()["name"] == "fish";
        QVERIFY(found);
    }
};
QTEST_GUILESS_MAIN(PkTest)
#include "test_pk.moc"
