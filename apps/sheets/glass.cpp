#include "glass.h"
#include <QQuickWindow>
#include <QSGGeometryNode>
#include <QSGTexture>
#include <QSGTextureMaterial>
#include <cmath>
#include <QPainter>
#include <QPainterPath>
#include <cmath>

GlassCard::GlassCard(QQuickItem *parent) : QQuickPaintedItem(parent) {
    setAntialiasing(true);
    connect(this, &GlassCard::changed, this, [this] { update(); });
}

// Schatten als Neunteiler: einmal rechnen, für jede Größe strecken
static const QImage &shadow() {
    static const QImage img = [] {
        constexpr int side = 160;
        constexpr double pad = 34, r = 18, soft = 30;
        QImage i(side, side, QImage::Format_ARGB32_Premultiplied);
        for (int y = 0; y < side; ++y)
            for (int x = 0; x < side; ++x) {
                const double w = side / 2.0 - pad, dx = std::abs(x + 0.5 - side / 2.0) - (w - r), dy = std::abs(y + 0.5 - side / 2.0) - (w - r);
                const double d = std::hypot(std::max(dx, 0.0), std::max(dy, 0.0)) + std::min(std::max(dx, dy), 0.0) - r;
                const double t = std::clamp(1 - (d + soft / 3) / (soft * 4 / 3), 0.0, 1.0);
                i.setPixelColor(x, y, QColor(0, 0, 0, int(88 * t * t)));
            }
        return i;
    }();
    return img;
}

void GlassCard::paint(QPainter *p) {
    const QRectF all = boundingRect(), b = all.adjusted(pad(), pad(), -pad(), -pad());
    if (b.width() < 2 || b.height() < 2) return;
    p->setRenderHints(QPainter::Antialiasing | QPainter::SmoothPixmapTransform);
    const double r = std::min({m_radius, b.width() / 2, b.height() / 2});
    QPainterPath card, outside;
    card.addRoundedRect(b.adjusted(0.5, 0.5, -0.5, -0.5), r, r);
    outside.addRect(all);
    outside.addRoundedRect(b.adjusted(1, 1, -1, -1), r, r);

    p->save();
    p->setClipPath(outside); // ungerade Füllung: nur außerhalb der Karte
    const QImage &s = shadow();
    const double k = 72, dy = 10, m = s.width(), kx = std::min(k, all.width() / 2), ky = std::min(k, all.height() / 2);
    const double xs[] = {all.left(), all.left() + kx, all.right() - kx, all.right()}, ys[] = {all.top() + dy, all.top() + dy + ky, all.bottom() + dy - ky, all.bottom() + dy};
    const double from[] = {0, k, m - k, m};
    for (int i = 0; i < 3; ++i)
        for (int j = 0; j < 3; ++j)
            p->drawImage(QRectF(QPointF(xs[i], ys[j]), QPointF(xs[i + 1], ys[j + 1])), s, QRectF(QPointF(from[i], from[j]), QPointF(from[i + 1], from[j + 1])));
    p->restore();

    p->fillPath(card, m_tint);
    const auto white = [this](double a) { return QColor(255, 255, 255, int(255 * a * m_shine)); };
    const double len = b.width() * 0.42 + b.height() * 0.9; // 155°
    const QPointF c = b.center(), d(0.4226 * len / 2, 0.9063 * len / 2);
    QLinearGradient g(c - d, c + d);
    g.setColorAt(0, white(.17)); g.setColorAt(.38, white(.045)); g.setColorAt(.65, white(.02)); g.setColorAt(1, white(.09));
    p->fillPath(card, g);
    QLinearGradient low(0, b.bottom() - 26, 0, b.bottom());
    low.setColorAt(0, QColor(0, 0, 0, 0)); low.setColorAt(1, QColor(0, 0, 0, 46));
    p->fillPath(card, low);
    QLinearGradient edge(b.topLeft(), QPointF(b.left() + std::min(b.width(), 160.0) * .5, b.top() + std::min(b.height(), 160.0)));
    edge.setColorAt(0, white(.44)); edge.setColorAt(.12, white(.36)); edge.setColorAt(1, white(.17));
    p->setPen(QPen(edge, 1)); p->setBrush(Qt::NoBrush);
    p->drawPath(card);
    // helle Oberkante über die ganze Breite
    QLinearGradient top(0, b.top(), 0, b.top() + r);
    top.setColorAt(0, white(.4)); top.setColorAt(1, white(0));
    p->setPen(QPen(top, 1)); p->drawPath(card);
}

GlassBack::GlassBack(QQuickItem *parent) : QQuickItem(parent) { setFlag(ItemHasContents); }

void GlassBack::itemChange(ItemChange c, const ItemChangeData &d) {
    if (c == ItemSceneChange) {
        disconnect(m_tick);
        if (d.window) m_tick = connect(d.window, &QQuickWindow::afterAnimating, this, [this] { // vor jedem Bild: Liegt die Karte noch da?
            const QPointF p = mapToScene({});
            if (p != m_at && isVisible()) { m_at = p; update(); }
        });
    }
    QQuickItem::itemChange(c, d);
}

QSGNode *GlassBack::updatePaintNode(QSGNode *old, UpdatePaintNodeData *) {
    auto *n = static_cast<QSGGeometryNode *>(old);
    if (m_image.isNull() || width() < 1 || !window()) { delete n; m_fresh = true; return nullptr; }
    constexpr int corner = 6, count = 4 * (corner + 1);
    if (!n) {
        n = new QSGGeometryNode;
        auto *g = new QSGGeometry(QSGGeometry::defaultAttributes_TexturedPoint2D(), count);
        g->setDrawingMode(QSGGeometry::DrawTriangleStrip);
        n->setGeometry(g);
        n->setMaterial(new QSGOpaqueTextureMaterial);
        n->setFlags(QSGNode::OwnsGeometry | QSGNode::OwnsMaterial);
        m_fresh = true;
    }
    auto *mat = static_cast<QSGOpaqueTextureMaterial *>(n->material());
    if (m_fresh) {
        delete mat->texture();
        mat->setTexture(window()->createTextureFromImage(m_image));
        mat->setFiltering(QSGTexture::Linear);
        m_fresh = false;
    }
    // Wie „PreserveAspectCrop“: welcher Teil des Bildes im Fenster zu sehen ist
    const double W = window()->width(), H = window()->height(), s = qMax(W / m_image.width(), H / m_image.height());
    const double ox = (W - m_image.width() * s) / 2, oy = (H - m_image.height() * s) / 2;
    const QPointF at = mapToScene({});
    auto *v = n->geometry()->vertexDataAsTexturedPoint2D();
    const double w = width(), h = height(), r = qMin(m_radius, qMin(w, h) / 2);
    for (int i = 0; i < count; ++i) { // Der Rand im Zickzack: 0, letzter, 1, vorletzter … So wird das Vieleck ein Streifen
        const int e = i % 2 ? count - 1 - i / 2 : i / 2, c = e / (corner + 1);
        const double a = M_PI / 2 * (c + double(e % (corner + 1)) / corner) + M_PI;
        const double x = (c == 0 || c == 3 ? r : w - r) + std::cos(a) * r, y = (c < 2 ? r : h - r) + std::sin(a) * r;
        v[i].set(x, y, (at.x() + x - ox) / s / m_image.width(), (at.y() + y - oy) / s / m_image.height());
    }
    n->markDirty(QSGNode::DirtyGeometry | QSGNode::DirtyMaterial);
    return n;
}

QImage GlassBack::soft(const QImage &src) {
    if (src.isNull()) return {};
    QImage a = src.scaledToWidth(240, Qt::SmoothTransformation).convertToFormat(QImage::Format_RGB32);
    constexpr int R = 3;
    for (int pass = 0; pass < 6; ++pass) { // dreimal waagerecht, dreimal senkrecht
        QImage b(a.size(), a.format());
        const bool h = pass % 2 == 0;
        for (int y = 0; y < a.height(); ++y)
            for (int x = 0; x < a.width(); ++x) {
                int r = 0, g = 0, bl = 0;
                for (int d = -R; d <= R; ++d) {
                    const QRgb c = h ? a.pixel(qBound(0, x + d, a.width() - 1), y) : a.pixel(x, qBound(0, y + d, a.height() - 1));
                    r += qRed(c); g += qGreen(c); bl += qBlue(c);
                }
                constexpr int n = 2 * R + 1;
                b.setPixel(x, y, qRgb(r / n, g / n, bl / n));
            }
        a = b;
    }
    for (int y = 0; y < a.height(); ++y) { // satter, und so dunkel wie der Hintergrund selbst (Main.qml)
        auto *l = reinterpret_cast<QRgb *>(a.scanLine(y));
        for (int x = 0; x < a.width(); ++x) {
            const double g = qGray(l[x]);
            const auto f = [g](int v, int dim) { return qBound(0, int((g + (v - g) * 1.5) * 0.66 + dim * 0.34), 255); };
            l[x] = qRgb(f(qRed(l[x]), 14), f(qGreen(l[x]), 22), f(qBlue(l[x]), 28));
        }
    }
    return a;
}
