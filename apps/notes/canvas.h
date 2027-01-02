// Schreibfläche: Ansicht, Eingabe von Stift, Finger und Maus, Werkzeuge, Rückgängig.
//
// Zeichnen: Seiten liegen als Kacheln in der aktuellen Vergrößerung vor (Threads rechnen sie), beim
// Zoomen werden die alten gestreckt, bis neue da sind. Der laufende Strich liegt in einer eigenen
// Ebene aus kleinen Kacheln darüber; je Bild wird nur neu gemalt, was sich geändert hat.
//
// Handballen: siehe palm.h. Der Stift geht immer vor, Finger schreiben nur auf Wunsch.
#pragma once
#include "model.h"
#include "palm.h"
#include "render.h"
#include "scratch.h"
#include "shape.h"
#include <QBasicTimer>
#include <QElapsedTimer>
#include <QLockFile>
#include <QPointer>
#include <QQuickItem>
#include <QThreadPool>
#include <QTimer>
#include <atomic>
#include <functional>

class NoteCanvas : public QQuickItem {
    Q_OBJECT
    // Werkzeug: pen, eraser, lasso, image, laser, hand, text, note
    Q_PROPERTY(QString tool MEMBER m_tool WRITE setTool NOTIFY toolChanged)
    Q_PROPERTY(QString penKind MEMBER m_penKind NOTIFY toolChanged)
    Q_PROPERTY(QColor penColor MEMBER m_penColor NOTIFY toolChanged)
    Q_PROPERTY(double penWidth MEMBER m_penWidth NOTIFY toolChanged)
    Q_PROPERTY(double stabilize MEMBER m_stabilize NOTIFY toolChanged)
    Q_PROPERTY(double pressureGain MEMBER m_pressureGain NOTIFY toolChanged)
    Q_PROPERTY(bool straighten MEMBER m_straighten NOTIFY toolChanged)
    Q_PROPERTY(double eraserSize MEMBER m_eraserSize NOTIFY toolChanged)
    Q_PROPERTY(QString eraserMode MEMBER m_eraserMode NOTIFY toolChanged) // exact: nur unter dem Kreis, part: bis zur nächsten Kreuzung, whole
    Q_PROPERTY(bool eraserMarkerOnly MEMBER m_eraserMarkerOnly NOTIFY toolChanged)
    Q_PROPERTY(bool lassoRect MEMBER m_lassoRect NOTIFY toolChanged)
    Q_PROPERTY(bool laserTrail MEMBER m_laserTrail NOTIFY toolChanged)
    Q_PROPERTY(double laserSeconds MEMBER m_laserSeconds NOTIFY toolChanged)
    Q_PROPERTY(QColor laserColor MEMBER m_laserColor NOTIFY toolChanged)
    Q_PROPERTY(int palmMode READ palmMode WRITE setPalmMode NOTIFY toolChanged)
    Q_PROPERTY(bool fingerDraw MEMBER m_fingerDraw NOTIFY toolChanged)
    Q_PROPERTY(QString decimalSign MEMBER m_decimalSign NOTIFY decimalSignChanged) // zuletzt geschriebenes Komma: „,“, „.“ oder leer
    Q_PROPERTY(bool math MEMBER m_math NOTIFY toolChanged) // Rechnungen nach „=“ ausfüllen
    Q_PROPERTY(double soundVolume READ soundVolume WRITE setSoundVolume NOTIFY toolChanged)
    Q_PROPERTY(bool horizontal READ horizontal WRITE setHorizontal NOTIFY layoutChanged)
    // Das Waffenrad (oder ein anderes Feld über dem Blatt) bekommt den Stift
    Q_PROPERTY(bool penToOverlay MEMBER m_penToOverlay NOTIFY toolChanged)
    // Bedienelemente, die über der Fläche liegen: dort schreibt der Stift nicht
    Q_PROPERTY(QVariantList covers MEMBER m_covers NOTIFY coversChanged)
    // Rand, den schwebende Leisten belegen (links, oben, rechts, unten): seitlich beginnt das
    // Blatt daneben, oben und unten liegt sie darauf und es lässt sich darunter hervorziehen
    Q_PROPERTY(QRectF insets READ insets WRITE setInsets NOTIFY coversChanged)

    Q_PROPERTY(bool open READ isOpen NOTIFY notebookChanged)
    Q_PROPERTY(int pageCount READ pageCount NOTIFY pagesChanged)
    Q_PROPERTY(int currentPage READ currentPage NOTIFY currentPageChanged)
    Q_PROPERTY(bool infinite READ infinite NOTIFY pagesChanged)
    Q_PROPERTY(QString pageKind READ pageKind NOTIFY currentPageChanged)
    Q_PROPERTY(int zoomPercent READ zoomPercent NOTIFY viewChanged)
    Q_PROPERTY(double pxPerMm READ pxPerMm NOTIFY viewChanged)
    Q_PROPERTY(double scrollPosition READ scrollPosition NOTIFY viewChanged)
    Q_PROPERTY(double scrollSize READ scrollSize NOTIFY viewChanged)
    Q_PROPERTY(double endY READ endY NOTIFY viewChanged)
    Q_PROPERTY(bool canUndo READ canUndo NOTIFY historyChanged)
    Q_PROPERTY(bool canRedo READ canRedo NOTIFY historyChanged)
    Q_PROPERTY(bool canPaste READ canPaste NOTIFY historyChanged)
    Q_PROPERTY(bool erasing READ erasing NOTIFY pointerChanged)
    Q_PROPERTY(bool pointerShown READ pointerShown NOTIFY pointerChanged)
    Q_PROPERTY(QPointF pointerPos READ pointerPos NOTIFY pointerChanged)
    // Stift schwebt oder schreibt: die App zeigt selbst, wo er ist
    Q_PROPERTY(bool penShown READ penShown NOTIFY pointerChanged)
    Q_PROPERTY(bool penOver READ penOver NOTIFY pointerChanged) // Stift ist über dem Blatt: Finger daneben sind die Hand
    Q_PROPERTY(bool laserDot READ laserDot NOTIFY pointerChanged)
    Q_PROPERTY(bool busy READ busy NOTIFY pointerChanged)

    Q_PROPERTY(bool selected READ selected NOTIFY selectionChanged)
    Q_PROPERTY(bool selectedImage READ selectedImage NOTIFY selectionChanged)
    Q_PROPERTY(bool selectionGrabbed READ selectionGrabbed NOTIFY selectionChanged)
    Q_PROPERTY(bool cropping READ cropping NOTIFY selectionChanged)
    Q_PROPERTY(QRectF selectionBox READ selectionBox NOTIFY selectionChanged) // ungedreht, Bildschirm
    Q_PROPERTY(double selectionAngle READ selectionAngle NOTIFY selectionChanged)

    // Text: Vorgaben für neuen Text (family, size in pt, color, bold, italic, frame, aligned, fill)
    Q_PROPERTY(QVariantMap textStyle MEMBER m_textStyle NOTIFY toolChanged)
    Q_PROPERTY(bool editing READ editing NOTIFY editChanged)
    Q_PROPERTY(QRectF editBox READ editBox NOTIFY editChanged) // Schreibbereich, ungedreht, Bildschirm
    Q_PROPERTY(QVariantMap editStyle READ editStyle NOTIFY editChanged)
    Q_PROPERTY(QRectF draft READ draft NOTIFY pointerChanged) // Feld, das gerade aufgezogen wird
    Q_PROPERTY(bool selectedText READ selectedText NOTIFY selectionChanged)

    // 0 aus, 1 Lineal, 2 Geodreieck
    Q_PROPERTY(int ruler READ ruler WRITE setRuler NOTIFY rulerChanged)
    Q_PROPERTY(QPointF rulerPos READ rulerPos NOTIFY rulerChanged)
    Q_PROPERTY(double rulerAngle READ rulerAngle NOTIFY rulerChanged)

public:
    explicit NoteCanvas(QQuickItem *parent = nullptr);
    ~NoteCanvas() override;

    Q_INVOKABLE QString openNotebook(const QString &dir, bool startHorizontal = false); // Fehlertext oder leer
    Q_INVOKABLE void closeNotebook();
    Q_INVOKABLE void saveNow();
    Q_INVOKABLE void rest(); // die andere Fläche ist dran: Auswahl und Text abschließen
    Q_INVOKABLE void undo();
    Q_INVOKABLE void redo();

    Q_INVOKABLE void goToPage(int i, bool animate = false);
    Q_INVOKABLE void turn(int direction);
    Q_INVOKABLE void scrollToFraction(double f);
    Q_INVOKABLE bool palmAt(QPointF p) const; // wäre eine Berührung hier gerade die schreibende Hand?
    Q_INVOKABLE void zoomTo(double percent);
    Q_INVOKABLE void fitPage();

    Q_INVOKABLE QVariantMap pageStyle(int i) const;
    Q_INVOKABLE void setPageStyle(int i, const QVariantMap &style, bool all);
    Q_INVOKABLE void addPage(int after, const QVariantMap &style = {});
    Q_INVOKABLE void duplicatePage(int i);
    Q_INVOKABLE void deletePage(int i);
    Q_INVOKABLE void movePage(int from, int to);
    Q_INVOKABLE bool pageEmpty(int i) const;

    // Bild oder PDF: als Element auf die Seite, oder als eigene Seiten hinter der aktuellen
    Q_INVOKABLE QString insertFile(const QString &path, bool asPages, int pdfPage = 0);
    Q_INVOKABLE void paste();
    Q_INVOKABLE void copySelection();
    Q_INVOKABLE void cutSelection();
    Q_INVOKABLE void duplicateSelection();
    Q_INVOKABLE void deleteSelection();
    Q_INVOKABLE void recolorSelection(const QColor &c);
    Q_INVOKABLE void raiseSelection(bool front);
    Q_INVOKABLE void rotateSelection(double degrees);
    Q_INVOKABLE void clearSelection();
    Q_INVOKABLE void setCropping(bool on);

    // Tippen
    Q_INVOKABLE void typeText(const QString &first); // ohne Antippen: nächste freie Zeile
    Q_INVOKABLE void editSelection();
    Q_INVOKABLE void setEditText(const QString &t);
    Q_INVOKABLE void styleText(const QVariantMap &s); // bearbeiteter oder ausgewählter Text
    Q_INVOKABLE void finishEdit(bool thenSelect = false);
    Q_INVOKABLE void formatDocument(QObject *quickTextDocument);
    Q_INVOKABLE void reveal(const QRectF &screen); // Schreibmarke im Blick behalten

    // Rechnen (math.cpp). mathCard meldet eine gehaltene Rechnung; mathWrite schreibt das Ergebnis dazu oder ersetzt sie
    Q_INVOKABLE QVariantMap mathPreview(const QString &line) const; // {ok, error, text}
    Q_INVOKABLE void mathWrite(const QString &line, bool replace);
    bool commaFor(const QString &line) const; // Ergebnis mit Komma? Wie in der Zeile, sonst wie zuletzt, sonst wie das System
    Q_INVOKABLE void mathCorrect(); // falsch gelesen: Ergebnis zurück, Karte auf

    // Vokabelseiten: alle ausgefüllten Zeilen als Karten {id, page, front, back} (Rechtecke in mm)
    Q_INVOKABLE QVariantList vocabCards();
    Q_INVOKABLE QVariantMap vocabState() const;
    Q_INVOKABLE void setVocabState(const QVariantMap &s);

    bool isOpen() const { return bool(m_book); }
    int pageCount() const { return m_book ? int(m_book->pages.size()) : 0; }
    int currentPage() const { return m_current; }
    bool infinite() const { return m_book && m_book->pages.size() == 1 && m_book->pages[0]->style.infinite; }
    QString pageKind() const { return m_book ? m_book->pages[m_current]->style.kind : QString(); }
    int zoomPercent() const { return qRound(m_zoom / kHundred * 100); }
    double pxPerMm() const { return m_zoom; }
    double scrollPosition() const;
    double scrollSize() const;
    double endY() const;
    QRectF insets() const { return {m_left, m_top, m_right, m_bottom}; }
    void setInsets(const QRectF &r);
    // Verkleinertes Bild dessen, was in `area` (eigene Koordinaten) zu sehen ist; neben dem Blatt durchsichtig
    QImage backdrop(const QRectF &area, double scale) const;
    // Sichtbare Farbe an dieser Stelle (Tinte, Papier, Bild, Zettel), leer neben dem Blatt
    Q_INVOKABLE QString colorAt(QPointF p) const;
    bool canUndo() const { return m_open && !m_open->undo.isEmpty(); }
    bool canRedo() const { return m_open && !m_open->redo.isEmpty(); }
    bool canPaste() const;
    bool erasing() const;
    bool pointerShown() const { return m_pointerShown; }
    QPointF pointerPos() const { return m_pointer; }
    bool penOver() const { return m_palm.near && !m_elsewhere; }
    bool penShown() const { return m_pointerShown && m_palm.near; }
    bool laserDot() const { return m_down && m_action == Action::Laser && !m_laserTrail; }
    bool busy() const { return m_down; }
    bool selected() const { return !m_sel.isEmpty(); }
    bool selectedImage() const { return m_sel.size() == 1 && m_sel[0]->kind == Element::Image; }
    bool selectionGrabbed() const { return m_action == Action::Transform && m_down; }
    bool cropping() const { return m_cropping; }
    QRectF selectionBox() const;
    double selectionAngle() const;
    bool selectedText() const;
    bool editing() const { return bool(m_edit); }
    QRectF editBox() const;
    QVariantMap editStyle() const;
    QRectF draft() const;
    int ruler() const { return m_ruler; }
    QPointF rulerPos() const { return m_rulerPos; }
    double rulerAngle() const { return m_rulerAngle; }
    bool horizontal() const { return m_horizontal; }
    double soundVolume() const { return m_sound; }
    int palmMode() const { return m_palm.mode; }

    void setTool(const QString &t);
    void setHorizontal(bool on);
    void setRuler(int r);
    void setSoundVolume(double v);
    void setPalmMode(int m) { m_palm.mode = m; emit toolChanged(); }

    Notebook *book() const { return m_book; }
    QThreadPool *pool() { return &m_pool; }

signals:
    void toolChanged();
    void coversChanged();
    void painted(); // Kacheln haben neuen Inhalt
    void layoutChanged();
    void notebookChanged();
    void pagesChanged();
    void currentPageChanged();
    void pageEdited(int page);
    void viewChanged();
    void historyChanged();
    void pointerChanged();
    void selectionChanged();
    void rulerChanged();
    void editChanged();
    void editStarted();
    void message(const QString &text);
    void mathCard(const QString &line, const QRectF &box);
    void decimalSignChanged();
    void mathDone(const QString &text, const QRectF &box);
    void mathOffer(const QString &line, const QString &text, const QRectF &box); // Gleichung gelöst, noch nicht hingeschrieben
    // obere Stifttaste
    void penButton(bool down, QPointF pos);
    void overlayPen(int phase, QPointF pos); // 0 schwebt, 1 aufgesetzt, 2 bewegt, 3 abgehoben

protected:
    QSGNode *updatePaintNode(QSGNode *old, UpdatePaintNodeData *) override;
    void updatePolish() override;
    void geometryChange(const QRectF &n, const QRectF &o) override;
    void itemChange(ItemChange c, const ItemChangeData &d) override;
    void mousePressEvent(QMouseEvent *e) override;
    void mouseMoveEvent(QMouseEvent *e) override;
    void mouseReleaseEvent(QMouseEvent *e) override;
    void mouseUngrabEvent() override;
    void hoverMoveEvent(QHoverEvent *e) override;
    void hoverLeaveEvent(QHoverEvent *e) override;
    void wheelEvent(QWheelEvent *e) override;
    void touchEvent(QTouchEvent *e) override;
    bool event(QEvent *e) override;
    bool eventFilter(QObject *o, QEvent *e) override;
    void timerEvent(QTimerEvent *e) override;

private:
    static constexpr double kHundred = 5.2; // Pixel je mm bei „100 %“
    static constexpr double kGap = 5;       // mm zwischen zwei Seiten
    enum class Action { None, Ink, Erase, Lasso, Laser, Pan, Transform, Ruler, Field };
    enum class Handle { None, Move, TopLeft, TopRight, BottomRight, BottomLeft, Rotate, Top, Right, Bottom, Left };

    // --- Ansicht
    QPointF pageOrigin(int i) const;
    QRectF pageRect(int i) const;
    int pageAt(double docY) const;
    int pageUnder(QPointF screen) const;
    QPair<int, int> nearPages() const;        // dazu die Nachbarn, deren Zettel hereinragen können
    Elements overhang(int page) const;        // was über den Rand dieser Seite ragt
    int overAt(QPointF screen) const;         // Seite, zu der etwas Überstehendes an dieser Stelle gehört, sonst -1
    QPointF toDoc(QPointF s) const { return m_off + s / m_zoom; }
    QPointF toScreen(QPointF d) const { return (d - m_off) * m_zoom; }
    QPointF toPage(int i, QPointF s) const { return toDoc(s) - pageOrigin(i); }
    QPair<int, int> visiblePages() const;
    void layoutPages();
    void clampView();
    double startY(int page) const;
    QPair<double, double> restX() const;      // wie weit die Seite seitlich ohne Nachdruck geht
    void newPan() { m_pull = 0; m_home = false; }
    void panBy(QPointF px, bool sideways);    // `sideways`: gewollt zur Seite, darf über den Rand hinaus
    void viewMoved();
    void zoomAt(QPointF screen, double factor);
    double fitZoom() const;
    double fitPageZoom() const;
    double freeWidth() const { return width() - m_left - m_right; }
    double freeHeight() const { return height() - m_top - m_bottom; }
    void settle();
    double dpr() const;
    void fling(QPointF velocity);

    // --- Kacheln
    struct Key {
        const Page *page;
        int x, y;
        bool over = false; // durchsichtig: was über den Seitenrand ragt
        bool operator==(const Key &o) const { return page == o.page && x == o.x && y == o.y && over == o.over; }
        friend size_t qHash(const Key &k, size_t seed = 0) { return qHashMulti(seed, quintptr(k.page), k.x, k.y, k.over); }
    };
    struct Tile {
        QImage img;
        int imgRev = 0;   // neue Textur nötig
        int epoch = 1;    // Stand des Inhalts
        int have = 0;     // Stand von img
        int least = 0;    // ältere Ergebnisse verwerfen
        bool pending = false;
    };
    using Tiles = QHash<Key, Tile>;
    QRect tilePixels(const Page &p, const Key &k, double scale) const;
    void requestTiles();
    bool zooming() const; // Maßstab ändert sich gerade, scharfe Kacheln kommen erst danach
    void requestWhole();
    void invalidate(int page, const QRectF &rect); // auf allen Flächen, die das Notizbuch zeigen
    void appended(int page, const ElementPtr &e);
    void repaint(int page, const QRectF &rect);    // nur auf dieser
    void stamp(int page, const ElementPtr &e);
    void tileDone(const Key &k, int gen, int epoch, const QImage &img);

    // --- laufender Strich, Lasso, Laser
    struct LiveTile { QImage img; int rev = 0; bool dirty = true; };
    void liveDirty(const QRectF &screen);
    void liveClear();
    void paintLive();
    QRectF inkDirtyRect(int page, const ink::Points &pts, int from) const;
    void inkDirty(int from);      // m_shown neu malen, auch auf der anderen Fläche
    const NoteCanvas *inking() const; // wer hier gerade schreibt: diese Fläche oder die andere
    void quietOthers();

    // --- Werkzeuge
    void pointerDown(QPointF p, double pressure, qint64 ms, bool eraser, bool direct);
    void pointerMove(QPointF p, double pressure, qint64 ms);
    void pointerUp(qint64 ms, bool cancel = false);
    void startAction(Action a, QPointF p, double pressure, qint64 ms);
    void holdReached();
    bool anchorNear(QPointF mm, double px, QPointF *out) const;
    void eraseAt(QPointF from, QPointF to);
    void finishLasso();
    QPointF snapToRuler(QPointF screen, bool start);
    bool rulerContains(QPointF screen) const;
    QVector<QLineF> rulerEdges() const;
    void showPointer(QPointF p, bool shown);
    void pointerShape();
    void penLeft();
    bool coveredAt(QPointF p) const;
    bool tapAt(QPointF p);

    // --- Auswahl
    Handle handleAt(QPointF screen, double radius) const;
    void select(int page, const Elements &e);
    void beginTransform(QPointF p, Handle h);
    void updateTransform(QPointF p);
    void endTransform();
    void renderFloat();
    ElementPtr cropPreview() const;

    // --- Text
    ElementPtr textAt(int page, QPointF mm) const;
    Elements withInk(int page, const ElementPtr &note) const; // Zettel samt Tinte darauf
    TextStyle newText(bool note) const;
    void placeText(int page, QRectF box, bool drawn, const QString &first = {});
    void startEdit(int page, const ElementPtr &e, bool fresh);
    void replaceEdit(const ElementPtr &now, bool repaint);
    bool textTap(QPointF p);
    void finishField();
    ElementPtr styled(const Element &e, const QVariantMap &s, const PageStyle &page) const;

    // --- Verlauf
    struct Change { PagePtr page; Elements before, after; };
    struct Command {
        QVector<Change> changes;
        QVector<PagePtr> pagesBefore, pagesAfter;
        QVector<std::pair<PagePtr, std::pair<PageStyle, PageStyle>>> styles;
        int currentBefore = 0, currentAfter = 0;
    };
    void push(Command c, bool apply = true);

    // --- Rechnen
    struct MathLine {
        PagePtr page;
        Elements used;      // was zur Rechnung gehört
        QString text;       // ohne < > und das = am Ende
        QRectF box;         // der Ziffern, mm
        double H = 0;       // Zeichenhöhe
        bool replace = false, closed = false; // <…=> / endet mit =
        const Element *model = nullptr; // ein Strich, dessen Stift das Ergebnis bekommt
    };
    // `closing`: dieser Strich ist (vielleicht) das > von <…=>
    bool readMath(int page, const QRectF &sign, bool held, MathLine *out, const Element *closing = nullptr) const;
    void tryMath();                  // kurz nach dem letzten Strich
    void trySolve();                 // steht dort eine Gleichung mit x: Lösung anbieten
    QRectF signNear(int page, QPointF q, double near) const; // ein = um diese Stelle
    bool holdMath(QPointF p);        // auf ein = gedrückt gehalten
    void writeResult(const MathLine &m, const QString &line, bool replace);
    bool rollAgain(int page, const ElementPtr &e);
    void rollTick();
    void apply(const Command &c, bool forward);
    void setItems(const PagePtr &p, const Elements &items);
    int indexOf(const PagePtr &p) const { return int(m_book->pages.indexOf(p)); }

    // --- Umblättern
    void beginTurn(int dir, double grip);
    void finishTurn(bool complete);
    QImage pageImage(int i) const;
    void setCurrent(int i);

    // Ein Notizbuch gibt es nur einmal, auch wenn zwei Flächen es zeigen: gleicher Inhalt, gleicher Verlauf
    struct Open {
        std::unique_ptr<QLockFile> lock; // vor dem Notizbuch: fällt erst, wenn es gespeichert ist
        std::unique_ptr<Notebook> book;
        QVector<Command> undo, redo;
        QVector<NoteCanvas *> views;
    };
    static QHash<QString, std::weak_ptr<Open>> s_open;
    static QVector<NoteCanvas *> s_all;
    std::shared_ptr<Open> m_open;
    Notebook *m_book = nullptr; // = m_open->book
    QThreadPool m_pool;
    std::atomic<int> m_gen{0};
    QVector<double> m_tops; // Oberkante jeder Seite, mm
    double m_docHeight = 0, m_docWidth = 0;
    bool m_horizontal = false, m_fresh = true;
    double m_zoom = kHundred;
    QPointF m_off;
    int m_current = 0;

    Tiles m_tiles, m_oldTiles;
    int m_overSerial = 1;     // jede neue Kachel über dem Rand beginnt mit einem neuen Stand
    QHash<const Page *, Tile> m_whole; // jede sichtbare Seite ganz und grob: liegt beim Zoomen darunter, wo Kacheln fehlen
    int m_wholeGen = 0;
    double m_scale = 0, m_oldScale = 0; // Gerätepixel je mm
    int m_running = 0;
    QHash<QPoint, LiveTile> m_live;
    bool m_liveHasInk = false;

    // Eigenschaften
    QString m_tool = "pen", m_penKind = "gel";
    QColor m_penColor{0x1c, 0x27, 0x33}, m_laserColor{255, 70, 60};
    double m_penWidth = 0.5, m_stabilize = 0.45, m_pressureGain = 1, m_eraserSize = 4, m_laserSeconds = 1.5, m_sound = 0;
    bool m_straighten = true, m_eraserMarkerOnly = false, m_lassoRect = false, m_laserTrail = true;
    bool m_math = true;
    QString m_decimalSign;
    QTimer m_mathWait, m_solveWait, m_rollTimer;
    MathLine m_mathLine;
    struct { PagePtr page; Elements before; ElementPtr now; int ticks = 0; } m_roll;
    bool m_fingerDraw = false, m_penToOverlay = false;
    QVariantList m_covers;
    double m_left = 0, m_top = 0, m_right = 0, m_bottom = 0;

    // Eingabe
    Palm m_palm;
    QElapsedTimer m_clock;
    Action m_action = Action::None;
    bool m_down = false, m_direct = false, m_pen = false, m_eraserTip = false, m_eraserStroke = false, m_straight = false;
    bool m_elsewhere = false; // der Stift drückt gerade etwas neben dem Blatt
    bool m_waiting = false; // gedrückt in der Auswahl: erst halten, dann greifen
    double m_waitPressure = 0;
    int m_strokePage = 0;
    QPointF m_downPos, m_lastPos, m_holdPos;
    qint64 m_downMs = 0;
    QTimer m_hold;
    ink::Modeler m_ink;
    shape::Shape m_shape;      // nach dem Halten erkannte Form
    QPointF m_shapeGrab;       // dort stand der Stift, als sie einrastete
    QVector<QPointF> m_anchors; // Enden und Ecken auf der Seite, an denen Linien einrasten
    ink::Points m_shown; // so liegt der laufende Strich gerade auf dem Schirm
    QPolygonF m_lasso;
    // Stifttaste zum Radieren: kurz gehalten bleibt der Radierer, bis der Stift nach dem Radieren abhebt
    bool m_eraserKept = false;
    QTimer m_eraserHold, m_eraserGone;
    qint64 m_eraserUp = -1000;
    QString m_eraserMode = QStringLiteral("exact");
    QHash<Page *, Elements> m_erased; // Stand vor dem Radieren
    struct Laser { ink::Points pts; qint64 end = 0; };
    QVector<Laser> m_laser;
    QBasicTimer m_frame;
    QPointF m_pointer;
    bool m_pointerShown = false;
    int m_buttons = 0;

    struct Finger { QPointF start, last; qint64 ms; bool dead; qint64 moved = -1000; QPointF rest; };
    QHash<int, Finger> m_fingers;
    enum class Touch { None, Pending, Pan, Zoom, Turn, Object, Draw, Dead } m_touch = Touch::None;
    QPointF m_touchOff, m_velocity;
    // Seitlich über den Rand geschoben: der rechte Teil des Blatts liegt dann mitten vor der Hand
    bool m_beyond = false, m_touchBeyond = false;
    bool m_sideways = false, m_home = false; // zur Seite; in dieser Geste schon zurück am Platz
    QPointF m_travel;
    quint64 m_wheelLast = 0;
    double m_pull = 0; // Zug am Rand in px, bevor er nachgibt
    double m_touchZoom = 0;
    qint64 m_touchStart = 0, m_touchLast = 0;
    bool m_late = false; // erst als Hand gegolten, dann doch gewischt
    void fingersAreHand();
    bool swipedAnyway(qint64 now, double cm);
    double m_nativeZoom = 1;

    // Auswahl
    Elements m_sel;
    int m_selPage = 0;
    QRectF m_box; // im gedrehten System um m_boxCenter
    QPointF m_boxCenter;
    double m_boxAngle = 0;
    QTransform m_move;
    Handle m_handle = Handle::None;
    bool m_floating = false, m_cropping = false;
    QRectF m_crop;
    QImage m_float;
    QRectF m_floatRect; // mm auf der Seite
    int m_floatRev = 0;
    static Elements s_clip;
    static double s_clipWidth;

    // Text
    QVariantMap m_textStyle;
    ElementPtr m_edit;
    PagePtr m_editPage;
    Elements m_editBefore;
    bool m_editFresh = false;
    ElementPtr m_resized; // Feld, dessen Rand gerade gezogen wird

    // Lineal
    int m_ruler = 0;
    QPointF m_rulerPos;
    double m_rulerAngle = 0;
    QLineF m_edge; // Kante, an der gerade gezeichnet wird
    bool m_onEdge = false;
    double m_rulerGrabAngle = 0;
    QPointF m_rulerGrab;

    // Schwung, Umblättern
    QPointF m_fling;
    qint64 m_lastTick = 0;
    struct Turning { bool active = false, settling = false; int dir = 0, to = 0; double t = 0, target = 0, grip = 0.5; QImage front, back, under; int rev = 0; } m_turning;

    QTimer m_autosave, m_settle;
    std::unique_ptr<ScratchOutput> m_out;
    Scratch m_scratch;
    QTimer m_quiet, m_still;
};

// Kleine Ansicht einer Seite oder eines Ausschnitts (Seitenübersicht, Vokabelkarten)
class PageThumb : public QQuickItem {
    Q_OBJECT
    Q_PROPERTY(NoteCanvas *canvas READ canvas WRITE setCanvas NOTIFY changed)
    Q_PROPERTY(int page READ page WRITE setPage NOTIFY changed)
    Q_PROPERTY(QRectF part READ part WRITE setPart NOTIFY changed) // mm, leer = ganze Seite
    Q_PROPERTY(double ratio READ ratio NOTIFY changed)             // Höhe/Breite
public:
    explicit PageThumb(QQuickItem *parent = nullptr);
    ~PageThumb() override;
    NoteCanvas *canvas() const { return m_canvas; }
    int page() const { return m_page; }
    QRectF part() const { return m_part; }
    double ratio() const;
    void setCanvas(NoteCanvas *c);
    void setPage(int p) { if (p != m_page) { m_page = p; refresh(); emit changed(); } }
    void setPart(const QRectF &r) { if (r != m_part) { m_part = r; refresh(); emit changed(); } }
signals:
    void changed();
protected:
    QSGNode *updatePaintNode(QSGNode *old, UpdatePaintNodeData *) override;
    void geometryChange(const QRectF &n, const QRectF &o) override;
private:
    void refresh();
    void start();
    QPointer<NoteCanvas> m_canvas;
    int m_page = -1;
    QRectF m_part;
    QImage m_img;
    bool m_new = false;
    std::shared_ptr<std::atomic<int>> m_gen = std::make_shared<std::atomic<int>>(0);
    QTimer m_wait;
};
