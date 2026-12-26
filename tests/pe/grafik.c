/* Grafik ohne Grafikkarte: das Software-Gerät von Direct3D 10 mit eigenen Shadern, Direct2D auf einer
 * DXGI-Fläche, einem WIC-Bild und einem GDI-Gerätekontext, dazu die Bild-Bibliothek (WIC) */
#define COBJMACROS
#define INITGUID
#define CINTERFACE
#include <windows.h>
#include <d3d10_1.h>
#include <d2d1_1.h>
#include <dwrite.h>
#include <wincodec.h>
#include <stdio.h>

/* Methoden, die eine Struktur liefern, schreiben sie wie in C++ über einen versteckten Zeiger. */
#define SLOT(o, n) ((*(void ***)(o))[n])

#define FREE(o) IUnknown_Release((IUnknown *)(o))

static const BYTE png[] = {
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00,
    0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0xf4, 0x22, 0x7f, 0x8a, 0x00, 0x00, 0x00,
    0x0f, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0x08, 0x1b, 0x00, 0x10, 0x79,
    0x03, 0x7e, 0x7d, 0x63, 0xce, 0xd7, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
};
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

/* ---- Shader von Hand: DXBC-Behälter mit ISGN, OSGN und SHDR ---- */
static DWORD vs_code[] = {
    0x00010040, 0,                                  /* vs_4_0, Länge */
    0x0300005F, 0x001010F2, 0,                      /* dcl_input v0.xyzw */
    0x0300005F, 0x00101032, 1,                      /* dcl_input v1.xy */
    0x04000067, 0x001020F2, 0, 1,                   /* dcl_output_siv o0.xyzw, position */
    0x03000065, 0x00102032, 1,                      /* dcl_output o1.xy */
    0x05000036, 0x001020F2, 0, 0x00101E46, 0,       /* mov o0, v0 */
    0x05000036, 0x00102032, 1, 0x00101046, 1,       /* mov o1.xy, v1.xyxx */
    0x0100003E,                                     /* ret */
};
static DWORD ps_code[] = {
    0x00000040, 0,                                  /* ps_4_0 */
    0x0300005A, 0x00106000, 0,                      /* dcl_sampler s0 */
    0x04001858, 0x00107000, 0, 0x00005555,          /* dcl_resource_texture2d t0 */
    0x03001062, 0x00101032, 1,                      /* dcl_input_ps linear v1.xy */
    0x03000065, 0x001020F2, 0,                      /* dcl_output o0 */
    0x09000045, 0x001020F2, 0, 0x00101046, 1, 0x00107E46, 0, 0x00106000, 0, /* sample o0, v1, t0, s0 */
    0x0100003E,
};
typedef struct { const char *name; DWORD system, reg, mask; } sem_t;
static DWORD box[256];
static DWORD part(DWORD at, const char *tag, const sem_t *s, int n) {
    BYTE *b = (BYTE *)box + at, *d = b + 8;
    DWORD text = 8 + 24 * n;
    memcpy(b, tag, 4);
    memset(d, 0, 256);
    ((DWORD *)d)[0] = n;
    ((DWORD *)d)[1] = 8;
    for (int i = 0; i < n; i++) {
        DWORD e[6] = {text, 0, s[i].system, 3, s[i].reg, s[i].mask | s[i].mask << 8};
        memcpy(d + 8 + 24 * i, e, 24);
        strcpy((char *)d + text, s[i].name);
        text += strlen(s[i].name) + 1;
    }
    text = (text + 3) & ~3;
    ((DWORD *)b)[1] = text;
    return at + 8 + text;
}
static DWORD container(const sem_t *in, int ni, const sem_t *out, int no, DWORD *code, DWORD n) {
    DWORD at = 44;
    memset(box, 0, sizeof box);
    memcpy(box, "DXBC", 4);
    box[5] = 1;
    box[7] = 3;
    box[8] = at;
    box[9] = at = part(at, "ISGN", in, ni);
    box[10] = at = part(at, "OSGN", out, no);
    code[1] = n / 4;
    memcpy((BYTE *)box + at, "SHDR", 4);
    memcpy((BYTE *)box + at + 4, &n, 4);
    memcpy((BYTE *)box + at + 8, code, n);
    return box[6] = at + 8 + n;
}

static ID3D10Device1 *dev;
static ID3D10Texture2D *texture(UINT w, UINT h, DXGI_FORMAT f, D3D10_USAGE usage, UINT bind, UINT cpu, const void *data, UINT pitch) {
    D3D10_TEXTURE2D_DESC d = {w, h, 1, 1, f, {1, 0}, usage, bind, cpu, 0};
    D3D10_SUBRESOURCE_DATA s = {data, pitch, 0};
    ID3D10Texture2D *t = NULL;
    HRESULT hr = ID3D10Device1_CreateTexture2D(dev, &d, data ? &s : NULL, &t);
    if (FAILED(hr)) printf("textur %#lx\n", hr);
    return t;
}
/* Punkte über eine Zwischentextur lesen */
static DWORD px[32][32];
static void read_back(ID3D10Texture2D *t) {
    ID3D10Texture2D *copy = texture(32, 32, DXGI_FORMAT_B8G8R8A8_UNORM, D3D10_USAGE_STAGING, 0, D3D10_CPU_ACCESS_READ, NULL, 0);
    ID3D10Device1_CopyResource(dev, (ID3D10Resource *)copy, (ID3D10Resource *)t);
    D3D10_MAPPED_TEXTURE2D m;
    if (SUCCEEDED(ID3D10Texture2D_Map(copy, 0, D3D10_MAP_READ, 0, &m))) {
        for (int y = 0; y < 32; y++) memcpy(px[y], (BYTE *)m.pData + y * m.RowPitch, 128);
        ID3D10Texture2D_Unmap(copy, 0);
    }
    ID3D10Texture2D_Release(copy);
}
static BOOL near_to(DWORD a, DWORD b) {
    for (int i = 0; i < 32; i += 8)
        if (abs((int)(a >> i & 255) - (int)(b >> i & 255)) > 2) return FALSE;
    return TRUE;
}
#define SEE(name, x, y, want) \
    do { \
        if (near_to(px[y][x], want)) printf(" %s", name); \
        else printf(" %s=%08lx", name, px[y][x]); \
    } while (0)

static ID3D10Texture2D *target;
static void d3d(void) {
    HMODULE m = LoadLibraryA("d3d10_1.dll");
    HRESULT(WINAPI * create)
    (IDXGIAdapter *, D3D10_DRIVER_TYPE, HMODULE, UINT, D3D10_FEATURE_LEVEL1, UINT, ID3D10Device1 **) =
        (void *)GetProcAddress(m, "D3D10CreateDevice1");
    HRESULT hw = create(NULL, D3D10_DRIVER_TYPE_HARDWARE, NULL, 0, D3D10_FEATURE_LEVEL_10_1, D3D10_1_SDK_VERSION, &dev);
    HRESULT hr = create(NULL, D3D10_DRIVER_TYPE_WARP, NULL, D3D10_CREATE_DEVICE_BGRA_SUPPORT, D3D10_FEATURE_LEVEL_10_1, D3D10_1_SDK_VERSION, &dev);
    printf("karte %#lx, prozessor %#lx stufe %x\n", hw, hr, ID3D10Device1_GetFeatureLevel(dev));

    target = texture(32, 32, DXGI_FORMAT_B8G8R8A8_UNORM, D3D10_USAGE_DEFAULT, D3D10_BIND_RENDER_TARGET | D3D10_BIND_SHADER_RESOURCE, 0, NULL, 0);
    static const DWORD four[4] = {0xFFFF0000, 0xFF00FF00, 0xFF0000FF, 0xFFFFFFFF};
    ID3D10Texture2D *t = texture(2, 2, DXGI_FORMAT_B8G8R8A8_UNORM, D3D10_USAGE_DEFAULT, D3D10_BIND_SHADER_RESOURCE, 0, four, 8);
    ID3D10RenderTargetView *rtv = NULL;
    ID3D10ShaderResourceView *srv = NULL;
    HRESULT a = ID3D10Device1_CreateRenderTargetView(dev, (ID3D10Resource *)target, NULL, &rtv);
    HRESULT b = ID3D10Device1_CreateShaderResourceView(dev, (ID3D10Resource *)t, NULL, &srv);

    static const sem_t vin[] = {{"POSITION", 0, 0, 15}, {"TEXCOORD", 0, 1, 3}}, vout[] = {{"SV_POSITION", 1, 0, 15}, {"TEXCOORD", 0, 1, 3}},
                       pout[] = {{"SV_TARGET", 0, 0, 15}};
    DWORD n = container(vin, 2, vout, 2, vs_code, sizeof vs_code);
    ID3D10VertexShader *vs = NULL;
    HRESULT c = ID3D10Device1_CreateVertexShader(dev, box, n, &vs);
    static const D3D10_INPUT_ELEMENT_DESC el[] = {
        {"POSITION", 0, DXGI_FORMAT_R32G32_FLOAT, 0, 0, D3D10_INPUT_PER_VERTEX_DATA, 0},
        {"TEXCOORD", 0, DXGI_FORMAT_R32G32_FLOAT, 0, 8, D3D10_INPUT_PER_VERTEX_DATA, 0},
    };
    ID3D10InputLayout *layout = NULL;
    HRESULT d = ID3D10Device1_CreateInputLayout(dev, el, 2, box, n, &layout);
    n = container(vout, 2, pout, 1, ps_code, sizeof ps_code);
    ID3D10PixelShader *ps = NULL;
    HRESULT e = ID3D10Device1_CreatePixelShader(dev, box, n, &ps);
    HRESULT kaputt = ID3D10Device1_CreatePixelShader(dev, box, 40, &(ID3D10PixelShader *){NULL});
    printf("ansichten %#lx %#lx, shader %#lx %#lx %#lx, kaputt abgelehnt %d\n", a, b, c, d, e, FAILED(kaputt));

    /* Rechteck über das mittlere Viertel, Textur 2 x 2 */
    static const float quad[4][4] = {{-.5f, .5f, 0, 0}, {.5f, .5f, 1, 0}, {-.5f, -.5f, 0, 1}, {.5f, -.5f, 1, 1}};
    D3D10_BUFFER_DESC bd = {sizeof quad, D3D10_USAGE_DEFAULT, D3D10_BIND_VERTEX_BUFFER, 0, 0};
    D3D10_SUBRESOURCE_DATA init = {quad, 0, 0};
    ID3D10Buffer *vb = NULL;
    ID3D10Device1_CreateBuffer(dev, &bd, &init, &vb);
    D3D10_SAMPLER_DESC sd = {D3D10_FILTER_MIN_MAG_MIP_POINT, D3D10_TEXTURE_ADDRESS_CLAMP, D3D10_TEXTURE_ADDRESS_CLAMP, D3D10_TEXTURE_ADDRESS_CLAMP, 0, 1, D3D10_COMPARISON_NEVER, {0}, 0, 1000};
    ID3D10SamplerState *sampler = NULL;
    ID3D10Device1_CreateSamplerState(dev, &sd, &sampler);
    UINT stride = 16, offset = 0;
    D3D10_VIEWPORT vp = {0, 0, 32, 32, 0, 1};
    const float grey[4] = {.5f, .5f, .5f, 1};
    ID3D10Device1_ClearRenderTargetView(dev, rtv, grey);
    ID3D10Device1_OMSetRenderTargets(dev, 1, &rtv, NULL);
    ID3D10Device1_RSSetViewports(dev, 1, &vp);
    ID3D10Device1_IASetInputLayout(dev, layout);
    ID3D10Device1_IASetPrimitiveTopology(dev, D3D10_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
    ID3D10Device1_IASetVertexBuffers(dev, 0, 1, &vb, &stride, &offset);
    ID3D10Device1_VSSetShader(dev, vs);
    ID3D10Device1_PSSetShader(dev, ps);
    ID3D10Device1_PSSetShaderResources(dev, 0, 1, &srv);
    ID3D10Device1_PSSetSamplers(dev, 0, 1, &sampler);
    ID3D10Device1_Draw(dev, 4, 0);
    read_back(target);
    printf("dreiecke");
    SEE("grund", 7, 7, 0xFF808080);
    SEE("rot", 8, 8, 0xFFFF0000);
    SEE("gruen", 23, 8, 0xFF00FF00);
    SEE("blau", 8, 23, 0xFF0000FF);
    SEE("weiss", 23, 23, 0xFFFFFFFF);
    SEE("rand", 24, 24, 0xFF808080);
    printf("\n");
    ID3D10Device1_ClearState(dev);
    ID3D10Buffer_Release(vb);
    ID3D10SamplerState_Release(sampler);
    ID3D10InputLayout_Release(layout);
    ID3D10VertexShader_Release(vs);
    ID3D10PixelShader_Release(ps);
    ID3D10RenderTargetView_Release(rtv);
    ID3D10ShaderResourceView_Release(srv);
    printf("textur frei %lu\n", ID3D10Texture2D_Release(t));
}

/* ---- Direct2D ---- */
static const D2D1_COLOR_F red = {1, 0, 0, 1}, green = {0, 1, 0, 1}, blue = {0, 0, 1, 1}, white = {1, 1, 1, 1};
static const D2D1_MATRIX_3X2_F one = {{{1, 0, 0, 1, 0, 0}}};
static ID2D1Factory1 *f2d;

static void shapes(ID2D1RenderTarget *rt) {
    ID2D1SolidColorBrush *r = NULL, *g = NULL, *half = NULL;
    D2D1_BRUSH_PROPERTIES bp = {.5f, one};
    ID2D1RenderTarget_CreateSolidColorBrush(rt, &red, NULL, &r);
    ID2D1RenderTarget_CreateSolidColorBrush(rt, &green, NULL, &g);
    ID2D1RenderTarget_CreateSolidColorBrush(rt, &blue, &bp, &half);
    ID2D1RenderTarget_BeginDraw(rt);
    ID2D1RenderTarget_Clear(rt, &white);
    D2D1_RECT_F a = {2, 2, 10, 10}, b = {6, 6, 10.5f, 14};
    ID2D1RenderTarget_FillRectangle(rt, &a, (ID2D1Brush *)r);
    ID2D1RenderTarget_FillRectangle(rt, &b, (ID2D1Brush *)half);
    D2D1_ELLIPSE e = {{24, 8}, 6, 6};
    ID2D1RenderTarget_FillEllipse(rt, &e, (ID2D1Brush *)g);
    D2D1_POINT_2F p = {2, 20}, q = {14, 20};
    ID2D1RenderTarget_DrawLine(rt, p, q, (ID2D1Brush *)r, 2, NULL);
    /* Gespiegelt und verschoben, dazu eine Beschneidung */
    D2D1_MATRIX_3X2_F m = {{{0, 1, -1, 0, 30, 18}}};
    D2D1_RECT_F clip = {0, 0, 4, 20}, c = {0, 0, 10, 10};
    ID2D1RenderTarget_SetTransform(rt, &m);
    ID2D1RenderTarget_PushAxisAlignedClip(rt, &clip, D2D1_ANTIALIAS_MODE_ALIASED);
    ID2D1RenderTarget_FillRectangle(rt, &c, (ID2D1Brush *)g);
    ID2D1RenderTarget_PopAxisAlignedClip(rt);
    ID2D1RenderTarget_SetTransform(rt, &one);
    HRESULT hr = ID2D1RenderTarget_EndDraw(rt, NULL, NULL);
    printf("%#lx", hr);
    FREE(r);
    FREE(g);
    FREE(half);
}
static void see_shapes(void) {
    SEE("rot", 3, 3, 0xFFFF0000);
    SEE("gemischt", 8, 8, 0xFF7F007F);
    SEE("halb", 8, 12, 0xFF7F7FFF);
    SEE("kante", 10, 12, 0xFFBFBFFF);
    SEE("kreis", 24, 8, 0xFF00FF00);
    SEE("neben", 18, 2, 0xFFFFFFFF);
    SEE("strich", 8, 19, 0xFFFF0000);
    SEE("darunter", 8, 21, 0xFFFFFFFF);
    SEE("gedreht", 25, 20, 0xFF00FF00);
    SEE("beschnitten", 25, 23, 0xFFFFFFFF);
    printf("\n");
}

static void more(ID2D1DeviceContext *dc) {
    ID2D1RenderTarget *rt = (ID2D1RenderTarget *)dc;
    ID2D1SolidColorBrush *r = NULL;
    ID2D1RenderTarget_CreateSolidColorBrush(rt, &red, NULL, &r);
    /* Eigener Umriss: Viertelkreis mit Bogen, Ecke bei (2, 2) */
    ID2D1PathGeometry *path = NULL;
    ID2D1GeometrySink *sink = NULL;
    ID2D1Factory_CreatePathGeometry((ID2D1Factory *)f2d, &path);
    ID2D1PathGeometry_Open(path, &sink);
    D2D1_POINT_2F corner = {2, 2}, right = {12, 2};
    D2D1_ARC_SEGMENT arc = {{2, 12}, {10, 10}, 0, D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1_ARC_SIZE_SMALL};
    ID2D1GeometrySink_BeginFigure(sink, corner, D2D1_FIGURE_BEGIN_FILLED);
    ID2D1GeometrySink_AddLine(sink, right);
    ID2D1GeometrySink_AddArc(sink, &arc);
    ID2D1GeometrySink_EndFigure(sink, D2D1_FIGURE_END_CLOSED);
    HRESULT hr = ID2D1GeometrySink_Close(sink);
    FREE(sink);
    float area = 0;
    BOOL in = 0, out = 1;
    UINT32 figures = 0;
    D2D1_RECT_F bounds;
    D2D1_POINT_2F i = {8, 8}, o = {11, 11};
    HRESULT(WINAPI * compute)(void *, const D2D1_MATRIX_3X2_F *, float, float *) = SLOT(path, 13);
    HRESULT(WINAPI * contains)(void *, D2D1_POINT_2F, const D2D1_MATRIX_3X2_F *, float, BOOL *) = SLOT(path, 7);
    HRESULT(WINAPI * get_bounds)(void *, const D2D1_MATRIX_3X2_F *, D2D1_RECT_F *) = SLOT(path, 4);
    compute(path, NULL, .01f, &area);
    contains(path, i, NULL, .25f, &in);
    contains(path, o, NULL, .25f, &out);
    get_bounds(path, NULL, &bounds);
    ID2D1PathGeometry_GetFigureCount(path, &figures);
    printf("umriss %#lx flaeche %.1f drin %d draussen %d figuren %u bis %.1f %.1f\n", hr, area, in, !out, figures, bounds.right, bounds.bottom);

    /* Farbverlauf, Bildpinsel, Ebene mit halber Deckkraft */
    D2D1_GRADIENT_STOP stops[2] = {{0, {0, 0, 0, 1}}, {1, {1, 1, 1, 1}}};
    ID2D1GradientStopCollection *list = NULL;
    ID2D1LinearGradientBrush *grad = NULL;
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES lp = {{16, 0}, {32, 0}};
    rt->lpVtbl->CreateGradientStopCollection(rt, stops, 2, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP, &list);
    ID2D1RenderTarget_CreateLinearGradientBrush(rt, &lp, NULL, list, &grad);
    static const DWORD two[2] = {0xFFFF0000, 0xFF0000FF};
    D2D1_SIZE_U size = {2, 1};
    D2D1_BITMAP_PROPERTIES prop = {{DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED}, 96, 96};
    ID2D1Bitmap *bitmap = NULL;
    HRESULT hb = ID2D1RenderTarget_CreateBitmap(rt, size, two, 8, &prop, &bitmap);
    D2D1_BITMAP_BRUSH_PROPERTIES wrap = {D2D1_EXTEND_MODE_WRAP, D2D1_EXTEND_MODE_WRAP, D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR};
    ID2D1BitmapBrush *tile = NULL;
    rt->lpVtbl->CreateBitmapBrush(rt, bitmap, &wrap, NULL, &tile);
    ID2D1Layer *layer = NULL;
    ID2D1RenderTarget_CreateLayer(rt, NULL, &layer);

    ID2D1RenderTarget_BeginDraw(rt);
    ID2D1RenderTarget_Clear(rt, &white);
    ID2D1RenderTarget_FillGeometry(rt, (ID2D1Geometry *)path, (ID2D1Brush *)r, NULL);
    D2D1_RECT_F gr = {16, 0, 32, 8}, tr = {0, 16, 8, 24}, br = {16, 16, 32, 24}, all = {0, 0, 32, 32};
    ID2D1RenderTarget_FillRectangle(rt, &gr, (ID2D1Brush *)grad);
    ID2D1RenderTarget_FillRectangle(rt, &tr, (ID2D1Brush *)tile);
    ID2D1RenderTarget_DrawBitmap(rt, bitmap, &br, 1, D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, NULL);
    D2D1_LAYER_PARAMETERS lay = {{0, 26, 32, 32}, NULL, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, one, .5f, NULL, D2D1_LAYER_OPTIONS_NONE};
    ID2D1RenderTarget_PushLayer(rt, &lay, layer);
    ID2D1RenderTarget_FillRectangle(rt, &all, (ID2D1Brush *)r);
    ID2D1RenderTarget_FillRectangle(rt, &all, (ID2D1Brush *)r); /* zweimal: innerhalb der Ebene deckend */
    ID2D1RenderTarget_PopLayer(rt);
    hr = ID2D1RenderTarget_EndDraw(rt, NULL, NULL);
    read_back(target);
    printf("bild %#lx, gemalt %#lx", hb, hr);
    SEE("bogen", 7, 7, 0xFFFF0000);
    SEE("ausserhalb", 11, 11, 0xFFFFFFFF);
    SEE("verlauf", 24, 4, 0xFF888888);
    SEE("kachel", 6, 20, 0xFFFF0000);
    SEE("kachel", 7, 20, 0xFF0000FF);
    SEE("links", 20, 20, 0xFFFF0000);
    SEE("rechts", 28, 20, 0xFF0000FF);
    SEE("ebene", 16, 29, 0xFFFF7F7F);
    SEE("davor", 16, 25, 0xFFFFFFFF);
    printf("\n");

    /* Fehler kommen erst bei EndDraw an, mit den Marken des Aufrufs */
    D2D1_TAG t1 = 0, t2 = 0;
    ID2D1RenderTarget_BeginDraw(rt);
    ID2D1RenderTarget_SetTags(rt, 7, 0x100000009ull);
    ID2D1RenderTarget_PopLayer(rt);
    ID2D1RenderTarget_SetTags(rt, 1, 2);
    hr = ID2D1RenderTarget_EndDraw(rt, &t1, &t2);
    printf("fehler %#lx marken %llu %llx, danach %#lx\n", hr, t1, t2, ID2D1RenderTarget_Flush(rt, NULL, NULL));
    FREE(layer);
    FREE(tile);
    FREE(bitmap);
    FREE(grad);
    FREE(list);
    FREE(path);
    FREE(r);
}

/* Ein Kreis in Dreiecke zerlegt und als Netz gemalt; mit Glättung lehnt Direct2D das ab */
static void mesh(ID2D1DeviceContext *dc) {
    ID2D1RenderTarget *rt = (ID2D1RenderTarget *)dc;
    ID2D1SolidColorBrush *g = NULL;
    ID2D1EllipseGeometry *circle = NULL;
    ID2D1Mesh *net = NULL;
    ID2D1TessellationSink *sink = NULL, *again = NULL;
    D2D1_ELLIPSE e = {{16, 16}, 8, 8};
    ID2D1Factory_CreateEllipseGeometry((ID2D1Factory *)f2d, &e, &circle);
    ID2D1RenderTarget_CreateSolidColorBrush(rt, &green, NULL, &g);
    HRESULT hr = ((HRESULT(WINAPI *)(void *, ID2D1Mesh **))SLOT(rt, 14))(rt, &net);
    HRESULT(WINAPI * open)(void *, ID2D1TessellationSink **) = SLOT(net, 4);
    HRESULT opened = open(net, &sink), twice = open(net, &again);
    HRESULT cut = ((HRESULT(WINAPI *)(void *, const D2D1_MATRIX_3X2_F *, float, void *))SLOT(circle, 10))(circle, NULL, .1f, sink);
    HRESULT closed = ((HRESULT(WINAPI *)(void *))SLOT(sink, 4))(sink);
    void(WINAPI * fill)(void *, void *, void *) = SLOT(rt, 24);
    ID2D1RenderTarget_BeginDraw(rt);
    ID2D1RenderTarget_Clear(rt, &white);
    ID2D1RenderTarget_SetAntialiasMode(rt, D2D1_ANTIALIAS_MODE_ALIASED);
    fill(rt, net, g);
    HRESULT drawn = ID2D1RenderTarget_EndDraw(rt, NULL, NULL);
    printf("netz %#lx %#lx zweimal %d zerlegt %#lx %#lx gemalt %#lx", hr, opened, FAILED(twice), cut, closed, drawn);
    read_back(target);
    SEE("mitte", 16, 16, 0xFF00FF00);
    SEE("rand", 9, 16, 0xFF00FF00);
    SEE("ecke", 9, 9, 0xFFFFFFFF);
    ID2D1RenderTarget_SetAntialiasMode(rt, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    ID2D1RenderTarget_BeginDraw(rt);
    fill(rt, net, g);
    printf(" geglaettet abgelehnt %d\n", FAILED(ID2D1RenderTarget_EndDraw(rt, NULL, NULL)));
    FREE(sink);
    FREE(net);
    FREE(circle);
    FREE(g);
}

static void d2d(void) {
    HMODULE m = LoadLibraryA("d2d1.dll");
    HRESULT(WINAPI * create)(D2D1_FACTORY_TYPE, REFIID, const D2D1_FACTORY_OPTIONS *, void **) = (void *)GetProcAddress(m, "D2D1CreateFactory");
    HRESULT hr = create(D2D1_FACTORY_TYPE_SINGLE_THREADED, &IID_ID2D1Factory1, NULL, (void **)&f2d);
    IDXGIDevice *dxgi = NULL;
    ID2D1Device *d = NULL;
    ID2D1DeviceContext *dc = NULL;
    ID3D10Device1_QueryInterface(dev, &IID_IDXGIDevice, (void **)&dxgi);
    HRESULT a = ID2D1Factory1_CreateDevice(f2d, dxgi, &d);
    HRESULT b = ID2D1Device_CreateDeviceContext(d, D2D1_DEVICE_CONTEXT_OPTIONS_NONE, &dc);
    IDXGISurface *surface = NULL;
    ID3D10Texture2D_QueryInterface(target, &IID_IDXGISurface, (void **)&surface);
    D2D1_BITMAP_PROPERTIES1 p = {{DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED}, 96, 96, D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW, NULL};
    ID2D1Bitmap1 *image = NULL;
    HRESULT c = ID2D1DeviceContext_CreateBitmapFromDxgiSurface(dc, surface, &p, &image);
    ID2D1DeviceContext_SetTarget(dc, (ID2D1Image *)image);
    D2D1_SIZE_F size = {0, 0};
    ((D2D1_SIZE_F *(WINAPI *)(void *, D2D1_SIZE_F *))SLOT(dc, 53))(dc, &size);
    printf("fabrik %#lx geraet %#lx kontext %#lx ziel %#lx %gx%g\n", hr, a, b, c, size.width, size.height);
    printf("formen ");
    shapes((ID2D1RenderTarget *)dc);
    read_back(target);
    see_shapes();
    more(dc);
    mesh(dc);
    ID2D1DeviceContext_SetTarget(dc, NULL);
    FREE(image);
    FREE(surface);
    ULONG left = FREE(dc);
    FREE(d);
    FREE(dxgi);
    printf("frei %lu\n", left);

    /* In einen Gerätekontext von GDI, der vorher schon etwas enthält */
    HDC mem = CreateCompatibleDC(NULL);
    BITMAPINFO bi = {{sizeof(BITMAPINFOHEADER), 32, -32, 1, 32}};
    DWORD *bits = NULL;
    HBITMAP bmp = CreateDIBSection(mem, &bi, DIB_RGB_COLORS, (void **)&bits, NULL, 0);
    SelectObject(mem, bmp);
    PatBlt(mem, 0, 0, 32, 32, WHITENESS);
    D2D1_RENDER_TARGET_PROPERTIES rp = {D2D1_RENDER_TARGET_TYPE_DEFAULT, {DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_IGNORE}};
    ID2D1DCRenderTarget *gdi = NULL;
    hr = ID2D1Factory_CreateDCRenderTarget((ID2D1Factory *)f2d, &rp, &gdi);
    RECT rc = {4, 4, 20, 20};
    HRESULT bind = ID2D1DCRenderTarget_BindDC(gdi, mem, &rc);
    ID2D1SolidColorBrush *br = NULL;
    ID2D1RenderTarget *rt = (ID2D1RenderTarget *)gdi;
    ID2D1RenderTarget_CreateSolidColorBrush(rt, &blue, NULL, &br);
    D2D1_RECT_F q = {0, 0, 8, 8};
    ID2D1RenderTarget_BeginDraw(rt);
    ID2D1RenderTarget_FillRectangle(rt, &q, (ID2D1Brush *)br);
    ID2D1RenderTarget_EndDraw(rt, NULL, NULL);
    printf("gdi %#lx %#lx blau %d weiss %d\n", hr, bind, GetPixel(mem, 5, 5) == RGB(0, 0, 255), GetPixel(mem, 15, 15) == RGB(255, 255, 255));
    FREE(br);
    FREE(gdi);
}

/* Ein großes „H“ mit DirectWrite: links und rechts ein Balken, dazwischen oben und unten nichts */
static void letter(void) {
    HMODULE m = LoadLibraryA("dwrite.dll");
    HRESULT(WINAPI * create)(DWRITE_FACTORY_TYPE, REFIID, IUnknown **) = (void *)GetProcAddress(m, "DWriteCreateFactory");
    IDWriteFactory *f = NULL;
    IDWriteFontCollection *c = NULL;
    IDWriteFontFamily *family = NULL;
    IDWriteFont *font = NULL;
    IDWriteFontFace *face = NULL;
    UINT32 i = 0;
    BOOL there = FALSE;
    create(DWRITE_FACTORY_TYPE_SHARED, &IID_IDWriteFactory, (IUnknown **)&f);
    IDWriteFactory_GetSystemFontCollection(f, &c, FALSE);
    IDWriteFontCollection_FindFamilyName(c, L"DejaVu Sans", &i, &there);
    if (!there) {
        printf("schrift fehlt\n");
        return;
    }
    IDWriteFontCollection_GetFontFamily(c, i, &family);
    IDWriteFontFamily_GetFirstMatchingFont(family, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, &font);
    IDWriteFont_CreateFontFace(font, &face);
    IWICImagingFactory *w = NULL;
    IWICBitmap *bitmap = NULL;
    ID2D1RenderTarget *rt = NULL;
    ID2D1SolidColorBrush *b = NULL;
    CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER, &IID_IWICImagingFactory, (void **)&w);
    IWICImagingFactory_CreateBitmap(w, 32, 32, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad, &bitmap);
    D2D1_RENDER_TARGET_PROPERTIES rp = {D2D1_RENDER_TARGET_TYPE_DEFAULT, {0, 0}, 0, 0, 0, 0};
    ID2D1Factory_CreateWicBitmapRenderTarget((ID2D1Factory *)f2d, bitmap, &rp, &rt);
    ID2D1RenderTarget_CreateSolidColorBrush(rt, &blue, NULL, &b);
    UINT32 letter = 'H';
    UINT16 glyph = 0;
    IDWriteFontFace_GetGlyphIndices(face, &letter, 1, &glyph);
    DWRITE_GLYPH_RUN run = {face, 40, 1, &glyph, NULL, NULL, FALSE, 0};
    D2D1_POINT_2F at = {0, 30};
    ID2D1RenderTarget_BeginDraw(rt);
    ID2D1RenderTarget_DrawGlyphRun(rt, at, &run, (ID2D1Brush *)b, DWRITE_MEASURING_MODE_NATURAL);
    HRESULT hr = ID2D1RenderTarget_EndDraw(rt, NULL, NULL);
    IWICBitmap_CopyPixels(bitmap, NULL, 128, 4096, (BYTE *)px);
    int bars = 0, on = 0;
    for (int x = 0; x < 32; x++) {
        int now = px[5][x] >> 24 > 128;
        bars += now && !on;
        on = now;
    }
    printf("schrift %#lx, balken %d, strich %d, darunter %d\n", hr, bars, px[14][14] >> 24 == 255, px[31][5] == 0);
    FREE(b);
    FREE(rt);
    FREE(bitmap);
    FREE(w);
    FREE(face);
    FREE(font);
    FREE(family);
    FREE(c);
    FREE(f);
}

/* ---- WIC ---- */
static HRESULT open(IWICImagingFactory *f, const BYTE *data, UINT n, IWICBitmapFrameDecode **frame, GUID *kind) {
    IWICStream *s = NULL;
    IWICBitmapDecoder *d = NULL;
    IWICImagingFactory_CreateStream(f, &s);
    IWICStream_InitializeFromMemory(s, (BYTE *)data, n);
    HRESULT hr = IWICImagingFactory_CreateDecoderFromStream(f, (IStream *)s, NULL, WICDecodeMetadataCacheOnDemand, &d);
    if (SUCCEEDED(hr)) {
        IWICBitmapDecoder_GetContainerFormat(d, kind);
        hr = IWICBitmapDecoder_GetFrame(d, 0, frame);
        IWICBitmapDecoder_Release(d);
    }
    IWICStream_Release(s);
    return hr;
}
static void wic(void) {
    IWICImagingFactory *f = NULL;
    HRESULT hr = CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER, &IID_IWICImagingFactory, (void **)&f);
    IWICBitmapFrameDecode *frame = NULL;
    GUID kind, format;
    HRESULT a = open(f, png, sizeof png, &frame, &kind);
    UINT w = 0, h = 0;
    IWICBitmapFrameDecode_GetSize(frame, &w, &h);
    IWICBitmapFrameDecode_GetPixelFormat(frame, &format);
    IWICFormatConverter *conv = NULL;
    IWICImagingFactory_CreateFormatConverter(f, &conv);
    HRESULT early = IWICFormatConverter_GetSize(conv, &w, &h);
    HRESULT b = IWICFormatConverter_Initialize(conv, (IWICBitmapSource *)frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, NULL, 0, WICBitmapPaletteTypeCustom);
    DWORD out[2] = {0, 0};
    HRESULT c = IWICFormatConverter_CopyPixels(conv, NULL, 8, 8, (BYTE *)out);
    HRESULT small = IWICFormatConverter_CopyPixels(conv, NULL, 8, 7, (BYTE *)out);
    printf("wic %#lx, png %#lx %ux%u %d %d, zu frueh %#lx, umgerechnet %#lx %#lx %08lx %08lx, zu klein %#lx\n", hr, a, w, h,
           IsEqualGUID(&kind, &GUID_ContainerFormatPng), IsEqualGUID(&format, &GUID_WICPixelFormat32bppBGRA), early, b, c, out[0], out[1], small);
    IWICBitmapFrameDecode_Release(frame);
    IWICFormatConverter_Release(conv);

    BYTE gray[4] = {0};
    WICRect at = {0, 0, 1, 1};
    a = open(f, gif, sizeof gif, &frame, &kind);
    IWICBitmapFrameDecode_CopyPixels(frame, &at, 4, 4, gray);
    printf("gif %#lx %d blau %d", a, IsEqualGUID(&kind, &GUID_ContainerFormatGif), gray[0] == 255 && gray[2] == 0);
    IWICBitmapFrameDecode_Release(frame);
    a = open(f, jpeg, sizeof jpeg, &frame, &kind);
    IWICBitmapFrameDecode_GetPixelFormat(frame, &format);
    IWICBitmapFrameDecode_GetSize(frame, &w, &h);
    IWICBitmapFrameDecode_CopyPixels(frame, &at, 4, 4, gray);
    printf(", jpeg %#lx %d %ux%u grau %d", a, IsEqualGUID(&kind, &GUID_ContainerFormatJpeg), w, h, abs(gray[0] - 200) < 4 && IsEqualGUID(&format, &GUID_WICPixelFormat8bppGray));
    IWICBitmapFrameDecode_Release(frame);
    printf(", unsinn %#lx\n", open(f, (const BYTE *)"kein Bild", 9, &frame, &kind));

    /* Direct2D malt in ein WIC-Bild, gelesen wird über die Sperre */
    IWICBitmap *bitmap = NULL;
    ID2D1RenderTarget *rt = NULL;
    IWICBitmapLock *lock = NULL;
    IWICImagingFactory_CreateBitmap(f, 32, 32, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad, &bitmap);
    D2D1_RENDER_TARGET_PROPERTIES rp = {D2D1_RENDER_TARGET_TYPE_DEFAULT, {0, 0}, 0, 0, 0, 0};
    hr = ID2D1Factory_CreateWicBitmapRenderTarget((ID2D1Factory *)f2d, bitmap, &rp, &rt);
    printf("wic-ziel %#lx ", hr);
    shapes(rt);
    UINT n = 0, stride = 0;
    BYTE *p = NULL;
    IWICBitmap_Lock(bitmap, NULL, WICBitmapLockRead, &lock);
    IWICBitmapLock_GetStride(lock, &stride);
    IWICBitmapLock_GetDataPointer(lock, &n, &p);
    for (int y = 0; y < 32; y++) memcpy(px[y], p + y * stride, 128);
    see_shapes();
    IWICBitmapLock_Release(lock);

    IWICBitmapScaler *scaler = NULL;
    IWICBitmapFlipRotator *turn = NULL;
    IWICBitmapClipper *clip = NULL;
    IWICImagingFactory_CreateBitmapScaler(f, &scaler);
    IWICImagingFactory_CreateBitmapFlipRotator(f, &turn);
    IWICImagingFactory_CreateBitmapClipper(f, &clip);
    WICRect cut = {2, 2, 4, 2};
    a = IWICBitmapClipper_Initialize(clip, (IWICBitmapSource *)bitmap, &cut);
    b = IWICBitmapFlipRotator_Initialize(turn, (IWICBitmapSource *)clip, WICBitmapTransformRotate90);
    c = IWICBitmapScaler_Initialize(scaler, (IWICBitmapSource *)turn, 1, 2, WICBitmapInterpolationModeFant);
    IWICBitmapFlipRotator_GetSize(turn, &w, &h);
    IWICBitmapScaler_CopyPixels(scaler, NULL, 4, 8, (BYTE *)out);
    printf("kette %#lx %#lx %#lx gedreht %ux%u, %08lx %08lx\n", a, b, c, w, h, out[0], out[1]);
    IWICBitmapScaler_Release(scaler);
    IWICBitmapFlipRotator_Release(turn);
    IWICBitmapClipper_Release(clip);
    /* Auch ein Ziel, dem niemand ein Gerät gab, hat eins */
    ID2D1DeviceContext *context = NULL;
    ID2D1Device *owner = NULL;
    ID2D1RenderTarget_QueryInterface(rt, &IID_ID2D1DeviceContext, (void **)&context);
    ((void(WINAPI *)(void *, ID2D1Device **))SLOT(context, 73))(context, &owner);
    printf("eigenes geraet %d\n", owner != NULL);
    if (owner) FREE(owner);
    FREE(context);
    FREE(rt);
    printf("bild frei %lu\n", IWICBitmap_Release(bitmap));
    IWICImagingFactory_Release(f);
}

int main(void) {
    CoInitialize(NULL);
    d3d();
    d2d();
    letter();
    wic();
    ID3D10Texture2D_Release(target);
    ULONG factory = FREE(f2d), device = ID3D10Device1_Release(dev);
    printf("am Ende %lu %lu\n", factory, device);
    return 0;
}
