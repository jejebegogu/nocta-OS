/* Eine wartende Pipe-Instanz geht an ein Kind, das an Stelle des Elternprozesses Verbindungen
   annimmt. So übergibt Chromium seinem Absturzmelder die Pipe.
   Ruft sich selbst als Kind auf: pipeerbe.exe kind PIPE */
#include <windows.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>

#define NAME L"\\\\.\\pipe\\Nocta_Erbe"

/* Eltern und Kind schreiben gleichzeitig in dieselbe Ausgabe: jede Zeile in einem Stück */
static void melde(const char *form, ...) {
    char zeile[300];
    DWORD n;
    va_list a;
    DWORD fehler = GetLastError();
    va_start(a, form);
    int lang = vsnprintf(zeile, sizeof zeile, form, a);
    va_end(a);
    WriteFile(GetStdHandle(STD_OUTPUT_HANDLE), zeile, lang, &n, NULL);
    SetLastError(fehler);
}

static HANDLE anlegen(DWORD mehr, SECURITY_ATTRIBUTES *sa) {
    return CreateNamedPipeW(NAME, PIPE_ACCESS_DUPLEX | mehr, PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT, 2, 512, 512, 0, sa);
}

/* Zwei Gäste an derselben geerbten Instanz, dann einer an einer selbst angelegten */
static int kind(HANDLE erbe) {
    struct { DWORD n; WCHAR t[100]; } name;
    if (!GetFileInformationByHandleEx(erbe, FileNameInfo, &name, sizeof name)) return 10;
    HANDLE zweite = anlegen(0, NULL);
    BOOL dritte = anlegen(0, NULL) != INVALID_HANDLE_VALUE;
    melde("Kind: Name %.*ls, zweite Instanz %d, dritte %d Fehler %lu\n", (int)name.n / 2, name.t, zweite != INVALID_HANDLE_VALUE, dritte, GetLastError());
    HANDLE p[3] = {erbe, erbe, zweite};
    for (int i = 0; i < 3; i++) {
        char t[32];
        DWORD n;
        if (!ConnectNamedPipe(p[i], NULL) && GetLastError() != ERROR_PIPE_CONNECTED) return 20 + i;
        if (i == 2) CloseHandle(erbe);
        if (!ReadFile(p[i], t, sizeof t, &n, NULL)) return 30 + i;
        t[0] = 'K';
        if (!WriteFile(p[i], t, n, &n, NULL)) return 40 + i;
        ReadFile(p[i], t, sizeof t, &n, NULL); /* wartet, bis der Gast geht */
        DisconnectNamedPipe(p[i]);
    }
    return 7;
}

int main(int argc, char **argv) {
    if (argc == 3) return kind((HANDLE)(ULONG_PTR)strtoull(argv[2], NULL, 16));
    SECURITY_ATTRIBUTES sa = {sizeof sa, NULL, TRUE};
    HANDLE p = anlegen(FILE_FLAG_FIRST_PIPE_INSTANCE, &sa);
    char zeile[600];
    snprintf(zeile, sizeof zeile, "\"%s\" kind %llx", argv[0], (unsigned long long)(ULONG_PTR)p);
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    if (!CreateProcessA(NULL, zeile, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi)) return 1;
    CloseHandle(p);
    melde("Name frei %d\n", anlegen(FILE_FLAG_FIRST_PIPE_INSTANCE, NULL) != INVALID_HANDLE_VALUE);
    for (int i = 0; i < 3; i++) {
        HANDLE g;
        while ((g = CreateFileW(NAME, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL)) == INVALID_HANDLE_VALUE) Sleep(10);
        char t[32] = "Gast 1";
        t[5] += i;
        DWORD n;
        BOOL ok = WriteFile(g, t, 7, &n, NULL) && ReadFile(g, t, sizeof t, &n, NULL);
        melde("%d %s\n", ok, t);
        CloseHandle(g);
    }
    DWORD code = 99;
    WaitForSingleObject(pi.hProcess, 10000);
    GetExitCodeProcess(pi.hProcess, &code);
    melde("Kind endet mit %lu, danach frei %d\n", code, anlegen(FILE_FLAG_FIRST_PIPE_INSTANCE, NULL) != INVALID_HANDLE_VALUE);
    return 0;
}
