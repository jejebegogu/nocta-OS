/* Dateiabbildungen, Dateikennung, harte Links, Laufwerke, Prozess-/Speicherstatus,
 * Dateisicherheit und CRT-Deskriptoren (Bedarf von 7-Zip). */
#include <windows.h>
#include <io.h>
#include <stdio.h>
#include <string.h>

static int fehler = 0;
#define PRUEFE(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s (Fehler %lu)\n", __LINE__, #c, GetLastError()); fehler = 1; } } while (0)

int main(void) {
    WCHAR self[MAX_PATH], a[MAX_PATH], b[MAX_PATH], c[MAX_PATH];
    GetModuleFileNameW(NULL, self, MAX_PATH);
    wsprintfW(a, L"%s.map", self);
    wsprintfW(b, L"%s.link", self);
    wsprintfW(c, L"%s.moved", self);
    DeleteFileW(a); DeleteFileW(b); DeleteFileW(c);

    /* Abbildung der Auslagerungsdatei, benannt, zweites Handle über den Namen */
    HANDLE m1 = CreateFileMappingW(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE, 0, 100000, L"Local\\nocta-test");
    PRUEFE(m1 && GetLastError() == 0);
    HANDLE m2 = OpenFileMappingW(FILE_MAP_READ, FALSE, L"Local\\nocta-test");
    PRUEFE(m2 != NULL);
    HANDLE m3 = CreateFileMappingW(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE, 0, 100000, L"Local\\nocta-test");
    PRUEFE(m3 && GetLastError() == ERROR_ALREADY_EXISTS);
    char *w = MapViewOfFile(m1, FILE_MAP_WRITE, 0, 0, 0);
    const char *r = MapViewOfFile(m2, FILE_MAP_READ, 0, 0, 4096);
    PRUEFE(w && r);
    if (w && r) {
        strcpy(w + 10, "geteilt");
        PRUEFE(strcmp(r + 10, "geteilt") == 0);
        MEMORY_BASIC_INFORMATION mbi;
        PRUEFE(VirtualQuery(r, &mbi, sizeof mbi) && mbi.Type == MEM_MAPPED);
    }
    PRUEFE(MapViewOfFile(m2, FILE_MAP_WRITE, 0, 0, 0) == NULL && GetLastError() == ERROR_ACCESS_DENIED);
    PRUEFE(MapViewOfFile(m1, FILE_MAP_READ, 0, 4096, 0) == NULL && GetLastError() == ERROR_MAPPED_ALIGNMENT);
    PRUEFE(UnmapViewOfFile(w) && UnmapViewOfFile((void *)r));
    PRUEFE(!UnmapViewOfFile((void *)r) && GetLastError() == ERROR_INVALID_ADDRESS);
    CloseHandle(m1); CloseHandle(m2); CloseHandle(m3);
    PRUEFE(OpenFileMappingW(FILE_MAP_READ, FALSE, L"Local\\nocta-test") == NULL && GetLastError() == ERROR_FILE_NOT_FOUND);

    /* Dateigestützt: Schreiben über die Ansicht landet in der Datei, Datei wächst auf 8192 */
    HANDLE f = CreateFileW(a, GENERIC_READ | GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    DWORD n;
    WriteFile(f, "Hallo", 5, &n, NULL);
    HANDLE fm = CreateFileMappingW(f, NULL, PAGE_READWRITE, 0, 8192, NULL);
    PRUEFE(fm != NULL);
    char *v = MapViewOfFile(fm, FILE_MAP_ALL_ACCESS, 0, 0, 0);
    PRUEFE(v && memcmp(v, "Hallo", 5) == 0);
    if (v) { memcpy(v + 8000, "Ende", 4); PRUEFE(FlushViewOfFile(v, 0)); UnmapViewOfFile(v); }
    CloseHandle(fm);
    char buf[8];
    SetFilePointer(f, 8000, NULL, FILE_BEGIN);
    PRUEFE(ReadFile(f, buf, 4, &n, NULL) && n == 4 && memcmp(buf, "Ende", 4) == 0);
    PRUEFE(GetFileSize(f, NULL) == 8192);
    CloseHandle(f);
    printf("mapping=ok\n");

    /* Dateikennung und harte Links */
    PRUEFE(CreateHardLinkW(b, a, NULL));
    BY_HANDLE_FILE_INFORMATION i1, i2;
    HANDLE h1 = CreateFileW(a, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    HANDLE h2 = CreateFileW(b, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    PRUEFE(GetFileInformationByHandle(h1, &i1) && GetFileInformationByHandle(h2, &i2));
    PRUEFE(i1.nNumberOfLinks == 2 && i1.nFileSizeLow == 8192 && i1.nFileSizeHigh == 0);
    PRUEFE(i1.nFileIndexLow == i2.nFileIndexLow && i1.nFileIndexHigh == i2.nFileIndexHigh);
    PRUEFE(i1.dwVolumeSerialNumber == i2.dwVolumeSerialNumber && (i1.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) == 0);
    CloseHandle(h1); CloseHandle(h2);
    PRUEFE(MoveFileWithProgressW(b, c, NULL, NULL, MOVEFILE_REPLACE_EXISTING));
    PRUEFE(GetFileAttributesW(b) == INVALID_FILE_ATTRIBUTES && GetFileAttributesW(c) != INVALID_FILE_ATTRIBUTES);
    WIN32_FIND_STREAM_DATA sd;
    PRUEFE(FindFirstStreamW(a, FindStreamInfoStandard, &sd, 0) == INVALID_HANDLE_VALUE && GetLastError() == ERROR_HANDLE_EOF);
    printf("dateien=ok\n");

    /* Dateisicherheit: Rechte lesen, DACL ohne Schreibrecht setzen = schreibgeschützt */
    DWORD need = 0;
    PRUEFE(!GetFileSecurityW(a, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, NULL, 0, &need) && GetLastError() == ERROR_INSUFFICIENT_BUFFER && need > 20);
    BYTE sdbuf[512];
    PRUEFE(GetFileSecurityW(a, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, sdbuf, sizeof sdbuf, &need));
    PSID owner; BOOL def, present; PACL dacl;
    PRUEFE(GetSecurityDescriptorOwner(sdbuf, &owner, &def) && owner && IsValidSid(owner));
    PRUEFE(GetSecurityDescriptorDacl(sdbuf, &present, &dacl, &def) && present && dacl && dacl->AceCount >= 1);
    BYTE aclbuf[256];
    PACL ro = (PACL)aclbuf;
    InitializeAcl(ro, sizeof aclbuf, ACL_REVISION);
    AddAccessAllowedAce(ro, ACL_REVISION, GENERIC_READ, owner);
    SECURITY_DESCRIPTOR abs;
    InitializeSecurityDescriptor(&abs, SECURITY_DESCRIPTOR_REVISION);
    SetSecurityDescriptorDacl(&abs, TRUE, ro, FALSE);
    PRUEFE(SetFileSecurityW(a, DACL_SECURITY_INFORMATION, &abs));
    PRUEFE(GetFileAttributesW(a) & FILE_ATTRIBUTE_READONLY);
    SetFileAttributesW(a, FILE_ATTRIBUTE_NORMAL);
    PRUEFE(!GetFileSecurityW(a, SACL_SECURITY_INFORMATION, sdbuf, sizeof sdbuf, &need) && GetLastError() == ERROR_PRIVILEGE_NOT_HELD);
    printf("sicherheit=ok\n");

    /* Laufwerke, Speicher, Prozesszeiten, Affinität */
    WCHAR drives[128];
    DWORD dl = GetLogicalDriveStringsW(128, drives);
    PRUEFE(dl >= 8 && lstrcmpW(drives, L"C:\\") == 0);
    PRUEFE(GetLogicalDrives() & (1 << 2));
    PRUEFE(GetLogicalDriveStringsW(2, drives) == dl + 1);
    MEMORYSTATUSEX ms = { sizeof ms };
    PRUEFE(GlobalMemoryStatusEx(&ms) && ms.ullTotalPhys > 0 && ms.ullAvailPhys <= ms.ullTotalPhys && ms.dwMemoryLoad <= 100);
    MEMORYSTATUSEX bad = { 12 };
    PRUEFE(!GlobalMemoryStatusEx(&bad) && GetLastError() == ERROR_INVALID_PARAMETER);
    FILETIME ct, et, kt, ut, now;
    PRUEFE(GetProcessTimes(GetCurrentProcess(), &ct, &et, &kt, &ut));
    GetSystemTimeAsFileTime(&now);
    ULONGLONG cs = ((ULONGLONG)ct.dwHighDateTime << 32) | ct.dwLowDateTime, ns = ((ULONGLONG)now.dwHighDateTime << 32) | now.dwLowDateTime;
    PRUEFE(cs <= ns && ns - cs < 10ULL * 60 * 10000000);
    DWORD_PTR pm, sm;
    GetProcessAffinityMask(GetCurrentProcess(), &pm, &sm);
    DWORD_PTR first = pm & (~pm + 1);
    DWORD_PTR old = SetThreadAffinityMask(GetCurrentThread(), first);
    PRUEFE(old == pm);
    PRUEFE(SetThreadAffinityMask(GetCurrentThread(), pm) == first);
    PRUEFE(GetLargePageMinimum() == 0);
    printf("system=ok\n");

    /* CRT-Deskriptoren */
    PRUEFE((HANDLE)_get_osfhandle(1) == GetStdHandle(STD_OUTPUT_HANDLE));
    PRUEFE(_get_osfhandle(999) == -1);
    PRUEFE(_isatty(1) == 0); /* Ausgabe geht in eine Pipe */
    printf("crt=ok\n");

    DeleteFileW(a); DeleteFileW(c);
    printf(fehler ? "FEHLGESCHLAGEN\n" : "fertig\n");
    return fehler;
}
