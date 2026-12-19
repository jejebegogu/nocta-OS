/* Listenansicht und Kopfzeile (SysListView32, SysHeader32): Spalten über die Kopfzeile,
 * LPSTR_TEXTCALLBACK mit LVN_GETDISPINFO, Sortieren, virtuelle Liste (LVS_OWNERDATA),
 * Trefferprüfung, Klick und Breite ziehen am Kopf, Bildliste, Kontrollkästchen, Suche,
 * Tastatur, Löschen; dazu, was der WinMerge-Ordnervergleich sonst braucht: CreateDC für den
 * Bildschirm, StrCmpLogicalW, propsys (Eigenschaftsnamen, Beschreibung, Formatierung,
 * Vergleich). Läuft als 64- und als 32-Bit-Programm. */
#define _WIN32_WINNT 0x0A00
#define COBJMACROS
#include <windows.h>
#include <commctrl.h>
#include <shlwapi.h>
#include <propsys.h>
#include <propvarutil.h>
#include <stdio.h>
#include <string.h>
#include <wchar.h>

static int fehler = 0;
#define PRUEFE(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s\n", __LINE__, #c); fehler = 1; } } while (0)

static int dispinfo = 0, spaltenklick = -1, kopfklick = 0, endtrack = 0, geaendert_alle = 0;
static int cachehint = 0, tasten = 0, geloescht = 0, eingefuegt = 0, odfind = 0, kontext = 0;
static WCHAR puffer[64];

/* swprintf ohne msvcrt-Breitzeichen-Ausgabe: ASCII formatieren und verbreitern */
static void wfmt(WCHAR *out, int n, const char *f, int a, int b) {
    char tmp[64];
    snprintf(tmp, sizeof tmp, f, a, b);
    int k = 0;
    for (; tmp[k] && k < n - 1; k++) out[k] = (WCHAR)(unsigned char)tmp[k];
    out[k] = 0;
}

static LRESULT CALLBACK eltern_proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_CONTEXTMENU) kontext++;
    if (m == WM_NOTIFY) {
        NMHDR *n = (NMHDR *)l;
        switch (n->code) {
        case LVN_GETDISPINFOW: {
            NMLVDISPINFOW *d = (NMLVDISPINFOW *)l;
            dispinfo++;
            if (d->item.mask & LVIF_TEXT) {
                wfmt(puffer, 64, "Zeile %d/%d", d->item.iItem, d->item.iSubItem);
                d->item.pszText = puffer; /* eigener Text statt Kopie (laut Doku erlaubt) */
            }
            if (d->item.mask & LVIF_IMAGE) d->item.iImage = d->item.iItem % 2;
            return 0;
        }
        case LVN_COLUMNCLICK: spaltenklick = ((NMLISTVIEW *)l)->iSubItem; return 0;
        case HDN_ITEMCLICKW: kopfklick++; return 0;
        case HDN_ENDTRACKW: endtrack++; return 0;
        case LVN_ITEMCHANGED:
            if (((NMLISTVIEW *)l)->iItem == -1) geaendert_alle++;
            return 0;
        case LVN_ODCACHEHINT: cachehint++; return 0;
        case LVN_KEYDOWN: tasten++; return 0;
        case LVN_DELETEITEM: geloescht++; return 0;
        case LVN_INSERTITEM: eingefuegt++; return 0;
        case LVN_ODFINDITEMW: {
            NMLVFINDITEMW *f = (NMLVFINDITEMW *)l;
            odfind++;
            if ((f->lvfi.flags & LVFI_STRING) && wcscmp(f->lvfi.psz, L"Zeile 42/0") == 0) return 42;
            return -1;
        }
        }
    }
    return DefWindowProcW(h, m, w, l);
}

static int CALLBACK absteigend(LPARAM a, LPARAM b, LPARAM sort) {
    PRUEFE(sort == 77);
    return (int)(b - a);
}

static void text(HWND lv, int item, int sub, WCHAR *out, int n) {
    LVITEMW it = {0};
    it.iSubItem = sub;
    it.pszText = out;
    it.cchTextMax = n;
    SendMessageW(lv, LVM_GETITEMTEXTW, item, (LPARAM)&it);
}

static void bericht(HWND eltern) {
    HWND lv = CreateWindowExW(0, WC_LISTVIEWW, L"", WS_CHILD | WS_VISIBLE | LVS_REPORT, 0, 0, 400, 200, eltern, (HMENU)7, 0, 0);
    PRUEFE(lv != 0);
    HWND hdr = (HWND)SendMessageW(lv, LVM_GETHEADER, 0, 0);
    PRUEFE(hdr != 0);
    WCHAR cls[32] = {0};
    GetClassNameW(hdr, cls, 32);
    PRUEFE(_wcsicmp(cls, L"SysHeader32") == 0);

    const WCHAR *namen[] = {L"Name", L"Größe", L"Datum"};
    for (int k = 0; k < 3; k++) {
        LVCOLUMNW c = {0};
        c.mask = LVCF_TEXT | LVCF_WIDTH | LVCF_SUBITEM | LVCF_FMT;
        c.pszText = (WCHAR *)namen[k];
        c.cx = 100 + k * 10;
        c.iSubItem = k;
        c.fmt = k == 1 ? LVCFMT_RIGHT : LVCFMT_LEFT;
        PRUEFE(SendMessageW(lv, LVM_INSERTCOLUMNW, k, (LPARAM)&c) == k);
    }
    PRUEFE(SendMessageW(hdr, HDM_GETITEMCOUNT, 0, 0) == 3);
    WCHAR t[64];
    LVCOLUMNW c = {0};
    c.mask = LVCF_TEXT | LVCF_WIDTH | LVCF_FMT;
    c.pszText = t;
    c.cchTextMax = 64;
    PRUEFE(SendMessageW(lv, LVM_GETCOLUMNW, 1, (LPARAM)&c));
    PRUEFE(wcscmp(t, L"Größe") == 0 && c.cx == 110 && (c.fmt & LVCFMT_JUSTIFYMASK) == LVCFMT_RIGHT);
    /* Kopf direkt abfragen und Sortierpfeil setzen */
    HDITEMW hi = {0};
    hi.mask = HDI_TEXT | HDI_WIDTH | HDI_FORMAT;
    hi.pszText = t;
    hi.cchTextMax = 64;
    PRUEFE(SendMessageW(hdr, HDM_GETITEMW, 2, (LPARAM)&hi) && wcscmp(t, L"Datum") == 0 && hi.cxy == 120);
    hi.mask = HDI_FORMAT;
    hi.fmt = HDF_STRING | HDF_SORTUP;
    PRUEFE(SendMessageW(hdr, HDM_SETITEMW, 0, (LPARAM)&hi));
    hi.fmt = 0;
    SendMessageW(hdr, HDM_GETITEMW, 0, (LPARAM)&hi);
    PRUEFE(hi.fmt & HDF_SORTUP);
    /* Reihenfolge */
    int ord[3] = {2, 0, 1}, back[3] = {0};
    PRUEFE(SendMessageW(lv, LVM_SETCOLUMNORDERARRAY, 3, (LPARAM)ord));
    PRUEFE(SendMessageW(lv, LVM_GETCOLUMNORDERARRAY, 3, (LPARAM)back) && back[0] == 2 && back[1] == 0 && back[2] == 1);
    int normal[3] = {0, 1, 2};
    SendMessageW(lv, LVM_SETCOLUMNORDERARRAY, 3, (LPARAM)normal);
    /* HDM_LAYOUT */
    RECT rc = {0, 0, 400, 200};
    WINDOWPOS wpos = {0};
    HDLAYOUT hl = {&rc, &wpos};
    PRUEFE(SendMessageW(hdr, HDM_LAYOUT, 0, (LPARAM)&hl));
    PRUEFE(wpos.hwnd == hdr && wpos.cx == 400 && wpos.cy > 10 && rc.top == wpos.cy);

    /* Elemente: Text, Rückfrage-Text in Spalte 2, lParam */
    for (int k = 0; k < 5; k++) {
        LVITEMW it = {0};
        WCHAR name[16];
        wfmt(name, 16, "Datei %d", k, 0);
        it.mask = LVIF_TEXT | LVIF_PARAM;
        it.iItem = k;
        it.pszText = name;
        it.lParam = k * 10;
        PRUEFE(SendMessageW(lv, LVM_INSERTITEMW, 0, (LPARAM)&it) == k);
        it.mask = LVIF_TEXT;
        it.iSubItem = 1;
        it.pszText = L"1 KB";
        SendMessageW(lv, LVM_SETITEMW, 0, (LPARAM)&it);
        it.iSubItem = 2;
        it.pszText = LPSTR_TEXTCALLBACKW;
        SendMessageW(lv, LVM_SETITEMW, 0, (LPARAM)&it);
    }
    PRUEFE(eingefuegt == 5);
    text(lv, 3, 0, t, 64);
    PRUEFE(wcscmp(t, L"Datei 3") == 0);
    int vorher = dispinfo;
    text(lv, 3, 2, t, 64);
    PRUEFE(dispinfo == vorher + 1 && wcscmp(t, L"Zeile 3/2") == 0);
    text(lv, 3, 1, t, 64);
    PRUEFE(wcscmp(t, L"1 KB") == 0);

    /* Sortieren nach lParam, absteigend */
    PRUEFE(SendMessageW(lv, LVM_SORTITEMS, 77, (LPARAM)absteigend));
    text(lv, 0, 0, t, 64);
    PRUEFE(wcscmp(t, L"Datei 4") == 0);
    LVITEMW it = {0};
    it.mask = LVIF_PARAM;
    it.iItem = 4;
    SendMessageW(lv, LVM_GETITEMW, 0, (LPARAM)&it);
    PRUEFE(it.lParam == 0);

    /* Suche */
    LVFINDINFOW fi = {0};
    fi.flags = LVFI_STRING | LVFI_PARTIAL;
    fi.psz = L"datei 2";
    PRUEFE(SendMessageW(lv, LVM_FINDITEMW, -1, (LPARAM)&fi) == 2);
    fi.flags = LVFI_PARAM;
    fi.lParam = 30;
    PRUEFE(SendMessageW(lv, LVM_FINDITEMW, -1, (LPARAM)&fi) == 1);

    /* Rechtecke und Trefferprüfung */
    RECT r = {0};
    r.left = LVIR_BOUNDS;
    PRUEFE(SendMessageW(lv, LVM_GETITEMRECT, 1, (LPARAM)&r));
    PRUEFE(r.bottom > r.top && r.top > 0);
    RECT sr = {0};
    sr.top = 1;
    sr.left = LVIR_BOUNDS;
    PRUEFE(SendMessageW(lv, LVM_GETSUBITEMRECT, 1, (LPARAM)&sr) && sr.left == 100 && sr.right == 210);
    LVHITTESTINFO ht = {0};
    ht.pt.x = 150;
    ht.pt.y = (r.top + r.bottom) / 2;
    PRUEFE(SendMessageW(lv, LVM_SUBITEMHITTEST, 0, (LPARAM)&ht) == 1 && ht.iItem == 1 && ht.iSubItem == 1);

    /* Klick auf den Kopf der zweiten Spalte */
    SendMessageW(hdr, WM_LBUTTONDOWN, MK_LBUTTON, MAKELPARAM(150, 5));
    SendMessageW(hdr, WM_LBUTTONUP, 0, MAKELPARAM(150, 5));
    PRUEFE(kopfklick == 1 && spaltenklick == 1);
    /* Breite der ersten Spalte am Trenner ziehen: 100 → 130 */
    SendMessageW(hdr, WM_LBUTTONDOWN, MK_LBUTTON, MAKELPARAM(99, 5));
    SendMessageW(hdr, WM_MOUSEMOVE, MK_LBUTTON, MAKELPARAM(129, 5));
    SendMessageW(hdr, WM_LBUTTONUP, 0, MAKELPARAM(129, 5));
    PRUEFE(endtrack == 1);
    PRUEFE(SendMessageW(lv, LVM_GETCOLUMNWIDTH, 0, 0) == 130);

    /* Auswahl, Tastatur, Kontextmenü */
    ListView_SetItemState(lv, 0, LVIS_SELECTED | LVIS_FOCUSED, LVIS_SELECTED | LVIS_FOCUSED);
    SendMessageW(lv, WM_KEYDOWN, VK_DOWN, 0);
    PRUEFE(tasten == 1);
    PRUEFE(SendMessageW(lv, LVM_GETNEXTITEM, -1, LVNI_FOCUSED) == 1);
    PRUEFE(SendMessageW(lv, LVM_GETSELECTEDCOUNT, 0, 0) == 1);
    PRUEFE(SendMessageW(lv, LVM_GETNEXTITEM, -1, LVNI_SELECTED) == 1);
    SendMessageW(lv, WM_RBUTTONDOWN, MK_RBUTTON, MAKELPARAM(20, (r.top + r.bottom) / 2));
    PRUEFE(kontext == 1);

    /* Bildliste */
    HIMAGELIST il = ImageList_Create(16, 16, ILC_COLOR32, 2, 2);
    PRUEFE(SendMessageW(lv, LVM_SETIMAGELIST, LVSIL_SMALL, (LPARAM)il) == 0);
    PRUEFE((HIMAGELIST)SendMessageW(lv, LVM_GETIMAGELIST, LVSIL_SMALL, 0) == il);

    /* Kontrollkästchen */
    SendMessageW(lv, LVM_SETEXTENDEDLISTVIEWSTYLE, LVS_EX_CHECKBOXES | LVS_EX_FULLROWSELECT, LVS_EX_CHECKBOXES | LVS_EX_FULLROWSELECT);
    PRUEFE(!ListView_GetCheckState(lv, 2));
    ListView_SetCheckState(lv, 2, TRUE);
    PRUEFE(ListView_GetCheckState(lv, 2));

    /* Löschen */
    PRUEFE(SendMessageW(lv, LVM_DELETEITEM, 0, 0));
    PRUEFE(geloescht == 1 && SendMessageW(lv, LVM_GETITEMCOUNT, 0, 0) == 4);
    UpdateWindow(lv);
    DestroyWindow(lv);
    PRUEFE(geloescht == 5);
    ImageList_Destroy(il);
    printf("bericht=ok\n");
}

static void virtuell(HWND eltern) {
    HWND lv = CreateWindowExW(0, WC_LISTVIEWW, L"", WS_CHILD | WS_VISIBLE | LVS_REPORT | LVS_OWNERDATA, 0, 0, 400, 200, eltern, (HMENU)8, 0, 0);
    PRUEFE(lv != 0);
    LVCOLUMNW c = {0};
    c.mask = LVCF_TEXT | LVCF_WIDTH;
    c.pszText = L"A";
    c.cx = 150;
    SendMessageW(lv, LVM_INSERTCOLUMNW, 0, (LPARAM)&c);
    c.pszText = L"B";
    SendMessageW(lv, LVM_INSERTCOLUMNW, 1, (LPARAM)&c);
    SendMessageW(lv, LVM_SETITEMCOUNT, 100000, LVSICF_NOINVALIDATEALL);
    PRUEFE(SendMessageW(lv, LVM_GETITEMCOUNT, 0, 0) == 100000);
    WCHAR t[64];
    text(lv, 54321, 1, t, 64);
    PRUEFE(wcscmp(t, L"Zeile 54321/1") == 0);
    LVITEMW it = {0};
    it.mask = LVIF_IMAGE;
    it.iItem = 7;
    SendMessageW(lv, LVM_GETITEMW, 0, (LPARAM)&it);
    PRUEFE(it.iImage == 1);
    /* Auswahl aller: eine Meldung mit iItem = -1 */
    ListView_SetItemState(lv, -1, LVIS_SELECTED, LVIS_SELECTED);
    PRUEFE(geaendert_alle == 1);
    PRUEFE(SendMessageW(lv, LVM_GETSELECTEDCOUNT, 0, 0) == 100000);
    ListView_SetItemState(lv, -1, 0, LVIS_SELECTED);
    PRUEFE(SendMessageW(lv, LVM_GETSELECTEDCOUNT, 0, 0) == 0);
    ListView_SetItemState(lv, 99998, LVIS_SELECTED, LVIS_SELECTED);
    PRUEFE(SendMessageW(lv, LVM_GETNEXTITEM, 5, LVNI_SELECTED) == 99998);
    /* Suche über LVN_ODFINDITEM */
    LVFINDINFOW fi = {0};
    fi.flags = LVFI_STRING;
    fi.psz = L"Zeile 42/0";
    PRUEFE(SendMessageW(lv, LVM_FINDITEMW, -1, (LPARAM)&fi) == 42 && odfind == 1);
    /* Zeichnen fragt die sichtbaren Zeilen ab (LVN_ODCACHEHINT, LVN_GETDISPINFO) */
    int vorher = dispinfo;
    InvalidateRect(lv, 0, TRUE);
    UpdateWindow(lv);
    PRUEFE(cachehint >= 1 && dispinfo > vorher);
    DestroyWindow(lv);
    printf("virtuell=ok\n");
}

static void sonstiges(void) {
    HDC dc = CreateDCW(L"DISPLAY", 0, 0, 0);
    PRUEFE(dc != 0);
    DeleteDC(dc);
    PRUEFE(CreateDCW(L"WINSPOOL", L"Drucker", 0, 0) == 0);
    PRUEFE(StrCmpLogicalW(L"Datei2", L"Datei10") < 0 && StrCmpLogicalW(L"b", L"A") > 0);
    PROPERTYKEY k;
    PRUEFE(PSGetPropertyKeyFromName(L"System.Size", &k) == S_OK && k.pid == 12);
    PROPVARIANT v;
    PropVariantInit(&v);
    v.vt = VT_UI8;
    v.uhVal.QuadPart = 5000000;
    WCHAR *s = 0;
    PRUEFE(PSFormatForDisplayAlloc(&k, &v, PDFF_DEFAULT, &s) == S_OK && s && wcscmp(s, L"4.883 KB") == 0);
    CoTaskMemFree(s);
    IPropertyDescription *d = 0;
    PRUEFE(PSGetPropertyDescription(&k, &IID_IPropertyDescription, (void **)&d) == S_OK && d);
    if (d) {
        WCHAR *name = 0;
        PRUEFE(IPropertyDescription_GetCanonicalName(d, &name) == S_OK && wcscmp(name, L"System.Size") == 0);
        CoTaskMemFree(name);
        VARTYPE vt = 0;
        IPropertyDescription_GetPropertyType(d, &vt);
        PRUEFE(vt == VT_UI8);
        IPropertyDescription_Release(d);
    }
    IPropertyDescriptionList *l = 0;
    PRUEFE(PSEnumeratePropertyDescriptions(PDEF_ALL, &IID_IPropertyDescriptionList, (void **)&l) == S_OK && l);
    if (l) {
        UINT n = 0;
        IPropertyDescriptionList_GetCount(l, &n);
        PRUEFE(n > 10);
        IPropertyDescriptionList_Release(l);
    }
    PRUEFE(PSGetPropertyKeyFromName(L"System.Gibtsnicht", &k) == TYPE_E_ELEMENTNOTFOUND);
    PROPVARIANT a, b;
    PropVariantInit(&a);
    PropVariantInit(&b);
    a.vt = VT_I4;
    a.lVal = 3;
    b.vt = VT_I4;
    b.lVal = 10;
    PRUEFE(PropVariantCompareEx(&a, &b, PVCU_DEFAULT, PVCF_DEFAULT) < 0);
    printf("sonstiges=ok\n");
}

int main(void) {
    INITCOMMONCONTROLSEX icc = {sizeof icc, ICC_LISTVIEW_CLASSES};
    InitCommonControlsEx(&icc);
    WNDCLASSW wc = {0};
    wc.lpfnWndProc = eltern_proc;
    wc.lpszClassName = L"lv_eltern";
    RegisterClassW(&wc);
    HWND eltern = CreateWindowExW(0, L"lv_eltern", L"Liste", WS_OVERLAPPEDWINDOW, 0, 0, 500, 300, 0, 0, 0, 0);
    PRUEFE(eltern != 0);
    bericht(eltern);
    virtuell(eltern);
    sonstiges();
    DestroyWindow(eltern);
    if (!fehler) printf("fertig\n");
    return fehler;
}
