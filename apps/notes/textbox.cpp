#include "textbox.h"
#include <QAbstractTextDocumentLayout>
#include <QTextBlock>
#include <QTextCursor>
#include <QTextLayout>
#include <cmath>

namespace textbox {

double pad(const TextStyle &t) { return qAlpha(t.fill) ? 4 : t.frame ? 1.8 : 0; }

QFont font(const TextStyle &t) {
    QFont f(t.family);
    f.setPixelSize(qMax(1, qRound(t.size * kUnit)));
    f.setBold(t.bold);
    f.setItalic(t.italic);
    f.setHintingPreference(QFont::PreferNoHinting);
    return f;
}

void format(QTextDocument *d, const TextStyle &t) {
    QTextBlockFormat f;
    if (t.pitch > 0) f.setLineHeight(t.pitch * kUnit, QTextBlockFormat::FixedHeight);
    else f.setLineHeight(118, QTextBlockFormat::ProportionalHeight);
    QTextCursor c(d);
    c.select(QTextCursor::Document);
    c.mergeBlockFormat(f);
}

namespace {
void fill(QTextDocument &d, const TextStyle &t, double width) {
    d.setUndoRedoEnabled(false);
    d.setDocumentMargin(0);
    d.setDefaultFont(font(t));
    QTextOption o = d.defaultTextOption();
    o.setWrapMode(QTextOption::WrapAtWordBoundaryOrAnywhere);
    d.setDefaultTextOption(o);
    d.setPlainText(t.text);
    format(&d, t);
    d.setTextWidth(qMax(1.0, (width - 2 * pad(t)) * kUnit));
}
} // namespace

double height(const TextStyle &t, double width) {
    QTextDocument d;
    fill(d, t, width);
    return d.size().height() / kUnit + 2 * pad(t);
}

double baseline(const TextStyle &t) {
    TextStyle one = t;
    one.text = "x";
    QTextDocument d;
    fill(d, one, 500);
    d.size();
    const QTextLayout *l = d.firstBlock().layout();
    return (d.documentLayout()->blockBoundingRect(d.firstBlock()).y() + l->lineAt(0).y() + l->lineAt(0).ascent()) / kUnit + pad(t);
}

void paint(QPainter &p, const Element &e, bool words) {
    const TextStyle &t = e.text;
    p.save();
    p.setRenderHint(QPainter::Antialiasing);
    p.translate(e.center);
    p.rotate(e.angle);
    p.translate(-e.size.width() / 2, -e.size.height() / 2);
    const QRectF box(QPointF(0, 0), e.size);
    if (qAlpha(t.fill)) { // Haftnotiz: weicher Schatten, untere Ecke leicht abgehoben
        p.setPen(Qt::NoPen);
        for (int i = 0; i < 5; i++) {
            p.setBrush(QColor(0, 0, 0, 10));
            p.drawRoundedRect(box.adjusted(-0.2 * i, 0.5, 0.2 * i, 0.4 + 0.45 * i), 0.8, 0.8);
        }
        const QColor c(t.fill);
        QLinearGradient g(0, 0, 0, box.height());
        g.setColorAt(0, c.darker(104));
        g.setColorAt(qMin(0.5, 7 / box.height()), c);
        g.setColorAt(1, c.lighter(103));
        const double k = qMin(7.0, qMin(box.width(), box.height()) * 0.18);
        QPainterPath s;
        s.moveTo(0, 0);
        s.lineTo(box.right(), 0);
        s.lineTo(box.right(), box.bottom() - k);
        s.quadTo(box.right() - k * 0.25, box.bottom() - k * 0.25, box.right() - k, box.bottom());
        s.lineTo(0, box.bottom());
        s.closeSubpath();
        p.fillPath(s, g);
        QPainterPath fold;
        fold.moveTo(box.right(), box.bottom() - k);
        fold.quadTo(box.right() - k * 0.55, box.bottom() - k * 0.85, box.right() - k * 0.8, box.bottom() - k * 0.75);
        fold.quadTo(box.right() - k * 0.8, box.bottom() - k * 0.4, box.right() - k, box.bottom());
        fold.quadTo(box.right() - k * 0.25, box.bottom() - k * 0.25, box.right(), box.bottom() - k);
        p.fillPath(fold, c.darker(114));
    } else if (t.frame) {
        QColor c(e.color);
        c.setAlphaF(0.45);
        p.setPen(QPen(c, 0.25));
        p.setBrush(Qt::NoBrush);
        p.drawRoundedRect(box, 1.2, 1.2);
    }
    if (words && !t.text.isEmpty()) {
        QTextDocument d;
        fill(d, t, e.size.width());
        p.translate(pad(t), pad(t));
        p.scale(1 / kUnit, 1 / kUnit);
        QAbstractTextDocumentLayout::PaintContext ctx;
        ctx.palette.setColor(QPalette::Text, QColor(e.color));
        d.documentLayout()->draw(&p, ctx);
    }
    p.restore();
}

Ruling ruling(const PageStyle &s) {
    const double d = s.spacing;
    if (s.kind == "lined") return {s.infinite ? 0 : qMax(18.0, 2 * d), d};
    if (s.kind == "college" || s.kind == "legal") return {s.infinite ? 0.0 : 28.0, d};
    if (s.kind == "grid" || s.kind == "dots") return {0, d};
    if (s.kind == "cornell") return {26, d};
    if (s.kind == "script") return {(s.infinite ? 0 : qMax(18.0, 2 * d)) + 2 * d, 4 * d};
    if (s.kind == "vocab") return {20, d};
    return {};
}

double leftEdge(const PageStyle &s) {
    if (s.kind == "legal" || s.kind == "college") return 35;
    if (s.kind == "cornell") return 65;
    if (s.kind == "vocab") return 10;
    if (s.margin) return s.size.width() > 150 ? 27 : 17;
    return s.kind == "grid" || s.kind == "dots" ? 2 * s.spacing : 12;
}

double pitchFor(const TextStyle &t, const PageStyle &s) {
    const Ruling r = ruling(s);
    return t.aligned && r.step > 0 ? r.step * qMax(1.0, std::ceil(t.size / r.step - 0.02)) : 0;
}

ElementPtr aligned(const Element &e, const PageStyle &s) {
    TextStyle t = e.text;
    if (std::abs(std::remainder(e.angle, 360)) > 0.5) t.aligned = false; // gedreht: keine Linie passt
    t.pitch = pitchFor(t, s);
    double top = e.center.y() - e.size.height() / 2;
    if (t.pitch > 0) {
        const Ruling r = ruling(s);
        // Die Grundlinie liegt eine Haaresbreite über der Linie, wie von Hand geschrieben
        const double lift = 0.045 * r.step + 0.1, base = top + baseline(t) + lift;
        double line = r.first + std::round((base - r.first) / r.step) * r.step;
        if (!s.infinite) line = qMax(line, r.first);
        top = line - baseline(t) - lift;
    }
    const double h = qMax(e.size.height(), height(t, e.size.width()));
    return makeText(t, e.color, {e.center.x(), top + h / 2}, {e.size.width(), h}, e.angle);
}

} // namespace textbox
