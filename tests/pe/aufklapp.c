/* Aufklappfenster, das das Programm selbst zeichnet: Lage, Durchsichtigkeit (UpdateLayeredWindow),
   Mauseinfang, Verschieben. Danach malt ein zweiter Prozess in das Fenster: aufklapp.exe HWND */
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>

static HWND haupt, auf;

static LRESULT CALLBACK popproc(HWND h, UINT m, WPARAM wp, LPARAM lp) {
    if (m == WM_LBUTTONDOWN) {
        POINT p = {(short)LOWORD(lp), (short)HIWORD(lp)};
        int drin = p.x >= 0 && p.y >= 0 && p.x < 80 && p.y < 60;
        ClientToScreen(h, &p);
        ScreenToClient(haupt, &p);
        printf("popup %d,%d im Fenster %ld,%ld drin %d\n", (short)LOWORD(lp), (short)HIWORD(lp), p.x, p.y, drin);
        fflush(stdout);
        if (drin) SetWindowPos(h, NULL, 10, 100, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        else {
            ReleaseCapture();
            ShowWindow(h, SW_HIDE);
        }
        return 0;
    }
    return DefWindowProcW(h, m, wp, lp);
}

/* 80x60, links deckend rot, rechts durchsichtig */
static void fuellen(void) {
    BITMAPINFO bi = {{sizeof(BITMAPINFOHEADER), 80, -60, 1, 32, BI_RGB}};
    DWORD *px;
    HDC dc = CreateCompatibleDC(NULL);
    HBITMAP b = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, (void **)&px, NULL, 0);
    for (int i = 0; i < 80 * 60; i++) px[i] = i % 80 < 40 ? 0xFFFF0000 : 0;
    SelectObject(dc, b);
    POINT wo = {100, 50}, von = {0, 0};
    SIZE gross = {80, 60};
    BLENDFUNCTION f = {AC_SRC_OVER, 0, 255, AC_SRC_ALPHA};
    printf("setzen %d\n", UpdateLayeredWindow(auf, NULL, &wo, &gross, dc, &von, 0, &f, ULW_ALPHA));
    DeleteDC(dc);
    DeleteObject(b);
}

/* Wie Office: ein Streifen rechts außen am Fensterrahmen als Schatten. Den zeichnet Nocta selbst. */
static void schatten(HWND h) {
    static HWND s;
    RECT r;
    GetWindowRect(h, &r);
    BITMAPINFO bi = {{sizeof(BITMAPINFOHEADER), 8, -(r.bottom - r.top), 1, 32, BI_RGB}};
    DWORD *px;
    HDC dc = CreateCompatibleDC(NULL);
    HBITMAP b = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, (void **)&px, NULL, 0);
    for (int i = 0; i < 8 * (r.bottom - r.top); i++) px[i] = 0xFFFF0000;
    SelectObject(dc, b);
    POINT wo = {r.right, r.top}, von = {0, 0};
    SIZE gross = {8, r.bottom - r.top};
    BLENDFUNCTION f = {AC_SRC_OVER, 0, 255, AC_SRC_ALPHA};
    s = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW, L"aufklapp", NULL, WS_POPUP, 0, 0, 0, 0, NULL, NULL, NULL, NULL);
    BOOL ok = UpdateLayeredWindow(s, NULL, &wo, &gross, dc, &von, 0, &f, ULW_ALPHA);
    ShowWindow(s, SW_SHOWNOACTIVATE);
    printf("schatten %d sichtbar %d\n", ok, IsWindowVisible(s));
    DeleteDC(dc);
    DeleteObject(b);
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp) {
    switch (m) {
    case WM_LBUTTONDOWN:
        schatten(h);
        auf = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE, L"aufklapp", NULL, WS_POPUP, 0, 0, 1, 1, h, NULL, NULL, NULL);
        fuellen();
        ShowWindow(auf, SW_SHOWNOACTIVATE);
        SetCapture(auf);
        POINT p = {110, 60};
        printf("offen, unter dem Punkt %d\n", WindowFromPoint(p) == auf);
        fflush(stdout);
        return 0;
    case WM_RBUTTONDOWN: {
        char ich[MAX_PATH], zeile[400];
        GetModuleFileNameA(NULL, ich, sizeof ich);
        snprintf(zeile, sizeof zeile, "\"%s\" %llx", ich, (unsigned long long)(ULONG_PTR)h);
        STARTUPINFOA si = {sizeof si};
        PROCESS_INFORMATION pi;
        CreateProcessA(NULL, zeile, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi);
        CloseHandle(pi.hProcess);
        return 0;
    }
    case WM_DESTROY:
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(h, m, wp, lp);
}

int main(int argc, char **argv) {
    if (argc == 2) {
        HWND h = (HWND)(ULONG_PTR)strtoull(argv[1], NULL, 16);
        RECT r, gruen = {200, 20, 280, 80};
        BOOL ok = GetClientRect(h, &r);
        HDC dc = GetDC(h);
        HBRUSH b = CreateSolidBrush(RGB(0, 200, 0));
        FillRect(dc, &gruen, b);
        /* Verschobene Weltkoordinaten */
        XFORM x = {1, 0, 0, 1, 200, 100};
        RECT null = {0, 0, 40, 40};
        int modus = SetGraphicsMode(dc, GM_ADVANCED);
        printf("fremd %d %ldx%ld, modus %d, welt %d\n", ok, r.right, r.bottom, modus, SetWorldTransform(dc, &x));
        FillRect(dc, &null, b);
        ReleaseDC(h, dc);
        printf("gemalt\n");
        return 0;
    }
    WNDCLASSW wc = {0}, wp = {0};
    wc.lpfnWndProc = proc;
    wc.lpszClassName = L"aufklapp-haupt";
    wc.hbrBackground = CreateSolidBrush(RGB(0, 0, 255));
    RegisterClassW(&wc);
    wp.lpfnWndProc = popproc;
    wp.lpszClassName = L"aufklapp";
    RegisterClassW(&wp);
    RECT r = {0, 0, 300, 200};
    AdjustWindowRect(&r, WS_OVERLAPPEDWINDOW, FALSE);
    haupt = CreateWindowExW(0, L"aufklapp-haupt", L"Nocta Aufklapp Test", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 100, 100, r.right - r.left,
                            r.bottom - r.top, NULL, NULL, NULL, NULL);
    printf("bereit\n");
    fflush(stdout);
    MSG m;
    while (GetMessageW(&m, NULL, 0, 0) > 0) DispatchMessageW(&m);
    printf("ende\n");
    return 0;
}
