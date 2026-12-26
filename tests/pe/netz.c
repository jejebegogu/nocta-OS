/* Abrufe über WinHTTP: sofort, im Hintergrund, verschlüsselt und als WebSocket. Der Server steckt im Test. */
#include <windows.h>
#include <winhttp.h>
#include <wincrypt.h>
#include <stdio.h>

#ifndef WINHTTP_OPTION_DECOMPRESSION
#define WINHTTP_OPTION_DECOMPRESSION 118
#endif

static HINTERNET session, connection;
static WCHAR agent[] = L"Netz/1";

static HINTERNET request(const WCHAR *verb, const WCHAR *path, DWORD flags)
{
    return WinHttpOpenRequest(connection, verb, path, NULL, WINHTTP_NO_REFERER, WINHTTP_DEFAULT_ACCEPT_TYPES, flags);
}
/* Kopf und Inhalt einer Antwort ausgeben */
static void show(const char *what, HINTERNET r)
{
    DWORD status = 0, n = sizeof status, got, total = 0;
    WCHAR type[64] = L"-";
    char body[4096];
    if (!WinHttpReceiveResponse(r, NULL)) {
        printf("%s: Fehler %lu\n", what, GetLastError());
        return;
    }
    WinHttpQueryHeaders(r, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, NULL, &status, &n, NULL);
    n = sizeof type;
    WinHttpQueryHeaders(r, WINHTTP_QUERY_CONTENT_TYPE, NULL, type, &n, NULL);
    do {
        DWORD have = 0;
        if (!WinHttpQueryDataAvailable(r, &have)) { printf("%s: Daten %lu\n", what, GetLastError()); return; }
        if (!have) break;
        if (have > sizeof body - 1 - total) have = sizeof body - 1 - total;
        if (!WinHttpReadData(r, body + total, have, &got)) { printf("%s: Lesen %lu\n", what, GetLastError()); return; }
        total += got;
    } while (got);
    body[total] = 0;
    printf("%s: %lu %ls [%s]\n", what, status, type, body);
}
static void get(const char *what, const WCHAR *path)
{
    HINTERNET r = request(NULL, path, 0);
    if (!WinHttpSendRequest(r, WINHTTP_NO_ADDITIONAL_HEADERS, 0, NULL, 0, 0, 0)) printf("%s: Senden %lu\n", what, GetLastError());
    else show(what, r);
    WinHttpCloseHandle(r);
}

static int plain(int port)
{
    HINTERNET r;
    DWORD n, v, sup, first, target, i;
    WCHAR text[512];
    SYSTEMTIME st;
    WCHAR *proxy_types[] = { L"text/a", L"text/b", NULL };
    session = WinHttpOpen(agent, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, NULL, NULL, 0);
    connection = WinHttpConnect(session, L"127.0.0.1", (INTERNET_PORT)port, 0);
    get("einfach", L"/echo?a b#weg");
    get("Stuecke", L"/stuecke");
    get("bis Schluss", L"/schluss");
    get("Umleitung", L"/hin");
    get("Kreis", L"/kreis");
    get("Cookie", L"/echo");

    /* Inhalt in zwei Teilen, eigene Kopffelder */
    r = WinHttpOpenRequest(connection, L"POST", L"/echo", NULL, L"http://her/", (LPCWSTR *)proxy_types, 0);
    printf("Felder %d", WinHttpAddRequestHeaders(r, L"X-Eins: 1\r\nX-Zwei: 2\r\n", (DWORD)-1, WINHTTP_ADDREQ_FLAG_ADD));
    printf(" %d", WinHttpAddRequestHeaders(r, L"X-Eins: neu", (DWORD)-1, WINHTTP_ADDREQ_FLAG_REPLACE));
    i = WinHttpAddRequestHeaders(r, L"X-Zwei: 3", (DWORD)-1, WINHTTP_ADDREQ_FLAG_ADD_IF_NEW);
    printf(" %lu %lu\n", i, GetLastError());
    v = WinHttpSendRequest(r, L"X-Drei: 3", (DWORD)-1, "Anfang ", 7, 11, 0);
    n = 0;
    i = WinHttpWriteData(r, "Ende", 4, &n);
    printf("gesendet %lu %lu %lu\n", v, i, n);
    show("Post", r);
    WinHttpCloseHandle(r);

    /* Was der Kopf der Antwort hergibt */
    r = request(L"GET", L"/kopf", WINHTTP_FLAG_REFRESH);
    n = sizeof v;
    i = WinHttpQueryHeaders(r, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, NULL, &v, &n, NULL);
    printf("vorher %lu %lu\n", i, GetLastError());
    WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 0);
    WinHttpReceiveResponse(r, NULL);
    n = 0;
    i = WinHttpQueryHeaders(r, WINHTTP_QUERY_CUSTOM, L"x-mehr", NULL, &n, NULL);
    printf("Laenge %lu %lu %lu\n", i, GetLastError(), n);
    for (i = 0, n = sizeof text; WinHttpQueryHeaders(r, WINHTTP_QUERY_CUSTOM, L"X-Mehr", text, &n, &i); n = sizeof text)
        printf("Mehr %lu %ls %lu\n", i, text, n);
    printf("dann %lu\n", GetLastError());
    n = sizeof st;
    i = WinHttpQueryHeaders(r, WINHTTP_QUERY_LAST_MODIFIED | WINHTTP_QUERY_FLAG_SYSTEMTIME, NULL, &st, &n, NULL);
    printf("Datum %lu %u-%02u-%02u %02u:%02u:%02u Tag %u\n", i, st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond, st.wDayOfWeek);
    WinHttpTimeFromSystemTime(&st, text);
    printf("%ls %d\n", text, WinHttpTimeToSystemTime(text, &st));
    n = sizeof text;
    WinHttpQueryHeaders(r, WINHTTP_QUERY_STATUS_TEXT, NULL, text, &n, NULL);
    printf("Text %ls %lu, ", text, n);
    n = sizeof text;
    WinHttpQueryHeaders(r, WINHTTP_QUERY_VERSION, NULL, text, &n, NULL);
    printf("%ls\n", text);
    n = sizeof text;
    i = WinHttpQueryOption(r, WINHTTP_OPTION_URL, text, &n);
    printf("URL %lu %s\n", i, wcsstr(text, L"/kopf") ? "ja" : "nein");
    n = sizeof v;
    WinHttpQueryOption(r, WINHTTP_OPTION_HANDLE_TYPE, &v, &n);
    printf("Art %lu %lu\n", v, n);
    WinHttpCloseHandle(r);

    /* damit fängt jede Sitzung von Office an; wer hier ablehnt, bekommt keine Abrufe zu sehen */
    v = WINHTTP_ENABLE_PASSPORT_AUTH;
    printf("Passport %d\n", WinHttpSetOption(session, WINHTTP_OPTION_CONFIGURE_PASSPORT_AUTH, &v, sizeof v));
    v = WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH;
    WinHttpSetOption(session, WINHTTP_OPTION_AUTOLOGON_POLICY, &v, sizeof v);
    v = 9;
    n = sizeof v;
    WinHttpQueryOption(session, WINHTTP_OPTION_AUTOLOGON_POLICY, &v, &n);
    printf("Anmeldestufe %lu\n", v);

    /* gepackt */
    v = 3;
    printf("Entpacken %d\n", WinHttpSetOption(session, WINHTTP_OPTION_DECOMPRESSION, &v, sizeof v));
    r = request(NULL, L"/gzip", 0);
    printf("je Anfrage %d\n", WinHttpSetOption(r, WINHTTP_OPTION_DECOMPRESSION, &v, sizeof v));
    WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 0);
    show("gzip", r);
    WinHttpCloseHandle(r);
    get("roh", L"/gzip-laenge");

    /* Umleitung selbst ansehen, Anmeldung */
    r = request(NULL, L"/hin", 0);
    v = WINHTTP_DISABLE_REDIRECTS;
    WinHttpSetOption(r, WINHTTP_OPTION_DISABLE_FEATURE, &v, sizeof v);
    WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 0);
    show("ohne Umleitung", r);
    WinHttpCloseHandle(r);
    r = request(NULL, L"/geheim", 0);
    WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 0);
    show("ohne Anmeldung", r);
    i = WinHttpQueryAuthSchemes(r, &sup, &first, &target);
    printf("Verfahren %lu %lu %lu %lu\n", i, sup, first, target);
    WinHttpSetCredentials(r, target, first, L"ich", L"pass:wort", NULL);
    WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 0);
    show("mit Anmeldung", r);
    WinHttpCloseHandle(r);

    /* Fristen und Fehler */
    r = request(NULL, L"/langsam", 0);
    WinHttpSetTimeouts(r, 0, 1000, 1000, 300);
    v = 300;
    WinHttpSetOption(r, WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, &v, sizeof v);
    WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 0);
    show("Frist", r);
    WinHttpCloseHandle(r);
    get("kaputt", L"/kaputt");
    get("abgerissen", L"/abgerissen");
    i = WinHttpCloseHandle(r);
    printf("zu %lu %lu\n", i, GetLastError());
    i = WinHttpReceiveResponse(session, NULL);
    printf("falsch %lu %lu\n", i, GetLastError());
    WinHttpCloseHandle(connection);
    connection = WinHttpConnect(session, L"gibts-nicht.invalid", 80, 0);
    get("Name", L"/");
    WinHttpCloseHandle(connection);
    connection = WinHttpConnect(session, L"127.0.0.1", 1, 0);
    get("Port", L"/");
    WinHttpCloseHandle(connection);
    WinHttpCloseHandle(session);
    return 0;
}

/* ---- Im Hintergrund: Jeder Schritt wird im Rückruf des vorigen angestoßen ---- */
static HANDLE done;
static char data[8192];
static DWORD filled;
static LONG closing;
static void CALLBACK status(HINTERNET h, DWORD_PTR context, DWORD code, LPVOID info, DWORD n)
{
    WINHTTP_ASYNC_RESULT *e = info;
    DWORD v = 0, size = sizeof v;
    switch (code) {
    case WINHTTP_CALLBACK_STATUS_CONNECTING_TO_SERVER: printf("verbinde %ls %lu\n", (WCHAR *)info, n); break;
    case WINHTTP_CALLBACK_STATUS_SENDING_REQUEST: printf("sende %s\n", (char *)context); break;
    case WINHTTP_CALLBACK_STATUS_REDIRECT: printf("weiter nach %ls\n", wcsrchr(info, '/')); break;
    case WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE:
        printf("gesendet %lu %s, Antwort %d\n", n, info ? (char *)info : "-", WinHttpReceiveResponse(h, NULL));
        break;
    case WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE:
        WinHttpQueryHeaders(h, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, NULL, &v, &size, NULL);
        printf("Kopf %lu\n", v);
        filled = 0;
        WinHttpQueryDataAvailable(h, NULL);
        break;
    case WINHTTP_CALLBACK_STATUS_DATA_AVAILABLE:
        v = *(DWORD *)info;
        if (!v) { data[filled] = 0; printf("fertig [%s]\n", data); SetEvent(done); break; }
        WinHttpReadData(h, data + filled, v, NULL);
        break;
    case WINHTTP_CALLBACK_STATUS_READ_COMPLETE:
        if (info != data + filled) printf("falscher Puffer\n");
        filled += n;
        WinHttpQueryDataAvailable(h, NULL);
        break;
    case WINHTTP_CALLBACK_STATUS_REQUEST_ERROR:
        printf("Fehler %lu bei %lu\n", e->dwError, (DWORD)e->dwResult);
        SetEvent(done);
        break;
    case WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING:
        printf("zu %s\n", *(HINTERNET *)info == h ? "ja" : "nein");
        if (InterlockedDecrement(&closing) == 0) SetEvent(done);
        break;
    }
}
static int background(int port)
{
    HINTERNET r;
    static char body[] = "Paket";
    BOOL started;
    done = CreateEventW(NULL, FALSE, FALSE, NULL);
    session = WinHttpOpen(agent, WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, WINHTTP_FLAG_ASYNC);
    connection = WinHttpConnect(session, L"127.0.0.1", (INTERNET_PORT)port, 0);
    WinHttpSetStatusCallback(connection, status, WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS, 0);

    r = request(L"POST", L"/echo", 0);
    /* erst nach dem Warten ausgeben, sonst mischt sich die Zeile unter die der Rückrufe */
    started = WinHttpSendRequest(r, NULL, 0, body, 5, 5, (DWORD_PTR)"eins");
    if (WaitForSingleObject(done, 10000)) return 1;
    printf("los %d\n", started);
    closing = 1;
    WinHttpCloseHandle(r);
    if (WaitForSingleObject(done, 10000)) return 2;

    r = request(L"GET", L"/hin", 0);
    WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, (DWORD_PTR)"zwei");
    if (WaitForSingleObject(done, 10000)) return 3;
    closing = 1;
    WinHttpCloseHandle(r);
    if (WaitForSingleObject(done, 10000)) return 4;

    /* Schließen bricht einen wartenden Auftrag ab */
    r = request(L"GET", L"/langsam", 0);
    closing = 2;
    WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, (DWORD_PTR)"drei");
    Sleep(500);
    WinHttpCloseHandle(r);
    if (WaitForSingleObject(done, 1500)) return 5;
    closing--;
    Sleep(200);
    WinHttpSetStatusCallback(connection, NULL, 0, 0);
    WinHttpCloseHandle(connection);
    WinHttpCloseHandle(session);
    return 0;
}

/* ---- Verschlüsselt ---- */
static DWORD refused;
static void CALLBACK secure(HINTERNET h, DWORD_PTR context, DWORD code, LPVOID info, DWORD n)
{
    refused = *(DWORD *)info;
}
static int tls(int port, const WCHAR *host, DWORD ignore, DWORD protocols)
{
    HINTERNET r;
    DWORD v = 0, n = sizeof v;
    const CERT_CONTEXT *cert = NULL;
    session = WinHttpOpen(agent, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, NULL, NULL, 0);
    if (protocols) WinHttpSetOption(session, WINHTTP_OPTION_SECURE_PROTOCOLS, &protocols, sizeof protocols);
    WinHttpSetStatusCallback(session, secure, WINHTTP_CALLBACK_FLAG_SECURE_FAILURE, 0);
    connection = WinHttpConnect(session, host, (INTERNET_PORT)port, 0);
    r = request(NULL, L"/daten", WINHTTP_FLAG_SECURE);
    if (ignore) WinHttpSetOption(r, WINHTTP_OPTION_SECURITY_FLAGS, &ignore, sizeof ignore);
    if (!WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 0)) {
        printf("abgelehnt %lu 0x%lx\n", GetLastError(), refused);
        return 0;
    }
    show("sicher", r);
    WinHttpQueryOption(r, WINHTTP_OPTION_SECURITY_FLAGS, &v, &n);
    n = sizeof cert;
    WinHttpQueryOption(r, WINHTTP_OPTION_SERVER_CERT_CONTEXT, &cert, &n);
    printf("Flaggen 0x%lx, Zertifikat %s\n", v, cert && cert->cbCertEncoded > 100 ? "ja" : "nein");
    if (cert) CertFreeCertificateContext(cert);
    return 0;
}

/* ---- WebSocket ---- */
static int websocket(int port)
{
    HINTERNET r, w;
    WINHTTP_WEB_SOCKET_BUFFER_TYPE kind;
    char buf[8], big[70000], *back = malloc(sizeof big);
    DWORD n, e, sum, i;
    USHORT code;
    session = WinHttpOpen(agent, WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, 0);
    connection = WinHttpConnect(session, L"127.0.0.1", (INTERNET_PORT)port, 0);
    r = request(NULL, L"/ws", 0);
    printf("Umstieg %d\n", WinHttpSetOption(r, WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET, NULL, 0));
    WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 0);
    e = WinHttpReceiveResponse(r, NULL);
    printf("Antwort %lu\n", e);
    w = WinHttpWebSocketCompleteUpgrade(r, 0);
    WinHttpCloseHandle(r);
    printf("offen %d\n", w != NULL);
    e = WinHttpWebSocketSend(w, WINHTTP_WEB_SOCKET_UTF8_FRAGMENT_BUFFER_TYPE, "Hallo ", 6);
    printf("gesendet %lu", e);
    e = WinHttpWebSocketSend(w, WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE, "Welt", 4);
    printf(" %lu\n", e);
    do {
        e = WinHttpWebSocketReceive(w, buf, sizeof buf, &n, &kind);
        printf("Teil %lu %d [%.*s]\n", e, kind, (int)n, buf);
    } while (!e && kind == WINHTTP_WEB_SOCKET_UTF8_FRAGMENT_BUFFER_TYPE);
    for (i = 0; i < sizeof big; i++) big[i] = (char)(i * 7);
    WinHttpWebSocketSend(w, WINHTTP_WEB_SOCKET_BINARY_MESSAGE_BUFFER_TYPE, big, sizeof big);
    for (sum = 0; sum < sizeof big; sum += n)
        if ((e = WinHttpWebSocketReceive(w, back + sum, sizeof big - sum, &n, &kind))) break;
    printf("gross %lu %lu %d %d\n", e, sum, kind, memcmp(big, back, sizeof big));
    e = WinHttpWebSocketClose(w, 1000, "Tschuess", 8);
    printf("Schluss %lu", e);
    e = WinHttpWebSocketQueryCloseStatus(w, &code, back, 100, &n);
    printf(" %lu %u [%.*s]\n", e, code, (int)n, back);
    e = WinHttpWebSocketSend(w, WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE, "x", 1);
    printf("danach %lu\n", e);
    WinHttpCloseHandle(w);
    return 0;
}

int main(int argc, char **argv)
{
    WCHAR host[64];
    int port = atoi(argv[2]);
    setvbuf(stdout, NULL, _IONBF, 0);
    if (!strcmp(argv[1], "sofort")) return plain(port);
    if (!strcmp(argv[1], "hintergrund")) return background(port);
    if (!strcmp(argv[1], "websocket")) return websocket(port);
    MultiByteToWideChar(CP_ACP, 0, argv[3], -1, host, 64);
    return tls(port, host, strtoul(argv[4], NULL, 0), strtoul(argv[5], NULL, 0));
}
