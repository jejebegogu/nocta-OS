/* Was Laufzeitumgebungen wie Go von Windows brauchen: Threads anhalten und ihre Register lesen und
 * ändern, Fortsetzungs-Handler nach Ausnahmen, die Seite KUSER_SHARED_DATA, LastError im TEB,
 * Ordnerinhalt über das Handle. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

static volatile LONG counter;
static volatile LONG stop;
static volatile LONG redirected;

#ifdef _WIN64
#define PC(c) ((c).Rip)
#define SP(c) ((c).Rsp)
#else
#define PC(c) ((c).Eip)
#define SP(c) ((c).Esp)
#endif

/* Endlosschleife ganz ohne Aufrufe: nur von außen anzuhalten */
static DWORD WINAPI spin(LPVOID p) {
    (void)p;
    while (!stop)
        counter++;
    return 5;
}
static void __attribute__((noreturn)) landing(void) {
    redirected = 1;
    ExitThread(9);
}
static DWORD WINAPI sleeper(LPVOID p) {
    WaitForSingleObject((HANDLE)p, INFINITE);
    return 3;
}
static DWORD WINAPI own(LPVOID p) {
    (void)p;
    SuspendThread(GetCurrentThread());
    return 4;
}
/* Lebt weiter, obwohl das einzige Handle schon zu ist */
static DWORD WINAPI orphan(LPVOID p) {
    Sleep(50);
    HANDLE h = NULL;
    BOOL ok = DuplicateHandle(GetCurrentProcess(), GetCurrentThread(), GetCurrentProcess(), &h, 0, FALSE, DUPLICATE_SAME_ACCESS);
    printf("orphan %d\n", ok && GetThreadId(h) == GetCurrentThreadId());
    SetEvent((HANDLE)p);
    return 0;
}

static LONG seen_first, seen_last;
static LONG CALLBACK handler(EXCEPTION_POINTERS *e) {
    return e->ExceptionRecord->ExceptionCode == 0xE0001234 ? EXCEPTION_CONTINUE_EXECUTION : EXCEPTION_CONTINUE_SEARCH;
}
static LONG CALLBACK first_continue(EXCEPTION_POINTERS *e) {
    seen_first += e->ExceptionRecord->ExceptionCode == 0xE0001234;
    return EXCEPTION_CONTINUE_EXECUTION;
}
static LONG CALLBACK last_continue(EXCEPTION_POINTERS *e) {
    (void)e;
    seen_last++;
    return EXCEPTION_CONTINUE_SEARCH;
}
/* Niemand behandelt die Ausnahme: Der Fortsetzungs-Handler hat das letzte Wort */
static LONG CALLBACK give_up(EXCEPTION_POINTERS *e) {
    printf("unbehandelt %08lx\n", e->ExceptionRecord->ExceptionCode);
    fflush(stdout);
    ExitProcess(42);
}

static BOOL moves(void) {
    LONG a = counter;
    Sleep(30);
    return counter != a;
}

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HANDLE t = CreateThread(NULL, 0, spin, NULL, 0, NULL);
    while (!counter)
        Sleep(1);
    CONTEXT c;
    memset(&c, 0, sizeof c);
    c.ContextFlags = CONTEXT_FULL;
    printf("laufend %d\n", GetThreadContext(t, &c));
    DWORD before = SuspendThread(t), again = SuspendThread(t);
    printf("anhalten %lu %lu bewegt %d\n", before, again, moves());
    BOOL got = GetThreadContext(t, &c);
    BOOL inside = PC(c) >= (DWORD_PTR)spin && PC(c) < (DWORD_PTR)spin + 200;
    printf("kontext %d %d %d\n", got, inside, SP(c) != 0);
    before = ResumeThread(t);
    printf("einmal weiter %lu bewegt %d\n", before, moves());
    before = ResumeThread(t);
    printf("weiter %lu bewegt %d\n", before, moves());
    printf("nochmal %lu\n", ResumeThread(t));

    /* Hundertmal kurz anhalten: nichts darf hängen */
    int good = 0;
    for (int i = 0; i < 100; i++)
        good += SuspendThread(t) == 0 && ResumeThread(t) == 1;
    printf("reihe %d\n", good);

    /* Umleiten: der Thread läuft an anderer Stelle weiter */
    SuspendThread(t);
    c.ContextFlags = CONTEXT_CONTROL;
    GetThreadContext(t, &c);
    PC(c) = (DWORD_PTR)landing;
    SP(c) = (SP(c) & ~(DWORD_PTR)15) - 128 - sizeof(void *);
    BOOL set = SetThreadContext(t, &c);
    ResumeThread(t);
    DWORD code = 0;
    WaitForSingleObject(t, 5000);
    GetExitCodeThread(t, &code);
    printf("umleiten %d %ld %lu\n", set, redirected, code);
    CloseHandle(t);

    /* In einem wartenden Aufruf anhalten; das Warten überlebt es */
    HANDLE ev = CreateEventW(NULL, FALSE, FALSE, NULL);
    t = CreateThread(NULL, 0, sleeper, ev, 0, NULL);
    Sleep(50);
    before = SuspendThread(t);
    SetEvent(ev);
    DWORD w = WaitForSingleObject(t, 100);
    ResumeThread(t);
    DWORD w2 = WaitForSingleObject(t, 5000);
    printf("wartend %lu %lu %lu\n", before, w, w2);
    CloseHandle(t);

    t = CreateThread(NULL, 0, own, NULL, 0, NULL);
    w = WaitForSingleObject(t, 100);
    before = ResumeThread(t);
    w2 = WaitForSingleObject(t, 5000);
    printf("selbst %lu %lu %lu\n", w, before, w2);
    CloseHandle(t);

    t = CreateThread(NULL, 0, sleeper, ev, CREATE_SUSPENDED, NULL);
    before = SuspendThread(t);
    w = ResumeThread(t);
    w2 = ResumeThread(t);
    printf("neu %lu %lu %lu\n", before, w, w2);
    SetEvent(ev);
    WaitForSingleObject(t, 5000);
    CloseHandle(t);

    CloseHandle(CreateThread(NULL, 0, orphan, ev, 0, NULL));
    WaitForSingleObject(ev, 5000);

    /* KUSER_SHARED_DATA: Zeit und Version ohne Aufruf */
    volatile BYTE *shared = (volatile BYTE *)(DWORD_PTR)0x7FFE0000;
    ULONGLONG t0 = *(volatile ULONGLONG *)(shared + 0x08);
    Sleep(60);
    ULONGLONG dt = *(volatile ULONGLONG *)(shared + 0x08) - t0;
    FILETIME ft;
    GetSystemTimeAsFileTime(&ft);
    LONG diff = (LONG)(*(volatile DWORD *)(shared + 0x14) - ft.dwLowDateTime);
    printf("seite %d %d %lu %lu\n", dt >= 300000 && dt < 20000000, diff > -5000000 && diff < 5000000,
           *(volatile DWORD *)(shared + 0x26C), *(volatile DWORD *)(shared + 0x260));

    /* LastError direkt aus dem TEB, wie Go es liest */
    SetLastError(0);
    GetFileAttributesW(L"C:\\gibt\\es\\nicht");
    DWORD direct;
#ifdef _WIN64
    direct = __readgsdword(0x68);
#else
    direct = __readfsdword(0x34);
#endif
    printf("teb %d\n", direct == GetLastError() && direct != 0);

    /* Ordnerinhalt über das Handle */
    CreateDirectoryW(L"lz", NULL);
    CloseHandle(CreateFileW(L"lz\\eins.txt", GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL));
    HANDLE d = CreateFileW(L"lz", GENERIC_READ, 7, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, NULL);
    static LONGLONG buf[1024];
    int files = 0, hit = 0;
    while (GetFileInformationByHandleEx(d, files ? FileIdBothDirectoryInfo : FileIdBothDirectoryRestartInfo, buf, sizeof buf)) {
        FILE_ID_BOTH_DIR_INFO *i = (void *)buf;
        for (;; i = (void *)((BYTE *)i + i->NextEntryOffset)) {
            files++;
            hit += i->FileNameLength == 16 && !memcmp(i->FileName, L"eins.txt", 16);
            if (!i->NextEntryOffset)
                break;
        }
    }
    printf("ordner %d %d %lu\n", files, hit, GetLastError());
    CloseHandle(d);
    DeleteFileW(L"lz\\eins.txt");
    RemoveDirectoryW(L"lz");

    /* Ausnahmen: erst Behandler, dann Fortsetzungs-Handler in Reihenfolge */
    PVOID h = AddVectoredExceptionHandler(1, handler);
    PVOID last = AddVectoredContinueHandler(0, last_continue);
    PVOID first = AddVectoredContinueHandler(1, first_continue);
    RaiseException(0xE0001234, 0, 0, NULL);
    printf("fortsetzen %ld %ld\n", seen_first, seen_last);
    w = RemoveVectoredContinueHandler(first);
    w2 = RemoveVectoredContinueHandler(last);
    printf("entfernen %lu %lu %lu\n", w, w2, RemoveVectoredContinueHandler(last));
    RemoveVectoredExceptionHandler(h);
    AddVectoredContinueHandler(0, give_up);
    RaiseException(0xE0005678, 0, 0, NULL);
    return 1;
}
