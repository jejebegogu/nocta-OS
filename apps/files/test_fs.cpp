// Tests der Dateioperationen auf echtem Dateisystem (Temp-Ordner, XDG_DATA_HOME umgebogen).
#include "fs.h"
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
    void initTestCase() { qputenv("XDG_DATA_HOME", (tmp.path() + "/data").toUtf8()); }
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
    void kindsAndSizes() {
        const QString d = tmp.path();
        touch(d + "/x.png", QByteArray::fromHex("89504e470d0a1a0a")); touch(d + "/y.rs", "fn main() {}");
        QCOMPARE(fs.kind(d), QString("folder"));
        QCOMPARE(fs.kind(d + "/x.png"), QString("image"));
        QCOMPARE(fs.humanBytes(1536), QString("1,5 KB"));
        QCOMPARE(fs.humanBytes(12), QString("12 Byte"));
    }
};
QTEST_GUILESS_MAIN(FsTest)
#include "test_fs.moc"
