// AppStream-Leser: Name (deutsch bevorzugt), Kurzbeschreibung, größtes vorhandenes Symbol,
// pro Paket die Desktop-App vor Addons.
#include "../appstream.h"
#include <QTemporaryDir>
#include <QtTest>

class TestAppStream : public QObject {
    Q_OBJECT
private slots:
    void parsesNamesSummariesAndIcons() {
        QTemporaryDir dir;
        QDir().mkpath(dir.path() + "/icons/debian-trixie-main/128x128");
        QDir().mkpath(dir.path() + "/icons/debian-trixie-main/64x64");
        QFile f(dir.path() + "/icons/debian-trixie-main/128x128/obs-studio_com.obsproject.Studio.png");
        QVERIFY(f.open(QIODevice::WriteOnly));
        f.close();
        const QByteArray yaml =
            "---\nFile: DEP-11\nVersion: '0.16'\nOrigin: debian-trixie-main\n"
            "---\nType: addon\nID: obs.plugin\nPackage: obs-studio\nName:\n  C: Some Plugin\n"
            "---\nType: desktop-application\nID: com.obsproject.Studio\nPackage: obs-studio\n"
            "Name:\n  C: OBS Studio\nSummary:\n  C: Live streaming and video recording software\n  de: 'Live-Streaming und Aufnahme'\n"
            "Description:\n  C: >-\n    <p>Name: falsch</p>\n"
            "Icon:\n  cached:\n  - name: obs-studio_com.obsproject.Studio.png\n    width: 64\n    height: 64\n"
            "  - name: obs-studio_com.obsproject.Studio.png\n    width: 128\n    height: 128\n  stock: com.obsproject.Studio\n"
            "---\nType: desktop-application\nID: org.gnome.Foo\nPackage: foo\nName:\n  C: Foo\n  de: Fuh\nSummary:\n  C: Bar\n"
            "Icon:\n  stock: foo\n";
        QHash<QString, AppStream::Info> m;
        AppStream::parse(yaml, {dir.path()}, m);
        QCOMPARE(m.value("obs-studio").name, QString("OBS Studio"));
        QCOMPARE(m.value("obs-studio").summary, QString("Live-Streaming und Aufnahme"));
        QCOMPARE(m.value("obs-studio").icon, dir.path() + "/icons/debian-trixie-main/128x128/obs-studio_com.obsproject.Studio.png");
        QCOMPARE(m.value("foo").name, QString("Fuh"));
        QCOMPARE(m.value("foo").icon, QString("foo"));
    }
};

QTEST_MAIN(TestAppStream)
#include "test_appstream.moc"
