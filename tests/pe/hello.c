/* Einfachstes Testprogramm: nur kernel32, keine C-Laufzeit. */
#include <windows.h>
void __stdcall start(void) {
    const char msg[] = "Hallo von Nocta!\n";
    DWORD written = 0;
    HANDLE out = GetStdHandle(STD_OUTPUT_HANDLE);
    WriteFile(out, msg, sizeof(msg) - 1, &written, NULL);
    ExitProcess(written == sizeof(msg) - 1 ? 0 : 1);
}
