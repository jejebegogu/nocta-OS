// Zeichnet Seiten: Papier, Vorlage, Bilder, PDFs, Tinte. Läuft in beliebigen Threads.
#pragma once
#include "model.h"
#include <QPainter>
#include <QSet>

namespace render {

// clip in mm; der Painter ist schon auf mm skaliert, scale = Pixel je mm.
// skip: Elemente, die gerade an anderer Stelle hängen (Auswahl wird gezogen)
// wordless: Text, der gerade bearbeitet wird; seine Wörter zeigt das Eingabefeld
void page(QPainter &p, const PageSnap &s, const QRectF &clip, double scale, const QSet<const Element *> &skip = {}, bool forPdf = false, const Element *wordless = nullptr);
void element(QPainter &p, const Element &e, const PageStyle &style, const QString &dir, const QRectF &clip, double scale, bool forPdf = false);
// Was von Bildern, Zetteln und Textfeldern über den Seitenrand ragt, ohne Papier. Tinte nur dort, wo sie auf so etwas liegt.
// only: allein dieses Element malen
void overhang(QPainter &p, const PageSnap &s, const QRectF &clip, double scale, const QSet<const Element *> &skip = {}, bool forPdf = false, const Element *wordless = nullptr, const Element *only = nullptr);
bool overhangs(const Element &e, const PageStyle &style);
QRectF overhangRect(const Element &e); // samt Schatten
void paper(QPainter &p, const PageStyle &style, const QRectF &clip, double scale);
QImage image(const PageSnap &s, const QRectF &rect, double scale); // Ausschnitt als Bild
QRectF contentRect(const PageSnap &s); // Seite; bei unendlicher Seite alles Gezeichnete mit Rand
QRectF fullRect(const PageSnap &s);    // dazu, was über den Rand ragt
void sheet(QPainter &p, const PageSnap &s, double scale, bool forPdf = false); // alles in fullRect, zum Ausgeben

// Anhänge
QSizeF assetSize(const QString &dir, const QString &asset, int pdfPage); // PDF in mm, Bilder in Pixeln
int pdfPages(const QString &file); // 0 = kein lesbares PDF

} // namespace render
