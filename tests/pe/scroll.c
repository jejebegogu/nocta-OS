/* W6f: Bildlaufleisten am Fensterrand (WS_VSCROLL), SCROLLBAR-Steuerelement, ScrollWindowEx.
 * Der Client zeigt 100 Zeilen à 20 px; Zeile k hat die Farbe RGB(k*2, 100, 250 - k*2). */
#include <stdio.h>
#include <windows.h>

#define ROW 20
static int pos = 0, hpos = 0;
static HWND sb;

static COLORREF row_color(int k) { return RGB(k * 2, 100, 250 - k * 2); }

static void set_pos(HWND h, int np) {
    SCROLLINFO si = {sizeof si, SIF_ALL};
    GetScrollInfo(h, SB_VERT, &si);
    int max = si.nMax - (int)si.nPage + 1;
    if (np < 0) np = 0;
    if (np > max) np = max;
    if (np == pos) return;
    ScrollWindowEx(h, 0, (pos - np) * ROW, NULL, NULL, NULL, NULL, SW_INVALIDATE | SW_ERASE);
    pos = np;
    SetScrollPos(h, SB_VERT, pos, TRUE);
    UpdateWindow(h);
}

static LRESULT CALLBACK wndproc(HWND h, UINT m, WPARAM wp, LPARAM lp) {
    switch (m) {
    case WM_CREATE: {
        SCROLLINFO si = {sizeof si, SIF_RANGE | SIF_PAGE | SIF_POS, 0, 99, 10, 0};
        SetScrollInfo(h, SB_VERT, &si, TRUE);
        sb = CreateWindowExW(0, L"SCROLLBAR", NULL, WS_CHILD | WS_VISIBLE | SBS_HORZ, 180, 20, 160, 17, h, (HMENU)7, NULL, NULL);
        SetScrollRange(sb, SB_CTL, 0, 10, TRUE);
        RECT r;
        GetClientRect(h, &r);
        int mn, mx;
        GetScrollRange(sb, SB_CTL, &mn, &mx);
        printf("create client=%ld vscroll=%d ctl=%d..%d metrics=%d\n", r.right, (GetWindowLongW(h, GWL_STYLE) & WS_VSCROLL) != 0, mn, mx,
               GetSystemMetrics(SM_CXVSCROLL));
        fflush(stdout);
        return 0;
    }
    case WM_VSCROLL: {
        int code = LOWORD(wp), np = pos;
        if (code == SB_LINEDOWN) np = pos + 1;
        else if (code == SB_LINEUP) np = pos - 1;
        else if (code == SB_PAGEDOWN) np = pos + 10;
        else if (code == SB_PAGEUP) np = pos - 10;
        else if (code == SB_THUMBTRACK || code == SB_THUMBPOSITION) {
            SCROLLINFO si = {sizeof si, SIF_TRACKPOS};
            GetScrollInfo(h, SB_VERT, &si);
            np = code == SB_THUMBTRACK ? si.nTrackPos : HIWORD(wp);
        } else if (code == SB_ENDSCROLL) {
            printf("vend %d\n", pos);
            fflush(stdout);
            return 0;
        }
        set_pos(h, np);
        printf("vscroll %d %d\n", code, pos);
        fflush(stdout);
        return 0;
    }
    case WM_HSCROLL:
        if ((HWND)lp == sb) {
            int code = LOWORD(wp);
            if (code == SB_LINERIGHT) hpos++;
            else if (code == SB_LINELEFT) hpos--;
            else if (code == SB_PAGERIGHT) hpos += 3;
            else if (code == SB_PAGELEFT) hpos -= 3;
            else if (code == SB_THUMBPOSITION) hpos = HIWORD(wp);
            else return 0;
            if (hpos < 0) hpos = 0;
            if (hpos > 10) hpos = 10;
            SetScrollPos(sb, SB_CTL, hpos, TRUE);
            printf("hscroll %d %d\n", code, GetScrollPos(sb, SB_CTL));
            fflush(stdout);
        }
        return 0;
    case WM_PAINT: {
        PAINTSTRUCT ps;
        HDC dc = BeginPaint(h, &ps);
        RECT c;
        GetClientRect(h, &c);
        for (int k = 0; k < 100; k++) {
            int y = (k - pos) * ROW;
            if (y + ROW <= ps.rcPaint.top || y >= ps.rcPaint.bottom) continue;
            RECT r = {0, y, 170, y + ROW};
            HBRUSH b = CreateSolidBrush(row_color(k));
            FillRect(dc, &r, b);
            DeleteObject(b);
        }
        EndPaint(h, &ps);
        return 0;
    }
    case WM_MOUSEWHEEL:
        set_pos(h, pos - GET_WHEEL_DELTA_WPARAM(wp) / WHEEL_DELTA * 3);
        printf("wheel %d\n", pos);
        fflush(stdout);
        return 0;
    case WM_DESTROY:
        PostQuitMessage(6);
        return 0;
    }
    return DefWindowProcW(h, m, wp, lp);
}

int WINAPI WinMain(HINSTANCE inst, HINSTANCE prev, LPSTR cmd, int show) {
    WNDCLASSW wc = {0};
    wc.lpfnWndProc = wndproc;
    wc.hInstance = inst;
    wc.hbrBackground = (HBRUSH)(COLOR_WINDOW + 1);
    wc.lpszClassName = L"NoctaBildlauf";
    RegisterClassW(&wc);
    HWND h = CreateWindowW(L"NoctaBildlauf", L"Bildlauf", WS_OVERLAPPEDWINDOW | WS_VSCROLL, CW_USEDEFAULT, CW_USEDEFAULT, 400, 300, NULL, NULL,
                           inst, NULL);
    ShowWindow(h, show);
    MSG msg;
    while (GetMessageW(&msg, NULL, 0, 0) > 0) {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    printf("quit %d\n", (int)msg.wParam);
    fflush(stdout);
    return (int)msg.wParam;
}
