/* W6d: Menüleiste aus MENU-Ressource (Klassenmenü), Untermenüs, Häkchen, Tastenkürzel
 * (ACCELERATORS) und Kontextmenü über TrackPopupMenu. */
#include <windows.h>
#include <stdio.h>

static HMENU ctx;

static LRESULT CALLBACK wndproc(HWND h, UINT m, WPARAM wp, LPARAM lp) {
    switch (m) {
    case WM_CREATE:
        printf("create %d\n", GetMenuItemCount(GetMenu(h)));
        fflush(stdout);
        return 0;
    case WM_INITMENUPOPUP:
        printf("initpopup %d\n", (int)LOWORD(lp));
        fflush(stdout);
        return 0;
    case WM_COMMAND: {
        int id = LOWORD(wp);
        if (id == 102) {
            HMENU menu = GetMenu(h);
            UINT st = GetMenuState(menu, 102, MF_BYCOMMAND);
            CheckMenuItem(menu, 102, MF_BYCOMMAND | ((st & MF_CHECKED) ? MF_UNCHECKED : MF_CHECKED));
            printf("cmd 102 checked %d\n", (GetMenuState(menu, 102, MF_BYCOMMAND) & MF_CHECKED) ? 1 : 0);
        } else {
            printf("cmd %d %d\n", id, (int)HIWORD(wp));
        }
        fflush(stdout);
        if (id == 103)
            DestroyWindow(h);
        return 0;
    }
    case WM_RBUTTONUP: {
        int r = TrackPopupMenu(ctx, TPM_RETURNCMD | TPM_NONOTIFY, (short)LOWORD(lp), (short)HIWORD(lp), 0, h, NULL);
        printf("ctx %d\n", r);
        fflush(stdout);
        return 0;
    }
    case WM_PAINT: {
        PAINTSTRUCT ps;
        HDC dc = BeginPaint(h, &ps);
        HBRUSH b = CreateSolidBrush(RGB(30, 40, 90));
        FillRect(dc, &ps.rcPaint, b);
        DeleteObject(b);
        EndPaint(h, &ps);
        return 0;
    }
    case WM_DESTROY:
        PostQuitMessage(5);
        return 0;
    }
    return DefWindowProcW(h, m, wp, lp);
}

int WINAPI WinMain(HINSTANCE inst, HINSTANCE prev, LPSTR cmd, int show) {
    WNDCLASSW wc = {0};
    wc.lpfnWndProc = wndproc;
    wc.hInstance = inst;
    wc.lpszClassName = L"NoctaMenu";
    wc.lpszMenuName = MAKEINTRESOURCEW(300);
    RegisterClassW(&wc);
    ctx = CreatePopupMenu();
    AppendMenuW(ctx, MF_STRING, 301, L"Kopieren");
    AppendMenuW(ctx, MF_STRING, 302, L"Einfügen");
    HACCEL acc = LoadAcceleratorsW(inst, MAKEINTRESOURCEW(400));
    HWND h = CreateWindowW(L"NoctaMenu", L"Menüs", WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, 480, 320, NULL, NULL, inst, NULL);
    ShowWindow(h, show);
    MSG msg;
    while (GetMessageW(&msg, NULL, 0, 0) > 0) {
        if (!TranslateAcceleratorW(h, acc, &msg)) {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    printf("quit %d\n", (int)msg.wParam);
    fflush(stdout);
    return (int)msg.wParam;
}
