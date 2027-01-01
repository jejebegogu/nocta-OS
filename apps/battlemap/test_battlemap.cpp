// Prüft das Innenleben ohne Fenster: Bewegung, HP, Gruppen, Nebel, Räume, Dateien, GIMP-Import
#include "assets.h"
#include "board.h"
#include "light.h"
#include <QPainter>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QtTest>

class BattlemapTest : public QObject {
    Q_OBJECT
    QTemporaryDir m_tmp;
    QString picture(const QString &name, QSize s, QColor c, bool clear = false) {
        QImage i(s, QImage::Format_ARGB32);
        i.fill(clear ? Qt::transparent : c);
        if (clear) { QPainter p(&i); p.setBrush(c); p.drawEllipse(i.rect()); }
        const QString f = m_tmp.filePath(name + ".png");
        i.save(f);
        return f;
    }
    static const Token &token(const Board &b, const QString &name) { for (const Token &t : b.state().tokens) if (t.name == name) return t; qFatal("kein Token %s", qPrintable(name)); }
    static const Map &map(const Board &b) { return *b.state().map(b.cur()); }
    // Map 1400×1400 mit 70er Raster, Ordner Party (Mira) und Gegner (Goblin)
    void setup(Board &b) {
        b.addMap(picture("Karte", {1400, 1400}, Qt::darkGreen));
        const QString p = b.addFolder("Party"), e = b.addFolder("Gegner");
        b.setFolder(p, "flag", "party");
        b.setFolder(e, "flag", "enemy");
        b.addTokens({picture("Mira", {100, 100}, Qt::blue, true)}, p);
        b.addTokens({picture("Goblin", {100, 100}, Qt::red, true)}, e);
        b.setToken({token(b, "Mira").id}, "max", 100);
        b.setToken({token(b, "Goblin").id}, "max", 7);
    }
private slots:
    void initTestCase() { qputenv("XDG_DATA_HOME", m_tmp.filePath("daten").toUtf8()); QVERIFY(assets::dir().startsWith(m_tmp.path())); }

    void movement() {
        Board b;
        setup(b);
        b.dropOnMap({token(b, "Mira").id}, 80, 80); // Kästchen 1/1, Mitte 105
        const QString id = map(b).pieces[0].id;
        QCOMPARE(QPointF(map(b).pieces[0].x, map(b).pieces[0].y), QPointF(105, 105));
        QVERIFY(b.planStart(id, 105, 105, false));
        b.planTo(105 + 3 * 70, 105 + 70);
        QCOMPARE(b.plan()["ft"].toDouble(), 15.0); // ein Schritt schräg, zwei gerade
        QCOMPARE(map(b).pieces[0].x, 105.0);       // noch nichts bewegt
        b.planBack();
        QCOMPARE(b.plan()["ft"].toDouble(), 10.0);
        QVERIFY(b.onGhost(105 + 140, 105 + 70)); // absetzen, neu anfassen, weiterziehen
        b.planTo(105 + 280, 105 + 70);
        QCOMPARE(b.plan()["ft"].toDouble(), 20.0);
        b.planTo(105 + 210, 105 + 70); // zurückziehen zählt nicht doppelt
        QCOMPARE(b.plan()["ft"].toDouble(), 15.0);
        b.planCommit();
        QCOMPARE(QPointF(map(b).pieces[0].x, map(b).pieces[0].y), QPointF(315, 175));
        b.undo();
        QCOMPARE(map(b).pieces[0].x, 105.0);
        b.setGrid("alt", true);
        b.planStart(id, 105, 105, false);
        b.planTo(105 + 140, 105 + 140);
        QCOMPARE(b.plan()["ft"].toDouble(), 15.0); // 5-10
        b.planCancel();
        QCOMPARE(b.plan()["active"].toBool(), false);
    }

    void hitPoints() {
        Board b;
        setup(b);
        const QString m = token(b, "Mira").id, g = token(b, "Goblin").id;
        b.dropOnMap({m}, 80, 80);
        const QString first = b.cur();
        b.addMap(picture("Zwei", {700, 700}, Qt::gray));
        b.dropOnMap({m}, 80, 80);
        b.addTemp({m}, 8);
        b.damage({m}, 20);
        QCOMPARE(token(b, "Mira").hp, 88);
        QCOMPARE(token(b, "Mira").temp, 0);
        for (const QString &id : {first, b.cur()}) { MapScene s; s.setBoard(&b); s.setMapId(id); QCOMPARE(s.pieces()->at(0)["hp"].toInt(), 88); }
        b.damage({m, g}, 4);
        QVERIFY(b.tokenRow(token(b, "Goblin"))["bloodied"].toBool());
        b.damage({g}, 99);
        QVERIFY(b.tokenRow(token(b, "Goblin"))["dead"].toBool());
        QCOMPARE(b.longRest(), 1);
        QCOMPARE(token(b, "Mira").hp, 100);
        QCOMPARE(token(b, "Goblin").hp, 0);
        QCOMPARE(b.calc("8+5-3").toInt(), 10);
        QVERIFY(!b.calc("8+x").isValid());
        const int roll = b.calc("2d6+3").toInt();
        QVERIFY(roll >= 5 && roll <= 15);
    }

    void partySeesNoSecrets() {
        Board b;
        setup(b);
        const QString g = token(b, "Goblin").id;
        b.dropOnMap({g}, 700, 700);
        b.dropOnMap({token(b, "Mira").id}, 80, 80);
        MapScene dm, party;
        party.setProperty("party", true);
        for (MapScene *s : {&dm, &party}) { s->setBoard(&b); s->setMapId(b.cur()); }
        QCOMPARE(party.pieces()->count(), 2);
        for (int i = 0; i < 2; ++i) { const auto r = party.pieces()->at(i); QCOMPARE(r.contains("hp"), r["flag"] == "party"); if (r["flag"] == "enemy") QCOMPARE(r["name"].toString(), QString()); }
        b.hideTokens({g}, true);
        QCOMPARE(party.pieces()->count(), 1);
        QCOMPARE(dm.pieces()->count(), 2);
        b.hideTokens({g}, false);
        QString enemies;
        for (const Layer &l : map(b).layers) if (l.name == "Gegner") enemies = l.id;
        b.setLayerProp(enemies, "visible", false);
        QCOMPARE(party.pieces()->count(), 1);
        b.addPin(10, 10);
        QCOMPARE(dm.pins()->count(), 1);
        QCOMPARE(party.pins()->count(), 0);
    }

    void copiesAndGroups() {
        Board b;
        setup(b);
        const QString g = token(b, "Goblin").id;
        b.copyToken(g, 6);
        QCOMPARE(b.state().tokens.size(), 7);
        b.damage({token(b, "Goblin 3").id}, 3);
        QCOMPARE(token(b, "Goblin 3").hp, 4);
        QCOMPARE(token(b, "Goblin 4").hp, 7);
        b.setInv({token(b, "Goblin 1").id, token(b, "Mira").id}); // quer durch die Ordner
        const QString red = b.addGroup("Rot", "#ff0000");
        b.setInv({});
        const QString violet = b.addGroup("Lila", "#aa00ff");
        b.toggleMember(violet, token(b, "Goblin 1").id);
        b.toggleMember(violet, token(b, "Goblin 5").id);
        b.groupToMap(red, 700, 700);
        QCOMPARE(map(b).pieces.size(), 2);
        b.groupToMap(violet, 700, 700);
        QCOMPARE(map(b).pieces.size(), 3);
        QSet<QPair<double, double>> spots;
        for (const Piece &p : map(b).pieces) spots << qMakePair(p.x, p.y);
        QCOMPARE(spots.size(), 3);
        b.dropOnMap({token(b, "Goblin 1").id}, 300, 300); // ein zweiter Goblin 1 wird ein neuer Goblin
        QCOMPARE(token(b, "Goblin 7").hp, 7);
        b.dropOnMap({token(b, "Mira").id}, 300, 600); // die Heldin gibt es nur einmal
        QCOMPARE(map(b).pieces.size(), 4);
    }

    void initiative() {
        Board b;
        setup(b);
        const QString m = token(b, "Mira").id, g = token(b, "Goblin").id;
        b.setInit({m}, 12);
        b.setInit({g}, 17);
        b.setStatus({g}, "Hexed", "#a347ff", 2, true);
        b.setStatus({g}, "Prone", "#c98f5e", 0, true);
        b.nextTurn();
        QCOMPARE(b.combat()["order"].toList()[0].toMap()["name"].toString(), QString("Goblin"));
        QCOMPARE(b.combat()["round"].toInt(), 1);
        b.nextTurn(); // Goblin fertig: noch eine Runde Hexed
        QCOMPARE(token(b, "Goblin").st[0].rounds, 1);
        b.nextTurn();
        QCOMPARE(b.combat()["round"].toInt(), 2);
        b.nextTurn();
        QCOMPARE(token(b, "Goblin").st.size(), 1); // Prone bleibt
        b.damage({g}, 50);
        b.nextTurn();
        QCOMPARE(b.combat()["order"].toList()[b.combat()["at"].toInt()].toMap()["name"].toString(), QString("Mira")); // Tote überspringen
        b.undo(); b.undo(); b.undo();
        QCOMPARE(token(b, "Goblin").st.size(), 2);
    }

    void roomLight() {
        Board b;
        setup(b);
        // Raum 5×5 Kästchen von 280 bis 630, Tür in der linken Wand
        b.addRoom(280, 280, 630, 630);
        QVERIFY(b.roomClosed());
        b.addRoomFog("Raum 1 links");
        const QString fog = map(b).layers.first().id;
        QCOMPARE(map(b).layers.first().name, QString("Raum 1 links"));
        QVERIFY(b.fogged(map(b), {450, 450}));
        QVERIFY(!b.fogged(map(b), {200, 450}));
        b.addDoor(b.doorAt(280, 420, 280, 490, 10, false));
        const QString door = map(b).doors.first().id;
        b.setToken({token(b, "Mira").id}, "light", 30);
        b.dropOnMap({token(b, "Mira").id}, 150, 455); // davor, Tür zu
        QVERIFY(b.fogged(map(b), {450, 455}));
        b.toggleDoor(door);
        QVERIFY(!b.fogged(map(b), {450, 455}));
        QVERIFY(b.fogged(map(b), {310, 600})); // um die Ecke
        b.undo();
        QVERIFY(b.fogged(map(b), {450, 455}));
        b.redo();
        QVERIFY(!b.fogged(map(b), {450, 455}));
        b.setLayerProp(fog, "visible", false);
        QVERIFY(!b.fogged(map(b), {310, 600}));
        b.setLayerProp(fog, "visible", true);
        // Rechte Wand nach rechts ziehen: Der Raum wächst mit, das Neue ist verdeckt
        for (const Wall &w : map(b).walls) if (w.x1 == 630 && w.x2 == 630) b.setSel({w.id});
        b.dragWalls(140, 30, false);
        QVERIFY(b.fogged(map(b), {740, 320}));
        QVERIFY(!b.fogged(map(b), {450, 455}));
        QCOMPARE(map(b).layers.first().room.boundingRect(), QRectF(280, 280, 490, 350));
    }

    void outlines() {
        QList<QLineF> w{{0, 0, 100, 0}, {100, 0, 100, 100}, {100, 100, 0, 100}};
        QVERIFY(outline(w, 5).isEmpty());
        w << QLineF(0, 100, 0, -40); // ragt über: das lose Ende zählt nicht
        QCOMPARE(outline(w, 5).boundingRect(), QRectF(0, 0, 100, 100));
        QCOMPARE(outline({{0, 0, 200, 0}, {200, 0, 200, 100}, {200, 100, 100, 100}, {100, 100, 100, 200}, {100, 200, 0, 200}, {0, 200, 0, 0}}, 5).size(), 6); // L-Form
        QCOMPARE(outline({{0, 0, 300, 0}, {0, 100, 300, 100}, {100, 0, 100, 100}, {200, 0, 200, 100}}, 5).boundingRect(), QRectF(100, 0, 100, 100)); // lange Wände geteilt
    }

    void fogAndUndo() {
        Board b;
        setup(b);
        const QString f = b.fogLayer();
        b.fogFill(f, true);
        QVERIFY(b.fogged(map(b), {700, 700}));
        b.fogStart();
        b.fogStroke(700, 700, 800, 700, 100, false, false);
        b.fogEnd();
        QVERIFY(!b.fogged(map(b), {750, 720}));
        QVERIFY(b.fogged(map(b), {750, 780}));
        for (int i = 0; i < 30; ++i) { b.fogStart(); b.fogStroke(100 + i * 40, 100, 100 + i * 40, 1300, 60, true, false); b.fogEnd(); }
        for (int i = 0; i < 30; ++i) b.undo();
        QVERIFY(b.fogged(map(b), {100, 400}));
        QVERIFY(!b.fogged(map(b), {750, 720}));
        b.undo();
        QVERIFY(b.fogged(map(b), {750, 720}));
        b.addLayer("fog");
        QCOMPARE(b.state().map(b.cur())->layers.size(), 5);
    }

    void files() {
        Board b;
        setup(b);
        b.dropOnMap({token(b, "Mira").id}, 500, 500);
        b.damage({token(b, "Mira").id}, 30);
        b.fogFill(b.fogLayer(), true);
        b.fogStart(); b.fogStroke(100, 100, 300, 100, 80, false, false); b.fogEnd();
        b.addRoom(280, 280, 630, 630);
        b.addRoomFog("R");
        b.addAoe({{"shape", "circle"}, {"x", 100}, {"y", 100}, {"size", 20}, {"width", 5}, {"color", "#ff0000"}});
        const QJsonObject was = toJson(b.state());
        const QString f = m_tmp.filePath("abend.battlemap");
        QVERIFY(b.save(f));
        QVERIFY(!b.dirty());
        const QStringList used = b.state().assets();
        for (const QString &a : used) QFile::remove(assets::path(a)); // wie auf einem anderen Rechner
        Board c;
        QVERIFY(c.open(f));
        QCOMPARE(toJson(c.state()), was);
        for (const QString &a : used) QVERIFY(QFile::exists(assets::path(a)));
        c.restore(); // Sicherung nach dem Speichern
        QCOMPARE(toJson(c.state()), was);
        QCOMPARE(c.file(), f);
        QFile bad(m_tmp.filePath("kaputt.battlemap"));
        QVERIFY(bad.open(QIODevice::WriteOnly));
        bad.write("PK nix");
        bad.close();
        QVERIFY(!c.open(bad.fileName()));
        QCOMPARE(toJson(c.state()), was);
    }

    void gimp_data() { QTest::addColumn<QString>("file"); for (const char *f : {"rle", "float", "u16", "indexed"}) QTest::newRow(f) << QString(f); }
    void gimp() {
        QFETCH(QString, file);
        const QString path = QFINDTESTDATA("tests/" + file + ".xcf");
        QVERIFY(!path.isEmpty());
        const Xcf x = readXcf(path);
        QCOMPARE(x.error, QString());
        QCOMPARE(x.size, QSize(600, 400));
        QCOMPARE(x.grid, 50.0);
        QCOMPARE(x.layers.size(), 6);
        QHash<QString, XcfLayer> l;
        for (const XcfLayer &i : x.layers) l[i.name] = i;
        QCOMPARE(l["Goblin"].group, file == "indexed" ? QString() : QString("Enemies"));
        QCOMPARE(l["Goblin"].at, QPoint(102, 52));
        QCOMPARE(l["Goblin"].image.size(), QSize(46, 46));
        const QColor c = l["Goblin"].image.pixelColor(23, 23);
        QVERIFY2(qAbs(c.red() - 10) < 4 && qAbs(c.green() - 200) < 4 && qAbs(c.blue() - 30) < 4, qPrintable(c.name()));
        QVERIFY(!l["Ambush"].visible);
        QCOMPARE(islands(l["Many"].image).size(), 6);

        Board b;
        QSignalSpy ready(&b, &Board::xcfReady);
        b.xcfOpen(path);
        QVERIFY(ready.wait(5000));
        QVariantMap info = ready[0][0].toMap();
        QCOMPARE(info["cell"].toInt(), 50);
        QCOMPARE(info["layers"].toList().last().toMap()["role"].toString(), QString("map"));
        b.xcfImport({{"target", "new"}, {"name", "Abend"}, {"cell", 50}, {"fit", true}, {"layers", info["layers"]}});
        QCOMPARE(b.state().tokens.size(), 10); // 4 einzelne und 6 von einer Ebene
        QCOMPARE(map(b).pieces.size(), 10);
        QCOMPARE(token(b, "Dragon").size, 3.0);
        if (file != "indexed") QCOMPARE(b.state().flag(token(b, "Goblin")), QString("enemy"));
        const QString goblin = token(b, "Goblin").id, ambush = token(b, "Ambush").id;
        for (const Piece &p : map(b).pieces) { if (p.token == goblin) QCOMPARE(QPointF(p.x, p.y), QPointF(125, 75)); QCOMPARE(p.hidden, p.token == ambush); }
    }

    void brokenGimp() { // abgeschnitten und verdreht: ein Fehler, kein Absturz
        QFile f(QFINDTESTDATA("tests/rle.xcf"));
        QVERIFY(f.open(QIODevice::ReadOnly));
        const QByteArray all = f.readAll();
        const QString out = m_tmp.filePath("x.xcf");
        for (int i = 0; i < 400; ++i) {
            QByteArray b = all;
            if (i % 2) b.truncate(int(all.size()) * i / 400); else for (int k = 0; k < 6; ++k) b[(i * 7919 + k * 104729) % qMin<qsizetype>(3000, b.size())] = char(i * 37 + k);
            QFile o(out);
            QVERIFY(o.open(QIODevice::WriteOnly));
            o.write(b);
            o.close();
            readXcf(out);
        }
    }
};
QTEST_MAIN(BattlemapTest)
#include "test_battlemap.moc"
