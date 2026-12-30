// NoteCanvas: getippter Text, Textfelder und Haftnotizen
#include "textbox.h"
#include "canvas.h"
#include <QQuickTextDocument>
#include <cmath>

namespace {
constexpr double kPt = 25.4 / 72;
QPointF rot(QPointF p, double deg) {
    const double a = deg * M_PI / 180, c = std::cos(a), s = std::sin(a);
    return {p.x() * c - p.y() * s, p.x() * s + p.y() * c};
}
} // namespace

ElementPtr NoteCanvas::textAt(int page, QPointF q) const {
    const Elements &items = m_book->page(page).items;
    for (int i = items.size() - 1; i >= 0; i--)
        if (items[i]->kind == Element::Text && items[i]->corners().containsPoint(q, Qt::OddEvenFill)) return items[i];
    return nullptr;
}

Elements NoteCanvas::withInk(int page, const ElementPtr &note) const {
    Elements out{note};
    if (!note->note()) return out;
    const Elements &items = m_book->page(page).items;
    const QPolygonF area = note->corners();
    for (int i = items.indexOf(note) + 1; i < items.size(); i++)
        if (area.containsPoint(items[i]->bounds().center(), Qt::OddEvenFill) && items[i]->bounds().width() <= note->size.width() * 1.1) out << items[i];
    return out;
}

bool NoteCanvas::selectedText() const {
    return !m_sel.isEmpty() && m_sel[0]->kind == Element::Text
        && std::none_of(m_sel.cbegin() + 1, m_sel.cend(), [](const ElementPtr &e) { return e->kind == Element::Text; });
}

TextStyle NoteCanvas::newText(bool note) const {
    TextStyle t;
    t.family = m_textStyle.value("family").toString();
    t.size = qBound(4.0, m_textStyle.value("size", 14).toDouble(), 400.0) * kPt;
    t.bold = m_textStyle.value("bold").toBool();
    t.italic = m_textStyle.value("italic").toBool();
    t.aligned = !note && m_textStyle.value("aligned", true).toBool();
    if (note) {
        const QColor c(m_textStyle.value("fill").toString());
        t.fill = c.isValid() ? c.rgb() : 0xffffe98a;
    }
    return t;
}

void NoteCanvas::placeText(int page, QRectF box, bool drawn, const QString &first) {
    const PageStyle &style = m_book->pages[page]->style;
    const bool note = m_tool == "note";
    TextStyle t = newText(note);
    t.frame = drawn && !note && m_textStyle.value("frame", true).toBool();
    t.text = first;
    const QColor c(m_textStyle.value("color").toString());
    const QRgb color = note ? 0xff26303a : c.isValid() ? c.rgb() : 0xff1c2733;
    if (note && !drawn) box = QRectF(box.topLeft() - QPointF(30, 12), QSizeF(60, 60));
    if (note && !infinite()) {
        box.moveLeft(qBound(2.0, box.left(), qMax(2.0, style.size.width() - box.width() - 2)));
        box.moveTop(qBound(2.0, box.top(), qMax(2.0, style.size.height() - box.height() - 2)));
    }
    if (!note && !drawn) { // frei getippt: bis zum rechten Rand, Grundlinie nah am Tipp
        double x = box.left(), right = infinite() ? x + 130 : style.size.width() - 10;
        if (!infinite()) {
            const double edge = textbox::leftEdge(style);
            if (style.kind == "vocab") {
                const double mid = style.size.width() / 2;
                const bool l = x < mid;
                x = l ? 10 : mid + 2;
                right = l ? mid - 2 : right;
            } else if (std::abs(x - edge) < 9 || x < edge) {
                x = edge;
            }
            if (style.kind == "cornell" && box.left() < 60) { x = 10; right = 60; }
            x = qMin(x, right - 25);
        }
        t.pitch = textbox::pitchFor(t, style);
        const double base = textbox::baseline(t);
        // Der Tipp liegt zwischen zwei Linien: geschrieben wird auf der unteren
        const double down = t.pitch > 0 ? textbox::ruling(style).step * 0.42 : t.size * 0.35;
        box = QRectF(x, box.top() + down - base, right - x, 1);
    }
    const ElementPtr e = textbox::aligned(*makeText(t, color, box.center(), box.size()), style);
    startEdit(page, e, true);
}

void NoteCanvas::startEdit(int page, const ElementPtr &e, bool fresh) {
    clearSelection();
    quietOthers();
    m_editPage = m_book->pages[page];
    m_editBefore = m_book->page(page).items;
    m_editFresh = fresh;
    m_edit = e;
    if (fresh) {
        m_editPage->items << e;
        m_book->changed(page);
    }
    invalidate(page, e->bounds().adjusted(-1, -1, 1, 3));
    emit editChanged();
    emit editStarted();
    emit selectionChanged();
}

void NoteCanvas::replaceEdit(const ElementPtr &now, bool repaint) {
    const int page = indexOf(m_editPage);
    const int i = m_editPage->items.indexOf(m_edit);
    if (page < 0 || i < 0) return;
    const QRectF was = m_edit->bounds();
    m_editPage->items[i] = now;
    m_edit = now;
    m_book->changed(page);
    m_autosave.start();
    // Laufende Kacheln kennen noch das alte Element und würden dessen Wörter malen
    const QRectF dirty = was.united(now->bounds()).adjusted(-1, -1, 1, 3);
    for (NoteCanvas *v : std::as_const(m_open->views)) if (v != this || repaint || m_running) v->repaint(page, dirty);
    emit editChanged();
}

void NoteCanvas::setEditText(const QString &text) {
    if (!m_edit || m_edit->text.text == text) return;
    const Element &e = *m_edit;
    TextStyle t = e.text;
    t.text = text;
    const bool box = t.frame || qAlpha(t.fill);
    const double h = box ? qMax(e.size.height(), textbox::height(t, e.size.width())) : textbox::height(t, e.size.width());
    const QPointF shift = rot({0, (h - e.size.height()) / 2}, e.angle);
    replaceEdit(makeText(t, e.color, e.center + shift, {e.size.width(), h}, e.angle), box && std::abs(h - e.size.height()) > 0.01);
}

ElementPtr NoteCanvas::styled(const Element &e, const QVariantMap &s, const PageStyle &page) const {
    TextStyle t = e.text;
    QRgb color = e.color;
    // Oberkante der Schrift bleibt stehen, wenn sie größer wird
    const double base = textbox::baseline(t), oldSize = t.size;
    if (s.contains("family")) t.family = s.value("family").toString();
    if (s.contains("size")) t.size = qBound(4.0, s.value("size").toDouble(), 400.0) * kPt;
    if (s.contains("bold")) t.bold = s.value("bold").toBool();
    if (s.contains("italic")) t.italic = s.value("italic").toBool();
    if (s.contains("frame") && !qAlpha(t.fill)) t.frame = s.value("frame").toBool();
    if (s.contains("aligned") && !qAlpha(t.fill)) t.aligned = s.value("aligned").toBool();
    if (s.contains("fill") && qAlpha(t.fill)) t.fill = QColor(s.value("fill").toString()).rgb();
    if (s.contains("color")) color = QColor(s.value("color").toString()).rgb();
    t.pitch = textbox::pitchFor(t, page);
    const bool box = t.frame || qAlpha(t.fill);
    const double h = box ? qMax(e.size.height(), textbox::height(t, e.size.width())) : textbox::height(t, e.size.width());
    double top = -e.size.height() / 2;
    if (!box && t.aligned) top += base - textbox::baseline(t) + (t.size - oldSize) * 0.4;
    return textbox::aligned(*makeText(t, color, e.center + rot({0, top + h / 2}, e.angle), {e.size.width(), h}, e.angle), page);
}

void NoteCanvas::styleText(const QVariantMap &s) {
    if (m_edit) return replaceEdit(styled(*m_edit, s, m_editPage->style), true);
    bool any = false;
    Elements items = m_sel.isEmpty() ? Elements() : m_book->page(m_selPage).items, now;
    for (const ElementPtr &e : std::as_const(m_sel)) {
        const ElementPtr n = e->kind == Element::Text ? styled(*e, s, m_book->pages[m_selPage]->style) : e;
        if (n != e) { any = true; if (const int i = items.indexOf(e); i >= 0) items[i] = n; }
        now << n;
    }
    if (!any) return;
    Command c;
    c.changes << Change{m_book->pages[m_selPage], m_book->pages[m_selPage]->items, items};
    push(c);
    select(m_selPage, now);
}

void NoteCanvas::finishEdit(bool thenSelect) {
    if (!m_edit) return;
    const ElementPtr e = std::exchange(m_edit, nullptr);
    const PagePtr p = std::exchange(m_editPage, nullptr);
    const Elements before = std::exchange(m_editBefore, {});
    const bool empty = e->text.text.trimmed().isEmpty() && !e->text.frame && !e->note();
    if (empty) p->items.removeOne(e);
    const int page = indexOf(p);
    if (page >= 0) {
        m_book->changed(page);
        invalidate(page, e->bounds().adjusted(-1, -1, 1, 3));
        if (p->items != before) {
            Command c;
            c.changes << Change{p, before, p->items};
            push(c, false);
        }
    }
    emit editChanged();
    if (thenSelect && !empty && page >= 0) select(page, withInk(page, e));
}

void NoteCanvas::editSelection() {
    if (!selectedText()) return;
    const ElementPtr e = m_sel[0];
    startEdit(m_selPage, e, false);
}

// Antippen: vorhandenen Text bearbeiten, sonst neuen anfangen
bool NoteCanvas::textTap(QPointF p) {
    if (m_edit || selected()) { clearSelection(); return true; }
    const int page = pageUnder(p);
    const QPointF q = toPage(page, p);
    if (const ElementPtr e = textAt(page, q)) { startEdit(page, e, false); return true; }
    if (!pageRect(page).contains(toDoc(p))) return false;
    placeText(page, QRectF(q, QSizeF(1, 1)), false);
    return true;
}

QRectF NoteCanvas::draft() const {
    if (!m_down || m_action != Action::Field) return {};
    const QRectF r = QRectF(m_downPos, m_lastPos).normalized();
    return r.width() > 14 && r.height() > 8 ? r : QRectF();
}

void NoteCanvas::finishField() {
    const QRectF r = draft();
    if (r.isNull()) {
        if (std::hypot(m_lastPos.x() - m_downPos.x(), m_lastPos.y() - m_downPos.y()) < 12) textTap(m_downPos);
        return;
    }
    QRectF box(toPage(m_strokePage, r.topLeft()), toPage(m_strokePage, r.bottomRight()));
    if (!infinite()) box = box.intersected(QRectF(QPointF(0, 0), m_book->pages[m_strokePage]->style.size));
    if (box.isEmpty()) return;
    box.setWidth(qMax(box.width(), 15.0));
    placeText(m_strokePage, box, true);
}

void NoteCanvas::typeText(const QString &first) {
    if (!m_book || m_edit || m_down) return;
    clearSelection();
    const PageStyle &s = m_book->pages[m_current]->style;
    double bottom = infinite() ? toPage(0, {0, height() * 0.3}).y() : 0;
    const textbox::Ruling r = textbox::ruling(s);
    const double line = r.step > 0 ? r.step : 8;
    if (!infinite()) bottom = r.step > 0 && r.first > 0 ? r.first - line : 12;
    for (const ElementPtr &e : std::as_const(m_book->page(m_current).items))
        if (e->kind != Element::Image || !infinite()) bottom = qMax(bottom, e->bounds().bottom());
    if (!infinite()) bottom = qMin(bottom, s.size.height() - 2 * line);
    placeText(m_current, QRectF(infinite() ? toPage(0, {60, 0}).x() : 0, bottom + line * 0.45, 1, 1), false, first);
    reveal(editBox());
}

QRectF NoteCanvas::editBox() const {
    if (!m_edit) return {};
    const double pad = textbox::pad(m_edit->text);
    const QPointF c = toScreen(m_edit->center + pageOrigin(int(m_book->pages.indexOf(m_editPage))));
    const QSizeF s((m_edit->size.width() - 2 * pad) * m_zoom, (m_edit->size.height() - 2 * pad) * m_zoom);
    return {c - QPointF(s.width(), s.height()) / 2, s};
}

QVariantMap NoteCanvas::editStyle() const {
    const ElementPtr e = m_edit ? m_edit : selectedText() ? m_sel[0] : nullptr;
    if (!e) return {};
    const TextStyle &t = e->text;
    return {{"text", t.text}, {"family", t.family}, {"size", std::round(t.size / kPt * 10) / 10}, {"bold", t.bold}, {"italic", t.italic},
            {"frame", t.frame}, {"aligned", t.aligned}, {"color", QColor(e->color).name()}, {"note", e->note()},
            {"fill", e->note() ? QColor(t.fill).name() : QString()}, {"angle", e->angle}, {"unit", textbox::kUnit},
            {"pixel", textbox::font(t).pixelSize()}, {"pad", textbox::pad(t)}};
}

void NoteCanvas::formatDocument(QObject *o) {
    auto *q = qobject_cast<QQuickTextDocument *>(o);
    if (q && m_edit) textbox::format(q->textDocument(), m_edit->text);
}

void NoteCanvas::reveal(const QRectF &r) {
    const double low = height() - m_bottom - 30, high = m_top + 20;
    double dy = 0;
    if (r.bottom() > low) dy = r.bottom() - low;
    else if (r.top() < high) dy = r.top() - high;
    if (qFuzzyIsNull(dy)) return;
    m_off.ry() += dy / m_zoom;
    viewMoved();
}
