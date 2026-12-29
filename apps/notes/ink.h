// Tinte: aus Stiftpunkten wird ein glatter Strich mit wechselnder Dicke. Alles in Millimetern.
//
// Glättung in zwei Stufen nach dem veröffentlichten Verfahren „Ink Stroke Modeler“ (Google):
// 1. Zittern: langsame Bewegungen werden über ein kurzes Zeitfenster gemittelt. Schnelle nicht,
//    da fällt Zittern nicht auf und Mitteln würde Ecken abschneiden.
// 2. Feder: Die Spitze hängt als Masse an einer gedämpften Feder am Stift und rundet so den Rest.
// Das Ende holt den Stift immer ein, damit nichts nachzieht.
#pragma once
#include <QPainterPath>
#include <QPointF>
#include <QVector>
#include <deque>

namespace ink {

struct Point {
    float x = 0, y = 0;
    float r = 0; // halbe Strichdicke
    QPointF pos() const { return {x, y}; }
};
using Points = QVector<Point>;

enum Pen { Ballpoint = 0, Fountain = 1, Gel = 2, Fineliner = 3, Highlighter = 4 };
Pen penFromName(const QString &name);

class Modeler {
public:
    // width in mm, stabilize 0…1, pressureGain 0,5…2 (kleiner = schon leichter Druck wird dick)
    void begin(Pen pen, double width, double stabilize, double pressureGain);
    // t in Sekunden, pressure 0…1 (Maus: 0,5)
    void add(QPointF p, double t, double pressure);
    // Strich bis zur Stiftspitze, mit auslaufendem Ende
    Points display() const;
    // Fertiger Strich, ausgedünnt
    Points finish() const { return simplify(display(), 0.008); }
    // Ab diesem Punkt kann sich display() noch ändern (für das Neuzeichnen)
    int stableCount() const;
    QPointF start() const { return m_start; }
    QPointF last() const { return m_last; }
    bool empty() const { return !m_started; }
    double speed() const { return m_speed; } // mm/s
    double pressure() const { return m_pressure; }
    // Gerader Strich mit der Dicke dieses Stifts
    // Eine angesetzte Seite läuft nicht aus, sonst klafft die Ecke
    Points line(QPointF a, QPointF b, bool joinA = false, bool joinB = false) const;
    double evenRadius() const; // gleichmäßige halbe Dicke für Linien und Formen
    // Länge des Wegs und Abstand Anfang–Ende: gerade genug zum Geradeziehen?
    bool looksStraight() const;

    static Points simplify(const Points &in, double tolerance);

private:
    struct Raw { QPointF p; double t, speed; };
    struct State { QPointF pos, vel; double width; double travelled; double speed; QPointF dir; };
    void step(State &s, QPointF anchor, double pressure, double dt, Points &out) const;
    double widthFactor(const State &s, double pressure) const;
    void taperEnd(Points &pts) const;
    double taperLength() const;

    Pen m_pen = Gel;
    double m_width = 0.5, m_gain = 1;
    double m_window = 0.04, m_floor = 13, m_ceil = 40, m_mass = 11.0 / 32400, m_drag = 72;
    bool m_started = false;
    std::deque<Raw> m_raw;
    QPointF m_start, m_last, m_lastAnchor;
    double m_lastT = 0, m_pressure = 0.5, m_lastPressure = 0.5, m_speed = 0, m_rawLength = 0;
    State m_state{};
    Points m_points;
};

// Umriss eines Strichs als eine Fläche (WindingFill), ohne Löcher an Überschneidungen
QPainterPath outline(const Points &pts);
QRectF bounds(const Points &pts);
// Trifft die Radiererspur a→b (Radius mm) den Strich?
bool hits(const Points &pts, QPointF a, QPointF b, double radius);
// Strich ohne das Stück unter der Spur, das bis zur nächsten Kreuzung mit einem anderen Strich reicht (oder mit sich selbst)
QVector<Points> cutToCrossings(const Points &pts, const QVector<const Points *> &others, QPointF a, QPointF b, double radius);
// Strich ohne den Teil unter der Radiererspur
QVector<Points> cut(const Points &pts, QPointF a, QPointF b, double radius);
double segmentDistance(QPointF p, QPointF a, QPointF b);

} // namespace ink
