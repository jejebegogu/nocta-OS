/* Aufgabendialoge (TaskDialogIndirect): Mitteilungen, Nachrichten, Befehlsverweise, Seitenwechsel */
#include <windows.h>
#include <commctrl.h>
#include <stdio.h>

static HRESULT(WINAPI *indirect)(const TASKDIALOGCONFIG *, int *, int *, BOOL *);
static HRESULT(WINAPI *simple)(HWND, HINSTANCE, PCWSTR, PCWSTR, PCWSTR, TASKDIALOG_COMMON_BUTTON_FLAGS, PCWSTR, int *);
static int ablehnen, takte;

static HRESULT CALLBACK erster(HWND h, UINT m, WPARAM wp, LPARAM lp, LONG_PTR data) {
    if (m == TDN_TIMER) {
        if (takte++ == 0) printf("takt %d\n", wp >= 100);
        if (takte == 2) SendMessageW(h, TDM_CLICK_BUTTON, IDYES, 0);
        if (takte == 3) SendMessageW(h, TDM_CLICK_BUTTON, 101, 0);
        return S_FALSE;
    }
    printf("meldung %u %d %d daten %d\n", m, (int)wp, (int)lp, data == 77);
    if (m == TDN_CREATED) {
        RECT vor, nach;
        printf("sichtbar %d\n", IsWindowVisible(h));
        SendMessageW(h, TDM_CLICK_RADIO_BUTTON, 202, 0);
        SendMessageW(h, TDM_CLICK_VERIFICATION, TRUE, 0);
        SendMessageW(h, TDM_SET_PROGRESS_BAR_RANGE, 0, MAKELPARAM(0, 50));
        printf("balken vorher %d", (int)SendMessageW(h, TDM_SET_PROGRESS_BAR_POS, 20, 0));
        printf(", danach %d, bereich %x\n", (int)SendMessageW(h, TDM_SET_PROGRESS_BAR_POS, 30, 0),
               (int)SendMessageW(h, TDM_SET_PROGRESS_BAR_RANGE, 0, MAKELPARAM(0, 60)));
        GetWindowRect(h, &vor);
        SendMessageW(h, TDM_SET_ELEMENT_TEXT, TDE_CONTENT, (LPARAM)L"Eine Zeile\nnoch eine\nund noch eine");
        GetWindowRect(h, &nach);
        printf("gewachsen %d\n", nach.bottom - nach.top > vor.bottom - vor.top);
        SendMessageW(h, TDM_ENABLE_BUTTON, IDYES, FALSE);
    }
    if (m == TDN_BUTTON_CLICKED && wp == IDYES && !ablehnen++) return S_FALSE;
    return S_OK;
}

static TASKDIALOGCONFIG seite2;
static HRESULT CALLBACK zweiter(HWND h, UINT m, WPARAM wp, LPARAM lp, LONG_PTR data) {
    if (m == TDN_HYPERLINK_CLICKED) printf("verweis %ls\n", (WCHAR *)lp);
    else if (m != TDN_TIMER) printf("zweiter %u %d\n", m, (int)wp);
    if (m == TDN_BUTTON_CLICKED && wp == 301) {
        SendMessageW(h, TDM_NAVIGATE_PAGE, 0, (LPARAM)&seite2);
        return S_FALSE;
    }
    fflush(stdout);
    return S_OK;
}

int main(void) {
    HMODULE m = LoadLibraryA("comctl32.dll");
    indirect = (void *)GetProcAddress(m, "TaskDialogIndirect");
    simple = (void *)GetProcAddress(m, "TaskDialog");
    int knopf = 5, feld = 5;
    BOOL haken = 5;
    TASKDIALOGCONFIG c = {sizeof c};
    c.cbSize--;
    HRESULT hr = indirect(&c, &knopf, NULL, NULL);
    printf("falsche groesse %#lx knopf %d, ohne %#lx\n", hr, knopf, indirect(NULL, NULL, NULL, NULL));

    static const TASKDIALOG_BUTTON knoepfe[] = {{101, L"&Eigener"}, {102, L"Anderer"}};
    static const TASKDIALOG_BUTTON felder[] = {{201, L"Erstes"}, {202, L"Zweites"}};
    memset(&c, 0, sizeof c);
    c.cbSize = sizeof c;
    c.dwFlags = TDF_CALLBACK_TIMER | TDF_SHOW_PROGRESS_BAR;
    c.dwCommonButtons = TDCBF_YES_BUTTON | TDCBF_CANCEL_BUTTON;
    c.pszWindowTitle = L"Aufgabe Eins";
    c.pszMainIcon = TD_WARNING_ICON;
    c.pszMainInstruction = L"Hauptsatz";
    c.pszContent = L"Eine Zeile";
    c.cButtons = 2, c.pButtons = knoepfe;
    c.cRadioButtons = 2, c.pRadioButtons = felder;
    c.nDefaultRadioButton = 201;
    c.pszVerificationText = L"Nicht mehr fragen";
    c.pfCallback = erster;
    c.lpCallbackData = 77;
    hr = indirect(&c, &knopf, &feld, &haken);
    printf("erster %#lx knopf %d feld %d haken %d\n", hr, knopf, feld, haken);
    fflush(stdout);

    static const TASKDIALOG_BUTTON wege[] = {{301, L"Weiter zur n\u00e4chsten Seite\nHier steht, was dabei passiert."}, {302, L"Lieber nicht"}};
    memset(&c, 0, sizeof c);
    c.cbSize = sizeof c;
    c.dwFlags = TDF_USE_COMMAND_LINKS | TDF_ENABLE_HYPERLINKS | TDF_ALLOW_DIALOG_CANCELLATION;
    c.pszWindowTitle = L"Aufgabe Zwei";
    c.pszContent = L"<a href=\"https://example.com/\">Mehr dazu im Netz</a> oder gleich hier, in einem etwas l\u00e4ngeren Text, der umbrochen werden muss.";
    c.cButtons = 2, c.pButtons = wege;
    c.pszExpandedInformation = L"Versteckte Einzelheiten\nin zwei Zeilen";
    c.pszFooter = L"Fu\u00dfzeile";
    c.pszFooterIcon = TD_INFORMATION_ICON;
    c.pfCallback = zweiter;
    seite2 = c;
    seite2.pszWindowTitle = L"Aufgabe Drei";
    seite2.cButtons = 0;
    seite2.dwCommonButtons = TDCBF_CLOSE_BUTTON;
    seite2.pszMainInstruction = L"Zweite Seite";
    hr = indirect(&c, &knopf, NULL, NULL);
    printf("zweiter fertig %#lx knopf %d\n", hr, knopf);

    hr = simple(NULL, NULL, L"Aufgabe Vier", L"Einfach", L"Text", TDCBF_RETRY_BUTTON | TDCBF_CANCEL_BUTTON, TD_ERROR_ICON, &knopf);
    printf("vierter %#lx knopf %d\n", hr, knopf);
    printf("ende\n");
    return 0;
}
