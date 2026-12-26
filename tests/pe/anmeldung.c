// Ein Produkt, das sich selbst in der Registry als installiert anmeldet, wie Office es macht: msi.dll findet es
#include <windows.h>
#include <msi.h>
#include <stdio.h>
#include <wchar.h>

static int fails;
#define CHECK(c)                                                                                                       \
    do {                                                                                                               \
        if (!(c)) {                                                                                                    \
            printf("Zeile %d: %s\n", __LINE__, #c);                                                                   \
            fails++;                                                                                                   \
        }                                                                                                              \
    } while (0)

#define PRODUCT L"{9AC08E99-230B-47E8-9721-4577B7F124EA}"
#define COMPONENT L"{8265A5EF-46C7-4D46-812C-076F2A28F7CB}"
#define GROUP L"{5812C571-53F0-4467-BEFA-0A4F47A9437C}"
#define USERDATA L"SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Installer\\UserData\\S-1-5-18\\"
#define CLASSES L"Software\\Classes\\Installer\\"
#define PACKED L"99E80CA9B0328e74791254777B1F42AE"

static void put(const WCHAR *key, const WCHAR *name, DWORD type, const void *data, DWORD n) {
    HKEY k;
    CHECK(RegCreateKeyExW(HKEY_LOCAL_MACHINE, key, 0, NULL, 0, KEY_ALL_ACCESS, NULL, &k, NULL) == 0);
    if (name)
        CHECK(RegSetValueExW(k, name, 0, type, data, n) == 0);
    RegCloseKey(k);
}
#define SZ(s) REG_SZ, s, sizeof(s)

int main(void) {
    WCHAR code[39], path[MAX_PATH], self[MAX_PATH], parent[MAX_FEATURE_CHARS + 1], feature[MAX_FEATURE_CHARS + 1];
    DWORD n;
    CHECK(MsiGetProductCodeW(COMPONENT, code) == ERROR_UNKNOWN_COMPONENT);
    CHECK(MsiQueryProductStateW(PRODUCT) == INSTALLSTATE_UNKNOWN);

    GetModuleFileNameW(NULL, self, MAX_PATH);
    put(CLASSES L"Products\\" PACKED, L"ProductName", SZ(L"Schreibzeug"));
    put(CLASSES L"Features\\" PACKED, L"Haupt", SZ(L""));
    put(CLASSES L"Features\\" PACKED, L"Neben", SZ(L"\x06Haupt"));
    put(USERDATA L"Components\\FE5A56287C6464D418C270F6A2827FBC", PACKED, REG_SZ, self, (wcslen(self) + 1) * 2);
    // Verweis: Produkt, Feature, Komponente, freier Text
    put(CLASSES L"Components\\175C21850F357644EBAFA0F4749A34C7", L"stift.exe", REG_MULTI_SZ,
        L"Vz`gY,3K,?HcCDN2wW9tHaupt>PmAvQu]'p@Lp1cK=K,WjText\0", sizeof(L"Vz`gY,3K,?HcCDN2wW9tHaupt>PmAvQu]'p@Lp1cK=K,WjText\0"));

    CHECK(MsiQueryProductStateW(PRODUCT) == INSTALLSTATE_DEFAULT);
    CHECK(MsiGetProductCodeW(COMPONENT, code) == 0 && !_wcsicmp(code, PRODUCT));
    n = MAX_PATH;
    CHECK(MsiGetComponentPathW(PRODUCT, COMPONENT, path, &n) == INSTALLSTATE_LOCAL && !wcscmp(path, self));
    n = MAX_PATH;
    CHECK(MsiProvideQualifiedComponentExW(GROUP, L"STIFT.exe", 0, PRODUCT, 0, 0, path, &n) == 0 && !wcscmp(path, self));
    n = MAX_PATH;
    CHECK(MsiProvideQualifiedComponentExW(GROUP, L"fehlt", 0, NULL, 0, 0, path, &n) == ERROR_INDEX_ABSENT);
    CHECK(MsiQueryFeatureStateW(PRODUCT, L"Haupt") == INSTALLSTATE_LOCAL);
    CHECK(MsiQueryFeatureStateW(PRODUCT, L"Neben") == INSTALLSTATE_ABSENT);
    CHECK(MsiEnumFeaturesW(PRODUCT, 1, feature, parent) == 0 && !wcscmp(feature, L"Neben") && !wcscmp(parent, L"Haupt"));
    n = MAX_PATH;
    CHECK(MsiGetProductInfoW(PRODUCT, L"ProductName", path, &n) == 0 && !wcscmp(path, L"Schreibzeug"));
    CHECK(MsiEnumProductsW(0, code) == 0 && !_wcsicmp(code, PRODUCT) && MsiEnumProductsW(1, code) == ERROR_NO_MORE_ITEMS);
    puts(fails ? "mit Fehlern" : "alles in Ordnung");
    return fails;
}
