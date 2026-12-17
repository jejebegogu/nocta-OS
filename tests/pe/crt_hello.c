/* Normales C-Programm mit mingw-CRT (printf, malloc, argv, Exit-Code). */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
int main(int argc, char **argv) {
    printf("argc=%d\n", argc);
    for (int i = 0; i < argc; i++) printf("argv[%d]=%s\n", i, argv[i]);
    char *buf = malloc(64);
    strcpy(buf, "malloc funktioniert");
    puts(buf);
    free(buf);
    return 42;
}
