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

static int once_runs;
static BOOL CALLBACK once_fn(PINIT_ONCE o, PVOID p, PVOID *ctx) {
    (void)o; (void)p;
    once_runs++;
    *ctx = (PVOID)0x1230;
    return TRUE;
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

    DestroyWindow(top);
    DestroyWindow(cw);
    printf("fertig\n");
    return fehler;
}
