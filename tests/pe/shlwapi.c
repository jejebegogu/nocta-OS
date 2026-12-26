/* shlwapi.dll: Pfad- und Zeichenkettenhelfer (Verhalten nach Microsoft-Doku). */
#include <windows.h>
#include <shlwapi.h>
#include <stdio.h>

static int fehler = 0;
#define PRUEFE(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s\n", __LINE__, #c); fehler = 1; } } while (0)

int main(void) {
    WCHAR p[MAX_PATH];
    char a[MAX_PATH];

    lstrcpyW(p, L"C:\\Programme\\App\\app.exe");
    PRUEFE(lstrcmpW(PathFindFileNameW(p), L"app.exe") == 0);
    PRUEFE(lstrcmpW(PathFindExtensionW(p), L".exe") == 0);
    PRUEFE(PathRemoveFileSpecW(p));
    PRUEFE(lstrcmpW(p, L"C:\\Programme\\App") == 0);
    PRUEFE(PathAppendW(p, L"daten\\x.ini"));
    PRUEFE(lstrcmpW(p, L"C:\\Programme\\App\\daten\\x.ini") == 0);
    PRUEFE(PathRenameExtensionW(p, L".bak"));
    PRUEFE(lstrcmpW(p, L"C:\\Programme\\App\\daten\\x.bak") == 0);
    PRUEFE(PathCombineW(p, L"C:\\a\\", L"b.txt") == p);
    PRUEFE(lstrcmpW(p, L"C:\\a\\b.txt") == 0);
    PathRemoveExtensionW(p);
    PRUEFE(lstrcmpW(p, L"C:\\a\\b") == 0);
    PathAddBackslashW(p);
    PRUEFE(lstrcmpW(p, L"C:\\a\\b\\") == 0);
    PathRemoveBackslashW(p);
    PRUEFE(lstrcmpW(p, L"C:\\a\\b") == 0);
    PathStripPathW(p);
    PRUEFE(lstrcmpW(p, L"b") == 0);
    PRUEFE(PathIsRelativeW(L"x\\y") && !PathIsRelativeW(L"C:\\x"));
    PRUEFE(PathIsUNCW(L"\\\\srv\\share") && !PathIsUNCW(L"C:\\"));
    PRUEFE(PathIsRootW(L"C:\\") && PathIsRootW(L"\\") && PathIsRootW(L"\\\\srv\\share") && PathIsRootA("\\\\srv"));
    PRUEFE(!PathIsRootW(L"C:") && !PathIsRootW(L"C:\\x") && !PathIsRootW(L"\\\\srv\\") && !PathIsRootA("..\\p"));
    PRUEFE(PathIsURLW(L"http://www.microsoft.com") && PathIsURLA("onenote:x") && !PathIsURLW(L"microsoft.com"));
    PRUEFE(!PathIsURLW(L"C:\\x"));
    lstrcpyW(p, L"C:\\mit leer\\a.exe");
    PathQuoteSpacesW(p);
    PRUEFE(lstrcmpW(p, L"\"C:\\mit leer\\a.exe\"") == 0);
    PathUnquoteSpacesW(p);
    PRUEFE(lstrcmpW(p, L"C:\\mit leer\\a.exe") == 0);
    printf("pfade=%s\n", fehler ? "FEHLER" : "ok");

    lstrcpyA(a, "C:\\x\\y.txt");
    PRUEFE(lstrcmpA(PathFindFileNameA(a), "y.txt") == 0);
    PRUEFE(PathRemoveFileSpecA(a) && lstrcmpA(a, "C:\\x") == 0);
    PRUEFE(PathCombineA(a, "C:\\x", "..z") == a);
    printf("ansi=%s\n", fehler ? "FEHLER" : "ok");

    /* Dateisystem: das eigene Programm existiert, sein Verzeichnis ist ein Verzeichnis */
    GetModuleFileNameW(NULL, p, MAX_PATH);
    PRUEFE(PathFileExistsW(p));
    PRUEFE(!PathIsDirectoryW(p));
    PathRemoveFileSpecW(p);
    PRUEFE(PathIsDirectoryW(p));
    PRUEFE(PathAppendW(p, L"gibt-es-nicht.xyz") && !PathFileExistsW(p));
    PRUEFE(PathGetDriveNumberW(L"\\\\?\\D:\\x") == 3 && PathGetDriveNumberW(L"\\\\?\\UNC\\a\\b") == -1);
    PRUEFE(PathGetDriveNumberA("c:x") == 2 && PathGetDriveNumberW(L"\\\\a\\b") == -1);
    printf("dateisystem=%s\n", fehler ? "FEHLER" : "ok");

    PRUEFE(StrCmpIW(L"Hallo", L"hALLO") == 0);
    PRUEFE(StrCmpIW(L"a", L"B") < 0);
    PRUEFE(StrCmpNIW(L"Programme", L"PROGRAMMDATEN", 7) == 0);
    PRUEFE(StrStrIW(L"C:\\Programme\\App", L"programme") != NULL);
    PRUEFE(StrStrIA("abcDEF", "cde") != NULL && StrStrIA("abc", "x") == NULL);
    PRUEFE(SHAutoComplete(NULL, 0) == E_NOTIMPL);
    printf("zeichen=%s\n", fehler ? "FEHLER" : "ok");
    printf("fertig\n");
    return fehler;
}
