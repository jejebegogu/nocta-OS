/* Vererbte Rechte eigener Objekte, einmalige Initialisierung und Bitfelder aus ntdll, Kalender und
 * Zahlenformate nach LCID, Pfadhelfer (Verhalten nach Microsoft-Doku). */
#include <windows.h>
#include <shlwapi.h>
#include <aclapi.h>
#include <sddl.h>
#include <stdio.h>
#include <math.h>
#include <ctype.h>

static int fehler = 0;
#define PRUEFE(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s\n", __LINE__, #c); fehler = 1; } } while (0)

typedef struct { ULONG bits; ULONG *feld; } BITMAP_RTL;
#define NT(name, ret, ...) typedef ret (WINAPI *name##_t)(__VA_ARGS__); static name##_t p##name
NT(RtlRunOnceInitialize, void, void *);
NT(RtlRunOnceBeginInitialize, LONG, void *, ULONG, void **);
NT(RtlRunOnceComplete, LONG, void *, ULONG, void *);
NT(RtlRunOnceExecuteOnce, LONG, void *, void *, void *, void **);
NT(RtlInitializeBitMap, void, BITMAP_RTL *, ULONG *, ULONG);
NT(RtlFindNextForwardRunClear, ULONG, BITMAP_RTL *, ULONG, ULONG *);
NT(RtlNumberOfSetBits, ULONG, BITMAP_RTL *);
NT(RtlUpcaseUnicodeChar, WCHAR, WCHAR);
NT(RtlAllocateHeap, void *, void *, ULONG, SIZE_T);
NT(RtlFreeHeap, BOOLEAN, void *, ULONG, void *);
NT(RtlAcquireSRWLockExclusive, void, SRWLOCK *);
NT(RtlReleaseSRWLockExclusive, void, SRWLOCK *);

static int laeufe;
static ULONG WINAPI einmal(void *once, void *param, void **ctx) {
    (void)once;
    laeufe++;
    *ctx = param;
    return 1;
}

static void nt(void) {
    HMODULE m = GetModuleHandleW(L"ntdll.dll");
#define HOLE(n) PRUEFE((p##n = (n##_t)(void *)GetProcAddress(m, #n)) != NULL)
    HOLE(RtlRunOnceInitialize); HOLE(RtlRunOnceBeginInitialize); HOLE(RtlRunOnceComplete); HOLE(RtlRunOnceExecuteOnce);
    HOLE(RtlInitializeBitMap); HOLE(RtlFindNextForwardRunClear); HOLE(RtlNumberOfSetBits); HOLE(RtlUpcaseUnicodeChar);
    HOLE(RtlAllocateHeap); HOLE(RtlFreeHeap); HOLE(RtlAcquireSRWLockExclusive); HOLE(RtlReleaseSRWLockExclusive);
    if (fehler) return;

    void *once, *ctx = NULL;
    pRtlRunOnceInitialize(&once);
    PRUEFE(pRtlRunOnceBeginInitialize(&once, 1, &ctx) == (LONG)0xC0000001); /* nur nachsehen: noch nicht fertig */
    PRUEFE(pRtlRunOnceBeginInitialize(&once, 0, &ctx) == 0x103);
    PRUEFE(pRtlRunOnceComplete(&once, 4, NULL) == 0); /* gescheitert, der Nächste darf ran */
    PRUEFE(pRtlRunOnceBeginInitialize(&once, 0, &ctx) == 0x103);
    PRUEFE(pRtlRunOnceComplete(&once, 0, (void *)0x1230) == 0);
    PRUEFE(pRtlRunOnceBeginInitialize(&once, 0, &ctx) == 0 && ctx == (void *)0x1230);
    PRUEFE(pRtlRunOnceComplete(&once, 0, NULL) == (LONG)0xC0000001);
    /* Zwei Versuche nebeneinander: der erste gewinnt */
    pRtlRunOnceInitialize(&once);
    PRUEFE(pRtlRunOnceBeginInitialize(&once, 2, &ctx) == 0x103 && pRtlRunOnceBeginInitialize(&once, 2, &ctx) == 0x103);
    PRUEFE(pRtlRunOnceComplete(&once, 2, (void *)0x40) == 0 && pRtlRunOnceComplete(&once, 2, (void *)0x80) == (LONG)0xC0000001);
    PRUEFE(pRtlRunOnceBeginInitialize(&once, 2, &ctx) == 0 && ctx == (void *)0x40);
    pRtlRunOnceInitialize(&once);
    PRUEFE(pRtlRunOnceExecuteOnce(&once, einmal, (void *)0x50, &ctx) == 0 && ctx == (void *)0x50);
    PRUEFE(pRtlRunOnceExecuteOnce(&once, einmal, (void *)0x60, &ctx) == 0 && ctx == (void *)0x50 && laeufe == 1);

    ULONG feld[2] = {0x0000040F, 0xFFFFFFFF}, ab = 99;
    BITMAP_RTL bm;
    pRtlInitializeBitMap(&bm, feld, 40);
    PRUEFE(pRtlFindNextForwardRunClear(&bm, 0, &ab) == 6 && ab == 4);
    PRUEFE(pRtlFindNextForwardRunClear(&bm, 10, &ab) == 21 && ab == 11);
    PRUEFE(pRtlFindNextForwardRunClear(&bm, 32, &ab) == 0);
    PRUEFE(pRtlNumberOfSetBits(&bm) == 13);
    PRUEFE(pRtlUpcaseUnicodeChar(L'a') == L'A' && pRtlUpcaseUnicodeChar(0xE4) == 0xC4 && pRtlUpcaseUnicodeChar(L'1') == L'1');
    char *p = pRtlAllocateHeap(GetProcessHeap(), HEAP_ZERO_MEMORY, 100);
    PRUEFE(p && !p[0] && !p[99] && pRtlFreeHeap(GetProcessHeap(), 0, p));
    SRWLOCK l = SRWLOCK_INIT;
    pRtlAcquireSRWLockExclusive(&l);
    PRUEFE(!TryAcquireSRWLockShared(&l));
    pRtlReleaseSRWLockExclusive(&l);
    PRUEFE(TryAcquireSRWLockShared(&l));
    ReleaseSRWLockShared(&l);
}

/* Eintrag Nr. i: Kennbits, Rechte und ob er für SYSTEM gilt */
static int eintrag(PSECURITY_DESCRIPTOR sd, DWORD i, BYTE bits, DWORD rechte, WELL_KNOWN_SID_TYPE wer) {
    PACL acl;
    BOOL da, vor;
    ACCESS_ALLOWED_ACE *a;
    if (!GetSecurityDescriptorDacl(sd, &da, &acl, &vor) || !da || !acl || !GetAce(acl, i, (void **)&a)) return 0;
    return a->Header.AceFlags == bits && a->Mask == rechte && (wer == WinNullSid || IsWellKnownSid(&a->SidStart, wer));
}

static void rechte(void) {
    GENERIC_MAPPING key = {KEY_READ, KEY_WRITE, KEY_EXECUTE, KEY_ALL_ACCESS};
    PSECURITY_DESCRIPTOR eltern, eigen, neu = NULL, kind = NULL;
    HANDLE tok;
    SECURITY_DESCRIPTOR_CONTROL c;
    DWORD rev;
    PRUEFE(OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE, &tok));
    /* SYSTEM alles, Ersteller alles darunter, Benutzer lesen */
    PRUEFE(ConvertStringSecurityDescriptorToSecurityDescriptorW(L"O:SYG:SYD:(A;CI;KA;;;SY)(A;CIIO;GA;;;CO)(A;CI;KR;;;BU)", 1, &eltern, NULL));
    PRUEFE(CreatePrivateObjectSecurityEx(eltern, NULL, &neu, NULL, TRUE, SEF_DACL_AUTO_INHERIT, tok, &key));
    PRUEFE(neu && IsValidSecurityDescriptor(neu) && GetSecurityDescriptorControl(neu, &c, &rev));
    PRUEFE((c & (SE_SELF_RELATIVE | SE_DACL_AUTO_INHERITED | SE_DACL_PRESENT)) == (SE_SELF_RELATIVE | SE_DACL_AUTO_INHERITED | SE_DACL_PRESENT));
    PRUEFE(eintrag(neu, 0, INHERITED_ACE | CONTAINER_INHERIT_ACE, KEY_ALL_ACCESS, WinLocalSystemSid));
    PRUEFE(eintrag(neu, 1, INHERITED_ACE, KEY_ALL_ACCESS, WinNullSid));
    PRUEFE(eintrag(neu, 2, INHERITED_ACE | CONTAINER_INHERIT_ACE | INHERIT_ONLY_ACE, GENERIC_ALL, WinCreatorOwnerSid));
    PRUEFE(eintrag(neu, 3, INHERITED_ACE | CONTAINER_INHERIT_ACE, KEY_READ, WinBuiltinUsersSid));
    /* Eine Ebene tiefer dasselbe Ergebnis */
    PRUEFE(CreatePrivateObjectSecurityWithMultipleInheritance(neu, NULL, &kind, NULL, 0, TRUE, SEF_DACL_AUTO_INHERIT, tok, &key));
    PRUEFE(eintrag(kind, 2, INHERITED_ACE | CONTAINER_INHERIT_ACE | INHERIT_ONLY_ACE, GENERIC_ALL, WinCreatorOwnerSid));
    /* Eigene Rechte ersetzen nur die eigenen, geerbte bleiben */
    PRUEFE(ConvertStringSecurityDescriptorToSecurityDescriptorW(L"D:(A;;GR;;;WD)", 1, &eigen, NULL));
    PRUEFE(SetPrivateObjectSecurityEx(DACL_SECURITY_INFORMATION, eigen, &kind, SEF_DACL_AUTO_INHERIT, &key, tok));
    PRUEFE(eintrag(kind, 0, 0, KEY_READ, WinWorldSid) && eintrag(kind, 1, INHERITED_ACE | CONTAINER_INHERIT_ACE, KEY_ALL_ACCESS, WinLocalSystemSid));
    /* Ohne Vererbung zählt nur das Angegebene */
    PRUEFE(SetPrivateObjectSecurity(DACL_SECURITY_INFORMATION, eigen, &kind, &key, tok));
    PRUEFE(eintrag(kind, 0, 0, KEY_READ, WinWorldSid) && !eintrag(kind, 1, INHERITED_ACE | CONTAINER_INHERIT_ACE, KEY_ALL_ACCESS, WinLocalSystemSid));
    /* Ein fremder Besitzer geht nur ohne Prüfung */
    PRUEFE(!SetPrivateObjectSecurityEx(OWNER_SECURITY_INFORMATION, eltern, &kind, 0, &key, tok) && GetLastError() == ERROR_INVALID_OWNER);
    PRUEFE(SetPrivateObjectSecurityEx(OWNER_SECURITY_INFORMATION, eltern, &kind, SEF_AVOID_PRIVILEGE_CHECK | SEF_AVOID_OWNER_CHECK, &key, NULL));
    PSID o;
    BOOL vor;
    PRUEFE(GetSecurityDescriptorOwner(kind, &o, &vor) && IsWellKnownSid(o, WinLocalSystemSid));
    PRUEFE(DestroyPrivateObjectSecurity(&kind) && DestroyPrivateObjectSecurity(&neu));
    LocalFree(eltern);
    WCHAR *t;
    ULONG n;
    PRUEFE(ConvertSecurityDescriptorToStringSecurityDescriptorW(eigen, 1, DACL_SECURITY_INFORMATION, &t, &n) && !lstrcmpW(t, L"D:(A;;GR;;;WD)") && n == 15);
    LocalFree(t);
    PRUEFE(!ConvertStringSecurityDescriptorToSecurityDescriptorW(L"D:(A;;GR;;WD)", 1, &neu, NULL));
    LocalFree(eigen);
    CloseHandle(tok);
}

static void formate(void) {
    WCHAR w[80];
    DWORD n = 0;
    PRUEFE(GetCalendarInfoEx(L"en-US", CAL_GREGORIAN, NULL, CAL_SMONTHNAME3, w, 80, NULL) == 6 && !lstrcmpW(w, L"March"));
    PRUEFE(GetCalendarInfoEx(L"de-DE", CAL_GREGORIAN, NULL, CAL_SDAYNAME1, w, 80, NULL) == 7 && !lstrcmpW(w, L"Montag"));
    PRUEFE(GetCalendarInfoEx(L"en-US", CAL_GREGORIAN, NULL, CAL_SSHORTESTDAYNAME1 + 6, w, 80, NULL) == 3 && !lstrcmpW(w, L"Su"));
    PRUEFE(GetCalendarInfoEx(L"en-US", CAL_GREGORIAN, NULL, CAL_ITWODIGITYEARMAX | CAL_RETURN_NUMBER, NULL, 0, &n) == 2 && n == 2049);
    PRUEFE(!GetCalendarInfoEx(L"en-US", CAL_HEBREW, NULL, CAL_SMONTHNAME3, w, 80, NULL));
    PRUEFE(GetNumberFormatW(0x0409, 0, L"-1234567.891", NULL, w, 80) && !lstrcmpW(w, L"-1,234,567.89"));
    PRUEFE(GetNumberFormatW(0x0407, 0, L"1234.5", NULL, w, 80) && !lstrcmpW(w, L"1.234,50"));
    PRUEFE(GetCurrencyFormatW(0x0409, 0, L"1234.5", NULL, w, 80) && !lstrcmpW(w, L"$1,234.50"));
    PRUEFE(!IsDBCSLeadByte(0x81));
    PRUEFE(fminf(1.5f, -2.0f) == -2.0f && fmaxf(1.5f, -2.0f) == 1.5f);
    PRUEFE(isblank(' ') && isblank('\t') && !isblank('\n') && !isblank('a'));
}

static void pfade(void) {
    WCHAR p[MAX_PATH];
    lstrcpyW(p, L"C:\\a\\datei");
    PRUEFE(PathAddExtensionW(p, L".txt") && !lstrcmpW(p, L"C:\\a\\datei.txt"));
    PRUEFE(!PathAddExtensionW(p, L".bak") && !lstrcmpW(p, L"C:\\a\\datei.txt"));
    lstrcpyW(p, L"start");
    PRUEFE(PathAddExtensionW(p, NULL) && !lstrcmpW(p, L"start.exe"));
    lstrcpyW(p, L"\"C:\\mit leer\\a.exe\" -x 1");
    PathRemoveArgsW(p);
    PRUEFE(!lstrcmpW(p, L"\"C:\\mit leer\\a.exe\""));
    PathRemoveArgsW(p);
    PRUEFE(!lstrcmpW(p, L"\"C:\\mit leer\\a.exe\""));
    lstrcpyW(p, L"  C:\\a b  ");
    PathRemoveBlanksW(p);
    PRUEFE(!lstrcmpW(p, L"C:\\a b"));
    lstrcpyW(p, L"   ");
    PathRemoveBlanksW(p);
    PRUEFE(!p[0]);
}

int main(void) {
    nt();
    printf("ntdll=%s\n", fehler ? "FEHLER" : "ok");
    rechte();
    printf("rechte=%s\n", fehler ? "FEHLER" : "ok");
    formate();
    printf("formate=%s\n", fehler ? "FEHLER" : "ok");
    pfade();
    printf("pfade=%s\n", fehler ? "FEHLER" : "ok");
    return fehler;
}
