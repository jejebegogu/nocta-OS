/* Bildschirme, Tastaturbelegung und bestellte Bilder (RDW_INTERNALPAINT) */
#include <windows.h>
#include <stdio.h>

static int bilder, gemeldet;

static void taste(const char *was, UINT vk, UINT scan) {
    BYTE st[256] = {0};
    if (was[0] == '^') st[VK_SHIFT] = 0x80;
    if (was[0] == '@') st[VK_CONTROL] = st[VK_MENU] = 0x80;
    WCHAR w[8] = {0};
    int n = ToUnicodeEx(vk, scan, st, w, 8, 0, GetKeyboardLayout(0));
    printf("taste %s: %d U+%04X\n", was, n, w[0]);
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp) {
    switch (m) {
    case WM_PAINT: {
        RECT r;
        BOOL ungueltig = GetUpdateRect(h, &r, FALSE);
        DefWindowProcW(h, m, wp, lp);
        /* wie winit: das nächste Bild erst nach DefWindowProc bestellen, ohne ungültigen Bereich */
        /* Meldet der Compositor gerade noch etwas (Fokus), ist auch das fünfte ungültig: dann zählt das nächste */
        if (++bilder < 5 || (ungueltig && !gemeldet)) RedrawWindow(h, NULL, 0, RDW_INTERNALPAINT);
        else if (!gemeldet) { gemeldet = 1; printf("bilder 5, zuletzt ungueltig %d\n", ungueltig); fflush(stdout); }
        return 0;
    }
    case WM_KEYDOWN:
        printf("runter vk %#x scan %#x erweitert %d\n", (unsigned)wp, (unsigned)(lp >> 16) & 0xFF, (int)(lp >> 24) & 1);
        fflush(stdout);
        return 0;
    case WM_CHAR:
        printf("zeichen U+%04X\n", (unsigned)wp);
        fflush(stdout);
        return 0;
    case WM_DESTROY:
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(h, m, wp, lp);
}

static BOOL CALLBACK monitor(HMONITOR m, HDC dc, LPRECT r, LPARAM lp) {
    MONITORINFOEXW mi = {0};
    mi.cbSize = sizeof mi;
    GetMonitorInfoW(m, (MONITORINFO *)&mi);
    printf("monitor %ld,%ld %ldx%ld haupt %d %ls\n", r->left, r->top, r->right - r->left, r->bottom - r->top, (int)(mi.dwFlags & 1), mi.szDevice);
    return TRUE;
}

int main(void) {
    printf("groesse %dx%d\n", GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
    EnumDisplayMonitors(NULL, NULL, monitor, 0);
    DISPLAY_DEVICEW dd = {sizeof dd};
    BOOL da = EnumDisplayDevicesW(NULL, 0, &dd, 0);
    DEVMODEW dm = {0};
    dm.dmSize = sizeof dm;
    BOOL modus = EnumDisplaySettingsW(dd.DeviceName, ENUM_CURRENT_SETTINGS, &dm);
    printf("geraet %d %ls, modus %d %lux%lu %lu Bit\n", da, dd.DeviceName, modus, dm.dmPelsWidth, dm.dmPelsHeight, dm.dmBitsPerPel);
    UINT32 np = 0, nm = 0;
    LONG e = GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &np, &nm);
    printf("wege %ld %d\n", e, np >= 1 && nm >= 1);
    RECT zeiger;
    BOOL bereich = GetClipCursor(&zeiger);
    printf("zeigerbereich %d %ldx%ld, frei %d\n", bereich, zeiger.right - zeiger.left, zeiger.bottom - zeiger.top, ClipCursor(NULL));

    /* Scancodes: 0x15 = Y auf US, Z auf Deutsch; 0x27 = ; bzw. ö; 0x10 = Q */
    printf("vk %#x %#x, scan %#x\n", MapVirtualKeyW(0x15, MAPVK_VSC_TO_VK), MapVirtualKeyW(0x1D, MAPVK_VSC_TO_VK), MapVirtualKeyW('Q', MAPVK_VK_TO_VSC));
    taste("z-Taste", MapVirtualKeyW(0x15, MAPVK_VSC_TO_VK), 0x15);
    taste("^oe-Taste", MapVirtualKeyW(0x27, MAPVK_VSC_TO_VK), 0x27);
    taste("@q-Taste", 'Q', 0x10);
    fflush(stdout);

    WNDCLASSW wc = {0};
    wc.lpfnWndProc = proc;
    wc.hInstance = GetModuleHandleW(NULL);
    wc.lpszClassName = L"NoctaAnzeige";
    wc.hbrBackground = (HBRUSH)(COLOR_WINDOW + 1);
    RegisterClassW(&wc);
    CreateWindowW(wc.lpszClassName, L"Nocta Anzeige Test", WS_CAPTION | WS_SYSMENU | WS_VISIBLE, 0, 0, 300, 200, NULL, NULL, wc.hInstance, NULL);
    MSG msg;
    while (GetMessageW(&msg, NULL, 0, 0) > 0) {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    printf("ende\n");
    return 0;
}
