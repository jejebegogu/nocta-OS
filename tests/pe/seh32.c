/* W9 Stufe 3: strukturierte Ausnahmen in 32-Bit-Programmen (x86-SEH über FS:[0]).
 * Die Einträge werden wie im MSVC-/Delphi-Code von Hand in die Kette gehängt. */
#include <windows.h>
#include <stdio.h>

typedef struct REG { struct REG *next; void *handler; } REG;

#define PUSH_SEH(r, h) do { (r)->handler = (void *)(h); \
    __asm__ volatile("movl %%fs:0, %0" : "=r"((r)->next)); \
    __asm__ volatile("movl %0, %%fs:0" :: "r"(r) : "memory"); } while (0)
#define POP_SEH(r) __asm__ volatile("movl %0, %%fs:0" :: "r"((r)->next) : "memory")

static int good = 42;
static int order[8], n_order;

/* Zugriffsverletzung: ecx zeigt auf NULL, der Handler biegt ecx auf `good` um */
static EXCEPTION_DISPOSITION __cdecl fix_ecx(EXCEPTION_RECORD *rec, void *frame, CONTEXT *ctx, void *d) {
    (void)frame; (void)d;
    if (rec->ExceptionFlags & (EXCEPTION_UNWINDING | EXCEPTION_EXIT_UNWIND)) return ExceptionContinueSearch;
    printf("av code=%08lX lesen=%lu adresse=%lu\n", rec->ExceptionCode, rec->ExceptionInformation[0], rec->ExceptionInformation[1]);
    ctx->Ecx = (DWORD)&good;
    return ExceptionContinueExecution;
}
static int __attribute__((noinline)) read_via(int *p) {
    int v;
    __asm__ volatile("movl (%%ecx), %0" : "=a"(v) : "c"(p) : "memory");
    return v;
}

/* Division durch null: Divisor (ecx) auf 2 setzen */
static EXCEPTION_DISPOSITION __cdecl fix_div(EXCEPTION_RECORD *rec, void *frame, CONTEXT *ctx, void *d) {
    (void)frame; (void)d;
    if (rec->ExceptionFlags & (EXCEPTION_UNWINDING | EXCEPTION_EXIT_UNWIND)) return ExceptionContinueSearch;
    printf("div code=%08lX\n", rec->ExceptionCode);
    ctx->Ecx = 2;
    return ExceptionContinueExecution;
}
static int __attribute__((noinline)) divide(int a, int b) {
    int q;
    __asm__ volatile("cltd\n\tidivl %%ecx" : "=a"(q) : "a"(a), "c"(b) : "edx");
    return q;
}

/* RaiseException: innerer Handler sucht weiter, äußerer setzt fort */
static EXCEPTION_DISPOSITION __cdecl inner(EXCEPTION_RECORD *rec, void *frame, CONTEXT *ctx, void *d) {
    (void)frame; (void)ctx; (void)d;
    order[n_order++] = (rec->ExceptionFlags & EXCEPTION_UNWINDING) ? 3 : 1;
    return ExceptionContinueSearch;
}
static EXCEPTION_DISPOSITION __cdecl outer(EXCEPTION_RECORD *rec, void *frame, CONTEXT *ctx, void *d) {
    (void)ctx; (void)d;
    if (rec->ExceptionFlags & (EXCEPTION_UNWINDING | EXCEPTION_EXIT_UNWIND)) return ExceptionContinueSearch;
    order[n_order++] = 2;
    printf("raise code=%08lX n=%lu p=%lu,%lu\n", rec->ExceptionCode, rec->NumberParameters,
           rec->ExceptionInformation[0], rec->ExceptionInformation[1]);
    /* Abwickeln bis zum eigenen Rahmen: der innere Handler sieht EXCEPTION_UNWINDING */
    RtlUnwind(frame, NULL, rec, NULL);
    return ExceptionContinueExecution;
}

static LONG CALLBACK veh(EXCEPTION_POINTERS *ep) {
    if (ep->ExceptionRecord->ExceptionCode == 0xE0000002) {
        printf("veh %08lX\n", ep->ExceptionRecord->ExceptionCode);
        return EXCEPTION_CONTINUE_EXECUTION;
    }
    return EXCEPTION_CONTINUE_SEARCH;
}

int main(void) {
    REG r1, r2, r3;

    PUSH_SEH(&r1, fix_ecx);
    int v = read_via(NULL);
    POP_SEH(&r1);
    printf("gelesen=%d\n", v);

    PUSH_SEH(&r1, fix_div);
    int q = divide(10, 0);
    POP_SEH(&r1);
    printf("quotient=%d\n", q);

    PUSH_SEH(&r2, outer);
    PUSH_SEH(&r3, inner);
    ULONG_PTR p[2] = {7, 9};
    RaiseException(0xE0000001, 0, 2, p);
    /* RtlUnwind hat r3 aus der Kette genommen: FS:[0] zeigt auf r2 */
    REG *head;
    __asm__ volatile("movl %%fs:0, %0" : "=r"(head));
    printf("kette=%s\n", head == &r2 ? "r2" : "falsch");
    POP_SEH(&r2);
    printf("reihenfolge=");
    for (int i = 0; i < n_order; i++) printf("%d", order[i]);
    printf("\n");

    void *h = AddVectoredExceptionHandler(1, veh);
    RaiseException(0xE0000002, 0, 0, NULL);
    RemoveVectoredExceptionHandler(h);
    printf("fertig\n");
    return 3;
}
