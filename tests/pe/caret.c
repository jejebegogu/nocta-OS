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
