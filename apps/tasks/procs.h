// Prozesse und Systemlast aus /proc. CPU-Anteile sind Differenzen zwischen zwei Abfragen
// (erste Abfrage: 0 %), bezogen auf die gesamte Rechenzeit aller Kerne.
#pragma once
#include <QHash>
#include <QObject>
#include <QVariantList>

struct StatLine { QString comm; char state = '?'; quint64 ticks = 0; qint64 rssPages = 0; };
// Eine Zeile aus /proc/<pid>/stat; comm darf Leerzeichen und Klammern enthalten
bool parseStat(const QString &line, StatLine &out);
// Erste Zeile von /proc/stat → (gesamt, untätig) in Ticks
bool parseCpuTotal(const QString &line, quint64 &total, quint64 &idle);
// MemTotal und MemAvailable in Byte aus /proc/meminfo
bool parseMem(const QString &meminfo, qint64 &total, qint64 &available);

class Procs : public QObject {
    Q_OBJECT
    Q_PROPERTY(double cpu READ cpu NOTIFY updated)          // 0..1 gesamt
    Q_PROPERTY(qint64 memTotal READ memTotal NOTIFY updated)
    Q_PROPERTY(qint64 memUsed READ memUsed NOTIFY updated)
    Q_PROPERTY(int cores READ cores CONSTANT)
public:
    explicit Procs(const QString &procRoot = "/proc", QObject *parent = nullptr);
    double cpu() const { return m_cpu; }
    qint64 memTotal() const { return m_memTotal; }
    qint64 memUsed() const { return m_memUsed; }
    int cores() const { return m_cores; }
    // Neu einlesen; Liste aus {pid, name, user, own, cpu (0..1), mem (Byte), state}
    Q_INVOKABLE QVariantList refresh();
    // SIGTERM (force: SIGKILL); "" bei Erfolg, sonst Fehlermeldung auf Deutsch
    Q_INVOKABLE QString stop(int pid, bool force) const;
    Q_INVOKABLE bool alive(int pid) const;
signals:
    void updated();

private:
    QString m_root;
    QHash<int, quint64> m_prevTicks;
    quint64 m_prevTotal = 0, m_prevIdle = 0;
    double m_cpu = 0;
    qint64 m_memTotal = 0, m_memUsed = 0;
    int m_cores = 1;
    QHash<uint, QString> m_users;
    QString userName(uint uid);
};
