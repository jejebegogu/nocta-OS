#include "glass.h"
#include <QPainter>
#include <QPainterPathStroker>
#include <QRandomGenerator>
#include <cmath>
#include <vector>

namespace {
constexpr double kShrink = 6;  // so viel kleiner wird der Grund gerechnet
constexpr double kBevel = 7;   // Breite der gewölbten Kante
constexpr double kReach = 26;  // so weit außen liest sie
constexpr int kFollowMs = 50;  // so oft folgt der Grund einem bewegten Blatt

// Dreimal Kastenfilter, waagrecht und senkrecht: fast eine Glocke
void soften(QImage &img, int r) {
    if (r < 1 || img.isNull()) return;
    const int w = img.width(), h = img.height();
    std::vector<QRgb> line(size_t(qMax(w, h)));
    const auto run = [&](QRgb *p, int n, int step) {
        for (int i = 0; i < n; i++) line[size_t(i)] = p[i * step];
        int a = 0, b = 0, c = 0, d = 0;
        const auto add = [&](int i, int s) {
            const QRgb q = line[size_t(qBound(0, i, n - 1))];
            a += s * qAlpha(q); b += s * qRed(q); c += s * qGreen(q); d += s * qBlue(q);
        };
        for (int i = -r; i <= r; i++) add(i, 1);
        const int k = 2 * r + 1;
        for (int i = 0; i < n; i++) {
            p[i * step] = qRgba(b / k, c / k, d / k, a / k);
            add(i + r + 1, 1);
            add(i - r, -1);
        }
    };
    const int stride = int(img.bytesPerLine() / 4);
    auto *px = reinterpret_cast<QRgb *>(img.bits());
    for (int pass = 0; pass < 3; pass++) {
        for (int y = 0; y < h; y++) run(px + y * stride, w, 1);
        for (int x = 0; x < w; x++) run(px + x, h, stride);
    }
}

void saturate(QImage &img, double s) {
    for (int y = 0; y < img.height(); y++) {
        auto *p = reinterpret_cast<QRgb *>(img.scanLine(y));
        for (int x = 0; x < img.width(); x++) {
            const int a = qAlpha(p[x]);
            const double l = 0.213 * qRed(p[x]) + 0.715 * qGreen(p[x]) + 0.072 * qBlue(p[x]);
            const auto f = [&](int c) { return int(qBound(0.0, l + (c - l) * s, double(a))); };
            p[x] = qRgba(f(qRed(p[x])), f(qGreen(p[x])), f(qBlue(p[x])), a);
        }
    }
}

const QImage &grain() {
    static const QImage img = [] {
        QImage n(128, 128, QImage::Format_ARGB32_Premultiplied);
        QRandomGenerator r(7); // immer gleich, sonst flimmert es beim Neuzeichnen
        for (int y = 0; y < n.height(); y++)
            for (int x = 0; x < n.width(); x++) {
                const int a = int(r.bounded(11));
                n.setPixel(x, y, r.bounded(2) ? qRgba(a, a, a, a) : qRgba(0, 0, 0, a));
            }
        return n;
    }();
    return img;
}
} // namespace

GlassItem::GlassItem(QQuickItem *parent) : QQuickPaintedItem(parent) {
    setAntialiasing(true);
    connect(this, &GlassItem::changed, this, &GlassItem::refresh);
    m_later.setSingleShot(true);
    connect(&m_later, &QTimer::timeout, this, &GlassItem::refresh);
}

void GlassItem::setCanvas(NoteCanvas *c) {
    if (c == m_canvas) return;
    if (m_canvas) m_canvas->disconnect(this);
    m_canvas = c;
    if (c) {
        connect(c, &NoteCanvas::viewChanged, this, &GlassItem::follow);
        connect(c, &NoteCanvas::painted, this, &GlassItem::follow);
        connect(c, &NoteCanvas::currentPageChanged, this, &GlassItem::follow);
    }
    emit changed();
}

void GlassItem::refresh() {
    if (isVisible()) polish();
    else m_back = {};
}

void GlassItem::follow() {
    if (m_later.isActive()) return;
    const qint64 wait = m_since.isValid() ? kFollowMs - m_since.elapsed() : 0;
    if (wait > 0) m_later.start(int(wait));
    else refresh();
}

void GlassItem::geometryChange(const QRectF &n, const QRectF &o) {
    QQuickPaintedItem::geometryChange(n, o);
    polish();
}

void GlassItem::itemChange(ItemChange c, const ItemChangeData &d) {
    QQuickPaintedItem::itemChange(c, d);
    if (c == ItemVisibleHasChanged) refresh();
}

void GlassItem::updatePolish() {
    if (m_canvas && m_shape != "wedge" && body().width() > 1) {
        m_backRect = body().adjusted(-kReach, -kReach, kReach, kReach);
        // Drehung und Größe der Öffnungsbewegung zählen nicht, nur die Mitte
        const QPointF mid = mapToItem(m_canvas, boundingRect().center()) - boundingRect().center();
        m_back = m_canvas->backdrop(m_backRect.translated(mid), 1 / kShrink);
        soften(m_back, 3);
        saturate(m_back, 2.0);
        m_since.start();
    }
    update();
}

QPainterPath GlassItem::outline(double inset) const {
    QPainterPath p;
    const QRectF b = body().adjusted(inset, inset, -inset, -inset);
    if (m_shape == "ring") {
        const double r = m_inner + inset;
        p.addEllipse(b);
        p.addEllipse(b.center(), r, r);
        p.setFillRule(Qt::OddEvenFill);
    } else if (m_shape == "wedge") { // zeigt nach oben, runde Ecken
        const double round = 13, half = 180.0 / qMax(1, m_count), o = b.width() / 2 - round, i = m_inner + inset + round;
        const auto lean = [&](double r) { return half - qRadiansToDegrees(std::asin(qMin(1.0, (round + 2.5 + inset) / r))); };
        const double ao = lean(o), ai = lean(i);
        const auto box = [&](double r) { return QRectF(b.center() - QPointF(r, r), QSizeF(2 * r, 2 * r)); };
        QPainterPath core;
        core.arcMoveTo(box(o), 90 + ao);
        core.arcTo(box(o), 90 + ao, -2 * ao);
        core.arcTo(box(i), 90 - ai, 2 * ai);
        core.closeSubpath();
        QPainterPathStroker s;
        s.setWidth(2 * round);
        s.setJoinStyle(Qt::RoundJoin);
        p = core.united(s.createStroke(core)).simplified();
    } else {
        const double r = qBound(0.0, m_radius - inset, qMin(b.width(), b.height()) / 2);
        p.addRoundedRect(b, r, r);
    }
    return p;
}

QImage GlassItem::shadow(const QPainterPath &path) {
    const QString key = QString("%1 %2 %3 %4 %5 %6").arg(m_shape).arg(width()).arg(height()).arg(m_radius).arg(m_inner).arg(m_count);
    if (key == m_shadowKey) return m_shadow;
    m_shadowKey = key;
    m_shadow = QImage((boundingRect().size() / 3).toSize() + QSize(1, 1), QImage::Format_ARGB32_Premultiplied);
    m_shadow.fill(Qt::transparent);
    QPainter p(&m_shadow);
    p.setRenderHint(QPainter::Antialiasing);
    p.scale(1 / 3.0, 1 / 3.0);
    if (m_shape != "wedge") p.translate(0, 5);
    p.fillPath(path, m_shape == "wedge" ? QColor(94, 232, 210, 150) : QColor(4, 10, 14, 120));
    p.end();
    soften(m_shadow, 2);
    return m_shadow;
}

void GlassItem::paint(QPainter *p) {
    const QRectF b = body();
    if (b.width() < 2 || b.height() < 2) return;
    const QTransform to = p->worldTransform();
    const double k = std::hypot(to.m11(), to.m12());
    const QString key = QString("%1 %2 %3 %4 %5 %6 %7").arg(m_shape).arg(width()).arg(height()).arg(m_radius).arg(m_inner).arg(m_count).arg(k);
    if (key != m_faceKey) {
        m_faceKey = key;
        m_path = outline(0);
        m_edge = m_path.subtracted(outline(kBevel));
        m_face = QImage((boundingRect().size() * k).toSize() + QSize(1, 1), QImage::Format_ARGB32_Premultiplied);
        m_face.fill(Qt::transparent);
        QPainter q(&m_face);
        q.scale(k, k);
        face(&q, m_path);
    }
    p->setRenderHints(QPainter::Antialiasing | QPainter::SmoothPixmapTransform);
    if (m_shape != "wedge" && !m_back.isNull()) {
        const QPointF mid = b.center();
        const auto fill = [&](const QPainterPath &where, double grow) {
            QBrush br(m_back);
            QTransform t;
            t.translate(mid.x(), mid.y());
            t.scale(grow, grow);
            t.translate(m_backRect.x() - mid.x(), m_backRect.y() - mid.y());
            t.scale(m_backRect.width() / m_back.width(), m_backRect.height() / m_back.height());
            br.setTransform(t);
            p->fillPath(where, br);
        };
        fill(m_path, 1);
        // Gewölbte Kante: liest weiter außen, wie dickes Glas
        const double most = qMax(b.width(), b.height()) / 2;
        fill(m_edge, most / (most + kReach * 0.7));
    }
    if (std::abs(to.m12()) < 1e-9 && std::abs(to.m21()) < 1e-9) { // Bildpunkt auf Bildpunkt
        p->resetTransform();
        p->drawImage(QPointF(std::round(to.dx()), std::round(to.dy())), m_face);
        p->setWorldTransform(to);
    } else {
        p->drawImage(QRectF(QPointF(0, 0), QSizeF(m_face.size()) / k), m_face);
    }
}

// Schatten, Tönung, Glanz, Lichtkante und Körnung, ohne den Grund
void GlassItem::face(QPainter *p, const QPainterPath &path) {
    const QRectF b = body();
    const bool wedge = m_shape == "wedge", ring = m_shape == "ring";
    p->setRenderHints(QPainter::Antialiasing | QPainter::SmoothPixmapTransform);
    p->drawImage(QRectF(QPointF(0, 0), QSizeF(shadow(path).size()) * 3), shadow(path));
    p->setCompositionMode(QPainter::CompositionMode_Clear); // unter dem Glas kein eigener Schatten
    p->fillPath(path, Qt::black);
    p->setCompositionMode(QPainter::CompositionMode_SourceOver);

    const QPointF mid = b.center();
    if (wedge) {
        QRadialGradient g(mid, b.width() / 2);
        g.setColorAt(m_inner / (b.width() / 2), QColor(42, 157, 143, 235));
        g.setColorAt(1, QColor(110, 240, 219, 245));
        p->fillPath(path, g);
    } else {
        QLinearGradient tint(b.topLeft(), b.bottomLeft());
        tint.setColorAt(0, QColor(28, 52, 62, 206));
        tint.setColorAt(1, QColor(14, 25, 32, 224));
        p->fillPath(path, tint);
        // Licht der Lagune oben links, Koralle unten rechts
        const double far = ring ? b.width() * 0.8 : qBound(90.0, qMax(b.width(), b.height()) * 0.55, 420.0);
        QRadialGradient lagoon(b.topLeft() + QPointF(b.width() * 0.16, 0), far);
        lagoon.setColorAt(0, QColor(72, 214, 192, ring ? 150 : 100));
        lagoon.setColorAt(0.6, QColor(42, 157, 143, ring ? 60 : 30));
        lagoon.setColorAt(1, QColor(42, 157, 143, 0));
        p->fillPath(path, lagoon);
        QRadialGradient coral(b.bottomRight() - QPointF(b.width() * 0.1, 0), far * 0.8);
        coral.setColorAt(0, QColor(196, 100, 77, ring ? 130 : 70));
        coral.setColorAt(1, QColor(196, 100, 77, 0));
        p->fillPath(path, coral);
    }
    if (ring) {
        // Wulst: innen und außen fällt das Glas ab
        QRadialGradient g(mid, b.width() / 2);
        const double in = m_inner / (b.width() / 2);
        g.setColorAt(in, QColor(0, 0, 0, 70));
        g.setColorAt(in + (1 - in) * 0.16, QColor(0, 0, 0, 0));
        g.setColorAt(in + (1 - in) * 0.62, QColor(255, 255, 255, 14));
        g.setColorAt(in + (1 - in) * 0.92, QColor(0, 0, 0, 0));
        g.setColorAt(1, QColor(0, 0, 0, 56));
        p->fillPath(path, g);
        for (int i = 0; i < m_count; i++) { // Fugen, ins Glas geschliffen
            p->save();
            p->translate(mid);
            p->rotate((i + 0.5) * 360.0 / m_count);
            const double r0 = m_inner + 12, r1 = b.width() / 2 - 12;
            const auto cut = [&](double x, QColor c) {
                QLinearGradient l(0, -r0, 0, -r1);
                QColor none = c;
                none.setAlpha(0);
                l.setColorAt(0, none);
                l.setColorAt(0.25, c);
                l.setColorAt(0.75, c);
                l.setColorAt(1, none);
                p->fillRect(QRectF(x, -r1, 1.2, r1 - r0), l);
            };
            cut(-1.2, QColor(0, 0, 0, 110));
            cut(0, QColor(255, 255, 255, 60));
            p->restore();
        }
    } else {
        const double deep = qMin(b.height(), 120.0);
        QLinearGradient sheen(b.topLeft(), b.topLeft() + QPointF(0, deep * 0.55));
        sheen.setColorAt(0, QColor(255, 255, 255, wedge ? 70 : 30));
        sheen.setColorAt(1, QColor(255, 255, 255, 0));
        p->fillPath(path, sheen);
        if (!wedge) {
            QLinearGradient belly(b.bottomLeft() - QPointF(0, deep * 0.4), b.bottomLeft());
            belly.setColorAt(0, QColor(0, 0, 0, 0));
            belly.setColorAt(1, QColor(0, 0, 0, 58));
            p->fillPath(path, belly);
        }
    }
    p->fillPath(path, QBrush(grain()));
    // Lichtkante: hell oben links und unten rechts, dazwischen fast weg
    QLinearGradient rim(b.topLeft(), b.width() > 2.5 * b.height() ? b.topLeft() + QPointF(b.height() * 2.5, b.height()) : b.bottomRight());
    if (b.width() > 2.5 * b.height()) rim.setSpread(QGradient::ReflectSpread);
    rim.setColorAt(0, QColor(255, 255, 255, 185));
    rim.setColorAt(0.36, QColor(255, 255, 255, 42));
    rim.setColorAt(0.66, QColor(255, 255, 255, 42));
    rim.setColorAt(1, QColor(255, 255, 255, 120));
    p->strokePath(outline(0.7), QPen(QBrush(rim), 1.4));
    p->strokePath(outline(1.9), QPen(QColor(255, 255, 255, wedge ? 50 : 16), 1));
}

void LensItem::paint(QPainter *p) {
    constexpr int kCells = 13;
    if (!m_canvas || width() < 10) return;
    const double cell = width() / kCells;
    const QPointF from(std::floor(m_spot.x()) - kCells / 2, std::floor(m_spot.y()) - kCells / 2);
    const QImage img = m_canvas->backdrop(QRectF(from, QSizeF(kCells, kCells)), 1);
    p->setRenderHint(QPainter::Antialiasing);
    QPainterPath round;
    round.addEllipse(boundingRect().adjusted(1, 1, -1, -1));
    p->fillPath(round, QColor(23, 34, 42));
    QBrush b(img); // ohne Glätten: jeder Bildpunkt ein Kästchen
    b.setTransform(QTransform::fromScale(cell, cell));
    p->fillPath(round, b);
    p->setPen(QPen(QColor(0, 0, 0, 26), 1));
    p->save();
    p->setClipPath(round);
    for (int i = 1; i < kCells; i++) {
        p->drawLine(QPointF(i * cell, 0), QPointF(i * cell, height()));
        p->drawLine(QPointF(0, i * cell), QPointF(width(), i * cell));
    }
    p->restore();
    const QRectF mid(kCells / 2 * cell, kCells / 2 * cell, cell, cell);
    p->setBrush(Qt::NoBrush);
    p->setPen(QPen(QColor(4, 30, 34), 3));
    p->drawRect(mid);
    p->setPen(QPen(Qt::white, 1.4));
    p->drawRect(mid);
}
