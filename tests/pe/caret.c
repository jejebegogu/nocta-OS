/* Einfügemarke: CreateCaret/SetCaretPos/ShowCaret/HideCaret, im Compositor geprüft. */
#include <windows.h>
#include <stdio.h>

static void say(const char *s) { printf("%s\n", s); fflush(stdout); }

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    switch (m) {
    case WM_PAINT: {
        PAINTSTRUCT ps;
        HDC dc = BeginPaint(h, &ps);
        RECT r;
        GetClientRect(h, &r);
        FillRect(dc, &r, (HBRUSH)GetStockObject(WHITE_BRUSH));
        EndPaint(h, &ps);
        return 0;
    }
    case WM_CHAR:
        if (w == 'h') {
            HideCaret(h);
            say("versteckt");
        } else if (w == 's') {
            ShowCaret(h);
            say("gezeigt");
        }
        return 0;
    case WM_DESTROY:
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(h, m, w, l);
}

/* Rechtecke, Gerätekontext und Threadzustand */
static int kleinteile(HWND h) {
    RECT a = {10, 10, 100, 100}, ecke = {50, 50, 150, 150}, seite = {50, 10, 150, 150}, mitte = {20, 0, 30, 200}, r;
    int ok = SubtractRect(&r, &a, &ecke) && EqualRect(&r, &a) && SubtractRect(&r, &a, &mitte) && EqualRect(&r, &a);
    ok = ok && SubtractRect(&r, &a, &seite) && r.left == 10 && r.right == 50 && r.bottom == 100;
    ok = ok && !SubtractRect(&r, &a, &a) && r.right == 0;
    HDC dc = CreateCompatibleDC(NULL);
    ok = ok && GetBkMode(dc) == OPAQUE && SetBkMode(dc, TRANSPARENT) == OPAQUE && GetBkMode(dc) == TRANSPARENT;
    ok = ok && SetLayout(dc, LAYOUT_BITMAPORIENTATIONPRESERVED) == 0;
    ok = ok && GetLayout(dc) == LAYOUT_BITMAPORIENTATIONPRESERVED && SetLayout(NULL, 0) == GDI_ERROR;
    SetDCBrushColor(dc, RGB(1, 2, 3));
    SetDCPenColor(dc, RGB(4, 5, 6));
    ok = ok && GetDCBrushColor(dc) == RGB(1, 2, 3) && GetDCPenColor(dc) == RGB(4, 5, 6);
    DeleteDC(dc);
    XFORM doppelt = {2, 0, 0, 2, 0, 0}, weiter = {1, 0, 0, 1, 5, 7}, x;
    ok = ok && CombineTransform(&x, &weiter, &doppelt) && x.eM11 == 2 && x.eDx == 10 && x.eDy == 14;
    ok = ok && CombineTransform(&x, &doppelt, &weiter) && x.eM22 == 2 && x.eDx == 5 && !CombineTransform(NULL, &x, &x);
    GUITHREADINFO t = {0};
    ok = ok && !GetGUIThreadInfo(GetCurrentThreadId(), &t); /* cbSize fehlt */
    t.cbSize = sizeof t;
    ok = ok && GetGUIThreadInfo(GetCurrentThreadId(), &t) && t.hwndCaret == h && (t.flags & GUI_CARETBLINKING);
    ok = ok && t.rcCaret.left == 50 && t.rcCaret.top == 40 && t.rcCaret.right == 54 && t.rcCaret.bottom == 60;
    return ok && !GetGUIThreadInfo(0x7FFFFFF0, &t);
}

int main(void) {
    WNDCLASSW wc = {0};
    wc.lpfnWndProc = proc;
    wc.hInstance = GetModuleHandleW(NULL);
    wc.lpszClassName = L"CaretTest";
    RegisterClassW(&wc);
    HWND h = CreateWindowExW(0, L"CaretTest", L"Nocta Caret Test", WS_OVERLAPPEDWINDOW, 0, 0, 300, 200, NULL, NULL,
                             wc.hInstance, NULL);
    /* Vor CreateCaret: keine Marke */
    POINT p;
    int ok = !SetCaretPos(1, 1) && !GetCaretPos(&p) && !ShowCaret(NULL);
    ok = ok && CreateCaret(h, NULL, 4, 20) && SetCaretPos(50, 40);
    ok = ok && GetCaretPos(&p) && p.x == 50 && p.y == 40;
    ok = ok && !ShowCaret((HWND)0x1234); /* fremdes Fenster */
    ok = ok && ShowCaret(h);
    ok = ok && GetCaretBlinkTime() > 0;
    ok = ok && kleinteile(h);
    printf("api=%s\n", ok ? "ok" : "FEHLER");
    ShowWindow(h, SW_SHOW);
    UpdateWindow(h);
    say("bereit");
    MSG m;
    while (GetMessageW(&m, NULL, 0, 0) > 0) {
        TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    DestroyCaret();
    return 0;
}
