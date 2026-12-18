/* MSVC-SEH (__try/__except/__finally) ohne MSVC: clang mit Ziel *-pc-windows-msvc.
 * In 32 Bit läuft das über _except_handler3 (msvcrt), in 64 Bit über __C_specific_handler.
 * Ergebnis als Exitcode: 5 = alles richtig, sonst Nummer der fehlgeschlagenen Prüfung + 10. */
__declspec(dllimport) void __stdcall ExitProcess(unsigned);
__declspec(dllimport) void __stdcall RaiseException(unsigned, unsigned, unsigned, const void *);

static volatile int fin, reihenfolge;

int __declspec(noinline) lesen(volatile int *p) { return *p; }

/* Zugriffsverletzung, innerer __finally läuft vor dem äußeren __except */
static int zugriff(volatile int *p) {
    int r;
    __try {
        __try {
            r = lesen(p);
        } __finally {
            fin = 1;
        }
    } __except (1) {
        r = -1;
    }
    return r;
}

/* Filter wählt nach Code; innerer Filter lehnt ab (0), äußerer nimmt an */
static unsigned code_von(unsigned c) {
    unsigned gefangen = 0;
    __try {
        __try {
            RaiseException(c, 0, 0, 0);
        } __except (_exception_code() == 0xE0000002 ? 1 : 0) {
            gefangen = 2;
        }
    } __except (1) {
        gefangen = _exception_code() == 0xE0000001 ? 1 : 9;
    }
    return gefangen;
}

/* __finally beim normalen Verlassen und bei __leave */
static void normal(void) {
    __try {
        reihenfolge = reihenfolge * 10 + 1;
        __leave;
    } __finally {
        reihenfolge = reihenfolge * 10 + 2;
    }
}

void mainCRTStartup(void) {
    if (zugriff(0) != -1 || !fin) ExitProcess(11);
    int x = 42;
    if (zugriff(&x) != 42) ExitProcess(12);
    if (code_von(0xE0000001) != 1) ExitProcess(13);
    if (code_von(0xE0000002) != 2) ExitProcess(14);
    normal();
    if (reihenfolge != 12) ExitProcess(15);
    ExitProcess(5);
}
