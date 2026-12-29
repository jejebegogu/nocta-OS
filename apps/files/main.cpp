// nocta-files: Dateimanager (Qt 6 / QML, D-006). Transparenter Fenstergrund, Glas vom Compositor.
#include "i18n.h"
#include "motion.h"
#include "copy.h"
#include "fileview.h"
#include "fs.h"
#include "iconprovider.h"
#include "openwith.h"
#include "properties.h"
#include "thumbs.h"
#include "transfer.h"
#include "pick.h"
#include <QDir>
#include <QFileInfo>
#include <QGuiApplication>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QUrl>

int main(int argc, char *argv[]) {
    QGuiApplication app(argc, argv);
    nocta::installLanguage(app);
    app.setApplicationName(nocta::tr("Dateien"));
    app.setDesktopFileName("nocta-files");
    // Dateiauswahl für andere Apps (Portal, pick.h): nocta-files --pick JSON
    const bool picking = argc > 2 && QByteArray(argv[1]) == "--pick";
    QString start = QDir::homePath();
    // Vom Desktop (D-169): nocta-files --open DATEI öffnet mit der Standard-App, --open-with fragt
    // immer. Gibt es keine Standard-App, geht der Ordner auf und fragt dort.
    // --properties DATEI…: Eigenschaften (D-195)
    QString ask;
    QStringList askProperties;
    const QByteArray flag = argc > 2 ? QByteArray(argv[1]) : QByteArray();
    if (flag == "--open" || flag == "--open-with") {
        ask = QFileInfo(QString::fromLocal8Bit(argv[2])).absoluteFilePath();
        if (flag == "--open" && Fs().open(ask)) return 0;
        start = QFileInfo(ask).absolutePath();
    } else if (flag == "--properties") {
        for (int i = 2; i < argc; ++i) askProperties << QFileInfo(QString::fromLocal8Bit(argv[i])).absoluteFilePath();
        start = QFileInfo(askProperties.first()).absolutePath();
    } else if (argc > 1 && !picking) { // Pfad oder file://-URL (Exec=nocta-files %U)
        const QString a = QString::fromLocal8Bit(argv[1]);
        const QString p = a.startsWith("file:") ? QUrl(a).toLocalFile() : QFileInfo(a).absoluteFilePath();
        if (QFileInfo(p).isDir()) start = QDir(p).absolutePath();
    }
    qmlRegisterType<FileView>("Nocta.Files", 1, 0, "FileView");
    QQmlApplicationEngine engine;
    if (QDir(NOCTA_SRC_QML_DIR "/Nocta/Design").exists()) engine.addImportPath(NOCTA_SRC_QML_DIR);
    engine.addImportPath(NOCTA_QML_DIR);
    NoctaMotion motion("files"); // Einstellungen → Animationen
    motion.install(engine);
    engine.addImageProvider("appicon", new AppIconProvider);
    engine.addImageProvider("thumb", new ThumbProvider);
    Fs fs;
    OpenWith openWith;
    Properties properties;
    Transfer transfer;
    Copier copier;
    engine.rootContext()->setContextProperty("fs", &fs);
    engine.rootContext()->setContextProperty("openWith", &openWith);
    engine.rootContext()->setContextProperty("properties", &properties);
    engine.rootContext()->setContextProperty("askProperties", askProperties);
    engine.rootContext()->setContextProperty("transfer", &transfer);
    engine.rootContext()->setContextProperty("copier", &copier);
    engine.rootContext()->setContextProperty("startDir", start);
    engine.rootContext()->setContextProperty("askOpen", ask);
    Pick pick(picking ? QByteArray(argv[2]) : QByteArray("{}"));
    if (picking) {
        app.setDesktopFileName("nocta-files-pick");
        engine.rootContext()->setContextProperty("pick", &pick);
    }
    engine.load(QUrl(picking ? "qrc:/qml/Picker.qml" : "qrc:/qml/Main.qml"));
    if (engine.rootObjects().isEmpty()) return 1;
    return app.exec();
}
