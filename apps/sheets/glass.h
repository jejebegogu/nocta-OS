// Schwebende Glaskarte: weicher Schatten außen, Tönung, schräger Glanz und Lichtkante oben links (DESIGN.md „Tiefe statt Fläche“).
// Der Grund dahinter ist schon weich, deshalb braucht es keine eigene Weichzeichnung. Gemalt wird nur bei neuer Größe.
#pragma once
#include <QColor>
#include <QImage>
#include <QQuickPaintedItem>

class GlassCard : public QQuickPaintedItem {
    Q_OBJECT
    Q_PROPERTY(double radius MEMBER m_radius NOTIFY changed)
    Q_PROPERTY(QColor tint MEMBER m_tint NOTIFY changed)
    Q_PROPERTY(double shine MEMBER m_shine NOTIFY changed)
    Q_PROPERTY(double pad READ pad CONSTANT) // Platz für den Schatten rundum
public:
    explicit GlassCard(QQuickItem *parent = nullptr);
    void paint(QPainter *p) override;
    static double pad() { return 34; }
signals:
    void changed();

private:
    double m_radius = 18, m_shine = 1;
    QColor m_tint = QColor(30, 46, 57, 92);
};

// Eigenes Bild als Hintergrund: Unter jeder Karte liegt derselbe Ausschnitt, nur weich und satter. Das Bild ist dafür winzig
// (240 Punkte breit), die Grafikkarte zieht es auf; beim Scrollen wandern nur die Koordinaten.
class GlassBack : public QQuickItem {
    Q_OBJECT
    Q_PROPERTY(QVariant image READ image WRITE setImage NOTIFY changed)
    Q_PROPERTY(double radius MEMBER m_radius NOTIFY changed)
public:
    explicit GlassBack(QQuickItem *parent = nullptr);
    QVariant image() const { return m_image; }
    void setImage(const QVariant &i) { m_image = i.value<QImage>(); m_fresh = true; emit changed(); update(); }
    static QImage soft(const QImage &src);
signals:
    void changed();

protected:
    QSGNode *updatePaintNode(QSGNode *old, UpdatePaintNodeData *) override;
    void itemChange(ItemChange c, const ItemChangeData &d) override;

private:
    QImage m_image;
    double m_radius = 18;
    bool m_fresh = true;
    QPointF m_at;
    QMetaObject::Connection m_tick;
};
