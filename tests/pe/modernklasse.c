// Kleine DLL mit einer eigenen Klasse der Windows-Laufzeit (WinRT): „Nocta.Test.Gruss“. Ihr Zeiger
// auf die Schnittstelle wird vom Programm nur auf Referenzen und eine Zahl geprüft.
#include <windows.h>
#include <string.h>

typedef struct Object {
    const void *const *vtbl;
    LONG refs;
} Object;
static const GUID UNKNOWN = {0, 0, 0, {0xc0, 0, 0, 0, 0, 0, 0, 0x46}};
static const GUID FACTORY = {0x35, 0, 0, {0xc0, 0, 0, 0, 0, 0, 0, 0x46}};

static HRESULT WINAPI query(Object *o, const GUID *iid, void **out) {
    *out = NULL;
    if (memcmp(iid, &UNKNOWN, 16) && memcmp(iid, &FACTORY, 16)) return E_NOINTERFACE;
    InterlockedIncrement(&o->refs);
    *out = o;
    return S_OK;
}
static ULONG WINAPI add(Object *o) { return InterlockedIncrement(&o->refs); }
static ULONG WINAPI release(Object *o) { return InterlockedDecrement(&o->refs); }
static HRESULT WINAPI none(void) { return E_NOTIMPL; }
static HRESULT WINAPI number(Object *o, int *out) {
    *out = 4711;
    return S_OK;
}
static const void *const GREETING[] = {query, add, release, none, none, none, number};
static Object greeting = {GREETING, 0};
static HRESULT WINAPI activate(Object *o, void **out) {
    InterlockedIncrement(&greeting.refs);
    *out = &greeting;
    return S_OK;
}
static const void *const MAKER[] = {query, add, release, none, none, none, activate};
static Object factory = {MAKER, 0};

typedef const wchar_t *(WINAPI *raw_t)(void *, UINT32 *);
__declspec(dllexport) HRESULT WINAPI DllGetActivationFactory(void *name, void **out) {
    raw_t raw = (raw_t)GetProcAddress(GetModuleHandleA("combase.dll"), "WindowsGetStringRawBuffer");
    if (wcscmp(raw(name, NULL), L"Nocta.Test.Gruss")) return CLASS_E_CLASSNOTAVAILABLE;
    InterlockedIncrement(&factory.refs);
    *out = &factory;
    return S_OK;
}
__declspec(dllexport) LONG offen(void) { return factory.refs; }
