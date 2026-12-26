/* Signierte Nachrichten (crypt32): Unterzeichner, Merkmale und Zertifikate lesen, aus einer Datei und aus dem
   Speicher. Aufruf: nachricht.exe nachricht.der unterschrieben.exe */
#include <windows.h>
#include <wincrypt.h>
#include <stdio.h>

static BYTE data[65536];
static DWORD size;

static void *param(HCRYPTMSG m, DWORD kind, DWORD index) {
    DWORD n = 0;
    if (!CryptMsgGetParam(m, kind, index, NULL, &n)) return NULL;
    BYTE *p = calloc(1, n);
    DWORD small = n - 1;
    BOOL ok = CryptMsgGetParam(m, kind, index, p, &small);
    if (ok || GetLastError() != ERROR_MORE_DATA || small != n) printf("zu klein falsch %d %lu\n", ok, GetLastError());
    return CryptMsgGetParam(m, kind, index, p, &n) ? p : NULL;
}

static void show(HCRYPTMSG m, HCERTSTORE store) {
    char name[200];
    DWORD *count = param(m, CMSG_SIGNER_COUNT_PARAM, 0), *certs = param(m, CMSG_CERT_COUNT_PARAM, 0);
    printf("unterzeichner=%lu zertifikate=%lu inhalt=%s\n", *count, *certs, (char *)param(m, CMSG_INNER_CONTENT_TYPE_PARAM, 0));
    CMSG_SIGNER_INFO *s = param(m, CMSG_SIGNER_INFO_PARAM, 0);
    CertNameToStrA(X509_ASN_ENCODING, &s->Issuer, CERT_X500_NAME_STR, name, sizeof name);
    printf("aussteller=%s nummer=%lu,%02x hash=%s verfahren=%s unterschrift=%lu\n", name, s->SerialNumber.cbData,
           s->SerialNumber.pbData[0], s->HashAlgorithm.pszObjId, s->HashEncryptionAlgorithm.pszObjId, s->EncryptedHash.cbData);
    for (DWORD i = 0; i < s->AuthAttrs.cAttr; i++) {
        CRYPT_ATTRIBUTE *a = &s->AuthAttrs.rgAttr[i];
        BYTE out[64];
        DWORD n = sizeof out;
        if (!strcmp(a->pszObjId, szOID_RSA_messageDigest)) {
            BOOL ok = CryptDecodeObject(X509_ASN_ENCODING, X509_OCTET_STRING, a->rgValue[0].pbData, a->rgValue[0].cbData, 0, out, &n);
            printf("pruefsumme=%d %lu\n", ok, ((CRYPT_DATA_BLOB *)out)->cbData);
        } else if (!strcmp(a->pszObjId, szOID_RSA_signingTime)) {
            FILETIME *t = NULL, now;
            BOOL ok = CryptDecodeObjectEx(X509_ASN_ENCODING, szOID_RSA_signingTime, a->rgValue[0].pbData, a->rgValue[0].cbData,
                                          CRYPT_DECODE_ALLOC_FLAG, NULL, &t, &n);
            GetSystemTimeAsFileTime(&now);
            printf("zeit=%d %lu %d\n", ok, n, ok && now.dwHighDateTime - t->dwHighDateTime <= 1);
            LocalFree(t);
        }
    }
    SetLastError(0);
    void *none = param(m, CMSG_SIGNER_UNAUTH_ATTR_PARAM, 0);
    printf("ohne=%d %lx", none != NULL, GetLastError());
    none = param(m, CMSG_SIGNER_INFO_PARAM, 5);
    printf(" index=%d %lx\n", none != NULL, GetLastError());
    CERT_INFO *info = param(m, CMSG_SIGNER_CERT_INFO_PARAM, 0);
    PCCERT_CONTEXT c = CertFindCertificateInStore(store, X509_ASN_ENCODING, 0, CERT_FIND_SUBJECT_CERT, info, NULL);
    if (c) CertNameToStrA(X509_ASN_ENCODING, &c->pCertInfo->Subject, CERT_SIMPLE_NAME_STR, name, sizeof name);
    printf("zertifikat=%s\n", c ? name : "fehlt");
}

int main(int argc, char **argv) {
    if (argc < 3) return 1;
    HANDLE f = CreateFileA(argv[1], GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    if (!ReadFile(f, data, sizeof data, &size, NULL)) return 2;
    CloseHandle(f);

    /* Aus dem Speicher, in zwei Stücken */
    HCRYPTMSG m = CryptMsgOpenToDecode(X509_ASN_ENCODING | PKCS_7_ASN_ENCODING, 0, 0, 0, NULL, NULL);
    DWORD n = 0;
    BOOL early = CryptMsgGetParam(m, CMSG_TYPE_PARAM, 0, NULL, &n);
    BOOL one = CryptMsgUpdate(m, data, 100, FALSE), two = CryptMsgUpdate(m, data + 100, size - 100, TRUE);
    printf("stuecke=%d %d %d art=%lu\n", early, one, two, *(DWORD *)param(m, CMSG_TYPE_PARAM, 0));
    CryptMsgGetParam(m, CMSG_CONTENT_PARAM, 0, NULL, &n);
    printf("inhalt=%.*s\n", (int)n, (char *)param(m, CMSG_CONTENT_PARAM, 0));
    printf("zu=%d\n", CryptMsgClose(m));

    /* Dasselbe über CryptQueryObject, einmal aus dem Speicher und einmal aus einer Programmdatei */
    CRYPT_DATA_BLOB blob = {size, data};
    WCHAR path[MAX_PATH];
    MultiByteToWideChar(CP_ACP, 0, argv[2], -1, path, MAX_PATH);
    for (int i = 0; i < 2; i++) {
        DWORD enc = 0, content = 0, format = 0;
        HCERTSTORE store = NULL;
        m = NULL;
        BOOL ok = CryptQueryObject(i ? CERT_QUERY_OBJECT_FILE : CERT_QUERY_OBJECT_BLOB, i ? (void *)path : (void *)&blob,
                                   CERT_QUERY_CONTENT_FLAG_ALL, CERT_QUERY_FORMAT_FLAG_ALL, 0, &enc, &content, &format, &store,
                                   &m, NULL);
        printf("abfrage=%d %lx %lu %lu\n", ok, enc, content, format);
        if (!ok) return 3;
        show(m, store);
        CertCloseStore(store, 0);
        CryptMsgClose(m);
    }
    BOOL ok = CryptQueryObject(CERT_QUERY_OBJECT_FILE, path, CERT_QUERY_CONTENT_FLAG_CERT, CERT_QUERY_FORMAT_FLAG_BINARY, 0, NULL,
                               NULL, NULL, NULL, NULL, NULL);
    printf("falsche art=%d %lx\n", ok, GetLastError());

    /* Programmname aus den Merkmalen von Authenticode: SpcSpOpusInfo mit „Mond“ und einer Adresse */
    static const BYTE opus[] = {0x30, 0x19, 0xA0, 0x0A, 0x80, 0x08, 0, 'M', 0, 'o', 0, 'n', 0, 'd',
                                0xA1, 0x0B, 0x80, 0x09, 'h', 't', 't', 'p', ':', '/', '/', 'x', 'y'};
    struct { WCHAR *name; struct { DWORD kind; WCHAR *url; } *more; void *publisher; } *info = NULL;
    ok = CryptDecodeObjectEx(X509_ASN_ENCODING, "1.3.6.1.4.1.311.2.1.12", opus, sizeof opus, CRYPT_DECODE_ALLOC_FLAG, NULL, &info, &n);
    printf("opus=%d %ls %lu %ls %d\n", ok, ok ? info->name : L"", ok ? info->more->kind : 0, ok ? info->more->url : L"",
           ok && info->publisher == NULL);
    ok = CryptDecodeObject(X509_ASN_ENCODING, "1.2.3.4", opus, sizeof opus, 0, NULL, &n);
    printf("unbekannt=%d %lu\n", ok, GetLastError());
    printf("fertig\n");
    return 0;
}
