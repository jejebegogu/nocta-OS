// Was Office (OneNote) und sein Installer beim Start brauchen: Kindprozess mit nur einem
// umgelenkten Strom, Gerätepfad der EXE, lconv für vorzeichenloses char und ehrliche Absagen des
// Fehlerdienstes.
#include <windows.h>
#include <locale.h>
#include <psapi.h>
#include <stdio.h>
#include <string.h>

typedef HRESULT(WINAPI *recovery_t)(void *, void *, DWORD, DWORD);
typedef HRESULT(WINAPI *file_t)(const wchar_t *, int, DWORD);

int main(int argc, char **argv) {
    char self[MAX_PATH], line[MAX_PATH + 16], text[64] = "";
    if (argc > 1) {
        DWORD n = 0;
        BOOL in = ReadFile(GetStdHandle(STD_INPUT_HANDLE), text, 1, &n, NULL);
        printf("kind liest=%lu", in ? n : 0);
        return 5;
    }
    GetModuleFileNameA(NULL, self, sizeof self);

    // Nur die Ausgabe ist gesetzt, Eingabe und Fehlerausgabe bleiben 0 (so macht es OfficeSetup.exe)
    SECURITY_ATTRIBUTES sa = {sizeof sa, NULL, TRUE};
    HANDLE r, w;
    CreatePipe(&r, &w, &sa, 0);
    SetHandleInformation(r, HANDLE_FLAG_INHERIT, 0);
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdOutput = w;
    snprintf(line, sizeof line, "\"%s\" kind", self);
    BOOL ok = CreateProcessA(NULL, line, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi);
    CloseHandle(w);
    DWORD code = 0, n = 0;
    if (ok) {
        DWORD got = 0;
        while (n < sizeof text - 1 && ReadFile(r, text + n, sizeof text - 1 - n, &got, NULL) && got) n += got;
        WaitForSingleObject(pi.hProcess, INFINITE);
        GetExitCodeProcess(pi.hProcess, &code);
    }
    printf("start=%d code=%lu %s\n", ok, code, text);

    wchar_t image[MAX_PATH] = L"";
    n = GetProcessImageFileNameW(GetCurrentProcess(), image, MAX_PATH);
    const wchar_t *name = wcsrchr(image, L'\\');
    printf("abbild=%d %d %ls\n", wcsncmp(image, L"\\Device\\HarddiskVolume", 22) == 0, n == wcslen(image), name ? name + 1 : L"?");

    HMODULE crt = LoadLibraryA("api-ms-win-crt-locale-l1-1-0.dll");
    int(__cdecl * init)(void) = (void *)GetProcAddress(crt, "__initialize_lconv_for_unsigned_char");
    struct lconv *(__cdecl * conv)(void) = (void *)GetProcAddress(crt, "localeconv");
    int before = (unsigned char)conv()->frac_digits;
    int result = init();
    printf("lconv=%d %d %d\n", before, result, (unsigned char)conv()->frac_digits);

    HMODULE k = GetModuleHandleA("kernel32.dll");
    recovery_t recovery = (recovery_t)GetProcAddress(k, "RegisterApplicationRecoveryCallback");
    file_t report = (file_t)GetProcAddress(k, "WerRegisterFile");
    printf("fehlerdienst=%lx %lx\n", recovery(main, NULL, 5000, 0), report(L"C:\\x.log", 1, 0));
    return 0;
}
