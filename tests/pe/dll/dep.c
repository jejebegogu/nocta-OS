/* Zweite Test-DLL: wird von lib.dll importiert (rekursives Laden). */
#include <windows.h>

__declspec(dllexport) int dep_mul(int a, int b) { return a * b; }
