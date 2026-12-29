/* Eigene Titelleiste: WM_NCHITTEST meldet oben Titel und Knöpfe, DefWindowProc macht daraus
   Verschieben, Maximieren, Minimieren. Ein Kindfenster ist für die Maus durchsichtig. */
#include <windows.h>
#include <windowsx.h>
#include <stdio.h>

static int zuletzt = -1;

static LRESULT CALLBACK kindproc(HWND h, UINT m, WPARAM wp, LPARAM lp) {
    if (m == WM_NCHITTEST) return HTTRANSPARENT;
    if (m == WM_LBUTTONDOWN) printf("Kind bekam den Klick\n"), fflush(stdout);
    return DefWindowProcW(h, m, wp, lp);
}

/* Gewöhnliches Fenster, das sich überall am Inhalt ziehen lässt: behält die Titelleiste von Nocta */
static LRESULT CALLBACK ziehproc(HWND h, UINT m, WPARAM wp, LPARAM lp) {
    if (m == WM_NCHITTEST) return HTCAPTION;
    if (m == WM_KEYDOWN && wp == 'Q') PostQuitMessage(0);
    return DefWindowProcW(h, m, wp, lp);
}

/* Ohne Titelleiste wie bei winit: nimmt ihren Platz, sagt aber bei WM_NCHITTEST nichts darüber */
static LRESULT CALLBACK ohneproc(HWND h, UINT m, WPARAM wp, LPARAM lp) {
    if (m == WM_NCCALCSIZE && wp) return 0;
    if (m == WM_KEYDOWN && wp == 'Q') PostQuitMessage(0);
    return DefWindowProcW(h, m, wp, lp);
}

static void verfolgen(HWND h, DWORD flags) {
    TRACKMOUSEEVENT t = {sizeof t, flags, h, 200};
    TrackMouseEvent(&t);
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp) {
    RECT r;
    switch (m) {
    case WM_NCHITTEST: {
        POINT p = {GET_X_LPARAM(lp), GET_Y_LPARAM(lp)};
        LRESULT std = DefWindowProcW(h, m, wp, lp);
        if (std != HTCLIENT) return std;
        ScreenToClient(h, &p);
        GetClientRect(h, &r);
        if (p.y >= 30) return HTCLIENT;
        if (p.x < 100) return HTCAPTION;
        if (p.x < 130) return HTMINBUTTON;
        if (p.x < 160) return HTMAXBUTTON;
        if (p.x < 190) return HTCLOSE;
        return HTCAPTION;
    }
    case WM_NCMOUSEMOVE:
        if (zuletzt != 1) {
            zuletzt = 1;
            printf("ueber dem Titel %d\n", (int)wp);
            verfolgen(h, TME_LEAVE | TME_NONCLIENT);
        }
        break;
    case WM_MOUSEMOVE:
        if (zuletzt != 0) {
            zuletzt = 0;
            printf("ueber dem Inhalt\n");
            verfolgen(h, TME_LEAVE);
        }
        break;
    /* Dieser Knopf macht alles selbst und reicht nur das Loslassen weiter */
    case WM_NCLBUTTONDOWN:
        if (wp == HTCLOSE) {
            printf("Schliessen gedrueckt\n");
            fflush(stdout);
            return 0;
        }
        break;
    case WM_NCLBUTTONUP:
        if (wp == HTCLOSE) printf("Schliessen losgelassen\n");
        if (wp == HTMAXBUTTON || wp == HTMINBUTTON) printf("Loslassen kam beim Programm an\n");
        break;
    case WM_CLOSE: printf("WM_CLOSE von DefWindowProc\n"); break;
    case WM_NCMOUSELEAVE: printf("Titel verlassen\n"); break;
    case WM_MOUSELEAVE: printf("Inhalt verlassen\n"); break;
    case WM_LBUTTONDOWN: {
        TRACKMOUSEEVENT t = {sizeof t, TME_QUERY, NULL, 0};
        printf("Klick bei %d,%d\n", GET_X_LPARAM(lp), GET_Y_LPARAM(lp));
        verfolgen(h, TME_HOVER);
        TrackMouseEvent(&t);
        printf("verfolgt %d, warten %lu\n", t.dwFlags == (TME_HOVER | TME_LEAVE) && t.hwndTrack == h, t.dwHoverTime);
        break;
    }
    case WM_MOUSEHOVER: {
        TRACKMOUSEEVENT t = {sizeof t, TME_QUERY, NULL, 0};
        TrackMouseEvent(&t);
        printf("ruht bei %d,%d, danach nur noch Verlassen %d\n", GET_X_LPARAM(lp), GET_Y_LPARAM(lp), t.dwFlags == TME_LEAVE);
        break;
    }
    case WM_WINDOWPOSCHANGED: {
        WINDOWPOS *p = (WINDOWPOS *)lp;
        if (!(p->flags & SWP_NOSIZE) && IsWindowVisible(h)) {
            GetClientRect(h, &r);
            printf("neue Lage passt %d\n", p->cx >= r.right && p->cy >= r.bottom);
        }
        break;
    }
    case WM_SIZE: {
        WINDOWPLACEMENT wpl = {sizeof wpl};
        GetWindowPlacement(h, &wpl);
        printf("Groesse Art %d, zoom %d, klein %d, zeigen %u, normal %ld\n", (int)wp, IsZoomed(h) != 0, IsIconic(h) != 0,
               wpl.showCmd, wpl.rcNormalPosition.right - wpl.rcNormalPosition.left);
        if (wp == SIZE_MINIMIZED) SetTimer(h, 1, 500, NULL);
        break;
    }
    case WM_KEYDOWN:
        if (wp == 'Q') DestroyWindow(h);
        if (wp == 'Z') {
            CreateWindowW(L"Ziehbar", L"Nocta Ziehbar", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 0, 0, 240, 160, NULL, NULL, NULL, NULL);
            CreateWindowW(L"Ohne", L"Nocta Ohne Rahmen", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 0, 0, 240, 160, NULL, NULL, NULL, NULL);
            printf("ziehbar\n");
        }
        break;
    case WM_TIMER:
        KillTimer(h, 1);
        printf("zurueckholen %d\n", ShowWindow(h, SW_RESTORE) != 0);
        break;
    case WM_DESTROY: PostQuitMessage(0); return 0;
    }
    fflush(stdout);
    return DefWindowProcW(h, m, wp, lp);
}

int main(void) {
    WNDCLASSW k = {0};
    MSG msg;
    HWND h;
    k.lpfnWndProc = proc;
    k.hInstance = GetModuleHandleW(NULL);
    k.lpszClassName = L"Rahmen";
    k.hbrBackground = CreateSolidBrush(RGB(0, 0, 255));
    RegisterClassW(&k);
    k.lpfnWndProc = kindproc;
    k.lpszClassName = L"Kind";
    RegisterClassW(&k);
    k.lpfnWndProc = ziehproc;
    k.lpszClassName = L"Ziehbar";
    RegisterClassW(&k);
    k.lpfnWndProc = ohneproc;
    k.lpszClassName = L"Ohne";
    RegisterClassW(&k);
    h = CreateWindowW(L"Rahmen", L"Nocta Rahmen Test", WS_POPUP | WS_THICKFRAME | WS_MAXIMIZEBOX | WS_MINIMIZEBOX, 0, 0, 300, 200, NULL,
                      NULL, NULL, NULL);
    CreateWindowW(L"Kind", L"", WS_CHILD | WS_VISIBLE, 50, 100, 100, 50, h, NULL, NULL, NULL);
    printf("Punkt daneben %d\n", (int)SendMessageW(h, WM_NCHITTEST, 0, MAKELPARAM(2000, 2000)));
    ShowWindow(h, SW_SHOW);
    printf("bereit\n");
    fflush(stdout);
    while (GetMessageW(&msg, NULL, 0, 0) > 0) {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    printf("ende\n");
    return 0;
}
