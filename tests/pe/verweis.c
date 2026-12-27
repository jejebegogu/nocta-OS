// Text mit Verweisen (SysLink) aus comctl32: Nachrichten, Klick und Tastatur; dazu
// Steuerelemente, die das Programm selbst malt (BS_OWNERDRAW, SS_OWNERDRAW)
#define _WIN32_IE 0x0700
#define _WIN32_WINNT 0x0601
#include <windows.h>
#include <commctrl.h>
#include <stdio.h>

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp) {
    if (m == WM_DRAWITEM) {
        DRAWITEMSTRUCT *d = (DRAWITEMSTRUCT *)lp;
        printf("malen %d art %u kennung %u zustand %x flaeche %ld %ld dc %d fenster %d\n", (int)wp, d->CtlType, d->CtlID,
               d->itemState, d->rcItem.right, d->rcItem.bottom, GetObjectType(d->hDC) == OBJ_DC, GetDlgItem(h, (int)wp) == d->hwndItem);
        return TRUE;
    }
    if (m == WM_COMMAND) printf("befehl %d %d\n", LOWORD(wp), HIWORD(wp));
    if (m == WM_NOTIFY) {
        NMLINK *n = (NMLINK *)lp;
        if (n->hdr.code == NM_CLICK || n->hdr.code == NM_RETURN)
            printf("%s %d von %d: %d %ls %ls\n", n->hdr.code == NM_CLICK ? "klick" : "eingabe", (int)wp,
                   (int)n->hdr.idFrom, n->item.iLink, n->item.szID, n->item.szUrl);
        return 0;
    }
    return DefWindowProcW(h, m, wp, lp);
}

static void key(HWND dlg, HWND h, WPARAM k) {
    MSG m = {h, WM_KEYDOWN, k, 0, 0, {0, 0}};
    IsDialogMessageW(dlg, &m);
}

int main(void) {
    INITCOMMONCONTROLSEX ic = {sizeof ic, ICC_LINK_CLASS};
    printf("klasse %d\n", InitCommonControlsEx(&ic));
    WNDCLASSW wc = {0};
    wc.lpfnWndProc = proc;
    wc.lpszClassName = L"Verweise";
    RegisterClassW(&wc);
    HWND top = CreateWindowExW(0, L"Verweise", L"Verweise", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 0, 0, 500, 200, NULL, NULL, NULL, NULL);
    HWND w = CreateWindowExW(0, WC_LINK, L"<a href=\"https://eins.test/\" id=\"erster\">Eins</a> und <A ID=\"zweiter\">Zwei</A>.",
                             WS_CHILD | WS_VISIBLE | WS_TABSTOP, 10, 10, 400, 60, top, (HMENU)7, NULL, NULL);
    static LITEM it;
    it.mask = LIF_ITEMINDEX | LIF_ITEMID | LIF_URL | LIF_STATE;
    it.stateMask = ~0u;
    LRESULT r = SendMessageW(w, LM_GETITEM, 0, (LPARAM)&it);
    printf("lesen %d %ls %ls %x\n", (int)r, it.szID, it.szUrl, it.state);
    it.iLink = 2;
    printf("fehlt %d\n", (int)SendMessageW(w, LM_GETITEM, 0, (LPARAM)&it));
    it.iLink = 1;
    it.mask = LIF_ITEMINDEX | LIF_URL;
    lstrcpyW(it.szUrl, L"https://zwei.test/");
    printf("setzen %d\n", (int)SendMessageW(w, LM_SETITEM, 0, (LPARAM)&it));
    SIZE breit = {0}, schmal = {0};
    int a = (int)SendMessageW(w, LM_GETIDEALHEIGHT, 400, (LPARAM)&breit);
    int b = (int)SendMessageW(w, LM_GETIDEALHEIGHT, breit.cx - 10, (LPARAM)&schmal);
    printf("umbruch %d %d\n", b == 2 * a && a == breit.cy, schmal.cx < breit.cx);
    static LHITTESTINFO ht;
    ht.pt.x = ht.pt.y = 5;
    r = SendMessageW(w, LM_HITTEST, 0, (LPARAM)&ht);
    printf("treffer %d %d %ls\n", (int)r, ht.item.iLink, ht.item.szID);
    ht.pt.x = 390;
    printf("daneben %d\n", (int)SendMessageW(w, LM_HITTEST, 0, (LPARAM)&ht));
    SendMessageW(w, WM_LBUTTONDOWN, MK_LBUTTON, MAKELPARAM(5, 5));
    SendMessageW(w, WM_LBUTTONUP, 0, MAKELPARAM(5, 5));
    SetFocus(w);
    key(top, w, VK_TAB);
    key(top, w, VK_RETURN);
    it.mask = LIF_ITEMINDEX | LIF_STATE;
    it.iLink = 1;
    it.state = 0;
    it.stateMask = LIS_ENABLED;
    SendMessageW(w, LM_SETITEM, 0, (LPARAM)&it);
    key(top, w, VK_RETURN);
    // Knopf und Bild, die das Programm selbst malt
    HWND k = CreateWindowExW(0, L"BUTTON", L"Zu", WS_CHILD | WS_VISIBLE | BS_OWNERDRAW, 10, 100, 60, 20, top, (HMENU)8, NULL, NULL);
    UpdateWindow(k);
    SendMessageW(k, WM_LBUTTONDOWN, MK_LBUTTON, MAKELPARAM(5, 5));
    UpdateWindow(k);
    SendMessageW(k, WM_LBUTTONUP, 0, MAKELPARAM(5, 5));
    EnableWindow(k, FALSE);
    UpdateWindow(k);
    UpdateWindow(CreateWindowExW(0, L"STATIC", L"", WS_CHILD | WS_VISIBLE | SS_OWNERDRAW, 90, 100, 30, 20, top, (HMENU)9, NULL, NULL));
    // Fokusrahmen: Kinder folgen dem Hauptfenster, neue übernehmen den Zustand, Tab zeigt ihn wieder
    int vorher = (int)SendMessageW(k, WM_QUERYUISTATE, 0, 0);
    SendMessageW(k, WM_CHANGEUISTATE, MAKEWPARAM(UIS_SET, UISF_HIDEFOCUS | UISF_HIDEACCEL), 0);
    UpdateWindow(k);
    HWND neu = CreateWindowExW(0, L"BUTTON", L"", WS_CHILD, 0, 0, 5, 5, top, NULL, NULL, NULL);
    printf("rahmen %d %d %d %d\n", vorher, (int)SendMessageW(top, WM_QUERYUISTATE, 0, 0), (int)SendMessageW(w, WM_QUERYUISTATE, 0, 0),
           (int)SendMessageW(neu, WM_QUERYUISTATE, 0, 0));
    key(top, k, VK_TAB);
    printf("rahmen %d\n", (int)SendMessageW(neu, WM_QUERYUISTATE, 0, 0));
    printf("ende\n");
    return 0;
}
