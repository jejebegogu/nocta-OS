// Kleinere Systemteile, die Steam und Chromium brauchen: Klassenauskunft, Registry über ntdll,
// Netzwerkkarten, Arbeitsgruppe, Drucker, Ereignisse, Umgebungsblock, Farbverlauf
#define _WIN32_WINNT 0x0A00
#include <winsock2.h>
#include <windows.h>
#include <bcrypt.h>
#include <iphlpapi.h>
#include <lm.h>
#include <dsrole.h>
#include <mmsystem.h>
#include <stdio.h>
#include <userenv.h>
#include <winspool.h>
#include <winternl.h>
#include <evntrace.h>

static int fails;
#define CHECK(c)                                                                      \
    do {                                                                              \
        if (!(c)) {                                                                   \
            printf("FEHLER Zeile %d: %s (GLE %lu)\n", __LINE__, #c, GetLastError()); \
            fails++;                                                                  \
        }                                                                             \
    } while (0)

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l) { return DefWindowProcW(h, m, w, l); }

static void class_info(void) {
    WNDCLASSEXW c = {sizeof c, CS_DBLCLKS, proc, 12, 16, (HINSTANCE)GetModuleHandleW(NULL), (HICON)0x111, (HCURSOR)0x222, (HBRUSH)0x333, NULL, L"NoctaKlasse", (HICON)0x444};
    CHECK(RegisterClassExW(&c));
    struct {
        WNDCLASSEXW c;
        BYTE guard[16];
    } o;
    memset(&o, 0xCC, sizeof o);
    o.c.cbSize = sizeof o.c;
    CHECK(GetClassInfoExW(c.hInstance, L"NoctaKlasse", &o.c));
    CHECK(o.c.style == CS_DBLCLKS && o.c.lpfnWndProc == proc && o.c.cbClsExtra == 12 && o.c.cbWndExtra == 16);
    CHECK(o.c.hIcon == (HICON)0x111 && o.c.hCursor == (HCURSOR)0x222 && o.c.hbrBackground == (HBRUSH)0x333);
    for (int i = 0; i < 16; i++) CHECK(o.guard[i] == 0xCC); // nichts hinter der Struktur
    WNDCLASSW s;
    CHECK(GetClassInfoW(c.hInstance, L"NoctaKlasse", &s) && s.lpfnWndProc == proc && s.cbWndExtra == 16);
    // Zusatzspeicher der Klasse: für alle Fenster derselbe, anfangs null
    HWND a = CreateWindowW(L"NoctaKlasse", L"", 0, 0, 0, 1, 1, NULL, NULL, c.hInstance, NULL);
    HWND b = CreateWindowW(L"NoctaKlasse", L"", 0, 0, 0, 1, 1, NULL, NULL, c.hInstance, NULL);
    CHECK(a && b && GetClassLongW(a, 8) == 0);
    CHECK(SetClassLongW(a, 8, 0x12345678) == 0 && GetClassLongW(b, 8) == 0x12345678 && GetClassWord(b, 10) == 0x1234);
    SetLastError(0);
    CHECK(GetClassLongW(a, 9) == 0 && GetLastError() == ERROR_INVALID_INDEX);
    DestroyWindow(a);
    DestroyWindow(b);
    CHECK(UnregisterClassW(L"NoctaKlasse", c.hInstance));
}

typedef NTSTATUS(NTAPI *CreateKeyFn)(HANDLE *, ACCESS_MASK, OBJECT_ATTRIBUTES *, ULONG, UNICODE_STRING *, ULONG, ULONG *);
typedef NTSTATUS(NTAPI *OpenKeyFn)(HANDLE *, ACCESS_MASK, OBJECT_ATTRIBUTES *);
typedef NTSTATUS(NTAPI *SetValueFn)(HANDLE, UNICODE_STRING *, ULONG, ULONG, void *, ULONG);
typedef NTSTATUS(NTAPI *QueryValueFn)(HANDLE, UNICODE_STRING *, int, void *, ULONG, ULONG *);
typedef NTSTATUS(NTAPI *DeleteValueFn)(HANDLE, UNICODE_STRING *);
typedef NTSTATUS(NTAPI *HandleFn)(HANDLE);
typedef void(NTAPI *InitFn)(UNICODE_STRING *, const WCHAR *);
typedef NTSTATUS(NTAPI *UserPathFn)(UNICODE_STRING *);
#define NT(type, name) type name = (type)(void *)GetProcAddress(nt, #name)

static void nt_registry(void) {
    HMODULE nt = GetModuleHandleW(L"ntdll");
    NT(CreateKeyFn, NtCreateKey);
    NT(OpenKeyFn, NtOpenKey);
    NT(SetValueFn, NtSetValueKey);
    NT(QueryValueFn, NtQueryValueKey);
    NT(DeleteValueFn, NtDeleteValueKey);
    NT(HandleFn, NtDeleteKey);
    NT(HandleFn, NtClose);
    NT(InitFn, RtlInitUnicodeString);
    NT(UserPathFn, RtlFormatCurrentUserKeyPath);
    UNICODE_STRING user, name, value;
    CHECK(RtlFormatCurrentUserKeyPath(&user) == 0);
    WCHAR path[256];
    swprintf(path, 256, L"%.*ls\\Software\\NoctaNt", user.Length / 2, user.Buffer);
    RtlInitUnicodeString(&name, path);
    RtlInitUnicodeString(&value, L"Zahl");
    OBJECT_ATTRIBUTES oa = {.Length = sizeof oa, .ObjectName = &name, .Attributes = OBJ_CASE_INSENSITIVE};
    HANDLE k = NULL;
    CHECK(NtOpenKey(&k, KEY_READ, &oa) == (NTSTATUS)0xC0000034); // STATUS_OBJECT_NAME_NOT_FOUND
    ULONG how = 0;
    CHECK(NtCreateKey(&k, KEY_ALL_ACCESS, &oa, 0, NULL, 0, &how) == 0 && how == REG_CREATED_NEW_KEY);
    DWORD v = 4711, got = 0, size = sizeof got;
    CHECK(NtSetValueKey(k, &value, 0, REG_DWORD, &v, 4) == 0);
    // Über advapi32 ist derselbe Wert zu sehen
    CHECK(RegGetValueW(HKEY_CURRENT_USER, L"Software\\NoctaNt", L"Zahl", RRF_RT_REG_DWORD, NULL, &got, &size) == 0 && got == 4711);
    struct {
        ULONG title, type, len;
        BYTE data[16];
    } part;
    ULONG need = 0;
    CHECK(NtQueryValueKey(k, &value, 2, &part, sizeof part, &need) == 0); // KeyValuePartialInformation
    CHECK(part.type == REG_DWORD && part.len == 4 && *(DWORD *)part.data == 4711 && need == 16);
    CHECK(NtQueryValueKey(k, &value, 2, &part, 4, &need) == (NTSTATUS)0xC0000023); // STATUS_BUFFER_TOO_SMALL
    CHECK(NtDeleteValueKey(k, &value) == 0);
    CHECK(NtQueryValueKey(k, &value, 2, &part, sizeof part, &need) == (NTSTATUS)0xC0000034);
    CHECK(NtDeleteKey(k) == 0 && NtClose(k) == 0);
    CHECK(NtOpenKey(&k, KEY_READ, &oa) == (NTSTATUS)0xC0000034);
}

static void network(void) {
    ULONG size = 0;
    ULONG r = GetAdaptersInfo(NULL, &size);
    CHECK(r == ERROR_BUFFER_OVERFLOW || r == ERROR_NO_DATA);
    if (r == ERROR_BUFFER_OVERFLOW) {
        IP_ADAPTER_INFO *a = malloc(size);
        CHECK(GetAdaptersInfo(a, &size) == 0);
        for (IP_ADAPTER_INFO *p = a; p; p = p->Next) CHECK(p->Index && p->AdapterName[0] == '{' && p->IpAddressList.IpAddress.String[0]);
        free(a);
    }
    LMSTR name = NULL;
    NETSETUP_JOIN_STATUS st = 0;
    CHECK(NetGetJoinInformation(NULL, &name, &st) == 0 && st == NetSetupWorkgroupName && !wcscmp(name, L"WORKGROUP"));
    NetApiBufferFree(name);
    DSROLE_PRIMARY_DOMAIN_INFO_BASIC *d = NULL;
    CHECK(DsRoleGetPrimaryDomainInformation(NULL, DsRolePrimaryDomainInfoBasic, (BYTE **)&d) == 0);
    CHECK(d->MachineRole == DsRole_RoleStandaloneWorkstation && !wcscmp(d->DomainNameFlat, L"WORKGROUP") && !d->DomainForestName);
    DsRoleFreeMemory(d);
}

static void nothing_there(void) {
    DWORD need = 1, n = 1;
    CHECK(EnumPrintersW(PRINTER_ENUM_LOCAL, NULL, 2, NULL, 0, &need, &n) && !need && !n);
    HANDLE p = (HANDLE)1;
    CHECK(!OpenPrinterW((WCHAR *)L"Drucker", &p, NULL) && GetLastError() == ERROR_INVALID_PRINTER_NAME && !p);
    // Sitzung aus dem Token und aus der Prozessnummer müssen übereinstimmen
    HANDLE token = NULL;
    DWORD session = 0, of_process = 7;
    CHECK(OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token));
    CHECK(GetTokenInformation(token, TokenSessionId, &session, sizeof session, &need) && need == sizeof session);
    CHECK(ProcessIdToSessionId(GetCurrentProcessId(), &of_process) && session == of_process);
    CloseHandle(token);
    CHECK(!AddPrinterW(NULL, 2, NULL) && GetLastError() == ERROR_NOT_SUPPORTED);
    CHECK(!DeletePrinterDriverExW(NULL, NULL, (WCHAR *)L"Treiber", 0, 0) && GetLastError() == ERROR_UNKNOWN_PRINTER_DRIVER);
    HMODULE ev = LoadLibraryW(L"wevtapi.dll");
    HANDLE(WINAPI * query)(HANDLE, const WCHAR *, const WCHAR *, DWORD) = (void *)GetProcAddress(ev, "EvtQuery");
    CHECK(query && !query(NULL, L"System", L"*", 1) && GetLastError() == 15007); // ERROR_EVT_CHANNEL_NOT_FOUND
    // ETW: Anmelden geht, eine Sitzung gibt es nicht
    TRACEHANDLE h = 0;
    GUID g = {1, 2, 3, {4}};
    CHECK(RegisterTraceGuidsW((WMIDPREQUEST)(void *)nothing_there, NULL, &g, 0, NULL, NULL, NULL, &h) == 0 && h);
    CHECK(UnregisterTraceGuids(h) == 0 && UnregisterTraceGuids(h) != 0);
    CHECK(waveInGetNumDevs() == 0 || waveInGetNumDevs() < 100);
    CHECK(midiOutGetNumDevs() < 100);
}

static void environment(void) {
    SetEnvironmentVariableW(L"NOCTA_BLOCK", L"wert");
    WCHAR *b = NULL;
    CHECK(CreateEnvironmentBlock((void **)&b, NULL, TRUE) && b);
    int found = 0;
    for (WCHAR *p = b; *p; p += wcslen(p) + 1) found |= !wcscmp(p, L"NOCTA_BLOCK=wert");
    CHECK(found && DestroyEnvironmentBlock(b));
}

static void hashing(void) {
    // Feste Handles aus Windows 10: BCRYPT_SHA256_ALG_HANDLE
    BYTE out[32];
    CHECK(BCryptHash((BCRYPT_ALG_HANDLE)0x41, NULL, 0, (BYTE *)"abc", 3, out, 32) == 0);
    CHECK(out[0] == 0xBA && out[1] == 0x78 && out[31] == 0xAD);
    CHECK(BCryptCloseAlgorithmProvider((BCRYPT_ALG_HANDLE)0x41, 0) != 0);
}

static void drawing(void) {
    HDC dc = CreateCompatibleDC(NULL);
    BITMAPINFO bi = {{sizeof bi.bmiHeader, 100, -10, 1, 32, BI_RGB}};
    DWORD *px, *src;
    HBITMAP bm = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, (void **)&px, NULL, 0);
    HGDIOBJ old = SelectObject(dc, bm);
    TRIVERTEX v[2] = {{0, 0, 0xFF00, 0, 0, 0}, {100, 10, 0, 0, 0xFF00, 0}};
    GRADIENT_RECT r = {0, 1};
    CHECK(GradientFill(dc, v, 2, &r, 1, GRADIENT_FILL_RECT_H));
    CHECK((px[0] & 0xFFFFFF) >= 0xF80000 && (px[99] & 0xFF) >= 0xF8);
    int mid = px[50] >> 16 & 0xFF;
    CHECK(mid > 0x70 && mid < 0x90);
    // TransparentBlt lässt die Schlüsselfarbe aus
    HDC dc2 = CreateCompatibleDC(NULL);
    HBITMAP bm2 = CreateDIBSection(dc2, &bi, DIB_RGB_COLORS, (void **)&src, NULL, 0);
    HGDIOBJ old2 = SelectObject(dc2, bm2);
    for (int i = 0; i < 1000; i++) src[i] = i % 100 < 50 ? 0xFF00FF : 0x00FF00;
    DWORD first = px[0];
    CHECK(TransparentBlt(dc, 0, 0, 100, 10, dc2, 0, 0, 100, 10, RGB(255, 0, 255)));
    CHECK(px[0] == first && (px[60] & 0xFFFFFF) == 0x00FF00);
    SelectObject(dc2, old2);
    SelectObject(dc, old);
    DeleteObject(bm2);
    DeleteObject(bm);
    DeleteDC(dc2);
    DeleteDC(dc);
}

// Schrift aus der Umgebungsvariable NOCTA_SCHRIFT; dicktengleich, die Ersatzschrift ist es nicht
static int mono(void) {
    HDC dc = GetDC(NULL);
    HFONT f = CreateFontW(-20, 0, 0, 0, FW_NORMAL, 0, 0, 0, DEFAULT_CHARSET, 0, 0, 0, 0, L"Nocta Testletter");
    HGDIOBJ old = SelectObject(dc, f);
    SIZE i, w;
    GetTextExtentPoint32W(dc, L"iiii", 4, &i);
    GetTextExtentPoint32W(dc, L"WWWW", 4, &w);
    SelectObject(dc, old);
    DeleteObject(f);
    ReleaseDC(NULL, dc);
    return i.cx == w.cx;
}
static void private_font(void) {
    WCHAR path[MAX_PATH];
    if (!GetEnvironmentVariableW(L"NOCTA_SCHRIFT", path, MAX_PATH)) return;
    CHECK(!mono());
    CHECK(AddFontResourceExW(path, FR_PRIVATE, NULL) == 1);
    CHECK(mono());
    CHECK(RemoveFontResourceExW(path, FR_PRIVATE, NULL) && !mono());
    CHECK(!RemoveFontResourceExW(path, FR_PRIVATE, NULL));
    HANDLE f = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    DWORD n = GetFileSize(f, NULL), got = 0, count = 0;
    void *data = malloc(n);
    CHECK(ReadFile(f, data, n, &got, NULL) && got == n);
    CloseHandle(f);
    HANDLE m = AddFontMemResourceEx(data, n, NULL, &count);
    CHECK(m && count == 1 && mono());
    CHECK(RemoveFontMemResourceEx(m) && !mono());
    memset(data, 0, n);
    CHECK(!AddFontMemResourceEx(data, n, NULL, &count));
    free(data);
}

int main(void) {
    private_font();
    class_info();
    nt_registry();
    network();
    nothing_there();
    environment();
    hashing();
    drawing();
    puts(fails ? "mit Fehlern" : "alles in Ordnung");
    return fails;
}
