// Was Dienste und Installationsclients brauchen: private Namensräume, Sitzungen, Neustart-Manager, Registry-Reste,
// Sicherheitsbeschreibungen, Tätigkeitskennungen und breites sscanf.
#define _WIN32_WINNT 0x0A00
#define COBJMACROS
#define INITGUID
#include <windows.h>
#include <evntprov.h>
#include <restartmanager.h>
#include <shlobj.h>
#include <shlwapi.h>
#include <userenv.h>
#include <wtsapi32.h>
#include <stdio.h>

static HANDLE boundary(const WCHAR *name) {
    BYTE sid[SECURITY_MAX_SID_SIZE];
    DWORD n = sizeof sid;
    HANDLE b = CreateBoundaryDescriptorW(name, 0);
    CreateWellKnownSid(WinWorldSid, NULL, sid, &n);
    printf("grenze %d %d\n", b != NULL, AddSIDToBoundaryDescriptor(&b, sid));
    return b;
}
static void child(void) {
    HANDLE b = boundary(L"nocta-test"), ns, e;
    ns = CreatePrivateNamespaceW(NULL, b, L"drin");
    printf("kind anlegen %d %lu\n", ns != NULL, GetLastError());
    e = OpenEventW(SYNCHRONIZE, FALSE, L"drin\\da");
    printf("kind ohne raum %d\n", e != NULL);
    ns = OpenPrivateNamespaceW(b, L"drin");
    e = OpenEventW(SYNCHRONIZE, FALSE, L"drin\\da");
    printf("kind oeffnen %d ereignis %d\n", ns != NULL, e != NULL && WaitForSingleObject(e, 0) == WAIT_OBJECT_0);
    fflush(stdout);
}
static void namespaces(const char *self) {
    char line[MAX_PATH + 16];
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    HANDLE b = boundary(L"nocta-test"), ns, e, m;
    ns = OpenPrivateNamespaceW(b, L"mein");
    printf("noch keiner %d %lu\n", ns != NULL, GetLastError());
    ns = CreatePrivateNamespaceW(NULL, b, L"mein");
    e = CreateEventW(NULL, TRUE, TRUE, L"mein\\da");
    m = OpenEventW(SYNCHRONIZE, FALSE, L"da");
    printf("angelegt %d %d aussen %d\n", ns != NULL, e != NULL, m != NULL);
    fflush(stdout);
    sprintf(line, "\"%s\" kind", self);
    CreateProcessA(NULL, line, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi);
    WaitForSingleObject(pi.hProcess, 20000);
    DeleteBoundaryDescriptor(b);
    printf("zu %d %d\n", ClosePrivateNamespace(ns, 0), ClosePrivateNamespace(ns, 0));
}
static void registry(void) {
    HKEY k, u;
    WCHAR t[64];
    BYTE sd[256];
    LONG n = sizeof t, e;
    DWORD need = sizeof sd;
    RegCreateKeyW(HKEY_CURRENT_USER, L"Software\\NoctaClient\\alt\\tief", &k);
    RegSetValueExW(k, L"", 0, REG_SZ, (const BYTE *)L"wert", 10);
    e = RegQueryValueW(HKEY_CURRENT_USER, L"Software\\NoctaClient\\alt\\tief", t, &n);
    printf("standard %ld %ls %ld\n", e, t, n);
    n = sizeof t;
    e = RegQueryValueW(HKEY_CURRENT_USER, L"Software\\NoctaClient\\alt", t, &n);
    printf("leer %ld [%ls] %ld\n", e, t, n);
    e = RegRenameKey(HKEY_CURRENT_USER, L"Software\\NoctaClient\\alt", L"neu");
    n = sizeof t;
    printf("umbenannt %ld offen %ld\n", e, RegQueryValueW(k, NULL, t, &n));
    n = sizeof t;
    e = RegQueryValueW(HKEY_CURRENT_USER, L"Software\\NoctaClient\\neu\\tief", t, &n);
    printf("neu %ld %ls alt %ld\n", e, t, RegQueryValueW(HKEY_CURRENT_USER, L"Software\\NoctaClient\\alt", t, &n));
    e = RegGetKeySecurity(k, DACL_SECURITY_INFORMATION, sd, &need);
    printf("rechte %ld %d %ld\n", e, IsValidSecurityDescriptor(sd), RegSetKeySecurity(k, DACL_SECURITY_INFORMATION, sd));
    RegCloseKey(k);
    e = RegOpenCurrentUser(KEY_READ, &u);
    printf("benutzer %ld %ld\n", e, RegOpenKeyW(u, L"Software\\NoctaClient\\neu", &k));
    RegCloseKey(k);
    RegCloseKey(u);
    e = SHDeleteKeyW(HKEY_CURRENT_USER, L"Software\\NoctaClient");
    printf("weg %ld %ld\n", e, RegOpenKeyW(HKEY_CURRENT_USER, L"Software\\NoctaClient", &k));
}
static void sessions(void) {
    WTS_SESSION_INFOW *s = NULL;
    DWORD n = 0;
    HANDLE t = NULL;
    PROFILEINFOW p = {sizeof p};
    HKEY k = NULL;
    BOOL ok = WTSEnumerateSessionsW(WTS_CURRENT_SERVER_HANDLE, 0, 1, &s, &n);
    printf("sitzungen %d %lu: %lu %ls %d\n", ok, n, s->SessionId, s->pWinStationName, s->State);
    WTSFreeMemory(s);
    printf("token %d %d\n", WTSQueryUserToken(1, &t), WTSQueryUserToken(7, (HANDLE *)&k));
    ok = LoadUserProfileW(t, &p);
    printf("profil %d %ld", ok, RegOpenKeyW((HKEY)p.hProfile, L"Software", &k));
    RegCloseKey(k);
    printf(" %d\n", UnloadUserProfile(t, p.hProfile));
    printf("als er %d\n", ImpersonateLoggedOnUser(t));
    CloseHandle(t);
}
static void restart(void) {
    WCHAR key[CCH_RM_SESSION_KEY + 1], path[MAX_PATH];
    const WCHAR *files[1] = {path};
    RM_PROCESS_INFO info[4];
    DWORD s = 9, why = 9, e;
    UINT need = 0, n = 0;
    FILETIME start, x;
    HANDLE f;
    GetTempPathW(MAX_PATH, path);
    lstrcatW(path, L"nocta-rm.txt");
    f = CreateFileW(path, GENERIC_WRITE, FILE_SHARE_READ, NULL, CREATE_ALWAYS, 0, NULL);
    e = RmStartSession(&s, 0, key);
    printf("neustart %lu %d %lu\n", e, lstrlenW(key), RmRegisterResources(s, 1, files, 0, NULL, 0, NULL));
    e = RmGetList(s, &need, &n, NULL, &why);
    printf("zu klein %lu %u\n", e, need);
    n = 4;
    e = RmGetList(s, &need, &n, info, &why);
    GetProcessTimes(GetCurrentProcess(), &start, &x, &x, &x);
    printf("liste %lu %u ich %d name %ls zeit %d grund %lu\n", e, n, info[0].Process.dwProcessId == GetCurrentProcessId(), info[0].strAppName,
           !memcmp(&start, &info[0].Process.ProcessStartTime, 8), why);
    CloseHandle(f);
    n = 4;
    e = RmGetList(s, &need, &n, info, &why);
    printf("frei %lu %u ende %lu", e, n, RmEndSession(s));
    printf(" %lu\n", RmEndSession(s));
    DeleteFileW(path);
}
/* Kindprozesse mit einer Fehlerausgabe, die niemand mehr liest: „laut“ löst eine Diagnose von Nocta aus, „schnell“ bricht
 * sich mit __fastfail ab */
static void loud(void) {
    NOTIFYICONDATAW n = {sizeof n};
    Shell_NotifyIconW(NIM_ADD, &n);
    ExitProcess(5);
}
static void endings(const char *self) {
    static const char *what[] = {"laut", "schnell"};
    int i;
    for (i = 0; i < 2; i++) {
        STARTUPINFOA si = {sizeof si};
        PROCESS_INFORMATION pi;
        SECURITY_ATTRIBUTES sa = {sizeof sa, NULL, TRUE};
        HANDLE r, w;
        char line[600];
        DWORD code = 0;
        CreatePipe(&r, &w, &sa, 0);
        CloseHandle(r);
        si.dwFlags = STARTF_USESTDHANDLES;
        si.hStdOutput = si.hStdError = w;
        wsprintfA(line, "\"%s\" %s", self, what[i]);
        CreateProcessA(NULL, line, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi);
        CloseHandle(w);
        WaitForSingleObject(pi.hProcess, 20000);
        GetExitCodeProcess(pi.hProcess, &code);
        printf("%s endet mit %#lx\n", what[i], code);
    }
}
/* Datenstrom über einer Datei */
static void stream(void) {
    WCHAR path[MAX_PATH], other[MAX_PATH];
    char b[16] = "";
    IStream *s = NULL, *m = NULL;
    LARGE_INTEGER at;
    ULARGE_INTEGER pos, r, w, n;
    STATSTG st;
    ULONG got = 0;
    HRESULT a, c, d, e;
    GetTempPathW(MAX_PATH, path);
    lstrcatW(path, L"nocta-strom.bin");
    DeleteFileW(path);
    a = SHCreateStreamOnFileEx(path, STGM_READ, 0, FALSE, NULL, &s);
    c = SHCreateStreamOnFileEx(path, STGM_READWRITE, FILE_ATTRIBUTE_NORMAL, TRUE, NULL, &s);
    d = SHCreateStreamOnFileEx(path, STGM_READWRITE, FILE_ATTRIBUTE_NORMAL, TRUE, NULL, &m);
    printf("strom %#lx %#lx %#lx %d\n", a, c, d, m == NULL);
    a = IStream_Write(s, "0123456789", 10, &got);
    at.QuadPart = -4;
    c = IStream_Seek(s, at, STREAM_SEEK_END, &pos);
    printf("schreiben %#lx %lu, springen %#lx %d", a, got, c, (int)pos.QuadPart);
    a = IStream_Read(s, b, 8, &got);
    printf(", lesen %#lx %lu %.4s\n", a, got, b);
    pos.QuadPart = 7;
    a = IStream_SetSize(s, pos);
    c = IStream_Stat(s, &st, STATFLAG_DEFAULT);
    lstrcpynW(other, st.pwcsName, MAX_PATH);
    CoTaskMemFree(st.pwcsName);
    printf("groesse %#lx %#lx %d art %lu modus %lu name %d zeit %d\n", a, c, (int)st.cbSize.QuadPart, st.type, st.grfMode,
           !lstrcmpW(path, other), st.mtime.dwHighDateTime > 0x01D00000);
    m = SHCreateMemStream(NULL, 0);
    at.QuadPart = 2;
    IStream_Seek(s, at, STREAM_SEEK_SET, NULL);
    n.QuadPart = 100;
    a = IStream_CopyTo(s, m, n, &r, &w);
    at.QuadPart = 0;
    IStream_Seek(m, at, STREAM_SEEK_SET, NULL);
    memset(b, 0, sizeof b);
    IStream_Read(m, b, 15, NULL);
    IStream_Release(m);
    c = IStream_Clone(s, &m);
    d = IStream_QueryInterface(s, &IID_ISequentialStream, (void **)&m);
    IStream_Release(s);
    printf("kopie %#lx %d %d %s, clone %#lx, frage %#lx, rest %lu\n", a, (int)r.QuadPart, (int)w.QuadPart, b, c, d, IStream_Release(m));
    e = SHCreateStreamOnFileW(path, STGM_READ, &s);
    a = IStream_Write(s, "x", 1, &got);
    printf("nur lesen %#lx %d %lu\n", e, FAILED(a), got);
    IStream_Release(s);
    DeleteFileW(path);
}
int main(int argc, char **argv) {
    GUID a = {1}, b;
    WCHAR w[20] = L"Grün", dir[MAX_PATH], *id;
    CLSID shell = {0x88d96a05, 0xf192, 0x11d4, {0xa6, 0x5f, 0x00, 0x40, 0x96, 0x32, 0x51, 0xe5}};
    char narrow[8] = "";
    int x = 0;
    ULONG e;
    if (argc > 1 && !strcmp(argv[1], "laut")) loud();
    if (argc > 1 && !strcmp(argv[1], "schnell")) __fastfail(7);
    if (argc > 1) { child(); return 0; }
    namespaces(argv[0]);
    registry();
    sessions();
    restart();
    stream();
    endings(argv[0]);
    EventActivityIdControl(EVENT_ACTIVITY_CTRL_SET_ID, &a);
    e = EventActivityIdControl(EVENT_ACTIVITY_CTRL_GET_ID, &b);
    printf("taetigkeit %lu %d", e, b.Data1 == 1);
    EventActivityIdControl(EVENT_ACTIVITY_CTRL_CREATE_SET_ID, &b);
    EventActivityIdControl(EVENT_ACTIVITY_CTRL_GET_ID, &a);
    printf(" %d %d\n", b.Data1 == 1, memcmp(&a, &b, 16) != 0);
    x = swscanf(L"12 Größe kurz x", L"%d %19s %7hs", &x, w, narrow);
    printf("lesen %d %d %s\n", x, lstrcmpW(w, L"Größe"), narrow);
    GetTempPathW(MAX_PATH, dir);
    lstrcatW(dir, L"nocta-a\\b\\c");
    x = SHCreateDirectoryExW(NULL, dir, NULL);
    printf("ordner %d %d", x, SHCreateDirectoryExW(NULL, dir, NULL));
    for (x = 0; x < 3; x++) { RemoveDirectoryW(dir); PathRemoveFileSpecW(dir); }
    printf(" %d %ls\n", SHCreateDirectoryExW(NULL, L"nur\\so", NULL), PathBuildRootW(w, 2));
    x = ProgIDFromCLSID(&shell, &id);
    printf("name %#x %ls\n", x, x ? L"-" : id);
    return 0;
}
