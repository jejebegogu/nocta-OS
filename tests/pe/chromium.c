/* Was neuere Chromium-Fassungen (159) beim Start brauchen: COM-Wohnungen und eigene Klassen, Ströme,
   Laufwerksnamen, Zahlenformate, Abbilder über ntdll, Namensauflösung und UDP in Stücken */
#define COBJMACROS
#define INITGUID
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <ole2.h>
#include <stdio.h>

typedef LONG(NTAPI *MapView)(HANDLE, HANDLE, void **, ULONG_PTR, SIZE_T, LARGE_INTEGER *, SIZE_T *, DWORD, ULONG, ULONG);
typedef LONG(NTAPI *UnmapView)(HANDLE, void *);

/* Klassenfabrik, die einen Strom baut */
static LONG gebaut;
static HRESULT STDMETHODCALLTYPE cf_qi(IClassFactory *t, REFIID iid, void **out) {
    if (!IsEqualIID(iid, &IID_IUnknown) && !IsEqualIID(iid, &IID_IClassFactory)) {
        *out = NULL;
        return E_NOINTERFACE;
    }
    *out = t;
    return S_OK;
}
static ULONG STDMETHODCALLTYPE cf_ref(IClassFactory *t) {
    (void)t;
    return 1;
}
static HRESULT STDMETHODCALLTYPE cf_create(IClassFactory *t, IUnknown *aussen, REFIID iid, void **out) {
    (void)t, (void)aussen;
    IStream *s = NULL;
    HRESULT hr = CreateStreamOnHGlobal(NULL, TRUE, &s);
    if (FAILED(hr)) return hr;
    gebaut++;
    hr = IStream_QueryInterface(s, iid, out);
    IStream_Release(s);
    return hr;
}
static HRESULT STDMETHODCALLTYPE cf_lock(IClassFactory *t, BOOL an) {
    (void)t, (void)an;
    return S_OK;
}
static IClassFactoryVtbl cf_tab = {cf_qi, cf_ref, cf_ref, cf_create, cf_lock};
static IClassFactory fabrik = {&cf_tab};
DEFINE_GUID(CLSID_Probe, 0x6b1c3f10, 0x4e6f, 0x4374, 0x61, 0x50, 0x72, 0x6f, 0x62, 0x65, 0x21, 0x21);

static DWORD WINAPI freie_wohnung(void *arg) {
    (void)arg;
    APTTYPE art = -1;
    APTTYPEQUALIFIER zusatz = -1;
    HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    CoGetApartmentType(&art, &zusatz);
    printf("frei %#lx %d\n", hr, art);
    CoUninitialize();
    return 0;
}

int main(void) {
    APTTYPE art = -1;
    APTTYPEQUALIFIER zusatz = -1;
    printf("ohne %#lx\n", CoGetApartmentType(&art, &zusatz));
    HRESULT hr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    CoGetApartmentType(&art, &zusatz);
    printf("sta %#lx %d, wechsel %#lx\n", hr, art, CoInitializeEx(NULL, COINIT_MULTITHREADED));
    HANDLE t = CreateThread(NULL, 0, freie_wohnung, NULL, 0, NULL);
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);

    DWORD anmeldung = 0;
    IStream *s = NULL;
    hr = CoCreateInstance(&CLSID_Probe, NULL, CLSCTX_ALL, &IID_IStream, (void **)&s);
    printf("unbekannt %#lx\n", hr);
    CoRegisterClassObject(&CLSID_Probe, (IUnknown *)&fabrik, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE, &anmeldung);
    hr = CoCreateInstance(&CLSID_Probe, NULL, CLSCTX_INPROC_SERVER, &IID_IStream, (void **)&s);
    printf("eigene %#lx, gebaut %ld\n", hr, gebaut);
    ULONG n = 0;
    IStream_Write(s, "Hallo Strom", 11, &n);
    HGLOBAL h = NULL;
    hr = GetHGlobalFromStream(s, &h);
    printf("speicher %#lx, %lu geschrieben, %.11s\n", hr, n, (char *)GlobalLock(h));
    GlobalUnlock(h);
    LARGE_INTEGER null = {0};
    IStream_Seek(s, null, STREAM_SEEK_SET, NULL);
    char text[16] = {0};
    hr = IStream_Read(s, text, 5, &n);
    printf("gelesen %#lx %s\n", hr, text);
    IStream_Release(s);
    CoRevokeClassObject(anmeldung);
    printf("abgemeldet %d\n", FAILED(CoCreateInstance(&CLSID_Probe, NULL, CLSCTX_ALL, &IID_IStream, (void **)&s)));

    WCHAR band[64], pfade[64], datei[MAX_PATH];
    DWORD len = 0;
    BOOL ok = GetVolumeNameForVolumeMountPointW(L"C:\\", band, 64);
    printf("band %d, form %d\n", ok, wcsncmp(band, L"\\\\?\\Volume{", 11) == 0 && band[wcslen(band) - 1] == '\\');
    ok = GetVolumePathNamesForVolumeNameW(band, pfade, 64, &len);
    printf("zurueck %d %ls\n", ok, pfade);
    swprintf(datei, MAX_PATH, L"%lsWindows", band);
    printf("darunter %d\n", (GetFileAttributesW(datei) & FILE_ATTRIBUTE_DIRECTORY) != 0 && GetFileAttributesW(datei) != INVALID_FILE_ATTRIBUTES);

    WCHAR zahl[32];
    NUMBERFMTW form = {2, 1, 3, L",", L".", 1};
    GetNumberFormatEx(NULL, 0, L"-1234567.891", &form, zahl, 32);
    printf("zahl %ls\n", zahl);
    FoldStringW(MAP_FOLDDIGITS, L"\x0663\x0664", -1, zahl, 32);
    printf("ziffern %ls\n", zahl);

    /* Chromium blendet Abschnitte über ntdll ein */
    HMODULE nt = GetModuleHandleW(L"ntdll.dll");
    MapView map = (MapView)(void *)GetProcAddress(nt, "NtMapViewOfSection");
    UnmapView unmap = (UnmapView)(void *)GetProcAddress(nt, "NtUnmapViewOfSection");
    HANDLE m = CreateFileMappingW(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE, 0, 65536, NULL);
    void *a = NULL;
    SIZE_T groesse = 0;
    LONG st = map(m, GetCurrentProcess(), &a, 0, 0, NULL, &groesse, 1 /* ViewShare */, 0, PAGE_READWRITE);
    char *b = MapViewOfFile(m, FILE_MAP_ALL_ACCESS, 0, 0, 0);
    strcpy(a, "geteilt");
    printf("abschnitt %#lx, gross %d, %s\n", st, groesse == 65536, b);
    printf("weg %#lx\n", unmap(GetCurrentProcess(), a));
    UnmapViewOfFile(b);
    CloseHandle(m);

    WSADATA wsa;
    WSAStartup(MAKEWORD(2, 2), &wsa);
    ADDRINFOEXW wunsch = {.ai_family = AF_INET, .ai_socktype = SOCK_DGRAM}, *antwort = NULL;
    int e = GetAddrInfoExW(L"127.0.0.1", L"80", NS_ALL, NULL, &wunsch, &antwort, NULL, NULL, NULL, NULL);
    struct sockaddr_in *adr = antwort ? (struct sockaddr_in *)antwort->ai_addr : NULL;
    printf("name %d, %s:%d\n", e, adr ? inet_ntoa(adr->sin_addr) : "", adr ? ntohs(adr->sin_port) : 0);
    FreeAddrInfoExW(antwort);
    WSACleanup();
    CoUninitialize();
    printf("ende\n");
    return 0;
}
