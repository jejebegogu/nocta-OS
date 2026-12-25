// nocta-installer: Installationsassistent (Qt 6 / QML, D-026). Oberfläche hier, Backend nocta-install.
#include "i18n.h"
#include "motion.h"
#include "installer.h"
#include <QDir>
#include <QGuiApplication>
#include <QQmlApplicationEngine>
#include <QQmlContext>

int main(int argc, char *argv[]) {
    QGuiApplication app(argc, argv);
    nocta::installLanguage(app);
    app.setApplicationName(nocta::tr("Nocta installieren"));
    app.setDesktopFileName("nocta-installer");
    QQmlApplicationEngine engine;
    if (QDir(NOCTA_SRC_QML_DIR "/Nocta/Design").exists()) engine.addImportPath(NOCTA_SRC_QML_DIR);
    engine.addImportPath(NOCTA_QML_DIR);
    NoctaMotion motion("apps"); // Einstellungen → Animationen
    motion.install(engine);
    Installer installer;
    installer.refreshDisks();
    QObject::connect(&installer, &Installer::languageChanged, &engine, [&engine] { engine.retranslate(); });
    engine.rootContext()->setContextProperty("installer", &installer);
    engine.load(QUrl("qrc:/qml/Main.qml"));
    if (engine.rootObjects().isEmpty()) return 1;
    return app.exec();
}
