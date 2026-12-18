/* Grundlagen, die Delphi-VCL-Programme (Inno Setup) brauchen: Fensterliste und -eigenschaften,
 * Rechtecke, Zeitumrechnung, Versionsressource, Sicherheitsbeschreibungen, DIB-Sections mit
 * Farbtabelle, Schriftaufzählung. Fenster werden nie angezeigt (kein Compositor nötig). */
#include <windows.h>
#include <stdio.h>

#define CHECK(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s (LastError=%lu)\n", __LINE__, #c, GetLastError()); return 1; } } while (0)

static int enum_count;
static BOOL CALLBACK count_proc(HWND h, LPARAM lp) { (void)h; enum_count++; return enum_count < (int)lp; }
static int font_count;
static BOOL CALLBACK font_proc(const LOGFONTW *lf, const TEXTMETRICW *tm, DWORD type, LPARAM lp) {
    (void)lp;
    if (type == TRUETYPE_FONTTYPE && tm->tmHeight > 0 && lf->lfFaceName[0]) font_count++;
    return TRUE;
}

int main(void) {
    /* Rechtecke */
    RECT a, b, c;
    SetRect(&a, 0, 0, 10, 10);
    SetRect(&b, 5, 5, 20, 20);
    CHECK(IntersectRect(&c, &a, &b) && c.left == 5 && c.right == 10);
    CHECK(UnionRect(&c, &a, &b) && c.left == 0 && c.bottom == 20);
    OffsetRect(&c, 3, -1);
    InflateRect(&c, 1, 1);
    CHECK(c.left == 2 && c.top == -2 && c.right == 24 && c.bottom == 20);
    POINT pt = {9, 9};
    CHECK(PtInRect(&a, pt));
    pt.x = 10;
    CHECK(!PtInRect(&a, pt));
    SetRectEmpty(&c);
    CHECK(IsRectEmpty(&c));
    printf("rechtecke=ok\n");

    /* Fensterliste, Eigenschaften */
    WNDCLASSW wc = {0};
    wc.lpfnWndProc = DefWindowProcW;
    wc.lpszClassName = L"NoctaW";
    CHECK(RegisterClassW(&wc));
    WNDCLASSA wca = {0};
    wca.lpfnWndProc = DefWindowProcA;
    wca.lpszClassName = "NoctaA";
    CHECK(RegisterClassA(&wca));
    HWND top = CreateWindowExW(0, L"NoctaW", L"Oben", WS_OVERLAPPEDWINDOW, 0, 0, 200, 100, NULL, NULL, NULL, NULL);
    HWND k1 = CreateWindowExW(0, L"NoctaW", L"K1", WS_CHILD, 0, 0, 10, 10, top, (HMENU)1, NULL, NULL);
    HWND k2 = CreateWindowExW(0, L"NoctaW", L"K2", WS_CHILD, 20, 0, 10, 10, top, (HMENU)2, NULL, NULL);
    HWND k11 = CreateWindowExA(0, "NoctaA", "K11", WS_CHILD, 0, 0, 5, 5, k1, (HMENU)3, NULL, NULL);
    CHECK(top && k1 && k2 && k11);
    CHECK(GetWindow(top, GW_CHILD) == k1 && GetWindow(k1, GW_HWNDNEXT) == k2 && GetWindow(k2, GW_HWNDPREV) == k1);
    CHECK(GetWindow(k2, GW_HWNDNEXT) == NULL && GetTopWindow(top) == k1);
    CHECK(IsChild(top, k11) && !IsChild(k2, k11));
    enum_count = 0;
    EnumChildWindows(top, count_proc, 100);
    printf("kinder=%d\n", enum_count);
    enum_count = 0;
    EnumChildWindows(top, count_proc, 2);
    printf("abgebrochen=%d\n", enum_count);
    CHECK(FindWindowW(L"noctaw", L"Oben") == top && FindWindowExW(top, k1, L"NoctaW", NULL) == k2);
    CHECK(FindWindowW(NULL, L"Gibt es nicht") == NULL);
    CHECK(IsWindowUnicode(k1) && !IsWindowUnicode(k11));
    DWORD pid = 0;
    CHECK(GetWindowThreadProcessId(k1, &pid) == GetCurrentThreadId() && pid == GetCurrentProcessId());
    CHECK(SetPropW(k1, L"Wert", (HANDLE)0x1234));
    ATOM at = GlobalFindAtomW(L"Wert");
    CHECK(at && GetPropW(k1, (LPCWSTR)MAKEINTATOM(at)) == (HANDLE)0x1234 && GetPropA(k1, "wert") == (HANDLE)0x1234);
    CHECK(RemovePropW(k1, L"Wert") == (HANDLE)0x1234 && GetPropW(k1, L"Wert") == NULL);
    UINT cf = RegisterClipboardFormatW(L"Nocta Format");
    CHECK(cf >= 0xC000 && cf == RegisterClipboardFormatA("nocta format"));
    WINDOWPLACEMENT wp = {sizeof wp};
    CHECK(GetWindowPlacement(top, &wp) && wp.showCmd == SW_SHOWNORMAL && wp.rcNormalPosition.right - wp.rcNormalPosition.left == 200);
    DestroyWindow(top);
    CHECK(!IsWindow(k11));
    printf("fenster=ok\n");

    /* Zeitumrechnung */
    SYSTEMTIME st = {2024, 2, 0, 29, 12, 34, 56, 789}, st2;
    FILETIME ft, lft, back;
    CHECK(SystemTimeToFileTime(&st, &ft));
    printf("filetime=%llu\n", ((ULONGLONG)ft.dwHighDateTime << 32) | ft.dwLowDateTime);
    CHECK(FileTimeToSystemTime(&ft, &st2) && st2.wDayOfWeek == 4 && st2.wMilliseconds == 789 && st2.wDay == 29);
    CHECK(FileTimeToLocalFileTime(&ft, &lft) && LocalFileTimeToFileTime(&lft, &back));
    CHECK(back.dwLowDateTime == ft.dwLowDateTime && back.dwHighDateTime == ft.dwHighDateTime);
    st.wMonth = 13;
    CHECK(!SystemTimeToFileTime(&st, &ft) && GetLastError() == ERROR_INVALID_PARAMETER);
    WORD dd, dt;
    st.wMonth = 2;
    SystemTimeToFileTime(&st, &ft);
    CHECK(FileTimeToDosDateTime(&ft, &dd, &dt));
    printf("dos=%04x %04x\n", dd, dt);
    printf("zeit=ok\n");

    /* Versionsressource der eigenen EXE */
    WCHAR self[MAX_PATH];
    GetModuleFileNameW(NULL, self, MAX_PATH);
    DWORD hnd, size = GetFileVersionInfoSizeW(self, &hnd);
    CHECK(size > 0);
    char *buf = HeapAlloc(GetProcessHeap(), 0, size);
    CHECK(GetFileVersionInfoW(self, 0, size, buf));
    VS_FIXEDFILEINFO *fi;
    UINT n;
    CHECK(VerQueryValueW(buf, L"\\", (void **)&fi, &n) && n == sizeof *fi && fi->dwSignature == 0xFEEF04BD);
    printf("version=%lu.%lu.%lu\n", HIWORD(fi->dwFileVersionMS), LOWORD(fi->dwFileVersionMS), HIWORD(fi->dwFileVersionLS));
    WCHAR *text;
    CHECK(VerQueryValueW(buf, L"\\StringFileInfo\\040904B0\\ProductName", (void **)&text, &n));
    printf("produkt=%ls (%u)\n", text, n);
    DWORD *tr;
    CHECK(VerQueryValueW(buf, L"\\VarFileInfo\\Translation", (void **)&tr, &n) && n == 4 && *tr == 0x04B00409);
    CHECK(!VerQueryValueW(buf, L"\\StringFileInfo\\040904B0\\Fehlt", (void **)&text, &n));

    /* Sicherheitsbeschreibung und ACL */
    SECURITY_DESCRIPTOR sd;
    CHECK(InitializeSecurityDescriptor(&sd, SECURITY_DESCRIPTOR_REVISION));
    char aclbuf[256];
    PACL acl = (PACL)aclbuf;
    CHECK(InitializeAcl(acl, sizeof aclbuf, ACL_REVISION));
    SID_IDENTIFIER_AUTHORITY world = SECURITY_WORLD_SID_AUTHORITY;
    PSID everyone;
    CHECK(AllocateAndInitializeSid(&world, 1, SECURITY_WORLD_RID, 0, 0, 0, 0, 0, 0, 0, &everyone));
    CHECK(AddAccessAllowedAce(acl, ACL_REVISION, GENERIC_ALL, everyone) && acl->AceCount == 1);
    CHECK(SetSecurityDescriptorDacl(&sd, TRUE, acl, FALSE));
    BOOL present, def;
    PACL got;
    CHECK(GetSecurityDescriptorDacl(&sd, &present, &got, &def) && present && got == acl && !def);
    CHECK(IsValidSecurityDescriptor(&sd));
    SECURITY_ATTRIBUTES sa = {sizeof sa, &sd, FALSE};
    HANDLE m = CreateMutexW(&sa, FALSE, NULL);
    CHECK(m);
    CloseHandle(m);
    FreeSid(everyone);
    WCHAR user[64];
    DWORD ul = 1;
    CHECK(!GetUserNameW(user, &ul) && GetLastError() == ERROR_INSUFFICIENT_BUFFER && ul > 1);
    CHECK(GetUserNameW(user, &ul));
    printf("benutzer=%ls\n", user);
    printf("sicherheit=ok\n");

    /* DIB-Section mit 8 Bit und Farbtabelle */
    struct { BITMAPINFOHEADER h; RGBQUAD c[4]; } bi = {{sizeof(BITMAPINFOHEADER), 4, -2, 1, 8, BI_RGB, 0, 0, 0, 4, 0}, {{0, 0, 0, 0}, {0, 0, 255, 0}, {0, 255, 0, 0}, {255, 0, 0, 0}}};
    BYTE *bits;
    HBITMAP bmp = CreateDIBSection(NULL, (BITMAPINFO *)&bi, DIB_RGB_COLORS, (void **)&bits, NULL, 0);
    CHECK(bmp && bits);
    HDC dc = CreateCompatibleDC(NULL);
    SelectObject(dc, bmp);
    HBRUSH red = CreateSolidBrush(RGB(250, 0, 0));
    RECT r = {1, 0, 3, 1};
    FillRect(dc, &r, red);
    printf("pixel=%d %d %d %d / %d\n", bits[0], bits[1], bits[2], bits[3], bits[4]);
    bits[4] = 2; /* Programm schreibt direkt: grün */
    printf("getpixel=%06lx\n", GetPixel(dc, 0, 1));
    DIBSECTION ds;
    CHECK(GetObjectW(bmp, sizeof ds, &ds) == sizeof ds && ds.dsBm.bmBitsPixel == 8 && ds.dsBm.bmBits == bits && ds.dsBmih.biHeight == -2);
    CHECK(ds.dsBm.bmWidthBytes == 4);
    RGBQUAD tab[4];
    CHECK(GetDIBColorTable(dc, 0, 4, tab) == 4 && tab[3].rgbBlue == 255);
    BITMAP bm;
    HBITMAP ddb = CreateCompatibleBitmap(dc, 2, 2);
    CHECK(GetObjectW(ddb, sizeof bm, &bm) == sizeof bm && bm.bmBits == NULL);
    DeleteDC(dc);
    DeleteObject(bmp);
    DeleteObject(ddb);
    printf("dib=ok\n");

    /* Schriften */
    HDC sdc = GetDC(NULL);
    EnumFontsW(sdc, NULL, (FONTENUMPROCW)font_proc, 0);
    printf("schriften=%d\n", font_count);
    font_count = 0;
    LOGFONTW lf = {0};
    lf.lfCharSet = DEFAULT_CHARSET;
    lstrcpyW(lf.lfFaceName, L"Consolas");
    EnumFontFamiliesExW(sdc, &lf, (FONTENUMPROCW)font_proc, 0, 0);
    printf("consolas=%d\n", font_count);
    ReleaseDC(NULL, sdc);
    printf("fertig\n");
    return 0;
}
