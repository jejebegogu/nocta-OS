#include "light.h"
#include <QHash>
#include <QPainter>
#include <QSet>
#include <algorithm>
#include <cmath>

QList<QLineF> blockers(const Map &m) {
    QList<QLineF> out;
    for (const Wall &w : m.walls) {
        const QLineF l(w.x1, w.y1, w.x2, w.y2);
        QList<QPair<double, double>> gaps;
        for (const Door &d : m.doors) if (d.wall == w.id && d.open) gaps << qMakePair(qMin(d.a, d.b), qMax(d.a, d.b));
        std::sort(gaps.begin(), gaps.end());
        double at = 0;
        for (const auto &g : gaps) {
            if (g.first > at + 1e-6) out << QLineF(l.pointAt(at), l.pointAt(g.first));
            at = qMax(at, g.second);
        }
        if (at < 1 - 1e-6) out << QLineF(l.pointAt(at), l.p2());
    }
    return out;
}

QPolygonF visible(const QPointF &from, double reach, const QList<QLineF> &all) {
    QList<QLineF> near;
    for (const QLineF &w : all) {
        const QPointF d = w.p2() - w.p1(), f = from - w.p1();
        const double len = QPointF::dotProduct(d, d);
        if (len < 1e-9) continue;
        const double t = qBound(0.0, QPointF::dotProduct(f, d) / len, 1.0);
        if (QLineF(from, w.p1() + d * t).length() <= reach) near << w;
    }
    QList<double> angles;
    for (int i = 0; i < 180; ++i) angles << -M_PI + i * M_PI / 90;
    for (const QLineF &w : near)
        for (const QPointF &p : {w.p1(), w.p2()}) { // knapp daneben, damit der Strahl hinter die Ecke fällt
            const double a = std::atan2(p.y() - from.y(), p.x() - from.x());
            for (const double e : {-1e-4, 0.0, 1e-4}) angles << std::remainder(a + e, 2 * M_PI);
        }
    std::sort(angles.begin(), angles.end());
    QPolygonF out;
    for (const double a : angles) {
        const double dx = std::cos(a), dy = std::sin(a);
        double best = reach;
        for (const QLineF &w : near) {
            const double ex = w.dx(), ey = w.dy(), det = ex * dy - ey * dx;
            if (std::abs(det) < 1e-12) continue;
            const double px = w.x1() - from.x(), py = w.y1() - from.y();
            const double t = (ex * py - ey * px) / det, u = (dx * py - dy * px) / det;
            if (t > 1e-6 && u >= -1e-6 && u <= 1 + 1e-6) best = qMin(best, t); // u auf der Wand: Ecken sind dicht
        }
        out << QPointF(from.x() + dx * best, from.y() + dy * best);
    }
    return out;
}

QPolygonF outline(const QList<QLineF> &walls, double tol) {
    // Knoten: Enden, Kreuzungen und T-Stücke, nahe Punkte gelten als einer
    QList<QPointF> pts;
    const auto node = [&](const QPointF &p) {
        for (int i = 0; i < pts.size(); ++i) if (QLineF(pts[i], p).length() <= tol) return i;
        pts << p;
        return int(pts.size()) - 1;
    };
    for (const QLineF &w : walls) { node(w.p1()); node(w.p2()); }
    for (int i = 0; i < walls.size(); ++i)
        for (int k = i + 1; k < walls.size(); ++k) {
            QPointF x;
            if (walls[i].intersects(walls[k], &x) == QLineF::BoundedIntersection) node(x);
        }
    QHash<int, QSet<int>> next;
    for (const QLineF &w : walls) {
        const double len = w.length();
        if (len < 1e-6) continue;
        QList<QPair<double, int>> on;
        for (int i = 0; i < pts.size(); ++i) {
            const double t = QPointF::dotProduct(pts[i] - w.p1(), w.p2() - w.p1()) / (len * len);
            if (t * len >= -tol && (t - 1) * len <= tol && QLineF(pts[i], w.pointAt(t)).length() <= tol) on << qMakePair(t, i);
        }
        std::sort(on.begin(), on.end());
        for (int i = 1; i < on.size(); ++i) if (on[i].second != on[i - 1].second) { next[on[i].second] << on[i - 1].second; next[on[i - 1].second] << on[i].second; }
    }
    for (bool again = true; again;) { // lose Enden gehören nicht zum Raum
        again = false;
        for (const int i : next.keys())
            if (next[i].size() == 1) { const int k = *next[i].begin(); next[k].remove(i); next.remove(i); if (next[k].isEmpty()) next.remove(k); again = true; break; }
    }
    QPolygonF best;
    double most = 0;
    QSet<int> seen;
    while (true) { // je zusammenhängendes Stück vom linken Rand aus außen herum
        int start = -1;
        for (const int i : next.keys()) if (!seen.contains(i) && (start < 0 || pts[i].x() < pts[start].x() || (pts[i].x() == pts[start].x() && pts[i].y() < pts[start].y()))) start = i;
        if (start < 0) break;
        QList<int> todo{start};
        while (!todo.isEmpty()) { const int i = todo.takeLast(); if (seen.contains(i)) continue; seen << i; for (const int k : next[i]) todo << k; }
        QPolygonF poly;
        int at = start;
        double dir = M_PI; // wir kommen von links
        for (int step = 0; step < 4 * pts.size() + 8; ++step) {
            poly << pts[at];
            int to = -1;
            double turn = 1e9;
            for (const int k : next[at]) {
                const double a = std::atan2(pts[k].y() - pts[at].y(), pts[k].x() - pts[at].x());
                double d = std::fmod(a - dir + 4 * M_PI, 2 * M_PI);
                if (d < 1e-9) d = 2 * M_PI; // zurück nur, wenn es nichts anderes gibt
                if (d < turn) { turn = d; to = k; }
            }
            if (to < 0) break;
            dir = std::atan2(pts[at].y() - pts[to].y(), pts[at].x() - pts[to].x());
            at = to;
            if (at == start) break;
        }
        double area = 0;
        for (int i = 0; i < poly.size(); ++i) { const QPointF &a = poly[i], &b = poly[(i + 1) % poly.size()]; area += a.x() * b.y() - b.x() * a.y(); }
        if (std::abs(area) / 2 > most) { most = std::abs(area) / 2; best = poly; }
    }
    return most > tol * tol ? best : QPolygonF();
}

bool reveal(Map *m, const QList<QPair<QPointF, double>> &eyes) {
    bool any = false;
    for (const Layer &l : std::as_const(m->layers)) any |= l.kind == "fog" && l.light;
    if (!any || eyes.isEmpty()) return false;
    const QList<QLineF> walls = blockers(*m);
    QList<QPolygonF> seen;
    for (const auto &e : eyes) if (e.second > 0) seen << visible(e.first, e.second, walls);
    const double k = m->fogScale();
    for (Layer &l : m->layers) {
        if (l.kind != "fog" || !l.light) continue;
        QPainter p(&l.mask);
        p.setRenderHint(QPainter::Antialiasing);
        p.scale(k, k);
        p.setPen(QPen(Qt::black, 1.5 / k)); // bis an die Wand heran, sonst bleibt ein Saum
        p.setBrush(Qt::black);
        for (const QPolygonF &s : seen) p.drawPolygon(s);
    }
    return true;
}
