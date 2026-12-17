// C++-Ausnahmen mit mingw g++ (libgcc-SEH: RaiseException, RtlUnwindEx, verschachtelte Abwicklung).
#include <cstdio>
#include <stdexcept>
#include <string>
#include <vector>
struct Guard { const char *n; ~Guard() { std::printf("destruktor %s\n", n); } };
static int depth(int n) {
  Guard g{"tief"};
  if (n == 0) throw std::runtime_error("kaputt in der tiefe");
  return depth(n - 1) + 1;
}
int main() {
  try { depth(3); } catch (const std::exception &e) { std::printf("gefangen: %s\n", e.what()); }
  try { throw 42; } catch (int v) { std::printf("int %d\n", v); }
  try {
    try { throw std::string("innen"); }
    catch (std::string &s) { std::printf("rethrow %s\n", s.c_str()); throw; }
  } catch (const std::string &s) { std::printf("aussen %s\n", s.c_str()); }
  int n = 0;
  for (int i = 0; i < 500; i++) { try { std::vector<int> v; v.at(5); } catch (const std::out_of_range &) { n++; } }
  std::printf("schleife %d\n", n);
  return 0;
}
