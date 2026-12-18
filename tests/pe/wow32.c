/* 32-Bit-Windows-Programm (i686, D-030): C-Laufzeit, kernel32, Zeiger unter 2 GiB,
 * Rückgaben in edx:eax und über x87, stdcall/cdecl gemischt. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>
#include <windows.h>

static int calls;
static void __cdecl at_end(void) { printf("atexit ok\n"); }

int main(int argc, char **argv) {
    printf("argc=%d argv1=%s\n", argc, argc > 1 ? argv[1] : "-");
    printf("ints: %d %u %x %lld %llu %5.2f %s %c\n", -7, 4000000000u, 0xbeef, -1234567890123LL,
           18446744073709551615ULL, 2.5, "text", 'Z');
    void *p = malloc(100);
    printf("malloc unter 2 GiB: %s\n", (unsigned)p < 0x80000000u ? "ja" : "nein");
    free(p);
    char *end;
    long v = strtol("  123abc", &end, 10);
    printf("strtol: %ld rest=%s\n", v, end);
    double d = strtod("1.5e3x", &end);
    printf("strtod: %.1f rest=%s sqrt=%.3f\n", d, end, sqrt(2.0));
    char buf[64];
    int n = snprintf(buf, sizeof buf, "%s-%d-%%", "abc", 42);
    printf("snprintf: %s (%d)\n", buf, n);
    char *home = getenv("NOCTA_WOW_TEST");
    printf("getenv: %s\n", home ? home : "(null)");
    printf("cmdline enthaelt arg: %s\n", strstr(GetCommandLineA(), "eins") ? "ja" : "nein");
    CRITICAL_SECTION cs;
    InitializeCriticalSection(&cs);
    EnterCriticalSection(&cs);
    LeaveCriticalSection(&cs);
    DeleteCriticalSection(&cs);
    printf("critical section ok\n");
    HANDLE h = CreateFileA("wow32-test.txt", GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    DWORD w = 0;
    WriteFile(h, "Datei 32 Bit\n", 13, &w, NULL);
    CloseHandle(h);
    FILE *f = fopen("wow32-test.txt", "r");
    if (f && fgets(buf, sizeof buf, f)) printf("fgets: %s", buf);
    if (f) fclose(f);
    DeleteFileA("wow32-test.txt");
    LARGE_INTEGER freq;
    QueryPerformanceFrequency(&freq);
    printf("qpf > 0: %s\n", freq.QuadPart > 0 ? "ja" : "nein");
    printf("GetLastError nach Erfolg: %lu\n", (SetLastError(0), GetLastError()));
    atexit(at_end);
    (void)calls;
    {
        typedef DWORD (WINAPI *Pid)(void);
        Pid f = (Pid)GetProcAddress(GetModuleHandleA("kernel32.dll"), "GetCurrentProcessId");
        printf("GetProcAddress: %s\n", f && f() == GetCurrentProcessId() ? "ok" : "falsch");
    }
    return 7;
}
