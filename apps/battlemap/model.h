// Zustand einer Battlemap-Datei. Alles teilt sich beim Kopieren den Speicher, deshalb ist „Rückgängig“ einfach eine Kopie.
#pragma once
#include <QImage>
#include <QJsonObject>
#include <QList>
#include <QPolygonF>
#include <QString>
#include <QStringList>

struct Status {
    QString name, color;
    int rounds = 0; // 0: bis man ihn wegnimmt
    bool operator==(const Status &) const = default;
};

// Ein Eintrag im Inventar. HP, Status und Bewegung hängen hier, nicht an der Figur auf der Map: überall derselbe Stand
struct Token {
    QString id, name, folder, img;
    double size = 1;   // längste Seite in Kästchen
    double speed = 30; // Fuß je Zug; 0: Gegenstand, lässt sich frei schieben
    int hp = 0, max = 0, temp = 0;
    bool round = false;
    double light = -1; // Fuß, die es sieht oder leuchtet; -1: 60 in einem Party-Ordner, sonst 0
    bool px = false; // aus einer GIMP-Datei: behält seine Größe auf der Map, wenn das Raster neu eingestellt wird
    QList<Status> st;
};
struct Folder { QString id, name, flag; bool open = true; }; // flag: "party", "enemy" oder leer
struct Group { QString id, name, color; QStringList members; };

struct Piece { QString id, token, layer; double x = 0, y = 0; bool hidden = false; }; // Mitte in Bildpunkten der Map
struct Aoe { QString id, layer, kind, name, color; double x = 0, y = 0, size = 20, width = 5, rot = 0; bool hidden = false; }; // Maße in Fuß

struct Layer {
    QString id, name, kind; // kind: "fog" oder "items"
    bool visible = true;
    QImage mask;       // Nebel: 255 verdeckt, 0 offen (Grayscale8)
    QByteArray packed; // nur in alten Ständen: gepackte Maske
    QSize packedSize;
    bool light = false;  // Nebel: Figuren mit Licht decken ihn auf („adaptive FOW“)
    QPolygonF room;      // Umriss des Raums; leer: ganze Map
    QStringList walls;   // Wände, aus denen der Raum entstand
};
struct Grid {
    double cell = 70, ox = 0, oy = 0, ft = 5, alpha = 0.35;
    QString color = "#000000";
    bool on = true, party = true, snap = true, alt = false; // alt: Diagonalen zählen 5-10-5
};
struct Wall { QString id; double x1 = 0, y1 = 0, x2 = 0, y2 = 0; };
struct Door { QString id, wall; double a = 0, b = 0; bool open = false; }; // Anteil entlang der Wand, 0 bis 1
struct Pin { QString id, title, text; double x = 0, y = 0; }; // geheime Notiz, nur für den DM
struct Map {
    QString id, name, img;
    int w = 0, h = 0;
    Grid grid;
    QList<Layer> layers; // oberste zuerst
    QList<Piece> pieces; // letzte liegt oben
    QList<Aoe> aoes;
    QList<Wall> walls;
    QList<Door> doors;
    QList<Pin> pins;
    bool wallsParty = false; // Party sieht die Wände als Linien
    double fogScale() const { return qMin(1.0, 2048.0 / qMax(1, qMax(w, h))); }
    Layer *layer(const QString &id);
    const Layer *layer(const QString &id) const { return const_cast<Map *>(this)->layer(id); }
};
struct Fighter { QString token; double init = 0; };
struct Combat { QList<Fighter> order; int at = 0, round = 0; }; // round 0: noch nicht gestartet
struct State {
    QList<Map> maps;
    QList<Token> tokens;
    QList<Folder> folders;
    QList<Group> groups;
    Combat combat;
    QString curtain; // Bild statt Schwarz, wenn der Fernseher verdeckt ist
    QList<Status> own; // selbst angelegte Status
    Map *map(const QString &id);
    const Map *map(const QString &id) const { return const_cast<State *>(this)->map(id); }
    Token *token(const QString &id);
    const Token *token(const QString &id) const { return const_cast<State *>(this)->token(id); }
    Folder *folder(const QString &id);
    const Folder *folder(const QString &id) const { return const_cast<State *>(this)->folder(id); }
    Group *group(const QString &id);
    QString flag(const Token &t) const { const Folder *f = folder(t.folder); return f ? f->flag : QString(); }
    QStringList assets() const; // alle benutzten Bilder
};

QString newId();
QImage freshMask(const Map &m, int value);
QImage roomMask(const Map &m, const QPolygonF &room); // verdeckt im Umriss, offen draußen; ohne Umriss alles verdeckt
double lightOf(const State &s, const Token &t);
QJsonObject toJson(const State &s);
bool fromJson(const QJsonObject &o, State *s);
// Masken, die sich gegenüber `now` geändert haben, im alten Stand packen; unpack holt sie zurück
void packFogs(State *old, const State &now);
void unpackFogs(State *s);
