// Ein Würfelwurf auf dem Blatt: links die Summe wie von Hand geschrieben, daneben jeder Würfel mit seiner Zahl.
#pragma once
#include "calc.h"
#include "model.h"
#include <QPainter>

namespace dice {
// Rechnet die Zeile mit genau diesen Würfen nach
calc::Result replay(const QString &line, const QVector<int> &rolls);
QVector<int> rollsOf(const calc::Result &r);
QString total(const Element &e);
// Platzbedarf, wenn die Summe H hoch geschrieben ist
QSizeF size(const QString &line, const QVector<int> &rolls, double H);
double heightOf(const Element &e); // H aus der Größe des Elements
void paint(QPainter &p, const Element &e); // Ursprung in der Mitte des Elements
bool comma();              // Kommazahlen mit Komma?
double writtenWidth(const QString &text, double H);
QVector<ink::Points> written(const QString &text, QPointF topLeft, double H, double radius);
} // namespace dice
