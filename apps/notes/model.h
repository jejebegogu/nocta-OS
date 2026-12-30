// Notizbuch, Seiten und was darauf liegt. Maße in Millimetern, Ursprung oben links auf der Seite.
//
// Auf der Platte ist ein Notizbuch ein Ordner „Name.nocta-notiz“:
//   notizbuch.json       Name, Seitenfolge, Papier je Seite
//   seiten/<id>.cbor     Striche und Bilder einer Seite
//   anhang/<hash>.<ext>  eingefügte Bilder und PDFs, unverändert
#pragma once
#include "ink.h"
#include <QColor>
#include <QImage>
#include <QJsonObject>
#include <QRectF>
#include <QSizeF>
#include <QString>
#include <QTransform>
#include <memory>
#include <mutex>

struct TextStyle {
    QString text, family;
    double size = 4.94;  // Schrifthöhe in mm (14 pt)
    double pitch = 0;    // Zeilenabstand in mm, 0 = nach der Schrift
    bool bold = false, italic = false;
    bool aligned = true; // sitzt auf den Linien der Seite
    bool frame = false;  // Textfeld mit Rahmen
    QRgb fill = 0;       // Haftnotiz: Farbe des Zettels
};

struct Element {
    enum Kind { Stroke, Image, Text } kind = Stroke;
    // Strich
    ink::Pen pen = ink::Gel;
    QRgb color = 0xff1c2733;
    ink::Points pts;
    // Bild oder PDF-Seite
    QString asset;
    int pdfPage = -1;
    QRectF crop{0, 0, 1, 1}; // sichtbarer Teil, 0…1
    QPointF center;
    QSizeF size;             // des sichtbaren Teils
    double angle = 0;        // Grad
    // Text: liegt wie ein Bild auf center, size, angle
    TextStyle text;
    // Würfelwurf (kind Image ohne asset): die Zeile und jeder Wurf der Reihe nach, siehe dice.h
    QString dice;
    QVector<int> rolls;

    QRectF bounds() const;
    const QPainterPath &path() const; // Umriss, einmal berechnet
    QPolygonF corners() const;
    bool note() const { return kind == Text && qAlpha(text.fill); }
    bool highlighter() const { return kind == Stroke && pen == ink::Highlighter; }

private:
    mutable std::once_flag m_once;
    mutable QPainterPath m_path;
    mutable std::once_flag m_boundsOnce;
    mutable QRectF m_bounds;
};
using ElementPtr = std::shared_ptr<const Element>;
using Elements = QVector<ElementPtr>;

ElementPtr makeStroke(ink::Pen pen, QRgb color, const ink::Points &pts);
ElementPtr makeImage(const QString &asset, int pdfPage, QPointF center, QSizeF size, double angle = 0, QRectF crop = {0, 0, 1, 1});
ElementPtr makeDice(const QString &line, const QVector<int> &rolls, QRgb color, QPointF center, QSizeF size, double angle = 0);
ElementPtr makeText(const TextStyle &text, QRgb color, QPointF center, QSizeF size, double angle = 0);
ElementPtr transformed(const Element &e, const QTransform &t);
ElementPtr recolored(const Element &e, QRgb color);

struct PageStyle {
    QString kind = "lined";  // blank lined grid dots legal college cornell script music iso vocab
    double spacing = 8;      // mm
    QRgb paper = 0xffffffff;
    bool texture = false;
    bool fabric = false;     // Struktur: Leinen statt Papierfasern
    double textureStrength = 0.5;
    bool margin = false;
    QRgb line = 0;           // 0 = passend zum Papier
    QSizeF size{210, 297};
    bool infinite = false;

    QJsonObject toJson() const;
    static PageStyle fromJson(const QJsonObject &o);
    bool dark() const;
};

struct Page {
    QString id;
    PageStyle style;
    QString bg;        // Anhang als Seitengrund
    int bgPage = -1;   // Seite darin (PDF), -1 = Bild
    Elements items;
    bool loaded = false;
    int rev = 0;       // steigt mit jeder Änderung
};
using PagePtr = std::shared_ptr<Page>;

// Unveränderliche Momentaufnahme zum Zeichnen in anderen Threads
struct PageSnap {
    PageStyle style;
    QString dir, bg;
    int bgPage = -1;
    Elements items;
};

class Notebook {
public:
    static constexpr const char *kSuffix = ".nocta-notiz";
    static std::unique_ptr<Notebook> create(const QString &dir, const PageStyle &style, QRgb cover, QString *error = nullptr);
    static std::unique_ptr<Notebook> open(const QString &dir, QString *error = nullptr);
    ~Notebook();

    QString dir;
    QRgb cover = 0xff2a9d8f;
    QVector<PagePtr> pages;
    int last = 0;
    bool horizontal = false;
    QJsonObject vocab; // Übungsstand der Vokabelkarten

    Page &page(int i); // lädt den Inhalt bei Bedarf
    PageSnap snap(int i);
    PagePtr newPage(const PageStyle &style) const;
    // Datei als Anhang übernehmen; zurück kommt der Name oder leer
    QString addAsset(const QString &file, QString *error = nullptr);
    QString addAsset(const QImage &image);
    void changed(int i);          // Seite i geändert
    void metaChanged() { m_metaDirty = true; }
    void save();                  // schreibt Geändertes im Hintergrund
    static bool flush();          // wartet darauf; false, wenn etwas nicht geschrieben wurde
    static QString lastError();
    bool dirty() const { return m_metaDirty || !m_dirty.isEmpty(); }
    void trim(const QVector<int> &around); // Seiten weit weg von allen diesen aus dem Speicher werfen

    static QByteArray encode(const Elements &items);
    static bool decode(const QByteArray &data, Elements *out);

private:
    QVector<PagePtr> m_dirty;
    bool m_metaDirty = false;
};
