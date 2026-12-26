// AES-Schlüssel der alten CryptoAPI (erzeugen, ableiten, austauschen, verschlüsseln) und der
// Lizenzdienst, der in Nocta nie eine Lizenz kennt.
#include <windows.h>
#include <wincrypt.h>
#include <mssip.h>
#include <wintrust.h>
#include <softpub.h>
#include <stdio.h>

static void hex(const char *what, const BYTE *b, DWORD n) {
    printf("%s ", what);
    for (DWORD i = 0; i < n; i++) printf("%02x", b[i]);
    printf("\n");
}

// Fehlerzahl erst nach dem Aufruf lesen
static void fehler(const char *format, BOOL ok) {
    DWORD e = GetLastError();
    printf(format, ok, e);
}

static void aes(void) {
    HCRYPTPROV prov = 0;
    HCRYPTKEY key = 0, same = 0, closed = 0, derived = 0;
    HCRYPTHASH hash = 0;
    CryptAcquireContextW(&prov, NULL, NULL, PROV_RSA_AES, CRYPT_VERIFYCONTEXT);
    printf("erzeugt %d", CryptGenKey(prov, CALG_AES_256, CRYPT_EXPORTABLE, &key));
    fehler(" rc4 %d 0x%lx\n", CryptGenKey(prov, CALG_RC4, 0, &same));
    BYTE blob[64];
    DWORD n = 0, v = 0, four = 4;
    CryptExportKey(key, 0, PLAINTEXTKEYBLOB, 0, NULL, &n);
    printf("block %lu", n);
    n = 10;
    fehler(" zu klein %d 0x%lx", CryptExportKey(key, 0, PLAINTEXTKEYBLOB, 0, blob, &n));
    printf(" gross genug %d\n", CryptExportKey(key, 0, PLAINTEXTKEYBLOB, 0, blob, &n));
    printf("eingelesen %d", CryptImportKey(prov, blob, n, 0, 0, &closed));
    fehler(" geschuetzt %d 0x%lx\n", CryptExportKey(closed, 0, PLAINTEXTKEYBLOB, 0, blob, &n));
    CryptGetKeyParam(key, KP_KEYLEN, (BYTE *)&v, &four, 0);
    printf("laenge %lu", v);
    CryptGetKeyParam(key, KP_BLOCKLEN, (BYTE *)&v, &four, 0);
    printf(" block %lu\n", v);

    // Hin mit dem einen, zurück mit dem anderen Handle desselben Schlüssels
    BYTE text[48] = "Nocta kann Schluessel!";
    n = 22;
    printf("platz %d", CryptEncrypt(key, 0, TRUE, 0, NULL, &n, 0));
    printf(" %lu", n);
    n = 22;
    printf(" verschluesselt %d", CryptEncrypt(key, 0, TRUE, 0, text, &n, sizeof text));
    printf(" %lu anders %d", n, memcmp(text, "Nocta", 5) != 0);
    printf(" zurueck %d", CryptDecrypt(closed, 0, TRUE, 0, text, &n));
    printf(" %lu %.*s\n", n, (int)n, text);
    n = 15;
    fehler("halber block %d 0x%lx\n", CryptEncrypt(key, 0, FALSE, 0, text, &n, sizeof text));

    // Bekanntes Beispiel: NIST SP 800-38A, F.2.1, danach noch der Füllblock
    struct { BLOBHEADER h; DWORD n; BYTE k[16]; } nist = {{PLAINTEXTKEYBLOB, 2, 0, CALG_AES_128}, 16,
        {0x2b, 0x7e, 0x15, 0x16, 0x28, 0xae, 0xd2, 0xa6, 0xab, 0xf7, 0x15, 0x88, 0x09, 0xcf, 0x4f, 0x3c}};
    BYTE iv[16], block[32] = {0x6b, 0xc1, 0xbe, 0xe2, 0x2e, 0x40, 0x9f, 0x96, 0xe9, 0x3d, 0x7e, 0x11, 0x73, 0x93, 0x17, 0x2a};
    for (int i = 0; i < 16; i++) iv[i] = i;
    CryptImportKey(prov, (BYTE *)&nist, sizeof nist, 0, 0, &same);
    CryptSetKeyParam(same, KP_IV, iv, 0);
    n = 16;
    CryptEncrypt(same, 0, TRUE, 0, block, &n, sizeof block);
    hex("nist", block, 16);

    // Aus einem Kennwort: SHA-256 reicht unverändert für 128 Bit
    BYTE value[32];
    CryptCreateHash(prov, CALG_SHA_256, 0, 0, &hash);
    CryptHashData(hash, (const BYTE *)"geheim", 6, 0);
    printf("abgeleitet %d", CryptDeriveKey(prov, CALG_AES_128, hash, CRYPT_EXPORTABLE, &derived));
    n = sizeof value;
    CryptGetHashParam(hash, HP_HASHVAL, value, &n, 0);
    n = sizeof blob;
    CryptExportKey(derived, 0, PLAINTEXTKEYBLOB, 0, blob, &n);
    printf(" gleich %d\n", memcmp(blob + 12, value, 16) == 0);
    CryptDestroyHash(hash);
    CryptDestroyKey(derived);
    CryptDestroyKey(same);
    CryptDestroyKey(closed);
    printf("weg %d", CryptDestroyKey(key));
    fehler(" %d 0x%lx\n", CryptDestroyKey(key));
    CryptReleaseContext(prov, 0);
}

typedef HRESULT(WINAPI *open_t)(void **);
typedef HRESULT(WINAPI *close_t)(void *);
typedef HRESULT(WINAPI *status_t)(void *, const GUID *, const GUID *, const WCHAR *, UINT *, void **);
typedef HRESULT(WINAPI *right_t)(void *, const GUID *, const GUID *, const WCHAR *, void *);
typedef HRESULT(WINAPI *list_t)(void *, int, const GUID *, int, UINT *, void **);

static void lizenz(const WCHAR *dll) {
    GUID app = {1, 2, 3, {4}};
    void *h = NULL, *out = &app;
    UINT n = 7;
    HMODULE m = LoadLibraryW(dll);
    open_t open = (open_t)(void *)GetProcAddress(m, "SLOpen");
    close_t close = (close_t)(void *)GetProcAddress(m, "SLClose");
    status_t status = (status_t)(void *)GetProcAddress(m, "SLGetLicensingStatusInformation");
    right_t right = (right_t)(void *)GetProcAddress(m, "SLConsumeRight");
    list_t list = (list_t)(void *)GetProcAddress(m, "SLGetSLIDList");
    HRESULT hr = open(&h);
    printf("%ls 0x%lx %d", dll, hr, h != NULL);
    hr = status(h, &app, NULL, NULL, &n, &out);
    printf(" status 0x%lx", hr);
    printf(" %u %d recht 0x%lx", n, out == NULL, right(h, &app, NULL, NULL, NULL));
    hr = list(h, 0, NULL, 0, &n, &out);
    printf(" liste 0x%lx zu 0x%lx\n", hr, close(h));
}

typedef HRESULT(WINAPI *blob_t)(void *, UINT, const char *, GUID *);
typedef HRESULT(WINAPI *get_t)(void *, const GUID *, UINT *, void **);
typedef HRESULT(WINAPI *drop_t)(void *, const GUID *);

/* Lizenzdokumente lassen sich ablegen; lizenziert ist danach trotzdem nichts */
static void dokument(void) {
    static const char xml[] = "<l:license xmlns:l=\"urn:mpeg:mpeg21:2003:01-REL-R-NS\"/>";
    const UINT size = sizeof(xml) - 1;
    HMODULE m = LoadLibraryW(L"slc.dll");
    blob_t install = (blob_t)(void *)GetProcAddress(m, "SLInstallLicense");
    blob_t find = (blob_t)(void *)GetProcAddress(m, "SLGetLicenseFileId");
    get_t get = (get_t)(void *)GetProcAddress(m, "SLGetLicense");
    drop_t drop = (drop_t)(void *)GetProcAddress(m, "SLUninstallLicense");
    status_t status = (status_t)(void *)GetProcAddress(m, "SLGetLicensingStatusInformation");
    GUID a = {0}, b = {0}, app = {1, 2, 3, {4}};
    void *h = (void *)1, *out = NULL;
    UINT n = 0;
    printf("dokument 0x%lx falsch 0x%lx", find(h, size, xml, &a), install(h, 5, "<a/> ", &a));
    printf(" ablegen 0x%lx", install(h, size, xml, &a));
    printf(" finden 0x%lx", find(h, size, xml, &b));
    printf(" gleich %d lesen 0x%lx", IsEqualGUID(&a, &b), get(h, &a, &n, &out));
    printf(" %d", n == size && !memcmp(out, xml, n));
    LocalFree(out);
    printf(" status 0x%lx", status(h, &app, NULL, NULL, &n, &out));
    printf(" weg 0x%lx", drop(h, &a));
    printf(" 0x%lx\n", drop(h, &a));
}

static void wert(const WCHAR *key, const WCHAR *name) {
    WCHAR v[64] = L"-";
    DWORD n = sizeof v;
    LSTATUS e = RegGetValueW(HKEY_LOCAL_MACHINE, key, name, RRF_RT_REG_SZ, NULL, v, &n);
    printf(" %ld %ls", e, e ? L"-" : v);
}
/* Eigene Prüfmodule an- und abmelden */
static void module(void) {
    static const WCHAR sip[] = L"SOFTWARE\\Microsoft\\Cryptography\\OID\\EncodingType 0\\CryptSIPDllPutSignedDataMsg\\{00000001-0002-0003-0400-000000000000}";
    static const WCHAR step[] = L"SOFTWARE\\Microsoft\\Cryptography\\Providers\\Trust\\FinalPolicy\\{00000001-0002-0003-0400-000000000000}";
    GUID id = {1, 2, 3, {4}};
    SIP_ADD_NEWPROVIDER neu = {sizeof neu, &id, (WCHAR *)L"C:\\pruefer.dll", NULL, NULL, NULL, (WCHAR *)L"Ablegen"};
    CRYPT_REGISTER_ACTIONID weg = {sizeof weg};
    weg.sFinalPolicyProvider.cbStruct = sizeof weg.sFinalPolicyProvider;
    weg.sFinalPolicyProvider.pwszDLLName = (WCHAR *)L"weg.dll";
    weg.sFinalPolicyProvider.pwszFunctionName = (WCHAR *)L"Urteil";
    printf("module %d", CryptSIPAddProvider(&neu));
    wert(sip, L"Dll");
    wert(sip, L"FuncName");
    printf(" ab %d", CryptSIPRemoveProvider(&id));
    fehler(" %d 0x%lx", CryptSIPRemoveProvider(&id));
    printf(" pruefweg %d", WintrustAddActionID(&id, 0, &weg));
    wert(step, L"$DLL");
    wert(step, L"$Function");
    printf(" ab %d", WintrustRemoveActionID(&id));
    wert(step, L"$DLL");
    printf("\n");
}

int main(void) {
    aes();
    module();
    dokument();
    lizenz(L"slc.dll");
    lizenz(L"sppc.dll");
    printf("fertig\n");
    return 0;
}
