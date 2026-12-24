// Gespeicherte Zugangsdaten (Anmeldeinformationsverwaltung), Dateilisten beim Ziehen (HDROP) und
// Namen von Zwischenablageformaten
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <wincred.h>
#include <oleauto.h>
#include <shellapi.h>
#include <shlobj.h>
#include <stdio.h>

static int fails;
#define CHECK(c)                                                                      \
    do {                                                                              \
        if (!(c)) {                                                                   \
            printf("FEHLER Zeile %d: %s (GLE %lu)\n", __LINE__, #c, GetLastError()); \
            fails++;                                                                  \
        }                                                                             \
    } while (0)

static void credentials(void) {
    static const char secret[] = "geheim!";
    CREDENTIAL_ATTRIBUTEW a = {L"wort", 0, 3, (BYTE *)"abc"};
    CREDENTIALW c = {0}, *r = NULL, **list = NULL;
    DWORD n = 0;
    CHECK(!CredReadW(L"nocta/eins", CRED_TYPE_GENERIC, 0, &r) && GetLastError() == ERROR_NOT_FOUND);
    CHECK(!CredEnumerateW(NULL, 0, &n, &list) && GetLastError() == ERROR_NOT_FOUND);
    c.Type = CRED_TYPE_GENERIC;
    c.TargetName = L"nocta/eins";
    c.Comment = L"Grüße";
    c.UserName = L"nutzer";
    c.CredentialBlobSize = sizeof secret;
    c.CredentialBlob = (BYTE *)secret;
    c.Persist = CRED_PERSIST_LOCAL_MACHINE;
    c.AttributeCount = 1;
    c.Attributes = &a;
    CHECK(CredWriteW(&c, 0));
    CHECK(CredReadW(L"NOCTA/eins", CRED_TYPE_GENERIC, 0, &r)); // Groß- und Kleinschreibung egal
    CHECK(r->Type == CRED_TYPE_GENERIC && r->Persist == CRED_PERSIST_LOCAL_MACHINE && !wcscmp(r->TargetName, L"nocta/eins"));
    CHECK(!wcscmp(r->Comment, L"Grüße") && !wcscmp(r->UserName, L"nutzer") && r->TargetAlias == NULL);
    CHECK(r->CredentialBlobSize == sizeof secret && !memcmp(r->CredentialBlob, secret, sizeof secret));
    CHECK(r->AttributeCount == 1 && r->Attributes[0].ValueSize == 3 && !memcmp(r->Attributes[0].Value, "abc", 3));
    CHECK(!wcscmp(r->Attributes[0].Keyword, L"wort") && r->LastWritten.dwHighDateTime > 0x01D00000);
    CredFree(r);
    CHECK(!CredReadW(L"nocta/eins", CRED_TYPE_DOMAIN_PASSWORD, 0, &r) && GetLastError() == ERROR_NOT_FOUND);

    // Nur bis zur Abmeldung, ohne Benutzer
    c.TargetName = L"nocta/zwei";
    c.Persist = CRED_PERSIST_SESSION;
    c.UserName = NULL;
    c.AttributeCount = 0;
    CHECK(CredWriteW(&c, 0));
    CHECK(CredEnumerateW(L"nocta/*", 0, &n, &list) && n == 2);
    CHECK(!wcscmp(list[0]->TargetName, L"nocta/eins") && !wcscmp(list[1]->TargetName, L"nocta/zwei") && !list[1]->UserName);
    CredFree(list);
    CHECK(!CredEnumerateW(L"anders*", 0, &n, &list) && GetLastError() == ERROR_NOT_FOUND);

    // Geheimnis behalten, Rest ändern
    c.CredentialBlobSize = 0;
    c.UserName = L"neu";
    CHECK(CredWriteW(&c, CRED_PRESERVE_CREDENTIAL_BLOB));
    CHECK(CredReadW(L"nocta/zwei", CRED_TYPE_GENERIC, 0, &r) && r->CredentialBlobSize == sizeof secret && !wcscmp(r->UserName, L"neu"));
    CredFree(r);
    CHECK(CredDeleteW(L"nocta/zwei", CRED_TYPE_GENERIC, 0) && CredDeleteW(L"nocta/eins", CRED_TYPE_GENERIC, 0));
    CHECK(!CredDeleteW(L"nocta/eins", CRED_TYPE_GENERIC, 0) && GetLastError() == ERROR_NOT_FOUND);
    c.Type = 99;
    CHECK(!CredWriteW(&c, 0) && GetLastError() == ERROR_INVALID_PARAMETER);
}

static void drop_list(void) {
    static const WCHAR names[] = L"C:\\a.txt\0C:\\Bücher\\b.txt\0";
    HGLOBAL h = GlobalAlloc(GHND, sizeof(DROPFILES) + sizeof names);
    DROPFILES *d = GlobalLock(h);
    d->pFiles = sizeof *d;
    d->fWide = TRUE;
    d->pt.x = 7;
    d->pt.y = 9;
    memcpy(d + 1, names, sizeof names);
    GlobalUnlock(h);
    WCHAR b[64];
    char s[5];
    POINT p;
    HDROP drop = (HDROP)h;
    CHECK(DragQueryFileW(drop, 0xFFFFFFFF, NULL, 0) == 2);
    CHECK(DragQueryFileW(drop, 1, NULL, 0) == 15 && DragQueryFileW(drop, 1, b, 64) == 15 && !wcscmp(b, L"C:\\Bücher\\b.txt"));
    CHECK(DragQueryFileA(drop, 0, s, sizeof s) == 4 && !strcmp(s, "C:\\a"));
    CHECK(DragQueryFileW(drop, 2, b, 64) == 0);
    CHECK(DragQueryPoint(drop, &p) && p.x == 7 && p.y == 9);
    DragFinish(drop);
}

int main(void) {
    credentials();
    drop_list();
    WCHAR b[32];
    UINT f = RegisterClipboardFormatW(L"Nocta Format");
    CHECK(GetClipboardFormatNameW(f, b, 32) == 12 && !wcscmp(b, L"Nocta Format"));
    CHECK(GetClipboardFormatNameW(f, b, 6) == 5 && !wcscmp(b, L"Nocta"));
    CHECK(!GetClipboardFormatNameW(CF_TEXT, b, 32));
    LONG low, high;
    SAFEARRAY *a = SafeArrayCreateVector(VT_I4, 5, 3);
    CHECK(a && SafeArrayGetLBound(a, 1, &low) == S_OK && SafeArrayGetUBound(a, 1, &high) == S_OK && low == 5 && high == 7);
    SafeArrayDestroy(a);
    puts(fails ? "mit Fehlern" : "alles in Ordnung");
    return fails;
}
