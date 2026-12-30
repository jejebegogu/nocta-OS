#include "model.h"
#include "i18n.h"
#include <QBuffer>
#include <QCborArray>
#include <QCborMap>
#include <QCborValue>
#include <QCryptographicHash>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QJsonArray>
#include <QJsonDocument>
#include <QMutex>
#include <QSaveFile>
#include <QThreadPool>
#include <QUuid>
#include <cmath>
#include <cstring>

// ---- Elemente ----

QPolygonF Element::corners() const {
    QTransform t;
    t.translate(center.x(), center.y());
    t.rotate(angle);
    const double w = size.width() / 2, h = size.height() / 2;
    return t.map(QPolygonF({{-w, -h}, {w, -h}, {w, h}, {-w, h}}));
}

QRectF Element::bounds() const {
    std::call_once(m_boundsOnce, [this] { m_bounds = kind == Stroke ? ink::bounds(pts) : corners().boundingRect(); });
    return m_bounds;
}

const QPainterPath &Element::path() const {
    std::call_once(m_once, [this] { m_path = ink::outline(pts); });
    return m_path;
}

ElementPtr makeStroke(ink::Pen pen, QRgb color, const ink::Points &pts) {
    auto e = std::make_shared<Element>();
    e->pen = pen;
    e->color = color;
    e->pts = pts;
    return e;
}

ElementPtr makeImage(const QString &asset, int pdfPage, QPointF center, QSizeF size, double angle, QRectF crop) {
    auto e = std::make_shared<Element>();
    e->kind = Element::Image;
    e->asset = asset;
    e->pdfPage = pdfPage;
    e->center = center;
    e->size = size;
    e->angle = angle;
    e->crop = crop;
    return e;
}

ElementPtr makeDice(const QString &line, const QVector<int> &rolls, QRgb color, QPointF center, QSizeF size, double angle) {
    auto e = std::make_shared<Element>();
    e->kind = Element::Image;
    e->dice = line;
    e->rolls = rolls;
    e->color = color;
    e->center = center;
    e->size = size;
    e->angle = angle;
    return e;
}

ElementPtr makeText(const TextStyle &text, QRgb color, QPointF center, QSizeF size, double angle) {
    auto e = std::make_shared<Element>();
    e->kind = Element::Text;
    e->text = text;
    e->color = color;
    e->center = center;
    e->size = size;
    e->angle = angle;
    return e;
}

ElementPtr transformed(const Element &e, const QTransform &t) {
    const double k = std::sqrt(std::abs(t.determinant()));
    if (!e.dice.isEmpty()) return makeDice(e.dice, e.rolls, e.color, t.map(e.center), e.size * k, e.angle + std::atan2(t.m12(), t.m11()) * 180 / M_PI);
    if (e.kind == Element::Image)
        return makeImage(e.asset, e.pdfPage, t.map(e.center), e.size * k, e.angle + std::atan2(t.m12(), t.m11()) * 180 / M_PI, e.crop);
    if (e.kind == Element::Text) {
        TextStyle s = e.text;
        s.size *= k;
        s.pitch *= k;
        return makeText(s, e.color, t.map(e.center), e.size * k, e.angle + std::atan2(t.m12(), t.m11()) * 180 / M_PI);
    }
    ink::Points pts = e.pts;
    for (ink::Point &p : pts) {
        const QPointF q = t.map(p.pos());
        p = {float(q.x()), float(q.y()), float(p.r * k)};
    }
    return makeStroke(e.pen, e.color, pts);
}

ElementPtr recolored(const Element &e, QRgb color) {
    if (!e.dice.isEmpty()) return makeDice(e.dice, e.rolls, color, e.center, e.size, e.angle);
    if (e.kind == Element::Image) return makeImage(e.asset, e.pdfPage, e.center, e.size, e.angle, e.crop);
    if (e.kind == Element::Text) return makeText(e.text, color, e.center, e.size, e.angle);
    return makeStroke(e.pen, color, e.pts);
}

// ---- Papier ----

bool PageStyle::dark() const { return qGray(paper) < 110; }

QJsonObject PageStyle::toJson() const {
    QJsonObject o{{"kind", kind}, {"spacing", spacing}, {"paper", QColor(paper).name()}, {"w", size.width()}, {"h", size.height()}};
    if (texture) { o["texture"] = true; o["textureStrength"] = textureStrength; if (fabric) o["fabric"] = true; }
    if (margin) o["margin"] = true;
    if (line) o["line"] = QColor(line).name();
    if (infinite) o["infinite"] = true;
    return o;
}

PageStyle PageStyle::fromJson(const QJsonObject &o) {
    PageStyle s;
    s.kind = o.value("kind").toString(s.kind);
    s.spacing = qBound(1.0, o.value("spacing").toDouble(s.spacing), 100.0);
    const QColor p(o.value("paper").toString("#ffffff")), l(o.value("line").toString());
    if (p.isValid()) s.paper = p.rgb();
    if (l.isValid()) s.line = l.rgb();
    s.texture = o.value("texture").toBool();
    s.fabric = o.value("fabric").toBool();
    s.textureStrength = qBound(0.0, o.value("textureStrength").toDouble(0.5), 1.0);
    s.margin = o.value("margin").toBool();
    s.infinite = o.value("infinite").toBool();
    s.size = QSizeF(qBound(20.0, o.value("w").toDouble(210), 5000.0), qBound(20.0, o.value("h").toDouble(297), 5000.0));
    return s;
}

// ---- Schreiben im Hintergrund ----

namespace {
QThreadPool &writer() { // ein Thread: Reihenfolge bleibt, Tinte wartet nie auf die Platte
    static QThreadPool pool;
    static const bool once = [] { pool.setMaxThreadCount(1); pool.setExpiryTimeout(-1); return true; }();
    Q_UNUSED(once);
    return pool;
}
QMutex errorLock;
QString writeError;

bool writeFile(const QString &path, const QByteArray &data) {
    QSaveFile f(path);
    const bool ok = f.open(QIODevice::WriteOnly) && f.write(data) == data.size() && f.commit();
    if (!ok) {
        QMutexLocker l(&errorLock);
        writeError = path + ": " + f.errorString();
    }
    return ok;
}
QByteArray readFile(const QString &path) {
    QFile f(path);
    return f.open(QIODevice::ReadOnly) ? f.readAll() : QByteArray();
}
} // namespace

QByteArray Notebook::encode(const Elements &items) {
    QCborArray list;
    for (const ElementPtr &e : items) {
        QCborMap m;
        if (e->kind == Element::Stroke) {
            static_assert(sizeof(ink::Point) == 12, "Punkte liegen als drei float in der Datei");
            m[QStringLiteral("s")] = int(e->pen);
            m[QStringLiteral("c")] = qint64(e->color);
            m[QStringLiteral("p")] = QByteArray(reinterpret_cast<const char *>(e->pts.constData()), e->pts.size() * int(sizeof(ink::Point)));
        } else if (e->kind == Element::Text) {
            const TextStyle &t = e->text;
            m[QStringLiteral("t")] = t.text;
            m[QStringLiteral("f")] = t.family;
            m[QStringLiteral("c")] = qint64(e->color);
            m[QStringLiteral("h")] = QCborArray{t.size, t.pitch};
            m[QStringLiteral("o")] = (t.bold ? 1 : 0) | (t.italic ? 2 : 0) | (t.aligned ? 4 : 0) | (t.frame ? 8 : 0);
            if (t.fill) m[QStringLiteral("b")] = qint64(t.fill);
            m[QStringLiteral("g")] = QCborArray{e->center.x(), e->center.y(), e->size.width(), e->size.height(), e->angle};
        } else if (!e->dice.isEmpty()) {
            QCborArray rolls;
            for (int r : e->rolls) rolls.append(r);
            m[QStringLiteral("d")] = e->dice;
            m[QStringLiteral("r")] = rolls;
            m[QStringLiteral("c")] = qint64(e->color);
            m[QStringLiteral("g")] = QCborArray{e->center.x(), e->center.y(), e->size.width(), e->size.height(), e->angle};
        } else {
            m[QStringLiteral("a")] = e->asset;
            if (e->pdfPage >= 0) m[QStringLiteral("n")] = e->pdfPage;
            m[QStringLiteral("g")] = QCborArray{e->center.x(), e->center.y(), e->size.width(), e->size.height(), e->angle};
            if (e->crop != QRectF(0, 0, 1, 1)) m[QStringLiteral("k")] = QCborArray{e->crop.x(), e->crop.y(), e->crop.width(), e->crop.height()};
        }
        list.append(m);
    }
    QCborMap top;
    top[QStringLiteral("v")] = 1;
    top[QStringLiteral("items")] = list;
    return QCborValue(top).toCbor();
}

bool Notebook::decode(const QByteArray &data, Elements *out) {
    QCborParserError err;
    const QCborValue v = QCborValue::fromCbor(data, &err);
    if (err.error != QCborError::NoError || !v.isMap()) return false;
    for (const QCborValue &x : v.toMap().value(QStringLiteral("items")).toArray()) {
        const QCborMap m = x.toMap();
        if (m.contains(QStringLiteral("p"))) {
            const QByteArray raw = m.value(QStringLiteral("p")).toByteArray();
            ink::Points pts(raw.size() / int(sizeof(ink::Point)));
            if (pts.isEmpty()) continue;
            std::memcpy(pts.data(), raw.constData(), size_t(pts.size()) * sizeof(ink::Point));
            const int pen = int(m.value(QStringLiteral("s")).toInteger());
            out->append(makeStroke(ink::Pen(qBound(0, pen, 4)), QRgb(m.value(QStringLiteral("c")).toInteger()), pts));
        } else if (m.contains(QStringLiteral("t"))) {
            const QCborArray g = m.value(QStringLiteral("g")).toArray(), h = m.value(QStringLiteral("h")).toArray();
            const int o = int(m.value(QStringLiteral("o")).toInteger());
            TextStyle t;
            t.text = m.value(QStringLiteral("t")).toString();
            t.family = m.value(QStringLiteral("f")).toString();
            t.size = qBound(0.5, h[0].toDouble(4.94), 500.0);
            t.pitch = qMax(0.0, h[1].toDouble());
            t.bold = o & 1;
            t.italic = o & 2;
            t.aligned = o & 4;
            t.frame = o & 8;
            t.fill = QRgb(m.value(QStringLiteral("b")).toInteger());
            out->append(makeText(t, QRgb(m.value(QStringLiteral("c")).toInteger()), {g[0].toDouble(), g[1].toDouble()},
                                 {qMax(1.0, g[2].toDouble()), qMax(1.0, g[3].toDouble())}, g[4].toDouble()));
        } else if (m.contains(QStringLiteral("d"))) {
            const QCborArray g = m.value(QStringLiteral("g")).toArray();
            QVector<int> rolls;
            for (const QCborValue &r : m.value(QStringLiteral("r")).toArray()) rolls << int(r.toInteger());
            out->append(makeDice(m.value(QStringLiteral("d")).toString(), rolls, QRgb(m.value(QStringLiteral("c")).toInteger()), {g[0].toDouble(), g[1].toDouble()},
                                 {qMax(1.0, g[2].toDouble()), qMax(1.0, g[3].toDouble())}, g[4].toDouble()));
        } else if (m.contains(QStringLiteral("a"))) {
            const QCborArray g = m.value(QStringLiteral("g")).toArray(), k = m.value(QStringLiteral("k")).toArray();
            QRectF crop(0, 0, 1, 1);
            if (k.size() == 4) crop = QRectF(k[0].toDouble(), k[1].toDouble(), k[2].toDouble(), k[3].toDouble());
            out->append(makeImage(m.value(QStringLiteral("a")).toString(), int(m.value(QStringLiteral("n")).toInteger(-1)),
                                  {g[0].toDouble(), g[1].toDouble()}, {g[2].toDouble(), g[3].toDouble()}, g[4].toDouble(), crop));
        }
    }
    return true;
}

// ---- Notizbuch ----

PagePtr Notebook::newPage(const PageStyle &style) const {
    auto p = std::make_shared<Page>();
    p->id = QUuid::createUuid().toString(QUuid::Id128).left(16);
    p->style = style;
    p->loaded = true;
    return p;
}

std::unique_ptr<Notebook> Notebook::create(const QString &dir, const PageStyle &style, QRgb cover, QString *error) {
    if (QFileInfo::exists(dir) || !QDir().mkpath(dir + "/seiten") || !QDir().mkpath(dir + "/anhang")) {
        if (error) *error = nocta::tr("Das Notizbuch lässt sich hier nicht anlegen.");
        return nullptr;
    }
    auto n = std::make_unique<Notebook>();
    n->dir = dir;
    n->cover = cover;
    n->pages << n->newPage(style);
    n->m_metaDirty = true;
    n->save();
    return n;
}

std::unique_ptr<Notebook> Notebook::open(const QString &dir, QString *error) {
    flush(); // was eben noch geschrieben wird, gehört dazu
    const QJsonObject o = QJsonDocument::fromJson(readFile(dir + "/notizbuch.json")).object();
    if (!o.contains("pages")) {
        if (error) *error = nocta::tr("Das Notizbuch ist beschädigt oder keins.");
        return nullptr;
    }
    auto n = std::make_unique<Notebook>();
    n->dir = dir;
    if (const QColor c(o.value("cover").toString()); c.isValid()) n->cover = c.rgb();
    n->horizontal = o.value("horizontal").toBool();
    n->vocab = o.value("vocab").toObject();
    for (const auto &v : o.value("pages").toArray()) {
        const QJsonObject p = v.toObject();
        auto page = std::make_shared<Page>();
        page->id = QFileInfo(p.value("id").toString()).fileName();
        if (page->id.isEmpty()) continue;
        page->style = PageStyle::fromJson(p.value("style").toObject());
        page->bg = QFileInfo(p.value("bg").toString()).fileName();
        page->bgPage = p.value("bgPage").toInt(-1);
        n->pages << page;
    }
    if (n->pages.isEmpty()) n->pages << n->newPage({});
    n->last = qBound(0, o.value("last").toInt(), int(n->pages.size()) - 1);
    return n;
}

Notebook::~Notebook() { save(); }

Page &Notebook::page(int i) {
    Page &p = *pages[i];
    if (!p.loaded) {
        const QString file = dir + "/seiten/" + p.id + ".cbor";
        const QByteArray data = readFile(file);
        if (!data.isEmpty() && !decode(data, &p.items)) // Kaputte Seite nie überschreiben
            QFile::copy(file, file + ".kaputt");
        p.loaded = true;
    }
    return p;
}

PageSnap Notebook::snap(int i) {
    const Page &p = page(i);
    return {p.style, dir, p.bg, p.bgPage, p.items};
}

QString Notebook::addAsset(const QString &file, QString *error) {
    QFile f(file);
    if (!f.open(QIODevice::ReadOnly)) {
        if (error) *error = f.errorString();
        return {};
    }
    QCryptographicHash h(QCryptographicHash::Sha256);
    h.addData(&f);
    f.close();
    const QString name = h.result().toHex().left(24) + "." + QFileInfo(file).suffix().toLower();
    const QString to = dir + "/anhang/" + name;
    if (!QFileInfo::exists(to) && !QFile::copy(file, to)) {
        if (error) *error = nocta::tr("Die Datei lässt sich nicht ins Notizbuch kopieren.");
        return {};
    }
    return name;
}

QString Notebook::addAsset(const QImage &image) {
    QByteArray png;
    QBuffer b(&png);
    b.open(QIODevice::WriteOnly);
    if (!image.save(&b, "PNG")) return {};
    const QString name = QCryptographicHash::hash(png, QCryptographicHash::Sha256).toHex().left(24) + ".png";
    const QString to = dir + "/anhang/" + name;
    return QFileInfo::exists(to) || writeFile(to, png) ? name : QString();
}

void Notebook::changed(int i) {
    pages[i]->rev++;
    if (!m_dirty.contains(pages[i])) m_dirty << pages[i];
    m_metaDirty = true;
}

void Notebook::save() {
    for (const PagePtr &p : std::as_const(m_dirty)) {
        const QString path = dir + "/seiten/" + p->id + ".cbor";
        writer().start([path, items = p->items] { writeFile(path, encode(items)); });
    }
    m_dirty.clear();
    if (!m_metaDirty) return;
    m_metaDirty = false;
    QJsonArray list;
    for (const PagePtr &p : pages) {
        QJsonObject o{{"id", p->id}, {"style", p->style.toJson()}};
        if (!p->bg.isEmpty()) { o["bg"] = p->bg; o["bgPage"] = p->bgPage; }
        list << o;
    }
    QJsonObject o{{"version", 1}, {"cover", QColor(cover).name()}, {"last", last}, {"horizontal", horizontal}, {"pages", list}};
    if (!vocab.isEmpty()) o["vocab"] = vocab;
    writer().start([path = dir + "/notizbuch.json", o] { writeFile(path, QJsonDocument(o).toJson(QJsonDocument::Compact)); });
}

bool Notebook::flush() {
    writer().waitForDone();
    QMutexLocker l(&errorLock);
    return writeError.isEmpty();
}

QString Notebook::lastError() {
    QMutexLocker l(&errorLock);
    return std::exchange(writeError, QString());
}

void Notebook::trim(const QVector<int> &around) {
    if (!m_dirty.isEmpty()) return;
    int loaded = 0;
    for (const PagePtr &p : std::as_const(pages)) loaded += p->loaded;
    if (loaded < 120) return;
    flush(); // sonst läse page() womöglich den alten Stand
    for (int i = 0; i < pages.size(); i++)
        if (pages[i]->loaded && std::all_of(around.cbegin(), around.cend(), [&](int k) { return std::abs(i - k) > 30; })) {
            pages[i]->loaded = false;
            pages[i]->items.clear();
        }
}
