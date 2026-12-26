// Größe des Passwortfensters: Nach jedem Öffnen muss der ganze Inhalt (Passwortfeld, Knöpfe) sichtbar sein.
// Läuft ohne polkitd mit einem Ersatz für `agent`. Aussagekräftig vor allem unter Wayland
// (QT_QPA_PLATFORM=wayland im Headless-Compositor), weil dort der Compositor die Größe mitbestimmt.
#include "reason.h"
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QQuickItem>
#include <QQuickWindow>
#include <QtTest>

class FakeAgent : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool active MEMBER active NOTIFY changed)
    Q_PROPERTY(bool busy MEMBER busy NOTIFY changed)
    Q_PROPERTY(QString message MEMBER message NOTIFY changed)
    Q_PROPERTY(QString actionId MEMBER actionId NOTIFY changed)
    Q_PROPERTY(bool plain MEMBER plain NOTIFY changed)
    Q_PROPERTY(QString user MEMBER user NOTIFY changed)
    Q_PROPERTY(QString error MEMBER error NOTIFY changed)
public:
    bool active = false, busy = false, plain = false;
    QString message, actionId, user, error;
    Q_INVOKABLE void authenticate(const QString &) {}
    Q_INVOKABLE void cancel() {}
    void ask(const QString &msg) {
        active = true;
        message = msg;
        actionId = "org.freedesktop.packagekit.system-update";
        user = "Test (test)";
        emit changed();
        emit asked();
    }
    void close() {
        active = false;
        message.clear();
        actionId.clear();
        user.clear();
        emit changed();
    }
signals:
    void changed();
    void asked();
};

class DialogTest : public QObject {
    Q_OBJECT
    FakeAgent agent;
    QQmlApplicationEngine engine;
    QQuickWindow *win = nullptr;

    void checkFits() {
        QVERIFY(QTest::qWaitForWindowExposed(win));
        QTest::qWait(400); // Antworten des Compositors auf Größenänderungen abwarten
        auto *col = win->contentItem()->childItems().value(0);
        QVERIFY(col);
        qInfo("Fenster %d, Inhalt %.0f + Rand %.0f", win->height(), col->implicitHeight(), 2 * col->y());
        QVERIFY(col->implicitHeight() > 150);
        QVERIFY2(win->height() >= col->implicitHeight() + 2 * col->y(), "Inhalt ist abgeschnitten");
        // Auch das gezeichnete Bild (unter Wayland die wirklich vereinbarte Größe) muss reichen
        QVERIFY(win->contentItem()->height() >= col->implicitHeight() + 2 * col->y());
    }

private slots:
    void initTestCase() {
        engine.addImportPath(NOCTA_SRC_QML_DIR);
        engine.rootContext()->setContextProperty("agent", &agent);
        engine.load(QUrl("qrc:/qml/Main.qml"));
        QVERIFY(!engine.rootObjects().isEmpty());
        win = qobject_cast<QQuickWindow *>(engine.rootObjects().first());
        QVERIFY(win && !win->isVisible());
        QTest::qWait(200); // wie im Betrieb: der Agent startet lange vor der ersten Anfrage
    }
    void verstaendlicherAnlass() {
        const QMap<QString, QString> d{{"drive", "Samsung SSD 990 PRO 4TB (/dev/nvme0n1p3)"}, {"device", "/dev/nvme0n1p3"}};
        QCOMPARE(nocta::reason("org.freedesktop.udisks2.filesystem-mount-system", d), QString("Um das Laufwerk „Samsung SSD 990 PRO 4TB“ zu öffnen, wird ein Passwort gebraucht."));
        QVERIFY(nocta::reason("org.freedesktop.udisks2.filesystem-unmount-others", {{"id.label", "Windows"}}).contains("„Windows“ auszuwerfen"));
        QVERIFY(nocta::reason("org.freedesktop.policykit.exec", {{"program", "/usr/bin/x"}}).endsWith("/usr/bin/x"));
        // Unbekanntes nicht umdeuten
        QVERIFY(nocta::reason("org.freedesktop.packagekit.system-update", d).isEmpty());
        QVERIFY(nocta::reason("org.freedesktop.udisks2.modify-device-system", d).isEmpty());
    }
    void ersteAnfrage() { agent.ask("Zum Aktualisieren von Software ist eine Anmeldung nötig."); checkFits(); }
    void langerAnlassBeiOffenemFenster() {
        agent.ask(QString("Ein sehr langer Anlass, der über mehrere Zeilen umbricht. ").repeated(5));
        checkFits();
    }
    void erneuteAnfrage() {
        for (int i = 0; i < 3; ++i) {
            agent.close();
            QTRY_VERIFY(!win->isVisible());
            QTest::qWait(300);
            agent.ask(i % 2 ? QString("Langer Anlass mit Umbruch. ").repeated(8) : QString("Kurz."));
            checkFits();
            if (QTest::currentTestFailed()) return;
        }
    }
};

int main(int argc, char *argv[]) {
    QGuiApplication app(argc, argv);
    app.setQuitOnLastWindowClosed(false);
    DialogTest t;
    return QTest::qExec(&t, argc, argv);
}
#include "test_dialog.moc"
