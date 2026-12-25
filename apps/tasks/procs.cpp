#include "i18n.h"
#include "procs.h"
#include <QDir>
#include <QFile>
#include <QThread>
#include <cerrno>
#include <csignal>
#include <pwd.h>
#include <unistd.h>

static QString readAll(const QString &p) {
    QFile f(p);
    return f.open(QIODevice::ReadOnly) ? QString::fromUtf8(f.readAll()) : QString();
}

bool parseStat(const QString &line, StatLine &out) {
    const int open = line.indexOf('('), close = line.lastIndexOf(')');
    if (open < 0 || close < open) return false;
    out.comm = line.mid(open + 1, close - open - 1);
    const QStringList f = line.mid(close + 2).split(' ', Qt::SkipEmptyParts);
    // f[0] = state (Feld 3), utime = Feld 14 → f[11], stime → f[12], rss = Feld 24 → f[21]
    if (f.size() < 22) return false;
    out.state = f[0].isEmpty() ? '?' : f[0][0].toLatin1();
    out.ticks = f[11].toULongLong() + f[12].toULongLong();
    out.rssPages = f[21].toLongLong();
    return true;
}

bool parseCpuTotal(const QString &line, quint64 &total, quint64 &idle) {
    const QStringList f = line.split(' ', Qt::SkipEmptyParts);
    if (f.size() < 5 || f[0] != "cpu") return false;
    total = 0;
    for (int i = 1; i < f.size() && i <= 8; ++i) total += f[i].toULongLong(); // ohne guest (in user enthalten)
    idle = f[4].toULongLong() + (f.size() > 5 ? f[5].toULongLong() : 0);   // idle + iowait
    return true;
}

bool parseMem(const QString &m, qint64 &total, qint64 &available) {
    total = available = -1;
    for (const QString &l : m.split('\n')) {
        const QStringList f = l.split(' ', Qt::SkipEmptyParts);
        if (f.size() < 2) continue;
        if (f[0] == "MemTotal:") total = f[1].toLongLong() * 1024;
        else if (f[0] == "MemAvailable:") available = f[1].toLongLong() * 1024;
    }
    return total > 0 && available >= 0;
}

Procs::Procs(const QString &root, QObject *parent) : QObject(parent), m_root(root) {
    m_cores = qMax(1, QThread::idealThreadCount());
}

QString Procs::userName(uint uid) {
    auto it = m_users.find(uid);
    if (it != m_users.end()) return *it;
    const passwd *pw = getpwuid(uid);
    return m_users[uid] = pw ? QString::fromLocal8Bit(pw->pw_name) : QString::number(uid);
}

QVariantList Procs::refresh() {
    quint64 total = 0, idle = 0;
    parseCpuTotal(readAll(m_root + "/stat").section('\n', 0, 0), total, idle);
    const quint64 dTotal = total > m_prevTotal ? total - m_prevTotal : 0;
    m_cpu = dTotal && m_prevTotal ? 1.0 - double(idle - m_prevIdle) / dTotal : 0;
    qint64 mt, ma;
    if (parseMem(readAll(m_root + "/meminfo"), mt, ma)) { m_memTotal = mt; m_memUsed = mt - ma; }

    const qint64 page = sysconf(_SC_PAGESIZE);
    const uint me = getuid();
    QHash<int, quint64> ticks;
    QVariantList out;
    for (const QString &e : QDir(m_root).entryList(QDir::Dirs | QDir::NoDotAndDotDot)) {
        bool num;
        const int pid = e.toInt(&num);
        if (!num) continue;
        StatLine s;
        if (!parseStat(readAll(m_root + "/" + e + "/stat"), s)) continue; // Prozess gerade beendet
        // Kernel-Threads haben keine Befehlszeile; comm ist auf 15 Zeichen gekürzt → argv[0] nehmen
        const QByteArray cmd = [&] { QFile f(m_root + "/" + e + "/cmdline"); return f.open(QIODevice::ReadOnly) ? f.read(4096) : QByteArray(); }();
        const bool kernel = cmd.isEmpty();
        if (s.comm.size() == 15 && !kernel) {
            const QString argv0 = QString::fromLocal8Bit(cmd.left(cmd.indexOf('\0'))).section('/', -1);
            if (argv0.startsWith(s.comm)) s.comm = argv0;
        }
        ticks[pid] = s.ticks;
        uint uid = 0;
        const QString status = readAll(m_root + "/" + e + "/status");
        const int u = status.indexOf("\nUid:");
        if (u >= 0) uid = status.mid(u + 5).section('\t', 1, 1, QString::SectionSkipEmpty).toUInt();
        const auto prev = m_prevTicks.find(pid);
        const double cpu = (prev != m_prevTicks.end() && dTotal && s.ticks >= *prev) ? double(s.ticks - *prev) / dTotal : 0;
        out.append(QVariantMap{{"pid", pid}, {"name", s.comm}, {"user", userName(uid)}, {"own", uid == me},
                               {"cpu", cpu}, {"mem", s.rssPages * page}, {"state", QString(QChar(s.state))},
                               {"kernel", kernel}});
    }
    m_prevTicks = ticks;
    m_prevTotal = total;
    m_prevIdle = idle;
    emit updated();
    return out;
}

QString Procs::stop(int pid, bool force) const {
    if (pid <= 1) return nocta::tr("Dieser Prozess kann nicht beendet werden");
    if (::kill(pid, force ? SIGKILL : SIGTERM) == 0) return {};
    if (errno == EPERM) return nocta::tr("Keine Berechtigung – der Prozess gehört einem anderen Benutzer");
    if (errno == ESRCH) return nocta::tr("Der Prozess läuft nicht mehr");
    return QString::fromLocal8Bit(strerror(errno));
}

bool Procs::alive(int pid) const {
    if (::kill(pid, 0) != 0 && errno == ESRCH) return false;
    // Zombies zählen als beendet
    const QString st = readAll(m_root + "/" + QString::number(pid) + "/stat");
    StatLine s;
    return parseStat(st, s) && s.state != 'Z';
}
