/* Speicher (reservieren/belegen), Jobs, angehaltene Prozesse, Fasern, WaitOnAddress,
 * CancelSynchronousIo, Prozessoraufbau, fremder Speicher und Kleinigkeiten der C-Laufzeit. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <process.h>
#include <rpc.h>
#include <stdio.h>
#include <string.h>

#define CHECK(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s (LastError=%lu)\n", __LINE__, #c, GetLastError()); return 1; } } while (0)

static volatile LONG word = 1;
static DWORD WINAPI waker(LPVOID p) { (void)p; Sleep(30); InterlockedExchange(&word, 2); WakeByAddressAll((void *)&word); return 0; }
static HANDLE rd, wr;
static DWORD WINAPI reader(LPVOID p) { char b; DWORD n; (void)p; return ReadFile(rd, &b, 1, &n, NULL) ? 0 : GetLastError(); }
static void __cdecl begun(void *p) { SetEvent(p); }

#ifdef _WIN64
static void *mainf, *f1, *f2; static char trail[16]; static double fsum;
static void WINAPI fib(void *p) {
    double x = 1.5; /* Gleitkommazustand über das Umschalten hinweg */
    for (int i = 0; i < 3; i++) { strcat(trail, p); x += 1; SwitchToFiber(p == (void *)"a" ? f2 : mainf); }
    fsum = x; SwitchToFiber(mainf);
}
#endif

int main(int argc, char **argv) {
    if (argc > 1 && !strcmp(argv[1], "kind")) { printf("kind laeuft\n"); fflush(stdout); return 7; }
    if (argc > 1) { Sleep(20000); return 0; }
    MEMORY_BASIC_INFORMATION mi; DWORD old;

    /* 1 GiB (64 Bit: 64 GiB) reservieren, einzelne Seiten belegen */
    SIZE_T big = sizeof(void *) == 8 ? (SIZE_T)0x1000 << 24 : (SIZE_T)256 << 20;
    char *m = VirtualAlloc(NULL, big, MEM_RESERVE, PAGE_NOACCESS);
    CHECK(m && !((UINT_PTR)m & 0xFFFF));
    CHECK(VirtualQuery(m, &mi, sizeof mi) && mi.State == MEM_RESERVE && mi.RegionSize == big);
    CHECK(!VirtualProtect(m, 1, PAGE_READWRITE, &old) && GetLastError() == ERROR_INVALID_ADDRESS);
    CHECK(VirtualAlloc(m + 0x5000, 0x1000, MEM_COMMIT, PAGE_READWRITE) == m + 0x5000);
    m[0x5000] = 5;
    CHECK(VirtualQuery(m + 0x5000, &mi, sizeof mi) && mi.State == MEM_COMMIT && mi.RegionSize == 0x1000 && mi.AllocationBase == m);
    CHECK(VirtualFree(m + 0x5000, 0x1000, MEM_DECOMMIT) && VirtualAlloc(m + 0x5000, 0x1000, MEM_COMMIT, PAGE_READWRITE) && m[0x5000] == 0);
    CHECK(!VirtualFree(m + 0x1000, 0, MEM_RELEASE) && VirtualFree(m, 0, MEM_RELEASE));
    CHECK(!VirtualAlloc(m, 0x1000, MEM_COMMIT, PAGE_READWRITE));
    printf("speicher=ok\n");

    /* Angehaltener Prozess im Job */
    char self[MAX_PATH], cmd[MAX_PATH + 16]; GetModuleFileNameA(NULL, self, sizeof self);
    sprintf(cmd, "\"%s\" kind", self);
    STARTUPINFOA si = {sizeof si}; PROCESS_INFORMATION pi; DWORD code;
    HANDLE job = CreateJobObjectA(NULL, NULL);
    CHECK(CreateProcessA(NULL, cmd, NULL, NULL, FALSE, CREATE_SUSPENDED, NULL, NULL, &si, &pi));
    CHECK(AssignProcessToJobObject(job, pi.hProcess));
    printf("angehalten\n"); fflush(stdout);
    CHECK(WaitForSingleObject(pi.hProcess, 100) == WAIT_TIMEOUT);
    CHECK(ResumeThread(pi.hThread) == 1);
    CHECK(WaitForSingleObject(pi.hProcess, 10000) == WAIT_OBJECT_0 && GetExitCodeProcess(pi.hProcess, &code) && code == 7);
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION ai;
    CHECK(QueryInformationJobObject(job, JobObjectBasicAccountingInformation, &ai, sizeof ai, NULL) && ai.TotalProcesses == 1 && ai.ActiveProcesses == 0);
    sprintf(cmd, "\"%s\" lang", self);
    CHECK(CreateProcessA(NULL, cmd, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi) && AssignProcessToJobObject(job, pi.hProcess));
    CHECK(TerminateJobObject(job, 9) && WaitForSingleObject(pi.hProcess, 10000) == WAIT_OBJECT_0 && GetExitCodeProcess(pi.hProcess, &code) && code == 9);
    printf("job=ok\n");

    /* Warten auf eine Adresse, _beginthread */
    LONG one = 1; HANDLE t = CreateThread(NULL, 0, waker, NULL, 0, NULL);
    while (word == 1) CHECK(WaitOnAddress((void *)&word, &one, sizeof one, 5000));
    WaitForSingleObject(t, INFINITE);
    HANDLE ev = CreateEventA(NULL, TRUE, FALSE, NULL);
    CHECK(_beginthread(begun, 0, ev) != (uintptr_t)-1 && WaitForSingleObject(ev, 5000) == WAIT_OBJECT_0);
    printf("warten=ok\n");

    /* Blockierendes Lesen eines anderen Threads abbrechen */
    CHECK(CreatePipe(&rd, &wr, NULL, 0));
    t = CreateThread(NULL, 0, reader, NULL, 0, NULL); Sleep(50);
    CHECK(CancelSynchronousIo(t) && WaitForSingleObject(t, 5000) == WAIT_OBJECT_0);
    CHECK(GetExitCodeThread(t, &code) && code == ERROR_OPERATION_ABORTED);
    printf("abbruch=ok\n");

    /* Prozessoraufbau, eigener Speicher, UUID, Stapelgrenzen */
    DWORD len = 0;
    CHECK(!GetLogicalProcessorInformationEx(RelationAll, NULL, &len) && GetLastError() == ERROR_INSUFFICIENT_BUFFER && len);
    char *info = malloc(len); int cores = 0;
    CHECK(GetLogicalProcessorInformationEx(RelationAll, (void *)info, &len));
    for (DWORD o = 0; o < len; o += ((SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX *)(info + o))->Size)
        cores += ((SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX *)(info + o))->Relationship == RelationProcessorCore;
    CHECK(cores >= 1);
    int v = 0; SIZE_T k;
    CHECK(ReadProcessMemory(GetCurrentProcess(), &one, &v, 4, &k) && v == 1 && k == 4);
    CHECK(!ReadProcessMemory(GetCurrentProcess(), (void *)16, &v, 4, &k));
    UUID u, w; RPC_CSTR us;
    CHECK(UuidCreate(&u) == RPC_S_OK && UuidToStringA(&u, &us) == RPC_S_OK && strlen((char *)us) == 36);
    CHECK(UuidFromStringA(us, &w) == RPC_S_OK && !memcmp(&u, &w, 16) && RpcStringFreeA(&us) == RPC_S_OK && !us);
    ULONG_PTR lo, hi; GetCurrentThreadStackLimits(&lo, &hi);
    CHECK(lo < (ULONG_PTR)&v && (ULONG_PTR)&v < hi);
    printf("system=ok\n");

#ifdef _WIN64
    mainf = ConvertThreadToFiber(NULL);
    f1 = CreateFiber(0, fib, "a"); f2 = CreateFiber(0, fib, "b");
    CHECK(mainf && f1 && f2 && GetCurrentFiber() == mainf);
    for (int i = 0; i < 4; i++) SwitchToFiber(f1);
    CHECK(!strcmp(trail, "ababab") && fsum == 4.5);
    DeleteFiber(f1); DeleteFiber(f2); CHECK(ConvertFiberToThread());
#endif
    printf("fasern=ok\nfertig\n");
    return 0;
}
