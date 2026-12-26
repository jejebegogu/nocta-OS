/* Test für W7-Grundlagen: Systemordner, Temp-Dateien, INI, Pfade, Kopieren/Verschieben,
 * Sonderordner, SHFileOperation, wsprintf, lstr*, MulDiv, Version, CommandLineToArgvW. */
#define UNICODE
#define _UNICODE
#include <windows.h>
#include <winioctl.h>
#include <shlobj.h>
#include <shellapi.h>
#include <stdio.h>

static void say(const wchar_t *fmt, ...) {
    wchar_t buf[1024];
    va_list ap;
    va_start(ap, fmt);
    wvsprintfW(buf, fmt, ap);
    va_end(ap);
    char out[2048];
    WideCharToMultiByte(CP_UTF8, 0, buf, -1, out, sizeof out, NULL, NULL);
    printf("%s\n", out);
}

int main(void) {
    wchar_t a[MAX_PATH], b[MAX_PATH], c[MAX_PATH];
    GetWindowsDirectoryW(a, MAX_PATH);
    GetSystemDirectoryW(b, MAX_PATH);
    say(L"win %s sys %s", a, b);

    OSVERSIONINFOW v = {sizeof v};
    GetVersionExW(&v);
    say(L"version %u.%u.%u", v.dwMajorVersion, v.dwMinorVersion, v.dwBuildNumber);
    say(L"muldiv %d %d", MulDiv(10, 3, 4), MulDiv(1, 1, 0));

    ExpandEnvironmentStringsW(L"%SystemRoot%\\x;%GIBTSNICHT%", a, MAX_PATH);
    say(L"expand %s", a);

    wchar_t *part = NULL;
    GetFullPathNameW(L"C:\\eins\\.\\zwei\\..\\drei.txt", MAX_PATH, a, &part);
    say(L"full %s part %s", a, part);

    GetTempPathW(MAX_PATH, a);
    UINT n = GetTempFileNameW(a, L"noc", 0, b);
    say(L"tempfile %d exists %d", n != 0, GetFileAttributesW(b) != INVALID_FILE_ATTRIBUTES);

    /* INI */
    lstrcpyW(c, a);
    lstrcatW(c, L"test.ini");
    WritePrivateProfileStringW(L"Bereich", L"Name", L"Nocta", c);
    WritePrivateProfileStringW(L"Bereich", L"Zahl", L"42", c);
    GetPrivateProfileStringW(L"bereich", L"NAME", L"leer", b, MAX_PATH, c);
    wchar_t d[MAX_PATH];
    GetPrivateProfileStringW(L"Bereich", L"Fehlt", L"vorgabe  ", d, MAX_PATH, c);
    say(L"ini %s %d [%s]", b, GetPrivateProfileIntW(L"Bereich", L"Zahl", 0, c), d);
    DWORD len = GetPrivateProfileStringW(L"Bereich", NULL, L"", b, MAX_PATH, c);
    say(L"keys %d %s+%s", len, b, b + lstrlenW(b) + 1);

    /* Kopieren / Verschieben */
    lstrcpyW(b, a);
    lstrcatW(b, L"kopie.ini");
    BOOL c1 = CopyFileW(c, b, TRUE);
    BOOL c2 = CopyFileW(c, b, TRUE);
    say(L"copy %d again %d err %d", c1, c2, GetLastError());
    wchar_t m[MAX_PATH];
    lstrcpyW(m, a);
    lstrcatW(m, L"verschoben.ini");
    BOOL m1 = MoveFileExW(b, m, 0);
    BOOL m2 = MoveFileExW(c, m, 0);
    DWORD e2 = GetLastError();
    BOOL m3 = MoveFileExW(c, m, MOVEFILE_REPLACE_EXISTING);
    say(L"move %d %d err %d replace %d", m1, m2, e2, m3);

    /* Sonderordner */
    SHGetFolderPathW(NULL, CSIDL_PROGRAM_FILES, NULL, 0, b);
    say(L"programfiles %s", b);
    SHGetFolderPathW(NULL, CSIDL_APPDATA | CSIDL_FLAG_CREATE, NULL, 0, b);
    say(L"appdata %d", GetFileAttributesW(b) & FILE_ATTRIBUTE_DIRECTORY ? 1 : 0);

    /* SHFileOperation: Ordner kopieren und löschen */
    wchar_t from[MAX_PATH + 1] = {0}, to[MAX_PATH + 1] = {0};
    lstrcpyW(from, a);
    lstrcatW(from, L"quelle");
    CreateDirectoryW(from, NULL);
    lstrcpyW(c, from);
    lstrcatW(c, L"\\datei.txt");
    CopyFileW(m, c, FALSE);
    lstrcpyW(to, a);
    lstrcatW(to, L"ziel");
    SHFILEOPSTRUCTW op = {0};
    op.wFunc = FO_COPY;
    op.pFrom = from;
    op.pTo = to;
    op.fFlags = FOF_SILENT | FOF_NOCONFIRMATION | FOF_NOCONFIRMMKDIR;
    int r1 = SHFileOperationW(&op);
    lstrcpyW(c, to);
    lstrcatW(c, L"\\datei.txt");
    int copied = GetFileAttributesW(c) != INVALID_FILE_ATTRIBUTES;
    op.wFunc = FO_DELETE;
    op.pFrom = to;
    op.pTo = NULL;
    int r2 = SHFileOperationW(&op);
    op.pFrom = from;
    SHFileOperationW(&op);
    say(L"shfileop %d %d %d gone %d", r1, copied, r2, GetFileAttributesW(to) == INVALID_FILE_ATTRIBUTES);
    DeleteFileW(m);

    /* Zeichenketten */
    say(L"lstrcmpi %d lstrcmp %d", lstrcmpiW(L"abc", L"ABC"), lstrcmpW(L"abc", L"ABC") < 0);
    int argc = 0;
    wchar_t **argv = CommandLineToArgvW(L"prog \"a b\" c", &argc);
    say(L"argv %d [%s] [%s]", argc, argv[1], argv[2]);
    LocalFree(argv);

    /* Eigene Verknüpfung: Attribute der Verknüpfung, Inhalt des Ziels */
    wchar_t ziel[MAX_PATH], verweis[MAX_PATH];
    WIN32_FIND_DATAW fund;
    WIN32_FILE_ATTRIBUTE_DATA daten;
    DWORD geschrieben, erst, zweit;
    GetTempPathW(MAX_PATH, ziel);
    lstrcpyW(verweis, ziel);
    lstrcatW(ziel, L"ziel.txt");
    lstrcatW(verweis, L"verweis.txt");
    HANDLE f = CreateFileW(ziel, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    WriteFile(f, "hallo", 5, &geschrieben, NULL);
    CloseHandle(f);
    erst = CreateSymbolicLinkW(verweis, ziel, 0);
    zweit = CreateSymbolicLinkW(verweis, ziel, 0) & 0xFF;
    say(L"verweis %d %d fehler %lu attribute %#lx %#lx", erst & 0xFF, zweit, GetLastError(), GetFileAttributesW(verweis), GetFileAttributesW(ziel));
    FindClose(FindFirstFileW(verweis, &fund));
    GetFileAttributesExW(verweis, GetFileExInfoStandard, &daten);
    f = CreateFileW(verweis, GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL);
    say(L"fund %#lx %#lx %lu daten %#lx %lu inhalt %lu", fund.dwFileAttributes, fund.dwReserved0, fund.nFileSizeLow, daten.dwFileAttributes, daten.nFileSizeLow, GetFileSize(f, NULL));
    CloseHandle(f);
    f = CreateFileW(verweis, FILE_READ_ATTRIBUTES, 7, NULL, OPEN_EXISTING, FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS, NULL);
    FILE_ATTRIBUTE_TAG_INFO art = {0};
    BYTE punkt[1024] = {0};
    GetFileInformationByHandleEx(f, FileAttributeTagInfo, &art, sizeof art);
    erst = DeviceIoControl(f, FSCTL_GET_REPARSE_POINT, NULL, 0, punkt, sizeof punkt, &geschrieben, NULL);
    WORD *w = (WORD *)punkt;
    wchar_t *name = (wchar_t *)(punkt + 20 + w[6]);
    say(L"punkt %#lx %#lx lesen %lu %#lx ziel %d laenge %d", art.FileAttributes, art.ReparseTag, erst, *(DWORD *)punkt, !lstrcmpW(name, ziel), geschrieben == 8u + w[2]);
    CloseHandle(f);
    DeleteFileW(ziel);
    erst = GetFileAttributesW(verweis);
    say(L"ohne ziel %#lx weg %d", erst, DeleteFileW(verweis));

    /* Land des Benutzers */
    typedef int(WINAPI * geoname_t)(LPWSTR, int);
    geoname_t geoname = (geoname_t)(void *)GetProcAddress(GetModuleHandleW(L"kernel32"), "GetUserDefaultGeoName");
    wchar_t land[8] = L"", iso[8] = L"";
    GEOID ort = GetUserGeoID(GEOCLASS_NATION);
    int n1 = geoname(land, 8), n2 = GetGeoInfoW(ort, GEO_ISO2, iso, 8, 0);
    int n3 = geoname(land, 2);
    say(L"land %d %d %d fehler %lu gleich %d", n1, n2, n3, GetLastError(), ort > 0 && !lstrcmpW(land, iso));

    /* Mitgebrachte Zeitzone: New York */
    TIME_ZONE_INFORMATION ny = {300, L"", {0, 11, 0, 1, 2}, 0, L"", {0, 3, 0, 2, 2}, -60};
    SYSTEMTIME sommer = {2026, 7, 0, 10, 12}, winter = {2026, 1, 0, 10, 12}, o1, o2, z1;
    SystemTimeToTzSpecificLocalTime(&ny, &sommer, &o1);
    SystemTimeToTzSpecificLocalTime(&ny, &winter, &o2);
    TzSpecificLocalTimeToSystemTime(&ny, &o1, &z1);
    say(L"zeitzone %u %u zurueck %u", o1.wHour, o2.wHour, z1.wHour);
    return 0;
}
