// Die Schaltstelle: hält den Zustand, alle Aktionen mit „Rückgängig“, Dateien, Sicherung und die geplante Bewegung.
#pragma once
#include "model.h"
#include "xcf.h"
#include <QAbstractListModel>
#include <QElapsedTimer>
#include <QPointF>
#include <QRectF>
#include <QTimer>
#include <QUrl>
#include <QVariant>

// Liste mit festen Kennungen: Nur Geändertes wird gemeldet, damit Animationen in den Delegates weiterlaufen
class Rows : public QAbstractListModel {
    Q_OBJECT
    Q_PROPERTY(int count READ count NOTIFY countChanged)
public:
    using QAbstractListModel::QAbstractListModel;
    int rowCount(const QModelIndex & = {}) const override { return int(m_rows.size()); }
    QVariant data(const QModelIndex &i, int) const override { return m_rows.value(i.row()); }
    QHash<int, QByteArray> roleNames() const override { return {{Qt::UserRole, "row"}}; }
    int count() const { return int(m_rows.size()); }
    Q_INVOKABLE QVariantMap at(int i) const { return m_rows.value(i).toMap(); }
    void set(const QVariantList &rows);
signals:
    void countChanged();

private:
    QVariantList m_rows;
};

class Board : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString cur READ cur WRITE setCur NOTIFY curChanged)    // Map, die der DM sieht
    Q_PROPERTY(QString live READ live WRITE setLive NOTIFY liveChanged) // Map auf dem Fernseher
    Q_PROPERTY(Rows *maps READ maps CONSTANT)
    Q_PROPERTY(Rows *layers READ layers CONSTANT)
    Q_PROPERTY(Rows *inventory READ inventory CONSTANT) // Ordner mit ihren Tokens
    Q_PROPERTY(Rows *groups READ groups CONSTANT)
    Q_PROPERTY(QVariantMap map READ map NOTIFY changed)
    Q_PROPERTY(QVariantMap combat READ combat NOTIFY changed)
    Q_PROPERTY(QVariantList statuses READ statuses NOTIFY changed)
    Q_PROPERTY(QString curtainImg READ curtainImg NOTIFY changed)
    Q_PROPERTY(QStringList sel READ sel WRITE setSel NOTIFY selChanged)
    Q_PROPERTY(QStringList inv READ inv WRITE setInv NOTIFY selChanged)
    Q_PROPERTY(QVariantMap focus READ focus NOTIFY focusChanged) // was der Bereich rechts unten zeigt
    Q_PROPERTY(QString layer READ layer WRITE setLayer NOTIFY changed)
    Q_PROPERTY(QVariantMap plan READ plan NOTIFY planChanged)
    Q_PROPERTY(bool canUndo READ canUndo NOTIFY changed)
    Q_PROPERTY(bool canRedo READ canRedo NOTIFY changed)
    Q_PROPERTY(bool dirty READ dirty NOTIFY changed)
    Q_PROPERTY(QString file READ file NOTIFY changed)
public:
    explicit Board(QObject *parent = nullptr);
    ~Board() override;
    const State &state() const { return m_s; }

    QString cur() const { return m_cur; }
    void setCur(const QString &id);
    QString live() const { return m_live; }
    void setLive(const QString &id);
    Rows *maps() { return &m_maps; }
    Rows *layers() { return &m_layers; }
    Rows *inventory() { return &m_inventory; }
    Rows *groups() { return &m_groups; }
    QVariantMap map() const;
    QVariantMap combat() const;
    QVariantList statuses() const;
    QString curtainImg() const { return m_s.curtain; }
    QStringList sel() const { return m_sel; }
    void setSel(const QStringList &l);
    QStringList inv() const { return m_inv; }
    void setInv(const QStringList &l);
    QVariantMap focus() const { return m_focus; }
    QString layer() const { return m_layer; }
    void setLayer(const QString &id) { if (id != m_layer) { m_layer = id; refresh(); } }
    QVariantMap plan() const;
    bool canUndo() const { return !m_undo.isEmpty(); }
    bool canRedo() const { return !m_redo.isEmpty(); }
    bool dirty() const { return m_dirty; }
    QString file() const { return m_file; }

    Q_INVOKABLE void undo();
    Q_INVOKABLE void redo();

    // ---- Dateien ----
    Q_INVOKABLE void restore(); // letzter Stand beim Start
    Q_INVOKABLE void newFile();
    Q_INVOKABLE bool open(const QString &path);
    Q_INVOKABLE bool save(const QString &path);
    Q_INVOKABLE void pick(const QString &tag, const QString &title, const QStringList &globs, bool multiple);
    Q_INVOKABLE void place(const QString &name, const QString &ext);
    Q_INVOKABLE QString local(const QUrl &u) const { return u.toLocalFile(); }
    Q_INVOKABLE QString assetUrl(const QString &id) const;
    Q_INVOKABLE QVariant ui(const QString &key) const { return m_ui.value(key); } // Kamera und Ansicht, ohne Rückgängig
    Q_INVOKABLE void setUi(const QString &key, const QVariant &v) { m_ui[key] = v; m_auto.start(); }
    Q_INVOKABLE QVariant calc(const QString &text) const; // „8+5“, „2d6+3“; ungültig: undefined
    void autosave();

    // ---- Maps, Raster, Ebenen ----
    Q_INVOKABLE QString addMap(const QString &path);
    Q_INVOKABLE QString addBlank(int cols, int rows);
    Q_INVOKABLE void renameMap(const QString &id, const QString &name);
    Q_INVOKABLE void removeMap(const QString &id);
    Q_INVOKABLE void setGrid(const QString &key, const QVariant &v);
    Q_INVOKABLE void measureGrid(double x, double y, double w, double h, int cols); // Kasten über `cols` Kästchen
    Q_INVOKABLE void setWallsParty(bool on);
    Q_INVOKABLE void addLayer(const QString &kind);
    Q_INVOKABLE void setLayerProp(const QString &id, const QString &key, const QVariant &v);
    Q_INVOKABLE void moveLayer(const QString &id, int by);
    Q_INVOKABLE void removeLayer(const QString &id);

    // ---- Nebel ----
    Q_INVOKABLE QString fogLayer() const; // die gewählte oder die oberste Nebel-Ebene
    Q_INVOKABLE void fogAim(double x, double y); // Radierer: die Nebelebene nehmen, die hier wirklich liegt
    Q_INVOKABLE bool fogStart();
    Q_INVOKABLE void fogStroke(double x0, double y0, double x1, double y1, double size, bool square, bool hide);
    Q_INVOKABLE void fogShape(const QVariantList &points, bool hide);
    Q_INVOKABLE void fogEnd();
    Q_INVOKABLE void fogFill(const QString &layer, bool hide);

    // ---- Wände, Türen, Räume ----
    Q_INVOKABLE QPointF wallSnap(double x, double y, double tol, bool free) const;
    Q_INVOKABLE QPointF wallEnd(double x0, double y0, double x, double y, double tol, bool free) const; // gerade zur Achse
    Q_INVOKABLE void addWall(double x0, double y0, double x1, double y1);
    Q_INVOKABLE void addRoom(double x0, double y0, double x1, double y1);
    Q_INVOKABLE QVariantMap doorAt(double x0, double y0, double x1, double y1, double tol, bool free) const; // Vorschau {wall, a, b, x1…}
    Q_INVOKABLE void addDoor(const QVariantMap &d);
    Q_INVOKABLE void dragDoor(const QString &id, int end, double x, double y, bool free);
    Q_INVOKABLE void toggleDoor(const QString &id);
    Q_INVOKABLE void dragWalls(double dx, double dy, bool free);
    Q_INVOKABLE bool roomClosed() const;
    Q_INVOKABLE void addRoomFog(const QString &name);
    Q_INVOKABLE void lightNow(); // Licht von Hand neu rechnen
    Q_INVOKABLE QVariantList sight(const QString &piece) const;

    // ---- Auf der Map ----
    Q_INVOKABLE QString at(double x, double y, double tol) const; // Kennung des obersten Dings
    Q_INVOKABLE QString kindOf(const QString &id) const; // piece, aoe, wall, door, pin
    Q_INVOKABLE void selectIn(double x, double y, double w, double h, bool add);
    Q_INVOKABLE void toggleSel(const QString &id);
    Q_INVOKABLE void removeSel();
    Q_INVOKABLE void setHidden(const QStringList &ids, bool hidden);
    Q_INVOKABLE void toLayer(const QStringList &ids, const QString &layer);
    Q_INVOKABLE QPointF snapHalf(double x, double y) const;
    Q_INVOKABLE QString addAoe(const QVariantMap &a);
    Q_INVOKABLE void setAoe(const QString &key, const QVariant &v);
    Q_INVOKABLE void addPin(double x, double y);
    Q_INVOKABLE void setPin(const QString &id, const QString &key, const QString &v);

    // ---- Bewegung ----
    Q_INVOKABLE void planStep(int dx, int dy);
    Q_INVOKABLE bool planStart(const QString &lead, double x, double y, bool free);
    Q_INVOKABLE void planTo(double x, double y);
    Q_INVOKABLE void planDrop(); // losgelassen: freie Züge gelten sofort
    Q_INVOKABLE void planBack();
    Q_INVOKABLE void planCancel();
    Q_INVOKABLE void planCommit();
    Q_INVOKABLE bool onGhost(double x, double y);

    // ---- Inventar ----
    Q_INVOKABLE void addTokens(const QStringList &paths, const QString &folder);
    Q_INVOKABLE void dropOnMap(const QStringList &tokens, double x, double y);
    Q_INVOKABLE void folderToMap(const QString &folder, double x, double y);
    Q_INVOKABLE void groupToMap(const QString &group, double x, double y);
    Q_INVOKABLE void offMap(const QStringList &tokens);
    Q_INVOKABLE void hideTokens(const QStringList &tokens, bool hidden);
    Q_INVOKABLE QStringList folderTokens(const QString &folder) const;
    Q_INVOKABLE QString addFolder(const QString &name);
    Q_INVOKABLE void setFolder(const QString &id, const QString &key, const QVariant &v);
    Q_INVOKABLE void removeFolder(const QString &id);
    Q_INVOKABLE void toFolder(const QStringList &tokens, const QString &folder);
    Q_INVOKABLE void setToken(const QStringList &ids, const QString &key, const QVariant &v);
    Q_INVOKABLE void copyToken(const QString &id, int count);
    Q_INVOKABLE void removeTokens(const QStringList &ids);
    Q_INVOKABLE QString addGroup(const QString &name, const QString &color);
    Q_INVOKABLE void setGroup(const QString &id, const QString &key, const QString &v);
    Q_INVOKABLE void toggleMember(const QString &group, const QString &token);
    Q_INVOKABLE void removeGroup(const QString &id);

    // ---- HP, Status, Kampf ----
    Q_INVOKABLE void damage(const QStringList &tokens, int n); // negativ heilt
    Q_INVOKABLE void addTemp(const QStringList &tokens, int n);
    Q_INVOKABLE int longRest();
    Q_INVOKABLE void setStatus(const QStringList &tokens, const QString &name, const QString &color, int rounds, bool on);
    Q_INVOKABLE void forgetOwn(const QString &name);
    Q_INVOKABLE void setInit(const QStringList &tokens, double v);
    Q_INVOKABLE void rollInit(const QStringList &tokens);
    Q_INVOKABLE void dropInit(const QString &token);
    Q_INVOKABLE void nextTurn();
    Q_INVOKABLE void endCombat();
    Q_INVOKABLE void setCurtain(const QString &path);

    // ---- GIMP ----
    Q_INVOKABLE void xcfOpen(const QString &path);
    Q_INVOKABLE void xcfClose() { m_xcf = {}; m_parts.clear(); }
    Q_INVOKABLE void xcfImport(const QVariantMap &choice);
    QImage xcfThumb(int i) const;

    // Für die Ansichten
    QVariantMap mapInfo(const Map &m) const;
    QVariantMap tokenRow(const Token &t) const;
    bool fogged(const Map &m, const QPointF &p) const;
    QSizeF pieceSize(const Map &m, const Token &t) const;

signals:
    void changed();
    void curChanged();
    void liveChanged();
    void selChanged();
    void focusChanged();
    void planChanged();
    void fogPainted(const QString &layer, const QRect &rect);
    void moved(const QString &piece, const QVariantList &route);
    void hit(const QString &token, int n); // für die aufsteigende Zahl
    void picked(const QString &tag, const QStringList &paths);
    void placed(const QString &path);
    void message(const QString &text);
    void xcfReady(const QVariantMap &info);

private:
    void push(const QString &key = {});
    void touch();   // nach jeder Änderung
    void refresh(); // nur neu darstellen
    void rebuildFocus();
    Map *cm() { return m_s.map(m_cur); }
    const Map *cm() const { return m_s.map(m_cur); }
    QString addMapAsset(const QString &asset, const QString &name);
    QString targetLayer(const Map &m, const Token &t) const;
    QPointF freeSpot(const Map &m, const Token &t, const QPointF &near) const;
    QPointF snapPiece(const Map &m, const Token &t, const QPointF &p) const;
    QString putPiece(Map *m, const QString &token, const QPointF &p, bool exact);
    QString copyOf(const QString &token);
    void light(Map *m, const QStringList &pieces = {}, const QList<QPointF> &along = {});
    void wallsEdited(Map *m);
    void spend(Token *t, int n);
    void tick(Token *t);
    void reset(const State &s, const QString &file);

    State m_s;
    QList<State> m_undo, m_redo;
    QString m_key;
    QElapsedTimer m_keyTime;
    QString m_cur, m_live, m_layer, m_file;
    QStringList m_sel, m_inv;
    QVariantMap m_focus, m_ui;
    Rows m_maps, m_layers, m_inventory, m_groups;
    bool m_dirty = false, m_placing = false;
    QTimer m_auto;
    struct Plan {
        QStringList ids;
        QString lead;
        QPointF grab, from;
        QList<QPointF> cells;
        double unit = 0;
        bool free = false;
    } m_plan;
    Xcf m_xcf;
    QList<QList<QRect>> m_parts;
};

// Eine Map, wie DM oder Party sie sehen. Was die Party nicht sehen darf, steht gar nicht erst in der Liste
class MapScene : public QObject {
    Q_OBJECT
    Q_PROPERTY(Board *board READ board WRITE setBoard NOTIFY ready)
    Q_PROPERTY(QString mapId READ mapId WRITE setMapId NOTIFY ready)
    Q_PROPERTY(bool party MEMBER m_party NOTIFY ready)
    Q_PROPERTY(QVariantMap info READ info NOTIFY changed)
    Q_PROPERTY(Rows *pieces READ pieces CONSTANT)
    Q_PROPERTY(Rows *aoes READ aoes CONSTANT)
    Q_PROPERTY(Rows *fogs READ fogs CONSTANT)
    Q_PROPERTY(Rows *walls READ walls CONSTANT)
    Q_PROPERTY(Rows *pins READ pins CONSTANT)
    Q_PROPERTY(QVariantList legend READ legend NOTIFY changed)
public:
    explicit MapScene(QObject *parent = nullptr);
    Board *board() const { return m_board; }
    void setBoard(Board *b);
    QString mapId() const { return m_id; }
    void setMapId(const QString &id) { if (id != m_id) { m_id = id; emit ready(); } }
    QVariantMap info() const { return m_info; }
    QVariantList legend() const { return m_legend; }
    Rows *pieces() { return &m_pieces; }
    Rows *aoes() { return &m_aoes; }
    Rows *fogs() { return &m_fogs; }
    Rows *walls() { return &m_walls; }
    Rows *pins() { return &m_pins; }
signals:
    void ready();
    void changed();

private:
    void rebuild();
    Board *m_board = nullptr;
    QString m_id;
    bool m_party = false;
    QVariantMap m_info;
    QVariantList m_legend;
    Rows m_pieces, m_aoes, m_fogs, m_walls, m_pins;
};
