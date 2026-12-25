// nocta-polkit-agent: Polkit-Authentifizierungsagent der Sitzung (startet mit nocta-session).
//   nocta-polkit-agent              → Agent für die eigene logind-Sitzung
//   nocta-polkit-agent --process P  → nur für Prozess P (Tests ohne logind, wie pkttyagent)
#include "i18n.h"
#include "agent.h"
#include <QCommandLineParser>
#include <QDir>
#include <QGuiApplication>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <cstdio>

int main(int argc, char *argv[]) {
    QGuiApplication app(argc, argv);
    nocta::installLanguage(app);
    app.setApplicationName(nocta::tr("Authentifizierung"));
    app.setDesktopFileName("nocta-polkit-agent");
    app.setQuitOnLastWindowClosed(false); // Dialog wird nur versteckt, der Agent läuft weiter
    QCommandLineParser cli;
    cli.addHelpOption();
    QCommandLineOption process("process", "Nur für diesen Prozess anmelden (Tests).", "pid");
    cli.addOption(process);
    cli.process(app);

    Agent agent;
    QString err;
    if (!agent.registerAgent(cli.isSet(process) ? cli.value(process).toLong() : 0, &err)) {
        std::fprintf(stderr, "nocta-polkit-agent: Anmeldung bei polkitd fehlgeschlagen: %s\n", qPrintable(err));
        return 1;
    }
    QQmlApplicationEngine engine;
    if (QDir(NOCTA_SRC_QML_DIR "/Nocta/Design").exists()) engine.addImportPath(NOCTA_SRC_QML_DIR);
    engine.addImportPath(NOCTA_QML_DIR);
    engine.rootContext()->setContextProperty("agent", &agent);
    engine.load(QUrl("qrc:/qml/Main.qml"));
    if (engine.rootObjects().isEmpty()) return 1;
    return app.exec();
}
