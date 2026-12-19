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

static int sonstiges(void) {
    WCHAR prod[39];
    CHECK(MsiEnumRelatedProductsW(L"{029F9450-CFEF-4408-A2BB-B69ECE29EB18}", 0, 0, prod) == ERROR_NO_MORE_ITEMS, "MsiEnumRelatedProducts");
    CHECK(MsiQueryProductStateW(L"{029F9450-CFEF-4408-A2BB-B69ECE29EB18}") == INSTALLSTATE_UNKNOWN, "MsiQueryProductState");
    printf("sonstiges=ok\n");
    return 0;
}

int main(void) {
    CoInitialize(NULL);
    if (netz() || krypto() || prozesse() || shell() || sonstiges()) return 1;
    printf("fertig\n");
    return 0;
}
