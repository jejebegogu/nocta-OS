/* Ressourcen ändern (BeginUpdateResource …), aufzählen, FLS, Pfad-Hilfen. */
#include <windows.h>
#include <shlobj.h>
#include <stdio.h>

static int fehler = 0;
#define PRUEFE(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s\n", __LINE__, #c); fehler = 1; } } while (0)

static int langs, names;
static BOOL CALLBACK on_lang(HMODULE m, LPCWSTR t, LPCWSTR n, WORD l, LONG_PTR p) {
    (void)m; (void)t; (void)n; (void)p;
    if (l == 1031 || l == 1033) langs++;
    return TRUE;
}
static BOOL CALLBACK on_name(HMODULE m, LPCWSTR t, LPWSTR n, LONG_PTR p) {
    (void)m; (void)t; (void)p;
    if (!IS_INTRESOURCE(n) && lstrcmpW(n, L"NOCTA") == 0) names++;
    return TRUE;
}

static int fls_freed;
static void WINAPI fls_cb(void *v) { if (v == (void *)0x1234) fls_freed++; }
static DWORD fls_index;
static DWORD WINAPI worker(void *p) {
    (void)p;
    FlsSetValue(fls_index, (void *)0x1234);
    return FlsGetValue(fls_index) == (void *)0x1234 ? 0 : 1;
}

int main(void) {
    WCHAR self[MAX_PATH], copy[MAX_PATH];
    GetModuleFileNameW(NULL, self, MAX_PATH);
    wsprintfW(copy, L"%s.kopie.exe", self);
    PRUEFE(CopyFileW(self, copy, FALSE));
    HANDLE u = BeginUpdateResourceW(copy, FALSE);
    PRUEFE(u != NULL);
    static const char de[] = "hallo welt", en[] = "hello world";
    PRUEFE(UpdateResourceW(u, RT_RCDATA, L"nocta", 1031, (void *)de, sizeof de));
    PRUEFE(UpdateResourceW(u, RT_RCDATA, L"nocta", 1033, (void *)en, sizeof en));
    PRUEFE(UpdateResourceW(u, RT_RCDATA, MAKEINTRESOURCEW(7), 0, (void *)de, 5));
    PRUEFE(UpdateResourceW(u, RT_RCDATA, MAKEINTRESOURCEW(7), 0, NULL, 0)); /* wieder löschen */
    PRUEFE(EndUpdateResourceW(u, FALSE));
    HMODULE m = LoadLibraryExW(copy, NULL, LOAD_LIBRARY_AS_DATAFILE);
    PRUEFE(m != NULL);
    HRSRC r = FindResourceExW(m, (LPCWSTR)RT_RCDATA, L"NOCTA", 1031);
    PRUEFE(r && SizeofResource(m, r) == sizeof de && lstrcmpA((char *)LockResource(LoadResource(m, r)), de) == 0);
    PRUEFE(FindResourceW(m, MAKEINTRESOURCEW(7), (LPCWSTR)RT_RCDATA) == NULL);
    PRUEFE(EnumResourceLanguagesW(m, (LPCWSTR)RT_RCDATA, L"nocta", on_lang, 0) && langs == 2);
    PRUEFE(EnumResourceNamesW(m, (LPCWSTR)RT_RCDATA, on_name, 0) && names == 1);
    FreeLibrary(m);
    /* Die geänderte Datei ist weiter ein lauffähiges Programm */
    STARTUPINFOW si = {sizeof si};
    PROCESS_INFORMATION pi;
    WCHAR cmd[MAX_PATH + 16];
    wsprintfW(cmd, L"\"%s\" kind", copy);
    printf("ressourcen=%s\n", fehler ? "FEHLER" : "ok");
    fflush(stdout);
    if (lstrcmpA(GetCommandLineA() + lstrlenA(GetCommandLineA()) - 4, "kind") == 0) return 42;
    PRUEFE(CreateProcessW(NULL, cmd, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi));
    WaitForSingleObject(pi.hProcess, 10000);
    DWORD code = 0;
    GetExitCodeProcess(pi.hProcess, &code);
    PRUEFE(code == 42);
    DeleteFileW(copy);
    printf("lauffaehig=%s\n", fehler ? "FEHLER" : "ok");

    fls_index = FlsAlloc(fls_cb);
    PRUEFE(fls_index != FLS_OUT_OF_INDEXES);
    HANDLE t = CreateThread(NULL, 0, worker, NULL, 0, NULL);
    WaitForSingleObject(t, 5000);
    GetExitCodeThread(t, &code);
    PRUEFE(code == 0 && fls_freed == 1); /* Rückruf beim Thread-Ende */
    PRUEFE(FlsGetValue(fls_index) == NULL);
    FlsSetValue(fls_index, (void *)0x1234);
    PRUEFE(FlsFree(fls_index) && fls_freed == 2); /* Rückruf bei FlsFree */
    printf("fls=%s\n", fehler ? "FEHLER" : "ok");

    HANDLE f = CreateFileW(self, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    WCHAR fin[MAX_PATH];
    DWORD n = GetFinalPathNameByHandleW(f, fin, MAX_PATH, 0);
    PRUEFE(n > 4 && fin[0] == '\\' && fin[2] == '?' && lstrcmpiW(fin + 4, self) == 0);
    PRUEFE(GetFinalPathNameByHandleW(f, fin, 3, 0) == n + 1);
    CloseHandle(f);
    WCHAR dir[MAX_PATH];
    wsprintfW(dir, L"%s.ordner\\a\\b", self);
    PRUEFE(SHPathPrepareForWriteW(NULL, NULL, dir, 0) != S_OK);
    PRUEFE(SHPathPrepareForWriteW(NULL, NULL, dir, 1 /* SHPPFW_DIRCREATE */) == S_OK);
    PRUEFE(GetFileAttributesW(dir) & FILE_ATTRIBUTE_DIRECTORY);
    /* aufräumen: b, a, ordner */
    for (int i = 0; i < 3; i++) {
        RemoveDirectoryW(dir);
        *wcsrchr(dir, L'\\') = 0;
    }
    SHSTOCKICONINFO sii = {sizeof sii};
    PRUEFE(SHGetStockIconInfo(SIID_SHIELD, SHGSI_ICON, &sii) == S_OK && sii.hIcon != NULL);
    PRUEFE(GetSystemWow64DirectoryW(dir, MAX_PATH) > 0 && lstrcmpiW(dir, L"C:\\Windows\\SysWOW64") == 0);
    printf("pfade=%s\n", fehler ? "FEHLER" : "ok");
    printf("fertig\n");
    return fehler;
}
