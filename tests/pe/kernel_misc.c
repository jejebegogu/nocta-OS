/* Kernfunktionen, die echte Programme (ISCC, MSVC-Laufzeit) brauchen: Konsolenmodus bei
 * umgeleiteten Handles, Umgebungsblock, wartbare Zeitgeber, SList, OpenProcess, Codepages,
 * Task-Allokator (CoGetMalloc/SHGetMalloc). */
#include <windows.h>
#include <shlobj.h>
#include <stdio.h>
#include <string.h>

#define CHECK(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s (LastError=%lu)\n", __LINE__, #c, GetLastError()); return 1; } } while (0)

typedef struct { SLIST_ENTRY e; int v; } Item;

int main(void) {
    /* Umgeleitete Ausgabe ist keine Konsole */
    DWORD mode = 123;
    SetLastError(0);
    CHECK(!GetConsoleMode(GetStdHandle(STD_OUTPUT_HANDLE), &mode) && GetLastError() == ERROR_INVALID_HANDLE);
    CHECK(GetConsoleOutputCP() == 65001 && SetConsoleOutputCP(65001));
    printf("konsole=ok\n");

    /* Umgebungsblock */
    LPWCH env = GetEnvironmentStringsW();
    CHECK(env != NULL);
    int found = 0, count = 0;
    for (LPWCH p = env; *p; p += wcslen(p) + 1) {
        count++;
        if (!_wcsnicmp(p, L"SYSTEMROOT=C:\\Windows", 21)) found = 1;
    }
    CHECK(found && count > 5);
    CHECK(FreeEnvironmentStringsW(env));
    printf("umgebung=ok\n");

    /* Wartbarer Zeitgeber: relativ, Synchronisations- (auto-reset) und periodisch */
    HANDLE t = CreateWaitableTimerW(NULL, FALSE, NULL);
    CHECK(t != NULL);
    LARGE_INTEGER due;
    due.QuadPart = -500000; /* 50 ms */
    DWORD start = GetTickCount();
    CHECK(SetWaitableTimer(t, &due, 0, NULL, NULL, FALSE));
    CHECK(WaitForSingleObject(t, 0) == WAIT_TIMEOUT);
    CHECK(WaitForSingleObject(t, 2000) == WAIT_OBJECT_0);
    CHECK(GetTickCount() - start >= 40);
    CHECK(WaitForSingleObject(t, 100) == WAIT_TIMEOUT); /* auto-reset */
    CHECK(SetWaitableTimer(t, &due, 30, NULL, NULL, FALSE));
    CHECK(WaitForSingleObject(t, 2000) == WAIT_OBJECT_0 && WaitForSingleObject(t, 2000) == WAIT_OBJECT_0);
    CHECK(CancelWaitableTimer(t));
    CHECK(WaitForSingleObject(t, 150) == WAIT_TIMEOUT);
    CloseHandle(t);
    printf("zeitgeber=ok\n");

    /* SList */
    SLIST_HEADER head __attribute__((aligned(16)));
    InitializeSListHead(&head);
    static Item items[3] __attribute__((aligned(16)));
    for (int i = 0; i < 3; i++) {
        items[i].v = i + 1;
        InterlockedPushEntrySList(&head, &items[i].e);
    }
    CHECK(QueryDepthSList(&head) == 3);
    Item *top = (Item *)InterlockedPopEntrySList(&head);
    CHECK(top && top->v == 3 && QueryDepthSList(&head) == 2);
    Item *rest = (Item *)InterlockedFlushSList(&head);
    CHECK(rest && rest->v == 2 && ((Item *)rest->e.Next)->v == 1 && QueryDepthSList(&head) == 0);
    CHECK(InterlockedPopEntrySList(&head) == NULL);
    printf("slist=ok\n");

    /* OpenProcess auf den eigenen Prozess; ungültige PID */
    HANDLE me = OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, FALSE, GetCurrentProcessId());
    CHECK(me && GetProcessId(me) == GetCurrentProcessId() && WaitForSingleObject(me, 0) == WAIT_TIMEOUT);
    CloseHandle(me);
    CHECK(OpenProcess(SYNCHRONIZE, FALSE, 0) == NULL && GetLastError() == ERROR_INVALID_PARAMETER);
    printf("openprocess=ok\n");

    CHECK(IsValidCodePage(65001) && IsValidCodePage(1252) && !IsValidCodePage(12345));
    printf("codepage=ok\n");

    IMalloc *m = NULL, *m2 = NULL;
    CHECK(CoGetMalloc(1, &m) == S_OK && m && SHGetMalloc(&m2) == S_OK && m2 == m);
    void *blk = m->lpVtbl->Alloc(m, 100);
    CHECK(blk && m->lpVtbl->GetSize(m, blk) >= 100);
    memset(blk, 1, 100);
    blk = m->lpVtbl->Realloc(m, blk, 200);
    CHECK(blk && ((unsigned char *)blk)[99] == 1);
    m->lpVtbl->Free(m, blk);
    IUnknown *u = NULL;
    CHECK(m->lpVtbl->QueryInterface(m, &IID_IUnknown, (void **)&u) == S_OK && u == (IUnknown *)m);
    m->lpVtbl->Release(m);
    printf("imalloc=ok\n");

    printf("fertig\n");
    return 0;
}
