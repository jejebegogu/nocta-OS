// Kalender-, Datums- und Uhrzeitformate aufzählen, Text in Text suchen, freigeben und warten in einem Zug
// seltenere Funktionen der C-Laufzeit, Netzlaufwerke, Ordnerlisten der Shell, Bindungskontext und Warten in COM.
#define _WIN32_WINNT 0x0A00
#define COBJMACROS
#include <windows.h>
#include <winnetwk.h>
#include <shlobj.h>
#include <float.h>
#include <math.h>
#include <mbstring.h>
#include <stdio.h>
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

static WCHAR first[80];
static int count, stop_at;
static int seen(const WCHAR *t) {
    if (!count++) lstrcpynW(first, t, 80);
    return count != stop_at;
}
static BOOL CALLBACK calendar(WCHAR *t, CALID id, WCHAR *reserved, LPARAM p) {
    CHECK(id == CAL_GREGORIAN && !reserved && p == 77);
    return seen(t);
}
static BOOL CALLBACK calendar_ex(WCHAR *t, CALID id) {
    CHECK(id == CAL_GREGORIAN);
    return seen(t);
}
static BOOL CALLBACK calendar_a(char *t) {
    CHECK(!strcmp(t, "March"));
    count++;
    return TRUE;
}
static BOOL CALLBACK date(WCHAR *t, CALID id, LPARAM p) {
    CHECK(id == CAL_GREGORIAN && p == 78);
    return seen(t);
}
static BOOL CALLBACK time_of_day(WCHAR *t, LPARAM p) {
    CHECK(p == 79);
    return seen(t);
}

static void formats(void) {
    CHECK(EnumCalendarInfoExEx(calendar, L"de-DE", ENUM_ALL_CALENDARS, NULL, CAL_SMONTHNAME3, 77));
    CHECK(count == 1 && !wcscmp(first, L"M\u00e4rz"));
    count = 0;
    CHECK(EnumCalendarInfoExW(calendar_ex, 0x409, CAL_GREGORIAN, CAL_SMONTHNAME3) && count == 1);
    CHECK(EnumCalendarInfoA(calendar_a, 0x409, CAL_GREGORIAN, CAL_SMONTHNAME3) && count == 2);
    CHECK(!EnumCalendarInfoExEx(NULL, NULL, CAL_GREGORIAN, NULL, CAL_SMONTHNAME3, 0) && GetLastError() == ERROR_INVALID_PARAMETER);
    count = 0;
    CHECK(EnumDateFormatsExEx(date, L"en-US", DATE_SHORTDATE, 78) && count > 1 && !wcscmp(first, L"M/d/yyyy"));
    count = 0, stop_at = 1;
    CHECK(EnumDateFormatsExEx(date, L"en-US", DATE_LONGDATE, 78) && count == 1);
    count = 0, stop_at = 0;
    CHECK(!EnumDateFormatsExEx(date, L"en-US", DATE_SHORTDATE | DATE_LONGDATE, 78) && GetLastError() == ERROR_INVALID_FLAGS);
    CHECK(EnumTimeFormatsEx(time_of_day, L"en-US", TIME_NOSECONDS, 79) && count > 1 && !wcscmp(first, L"h:mm tt"));
    WCHAR w[20];
    CHECK(GetCalendarInfoW(0x409, CAL_GREGORIAN, CAL_SMONTHNAME1, w, 20, NULL) == 8 && !wcscmp(w, L"January"));
}

static int find(DWORD flags, const WCHAR *s, const WCHAR *v, int *n) {
    return FindNLSStringEx(L"en-US", flags, s, -1, v, -1, n, NULL, NULL, 0);
}
static void search(void) {
    int n = 0;
    CHECK(find(0, L"xA\u0308y", L"\u00c4", &n) == 1 && n == 2);
    CHECK(find(FIND_FROMEND | LINGUISTIC_IGNORECASE, L"abcABC", L"abc", &n) == 3 && n == 3);
    CHECK(find(FIND_STARTSWITH, L"abc", L"bc", &n) == -1 && GetLastError() == ERROR_SUCCESS);
    CHECK(find(FIND_ENDSWITH, L"abc", L"bc", NULL) == 1);
    CHECK(find(FIND_STARTSWITH | FIND_ENDSWITH, L"abc", L"bc", NULL) == -1 && GetLastError() == ERROR_INVALID_FLAGS);
    CHECK(FindNLSStringEx(L"en-US", 0, L"a", 0, L"a", 1, NULL, NULL, NULL, 0) == -1 && GetLastError() == ERROR_INVALID_PARAMETER);
}

static HANDLE go, done;
static DWORD WINAPI worker(void *p) {
    (void)p;
    return SignalObjectAndWait(done, go, 5000, FALSE);
}
static void signal_and_wait(void) {
    go = CreateEventW(NULL, FALSE, FALSE, NULL);
    done = CreateSemaphoreW(NULL, 0, 1, NULL);
    HANDLE t = CreateThread(NULL, 0, worker, NULL, 0, NULL), m = CreateMutexW(NULL, FALSE, NULL);
    DWORD code = 1;
    CHECK(SignalObjectAndWait(go, done, 0, FALSE) != WAIT_FAILED);
    CHECK(WaitForSingleObject(t, 5000) == WAIT_OBJECT_0 && GetExitCodeThread(t, &code) && code == WAIT_OBJECT_0);
    CHECK(SignalObjectAndWait(m, go, 0, FALSE) == WAIT_FAILED && GetLastError() == ERROR_NOT_OWNER);
    CHECK(SignalObjectAndWait(t, go, 0, FALSE) == WAIT_FAILED);
    CloseHandle(t), CloseHandle(m), CloseHandle(go), CloseHandle(done);
}

static void runtime(void) {
    volatile double zero = 0, one = 1;
    CHECK(_fpclass(one) == _FPCLASS_PN && _fpclass(-zero) == _FPCLASS_NZ && _fpclass(-one / zero) == _FPCLASS_NINF);
    CHECK(_fpclass(zero / zero) == _FPCLASS_QNAN && _fpclass(1e-310) == _FPCLASS_PD);
    const unsigned char *s = (const unsigned char *)"abcab";
    CHECK(_mbschr(s, 'b') == s + 1 && _mbsrchr(s, 'b') == s + 4 && !_mbschr(s, 'x'));
    CHECK(_mbsstr(s, (const unsigned char *)"ca") == s + 2 && !_mbsstr(s, (const unsigned char *)"cc"));
}

static void network(void) {
    WCHAR w[80];
    DWORD n = 80, count = 9, code = 9;
    HANDLE e;
    CHECK(WNetGetConnectionW(L"C:", w, &n) == ERROR_NOT_CONNECTED && WNetGetConnectionW(L"quark", w, &n) == ERROR_BAD_DEVICE);
    CHECK(WNetOpenEnumW(RESOURCE_CONNECTED, RESOURCETYPE_ANY, 0, NULL, &e) == NO_ERROR);
    CHECK(WNetEnumResourceW(e, &count, w, &n) == ERROR_NO_MORE_ITEMS && count == 0);
    CHECK(WNetCloseEnum(e) == NO_ERROR && WNetCloseEnum(e) == ERROR_INVALID_HANDLE);
    n = 0;
    CHECK(WNetGetUserW(NULL, w, &n) == ERROR_MORE_DATA && n > 1);
    CHECK(WNetGetUserW(NULL, w, &n) == NO_ERROR && wcslen(w) == n - 1);
    CHECK(WNetGetLastErrorW(&code, w, 80, w, 80) == NO_ERROR && code == 0);
}

/* Die Shell führt einige Funktionen nur unter ihrer Nummer */
static void shell_by_number(void) {
    HMODULE shell = LoadLibraryW(L"shell32.dll");
    DWORD(WINAPI *restricted)(DWORD) = (void *)GetProcAddress(shell, MAKEINTRESOURCEA(100));
    LPITEMIDLIST(WINAPI *clone)(LPCITEMIDLIST) = (void *)GetProcAddress(shell, MAKEINTRESOURCEA(18));
    BOOL(WINAPI *path_ex)(LPCITEMIDLIST, WCHAR *, DWORD, DWORD) = (void *)GetProcAddress(shell, "SHGetPathFromIDListEx");
    LPITEMIDLIST list, copy;
    WCHAR w[80];
    CHECK(restricted && !restricted(1) && clone && path_ex);
    CHECK(SHGetSpecialFolderLocation(NULL, CSIDL_WINDOWS, &list) == S_OK && (copy = clone(list)));
    CHECK(path_ex(copy, w, 80, 0) && !_wcsicmp(w, L"C:\\Windows") && !path_ex(copy, w, 10, 0) && !w[0]);
    CoTaskMemFree(list), CoTaskMemFree(copy);
}

static void bind_context(void) {
    IBindCtx *c = NULL;
    IStream *s;
    IUnknown *u = NULL;
    IRunningObjectTable *rot = NULL;
    IEnumString *names = (IEnumString *)1;
    BIND_OPTS o = {sizeof o};
    BIND_OPTS2 o2 = {.cbStruct = sizeof o2, .locale = 5};
    CHECK(CreateBindCtx(0, &c) == S_OK && CreateBindCtx(1, &c) == E_INVALIDARG);
    CHECK(IBindCtx_GetBindOptions(c, &o) == S_OK && o.grfMode == STGM_READWRITE && !o.grfFlags);
    CHECK(IBindCtx_GetBindOptions(c, (BIND_OPTS *)&o2) == S_OK && o2.grfMode == STGM_READWRITE && !o2.locale);
    o.grfMode = STGM_READ;
    CHECK(IBindCtx_SetBindOptions(c, &o) == S_OK && IBindCtx_GetBindOptions(c, (BIND_OPTS *)&o2) == S_OK && o2.grfMode == STGM_READ);
    CreateStreamOnHGlobal(NULL, TRUE, &s);
    CHECK(IBindCtx_RegisterObjectBound(c, (IUnknown *)s) == S_OK && IBindCtx_RevokeObjectBound(c, (IUnknown *)s) == S_OK);
    CHECK(IBindCtx_RevokeObjectBound(c, (IUnknown *)s) == MK_E_NOTBOUND && IBindCtx_ReleaseBoundObjects(c) == S_OK);
    WCHAR name[] = L"Name", other[] = L"name";
    CHECK(IBindCtx_RegisterObjectParam(c, name, (IUnknown *)s) == S_OK);
    CHECK(IBindCtx_GetObjectParam(c, name, &u) == S_OK && u == (IUnknown *)s && IUnknown_Release(u) == 2);
    CHECK(IBindCtx_GetObjectParam(c, other, &u) == E_FAIL && !u);
    CHECK(IBindCtx_EnumObjectParam(c, &names) == E_NOTIMPL && !names);
    CHECK(IBindCtx_GetRunningObjectTable(c, &rot) == S_OK && rot);
    IRunningObjectTable_Release(rot);
    // Der Kontext gibt beim Ende alles frei
    CHECK(IBindCtx_RevokeObjectParam(c, other) == S_FALSE && IBindCtx_Release(c) == 0 && IStream_Release(s) == 0);
}

static HANDLE done;
static int posted, sent;
static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_APP) posted++, SetEvent(done);
    if (m == WM_APP + 1) return ++sent;
    return DefWindowProcW(h, m, w, l);
}
static DWORD WINAPI other_thread(void *w) {
    if (SendMessageW(w, WM_APP + 1, 0, 0) == 1) SetEvent(done);
    return 0;
}
static void CALLBACK queued(ULONG_PTR p) { *(int *)p = 7; }
static void com_wait(void) {
    WNDCLASSW c = {.lpfnWndProc = proc, .lpszClassName = L"Warten"};
    RegisterClassW(&c);
    HWND w = CreateWindowW(L"Warten", L"", 0, 0, 0, 0, 0, HWND_MESSAGE, 0, 0, 0);
    HANDLE two[2] = {CreateEventW(0, TRUE, FALSE, 0), done = CreateEventW(0, FALSE, FALSE, 0)};
    DWORD i = 9;
    int apc = 0;
    MSG m;
    CHECK(CoWaitForMultipleHandles(0, 0, 0, two, &i) == RPC_E_NO_SYNC && CoWaitForMultipleHandles(0x100, 0, 2, two, &i) == E_INVALIDARG);
    CHECK(CoWaitForMultipleHandles(0, 20, 2, two, &i) == RPC_S_CALLPENDING);
    SetEvent(done);
    CHECK(CoWaitForMultipleHandles(0, 5000, 2, two, &i) == S_OK && i == 1);
    // Das automatische Ereignis ist verbraucht, und zusammen sind beide nie da
    SetEvent(two[0]);
    CHECK(CoWaitForMultipleHandles(COWAIT_WAITALL, 20, 2, two, &i) == RPC_S_CALLPENDING);
    ResetEvent(two[0]);
    // Eingereihte Nachrichten bleiben liegen, geschickte laufen
    PostMessageW(w, WM_APP, 0, 0);
    HANDLE t = CreateThread(0, 0, other_thread, w, 0, 0);
    CHECK(CoWaitForMultipleHandles(0, 5000, 2, two, &i) == S_OK && i == 1 && sent == 1 && !posted);
    CHECK(CoWaitForMultipleHandles(COWAIT_INPUTAVAILABLE, 5000, 2, two, &i) == S_OK && !posted);
    CHECK(CoWaitForMultipleHandles(COWAIT_DISPATCH_WINDOW_MESSAGES, 5000, 2, two, &i) == S_OK && i == 1 && posted == 1);
    CHECK(!PeekMessageW(&m, w, 0, 0, PM_REMOVE));
    QueueUserAPC(queued, GetCurrentThread(), (ULONG_PTR)&apc);
    CHECK(CoWaitForMultipleHandles(COWAIT_ALERTABLE, 5000, 2, two, &i) == S_OK && i == WAIT_IO_COMPLETION && apc == 7);
    WaitForSingleObject(t, 5000);
    DestroyWindow(w);
}

int main(void) {
    formats();
    search();
    signal_and_wait();
    runtime();
    network();
    shell_by_number();
    bind_context();
    com_wait();
    puts(fails ? "mit Fehlern" : "alles in Ordnung");
    return fails;
}
