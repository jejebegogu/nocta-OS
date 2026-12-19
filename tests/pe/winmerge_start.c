/* Funktionen für den Start von WinMerge (64-Bit-MFC mit eigenen DLLs): Aktivierungskontexte
 * des Programms, Fensterstation/Desktop, MDI (mdiclient, DefFrameProc, DefMDIChildProc),
 * GDI+ (Bitmaps, Füllen, LockBits, PNG über IStream), SHCreateMemStream, GetCharWidth32,
 * win.ini (GetProfileInt/String), GetThreadTimes, GetCompressedFileSize, RtlGenRandom,
 * CoRegisterMessageFilter, LoadTypeLib (Fehlercode). */
#define _WIN32_WINNT 0x0A00
#define COBJMACROS
#include <windows.h>
#include <objbase.h>
#include <oleauto.h>
#include <shlwapi.h>
#include <commctrl.h>
#include <stdio.h>
#include <string.h>

static int fehler = 0;
#define PRUEFE(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s\n", __LINE__, #c); fehler = 1; } } while (0)

/* GDI+-Flachschnittstelle, von Hand deklariert (die mingw-Kopfdateien sind C++) */
typedef struct { UINT32 version; void *debug_cb; BOOL no_thread; BOOL no_codecs; } GpStartupInput;
typedef struct { UINT width, height; INT stride; INT format; void *scan0; UINT_PTR reserved; } GpBitmapData;
typedef struct { INT x, y, w, h; } GpRect;
typedef struct {
    CLSID clsid; GUID format; const WCHAR *codec, *dll, *desc, *ext, *mime;
    DWORD flags, version, sig_count, sig_size; const BYTE *sig, *mask;
} GpCodecInfo;
int WINAPI GdiplusStartup(ULONG_PTR *, const GpStartupInput *, void *);
void WINAPI GdiplusShutdown(ULONG_PTR);
int WINAPI GdipCreateBitmapFromScan0(INT, INT, INT, INT, BYTE *, void **);
int WINAPI GdipGetImageGraphicsContext(void *, void **);
int WINAPI GdipCreateSolidFill(DWORD, void **);
int WINAPI GdipFillRectangleI(void *, void *, INT, INT, INT, INT);
int WINAPI GdipDeleteBrush(void *);
int WINAPI GdipDeleteGraphics(void *);
int WINAPI GdipBitmapLockBits(void *, const GpRect *, UINT, INT, GpBitmapData *);
int WINAPI GdipBitmapUnlockBits(void *, GpBitmapData *);
int WINAPI GdipGetImageEncodersSize(UINT *, UINT *);
int WINAPI GdipGetImageEncoders(UINT, UINT, GpCodecInfo *);
int WINAPI GdipSaveImageToStream(void *, IStream *, const CLSID *, const void *);
int WINAPI GdipCreateBitmapFromStream(IStream *, void **);
int WINAPI GdipGetImageWidth(void *, UINT *);
int WINAPI GdipGetImageHeight(void *, UINT *);
int WINAPI GdipDisposeImage(void *);
#define PF32ARGB 0x26200A

BOOLEAN WINAPI SystemFunction036(PVOID, ULONG);

static int aktivierungen = 0;
static LRESULT CALLBACK kind_proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_MDIACTIVATE && (HWND)l == h) aktivierungen++;
    return DefMDIChildProcW(h, m, w, l);
}
static HWND g_client;
static LRESULT CALLBACK rahmen_proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    return DefFrameProcW(h, g_client, m, w, l);
}

/* WM_WINDOWPOSCHANGING/-CHANGED: Breite auf höchstens 100 begrenzen, WM_SIZE zählen; im Modus
 * „schlucken“ wird WM_WINDOWPOSCHANGED nicht an DefWindowProc weitergegeben (dann kein WM_SIZE) */
static int pos_changing = 0, pos_changed = 0, pos_size = 0, pos_schlucken = 0, pos_breite = 0;
static LRESULT CALLBACK pos_proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_WINDOWPOSCHANGING) {
        WINDOWPOS *p = (WINDOWPOS *)l;
        pos_changing++;
        if (!(p->flags & SWP_NOSIZE) && p->cx > 100) p->cx = 100;
    } else if (m == WM_WINDOWPOSCHANGED) {
        pos_changed++;
        if (pos_schlucken) return 0;
    } else if (m == WM_SIZE) {
        pos_size++;
        pos_breite = LOWORD(l);
    }
    return DefWindowProcW(h, m, w, l);
}

/* Erster Pixel (BGRA) einer GDI+-Bitmap */
static DWORD pixel(void *bmp, int x, int y) {
    GpRect r = {x, y, 1, 1};
    GpBitmapData d;
    if (GdipBitmapLockBits(bmp, &r, 1, PF32ARGB, &d) != 0) return 0xDEAD;
    DWORD v = *(DWORD *)d.scan0;
    GdipBitmapUnlockBits(bmp, &d);
    return v;
}

int main(void) {
    /* Aktivierungskontext des Programms (aus seinem Manifest): über Adresse und Modul gleich */
    struct { HANDLE h; DWORD flags; } info = {0}, info2 = {0};
    PRUEFE(QueryActCtxW(QUERY_ACTCTX_FLAG_ACTCTX_IS_ADDRESS | QUERY_ACTCTX_FLAG_NO_ADDREF, (HANDLE)main, NULL,
                        ActivationContextBasicInformation, &info, sizeof info, NULL));
    PRUEFE(QueryActCtxW(QUERY_ACTCTX_FLAG_ACTCTX_IS_HMODULE | QUERY_ACTCTX_FLAG_NO_ADDREF, GetModuleHandleW(NULL), NULL,
                        ActivationContextBasicInformation, &info2, sizeof info2, NULL));
    PRUEFE(info.h != NULL && info.h == info2.h);
    ULONG_PTR cookie = 0;
    PRUEFE(ActivateActCtx(info.h, &cookie) && cookie != 0);
    HANDLE cur = NULL;
    PRUEFE(GetCurrentActCtx(&cur) && cur == info.h);
    ReleaseActCtx(cur);
    PRUEFE(DeactivateActCtx(0, cookie));
    PRUEFE(!ActivateActCtx((HANDLE)0x12345678, &cookie) && GetLastError() == ERROR_INVALID_PARAMETER);
    printf("aktkontext=ok\n");

    /* Fensterstation und Desktop */
    WCHAR name[64];
    DWORD need = 0;
    HDESK d = GetThreadDesktop(GetCurrentThreadId());
    PRUEFE(d && GetUserObjectInformationW(d, UOI_NAME, name, sizeof name, &need) && wcscmp(name, L"Default") == 0);
    HWINSTA ws = GetProcessWindowStation();
    PRUEFE(ws && GetUserObjectInformationW(ws, UOI_NAME, name, sizeof name, &need) && wcscmp(name, L"WinSta0") == 0);
    HDESK in = OpenInputDesktop(0, FALSE, DESKTOP_READOBJECTS);
    PRUEFE(in && CloseDesktop(in));
    printf("desktop=ok\n");

    /* MDI: Rahmen, Client, zwei Kinder */
    HINSTANCE hi = GetModuleHandleW(NULL);
    WNDCLASSW wc = {0};
    wc.lpfnWndProc = rahmen_proc; wc.hInstance = hi; wc.lpszClassName = L"MdiRahmen";
    PRUEFE(RegisterClassW(&wc));
    wc.lpfnWndProc = kind_proc; wc.lpszClassName = L"MdiKind";
    PRUEFE(RegisterClassW(&wc));
    HWND frame = CreateWindowExW(0, L"MdiRahmen", L"Rahmen", WS_OVERLAPPEDWINDOW, 0, 0, 400, 300, NULL, NULL, hi, NULL);
    CLIENTCREATESTRUCT ccs = {NULL, 100};
    g_client = CreateWindowExW(0, L"MDICLIENT", NULL, WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN, 0, 0, 300, 200, frame, NULL, hi, &ccs);
    PRUEFE(frame && g_client);
    MDICREATESTRUCTW mcs = {L"MdiKind", L"eins", hi, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, 0, 0};
    HWND k1 = (HWND)SendMessageW(g_client, WM_MDICREATE, 0, (LPARAM)&mcs);
    HWND k2 = CreateMDIWindowW(L"MdiKind", L"zwei", 0, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, g_client, hi, 0);
    PRUEFE(k1 && k2 && GetParent(k1) == g_client && GetDlgCtrlID(k1) == 100 && GetDlgCtrlID(k2) == 101);
    PRUEFE(GetWindowLongW(k1, GWL_EXSTYLE) & WS_EX_MDICHILD);
    BOOL maxi = FALSE;
    PRUEFE((HWND)SendMessageW(g_client, WM_MDIGETACTIVE, 0, (LPARAM)&maxi) == k2 && aktivierungen == 2);
    SendMessageW(g_client, WM_MDIACTIVATE, (WPARAM)k1, 0);
    PRUEFE((HWND)SendMessageW(g_client, WM_MDIGETACTIVE, 0, 0) == k1 && aktivierungen == 3);
    SendMessageW(frame, WM_COMMAND, 101, 0); /* Fenstermenü-Befehl: Kind 101 aktivieren */
    PRUEFE((HWND)SendMessageW(g_client, WM_MDIGETACTIVE, 0, 0) == k2);
    MoveWindow(g_client, 0, 0, 250, 120, TRUE);
    RECT r;
    GetClientRect(k1, &r);
    PRUEFE(r.right == 250 && r.bottom == 120);
    /* Kind mit Rahmen und Titel: die Clientfläche deckt den MDI-Client trotzdem ganz ab */
    HWND k3 = CreateMDIWindowW(L"MdiKind", L"drei", WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, g_client, hi, 0);
    GetClientRect(k3, &r);
    PRUEFE(k3 && r.right == 250 && r.bottom == 120);
    SendMessageW(g_client, WM_MDIDESTROY, (WPARAM)k3, 0);
    PRUEFE((HWND)SendMessageW(g_client, WM_MDIGETACTIVE, 0, 0) == k2);
    SendMessageW(g_client, WM_MDIDESTROY, (WPARAM)k2, 0);
    PRUEFE(!IsWindow(k2) && (HWND)SendMessageW(g_client, WM_MDIGETACTIVE, 0, 0) == k1);
    SendMessageW(k1, WM_CLOSE, 0, 0);
    PRUEFE(!IsWindow(k1) && SendMessageW(g_client, WM_MDIGETACTIVE, 0, 0) == 0);
    PRUEFE(TranslateMDISysAccel(g_client, NULL) == FALSE);
    DestroyWindow(frame);
    printf("mdi=ok\n");

    /* SetWindowPos: CHANGING darf ändern, CHANGED → WM_SIZE über DefWindowProc */
    wc.lpfnWndProc = pos_proc; wc.lpszClassName = L"PosTest";
    PRUEFE(RegisterClassW(&wc));
    HWND pf = CreateWindowExW(0, L"MdiRahmen", L"p", WS_OVERLAPPEDWINDOW, 0, 0, 400, 300, NULL, NULL, hi, NULL);
    HWND pw = CreateWindowExW(0, L"PosTest", NULL, WS_CHILD, 0, 0, 50, 50, pf, NULL, hi, NULL);
    pos_changing = pos_changed = pos_size = 0;
    PRUEFE(SetWindowPos(pw, NULL, 5, 6, 300, 40, SWP_NOZORDER));
    GetClientRect(pw, &r);
    PRUEFE(pos_changing == 1 && pos_changed == 1 && pos_size == 1 && pos_breite == 100 && r.right == 100 && r.bottom == 40);
    PRUEFE(SetWindowPos(pw, NULL, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER) && pos_size == 1);
    pos_schlucken = 1;
    PRUEFE(MoveWindow(pw, 0, 0, 80, 20, TRUE) && pos_changed == 3 && pos_size == 1);
    pos_schlucken = 0;
    DestroyWindow(pf);
    printf("fensterlage=ok\n");

    /* Werkzeugleiste als Menüleiste (WinMerge/MFC): Text über Zeiger, TB_GETBUTTON liefert einen
     * Zeiger auf die eigene Kopie, Wiedereinfügen über die A-Fassung behält den Text */
    HWND tbw = CreateWindowExW(0, TOOLBARCLASSNAMEW, NULL, WS_CHILD | TBSTYLE_LIST | TBSTYLE_FLAT, 0, 0, 300, 24,
                               CreateWindowExW(0, L"MdiRahmen", L"t", 0, 0, 0, 10, 10, NULL, NULL, hi, NULL), NULL, hi, NULL);
    SendMessageW(tbw, TB_BUTTONSTRUCTSIZE, sizeof(TBBUTTON), 0);
    WCHAR menutext[16];
    wcscpy(menutext, L" &Datei ");
    TBBUTTON tbb = {I_IMAGENONE, 10000, TBSTATE_ENABLED, BTNS_BUTTON | BTNS_DROPDOWN | BTNS_AUTOSIZE, {0}, 0, (INT_PTR)menutext};
    PRUEFE(SendMessageW(tbw, TB_ADDBUTTONSW, 1, (LPARAM)&tbb));
    wcscpy(menutext, L"weg");
    TBBUTTON back = {0};
    PRUEFE(SendMessageW(tbw, TB_GETBUTTON, 0, (LPARAM)&back) && back.iString > 0xFFFF);
    PRUEFE(SendMessageW(tbw, TB_DELETEBUTTON, 0, 0) && SendMessageW(tbw, TB_INSERTBUTTONA, 0, (LPARAM)&back));
    WCHAR got_text[32] = {0};
    PRUEFE(SendMessageW(tbw, TB_GETBUTTONTEXTW, 10000, (LPARAM)got_text) == 8 && wcscmp(got_text, L" &Datei ") == 0);
    DestroyWindow(GetParent(tbw));
    printf("werkzeugleiste=ok\n");

    /* SHCreateMemStream */
    IStream *st = SHCreateMemStream((const BYTE *)"hallo", 5);
    char buf[16] = {0};
    ULONG got = 0;
    PRUEFE(st && IStream_Read(st, buf, 16, &got) == S_FALSE && got == 5 && memcmp(buf, "hallo", 5) == 0);
    LARGE_INTEGER mv; mv.QuadPart = 1;
    ULARGE_INTEGER np;
    PRUEFE(IStream_Seek(st, mv, STREAM_SEEK_SET, &np) == S_OK && np.QuadPart == 1);
    PRUEFE(IStream_Write(st, "ELLO!", 5, &got) == S_OK && got == 5);
    STATSTG ss;
    PRUEFE(IStream_Stat(st, &ss, STATFLAG_NONAME) == S_OK && ss.cbSize.QuadPart == 6 && ss.type == STGTY_STREAM);
    IStream *st2 = NULL;
    PRUEFE(IStream_QueryInterface(st, &IID_IStream, (void **)&st2) == S_OK && st2 == st);
    IStream_Release(st2);
    IStream_Release(st);
    printf("speicherstrom=ok\n");

    /* GDI+: 4×3-Bitmap füllen, PNG über einen Strom speichern und wieder laden */
    ULONG_PTR tok = 0;
    GpStartupInput gin = {1, NULL, FALSE, FALSE};
    PRUEFE(GdiplusStartup(&tok, &gin, NULL) == 0);
    void *bmp = NULL, *gr = NULL, *br = NULL;
    PRUEFE(GdipCreateBitmapFromScan0(4, 3, 0, PF32ARGB, NULL, &bmp) == 0 && bmp);
    PRUEFE(GdipGetImageGraphicsContext(bmp, &gr) == 0 && GdipCreateSolidFill(0xFF102030, &br) == 0);
    PRUEFE(GdipFillRectangleI(gr, br, 0, 0, 2, 3) == 0);
    GdipDeleteBrush(br);
    GdipDeleteGraphics(gr);
    PRUEFE(pixel(bmp, 0, 0) == 0xFF102030 && pixel(bmp, 1, 2) == 0xFF102030 && (pixel(bmp, 3, 0) >> 24) == 0);
    UINT num = 0, size = 0;
    PRUEFE(GdipGetImageEncodersSize(&num, &size) == 0 && num >= 2);
    GpCodecInfo *enc = (GpCodecInfo *)HeapAlloc(GetProcessHeap(), 0, size);
    PRUEFE(GdipGetImageEncoders(num, size, enc) == 0);
    int png = -1;
    for (UINT i = 0; i < num; i++)
        if (wcscmp(enc[i].mime, L"image/png") == 0) png = (int)i;
    PRUEFE(png >= 0);
    IStream *ps = SHCreateMemStream(NULL, 0);
    PRUEFE(png >= 0 && GdipSaveImageToStream(bmp, ps, &enc[png].clsid, NULL) == 0);
    mv.QuadPart = 0;
    IStream_Seek(ps, mv, STREAM_SEEK_SET, NULL);
    void *bmp2 = NULL;
    UINT w = 0, h = 0;
    PRUEFE(GdipCreateBitmapFromStream(ps, &bmp2) == 0 && GdipGetImageWidth(bmp2, &w) == 0 && GdipGetImageHeight(bmp2, &h) == 0);
    PRUEFE(w == 4 && h == 3 && pixel(bmp2, 1, 1) == 0xFF102030);
    IStream_Release(ps);
    HeapFree(GetProcessHeap(), 0, enc);
    GdipDisposeImage(bmp2);
    GdipDisposeImage(bmp);
    GdiplusShutdown(tok);
    printf("gdiplus=ok\n");

    /* Zeichenbreiten */
    HDC dc = CreateCompatibleDC(NULL);
    INT bw[5] = {0};
    PRUEFE(GetCharWidth32W(dc, 'i', 'm', bw) && bw[0] > 0 && bw[4] > bw[0]);
    INT ba = 0;
    PRUEFE(GetCharWidthA(dc, 'm', 'm', &ba) && ba == bw[4]);
    DeleteDC(dc);
    printf("zeichenbreite=ok\n");

    /* win.ini */
    PRUEFE(GetProfileIntW(L"NoctaTest", L"zahl", 7) == 7);
    PRUEFE(WriteProfileStringW(L"NoctaTest", L"zahl", L"42"));
    PRUEFE(GetProfileIntW(L"NoctaTest", L"zahl", 7) == 42);
    PRUEFE(GetProfileStringW(L"NoctaTest", L"zahl", L"", name, 64) == 2 && wcscmp(name, L"42") == 0);
    PRUEFE(WriteProfileStringW(L"NoctaTest", NULL, NULL));
    PRUEFE(GetProfileIntW(L"NoctaTest", L"zahl", 7) == 7);
    printf("profil=ok\n");

    /* Zeiten, Dateigröße, Zufall, COM */
    FILETIME c, e, k, u;
    PRUEFE(GetThreadTimes(GetCurrentThread(), &c, &e, &k, &u) && (c.dwHighDateTime | c.dwLowDateTime) != 0);
    FILETIME p1;
    GetSystemTimePreciseAsFileTime(&p1);
    PRUEFE(p1.dwHighDateTime > c.dwHighDateTime || (p1.dwHighDateTime == c.dwHighDateTime && p1.dwLowDateTime >= c.dwLowDateTime));
    HANDLE f = CreateFileW(L"C:\\work_wms.txt", GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    DWORD wr, hoch = 1;
    WriteFile(f, "hallo welt", 10, &wr, NULL);
    CloseHandle(f);
    PRUEFE(GetCompressedFileSizeW(L"C:\\work_wms.txt", &hoch) == 10 && hoch == 0);
    PRUEFE(GetCompressedFileSizeW(L"C:\\gibt_es_nicht.txt", NULL) == INVALID_FILE_SIZE && GetLastError() == ERROR_FILE_NOT_FOUND);
    DeleteFileW(L"C:\\work_wms.txt");
    unsigned char z1[32] = {0}, z2[32] = {0};
    PRUEFE(SystemFunction036(z1, 32) && SystemFunction036(z2, 32) && memcmp(z1, z2, 32) != 0);
    PRUEFE(SUCCEEDED(CoInitializeEx(NULL, COINIT_APARTMENTTHREADED)));
    LPMESSAGEFILTER alt = (LPMESSAGEFILTER)1;
    PRUEFE(CoRegisterMessageFilter(NULL, &alt) == S_OK && alt == NULL);
    ITypeLib *tl = NULL;
    PRUEFE(LoadTypeLib(L"C:\\gibt_es_nicht.tlb", &tl) == TYPE_E_CANTLOADLIBRARY && tl == NULL);
    CoUninitialize();
    printf("sonstiges=ok\n");

    /* Dateivergleich in WinMerge: shlwapi-Zeichenketten, PathCompactPath, VARIANT-Datum,
     * Fenster mit 0×0 Clientfläche (MFC CSplitterWnd), CoLockObjectExternal */
    PRUEFE(StrSpnW(L"  \tx", L" \t") == 3 && StrSpnA("abc", "xyz") == 0);
    PRUEFE(StrCSpnW(L"abc;d", L";,") == 3 && StrCSpnIA("abcD", "d") == 3 && StrCSpnA("abc", "") == 3);
    const WCHAR *wsx = L"a\\b\\c";
    PRUEFE(StrPBrkW(wsx, L"\\") == wsx + 1 && StrPBrkA("abc", "xy") == NULL);
    PRUEFE(StrChrW(wsx, L'\\') == wsx + 1 && StrRChrW(wsx, NULL, L'\\') == wsx + 3 && StrChrIA("ABC", 'b') != NULL);
    PRUEFE(StrStrW(L"hallo welt", L"welt") != NULL && StrStrA("hallo", "Hallo") == NULL);
    PRUEFE(StrCmpNW(L"abcd", L"abxx", 2) == 0 && StrCmpW(L"a", L"b") < 0 && StrCmpNICA("ABx", "aby", 2) == 0);
    PRUEFE(StrIsIntlEqualW(FALSE, L"ABC", L"abd", 2) && !StrIsIntlEqualW(TRUE, L"ABC", L"abc", 2));
    int iv = 0;
    PRUEFE(StrToIntExW(L"  0x1F", STIF_SUPPORT_HEX, &iv) && iv == 31 && StrToIntW(L"-42abc") == -42 && !StrToIntExA("x", 0, &iv));
    WCHAR tb[32];
    wcscpy(tb, L"  mitte  ");
    PRUEFE(StrTrimW(tb, L" ") && wcscmp(tb, L"mitte") == 0);
    wcscpy(tb, L"ab");
    PRUEFE(StrCatBuffW(tb, L"cdefgh", 5) == tb && wcscmp(tb, L"abcd") == 0);
    WCHAR *dupl = StrDupW(L"kopie");
    PRUEFE(dupl && wcscmp(dupl, L"kopie") == 0);
    LocalFree(dupl);
    HDC cdc = CreateCompatibleDC(NULL);
    WCHAR lang[MAX_PATH] = L"C:\\Ordner\\Unterordner\\noch einer\\datei.txt";
    WCHAR kurz[MAX_PATH] = L"C:\\a.txt";
    PRUEFE(PathCompactPathW(cdc, kurz, 500) && wcscmp(kurz, L"C:\\a.txt") == 0);
    PRUEFE(PathCompactPathW(cdc, lang, 120) && wcsstr(lang, L"...") && wcsstr(lang, L"datei.txt"));
    DeleteDC(cdc);
    SYSTEMTIME st0 = {2026, 12, 0, 19, 18, 30, 15, 999}, st1 = {0};
    double vt = 0;
    PRUEFE(SystemTimeToVariantTime(&st0, &vt) && vt > 46375.77 && vt < 46375.78);
    PRUEFE(VariantTimeToSystemTime(vt, &st1) && st1.wYear == 2026 && st1.wMonth == 12 && st1.wDay == 19 &&
           st1.wHour == 18 && st1.wMinute == 30 && st1.wSecond == 15 && st1.wDayOfWeek == 6);
    PRUEFE(VariantTimeToSystemTime(-1.25, &st1) && st1.wYear == 1899 && st1.wDay == 29 && st1.wHour == 6);
    HWND nullf = CreateWindowExW(0, L"MdiRahmen", L"null", WS_OVERLAPPEDWINDOW, 0, 0, 200, 100, NULL, NULL, hi, NULL);
    HWND nullk = CreateWindowExW(0, L"STATIC", NULL, WS_CHILD, 0, 0, 0, 0, nullf, NULL, hi, NULL);
    RECT nr = {1, 1, 1, 1};
    PRUEFE(nullk && GetClientRect(nullk, &nr) && nr.right == 0 && nr.bottom == 0);
    DestroyWindow(nullf);
    IStream *lk = SHCreateMemStream(NULL, 0);
    PRUEFE(CoLockObjectExternal((IUnknown *)lk, TRUE, TRUE) == S_OK && IStream_AddRef(lk) == 3);
    PRUEFE(CoLockObjectExternal((IUnknown *)lk, FALSE, TRUE) == S_OK && IStream_Release(lk) == 1);
    IStream_Release(lk);
    printf("vergleich=ok\n");

    printf(fehler ? "FEHLGESCHLAGEN\n" : "fertig\n");
    return fehler;
}
