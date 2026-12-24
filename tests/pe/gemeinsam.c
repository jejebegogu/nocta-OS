// Synchronisationsobjekte über Prozessgrenzen: benannt, vererbt und mit DuplicateHandle verschickt;
// Mutex eines beendeten Prozesses; Warten auf alle.
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <windows.h>

#define CHECK(x) \
    do { \
        if (!(x)) { \
            printf("FEHLER Zeile %d: %s (%lu)\n", __LINE__, #x, (unsigned long)GetLastError()); \
            fflush(stdout); \
            return 1; \
        } \
    } while (0)

static char suffix[32];
static const char *name(const char *n) {
    static char b[8][80];
    static int i;
    char *s = b[i++ % 8];
    snprintf(s, 80, "%s%s", n, suffix);
    return s;
}

static HANDLE start(const char *what, HANDLE inherited) {
    char self[MAX_PATH], cmd[512];
    GetModuleFileNameA(NULL, self, sizeof self);
    snprintf(cmd, sizeof cmd, "\"%s\" %s %s %lu", self, what, suffix, (unsigned long)(ULONG_PTR)inherited);
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    fflush(stdout);
    if (!CreateProcessA(NULL, cmd, NULL, NULL, inherited != NULL, 0, NULL, NULL, &si, &pi)) return NULL;
    CloseHandle(pi.hThread);
    return pi.hProcess;
}

static int result(HANDLE p) {
    DWORD code = 99;
    if (WaitForSingleObject(p, 20000) != WAIT_OBJECT_0) return 98;
    GetExitCodeProcess(p, &code);
    CloseHandle(p);
    return (int)code;
}

// Prozess mit benannten Objekten und einem geerbten Event
static int partner(HANDLE inherited) {
    HANDLE m = CreateMutexA(NULL, FALSE, name("Local\\NoctaMutex"));
    CHECK(m && GetLastError() == ERROR_ALREADY_EXISTS);
    CHECK(WaitForSingleObject(m, 50) == WAIT_TIMEOUT);
    CHECK(!ReleaseMutex(m) && GetLastError() == ERROR_NOT_OWNER);
    CHECK(!CreateEventA(NULL, FALSE, FALSE, name("NoctaMutex")) && GetLastError() == ERROR_INVALID_HANDLE);
    HANDLE go = OpenEventA(EVENT_ALL_ACCESS, FALSE, name("NoctaLos"));
    HANDLE sem = OpenSemaphoreA(SEMAPHORE_ALL_ACCESS, FALSE, name("NoctaZahl"));
    CHECK(go && sem);
    CHECK(!OpenEventA(EVENT_ALL_ACCESS, FALSE, name("NoctaFehlt")) && GetLastError() == ERROR_FILE_NOT_FOUND);
    HANDLE map = OpenFileMappingA(FILE_MAP_ALL_ACCESS, FALSE, name("Local\\NoctaSpeicher"));
    CHECK(map);
    char *view = MapViewOfFile(map, FILE_MAP_WRITE, 0, 0, 0);
    CHECK(view && !strcmp(view + 100000, "vom Ersten"));
    strcpy(view + 5, "vom Zweiten");
    HANDLE disk = CreateFileMappingA(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE, 0, 1, name("NoctaDatei"));
    CHECK(disk && GetLastError() == ERROR_ALREADY_EXISTS);
    char *file = MapViewOfFile(disk, FILE_MAP_READ, 0, 0, 0);
    CHECK(file && !memcmp(file, "Inhalt der Datei", 16));
    // Bereitschaft melden, dann schlafend auf den anderen Prozess warten
    CHECK(SetEvent(inherited));
    CHECK(WaitForSingleObject(go, 10000) == WAIT_OBJECT_0);
    LONG before = -1;
    CHECK(ReleaseSemaphore(sem, 2, &before) && before == 0);
    CHECK(!ReleaseSemaphore(sem, 5, NULL) && GetLastError() == ERROR_TOO_MANY_POSTS);
    // Mutex nehmen, sobald er frei ist, und damit sterben
    CHECK(WaitForSingleObject(m, 10000) == WAIT_OBJECT_0);
    CHECK(SetEvent(inherited));
    ExitProcess(7);
}

// Zählt unter dem Schutz eines benannten Mutex in einer Datei
static int counter(void) {
    HANDLE m = OpenMutexA(MUTEX_ALL_ACCESS, FALSE, name("NoctaZaehler"));
    CHECK(m);
    for (int i = 0; i < 200; i++) {
        CHECK(WaitForSingleObject(m, 20000) == WAIT_OBJECT_0);
        int n = 0;
        FILE *f = fopen(name("zahl"), "rb");
        if (f) {
            CHECK(fscanf(f, "%d", &n) == 1);
            fclose(f);
        }
        f = fopen(name("zahl"), "wb");
        CHECK(f);
        fprintf(f, "%d", n + 1);
        fclose(f);
        CHECK(ReleaseMutex(m));
    }
    return 0;
}

int main(int argc, char **argv) {
    if (argc > 3) {
        strcpy(suffix, argv[2]);
        if (!strcmp(argv[1], "partner")) return partner((HANDLE)(ULONG_PTR)strtoul(argv[3], NULL, 10));
        if (!strcmp(argv[1], "warten")) return WaitForSingleObject((HANDLE)(ULONG_PTR)strtoul(argv[3], NULL, 10), 10000) == 0 ? 5 : 6;
        return counter();
    }
    snprintf(suffix, sizeof suffix, "-%lu", (unsigned long)GetCurrentProcessId());
    SECURITY_ATTRIBUTES sa = {sizeof sa, NULL, TRUE};
    HANDLE m = CreateMutexA(NULL, TRUE, name("NoctaMutex"));
    CHECK(m && GetLastError() == 0);
    HANDLE go = CreateEventA(NULL, FALSE, FALSE, name("NoctaLos"));
    HANDLE sem = CreateSemaphoreA(NULL, 0, 3, name("NoctaZahl"));
    HANDLE ready = CreateEventA(&sa, FALSE, FALSE, NULL);
    CHECK(go && sem && ready);
    HANDLE map = CreateFileMappingA(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE, 0, 150000, name("NoctaSpeicher"));
    CHECK(map && GetLastError() == 0);
    char *view = MapViewOfFile(map, FILE_MAP_WRITE, 0, 0, 0);
    CHECK(view);
    strcpy(view + 100000, "vom Ersten");
    HANDLE f0 = CreateFileA(name("datei"), GENERIC_READ | GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_FLAG_DELETE_ON_CLOSE, NULL);
    DWORD wrote;
    CHECK(f0 != INVALID_HANDLE_VALUE && WriteFile(f0, "Inhalt der Datei", 16, &wrote, NULL));
    HANDLE disk = CreateFileMappingA(f0, NULL, PAGE_READWRITE, 0, 0, name("NoctaDatei"));
    CHECK(disk && GetLastError() == 0);
    HANDLE p = start("partner", ready);
    CHECK(p);
    CHECK(WaitForSingleObject(ready, 15000) == WAIT_OBJECT_0);
    CHECK(WaitForSingleObject(ready, 0) == WAIT_TIMEOUT);
    CHECK(!strcmp(view + 5, "vom Zweiten"));
    printf("speicher=ok\n");
    CHECK(SetEvent(go));
    HANDLE both[2] = {sem, go};
    // go hat der andere Prozess schon genommen: „alle“ darf die Semaphore nicht behalten
    CHECK(WaitForMultipleObjects(2, both, TRUE, 300) == WAIT_TIMEOUT);
    CHECK(WaitForSingleObject(sem, 5000) == WAIT_OBJECT_0);
    CHECK(SetEvent(go));
    CHECK(WaitForMultipleObjects(2, both, TRUE, 5000) == WAIT_OBJECT_0);
    CHECK(WaitForSingleObject(sem, 0) == WAIT_TIMEOUT);
    printf("benannt und geerbt=ok\n");
    CHECK(ReleaseMutex(m));
    CHECK(WaitForSingleObject(ready, 5000) == WAIT_OBJECT_0);
    CHECK(WaitForSingleObject(m, 5000) == WAIT_ABANDONED);
    CHECK(result(p) == 7);
    CHECK(ReleaseMutex(m));
    printf("verlassen=ok\n");

    // Namen verschwinden mit dem letzten Handle
    CloseHandle(go);
    CHECK(!OpenEventA(EVENT_ALL_ACCESS, FALSE, name("NoctaLos")) && GetLastError() == ERROR_FILE_NOT_FOUND);
    go = CreateEventA(NULL, TRUE, TRUE, name("NoctaLos"));
    CHECK(go && GetLastError() == 0 && WaitForSingleObject(go, 0) == WAIT_OBJECT_0);
    printf("vergessen=ok\n");

    // Handle in einen laufenden Prozess hinein verdoppeln
    HANDLE own = CreateEventA(NULL, TRUE, FALSE, NULL), there = NULL;
    HANDLE gate = CreateEventA(&sa, TRUE, FALSE, NULL);
    HANDLE w = start("warten", gate);
    CHECK(w && DuplicateHandle(GetCurrentProcess(), own, w, &there, 0, FALSE, DUPLICATE_SAME_ACCESS));
    HANDLE back = NULL;
    CHECK(DuplicateHandle(w, there, GetCurrentProcess(), &back, 0, FALSE, DUPLICATE_SAME_ACCESS));
    CHECK(SetEvent(own) && WaitForSingleObject(back, 0) == WAIT_OBJECT_0);
    CHECK(ResetEvent(back) && WaitForSingleObject(own, 0) == WAIT_TIMEOUT);
    CHECK(SetEvent(gate) && result(w) == 5);
    printf("verdoppelt=ok\n");

    HANDLE c = CreateMutexA(NULL, FALSE, name("NoctaZaehler"));
    CHECK(c);
    remove(name("zahl"));
    HANDLE ps[3];
    for (int i = 0; i < 3; i++) CHECK((ps[i] = start("zaehlen", ready)) != NULL);
    for (int i = 0; i < 3; i++) CHECK(result(ps[i]) == 0);
    int n = 0;
    FILE *f = fopen(name("zahl"), "rb");
    CHECK(f && fscanf(f, "%d", &n) == 1);
    fclose(f);
    remove(name("zahl"));
    printf("gezaehlt=%d\n", n);
    return 0;
}
