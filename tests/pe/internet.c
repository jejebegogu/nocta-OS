/* Abrufe über WinINet, Cookies, Adressen und Einstellungen. Der Server steckt im Test. */
#include <windows.h>
#include <wininet.h>
#include <stdio.h>

static HINTERNET session, connection;
static char base[64];

static void show(const char *what, HINTERNET r)
{
    char body[4096];
    DWORD status = 0, n = sizeof status, got = 0;
    HttpQueryInfoA(r, HTTP_QUERY_STATUS_CODE | HTTP_QUERY_FLAG_NUMBER, &status, &n, NULL);
    if (!InternetReadFile(r, body, sizeof body - 1, &got)) { printf("%s: Lesen %lu\n", what, GetLastError()); return; }
    body[got] = 0;
    printf("%s: %lu [%s]\n", what, status, body);
}
static void open_url(const char *what, const char *path)
{
    char url[128];
    HINTERNET r;
    sprintf(url, "%s%s", base, path);
    r = InternetOpenUrlA(session, url, "X-Eins: 1\r\n", (DWORD)-1, INTERNET_FLAG_RELOAD, 0);
    if (!r) { printf("%s: Fehler %lu\n", what, GetLastError()); return; }
    show(what, r);
    InternetCloseHandle(r);
}

static int plain(int port)
{
    HINTERNET r;
    char text[512];
    WCHAR wide[256], part[64];
    DWORD n, v, i, written;
    INTERNET_BUFFERSA in;
    URL_COMPONENTSW url;
    SYSTEMTIME st;
    session = InternetOpenA("Internet/1", INTERNET_OPEN_TYPE_PRECONFIG, NULL, NULL, 0);
    open_url("einfach", "/echo?x=1");
    open_url("Umleitung", "/hin");
    open_url("Stuecke", "/stuecke");
    open_url("abgerissen", "/abgerissen");

    connection = InternetConnectA(session, "127.0.0.1", (INTERNET_PORT)port, NULL, NULL, INTERNET_SERVICE_HTTP, 0, 0);
    r = HttpOpenRequestA(connection, "POST", "/echo", NULL, NULL, NULL, 0, 0);
    printf("Senden %d\n", HttpSendRequestA(r, "Content-Type: text/x", (DWORD)-1, "a=1&b=2", 7));
    show("Post", r);
    n = sizeof text;
    v = InternetQueryOptionA(r, INTERNET_OPTION_URL, text, &n);
    printf("URL %lu %s %d\n", v, strstr(text, "/echo") ? "ja" : "nein", n == strlen(text));
    InternetCloseHandle(r);

    /* Inhalt in Stücken */
    r = HttpOpenRequestW(connection, L"PUT", L"/echo", NULL, NULL, NULL, INTERNET_FLAG_NO_COOKIES, 0);
    memset(&in, 0, sizeof in);
    in.dwStructSize = sizeof in;
    in.dwBufferTotal = 9;
    printf("Beginn %d", HttpSendRequestExA(r, &in, NULL, 0, 0));
    v = InternetWriteFile(r, "eins ", 5, &written);
    printf(" %lu %lu", v, written);
    v = InternetWriteFile(r, "zwei", 4, &written);
    printf(" %lu %lu", v, written);
    printf(" %d\n", HttpEndRequestA(r, NULL, 0, 0));
    show("Put", r);
    InternetCloseHandle(r);

    /* Kopffelder */
    r = HttpOpenRequestA(connection, "GET", "/kopf", NULL, NULL, NULL, 0, 0);
    HttpSendRequestA(r, NULL, 0, NULL, 0);
    for (i = 0;;) {
        strcpy(text, "X-Mehr");
        n = sizeof text;
        if (!HttpQueryInfoA(r, HTTP_QUERY_CUSTOM, text, &n, &i)) break;
        printf("Mehr %s %lu\n", text, n);
    }
    printf("dann %lu\n", GetLastError());
    n = 4;
    v = HttpQueryInfoW(r, HTTP_QUERY_STATUS_TEXT, wide, &n, NULL);
    printf("knapp %lu %lu %lu\n", v, GetLastError(), n);
    n = sizeof st;
    v = HttpQueryInfoA(r, HTTP_QUERY_LAST_MODIFIED | HTTP_QUERY_FLAG_SYSTEMTIME, &st, &n, NULL);
    InternetTimeFromSystemTimeA(&st, INTERNET_RFC1123_FORMAT, text, sizeof text);
    printf("Datum %lu %s\n", v, text);
    InternetCloseHandle(r);

    /* Cookies: aus der Umleitung und eigene */
    n = sizeof text;
    v = InternetGetCookieA(base, NULL, text, &n);
    printf("Cookie %lu [%s] %lu\n", v, text, n);
    v = InternetSetCookieA("http://a.example/x/", "eigen", "wert; path=/x");
    n = 0;
    i = InternetGetCookieA("http://a.example/x/y", NULL, NULL, &n);
    printf("eigen %lu %lu %lu", v, i, n);
    n = 256;
    i = InternetGetCookieW(L"http://a.example/x/y", NULL, wide, &n);
    printf(" %lu [%ls]", i, wide);
    i = InternetGetCookieA("http://a.example/", NULL, text, &n);
    printf(" %lu %lu\n", i, GetLastError());

    /* Adressen */
    n = 256;
    InternetCanonicalizeUrlW(L"HTTP://a.b/c d/../e?f g", wide, &n, 0);
    printf("%ls %lu\n", wide, n);
    n = 256;
    InternetCombineUrlW(L"http://a.b/c/d?e", L"../f#g", wide, &n, 0);
    printf("%ls\n", wide);
    memset(&url, 0, sizeof url);
    url.dwStructSize = sizeof url;
    url.lpszHostName = part;
    url.dwHostNameLength = 64;
    url.dwUrlPathLength = url.dwExtraInfoLength = 1;
    InternetCrackUrlW(L"https://rechner:444/pfad?frage", 0, 0, &url);
    n = 256;
    v = InternetCreateUrlW(&url, 0, wide, &n);
    printf("%lu %ls %lu\n", v, wide, n);
    n = 5;
    v = InternetCreateUrlW(&url, 0, wide, &n);
    printf("knapp %lu %lu %lu\n", v, GetLastError(), n);

    /* Verbindung schließen schließt auch die Anfrage */
    r = HttpOpenRequestA(connection, "GET", "/echo", NULL, NULL, NULL, 0, 0);
    InternetCloseHandle(connection);
    v = HttpSendRequestA(r, NULL, 0, NULL, 0);
    printf("zu %lu %lu\n", v, GetLastError());
    printf("Verbindung %d", InternetCheckConnectionA(base, FLAG_ICC_FORCE_CONNECTION, 0));
    v = InternetCheckConnectionA("http://127.0.0.1:1/", FLAG_ICC_FORCE_CONNECTION, 0);
    printf(" %lu %lu\n", v, GetLastError());
    InternetCloseHandle(session);
    return 0;
}

/* Im Hintergrund: Ergebnisse kommen mit REQUEST_COMPLETE */
static HANDLE done;
static INTERNET_ASYNC_RESULT result;
static HINTERNET created;
static void CALLBACK status(HINTERNET h, DWORD_PTR context, DWORD code, LPVOID info, DWORD n)
{
    if (code == INTERNET_STATUS_HANDLE_CREATED) created = (HINTERNET)((INTERNET_ASYNC_RESULT *)info)->dwResult;
    if (code == INTERNET_STATUS_REDIRECT) printf("weiter %s\n", strrchr(info, '/'));
    if (code == INTERNET_STATUS_REQUEST_COMPLETE && context == 8) {
        INTERNET_ASYNC_RESULT *e = info;
        printf("Fehler %lu %lu\n", (DWORD)e->dwResult, e->dwError);
        return;
    }
    if (code == INTERNET_STATUS_REQUEST_COMPLETE) { result = *(INTERNET_ASYNC_RESULT *)info; SetEvent(done); }
    if (code == INTERNET_STATUS_HANDLE_CLOSING) { printf("Ende %lu\n", (DWORD)context); SetEvent(done); }
}
static int background(void)
{
    char url[128], body[4096];
    DWORD n = 0, got = 0;
    HINTERNET r;
    BOOL ok;
    done = CreateEventW(NULL, FALSE, FALSE, NULL);
    session = InternetOpenA("Internet/1", INTERNET_OPEN_TYPE_DIRECT, NULL, NULL, INTERNET_FLAG_ASYNC);
    InternetSetStatusCallbackA(session, status);
    sprintf(url, "%s/hin", base);
    r = InternetOpenUrlA(session, url, NULL, 0, 0, 7);
    n = GetLastError();
    ok = r != NULL;
    /* erst nach dem Warten ausgeben, sonst mischt sich die Zeile unter die der Rückrufe */
    if (WaitForSingleObject(done, 10000)) return 1;
    printf("offen %d %lu\n", ok, n);
    r = (HINTERNET)result.dwResult;
    printf("Handle %d %lu\n", r == created, result.dwError);
    for (;;) {
        ok = InternetQueryDataAvailable(r, &n, 0, 0);
        if (!ok && GetLastError() == ERROR_IO_PENDING) { if (WaitForSingleObject(done, 10000)) return 2; ok = (BOOL)result.dwResult; }
        if (!ok || !n) break;
        ok = InternetReadFile(r, body + got, n, &n);
        if (!ok && GetLastError() == ERROR_IO_PENDING) { if (WaitForSingleObject(done, 10000)) return 3; }
        got += n;
    }
    body[got] = 0;
    printf("fertig [%s]\n", body);
    InternetCloseHandle(r);
    if (WaitForSingleObject(done, 10000)) return 4;
    /* Fehler */
    InternetOpenUrlA(session, "http://127.0.0.1:1/", NULL, 0, 0, 8);
    if (WaitForSingleObject(done, 10000)) return 5;
    return 0;
}

int main(int argc, char **argv)
{
    int port = atoi(argv[2]);
    HINTERNET r;
    setvbuf(stdout, NULL, _IONBF, 0);
    sprintf(base, "http://127.0.0.1:%d", port);
    if (!strcmp(argv[1], "sofort")) return plain(port);
    if (!strcmp(argv[1], "hintergrund")) return background();
    /* verschlüsselt */
    session = InternetOpenA("Internet/1", INTERNET_OPEN_TYPE_PRECONFIG, NULL, NULL, 0);
    r = InternetOpenUrlA(session, argv[3], NULL, 0, strtoul(argv[4], NULL, 0), 0);
    if (r) show("sicher", r);
    else printf("abgelehnt %lu\n", GetLastError());
    return 0;
}
