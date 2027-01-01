#include "model.h"
#include <QBuffer>
#include <QtMath>
#include <QHash>
#include <QJsonArray>
#include <QPainter>
#include <QSet>
#include <QUuid>

template <typename L> static auto *byId(L &list, const QString &id) {
    for (auto &x : list) if (x.id == id) return &x;
    return static_cast<typename L::value_type *>(nullptr);
}
Layer *Map::layer(const QString &id) { return byId(layers, id); }
Map *State::map(const QString &id) { return byId(maps, id); }
Token *State::token(const QString &id) { return byId(tokens, id); }
Folder *State::folder(const QString &id) { return byId(folders, id); }
Group *State::group(const QString &id) { return byId(groups, id); }
QStringList State::assets() const {
    QSet<QString> s;
    for (const Map &m : maps) s << m.img;
    for (const Token &t : tokens) s << t.img;
    s << curtain;
    s.remove(QString());
    return s.values();
}

QString newId() { return QUuid::createUuid().toString(QUuid::Id128).left(12); }

QImage freshMask(const Map &m, int value) {
    const double k = m.fogScale();
    QImage i(qMax(1, qCeil(m.w * k)), qMax(1, qCeil(m.h * k)), QImage::Format_Grayscale8);
    i.fill(value);
    return i;
}

QImage roomMask(const Map &m, const QPolygonF &room) {
    QImage i = freshMask(m, room.isEmpty() ? 255 : 0);
    if (room.isEmpty()) return i;
    QPainter p(&i);
    p.setRenderHint(QPainter::Antialiasing);
    p.scale(m.fogScale(), m.fogScale());
    p.setPen(QPen(Qt::white, 1.5 / m.fogScale()));
    p.setBrush(Qt::white);
    p.drawPolygon(room);
    return i;
}
double lightOf(const State &s, const Token &t) { return t.light >= 0 ? t.light : s.flag(t) == "party" ? 60 : 0; }

static QJsonArray statuses(const QList<Status> &l) {
    QJsonArray a;
    for (const Status &s : l) a << QJsonObject{{"n", s.name}, {"c", s.color}, {"r", s.rounds}};
    return a;
}
static int v2r(const QJsonValue &x) { return qMax(0, x["r"].toInt()); }
static QList<Status> statuses(const QJsonValue &v) {
    QList<Status> l;
    for (const QJsonValue x : v.toArray()) l << Status{x["n"].toString(), x["c"].toString("#5ee8d2"), v2r(x)};
    return l;
}

// PNG einer Maske; dieselbe Maske wird beim nächsten Sichern nicht noch einmal gepackt
static QString maskPng(const QImage &m) {
    static QHash<qint64, QString> known;
    const qint64 key = m.cacheKey();
    if (const auto it = known.constFind(key); it != known.constEnd()) return *it;
    QByteArray b;
    QBuffer buf(&b);
    buf.open(QIODevice::WriteOnly);
    m.save(&buf, "PNG", 80);
    if (known.size() > 40) known.clear();
    return *known.insert(key, QString::fromLatin1(b.toBase64()));
}

QJsonObject toJson(const State &s) {
    QJsonArray maps, tokens, folders, groups;
    for (const Map &m : s.maps) {
        QJsonArray layers, pieces, aoes;
        for (const Layer &l : m.layers) {
            QJsonObject o{{"id", l.id}, {"name", l.name}, {"kind", l.kind}, {"visible", l.visible}};
            if (l.kind == "fog") {
                o["mask"] = maskPng(l.mask);
                o["light"] = l.light;
                QJsonArray r;
                for (const QPointF &p : l.room) r << p.x() << p.y();
                o["room"] = r;
                o["walls"] = QJsonArray::fromStringList(l.walls);
            }
            layers << o;
        }
        for (const Piece &p : m.pieces) pieces << QJsonObject{{"id", p.id}, {"token", p.token}, {"layer", p.layer}, {"x", p.x}, {"y", p.y}, {"hidden", p.hidden}};
        for (const Aoe &a : m.aoes)
            aoes << QJsonObject{{"id", a.id}, {"layer", a.layer}, {"kind", a.kind}, {"name", a.name}, {"color", a.color}, {"x", a.x}, {"y", a.y}, {"size", a.size}, {"width", a.width}, {"rot", a.rot}, {"hidden", a.hidden}};
        QJsonArray walls, doors;
        for (const Wall &w : m.walls) walls << QJsonObject{{"id", w.id}, {"x1", w.x1}, {"y1", w.y1}, {"x2", w.x2}, {"y2", w.y2}};
        for (const Door &d : m.doors) doors << QJsonObject{{"id", d.id}, {"wall", d.wall}, {"a", d.a}, {"b", d.b}, {"open", d.open}};
        QJsonArray pins;
        for (const Pin &p : m.pins) pins << QJsonObject{{"id", p.id}, {"title", p.title}, {"text", p.text}, {"x", p.x}, {"y", p.y}};
        const Grid &g = m.grid;
        maps << QJsonObject{{"id", m.id}, {"name", m.name}, {"img", m.img}, {"w", m.w}, {"h", m.h}, {"layers", layers}, {"pieces", pieces}, {"aoes", aoes}, {"walls", walls}, {"doors", doors}, {"pins", pins}, {"wallsParty", m.wallsParty},
            {"grid", QJsonObject{{"cell", g.cell}, {"ox", g.ox}, {"oy", g.oy}, {"ft", g.ft}, {"alpha", g.alpha}, {"color", g.color}, {"on", g.on}, {"party", g.party}, {"snap", g.snap}, {"alt", g.alt}}}};
    }
    for (const Token &t : s.tokens)
        tokens << QJsonObject{{"id", t.id}, {"name", t.name}, {"folder", t.folder}, {"img", t.img}, {"size", t.size}, {"speed", t.speed}, {"light", t.light}, {"hp", t.hp}, {"max", t.max}, {"temp", t.temp}, {"round", t.round}, {"px", t.px}, {"st", statuses(t.st)}};
    for (const Folder &f : s.folders) folders << QJsonObject{{"id", f.id}, {"name", f.name}, {"flag", f.flag}, {"open", f.open}};
    for (const Group &g : s.groups) groups << QJsonObject{{"id", g.id}, {"name", g.name}, {"color", g.color}, {"members", QJsonArray::fromStringList(g.members)}};
    QJsonArray order;
    for (const Fighter &f : s.combat.order) order << QJsonObject{{"token", f.token}, {"init", f.init}};
    return {{"combat", QJsonObject{{"order", order}, {"at", s.combat.at}, {"round", s.combat.round}}}, {"curtain", s.curtain}, {"format", "nocta-battlemap"}, {"version", 1}, {"maps", maps}, {"tokens", tokens}, {"folders", folders}, {"groups", groups}, {"own", statuses(s.own)}};
}

bool fromJson(const QJsonObject &o, State *out) {
    if (o["format"].toString() != "nocta-battlemap" || o["version"].toInt() > 1) return false;
    State s;
    for (const QJsonValue v : o["folders"].toArray()) s.folders << Folder{v["id"].toString(), v["name"].toString(), v["flag"].toString(), v["open"].toBool(true)};
    for (const QJsonValue v : o["tokens"].toArray()) {
        Token t;
        t.id = v["id"].toString(); t.name = v["name"].toString(); t.folder = v["folder"].toString(); t.img = v["img"].toString();
        t.size = qBound(0.1, v["size"].toDouble(1), 200.0); t.speed = qMax(0.0, v["speed"].toDouble(30));
        t.light = v["light"].toDouble(-1); t.hp = v["hp"].toInt(); t.max = v["max"].toInt(); t.temp = v["temp"].toInt();
        t.round = v["round"].toBool(); t.px = v["px"].toBool(); t.st = statuses(v["st"]);
        if (!t.id.isEmpty()) s.tokens << t;
    }
    for (const QJsonValue v : o["groups"].toArray()) {
        Group g{v["id"].toString(), v["name"].toString(), v["color"].toString(), {}};
        for (const QJsonValue m : v["members"].toArray()) if (s.token(m.toString())) g.members << m.toString();
        s.groups << g;
    }
    s.own = statuses(o["own"]);
    s.curtain = o["curtain"].toString();
    for (const QJsonValue f : o["combat"]["order"].toArray()) if (s.token(f["token"].toString())) s.combat.order << Fighter{f["token"].toString(), f["init"].toDouble()};
    s.combat.round = s.combat.order.isEmpty() ? 0 : qMax(0, o["combat"]["round"].toInt());
    s.combat.at = qBound(0, o["combat"]["at"].toInt(), qMax(0, int(s.combat.order.size()) - 1));
    for (const QJsonValue v : o["maps"].toArray()) {
        Map m;
        m.id = v["id"].toString(); m.name = v["name"].toString(); m.img = v["img"].toString();
        m.w = v["w"].toInt(); m.h = v["h"].toInt();
        if (m.id.isEmpty() || m.w < 1 || m.h < 1 || m.w > 100000 || m.h > 100000) return false;
        const QJsonValue g = v["grid"];
        m.grid = {qBound(4.0, g["cell"].toDouble(70), 20000.0), g["ox"].toDouble(), g["oy"].toDouble(), qMax(0.1, g["ft"].toDouble(5)), g["alpha"].toDouble(.35), g["color"].toString("#000000"), g["on"].toBool(true), g["party"].toBool(true), g["snap"].toBool(true), g["alt"].toBool()};
        for (const QJsonValue l : v["layers"].toArray()) {
            Layer a{l["id"].toString(), l["name"].toString(), l["kind"].toString(), l["visible"].toBool(true), {}, {}, {}, l["light"].toBool(), {}, {}};
            if (a.kind == "fog") {
                const QImage want = freshMask(m, 255);
                a.mask = QImage::fromData(QByteArray::fromBase64(l["mask"].toString().toLatin1())).convertToFormat(QImage::Format_Grayscale8);
                if (a.mask.isNull()) a.mask = want; // lieber alles verdeckt als alles verraten
                else if (a.mask.size() != want.size()) a.mask = a.mask.scaled(want.size());
                const QJsonArray r = l["room"].toArray();
                for (int i = 0; i + 1 < r.size(); i += 2) a.room << QPointF(r[i].toDouble(), r[i + 1].toDouble());
                for (const QJsonValue w : l["walls"].toArray()) a.walls << w.toString();
            }
            m.layers << a;
        }
        for (const QJsonValue p : v["pieces"].toArray())
            if (s.token(p["token"].toString())) m.pieces << Piece{p["id"].toString(), p["token"].toString(), p["layer"].toString(), p["x"].toDouble(), p["y"].toDouble(), p["hidden"].toBool()};
        for (const QJsonValue a : v["aoes"].toArray())
            m.aoes << Aoe{a["id"].toString(), a["layer"].toString(), a["kind"].toString(), a["name"].toString(), a["color"].toString(), a["x"].toDouble(), a["y"].toDouble(), a["size"].toDouble(20), a["width"].toDouble(5), a["rot"].toDouble(), a["hidden"].toBool()};
        for (const QJsonValue w : v["walls"].toArray()) m.walls << Wall{w["id"].toString(), w["x1"].toDouble(), w["y1"].toDouble(), w["x2"].toDouble(), w["y2"].toDouble()};
        for (const QJsonValue d : v["doors"].toArray()) m.doors << Door{d["id"].toString(), d["wall"].toString(), d["a"].toDouble(), d["b"].toDouble(), d["open"].toBool()};
        for (const QJsonValue p : v["pins"].toArray()) m.pins << Pin{p["id"].toString(), p["title"].toString(), p["text"].toString(), p["x"].toDouble(), p["y"].toDouble()};
        m.wallsParty = v["wallsParty"].toBool();
        s.maps << m;
    }
    *out = s;
    return true;
}

void packFogs(State *old, const State &now) {
    for (int i = 0; i < old->maps.size(); ++i) {
        const Map &m = std::as_const(old->maps).at(i);
        const Map *n = now.map(m.id);
        for (int k = 0; k < m.layers.size(); ++k) {
            const Layer &l = m.layers.at(k);
            if (l.mask.isNull()) continue;
            const Layer *nl = n ? n->layer(l.id) : nullptr;
            if (nl && nl->mask.cacheKey() == l.mask.cacheKey()) continue;
            Layer p = l;
            p.packed = qCompress(l.mask.constBits(), l.mask.sizeInBytes(), 1);
            p.packedSize = l.mask.size();
            p.mask = {};
            old->maps[i].layers[k] = p;
            return packFogs(old, now); // m und l zeigen nach dem Ablösen auf den alten Speicher
        }
    }
}
void unpackFogs(State *s) {
    for (Map &m : s->maps)
        for (Layer &l : m.layers) {
            if (l.packed.isEmpty()) continue;
            const QByteArray raw = qUncompress(l.packed);
            l.mask = QImage(l.packedSize, QImage::Format_Grayscale8);
            if (raw.size() == l.mask.sizeInBytes()) memcpy(l.mask.bits(), raw.constData(), raw.size());
            else l.mask.fill(255);
            l.packed.clear();
        }
}
