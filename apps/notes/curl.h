// Umblättern: Die Seite rollt sich über einen Zylinder, der schräg über das Blatt wandert.
// Reine Geometrie mit Texturen, ohne eigene Shader.
#pragma once
#include <QRectF>
#include <QSGNode>
class QSGTexture;

namespace curl {
struct Look {
    QRectF rect;      // Seite auf dem Bildschirm
    double progress;  // 0 = liegt, 1 = umgeblättert
    double grip;      // 0…1: wo der Finger die Seite hält (Höhe), kippt die Rolle
};
// Knoten mit Schatten, Vorderseite, Rückseite und Lichtverlauf. Texturen gehören dem Aufrufer.
QSGNode *node(const Look &look, QSGTexture *front, QSGTexture *back);
}
