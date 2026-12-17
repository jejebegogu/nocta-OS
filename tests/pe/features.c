/* Funktionstest für nocta-pe: deckt C-Laufzeit und kernel32-Grundfunktionen ab.
 * Erwartete Ausgabe steht in features.expected; Exitcode 7. */
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static __thread int tls_counter = 5;           /* statisches TLS (.tls-Sektion) */
static const char *table[] = { "rel", "oc" };  /* absolute Zeiger -> Relokationen */

static void bye(void) { printf("atexit lief\n"); }

int main(void) {
    printf("ints: %d %5d|%-4d|%04x %llu\n", -12, 42, 7, 255, 18446744073709551615ULL);
    printf("floats: %.3f %e %g\n", 3.14159, 12345.678, 0.0001);
    char buf[64];
    int n = snprintf(buf, sizeof buf, "%s-%c-%%", "abc", 'z');
    printf("snprintf: %s (%d)\n", buf, n);
    printf("reloc: %s%s\n", table[0], table[1]);

    tls_counter += 1;
    printf("tls: %d\n", tls_counter);

    CRITICAL_SECTION cs;
    InitializeCriticalSection(&cs);
    EnterCriticalSection(&cs);
    EnterCriticalSection(&cs); /* rekursiv */
    LeaveCriticalSection(&cs);
    LeaveCriticalSection(&cs);
    DeleteCriticalSection(&cs);
    printf("critical section ok\n");

    DWORD idx = TlsAlloc();
    TlsSetValue(idx, (LPVOID)0x1234);
    printf("TlsGetValue: %p\n", TlsGetValue(idx));

    unsigned char *mem = VirtualAlloc(NULL, 8192, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    mem[0] = 1; mem[8191] = 2;
    DWORD old = 0;
    BOOL ok = VirtualProtect(mem, 4096, PAGE_READONLY, &old);
    MEMORY_BASIC_INFORMATION mbi;
    VirtualQuery(mem, &mbi, sizeof mbi);
    printf("virtual: ok=%d old=%lu now=%lu size=%llu\n", ok, old, mbi.Protect, (unsigned long long)mbi.RegionSize);
    VirtualFree(mem, 0, MEM_RELEASE);

    WCHAR w[16];
    int wn = MultiByteToWideChar(CP_UTF8, 0, "Grüße", -1, w, 16);
    char back[16];
    int bn = WideCharToMultiByte(CP_UTF8, 0, w, -1, back, sizeof back, NULL, NULL);
    printf("utf: %d %d %s\n", wn, bn, back);

    SetLastError(1234);
    printf("lasterror: %lu\n", GetLastError());

    char *heap = HeapAlloc(GetProcessHeap(), HEAP_ZERO_MEMORY, 32);
    strcpy(heap, "heap ok");
    puts(heap);
    HeapFree(GetProcessHeap(), 0, heap);

    LARGE_INTEGER f;
    QueryPerformanceFrequency(&f);
    printf("qpf>0: %d\n", f.QuadPart > 0);

    fprintf(stderr, "stderr geht\n");
    atexit(bye);
    return 7;
}
