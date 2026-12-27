/* Zeitgeber: Ein schneller darf langsame nicht verdraengen, Nachsehen (PM_NOREMOVE) und Filter verbrauchen keinen.
 * Bauen: x86_64-w64-mingw32-gcc zeitgeber.c -o zeitgeber.exe -luser32 */
#include <stdio.h>
#include <windows.h>

int main(void) {
    MSG m;
    int fast = 0;
    DWORD start = GetTickCount();
    HWND w = CreateWindowExA(0, "STATIC", "", 0, 0, 0, 10, 10, HWND_MESSAGE, NULL, NULL, NULL);
    /* Die Arbeit dauert laenger als der Abstand: Der schnelle Zeitgeber ist immer schon wieder faellig */
    SetTimer(w, 1, 10, NULL);
    SetTimer(w, 2, 200, NULL);
    while (GetTickCount() - start < 5000 && GetMessageA(&m, NULL, 0, 0)) {
        if (m.message == WM_TIMER && m.wParam == 2) break;
        fast++;
        Sleep(15);
    }
    printf("langsamer %d, schneller lief %d\n", GetTickCount() - start < 2000, fast > 3);
    KillTimer(w, 1);
    Sleep(250);
    printf("nachsehen %d", PeekMessageA(&m, NULL, 0, 0, PM_NOREMOVE));
    printf(" gefiltert %d", PeekMessageA(&m, NULL, WM_KEYFIRST, WM_KEYLAST, PM_REMOVE));
    printf(" holen %d", PeekMessageA(&m, NULL, 0, 0, PM_REMOVE));
    printf(" %d", (int)m.wParam);
    printf(" danach %d\n", PeekMessageA(&m, NULL, 0, 0, PM_REMOVE));
    return 0;
}
