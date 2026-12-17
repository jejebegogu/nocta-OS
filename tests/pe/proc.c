/* Prozesse und Pipes (kernel32, W4 Teil 3). Dieselbe EXE spielt Eltern- und Kindprozess. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define CHECK(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s (LastError=%lu)\n", __LINE__, #c, GetLastError()); return 1; } } while (0)

static int child(int argc, char **argv) {
    char env[64] = "";
    GetEnvironmentVariableA("NOCTA_KIND", env, sizeof env);
    char cwd[MAX_PATH];
    GetCurrentDirectoryA(sizeof cwd, cwd);
    printf("kind argc=%d", argc);
    for (int i = 2; i < argc; i++) printf(" [%s]", argv[i]);
    printf(" env=%s cwd_ok=%d\n", env, strstr(cwd, "Arbeit") != NULL);
    printf("kind cmdline=%s\n", GetCommandLineA());
    fflush(stdout);
    return 7;
}

static BOOL spawn(char *cmd, const char *envblock, const char *cwd, HANDLE out, PROCESS_INFORMATION *pi) {
    STARTUPINFOA si;
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    if (out) {
        si.dwFlags = STARTF_USESTDHANDLES;
        si.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
        si.hStdOutput = out;
        si.hStdError = GetStdHandle(STD_ERROR_HANDLE);
    }
    return CreateProcessA(NULL, cmd, NULL, NULL, TRUE, 0, (LPVOID)envblock, cwd, &si, pi);
}

int main(int argc, char **argv) {
    if (argc > 1 && strcmp(argv[1], "kind") == 0) return child(argc, argv);
    if (argc > 1 && strcmp(argv[1], "schlaf") == 0) { Sleep(60000); return 0; }

    char self[MAX_PATH];
    CHECK(GetModuleFileNameA(NULL, self, sizeof self) > 0);
    CreateDirectoryA("Arbeit", NULL);

    /* Kind mit umgeleiteter Ausgabe, eigener Umgebung und Arbeitsverzeichnis */
    HANDLE rd, wr;
    CHECK(CreatePipe(&rd, &wr, NULL, 0));
    char cmd[1024];
    snprintf(cmd, sizeof cmd, "\"%s\" kind \"zwei Worte\" a\\\"b", self);
    PROCESS_INFORMATION pi;
    CHECK(spawn(cmd, "NOCTA_KIND=ja\0ANDERES=1\0", "Arbeit", wr, &pi));
    CloseHandle(wr);
    char buf[4096];
    DWORD total = 0, n;
    while (ReadFile(rd, buf + total, sizeof buf - 1 - total, &n, NULL) && n > 0) total += n;
    buf[total] = 0;
    printf("pipe_ende=%d\n", GetLastError() == ERROR_BROKEN_PIPE);
    CloseHandle(rd);
    CHECK(WaitForSingleObject(pi.hProcess, 10000) == WAIT_OBJECT_0);
    DWORD code;
    CHECK(GetExitCodeProcess(pi.hProcess, &code));
    printf("%s", buf);
    printf("kind_exit=%lu pid_ok=%d\n", code, pi.dwProcessId != 0 && GetProcessId(pi.hProcess) == pi.dwProcessId);
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);

    /* Fehlerfälle */
    char bad[] = "gibtsnicht.exe";
    CHECK(!spawn(bad, NULL, NULL, NULL, &pi));
    printf("fehlt=%lu\n", GetLastError());
    HANDLE f = CreateFileA("kein_pe.exe", GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    DWORD w;
    WriteFile(f, "hallo", 5, &w, NULL);
    CloseHandle(f);
    char notpe[] = "kein_pe.exe";
    CHECK(!spawn(notpe, NULL, NULL, NULL, &pi));
    printf("kein_pe=%lu\n", GetLastError());

    /* Beenden von außen */
    snprintf(cmd, sizeof cmd, "\"%s\" schlaf", self);
    CHECK(spawn(cmd, NULL, NULL, NULL, &pi));
    CHECK(WaitForSingleObject(pi.hProcess, 100) == WAIT_TIMEOUT);
    GetExitCodeProcess(pi.hProcess, &code);
    printf("laeuft=%lu\n", code);
    CHECK(TerminateProcess(pi.hProcess, 99));
    CHECK(WaitForSingleObject(pi.hProcess, 10000) == WAIT_OBJECT_0);
    GetExitCodeProcess(pi.hProcess, &code);
    printf("beendet=%lu\n", code);
    printf("fertig\n");
    return 0;
}
