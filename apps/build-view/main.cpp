// nocta-build-view: Zuschauerfenster der Bau-VM (D-218), Klick auf das Widget „Nocta-Bau“ öffnet es.
#include "console.h"
#include "i18n.h"
#include "motion.h"
#include <QDesktopServices>
#include <QDir>
#include <QGuiApplication>
#include <QProcess>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QQuickImageProvider>
#include <QUrl>

class Picture : public QQuickImageProvider {
public:
    explicit Picture(const Console &c) : QQuickImageProvider(QQuickImageProvider::Image), m_console(c) {}
    QImage requestImage(const QString &, QSize *size, const QSize &) override {
        const QImage i = m_console.image();
        if (size) *size = i.size();
        return i;
    }
private:
    const Console &m_console;
};

// Läuft die VM? Fragt systemd nebenbei, damit das Fenster nie hängt.
class Vm : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString state READ state NOTIFY changed) // wie ActiveState, leer = noch nicht gefragt
public:
    Vm() {
        connect(&m_ask, &QProcess::finished, this, [this] {
            const QString s = QString::fromUtf8(m_ask.readAllStandardOutput()).trimmed();
            if (s != m_state) { m_state = s; emit changed(); }
        });
    }
    QString state() const { return m_state; }
    Q_INVOKABLE void ask() {
        if (m_ask.state() == QProcess::NotRunning)
            m_ask.start("systemctl", {"--user", "show", "-p", "ActiveState", "--value", "nocta-bau.service"});
    }
    // Seite des Laufs im privaten Bau-Repo (braucht die Anmeldung im Browser)
    Q_INVOKABLE void openRun(qlonglong run) {
        QString url = "https://github.com/jejebegogu/nocta-bau/actions";
        if (run > 0) url += "/runs/" + QString::number(run);
        QDesktopServices::openUrl(QUrl(url));
    }
signals:
    void changed();
private:
    QProcess m_ask;
    QString m_state;
};

int main(int argc, char *argv[]) {
    QGuiApplication app(argc, argv);
    nocta::installLanguage(app);
    app.setApplicationName(nocta::tr("Nocta-Bau"));
    app.setDesktopFileName("nocta-build-view");
    Console console(QDir::homePath() + "/.local/share/nocta-bau/konsole.log");
    Vm vm;
    QQmlApplicationEngine engine;
    engine.addImageProvider("vm", new Picture(console));
    if (QDir(NOCTA_SRC_QML_DIR "/Nocta/Design").exists()) engine.addImportPath(NOCTA_SRC_QML_DIR);
    engine.addImportPath(NOCTA_QML_DIR);
    NoctaMotion motion("apps"); // Einstellungen → Animationen
    motion.install(engine);
    engine.rootContext()->setContextProperty("log", &console);
    engine.rootContext()->setContextProperty("vm", &vm);
    engine.load(QUrl("qrc:/qml/Main.qml"));
    if (engine.rootObjects().isEmpty()) return 1;
    return app.exec();
}
#include "main.moc"
