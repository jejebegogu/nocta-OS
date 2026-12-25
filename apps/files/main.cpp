// nocta-files: Dateimanager (Qt 6 / QML, D-006). Transparenter Fenstergrund, Glas vom Compositor.
#include "motion.h"
#include "fs.h"
#include "transfer.h"
#include <QDir>
#include <QFileInfo>
#include <QGuiApplication>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QUrl>

int main(int argc, char *argv[]) {
    QGuiApplication app(argc, argv);
    app.setApplicationName("Dateien");
    app.setDesktopFileName("nocta-files");
    QString start = QDir::homePath();
    if (argc > 1) { // Pfad oder file://-URL (Exec=nocta-files %U)
        const QString a = QString::fromLocal8Bit(argv[1]);
        const QString p = a.startsWith("file:") ? QUrl(a).toLocalFile() : QFileInfo(a).absoluteFilePath();
        if (QFileInfo(p).isDir()) start = QDir(p).absolutePath();
    }
    QQmlApplicationEngine engine;
    if (QDir(NOCTA_SRC_QML_DIR "/Nocta/Design").exists()) engine.addImportPath(NOCTA_SRC_QML_DIR);
    engine.addImportPath(NOCTA_QML_DIR);
    NoctaMotion motion("files"); // Einstellungen → Animationen
    motion.install(engine);
    Fs fs;
    Transfer transfer;
    engine.rootContext()->setContextProperty("fs", &fs);
    engine.rootContext()->setContextProperty("transfer", &transfer);
    engine.rootContext()->setContextProperty("startDir", start);
    engine.load(QUrl("qrc:/qml/Main.qml"));
    if (engine.rootObjects().isEmpty()) return 1;
    return app.exec();
}
