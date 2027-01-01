// nocta-battlemap: Battlemaps für D&D, ein Fenster für den DM und eins für die Party am Fernseher (Qt 6 / QML, D-236)
#include "assets.h"
#include "i18n.h"
#include "items.h"
#include "motion.h"
#include <QFileInfo>
#include <QGuiApplication>
#include <QImageReader>
#include <QLockFile>
#include <QQmlApplicationEngine>
#include <QQmlComponent>
#include <QQmlContext>

class XcfThumbs : public QQuickImageProvider {
public:
    explicit XcfThumbs(Board *b) : QQuickImageProvider(QQuickImageProvider::Image), m_board(b) {}
    QImage requestImage(const QString &id, QSize *size, const QSize &) override {
        const QImage i = m_board->xcfThumb(id.section('?', 0, 0).toInt());
        if (size) *size = i.size();
        return i;
    }

private:
    Board *m_board;
};

int main(int argc, char *argv[]) {
    QGuiApplication app(argc, argv);
    nocta::installLanguage(app);
    app.setApplicationName("Battlemap");
    app.setDesktopFileName("nocta-battlemap");
    QImageReader::setAllocationLimit(2048); // große Maps: Qt macht sonst bei 128 MB dicht
    // Zwei Fenster mit demselben Stand würden sich beim Sichern überschreiben
    QLockFile lock(assets::dir() + "/offen");
    lock.setStaleLockTime(0);
    if (!lock.tryLock(200)) { fprintf(stderr, "%s\n", qPrintable(nocta::tr("Battlemap läuft schon."))); return 0; }
    qmlRegisterType<MapScene>("Nocta.Battlemap", 1, 0, "MapScene");
    qmlRegisterType<FogItem>("Nocta.Battlemap", 1, 0, "FogItem");
    qmlRegisterType<GridItem>("Nocta.Battlemap", 1, 0, "GridItem");
    qmlRegisterType<AreaItem>("Nocta.Battlemap", 1, 0, "AreaItem");
    qmlRegisterType<RingItem>("Nocta.Battlemap", 1, 0, "RingItem");
    qmlRegisterType<OutlineItem>("Nocta.Battlemap", 1, 0, "OutlineItem");
    qmlRegisterType<WheelArea>("Nocta.Battlemap", 1, 0, "WheelArea");
    qmlRegisterAnonymousType<Board>("Nocta.Battlemap", 1);
    qmlRegisterAnonymousType<Rows>("Nocta.Battlemap", 1);
    Board board; // vor der Engine, damit es länger lebt
    QQmlApplicationEngine engine;
    if (QDir(NOCTA_SRC_QML_DIR "/Nocta/Design").exists()) engine.addImportPath(NOCTA_SRC_QML_DIR);
    engine.addImportPath(NOCTA_QML_DIR);
    engine.addImageProvider("token", new TokenImages);
    engine.addImageProvider("xcf", new XcfThumbs(&board));
    NoctaMotion motion("apps");
    motion.install(engine);
    QString file;
    if (argc > 1) {
        const QString a = QString::fromLocal8Bit(argv[1]);
        file = a.startsWith("file:") ? QUrl(a).toLocalFile() : QFileInfo(a).absoluteFilePath();
    }
    engine.rootContext()->setContextProperty("board", &board);
    engine.rootContext()->setContextProperty("startFile", file);
    engine.load(QUrl("qrc:/qml/Main.qml"));
    if (engine.rootObjects().isEmpty()) return 1;
#ifdef NOCTA_TESTHOOK // nur mit cmake -DTESTHOOK=ON: eine QML-Datei im laufenden Programm ausführen
    if (qEnvironmentVariableIsSet("NOCTA_BATTLEMAP_TEST")) {
        QQmlComponent c(&engine, QUrl::fromLocalFile(qEnvironmentVariable("NOCTA_BATTLEMAP_TEST")));
        QObject *t = c.createWithInitialProperties({{"win", QVariant::fromValue(engine.rootObjects().first())}});
        if (!t) { qWarning() << c.errors(); return 1; }
        t->setParent(&engine);
        return app.exec();
    }
#endif
    return app.exec();
}
