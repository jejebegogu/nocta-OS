// Bewegung in den Qt-Apps (Einstellungen → Animationen): liest ~/.config/nocta/motion (gleiches
// Format wie nocta-design::motion::Prefs: speed=…, all=on|off, off=bereich,…) und stellt den
// Faktor als globales Objekt `NoctaMotion` bereit. Theme.qml rechnet alle Dauern damit
// (0 = ohne Bewegung). Änderungen greifen sofort (Dateiüberwachung).
#pragma once
#include <QDir>
#include <QFile>
#include <QFileSystemWatcher>
#include <QJSEngine>
#include <QObject>
#include <QStandardPaths>

class NoctaMotion : public QObject {
    Q_OBJECT
    Q_PROPERTY(double factor READ factor NOTIFY changed)
public:
    // area: Bereich dieser App ("files", "appcenter", "apps")
    NoctaMotion(const QString &area, QObject *parent = nullptr) : QObject(parent), m_area(area) {
        m_dir = QStandardPaths::writableLocation(QStandardPaths::GenericConfigLocation) + "/nocta";
        m_path = m_dir + "/motion";
        if (qEnvironmentVariableIsSet("XDG_CONFIG_HOME")) {
            m_dir = qEnvironmentVariable("XDG_CONFIG_HOME") + "/nocta";
            m_path = m_dir + "/motion";
        }
        QDir().mkpath(m_dir);
        m_watch.addPath(m_dir);
        if (QFile::exists(m_path)) m_watch.addPath(m_path);
        connect(&m_watch, &QFileSystemWatcher::directoryChanged, this, [this] {
            if (QFile::exists(m_path) && !m_watch.files().contains(m_path)) m_watch.addPath(m_path);
            reload();
        });
        connect(&m_watch, &QFileSystemWatcher::fileChanged, this, [this] {
            if (QFile::exists(m_path) && !m_watch.files().contains(m_path)) m_watch.addPath(m_path);
            reload();
        });
        reload();
    }
    double factor() const { return m_factor; }

    // Vor dem Laden der Oberfläche aufrufen
    void install(QJSEngine &engine) { engine.globalObject().setProperty("NoctaMotion", engine.newQObject(this)); }

    static double parse(const QString &text, const QString &area) {
        double speed = 1;
        bool allOff = false;
        QStringList off;
        for (const QString &raw : text.split('\n')) {
            const QString line = raw.trimmed();
            const int eq = line.indexOf('=');
            if (eq < 0) continue;
            const QString k = line.left(eq).trimmed(), v = line.mid(eq + 1).trimmed();
            if (k == "speed") {
                bool ok;
                const double f = QString(v).replace(',', '.').toDouble(&ok);
                if (ok) speed = qBound(0.5, f, 3.0);
            } else if (k == "all") {
                allOff = v == "off";
            } else if (k == "off") {
                for (const QString &a : v.split(',')) if (!a.trimmed().isEmpty()) off << a.trimmed();
            }
        }
        return allOff || off.contains(area) ? 0.0 : 1.0 / speed;
    }

signals:
    void changed();

private:
    void reload() {
        QFile f(m_path);
        const double v = f.open(QIODevice::ReadOnly) ? parse(QString::fromUtf8(f.readAll()), m_area) : 1.0;
        if (v != m_factor) {
            m_factor = v;
            emit changed();
        }
    }
    QString m_area, m_dir, m_path;
    QFileSystemWatcher m_watch;
    double m_factor = 1;
};
