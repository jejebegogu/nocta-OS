/* Winsock, CryptoAPI/crypt32, Tool Help/psapi, Shell-Namensraum, System-Bildliste,
 * ImageList_Write/Read, msi-Abfragen, Dateiänderungs-Meldungen (WinSCP-Bausteine).
 * Jede Gruppe druckt „<name>=ok“ oder bricht mit einer Meldung ab. */
#define _WIN32_WINNT 0x0601
#define COBJMACROS
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <wincrypt.h>
#include <tlhelp32.h>
#include <psapi.h>
#include <shlobj.h>
#include <shlwapi.h>
#include <commctrl.h>
#include <msi.h>
#include <stdio.h>
#include <string.h>

#define CHECK(c, what)                                                    \
    do {                                                                  \
        if (!(c)) {                                                       \
            printf("FEHLER %s (Zeile %d, Fehler %lu)\n", what, __LINE__, \
                   (unsigned long)GetLastError());                        \
            return 1;                                                     \
        }                                                                 \
    } while (0)

static int netz(void) {
    WSADATA wd;
    CHECK(WSAStartup(MAKEWORD(2, 2), &wd) == 0 && wd.wVersion == 0x0202, "WSAStartup");
    SOCKET srv = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    CHECK(srv != INVALID_SOCKET, "socket");
    struct sockaddr_in a = {0};
    a.sin_family = AF_INET;
    a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    CHECK(bind(srv, (struct sockaddr *)&a, sizeof a) == 0, "bind");
    CHECK(listen(srv, SOMAXCONN) == 0, "listen");
    int len = sizeof a;
    CHECK(getsockname(srv, (struct sockaddr *)&a, &len) == 0 && a.sin_port != 0, "getsockname");

    /* nicht blockierend verbinden: WSAEWOULDBLOCK, dann select auf Schreibbarkeit */
    SOCKET cl = socket(AF_INET, SOCK_STREAM, 0);
    u_long on = 1;
    CHECK(ioctlsocket(cl, FIONBIO, &on) == 0, "FIONBIO");
    int r = connect(cl, (struct sockaddr *)&a, sizeof a);
    CHECK(r == 0 || WSAGetLastError() == WSAEWOULDBLOCK, "connect");
    fd_set ws;
    FD_ZERO(&ws);
    FD_SET(cl, &ws);
    struct timeval tv = {5, 0};
    CHECK(select(0, NULL, &ws, NULL, &tv) == 1 && FD_ISSET(cl, &ws), "select schreibbar");

    SOCKET acc = accept(srv, NULL, NULL);
    CHECK(acc != INVALID_SOCKET, "accept");

    /* Ereignis-Anmeldung: FD_READ nach dem Senden des Partners */
    WSAEVENT ev = WSACreateEvent();
    CHECK(WSAEventSelect(acc, ev, FD_READ | FD_CLOSE) == 0, "WSAEventSelect");
    char buf[64] = {0};
    CHECK(recv(acc, buf, sizeof buf, 0) == SOCKET_ERROR && WSAGetLastError() == WSAEWOULDBLOCK, "recv ohne Daten");
    CHECK(send(cl, "Nocta", 5, 0) == 5, "send");
    CHECK(WSAWaitForMultipleEvents(1, &ev, FALSE, 5000, FALSE) == WSA_WAIT_EVENT_0, "Ereignis");
    WSANETWORKEVENTS ne;
    CHECK(WSAEnumNetworkEvents(acc, ev, &ne) == 0 && (ne.lNetworkEvents & FD_READ), "FD_READ");
    CHECK(recv(acc, buf, sizeof buf, 0) == 5 && memcmp(buf, "Nocta", 5) == 0, "recv");

    /* Gegenrichtung mit WSASend/WSARecv-Puffern */
    WSABUF wb[2] = {{2, "He"}, {3, "llo"}};
    DWORD sent = 0;
    CHECK(WSASend(acc, wb, 2, &sent, 0, NULL, NULL) == 0 && sent == 5, "WSASend");
    fd_set rs;
    FD_ZERO(&rs);
    FD_SET(cl, &rs);
    CHECK(select(0, &rs, NULL, NULL, &tv) == 1, "select lesbar");
    memset(buf, 0, sizeof buf);
    CHECK(recv(cl, buf, sizeof buf, 0) == 5 && strcmp(buf, "Hello") == 0, "recv Hello");

    /* Schließen meldet FD_CLOSE */
    closesocket(cl);
    CHECK(WSAWaitForMultipleEvents(1, &ev, FALSE, 5000, FALSE) == WSA_WAIT_EVENT_0, "Ereignis Close");
    CHECK(WSAEnumNetworkEvents(acc, ev, &ne) == 0 && (ne.lNetworkEvents & FD_CLOSE), "FD_CLOSE");
    WSACloseEvent(ev);
    closesocket(acc);
    closesocket(srv);

    /* Namen und Adressen */
    struct addrinfo hints = {0}, *res = NULL;
    hints.ai_family = AF_INET;
    hints.ai_socktype = SOCK_STREAM;
    CHECK(getaddrinfo("127.0.0.1", "22", &hints, &res) == 0 && res, "getaddrinfo");
    CHECK(res->ai_family == AF_INET && res->ai_addrlen == sizeof(struct sockaddr_in), "ADDRINFO");
    CHECK(ntohs(((struct sockaddr_in *)res->ai_addr)->sin_port) == 22, "Port");
    freeaddrinfo(res);
    struct in6_addr a6;
    char txt[64];
    CHECK(inet_pton(AF_INET6, "::1", &a6) == 1, "inet_pton");
    CHECK(inet_ntop(AF_INET6, &a6, txt, sizeof txt) && strcmp(txt, "::1") == 0, "inet_ntop");
    CHECK(inet_addr("10.1.2.3") == htonl(0x0A010203), "inet_addr");
    CHECK(getsockname(12345, (struct sockaddr *)&a, &len) == SOCKET_ERROR && WSAGetLastError() == WSAENOTSOCK, "WSAENOTSOCK");
    WSACleanup();
    printf("netz=ok\n");
    return 0;
}

/* Zweiter Socket auf dieselbe Verbindung, wie ihn Rusts TcpStream::try_clone anlegt */
static SOCKET oeffnen(WSAPROTOCOL_INFOW *pi) {
    return WSASocketW(pi->iAddressFamily, pi->iSocketType, pi->iProtocol, pi, 0, WSA_FLAG_OVERLAPPED);
}

/* Kindprozess: Beschreibung von stdin lesen, Socket öffnen, antworten */
static int socketkind(void) {
    WSADATA wd;
    CHECK(WSAStartup(MAKEWORD(2, 2), &wd) == 0, "WSAStartup im Kind");
    WSAPROTOCOL_INFOW pi;
    DWORD n = 0;
    CHECK(ReadFile(GetStdHandle(STD_INPUT_HANDLE), &pi, sizeof pi, &n, NULL) && n == sizeof pi, "Beschreibung lesen");
    SOCKET s = WSASocketW(FROM_PROTOCOL_INFO, FROM_PROTOCOL_INFO, FROM_PROTOCOL_INFO, &pi, 0, WSA_FLAG_OVERLAPPED);
    CHECK(s != INVALID_SOCKET, "Socket im Kind");
    CHECK(send(s, "Kind", 4, 0) == 4, "send im Kind");
    closesocket(s);
    return 0;
}

static int socketdoppel(void) {
    WSADATA wd;
    CHECK(WSAStartup(MAKEWORD(2, 2), &wd) == 0, "WSAStartup");
    struct sockaddr_in a = {0}, b = {0};
    a.sin_family = AF_INET;
    a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    int len = sizeof a;
    SOCKET srv = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP), cl = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    CHECK(bind(srv, (struct sockaddr *)&a, sizeof a) == 0 && listen(srv, 5) == 0, "listen");
    CHECK(getsockname(srv, (struct sockaddr *)&a, &len) == 0, "getsockname");

    /* lauschenden Socket verdoppeln, Original schließen: Die Kopie nimmt weiter an */
    WSAPROTOCOL_INFOW pi;
    CHECK(WSADuplicateSocketW(srv, GetCurrentProcessId(), &pi) == 0, "WSADuplicateSocketW");
    CHECK(pi.iAddressFamily == AF_INET && pi.iSocketType == SOCK_STREAM && pi.iProtocol == IPPROTO_TCP, "Beschreibung");
    SOCKET srv2 = oeffnen(&pi);
    CHECK(srv2 != INVALID_SOCKET && srv2 != srv, "zweiter Socket");
    CHECK(oeffnen(&pi) == INVALID_SOCKET && WSAGetLastError() == WSAEINVAL, "nur einmal öffnen");
    closesocket(srv);
    CHECK(connect(cl, (struct sockaddr *)&a, sizeof a) == 0, "connect");
    SOCKET acc = accept(srv2, NULL, NULL);
    CHECK(acc != INVALID_SOCKET, "accept auf der Kopie");

    /* Verbindung verdoppeln (A-Fassung): lesen auf der einen, schreiben auf der anderen Seite */
    WSAPROTOCOL_INFOA pa;
    CHECK(WSADuplicateSocketA(acc, GetCurrentProcessId(), &pa) == 0 && !strcmp(pa.szProtocol, "TCP/IP"), "WSADuplicateSocketA");
    SOCKET acc2 = WSASocketA(pa.iAddressFamily, pa.iSocketType, pa.iProtocol, &pa, 0, WSA_FLAG_OVERLAPPED);
    CHECK(acc2 != INVALID_SOCKET, "WSASocketA");
    len = sizeof b;
    CHECK(getsockname(acc2, (struct sockaddr *)&b, &len) == 0 && b.sin_port == a.sin_port, "gleiche Adresse");
    char buf[16] = {0};
    CHECK(send(cl, "Frage", 5, 0) == 5 && recv(acc, buf, sizeof buf, 0) == 5 && !memcmp(buf, "Frage", 5), "Frage");
    closesocket(acc);
    CHECK(send(acc2, "Antwort", 7, 0) == 7 && recv(cl, buf, sizeof buf, 0) == 7 && !memcmp(buf, "Antwort", 7), "Antwort");

    /* an einen anderen Prozess weitergeben */
    SECURITY_ATTRIBUTES sa = {sizeof sa, NULL, TRUE};
    HANDLE rd, wr;
    CHECK(CreatePipe(&rd, &wr, &sa, 0) && SetHandleInformation(wr, HANDLE_FLAG_INHERIT, 0), "CreatePipe");
    char self[MAX_PATH], cmd[MAX_PATH + 32];
    GetModuleFileNameA(NULL, self, sizeof self);
    snprintf(cmd, sizeof cmd, "\"%s\" socketkind", self);
    STARTUPINFOA si = {sizeof si};
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdInput = rd;
    si.hStdOutput = GetStdHandle(STD_OUTPUT_HANDLE);
    si.hStdError = GetStdHandle(STD_ERROR_HANDLE);
    PROCESS_INFORMATION p;
    fflush(stdout);
    CHECK(CreateProcessA(NULL, cmd, NULL, NULL, TRUE, 0, NULL, NULL, &si, &p), "CreateProcess");
    CHECK(WSADuplicateSocketW(acc2, p.dwProcessId, &pi) == 0, "WSADuplicateSocketW für das Kind");
    closesocket(acc2);
    DWORD n = 0, code = 99;
    CHECK(WriteFile(wr, &pi, sizeof pi, &n, NULL) && n == sizeof pi, "Beschreibung schicken");
    CHECK(WaitForSingleObject(p.hProcess, 20000) == WAIT_OBJECT_0 && GetExitCodeProcess(p.hProcess, &code) && code == 0, "Kind");
    CHECK(recv(cl, buf, sizeof buf, 0) == 4 && !memcmp(buf, "Kind", 4), "Antwort des Kindes");
    /* Erst wenn alle Kopien zu sind, endet die Verbindung */
    CHECK(recv(cl, buf, sizeof buf, 0) == 0, "Verbindungsende");

    /* Der Server hat zuerst aufgelegt, seine alte Verbindung hängt noch nach (TIME_WAIT): Unter
     * Windows ist der Port trotzdem sofort wieder frei. Ein zweiter Lauscher bekommt ihn nicht. */
    closesocket(cl);
    closesocket(srv2);
    srv = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    int reuse = 9;
    len = sizeof reuse;
    CHECK(bind(srv, (struct sockaddr *)&a, sizeof a) == 0 && listen(srv, 5) == 0, "Port sofort wieder belegen");
    CHECK(getsockopt(srv, SOL_SOCKET, SO_REUSEADDR, (char *)&reuse, &len) == 0 && reuse == 0, "SO_REUSEADDR");
    srv2 = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    CHECK(bind(srv2, (struct sockaddr *)&a, sizeof a) == SOCKET_ERROR && WSAGetLastError() == WSAEADDRINUSE, "Port belegt");
    closesocket(srv);

    /* Niemand lauscht mehr: select meldet das Scheitern in exceptfds, auch wenn writefds dabei ist,
     * und SO_ERROR nennt danach den Grund (so arbeitet Rusts connect_timeout) */
    cl = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    u_long on = 1;
    CHECK(ioctlsocket(cl, FIONBIO, &on) == 0, "FIONBIO");
    CHECK(connect(cl, (struct sockaddr *)&a, sizeof a) == SOCKET_ERROR && WSAGetLastError() == WSAEWOULDBLOCK, "connect läuft");
    fd_set ws, es;
    FD_ZERO(&ws);
    FD_SET(cl, &ws);
    es = ws;
    struct timeval tv = {5, 0};
    CHECK(select(0, NULL, &ws, &es, &tv) == 1 && FD_ISSET(cl, &es) && !FD_ISSET(cl, &ws), "select nach Ablehnung");
    int err = 0;
    len = sizeof err;
    CHECK(getsockopt(cl, SOL_SOCKET, SO_ERROR, (char *)&err, &len) == 0 && err == WSAECONNREFUSED, "SO_ERROR");

    /* Verzeichniseintrag ohne Socket: neuer Socket nach den Angaben */
    memset(&pi, 0, sizeof pi);
    pi.iAddressFamily = AF_INET;
    pi.iSocketType = SOCK_DGRAM;
    pi.iProtocol = IPPROTO_UDP;
    SOCKET udp = WSASocketW(FROM_PROTOCOL_INFO, FROM_PROTOCOL_INFO, FROM_PROTOCOL_INFO, &pi, 0, 0);
    int type = 0;
    len = sizeof type;
    CHECK(udp != INVALID_SOCKET && getsockopt(udp, SOL_SOCKET, SO_TYPE, (char *)&type, &len) == 0 && type == SOCK_DGRAM, "UDP");

    CHECK(WSADuplicateSocketW(12345, GetCurrentProcessId(), &pi) == SOCKET_ERROR && WSAGetLastError() == WSAENOTSOCK, "WSAENOTSOCK");
    CHECK(WSADuplicateSocketW(udp, 0x7ffffff0, &pi) == SOCKET_ERROR && WSAGetLastError() == WSAEINVAL, "unbekannter Prozess");
    closesocket(udp);
    closesocket(cl);
    closesocket(srv2);
    CloseHandle(rd);
    CloseHandle(wr);
    CloseHandle(p.hThread);
    CloseHandle(p.hProcess);
    WSACleanup();
    printf("socketdoppel=ok\n");
    return 0;
}

static int krypto(void) {
    const BYTE data[] = "Nocta";
    char b64[64];
    DWORD n = sizeof b64;
    CHECK(CryptBinaryToStringA(data, 5, CRYPT_STRING_BASE64 | CRYPT_STRING_NOCRLF, b64, &n), "CryptBinaryToString");
    CHECK(strcmp(b64, "Tm9jdGE=") == 0, "Base64");
    BYTE back[16];
    DWORD bn = sizeof back;
    CHECK(CryptStringToBinaryA(b64, 0, CRYPT_STRING_BASE64, back, &bn, NULL, NULL) && bn == 5, "CryptStringToBinary");
    HCRYPTPROV prov;
    CHECK(CryptAcquireContextW(&prov, NULL, NULL, PROV_RSA_FULL, CRYPT_VERIFYCONTEXT), "CryptAcquireContext");
    BYTE rnd[32] = {0}, zero[32] = {0};
    CHECK(CryptGenRandom(prov, sizeof rnd, rnd) && memcmp(rnd, zero, 32) != 0, "CryptGenRandom");
    CHECK(CryptReleaseContext(prov, 0), "CryptReleaseContext");
    char secret[32] = "Passwort 1234567890 abcdefghijk";
    char copy[32];
    memcpy(copy, secret, 32);
    CHECK(CryptProtectMemory(secret, 32, CRYPTPROTECTMEMORY_SAME_PROCESS) && memcmp(secret, copy, 32) != 0, "CryptProtectMemory");
    CHECK(CryptUnprotectMemory(secret, 32, CRYPTPROTECTMEMORY_SAME_PROCESS) && memcmp(secret, copy, 32) == 0, "CryptUnprotectMemory");
    printf("krypto=ok\n");
    return 0;
}

static int prozesse(void) {
    HANDLE snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS | TH32CS_SNAPMODULE, 0);
    CHECK(snap != INVALID_HANDLE_VALUE, "CreateToolhelp32Snapshot");
    PROCESSENTRY32W pe = {sizeof pe};
    int found = 0;
    for (BOOL ok = Process32FirstW(snap, &pe); ok; ok = Process32NextW(snap, &pe))
        if (pe.th32ProcessID == GetCurrentProcessId() && wcsstr(pe.szExeFile, L"netshell")) found = 1;
    CHECK(found, "eigener Prozess in der Liste");
    MODULEENTRY32W me = {sizeof me};
    CHECK(Module32FirstW(snap, &me), "Module32First");
    CloseHandle(snap);
    WCHAR path[MAX_PATH];
    CHECK(GetModuleFileNameExW(GetCurrentProcess(), NULL, path, MAX_PATH) && wcsstr(path, L"netshell.exe"), "GetModuleFileNameEx");
    PROCESS_MEMORY_COUNTERS pmc = {sizeof pmc};
    CHECK(GetProcessMemoryInfo(GetCurrentProcess(), &pmc, sizeof pmc) && pmc.WorkingSetSize > 0, "GetProcessMemoryInfo");
    MODULEINFO mi;
    CHECK(GetModuleInformation(GetCurrentProcess(), GetModuleHandleW(NULL), &mi, sizeof mi) && mi.lpBaseOfDll == GetModuleHandleW(NULL) && mi.SizeOfImage > 0, "GetModuleInformation");
    printf("prozesse=ok\n");
    return 0;
}

static int shell(void) {
    WCHAR dir[MAX_PATH];
    GetModuleFileNameW(NULL, dir, MAX_PATH);
    PathRemoveFileSpecW(dir);
    IShellFolder *desk, *folder;
    CHECK(SHGetDesktopFolder(&desk) == S_OK, "SHGetDesktopFolder");
    LPITEMIDLIST pidl;
    ULONG eaten, attrs = SFGAO_FOLDER;
    CHECK(IShellFolder_ParseDisplayName(desk, NULL, NULL, dir, &eaten, &pidl, &attrs) == S_OK && (attrs & SFGAO_FOLDER), "ParseDisplayName");
    WCHAR back[MAX_PATH];
    CHECK(SHGetPathFromIDListW(pidl, back) && lstrcmpiW(back, dir) == 0, "SHGetPathFromIDList");
    CHECK(IShellFolder_BindToObject(desk, pidl, NULL, &IID_IShellFolder, (void **)&folder) == S_OK, "BindToObject");
    IEnumIDList *en;
    CHECK(IShellFolder_EnumObjects(folder, NULL, SHCONTF_NONFOLDERS, &en) == S_OK, "EnumObjects");
    LPITEMIDLIST child;
    int found = 0;
    while (IEnumIDList_Next(en, 1, &child, NULL) == S_OK) {
        STRRET sr;
        WCHAR name[MAX_PATH];
        if (IShellFolder_GetDisplayNameOf(folder, child, SHGDN_INFOLDER, &sr) == S_OK && StrRetToBufW(&sr, child, name, MAX_PATH) == S_OK &&
            lstrcmpiW(name, L"netshell.exe") == 0) {
            found = 1;
            /* volle Form und ILCombine */
            LPITEMIDLIST full = ILCombine(pidl, child);
            WCHAR p[MAX_PATH];
            CHECK(SHGetPathFromIDListW(full, p) && wcsstr(p, L"netshell.exe"), "ILCombine");
            ILFree(full);
        }
        CoTaskMemFree(child);
    }
    IEnumIDList_Release(en);
    CHECK(found, "netshell.exe aufgezählt");
    IShellFolder_Release(folder);
    ILFree(pidl);
    IShellFolder_Release(desk);

    /* System-Bildliste und Symbole */
    SHFILEINFOW fi = {0};
    HIMAGELIST sys = (HIMAGELIST)SHGetFileInfoW(dir, 0, &fi, sizeof fi, SHGFI_SYSICONINDEX | SHGFI_SMALLICON);
    CHECK(sys != NULL && fi.iIcon >= 0, "SHGetFileInfo SYSICONINDEX");
    int cx = 0, cy = 0;
    CHECK(ImageList_GetIconSize(sys, &cx, &cy) && cx == 16 && ImageList_GetImageCount(sys) > fi.iIcon, "System-Bildliste");
    CHECK(SHGetFileInfoW(dir, 0, &fi, sizeof fi, SHGFI_ICON | SHGFI_SMALLICON) && fi.hIcon, "SHGFI_ICON");
    DestroyIcon(fi.hIcon);

    /* ImageList_Write/Read in einen Speicherstrom und zurück */
    IStream *st = SHCreateMemStream(NULL, 0);
    CHECK(st && ImageList_Write(sys, st), "ImageList_Write");
    LARGE_INTEGER zero = {0};
    IStream_Seek(st, zero, STREAM_SEEK_SET, NULL);
    HIMAGELIST copy = ImageList_Read(st);
    CHECK(copy && ImageList_GetImageCount(copy) == ImageList_GetImageCount(sys), "ImageList_Read");
    ImageList_Destroy(copy);
    IStream_Release(st);
    printf("shell=ok\n");
    return 0;
}

static int od_measured_field, od_measured_item, od_drawn_field;
static LONG_PTR od_field_data = -1;
static LRESULT CALLBACK od_owner(HWND h, UINT m, WPARAM wp, LPARAM lp) {
    if (m == WM_MEASUREITEM) {
        MEASUREITEMSTRUCT *mi = (MEASUREITEMSTRUCT *)lp;
        if (mi->CtlType == ODT_COMBOBOX && mi->itemID == (UINT)-1) { od_measured_field++; mi->itemHeight = 21; }
        else if (mi->CtlType == ODT_COMBOBOX) { od_measured_item++; mi->itemHeight = 18; }
        return TRUE;
    }
    if (m == WM_DRAWITEM) {
        DRAWITEMSTRUCT *di = (DRAWITEMSTRUCT *)lp;
        if (di->CtlType == ODT_COMBOBOX && (di->itemState & ODS_COMBOBOXEDIT) && di->hDC) {
            od_drawn_field++;
            od_field_data = (LONG_PTR)di->itemData;
            FillRect(di->hDC, &di->rcItem, GetStockObject(BLACK_BRUSH));
        }
        return TRUE;
    }
    return DefWindowProcW(h, m, wp, lp);
}

static int sonstiges(void) {
    /* Owner-Draw-Kombinationsfeld (VCL csOwnerDrawFixed) */
    WNDCLASSW wc = {0};
    wc.lpfnWndProc = od_owner;
    wc.lpszClassName = L"NoctaOdOwner";
    CHECK(RegisterClassW(&wc), "RegisterClass");
    HWND top = CreateWindowExW(0, L"NoctaOdOwner", L"Besitzer", WS_OVERLAPPEDWINDOW, 0, 0, 300, 200, NULL, NULL, NULL, NULL);
    HWND cb = CreateWindowExW(0, L"COMBOBOX", L"", WS_CHILD | WS_VISIBLE | CBS_DROPDOWNLIST | CBS_OWNERDRAWFIXED, 0, 0, 150, 200, top,
                              (HMENU)5, NULL, NULL);
    CHECK(top && cb, "Owner-Draw-COMBOBOX");
    CHECK(od_measured_field == 1 && od_measured_item == 1, "WM_MEASUREITEM Feld/Eintrag");
    CHECK(SendMessageW(cb, CB_GETITEMHEIGHT, (WPARAM)-1, 0) == 21 && SendMessageW(cb, CB_GETITEMHEIGHT, 0, 0) == 18, "CB_GETITEMHEIGHT");
    SendMessageW(cb, CB_ADDSTRING, 0, 111);
    SendMessageW(cb, CB_ADDSTRING, 0, 222);
    CHECK(SendMessageW(cb, CB_GETITEMDATA, 1, 0) == 222, "Elementdaten");
    SendMessageW(cb, CB_SETCURSEL, 1, 0);
    SendMessageW(cb, WM_PAINT, 0, 0);
    CHECK(od_drawn_field >= 1 && od_field_data == 222, "WM_DRAWITEM ODS_COMBOBOXEDIT");

    /* Drehfeld mit Partner-Textfeld (UDS_AUTOBUDDY, UDS_SETBUDDYINT, UDS_ALIGNRIGHT) */
    HWND ed = CreateWindowExW(0, L"EDIT", L"", WS_CHILD | WS_VISIBLE, 0, 40, 100, 24, top, (HMENU)6, NULL, NULL);
    HWND ud = CreateWindowExW(0, UPDOWN_CLASSW, L"", WS_CHILD | WS_VISIBLE | UDS_AUTOBUDDY | UDS_SETBUDDYINT | UDS_ALIGNRIGHT, 0, 0, 16, 0, top,
                              (HMENU)7, NULL, NULL);
    CHECK(ed && ud && (HWND)SendMessageW(ud, UDM_GETBUDDY, 0, 0) == ed, "UDS_AUTOBUDDY");
    RECT er, ur;
    GetWindowRect(ed, &er);
    GetWindowRect(ud, &ur);
    CHECK(ur.left < er.right + 2 && ur.left >= er.right - 4 && ur.top == er.top, "UDS_ALIGNRIGHT");
    SendMessageW(ud, UDM_SETRANGE32, 0, 1000);
    SendMessageW(ud, UDM_SETPOS32, 0, 1234);
    WCHAR et[32];
    GetWindowTextW(ed, et, 32);
    CHECK(SendMessageW(ud, UDM_GETPOS32, 0, 0) == 1000 && wcscmp(et, L"1.000") == 0, "UDM_SETPOS32 + Partnertext");
    int udh = ur.bottom - ur.top;
    SendMessageW(ud, WM_LBUTTONDOWN, MK_LBUTTON, MAKELPARAM(4, udh - 3));
    SendMessageW(ud, WM_LBUTTONUP, 0, MAKELPARAM(4, udh - 3));
    GetWindowTextW(ed, et, 32);
    CHECK(SendMessageW(ud, UDM_GETPOS32, 0, 0) == 999 && wcscmp(et, L"999") == 0, "Klick auf Pfeil nach unten");
    SetWindowTextW(ed, L"42");
    BOOL bad = TRUE;
    CHECK(SendMessageW(ud, UDM_GETPOS32, 0, (LPARAM)&bad) == 42 && !bad, "Position aus dem Partner");

    /* CreateDIBitmap mit CBM_INIT */
    BITMAPINFO bi = {0};
    bi.bmiHeader.biSize = sizeof bi.bmiHeader;
    bi.bmiHeader.biWidth = 2;
    bi.bmiHeader.biHeight = -2;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    DWORD px[4] = {0x00FF0000, 0x0000FF00, 0x000000FF, 0x00FFFFFF};
    HDC screen = GetDC(NULL);
    HBITMAP bm = CreateDIBitmap(screen, &bi.bmiHeader, CBM_INIT, px, &bi, DIB_RGB_COLORS);
    CHECK(bm != NULL, "CreateDIBitmap");
    HDC mdc = CreateCompatibleDC(screen);
    SelectObject(mdc, bm);
    CHECK(GetPixel(mdc, 0, 0) == RGB(255, 0, 0) && GetPixel(mdc, 0, 1) == RGB(0, 0, 255), "CreateDIBitmap Pixel");
    DeleteDC(mdc);
    DeleteObject(bm);
    ReleaseDC(NULL, screen);

    /* FindFirstChangeNotification */
    char dir[MAX_PATH], file[MAX_PATH];
    GetTempPathA(sizeof dir, dir);
    snprintf(dir + strlen(dir), sizeof dir - strlen(dir), "nocta_watch_%lu", GetCurrentProcessId());
    CHECK(CreateDirectoryA(dir, NULL), "CreateDirectory");
    HANDLE w = FindFirstChangeNotificationA(dir, FALSE, FILE_NOTIFY_CHANGE_FILE_NAME);
    CHECK(w != INVALID_HANDLE_VALUE, "FindFirstChangeNotification");
    CHECK(WaitForSingleObject(w, 0) == WAIT_TIMEOUT, "noch keine Änderung");
    snprintf(file, sizeof file, "%s\\neu.txt", dir);
    HANDLE f = CreateFileA(file, GENERIC_WRITE, 0, NULL, CREATE_NEW, 0, NULL);
    CHECK(f != INVALID_HANDLE_VALUE, "CreateFile");
    CloseHandle(f);
    CHECK(WaitForSingleObject(w, 5000) == WAIT_OBJECT_0, "Änderung gemeldet");
    CHECK(FindNextChangeNotification(w), "FindNextChangeNotification");
    CHECK(WaitForSingleObject(w, 300) == WAIT_TIMEOUT, "zurückgestellt");
    DeleteFileA(file);
    CHECK(WaitForSingleObject(w, 5000) == WAIT_OBJECT_0, "Löschen gemeldet");
    CHECK(FindCloseChangeNotification(w), "FindCloseChangeNotification");
    CHECK(FindFirstChangeNotificationA(file, FALSE, FILE_NOTIFY_CHANGE_FILE_NAME) == INVALID_HANDLE_VALUE, "fehlender Ordner");
    RemoveDirectoryA(dir);

    /* Kein Infobereich: Shell_NotifyIcon scheitert wahrheitsgemäß */
    NOTIFYICONDATAW nid = {sizeof nid};
    nid.hWnd = top;
    CHECK(!Shell_NotifyIconW(NIM_ADD, &nid), "Shell_NotifyIcon");
    DestroyWindow(top);

    WCHAR prod[39];
    CHECK(MsiEnumRelatedProductsW(L"{029F9450-CFEF-4408-A2BB-B69ECE29EB18}", 0, 0, prod) == ERROR_NO_MORE_ITEMS, "MsiEnumRelatedProducts");
    CHECK(MsiQueryProductStateW(L"{029F9450-CFEF-4408-A2BB-B69ECE29EB18}") == INSTALLSTATE_UNKNOWN, "MsiQueryProductState");
    printf("sonstiges=ok\n");
    return 0;
}

/* Ansichtseinstellungen: Vorgabe, dann über die Registry geändert; nicht Gefragtes bleibt aus */
static int ansicht(void) {
    SHELLFLAGSTATE s;
    HKEY k;
    DWORD show = 1, ext = 0;
    memset(&s, 0xff, sizeof s);
    SHGetSettings(&s, SSF_SHOWALLOBJECTS | SSF_SHOWEXTENSIONS | SSF_DOUBLECLICKINWEBVIEW);
    if (s.fShowAllObjects || s.fShowExtensions || !s.fDoubleClickInWebView || s.fShowInfoTip) return printf("ansicht vorgabe\n");
    RegCreateKeyW(HKEY_CURRENT_USER, L"Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced", &k);
    RegSetValueExW(k, L"Hidden", 0, REG_DWORD, (BYTE *)&show, 4);
    RegSetValueExW(k, L"HideFileExt", 0, REG_DWORD, (BYTE *)&ext, 4);
    SHGetSettings(&s, SSF_SHOWALLOBJECTS | SSF_SHOWEXTENSIONS | SSF_SHOWSYSFILES);
    RegDeleteValueW(k, L"Hidden");
    RegDeleteValueW(k, L"HideFileExt");
    RegCloseKey(k);
    if (!s.fShowAllObjects || !s.fShowExtensions || s.fShowSysFiles) return printf("ansicht registry\n");
    printf("ansicht=ok\n");
    return 0;
}

int main(int argc, char **argv) {
    if (argc > 1 && !strcmp(argv[1], "socketkind")) return socketkind();
    CoInitialize(NULL);
    if (netz() || socketdoppel() || krypto() || prozesse() || shell() || ansicht() || sonstiges()) return 1;
    printf("fertig\n");
    return 0;
}
