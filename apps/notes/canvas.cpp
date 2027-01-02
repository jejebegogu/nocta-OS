#include "canvas.h"
#include "device.h"
#include "curl.h"
#include "i18n.h"
#include <QClipboard>
#include <QCryptographicHash>
#include <QCursor>
#include <QDir>
#include <QFileInfo>
#include <QGuiApplication>
#include <QMimeData>
#include <QNativeGestureEvent>
#include <QQuickWindow>
#include <QSGImageNode>
#include <QSGRectangleNode>
#include <QSGTexture>
#include <QTabletEvent>
#include <algorithm>
#include <cmath>

namespace {
constexpr int kTile = 512;  // Gerätepixel
constexpr int kLive = 256;
constexpr int kWhole = 1100;  // längere Kante der groben Seite
constexpr double kEnd = 110; // Platz unter der letzten Seite (Pixel) für „Seite anfügen“
constexpr qint64 kHoldMs = 420, kGrabMs = 200;
double len(QPointF p) { return std::hypot(p.x(), p.y()); }
double dot(QPointF a, QPointF b) { return a.x() * b.x() + a.y() * b.y(); }
QPointF rot(QPointF p, double deg) {
    const double a = deg * M_PI / 180, c = std::cos(a), s = std::sin(a);
    return {p.x() * c - p.y() * s, p.x() * s + p.y() * c};
}
int floorDiv(double a, int b) { return int(std::floor(a / b)); }
} // namespace

Elements NoteCanvas::s_clip;
double NoteCanvas::s_clipWidth = 0;
QHash<QString, std::weak_ptr<NoteCanvas::Open>> NoteCanvas::s_open;
QVector<NoteCanvas *> NoteCanvas::s_all;

NoteCanvas::NoteCanvas(QQuickItem *parent) : QQuickItem(parent) {
    setFlag(ItemHasContents);
    setFlag(ItemAcceptsInputMethod, false);
    setClip(true);
    setAcceptedMouseButtons(Qt::LeftButton);
    setAcceptHoverEvents(true);
    setAcceptTouchEvents(true);
    m_clock.start();
    m_pool.setMaxThreadCount(qBound(1, QThread::idealThreadCount() - 1, 6));
    m_mathWait.setSingleShot(true);
    connect(&m_mathWait, &QTimer::timeout, this, &NoteCanvas::tryMath);
    m_solveWait.setSingleShot(true);
    connect(&m_solveWait, &QTimer::timeout, this, &NoteCanvas::trySolve);
    m_eraserHold.setSingleShot(true);
    connect(&m_eraserHold, &QTimer::timeout, this, [this] { m_eraserKept = !m_eraserKept; emit pointerChanged(); }); // nochmal halten nimmt es zurück
    m_eraserGone.setSingleShot(true);
    connect(&m_eraserGone, &QTimer::timeout, this, [this] { m_eraserKept = false; emit pointerChanged(); });
    m_rollTimer.setInterval(55);
    connect(&m_rollTimer, &QTimer::timeout, this, &NoteCanvas::rollTick);
    m_hold.setSingleShot(true);
    connect(&m_hold, &QTimer::timeout, this, &NoteCanvas::holdReached);
    m_autosave.setSingleShot(true);
    m_autosave.setInterval(900);
    connect(&m_autosave, &QTimer::timeout, this, &NoteCanvas::saveNow);
    m_settle.setSingleShot(true);
    m_settle.setInterval(130);
    connect(&m_settle, &QTimer::timeout, this, &NoteCanvas::settle);
    m_still.setSingleShot(true); // Stift steht auf dem Papier still: kein Geräusch
    m_still.setInterval(60);
    connect(&m_still, &QTimer::timeout, this, [this] { m_scratch.set(0, 0); });
    m_quiet.setSingleShot(true);
    m_quiet.setInterval(1500);
    connect(&m_quiet, &QTimer::timeout, this, [this] { if (m_out) m_out->setActive(false); });
    s_all << this;
    qApp->installEventFilter(this); // Stift-Nähe kommt nur bei der Anwendung an
}

NoteCanvas::~NoteCanvas() {
    m_gen++;
    m_pool.clear();
    m_pool.waitForDone();
    s_all.removeOne(this);
    if (m_open) m_open->views.removeOne(this);
    if (m_book) m_book->save();
    m_open.reset();
    Notebook::flush();
}

// ---- Notizbuch ----

QString NoteCanvas::openNotebook(const QString &dir, bool) {
    closeNotebook();
    QString error;
    const QString key = QFileInfo(dir).canonicalFilePath();
    m_open = s_open.value(key).lock();
    if (!m_open) {
        // Ein zweites Penumbra mit demselben Notizbuch schriebe die Seiten des ersten über. Die Sperre endet mit dem Programm.
        const QString run = qEnvironmentVariable("XDG_RUNTIME_DIR", QDir::tempPath());
        auto lock = std::make_unique<QLockFile>(run + "/nocta-notes-" + QCryptographicHash::hash(key.toUtf8(), QCryptographicHash::Sha1).toHex().left(16) + ".lock");
        lock->setStaleLockTime(0);
        if (!lock->tryLock(0) && lock->error() == QLockFile::LockFailedError) return nocta::tr("Das Notizbuch ist schon in einem anderen Fenster offen.");
        auto book = Notebook::open(dir, &error);
        if (!book) return error;
        m_open = std::make_shared<Open>();
        m_open->lock = std::move(lock);
        m_open->book = std::move(book);
        s_open.insert(key, m_open);
    }
    m_open->views << this;
    m_book = m_open->book.get();
    m_horizontal = m_book->horizontal && !m_book->pages[0]->style.infinite;
    m_current = m_book->last;
    m_fresh = true;
    layoutPages();
    emit notebookChanged();
    emit layoutChanged();
    emit pagesChanged();
    emit currentPageChanged();
    emit historyChanged();
    if (width() > 0) { m_zoom = fitZoom(); m_fresh = false; goToPage(m_current); settle(); }
    return {};
}

void NoteCanvas::closeNotebook() {
    if (!m_book) return;
    pointerUp(m_clock.elapsed(), true);
    clearSelection();
    m_gen++;
    m_pool.clear();
    m_pool.waitForDone();
    saveNow();
    m_tiles.clear();
    m_oldTiles.clear();
    m_whole.clear();
    m_wholeGen++;
    m_running = 0;
    m_laser.clear();
    m_turning = {};
    m_beyond = false;
    liveClear();
    m_roll = {};
    m_rollTimer.stop();
    m_mathWait.stop();
    m_solveWait.stop();
    m_open->views.removeOne(this);
    m_book = nullptr;
    m_open.reset(); // zeigt es sonst niemand, ist es damit zu
    m_current = 0;
    emit notebookChanged();
    emit historyChanged();
    update();
}

void NoteCanvas::rest() {
    if (!m_book) return;
    if (m_down) pointerUp(m_clock.elapsed());
    finishEdit();
    clearSelection();
    while (m_roll.now) rollTick();
}

void NoteCanvas::quietOthers() {
    if (!m_open) return;
    const auto views = m_open->views;
    for (NoteCanvas *v : views) if (v != this) v->rest();
}

void NoteCanvas::saveNow() {
    if (!m_book) return;
    m_autosave.stop();
    if (m_book->last != m_current) { m_book->last = m_current; m_book->metaChanged(); }
    m_book->save();
    const QString e = Notebook::lastError();
    if (!e.isEmpty()) emit message(nocta::tr("Speichern fehlgeschlagen: ") + e);
}

// ---- Ansicht ----

double NoteCanvas::dpr() const { return window() ? window()->effectiveDevicePixelRatio() : 1; }

void NoteCanvas::layoutPages() {
    m_tops.clear();
    m_docWidth = m_docHeight = 0;
    if (!m_book) return;
    m_tops.reserve(m_book->pages.size());
    double y = 0;
    for (const PagePtr &p : std::as_const(m_book->pages)) {
        m_tops << y;
        y += p->style.size.height() + kGap;
        m_docWidth = qMax(m_docWidth, p->style.size.width());
    }
    m_docHeight = y - kGap;
}

QPointF NoteCanvas::pageOrigin(int i) const {
    const Page &p = *m_book->pages[i];
    if (p.style.infinite) return {0, 0};
    return {-p.style.size.width() / 2, m_horizontal ? 0 : m_tops[i]};
}

QRectF NoteCanvas::pageRect(int i) const {
    const Page &p = *m_book->pages[i];
    if (p.style.infinite) return {-1e7, -1e7, 2e7, 2e7};
    return {pageOrigin(i), p.style.size};
}

int NoteCanvas::pageAt(double y) const {
    if (m_horizontal || m_tops.isEmpty()) return m_current;
    const auto it = std::upper_bound(m_tops.begin(), m_tops.end(), y);
    return qBound(0, int(it - m_tops.begin()) - 1, int(m_tops.size()) - 1);
}

int NoteCanvas::pageUnder(QPointF s) const {
    if (const int over = overAt(s); over >= 0) return over;
    const QPointF d = toDoc(s);
    int i = pageAt(d.y());
    // Im Spalt zählt die nähere Seite
    if (!m_horizontal && i + 1 < m_tops.size() && d.y() - (m_tops[i] + m_book->pages[i]->style.size.height()) > kGap / 2) i++;
    return i;
}

QPair<int, int> NoteCanvas::visiblePages() const {
    if (!m_book) return {0, -1};
    if (m_horizontal || infinite()) return {m_current, m_current};
    return {pageAt(toDoc({0, 0}).y()), pageAt(toDoc({0, height()}).y())};
}

QPair<int, int> NoteCanvas::nearPages() const {
    const auto [a, b] = visiblePages();
    if (!m_book || m_horizontal || infinite()) return {a, b};
    return {qMax(0, a - 1), qMin(int(m_book->pages.size()) - 1, b + 1)};
}

Elements NoteCanvas::overhang(int i) const {
    Elements out;
    const Page &p = m_book->page(i);
    if (p.style.infinite) return out;
    for (const ElementPtr &e : p.items) if (render::overhangs(*e, p.style)) out << e;
    return out;
}

int NoteCanvas::overAt(QPointF s) const {
    if (!m_book || infinite()) return -1;
    const auto [a, b] = nearPages();
    for (int i = b; i >= a; i--) {
        if (pageRect(i).contains(toDoc(s))) continue;
        const QPointF q = toPage(i, s);
        for (const ElementPtr &e : overhang(i)) if (e->corners().containsPoint(q, Qt::OddEvenFill)) return i;
    }
    return -1;
}

double NoteCanvas::fitZoom() const {
    if (!m_book || infinite()) return kHundred;
    if (m_horizontal) return fitPageZoom();
    return qBound(0.3, qMin(freeWidth() - 24, 1150.0) / qMax(20.0, m_docWidth), 40.0);
}

double NoteCanvas::fitPageZoom() const {
    if (!m_book || infinite()) return kHundred;
    const QSizeF s = m_book->pages[m_current]->style.size;
    return qBound(0.3, qMin((freeWidth() - 32) / s.width(), (freeHeight() - 32) / s.height()), 40.0);
}

QPair<double, double> NoteCanvas::restX() const {
    const double w = m_horizontal ? m_book->pages[m_current]->style.size.width() : m_docWidth;
    const double vw = width() / m_zoom, pad = 12 / m_zoom, l = m_left / m_zoom, r = m_right / m_zoom;
    if (w + 2 * pad <= vw - l - r) return {-(l + (vw - l - r) / 2), -(l + (vw - l - r) / 2)};
    return {-w / 2 - pad - l, w / 2 + pad + r - vw};
}

void NoteCanvas::panBy(QPointF px, bool sideways) {
    constexpr double kStick = 24; // so viel Zug hält der Rand aus, damit beim Blättern nichts verrutscht
    const double was = m_off.x();
    m_off -= px / m_zoom;
    if (infinite()) return;
    const auto [lo, hi] = restX();
    const double x = m_off.x();
    if (m_beyond) {
        if (!sideways) { m_off.setX(was); return; }
        if ((was > hi && x <= hi) || (was < lo && x >= lo)) { // wieder zu Hause: hier hält es an
            m_beyond = false;
            m_home = true;
            m_off.setX(qBound(lo, x, hi));
        }
        return;
    }
    if (x >= lo && x <= hi) { m_pull = 0; return; }
    m_off.setX(qBound(lo, x, hi));
    if (!sideways || m_home) return;
    m_pull += (x - m_off.x()) * m_zoom;
    if (std::abs(m_pull) <= kStick) return;
    m_off.rx() += (m_pull - std::copysign(kStick, m_pull)) / m_zoom;
    m_beyond = true;
}

void NoteCanvas::clampView() {
    if (!m_book || infinite()) return;
    const double vw = width() / m_zoom, vh = height() / m_zoom;
    double w = m_docWidth, h = m_docHeight, bottom = kEnd / m_zoom;
    if (m_horizontal) {
        const QSizeF s = m_book->pages[m_current]->style.size;
        w = s.width();
        h = s.height();
        bottom = 0;
    }
    const double pad = 12 / m_zoom, l = m_left / m_zoom, r = m_right / m_zoom, t = m_top / m_zoom, u = m_bottom / m_zoom;
    auto [lo, hi] = restX();
    if (m_beyond && m_off.x() >= lo && m_off.x() <= hi) m_beyond = false;
    if (m_beyond) { // der Rand der Seite kommt höchstens bis kurz vor die Mitte
        lo = qMin(lo, -w / 2 - l - (vw - l - r) * 0.6);
        hi = qMax(hi, w / 2 - l - (vw - l - r) * 0.4);
    }
    m_off.setX(qBound(lo, m_off.x(), hi));
    if (h + 2 * pad + bottom <= vh - t - u) m_off.setY(m_horizontal ? h / 2 - (t + (vh - t - u) / 2) : qBound(-pad - t, m_off.y(), -pad));
    else m_off.setY(qBound(-pad - t, m_off.y(), qMax(-pad - t, h + pad + bottom + u - vh)));
}

void NoteCanvas::viewMoved() {
    clampView();
    if (m_book && !m_horizontal && !infinite()) setCurrent(pageAt(toDoc({0, height() * 0.42}).y()));
    if (!m_live.isEmpty() || !m_laser.isEmpty()) liveDirty(boundingRect());
    requestTiles();
    emit viewChanged();
    if (m_edit) emit editChanged();
    if (selected()) emit selectionChanged();
    update();
}

void NoteCanvas::setCurrent(int i) {
    if (!m_book || i == m_current || i < 0 || i >= m_book->pages.size()) return;
    m_current = i;
    QVector<int> shown;
    for (const NoteCanvas *v : std::as_const(m_open->views)) shown << v->m_current;
    m_book->trim(shown);
    emit currentPageChanged();
}

double NoteCanvas::scrollPosition() const {
    if (!m_book || infinite()) return 0;
    if (m_horizontal) return pageCount() > 1 ? double(m_current) / pageCount() : 0;
    return qBound(0.0, m_off.y() / qMax(1.0, m_docHeight), 1.0);
}
double NoteCanvas::scrollSize() const {
    if (!m_book || infinite()) return 1;
    if (m_horizontal) return 1.0 / qMax(1, pageCount());
    return qMin(1.0, height() / m_zoom / qMax(1.0, m_docHeight));
}
double NoteCanvas::endY() const { return m_book && !m_horizontal && !infinite() ? (m_docHeight - m_off.y()) * m_zoom : 1e9; }

void NoteCanvas::scrollToFraction(double f) {
    if (!m_book || infinite()) return;
    if (m_horizontal) return goToPage(qBound(0, int(f * pageCount()), pageCount() - 1));
    m_fling = {};
    m_off.setY(f * m_docHeight);
    viewMoved();
}

// Am Laptop schwebt die Leiste über dem oberen Rand, herunterziehen geht. Am Handy verdeckt sie zu viel davon.
double NoteCanvas::startY(int i) const { return m_tops[i] - (12 + (Device::android() ? m_top : 0)) / m_zoom; }

void NoteCanvas::goToPage(int i, bool animate) {
    if (!m_book) return;
    i = qBound(0, i, pageCount() - 1);
    m_fling = {};
    if (m_horizontal) {
        if (animate && std::abs(i - m_current) == 1) return turn(i - m_current);
        const int was = m_current;
        m_beyond = false;
        setCurrent(i);
        if (was != i) { clearSelection(); m_oldTiles.clear(); }
        viewMoved();
    } else if (infinite()) {
        const QRectF r = render::contentRect(m_book->snap(0));
        m_off = r.center() - QPointF(width(), height()) / 2 / m_zoom;
        viewMoved();
    } else {
        m_off.setY(startY(i));
        viewMoved();
        setCurrent(i); // letzte Seite kann höher stehen als oben
    }
}

void NoteCanvas::setHorizontal(bool on) {
    if (!m_book || infinite() || on == m_horizontal) return;
    clearSelection();
    const int page = m_current;
    m_horizontal = on;
    m_beyond = false;
    m_book->horizontal = on;
    m_book->metaChanged();
    m_autosave.start();
    m_zoom = fitZoom();
    m_oldTiles.clear();
    m_tiles.clear();
    goToPage(page);
    settle();
    emit layoutChanged();
}

void NoteCanvas::zoomAt(QPointF s, double factor) {
    if (!m_book) return;
    const double low = infinite() ? 0.4 : qMin(fitPageZoom() * 0.6, fitZoom() * 0.6);
    const double z = qBound(m_horizontal ? fitPageZoom() : low, m_zoom * factor, 60.0);
    const QPointF doc = toDoc(s);
    m_zoom = z;
    m_off = doc - s / z;
    m_settle.start(m_touch == Touch::Zoom ? 260 : 130); // mit den Fingern auf dem Blatt geht es meist gleich weiter
    viewMoved();
}

void NoteCanvas::zoomTo(double percent) {
    m_beyond = false;
    zoomAt({width() / 2, height() / 2}, percent / 100 * kHundred / m_zoom);
    settle();
}

void NoteCanvas::fitPage() {
    if (!m_book) return;
    const int page = m_current;
    const double w = fitZoom(), p = fitPageZoom();
    m_zoom = !m_horizontal && !m_beyond && std::abs(m_zoom - w) < 0.01 ? p : w; // zweites Mal: ganze Seite
    m_beyond = false;
    goToPage(page);
    settle();
}

// Vergrößerung steht: Kacheln in der passenden Auflösung anfordern
void NoteCanvas::settle() {
    m_settle.stop();
    const double s = m_zoom * dpr();
    if (!m_book || s <= 0) return;
    if (std::abs(s - m_scale) > 1e-6) {
        bool usable = false;
        for (const Tile &t : std::as_const(m_tiles)) usable |= !t.img.isNull();
        // Ist die neue Auflösung noch nicht fertig, deckt die alte weiter mehr ab
        if (usable && (m_running == 0 || m_oldTiles.isEmpty())) {
            m_oldTiles.swap(m_tiles);
            m_oldScale = m_scale;
        }
        m_tiles.clear();
        m_scale = s;
        m_gen++;
        m_running = 0;
    }
    if (m_floating) renderFloat();
    requestTiles();
    update();
}

void NoteCanvas::geometryChange(const QRectF &n, const QRectF &o) {
    QQuickItem::geometryChange(n, o);
    if (n.size() == o.size() || n.width() <= 0 || n.height() <= 0) return;
    liveClear();
    if (!m_book) return;
    if (m_fresh || m_horizontal) {
        m_fresh = false;
        m_zoom = fitZoom();
        goToPage(m_current);
    } else if (o.width() > 0 && !infinite()) {
        // Breite geändert (Seitenleiste, Drehen): Seite bleibt im gleichen Verhältnis
        m_beyond = false;
        const double wasFit = qMin(o.width() - m_left - m_right - 24, 1150.0) / qMax(20.0, m_docWidth);
        // Passte sie vorher ganz ins Fenster, soll sie danach nicht abgeschnitten sein
        if (std::abs(m_zoom - wasFit) < 0.02 || (m_zoom < wasFit && m_zoom > fitZoom())) {
            const double y = m_off.y();
            m_zoom = fitZoom();
            m_off.setY(y);
        } else {
            m_off.rx() += (o.width() - n.width()) / 2 / m_zoom; // was in der Mitte stand, bleibt dort
        }
    }
    viewMoved();
    m_settle.start();
    if (m_scale == 0) settle();
}

void NoteCanvas::setInsets(const QRectF &r) {
    if (r == insets()) return;
    const bool fits = m_book && !infinite() && std::abs(m_zoom - fitZoom()) < 0.02;
    const bool top = Device::android() && m_book && !m_horizontal && !infinite() && std::abs(m_off.y() - startY(m_current)) < 0.5;
    m_left = r.x();
    m_top = r.y();
    m_right = r.width();
    m_bottom = r.height();
    emit coversChanged();
    if (!m_book || width() <= 0) return;
    liveClear();
    if (fits) m_zoom = fitZoom();
    if (top) m_off.setY(startY(m_current));
    viewMoved();
    settle();
}

QImage NoteCanvas::backdrop(const QRectF &area, double scale) const {
    QImage img((area.size() * scale).toSize().expandedTo({1, 1}), QImage::Format_ARGB32_Premultiplied);
    img.fill(Qt::transparent);
    if (!m_book || m_scale <= 0) return img;
    QPainter p(&img);
    p.setRenderHint(QPainter::SmoothPixmapTransform);
    p.scale(scale, scale);
    p.translate(-area.topLeft());
    const auto [a, b] = visiblePages();
    for (int i = a; i <= b; i++) {
        const Page &page = *m_book->pages[i];
        const QRectF r = pageRect(i);
        p.fillRect(QRectF(toScreen(r.topLeft()), r.size() * m_zoom).intersected(area), QColor(page.style.paper));
        for (auto it = m_tiles.cbegin(); it != m_tiles.cend(); ++it) {
            if (it.key().page != &page || it.key().over || it->img.isNull()) continue;
            const QRect px = tilePixels(page, it.key(), m_scale);
            const QRectF to(toScreen(pageOrigin(i) + QPointF(px.topLeft()) / m_scale), QSizeF(px.size()) / m_scale * m_zoom);
            if (to.intersects(area)) p.drawImage(to, it->img);
        }
    }
    const auto [first, last] = nearPages();
    for (auto it = m_tiles.cbegin(); it != m_tiles.cend(); ++it) {
        if (!it.key().over || it->img.isNull()) continue;
        for (int i = first; i <= last; i++) {
            if (m_book->pages[i].get() != it.key().page) continue;
            const QRectF to(toScreen(pageOrigin(i) + QPointF(it.key().x, it.key().y) * kTile / m_scale), QSizeF(kTile, kTile) / m_scale * m_zoom);
            if (to.intersects(area)) p.drawImage(to, it->img);
        }
    }
    return img;
}

QString NoteCanvas::colorAt(QPointF p) const {
    const double d = dpr();
    const QPointF px(std::floor(p.x() * d) / d, std::floor(p.y() * d) / d);
    const QColor c = backdrop(QRectF(px, QSizeF(1 / d, 1 / d)), d).pixelColor(0, 0);
    return c.alpha() == 255 ? c.name() : QString();
}

void NoteCanvas::itemChange(ItemChange c, const ItemChangeData &d) {
    if (c == ItemDevicePixelRatioHasChanged) m_settle.start();
    if (c == ItemVisibleHasChanged && !d.boolValue) pointerUp(m_clock.elapsed(), true);
    QQuickItem::itemChange(c, d);
}

// ---- Kacheln ----

QRect NoteCanvas::tilePixels(const Page &p, const Key &k, double scale) const {
    const QRect t(k.x * kTile, k.y * kTile, kTile, kTile);
    if (p.style.infinite || k.over) return t;
    return t & QRect(0, 0, qMax(1, qRound(p.style.size.width() * scale)), qMax(1, qRound(p.style.size.height() * scale)));
}

bool NoteCanvas::zooming() const { return m_settle.isActive() && std::abs(m_zoom * dpr() - m_scale) > 1e-6; }

// Ganze Seiten grob, wenn sonst nichts zu tun ist
void NoteCanvas::requestWhole() {
    if (!m_book || m_down || m_edit || m_floating || infinite() || m_running > 0) return;
    const auto [a, b] = visiblePages();
    const int from = qMax(0, a - 1), to = qMin(pageCount() - 1, b + 1);
    m_whole.removeIf([&](auto it) {
        for (int i = from; i <= to; i++) if (m_book->pages[i].get() == it.key()) return false;
        return true;
    });
    for (int i = from; i <= to; i++) {
        const Page *page = m_book->pages[i].get();
        Tile &t = m_whole[page];
        if (t.pending || t.have == t.epoch) continue;
        t.pending = true;
        const double scale = kWhole / std::max(page->style.size.width(), page->style.size.height());
        m_pool.start([this, page, scale, gen = m_wholeGen, epoch = t.epoch, snap = m_book->snap(i)] {
            const QImage img = render::image(snap, {{0, 0}, snap.style.size}, scale);
            QMetaObject::invokeMethod(this, [this, page, gen, epoch, img] {
                const auto it = m_whole.find(page);
                if (gen != m_wholeGen || it == m_whole.end()) return;
                it->pending = false;
                it->img = img;
                it->imgRev++;
                it->have = epoch;
                if (zooming()) update();
            }, Qt::QueuedConnection);
        }, -1);
    }
}

void NoteCanvas::requestTiles() {
    if (!m_book || m_scale <= 0 || width() <= 0) return;
    const auto [a, b] = visiblePages();
    if (zooming() && !infinite()) return requestWhole(); // in der alten Auflösung wären sie gleich wieder überholt
    // Etwas mehr als sichtbar, damit beim Scrollen nichts nachlädt
    const double my = height() * 0.45 / m_zoom, mx = 60 / m_zoom;
    const QRectF view(m_off - QPointF(mx, my), QSizeF(width() / m_zoom + 2 * mx, height() / m_zoom + 2 * my));
    const QPointF mid = toDoc({width() / 2, height() / 2});
    struct Want { Key k; int page; double d; };
    QVector<Want> want;
    QSet<Key> keep;
    for (int i = qMax(0, a - (m_horizontal ? 0 : 1)); i <= qMin(int(m_book->pages.size()) - 1, b + (m_horizontal ? 0 : 1)); i++) {
        const QPointF o = pageOrigin(i);
        const QRect sheet = QRectF(QPointF(0, 0), m_book->pages[i]->style.size * m_scale).toRect().adjusted(1, 1, -1, -1);
        for (const ElementPtr &e : overhang(i)) {
            if (m_floating && m_sel.contains(e)) continue;
            const QRectF r = view.translated(-o).intersected(render::overhangRect(*e));
            if (r.isEmpty()) continue;
            for (int y = floorDiv(r.top() * m_scale, kTile); y <= floorDiv(r.bottom() * m_scale, kTile); y++)
                for (int x = floorDiv(r.left() * m_scale, kTile); x <= floorDiv(r.right() * m_scale, kTile); x++) {
                    const Key k{m_book->pages[i].get(), x, y, true};
                    if (keep.contains(k) || sheet.contains(tilePixels(*k.page, k, m_scale))) continue;
                    keep.insert(k);
                    if (!m_tiles.contains(k)) { Tile &t = m_tiles[k]; t.epoch = t.least = ++m_overSerial; }
                    const Tile &t = m_tiles[k];
                    if (!t.pending && t.have != t.epoch)
                        want << Want{k, i, len(o + QPointF(x + 0.5, y + 0.5) * kTile / m_scale - mid)};
                }
        }
        const QRectF r = view.intersected(pageRect(i)).translated(-o);
        if (r.isEmpty()) continue;
        const Page *p = m_book->pages[i].get();
        const double e = 1e-3;
        for (int y = floorDiv(r.top() * m_scale, kTile); y <= floorDiv(r.bottom() * m_scale - e, kTile); y++)
            for (int x = floorDiv(r.left() * m_scale, kTile); x <= floorDiv(r.right() * m_scale - e, kTile); x++) {
                const Key k{p, x, y};
                if (tilePixels(*p, k, m_scale).isEmpty()) continue;
                keep.insert(k);
                const Tile &t = m_tiles[k];
                if (!t.pending && t.have != t.epoch)
                    want << Want{k, i, len(o + QPointF(x + 0.5, y + 0.5) * kTile / m_scale - mid)};
            }
    }
    for (auto it = m_tiles.begin(); it != m_tiles.end();)
        if (!keep.contains(it.key()) && (it.key().over || m_tiles.size() > 60)) it = m_tiles.erase(it);
        else ++it;
    std::sort(want.begin(), want.end(), [](const Want &x, const Want &y) { return x.d < y.d; });
    QSet<const Element *> skip;
    if (m_floating) for (const ElementPtr &e : std::as_const(m_sel)) skip.insert(e.get());
    QHash<int, PageSnap> snaps;
    for (const Want &w : std::as_const(want)) {
        if (m_running >= m_pool.maxThreadCount() * 2) break; // der Rest kommt, wenn etwas fertig ist
        if (!snaps.contains(w.page)) snaps[w.page] = m_book->snap(w.page);
        Tile &t = m_tiles[w.k];
        t.pending = true;
        m_running++;
        const QRect px = tilePixels(*w.k.page, w.k, m_scale);
        m_pool.start([this, w, px, scale = m_scale, gen = m_gen.load(), epoch = t.epoch, snap = snaps[w.page], skip, edit = m_edit] {
            QImage img;
            if (gen == m_gen.load()) {
                const bool over = w.k.over;
                img = QImage(px.size(), over ? QImage::Format_ARGB32_Premultiplied : QImage::Format_RGB32);
                img.fill(over ? QColor(Qt::transparent) : QColor(snap.style.paper));
                QPainter p(&img);
                p.translate(-px.topLeft());
                p.scale(scale, scale);
                const QRectF part(px.x() / scale, px.y() / scale, px.width() / scale, px.height() / scale);
                if (over) render::overhang(p, snap, part, scale, skip, false, edit.get());
                else render::page(p, snap, part, scale, skip, false, edit.get());
            }
            QMetaObject::invokeMethod(this, [this, w, gen, epoch, img] { tileDone(w.k, gen, epoch, img); }, Qt::QueuedConnection);
        });
    }
}

void NoteCanvas::tileDone(const Key &k, int gen, int epoch, const QImage &img) {
    if (gen != m_gen.load()) return;
    m_running--;
    const auto it = m_tiles.find(k);
    if (it != m_tiles.end()) {
        it->pending = false;
        if (epoch > it->have && epoch >= it->least) {
            it->img = img;
            it->imgRev++;
            it->have = epoch;
            emit painted();
        }
        update();
    }
    requestTiles();
    if (m_running == 0) {
        m_oldTiles.clear();
        requestWhole();
    }
}

void NoteCanvas::invalidate(int page, const QRectF &rect) {
    for (NoteCanvas *v : std::as_const(m_open->views)) v->repaint(page, rect);
}

void NoteCanvas::appended(int page, const ElementPtr &e) {
    for (NoteCanvas *v : std::as_const(m_open->views)) v->stamp(page, e);
}

void NoteCanvas::repaint(int page, const QRectF &rect) {
    const Page *p = m_book->pages[page].get();
    const QRectF px((rect.x() - 0.6) * m_scale, (rect.y() - 0.6) * m_scale, (rect.width() + 1.2) * m_scale, (rect.height() + 1.2) * m_scale);
    for (auto it = m_tiles.begin(); it != m_tiles.end(); ++it)
        if (it.key().page == p && QRectF(it.key().x * kTile, it.key().y * kTile, kTile, kTile).intersects(px)) it->epoch++;
    if (const auto it = m_whole.find(p); it != m_whole.end()) it->epoch++;
    m_oldTiles.clear();
    requestTiles();
}

// Neues Element obenauf: gleich in die fertigen Kacheln malen, damit der Strich beim Absetzen nicht blinkt
void NoteCanvas::stamp(int page, const ElementPtr &e) {
    const PagePtr &p = m_book->pages[page];
    const QRectF b = e->bounds().adjusted(-0.6, -0.6, 0.6, 0.6);
    const QRectF px(b.topLeft() * m_scale, b.size() * m_scale);
    for (auto it = m_tiles.begin(); it != m_tiles.end(); ++it) {
        if (it.key().page != p.get() || !QRectF(it.key().x * kTile, it.key().y * kTile, kTile, kTile).intersects(px)) continue;
        Tile &t = *it;
        const bool current = t.have == t.epoch && !t.pending;
        t.epoch++;
        t.least = t.epoch;
        if (t.img.isNull()) continue;
        const QRect r = tilePixels(*p, it.key(), m_scale);
        QPainter q(&t.img);
        q.translate(-r.topLeft());
        q.scale(m_scale, m_scale);
        const QRectF part(QPointF(r.topLeft()) / m_scale, QSizeF(r.size()) / m_scale);
        if (it.key().over) render::overhang(q, m_book->snap(page), part, m_scale, {}, false, nullptr, e.get());
        else render::element(q, *e, p->style, m_book->dir, part, m_scale);
        t.imgRev++;
        if (current) t.have = t.epoch;
    }
    if (const auto it = m_whole.find(p.get()); it != m_whole.end()) it->epoch++;
    m_oldTiles.clear();
    requestTiles();
    emit painted();
}

// ---- Ebene für den laufenden Strich ----

void NoteCanvas::liveDirty(const QRectF &s) {
    const double d = dpr();
    const QRectF r = s.intersected(boundingRect().adjusted(-2, -2, 2, 2));
    if (r.isEmpty()) return;
    for (int y = floorDiv(r.top() * d, kLive); y <= floorDiv(r.bottom() * d, kLive); y++)
        for (int x = floorDiv(r.left() * d, kLive); x <= floorDiv(r.right() * d, kLive); x++) m_live[QPoint(x, y)].dirty = true;
    polish();
}

const NoteCanvas *NoteCanvas::inking() const {
    for (const NoteCanvas *v : std::as_const(m_open->views)) {
        if (!v->m_down || v->m_action != Action::Ink || v->m_shown.isEmpty()) continue;
        const auto [a, b] = visiblePages();
        if (v == this || (v->m_strokePage >= a && v->m_strokePage <= b)) return v;
    }
    return nullptr;
}

void NoteCanvas::liveClear() {
    m_live.clear();
    update();
}

void NoteCanvas::updatePolish() { paintLive(); }

void NoteCanvas::paintLive() {
    if (!m_book) return;
    const double d = dpr();
    const NoteCanvas *pen = inking();
    const bool ink = pen;
    const int at = qBound(0, pen ? pen->m_strokePage : m_strokePage, pageCount() - 1);
    const bool lasso = m_down && m_action == Action::Lasso && m_lasso.size() > 1;
    QPainterPath inkPath, over; // over: Zettel und Bilder, die über den Rand ragen
    over.setFillRule(Qt::WindingFill);
    QRectF inkBox;
    const Page &page = *m_book->pages[at];
    const QPointF origin = pageOrigin(at);
    const bool marker = pen && ink::penFromName(pen->m_penKind) == ink::Highlighter, multiply = marker && !page.style.dark();
    if (ink) {
        inkPath = ink::outline(pen->m_shown);
        const QRectF b = ink::bounds(pen->m_shown);
        for (const ElementPtr &e : overhang(at)) {
            QPolygonF shape;
            for (const QPointF &q : e->corners()) shape << toScreen(q + origin);
            over.addPolygon(shape);
            over.closeSubpath();
        }
        inkBox = QRectF(toScreen(b.topLeft() + origin), b.size() * m_zoom).adjusted(-2, -2, 2, 2);
    }
    const qint64 now = m_clock.elapsed();
    for (auto it = m_live.begin(); it != m_live.end();) {
        LiveTile &t = *it;
        if (!t.dirty) { ++it; continue; }
        const QRectF where(it.key().x() * kLive / d, it.key().y() * kLive / d, kLive / d, kLive / d);
        bool used = false;
        QImage img(kLive, kLive, QImage::Format_ARGB32_Premultiplied);
        img.fill(Qt::transparent);
        QPainter p(&img);
        p.setRenderHint(QPainter::Antialiasing);
        p.scale(d, d);
        p.translate(-where.topLeft());
        if (ink && inkBox.intersects(where)) {
            used = true;
            p.save();
            const QRectF pr = pageRect(at);
            const QRectF clip = QRectF(toScreen(pr.topLeft()), pr.size() * m_zoom).intersected(where);
            QPainterPath paper;
            if (!over.isEmpty()) {
                paper.addRect(clip);
                paper = paper.united(over);
            }
            const auto toPaper = [&] {
                if (paper.isEmpty()) p.setClipRect(clip);
                else p.setClipPath(paper);
            };
            QColor c = pen->m_penColor;
            if (multiply) { // Textmarker mischt sich mit dem, was darunter liegt
                toPaper();
                p.setClipPath(QTransform(m_zoom, 0, 0, m_zoom, (origin.x() - m_off.x()) * m_zoom, (origin.y() - m_off.y()) * m_zoom).map(inkPath), Qt::IntersectClip);
                p.fillRect(clip, QColor(page.style.paper));
                for (const bool outside : {false, true})
                    for (auto tile = m_tiles.cbegin(); tile != m_tiles.cend(); ++tile) {
                        if (tile.key().page != &page || tile.key().over != outside || tile->img.isNull()) continue;
                        const QRect px = tilePixels(page, tile.key(), m_scale);
                        p.drawImage(QRectF(toScreen(origin + QPointF(px.topLeft()) / m_scale), QSizeF(px.size()) / m_scale * m_zoom), tile->img);
                    }
                p.setClipping(false);
                c.setAlphaF(0.62);
                p.setCompositionMode(QPainter::CompositionMode_Multiply);
            } else if (marker) {
                c.setAlphaF(0.38);
            }
            toPaper();
            p.translate(toScreen(origin));
            p.scale(m_zoom, m_zoom);
            p.fillPath(inkPath, c);
            p.restore();
        }
        for (const Laser &l : std::as_const(m_laser)) {
            const double fade = l.end ? 1 - double(now - l.end) / (m_laserSeconds * 1000) : 1;
            if (fade <= 0 || l.pts.isEmpty()) continue;
            QPolygonF line;
            for (const ink::Point &q : l.pts) line << toScreen(q.pos());
            if (!line.boundingRect().adjusted(-12, -12, 12, 12).intersects(where)) continue;
            used = true;
            if (line.size() == 1) line << line[0] + QPointF(0.1, 0);
            QPainterPath path;
            path.addPolygon(line);
            QColor c = m_laserColor;
            for (const auto &[w, a] : {std::pair{15.0, 0.10}, {10.0, 0.16}, {6.0, 0.55}}) {
                c.setAlphaF(a * fade);
                p.strokePath(path, QPen(c, w * (0.6 + 0.4 * fade), Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
            }
            p.strokePath(path, QPen(QColor(255, 244, 240, int(235 * fade)), 2.4, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
        }
        if (lasso) {
            QPolygonF line;
            for (const QPointF &q : std::as_const(m_lasso)) line << toScreen(q);
            if (line.boundingRect().adjusted(-4, -4, 4, 4).intersects(where)) {
                used = true;
                QPainterPath path;
                path.addPolygon(line);
                path.closeSubpath();
                p.fillPath(path, QColor(42, 157, 143, 36));
                p.setPen(QPen(QColor(255, 255, 255, 200), 3));
                p.drawPolyline(line);
                p.setPen(QPen(QColor(24, 140, 126), 1.7, Qt::DashLine));
                p.drawPolyline(line);
            }
        }
        p.end();
        if (!used) { it = m_live.erase(it); continue; }
        t.img = img;
        t.rev++;
        t.dirty = false;
        ++it;
    }
    update();
}

// ---- Bild ----

namespace {
struct Tex {
    QSGTexture *t = nullptr;
    int rev = -1;
    bool used = false;
};
// Hält die Texturen über die Bilder hinweg; die Knoten darunter entstehen jedes Mal neu
struct Scene : QSGTransformNode {
    QHash<QString, Tex> tex;
    ~Scene() override { for (const Tex &t : std::as_const(tex)) delete t.t; }
};
} // namespace

QSGNode *NoteCanvas::updatePaintNode(QSGNode *old, UpdatePaintNodeData *) {
    auto *scene = static_cast<Scene *>(old);
    if (!scene) scene = new Scene;
    while (QSGNode *c = scene->firstChild()) { scene->removeChildNode(c); delete c; }
    for (Tex &t : scene->tex) t.used = false;
    QQuickWindow *w = window();
    const double d = dpr();
    const auto texture = [&](const QString &key, const QImage &img, int rev, bool opaque) {
        Tex &t = scene->tex[key];
        if (!t.t || t.rev != rev) {
            delete t.t;
            t.t = w->createTextureFromImage(img, opaque ? QQuickWindow::TextureIsOpaque : QQuickWindow::TextureHasAlphaChannel);
            t.rev = rev;
        }
        t.used = true;
        return t.t;
    };
    const auto imageNode = [&](QSGTexture *t, const QRectF &r, bool sharp, QSGNode *parent) {
        QSGImageNode *n = w->createImageNode();
        n->setTexture(t);
        n->setOwnsTexture(false);
        n->setRect(r);
        n->setFiltering(sharp ? QSGTexture::Nearest : QSGTexture::Linear);
        n->setFlag(QSGNode::OwnedByParent);
        parent->appendChildNode(n);
    };
    const auto fill = [&](const QRectF &r, const QColor &c, QSGNode *parent) {
        if (r.isEmpty()) return;
        QSGRectangleNode *n = w->createRectangleNode();
        n->setRect(r);
        n->setColor(c);
        n->setFlag(QSGNode::OwnedByParent);
        parent->appendChildNode(n);
    };
    const QRectF view = boundingRect();
    if (m_book && m_turning.active) {
        const int cur = m_turning.dir > 0 ? m_current : m_turning.to; // Blatt, das sich bewegt
        const int below = m_turning.dir > 0 ? m_turning.to : m_current;
        const auto place = [&](int i) {
            const QSizeF s = m_book->pages[i]->style.size;
            const double z = qMin((freeWidth() - 32) / s.width(), (freeHeight() - 32) / s.height());
            const QSizeF px = s * qMin(z, 40.0);
            return QRectF(QPointF(m_left + (freeWidth() - px.width()) / 2, m_top + (freeHeight() - px.height()) / 2), px);
        };
        const QString rev = QString::number(m_turning.rev);
        imageNode(texture("unten" + rev, m_turning.under, 0, true), place(below), false, scene);
        const double t = m_turning.dir > 0 ? m_turning.t : 1 - m_turning.t;
        QSGTexture *f = texture("vorn" + rev, m_turning.front, 0, true), *b = texture("hinten" + rev, m_turning.back, 0, true);
        auto *fade = new QSGOpacityNode;
        fade->setFlag(QSGNode::OwnedByParent);
        fade->setOpacity(qBound(0.0, (1 - t) / 0.12, 1.0));
        if (w->rendererInterface()->graphicsApi() == QSGRendererInterface::Software) // ohne Grafikchip: Seite gleitet weg
            imageNode(f, place(cur).translated(-t * (place(cur).right() + 8), 0), false, fade);
        else
            fade->appendChildNode(curl::node({place(cur), t, m_turning.grip}, f, b));
        scene->appendChildNode(fade);
    } else if (m_book && m_scale > 0) {
        const auto [a, b] = visiblePages();
        const auto [first, last] = nearPages();
        const bool crisp = std::abs(m_zoom * d - m_scale) < 1e-6;
        const auto drawTiles = [&](const Tiles &tiles, double scale, const QString &set, bool sharp, bool over) {
            for (auto it = tiles.cbegin(); it != tiles.cend(); ++it) {
                if (it->img.isNull() || it.key().over != over) continue;
                int page = -1;
                for (int i = over ? first : a; i <= (over ? last : b); i++) if (m_book->pages[i].get() == it.key().page) page = i;
                if (page < 0) continue;
                const QRect px = tilePixels(*it.key().page, it.key(), scale);
                QPointF o = toScreen(pageOrigin(page));
                if (sharp) o = QPointF(std::round(o.x() * d), std::round(o.y() * d)) / d;
                const double k = m_zoom / scale;
                const QRectF r(o + QPointF(px.topLeft()) * k, QSizeF(px.size()) * k);
                if (!r.intersects(view)) continue;
                const QString key = set + (over ? "r" : "") + QString::number(quintptr(it.key().page), 16) + "," + QString::number(it.key().x) + "," + QString::number(it.key().y);
                imageNode(texture(key, it->img, it->imgRev, !over), r, sharp, scene);
            }
        };
        for (int i = a; i <= b; i++) {
            const QRectF pr = pageRect(i);
            const QRectF r(toScreen(pr.topLeft()), pr.size() * m_zoom);
            if (!m_book->pages[i]->style.infinite) // weicher Schatten unter dem Blatt
                for (int k = 4; k >= 1; k--) fill(r.adjusted(-k * 2, -k * 1.2, k * 2, k * 2.6).intersected(view), QColor(0, 0, 0, 13), scene);
            fill(r.intersected(view), QColor(m_book->pages[i]->style.paper), scene);
            if (i + 1 < pageCount() && !m_horizontal) { // Trennstrich zur nächsten Seite
                const double y = toScreen({0, pr.bottom() + kGap / 2}).y();
                const double half = m_docWidth / 2 * m_zoom, x = toScreen({0, 0}).x();
                fill(QRectF(x - half, y - 0.75, 2 * half, 1.5).intersected(view), QColor(255, 255, 255, 90), scene);
            }
        }
        if (!m_floating && !m_edit)
            for (int i = a; i <= b; i++) {
                const auto it = m_whole.constFind(m_book->pages[i].get());
                if (it == m_whole.cend() || it->img.isNull()) continue;
                // Auch ohne Knoten bleibt die Textur, sonst lüde jede neue Geste sie wieder hoch
                QSGTexture *t = texture("g" + QString::number(quintptr(it.key()), 16), it->img, it->imgRev, true);
                if (crisp && m_running == 0) continue;
                const QRectF r(toScreen(pageOrigin(i)), m_book->pages[i]->style.size * m_zoom);
                if (r.intersects(view)) imageNode(t, r, false, scene);
            }
        // Der Maßstab ändert sich beim Zoomen, die Knoten tragen ihn dann nur gestreckt
        for (const bool over : {false, true}) {
            if (!m_oldTiles.isEmpty()) drawTiles(m_oldTiles, m_oldScale, QStringLiteral("a%1:").arg(m_oldScale), false, over);
            drawTiles(m_tiles, m_scale, QStringLiteral("a%1:").arg(m_scale), crisp, over);
        }
        if (m_floating && !m_float.isNull()) {
            const QPointF o = toScreen(pageOrigin(m_selPage));
            QTransform t;
            t.translate(o.x(), o.y());
            t.scale(m_zoom, m_zoom);
            t = m_move * t;
            auto *n = new QSGTransformNode;
            n->setMatrix(QMatrix4x4(t));
            n->setFlag(QSGNode::OwnedByParent);
            imageNode(texture("auswahl", m_float, m_floatRev, false), m_floatRect, false, n);
            scene->appendChildNode(n);
        }
        for (auto it = m_live.cbegin(); it != m_live.cend(); ++it)
            if (!it->img.isNull())
                imageNode(texture(QStringLiteral("l%1,%2").arg(it.key().x()).arg(it.key().y()), it->img, it->rev, false),
                          QRectF(it.key().x() * kLive / d, it.key().y() * kLive / d, kLive / d, kLive / d), true, scene);
    }
    for (auto it = scene->tex.begin(); it != scene->tex.end();)
        if (!it->used) { delete it->t; it = scene->tex.erase(it); }
        else ++it;
    return scene;
}
