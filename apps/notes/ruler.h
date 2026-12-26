// Lineal und Geodreieck, eigene Koordinaten in mm um die Mitte
#pragma once
#include <QPolygonF>
#include <QQuickPaintedItem>

inline QPolygonF rulerShape(int kind) {
    if (kind == 1) return QPolygonF({{-100, -16}, {100, -16}, {100, 16}, {-100, 16}});
    // Geodreieck: lange Kante unten, Nullpunkt in deren Mitte
    return QPolygonF({{-80, 27}, {80, 27}, {0, -53}});
}

class RulerItem : public QQuickPaintedItem {
    Q_OBJECT
    Q_PROPERTY(int kind MEMBER m_kind NOTIFY changed)
    Q_PROPERTY(double pxPerMm MEMBER m_px NOTIFY changed)
public:
    explicit RulerItem(QQuickItem *parent = nullptr);
    void paint(QPainter *p) override;
signals:
    void changed();
private:
    int m_kind = 1;
    double m_px = 5;
};

// Vorschau einer Vorlage für „Neues Notizbuch“ und „Papier“
class PaperPreview : public QQuickPaintedItem {
    Q_OBJECT
    Q_PROPERTY(QVariantMap paper MEMBER m_style NOTIFY changed)
    Q_PROPERTY(double zoom MEMBER m_zoom NOTIFY changed) // Pixel je mm, 0 = ganze Seite einpassen
public:
    explicit PaperPreview(QQuickItem *parent = nullptr);
    void paint(QPainter *p) override;
signals:
    void changed();
private:
    QVariantMap m_style;
    double m_zoom = 0;
};
