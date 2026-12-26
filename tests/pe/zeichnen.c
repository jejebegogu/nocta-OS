/* GDI+ jenseits der Grundformen: Abbildungen, gemerkte Zustände, Regionen und Ausschneidebereiche, Verläufe,
 * Schraffuren, Musterpinsel, Ellipsen, gestrichelte Stifte, Gelenke, Farbmatrizen, gedrehte Bilder. */
#include <windows.h>
#include <gdiplus/gdiplus.h>
#include <stdio.h>

static int fehler;
#define PRUEFE(x)                                                \
    do {                                                         \
        if (!(x)) printf("Zeile %d: %s\n", __LINE__, #x), fehler = 1; \
    } while (0)
#define N 64
#define ROT 0xFFFF0000
#define BLAU 0xFF0000FF
static DWORD px[N * N];
#define PX(x, y) px[(y) * N + (x)]
static GpGraphics *g;
static GpSolidFill *rot;

static void neu(void) { GdipGraphicsClear(g, 0); }
static void fertig(const char *name) {
    printf("%s=%s\n", name, fehler ? "FEHLER" : "ok");
    fehler = 0;
}
static int nah(DWORD a, DWORD b) {
    for (int k = 0; k < 32; k += 8)
        if (abs((int)(a >> k & 255) - (int)(b >> k & 255)) > 6) return 0;
    return 1;
}

static void abbildungen(void) {
    GpMatrix *m, *k;
    REAL e[6];
    BOOL ja = 9;
    PRUEFE(GdipCreateMatrix2(1, 0, 0, 1, 10, 20, &m) == Ok);
    PRUEFE(GdipScaleMatrix(m, 2, 3, MatrixOrderAppend) == Ok && GdipGetMatrixElements(m, e) == Ok);
    PRUEFE(e[0] == 2 && e[3] == 3 && e[4] == 20 && e[5] == 60);
    PRUEFE(GdipTranslateMatrix(m, 1, 1, MatrixOrderPrepend) == Ok && GdipGetMatrixElements(m, e) == Ok && e[4] == 22 && e[5] == 63);
    PRUEFE(GdipCloneMatrix(m, &k) == Ok && GdipInvertMatrix(k) == Ok && GdipMultiplyMatrix(k, m, MatrixOrderAppend) == Ok);
    GpPointF p = {5, 7};
    PRUEFE(GdipTransformMatrixPoints(k, &p, 1) == Ok && p.X > 4.99f && p.X < 5.01f && p.Y > 6.99f && p.Y < 7.01f);
    PRUEFE(GdipSetMatrixElements(k, 0, 0, 0, 0, 0, 0) == Ok && GdipInvertMatrix(k) == InvalidParameter);
    PRUEFE(GdipSetWorldTransform(g, k) == InvalidParameter);
    GdipDeleteMatrix(k);
    PRUEFE(GdipCreateMatrix(&k) == Ok && GdipIsMatrixIdentity(k, &ja) == Ok && ja == TRUE);

    /* Welt drehen: Das Rechteck rechts vom Ursprung steht danach darunter */
    GraphicsState alt;
    PRUEFE(GdipSaveGraphics(g, &alt) == Ok);
    PRUEFE(GdipTranslateWorldTransform(g, 32, 10, MatrixOrderPrepend) == Ok && GdipRotateWorldTransform(g, 90, MatrixOrderPrepend) == Ok);
    PRUEFE(GdipFillRectangleI(g, (GpBrush *)rot, 0, 0, 20, 4) == Ok);
    PRUEFE(PX(29, 25) == ROT && PX(33, 25) == 0 && PX(40, 11) == 0);
    GpPoint q = {10, 0};
    PRUEFE(GdipTransformPointsI(g, CoordinateSpaceDevice, CoordinateSpaceWorld, &q, 1) == Ok && q.X == 32 && q.Y == 20);
    PRUEFE(GdipRestoreGraphics(g, alt) == Ok && GdipGetWorldTransform(g, k) == Ok && GdipIsMatrixIdentity(k, &ja) == Ok && ja);
    neu();

    /* Seite in Millimetern: 10 mm sind 37,8 Pixel */
    GpUnit u;
    PRUEFE(GdipSetPageUnit(g, UnitWorld) == InvalidParameter && GdipSetPageUnit(g, UnitMillimeter) == Ok);
    PRUEFE(GdipGetPageUnit(g, &u) == Ok && u == UnitMillimeter);
    GdipFillRectangleI(g, (GpBrush *)rot, 0, 0, 10, 1);
    PRUEFE(PX(37, 1) == ROT && PX(39, 1) == 0 && PX(10, 5) == 0);
    GdipSetPageUnit(g, UnitPixel);
    neu();

    /* Container: innen beginnt alles neu, der Ausschnitt von außen bleibt */
    GraphicsContainer c;
    GdipTranslateWorldTransform(g, 10, 10, MatrixOrderPrepend);
    GdipSetClipRectI(g, 0, 0, 5, 5, CombineModeReplace);
    PRUEFE(GdipBeginContainer2(g, &c) == Ok && GdipResetClip(g) == Ok && GdipScaleWorldTransform(g, 10, 10, MatrixOrderPrepend) == Ok);
    GdipFillRectangleI(g, (GpBrush *)rot, 0, 0, 2, 2);
    PRUEFE(GdipEndContainer(g, c) == Ok && PX(10, 10) == ROT && PX(14, 14) == ROT && PX(15, 12) == 0 && PX(9, 12) == 0);
    GdipResetWorldTransform(g);
    GdipResetClip(g);
    neu();
    GdipDeleteMatrix(k);
    GdipDeleteMatrix(m);
    fertig("abbildungen");
}

static void regionen(void) {
    GpRegion *r, *s;
    GpRectF f = {0, 0, 20, 20}, b;
    BOOL ja;
    PRUEFE(GdipCreateRegionRect(&f, &r) == Ok);
    f.X = 10;
    PRUEFE(GdipCombineRegionRect(r, &f, CombineModeXor) == Ok && GdipCloneRegion(r, &s) == Ok);
    PRUEFE(GdipIsVisibleRegionRect(r, 12, 5, 4, 4, g, &ja) == Ok && !ja);
    PRUEFE(GdipIsVisibleRegionRect(r, 12, 5, 12, 4, g, &ja) == Ok && ja);
    PRUEFE(GdipSetClipRegion(g, r, CombineModeReplace) == Ok && GdipGetVisibleClipBounds(g, &b) == Ok);
    PRUEFE(b.X == 0 && b.Y == 0 && b.Width == 30 && b.Height == 20);
    GdipFillRectangleI(g, (GpBrush *)rot, 0, 0, 64, 64);
    PRUEFE(PX(5, 5) == ROT && PX(15, 5) == 0 && PX(25, 5) == ROT && PX(31, 5) == 0 && PX(5, 21) == 0);
    /* Löschen achtet auf den Ausschnitt */
    PRUEFE(GdipSetClipRect(g, 0, 0, 8, 8, CombineModeIntersect) == Ok && GdipGraphicsClear(g, BLAU) == Ok);
    PRUEFE(PX(7, 7) == BLAU && PX(9, 7) == ROT);
    PRUEFE(GdipTranslateClip(g, 40, 0) == Ok && GdipGraphicsClear(g, BLAU) == Ok && PX(47, 7) == BLAU && PX(48, 7) == 0);
    GdipResetClip(g);
    neu();

    HRGN h = CreateEllipticRgn(0, 0, 40, 40), z = NULL;
    GpRegion *e;
    PRUEFE(GdipCreateRegionHrgn(h, &e) == Ok && GdipTranslateRegion(e, 10, 0) == Ok && GdipFillRegion(g, (GpBrush *)rot, e) == Ok);
    PRUEFE(PX(30, 20) == ROT && PX(11, 1) == 0 && PX(5, 20) == 0);
    PRUEFE(GdipGetRegionHRgn(e, g, &z) == Ok && z && PtInRegion(z, 30, 20) && !PtInRegion(z, 5, 20));
    PRUEFE(GdipSetInfinite(e) == Ok && GdipGetRegionHRgn(e, g, &z) == Ok && !z);
    neu();
    PRUEFE(GdipSetClipHrgn(g, h, CombineModeReplace) == Ok);
    GdipFillRectangleI(g, (GpBrush *)rot, 0, 0, 64, 64);
    PRUEFE(PX(20, 20) == ROT && PX(1, 1) == 0 && PX(50, 20) == 0);
    GdipResetClip(g);
    neu();
    DeleteObject(h);
    GdipDeleteRegion(e);
    GdipDeleteRegion(r);
    PRUEFE(GdipDeleteRegion(r) == InvalidParameter && GdipDeleteRegion(s) == Ok);
    fertig("regionen");
}

static void pinsel(void) {
    GpPointF a = {0, 0}, b = {64, 0};
    GpLineGradient *l;
    GpBrushType t;
    PRUEFE(GdipCreateLineBrush(&a, &b, ROT, BLAU, WrapModeTile, &l) == Ok && GdipGetBrushType((GpBrush *)l, &t) == Ok);
    PRUEFE(t == BrushTypeLinearGradient && GdipFillRectangleI(g, (GpBrush *)l, 0, 0, 64, 10) == Ok);
    PRUEFE(nah(PX(0, 5), ROT) && nah(PX(32, 5), 0xFF800080) && nah(PX(63, 9), BLAU));
    ARGB farben[3] = {ROT, 0xFF00FF00, BLAU};
    REAL stellen[3] = {0, 0.25f, 1};
    PRUEFE(GdipSetLinePresetBlend(l, farben, stellen, 3) == Ok && GdipFillRectangleI(g, (GpBrush *)l, 0, 10, 64, 10) == Ok);
    PRUEFE(nah(PX(16, 15), 0xFF00FF00));
    stellen[2] = 0.5f;
    PRUEFE(GdipSetLinePresetBlend(l, farben, stellen, 3) == InvalidParameter && GdipSetLineWrapMode(l, WrapModeClamp) == InvalidParameter);
    GdipDeleteBrush((GpBrush *)l);
    /* Halb so langer Verlauf, gespiegelt fortgesetzt: am rechten Rand wieder die Anfangsfarbe */
    GpRect r = {0, 0, 32, 32};
    PRUEFE(GdipCreateLineBrushFromRectWithAngleI(&r, ROT, BLAU, 90, TRUE, WrapModeTileFlipXY, &l) == Ok);
    GdipFillRectangleI(g, (GpBrush *)l, 0, 0, 64, 64);
    PRUEFE(nah(PX(60, 0), ROT) && nah(PX(3, 32), BLAU) && nah(PX(3, 63), 0xFFF70008));
    GdipDeleteBrush((GpBrush *)l);
    neu();

    GpHatch *h;
    PRUEFE(GdipCreateHatchBrush(HatchStyleCross, ROT, BLAU, &h) == Ok && GdipFillRectangleI(g, (GpBrush *)h, 0, 0, 20, 20) == Ok);
    PRUEFE(PX(8, 3) == ROT && PX(3, 8) == ROT && PX(3, 3) == BLAU);
    GdipDeleteBrush((GpBrush *)h);
    neu();

    /* Kachel 2×1: rot, blau; gespiegelt folgt blau auf blau */
    DWORD kachel[2] = {ROT, BLAU};
    GpBitmap *k;
    GpTexture *x;
    GpMatrix *m;
    GdipCreateBitmapFromScan0(2, 1, 8, PixelFormat32bppARGB, (BYTE *)kachel, &k);
    PRUEFE(GdipCreateTexture((GpImage *)k, WrapModeTile, &x) == Ok && GdipFillRectangleI(g, (GpBrush *)x, 0, 0, 10, 10) == Ok);
    PRUEFE(PX(0, 3) == ROT && PX(1, 3) == BLAU && PX(2, 3) == ROT);
    PRUEFE(GdipSetTextureWrapMode(x, WrapModeTileFlipX) == Ok && GdipFillRectangleI(g, (GpBrush *)x, 0, 0, 10, 10) == Ok);
    PRUEFE(PX(1, 3) == BLAU && PX(2, 3) == BLAU && PX(3, 3) == ROT);
    GdipCreateMatrix2(4, 0, 0, 4, 0, 0, &m);
    PRUEFE(GdipSetTextureTransform(x, m) == Ok && GdipFillRectangleI(g, (GpBrush *)x, 0, 0, 10, 10) == Ok);
    PRUEFE(PX(3, 3) == ROT && PX(4, 3) == BLAU);
    GdipDeleteMatrix(m);
    GdipDeleteBrush((GpBrush *)x);
    GdipDisposeImage((GpImage *)k);
    neu();
    fertig("pinsel");
}

static void stifte(void) {
    GpPen *p, *q;
    ARGB c;
    REAL w;
    GpDashStyle d;
    PRUEFE(GdipCreatePen1(ROT, 4, UnitWorld, &p) == Ok && GdipSetPenDashStyle(p, DashStyleDash) == Ok);
    PRUEFE(GdipClonePen(p, &q) == Ok && GdipGetPenDashStyle(q, &d) == Ok && d == DashStyleDash && GdipGetPenWidth(q, &w) == Ok && w == 4);
    /* Strich 12, Lücke 4 */
    GdipDrawLineI(g, p, 0, 10, 60, 10);
    PRUEFE(PX(5, 10) == ROT && PX(14, 10) == 0 && PX(20, 10) == ROT && PX(30, 10) == 0);
    REAL muster[2] = {1, 2};
    PRUEFE(GdipSetPenDashArray(p, muster, 2) == Ok && GdipGetPenDashStyle(p, &d) == Ok && d == DashStyleCustom);
    GdipDrawLineI(g, p, 0, 20, 60, 20);
    PRUEFE(PX(2, 20) == ROT && PX(8, 20) == 0 && PX(14, 20) == ROT);
    neu();
    /* Gelenke: spitz füllt die äußere Ecke, abgeschnitten nicht */
    GpPointF eck[3] = {{10, 10}, {40, 10}, {40, 40}};
    GdipSetPenDashStyle(q, DashStyleSolid);
    GdipSetPenWidth(q, 10);
    PRUEFE(GdipSetPenColor(q, BLAU) == Ok && GdipGetPenColor(q, &c) == Ok && c == BLAU);
    GdipDrawLines(g, q, eck, 3);
    PRUEFE(PX(44, 6) == BLAU && PX(40, 10) == BLAU);
    neu();
    PRUEFE(GdipSetPenLineJoin(q, LineJoinBevel) == Ok && GdipDrawLines(g, q, eck, 3) == Ok);
    PRUEFE(PX(44, 6) == 0 && PX(40, 10) == BLAU && PX(41, 8) == BLAU);
    neu();
    /* Breite in Welteinheiten wächst mit, in Pixeln nicht */
    GdipScaleWorldTransform(g, 4, 4, MatrixOrderPrepend);
    GdipSetPenWidth(q, 2);
    GdipDrawLineI(g, q, 0, 4, 10, 4);
    PRUEFE(PX(10, 13) == BLAU && PX(10, 19) == BLAU && PX(10, 22) == 0);
    GdipResetWorldTransform(g);
    neu();
    GdipDeletePen(p);
    GdipDeletePen(q);
    fertig("stifte");
}

static void formen(void) {
    GpPath *p, *k;
    GpRectF b;
    BOOL ja;
    PRUEFE(GdipFillEllipseI(g, (GpBrush *)rot, 0, 0, 40, 20) == Ok && PX(20, 10) == ROT && PX(1, 1) == 0 && PX(38, 10) == ROT);
    neu();
    /* Ring: gerade-ungerade lässt die Mitte frei, Umlaufzahl füllt sie */
    PRUEFE(GdipCreatePath(FillModeAlternate, &p) == Ok && GdipAddPathEllipse(p, 0, 0, 40, 40) == Ok && GdipAddPathEllipse(p, 10, 10, 20, 20) == Ok);
    PRUEFE(GdipIsVisiblePathPoint(p, 20, 20, NULL, &ja) == Ok && !ja && GdipIsVisiblePathPoint(p, 5, 20, NULL, &ja) == Ok && ja);
    GdipFillPath(g, (GpBrush *)rot, p);
    PRUEFE(PX(20, 20) == 0 && PX(5, 20) == ROT);
    PRUEFE(GdipSetPathFillMode(p, FillModeWinding) == Ok && GdipFillPath(g, (GpBrush *)rot, p) == Ok && PX(20, 20) == ROT);
    PRUEFE(GdipGetPathWorldBounds(p, &b, NULL, NULL) == Ok && b.X < 0.1f && b.Width > 39.9f && b.Width < 40.1f);
    neu();
    GpPointF pt[5] = {{0, 0}, {20, 0}, {20, 20}, {0, 20}, {0, 10}};
    BYTE art[5] = {PathPointTypeStart, PathPointTypeLine, PathPointTypeLine, PathPointTypeLine, PathPointTypeLine | PathPointTypeCloseSubpath};
    PRUEFE(GdipCreatePath2(pt, art, 5, FillModeAlternate, &k) == Ok && GdipFillPath(g, (GpBrush *)rot, k) == Ok && PX(10, 10) == ROT);
    art[0] = PathPointTypeBezier;
    GpPath *falsch = NULL;
    PRUEFE(GdipCreatePath2(pt, art, 5, FillModeAlternate, &falsch) == InvalidParameter);
    PRUEFE(GdipAddPathPath(p, k, FALSE) == Ok && GdipResetPath(p) == Ok && GdipGetPathWorldBounds(p, &b, NULL, NULL) == Ok && b.Width == 0);
    neu();
    /* Kurve durch drei Punkte */
    GpPen *stift;
    GpPointF bogen[3] = {{5, 30}, {30, 5}, {55, 30}};
    GdipCreatePen1(ROT, 3, UnitPixel, &stift);
    PRUEFE(GdipDrawCurve(g, stift, bogen, 3) == Ok && PX(6, 29) == ROT && PX(30, 5) == ROT && PX(54, 29) == ROT && PX(30, 30) == 0);
    GdipDeletePen(stift);
    neu();
    GdipDeletePath(p);
    GdipDeletePath(k);
    fertig("formen");
}

static const BYTE gif[] = {
    0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x01, 0x00, 0x01, 0x00, 0x80, 0x00, 0x00, 0x00, 0x00, 0xff, 0x00, 0x00,
    0x00, 0x2c, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x02, 0x02, 0x44, 0x01, 0x00, 0x3b,
};
static const BYTE jpeg[] = {
    0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0x4a, 0x46, 0x49, 0x46, 0x00, 0x01, 0x01, 0x00, 0x00, 0x01, 0x00, 0x01,
    0x00, 0x00, 0xff, 0xdb, 0x00, 0x43, 0x00, 0x10, 0x0b, 0x0c, 0x0e, 0x0c, 0x0a, 0x10, 0x0e, 0x0d, 0x0e, 0x12,
    0x11, 0x10, 0x13, 0x18, 0x28, 0x1a, 0x18, 0x16, 0x16, 0x18, 0x31, 0x23, 0x25, 0x1d, 0x28, 0x3a, 0x33, 0x3d,
    0x3c, 0x39, 0x33, 0x38, 0x37, 0x40, 0x48, 0x5c, 0x4e, 0x40, 0x44, 0x57, 0x45, 0x37, 0x38, 0x50, 0x6d, 0x51,
    0x57, 0x5f, 0x62, 0x67, 0x68, 0x67, 0x3e, 0x4d, 0x71, 0x79, 0x70, 0x64, 0x78, 0x5c, 0x65, 0x67, 0x63, 0xff,
    0xc0, 0x00, 0x0b, 0x08, 0x00, 0x08, 0x00, 0x08, 0x01, 0x01, 0x11, 0x00, 0xff, 0xc4, 0x00, 0x14, 0x00, 0x01,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x06, 0xff, 0xc4,
    0x00, 0x14, 0x10, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0xff, 0xda, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3f, 0x00, 0x48, 0xff, 0xd9,
};
static void laden(const BYTE *d, DWORD n, UINT breite, ARGB farbe) {
    WCHAR pfad[MAX_PATH];
    GpImage *b;
    UINT w = 0;
    ARGB c = 0;
    DWORD geschrieben;
    GetTempPathW(MAX_PATH, pfad);
    GetTempFileNameW(pfad, L"nb", 0, pfad);
    HANDLE f = CreateFileW(pfad, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    WriteFile(f, d, n, &geschrieben, NULL);
    CloseHandle(f);
    PRUEFE(GdipLoadImageFromFile(pfad, &b) == Ok && GdipGetImageWidth(b, &w) == Ok && w == breite);
    PRUEFE(GdipBitmapGetPixel((GpBitmap *)b, 0, 0, &c) == Ok && nah(c, farbe));
    GdipDisposeImage(b);
    DeleteFileW(pfad);
}

static void bilder(void) {
    GpBitmap *b;
    GpImageAttributes *a;
    DWORD vier[4] = {ROT, BLAU, 0xFF00FF00, 0xFFFFFFFF};
    ARGB c;
    ImageType art;
    PRUEFE(GdipCreateBitmapFromScan0(2, 2, 8, PixelFormat32bppARGB, (BYTE *)vier, &b) == Ok);
    PRUEFE(GdipGetImageType((GpImage *)b, &art) == Ok && art == ImageTypeBitmap);
    PRUEFE(GdipBitmapGetPixel(b, 1, 0, &c) == Ok && c == BLAU && GdipBitmapGetPixel(b, 2, 0, &c) == InvalidParameter);
    GdipSetInterpolationMode(g, InterpolationModeNearestNeighbor);
    /* Farbmatrix: Rot und Blau tauschen, halbe Deckkraft */
    ColorMatrix m = {{{0, 0, 1, 0, 0}, {0, 1, 0, 0, 0}, {1, 0, 0, 0, 0}, {0, 0, 0, 0.5f, 0}, {0, 0, 0, 0, 1}}};
    PRUEFE(GdipCreateImageAttributes(&a) == Ok);
    PRUEFE(GdipSetImageAttributesColorMatrix(a, ColorAdjustTypeDefault, TRUE, &m, NULL, ColorMatrixFlagsDefault) == Ok);
    PRUEFE(GdipDrawImageRectRect(g, (GpImage *)b, 0, 0, 20, 20, 0, 0, 2, 2, UnitPixel, a, NULL, NULL) == Ok);
    PRUEFE(nah(PX(5, 5), 0x800000FF) && nah(PX(15, 5), 0x80FF0000));
    neu();
    /* Farbschlüssel: Blau wird durchsichtig */
    GdipSetImageAttributesColorMatrix(a, ColorAdjustTypeDefault, FALSE, NULL, NULL, ColorMatrixFlagsDefault);
    PRUEFE(GdipSetImageAttributesColorKeys(a, ColorAdjustTypeBitmap, TRUE, 0xFF0000F0, 0xFF0000FF) == Ok);
    GdipDrawImageRectRectI(g, (GpImage *)b, 0, 0, 20, 20, 0, 0, 2, 2, UnitPixel, a, NULL, NULL);
    PRUEFE(PX(5, 5) == ROT && PX(15, 5) == 0);
    GdipDisposeImageAttributes(a);
    neu();
    /* Vierteldrehung über drei Eckpunkte: links oben landet rechts oben */
    GpPointF ziel[3] = {{20, 0}, {20, 20}, {0, 0}};
    PRUEFE(GdipDrawImagePointsRect(g, (GpImage *)b, ziel, 3, 0, 0, 2, 2, UnitPixel, NULL, NULL, NULL) == Ok);
    PRUEFE(PX(15, 5) == ROT && PX(15, 15) == BLAU && PX(5, 5) == 0xFF00FF00);
    neu();
    PRUEFE(GdipImageRotateFlip((GpImage *)b, RotateNoneFlipX) == Ok && vier[0] == BLAU && vier[1] == ROT);
    GdipDisposeImage((GpImage *)b);

    /* DIB, Symbol und Datei */
    struct { BITMAPINFOHEADER h; RGBQUAD f[2]; } dib = {{40, 2, 1, 1, 1, BI_RGB, 0, 0, 0, 0, 0}, {{0, 0, 255, 0}, {255, 0, 0, 0}}};
    DWORD zeile = 0x40;
    PRUEFE(GdipCreateBitmapFromGdiDib((BITMAPINFO *)&dib, &zeile, &b) == Ok && GdipBitmapGetPixel(b, 0, 0, &c) == Ok && c == ROT);
    PRUEFE(GdipBitmapGetPixel(b, 1, 0, &c) == Ok && c == BLAU);
    CLSID png = {0x557cf406, 0x1a04, 0x11d3, {0x9a, 0x73, 0x00, 0x00, 0xf8, 0x1e, 0xf3, 0x2e}};
    WCHAR pfad[MAX_PATH];
    GetTempPathW(MAX_PATH, pfad);
    lstrcatW(pfad, L"zeichnen.png");
    PRUEFE(GdipSaveImageToFile((GpImage *)b, pfad, &png, NULL) == Ok);
    GdipDisposeImage((GpImage *)b);
    GpImage *wieder;
    UINT breite = 0;
    PRUEFE(GdipLoadImageFromFile(pfad, &wieder) == Ok && GdipGetImageWidth(wieder, &breite) == Ok && breite == 2);
    PRUEFE(GdipBitmapGetPixel((GpBitmap *)wieder, 1, 0, &c) == Ok && c == BLAU);
    GdipDisposeImage(wieder);
    DeleteFileW(pfad);
    BYTE und[32] = {0}, oder[16 * 16 * 4];
    memset(oder, 0xFF, sizeof oder);
    HICON symbol = CreateIcon(NULL, 16, 16, 1, 32, und, oder);
    PRUEFE(GdipCreateBitmapFromHICON(symbol, &b) == Ok && GdipGetImageWidth((GpImage *)b, &breite) == Ok && breite == 16);
    GdipDisposeImage((GpImage *)b);
    DestroyIcon(symbol);
    laden(gif, sizeof gif, 1, BLAU);
    laden(jpeg, sizeof jpeg, 8, 0xFFC8C8C8);
    fertig("bilder");
}

/* Über einen Gerätekontext auf ein 32-Bit-Bild gemalt: GDI+ führt die Deckkraft mit, vormultipliziert */
static void im_dc(void) {
    BITMAPINFO bi = {{sizeof bi.bmiHeader, 8, -8, 1, 32, BI_RGB}};
    DWORD *bits = NULL;
    HDC dc = CreateCompatibleDC(NULL);
    HBITMAP bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, (void **)&bits, NULL, 0);
    HGDIOBJ alt = SelectObject(dc, bmp);
    DIBSECTION ds;
    GpGraphics *h;
    GpSolidFill *deckend, *halb;
    /* Die Höhe meldet GetObject immer positiv, auch wenn die oberste Zeile zuerst liegt */
    PRUEFE(GetObjectW(bmp, sizeof ds, &ds) == sizeof ds && ds.dsBmih.biHeight == 8 && ds.dsBm.bmHeight == 8 && ds.dsBm.bmBits == bits);
    PRUEFE(GdipCreateFromHDC(dc, &h) == Ok);
    GdipCreateSolidFill(0xFF102030, &deckend);
    GdipCreateSolidFill(0x80FF0000, &halb);
    PRUEFE(GdipFillRectangleI(h, deckend, 0, 0, 4, 4) == Ok && GdipFillRectangleI(h, halb, 2, 0, 4, 4) == Ok);
    GdiFlush();
    PRUEFE(bits[0] == 0xFF102030 && nah(bits[3], 0xFF871018) && nah(bits[5], 0x80800000) && bits[7] == 0);
    PRUEFE(GdipSetCompositingMode(h, CompositingModeSourceCopy) == Ok && GdipFillRectangleI(h, halb, 0, 0, 1, 1) == Ok);
    GdiFlush();
    PRUEFE(nah(bits[0], 0x80800000) && bits[1] == 0xFF102030);
    GdipDeleteBrush((GpBrush *)deckend);
    GdipDeleteBrush((GpBrush *)halb);
    GdipDeleteGraphics(h);
    SelectObject(dc, alt);
    DeleteObject(bmp);
    DeleteDC(dc);
}

int main(void) {
    GdiplusStartupInput in = {1, NULL, FALSE, FALSE};
    ULONG_PTR marke;
    GpBitmap *flaeche;
    GdiplusStartup(&marke, &in, NULL);
    GdipCreateBitmapFromScan0(N, N, N * 4, PixelFormat32bppARGB, (BYTE *)px, &flaeche);
    GdipGetImageGraphicsContext((GpImage *)flaeche, &g);
    GdipCreateSolidFill(ROT, &rot);
    abbildungen();
    regionen();
    pinsel();
    stifte();
    formen();
    bilder();
    im_dc();
    fertig("im_dc");
    GdipDeleteGraphics(g);
    GdiplusShutdown(marke);
    return 0;
}
