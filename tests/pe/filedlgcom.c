/* Datei-Dialoge als COM-Objekte (IFileSaveDialog/IFileOpenDialog), IShellItem,
   SHCreateItemFromParsingName. Argument 1: Arbeitsordner (Windows-Pfad) – dann im Compositor
   mit Ereignis-Objekt; ohne Argument nur Methoden ohne Anzeige. */
#define COBJMACROS
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <shobjidl.h>
#include <stdio.h>

static int fehler = 0;
#define PRUEFE(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s\n", __LINE__, #c); fehler = 1; } } while (0)

/* ---- IFileDialogEvents des Programms ---- */
typedef struct { IFileDialogEventsVtbl *lpVtbl; LONG ref; int ok, folder, type, refuse; } Ev;
static HRESULT STDMETHODCALLTYPE ev_qi(IFileDialogEvents *t, REFIID r, void **o) {
    if (IsEqualIID(r, &IID_IUnknown) || IsEqualIID(r, &IID_IFileDialogEvents)) { *o = t; t->lpVtbl->AddRef(t); return S_OK; }
    *o = NULL; return E_NOINTERFACE;
}
static ULONG STDMETHODCALLTYPE ev_add(IFileDialogEvents *t) { return ++((Ev *)t)->ref; }
static ULONG STDMETHODCALLTYPE ev_rel(IFileDialogEvents *t) { return --((Ev *)t)->ref; }
static HRESULT STDMETHODCALLTYPE ev_ok(IFileDialogEvents *t, IFileDialog *d) {
    Ev *e = (Ev *)t;
    e->ok++;
    PWSTR n = NULL;
    if (SUCCEEDED(IFileDialog_GetFileName(d, &n)) && n) { printf("imok=%ls\n", n); CoTaskMemFree(n); }
    HWND h = NULL;
    IOleWindow *w = NULL;
    if (SUCCEEDED(IFileDialog_QueryInterface(d, &IID_IOleWindow, (void **)&w))) {
        PRUEFE(IOleWindow_GetWindow(w, &h) == S_OK && IsWindow(h));
        IOleWindow_Release(w);
    }
    if (e->refuse) { e->refuse--; return S_FALSE; }
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE ev_fchanging(IFileDialogEvents *t, IFileDialog *d, IShellItem *i) { (void)t; (void)d; (void)i; return S_OK; }
static HRESULT STDMETHODCALLTYPE ev_fchange(IFileDialogEvents *t, IFileDialog *d) { (void)d; ((Ev *)t)->folder++; return S_OK; }
static HRESULT STDMETHODCALLTYPE ev_sel(IFileDialogEvents *t, IFileDialog *d) { (void)t; (void)d; return S_OK; }
static HRESULT STDMETHODCALLTYPE ev_share(IFileDialogEvents *t, IFileDialog *d, IShellItem *i, FDE_SHAREVIOLATION_RESPONSE *r) { (void)t; (void)d; (void)i; (void)r; return S_OK; }
static HRESULT STDMETHODCALLTYPE ev_type(IFileDialogEvents *t, IFileDialog *d) { (void)d; ((Ev *)t)->type++; return S_OK; }
static HRESULT STDMETHODCALLTYPE ev_over(IFileDialogEvents *t, IFileDialog *d, IShellItem *i, FDE_OVERWRITE_RESPONSE *r) { (void)t; (void)d; (void)i; (void)r; return S_OK; }
static IFileDialogEventsVtbl evt = {ev_qi, ev_add, ev_rel, ev_ok, ev_fchanging, ev_fchange, ev_sel, ev_share, ev_type, ev_over};

static void ohne_anzeige(void) {
    IFileSaveDialog *sd = NULL;
    PRUEFE(CoCreateInstance(&CLSID_FileSaveDialog, NULL, CLSCTX_INPROC_SERVER, &IID_IFileSaveDialog, (void **)&sd) == S_OK && sd);
    IFileOpenDialog *od = NULL;
    PRUEFE(IFileSaveDialog_QueryInterface(sd, &IID_IFileOpenDialog, (void **)&od) == E_NOINTERFACE && od == NULL);
    FILEOPENDIALOGOPTIONS fos = 0;
    PRUEFE(IFileSaveDialog_GetOptions(sd, &fos) == S_OK && (fos & FOS_OVERWRITEPROMPT));
    COMDLG_FILTERSPEC f[2] = {{L"Text", L"*.txt"}, {L"Alle", L"*.*"}};
    PRUEFE(IFileSaveDialog_SetFileTypes(sd, 2, f) == S_OK);
    PRUEFE(IFileSaveDialog_SetFileTypes(sd, 2, f) == E_UNEXPECTED);
    UINT ti = 0;
    PRUEFE(IFileSaveDialog_SetFileTypeIndex(sd, 2) == S_OK && IFileSaveDialog_GetFileTypeIndex(sd, &ti) == S_OK && ti == 2);
    PWSTR n = NULL;
    PRUEFE(IFileSaveDialog_SetFileName(sd, L"x.txt") == S_OK && IFileSaveDialog_GetFileName(sd, &n) == S_OK && lstrcmpW(n, L"x.txt") == 0);
    CoTaskMemFree(n);
    IShellItem *res = NULL;
    PRUEFE(IFileSaveDialog_GetResult(sd, &res) == E_UNEXPECTED);

    IFileDialogCustomize *cu = NULL;
    PRUEFE(IFileSaveDialog_QueryInterface(sd, &IID_IFileDialogCustomize, (void **)&cu) == S_OK);
    BOOL b = FALSE;
    CDCONTROLSTATEF st = 0;
    PRUEFE(IFileDialogCustomize_AddCheckButton(cu, 7, L"Erweiterung", TRUE) == S_OK);
    PRUEFE(IFileDialogCustomize_GetCheckButtonState(cu, 7, &b) == S_OK && b);
    PRUEFE(IFileDialogCustomize_SetCheckButtonState(cu, 7, FALSE) == S_OK && IFileDialogCustomize_GetCheckButtonState(cu, 7, &b) == S_OK && !b);
    PRUEFE(IFileDialogCustomize_GetControlState(cu, 7, &st) == S_OK && st == CDCS_ENABLEDVISIBLE);
    PRUEFE(IFileDialogCustomize_GetCheckButtonState(cu, 99, &b) == E_INVALIDARG);
    IFileDialogCustomize_Release(cu);
    IOleWindow *ow = NULL;
    HWND h = (HWND)1;
    PRUEFE(IFileSaveDialog_QueryInterface(sd, &IID_IOleWindow, (void **)&ow) == S_OK);
    PRUEFE(IOleWindow_GetWindow(ow, &h) == E_FAIL && h == NULL); /* nicht angezeigt */
    IOleWindow_Release(ow);

    /* Shell-Elemente */
    WCHAR exe[MAX_PATH], dir[MAX_PATH];
    GetModuleFileNameW(NULL, exe, MAX_PATH);
    lstrcpyW(dir, exe);
    *wcsrchr(dir, L'\\') = 0;
    IShellItem *it = NULL, *par = NULL;
    PRUEFE(SHCreateItemFromParsingName(exe, NULL, &IID_IShellItem, (void **)&it) == S_OK);
    PRUEFE(IShellItem_GetDisplayName(it, SIGDN_FILESYSPATH, &n) == S_OK && lstrcmpiW(n, exe) == 0);
    CoTaskMemFree(n);
    PRUEFE(IShellItem_GetDisplayName(it, SIGDN_NORMALDISPLAY, &n) == S_OK && lstrcmpiW(n, wcsrchr(exe, L'\\') + 1) == 0);
    CoTaskMemFree(n);
    SFGAOF at = 0;
    PRUEFE(IShellItem_GetAttributes(it, SFGAO_FOLDER | SFGAO_FILESYSTEM, &at) == S_FALSE && at == SFGAO_FILESYSTEM);
    PRUEFE(IShellItem_GetParent(it, &par) == S_OK);
    PRUEFE(IShellItem_GetAttributes(par, SFGAO_FOLDER, &at) == S_OK && at == SFGAO_FOLDER);
    int ord = 5;
    PRUEFE(IShellItem_Compare(it, par, SICHINT_CANONICAL, &ord) == S_FALSE && ord != 0);
    IShellItem *weg = NULL;
    PRUEFE(SHCreateItemFromParsingName(L"C:\\gibt\\es\\nicht.txt", NULL, &IID_IShellItem, (void **)&weg) == HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND) && weg == NULL);
    PRUEFE(IFileSaveDialog_SetFolder(sd, par) == S_OK);
    IShellItem *fo = NULL;
    PRUEFE(IFileSaveDialog_GetFolder(sd, &fo) == S_OK && IShellItem_GetDisplayName(fo, SIGDN_FILESYSPATH, &n) == S_OK && lstrcmpiW(n, dir) == 0);
    CoTaskMemFree(n);
    IShellItem_Release(fo);
    IShellItem_Release(par);
    IShellItem_Release(it);

    HRESULT hr = IFileSaveDialog_Show(sd, NULL);
    PRUEFE(FAILED(hr) && hr != HRESULT_FROM_WIN32(ERROR_CANCELLED)); /* keine Anzeige */
    PRUEFE(IFileSaveDialog_Release(sd) == 0);
}

int main(int argc, char **argv) {
    CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    if (argc < 2) {
        ohne_anzeige();
        printf("ohneanzeige=%s\n", fehler ? "fehler" : "ok");
        return fehler;
    }
    WCHAR dir[MAX_PATH];
    MultiByteToWideChar(CP_UTF8, 0, argv[1], -1, dir, MAX_PATH);
    IShellItem *folder = NULL;
    PRUEFE(SHCreateItemFromParsingName(dir, NULL, &IID_IShellItem, (void **)&folder) == S_OK);

    /* Speichern: erstes OnFileOk lehnt ab (S_FALSE), der Dialog bleibt offen */
    Ev ev = {&evt, 1, 0, 0, 0, 1};
    IFileSaveDialog *sd = NULL;
    PRUEFE(CoCreateInstance(&CLSID_FileSaveDialog, NULL, CLSCTX_INPROC_SERVER, &IID_IFileSaveDialog, (void **)&sd) == S_OK);
    COMDLG_FILTERSPEC f[1] = {{L"Text", L"*.txt"}};
    IFileSaveDialog_SetFileTypes(sd, 1, f);
    IFileSaveDialog_SetDefaultExtension(sd, L"txt");
    IFileSaveDialog_SetTitle(sd, L"KomSpeichern");
    IFileSaveDialog_SetFolder(sd, folder);
    DWORD cookie = 0;
    PRUEFE(IFileSaveDialog_Advise(sd, (IFileDialogEvents *)&ev, &cookie) == S_OK && ev.ref == 2);
    printf("bereit\n");
    fflush(stdout);
    HRESULT hr = IFileSaveDialog_Show(sd, NULL);
    IShellItem *r = NULL;
    PWSTR p = NULL;
    if (hr == S_OK && IFileSaveDialog_GetResult(sd, &r) == S_OK) {
        IShellItem_GetDisplayName(r, SIGDN_FILESYSPATH, &p);
        IShellItem_Release(r);
    }
    printf("speichern=%ld %ls ok=%d ordner=%d typ=%d\n", (long)hr, p ? p + lstrlenW(dir) : L"-", ev.ok, ev.folder > 0, ev.type > 0);
    fflush(stdout);
    CoTaskMemFree(p);
    IFileSaveDialog_Unadvise(sd, cookie);
    PRUEFE(ev.ref == 1);
    IFileSaveDialog_Release(sd);
    WCHAR neu[MAX_PATH];
    wsprintfW(neu, L"%s\\neu.txt", dir);
    HANDLE hn = CreateFileW(neu, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    PRUEFE(hn != INVALID_HANDLE_VALUE);
    if (hn == INVALID_HANDLE_VALUE) printf("erstellen %ls: %lu\n", neu, GetLastError());
    CloseHandle(hn);

    /* Öffnen: vorhandene Datei wählen, GetResults */
    IFileOpenDialog *od = NULL;
    PRUEFE(CoCreateInstance(&CLSID_FileOpenDialog, NULL, CLSCTX_INPROC_SERVER, &IID_IFileOpenDialog, (void **)&od) == S_OK);
    IFileOpenDialog_SetTitle(od, L"KomOeffnen");
    IFileOpenDialog_SetFolder(od, folder);
    printf("zweiter\n");
    fflush(stdout);
    hr = IFileOpenDialog_Show(od, NULL);
    IShellItemArray *arr = NULL;
    DWORD cnt = 0;
    p = NULL;
    if (hr == S_OK && IFileOpenDialog_GetResults(od, &arr) == S_OK) {
        IShellItemArray_GetCount(arr, &cnt);
        IShellItem *one = NULL;
        if (IShellItemArray_GetItemAt(arr, 0, &one) == S_OK) {
            IShellItem_GetDisplayName(one, SIGDN_FILESYSPATH, &p);
            IShellItem_Release(one);
        }
        IShellItemArray_Release(arr);
    }
    printf("oeffnen=%ld %lu %ls\n", (long)hr, cnt, p ? p + lstrlenW(dir) : L"-");
    fflush(stdout);
    CoTaskMemFree(p);
    IFileOpenDialog_Release(od);
    IShellItem_Release(folder);
    return fehler;
}
