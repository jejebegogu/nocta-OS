// Threadvorrat von Windows Vista und Zeitgeber-Warteschlangen
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>

static int fails;
#define CHECK(c)                                                                      \
    do {                                                                              \
        if (!(c)) {                                                                   \
            printf("FEHLER Zeile %d: %s (GLE %lu)\n", __LINE__, #c, GetLastError()); \
            fails++;                                                                  \
        }                                                                             \
    } while (0)

static volatile LONG count, canceled, finished, own;
static HANDLE gate, done;

static void CALLBACK work(PTP_CALLBACK_INSTANCE i, void *ctx, PTP_WORK w) {
    if (GetCurrentThreadId() == (DWORD)own) fails++;
    InterlockedAdd(&count, (LONG)(LONG_PTR)ctx);
}
static void CALLBACK blocked(PTP_CALLBACK_INSTANCE i, void *ctx, PTP_WORK w) {
    WaitForSingleObject(gate, 10000);
    InterlockedIncrement(&count);
}
static void CALLBACK simple(PTP_CALLBACK_INSTANCE i, void *ctx) {
    SetEventWhenCallbackReturns(i, done);
    Sleep(20);
    if (WaitForSingleObject(done, 0) == WAIT_TIMEOUT) InterlockedAdd(&count, 100);
}
static void CALLBACK final(PTP_CALLBACK_INSTANCE i, void *ctx) { InterlockedIncrement(&finished); }
static void CALLBACK cancel(void *object, void *cleanup) {
    if (object == (void *)5 && cleanup == (void *)7) InterlockedIncrement(&canceled);
}
static void CALLBACK tick(PTP_CALLBACK_INSTANCE i, void *ctx, PTP_TIMER t) {
    if (InterlockedIncrement(&count) == 3) SetEvent(done);
}
static volatile TP_WAIT_RESULT result;
static void CALLBACK waited(PTP_CALLBACK_INSTANCE i, void *ctx, PTP_WAIT w, TP_WAIT_RESULT r) {
    result = r;
    SetEvent(done);
}
static void CALLBACK queued(void *ctx, BOOLEAN fired) {
    if (ctx == (void *)9 && fired && InterlockedIncrement(&count) == 3) SetEvent(done);
}
static DWORD WINAPI item(void *ctx) {
    SetEvent(ctx);
    return 0;
}

int main(void) {
    own = GetCurrentThreadId();
    gate = CreateEventW(NULL, TRUE, FALSE, NULL);
    done = CreateEventW(NULL, FALSE, FALSE, NULL);

    // Arbeit: jedes Einreihen ein Aufruf
    PTP_WORK w = CreateThreadpoolWork(work, (void *)2, NULL);
    CHECK(w);
    for (int i = 0; i < 50; i++) SubmitThreadpoolWork(w);
    WaitForThreadpoolWorkCallbacks(w, FALSE);
    CHECK(count == 100);
    CloseThreadpoolWork(w);

    // Wartende Aufträge halten die übrigen nicht auf: Der Vorrat wächst
    count = 0;
    w = CreateThreadpoolWork(blocked, NULL, NULL);
    for (int i = 0; i < 20; i++) SubmitThreadpoolWork(w);
    CHECK(QueueUserWorkItem(item, done, WT_EXECUTEDEFAULT));
    CHECK(WaitForSingleObject(done, 5000) == WAIT_OBJECT_0 && count == 0);
    SetEvent(gate);
    WaitForThreadpoolWorkCallbacks(w, FALSE);
    CHECK(count == 20);
    CloseThreadpoolWork(w);

    // Einmaliger Rückruf; das Event kommt erst nach seinem Ende
    count = 0;
    TP_CALLBACK_ENVIRON env;
    InitializeThreadpoolEnvironment(&env);
    PTP_CLEANUP_GROUP group = CreateThreadpoolCleanupGroup();
    CHECK(group);
    SetThreadpoolCallbackCleanupGroup(&env, group, cancel);
    CHECK(TrySubmitThreadpoolCallback(simple, NULL, &env));
    CHECK(WaitForSingleObject(done, 5000) == WAIT_OBJECT_0 && count == 100);

    // Zeitgeber: sofort, dann alle 10 ms; abgestellt kommt nichts mehr
    count = 0;
    PTP_TIMER t = CreateThreadpoolTimer(tick, (void *)5, &env);
    CHECK(t && !IsThreadpoolTimerSet(t));
    LARGE_INTEGER due = {.QuadPart = -10000};
    FILETIME ft = {due.LowPart, due.HighPart};
    SetThreadpoolTimer(t, &ft, 10, 0);
    CHECK(IsThreadpoolTimerSet(t));
    CHECK(WaitForSingleObject(done, 5000) == WAIT_OBJECT_0);
    SetThreadpoolTimer(t, NULL, 0, 0);
    WaitForThreadpoolTimerCallbacks(t, TRUE);
    LONG before = count;
    Sleep(50);
    CHECK(count == before && !IsThreadpoolTimerSet(t));

    // Warten auf ein Objekt: Signal und Zeitablauf
    HANDLE ev = CreateEventW(NULL, FALSE, FALSE, NULL);
    PTP_WAIT wait = CreateThreadpoolWait(waited, NULL, NULL);
    result = 99;
    SetThreadpoolWait(wait, ev, NULL);
    CHECK(WaitForSingleObject(done, 30) == WAIT_TIMEOUT);
    SetEvent(ev);
    CHECK(WaitForSingleObject(done, 5000) == WAIT_OBJECT_0 && result == WAIT_OBJECT_0);
    SetThreadpoolWait(wait, ev, &ft);
    CHECK(WaitForSingleObject(done, 5000) == WAIT_OBJECT_0 && result == WAIT_TIMEOUT);
    SetThreadpoolWait(wait, ev, NULL);
    SetThreadpoolWait(wait, NULL, NULL); // abgestellt
    SetEvent(ev);
    CHECK(WaitForSingleObject(done, 50) == WAIT_TIMEOUT);
    CloseThreadpoolWait(wait);

    // Die Gruppe räumt alles auf
    env.FinalizationCallback = final;
    w = CreateThreadpoolWork(work, (void *)1, &env);
    count = 0;
    SubmitThreadpoolWork(w);
    CloseThreadpoolCleanupGroupMembers(group, FALSE, (void *)7);
    CHECK(count == 1 && finished == 1 && canceled == 0);
    CloseThreadpoolCleanupGroup(group);

    // Zeitgeber-Warteschlange
    HANDLE q = CreateTimerQueue(), timer = NULL;
    CHECK(q);
    count = 0;
    CHECK(CreateTimerQueueTimer(&timer, q, queued, (void *)9, 5, 10, WT_EXECUTEDEFAULT) && timer);
    CHECK(WaitForSingleObject(done, 5000) == WAIT_OBJECT_0);
    CHECK(DeleteTimerQueueTimer(q, timer, INVALID_HANDLE_VALUE));
    before = count;
    Sleep(40);
    CHECK(count == before);
    CHECK(!DeleteTimerQueueTimer(q, timer, NULL) && GetLastError() == ERROR_INVALID_HANDLE);
    CHECK(DeleteTimerQueueEx(q, INVALID_HANDLE_VALUE));
    // Ohne Warteschlange die des Systems; erst eine Stunde, dann doch gleich
    count = 2;
    CHECK(CreateTimerQueueTimer(&timer, NULL, queued, (void *)9, 3600000, 0, WT_EXECUTEONLYONCE));
    CHECK(ChangeTimerQueueTimer(NULL, timer, 1, 0));
    CHECK(WaitForSingleObject(done, 5000) == WAIT_OBJECT_0 && count == 3);
    CHECK(DeleteTimerQueueTimer(NULL, timer, INVALID_HANDLE_VALUE));

    puts(fails ? "mit Fehlern" : "alles in Ordnung");
    return fails;
}
