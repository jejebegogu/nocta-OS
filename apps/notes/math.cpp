// Rechnen auf dem Blatt: „291×1=“ füllt sich aus, „<198-8=>“ wird durch das Ergebnis ersetzt,
// Gedrückthalten auf dem = zeigt, was gelesen wurde, und löst nach x auf.
#include "calc.h"
#include "canvas.h"
#include "dice.h"
#include "recognize.h"
#include <algorithm>
#include <cmath>

namespace {
constexpr int kRollTicks = 9;
constexpr double kBreak = 0.6; // so viel Luft (in Zeichenhöhen) trennt die Rechnung vom Text davor

recognize::Line lineOf(const Element &e) {
    recognize::Line l;
    l.reserve(e.pts.size());
    for (const ink::Point &p : e.pts) l << p.pos();
    return l;
}
double len(QPointF p) { return std::hypot(p.x(), p.y()); }
bool readable(const Element &e) { return (e.kind == Element::Stroke && !e.highlighter()) || !e.dice.isEmpty(); }

QRectF united(const QRectF &a, const QRectF &b) { // auch für flache Kästen; QRectF::united lässt leere weg
    return {QPointF(std::min(a.left(), b.left()), std::min(a.top(), b.top())), QPointF(std::max(a.right(), b.right()), std::max(a.bottom(), b.bottom()))};
}

// Eine Rechnung braucht mindestens ein Rechenzeichen zwischen zwei Teilen oder einen Würfel
bool worthIt(const QString &t) {
    for (int i = 0; i < t.size(); i++)
        if (t[i] == 'd' || t[i] == 'w' || QStringLiteral("√^sctl").contains(t[i]) || (i && QStringLiteral("⁰¹²³⁴⁵⁶⁷⁸⁹⁻").contains(t[i])) || (i && QStringLiteral("+-x*:÷/").contains(t[i]))) return true;
    return false;
}
int one(int) { return 1; }
QString eitherOf(const QStringList &v) { return v.size() == 2 ? NoteCanvas::tr("%1 oder %2").arg(v[0], v[1]) : v[0]; }
// „x = 8“ oder „x = −3 oder 3“
QString solution(const calc::Result &r, bool comma) {
    QStringList v;
    for (double x : r.values) v << calc::number(x, comma).replace('-', QChar(0x2212));
    return QStringLiteral("x = ") + eitherOf(v);
}
} // namespace

// `sign` umschließt das = (beim Schreiben auch das > danach)
bool NoteCanvas::readMath(int page, const QRectF &sign, bool held, MathLine *out, const Element *closing) const {
    const Elements &items = m_book->pages[page]->items;
    const double cy = sign.center().y();
    // Zeichenhöhe: die nächsten hohen Striche auf dieser Zeile
    QVector<std::pair<double, double>> near; // Abstand, Höhe
    for (double reach : {0.35, 0.8})
        for (const ElementPtr &e : items) {
        if (reach > 0.5 && !near.isEmpty()) break;
        if (!readable(*e)) continue;
        const QRectF b = e->bounds();
        const double h = e->dice.isEmpty() ? b.height() : dice::heightOf(*e);
        // Steht vor dem = nur ein Bruch, sind seine Ziffern über und unter der Zeile das nächste
        if (h < 1.5 || (b.width() > h * 2 && e->dice.isEmpty()) || cy < b.top() - h * reach || cy > b.bottom() + h * reach) continue;
        const double away = std::max({0., sign.left() - b.right(), held ? b.left() - sign.right() : 0.});
        if (b.left() > sign.right() && !held) continue;
        if (away < h * 14) near << std::pair{away, h};
    }
    if (near.isEmpty()) return false;
    std::sort(near.begin(), near.end());
    if (near.size() > 7) near.resize(7);
    std::sort(near.begin(), near.end(), [](const auto &a, const auto &b) { return a.second < b.second; });
    const double H = near[near.size() * 2 / 3].second;

    // Zeile einsammeln: vom Zeichen aus Strich für Strich, solange die Lücken klein bleiben
    Elements line, rest, far;
    for (const ElementPtr &e : items) {
        if (!readable(*e)) continue;
        const QRectF b = e->bounds();
        const double y = e->dice.isEmpty() ? b.center().y() : b.top() + dice::heightOf(*e) / 2;
        if (std::abs(y - cy) < H * 0.8 && (b.height() < H * 4 || !e->dice.isEmpty())) rest << e;
        else if (e->dice.isEmpty() && b.height() < H * 4) far << e;
    }
    double l = sign.left(), r = sign.right();
    for (bool more = true; more && line.size() < 60;) {
        more = false;
        for (int i = 0; i < rest.size(); i++) {
            const QRectF b = rest[i]->bounds();
            if (b.right() < l - H * 1.5 || b.left() > r + (held ? H * 1.5 : 0)) continue;
            line << rest.takeAt(i--);
            l = std::min(l, b.left());
            r = std::max(r, b.right());
            more = true;
        }
    }
    // Ein langes Komma hängt weit unter der Mitte: dazu, wenn es an einer Ziffer der Zeile beginnt
    for (int i = 0; i < far.size(); i++) {
        const QRectF b = far[i]->bounds();
        if (b.height() > H * 0.85 || b.width() > H * 0.7 || b.center().y() < cy || b.center().y() > cy + H * 1.3) continue;
        const bool hangs = std::any_of(line.cbegin(), line.cend(), [&](const ElementPtr &e) {
            const QRectF a = e->bounds();
            return a.height() > H * 0.6 && a.height() < H * 1.6 && b.left() < a.right() + H * 0.5 && b.right() > a.left() && b.center().y() > a.center().y() && b.top() < a.bottom() + H * 0.05 && b.bottom() < a.bottom() + H * 0.8;
        });
        if (hangs) line << far.takeAt(i--);
    }
    // Was über und unter einem Bruchstrich steht, gehört dazu. Ein Minus hat dort nichts so nah.
    const Elements base = line;
    for (const ElementPtr &bar : base) {
        const QRectF a = bar->bounds();
        if (!bar->dice.isEmpty() || a.width() < H * 0.5 || a.height() > a.width() * 0.25 || sign.contains(a.center())) continue;
        Elements got;
        bool both = true;
        for (int side : {-1, 1}) {
            double edge = side < 0 ? a.top() : a.bottom();
            double tallest = 0;
            QRectF all;
            const auto over = [&](const QRectF &b) { return b.center().x() > a.left() - H * 0.25 && b.center().x() < a.right() + H * 0.25 && (b.center().y() - a.center().y()) * side > 0; };
            const auto add = [&](const QRectF &b) {
                all = all.isNull() ? b : united(all, b);
                edge = side < 0 ? std::min(edge, b.top()) : std::max(edge, b.bottom());
                tallest = std::max(tallest, b.height());
            };
            for (const ElementPtr &e : base) if (e != bar && over(e->bounds())) add(e->bounds());
            for (bool more = true; more;) {
                more = false;
                for (const ElementPtr &e : std::as_const(far)) {
                    const QRectF b = e->bounds();
                    if (got.contains(e) || line.contains(e) || !over(b) || (side < 0 ? edge - b.bottom() : b.top() - edge) > H * 0.6) continue;
                    got << e;
                    add(b);
                    more = true;
                }
            }
            both = both && tallest > H * 0.3 && all.left() > a.left() - H * 0.7 && all.right() < a.right() + H * 0.7;
        }
        if (both) line += got;
    }
    if (!held && !closing) // rechts steht schon etwas: nichts darüberschreiben. <…=> ersetzt sich an seiner Stelle, da stört es nicht
        for (const ElementPtr &e : std::as_const(rest)) if (e->bounds().left() > sign.right() && e->bounds().left() < sign.right() + H * 2.5) return false;

    QVector<recognize::Input> in;
    for (const ElementPtr &e : std::as_const(line)) {
        if (e->dice.isEmpty()) { in << recognize::Input{lineOf(*e), {}}; continue; }
        const QRectF b = e->bounds();
        in << recognize::Input{{b.topLeft(), b.topLeft() + QPointF(b.width(), dice::heightOf(*e))}, dice::total(*e).replace(QChar(0x2212), '-')};
    }

    const recognize::Memory memory; // alle Lesarten unten teilen sich dieselben Striche
    // Ein Strich, der für sich steht: nichts anderes liegt darüber
    const auto alone = [&](int i) {
        const QRectF a = line[i]->bounds();
        for (int k = 0; k < line.size(); k++) {
            const QRectF b = line[k]->bounds();
            if (k != i && std::min(a.right(), b.right()) - std::max(a.left(), b.left()) > std::min(a.width(), b.width()) * 0.35) return false;
        }
        return true;
    };
    const auto opens = [&](int i) { return line[i]->kind == Element::Stroke && recognize::pointed(in[i].points, -1) && alone(i); };
    QVector<recognize::Reading> readings;
    bool sure = true; // das > ist auch für sich gelesen eines
    if (!closing) {
        readings = recognize::formula(in, H);
    } else {
        // Steht am Ende ein >, muss vorn ein < stehen. Welcher Strich das ist, darf ruhig schlampig sein.
        int last = -1;
        for (int i = 0; i < line.size(); i++) if (line[i].get() == closing) last = i;
        if (last < 0) return false;
        sure = recognize::classify({in[last].points})[recognize::classes().indexOf('>')] > -1.2;
        in[last].fixed = QStringLiteral(">");
        QVector<std::pair<double, int>> starts; // wie wenig es nach < aussieht, Strich
        for (int i = 0; i < line.size(); i++) {
            if (i == last || line[i]->kind != Element::Stroke) continue;
            const QRectF b = line[i]->bounds();
            if (b.height() < H * 0.18 || b.height() > H * 1.4 || !alone(i)) continue;
            const double p = recognize::classify({in[i].points})[recognize::classes().indexOf('<')];
            if (p > -5 || opens(i)) starts << std::pair{std::min(-p, opens(i) ? 2. : 5.), i};
        }
        std::sort(starts.begin(), starts.end());
        if (starts.size() > 4) starts.resize(4);
        for (const auto &[doubt, i] : std::as_const(starts)) {
            const double x = line[i]->bounds().center().x();
            QVector<recognize::Input> part;
            QVector<int> ids;
            for (int k = 0; k < in.size(); k++)
                if (line[k]->bounds().center().x() >= x) { part << in[k]; ids << k; if (k == i) part.last().fixed = QStringLiteral("<"); }
            for (recognize::Reading r : recognize::formula(part, H)) {
                for (recognize::Symbol &c : r.symbols) for (int &k : c.strokes) k = ids[k];
                r.score -= doubt + 2 * double(in.size() - part.size());
                readings << r;
            }
        }
        std::sort(readings.begin(), readings.end(), [](const auto &a, const auto &b) { return a.score > b.score; });
    }
    double bestScore = -1e18;
    for (const recognize::Reading &reading : std::as_const(readings)) {
        const QVector<recognize::Symbol> &s = reading.symbols;
        const int n = int(s.size());
        int end = n;
        bool close = false;
        // <…=>: endet mit >, davor meist ein =
        if (!held && end && s[end - 1].text == ">") { close = true; end--; }
        if (!held && (!close || !sure) && (!end || s[end - 1].text != "=")) continue;
        double dropped = 0;
        for (int from = 0; from < end; from++) {
            if (from) dropped += 2 * double(s[from - 1].strokes.size());
            const bool bracket = s[from].text == "<";
            const double gap = from ? s[from].box.left() - s[from - 1].box.right() : 1e9;
            // Mitten in einer Zahl anfangen hieße falsch rechnen
            if (!bracket && gap < H * kBreak) continue;
            if (close && !bracket) continue;
            const int first = bracket ? from + 1 : from;
            QString text;
            double score = 0, worst = 0;
            bool good = true;
            for (int i = first; i < end && good; i++) {
                if (i > first && s[i].text[0].isDigit() && s[i - 1].text.back().isDigit() && s[i].box.left() - s[i - 1].box.right() > H * 1.1) good = false;
                if (QStringLiteral("?<>").contains(s[i].text)) good = false;
                text += s[i].text;
                score += s[i].score;
                worst = std::min(worst, s[i].score);
            }
            if (!good || text.isEmpty() || score / (end - first) < (closing ? -1.1 : -0.7) || worst < (closing ? -3.5 : -2.6)) continue;
            const bool ends = text.endsWith('=');
            if (ends) text.chop(1);
            if (!worthIt(text)) continue;
            if (!held && calc::hasUnknown(text)) continue; // „102+x=“: da kommt noch etwas
            const calc::Result got = calc::evaluate(text, one);
            if (!got.ok && got.error.isEmpty()) continue;
            const double value = reading.score - dropped;
            if (value <= bestScore) break;
            bestScore = value;
            MathLine m;
            m.page = m_book->pages[page];
            m.text = text;
            m.H = H;
            m.closed = ends || close;
            m.replace = bracket && close;
            // wartet auf das >, auch wenn das < als Ziffer durchging
            const bool waits = bracket || (s[from].strokes.size() == 1 && s[from].text != "(" && opens(s[from].strokes[0]));
            if (waits && !close && !held) { *out = {}; out->text = QStringLiteral("<"); break; }
            for (int i = from; i < (close ? n : end); i++)
                for (int k : s[i].strokes) {
                    m.used << line[k];
                    if (!m.model && line[k]->kind == Element::Stroke) m.model = line[k].get();
                }
            QVector<double> tops, bottoms;
            m.box = s[first].box;
            for (int i = first; i < end; i++) {
                m.box = united(m.box, s[i].box);
                if (s[i].text[0].isDigit() && !s[i].built) { tops << s[i].box.top(); bottoms << s[i].box.bottom(); }
            }
            if (!tops.isEmpty()) {
                std::sort(tops.begin(), tops.end());
                std::sort(bottoms.begin(), bottoms.end());
                m.box.setTop(tops[tops.size() / 2]);
                m.box.setBottom(bottoms[bottoms.size() / 2]);
            } else { // nur Brüche und Wurzeln: auf Höhe des =
                m.box.setTop(cy - H / 2);
                m.box.setBottom(cy + H / 2);
            }
            *out = m;
            break;
        }
    }
    return out->page != nullptr;
}

void NoteCanvas::tryMath() {
    if (!m_book || !m_math || m_down || m_strokePage < 0 || m_strokePage >= pageCount()) return;
    const Elements &items = m_book->page(m_strokePage).items;
    // Nur wenn zuletzt ein = oder > entstanden ist
    QVector<recognize::Line> last;
    QRectF sign;
    const auto finish = [&](const MathLine &m) {
        const calc::Result r = calc::evaluate(m.text);
        if (!r.ok) { if (!r.error.isEmpty()) emit message(r.error); return; }
        m_mathLine = m;
        writeResult(m, m.text, m.replace);
    };
    const auto looks = [](const Element &e, QChar c) {
        return recognize::classify({lineOf(e)})[recognize::classes().indexOf(c)] > -1.2 || recognize::pointed(lineOf(e), c == '<' ? -1 : 1);
    };
    // Das < kam erst zum Schluss davor: dann steht das > schon weiter rechts
    if (const ElementPtr open = items.isEmpty() ? ElementPtr() : items.last(); open && open->kind == Element::Stroke && !open->highlighter() && looks(*open, '<')) {
        const QRectF a = open->bounds();
        const double tall = std::max(a.width(), a.height());
        QVector<std::pair<double, ElementPtr>> ends;
        for (const ElementPtr &e : items) {
            const QRectF b = e->bounds();
            if (e == open || e->kind != Element::Stroke || e->highlighter() || b.left() < a.right() || b.left() > a.right() + tall * 30) continue;
            if (std::abs(b.center().y() - a.center().y()) > tall || std::max(b.width(), b.height()) > tall * 2.5 || std::max(b.width(), b.height()) < tall * 0.4 || !looks(*e, '>')) continue;
            ends << std::pair{b.left(), e};
        }
        std::sort(ends.begin(), ends.end(), [](const auto &x, const auto &y) { return x.first < y.first; });
        for (const auto &[x, e] : std::as_const(ends)) {
            MathLine m;
            if (readMath(m_strokePage, e->bounds(), false, &m, e.get()) && m.replace && m.used.contains(open)) return finish(m);
        }
    }
    for (int i = items.size() - 1; i >= qMax<qsizetype>(0, items.size() - 2); i--) {
        if (items[i]->kind != Element::Stroke) break;
        last.prepend(lineOf(*items[i]));
        const QVector<float> p = recognize::classify(last);
        const auto is = [&](QChar c) { return p[recognize::classes().indexOf(c)] > -1.2; };
        const QRectF b = items[i]->bounds();
        sign = last.size() == 1 ? b : united(sign, b);
        const Element *closing = last.size() == 1 ? items[i].get() : nullptr;
        if (closing ? !is('>') && !recognize::pointed(last[0], 1) : !is('=')) continue;
        MathLine m;
        if (!readMath(m_strokePage, sign, false, &m, closing)) { if (closing) continue; return; }
        return finish(m);
    }
    m_solveWait.start(500);
}

// Zwei flache Striche übereinander (oder in einem Zug)
QRectF NoteCanvas::signNear(int page, QPointF q, double near) const {
    Elements flat;
    for (const ElementPtr &e : m_book->pages[page]->items) {
        if (e->kind != Element::Stroke || e->highlighter()) continue;
        const QRectF b = e->bounds();
        if (b.width() < 1.2 || b.height() > b.width() || len(b.center() - q) > near + b.width() / 2) continue;
        flat << e;
    }
    QRectF sign;
    for (const ElementPtr &a : std::as_const(flat))
        for (const ElementPtr &b : std::as_const(flat)) {
            if (a == b && flat.size() > 1) continue;
            const QRectF u = united(a->bounds(), b->bounds());
            const double d = len(u.center() - q);
            if (d >= near) continue;
            const QVector<float> c = recognize::classify(a == b ? QVector<recognize::Line>{lineOf(*a)} : QVector<recognize::Line>{lineOf(*a), lineOf(*b)});
            if (c[recognize::classes().indexOf('=')] < -1.2) continue;
            near = d;
            sign = u;
        }
    return sign;
}

// Nach „102+x=9“ ist kein = der letzte Strich. Hingeschrieben wird hier nichts von selbst: vielleicht kommt noch eine Ziffer
void NoteCanvas::trySolve() {
    if (!m_book || !m_math || m_down || m_strokePage < 0 || m_strokePage >= pageCount()) return;
    const Elements &items = m_book->page(m_strokePage).items;
    if (items.isEmpty() || items.last()->kind != Element::Stroke) return;
    const ElementPtr last = items.last();
    const QRectF b = last->bounds();
    const double reach = std::max(12., std::max(b.width(), b.height()) * 8);
    // Paare flacher Striche in der Nähe; das nächste, mit dem die Zeile eine Gleichung ist, gilt
    Elements flat;
    for (const ElementPtr &e : items) {
        if (e->kind != Element::Stroke || e->highlighter()) continue;
        const QRectF f = e->bounds();
        if (f.width() > 1.2 && f.height() < f.width() * 0.5 && std::abs(f.center().x() - b.center().x()) < reach && std::abs(f.center().y() - b.center().y()) < reach / 2) flat << e;
    }
    QVector<std::pair<double, QRectF>> signs;
    for (int i = 0; i < flat.size(); i++)
        for (int k = i + 1; k < flat.size(); k++) {
            const QRectF p = flat[i]->bounds(), q = flat[k]->bounds();
            const double wide = std::min(p.width(), q.width());
            if (wide < std::max(p.width(), q.width()) * 0.5 || std::min(p.right(), q.right()) - std::max(p.left(), q.left()) < wide * 0.6) continue;
            if (std::abs(p.center().y() - q.center().y()) > std::max(p.width(), q.width())) continue;
            if (recognize::classify({lineOf(*flat[i]), lineOf(*flat[k])})[recognize::classes().indexOf('=')] < -1.2) continue;
            signs << std::pair{len(united(p, q).center() - b.center()), united(p, q)};
        }
    std::sort(signs.begin(), signs.end(), [](const auto &x, const auto &y) { return x.first < y.first; });
    if (signs.size() > 3) signs.resize(3);
    for (const auto &[away, sign] : std::as_const(signs)) {
        MathLine m;
        if (!readMath(m_strokePage, sign, true, &m) || !m.used.contains(last)) continue;
        const calc::Result r = calc::evaluate(m.text, one);
        if (!r.ok || !r.equation) continue;
        m_mathLine = m;
        emit mathOffer(m.text, solution(r, commaFor(m.text)), QRectF(toScreen(m.box.topLeft() + pageOrigin(m_strokePage)), m.box.size() * m_zoom));
        return;
    }
}

bool NoteCanvas::holdMath(QPointF p) {
    if (!m_book || !m_math) return false;
    const int page = pageUnder(p);
    m_book->page(page);
    const QRectF sign = signNear(page, toPage(page, p), std::max(4.0, 18 / m_zoom));
    if (sign.isNull()) return false;
    MathLine m;
    if (!readMath(page, sign, true, &m)) { emit message(tr("Diese Rechnung kann ich nicht lesen")); return true; }
    m_mathLine = m;
    emit mathCard(m.text, QRectF(toScreen(m.box.topLeft() + pageOrigin(page)), m.box.size() * m_zoom));
    return true;
}

bool NoteCanvas::commaFor(const QString &line) const {
    const char sign = calc::decimalSign(line);
    return sign ? sign == ',' : m_decimalSign.isEmpty() ? dice::comma() : m_decimalSign == ",";
}

QVariantMap NoteCanvas::mathPreview(const QString &line) const {
    const calc::Result r = calc::evaluate(line, one);
    if (!r.ok) return {{"ok", false}, {"text", QString()}, {"error", r.error.isEmpty() ? tr("Das ist noch keine Rechnung") : r.error}};
    const QString text = !r.dice.isEmpty() ? tr("Wird gewürfelt") : r.equation ? solution(r, commaFor(line)) : QStringLiteral("= ") + calc::number(r.values[0], commaFor(line)).replace('-', QChar(0x2212));
    return {{"ok", true}, {"text", text}, {"error", QString()}};
}

void NoteCanvas::mathWrite(const QString &line, bool replace) {
    if (!m_book || !m_mathLine.page || indexOf(m_mathLine.page) < 0) return;
    writeResult(m_mathLine, line, replace);
}

void NoteCanvas::mathCorrect() {
    if (!m_mathLine.page || indexOf(m_mathLine.page) < 0) return;
    undo();
    const QPointF at = pageOrigin(indexOf(m_mathLine.page));
    emit mathCard(m_mathLine.text, QRectF(toScreen(m_mathLine.box.topLeft() + at), m_mathLine.box.size() * m_zoom));
}

void NoteCanvas::writeResult(const MathLine &m, const QString &line, bool replace) {
    const calc::Result r = calc::evaluate(line);
    if (!r.ok) return;
    const int page = indexOf(m.page);
    const QRgb color = m.model ? m.model->color : m_penColor.rgb();
    const ink::Pen pen = m.model ? m.model->pen : ink::Gel;
    double radius = 0;
    if (m.model) { for (const ink::Point &p : m.model->pts) radius += p.r / m.model->pts.size(); }
    else radius = m_penWidth / 2;
    const double H = m.box.height();
    const bool comma = commaFor(line);
    if (const char sign = calc::decimalSign(line); sign && m_decimalSign != QChar(sign)) { m_decimalSign = QChar(sign); emit decimalSignChanged(); }
    QStringList v;
    for (double x : r.values) v << calc::number(x, comma);
    QString text = v[0];
    if (r.equation) text = QStringLiteral("x=") + text;
    const QVector<int> rolls = dice::rollsOf(r);
    const double width = rolls.isEmpty() ? dice::writtenWidth(text, H) : dice::size(line, rolls, H).width();
    QPointF at(m.box.right() + H * (r.equation ? 0.9 : 0.35), m.box.top());
    QRectF all = m.used.isEmpty() ? m.box : m.used[0]->bounds();
    for (const ElementPtr &e : m.used) all = united(all, e->bounds());
    if (replace) at = m.box.topLeft(); // wo die alte Zahl stand, nicht wo das < stand
    if (!m.page->style.infinite && at.x() + width > m.page->style.size.width() - 3) { // passt nicht mehr: eine Zeile tiefer
        at.setX(std::max(3.0, std::min(m.box.left(), m.page->style.size.width() - 3 - width)));
        if (!replace) at.ry() += std::max(H * 1.5, m.page->style.kind == "lined" || m.page->style.kind == "grid" ? std::ceil(H * 1.3 / m.page->style.spacing) * m.page->style.spacing : 0);
        if (!replace) at.setY(std::max(at.y(), all.bottom() + H * 0.3)); // unter einen Bruch
    }
    Elements add;
    if (rolls.isEmpty()) {
        for (int i = 0; i < v.size(); i++) {
            const QString t = r.equation ? QStringLiteral("x=") + v[i] : v[i];
            QPointF from = at + QPointF(0, i * H * 1.5);
            double high = H;
            if (replace) {
                // Tinte genau auf die alte Stelle und Höhe, sonst wandert die Zahl nach vielen Rechnungen davon
                const auto box = [&] {
                    QRectF b;
                    for (const ink::Points &s : dice::written(t, from, high, radius))
                        for (const ink::Point &p : s) b = b.isNull() ? QRectF(p.pos(), QSizeF(1e-6, 1e-6)) : united(b, {p.pos(), QSizeF(1e-6, 1e-6)});
                    return b;
                };
                if (const double h = box().height(); h > H * 0.8) high *= H / h;
                const QRectF b = box();
                from += QPointF(at.x() - b.left(), b.height() > H * 0.8 ? at.y() - b.top() : 0);
            }
            for (const ink::Points &s : dice::written(t, from, high, radius)) add << makeStroke(pen, color, s);
        }
    } else {
        const QSizeF s = dice::size(line, rolls, H);
        add << makeDice(line, rolls, color, at + QPointF(s.width() / 2, s.height() / 2), s);
    }
    Command c;
    Elements after = m.page->items;
    if (replace) after.removeIf([&](const ElementPtr &e) { return m.used.contains(e); });
    after += add;
    c.changes << Change{m.page, m.page->items, after};
    push(c);
    QRectF box = add[0]->bounds();
    for (const ElementPtr &e : std::as_const(add)) box = united(box, e->bounds());
    const QString said = calc::pretty(line) + (r.equation ? QStringLiteral("  →  x = ") : QStringLiteral(" = ")) + eitherOf(v).replace('-', QChar(0x2212));
    emit mathDone(said, QRectF(toScreen(box.topLeft() + pageOrigin(page)), box.size() * m_zoom));
}

// ---- Würfel ----

bool NoteCanvas::rollAgain(int page, const ElementPtr &e) {
    while (m_roll.now) rollTick();
    m_roll.page = m_book->pages[page];
    m_roll.before = m_roll.page->items;
    m_roll.now = e;
    m_roll.ticks = kRollTicks;
    m_rollTimer.start();
    rollTick();
    return true;
}

// Ein paar schnelle Zwischenwürfe, der letzte zählt. Erst der wird ein Schritt zum Rückgängigmachen.
void NoteCanvas::rollTick() {
    const int page = m_book && m_roll.now ? indexOf(m_roll.page) : -1;
    const int at = page < 0 ? -1 : int(m_roll.page->items.indexOf(m_roll.now));
    if (at < 0) {
        m_rollTimer.stop();
        m_roll = {};
        return;
    }
    const Element &old = *m_roll.now;
    const QVector<int> rolls = dice::rollsOf(calc::evaluate(old.dice));
    const double H = dice::heightOf(old);
    const QSizeF size = dice::size(old.dice, rolls, H);
    // Oben links bleibt stehen, auch wenn die Summe breiter wird
    QTransform turn;
    turn.rotate(old.angle);
    const QPointF corner = old.center - turn.map(QPointF(old.size.width() / 2, old.size.height() / 2));
    const ElementPtr now = makeDice(old.dice, rolls, old.color, corner + turn.map(QPointF(size.width() / 2, size.height() / 2)), size, old.angle);
    m_roll.page->items[at] = now;
    m_book->changed(page);
    invalidate(page, united(old.bounds(), now->bounds()));
    m_roll.now = now;
    if (--m_roll.ticks > 0) return;
    m_rollTimer.stop();
    Command c;
    c.changes << Change{m_roll.page, m_roll.before, m_roll.page->items};
    m_roll = {};
    push(c, false);
}
