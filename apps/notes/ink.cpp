#include "ink.h"
#include <QLineF>
#include <QString>
#include <cmath>

namespace ink {

namespace {
constexpr double kStep = 1.0 / 240; // Rechenschritt der Feder
double len(QPointF p) { return std::hypot(p.x(), p.y()); }
double dot(QPointF a, QPointF b) { return a.x() * b.x() + a.y() * b.y(); }
// Verlauf der Spitze: rund ansteigend, ohne Knick in die volle Dicke
double smooth(double x) { return std::sin(qBound(0.0, x, 1.0) * M_PI / 2); }
double segmentToSegment(QPointF a, QPointF b, QPointF c, QPointF d) {
    if (a != b && c != d) {
        QPointF x;
        if (QLineF(a, b).intersects(QLineF(c, d), &x) == QLineF::BoundedIntersection) return 0;
    }
    return qMin(qMin(segmentDistance(a, c, d), segmentDistance(b, c, d)), qMin(segmentDistance(c, a, b), segmentDistance(d, a, b)));
}
} // namespace

Pen penFromName(const QString &n) {
    if (n == "ballpoint") return Ballpoint;
    if (n == "fountain") return Fountain;
    if (n == "fineliner") return Fineliner;
    if (n == "highlighter") return Highlighter;
    return Gel;
}

double segmentDistance(QPointF p, QPointF a, QPointF b) {
    const QPointF ab = b - a;
    const double l2 = dot(ab, ab);
    const double t = l2 > 0 ? qBound(0.0, dot(p - a, ab) / l2, 1.0) : 0;
    return len(p - (a + ab * t));
}

void Modeler::begin(Pen pen, double width, double stabilize, double gain) {
    *this = Modeler();
    m_pen = pen;
    m_width = width;
    m_gain = gain;
    const double s = qBound(0.0, stabilize, 1.0);
    m_window = 0.010 + 0.035 * s + 0.052 * s * s;
    m_floor = 8 + 30 * s;
    m_ceil = m_floor * 1.1 + 110 * s;
    m_mass = 11.0 / 32400 * (0.30 + 0.25 * s + 5.7 * s * s * s * s);
    m_drag = 2 * 0.72 / std::sqrt(m_mass);
}

double Modeler::taperLength() const {
    switch (m_pen) {
    case Gel: return qMax(1.1, m_width * 3.2);
    case Fountain: return qMax(0.7, m_width * 1.6);
    case Ballpoint: return qMax(0.25, m_width * 0.8);
    default: return 0;
    }
}

double Modeler::widthFactor(const State &s, double p) const {
    const double fast = s.speed / (s.speed + 90); // 0 = steht, →1 = sehr schnell
    switch (m_pen) {
    case Gel: { // wie Schönschrift mit Gelstift: abwärts satt, aufwärts fein, Tempo macht dünner
        const double down = 0.16 * s.dir.y() + 0.05 * s.dir.x();
        return qBound(0.45, (0.66 + 0.62 * p) * (1.16 - 0.42 * fast) * (1 + down), 1.6);
    }
    case Fountain: { // breite Feder, 40° gehalten: quer zur Feder breit, längs schmal
        const double a = std::atan2(s.dir.y(), s.dir.x()) + 40 * M_PI / 180;
        const double nib = s.travelled < 0.05 ? 0.6 : std::abs(std::sin(a));
        return qBound(0.32, (0.42 + 0.85 * nib) * (0.72 + 0.56 * p) * (1.06 - 0.16 * fast), 1.7);
    }
    case Ballpoint: return 0.88 + 0.24 * p;
    default: return 1;
    }
}

void Modeler::step(State &s, QPointF anchor, double pressure, double dt, Points &out) const {
    const QPointF acc = (anchor - s.pos) / m_mass - s.vel * m_drag;
    s.vel += acc * dt;
    const QPointF move = s.vel * dt;
    s.pos += move;
    const double d = len(move);
    s.travelled += d;
    s.speed += (d / dt - s.speed) * 0.12;
    if (d > 1e-5) {
        const QPointF n = s.dir + (move / d - s.dir) * qMin(1.0, 0.1 + d * 1.5);
        s.dir = n;
    }
    // Dicke folgt träge, sonst entstehen Knubbel
    const double target = widthFactor(s, pressure);
    s.width += (target - s.width) * (s.travelled < 0.4 ? 0.3 : 0.09);
    double r = m_width / 2 * s.width;
    if (const double tl = taperLength(); tl > 0) { // Anfang: spitz, aber gerundet
        const double from = m_pen == Gel ? 0.30 : m_pen == Fountain ? 0.45 : 0.8;
        r *= from + (1 - from) * smooth(s.travelled / tl);
    }
    if (!out.isEmpty() && len(s.pos - out.last().pos()) < 0.02) return;
    out.append({float(s.pos.x()), float(s.pos.y()), float(r)});
}

void Modeler::add(QPointF p, double t, double pressure) {
    pressure = std::pow(qBound(0.0, pressure, 1.0), m_gain);
    if (!m_started) {
        m_started = true;
        m_start = m_last = m_lastAnchor = p;
        m_lastT = t;
        m_pressure = m_lastPressure = pressure;
        m_raw.push_back({p, t, 0});
        m_state = State{p, {}, 1, 0, 0, {}};
        m_state.width = widthFactor(m_state, pressure);
        const double from = m_pen == Gel ? 0.30 : m_pen == Fountain ? 0.45 : m_pen == Ballpoint ? 0.8 : 1;
        m_points = {{float(p.x()), float(p.y()), float(m_width / 2 * m_state.width * from)}};
        return;
    }
    // Zeitstempel kommen in ganzen Millisekunden und mitunter doppelt
    double dt = qBound(0.0, t - m_lastT, 0.25);
    const double d = len(p - m_last);
    if (dt < 0.0005) {
        if (d < 1e-6) return;
        dt = 0.001;
        t = m_lastT + dt;
    }
    const double v = d / dt;
    m_speed += (v - m_speed) * qMin(1.0, dt / 0.03);
    m_rawLength += d;
    m_raw.push_back({p, t, v});
    while (m_raw.size() > 1 && m_raw.front().t < t - m_window) m_raw.pop_front();
    QPointF avg;
    double sv = 0;
    for (const Raw &r : m_raw) { avg += r.p; sv += r.speed; }
    avg /= double(m_raw.size());
    sv /= double(m_raw.size());
    const double raw = qBound(0.0, (sv - m_floor) / qMax(1.0, m_ceil - m_floor), 1.0);
    const QPointF anchor = avg + (p - avg) * raw;
    m_pressure += (pressure - m_pressure) * qMin(1.0, dt / 0.025);
    const int n = qMax(1, int(std::ceil(dt / kStep)));
    for (int i = 1; i <= n; i++) {
        const double f = double(i) / n;
        step(m_state, m_lastAnchor + (anchor - m_lastAnchor) * f, m_lastPressure + (m_pressure - m_lastPressure) * f, dt / n, m_points);
    }
    m_lastAnchor = anchor;
    m_lastPressure = m_pressure;
    m_last = p;
    m_lastT = t;
}

int Modeler::stableCount() const {
    double left = taperLength() * 1.3 + 0.5;
    int i = m_points.size() - 1;
    for (; i > 0 && left > 0; i--) left -= len(m_points[i].pos() - m_points[i - 1].pos());
    return qMax(0, i);
}

void Modeler::taperEnd(Points &pts) const {
    double total = 0;
    for (int i = 1; i < pts.size(); i++) total += len(pts[i].pos() - pts[i - 1].pos());
    // Punkt oder Komma: runder Klecks in voller Dicke
    if (total < m_width * 0.9 || pts.size() < 3) {
        const float r = float(m_width / 2 * qBound(0.8, m_state.width, 1.3));
        for (Point &p : pts) p.r = r;
        return;
    }
    const double tl = qMin(taperLength() * (m_pen == Gel ? 1.15 : 1), total / 2);
    if (tl <= 0) return;
    const double to = m_pen == Gel ? 0.24 : m_pen == Fountain ? 0.4 : 0.85;
    double d = 0;
    for (int i = pts.size() - 1; i >= 0; i--) {
        if (i < pts.size() - 1) d += len(pts[i + 1].pos() - pts[i].pos());
        if (d >= tl) break;
        pts[i].r *= float(to + (1 - to) * smooth(d / tl));
    }
}

Points Modeler::display() const {
    Points out = m_points;
    if (!m_started) return out;
    // Ende einholen: die Feder läuft weiter, bis die Spitze beim Stift ist
    State s = m_state;
    double dt = kStep;
    for (int i = 0; i < 60; i++) {
        const double before = len(m_last - s.pos);
        if (before < 0.01) break;
        State n = s;
        Points one;
        step(n, m_last, m_lastPressure, dt, one);
        if (len(m_last - n.pos) > before) { // überschwungen
            dt /= 2;
            if (dt < 1e-4) break;
            continue;
        }
        s = n;
        out += one;
    }
    if (len(m_last - out.last().pos()) > 0.02) out.append({float(m_last.x()), float(m_last.y()), out.last().r});
    taperEnd(out);
    return out;
}

bool Modeler::looksStraight() const {
    const double chord = len(m_last - m_start);
    if (chord < 6 || m_rawLength > chord * 1.35) return false;
    double off = 0;
    for (const Point &p : m_points) off = qMax(off, segmentDistance(p.pos(), m_start, m_last));
    return off < qMax(2.0, chord * 0.12);
}

double Modeler::evenRadius() const {
    double sum = 0;
    for (const Point &p : m_points) sum += p.r;
    double r = m_points.isEmpty() ? m_width / 2 : sum / m_points.size();
    if (m_pen == Highlighter || m_pen == Fineliner) r = m_width / 2;
    else r = qBound(m_width * 0.4, r, m_width * 0.65);
    return r;
}

Points Modeler::line(QPointF a, QPointF b, bool joinA, bool joinB) const {
    const double r = evenRadius();
    Points out;
    const double l = len(b - a);
    const int n = qBound(2, int(l / 0.5), 2000);
    const double tl = qMin(taperLength(), l / 3), from = m_pen == Gel ? 0.45 : 0.8;
    for (int i = 0; i <= n; i++) {
        const double f = double(i) / n, edge = qMin(joinA ? 1 : f, joinB ? 1 : 1 - f) * l;
        const double k = tl > 0 ? from + (1 - from) * smooth(edge / tl) : 1;
        const QPointF p = a + (b - a) * f;
        out.append({float(p.x()), float(p.y()), float(r * k)});
    }
    return out;
}

Points Modeler::simplify(const Points &in, double tol) {
    if (in.size() < 3) return in;
    QVector<bool> keep(in.size(), false);
    keep.first() = keep.last() = true;
    QVector<QPair<int, int>> todo{{0, int(in.size()) - 1}};
    while (!todo.isEmpty()) {
        const auto [a, b] = todo.takeLast();
        double worst = tol;
        int at = -1;
        const QPointF pa = in[a].pos(), pb = in[b].pos();
        const QPointF ab = pb - pa;
        const double l2 = dot(ab, ab);
        for (int i = a + 1; i < b; i++) {
            const double t = l2 > 0 ? qBound(0.0, dot(in[i].pos() - pa, ab) / l2, 1.0) : 0;
            const double e = qMax(len(in[i].pos() - (pa + ab * t)), std::abs(in[i].r - (in[a].r + (in[b].r - in[a].r) * t)) * 1.0);
            if (e > worst) { worst = e; at = i; }
        }
        if (at >= 0) {
            keep[at] = true;
            todo << qMakePair(a, at) << qMakePair(at, b);
        }
    }
    Points out;
    for (int i = 0; i < in.size(); i++) if (keep[i]) out.append(in[i]);
    return out;
}

QPainterPath outline(const Points &in) {
    QPainterPath path;
    path.setFillRule(Qt::WindingFill);
    Points pts;
    for (const Point &p : in)
        if (pts.isEmpty() || len(p.pos() - pts.last().pos()) > 1e-3) pts.append(p);
        else pts.last().r = qMax(pts.last().r, p.r);
    // Alle Teilflächen laufen gleich herum, damit sich Überlappungen nie aufheben
    const auto circle = [&](const Point &p) { path.addEllipse(p.pos(), p.r, p.r); };
    if (pts.isEmpty()) return path;
    circle(pts.first());
    if (pts.size() == 1) return path;
    circle(pts.last());
    const int n = pts.size();
    QVector<QPointF> dir(n - 1);
    for (int i = 0; i + 1 < n; i++) { const QPointF d = pts[i + 1].pos() - pts[i].pos(); dir[i] = d / len(d); }
    QVector<QPointF> left, right;
    const auto flush = [&] {
        if (left.size() >= 2) {
            // Gleicher Umlaufsinn wie addEllipse
            QPolygonF poly(right);
            for (int i = left.size() - 1; i >= 0; i--) poly << left[i];
            double area = 0;
            for (int i = 0; i < poly.size(); i++) {
                const QPointF a = poly[i], b = poly[(i + 1) % poly.size()];
                area += a.x() * b.y() - b.x() * a.y();
            }
            if (area < 0) std::reverse(poly.begin(), poly.end());
            path.moveTo(poly.first());
            for (int i = 1; i < poly.size(); i++) path.lineTo(poly[i]);
            path.closeSubpath();
        }
        left.clear();
        right.clear();
    };
    const auto add = [&](int i, QPointF d) {
        const QPointF o(d.y() * pts[i].r, -d.x() * pts[i].r);
        left << pts[i].pos() + o;
        right << pts[i].pos() - o;
    };
    add(0, dir[0]);
    for (int i = 1; i < n; i++) {
        if (i == n - 1) { add(i, dir[i - 1]); break; }
        const double turn = dot(dir[i - 1], dir[i]);
        QPointF mid = dir[i - 1] + dir[i];
        const double l = len(mid);
        bool fold = turn < 0.8 || l < 1e-6;
        if (!fold) {
            mid /= l;
            const QPointF o(mid.y() * pts[i].r, -mid.x() * pts[i].r);
            // Innenkante liefe rückwärts: enge Kurve bei dickem Strich
            fold = dot(pts[i].pos() + o - left.last(), dir[i - 1]) <= 0 || dot(pts[i].pos() - o - right.last(), dir[i - 1]) <= 0;
        }
        if (fold) { // Knick: Stück beenden, rund weitermachen
            add(i, dir[i - 1]);
            flush();
            circle(pts[i]);
            add(i, dir[i]);
        } else {
            add(i, mid);
        }
    }
    flush();
    return path;
}

QRectF bounds(const Points &pts) {
    QRectF b;
    for (const Point &p : pts) {
        const QRectF r(p.x - p.r, p.y - p.r, qMax(2 * p.r, 1e-3f), qMax(2 * p.r, 1e-3f));
        b = b.isNull() ? r : b.united(r);
    }
    return b;
}

bool hits(const Points &pts, QPointF a, QPointF b, double radius) {
    if (pts.size() == 1) return segmentDistance(pts[0].pos(), a, b) < radius + pts[0].r;
    for (int i = 1; i < pts.size(); i++)
        if (segmentToSegment(pts[i - 1].pos(), pts[i].pos(), a, b) < radius + qMax(pts[i - 1].r, pts[i].r)) return true;
    return false;
}

QVector<Points> cut(const Points &pts, QPointF a, QPointF b, double radius) {
    if (!hits(pts, a, b, radius)) return {pts};
    QVector<Points> out;
    Points run;
    const auto end = [&] {
        if (run.size() >= 2 || (run.size() == 1 && pts.size() == 1)) out << Modeler::simplify(run, 0.004);
        run.clear();
    };
    const auto feed = [&](const Point &p) {
        if (segmentDistance(p.pos(), a, b) < radius + p.r * 0.5) end();
        else run << p;
    };
    feed(pts[0]);
    for (int i = 1; i < pts.size(); i++) {
        const Point &p = pts[i - 1], &q = pts[i];
        const double l = len(q.pos() - p.pos());
        // Gerade Stücke haben kaum Punkte: beim Radierer fein unterteilen
        const int n = segmentToSegment(p.pos(), q.pos(), a, b) < radius + qMax(p.r, q.r) ? qMax(1, int(std::ceil(l / 0.1))) : 1;
        for (int k = 1; k <= n; k++) {
            const float f = float(k) / n;
            feed({p.x + (q.x - p.x) * f, p.y + (q.y - p.y) * f, p.r + (q.r - p.r) * f});
        }
    }
    end();
    return out;
}

// Stellen auf pts (Index + Anteil), an denen q es kreuzt. Dieselbe Linie: nur Stücke, die nicht aneinanderhängen
static void crossings(const Points &pts, const Points &q, QVector<double> *out) {
    const bool self = &pts == &q;
    const QRectF all = bounds(q);
    for (int i = 1; i < pts.size(); i++) {
        const QLineF s(pts[i - 1].pos(), pts[i].pos());
        const QRectF box = QRectF(s.p1(), s.p2()).normalized().adjusted(-1e-3, -1e-3, 1e-3, 1e-3);
        if (!self && !box.intersects(all)) continue;
        for (int k = 1; k < q.size(); k++) {
            if (self && std::abs(k - i) < 2) continue;
            const QPointF c = q[k - 1].pos(), d = q[k].pos();
            if (std::max(c.x(), d.x()) < box.left() || std::min(c.x(), d.x()) > box.right() || std::max(c.y(), d.y()) < box.top() || std::min(c.y(), d.y()) > box.bottom()) continue;
            QPointF at;
            if (s.intersects(QLineF(c, d), &at) == QLineF::BoundedIntersection) *out << i - 1 + len(at - s.p1()) / std::max(1e-9, s.length());
        }
    }
}

QVector<Points> cutToCrossings(const Points &pts, const QVector<const Points *> &others, QPointF a, QPointF b, double radius) {
    if (pts.size() < 2 || !hits(pts, a, b, radius)) return hits(pts, a, b, radius) ? QVector<Points>{} : QVector<Points>{pts};
    QVector<double> at{0, double(pts.size() - 1)};
    crossings(pts, pts, &at);
    for (const Points *o : others) crossings(pts, *o, &at);
    std::sort(at.begin(), at.end());
    const auto point = [&](double t) {
        const int i = std::min(int(t), int(pts.size()) - 2);
        const float f = float(t - i);
        const Point &p = pts[i], &q = pts[i + 1];
        return Point{p.x + (q.x - p.x) * f, p.y + (q.y - p.y) * f, p.r + (q.r - p.r) * f};
    };
    QVector<Points> out;
    Points run;
    for (int k = 1; k < at.size(); k++) {
        if (at[k] - at[k - 1] < 1e-6) continue;
        Points piece{point(at[k - 1])};
        for (int i = int(at[k - 1]) + 1; i < at[k]; i++) piece << pts[i];
        piece << point(at[k]);
        if (hits(piece, a, b, std::max(0.05, radius - piece[0].r))) { // die Kreuzung selbst berührt beide Seiten
            if (run.size() > 1) out << run;
            run.clear();
        } else {
            if (!run.isEmpty()) piece.removeFirst();
            run += piece;
        }
    }
    if (run.size() > 1) out << run;
    return out;
}

} // namespace ink
