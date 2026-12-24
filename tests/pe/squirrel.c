// Programm für ein Squirrel-Paket: beantwortet die Installationsereignisse wie eine Electron-App
// (Update.exe legt die Verknüpfungen an und entfernt sie) und schreibt mit, womit es gestartet wurde.
// Gebaut mit squirrel.rc (SquirrelAwareVersion).
#include <stdio.h>
#include <string.h>
#include <windows.h>

static int update(const char *args) {
    char dir[MAX_PATH], cmd[2 * MAX_PATH];
    GetModuleFileNameA(NULL, dir, sizeof dir);
    *strrchr(dir, '\\') = 0;
    *strrchr(dir, '\\') = 0;
    snprintf(cmd, sizeof cmd, "\"%s\\Update.exe\" %s", dir, args);
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    if (!CreateProcessA(NULL, cmd, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi)) return -1;
    WaitForSingleObject(pi.hProcess, 20000);
    DWORD code = 99;
    GetExitCodeProcess(pi.hProcess, &code);
    return (int)code;
}

int main(int argc, char **argv) {
    const char *event = argc > 1 ? argv[1] : "ohne";
    int r = 0;
    if (!strcmp(event, "--squirrel-install")) r = update("--createShortcut=probe.exe");
    if (!strcmp(event, "--squirrel-uninstall")) r = update("--removeShortcut=probe.exe");
    // Aktualisieren kann Nocta nicht; das Programm muss es als Fehler erfahren
    if (!strcmp(event, "--squirrel-firstrun")) r = update("--checkForUpdate=https://example.invalid/");
    FILE *f = fopen("C:\\ereignisse.txt", "a");
    if (!f) return 1;
    fprintf(f, "%s %s %d\n", event, argc > 2 ? argv[2] : "-", r);
    fclose(f);
    return 0;
}
