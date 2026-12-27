// Tests der WinGet-Brücke gegen tests/fake-nocta-winget (Format von nocta-winget --json).
#include "../winget.h"
#include <QSignalSpy>
#include <QtTest>

class WinGetTest : public QObject {
    Q_OBJECT
private slots:
    void initTestCase() { qputenv("NOCTA_WINGET", FAKE_WINGET); }
    void search() {
        WinGet w;
        QVERIFY(w.available());
        QSignalSpy done(&w, &WinGet::finished);
        QVERIFY(w.search("inno"));
        QVERIFY(w.busy());
        QVERIFY(done.wait(5000));
        QCOMPARE(done.first().at(1).toBool(), true);
        QCOMPARE(w.results().size(), 2);
        QCOMPARE(w.results().first().toMap()["id"].toString(), QString("JRSoftware.InnoSetup"));
        QVERIFY(w.search("nichts"));
        QVERIFY(done.wait(5000));
        QCOMPARE(w.results().size(), 0);
    }
    void show() {
        WinGet w;
        QSignalSpy done(&w, &WinGet::finished);
        QVERIFY(w.show("JRSoftware.InnoSetup"));
        QVERIFY(done.wait(5000));
        QCOMPARE(w.detail()["installer_type"].toString(), QString("inno"));
        QCOMPARE(w.detail()["size"].toLongLong(), 5242880LL);
    }
    void installProgressAndError() {
        WinGet w;
        QSignalSpy done(&w, &WinGet::finished);
        QVERIFY(w.install("JRSoftware.InnoSetup"));
        QVERIFY(!w.install("Noch.Eins")); // nur eine Aktion gleichzeitig
        QVERIFY(done.wait(5000));
        QCOMPARE(done.last().at(1).toBool(), true);
        QCOMPARE(w.stage(), QString("done"));
        QCOMPARE(w.progress(), 1.0);
        QVERIFY(w.installed().contains("JRSoftware.InnoSetup"));
        QVERIFY(w.install("Kaputt.Paket"));
        QVERIFY(done.wait(5000));
        QCOMPARE(done.last().at(1).toBool(), false);
        QCOMPARE(w.error(), QString("SHA256 stimmt nicht"));
        QVERIFY(!w.installed().contains("Kaputt.Paket"));
    }
    // Geprüfte Programme (D-189): Vorsatz „verified“, Installationsstand und Starter aus der Liste
    void verifiedList() {
        WinGet v, w;
        v.setPrefix({"verified"});
        v.setVerbs({"verified", "install"}, {"uninstall"}, true);
        QSignalSpy done(&v, &WinGet::finished);
        QVERIFY(v.search(""));
        QVERIFY(done.wait(5000));
        QCOMPARE(v.results().size(), 2);
        QCOMPARE(v.installed(), QStringList{"7zip.7zip"});
        QCOMPARE(v.desktops().value("7zip.7zip").toString(), QString("/x/nocta-win-7zip.desktop"));
        QVERIFY(v.install("WinMerge.WinMerge"));
        QVERIFY(done.wait(5000));
        QCOMPARE(v.error(), QString());
        QVERIFY(v.installed().contains("WinMerge.WinMerge"));
        w.adopt(v, "7zip.7zip", true);
        QVERIFY(w.installed().contains("7zip.7zip"));
        QVERIFY(w.desktops().contains("7zip.7zip"));
        w.adopt(v, "7zip.7zip", false);
        QVERIFY(w.installed().isEmpty() && w.desktops().isEmpty());
    }
    void missingBinary() {
        qputenv("NOCTA_WINGET", "");
        qputenv("PATH", "/nonexistent");
        WinGet w;
        QVERIFY(!w.available());
        QVERIFY(!w.search("x"));
        qputenv("NOCTA_WINGET", FAKE_WINGET);
    }
};
QTEST_GUILESS_MAIN(WinGetTest)
#include "test_winget.moc"
