/* Entfernte Aufrufe (RPC) zwischen zwei Prozessen: Dieselbe EXE läuft als Dienst (Argument „dienst“) und als Aufrufer.
 * Die Stubs in fern_c.c und fern_s.c erzeugt widl aus fern.idl. Gebaut mit mingw-w64. */
#include <windows.h>
#include <rpc.h>
#include <stdio.h>
#include <stdlib.h>
#include "fern.h"

extern RPC_IF_HANDLE S_Fern_v1_2_s_ifspec;
static HANDLE bereit;
static volatile LONG geprueft, frei;

void *__RPC_USER MIDL_user_allocate(size_t n) { InterlockedIncrement(&frei); return malloc(n); }
void __RPC_USER MIDL_user_free(void *p) { InterlockedDecrement(&frei); free(p); }

/* ---- Dienst ---- */

LONG S_Summe(handle_t h, LONG a, short b, hyper c, boolean d, ULONG e, LONG f) { return a + b + (LONG)(c >> 32) + d * 1000 + (LONG)e * 10 + f; }
LONG S_Drehen(handle_t h, const wchar_t *t, wchar_t **aus)
{
    int n = lstrlenW(t), i;
    *aus = MIDL_user_allocate((n + 1) * 2);
    for (i = 0; i < n; i++) (*aus)[i] = t[n - 1 - i];
    (*aus)[n] = 0;
    return n;
}
LONG S_Laenge(handle_t h, const wchar_t *t, const char *s) { return (t ? lstrlenW(t) : -100) + lstrlenA(s); }
LONG S_Fuellen(handle_t h, LONG platz, LONG *benutzt, byte *p)
{
    LONG i;
    *benutzt = platz / 2;
    for (i = 0; i < *benutzt; i++) p[i] = (byte)(i * 3);
    return platz;
}
LONG S_Struktur(handle_t h, Zahlen w, Zahlen *z, Kennung *id)
{
    z->klein += w.klein; z->gross *= w.gross; z->riesig += w.riesig; z->komma += w.komma;
    return id->vier[7];
}
LONG S_Text(handle_t h, Eintrag *ein, Eintrag *aus)
{
    int n = lstrlenW(ein->name);
    aus->nummer = ein->nummer + 1;
    aus->name = MIDL_user_allocate((n + 2) * 2);
    lstrcpyW(aus->name, ein->name);
    lstrcatW(aus->name, L"!");
    aus->mehr = NULL;
    if (ein->mehr) {
        aus->mehr = MIDL_user_allocate(sizeof(Zahlen));
        *aus->mehr = *ein->mehr;
        aus->mehr->gross++;
    }
    return n;
}
LONG S_Offen(handle_t h, Reihe *r, LONG n, wchar_t **namen)
{
    LONG s = 0, i;
    for (i = 0; i < r->anzahl; i++) s += r->werte[i];
    for (i = 0; i < n; i++) s += 1000 * lstrlenW(namen[i]);
    return s;
}
LONG S_Kette(handle_t h, Knoten *k) { LONG s = 0; for (; k; k = k->weiter) s = s * 10 + k->wert; return s; }
Farbe S_Farbig(handle_t h, Farbe f, Beliebig *b)
{
    if (b->art == 1) return b->wahl.zahl == 77 ? BLAU : ROT;
    if (b->art == 2) return lstrlenW(b->wahl.text) == 4 ? BLAU : ROT;
    return f;
}
LONG S_Bereich(handle_t h, LONG n) { return n * 2; }
LONG S_Fehler(handle_t h)
{
    ULONG stufe = 0, verfahren = 0;
    HANDLE token = NULL;
    BOOL vorher = OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, TRUE, &token), mitten, danach;
    RPC_STATUS a = RpcImpersonateClient(NULL), b, c;
    mitten = OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, TRUE, &token);
    if (mitten) CloseHandle(token);
    b = RpcRevertToSelf();
    danach = OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, TRUE, &token);
    if (vorher || !mitten || danach) return -1;
    c = RpcBindingInqAuthClientW(h, NULL, NULL, &stufe, &verfahren, NULL);
    return a == 0 && b == 0 && c == 0 ? (LONG)(stufe * 100 + verfahren) : -(LONG)c;
}
/* Meldet, wie viel vom Dienst angeforderter Speicher noch belegt ist, und beendet ihn */
void S_Ende(handle_t h) { ExitProcess(frei == 0 ? 7 : 100 + frei); }

static RPC_STATUS CALLBACK pruefen(RPC_IF_HANDLE spec, void *zusammenhang)
{
    InterlockedIncrement(&geprueft);
    return zusammenhang && RpcBindingInqAuthClientW(zusammenhang, NULL, NULL, NULL, NULL, NULL) != RPC_S_INVALID_BINDING ? RPC_S_OK : 5;
}
static int dienst(const wchar_t *name, const wchar_t *ereignis)
{
    RPC_BINDING_VECTOR *v = NULL;
    RPC_STATUS s = RpcServerUseProtseqEpW((RPC_WSTR)L"ncalrpc", RPC_C_LISTEN_MAX_CALLS_DEFAULT, (RPC_WSTR)name, NULL);
    if (s == 0) s = RpcServerRegisterIf2(S_Fern_v1_2_s_ifspec, NULL, NULL, 0, RPC_C_LISTEN_MAX_CALLS_DEFAULT, 1 << 20, pruefen);
    if (s == 0) s = RpcServerInqBindings(&v);
    if (s == 0 && v->Count != 1) return 90;
    if (s == 0) s = RpcBindingVectorFree(&v);
    if (s == 0 && RpcMgmtIsServerListening(NULL) != RPC_S_NOT_LISTENING) return 91;
    if (s == 0) s = RpcServerListen(1, RPC_C_LISTEN_MAX_CALLS_DEFAULT, TRUE);
    if (s) return s;
    SetEvent(OpenEventW(EVENT_MODIFY_STATE, FALSE, ereignis));
    return RpcMgmtWaitServerListen();
}

/* ---- Aufrufer ---- */

static DWORD ausnahme;
static LONG CALLBACK merken(EXCEPTION_POINTERS *p)
{
    if (p->ExceptionRecord->ExceptionCode < 1000 || p->ExceptionRecord->ExceptionCode > 2000) return EXCEPTION_CONTINUE_SEARCH;
    ausnahme = p->ExceptionRecord->ExceptionCode;
    return EXCEPTION_CONTINUE_EXECUTION; /* RaiseException kehrt zurück, der Aufruf liefert Unsinn */
}
static handle_t verbinden(const wchar_t *weg, const wchar_t *name)
{
    RPC_WSTR text = NULL;
    handle_t h = NULL;
    RpcStringBindingComposeW(NULL, (RPC_WSTR)weg, NULL, (RPC_WSTR)name, NULL, &text);
    if (RpcBindingFromStringBindingW(text, &h)) h = NULL;
    RpcStringFreeW(&text);
    return h;
}

int wmain(int argc, wchar_t **argv)
{
    wchar_t name[64], ereignis[64], zeile[600], pfad[MAX_PATH], *aus = NULL;
    STARTUPINFOW si = {sizeof si};
    PROCESS_INFORMATION pi;
    handle_t h, zweite = NULL, tot;
    LONG l, m, i;
    DWORD ende = 0;

    if (argc == 4) return dienst(argv[2], argv[3]);
    AddVectoredExceptionHandler(1, merken);
    wsprintfW(name, L"Fern-%u", GetCurrentProcessId());
    wsprintfW(ereignis, L"FernBereit-%u", GetCurrentProcessId());
    bereit = CreateEventW(NULL, TRUE, FALSE, ereignis);
    GetModuleFileNameW(NULL, pfad, MAX_PATH);
    wsprintfW(zeile, L"\"%s\" dienst %s %s", pfad, name, ereignis);
    h = verbinden(L"ncalrpc", name);

    l = RpcMgmtIsServerListening(h);
    ausnahme = 0;
    Bereich(h, 1);
    printf("ohne Dienst %ld %lu\n", l, ausnahme);
    if (!CreateProcessW(NULL, zeile, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi)) return 1;
    if (WaitForSingleObject(bereit, 20000)) return 2;
    l = RpcMgmtIsServerListening(h);
    printf("mit Dienst %ld\n", l);

    l = Summe(h, 1, -2, (hyper)3 << 32, 1, 4, 5);
    printf("Summe %ld\n", l);
    l = Drehen(h, L"Nocta", &aus);
    printf("Drehen %ld %ls\n", l, aus);
    MIDL_user_free(aus);
    l = Laenge(h, L"sieben!", "drei");
    m = Laenge(h, NULL, "");
    printf("Laenge %ld %ld\n", l, m);
    {
        byte p[10];
        LONG n = 0;
        memset(p, 0xEE, sizeof p);
        l = Fuellen(h, 10, &n, p);
        printf("Fuellen %ld %ld:", l, n);
        for (i = 0; i < 5; i++) printf(" %d", p[i]);
        printf("\n");
    }
    {
        Zahlen a = {1, 2, 3, 0.5}, b = {10, 20, (hyper)1 << 40, 1.5};
        Kennung id = {1, 2, 3, {0, 0, 0, 0, 0, 0, 0, 42}};
        Eintrag ein = {5, L"Ein Name", &a}, zurueck;
        l = Struktur(h, a, &b, &id);
        printf("Struktur %ld: %d %ld %lx %d\n", l, b.klein, b.gross, (LONG)(b.riesig >> 32), (int)(b.komma * 10));
        memset(&zurueck, 0xCC, sizeof zurueck); /* Zufall darf nicht stören */
        l = Text(h, &ein, &zurueck);
        printf("Text %ld: %ld %ls %ld %d\n", l, zurueck.nummer, zurueck.name, zurueck.mehr->gross, (int)(zurueck.mehr->komma * 10));
        MIDL_user_free(zurueck.name);
        MIDL_user_free(zurueck.mehr);
        ein.mehr = NULL;
        l = Text(h, &ein, &zurueck);
        printf("Text ohne Zusatz %ld %d\n", l, zurueck.mehr == NULL);
        MIDL_user_free(zurueck.name);
    }
    {
        Reihe *r = malloc(sizeof(Reihe) + 4 * sizeof(LONG));
        wchar_t *namen[3] = {L"a", L"bcd", L""};
        Knoten c = {3, NULL}, b = {2, &c}, a = {1, &b};
        r->anzahl = 4;
        for (i = 0; i < 4; i++) r->werte[i] = i + 1;
        l = Offen(h, r, 3, namen);
        m = Kette(h, &a);
        printf("Offen %ld, Kette %ld\n", l, m);
        free(r);
    }
    {
        Beliebig b;
        int f1, f2, f3;
        b.art = 1; b.wahl.zahl = 77;
        f1 = Farbig(h, ROT, &b);
        b.art = 2; b.wahl.text = L"vier";
        f2 = Farbig(h, ROT, &b);
        b.art = 9;
        f3 = Farbig(h, ROT, &b);
        printf("Farbig %d %d %d\n", f1, f2, f3);
    }
    ausnahme = 0;
    l = Bereich(h, 10);
    Bereich(h, 11);
    printf("Bereich %ld, daneben %lu\n", l, ausnahme);

    RpcBindingCopy(h, &zweite);
    l = Fehler(h);
    m = RpcBindingSetAuthInfoExW(zweite, NULL, RPC_C_AUTHN_LEVEL_PKT_PRIVACY, RPC_C_AUTHN_WINNT, NULL, 0, NULL);
    printf("Anmeldung %ld, %ld %ld\n", l, m, Fehler(zweite));
    tot = zweite;
    l = RpcBindingFree(&zweite);
    m = RpcBindingFree(&tot);
    printf("Freigabe %ld %d, noch einmal %ld\n", l, zweite == NULL, m);
    printf("Netz %d\n", verbinden(L"ncacn_ip_tcp", L"135") == NULL);

    ausnahme = 0;
    Ende(h);
    if (WaitForSingleObject(pi.hProcess, 20000)) return 3;
    GetExitCodeProcess(pi.hProcess, &ende);
    printf("Dienst endet mit %lu, Aufrufer sieht %lu, Speicher %ld\n", ende, ausnahme, frei);
    return 0;
}
