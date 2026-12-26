// Was Office (OneNote) und sein Installer beim Start brauchen: Kindprozess mit nur einem
// umgelenkten Strom, Gerätepfad der EXE, lconv für vorzeichenloses char und ehrliche Absagen des
// Fehlerdienstes. Dazu Musterpinsel, Auskünfte zur Schrift, zerlegte Internetadressen, Ersatzklassen
// (Aktivierungsfilter) und Klassenkennungen in Datenströmen.
#define COBJMACROS
#define INITGUID
#include <windows.h>
#include <locale.h>
#include <objidl.h>
#include <psapi.h>
#include <stdio.h>
#include <string.h>
#include <wininet.h>

typedef HRESULT(WINAPI *recovery_t)(void *, void *, DWORD, DWORD);
typedef HRESULT(WINAPI *file_t)(const wchar_t *, int, DWORD);

static void brushes(void) {
    HDC dc = CreateCompatibleDC(NULL);
    BITMAPINFO bi = {{sizeof(BITMAPINFOHEADER), 16, -16, 1, 32}};
    DWORD *px = NULL, two[4] = {0xFF0000, 0x00FF00, 0x0000FF, 0xFFFFFF};
    SelectObject(dc, CreateDIBSection(dc, &bi, DIB_RGB_COLORS, (void **)&px, NULL, 0));
    BITMAPINFO small = {{sizeof(BITMAPINFOHEADER), 2, -2, 1, 32}};
    HDC screen = GetDC(NULL);
    HBITMAP tile = CreateDIBitmap(screen, &small.bmiHeader, CBM_INIT, two, &small, DIB_RGB_COLORS);
    HBRUSH pattern = CreatePatternBrush(tile);
    RECT r = {0, 0, 16, 16};
    FillRect(dc, &r, pattern);
    printf("muster=%d %06lx %06lx %06lx %06lx", pattern != NULL, px[4] & 0xFFFFFF, px[5] & 0xFFFFFF, px[20] & 0xFFFFFF, px[21] & 0xFFFFFF);
    HBRUSH hatch = CreateHatchBrush(HS_HORIZONTAL, RGB(255, 0, 0));
    SetBkColor(dc, RGB(0, 0, 255));
    FillRect(dc, &r, hatch);
    int rows = 0;
    for (int y = 0; y < 16; y++) rows += (px[16 * y + 3] & 0xFFFFFF) == 0xFF0000 && (px[16 * y + 9] & 0xFFFFFF) == 0xFF0000;
    printf(" schraffur=%d\n", rows);
    wchar_t face[32] = L"";
    SelectObject(dc, GetStockObject(DEFAULT_GUI_FONT));
    int need = GetTextFaceW(dc, 0, NULL), n = GetTextFaceW(dc, 4, face);
    SetTextAlign(dc, TA_RIGHT);
    FONTSIGNATURE sig;
    int set = GetTextCharsetInfo(dc, &sig, 0);
    if (GetTextCharset(dc) != set) printf("zeichensatz\n");
    ABC abc[2];
    INT advance[2];
    GetCharWidth32W(dc, L'l', L'm', advance);
    if (!GetCharABCWidthsW(dc, L'l', L'm', abc) || abc[0].abcB < 1 || abc[1].abcB <= abc[0].abcB) printf("abc\n");
    for (int i = 0; i < 2; i++)
        if (abc[i].abcA + (int)abc[i].abcB + abc[i].abcC != advance[i]) printf("abc-summe %d\n", i);
    printf("schrift=%d %d %ls richtung=%u %lu satz=%d %lx\n", need > 4, n, face, GetTextAlign(dc), GetLayout(dc), set, sig.fsCsb[0]);
}
static void urls(void) {
    char host[32], path[4];
    URL_COMPONENTSA u = {sizeof u};
    u.lpszHostName = host;
    u.dwHostNameLength = sizeof host;
    u.dwUrlPathLength = 1;
    u.dwUserNameLength = 1;
    const char *url = "https://beispiel.example:8080/a%20b?x";
    BOOL ok = InternetCrackUrlA(url, 0, 0, &u);
    printf("adresse=%d %d %d %s %.*s@%d ohne name %d", ok, u.nScheme, u.nPort, host, (int)u.dwUrlPathLength, u.lpszUrlPath, (int)(u.lpszUrlPath - url), u.lpszUserName == NULL);
    URL_COMPONENTSA v = {sizeof v};
    v.lpszUrlPath = path;
    v.dwUrlPathLength = sizeof path;
    ok = InternetCrackUrlA(url, 0, 0, &v);
    DWORD e = GetLastError(), need = v.dwUrlPathLength;
    ok = InternetCrackUrlA("kein:://", 0, 0, NULL);
    printf(" zu eng %lu %lu falsch %d\n", e, need, ok);
    HINTERNET h = InternetOpenA("probe", 0, NULL, NULL, 0);
    BOOL one = InternetCloseHandle(h), again = InternetCloseHandle(h);
    printf("sitzung=%d %d %d\n", h != NULL, one, again);
}

/* Filter, der eine unbekannte Klasse durch ein eigenes Objekt ersetzt */
DEFINE_GUID(CLSID_ALT, 0x11111111, 0x2222, 0x3333, 1, 2, 3, 4, 5, 6, 7, 8);
DEFINE_GUID(CLSID_NEU, 0x11111111, 0x2222, 0x3333, 1, 2, 3, 4, 5, 6, 7, 9);
static HRESULT WINAPI f_qi(void *t, REFIID id, void **out) { return *out = t, S_OK; }
static ULONG WINAPI f_ref(void *t) { return 1; }
static HRESULT WINAPI f_handle(void *t, DWORD kind, REFCLSID in, CLSID *out) {
    if (IsEqualGUID(in, &CLSID_ALT)) *out = CLSID_NEU;
    return S_OK;
}
static HRESULT WINAPI c_create(void *t, IUnknown *outer, REFIID id, void **out) { return *out = t, 0x20001; }
static HRESULT WINAPI c_lock(void *t, BOOL on) { return S_OK; }
static void *f_table[] = {f_qi, f_ref, f_ref, f_handle}, *c_table[] = {f_qi, f_ref, f_ref, c_create, c_lock};
static void **filter = f_table, **factory = c_table;
static void classes(void) {
    HMODULE m = LoadLibraryA("ole32.dll");
    HRESULT(WINAPI * reg)(void *) = (void *)GetProcAddress(m, "CoRegisterActivationFilter");
    CoInitialize(NULL);
    DWORD cookie = 0;
    void *p = NULL;
    CoRegisterClassObject(&CLSID_NEU, (IUnknown *)&factory, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE, &cookie);
    HRESULT before = CoCreateInstance(&CLSID_ALT, NULL, CLSCTX_INPROC_SERVER, &IID_IUnknown, &p);
    HRESULT a = reg(&filter), twice = reg(&filter);
    HRESULT after = CoCreateInstance(&CLSID_ALT, NULL, CLSCTX_INPROC_SERVER, &IID_IUnknown, &p);
    printf("filter=%#lx %#lx %#lx danach %#lx %d\n", before, a, twice, after, p == &factory);

    IStream *s = NULL;
    CLSID id = {0};
    LARGE_INTEGER zero = {{0}};
    CreateStreamOnHGlobal(NULL, TRUE, &s);
    HRESULT w = WriteClassStm(s, &CLSID_ALT);
    HRESULT early = ReadClassStm(s, &id);
    IStream_Seek(s, zero, STREAM_SEEK_SET, NULL);
    HRESULT r = ReadClassStm(s, &id);
    printf("strom=%#lx %#lx %#lx %d\n", w, early, r, IsEqualGUID(&id, &CLSID_ALT));
    IStream_Release(s);
}

int main(int argc, char **argv) {
    char self[MAX_PATH], line[MAX_PATH + 16], text[64] = "";
    if (argc > 1) {
        DWORD n = 0;
        BOOL in = ReadFile(GetStdHandle(STD_INPUT_HANDLE), text, 1, &n, NULL);
        printf("kind liest=%lu", in ? n : 0);
        return 5;
    }
    GetModuleFileNameA(NULL, self, sizeof self);

    // Nur die Ausgabe ist gesetzt, Eingabe und Fehlerausgabe bleiben 0 (so macht es OfficeSetup.exe)
    SECURITY_ATTRIBUTES sa = {sizeof sa, NULL, TRUE};
    HANDLE r, w;
    CreatePipe(&r, &w, &sa, 0);
    SetHandleInformation(r, HANDLE_FLAG_INHERIT, 0);
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdOutput = w;
    snprintf(line, sizeof line, "\"%s\" kind", self);
    BOOL ok = CreateProcessA(NULL, line, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi);
    CloseHandle(w);
    DWORD code = 0, n = 0;
    if (ok) {
        DWORD got = 0;
        while (n < sizeof text - 1 && ReadFile(r, text + n, sizeof text - 1 - n, &got, NULL) && got) n += got;
        WaitForSingleObject(pi.hProcess, INFINITE);
        GetExitCodeProcess(pi.hProcess, &code);
    }
    printf("start=%d code=%lu %s\n", ok, code, text);

    wchar_t image[MAX_PATH] = L"";
    n = GetProcessImageFileNameW(GetCurrentProcess(), image, MAX_PATH);
    const wchar_t *name = wcsrchr(image, L'\\');
    printf("abbild=%d %d %ls\n", wcsncmp(image, L"\\Device\\HarddiskVolume", 22) == 0, n == wcslen(image), name ? name + 1 : L"?");

    HMODULE crt = LoadLibraryA("api-ms-win-crt-locale-l1-1-0.dll");
    int(__cdecl * init)(void) = (void *)GetProcAddress(crt, "__initialize_lconv_for_unsigned_char");
    struct lconv *(__cdecl * conv)(void) = (void *)GetProcAddress(crt, "localeconv");
    int before = (unsigned char)conv()->frac_digits;
    int result = init();
    printf("lconv=%d %d %d\n", before, result, (unsigned char)conv()->frac_digits);

    HMODULE k = GetModuleHandleA("kernel32.dll");
    recovery_t recovery = (recovery_t)GetProcAddress(k, "RegisterApplicationRecoveryCallback");
    file_t report = (file_t)GetProcAddress(k, "WerRegisterFile");
    printf("fehlerdienst=%lx %lx\n", recovery(main, NULL, 5000, 0), report(L"C:\\x.log", 1, 0));
    brushes();
    urls();
    classes();
    return 0;
}
