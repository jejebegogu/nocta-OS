// Alles, was auf der Map liegt: Auswahl, Flächen, Notizen, Wände, Türen, Räume und die geplante Bewegung
#include "board.h"
#include "i18n.h"
#include "light.h"
#include <QLineF>
#include <QSet>
#include <QtMath>
#define tr nocta::tr

static double distance(const QPointF &p, const QLineF &l, double *at = nullptr) {
    const QPointF d = l.p2() - l.p1();
    const double len = QPointF::dotProduct(d, d), t = len < 1e-9 ? 0 : qBound(0.0, QPointF::dotProduct(p - l.p1(), d) / len, 1.0);
    if (at) *at = t;
    return QLineF(p, l.pointAt(t)).length();
}
static QLineF line(const Wall &w) { return {w.x1, w.y1, w.x2, w.y2}; }
static bool inAoe(const Aoe &a, const Grid &g, const QPointF &p) {
    const double k = g.cell / g.ft, s = a.size * k;
    const QPointF d = p - QPointF(a.x, a.y);
    if (a.kind == "circle") return QLineF({0, 0}, d).length() <= s;
    if (a.kind == "square") return qAbs(d.x()) <= s / 2 && qAbs(d.y()) <= s / 2;
    const double r = qDegreesToRadians(a.rot), u = d.x() * qCos(r) + d.y() * qSin(r), v = -d.x() * qSin(r) + d.y() * qCos(r);
    return u >= 0 && u <= s && qAbs(v) <= (a.kind == "cone" ? u / 2 : a.width * k / 2);
}

QString Board::kindOf(const QString &id) const {
    const Map *m = cm();
    if (!m || id.isEmpty()) return {};
    for (const Piece &p : m->pieces) if (p.id == id) return "piece";
    for (const Aoe &a : m->aoes) if (a.id == id) return "aoe";
    for (const Wall &w : m->walls) if (w.id == id) return "wall";
    for (const Door &d : m->doors) if (d.id == id) return "door";
    for (const Pin &p : m->pins) if (p.id == id) return "pin";
    return {};
}
QString Board::at(double x, double y, double tol) const {
    const Map *m = cm();
    if (!m) return {};
    const QPointF p(x, y);
    for (int i = int(m->pins.size()) - 1; i >= 0; --i) if (QLineF(p, {m->pins[i].x, m->pins[i].y}).length() <= tol * 2) return m->pins[i].id;
    for (const Door &d : m->doors)
        for (const Wall &w : m->walls) if (w.id == d.wall && distance(p, {line(w).pointAt(d.a), line(w).pointAt(d.b)}) <= tol * 1.3) return d.id;
    for (const Layer &l : m->layers)
        for (int i = int(m->pieces.size()) - 1; i >= 0; --i) {
            const Piece &q = m->pieces[i];
            if (q.layer != l.id) continue;
            const Token *t = m_s.token(q.token);
            const QSizeF s = pieceSize(*m, *t);
            const double dx = qAbs(x - q.x) / s.width() * 2, dy = qAbs(y - q.y) / s.height() * 2;
            if (t->round ? dx * dx + dy * dy <= 1 : dx <= 1 && dy <= 1) return q.id;
        }
    for (const Wall &w : m->walls) if (distance(p, line(w)) <= tol) return w.id;
    for (const Layer &l : m->layers)
        for (int i = int(m->aoes.size()) - 1; i >= 0; --i) if (m->aoes[i].layer == l.id && inAoe(m->aoes[i], m->grid, p)) return m->aoes[i].id;
    return {};
}
void Board::toggleSel(const QString &id) { QStringList l = m_sel; if (!l.removeOne(id)) l << id; setSel(l); }
void Board::selectIn(double x, double y, double w, double h, bool add) {
    const Map *m = cm();
    if (!m) return;
    const QRectF r = QRectF(x, y, w, h).normalized();
    QStringList l = add ? m_sel : QStringList();
    const auto put = [&](const QString &id, bool in) { if (in && !l.contains(id)) l << id; };
    for (const Piece &p : m->pieces) put(p.id, r.contains(p.x, p.y));
    for (const Aoe &a : m->aoes) put(a.id, r.contains(a.x, a.y));
    for (const Pin &p : m->pins) put(p.id, r.contains(p.x, p.y));
    for (const Wall &q : m->walls) put(q.id, r.contains(q.x1, q.y1) && r.contains(q.x2, q.y2));
    setSel(l);
}
void Board::removeSel() {
    if (!cm() || m_sel.isEmpty()) return;
    push();
    Map *m = cm();
    const QStringList s = m_sel;
    const auto gone = [&](const auto &x) { return s.contains(x.id); };
    m->pieces.removeIf(gone);
    m->aoes.removeIf(gone);
    m->pins.removeIf(gone);
    m->walls.removeIf(gone);
    m->doors.removeIf([&](const Door &d) { return s.contains(d.id) || s.contains(d.wall); });
    touch();
}
void Board::setHidden(const QStringList &ids, bool hidden) {
    if (!cm()) return;
    push();
    Map *m = cm();
    for (Piece &p : m->pieces) if (ids.contains(p.id)) p.hidden = hidden;
    for (Aoe &a : m->aoes) if (ids.contains(a.id)) a.hidden = hidden;
    if (!hidden) light(m, ids);
    touch();
}
void Board::toLayer(const QStringList &ids, const QString &layer) {
    if (!cm() || !cm()->layer(layer) || cm()->layer(layer)->kind != "items") return;
    push();
    for (Piece &p : cm()->pieces) if (ids.contains(p.id)) p.layer = layer;
    for (Aoe &a : cm()->aoes) if (ids.contains(a.id)) a.layer = layer;
    touch();
}
QPointF Board::snapHalf(double x, double y) const {
    const Map *m = cm();
    if (!m || !m->grid.snap) return {x, y};
    const double h = m->grid.cell / 2;
    return {qRound((x - m->grid.ox) / h) * h + m->grid.ox, qRound((y - m->grid.oy) / h) * h + m->grid.oy};
}
static QString itemsLayer(const Map &m, const QString &wish) {
    if (const Layer *l = m.layer(wish); l && l->kind == "items") return l->id;
    for (int i = int(m.layers.size()) - 1; i >= 0; --i) if (m.layers[i].kind == "items") return m.layers[i].id;
    return {};
}
QString Board::addAoe(const QVariantMap &v) {
    if (!cm()) return {};
    push();
    Map *m = cm();
    Aoe a{newId(), itemsLayer(*m, {}), v["shape"].toString(), v["name"].toString(), v["color"].toString(), v["x"].toDouble(), v["y"].toDouble(), v["size"].toDouble(), v["width"].toDouble(), v["rot"].toDouble()};
    m->aoes << a;
    touch();
    return a.id;
}
void Board::setAoe(const QString &key, const QVariant &v) {
    if (!cm()) return;
    push("aoe" + key);
    for (Aoe &a : cm()->aoes) {
        if (!m_sel.contains(a.id)) continue;
        if (key == "size") a.size = qBound(1.0, v.toDouble(), 2000.0);
        else if (key == "width") a.width = qBound(1.0, v.toDouble(), 2000.0);
        else if (key == "rot") a.rot = v.toDouble();
        else if (key == "color") a.color = v.toString();
        else if (key == "name") a.name = v.toString();
        else if (key == "shape") a.kind = v.toString();
    }
    touch();
}
void Board::addPin(double x, double y) {
    if (!cm()) return;
    push();
    const Pin p{newId(), {}, {}, x, y};
    cm()->pins << p;
    touch();
    setSel({p.id});
}
void Board::setPin(const QString &id, const QString &key, const QString &v) {
    if (!cm()) return;
    push("pin" + id + key);
    for (Pin &p : cm()->pins) if (p.id == id) (key == "title" ? p.title : p.text) = v;
    touch();
}

// ---------------------------------------------------------------- Wände
QPointF Board::wallSnap(double x, double y, double tol, bool free) const {
    const Map *m = cm();
    if (!m) return {x, y};
    const QPointF p(x, y);
    QPointF best = p;
    double near = tol;
    for (const Wall &w : m->walls) for (const QPointF &e : {line(w).p1(), line(w).p2()}) if (const double d = QLineF(p, e).length(); d <= near) { near = d; best = e; }
    return near < tol || free ? best : snapHalf(x, y);
}
QPointF Board::wallEnd(double x0, double y0, double x, double y, double tol, bool free) const {
    QPointF p = wallSnap(x, y, tol, free);
    if (free) return p;
    if (qAbs(x - x0) >= qAbs(y - y0)) p.setY(y0); else p.setX(x0);
    return p;
}
void Board::addWall(double x0, double y0, double x1, double y1) {
    if (!cm() || QLineF(x0, y0, x1, y1).length() < 1) return;
    push();
    const Wall w{newId(), x0, y0, x1, y1};
    cm()->walls << w;
    touch();
    setSel(m_sel + QStringList{w.id});
}
void Board::addRoom(double x0, double y0, double x1, double y1) {
    if (!cm() || qAbs(x1 - x0) < 1 || qAbs(y1 - y0) < 1) return;
    push();
    const QPointF c[] = {{x0, y0}, {x1, y0}, {x1, y1}, {x0, y1}};
    QStringList ids;
    for (int i = 0; i < 4; ++i) {
        const QPointF a = c[i], b = c[(i + 1) % 4];
        cm()->walls << Wall{newId(), a.x(), a.y(), b.x(), b.y()};
        ids << cm()->walls.last().id;
    }
    touch();
    setSel(ids);
}
QVariantMap Board::doorAt(double x0, double y0, double x1, double y1, double tol, bool free) const {
    const Map *m = cm();
    if (!m) return {};
    const Wall *best = nullptr;
    double near = tol, a = 0, b = 0;
    for (const Wall &w : m->walls) if (const double d = distance({x0, y0}, line(w)); d <= near) { near = d; best = &w; }
    if (!best) return {};
    const QLineF l = line(*best);
    const QPointF s = free ? QPointF(x0, y0) : snapHalf(x0, y0), e = free ? QPointF(x1, y1) : snapHalf(x1, y1);
    distance(s, l, &a);
    distance(e, l, &b);
    if (qAbs(a - b) * l.length() < 2) { // nur geklickt: ein Kästchen breit, mittig
        distance({x0, y0}, l, &a);
        const double half = qMin(0.5, m->grid.cell / 2 / l.length()), c = qBound(half, a, 1 - half);
        a = c - half; b = c + half;
    }
    if (a > b) std::swap(a, b);
    const QPointF p = l.pointAt(a), q = l.pointAt(b);
    return {{"wall", best->id}, {"a", a}, {"b", b}, {"x1", p.x()}, {"y1", p.y()}, {"x2", q.x()}, {"y2", q.y()}};
}
void Board::addDoor(const QVariantMap &v) {
    if (!cm() || v.isEmpty()) return;
    push();
    const Door d{newId(), v["wall"].toString(), v["a"].toDouble(), v["b"].toDouble()};
    cm()->doors << d;
    touch();
    setSel({d.id});
}
void Board::dragDoor(const QString &id, int end, double x, double y, bool free) {
    if (!cm()) return;
    push("door" + id);
    Map *m = cm();
    for (Door &d : m->doors) {
        if (d.id != id) continue;
        for (const Wall &w : std::as_const(m->walls)) {
            if (w.id != d.wall) continue;
            double t = 0;
            distance(free ? QPointF(x, y) : snapHalf(x, y), line(w), &t);
            const double least = qMin(0.5, 4 / line(w).length());
            if (end == 0) d.a = qBound(0.0, t, d.b - least);
            else if (end == 1) d.b = qBound(d.a + least, t, 1.0);
            else { const double len = d.b - d.a, a = qBound(0.0, t - len / 2, 1 - len); d.a = a; d.b = a + len; }
        }
    }
    if (std::any_of(m->doors.begin(), m->doors.end(), [&](const Door &d) { return d.id == id && d.open; })) light(m);
    touch();
}
void Board::toggleDoor(const QString &id) {
    if (!cm()) return;
    push();
    Map *m = cm();
    for (Door &d : m->doors) if (d.id == id) { d.open = !d.open; if (d.open) light(m); }
    touch();
}
// Gewählte Wände schieben. Was mit einem Ende daran hängt, zieht mit: So wird ein Raum größer und bleibt zu
void Board::dragWalls(double dx, double dy, bool free) {
    Map *m = cm();
    if (!m) return;
    QList<QPointF> ends;
    QList<int> mine;
    bool across = false, down = false;
    for (int i = 0; i < m->walls.size(); ++i) {
        const Wall &w = m->walls.at(i);
        if (!m_sel.contains(w.id)) continue;
        mine << i;
        ends << line(w).p1() << line(w).p2();
        (qAbs(w.x1 - w.x2) > qAbs(w.y1 - w.y2) ? across : down) = true;
    }
    if (mine.isEmpty()) return;
    const auto shared = [&](const QPointF &p) { for (const QPointF &e : ends) if (QLineF(e, p).length() < 1) return true; return false; };
    bool pulls = false;
    for (int i = 0; i < m->walls.size(); ++i) if (!mine.contains(i) && (shared(line(m->walls.at(i)).p1()) || shared(line(m->walls.at(i)).p2()))) pulls = true;
    if (pulls && across && !down) dx = 0; // sonst würden die Nachbarn schief
    if (pulls && down && !across) dy = 0;
    if (!free) { const double h = m->grid.snap ? m->grid.cell / 2 : 1; dx = qRound(dx / h) * h; dy = qRound(dy / h) * h; }
    if (!dx && !dy) return;
    push("walls");
    m = cm();
    for (Wall &w : m->walls) {
        const bool a = shared({w.x1, w.y1}), b = shared({w.x2, w.y2});
        if (a) { w.x1 += dx; w.y1 += dy; }
        if (b) { w.x2 += dx; w.y2 += dy; }
    }
    wallsEdited(m);
    touch();
}
void Board::wallsEdited(Map *m) {
    for (Layer &l : m->layers) {
        if (l.room.isEmpty()) continue;
        QList<QLineF> w;
        for (const Wall &x : std::as_const(m->walls)) if (l.walls.contains(x.id)) w << line(x);
        const QPolygonF now = outline(w, m->grid.cell * 0.15);
        if (now.isEmpty() || now == l.room) continue;
        const QImage was = roomMask(*m, l.room);
        QImage mask = roomMask(*m, now);
        for (int y = 0; y < mask.height(); ++y) { // im alten Umriss gilt, was schon aufgedeckt war
            uchar *o = mask.scanLine(y);
            const uchar *in = was.constScanLine(y), *old = l.mask.constScanLine(y);
            for (int x = 0; x < mask.width(); ++x) if (in[x] > 127) o[x] = qMin(o[x], old[x]);
        }
        l.mask = mask;
        l.room = now;
    }
    light(m);
}
static QList<QLineF> chosen(const Map &m, const QStringList &sel) {
    QList<QLineF> l;
    for (const Wall &w : m.walls) if (sel.contains(w.id)) l << line(w);
    return l;
}
bool Board::roomClosed() const {
    const Map *m = cm();
    if (!m) return false;
    const auto w = chosen(*m, m_sel);
    return w.size() >= 3 && !outline(w, m->grid.cell * 0.15).isEmpty();
}
void Board::addRoomFog(const QString &name) {
    if (!roomClosed()) return emit message(tr("Diese Wände ergeben noch keinen geschlossenen Raum."));
    push();
    Map *m = cm();
    int n = 1;
    for (const Layer &l : std::as_const(m->layers)) n += !l.room.isEmpty();
    Layer l{newId(), name.trimmed().isEmpty() ? tr("Raum") + " " + QString::number(n) : name.trimmed(), "fog"};
    l.room = outline(chosen(*m, m_sel), m->grid.cell * 0.15);
    l.mask = roomMask(*m, l.room);
    l.light = true;
    for (const QString &id : std::as_const(m_sel)) if (kindOf(id) == "wall") l.walls << id;
    m->layers.prepend(l);
    m_layer = l.id;
    light(m);
    touch();
}
void Board::light(Map *m, const QStringList &ids, const QList<QPointF> &along) {
    QList<QPair<QPointF, double>> eyes;
    for (const Piece &p : std::as_const(m->pieces)) {
        if (p.hidden || (!ids.isEmpty() && !ids.contains(p.id))) continue;
        const Layer *l = m->layer(p.layer);
        const double reach = lightOf(m_s, *m_s.token(p.token)) / m->grid.ft * m->grid.cell;
        if (reach <= 0 || !l || !l->visible) continue;
        eyes << qMakePair(QPointF(p.x, p.y), reach);
        for (const QPointF &d : along) eyes << qMakePair(QPointF(p.x, p.y) + d, reach);
    }
    reveal(m, eyes);
}
void Board::lightNow() { if (cm()) { push(); light(cm()); touch(); } }
QVariantList Board::sight(const QString &piece) const {
    QVariantList out;
    const Map *m = cm();
    if (!m) return out;
    for (const Piece &p : m->pieces) {
        if (p.id != piece) continue;
        const double reach = lightOf(m_s, *m_s.token(p.token)) / m->grid.ft * m->grid.cell;
        if (reach > 0) { out << QPointF(p.x, p.y); for (const QPointF &q : visible({p.x, p.y}, reach, blockers(*m))) out << q; }
    }
    return out;
}

// ---------------------------------------------------------------- Bewegung
// Kästchen, auf die eine Figur einrastet: winzige auf halbe, sonst ganze; die Mitte hängt an der Größe
static double foot(const Token &t) { return t.size <= 0.5 ? 0.5 : qMax(1.0, std::round(t.size)); }
QPointF Board::snapPiece(const Map &m, const Token &t, const QPointF &p) const {
    const Grid &g = m.grid;
    if (!g.snap) return p;
    const double f = foot(t), u = (f < 1 ? 0.5 : 1) * g.cell, half = f / 2 * g.cell;
    return {std::round((p.x() - g.ox - half) / u) * u + half + g.ox, std::round((p.y() - g.oy - half) / u) * u + half + g.oy};
}
bool Board::planStart(const QString &lead, double x, double y, bool free) {
    const Map *m = cm();
    if (!m) return false;
    Plan p;
    p.lead = lead;
    p.grab = {x, y};
    p.free = free;
    p.ids = m_sel.contains(lead) ? m_sel : QStringList{lead};
    bool walks = false;
    const QString kind = kindOf(lead);
    for (const Piece &q : m->pieces) {
        if (!p.ids.contains(q.id)) continue;
        const Token *t = m_s.token(q.token);
        walks |= t->speed > 0;
        if (q.id == lead) {
            p.from = {q.x, q.y};
            p.unit = (foot(*t) < 1 ? 0.5 : 1) * m->grid.cell;
            p.cells = {snapPiece(*m, *t, p.from)};
        }
    }
    for (const Aoe &a : m->aoes) if (a.id == lead) { p.from = {a.x, a.y}; p.unit = m->grid.cell / 2; p.cells = {snapHalf(a.x, a.y)}; }
    for (const Pin &q : m->pins) if (q.id == lead) { p.from = {q.x, q.y}; p.unit = m->grid.cell / 2; p.cells = {p.from}; }
    if (p.cells.isEmpty()) return false;
    if (!walks || kind != "piece") p.free = true;
    m_plan = p;
    emit planChanged();
    return true;
}
void Board::planTo(double x, double y) {
    const Map *m = cm();
    if (!m || m_plan.cells.isEmpty()) return;
    const QPointF want = m_plan.from + QPointF(x, y) - m_plan.grab;
    QPointF to = want;
    const Token *t = nullptr;
    for (const Piece &q : m->pieces) if (q.id == m_plan.lead) t = m_s.token(q.token);
    if (t) to = snapPiece(*m, *t, want);
    else if (kindOf(m_plan.lead) == "aoe") to = snapHalf(want.x(), want.y());
    if (m_plan.free || !m->grid.snap) {
        if (m_plan.cells.size() < 2) m_plan.cells << to; else m_plan.cells[1] = to;
    } else {
        const double u = m_plan.unit;
        for (int guard = 0; guard < 4000; ++guard) {
            const QPointF at = m_plan.cells.last(), d = to - at;
            const int sx = qRound(d.x() / u), sy = qRound(d.y() / u);
            if (!sx && !sy) break;
            const QPointF next = at + QPointF(sx ? (sx > 0 ? u : -u) : 0, sy ? (sy > 0 ? u : -u) : 0);
            if (m_plan.cells.size() > 1 && QLineF(m_plan.cells[m_plan.cells.size() - 2], next).length() < u / 4) m_plan.cells.removeLast(); // zurückgezogen
            else m_plan.cells << next;
        }
    }
    emit planChanged();
}
void Board::planStep(int dx, int dy) { // Pfeiltasten
    const Map *m = cm();
    if (!m) return;
    if (m_plan.cells.isEmpty()) {
        const Piece *lead = nullptr;
        for (const Piece &q : m->pieces) if (!lead && m_sel.contains(q.id)) lead = &q;
        if (!lead || !planStart(lead->id, lead->x, lead->y, false)) return;
    }
    const QPointF to = m_plan.grab + m_plan.cells.last() - m_plan.from + QPointF(dx, dy) * m_plan.unit;
    planTo(to.x(), to.y());
}
bool Board::onGhost(double x, double y) {
    const Map *m = cm();
    if (!m || m_plan.cells.isEmpty()) return false;
    for (const Piece &q : m->pieces) {
        if (!m_plan.ids.contains(q.id)) continue;
        const QSizeF s = pieceSize(*m, *m_s.token(q.token));
        const QPointF c = QPointF(q.x, q.y) + m_plan.cells.last() - m_plan.cells.first(), d = QPointF(x, y) - c;
        if (qAbs(d.x()) > qMax(s.width(), m_plan.unit) / 2 || qAbs(d.y()) > qMax(s.height(), m_plan.unit) / 2) continue;
        m_plan.grab = QPointF(x, y) - (m_plan.cells.last() - m_plan.from); // weiterziehen, wo man aufgehört hat
        return true;
    }
    return false;
}
void Board::planDrop() {
    if (m_plan.cells.isEmpty()) return;
    if (m_plan.cells.size() < 2 || QLineF(m_plan.cells.first(), m_plan.cells.last()).length() < 0.5) {
        // Ein krummes Stück auf seinem eigenen Kästchen einrasten, sonst war es nur ein Klick
        if (m_plan.cells.size() < 2 || QLineF(m_plan.from, m_plan.cells.last()).length() < 0.5 || !m_plan.free) return planCancel();
    }
    if (m_plan.free) planCommit();
}
void Board::planBack() {
    if (m_plan.cells.size() > 1) m_plan.cells.removeLast();
    if (m_plan.cells.size() < 2) return planCancel();
    emit planChanged();
}
void Board::planCancel() { if (!m_plan.cells.isEmpty()) { m_plan = {}; emit planChanged(); } }
void Board::planCommit() {
    if (m_plan.cells.size() < 2 || !cm()) return planCancel();
    push();
    Map *m = cm();
    const Plan p = m_plan;
    m_plan = {};
    emit planChanged();
    QStringList walked;
    QList<QPointF> along; // Blick von jedem Kästchen des Wegs, gerechnet vom Ziel aus
    for (const QPointF &c : p.cells) along << c - p.cells.last();
    along.removeLast();
    for (Piece &q : m->pieces) {
        if (!p.ids.contains(q.id)) continue;
        const QPointF start(q.x, q.y), shift = start - p.from;
        QVariantList route{start};
        for (int i = 1; i < p.cells.size(); ++i) route << p.cells[i] + shift;
        const QPointF end = route.last().toPointF();
        emit moved(q.id, route);
        q.x = end.x(); q.y = end.y();
        walked << q.id;
    }
    const QPointF d = p.cells.last() - p.from;
    for (Aoe &a : m->aoes) if (p.ids.contains(a.id)) { a.x += d.x(); a.y += d.y(); }
    for (Pin &q : m->pins) if (p.ids.contains(q.id)) { q.x += d.x(); q.y += d.y(); }
    if (!walked.isEmpty()) light(m, walked, p.free ? QList<QPointF>() : along);
    touch();
}
QVariantMap Board::plan() const {
    const Map *m = cm();
    if (!m || m_plan.cells.isEmpty()) return {{"active", false}};
    QVariantList cells, ghosts;
    double ft = 0;
    int diagonals = 0;
    const double step = m_plan.unit / m->grid.cell * m->grid.ft;
    for (int i = 0; i < m_plan.cells.size(); ++i) {
        const QPointF c = m_plan.cells[i];
        if (i) {
            const QPointF d = c - m_plan.cells[i - 1];
            if (!m->grid.snap) ft += QLineF({0, 0}, d).length() / m->grid.cell * m->grid.ft;
            else { const bool diag = qAbs(d.x()) > 1 && qAbs(d.y()) > 1; ft += step * (diag && m->grid.alt && ++diagonals % 2 == 0 ? 2 : 1); }
        }
        cells << QVariantMap{{"x", c.x()}, {"y", c.y()}, {"n", ft}};
    }
    double speed = 0;
    bool secret = true;
    const QPointF d = m_plan.cells.last() - m_plan.from;
    int z = 0;
    for (const Piece &p : m->pieces) {
        if (!m_plan.ids.contains(p.id)) continue;
        const Token *t = m_s.token(p.token);
        const QSizeF s = pieceSize(*m, *t);
        const Layer *l = m->layer(p.layer);
        const bool hidden = p.hidden || !l || !l->visible;
        if (p.id == m_plan.lead) { speed = t->speed; secret = hidden; z = int(m->layers.size() - (l - m->layers.constData())) * 1000 + 950; }
        ghosts << QVariantMap{{"id", p.id}, {"x", p.x + d.x()}, {"y", p.y + d.y()}, {"w", s.width()}, {"h", s.height()}, {"img", t->img}, {"round", t->round}, {"hidden", hidden}};
    }
    for (const Aoe &a : m->aoes)
        if (m_plan.ids.contains(a.id)) ghosts << QVariantMap{{"id", a.id}, {"aoe", true}, {"shape", a.kind}, {"color", a.color}, {"size", a.size}, {"width", a.width}, {"rot", a.rot}, {"x", a.x + d.x()}, {"y", a.y + d.y()}, {"hidden", true}};
    return {{"active", true}, {"free", m_plan.free}, {"cells", cells}, {"ghosts", ghosts}, {"ft", ft}, {"speed", speed}, {"secret", secret}, {"unit", m_plan.unit}, {"map", m->id}, {"z", z}, {"moved", m_plan.cells.size() > 1}};
}
