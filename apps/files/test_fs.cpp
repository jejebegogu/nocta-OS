// Tests der Dateioperationen auf echtem Dateisystem (Temp-Ordner, XDG_DATA_HOME umgebogen).
#include "copy.h"
#include "fileview.h"
#include <QStandardItemModel>
#include "fs.h"
#include "openwith.h"
#include "properties.h"
#include "transfer.h"
#include <QDir>
#include <QFile>
#include <QTemporaryDir>
#include <QtTest>
#include <sys/stat.h>

class FsTest : public QObject {
    Q_OBJECT
    QTemporaryDir tmp;
    Fs fs;
    void touch(const QString &p, const QByteArray &d = "x") { QFile f(p); QVERIFY(f.open(QIODevice::WriteOnly)); f.write(d); }
    static int paste(const QStringList &p, const QString &dir, bool move) {
        CopyJob j;
        j.paths = p; j.dir = dir; j.move = move;
        j.run();
        return j.ok;
    }
    // Programm vorn im PATH unterschieben
    void fake(const QString &name, const QByteArray &script) {
        const QString d = tmp.path() + "/bin"; QDir().mkpath(d);
        touch(d + "/" + name, "#!/bin/sh\n" + script + "\n");
        QFile::setPermissions(d + "/" + name, QFile::ReadOwner | QFile::WriteOwner | QFile::ExeOwner);
        if (!qgetenv("PATH").startsWith(d.toUtf8())) qputenv("PATH", d.toUtf8() + ":" + qgetenv("PATH"));
    }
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
        QCOMPARE(paste({d + "/src", d + "/n.tar.gz"}, d, false), 2);
        QVERIFY(QFile::exists(d + "/src (Kopie)/sub/f.txt"));
        QVERIFY(QFile::exists(d + "/n (Kopie).tar.gz"));
        QCOMPARE(paste({d + "/src"}, d + "/src/sub", false), 0); // nicht in sich selbst
    }
    void viewSortsFiltersAndRemembers() {
        const QString d = tmp.path() + "/sicht"; QDir().mkpath(d);
        QStandardItemModel m;
        enum { Path = Qt::UserRole, Name, Dir, Size, Time };
        m.setItemRoleNames({{Path, "filePath"}, {Name, "fileName"}, {Dir, "fileIsDir"}, {Size, "fileSize"}, {Time, "fileModified"}});
        const auto add = [&](const QString &n, bool dir, int size, int daysAgo) {
            if (dir) QDir().mkpath(d + "/" + n); else touch(d + "/" + n);
            auto *i = new QStandardItem;
            i->setData(d + "/" + n, Path); i->setData(n, Name); i->setData(dir, Dir); i->setData(size, Size);
            i->setData(QDateTime::currentDateTime().addDays(-daysAgo), Time);
            m.appendRow(i);
        };
        QVERIFY(FileView().descending());
        QCOMPARE(FileView().sortKey(), QString("added"));
        FileView v; v.setFiles(&m); v.setDir(d); v.sortBy("name");
        add("Bild 10.png", false, 5, 0); add("bild 2.png", false, 9, 40); add("bericht.txt", false, 7, 3); add("Zeug", true, 0, 500);
        const auto names = [&] { QStringList o; for (int i = 0; i < v.count(); ++i) o << v.get(i, "fileName").toString(); return o.join("|"); };
        QCOMPARE(names(), QString("Zeug|bericht.txt|bild 2.png|Bild 10.png"));
        v.sortBy("modified"); // Neueste zuerst, Ordner dazwischen oder auf Wunsch vorn
        QCOMPARE(names(), QString("Bild 10.png|bericht.txt|bild 2.png|Zeug"));
        v.setFoldersFirst(true);
        QVERIFY(FileView().foldersFirst());
        QCOMPARE(names(), QString("Zeug|Bild 10.png|bericht.txt|bild 2.png"));
        v.sortBy("modified");
        QCOMPARE(names(), QString("Zeug|bild 2.png|bericht.txt|Bild 10.png"));
        v.sortBy("type");
        QCOMPARE(names(), QString("Zeug|bild 2.png|Bild 10.png|bericht.txt"));
        v.sortBy("size");
        QCOMPARE(names(), QString("Zeug|bild 2.png|bericht.txt|Bild 10.png"));
        // Neues reiht sich ein, der nächste Start kennt die Wahl, andere Ordner zeigen das Neueste zuerst
        add("neu.txt", false, 8, 0);
        QCOMPARE(names(), QString("Zeug|bild 2.png|neu.txt|bericht.txt|Bild 10.png"));
        FileView w; w.setDir(d); QCOMPARE(w.sortKey(), QString("size")); QVERIFY(w.descending());
        w.setDir(tmp.path()); QCOMPARE(w.sortKey(), QString("added")); QVERIFY(w.descending());
        v.setFoldersFirst(false);

        v.setText("BILD"); QCOMPARE(names(), QString("bild 2.png|Bild 10.png"));
        v.setText("*.txt"); QCOMPARE(names(), QString("neu.txt|bericht.txt"));
        v.setAge("older"); QCOMPARE(names(), QString()); v.setAge("today"); QCOMPARE(names(), QString("neu.txt|bericht.txt")); // beide kamen heute
        QCOMPARE(v.total(), 5); QVERIFY(v.filtered());
        v.clearFilter(); QCOMPARE(v.count(), 5);
        v.setType(".png"); QCOMPARE(names(), QString("bild 2.png|Bild 10.png"));
        v.setType("document"); QCOMPARE(names(), QString("neu.txt|bericht.txt"));
        v.setType("folder"); QCOMPARE(names(), QString("Zeug"));
        QCOMPARE(v.endings().first().toMap()["id"].toString(), QString(".png"));
        const QDate t(2026, 12, 27);
        QVERIFY(FileView::ageFits("week", QDate(2026, 12, 21), t) && !FileView::ageFits("week", QDate(2026, 12, 20), t));
        QVERIFY(FileView::ageFits("older", QDate(2025, 12, 27), t) && !FileView::ageFits("older", QDate(2025, 12, 28), t));
    }
    void propertiesShowNameSizeAndDate() {
        const QString d = tmp.path() + "/eig"; QDir().mkpath(d + "/sub/leer");
        const QString lang = "nocta-error-report-2026-12-27-020002.txt";
        touch(d + "/" + lang, QByteArray(100352, 'x')); touch(d + "/sub/.versteckt", "12345");
        QFile::link(d, d + "/sub/kreis"); // darf nicht endlos laufen
        Properties p;
        const auto value = [](const QVariantMap &m, const QString &label) {
            for (const QVariant &r : m["rows"].toList()) if (r.toMap()["label"] == label) return r.toMap()["value"].toString();
            return QString();
        };
        QVariantMap m = p.describe({d + "/" + lang});
        QCOMPARE(m["name"].toString(), lang);
        QCOMPARE(value(m, "Größe"), QString("98 KB (100.352 Byte)"));
        QCOMPARE(value(m, "Ort"), d);
        QVERIFY2(value(m, "Geändert").startsWith("Heute, "), qPrintable(value(m, "Geändert")));
        QVERIFY(!m["counting"].toBool());

        QSignalSpy total(&p, &Properties::total);
        QVERIFY(p.describe({d})["counting"].toBool());
        QTRY_VERIFY(!total.isEmpty() && total.last().at(2).toBool());
        QCOMPARE(total.last().at(0).toString(), QString("98 KB (100.357 Byte)"));
        QCOMPARE(total.last().at(1).toString(), QString("3 Dateien, 2 Ordner"));
        // Verknüpfung auf einen Ordner zählt das Ziel, eine ins Leere sagt es
        total.clear(); p.describe({d + "/sub/kreis"});
        QTRY_VERIFY(!total.isEmpty() && total.last().at(2).toBool());
        QCOMPARE(total.last().at(1).toString(), QString("3 Dateien, 2 Ordner"));
        QFile::link(d + "/weg", d + "/tot");
        QCOMPARE(value(p.describe({d + "/tot"}), "Art"), QString("Verknüpfung ins Leere"));
        // Abgebrochen kommt nichts mehr
        total.clear(); p.describe({d}); p.stop();
        QTest::qWait(100); QVERIFY(total.isEmpty());
    }
    void moveAndTrash() {
        const QString d = tmp.path() + "/mv"; QDir().mkpath(d + "/ziel"); touch(d + "/m.txt");
        QCOMPARE(paste({d + "/m.txt"}, d + "/ziel", true), 1);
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
        QCOMPARE(paste({d + "/verweis"}, other.path(), true), 1);
        QVERIFY(QFile::exists(d + "/echt/wichtig.txt"));
        QVERIFY(!QFileInfo(d + "/verweis").isSymLink());
    }
    void failedCopyLeavesNothingBehind() {
        const QString d = tmp.path() + "/fail"; QDir().mkpath(d + "/src"); QDir().mkpath(d + "/ziel");
        touch(d + "/src/a.txt");
        QCOMPARE(::mkfifo(QFile::encodeName(d + "/src/pipe").constData(), 0600), 0); // nicht kopierbar
        CopyJob j;
        j.paths = QStringList{d + "/src", d + "/fehlt"}; j.dir = d + "/ziel"; j.move = false;
        j.run();
        QCOMPARE(j.ok, 0);
        QVERIFY(!j.error.isEmpty());
        QVERIFY(QDir(d + "/ziel").isEmpty());
        QVERIFY(QFile::exists(d + "/src/a.txt"));
    }
    void copiesInTheBackgroundAndCancels() {
        // Anderes Dateisystem: ohne geteilte Daten, also wirklich Byte für Byte
        QTemporaryDir other("/dev/shm/nocta-files-XXXXXX");
        if (!other.isValid() || Transfer::moves(Qt::NoModifier, {tmp.path()}, other.path())) QSKIP("kein zweites Dateisystem");
        const QString big = tmp.path() + "/gross.bin";
        QFile f(big); QVERIFY(f.open(QIODevice::WriteOnly)); f.write(QByteArray(200 << 20, 'x')); f.close();
        Copier c;
        QSignalSpy fin(&c, &Copier::finished);
        QElapsedTimer t; t.start();
        c.start({big}, other.path(), true);
        QVERIFY(t.elapsed() < 50); // kehrt sofort zurück
        QVERIFY(c.active());
        c.start({big}, other.path(), false);
        QCOMPARE(c.waiting(), 1);
        c.cancel();
        QTRY_COMPARE(fin.size(), 1);
        QCOMPARE(fin[0][1].toBool(), false);
        QVERIFY(!c.active());
        QVERIFY(QFile::exists(big)); // Verschieben abgebrochen: Original bleibt, nichts Halbes am Ziel
        QVERIFY(QDir(other.path()).isEmpty());
        c.start({big}, other.path(), true);
        QTRY_COMPARE_WITH_TIMEOUT(fin.size(), 2, 30000);
        QVERIFY2(fin[1][1].toBool(), qPrintable(fin[1][0].toString()));
        QVERIFY(!QFile::exists(big));
        QCOMPARE(QFileInfo(other.path() + "/gross.bin").size(), qint64(200) << 20);
    }
    // Solange die Passwortfrage offen ist, darf das Fenster nicht stehen
    void mountingDoesNotBlock() {
        fake("lsblk", "echo '{\"blockdevices\":[]}'");
        fake("udisksctl", "echo x >> \"$(dirname \"$0\")/zahl\"; sleep 1; echo \"Mounted $3 at /media/nocta/Windows\"");
        Fs f;
        QSignalSpy done(&f, &Fs::mounted);
        QElapsedTimer t; t.start();
        f.mount("/dev/x1");
        f.mount("/dev/x1"); // zweiter Klick fragt nicht noch einmal
        f.drives();
        QVERIFY(t.elapsed() < 500);
        QCOMPARE(f.busyDrives(), QStringList("/dev/x1"));
        QTRY_COMPARE(done.size(), 1);
        QCOMPARE(done[0][1].toString(), QString("/media/nocta/Windows"));
        QVERIFY(done[0][2].toString().isEmpty());
        QVERIFY(f.busyDrives().isEmpty());
        QCOMPARE(QFileInfo(tmp.path() + "/bin/zahl").size(), 2);
        fake("udisksctl", "echo 'Error mounting /dev/x1: GDBus.Error:org.freedesktop.UDisks2.Error.NotAuthorizedDismissed: Not authorized' >&2; exit 1");
        f.mount("/dev/x1");
        QTRY_COMPARE(done.size(), 2);
        QCOMPARE(done[1][2].toString(), QString("Passwortabfrage abgebrochen"));
        QSignalSpy out(&f, &Fs::ejected);
        fake("udisksctl", "echo 'target is busy' >&2; exit 1");
        f.eject("/dev/x1", true);
        QTRY_COMPARE(out.size(), 1);
        QCOMPARE(out[0][1].toString(), QString("Laufwerk wird noch benutzt"));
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
        Copier mover;
        QSignalSpy movedThere(&mover, &Copier::finished);
        mover.start({d + "/b"}, d + "/c2", true);
        QTRY_COMPARE(movedThere.size(), 1);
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
    // „Öffnen mit“ (D-166)
    void openWithCommands() {
        const auto e = [](const QByteArray &exec, const QByteArray &more = {}) {
            return OpenWith::parse("x.desktop", "[Desktop Entry]\nType=Application\nName=X y\nExec=" + exec + "\n" + more + "[Desktop Action a]\nExec=falsch\n", "de");
        };
        using L = QList<QStringList>;
        const QStringList two{"/a b", "/c"};
        QCOMPARE(OpenWith::commands(e("app --neu %F"), two), (L{{"app", "--neu", "/a b", "/c"}}));
        QCOMPARE(OpenWith::commands(e("app %u"), two), (L{{"app", "file:///a%20b"}, {"app", "file:///c"}}));
        QCOMPARE(OpenWith::commands(e("\"/opt/m n/app\" --datei=%f %% %c %k"), {"/c"}), (L{{"/opt/m n/app", "--datei=/c", "%", "X y"}}));
        QCOMPARE(OpenWith::commands(e("vim %f", "Terminal=true\n"), {"/c"}), (L{{"nocta-terminal", "--title", "X y", "-e", "vim", "/c"}}));
        // Windows-Programm aus dem Startmenü: ohne Feldcode, Datei als Windows-Pfad
        QCOMPARE(OpenWith::commands(e("nocta-run --open \"/w/N.exe\"", "X-Nocta-Lnk=/w/N.lnk\n"), {"/a b"}), (L{{"nocta-run", "--open", "/w/N.exe", "Z:\\a b"}}));
        QVERIFY(!e("app").takesFiles() && e("app %U").takesFiles());
        QVERIFY(e("app", "Hidden=true\n").name.isEmpty());
    }
    void openWithKeepsOtherDefaults() {
        const QString old = "[Default Applications]\ntext/plain=a.desktop\nimage/png=b.desktop\n\n[Added Associations]\ntext/plain=c.desktop;\n";
        QCOMPARE(OpenWith::withDefault(old, {"text/plain"}, "n.desktop"),
                 QString("[Default Applications]\ntext/plain=n.desktop\nimage/png=b.desktop\n\n[Added Associations]\ntext/plain=n.desktop;c.desktop;\n"));
        QCOMPARE(OpenWith::withDefault("", {"a/b"}, "n.desktop"), QString("[Default Applications]\na/b=n.desktop\n\n[Added Associations]\na/b=n.desktop;\n"));
    }
    void openWithChoosesAndRemembers() {
        const QString d = tmp.path() + "/ow", apps = tmp.path() + "/data/applications", conf = tmp.path() + "/conf", log = d + "/log";
        QDir().mkpath(d); QDir().mkpath(apps); QDir().mkpath(conf); QDir().mkpath(tmp.path() + "/leer");
        // Vorgabe des Systems, damit andere Programme auf dem Testrechner nicht stören
        touch(tmp.path() + "/leer/mimeapps.list", "[Default Applications]\ntext/plain=t-edit.desktop\napplication/zip=weg.desktop;t-zip.desktop\n");
        qputenv("XDG_DATA_DIRS", (tmp.path() + "/leer:/usr/share").toUtf8());
        qputenv("XDG_CONFIG_HOME", conf.toUtf8()); qputenv("XDG_CONFIG_DIRS", (tmp.path() + "/leer").toUtf8());
        const auto app = [&](const QByteArray &id, const QByteArray &more) {
            touch(apps + "/" + id + ".desktop", "[Desktop Entry]\nType=Application\nName=" + id + "\nExec=sh -c \"printf " + id + " > '" + log.toUtf8() + "'\" %f\n" + more);
        };
        app("t-edit", "MimeType=text/plain;\n"); app("t-code", "MimeType=application/x-shellscript;\n"); app("t-other", "");
        app("t-zip", "MimeType=application/zip;\n"); app("t-java", "NoDisplay=true\nMimeType=application/java-archive;\n");
        const QString sh = d + "/s.sh", jar = d + "/j.jar", txt = d + "/t.txt", raw = d + "/r.zzz";
        touch(sh, "#!/bin/sh\ntouch gelaufen\n"); touch(jar, QByteArray::fromHex("504b0304")); touch(txt); touch(raw, QByteArray::fromHex("00ff0001"));
        OpenWith ow;
        const auto ids = [&](const QStringList &p, bool rec) {
            QStringList out;
            for (const QVariant &a : ow.choices(p)["apps"].toList()) if (a.toMap()["recommended"].toBool() == rec && a.toMap()["id"].toString().startsWith("t-")) out << a.toMap()["id"].toString();
            return out;
        };
        QCOMPARE(ids({sh}, true), QStringList({"t-code.desktop", "t-edit.desktop"})); // erst genau, dann als Text
        QCOMPARE(ids({sh}, false), QStringList({"t-other.desktop", "t-zip.desktop"}));
        QCOMPARE(ids({sh, txt}, true), QStringList("t-edit.desktop"));
        // Java selbst steht zur Wahl, wird aber nicht von allein zur Standard-App
        QCOMPARE(OpenWith::defaultApp(jar), QString("t-zip.desktop"));
        QCOMPARE(ids({jar}, true), QStringList({"t-zip.desktop", "t-java.desktop"}));
        QVERIFY(!ow.choices({raw})["always"].toBool() && !fs.open(raw));
        // Doppelklick öffnet, führt nie aus
        QVERIFY(QFile::setPermissions(sh, QFile::permissions(sh) | QFile::ExeOwner));
        QVERIFY(fs.open(sh));
        const auto logged = [&] { QFile f(log); return f.open(QIODevice::ReadOnly) ? f.readAll() : QByteArray(); };
        QTRY_COMPARE(logged(), QByteArray("t-code"));
        QVERIFY(ow.setDefault("t-other.desktop", {sh}));
        QCOMPARE(OpenWith::defaultApp(sh), QString("t-other.desktop"));
        QCOMPARE(OpenWith::defaultApp(txt), QString("t-edit.desktop"));
        QVERIFY(fs.open(sh));
        QTRY_COMPARE(logged(), QByteArray("t-other"));
        QVERIFY(!QFile::exists(d + "/gelaufen"));
        // Ist die eingestellte App weg, gilt wieder die nächste
        QVERIFY(QFile::remove(apps + "/t-other.desktop"));
        QCOMPARE(OpenWith::defaultApp(sh), QString("t-code.desktop"));
    }
    void whatCanBeRun() {
        const QString d = tmp.path() + "/run"; QDir().mkpath(d);
        touch(d + "/a.sh", "echo"); touch(d + "/b.jar", QByteArray::fromHex("504b0304")); touch(d + "/c.BAT", "echo"); touch(d + "/d.txt", "echo"); touch(d + "/e", "#!/usr/bin/python3\n");
        OpenWith ow;
        QCOMPARE(ow.runKind(d + "/a.sh"), QString("script")); QCOMPARE(ow.runKind(d + "/b.jar"), QString("java"));
        QCOMPARE(ow.runKind(d + "/c.BAT"), QString("batch")); QCOMPARE(ow.runKind(d + "/d.txt"), QString());
        QCOMPARE(ow.runKind(d + "/e"), QString("script")); QCOMPARE(ow.runKind(d), QString());
        QCOMPARE(ow.runKind(QFileInfo("/bin/sh").canonicalFilePath()), QString("program"));
    }
};
QTEST_GUILESS_MAIN(FsTest)
#include "test_fs.moc"
