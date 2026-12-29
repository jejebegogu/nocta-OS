#include "shape.h"
#include <QtMath>
#include <array>
#include <cmath>

namespace shape {
namespace {
constexpr int kN = 72;        // Stützpunkte rundum
constexpr int kMost = 10;     // Ecken (fünfzackiger Stern als Umriss)
constexpr int kLeast = 4;     // Stützpunkte je Seite
constexpr double kMinSize = 9; // mm, Diagonale: Buchstaben und Ziffern bleiben, wie sie sind

double len(QPointF p) { return std::hypot(p.x(), p.y()); }
double dot(QPointF a, QPointF b) { return a.x() * b.x() + a.y() * b.y(); }
double cross(QPointF a, QPointF b) { return a.x() * b.y() - a.y() * b.x(); }
double deg(QPointF v) { return std::atan2(v.y(), v.x()) * 180 / M_PI; }
QPointF dir(double a) { return {std::cos(a * M_PI / 180), std::sin(a * M_PI / 180)}; }
double off(double a, double step) { return std::remainder(a, step); } // Abstand zum nächsten Vielfachen

struct Line { QPointF p, d; };

QPointF meet(const Line &a, const Line &b, bool *ok) {
    const double c = cross(a.d, b.d);
    if (std::abs(c) < 0.17) { *ok = false; return {}; } // fast parallel: keine Ecke
    return a.p + a.d * (cross(b.p - a.p, b.d) / c);
}

// Offene Enden zusammenführen: was über den Anfang hinausschießt, fällt weg
QVector<QPointF> loop(const ink::Points &pts) {
    QVector<QPointF> p;
    QVector<double> at;
    for (const ink::Point &q : pts) {
        if (!p.isEmpty() && len(q.pos() - p.last()) < 0.05) continue;
        at << (p.isEmpty() ? 0 : at.last() + len(q.pos() - p.last()));
        p << q.pos();
    }
    if (p.size() < 8) return {};
    const QRectF box = QPolygonF(p).boundingRect();
    const double size = std::hypot(box.width(), box.height()), all = at.last();
    if (size < kMinSize || qMin(box.width(), box.height()) < size * 0.12) return {};
    double best = 1e9;
    int from = 0, to = 0;
    for (int i = 0; i < p.size() && at[i] < all * 0.15; i++)
        for (int j = int(p.size()) - 1; j > i && at[j] > all * 0.8; j--)
            // Wegschneiden kostet etwas, sonst rückt ein bloßer Spalt an die falsche Stelle
            if (const double d = len(p[i] - p[j]) + (at[i] + all - at[j]) * 0.15; d < best) { best = d; from = i; to = j; }
    if (len(p[from] - p[to]) > size * 0.2) return {};
    p = p.mid(from, to - from + 1);
    p << p.first();
    double total = 0;
    for (int i = 1; i < p.size(); i++) total += len(p[i] - p[i - 1]);
    if (total > size * 6) return {}; // mehrmals herum, gekritzelt
    QVector<QPointF> out;
    double walked = 0;
    for (int i = 1; i < p.size() && out.size() < kN; i++) {
        const double l = len(p[i] - p[i - 1]);
        while (out.size() < kN && total * out.size() / kN <= walked + l)
            out << p[i - 1] + (p[i] - p[i - 1]) * (l > 0 ? (total * out.size() / kN - walked) / l : 0);
        walked += l;
    }
    while (out.size() < kN) out << p.last();
    return out;
}

// Beste Zerlegung des Rundwegs in n gerade Stücke, für alle n auf einmal
struct Splits {
    explicit Splits(const QVector<QPointF> &p) : m_p(p) {
        m_sum.resize(2 * kN + 1);
        for (int i = 0; i < 2 * kN; i++) {
            const QPointF q = p[i % kN] - p[0];
            const auto &s = m_sum[i];
            m_sum[i + 1] = {s[0] + q.x(), s[1] + q.y(), s[2] + q.x() * q.x(), s[3] + q.x() * q.y(), s[4] + q.y() * q.y()};
        }
        QVector<double> cost(kN * (kN + 1));
        for (int i = 0; i < kN; i++)
            for (int l = kLeast; l <= kN; l++) cost[i * (kN + 1) + l] = fit(i, i + l, nullptr);
        m_error.fill(1e18);
        for (int s = 0; s < kN; s++) {
            std::array<std::array<double, kN + 1>, kMost + 1> f;
            std::array<std::array<int, kN + 1>, kMost + 1> from{};
            for (auto &r : f) r.fill(1e18);
            f[0][0] = 0;
            for (int k = 1; k <= kMost; k++)
                for (int e = k * kLeast; e <= kN; e++)
                    for (int b = (k - 1) * kLeast; b <= e - kLeast; b++)
                        if (const double c = f[k - 1][b] + cost[(s + b) % kN * (kN + 1) + e - b]; c < f[k][e]) { f[k][e] = c; from[k][e] = b; }
            for (int n = 3; n <= kMost; n++) {
                if (f[n][kN] >= m_error[n]) continue;
                m_error[n] = f[n][kN];
                m_cuts[n].resize(n);
                for (int k = n, e = kN; k > 0; k--) m_cuts[n][k - 1] = s + (e = from[k][e]);
            }
        }
    }
    double error(int n) const { return std::sqrt(m_error[n] / kN); }
    QPolygonF corners(int n) const {
        QVector<Line> sides(n);
        for (int i = 0; i < n; i++) {
            const int a = m_cuts[n][i], b = i + 1 < n ? m_cuts[n][i + 1] : m_cuts[n][0] + kN;
            const int trim = qMax(0, (b - a - kLeast) / 6); // runde Ecken sollen die Seite nicht kippen
            fit(a % kN + trim, a % kN + b - a - trim, &sides[i]);
        }
        QPolygonF out;
        bool ok = true;
        for (int i = 0; i < n && ok; i++) out << meet(sides[(i + n - 1) % n], sides[i], &ok);
        if (!ok) return {};
        const QRectF box = QPolygonF(m_p).boundingRect();
        const double far = std::hypot(box.width(), box.height()) * 0.1;
        for (int i = 0; i < n; i++) {
            // Die Hand rundet Ecken ab, spitze am stärksten
            const double open = std::abs(off(deg(out[(i + 1) % n] - out[i]) - deg(out[(i + n - 1) % n] - out[i]), 360)) / 2;
            if (len(out[i] - m_p[m_cuts[n][i] % kN]) > far / qMax(0.4, std::sin(open * M_PI / 180))) return {};
        }
        return out;
    }

private:
    // Summe der Abstandsquadrate der Punkte a…b zu ihrer besten Geraden
    double fit(int a, int b, Line *line) const {
        const int n = b - a + 1;
        std::array<double, 5> s;
        for (int i = 0; i < 5; i++) s[i] = m_sum[qMin(b + 1, 2 * kN)][i] - m_sum[a][i];
        const double mx = s[0] / n, my = s[1] / n;
        const double xx = s[2] - n * mx * mx, xy = s[3] - n * mx * my, yy = s[4] - n * my * my;
        if (line) {
            const double w = 0.5 * std::atan2(2 * xy, xx - yy);
            *line = {m_p[0] + QPointF(mx, my), {std::cos(w), std::sin(w)}};
        }
        return qMax(0.0, (xx + yy) / 2 - std::hypot((xx - yy) / 2, xy));
    }
    QVector<QPointF> m_p;
    QVector<std::array<double, 5>> m_sum;
    std::array<double, kMost + 1> m_error;
    std::array<QVector<int>, kMost + 1> m_cuts;
};

// Ellipse mit gleicher Fläche und gleichen Flächenmomenten
Shape ellipse(const QVector<QPointF> &p, double *error) {
    double a = 0, cx = 0, cy = 0, xx = 0, yy = 0, xy = 0;
    const QPointF o = p[0];
    for (int i = 0; i < p.size(); i++) {
        const QPointF u = p[i] - o, v = p[(i + 1) % p.size()] - o;
        const double c = cross(u, v);
        a += c / 2;
        cx += (u.x() + v.x()) * c / 6;
        cy += (u.y() + v.y()) * c / 6;
        xx += (u.x() * u.x() + u.x() * v.x() + v.x() * v.x()) * c / 12;
        yy += (u.y() * u.y() + u.y() * v.y() + v.y() * v.y()) * c / 12;
        xy += (2 * u.x() * u.y() + u.x() * v.y() + v.x() * u.y() + 2 * v.x() * v.y()) * c / 24;
    }
    *error = 1e9;
    if (std::abs(a) < 1) return {};
    const QPointF m(cx / a, cy / a);
    xx = xx / a - m.x() * m.x();
    yy = yy / a - m.y() * m.y();
    xy = xy / a - m.x() * m.y();
    const double half = (xx + yy) / 2, d = std::hypot((xx - yy) / 2, xy);
    if (half - d <= 0) return {};
    Shape s;
    s.kind = Shape::Ellipse;
    s.center = o + m;
    s.rx = 2 * std::sqrt(half + d);
    s.ry = 2 * std::sqrt(half - d);
    s.angle = 0.5 * std::atan2(2 * xy, xx - yy) * 180 / M_PI;
    double sum = 0;
    for (const QPointF &q : p) {
        const QPointF v = q - s.center, e(dot(v, dir(s.angle)), dot(v, dir(s.angle + 90)));
        const double k = std::hypot(e.x() / s.rx, e.y() / s.ry);
        sum += std::pow((k - 1) / qMax(0.2, k) * len(v), 2);
    }
    *error = std::sqrt(sum / p.size());
    if (s.ry > s.rx * 0.86) { s.rx = s.ry = std::sqrt(s.rx * s.ry); s.angle = 0; } // Kreis
    else if (std::abs(off(s.angle, 90)) < 12) s.angle -= off(s.angle, 90);
    return s;
}

// Fast waagrechte und fast senkrechte Seiten ausrichten
void level(QPolygonF &c, double tolerance) {
    const int n = int(c.size());
    QVector<Line> sides;
    for (int i = 0; i < n; i++) {
        const QPointF a = c[i], b = c[(i + 1) % n];
        const double w = deg(b - a), o = off(w, 90);
        sides << Line{(a + b) / 2, dir(std::abs(o) < tolerance ? w - o : w)};
    }
    QPolygonF out;
    bool ok = true;
    for (int i = 0; i < n && ok; i++) out << meet(sides[(i + n - 1) % n], sides[i], &ok);
    if (ok) c = out;
}

void tidyTriangle(QPolygonF &c) {
    // Grundseite: die, die am ehesten waagrecht liegt
    int b = 0;
    for (int i = 1; i < 3; i++)
        if (std::abs(off(deg(c[(i + 1) % 3] - c[i]), 180)) < std::abs(off(deg(c[(b + 1) % 3] - c[b]), 180))) b = i;
    QPointF &p = c[b], &q = c[(b + 1) % 3], &t = c[(b + 2) % 3];
    if (std::abs(off(deg(q - p), 180)) < 11) p.setY((p.y() + q.y()) / 2), q.setY(p.y());
    const QPointF m = (p + q) / 2, u = (q - p) / len(q - p), up(-u.y(), u.x());
    const double w = len(q - p), side = dot(t - m, u) / w;
    double h = dot(t - m, up);
    if (std::abs(side) < 0.09) { // gleichschenklig, vielleicht gleichseitig
        const double even = std::copysign(w * std::sqrt(3) / 2, h);
        if (std::abs(h / even - 1) < 0.1) h = even;
        t = m + up * h;
    } else if (std::abs(std::abs(side) - 0.5) < 0.09) { // rechter Winkel an der Grundseite
        t = (side < 0 ? p : q) + up * h;
    } else {
        level(c, 7);
    }
}

void tidyQuad(QPolygonF &c) {
    QPointF e[4];
    for (int i = 0; i < 4; i++) e[i] = c[(i + 1) % 4] - c[i];
    const QPointF m = (c[0] + c[1] + c[2] + c[3]) / 4;
    double skew = 0;
    for (int i = 0; i < 4; i++) skew = qMax(skew, std::abs(off(deg(e[(i + 1) % 4]) - deg(e[i]) - 90, 180)));
    const auto box = [&](double w, double h, double a) {
        const QPointF u = dir(a) * w / 2, v = dir(a + 90) * h / 2;
        c = {m - u - v, m + u - v, m + u + v, m - u + v};
    };
    if (skew < 17) {
        // Richtung aus allen Seiten, lange zählen mehr
        QPointF sum;
        for (const QPointF &s : e) sum += dir(deg(s) * 4) * len(s);
        double a = deg(sum) / 4;
        const double w = (std::abs(dot(e[0], dir(a))) + std::abs(dot(e[2], dir(a)))) / 2, h2 = (std::abs(dot(e[1], dir(a))) + std::abs(dot(e[3], dir(a)))) / 2;
        const double w2 = (std::abs(dot(e[0], dir(a + 90))) + std::abs(dot(e[2], dir(a + 90)))) / 2, h = (std::abs(dot(e[1], dir(a + 90))) + std::abs(dot(e[3], dir(a + 90)))) / 2;
        double x = w > w2 ? w : h2, y = w > w2 ? h : w2;
        if (qMin(x, y) > 0.9 * qMax(x, y)) x = y = std::sqrt(x * y); // Quadrat
        if (std::abs(off(a, 90)) < 10) a -= off(a, 90);
        else if (std::abs(off(a - 45, 90)) < 7) a -= off(a - 45, 90);
        return box(x, y, a);
    }
    // Raute mit senkrechten Diagonalen
    const QPointF d = c[2] - c[0], f = c[3] - c[1];
    const double sides = qMin(qMin(len(e[0]), len(e[1])), qMin(len(e[2]), len(e[3]))) / qMax(qMax(len(e[0]), len(e[1])), qMax(len(e[2]), len(e[3])));
    if (sides > 0.8 && std::abs(off(deg(d), 90)) < 10 && std::abs(off(deg(f), 90)) < 10) {
        const QPointF u = dir(deg(d) - off(deg(d), 90)) * len(d) / 2, v = dir(deg(f) - off(deg(f), 90)) * len(f) / 2;
        c = {m - u, m - v, m + u, m + v};
        return;
    }
    if (std::abs(off(deg(e[0]) - deg(e[2]), 180)) < 11 && std::abs(off(deg(e[1]) - deg(e[3]), 180)) < 11) { // Parallelogramm
        const QPointF u = (e[0] - e[2]) / 2, v = (e[1] - e[3]) / 2;
        c = {m - (u + v) / 2, m + (u - v) / 2, m + (u + v) / 2, m - (u - v) / 2};
    }
    level(c, 9);
}

void tidyMany(QPolygonF &c) {
    const int n = int(c.size());
    QPointF m;
    for (const QPointF &p : std::as_const(c)) m += p / n;
    double r = 0, turn = 0;
    for (const QPointF &p : std::as_const(c)) r += len(p - m) / n;
    QVector<double> turns;
    for (int i = 0; i < n; i++) {
        turns << std::remainder(deg(c[(i + 1) % n] - m) - deg(c[i] - m), 360);
        turn += turns.last() / n;
    }
    bool even = true;
    for (int i = 0; i < n; i++) even &= std::abs(len(c[i] - m) / r - 1) < 0.2 && std::abs(turns[i] - turn) < 0.3 * 360 / n;
    if (!even) return level(c, 7);
    // Regelmäßig; auch das Pentagramm, dort springt jede Ecke um 144°
    QPointF sum;
    for (int i = 0; i < n; i++) sum += dir(deg(c[i] - m) - i * turn);
    double a = deg(sum);
    const double grid = 360.0 / n;
    const double tip = off(a + 90, grid), flat = off(a + 90 + grid / 2, grid); // Spitze oben oder Seite oben
    if (std::abs(tip) < 9 && std::abs(tip) <= std::abs(flat)) a -= tip;
    else if (std::abs(flat) < 9) a -= flat;
    for (int i = 0; i < n; i++) c[i] = m + dir(a + i * turn) * r;
}
} // namespace

Shape Shape::scaled(double k) const {
    Shape s = *this;
    s.rx *= k;
    s.ry *= k;
    for (QPointF &p : s.corners) p = center + (p - center) * k;
    return s;
}

Shape recognize(const ink::Points &pts) {
    const QVector<QPointF> p = loop(pts);
    if (p.isEmpty()) return {};
    const QRectF box = QPolygonF(p).boundingRect();
    const double size = std::hypot(box.width(), box.height());
    double round = 0;
    Shape best = ellipse(p, &round);
    round /= size;
    double score = round + 0.021;
    if (round > 0.06) best = {};
    const Splits splits(p);
    QPolygonF corners;
    for (int n = 3; n <= kMost; n++) {
        const double e = splits.error(n) / size, s = e + 0.005 * n;
        if (e > 0.03 || (best.kind || !corners.isEmpty() ? s >= score : false)) continue;
        const QPolygonF c = splits.corners(n);
        if (c.isEmpty()) continue;
        score = s;
        corners = c;
        best = {};
        best.kind = Shape::Polygon;
    }
    if (best.kind != Shape::Polygon) return best;
    const int n = int(corners.size());
    if (n == 3) tidyTriangle(corners);
    else if (n == 4) tidyQuad(corners);
    else tidyMany(corners);
    best.corners = corners;
    best.center = corners.boundingRect().center();
    return best;
}

ink::Points trace(const Shape &s, double r) {
    ink::Points out;
    const auto add = [&](QPointF p) { out.append({float(p.x()), float(p.y()), float(r)}); };
    if (s.kind == Shape::Ellipse) {
        const int n = qBound(48, int(2 * M_PI * qMax(s.rx, s.ry) / 0.6), 720);
        for (int i = 0; i <= n; i++) {
            const QPointF e = dir(360.0 * (i % n) / n - 90);
            add(s.center + dir(s.angle) * e.x() * s.rx + dir(s.angle + 90) * e.y() * s.ry);
        }
    } else if (s.kind == Shape::Polygon) {
        for (int i = 0; i < s.corners.size(); i++) {
            const QPointF a = s.corners[i], b = s.corners[(i + 1) % s.corners.size()];
            const int n = qBound(1, int(len(b - a) / 0.5), 1000);
            for (int k = 0; k < n; k++) add(a + (b - a) * k / n);
        }
        add(s.corners.first());
    }
    return out;
}

QVector<QPointF> anchors(const ink::Points &pts) {
    ink::Points flat = pts;
    for (ink::Point &p : flat) p.r = 0;
    flat = ink::Modeler::simplify(flat, 0.04);
    if (flat.size() < 2 || flat.size() > kMost + 1) return {};
    QVector<QPointF> out;
    for (int i = 0; i < flat.size(); i++) {
        if (i && len(flat[i].pos() - flat[i - 1].pos()) < 3) return {};
        out << flat[i].pos();
    }
    return out;
}

} // namespace shape
