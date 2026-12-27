// Angaben für Bedienungshilfen: IAccPropServices (Dynamic Annotation API)
#define COBJMACROS
#define INITGUID
#include <windows.h>
#include <initguid.h>
#include <oleacc.h>
#include <stdio.h>

DEFINE_GUID(KLASSE, 0xb5f8350b, 0x0548, 0x48b1, 0xa6, 0xee, 0x88, 0xbd, 0x00, 0xb4, 0xa5, 0xe7);
DEFINE_GUID(DIENST, 0x6e26e776, 0x04f0, 0x495d, 0x80, 0xe4, 0x33, 0x30, 0x35, 0x2e, 0x31, 0x69);
DEFINE_GUID(NAME, 0x608d3df8, 0x8128, 0x4aa7, 0xa4, 0x28, 0xf5, 0x5e, 0x49, 0x26, 0x72, 0x91);

int main(void) {
    CoInitialize(NULL);
    IAccPropServices *s = NULL;
    HRESULT hr = CoCreateInstance(&KLASSE, NULL, CLSCTX_INPROC_SERVER, &DIENST, (void **)&s);
    printf("dienst %08lx %d\n", hr, s != NULL);
    if (!s) return 1;
    HWND w = CreateWindowExW(0, L"STATIC", L"Text", WS_POPUP, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
    HRESULT a = IAccPropServices_SetHwndPropStr(s, w, OBJID_CLIENT, 7, NAME, L"Hinweis");
    VARIANT v;
    VariantInit(&v);
    V_VT(&v) = VT_I4;
    V_I4(&v) = 2;
    HRESULT b = IAccPropServices_SetHwndProp(s, w, OBJID_CLIENT, 7, NAME, v);
    HRESULT c = IAccPropServices_SetHwndPropStr(s, (HWND)(ULONG_PTR)0x1234, OBJID_CLIENT, 7, NAME, L"Hinweis");
    printf("fenster %08lx %08lx falsch %08lx\n", a, b, c);
    BYTE *id = NULL;
    DWORD n = 0;
    a = IAccPropServices_ComposeHwndIdentityString(s, w, OBJID_CLIENT, 7, &id, &n);
    HWND w2 = NULL;
    DWORD obj = 0, child = 0;
    b = IAccPropServices_DecomposeHwndIdentityString(s, id, n, &w2, &obj, &child);
    printf("kennung %08lx %08lx %d %d %lu\n", a, b, w2 == w, obj == (DWORD)OBJID_CLIENT, child);
    a = IAccPropServices_SetPropValue(s, id, n, NAME, v);
    b = IAccPropServices_SetPropValue(s, id, n - 1, NAME, v);
    HMENU m = NULL;
    c = IAccPropServices_DecomposeHmenuIdentityString(s, id, n, &m, &child);
    printf("wert %08lx kurz %08lx als_menue %08lx\n", a, b, c);
    CoTaskMemFree(id);
    MSAAPROPID props[1] = {NAME};
    a = IAccPropServices_ClearHwndProps(s, w, OBJID_CLIENT, 7, props, 1);
    HMENU menu = CreateMenu();
    b = IAccPropServices_SetHmenuPropStr(s, menu, 1, NAME, L"Datei");
    printf("weg %08lx menue %08lx\n", a, b);
    printf("frei %lu\n", IAccPropServices_Release(s));
    return 0;
}
