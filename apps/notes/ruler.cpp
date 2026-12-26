#include "ruler.h"
#include "render.h"
#include <QPainter>
#include <QPainterPath>
#include <cmath>

RulerItem::RulerItem(QQuickItem *parent) : QQuickPaintedItem(parent) {
    connect(this, &RulerItem::changed, this, [this] {
        const QRectF b = rulerShape(m_kind).boundingRect();
        const double r = m_kind == 1 ? 101 : 82; // quadratisch um die Mitte, dreht sich dann ohne Versatz
        setSize({2 * r * m_px, 2 * (m_kind == 1 ? 17 : 82) * m_px});
        Q_UNUSED(b);
        // Stark vergrößert reicht eine kleinere Textur
        const double k = qMin(1.0, 3600.0 / qMax(1.0, width()));
        setTextureSize({int(width() * k), int(height() * k)});
        setContentsScale(k);
        update();
    });
    setAntialiasing(true);
}

void RulerItem::paint(QPainter *p) {
    p->setRenderHint(QPainter::Antialiasing);
    p->translate(width() / 2, height() / 2);
    p->scale(m_px, m_px);
    const QPolygonF shape = rulerShape(m_kind);
    QPainterPath body;
    body.addPolygon(shape);
    body.closeSubpath();
    if (m_kind == 2) { // Griffmulde
        QPainterPath hole;
        hole.addRoundedRect(QRectF(-9, -22, 18, 7), 3.5, 3.5);
        body -= hole;
    }
    // Rauchglas mit Lagunenschimmer: auf weißem wie dunklem Papier lesbar
    QLinearGradient g(shape.boundingRect().topLeft(), shape.boundingRect().bottomRight());
    g.setColorAt(0, QColor(74, 110, 122, 150));
    g.setColorAt(0.5, QColor(40, 62, 74, 158));
    g.setColorAt(1, QColor(42, 125, 118, 150));
    p->fillPath(body, g);
    p->setPen(QPen(QColor(255, 255, 255, 120), 0.35));
    p->drawPath(body);
    const QColor ink(244, 251, 250);
    const auto pen = [&](double w) { p->setPen(QPen(ink, qMax(w, 0.9 / m_px), Qt::SolidLine, Qt::FlatCap)); };
    QFont f("Inter");
    f.setPixelSize(100);
    const auto text = [&](QPointF at, double size, const QString &t, double angle = 0) {
        p->save();
        p->translate(at);
        p->rotate(angle);
        p->scale(size / 100, size / 100);
        p->setFont(f);
        p->setPen(ink);
        p->drawText(QRectF(-400, -100, 800, 200), Qt::AlignCenter, t);
        p->restore();
    };
    if (m_kind == 1) {
        for (int i = 0; i <= 190; i++) {
            const double x = -95 + i, l = i % 10 == 0 ? 5.5 : i % 5 == 0 ? 4 : 2.6;
            pen(i % 10 ? 0.12 : 0.2);
            p->drawLine(QPointF(x, -16), QPointF(x, -16 + l));
            p->drawLine(QPointF(x, 16), QPointF(x, 16 - l));
            if (i % 10 == 0) {
                text({x, -7.6}, 3.4, QString::number(i / 10));
                text({x, 7.6}, 3.4, QString::number(19 - i / 10));
            }
        }
        return;
    }
    for (int i = -70; i <= 70; i++) { // lange Kante, Null in der Mitte
        const double l = i % 10 == 0 ? 4.5 : i % 5 == 0 ? 3.4 : 2.2;
        pen(i % 10 ? 0.12 : 0.2);
        p->drawLine(QPointF(i, 27), QPointF(i, 27 - l));
        if (i % 10 == 0) text({double(i), 20.4}, 3, QString::number(std::abs(i / 10)));
    }
    for (int a = 0; a <= 180; a++) { // Winkelmesser um den Nullpunkt
        const double w = a * M_PI / 180, r = 45, l = a % 10 == 0 ? 4 : a % 5 == 0 ? 3 : 1.8;
        const QPointF n(std::cos(w), -std::sin(w)), o(0, 27);
        if (a < 6 || a > 174) continue;
        pen(a % 10 ? 0.1 : 0.18);
        p->drawLine(o + n * r, o + n * (r - l));
        if (a % 10 == 0) text(o + n * (r - 6.5), 2.6, QString::number(a), 90 - a);
    }
    pen(0.15);
    p->drawLine(QPointF(0, 27), QPointF(0, -10));
    p->setPen(QPen(QColor(244, 251, 250, 90), 0.15));
    for (int i = 5; i <= 15; i += 5) p->drawLine(QPointF(-60 + i, 27 - i), QPointF(60 - i, 27 - i));
}

PaperPreview::PaperPreview(QQuickItem *parent) : QQuickPaintedItem(parent) {
    connect(this, &PaperPreview::changed, this, [this] { update(); });
}

void PaperPreview::paint(QPainter *p) {
    const PageStyle s = PageStyle::fromJson(QJsonObject::fromVariantMap(m_style));
    const double z = m_zoom > 0 ? m_zoom : qMin(width() / s.size.width(), height() / s.size.height());
    p->scale(z, z);
    render::paper(*p, s, QRectF(0, 0, width() / z, height() / z), z);
}
