#include "calc.h"
#include <QCoreApplication>
#include <QRandomGenerator>
#include <QRegularExpression>
#include <cerrno>
#include <cmath>
#include <sys/random.h>

namespace calc {
namespace {

struct Tr { Q_DECLARE_TR_FUNCTIONS(calc) };

// So stehen die Wörter in der zurechtgelegten Zeile: sin cos tan, ihre Umkehrungen, ln, log
const QString kNames = QStringLiteral("SKTABCNL");
const QString kRaised = QStringLiteral("⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻"), kPlain = QStringLiteral("0123456789+-");

constexpr int kMaxDice = 100, kMaxSides = 1000;

// a + b·x + c·x²
struct Poly {
    long double a = 0, b = 0, c = 0;
    bool constant() const { return b == 0 && c == 0; }
};

struct Parser {
    QString s;
    const Roll &roll;
    QVector<Dice> dice;
    int i = 0;
    bool minus = false; // Vorzeichen, unter dem gerade gelesen wird
    bool ok = true;
    QString error;

    QChar peek() const { return i < s.size() ? s[i] : QChar(); }
    bool take(QChar c) { if (peek() != c) return false; i++; return true; }
    Poly fail(const QString &why = {}) {
        if (ok) error = why;
        ok = false;
        return {};
    }

    Poly sum() {
        const bool outer = minus;
        bool neg = false;
        if (take('-')) neg = true;
        else take('+');
        Poly r;
        for (bool first = true; ok; first = false) {
            if (!first) {
                if (take('+')) neg = false;
                else if (take('-')) neg = true;
                else break;
            }
            minus = outer != neg;
            const Poly t = product();
            const int k = neg ? -1 : 1;
            r = {r.a + k * t.a, r.b + k * t.b, r.c + k * t.c};
        }
        minus = outer;
        return r;
    }

    Poly product() {
        Poly r = factor();
        while (ok) {
            if (take('*')) r = times(r, factor());
            else if (peek() == 'x' || peek() == 'r' || kNames.contains(peek()) || (peek() == '(' && i && s[i - 1] != '(')) r = times(r, factor()); // 2x, 3(4+1), 2√9
            else if (take('/')) {
                const Poly d = factor();
                if (!ok) break;
                if (!d.constant()) return fail();
                if (d.a == 0) return fail(Tr::tr("Durch 0 teilen geht nicht"));
                r = {r.a / d.a, r.b / d.a, r.c / d.a};
            } else break;
        }
        return r;
    }

    Poly times(const Poly &p, const Poly &q) {
        if ((p.c != 0 && !q.constant()) || (q.c != 0 && !p.constant())) return fail(Tr::tr("Nur bis x²"));
        return {p.a * q.a, p.a * q.b + p.b * q.a, p.a * q.c + p.b * q.b + p.c * q.a};
    }

    Poly factor() {
        if (take('-')) { const Poly r = factor(); return {-r.a, -r.b, -r.c}; } // −3² ist −9
        const QChar name = peek();
        if (kNames.contains(name)) {
            i++;
            Poly up{1, 0, 0};
            const bool raised = take('^'); // sin²(30)
            if (raised) up = factor();
            const bool inverse = raised && up.constant() && up.a == -1 && QStringLiteral("SKT").contains(name);
            const Poly v = factor();
            if (!ok) return {};
            const Poly got = named(inverse ? kNames[kNames.indexOf(name) + 3] : name, v);
            return ok && raised && !inverse ? power(got, up) : got;
        }
        if (take('r')) { // r(n) und dann, woraus
            const Poly n = atom(), v = factor();
            if (!ok) return {};
            if (!n.constant() || !v.constant() || n.a < 1 || n.a != std::floor(n.a)) return fail();
            const bool odd = std::fmod(n.a, 2) == 1;
            if (v.a < 0 && !odd) return fail(Tr::tr("Aus einer negativen Zahl gibt es hier keine Wurzel"));
            const long double got = n.a == 2 ? std::sqrt(v.a) : n.a == 3 ? std::cbrt(v.a) : std::copysign(std::pow(std::abs(v.a), 1 / n.a), v.a);
            return {got, 0, 0};
        }
        const Poly r = atom();
        return ok && take('^') ? power(r, factor()) : r;
    }

    Poly power(const Poly &p, const Poly &up) {
        if (!ok) return {};
        if (!up.constant()) return fail();
        if (!p.constant()) {
            if (up.a == 2) return times(p, p);
            return up.a == 1 ? p : fail(Tr::tr("Nur bis x²"));
        }
        if (p.a == 0 && up.a < 0) return fail(Tr::tr("Durch 0 teilen geht nicht"));
        if (p.a < 0 && up.a != std::floor(up.a)) return fail(Tr::tr("Aus einer negativen Zahl gibt es hier keine Wurzel"));
        return {std::pow(p.a, up.a), 0, 0};
    }

    // Winkel in Grad
    Poly named(QChar name, const Poly &p) {
        if (!p.constant()) return fail();
        const long double deg = std::acos(-1.0L) / 180, v = p.a, turn = std::fmod(v, 360) * deg;
        switch (name.unicode()) {
        case 'S': return {std::sin(turn), 0, 0};
        case 'K': return {std::cos(turn), 0, 0};
        case 'T': return std::abs(std::cos(turn)) < 1e-12L ? fail(Tr::tr("Den Tangens gibt es dort nicht")) : Poly{std::tan(turn), 0, 0};
        case 'A': case 'B':
            if (std::abs(v) > 1) return fail(Tr::tr("Diesen Winkel gibt es nicht"));
            return {(name == 'A' ? std::asin(v) : std::acos(v)) / deg, 0, 0};
        case 'C': return {std::atan(v) / deg, 0, 0};
        default:
            if (v <= 0) return fail(Tr::tr("Den Logarithmus gibt es nur für Zahlen über 0"));
            return {name == 'N' ? std::log(v) : std::log10(v), 0, 0};
        }
    }

    Poly atom() {
        if (take('(')) {
            const Poly r = sum();
            return take(')') ? r : fail();
        }
        if (take('x')) return {0, 1, 0};
        QString n;
        while (peek().isDigit() || peek() == '.') n += s[i++];
        if (peek() == 'd') {
            i++;
            QString m;
            while (peek().isDigit()) m += s[i++];
            if (n.contains('.') || m.isEmpty()) return fail();
            const int count = n.isEmpty() ? 1 : n.toInt(), sides = m.toInt();
            if (count < 1 || sides < 2) return fail();
            if (count > kMaxDice || sides > kMaxSides) return fail(Tr::tr("Höchstens %1 Würfel mit %2 Seiten").arg(kMaxDice).arg(kMaxSides));
            Dice d{sides, minus, {}};
            long double total = 0;
            for (int k = 0; k < count; k++) { d.rolls << roll(sides); total += d.rolls.last(); }
            dice << d;
            return {total, 0, 0};
        }
        bool good = false;
        const double v = n.toDouble(&good);
        good = good && n[0].isDigit() && n.back().isDigit(); // „60.“ ist ein verlesener Doppelpunkt
        return good ? Poly{v, 0, 0} : fail();
    }
};

// Punkte und Kommas in Zahlen: 1.250 und 1.250,5 sind Tausender, 1.5 und 1,5 Kommazahlen
QString plainNumber(QString n) {
    static const QRegularExpression german(QStringLiteral("^[1-9]\\d{0,2}(\\.\\d{3})+(,\\d+)?$")), english(QStringLiteral("^[1-9]\\d{0,2}(,\\d{3})+\\.\\d+$"));
    if (german.match(n).hasMatch()) return n.remove('.').replace(',', '.');
    if (english.match(n).hasMatch()) return n.remove(',');
    return n.replace(',', '.');
}

QString normalized(const QString &line) {
    QString t = line.toLower();
    t.replace(QChar(0x2212), '-').replace(QChar(0x2013), '-').replace(QChar(0x00D7), 'x').replace(QChar(0x00B7), '*');
    t.replace(QChar(0x00F7), '/').replace(':', '/').replace('w', 'd').remove(' ').remove(QChar(0x00B0));
    static const std::pair<const char *, char> words[] = {{"arcsin", 'A'}, {"arccos", 'B'}, {"arctan", 'C'}, {"asin", 'A'}, {"acos", 'B'}, {"atan", 'C'},
                                                          {"sin", 'S'}, {"cos", 'K'}, {"tan", 'T'}, {"ln", 'N'}, {"log", 'L'}};
    for (const auto &[word, sign] : words) t.replace(QLatin1String(word), QString(QLatin1Char(sign)));
    // Hochgestelltes vor einer Wurzel ist ihr Exponent, sonst eine Potenz
    for (int i = 0; i < t.size(); i++) {
        int j = i;
        QString up;
        while (j < t.size() && kRaised.contains(t[j])) up += kPlain[kRaised.indexOf(t[j++])];
        const bool root = j < t.size() && t[j] == QChar(0x221A);
        if (!root && j == i) continue;
        const QString to = root ? "r(" + (up.isEmpty() ? QStringLiteral("2") : up) + ")" : "^(" + up + ")";
        t.replace(i, j - i + root, to);
        i += int(to.size()) - 1;
    }
    QString out;
    for (int i = 0; i < t.size();) {
        if (t[i].isDigit()) {
            int j = i;
            while (j < t.size() && (t[j].isDigit() || t[j] == '.' || t[j] == ',')) j++;
            out += plainNumber(t.mid(i, j - i));
            i = j;
            continue;
        }
        // mal oder unbekannt? Mal steht zwischen zwei fertigen Teilen
        if (t[i] == 'x' && i && i + 1 < t.size() && (t[i - 1].isDigit() || t[i - 1] == ')')
            && (t[i + 1].isDigit() || t[i + 1].isUpper() || QStringLiteral("(xdr").contains(t[i + 1]))) out += '*';
        else out += t[i];
        i++;
    }
    return out;
}

} // namespace

int roll(int sides) {
    // Werte über dem letzten vollen Vielfachen verwerfen, sonst kämen kleine Zahlen öfter
    const quint32 n = quint32(qMax(1, sides)), limit = 0xffffffffu - (0xffffffffu % n + 1) % n;
    for (;;) {
        quint32 v = 0;
        ssize_t got;
        do got = getrandom(&v, sizeof v, 0); while (got < 0 && errno == EINTR);
        if (got != ssize_t(sizeof v)) v = QRandomGenerator::system()->generate();
        if (v <= limit) return int(v % n) + 1;
    }
}

bool hasUnknown(const QString &line) { return normalized(line).contains('x'); }

Result evaluate(const QString &line, const Roll &roll) {
    Result r;
    QString s = normalized(line);
    if (s.endsWith('=')) s.chop(1);
    const QStringList sides = s.split('=');
    if (sides.size() > 2 || s.isEmpty()) return r;
    const bool unknown = s.contains('x');
    if (unknown != (sides.size() == 2)) return r;
    Poly p[2];
    for (int k = 0; k < sides.size(); k++) {
        Parser q{sides[k], roll, {}, 0, false, true, {}};
        p[k] = q.sum();
        if (q.ok && q.i != q.s.size()) q.fail();
        if (!q.ok) { r.error = q.error; return r; }
        r.dice += q.dice;
    }
    if (!unknown) {
        if (!std::isfinite(double(p[0].a)) || std::abs(p[0].a) >= 1e15L) { r.error = Tr::tr("Das Ergebnis ist zu groß"); return r; }
        r.values = {double(p[0].a)};
        r.ok = true;
        return r;
    }
    r.equation = true;
    if (!r.dice.isEmpty()) { r.dice.clear(); return r; }
    const long double a = p[0].c - p[1].c, b = p[0].b - p[1].b, c = p[0].a - p[1].a;
    if (a == 0 && b == 0) {
        r.error = c == 0 ? Tr::tr("Stimmt für jedes x") : Tr::tr("Dafür gibt es kein x");
        return r;
    }
    if (a == 0) {
        r.values = {double(-c / b)};
    } else {
        const long double d = b * b - 4 * a * c;
        if (d < 0) { r.error = Tr::tr("Dafür gibt es kein x"); return r; }
        r.values = {double((-b - std::sqrt(d)) / (2 * a))};
        if (d > 0) r.values << double((-b + std::sqrt(d)) / (2 * a));
        std::sort(r.values.begin(), r.values.end());
    }
    r.ok = true;
    return r;
}

QString number(double v, bool comma) {
    QString s = QString::number(v, 'f', 4);
    while (s.endsWith('0')) s.chop(1);
    if (s.endsWith('.')) s.chop(1);
    if (s == "-0") s = "0";
    return comma ? s.replace('.', ',') : s;
}

QString pretty(const QString &line) {
    QString s = line, out;
    const bool timesOnly = s.contains('=') && !s.endsWith('=');
    s.remove(' ');
    for (int i = 0; i < s.size(); i++) {
        const QChar c = s[i];
        const bool binary = i && s[i - 1] != '(' && !QStringLiteral("+-*x:/÷=^").contains(s[i - 1]);
        if (c == '-') out += binary ? QStringLiteral(" − ") : QStringLiteral("−");
        else if (c == '*' || (c == 'x' && !timesOnly)) out += QStringLiteral(" × ");
        else if (c == 'x' && binary && i + 1 < s.size() && s[i + 1].isDigit()) out += QStringLiteral(" × ");
        else if (c == '+' || c == ':' || c == '/' || c == QChar(0x00F7) || c == '=') out += ' ' + QString(c) + ' ';
        else out += c;
    }
    return out.trimmed();
}

} // namespace calc
