// Liest eine nachgestellte konsole.log, wie sie melden.sh und zuschauen.py schreiben
#include "console.h"
#include <QBuffer>
#include <QTemporaryDir>
#include <QTest>

class ConsoleTest : public QObject {
    Q_OBJECT
    QTemporaryDir dir;
    QString path() { return dir.filePath("konsole.log"); }
    void write(const QByteArray &d, QIODevice::OpenMode m = QIODevice::Append) {
        QFile f(path());
        QVERIFY(f.open(QIODevice::WriteOnly | m));
        f.write(d);
    }
    static QByteArray job(const char *step, const char *end) {
        return QByteArray("\r\nNOCTA-LAUF: {\"titel\":\"Dock\",\"sha\":\"abc\",\"art\":\"bau\",\"schritt\":") + step
            + ",\"start\":10,\"zeit\":20,\"lauf\":7,\"ende\":" + end + "}\r\n";
    }
    static QByteArray picture() {
        QImage img(64, 40, QImage::Format_RGB32);
        img.fill(Qt::red);
        QByteArray raw;
        QBuffer b(&raw);
        b.open(QIODevice::WriteOnly);
        img.save(&b, "JPEG");
        return "\r\nNOCTA-BILD: " + raw.toBase64() + "\r\n";
    }
private slots:
    void follows() {
        write("nocta-bau login: ", QIODevice::Truncate);
        Console c(path());
        c.poll();
        QCOMPARE(c.rowCount(), 0);
        write(job("5", "null") + "NOCTA-AUSGABE: [\"Compiling a\",\"Compiling b\"]\r\nNOCTA-AUSG");
        c.poll();
        QCOMPARE(c.job()["schritt"].toInt(), 5);
        QCOMPARE(c.rowCount(), 2);
        write("ABE: [\"c\"]\r\n[ 1.2] kernel: NOCTA-BILD: kaputt%%\r\nNOCTA-AUSGABE: [\"zerris[ 1.3] eth0\r\n");
        c.poll();
        QCOMPARE(c.rowCount(), 3);
        QCOMPARE(c.data(c.index(2), Qt::DisplayRole).toString(), QString("c"));
        QCOMPARE(c.frame(), 0);
        write(picture());
        c.poll();
        QCOMPARE(c.frame(), 1);
        QCOMPARE(c.image().size(), QSize(64, 40));
        write(job("5", "\"success\""));
        c.poll();
        QCOMPARE(c.frame(), 0); // das Test-Nocta ist aus
        QCOMPARE(c.job()["ende"].toString(), QString("success"));
    }
    void restart() {
        write(job("2", "null") + QByteArray(5000, 'x') + "\n", QIODevice::Truncate);
        Console c(path());
        c.poll();
        QVERIFY(!c.job().isEmpty());
        write("neu\n", QIODevice::Truncate);
        c.poll();
        QVERIFY(c.job().isEmpty());
    }
    void bounded() {
        write("", QIODevice::Truncate);
        Console c(path());
        for (int i = 0; i < 300; ++i) write("NOCTA-AUSGABE: [\"1\",\"2\",\"3\",\"4\",\"5\",\"6\",\"7\",\"8\",\"9\",\"10\"]\n");
        c.poll();
        QVERIFY(c.rowCount() <= Console::MaxLines + 200);
    }
};
QTEST_GUILESS_MAIN(ConsoleTest)
#include "test_console.moc"
