/* Zweite Test-DLL: wird von lib.dll importiert (rekursives Laden). */
#include <windows.h>

__declspec(dllexport) int dep_mul(int a, int b) { return a * b; }

/* Prozessende: DLL_PROCESS_DETACH mit lpReserved != NULL, nach lib.dll (umgekehrte Reihenfolge) */
BOOL WINAPI DllMain(HINSTANCE h, DWORD reason, LPVOID reserved) {
    (void)h;
    if (reason == DLL_PROCESS_DETACH && reserved != NULL) {
        DWORD n;
        WriteFile(GetStdHandle(STD_OUTPUT_HANDLE), "dep-detach\n", 11, &n, NULL);
    }
    return TRUE;
}
