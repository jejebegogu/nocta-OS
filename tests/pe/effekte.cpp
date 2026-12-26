/* Direct2D-Effekte: eingebaute, ein eigener mit Pixelshader von Hand, und als Ziel ein IWICBitmap,
 * das dieses Programm selbst mitbringt (so malt Office seine Beschriftungen) */
#define INITGUID
#include <windows.h>
#include <d2d1_1.h>
#include <d2d1effectauthor.h>
#include <d2d1effects.h>
#include <wincodec.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef unsigned long ul;
enum { SIDE = 32 };

static bool is(REFIID a, REFIID b) { return memcmp(&a, &b, sizeof(GUID)) == 0; }

/* ---- Eigenes Bild ---- */
struct Bild;
struct Zugriff : IWICBitmapLock {
    LONG refs = 1;
    Bild *owner;
    WICRect at;
    explicit Zugriff(Bild *b, const WICRect &r) : owner(b), at(r) {}
    STDMETHODIMP QueryInterface(REFIID id, void **out) override {
        *out = is(id, IID_IUnknown) || is(id, IID_IWICBitmapLock) ? this : NULL;
        if (*out) AddRef();
        return *out ? S_OK : E_NOINTERFACE;
    }
    STDMETHODIMP_(ULONG) AddRef() override { return ++refs; }
    STDMETHODIMP_(ULONG) Release() override;
    STDMETHODIMP GetSize(UINT *w, UINT *h) override {
        *w = at.Width, *h = at.Height;
        return S_OK;
    }
    STDMETHODIMP GetStride(UINT *s) override;
    STDMETHODIMP GetDataPointer(UINT *n, BYTE **p) override;
    STDMETHODIMP GetPixelFormat(WICPixelFormatGUID *f) override {
        *f = GUID_WICPixelFormat32bppPBGRA;
        return S_OK;
    }
};
struct Bild : IWICBitmap {
    LONG refs = 1;
    int open = 0, reads = 0, writes = 0;
    enum { STRIDE = SIDE + 3 }; /* Zeilen liegen nicht dicht an dicht */
    DWORD px[STRIDE * SIDE] = {};
    STDMETHODIMP QueryInterface(REFIID id, void **out) override {
        *out = is(id, IID_IUnknown) || is(id, IID_IWICBitmapSource) || is(id, IID_IWICBitmap) ? this : NULL;
        if (*out) AddRef();
        return *out ? S_OK : E_NOINTERFACE;
    }
    STDMETHODIMP_(ULONG) AddRef() override { return ++refs; }
    STDMETHODIMP_(ULONG) Release() override { return --refs; }
    STDMETHODIMP GetSize(UINT *w, UINT *h) override {
        *w = *h = SIDE;
        return S_OK;
    }
    STDMETHODIMP GetPixelFormat(WICPixelFormatGUID *f) override {
        *f = GUID_WICPixelFormat32bppPBGRA;
        return S_OK;
    }
    STDMETHODIMP GetResolution(double *x, double *y) override {
        *x = *y = 96;
        return S_OK;
    }
    STDMETHODIMP CopyPalette(IWICPalette *) override { return E_NOTIMPL; }
    STDMETHODIMP CopyPixels(const WICRect *, UINT, UINT, BYTE *) override { return E_NOTIMPL; }
    STDMETHODIMP Lock(const WICRect *r, DWORD flags, IWICBitmapLock **out) override {
        WICRect all = {0, 0, SIDE, SIDE};
        reads += (flags & WICBitmapLockRead) != 0;
        writes += (flags & WICBitmapLockWrite) != 0;
        open++;
        *out = new Zugriff(this, r ? *r : all);
        return S_OK;
    }
    STDMETHODIMP SetPalette(IWICPalette *) override { return E_NOTIMPL; }
    STDMETHODIMP SetResolution(double, double) override { return E_NOTIMPL; }
};
STDMETHODIMP_(ULONG) Zugriff::Release() {
    LONG n = --refs;
    if (n == 0) {
        owner->open--;
        delete this;
    }
    return n;
}
STDMETHODIMP Zugriff::GetStride(UINT *s) {
    *s = Bild::STRIDE * 4;
    return S_OK;
}
STDMETHODIMP Zugriff::GetDataPointer(UINT *n, BYTE **p) {
    *n = ((at.Height - 1) * Bild::STRIDE + at.Width) * 4;
    *p = (BYTE *)(owner->px + at.Y * Bild::STRIDE + at.X);
    return S_OK;
}

/* ---- Shader von Hand: lerp(t0, t1, cb0[0].x) ---- */
static DWORD ps_code[] = {
    0x00000040, 0,                                  /* ps_4_0, Länge */
    0x04000059, 0x00208E46, 0, 1,                   /* dcl_constantbuffer cb0[1] */
    0x0300005A, 0x00106000, 0,                      /* dcl_sampler s0 */
    0x0300005A, 0x00106000, 1,                      /* dcl_sampler s1 */
    0x04001858, 0x00107000, 0, 0x00005555,          /* dcl_resource_texture2d t0 */
    0x04001858, 0x00107000, 1, 0x00005555,          /* dcl_resource_texture2d t1 */
    0x03001062, 0x00101032, 2,                      /* dcl_input_ps linear v2.xy */
    0x03001062, 0x00101032, 3,                      /* dcl_input_ps linear v3.xy */
    0x03000065, 0x001020F2, 0,                      /* dcl_output o0 */
    0x02000068, 2,                                  /* dcl_temps 2 */
    0x09000045, 0x001000F2, 0, 0x00101046, 2, 0x00107E46, 0, 0x00106000, 0, /* sample r0, v2, t0, s0 */
    0x09000045, 0x001000F2, 1, 0x00101046, 3, 0x00107E46, 1, 0x00106000, 1, /* sample r1, v3, t1, s1 */
    0x08000000, 0x001000F2, 1, 0x00100E46, 1, 0x80100E46, 0x00000041, 0,    /* add r1, r1, -r0 */
    0x0A000032, 0x001020F2, 0, 0x00208006, 0, 0, 0x00100E46, 1, 0x00100E46, 0, /* mad o0, cb0[0].x, r1, r0 */
    0x0100003E,                                     /* ret */
};
struct sem_t { const char *name; DWORD index, system, reg, mask; };
static DWORD box[256];
static DWORD part(DWORD at, const char *tag, const sem_t *s, int n) {
    BYTE *b = (BYTE *)box + at, *d = b + 8;
    DWORD text = 8 + 24 * n;
    memcpy(b, tag, 4);
    ((DWORD *)d)[0] = n;
    ((DWORD *)d)[1] = 8;
    for (int i = 0; i < n; i++) {
        DWORD e[6] = {text, s[i].index, s[i].system, 3, s[i].reg, s[i].mask | s[i].mask << 8};
        memcpy(d + 8 + 24 * i, e, 24);
        strcpy((char *)d + text, s[i].name);
        text += strlen(s[i].name) + 1;
    }
    text = (text + 3) & ~3;
    ((DWORD *)b)[1] = text;
    return at + 8 + text;
}
static DWORD shader() {
    static const sem_t in[] = {{"SV_POSITION", 0, 1, 0, 15}, {"SCENE_POSITION", 0, 0, 1, 15}, {"TEXCOORD", 0, 0, 2, 15}, {"TEXCOORD", 1, 0, 3, 15}},
                       out[] = {{"SV_TARGET", 0, 0, 0, 15}};
    DWORD at = 44, n = sizeof ps_code;
    memset(box, 0, sizeof box);
    memcpy(box, "DXBC", 4);
    box[5] = 1;
    box[7] = 3;
    box[8] = at;
    box[9] = at = part(at, "ISGN", in, 4);
    box[10] = at = part(at, "OSGN", out, 1);
    ps_code[1] = n / 4;
    memcpy((BYTE *)box + at, "SHDR", 4);
    memcpy((BYTE *)box + at + 4, &n, 4);
    memcpy((BYTE *)box + at + 8, ps_code, n);
    return box[6] = at + 8 + n;
}

/* ---- Eigener Effekt: zwei Bilder überblenden, das Ergebnis um „Weg“ Punkte nach rechts ---- */
DEFINE_GUID(CLSID_Blende, 0x5f1c2f10, 0x35a1, 0x4d6c, 0x9a, 0x11, 0x20, 0x4e, 0x6f, 0x63, 0x74, 0x61);
DEFINE_GUID(SHADER, 0x5f1c2f11, 0x35a1, 0x4d6c, 0x9a, 0x11, 0x20, 0x4e, 0x6f, 0x63, 0x74, 0x61);
static int alive;
struct Blende : ID2D1EffectImpl, ID2D1DrawTransform {
    LONG refs = 1;
    float progress = 0;
    int way = 0;
    ID2D1DrawInfo *info = NULL;
    ID2D1OffsetTransform *offset = NULL;
    Blende() { alive++; }
    virtual ~Blende() {
        if (info) info->Release();
        if (offset) offset->Release();
        alive--;
    }
    STDMETHODIMP QueryInterface(REFIID id, void **out) override {
        *out = NULL;
        if (is(id, IID_IUnknown) || is(id, IID_ID2D1EffectImpl)) *out = (ID2D1EffectImpl *)this;
        if (is(id, IID_ID2D1TransformNode) || is(id, IID_ID2D1Transform) || is(id, IID_ID2D1DrawTransform)) *out = (ID2D1DrawTransform *)this;
        if (*out) AddRef();
        return *out ? S_OK : E_NOINTERFACE;
    }
    STDMETHODIMP_(ULONG) AddRef() override { return ++refs; }
    STDMETHODIMP_(ULONG) Release() override {
        LONG n = --refs;
        if (n == 0) delete this;
        return n;
    }
    /* ID2D1EffectImpl */
    STDMETHODIMP Initialize(ID2D1EffectContext *c, ID2D1TransformGraph *g) override {
        DWORD n = shader();
        HRESULT bad = c->LoadPixelShader(SHADER, (BYTE *)box, 40), hr = c->LoadPixelShader(SHADER, (BYTE *)box, n);
        D2D1_POINT_2L none = {0, 0};
        HRESULT o = c->CreateOffsetTransform(none, &offset);
        printf("anfang %u, kaputt %d shader %#lx %d %d, schritt %#lx", g->GetInputCount(), FAILED(bad), (ul)hr, c->IsShaderLoaded(SHADER),
               c->IsShaderLoaded(CLSID_Blende), (ul)o);
        HRESULT fremd = g->SetOutputNode(this);
        HRESULT a = g->AddNode(this), b = g->AddNode(offset), z = g->AddNode(offset);
        HRESULT d = g->ConnectToEffectInput(0, this, 0), e = g->ConnectToEffectInput(1, this, 1);
        HRESULT f = g->ConnectToEffectInput(2, this, 1), h = g->ConnectNode(this, offset, 0), i = g->SetOutputNode(offset);
        printf(", plan %#lx %#lx %#lx %#lx %#lx %#lx, falsch %#lx %#lx %#lx\n", (ul)a, (ul)b, (ul)d, (ul)e, (ul)h, (ul)i, (ul)fremd, (ul)z, (ul)f);
        return hr;
    }
    STDMETHODIMP PrepareForRender(D2D1_CHANGE_TYPE) override {
        D2D1_POINT_2L p = {way, 0};
        offset->SetOffset(p);
        return info->SetPixelShaderConstantBuffer((BYTE *)&progress, sizeof progress);
    }
    STDMETHODIMP SetGraph(ID2D1TransformGraph *) override { return E_NOTIMPL; }
    /* ID2D1DrawTransform */
    STDMETHODIMP_(UINT32) GetInputCount() const override { return 2; }
    STDMETHODIMP MapOutputRectToInputRects(const D2D1_RECT_L *out, D2D1_RECT_L *in, UINT32 n) const override {
        for (UINT32 i = 0; i < n; i++) in[i] = *out;
        return S_OK;
    }
    STDMETHODIMP MapInputRectsToOutputRect(const D2D1_RECT_L *in, const D2D1_RECT_L *, UINT32 n, D2D1_RECT_L *out, D2D1_RECT_L *opaque) override {
        if (n != 2) return E_INVALIDARG;
        *out = in[0];
        memset(opaque, 0, sizeof *opaque);
        return S_OK;
    }
    STDMETHODIMP MapInvalidRect(UINT32, D2D1_RECT_L r, D2D1_RECT_L *out) const override {
        *out = r;
        return S_OK;
    }
    STDMETHODIMP SetDrawInfo(ID2D1DrawInfo *d) override {
        info = d;
        info->AddRef();
        return info->SetPixelShader(SHADER);
    }
};
static HRESULT CALLBACK create(IUnknown **out) {
    *out = (ID2D1EffectImpl *)new Blende;
    return S_OK;
}
static Blende *self(const IUnknown *u) { return (Blende *)(ID2D1EffectImpl *)u; }
static HRESULT CALLBACK set_progress(IUnknown *u, const BYTE *p, UINT32 n) {
    if (n != 4) return E_INVALIDARG;
    memcpy(&self(u)->progress, p, 4);
    return S_OK;
}
static HRESULT CALLBACK get_progress(const IUnknown *u, BYTE *p, UINT32 n, UINT32 *need) {
    if (need) *need = 4;
    if (p && n >= 4) memcpy(p, &self(u)->progress, 4);
    return !p || n >= 4 ? S_OK : E_NOT_SUFFICIENT_BUFFER;
}
static HRESULT CALLBACK set_way(IUnknown *u, const BYTE *p, UINT32 n) {
    if (n != 4) return E_INVALIDARG;
    memcpy(&self(u)->way, p, 4);
    return S_OK;
}
static const WCHAR *XML = L"<?xml version='1.0'?><Effect><Property name='DisplayName' type='string' value='Blende'/>"
                          L"<Property name='Author' type='string' value='Nocta'/><Property name='Category' type='string' value='Test'/>"
                          L"<Property name='Description' type='string' value='Zwei Bilder'/><Inputs><Input name='A'/><Input name='B'/></Inputs>"
                          L"<Property name='Progress' type='float'><Property name='DisplayName' type='string' value='Anteil'/></Property>"
                          L"<Property name='Weg' type='int32'><Property name='DisplayName' type='string' value='Weg'/></Property></Effect>";

/* ---- Prüfen ---- */
static Bild target;
static ID2D1DeviceContext *dc;
static bool near_to(DWORD a, DWORD b) {
    for (int i = 0; i < 32; i += 8)
        if (abs((int)(a >> i & 255) - (int)(b >> i & 255)) > 2) return false;
    return true;
}
static void see(const char *name, int x, int y, DWORD want) {
    DWORD is = target.px[y * Bild::STRIDE + x];
    if (near_to(is, want)) printf(" %s", name);
    else printf(" %s=%08lx", name, is);
}
static HRESULT draw(ID2D1Effect *e, float x = 0, float y = 0) {
    const D2D1_COLOR_F white = {1, 1, 1, 1};
    const D2D1_POINT_2F at = {x, y};
    ID2D1Image *image = NULL;
    e->GetOutput(&image);
    dc->BeginDraw();
    dc->Clear(&white);
    dc->DrawImage(image, &at, NULL, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
    HRESULT hr = dc->EndDraw(NULL, NULL);
    image->Release();
    return hr;
}
static ID2D1Effect *effect(REFCLSID id) {
    ID2D1Effect *e = NULL;
    HRESULT hr = dc->CreateEffect(id, &e);
    if (FAILED(hr)) printf("Effekt fehlt: %#lx\n", (ul)hr);
    return e;
}
template <class T> static HRESULT set(ID2D1Effect *e, UINT32 i, const T &v) { return e->SetValue(i, (const BYTE *)&v, sizeof v); }
static ID2D1Bitmap *picture(DWORD left, DWORD right) { /* 8 x 8, zwei Hälften */
    DWORD px[64];
    for (int i = 0; i < 64; i++) px[i] = i % 8 < 4 ? left : right;
    D2D1_SIZE_U size = {8, 8};
    D2D1_BITMAP_PROPERTIES p = {{DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED}, 96, 96};
    ID2D1Bitmap *b = NULL;
    dc->CreateBitmap(size, px, 32, &p, &b);
    return b;
}

int main() {
    ID2D1Factory1 *f = NULL;
    HRESULT a = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, IID_ID2D1Factory1, NULL, (void **)&f);
    D2D1_RENDER_TARGET_PROPERTIES rp = {D2D1_RENDER_TARGET_TYPE_DEFAULT, {DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED}, 96, 96, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_FEATURE_LEVEL_DEFAULT};
    ID2D1RenderTarget *rt = NULL;
    HRESULT b = f->CreateWicBitmapRenderTarget(&target, &rp, &rt);
    HRESULT c = rt->QueryInterface(IID_ID2D1DeviceContext, (void **)&dc);
    printf("fabrik %#lx, ziel %#lx, kontext %#lx\n", (ul)a, (ul)b, (ul)c);

    /* Das fremde Bild wird vor dem Malen gelesen und danach geschrieben. */
    target.px[0] = 0xFF123456;
    const D2D1_COLOR_F red = {1, 0, 0, 1};
    const D2D1_RECT_F spot = {4, 4, 8, 8};
    ID2D1SolidColorBrush *brush = NULL;
    dc->CreateSolidColorBrush(&red, NULL, &brush);
    dc->BeginDraw();
    dc->FillRectangle(&spot, brush);
    HRESULT hr = dc->EndDraw(NULL, NULL);
    printf("fremdes bild %#lx gelesen %d geschrieben %d offen %d", (ul)hr, target.reads > 0, target.writes > 0, target.open);
    see("behalten", 0, 0, 0xFF123456);
    see("gemalt", 5, 5, 0xFFFF0000);
    see("leer", 9, 9, 0);
    printf("\n");
    brush->Release();

    /* MASK_INVERT kehrt die Farbe unter dem Deckenden um und lässt den Rest */
    ID2D1Bitmap *white = picture(0xFFFFFFFF, 0);
    const D2D1_COLOR_F orange = {1, .5f, 0, 1};
    dc->BeginDraw();
    dc->Clear(&orange);
    dc->DrawImage(white, NULL, NULL, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_MASK_INVERT);
    printf("umkehren %#lx", (ul)dc->EndDraw(NULL, NULL));
    see("umgekehrt", 1, 1, 0xFF007FFF);
    see("durchsichtig", 6, 1, 0xFFFF8000);
    see("daneben", 12, 1, 0xFFFF8000);
    printf("\n");
    white->Release();

    /* Eingebaute Effekte */
    ID2D1Bitmap *rb = picture(0xFFFF0000, 0xFF0000FF), *gw = picture(0xFF00FF00, 0xFFFFFFFF);
    ID2D1Effect *flood = effect(CLSID_D2D1Flood), *crop = effect(CLSID_D2D1Crop);
    const D2D1_VECTOR_4F green = {0, 1, 0, 1}, area = {2, 2, 6, 6};
    WCHAR name[32] = {0};
    UINT32 index = flood->GetPropertyIndex(L"Color");
    HRESULT n = flood->GetPropertyName(index, name, 32);
    HRESULT v = flood->SetValueByName(L"Color", (const BYTE *)&green, sizeof green);
    HRESULT small = flood->SetValue(0, (const BYTE *)&green, 4), none = flood->SetValue(77, (const BYTE *)&green, 16);
    D2D1_VECTOR_4F back = {};
    HRESULT g = flood->GetValue(0, (BYTE *)&back, sizeof back);
    printf("eigenschaften %u %u %#lx %ls %u, gesetzt %#lx %#lx %g, falsch %#lx %#lx\n", flood->GetPropertyCount(), index, (ul)n, name, flood->GetValueSize(0),
           (ul)v, (ul)g, back.y, (ul)small, (ul)none);
    crop->SetInputEffect(0, flood);
    set(crop, D2D1_CROP_PROP_RECT, area);
    hr = draw(crop, 10, 0);
    D2D1_RECT_F bounds = {};
    ID2D1Image *image = NULL;
    crop->GetOutput(&image);
    HRESULT bo = dc->GetImageLocalBounds(image, &bounds);
    image->Release();
    printf("ausschnitt %#lx, rahmen %#lx %g %g %g %g", (ul)hr, (ul)bo, bounds.left, bounds.top, bounds.right, bounds.bottom);
    see("gefuellt", 12, 2, 0xFF00FF00);
    see("bis", 15, 5, 0xFF00FF00);
    see("daneben", 16, 5, 0xFFFFFFFF);
    printf("\n");

    ID2D1Effect *matrix = effect(CLSID_D2D1ColorMatrix);
    /* Rot und Blau tauschen, halbe Deckkraft */
    const float swap[5][4] = {{0, 0, 1, 0}, {0, 1, 0, 0}, {1, 0, 0, 0}, {0, 0, 0, .5f}, {0, 0, 0, 0}};
    set(matrix, D2D1_COLORMATRIX_PROP_COLOR_MATRIX, swap);
    matrix->SetInput(0, rb);
    printf("farben %#lx", (ul)draw(matrix));
    see("blau", 1, 1, 0xFF8080FF);
    see("rot", 6, 1, 0xFFFF8080);

    ID2D1Effect *affine = effect(CLSID_D2D12DAffineTransform);
    const D2D1_MATRIX_3X2_F twice = {{{2, 0, 0, 2, 4, 4}}};
    const UINT32 nearest = 0, hard = 1;
    set(affine, D2D1_2DAFFINETRANSFORM_PROP_TRANSFORM_MATRIX, twice);
    set(affine, D2D1_2DAFFINETRANSFORM_PROP_INTERPOLATION_MODE, nearest);
    set(affine, D2D1_2DAFFINETRANSFORM_PROP_BORDER_MODE, hard);
    affine->SetInput(0, rb);
    printf(", doppelt %#lx", (ul)draw(affine));
    see("rand", 3, 5, 0xFFFFFFFF);
    see("rot", 4, 4, 0xFFFF0000);
    see("rot", 11, 19, 0xFFFF0000);
    see("blau", 12, 19, 0xFF0000FF);
    see("ende", 20, 10, 0xFFFFFFFF);

    ID2D1Effect *tile = effect(CLSID_D2D1Tile);
    const D2D1_VECTOR_4F whole = {0, 0, 8, 8};
    set(tile, D2D1_TILE_PROP_RECT, whole);
    tile->SetInput(0, rb);
    printf(", kacheln %#lx", (ul)draw(tile));
    see("rot", 25, 25, 0xFFFF0000);
    see("blau", 30, 9, 0xFF0000FF);
    printf("\n");

    ID2D1Effect *blur = effect(CLSID_D2D1GaussianBlur);
    const float soft = 2, off = 0;
    set(blur, D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION, soft);
    blur->SetInputEffect(0, crop);
    hr = draw(blur, 10, 10);
    DWORD mid = target.px[14 * Bild::STRIDE + 14], rim = target.px[14 * Bild::STRIDE + 10];
    printf("weich %#lx mitte %d rand %d fern %d", (ul)hr, (mid & 255) > 60 && (mid & 255) < 200, (rim & 255) > (mid & 255) && (rim & 255) < 250,
           target.px[14 * Bild::STRIDE + 26] == 0xFFFFFFFF);
    set(blur, D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION, off);
    printf(", aus %#lx", (ul)draw(blur, 10, 10));
    see("scharf", 12, 12, 0xFF00FF00);
    see("neben", 11, 12, 0xFFFFFFFF);
    ID2D1Effect *shadow = effect(CLSID_D2D1Shadow), *both = effect(CLSID_D2D1Composite);
    set(shadow, D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION, off);
    shadow->SetInputEffect(0, crop);
    ID2D1Effect *shift = effect(CLSID_D2D12DAffineTransform);
    const D2D1_MATRIX_3X2_F by2 = {{{1, 0, 0, 1, 2, 2}}};
    set(shift, D2D1_2DAFFINETRANSFORM_PROP_TRANSFORM_MATRIX, by2);
    shift->SetInputEffect(0, shadow);
    both->SetInputEffect(0, shift);
    both->SetInputEffect(1, crop);
    printf(", schatten %#lx", (ul)draw(both));
    see("darueber", 5, 5, 0xFF00FF00);
    see("dunkel", 7, 7, 0xFF000000);
    see("frei", 8, 8, 0xFFFFFFFF);
    printf("\n");

    /* Eigener Effekt */
    const D2D1_PROPERTY_BINDING bind[] = {{L"Progress", set_progress, get_progress}, {L"Weg", set_way, NULL}};
    const D2D1_PROPERTY_BINDING wrong[] = {{L"Fehlt", set_progress, get_progress}};
    ID2D1Effect *own = NULL;
    HRESULT early = dc->CreateEffect(CLSID_Blende, &own);
    HRESULT r1 = f->RegisterEffectFromString(CLSID_Blende, XML, wrong, 1, create), r2 = f->RegisterEffectFromString(CLSID_Blende, XML, bind, 2, create);
    UINT32 many = 0, all = 0;
    f->GetRegisteredEffects(NULL, 0, &many, &all);
    CLSID *list = new CLSID[all];
    f->GetRegisteredEffects(list, all, &many, &all);
    bool found = false;
    for (UINT32 i = 0; i < many; i++) found |= is(list[i], CLSID_Blende);
    delete[] list;
    printf("unbekannt %#lx, angemeldet %#lx %#lx, gelistet %d\n", (ul)early, (ul)r1, (ul)r2, found);
    own = effect(CLSID_Blende);
    float half = .5f, now = 0;
    own->SetInput(0, rb);
    printf("ohne zweites bild %d", FAILED(draw(own)));
    own->SetInput(1, gw);
    HRESULT s = own->SetValueByName(L"Progress", (const BYTE *)&half, 4);
    own->GetValue(own->GetPropertyIndex(L"Progress"), (BYTE *)&now, 4);
    printf(", anteil %#lx %g", (ul)s, now);
    printf(", gemischt %#lx", (ul)draw(own));
    see("links", 1, 1, 0xFF808000);
    see("rechts", 6, 1, 0xFF8080FF);
    const int way = 20;
    set(own, own->GetPropertyIndex(L"Weg"), way);
    half = 1;
    set(own, own->GetPropertyIndex(L"Progress"), half);
    printf(", verschoben %#lx", (ul)draw(own));
    see("leer", 1, 1, 0xFFFFFFFF);
    see("gruen", 20, 7, 0xFF00FF00);
    see("unten", 20, 8, 0xFFFFFFFF);
    printf("\n");

    /* Ein Kreis aus Effekten */
    blur->SetInputEffect(0, blur);
    hr = draw(blur);
    blur->SetInput(0, NULL);
    printf("kreis %#lx, danach %#lx\n", (ul)hr, (ul)draw(flood));

    IUnknown *end[] = {own, both, shift, shadow, blur, tile, affine, matrix, crop, flood, rb, gw};
    ul left = 0;
    for (IUnknown *u : end) left += u->Release();
    HRESULT weg = f->UnregisterEffect(CLSID_Blende);
    dc->Release();
    left += rt->Release();
    left += f->Release();
    printf("abgemeldet %#lx, uebrig %lu, eigene %d, bild %ld offen %d\n", (ul)weg, left, alive, target.refs, target.open);
    return 0;
}
