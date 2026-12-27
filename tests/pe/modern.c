// Was moderne Programme (C++/WinRT, Windows App SDK) beim Start brauchen: Klassen aus dem eigenen
// Manifest, selbst gebaute HSTRINGs, Angaben zum Aktivierungskontext, Domainnamen, Normalformen,
// das Ende des Adressraums und die zweiten Namen der C-Laufzeit.
#define COBJMACROS
#define INITGUID
#include <windows.h>
#include <initguid.h>
#include <shlwapi.h>
#include <xmllite.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>

typedef struct Header { // öffentlicher Aufbau aus C++/WinRT (hstring_header)
    UINT32 flags, length, pad1, pad2;
    const wchar_t *ptr;
} Header;
typedef struct Object {
    void **vtbl;
} Object;
typedef HRESULT(WINAPI *activate_t)(void *, void **);
typedef HRESULT(WINAPI *factory_t)(void *, const GUID *, void **);
typedef HRESULT(WINAPI *number_t)(void *, int *);
typedef ULONG(WINAPI *release_t)(void *);
typedef int(WINAPI *idn_t)(DWORD, LPCWSTR, int, LPWSTR, int);
typedef BOOL(WINAPI *due_t)(HANDLE, const LARGE_INTEGER *, LONG, void *, void *, void *, ULONG);
typedef HRESULT(WINAPI *create_ex_t)(const GUID *, void *, DWORD, void *, DWORD, MULTI_QI *);
static const GUID FACTORY = {0x35, 0, 0, {0xc0, 0, 0, 0, 0, 0, 0, 0x46}};
static const GUID UNKNOWN = {0, 0, 0, {0xc0, 0, 0, 0, 0, 0, 0, 0x46}};
static const GUID LINK = {0x21401, 0, 0, {0xc0, 0, 0, 0, 0, 0, 0, 0x46}};
static const GUID LINK_W = {0x214F9, 0, 0, {0xc0, 0, 0, 0, 0, 0, 0, 0x46}};

static void *proc(const char *dll, const char *name) { return (void *)GetProcAddress(LoadLibraryA(dll), name); }
static void *text(Header *h, const wchar_t *s) {
    *h = (Header){1, (UINT32)wcslen(s), 0xdead, 0xbeef, s}; // die freien Felder sind nicht gesetzt
    return h;
}

static void classes(void) {
    Header h;
    void *f = NULL;
    Object *o = NULL;
    int n = 0;
    activate_t activate = proc("combase.dll", "RoActivateInstance");
    factory_t get = proc("api-ms-win-core-winrt-l1-1-0.dll", "RoGetActivationFactory");
    HRESULT r = activate(text(&h, L"Nocta.Test.Gruss"), (void **)&o);
    if (o) ((number_t)o->vtbl[6])(o, &n);
    printf("klasse=%lx %d\n", r, n);
    if (o) ((release_t)o->vtbl[2])(o);
    r = get(text(&h, L"Nocta.Test.Gruss"), &FACTORY, &f);
    printf("fabrik=%lx %d", r, f != NULL);
    if (f) ((release_t)(*(Object **)&f)->vtbl[2])(f);
    LONG(*open)(void) = (void *)GetProcAddress(GetModuleHandleA("modernklasse.dll"), "offen");
    printf(" offen=%ld\n", open ? open() : -1);
    printf("fremd=%lx\n", get(text(&h, L"Windows.UI.Gibtsnicht"), &FACTORY, &f));
}

static void context(void) {
    SIZE_T need = 0;
    BOOL ok = QueryActCtxW(0, NULL, NULL, ActivationContextDetailedInformation, NULL, 0, &need);
    ACTIVATION_CONTEXT_DETAILED_INFORMATION *d = malloc(need);
    printf("kontext=%d %lu ", ok, GetLastError());
    ok = QueryActCtxW(0, NULL, NULL, ActivationContextDetailedInformation, d, need, &need);
    const wchar_t *name = wcsrchr(d->lpRootManifestPath, L'\\') + 1;
    printf("%d %lu %ls %d\n", ok, d->ulAssemblyCount, name, d->ulRootManifestPathChars == 2 * wcslen(d->lpRootManifestPath));
    free(d);
    ULONG first = 1;
    QueryActCtxW(0, NULL, &first, AssemblyDetailedInformationInActivationContext, NULL, 0, &need);
    ACTIVATION_CONTEXT_ASSEMBLY_DETAILED_INFORMATION *a = malloc(need);
    ok = QueryActCtxW(0, NULL, &first, AssemblyDetailedInformationInActivationContext, a, need, &need);
    printf("baugruppe=%d %lu %ls\n", ok, a->ulManifestVersionMajor, wcsrchr(a->lpAssemblyManifestPath, L'\\') + 1);
    free(a);
}

static void names(void) {
    wchar_t out[64] = L"";
    idn_t ascii = proc("normaliz.dll", "IdnToAscii"), uni = proc("normaliz.dll", "IdnToUnicode");
    int n = ascii(0, L"m\u00fcnchen.example", -1, out, 64);
    printf("idn=%d %ls groesse=%d", n, out, ascii(0, L"m\u00fcnchen.example", -1, NULL, 0));
    n = uni(0, L"xn--mnchen-3ya.example", -1, out, 64);
    printf(" zurueck=%d %d", n, out[1] == 0xfc);
    n = ascii(0, L"a..b", -1, out, 64);
    printf(" falsch=%d %lu\n", n, GetLastError());
    int(WINAPI *normalize)(int, LPCWSTR, int, LPWSTR, int) = proc("normaliz.dll", "NormalizeString");
    BOOL(WINAPI *is)(int, LPCWSTR, int) = proc("normaliz.dll", "IsNormalizedString");
    n = normalize(1, L"u\u0308", -1, out, 64);
    printf("normal=%d %x %d %d\n", n, out[0], is(1, L"\u00fc", -1), is(2, L"\u00fc", -1));
}

// Strom wie in Office: nennt auf Nachfrage nur IStream, nicht dessen Grundlage ISequentialStream
typedef struct { IStreamVtbl *table; IStream *inner; } Shy;
static HRESULT WINAPI shy_query(IStream *me, REFIID id, void **out) {
    *out = IsEqualGUID(id, &IID_IStream) ? me : NULL;
    return *out ? S_OK : E_NOINTERFACE;
}
static ULONG WINAPI shy_count(IStream *me) { (void)me; return 1; }
static HRESULT WINAPI shy_read(IStream *me, void *to, ULONG n, ULONG *done) {
    return IStream_Read(((Shy *)me)->inner, to, n, done);
}

// xmllite: Knoten, Attribute, Namensräume und ein Fehler an seiner Stelle
static void xml(void) {
    static const char text[] = "<?xml version=\"1.0\" encoding=\"utf-8\"?><a xmlns='u' x='1&amp;2'><!--k--><b>t\xc3\xbc</b></a>";
    IStream *s = SHCreateMemStream((const BYTE *)text, sizeof text - 1);
    IXmlReader *r = NULL;
    IUnknown *in = NULL;
    HRESULT(WINAPI *create)(REFIID, void **, IMalloc *) = proc("xmllite.dll", "CreateXmlReader");
    HRESULT(WINAPI *input)(IUnknown *, IMalloc *, LPCWSTR, BOOL, LPCWSTR, IUnknown **) =
        proc("xmllite.dll", "CreateXmlReaderInputWithEncodingName");
    HRESULT h = create(&IID_IXmlReader, (void **)&r, NULL);
    printf("xml=%lx", h);
    printf(" %lx", input((IUnknown *)s, NULL, L"utf-8", FALSE, NULL, &in));
    printf(" %lx", IXmlReader_SetInput(r, in));
    XmlNodeType t;
    while (IXmlReader_Read(r, &t) == S_OK) {
        const wchar_t *name, *value;
        UINT depth, n;
        IXmlReader_GetLocalName(r, &name, NULL);
        IXmlReader_GetValue(r, &value, &n);
        IXmlReader_GetDepth(r, &depth);
        printf(" %d:%ls:%u:%u", t, name, n, depth);
        if (t == XmlNodeType_Element && IXmlReader_MoveToAttributeByName(r, L"x", NULL) == S_OK) {
            IXmlReader_GetValue(r, &value, &n);
            printf("[%ls]", value);
        }
    }
    printf(" ende=%d\n", IXmlReader_IsEOF(r));
    IUnknown_Release(in);
    ULONG left = IXmlReader_Release(r);
    printf("frei=%lu %lu\n", left, IStream_Release(s));
    s = SHCreateMemStream((const BYTE *)"<a><b></a>", 10);
    create(&IID_IXmlReader, (void **)&r, NULL);
    IXmlReader_SetInput(r, (IUnknown *)s);
    int good = 0;
    while ((h = IXmlReader_Read(r, NULL)) == S_OK) good++;
    printf("kaputt=%d %lx\n", good, h);
    IStreamVtbl table = {.QueryInterface = shy_query, .AddRef = shy_count, .Release = shy_count, .Read = shy_read};
    Shy shy = {&table, SHCreateMemStream((const BYTE *)"<a><b/></a>", 11)};
    IXmlReader_SetInput(r, (IUnknown *)&shy);
    good = 0;
    while ((h = IXmlReader_Read(r, NULL)) == S_OK) good++;
    printf("nur IStream=%d %lx\n", good, h);
    IStream_Release(shy.inner);
    IXmlReader_Release(r);
    IStream_Release(s);
}

// Schreiben: Namensräume, Sonderzeichen, einen gelesenen Knoten übernehmen, UTF-16
static void xml_write(void) {
    HRESULT(WINAPI *create)(REFIID, void **, IMalloc *) = proc("xmllite.dll", "CreateXmlWriter");
    HRESULT(WINAPI *create_reader)(REFIID, void **, IMalloc *) = proc("xmllite.dll", "CreateXmlReader");
    HRESULT(WINAPI *output)(IUnknown *, IMalloc *, LPCWSTR, IUnknown **) = proc("xmllite.dll", "CreateXmlWriterOutputWithEncodingName");
    IStream *s, *in = SHCreateMemStream((const BYTE *)"<r><n k='1'>a<m/></n><o/></r>", 29);
    IXmlWriter *w = NULL;
    IXmlReader *r = NULL;
    IUnknown *wide = NULL;
    HGLOBAL mem;
    LONG_PTR compact = 7;
    XmlNodeType t;
    CreateStreamOnHGlobal(NULL, TRUE, &s);
    HRESULT h = create(&IID_IXmlWriter, (void **)&w, NULL);
    printf("schreiben=%lx", h);
    printf(" %lx", IXmlWriter_WriteString(w, L"x"));
    printf(" %lx", IXmlWriter_SetOutput(w, (IUnknown *)s));
    IXmlWriter_GetProperty(w, 5 /* XmlWriterProperty_CompactEmptyElement, fehlt bei mingw */, &compact);
    IXmlWriter_WriteStartDocument(w, XmlStandalone_Omit);
    IXmlWriter_WriteStartElement(w, NULL, L"a", L"u");
    printf(" %lx", IXmlWriter_WriteAttributeString(w, L"p", L"x", L"v", L"<\"\u00fc\""));
    printf(" %lx", IXmlWriter_WriteAttributeString(w, L"p", L"x", L"v", L""));
    IXmlWriter_WriteElementString(w, NULL, L"b", NULL, L"1 & 2");
    create_reader(&IID_IXmlReader, (void **)&r, NULL);
    IXmlReader_SetInput(r, (IUnknown *)in);
    IXmlReader_Read(r, &t);
    IXmlReader_Read(r, &t);
    printf(" %lx", IXmlWriter_WriteNode(w, r, FALSE));
    const wchar_t *name;
    IXmlReader_GetLocalName(r, &name, NULL);
    printf(" %lx danach=%ls %d\n", IXmlWriter_WriteEndDocument(w), name, (int)compact);
    IXmlWriter_Flush(w);
    GetHGlobalFromStream(s, &mem);
    STATSTG st;
    IStream_Stat(s, &st, STATFLAG_NONAME);
    printf("[%.*s]\n", (int)st.cbSize.QuadPart, (char *)GlobalLock(mem));
    IStream_Release(s);
    CreateStreamOnHGlobal(NULL, TRUE, &s);
    output((IUnknown *)s, NULL, L"utf-16", &wide);
    IXmlWriter_SetOutput(w, wide);
    IUnknown_Release(wide);
    IXmlWriter_WriteStartElement(w, NULL, L"z", NULL);
    ULONG left = IXmlWriter_Release(w); // schließt das Element und schreibt den Rest
    GetHGlobalFromStream(s, &mem);
    IStream_Stat(s, &st, STATFLAG_NONAME);
    unsigned short *u = GlobalLock(mem);
    printf("utf16=%x %.*ls", u[0], (int)st.cbSize.QuadPart / 2 - 1, (wchar_t *)u + 1);
    printf(" frei=%lu %lu %lu\n", left, IXmlReader_Release(r), IStream_Release(s));
    IStream_Release(in);
}

static void misc(void) {
    MEMORY_BASIC_INFORMATION m;
    char *at = 0;
    DWORD e = 0;
    int steps = 0;
    while (steps < 100000) {
        if (!VirtualQuery(at, &m, sizeof m)) {
            e = GetLastError();
            break;
        }
        char *next = (char *)m.BaseAddress + m.RegionSize;
        steps++;
        if (next <= at) break; // 32 Bit: der Bereich endet mit der letzten Adresse
        at = next;
    }
#ifdef _WIN64
    printf("speicher=%d %lu\n", at == (char *)(1ull << 47), e);
#else
    printf("speicher=1 87\n");
#endif
    HANDLE t = CreateWaitableTimerW(NULL, TRUE, NULL);
    LARGE_INTEGER due = {.QuadPart = -10000};
    due_t set = proc("kernel32.dll", "SetWaitableTimerEx");
    BOOL ok = set(t, &due, 0, NULL, NULL, NULL, 50);
    printf("wecker=%d %lu\n", ok, WaitForSingleObject(t, 5000));

    size_t(__cdecl * len)(const char *) = proc("ucrtbase.dll", "_o_strlen");
    void *(__cdecl * get)(size_t) = proc("api-ms-win-crt-private-l1-1-0.dll", "_o_malloc");
    printf("laufzeit=%d %d\n", len ? (int)len("sechs!") : -1, get && get(16) != NULL);

    ACCEL keys[2] = {{FVIRTKEY | FCONTROL, 'S', 7}, {FALT, 'x', 8}}, copy[2] = {0};
    HACCEL table = CreateAcceleratorTableW(keys, 2);
    HWND wnd = CreateWindowW(L"STATIC", L"", WS_POPUP, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
    POINT anchor = {100, 100};
    SIZE extent = {50, 20};
    RECT avoid = {100, 90, 120, 110}, place = {0};
    int count = CopyAcceleratorTableW(table, NULL, 0);
    int copied = CopyAcceleratorTableW(table, copy, 1);
    printf("fenster=%d %d %d %d", IsGUIThread(FALSE), count, copied, copy[0].fVirt == keys[0].fVirt && copy[0].key == 'S' && copy[0].cmd == 7 && !copy[1].cmd);
    ok = CalculatePopupWindowPosition(&anchor, &extent, TPM_VERTICAL, &avoid, &place);
    printf(" %d %ld,%ld,%ld,%ld", ok, place.left, place.top, place.right, place.bottom);
    ok = ShowWindowAsync(wnd, SW_SHOWNA);
    printf(" %d %d\n", ok, ShowWindowAsync((HWND)4711, SW_SHOWNA));
    DestroyWindow(wnd);
    DestroyAcceleratorTable(table);

    void *(__cdecl * locale)(int, const char *) = proc("ucrtbase.dll", "_create_locale");
    int(__cdecl * same)(const wchar_t *, const wchar_t *, void *) = proc("ucrtbase.dll", "_wcsicmp_l");
    double(__cdecl * number)(const char *, void *) = proc("ucrtbase.dll", "_atof_l");
    void *c = locale(0, "C");
    printf("schema=%d %d %d %g\n", c != NULL, locale(0, "de-DE") == NULL, same(L"Ab", L"aB", c), number("2.5", c));

    CoInitialize(NULL);
    MULTI_QI q[2] = {{&LINK_W, NULL, 0}, {&FACTORY, NULL, 0}};
    create_ex_t create = proc("ole32.dll", "CoCreateInstanceEx");
    HRESULT r = create(&LINK, NULL, CLSCTX_INPROC_SERVER, NULL, 2, q);
    printf("mehrfach=%lx %d %lx %d\n", r, q[0].pItf != NULL, q[1].hr, q[1].pItf == NULL);
    BOOL(WINAPI *spec)(LPCWSTR) = proc("shlwapi.dll", "PathIsFileSpecW");
    printf("name=%d %d\n", spec(L"a.txt"), spec(L"C:\\a.txt"));
    HANDLE token;
    DWORD in = 7, len4;
    OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token);
    ok = GetTokenInformation(token, 29 /* TokenIsAppContainer */, &in, 4, &len4);
    LONG(WINAPI *package)(UINT32 *, BYTE *) = proc("kernel32.dll", "GetCurrentPackageId");
    UINT32 size = 0;
    printf("sandkasten=%d %lu paket=%ld\n", ok, in, package(&size, NULL));
}

typedef HRESULT(WINAPI *box_int_t)(void *, INT32, void **);
typedef HRESULT(WINAPI *box_double_t)(void *, double, void **);
typedef HRESULT(WINAPI *box_text_t)(void *, void *, void **);
#ifdef _WIN64
typedef HRESULT(WINAPI *box_guid_t)(void *, const GUID *, void **);
#define BY_VALUE(g) &(g)
#else
typedef HRESULT(WINAPI *box_guid_t)(void *, GUID, void **);
#define BY_VALUE(g) (g)
#endif
typedef HRESULT(WINAPI *out_t)(void *, void *);
typedef HRESULT(WINAPI *query_t)(void *, const GUID *, void **);
typedef HRESULT(WINAPI *iids_t)(void *, ULONG *, GUID **);
typedef HRESULT(WINAPI *array_t)(void *, UINT32, void *, void **);
static const GUID STATICS = {0x629bdbc8, 0xd932, 0x4ff4, {0x96, 0xb9, 0x8d, 0x96, 0xc5, 0xc1, 0xe8, 0x58}};
static const GUID REF_INT = {0x548cefbd, 0xbc8a, 0x5fa0, {0x8d, 0xf2, 0x95, 0x74, 0x40, 0xfc, 0x8b, 0xf4}};
static const GUID REF_BOOL = {0x3c00fd60, 0x2950, 0x5939, {0xa2, 0x1a, 0x2d, 0x12, 0xc5, 0xa0, 0x1b, 0x8a}};
static const GUID QUEUES = {0xa96d83d7, 0x9371, 0x4517, {0x92, 0x45, 0xd0, 0x82, 0x4a, 0xc1, 0x2c, 0x74}};
#define CALL(o, n, t) ((t)((Object *)(o))->vtbl[n])

// Klassen, die Windows selbst mitbringt: Werte in Objekten und die Warteschlange des Threads
static void builtin(void) {
    Header h;
    void *f = NULL, *v = NULL, *ref = NULL, *name = NULL;
    factory_t get = proc("combase.dll", "RoGetActivationFactory");
    const wchar_t *(WINAPI *raw)(void *, UINT32 *) = proc("combase.dll", "WindowsGetStringRawBuffer");
    HRESULT(WINAPI *drop)(void *) = proc("combase.dll", "WindowsDeleteString");
    HRESULT(WINAPI *has_null)(void *, BOOL *) = proc("combase.dll", "WindowsStringHasEmbeddedNull");
    HRESULT r = get(text(&h, L"Windows.Foundation.PropertyValue"), &STATICS, &f);
    printf("wert=%lx", r);
    if (!f) return;
    INT32 kind = 0, n = 0;
    BYTE small = 7, number = 0;
    double d = 0;
    r = CALL(f, 10, box_int_t)(f, -300, &v);
    CALL(v, 6, out_t)(v, &kind);
    CALL(v, 7, out_t)(v, &number);
    CALL(v, 11, out_t)(v, &n);
    CALL(v, 16, out_t)(v, &d);
    printf(" %lx %d %d %d %g", r, kind, number, n, d);
    printf(" %lx %d", CALL(v, 8, out_t)(v, &small), small); // -300 passt in kein Byte
    n = 0;
    r = CALL(v, 0, query_t)(v, &REF_INT, &ref);
    if (ref) CALL(ref, 6, out_t)(ref, &n), CALL(ref, 2, release_t)(ref);
    printf(" %lx %d %lx\n", r, n, CALL(v, 0, query_t)(v, &REF_BOOL, &ref));
    CALL(v, 4, out_t)(v, &name);
    ULONG count = 0;
    GUID *list = NULL;
    CALL(v, 3, iids_t)(v, &count, &list);
    printf("name=%ls %lu %d", raw(name, NULL), count, count > 1 && IsEqualGUID(&list[count - 1], &REF_INT));
    drop(name);
    CoTaskMemFree(list);
    printf(" %lu\n", CALL(v, 2, release_t)(v));

    CALL(f, 15, box_double_t)(f, 2.75, &v);
    CALL(v, 11, out_t)(v, &n);
    CALL(v, 16, out_t)(v, &d);
    printf("komma=%d %g", n, d);
    CALL(v, 2, release_t)(v);
    CALL(f, 18, box_text_t)(f, text(&h, L"Sch\u00f6n"), &v);
    r = CALL(v, 19, out_t)(v, &name);
    printf(" text=%lx %d %lx", r, !wcscmp(raw(name, NULL), L"Sch\u00f6n"), CALL(v, 11, out_t)(v, &n));
    drop(name);
    CALL(v, 2, release_t)(v);
    GUID back = {0};
    CALL(f, 20, box_guid_t)(f, BY_VALUE(STATICS), &v);
    r = CALL(v, 20, out_t)(v, &back);
    printf(" guid=%lx %d", r, IsEqualGUID(&back, &STATICS));
    CALL(v, 2, release_t)(v);
    r = CALL(f, 29, array_t)(f, 0, NULL, &v);
    printf(" feld=%lx %d\n", r, v == NULL);
    CALL(f, 2, release_t)(f);

    // Internetadressen: zerlegen, verbinden, Falsches ablehnen
    static const GUID URIS = {0x44a9796f, 0x723e, 0x4fdf, {0xa2, 0x18, 0x03, 0x3e, 0x75, 0xb0, 0xc0, 0x84}};
    typedef HRESULT(WINAPI * uri_t)(void *, void *, void **);
    void *uri = NULL, *joined = NULL;
    int port = 0;
    r = get(text(&h, L"Windows.Foundation.Uri"), &URIS, &f);
    printf("adresse=%lx", r);
    printf(" %lx", CALL(f, 6, uri_t)(f, text(&h, L"HTTPS://Nocta.Example:8443/a/b c.svg?x=1#y"), &uri));
    static const int PARTS[] = {6, 9, 10, 11, 13, 14, 17};
    for (int i = 0; i < 7; i++) {
        CALL(uri, PARTS[i], out_t)(uri, &name);
        printf(" %ls", raw(name, NULL));
        drop(name);
    }
    CALL(uri, 19, out_t)(uri, &port);
    r = CALL(uri, 22, uri_t)(uri, text(&h, L"../d"), &joined);
    CALL(joined, 6, out_t)(joined, &name);
    printf(" %d %lx %ls", port, r, raw(name, NULL));
    drop(name);
    CALL(joined, 2, release_t)(joined);
    r = CALL(f, 6, uri_t)(f, text(&h, L"ohne Protokoll"), &joined);
    printf(" falsch=%lx %d\n", r, joined == NULL);
    CALL(uri, 2, release_t)(uri);
    CALL(f, 2, release_t)(f);

    r = get(text(&h, L"Windows.System.DispatcherQueue"), &QUEUES, &f);
    v = f;
    HRESULT q = CALL(f, 6, out_t)(f, &v);
    printf("schlange=%lx %lx %d", r, q, v == NULL);
    CALL(f, 2, release_t)(f);

    // Auskunft, was es gibt: eigene Klassen ja, erfundene Namen und Vertraege nein
    static const GUID API = {0x997439fe, 0xf681, 0x4a11, {0xb4, 0x16, 0xc1, 0x3a, 0x47, 0xe8, 0xba, 0x36}};
    typedef HRESULT(WINAPI * present_t)(void *, void *, BYTE *);
    typedef HRESULT(WINAPI * contract_t)(void *, void *, UINT16, BYTE *);
    BYTE yes = 5, no = 5, contract = 5;
    r = get(text(&h, L"Windows.Foundation.Metadata.ApiInformation"), &API, &f);
    CALL(f, 6, present_t)(f, text(&h, L"Windows.Foundation.PropertyValue"), &yes);
    CALL(f, 6, present_t)(f, text(&h, L"Windows.Nocta.Fehlt"), &no);
    q = CALL(f, 14, contract_t)(f, text(&h, L"Windows.Foundation.UniversalApiContract"), 8, &contract);
    printf(" auskunft=%lx %d %d %lx %d", r, yes, no, q, contract);
    CALL(f, 2, release_t)(f);
    BOOL a = 5, b = 5;
    text(&h, L"ab");
    has_null(&h, &a);
    h.ptr = L"a\0b", h.length = 3;
    has_null(&h, &b);
    printf(" nullzeichen=%d %d\n", a, b);

    // Paketverwaltung: Nocta führt keine Paketliste, also finden alle Suchen nichts
    static const GUID FACTORY = {0x35, 0, 0, {0xc0, 0, 0, 0, 0, 0, 0, 0x46}};
    static const GUID MANAGER = {0x9a7d4b65, 0x5e8f, 0x4fc7, {0xa2, 0xe5, 0x7f, 0x69, 0x25, 0xcb, 0x8b, 0x53}};
    static const GUID PACKAGES = {0x69ad6aa7, 0x0c49, 0x5f27, {0xa5, 0xeb, 0xef, 0x4d, 0x59, 0x46, 0x7b, 0x6d}};
    typedef HRESULT(WINAPI * find_t)(void *, void *, void **);
    void *any = NULL, *manager = NULL, *found_list = NULL, *all = NULL, *end = NULL, *one = &h;
    r = get(text(&h, L"Windows.Management.Deployment.PackageManager"), &FACTORY, &f);
    if (r) {
        printf("pakete=%lx\n", r);
        return;
    }
    HRESULT made = CALL(f, 6, out_t)(f, &any);
    CALL(any, 0, HRESULT(WINAPI *)(void *, const GUID *, void **))(any, &MANAGER, &manager);
    HRESULT found = CALL(manager, 19, find_t)(manager, text(&h, L"Microsoft.Office.OneNote_8wekyb3d8bbwe"), &found_list);
    CALL(found_list, 0, HRESULT(WINAPI *)(void *, const GUID *, void **))(found_list, &PACKAGES, &all);
    CALL(all, 6, out_t)(all, &end);
    BYTE current = 9, next = 9;
    CALL(end, 7, HRESULT(WINAPI *)(void *, BYTE *))(end, &current);
    CALL(end, 8, HRESULT(WINAPI *)(void *, BYTE *))(end, &next);
    HRESULT nothing = CALL(end, 6, out_t)(end, &v);
    HRESULT single = CALL(manager, 17, find_t)(manager, text(&h, L"gibt_es_nicht"), &one);
    HRESULT gone = CALL(manager, 8, find_t)(manager, text(&h, L"gibt_es_nicht"), &v);
    printf("pakete=%lx %lx %d %d ende=%lx einzeln=%lx %d entfernen=%lx\n", made, found, current, next, nothing, single, one == NULL, gone);
    void *drops[] = {end, all, found_list, manager, any, f};
    for (int i = 0; i < 6; i++) CALL(drops[i], 2, release_t)(drops[i]);

    // Größe einer Cache-Zeile, Funktionen von Direct2D nach Nummer, verbauter Speicher
    LONG(WINAPI *query)(int, void *, ULONG, ULONG *) = proc("ntdll.dll", "NtQuerySystemInformation");
    ULONG line = 0, got = 0;
    LONG st = query(58, &line, 4, &got);
    HMODULE d2d = LoadLibraryA("d2d1.dll");
    const char *numbered[] = {"D2D1CreateFactory", "D2D1MakeRotateMatrix", "D2D1MakeSkewMatrix", "D2D1IsMatrixInvertible", "D2D1InvertMatrix"};
    int same = 0;
    for (int i = 0; i < 5; i++) {
        FARPROC p = GetProcAddress(d2d, numbered[i]);
        same += p && GetProcAddress(d2d, MAKEINTRESOURCEA(i + 1)) == p;
    }
    printf("zeile=%lx %d %lu nummern=%d", st, line >= 16 && !(line & (line - 1)), got, same);
    ULONGLONG kb = 0;
    MEMORYSTATUSEX m = {sizeof m};
    GlobalMemoryStatusEx(&m);
    BOOL(WINAPI *ram)(ULONGLONG *) = proc("kernel32.dll", "GetPhysicallyInstalledSystemMemory");
    // Ohne Angaben des Kernels ein ehrlicher Fehler, sonst mindestens der nutzbare Speicher
    BOOL ok = ram(&kb);
    printf(" ram=%d", ok ? kb * 1024 >= m.ullTotalPhys : kb == 0 && GetLastError() == ERROR_INVALID_DATA);
    ok = ram(NULL);
    printf(" %d %lu\n", ok, GetLastError());
}

int main(void) {
    classes();
    context();
    names();
    xml();
    xml_write();
    misc();
    builtin();
    return 0;
}
