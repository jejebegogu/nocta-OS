/* Zwischenablage (Modus „setze“/„lies“) und SHBrowseForFolder (Modus „ordner“). */
#include <windows.h>
#include <shlobj.h>
#include <stdio.h>
#include <string.h>

static int fehler = 0;
#define PRUEFE(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s (Fehler %lu)\n", __LINE__, #c, GetLastError()); fflush(stdout); fehler = 1; } } while (0)

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_DESTROY) { PostQuitMessage(0); return 0; }
    return DefWindowProcW(h, m, w, l);
}

static HWND fenster(const wchar_t *titel) {
    WNDCLASSW wc = {0};
    wc.lpfnWndProc = proc;
    wc.hInstance = GetModuleHandleW(NULL);
    wc.lpszClassName = L"NoctaClip";
    wc.hbrBackground = (HBRUSH)(COLOR_WINDOW + 1);
    RegisterClassW(&wc);
    HWND h = CreateWindowExW(0, L"NoctaClip", titel, WS_OVERLAPPEDWINDOW | WS_VISIBLE, 50, 50, 300, 200, NULL, NULL, wc.hInstance, NULL);
    /* Nachrichten abarbeiten, bis das Fenster erscheint und den Fokus hat (Wayland: nur dann
     * darf ein Programm die Auswahl setzen und sieht die der anderen) */
    MSG msg;
    DWORD ende = GetTickCount() + 1500;
    while (GetTickCount() < ende) {
        while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) { TranslateMessage(&msg); DispatchMessageW(&msg); }
        Sleep(20);
    }
    for (int i = 0; i < 5; i++) { while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) DispatchMessageW(&msg); Sleep(20); }
    return h;
}

static const wchar_t TEXT_W[] = L"Grüße aus Nocta ✓";

static int setze(void) {
    HWND h = fenster(L"Clip Setzer");
    PRUEFE(OpenClipboard(h));
    PRUEFE(EmptyClipboard());
    DWORD seq = GetClipboardSequenceNumber();
    HGLOBAL g = GlobalAlloc(GMEM_MOVEABLE, sizeof TEXT_W);
    memcpy(GlobalLock(g), TEXT_W, sizeof TEXT_W);
    GlobalUnlock(g);
    PRUEFE(SetClipboardData(CF_UNICODETEXT, g) == g);
    PRUEFE(GetClipboardSequenceNumber() != seq);
    PRUEFE(GetClipboardOwner() == h && GetOpenClipboardWindow() == h);
    PRUEFE(IsClipboardFormatAvailable(CF_TEXT) && IsClipboardFormatAvailable(CF_UNICODETEXT));
    const char *a = GlobalLock(GetClipboardData(CF_TEXT));
    PRUEFE(a && strcmp(a, "Gr\xc3\xbc\xc3\x9f" "e aus Nocta \xe2\x9c\x93") == 0);
    UINT f = 0; int n = 0;
    while ((f = EnumClipboardFormats(f)) != 0) n++;
    PRUEFE(n == CountClipboardFormats() && n >= 2);
    PRUEFE(CloseClipboard());
    PRUEFE(!CloseClipboard() && GetLastError() == ERROR_CLIPBOARD_NOT_OPEN);
    PRUEFE(GetClipboardData(CF_TEXT) == NULL && GetLastError() == ERROR_CLIPBOARD_NOT_OPEN);
    printf(fehler ? "intern=FEHLER\n" : "intern=ok\n");
    printf("gesetzt\n");
    fflush(stdout);
    MSG msg;
    while (GetMessageW(&msg, NULL, 0, 0) > 0) { TranslateMessage(&msg); DispatchMessageW(&msg); }
    return fehler;
}

static int lies(void) {
    HWND h = fenster(L"Clip Leser");
    PRUEFE(OpenClipboard(h));
    PRUEFE(IsClipboardFormatAvailable(CF_UNICODETEXT));
    HANDLE d = GetClipboardData(CF_UNICODETEXT);
    char out[256] = "";
    if (d) WideCharToMultiByte(CP_UTF8, 0, GlobalLock(d), -1, out, sizeof out, NULL, NULL);
    PRUEFE(GetClipboardOwner() != h);
    CloseClipboard();
    printf("gelesen=%s\n", out);
    fflush(stdout);
    DestroyWindow(h);
    return fehler;
}

static wchar_t ziel[MAX_PATH];
static int CALLBACK rueckruf(HWND h, UINT m, LPARAM l, LPARAM daten) {
    if (m == BFFM_INITIALIZED) {
        PRUEFE(daten == 0x1234);
        SendMessageW(h, BFFM_SETSELECTIONW, TRUE, (LPARAM)ziel);
        printf("init\n");
        fflush(stdout);
    } else if (m == BFFM_SELCHANGED) {
        wchar_t p[MAX_PATH];
        char u[MAX_PATH * 3];
        if (SHGetPathFromIDListW((PCIDLIST_ABSOLUTE)l, p)) {
            WideCharToMultiByte(CP_UTF8, 0, p, -1, u, sizeof u, NULL, NULL);
            printf("wechsel=%s\n", u);
            fflush(stdout);
        }
    }
    return 0;
}

static int ordner(void) {
    GetModuleFileNameW(NULL, ziel, MAX_PATH);
    *wcsrchr(ziel, L'\\') = 0;
    wcscat(ziel, L"\\ziel");
    CreateDirectoryW(ziel, NULL);
    wchar_t anzeige[MAX_PATH] = L"";
    BROWSEINFOW bi = {0};
    bi.pszDisplayName = anzeige;
    bi.lpszTitle = L"Bitte einen Ordner wählen";
    bi.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;
    bi.lpfn = rueckruf;
    bi.lParam = 0x1234;
    PIDLIST_ABSOLUTE p = SHBrowseForFolderW(&bi);
    wchar_t pfad[MAX_PATH] = L"";
    char u[MAX_PATH * 3], a[MAX_PATH * 3];
    PRUEFE(p && SHGetPathFromIDListW(p, pfad));
    CoTaskMemFree(p);
    WideCharToMultiByte(CP_UTF8, 0, pfad, -1, u, sizeof u, NULL, NULL);
    WideCharToMultiByte(CP_UTF8, 0, anzeige, -1, a, sizeof a, NULL, NULL);
    printf("ordner=%s anzeige=%s\n", u, a);
    fflush(stdout);
    RemoveDirectoryW(ziel);
    return fehler;
}

int main(int argc, char **argv) {
    if (argc > 1 && strcmp(argv[1], "setze") == 0) return setze();
    if (argc > 1 && strcmp(argv[1], "lies") == 0) return lies();
    if (argc > 1 && strcmp(argv[1], "ordner") == 0) return ordner();
    return 2;
}
