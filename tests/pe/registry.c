/* W7: Registry (advapi32). Aufruf: registry write | registry read | registry clean */
#include <stdio.h>
#include <string.h>
#include <windows.h>

#define KEY L"Software\\NoctaTest\\App"

static int fail(const char *what, LONG r) {
    printf("FEHLER %s: %ld\n", what, r);
    return 1;
}

/* Viele Einträge, während andere Prozesse dasselbe tun: anlegen, ändern, löschen; am Ende zählen */
static int viele(const char *wer, int alle) {
    enum { N = 700 };
    HKEY top, k;
    char name[80], text[200];
    int i, fehler = 0, da = 0;
    DWORD v, cb, t = GetTickCount();
    if (alle) {
        DWORD unter = 0;
        for (const char *w = wer; *w; w++) {
            sprintf(name, "Software\\NoctaViele\\%c", *w);
            if (RegOpenKeyExA(HKEY_LOCAL_MACHINE, name, 0, KEY_READ, &top)) return 1;
            RegQueryInfoKeyA(top, 0, 0, 0, &unter, 0, 0, 0, 0, 0, 0, 0);
            da += unter;
            for (i = 0; i < N; i++) {
                sprintf(name, "Schluessel %d", i), cb = 4, v = 0;
                if (RegOpenKeyExA(top, name, 0, KEY_READ, &k)) { fehler++; continue; }
                if (RegQueryValueExA(k, "Zahl", 0, 0, (BYTE *)&v, &cb) || v != (DWORD)i + 1) fehler++;
                if (RegQueryValueExA(k, "Weg", 0, 0, 0, 0) != ERROR_FILE_NOT_FOUND) fehler++;
                RegCloseKey(k);
            }
            RegCloseKey(top);
        }
        printf("viele %d fehler %d\n", da, fehler);
        return fehler;
    }
    sprintf(name, "Software\\NoctaViele\\%s", wer);
    if (RegCreateKeyExA(HKEY_LOCAL_MACHINE, name, 0, 0, 0, KEY_ALL_ACCESS, 0, &top, 0)) return 1;
    memset(text, 'x', sizeof text), text[199] = 0;
    for (i = 0; i < N; i++) {
        sprintf(name, "Schluessel %d", i);
        fehler += RegCreateKeyExA(top, name, 0, 0, 0, KEY_ALL_ACCESS, 0, &k, 0) != 0;
        v = i, fehler += RegSetValueExA(k, "Zahl", 0, REG_DWORD, (BYTE *)&v, 4) != 0;
        fehler += RegSetValueExA(k, "Weg", 0, REG_SZ, (BYTE *)text, sizeof text) != 0;
        v = i + 1, fehler += RegSetValueExA(k, "Zahl", 0, REG_DWORD, (BYTE *)&v, 4) != 0;
        fehler += RegDeleteValueA(k, "Weg") != 0;
        RegCloseKey(k);
    }
    fprintf(stderr, "%s: %lu ms\n", wer, (unsigned long)(GetTickCount() - t));
    return fehler;
}

int main(int argc, char **argv) {
    const char *mode = argc > 1 ? argv[1] : "write";
    HKEY k;
    DWORD disp = 0;
    LONG r;
    if (!strcmp(mode, "viele") && argc > 2) return viele(argv[2], 0);
    if (!strcmp(mode, "zaehlen") && argc > 2) return viele(argv[2], 1);
    if (!strcmp(mode, "write")) {
        r = RegCreateKeyExW(HKEY_CURRENT_USER, KEY, 0, NULL, 0, KEY_ALL_ACCESS, NULL, &k, &disp);
        if (r) return fail("RegCreateKeyExW", r);
        printf("disp %lu\n", disp);
        DWORD v = 42;
        ULONGLONG q = 0x1122334455667788ULL;
        const WCHAR *s = L"Grüße aus Nocta";
        const WCHAR ms[] = L"eins\0zwei\0";
        BYTE bin[3] = {1, 2, 0xFF};
        if ((r = RegSetValueExW(k, L"Zahl", 0, REG_DWORD, (BYTE *)&v, sizeof v))) return fail("dword", r);
        if ((r = RegSetValueExW(k, L"Gross", 0, REG_QWORD, (BYTE *)&q, sizeof q))) return fail("qword", r);
        if ((r = RegSetValueExW(k, L"Text", 0, REG_SZ, (BYTE *)s, (DWORD)((wcslen(s) + 1) * 2)))) return fail("sz", r);
        if ((r = RegSetValueExW(k, L"Liste", 0, REG_MULTI_SZ, (BYTE *)ms, sizeof ms))) return fail("multi", r);
        if ((r = RegSetValueExW(k, L"Bin", 0, REG_BINARY, bin, 3))) return fail("bin", r);
        if ((r = RegSetValueExA(k, "Pfad", 0, REG_EXPAND_SZ, (BYTE *)"%NOCTA_REG_HOME%\\daten", 23))) return fail("expand A", r);
        HKEY sub;
        RegCreateKeyExA(k, "Unter1", 0, NULL, 0, KEY_ALL_ACCESS, NULL, &sub, NULL);
        RegCloseKey(sub);
        RegCreateKeyExA(k, "Unter2\\Tief", 0, NULL, 0, KEY_ALL_ACCESS, NULL, &sub, NULL);
        RegCloseKey(sub);
        RegCloseKey(k);
        /* zweites Öffnen: vorhandener Schlüssel */
        RegCreateKeyExW(HKEY_CURRENT_USER, KEY, 0, NULL, 0, KEY_ALL_ACCESS, NULL, &k, &disp);
        printf("disp %lu\n", disp);
        RegCloseKey(k);
        printf("geschrieben\n");
        return 0;
    }
    if (!strcmp(mode, "read")) {
        /* andere Schreibweise: Registry ignoriert Groß/Klein */
        r = RegOpenKeyExW(HKEY_CURRENT_USER, L"software\\NOCTATEST\\app", 0, KEY_READ, &k);
        if (r) return fail("RegOpenKeyExW", r);
        DWORD t, v, cb = sizeof v;
        r = RegQueryValueExW(k, L"zahl", NULL, &t, (BYTE *)&v, &cb);
        printf("zahl %ld %lu %lu %lu\n", r, t, v, cb);
        ULONGLONG q;
        cb = sizeof q;
        RegGetValueW(k, NULL, L"Gross", RRF_RT_REG_QWORD, &t, &q, &cb);
        printf("qword %llx\n", q);
        /* Größe erfragen, zu kleiner Puffer, dann richtig */
        cb = 0;
        r = RegQueryValueExW(k, L"Text", NULL, &t, NULL, &cb);
        WCHAR small[4];
        DWORD cb2 = sizeof small;
        LONG r2 = RegQueryValueExW(k, L"Text", NULL, &t, (BYTE *)small, &cb2);
        WCHAR w[64];
        cb2 = sizeof w;
        RegQueryValueExW(k, L"Text", NULL, &t, (BYTE *)w, &cb2);
        char u8[128];
        WideCharToMultiByte(CP_UTF8, 0, w, -1, u8, sizeof u8, NULL, NULL);
        printf("text %ld %lu %ld %s\n", r, cb, r2, u8);
        /* A-Variante liefert UTF-8 */
        char a[64];
        cb = sizeof a;
        RegQueryValueExA(k, "Text", NULL, &t, (BYTE *)a, &cb);
        printf("textA %s %lu\n", a, cb);
        /* REG_EXPAND_SZ: RegGetValue setzt ein */
        char p[256];
        cb = sizeof p;
        r = RegGetValueA(HKEY_CURRENT_USER, "Software\\NoctaTest\\App", "Pfad", RRF_RT_REG_SZ, &t, p, &cb);
        printf("pfad %ld %lu %s\n", r, t, p);
        r = RegGetValueA(k, NULL, "Zahl", RRF_RT_REG_SZ, NULL, NULL, NULL);
        printf("falscher typ %ld\n", r);
        /* Mehrfachtext, Binärdaten */
        WCHAR m[32];
        cb = sizeof m;
        RegQueryValueExW(k, L"Liste", NULL, &t, (BYTE *)m, &cb);
        printf("liste %ls|%ls %lu\n", m, m + 5, cb);
        BYTE b[8];
        cb = sizeof b;
        RegQueryValueExW(k, L"Bin", NULL, &t, b, &cb);
        printf("bin %lu %02x%02x%02x\n", cb, b[0], b[1], b[2]);
        /* Aufzählen */
        DWORD nsub, nval, maxv;
        RegQueryInfoKeyW(k, NULL, NULL, NULL, &nsub, NULL, NULL, &nval, &maxv, NULL, NULL, NULL);
        printf("info %lu %lu %lu\n", nsub, nval, maxv);
        WCHAR name[64];
        printf("keys");
        for (DWORD i = 0;; i++) {
            DWORD cch = 64;
            if (RegEnumKeyExW(k, i, name, &cch, NULL, NULL, NULL, NULL) != ERROR_SUCCESS) break;
            printf(" %ls", name);
        }
        printf("\nvalues");
        for (DWORD i = 0;; i++) {
            DWORD cch = 64;
            if (RegEnumValueW(k, i, name, &cch, NULL, &t, NULL, NULL) == ERROR_NO_MORE_ITEMS) break;
            printf(" %ls:%lu", name, t);
        }
        printf("\n");
        r = RegOpenKeyExW(HKEY_CURRENT_USER, L"Software\\GibtEsNicht", 0, KEY_READ, &k);
        printf("fehlt %ld\n", r);
        /* Vorbelegung in HKLM */
        WCHAR pf[128];
        cb = sizeof pf;
        RegGetValueW(HKEY_LOCAL_MACHINE, L"SOFTWARE\\Microsoft\\Windows\\CurrentVersion", L"ProgramFilesDir", RRF_RT_REG_SZ, NULL, pf, &cb);
        printf("programfiles %ls\n", pf);
        return 0;
    }
    if (!strcmp(mode, "clean")) {
        r = RegOpenKeyExW(HKEY_CURRENT_USER, KEY, 0, KEY_ALL_ACCESS, &k);
        if (r) return fail("open", r);
        printf("delval %ld\n", RegDeleteValueW(k, L"Bin"));
        printf("delval2 %ld\n", RegDeleteValueW(k, L"Bin"));
        RegCloseKey(k);
        /* Schlüssel mit Unterschlüsseln lässt sich nicht einzeln löschen */
        printf("delkey %ld\n", RegDeleteKeyW(HKEY_CURRENT_USER, L"Software\\NoctaTest\\App"));
        printf("deltree %ld\n", RegDeleteTreeW(HKEY_CURRENT_USER, L"Software\\NoctaTest"));
        printf("weg %ld\n", RegOpenKeyExW(HKEY_CURRENT_USER, KEY, 0, KEY_READ, &k));
        printf("hku %ld\n", RegOpenKeyExW(HKEY_USERS, L".DEFAULT", 0, KEY_READ, &k));
        return 0;
    }
    return 2;
}
