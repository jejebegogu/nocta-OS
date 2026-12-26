// Kopieren und Verschieben im Hintergrund: Die Oberfläche bleibt bedienbar, zeigt den Fortschritt
// und kann abbrechen. Mehrere Aufträge laufen nacheinander.
#pragma once
#include <QMutex>
#include <QObject>
#include <QPair>
#include <QStringList>
#include <QThreadPool>
#include <QTimer>
#include <atomic>
#include <deque>
#include <memory>

struct CopyJob {
    QStringList paths;
    QString dir;
    bool move = false;
    // Vom Arbeits-Thread geschrieben, von der Oberfläche gelesen
    std::atomic<qint64> done{0}, total{0};
    std::atomic<bool> cancel{false}, flushing{false};
    void setName(const QString &n) { QMutexLocker l(&m_lock); m_name = n; }
    QString name() const { QMutexLocker l(&m_lock); return m_name; }
    // Ergebnis, gültig nach run()
    int ok = 0;
    QList<QPair<QString, QString>> moved; // von → nach, angeheftete Ordner ziehen mit
    QString error; // erster Fehler, verständlich formuliert

    // Bei Namensgleichheit „Name (Kopie)“. Scheitert ein Objekt oder wird abgebrochen, bleibt davon
    // nichts Halbes liegen; beim Verschieben geht das Original erst weg, wenn die Kopie steht.
    void run();

private:
    bool copyItem(const QString &from, const QString &to);
    bool copyFile(const QString &from, const QString &to);
    void fail(int err);
    mutable QMutex m_lock;
    QString m_name;
};

class Copier : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool active READ active NOTIFY changed)
    Q_PROPERTY(bool move READ move NOTIFY changed)
    Q_PROPERTY(bool flushing READ flushing NOTIFY changed) // alles gelesen, der Stick schreibt noch
    Q_PROPERTY(QString name READ name NOTIFY changed)      // Datei, die gerade dran ist
    Q_PROPERTY(double done READ done NOTIFY changed)       // Byte
    Q_PROPERTY(double total READ total NOTIFY changed)
    Q_PROPERTY(int waiting READ waiting NOTIFY changed)    // weitere Aufträge
public:
    explicit Copier(QObject *parent = nullptr);
    ~Copier() override; // bricht ab und räumt halbe Dateien weg
    Q_INVOKABLE void start(const QStringList &paths, const QString &dir, bool move);
    Q_INVOKABLE void cancel(); // den laufenden und alle wartenden Aufträge

    bool active() const { return m_job != nullptr; }
    bool move() const { return m_job && m_job->move; }
    bool flushing() const { return m_job && m_job->flushing; }
    QString name() const { return m_job ? m_job->name() : QString(); }
    double done() const { return m_job ? double(m_job->done) : 0; }
    double total() const { return m_job ? double(m_job->total) : 0; }
    int waiting() const { return int(m_queue.size()); }
signals:
    void changed();
    void finished(const QString &text, bool ok);

private:
    void next();
    static QString summary(const CopyJob &j);
    std::shared_ptr<CopyJob> m_job;
    std::deque<std::shared_ptr<CopyJob>> m_queue;
    QThreadPool m_pool;
    QTimer m_tick;
};
