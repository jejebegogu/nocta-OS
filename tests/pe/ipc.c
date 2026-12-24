/* Fensternachrichten zwischen zwei Prozessen: Der Elternprozess legt ein (nie angezeigtes)
 * Fenster an und startet sich selbst als Kind. Das Kind findet das Fenster (FindWindow),
 * fragt den Besitzer ab, schickt SendMessage, WM_COPYDATA, SendNotifyMessage und PostMessage. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define CHECK(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s (LastError=%lu)\n", __LINE__, #c, GetLastError()); fflush(stdout); return 1; } } while (0)

static int notified;
static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp) {
    if (m == WM_USER + 1) return (LRESULT)(wp + lp);
    if (m == WM_COPYDATA) {
        COPYDATASTRUCT *c = (COPYDATASTRUCT *)lp;
        if (c->dwData == 77 && c->cbData == 6 && !memcmp(c->lpData, "hallo", 6)) return 1234;
        return -1;
    }
    if (m == WM_USER + 3) { notified++; return 0; }
    if (m == WM_USER + 2) { PostQuitMessage(notified ? 0 : 5); return 0; }
    return DefWindowProcW(h, m, wp, lp);
}

static int child(HWND expected) {
    HWND w = FindWindowW(L"NoctaIpc", L"Nocta IPC");
    CHECK(w == expected);
    CHECK(IsWindow(w));
    DWORD pid = 0;
    CHECK(GetWindowThreadProcessId(w, &pid) != 0 && pid != GetCurrentProcessId() && pid != 0);
    CHECK(SendMessageW(w, WM_USER + 1, 5, 6) == 11);
    DWORD_PTR r = 0;
    CHECK(SendMessageTimeoutW(w, WM_USER + 1, 1, 2, SMTO_NORMAL, 5000, &r) && r == 3);
    COPYDATASTRUCT c = {77, 6, "hallo"};
    CHECK(SendMessageW(w, WM_COPYDATA, 0, (LPARAM)&c) == 1234);
    // Reines Nachrichtenfenster des anderen Prozesses (so erkennt Chromium ein laufendes Programm)
    CHECK(FindWindowExW(HWND_MESSAGE, NULL, L"NoctaIpc", L"Nocta Briefkasten") != NULL);
    CHECK(FindWindowExW(HWND_MESSAGE, NULL, L"NoctaIpc", L"gibt es nicht") == NULL);
    CHECK(SendNotifyMessageW(w, WM_USER + 3, 0, 0));
    CHECK(PostMessageW(w, WM_USER + 2, 0, 0));
    printf("kind=ok\n");
    return 0;
}

int main(int argc, char **argv) {
    if (argc > 2 && !strcmp(argv[1], "kind")) return child((HWND)(ULONG_PTR)strtoul(argv[2], NULL, 16));
    WNDCLASSW wc = {0};
    wc.lpfnWndProc = proc;
    wc.lpszClassName = L"NoctaIpc";
    CHECK(RegisterClassW(&wc));
    HWND w = CreateWindowExW(0, L"NoctaIpc", L"Nocta IPC", WS_OVERLAPPEDWINDOW, 0, 0, 100, 100, NULL, NULL, NULL, NULL);
    CHECK(w != NULL);
    CHECK(CreateWindowExW(0, L"NoctaIpc", L"Nocta Briefkasten", 0, 0, 0, 0, 0, HWND_MESSAGE, NULL, NULL, NULL) != NULL);
    char cmd[512], self[MAX_PATH];
    GetModuleFileNameA(NULL, self, sizeof self);
    snprintf(cmd, sizeof cmd, "\"%s\" kind %lx", self, (unsigned long)(ULONG_PTR)w);
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    fflush(stdout);
    CHECK(CreateProcessA(NULL, cmd, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi));
    MSG m;
    int code = 9;
    DWORD start = GetTickCount();
    for (;;) {
        DWORD r = MsgWaitForMultipleObjects(0, NULL, FALSE, 200, QS_ALLINPUT);
        (void)r;
        while (PeekMessageW(&m, NULL, 0, 0, PM_REMOVE)) {
            if (m.message == WM_QUIT) { code = (int)m.wParam; goto done; }
            DispatchMessageW(&m);
        }
        if (GetTickCount() - start > 20000) { printf("FEHLER: Zeitüberschreitung\n"); return 1; }
    }
done:
    CHECK(code == 0);
    CHECK(WaitForSingleObject(pi.hProcess, 10000) == WAIT_OBJECT_0);
    DWORD ec = 1;
    CHECK(GetExitCodeProcess(pi.hProcess, &ec) && ec == 0);
    printf("eltern=ok\n");
    return 0;
}
