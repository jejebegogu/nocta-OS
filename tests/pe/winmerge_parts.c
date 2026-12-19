/* Funktionen für den Inno-Setup-5-Installer und den Start von WinMerge: Codepage 1252,
 * IsBad*Ptr, ExtractIcon(Ex), SetDllDirectory/AddDllDirectory, GetKeyboardType,
 * AppUserModelID, GetTextExtentPointW, Interlocked* (in 32 Bit aus kernel32). */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <shellapi.h>
#include <shobjidl.h>
#include <stdio.h>
#include <string.h>

static int fehler = 0;
#define PRUEFE(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s\n", __LINE__, #c); fehler = 1; } } while (0)

int main(void) {
    /* Codepage 1252: Delphi-AnsiString-Konstanten tragen sie mit */
    const char a[] = "Gr\xFC\xDF \x80 \x93x\x94";
    WCHAR w[32];
    int n = MultiByteToWideChar(1252, 0, a, -1, w, 32);
    PRUEFE(n == 11 && w[2] == 0xFC && w[3] == 0xDF && w[5] == 0x20AC && w[7] == 0x201C && w[9] == 0x201D);
    PRUEFE(MultiByteToWideChar(1252, 0, a, -1, NULL, 0) == 11);
    char back[32];
    BOOL used = TRUE;
    PRUEFE(WideCharToMultiByte(1252, 0, w, -1, back, 32, NULL, &used) == 11 && strcmp(back, a) == 0 && !used);
    WCHAR griech[] = {0x3A9, 'x', 0};
    PRUEFE(WideCharToMultiByte(1252, 0, griech, -1, back, 32, NULL, &used) == 3 && back[0] == '?' && used);
    PRUEFE(WideCharToMultiByte(28591, 0, w, 4, back, 32, NULL, NULL) == 4 && (unsigned char)back[2] == 0xFC);
    printf("codepage=ok\n");

    /* IsBad*Ptr */
    int lokal = 5;
    PRUEFE(!IsBadReadPtr(&lokal, sizeof lokal) && !IsBadWritePtr(&lokal, sizeof lokal));
    PRUEFE(IsBadReadPtr(NULL, 4) && IsBadWritePtr(NULL, 4) && !IsBadReadPtr(NULL, 0));
    char *ro = VirtualAlloc(NULL, 4096, MEM_COMMIT | MEM_RESERVE, PAGE_READONLY);
    PRUEFE(ro && !IsBadReadPtr(ro, 4096) && IsBadWritePtr(ro, 1));
    char *res = VirtualAlloc(NULL, 4096, MEM_RESERVE, PAGE_NOACCESS);
    PRUEFE(res && IsBadReadPtr(res, 1));
    PRUEFE(!IsBadCodePtr((FARPROC)main) && !IsBadStringPtrA("abc", 100) && IsBadStringPtrW(NULL, 5));
    VirtualFree(ro, 0, MEM_RELEASE);
    VirtualFree(res, 0, MEM_RELEASE);
    printf("zeiger=ok\n");

    /* ExtractIcon: .ico mit einem 1×1-Bild (32 Bit), Textdatei, eigene EXE ohne Symbole */
    unsigned char ico[6 + 16 + 40 + 4 + 4] = {0, 0, 1, 0, 1, 0, 1, 1, 0, 0, 1, 0, 32, 0, 48, 0, 0, 0, 22, 0, 0, 0};
    BITMAPINFOHEADER *bh = (BITMAPINFOHEADER *)(ico + 22);
    bh->biSize = 40; bh->biWidth = 1; bh->biHeight = 2; bh->biPlanes = 1; bh->biBitCount = 32;
    DWORD px = 0xFF102030;
    memcpy(ico + 62, &px, 4);
    HANDLE f = CreateFileW(L"C:\\work_wm.ico", GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    DWORD wr;
    PRUEFE(f != INVALID_HANDLE_VALUE && WriteFile(f, ico, sizeof ico, &wr, NULL));
    CloseHandle(f);
    f = CreateFileW(L"C:\\work_wm.txt", GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    WriteFile(f, "hallo", 5, &wr, NULL);
    CloseHandle(f);
    HINSTANCE hi = GetModuleHandleW(NULL);
    PRUEFE((UINT_PTR)ExtractIconW(hi, L"C:\\work_wm.ico", (UINT)-1) == 1);
    HICON ic = ExtractIconW(hi, L"C:\\work_wm.ico", 0);
    ICONINFO ii;
    BITMAP bm;
    PRUEFE(ic && GetIconInfo(ic, &ii) && GetObjectW(ii.hbmColor, sizeof bm, &bm) && bm.bmWidth == 1);
    PRUEFE((UINT_PTR)ExtractIconW(hi, L"C:\\work_wm.txt", 0) == 1);
    PRUEFE((UINT_PTR)ExtractIconW(hi, L"C:\\gibtsnicht.exe", 0) == 1);
    WCHAR self[MAX_PATH];
    GetModuleFileNameW(NULL, self, MAX_PATH);
    PRUEFE(ExtractIconW(hi, self, (UINT)-1) == NULL);
    HICON big = NULL, small = NULL;
    PRUEFE(ExtractIconExW(L"C:\\work_wm.ico", -1, NULL, NULL, 0) == 1);
    PRUEFE(ExtractIconExW(L"C:\\work_wm.ico", 0, &big, &small, 1) == 1 && big && small);
    DestroyIcon(ic);
    DestroyIcon(big);
    DestroyIcon(small);
    DeleteFileW(L"C:\\work_wm.ico");
    DeleteFileW(L"C:\\work_wm.txt");
    printf("symbole=ok\n");

    /* DLL-Suchordner */
    WCHAR dd[MAX_PATH] = L"x";
    PRUEFE(SetDllDirectoryW(L"C:\\Windows") && GetDllDirectoryW(MAX_PATH, dd) > 0 && dd[0] == 'C');
    PRUEFE(SetDllDirectoryW(NULL) && GetDllDirectoryW(MAX_PATH, dd) == 0);
    DLL_DIRECTORY_COOKIE ck = AddDllDirectory(L"C:\\Windows");
    PRUEFE(ck != NULL && RemoveDllDirectory(ck) && !RemoveDllDirectory(ck));
    PRUEFE(AddDllDirectory(L"relativ") == NULL);
    printf("dllordner=ok\n");

    /* Sonstiges */
    PRUEFE(GetKeyboardType(0) == 4 && GetKeyboardType(2) == 12);
    PWSTR id = NULL;
    PRUEFE(FAILED(GetCurrentProcessExplicitAppUserModelID(&id)) && id == NULL);
    PRUEFE(SetCurrentProcessExplicitAppUserModelID(L"Nocta.Test") == S_OK);
    PRUEFE(GetCurrentProcessExplicitAppUserModelID(&id) == S_OK && id && wcscmp(id, L"Nocta.Test") == 0);
    CoTaskMemFree(id);
    HDC dc = CreateCompatibleDC(NULL);
    SIZE s1, s2;
    PRUEFE(GetTextExtentPointW(dc, L"Hallo", 5, &s1) && GetTextExtentPoint32W(dc, L"Hallo", 5, &s2) && s1.cx == s2.cx && s1.cx > 0);
    DeleteDC(dc);
    volatile LONG v = 5;
    PRUEFE(InterlockedIncrement(&v) == 6 && InterlockedExchange(&v, 10) == 6 && InterlockedCompareExchange(&v, 3, 10) == 10 && v == 3);
    PRUEFE(InterlockedExchangeAdd(&v, 4) == 3 && InterlockedDecrement(&v) == 6);
    printf("sonstiges=ok\n");
    printf("fertig\n");
    return fehler;
}
