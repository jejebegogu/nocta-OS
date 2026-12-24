/* Startet cmd auf allen Wegen: system, _popen, CreateProcess mit Pfad und mit Stapeldatei */
#include <stdio.h>
#include <stdlib.h>
#include <windows.h>

static DWORD start(const char *app, char *cmd) {
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    DWORD code = 999;
    if (!CreateProcessA(app, cmd, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi)) return GetLastError() + 10000;
    WaitForSingleObject(pi.hProcess, INFINITE);
    GetExitCodeProcess(pi.hProcess, &code);
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);
    return code;
}

int main(void) {
    char spec[MAX_PATH], line[256];
    printf("shell %d\n", system(NULL) != 0);
    printf("system %d\n", system("echo direkt & exit 5"));
    FILE *p = _popen("(echo b& echo a) | sort", "r");
    while (fgets(line, sizeof line, p)) printf("popen %s", line);
    printf("pclose %d\n", _pclose(p));
    GetEnvironmentVariableA("ComSpec", spec, sizeof spec);
    printf("comspec %d\n", GetFileAttributesA(spec) != INVALID_FILE_ATTRIBUTES);
    fflush(stdout);
    char a[] = "cmd /d /s /c \"echo \"zwei Worte\" ^& mehr\"";
    printf("app %lu\n", start(spec, a));
    FILE *f = fopen("argumente.bat", "w");
    fputs("@echo Stapel %~1 %2\n@exit /b 9\n", f);
    fclose(f);
    fflush(stdout);
    char b[] = "argumente.bat \"x y\" z";
    printf("bat %lu\n", start(NULL, b));
    fflush(stdout);
    char c[] = "where.exe cmd";
    printf("where %lu\n", start(NULL, c));
    return 0;
}
