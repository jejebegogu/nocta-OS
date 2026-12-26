// Tinten-Klassen des Tablet PC: Striche anlegen, abfragen, treffen, verformen, teilen, zuschneiden und
// umziehen, dazu Stifteigenschaften, eigene Angaben, benannte Sammlungen, Rechteck und Verformung.
#define COBJMACROS
#define INITGUID
#include <windows.h>
#include <msinkaut.h>
#include <stdio.h>

static const CLSID INK = {0x937c1a34, 0x151d, 0x4610, {0x9c, 0xa6, 0xa8, 0xcc, 0x9b, 0xdb, 0x5d, 0x83}};
static const CLSID PEN = {0xd8bf32a2, 0x05a5, 0x44c3, {0xb3, 0xaa, 0x5e, 0x80, 0xac, 0x7d, 0x25, 0x76}};
static const CLSID BOX = {0x43b07326, 0xaae0, 0x4b62, {0xa8, 0x3d, 0x5f, 0xd7, 0x68, 0xb7, 0x35, 0x3c}};
static const CLSID TURN = {0xe3d5d93c, 0x1663, 0x4a78, {0xa1, 0xa7, 0x22, 0x37, 0x5d, 0xfe, 0xba, 0xee}};

static VARIANT longs(const LONG *v, int n) {
    VARIANT r;
    LONG *p;
    V_VT(&r) = VT_ARRAY | VT_I4;
    V_ARRAY(&r) = SafeArrayCreateVector(VT_I4, 0, n);
    SafeArrayAccessData(V_ARRAY(&r), (void **)&p);
    memcpy(p, v, n * sizeof *v);
    SafeArrayUnaccessData(V_ARRAY(&r));
    return r;
}
static void show(const char *what, HRESULT hr, VARIANT *v) {
    printf("%s 0x%lx:", what, hr);
    if (SUCCEEDED(hr)) {
        void *p;
        LONG hi;
        SafeArrayGetUBound(V_ARRAY(v), 1, &hi);
        SafeArrayAccessData(V_ARRAY(v), &p);
        for (LONG i = 0; i <= hi; i++) {
            if (V_VT(v) == (VT_ARRAY | VT_I4)) printf(" %ld", ((LONG *)p)[i]);
            else if (V_VT(v) == (VT_ARRAY | VT_R4)) printf(" %.2f", ((float *)p)[i]);
            else printf(" %.9ls", ((BSTR *)p)[i]);
        }
        SafeArrayUnaccessData(V_ARRAY(v));
        VariantClear(v);
    }
    printf("\n");
}
static IInkStrokeDisp *stroke(IInkDisp *ink, const LONG *v, int n) {
    IInkStrokeDisp *s = NULL;
    VARIANT p = longs(v, n), none;
    VariantInit(&none);
    HRESULT hr = IInkDisp_CreateStroke(ink, p, none, &s);
    if (FAILED(hr)) printf("CreateStroke 0x%lx\n", hr);
    VariantClear(&p);
    return s;
}
static void points(const char *what, IInkStrokeDisp *s) {
    VARIANT v;
    show(what, IInkStrokeDisp_GetPoints(s, 0, -1, &v), &v);
}
// Als ISF und als Base64 speichern, in ein neues InkDisp laden und vergleichen
static void storage(IInkDisp *ink) {
    VARIANT v, w;
    printf("mit namen 0x%lx", IInkDisp_Save(ink, IPF_InkSerializedFormat, IPCM_Default, &v));
    IInkDisp *a = NULL, *b = NULL;
    CoCreateInstance(&INK, NULL, CLSCTX_ALL, &IID_IInkDisp, (void **)&a);
    CoCreateInstance(&INK, NULL, CLSCTX_ALL, &IID_IInkDisp, (void **)&b);
    LONG one[] = {0, 0, 100, -50, 90000, 7}, two[] = {5, 5};
    IInkStrokeDisp *s = stroke(a, one, 6), *t = stroke(a, two, 2);
    IInkDrawingAttributes *pen = NULL;
    IInkStrokeDisp_get_DrawingAttributes(s, &pen);
    IInkDrawingAttributes_put_Color(pen, 0x2040FF);
    IInkDrawingAttributes_put_Width(pen, 105.8f);
    IInkDrawingAttributes_put_Transparency(pen, 200);
    IInkDrawingAttributes_put_FitToCurve(pen, VARIANT_TRUE);
    IInkDrawingAttributes_Release(pen);
    HRESULT hr = IInkDisp_Save(a, IPF_InkSerializedFormat, IPCM_Default, &v);
    VARIANT_BOOL dirty = 1;
    IInkDisp_get_Dirty(a, &dirty);
    printf(" speichern 0x%lx art 0x%x veraendert %d", hr, V_VT(&v), dirty);
    hr = IInkDisp_Load(b, v);
    printf(" laden 0x%lx nochmal 0x%lx\n", hr, IInkDisp_Load(b, v));
    hr = IInkDisp_Save(b, IPF_Base64InkSerializedFormat, IPCM_MaximumCompression, &w);
    char *text;
    SafeArrayAccessData(V_ARRAY(&w), (void **)&text);
    printf("base64 0x%lx %s\n", hr, text);
    SafeArrayUnaccessData(V_ARRAY(&w));
    IInkDisp_Release(b);
    CoCreateInstance(&INK, NULL, CLSCTX_ALL, &IID_IInkDisp, (void **)&b);
    printf("laden 0x%lx", IInkDisp_Load(b, w));
    IInkStrokes *all = NULL;
    IInkDisp_get_Strokes(b, &all);
    IInkStrokeDisp *back = NULL;
    IInkStrokes_Item(all, 0, &back);
    LONG color = 0, clear = 0;
    float width = 0;
    IInkStrokeDisp_get_DrawingAttributes(back, &pen);
    IInkDrawingAttributes_get_Color(pen, &color);
    IInkDrawingAttributes_get_Width(pen, &width);
    IInkDrawingAttributes_get_Transparency(pen, &clear);
    IInkDrawingAttributes_Release(pen);
    printf(" farbe 0x%lx breite %.1f durchsichtig %ld\n", color, width, clear);
    VARIANT p;
    show("punkte", IInkStrokeDisp_GetPoints(back, 0, -1, &p), &p);
    printf("gif 0x%lx\n", IInkDisp_Save(a, IPF_GIF, IPCM_Default, &p));
    IInkStrokeDisp_Release(back);
    IInkStrokes_Release(all);
    IInkStrokeDisp_Release(s);
    IInkStrokeDisp_Release(t);
    IInkDisp_Release(a);
    IInkDisp_Release(b);
    VariantClear(&v);
    VariantClear(&w);
}
static LONG many(IInkStrokes *s) {
    LONG n = -1;
    if (s) {
        IInkStrokes_get_Count(s, &n);
        IInkStrokes_Release(s);
    }
    return n;
}
static LONG all(IInkDisp *ink) {
    IInkStrokes *s = NULL;
    IInkDisp_get_Strokes(ink, &s);
    return many(s);
}
static IInkRectangle *box(LONG top, LONG left, LONG bottom, LONG right) {
    IInkRectangle *r = NULL;
    CoCreateInstance(&BOX, NULL, CLSCTX_ALL, &IID_IInkRectangle, (void **)&r);
    IInkRectangle_SetRectangle(r, top, left, bottom, right);
    return r;
}
static void sides(const char *what, IInkRectangle *r) {
    RECT d = {0};
    IInkRectangle_get_Data(r, &d);
    printf("%s %ld %ld %ld %ld\n", what, d.left, d.top, d.right, d.bottom);
    IInkRectangle_Release(r);
}

int main(void) {
    CoInitialize(NULL);
    HKEY key;
    printf("angemeldet %d\n", RegOpenKeyW(HKEY_CLASSES_ROOT, L"CLSID\\{937C1A34-151D-4610-9CA6-A8CC9BDB5D83}", &key) == 0);
    IInkDisp *ink = NULL;
    printf("InkDisp 0x%lx\n", CoCreateInstance(&INK, NULL, CLSCTX_ALL, &IID_IInkDisp, (void **)&ink));
    VARIANT_BOOL b;
    IInkDisp_get_Dirty(ink, &b);
    printf("leer %ld veraendert %d\n", all(ink), b);

    // Ein L: 1000 hoch, 1000 breit
    LONG ell[] = {0, 0, 0, 1000, 1000, 1000}, cross[] = {-500, 500, 500, 500}, far_[] = {5000, 5000, 6000, 5000};
    IInkStrokeDisp *l = stroke(ink, ell, 6), *x = stroke(ink, cross, 4), *f = stroke(ink, far_, 4);
    LONG id, n, size;
    IInkStrokeDisp_get_ID(l, &id);
    IInkStrokeDisp_get_PacketCount(l, &n);
    IInkStrokeDisp_get_PacketSize(l, &size);
    IInkDisp_get_Dirty(ink, &b);
    printf("strich %ld punkte %ld groesse %ld alle %ld veraendert %d\n", id, n, size, all(ink), b);
    points("punkte", l);
    VARIANT v, bad;
    show("angaben", IInkStrokeDisp_get_PacketDescription(l, &v), &v);
    show("ecken", IInkStrokeDisp_get_PolylineCusps(l, &v), &v);
    BSTR y = SysAllocString(L"{B53F9F75-04E0-4498-A7EE-C30DBB5A9011}");
    show("nur y", IInkStrokeDisp_GetPacketValuesByProperty(l, y, 1, -1, &v), &v);
    show("falscher anfang", IInkStrokeDisp_GetPoints(l, 3, -1, &v), &v);
    show("kreuzungen", IInkStrokeDisp_FindIntersections(l, NULL, &v), &v);
    V_VT(&bad) = VT_I4;
    V_I4(&bad) = 7;
    IInkStrokeDisp *no = NULL;
    printf("kein feld 0x%lx\n", IInkDisp_CreateStroke(ink, bad, bad, &no));

    // Abstände messen bis zum Rand des Stifts (Breite 53)
    float at = 0, away = 0;
    IInkStrokeDisp *near_ = NULL;
    printf("naechster 0x%lx", IInkDisp_NearestPoint(ink, 500, 1100, &at, &away, &near_));
    IInkStrokeDisp_get_ID(near_, &id);
    printf(" strich %ld stelle %.2f abstand %.1f\n", id, at, away);
    IInkStrokeDisp_Release(near_);
    IInkStrokes *hit = NULL;
    IInkDisp_HitTestCircle(ink, 500, 1100, 70.0f, &hit);
    printf("kreis %ld", many(hit));
    IInkDisp_HitTestCircle(ink, 500, 1100, 74.0f, &hit);
    printf(" %ld\n", many(hit));
    IInkRectangle *r = box(-10, -10, 1010, 600);
    IInkDisp_HitTestWithRectangle(ink, r, 0.0f, &hit);
    printf("rechteck %ld", many(hit));
    IInkDisp_HitTestWithRectangle(ink, r, 60.0f, &hit);
    printf(" %ld\n", many(hit));
    show("im rechteck", IInkStrokeDisp_GetRectangleIntersections(l, r, &v), &v);
    LONG loop[] = {4000, 4000, 7000, 4000, 7000, 7000, 4500, 7000, 4500, 3000};
    VARIANT lasso = longs(loop, 10), used;
    VariantInit(&used);
    hit = NULL;
    IInkDisp_HitTestWithLasso(ink, lasso, 100.0f, &used, &hit);
    printf("lasso %ld\n", many(hit));
    show("schleife", S_OK, &used);

    // Stift
    IInkDrawingAttributes *pen = NULL;
    IInkStrokeDisp_get_DrawingAttributes(l, &pen);
    float w = 0;
    IInkDrawingAttributes_get_Width(pen, &w);
    printf("breite %.0f falsch 0x%lx\n", w, IInkDrawingAttributes_put_Width(pen, -1.0f));
    IInkDrawingAttributes_put_Width(pen, 100.0f);
    IInkDrawingAttributes_put_Color(pen, 0x0000FF);
    IInkDrawingAttributes_Release(pen);
    IInkStrokeDisp_get_DrawingAttributes(l, &pen);
    LONG color = 0;
    IInkDrawingAttributes_get_Color(pen, &color);
    printf("farbe %06lx\n", color);
    IInkStrokeDisp_GetBoundingBox(l, IBBM_Default, &r);
    sides("umriss", r);
    IInkStrokeDisp_GetBoundingBox(l, IBBM_PointsOnly, &r);
    sides("nur punkte", r);

    // Eigene Angaben
    IInkExtendedProperties *props = NULL;
    IInkExtendedProperty *prop = NULL;
    IInkDrawingAttributes_get_ExtendedProperties(pen, &props);
    BSTR guid = SysAllocString(L"{01234567-89ab-cdef-0123-456789ABCDEF}");
    VARIANT text;
    V_VT(&text) = VT_BSTR;
    V_BSTR(&text) = SysAllocString(L"Nocta");
    printf("angabe 0x%lx", IInkExtendedProperties_Add(props, guid, text, &prop));
    IInkExtendedProperty_Release(prop);
    V_VT(&bad) = VT_BSTR;
    V_BSTR(&bad) = guid;
    prop = NULL;
    props->lpVtbl->Item(props, bad, &prop);
    IInkExtendedProperty_get_Data(prop, &v);
    props->lpVtbl->DoesPropertyExist(props, guid, &b);
    printf(" %ls %d\n", V_BSTR(&v), b);
    VariantClear(&v);
    IInkExtendedProperty_Release(prop);
    IInkExtendedProperties_Release(props);
    IInkDrawingAttributes_Release(pen);

    // Verformen: verschieben, drehen, mit Verformung auch den Stift
    IInkStrokeDisp_Move(x, 500.0f, -500.0f);
    points("verschoben", x);
    IInkStrokeDisp_Rotate(x, 90.0f, 0.0f, 0.0f);
    points("gedreht", x);
    IInkTransform *t = NULL;
    CoCreateInstance(&TURN, NULL, CLSCTX_ALL, &IID_IInkTransform, (void **)&t);
    IInkTransform_ScaleTransform(t, 2.0f, 2.0f);
    IInkTransform_Translate(t, 10.0f, 20.0f);
    XFORM m = {0};
    IInkTransform_get_Data(t, &m);
    printf("matrix %.0f %.0f %.0f %.0f %.0f %.0f\n", m.eM11, m.eM12, m.eM21, m.eM22, m.eDx, m.eDy);
    x->lpVtbl->Transform(x, t, VARIANT_TRUE);
    IInkTransform_Release(t);
    points("verformt", x);
    IInkStrokeDisp_get_DrawingAttributes(x, &pen);
    IInkDrawingAttributes_get_Width(pen, &w);
    IInkDrawingAttributes_Release(pen);
    printf("breite %.0f nicht umkehrbar 0x%lx\n", w, IInkStrokeDisp_Shear(x, 1.0f, 1.0f));
    LONG set[] = {1, 2, 3, 4, 5, 6};
    VARIANT six = longs(set, 6);
    IInkStrokeDisp_SetPoints(x, six, 1, -1, &n);
    printf("gesetzt %ld\n", n);
    points("neu", x);

    // Teilen und zuschneiden
    IInkStrokeDisp *half = NULL;
    printf("teilen 0x%lx", IInkStrokeDisp_Split(l, 1.5f, &half));
    IInkStrokeDisp_get_ID(half, &id);
    printf(" neu %ld alle %ld\n", id, all(ink));
    points("vorn", l);
    points("hinten", half);
    r = box(0, 5200, 6000, 5400);
    IInkStrokeDisp_Clip(f, r);
    points("zugeschnitten", f);

    // Sammlungen
    LONG two[] = {1, 3}, wrong[] = {99};
    VARIANT ids = longs(two, 2), none = longs(wrong, 1);
    IInkStrokes *some = NULL, *named = NULL;
    printf("unbekannt 0x%lx", IInkDisp_CreateStrokes(ink, none, &some));
    printf(" sammlung 0x%lx\n", IInkDisp_CreateStrokes(ink, ids, &some));
    IUnknown *unk = NULL;
    IEnumVARIANT *all_ = NULL;
    IInkStrokes_get__NewEnum(some, &unk);
    IUnknown_QueryInterface(unk, &IID_IEnumVARIANT, (void **)&all_);
    VARIANT got[3];
    ULONG g = 0;
    HRESULT hr = IEnumVARIANT_Next(all_, 3, got, &g);
    IInkStrokeDisp *second = NULL;
    IDispatch_QueryInterface(V_DISPATCH(&got[1]), &IID_IInkStrokeDisp, (void **)&second);
    IInkStrokeDisp_get_ID(second, &id);
    printf("aufzaehlung 0x%lx %lu zweiter %ld\n", hr, g, id);
    IInkStrokeDisp_Release(second);
    VariantClear(&got[0]);
    VariantClear(&got[1]);
    IEnumVARIANT_Release(all_);
    IUnknown_Release(unk);
    IInkDisp *parent = NULL;
    IInkStrokes_get_Ink(some, &parent);
    printf("gehoert dazu %d\n", parent == ink);
    IInkDisp_Release(parent);
    IInkCustomStrokes *custom = NULL;
    IInkDisp_get_CustomStrokes(ink, &custom);
    BSTR name = SysAllocString(L"Wort");
    printf("benannt 0x%lx", IInkCustomStrokes_Add(custom, name, some));
    printf(" doppelt 0x%lx", IInkCustomStrokes_Add(custom, name, some));
    V_BSTR(&bad) = name;
    IInkCustomStrokes_Item(custom, bad, &named);
    printf(" %ld\n", many(named));
    IInkCustomStrokes_Release(custom);

    // Kopie, Umzug, Löschen
    IInkDisp *copy = NULL, *cut = NULL;
    IInkDisp_Clone(ink, &copy);
    IInkDisp_get_Dirty(copy, &b);
    printf("kopie %ld veraendert %d\n", all(copy), b);
    printf("fremd 0x%lx", IInkDisp_DeleteStrokes(copy, some));
    IInkDisp_ExtractStrokes(ink, some, IEF_RemoveFromOriginal, &cut);
    IInkStrokeDisp_get_Deleted(l, &b);
    printf(" ausgeschnitten %ld rest %ld geloescht %d 0x%lx\n", all(cut), all(ink), b, IInkStrokeDisp_Move(l, 1, 1));
    r = box(0, 0, 100, 200);
    IInkDisp_get_Strokes(copy, &hit);
    IInkDisp_AddStrokesAtRectangle(cut, hit, r);
    many(hit);
    printf("dazu %ld\n", all(cut));
    IInkDisp_DeleteStrokes(cut, NULL);
    printf("alles weg %ld\n", all(cut));
    storage(ink);

    // Das InkDisp lebt so lange wie seine Striche
    IInkDisp_Release(copy);
    IInkDisp_Release(cut);
    IInkStrokes_Release(some);
    IInkDisp_Release(ink);
    points("ueberlebt", x);
    IInkStrokeDisp_Release(l);
    IInkStrokeDisp_Release(f);
    IInkStrokeDisp_Release(half);
    printf("letzter verweis %lu\n", IInkStrokeDisp_Release(x));
    IInkDrawingAttributes *alone = NULL;
    CoCreateInstance(&PEN, NULL, CLSCTX_ALL, &IID_IInkDrawingAttributes, (void **)&alone);
    InkRasterOperation rop = 0;
    IInkDrawingAttributes_get_RasterOperation(alone, &rop);
    printf("stift allein %d\nfertig\n", rop);
    return 0;
}
