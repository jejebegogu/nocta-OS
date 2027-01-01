// Inventar, Gruppen, HP, Status, Kampf und GIMP-Import
#include "assets.h"
#include "board.h"
#include "i18n.h"
#include <QFileInfo>
#include <QPainter>
#include <QPointer>
#include <QRandomGenerator>
#include <QRegularExpression>
#include <QSet>
#include <QThread>
#include <QtMath>
#define tr nocta::tr

static const QList<Status> &presets() {
    static const QList<Status> l{{"Blinded", "#8fa4a9"}, {"Charmed", "#ff8fd0"}, {"Deafened", "#b8963a"}, {"Frightened", "#b47cff"}, {"Grappled", "#d98b4a"}, {"Incapacitated", "#9aa7b0"}, {"Invisible", "#bfe9ff"},
        {"Paralyzed", "#ffd866"}, {"Petrified", "#a8a29a"}, {"Poisoned", "#7ddc5a"}, {"Prone", "#c98f5e"}, {"Restrained", "#e0b04a"}, {"Stunned", "#ffe98a"}, {"Unconscious", "#6f7fd6"}, {"Exhaustion", "#a0705a"},
        {"Concentrating", "#5ee8d2"}, {"Hexed", "#a347ff"}, {"Hunter's Mark", "#3fbf6a"}, {"Blessed", "#fff1a8"}, {"Baned", "#a33a4a"}, {"Hasted", "#4fd8ff"}, {"Slowed", "#5b7bd0"}, {"Raging", "#ff4a3a"}, {"Burning", "#ff8a2a"}, {"Inspired", "#ffb84a"}};
    return l;
}
QVariantList Board::statuses() const {
    QVariantList l;
    for (const Status &s : m_s.own) l << QVariantMap{{"n", s.name}, {"c", s.color}, {"own", true}};
    for (const Status &s : presets()) l << QVariantMap{{"n", s.name}, {"c", s.color}, {"own", false}};
    return l;
}

QVariantMap Board::tokenRow(const Token &t) const {
    QVariantList st;
    for (const Status &s : t.st) st << QVariantMap{{"n", s.name}, {"c", s.color}, {"r", s.rounds}};
    const QString flag = m_s.flag(t);
    return {{"id", t.id}, {"name", t.name}, {"img", t.img}, {"anim", assets::info(t.img).anim}, {"round", t.round}, {"size", t.size}, {"speed", t.speed}, {"light", lightOf(m_s, t)}, {"folder", t.folder}, {"flag", flag},
        {"hp", t.hp}, {"max", t.max}, {"temp", t.temp}, {"bar", t.max > 0}, {"bloodied", t.max > 0 && t.hp * 2 <= t.max}, {"dead", t.max > 0 && t.hp <= 0 && flag != "party"}, {"st", st}};
}
QSizeF Board::pieceSize(const Map &m, const Token &t) const {
    const double s = qMax(2.0, t.size * m.grid.cell);
    const QSize i = assets::info(t.img).size;
    if (t.round || !i.isValid() || i.isEmpty()) return {s, s};
    return i.width() >= i.height() ? QSizeF(s, s * i.height() / i.width()) : QSizeF(s * i.width() / i.height(), s);
}

static QString stem(const QString &name) { static const QRegularExpression re("\\s+\\d+\\z"); return QString(name).remove(re); }

void Board::addTokens(const QStringList &paths, const QString &folder) {
    QList<Token> add;
    QStringList bad;
    for (const QString &p : paths) {
        const QString a = assets::addFile(p);
        if (a.isEmpty()) { bad << QFileInfo(p).fileName(); continue; }
        const auto i = assets::info(a);
        Token t;
        t.id = newId(); t.img = a; t.folder = m_s.folder(folder) ? folder : QString();
        t.name = QFileInfo(p).completeBaseName().replace('_', ' ').trimmed();
        t.round = i.opaque && !i.anim;
        add << t;
    }
    if (!add.isEmpty()) {
        push();
        QStringList ids;
        for (const Token &t : add) ids << t.id;
        m_s.tokens << add;
        if (Folder *f = m_s.folder(folder)) f->open = true;
        touch();
        setInv(ids);
    }
    if (!bad.isEmpty()) emit message(tr("Diese Bilder ließen sich nicht lesen: ") + bad.join(", "));
}
QString Board::targetLayer(const Map &m, const Token &t) const {
    const QString flag = m_s.flag(t);
    int want = flag == "party" ? 0 : flag == "enemy" ? 1 : 2, n = 0; // Reihenfolge, in der eine neue Map ihre Ebenen bekommt
    const QString name = flag == "party" ? tr("Party") : flag == "enemy" ? tr("Gegner") : tr("Gegenstände");
    QString last, nth;
    for (const Layer &l : m.layers) {
        if (l.kind != "items") continue;
        if (l.name == name || l.name == (flag == "party" ? "Party" : flag == "enemy" ? "Enemies" : "Objects")) return l.id;
        if (n++ == want) nth = l.id;
        last = l.id;
    }
    return nth.isEmpty() ? last : nth;
}
QPointF Board::freeSpot(const Map &m, const Token &t, const QPointF &near) const {
    const QPointF c = snapPiece(m, t, near);
    const double u = m.grid.cell, mine = qMax(1.0, std::round(t.size)) * u;
    for (int ring = 0; ring < 60; ++ring)
        for (int dy = -ring; dy <= ring; ++dy)
            for (int dx = -ring; dx <= ring; ++dx) {
                if (qMax(qAbs(dx), qAbs(dy)) != ring) continue;
                const QPointF p = c + QPointF(dx * u, dy * u);
                if (ring && !QRectF(0, 0, m.w, m.h).contains(p)) continue;
                bool taken = false;
                for (const Piece &q : m.pieces) {
                    const QSizeF s = pieceSize(m, *m_s.token(q.token));
                    if (s.width() > 6 * u || s.height() > 6 * u) continue; // ein Dach oder Schiff belegt nichts
                    if (qAbs(q.x - p.x()) < (qMax(s.width(), u) + mine) / 2 - 1 && qAbs(q.y - p.y()) < (qMax(s.height(), u) + mine) / 2 - 1) { taken = true; break; }
                }
                if (!taken) return p;
            }
    return c;
}
QString Board::putPiece(Map *m, const QString &token, const QPointF &p, bool exact) {
    const Token &t = *m_s.token(token);
    Piece q{newId(), token, targetLayer(*m, t)};
    const QPointF at = exact ? snapPiece(*m, t, p) : freeSpot(*m, t, p);
    q.x = at.x(); q.y = at.y();
    m->pieces << q;
    return q.id;
}
// Noch einer davon: eigener Eintrag mit eigenen HP, durchnummeriert
QString Board::copyOf(const QString &id) {
    Token t = *m_s.token(id);
    const QString base = stem(t.name);
    int most = 0, at = 0;
    for (int i = 0; i < m_s.tokens.size(); ++i) {
        const Token &o = m_s.tokens.at(i);
        if (stem(o.name) != base || o.img != t.img) continue;
        most = qMax(most, o.name == base ? 1 : o.name.mid(base.size()).toInt());
        at = i;
    }
    if (t.name == base) m_s.token(id)->name = base + " 1";
    t.id = newId();
    t.name = base + " " + QString::number(most + 1);
    t.hp = t.max;
    t.temp = 0;
    t.st.clear();
    m_s.tokens.insert(at + 1, t);
    return t.id;
}
void Board::copyToken(const QString &id, int count) {
    if (!m_s.token(id) || count < 2) return;
    push();
    QStringList ids{id};
    for (int i = 1; i < qMin(count, 100); ++i) ids << copyOf(id);
    touch();
    setInv(ids);
}
void Board::dropOnMap(const QStringList &tokens, double x, double y) {
    if (!cm() || tokens.isEmpty()) return;
    push();
    QStringList now;
    bool first = true;
    for (QString id : tokens) {
        if (!m_s.token(id)) continue;
        Map *m = cm();
        const QString flag = m_s.flag(*m_s.token(id));
        Piece *have = nullptr;
        for (Piece &p : m->pieces) if (p.token == id) have = &p;
        if (have && flag == "party") { // eine Figur gibt es nur einmal
            const QPointF at = snapPiece(*m, *m_s.token(id), {x, y});
            have->x = at.x(); have->y = at.y();
            now << have->id;
        } else {
            if (have && flag == "enemy") id = copyOf(id);
            now << putPiece(cm(), id, {x, y}, first);
        }
        first = false;
    }
    light(cm(), now);
    touch();
    setSel(now);
}
QStringList Board::folderTokens(const QString &folder) const {
    QStringList l;
    for (const Token &t : m_s.tokens) if (t.folder == folder || (folder == "-" && !m_s.folder(t.folder))) l << t.id;
    return l;
}
void Board::folderToMap(const QString &folder, double x, double y) {
    QStringList l;
    const Map *m = std::as_const(*this).cm();
    if (!m) return;
    for (const QString &id : folderTokens(folder)) if (std::none_of(m->pieces.begin(), m->pieces.end(), [&](const Piece &p) { return p.token == id; })) l << id;
    if (l.isEmpty()) return emit message(tr("Die sind alle schon auf der Map."));
    push();
    QStringList now;
    for (const QString &id : l) now << putPiece(cm(), id, {x, y}, false);
    light(cm(), now);
    touch();
    setSel(now);
}
void Board::groupToMap(const QString &group, double x, double y) {
    const Group *g = m_s.group(group);
    const Map *m = std::as_const(*this).cm();
    if (!g || !m) return;
    QStringList l;
    for (const QString &id : g->members) if (std::none_of(m->pieces.begin(), m->pieces.end(), [&](const Piece &p) { return p.token == id; })) l << id;
    if (l.isEmpty()) return emit message(g->members.isEmpty() ? tr("Diese Gruppe ist noch leer.") : tr("Die sind alle schon auf der Map."));
    push();
    QStringList now;
    for (const QString &id : l) now << putPiece(cm(), id, {x, y}, false);
    light(cm(), now);
    touch();
    setSel(now);
}
void Board::offMap(const QStringList &tokens) {
    if (!cm()) return;
    push();
    cm()->pieces.removeIf([&](const Piece &p) { return tokens.contains(p.token); });
    touch();
}
void Board::hideTokens(const QStringList &tokens, bool hidden) {
    const Map *m = std::as_const(*this).cm();
    QStringList ids;
    if (m) for (const Piece &p : m->pieces) if (tokens.contains(p.token)) ids << p.id;
    if (!ids.isEmpty()) setHidden(ids, hidden);
}

QString Board::addFolder(const QString &name) {
    push();
    const Folder f{newId(), name, {}};
    m_s.folders << f;
    touch();
    return f.id;
}
void Board::setFolder(const QString &id, const QString &key, const QVariant &v) {
    if (!m_s.folder(id)) return;
    if (key == "open") { m_s.folder(id)->open = v.toBool(); m_auto.start(); return refresh(); } // kein Schritt zum Zurücknehmen
    push();
    Folder *f = m_s.folder(id);
    if (key == "name" && !v.toString().trimmed().isEmpty()) f->name = v.toString().trimmed();
    if (key == "flag") f->flag = v.toString();
    touch();
}
void Board::removeFolder(const QString &id) { // die Tokens bleiben, nur ohne Ordner
    push();
    for (Token &t : m_s.tokens) if (t.folder == id) t.folder.clear();
    m_s.folders.removeIf([&](const Folder &f) { return f.id == id; });
    touch();
}
void Board::toFolder(const QStringList &tokens, const QString &folder) {
    push();
    for (Token &t : m_s.tokens) if (tokens.contains(t.id)) t.folder = folder == "-" ? QString() : folder;
    touch();
}
void Board::setToken(const QStringList &ids, const QString &key, const QVariant &v) {
    push("token" + key + ids.join(','));
    for (Token &t : m_s.tokens) {
        if (!ids.contains(t.id)) continue;
        if (key == "name" && !v.toString().trimmed().isEmpty()) t.name = v.toString().trimmed();
        else if (key == "size") { t.size = qBound(0.1, v.toDouble(), 200.0); t.px = false; }
        else if (key == "speed") t.speed = qBound(0.0, v.toDouble(), 10000.0);
        else if (key == "light") t.light = qBound(0.0, v.toDouble(), 10000.0);
        else if (key == "max") { const bool full = t.hp >= t.max; t.max = qBound(0, v.toInt(), 1000000); t.hp = full ? t.max : qMin(t.hp, t.max); }
        else if (key == "hp") t.hp = qBound(0, v.toInt(), qMax(0, t.max));
        else if (key == "temp") t.temp = qBound(0, v.toInt(), 1000000);
        else if (key == "round") t.round = v.toBool();
    }
    if (key == "light") for (Map &m : m_s.maps) light(&m);
    touch();
}
void Board::removeTokens(const QStringList &ids) {
    push();
    for (Map &m : m_s.maps) m.pieces.removeIf([&](const Piece &p) { return ids.contains(p.token); });
    for (Group &g : m_s.groups) for (const QString &id : ids) g.members.removeAll(id);
    for (const QString &id : ids) dropInit(id);
    m_s.tokens.removeIf([&](const Token &t) { return ids.contains(t.id); });
    touch();
}
QString Board::addGroup(const QString &name, const QString &color) {
    push();
    const Group g{newId(), name, color, m_inv};
    m_s.groups << g;
    touch();
    return g.id;
}
void Board::setGroup(const QString &id, const QString &key, const QString &v) {
    if (!m_s.group(id) || v.trimmed().isEmpty()) return;
    push();
    (key == "color" ? m_s.group(id)->color : m_s.group(id)->name) = v.trimmed();
    touch();
}
void Board::toggleMember(const QString &group, const QString &token) {
    if (!m_s.group(group)) return;
    push();
    QStringList &l = m_s.group(group)->members;
    if (!l.removeOne(token)) l << token;
    touch();
}
void Board::removeGroup(const QString &id) { push(); m_s.groups.removeIf([&](const Group &g) { return g.id == id; }); touch(); }

// ---------------------------------------------------------------- HP
void Board::spend(Token *t, int n) {
    if (t->max <= 0) return;
    if (n > 0) { const int soak = qMin(t->temp, n); t->temp -= soak; t->hp = qMax(0, t->hp - (n - soak)); }
    else t->hp = qMin(t->max, t->hp - n);
}
void Board::damage(const QStringList &ids, int n) {
    if (!n || ids.isEmpty()) return;
    push();
    bool any = false;
    for (Token &t : m_s.tokens) if (ids.contains(t.id) && t.max > 0) { spend(&t, n); any = true; emit hit(t.id, n); }
    touch();
    if (!any) emit message(tr("Dieses Token hat noch keine HP. Trag rechts erst ein Maximum ein."));
}
void Board::addTemp(const QStringList &ids, int n) { // Regel: Temp HP stapeln sich nicht, der höhere Wert gilt
    push();
    for (Token &t : m_s.tokens) if (ids.contains(t.id)) t.temp = qMax(t.temp, n);
    touch();
}
int Board::longRest() {
    push();
    int n = 0;
    for (Token &t : m_s.tokens) if (m_s.flag(t) == "party" && t.max > 0) { t.hp = t.max; t.temp = 0; ++n; }
    touch();
    return n;
}
void Board::setStatus(const QStringList &ids, const QString &name, const QString &color, int rounds, bool on) {
    if (name.trimmed().isEmpty() || ids.isEmpty()) return;
    push();
    const QString n = name.trimmed();
    for (Token &t : m_s.tokens) {
        if (!ids.contains(t.id)) continue;
        const auto it = std::find_if(t.st.begin(), t.st.end(), [&](const Status &s) { return s.name == n; });
        if (!on) { if (it != t.st.end()) t.st.erase(it); }
        else if (it != t.st.end()) { it->color = color; it->rounds = rounds; }
        else t.st << Status{n, color, rounds};
    }
    if (on && std::none_of(presets().begin(), presets().end(), [&](const Status &s) { return s.name == n; })) {
        m_s.own.removeIf([&](const Status &s) { return s.name == n; });
        m_s.own.prepend(Status{n, color});
    }
    touch();
}
void Board::forgetOwn(const QString &name) { push(); m_s.own.removeIf([&](const Status &s) { return s.name == name; }); touch(); }

// ---------------------------------------------------------------- Kampf
QVariantMap Board::combat() const {
    const Combat &c = m_s.combat;
    QVariantList l;
    const Map *m = m_s.map(m_live.isEmpty() ? m_cur : m_live);
    for (int i = 0; i < c.order.size(); ++i) {
        const Token *t = m_s.token(c.order[i].token);
        if (!t) continue;
        QVariantMap r = tokenRow(*t);
        r["init"] = c.order[i].init;
        r["turn"] = c.round > 0 && i == c.at;
        bool seen = false; // steht für die Party sichtbar auf der Map
        if (m) for (const Piece &p : m->pieces) { const Layer *y = m->layer(p.layer); seen |= p.token == t->id && !p.hidden && y && y->visible && !fogged(*m, {p.x, p.y}); }
        r["seen"] = seen || r["flag"] == "party";
        l << r;
    }
    return {{"order", l}, {"round", c.round}, {"at", c.at}};
}
void Board::setInit(const QStringList &ids, double v) {
    push("init" + ids.join(','));
    Combat &c = m_s.combat;
    const QString now = c.order.value(c.at).token;
    for (const QString &id : ids) { c.order.removeIf([&](const Fighter &f) { return f.token == id; }); c.order << Fighter{id, v}; }
    std::stable_sort(c.order.begin(), c.order.end(), [](const Fighter &a, const Fighter &b) { return a.init > b.init; });
    for (int i = 0; i < c.order.size(); ++i) if (c.round && c.order[i].token == now) c.at = i;
    touch();
}
void Board::rollInit(const QStringList &ids) {
    push();
    for (const QString &id : ids) { m_key = "init" + id; m_keyTime.start(); setInit({id}, QRandomGenerator::system()->bounded(20) + 1); } // ein Schritt für alle
}
void Board::dropInit(const QString &token) {
    Combat &c = m_s.combat;
    for (int i = 0; i < c.order.size(); ++i) {
        if (c.order.at(i).token != token) continue;
        push("drop");
        m_s.combat.order.removeAt(i);
        if (i < c.at) --c.at;
        if (c.at >= c.order.size()) c.at = 0;
        if (c.order.isEmpty()) c.round = 0;
        return touch();
    }
}
void Board::tick(Token *t) {
    for (Status &s : t->st) if (s.rounds > 0 && --s.rounds == 0) s.rounds = -1;
    t->st.removeIf([](const Status &s) { return s.rounds < 0; });
}
void Board::nextTurn() {
    Combat &c = m_s.combat;
    if (c.order.isEmpty()) return;
    push();
    if (!c.round) { c.round = 1; c.at = 0; return touch(); }
    if (Token *t = m_s.token(c.order[c.at].token)) tick(t);
    for (int guard = 0; guard < c.order.size(); ++guard) {
        if (++c.at >= c.order.size()) { // neue Runde; wer nicht mitkämpft, dessen Effekte laufen hier ab
            c.at = 0;
            ++c.round;
            for (Token &t : m_s.tokens) if (std::none_of(c.order.begin(), c.order.end(), [&](const Fighter &f) { return f.token == t.id; })) tick(&t);
        }
        const Token *t = m_s.token(c.order[c.at].token);
        if (t && !(t->max > 0 && t->hp <= 0 && m_s.flag(*t) != "party")) break; // Tote Gegner kommen nicht dran
    }
    touch();
}
void Board::endCombat() { push(); m_s.combat = {}; touch(); }
void Board::setCurtain(const QString &path) {
    const QString a = path.isEmpty() ? QString() : assets::addFile(path);
    if (a.isEmpty() && !path.isEmpty()) return emit message(tr("Dieses Bild ließ sich nicht lesen: ") + QFileInfo(path).fileName());
    push();
    m_s.curtain = a;
    touch();
}

// ---------------------------------------------------------------- GIMP
static QString guessRole(const XcfLayer &l, const QSize &canvas, bool bottom, bool mapSeen) {
    const double cover = double(l.image.width()) * l.image.height() / (double(canvas.width()) * canvas.height());
    static const QRegularExpression fog("fog|fow|nebel|dunkel|schwarz|black", QRegularExpression::CaseInsensitiveOption);
    if (cover < 0.5 && !bottom) return "token";
    if (!bottom && mapSeen) {
        if (fog.match(l.name).hasMatch()) return "fog";
        const QImage s = l.image.scaled(24, 24, Qt::IgnoreAspectRatio, Qt::SmoothTransformation); // große, fast einfarbig dunkle Fläche
        int dark = 0, full = 0;
        for (int y = 0; y < 24; ++y) for (int x = 0; x < 24; ++x) { const QRgb c = s.pixel(x, y); if (qAlpha(c) > 40) { ++full; dark += qGray(c) < 24; } }
        if (full && dark > full * 0.95) return "fog";
    }
    return cover >= 0.5 ? "map" : "token";
}
void Board::xcfOpen(const QString &path) {
    QPointer<Board> self(this);
    auto *th = QThread::create([self, path] {
        const Xcf x = readXcf(path);
        QList<QList<QRect>> parts;
        QVariantList rows;
        QList<double> sides;
        bool map = false;
        for (int i = int(x.layers.size()) - 1; i >= 0; --i) { // von unten: die erste große Ebene ist die Map
            const XcfLayer &l = x.layers[i];
            const QString role = guessRole(l, x.size, i == x.layers.size() - 1, map);
            map |= role == "map";
            const QList<QRect> p = role == "map" ? QList<QRect>{l.image.rect()} : islands(l.image);
            parts.prepend(p);
            if (role == "token") for (const QRect &r : p) sides << qMax(r.width(), r.height());
            rows.prepend(QVariantMap{{"i", i}, {"name", l.name}, {"group", l.group}, {"w", l.image.width()}, {"h", l.image.height()}, {"visible", l.visible}, {"role", role}, {"parts", p.size()}, {"split", role == "token" && p.size() > 1}});
        }
        std::sort(sides.begin(), sides.end());
        double cell = x.grid >= 20 ? x.grid : sides.isEmpty() ? 70 : sides[sides.size() / 2];
        const QVariantMap info{{"error", x.error}, {"name", QFileInfo(path).completeBaseName()}, {"w", x.size.width()}, {"h", x.size.height()}, {"cell", qRound(cell)}, {"grid", x.grid >= 20}, {"layers", rows}};
        QMetaObject::invokeMethod(qApp, [self, x, parts, info] {
            if (!self) return;
            self->m_xcf = x;
            self->m_parts = parts;
            emit self->xcfReady(info);
        });
    });
    connect(th, &QThread::finished, th, &QObject::deleteLater);
    th->start();
}
QImage Board::xcfThumb(int i) const {
    if (i < 0 || i >= m_xcf.layers.size()) return {};
    return m_xcf.layers[i].image.scaled(96, 96, Qt::KeepAspectRatio, Qt::SmoothTransformation);
}
void Board::xcfImport(const QVariantMap &choice) {
    if (m_xcf.layers.isEmpty()) return;
    const QVariantList items = choice["layers"].toList();
    const bool fresh = choice["target"].toString() == "new" || !cm(), fit = choice["fit"].toBool();
    push();
    planCancel();
    if (fresh) {
        QImage ground(m_xcf.size, QImage::Format_ARGB32_Premultiplied);
        ground.fill(QColor(20, 28, 34));
        QPainter p(&ground);
        for (int i = int(items.size()) - 1; i >= 0; --i) {
            if (items[i].toMap()["role"] != "map" || i >= m_xcf.layers.size()) continue;
            const XcfLayer &l = m_xcf.layers[i];
            p.setOpacity(l.opacity);
            p.drawImage(l.at, l.image);
        }
        p.end();
        addMapAsset(assets::add(ground.convertToFormat(QImage::Format_RGB32)), choice["name"].toString());
        Grid &g = cm()->grid;
        g.cell = qBound(4.0, choice["cell"].toDouble(), 20000.0);
        if (m_xcf.grid >= 20) { g.ox = m_xcf.gridAt.x(); g.oy = m_xcf.gridAt.y(); }
    }
    Map *m = cm();
    QHash<QString, QString> folders;
    const auto folderFor = [&](const QString &name) {
        if (folders.contains(name)) return folders[name];
        static const QRegularExpression party("party|player|spieler|helden|heroes|pc", QRegularExpression::CaseInsensitiveOption), enemy("enem|gegner|monster|feind|mobs?", QRegularExpression::CaseInsensitiveOption);
        const Folder f{newId(), name, party.match(name).hasMatch() ? "party" : enemy.match(name).hasMatch() ? "enemy" : ""};
        m_s.folders << f;
        return folders[name] = f.id;
    };
    int made = 0;
    for (int i = int(items.size()) - 1; i >= 0; --i) {
        const QVariantMap it = items[i].toMap();
        const QString role = it["role"].toString();
        if (i >= m_xcf.layers.size()) continue;
        const XcfLayer &l = m_xcf.layers[i];
        if (role == "fog") {
            Layer f{newId(), l.name, "fog", l.visible};
            f.mask = freshMask(*m, 0);
            QImage a(l.image.size(), QImage::Format_ARGB32_Premultiplied);
            a.fill(Qt::white);
            QPainter q(&a);
            q.setCompositionMode(QPainter::CompositionMode_DestinationIn);
            q.drawImage(0, 0, l.image);
            q.end();
            QPainter p(&f.mask);
            p.setRenderHint(QPainter::SmoothPixmapTransform);
            p.scale(m->fogScale(), m->fogScale());
            p.drawImage(l.at, a);
            p.end();
            m->layers.prepend(f);
        }
        if (role != "token") continue;
        const QList<QRect> parts = it["split"].toBool() ? m_parts.value(i) : QList<QRect>{l.image.rect()};
        int n = 0;
        for (const QRect &r : parts) {
            QImage img = parts.size() > 1 ? cut(l.image, r, parts) : l.image;
            if (l.opacity < 0.995) { QPainter p(&img); p.setCompositionMode(QPainter::CompositionMode_DestinationIn); p.fillRect(img.rect(), QColor(0, 0, 0, int(l.opacity * 255))); }
            Token t;
            t.id = newId();
            t.img = assets::add(img);
            t.name = parts.size() > 1 ? l.name + " " + QString::number(++n) : l.name;
            t.folder = folderFor(l.group.isEmpty() ? choice["name"].toString() : l.group);
            const double side = qMax(r.width(), r.height()) / m->grid.cell;
            t.size = side;
            t.px = true;
            if (fit && side < 8) { t.size = side < 0.7 ? 0.5 : std::round(side); t.px = false; }
            if (side > 5) t.speed = 0;
            m_s.tokens << t;
            const QPointF c = l.at + QRectF(r).center();
            const QPointF at = fit && side < 8 ? snapPiece(*m, t, c) : c;
            m->pieces << Piece{newId(), t.id, targetLayer(*m, t), at.x(), at.y(), !l.visible};
            ++made;
        }
    }
    xcfClose();
    light(m);
    touch();
    emit message(tr("Tokens übernommen: ") + QString::number(made));
}
