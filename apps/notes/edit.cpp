// NoteCanvas: Radierer, Auswahl, Rückgängig, Seiten, Einfügen, Umblättern, Vokabelkarten
#include "canvas.h"
#include "i18n.h"
#include "textbox.h"
#include <QClipboard>
#include <QFileInfo>
#include <QGuiApplication>
#include <QImageReader>
#include <QMimeData>
#include <QQuickWindow>
#include <QSGImageNode>
#include <QSGTexture>
#include <cmath>

namespace {
double len(QPointF p) { return std::hypot(p.x(), p.y()); }
QPointF rot(QPointF p, double deg) {
    const double a = deg * M_PI / 180, c = std::cos(a), s = std::sin(a);
    return {p.x() * c - p.y() * s, p.x() * s + p.y() * c};
}
} // namespace

// ---- Radierer ----

void NoteCanvas::eraseAt(QPointF from, QPointF to) {
    const double radius = m_eraserSize / 2;
    int a = pageUnder(from), b = pageUnder(to);
    if (a > b) std::swap(a, b);
    for (int i = a; i <= b; i++) {
        Page &page = m_book->page(i);
        const QPointF f = toPage(i, from), t = toPage(i, to);
        const QRectF spot = QRectF(f, t).normalized().adjusted(-radius, -radius, radius, radius);
        QRectF dirty;
        Elements next;
        for (const ElementPtr &e : std::as_const(page.items)) {
            if (!e->dice.isEmpty() && !m_eraserMarkerOnly && e->corners().containsPoint(t, Qt::OddEvenFill)) { // Würfel gehen als Ganzes weg
                dirty = dirty.united(e->bounds());
                continue;
            }
            const bool candidate = e->kind == Element::Stroke && (!m_eraserMarkerOnly || e->highlighter()) && e->bounds().intersects(spot);
            if (!candidate || !ink::hits(e->pts, f, t, radius)) { next << e; continue; }
            dirty = dirty.isNull() ? e->bounds() : dirty.united(e->bounds());
            if (m_eraserMode == "whole") continue;
            QVector<const ink::Points *> others;
            if (m_eraserMode == "part")
                for (const ElementPtr &o : std::as_const(page.items))
                    if (o != e && o->kind == Element::Stroke && !o->highlighter() && o->bounds().intersects(e->bounds())) others << &o->pts;
            for (const ink::Points &part : m_eraserMode == "part" ? ink::cutToCrossings(e->pts, others, f, t, radius) : ink::cut(e->pts, f, t, radius)) next << makeStroke(e->pen, e->color, part);
        }
        if (dirty.isNull()) continue;
        if (!m_erased.contains(&page)) m_erased[&page] = page.items;
        page.items = next;
        m_book->changed(i);
        invalidate(i, dirty);
    }
}

// ---- Auswahl ----

void NoteCanvas::finishLasso() {
    if (m_lasso.size() < 3 || len(QPointF(m_lasso.boundingRect().width(), m_lasso.boundingRect().height())) * m_zoom < 12) {
        tapAt(m_downPos);
        return;
    }
    QPolygonF area = m_lasso.translated(-pageOrigin(m_strokePage));
    const QRectF box = area.boundingRect();
    Elements hit;
    for (const ElementPtr &e : std::as_const(m_book->page(m_strokePage).items)) {
        if (!e->bounds().intersects(box)) continue;
        if (e->kind != Element::Stroke) {
            if (area.containsPoint(e->center, Qt::OddEvenFill)) hit << e;
            continue;
        }
        double in = 0, all = 0; // nach Länge, nicht nach Punkten: Geraden haben kaum welche
        for (int i = 0; i < e->pts.size(); i++) {
            const double w = i ? len(e->pts[i].pos() - e->pts[i - 1].pos()) + 1e-3 : 1e-3;
            const QPointF q = i ? (e->pts[i].pos() + e->pts[i - 1].pos()) / 2 : e->pts[0].pos();
            all += w;
            if (area.containsPoint(q, Qt::OddEvenFill)) in += w;
        }
        if (in >= all * 0.55) hit << e;
    }
    select(m_strokePage, hit);
}

// Antippen wählt ein Bild aus (oberstes zuerst); mit Lasso auch einen Strich
bool NoteCanvas::tapAt(QPointF p) {
    if (!m_book || coveredAt(p)) return false;
    const int page = pageUnder(p);
    const QPointF q = toPage(page, p);
    if (m_tool == "text" || m_tool == "note") return textTap(p);
    const Elements &items = m_book->page(page).items;
    for (int i = items.size() - 1; i >= 0; i--) {
        const ElementPtr &e = items[i];
        if (e->kind != Element::Stroke ? e->corners().containsPoint(q, Qt::OddEvenFill)
                                      : m_tool == "lasso" && ink::hits(e->pts, q, q, 6 / m_zoom)) {
            if (!e->dice.isEmpty() && m_tool != "lasso") return rollAgain(page, e);
            if (m_sel.contains(e)) return true;
            clearSelection();
            select(page, e->kind == Element::Text ? withInk(page, e) : Elements{e});
            return true;
        }
    }
    clearSelection();
    return false;
}

void NoteCanvas::select(int page, const Elements &e) {
    m_sel = e;
    m_selPage = page;
    m_move = {};
    m_cropping = false;
    if (e.size() == 1 && e[0]->kind != Element::Stroke) {
        m_boxCenter = e[0]->center;
        m_boxAngle = e[0]->angle;
        m_box = QRectF(QPointF(-e[0]->size.width() / 2, -e[0]->size.height() / 2), e[0]->size);
    } else if (!e.isEmpty()) {
        QRectF b;
        for (const ElementPtr &x : e) b = b.isNull() ? x->bounds() : b.united(x->bounds());
        b.adjust(-1.5, -1.5, 1.5, 1.5);
        m_boxCenter = b.center();
        m_boxAngle = 0;
        m_box = b.translated(-m_boxCenter);
    }
    emit selectionChanged();
}

void NoteCanvas::clearSelection() {
    finishEdit();
    if (m_sel.isEmpty()) return;
    if (m_cropping) setCropping(false);
    if (m_floating) {
        m_floating = false;
        QRectF b = m_floatRect;
        m_float = {};
        invalidate(m_selPage, b);
    }
    m_sel.clear();
    m_handle = Handle::None;
    emit selectionChanged();
    update();
}

QRectF NoteCanvas::selectionBox() const {
    if (m_sel.isEmpty()) return {};
    const double k = std::sqrt(std::abs(m_move.determinant()));
    const QPointF c = toScreen(m_move.map(m_boxCenter) + pageOrigin(m_selPage));
    const QSizeF s = m_box.size() * k * m_zoom;
    return {c - QPointF(s.width(), s.height()) / 2, s};
}
double NoteCanvas::selectionAngle() const { return m_boxAngle + std::atan2(m_move.m12(), m_move.m11()) * 180 / M_PI; }

NoteCanvas::Handle NoteCanvas::handleAt(QPointF p, double r) const {
    if (m_sel.isEmpty()) return Handle::None;
    const QRectF b = selectionBox();
    const QPointF q = rot(p - b.center(), -selectionAngle()) + b.center();
    // Kleine Auswahl: Griffe schrumpfen, damit in der Mitte Platz zum Verschieben bleibt
    r = qMin(r, qMax(9.0, qMin(b.width(), b.height()) * 0.32));
    const std::pair<Handle, QPointF> corners[] = {{Handle::TopLeft, b.topLeft()}, {Handle::TopRight, b.topRight()}, {Handle::BottomRight, b.bottomRight()}, {Handle::BottomLeft, b.bottomLeft()}};
    for (const auto &[h, at] : corners) if (len(q - at) < r) return h;
    if (m_cropping) {
        const std::pair<Handle, QPointF> edges[] = {{Handle::Top, {b.center().x(), b.top()}}, {Handle::Right, {b.right(), b.center().y()}}, {Handle::Bottom, {b.center().x(), b.bottom()}}, {Handle::Left, {b.left(), b.center().y()}}};
        for (const auto &[h, at] : edges) if (len(q - at) < r) return h;
    } else if (len(q - QPointF(b.center().x(), b.top() - 30)) < qMin(r, 20.0)) {
        return Handle::Rotate;
    }
    return b.contains(q) ? Handle::Move : Handle::None;
}

ElementPtr NoteCanvas::cropPreview() const {
    const Element &e = *m_sel[0];
    const QSizeF full(e.size.width() / e.crop.width(), e.size.height() / e.crop.height());
    const QPointF tl(-e.size.width() / 2 - e.crop.x() * full.width(), -e.size.height() / 2 - e.crop.y() * full.height());
    const QRectF r(tl.x() + m_crop.x() * full.width(), tl.y() + m_crop.y() * full.height(), m_crop.width() * full.width(), m_crop.height() * full.height());
    return makeImage(e.asset, e.pdfPage, e.center + rot(r.center(), e.angle), r.size(), e.angle, m_crop);
}

void NoteCanvas::renderFloat() {
    Elements show = m_sel;
    Elements ghost;
    if (m_cropping) {
        const Element &e = *m_sel[0];
        const QRectF keep = m_crop;
        m_crop = QRectF(0, 0, 1, 1);
        ghost = {cropPreview()};
        m_crop = keep;
        Q_UNUSED(e);
        show = {cropPreview()};
    }
    if (m_resized) show = {m_resized};
    QRectF b;
    for (const Elements &l : {ghost, show})
        for (const ElementPtr &e : l) b = b.isNull() ? e->bounds() : b.united(e->bounds());
    b.adjust(-1.2, -1, 1.2, 2.6); // samt Schatten der Zettel
    const double s = qMin(m_scale, 4096 / qMax(b.width(), b.height()));
    QImage img(qMax(1, int(std::ceil(b.width() * s))), qMax(1, int(std::ceil(b.height() * s))), QImage::Format_ARGB32_Premultiplied);
    img.fill(Qt::transparent);
    QPainter p(&img);
    p.scale(s, s);
    p.translate(-b.topLeft());
    const PageStyle &style = m_book->pages[m_selPage]->style;
    p.setOpacity(0.32);
    for (const ElementPtr &e : std::as_const(ghost)) render::element(p, *e, style, m_book->dir, b, s, true);
    p.setOpacity(1);
    for (const ElementPtr &e : std::as_const(show)) render::element(p, *e, style, m_book->dir, b, s, true);
    p.end();
    m_float = img;
    m_floatRect = QRectF(b.topLeft(), QSizeF(img.size()) / s);
    m_floatRev++;
}

void NoteCanvas::beginTransform(QPointF p, Handle h) {
    m_action = Action::Transform;
    m_handle = h;
    m_downPos = p;
    m_move = {};
    if (!m_floating) {
        m_floating = true;
        renderFloat();
        invalidate(m_selPage, m_floatRect);
    }
    emit selectionChanged();
    update();
}

void NoteCanvas::updateTransform(QPointF screen) {
    const QPointF from = toPage(m_selPage, m_downPos), to = toPage(m_selPage, screen);
    if (m_cropping) {
        const Element &e = *m_sel[0];
        const QPointF d = rot(to - from, -e.angle);
        const QSizeF full(e.size.width() / e.crop.width(), e.size.height() / e.crop.height());
        const double dx = d.x() / full.width(), dy = d.y() / full.height(), least = 0.03;
        QRectF c = m_crop;
        const auto h = m_handle;
        if (h == Handle::Move) {
            c.translate(qBound(-c.left(), dx, 1 - c.right()), qBound(-c.top(), dy, 1 - c.bottom()));
        } else {
            if (h == Handle::Left || h == Handle::TopLeft || h == Handle::BottomLeft) c.setLeft(qBound(0.0, c.left() + dx, c.right() - least));
            if (h == Handle::Right || h == Handle::TopRight || h == Handle::BottomRight) c.setRight(qBound(c.left() + least, c.right() + dx, 1.0));
            if (h == Handle::Top || h == Handle::TopLeft || h == Handle::TopRight) c.setTop(qBound(0.0, c.top() + dy, c.bottom() - least));
            if (h == Handle::Bottom || h == Handle::BottomLeft || h == Handle::BottomRight) c.setBottom(qBound(c.top() + least, c.bottom() + dy, 1.0));
        }
        m_crop = c;
        m_downPos = screen;
        const ElementPtr now = cropPreview();
        m_boxCenter = now->center;
        m_box = QRectF(QPointF(-now->size.width() / 2, -now->size.height() / 2), now->size);
        renderFloat();
    } else if (m_handle == Handle::Move) {
        m_move = QTransform::fromTranslate(to.x() - from.x(), to.y() - from.y());
    } else if (m_handle == Handle::Rotate) {
        const QPointF a = from - m_boxCenter, b = to - m_boxCenter;
        double turn = (std::atan2(b.y(), b.x()) - std::atan2(a.y(), a.x())) * 180 / M_PI;
        const double near = std::round((m_boxAngle + turn) / 45) * 45 - m_boxAngle;
        if (std::abs(turn - near) < 3) turn = near;
        QTransform t;
        t.translate(m_boxCenter.x(), m_boxCenter.y());
        t.rotate(turn);
        t.translate(-m_boxCenter.x(), -m_boxCenter.y());
        m_move = t;
    } else if (m_sel.size() == 1 && m_sel[0]->kind == Element::Text) { // Feld: Rand ziehen, Schrift bleibt gleich groß
        const Element &e = *m_sel[0];
        const QPointF d = rot(to - from, -e.angle);
        const bool l = m_handle == Handle::TopLeft || m_handle == Handle::BottomLeft, t = m_handle == Handle::TopLeft || m_handle == Handle::TopRight;
        const double w = qMax(12.0, e.size.width() + (l ? -d.x() : d.x()));
        const double h = qMax(textbox::height(e.text, w), e.size.height() + (t ? -d.y() : d.y()));
        const QPointF shift((l ? -1 : 1) * (w - e.size.width()) / 2, (t ? -1 : 1) * (h - e.size.height()) / 2);
        m_resized = makeText(e.text, e.color, e.center + rot(shift, e.angle), {w, h}, e.angle);
        m_boxCenter = m_resized->center;
        m_box = QRectF(QPointF(-w / 2, -h / 2), QSizeF(w, h));
        renderFloat();
    } else { // Ecke: gleichmäßig, gegenüberliegende Ecke bleibt liegen
        const int sx = m_handle == Handle::TopLeft || m_handle == Handle::BottomLeft ? -1 : 1;
        const int sy = m_handle == Handle::TopLeft || m_handle == Handle::TopRight ? -1 : 1;
        const QPointF diag = rot(QPointF(sx * m_box.width(), sy * m_box.height()), m_boxAngle);
        const QPointF anchor = m_boxCenter - diag / 2;
        const QPointF d = to - from + diag;
        const double k = qBound(3 / len(diag), (d.x() * diag.x() + d.y() * diag.y()) / (len(diag) * len(diag)), 40.0);
        QTransform t;
        t.translate(anchor.x(), anchor.y());
        t.scale(k, k);
        t.translate(-anchor.x(), -anchor.y());
        m_move = t;
    }
    emit selectionChanged();
    update();
}

void NoteCanvas::endTransform() {
    m_action = Action::None;
    m_handle = Handle::None;
    if (m_cropping) { m_move = {}; return; } // gilt erst mit „Fertig“
    const QTransform t = m_move;
    const ElementPtr resized = std::exchange(m_resized, nullptr);
    m_move = {};
    m_floating = false;
    const QRectF was = m_floatRect;
    m_float = {};
    if (resized) {
        const ElementPtr now = resized->text.aligned ? textbox::aligned(*resized, m_book->pages[m_selPage]->style) : resized;
        Elements items = m_book->page(m_selPage).items;
        if (const int i = items.indexOf(m_sel[0]); i >= 0) items[i] = now;
        Command c;
        c.changes << Change{m_book->pages[m_selPage], m_book->pages[m_selPage]->items, items};
        push(c);
        invalidate(m_selPage, was);
        return select(m_selPage, {now});
    }
    if (t.isIdentity()) {
        invalidate(m_selPage, was);
        return;
    }
    const QPointF center = t.map(m_boxCenter) + pageOrigin(m_selPage);
    const int target = m_horizontal || infinite() ? m_selPage : pageAt(center.y());
    const QPointF shift = pageOrigin(m_selPage) - pageOrigin(target);
    const QTransform full = t * QTransform::fromTranslate(shift.x(), shift.y());
    Elements moved, stay = m_book->page(m_selPage).items;
    for (const ElementPtr &e : std::as_const(m_sel)) {
        ElementPtr n = transformed(*e, full);
        if (n->kind == Element::Text && n->text.aligned) n = textbox::aligned(*n, m_book->pages[target]->style); // rastet auf der Linie ein
        moved << n;
        const int i = stay.indexOf(e);
        if (i < 0) continue;
        if (target == m_selPage) stay[i] = n;
        else stay.removeAt(i);
    }
    Command c;
    c.changes << Change{m_book->pages[m_selPage], m_book->pages[m_selPage]->items, stay};
    if (target != m_selPage) c.changes << Change{m_book->pages[target], m_book->page(target).items, m_book->page(target).items + moved};
    push(c);
    select(target, moved);
}

void NoteCanvas::setCropping(bool on) {
    if (on == m_cropping || !selectedImage() || !m_sel[0]->dice.isEmpty()) return;
    if (on) {
        m_cropping = true;
        m_crop = m_sel[0]->crop;
        m_floating = true;
        renderFloat();
        invalidate(m_selPage, m_floatRect);
    } else {
        const ElementPtr old = m_sel[0], now = cropPreview();
        m_cropping = false;
        m_floating = false;
        m_float = {};
        if (now->crop != old->crop) {
            Elements items = m_book->page(m_selPage).items;
            if (const int i = items.indexOf(old); i >= 0) items[i] = now;
            Command c;
            c.changes << Change{m_book->pages[m_selPage], m_book->pages[m_selPage]->items, items};
            push(c);
            select(m_selPage, {now});
        } else {
            invalidate(m_selPage, m_floatRect);
        }
    }
    emit selectionChanged();
    update();
}

void NoteCanvas::deleteSelection() {
    if (m_sel.isEmpty()) return;
    const Elements gone = m_sel;
    const int page = m_selPage;
    clearSelection();
    Elements items = m_book->page(page).items;
    items.erase(std::remove_if(items.begin(), items.end(), [&](const ElementPtr &e) { return gone.contains(e); }), items.end());
    Command c;
    c.changes << Change{m_book->pages[page], m_book->pages[page]->items, items};
    push(c);
}

void NoteCanvas::copySelection() {
    if (m_sel.isEmpty()) return;
    if (m_cropping) setCropping(false);
    s_clip = m_sel;
    // Andere Programme bekommen ein Bild; das Merkmal sagt uns, dass es unsers ist
    PageSnap snap{m_book->pages[m_selPage]->style, m_book->dir, {}, -1, m_sel};
    snap.style.kind = "blank";
    snap.style.texture = false;
    QRectF b;
    for (const ElementPtr &e : std::as_const(m_sel)) b = b.isNull() ? e->bounds() : b.united(e->bounds());
    b.adjust(-1, -1, 1, 1);
    snap.style.infinite = true;
    auto *mime = new QMimeData;
    mime->setImageData(render::image(snap, b, qMin(12.0, 4000 / qMax(b.width(), b.height()))));
    mime->setData("application/x-nocta-notiz", m_book->dir.toUtf8());
    QGuiApplication::clipboard()->setMimeData(mime);
    emit historyChanged();
}

void NoteCanvas::cutSelection() { copySelection(); deleteSelection(); }

bool NoteCanvas::canPaste() const {
    const QMimeData *m = QGuiApplication::clipboard()->mimeData();
    return m && (m->hasFormat("application/x-nocta-notiz") || m->hasImage() || m->hasUrls());
}

void NoteCanvas::paste() {
    if (!m_book) return;
    const QMimeData *m = QGuiApplication::clipboard()->mimeData();
    if (!m) return;
    const QPointF at = toPage(m_current, {width() / 2, height() / 2});
    if (m->hasFormat("application/x-nocta-notiz") && !s_clip.isEmpty()) {
        const QString from = QString::fromUtf8(m->data("application/x-nocta-notiz"));
        QRectF b;
        for (const ElementPtr &e : std::as_const(s_clip)) b = b.isNull() ? e->bounds() : b.united(e->bounds());
        const QPointF d = at - b.center();
        Elements add;
        for (const ElementPtr &e : std::as_const(s_clip)) {
            if (e->kind == Element::Image && e->dice.isEmpty() && from != m_book->dir && m_book->addAsset(from + "/anhang/" + e->asset).isEmpty()) continue;
            add << transformed(*e, QTransform::fromTranslate(d.x(), d.y()));
        }
        Command c;
        c.changes << Change{m_book->pages[m_current], m_book->page(m_current).items, m_book->page(m_current).items + add};
        push(c);
        clearSelection();
        select(m_current, add);
        return;
    }
    if (m->hasUrls()) {
        for (const QUrl &u : m->urls())
            if (u.isLocalFile())
                if (const QString err = insertFile(u.toLocalFile(), false); !err.isEmpty()) emit message(err);
        return;
    }
    const QImage img = qvariant_cast<QImage>(m->imageData());
    if (img.isNull()) return;
    const QString name = m_book->addAsset(img);
    if (name.isEmpty()) return;
    const QSizeF page = infinite() ? QSizeF(210, 297) : m_book->pages[m_current]->style.size;
    const QSizeF s = QSizeF(img.size()).scaled(qMin(page.width() * 0.6, img.width() * 25.4 / 96), page.height() * 0.6, Qt::KeepAspectRatio);
    const ElementPtr e = makeImage(name, -1, at, s);
    Command c;
    c.changes << Change{m_book->pages[m_current], m_book->page(m_current).items, m_book->page(m_current).items + Elements{e}};
    push(c);
    clearSelection();
    select(m_current, {e});
}

void NoteCanvas::duplicateSelection() {
    if (m_sel.isEmpty()) return;
    if (m_cropping) setCropping(false);
    Elements add;
    for (const ElementPtr &e : std::as_const(m_sel)) add << transformed(*e, QTransform::fromTranslate(5, 5));
    const int page = m_selPage;
    Command c;
    c.changes << Change{m_book->pages[page], m_book->page(page).items, m_book->page(page).items + add};
    push(c);
    select(page, add);
}

void NoteCanvas::recolorSelection(const QColor &color) {
    if (m_sel.isEmpty()) return;
    Elements items = m_book->page(m_selPage).items, now;
    for (const ElementPtr &e : std::as_const(m_sel)) {
        const ElementPtr n = e->kind != Element::Image || !e->dice.isEmpty() ? recolored(*e, color.rgb()) : e;
        if (const int i = items.indexOf(e); i >= 0) items[i] = n;
        now << n;
    }
    Command c;
    c.changes << Change{m_book->pages[m_selPage], m_book->pages[m_selPage]->items, items};
    push(c);
    select(m_selPage, now);
}

void NoteCanvas::raiseSelection(bool front) {
    if (m_sel.isEmpty()) return;
    Elements rest, up;
    for (const ElementPtr &e : std::as_const(m_book->page(m_selPage).items)) (m_sel.contains(e) ? up : rest) << e;
    Command c;
    c.changes << Change{m_book->pages[m_selPage], m_book->pages[m_selPage]->items, front ? rest + up : up + rest};
    push(c);
}

void NoteCanvas::rotateSelection(double deg) {
    if (m_sel.isEmpty()) return;
    if (m_cropping) setCropping(false);
    beginTransform({}, Handle::Rotate);
    QTransform t;
    t.translate(m_boxCenter.x(), m_boxCenter.y());
    t.rotate(deg);
    t.translate(-m_boxCenter.x(), -m_boxCenter.y());
    m_move = t;
    endTransform();
}

// ---- Rückgängig ----

void NoteCanvas::setItems(const PagePtr &p, const Elements &items) {
    const int i = indexOf(p);
    if (i < 0) return;
    Elements &old = m_book->page(i).items;
    // Nur neu zeichnen, was sich unterscheidet
    QRectF dirty;
    const auto add = [&](const ElementPtr &e) { dirty = dirty.isNull() ? e->bounds() : dirty.united(e->bounds()); };
    QSet<const Element *> a, b;
    for (const ElementPtr &e : std::as_const(old)) a.insert(e.get());
    for (const ElementPtr &e : items) { b.insert(e.get()); if (!a.contains(e.get())) add(e); }
    for (const ElementPtr &e : std::as_const(old)) if (!b.contains(e.get())) add(e);
    if (dirty.isNull()) for (const ElementPtr &e : items) add(e); // nur die Reihenfolge
    old = items;
    m_book->changed(i);
    if (!dirty.isNull()) invalidate(i, dirty);
    for (NoteCanvas *v : std::as_const(m_open->views)) emit v->pageEdited(i);
}

void NoteCanvas::push(Command c, bool now) {
    if (now) apply(c, true);
    else for (const Change &x : std::as_const(c.changes)) for (NoteCanvas *v : std::as_const(m_open->views)) emit v->pageEdited(indexOf(x.page));
    m_open->undo << c;
    if (m_open->undo.size() > 200) m_open->undo.removeFirst();
    m_open->redo.clear();
    m_autosave.start();
    for (NoteCanvas *v : std::as_const(m_open->views)) emit v->historyChanged();
}

void NoteCanvas::apply(const Command &c, bool forward) {
    if (!c.pagesBefore.isEmpty() || !c.pagesAfter.isEmpty()) {
        QVector<std::pair<PagePtr, double>> at; // wo die anderen Flächen stehen: Seite und Abstand zu ihrer Oberkante
        for (const NoteCanvas *v : std::as_const(m_open->views)) at << std::pair{m_book->pages[v->m_current], v->m_off.y() - v->m_tops[v->m_current]};
        m_book->pages = forward ? c.pagesAfter : c.pagesBefore;
        for (const PagePtr &p : std::as_const(m_book->pages)) if (p->loaded && p->rev == 0) m_book->changed(indexOf(p));
        m_book->metaChanged();
        for (int i = 0; i < m_open->views.size(); i++) {
            NoteCanvas *v = m_open->views[i];
            v->m_gen++; // laufende Kacheln könnten zu entfernten Seiten gehören
            v->m_running = 0;
            for (auto it = v->m_tiles.begin(); it != v->m_tiles.end(); ++it) it->pending = false;
            v->m_tiles.removeIf([this](auto it) {
                return std::none_of(m_book->pages.cbegin(), m_book->pages.cend(), [&](const PagePtr &p) { return p.get() == it.key().page; });
            });
            v->m_oldTiles.clear();
            v->m_whole.clear();
            v->m_wholeGen++;
            v->m_turning = {};
            v->layoutPages();
            const int same = indexOf(at[i].first);
            v->m_current = same >= 0 ? same : qBound(0, v->m_current, pageCount() - 1);
            emit v->pagesChanged();
            if (v == this) {
                goToPage(forward ? c.currentAfter : c.currentBefore);
            } else if (same < 0 || v->m_horizontal || infinite()) {
                v->goToPage(v->m_current);
            } else { // bleibt bei seiner Seite, auch wenn davor eine dazukommt
                v->m_off.setY(v->m_tops[same] + at[i].second);
                v->viewMoved();
            }
            emit v->currentPageChanged();
        }
    }
    for (const auto &[p, s] : c.styles) {
        p->style = forward ? s.second : s.first;
        if (const int i = indexOf(p); i >= 0) {
            m_book->changed(i);
            for (NoteCanvas *v : std::as_const(m_open->views)) emit v->pageEdited(i);
        }
    }
    if (!c.styles.isEmpty())
        for (NoteCanvas *v : std::as_const(m_open->views)) {
            v->m_gen++;
            v->m_running = 0;
            v->m_tiles.clear();
            v->m_oldTiles.clear();
            v->m_whole.clear();
            v->m_wholeGen++;
            v->layoutPages();
            v->viewMoved();
            emit v->pagesChanged();
            emit v->currentPageChanged();
        }
    for (const Change &x : c.changes) setItems(x.page, forward ? x.after : x.before);
}

void NoteCanvas::undo() {
    if (!m_open || m_down) return;
    finishEdit();
    quietOthers();
    clearSelection();
    if (m_open->undo.isEmpty()) return;
    const Command c = m_open->undo.takeLast();
    apply(c, false);
    m_open->redo << c;
    m_autosave.start();
    for (NoteCanvas *v : std::as_const(m_open->views)) emit v->historyChanged();
}

void NoteCanvas::redo() {
    if (!m_open || m_down) return;
    finishEdit();
    quietOthers();
    clearSelection();
    if (m_open->redo.isEmpty()) return;
    const Command c = m_open->redo.takeLast();
    apply(c, true);
    m_open->undo << c;
    m_autosave.start();
    for (NoteCanvas *v : std::as_const(m_open->views)) emit v->historyChanged();
}

// ---- Seiten ----

QVariantMap NoteCanvas::pageStyle(int i) const {
    if (!m_book || i < 0 || i >= m_book->pages.size()) return {};
    return m_book->pages[i]->style.toJson().toVariantMap();
}

void NoteCanvas::setPageStyle(int i, const QVariantMap &style, bool all) {
    if (!m_book || i < 0 || i >= pageCount()) return;
    clearSelection();
    Command c;
    c.currentBefore = c.currentAfter = i;
    for (int k = all ? 0 : i; k <= (all ? pageCount() - 1 : i); k++) {
        const PagePtr &p = m_book->pages[k];
        PageStyle s = PageStyle::fromJson(QJsonObject::fromVariantMap(style));
        s.infinite = p->style.infinite;
        if (!p->bg.isEmpty()) s.size = p->style.size; // PDF-Seiten behalten ihr Format
        c.styles << std::make_pair(p, std::make_pair(p->style, s));
        // Getippter Text zieht auf die neuen Linien um
        Elements items = m_book->page(k).items;
        bool any = false;
        for (ElementPtr &e : items)
            if (e->kind == Element::Text && e->text.aligned) { e = textbox::aligned(*e, s); any = true; }
        if (any) c.changes << Change{p, m_book->page(k).items, items};
    }
    push(c);
}

void NoteCanvas::addPage(int after, const QVariantMap &style) {
    if (!m_book || infinite()) return;
    clearSelection();
    after = qBound(-1, after, pageCount() - 1);
    PageStyle s = style.isEmpty() ? m_book->pages[qMax(0, after)]->style : PageStyle::fromJson(QJsonObject::fromVariantMap(style));
    s.infinite = false;
    Command c;
    c.pagesBefore = c.pagesAfter = m_book->pages;
    c.pagesAfter.insert(after + 1, m_book->newPage(s));
    c.currentBefore = m_current;
    c.currentAfter = after + 1;
    push(c);
}

void NoteCanvas::duplicatePage(int i) {
    if (!m_book || infinite()) return;
    clearSelection();
    const Page &p = m_book->page(i);
    const PagePtr n = m_book->newPage(p.style);
    n->bg = p.bg;
    n->bgPage = p.bgPage;
    n->items = p.items;
    Command c;
    c.pagesBefore = c.pagesAfter = m_book->pages;
    c.pagesAfter.insert(i + 1, n);
    c.currentBefore = i;
    c.currentAfter = i + 1;
    push(c);
}

void NoteCanvas::deletePage(int i) {
    if (!m_book || infinite() || i < 0 || i >= pageCount()) return;
    clearSelection();
    m_book->page(i); // Inhalt bleibt für Rückgängig im Speicher
    Command c;
    c.pagesBefore = c.pagesAfter = m_book->pages;
    c.pagesAfter.removeAt(i);
    if (c.pagesAfter.isEmpty()) c.pagesAfter << m_book->newPage(m_book->pages[i]->style);
    c.currentBefore = i;
    c.currentAfter = qMin(i, int(c.pagesAfter.size()) - 1);
    push(c);
}

void NoteCanvas::movePage(int from, int to) {
    if (!m_book || from == to || from < 0 || to < 0 || from >= pageCount() || to >= pageCount()) return;
    clearSelection();
    Command c;
    c.pagesBefore = c.pagesAfter = m_book->pages;
    c.pagesAfter.move(from, to);
    c.currentBefore = from;
    c.currentAfter = to;
    push(c);
}

bool NoteCanvas::pageEmpty(int i) const {
    return !m_book || i < 0 || i >= pageCount() || (m_book->page(i).items.isEmpty() && m_book->pages[i]->bg.isEmpty());
}

QString NoteCanvas::insertFile(const QString &path, bool asPages, int pdfPage) {
    if (!m_book) return {};
    const bool pdf = QFileInfo(path).suffix().toLower() == "pdf";
    const int pages = pdf ? render::pdfPages(path) : 0;
    if (pdf && !pages) return nocta::tr("Dieses PDF lässt sich nicht lesen (beschädigt oder mit Passwort).");
    if (!pdf && !QImageReader(path).canRead()) return nocta::tr("Dieses Dateiformat wird nicht unterstützt.");
    QString error;
    const QString name = m_book->addAsset(path, &error);
    if (name.isEmpty()) return error;
    clearSelection();
    if (asPages && !infinite()) {
        Command c;
        c.pagesBefore = c.pagesAfter = m_book->pages;
        c.currentBefore = m_current;
        // Leeres Notizbuch mit einer Seite: die Datei ersetzt das leere Blatt
        const bool replace = pageCount() == 1 && pageEmpty(0);
        int at = replace ? 0 : m_current + 1;
        if (replace) c.pagesAfter.clear();
        c.currentAfter = at;
        for (int i = 0; i < qMax(1, pages); i++) {
            PageStyle s;
            s.kind = "blank";
            QSizeF size = render::assetSize(m_book->dir, name, pdf ? i : -1);
            if (size.isEmpty()) size = {210, 297};
            s.size = pdf ? size : size.scaled(size.width() > size.height() ? QSizeF(297, 297) : QSizeF(297, 297), Qt::KeepAspectRatio);
            const PagePtr p = m_book->newPage(s);
            p->bg = name;
            p->bgPage = pdf ? i : -1;
            c.pagesAfter.insert(at++, p);
        }
        push(c);
        return {};
    }
    QSizeF size = render::assetSize(m_book->dir, name, pdf ? pdfPage : -1);
    if (!pdf) size *= 25.4 / 96;
    const QSizeF page = infinite() ? QSizeF(210, 297) : m_book->pages[m_current]->style.size;
    const QSizeF most(page.width() * 0.62, page.height() * 0.5);
    if (size.width() > most.width() || size.height() > most.height()) size.scale(most, Qt::KeepAspectRatio);
    QPointF at = toPage(m_current, {width() / 2, height() / 2});
    if (!infinite()) at = {qBound(size.width() / 2, at.x(), page.width() - size.width() / 2), qBound(size.height() / 2, at.y(), page.height() - size.height() / 2)};
    const ElementPtr e = makeImage(name, pdf ? pdfPage : -1, at, size);
    Command c;
    c.changes << Change{m_book->pages[m_current], m_book->page(m_current).items, m_book->page(m_current).items + Elements{e}};
    push(c);
    select(m_current, {e});
    return {};
}

// ---- Umblättern ----

QImage NoteCanvas::pageImage(int i) const {
    const QSizeF s = m_book->pages[i]->style.size;
    const double z = qMin(qMin((freeWidth() - 32) / s.width(), (freeHeight() - 32) / s.height()), 40.0);
    return render::image(m_book->snap(i), QRectF(QPointF(0, 0), s), z * dpr());
}

void NoteCanvas::beginTurn(int dir, double grip) {
    if (!m_book || !m_horizontal || m_turning.active || m_down) return;
    int to = m_current + dir;
    if (to < 0) return;
    if (to >= pageCount()) { // hinter der letzten Seite kommt ein neues Blatt, wenn sie benutzt ist
        if (pageEmpty(m_current)) return;
        const int was = m_current;
        addPage(m_current);
        setCurrent(was);
        to = was + 1;
    }
    clearSelection();
    liveClear();
    static int rev = 0;
    const int leaf = dir > 0 ? m_current : to; // dieses Blatt bewegt sich
    Turning t;
    t.active = true;
    t.dir = dir;
    t.to = to;
    t.grip = qBound(0.1, grip, 0.9);
    t.rev = ++rev;
    t.front = pageImage(leaf);
    t.under = pageImage(dir > 0 ? to : m_current);
    // Rückseite: Papier, durch das die Vorderseite schwach scheint
    t.back = QImage(t.front.size(), QImage::Format_RGB32);
    t.back.fill(QColor(m_book->pages[leaf]->style.paper).darker(103));
    QPainter p(&t.back);
    p.setOpacity(0.13);
    p.drawImage(0, 0, t.front);
    p.end();
    m_turning = t;
    update();
}

void NoteCanvas::finishTurn(bool complete) {
    if (!m_turning.active) return;
    m_turning.settling = true;
    m_turning.target = complete ? 1 : 0;
    m_lastTick = m_clock.elapsed();
    if (!m_frame.isActive()) m_frame.start(8, this);
}

void NoteCanvas::turn(int dir) {
    if (!m_book) return;
    if (!m_horizontal) return goToPage(m_current + dir);
    m_zoom = fitZoom();
    viewMoved();
    beginTurn(dir, 0.72);
    finishTurn(true);
}

// ---- Vokabeln ----

namespace {
// Handschrift hält sich nicht an Kästchen: Wörter sitzen auf der Linie, Unterlängen ragen darunter.
// Darum wird nahe jeder Linie dort getrennt, wo am wenigsten Tinte liegt. Alle Trennungen werden
// zusammen gesucht und rücken möglichst gemeinsam, sonst landeten zwei Wörter auf einer Karte.
// Bei Gleichstand lieber unter der Linie, weil man auf ihr schreibt.
QVector<double> rowCuts(const Elements &items, double top, double step, int rows) {
    constexpr double bin = 0.25; // mm
    const int reach = int(0.45 * step / bin), options = 2 * reach + 1, bins = int((rows + 1) * step / bin) + 1;
    const double y0 = top - step / 2;
    QVector<double> ink(bins, 0);
    for (const ElementPtr &e : items) {
        if (e->kind != Element::Stroke) continue;
        for (int i = 1; i < e->pts.size(); i++) {
            const double a = std::min(e->pts[i - 1].y, e->pts[i].y), b = std::max(e->pts[i - 1].y, e->pts[i].y);
            const double len = QLineF(e->pts[i - 1].pos(), e->pts[i].pos()).length();
            const int from = int(std::floor((a - y0) / bin)), to = int(std::floor((b - y0) / bin));
            for (int k = qMax(0, from); k <= qMin(bins - 1, to); k++) ink[k] += len / (to - from + 1);
        }
    }
    const auto shift = [&](int o) { return (o - reach) * bin; };
    QVector<QVector<double>> sum(rows + 1, QVector<double>(options));
    QVector<QVector<int>> from(rows + 1, QVector<int>(options, 0));
    for (int r = 0; r <= rows; r++)
        for (int o = 0; o < options; o++) {
            const double d = shift(o);
            const int k = int(std::floor((top + r * step + d - y0) / bin));
            double before = r ? 1e18 : 0;
            for (int q = 0; r && q < options; q++) {
                const double c = sum[r - 1][q] + 2 * std::abs(shift(q) - d);
                if (c < before) { before = c; from[r][o] = q; }
            }
            sum[r][o] = before + (k >= 0 && k < bins ? ink[k] : 0) * 30 + (d < 0 ? -d * 1.4 : d);
        }
    QVector<double> cuts(rows + 1);
    int o = int(std::min_element(sum[rows].begin(), sum[rows].end()) - sum[rows].begin());
    for (int r = rows; r >= 0; r--) {
        cuts[r] = top + r * step + shift(o);
        o = from[r][o];
    }
    return cuts;
}
} // namespace

QVariantList NoteCanvas::vocabCards() {
    QVariantList out;
    for (int i = 0; m_book && i < pageCount(); i++) {
        const PageStyle s = m_book->pages[i]->style;
        if (s.kind != "vocab") continue;
        const double w = s.size.width(), top = 20;
        const int rows = int((s.size.height() - 4 - top) / s.spacing);
        const Elements &items = m_book->page(i).items;
        QVector<bool> left(rows, false), right(rows, false);
        const QVector<double> cuts = rowCuts(items, top, s.spacing, rows);
        QVector<bool> typed[2] = {QVector<bool>(rows, false), QVector<bool>(rows, false)};
        QVector<QRectF> written[2] = {QVector<QRectF>(rows), QVector<QRectF>(rows)};
        for (const ElementPtr &e : items) {
            const QPointF c = e->bounds().center();
            if (e->kind == Element::Text) { // getippt: ein Kasten kann mehrere Zeilen füllen
                const double y = e->center.y() - e->size.height() / 2, h = textbox::height(e->text, e->size.width());
                const int lines = qMax(1, qRound(h / s.spacing));
                const int from = qRound((y - top) / s.spacing);
                for (int k = qMax(0, from); k < qMin(rows, from + lines); k++) (c.x() < w / 2 ? left : right)[k] = typed[c.x() < w / 2 ? 0 : 1][k] = true;
                continue;
            }
            const int side = c.x() < w / 2 ? 0 : 1;
            const int r = int(std::upper_bound(cuts.begin(), cuts.end(), c.y()) - cuts.begin()) - 1;
            if (r < 0 || r >= rows) continue;
            (side ? right : left)[r] = true;
            written[side][r] |= e->bounds();
        }
        for (int r = 0; r < rows; r++) {
            if (!left[r] || !right[r]) continue;
            // Ober- und Unterlängen ragen über die Zeile
            // Ausschnitt um das Geschriebene, damit es groß in der Mitte der Karte steht
            const auto face = [&](int side) {
                const double x = side ? w / 2 + 1 : 8, wide = w / 2 - 9;
                if (typed[side][r]) return QRectF(x, top + r * s.spacing + 0.4, wide, s.spacing - 0.8);
                const QRectF ink = written[side][r].adjusted(-5, -1.5, 5, 1.5);
                const double fw = qBound(qMin(45.0, wide), qMax(ink.width(), ink.height() * 2), wide);
                return QRectF(ink.center().x() - fw / 2, ink.top(), fw, ink.height());
            };
            out << QVariantMap{{"id", m_book->pages[i]->id + ":" + QString::number(r)}, {"page", i},
                               {"front", face(0)}, {"back", face(1)}};
        }
    }
    return out;
}

QVariantMap NoteCanvas::vocabState() const { return m_book ? m_book->vocab.toVariantMap() : QVariantMap(); }
void NoteCanvas::setVocabState(const QVariantMap &s) {
    if (!m_book) return;
    m_book->vocab = QJsonObject::fromVariantMap(s);
    m_book->metaChanged();
    m_autosave.start();
}

// ---- Kleine Ansichten ----

PageThumb::PageThumb(QQuickItem *parent) : QQuickItem(parent) {
    setFlag(ItemHasContents);
    m_wait.setSingleShot(true);
    m_wait.setInterval(60);
    connect(&m_wait, &QTimer::timeout, this, &PageThumb::start);
}
PageThumb::~PageThumb() { ++*m_gen; }

void PageThumb::setCanvas(NoteCanvas *c) {
    if (c == m_canvas) return;
    if (m_canvas) m_canvas->disconnect(this);
    m_canvas = c;
    if (c) {
        connect(c, &NoteCanvas::pageEdited, this, [this](int p) { if (p == m_page) m_wait.start(500); });
        connect(c, &NoteCanvas::pagesChanged, this, [this] { refresh(); emit changed(); });
    }
    refresh();
    emit changed();
}

double PageThumb::ratio() const {
    if (!m_canvas || !m_canvas->book() || m_page < 0 || m_page >= m_canvas->pageCount()) return 1.414;
    if (!m_part.isEmpty()) return m_part.height() / m_part.width();
    const PageStyle &s = m_canvas->book()->pages[m_page]->style;
    return s.infinite ? 0.7 : s.size.height() / s.size.width();
}

void PageThumb::refresh() { m_wait.start(); }
void PageThumb::geometryChange(const QRectF &n, const QRectF &o) {
    QQuickItem::geometryChange(n, o);
    if (n.size() != o.size()) refresh();
}

void PageThumb::start() {
    const int gen = ++*m_gen;
    if (!m_canvas || !m_canvas->book() || m_page < 0 || m_page >= m_canvas->pageCount() || width() < 2 || !window()) return;
    PageSnap snap = m_canvas->book()->snap(m_page);
    if (!m_part.isEmpty()) { // Karte ohne angeschnittene Linien und ohne Reste der Nachbarzeilen
        snap.style.kind = "blank";
        snap.style.margin = false;
        const double mid = snap.style.size.width() / 2;
        snap.items.removeIf([&](const ElementPtr &e) {
            const QPointF c = e->bounds().center();
            return (c.x() < mid) != (m_part.center().x() < mid) || (e->kind == Element::Stroke && !m_part.contains(c));
        });
    }
    const QRectF part = m_part.isEmpty() ? render::contentRect(snap) : m_part;
    const double scale = width() * window()->effectiveDevicePixelRatio() / part.width();
    // canvas wartet beim Schließen auf seine Threads; das Ergebnis kommt nur, wenn es dieses Objekt noch gibt
    QPointer<PageThumb> self(this);
    m_canvas->pool()->start([self, gen, flag = m_gen, snap, part, scale, canvas = m_canvas.data()] {
        if (flag->load() != gen) return;
        const QImage img = render::image(snap, part, scale);
        QMetaObject::invokeMethod(canvas, [self, gen, flag, img] {
            if (!self || flag->load() != gen) return;
            self->m_img = img;
            self->m_new = true;
            self->update();
        }, Qt::QueuedConnection);
    }, -1); // Schreibfläche geht vor
}

QSGNode *PageThumb::updatePaintNode(QSGNode *old, UpdatePaintNodeData *) {
    auto *n = static_cast<QSGImageNode *>(old);
    if (m_img.isNull()) { delete n; return nullptr; }
    if (!n) {
        n = window()->createImageNode();
        n->setOwnsTexture(true);
        n->setFiltering(QSGTexture::Linear);
        m_new = true;
    }
    if (m_new) {
        n->setTexture(window()->createTextureFromImage(m_img, QQuickWindow::TextureIsOpaque));
        m_new = false;
    }
    const QSizeF s = QSizeF(m_img.size()).scaled(size(), Qt::KeepAspectRatio);
    // Auf ganze Bildpunkte, sonst bekommt das Bild dunkle Ränder
    n->setRect(QRectF(QPointF((width() - s.width()) / 2, (height() - s.height()) / 2).toPoint(), s.toSize()));
    return n;
}
