// Setzt den Bogen auf A4: Karten in drei Spalten, danach Texte, Slot-Tabelle und Links über die volle Breite.
// QPdfWriter kennt keine Links. Sie kommen als zweite Fassung ans Ende der Datei (inkrementelles Update nach PDF 1.4, 3.4.5).
#include "pdf.h"
#include <QAbstractTextDocumentLayout>
#include <QFile>
#include <QImage>
#include <QPageLayout>
#include <QPainter>
#include <QPainterPath>
#include <QPdfWriter>
#include <QRegularExpression>
#include <QSaveFile>
#include <QTextBlock>
#include <QTextDocument>
#include <QUrl>
#include <memory>
#include <vector>

namespace {
constexpr double W = 595.28, H = 841.89, MX = 28.3, MY = 31, GAP = 7, COL = (W - 2 * MX - 2 * GAP) / 3, PAD = 6, BETWEEN = 6.5;
const char *CSS = "a{color:#17222b;text-decoration:none} a.w{color:#0a6f64;text-decoration:underline} a.src{color:#ffffff;font-size:6.6px;font-weight:700} a.num{color:#0f8576;font-size:6.6px;font-weight:700}"
                  "a.more{color:#0a6f64;font-size:7px;font-weight:500} .h1{font-size:19px;font-weight:700} .h2{font-size:7.6px;font-weight:600;color:#0f8576} .h3{font-size:9.8px} .hb{font-size:10.5px;font-weight:700} .hd{padding-left:14px}"
                  ".p{font-size:7.8px;color:#4c5b65} .l{color:#4c5b65} .t{color:#0f8576;font-size:7px} .mod{font-size:11.5px;font-weight:700;color:#0f8576} .pad{padding-left:6px} th{color:#4c5b65;font-weight:600}";

struct Link { int page; QRectF r; QString to; };
struct Spot { int page; double x, y; };
using Doc = std::unique_ptr<QTextDocument>;

Doc make(const QString &html, double width, double size = 8.6) {
    auto d = std::make_unique<QTextDocument>();
    QFont f("Inter");
    f.setPixelSize(qRound(size));
    f.setHintingPreference(QFont::PreferNoHinting);
    d->setUseDesignMetrics(true);
    d->setDefaultFont(f);
    d->setDocumentMargin(0);
    d->setDefaultStyleSheet(QString("body,td,th,p,span,b{font-size:%1px;color:#17222b}").arg(size) + CSS);
    d->setHtml("<body>" + html + "</body>");
    d->setTextWidth(width);
    return d;
}

struct Row { Doc d; double h = 0; bool line = false, keep = false, text = false; QImage img; };
struct Card { std::vector<Row> rows; double h = 0; };   // die erste Zeile ist die Überschrift
struct Piece { int card, from, to; double x, y, h; };

class Sheet {
public:
    QPainter p;
    QPdfWriter w;
    double s = 1;
    int page = 0;
    QList<Link> links;
    QHash<QString, Spot> spots;

    explicit Sheet(const QString &path) : w(path) {
        w.setResolution(600);
        w.setPageSize(QPageSize(QPageSize::A4));
        w.setPageMargins(QMarginsF(0, 0, 0, 0));
        w.setCreator("Character Sheets");
        s = 600 / 72.0;
    }
    bool begin() { if (!p.begin(&w)) return false; p.scale(s, s); p.setRenderHint(QPainter::Antialiasing); p.setRenderHint(QPainter::SmoothPixmapTransform); return true; }
    void next() { w.newPage(); ++page; }

    // Zeichnet ein Stück Text und merkt sich Ziele und Links darin. from/to schneiden waagerecht (lange Texte über Seiten)
    void draw(QTextDocument &d, double x, double y, double from = 0, double to = 1e9) {
        auto *lay = d.documentLayout();
        const int first = links.size();
        QHash<int, QString> kinds; // welche Links kleine Schildchen sind
        for (QTextBlock b = d.begin(); b.isValid(); b = b.next()) {
            const QRectF br = lay->blockBoundingRect(b);
            const auto *tl = b.layout();
            for (auto it = b.begin(); !it.atEnd(); ++it) {
                const QTextFragment f = it.fragment();
                const QTextCharFormat c = f.charFormat();
                const int a = f.position() - b.position(), e = a + f.length();
                for (const QString &n : c.anchorNames()) {
                    const QTextLine l = tl->lineForTextPosition(a);
                    if (!l.isValid()) continue;
                    const double ly = br.y() + l.y();
                    if (ly >= from - 0.1 && ly < to && !spots.contains(n)) spots.insert(n, {page, x + br.x() + l.cursorToX(a), y + ly - from});
                }
                if (c.anchorHref().isEmpty()) continue;
                const QString kind = c.toolTip();
                for (int i = 0; i < tl->lineCount(); ++i) { // ein Link kann über mehrere Zeilen gehen
                    const QTextLine l = tl->lineAt(i);
                    const int u = qMax(a, l.textStart()), v = qMin(e, l.textStart() + l.textLength());
                    const double ly = br.y() + l.y();
                    if (u >= v || ly < from - 0.1 || ly >= to) continue;
                    const double x1 = l.cursorToX(u), x2 = l.cursorToX(v);
                    QRectF r(x + br.x() + x1, y + ly - from, x2 - x1, l.height());
                    if (!kind.isEmpty()) {
                        const double h = kind == "more" ? 9 : 8.8, mid = y + ly - from + l.ascent() - (kind == "more" ? 2.5 : 2.35);
                        QRectF q(r.x(), mid - h / 2, r.width(), h);
                        r = q;
                    }
                    if (!kind.isEmpty() && links.size() > first && links.last().page == page && links.last().to == c.anchorHref() && qAbs(links.last().r.right() - r.left()) < 0.6 && qAbs(links.last().r.y() - r.y()) < 0.1) {
                        links.last().r |= r; continue;
                    }
                    if (!kind.isEmpty()) kinds.insert(links.size(), kind);
                    links.append({page, r, c.anchorHref()});
                }
            }
        }
        for (int i = first; i < links.size(); ++i) {
            const QString kind = kinds.value(i);
            if (kind.isEmpty()) continue;
            QRectF &q = links[i].r;
            const double h = q.height();
            if (q.width() < h) q.adjust(-(h - q.width()) / 2, 0, (h - q.width()) / 2, 0);
            p.setPen(kind == "more" ? Qt::NoPen : QPen(QColor(kind == "src" ? "#2563c9" : "#0f8576"), 0.8));
            p.setBrush(QColor(kind == "src" ? "#2563c9" : kind == "more" ? "#e2f3f0" : "#ffffff"));
            p.drawRoundedRect(q, h / 2, h / 2);
        }
        p.save();
        p.translate(x, y - from);
        QAbstractTextDocumentLayout::PaintContext ctx;
        ctx.palette.setColor(QPalette::Text, QColor("#17222b"));
        if (to < 1e8) { ctx.clip = QRectF(0, from, d.textWidth(), to - from); p.setClipRect(ctx.clip); }
        lay->draw(&p, ctx);
        p.restore();
    }
};

Row row(const QVariantMap &m, double width) {
    Row r;
    r.line = m.value("line").toBool(); r.keep = m.value("keep").toBool(); r.text = m.value("text").toBool();
    r.d = make(m.value("h").toString(), width, r.text ? 8.8 : 8.6);
    r.h = r.d->size().height() + (r.line ? 5 : 2.4);
    return r;
}

// Karten ab `card`/`from` auf drei Spalten der Höhe `room` verteilen; gibt zurück, wo es weitergeht
QList<Piece> flow(const std::vector<Card> &cards, int &card, int &from, double top, double room, double full) {
    QList<Piece> out;
    int col = 0;
    double y = 0;
    while (card < int(cards.size())) {
        const Card &c = cards[card];
        double h = 2 * PAD;
        int to = from;
        while (to < int(c.rows.size()) && y + h + c.rows[to].h <= room) h += c.rows[to++].h;
        const bool all = to == int(c.rows.size());
        // Was in eine leere Spalte passt, wird nicht zerschnitten; eine Überschrift steht nie allein unten
        const bool wait = !all && y > 0 && (c.h <= full * 0.72 || to - from < 3);
        if (wait || (to == from && y > 0)) { if (++col > 2) return out; y = 0; continue; }
        if (to == from) h += c.rows[to++].h; // höher als eine Seite: dann eben darüber hinaus
        out.append({card, from, to, MX + col * (COL + GAP), top + y, h});
        y += h + BETWEEN;
        if (to == int(c.rows.size())) { ++card; from = 0; } else { from = to; if (++col > 2) return out; y = 0; }
    }
    return out;
}

QByteArray num(double v) { return QByteArray::number(v, 'f', 2); }
QByteArray str(const QString &s) { // Adressen sind reines ASCII
    QByteArray o = "(";
    for (const char c : QUrl(s).toEncoded()) { if (c == '(' || c == ')' || c == '\\') o += '\\'; o += c; }
    return o + ")";
}

// Links als Anmerkungen anhängen: Jede Seite verweist schon auf ein (leeres) Feld „Annots“, das hier neu geschrieben wird
QString annotate(const QString &path, const Sheet &s) {
    QFile f(path);
    if (!f.open(QIODevice::ReadOnly)) return f.errorString();
    QByteArray pdf = f.readAll();
    f.close();
    // Objekte über das Verzeichnis der Datei (xref) finden. Den Inhalt zu durchsuchen geht schief: In Bildern steht alles Mögliche,
    // und ein Bild direkt vor einer Seite verdeckte deren Eintrag
    static const QRegularExpression start("startxref\\s+(\\d+)\\s+%%EOF\\s*$"), type("/Type\\s*/(Pages|Page)\\b"), kids("/Kids\\s*\\[([^\\]]*)\\]"), ref("(\\d+) 0 R"), ann("/Annots\\s+(\\d+) 0 R"),
        root("/Root\\s+(\\d+) 0 R"), tree("/Pages\\s+(\\d+) 0 R");
    const auto st = start.match(QString::fromLatin1(pdf.right(200)));
    const qint64 at0 = st.hasMatch() ? st.captured(1).toLongLong() : -1;
    if (at0 < 0 || at0 >= pdf.size() || pdf.mid(at0, 4) != "xref") return "no index";
    const qsizetype tp = pdf.indexOf("trailer", at0), td = pdf.indexOf("<<", tp), te = pdf.lastIndexOf(">>");
    if (tp < 0 || td < 0 || te < td) return "no trailer";
    QHash<int, qint64> offs;
    const QList<QByteArray> tab = pdf.mid(at0 + 4, tp - at0 - 4).simplified().split(' '); // „erstes Anzahl“, dann je „Stelle Nummer n|f“
    for (qsizetype i = 0; i + 1 < tab.size();) {
        const int first = tab[i].toInt(), n = tab[i + 1].toInt();
        i += 2;
        for (int k = 0; k < n && i + 2 < tab.size(); ++k, i += 3) if (tab[i + 2] == "n") offs.insert(first + k, tab[i].toLongLong());
    }
    const auto dict = [&](int n) { // Text eines Objekts ohne seinen Datenstrom
        const qint64 a = offs.value(n, -1);
        if (a < 0 || a >= pdf.size()) return QString();
        const qsizetype e = pdf.indexOf("endobj", a), q = pdf.indexOf("stream", a);
        return QString::fromLatin1(pdf.mid(a, (q > 0 && q < e ? q : e) - a));
    };
    const QByteArray trailer = pdf.mid(td + 2, te - td - 2);
    QList<int> pages, annots, todo{tree.match(dict(root.match(QString::fromLatin1(trailer)).captured(1).toInt())).captured(1).toInt()};
    for (int guard = 0; !todo.isEmpty() && guard < 100000; ++guard) { // Seitenbaum von vorn nach hinten
        const int n = todo.takeFirst();
        const QString d = dict(n), what = type.match(d).captured(1);
        if (what == "Page") { pages << n; annots << ann.match(d).captured(1).toInt(); }
        else if (what == "Pages") { int k = 0; for (auto it = ref.globalMatch(kids.match(d).captured(1)); it.hasNext();) todo.insert(k++, it.next().captured(1).toInt()); }
    }
    if (pages.size() != s.page + 1 || annots.contains(0)) return QString("%1 of %2 pages").arg(pages.size() - annots.count(0)).arg(s.page + 1);

    QByteArray add = pdf.endsWith('\n') ? "" : "\n", xref = "xref\n";
    for (int i = 0; i < pages.size(); ++i) {
        QByteArray a;
        for (const Link &l : s.links) {
            if (l.page != i) continue;
            QByteArray act;
            if (l.to.startsWith('#')) {
                const auto it = s.spots.constFind(l.to.mid(1));
                if (it == s.spots.cend()) continue;
                act = "/Dest [" + QByteArray::number(pages[it->page]) + " 0 R /XYZ 0 " + num(qMin(H, H - it->y + 14)) + " null]";
            } else act = "/A << /S /URI /URI " + str(l.to) + " >>";
            a += "<< /Type /Annot /Subtype /Link /Border [0 0 0] /Rect [" + num(l.r.left()) + " " + num(H - l.r.bottom()) + " " + num(l.r.right()) + " " + num(H - l.r.top()) + "] " + act + " >>\n";
        }
        if (a.isEmpty()) continue;
        const QByteArray at = QByteArray::number(pdf.size() + add.size()).rightJustified(10, '0');
        add += QByteArray::number(annots[i]) + " 0 obj\n[\n" + a + "]\nendobj\n";
        xref += QByteArray::number(annots[i]) + " 1\n" + at + " 00000 n \n";
    }
    const qint64 x = pdf.size() + add.size();
    QByteArray tl = trailer.trimmed();
    tl.replace(QRegularExpression("/Prev \\d+").match(tl).captured().toLatin1(), "");
    add += xref + "trailer\n<<\n" + tl + "\n/Prev " + st.captured(1).toLatin1() + "\n>>\nstartxref\n" + QByteArray::number(x) + "\n%%EOF\n";
    QSaveFile o(path);
    if (!o.open(QIODevice::WriteOnly) || o.write(pdf + add) < 0 || !o.commit()) return o.errorString();
    return {};
}
} // namespace

QString writePdf(const QVariantMap &doc, const QString &path, QString *note) {
    {
        QFile probe(path);
        if (!probe.open(QIODevice::WriteOnly)) return probe.errorString();
    }
    Sheet s(path);
    s.w.setTitle(doc.value("title").toString());
    if (!s.begin()) return "the file could not be written";

    // ---- Kopf ----
    const double full = W - 2 * MX;
    Doc head = make(doc.value("head").toString(), full);
    s.draw(*head, MX, MY);
    const double hh = head->size().height() + 5;
    s.p.setPen(QPen(QColor("#0f8576"), 1.6));
    s.p.drawLine(QPointF(MX, MY + hh), QPointF(W - MX, MY + hh));

    // ---- Karten ----
    std::vector<Card> cards;
    for (const QVariant &v : doc.value("cards").toList()) {
        const QVariantMap m = v.toMap();
        Card c;
        c.rows.push_back(row({{"h", m.value("title")}}, COL - 2 * PAD));
        c.rows.back().h += 1;
        for (const QVariant &r : m.value("rows").toList()) c.rows.push_back(row(r.toMap(), COL - 2 * PAD));
        if (c.rows.size() > 1 && c.rows[1].line) { c.rows[1].line = false; c.rows[1].h -= 2.6; }
        const QString file = QUrl(m.value("img").toString()).toLocalFile();
        const QImage img = file.isEmpty() ? QImage() : QImage(file);
        if (!img.isNull()) {
            Row r;
            const QSizeF z = QSizeF(img.size()).scaled(COL - 2 * PAD, qMin(210.0, double(img.height())), Qt::KeepAspectRatio);
            r.img = img.scaled((z * 3).toSize(), Qt::KeepAspectRatio, Qt::SmoothTransformation).convertToFormat(QImage::Format_ARGB32);
            r.h = z.height() + 5;
            c.rows.push_back(std::move(r));
        }
        c.h = 2 * PAD;
        for (const Row &r : c.rows) c.h += r.h;
        cards.push_back(std::move(c));
    }
    int card = 0, from = 0;
    double top = MY + hh + 8, under = top;
    const double tall = H - 2 * MY;
    while (card < int(cards.size())) {
        double room = H - MY - top;
        const int c0 = card, f0 = from;
        QList<Piece> got = flow(cards, card, from, top, room, tall);
        if (card >= int(cards.size())) { // letzte Seite: so niedrig wie möglich, damit die Spalten gleich lang sind
            for (double lo = 0, hi = room; hi - lo > 4;) {
                const double mid = (lo + hi) / 2;
                int c = c0, f = f0;
                const QList<Piece> t = flow(cards, c, f, top, mid, tall);
                bool fits = c >= int(cards.size());
                for (const Piece &x : t) fits = fits && x.y + x.h <= top + mid + 0.5 && (x.from == 0 || x.card == c0) && x.to == int(cards[x.card].rows.size());
                if (fits) { hi = mid; got = t; } else lo = mid;
            }
        }
        for (const Piece &x : got) {
            s.p.setPen(QPen(QColor("#cfd9dc"), 0.7)); s.p.setBrush(QColor("#fbfdfd"));
            s.p.drawRoundedRect(QRectF(x.x, x.y, COL, x.h), 5.5, 5.5);
            double y = x.y + PAD;
            for (int i = x.from; i < x.to; ++i) {
                Row &r = cards[x.card].rows[i];
                if (!r.d) { const double w = r.img.width() / 3.0; s.p.drawImage(QRectF(x.x + (COL - w) / 2, y + 3, w, r.img.height() / 3.0), r.img); }
                else {
                    if (r.line && i > x.from) { s.p.setPen(QPen(QColor("#e3eaec"), 0.5)); s.p.drawLine(QPointF(x.x + PAD, y), QPointF(x.x + COL - PAD, y)); }
                    s.draw(*r.d, x.x + PAD, y + (r.line && i > x.from ? 2.5 : 0));
                }
                y += r.h;
            }
            under = qMax(under, x.y + x.h);
        }
        if (card < int(cards.size())) { s.next(); top = MY; under = top; }
    }

    // ---- hinten ----
    double y = 1e9;
    for (const QVariant &v : doc.value("ends").toList()) {
        const QVariantMap m = v.toMap();
        Doc t = make("<b style=\"font-size:11px;color:#0f8576\">" + m.value("title").toString() + "</b>", full, 11);
        const double th = t->size().height() + 10;
        std::vector<Row> rows;
        for (const QVariant &r : m.value("rows").toList()) rows.push_back(row(r.toMap(), full));
        if (rows.empty()) continue;
        if (y > 1e8 || y + 14 + th + qMin(rows[0].h, 60.0) + (rows.size() > 1 ? 24 : 0) > H - MY) { s.next(); y = MY; } else y += 14;
        s.draw(*t, MX, y);
        s.p.setPen(QPen(QColor("#0f8576"), 1)); s.p.drawLine(QPointF(MX, y + th - 6), QPointF(W - MX, y + th - 6));
        y += th;
        for (size_t i = 0; i < rows.size(); ++i) {
            Row &r = rows[i];
            if (r.text) { // zeilenweise, über Seiten hinweg
                QList<double> cuts;
                for (QTextBlock b = r.d->begin(); b.isValid(); b = b.next()) for (int l = 0; l < b.layout()->lineCount(); ++l) { const QTextLine q = b.layout()->lineAt(l); cuts << r.d->documentLayout()->blockBoundingRect(b).y() + q.y() + q.height(); }
                double a = 0;
                for (int c = 0; c < cuts.size();) {
                    int e = c;
                    while (e < cuts.size() && y + cuts[e] - a <= H - MY) ++e;
                    if (e == c) { if (y > MY) { s.next(); y = MY; continue; } ++e; }
                    s.draw(*r.d, MX, y, a, cuts[e - 1] + 0.5);
                    y += cuts[e - 1] - a; a = cuts[e - 1]; c = e;
                }
                y += 9;
                continue;
            }
            if (y + r.h + (r.keep ? 26 : 0) > H - MY && y > MY) { s.next(); y = MY; }
            s.draw(*r.d, MX, y + (r.line ? 2.5 : 0));
            y += r.h;
            if (r.line) { s.p.setPen(QPen(QColor("#e3eaec"), 0.5)); s.p.drawLine(QPointF(MX, y), QPointF(W - MX, y)); }
        }
    }
    s.p.end();
    // Das PDF ist jetzt fertig. Klappt nur das Anhängen der Links nicht, bleibt es so, wie es ist
    const QString why = annotate(path, s);
    if (!why.isEmpty() && note) *note = why;
    return {};
}
