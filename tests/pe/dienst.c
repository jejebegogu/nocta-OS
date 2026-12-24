// Windows-Dienste (D-076): Das Programm legt sich selbst als Dienst an, startet, steuert, hält an
// und löscht ihn. Als Dienst gestartet, spielt es die Gegenseite.
#include <windows.h>
#include <stdio.h>
#include <wchar.h>

#define NAME L"NoctaProbe"
static int fails;
#define CHECK(c)                                                                      \
    do {                                                                              \
        if (!(c)) {                                                                   \
            printf("FEHLER Zeile %d: %s (GLE %lu)\n", __LINE__, #c, GetLastError()); \
            fails++;                                                                  \
        }                                                                             \
    } while (0)

static SERVICE_STATUS_HANDLE handle;
static SERVICE_STATUS st = {SERVICE_WIN32_OWN_PROCESS, SERVICE_START_PENDING, 0, 0, 0, 0, 0};
static HANDLE stop;

static void state(DWORD s, DWORD accepted) {
    st.dwCurrentState = s;
    st.dwControlsAccepted = accepted;
    SetServiceStatus(handle, &st);
}
static DWORD WINAPI on_control(DWORD c, DWORD type, void *data, void *ctx) {
    if (ctx != &stop) return ERROR_INVALID_DATA;
    switch (c) {
    case SERVICE_CONTROL_STOP:
        state(SERVICE_STOP_PENDING, 0);
        SetEvent(stop);
        return NO_ERROR;
    case SERVICE_CONTROL_INTERROGATE:
        return NO_ERROR;
    case 200: // eigener Befehl: hinterlässt eine Spur im Prüfpunkt
        st.dwCheckPoint = 77;
        state(SERVICE_RUNNING, SERVICE_ACCEPT_STOP);
        return NO_ERROR;
    }
    return ERROR_CALL_NOT_IMPLEMENTED;
}
static void WINAPI service_main(DWORD argc, WCHAR **argv) {
    stop = CreateEventW(NULL, TRUE, FALSE, NULL);
    handle = RegisterServiceCtrlHandlerExW(NAME, on_control, &stop);
    if (!handle) return;
    // Argumente aus StartService; das erste ist der Name
    st.dwWaitHint = argc == 3 && !wcscmp(argv[0], NAME) && !wcscmp(argv[1], L"eins") && !wcscmp(argv[2], L"zwei \"3\"") ? 123 : 1;
    state(SERVICE_RUNNING, SERVICE_ACCEPT_STOP);
    WaitForSingleObject(stop, 20000);
    state(SERVICE_STOPPED, 0);
}

int wmain(int argc, WCHAR **argv) {
    SERVICE_TABLE_ENTRYW table[] = {{(WCHAR *)L"", service_main}, {NULL, NULL}};
    if (argc > 1 && !wcscmp(argv[1], L"/dienst")) return StartServiceCtrlDispatcherW(table) ? 0 : 1;
    // Von Hand gestartet ist es kein Dienst
    CHECK(!StartServiceCtrlDispatcherW(table) && GetLastError() == ERROR_FAILED_SERVICE_CONTROLLER_CONNECT);

    WCHAR exe[MAX_PATH], cmd[MAX_PATH + 32];
    GetModuleFileNameW(NULL, exe, MAX_PATH);
    swprintf(cmd, MAX_PATH + 32, L"\"%ls\" /dienst", exe);
    SC_HANDLE db = OpenSCManagerW(NULL, NULL, SC_MANAGER_ALL_ACCESS);
    CHECK(db);
    CHECK(!OpenServiceW(db, NAME, SERVICE_QUERY_STATUS) && GetLastError() == ERROR_SERVICE_DOES_NOT_EXIST);
    CHECK(!CreateServiceW(db, NAME, NULL, SERVICE_ALL_ACCESS, SERVICE_KERNEL_DRIVER, SERVICE_DEMAND_START, SERVICE_ERROR_NORMAL, L"x.sys", NULL, NULL, NULL, NULL, NULL) &&
          GetLastError() == ERROR_ACCESS_DENIED);
    SC_HANDLE s = CreateServiceW(db, NAME, L"Nocta-Probedienst", SERVICE_ALL_ACCESS, SERVICE_WIN32_OWN_PROCESS, SERVICE_DEMAND_START,
                                 SERVICE_ERROR_NORMAL, cmd, NULL, NULL, NULL, NULL, NULL);
    CHECK(s);
    CHECK(!CreateServiceW(db, NAME, NULL, 0, SERVICE_WIN32_OWN_PROCESS, SERVICE_DEMAND_START, 0, cmd, NULL, NULL, NULL, NULL, NULL) &&
          GetLastError() == ERROR_SERVICE_EXISTS);
    SERVICE_DESCRIPTIONW desc = {(WCHAR *)L"Prüft die Dienste"};
    CHECK(ChangeServiceConfig2W(s, SERVICE_CONFIG_DESCRIPTION, &desc));

    DWORD need = 0;
    CHECK(!QueryServiceConfigW(s, NULL, 0, &need) && GetLastError() == ERROR_INSUFFICIENT_BUFFER && need > sizeof(QUERY_SERVICE_CONFIGW));
    QUERY_SERVICE_CONFIGW *c = malloc(need);
    CHECK(QueryServiceConfigW(s, c, need, &need));
    CHECK(c->dwServiceType == SERVICE_WIN32_OWN_PROCESS && c->dwStartType == SERVICE_DEMAND_START);
    CHECK(!wcscmp(c->lpBinaryPathName, cmd) && !wcscmp(c->lpDisplayName, L"Nocta-Probedienst") && !wcscmp(c->lpServiceStartName, L"LocalSystem"));
    CHECK(c->lpDependencies[0] == 0 && c->lpLoadOrderGroup[0] == 0);

    SERVICE_STATUS q;
    SERVICE_STATUS_PROCESS p;
    CHECK(QueryServiceStatus(s, &q) && q.dwCurrentState == SERVICE_STOPPED && q.dwWin32ExitCode == ERROR_SERVICE_NEVER_STARTED);
    CHECK(!ControlService(s, SERVICE_CONTROL_STOP, &q) && GetLastError() == ERROR_SERVICE_NOT_ACTIVE);

    // Abgeschaltet lässt er sich nicht starten
    CHECK(ChangeServiceConfigW(s, SERVICE_NO_CHANGE, SERVICE_DISABLED, SERVICE_NO_CHANGE, NULL, NULL, NULL, NULL, NULL, NULL, NULL));
    CHECK(!StartServiceW(s, 0, NULL) && GetLastError() == ERROR_SERVICE_DISABLED);
    CHECK(ChangeServiceConfigW(s, SERVICE_NO_CHANGE, SERVICE_DEMAND_START, SERVICE_NO_CHANGE, NULL, NULL, NULL, NULL, NULL, NULL, NULL));

    const WCHAR *args[] = {L"eins", L"zwei \"3\""};
    CHECK(StartServiceW(s, 2, args));
    CHECK(!StartServiceW(s, 0, NULL) && GetLastError() == ERROR_SERVICE_ALREADY_RUNNING);
    for (int i = 0; i < 200; i++) {
        CHECK(QueryServiceStatusEx(s, SC_STATUS_PROCESS_INFO, (BYTE *)&p, sizeof p, &need));
        if (p.dwCurrentState != SERVICE_START_PENDING) break;
        Sleep(20);
    }
    CHECK(p.dwCurrentState == SERVICE_RUNNING && p.dwProcessId && p.dwProcessId != GetCurrentProcessId() && p.dwWaitHint == 123);
    CHECK(ControlService(s, 200, &q) && q.dwCheckPoint == 77);
    CHECK(!ControlService(s, 201, &q) && GetLastError() == ERROR_CALL_NOT_IMPLEMENTED);
    CHECK(!ControlService(s, SERVICE_CONTROL_PAUSE, &q) && GetLastError() == ERROR_INVALID_SERVICE_CONTROL);
    CHECK(ControlService(s, SERVICE_CONTROL_STOP, &q) && (q.dwCurrentState == SERVICE_STOP_PENDING || q.dwCurrentState == SERVICE_STOPPED));
    for (int i = 0; i < 200 && QueryServiceStatus(s, &q) && q.dwCurrentState != SERVICE_STOPPED; i++) Sleep(20);
    CHECK(q.dwCurrentState == SERVICE_STOPPED && q.dwWin32ExitCode == 0);

    // Ein Programm, das sich nie meldet, ist kein Dienst
    CHECK(ChangeServiceConfigW(s, SERVICE_NO_CHANGE, SERVICE_NO_CHANGE, SERVICE_NO_CHANGE, L"cmd.exe /c exit 0", NULL, NULL, NULL, NULL, NULL, NULL));
    CHECK(!StartServiceW(s, 0, NULL) && GetLastError() == ERROR_SERVICE_REQUEST_TIMEOUT);

    CHECK(DeleteService(s) && CloseServiceHandle(s) && !CloseServiceHandle(s));
    CHECK(!OpenServiceW(db, NAME, SERVICE_QUERY_STATUS) && GetLastError() == ERROR_SERVICE_DOES_NOT_EXIST);
    CHECK(CloseServiceHandle(db));
    printf(fails ? "%d Fehler\n" : "alles in Ordnung\n", fails);
    return fails;
}
