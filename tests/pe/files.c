/* Dateisystem-API (kernel32, Stufe W4): Pfade, Laufwerk C:, Groß-/Kleinschreibung,
 * Lesen/Schreiben/Suchen, Verzeichnisse, Umgebung, Modulpfad. Gebaut mit mingw-w64. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define CHECK(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s (LastError=%lu)\n", __LINE__, #c, GetLastError()); return 1; } } while (0)

int main(void) {
    char buf[512];
    DWORD n;

    /* Laufwerk C: liegt unter NOCTA_PE_DRIVE_C */
    CHECK(CreateDirectoryA("C:\\Spiele", NULL));
    CHECK(!CreateDirectoryA("C:\\Spiele", NULL) && GetLastError() == ERROR_ALREADY_EXISTS);
    CHECK(SetCurrentDirectoryA("C:\\Spiele"));
    CHECK(GetCurrentDirectoryA(sizeof buf, buf) > 0);
    printf("cwd=%s\n", buf);

    /* Schreiben (W-API), Datei mit gemischter Schreibweise */
    HANDLE h = CreateFileW(L"Daten.TXT", GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    CHECK(h != INVALID_HANDLE_VALUE);
    const char *text = "Hallo Datei\nZeile zwei\n";
    CHECK(WriteFile(h, text, (DWORD)strlen(text), &n, NULL) && n == strlen(text));
    CHECK(CloseHandle(h));

    /* Lesen über anderen Namen (Kleinschreibung) und absoluten Pfad */
    h = CreateFileA("C:\\spiele\\daten.txt", GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    CHECK(h != INVALID_HANDLE_VALUE);
    DWORD high = 0;
    DWORD size = GetFileSize(h, &high);
    printf("size=%lu high=%lu\n", size, high);
    CHECK(SetFilePointer(h, 6, NULL, FILE_BEGIN) == 6);
    CHECK(ReadFile(h, buf, 5, &n, NULL) && n == 5);
    buf[n] = 0;
    printf("gelesen=%s\n", buf);
    LARGE_INTEGER pos, zero; zero.QuadPart = 0;
    CHECK(SetFilePointerEx(h, zero, &pos, FILE_CURRENT) && pos.QuadPart == 11);
    CHECK(GetFileType(h) == FILE_TYPE_DISK);
    CloseHandle(h);

    /* Fehlerfälle */
    CHECK(CreateFileA("gibtsnicht.txt", GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL) == INVALID_HANDLE_VALUE);
    printf("fehlt=%lu\n", GetLastError());
    CHECK(CreateFileA("C:\\nix\\da.txt", GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL) == INVALID_HANDLE_VALUE);
    printf("pfad_fehlt=%lu\n", GetLastError());
    CHECK(CreateFileA("Daten.txt", GENERIC_WRITE, 0, NULL, CREATE_NEW, 0, NULL) == INVALID_HANDLE_VALUE);
    printf("existiert=%lu\n", GetLastError());

    /* Attribute und Verzeichnissuche */
    CHECK(GetFileAttributesA("C:\\Spiele") & FILE_ATTRIBUTE_DIRECTORY);
    CHECK(!(GetFileAttributesA("daten.txt") & FILE_ATTRIBUTE_DIRECTORY));
    CHECK(CreateDirectoryW(L"Spielstand", NULL));
    h = CreateFileA("Spielstand\\eins.sav", GENERIC_WRITE, 0, NULL, CREATE_NEW, 0, NULL);
    CHECK(h != INVALID_HANDLE_VALUE);
    CloseHandle(h);
    WIN32_FIND_DATAA fd;
    HANDLE f = FindFirstFileA("C:\\Spiele\\*", &fd);
    CHECK(f != INVALID_HANDLE_VALUE);
    do {
        printf("eintrag=%s%s\n", fd.cFileName, (fd.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) ? "/" : "");
    } while (FindNextFileA(f, &fd));
    CHECK(GetLastError() == ERROR_NO_MORE_FILES);
    CHECK(FindClose(f));
    WIN32_FIND_DATAW fw;
    f = FindFirstFileW(L"Spielstand\\*.SAV", &fw);
    CHECK(f != INVALID_HANDLE_VALUE);
    printf("sav=%ls\n", fw.cFileName);
    FindClose(f);

    /* Umbenennen, Löschen */
    CHECK(MoveFileA("Spielstand\\eins.sav", "Spielstand\\zwei.sav"));
    CHECK(DeleteFileA("Spielstand\\zwei.sav"));
    CHECK(RemoveDirectoryA("Spielstand"));
    CHECK(GetFileAttributesA("Spielstand") == INVALID_FILE_ATTRIBUTES);

    /* Umgebung */
    CHECK(SetEnvironmentVariableA("NOCTA_TEST", "ja"));
    CHECK(GetEnvironmentVariableA("nocta_test", buf, sizeof buf) == 2);
    printf("env=%s\n", buf);
    CHECK(GetEnvironmentVariableA("NOCTA_TEST", buf, 2) == 3); /* zu klein → benötigte Größe */
    CHECK(SetEnvironmentVariableA("NOCTA_TEST", NULL));
    CHECK(SetEnvironmentVariableA("NOCTA_TEST", NULL)); /* fehlt schon: trotzdem gelungen */
    CHECK(GetEnvironmentVariableA("NOCTA_TEST", buf, sizeof buf) == 0 && GetLastError() == ERROR_ENVVAR_NOT_FOUND);

    /* Modulpfad */
    CHECK(GetModuleFileNameA(NULL, buf, sizeof buf) > 0);
    printf("modul_endet_mit_exe=%d\n", strstr(buf, "files.exe") != NULL && buf[1] == ':');
    printf("fertig\n");
    return 0;
}
