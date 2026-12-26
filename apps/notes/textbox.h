// Getippter Text auf der Seite: Satz an den Linien des Papiers, Felder und Haftnotizen.
// Gerechnet wird in Einheiten von 1/10 mm. Das Eingabefeld (QML TextEdit) benutzt dieselben Werte,
// damit beim Verlassen nichts springt.
#pragma once
#include "model.h"
#include <QPainter>
#include <QTextDocument>

namespace textbox {
constexpr double kUnit = 10;

double pad(const TextStyle &t); // Innenabstand, mm
void format(QTextDocument *d, const TextStyle &t); // Zeilenabstand; Schrift setzt der Aufrufer
QFont font(const TextStyle &t);
double height(const TextStyle &t, double width); // mm samt Innenabstand
double baseline(const TextStyle &t);             // Oberkante bis erste Grundlinie, mm
void paint(QPainter &p, const Element &e, bool words = true);

// Linien des Papiers: erste Grundlinie und Abstand; Abstand 0 = keine
struct Ruling { double first = 0, step = 0; };
Ruling ruling(const PageStyle &s);
double leftEdge(const PageStyle &s); // hier fängt Text üblicherweise an
double pitchFor(const TextStyle &t, const PageStyle &s);
// Zeilenabstand und Höhe so setzen, dass die Schrift auf den Linien sitzt
ElementPtr aligned(const Element &e, const PageStyle &s);
} // namespace textbox
