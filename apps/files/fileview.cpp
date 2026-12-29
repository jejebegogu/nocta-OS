#include "fileview.h"
#include "fs.h"
#include "i18n.h"
#include "opened.h"
#include <QDateTime>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QJsonDocument>
#include <QJsonObject>
#include <QRegularExpression>
#include <QSaveFile>
#include <QStandardPaths>
#include <algorithm>
#include <sys/stat.h>

static QString storeFile() {
    return QStandardPaths::writableLocation(QStandardPaths::GenericConfigLocation) + "/nocta/files-sort";
}

static QJsonObject readStore() {
    QFile f(storeFile());
    return f.open(QIODevice::ReadOnly) ? QJsonDocument::fromJson(f.readAll()).object() : QJsonObject();
}

static void writeStore(const QJsonObject &all) {
    QDir().mkpath(QFileInfo(storeFile()).path());
    QSaveFile f(storeFile());
    if (!f.open(QIODevice::WriteOnly)) return;
    f.write(QJsonDocument(all).toJson());
    f.commit();
}

// Steht neben den Ordnern in derselben Datei; Pfade beginnen mit „/“
static const QString FoldersFirst = "folders-first", ListView = "list-view";

static bool knownSort(const QString &k) { return k == "added" || k == "opened" || k == "name" || k == "modified" || k == "size" || k == "type"; }

FileView::FileView(QObject *parent) : QSortFilterProxyModel(parent), m_order(QLocale(nocta::localeName().section('.', 0, 0))) {
    m_order.setCaseSensitivity(Qt::CaseInsensitive);
    m_order.setNumericMode(true); // „Bild 2“ vor „Bild 10“
    for (auto s : {&QAbstractItemModel::rowsInserted, &QAbstractItemModel::rowsRemoved}) connect(this, s, this, &FileView::countChanged);
    connect(this, &QAbstractItemModel::modelReset, this, &FileView::countChanged);
    sort(0); // Richtung steckt in lessThan, damit Ordner vorn bleiben können
    const QJsonObject all = readStore();
    m_foldersFirst = all[FoldersFirst].toBool();
    m_list = all[ListView].toBool();
    connect(Opened::instance(), &Opened::changed, this, &FileView::rereadOpened);
}

void FileView::setFiles(QAbstractItemModel *m) {
    if (m == sourceModel()) return;
    if (sourceModel()) sourceModel()->disconnect(this);
    m_arrived.clear();
    if (m) {
        // Vor setSourceModel verbunden, damit das Einsortieren schon die neue Zeit liest
        connect(m, &QAbstractItemModel::rowsInserted, this, [this](const QModelIndex &, int a, int b) { forget(a, b); });
        connect(m, &QAbstractItemModel::dataChanged, this, [this](const QModelIndex &a, const QModelIndex &b) { forget(a.row(), b.row()); });
        connect(m, &QAbstractItemModel::modelReset, this, [this] { m_arrived.clear(); });
    }
    setSourceModel(m);
    readRoles();
    if (m) {
        // Auch was der Filter verbirgt, zählt für total
        connect(m, &QAbstractItemModel::rowsInserted, this, &FileView::countChanged);
        connect(m, &QAbstractItemModel::rowsRemoved, this, &FileView::countChanged);
    }
    invalidate();
    emit filesChanged();
    emit countChanged();
}

void FileView::readRoles() {
    m_roles.clear();
    if (!sourceModel()) return;
    const auto names = sourceModel()->roleNames();
    for (auto it = names.begin(); it != names.end(); ++it) m_roles.insert(it.value(), it.key());
}

QVariant FileView::source(int row, const char *role) const {
    return sourceModel()->index(row, 0).data(m_roles.value(role, -1));
}

QVariant FileView::get(int row, const QString &role) const { return index(row, 0).data(m_roles.value(role.toUtf8(), -1)); }

void FileView::setDir(const QString &d) {
    if (d == m_dir) return;
    m_dir = d;
    m_groups.clear();
    m_arrived.clear();
    m_openedRead = false; // auch GTK-Programme öffnen Dateien
    const QJsonObject all = readStore();
    const QStringList s = all[d].toString().split(' ');
    const bool ok = knownSort(s.first());
    const QString key = ok ? s.first() : QString("added");
    const bool desc = !ok || s.value(1) == "desc", folders = all[FoldersFirst].toBool();
    emit dirChanged();
    if (key == m_key && desc == m_desc && folders == m_foldersFirst) return;
    m_key = key;
    m_desc = desc;
    m_foldersFirst = folders;
    invalidate();
    emit sortChanged();
}

void FileView::sortBy(const QString &key) {
    if (!knownSort(key)) return;
    m_desc = key == m_key ? !m_desc : key == "added" || key == "opened" || key == "modified" || key == "size";
    m_key = key;
    invalidate();
    emit sortChanged();
    if (m_dir.isEmpty()) return;
    QJsonObject all = readStore();
    if (m_key == "added" && m_desc) all.remove(m_dir);
    else all[m_dir] = m_key + (m_desc ? " desc" : " asc");
    writeStore(all);
}

void FileView::setFoldersFirst(bool on) {
    if (on == m_foldersFirst) return;
    m_foldersFirst = on;
    invalidate();
    emit sortChanged();
    QJsonObject all = readStore();
    if (on) all[FoldersFirst] = true;
    else all.remove(FoldersFirst);
    writeStore(all);
}

void FileView::setList(bool on) {
    if (on == m_list) return;
    m_list = on;
    emit listChanged();
    QJsonObject all = readStore();
    if (on) all[ListView] = true;
    else all.remove(ListView);
    writeStore(all);
}

void FileView::rereadOpened() {
    m_openedRead = false;
    if (m_key == "opened") invalidate();
    emit datesChanged();
}

qint64 FileView::openedAt(const QString &path) const {
    if (!m_openedRead) { m_opened = Opened::all(); m_openedRead = true; }
    return m_opened.value(path);
}

// „Heute, 14:05“, „Gestern, 9:30“, „27.12.2026, 9:30“
QString FileView::shortDate(qint64 ms, const QDate &today) {
    if (!ms) return QStringLiteral("–");
    const QDateTime t = QDateTime::fromMSecsSinceEpoch(ms);
    const QLocale l = nocta::german() ? QLocale(QLocale::German) : QLocale();
    const QString clock = t.toString("HH:mm");
    const qint64 days = t.date().daysTo(today);
    if (days == 0) return QString(nocta::tr("Heute, %1")).arg(clock);
    if (days == 1) return QString(nocta::tr("Gestern, %1")).arg(clock);
    return (nocta::german() ? t.toString("dd.MM.yyyy") : l.toString(t.date(), "MMM d, yyyy")) + ", " + clock;
}

QString FileView::dateText(const QString &path, const QDateTime &changed) const {
    const QString k = dateKey();
    return shortDate(k == "opened" ? openedAt(path) : k == "added" ? arrivedAt(path, changed) : changed.toMSecsSinceEpoch(), QDate::currentDate());
}

QString FileView::label(const QString &key) {
    for (const QVariant &v : sorts())
        if (v.toMap()["id"] == key) return v.toMap()["label"].toString();
    return QString();
}

qint64 FileView::arrived(const QString &path) {
    struct stat st; // lstat: Bei Verknüpfungen zählt, wann sie selbst kamen
    return lstat(QFile::encodeName(path).constData(), &st) ? 0 : st.st_ctim.tv_sec * 1000LL + st.st_ctim.tv_nsec / 1000000;
}

qint64 FileView::arrivedAt(const QString &path, const QDateTime &changed) const {
    qint64 &t = m_arrived[path];
    if (!t) t = arrived(path);
    if (!t) t = changed.toMSecsSinceEpoch();
    return t;
}

void FileView::forget(int first, int last) {
    for (int i = first; i <= last; ++i) m_arrived.remove(source(i, "filePath").toString());
}

void FileView::refilter() {
    invalidateFilter();
    emit filterChanged();
    emit countChanged();
}
void FileView::setText(const QString &t) { if (t != m_text) { m_text = t; refilter(); } }
void FileView::setType(const QString &t) { if (t != m_type) { m_type = t; refilter(); } }
void FileView::setAge(const QString &a) { if (a != m_age) { m_age = a; refilter(); } }
void FileView::clearFilter() {
    if (!filtered()) return;
    m_text.clear(); m_type.clear(); m_age.clear();
    refilter();
}

QVariantList FileView::sorts() {
    return {QVariantMap{{"id", "added"}, {"label", nocta::tr("Neu im Ordner")}}, QVariantMap{{"id", "modified"}, {"label", nocta::tr("Geändert")}}, QVariantMap{{"id", "opened"}, {"label", nocta::tr("Geöffnet")}}, QVariantMap{{"id", "name"}, {"label", nocta::tr("Name")}},
            QVariantMap{{"id", "size"}, {"label", nocta::tr("Größe")}}, QVariantMap{{"id", "type"}, {"label", nocta::tr("Dateityp")}}};
}

QVariantList FileView::types() {
    return {QVariantMap{{"id", "folder"}, {"label", nocta::tr("Ordner")}}, QVariantMap{{"id", "image"}, {"label", nocta::tr("Bilder")}},
            QVariantMap{{"id", "video"}, {"label", nocta::tr("Videos")}}, QVariantMap{{"id", "audio"}, {"label", nocta::tr("Musik")}},
            QVariantMap{{"id", "document"}, {"label", nocta::tr("Dokumente")}}, QVariantMap{{"id", "archive"}, {"label", nocta::tr("Archive")}},
            QVariantMap{{"id", "exec"}, {"label", nocta::tr("Programme")}}, QVariantMap{{"id", "other"}, {"label", nocta::tr("Sonstige")}}};
}

QVariantList FileView::ages() {
    return {QVariantMap{{"id", "today"}, {"label", nocta::tr("Heute")}}, QVariantMap{{"id", "week"}, {"label", nocta::tr("Letzte 7 Tage")}},
            QVariantMap{{"id", "month"}, {"label", nocta::tr("Letzte 30 Tage")}}, QVariantMap{{"id", "year"}, {"label", nocta::tr("Letzte 12 Monate")}},
            QVariantMap{{"id", "older"}, {"label", nocta::tr("Älter")}}};
}

QVariantList FileView::endings() const {
    QHash<QString, int> n;
    for (int i = 0; i < total(); ++i)
        if (!source(i, "fileIsDir").toBool()) {
            const QString s = QFileInfo(source(i, "fileName").toString()).suffix().toLower();
            // „.bashrc“ hat keine Endung, und was sehr lang ist, ist meist auch keine
            if (!s.isEmpty() && s.size() <= 10 && !source(i, "fileName").toString().startsWith("." + s)) ++n[s];
        }
    QStringList all = n.keys();
    std::sort(all.begin(), all.end(), [&](const QString &a, const QString &b) { return n[a] != n[b] ? n[a] > n[b] : a < b; });
    QVariantList out;
    for (const QString &s : all.mid(0, 10)) out << QVariantMap{{"id", "." + s}, {"label", QString(".%1 (%2)").arg(s).arg(n[s])}};
    return out;
}

QString FileView::direction(const QString &key, bool desc) {
    if (key == "modified") return desc ? nocta::tr("Zuletzt geändert zuerst") : nocta::tr("Lange unverändert zuerst");
    if (key == "opened") return desc ? nocta::tr("Zuletzt geöffnet zuerst") : nocta::tr("Lange nicht geöffnet zuerst");
    if (key == "added") return desc ? nocta::tr("Neueste zuerst") : nocta::tr("Älteste zuerst");
    if (key == "size") return desc ? nocta::tr("Größte zuerst") : nocta::tr("Kleinste zuerst");
    if (key == "type") return desc ? nocta::tr("Typ Z bis A") : nocta::tr("Typ A bis Z");
    return desc ? nocta::tr("Name Z bis A") : nocta::tr("Name A bis Z");
}

static QString labelOf(const QVariantList &list, const QString &id) {
    for (const QVariant &v : list)
        if (v.toMap()["id"] == id) return v.toMap()["label"].toString();
    return id;
}
QString FileView::typeLabel() const { return labelOf(types(), m_type); }
QString FileView::ageLabel() const { return labelOf(ages(), m_age); }

bool FileView::ageFits(const QString &age, const QDate &day, const QDate &today) {
    if (age.isEmpty()) return true;
    if (age == "today") return day >= today;
    if (age == "week") return day > today.addDays(-7);
    if (age == "month") return day > today.addDays(-30);
    const bool year = day > today.addMonths(-12);
    return age == "older" ? !year : year;
}

QString FileView::group(const QString &path) {
    const QString k = Fs().kind(path);
    return k == "pdf" || k == "text" || k == "code" ? QString("document") : k;
}

bool FileView::filterAcceptsRow(int row, const QModelIndex &) const {
    const QString name = source(row, "fileName").toString();
    if (!m_text.isEmpty()) {
        const bool pattern = m_text.contains('*') || m_text.contains('?');
        if (!pattern && !name.contains(m_text, Qt::CaseInsensitive)) return false;
        if (pattern && !QRegularExpression(QRegularExpression::wildcardToRegularExpression(m_text), QRegularExpression::CaseInsensitiveOption).match(name).hasMatch()) return false;
    }
    const QDateTime changed = source(row, "fileModified").toDateTime();
    if (!m_age.isEmpty() && !ageFits(m_age, QDateTime::fromMSecsSinceEpoch(arrivedAt(source(row, "filePath").toString(), changed)).date(), QDate::currentDate())) return false;
    if (m_type.isEmpty()) return true;
    const bool dir = source(row, "fileIsDir").toBool();
    if (m_type.startsWith('.')) return !dir && name.endsWith(m_type, Qt::CaseInsensitive);
    if (dir || m_type == "folder") return dir && m_type == "folder";
    const QString path = source(row, "filePath").toString();
    QString &g = m_groups[path + '\n' + QString::number(changed.toMSecsSinceEpoch())];
    if (g.isEmpty()) g = group(path);
    return g == m_type;
}

bool FileView::lessThan(const QModelIndex &a, const QModelIndex &b) const {
    const auto get = [this](const QModelIndex &i, const char *role) { return i.data(m_roles.value(role, -1)); };
    const bool dir = get(a, "fileIsDir").toBool();
    if (dir != get(b, "fileIsDir").toBool() && (m_foldersFirst || !byDate())) return dir;
    const QString an = get(a, "fileName").toString(), bn = get(b, "fileName").toString();
    int c = 0;
    if (m_key == "added") {
        const qint64 x = arrivedAt(get(a, "filePath").toString(), get(a, "fileModified").toDateTime());
        const qint64 y = arrivedAt(get(b, "filePath").toString(), get(b, "fileModified").toDateTime());
        c = x < y ? -1 : y < x ? 1 : 0;
    } else if (m_key == "opened") {
        const qint64 x = openedAt(get(a, "filePath").toString()), y = openedAt(get(b, "filePath").toString());
        if (!x != !y) return x; // nie Geöffnetes steht in beiden Richtungen hinten
        c = x < y ? -1 : y < x ? 1 : 0;
    } else if (m_key == "modified") {
        const QDateTime x = get(a, "fileModified").toDateTime(), y = get(b, "fileModified").toDateTime();
        c = x < y ? -1 : y < x ? 1 : 0;
    } else if (!dir && m_key == "size") {
        const qint64 x = get(a, "fileSize").toLongLong(), y = get(b, "fileSize").toLongLong();
        c = x < y ? -1 : y < x ? 1 : 0;
    } else if (!dir && m_key == "type") {
        c = QFileInfo(an).suffix().compare(QFileInfo(bn).suffix(), Qt::CaseInsensitive);
    }
    if (c) return m_desc ? c > 0 : c < 0;
    // Gleichstand und Ordner ohne Größe oder Typ: nach Name
    c = m_order.compare(an, bn);
    if (!c) c = an.compare(bn);
    return m_key == "name" && m_desc ? c > 0 : c < 0;
}
