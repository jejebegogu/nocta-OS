// Brüche, Wurzeln und Hochzahlen. Sie stehen nicht in einer Zeile, darum werden sie zuerst herausgelöst: Was über und
// unter dem Bruchstrich, unter der Wurzel oder oben rechts steht, wird für sich gelesen und kommt als ein Zeichen zurück.
#include "calc.h"
#include "recognize.h"
#include <QRegularExpression>
#include <algorithm>
#include <cmath>

namespace recognize {
namespace {

const QString kRaised = QStringLiteral("⁰¹²³⁴⁵⁶⁷⁸⁹⁻"), kPlain = QStringLiteral("0123456789-");

struct Item {
    Input in;
    QVector<int> ids;
    QRectF box;
    double extra = 0; // was das Innere an log p gekostet hat
};

struct Root {
    QVector<int> ids;
    QRectF box;
    double tip = 0, hook = 0, roof = 0, slack = 0; // Stelle der Spitze unten, Höhe des Häkchens und des Dachs, Luft rechts
};

QRectF boxOf(const Line &l) {
    double x0 = 1e18, y0 = 1e18, x1 = -1e18, y1 = -1e18;
    for (const QPointF &p : l) { x0 = std::min(x0, p.x()); x1 = std::max(x1, p.x()); y0 = std::min(y0, p.y()); y1 = std::max(y1, p.y()); }
    return {QPointF(x0, y0), QPointF(x1, y1)};
}
QRectF both(const QRectF &a, const QRectF &b) {
    return {QPointF(std::min(a.left(), b.left()), std::min(a.top(), b.top())), QPointF(std::max(a.right(), b.right()), std::max(a.bottom(), b.bottom()))};
}
bool among(QChar c, const QString &s) { return s.contains(c); }

// Haken, hinunter, steil hinauf und oben lang nach rechts
bool rootLike(const Line &l, Root *out) {
    if (l.size() < 5) return false;
    const QRectF b = boxOf(l);
    const double h = b.height(), w = b.width();
    int tip = 0;
    for (int i = 1; i < l.size(); i++) if (l[i].y() > l[tip].y() && l[i].x() < b.left() + w * 0.6) tip = i;
    if (w < h * 0.35 || l[tip].y() < b.bottom() - h * 0.12 || tip == 0) return false;
    const double hook = l.first().y();
    if (l.first().x() > l[tip].x() || hook > l[tip].y() - h * 0.12) return false;
    int up = tip;
    while (up < l.size() && l[up].y() > b.top() + h * 0.3) up++;
    if (up == l.size() || b.right() - l[up].x() < h * 0.2 || l[up].x() < l[tip].x() - h * 0.1) return false;
    int low = 0;
    double roof = 0;
    for (int i = up; i < l.size(); i++) { low += l[i].y() > b.top() + h * 0.42; roof += l[i].y() / double(l.size() - up); }
    if (low > (l.size() - up) * 0.2 || l.last().x() < b.right() - w * 0.15) return false;
    *out = {{}, b, l[tip].x(), hook, roof, 0};
    return true;
}

struct Parser {
    const QVector<Input> &all;
    QVector<QRectF> boxes;

    double heightOf(const QVector<int> &ids, double otherwise) const {
        QVector<double> h;
        QVector<QRectF> whole; // eine 4 aus zwei Strichen ist so hoch wie beide zusammen
        for (int i : ids) {
            QRectF b = boxes[i];
            if (b.width() > otherwise * 1.2) continue;
            whole.removeIf([&](const QRectF &o) {
                const bool one = std::min(o.right(), b.right()) - std::max(o.left(), b.left()) > std::min(o.width(), b.width()) * 0.5 && o.top() < b.bottom() && b.top() < o.bottom();
                if (one) b = both(o, b);
                return one;
            });
            whole << b;
        }
        for (const QRectF &b : std::as_const(whole)) if (b.height() > otherwise * 0.2 && b.width() < b.height() * 2) h << b.height();
        if (h.isEmpty()) return otherwise;
        std::sort(h.begin(), h.end());
        return h[h.size() * 2 / 3];
    }
    bool flat(int i, double H) const { return all[i].fixed.isEmpty() && boxes[i].width() > H * 0.45 && boxes[i].height() < std::max(boxes[i].width() * 0.22, H * 0.1); }

    QVector<Root> roots(const QVector<int> &ids, double H) const {
        QVector<Root> found;
        const auto keep = [&](Root r, QVector<int> own) {
            r.ids = own;
            r.slack = H * 0.15;
            for (int i : ids) // ohne etwas darunter ist es keine
                if (!own.contains(i) && boxes[i].height() > H * 0.3 && under(r, i)) { found << r; return true; }
            return false;
        };
        for (int i : ids) {
            Root r;
            if (!all[i].fixed.isEmpty() || boxes[i].height() < H * 0.6) continue;
            if (rootLike(all[i].points, &r) && keep(r, {i})) continue;
            for (int k : ids) { // Dach für sich
                if (k == i || !flat(k, H) || all[i].points.isEmpty()) continue;
                Line roof = all[k].points;
                if (roof.first().x() > roof.last().x()) std::reverse(roof.begin(), roof.end());
                const QPointF gap = roof.first() - all[i].points.last();
                if (std::hypot(gap.x(), gap.y()) < H * 0.4 && rootLike(all[i].points + roof, &r) && keep(r, {i, k})) break;
            }
        }
        return found;
    }
    bool under(const Root &r, int i) const {
        const QPointF c = boxes[i].center();
        return c.x() > r.tip && c.x() < r.box.right() + r.slack && c.y() > r.roof && c.y() < r.box.bottom() + r.box.height() * 0.15;
    }

    // Steht der Strich i über (-1) oder unter (1) dem Bruchstrich? 0: weder noch, 2: quer durch
    int side(int bar, int i, double H) const {
        const QRectF &a = boxes[bar], &b = boxes[i];
        const double x = b.center().x(), y = b.center().y() - a.center().y();
        if (x < a.left() - H * 0.25 || x > a.right() + H * 0.25) return 0;
        if (b.top() < a.top() - H * 0.15 && b.bottom() > a.bottom() + H * 0.15) return x > a.left() + a.width() * 0.1 && x < a.right() - a.width() * 0.1 ? 2 : 0;
        if ((x < a.left() || x > a.right()) && (std::abs(y) < H * 0.2 || b.height() < H * 0.3)) return 0; // Rechenzeichen daneben
        return y < 0 ? -1 : 1;
    }
    bool isBar(int bar, const QVector<int> &ids, const QVector<Root> &roots, double H) const {
        if (!flat(bar, H)) return false;
        const QRectF &a = boxes[bar];
        bool up = false, down = false;
        for (const Root &r : roots) if (r.ids.contains(bar)) return false;
        for (int i : ids) {
            if (i == bar) continue;
            const int s = side(bar, i, H);
            if (s == 2 && std::none_of(roots.begin(), roots.end(), [&](const Root &r) { return r.ids.contains(i); })) return false;
            if (boxes[i].height() < H * 0.3) continue;
            if (s == -1 && a.top() - boxes[i].bottom() < H * 0.9) up = true;
            if (s == 1 && boxes[i].top() - a.bottom() < H * 0.9) down = true;
        }
        return up && down;
    }

    // Das Innere für sich lesen: die beste Lesart, die eine Rechnung ergibt
    Item inner(const QVector<int> &ids, double H, QString *text) const {
        Item it;
        const double h = heightOf(ids, H);
        for (const Reading &r : parse(ids, h, 12)) {
            const QString t = r.text();
            if (t.isEmpty() || t.contains('=') || t.contains('?') || t.contains('<') || t.contains('>')) continue;
            const auto one = [](int) { return 1; };
            if (!calc::evaluate(calc::hasUnknown(t) ? t + QStringLiteral("=0.123") : t, one).ok) continue;
            double sum = 0, worst = 0;
            for (const Symbol &s : r.symbols) { sum += s.score; worst = std::min(worst, s.score); }
            *text = t;
            it.extra = r.score;
            it.in.score = std::min(sum / double(r.symbols.size()), worst + 1.9);
            return it;
        }
        *text = QStringLiteral("?");
        it.extra = -12;
        it.in.score = -12;
        return it;
    }
    // Ein Bruch, eine Wurzel usw. als ein Zeichen der Zeile, so hoch wie eine Ziffer
    static void place(Item &it, const QString &text, double mid, double H) {
        it.in.points = {QPointF(it.box.left(), mid - H / 2), QPointF(it.box.right(), mid + H / 2)};
        it.in.fixed = text.contains('?') ? QStringLiteral("?") : text;
        it.in.built = true;
    }

    QVector<Reading> parse(QVector<int> ids, double H, int most) const {
        QVector<Item> items;
        for (;;) {
            const QVector<Root> rs = roots(ids, H);
            QVector<int> bars;
            for (int i : ids) if (isBar(i, ids, rs, H)) bars << i;
            const auto below = [&](int bar) { return std::any_of(rs.begin(), rs.end(), [&](const Root &r) { return under(r, bar) && boxes[bar].center().y() < r.box.bottom() - r.box.height() * 0.2; }); };
            int bar = -1;
            for (int b : bars) if (!below(b) && (bar < 0 || boxes[b].width() > boxes[bar].width())) bar = b;
            Item it;
            if (bar >= 0) {
                QVector<int> up, down;
                it.ids = {bar};
                it.box = boxes[bar];
                for (int i : ids) {
                    const int s = i == bar ? 0 : side(bar, i, H);
                    if (s == -1) up << i;
                    if (s == 1) down << i;
                    if (std::abs(s) == 1) { it.ids << i; it.box = both(it.box, boxes[i]); }
                }
                QString a, b;
                const Item x = inner(up, H, &a), y = inner(down, H, &b);
                static const QRegularExpression simple(QStringLiteral("^((\\d+([.,]\\d+)?|x)[⁰¹²³⁴⁵⁶⁷⁸⁹]*|[⁰¹²³⁴⁵⁶⁷⁸⁹]*√\\d+|(sin|cos|tan|ln|log)\\([^()]*\\))$"));
                const auto wrap = [&](const QString &t) { return simple.match(t).hasMatch() ? t : '(' + t + ')'; };
                it.extra = x.extra + y.extra;
                it.in.score = std::min(x.in.score, y.in.score);
                place(it, '(' + wrap(a) + '/' + wrap(b) + ')', boxes[bar].center().y(), H);
            } else if (!rs.isEmpty()) {
                const Root r = *std::max_element(rs.begin(), rs.end(), [](const Root &a, const Root &b) { return a.box.width() < b.box.width(); });
                QVector<int> in, index;
                it.box = r.box;
                it.ids = r.ids;
                const double h = r.box.height();
                for (int i : ids) {
                    if (r.ids.contains(i)) continue;
                    const QRectF &b = boxes[i];
                    if (under(r, i)) in << i;
                    else if (b.center().x() < r.tip + h * 0.05 && b.right() > r.box.left() - h * 0.12 && b.height() < h * 0.7 && b.center().y() < r.hook && b.bottom() < r.hook + h * 0.2) index << i;
                    else continue;
                    it.ids << i;
                    it.box = both(it.box, b);
                }
                QString a, n;
                const Item x = inner(in, H, &a);
                it.extra = x.extra;
                it.in.score = x.in.score;
                if (!index.isEmpty()) {
                    const Item k = inner(index, H, &n);
                    it.extra += k.extra;
                    it.in.score = std::min(it.in.score, k.in.score);
                    static const QRegularExpression whole(QStringLiteral("^\\d{1,2}$"));
                    if (whole.match(n).hasMatch()) for (QChar &c : n) c = kRaised[kPlain.indexOf(c)];
                    else n = QStringLiteral("?");
                }
                static const QRegularExpression number(QStringLiteral("^\\d+([.,]\\d+)?$"));
                place(it, n + QChar(0x221A) + (number.match(a).hasMatch() ? a : '(' + a + ')'), r.box.center().y(), H);
            } else break;
            items << it;
            ids.removeIf([&](int i) { return it.ids.contains(i); });
        }
        if (!ids.isEmpty()) H = items.isEmpty() ? H : heightOf(ids, H);
        for (int i : std::as_const(ids)) items << Item{all[i], {i}, boxes[i], 0};
        return row(items, H, most);
    }

    // Eine Zeile, in der auch Hochzahlen stehen dürfen
    QVector<Reading> row(QVector<Item> items, double H, int most) const {
        std::sort(items.begin(), items.end(), [](const Item &a, const Item &b) { return a.box.center().x() < b.box.center().x(); });
        QVector<double> mids;
        for (const Item &it : std::as_const(items)) {
            const QRectF b = boxOf(it.in.points);
            if (b.height() > H * 0.7) mids << b.center().y();
        }
        if (mids.isEmpty()) return finish(items, H, most);
        std::sort(mids.begin(), mids.end());
        const double mid = mids[mids.size() / 2];

        QVector<QVector<int>> ups; // je Hochzahl die Stellen in items
        QVector<int> now;
        const auto end = [&] {
            while (!now.isEmpty() && items[now.last()].box.height() < H * 0.15) now.removeLast();
            if (!now.isEmpty()) ups << now;
            now.clear();
        };
        for (int i = 1; i < items.size(); i++) {
            const QRectF &b = items[i].box;
            bool raised = items[i].in.fixed.isEmpty() && std::max(b.width(), b.height()) > H * 0.16 && b.height() < H * 0.85
                && b.bottom() < mid + H * 0.15 && b.center().y() < mid - H * 0.2;
            for (int k = 0; raised && k < items.size(); k++) { // Dach einer 5, erster Strich einer 4
                const QRectF &o = items[k].box;
                if (k != i && (o.bottom() > mid + H * 0.2 || (o.center().y() > mid - H * 0.2 && o.top() < b.bottom())) && std::min(o.right(), b.right()) - std::max(o.left(), b.left()) > std::min(b.width(), o.width()) * 0.4) raised = false;
            }
            if (raised && !now.isEmpty() && b.left() - items[now.last()].box.right() > H * 0.5) end();
            if (raised) now << i;
            else end();
        }
        end();
        if (ups.isEmpty()) return finish(items, H, most);

        QVector<Reading> out;
        const int n = int(std::min<qsizetype>(ups.size(), 3));
        QVector<Item> made;
        for (const QVector<int> &u : std::as_const(ups)) {
            Item it;
            QVector<int> own;
            for (int k : u) { own += items[k].ids; it.box = k == u[0] ? items[k].box : both(it.box, items[k].box); }
            QString t;
            it = [&](const QRectF &box) { Item x = inner(own, H, &t); x.box = box; return x; }(it.box);
            it.ids = own;
            if (t == "1") it.extra -= 6; // hoch 1 schreibt niemand, das war der Stamm von einem +
            static const QRegularExpression plain(QStringLiteral("^-?\\d+$"));
            if (plain.match(t).hasMatch()) for (QChar &c : t) c = kRaised[kPlain.indexOf(c)];
            else t = "^(" + t + ')';
            place(it, t, mid, H);
            made << it;
        }
        for (int mask = 0; mask < 1 << n; mask++) { // jede kann auch eine verrutschte Ziffer sein
            QVector<Item> v;
            QVector<bool> gone(items.size());
            double slip = 0;
            for (int u = 0; u < ups.size(); u++)
                if (u < n && mask >> u & 1) slip += 2.5;
                else { v << made[u]; for (int k : ups[u]) gone[k] = true; }
            for (int i = 0; i < items.size(); i++) if (!gone[i]) v << items[i];
            if (std::any_of(v.begin(), v.end(), [](const Item &i) { return i.in.fixed == "?"; }) && mask + 1 < 1 << n) continue;
            for (Reading &r : finish(v, H, most)) { r.score -= slip; out << r; }
        }
        std::sort(out.begin(), out.end(), [](const Reading &a, const Reading &b) { return a.score > b.score; });
        if (out.size() > most) out.resize(most);
        return out;
    }

    // Lesen, dann die Teile so verbinden, dass die Zeile auch getippt dasselbe hieße
    QVector<Reading> finish(const QVector<Item> &items, double H, int most) const {
        QVector<Input> in;
        double extra = 0;
        for (const Item &it : items) { in << it.in; extra += it.extra; }
        QVector<Reading> out = read(in, H, most);
        for (Reading &r : out) {
            r.score += extra;
            QVector<Symbol> s;
            for (Symbol c : std::as_const(r.symbols)) {
                QVector<int> own;
                for (int k : std::as_const(c.strokes)) own += items[k].ids;
                if (c.built) c.score = items[c.strokes[0]].in.score;
                c.strokes = own;
                // 2¾ ist zwei und drei Viertel
                static const QRegularExpression part(QStringLiteral("^\\((\\d+)/(\\d+)\\)$"));
                if (const auto m = part.match(c.text); c.built && m.hasMatch() && m.captured(1).toInt() < m.captured(2).toInt()) {
                    int from = int(s.size());
                    while (from && s[from - 1].text.size() == 1 && s[from - 1].text[0].isDigit() && !s[from - 1].built) from--;
                    if (from < s.size() && !(from && among(s[from - 1].text.back(), QStringLiteral(".,dw")))) {
                        QString whole;
                        QVector<int> strokes;
                        QRectF box = c.box;
                        for (int k = from; k < s.size(); k++) { whole += s[k].text; strokes += s[k].strokes; box = both(box, s[k].box); c.score = std::min(c.score, s[k].score); }
                        s.resize(from);
                        c.text = '(' + whole + '+' + m.captured(1) + '/' + m.captured(2) + ')';
                        c.strokes = strokes + c.strokes;
                        c.box = box;
                    }
                }
                // 2·³√8 und nicht 2³·√8
                if (c.built && c.text.size() > 1 && among(c.text[0], kRaised) && c.text.contains(QChar(0x221A)) && !s.isEmpty() && !among(s.last().text.back(), QStringLiteral("+-*x:/÷(=<"))) c.text.prepend('*');
                s << c;
            }
            for (int i = 0; i < s.size(); i++) { // Klammern um einen Bruch nur, wo sie etwas ändern
                QString &t = s[i].text;
                if (!s[i].built || !t.startsWith('(')) continue;
                const bool before = !i || among(s[i - 1].text.back(), QStringLiteral("+-*(=<"));
                const bool after = i + 1 == s.size() || among(s[i + 1].text[0], QStringLiteral("+-*:/÷)=>"));
                if (before && after) {
                    int depth = 0;
                    bool whole = true, plus = false;
                    for (int k = 0; k < t.size(); k++) {
                        if (t[k] == '(') depth++;
                        if (t[k] == ')') depth--;
                        if (!depth && k + 1 < t.size()) whole = false;
                        if (depth == 1 && t[k] == '+') plus = true;
                    }
                    if (whole && !plus) t = t.mid(1, t.size() - 2);
                }
            }
            r.symbols = s;
        }
        return out;
    }
};

} // namespace

QVector<Reading> formula(const QVector<Input> &strokes, double H, int most) {
    const Memory memory;
    Parser p{strokes, {}};
    QVector<int> ids;
    for (int i = 0; i < strokes.size(); i++) { ids << i; p.boxes << boxOf(strokes[i].points); }
    return p.parse(ids, H, most);
}

} // namespace recognize
