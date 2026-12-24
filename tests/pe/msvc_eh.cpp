// C++-Ausnahmen nach MSVC-ABI (__CxxFrameHandler3/_CxxThrowException), ohne CRT.
// Build: clang --target=x86_64-pc-windows-msvc + lld-link gegen Importbibliotheken aus .def-Dateien
// (siehe crates/nocta-pe/tests/exe.rs). Ein echtes MSVC ist dafür nicht nötig.
extern "C" {
__declspec(dllimport) void* __stdcall GetStdHandle(unsigned long);
__declspec(dllimport) int __stdcall WriteFile(void*, const void*, unsigned long, unsigned long*, void*);
__declspec(dllimport) void __stdcall ExitProcess(unsigned);
}
// type_info-vtable: wird nur für TypeDescriptors referenziert; Abgleich geht über die Namen
extern "C" const void* const typeinfo_vtbl[2] __asm__("??_7type_info@@6B@") = {0, 0};

static void out(const char* s) { unsigned long n = 0, w; while (s[n]) n++; WriteFile(GetStdHandle((unsigned long)-11), s, n, &w, 0); }
static void num(int v) { char b[16]; int i = 15; b[i] = 0; bool neg = v < 0; unsigned u = neg ? -v : v; do { b[--i] = '0' + u % 10; u /= 10; } while (u); if (neg) b[--i] = '-'; out(b + i); }

struct Base { int code; virtual ~Base() {} };
struct Derived : Base { int extra; };
struct Guard { const char* n; ~Guard() { out("~Guard "); out(n); out("\n"); } };
struct Copyable { int v; Copyable(int x) : v(x) {} Copyable(const Copyable& o) : v(o.v + 1000) { out("copy\n"); } ~Copyable() { out("~Copyable\n"); } };

__declspec(noinline) static void deep(int n) {
  Guard g{n == 0 ? "tief0" : "tief"};
  if (n == 0) { Derived d; d.code = 7; d.extra = 9; throw d; }
  deep(n - 1);
}

extern "C" void start() {
  try { throw 42; } catch (int v) { out("int "); num(v); out("\n"); }
  try { deep(2); } catch (Base& b) { out("Base& code="); num(b.code); out("\n"); }
  try { throw Copyable(5); } catch (Copyable c) { out("Copyable v="); num(c.v); out("\n"); }
  try { throw 3.5; } catch (int) { out("FALSCH\n"); } catch (...) { out("catch(...)\n"); }
  try {
    try { throw 11; } catch (int v) { out("innen "); num(v); out("\n"); throw; }
  } catch (int v) { out("aussen "); num(v); out("\n"); }
  int n = 0;
  for (int i = 0; i < 200; i++) { try { throw i; } catch (int v) { n += v == i; } }
  out("schleife "); num(n); out("\n");
  // try innerhalb eines catch-Blocks: eigener Rahmen, neue Ausnahme und Weiterwerfen der alten
  try {
    try { throw 21; } catch (int a) {
      Guard g{"im catch"};
      try { throw Copyable(a); } catch (Copyable& c) { out("verschachtelt "); num(c.v + a); out("\n"); }
      try { deep(0); } catch (Base&) { out("aus Funktion\n"); }
      out("weiter "); num(a); out("\n");
      throw;
    }
  } catch (int v) { out("wieder "); num(v); out("\n"); }
  try {
    try { throw 1; } catch (int) { throw 2.5; }
  } catch (double d) { out("ersetzt "); num((int)(d * 2)); out("\n"); }
  ExitProcess(0);
}
extern "C" int _fltused = 0;
void operator delete(void*) noexcept {}
#ifdef _M_IX86
void operator delete(void*, unsigned int) noexcept {}
#else
void operator delete(void*, unsigned long long) noexcept {}
#endif
