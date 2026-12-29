// Formen: ein von Hand gemalter, geschlossener Strich wird zu Rechteck, Dreieck, Kreis, Vieleck. Alles in Millimetern.
#pragma once
#include "ink.h"
#include <QPolygonF>

namespace shape {

struct Shape {
    enum Kind { None, Polygon, Ellipse } kind = None;
    QPolygonF corners;      // Polygon, letzte Ecke nicht wiederholt
    QPointF center;
    double rx = 0, ry = 0, angle = 0; // Ellipse, Grad

    explicit operator bool() const { return kind != None; }
    Shape scaled(double k) const;     // um die Mitte
};

// None, wenn der Strich offen, zu klein oder keine klare Form ist
Shape recognize(const ink::Points &pts);
// Als Strich mit halber Dicke r, Anfang = Ende
ink::Points trace(const Shape &s, double r);
// Enden einer geraden Linie oder Ecken einer Form; leer bei allem von Hand Geschriebenen
QVector<QPointF> anchors(const ink::Points &pts);

} // namespace shape
