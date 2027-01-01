// Wände, Räume und was ein Token sehen kann. Reine Geometrie, ohne Zustand.
#pragma once
#include "model.h"
#include <QLineF>

QList<QLineF> blockers(const Map &m); // Wände ohne offene Türen
// Was man von `from` aus bis `reach` sieht; der Umriss läuft einmal im Kreis
QPolygonF visible(const QPointF &from, double reach, const QList<QLineF> &walls);
// Äußerer Umriss der gewählten Wände, leer, wenn sie nichts einschließen
QPolygonF outline(const QList<QLineF> &walls, double tolerance);
// Alle Nebel mit Licht von diesen Punkten aus aufdecken (Radius in Bildpunkten)
bool reveal(Map *m, const QList<QPair<QPointF, double>> &eyes);
