/* Bausteine, die der Inno-Setup-6.4.3-Installer braucht (Teil 3): GDI-Regionen und Clipping,
 * Fensterursprung, ROP2/ROP3, Polygone, Owner-Draw-Listenfelder, RichEdit mit RTF,
 * SHGetKnownFolderPath, GetComputerName, ECDSA P-256 über bcrypt, FormatMessage mit
 * ALLOCATE_BUFFER im Fehlerfall, VirtualFree neben anderem Speicher.
 * Fenster werden nie angezeigt (kein Compositor nötig). */
#include <initguid.h>
#include <windows.h>
#include <knownfolders.h>
#include <shlobj.h>
#include <richedit.h>
#include <bcrypt.h>
#include <stdio.h>
#include <string.h>

#define CHECK(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s (LastError=%lu)\n", __LINE__, #c, GetLastError()); return 1; } } while (0)

static int measured, deleted, compared, drawn;
static LRESULT CALLBACK owner_proc(HWND h, UINT m, WPARAM wp, LPARAM lp) {
    if (m == WM_MEASUREITEM) {
        MEASUREITEMSTRUCT *mi = (MEASUREITEMSTRUCT *)lp;
        measured++;
        mi->itemHeight = 20 + (UINT)mi->itemData; /* variabel: Höhe aus den Elementdaten */
        return TRUE;
    }
    if (m == WM_COMPAREITEM) {
        COMPAREITEMSTRUCT *ci = (COMPAREITEMSTRUCT *)lp;
        compared++;
        return ci->itemData1 < ci->itemData2 ? -1 : ci->itemData1 > ci->itemData2 ? 1 : 0;
    }
    if (m == WM_DELETEITEM) {
        deleted++;
        return TRUE;
    }
    if (m == WM_DRAWITEM) {
        drawn++;
        return TRUE;
    }
    return DefWindowProcW(h, m, wp, lp);
}

static DWORD CALLBACK stream_out(DWORD_PTR cookie, LPBYTE buf, LONG n, LONG *done) {
    char *dst = (char *)cookie;
    size_t have = strlen(dst);
    if (have + n < 4000) {
        memcpy(dst + have, buf, n);
        dst[have + n] = 0;
    }
    *done = n;
    return 0;
}

static unsigned pix(DWORD *bits, int w, int x, int y) { return bits[y * w + x] & 0xFFFFFF; }

int main(void) {
    /* ---- Regionen ---- */
    HRGN a = CreateRectRgn(0, 0, 10, 10), b = CreateRectRgn(5, 5, 15, 15), r = CreateRectRgn(0, 0, 0, 0);
    CHECK(CombineRgn(r, a, b, RGN_AND) == SIMPLEREGION);
    RECT box;
    GetRgnBox(r, &box);
    CHECK(box.left == 5 && box.top == 5 && box.right == 10 && box.bottom == 10);
    CHECK(CombineRgn(r, a, b, RGN_OR) == COMPLEXREGION);
    CHECK(PtInRegion(r, 12, 12) && !PtInRegion(r, 12, 2));
    CHECK(CombineRgn(r, a, b, RGN_DIFF) == COMPLEXREGION && !PtInRegion(r, 7, 7) && PtInRegion(r, 2, 7));
    HRGN e = CreateEllipticRgn(0, 0, 20, 20);
    CHECK(PtInRegion(e, 10, 10) && !PtInRegion(e, 1, 1));
    OffsetRgn(a, 100, 0);
    CHECK(PtInRegion(a, 105, 5) && !PtInRegion(a, 5, 5));
    printf("regionen=ok\n");

    /* ---- Zeichnen in eine 32-Bit-DIB-Section: Clipping, Ursprung, ROP ---- */
    BITMAPINFO bi = {0};
    bi.bmiHeader.biSize = sizeof(bi.bmiHeader);
    bi.bmiHeader.biWidth = 40;
    bi.bmiHeader.biHeight = -40;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    DWORD *bits;
    HDC dc = CreateCompatibleDC(NULL);
    HBITMAP bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, (void **)&bits, NULL, 0);
    CHECK(bmp && bits);
    SelectObject(dc, bmp);
    PatBlt(dc, 0, 0, 40, 40, WHITENESS);
    CHECK(pix(bits, 40, 3, 3) == 0xFFFFFF);
    HRGN clip = CreateRectRgn(10, 10, 20, 20);
    SelectClipRgn(dc, clip);
    HBRUSH red = CreateSolidBrush(RGB(255, 0, 0));
    RECT all = {0, 0, 40, 40};
    FillRect(dc, &all, red);
    CHECK(pix(bits, 40, 15, 15) == 0xFF0000 && pix(bits, 40, 5, 5) == 0xFFFFFF);
    GetClipBox(dc, &box);
    CHECK(box.left == 10 && box.right == 20);
    SelectClipRgn(dc, NULL);
    printf("clipping=ok\n");
    POINT old;
    SetWindowOrgEx(dc, -30, -30, &old); /* logisch (0,0) liegt jetzt bei Gerät (30,30) */
    RECT small = {0, 0, 2, 2};
    FillRect(dc, &small, red);
    CHECK(pix(bits, 40, 31, 31) == 0xFF0000 && pix(bits, 40, 1, 1) == 0xFFFFFF);
    SetWindowOrgEx(dc, 0, 0, NULL);
    printf("ursprung=ok\n");
    PatBlt(dc, 0, 0, 5, 5, DSTINVERT); /* Weiß → Schwarz */
    CHECK(pix(bits, 40, 2, 2) == 0x000000);
    SetROP2(dc, R2_NOT);
    CHECK(GetROP2(dc) == R2_NOT);
    SetROP2(dc, R2_COPYPEN);
    printf("rop=ok\n");
    HBRUSH blue = CreateSolidBrush(RGB(0, 0, 255));
    SelectObject(dc, blue);
    SelectObject(dc, GetStockObject(NULL_PEN));
    POINT tri[3] = {{0, 39}, {20, 20}, {39, 39}};
    Polygon(dc, tri, 3);
    CHECK(pix(bits, 40, 20, 35) == 0x0000FF && pix(bits, 40, 2, 22) != 0x0000FF);
    printf("polygon=ok\n");
    DeleteDC(dc);

    /* ---- Owner-Draw-Listenfeld (variable Höhen, ohne Zeichenketten, sortiert) ---- */
    WNDCLASSW wc = {0};
    wc.lpfnWndProc = owner_proc;
    wc.lpszClassName = L"NoctaOwner";
    CHECK(RegisterClassW(&wc));
    HWND top = CreateWindowExW(0, L"NoctaOwner", L"Besitzer", WS_OVERLAPPEDWINDOW, 0, 0, 300, 300, NULL, NULL, NULL, NULL);
    HWND lb = CreateWindowExW(0, L"LISTBOX", L"", WS_CHILD | LBS_OWNERDRAWVARIABLE | LBS_SORT | LBS_NOTIFY, 0, 0, 200, 200,
                              top, (HMENU)7, NULL, NULL);
    CHECK(top && lb);
    SendMessageW(lb, LB_ADDSTRING, 0, 5);
    SendMessageW(lb, LB_ADDSTRING, 0, 1);
    SendMessageW(lb, LB_ADDSTRING, 0, 3);
    CHECK(SendMessageW(lb, LB_GETCOUNT, 0, 0) == 3);
    CHECK(SendMessageW(lb, LB_GETITEMDATA, 0, 0) == 1 && SendMessageW(lb, LB_GETITEMDATA, 2, 0) == 5);
    CHECK(measured == 3 && compared > 0);
    CHECK(SendMessageW(lb, LB_GETITEMHEIGHT, 1, 0) == 23);
    RECT ir;
    SendMessageW(lb, LB_GETITEMRECT, 2, (LPARAM)&ir);
    CHECK(ir.bottom - ir.top == 25);
    LRESULT hit = SendMessageW(lb, LB_ITEMFROMPOINT, 0, MAKELPARAM(5, ir.top + 3));
    CHECK(LOWORD(hit) == 2 && HIWORD(hit) == 0);
    LRESULT data = 0;
    CHECK(SendMessageW(lb, LB_GETTEXT, 1, (LPARAM)&data) == sizeof(void *) && data == 3);
    SendMessageW(lb, LB_DELETESTRING, 0, 0);
    CHECK(deleted == 1 && SendMessageW(lb, LB_GETCOUNT, 0, 0) == 2);
    SendMessageW(lb, LB_RESETCONTENT, 0, 0);
    CHECK(deleted == 3);
    HWND fixed = CreateWindowExW(0, L"LISTBOX", L"", WS_CHILD | LBS_OWNERDRAWFIXED | LBS_HASSTRINGS, 0, 0, 100, 100, top,
                                 (HMENU)8, NULL, NULL);
    CHECK(fixed && measured == 4 && SendMessageW(fixed, LB_GETITEMHEIGHT, 0, 0) == 20);
    SendMessageW(fixed, LB_ADDSTRING, 0, (LPARAM)L"Text bleibt");
    WCHAR wbuf[64];
    CHECK(SendMessageW(fixed, LB_GETTEXT, 0, (LPARAM)wbuf) == 11 && !wcscmp(wbuf, L"Text bleibt"));
    printf("ownerdraw=ok\n");

    /* ---- RichEdit mit RTF ---- */
    CHECK(LoadLibraryW(L"msftedit.dll") != NULL);
    HWND re = CreateWindowExW(0, MSFTEDIT_CLASS, L"", WS_CHILD | ES_MULTILINE, 0, 0, 200, 100, top, (HMENU)9, NULL, NULL);
    CHECK(re != NULL);
    SetWindowTextA(re, "{\\rtf1\\ansi{\\fonttbl{\\f0 Arial;}}\\f0 Gr\\'fc\\'dfe\\par zweite \\u8364? Zeile}");
    char text[128];
    GetWindowTextA(re, text, sizeof text);
    printf("richedit=%s\n", strchr(text, '\r') ? "zeilen" : text);
    WCHAR wt[64];
    GetWindowTextW(re, wt, 64);
    CHECK(wt[2] == 0xFC && wcsstr(wt, L"\x20AC") != NULL);
    static char rtf[4096];
    EDITSTREAM es = {(DWORD_PTR)rtf, 0, stream_out};
    SendMessageW(re, EM_STREAMOUT, SF_RTF, (LPARAM)&es);
    CHECK(strncmp(rtf, "{\\rtf1", 6) == 0);
    printf("richedit_rtf=ok\n");

    /* ---- Bekannte Ordner ---- */
    PWSTR p = NULL;
    CHECK(SHGetKnownFolderPath(&FOLDERID_UserProgramFiles, 0, NULL, &p) == S_OK && p);
    printf("programme=%s\n", wcsstr(p, L"\\AppData\\Local\\Programs") ? "ok" : "falsch");
    CoTaskMemFree(p);

    /* ---- Rechnername ---- */
    WCHAR cn[MAX_COMPUTERNAME_LENGTH + 1];
    DWORD n = 2;
    CHECK(!GetComputerNameW(cn, &n) && GetLastError() == ERROR_BUFFER_OVERFLOW && n > 1);
    n = MAX_COMPUTERNAME_LENGTH + 1;
    CHECK(GetComputerNameW(cn, &n) && n == wcslen(cn) && n > 0 && n <= 15);
    for (DWORD i = 0; i < n; i++) CHECK(!(cn[i] >= 'a' && cn[i] <= 'z'));
    printf("rechnername=ok\n");

    /* ---- ECDSA P-256 ---- */
    BCRYPT_ALG_HANDLE alg;
    BCRYPT_KEY_HANDLE key, pub;
    CHECK(BCryptOpenAlgorithmProvider(&alg, BCRYPT_ECDSA_P256_ALGORITHM, NULL, 0) == 0);
    CHECK(BCryptGenerateKeyPair(alg, &key, 256, 0) == 0 && BCryptFinalizeKeyPair(key, 0) == 0);
    UCHAR blob[128];
    ULONG got = 0;
    CHECK(BCryptExportKey(key, NULL, BCRYPT_ECCPUBLIC_BLOB, NULL, 0, &got, 0) == 0 && got == 72);
    CHECK(BCryptExportKey(key, NULL, BCRYPT_ECCPUBLIC_BLOB, blob, sizeof blob, &got, 0) == 0);
    CHECK(((BCRYPT_ECCKEY_BLOB *)blob)->dwMagic == BCRYPT_ECDSA_PUBLIC_P256_MAGIC);
    CHECK(BCryptImportKeyPair(alg, NULL, BCRYPT_ECCPUBLIC_BLOB, &pub, blob, got, 0) == 0);
    UCHAR hash[32], sig[64];
    for (int i = 0; i < 32; i++) hash[i] = (UCHAR)(i * 7);
    CHECK(BCryptSignHash(key, NULL, hash, 32, sig, sizeof sig, &got, 0) == 0 && got == 64);
    CHECK(BCryptVerifySignature(pub, NULL, hash, 32, sig, 64, 0) == 0);
    hash[0] ^= 1;
    CHECK(BCryptVerifySignature(pub, NULL, hash, 32, sig, 64, 0) == (NTSTATUS)0xC000A000);
    BCryptDestroyKey(pub);
    BCryptDestroyKey(key);
    BCryptCloseAlgorithmProvider(alg, 0);
    UCHAR rnd[16] = {0}, zero[16] = {0};
    CHECK(BCryptGenRandom(NULL, rnd, sizeof rnd, BCRYPT_USE_SYSTEM_PREFERRED_RNG) == 0 && memcmp(rnd, zero, 16));
    printf("ecdsa=ok\n");

    /* ---- FormatMessage: Puffer ist nach einem Fehler NULL (Programme geben ihn frei) ---- */
    LPWSTR msg = (LPWSTR)0x1234;
    DWORD len = FormatMessageW(FORMAT_MESSAGE_ALLOCATE_BUFFER | FORMAT_MESSAGE_FROM_SYSTEM, NULL, 0x7FFFFFF0, 0, (LPWSTR)&msg, 0, NULL);
    CHECK(len == 0 && msg == NULL);
    LocalFree(msg);
    printf("formatmessage=ok\n");

    /* ---- VirtualFree gibt nur die eigene Reservierung frei ---- */
    char *v1 = VirtualAlloc(NULL, 65536, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    char *v2 = VirtualAlloc(NULL, 65536, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    CHECK(v1 && v2);
    v2[100] = 42;
    CHECK(VirtualFree(v1, 0, MEM_RELEASE));
    MEMORY_BASIC_INFORMATION mbi;
    CHECK(VirtualQuery(v2, &mbi, sizeof mbi) && mbi.State == MEM_COMMIT && v2[100] == 42);
    printf("virtualfree=ok\n");

    DestroyWindow(top);
    printf("fertig\n");
    return 0;
}
