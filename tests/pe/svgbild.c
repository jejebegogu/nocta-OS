/* SVG in Direct2D: lesen, malen, Farbe ändern, Baum umbauen, ausgeben. Die Header von MinGW kennen diese
 * Schnittstellen nicht, deshalb ruft das Programm sie über ihre Plätze in der Methodentabelle. */
#define COBJMACROS
#define INITGUID
#include <windows.h>
#include <d2d1.h>
#include <stdio.h>
#include <string.h>
#include <wincodec.h>

IStream *WINAPI SHCreateMemStream(const BYTE *, UINT); /* shlwapi.h verträgt sich nicht mit d2d1.h */

#define SLOT(o, i, t) ((t)(*(void ***)(o))[i])
#define FREE(o) IUnknown_Release((IUnknown *)(o))
static const GUID CONTEXT5 = {0x7836d248, 0x68cc, 0x4df6, {0xb9, 0xe8, 0xde, 0x99, 0x1b, 0xf6, 0x2e, 0xb7}};
static const GUID PAINT = {0xd59bab0a, 0x68a2, 0x455b, {0xa5, 0xdc, 0x9e, 0xb2, 0x85, 0x4e, 0x24, 0x90}};
typedef HRESULT(WINAPI *create_t)(void *, IStream *, D2D1_SIZE_F, void **);
typedef void(WINAPI *draw_t)(void *, void *);
typedef void(WINAPI *out_t)(void *, void **);
typedef HRESULT(WINAPI *two_t)(void *, const void *, void *);
typedef HRESULT(WINAPI *one_t)(void *, const void *);
typedef HRESULT(WINAPI *pod_t)(void *, const wchar_t *, int, void *, UINT32);
typedef HRESULT(WINAPI *put_t)(void *, const wchar_t *, int, const wchar_t *);
typedef HRESULT(WINAPI *text_t)(void *, const wchar_t *, int, wchar_t *, UINT32);
typedef HRESULT(WINAPI *object_t)(void *, const wchar_t *, const GUID *, void **);
typedef HRESULT(WINAPI *paint_t)(void *, int, const D2D1_COLOR_F *, const wchar_t *, void **);
typedef HRESULT(WINAPI *near_t)(void *, void *, void **);
typedef BOOL(WINAPI *flag_t)(void *);
typedef HRESULT(WINAPI *tag_t)(void *, wchar_t *, UINT32);
typedef BOOL(WINAPI *spec_t)(void *, const wchar_t *, BOOL *);

static ID2D1RenderTarget *rt;
static IWICBitmap *bitmap;
static void *dc;

static DWORD see(void *svg, float scale, int x, int y) {
    D2D1_COLOR_F white = {1, 1, 1, 1};
    D2D1_MATRIX_3X2_F m = {{{scale, 0, 0, scale, 4, 4}}}, one = {{{1, 0, 0, 1, 0, 0}}};
    ID2D1RenderTarget_BeginDraw(rt);
    ID2D1RenderTarget_Clear(rt, &white);
    ID2D1RenderTarget_SetTransform(rt, &m);
    SLOT(dc, 116, draw_t)(dc, svg);
    ID2D1RenderTarget_SetTransform(rt, &one);
    HRESULT hr = ID2D1RenderTarget_EndDraw(rt, NULL, NULL);
    DWORD pixel = 0;
    WICRect r = {x, y, 1, 1};
    IWICBitmap_CopyPixels(bitmap, &r, 4, 4, (BYTE *)&pixel);
    return hr ? (DWORD)hr : pixel;
}
static IStream *stream(const char *s) { return SHCreateMemStream((const BYTE *)s, strlen(s)); }

int main(void) {
    ID2D1Factory *f = NULL;
    IWICImagingFactory *w = NULL;
    CoInitialize(NULL);
    CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER, &IID_IWICImagingFactory, (void **)&w);
    HRESULT hr = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, &IID_ID2D1Factory, NULL, (void **)&f);
    IWICImagingFactory_CreateBitmap(w, 32, 32, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad, &bitmap);
    D2D1_RENDER_TARGET_PROPERTIES p = {0, {DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED}, 96, 96, 0, 0};
    HRESULT ht = ID2D1Factory_CreateWicBitmapRenderTarget(f, bitmap, &p, &rt);
    HRESULT hq = ID2D1RenderTarget_QueryInterface(rt, &CONTEXT5, &dc);
    printf("fabrik %lx ziel %lx kontext %lx\n", hr, ht, hq);
    if (hq) return 1;

    static const char *RED = "<?xml version=\"1.0\"?><svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\">"
                             "<g id=\"halb\"><path d=\"M0 0h12v24H0z\"/></g><rect x=\"12\" width=\"12\" height=\"12\" fill=\"#00f\"/></svg>";
    D2D1_SIZE_F size = {8, 8};
    void *svg = NULL, *bad = &size;
    IStream *s = stream(RED);
    create_t create = SLOT(dc, 115, create_t);
    hr = create(dc, s, size, &svg);
    FREE(s);
    s = stream("<svg><g></svg>");
    HRESULT hb = create(dc, s, size, &bad);
    printf("dokument %lx, kaputt %d %d\n", hr, hb < 0, bad == NULL);
    FREE(s);
    /* Ohne Farbe schwarz; das Sichtfenster ist 8x8 ab (4, 4), dahinter bleibt alles weiß */
    printf("gemalt %08lx %08lx %08lx %08lx doppelt %08lx\n", see(svg, 1, 6, 6), see(svg, 1, 10, 6), see(svg, 1, 10, 10), see(svg, 1, 13, 6),
           see(svg, 2, 18, 6));

    void *root = NULL, *g = NULL, *path = NULL, *parent = NULL, *none = &size;
    SLOT(svg, 7, out_t)(svg, &root);
    wchar_t name[16] = L"";
    hr = SLOT(svg, 8, two_t)(svg, L"halb", &g);
    HRESULT hm = SLOT(svg, 8, two_t)(svg, L"fehlt", &none);
    SLOT(g, 10, out_t)(g, &path);
    SLOT(g, 8, out_t)(g, &parent);
    HRESULT small = SLOT(path, 5, tag_t)(path, name, 4), tag = SLOT(path, 5, tag_t)(path, name, 16);
    printf("finden %lx %d, marke %lx %lx %ls, kinder %d %d\n", hr, hm < 0 && !none, small, tag, name, SLOT(g, 9, flag_t)(g),
           SLOT(path, 9, flag_t)(path));
    SLOT(root, 11, out_t)(root, &none);
    void *before = NULL;
    hr = SLOT(root, 12, near_t)(root, none, &before);
    SLOT(before, 5, tag_t)(before, name, 16);
    printf("davor %lx %ls\n", hr, name);
    FREE(before), FREE(none);

    /* So färben Programme Symbole um: am äußersten Element oder über ein Farbobjekt */
    D2D1_COLOR_F red = {1, 0, 0, 1}, green = {0, 1, 0, 1}, got = {0};
    BOOL inherited = 0;
    hr = SLOT(root, 28, pod_t)(root, L"fill", 1, &red, sizeof red);
    printf("rot %lx %08lx", hr, see(svg, 1, 6, 6));
    BOOL has = SLOT(path, 19, spec_t)(path, L"fill", &inherited);
    printf(" geerbt %d %d, falsch %lx", has, inherited, SLOT(root, 28, pod_t)(root, L"fill", 1, &red, 4));
    hr = SLOT(root, 31, pod_t)(root, L"fill", 1, &got, sizeof got);
    printf(" zurueck %lx %g %g\n", hr, got.r, got.g);
    void *paint = NULL, *again = NULL;
    hr = SLOT(svg, 11, paint_t)(svg, 1, &green, NULL, &paint);
    HRESULT hs = SLOT(path, 27, two_t)(path, L"fill", paint);
    printf("farbe %lx %lx %08lx", hr, hs, see(svg, 1, 6, 6));
    SLOT(paint, 8, one_t)(paint, &red);
    hr = SLOT(path, 30, object_t)(path, L"fill", &PAINT, &again);
    printf(" lebt %08lx, objekt %lx art %d\n", see(svg, 1, 6, 6), hr, SLOT(again, 7, flag_t)(again));
    FREE(again), FREE(paint);
    hr = SLOT(path, 29, put_t)(path, L"fill", 0, L"#00ff00");
    wchar_t value[16] = L"";
    tag = SLOT(path, 32, text_t)(path, L"fill", 0, value, 16);
    printf("text %lx %lx %ls\n", hr, tag, value);

    /* Baum: neues Element, entfernen, Kreis verboten */
    void *rect = NULL;
    hr = SLOT(root, 18, two_t)(root, L"rect", &rect);
    float full[2] = {24, 24};
    SLOT(rect, 28, pod_t)(rect, L"width", 0, &full[0], 4);
    SLOT(rect, 28, pod_t)(rect, L"height", 0, &full[1], 4);
    printf("neu %lx %08lx", hr, see(svg, 1, 10, 10));
    hr = SLOT(root, 17, one_t)(root, rect);
    printf(" weg %lx %08lx", hr, see(svg, 1, 10, 10));
    printf(" kreis %d\n", SLOT(path, 15, one_t)(path, g) < 0);
    s = SHCreateMemStream(NULL, 0);
    hr = SLOT(svg, 9, two_t)(svg, s, g);
    char xml[256] = "";
    LARGE_INTEGER zero = {0};
    ULONG n = 0;
    IStream_Seek(s, zero, STREAM_SEEK_SET, NULL);
    IStream_Read(s, xml, 255, &n);
    printf("ausgabe %lx %d %d\n", hr, strncmp(xml, "<g ", 3) == 0, strstr(xml, "<path d=\"M0 0h12v24H0z\" fill=\"#00ff00\"/></g>") != NULL);
    FREE(s);
    void *empty = NULL;
    hr = create(dc, NULL, size, &empty);
    printf("leer %lx %08lx\n", hr, see(empty, 1, 6, 6));
    FREE(empty), FREE(rect), FREE(parent), FREE(path), FREE(g), FREE(root);
    printf("frei %lu\n", FREE(svg));
    FREE(dc), FREE(rt), FREE(bitmap), FREE(w);
    printf("am Ende %lu\n", FREE(f));
    return 0;
}
