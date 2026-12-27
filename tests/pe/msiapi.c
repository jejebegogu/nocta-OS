// msi.dll, wie Installationshelfer (WiX, Steam, Programme mit eigenem Updater) sie benutzen, dazu
// msiexec als Kindprozess, „Als Administrator“, HKEY_USERS, IsOS und Eigenschaften von
// Verknüpfungen. Aufruf: msiapi.exe Paket.msi
#define COBJMACROS
#define INITGUID
#include <windows.h>
#include <initguid.h>
#include <msi.h>
#include <msiquery.h>
#include <propkey.h>
#include <propsys.h>
#include <sddl.h>
#include <shlobj.h>
#include <stdio.h>

static DWORD start(const char *line) {
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    char buf[1024];
    DWORD code = 0xDEAD;
    snprintf(buf, sizeof buf, "%s", line);
    if (!CreateProcessA(NULL, buf, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi)) return GetLastError();
    WaitForSingleObject(pi.hProcess, INFINITE);
    GetExitCodeProcess(pi.hProcess, &code);
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);
    return code;
}

static void database(const char *file) {
    MSIHANDLE db, view, rec;
    char s[256], small[4];
    DWORD n;
    printf("oeffnen=%u\n", MsiOpenDatabaseA(file, MSIDBOPEN_READONLY, &db));
    MsiDatabaseOpenViewA(db, "SELECT `Value` FROM `Property` WHERE `Property` = ?", &view);
    MSIHANDLE arg = MsiCreateRecord(1);
    MsiRecordSetStringA(arg, 1, "ProductName");
    MsiViewExecute(view, arg);
    MsiCloseHandle(arg);
    printf("holen=%u\n", MsiViewFetch(view, &rec));
    n = sizeof small;
    printf("klein=%u", MsiRecordGetStringA(rec, 1, small, &n));
    printf(" laenge=%lu\n", n);
    n = sizeof s;
    MsiRecordGetStringA(rec, 1, s, &n);
    printf("name=%s felder=%u\n", s, MsiRecordGetFieldCount(rec));
    MsiCloseHandle(rec);
    printf("ende=%u\n", MsiViewFetch(view, &rec));
    MsiCloseHandle(view);

    MsiDatabaseOpenViewA(db, "SELECT `File`, `FileSize` FROM `File` ORDER BY `Sequence`", &view);
    MsiViewExecute(view, 0);
    while (MsiViewFetch(view, &rec) == 0) {
        n = sizeof s;
        MsiRecordGetStringA(rec, 1, s, &n);
        printf("datei=%s %d\n", s, MsiRecordGetInteger(rec, 2));
        MsiCloseHandle(rec);
    }
    MsiCloseHandle(view);
    MsiCloseHandle(db);
}

static void products(const char *upgrade) {
    char code[39] = "", s[256];
    DWORD n = sizeof s;
    printf("suche=%u ", MsiEnumRelatedProductsA(upgrade, 0, 0, code));
    printf("%s\n", code);
    printf("stand=%d\n", MsiQueryProductStateA(code));
    MsiGetProductInfoA(code, INSTALLPROPERTY_VERSIONSTRING, s, &n);
    printf("version=%s\n", s);
    // Besitzer: angemeldeter Benutzer; Firma und Seriennummer gibt es nicht
    char owner[64] = "", firm[8] = "x", serial[8] = "x", me[64];
    DWORD a = sizeof owner, b = sizeof firm, c = sizeof serial, m = sizeof me, one = 1;
    GetUserNameA(me, &m);
    USERINFOSTATE all = MsiGetUserInfoA(code, owner, &a, firm, &b, serial, &c);
    printf("inhaber=%d %d %lu%lu", all, !strcmp(owner, me) && a == strlen(me), b, c);
    USERINFOSTATE small = MsiGetUserInfoA(code, owner, &one, NULL, NULL, NULL, NULL);
    printf(" klein=%d %d", small, one == a);
    printf(" fremd=%d\n", MsiGetUserInfoA("{00000000-0000-0000-0000-000000000001}", owner, &a, NULL, NULL, NULL, NULL));
    printf("keins_mehr=%u\n", MsiEnumRelatedProductsA(upgrade, 0, 1, code));
}

// Wem gehört eine Komponente? So sucht Office seine eigenen Dateien
static INT WINAPI ui(LPVOID context, UINT type, LPCWSTR text) { return 0; }
static void components(const char *file) {
    MSIHANDLE db, view, rec;
    char id[64], owner[39] = "";
    DWORD n = sizeof id;
    MsiOpenDatabaseA(file, MSIDBOPEN_READONLY, &db);
    MsiDatabaseOpenViewA(db, "SELECT `ComponentId` FROM `Component`", &view);
    MsiViewExecute(view, 0);
    MsiViewFetch(view, &rec);
    MsiRecordGetStringA(rec, 1, id, &n);
    MsiCloseHandle(rec);
    MsiCloseHandle(view);
    MsiCloseHandle(db);
    printf("besitzer=%u ", MsiEnumClientsA(id, 0, owner));
    printf("%s dann=%u ", owner, MsiEnumClientsA(id, 1, owner));
    printf("fremd=%u unsinn=%u\n", MsiEnumClientsA("{11111111-2222-3333-4444-5555555555FF}", 0, owner), MsiEnumClientsA("x", 0, owner));
    INSTALLUI_HANDLERW alt = MsiSetExternalUIW(ui, 0, NULL);
    printf("oberflaeche=%d %d\n", alt == NULL, MsiSetExternalUIW(NULL, 0, NULL) == ui);
}

// Veröffentlichte Komponenten: Office findet so seine Sprachdateien
static void published(void) {
    const char *cat = "{6B1C7C5E-0A3B-4E0C-9E43-0D3C6E5A1B04}", *code = "{11111111-2222-3333-4444-555555555501}";
    char q[32], d[32], path[MAX_PATH] = "";
    DWORD nq, nd;
    UINT r;
    for (DWORD i = 0;; i++) {
        nq = sizeof q, nd = sizeof d;
        r = MsiEnumComponentQualifiersA(cat, i, q, &nq, d, &nd);
        if (r) break;
        printf("teil=%u %s %s\n", r, q, d);
    }
    printf("teil=%u\n", r);
    nq = 2, nd = sizeof d;
    printf("kurz=%u\n", MsiEnumComponentQualifiersA(cat, 0, q, &nq, d, &nd));
    printf("nutzen=%d %d\n", MsiUseFeatureA(code, "Haupt"), MsiUseFeatureA(code, "Gibtsnicht"));
    nd = sizeof path;
    r = MsiProvideQualifiedComponentA(cat, "1031", INSTALLMODE_EXISTING, path, &nd);
    printf("liefern=%u %s\n", r, strrchr(path, '\\') ? strrchr(path, '\\') + 1 : "?");
    nd = sizeof path;
    printf("fehlt=%u ", MsiProvideQualifiedComponentA(cat, "9999", INSTALLMODE_EXISTING, path, &nd));
    printf("%u\n", MsiEnumComponentQualifiersA("{11111111-2222-3333-4444-5555555555FF}", 0, q, &nq, NULL, NULL));
}

static void admin(void) {
    SID_IDENTIFIER_AUTHORITY nt = {SECURITY_NT_AUTHORITY};
    PSID sid;
    BOOL member = 2;
    BYTE known[SECURITY_MAX_SID_SIZE];
    DWORD n = sizeof known, len;
    TOKEN_ELEVATION e = {7};
    HANDLE t;
    AllocateAndInitializeSid(&nt, 2, SECURITY_BUILTIN_DOMAIN_RID, DOMAIN_ALIAS_RID_ADMINS, 0, 0, 0, 0, 0, 0, &sid);
    CheckTokenMembership(NULL, sid, &member);
    OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &t);
    GetTokenInformation(t, TokenElevation, &e, sizeof e, &len);
    printf("admin=%d erhoeht=%lu shell=%d\n", member, e.TokenIsElevated, IsUserAnAdmin());
    CreateWellKnownSid(WinBuiltinAdministratorsSid, NULL, known, &n);
    printf("sid_gleich=%d kennt=%d\n", EqualSid(sid, known), IsWellKnownSid(known, WinBuiltinAdministratorsSid));
    FreeSid(sid);
}

static void users(void) {
    HANDLE t;
    BYTE buf[256];
    DWORD n, v = 0, cb = sizeof v;
    char *sid, path[256];
    HKEY k;
    OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &t);
    GetTokenInformation(t, TokenUser, buf, sizeof buf, &n);
    ConvertSidToStringSidA(((TOKEN_USER *)buf)->User.Sid, &sid);
    snprintf(path, sizeof path, "%s\\Software\\NoctaHku", sid);
    v = 5;
    printf("hku=%ld ", RegCreateKeyExA(HKEY_USERS, path, 0, NULL, 0, KEY_ALL_ACCESS, NULL, &k, NULL));
    RegSetValueExA(k, "w", 0, REG_DWORD, (BYTE *)&v, 4);
    RegCloseKey(k);
    v = 0;
    RegGetValueA(HKEY_CURRENT_USER, "Software\\NoctaHku", "w", RRF_RT_REG_DWORD, NULL, &v, &cb);
    printf("hkcu=%lu\n", v);
    printf("standard=%ld\n", RegOpenKeyExA(HKEY_USERS, ".DEFAULT", 0, KEY_READ, &k));
}

static void link_properties(void) {
    IShellLinkW *l;
    IPropertyStore *ps;
    IPersistFile *f;
    PROPVARIANT v;
    CoInitialize(NULL);
    CoCreateInstance(&CLSID_ShellLink, NULL, CLSCTX_INPROC_SERVER, &IID_IShellLinkW, (void **)&l);
    IShellLinkW_SetPath(l, L"C:\\Windows\\System32\\cmd.exe");
    printf("eigenschaften=%lx\n", IShellLinkW_QueryInterface(l, &IID_IPropertyStore, (void **)&ps));
    // Inno Setup übergibt einen BSTR
    v.vt = VT_BSTR;
    v.bstrVal = SysAllocString(L"Nocta.Test");
    printf("setzen=%lx\n", IPropertyStore_SetValue(ps, &PKEY_AppUserModel_ID, &v));
    SysFreeString(v.bstrVal);
    IPropertyStore_Commit(ps);
    IPropertyStore_Release(ps);
    IShellLinkW_QueryInterface(l, &IID_IPersistFile, (void **)&f);
    IPersistFile_Save(f, L"C:\\test.lnk", TRUE);
    IPersistFile_Release(f);
    IShellLinkW_Release(l);

    CoCreateInstance(&CLSID_ShellLink, NULL, CLSCTX_INPROC_SERVER, &IID_IPersistFile, (void **)&f);
    printf("laden=%lx\n", IPersistFile_Load(f, L"C:\\test.lnk", STGM_READ));
    IPersistFile_QueryInterface(f, &IID_IPropertyStore, (void **)&ps);
    ZeroMemory(&v, sizeof v);
    IPropertyStore_GetValue(ps, &PKEY_AppUserModel_ID, &v);
    printf("kennung=%d %ls\n", v.vt, v.vt == VT_LPWSTR ? v.pwszVal : L"?");
    CoTaskMemFree(v.pwszVal);
    IPropertyStore_Release(ps);
    IPersistFile_Release(f);
}

int main(int argc, char **argv) {
    // Installieren aus dem eigenen Prozess heraus
    if (argc == 3 && !strcmp(argv[1], "direkt")) {
        MsiSetInternalUI(INSTALLUILEVEL_NONE, NULL);
        printf("direkt=%u\n", MsiInstallProductA(argv[2], ""));
        return 0;
    }
    if (argc > 2) {
        admin();
        fflush(stdout);
        return 70000;
    }
    char line[1024], self[MAX_PATH];
    database(argv[1]);
    snprintf(line, sizeof line, "msiexec /i \"%s\" /qn", argv[1]);
    printf("installieren=%lu\n", start(line));
    products("{6B1C7C5E-0A3B-4E0C-9E43-0D3C6E5A1B01}");
    components(argv[1]);
    published();
    printf("entfernen=%lu\n", start("msiexec /x {11111111-2222-3333-4444-555555555501} /qn"));
    printf("unbekannt=%lu\n", start("msiexec /x {11111111-2222-3333-4444-555555555501} /qn"));
    printf("kein_paket=%lu\n", start("msiexec /i C:\\gibtsnicht.msi /qn"));
    admin();
    fflush(stdout);
    GetModuleFileNameA(NULL, self, sizeof self);
    SHELLEXECUTEINFOA se = {sizeof se};
    DWORD code = 0;
    se.fMask = SEE_MASK_NOCLOSEPROCESS;
    se.lpVerb = "runas";
    se.lpFile = self;
    se.lpParameters = "kind zwei";
    ShellExecuteExA(&se);
    WaitForSingleObject(se.hProcess, INFINITE);
    GetExitCodeProcess(se.hProcess, &code);
    printf("exitcode=%lu\n", code);
    BOOL (WINAPI *is_os)(DWORD) = (void *)GetProcAddress(LoadLibraryA("shlwapi.dll"), MAKEINTRESOURCEA(437));
    printf("wow=%d nt=%d\n", is_os(30), is_os(1));
    users();
    link_properties();
    return 0;
}
