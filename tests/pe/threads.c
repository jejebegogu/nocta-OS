/* Threads und Synchronisation (kernel32, W4 Teil 2). */
#include <windows.h>
#include <process.h>
#include <stdio.h>

#define CHECK(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s (LastError=%lu)\n", __LINE__, #c, GetLastError()); return 1; } } while (0)

static CRITICAL_SECTION cs;
static volatile long counter;
static __thread int per_thread = 7; /* TLS (emutls oder natives TLS) */
static DWORD tls_slot;

static DWORD WINAPI adder(LPVOID p) {
    int n = (int)(INT_PTR)p;
    per_thread += n;              /* eigene Kopie pro Thread */
    TlsSetValue(tls_slot, p);
    for (int i = 0; i < 10000; i++) {
        EnterCriticalSection(&cs);
        counter++;
        LeaveCriticalSection(&cs);
    }
    if (TlsGetValue(tls_slot) != p) return 99;
    return per_thread;            /* 7 + n */
}

static void deep_exit(int code) { ExitThread(code); }
static DWORD WINAPI exiter(LPVOID p) { (void)p; deep_exit(42); return 0; }

static HANDLE ev_go;
static volatile int saw_go;
static DWORD WINAPI waiter(LPVOID p) { (void)p; WaitForSingleObject(ev_go, INFINITE); saw_go = 1; return 5; }

/* Erzeuger/Verbraucher mit SRW-Sperre und Bedingungsvariable */
static SRWLOCK lock = SRWLOCK_INIT;
static CONDITION_VARIABLE nonempty = CONDITION_VARIABLE_INIT;
static int queue[100], qn, consumed_sum;
static DWORD WINAPI consumer(LPVOID p) {
    (void)p;
    int got = 0;
    AcquireSRWLockExclusive(&lock);
    while (got < 100) {
        while (qn == 0) SleepConditionVariableSRW(&nonempty, &lock, INFINITE, 0);
        consumed_sum += queue[--qn];
        got++;
    }
    ReleaseSRWLockExclusive(&lock);
    return 0;
}

static HANDLE mtx;
static DWORD WINAPI grab_and_die(LPVOID p) { (void)p; WaitForSingleObject(mtx, INFINITE); return 0; }

static unsigned __stdcall crt_thread(void *p) { return (unsigned)(INT_PTR)p * 2; }

int main(void) {
    InitializeCriticalSection(&cs);
    tls_slot = TlsAlloc();
    TlsSetValue(tls_slot, (LPVOID)1234);

    HANDLE th[4];
    DWORD ids[4];
    for (int i = 0; i < 4; i++) {
        th[i] = CreateThread(NULL, 0, adder, (LPVOID)(INT_PTR)(i + 1), 0, &ids[i]);
        CHECK(th[i] != NULL && ids[i] != 0);
    }
    CHECK(WaitForMultipleObjects(4, th, TRUE, 10000) == WAIT_OBJECT_0);
    printf("zaehler=%ld\n", counter);
    for (int i = 0; i < 4; i++) {
        DWORD code;
        CHECK(GetExitCodeThread(th[i], &code));
        printf("thread%d=%lu\n", i, code);
        CloseHandle(th[i]);
    }
    printf("haupt_tls=%d slot=%d\n", per_thread, (int)(INT_PTR)TlsGetValue(tls_slot));

    /* ExitThread aus verschachtelter Funktion */
    HANDLE t = CreateThread(NULL, 0, exiter, NULL, 0, NULL);
    CHECK(WaitForSingleObject(t, 5000) == WAIT_OBJECT_0);
    DWORD code;
    GetExitCodeThread(t, &code);
    printf("exitthread=%lu\n", code);
    CloseHandle(t);

    /* Event, Zeitüberschreitung, angehaltener Thread */
    ev_go = CreateEventA(NULL, TRUE, FALSE, NULL);
    t = CreateThread(NULL, 0, waiter, NULL, CREATE_SUSPENDED, NULL);
    CHECK(t != NULL);
    CHECK(WaitForSingleObject(t, 50) == WAIT_TIMEOUT);
    GetExitCodeThread(t, &code);
    printf("aktiv=%lu\n", code);
    CHECK(ResumeThread(t) == 1);
    Sleep(20);
    CHECK(saw_go == 0);
    CHECK(SetEvent(ev_go));
    CHECK(WaitForSingleObject(t, 5000) == WAIT_OBJECT_0);
    printf("event=%d\n", saw_go);
    CloseHandle(t);

    /* Auto-Reset-Event und Semaphore */
    HANDLE ar = CreateEventW(NULL, FALSE, TRUE, NULL);
    CHECK(WaitForSingleObject(ar, 0) == WAIT_OBJECT_0);
    CHECK(WaitForSingleObject(ar, 0) == WAIT_TIMEOUT);
    HANDLE sem = CreateSemaphoreA(NULL, 2, 3, NULL);
    CHECK(WaitForSingleObject(sem, 0) == WAIT_OBJECT_0);
    CHECK(WaitForSingleObject(sem, 0) == WAIT_OBJECT_0);
    CHECK(WaitForSingleObject(sem, 0) == WAIT_TIMEOUT);
    LONG prev;
    CHECK(ReleaseSemaphore(sem, 3, &prev) && prev == 0);
    CHECK(!ReleaseSemaphore(sem, 1, NULL) && GetLastError() == ERROR_TOO_MANY_POSTS);
    HANDLE pair[2] = {ar, sem};
    printf("multi_any=%lu\n", WaitForMultipleObjects(2, pair, FALSE, 0));

    /* Benannter Mutex, Rekursion, verlassener Mutex */
    mtx = CreateMutexA(NULL, FALSE, "NoctaTestMutex");
    HANDLE again = CreateMutexA(NULL, FALSE, "NoctaTestMutex");
    /* Windows liefert ein weiteres Handle auf dasselbe Objekt */
    printf("name_existiert=%d\n", GetLastError() == ERROR_ALREADY_EXISTS && again && again != mtx);
    HANDLE opened = OpenMutexA(SYNCHRONIZE, FALSE, "NoctaTestMutex");
    CHECK(opened && opened != mtx);
    CHECK(!OpenMutexA(SYNCHRONIZE, FALSE, "GibtEsNicht") && GetLastError() == ERROR_FILE_NOT_FOUND);
    CHECK(!OpenEventA(SYNCHRONIZE, FALSE, "NoctaTestMutex") && GetLastError() == ERROR_INVALID_HANDLE);
    /* Schließen eines Zusatz-Handles lässt das Objekt bestehen */
    CHECK(CloseHandle(again) && CloseHandle(opened));
    CHECK(WaitForSingleObject(mtx, 0) == WAIT_OBJECT_0 && ReleaseMutex(mtx));
    t = CreateThread(NULL, 0, grab_and_die, NULL, 0, NULL);
    WaitForSingleObject(t, 5000);
    CloseHandle(t);
    printf("verlassen=%d\n", WaitForSingleObject(mtx, 1000) == WAIT_ABANDONED);
    CHECK(WaitForSingleObject(mtx, 0) == WAIT_OBJECT_0); /* rekursiv */
    CHECK(ReleaseMutex(mtx) && ReleaseMutex(mtx));
    CHECK(!ReleaseMutex(mtx) && GetLastError() == ERROR_NOT_OWNER);

    /* Erzeuger/Verbraucher */
    t = CreateThread(NULL, 0, consumer, NULL, 0, NULL);
    for (int i = 1; i <= 100; i++) {
        AcquireSRWLockExclusive(&lock);
        queue[qn++] = i;
        ReleaseSRWLockExclusive(&lock);
        WakeConditionVariable(&nonempty);
        if (i % 10 == 0) Sleep(1);
    }
    CHECK(WaitForSingleObject(t, 10000) == WAIT_OBJECT_0);
    printf("verbraucht=%d\n", consumed_sum);
    CloseHandle(t);

    /* C-Laufzeit */
    unsigned tid;
    HANDLE ct = (HANDLE)_beginthreadex(NULL, 0, crt_thread, (void *)21, 0, &tid);
    CHECK(ct != NULL);
    WaitForSingleObject(ct, 5000);
    GetExitCodeThread(ct, &code);
    printf("beginthreadex=%lu\n", code);
    CloseHandle(ct);

    DeleteCriticalSection(&cs);
    printf("fertig\n");
    return 0;
}
