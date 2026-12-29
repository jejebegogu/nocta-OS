// nocta-notes: Notizen mit dem Stift (Qt 6 / QML, D-174). Transparenter Fenstergrund, Glas vom Compositor.
#include "canvas.h"
#include "device.h"
#include "glass.h"
#include "i18n.h"
#include "library.h"
#include "motion.h"
#include "ruler.h"
#include <QDir>
#include <QFontDatabase>
#include <QGuiApplication>
#include <QQmlApplicationEngine>
#include <QQmlContext>

// Anzeigename: steht nur hier und in nocta-notes.desktop 
constexpr const char *kAppName = "Penumbra";

int main(int argc, char *argv[]) {
    // Jeden Stiftpunkt behalten, auch wenn mehrere auf ein Bild fallen
    QCoreApplication::setAttribute(Qt::AA_CompressTabletEvents, false);
    QGuiApplication app(argc, argv);
    nocta::installLanguage(app);
    app.setApplicationName(kAppName);
    app.setDesktopFileName("nocta-notes");
    for (const QString &f : QDir(":/fonts").entryList()) QFontDatabase::addApplicationFont(":/fonts/" + f); // nur Android
    qmlRegisterType<NoteCanvas>("Nocta.Notes", 1, 0, "NoteCanvas");
    qmlRegisterType<PageThumb>("Nocta.Notes", 1, 0, "PageThumb");
    qmlRegisterType<RulerItem>("Nocta.Notes", 1, 0, "RulerItem");
    qmlRegisterType<PaperPreview>("Nocta.Notes", 1, 0, "PaperPreview");
    qmlRegisterType<LensItem>("Nocta.Notes", 1, 0, "LensItem");
    qmlRegisterType<GlassItem>("Nocta.Notes", 1, 0, "GlassItem");
    QQmlApplicationEngine engine;
    engine.addImportPath("qrc:/nocta"); // Android bringt Nocta.Design in der App mit
    if (QDir(NOCTA_SRC_QML_DIR "/Nocta/Design").exists()) engine.addImportPath(NOCTA_SRC_QML_DIR);
    engine.addImportPath(NOCTA_QML_DIR);
    NoctaMotion motion("apps"); // Einstellungen → Animationen
    motion.install(engine);
    Library library;
    engine.rootContext()->setContextProperty("library", &library);
    engine.rootContext()->setContextProperty("device", Device::instance());
    // Datei als Argument: Notizbuch öffnen oder PDF/Bild als neues Notizbuch
    QString file;
    if (argc > 1) {
        const QString a = QString::fromLocal8Bit(argv[1]);
        file = a.startsWith("file:") ? QUrl(a).toLocalFile() : QFileInfo(a).absoluteFilePath();
    }
    engine.rootContext()->setContextProperty("startFile", file);
    engine.rootContext()->setContextProperty("appName", QString::fromUtf8(kAppName));
    engine.load(QUrl("qrc:/qml/Main.qml"));
    if (engine.rootObjects().isEmpty()) return 1;
#ifdef Q_OS_ANDROID
    Device::instance()->start();
#endif
    return app.exec();
}
