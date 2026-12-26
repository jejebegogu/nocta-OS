/* Zertifikatsketten (crypt32): eigene Wurzel, Ablauf, Zweck, Name, Richtlinien.
   Aufruf: certkette.exe wurzel.der server.der   (server.der gilt für „nocta.test“, serverAuth) */
#include <windows.h>
#include <wincrypt.h>
#include <stdio.h>

static BYTE buf[2][8192];
static DWORD len[2];

static void lies(const char *name, int i) {
    HANDLE f = CreateFileA(name, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    if (f == INVALID_HANDLE_VALUE || !ReadFile(f, buf[i], sizeof buf[i], &len[i], NULL)) {
        printf("lesen %d fehlgeschlagen\n", i);
        ExitProcess(2);
    }
    CloseHandle(f);
}

/* Kette bilden und mit der SSL-Richtlinie prüfen */
static void pruefe(const char *was, HCERTCHAINENGINE maschine, PCCERT_CONTEXT cert, HCERTSTORE mehr, int jahre, const char *zweck,
                   const WCHAR *name, DWORD uebergehen, DWORD flags) {
    CERT_CHAIN_PARA para = {sizeof para};
    LPSTR oid = (LPSTR)zweck;
    para.RequestedUsage.dwType = USAGE_MATCH_TYPE_AND;
    para.RequestedUsage.Usage.cUsageIdentifier = 1;
    para.RequestedUsage.Usage.rgpszUsageIdentifier = &oid;
    FILETIME jetzt;
    GetSystemTimeAsFileTime(&jetzt);
    ULARGE_INTEGER t = {{jetzt.dwLowDateTime, jetzt.dwHighDateTime}};
    t.QuadPart += (LONGLONG)jahre * 365 * 24 * 3600 * 10000000LL;
    jetzt.dwLowDateTime = t.LowPart;
    jetzt.dwHighDateTime = t.HighPart;
    PCCERT_CHAIN_CONTEXT kette = NULL;
    if (!CertGetCertificateChain(maschine, cert, &jetzt, mehr, &para, flags, NULL, &kette)) {
        printf("%s: keine Kette %lu\n", was, GetLastError());
        return;
    }
    HTTPSPolicyCallbackData ssl = {{sizeof ssl}, AUTHTYPE_SERVER, uebergehen, (WCHAR *)name};
    CERT_CHAIN_POLICY_PARA pp = {sizeof pp};
    pp.pvExtraPolicyPara = &ssl;
    CERT_CHAIN_POLICY_STATUS st = {sizeof st};
    BOOL ok = CertVerifyCertificateChainPolicy(CERT_CHAIN_POLICY_SSL, kette, &pp, &st);
    PCERT_SIMPLE_CHAIN e = kette->rgpChain[0];
    printf("%s: %lu Glieder, Status %#lx, Richtlinie %d %#lx\n", was, e->cElement, kette->TrustStatus.dwErrorStatus, ok, st.dwError);
    CertFreeCertificateChain(kette);
}

/* Wofür das Zertifikat gilt (Extended Key Usage); ohne Angabe: leer und CRYPT_E_NOT_FOUND, also für alles */
static void zweck(const char *was, PCCERT_CONTEXT c) {
    BYTE b[512];
    CERT_ENHKEY_USAGE *u = (CERT_ENHKEY_USAGE *)b;
    DWORD n = 0, e;
    BOOL ok = CertGetEnhancedKeyUsage(c, 0, NULL, &n);
    printf("%s: Größe %d %d,", was, ok, n >= sizeof *u && n <= sizeof b);
    SetLastError(0);
    ok = CertGetEnhancedKeyUsage(c, 0, u, &n);
    e = GetLastError();
    printf(" %d %#lx %lu %s\n", ok, e, u->cUsageIdentifier, u->cUsageIdentifier ? u->rgpszUsageIdentifier[0] : "-");
}
/* Endet die Kette bei Microsoft? Bei einer eigenen Wurzel nicht */
static void microsoft(HCERTCHAINENGINE m, PCCERT_CONTEXT c) {
    CERT_CHAIN_PARA para = {sizeof para};
    PCCERT_CHAIN_CONTEXT kette = NULL;
    CERT_CHAIN_POLICY_PARA pp = {sizeof pp};
    CERT_CHAIN_POLICY_STATUS st = {sizeof st};
    CertGetCertificateChain(m, c, NULL, NULL, &para, 0, NULL, &kette);
    BOOL ok = CertVerifyCertificateChainPolicy(CERT_CHAIN_POLICY_MICROSOFT_ROOT, kette, &pp, &st);
    printf("Wurzel von Microsoft: %d %#lx\n", ok, st.dwError);
    CertFreeCertificateChain(kette);
}

int main(int argc, char **argv) {
    if (argc < 3) return 1;
    lies(argv[1], 0);
    lies(argv[2], 1);
    HCERTSTORE wurzeln = CertOpenStore(CERT_STORE_PROV_MEMORY, 0, 0, 0, NULL);
    PCCERT_CONTEXT server = CertCreateCertificateContext(X509_ASN_ENCODING, buf[1], len[1]);
    BOOL dazu = CertAddEncodedCertificateToStore(wurzeln, X509_ASN_ENCODING, buf[0], len[0], CERT_STORE_ADD_ALWAYS, NULL);
    BOOL kaputt = CertAddEncodedCertificateToStore(wurzeln, X509_ASN_ENCODING, buf[0], 20, CERT_STORE_ADD_ALWAYS, NULL);
    printf("speicher %d %d, zertifikat %d\n", dazu, kaputt, server != NULL);
    CERT_CHAIN_ENGINE_CONFIG cfg = {sizeof cfg};
    cfg.hExclusiveRoot = wurzeln;
    HCERTCHAINENGINE m = NULL;
    printf("maschine %d\n", CertCreateCertificateChainEngine(&cfg, &m));

    const char *ssl = szOID_PKIX_KP_SERVER_AUTH, *code = szOID_PKIX_KP_CODE_SIGNING;
    pruefe("gut", m, server, NULL, 0, ssl, L"nocta.test", 0, 0);
    pruefe("falscher Name", m, server, NULL, 0, ssl, L"boese.test", 0, 0);
    pruefe("Name egal", m, server, NULL, 0, ssl, L"boese.test", 0x1000, 0);
    pruefe("abgelaufen", m, server, NULL, 30, ssl, L"nocta.test", 0, 0);
    pruefe("Datum egal", m, server, NULL, 30, ssl, L"nocta.test", 0x2000, 0);
    pruefe("falscher Zweck", m, server, NULL, 0, code, L"nocta.test", 0, 0);
    pruefe("System kennt sie nicht", NULL, server, wurzeln, 0, ssl, L"nocta.test", 0, 0);
    pruefe("fremd und abgelaufen, Datum egal", NULL, server, wurzeln, 30, ssl, L"nocta.test", 0x2000, 0);
    pruefe("Aussteller fehlt", NULL, server, NULL, 0, ssl, L"nocta.test", 0, 0);
    pruefe("Sperrung unbekannt", m, server, NULL, 0, ssl, L"nocta.test", 0, CERT_CHAIN_REVOCATION_CHECK_CHAIN);

    zweck("Zweck Server", server);
    PCCERT_CONTEXT wurzel = CertCreateCertificateContext(X509_ASN_ENCODING, buf[0], len[0]);
    zweck("Zweck Wurzel", wurzel);
    CertFreeCertificateContext(wurzel);
    microsoft(m, server);

    /* Ein Bit in der Unterschrift */
    buf[1][len[1] - 5] ^= 1;
    PCCERT_CONTEXT falsch = CertCreateCertificateContext(X509_ASN_ENCODING, buf[1], len[1]);
    pruefe("veraendert", m, falsch, NULL, 0, ssl, L"nocta.test", 0, 0);
    CertFreeCertificateChainEngine(m);
    CertFreeCertificateContext(falsch);
    CertFreeCertificateContext(server);
    CertCloseStore(wurzeln, 0);
    return 0;
}
