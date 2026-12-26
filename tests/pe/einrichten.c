// Was Installer brauchen: Kabinette auspacken, Speicherwarnung, Argumente im Pfad, DNS-Zieladressen ordnen,
// saubere Fehlernummer nach einer geglückten WinHTTP-Anfrage.
#define _WIN32_WINNT 0x0A00
#include <winsock2.h>
#include <ws2ipdef.h>
#include <windows.h>
#include <iphlpapi.h>
#include <netioapi.h>
#include <setupapi.h>
#include <shlwapi.h>
#include <winhttp.h>
#include <stdio.h>

static WCHAR dir[MAX_PATH];

static void le(unsigned char **p, unsigned v, int n) {
    while (n--) { *(*p)++ = (unsigned char)v; v >>= 8; }
}
// Kabinett mit zwei ungepackten Dateien
static int cabinet(unsigned char *b) {
    static const char body[] = "eins und zweizwei";
    unsigned char *p = b;
    int data = 36 + 8 + (16 + 6) + (16 + 10), all = data + 8 + 17;
    memcpy(p, "MSCF", 4); p += 4;
    le(&p, 0, 4); le(&p, all, 4); le(&p, 0, 4); le(&p, 44, 4); le(&p, 0, 4);
    le(&p, 0x0103, 2); le(&p, 1, 2); le(&p, 2, 2); le(&p, 0, 2); le(&p, 7, 2); le(&p, 0, 2);
    le(&p, data, 4); le(&p, 1, 2); le(&p, 0, 2);
    le(&p, 8, 4); le(&p, 0, 4); le(&p, 0, 2); le(&p, 0x5999, 2); le(&p, 0x6000, 2); le(&p, 0x20, 2);
    memcpy(p, "a.txt", 6); p += 6;
    le(&p, 9, 4); le(&p, 8, 4); le(&p, 0, 2); le(&p, 0x5999, 2); le(&p, 0x6000, 2); le(&p, 0x20, 2);
    memcpy(p, "sub\\b.txt", 10); p += 10;
    le(&p, 0, 4); le(&p, 17, 2); le(&p, 17, 2);
    memcpy(p, body, 17);
    return all;
}
static UINT CALLBACK on_file(PVOID ctx, UINT what, UINT_PTR a, UINT_PTR b) {
    (void)b;
    if (what == SPFILENOTIFY_FILEINCABINET) {
        FILE_IN_CABINET_INFO_W *f = (FILE_IN_CABINET_INFO_W *)a;
        printf("im kabinett %ls %lu\n", f->NameInCabinet, f->FileSize);
        ++*(int *)ctx;
        if (*(int *)ctx == 1) return FILEOP_SKIP;
        wsprintfW(f->FullTargetName, L"%s\\nocta-kab-b.txt", dir);
        return FILEOP_DOIT;
    }
    if (what == SPFILENOTIFY_FILEEXTRACTED) {
        FILEPATHS_W *f = (FILEPATHS_W *)a;
        printf("ausgepackt %lu\n", (unsigned long)f->Win32Error);
    }
    return NO_ERROR;
}
static void cabinets(void) {
    unsigned char b[256];
    char got[32] = "";
    WCHAR cab[MAX_PATH], out[MAX_PATH];
    DWORD n;
    int seen = 0, size = cabinet(b);
    BOOL ok;
    HANDLE f;
    GetTempPathW(MAX_PATH, dir);
    wsprintfW(cab, L"%snocta-kab.cab", dir);
    wsprintfW(out, L"%s\\nocta-kab-b.txt", dir);
    f = CreateFileW(cab, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    WriteFile(f, b, size, &n, NULL);
    CloseHandle(f);
    ok = SetupIterateCabinetW(cab, 0, on_file, &seen);
    printf("kabinett %d gesehen %d\n", ok, seen);
    f = CreateFileW(out, GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL);
    ReadFile(f, got, 31, &n, NULL);
    CloseHandle(f);
    printf("inhalt [%s]\n", got);
    DeleteFileW(out);
    DeleteFileW(cab);
    ok = SetupIterateCabinetW(cab, 0, on_file, &seen);
    n = GetLastError();
    printf("weg %d fehler %lu\n", ok, n);
}
static void memory(void) {
    HANDLE h = CreateMemoryResourceNotification(LowMemoryResourceNotification);
    BOOL low = 7, ok = QueryMemoryResourceNotification(h, &low);
    printf("speicher %d %d %d\n", h != NULL, ok, low == 0 || low == 1);
    CloseHandle(h);
    h = CreateMemoryResourceNotification(9);
    printf("falsche art %d\n", h != NULL);
}
static void addresses(void) {
    SOCKADDR_IN6 to[2];
    SOCKADDR_IN6_PAIR *pairs = NULL;
    ULONG n = 0;
    DWORD e;
    memset(to, 0, sizeof to);
    to[0].sin6_family = to[1].sin6_family = AF_INET6;
    to[0].sin6_addr.u.Byte[0] = 0x20;  // 2001:db8::1, in der Testumgebung ohne Weg
    to[0].sin6_addr.u.Byte[1] = 0x01;
    to[0].sin6_addr.u.Byte[2] = 0x0d;
    to[0].sin6_addr.u.Byte[3] = 0xb8;
    to[0].sin6_addr.u.Byte[15] = 1;
    to[1].sin6_addr.u.Byte[15] = 1;    // ::1
    e = CreateSortedAddressPairs(NULL, 0, to, 2, 0, &pairs, &n);
    printf("adressen %lu %lu\n", e, n);
    if (n) printf("zuerst ::1 %d\n", pairs[0].DestinationAddress->sin6_addr.u.Byte[0] == 0);
    if (pairs) FreeMibTable(pairs);
}
static void request(void) {
    HINTERNET s = WinHttpOpen(L"n", WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, 0), c, r;
    DWORD e;
    c = WinHttpConnect(s, L"beispiel.example", 80, 0);
    SetLastError(2);
    r = WinHttpOpenRequest(c, L"GET", L"/", NULL, NULL, NULL, 0);
    e = GetLastError();
    printf("anfrage %d fehler %lu\n", r != NULL, e);
    WinHttpCloseHandle(r);
    WinHttpCloseHandle(c);
    WinHttpCloseHandle(s);
}
int main(void) {
    cabinets();
    memory();
    printf("argumente [%ls] [%s] [%ls]\n", PathGetArgsW(L"\"C:\\a b\\c.exe\" /x 1"), PathGetArgsA("c.exe -y"), PathGetArgsW(L"c.exe"));
    printf("zeichen %x %x %x\n", PathGetCharTypeW('a'), PathGetCharTypeW('\\'), PathGetCharTypeW('*'));
    addresses();
    request();
    return 0;
}
