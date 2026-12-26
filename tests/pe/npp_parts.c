/* Funktionen, die Notepad++ beim Start braucht: Fenster-Unterklassen, Fokus, DeferWindowPos,
 * GetAncestor, Zwischenablage-Listener, RegisterDragDrop, HMAC, CreateBitmap, Textmessung,
 * Gebietsschema-Namen, erweiterte Datei-Infos, InitOnce, Encode/DecodePointer, shlwapi. */
#define _WIN32_WINNT 0x0A00
#define WINVER 0x0A00
#include <windows.h>
#include <commctrl.h>
#include <bcrypt.h>
#include <ole2.h>
#include <shlwapi.h>
#include <stdio.h>
#include <string.h>

static int fehler = 0;
#define PRUEFE(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s\n", __LINE__, #c); fehler = 1; } } while (0)

/* ---- Unterklassen ---- */
static char spur[64];
static int nspur;
static LRESULT CALLBACK basis(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_USER + 1) { spur[nspur++] = 'B'; return 100; }
    return DefWindowProcA(h, m, w, l);
}
static LRESULT CALLBACK sub(HWND h, UINT m, WPARAM w, LPARAM l, UINT_PTR id, DWORD_PTR ref) {
    if (m == WM_USER + 1) {
        spur[nspur++] = (char)ref;
        return DefSubclassProc(h, m, w, l) + (LRESULT)id;
    }
    return DefSubclassProc(h, m, w, l);
}

static int setfocus_n, killfocus_n;
static LRESULT CALLBACK fokus(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_SETFOCUS) setfocus_n++;
    if (m == WM_KILLFOCUS) killfocus_n++;
    return DefWindowProcA(h, m, w, l);
}

static int clip_updates;
static LRESULT CALLBACK clipwnd(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_CLIPBOARDUPDATE) clip_updates++;
    return DefWindowProcA(h, m, w, l);
}

/* Minimales IDropTarget, zählt nur die Referenzen */
typedef struct { IDropTargetVtbl *vt; LONG ref; } Ziel;
static HRESULT STDMETHODCALLTYPE z_qi(IDropTarget *t, REFIID r, void **o) { (void)t; (void)r; *o = NULL; return E_NOINTERFACE; }
static ULONG STDMETHODCALLTYPE z_add(IDropTarget *t) { return ++((Ziel *)t)->ref; }
static ULONG STDMETHODCALLTYPE z_rel(IDropTarget *t) { return --((Ziel *)t)->ref; }
static IDropTargetVtbl zvt = {z_qi, z_add, z_rel, NULL, NULL, NULL, NULL};

static int tcn_changing, tcn_change, tab_drawn, sb_drawn;
static LRESULT CALLBACK eltern(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_NOTIFY) {
        NMHDR *n = (NMHDR *)l;
        if (n->code == TCN_SELCHANGING) { tcn_changing++; return FALSE; }
        if (n->code == TCN_SELCHANGE) tcn_change++;
    }
    if (m == WM_DRAWITEM) {
        DRAWITEMSTRUCT *d = (DRAWITEMSTRUCT *)l;
        if (d->CtlType == ODT_TAB && d->itemData == 0x77) tab_drawn++;
        if (d->CtlType != ODT_TAB && d->itemData == 0x99) sb_drawn++;
        return TRUE;
    }
    return DefWindowProcA(h, m, w, l);
}

/* ---- Werkzeugleiste/Rebar ---- */
static int tb_cmd, tb_dropdown;
static LRESULT CALLBACK eltern2(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_COMMAND && LOWORD(w) == 100) tb_cmd++;
    if (m == WM_NOTIFY && ((NMHDR *)l)->code == TBN_DROPDOWN && ((NMTOOLBARW *)l)->iItem == 101) tb_dropdown++;
    return DefWindowProcW(h, m, w, l);
}

static int once_runs;
static BOOL CALLBACK once_fn(PINIT_ONCE o, PVOID p, PVOID *ctx) {
    (void)o; (void)p;
    once_runs++;
    *ctx = (PVOID)0x1230;
    return TRUE;
}

static int hs_code[16], hs_pos[16], nhs;
static LRESULT CALLBACK regler_eltern(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_HSCROLL && nhs < 16) { hs_code[nhs] = LOWORD(w); hs_pos[nhs] = HIWORD(w); nhs++; (void)l; return 0; }
    return DefWindowProcW(h, m, w, l);
}

static void hex(const BYTE *b, int n, char *out) {
    for (int i = 0; i < n; i++) sprintf(out + 2 * i, "%02x", b[i]);
}

int main(void) {
    HINSTANCE hi = GetModuleHandleA(NULL);
    WNDCLASSA wc = {0};
    wc.lpfnWndProc = basis; wc.hInstance = hi; wc.lpszClassName = "NppBasis";
    RegisterClassA(&wc);
    wc.lpfnWndProc = fokus; wc.lpszClassName = "NppFokus";
    RegisterClassA(&wc);
    wc.lpfnWndProc = clipwnd; wc.lpszClassName = "NppClip";
    RegisterClassA(&wc);

    /* Unterklassen: zuletzt eingetragene zuerst, DefSubclassProc reicht weiter */
    HWND top = CreateWindowExA(0, "NppBasis", "oben", WS_OVERLAPPEDWINDOW, 0, 0, 300, 200, NULL, NULL, hi, NULL);
    PRUEFE(top != NULL);
    PRUEFE(SetWindowSubclass(top, sub, 1, 'x'));
    PRUEFE(SetWindowSubclass(top, sub, 2, 'y'));
    nspur = 0;
    LRESULT r = SendMessageA(top, WM_USER + 1, 0, 0);
    spur[nspur] = 0;
    PRUEFE(r == 103);
    PRUEFE(strcmp(spur, "yxB") == 0);
    DWORD_PTR ref = 0;
    PRUEFE(GetWindowSubclass(top, sub, 2, &ref) && ref == 'y');
    PRUEFE(!GetWindowSubclass(top, sub, 3, &ref));
    PRUEFE(RemoveWindowSubclass(top, sub, 2));
    PRUEFE(!RemoveWindowSubclass(top, sub, 2));
    nspur = 0;
    r = SendMessageA(top, WM_USER + 1, 0, 0);
    spur[nspur] = 0;
    PRUEFE(r == 101 && strcmp(spur, "xB") == 0);
    PRUEFE(RemoveWindowSubclass(top, sub, 1));
    PRUEFE((WNDPROC)GetWindowLongPtrA(top, GWLP_WNDPROC) == basis);
    printf("unterklassen=ok\n");

    /* Fokus: SetFocus auf das schon fokussierte Fenster schickt nichts */
    HWND kind = CreateWindowExA(0, "NppFokus", "", WS_CHILD | WS_VISIBLE, 10, 10, 50, 50, top, (HMENU)7, hi, NULL);
    HWND kind2 = CreateWindowExA(0, "NppFokus", "", WS_CHILD | WS_VISIBLE, 70, 10, 50, 50, top, (HMENU)8, hi, NULL);
    SetFocus(kind);
    int s0 = setfocus_n;
    SetFocus(kind);
    PRUEFE(setfocus_n == s0 && killfocus_n == 0);
    SetFocus(kind2);
    PRUEFE(setfocus_n == s0 + 1 && killfocus_n == 1);
    printf("fokus=ok\n");

    /* GetAncestor, ChildWindowFromPointEx, DeferWindowPos, LockWindowUpdate */
    PRUEFE(GetAncestor(kind, GA_PARENT) == top);
    PRUEFE(GetAncestor(kind, GA_ROOT) == top);
    PRUEFE(GetAncestor(top, GA_PARENT) == GetDesktopWindow());
    /* Der Schreibtisch ist ein gültiges Fenster; OneNote prüft ihn, bevor es darüber eine Frage öffnet */
    HWND tisch = GetDesktopWindow();
    RECT ganz, innen;
    WCHAR art[16];
    PRUEFE(IsWindow(tisch) && IsWindowVisible(tisch) && IsWindowEnabled(tisch) && !GetParent(tisch));
    PRUEFE(GetWindowRect(tisch, &ganz) && ganz.right == GetSystemMetrics(SM_CXSCREEN) && ganz.bottom == GetSystemMetrics(SM_CYSCREEN));
    PRUEFE(GetClientRect(tisch, &innen) && innen.right == ganz.right && innen.bottom == ganz.bottom);
    PRUEFE(GetClassNameW(tisch, art, 16) == 6 && !lstrcmpW(art, L"#32769"));
    PRUEFE(GetWindowLongW(tisch, GWL_STYLE) & WS_VISIBLE);
    POINT p = {20, 20};
    PRUEFE(ChildWindowFromPointEx(top, p, CWP_ALL) == kind);
    ShowWindow(kind, SW_HIDE);
    PRUEFE(ChildWindowFromPointEx(top, p, CWP_SKIPINVISIBLE) == top);
    ShowWindow(kind, SW_SHOW);
    HDWP d = BeginDeferWindowPos(2);
    PRUEFE(d != NULL);
    d = DeferWindowPos(d, kind, NULL, 5, 6, 40, 30, SWP_NOZORDER);
    d = DeferWindowPos(d, kind2, NULL, 100, 6, 20, 20, SWP_NOZORDER);
    PRUEFE(d != NULL && EndDeferWindowPos(d));
    RECT rc;
    GetWindowRect(kind, &rc);
    MapWindowPoints(NULL, top, (POINT *)&rc, 2);
    PRUEFE(rc.left == 5 && rc.top == 6 && rc.right - rc.left == 40 && rc.bottom - rc.top == 30);
    PRUEFE(!EndDeferWindowPos(d)); /* schon verbraucht */
    PRUEFE(LockWindowUpdate(top));
    PRUEFE(!LockWindowUpdate(kind)); /* nur eines gleichzeitig */
    PRUEFE(LockWindowUpdate(NULL));
    printf("fenster=ok\n");

    /* Zwischenablage-Listener */
    HWND cw = CreateWindowExA(0, "NppClip", "", 0, 0, 0, 10, 10, HWND_MESSAGE, NULL, hi, NULL);
    PRUEFE(AddClipboardFormatListener(cw));
    if (OpenClipboard(cw)) {
        EmptyClipboard();
        HGLOBAL g = GlobalAlloc(GMEM_MOVEABLE, 6);
        memcpy(GlobalLock(g), "hallo", 6);
        GlobalUnlock(g);
        SetClipboardData(CF_TEXT, g);
        CloseClipboard();
    }
    MSG m;
    while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE)) DispatchMessageA(&m);
    PRUEFE(clip_updates == 1);
    PRUEFE(RemoveClipboardFormatListener(cw));
    PRUEFE(!RemoveClipboardFormatListener(cw));
    printf("zwischenablage=ok\n");

    /* RegisterDragDrop hält eine Referenz */
    Ziel z = {&zvt, 1};
    PRUEFE(RegisterDragDrop(top, (IDropTarget *)&z) == E_OUTOFMEMORY); /* ohne OleInitialize */
    OleInitialize(NULL);
    PRUEFE(RegisterDragDrop(top, (IDropTarget *)&z) == S_OK && z.ref == 2);
    PRUEFE(RegisterDragDrop(top, (IDropTarget *)&z) == DRAGDROP_E_ALREADYREGISTERED);
    PRUEFE(RevokeDragDrop(top) == S_OK && z.ref == 1);
    PRUEFE(RevokeDragDrop(top) == DRAGDROP_E_NOTREGISTERED);
    printf("ziehen=ok\n");

    /* HMAC-SHA256 (RFC 4231, Testfall 2) */
    BCRYPT_ALG_HANDLE alg;
    BCRYPT_HASH_HANDLE hh;
    BYTE mac[32];
    char txt[65];
    PRUEFE(BCryptOpenAlgorithmProvider(&alg, BCRYPT_SHA256_ALGORITHM, NULL, BCRYPT_ALG_HANDLE_HMAC_FLAG) == 0);
    PRUEFE(BCryptCreateHash(alg, &hh, NULL, 0, (PUCHAR)"Jefe", 4, 0) == 0);
    PRUEFE(BCryptHashData(hh, (PUCHAR)"what do ya want ", 16, 0) == 0);
    PRUEFE(BCryptHashData(hh, (PUCHAR)"for nothing?", 12, 0) == 0);
    PRUEFE(BCryptFinishHash(hh, mac, 32, 0) == 0);
    hex(mac, 32, txt);
    PRUEFE(strcmp(txt, "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843") == 0);
    BCryptDestroyHash(hh);
    BCryptCloseAlgorithmProvider(alg, 0);
    printf("hmac=ok\n");

    /* CreateBitmap (1 und 32 Bit) und Textmessung */
    HDC sdc = GetDC(NULL);
    HDC mdc = CreateCompatibleDC(sdc);
    WORD mono[2] = {0x0080, 0x0000}; /* Zeile 0: Pixel 0 weiß; WORD-Zeilen */
    HBITMAP b1 = CreateBitmap(2, 2, 1, 1, mono);
    PRUEFE(b1 != NULL);
    HGDIOBJ alt = SelectObject(mdc, b1);
    PRUEFE(GetPixel(mdc, 0, 0) == RGB(255, 255, 255) && GetPixel(mdc, 1, 0) == 0 && GetPixel(mdc, 0, 1) == 0);
    DWORD farben[2] = {0x00112233, 0x00445566};
    HBITMAP b32 = CreateBitmap(2, 1, 1, 32, farben);
    SelectObject(mdc, b32);
    PRUEFE(GetPixel(mdc, 0, 0) == RGB(0x11, 0x22, 0x33) && GetPixel(mdc, 1, 0) == RGB(0x44, 0x55, 0x66));
    PRUEFE(CreateBitmap(2, 2, 1, 8, NULL) == NULL);
    SelectObject(mdc, alt);
    DeleteObject(b1);
    DeleteObject(b32);
    int fit = -1, dx[5];
    SIZE sz, sz2;
    PRUEFE(GetTextExtentExPointW(sdc, L"Hallo", 5, 100000, &fit, dx, &sz));
    GetTextExtentPoint32W(sdc, L"Hal", 3, &sz2);
    PRUEFE(fit == 5 && dx[2] == sz2.cx && dx[4] == sz.cx && dx[0] > 0 && dx[0] < dx[4]);
    PRUEFE(GetTextExtentExPointW(sdc, L"Hallo", 5, dx[1], &fit, NULL, NULL) && fit == 2);
    RECT tr = {0, 0, 1000, 100};
    DRAWTEXTPARAMS dp = {sizeof dp, 0, 7, 3, 0};
    PRUEFE(DrawTextExW(sdc, L"Hallo", -1, &tr, DT_CALCRECT | DT_SINGLELINE, &dp) > 0);
    PRUEFE(dp.uiLengthDrawn == 5 && tr.left == 0 && tr.right == sz.cx + 10);
    DeleteDC(mdc);
    ReleaseDC(NULL, sdc);
    printf("gdi=ok\n");

    /* Gebietsschema-Namen */
    WCHAR wb[128];
    PRUEFE(LocaleNameToLCID(L"de-DE", 0) == 0x0407);
    PRUEFE(LCIDToLocaleName(0x0409, wb, 128, 0) > 0 && lstrcmpW(wb, L"en-US") == 0);
    PRUEFE(CompareStringEx(L"en-US", NORM_IGNORECASE, L"abc", -1, L"ABC", -1, NULL, NULL, 0) == CSTR_EQUAL);
    PRUEFE(LCMapStringEx(L"en-US", LCMAP_UPPERCASE, L"abc", -1, wb, 128, NULL, NULL, 0) == 4 && lstrcmpW(wb, L"ABC") == 0);
    WORD typ[3];
    PRUEFE(GetStringTypeW(CT_CTYPE1, L"a1 ", 3, typ));
    PRUEFE((typ[0] & C1_LOWER) && (typ[1] & C1_DIGIT) && (typ[2] & C1_SPACE));
    SYSTEMTIME st = {2026, 12, 6, 19, 13, 5, 9, 0};
    PRUEFE(GetTimeFormatEx(L"de-DE", 0, &st, L"HH':'mm':'ss", wb, 128) > 0 && lstrcmpW(wb, L"13:05:09") == 0);
    printf("gebietsschema=ok\n");

    /* Datei-Infos */
    char tmp[MAX_PATH], fa[MAX_PATH], fb[MAX_PATH];
    GetTempPathA(MAX_PATH, tmp);
    sprintf(fa, "%snpp_a.txt", tmp);
    sprintf(fb, "%snpp_b.txt", tmp);
    HANDLE f = CreateFileA(fa, GENERIC_READ | GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    DWORD n;
    WriteFile(f, "12345", 5, &n, NULL);
    FILE_STANDARD_INFO si;
    PRUEFE(GetFileInformationByHandleEx(f, FileStandardInfo, &si, sizeof si) && si.EndOfFile.QuadPart == 5 && !si.Directory);
    CloseHandle(f);
    WIN32_FILE_ATTRIBUTE_DATA ad;
    PRUEFE(GetFileAttributesExA(fa, GetFileExInfoStandard, &ad) && ad.nFileSizeLow == 5);
    PRUEFE(CopyFileExA(fa, fb, NULL, NULL, NULL, 0));
    PRUEFE(GetFileAttributesExA(fb, GetFileExInfoStandard, &ad) && ad.nFileSizeLow == 5);
    WIN32_FIND_DATAA fd;
    char muster[MAX_PATH];
    sprintf(muster, "%snpp_?.txt", tmp);
    HANDLE fh = FindFirstFileExA(muster, FindExInfoBasic, &fd, FindExSearchNameMatch, NULL, 0);
    PRUEFE(fh != INVALID_HANDLE_VALUE);
    FindClose(fh);
    DeleteFileA(fa);
    DeleteFileA(fb);
    WCHAR img[MAX_PATH];
    DWORD il = MAX_PATH;
    PRUEFE(QueryFullProcessImageNameW(GetCurrentProcess(), 0, img, &il) && il > 4 && lstrcmpiW(img + il - 4, L".exe") == 0);
    printf("dateien=ok\n");

    /* InitOnce, Encode/DecodePointer */
    INIT_ONCE io = INIT_ONCE_STATIC_INIT;
    PVOID ctx = NULL;
    PRUEFE(InitOnceExecuteOnce(&io, once_fn, NULL, &ctx) && ctx == (PVOID)0x1230);
    ctx = NULL;
    PRUEFE(InitOnceExecuteOnce(&io, once_fn, NULL, &ctx) && ctx == (PVOID)0x1230 && once_runs == 1);
    PVOID e = EncodePointer((PVOID)main);
    PRUEFE(e != (PVOID)main && DecodePointer(e) == (PVOID)main);
    printf("kernel=ok\n");

    /* shlwapi */
    PRUEFE(PathMatchSpecW(L"datei.txt", L"*.txt") && !PathMatchSpecW(L"datei.txt", L"*.ini"));
    PRUEFE(PathCanonicalizeW(wb, L"C:\\a\\b\\..\\c\\.\\d") && lstrcmpW(wb, L"C:\\a\\c\\d") == 0);
    WORD hue, lum, sat;
    ColorRGBToHLS(RGB(255, 0, 0), &hue, &lum, &sat);
    PRUEFE(hue == 0 && lum == 120 && sat == 240);
    PRUEFE(ColorHLSToRGB(0, 120, 240) == RGB(255, 0, 0));
    printf("shlwapi=ok\n");

    /* Registerkarten, Statusleiste, Quickinfos, Menüeinträge, GetUpdateRgn */
    wc.lpfnWndProc = eltern; wc.lpszClassName = "NppEltern";
    RegisterClassA(&wc);
    HWND el = CreateWindowExA(0, "NppEltern", "el", WS_OVERLAPPEDWINDOW, 0, 0, 400, 300, NULL, NULL, hi, NULL);
    HWND tab = CreateWindowExW(0, WC_TABCONTROLW, L"", WS_CHILD | WS_VISIBLE | TCS_OWNERDRAWFIXED, 0, 0, 300, 200, el, (HMENU)5, hi, NULL);
    PRUEFE(tab != NULL);
    TCITEMW ti = {0};
    ti.mask = TCIF_TEXT | TCIF_PARAM;
    ti.pszText = L"eins"; ti.lParam = 0x77;
    PRUEFE(SendMessageW(tab, TCM_INSERTITEMW, 0, (LPARAM)&ti) == 0);
    ti.pszText = L"zwei"; ti.lParam = 0x78;
    PRUEFE(SendMessageW(tab, TCM_INSERTITEMW, 1, (LPARAM)&ti) == 1);
    PRUEFE(SendMessageW(tab, TCM_GETITEMCOUNT, 0, 0) == 2 && SendMessageW(tab, TCM_GETCURSEL, 0, 0) == 0);
    WCHAR tb[16];
    TCITEMW q = {0};
    q.mask = TCIF_TEXT | TCIF_PARAM; q.pszText = tb; q.cchTextMax = 16;
    PRUEFE(SendMessageW(tab, TCM_GETITEMW, 1, (LPARAM)&q) && lstrcmpW(tb, L"zwei") == 0 && q.lParam == 0x78);
    RECT r1;
    PRUEFE(SendMessageW(tab, TCM_GETITEMRECT, 1, (LPARAM)&r1) && r1.right > r1.left && r1.bottom > 0);
    TCHITTESTINFO ht = {{(r1.left + r1.right) / 2, (r1.top + r1.bottom) / 2}, 0};
    PRUEFE(SendMessageW(tab, TCM_HITTEST, 0, (LPARAM)&ht) == 1 && ht.flags == TCHT_ONITEM);
    PRUEFE(SendMessageW(tab, TCM_SETCURSEL, 1, 0) == 0 && tcn_change == 0); /* ohne Benachrichtigung */
    SendMessageW(tab, WM_LBUTTONDOWN, MK_LBUTTON, MAKELPARAM(2, r1.bottom / 2)); /* Klick auf Karte 0 */
    PRUEFE(tcn_changing == 1 && tcn_change == 1 && SendMessageW(tab, TCM_GETCURSEL, 0, 0) == 0);
    RECT ar = {0, 0, 300, 200};
    SendMessageW(tab, TCM_ADJUSTRECT, FALSE, (LPARAM)&ar);
    PRUEFE(ar.top >= r1.bottom && ar.bottom < 200);
    SendMessageW(tab, TCM_ADJUSTRECT, TRUE, (LPARAM)&ar);
    PRUEFE(ar.left == 0 && ar.top == 0 && ar.right == 300 && ar.bottom == 200);
    UpdateWindow(tab);
    PRUEFE(tab_drawn == 1);
    PRUEFE(SendMessageW(tab, TCM_DELETEITEM, 0, 0) && SendMessageW(tab, TCM_GETITEMCOUNT, 0, 0) == 1);

    HWND sb = CreateWindowExW(0, STATUSCLASSNAMEW, L"", WS_CHILD | WS_VISIBLE | SBARS_SIZEGRIP, 0, 0, 0, 0, el, (HMENU)6, hi, NULL);
    PRUEFE(sb != NULL);
    RECT er, sr;
    GetClientRect(el, &er);
    GetWindowRect(sb, &sr);
    MapWindowPoints(NULL, el, (POINT *)&sr, 2);
    PRUEFE(sr.bottom == er.bottom && sr.right - sr.left == er.right && sr.bottom - sr.top > 10);
    int kanten[3] = {100, 200, -1};
    PRUEFE(SendMessageW(sb, SB_SETPARTS, 3, (LPARAM)kanten));
    PRUEFE(SendMessageW(sb, SB_SETTEXTW, 1, (LPARAM)L"Zeile 1"));
    PRUEFE(SendMessageW(sb, SB_GETTEXTLENGTHW, 1, 0) == 7);
    PRUEFE(SendMessageW(sb, SB_GETTEXTW, 1, (LPARAM)tb) == 7 && lstrcmpW(tb, L"Zeile 1") == 0);
    PRUEFE(SendMessageW(sb, SB_GETPARTS, 0, 0) == 3);
    PRUEFE(SendMessageW(sb, SB_SETTEXTW, 2 | SBT_OWNERDRAW, 0x99));
    UpdateWindow(sb);
    PRUEFE(sb_drawn == 1);

    HWND tt = CreateWindowExW(0, TOOLTIPS_CLASSW, NULL, WS_POPUP | TTS_ALWAYSTIP, 0, 0, 0, 0, el, NULL, hi, NULL);
    PRUEFE(tt != NULL);
    TTTOOLINFOW tool = {0};
    tool.cbSize = sizeof tool; tool.uFlags = TTF_SUBCLASS; tool.hwnd = el; tool.uId = 3;
    tool.rect.right = 50; tool.rect.bottom = 50; tool.lpszText = L"Hilfe";
    PRUEFE(SendMessageW(tt, TTM_ADDTOOLW, 0, (LPARAM)&tool));
    PRUEFE(SendMessageW(tt, TTM_GETTOOLCOUNT, 0, 0) == 1);
    WCHAR tip[80] = {0};
    TTTOOLINFOW g2 = {0};
    g2.cbSize = sizeof g2; g2.hwnd = el; g2.uId = 3; g2.lpszText = tip;
    PRUEFE(SendMessageW(tt, TTM_GETTOOLINFOW, 0, (LPARAM)&g2) && lstrcmpW(tip, L"Hilfe") == 0 && g2.rect.right == 50);
    SendMessageW(tt, TTM_DELTOOLW, 0, (LPARAM)&g2);
    PRUEFE(SendMessageW(tt, TTM_GETTOOLCOUNT, 0, 0) == 0);

    HMENU mn = CreatePopupMenu();
    MENUITEMINFOW mi = {0};
    mi.cbSize = sizeof mi; mi.fMask = MIIM_ID | MIIM_STRING | MIIM_DATA | MIIM_STATE;
    mi.wID = 40; mi.dwTypeData = L"Öffnen"; mi.dwItemData = 0xABC; mi.fState = MFS_CHECKED;
    PRUEFE(InsertMenuItemW(mn, 0, TRUE, &mi));
    MENUITEMINFOW mo = {0};
    WCHAR mt[32];
    mo.cbSize = sizeof mo; mo.fMask = MIIM_ID | MIIM_STRING | MIIM_DATA | MIIM_STATE; mo.dwTypeData = mt; mo.cch = 32;
    PRUEFE(GetMenuItemInfoW(mn, 40, FALSE, &mo) && mo.wID == 40 && mo.dwItemData == 0xABC && (mo.fState & MFS_CHECKED) && lstrcmpW(mt, L"Öffnen") == 0 && mo.cch == 6);
    mi.fMask = MIIM_STRING; mi.dwTypeData = L"Zu";
    PRUEFE(SetMenuItemInfoW(mn, 0, TRUE, &mi));
    PRUEFE(GetMenuStringW(mn, 40, mt, 32, MF_BYCOMMAND) == 2);
    PRUEFE(SetMenuItemBitmaps(mn, 40, MF_BYCOMMAND, NULL, NULL));
    DestroyMenu(mn);

    HRGN rg = CreateRectRgn(0, 0, 0, 0);
    InvalidateRect(el, NULL, FALSE);
    PRUEFE(GetUpdateRgn(el, rg, FALSE) == SIMPLEREGION);
    ValidateRect(el, NULL);
    PRUEFE(GetUpdateRgn(el, rg, FALSE) == NULLREGION);
    DeleteObject(rg);
    DestroyWindow(el);
    printf("steuerelemente=ok\n");

    /* Werkzeugleiste in einem Rebar, ImageList_GetImageInfo */
    WNDCLASSW wc2 = {0};
    wc2.lpfnWndProc = eltern2; wc2.hInstance = hi; wc2.lpszClassName = L"NppEltern2";
    RegisterClassW(&wc2);
    HWND e2 = CreateWindowExW(0, L"NppEltern2", L"e2", WS_OVERLAPPEDWINDOW, 0, 0, 500, 300, NULL, NULL, hi, NULL);
    HWND tbw = CreateWindowExW(0, TOOLBARCLASSNAMEW, NULL, WS_CHILD | WS_VISIBLE | TBSTYLE_FLAT | CCS_NORESIZE | CCS_NOPARENTALIGN,
                               0, 0, 200, 22, e2, (HMENU)7, hi, NULL);
    PRUEFE(tbw != NULL);
    SendMessageW(tbw, TB_BUTTONSTRUCTSIZE, sizeof(TBBUTTON), 0);
    HIMAGELIST iml = ImageList_Create(16, 16, ILC_COLOR32, 2, 2);
    static DWORD bits[16 * 32];
    for (int k = 0; k < 16 * 32; k++) bits[k] = 0xFF2040A0;
    HBITMAP bm2 = CreateBitmap(32, 16, 1, 32, bits);
    PRUEFE(ImageList_Add(iml, bm2, NULL) == 0 && ImageList_GetImageCount(iml) == 2);
    IMAGEINFO ii = {0};
    PRUEFE(ImageList_GetImageInfo(iml, 1, &ii) && ii.hbmImage != NULL && ii.rcImage.right - ii.rcImage.left == 16 && ii.rcImage.bottom - ii.rcImage.top == 16);
    PRUEFE(!ImageList_GetImageInfo(iml, 5, &ii));
    SendMessageW(tbw, TB_SETIMAGELIST, 0, (LPARAM)iml);
    TBBUTTON tbb[3] = {
        {0, 100, TBSTATE_ENABLED, BTNS_BUTTON, {0}, 0, 0},
        {0, 0, 0, BTNS_SEP, {0}, 0, 0},
        {1, 101, TBSTATE_ENABLED, BTNS_DROPDOWN, {0}, 0x55, 0},
    };
    PRUEFE(SendMessageW(tbw, TB_ADDBUTTONSW, 3, (LPARAM)tbb));
    PRUEFE(SendMessageW(tbw, TB_BUTTONCOUNT, 0, 0) == 3);
    PRUEFE(SendMessageW(tbw, TB_COMMANDTOINDEX, 101, 0) == 2);
    TBBUTTONINFOW bi = {0};
    bi.cbSize = sizeof bi; bi.dwMask = TBIF_LPARAM | TBIF_STATE;
    PRUEFE(SendMessageW(tbw, TB_GETBUTTONINFOW, 101, (LPARAM)&bi) == 2 && bi.lParam == 0x55 && (bi.fsState & TBSTATE_ENABLED));
    PRUEFE(SendMessageW(tbw, TB_ENABLEBUTTON, 100, FALSE) && !SendMessageW(tbw, TB_ISBUTTONENABLED, 100, 0));
    SendMessageW(tbw, TB_ENABLEBUTTON, 100, TRUE);
    RECT br0, br2;
    PRUEFE(SendMessageW(tbw, TB_GETITEMRECT, 0, (LPARAM)&br0) && SendMessageW(tbw, TB_GETITEMRECT, 2, (LPARAM)&br2));
    PRUEFE(br0.right > br0.left && br2.left >= br0.right);
    LPARAM p0 = MAKELPARAM((br0.left + br0.right) / 2, (br0.top + br0.bottom) / 2);
    SendMessageW(tbw, WM_LBUTTONDOWN, MK_LBUTTON, p0);
    SendMessageW(tbw, WM_LBUTTONUP, 0, p0);
    PRUEFE(tb_cmd == 1);
    SendMessageW(tbw, WM_LBUTTONDOWN, MK_LBUTTON, MAKELPARAM((br2.left + br2.right) / 2, (br2.top + br2.bottom) / 2));
    SendMessageW(tbw, WM_LBUTTONUP, 0, MAKELPARAM((br2.left + br2.right) / 2, (br2.top + br2.bottom) / 2));
    PRUEFE(tb_dropdown == 1);

    HWND rb = CreateWindowExW(0, REBARCLASSNAMEW, NULL, WS_CHILD | WS_VISIBLE | CCS_NODIVIDER, 0, 0, 0, 0, e2, (HMENU)8, hi, NULL);
    PRUEFE(rb != NULL);
    REBARBANDINFOW band = {0};
    band.cbSize = sizeof band;
    band.fMask = RBBIM_CHILD | RBBIM_CHILDSIZE | RBBIM_STYLE | RBBIM_ID;
    band.fStyle = RBBS_NOGRIPPER; band.hwndChild = tbw; band.cxMinChild = 120; band.cyMinChild = 22; band.wID = 9;
    PRUEFE(SendMessageW(rb, RB_INSERTBANDW, (WPARAM)-1, (LPARAM)&band));
    PRUEFE(SendMessageW(rb, RB_GETBANDCOUNT, 0, 0) == 1 && GetParent(tbw) == rb);
    PRUEFE(SendMessageW(rb, RB_IDTOINDEX, 9, 0) == 0 && SendMessageW(rb, RB_GETBARHEIGHT, 0, 0) >= 22);
    printf("werkzeugleiste=ok\n");

    /* WM_PRINT in einen Speicher-DC (Doppelpufferung wie in Notepad++), Z-Reihenfolge der
       Kindfenster, CW_USEDEFAULT bei Kindfenstern */
    HWND tab2 = CreateWindowExW(0, WC_TABCONTROLW, L"", WS_CHILD | WS_VISIBLE, 0, 30, 200, 100, e2, (HMENU)10, hi, NULL);
    HDC wdc = GetDC(tab2);
    HDC pdc = CreateCompatibleDC(wdc);
    HBITMAP mbm = CreateCompatibleBitmap(wdc, 200, 100);
    HGDIOBJ mold = SelectObject(pdc, mbm);
    ReleaseDC(tab2, wdc);
    RECT all = {0, 0, 200, 100};
    HBRUSH probe = CreateSolidBrush(RGB(1, 2, 3));
    FillRect(pdc, &all, probe);
    PRUEFE(GetPixel(pdc, 100, 60) == RGB(1, 2, 3));
    SendMessageW(tab2, WM_PRINT, (WPARAM)pdc, PRF_CLIENT | PRF_ERASEBKGND);
    PRUEFE(GetPixel(pdc, 100, 60) != RGB(1, 2, 3));
    FillRect(pdc, &all, probe);
    ShowWindow(tab2, SW_HIDE);
    SendMessageW(tab2, WM_PRINT, (WPARAM)pdc, PRF_CLIENT | PRF_CHECKVISIBLE);
    PRUEFE(GetPixel(pdc, 100, 60) == RGB(1, 2, 3));
    SelectObject(pdc, mold);
    DeleteObject(mbm);
    DeleteDC(pdc);
    DeleteObject(probe);

    HWND za = CreateWindowExW(0, L"STATIC", L"a", WS_CHILD | WS_VISIBLE, 300, 150, 50, 50, e2, (HMENU)11, hi, NULL);
    HWND zb = CreateWindowExW(0, L"STATIC", L"b", WS_CHILD | WS_VISIBLE, 300, 150, 50, 50, e2, (HMENU)12, hi, NULL);
    PRUEFE(GetWindow(za, GW_HWNDNEXT) == zb && GetWindow(zb, GW_HWNDPREV) == za); /* neues Kind kommt nach unten */
    POINT zp = {310, 160};
    PRUEFE(ChildWindowFromPoint(e2, zp) == za);
    PRUEFE(SetWindowPos(za, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE));
    PRUEFE(GetWindow(zb, GW_HWNDNEXT) == za && ChildWindowFromPoint(e2, zp) == zb);
    PRUEFE(BringWindowToTop(za) && GetWindow(e2, GW_CHILD) == za);
    HWND zc = CreateWindowExW(0, L"STATIC", L"", WS_CHILD, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, e2, NULL, hi, NULL);
    RECT zr;
    GetClientRect(zc, &zr);
    PRUEFE(zr.right <= 1 && zr.bottom <= 1);
    DestroyWindow(e2);
    ImageList_Destroy(iml);
    DeleteObject(bm2);
    printf("zeichnen=ok\n");

    /* Suchen-Dialog von Notepad++: Schieberegler (Transparenz), GetComboBoxInfo, GdiAlphaBlend */
    {
        WNDCLASSW rk = {0};
        rk.lpfnWndProc = regler_eltern;
        rk.hInstance = hi;
        rk.lpszClassName = L"ReglerEltern";
        PRUEFE(RegisterClassW(&rk));
        HWND re = CreateWindowExW(0, L"ReglerEltern", L"r", WS_OVERLAPPEDWINDOW, 0, 0, 400, 300, NULL, NULL, hi, NULL);
        HWND tb = CreateWindowExW(0, TRACKBAR_CLASSW, L"", WS_CHILD | WS_VISIBLE | TBS_AUTOTICKS, 50, 10, 200, 30, re, (HMENU)20, hi, NULL);
        PRUEFE(tb != NULL);
        PRUEFE(SendMessageW(tb, TBM_GETRANGEMIN, 0, 0) == 0 && SendMessageW(tb, TBM_GETRANGEMAX, 0, 0) == 100);
        SendMessageW(tb, TBM_SETRANGE, FALSE, MAKELPARAM(20, 200));
        SendMessageW(tb, TBM_SETPOS, TRUE, 500);
        PRUEFE(SendMessageW(tb, TBM_GETPOS, 0, 0) == 200); /* auf den Bereich begrenzt */
        SendMessageW(tb, TBM_SETPOS, TRUE, 150);
        PRUEFE(SendMessageW(tb, TBM_GETPAGESIZE, 0, 0) == 36 && SendMessageW(tb, TBM_GETLINESIZE, 0, 0) == 1);
        SendMessageW(tb, TBM_SETTICFREQ, 60, 0);
        PRUEFE(SendMessageW(tb, TBM_GETNUMTICS, 0, 0) == 4); /* 20, 80, 140, 200 */
        PRUEFE(SendMessageW(tb, TBM_GETTIC, 1, 0) == 140);
        DWORD *tics = (DWORD *)SendMessageW(tb, TBM_GETPTICS, 0, 0);
        PRUEFE(tics && tics[0] == 80 && tics[1] == 140);
        PRUEFE(SendMessageW(tb, TBM_SETTIC, 0, 500) == FALSE);
        RECT thr, chr;
        SendMessageW(tb, TBM_GETTHUMBRECT, 0, (LPARAM)&thr);
        SendMessageW(tb, TBM_GETCHANNELRECT, 0, (LPARAM)&chr);
        PRUEFE(thr.right > thr.left && chr.right - chr.left > 150 && thr.left > chr.left && thr.right < chr.right);
        /* Tastatur: Pfeil rechts = TB_LINEDOWN, Ende = TB_BOTTOM, Loslassen = TB_ENDTRACK */
        SendMessageW(tb, WM_KEYDOWN, VK_RIGHT, 0);
        PRUEFE(SendMessageW(tb, TBM_GETPOS, 0, 0) == 151);
        SendMessageW(tb, WM_KEYDOWN, VK_END, 0);
        SendMessageW(tb, WM_KEYUP, VK_END, 0);
        PRUEFE(SendMessageW(tb, TBM_GETPOS, 0, 0) == 200);
        PRUEFE(nhs == 3 && hs_code[0] == TB_LINEDOWN && hs_code[1] == TB_BOTTOM && hs_code[2] == TB_ENDTRACK);
        /* Maus: Daumen ziehen meldet TB_THUMBTRACK mit Position, dann TB_THUMBPOSITION */
        SendMessageW(tb, TBM_SETPOS, TRUE, 20);
        SendMessageW(tb, TBM_GETTHUMBRECT, 0, (LPARAM)&thr);
        int my = (thr.top + thr.bottom) / 2, mx = (thr.left + thr.right) / 2;
        nhs = 0;
        SendMessageW(tb, WM_LBUTTONDOWN, MK_LBUTTON, MAKELPARAM(mx, my));
        SendMessageW(tb, WM_MOUSEMOVE, MK_LBUTTON, MAKELPARAM(chr.right, my));
        SendMessageW(tb, WM_LBUTTONUP, 0, MAKELPARAM(chr.right, my));
        PRUEFE(SendMessageW(tb, TBM_GETPOS, 0, 0) == 200);
        PRUEFE(nhs == 3 && hs_code[0] == TB_THUMBTRACK && hs_pos[0] == 200 && hs_code[1] == TB_THUMBPOSITION && hs_pos[1] == 200 && hs_code[2] == TB_ENDTRACK);
        /* Partnerfenster rechts neben den Regler */
        HWND bud = CreateWindowExW(0, L"STATIC", L"%", WS_CHILD | WS_VISIBLE, 0, 0, 20, 10, re, NULL, hi, NULL);
        PRUEFE(SendMessageW(tb, TBM_SETBUDDY, FALSE, (LPARAM)bud) == 0);
        PRUEFE((HWND)SendMessageW(tb, TBM_GETBUDDY, FALSE, 0) == bud);
        RECT br;
        GetWindowRect(bud, &br);
        MapWindowPoints(NULL, re, (POINT *)&br, 2);
        PRUEFE(br.left == 250 && br.top == 20);
        /* Kombinationsfeld mit Textfeld */
        HWND cb = CreateWindowExW(0, L"COMBOBOX", L"", WS_CHILD | WS_VISIBLE | CBS_DROPDOWN, 10, 100, 200, 200, re, (HMENU)21, hi, NULL);
        COMBOBOXINFO ci = {sizeof ci};
        PRUEFE(GetComboBoxInfo(cb, &ci));
        PRUEFE(ci.hwndCombo == cb && ci.hwndItem == GetDlgItem(cb, 1001) && ci.rcButton.right > ci.rcItem.right);
        PRUEFE(!GetComboBoxInfo(tb, &ci));
        /* GdiAlphaBlend: konstante Deckkraft 50 % und vormultipliziertes ARGB */
        HDC adc = CreateCompatibleDC(NULL);
        BITMAPINFO abi = {{sizeof(BITMAPINFOHEADER), 2, 1, 1, 32, BI_RGB}};
        DWORD *apx;
        HBITMAP abm = CreateDIBSection(adc, &abi, DIB_RGB_COLORS, (void **)&apx, NULL, 0);
        SelectObject(adc, abm);
        apx[0] = 0x80800000; /* rot, halb deckend, vormultipliziert */
        apx[1] = 0xFF0000FF; /* blau, deckend */
        HDC bdc = CreateCompatibleDC(NULL);
        HBITMAP bbm = CreateCompatibleBitmap(GetDC(NULL), 4, 1);
        SelectObject(bdc, bbm);
        RECT ar = {0, 0, 4, 1};
        HBRUSH weiss = CreateSolidBrush(RGB(255, 255, 255));
        FillRect(bdc, &ar, weiss);
        BLENDFUNCTION bf = {AC_SRC_OVER, 0, 255, AC_SRC_ALPHA};
        PRUEFE(GdiAlphaBlend(bdc, 0, 0, 2, 1, adc, 0, 0, 2, 1, bf));
        COLORREF p0 = GetPixel(bdc, 0, 0), p1 = GetPixel(bdc, 1, 0);
        PRUEFE(GetRValue(p0) == 255 && GetGValue(p0) >= 126 && GetGValue(p0) <= 128 && p1 == RGB(0, 0, 255));
        BLENDFUNCTION halb = {AC_SRC_OVER, 0, 128, 0};
        PRUEFE(GdiAlphaBlend(bdc, 2, 0, 1, 1, adc, 1, 0, 1, 1, halb));
        COLORREF p2 = GetPixel(bdc, 2, 0);
        PRUEFE(GetBValue(p2) == 255 && GetRValue(p2) >= 126 && GetRValue(p2) <= 128);
        DeleteDC(adc);
        DeleteDC(bdc);
        DeleteObject(abm);
        DeleteObject(bbm);
        DeleteObject(weiss);
        DestroyWindow(re);
    }
    printf("suchdialog=ok\n");

    DestroyWindow(top);
    DestroyWindow(cw);
    printf("fertig\n");
    return fehler;
}
