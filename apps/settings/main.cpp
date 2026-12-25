// nocta-settings: Systemeinstellungen (Qt 6 / QML, D-006). Fenster mit transparentem Grund,
// das Glas zeichnet der Compositor.
#include "i18n.h"
#include "motion.h"
#include "ctl.h"
#include "iconprovider.h"
#include "snapshot.h"
#include "sysconf.h"
#include <QDir>
#include <QFile>
#include <QJsonDocument>
#include <QGuiApplication>
#include <QQmlApplicationEngine>
#include <QQmlContext>

int main(int argc, char *argv[]) {
    QGuiApplication app(argc, argv);
    nocta::installLanguage(app);
    app.setApplicationName(nocta::tr("Einstellungen"));
    app.setDesktopFileName("nocta-settings");
    QQmlApplicationEngine engine;
    engine.addImageProvider("appicon", new AppIconProvider);
    // Quellbaum zuerst (Entwicklung), dann Installationsort; QML_IMPORT_PATH gilt zusätzlich
    if (QDir(NOCTA_SRC_QML_DIR "/Nocta/Design").exists()) engine.addImportPath(NOCTA_SRC_QML_DIR);
    engine.addImportPath(NOCTA_QML_DIR);
    NoctaMotion motion("apps"); // Einstellungen → Animationen
    motion.install(engine);
    Ctl ctl;
    ctl.refresh();
    engine.rootContext()->setContextProperty("ctl", &ctl);
    SysConf sysconf;
    sysconf.refresh();
    engine.rootContext()->setContextProperty("sysconf", &sysconf);
    Snapshots snapshots;
    engine.rootContext()->setContextProperty("snapshots", &snapshots);
    // --page NAME: Startseite (Name wie in der Seitenleiste)
    const QStringList args = app.arguments();
    const qsizetype pi = args.indexOf("--page");
    engine.rootContext()->setContextProperty("startPage", pi >= 0 && pi + 1 < args.size() ? args.at(pi + 1) : QString());
    // --find TITEL: nach dem Start zu dieser Einstellung springen (Starter, D-097)
    const qsizetype fi = args.indexOf("--find");
    engine.rootContext()->setContextProperty("startFind", fi >= 0 && fi + 1 < args.size() ? args.at(fi + 1) : QString());
    // Alltagswörter für die Suche (D-097); Quellbaum zuerst, dann Installationsort
    QVariantList searchWords;
    for (const QString &path : {qEnvironmentVariable("NOCTA_SETTINGS_SEARCH"),
                                QStringLiteral(NOCTA_SRC_QML_DIR "/../system/overlay/usr/share/nocta/settings-search.json"),
                                QStringLiteral("/usr/share/nocta/settings-search.json")}) {
        QFile f(path);
        if (path.isEmpty() || !f.open(QIODevice::ReadOnly)) continue;
        searchWords = QJsonDocument::fromJson(f.readAll()).toVariant().toMap().value("entries").toList();
        if (!searchWords.isEmpty()) break;
    }
    engine.rootContext()->setContextProperty("searchWords", searchWords);
    // --welcome: Rundgang beim ersten Anmelden (D-083) statt der Einstellungen
    const bool welcome = args.contains("--welcome");
    if (welcome) {
        app.setApplicationName(nocta::tr("Willkommen"));
        app.setDesktopFileName("nocta-welcome");
    }
    engine.load(QUrl(welcome ? "qrc:/qml/Welcome.qml" : "qrc:/qml/Main.qml"));
    if (engine.rootObjects().isEmpty()) return 1;
    return app.exec();
}
