/* TLS über Windows (SSPI, Schannel) gegen einen Server auf diesem Rechner.
   schannel.exe holen PORT NAME DATEI [12|13] [selbst|sperre|sperre-egal|name-egal]
       Verbindung aufbauen, DATEI abrufen, Länge und Quersumme ausgeben
   schannel.exe reden PORT NAME
       eine Zeile schicken und auf zwei Antworten warten; dazwischen wechselt der Server die Schlüssel */
#define SECURITY_WIN32
#define SCHANNEL_USE_BLACKLISTS
#include <winsock2.h>
#include <windows.h>
#include <winternl.h>
#include <security.h>
#include <schannel.h>
#include <wincrypt.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static SOCKET s;
static CredHandle cred;
static CtxtHandle ctx;
static BYTE buf[70000]; /* Eingang, noch nicht entschlüsselt */
static DWORD voll;
static WCHAR name[64];
static SecPkgContext_StreamSizes groesse;
static DWORD wunsch = ISC_REQ_CONFIDENTIALITY | ISC_REQ_REPLAY_DETECT | ISC_REQ_SEQUENCE_DETECT | ISC_REQ_STREAM | ISC_REQ_ALLOCATE_MEMORY;

static void senden(const BYTE *p, DWORD n) {
    while (n) {
        int k = send(s, (const char *)p, n, 0);
        if (k <= 0) ExitProcess(3);
        p += k;
        n -= k;
    }
}
static int empfangen(DWORD hoechstens) {
    DWORD frei = sizeof buf - voll;
    int n = recv(s, (char *)buf + voll, frei < hoechstens ? frei : hoechstens, 0);
    if (n > 0) voll += n;
    return n;
}
/* Rest der Eingabe nach vorn schieben */
static void rest(SecBuffer *b) {
    DWORD n = b->BufferType == SECBUFFER_EXTRA ? b->cbBuffer : 0;
    memmove(buf, buf + voll - n, n);
    voll = n;
}

/* Ein Aufruf von InitializeSecurityContext; Antworten gehen gleich an den Server */
static SECURITY_STATUS schritt(BOOL erster) {
    static BYTE alpn[] = {18, 0, 0, 0, 2, 0, 0, 0, 12, 0, 2, 'h', '2', 8, 'h', 't', 't', 'p', '/', '1', '.', '1'};
    SecBuffer ein[2] = {{voll, SECBUFFER_TOKEN, buf}, {0, SECBUFFER_EMPTY, NULL}}, aus[1] = {{0, SECBUFFER_TOKEN, NULL}};
    if (erster) ein[0] = (SecBuffer){sizeof alpn, SECBUFFER_APPLICATION_PROTOCOLS, alpn};
    SecBufferDesc e = {SECBUFFER_VERSION, 2, ein}, a = {SECBUFFER_VERSION, 1, aus};
    DWORD bekommen = 0;
    SECURITY_STATUS st = InitializeSecurityContextW(&cred, erster ? NULL : &ctx, name[0] ? name : NULL, wunsch, 0, 0, &e, 0, &ctx, &a, &bekommen, NULL);
    if (aus[0].cbBuffer) {
        senden(aus[0].pvBuffer, aus[0].cbBuffer);
        FreeContextBuffer(aus[0].pvBuffer);
    }
    if (!erster && st >= 0) rest(&ein[1]);
    if (st >= 0 && (bekommen & wunsch) != wunsch) printf("Eigenschaften fehlen: %#lx\n", bekommen);
    return st;
}

static SECURITY_STATUS verbinden(int port) {
    WSADATA wd;
    WSAStartup(0x202, &wd);
    s = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in a = {AF_INET, htons((u_short)port)};
    a.sin_addr.s_addr = inet_addr("127.0.0.1");
    if (connect(s, (struct sockaddr *)&a, sizeof a)) {
        printf("keine Verbindung %d\n", WSAGetLastError());
        ExitProcess(4);
    }
    SECURITY_STATUS st = schritt(TRUE);
    while (st == SEC_I_CONTINUE_NEEDED || st == SEC_E_INCOMPLETE_MESSAGE) {
        /* absichtlich in kleinen Stücken, damit Datensätze unvollständig ankommen */
        if ((st == SEC_E_INCOMPLETE_MESSAGE || !voll) && empfangen(700) <= 0) return -1;
        st = schritt(FALSE);
    }
    if (st == SEC_E_OK) QueryContextAttributesW(&ctx, SECPKG_ATTR_STREAM_SIZES, &groesse);
    return st;
}

static SECURITY_STATUS verschluesselt(const char *t) {
    DWORD n = (DWORD)strlen(t);
    BYTE *p = malloc(groesse.cbHeader + n + groesse.cbTrailer);
    memcpy(p + groesse.cbHeader, t, n);
    SecBuffer b[4] = {{groesse.cbHeader, SECBUFFER_STREAM_HEADER, p},
                      {n, SECBUFFER_DATA, p + groesse.cbHeader},
                      {groesse.cbTrailer, SECBUFFER_STREAM_TRAILER, p + groesse.cbHeader + n},
                      {0, SECBUFFER_EMPTY, NULL}};
    SecBufferDesc d = {SECBUFFER_VERSION, 4, b};
    SECURITY_STATUS st = EncryptMessage(&ctx, 0, &d, 0);
    if (st == SEC_E_OK) senden(p, b[0].cbBuffer + b[1].cbBuffer + b[2].cbBuffer);
    free(p);
    return st;
}

/* Nächstes Stück Klartext; 0: Server hat ordentlich beendet, -1: Fehler */
static int erneuert;
static int lesen(BYTE *ziel, DWORD platz) {
    for (;;) {
        SECURITY_STATUS st = SEC_E_INCOMPLETE_MESSAGE;
        SecBuffer b[4] = {{voll, SECBUFFER_DATA, buf}};
        SecBufferDesc d = {SECBUFFER_VERSION, 4, b};
        if (voll) st = DecryptMessage(&ctx, &d, 0, NULL);
        if (st == SEC_E_INCOMPLETE_MESSAGE) {
            if (empfangen(sizeof buf) <= 0) return -1;
        } else if (st == SEC_E_OK) {
            int n = -1;
            for (int i = 0; i < 4; i++)
                if (b[i].BufferType == SECBUFFER_DATA) {
                    n = b[i].cbBuffer;
                    if ((DWORD)n > platz) return -1;
                    memcpy(ziel, b[i].pvBuffer, n);
                }
            rest(&b[3]);
            return n;
        } else if (st == SEC_I_RENEGOTIATE) {
            rest(&b[3]);
            if (schritt(FALSE) != SEC_E_OK) return -1;
            erneuert++;
        } else {
            if (st != SEC_I_CONTEXT_EXPIRED) printf("lesen %#lx\n", st);
            return st == SEC_I_CONTEXT_EXPIRED ? 0 : -1;
        }
    }
}

static SECURITY_STATUS anmelden(int fassung, DWORD flags) {
    flags |= SCH_CRED_NO_DEFAULT_CREDS;
    if (fassung == 13) {
        SCH_CREDENTIALS c = {SCH_CREDENTIALS_VERSION};
        TLS_PARAMETERS nur = {0};
        nur.grbitDisabledProtocols = SP_PROT_TLS1_2_CLIENT;
        c.dwFlags = flags;
        c.cTlsParameters = 1;
        c.pTlsParameters = &nur;
        return AcquireCredentialsHandleW(NULL, (LPWSTR)UNISP_NAME_W, SECPKG_CRED_OUTBOUND, NULL, &c, NULL, NULL, &cred, NULL);
    }
    SCHANNEL_CRED c = {SCHANNEL_CRED_VERSION};
    c.grbitEnabledProtocols = fassung == 10 ? 0x80 /* TLS 1.0 */ : SP_PROT_TLS1_2_CLIENT;
    c.dwFlags = flags;
    return AcquireCredentialsHandleW(NULL, (LPWSTR)UNISP_NAME_W, SECPKG_CRED_OUTBOUND, NULL, &c, NULL, NULL, &cred, NULL);
}

static void angaben(void) {
    SecPkgContext_ConnectionInfo ci = {0};
    SecPkgContext_ApplicationProtocol ap = {0};
    PCCERT_CONTEXT cert = NULL;
    QueryContextAttributesW(&ctx, SECPKG_ATTR_CONNECTION_INFO, &ci);
    QueryContextAttributesW(&ctx, SECPKG_ATTR_APPLICATION_PROTOCOL, &ap);
    QueryContextAttributesW(&ctx, SECPKG_ATTR_REMOTE_CERT_CONTEXT, &cert);
    int anzahl = 0;
    PCCERT_CONTEXT c = NULL;
    while (cert && (c = CertEnumCertificatesInStore(cert->hCertStore, c))) anzahl++;
    printf("Protokoll %#lx, %lu Bit, ALPN %.*s, Zertifikate %d\n", ci.dwProtocol, ci.dwCipherStrength, ap.ProtocolIdSize, ap.ProtocolId, anzahl);
    CertFreeCertificateContext(cert);
}

/* Abmelden wie dokumentiert: Steuerzeichen, dann noch ein InitializeSecurityContext */
static void ende(void) {
    DWORD aus = SCHANNEL_SHUTDOWN;
    SecBuffer b = {sizeof aus, SECBUFFER_TOKEN, &aus};
    SecBufferDesc d = {SECBUFFER_VERSION, 1, &b};
    SECURITY_STATUS a = ApplyControlToken(&ctx, &d);
    voll = 0;
    SECURITY_STATUS c = schritt(FALSE);
    printf("Ende %#lx %#lx, frei %#lx %#lx\n", a, c, DeleteSecurityContext(&ctx), FreeCredentialsHandle(&cred));
    closesocket(s);
}

int main(int argc, char **argv) {
    static BYTE text[17000];
    if (argc < 4) return 1;
    if (strcmp(argv[3], "-")) MultiByteToWideChar(CP_UTF8, 0, argv[3], -1, name, 64);
    if (!strcmp(argv[1], "reden")) {
        SECURITY_STATUS st = anmelden(13, 0);
        if (st || (st = verbinden(atoi(argv[2])))) {
            printf("Fehler %#lx\n", st);
            return 2;
        }
        for (int i = 0; i < 2; i++) {
            printf("gesendet %#lx\n", verschluesselt(i ? "zweite Zeile\n" : "erste Zeile\n"));
            fflush(stdout);
            int n = lesen(text, sizeof text);
            printf("Antwort: %.*s", n > 0 ? n : 0, text);
        }
        printf("erneuert %d\n", erneuert);
        ende();
        return 0;
    }
    DWORD flags = 0;
    if (argc > 6) {
        if (!strcmp(argv[6], "selbst")) flags = SCH_CRED_MANUAL_CRED_VALIDATION;
        if (!strncmp(argv[6], "sperre", 6)) flags = SCH_CRED_REVOCATION_CHECK_CHAIN;
        if (!strcmp(argv[6], "sperre-egal")) flags |= SCH_CRED_IGNORE_NO_REVOCATION_CHECK | SCH_CRED_IGNORE_REVOCATION_OFFLINE;
        if (!strcmp(argv[6], "name-egal")) flags = SCH_CRED_NO_SERVERNAME_CHECK;
    }
    PSecPkgInfoW info = NULL;
    SECURITY_STATUS st = QuerySecurityPackageInfoW((LPWSTR)UNISP_NAME_W, &info);
    if (st || wcscmp(info->Name, UNISP_NAME_W)) printf("Paket %#lx\n", st);
    FreeContextBuffer(info);
    st = anmelden(argc > 5 ? atoi(argv[5]) : 12, flags);
    if (st) {
        printf("Anmeldung %#lx\n", st);
        return 0;
    }
    st = verbinden(atoi(argv[2]));
    if (st) {
        printf("Aufbau %#lx\n", st);
        return 0;
    }
    angaben();
    char frage[200];
    snprintf(frage, sizeof frage, "GET /%s HTTP/1.0\r\n\r\n", argv[4]);
    st = verschluesselt(frage);
    DWORD summe = 0, laenge = 0;
    int n;
    while ((n = lesen(text, sizeof text)) > 0)
        for (int i = 0; i < n; i++, laenge++) summe = summe * 31 + text[i];
    printf("gesendet %#lx, gelesen %lu, Summe %#lx, Schluss %d\n", st, laenge, summe, n);
    ende();
    return 0;
}
