/* SEH-Test (W5): __try/__except/__finally, Hardware-Ausnahmen, RaiseException, VEH, Threads.
   Build: clang --target=x86_64-w64-mingw32 -fms-extensions -fasync-exceptions (Fehler in
   __try-Blöcken ohne Aufruf brauchen asynchrone Ausnahmen, wie MSVC /EHa bzw. SEH). */
#include <windows.h>
#include <stdio.h>

static int seen_finally = 0;
static volatile int zero = 0;

static int filt(unsigned code, unsigned want, const char *name) {
  printf("filter %s code=%08X\n", name, code);
  return code == want ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH;
}

static void inner_av(void) {
  __try {
    volatile int *p = (int *)0x10;
    *p = 1;
  } __finally {
    seen_finally++;
    printf("finally innen abnormal=%d\n", AbnormalTermination());
  }
}

static void raise_it(void) {
  ULONG_PTR args[2] = {11, 22};
  RaiseException(0xE0000001, 0, 2, args);
}

static LONG WINAPI veh(PEXCEPTION_POINTERS ep) {
  if (ep->ExceptionRecord->ExceptionCode == 0xE0000042) {
    printf("veh sieht %08X, weiter\n", (unsigned)ep->ExceptionRecord->ExceptionCode);
    return EXCEPTION_CONTINUE_EXECUTION;
  }
  return EXCEPTION_CONTINUE_SEARCH;
}

static int retry_count = 0;
static int retry_filter(void) {
  retry_count++;
  return EXCEPTION_CONTINUE_EXECUTION;
}

static DWORD WINAPI thread_fn(void *arg) {
  (void)arg;
  __try { raise_it(); }
  __except (EXCEPTION_EXECUTE_HANDLER) { printf("thread: gefangen %08X\n", (unsigned)GetExceptionCode()); return 7; }
  return 0;
}

int main(void) {
  /* 1. Zugriffsverletzung mit Parametern */
  __try {
    volatile int *p = (int *)0x1234;
    printf("%d\n", *p);
  } __except (filt(GetExceptionCode(), EXCEPTION_ACCESS_VIOLATION, "av")) {
    printf("av gefangen\n");
  }
  /* 2. Verschachtelt: innerer Filter sucht weiter, __finally läuft beim Abwickeln */
  __try {
    __try { inner_av(); }
    __except (filt(GetExceptionCode(), 0xDEAD, "innen")) { printf("FALSCH\n"); }
  } __except (filt(GetExceptionCode(), EXCEPTION_ACCESS_VIOLATION, "aussen")) {
    printf("aussen gefangen, finally=%d\n", seen_finally);
  }
  /* 3. RaiseException mit Parametern */
  __try { raise_it(); }
  __except (GetExceptionInformation()->ExceptionRecord->NumberParameters == 2 &&
            GetExceptionInformation()->ExceptionRecord->ExceptionInformation[1] == 22 ? 1 : 0) {
    printf("raise gefangen %08X\n", (unsigned)GetExceptionCode());
  }
  /* 4. Division durch null */
  __try { printf("%d\n", 5 / zero); }
  __except (EXCEPTION_EXECUTE_HANDLER) { printf("div gefangen %08X\n", (unsigned)GetExceptionCode()); }
  /* 5. __finally ohne Ausnahme */
  __try { printf("normal\n"); }
  __finally { printf("finally normal abnormal=%d\n", AbnormalTermination()); }
  /* 6. Vektorisierter Handler setzt fort */
  PVOID h = AddVectoredExceptionHandler(1, veh);
  RaiseException(0xE0000042, 0, 0, NULL);
  printf("nach veh\n");
  RemoveVectoredExceptionHandler(h);
  /* 7. EXCEPTION_CONTINUE_EXECUTION aus einem Filter */
  __try { RaiseException(0xE0000043, 0, 0, NULL); printf("fortgesetzt retry=%d\n", retry_count); }
  __except (retry_filter()) { printf("FALSCH\n"); }
  /* 8. In einem zweiten Thread */
  HANDLE t = CreateThread(NULL, 0, thread_fn, NULL, 0, NULL);
  WaitForSingleObject(t, INFINITE);
  DWORD code = 0;
  GetExitCodeThread(t, &code);
  printf("thread exit=%lu\n", code);
  /* 9. Mehrfach hintereinander (Stack/Signalzustand bleibt sauber) */
  int n = 0;
  for (int i = 0; i < 1000; i++) {
    __try { volatile int *p = 0; *p = i; } __except (1) { n++; }
  }
  printf("schleife %d\n", n);
  fflush(stdout);
  return 0;
}
