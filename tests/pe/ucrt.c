/* UCRT-Programm (mingw-w64 gegen ucrtbase/api-ms-win-crt-*, wie MSVC-Programme). */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

static void bye1(void) { puts("atexit1"); }
static void bye2(void) { puts("atexit2"); }

int main(int argc, char **argv) {
    char buf[16];
    atexit(bye1);
    atexit(bye2);
    printf("argc=%d arg1=%s\n", argc, argc > 1 ? argv[1] : "-");
    printf("exp=%e g=%g\n", 1234.5, 0.0001234);
    int n = snprintf(buf, sizeof buf, "%s", "abcdefghijklmnopqrstuvwxyz");
    printf("snprintf=%d [%s]\n", n, buf);
    printf("laenge=%d\n", snprintf(NULL, 0, "%d-%d", 123, 45678));
    wprintf(L"wide=%ls %d\n", L"Grüße", 7);
    FILE *f = fopen("ucrt.txt", "w");
    fprintf(f, "zeile\n");
    fclose(f);
    f = fopen("ucrt.txt", "rb");
    char raw[16] = {0};
    fread(raw, 1, sizeof raw - 1, f);
    fclose(f);
    remove("ucrt.txt");
    printf("textmodus=%d\n", strcmp(raw, "zeile\r\n") == 0);
    fflush(stdout);
    return 4;
}
