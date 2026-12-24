// nocta-store: Software (Qt 6 / QML, D-006) über PackageKit. Transparenter Grund, Glas vom Compositor.
#include "pk.h"
#include "popular.h"
#include "winget.h"
#include <QDir>
#include <QGuiApplication>
#include <QQmlApplicationEngine>
#include <QQmlContext>

int main(int argc, char *argv[]) {
    QGuiApplication app(argc, argv);
    app.setApplicationName("Software");
    app.setDesktopFileName("nocta-store");
    QQmlApplicationEngine engine;
    if (QDir(NOCTA_SRC_QML_DIR "/Nocta/Design").exists()) engine.addImportPath(NOCTA_SRC_QML_DIR);
    engine.addImportPath(NOCTA_QML_DIR);
    Pk pk;
    engine.rootContext()->setContextProperty("pk", &pk);
    Popular popular;
    engine.rootContext()->setContextProperty("popular", &popular);
    WinGet winget;
    engine.rootContext()->setContextProperty("winget", &winget);
    WinGet flathub(nullptr, "nocta-flatpak", "NOCTA_FLATPAK");
    engine.rootContext()->setContextProperty("flathub", &flathub);
    engine.rootContext()->setContextProperty("startPage", app.arguments().contains("--updates") ? 1 : (app.arguments().contains("--windows") ? 2 : (app.arguments().contains("--flathub") ? 3 : 0)));
    engine.load(QUrl("qrc:/qml/Main.qml"));
    if (engine.rootObjects().isEmpty()) return 1;
    return app.exec();
}
