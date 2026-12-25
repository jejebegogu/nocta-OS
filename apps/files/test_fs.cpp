// Tests der Dateioperationen auf echtem Dateisystem (Temp-Ordner, XDG_DATA_HOME umgebogen).
#include "fs.h"
#include "transfer.h"
#include <QDir>
#include <QFile>
#include <QTemporaryDir>
#include <QtTest>

class FsTest : public QObject {
    Q_OBJECT
    QTemporaryDir tmp;
    Fs fs;
    void touch(const QString &p, const QByteArray &d = "x") { QFile f(p); QVERIFY(f.open(QIODevice::WriteOnly)); f.write(d); }
private slots:
    // Absichtlich ohne angelegtes XDG_DATA_HOME: Fs::trash muss den Papierkorb selbst anlegen
    void initTestCase() {
        qputenv("XDG_DATA_HOME", (tmp.path() + "/data").toUtf8());
        qputenv("XDG_CONFIG_HOME", (tmp.path() + "/config").toUtf8());
    }
    void newFolderGetsFreeNames() {
        const QString d = tmp.path();
        QCOMPARE(fs.makeFolder(d), d + "/Neuer Ordner");
        QCOMPARE(fs.makeFolder(d), d + "/Neuer Ordner 2");
    }
    void renameRejectsClashAndSlash() {
        const QString d = tmp.path();
        touch(d + "/a.txt"); touch(d + "/b.txt");
        QCOMPARE(fs.rename(d + "/a.txt", "b.txt"), QString());
        QCOMPARE(fs.rename(d + "/a.txt", "x/y"), QString());
        QCOMPARE(fs.rename(d + "/a.txt", " c.txt "), d + "/c.txt");
        QVERIFY(QFile::exists(d + "/c.txt") && !QFile::exists(d + "/a.txt"));
    }
    void copyMakesCopyNameAndRecursesFolders() {
        const QString d = tmp.path() + "/cp"; QDir().mkpath(d + "/src/sub"); touch(d + "/src/sub/f.txt", "hallo");
        touch(d + "/n.tar.gz");
        QCOMPARE(fs.paste({d + "/src", d + "/n.tar.gz"}, d, false), 2);
        QVERIFY(QFile::exists(d + "/src (Kopie)/sub/f.txt"));
        QVERIFY(QFile::exists(d + "/n (Kopie).tar.gz"));
        QCOMPARE(fs.paste({d + "/src"}, d + "/src/sub", false), 0); // nicht in sich selbst
    }
    void moveAndTrash() {
        const QString d = tmp.path() + "/mv"; QDir().mkpath(d + "/ziel"); touch(d + "/m.txt");
        QCOMPARE(fs.paste({d + "/m.txt"}, d + "/ziel", true), 1);
        QVERIFY(!QFile::exists(d + "/m.txt") && QFile::exists(d + "/ziel/m.txt"));
        QVERIFY(fs.trash({d + "/ziel/m.txt"}));
        QVERIFY(!QFile::exists(d + "/ziel/m.txt"));
        QVERIFY(QFile::exists(tmp.path() + "/data/Trash/files/m.txt"));
        QVERIFY(QFile::exists(tmp.path() + "/data/Trash/info/m.txt.trashinfo"));
    }
    void movingALinkKeepsItsTarget() {
        // Nur über Laufwerksgrenzen nimmt paste den Weg „kopieren, dann löschen“
        QTemporaryDir other("/dev/shm/nocta-files-XXXXXX");
        if (!other.isValid() || Transfer::moves(Qt::NoModifier, {tmp.path()}, other.path())) QSKIP("kein zweites Dateisystem");
        const QString d = tmp.path() + "/link"; QDir().mkpath(d + "/echt"); touch(d + "/echt/wichtig.txt");
        QVERIFY(QFile::link(d + "/echt", d + "/verweis"));
        QCOMPARE(fs.paste({d + "/verweis"}, other.path(), true), 1);
        QVERIFY(QFile::exists(d + "/echt/wichtig.txt"));
        QVERIFY(!QFileInfo(d + "/verweis").isSymLink());
    }
    // Dateien für andere Programme und von ihnen (Zwischenablage, Ziehen und Ablegen)
    void filesForOtherApps() {
        const FileMime m({"/tmp/Bericht ä.txt", "/tmp/b"}, true);
        QCOMPARE(m.data("text/uri-list"), QByteArray("file:///tmp/Bericht%20%C3%A4.txt\r\nfile:///tmp/b\r\n"));
        QCOMPARE(m.data("x-special/gnome-copied-files"), QByteArray("cut\nfile:///tmp/Bericht%20%C3%A4.txt\nfile:///tmp/b"));
        const QVariantMap own = Transfer::parse(&m);
        QCOMPARE(own["paths"].toStringList(), QStringList({"/tmp/Bericht ä.txt", "/tmp/b"}));
        QVERIFY(own["move"].toBool());
        QMimeData plain; // z. B. aus dem Zwischenablage-Verlauf oder dem Browser
        plain.setData("text/uri-list", "file:///tmp/ordner/\r\nhttps://example.org/x\r\n");
        QCOMPARE(Transfer::parse(&plain)["paths"].toStringList(), QStringList("/tmp/ordner"));
        QVERIFY(!Transfer::parse(&plain)["move"].toBool());
        QVERIFY(Transfer::parse(nullptr)["paths"].toStringList().isEmpty());
    }
    void dropMovesOnTheSameDrive() {
        const QString d = tmp.path() + "/dr"; QDir().mkpath(d + "/ziel"); touch(d + "/a");
        QVERIFY(Transfer::moves(Qt::NoModifier, {d + "/a"}, d + "/ziel"));
        QVERIFY(!Transfer::moves(Qt::ControlModifier, {d + "/a"}, d + "/ziel"));
        QVERIFY(!Transfer::moves(Qt::NoModifier, {d + "/fehlt"}, d + "/ziel"));
        QVERIFY(!Transfer::moves(Qt::NoModifier, {"/proc/version"}, d + "/ziel"));
        QVERIFY(Transfer::moves(Qt::ShiftModifier, {"/proc/version"}, d + "/ziel"));
    }
    QStringList pinned() {
        QStringList out;
        for (const QVariant &v : fs.pins()) out << v.toMap()["name"].toString();
        return out;
    }
    void pinsAreGtkBookmarks() {
        const QString d = tmp.path() + "/pins", file = tmp.path() + "/config/gtk-3.0/bookmarks";
        for (const char *n : {"/Größe 1", "/b/tief", "/c"}) QDir().mkpath(d + n);
        touch(d + "/datei");
        QCOMPARE(pinned(), QStringList());
        QCOMPARE(fs.pinnable({d + "/c", d + "/datei", d + "/fehlt", QDir::homePath(), "/"}), QStringList(d + "/c"));
        QVERIFY(fs.pin({d + "/Größe 1", d + "/b/tief"})); // legt Ordner und Datei an
        QCOMPARE(pinned(), QStringList({"Größe 1", "tief"}));
        QCOMPARE(fs.pinnable({d + "/b/tief"}), QStringList());
        // Von GTK-Programmen: eigener Name, Server, gerade nicht vorhandener Ordner
        QFile f(file); QVERIFY(f.open(QIODevice::Append));
        f.write("file://" + d.toUtf8() + "/c Mein C\nsftp://server/x Server\nfile:///media/weg/Stick\n"); f.close();
        QCOMPARE(pinned(), QStringList({"Größe 1", "tief", "Mein C"}));
        // Umsortieren behält Namen und fremde Zeilen
        QVERIFY(fs.pin({d + "/c"}, d + "/Größe 1"));
        QCOMPARE(pinned(), QStringList({"Mein C", "Größe 1", "tief"}));
        QVERIFY(fs.pin({d + "/c"}));
        QCOMPARE(pinned(), QStringList({"Größe 1", "tief", "Mein C"}));
        // Umbenennen und Verschieben nehmen das Angeheftete mit, auch von weiter oben
        QCOMPARE(fs.rename(d + "/c", "c2"), d + "/c2");
        QCOMPARE(fs.paste({d + "/b"}, d + "/c2", true), 1);
        QCOMPARE(fs.pins()[1].toMap()["path"].toString(), d + "/c2/b/tief");
        QCOMPARE(pinned(), QStringList({"Größe 1", "tief", "Mein C"}));
        QVERIFY(fs.unpin({d + "/Größe 1", d + "/c2"}));
        QCOMPARE(pinned(), QStringList("tief"));
        QVERIFY(f.open(QIODevice::ReadOnly));
        const QByteArray left = f.readAll();
        QVERIFY(left.contains("sftp://server/x Server\n") && left.contains("file:///media/weg/Stick\n"));
    }
    void kindsAndSizes() {
        const QString d = tmp.path();
        touch(d + "/x.png", QByteArray::fromHex("89504e470d0a1a0a")); touch(d + "/y.rs", "fn main() {}");
        QCOMPARE(fs.kind(d), QString("folder"));
        QCOMPARE(fs.kind(d + "/x.png"), QString("image"));
        QCOMPARE(fs.humanBytes(1536), QString("1,5 KB"));
        QCOMPARE(fs.humanBytes(12), QString("12 Byte"));
    }
    // lsblk-Ausgabe wie auf dem PC des Auftraggebers: Windows-Platte (EFI, MSR, C:, Wiederherstellung),
    // Nocta-Root und ein eingesteckter USB-Stick
    void drivesFromLsblk() {
        const QByteArray j = R"({"blockdevices":[
          {"name":"nvme0n1","path":"/dev/nvme0n1","label":null,"fstype":null,"size":"1.8T","mountpoints":[null],"rm":false,"hotplug":false,"type":"disk","parttype":null,
           "children":[
            {"name":"nvme0n1p1","path":"/dev/nvme0n1p1","label":null,"fstype":"vfat","size":"100M","mountpoints":["/boot/efi"],"rm":false,"hotplug":false,"type":"part","parttype":"c12a7328-f81f-11d2-ba4b-00a0c93ec93b"},
            {"name":"nvme0n1p2","path":"/dev/nvme0n1p2","label":null,"fstype":null,"size":"16M","mountpoints":[null],"rm":false,"hotplug":false,"type":"part","parttype":"e3c9e316-0b5c-4db8-817d-f92df00215ae"},
            {"name":"nvme0n1p3","path":"/dev/nvme0n1p3","label":"Windows","fstype":"ntfs","size":"1.7T","mountpoints":[null],"rm":false,"hotplug":false,"type":"part","parttype":"ebd0a0a2-b9e5-4433-87c0-68b6b72699c7"},
            {"name":"nvme0n1p4","path":"/dev/nvme0n1p4","label":null,"fstype":"ntfs","size":"700M","mountpoints":[null],"rm":false,"hotplug":false,"type":"part","parttype":"de94bba4-06d1-4d40-a16a-bfd50179d6ac"},
            {"name":"nvme0n1p5","path":"/dev/nvme0n1p5","label":"nocta-root","fstype":"btrfs","size":"100G","mountpoints":["/","/home"],"rm":false,"hotplug":false,"type":"part","parttype":"0fc63daf-8483-4772-8e79-3d69d8477de4"}]},
          {"name":"sdb","path":"/dev/sdb","label":null,"fstype":null,"size":"58.6G","mountpoints":[null],"rm":true,"hotplug":true,"type":"disk","parttype":null,
           "children":[{"name":"sdb1","path":"/dev/sdb1","label":"STICK","fstype":"exfat","size":"58.6G","mountpoints":["/media/nocta/STICK"],"rm":true,"hotplug":true,"type":"part","parttype":null}]}]})";
        const QVariantList d = Fs::parseDrives(j);
        QCOMPARE(d.size(), 2);
        const QVariantMap win = d[0].toMap(), stick = d[1].toMap();
        QCOMPARE(win["name"].toString(), QString("Windows (1.7T)"));
        QCOMPARE(win["device"].toString(), QString("/dev/nvme0n1p3"));
        QCOMPARE(win["mounted"].toBool(), false);
        QCOMPARE(win["removable"].toBool(), false);
        QCOMPARE(stick["path"].toString(), QString("/media/nocta/STICK"));
        QCOMPARE(stick["removable"].toBool(), true);
    }
};
QTEST_GUILESS_MAIN(FsTest)
#include "test_fs.moc"
