/* W6e: LISTBOX und COMBOBOX (Klappliste und Klappfeld mit Textfeld).
 * Meldungen (LBN_*, CBN_*) werden ausgegeben, der Test klickt und tippt im Compositor. */
#include <windows.h>
#include <stdio.h>

static HWND lb, cb, cb2;
static const char *farben[] = {"Rot", "Gelb", "Grün", "Blau", "Violett"};

static LRESULT CALLBACK wndproc(HWND h, UINT m, WPARAM wp, LPARAM lp) {
    switch (m) {
    case WM_CREATE: {
        lb = CreateWindowExW(0, L"LISTBOX", NULL, WS_CHILD | WS_VISIBLE | WS_BORDER | WS_VSCROLL | LBS_NOTIFY,
                             10, 10, 200, 200, h, (HMENU)100, NULL, NULL);
        char t[32];
        for (int i = 0; i < 30; i++) {
            sprintf(t, "Eintrag %02d", i);
            int k = (int)SendMessageA(lb, LB_ADDSTRING, 0, (LPARAM)t);
            SendMessageA(lb, LB_SETITEMDATA, k, 1000 + i);
        }
        cb = CreateWindowExW(0, L"COMBOBOX", NULL, WS_CHILD | WS_VISIBLE | WS_TABSTOP | CBS_DROPDOWNLIST,
                             230, 10, 200, 200, h, (HMENU)200, NULL, NULL);
        for (int i = 0; i < 5; i++)
            SendMessageA(cb, CB_ADDSTRING, 0, (LPARAM)farben[i]);
        SendMessageA(cb, CB_SETCURSEL, 0, 0);
        cb2 = CreateWindowExW(0, L"COMBOBOX", NULL, WS_CHILD | WS_VISIBLE | WS_TABSTOP | CBS_DROPDOWN | CBS_SORT,
                              230, 60, 200, 150, h, (HMENU)300, NULL, NULL);
        SendMessageW(cb2, CB_ADDSTRING, 0, (LPARAM)L"Kirsche");
        SendMessageW(cb2, CB_ADDSTRING, 0, (LPARAM)L"Apfel");
        SendMessageW(cb2, CB_ADDSTRING, 0, (LPARAM)L"Banane");
        RECT r;
        GetClientRect(cb, &r);
        wchar_t w[32];
        SendMessageW(cb2, CB_GETLBTEXT, 0, (LPARAM)w);
        printf("create %d %d %d %d %d %ls %d %d\n", (int)SendMessageA(lb, LB_GETCOUNT, 0, 0),
               (int)SendMessageA(lb, LB_FINDSTRING, (WPARAM)-1, (LPARAM)"eintrag 1"),
               (int)SendMessageA(lb, LB_GETITEMDATA, 7, 0), (int)r.bottom,
               (int)SendMessageA(lb, LB_GETITEMHEIGHT, 0, 0), w,
               (int)SendMessageA(cb, CB_GETCURSEL, 0, 0), (int)SendMessageA(lb, LB_GETCURSEL, 0, 0));
        fflush(stdout);
        return 0;
    }
    case WM_COMMAND: {
        int id = LOWORD(wp), code = HIWORD(wp);
        char t[64] = "";
        if (id == 100 && code == LBN_SELCHANGE) {
            int k = (int)SendMessageA(lb, LB_GETCURSEL, 0, 0);
            SendMessageA(lb, LB_GETTEXT, k, (LPARAM)t);
            printf("lbsel %d %s\n", k, t);
        } else if (id == 100 && code == LBN_DBLCLK) {
            printf("lbdbl %d\n", (int)SendMessageA(lb, LB_GETCURSEL, 0, 0));
        } else if (id == 200 && code == CBN_SELCHANGE) {
            int k = (int)SendMessageA(cb, CB_GETCURSEL, 0, 0);
            GetWindowTextA(cb, t, sizeof t);
            printf("cbsel %d %s\n", k, t);
        } else if (id == 200 && (code == CBN_DROPDOWN || code == CBN_CLOSEUP)) {
            printf("cb %s\n", code == CBN_DROPDOWN ? "auf" : "zu");
        } else if (id == 300 && code == CBN_EDITCHANGE) {
            GetWindowTextA(cb2, t, sizeof t);
            printf("cbedit %s\n", t);
        } else if (id == 300 && code == CBN_SELCHANGE) {
            GetWindowTextA(cb2, t, sizeof t);
            printf("cb2sel %d %s\n", (int)SendMessageA(cb2, CB_GETCURSEL, 0, 0), t);
        } else {
            return 0;
        }
        fflush(stdout);
        return 0;
    }
    case WM_DESTROY:
        PostQuitMessage(4);
        return 0;
    }
    return DefWindowProcW(h, m, wp, lp);
}

int WINAPI WinMain(HINSTANCE inst, HINSTANCE prev, LPSTR cmd, int show) {
    WNDCLASSW wc = {0};
    wc.lpfnWndProc = wndproc;
    wc.hInstance = inst;
    wc.hbrBackground = (HBRUSH)(COLOR_3DFACE + 1);
    wc.lpszClassName = L"NoctaListen";
    RegisterClassW(&wc);
    HWND h = CreateWindowW(L"NoctaListen", L"Listen", WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, 460, 260, NULL, NULL, inst, NULL);
    ShowWindow(h, show);
    MSG msg;
    while (GetMessageW(&msg, NULL, 0, 0) > 0) {
        if (!IsDialogMessageW(h, &msg)) {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    printf("quit %d\n", (int)msg.wParam);
    fflush(stdout);
    return (int)msg.wParam;
}
