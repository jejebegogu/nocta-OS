// Liest GIMP-Dateien (.xcf, Fassungen 0 bis 3.x) nach der öffentlichen Beschreibung devel-docs/xcf.txt. Nur Lesen, nur Ebenen.
#pragma once
#include <QImage>
#include <QList>
#include <QString>

struct XcfLayer {
    QString name, group;
    QPoint at;       // linke obere Ecke des beschnittenen Bildes auf der Leinwand
    QImage image;    // ohne durchsichtigen Rand, ARGB32
    double opacity = 1;
    bool visible = true;
};
struct Xcf {
    QString error;
    QSize size;
    double grid = 0; // Rasterweite aus GIMP, 0: keins
    QPointF gridAt;
    QList<XcfLayer> layers; // oberste zuerst
};
Xcf readXcf(const QString &file);
// Zusammenhängende Teile einer Ebene, kleine Krümel beim nächsten großen Teil (60 Tokens auf einer Ebene)
QList<QRect> islands(const QImage &img);
QImage cut(const QImage &img, const QRect &r, const QList<QRect> &all); // ein Teil ohne seine Nachbarn
