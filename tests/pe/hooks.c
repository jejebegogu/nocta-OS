/* Fenster-Hooks: WH_GETMESSAGE, WH_KEYBOARD, WH_CALLWNDPROC(RET), WH_CBT, Ketten. */
#include <windows.h>
#include <stdio.h>

static int fehler = 0;
#define PRUEFE(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s\n", __LINE__, #c); fehler = 1; } } while (0)

static HHOOK hg, hk, hc, hr, hcbt, h1, h2;
static int gm_seen, cwp_seen, cwp_dispatched, ret_value, kb_seen, order[4], n_order;

static LRESULT CALLBACK wndproc(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_USER + 1) return 42;
    if (m == WM_USER + 2) return 0;
    return DefWindowProcA(h, m, w, l);
}
static LRESULT CALLBACK getmsg(int code, WPARAM w, LPARAM l) {
    MSG *m = (MSG *)l;
    if (code == HC_ACTION && m->message == WM_USER + 5) {
        gm_seen++;
        m->wParam = 777; /* WH_GETMESSAGE darf die Nachricht ändern */
    }
    return CallNextHookEx(hg, code, w, l);
}
static LRESULT CALLBACK keyboard(int code, WPARAM w, LPARAM l) {
    if (code == HC_ACTION && w == 'X') {
        kb_seen++;
        return 1; /* verwerfen */
    }
    return CallNextHookEx(hk, code, w, l);
}
static LRESULT CALLBACK callwnd(int code, WPARAM w, LPARAM l) {
    CWPSTRUCT *c = (CWPSTRUCT *)l;
    if (c->message == WM_USER + 1 && c->wParam == 5 && c->lParam == 6) cwp_seen++;
    if (c->message == WM_USER + 2) cwp_dispatched++;
    return CallNextHookEx(hc, code, w, l);
}
static LRESULT CALLBACK callret(int code, WPARAM w, LPARAM l) {
    CWPRETSTRUCT *c = (CWPRETSTRUCT *)l;
    if (c->message == WM_USER + 1) ret_value = (int)c->lResult;
    return CallNextHookEx(hr, code, w, l);
}
static LRESULT CALLBACK cbt(int code, WPARAM w, LPARAM l) {
    if (code == HCBT_CREATEWND) {
        CBT_CREATEWNDA *c = (CBT_CREATEWNDA *)l;
        if (c->lpcs->lpszName && lstrcmpA(c->lpcs->lpszName, "verboten") == 0) return 1;
    }
    return CallNextHookEx(hcbt, code, w, l);
}
static LRESULT CALLBACK first(int code, WPARAM w, LPARAM l) {
    if (((MSG *)l)->message == WM_USER + 6) order[n_order++] = 2;
    return CallNextHookEx(h2, code, w, l);
}
static LRESULT CALLBACK second(int code, WPARAM w, LPARAM l) {
    if (((MSG *)l)->message == WM_USER + 6) order[n_order++] = 1;
    return CallNextHookEx(h1, code, w, l);
}

int main(void) {
    WNDCLASSA wc = {0};
    wc.lpfnWndProc = wndproc;
    wc.hInstance = GetModuleHandleA(NULL);
    wc.lpszClassName = "HookTest";
    RegisterClassA(&wc);
    DWORD me = GetCurrentThreadId();

    hcbt = SetWindowsHookExA(WH_CBT, cbt, NULL, me);
    PRUEFE(hcbt != NULL);
    HWND h = CreateWindowExA(0, "HookTest", "erlaubt", 0, 0, 0, 10, 10, NULL, NULL, wc.hInstance, NULL);
    PRUEFE(h != NULL);
    PRUEFE(CreateWindowExA(0, "HookTest", "verboten", 0, 0, 0, 10, 10, NULL, NULL, wc.hInstance, NULL) == NULL);
    PRUEFE(UnhookWindowsHookEx(hcbt));
    PRUEFE(!UnhookWindowsHookEx(hcbt));
    printf("cbt=%s\n", fehler ? "FEHLER" : "ok");

    hc = SetWindowsHookExA(WH_CALLWNDPROC, callwnd, NULL, me);
    hr = SetWindowsHookExA(WH_CALLWNDPROCRET, callret, NULL, me);
    PRUEFE(SendMessageA(h, WM_USER + 1, 5, 6) == 42);
    PRUEFE(cwp_seen == 1 && ret_value == 42);
    PostMessageA(h, WM_USER + 2, 0, 0);
    MSG m;
    while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE)) DispatchMessageA(&m);
    PRUEFE(cwp_dispatched == 0); /* nur gesendete Nachrichten */
    UnhookWindowsHookEx(hc);
    UnhookWindowsHookEx(hr);
    printf("callwndproc=%s\n", fehler ? "FEHLER" : "ok");

    hg = SetWindowsHookExA(WH_GETMESSAGE, getmsg, NULL, me);
    PostMessageA(h, WM_USER + 5, 1, 0);
    PRUEFE(GetMessageA(&m, NULL, 0, 0) > 0);
    PRUEFE(m.message == WM_USER + 5 && m.wParam == 777 && gm_seen == 1);
    UnhookWindowsHookEx(hg);
    /* Kette: zuletzt gesetzter Hook zuerst */
    h1 = SetWindowsHookExA(WH_GETMESSAGE, second, NULL, me);
    h2 = SetWindowsHookExA(WH_GETMESSAGE, first, NULL, 0);
    PostMessageA(h, WM_USER + 6, 0, 0);
    GetMessageA(&m, NULL, 0, 0);
    PRUEFE(n_order == 2 && order[0] == 2 && order[1] == 1);
    UnhookWindowsHookEx(h1);
    UnhookWindowsHookEx(h2);
    printf("getmessage=%s\n", fehler ? "FEHLER" : "ok");

    hk = SetWindowsHookExA(WH_KEYBOARD, keyboard, NULL, me);
    PostMessageA(h, WM_KEYDOWN, 'X', 1);
    PostMessageA(h, WM_KEYDOWN, 'Y', 1);
    PRUEFE(GetMessageA(&m, NULL, 0, 0) > 0);
    PRUEFE(m.message == WM_KEYDOWN && m.wParam == 'Y' && kb_seen == 1);
    UnhookWindowsHookEx(hk);
    printf("tastatur=%s\n", fehler ? "FEHLER" : "ok");

    PRUEFE(SetWindowsHookExA(WH_KEYBOARD_LL, keyboard, GetModuleHandleA(NULL), 0) == NULL);
    PRUEFE(GetLastError() == ERROR_INVALID_HOOK_FILTER);
    printf("abgelehnt=%s\n", fehler ? "FEHLER" : "ok");
    DestroyWindow(h);
    printf("fertig\n");
    return fehler;
}
