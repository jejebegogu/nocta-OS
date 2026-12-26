/* Eingebettete Browser-Komponente (WebBrowser) in einem eigenen Fenster: Laden, Ereignisse, window.external, Maus, Tastatur,
   Bild und eine Weiterleitung auf eine Adresse, die nur das Programm versteht. Der Server steckt im Test. */
#define COBJMACROS
#define INITGUID
#include <windows.h>
#include <ole2.h>
#include <exdisp.h>
#include <exdispid.h>
#include <mshtml.h>
#include <mshtmhst.h>
#include <urlmon.h>
#include <stdio.h>

static const IID nothing;
static HWND top;
static IWebBrowser2 *web;
static int done, stop, clicked, keys, active, asked;
static char base[64];

static void utf8(const WCHAR *w, char *out, int n) {
    if (!w || !WideCharToMultiByte(CP_UTF8, 0, w, -1, out, n, NULL, NULL)) out[0] = 0;
}
/* Adresse ohne den wechselnden Anfang */
static const char *shorter(char *s) { return strncmp(s, base, strlen(base)) ? s : s + strlen(base); }

static ULONG STDMETHODCALLTYPE ref(void *t) { (void)t; return 1; }
static HRESULT STDMETHODCALLTYPE info_count(IDispatch *t, UINT *n) { (void)t; *n = 0; return S_OK; }
static HRESULT STDMETHODCALLTYPE info(IDispatch *t, UINT i, LCID l, ITypeInfo **o) { (void)t; (void)i; (void)l; *o = NULL; return DISP_E_BADINDEX; }

/* ---- window.external ---- */
static HRESULT STDMETHODCALLTYPE ext_query(IDispatch *t, REFIID id, void **o) {
    BOOL ok = IsEqualIID(id, &IID_IUnknown) || IsEqualIID(id, &IID_IDispatch);
    *o = ok ? t : NULL;
    return ok ? S_OK : E_NOINTERFACE;
}
static HRESULT STDMETHODCALLTYPE ext_ids(IDispatch *t, REFIID id, LPOLESTR *names, UINT n, LCID l, DISPID *out) {
    static const WCHAR *known[] = { L"Frage", L"Klick", L"Farbe", L"Taste" };
    (void)t; (void)id; (void)n; (void)l;
    for (int i = 0; i < 4; i++)
        if (!wcscmp(names[0], known[i])) { *out = i + 1; return S_OK; }
    *out = DISPID_UNKNOWN;
    return DISP_E_UNKNOWNNAME;
}
static HRESULT STDMETHODCALLTYPE ext_invoke(IDispatch *t, DISPID id, REFIID r, LCID l, WORD how, DISPPARAMS *p, VARIANT *res, EXCEPINFO *e, UINT *bad) {
    char s[100];
    (void)t; (void)l; (void)e; (void)bad;
    if (!IsEqualIID(r, &nothing)) return DISP_E_UNKNOWNINTERFACE;
    if (id == 1 && how & DISPATCH_METHOD) {
        utf8(V_BSTR(&p->rgvarg[0]), s, sizeof s);
        printf("Frage [%s] %u\n", s, p->cArgs);
        asked++;
        V_VT(res) = VT_BSTR;
        V_BSTR(res) = SysAllocString(L"Gr\u00fc\u00dfe");
    } else if (id == 2) {
        utf8(V_BSTR(&p->rgvarg[3]), s, sizeof s);
        printf("Klick [%s] %ld %d %g\n", s, V_I4(&p->rgvarg[2]), V_VT(&p->rgvarg[1]) == VT_BOOL && V_BOOL(&p->rgvarg[1]) == VARIANT_TRUE, V_R8(&p->rgvarg[0]));
        clicked = 1;
    } else if (id == 3 && how == DISPATCH_PROPERTYPUT) {
        utf8(V_BSTR(&p->rgvarg[0]), s, sizeof s);
        printf("Farbe [%s] %u %ld\n", s, p->cNamedArgs, p->rgdispidNamedArgs[0]);
    } else if (id == 3) {
        V_VT(res) = VT_I4;
        V_I4(res) = 5;
    } else if (id == 4) {
        keys++;
        return E_ACCESSDENIED;
    }
    return S_OK;
}
static IDispatchVtbl ext_v = { ext_query, (void *)ref, (void *)ref, info_count, info, ext_ids, ext_invoke };
static IDispatch ext = { &ext_v };

/* ---- Ereignisse ---- */
static HRESULT STDMETHODCALLTYPE ev_query(IDispatch *t, REFIID id, void **o) {
    BOOL ok = IsEqualIID(id, &IID_IUnknown) || IsEqualIID(id, &IID_IDispatch) || IsEqualIID(id, &DIID_DWebBrowserEvents2);
    *o = ok ? t : NULL;
    return ok ? S_OK : E_NOINTERFACE;
}
static HRESULT STDMETHODCALLTYPE ev_invoke(IDispatch *t, DISPID id, REFIID r, LCID l, WORD how, DISPPARAMS *p, VARIANT *res, EXCEPINFO *e, UINT *bad) {
    char s[200];
    VARIANT *a = p->rgvarg;
    int own;
    READYSTATE state;
    (void)t; (void)r; (void)l; (void)how; (void)res; (void)e; (void)bad;
    switch (id) {
    case DISPID_BEFORENAVIGATE2:
        utf8(V_BSTR(V_VARIANTREF(&a[5])), s, sizeof s);
        own = V_DISPATCH(&a[6]) == (IDispatch *)web;
        printf("vorher %s %u %d%s\n", shorter(s), p->cArgs, own, V_VT(V_VARIANTREF(&a[2])) == (VT_ARRAY | VT_UI1) ? " mit Daten" : "");
        if (!strncmp(s, "urn:", 4)) { *V_BOOLREF(&a[0]) = VARIANT_TRUE; stop = 1; }
        break;
    case DISPID_NAVIGATECOMPLETE2:
        utf8(V_BSTR(V_VARIANTREF(&a[0])), s, sizeof s);
        printf("steht %s\n", shorter(s));
        break;
    case DISPID_DOCUMENTCOMPLETE:
        utf8(V_BSTR(V_VARIANTREF(&a[0])), s, sizeof s);
        IWebBrowser2_get_ReadyState(web, &state);
        printf("fertig %s %d\n", shorter(s), state);
        done = 1;
        break;
    case DISPID_NAVIGATEERROR:
        printf("Fehler %lx\n", V_I4(V_VARIANTREF(&a[1])));
        break;
    }
    return S_OK;
}
static IDispatchVtbl ev_v = { ev_query, (void *)ref, (void *)ref, info_count, info, ext_ids, ev_invoke };
static IDispatch events = { &ev_v };

/* ---- Umgebung ---- */
static IOleClientSite site;
static IOleInPlaceSite place;
static IDocHostUIHandler ui;
static HRESULT query(REFIID id, void **o) {
    *o = NULL;
    if (IsEqualIID(id, &IID_IUnknown) || IsEqualIID(id, &IID_IOleClientSite)) *o = &site;
    if (IsEqualIID(id, &IID_IOleWindow) || IsEqualIID(id, &IID_IOleInPlaceSite)) *o = &place;
    if (IsEqualIID(id, &IID_IDocHostUIHandler)) *o = &ui;
    return *o ? S_OK : E_NOINTERFACE;
}
static HRESULT STDMETHODCALLTYPE site_query(IOleClientSite *t, REFIID id, void **o) { (void)t; return query(id, o); }
static HRESULT STDMETHODCALLTYPE site_save(IOleClientSite *t) { (void)t; return E_NOTIMPL; }
static HRESULT STDMETHODCALLTYPE site_moniker(IOleClientSite *t, DWORD a, DWORD b, IMoniker **o) { (void)t; (void)a; (void)b; *o = NULL; return E_NOTIMPL; }
static HRESULT STDMETHODCALLTYPE site_container(IOleClientSite *t, IOleContainer **o) { (void)t; *o = NULL; return E_NOINTERFACE; }
static HRESULT STDMETHODCALLTYPE site_show(IOleClientSite *t) { (void)t; return S_OK; }
static HRESULT STDMETHODCALLTYPE site_window(IOleClientSite *t, BOOL b) { (void)t; (void)b; return S_OK; }
static IOleClientSiteVtbl site_v = { site_query, (void *)ref, (void *)ref, site_save, site_moniker, site_container, site_show, site_window, site_save };
static IOleClientSite site = { &site_v };

static HRESULT STDMETHODCALLTYPE pl_query(IOleInPlaceSite *t, REFIID id, void **o) { (void)t; return query(id, o); }
static HRESULT STDMETHODCALLTYPE pl_window(IOleInPlaceSite *t, HWND *o) { (void)t; *o = top; return S_OK; }
static HRESULT STDMETHODCALLTYPE pl_bool(IOleInPlaceSite *t, BOOL b) { (void)t; (void)b; return S_OK; }
static HRESULT STDMETHODCALLTYPE pl_ok(IOleInPlaceSite *t) { (void)t; return S_OK; }
static HRESULT STDMETHODCALLTYPE pl_active(IOleInPlaceSite *t) { (void)t; active++; return S_OK; }
static HRESULT STDMETHODCALLTYPE pl_gone(IOleInPlaceSite *t) { (void)t; active--; return S_OK; }
static HRESULT STDMETHODCALLTYPE pl_context(IOleInPlaceSite *t, IOleInPlaceFrame **f, IOleInPlaceUIWindow **d, RECT *p, RECT *c, OLEINPLACEFRAMEINFO *i) {
    (void)t;
    *f = NULL; *d = NULL;
    SetRect(p, 0, 0, 200, 100);
    *c = *p;
    return i->cb == sizeof *i ? S_OK : E_INVALIDARG;
}
static HRESULT STDMETHODCALLTYPE pl_scroll(IOleInPlaceSite *t, SIZE s) { (void)t; (void)s; return S_OK; }
static HRESULT STDMETHODCALLTYPE pl_rect(IOleInPlaceSite *t, const RECT *r) { (void)t; (void)r; return S_OK; }
static IOleInPlaceSiteVtbl place_v = { pl_query, (void *)ref, (void *)ref, pl_window, pl_bool, pl_ok, pl_active, pl_ok, pl_context, pl_scroll, pl_bool, pl_gone, pl_ok, pl_ok, pl_rect };
static IOleInPlaceSite place = { &place_v };

static HRESULT STDMETHODCALLTYPE ui_query(IDocHostUIHandler *t, REFIID id, void **o) { (void)t; return query(id, o); }
static HRESULT STDMETHODCALLTYPE ui_none(void) { return E_NOTIMPL; }
static HRESULT STDMETHODCALLTYPE ui_external(IDocHostUIHandler *t, IDispatch **o) { (void)t; *o = &ext; return S_OK; }
static IDocHostUIHandlerVtbl ui_v;
static IDocHostUIHandler ui = { &ui_v };

static BOOL pump(int *until, int seconds) {
    DWORD end = GetTickCount() + seconds * 1000;
    MSG m;
    while (!*until && GetTickCount() < end) {
        MsgWaitForMultipleObjects(0, NULL, FALSE, 50, QS_ALLINPUT);
        while (PeekMessageW(&m, NULL, 0, 0, PM_REMOVE)) { TranslateMessage(&m); DispatchMessageW(&m); }
    }
    return *until;
}
static void load(const char *path, VARIANT *post, VARIANT *head) {
    WCHAR w[100];
    VARIANT url, none;
    swprintf(w, 100, L"%hs%hs", base, path);
    VariantInit(&none);
    V_VT(&url) = VT_BSTR;
    V_BSTR(&url) = SysAllocString(w);
    done = 0;
    if (IWebBrowser2_Navigate2(web, &url, &none, &none, post ? post : &none, head ? head : &none)) puts("Navigate2 scheitert");
    SysFreeString(V_BSTR(&url));
}
static void click(HWND v, int x, int y) {
    SendMessageW(v, WM_LBUTTONDOWN, MK_LBUTTON, MAKELPARAM(x, y));
    SendMessageW(v, WM_LBUTTONUP, 0, MAKELPARAM(x, y));
}
static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l) { return DefWindowProcW(h, m, w, l); }

int main(int argc, char **argv) {
    IOleObject *o;
    IOleInPlaceObject *in;
    IConnectionPointContainer *points;
    IConnectionPoint *point;
    IDispatch *doc = NULL;
    ICustomDoc *custom = NULL;
    IID id;
    DWORD cookie;
    HWND view = NULL;
    WCHAR cls[60];
    BSTR b;
    CLSID clsid;
    RECT r = { 0, 0, 200, 100 };
    WNDCLASSW wc = { 0 };
    void **slot = (void **)&ui_v;
    (void)argc;
    SetConsoleOutputCP(CP_UTF8);
    setvbuf(stdout, NULL, _IONBF, 0);
    snprintf(base, sizeof base, "http://127.0.0.1:%s", argv[1]);
    for (size_t i = 0; i < sizeof ui_v / sizeof *slot; i++) slot[i] = (void *)ui_none;
    ui_v.QueryInterface = ui_query;
    ui_v.AddRef = ui_v.Release = (void *)ref;
    ui_v.GetExternal = ui_external;
    OleInitialize(NULL);
    wc.lpfnWndProc = proc;
    wc.lpszClassName = L"Rahmen";
    RegisterClassW(&wc);
    top = CreateWindowW(L"Rahmen", L"Seite", WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, 0, 0, 300, 200, NULL, NULL, NULL, NULL);

    printf("Name %d\n", CLSIDFromProgID(L"Shell.Explorer.2", &clsid) == S_OK && IsEqualCLSID(&clsid, &CLSID_WebBrowser));
    if (CoCreateInstance(&clsid, NULL, CLSCTX_ALL, &IID_IWebBrowser2, (void **)&web)) return 1;
    IWebBrowser2_QueryInterface(web, &IID_IOleObject, (void **)&o);
    IWebBrowser2_QueryInterface(web, &IID_IConnectionPointContainer, (void **)&points);
    IOleObject_SetClientSite(o, &site);
    printf("anmelden %lx", IConnectionPointContainer_FindConnectionPoint(points, &DIID_DWebBrowserEvents2, &point));
    IConnectionPoint_GetConnectionInterface(point, &id);
    printf(" %lx %d\n", IConnectionPoint_Advise(point, (IUnknown *)&events, &cookie), IsEqualIID(&id, &DIID_DWebBrowserEvents2));
    printf("Rahmen %lx", OleSetContainedObject((IUnknown *)web, TRUE));
    printf(" %lx %lx", OleLockRunning((IUnknown *)web, TRUE, FALSE), CoInternetIsFeatureEnabled(FEATURE_MIME_SNIFFING, GET_FEATURE_FROM_PROCESS));
    CoInternetSetFeatureEnabled(FEATURE_MIME_SNIFFING, SET_FEATURE_ON_PROCESS, TRUE);
    printf(" %lx\n", CoInternetIsFeatureEnabled(FEATURE_MIME_SNIFFING, GET_FEATURE_FROM_PROCESS));
    printf("Dokument %lx\n", IWebBrowser2_get_Document(web, &doc));
    printf("anzeigen %lx", IOleObject_DoVerb(o, OLEIVERB_INPLACEACTIVATE, NULL, &site, 0, top, &r));
    IWebBrowser2_QueryInterface(web, &IID_IOleInPlaceObject, (void **)&in);
    printf(" %lx", IOleInPlaceObject_GetWindow(in, &view));
    GetClassNameW(view, cls, 60);
    GetClientRect(view, &r);
    printf(" %ls %ldx%ld %d %d\n", cls, r.right, r.bottom, GetParent(view) == top, active);

    load("/", NULL, NULL);
    if (!pump(&done, 40)) { puts("die Seite kommt nicht"); return 1; }
    printf("Dokument %lx", IWebBrowser2_get_Document(web, &doc));
    printf(" %lx\n", IDispatch_QueryInterface(doc, &IID_ICustomDoc, (void **)&custom));
    IWebBrowser2_get_LocationURL(web, &b);
    { char s[100]; utf8(b, s, 100); printf("Adresse %s\n", shorter(s)); }
    SysFreeString(b);

    /* Bild: links unten blau */
    {
        HDC dc = CreateCompatibleDC(NULL);
        HDC win = GetDC(NULL);
        HBITMAP bmp = CreateCompatibleBitmap(win, 200, 100);
        COLORREF c = 0;
        SelectObject(dc, bmp);
        for (int i = 0; i < 100 && c != RGB(0, 0, 255); i++) {
            int never = 0;
            SendMessageW(view, WM_PRINTCLIENT, (WPARAM)dc, PRF_CLIENT);
            c = GetPixel(dc, 5, 95);
            if (c != RGB(0, 0, 255)) { MsgWaitForMultipleObjects(0, NULL, FALSE, 50, QS_ALLINPUT); MSG m; while (PeekMessageW(&m, NULL, 0, 0, PM_REMOVE)) DispatchMessageW(&m); }
            (void)never;
        }
        printf("Farbe %06lx\n", c);
        ReleaseDC(NULL, win);
        DeleteDC(dc);
        DeleteObject(bmp);
    }

    /* Ins Feld klicken, tippen, Knopf druecken */
    click(view, 30, 20);
    printf("Fokus %d\n", GetFocus() == view);
    SendMessageW(view, WM_CHAR, 'H', 1);
    SendMessageW(view, WM_CHAR, 0xE4, 1);
    SendMessageW(view, WM_CHAR, 0xD83D, 1);
    SendMessageW(view, WM_CHAR, 0xDE00, 1);
    SendMessageW(view, WM_KEYDOWN, VK_BACK, 1);
    SendMessageW(view, WM_KEYUP, VK_BACK, 1);
    click(view, 30, 65);
    if (!pump(&clicked, 20)) puts("kein Klick");
    printf("Tasten %d\n", keys);

    /* Formular mit eigener Kopfzeile */
    {
        VARIANT post, head;
        SAFEARRAY *a = SafeArrayCreateVector(VT_UI1, 0, 5);
        void *p;
        SafeArrayAccessData(a, &p);
        memcpy(p, "a=b&c", 5);
        SafeArrayUnaccessData(a);
        V_VT(&post) = VT_ARRAY | VT_UI1;
        V_ARRAY(&post) = a;
        V_VT(&head) = VT_BSTR;
        V_BSTR(&head) = SysAllocString(L"Content-Type: application/x-www-form-urlencoded\r\nX-Nocta: ja\r\n");
        load("/formular", &post, &head);
        if (!pump(&done, 20)) puts("das Formular kommt nicht");
        VariantClear(&post);
        VariantClear(&head);
    }
    /* Zugriff auf das Dokument: Titel aendern, etwas hineinschreiben */
    {
        IHTMLDocument2 *html;
        SAFEARRAY *a = SafeArrayCreateVector(VT_VARIANT, 0, 2);
        VARIANT *v;
        BSTR t = SysAllocString(L"neu"), st;
        printf("HTML %lx", IDispatch_QueryInterface(doc, &IID_IHTMLDocument2, (void **)&html));
        IHTMLDocument2_get_title(html, &b);
        IHTMLDocument2_get_readyState(html, &st);
        printf(" %ls %ls", b, st);
        SysFreeString(b);
        SysFreeString(st);
        IHTMLDocument2_put_title(html, t);
        IHTMLDocument2_get_title(html, &b);
        printf(" %ls\n", b);
        SysFreeString(b);
        SysFreeString(t);
        SafeArrayAccessData(a, (void **)&v);
        V_VT(&v[0]) = V_VT(&v[1]) = VT_BSTR;
        V_BSTR(&v[0]) = SysAllocString(L"<script>external.Frage('ge");
        V_BSTR(&v[1]) = SysAllocString(L"schrieben')</script>");
        SafeArrayUnaccessData(a);
        asked = 0;
        printf("schreiben %lx", IHTMLDocument2_write(html, a));
        printf(" %lx\n", IHTMLDocument2_close(html));
        SafeArrayDestroy(a);
        if (!pump(&asked, 20)) puts("nichts geschrieben");
        IHTMLDocument2_Release(html);
    }
    load("/weiter", NULL, NULL);
    if (!pump(&stop, 20)) puts("keine Weiterleitung");

    printf("weg %lx", IOleInPlaceObject_InPlaceDeactivate(in));
    printf(" %d %d\n", IsWindow(view), active);
    IOleObject_Close(o, OLECLOSE_NOSAVE);
    printf("abmelden %lx", IConnectionPoint_Unadvise(point, cookie));
    printf(" %lx\n", IConnectionPoint_Unadvise(point, cookie));
    IConnectionPoint_Release(point);
    IConnectionPointContainer_Release(points);
    IOleObject_SetClientSite(o, NULL);
    ICustomDoc_Release(custom);
    IDispatch_Release(doc);
    IOleInPlaceObject_Release(in);
    IOleObject_Release(o);
    printf("frei %lu\n", IWebBrowser2_Release(web));
    OleUninitialize();
    return 0;
}
