// NoteCanvas: Eingabe von Stift, Finger, Maus und Touchpad
#include "canvas.h"
#include "device.h"
#include "ruler.h"
#include <QCursor>
#include <QGuiApplication>
#include <QNativeGestureEvent>
#include <QQuickWindow>
#include <QScreen>
#include <QTabletEvent>
#include <cmath>

namespace {
constexpr double kSlop = 9;       // so weit darf ein Finger wackeln (Pixel)
constexpr int kHoldMs = 420;      // Strich halten = gerade
constexpr int kEraserHoldMs = 180;   // Radiertaste so lange halten, dann bleibt der Radierer. Antippen löst nichts aus
constexpr int kEraserSwapMs = 90;    // so schnell setzt niemand neu an
constexpr int kEraserAwayMs = 5000;
constexpr int kGrabMs = 190;      // Bild halten = greifen
constexpr double kSnapStart = 26, kSnapEnd = 18; // Pixel: so nah rastet eine gehaltene Linie an einem Ende ein
constexpr qint64 kPalmUndo = 450, kSwipeUndo = 1200; // so lange vor dem Stift kann die Hand gelandet sein
double len(QPointF p) { return std::hypot(p.x(), p.y()); }
double dot(QPointF a, QPointF b) { return a.x() * b.x() + a.y() * b.y(); }
QPointF rot(QPointF p, double deg) {
    const double a = deg * M_PI / 180, c = std::cos(a), s = std::sin(a);
    return {p.x() * c - p.y() * s, p.x() * s + p.y() * c};
}
double pixelsPerCm(const QQuickItem *i) {
    const QScreen *s = i->window() ? i->window()->screen() : nullptr;
    const double dpi = s ? s->physicalDotsPerInch() : 96;
    return qBound(20.0, (dpi < 60 ? 96 : dpi) / 2.54, 120.0); // manche Bildschirme verraten ihre Größe nicht
}
} // namespace

// ---- Stift ----

bool NoteCanvas::coveredAt(QPointF p) const {
    for (const QVariant &v : m_covers) {
        const auto *i = qobject_cast<QQuickItem *>(v.value<QObject *>());
        if (i && i->isVisible() && i->opacity() > 0.05 && i->contains(i->mapFromItem(this, p))) return true;
    }
    return false;
}

bool NoteCanvas::eventFilter(QObject *o, QEvent *e) {
    switch (e->type()) {
    case QEvent::TabletEnterProximity: {
        m_palm.near = true;
        // Die Hand war schneller als der Stift: ihr Schubser zählt nicht
        if (m_palm.mode && (m_touch == Touch::Pan || m_touch == Touch::Zoom || m_touch == Touch::Pending)) {
            if (m_touch != Touch::Pending && m_clock.elapsed() - m_touchStart < (m_late ? kSwipeUndo : kPalmUndo)) {
                m_zoom = m_touchZoom;
                m_off = m_touchOff;
                m_beyond = m_touchBeyond;
                m_settle.start();
                viewMoved();
            }
            m_waiting = false;
            m_hold.stop();
            fingersAreHand();
        }
        m_fling = {};
        return false;
    }
    case QEvent::TabletLeaveProximity: penLeft(); return false;
    case QEvent::TabletPress:
    case QEvent::TabletMove:
    case QEvent::TabletRelease: break;
    default: return QQuickItem::eventFilter(o, e);
    }
    if (o != window() || !m_book || !isVisible() || !isEnabled()) return false; // liegt hinter dem anderen
    auto *t = static_cast<QTabletEvent *>(e);
    const bool tip = t->buttons() & Qt::LeftButton;
    bool elsewhere = m_elsewhere;
    if (!tip) m_elsewhere = false;
    // Zwei Flächen nebeneinander: wer den Stift hat, behält ihn bis zum Abheben
    for (const NoteCanvas *c : std::as_const(s_all))
        if (c != this && c->window() == window() && c->isVisible() && ((c->m_down && c->m_pen) || c->m_penToOverlay)) return false;
    const QPointF p = mapFromScene(t->position());
    const qint64 ms = t->timestamp() ? qint64(t->timestamp()) : m_clock.elapsed();
    const int side = int(t->buttons() & ~Qt::LeftButton);
    const bool eraser = t->pointerType() == QPointingDevice::PointerType::Eraser;
    m_palm.near = true;
    m_palm.left = m_clock.elapsed();
    m_palm.last = p;
    for (NoteCanvas *c : std::as_const(s_all)) { // die Hand kann auch auf der anderen Fläche liegen
        if (c == this || c->window() != window()) continue;
        c->m_palm.near = true;
        c->m_palm.left = c->m_clock.elapsed();
        c->m_palm.last = c->mapFromScene(t->position());
        if (c->m_pointerShown) c->showPointer(c->m_palm.last, false);
    }
    const bool inside = contains(p) && !coveredAt(p);

    if ((side != 0) != (m_buttons != 0) && (inside || m_buttons || m_penToOverlay)) {
        // Taste und Spitze zugleich: erst den Strich beenden
        if (side && m_down && m_pen) pointerUp(ms);
        m_buttons = side;
        // Eine Taste für beides: war es doch nur angetippt, gilt das Halten nicht
        if (Device::android() && side) { m_eraserHold.stop(); m_eraserKept = m_eraserTip = false; }
        emit penButton(side != 0, p);
    }
    if (m_penToOverlay) {
        if (m_down && m_pen) pointerUp(ms, true);
        const bool was = m_palm.down;
        m_palm.down = tip;
        emit overlayPen(tip ? (was ? 2 : 1) : was ? 3 : 0, p);
        t->accept();
        return true;
    }
    if (m_down && m_pen) {
        if (tip) pointerMove(p, t->pressure(), ms);
        else pointerUp(ms);
        m_palm.down = tip;
        showPointer(p, true);
        t->accept();
        return true;
    }
    // Auf einem Knopf oder dem Teiler aufgesetzt: gehört bis zum Abheben dorthin
    if (tip && !inside && !m_palm.down) elsewhere = m_elsewhere = true;
    if (!inside || elsewhere) { // Knöpfe bekommen den Stift als Maus
        showPointer(p, false);
        return false;
    }
    m_eraserGone.stop();
    if (m_eraserTip != eraser) {
        m_eraserTip = eraser;
        if (eraser && !tip) m_eraserHold.start(kEraserHoldMs);
        else m_eraserHold.stop();
        emit pointerChanged();
    }
    if (tip && !m_palm.down && !side) {
        if (m_down) pointerUp(ms, true); // Finger oder Maus war gerade dran
        fingersAreHand();
        forceActiveFocus();
        m_pen = true;
        m_palm.down = true;
        // Taste mitten im Radieren losgelassen: der Stift meldet sich kurz ab und als Schreibspitze wieder an
        const bool still = m_clock.elapsed() - m_eraserUp < kEraserSwapMs && len(p - m_lastPos) < 30;
        m_eraserHold.stop();
        m_eraserStroke = eraser || m_eraserKept || still;
        pointerDown(p, t->pressure(), ms, m_eraserStroke, true);
    }
    m_palm.down = tip;
    showPointer(p, true);
    t->accept();
    return true;
}

void NoteCanvas::penLeft() {
    if (m_down && m_pen) pointerUp(m_clock.elapsed());
    m_palm.near = m_palm.down = false;
    m_palm.left = m_clock.elapsed();
    if (m_buttons) { m_buttons = 0; emit penButton(false, m_pointer); }
    // Radierspitze weg: der Stift von vorher gilt wieder
    m_eraserTip = false;
    m_eraserHold.stop();
    if (m_eraserKept) m_eraserGone.start(kEraserAwayMs); // beim Loslassen der Taste ist der Stift nur einen Augenblick weg
    showPointer(m_pointer, false);
    emit pointerChanged();
}

void NoteCanvas::showPointer(QPointF p, bool shown) {
    m_pointer = p;
    m_pointerShown = shown;
    pointerShape();
    emit pointerChanged();
}

// Unter dem Stift zeichnet die App einen Ring in Farbe und Dicke, der Zeiger des Systems bleibt weg
void NoteCanvas::pointerShape() {
    const Qt::CursorShape s = penShown() || m_tool == "eraser" ? Qt::BlankCursor : m_tool == "hand" ? Qt::OpenHandCursor
        : m_tool == "image" ? Qt::ArrowCursor : m_tool == "text" ? Qt::IBeamCursor : Qt::CrossCursor;
    if (cursor().shape() == s) return;
    setCursor(s);
    Device::instance()->hidePointer(s == Qt::BlankCursor);
}

bool NoteCanvas::erasing() const { return m_eraserTip || m_eraserKept || (m_down ? m_action == Action::Erase : m_tool == "eraser"); }

void NoteCanvas::setTool(const QString &t) {
    if (t == m_tool) return;
    if (m_down) pointerUp(m_clock.elapsed(), true);
    m_tool = t;
    m_eraserKept = false;
    if ((t == "text" || t == "note") && m_edit) {} // gleich weiterschreiben
    else if (t != "lasso" && t != "image") clearSelection();
    else finishEdit();
    pointerShape();
    emit toolChanged();
    emit pointerChanged();
}

void NoteCanvas::setSoundVolume(double v) {
    m_sound = v;
    m_scratch.setVolume(v);
    if (v > 0 && !m_out) m_out = std::make_unique<ScratchOutput>(&m_scratch);
    emit toolChanged();
}

// ---- Gemeinsam: Stift, Maus, schreibender Finger ----

void NoteCanvas::pointerDown(QPointF p, double pressure, qint64 ms, bool eraser, bool direct) {
    if (!m_book || m_turning.active) return;
    quietOthers();
    m_mathWait.stop();
    m_solveWait.stop();
    while (m_roll.now) rollTick();
    m_fling = {};
    m_down = true;
    m_direct = direct;
    m_downPos = m_lastPos = m_holdPos = p;
    newPan();
    m_downMs = ms;
    m_straight = false;
    m_shape = {};
    m_strokePage = pageUnder(p);
    if (m_edit && !eraser) { // daneben getippt: nur fertig, nicht gleich das nächste Feld
        finishEdit();
        m_action = Action::None;
        return;
    }
    if (eraser) {
        clearSelection();
        return startAction(Action::Erase, p, pressure, ms);
    }
    if (selected()) {
        const Handle h = handleAt(p, direct ? 24 : 12);
        if (h != Handle::None) {
            if (direct && (selectedImage() || selectedText() || m_tool == "pen")) { // Hand auf dem Blatt darf nichts verschieben: erst halten
                m_waiting = true;
                m_waitPressure = pressure;
                m_action = Action::None;
                m_hold.start(kGrabMs);
                return;
            }
            return beginTransform(p, h);
        }
        clearSelection();
    }
    const Action a = m_tool == "pen" ? Action::Ink : m_tool == "eraser" ? Action::Erase : m_tool == "lasso" ? Action::Lasso
                   : m_tool == "laser" ? Action::Laser : m_tool == "text" || m_tool == "note" ? Action::Field : Action::Pan;
    startAction(a, p, pressure, ms);
}

void NoteCanvas::startAction(Action a, QPointF p, double pressure, qint64 ms) {
    m_action = a;
    m_onEdge = false;
    if (m_ruler && (a == Action::Ink || a == Action::Pan)) {
        if (a == Action::Ink) p = snapToRuler(p, true);
        if (!m_onEdge && rulerContains(p)) {
            m_action = Action::Ruler;
            m_rulerGrab = p - m_rulerPos;
            return;
        }
    }
    switch (a) {
    case Action::Ink: {
        if (!pageRect(m_strokePage).adjusted(-3, -3, 3, 3).contains(toDoc(p)) && overAt(p) != m_strokePage) { m_action = Action::Pan; break; }
        const ink::Pen pen = ink::penFromName(m_penKind);
        m_ink.begin(pen, m_penWidth, m_stabilize, m_pressureGain);
        m_ink.add(toPage(m_strokePage, p), ms / 1000.0, pressure);
        m_shown = m_ink.display();
        inkDirty(0);
        if (m_straighten || m_math) m_hold.start(kHoldMs);
        if (m_out && m_sound > 0) {
            m_quiet.stop();
            m_scratch.setPen(pen);
            m_out->start();
            m_out->setActive(true);
        }
        break;
    }
    case Action::Erase:
        m_erased.clear();
        eraseAt(p, p);
        break;
    case Action::Lasso: m_lasso = {toDoc(p)}; break;
    case Action::Field: if (textAt(m_strokePage, toPage(m_strokePage, p))) m_hold.start(kHoldMs); break;
    case Action::Laser:
        if (m_laserTrail) {
            const QPointF d = toDoc(p);
            m_laser << Laser{{{float(d.x()), float(d.y()), 1}}, 0};
            liveDirty(QRectF(p, QSizeF(1, 1)).adjusted(-12, -12, 12, 12));
        }
        break;
    default: break;
    }
    emit pointerChanged();
}

void NoteCanvas::inkDirty(int from) {
    for (NoteCanvas *v : std::as_const(m_open->views)) {
        const auto [a, b] = v->visiblePages();
        if (v == this || (m_strokePage >= a && m_strokePage <= b)) v->liveDirty(v->inkDirtyRect(m_strokePage, m_shown, from));
    }
}

QRectF NoteCanvas::inkDirtyRect(int page, const ink::Points &pts, int from) const {
    if (pts.isEmpty()) return {};
    const QRectF b = ink::bounds(pts.mid(qBound(0, from, int(pts.size()) - 1)));
    return QRectF(toScreen(b.topLeft() + pageOrigin(page)), b.size() * m_zoom).adjusted(-3, -3, 3, 3);
}

void NoteCanvas::pointerMove(QPointF p, double pressure, qint64 ms) {
    if (!m_down) return;
    const QPointF before = m_lastPos;
    m_lastPos = p;
    if (m_waiting) {
        if (len(p - m_downPos) < 7) return;
        // Sofort losgezogen: war kein Greifen, sondern Schreiben
        m_waiting = false;
        m_hold.stop();
        clearSelection();
        const Action a = m_tool == "pen" ? Action::Ink : m_tool == "lasso" ? Action::Lasso : m_tool == "text" || m_tool == "note" ? Action::Field : Action::Pan;
        startAction(a, m_downPos, m_waitPressure, m_downMs);
    }
    switch (m_action) {
    case Action::Ink: {
        if (m_onEdge) p = snapToRuler(p, false);
        const QPointF q = toPage(m_strokePage, p);
        if (m_shape) { // ziehen macht größer oder kleiner
            const double was = len(m_shapeGrab - m_shape.center), now = len(q - m_shape.center);
            const double k = len(q - m_shapeGrab) * m_zoom < 8 || was * m_zoom < 12 ? 1 : qMax(now / was, 0.1);
            inkDirty(0);
            m_shown = shape::trace(m_shape.scaled(k), m_ink.evenRadius());
            inkDirty(0);
            break;
        }
        if (m_straight) {
            inkDirty(0);
            QPointF start = m_ink.start(), end = q;
            const bool joinStart = anchorNear(start, kSnapStart, &start);
            const QPointF v = q - start;
            // Fast waagrecht, senkrecht oder 45°: rastet ein
            const double a = std::atan2(v.y(), v.x()) * 180 / M_PI, near = std::round(a / 45) * 45;
            QPointF other;
            const bool joinEnd = anchorNear(q, kSnapEnd, &other) && len(other - start) > 1;
            if (joinEnd) end = other;
            else if (std::abs(a - near) < 2.2) end = start + rot({len(v), 0}, near);
            m_shown = m_ink.line(start, end, joinStart, joinEnd);
            inkDirty(0);
            break;
        }
        const int stable = m_ink.stableCount();
        inkDirty(stable);
        m_ink.add(q, ms / 1000.0, pressure);
        m_shown = m_ink.display();
        inkDirty(stable);
        if (len(p - m_holdPos) > 4.5) {
            m_holdPos = p;
            if (m_straighten) m_hold.start(kHoldMs);
        }
        m_scratch.set(m_ink.speed() * m_zoom / kHundred, m_ink.pressure());
        m_still.start();
        break;
    }
    case Action::Erase: eraseAt(before, p); break;
    case Action::Lasso: {
        const QPointF d = toDoc(p);
        const auto box = [&] {
            QPolygonF s;
            for (const QPointF &q : std::as_const(m_lasso)) s << toScreen(q);
            return s.boundingRect().adjusted(-6, -6, 6, 6);
        };
        if (m_lassoRect) {
            liveDirty(box());
            const QPointF a = m_lasso.first();
            m_lasso = QPolygonF({a, {d.x(), a.y()}, d, {a.x(), d.y()}, a});
        } else if (len(toScreen(m_lasso.last()) - p) > 1.5) {
            m_lasso << d;
        }
        liveDirty(box());
        break;
    }
    case Action::Laser:
        if (m_laserTrail && !m_laser.isEmpty()) {
            const QPointF d = toDoc(p);
            m_laser.last().pts.append({float(d.x()), float(d.y()), 1});
            liveDirty(QRectF(before, p).normalized().adjusted(-14, -14, 14, 14));
        }
        break;
    case Action::Pan:
        panBy(p - before, std::abs(p.x() - m_downPos.x()) > std::abs(p.y() - m_downPos.y()));
        viewMoved();
        break;
    case Action::Transform: updateTransform(p); break;
    case Action::Field:
        if (len(p - m_downPos) > 6) m_hold.stop();
        emit pointerChanged();
        break;
    case Action::Ruler:
        m_rulerPos = p - m_rulerGrab;
        emit rulerChanged();
        break;
    case Action::None: break;
    }
}

void NoteCanvas::holdReached() {
    if (m_waiting) {
        m_waiting = false;
        const QPointF p = m_touch == Touch::Pending ? m_downPos : m_lastPos;
        const Handle h = handleAt(m_downPos, 28);
        if (h == Handle::None) return;
        if (m_touch == Touch::Pending) { m_touch = Touch::Object; m_down = true; m_direct = true; }
        beginTransform(p, h);
        return;
    }
    if (m_down && m_action == Action::Field) { // Text halten: greifen
        const ElementPtr e = textAt(m_strokePage, toPage(m_strokePage, m_downPos));
        if (!e) return;
        select(m_strokePage, withInk(m_strokePage, e));
        return beginTransform(m_downPos, Handle::Move);
    }
    if (m_touch == Touch::Pending) { // Finger ruht auf einem =
        if (holdMath(m_downPos)) m_touch = Touch::Dead;
        return;
    }
    if (m_down && m_action == Action::Ink && len(m_lastPos - m_downPos) < 5 && holdMath(m_downPos)) return pointerUp(0, true);
    if (!m_straighten || !m_down || m_action != Action::Ink || m_straight || m_shape || m_onEdge) return;
    if (m_ink.looksStraight()) {
        m_straight = true;
        m_anchors.clear();
        for (const ElementPtr &e : std::as_const(m_book->page(m_strokePage).items))
            if (e->kind == Element::Stroke) m_anchors += shape::anchors(e->pts);
    } else {
        m_shape = shape::recognize(m_ink.display());
        if (!m_shape) return;
        m_shapeGrab = toPage(m_strokePage, m_lastPos);
    }
    inkDirty(0);
    pointerMove(m_lastPos, m_ink.pressure(), 0);
}

bool NoteCanvas::anchorNear(QPointF mm, double px, QPointF *out) const {
    double best = px / m_zoom;
    bool found = false;
    for (const QPointF &a : m_anchors)
        if (const double d = len(a - mm); d < best) { best = d; *out = a; found = true; }
    return found;
}

void NoteCanvas::pointerUp(qint64, bool cancel) {
    if (!m_down) return;
    m_hold.stop();
    const Action a = m_action;
    const bool wasWaiting = std::exchange(m_waiting, false);
    m_scratch.set(0, 0);
    if (m_out) m_quiet.start();
    if (wasWaiting && a == Action::None) { // nur angetippt
        m_down = m_pen = false;
        emit pointerChanged();
        return;
    }
    switch (a) {
    case Action::Ink: {
        inkDirty(0);
        const ink::Points pts = m_straight || m_shape ? m_shown : m_ink.finish();
        m_down = false; // paintLive malt ihn dann nicht mehr
        m_shown.clear();
        const QPointF tip = toPage(m_strokePage, m_downPos);
        if (!cancel && len(m_lastPos - m_downPos) < 4) { // Würfel antippen wirft neu, statt einen Punkt zu setzen
            const Elements &items = m_book->page(m_strokePage).items;
            const auto hit = std::find_if(items.crbegin(), items.crend(), [&](const ElementPtr &e) { return !e->dice.isEmpty() && e->corners().containsPoint(tip, Qt::OddEvenFill); });
            if (hit != items.crend()) { rollAgain(m_strokePage, *hit); break; }
        }
        if (!cancel && !pts.isEmpty()) {
            const PagePtr p = m_book->pages[m_strokePage];
            m_book->page(m_strokePage);
            const ElementPtr e = makeStroke(ink::penFromName(m_penKind), m_penColor.rgb(), pts);
            Command c;
            c.changes << Change{p, p->items, p->items + Elements{e}};
            p->items = c.changes[0].after;
            m_book->changed(m_strokePage);
            appended(m_strokePage, e);
            push(c, false);
            if (m_math && !e->highlighter()) m_mathWait.start(650);
        }
        break;
    }
    case Action::Erase: {
        Command c;
        for (auto it = m_erased.cbegin(); it != m_erased.cend(); ++it)
            for (const PagePtr &p : std::as_const(m_book->pages))
                if (p.get() == it.key() && p->items != it.value()) c.changes << Change{p, it.value(), p->items};
        m_erased.clear();
        if (!c.changes.isEmpty()) push(c, false);
        break;
    }
    case Action::Lasso:
        m_down = false;
        liveDirty(boundingRect());
        if (!cancel) finishLasso();
        m_lasso.clear();
        break;
    case Action::Laser:
        if (!m_laser.isEmpty() && !m_laser.last().end) m_laser.last().end = m_clock.elapsed();
        if (!m_frame.isActive()) m_frame.start(12, this);
        break;
    case Action::Transform: endTransform(); break;
    case Action::Field: if (!cancel) finishField(); break;
    case Action::Pan:
        if (!cancel && len(m_lastPos - m_downPos) < 5) tapAt(m_downPos);
        break;
    default: break;
    }
    m_down = m_pen = false;
    m_action = Action::None;
    if (std::exchange(m_eraserStroke, false)) { // abgehoben: der Stift schreibt wieder
        m_eraserKept = false;
        m_eraserUp = m_clock.elapsed();
    }
    emit pointerChanged();
    if (selected()) emit selectionChanged();
}

// ---- Lineal ----

QVector<QLineF> NoteCanvas::rulerEdges() const {
    QVector<QLineF> out;
    const QPolygonF s = rulerShape(m_ruler);
    for (int i = 0; i < s.size(); i++) {
        if (m_ruler == 1 && i % 2) continue; // kurze Seiten
        out << QLineF(m_rulerPos + rot(s[i] * m_zoom, m_rulerAngle), m_rulerPos + rot(s[(i + 1) % s.size()] * m_zoom, m_rulerAngle));
    }
    return out;
}

bool NoteCanvas::rulerContains(QPointF p) const {
    return m_ruler && rulerShape(m_ruler).containsPoint(rot(p - m_rulerPos, -m_rulerAngle) / m_zoom, Qt::OddEvenFill);
}

QPointF NoteCanvas::snapToRuler(QPointF p, bool start) {
    if (start) {
        double best = 22;
        for (const QLineF &l : rulerEdges())
            if (const double d = ink::segmentDistance(p, l.p1(), l.p2()); d < best) { best = d; m_edge = l; m_onEdge = true; }
        if (!m_onEdge) return p;
    }
    const QPointF a = m_edge.p1(), ab = m_edge.p2() - a;
    const double t = qBound(0.0, dot(p - a, ab) / dot(ab, ab), 1.0);
    QPointF n(-ab.y(), ab.x());
    n /= len(n);
    if (dot(n, m_rulerPos - a) > 0) n = -n;
    return a + ab * t + n * (m_penWidth / 2 * m_zoom + 0.5); // Strich liegt an, nicht darunter
}

void NoteCanvas::setRuler(int r) {
    if (r && (!m_ruler || !boundingRect().adjusted(40, 40, -40, -40).contains(m_rulerPos))) m_rulerPos = {width() / 2, height() / 2};
    m_ruler = r;
    emit rulerChanged();
}

// ---- Maus und Touchpad ----

void NoteCanvas::mousePressEvent(QMouseEvent *e) {
    if (e->source() != Qt::MouseEventNotSynthesized) { e->ignore(); return; }
    forceActiveFocus();
    if (m_down) return;
    m_pen = false;
    pointerDown(e->position(), 0.5, qint64(e->timestamp()), false, false);
}
void NoteCanvas::mouseMoveEvent(QMouseEvent *e) {
    if (m_pen) return;
    showPointer(e->position(), true);
    pointerMove(e->position(), 0.5, qint64(e->timestamp()));
}
void NoteCanvas::mouseReleaseEvent(QMouseEvent *e) { if (!m_pen) pointerUp(qint64(e->timestamp())); }
void NoteCanvas::mouseUngrabEvent() { if (!m_pen && m_touch == Touch::None) pointerUp(0, true); }
void NoteCanvas::hoverMoveEvent(QHoverEvent *e) { if (!m_palm.near) showPointer(e->position(), true); }
void NoteCanvas::hoverLeaveEvent(QHoverEvent *) { if (!m_palm.near) showPointer(m_pointer, false); }

void NoteCanvas::wheelEvent(QWheelEvent *e) {
    if (!m_book) return;
    m_fling = {};
    const QPointF px = e->hasPixelDelta() ? QPointF(e->pixelDelta()) : QPointF(e->angleDelta()) * 0.8;
    e->accept();
    if (m_ruler && rulerContains(e->position()) && !e->modifiers()) {
        m_rulerAngle = std::remainder(std::round(m_rulerAngle + (px.y() > 0 ? 1 : -1)), 360);
        emit rulerChanged();
        return;
    }
    if (e->modifiers() & Qt::ControlModifier) return zoomAt(e->position(), std::exp(px.y() / 320));
    if (m_horizontal && m_zoom <= fitPageZoom() * 1.01) {
        if (!m_turning.active && std::abs(px.x() + px.y()) > 12) turn(px.x() + px.y() < 0 ? 1 : -1);
        return;
    }
    const QPointF by = e->modifiers() & Qt::ShiftModifier ? QPointF(px.y(), px.x()) : px;
    if (e->timestamp() - m_wheelLast > 250) newPan(); // neue Geste
    m_wheelLast = e->timestamp();
    panBy(by, std::abs(by.x()) > std::abs(by.y()));
    viewMoved();
}

bool NoteCanvas::event(QEvent *e) {
    if (e->type() == QEvent::NativeGesture && m_book) { // Zoomen auf dem Touchpad
        auto *g = static_cast<QNativeGestureEvent *>(e);
        if (g->gestureType() == Qt::ZoomNativeGesture) {
            zoomAt(g->position(), 1 + g->value());
            return true;
        }
    }
    if (e->type() == QEvent::TouchCancel) {
        if (m_touch == Touch::Draw || m_touch == Touch::Object) pointerUp(0, true);
        if (m_touch == Touch::Turn) finishTurn(false);
        m_fingers.clear();
        m_touch = Touch::None;
        m_waiting = false;
        e->accept();
        return true;
    }
    return QQuickItem::event(e);
}

// ---- Finger ----

// Was jetzt aufliegt, zählt bis zum Abheben nicht. Ein neuer Finger daneben schon, auch wenn die Hand liegen bleibt
void NoteCanvas::fingersAreHand() {
    if (m_touch == Touch::Turn) finishTurn(false);
    for (Finger &f : m_fingers) f.dead = true;
    m_touch = Touch::None;
}

bool NoteCanvas::palmAt(QPointF p) const { return !m_elsewhere && m_palm.rejects(p, m_clock.elapsed(), pixelsPerCm(this)); }

// Kurz nach dem Schreiben gilt jeder Finger erst als Hand. Zieht einer zügig los oder gehen zwei auseinander, war es keine
bool NoteCanvas::swipedAnyway(qint64 now, double cm) {
    QVector<Finger *> fresh;
    bool sliding = false;
    for (Finger &f : m_fingers) {
        if (!f.dead) return false;
        if (now - f.ms < 400) fresh << &f;
        else sliding |= now - f.moved < 150; // die ganze Hand ist unterwegs
    }
    if (sliding || fresh.isEmpty() || fresh.size() > 2) return false;
    const qint64 since = now - fresh[0]->ms;
    const double way = fresh.size() == 1 ? len(fresh[0]->last - fresh[0]->start)
        : std::abs(len(fresh[0]->last - fresh[1]->last) - len(fresh[0]->start - fresh[1]->start));
    if (fresh.size() == 1 && m_fingerDraw) return false; // ein Finger schriebe hier
    if (!m_palm.isSwipe(way, since, now, cm)) return false;
    for (Finger *f : std::as_const(fresh)) f->dead = false;
    return true;
}

void NoteCanvas::touchEvent(QTouchEvent *e) {
    e->accept();
    if (!m_book) return;
    const qint64 now = m_clock.elapsed();
    const double cm = pixelsPerCm(this);
    bool added = false, removed = false;
    QPointF lifted;
    for (const auto &pt : e->points()) {
        const QPointF p = pt.position();
        if (pt.state() == QEventPoint::Pressed) {
            // Wer schon schiebt, darf den zweiten Finger zum Zoomen dazunehmen
            const bool going = (m_touch == Touch::Pan || m_touch == Touch::Zoom) && !m_palm.near;
            Finger f{p, p, now, (m_palm.rejects(p, now, cm) && !going) || (m_down && m_pen)};
            f.rest = p;
            m_fingers[pt.id()] = f;
            added |= !f.dead;
        } else if (m_fingers.contains(pt.id())) {
            Finger &f = m_fingers[pt.id()];
            if (len(p - f.rest) > 6) { f.rest = p; f.moved = now; }
            f.last = p;
            if (pt.state() == QEventPoint::Released) {
                removed |= !f.dead;
                lifted = p;
                m_fingers.remove(pt.id());
            }
        }
    }
    const bool late = !added && !removed && m_touch == Touch::None && swipedAnyway(now, cm);
    added |= late;
    QVector<Finger> live;
    for (const Finger &f : std::as_const(m_fingers)) if (!f.dead) live << f;
    if (m_palm.isHand(int(live.size())) && m_touch != Touch::Object) {
        if (m_touch == Touch::Draw) pointerUp(now, true);
        if (m_touch == Touch::Turn) finishTurn(false);
        m_touch = Touch::Dead;
    }
    const auto mid = [&] {
        QPointF s;
        for (const Finger &f : std::as_const(live)) s += f.last;
        return live.isEmpty() ? QPointF() : s / live.size();
    };
    const auto spread = [&] { return live.size() < 2 ? 1.0 : qMax(20.0, len(live[0].last - live[1].last)); };
    const auto angle = [&] { return live.size() < 2 ? 0.0 : QLineF(live[0].last, live[1].last).angle(); };
    static thread_local double lastSpread = 1, lastAngle = 0;
    static thread_local QPointF lastMid;

    if (added && m_touch == Touch::None && live.size() >= 1) {
        m_fling = {};
        m_touchStart = now;
        m_touchOff = m_off;
        m_touchBeyond = m_beyond;
        newPan();
        m_sideways = false;
        m_travel = {};
        m_touchZoom = m_zoom;
        m_velocity = {};
        m_downPos = live[0].start;
        m_late = late;
        m_touch = Touch::Pending;
        if (m_turning.active) m_touch = Touch::Dead;
        else if (m_ruler && rulerContains(m_downPos)) {
            m_touch = Touch::Object;
            m_action = Action::Ruler;
            m_down = true;
            m_rulerGrabAngle = m_rulerAngle;
        } else if (selected() && handleAt(m_downPos, 28) != Handle::None) {
            m_waiting = true;
            m_hold.start(kGrabMs);
        } else if (m_math) {
            m_hold.start(kHoldMs);
        }
    }
    if (live.size() >= 2 && (m_touch == Touch::Pending || m_touch == Touch::Pan || m_touch == Touch::Draw)) {
        if (m_touch == Touch::Draw) pointerUp(now, true);
        m_waiting = false;
        m_hold.stop();
        m_touch = Touch::Zoom;
        added = true;
    }
    const qint64 rested = now - m_touchLast; // stand der Finger zuletzt still, gibt es keinen Schwung
    if (added || removed) { // Bezug neu setzen, sonst springt das Blatt
        lastMid = mid();
        lastSpread = spread();
        lastAngle = angle();
        m_touchLast = now;
    }
    if (m_touch == Touch::Pending && live.size() == 1 && !removed) {
        const QPointF d = live[0].last - m_downPos;
        if (len(d) > kSlop) {
            m_waiting = false;
            m_hold.stop();
            const bool draws = m_fingerDraw && m_tool != "hand" && m_tool != "image";
            if (draws) {
                m_touch = Touch::Draw;
                m_pen = false;
                pointerDown(m_downPos, 0.5, m_touchStart, false, true);
            } else if (m_horizontal && std::abs(d.x()) > std::abs(d.y()) && m_zoom <= fitPageZoom() * 1.01) {
                beginTurn(d.x() < 0 ? 1 : -1, m_downPos.y() / qMax(1.0, height()));
                m_touch = m_turning.active ? Touch::Turn : Touch::Dead;
            } else {
                m_touch = Touch::Pan;
                m_travel = d;
            }
            lastMid = live[0].last;
            m_touchLast = now;
        }
    }
    if (!live.isEmpty() && !added && !removed) {
        const QPointF m = mid(), step = m - lastMid;
        const double dt = qMax<qint64>(1, now - m_touchLast) / 1000.0;
        switch (m_touch) {
        case Touch::Pan:
        case Touch::Zoom:
            m_travel += step;
            // Zwei Finger ziehen und zoomen zugleich: zur Seite nur, solange sie ihren Abstand halten
            m_sideways = std::abs(m_travel.x()) > std::abs(m_travel.y()) && (m_touch == Touch::Pan || std::abs(m_zoom / m_touchZoom - 1) < 0.08);
            panBy(step, m_sideways);
            if (m_touch == Touch::Zoom && live.size() >= 2) {
                zoomAt(m, spread() / lastSpread);
                lastSpread = spread();
            } else {
                viewMoved();
            }
            m_velocity += (step / dt - m_velocity) * qMin(1.0, dt / 0.04);
            break;
        case Touch::Turn: {
            const double k = (m_downPos.x() - m.x()) * m_turning.dir / qMax(200.0, width() * 0.62);
            m_turning.t = qBound(0.0, k, 1.0);
            m_velocity += (step / dt - m_velocity) * qMin(1.0, dt / 0.04);
            update();
            break;
        }
        case Touch::Draw: pointerMove(m, 0.5, now); break;
        case Touch::Object:
            if (m_action == Action::Ruler) {
                m_rulerPos += step;
                if (live.size() >= 2) {
                    double da = lastAngle - angle();
                    da = std::remainder(da, 360);
                    m_rulerGrabAngle += da;
                    m_rulerPos = m + rot(m_rulerPos - m, da);
                    lastAngle = angle();
                    const double near = std::round(m_rulerGrabAngle / 15) * 15;
                    m_rulerAngle = std::remainder(std::abs(m_rulerGrabAngle - near) < 1.5 ? near : m_rulerGrabAngle, 360);
                }
                emit rulerChanged();
            } else {
                pointerMove(m, 0.5, now);
            }
            break;
        default: break;
        }
        lastMid = m;
        m_touchLast = now;
    }
    if (live.isEmpty() && removed) {
        const Touch t = m_touch;
        m_hold.stop();
        m_waiting = false;
        if (t == Touch::Pending && now - m_touchStart < 350) tapAt(lifted);
        if (t == Touch::Pan && rested < 60 && len(m_velocity) > 120) fling({m_beyond && !m_sideways ? 0 : m_velocity.x(), m_velocity.y()});
        if (t == Touch::Zoom) settle();
        if (t == Touch::Draw || t == Touch::Object) pointerUp(now);
        if (t == Touch::Turn) {
            const double v = -m_velocity.x() * m_turning.dir;
            finishTurn(v > 250 || (m_turning.t > 0.42 && v > -250));
        }
    } else if (removed && m_touch == Touch::Zoom && live.size() == 1) {
        m_touch = Touch::Pan;
        m_settle.start(130);
    }
    if (m_fingers.isEmpty()) m_touch = Touch::None;
}

void NoteCanvas::fling(QPointF v) {
    m_fling = QPointF(qBound(-6000.0, v.x(), 6000.0), qBound(-6000.0, v.y(), 6000.0));
    m_lastTick = m_clock.elapsed();
    if (!m_frame.isActive()) m_frame.start(8, this);
}

// Treibt an, was sich von selbst bewegt: Schwung, Umblättern, verblassender Laser
void NoteCanvas::timerEvent(QTimerEvent *e) {
    if (e->timerId() != m_frame.timerId()) return QQuickItem::timerEvent(e);
    const qint64 now = m_clock.elapsed();
    const double dt = qBound(0.001, (now - m_lastTick) / 1000.0, 0.05);
    m_lastTick = now;
    bool more = false;
    if (len(m_fling) > 20) {
        const QPointF was = m_off;
        panBy(m_fling * dt, m_beyond);
        m_fling *= std::exp(-dt * 3.4);
        viewMoved();
        if (len(m_off - was) * m_zoom < 0.05) m_fling = {};
        more = true;
    } else {
        m_fling = {};
    }
    if (m_turning.active && m_turning.settling) {
        const double left = m_turning.target - m_turning.t;
        const double step = qMax(dt * 1.1, std::abs(left) * dt * 5.5);
        if (std::abs(left) <= step) {
            m_turning.t = m_turning.target;
            const bool done = m_turning.target > 0.5;
            const int to = m_turning.to;
            m_turning = {};
            if (done) goToPage(to);
            requestTiles();
        } else {
            m_turning.t += left > 0 ? step : -step;
            more = true;
        }
        update();
    }
    for (int i = m_laser.size() - 1; i >= 0; i--) {
        if (!m_laser[i].end) continue;
        QPolygonF line;
        for (const ink::Point &q : std::as_const(m_laser[i].pts)) line << toScreen(q.pos());
        liveDirty(line.boundingRect().adjusted(-14, -14, 14, 14));
        if (now - m_laser[i].end > m_laserSeconds * 1000) m_laser.removeAt(i);
        more = true;
    }
    if (!more) m_frame.stop();
}
