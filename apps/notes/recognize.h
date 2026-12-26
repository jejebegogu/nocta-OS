// Liest Ziffern und Rechenzeichen aus Strichen. Alles auf dem Gerät: ein kleines Netz (symbols.net,
// gelernt mit training/train.py) benennt einzelne Zeichen, eine Suche entscheidet, welche Striche zusammengehören.
#pragma once
#include <QPointF>
#include <QRectF>
#include <QString>
#include <QVector>
#include <functional>

namespace recognize {

using Line = QVector<QPointF>;

struct Symbol {
    QString text;         // ein Zeichen; bei fertigen Werten (Würfel auf dem Blatt) eine Zahl
    QRectF box;
    QVector<int> strokes; // Stellen in der Eingabe
    double score = 0;     // log p
};
struct Reading {
    QVector<Symbol> symbols;
    double score = 0;
    QString text() const;
};
struct Input {
    Line points;
    QString fixed; // schon bekannt, wird nicht gelesen
};

// Mehrere Lesarten einer Zeile, beste zuerst. `H` ist die Zeichenhöhe in derselben Einheit wie die Punkte.
QVector<Reading> read(const QVector<Input> &strokes, double H, int most = 24);

// Ein einzelnes Zeichen: log p je Klasse in der Reihenfolge von classes()
QVector<float> classify(const QVector<Line> &strokes);
QString classes();

// Ein Strich mit Spitze nach links (`dir` -1, wie <) oder rechts (+1, wie >), auch krumm oder ungleich lang.
// Eine 7 ohne Querstrich zählt mit, das muss der Zusammenhang klären.
bool pointed(const Line &stroke, int dir);

// Vorlage zum Schreiben von Ergebnissen: Striche im Kasten 0…1 (Höhe), Breite dazu
struct Glyph { QVector<Line> lines; double width = 0.6; };
Glyph glyph(QChar c);

} // namespace recognize
