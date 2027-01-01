// Handballen-Erkennung. Der Compositor lässt Finger weg, solange der Stift in Reichweite ist. Übrig
// bleiben zwei Fälle, die nur das Programm kennt:
// - Die Hand landet kurz vor dem Stift: Was sie bis dahin verschoben hat, wird zurückgenommen
//   (NoteCanvas::eventFilter, TabletEnterProximity).
// - Der Stift hebt zwischen zwei Wörtern ab, die Hand liegt oder rutscht noch: Neue Finger zählen
//   eine Weile nicht, nahe der letzten Schreibstelle länger als weiter weg. Wischt einer davon gleich
//   nach dem Aufsetzen zügig los, war es doch keine Hand: Die liegt oder rutscht langsam.
#pragma once
#include <QPointF>
#include <cmath>

struct Palm {
    int mode = 1; // 0 aus, 1 normal, 2 streng
    bool near = false, down = false;
    qint64 left = -1000000; // Stift zuletzt gesehen, ms
    QPointF last;           // und wo (Pixel)

    // Zählt ein neuer Finger an dieser Stelle als Handballen?
    bool rejects(QPointF p, qint64 now, double pxPerCm) const {
        if (mode == 0) return false;
        if (near || down) return true;
        const qint64 ago = now - left;
        const double cm = std::hypot(p.x() - last.x(), p.y() - last.y()) / pxPerCm;
        const bool close = cm < 11;
        if (mode == 2) return ago < (close ? 3500 : 1200);
        return ago < (close ? 1400 : 350);
    }
    // Kurz nach dem Schreiben aufgesetzt, seitdem so weit gezogen: gewischt?
    bool isSwipe(double px, qint64 since, qint64 now, double pxPerCm) const {
        return !near && !down && now - left > 120 && since < 400 && px > (mode == 2 ? 1.6 : 1.0) * pxPerCm;
    }
    // Drei und mehr Berührungen auf einmal sind eine Hand, keine Geste
    bool isHand(int fingers) const { return mode != 0 && fingers >= 3; }
};
