// nocta-store: App-Center (Qt 6 / QML, D-006) über PackageKit, Flathub, WinGet und die
// Herstellerquellen. Transparenter Grund, Glas vom Compositor.
#include "appactions.h"
#include "iconprovider.h"
#include "pk.h"
#include "popular.h"
#include "winget.h"
#include <QDir>
#include <QGuiApplication>
#include <QQmlApplicationEngine>
#include <QQmlContext>

int main(int argc, char *argv[]) {
    QGuiApplication app(argc, argv);
    app.setApplicationName("App-Center");
    app.setDesktopFileName("nocta-store");
    QQmlApplicationEngine engine;
    if (QDir(NOCTA_SRC_QML_DIR "/Nocta/Design").exists()) engine.addImportPath(NOCTA_SRC_QML_DIR);
    engine.addImportPath(NOCTA_QML_DIR);
    engine.addImageProvider("appicon", new AppIconProvider);
    AppActions actions;
    engine.rootContext()->setContextProperty("actions", &actions);
    Pk pk;
    engine.rootContext()->setContextProperty("pk", &pk);
    Popular popular;
    engine.rootContext()->setContextProperty("popular", &popular);
    WinGet winget;
    // Entfernen kann nocta-winget nur für selbst installierte Pakete; sonst meldet es den Grund
    winget.setVerbs({"install"}, {"uninstall"}, true);
    engine.rootContext()->setContextProperty("winget", &winget);
    WinGet flathub(nullptr, "nocta-flatpak", "NOCTA_FLATPAK");
    flathub.setVerbs({"install"}, {"uninstall"}, true);
    // Beliebte Apps: nocta-app-install --json ID bzw. --json --remove ID
    WinGet appinst(nullptr, "nocta-app-install", "NOCTA_APP_INSTALL");
    appinst.setVerbs({}, {"--remove"}, true);
    engine.rootContext()->setContextProperty("appinst", &appinst);
    engine.rootContext()->setContextProperty("flathub", &flathub);
    engine.rootContext()->setContextProperty("startPage", app.arguments().contains("--updates") ? 1 : (app.arguments().contains("--windows") ? 2 : (app.arguments().contains("--flathub") ? 3 : 0)));
    engine.load(QUrl("qrc:/qml/Main.qml"));
    if (engine.rootObjects().isEmpty()) return 1;
    return app.exec();
}
