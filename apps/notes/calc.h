// Rechnen und Würfeln: aus einer gelesenen Zeile wie „198-8“, „2d6+3+1d8“ oder „102+x=9“ ein Ergebnis machen.
// Kein Bezug zur Handschrift; die liest recognize.h.
#pragma once
#include <QString>
#include <QVector>
#include <functional>

namespace calc {

struct Dice {
    int sides = 6;
    bool minus = false; // wird abgezogen
    QVector<int> rolls;
};

struct Result {
    bool ok = false;
    QString error;          // für Menschen, leer wenn die Zeile gar keine Rechnung ist
    bool equation = false;  // hat ein x und ein =
    QVector<double> values; // bei Gleichungen alle Lösungen, x darf auch im Nenner stehen
    QVector<Dice> dice;
};

using Roll = std::function<int(int sides)>;

// Gleichverteilt 1…sides, aus dem Zufallsspeicher des Systems (getrandom)
int roll(int sides);

// Zeichen: 0-9 , . + - x * · : ÷ / ( ) d w =, dazu √ ³√ ² ⁻¹ ^ und sin cos tan ln log (Winkel in Grad).
// Ein x zwischen zwei Zahlen ist mal, sonst die Unbekannte.
Result evaluate(const QString &line, const Roll &roll = calc::roll);
bool hasUnknown(const QString &line);

// Auf höchstens vier Nachkommastellen gerundet
QString number(double v, bool comma);
// Womit trennt die Zeile die Nachkommastellen? ',' oder '.', 0 wenn sie es nicht verrät
char decimalSign(const QString &line);
// Zum Anzeigen: echte Mal-, Minus- und Geteiltzeichen mit Abstand
QString pretty(const QString &line);

} // namespace calc
