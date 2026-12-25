// nocta-tasks: Aufgabenverwaltung (Qt 6 / QML, D-006). Transparenter Grund, Glas vom Compositor.
#include "i18n.h"
#include "motion.h"
#include "iconprovider.h"
#include "procs.h"
#include <QDir>
#include <QGuiApplication>
#include <QQmlApplicationEngine>
#include <QQmlContext>

int main(int argc, char *argv[]) {
    QGuiApplication app(argc, argv);
    nocta::installLanguage(app);
    app.setApplicationName(nocta::tr("Aufgabenverwaltung"));
    app.setDesktopFileName("nocta-tasks");
    QQmlApplicationEngine engine;
    engine.addImageProvider("appicon", new AppIconProvider);
    if (QDir(NOCTA_SRC_QML_DIR "/Nocta/Design").exists()) engine.addImportPath(NOCTA_SRC_QML_DIR);
    engine.addImportPath(NOCTA_QML_DIR);
    NoctaMotion motion("apps"); // Einstellungen → Animationen
    motion.install(engine);
    Procs procs;
    engine.rootContext()->setContextProperty("procs", &procs);
    engine.load(QUrl("qrc:/qml/Main.qml"));
    if (engine.rootObjects().isEmpty()) return 1;
    return app.exec();
}
