#include "recognize.h"
#include <QFile>
#include <QHash>
#include <QLineF>
#include <algorithm>
#include <cmath>
#include <cstring>

namespace recognize {
namespace {

const QString kClasses = QStringLiteral("0123456789+-x*:÷/()=<>dw,?SKTNL");
// Ganze Wörter als ein Zeichen, so verwechselt sie niemand mit 5, 1 oder 0
QString wordOf(QChar c) {
    static const QHash<QChar, QString> words{{'S', "sin"}, {'K', "cos"}, {'T', "tan"}, {'N', "ln"}, {'L', "log"}};
    return words.value(c);
}
constexpr int N = 28;
constexpr float kBox = 20, kInk = 1.6f;
constexpr double kNever = -30;

struct Layer { int in, out, k; QVector<float> w, b; }; // k: Kantenlänge des Filters, 0 = voll verbunden

struct Net {
    QVector<Layer> layers;
    Net() {
        QFile f(QStringLiteral(":/symbols.net"));
        if (!f.open(QIODevice::ReadOnly)) return;
        const QByteArray d = f.readAll();
        const int classes = int(kClasses.size());
        QVector<Layer> l{{1, 16, 5, {}, {}}, {16, 32, 3, {}, {}}, {32, 48, 3, {}, {}}, {3 * 3 * 48, 96, 0, {}, {}}, {96, classes, 0, {}, {}}};
        qsizetype at = 0;
        for (Layer &x : l) {
            const qsizetype n = qsizetype(x.in) * x.out * qMax(1, x.k * x.k);
            if (at + 4 + n + 4 * x.out > d.size()) return;
            float s;
            std::memcpy(&s, d.constData() + at, 4);
            at += 4;
            x.w.resize(n);
            for (qsizetype i = 0; i < n; i++) x.w[i] = s * float(qint8(d[at + i]));
            at += n;
            x.b.resize(x.out);
            std::memcpy(x.b.data(), d.constData() + at, size_t(4 * x.out));
            at += 4 * x.out;
        }
        if (at == d.size()) layers = l;
    }
};
const Net &net() {
    static const Net n;
    return n;
}

// Faltung mit Rand 0, dann das Größte je 2 × 2
QVector<float> convolve(const Layer &l, const QVector<float> &x, int side) {
    const int half = l.k / 2, small = side / 2;
    QVector<float> out(small * small * l.out, 0.f), row(l.out);
    for (int y = 0; y < small * 2; y++)
        for (int c = 0; c < small * 2; c++) {
            row = l.b;
            for (int ky = 0; ky < l.k; ky++) {
                const int yy = y + ky - half;
                if (yy < 0 || yy >= side) continue;
                for (int kx = 0; kx < l.k; kx++) {
                    const int xx = c + kx - half;
                    if (xx < 0 || xx >= side) continue;
                    const float *w = l.w.constData() + (ky * l.k + kx) * l.in * l.out;
                    const float *v = x.constData() + (yy * side + xx) * l.in;
                    for (int i = 0; i < l.in; i++, w += l.out) {
                        if (v[i] == 0) continue;
                        for (int o = 0; o < l.out; o++) row[o] += v[i] * w[o];
                    }
                }
            }
            float *t = out.data() + ((y / 2) * small + c / 2) * l.out;
            for (int o = 0; o < l.out; o++) t[o] = std::max(t[o], row[o]); // beginnt bei 0: zugleich ReLU
        }
    return out;
}

QVector<float> dense(const Layer &l, const QVector<float> &x) {
    QVector<float> out = l.b;
    for (int i = 0; i < l.in; i++) {
        if (x[i] == 0) continue;
        const float *w = l.w.constData() + i * l.out;
        for (int o = 0; o < l.out; o++) out[o] += x[i] * w[o];
    }
    return out;
}

QRectF boxOf(const QVector<Line> &strokes) {
    double l = 1e18, t = 1e18, r = -1e18, b = -1e18;
    for (const Line &s : strokes)
        for (const QPointF &p : s) { l = std::min(l, p.x()); r = std::max(r, p.x()); t = std::min(t, p.y()); b = std::max(b, p.y()); }
    return {QPointF(l, t), QPointF(r, b)};
}

// Dieselbe Formel wie raster() in training/train.py
QVector<float> raster(const QVector<Line> &strokes) {
    const QRectF box = boxOf(strokes);
    const double k = kBox / std::max({1e-6, box.width(), box.height()});
    QVector<float> best(N * N, 1e9f);
    for (const Line &s : strokes)
        for (int i = 0; i < s.size(); i++) {
            const QPointF a = (s[qMax(0, i - 1)] - box.center()) * k + QPointF(N / 2., N / 2.), b = (s[i] - box.center()) * k + QPointF(N / 2., N / 2.);
            const QPointF d = b - a;
            const double len = QPointF::dotProduct(d, d);
            const int x0 = qMax(0, int(std::min(a.x(), b.x()) - 2.5)), x1 = qMin(N - 1, int(std::max(a.x(), b.x()) + 2.5));
            const int y0 = qMax(0, int(std::min(a.y(), b.y()) - 2.5)), y1 = qMin(N - 1, int(std::max(a.y(), b.y()) + 2.5));
            for (int y = y0; y <= y1; y++)
                for (int x = x0; x <= x1; x++) {
                    const QPointF p(x + 0.5, y + 0.5);
                    const double t = len > 0 ? qBound(0., QPointF::dotProduct(p - a, d) / len, 1.) : 0;
                    const QPointF q = p - a - d * t;
                    float &v = best[y * N + x];
                    v = std::min(v, float(QPointF::dotProduct(q, q)));
                }
        }
    for (float &v : best) v = qBound(0.f, kInk - std::sqrt(v), 1.f);
    return best;
}

Line arc(double cx, double cy, double rx, double ry, double from, double to) {
    Line l;
    for (int i = 0; i <= 28; i++) {
        const double a = (from + (to - from) * i / 28) * M_PI / 180;
        l << QPointF(cx + rx * std::cos(a), cy + ry * std::sin(a));
    }
    return l;
}
Line operator&(Line a, const Line &b) { return a << b; }

// Passt die Größe zum Zeichen? H ist die Höhe der Ziffern, mid die Mitte der Zeile
double fit(QChar c, const QRectF &b, double H, double mid) {
    const double h = b.height() / H, w = b.width() / H, y = (b.center().y() - mid) / H;
    if (c == '-') return h > 0.4 || w < 0.18 || std::abs(y) > 0.5 ? -5 : 0;
    if (c == '=') return h > 0.75 || w < 0.2 || w < h * 0.6 || std::abs(y) > 0.5 ? -5 : 0;
    if (c == ',') return h > 0.55 || w > 0.4 || y < 0.12 ? -7 : 0;
    if (c == ':') return h < 0.15 || w > 0.3 ? -5 : 0;
    if (QStringLiteral("+x*÷<>w").contains(c)) return h < 0.18 || std::max(w, h) < 0.25 ? -5 : 0;
    if (!wordOf(c).isEmpty()) return h < 0.3 || w < 0.45 || w > 2.3 || w < h * (c == 'N' || c == 'L' ? 0.4 : 0.8) ? -8 : 0;
    if (y < -0.27 && h < 0.8) return -4; // hochgestellt
    if (y > 0.22 && h < 0.8 && QStringLiteral("1/()").contains(c)) return -4; // hängt unter der Zeile: eher ein Komma
    return h < 0.45 ? -7 : 0; // Ziffern, Klammern, /, d
}

// Kreuzt a den Strich b mitten drin? So sitzt der Stiel in der 4, ein Komma nie in einer Ziffer
bool crosses(const Line &a, const Line &b) {
    for (int i = 1; i < a.size(); i++)
        for (int k = 1; k < b.size(); k++)
            if (QLineF(a[i - 1], a[i]).intersects(QLineF(b[k - 1], b[k]), nullptr) == QLineF::BoundedIntersection) return true;
    return false;
}

// Ein Komma darf lang und schräg sein. Das Netz sieht nur die Form und hält es dann für 1 oder /, die Lage verrät es:
// Es beginnt um die Mitte der Ziffer daneben und reicht unter die Zeile.
bool hangs(const Line &l, const QRectF &b, double H, double mid) {
    if (l.size() < 2 || std::max(b.width(), b.height()) < H * 0.16 || b.height() > H * 0.85 || b.width() > std::max(b.height() * 0.8, H * 0.2)) return false;
    if (b.center().y() < mid + H * 0.25 || b.top() < mid - H * 0.12 || b.bottom() < mid + H * 0.4) return false;
    double all = 0;
    for (int i = 1; i < l.size(); i++) all += std::hypot(l[i].x() - l[i - 1].x(), l[i].y() - l[i - 1].y());
    return all < 1.45 * std::hypot(b.width(), b.height()) + H * 0.05;
}

// Was hintereinander keinen Sinn ergibt, war wohl anders gemeint: 110 statt //0, 634 statt (34
double follows(const QString &before, const QString &now) {
    static const QString ops = QStringLiteral("+*:÷/"); // x kann auch die Unbekannte sein
    if (before.isEmpty() || now.isEmpty()) return 0;
    const QChar a = before.back(), b = now[0];
    if (a.isLetter() && a != 'd' && a != 'w' && a != 'x') return b.isDigit() ? -3 : b == '(' || b.unicode() > 0xff || b == QChar(0xb2) || b == QChar(0xb9) || b == QChar(0xb3) ? 0 : -6;
    if (a == ',' && !b.isDigit()) return -4;
    if (now.size() != 1) return 0;
    const bool open = ops.contains(a) || QStringLiteral("-(<").contains(a);
    if (open && (ops.contains(b) || QStringLiteral("=)").contains(b))) return -4;
    if (b == '(' && a.isDigit()) return -1.5;
    if (a == ')' && b.isDigit()) return -1.5;
    if ((a == 'd' || a == 'w') && !b.isDigit()) return -3;
    return 0;
}

} // namespace

QString classes() { return kClasses; }

QString Reading::text() const {
    QString t;
    for (const Symbol &s : symbols) t += s.text;
    return t;
}

bool pointed(const Line &l, int dir) {
    if (l.size() < 3) return false;
    int tip = 0;
    double before = 0, all = 0;
    for (int i = 1; i < l.size(); i++) {
        all += std::hypot(l[i].x() - l[i - 1].x(), l[i].y() - l[i - 1].y());
        if (l[i].x() * dir > l[tip].x() * dir) { tip = i; before = all; }
    }
    const QRectF b = boxOf({l});
    const QPointF s = l.first(), t = l[tip], e = l.last();
    const auto away = [](QPointF p, QPointF q) { return std::hypot(p.x() - q.x(), p.y() - q.y()); };
    if (before < all * 0.2 || before > all * 0.8 || b.width() < b.height() * 0.35 || b.height() < b.width() * 0.25) return false;
    if (std::min((t.x() - s.x()) * dir, (t.x() - e.x()) * dir) < b.width() * (dir < 0 ? 0.4 : 0.3)) return false;
    if (std::abs(s.y() - e.y()) < std::max(b.width(), b.height()) * 0.3) return false;
    if (dir < 0 && t.y() > b.top() + b.height() * 0.8) return false; // erster Strich einer 4
    return all < 1.25 * (away(s, t) + away(t, e));
}

static QVector<float> classifyNow(const QVector<Line> &strokes) {
    const Net &n = net();
    if (n.layers.isEmpty()) return QVector<float>(kClasses.size(), -std::log(float(kClasses.size())));
    QVector<float> x = raster(strokes);
    int side = N;
    for (int i = 0; i < 3; i++, side /= 2) x = convolve(n.layers[i], x, side);
    x = dense(n.layers[3], x);
    for (float &v : x) v = std::max(0.f, v);
    x = dense(n.layers[4], x);
    const float top = *std::max_element(x.cbegin(), x.cend());
    float sum = 0;
    for (float v : std::as_const(x)) sum += std::exp(v - top);
    for (float &v : x) v = v - top - std::log(sum);
    return x;
}

// Dieselben Striche kommen in mehreren Lesarten vor. Gleiche Punkte liegen im selben Speicher, solange formula() läuft.
QHash<QVector<quintptr>, QVector<float>> *&seen() {
    static thread_local QHash<QVector<quintptr>, QVector<float>> *cache = nullptr;
    return cache;
}

QVector<float> classify(const QVector<Line> &strokes) {
    if (!seen()) return classifyNow(strokes);
    QVector<quintptr> key;
    for (const Line &l : strokes) key << quintptr(l.constData());
    const auto it = seen()->constFind(key);
    return it != seen()->cend() ? *it : *seen()->insert(key, classifyNow(strokes));
}
Memory::Memory() : before(seen()) { if (!before) seen() = &cache; }
Memory::~Memory() { seen() = before; }

QVector<Reading> read(const QVector<Input> &strokes, double H, int most) {
    const int n = int(strokes.size());
    QVector<int> order(n);
    QVector<QRectF> boxes(n);
    QVector<double> tall;
    double top = 1e18, bottom = -1e18;
    for (int i = 0; i < n; i++) {
        order[i] = i;
        boxes[i] = boxOf({strokes[i].points});
        if (boxes[i].height() > H * 0.55) { top = std::min(top, boxes[i].center().y()); bottom = std::max(bottom, boxes[i].center().y()); tall << boxes[i].center().y(); }
    }
    if (tall.isEmpty()) for (const QRectF &b : std::as_const(boxes)) tall << b.center().y();
    std::nth_element(tall.begin(), tall.begin() + tall.size() / 2, tall.end());
    const double mid = tall.isEmpty() ? 0 : tall[tall.size() / 2];
    std::sort(order.begin(), order.end(), [&](int a, int b) { return boxes[a].center().x() < boxes[b].center().x(); });

    // Kommas nach ihrer Lage, gemessen an den nächsten Ziffern: Zeilen laufen gern schräg
    QVector<bool> comma(n), touching(n); // zusammen mit dem Strich daneben sähe es wie eine 4 aus
    for (int i = 0; i < n; i++) {
        if (!strokes[i].fixed.isEmpty() || strokes[i].points.isEmpty()) continue;
        QVector<std::pair<double, double>> close;
        for (int k = 0; k < n; k++)
            if (k != i && boxes[k].height() > H * 0.6) close << std::pair{std::abs(boxes[k].center().x() - boxes[i].center().x()), boxes[k].center().y()};
        std::sort(close.begin(), close.end());
        if (close.isEmpty() || close[0].first > H * 1.3) continue;
        const double here = close.size() > 1 && close[1].first < H * 1.6 ? (close[0].second + close[1].second) / 2 : close[0].second;
        if (!hangs(strokes[i].points, boxes[i], H, here)) continue;
        comma[i] = true;
        for (int k = 0; k < n && comma[i]; k++)
            if (k != i && strokes[k].fixed.isEmpty() && boxes[k].intersects(boxes[i].adjusted(0, -1e-3, 0, 1e-3)) && crosses(strokes[i].points, strokes[k].points)) {
                const bool plus = boxes[k].width() > boxes[k].height() * 2.5;
                const bool four = !plus && classify({strokes[k].points, strokes[i].points})[4] > -1.5 && classify({strokes[k].points})[4] < -1;
                if (plus || four) comma[i] = false;
                touching[i] = four;
            }
    }

    // Bester Weg durch die Striche von links nach rechts, je Stelle mehrere Lesarten
    QVector<QVector<Reading>> at(n + 1);
    at[0] << Reading{};
    for (int i = 0; i < n; i++) {
        if (at[i].isEmpty()) continue;
        QVector<Line> group;
        QRectF box;
        QVector<int> ids;
        double apart = 0;
        double loose = 0;
        for (int k = 1; k <= 6 && i + k <= n; k++) { // mehr als vier Striche hat nur ein Wort
            const int id = order[i + k - 1];
            const Input &in = strokes[id];
            if (k > 1 && (!in.fixed.isEmpty() || !strokes[order[i]].fixed.isEmpty())) break;
            // Weit auseinander gehört nicht zusammen, und ein Zeichen aus getrennten Teilen ist selten
            const double gap = k > 1 ? boxes[id].left() - box.right() : 0;
            loose = std::max(loose, gap);
            if (loose > H * 0.45) break;
            if (gap > H * 0.03) apart -= 1.2;
            // Ein kleiner Haken unten daneben ist ein Komma und kein Teil der Ziffer
            const auto small = [&](const QRectF &b) { return std::max(b.width(), b.height()) < H * 0.4 && b.center().y() > mid + H * 0.15; };
            if (k > 1 && gap > -H * 0.12 && (small(boxes[id]) || (k == 2 && small(box)))) apart -= 8;
            if (k > 1 && (comma[id] || comma[order[i]])) apart -= 8;
            group << in.points;
            box = k == 1 ? boxes[id] : QRectF(QPointF(std::min(box.left(), boxes[id].left()), std::min(box.top(), boxes[id].top())),
                                              QPointF(std::max(box.right(), boxes[id].right()), std::max(box.bottom(), boxes[id].bottom())));
            ids << id;
            QVector<Symbol> options;
            if (!in.fixed.isEmpty()) {
                options << Symbol{in.fixed, box, ids, 0, in.built};
            } else if (k == 1 && std::max(box.width(), box.height()) < H * 0.16) { // Punkt: auf der Zeile Komma, in der Mitte mal
                const double y = (box.center().y() - mid) / H;
                options << Symbol{QStringLiteral("."), box, ids, y > 0.2 ? -0.05 : -4} << Symbol{QStringLiteral("*"), box, ids, y > 0.2 ? -4 : -0.05};
            } else if (k == 1 && comma[id]) {
                options << Symbol{QStringLiteral(","), box, ids, -0.05};
                const QVector<float> p = classify(group);
                for (QChar c : QStringLiteral("1/")) options << Symbol{QString(c), box, ids, std::max(kNever, p[kClasses.indexOf(c)] - 6 + std::min(0., fit(c, box, H, mid)))};
            } else if (const bool wide = k > 1 && box.width() > H * 0.45; k <= 4 || wide) {
                const QVector<float> p = classify(group);
                QVector<int> best(p.size());
                for (int c = 0; c < p.size(); c++) best[c] = c;
                const double junk = std::log(std::max(0.05, 1 - std::exp(double(p[kClasses.indexOf('?')])))); // „log“ sieht auch aus wie 1, 0 und 9
                const bool only = k > 4 || loose > H * 0.35;
                std::partial_sort(best.begin(), best.begin() + 5, best.end(), [&](int a, int b) { return p[a] > p[b]; });
                for (int c = 0; c < 5; c++) {
                    const QChar ch = kClasses[best[c]];
                    if (const QString word = wordOf(ch); !word.isEmpty()) {
                        options << Symbol{word, box, ids, std::max(kNever, p[best[c]] - junk + fit(ch, box, H, mid))};
                        continue;
                    }
                    if (only) continue;
                    const double s = std::max(kNever, p[best[c]] + (ch == ':' ? 0 : apart) + (ch == '?' ? -1 : fit(ch, box, H, mid)));
                    options << Symbol{QString(ch), box, ids, s};
                }
                if (k == 1 && touching[id]) options << Symbol{QStringLiteral(","), box, ids, -0.6};
            }
            // Nach sin und Co. kommt eine Klammer, auch wenn sie unten einen Bogen wie eine 6 hat
            double opening = kNever;
            if (k == 1 && in.fixed.isEmpty() && box.height() > H * 0.8 && box.width() < box.height() * 0.7) opening = classify(group)[kClasses.indexOf('(')];
            for (const Reading &r : std::as_const(at[i])) {
                const bool named = !r.symbols.isEmpty() && r.symbols.last().text.size() > 1 && r.symbols.last().text[0].isLetter();
                QVector<Symbol> here = options;
                if (named && opening > -9) {
                    here.removeIf([](const Symbol &s) { return s.text == "("; });
                    here << Symbol{QStringLiteral("("), box, ids, std::max(opening, -1.)};
                }
                for (const Symbol &s : std::as_const(here)) {
                    Reading next = r;
                    // Stehen zwei Zeichen übereinander, war es wohl nur eines: = ist nicht - und -, 8 nicht 0 und 0
                    if (!r.symbols.isEmpty() && !s.built && !r.symbols.last().built) {
                        const QRectF &a = r.symbols.last().box;
                        const double both = std::min(a.right(), s.box.right()) - std::max(a.left(), s.box.left());
                        const double part = both / std::max(H * 0.08, std::min(a.width(), s.box.width()));
                        const bool dots = std::max(a.width(), a.height()) < H * 0.16 && std::max(s.box.width(), s.box.height()) < H * 0.16;
                        if (part > 0.35) next.score -= 5 * part;
                        else if (dots && std::abs(a.center().x() - s.box.center().x()) < H * 0.2) next.score -= 5;
                        else if (both > -H * 0.15 && QStringLiteral("609").contains(r.symbols.last().text) && QStringLiteral("1/(").contains(s.text))
                            next.score -= a.height() < s.box.height() * 0.78 ? 7 : 3; // d mit eigenem Stiel
                        else if (both > 0) next.score -= 1.2;
                    }
                    if (!r.symbols.isEmpty()) next.score += follows(r.symbols.last().text, s.text);
                    // 2cos1 aus 20261: ein Wort zwischen zwei Ziffern waren selbst Ziffern
                    if (named && s.text[0].isDigit() && r.symbols.size() > 1 && r.symbols[r.symbols.size() - 2].text.back().isDigit()) next.score -= 4;
                    // Zwei gleich schräge Striche nebeneinander sind 11 und nicht 1/
                    if (!r.symbols.isEmpty() && ((r.symbols.last().text == "1" && s.text == "/") || (r.symbols.last().text == "/" && s.text == "1"))) {
                        const QRectF &a = r.symbols.last().box;
                        next.score -= 3.5 * std::max(0., 1 - std::abs(a.width() / a.height() - s.box.width() / s.box.height()) / 0.12);
                    }
                    next.symbols << s;
                    next.score += s.score * k; // je Strich, sonst gewänne immer die gröbere Trennung
                    at[i + k] << next;
                }
            }
        }
        for (int k = 1; k <= 6 && i + k <= n; k++) {
            auto &l = at[i + k];
            std::sort(l.begin(), l.end(), [](const Reading &a, const Reading &b) { return a.score > b.score; });
            if (l.size() > most) l.resize(most);
        }
    }
    return at[n];
}

Glyph glyph(QChar c) {
    switch (c.unicode()) {
    case '0': return {{arc(.3, .5, .29, .5, -70, 295)}, .6};
    case '1': return {{{{.05, .3}, {.18, .18}, {.32, 0}, {.31, .5}, {.3, 1}}}, .38};
    case '2': return {{arc(.3, .28, .27, .28, 195, 385) & Line{{.3, .72}, {.04, .98}, {.3, .97}, {.6, .99}}}, .62};
    case '3': return {{arc(.27, .25, .25, .25, 205, 440) & arc(.27, .73, .29, .27, -80, 150)}, .58};
    case '4': return {{{{.36, 0}, {.2, .32}, {.02, .64}, {.3, .66}, {.62, .62}}, {{.45, .36}, {.43, .7}, {.41, 1}}}, .64};
    case '5': return {{Line{{.13, .02}, {.1, .22}, {.07, .44}} & arc(.27, .69, .28, .3, -130, 145), {{.13, .02}, {.34, .03}, {.55, 0}}}, .58};
    case '6': return {{Line{{.45, 0}, {.2, .27}, {.07, .55}} & arc(.31, .72, .26, .28, 190, -170)}, .6};
    case '7': return {{{{.02, .05}, {.28, .04}, {.56, 0}, {.36, .48}, {.2, 1}}, {{.14, .5}, {.32, .48}, {.5, .46}}}, .58};
    case '8': return {{arc(.3, .24, .22, .24, -40, -270) & arc(.3, .74, .28, .26, -90, 270) & arc(.3, .24, .22, .24, 90, -35)}, .6};
    case '9': return {{arc(.29, .27, .25, .27, -10, -350) & Line{{.54, .3}, {.52, .62}, {.42, 1}}}, .58};
    case '-': return {{{{.04, .53}, {.25, .51}, {.46, .52}}}, .52};
    case '+': return {{{{.03, .54}, {.27, .53}, {.5, .53}}, {{.27, .3}, {.265, .53}, {.27, .78}}}, .55};
    case '=': return {{{{.03, .42}, {.27, .4}, {.5, .41}}, {{.04, .64}, {.28, .62}, {.5, .63}}}, .56};
    case 'x': return {{{{.05, .4}, {.25, .68}, {.45, .98}}, {{.46, .4}, {.25, .7}, {.03, .98}}}, .5};
    case ',': return {{{{.12, .88}, {.12, 1}, {.03, 1.16}}}, .22};
    case '.': return {{{{.07, .97}, {.09, .98}}}, .2};
    default: return {{}, .3};
    }
}

} // namespace recognize
