// Tests der Brücke zu nocta-install mit einem Testdouble (tests/fake-nocta-install).
#include "installer.h"
#include <QSignalSpy>
#include <QTest>

class InstallerTest : public QObject {
    Q_OBJECT
private slots:
    void initTestCase() { qputenv("NOCTA_INSTALL", FAKE_BACKEND); }

    void disks() {
        Installer i;
        i.refreshDisks();
        QCOMPARE(i.diskError(), QString());
        QCOMPARE(i.disks().size(), 3);
        QVERIFY(i.canEncrypt());
        const QVariantMap d = i.disks().at(0).toMap();
        QCOMPARE(d.value("path").toString(), QString("/dev/vda"));
        QVERIFY(d.value("system").toBool());
        QCOMPARE(d.value("partitions").toList().size(), 2);
    }

    void missingBackend() {
        qputenv("NOCTA_INSTALL", "/nonexistent/nocta-install");
        Installer i;
        i.refreshDisks();
        QVERIFY(i.disks().isEmpty());
        QVERIFY(!i.diskError().isEmpty());
        qputenv("NOCTA_INSTALL", FAKE_BACKEND);
    }

    void checkRejectsSystemDisk() {
        Installer i;
        QSignalSpy spy(&i, &Installer::checked);
        i.check({{"disk", "/dev/vda"}});
        QVERIFY(spy.wait(5000));
        QCOMPARE(spy.at(0).at(0).toBool(), false);
        QVERIFY(spy.at(0).at(1).toStringList().first().contains("laufende System"));
        i.check({{"disk", "/dev/vdb"}});
        QVERIFY(spy.wait(5000));
        QCOMPARE(spy.at(1).at(0).toBool(), true);
    }

    void feedParsesLines() {
        Installer i;
        i.feed(R"({"step":"copy","percent":42,"message":"System kopieren"})");
        QCOMPARE(i.step(), QString("copy"));
        QCOMPARE(i.percent(), 42);
        QCOMPARE(i.message(), QString("System kopieren"));
        i.feed("kein json");
        QCOMPARE(i.percent(), 42);
        i.feed(R"({"step":"done","percent":100})");
        QVERIFY(i.done());
    }

    void runSuccess() {
        Installer i;
        i.run({{"disk", "/dev/vdb"}});
        QVERIFY(i.running());
        QTRY_VERIFY_WITH_TIMEOUT(!i.running(), 5000);
        QVERIFY(i.done());
        QCOMPARE(i.percent(), 100);
        QCOMPARE(i.error(), QString());
    }

    void runFailure() {
        qputenv("FAKE_FAIL", "1");
        Installer i;
        i.run({{"disk", "/dev/vdb"}});
        QTRY_VERIFY_WITH_TIMEOUT(!i.running(), 5000);
        qunsetenv("FAKE_FAIL");
        QVERIFY(!i.done());
        QVERIFY(i.error().contains("kein Platz"));
    }
};

QTEST_GUILESS_MAIN(InstallerTest)
#include "test_installer.moc"
