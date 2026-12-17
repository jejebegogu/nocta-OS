/* Unbehandelte Ausnahme: Meldung + Exitcode, bzw. SetUnhandledExceptionFilter. */
#include <windows.h>
#include <stdio.h>
static LONG WINAPI top(PEXCEPTION_POINTERS ep){ printf("top-filter %08X\n",(unsigned)ep->ExceptionRecord->ExceptionCode); fflush(stdout); return EXCEPTION_EXECUTE_HANDLER; }
int main(int argc,char**argv){
  if(argc>1) SetUnhandledExceptionFilter(top);
  printf("vor absturz\n"); fflush(stdout);
  *(volatile int*)8 = 1;
  return 0;
}
