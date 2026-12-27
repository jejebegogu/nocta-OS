/* Funktionen, die geprüfte Programme aus dem App-Center brauchen: ComboBoxEx32, alte
 * Erzeuger von comctl32, new/delete aus msvcrt, freigegebene Argumentlisten, WinHelp,
 * SafeArrayRedim, Listenspalten auf Nachfrage, WM_MOUSEACTIVATE.
 * Mit Argument "fenster" bleibt das Fenster offen und meldet Klicks. */
#define _WIN32_WINNT 0x0A00
#define WINVER 0x0A00
#include <windows.h>
#include <commctrl.h>
#include <ole2.h>
#include <oleauto.h>
#include <shellapi.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int fehler = 0;
#define PRUEFE(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s\n", __LINE__, #c); fehler = 1; } } while (0)

static void *hol(const char *dll, const char *name) { return (void *)GetProcAddress(LoadLibraryA(dll), name); }

/* ---- Auswahlliste mit Symbolen ---- */
static void combo_test(HWND eltern) {
    INITCOMMONCONTROLSEX ic = {sizeof ic, ICC_USEREX_CLASSES};
    InitCommonControlsEx(&ic);
    HWND c = CreateWindowExW(0, WC_COMBOBOXEXW, L"", WS_CHILD | CBS_DROPDOWNLIST, 0, 0, 200, 120, eltern, (HMENU)7, NULL, NULL);
    PRUEFE(c != NULL);
    HIMAGELIST il = ImageList_Create(16, 16, ILC_COLOR32, 1, 1);
    SendMessageW(c, CBEM_SETIMAGELIST, 0, (LPARAM)il);
    PRUEFE((HIMAGELIST)SendMessageW(c, CBEM_GETIMAGELIST, 0, 0) == il);
    COMBOBOXEXITEMW it = {0};
    it.mask = CBEIF_TEXT | CBEIF_LPARAM | CBEIF_IMAGE | CBEIF_INDENT;
    it.iItem = -1; it.pszText = (LPWSTR)L"Eins"; it.lParam = 11; it.iIndent = 1;
    PRUEFE(SendMessageW(c, CBEM_INSERTITEMW, 0, (LPARAM)&it) == 0);
    it.pszText = (LPWSTR)L"Zwei"; it.lParam = 22;
    PRUEFE(SendMessageW(c, CBEM_INSERTITEMW, 0, (LPARAM)&it) == 1);
    PRUEFE(SendMessageW(c, CB_GETCOUNT, 0, 0) == 2);
    WCHAR puffer[32] = L"";
    COMBOBOXEXITEMW q = {0};
    q.mask = CBEIF_TEXT | CBEIF_LPARAM | CBEIF_INDENT; q.iItem = 1; q.pszText = puffer; q.cchTextMax = 32;
    PRUEFE(SendMessageW(c, CBEM_GETITEMW, 0, (LPARAM)&q) != 0);
    PRUEFE(wcscmp(puffer, L"Zwei") == 0 && q.lParam == 22 && q.iIndent == 1);
    SendMessageW(c, CB_SETCURSEL, 1, 0);
    PRUEFE(SendMessageW(c, CB_GETCURSEL, 0, 0) == 1);
    PRUEFE(SendMessageW(c, CB_GETITEMDATA, 1, 0) == 22);
    PRUEFE((HWND)SendMessageW(c, CBEM_GETCOMBOCONTROL, 0, 0) != NULL);
    SendMessageW(c, CBEM_DELETEITEM, 0, 0);
    PRUEFE(SendMessageW(c, CB_GETCOUNT, 0, 0) == 1);
    DestroyWindow(c);
    ImageList_Destroy(il);
    printf("auswahlliste=ok\n");
}

static void alte_erzeuger(HWND eltern) {
    HWND s = CreateStatusWindowW(WS_CHILD, L"Bereit", eltern, 9);
    char k[64] = "", t[64] = "";
    PRUEFE(s && GetClassNameA(s, k, 64) && strcmp(k, STATUSCLASSNAMEA) == 0);
    SendMessageA(s, SB_GETTEXTA, 0, (LPARAM)t);
    PRUEFE(strcmp(t, "Bereit") == 0);
    PRUEFE(GetDlgCtrlID(s) == 9);
    TBBUTTON b[2] = {{0, 100, TBSTATE_ENABLED, BTNS_BUTTON}, {0, 101, TBSTATE_ENABLED, BTNS_CHECK}};
    HWND w = CreateToolbarEx(eltern, WS_CHILD, 10, 0, HINST_COMMCTRL, IDB_STD_SMALL_COLOR, b, 2, 16, 16, 16, 16, sizeof(TBBUTTON));
    PRUEFE(w && SendMessageA(w, TB_BUTTONCOUNT, 0, 0) == 2 && SendMessageA(w, TB_COMMANDTOINDEX, 101, 0) == 1);
    HIMAGELIST il = ImageList_Create(16, 16, ILC_COLOR32 | ILC_MASK, 1, 1);
    static const BYTE maske[32], farbe[32] = {0xFF};
    HICON app = CreateIcon(NULL, 16, 16, 1, 1, maske, farbe);
    PRUEFE(ImageList_ReplaceIcon(il, -1, app) == 0);
    HICON i = ImageList_GetIcon(il, 0, ILD_NORMAL);
    ICONINFO info = {0};
    PRUEFE(i && GetIconInfo(i, &info));
    DestroyIcon(i);
    DestroyIcon(app);
    PRUEFE(ImageList_GetIcon(il, 5, ILD_NORMAL) == NULL);
    ImageList_Destroy(il);
    printf("erzeuger=ok\n");
}

static void laufzeit(void) {
    const char *neu = sizeof(void *) == 8 ? "??2@YAPEAX_K@Z" : "??2@YAPAXI@Z";
    const char *weg = sizeof(void *) == 8 ? "??3@YAXPEAX@Z" : "??3@YAXPAX@Z";
    void *(__cdecl *anlegen)(size_t) = hol("msvcrt.dll", neu);
    void (__cdecl *loeschen)(void *) = hol("msvcrt.dll", weg);
    PRUEFE(anlegen && loeschen);
    if (anlegen && loeschen) {
        char *p = anlegen(100);
        PRUEFE(p != NULL);
        memset(p, 7, 100);
        loeschen(p);
        loeschen(NULL);
    }
    /* StdUtils.dll gibt die Liste aus __wgetmainargs selbst frei */
    typedef struct { int neu; } start;
    int (__cdecl *holargs)(int *, wchar_t ***, wchar_t ***, int, start *) = hol("msvcrt.dll", "__wgetmainargs");
    void (__cdecl *frei)(void *) = hol("msvcrt.dll", "free");
    int n = 0; wchar_t **av = NULL, **ev = NULL; start st = {0};
    PRUEFE(holargs(&n, &av, &ev, 0, &st) == 0 && n >= 1 && av[n] == NULL);
    frei(av);
    LPWSTR *(WINAPI *teile)(LPCWSTR, int *) = hol("shcore.dll", "CommandLineToArgvW");
    PRUEFE(teile != NULL);
    if (teile) {
        LPWSTR *a = teile(L"prog \"a b\" c", &n);
        PRUEFE(a && n == 3 && wcscmp(a[1], L"a b") == 0);
        LocalFree(a);
    }
    printf("laufzeit=ok\n");
}

static void variant_test(void) {
    SAFEARRAYBOUND g = {2, 0};
    SAFEARRAY *a = SafeArrayCreate(VT_I4, 1, &g);
    LONG i = 1, w = 42, r = 0, bis = 0;
    SafeArrayPutElement(a, &i, &w);
    g.cElements = 5;
    PRUEFE(SafeArrayRedim(a, &g) == S_OK);
    SafeArrayGetUBound(a, 1, &bis);
    PRUEFE(bis == 4 && SafeArrayGetElement(a, &i, &r) == S_OK && r == 42);
    i = 4;
    PRUEFE(SafeArrayGetElement(a, &i, &r) == S_OK && r == 0);
    PRUEFE(SafeArrayLock(a) == S_OK && SafeArrayRedim(a, &g) == DISP_E_ARRAYISLOCKED);
    SafeArrayUnlock(a);
    SafeArrayDestroy(a);
    ULONG u = 0;
    PRUEFE(VarUI4FromStr(L"4000000000", 0x409, 0, &u) == S_OK && u == 4000000000u);
    PRUEFE(VarUI4FromStr(L"abc", 0x409, 0, &u) == DISP_E_TYPEMISMATCH);
    BOOL (WINAPI *gleich)(const GUID *, const GUID *) = hol("ole32.dll", "IsEqualGUID");
    GUID x = {1, 2, 3, {4}}, y = x;
    PRUEFE(gleich && gleich(&x, &y));
    y.Data1 = 9;
    PRUEFE(gleich && !gleich(&x, &y));
    CoFreeUnusedLibraries();
    printf("varianten=ok\n");
}

static void sonstiges(HWND h) {
    PRUEFE(!WinHelpA(h, "gibtsnicht.hlp", HELP_CONTENTS, 0));
    DragAcceptFiles(h, TRUE);
    PRUEFE(GetWindowLongA(h, GWL_EXSTYLE) & WS_EX_ACCEPTFILES);
    DragAcceptFiles(h, FALSE);
    PRUEFE(!(GetWindowLongA(h, GWL_EXSTYLE) & WS_EX_ACCEPTFILES));
    SIZE_T klein = 0, gross = 0;
    PRUEFE(GetProcessWorkingSetSize(GetCurrentProcess(), &klein, &gross) && klein > 0 && gross >= klein);
    PRUEFE(SetProcessWorkingSetSize(GetCurrentProcess(), (SIZE_T)-1, (SIZE_T)-1));
    LONG (WINAPI *hoch)(DWORD *) = hol("kernel32.dll", "CheckElevationEnabled");
    DWORD an = 77;
    PRUEFE(hoch && hoch(&an) == 0 && an <= 1);
    LOGPALETTE lp = {0x300, 1, {{1, 2, 3, 0}}};
    HPALETTE pal = CreatePalette(&lp);
    PRUEFE(ResizePalette(pal, 4) && GetPaletteEntries(pal, 0, 0, NULL) == 4);
    DeleteObject(pal);
    printf("sonstiges=ok\n");
}

/* ---- Lesen von 0 Bytes aus einer leeren Pipe lässt sich abbrechen ---- */
static HANDLE lese;
static DWORD lesefehler;
static DWORD WINAPI leser(void *p) {
    char b; DWORD n = 0;
    (void)p;
    if (!ReadFile(lese, &b, 0, &n, NULL)) lesefehler = GetLastError();
    return 0;
}
static void abbrechen(void) {
    HANDLE schreib;
    CreatePipe(&lese, &schreib, NULL, 0);
    HANDLE t = CreateThread(NULL, 0, leser, NULL, 0, NULL);
    DWORD ende = WAIT_TIMEOUT;
    for (int i = 0; i < 50 && ende == WAIT_TIMEOUT; i++) {
        Sleep(50);
        CancelSynchronousIo(t);
        ende = WaitForSingleObject(t, 50);
    }
    PRUEFE(ende == WAIT_OBJECT_0);
    if (lesefehler != ERROR_OPERATION_ABORTED) printf("Fehler %lu\n", lesefehler);
    PRUEFE(lesefehler == ERROR_OPERATION_ABORTED);
    printf("abbrechen=ok\n");
}

/* ---- Fenster mit Kindfläche und Liste ---- */
static int gefragt, aktiviert;
static HWND kind;
static LRESULT CALLBACK kindproc(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_LBUTTONDOWN) { printf("kind geklickt, vorher gefragt %d\n", aktiviert); fflush(stdout); return 0; }
    return DefWindowProcW(h, m, w, l);
}
static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_MOUSEACTIVATE) {
        aktiviert = (HWND)w == h && LOWORD(l) == HTCLIENT && HIWORD(l) == WM_LBUTTONDOWN;
        return MA_ACTIVATE;
    }
    if (m == WM_NOTIFY && ((NMHDR *)l)->code == LVN_GETDISPINFOW) {
        NMLVDISPINFOW *d = (NMLVDISPINFOW *)l;
        if ((d->item.mask & LVIF_TEXT) && d->item.iSubItem == 1) {
            gefragt++;
            d->item.pszText = (LPWSTR)L"Spalte";
        } else if (d->item.mask & LVIF_TEXT) d->item.pszText = (LPWSTR)L"Name";
        return 0;
    }
    if (m == WM_CLOSE) { DestroyWindow(h); return 0; }
    if (m == WM_DESTROY) { PostQuitMessage(0); return 0; }
    return DefWindowProcW(h, m, w, l);
}

int main(int argc, char **argv) {
    CoInitialize(NULL);
    HINSTANCE inst = GetModuleHandleW(NULL);
    WNDCLASSW k = {0};
    k.lpfnWndProc = proc; k.hInstance = inst; k.lpszClassName = L"AppCenterTest";
    k.hbrBackground = (HBRUSH)(COLOR_WINDOW + 1); k.hCursor = LoadCursorW(NULL, (LPCWSTR)IDC_ARROW);
    RegisterClassW(&k);
    k.lpfnWndProc = kindproc; k.lpszClassName = L"AppCenterKind";
    RegisterClassW(&k);
    HWND h = CreateWindowExW(0, L"AppCenterTest", L"Nocta AppCenter Test", WS_OVERLAPPEDWINDOW, 100, 100, 400, 300, NULL, NULL, inst, NULL);
    if (argc < 2) {
        combo_test(h);
        alte_erzeuger(h);
        laufzeit();
        variant_test();
        sonstiges(h);
        abbrechen();
        DestroyWindow(h);
        printf("fertig\n");
        return fehler;
    }
    (void)argv;
    kind = CreateWindowExW(0, L"AppCenterKind", L"", WS_CHILD | WS_VISIBLE, 200, 0, 200, 300, h, NULL, inst, NULL);
    HWND lv = CreateWindowExW(0, WC_LISTVIEWW, L"", WS_CHILD | WS_VISIBLE | LVS_REPORT, 0, 0, 200, 300, h, (HMENU)5, inst, NULL);
    LVCOLUMNW sp = {LVCF_WIDTH | LVCF_TEXT, 0, 90, (LPWSTR)L"A"};
    SendMessageW(lv, LVM_INSERTCOLUMNW, 0, (LPARAM)&sp);
    SendMessageW(lv, LVM_INSERTCOLUMNW, 1, (LPARAM)&sp);
    LVITEMW z = {LVIF_TEXT};
    z.pszText = LPSTR_TEXTCALLBACKW;
    SendMessageW(lv, LVM_INSERTITEMW, 0, (LPARAM)&z);
    ShowWindow(h, SW_SHOW);
    UpdateWindow(h);
    UpdateWindow(lv);
    printf("nachgefragt %d\n", gefragt > 0);
    printf("bereit\n");
    fflush(stdout);
    MSG msg;
    while (GetMessageW(&msg, NULL, 0, 0) > 0) { TranslateMessage(&msg); DispatchMessageW(&msg); }
    return 0;
}
