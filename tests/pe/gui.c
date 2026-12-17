/* W6: Ein echtes Win32-Fensterprogramm (mingw, -mwindows).
 * Malt den Client blau, ein rotes Rechteck mit schwarzem Rand und Text.
 * Linksklick: Client wird grün. Tastendruck: Zeichen wird ausgegeben.
 * Schließen (WM_CLOSE vom Compositor) beendet mit Exitcode 7 über PostQuitMessage. */
#include <windows.h>
#include <stdio.h>

static int green = 0;
static int paints = 0;

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp) {
    switch (m) {
    case WM_CREATE:
        printf("create\n");
        fflush(stdout);
        return 0;
    case WM_PAINT: {
        PAINTSTRUCT ps;
        HDC dc = BeginPaint(h, &ps);
        RECT rc;
        GetClientRect(h, &rc);
        HBRUSH bg = CreateSolidBrush(green ? RGB(0, 200, 0) : RGB(0, 0, 255));
        FillRect(dc, &rc, bg);
        DeleteObject(bg);
        HBRUSH red = CreateSolidBrush(RGB(255, 0, 0));
        HGDIOBJ old = SelectObject(dc, red);
        Rectangle(dc, 20, 20, 120, 80);
        SelectObject(dc, old);
        DeleteObject(red);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, RGB(255, 255, 255));
        TextOutW(dc, 20, 100, L"Hallo Nocta", 11);
        EndPaint(h, &ps);
        printf("paint %d %s %ldx%ld\n", ++paints, green ? "gruen" : "blau", rc.right, rc.bottom);
        fflush(stdout);
        return 0;
    }
    case WM_LBUTTONDOWN:
        printf("click %d %d\n", (short)LOWORD(lp), (short)HIWORD(lp));
        fflush(stdout);
        green = 1;
        InvalidateRect(h, NULL, TRUE);
        return 0;
    case WM_CHAR:
        printf("char %c\n", (char)wp);
        fflush(stdout);
        return 0;
    case WM_DESTROY:
        printf("destroy\n");
        fflush(stdout);
        PostQuitMessage(7);
        return 0;
    }
    return DefWindowProcW(h, m, wp, lp);
}

int WINAPI WinMain(HINSTANCE inst, HINSTANCE prev, LPSTR cmd, int show) {
    WNDCLASSW wc = {0};
    wc.lpfnWndProc = proc;
    wc.hInstance = inst;
    wc.lpszClassName = L"NoctaTest";
    wc.hbrBackground = (HBRUSH)(COLOR_WINDOW + 1);
    wc.hCursor = LoadCursor(NULL, IDC_ARROW);
    if (!RegisterClassW(&wc)) return 1;
    HWND h = CreateWindowExW(0, L"NoctaTest", L"Nocta GUI Test", WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, 316, 254, NULL, NULL, inst, NULL);
    if (!h) return 2;
    ShowWindow(h, show);
    UpdateWindow(h);
    MSG msg;
    while (GetMessageW(&msg, NULL, 0, 0) > 0) {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    printf("quit %d\n", (int)msg.wParam);
    fflush(stdout);
    return (int)msg.wParam;
}
