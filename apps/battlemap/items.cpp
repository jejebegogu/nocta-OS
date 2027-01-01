#include "items.h"
#include <QPainter>
#include <QPainterPath>
#include <QQuickWindow>
#include <QSGFlatColorMaterial>
#include <QSGGeometryNode>
#include <QSGSimpleTextureNode>
#include <QSGVertexColorMaterial>
#include <QtMath>

// ---------------------------------------------------------------- Nebel
FogItem::FogItem(QQuickItem *parent) : QQuickItem(parent) {
    setFlag(ItemHasContents);
    connect(this, &FogItem::set, this, [this] { m_all = true; look(); });
    connect(this, &QQuickItem::widthChanged, this, [this] { m_all = true; update(); });
}
void FogItem::setBoard(Board *b) {
    if (b == m_board) return;
    if (m_board) disconnect(m_board, nullptr, this, nullptr);
    m_board = b;
    if (b) {
        connect(b, &Board::changed, this, &FogItem::look);
        connect(b, &Board::fogPainted, this, [this](const QString &layer, const QRect &r) {
            if (layer != m_layer) return;
            const Map *m = m_board->state().map(m_map);
            const Layer *l = m ? m->layer(m_layer) : nullptr;
            if (!l) return;
            m_mask = l->mask;
            m_dirty |= r;
            update();
        });
    }
    emit set();
}
void FogItem::look() {
    const Map *m = m_board ? m_board->state().map(m_map) : nullptr;
    const Layer *l = m ? m->layer(m_layer) : nullptr;
    const QImage now = l ? l->mask : QImage();
    if (now.cacheKey() == m_mask.cacheKey() && !m_all) return;
    if (now.size() != m_mask.size()) m_all = true;
    else if (!m_all && !now.isNull()) { // nur der veränderte Streifen
        int a = 0, b = now.height() - 1;
        const auto same = [&](int y) { return !memcmp(now.constScanLine(y), m_mask.constScanLine(y), now.width()); };
        while (a <= b && same(a)) ++a;
        while (b > a && same(b)) --b;
        if (a <= b) m_dirty |= QRect(0, a, now.width(), b - a + 1);
    }
    m_mask = now;
    update();
}
namespace {
constexpr int kTile = 256;
struct TileNode : QSGSimpleTextureNode { TileNode() { setOwnsTexture(true); setFiltering(QSGTexture::Linear); } };
}
QSGNode *FogItem::updatePaintNode(QSGNode *old, UpdatePaintNodeData *) {
    if (m_mask.isNull() || width() < 1) { delete old; m_all = true; return nullptr; }
    const int cols = (m_mask.width() + kTile - 1) / kTile, rows = (m_mask.height() + kTile - 1) / kTile;
    if (old && old->childCount() != cols * rows) { delete old; old = nullptr; }
    if (!old) { old = new QSGNode; for (int i = 0; i < cols * rows; ++i) old->appendChildNode(new TileNode); m_all = true; }
    const double kx = width() / m_mask.width(), ky = height() / m_mask.height();
    const QRgb c = m_color.rgb();
    int i = 0;
    for (QSGNode *n = old->firstChild(); n; n = n->nextSibling(), ++i) {
        const QRect r = QRect(i % cols * kTile, i / cols * kTile, kTile, kTile) & m_mask.rect();
        if (!m_all && !r.intersects(m_dirty)) continue;
        // Ein Bildpunkt Rand ringsum, sonst sieht man zwischen den Kacheln feine Linien
        QImage t(r.size() + QSize(2, 2), QImage::Format_ARGB32_Premultiplied);
        for (int y = 0; y < t.height(); ++y) {
            const uchar *s = m_mask.constScanLine(qBound(0, r.y() + y - 1, m_mask.height() - 1));
            auto *o = reinterpret_cast<QRgb *>(t.scanLine(y));
            for (int x = 0; x < t.width(); ++x) { const int a = s[qBound(0, r.x() + x - 1, m_mask.width() - 1)]; o[x] = qPremultiply(qRgba(qRed(c), qGreen(c), qBlue(c), a)); }
        }
        auto *node = static_cast<TileNode *>(n);
        node->setTexture(window()->createTextureFromImage(t, QQuickWindow::TextureHasAlphaChannel));
        node->setFiltering(QSGTexture::Linear);
        node->setSourceRect(QRectF(1, 1, r.width(), r.height()));
        node->setRect(QRectF(r.x() * kx, r.y() * ky, r.width() * kx, r.height() * ky));
    }
    m_all = false;
    m_dirty = {};
    return old;
}

// ---------------------------------------------------------------- Raster
GridItem::GridItem(QQuickItem *parent) : QQuickItem(parent) {
    setFlag(ItemHasContents);
    connect(this, &GridItem::set, this, [this] { update(); });
}
QSGNode *GridItem::updatePaintNode(QSGNode *old, UpdatePaintNodeData *) {
    delete old;
    if (m_cell < 2 || width() < 1) return nullptr;
    QList<QRectF> r;
    const double h = m_line / 2;
    for (double x = std::fmod(m_ox, m_cell) - m_cell; x <= width(); x += m_cell) if (x >= 0) r << QRectF(x - h, 0, m_line, height());
    for (double y = std::fmod(m_oy, m_cell) - m_cell; y <= height(); y += m_cell) if (y >= 0) r << QRectF(0, y - h, width(), m_line);
    auto *n = new QSGGeometryNode;
    auto *g = new QSGGeometry(QSGGeometry::defaultAttributes_Point2D(), int(r.size()) * 6);
    g->setDrawingMode(QSGGeometry::DrawTriangles);
    auto *v = g->vertexDataAsPoint2D();
    for (const QRectF &q : r) {
        const float a = q.left(), b = q.top(), c = q.right(), d = q.bottom();
        (v++)->set(a, b); (v++)->set(c, b); (v++)->set(a, d); (v++)->set(c, b); (v++)->set(c, d); (v++)->set(a, d);
    }
    auto *m = new QSGFlatColorMaterial;
    m->setColor(m_color);
    n->setGeometry(g);
    n->setMaterial(m);
    n->setFlags(QSGNode::OwnsGeometry | QSGNode::OwnsMaterial);
    return n;
}

// ---------------------------------------------------------------- Flächen
AreaItem::AreaItem(QQuickItem *parent) : QQuickItem(parent) {
    setFlag(ItemHasContents);
    connect(this, &AreaItem::set, this, [this] { update(); });
}
QSGNode *AreaItem::updatePaintNode(QSGNode *old, UpdatePaintNodeData *) {
    delete old;
    QList<QPointF> p;
    QPointF c(0, 0);
    if (!m_points.isEmpty()) {
        c = m_points[0].toPointF();
        for (int i = 1; i < m_points.size(); ++i) p << m_points[i].toPointF();
    } else if (m_shape == "circle") for (int i = 0; i < 96; ++i) p << QPointF(qCos(i * M_PI / 48), qSin(i * M_PI / 48)) * m_reach;
    else if (m_shape == "square") { const double h = m_reach / 2; p = {{-h, -h}, {h, -h}, {h, h}, {-h, h}}; }
    else if (m_shape == "cone") { p = {{0, 0}, {m_reach, -m_reach / 2}, {m_reach, m_reach / 2}}; c = {m_reach * 2 / 3, 0}; }
    else { const double h = m_across / 2; p = {{0, -h}, {m_reach, -h}, {m_reach, h}, {0, h}}; c = {m_reach / 2, 0}; }
    const int n = int(p.size());
    if (n < 3) return nullptr;
    auto *node = new QSGGeometryNode;
    auto *g = new QSGGeometry(QSGGeometry::defaultAttributes_ColoredPoint2D(), n * (m_flat ? 3 : 15));
    g->setDrawingMode(QSGGeometry::DrawTriangles);
    auto *v = g->vertexDataAsColoredPoint2D();
    const auto put = [&](const QPointF &q, double a, bool bright = false) { // vormultipliziert
        const double l = bright ? 0.35 : 0, r = m_color.redF() * (1 - l) + l, gr = m_color.greenF() * (1 - l) + l, b = m_color.blueF() * (1 - l) + l;
        (v++)->set(float(q.x()), float(q.y()), uchar(r * a * 255), uchar(gr * a * 255), uchar(b * a * 255), uchar(a * 255));
    };
    for (int i = 0; i < n; ++i) {
        const QPointF a = p[i], b = p[(i + 1) % n];
        put(c, m_flat ? m_glow : m_glow * 0.45); put(a, m_flat ? m_glow : m_glow * 1.5); put(b, m_flat ? m_glow : m_glow * 1.5);
    }
    if (!m_flat) { // Rand: innen weich, in der Mitte hell, außen glühend. Ecken über die Winkelhalbierende
        double area = 0;
        for (int i = 0; i < n; ++i) area += p[i].x() * p[(i + 1) % n].y() - p[(i + 1) % n].x() * p[i].y();
        const double side = area >= 0 ? 1 : -1;
        QList<QPointF> out;
        for (int i = 0; i < n; ++i) {
            const auto normal = [&](const QPointF &a, const QPointF &b) { const QPointF d = b - a; const double l = std::hypot(d.x(), d.y()); return l < 1e-9 ? QPointF() : QPointF(d.y(), -d.x()) / l * side; };
            const QPointF a = normal(p[(i + n - 1) % n], p[i]), b = normal(p[i], p[(i + 1) % n]);
            const double k = 1 + QPointF::dotProduct(a, b);
            out << (a + b) / qMax(0.35, k);
        }
        const auto strip = [&](double r0, double a0, double r1, double a1) {
            for (int i = 0; i < n; ++i) {
                const int k = (i + 1) % n;
                const QPointF i0 = p[i] + out[i] * r0, i1 = p[i] + out[i] * r1, k0 = p[k] + out[k] * r0, k1 = p[k] + out[k] * r1;
                put(i0, a0, a0 > .8); put(k0, a0, a0 > .8); put(i1, a1, a1 > .8);
                put(k0, a0, a0 > .8); put(k1, a1, a1 > .8); put(i1, a1, a1 > .8);
            }
        };
        strip(-m_rim, 0.25, 0, 0.95);
        strip(0, 0.95, m_rim * 2.2, 0);
    }
    node->setGeometry(g);
    node->setMaterial(new QSGVertexColorMaterial);
    node->setFlags(QSGNode::OwnsGeometry | QSGNode::OwnsMaterial);
    return node;
}

// ---------------------------------------------------------------- Ringe
RingItem::RingItem(QQuickItem *parent) : QQuickPaintedItem(parent) {
    setAntialiasing(true);
    setMipmap(true);
    connect(this, &RingItem::set, this, [this] { update(); });
}
void RingItem::paint(QPainter *p) {
    const QRectF all = boundingRect();
    const double w = m_band, r = all.width() / 2 - w / 2 - w * 0.18;
    if (r < 4) return;
    p->setRenderHint(QPainter::Antialiasing);
    p->translate(all.center());
    const QRectF c(-r, -r, 2 * r, 2 * r);
    p->setPen(QPen(QColor(8, 12, 16, 215), w));
    p->drawEllipse(c);
    // Zwei helle Bögen mit auslaufendem Schweif: beim Drehen wirkt das wie ein Licht, das umläuft
    QConicalGradient g(0, 0, 0);
    QColor dim = m_color, full = m_color;
    dim.setAlphaF(m_text.isEmpty() ? 0.45f : 0.18f);
    full.setAlphaF(0.85f);
    g.setColorAt(0, full); g.setColorAt(0.42, dim); g.setColorAt(0.5, full); g.setColorAt(0.92, dim); g.setColorAt(1, full);
    p->setPen(QPen(g, w));
    p->setOpacity(m_text.isEmpty() ? 1 : 0.55);
    p->drawEllipse(c);
    p->setOpacity(1);
    for (const double k : {-0.5, 0.5}) { const double q = r + k * w; p->setPen(QPen(m_color.lighter(125), w * 0.13)); p->drawEllipse(QRectF(-q, -q, 2 * q, 2 * q)); }
    if (m_text.isEmpty()) return;
    QFont f("Inter");
    f.setPixelSize(qMax(4, int(w * 0.74)));
    f.setWeight(QFont::Bold);
    f.setLetterSpacing(QFont::AbsoluteSpacing, w * 0.08);
    p->setFont(f);
    const QFontMetricsF fm(f);
    const QString word = m_text.toUpper();
    const double gap = w * 1.5, wide = fm.horizontalAdvance(word) + gap, around = 2 * M_PI * r;
    const int times = qMax(1, int(around / wide));
    const double squeeze = qMin(1.0, around * 0.96 / wide);
    p->setPen(Qt::white);
    for (int t = 0; t < times; ++t) {
        double a = 360.0 * t / times - 90 - (wide - gap) * squeeze / 2 / r * 180 / M_PI;
        for (const QChar ch : word) {
            const double adv = fm.horizontalAdvance(ch) * squeeze;
            a += adv / 2 / r * 180 / M_PI;
            p->save();
            p->rotate(a + 90);
            p->translate(0, -r);
            p->scale(squeeze, 1);
            p->drawText(QPointF(-adv / 2 / squeeze, fm.capHeight() / 2), QString(ch));
            p->restore();
            a += adv / 2 / r * 180 / M_PI;
        }
        if (times > 1) {
            p->save();
            p->rotate(360.0 * (t + 0.5) / times);
            p->translate(0, -r);
            p->setBrush(m_color.lighter(140));
            p->setPen(Qt::NoPen);
            p->drawEllipse(QPointF(), w * 0.13, w * 0.13);
            p->restore();
            p->setPen(Qt::white);
        }
    }
}

OutlineItem::OutlineItem(QQuickItem *parent) : QQuickPaintedItem(parent) {
    setAntialiasing(true);
    connect(this, &OutlineItem::set, this, [this] { update(); });
}
void OutlineItem::paint(QPainter *p) {
    p->translate(4, 4);
    p->setRenderHint(QPainter::Antialiasing);
    int k = 0;
    for (const QVariant &v : std::as_const(m_groups)) {
        const QVariantMap g = v.toMap();
        const double grow = 3 - 2.6 * (k % 3); // mehrere Gruppen liegen ineinander, nicht aufeinander
        QList<QRectF> rects;
        for (const QVariant &r : g["rects"].toList()) rects << r.toRectF().adjusted(-grow, -grow, grow, grow);
        QPainterPath path;
        path.setFillRule(Qt::WindingFill);
        for (int i = 0; i < rects.size(); ++i) {
            path.addRect(rects[i]);
            for (int j = i + 1; j < rects.size(); ++j) { // Nachbarn verbinden: eine Form statt vieler Kästen
                const QRectF &a = rects[i], &b = rects[j];
                const bool row = qAbs(a.y() - b.y()) < 1 && qAbs(a.x() - b.x()) < a.width() * 1.4, col = qAbs(a.x() - b.x()) < 1 && qAbs(a.y() - b.y()) < a.height() * 1.4;
                if (row || col) path.addRect(a.united(b));
            }
        }
        QPainterPath one;
        for (const QPolygonF &q : path.simplified().toSubpathPolygons()) { // die Fuge zwischen vier Kacheln ist kein Loch
            const QRectF r = q.boundingRect();
            if (r.width() > 20 && r.height() > 20) one.addPolygon(q);
        }
        const QColor c(g["color"].toString());
        QColor soft = c;
        soft.setAlphaF(0.28f);
        p->setPen(QPen(soft, 5, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
        p->drawPath(one);
        p->setPen(QPen(c, 2, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
        p->drawPath(one);
        ++k;
    }
}

void WheelArea::wheelEvent(QWheelEvent *e) {
    e->accept();
    const bool pad = !e->pixelDelta().isNull() || e->source() != Qt::MouseEventNotSynthesized || e->device()->type() == QInputDevice::DeviceType::TouchPad;
    const QPointF d = e->pixelDelta().isNull() ? QPointF(e->angleDelta()) / 2 : QPointF(e->pixelDelta());
    if (pad && !(e->modifiers() & (Qt::ControlModifier | Qt::ShiftModifier))) { emit pan(d.x(), d.y()); return; }
    const double steps = (e->angleDelta().y() ? e->angleDelta().y() : e->angleDelta().x()) / 120.0;
    if (steps) emit zoom(steps, e->position().x(), e->position().y(), int(e->modifiers()));
}
