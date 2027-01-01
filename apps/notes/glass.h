// Nocta-Glas über dem Blatt: Was darunter liegt, scheint weichgezeichnet durch, die Kante bricht es,
// darüber Tönung, Glanz, Lichtkante und Körnung (DESIGN.md „Tiefe statt Fläche“). Der Compositor
// kann das nur für ganze Fenster; hier rechnet es der Prozessor klein vor, ohne eigenen Shader.
#pragma once
#include "canvas.h"
#include <QElapsedTimer>
#include <QPainterPath>
#include <QPointer>
#include <QQuickPaintedItem>
#include <QTimer>

class GlassItem : public QQuickPaintedItem {
    Q_OBJECT
    Q_PROPERTY(NoteCanvas *canvas READ canvas WRITE setCanvas NOTIFY changed)
    Q_PROPERTY(QString shape MEMBER m_shape NOTIFY changed)          // "card", "ring", "wedge"
    Q_PROPERTY(double radius MEMBER m_radius NOTIFY changed)         // Ecken der Karte
    Q_PROPERTY(double inner MEMBER m_inner NOTIFY changed)           // innerer Halbmesser von Ring und Keil
    Q_PROPERTY(int count MEMBER m_count NOTIFY changed)              // Plätze auf dem Ring
    Q_PROPERTY(QPointF at MEMBER m_at NOTIFY changed)                // nur damit Verschieben neu zeichnet
    Q_PROPERTY(double pad READ pad CONSTANT)                         // Platz für den Schatten rundum
public:
    explicit GlassItem(QQuickItem *parent = nullptr);
    void paint(QPainter *p) override;
    NoteCanvas *canvas() const { return m_canvas; }
    void setCanvas(NoteCanvas *c);
    static double pad() { return 26; }

signals:
    void changed();

protected:
    void updatePolish() override;
    void geometryChange(const QRectF &n, const QRectF &o) override;
    void itemChange(ItemChange c, const ItemChangeData &d) override;

private:
    void refresh();
    void follow(); // das Blatt bewegt sich: höchstens 20-mal je Sekunde neu
    QRectF body() const { return boundingRect().adjusted(pad(), pad(), -pad(), -pad()); }
    QPainterPath outline(double inset) const;
    QImage shadow(const QPainterPath &path);
    void face(QPainter *p, const QPainterPath &path);

    QPointer<NoteCanvas> m_canvas;
    QString m_shape = "card";
    double m_radius = 22, m_inner = 40;
    int m_count = 8;
    QPointF m_at;
    QImage m_back;       // verkleinert, weich, gesättigt
    QRectF m_backRect;   // Lage in eigenen Koordinaten
    QImage m_shadow;
    QString m_shadowKey;
    // Alles über dem Grund hängt nur an Form und Größe, beim Zoomen also nie neu
    QImage m_face;
    QString m_faceKey;
    QPainterPath m_path, m_edge;
    QElapsedTimer m_since;
    QTimer m_later;
};

// Lupe der Pipette: die Bildpunkte rund um `spot`, die mittlere ist eingerahmt
class LensItem : public QQuickPaintedItem {
    Q_OBJECT
    Q_PROPERTY(NoteCanvas *canvas MEMBER m_canvas NOTIFY changed)
    Q_PROPERTY(QPointF spot MEMBER m_spot NOTIFY changed)
public:
    explicit LensItem(QQuickItem *parent = nullptr) : QQuickPaintedItem(parent) { connect(this, &LensItem::changed, this, [this] { update(); }); }
    void paint(QPainter *p) override;
signals:
    void changed();
private:
    NoteCanvas *m_canvas = nullptr;
    QPointF m_spot;
};
