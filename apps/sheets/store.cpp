#include "store.h"
#include "glass.h"
#include "pdf.h"
#include <QBuffer>
#include <QClipboard>
#include <QDateTime>
#include <QDesktopServices>
#include <QDir>
#include <QFileInfo>
#include <QGuiApplication>
#include <QImageReader>
#include <QImageWriter>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QMimeData>
#include <QMouseEvent>
#include <QProcess>
#include <QQuickWindow>
#include <QRandomGenerator>
#include <QRegularExpression>
#include <QSaveFile>
#include <QStandardPaths>

static bool okId(const QString &id) {
    static const QRegularExpression re("\\A\\w{1,80}\\z");
    return re.match(id).hasMatch();
}

Store::Store(QObject *parent) : QObject(parent) {
    m_dir = QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation) + "/nocta/sheets";
    m_images = m_dir + "/bilder";
    QDir().mkpath(m_images);
    QDir().mkpath(m_dir + "/alt");
    QFile::setPermissions(m_dir, QFile::ReadOwner | QFile::WriteOwner | QFile::ExeOwner);
}

QStringList Store::load() {
    QStringList out;
    for (const QFileInfo &i : QDir(m_dir).entryInfoList({"*.json"}, QDir::Files)) {
        QFile f(i.filePath());
        if (f.open(QIODevice::ReadOnly)) out << QString::fromUtf8(f.readAll());
    }
    return out;
}

QString Store::save(const QString &id, const QString &json) {
    if (!okId(id)) return "bad id";
    const QString path = m_dir + "/" + id + ".json", day = m_dir + "/alt/" + id + "-" + QDate::currentDate().toString("yyyyMMdd") + ".json";
    if (QFile::exists(path) && !QFile::exists(day)) { // der erste Stand jedes Tages bleibt, die letzten 14
        QFile::copy(path, day);
        const QStringList old = QDir(m_dir + "/alt").entryList({id + "-????????.json"}, QDir::Files, QDir::Name);
        for (int i = 0; i < old.size() - 14; ++i) QFile::remove(m_dir + "/alt/" + old[i]);
    }
    QSaveFile f(path);
    if (!f.open(QIODevice::WriteOnly) || f.write(json.toUtf8()) < 0 || !f.commit()) return f.errorString();
    return {};
}

void Store::keepOld(const QString &id) {
    if (okId(id)) QFile::copy(m_dir + "/" + id + ".json", m_dir + "/alt/" + id + "-" + QDateTime::currentDateTime().toString("yyyyMMdd-HHmmss") + ".json");
}

void Store::remove(const QString &id) {
    if (!okId(id)) return;
    keepOld(id);
    QFile::remove(m_dir + "/" + id + ".json");
}

// ---- Bilder ----
static QString extOf(const QByteArray &mime) {
    const QByteArray t = mime.mid(6);
    return t == "jpeg" ? "jpg" : t == "svg+xml" ? "svg" : QString::fromLatin1(t).remove(QRegularExpression("[^a-z0-9]"));
}

void Store::putImage(const QString &id, const QString &data) {
    static const QRegularExpression re("\\Adata:(image/[\\w+.-]+);base64,");
    const auto m = re.match(data);
    if (!okId(id) || !m.hasMatch()) return;
    const QByteArray raw = QByteArray::fromBase64(QStringView(data).mid(m.capturedLength()).toLatin1());
    const QString old = imageUrl(id);
    if (!old.isEmpty()) QFile::remove(QUrl(old).toLocalFile());
    m_known.remove(id);
    QSaveFile f(m_images + "/" + id + "." + extOf(m.captured(1).toLatin1()));
    if (f.open(QIODevice::WriteOnly)) { f.write(raw); f.commit(); }
}

QString Store::imageUrl(const QString &id) const {
    if (!okId(id)) return {};
    auto it = m_known.constFind(id);
    if (it == m_known.cend()) {
        const QStringList l = QDir(m_images).entryList({id + ".*"}, QDir::Files);
        if (l.isEmpty()) return {};
        it = m_known.insert(id, m_images + "/" + l.first());
    }
    return QUrl::fromLocalFile(*it).toString();
}

QString Store::imageData(const QString &id) const {
    QFile f(QUrl(imageUrl(id)).toLocalFile());
    if (!f.open(QIODevice::ReadOnly)) return {};
    const QString ext = QFileInfo(f).suffix();
    return "data:image/" + (ext == "jpg" ? QString("jpeg") : ext == "svg" ? QString("svg+xml") : ext) + ";base64," + QString::fromLatin1(f.readAll().toBase64());
}

QImage Store::soft(const QString &id) const { return imageUrl(id).isEmpty() ? QImage() : GlassBack::soft(QImage(QUrl(imageUrl(id)).toLocalFile())); }
QSize Store::imageSize(const QString &id) const { return QImageReader(QUrl(imageUrl(id)).toLocalFile()).size(); }

QString Store::store(const QImage &img, int max) {
    if (img.isNull()) return {};
    const QImage s = qMax(img.width(), img.height()) > max ? img.scaled(max, max, Qt::KeepAspectRatio, Qt::SmoothTransformation) : img;
    const bool webp = QImageWriter::supportedImageFormats().contains("webp");
    const QString ext = webp ? "webp" : s.hasAlphaChannel() ? "png" : "jpg";
    const QString id = QString::number(QRandomGenerator::global()->generate64(), 36) + QString::number(QDateTime::currentMSecsSinceEpoch(), 36);
    return s.save(m_images + "/" + id + "." + ext, nullptr, ext == "png" ? -1 : 88) ? id : QString();
}

QString Store::addImage(const QUrl &file, int max) {
    QImageReader r(file.isLocalFile() ? file.toLocalFile() : file.toString());
    r.setAutoTransform(true); // Handyfotos liegen sonst auf der Seite
    return store(r.read(), max);
}

bool Store::clipboardHasImage() const { const auto *m = QGuiApplication::clipboard()->mimeData(); return m && m->hasImage(); }
QString Store::pasteImage(int max) { return store(QGuiApplication::clipboard()->image(), max); }
bool Store::clipboardHasText() const { const auto *m = QGuiApplication::clipboard()->mimeData(); return m && m->hasText(); }
void Store::copy(const QString &t) { QGuiApplication::clipboard()->setText(t); }

// ---- Export, Import ----
QString Store::read(const QString &path) const {
    QFile f(path);
    return f.open(QIODevice::ReadOnly) ? QString::fromUtf8(f.readAll()) : QString();
}

static QString downloads() {
    const QString d = QStandardPaths::writableLocation(QStandardPaths::DownloadLocation);
    return d.isEmpty() ? QDir::homePath() + "/Downloads" : d;
}

static QString cleanName(const QString &name) {
    static const QRegularExpression bad("[^\\p{L}\\p{N} _-]", QRegularExpression::UseUnicodePropertiesOption);
    const QString n = QString(name).remove(bad).trimmed().left(80);
    return n.isEmpty() ? "Character" : n;
}
static QString freeName(const QString &base, const QString &ext) { // „Name.dnd“, sonst „Name (2).dnd“
    QString out = base + "." + ext;
    for (int n = 2; QFile::exists(out); ++n) out = base + " (" + QString::number(n) + ")." + ext;
    return out;
}
QString Store::target(const QString &name, const QString &ext) const {
    QDir().mkpath(downloads());
    return freeName(downloads() + "/" + cleanName(name), ext);
}

void Store::place(const QString &name, const QString &ext) {
    if (m_placing) return; // das Fenster ist schon offen
    m_placing = true;
    QFile last(m_dir + "/ordner"); // zuletzt gewählter Ordner
    QString dir = last.open(QIODevice::ReadOnly) ? QString::fromUtf8(last.readAll()) : QString();
    if (dir.isEmpty() || !QFileInfo(dir).isDir()) dir = downloads();
    const QString what = ext == "pdf" ? "PDF" : ext == "md" ? "Note" : "Campaign";
    const QJsonObject o{{"mode", "save"}, {"title", ext == "pdf" ? "Export PDF" : ext == "md" ? "Save note" : "Export .dnd"}, {"folder", dir}, {"name", cleanName(name) + "." + ext},
        {"filters", QJsonArray{QJsonObject{{"name", what}, {"globs", QJsonArray{"*." + ext}}}}}};
    auto *p = new QProcess(this);
    connect(p, &QProcess::finished, this, [this, p, ext](int code) {
        p->deleteLater();
        m_placing = false;
        const auto paths = QJsonDocument::fromJson(p->readAllStandardOutput()).object().value("paths").toArray();
        QString path = code || paths.isEmpty() ? QString() : paths.first().toString();
        if (!path.isEmpty()) {
            QSaveFile f(m_dir + "/ordner");
            if (f.open(QIODevice::WriteOnly)) { f.write(QFileInfo(path).absolutePath().toUtf8()); f.commit(); }
            // Endung ergänzen; nach dem Ersetzen einer solchen Datei hat dann niemand gefragt, also nie überschreiben
            if (QFileInfo(path).suffix().toLower() != ext) path = freeName(path, ext);
        }
        emit placed(path);
    });
    connect(p, &QProcess::errorOccurred, this, [this, p, name, ext](QProcess::ProcessError e) {
        if (e != QProcess::FailedToStart) return;
        p->deleteLater();
        m_placing = false;
        emit placed(target(name, ext)); // ohne nocta-files wie bisher nach Downloads
    });
    p->start(qEnvironmentVariable("NOCTA_FILES", "nocta-files"), {"--pick", QString::fromUtf8(QJsonDocument(o).toJson(QJsonDocument::Compact))});
}

static QVariantMap said(const QString &path) { return {{"file", QFileInfo(path).dir().dirName() + "/" + QFileInfo(path).fileName()}, {"path", path}}; }

QVariantMap Store::write(const QString &path, const QString &text) {
    QSaveFile f(path);
    if (!f.open(QIODevice::WriteOnly) || f.write(text.toUtf8()) < 0 || !f.commit()) return {{"error", f.errorString()}};
    return said(path);
}

QVariantMap Store::pdf(const QVariantMap &doc, const QString &path) {
    QString note;
    const QString why = writePdf(doc, path, &note);
    if (!why.isEmpty()) return {{"error", why}};
    if (!qEnvironmentVariableIsSet("NOCTA_SHEETS_TEST")) QDesktopServices::openUrl(QUrl::fromLocalFile(path));
    QVariantMap r = said(path);
    if (!note.isEmpty()) r.insert("note", note);
    return r;
}

void Store::showFolder(const QString &path) { QDesktopServices::openUrl(QUrl::fromLocalFile(QFileInfo(path).absolutePath())); }
void Store::openUrl(const QString &u) {
    const QUrl url(u);
    if (url.scheme() == "http" || url.scheme() == "https") QDesktopServices::openUrl(url);
}

QVariantList Store::found() const {
    QVariantList out;
    for (const QFileInfo &i : QDir(downloads()).entryInfoList({"*.dnd"}, QDir::Files, QDir::Time).mid(0, 6))
        out << QVariantMap{{"name", i.completeBaseName()}, {"path", i.filePath()}, {"when", i.lastModified()}};
    return out;
}

void Store::pick(const QString &tag, const QString &title, const QStringList &globs) {
    const QJsonObject o{{"mode", "open"}, {"title", title}, {"folder", tag == "dnd" ? downloads() : QStandardPaths::writableLocation(QStandardPaths::PicturesLocation)},
        {"filters", QJsonArray{QJsonObject{{"name", title}, {"globs", QJsonArray::fromStringList(globs)}}}}};
    auto *p = new QProcess(this);
    connect(p, &QProcess::finished, this, [this, p, tag](int code) {
        p->deleteLater();
        const auto paths = QJsonDocument::fromJson(p->readAllStandardOutput()).object().value("paths").toArray();
        if (!code && !paths.isEmpty()) emit picked(tag, paths.first().toString());
    });
    connect(p, &QProcess::errorOccurred, this, [this, p](QProcess::ProcessError e) {
        if (e == QProcess::FailedToStart) { p->deleteLater(); emit pickFailed("nocta-files is missing"); }
    });
    p->start(qEnvironmentVariable("NOCTA_FILES", "nocta-files"), {"--pick", QString::fromUtf8(QJsonDocument(o).toJson(QJsonDocument::Compact))});
}

Watch::Watch(QObject *parent) : QObject(parent) { qApp->installEventFilter(this); }
bool Watch::eventFilter(QObject *o, QEvent *e) {
    if (!qobject_cast<QQuickWindow *>(o)) return false;
    switch (e->type()) {
    case QEvent::TouchBegin: setTouch(true); break;
    case QEvent::MouseMove:
    case QEvent::MouseButtonPress: {
        auto *m = static_cast<QMouseEvent *>(e);
        if (m->source() != Qt::MouseEventNotSynthesized || m->device()->type() == QInputDevice::DeviceType::TouchScreen) break;
        setTouch(false);
        if (e->type() == QEvent::MouseButtonPress) emit press(m->position().x(), m->position().y());
        break;
    }
    case QEvent::Wheel: { const auto p = static_cast<QWheelEvent *>(e)->position(); emit wheel(p.x(), p.y()); break; }
    case QEvent::KeyPress: { // vor den Textfeldern: Die haben sonst ihr eigenes Rückgängig
        auto *k = static_cast<QKeyEvent *>(e);
        if (m_keys && k->key() == Qt::Key_F3) { emit find(k->modifiers() & Qt::ShiftModifier ? -1 : 1); return true; }
        if (!m_keys || !(k->modifiers() & Qt::ControlModifier)) break;
        const bool shift = k->modifiers() & Qt::ShiftModifier;
        if (k->key() == Qt::Key_Z) emit undo(shift);
        else if (k->key() == Qt::Key_Y) emit undo(true);
        else if (k->key() == Qt::Key_S) emit saveNow();
        else if (k->key() == Qt::Key_F) emit find(0);
        else if (k->key() == Qt::Key_G) emit find(shift ? -1 : 1);
        else break;
        return true;
    }
    default: break;
    }
    if (e->type() == QEvent::TouchBegin) { const auto p = static_cast<QTouchEvent *>(e)->points().value(0).position(); emit press(p.x(), p.y()); }
    return false;
}
