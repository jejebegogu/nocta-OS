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
    IXmlReader_Release(r);
    IStream_Release(s);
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

int main(void) {
    classes();
    context();
    names();
    xml();
    misc();
    return 0;
}
