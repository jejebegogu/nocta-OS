// Gezeichnete Teile der Map: Nebel, Raster, Flächen, Status-Ringe und der gemeinsame Umriss einer Gruppe
#pragma once
#include "board.h"
#include <QColor>
#include <QQuickItem>
#include <QQuickPaintedItem>

// Nebelmaske in Kacheln, damit beim Radieren nur das Berührte neu auf die Grafikkarte geht
class FogItem : public QQuickItem {
    Q_OBJECT
    Q_PROPERTY(Board *board READ board WRITE setBoard NOTIFY set)
    Q_PROPERTY(QString mapId MEMBER m_map NOTIFY set)
    Q_PROPERTY(QString fog MEMBER m_layer NOTIFY set)
    Q_PROPERTY(QColor color MEMBER m_color NOTIFY set)
public:
    explicit FogItem(QQuickItem *parent = nullptr);
    Board *board() const { return m_board; }
    void setBoard(Board *b);
signals:
    void set();

protected:
    QSGNode *updatePaintNode(QSGNode *old, UpdatePaintNodeData *) override;

private:
    void look();
    Board *m_board = nullptr;
    QString m_map, m_layer;
    QColor m_color = Qt::black;
    QImage m_mask;
    QRect m_dirty;
    bool m_all = true;
};

class GridItem : public QQuickItem {
    Q_OBJECT
    Q_PROPERTY(double cell MEMBER m_cell NOTIFY set)
    Q_PROPERTY(double ox MEMBER m_ox NOTIFY set)
    Q_PROPERTY(double oy MEMBER m_oy NOTIFY set)
    Q_PROPERTY(double line MEMBER m_line NOTIFY set) // Strichbreite in Bildpunkten der Map
    Q_PROPERTY(QColor color MEMBER m_color NOTIFY set)
public:
    explicit GridItem(QQuickItem *parent = nullptr);
signals:
    void set();

protected:
    QSGNode *updatePaintNode(QSGNode *old, UpdatePaintNodeData *) override;

private:
    double m_cell = 70, m_ox = 0, m_oy = 0, m_line = 1;
    QColor m_color;
};

// Fläche mit weichem Rand; `points` frei (erster Punkt: Mitte des Fächers) oder aus shape, reach, across
class AreaItem : public QQuickItem {
    Q_OBJECT
    Q_PROPERTY(QString shape MEMBER m_shape NOTIFY set)
    Q_PROPERTY(double reach MEMBER m_reach NOTIFY set)
    Q_PROPERTY(double across MEMBER m_across NOTIFY set)
    Q_PROPERTY(double rim MEMBER m_rim NOTIFY set)
    Q_PROPERTY(double glow MEMBER m_glow NOTIFY set)
    Q_PROPERTY(QColor color MEMBER m_color NOTIFY set)
    Q_PROPERTY(QVariantList points MEMBER m_points NOTIFY set)
    Q_PROPERTY(bool flat MEMBER m_flat NOTIFY set) // gleichmäßig, ohne Rand
public:
    explicit AreaItem(QQuickItem *parent = nullptr);
signals:
    void set();

protected:
    QSGNode *updatePaintNode(QSGNode *old, UpdatePaintNodeData *) override;

private:
    QString m_shape = "circle";
    double m_reach = 100, m_across = 20, m_rim = 3, m_glow = 0.25;
    QColor m_color;
    QVariantList m_points;
    bool m_flat = false;
};

// Ein Status-Ring: leuchtendes Band, der Name läuft darin im Kreis
class RingItem : public QQuickPaintedItem {
    Q_OBJECT
    Q_PROPERTY(QString text MEMBER m_text NOTIFY set)
    Q_PROPERTY(QColor color MEMBER m_color NOTIFY set)
    Q_PROPERTY(double band MEMBER m_band NOTIFY set)
public:
    explicit RingItem(QQuickItem *parent = nullptr);
    void paint(QPainter *p) override;
signals:
    void set();

private:
    QString m_text;
    QColor m_color;
    double m_band = 8;
};

// Eine Umrandung um alle Kacheln einer Gruppe zusammen
class OutlineItem : public QQuickPaintedItem {
    Q_OBJECT
    Q_PROPERTY(QVariantList groups MEMBER m_groups NOTIFY set) // {color, rects: […]}
public:
    explicit OutlineItem(QQuickItem *parent = nullptr);
    void paint(QPainter *p) override;
signals:
    void set();

private:
    QVariantList m_groups;
};

// Mausrad und Touchpad sauber getrennt: Rad zoomt, zwei Finger schieben
class WheelArea : public QQuickItem {
    Q_OBJECT
public:
    using QQuickItem::QQuickItem;
signals:
    void zoom(double steps, double x, double y, int modifiers);
    void pan(double dx, double dy);

protected:
    void wheelEvent(QWheelEvent *e) override;
};
