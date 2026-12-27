// nocta-store: App-Center (Qt 6 / QML, D-006) über PackageKit, Flathub, WinGet und die
// Herstellerquellen. Transparenter Grund, Glas vom Compositor.
#include "i18n.h"
#include "motion.h"
#include "appactions.h"
#include "appstream.h"
#include "siteicons.h"
#include "iconprovider.h"
#include "pk.h"
#include "popular.h"
#include "winget.h"
#include <QDir>
#include <QGuiApplication>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QProcess>

int main(int argc, char *argv[]) {
    QGuiApplication app(argc, argv);
    nocta::installLanguage(app);
    app.setApplicationName(nocta::tr("App-Center"));
    app.setDesktopFileName("nocta-store");
    QQmlApplicationEngine engine;
    if (QDir(NOCTA_SRC_QML_DIR "/Nocta/Design").exists()) engine.addImportPath(NOCTA_SRC_QML_DIR);
    engine.addImportPath(NOCTA_QML_DIR);
    NoctaMotion motion("appcenter"); // Einstellungen → Animationen
    motion.install(engine);
    engine.addImageProvider("appicon", new AppIconProvider);
    AppActions actions;
    engine.rootContext()->setContextProperty("actions", &actions);
    Pk pk;
    engine.rootContext()->setContextProperty("pk", &pk);
    AppStream appstream; // Namen, Beschreibungen und Symbole der Debian-Pakete (DEP-11)
    engine.rootContext()->setContextProperty("appstream", &appstream);
    SiteIcons siteIcons; // Symbole der Windows-Treffer von der Herstellerseite
    engine.rootContext()->setContextProperty("siteIcons", &siteIcons);
    Popular popular;
    engine.rootContext()->setContextProperty("popular", &popular);
    WinGet winget;
    // Entfernen kann nocta-winget nur für selbst installierte Pakete; sonst meldet es den Grund
    winget.setVerbs({"install"}, {"uninstall"}, true);
    engine.rootContext()->setContextProperty("winget", &winget);
    // Geprüfte Windows-Programme direkt vom Hersteller, ohne WinGet-Katalog (D-189)
    WinGet verified;
    verified.setPrefix({"verified"});
    verified.setVerbs({"verified", "install"}, {"uninstall"}, true);
    engine.rootContext()->setContextProperty("verified", &verified);
    for (auto [from, to] : {std::pair{&winget, &verified}, std::pair{&verified, &winget}})
        QObject::connect(from, &WinGet::finished, to, [from = from, to = to](const QString &a, bool ok) {
            if (ok && (a == "install" || a == "remove")) to->adopt(*from, from->target(), a == "install");
        });
    WinGet flathub(nullptr, "nocta-flatpak", "NOCTA_FLATPAK");
    flathub.setVerbs({"install"}, {"uninstall"}, true);
    // Beliebte Apps: nocta-app-install --json ID bzw. --json --remove ID
    WinGet appinst(nullptr, "nocta-app-install", "NOCTA_APP_INSTALL");
    appinst.setVerbs({}, {"--remove"}, true);
    engine.rootContext()->setContextProperty("appinst", &appinst);
    engine.rootContext()->setContextProperty("flathub", &flathub);
    // Klang, wenn etwas fertig ist (D-062); Suchen und Nachsehen bleiben still
    const auto chime = [](bool ok) { QProcess::startDetached("nocta-ctl", {"sound", "play", ok ? "success" : "error"}); };
    QObject::connect(&pk, &Pk::finished, &app, [chime](const QString &a, bool ok) {
        if (a == "install" || a == "remove" || a == "update") chime(ok);
    });
    // „update“ frischt hier nur das Verzeichnis auf
    for (WinGet *w : {&winget, &verified, &flathub, &appinst})
        QObject::connect(w, &WinGet::finished, &app, [chime](const QString &a, bool ok) { if (a == "install" || a == "remove") chime(ok); });
    engine.rootContext()->setContextProperty("startPage", app.arguments().contains("--updates") ? 1 : (app.arguments().contains("--windows") ? 2 : (app.arguments().contains("--flathub") ? 3 : 0)));
    engine.load(QUrl("qrc:/qml/Main.qml"));
    if (engine.rootObjects().isEmpty()) return 1;
    return app.exec();
}
