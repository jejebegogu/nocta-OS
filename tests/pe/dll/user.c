/* Programm mit mitgelieferten DLLs (KI-PE-018): Importe aus lib.dll (die ihrerseits dep.dll
 * importiert), LoadLibrary/GetProcAddress nach Name und Ordinal, Weiterleitung, Datenexport,
 * GetModuleHandle(Ex), GetModuleFileName, DllMain bei Threads, FreeLibrary. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define CHECK(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s (LastError=%lu)\n", __LINE__, #c, GetLastError()); return 1; } } while (0)

__declspec(dllimport) int nocta_add(int, int);
__declspec(dllimport) int nocta_mul(int, int);
__declspec(dllimport) int nocta_attached(void);
__declspec(dllimport) int nocta_threads(void);
__declspec(dllimport) const char *nocta_path(void);
__declspec(dllimport) extern int nocta_global;

static DWORD WINAPI worker(LPVOID p) { (void)p; return 7; }

int main(void) {
    printf("import=%d %d\n", nocta_add(2, 3), nocta_mul(6, 7));
    printf("daten=%d\n", nocta_global);
    printf("attach=%d\n", nocta_attached());
    const char *p = nocta_path();
    printf("pfad=%s\n", strstr(p, "lib.dll") && (p[1] == ':') ? "ok" : p);

    HMODULE h = GetModuleHandleA("lib.dll");
    CHECK(h != NULL && GetModuleHandleA("LIB") == h);
    CHECK(LoadLibraryA("lib.dll") == h);
    int (*add)(int, int) = (int (*)(int, int))GetProcAddress(h, "nocta_add");
    int (*add5)(int, int) = (int (*)(int, int))GetProcAddress(h, MAKEINTRESOURCEA(5));
    CHECK(add && add == add5 && add(40, 2) == 42);
    int (*len)(const char *) = (int (*)(const char *))GetProcAddress(h, "nocta_len");
    CHECK(len && len("Nocta") == 5);
    CHECK(*(int *)GetProcAddress(h, "nocta_global") == 42);
    CHECK(GetProcAddress(h, "gibt_es_nicht") == NULL && GetLastError() == ERROR_PROC_NOT_FOUND);
    HMODULE from = NULL;
    CHECK(GetModuleHandleExA(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                             (LPCSTR)add, &from) && from == h);
    char path[MAX_PATH];
    CHECK(GetModuleFileNameA(h, path, sizeof path) && strstr(path, "lib.dll"));
    CHECK(GetModuleHandleA("dep.dll") != NULL);
    printf("getprocaddress=ok\n");

    HANDLE t = CreateThread(NULL, 0, worker, NULL, 0, NULL);
    CHECK(t && WaitForSingleObject(t, 5000) == WAIT_OBJECT_0);
    printf("threads=%d\n", nocta_threads());

    CHECK(LoadLibraryA("fehlt_wirklich.dll") == NULL && GetLastError() == ERROR_MOD_NOT_FOUND);
    CHECK(FreeLibrary(h));
    CHECK(nocta_add(1, 1) == 2); /* noch geladen: Import hält einen Verweis */
    printf("fertig\n");
    return 0;
}
