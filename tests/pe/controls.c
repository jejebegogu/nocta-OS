/* W6b: eingebaute Steuerelemente und MessageBox (mingw, -mwindows).
 * Knopf (101) fragt per MessageBox (Ja/Nein) und meldet die Antwort,
 * Kontrollkästchen (102) meldet seinen Zustand, Textfeld (103) meldet jede Änderung,
 * Optionsfelder (104/105) melden die Auswahl. */
#include <windows.h>
#include <stdio.h>

static HWND edit;

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp) {
    switch (m) {
    case WM_CREATE: {
        HINSTANCE inst = ((CREATESTRUCTW *)lp)->hInstance;
        CreateWindowExW(0, L"STATIC", L"Name:", WS_CHILD | WS_VISIBLE, 20, 22, 60, 20, h, (HMENU)100, inst, NULL);
        edit = CreateWindowExW(0, L"EDIT", L"", WS_CHILD | WS_VISIBLE | WS_TABSTOP, 80, 18, 200, 26, h, (HMENU)103, inst, NULL);
        CreateWindowExW(0, L"BUTTON", L"Speichern", WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON, 20, 60, 120, 30, h, (HMENU)101, inst, NULL);
        CreateWindowExW(0, L"BUTTON", L"Merken", WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX, 160, 64, 120, 22, h, (HMENU)102, inst, NULL);
        CreateWindowExW(0, L"BUTTON", L"Hell", WS_CHILD | WS_VISIBLE | WS_GROUP | BS_AUTORADIOBUTTON, 20, 104, 100, 22, h, (HMENU)104, inst, NULL);
        CreateWindowExW(0, L"BUTTON", L"Dunkel", WS_CHILD | WS_VISIBLE | BS_AUTORADIOBUTTON, 130, 104, 100, 22, h, (HMENU)105, inst, NULL);
        CheckDlgButton(h, 104, BST_CHECKED);
        printf("create\n");
        fflush(stdout);
        return 0;
    }
    case WM_COMMAND: {
        int id = LOWORD(wp), code = HIWORD(wp);
        if (id == 101 && code == BN_CLICKED) {
            printf("button\n");
            fflush(stdout);
            wchar_t name[64];
            GetWindowTextW(edit, name, 64);
            wchar_t q[128];
            swprintf(q, 128, L"%ls speichern?", name);
            int r = MessageBoxW(h, q, L"Frage", MB_YESNO | MB_ICONQUESTION);
            printf("msgbox %d\n", r);
            fflush(stdout);
        } else if (id == 102 && code == BN_CLICKED) {
            printf("check %d\n", (int)IsDlgButtonChecked(h, 102));
            fflush(stdout);
        } else if ((id == 104 || id == 105) && code == BN_CLICKED) {
            printf("radio %d %d\n", (int)IsDlgButtonChecked(h, 104), (int)IsDlgButtonChecked(h, 105));
            fflush(stdout);
        } else if (id == 103 && code == EN_CHANGE) {
            char t[64];
            GetWindowTextA(edit, t, 64);
            printf("edit %s\n", t);
            fflush(stdout);
        }
        return 0;
    }
    case WM_DESTROY:
        PostQuitMessage(3);
        return 0;
    }
    return DefWindowProcW(h, m, wp, lp);
}

int WINAPI WinMain(HINSTANCE inst, HINSTANCE prev, LPSTR cmd, int show) {
    WNDCLASSW wc = {0};
    wc.lpfnWndProc = proc;
    wc.hInstance = inst;
    wc.lpszClassName = L"NoctaControls";
    wc.hbrBackground = (HBRUSH)(COLOR_BTNFACE + 1);
    RegisterClassW(&wc);
    HWND h = CreateWindowExW(0, L"NoctaControls", L"Steuerelemente", WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, 316, 200, NULL, NULL, inst, NULL);
    ShowWindow(h, show);
    UpdateWindow(h);
    MSG msg;
    while (GetMessageW(&msg, NULL, 0, 0) > 0) {
        /* F5: beschäftigt sein, damit sich Klick und Tasten stauen */
        if (msg.message == WM_KEYDOWN && msg.wParam == VK_F5) {
            printf("schlaf\n");
            fflush(stdout);
            Sleep(700);
        }
        if (!IsDialogMessageW(h, &msg)) {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    printf("quit %d\n", (int)msg.wParam);
    fflush(stdout);
    return (int)msg.wParam;
}
