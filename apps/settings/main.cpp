// nocta-settings: Systemeinstellungen (Qt 6 / QML, D-006). Fenster mit transparentem Grund,
// das Glas zeichnet der Compositor.
#include "i18n.h"
#include "motion.h"
#include "ctl.h"
#include "iconprovider.h"
#include "single.h"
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
    const QStringList args = app.arguments();
    // --welcome: Rundgang beim ersten Anmelden (D-083) statt der Einstellungen
    const bool welcome = args.contains("--welcome");
    // Ein zweiter Start öffnet kein zweites Fenster, sondern holt das offene (D-236)
    NoctaSingle single(welcome ? "nocta-welcome" : "nocta-settings");
    if (!single.first(args)) return 0;
    QQmlApplicationEngine engine;
    engine.addImageProvider("appicon", new AppIconProvider);
    // Quellbaum zuerst (Entwicklung), dann Installationsort; QML_IMPORT_PATH gilt zusätzlich
    if (QDir(NOCTA_SRC_QML_DIR "/Nocta/Design").exists()) engine.addImportPath(NOCTA_SRC_QML_DIR);
    engine.addImportPath(NOCTA_QML_DIR);
    NoctaMotion motion("apps"); // Einstellungen → Animationen
    motion.install(engine);
    Ctl ctl;
    ctl.poll(); // im Hintergrund: Das Fenster soll auch auf einem ausgelasteten Rechner sofort da sein
    engine.rootContext()->setContextProperty("ctl", &ctl);
    SysConf sysconf;
    sysconf.refresh();
    engine.rootContext()->setContextProperty("sysconf", &sysconf);
    Snapshots snapshots;
    engine.rootContext()->setContextProperty("snapshots", &snapshots);
    // --page NAME: Startseite (Name wie in der Seitenleiste)
    const auto value = [](const QStringList &args, const QString &key) {
        const qsizetype i = args.indexOf(key);
        return i >= 0 && i + 1 < args.size() ? args.at(i + 1) : QString();
    };
    engine.rootContext()->setContextProperty("startPage", value(args, "--page"));
    // --find TITEL: nach dem Start zu dieser Einstellung springen (Starter, D-097)
    engine.rootContext()->setContextProperty("startFind", value(args, "--find"));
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
    if (welcome) {
        app.setApplicationName(nocta::tr("Willkommen"));
        app.setDesktopFileName("nocta-welcome");
    }
    engine.load(QUrl(welcome ? "qrc:/qml/Welcome.qml" : "qrc:/qml/Main.qml"));
    if (engine.rootObjects().isEmpty()) return 1;
    single.onArgs([&engine, value](const QStringList &args) {
        QObject *win = engine.rootObjects().first();
        if (win->metaObject()->indexOfMethod("open(QVariant,QVariant)") >= 0)
            QMetaObject::invokeMethod(win, "open", Q_ARG(QVariant, value(args, "--page")), Q_ARG(QVariant, value(args, "--find")));
    });
    const int code = app.exec();
    single.stop();
    return code;
}
