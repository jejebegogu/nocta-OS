// Funktionen aus ntdll, die Programme direkt rufen: Zeichenketten, sortierte Tabellen, Registry aufzählen
// und umbenennen, Events, Handles verdoppeln und Rechte abfragen; dazu die Namen einer Datei.
#include <windows.h>
#include <winternl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

static int fails;
#define CHECK(c)                                                                                                       \
    do {                                                                                                               \
        if (!(c)) {                                                                                                    \
            printf("Zeile %d: %s (Fehler %lu)\n", __LINE__, #c, GetLastError());                                       \
            fails++;                                                                                                   \
        }                                                                                                              \
    } while (0)
#define NT(ret, name, ...)                                                                                             \
    ret(NTAPI *name)(__VA_ARGS__) = (void *)GetProcAddress(GetModuleHandleW(L"ntdll"), #name);                         \
    CHECK(name != NULL)
#define ST(x) ((NTSTATUS)(x))

static void strings(void) {
    NT(void, RtlInitUnicodeString, UNICODE_STRING *, const WCHAR *);
    NT(LONG, RtlCompareUnicodeString, const UNICODE_STRING *, const UNICODE_STRING *, BOOLEAN);
    NT(BOOLEAN, RtlEqualUnicodeString, const UNICODE_STRING *, const UNICODE_STRING *, BOOLEAN);
    NT(BOOLEAN, RtlPrefixUnicodeString, const UNICODE_STRING *, const UNICODE_STRING *, BOOLEAN);
    NT(void, RtlCopyUnicodeString, UNICODE_STRING *, const UNICODE_STRING *);
    NT(NTSTATUS, RtlIntegerToUnicodeString, ULONG, ULONG, UNICODE_STRING *);
    NT(BOOLEAN, RtlIsNameInExpression, const UNICODE_STRING *, const UNICODE_STRING *, BOOLEAN, WCHAR *);
    UNICODE_STRING a, b, pat;
    RtlInitUnicodeString(&a, L"\\Registry\\Machine");
    RtlInitUnicodeString(&b, L"\\REGISTRY\\MACHINE\\Software");
    CHECK(RtlPrefixUnicodeString(&a, &b, TRUE) && !RtlPrefixUnicodeString(&a, &b, FALSE));
    CHECK(!RtlPrefixUnicodeString(&b, &a, TRUE));
    CHECK(!RtlEqualUnicodeString(&a, &b, TRUE) && RtlEqualUnicodeString(&a, &a, FALSE));
    CHECK(RtlCompareUnicodeString(&a, &b, TRUE) < 0 && RtlCompareUnicodeString(&b, &a, TRUE) > 0);
    WCHAR buf[8];
    UNICODE_STRING out = {0, sizeof buf, buf};
    RtlCopyUnicodeString(&out, &a);
    CHECK(out.Length == 16 && !wmemcmp(buf, L"\\Registr", 8));
    CHECK(RtlIntegerToUnicodeString(48879, 16, &out) == 0 && out.Length == 8 && !wcscmp(buf, L"BEEF"));
    CHECK(RtlIntegerToUnicodeString(511, 2, &out) == ST(0x80000005)); // STATUS_BUFFER_OVERFLOW
    CHECK(RtlIntegerToUnicodeString(1, 7, &out) == ST(0xC000000D));
    RtlInitUnicodeString(&pat, L"*.DLL");
    RtlInitUnicodeString(&a, L"ntdll.dll");
    CHECK(RtlIsNameInExpression(&pat, &a, TRUE, NULL) && !RtlIsNameInExpression(&pat, &a, FALSE, NULL));
}

static void code_pages(void) {
    // Codepage des Threads: dieselbe wie CP_ACP
    char a[16], b[16];
    CHECK(WideCharToMultiByte(CP_THREAD_ACP, 0, L"Größe", -1, a, sizeof a, NULL, NULL) > 0);
    CHECK(WideCharToMultiByte(CP_ACP, 0, L"Größe", -1, b, sizeof b, NULL, NULL) > 0 && !strcmp(a, b));
    WCHAR w[16];
    CHECK(MultiByteToWideChar(CP_THREAD_ACP, 0, a, -1, w, 16) == 6 && !wcscmp(w, L"Größe"));
}

// ---- Sortierte Tabelle; Aufbau laut ntddk.h ---------------------------------------------------------
typedef struct {
    void *Parent, *Left, *Right;
    CHAR Balance;
    UCHAR Reserved[3];
} LINKS;
typedef struct TABLE TABLE;
typedef int(NTAPI *CompareFn)(TABLE *, void *, void *);
typedef void *(NTAPI *AllocateFn)(TABLE *, ULONG);
typedef void(NTAPI *FreeFn)(TABLE *, void *);
struct TABLE {
    LINKS root;
    void *ordered;
    ULONG which, count, depth;
    void *restart;
    ULONG deletes;
    CompareFn compare;
    AllocateFn allocate;
    FreeFn release;
    void *context;
};
static int live;
static int NTAPI compare(TABLE *t, void *a, void *b) {
    CHECK(t->context == &live);
    int x = *(int *)a, y = *(int *)b;
    return x < y ? 0 : x > y ? 1 : 2;
}
static void *NTAPI allocate(TABLE *t, ULONG n) {
    (void)t;
    live++;
    return malloc(n);
}
static void NTAPI release(TABLE *t, void *p) {
    (void)t;
    live--;
    free(p);
}
static void table(void) {
    NT(void, RtlInitializeGenericTableAvl, TABLE *, CompareFn, AllocateFn, FreeFn, void *);
    NT(void *, RtlInsertElementGenericTableAvl, TABLE *, void *, ULONG, BOOLEAN *);
    NT(BOOLEAN, RtlDeleteElementGenericTableAvl, TABLE *, void *);
    NT(void *, RtlLookupElementGenericTableAvl, TABLE *, void *);
    NT(void *, RtlEnumerateGenericTableAvl, TABLE *, BOOLEAN);
    NT(void *, RtlEnumerateGenericTableWithoutSplayingAvl, TABLE *, void **);
    NT(BOOLEAN, RtlIsGenericTableEmptyAvl, TABLE *);
    struct {
        TABLE t;
        DWORD guard;
    } s;
    s.guard = 0x12345678;
    TABLE *t = &s.t;
    RtlInitializeGenericTableAvl(t, compare, allocate, release, &live);
    CHECK(s.guard == 0x12345678 && t->compare == compare && t->context == &live && RtlIsGenericTableEmptyAvl(t));
    BOOLEAN fresh;
    for (int i = 0; i < 1000; i++) {
        int v[2] = {i * 7 % 1000, i};
        int *at = RtlInsertElementGenericTableAvl(t, v, sizeof v, &fresh);
        CHECK(at && at != v && fresh && at[0] == v[0] && at[1] == i);
    }
    int v[2] = {21, -1};
    int *at = RtlInsertElementGenericTableAvl(t, v, sizeof v, &fresh);
    CHECK(at && !fresh && at[1] == 3 && live == 1000 && t->count == 1000);
    CHECK(RtlLookupElementGenericTableAvl(t, v) == at);
    int n = 0;
    for (int *p = RtlEnumerateGenericTableAvl(t, TRUE); p; p = RtlEnumerateGenericTableAvl(t, FALSE))
        CHECK(*p == n++);
    CHECK(n == 1000);
    CHECK(RtlDeleteElementGenericTableAvl(t, v) && !RtlDeleteElementGenericTableAvl(t, v));
    void *key = NULL;
    n = 0;
    while (RtlEnumerateGenericTableWithoutSplayingAvl(t, &key))
        n++;
    CHECK(n == 999);
    for (int *p; (p = RtlEnumerateGenericTableAvl(t, TRUE));)
        RtlDeleteElementGenericTableAvl(t, p);
    CHECK(RtlIsGenericTableEmptyAvl(t) && live == 0);
}

static void registry(void) {
    NT(void, RtlInitUnicodeString, UNICODE_STRING *, const WCHAR *);
    NT(NTSTATUS, NtEnumerateKey, HANDLE, ULONG, int, void *, ULONG, ULONG *);
    NT(NTSTATUS, NtEnumerateValueKey, HANDLE, ULONG, int, void *, ULONG, ULONG *);
    NT(NTSTATUS, NtQueryKey, HANDLE, int, void *, ULONG, ULONG *);
    NT(NTSTATUS, NtRenameKey, HANDLE, UNICODE_STRING *);
    NT(NTSTATUS, NtFlushKey, HANDLE);
    NT(NTSTATUS, NtDuplicateObject, HANDLE, HANDLE, HANDLE, HANDLE *, ACCESS_MASK, ULONG, ULONG);
    NT(NTSTATUS, NtQuerySecurityObject, HANDLE, ULONG, void *, ULONG, ULONG *);
    NT(NTSTATUS, NtSetSecurityObject, HANDLE, ULONG, void *);
    NT(NTSTATUS, NtClose, HANDLE);
    HKEY k, sub;
    CHECK(RegCreateKeyW(HKEY_CURRENT_USER, L"Software\\NoctaKern", &k) == 0);
    CHECK(RegCreateKeyW(k, L"Alpha", &sub) == 0 && RegCloseKey(sub) == 0);
    CHECK(RegCreateKeyW(k, L"Beta lang", &sub) == 0);
    DWORD v = 7;
    CHECK(RegSetValueExW(k, L"Zahl", 0, REG_DWORD, (BYTE *)&v, 4) == 0);
    ULONG need = 0;
    union {
        ULONG u[64];
        struct {
            LARGE_INTEGER time;
            ULONG title, len;
            WCHAR name[1];
        } basic;
        struct {
            LARGE_INTEGER time;
            ULONG title, class_at, class_len, keys, max_name, max_class, values, max_value, max_data;
        } full;
        struct {
            ULONG title, type, at, len, name_len;
            WCHAR name[1];
        } value;
    } i;
    CHECK(NtEnumerateKey(k, 0, 0, &i, sizeof i, &need) == 0 && i.basic.len == 10 && need == 26 && !wmemcmp(i.basic.name, L"Alpha", 5));
    CHECK(NtEnumerateKey(k, 1, 0, &i, 20, &need) == ST(0x80000005) && i.basic.len == 18 && need == 34);
    CHECK(NtEnumerateKey(k, 2, 0, &i, sizeof i, &need) == ST(0x8000001A)); // STATUS_NO_MORE_ENTRIES
    CHECK(NtQueryKey(k, 2, &i, sizeof i, &need) == 0 && i.full.keys == 2 && i.full.max_name == 18 && i.full.values == 1);
    CHECK(i.full.max_value == 8 && i.full.max_data == 4);
    CHECK(NtEnumerateValueKey(k, 0, 1, &i, sizeof i, &need) == 0 && i.value.type == REG_DWORD && i.value.name_len == 8);
    CHECK(!wmemcmp(i.value.name, L"Zahl", 4) && *(DWORD *)((BYTE *)&i + i.value.at) == 7);
    CHECK(NtEnumerateValueKey(k, 1, 1, &i, sizeof i, &need) == ST(0x8000001A));
    UNICODE_STRING name;
    RtlInitUnicodeString(&name, L"alpha");
    CHECK(NtRenameKey(sub, &name) == ST(0xC0000035)); // STATUS_OBJECT_NAME_COLLISION
    RtlInitUnicodeString(&name, L"Gamma");
    CHECK(NtRenameKey(sub, &name) == 0 && NtFlushKey(sub) == 0);
    CHECK(NtQueryKey(sub, 0, &i, sizeof i, &need) == 0 && i.basic.len == 10 && !wmemcmp(i.basic.name, L"Gamma", 5));
    HANDLE two = NULL;
    CHECK(NtDuplicateObject(GetCurrentProcess(), sub, GetCurrentProcess(), &two, 0, 0, DUPLICATE_SAME_ACCESS) == 0);
    CHECK(two != sub && RegCloseKey(sub) == 0 && NtQueryKey(two, 0, &i, sizeof i, &need) == 0);
    BYTE sd[512];
    CHECK(NtQuerySecurityObject(two, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, sd, 4, &need) == ST(0xC0000023));
    CHECK(NtQuerySecurityObject(two, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, sd, sizeof sd, &need) == 0);
    CHECK(IsValidSecurityDescriptor(sd) && NtSetSecurityObject(two, DACL_SECURITY_INFORMATION, sd) == 0);
    CHECK(NtClose(two) == 0 && NtQuerySecurityObject(two, OWNER_SECURITY_INFORMATION, sd, sizeof sd, &need) == ST(0xC0000008));
    CHECK(RegCloseKey(k) == 0 && RegDeleteTreeW(HKEY_CURRENT_USER, L"Software\\NoctaKern") == 0);
}

static void objects(void) {
    NT(NTSTATUS, NtSetEvent, HANDLE, LONG *);
    NT(NTSTATUS, NtDuplicateObject, HANDLE, HANDLE, HANDLE, HANDLE *, ACCESS_MASK, ULONG, ULONG);
    NT(NTSTATUS, NtSetInformationThread, HANDLE, int, void *, ULONG);
    HANDLE e = CreateEventW(NULL, TRUE, FALSE, NULL), m = CreateMutexW(NULL, FALSE, NULL), two = NULL;
    LONG before = 9;
    CHECK(NtSetEvent(e, &before) == 0 && before == 0 && NtSetEvent(e, &before) == 0 && before == 1);
    CHECK(NtSetEvent(m, NULL) == ST(0xC0000024) && NtSetEvent((HANDLE)0x7ffc, NULL) == ST(0xC0000008));
    CHECK(NtDuplicateObject(GetCurrentProcess(), e, GetCurrentProcess(), &two, 0, OBJ_INHERIT, DUPLICATE_SAME_ACCESS) == 0);
    DWORD flags = 0;
    CHECK(ResetEvent(e) && WaitForSingleObject(two, 0) == WAIT_TIMEOUT);
    CHECK(GetHandleInformation(two, &flags) && flags == HANDLE_FLAG_INHERIT);
    LONG level = THREAD_PRIORITY_ABOVE_NORMAL;
    CHECK(NtSetInformationThread(GetCurrentThread(), 3, &level, 4) == 0 && GetThreadPriority(GetCurrentThread()) == level);
    CHECK(NtSetInformationThread(GetCurrentThread(), 3, &level, 2) == ST(0xC0000004));
    CloseHandle(two);
    CloseHandle(e);
    CloseHandle(m);
}

static void file_names(void) {
    WCHAR dir[MAX_PATH], file[MAX_PATH], more[MAX_PATH], name[MAX_PATH];
    GetTempPathW(MAX_PATH, dir);
    swprintf(file, MAX_PATH, L"%lsKern-%lu.txt", dir, GetCurrentProcessId());
    swprintf(more, MAX_PATH, L"%lsKern-%lu-b.txt", dir, GetCurrentProcessId());
    CloseHandle(CreateFileW(file, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL));
    DWORD n = 3;
    CHECK(FindFirstFileNameW(file, 0, &n, name) == INVALID_HANDLE_VALUE && GetLastError() == ERROR_MORE_DATA && n > 3);
    HANDLE h = FindFirstFileNameW(file, 0, &n, name);
    CHECK(h != INVALID_HANDLE_VALUE && name[0] == L'\\' && wcsstr(name, L"\\Kern-") && n == wcslen(name) + 1);
    n = MAX_PATH;
    CHECK(!FindNextFileNameW(h, &n, name) && GetLastError() == ERROR_HANDLE_EOF && FindClose(h));
    // Mit zwei Namen müsste Nocta das ganze Dateisystem absuchen und sagt das
    CHECK(CreateHardLinkW(more, file, NULL));
    n = MAX_PATH;
    CHECK(FindFirstFileNameW(file, 0, &n, name) == INVALID_HANDLE_VALUE && GetLastError() == ERROR_NOT_SUPPORTED);
    CHECK(DeleteFileW(more) && DeleteFileW(file));
    CHECK(FindFirstFileNameW(file, 0, &n, name) == INVALID_HANDLE_VALUE && GetLastError() == ERROR_FILE_NOT_FOUND);
}

// Aus einem Paket gestartet: Dessen Ordner VFS liegt über den Systemordnern
static void package(void) {
    WCHAR text[8] = {0};
    char buf[8] = {0};
    DWORD n = 0;
    HANDLE f = CreateFileW(L"C:\\Program Files\\Common Files\\Firma\\TEIL.txt", GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL);
    CHECK(f != INVALID_HANDLE_VALUE && ReadFile(f, buf, 7, &n, NULL) && !strcmp(buf, "Paket"));
    CloseHandle(f);
    CHECK(GetFileAttributesW(L"C:\\Program Files\\Common Files\\Firma\\echt.txt") != INVALID_FILE_ATTRIBUTES);
    CHECK(GetFileAttributesW(L"C:\\Program Files\\Common Files\\Firma\\fehlt.txt") == INVALID_FILE_ATTRIBUTES);
    // Der Ordner zeigt beides, gleiche Namen einmal
    WIN32_FIND_DATAW d;
    HANDLE h = FindFirstFileW(L"C:\\Program Files\\Common Files\\Firma\\*.txt", &d);
    CHECK(h != INVALID_HANDLE_VALUE);
    int k = 0;
    do
        text[k++] = d.cFileName[0];
    while (k < 7 && FindNextFileW(h, &d));
    FindClose(h);
    CHECK(!wcscmp(text, L"eT"));
    // Neue Dateien landen außerhalb des Pakets
    f = CreateFileW(L"C:\\Program Files\\Common Files\\Firma\\neu.txt", GENERIC_WRITE, 0, NULL, CREATE_NEW, 0, NULL);
    CHECK(f != INVALID_HANDLE_VALUE);
    CloseHandle(f);
}

int main(int argc, char **argv) {
    (void)argv;
    if (argc > 1) {
        package();
        puts(fails ? "mit Fehlern" : "alles in Ordnung");
        return fails;
    }
    strings();
    code_pages();
    table();
    registry();
    objects();
    file_names();
    puts(fails ? "mit Fehlern" : "alles in Ordnung");
    return fails;
}
