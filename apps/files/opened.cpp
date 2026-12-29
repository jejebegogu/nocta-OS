#include "opened.h"
#include <QDateTime>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QSaveFile>
#include <QStandardPaths>
#include <QUrl>
#include <QXmlStreamReader>
#include <algorithm>
#include <vector>

static QString dataDir() { return QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation); }
static QString logFile() { return dataDir() + "/nocta/files-opened"; }

static constexpr qint64 kBig = 512 << 10; // ab da ausdünnen …
static constexpr size_t kKeep = 2000;     // … auf so viele Einträge

static QByteArray line(const QString &path, qint64 ms) { return QByteArray::number(ms) + ' ' + QUrl::toPercentEncoding(path, "/") + '\n'; }

// Je Zeile „ms Pfad“, die letzte zu einem Pfad gilt
static QHash<QString, qint64> readLog() {
    QHash<QString, qint64> out;
    QFile f(logFile());
    if (!f.open(QIODevice::ReadOnly)) return out;
    for (const QByteArray &l : f.readAll().split('\n')) {
        const int cut = l.indexOf(' ');
        if (cut > 0) out.insert(QUrl::fromPercentEncoding(l.mid(cut + 1)), l.left(cut).toLongLong());
    }
    return out;
}

Opened *Opened::instance() {
    static Opened o;
    return &o;
}

void Opened::note(const QString &path) {
    QDir().mkpath(QFileInfo(logFile()).path());
    if (QFileInfo(logFile()).size() > kBig) {
        const auto now = readLog();
        std::vector<std::pair<qint64, QString>> v;
        for (auto it = now.begin(); it != now.end(); ++it) v.emplace_back(it.value(), it.key());
        std::sort(v.rbegin(), v.rend());
        if (v.size() > kKeep) v.resize(kKeep);
        QSaveFile s(logFile());
        if (s.open(QIODevice::WriteOnly)) {
            s.setPermissions(QFile::ReadOwner | QFile::WriteOwner);
            for (const auto &e : v) s.write(line(e.second, e.first));
            s.commit();
        }
    }
    // Anhängen in einem Stück: Mehrere Fenster kommen sich nicht in die Quere
    QFile f(logFile());
    const bool fresh = !f.exists();
    if (!f.open(QIODevice::WriteOnly | QIODevice::Append | QIODevice::Unbuffered)) return;
    if (fresh) f.setPermissions(QFile::ReadOwner | QFile::WriteOwner);
    f.write(line(path, QDateTime::currentMSecsSinceEpoch()));
    emit instance()->changed();
}

QHash<QString, qint64> Opened::all() {
    QHash<QString, qint64> out = readLog();
    QFile f(dataDir() + "/recently-used.xbel");
    if (!f.open(QIODevice::ReadOnly)) return out;
    for (QXmlStreamReader x(&f); !x.atEnd();) {
        if (x.readNext() != QXmlStreamReader::StartElement || x.name() != QLatin1String("bookmark")) continue;
        const QUrl u = QUrl::fromEncoded(x.attributes().value("href").toUtf8());
        if (!u.isLocalFile()) continue;
        qint64 t = 0;
        for (const char *a : {"modified", "visited"})
            if (const QDateTime d = QDateTime::fromString(x.attributes().value(a).toString(), Qt::ISODateWithMs); d.isValid()) t = std::max(t, d.toMSecsSinceEpoch());
        qint64 &have = out[u.toLocalFile()];
        have = std::max(have, t);
    }
    return out;
}
