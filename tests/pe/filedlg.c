/* Datei-Dialoge (comdlg32). Argument 1: Arbeitsordner (Windows-Pfad).
   Ohne Compositor: nur die Fehlerfälle und GetFileTitle. */
#include <windows.h>
#include <commdlg.h>
#include <stdio.h>

int main(int argc, char **argv) {
    char t[64];
    printf("titel=%d %s\n", GetFileTitleA("C:\\a\\b\\datei.txt", t, sizeof t), t);
    printf("titelgroesse=%d\n", GetFileTitleA("C:\\x\\lang.txt", t, 3));
    OPENFILENAMEW o;
    ZeroMemory(&o, sizeof o);
    o.lStructSize = 4;
    { BOOL r = GetOpenFileNameW(&o); printf("struktur=%d %lu\n", r, CommDlgExtendedError()); }
    fflush(stdout);
    if (argc < 2) {
        WCHAR f[MAX_PATH] = L"";
        o.lStructSize = sizeof o;
        o.lpstrFile = f;
        o.nMaxFile = MAX_PATH;
        BOOL r = GetOpenFileNameW(&o);
        printf("ohneanzeige=%d %lu\n", r, CommDlgExtendedError());
        return 0;
    }
    WCHAR dir[MAX_PATH];
    MultiByteToWideChar(CP_UTF8, 0, argv[1], -1, dir, MAX_PATH);
    WCHAR sub[MAX_PATH];
    wsprintfW(sub, L"%s\\sub", dir);
    CreateDirectoryW(sub, NULL);

    WCHAR file[MAX_PATH] = L"", title[64] = L"";
    ZeroMemory(&o, sizeof o);
    o.lStructSize = sizeof o;
    o.lpstrFilter = L"Textdateien\0*.txt\0Alle Dateien\0*.*\0";
    o.nFilterIndex = 1;
    o.lpstrFile = file;
    o.nMaxFile = MAX_PATH;
    o.lpstrFileTitle = title;
    o.nMaxFileTitle = 64;
    o.lpstrInitialDir = dir;
    o.lpstrDefExt = L"txt";
    o.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST;
    printf("bereit\n");
    fflush(stdout);
    BOOL ok = GetSaveFileNameW(&o);
    /* relativ zum Arbeitsordner ausgeben */
    printf("speichern=%d %ls %ls off=%d ext=%d filter=%lu\n", ok, file + lstrlenW(dir), title,
           o.nFileOffset - lstrlenW(dir), o.nFileExtension - lstrlenW(dir), o.nFilterIndex);
    fflush(stdout);

    char fa[MAX_PATH] = "";
    OPENFILENAMEA a;
    ZeroMemory(&a, sizeof a);
    a.lStructSize = sizeof a;
    a.lpstrFile = fa;
    a.nMaxFile = MAX_PATH;
    a.lpstrInitialDir = argv[1];
    a.lpstrTitle = "Zweiter";
    a.Flags = OFN_FILEMUSTEXIST;
    printf("zweiter\n");
    fflush(stdout);
    ok = GetOpenFileNameA(&a);
    printf("abbruch=%d %lu\n", ok, CommDlgExtendedError());
    return 0;
}
