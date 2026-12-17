// Tests: Paket-IDs zerlegen; mit laufendem PackageKit zusätzlich eine echte Suche.
#include "pk.h"
#include <QSignalSpy>
#include <QtTest>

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
