#include "library.h"
#include "device.h"
#include "i18n.h"
#include "render.h"
#include <QDateTime>
#include <QDir>
#include <QDirIterator>
#include <QFile>
#include <QFileInfo>
#include <QImageReader>
#include <QJSValue>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QPageSize>
#include <QPainter>
#include <QPdfWriter>
#ifndef Q_OS_ANDROID
#include <QProcess>
#endif
#include <QSaveFile>
#include <QStandardPaths>
#include <QThreadPool>
#include <QUrl>

namespace {
const QString kSuffix = QString::fromLatin1(Notebook::kSuffix);
bool isBook(const QString &p) { return p.endsWith(kSuffix) && QFileInfo::exists(p + "/notizbuch.json"); }
QString settingsPath() {
    if (Device::android()) return QStandardPaths::writableLocation(QStandardPaths::AppDataLocation) + "/notizen.json";
    const QString c = qEnvironmentVariable("XDG_CONFIG_HOME", QDir::homePath() + "/.config");
    return c + "/nocta/notizen.json";
}
// Name als Dateiname: Schrägstriche und führende Punkte gehen nicht
QString clean(QString n) {
    n.replace('/', QChar(0x2215)).remove(QChar(0));
    n = n.simplified();
    while (n.startsWith('.')) n.remove(0, 1);
    while (n.toUtf8().size() > 200) n.chop(1);
    return n;
}
QString freeName(const QString &dir, const QString &name, const QString &suffix) {
    QString p = dir + "/" + name + suffix;
    for (int i = 2; QFileInfo::exists(p); i++) p = dir + "/" + name + " " + QString::number(i) + suffix;
    return p;
}
bool copyTree(const QString &from, const QString &to) {
    if (!QDir().mkpath(to)) return false;
    QDirIterator it(from, QDir::Files | QDir::Hidden, QDirIterator::Subdirectories);
    while (it.hasNext()) {
        const QString f = it.next(), t = to + f.mid(from.size());
        if (!QDir().mkpath(QFileInfo(t).path()) || !QFile::copy(f, t)) return false;
    }
    return true;
}
} // namespace

Library::Library(QObject *parent) : QObject(parent) {
    // Android lässt fremde Apps nicht in die eigenen Daten; der gemeinsame Dokumente-Ordner bräuchte Zugriff auf alle Dateien
    const QString docs = QStandardPaths::writableLocation(Device::android() ? QStandardPaths::AppDataLocation : QStandardPaths::DocumentsLocation);
    // Einmal angelegt, bleibt der Ordner, auch wenn die Sprache wechselt
    for (const char *n : {"Notizen", "Notes"})
        if (m_root.isEmpty() && QFileInfo(docs + "/" + n).isDir()) m_root = docs + "/" + n;
    if (m_root.isEmpty()) m_root = docs + "/" + (nocta::german() ? "Notizen" : "Notes");
    QDir().mkpath(m_root);
    if (!Device::android()) return;
    QDir(QStandardPaths::writableLocation(QStandardPaths::CacheLocation) + "/export").removeRecursively();
    connect(Device::instance(), &Device::picked, this, [this](const QString &tag, const QString &path) {
        if (path.isEmpty()) emit failed(nocta::tr("Die Datei lässt sich nicht lesen."));
        else emit picked(tag, {path});
    });
    connect(Device::instance(), &Device::saved, this, [this](bool ok, const QString &name) {
        emit exportDone(ok ? QString() : nocta::tr("Die Datei lässt sich dort nicht speichern."), name);
    });
}

QVariantMap Library::entry(const QString &path) const {
    const QFileInfo f(path);
    if (!isBook(path)) {
        int n = 0;
        n = int(QDir(path).entryList(QDir::Dirs | QDir::NoDotAndDotDot).size());
        return {{"path", path}, {"name", f.fileName()}, {"folder", true}, {"count", n}};
    }
    QFile j(path + "/notizbuch.json");
    QJsonObject o;
    if (j.open(QIODevice::ReadOnly)) o = QJsonDocument::fromJson(j.readAll()).object();
    const QFileInfo prev(path + "/vorschau.png");
    const QDateTime when = QFileInfo(path + "/notizbuch.json").lastModified();
    return {{"path", path}, {"name", title(path)}, {"folder", false}, {"cover", o.value("cover").toString("#2a9d8f")},
            {"pages", o.value("pages").toArray().size()},
            {"infinite", o.value("pages").toArray().first().toObject().value("style").toObject().value("infinite").toBool()},
            {"modified", when},
            {"preview", prev.exists() ? QUrl::fromLocalFile(prev.filePath()).toString() + "?" + QString::number(prev.lastModified().toMSecsSinceEpoch()) : QString()}};
}

QVariantList Library::list(const QString &dir) const {
    Notebook::flush();
    QVariantList folders, books;
    for (const QFileInfo &f : QDir(dir).entryInfoList(QDir::Dirs | QDir::NoDotAndDotDot, QDir::Name | QDir::LocaleAware)) {
        if (isBook(f.filePath())) books << entry(f.filePath());
        else if (!f.fileName().endsWith(kSuffix)) folders << entry(f.filePath());
    }
    std::stable_sort(books.begin(), books.end(), [](const QVariant &a, const QVariant &b) {
        return a.toMap()["modified"].toDateTime() > b.toMap()["modified"].toDateTime();
    });
    return folders + books;
}

QVariantList Library::search(const QString &text) const {
    QVariantList out;
    QStringList todo{m_root};
    while (!todo.isEmpty() && out.size() < 200) {
        const QString d = todo.takeFirst();
        for (const QFileInfo &f : QDir(d).entryInfoList(QDir::Dirs | QDir::NoDotAndDotDot | QDir::NoSymLinks, QDir::Name | QDir::LocaleAware)) {
            const bool book = isBook(f.filePath());
            if ((book ? title(f.filePath()) : f.fileName()).contains(text, Qt::CaseInsensitive)) out << entry(f.filePath());
            if (!book) todo << f.filePath();
        }
    }
    return out;
}

QVariantList Library::folders() const {
    QVariantList out;
    std::function<void(const QString &, int)> walk = [&](const QString &d, int depth) {
        out << QVariantMap{{"path", d}, {"name", depth ? QFileInfo(d).fileName() : nocta::tr("Alle Notizen")}, {"depth", depth}};
        if (depth > 8) return;
        for (const QFileInfo &f : QDir(d).entryInfoList(QDir::Dirs | QDir::NoDotAndDotDot | QDir::NoSymLinks, QDir::Name | QDir::LocaleAware))
            if (!f.fileName().endsWith(kSuffix)) walk(f.filePath(), depth + 1);
    };
    walk(m_root, 0);
    return out;
}

QString Library::title(const QString &path) const {
    QString n = QFileInfo(path).fileName();
    if (n.endsWith(kSuffix)) n.chop(kSuffix.size());
    return n;
}

QString Library::parentDir(const QString &path) const {
    const QString p = QFileInfo(path).path();
    return path == m_root || !p.startsWith(m_root) ? m_root : p;
}

QString Library::createFolder(const QString &dir, const QString &name) {
    const QString n = clean(name);
    if (n.isEmpty()) return nocta::tr("Der Name ist leer.");
    if (QFileInfo::exists(dir + "/" + n)) return nocta::tr("Den Namen gibt es hier schon.");
    if (!QDir(dir).mkdir(n)) return nocta::tr("Der Ordner lässt sich nicht anlegen.");
    emit changed();
    return {};
}

QVariantMap Library::createNotebook(const QString &dir, const QString &name, const QVariantMap &style, const QString &cover) {
    QString n = clean(name);
    if (n.isEmpty()) n = nocta::tr("Notizbuch");
    const QString path = freeName(dir, n, kSuffix);
    QString error;
    const auto book = Notebook::create(path, PageStyle::fromJson(QJsonObject::fromVariantMap(style)), QColor(cover).rgb(), &error);
    emit changed();
    return {{"path", book ? path : QString()}, {"error", error}};
}

QString Library::rename(const QString &path, const QString &name) {
    const QString n = clean(name);
    if (n.isEmpty()) return nocta::tr("Der Name ist leer.");
    const QString to = QFileInfo(path).path() + "/" + n + (path.endsWith(kSuffix) ? kSuffix : QString());
    if (to == path) return {};
    if (QFileInfo::exists(to)) return nocta::tr("Den Namen gibt es hier schon.");
    Notebook::flush();
    if (!QDir().rename(path, to)) return nocta::tr("Umbenennen hat nicht geklappt.");
    emit changed();
    return {};
}

QString Library::move(const QString &path, const QString &toDir) {
    if (QFileInfo(path).path() == toDir) return {};
    if ((toDir + "/").startsWith(path + "/")) return nocta::tr("Ein Ordner passt nicht in sich selbst.");
    const QString to = toDir + "/" + QFileInfo(path).fileName();
    if (QFileInfo::exists(to)) return nocta::tr("Den Namen gibt es dort schon.");
    Notebook::flush();
    if (!QDir().rename(path, to)) return nocta::tr("Verschieben hat nicht geklappt.");
    emit changed();
    return {};
}

QString Library::duplicate(const QString &path) {
    Notebook::flush();
    const QString suffix = path.endsWith(kSuffix) ? kSuffix : QString();
    const QString to = freeName(QFileInfo(path).path(), title(path) + nocta::tr(" (Kopie)"), suffix);
    const bool ok = copyTree(path, to);
    emit changed();
    return ok ? QString() : nocta::tr("Kopieren hat nicht geklappt.");
}

QString Library::trash(const QString &path) {
    if (path == m_root) return {};
    Notebook::flush();
    // Android hat für App-Daten keinen Papierkorb; die Oberfläche fragt dort vorher nach
    if (Device::android() ? !QDir(path).removeRecursively() : !QFile::moveToTrash(path)) return nocta::tr("Der Papierkorb nimmt das nicht an.");
    emit changed();
    return {};
}

void Library::savePreview(const QString &path) {
    const auto book = Notebook::open(path);
    if (!book) return;
    const PageSnap s = book->snap(0);
    QThreadPool::globalInstance()->start([this, s, path] {
        const QRectF r = render::contentRect(s);
        const QImage img = render::image(s, r, 420 / r.width());
        QSaveFile f(path + "/vorschau.png");
        if (f.open(QIODevice::WriteOnly) && img.save(&f, "PNG")) f.commit();
        QMetaObject::invokeMethod(this, [this] { emit changed(); }, Qt::QueuedConnection);
    });
}

QVariantMap Library::fileInfo(const QString &path) const {
    const bool pdf = QFileInfo(path).suffix().toLower() == "pdf";
    return {{"pdf", pdf}, {"pages", pdf ? render::pdfPages(path) : 1}, {"name", QFileInfo(path).completeBaseName()}};
}

QVariant Library::loadSettings() const {
    QFile f(settingsPath());
    if (!f.open(QIODevice::ReadOnly)) return QVariantMap();
    return QJsonDocument::fromJson(f.readAll()).toVariant();
}

void Library::saveSettings(const QVariant &value) {
    // Aus QML kommt ein JavaScript-Objekt, das QJson so nicht kennt
    const QVariant v = value.userType() == qMetaTypeId<QJSValue>() ? value.value<QJSValue>().toVariant() : value;
    QDir().mkpath(QFileInfo(settingsPath()).path());
    QSaveFile f(settingsPath());
    if (f.open(QIODevice::WriteOnly)) {
        f.write(QJsonDocument::fromVariant(v).toJson());
        f.commit();
    }
}

void Library::pick(const QString &tag, const QString &mode, const QString &title, const QStringList &globs, const QString &name) {
#ifdef Q_OS_ANDROID
    // Speichern: erst hier schreiben, dann fragt Android nach dem Ort (exportNotebook)
    if (mode == "open") return Device::instance()->open(tag, globs);
    QDir out(QStandardPaths::writableLocation(QStandardPaths::CacheLocation) + "/export");
    out.removeRecursively();
    out.mkpath(".");
    emit picked(tag, {out.filePath(clean(name))});
#else
    QJsonObject o{{"mode", mode}, {"title", title}, {"name", name}, {"multiple", false}};
    if (!globs.isEmpty()) o["filters"] = QJsonArray{QJsonObject{{"name", title}, {"globs", QJsonArray::fromStringList(globs)}}};
    o["folder"] = QStandardPaths::writableLocation(QStandardPaths::DocumentsLocation);
    auto *p = new QProcess(this);
    p->setProcessChannelMode(QProcess::ForwardedErrorChannel);
    connect(p, &QProcess::finished, this, [this, p, tag](int code) {
        QStringList paths;
        if (code == 0)
            for (const auto &v : QJsonDocument::fromJson(p->readAllStandardOutput()).object().value("paths").toArray()) paths << v.toString();
        p->deleteLater();
        if (!paths.isEmpty()) emit picked(tag, paths);
    });
    connect(p, &QProcess::errorOccurred, this, [p](QProcess::ProcessError e) { if (e == QProcess::FailedToStart) p->deleteLater(); });
    p->start(qEnvironmentVariable("NOCTA_FILES", "nocta-files"), {"--pick", QString::fromUtf8(QJsonDocument(o).toJson(QJsonDocument::Compact))});
#endif
}

bool Library::writeExport(const QString &path, const QString &format, const QString &target, int from, int to,
                          const std::function<bool(double)> &progress, QString *error) {
    // Eigene Fassung von der Platte: die Schreibfläche arbeitet derweil weiter
    const auto book = Notebook::open(path, error);
    if (!book) return false;
    from = qBound(0, from, int(book->pages.size()) - 1);
    to = qBound(from, to, int(book->pages.size()) - 1);
    const int count = to - from + 1;
    const QString name = QFileInfo(path).fileName().chopped(int(kSuffix.size()));
    if (format == "pdf") {
        QSaveFile f(target);
        if (!f.open(QIODevice::WriteOnly)) { *error = f.errorString(); return false; }
        QPdfWriter w(&f);
        w.setResolution(600);
        w.setTitle(name);
        w.setCreator("Nocta");
        QPainter p;
        for (int i = from; i <= to; i++) {
            PageSnap s = book->snap(i);
            s.style.texture = false; // Papierkörnung würde jede Seite um Megabytes aufblähen
            const QRectF r = render::fullRect(s); // ragt etwas über den Rand, wird diese Seite größer
            w.setPageSize(QPageSize(r.size(), QPageSize::Millimeter, QString(), QPageSize::ExactMatch));
            w.setPageMargins(QMarginsF());
            if (i == from ? !p.begin(&w) : !w.newPage()) { *error = nocta::tr("Das PDF lässt sich nicht schreiben."); return false; }
            p.save();
            p.scale(600 / 25.4, 600 / 25.4);
            p.translate(-r.topLeft());
            p.setClipRect(r);
            render::sheet(p, s, 220 / 25.4, true);
            p.restore();
            book->pages[i]->items.clear();
            book->pages[i]->loaded = false;
            if (!progress(double(i - from + 1) / count)) { p.end(); return false; }
        }
        p.end();
        if (!f.commit()) { *error = f.errorString(); return false; }
        return true;
    }
    for (int i = from; i <= to; i++) {
        const PageSnap s = book->snap(i);
        const QRectF r = render::fullRect(s);
        const double scale = qMin(200 / 25.4, 12000 / qMax(r.width(), r.height()));
        QImage img(qMax(1, qRound(r.width() * scale)), qMax(1, qRound(r.height() * scale)), QImage::Format_RGB32);
        img.fill(Qt::white);
        QPainter p(&img);
        p.scale(scale, scale);
        p.translate(-r.topLeft());
        render::sheet(p, s, scale);
        p.end();
        // Eine Seite: genau die gewählte Datei. Mehrere: „Name 1.png“ … daneben, nichts überschreiben
        QString file = target;
        if (count > 1) {
            const QFileInfo t(target);
            const QString n = QString::number(i + 1).rightJustified(int(QString::number(book->pages.size()).size()), '0');
            file = freeName(t.path(), t.completeBaseName() + " " + n, ".png");
        }
        QSaveFile f(file);
        if (!f.open(QIODevice::WriteOnly) || !img.save(&f, "PNG") || !f.commit()) { *error = f.errorString(); return false; }
        book->pages[i]->items.clear();
        book->pages[i]->loaded = false;
        if (!progress(double(i - from + 1) / count)) return false;
    }
    return true;
}

void Library::exportNotebook(const QString &path, const QString &format, const QString &target, int from, int to) {
    if (m_progress >= 0) return;
    m_cancel = false;
    m_progress = 0;
    emit exportChanged();
    QThreadPool::globalInstance()->start([=, this] {
        QString error;
        writeExport(path, format, target, from, to, [this](double p) {
            QMetaObject::invokeMethod(this, [this, p] { m_progress = p; emit exportChanged(); }, Qt::QueuedConnection);
            return !m_cancel;
        }, &error);
        QMetaObject::invokeMethod(this, [=, this] {
            const bool stopped = m_cancel;
            m_progress = -1;
            emit exportChanged();
#ifdef Q_OS_ANDROID
            if (!stopped && error.isEmpty()) {
                QStringList files;
                for (const QFileInfo &f : QFileInfo(target).dir().entryInfoList(QDir::Files, QDir::Name)) files << f.filePath();
                return Device::instance()->save(files, format == "pdf" ? "application/pdf" : "image/png");
            }
#endif
            if (!stopped) emit exportDone(error, target);
        }, Qt::QueuedConnection);
    });
}
