// nocta-sheets: D&D-Charakterbögen, Kampagnen und Notizen (Qt 6 / QML, D-235). Oberfläche nur englisch (D-234).
#include "glass.h"
#include "keymodel.h"
#include "motion.h"
#include "store.h"
#include <QDir>
#include <QFileInfo>
#include <QGuiApplication>
#include <QIcon>
#include <QLocalServer>
#include <QLocalSocket>
#include <QQmlApplicationEngine>
#include <QQmlComponent>
#include <QQmlContext>

// Nur ein Fenster je Nutzer: Zwei würden sich beim Speichern überschreiben. Ein zweiter Start reicht seine Datei weiter
class Single : public QObject {
    Q_OBJECT
public:
    bool first(const QString &file) {
        const QString name = "nocta-sheets-" + QString::number(qHash(QDir::homePath() + qEnvironmentVariable("XDG_DATA_HOME")));
        QLocalSocket s;
        s.connectToServer(name);
        if (s.waitForConnected(400)) { s.write(qgetenv("XDG_ACTIVATION_TOKEN") + '\n' + file.toUtf8()); s.waitForBytesWritten(1000); s.disconnectFromServer(); return false; }
        QLocalServer::removeServer(name);
        m_server.setSocketOptions(QLocalServer::UserAccessOption);
        m_server.listen(name);
        connect(&m_server, &QLocalServer::newConnection, this, [this] {
            auto *c = m_server.nextPendingConnection();
            connect(c, &QLocalSocket::disconnected, this, [this, c] {
                const QByteArray got = c->readAll();
                const qsizetype n = got.indexOf('\n');
                if (n > 0) qputenv("XDG_ACTIVATION_TOKEN", got.left(n)); // damit das Fenster unter Wayland nach vorn darf
                emit opened(QString::fromUtf8(got.mid(n + 1)));
                c->deleteLater();
            });
        });
        return true;
    }
signals:
    void opened(const QString &path);

private:
    QLocalServer m_server;
};

int main(int argc, char *argv[]) {
    QGuiApplication app(argc, argv);
    app.setApplicationName("Character Sheets");
    app.setDesktopFileName("nocta-sheets");
    app.setWindowIcon(QIcon::fromTheme("nocta-sheets"));
    QFont font("Inter"); font.setPixelSize(13); app.setFont(font);
    QString file;
    if (argc > 1) {
        const QString a = QString::fromLocal8Bit(argv[1]);
        file = a.startsWith("file:") ? QUrl(a).toLocalFile() : QFileInfo(a).absoluteFilePath();
    }
    Single single;
    if (!single.first(file)) return 0;
    qmlRegisterType<GlassCard>("Nocta.Sheets", 1, 0, "GlassCard");
    qmlRegisterType<GlassBack>("Nocta.Sheets", 1, 0, "GlassBack");
    qmlRegisterType<KeyModel>("Nocta.Sheets", 1, 0, "KeyModel");
    Store store; // vor der Engine, damit sie beim Beenden länger leben
    Watch watch;
    QQmlApplicationEngine engine;
    engine.addImportPath("qrc:/nocta");
    NoctaMotion motion("apps");
    motion.install(engine);
    engine.rootContext()->setContextProperty("store", &store);
    engine.rootContext()->setContextProperty("watch", &watch);
    engine.rootContext()->setContextProperty("single", &single);
    engine.rootContext()->setContextProperty("startFile", file);
    engine.load(QUrl("qrc:/qml/Main.qml"));
    if (engine.rootObjects().isEmpty()) return 1;
#ifdef NOCTA_SHEETS_TESTHOOK // nur in der Testfassung (cmake -DTESTHOOK=ON): führt eine QML-Datei im Programm aus
    if (qEnvironmentVariableIsSet("NOCTA_SHEETS_TEST")) {
        QQmlComponent c(&engine, QUrl::fromLocalFile(qEnvironmentVariable("NOCTA_SHEETS_TEST")));
        auto *t = c.createWithInitialProperties({{"win", QVariant::fromValue(engine.rootObjects().first())}});
        if (!t) { qWarning() << c.errors(); return 1; }
        t->setParent(&engine);
        return app.exec();
    }
#endif
    return app.exec();
}
#include "main.moc"
