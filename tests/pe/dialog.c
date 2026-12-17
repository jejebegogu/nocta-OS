/* W6c: Ressourcen (LoadString) und modaler Dialog aus einer DIALOGEX-Vorlage.
 * WM_INITDIALOG füllt das Textfeld, OK liest Text und Kontrollkästchen, EndDialog(42). */
#include <windows.h>
#include <stdio.h>

static INT_PTR CALLBACK dlgproc(HWND h, UINT m, WPARAM wp, LPARAM lp) {
    switch (m) {
    case WM_INITDIALOG:
        printf("init %ld\n", (long)lp);
        fflush(stdout);
        SetDlgItemTextW(h, 201, L"Nocta");
        return TRUE;
    case WM_COMMAND:
        if (LOWORD(wp) == IDOK) {
            char t[64];
            GetDlgItemTextA(h, 201, t, sizeof t);
            printf("ok %s %d\n", t, (int)IsDlgButtonChecked(h, 202));
            fflush(stdout);
            EndDialog(h, 42);
            return TRUE;
        }
        if (LOWORD(wp) == IDCANCEL) {
            EndDialog(h, 7);
            return TRUE;
        }
        break;
    }
    return FALSE;
}

int WINAPI WinMain(HINSTANCE inst, HINSTANCE prev, LPSTR cmd, int show) {
    wchar_t w[64];
    char a[64];
    int n = LoadStringW(inst, 1, w, 64);
    char none[8] = "x";
    int missing = LoadStringA(inst, 99, none, 8);
    LoadStringA(inst, 17, a, 64);
    printf("string %d %ls|%s|%d %d\n", n, w, a, missing, none[0]);
    fflush(stdout);
    INT_PTR r = DialogBoxParamW(inst, MAKEINTRESOURCEW(100), NULL, dlgproc, 1234);
    printf("dialog %d\n", (int)r);
    fflush(stdout);
    return (int)r == 42 ? 0 : 1;
}
