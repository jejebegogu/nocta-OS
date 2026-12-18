/* Statischer Teil der MSVC-x86-Laufzeit für __try mit /GS: _except_handler4 liegt in der EXE und
 * ruft _except_handler4_common aus msvcrt/vcruntime140. Für den Test von nocta-pe nachgebildet. */
unsigned int __security_cookie = 0xBB40E64E;

void __fastcall __security_check_cookie(unsigned int c) {
    (void)c;
}

__declspec(dllimport) int __cdecl _except_handler4_common(unsigned int *, void(__fastcall *)(unsigned int), void *, void *, void *,
                                                          void *);

int __cdecl _except_handler4(void *rec, void *frame, void *ctx, void *disp) {
    return _except_handler4_common(&__security_cookie, __security_check_cookie, rec, frame, ctx, disp);
}
