// Tests für die Schreib-App: Tinte, Ablage, Zeichenfläche (Stift, Finger, Handballen), Text, Export
#include "canvas.h"
#include "glass.h"
#include "calc.h"
#include "dice.h"
#include "library.h"
#include "recognize.h"
#include "textbox.h"
#include <QScopeGuard>
#include <QImage>
#include <QPainter>
#include <QPointingDevice>
#include <QDir>
#include <QGuiApplication>
#include <QQuickWindow>
#include <QSignalSpy>
#include "sidebutton.h"
#include <QTabletEvent>
#include <QTemporaryDir>
#include <QTest>
#include <cmath>
#include <poppler-qt6.h>

namespace {
ink::Points wave(double x, double y, int n = 60) {
    ink::Modeler m;
    m.begin(ink::Gel, 0.6, 0.45, 1);
    for (int i = 0; i < n; i++) m.add({x + i * 0.4, y + 3 * std::sin(i * 0.15)}, i * 0.007, 0.5);
    return m.finish();
}
} // namespace

class NotesTest : public QObject {
    Q_OBJECT
    QTemporaryDir m_home;
    std::unique_ptr<QQuickWindow> m_win;
    NoteCanvas *m_c = nullptr;
    QPointingDevice *m_touch = nullptr;
    QPointingDevice m_pen{"Stift", 1, QInputDevice::DeviceType::Stylus, QPointingDevice::PointerType::Pen, QInputDevice::Capability::Pressure, 1, 2};
    QPointingDevice m_rubber{"Radierer", 2, QInputDevice::DeviceType::Stylus, QPointingDevice::PointerType::Eraser, QInputDevice::Capability::Pressure, 1, 0};
    quint64 m_ms = 1000;

    void tablet(QEvent::Type t, QPointF p, Qt::MouseButton b, Qt::MouseButtons bs, bool eraser = false) {
        QTabletEvent e(t, eraser ? &m_rubber : &m_pen, p, p, bs & Qt::LeftButton ? 0.5 : 0, 0, 0, 0, 0, 0, Qt::NoModifier, b, bs);
        e.setTimestamp(m_ms += 6);
        QCoreApplication::sendEvent(m_win.get(), &e);
    }
    void near(bool in) {
        QEvent e(in ? QEvent::TabletEnterProximity : QEvent::TabletLeaveProximity);
        QCoreApplication::sendEvent(qApp, &e);
    }
    void stroke(QPointF a, QPointF b, bool eraser = false, int steps = 30, int holdMs = 0) {
        near(true);
        tablet(QEvent::TabletPress, a, Qt::LeftButton, Qt::LeftButton, eraser);
        for (int i = 1; i <= steps; i++) tablet(QEvent::TabletMove, a + (b - a) * i / steps, Qt::NoButton, Qt::LeftButton, eraser);
        if (holdMs) QTest::qWait(holdMs);
        tablet(QEvent::TabletRelease, b, Qt::LeftButton, Qt::NoButton, eraser);
        near(false);
    }
    QString book(const QVariantMap &style = {{"kind", "lined"}, {"spacing", 8}}, const QString &name = "Test") {
        Library l;
        const QVariantMap r = l.createNotebook(l.root(), name, style, "#2a9d8f");
        return r.value("path").toString();
    }
    const Elements &items(int page = 0) { return m_c->book()->page(page).items; }

private slots:
    void initTestCase() {
        QVERIFY(m_home.isValid());
        qputenv("HOME", m_home.path().toUtf8());
        qputenv("XDG_CONFIG_HOME", (m_home.path() + "/conf").toUtf8());
        m_touch = QTest::createTouchDevice();
        m_win = std::make_unique<QQuickWindow>();
        m_win->resize(900, 700);
        m_c = new NoteCanvas(m_win->contentItem());
        m_c->setSize({900, 700});
        m_c->setSoundVolume(0);
        m_win->show();
        QVERIFY(QTest::qWaitForWindowExposed(m_win.get()));
    }
    void init() {
        m_c->closeNotebook();
        m_c->setTool("pen");
        m_c->setProperty("fingerDraw", false);
        m_c->setHorizontal(false);
        m_c->setPalmMode(1);
        QDir(Library().root()).removeRecursively();
        QTest::qWait(1); // Handballen-Uhr
    }
    void cleanupTestCase() { m_win.reset(); }

    // ---- Tinte

    void inkFollowsPenAndSmooths() {
        // Langsam gezogene Gerade mit Zittern: danach deutlich ruhiger, Enden bleiben am Ort
        ink::Modeler m;
        m.begin(ink::Fineliner, 0.4, 0.6, 1);
        const int n = 200;
        double raw = 0;
        for (int i = 0; i < n; i++) {
            const double j = (i % 2 ? 0.12 : -0.12);
            raw = qMax(raw, std::abs(j));
            m.add({i * 0.05, 10 + (i && i < n - 1 ? j : 0)}, i * 0.007, 0.5);
        }
        const ink::Points p = m.finish();
        double off = 0;
        for (const ink::Point &q : p) if (q.x > 1 && q.x < 9) off = qMax(off, std::abs(double(q.y) - 10));
        QVERIFY2(off < raw * 0.35, qPrintable(QString::number(off)));
        QVERIFY(std::abs(p.first().x) < 0.3 && std::abs(p.last().x - (n - 1) * 0.05) < 0.3);
    }
    void gelPenReactsToPressure() {
        const auto width = [](double pressure) {
            ink::Modeler m;
            m.begin(ink::Gel, 1, 0.4, 1);
            for (int i = 0; i < 60; i++) m.add({i * 0.3, 0}, i * 0.007, pressure);
            const ink::Points p = m.display();
            return p[p.size() / 2].r;
        };
        QVERIFY(width(0.9) > width(0.15) * 1.25);
    }
    void eraserCutsInTwo() {
        const ink::Points p = wave(0, 0);
        QVERIFY(ink::hits(p, {12, -10}, {12, 10}, 1));
        QVERIFY(!ink::hits(p, {12, 20}, {12, 30}, 1));
        QCOMPARE(ink::cut(p, {12, -10}, {12, 10}, 1).size(), 2);
    }

    void eraserStopsAtCrossings() { // Kreuz: vom waagrechten Strich geht nur der rechte Arm
        const auto line = [](QPointF a, QPointF b) { ink::Points p; for (int i = 0; i <= 20; i++) { const QPointF q = a + (b - a) * i / 20; p << ink::Point{float(q.x()), float(q.y()), 0.3f}; } return p; };
        const ink::Points across = line({0, 0}, {20, 0}), down = line({8, -10}, {8, 10});
        const auto left = ink::cutToCrossings(across, {&down}, {15, -1}, {15, 1}, 1);
        QCOMPARE(left.size(), 1);
        QVERIFY(std::abs(ink::bounds(left[0]).right() - 8.3) < 0.05);
        QCOMPARE(ink::cutToCrossings(across, {}, {15, -1}, {15, 1}, 1).size(), 0); // ohne Kreuzung ganz
        QCOMPARE(ink::cutToCrossings(across, {&down}, {15, 5}, {15, 6}, 1).size(), 1); // daneben
    }

    // ---- Ablage

    void pageRoundTrip() {
        TextStyle t;
        t.text = "Grüße\nzweite Zeile";
        t.family = "Inter";
        t.bold = t.frame = true;
        t.pitch = 8;
        TextStyle n = t;
        n.frame = n.aligned = false;
        n.fill = 0xffffe98a;
        const Elements in{makeStroke(ink::Gel, 0xff112233, wave(5, 5)), makeImage("a.png", 3, {40, 50}, {30, 20}, 15, {0.1, 0.2, 0.5, 0.6}),
                          makeText(t, 0xffc0392b, {60, 60}, {80, 20}), makeText(n, 0xff000000, {90, 90}, {60, 60}, 5)};
        Elements out;
        QVERIFY(Notebook::decode(Notebook::encode(in), &out));
        QCOMPARE(out.size(), 4);
        QCOMPARE(out[0]->pts.size(), in[0]->pts.size());
        QCOMPARE(out[0]->color, in[0]->color);
        QCOMPARE(out[1]->crop, in[1]->crop);
        QCOMPARE(out[1]->pdfPage, 3);
        QCOMPARE(out[2]->text.text, t.text);
        QVERIFY(out[2]->text.bold && out[2]->text.frame && out[2]->text.aligned && !out[2]->note());
        QVERIFY(out[3]->note() && !out[3]->text.aligned);
        QCOMPARE(out[3]->angle, 5.0);
        Elements junk;
        QVERIFY(!Notebook::decode("kaputt", &junk));
    }
    void folders() {
        Library l;
        QCOMPARE(l.createFolder(l.root(), "Schule"), QString());
        QVERIFY(!l.createFolder(l.root(), "Schule").isEmpty());
        const QString b = book();
        QCOMPARE(l.list(l.root()).size(), 2);
        QCOMPARE(l.move(b, l.root() + "/Schule"), QString());
        QCOMPARE(l.list(l.root()).size(), 1);
        QCOMPARE(l.search("tes").size(), 1);
        const QString now = l.root() + "/Schule/Test.nocta-notiz";
        QCOMPARE(l.duplicate(now), QString());
        QCOMPARE(l.rename(now, "Bio"), QString());
        QCOMPARE(l.list(l.root() + "/Schule").size(), 2);
        l.saveSettings(QVariantMap{{"tool", "gel"}});
        QCOMPARE(l.loadSettings().toMap().value("tool").toString(), QString("gel"));
    }

    // ---- Schreiben

    void penWritesAndSaves() {
        const QString b = book();
        QCOMPARE(m_c->openNotebook(b), QString());
        stroke({200, 300}, {500, 320});
        stroke({200, 400}, {500, 420});
        QCOMPARE(items().size(), 2);
        m_c->undo();
        QCOMPARE(items().size(), 1);
        m_c->redo();
        QCOMPARE(items().size(), 2);
        m_c->closeNotebook();
        QVERIFY(Notebook::flush());
        QCOMPARE(m_c->openNotebook(b), QString());
        QCOMPARE(items().size(), 2);
    }
    void eraserTipErasesAndPenComesBack() {
        m_c->openNotebook(book());
        stroke({200, 300}, {500, 300});
        stroke({350, 200}, {350, 400}, true); // untere Stifttaste: Radierende
        QCOMPARE(items().size(), 2);
        QVERIFY(!m_c->erasing());
        stroke({200, 500}, {500, 500});
        QCOMPARE(items().size(), 3);
        // „Nur Textmarker radieren“ lässt Tinte stehen
        m_c->setProperty("eraserMarkerOnly", true);
        stroke({250, 200}, {250, 400}, true);
        QCOMPARE(items().size(), 3);
        m_c->setProperty("eraserMarkerOnly", false);
    }
    void eraserButtonStaysAfterHold() {
        m_c->openNotebook(book());
        for (int i = 0; i < 5; i++) stroke({200.0 + 60 * i, 200}, {200.0 + 60 * i, 500});
        const auto hover = [&](bool rubber) { near(true); tablet(QEvent::TabletMove, {300, 150}, Qt::NoButton, Qt::NoButton, rubber); };
        // Taste nur angetippt: der Stift schreibt weiter
        hover(true);
        near(false);
        hover(false);
        QVERIFY(!m_c->erasing());
        // Kurz gehalten, losgelassen: ein Strich lang Radierer
        hover(true);
        QTest::qWait(230);
        near(false);
        hover(false);
        QVERIFY(m_c->erasing());
        stroke({180, 300}, {280, 300});
        QCOMPARE(items().size(), 7);
        QVERIFY(!m_c->erasing());
        stroke({180, 400}, {280, 400});
        QCOMPARE(items().size(), 8);
        // Taste mitten im Radieren losgelassen: es geht radierend weiter
        near(true);
        tablet(QEvent::TabletPress, {300, 300}, Qt::LeftButton, Qt::LeftButton, true);
        for (int i = 1; i <= 10; i++) tablet(QEvent::TabletMove, {300.0 + 4 * i, 300}, Qt::NoButton, Qt::LeftButton, true);
        tablet(QEvent::TabletRelease, {340, 300}, Qt::LeftButton, Qt::NoButton, true);
        near(false);
        stroke({342, 300}, {460, 300});
        QCOMPARE(items().size(), 11);
        QTest::qWait(120);
        stroke({342, 600}, {460, 600});
        QCOMPARE(items().size(), 12);
        QVERIFY(!m_c->erasing());
        // Zweimal gehalten: doch nicht
        for (int i = 0; i < 2; i++) { hover(true); QTest::qWait(230); near(false); hover(false); }
        QVERIFY(!m_c->erasing());
    }
    void holdMakesStraight() {
        m_c->openNotebook(book());
        near(true);
        tablet(QEvent::TabletPress, {200, 300}, Qt::LeftButton, Qt::LeftButton);
        for (int i = 1; i <= 40; i++) tablet(QEvent::TabletMove, {200.0 + i * 6, 300 + 7 * std::sin(i * 0.16)}, Qt::NoButton, Qt::LeftButton);
        QTest::qWait(600);
        tablet(QEvent::TabletMove, {450, 420}, Qt::NoButton, Qt::LeftButton); // noch ziehbar
        tablet(QEvent::TabletRelease, {450, 420}, Qt::LeftButton, Qt::NoButton);
        near(false);
        const ink::Points &p = items()[0]->pts;
        for (const ink::Point &q : p) QVERIFY(ink::segmentDistance(q.pos(), p.first().pos(), p.last().pos()) < 0.02);
        QVERIFY(p.last().y - p.first().y > 10);
    }
    // Wie von Hand: Ecken ablaufen, dabei leicht wackeln, am Ende halten
    void sketch(const QVector<QPointF> &way, QPointF drag = {}) {
        near(true);
        tablet(QEvent::TabletPress, way[0], Qt::LeftButton, Qt::LeftButton);
        int k = 0;
        for (int i = 1; i < way.size(); i++)
            for (int j = 1; j <= 20; j++, k++)
                tablet(QEvent::TabletMove, way[i - 1] + (way[i] - way[i - 1]) * j / 20 + QPointF(std::sin(k * 0.4), std::cos(k * 0.3)) * 1.5, Qt::NoButton, Qt::LeftButton);
        QTest::qWait(600);
        if (!drag.isNull()) tablet(QEvent::TabletMove, drag, Qt::NoButton, Qt::LeftButton);
        tablet(QEvent::TabletRelease, drag.isNull() ? way.last() : drag, Qt::LeftButton, Qt::NoButton);
        near(false);
    }
    void holdMakesShapes() {
        m_c->openNotebook(book());
        sketch({{200, 200}, {420, 206}, {416, 330}, {203, 326}, {201, 204}});
        QVector<QPointF> c = shape::anchors(items().last()->pts);
        QCOMPARE(c.size(), 5); // Anfang = Ende
        QCOMPARE(c.first(), c.last());
        for (int i = 0; i < 4; i++) QVERIFY(qMin(std::abs(c[i].x() - c[i + 1].x()), std::abs(c[i].y() - c[i + 1].y())) < 0.01);

        QVector<QPointF> round;
        for (int i = 0; i <= 24; i++) round << QPointF(300 + 90 * std::cos(i * M_PI / 12), 480 + 84 * std::sin(i * M_PI / 12));
        const auto spread = [&] {
            const ink::Points &p = items().last()->pts;
            const QPointF m = ink::bounds(p).center();
            double lo = 1e9, hi = 0;
            for (const ink::Point &q : p) { const double r = QLineF(m, q.pos()).length(); lo = qMin(lo, r); hi = qMax(hi, r); }
            return qMakePair(lo, hi);
        };
        sketch(round);
        QVERIFY(spread().second - spread().first < 0.02);
        const double was = spread().second;
        sketch(round, {480, 480}); // weitergezogen: doppelt so groß
        QVERIFY(std::abs(spread().second / was - 2) < 0.1);
        QVERIFY(spread().second - spread().first < 0.02);

        // Ein Buchstabe bleibt einer, auch wenn der Stift stehen bleibt
        sketch({{600, 200}, {650, 204}, {604, 260}, {650, 262}});
        QVERIFY(shape::anchors(items().last()->pts).isEmpty());
    }
    void heldLineSnapsToEnd() {
        m_c->openNotebook(book());
        sketch({{200, 300}, {400, 260}});
        sketch({{408, 266}, {470, 420}});
        QCOMPARE(items().size(), 2);
        const QPointF end = items()[0]->pts.last().pos();
        QCOMPARE(items()[1]->pts.first().pos(), end);
        sketch({{476, 414}, {205, 306}}); // schließt das Dreieck
        QCOMPARE(items()[2]->pts.first().pos(), items()[1]->pts.last().pos());
        QCOMPARE(items()[2]->pts.last().pos(), items()[0]->pts.first().pos());
        sketch({{440, 262}, {520, 262}}); // zu weit weg: bleibt für sich
        QVERIFY(QLineF(items()[3]->pts.first().pos(), end).length() > 5);
    }
    // Dasselbe Notizbuch auf zwei Flächen: gleicher Inhalt sofort, jede an ihrer Stelle, ein Verlauf
    void sameBookTwice() {
        const QString dir = book({{"kind", "blank"}});
        m_c->openNotebook(dir);
        m_c->addPage(0);
        m_c->addPage(1);
        auto *other = new NoteCanvas(m_win->contentItem());
        const auto tidy = qScopeGuard([&] { delete other; m_c->setSize({900, 700}); });
        m_c->setSize({440, 700});
        other->setPosition({460, 0});
        other->setSize({440, 700});
        other->setSoundVolume(0);
        QCOMPARE(other->openNotebook(dir), QString());
        QCOMPARE(other->book(), m_c->book());
        m_c->goToPage(0);
        other->goToPage(2);
        QCOMPARE(m_c->currentPage(), 0);
        QCOMPARE(other->currentPage(), 2);
        stroke({100, 200}, {200, 220});
        QCOMPARE(items(0).size(), 1);
        stroke({560, 200}, {660, 220});
        QCOMPARE(items(2).size(), 1);
        QCOMPARE(items(0).size(), 1);
        // Links auf derselben Seite: dort steht der Strich ohne Umweg, noch während des Schreibens
        m_c->goToPage(2);
        const auto dark = [&](NoteCanvas *c, QPointF p) { return QColor(m_win->grabWindow().pixel((c->mapToScene(p) * m_win->devicePixelRatio()).toPoint())).lightness() < 120; };
        const QVariant thin = m_c->property("penWidth");
        const auto back = qScopeGuard([&] { m_c->setProperty("penWidth", thin); });
        for (NoteCanvas *c : {m_c, other}) c->setProperty("penWidth", 3);
        QTest::qWait(300);
        const QPointF on(100, 300);
        near(true);
        tablet(QEvent::TabletPress, {520, 300}, Qt::LeftButton, Qt::LeftButton);
        for (int i = 1; i <= 40; i++) tablet(QEvent::TabletMove, {520.0 + i * 3, 300}, Qt::NoButton, Qt::LeftButton);
        QTRY_VERIFY(dark(other, on));
        QTRY_VERIFY(dark(m_c, on));
        // Über die Mitte gezogen gehört der Stift weiter der rechten Seite
        tablet(QEvent::TabletMove, {300, 300}, Qt::NoButton, Qt::LeftButton);
        QVERIFY(!m_c->property("busy").toBool());
        tablet(QEvent::TabletRelease, {520, 300}, Qt::LeftButton, Qt::NoButton);
        near(false);
        QTest::qWait(200);
        QCOMPARE(items(2).size(), 2);
        QVERIFY(dark(m_c, on) && dark(other, on));
        // Seite davor eingefügt: rechts bleibt die gleiche Seite stehen
        const PagePtr was = m_c->book()->pages[2];
        m_c->addPage(0);
        QCOMPARE(other->currentPage(), 3);
        QCOMPARE(other->book()->pages[other->currentPage()], was);
        // Rückgängig wirkt auf den gemeinsamen Verlauf, egal von wo
        other->undo();
        QCOMPARE(m_c->pageCount(), 3);
        m_c->undo();
        QCOMPARE(items(2).size(), 1);
        // Eine zu: die andere arbeitet weiter, gespeichert wird alles
        m_c->closeNotebook();
        stroke({560, 400}, {660, 420});
        QCOMPARE(other->book()->page(2).items.size(), 2);
        other->closeNotebook();
        QVERIFY(Notebook::flush());
        m_c->openNotebook(dir);
        QCOMPARE(items(2).size(), 2);
    }
    void behindTakesNoPenAndStaysWhole() {
        m_c->openNotebook(book());
        m_c->setEnabled(false); // liegt hinter dem anderen
        stroke({300, 300}, {500, 300});
        QCOMPARE(items().size(), 0);
        m_c->setEnabled(true);
        stroke({300, 300}, {500, 300});
        QCOMPARE(items().size(), 1);
        // Etwas kleiner gezoomt als die Breite: schmaler gemacht passt das Blatt wieder ganz hinein
        const double full = m_c->property("zoomPercent").toDouble();
        m_c->zoomTo(full * 0.9);
        m_c->setSize({450, 700});
        QVERIFY(m_c->property("zoomPercent").toDouble() < full * 0.6);
        m_c->setSize({900, 700});
    }
    void zoomStaysLight() {
        m_c->openNotebook(book());
        stroke({300, 300}, {600, 300});
        QTest::qWait(500);
        const auto wheel = [&](int by) {
            QWheelEvent e({450, 350}, {450, 350}, {0, by}, {0, 0}, Qt::NoButton, Qt::ControlModifier, Qt::NoScrollPhase, false);
            QCoreApplication::sendEvent(m_c, &e);
        };
        for (int i = 0; i < 20; i++) { wheel(12); QTest::qWait(5); }
        QTest::qWait(500);
        QSignalSpy tiles(m_c, &NoteCanvas::painted);
        for (int i = 0; i < 20; i++) { wheel(-16); QTest::qWait(5); }
        QCOMPARE(tiles.size(), 0); // in der alten Auflösung wird nichts mehr gerechnet
        QTest::qWait(500);
        QVERIFY(tiles.size() > 0);
    }
    // Ein Zettel am Rand hängt über das Blatt hinaus, lässt sich dort anfassen und beschreiben und fehlt auch beim Ausgeben nicht
    void hangsOverTheEdge() {
        const QString dir = book({{"kind", "blank"}, {"spacing", 8}});
        m_c->openNotebook(dir);
        for (int i = 0; i < 12; i++) {
            QWheelEvent e({450, 200}, {450, 200}, {0, -120}, {0, -120}, Qt::NoButton, Qt::ControlModifier, Qt::NoScrollPhase, false);
            QCoreApplication::sendEvent(m_c, &e);
        }
        QImage yellow(400, 300, QImage::Format_RGB32);
        yellow.fill(QColor(255, 220, 60));
        const QString file = m_home.path() + "/gelb.png";
        QVERIFY(yellow.save(file));
        QCOMPARE(m_c->insertFile(file, false), QString());
        QTest::qWait(500);
        const double zoom = m_c->zoomPercent() * 5.2 / 100;
        QVERIFY2(210 * zoom < 700, qPrintable(QString::number(zoom)));
        const auto box = [&] { return m_c->property("selectionBox").toRectF(); };
        const double edge = 450 + 105 * zoom; // rechter Rand der Seite
        const QPointF grip = box().center(), to(edge, grip.y());
        near(true);
        tablet(QEvent::TabletPress, grip, Qt::LeftButton, Qt::LeftButton);
        QTest::qWait(500); // erst halten, dann greift er
        for (int i = 1; i <= 20; i++) tablet(QEvent::TabletMove, grip + (to - grip) * i / 20, Qt::NoButton, Qt::LeftButton);
        tablet(QEvent::TabletRelease, to, Qt::LeftButton, Qt::NoButton);
        near(false);
        const QPointF out(edge + box().width() / 4, box().center().y()), in(edge - box().width() / 4, out.y());
        const double width = box().width();
        const auto at = [&](QPointF p) { return m_win->grabWindow().pixelColor((p * m_win->devicePixelRatio()).toPoint()); };
        const auto isYellow = [&](QPointF p) { const QColor c = at(p); return c.red() > 230 && c.green() > 190 && c.blue() < 110; };
        m_c->clearSelection();
        QTRY_VERIFY(isYellow(out));
        QVERIFY(isYellow(in));
        QVERIFY(QColor(m_c->colorAt(out)).blue() < 110); // auch für Pipette und Glas
        QVERIFY(!isYellow(out + QPointF(width, 0)));

        stroke(out - QPointF(15, 0), out + QPointF(15, 0)); // darauf schreiben
        QCOMPARE(items().size(), 2);
        QTRY_VERIFY(at(out).lightness() < 135);
        stroke(out + QPointF(0, -20), out + QPointF(0, 20), true);
        QTRY_VERIFY(isYellow(out));
        m_c->undo();
        QTRY_VERIFY(at(out).lightness() < 135);

        m_c->setTool("hand");
        stroke(out + QPointF(0, 12), out + QPointF(0, 12)); // antippen neben dem Blatt
        QVERIFY(m_c->selected());
        m_c->deleteSelection();
        QTRY_VERIFY(!isYellow(out));
        QCOMPARE(at(out), at(out + QPointF(width, 0))); // die Tinte allein zeigt sich dort nicht
        m_c->undo();
        QTRY_VERIFY(isYellow(out + QPointF(0, 12)));
        m_c->saveNow();
        QVERIFY(Notebook::flush());
        QString error;
        const auto go = [](double) { return true; };
        QVERIFY(Library::writeExport(dir, "png", m_home.path() + "/hang.png", 0, 0, go, &error));
        const QImage png(m_home.path() + "/hang.png");
        const double wide = png.width() * 25.4 / 200;
        QVERIFY2(wide > 215, qPrintable(QString::number(wide)));
        QVERIFY(Library::writeExport(dir, "pdf", m_home.path() + "/hang.pdf", 0, 0, go, &error));
        const auto pdf = Poppler::Document::load(m_home.path() + "/hang.pdf");
        QVERIFY(pdf);
        QVERIFY(std::abs(pdf->page(0)->pageSizeF().width() * 25.4 / 72 - wide) < 1);
    }
    void oneWindowPerNotebook() {
        const QString dir = book();
        const QString name = QDir::tempPath() + "/nocta-notes-" + QCryptographicHash::hash(QFileInfo(dir).canonicalFilePath().toUtf8(), QCryptographicHash::Sha1).toHex().left(16) + ".lock";
        const QByteArray was = qgetenv("XDG_RUNTIME_DIR");
        qputenv("XDG_RUNTIME_DIR", QDir::tempPath().toUtf8());
        {
            QLockFile other(name); // wie ein zweites Penumbra
            QVERIFY(other.tryLock(0));
            QVERIFY(!m_c->openNotebook(dir).isEmpty());
            QVERIFY(!m_c->book());
        }
        QVERIFY(m_c->openNotebook(dir).isEmpty());
        QVERIFY(!QLockFile(name).tryLock(0));
        m_c->closeNotebook();
        QVERIFY(QLockFile(name).tryLock(0));
        qputenv("XDG_RUNTIME_DIR", was);
    }
    // Nach dem Schreiben darf nichts weiterlaufen: Ein Timer ohne Pause kostete einen ganzen Kern
    void restsAfterWriting() {
        struct Counter : QObject {
            int timers = 0;
            bool eventFilter(QObject *, QEvent *e) override { timers += e->type() == QEvent::Timer; return false; }
        } counter;
        m_c->openNotebook(book());
        stroke({300, 300}, {500, 300});
        QTest::qWait(400);
        qApp->installEventFilter(&counter);
        QTest::qWait(500);
        QVERIFY2(counter.timers < 60, qPrintable(QString::number(counter.timers)));
    }
    void fingerMovesPalmDoesNot() {
        m_c->openNotebook(book());
        const auto swipe = [&](int id, QPointF a, double dy, bool release = true) {
            QTest::touchEvent(m_win.get(), m_touch).press(id, a.toPoint());
            for (int i = 1; i <= 8; i++) { QTest::touchEvent(m_win.get(), m_touch).move(id, (a + QPointF(0, dy * i / 8)).toPoint()); QTest::qWait(4); }
            if (release) QTest::touchEvent(m_win.get(), m_touch).release(id, (a + QPointF(0, dy)).toPoint());
        };
        const auto pos = [&] { return m_c->scrollPosition(); };
        m_c->setPalmMode(0); // die Uhr des vorigen Tests zählt hier nicht
        const double start = pos();
        swipe(1, {450, 500}, -200, false);
        QVERIFY(pos() > start + 0.05); // ein Finger schiebt das Blatt
        QTest::qWait(120);
        QTest::touchEvent(m_win.get(), m_touch).release(1, QPoint(450, 300));
        QCOMPARE(items().size(), 0);   // und schreibt nicht
        QTest::qWait(1500);
        m_c->setPalmMode(1);

        // Hand landet knapp vor dem Stift und rutscht: wird zurückgenommen
        const double was = pos();
        swipe(2, {600, 500}, -60, false);
        QVERIFY(std::abs(pos() - was) > 1e-4);
        near(true);
        QVERIFY(std::abs(pos() - was) < 1e-6);
        QTest::touchEvent(m_win.get(), m_touch).release(2, QPoint(600, 440));
        near(false);
        // Gleich nach dem Schreiben zählt die Hand nicht: sie setzt auf und rutscht nur etwas
        stroke({300, 300}, {500, 300});
        QVERIFY(m_c->palmAt({520, 420}));
        QTest::qWait(150);
        swipe(3, {520, 420}, -24);
        QVERIFY(std::abs(pos() - was) < 1e-6);
        // Die Hand liegt noch da und rutscht dann weit, aber langsam
        QTest::touchEvent(m_win.get(), m_touch).press(3, QPoint(520, 420));
        for (int i = 1; i <= 15; i++) { QTest::touchEvent(m_win.get(), m_touch).move(3, QPoint(520, 420 - i * 2)); QTest::qWait(30); }
        for (int i = 1; i <= 15; i++) { QTest::touchEvent(m_win.get(), m_touch).move(3, QPoint(520, 390 - i * 4)); QTest::qWait(10); }
        QVERIFY(std::abs(pos() - was) < 1e-6);
        // Und obwohl sie liegt, schiebt ein Wisch der anderen Hand sofort
        QTest::qWait(160);
        stroke({300, 320}, {500, 320});
        QTest::qWait(200);
        QTest::touchEvent(m_win.get(), m_touch).move(3, QPoint(520, 330)).press(7, QPoint(250, 500));
        for (int i = 1; i <= 8; i++) { QTest::touchEvent(m_win.get(), m_touch).move(3, QPoint(520, 330)).move(7, QPoint(250, 500 - i * 15)); QTest::qWait(5); }
        QVERIFY(pos() > was + 0.01);
        // Kommt der Stift gleich danach, war es doch die Hand
        near(true);
        QVERIFY(std::abs(pos() - was) < 1e-6);
        near(false);
        QTest::touchEvent(m_win.get(), m_touch).release(3, QPoint(520, 330)).release(7, QPoint(250, 380));
        // Zwei Finger auseinander zoomen auch gleich nach dem Schreiben
        stroke({300, 340}, {500, 340});
        QTest::qWait(150);
        const double zoom = m_c->property("zoomPercent").toDouble();
        QTest::touchEvent(m_win.get(), m_touch).press(8, QPoint(300, 500)).press(9, QPoint(360, 500));
        for (int i = 1; i <= 8; i++) { QTest::touchEvent(m_win.get(), m_touch).move(8, QPoint(300 - i * 8, 500)).move(9, QPoint(360 + i * 8, 500)); QTest::qWait(5); }
        QTest::touchEvent(m_win.get(), m_touch).release(8, QPoint(236, 500)).release(9, QPoint(424, 500));
        QVERIFY(m_c->property("zoomPercent").toDouble() > zoom * 1.05);
        m_c->zoomTo(zoom);
        m_c->scrollToFraction(was);
        QTest::qWait(300);
        const double rest = pos();
        QCOMPARE(items().size(), 3);
        // Drei Berührungen sind eine Hand
        QTest::qWait(1500);
        QTest::touchEvent(m_win.get(), m_touch).press(4, QPoint(300, 500)).press(5, QPoint(360, 500)).press(6, QPoint(420, 520));
        for (int i = 1; i < 8; i++) QTest::touchEvent(m_win.get(), m_touch).move(4, QPoint(300, 500 - i * 12)).move(5, QPoint(360, 500 - i * 12)).move(6, QPoint(420, 520 - i * 12));
        QTest::touchEvent(m_win.get(), m_touch).release(4, QPoint(300, 416)).release(5, QPoint(360, 416)).release(6, QPoint(420, 436));
        QVERIFY(std::abs(pos() - rest) < 1e-6);
    }
    void slidesPastTheEdge() {
        m_c->openNotebook(book());
        QTest::qWait(1500);
        const auto swipe = [&](QPointF a, QPointF d) {
            QTest::touchEvent(m_win.get(), m_touch).press(1, a.toPoint());
            for (int i = 1; i <= 12; i++) { QTest::touchEvent(m_win.get(), m_touch).move(1, (a + d * i / 12).toPoint()); QTest::qWait(4); }
            QTest::qWait(120); // kein Schwung
            QTest::touchEvent(m_win.get(), m_touch).release(1, (a + d).toPoint());
        };
        const auto wheel = [&](QPoint px) {
            QWheelEvent e({450, 400}, {450, 400}, px, px * 8, Qt::NoButton, Qt::NoModifier, Qt::ScrollUpdate, false);
            QCoreApplication::sendEvent(m_win.get(), &e);
        };
        // Wo auf dem Schirm liegt die Mitte der Seite? Gemessen an dem, was der Stift dort schreibt
        const auto middle = [&] {
            stroke({150, 300}, {150, 340});
            const double x = 150 + (105 - items().last()->bounds().center().x()) * m_c->pxPerMm();
            m_c->undo();
            QTest::qWait(1500); // Handballen-Schutz abwarten
            return x;
        };
        const double home = middle();
        swipe({600, 500}, {-40, -200}); // beim Blättern verrutscht nichts
        QVERIFY(std::abs(middle() - home) < 1);
        swipe({700, 500}, {-20, 0}); // ein Zucken auch nicht
        QVERIFY(std::abs(middle() - home) < 1);
        swipe({700, 500}, {-300, 20});
        const double left = middle();
        QVERIFY2(left < home - 200 && left > home - 300, qPrintable(QString::number(left - home)));
        swipe({400, 300}, {40, 200}); // bleibt dort, auch beim Blättern
        QVERIFY(std::abs(middle() - left) < 1);
        swipe({800, 500}, {-700, 0}); // der Rand der Seite bleibt im Bild
        QVERIFY(middle() + 105 * m_c->pxPerMm() > 250);
        swipe({100, 500}, {780, 0}); // zurück rastet es in der Mitte ein
        QVERIFY(std::abs(middle() - home) < 1);
        // Dasselbe mit dem Touchpad
        QTest::qWait(300);
        for (int i = 0; i < 20; i++) wheel({-2, -10});
        QVERIFY(std::abs(middle() - home) < 1);
        for (int i = 0; i < 20; i++) wheel({-10, 1});
        QVERIFY(middle() < home - 150);
        m_c->fitPage();
        QVERIFY(std::abs(middle() - home) < 1);
    }
    void turnsUpright() { // Gerät gedreht: die Seite füllt wieder die Breite, vergrößert bleibt die Mitte in der Mitte
        const auto turn = [&](QSizeF s) { m_win->resize(s.toSize()); m_c->setSize(s); };
        const auto middle = [&](double x) { // Stelle der Seite in mm unter diesem Punkt
            stroke({x, 300}, {x, 340});
            const double at = items().last()->bounds().center().x();
            m_c->undo();
            return at;
        };
        m_c->openNotebook(book());
        const double wide = m_c->pxPerMm();
        turn({600, 1000});
        QVERIFY(m_c->pxPerMm() < wide * 0.75);
        QVERIFY(std::abs(middle(300) - 105) < 1);
        turn({900, 700});
        QVERIFY(std::abs(m_c->pxPerMm() - wide) < 0.02);
        m_c->zoomTo(m_c->zoomPercent() * 2);
        const double at = middle(450);
        turn({600, 1000});
        const double now = middle(300);
        turn({900, 700});
        QVERIFY2(std::abs(now - at) < 1, qPrintable(QString::number(now - at)));
    }
    void twoFingersZoom() {
        m_c->openNotebook(book());
        QTest::qWait(1500);
        const int before = m_c->zoomPercent();
        QTest::touchEvent(m_win.get(), m_touch).press(1, QPoint(400, 350)).press(2, QPoint(500, 350));
        for (int i = 1; i <= 10; i++) { QTest::touchEvent(m_win.get(), m_touch).move(1, QPoint(400 - i * 10, 350)).move(2, QPoint(500 + i * 10, 350)); QTest::qWait(3); }
        QTest::touchEvent(m_win.get(), m_touch).release(1, QPoint(300, 350)).release(2, QPoint(600, 350));
        QVERIFY(m_c->zoomPercent() > before * 2);
        QCOMPARE(items().size(), 0);
    }
    void upperButtonReported() {
        m_c->openNotebook(book());
        QSignalSpy spy(m_c, &NoteCanvas::penButton);
        near(true);
        tablet(QEvent::TabletMove, {400, 400}, Qt::NoButton, Qt::NoButton);
        tablet(QEvent::TabletPress, {400, 400}, Qt::RightButton, Qt::RightButton);
        tablet(QEvent::TabletRelease, {400, 400}, Qt::RightButton, Qt::NoButton);
        near(false);
        QCOMPARE(spy.size(), 2);
        QCOMPARE(spy[0][0].toBool(), true);
        QCOMPARE(spy[1][0].toBool(), false);
        QCOMPARE(items().size(), 0);
    }

    void onePenButtonDoesBoth() { // S Pen: antippen oder halten
        SideButton b;
        QVERIFY(!b.update(true, false, 1000));
        QVERIFY(b.update(false, false, 1100));
        QVERIFY(!b.update(false, false, 1110));
        b.update(true, false, 2000); // gehalten: Radierer, kein Antippen
        QVERIFY(!b.update(false, false, 2000 + SideButton::kTapMs));
        b.update(true, false, 3000); // gleich aufgesetzt: radiert
        b.update(true, true, 3050);
        QVERIFY(!b.update(false, false, 3100));
    }

    // ---- Bilder

    void imageNeedsTapThenHold() {
        m_c->openNotebook(book());
        QImage img(400, 300, QImage::Format_RGB32);
        img.fill(Qt::red);
        const QString f = m_home.path() + "/bild.png";
        QVERIFY(img.save(f));
        QCOMPARE(m_c->insertFile(f, false), QString());
        m_c->setTool("image");
        m_c->clearSelection();
        const QPointF was = items()[0]->center;
        stroke({450, 350}, {550, 350}); // nicht ausgewählt: Ziehen bewegt es nicht
        QCOMPARE(items()[0]->center, was);
        QRectF box;
        near(true); // Tipp wählt aus
        for (const QPointF p : {QPointF(450, 330)}) { tablet(QEvent::TabletPress, p, Qt::LeftButton, Qt::LeftButton); tablet(QEvent::TabletRelease, p, Qt::LeftButton, Qt::NoButton); }
        QVERIFY(m_c->selectedImage());
        const QPointF mid = m_c->selectionBox().center();
        tablet(QEvent::TabletPress, mid, Qt::LeftButton, Qt::LeftButton);
        QTest::qWait(300);
        QVERIFY(m_c->selectionGrabbed());
        for (int i = 1; i <= 10; i++) tablet(QEvent::TabletMove, mid + QPointF(5 * i, 0), Qt::NoButton, Qt::LeftButton);
        tablet(QEvent::TabletRelease, mid + QPointF(50, 0), Qt::LeftButton, Qt::NoButton);
        near(false);
        QVERIFY(std::abs((items()[0]->center.x() - was.x()) * m_c->pxPerMm() - 50) < 1);
    }

    // ---- Text

    void textSitsOnLines_data() {
        QTest::addColumn<QString>("kind");
        QTest::addColumn<double>("spacing");
        QTest::newRow("liniert") << "lined" << 8.0;
        QTest::newRow("kariert") << "grid" << 5.0;
        QTest::newRow("US") << "college" << 7.1;
    }
    void textSitsOnLines() {
        QFETCH(QString, kind);
        QFETCH(double, spacing);
        m_c->openNotebook(book({{"kind", kind}, {"spacing", spacing}}));
        m_c->setTool("text");
        near(true);
        tablet(QEvent::TabletPress, {300, 400}, Qt::LeftButton, Qt::LeftButton);
        tablet(QEvent::TabletRelease, {300, 400}, Qt::LeftButton, Qt::NoButton);
        near(false);
        QVERIFY(m_c->editing());
        m_c->setEditText("eins\nzwei\ndrei");
        m_c->finishEdit();
        QCOMPARE(items().size(), 1);
        const auto base = [&] { return items()[0]->center.y() - items()[0]->size.height() / 2 + textbox::baseline(items()[0]->text); };
        const auto toLine = [&] {
            const PageStyle &s = m_c->book()->pages[0]->style;
            const textbox::Ruling r = textbox::ruling(s);
            return std::abs(std::remainder(base() - r.first, r.step));
        };
        QVERIFY2(toLine() < 0.8, qPrintable(QString::number(toLine())));
        QCOMPARE(std::remainder(items()[0]->text.pitch, spacing), 0.0);
        // Anderes Papier: der Text zieht mit um; Rückgängig bringt beides zurück
        const double pitch = items()[0]->text.pitch;
        m_c->setPageStyle(0, {{"kind", "lined"}, {"spacing", 11}}, false);
        QVERIFY(toLine() < 0.8);
        QCOMPARE(items()[0]->text.pitch, 11.0);
        m_c->undo();
        QCOMPARE(items()[0]->text.pitch, pitch);
        // Leerer freier Text verschwindet
        m_c->undo();
        QCOMPARE(items().size(), 0);
        m_c->typeText("");
        m_c->finishEdit();
        QCOMPARE(items().size(), 0);
    }
    void fieldStaysAndTakesInk() {
        m_c->openNotebook(book());
        m_c->setProperty("textStyle", QVariantMap{{"size", 14}, {"frame", true}});
        m_c->setTool("text");
        stroke({200, 300}, {500, 380});
        QVERIFY(m_c->editing());
        m_c->finishEdit(); // auch leer: ein Feld zum späteren Ausfüllen
        QCOMPARE(items().size(), 1);
        QVERIFY(items()[0]->text.frame);
        m_c->setTool("pen");
        stroke({220, 330}, {480, 330}); // drübermalen
        QCOMPARE(items().size(), 2);
        QCOMPARE(items()[1]->kind, Element::Stroke);
    }
    void noteTakesItsInkAlong() {
        m_c->openNotebook(book());
        m_c->setTool("note");
        near(true);
        tablet(QEvent::TabletPress, {400, 300}, Qt::LeftButton, Qt::LeftButton);
        tablet(QEvent::TabletRelease, {400, 300}, Qt::LeftButton, Qt::NoButton);
        near(false);
        m_c->setEditText("Milch");
        m_c->finishEdit();
        QVERIFY(items()[0]->note());
        m_c->setTool("pen");
        stroke({380, 400}, {460, 400});
        m_c->setTool("lasso");
        near(true);
        tablet(QEvent::TabletPress, {400, 300}, Qt::LeftButton, Qt::LeftButton);
        tablet(QEvent::TabletRelease, {400, 300}, Qt::LeftButton, Qt::NoButton);
        near(false);
        QVERIFY(m_c->selectedText());
        m_c->deleteSelection();
        QCOMPARE(items().size(), 0);
    }

    // ---- Seiten, Vokabeln, Export

    void glassShowsTheSheetBelow() {
        m_c->openNotebook(book());
        QTRY_COMPARE(m_c->backdrop({400, 300, 60, 60}, 0.5).pixelColor(15, 15).lightness(), 255);
        QCOMPARE(m_c->backdrop({0, 300, 8, 60}, 0.5).pixelColor(1, 15).alpha(), 0); // neben dem Blatt scheint das Fenster durch
        // Leiste oben: Blatt beginnt darunter versteckt, lässt sich aber hervorziehen
        const double zoom = m_c->pxPerMm();
        m_c->setInsets({0, 120, 0, 0});
        QCOMPARE(m_c->pxPerMm(), zoom);
        QCOMPARE(m_c->backdrop({400, 0, 20, 10}, 1).pixelColor(5, 5).alpha(), 0);
        QVERIFY(m_c->backdrop({400, 20, 20, 10}, 1).pixelColor(5, 5).alpha() == 255);
        m_c->scrollToFraction(-1);
        QCOMPARE(m_c->backdrop({400, 100, 20, 10}, 1).pixelColor(5, 5).alpha(), 0);
        // An der Seite wird das Blatt schmaler und liegt daneben
        m_c->setInsets({180, 0, 0, 0});
        QVERIFY(m_c->pxPerMm() < zoom);
        QCOMPARE(m_c->backdrop({150, 300, 20, 10}, 1).pixelColor(5, 5).alpha(), 0);
        QVERIFY(m_c->backdrop({200, 300, 20, 10}, 1).pixelColor(5, 5).alpha() == 255);
        m_c->setInsets({});
        // Ein dicker roter Strich darunter färbt das Glas
        m_c->setProperty("penColor", QColor(255, 0, 0));
        m_c->setProperty("penWidth", 5.0);
        auto *g = new GlassItem(m_c);
        g->setCanvas(m_c);
        g->setPosition({300, 300});
        g->setSize({300, 200});
        QTest::qWait(80);
        const QColor before = m_win->grabWindow().pixelColor(450, 400);
        for (int i = -3; i <= 3; i++) stroke({250, 400.0 + i * 12}, {650, 400.0 + i * 12});
        QTest::qWait(150);
        const QColor after = m_win->grabWindow().pixelColor(450, 400);
        QVERIFY2(after.red() - after.green() > before.red() - before.green() + 15, qPrintable(before.name() + " " + after.name()));
        if (qEnvironmentVariableIsSet("NOTES_TIME")) {
            QImage out(1700, 310, QImage::Format_ARGB32_Premultiplied);
            g->setSize({850, 155});
            QElapsedTimer t;
            t.start();
            for (int i = 0; i < 20; i++) {
                (void)m_c->backdrop({0, 0, 850, 155}, 1 / 6.0);
                QPainter p(&out);
                p.scale(2, 2);
                g->paint(&p);
            }
            qInfo("Glas je Bild: %.1f ms", t.elapsed() / 20.0);
        }
        delete g;
        m_c->setProperty("penWidth", 0.5);
        m_c->setProperty("penColor", QColor("#1c2733"));
    }
    void pickColor() { // Pipette: Tinte, Papier, daneben nichts
        m_c->openNotebook(book({{"kind", "blank"}, {"paper", "#fdf3dd"}, {"texture", true}, {"fabric", true}}));
        QVERIFY(m_c->pageStyle(0).value("fabric").toBool());
        m_c->setProperty("penWidth", 2.0);
        m_c->setProperty("penColor", QColor("#c0392b"));
        stroke({300, 300}, {500, 300});
        QTRY_VERIFY(QColor(m_c->colorAt({400, 300})).green() < 80);
        const QColor ink(m_c->colorAt({400, 300})), paper(m_c->colorAt({400, 400}));
        QVERIFY2(ink.red() > 170 && ink.green() < 80, qPrintable(ink.name()));
        QVERIFY2(paper.red() > 200 && paper.blue() > 170 && paper.blue() < paper.red(), qPrintable(paper.name()));
        QCOMPARE(m_c->colorAt({-20, 300}), QString());
        m_c->setProperty("penWidth", 0.5);
        m_c->setProperty("penColor", QColor("#1c2733"));
    }
    void calculates() {
        const auto one = [](const QString &s) { const calc::Result r = calc::evaluate(s); return r.ok ? calc::number(r.values[0], true) : "!" + r.error; };
        QCOMPARE(one("291x1="), "291");
        QCOMPARE(one("198-8"), "190");
        QCOMPARE(one("2+3x4"), "14");
        QCOMPARE(one("-3+(2-5)*2"), "-9");
        QCOMPARE(one("10:4"), "2,5");
        QCOMPARE(one("0,1+0,2"), "0,3");
        QCOMPARE(one("1.250+1"), "1251");
        QCOMPARE(one("1.5+1"), "2,5");
        QCOMPARE(one("3-5"), "-2");
        QVERIFY(one("5/0").startsWith("!Durch 0"));
        QCOMPARE(one("5+"), "!");
        QCOMPARE(one("2+?"), "!");
        QCOMPARE(calc::evaluate("102+x=9").values, QVector<double>{-93});
        QCOMPARE(calc::evaluate("2x+3=3x-4").values, QVector<double>{7});
        QCOMPARE(calc::evaluate("xx=9").values, (QVector<double>{-3, 3}));
        QVERIFY(!calc::evaluate("x+1=x").ok);
        QVERIFY(std::abs(calc::evaluate("324/12=24/x").values.value(0) - 8 / 9.) < 1e-12);
        QCOMPARE(calc::evaluate("(x+1)/(x-1)=2").values, QVector<double>{3});
        QCOMPARE(calc::evaluate("x²/x=3").values, QVector<double>{3}); // 0 fiele in den Nenner
        QCOMPARE(calc::evaluate("2/x²=8").values, (QVector<double>{-0.5, 0.5}));
        QVERIFY(!calc::evaluate("1/x=0").ok);
        QVERIFY(!calc::evaluate("5/0").ok);
        QVERIFY(!calc::evaluate("102+x=").ok);
        QCOMPARE(one("³√600/sin(6²)*116="), "1664,5227"); // Winkel in Grad
        QCOMPARE(one("-3²"), "-9");
        QCOMPARE(one("2^(-1)+√16"), "4,5");
        QCOMPARE(one("sin(30)+cos60+tan(45)"), "2");
        QCOMPARE(one("sin⁻¹(0,5)"), "30");
        QCOMPARE(one("log(1000)-ln(1)"), "3");
        QCOMPARE(one("³√(-8)"), "-2");
        QVERIFY(one("√(-4)").size() > 1);
        QVERIFY(one("tan(90)").size() > 1);
        QCOMPARE(calc::evaluate("2x²+1=9").values, (QVector<double>{-2, 2}));
        QCOMPARE(calc::pretty("198-8"), QStringLiteral("198 − 8"));
        QCOMPARE(calc::pretty("102+x=-9"), QStringLiteral("102 + x = −9"));
    }
    void rollsDice() {
        const calc::Result r = calc::evaluate("2d6+3+1d8+1d4+15=");
        QVERIFY(r.ok);
        QCOMPARE(r.dice.size(), 3);
        QCOMPARE(r.dice[0].rolls.size(), 2);
        int sum = 18;
        for (const calc::Dice &d : r.dice) for (int v : d.rolls) { QVERIFY(v >= 1 && v <= d.sides); sum += v; }
        QCOMPARE(int(r.values[0]), sum);
        QCOMPARE(calc::evaluate("20-2w6", [](int) { return 5; }).values[0], 10.0);
        QVERIFY(!calc::evaluate("999d6").ok);
        // Jede Seite ungefähr gleich oft: bei 60000 Würfen liegt Chi² mit 5 Freiheitsgraden praktisch nie über 35
        int count[6] = {};
        for (int i = 0; i < 60000; i++) count[calc::roll(6) - 1]++;
        double chi = 0;
        for (int n : count) chi += (n - 10000.) * (n - 10000.) / 10000;
        QVERIFY2(chi < 35, qPrintable(QString::number(chi)));
    }
    void reads() { // geschrieben mit den eigenen Vorlagen
        for (const QString &want : {QStringLiteral("198-8="), QStringLiteral("2+7=9"), QStringLiteral("3045+6"), QStringLiteral("102+x=9")}) {
            QVector<recognize::Input> in;
            for (const ink::Points &s : dice::written(want, {10, 10}, 8, 0.3)) {
                recognize::Line l;
                for (const ink::Point &p : s) l << p.pos();
                in << recognize::Input{l, {}};
            }
            QCOMPARE(recognize::read(in, 8)[0].text(), want);
        }
    }
    void hand(const QString &t, double x, double y) {
        const double z = m_c->pxPerMm();
        QVector<ink::Points> way = dice::written(t, {x, y}, 8, 0.3);
        if (t == "<" || t == ">") { // hat keine eigene Schrift
            const float in = t == "<" ? 5 : 0, out = 5 - in, l = float(x), m = float(y);
            way = {{}};
            for (int i = 0; i <= 20; i++) way[0] << ink::Point{l + in + (out - in) * (1 - std::abs(i - 10) / 10.f), m + 1.5f + i * 0.25f, 0.3f};
        }
        for (const ink::Points &s : std::as_const(way)) {
            near(true);
            const auto at = [&](const ink::Point &p) { return QPointF(450 - 105 * z, 12) + p.pos() * z; };
            tablet(QEvent::TabletPress, at(s[0]), Qt::LeftButton, Qt::LeftButton);
            for (const ink::Point &p : s) tablet(QEvent::TabletMove, at(p), Qt::NoButton, Qt::LeftButton);
            tablet(QEvent::TabletRelease, at(s.last()), Qt::LeftButton, Qt::NoButton);
            near(false);
        }
    }
    // Lebenspunkte: <100-6=> immer wieder, die Zahl bleibt an ihrer Stelle
    void resultStaysPut() {
        m_c->openNotebook(book({{"kind", "blank"}}));
        QSignalSpy done(m_c, &NoteCanvas::mathDone);
        const auto ink = [&] {
            QRectF b;
            for (const ElementPtr &e : items()) for (const ink::Point &p : e->pts) b = b.isNull() ? QRectF(p.pos(), QSizeF(1e-6, 1e-6)) : QRectF(QPointF(qMin(b.left(), double(p.x)), qMin(b.top(), double(p.y))), QPointF(qMax(b.right(), double(p.x)), qMax(b.bottom(), double(p.y))));
            return b;
        };
        hand("100", 60, 60);
        const QRectF first = ink();
        int n = 0;
        for (int by : {6, 18, 14, 57}) {
            const QRectF b = ink();
            hand("<", b.left() - 7, 60);
            const QString rest = QStringLiteral("-%1=").arg(by);
            hand(rest, b.right() + 1.5, 60);
            hand(">", b.right() + 3 + dice::writtenWidth(rest, 8), 60);
            n++;
            QTRY_COMPARE_WITH_TIMEOUT(done.size(), n, 3000);
            const QRectF now = ink();
            QVERIFY2(std::abs(now.left() - first.left()) < 0.5 && std::abs(now.top() - first.top()) < 0.8 && std::abs(now.height() - first.height()) < 1,
                     qPrintable(QString("%1: %2 %3 %4 statt %5 %6 %7").arg(done.last()[0].toString()).arg(now.left()).arg(now.top()).arg(now.height()).arg(first.left()).arg(first.top()).arg(first.height())));
        }
        QVERIFY(done.last()[0].toString().endsWith("= 5"));
    }
    // Kästchen an Kästchen wie auf einem Charakterbogen: Tinte nebenan stört <…=> nicht, und das < darf zuletzt kommen
    void replacesBesideInk() {
        m_c->openNotebook(book({{"kind", "blank"}}));
        QSignalSpy done(m_c, &NoteCanvas::mathDone);
        const double wide = dice::writtenWidth("68-19=", 8);
        for (const bool late : {false, true}) {
            const double y = late ? 110 : 60;
            hand("75", 40 + wide + 15, y);
            if (!late) hand("<", 33, y);
            hand("68-19=", 40, y);
            if (late) { QTest::qWait(750); QCOMPARE(done.size(), 1); } // ohne Klammer: rechts ist kein Platz
            hand(">", 41.5 + wide, y);
            if (late) { QTest::qWait(750); QCOMPARE(done.size(), 1); hand("<", 33, y); }
            QTRY_COMPARE_WITH_TIMEOUT(done.size(), late ? 2 : 1, 3000);
            QCOMPARE(done.last()[0].toString(), QStringLiteral("68 − 19 = 49"));
        }
    }
    void fillsIn() {
        m_c->openNotebook(book({{"kind", "blank"}}));
        const double z = m_c->pxPerMm();
        QSignalSpy done(m_c, &NoteCanvas::mathDone);
        hand("198-8=", 20, 30);
        const int before = int(items().size());
        QTRY_COMPARE_WITH_TIMEOUT(done.size(), 1, 3000);
        QCOMPARE(done[0][0].toString(), QStringLiteral("198 − 8 = 190"));
        QVERIFY(items().size() > before);
        QVERIFY(items().last()->bounds().left() > 20 + dice::writtenWidth("198-8=", 8));
        m_c->undo();
        QCOMPARE(items().size(), before);
        hand("2+x=9", 20, 60); // mit x erst auf Nachfrage
        QTest::qWait(900);
        QCOMPARE(done.size(), 1);
        QSignalSpy card(m_c, &NoteCanvas::mathCard);
        const double sign = 20 + dice::writtenWidth("2+x", 8) + 0.14 * 8 + 0.28 * 8;
        const QPointF on(450 + (sign - 105) * z, 12 + (60 + 0.53 * 8) * z);
        stroke(on, on + QPointF(1, 0), false, 2, 600);
        QTRY_COMPARE(card.size(), 1);
        QCOMPARE(card[0][0].toString(), "2+x=9");
        m_c->mathWrite("2+x=9", false);
        QCOMPARE(done.last()[0].toString(), QStringLiteral("2 + x = 9  →  x = 7"));
        // Würfel: Antippen wirft neu, einmal Rückgängig holt den alten Wurf
        m_c->mathWrite("3d20+4", true);
        const ElementPtr first = items().last();
        QCOMPARE(first->rolls.size(), 3);
        const QPointF c(450 + (first->center.x() - 105) * z, 12 + first->center.y() * z);
        const int n = int(items().size());
        stroke(c, c, false, 1);
        QTRY_VERIFY(items().last() != first && !m_c->property("busy").toBool());
        QTest::qWait(700);
        QCOMPARE(items().size(), n);
        m_c->undo();
        QCOMPARE(items().last(), first);
        const QString dir = m_c->book()->dir;
        m_c->closeNotebook();
        QVERIFY(Notebook::flush());
        m_c->openNotebook(dir);
        QCOMPARE(items().last()->rolls, first->rolls);
        QCOMPARE(items().last()->dice, first->dice);
    }
    // Bruchstrich, Wurzel und „sin“ aus einfachen Zügen, Ziffern aus den eigenen Vorlagen. Ziffernhöhe 8, Bruchstrich auf y
    static ink::Points drawn(std::initializer_list<QPointF> pts) {
        ink::Points s;
        for (const QPointF &p : pts) {
            const QPointF from = s.isEmpty() ? p : s.last().pos();
            for (int k = 1; k <= 8; k++) { const QPointF q = from + (p - from) * k / 8; s << ink::Point{float(q.x()), float(q.y()), 0.3f}; }
        }
        return s;
    }
    static QVector<ink::Points> bigFraction(double x, double y, bool whole) { // ³√600 / sin(6²) · 116 =
        QVector<ink::Points> v;
        const auto put = [&](const QString &t, double dx, double dy, double H) { v += dice::written(t, {x + dx, y + dy}, H, 0.3); };
        const auto line = [&](std::initializer_list<QPointF> pts) { v << drawn(pts); for (auto &p : v.last()) { p.x += x; p.y += y; } };
        put("3", 1, -12.5, 4);
        line({{0, -6}, {4, -6}, {6, -1.2}, {7.4, -12}, {30, -12.6}});
        put("600", 10, -9.8, 7.5);
        line({{0, 0}, {38, .3}});
        line({{12, 5}, {9.6, 4.6}, {8.8, 6}, {11.4, 7.4}, {11.2, 9}, {8.4, 9.2}}); // s
        line({{13.8, 4.8}, {13.6, 9.2}});
        line({{13.9, 2.2}, {14, 2.6}});
        line({{15.6, 4.8}, {15.6, 9.2}, {15.8, 6}, {17.4, 4.8}, {18.8, 5.8}, {18.9, 9.2}}); // n
        line({{23.4, 1.4}, {21.6, 3.6}, {21.2, 6}, {21.8, 8.4}, {23.6, 10.2}});
        put("6", 24.6, 2, 7);
        put("2", 29.6, 1.2, 4);
        line({{33, 1.4}, {34.6, 3.8}, {34.8, 6.2}, {34.2, 8.4}, {32.6, 10.2}});
        if (!whole) return v;
        line({{42, 0}, {42.4, .2}});
        put("116=", 45, -4, 8);
        return v;
    }
    void readsFormulas() {
        const auto read = [](const QVector<ink::Points> &v) {
            QVector<recognize::Input> in;
            for (const ink::Points &s : v) { recognize::Line l; for (const ink::Point &p : s) l << p.pos(); in << recognize::Input{l, {}}; }
            const auto got = recognize::formula(in, 8);
            return got.isEmpty() ? QString() : got[0].text();
        };
        QCOMPARE(read(bigFraction(0, 0, true)), QStringLiteral("³√600/sin(6²)*116="));
        // Zwei Dreiviertel: die ganze Zahl davor zählt dazu
        QVector<ink::Points> v = dice::written("2", {0, 0}, 8, 0.3);
        v += dice::written("3", {8, -3.4}, 6, 0.3);
        v += dice::written("4", {8, 5}, 6, 0.3);
        v << drawn({{6.6, 4}, {13, 4}});
        v += dice::written("+1=", {15, 0}, 8, 0.3);
        QCOMPARE(read(v), QStringLiteral("(2+3/4)+1="));
        QCOMPARE(read(dice::written("7", {0, 0}, 8, 0.3) + dice::written("2", {5.4, -2}, 4.4, 0.3) + dice::written("-5=", {9, 0}, 8, 0.3)), QStringLiteral("7²-5="));
    }
    void fractionOnPage() { // samt Zeile knapp darüber, die nicht dazugehört
        m_c->openNotebook(book({{"kind", "blank"}}));
        const double z = m_c->pxPerMm();
        const auto draw = [&](const QVector<ink::Points> &v) {
            const QPointF page(450 - 105 * z, 12);
            for (const ink::Points &s : v) {
                near(true);
                tablet(QEvent::TabletPress, page + s[0].pos() * z, Qt::LeftButton, Qt::LeftButton);
                for (const ink::Point &p : s) tablet(QEvent::TabletMove, page + p.pos() * z, Qt::NoButton, Qt::LeftButton);
                tablet(QEvent::TabletRelease, page + s.last().pos() * z, Qt::LeftButton, Qt::NoButton);
                near(false);
            }
        };
        QSignalSpy done(m_c, &NoteCanvas::mathDone);
        draw(dice::written("45", {40, 14}, 8, 0.3));
        draw(bigFraction(30, 45, true));
        QTRY_COMPARE_WITH_TIMEOUT(done.size(), 1, 3000);
        QCOMPARE(done[0][0].toString(), QStringLiteral("³√600 / sin(6²) × 116 = 1664,5227"));
        const QRectF b = items().last()->bounds();
        QVERIFY2(b.left() > 90 && std::abs(b.center().y() - 45) < 5, qPrintable(QStringLiteral("%1 %2").arg(b.left()).arg(b.center().y())));
        // Nur ein Bruch vor dem =
        draw(bigFraction(30, 90, false));
        draw(dice::written("=", {71, 86}, 8, 0.3));
        QTRY_COMPARE_WITH_TIMEOUT(done.size(), 2, 3000);
        QCOMPARE(done[1][0].toString(), QStringLiteral("³√600 / sin(6²) = 14,3493"));
    }
    void offersSolution() { // flach und mit Bruchstrichen; hingeschrieben wird erst auf Wunsch
        m_c->openNotebook(book({{"kind", "blank"}}));
        const double z = m_c->pxPerMm();
        const auto draw = [&](const QVector<ink::Points> &v) {
            const QPointF page(450 - 105 * z, 12);
            for (const ink::Points &s : v) {
                near(true);
                tablet(QEvent::TabletPress, page + s[0].pos() * z, Qt::LeftButton, Qt::LeftButton);
                for (const ink::Point &p : s) tablet(QEvent::TabletMove, page + p.pos() * z, Qt::NoButton, Qt::LeftButton);
                tablet(QEvent::TabletRelease, page + s.last().pos() * z, Qt::LeftButton, Qt::NoButton);
                near(false);
            }
        };
        QSignalSpy offer(m_c, &NoteCanvas::mathOffer), done(m_c, &NoteCanvas::mathDone);
        QVector<ink::Points> flat = dice::written("324", {20, 30}, 8, 0.3);
        double x = 20 + dice::writtenWidth("324", 8) + 1;
        const auto slash = [&] { flat << drawn({{x + 4, 29}, {x, 39}}); x += 5.5; };
        slash();
        flat += dice::written("12=24", {x, 30}, 8, 0.3);
        x += dice::writtenWidth("12=24", 8) + 1;
        slash();
        draw(flat + dice::written("x", {x, 30}, 8, 0.3));
        QTRY_COMPARE_WITH_TIMEOUT(offer.size(), 1, 4000);
        QCOMPARE(offer[0][0].toString(), QStringLiteral("324/12=24/x"));
        QCOMPARE(offer[0][1].toString(), QStringLiteral("x = 0,8889"));
        QCOMPARE(done.size(), 0);
        const int before = int(items().size());
        m_c->mathWrite(offer[0][0].toString(), false);
        QVERIFY(items().size() > before);
        // 324 und 24 oben, 12 und x unten
        draw(dice::written("324", {20, 80}, 7, 0.3) + QVector<ink::Points>{drawn({{19, 89}, {36, 89}})} + dice::written("12", {23, 91}, 7, 0.3) + dice::written("=", {39, 85}, 8, 0.3)
             + dice::written("24", {48, 80}, 7, 0.3) + QVector<ink::Points>{drawn({{47, 89}, {60, 89}})} + dice::written("x", {51, 89.5}, 7, 0.3));
        QTRY_COMPARE_WITH_TIMEOUT(offer.size(), 2, 4000);
        QCOMPARE(offer[1][0].toString(), QStringLiteral("324/12=24/x"));
    }
    void longCommas() { // lang, schräg und halb unter der Zeile. Das Ergebnis übernimmt das Komma, auch wenn das System Punkte nimmt
        const QByteArray lang = qgetenv("NOCTA_LANG");
        const auto back = qScopeGuard([&] { qputenv("NOCTA_LANG", lang); });
        qputenv("NOCTA_LANG", "en");
        m_c->openNotebook(book({{"kind", "blank"}}));
        const double z = m_c->pxPerMm();
        const auto draw = [&](const QString &text, double y) {
            const QPointF page(450 - 105 * z, 12);
            QVector<ink::Points> v;
            double x = 20;
            for (const QString &part : text.split(',')) {
                if (part != text.section(',', 0, 0)) { v << drawn({{x + 2.6, y + 4.3}, {x + 0.4, y + 9.8}}); x += 3.4; }
                v += dice::written(part, {x, y}, 8, 0.3);
                x += dice::writtenWidth(part, 8);
            }
            for (const ink::Points &s : v) {
                near(true);
                tablet(QEvent::TabletPress, page + s[0].pos() * z, Qt::LeftButton, Qt::LeftButton);
                for (const ink::Point &p : s) tablet(QEvent::TabletMove, page + p.pos() * z, Qt::NoButton, Qt::LeftButton);
                tablet(QEvent::TabletRelease, page + s.last().pos() * z, Qt::LeftButton, Qt::NoButton);
                near(false);
            }
        };
        QSignalSpy done(m_c, &NoteCanvas::mathDone);
        draw("20261,34-1013,6=", 30);
        QTRY_COMPARE_WITH_TIMEOUT(done.size(), 1, 4000);
        QCOMPARE(done[0][0].toString(), QStringLiteral("20261,34 − 1013,6 = 19247,74"));
        draw("20261,34x0,05=", 60);
        QTRY_COMPARE_WITH_TIMEOUT(done.size(), 2, 4000);
        QCOMPARE(done[1][0].toString(), QStringLiteral("20261,34 × 0,05 = 1013,067"));
        QCOMPARE(m_c->mathPreview("10/4")["text"].toString(), QStringLiteral("= 2,5")); // ohne Komma: wie zuletzt
        QCOMPARE(calc::decimalSign("24.111:2"), ',');
        QCOMPARE(calc::decimalSign("1.5+2"), '.');
        QCOMPARE(calc::decimalSign("15+2"), 0);
        m_c->setProperty("decimalSign", QString());
    }
    void lenientBrackets() {
        m_c->openNotebook(book({{"kind", "blank"}}));
        QSignalSpy done(m_c, &NoteCanvas::mathDone);
        const double z = m_c->pxPerMm();
        // Striche in mm; die Klammern krumm und schief, das > oben flach wie eine 7
        const auto draw = [&](const QVector<ink::Points> &strokes) {
            const QPointF page(450 - 105 * z, 12);
            for (const ink::Points &s : strokes) {
                near(true);
                tablet(QEvent::TabletPress, page + s[0].pos() * z, Qt::LeftButton, Qt::LeftButton);
                for (int i = 1; i < s.size(); i++)
                    for (int k = 1; k <= 6; k++) tablet(QEvent::TabletMove, page + (s[i - 1].pos() + (s[i].pos() - s[i - 1].pos()) * k / 6) * z, Qt::NoButton, Qt::LeftButton);
                tablet(QEvent::TabletRelease, page + s.last().pos() * z, Qt::LeftButton, Qt::NoButton);
                near(false);
            }
        };
        const auto line = [&](double x, double y, std::initializer_list<QPointF> pts) {
            ink::Points s;
            for (const QPointF &p : pts) s << ink::Point{float(x + p.x()), float(y + p.y()), 0.3f};
            return s;
        };
        const QVector<QVector<ink::Points>> open{{line(20, 0, {{4.6, 3}, {3, 3.4}, {.2, 5.4}, {1.6, 6.6}, {5, 7.4}})}, {line(20, 0, {{3.4, 2.6}, {.2, 5.2}, {4.6, 6.4}})}};
        const double end = 26 + dice::writtenWidth("45+8=", 8) + 1.5;
        const QVector<QVector<ink::Points>> close{{line(end, 0, {{0, 1.8}, {4.8, 1.6}, {2.2, 6.4}})}, {line(end, 0, {{0, 3}, {4, 3.2}, {4.8, 4}, {.4, 6.6}})}};
        for (int i = 0; i < 2; i++) {
            const double y = 30 + 40 * i;
            const auto at = [&](QVector<ink::Points> v) { for (auto &s : v) for (auto &p : s) p.y += y; return v; };
            const int before = int(items().size());
            draw(at(open[i]));
            draw(dice::written("45+8=", {26, y}, 8, 0.3));
            QTest::qWait(900);
            QCOMPARE(done.size(), i); // wartet auf das >
            draw(at(close[i]));
            QTRY_COMPARE_WITH_TIMEOUT(done.size(), i + 1, 3000);
            QCOMPARE(done.last()[0].toString(), QStringLiteral("45 + 8 = 53"));
            for (int k = before; k < items().size(); k++) QVERIFY(items()[k]->bounds().right() < end - 4); // die Rechnung ist weg
        }
        // Eine 7 hinter dem = ohne < davor bleibt eine 7
        draw(dice::written("45+8", {20, 120}, 8, 0.3));
        const int before = int(items().size());
        draw(close[0]);
        QTest::qWait(900);
        QCOMPARE(items().size(), before + 1);
        // Nachgezogene Schrift zum Ausprobieren (nicht im Repo)
        if (const QByteArray f = qgetenv("NOCTA_NOTES_TRACES"); !f.isEmpty()) {
            QFile file(f);
            QVERIFY(file.open(QIODevice::ReadOnly));
            QTextStream in(&file);
            for (int n; !in.atEnd();) {
                in >> n;
                if (in.status() != QTextStream::Ok) break;
                m_c->openNotebook(book({{"kind", "blank"}}));
                QVector<ink::Points> v(n);
                for (ink::Points &s : v) { int k; in >> k; while (k--) { double x, y; in >> x >> y; s << ink::Point{float((x - 540) / 7.2 + 15), float((y - 400) / 7.2 + 20), 0.3f}; } }
                const auto had = done.size();
                draw(v);
                QTest::qWait(1000);
                qInfo() << "gelesen:" << (done.size() > had ? done.last()[0].toString() : QStringLiteral("nichts"));
            }
        }
    }
    void vocabCards() {
        m_c->openNotebook(book({{"kind", "vocab"}, {"spacing", 14}}));
        const double z = m_c->pxPerMm();
        const auto at = [&](double x, double y) { return QPointF(450 + (x - 105) * z, 12 + y * z); };
        for (int row : {0, 2}) { stroke(at(20, 28 + 14 * row), at(60, 28 + 14 * row)); stroke(at(120, 28 + 14 * row), at(160, 28 + 14 * row)); }
        stroke(at(20, 28 + 14), at(60, 28 + 14)); // nur eine Seite: noch keine Karte
        QCOMPARE(m_c->vocabCards().size(), 2);
        // Auf der Linie geschrieben, Unterlänge ragt darunter: eine Karte mit dem ganzen Wort
        for (double x : {20., 120.}) { stroke(at(x, 84), at(x + 30, 91.5)); stroke(at(x + 5, 87), at(x + 8, 94)); }
        const QVariantList cards = m_c->vocabCards();
        QCOMPARE(cards.size(), 3);
        QVERIFY(cards.last().toMap().value("id").toString().endsWith(":4"));
        QVERIFY(cards.last().toMap().value("front").toRectF().contains(QRectF(20, 84, 30, 10)));
        // Alles mitten auf den Linien: trotzdem je Zeile genau eine Karte
        m_c->openNotebook(book({{"kind", "vocab"}, {"spacing", 14}}));
        for (int row = 1; row < 7; row++) for (double x : {20., 120.}) {
            const double y = 20 + 14 * row;
            stroke(at(x, y - 3), at(x + 20, y + 3)); stroke(at(x + 20, y - 4 + row % 3), at(x + 24, y + 3));
        }
        QCOMPARE(m_c->vocabCards().size(), 6);
        m_c->setVocabState({{"done", QStringList{"a"}}});
        const QString dir = m_c->book()->dir;
        m_c->closeNotebook();
        QVERIFY(Notebook::flush());
        m_c->openNotebook(dir);
        QCOMPARE(m_c->vocabState().value("done").toList().size(), 1);
    }
    void pagesAndTurning() {
        m_c->openNotebook(book());
        stroke({300, 300}, {500, 300});
        m_c->addPage(0);
        m_c->addPage(1);
        QCOMPARE(m_c->pageCount(), 3);
        m_c->goToPage(0);
        m_c->setHorizontal(true);
        m_c->turn(1);
        if (const QByteArray shot = qgetenv("NOTES_SHOT"); !shot.isEmpty()) { // Umblättern ansehen (braucht OpenGL)
            QTest::qWait(130);
            m_win->grabWindow().save(shot);
        }
        QTRY_COMPARE(m_c->currentPage(), 1);
        m_c->movePage(0, 2);
        QVERIFY(m_c->pageEmpty(0) && !m_c->pageEmpty(2));
        m_c->deletePage(2);
        m_c->undo();
        QCOMPARE(m_c->pageCount(), 3);
        QVERIFY(!m_c->pageEmpty(2));
    }
    void exportsPdfAndPng() {
        const QString b = book();
        m_c->openNotebook(b);
        stroke({300, 300}, {600, 300});
        m_c->typeText("Getippt");
        m_c->finishEdit();
        m_c->addPage(0);
        m_c->closeNotebook();
        QVERIFY(Notebook::flush());
        QString error;
        const auto go = [](double) { return true; };
        QVERIFY2(Library::writeExport(b, "pdf", m_home.path() + "/a.pdf", 0, 1, go, &error), qPrintable(error));
        const auto doc = Poppler::Document::load(m_home.path() + "/a.pdf");
        QVERIFY(doc);
        QCOMPARE(doc->numPages(), 2);
        QVERIFY(std::abs(doc->page(0)->pageSizeF().width() - 595) < 3);
        QVERIFY(doc->page(0)->text({}).contains("Getippt")); // Text bleibt Text
        QVERIFY2(Library::writeExport(b, "png", m_home.path() + "/a.png", 0, 0, go, &error), qPrintable(error));
        const QImage img(m_home.path() + "/a.png");
        QVERIFY(img.width() > 1500);
        // Und das PDF lässt sich wieder als Seiten öffnen
        m_c->openNotebook(book({{"kind", "blank"}}, "Neu"));
        QCOMPARE(m_c->insertFile(m_home.path() + "/a.pdf", true), QString());
        QCOMPARE(m_c->pageCount(), 2);
        QVERIFY(!m_c->insertFile("/etc/hostname", false).isEmpty());
    }

    // ---- Schreibgeräusch

    void scratchFollowsSpeedAndPressure() {
        const auto loud = [](double speed, double pressure) {
            Scratch s;
            s.setVolume(0.5);
            s.set(speed, pressure);
            std::vector<float> b(48000);
            s.render(b.data(), int(b.size()), 48000);
            double e = 0;
            for (size_t i = 24000; i < b.size(); i++) { if (std::abs(b[i]) > 0.9) return -1.0; e += double(b[i]) * b[i]; }
            return std::sqrt(e / 24000);
        };
        QVERIFY(loud(0, 0.5) < 1e-4);
        QVERIFY(loud(160, 0.5) > loud(30, 0.5) * 1.5);
        QVERIFY(loud(80, 0.9) > loud(80, 0.2) * 1.2);
    }
};

int main(int argc, char **argv) {
    if (qEnvironmentVariableIsEmpty("QT_QPA_PLATFORM")) qputenv("QT_QPA_PLATFORM", "offscreen");
    if (qEnvironmentVariableIsEmpty("QT_QUICK_BACKEND") && !qEnvironmentVariableIsSet("NOTES_SHOT")) qputenv("QT_QUICK_BACKEND", "software");
    QGuiApplication app(argc, argv);
    NotesTest t;
    return QTest::qExec(&t, argc, argv);
}
#include "test_notes.moc"
