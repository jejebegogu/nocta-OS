/* Test-DLL für den PE-DLL-Lader (KI-PE-018): Funktions- und Datenexporte, Ordinal,
 * Weiterleitung (lib.def), Import aus einer weiteren DLL, DllMain mit Prozess- und Thread-Meldungen. */
#include <windows.h>
#include <string.h>

int dep_mul(int a, int b);

static int attach_count, thread_attach, thread_detach;
static char my_path[MAX_PATH];
int nocta_global = 42;

int nocta_add(int a, int b) { return a + b; }
int nocta_mul(int a, int b) { return dep_mul(a, b); }
int nocta_attached(void) { return attach_count; }
int nocta_threads(void) { return thread_attach * 10 + thread_detach; }
const char *nocta_path(void) { return my_path; }

BOOL WINAPI DllMain(HINSTANCE h, DWORD reason, LPVOID reserved) {
    if (reason == DLL_PROCESS_ATTACH) {
        attach_count++;
        GetModuleFileNameA(h, my_path, sizeof my_path);
    } else if (reason == DLL_THREAD_ATTACH) {
        thread_attach++;
    } else if (reason == DLL_THREAD_DETACH) {
        thread_detach++;
    } else if (reason == DLL_PROCESS_DETACH && reserved != NULL) {
        DWORD n; /* Prozessende */
        WriteFile(GetStdHandle(STD_OUTPUT_HANDLE), "lib-detach\n", 11, &n, NULL);
    }
    return TRUE;
}
