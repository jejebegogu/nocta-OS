/* Bausteine, die Office braucht: Netzwerkstatus (NetworkListManager), Tabelle der laufenden Objekte,
 * weitere Funktionen von GDI+, Registry-Kopien und kleine Helfer. Mit -DALS_DLL gebaut ist diese Datei
 * das eigene RichEdit, das ein Programm mitbringt. */
#ifdef ALS_DLL
__declspec(dllexport) int EigeneFassung(void) { return 4711; }
#else
#define COBJMACROS
#define INITGUID
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <netlistmgr.h>
#include <ocidl.h>
#include <olectl.h>
#include <shlobj.h>
#include <knownfolders.h>
#include <shlwapi.h>
#include <stdio.h>
#include <wchar.h>

static int fehler;
#define PRUEFE(x) do { if (!(x)) { printf("FALSCH Zeile %d: %s\n", __LINE__, #x); fehler = 1; } } while (0)

/* ---- Verzeichnis der bekannten Ordner ---- */
static void ordner(void) {
    IKnownFolderManager *m = NULL;
    IKnownFolder *f = NULL;
    IShellItem *item = NULL;
    KNOWNFOLDERID *ids = NULL, id;
    KNOWNFOLDER_DEFINITION d;
    KF_CATEGORY k;
    WCHAR *p = NULL, *q = NULL, unten[MAX_PATH];
    UINT n = 0, namen = 0;
    int csidl = 0;
    PRUEFE(CoCreateInstance(&CLSID_KnownFolderManager, NULL, CLSCTX_INPROC_SERVER, &IID_IKnownFolderManager, (void **)&m) == S_OK && m);
    if (!m) return;
    PRUEFE(IKnownFolderManager_GetFolderIds(m, &ids, &n) == S_OK && n > 40);
    for (UINT i = 0; i < n; i++) {
        PRUEFE(IKnownFolderManager_GetFolder(m, &ids[i], &f) == S_OK);
        PRUEFE(IKnownFolder_GetFolderDefinition(f, &d) == S_OK && d.pszName);
        namen += d.pszName && *d.pszName;
        PRUEFE(IKnownFolder_GetPath(f, 0, &p) == S_OK && p && p[1] == ':');
        /* Elternordner und Rest ergeben zusammen wieder den Pfad */
        if (d.pszRelativePath && SHGetKnownFolderPath(&d.fidParent, 0, NULL, &q) == S_OK) {
            PRUEFE(PathCombineW(unten, q, d.pszRelativePath) && !lstrcmpiW(unten, p));
            CoTaskMemFree(q);
        }
        FreeKnownFolderDefinitionFields(&d);
        CoTaskMemFree(p);
        IKnownFolder_Release(f);
    }
    PRUEFE(namen == n);
    CoTaskMemFree(ids);

    PRUEFE(IKnownFolderManager_GetFolderByName(m, L"local appdata", &f) == S_OK);
    PRUEFE(IKnownFolder_GetId(f, &id) == S_OK && IsEqualGUID(&id, &FOLDERID_LocalAppData));
    PRUEFE(IKnownFolder_GetCategory(f, &k) == S_OK && k == KF_CATEGORY_PERUSER);
    PRUEFE(IKnownFolder_GetShellItem(f, 0, &IID_IShellItem, (void **)&item) == S_OK && item);
    if (item) IShellItem_Release(item);
    PRUEFE(IKnownFolder_GetPath(f, 0, &p) == S_OK && PathCombineW(unten, p, L"Nocta\\Tief"));
    CoTaskMemFree(p);
    IKnownFolder_Release(f);
    PRUEFE(IKnownFolderManager_FindFolderFromPath(m, unten, FFFP_EXACTMATCH, &f) != S_OK && !f);
    PRUEFE(IKnownFolderManager_FindFolderFromPath(m, unten, FFFP_NEARESTPARENTMATCH, &f) == S_OK);
    PRUEFE(IKnownFolder_GetId(f, &id) == S_OK && IsEqualGUID(&id, &FOLDERID_LocalAppData));
    IKnownFolder_Release(f);

    PRUEFE(IKnownFolderManager_FolderIdFromCsidl(m, CSIDL_FONTS, &id) == S_OK && IsEqualGUID(&id, &FOLDERID_Fonts));
    PRUEFE(IKnownFolderManager_FolderIdToCsidl(m, &FOLDERID_Fonts, &csidl) == S_OK && csidl == CSIDL_FONTS);
    PRUEFE(IKnownFolderManager_GetFolder(m, &IID_IUnknown, &f) == HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND) && !f);
    PRUEFE(IKnownFolderManager_Release(m) == 0);
}

/* ---- Netzwerkstatus ---- */
static LONG refs = 1;
static HRESULT WINAPI s_qi(INetworkListManagerEvents *t, REFIID i, void **o) {
    *o = NULL;
    if (!IsEqualGUID(i, &IID_IUnknown) && !IsEqualGUID(i, &IID_INetworkListManagerEvents)) return E_NOINTERFACE;
    *o = t, refs++;
    return S_OK;
}
static ULONG WINAPI s_add(INetworkListManagerEvents *t) { (void)t; return ++refs; }
static ULONG WINAPI s_rel(INetworkListManagerEvents *t) { (void)t; return --refs; }
static HRESULT WINAPI s_changed(INetworkListManagerEvents *t, NLM_CONNECTIVITY c) { (void)t; (void)c; return S_OK; }
static INetworkListManagerEventsVtbl s_vt = {s_qi, s_add, s_rel, s_changed};
static INetworkListManagerEvents sink = {&s_vt};

static void netz(void) {
    INetworkListManager *m = NULL;
    PRUEFE(CoCreateInstance(&CLSID_NetworkListManager, NULL, CLSCTX_ALL, &IID_INetworkListManager, (void **)&m) == S_OK && m);
    if (!m) return;
    VARIANT_BOOL inet = 5, any = 5, b = 5;
    NLM_CONNECTIVITY c = 0x7777, one;
    PRUEFE(INetworkListManager_IsConnectedToInternet(m, &inet) == S_OK && (inet == VARIANT_TRUE || inet == VARIANT_FALSE));
    PRUEFE(INetworkListManager_IsConnected(m, &any) == S_OK && (any || !inet));
    PRUEFE(INetworkListManager_GetConnectivity(m, &c) == S_OK && !(c & ~0x773));
    PRUEFE((inet != 0) == ((c & 0x440) != 0) && (any != 0) == (c != 0));

    IEnumNetworks *en = NULL;
    INetwork *n = NULL, *same = NULL;
    ULONG got = 9, count = 0;
    PRUEFE(INetworkListManager_GetNetworks(m, NLM_ENUM_NETWORK_CONNECTED, &en) == S_OK && en);
    while (IEnumNetworks_Next(en, 1, &n, &got) == S_OK) {
        GUID id, cid, ad;
        BSTR name = NULL;
        INetworkConnection *k = NULL, *k2 = NULL;
        IEnumNetworkConnections *ek = NULL;
        count++;
        PRUEFE(got == 1 && INetwork_GetNetworkId(n, &id) == S_OK && INetwork_GetName(n, &name) == S_OK && SysStringLen(name) > 0);
        PRUEFE(INetwork_get_IsConnected(n, &b) == S_OK && b == VARIANT_TRUE);
        PRUEFE(INetwork_GetConnectivity(n, &one) == S_OK && one && (one & ~c) == 0);
        PRUEFE(INetwork_SetName(n, name) == E_ACCESSDENIED);
        SysFreeString(name);
        /* GUID als Wert übergeben: 32 Bit legt sie auf den Stapel */
        PRUEFE(INetworkListManager_GetNetwork(m, id, &same) == S_OK && same);
        if (same) INetwork_Release(same), same = NULL;
        PRUEFE(INetwork_GetNetworkConnections(n, &ek) == S_OK && IEnumNetworkConnections_Next(ek, 1, &k, NULL) == S_OK);
        PRUEFE(INetworkConnection_GetConnectionId(k, &cid) == S_OK && INetworkConnection_GetAdapterId(k, &ad) == S_OK);
        PRUEFE(!IsEqualGUID(&id, &cid) && !IsEqualGUID(&cid, &ad));
        PRUEFE(INetworkListManager_GetNetworkConnection(m, cid, &k2) == S_OK && k2);
        if (k2) INetworkConnection_Release(k2);
        INetworkConnection_Release(k);
        IEnumNetworkConnections_Release(ek);
        INetwork_Release(n);
    }
    PRUEFE(got == 0 && n == NULL && (count > 0) == (any != 0));
    PRUEFE(IEnumNetworks_Reset(en) == S_OK && IEnumNetworks_Skip(en, count) == S_OK && IEnumNetworks_Skip(en, 1) == S_FALSE);
    IEnumNetworks_Release(en);
    PRUEFE(INetworkListManager_GetNetwork(m, CLSID_NetworkListManager, &same) == HRESULT_FROM_WIN32(ERROR_NOT_FOUND) && !same);

    INetworkCostManager *cm = NULL;
    DWORD cost = 9;
    NLM_DATAPLAN_STATUS plan;
    PRUEFE(INetworkListManager_QueryInterface(m, &IID_INetworkCostManager, (void **)&cm) == S_OK);
    PRUEFE(INetworkCostManager_GetCost(cm, &cost, NULL) == S_OK && cost == NLM_CONNECTION_COST_UNKNOWN);
    PRUEFE(INetworkCostManager_GetDataPlanStatus(cm, &plan, NULL) == S_OK && plan.DataLimitInMegabytes == ~0u &&
           plan.UsageData.UsageInMegabytes == ~0u && plan.MaxTransferSizeInMegabytes == ~0u && plan.Reserved == 0);
    INetworkCostManager_Release(cm);

    IConnectionPointContainer *pc = NULL;
    IConnectionPoint *p = NULL, *none = (void *)1;
    DWORD cookie = 0;
    PRUEFE(INetworkListManager_QueryInterface(m, &IID_IConnectionPointContainer, (void **)&pc) == S_OK);
    PRUEFE(IConnectionPointContainer_FindConnectionPoint(pc, &IID_IUnknown, &none) == CONNECT_E_NOCONNECTION && !none);
    PRUEFE(IConnectionPointContainer_FindConnectionPoint(pc, &IID_INetworkListManagerEvents, &p) == S_OK && p);
    PRUEFE(IConnectionPoint_Advise(p, (IUnknown *)&sink, &cookie) == S_OK && cookie && refs == 2);
    PRUEFE(IConnectionPoint_Unadvise(p, cookie) == S_OK && refs == 1);
    PRUEFE(IConnectionPoint_Unadvise(p, cookie) == CONNECT_E_NOCONNECTION);
    IConnectionPoint_Release(p);
    IConnectionPointContainer_Release(pc);
    PRUEFE(INetworkListManager_Release(m) == 0);
    printf("netz=%s\n", fehler ? "FEHLER" : "ok");
}

/* ---- Laufende Objekte: Moniker mit einer Zahl als Namen ---- */
typedef struct { IMonikerVtbl *vt; LONG refs; int id; } Mon;
static HRESULT WINAPI m_qi(IMoniker *t, REFIID i, void **o) { (void)i; ((Mon *)t)->refs++; *o = t; return S_OK; }
static ULONG WINAPI m_add(IMoniker *t) { return ++((Mon *)t)->refs; }
static ULONG WINAPI m_rel(IMoniker *t) { return --((Mon *)t)->refs; }
static HRESULT WINAPI m_equal(IMoniker *t, IMoniker *o) { return ((Mon *)t)->id == ((Mon *)o)->id ? S_OK : S_FALSE; }

static void objekte(void) {
    IMonikerVtbl vt = {0};
    vt.QueryInterface = m_qi, vt.AddRef = m_add, vt.Release = m_rel, vt.IsEqual = m_equal;
    Mon a = {&vt, 1, 1}, a2 = {&vt, 1, 1}, b = {&vt, 1, 2}, obj = {&vt, 1, 99};
    IRunningObjectTable *rot = NULL, *rot2 = NULL;
    IEnumMoniker *en = NULL;
    IMoniker *list[4];
    IUnknown *found = NULL;
    DWORD c1 = 0, c2 = 0;
    ULONG got = 0;
    FILETIME t1 = {5, 6}, t2 = {0, 0};
    PRUEFE(GetRunningObjectTable(0, &rot) == S_OK && GetRunningObjectTable(0, &rot2) == S_OK && rot == rot2);
    PRUEFE(GetRunningObjectTable(1, &rot2) == E_INVALIDARG);
    PRUEFE(IRunningObjectTable_IsRunning(rot, (IMoniker *)&a) == S_FALSE);
    PRUEFE(IRunningObjectTable_Register(rot, ROTFLAGS_REGISTRATIONKEEPSALIVE, (IUnknown *)&obj, (IMoniker *)&a, &c1) == S_OK && obj.refs == 2);
    PRUEFE(IRunningObjectTable_Register(rot, 0, (IUnknown *)&obj, (IMoniker *)&a2, &c2) == MK_S_MONIKERALREADYREGISTERED && obj.refs == 2);
    PRUEFE(c1 && c2 && c1 != c2 && IRunningObjectTable_IsRunning(rot, (IMoniker *)&a2) == S_OK);
    PRUEFE(IRunningObjectTable_GetObject(rot, (IMoniker *)&a2, &found) == S_OK && found == (IUnknown *)&obj && obj.refs == 3);
    obj.refs--;
    PRUEFE(IRunningObjectTable_GetObject(rot, (IMoniker *)&b, &found) == MK_E_UNAVAILABLE && !found);
    PRUEFE(IRunningObjectTable_NoteChangeTime(rot, c1, &t1) == S_OK);
    PRUEFE(IRunningObjectTable_GetTimeOfLastChange(rot, (IMoniker *)&a, &t2) == S_OK && t2.dwLowDateTime == 5 && t2.dwHighDateTime == 6);
    PRUEFE(IRunningObjectTable_EnumRunning(rot, &en) == S_OK && IEnumMoniker_Next(en, 4, list, &got) == S_FALSE && got == 2);
    for (ULONG i = 0; i < got; i++) IMoniker_Release(list[i]);
    IEnumMoniker_Release(en);
    PRUEFE(IRunningObjectTable_Revoke(rot, c1) == S_OK && IRunningObjectTable_Revoke(rot, c2) == S_OK);
    PRUEFE(IRunningObjectTable_Revoke(rot, c1) == E_INVALIDARG);
    PRUEFE(obj.refs == 1 && a.refs == 1 && a2.refs == 1);

    // Eigene Kennung aus Trennzeichen und Name
    IMoniker *m1 = NULL, *m2 = NULL, *m3 = NULL, *prefix = NULL;
    IBindCtx *none = NULL;
    LPOLESTR shown = NULL;
    DWORD h1 = 0, h2 = 0, kind = 0;
    PRUEFE(CreateItemMoniker(L"!", L"Nocta", &m1) == S_OK && CreateItemMoniker(L"!", L"NOCTA", &m2) == S_OK);
    PRUEFE(CreateItemMoniker(L"!", L"anders", &m3) == S_OK);
    PRUEFE(IMoniker_IsEqual(m1, m2) == S_OK && IMoniker_IsEqual(m1, m3) == S_FALSE);
    PRUEFE(IMoniker_Hash(m1, &h1) == S_OK && IMoniker_Hash(m2, &h2) == S_OK && h1 == h2);
    PRUEFE(IMoniker_IsSystemMoniker(m1, &kind) == S_OK && kind == MKSYS_ITEMMONIKER);
    PRUEFE(IMoniker_GetDisplayName(m1, none, NULL, &shown) == S_OK && !wcscmp(shown, L"!Nocta"));
    CoTaskMemFree(shown);
    PRUEFE(IMoniker_CommonPrefixWith(m1, m2, &prefix) == MK_S_US && prefix == m1);
    IMoniker_Release(prefix);
    PRUEFE(IMoniker_CommonPrefixWith(m1, m3, &prefix) == MK_E_NOPREFIX && !prefix);
    PRUEFE(IMoniker_IsRunning(m1, none, NULL, NULL) == S_FALSE && IMoniker_IsRunning(m1, none, NULL, m2) == S_OK);
    PRUEFE(IRunningObjectTable_Register(rot, 0, (IUnknown *)&obj, m1, &c1) == S_OK);
    PRUEFE(IMoniker_IsRunning(m2, none, NULL, NULL) == S_OK && IMoniker_IsRunning(m3, none, NULL, NULL) == S_FALSE);
    PRUEFE(IRunningObjectTable_Revoke(rot, c1) == S_OK);
    PRUEFE(IMoniker_Release(m1) == 0 && IMoniker_Release(m2) == 0 && IMoniker_Release(m3) == 0);

    float f = 0;
    PRUEFE(VarR4FromStr(L" 2.5 ", LOCALE_INVARIANT, 0, &f) == S_OK && f == 2.5f);
    PRUEFE(VarR4FromStr(L"zwei", LOCALE_INVARIANT, 0, &f) == DISP_E_TYPEMISMATCH);
    PRUEFE(VarR4FromStr(L"1e300", LOCALE_INVARIANT, 0, &f) == DISP_E_OVERFLOW);

    CLSID cls;
    PRUEFE(CoGetPSClsid(&IID_IEnumMoniker, &cls) == REGDB_E_IIDNOTREG);
    PRUEFE(CoRegisterPSClsid(&IID_IEnumMoniker, &CLSID_NetworkListManager) == S_OK);
    PRUEFE(CoGetPSClsid(&IID_IEnumMoniker, &cls) == S_OK && IsEqualGUID(&cls, &CLSID_NetworkListManager));
    printf("objekte=%s\n", fehler ? "FEHLER" : "ok");
}

/* ---- GDI+ (Flachschnittstelle) ---- */
typedef struct { UINT32 v; void *cb; BOOL a, b; } GpStartupInput;
int WINAPI GdiplusStartup(ULONG_PTR *, const GpStartupInput *, void *);
void WINAPI GdiplusShutdown(ULONG_PTR);
int WINAPI GdipCreateBitmapFromScan0(INT, INT, INT, INT, BYTE *, void **);
int WINAPI GdipGetImageGraphicsContext(void *, void **);
int WINAPI GdipCreateSolidFill(DWORD, void **);
int WINAPI GdipFillRectangle(void *, void *, float, float, float, float);
int WINAPI GdipDrawRectangleI(void *, void *, INT, INT, INT, INT);
int WINAPI GdipCreatePen1(DWORD, float, int, void **);
int WINAPI GdipCreatePen2(void *, float, int, void **);
int WINAPI GdipSetPenStartCap(void *, int);
int WINAPI GdipSetPenEndCap(void *, int);
int WINAPI GdipDrawLineI(void *, void *, INT, INT, INT, INT);
int WINAPI GdipDrawLinesI(void *, void *, const POINT *, INT);
int WINAPI GdipSetSmoothingMode(void *, int);
int WINAPI GdipGetSmoothingMode(void *, int *);
int WINAPI GdipGetDC(void *, HDC *);
int WINAPI GdipReleaseDC(void *, HDC);
int WINAPI GdipDrawImage(void *, void *, float, float);
int WINAPI GdipCreatePath(int, void **);
int WINAPI GdipAddPathLine(void *, float, float, float, float);
int WINAPI GdipAddPathArc(void *, float, float, float, float, float, float);
int WINAPI GdipClosePathFigure(void *);
int WINAPI GdipFillPath(void *, void *, void *);
int WINAPI GdipDisposeImage(void *);
int WINAPI GdipDeleteGraphics(void *);

static DWORD px[40 * 40];
#define PX(x, y) px[(y) * 40 + (x)]
static void gdiplus(void) {
    GpStartupInput in = {1, NULL, FALSE, FALSE};
    ULONG_PTR tok;
    void *bmp, *g, *red, *pen, *path, *g2, *bmp2;
    HDC dc = NULL, dc2;
    int mode = 9;
    PRUEFE(GdiplusStartup(&tok, &in, NULL) == 0);
    PRUEFE(GdipCreateBitmapFromScan0(40, 40, 160, 0x26200A, (BYTE *)px, &bmp) == 0 && GdipGetImageGraphicsContext(bmp, &g) == 0);
    PRUEFE(GdipCreateSolidFill(0xFFFF0000, &red) == 0 && GdipCreatePen2(red, 4, 2, &pen) == 0);
    PRUEFE(GdipSetSmoothingMode(g, 2) == 0 && GdipGetSmoothingMode(g, &mode) == 0 && mode == 4);
    PRUEFE(GdipSetSmoothingMode(g, 3) == 0);

    /* Linienenden: flach endet bei x = 10, Quadrat und Halbkreis reichen zwei Pixel weiter */
    GdipDrawLineI(g, pen, 10, 5, 20, 5);
    PRUEFE(PX(11, 5) == 0xFFFF0000 && PX(8, 5) == 0 && PX(22, 5) == 0);
    PRUEFE(GdipSetPenStartCap(pen, 1) == 0 && GdipSetPenEndCap(pen, 2) == 0);
    GdipDrawLineI(g, pen, 10, 15, 20, 15);
    PRUEFE(PX(9, 15) == 0xFFFF0000 && PX(9, 14) == 0xFFFF0000 && PX(21, 15) == 0xFFFF0000);
    PRUEFE(PX(9, 13) == 0xFFFF0000 && PX(22, 13) == 0);
    /* Knick: am Gelenk darf kein Loch bleiben */
    POINT eck[3] = {{10, 25}, {20, 25}, {20, 35}};
    PRUEFE(GdipDrawLinesI(g, pen, eck, 3) == 0);
    for (int x = 19; x <= 21; x++) PRUEFE(PX(x, 25) == 0xFFFF0000);

    /* Gerätekontext eines Bildes: GDI malt hinein, bis dahin ist der Grafikkontext gesperrt */
    PRUEFE(GdipGetDC(g, &dc) == 0 && dc);
    PRUEFE(GdipGetDC(g, &dc2) == 4 && GdipFillRectangle(g, red, 0, 0, 1, 1) == 4);
    RECT r = {30, 30, 34, 34};
    HBRUSH blue = CreateSolidBrush(RGB(0, 0, 255));
    FillRect(dc, &r, blue);
    DeleteObject(blue);
    PRUEFE(GdipReleaseDC(g, (HDC)0x1234) == 2 && GdipReleaseDC(g, dc) == 0 && GdipReleaseDC(g, dc) == 2);
    PRUEFE(PX(31, 31) == 0xFF0000FF && PX(35, 31) == 0 && PX(11, 5) == 0xFFFF0000);

    PRUEFE(GdipCreatePath(0, &path) == 0 && GdipAddPathLine(path, 30, 2, 38, 2) == 0);
    PRUEFE(GdipAddPathArc(path, 30, -2, 8, 8, 0, 180) == 0 && GdipClosePathFigure(path) == 0 && GdipFillPath(g, red, path) == 0);
    PRUEFE(PX(34, 4) == 0xFFFF0000 && PX(30, 6) == 0);

    PRUEFE(GdipCreateBitmapFromScan0(40, 40, 0, 0x26200A, NULL, &bmp2) == 0 && GdipGetImageGraphicsContext(bmp2, &g2) == 0);
    PRUEFE(GdipFillRectangle(g2, red, 0, 0, 2, 2) == 0 && GdipDrawImage(g, bmp2, 0, 36) == 0 && PX(1, 37) == 0xFFFF0000 && PX(3, 37) == 0);
    GdipDeleteGraphics(g);
    GdipDisposeImage(bmp);
    GdiplusShutdown(tok);
    printf("gdiplus=%s\n", fehler ? "FEHLER" : "ok");
}

/* ---- Kleine Helfer ---- */
static DWORD WINAPI warten(void *e) { return WaitForSingleObject(e, 5000); }

typedef struct { DWORD geraet, herkunft; } Quelle;

static void kleines(void) {
    WCHAR p[MAX_PATH] = L"C:\\Ordner\\Datei.txt", unc[MAX_PATH] = L"\\\\server\\teil\\x", rel[MAX_PATH] = L"a\\b";
    PRUEFE(PathStripToRootW(p) && !lstrcmpW(p, L"C:\\"));
    PRUEFE(PathStripToRootW(unc) && !PathStripToRootW(rel) && !rel[0]);
    PRUEFE(_wtol(L" -42x") == -42);

    HANDLE e = CreateEventW(NULL, TRUE, FALSE, NULL), t = CreateThread(NULL, 0, warten, e, 0, NULL);
    DWORD code = 9;
    /* Der Thread wartet nicht unbedingt schon beim ersten Mal */
    for (int i = 0; i < 100 && WaitForSingleObject(t, 20) == WAIT_TIMEOUT; i++) PRUEFE(PulseEvent(e));
    PRUEFE(GetExitCodeThread(t, &code) && code == WAIT_OBJECT_0 && WaitForSingleObject(e, 0) == WAIT_TIMEOUT);

    HKEY a, b, k;
    DWORD v = 7, n = sizeof v;
    RegDeleteTreeW(HKEY_CURRENT_USER, L"Software\\NoctaBausteine");
    PRUEFE(!RegCreateKeyExW(HKEY_CURRENT_USER, L"Software\\NoctaBausteine\\Von\\Tief\\Unten", 0, NULL, 0, KEY_ALL_ACCESS, NULL, &k, NULL));
    PRUEFE(!RegSetValueExW(k, L"Zahl", 0, REG_DWORD, (BYTE *)&v, 4) && !RegCloseKey(k));
    PRUEFE(!RegCreateKeyExW(HKEY_CURRENT_USER, L"Software\\NoctaBausteine\\Nach", 0, NULL, 0, KEY_ALL_ACCESS, NULL, &b, NULL));
    PRUEFE(!RegOpenKeyExW(HKEY_CURRENT_USER, L"Software\\NoctaBausteine", 0, KEY_READ, &a));
    PRUEFE(!SHCopyKeyW(a, L"Von", b, 0));
    v = 0;
    PRUEFE(!RegGetValueW(b, L"Tief\\Unten", L"Zahl", RRF_RT_REG_DWORD, NULL, &v, &n) && v == 7);
    PRUEFE(SHCopyKeyW(a, L"Fehlt", b, 0) == ERROR_FILE_NOT_FOUND);
    RegCloseKey(a), RegCloseKey(b);
    RegDeleteTreeW(HKEY_CURRENT_USER, L"Software\\NoctaBausteine");

    ordner();
    PIDLIST_ABSOLUTE id = NULL;
    WCHAR *want = NULL, have[MAX_PATH] = L"";
    PRUEFE(SHGetKnownFolderIDList(&FOLDERID_RoamingAppData, 0, NULL, &id) == S_OK && SHGetPathFromIDListW(id, have));
    PRUEFE(SHGetKnownFolderPath(&FOLDERID_RoamingAppData, 0, NULL, &want) == S_OK && !lstrcmpiW(want, have));
    IShellItem *item = NULL;
    PRUEFE(SHCreateItemFromIDList(id, &IID_IShellItem, (void **)&item) == S_OK && item);
    CoTaskMemFree(want), want = NULL;
    PRUEFE(item && IShellItem_GetDisplayName(item, SIGDN_FILESYSPATH, &want) == S_OK && !lstrcmpiW(want, have));
    if (item) IShellItem_Release(item);
    CoTaskMemFree(id), CoTaskMemFree(want);

    HMODULE u = GetModuleHandleW(L"user32");
    BOOL(WINAPI * src)(Quelle *) = (void *)GetProcAddress(u, "GetCurrentInputMessageSource");
    BOOL(WINAPI * rot)(DWORD *) = (void *)GetProcAddress(u, "GetAutoRotationState");
    Quelle q = {9, 9};
    DWORD ar = 9;
    PRUEFE(src && src(&q) && q.geraet == 0 && q.herkunft == 0 && !src(NULL));
    PRUEFE(rot && rot(&ar) && ar == 0x20);
    PRUEFE(GetSystemPaletteUse(NULL) == SYSPAL_ERROR);
    printf("kleines=%s\n", fehler ? "FEHLER" : "ok");
}

/* Eigenes RichEdit: voller Pfad als Argument, geladen wird es statt des eingebauten */
static void richedit(const WCHAR *path) {
    HMODULE builtin = LoadLibraryW(L"C:\\Windows\\System32\\riched20.dll");
    PRUEFE(builtin && !GetProcAddress(builtin, "EigeneFassung"));
    HMODULE own = LoadLibraryW(path);
    PRUEFE(own && own != builtin);
    int(__cdecl * f)(void) = (void *)GetProcAddress(own, "EigeneFassung");
    PRUEFE(f && f() == 4711 && GetModuleHandleW(L"riched20.dll") == own);
    printf("richedit=%s\n", fehler ? "FEHLER" : "ok");
}

/* TerminateProcess am eigenen Prozess: sofort zu Ende, ohne atexit und ohne Abmeldung der DLLs */
static void zu_spaet(void) { ExitProcess(99); }
static void ende(WCHAR *self) {
    WCHAR cmd[2 * MAX_PATH];
    STARTUPINFOW si = {sizeof si};
    PROCESS_INFORMATION pi;
    DWORD code = 0;
    wsprintfW(cmd, L"\"%s\" ende", self);
    PRUEFE(CreateProcessW(NULL, cmd, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi));
    PRUEFE(WaitForSingleObject(pi.hProcess, 20000) == WAIT_OBJECT_0 && GetExitCodeProcess(pi.hProcess, &code) && code == 23);
    printf("ende=%s\n", fehler ? "FEHLER" : "ok");
}

int wmain(int argc, WCHAR **argv) {
    if (argc > 1 && !lstrcmpW(argv[1], L"ende")) {
        atexit(zu_spaet);
        TerminateProcess(GetCurrentProcess(), 23);
    }
    CoInitialize(NULL);
    netz();
    objekte();
    gdiplus();
    kleines();
    if (argc > 1) richedit(argv[1]);
    WCHAR self[MAX_PATH];
    GetModuleFileNameW(NULL, self, MAX_PATH);
    ende(self);
    CoUninitialize();
    printf("fertig\n");
    return fehler;
}
#endif
