#include "dice.h"
#include "recognize.h"
#include <QLocale>
#include <cmath>

namespace dice {
namespace {
constexpr int kPerRow = 8;
constexpr double kChip = 0.92, kStep = 1.06, kGap = 0.4; // in Höhen der Summe

QPainterPath shape(int sides, const QRectF &r) {
    const auto polygon = [&](int n, double from, double k = 1) {
        QPolygonF g;
        for (int i = 0; i < n; i++) {
            const double a = (from + 360. * i / n) * M_PI / 180;
            g << r.center() + QPointF(std::cos(a), std::sin(a)) * r.width() / 2 * k;
        }
        QPainterPath p;
        p.addPolygon(g);
        p.closeSubpath();
        return p;
    };
    QPainterPath p;
    switch (sides) {
    case 4: return polygon(3, -90, 1.14).translated(0, r.height() * 0.08);
    case 6: p.addRoundedRect(r.adjusted(r.width() * .08, r.width() * .08, -r.width() * .08, -r.width() * .08), r.width() * .16, r.width() * .16); return p;
    case 8: return polygon(4, -90, 1.08);
    case 10: case 100: { // Drachen
        const double w = r.width();
        p.addPolygon(QPolygonF{r.center() + QPointF(0, -w * .54), r.center() + QPointF(w * .5, w * .1), r.center() + QPointF(0, w * .5), r.center() + QPointF(-w * .5, w * .1)});
        p.closeSubpath();
        return p;
    }
    case 12: return polygon(5, -90, 1.06);
    case 20: return polygon(6, -90, 1.04);
    default: p.addEllipse(r.adjusted(r.width() * .04, r.width() * .04, -r.width() * .04, -r.width() * .04)); return p;
    }
}
} // namespace

bool comma() {
    const QByteArray lang = qgetenv("NOCTA_LANG");
    return lang.isEmpty() ? QLocale().decimalPoint() == QStringLiteral(",") : lang.startsWith("de");
}

calc::Result replay(const QString &line, const QVector<int> &rolls) {
    int i = 0;
    return calc::evaluate(line, [&](int sides) { return i < rolls.size() ? qBound(1, rolls[i++], sides) : 1; });
}

QVector<int> rollsOf(const calc::Result &r) {
    QVector<int> out;
    for (const calc::Dice &d : r.dice) out << d.rolls;
    return out;
}

QString total(const Element &e) {
    const calc::Result r = replay(e.dice, e.rolls);
    return r.ok ? calc::number(r.values[0], comma()) : QStringLiteral("?");
}

double writtenWidth(const QString &text, double H) {
    double w = 0;
    for (QChar c : text) w += recognize::glyph(c).width + 0.14;
    return qMax(0.0, w - 0.14) * H;
}

QVector<ink::Points> written(const QString &text, QPointF at, double H, double radius) {
    QVector<ink::Points> out;
    int seed = 0;
    for (QChar c : text) {
        const recognize::Glyph g = recognize::glyph(c);
        const double lean = 0.03 * std::sin(++seed * 2.3), drop = 0.018 * std::sin(seed * 4.1); // nicht wie gedruckt
        for (const recognize::Line &l : g.lines) {
            // Catmull-Rom durch die Stützpunkte, Dicke atmet leicht wie Gelstift
            ink::Points pts;
            const int n = int(l.size());
            for (int i = 0; i + 1 < n || (i == 0 && n == 1); i++) {
                const QPointF a = l[qMax(0, i - 1)], b = l[i], d = l[qMin(n - 1, i + 1)], e = l[qMin(n - 1, i + 2)];
                const int steps = n > 12 ? 2 : 8;
                for (int k = 0; k < steps; k++) {
                    const double t = double(k) / steps;
                    const QPointF q = 0.5 * (2 * b + (d - a) * t + (2 * a - 5 * b + 4 * d - e) * t * t + (3 * b - a - 3 * d + e) * t * t * t);
                    const double down = std::abs((d - b).y()) / qMax(1e-6, std::hypot((d - b).x(), (d - b).y()));
                    pts << ink::Point{float(at.x() + (q.x() - (q.y() - 0.5) * lean) * H), float(at.y() + (q.y() + drop) * H), float(radius * (0.82 + 0.3 * down))};
                }
            }
            const QPointF z = l.last();
            pts << ink::Point{float(at.x() + (z.x() - (z.y() - 0.5) * lean) * H), float(at.y() + (z.y() + drop) * H), float(radius * 0.7)};
            out << pts;
        }
        at.rx() += (g.width + 0.14) * H;
    }
    return out;
}

QSizeF size(const QString &line, const QVector<int> &rolls, double H) {
    const calc::Result r = replay(line, rolls);
    const int n = int(rolls.size());
    const double text = r.ok ? writtenWidth(calc::number(r.values[0], comma()), 1) : 0.6;
    const int rows = qMax(1, (n + kPerRow - 1) / kPerRow);
    return QSizeF(text + kGap + qMin(n, kPerRow) * kStep, rows * kStep) * H;
}

double heightOf(const Element &e) { return e.size.height() / size(e.dice, e.rolls, 1).height(); }

void paint(QPainter &p, const Element &e) {
    const calc::Result r = replay(e.dice, e.rolls);
    if (!r.ok) return;
    const double H = heightOf(e);
    const QString text = calc::number(r.values[0], comma());
    const QPointF at(-e.size.width() / 2, -e.size.height() / 2);
    const QColor ink = QColor::fromRgb(e.color);
    p.setRenderHint(QPainter::Antialiasing);
    for (const ink::Points &s : written(text, at + QPointF(0, H * 0.03), H, H * 0.045)) p.fillPath(makeStroke(ink::Gel, e.color, s)->path(), ink);
    const double left = at.x() + writtenWidth(text, H) + kGap * H;
    int i = 0;
    for (const calc::Dice &d : r.dice)
        for (int v : d.rolls) {
            const QRectF box(left + (i % kPerRow) * kStep * H, at.y() + (i / kPerRow) * kStep * H + (kStep - kChip) / 2 * H, kChip * H, kChip * H);
            i++;
            const QPainterPath s = shape(d.sides, box);
            const bool best = v == d.sides, worst = v == 1; // höchster und niedrigster Wurf fallen auf
            QColor fill = best ? QColor(0x2a, 0x9d, 0x8f) : worst ? QColor(0xd9, 0x5d, 0x4e) : ink;
            const QColor line = best || worst ? fill : ink;
            fill.setAlphaF(best || worst ? 0.26 : 0.08);
            p.setBrush(fill);
            p.setPen(QPen(line, H * 0.045, d.minus ? Qt::DashLine : Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
            p.drawPath(s);
            const QString n = QString::number(v);
            const double h = H * (n.size() > 2 ? 0.26 : d.sides == 4 ? 0.34 : n.size() > 1 ? 0.38 : 0.46), w = writtenWidth(n, h);
            const QPointF c = box.center() + QPointF(0, d.sides == 4 ? H * 0.09 : 0);
            const QColor num = QColor::fromRgb(e.color);
            for (const ink::Points &g : written(n, c - QPointF(w / 2, h / 2), h, H * 0.034)) p.fillPath(makeStroke(ink::Gel, e.color, g)->path(), num);
        }
}

} // namespace dice
