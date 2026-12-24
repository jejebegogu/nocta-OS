/* Dienste, die Browser brauchen: geschützte Daten (DPAPI), Handles zwischen Prozessen, Zeiten eines
   beendeten Kindprozesses, schnelles Aufwecken, Angaben zu Handles, Zeichenketten der Laufzeit.
   Ruft sich selbst als Kind auf: dienste.exe kind PIPE ABBILD ELTERN-PID */
#include <winsock2.h>
#include <windows.h>
#include <wincrypt.h>
#include <aclapi.h>
#include <stdio.h>
#include <stdlib.h>

static void geheim(void) {
    DATA_BLOB klar = {6, (BYTE *)"geheim"}, salz = {4, (BYTE *)"salz"}, falsch = {4, (BYTE *)"sulz"}, zu = {0}, auf = {0};
    LPWSTR was = NULL;
    BOOL ok = CryptProtectData(&klar, L"Testdaten", &salz, NULL, NULL, 0, &zu);
    int lesbar = 0;
    for (DWORD i = 0; i + 6 <= zu.cbData; i++) lesbar |= !memcmp(zu.pbData + i, "geheim", 6);
    printf("schuetzen %d, im Klartext %d\n", ok, lesbar);
    ok = CryptUnprotectData(&zu, &was, &salz, NULL, NULL, 0, &auf);
    printf("oeffnen %d, %.*s, %ls\n", ok, (int)auf.cbData, auf.pbData, was);
    ok = CryptUnprotectData(&zu, NULL, &falsch, NULL, NULL, 0, &auf);
    printf("falsches Salz %d\n", ok);
    zu.pbData[zu.cbData - 1] ^= 1;
    ok = CryptUnprotectData(&zu, NULL, &salz, NULL, NULL, 0, &auf);
    printf("veraendert %d\n", ok);
}

static HANDLE hin, her;
static DWORD WINAPI antwort(LPVOID p) {
    for (int i = 0; i < 300; i++) {
        WaitForSingleObject(hin, INFINITE);
        SetEvent(her);
    }
    return 0;
}
/* 300 Runden: mit Nachsehen alle 10 ms dauerte das über drei Sekunden */
static void wecken(void) {
    hin = CreateEventW(NULL, FALSE, FALSE, NULL);
    her = CreateEventW(NULL, FALSE, FALSE, NULL);
    HANDLE t = CreateThread(NULL, 0, antwort, NULL, 0, NULL);
    ULONGLONG start = GetTickCount64();
    int gut = 0;
    for (int i = 0; i < 300; i++) {
        SetEvent(hin);
        gut += MsgWaitForMultipleObjects(1, &her, FALSE, 5000, QS_ALLINPUT) == WAIT_OBJECT_0;
    }
    printf("geweckt %d, zuegig %d\n", gut, GetTickCount64() - start < 1500);
    WaitForSingleObject(t, INFINITE);
}

static int kind(char **a) {
    HANDLE pipe = (HANDLE)(ULONG_PTR)strtoull(a[2], NULL, 16);
    DWORD n;
    WriteFile(pipe, "Gruss vom Kind", 14, &n, NULL);
    /* Dieses Handle ist nicht vererbt: beim Elternprozess holen */
    HANDLE eltern = OpenProcess(PROCESS_DUP_HANDLE, FALSE, strtoul(a[4], NULL, 10)), abbild = NULL;
    BOOL ok = DuplicateHandle(eltern, (HANDLE)(ULONG_PTR)strtoull(a[3], NULL, 16), GetCurrentProcess(), &abbild, 0, FALSE, DUPLICATE_SAME_ACCESS);
    int *z = ok ? MapViewOfFile(abbild, FILE_MAP_WRITE, 0, 0, 0) : NULL;
    if (!z) return 1;
    *z = 42;
    ULONGLONG t = GetTickCount64();
    while (GetTickCount64() - t < 80) ;
    return 7;
}

static void prozesse(const char *ich) {
    SECURITY_ATTRIBUTES sa = {sizeof sa, NULL, TRUE};
    HANDLE lesen, schreiben;
    CreatePipe(&lesen, &schreiben, &sa, 0);
    SetHandleInformation(lesen, HANDLE_FLAG_INHERIT, 0);
    HANDLE abbild = CreateFileMappingW(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE, 0, 4096, NULL);
    int *z = MapViewOfFile(abbild, FILE_MAP_WRITE, 0, 0, 0);
    char zeile[600];
    snprintf(zeile, sizeof zeile, "\"%s\" kind %llx %llx %lu", ich, (unsigned long long)(ULONG_PTR)schreiben,
             (unsigned long long)(ULONG_PTR)abbild, GetCurrentProcessId());
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    if (!CreateProcessA(NULL, zeile, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi)) {
        printf("kein Kind %lu\n", GetLastError());
        return;
    }
    CloseHandle(schreiben);
    char text[64] = {0};
    DWORD n = 0, code = 0;
    ReadFile(lesen, text, 63, &n, NULL);
    printf("vererbt: %s\n", text);
    WaitForSingleObject(pi.hProcess, INFINITE);
    GetExitCodeProcess(pi.hProcess, &code);
    printf("verdoppelt: %d, Code %lu\n", *z, code);
    FILETIME a, b, k, u;
    BOOL ok = GetProcessTimes(pi.hProcess, &a, &b, &k, &u);
    ULONGLONG gerechnet = u.dwLowDateTime + (ULONGLONG)k.dwLowDateTime;
    printf("zeiten %d, gerechnet %d, Ende nach Anfang %d\n", ok, gerechnet > 300000, CompareFileTime(&b, &a) > 0);
}

typedef struct { USHORT len, max; WCHAR *p; } STR;
static void auskunft(void) {
    LONG(WINAPI *q)(HANDLE, int, void *, ULONG, ULONG *) = (void *)GetProcAddress(GetModuleHandleA("ntdll.dll"), "NtQueryObject");
    union { STR s; BYTE b[512]; } u;
    ULONG n;
    LONG st = q(hin, 2, &u, sizeof u, &n);
    printf("art %#lx %.*ls\n", (unsigned long)st, u.s.len / 2, u.s.p);
    HMODULE c = LoadLibraryA("combase.dll");
    HRESULT(WINAPI *neu)(LPCWSTR, UINT32, void **) = (void *)GetProcAddress(c, "WindowsCreateString");
    LPCWSTR(WINAPI *roh)(void *, UINT32 *) = (void *)GetProcAddress(c, "WindowsGetStringRawBuffer");
    HRESULT(WINAPI *weg)(void *) = (void *)GetProcAddress(c, "WindowsDeleteString");
    void *h = NULL;
    UINT32 len = 0;
    neu(L"Nocta OS", 5, &h);
    LPCWSTR w = roh(h, &len);
    printf("hstring %ls %u", w, len); /* erst drucken: nach dem Löschen gehört der Speicher anderen */
    printf(", weg %#lx\n", weg(h));
    WSADATA wd;
    WSAStartup(0x202, &wd);
    DWORD groesse = 0;
    int e = WSAEnumProtocolsW(NULL, NULL, &groesse);
    printf("protokolle %d %d %lu\n", e, WSAGetLastError(), groesse / (DWORD)sizeof(WSAPROTOCOL_INFOW));
}

/* Sicherheitsbeschreibung aus Namen, dann eine zweite, die Besitzer und Liste der ersten übernimmt;
   dazu die Ladesperre im PEB, an der Absturzmelder erkennen, ob sie in einer DllMain laufen */
static void beschreibung(void) {
    EXPLICIT_ACCESS_W a = {GENERIC_ALL, SET_ACCESS, NO_INHERITANCE, {NULL, NO_MULTIPLE_TRUSTEE, TRUSTEE_IS_NAME, TRUSTEE_IS_USER, L"CURRENT_USER"}};
    TRUSTEE_W ich = a.Trustee;
    PSECURITY_DESCRIPTOR eins = NULL, zwei = NULL;
    ULONG n1 = 0, n2 = 0;
    DWORD e1 = BuildSecurityDescriptorW(&ich, NULL, 1, &a, 0, NULL, NULL, &n1, &eins);
    DWORD e2 = BuildSecurityDescriptorW(NULL, NULL, 0, NULL, 0, NULL, eins, &n2, &zwei);
    PSID b1 = NULL, b2 = NULL;
    PACL l = NULL;
    BOOL da = FALSE, vor;
    GetSecurityDescriptorOwner(eins, &b1, &vor);
    GetSecurityDescriptorOwner(zwei, &b2, &vor);
    GetSecurityDescriptorDacl(zwei, &da, &l, &vor);
    printf("beschreibung %lu %lu, gueltig %d, laenge %d %d, besitzer %d, liste %d %d\n", e1, e2, IsValidSecurityDescriptor(zwei),
           n1 == GetSecurityDescriptorLength(eins), n1 == n2, b1 && b2 && EqualSid(b1, b2), da, l ? l->AceCount : -1);
    LocalFree(eins);
    LocalFree(zwei);
#ifdef _WIN64
    BYTE *peb = (BYTE *)__readgsqword(0x60);
    CRITICAL_SECTION *s = *(CRITICAL_SECTION **)(peb + 0x110);
#else
    BYTE *peb = (BYTE *)__readfsdword(0x30);
    CRITICAL_SECTION *s = *(CRITICAL_SECTION **)(peb + 0xA0);
#endif
    printf("ladesperre %d, besitzer %d\n", s != NULL, s && s->OwningThread != NULL);
}

int main(int argc, char **argv) {
    if (argc == 5) return kind(argv);
    geheim();
    wecken();
    prozesse(argv[0]);
    auskunft();
    beschreibung();
    return 0;
}
