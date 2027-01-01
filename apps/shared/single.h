// Nur ein Fenster je Sitzung (D-236): Ein zweiter Start reicht seinen Auftrag an das laufende Programm
// weiter, holt dessen Fenster nach vorn und endet. Qt-Apps ohne eigene Dokumente binden das ein.
#pragma once
#include <QDir>
#include <QElapsedTimer>
#include <QFile>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QLocalServer>
#include <QLocalSocket>
#include <QLockFile>
#include <QThread>
#include <functional>
#include <memory>

class NoctaSingle {
public:
    explicit NoctaSingle(const QString &app) : m_app(app) {
        const QString run = qEnvironmentVariable("XDG_RUNTIME_DIR", QDir::tempPath());
        const QString display = QFileInfo(qEnvironmentVariable("WAYLAND_DISPLAY", "wayland-0")).fileName();
        m_path = QStringLiteral("%1/%2-%3").arg(run, app, display);
    }
    ~NoctaSingle() { stop(); }

    // true: dieses Programm ist das einzige und soll sein Fenster öffnen.
    // false: Ein anderes läuft und hat `args` bekommen.
    bool first(const QStringList &args) {
        m_lock = std::make_unique<QLockFile>(m_path + ".lock");
        m_lock->setStaleLockTime(0); // gilt, solange der Prozess lebt (ein Absturz gibt frei)
        QElapsedTimer t;
        t.start();
        while (!m_lock->tryLock(0)) {
            if (m_lock->error() != QLockFile::LockFailedError) return true; // Ordner nicht beschreibbar
            if (handOver(args)) {
                raise();
                return false;
            }
            // Das andere startet oder endet gerade
            if (t.elapsed() > 5000) return false;
            QThread::msleep(50);
        }
        QLocalServer::removeServer(m_path + ".sock");
        m_server.setSocketOptions(QLocalServer::UserAccessOption);
        m_server.listen(m_path + ".sock");
        return true;
    }
    void onArgs(std::function<void(const QStringList &)> f) {
        m_handler = std::move(f);
        QObject::connect(&m_server, &QLocalServer::newConnection, &m_server, [this] { accept(); });
        accept(); // was während des Starts schon ankam
    }
    // Gleich nach dem Ende der Ereignisschleife: Ein neuer Start soll nicht auf das Aufräumen warten
    void stop() {
        m_server.close();
        if (m_lock) m_lock->unlock();
    }

private:
    void accept() {
        while (QLocalSocket *s = m_server.nextPendingConnection()) {
            QObject::connect(s, &QLocalSocket::disconnected, s, &QObject::deleteLater);
            const auto take = [this, s] {
                if (!s->canReadLine()) return;
                QStringList args;
                for (const auto &v : QJsonDocument::fromJson(s->readLine()).array()) args << v.toString();
                s->write("ok\n");
                s->flush();
                m_handler(args);
            };
            QObject::connect(s, &QLocalSocket::readyRead, s, take);
            take();
        }
    }
    bool handOver(const QStringList &args) {
        QLocalSocket s;
        s.connectToServer(m_path + ".sock");
        if (!s.waitForConnected(500)) return false;
        s.write(QJsonDocument(QJsonArray::fromStringList(args)).toJson(QJsonDocument::Compact) + "\n");
        s.waitForBytesWritten(500);
        // Ohne Antwort getrennt: Es war gerade beim Beenden. Ohne Antwort verbunden: Es ist beschäftigt
        // und liest den Auftrag später, ein zweites Fenster hülfe da nicht.
        return s.waitForReadyRead(3000) || s.state() == QLocalSocket::ConnectedState;
    }
    // Der Compositor holt das Fenster; selbst darf sich eine App nicht vordrängen (activation.rs).
    // Nicht „activate_app“: Das legt ein Fenster, das schon vorn ist, ins Dock.
    void raise() const {
        const auto list = ask({{"cmd", "windows"}})["windows"].toArray();
        for (const auto &w : list)
            if (w.toObject()["app_id"].toString() == m_app) {
                ask({{"cmd", "activate_window"}, {"id", w.toObject()["id"]}});
                return;
            }
    }
    static QJsonObject ask(const QJsonObject &what) {
        QLocalSocket s;
        s.connectToServer(qEnvironmentVariable("NOCTA_IPC"));
        if (!s.waitForConnected(500)) return {};
        s.write(QJsonDocument(what).toJson(QJsonDocument::Compact) + "\n");
        QByteArray line;
        while (!line.endsWith('\n') && s.waitForReadyRead(1000)) line += s.readAll();
        return QJsonDocument::fromJson(line).object();
    }
    QString m_app, m_path;
    std::unique_ptr<QLockFile> m_lock;
    QLocalServer m_server;
    std::function<void(const QStringList &)> m_handler;
};
