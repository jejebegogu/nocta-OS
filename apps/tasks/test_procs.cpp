// Tests: Parser für /proc und echtes Beenden eines Kindprozesses.
#include "procs.h"
#include <QProcess>
#include <QThread>
#include <QtTest>

class ProcsTest : public QObject {
    Q_OBJECT
private slots:
    void statWithSpacesAndParens() {
        StatLine s;
        const QString l = "1234 (Web Content (x)) S 1 1234 1234 0 -1 4194560 100 0 0 0 250 50 0 0 20 0 30 0 500 900000000 4096 18446744073709551615";
        QVERIFY(parseStat(l, s));
        QCOMPARE(s.comm, QString("Web Content (x)"));
        QCOMPARE(s.state, 'S');
        QCOMPARE(s.ticks, quint64(300));
        QCOMPARE(s.rssPages, qint64(4096));
        QVERIFY(!parseStat("kaputt", s));
    }
    void cpuAndMem() {
        quint64 t, i;
        QVERIFY(parseCpuTotal("cpu  100 0 50 800 50 0 0 0 0 0", t, i));
        QCOMPARE(t, quint64(1000)); QCOMPARE(i, quint64(850));
        qint64 mt, ma;
        QVERIFY(parseMem("MemTotal:  1000 kB\nMemFree: 10 kB\nMemAvailable:  400 kB\n", mt, ma));
        QCOMPARE(mt, qint64(1024000)); QCOMPARE(ma, qint64(409600));
    }
    void realProcessesAndStop() {
        Procs p;
        QProcess child; child.start("sleep", {"30"}); QVERIFY(child.waitForStarted());
        const int pid = int(child.processId());
        // Direkt nach fork kann der Kindprozess noch vor exec stehen (Name/Speicher des Elternteils):
        // bis zu 2 s auf „sleep“ warten statt nur einmal zu lesen
        p.refresh();
        QVariantList l;
        bool found = false;
        for (int n = 0; n < 40 && !found; ++n) {
            if (n) QThread::msleep(50);
            l = p.refresh();
            for (const QVariant &v : l) { const auto m = v.toMap(); if (m["pid"].toInt() == pid) { found = m["name"] == "sleep" && m["own"].toBool() && m["mem"].toLongLong() > 0; } }
        }
        QVERIFY(found);
        // Kernel-Threads markiert (kthreadd hat PID 2, sofern sichtbar)
        for (const QVariant &v : l) { const auto m = v.toMap(); if (m["pid"].toInt() == 2) QVERIFY(m["kernel"].toBool()); }
        QVERIFY(p.memTotal() > 0 && p.memUsed() > 0 && p.memUsed() <= p.memTotal());
        QVERIFY(p.alive(pid));
        QCOMPARE(p.stop(pid, false), QString());
        QVERIFY(child.waitForFinished(3000));
        QVERIFY(!p.alive(pid));
        QCOMPARE(p.stop(1, false), QString("Dieser Prozess kann nicht beendet werden"));
    }
};
QTEST_GUILESS_MAIN(ProcsTest)
#include "test_procs.moc"
