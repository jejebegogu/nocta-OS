/* C-Laufzeit-Dateiströme (msvcrt): fopen-Familie, Textmodus, Pufferung, Positionieren. */
#include <stdio.h>
#include <string.h>
#include <errno.h>

#define CHECK(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s (errno=%d)\n", __LINE__, #c, errno); return 1; } } while (0)

int main(void) {
    char line[128];

    /* Textmodus: \n wird als \r\n geschrieben */
    FILE *f = fopen("notiz.txt", "w");
    CHECK(f != NULL);
    for (int i = 1; i <= 300; i++)
        CHECK(fprintf(f, "Zeile %d\n", i) > 0);
    CHECK(fputs("Ende", f) >= 0);
    CHECK(fclose(f) == 0);

    /* Binär nachgezählt */
    f = fopen("NOTIZ.TXT", "rb"); /* andere Schreibweise */
    CHECK(f != NULL);
    CHECK(fseek(f, 0, SEEK_END) == 0);
    long bin = ftell(f);
    printf("binaer=%ld\n", bin);
    rewind(f);
    char raw[9];
    CHECK(fread(raw, 1, 8, f) == 8);
    printf("crlf=%d\n", raw[7] == '\r');
    fclose(f);

    /* Textmodus liest \n zurück, fgets, ftell, fseek zurück */
    f = fopen("notiz.txt", "r");
    CHECK(f != NULL);
    int n = 0;
    long pos2 = -1;
    while (fgets(line, sizeof line, f)) {
        n++;
        if (n == 1) pos2 = ftell(f);
        if (n == 300) printf("z300=%s", line);
    }
    printf("zeilen=%d letzte=%s\n", n, line);
    printf("feof=%d ferror=%d\n", feof(f) != 0, ferror(f) != 0);
    printf("pos2=%ld\n", pos2);
    CHECK(fseek(f, pos2, SEEK_SET) == 0);
    CHECK(fgets(line, sizeof line, f) != NULL);
    printf("nach_seek=%s", line);
    int c = fgetc(f);
    CHECK(ungetc(c, f) == c && fgetc(f) == c);
    fclose(f);

    /* Anhängen, r+ überschreiben */
    f = fopen("notiz.txt", "ab");
    CHECK(f && fwrite("!", 1, 1, f) == 1 && fclose(f) == 0);
    f = fopen("notiz.txt", "r+b");
    CHECK(f != NULL);
    CHECK(fwrite("ZEILE", 1, 5, f) == 5);
    CHECK(fseek(f, -5, SEEK_END) == 0);
    CHECK(fread(line, 1, 5, f) == 5);
    line[5] = 0;
    printf("ende=%s\n", line);
    rewind(f);
    CHECK(fread(line, 1, 7, f) == 7);
    line[7] = 0;
    printf("anfang=%s\n", line);
    fclose(f);

    /* Fehler, rename, remove */
    CHECK(fopen("gibtsnicht.txt", "r") == NULL);
    printf("errno_fehlt=%d\n", errno);
    CHECK(fopen("notiz.txt", "q") == NULL && errno == EINVAL);
    CHECK(rename("notiz.txt", "Notiz2.txt") == 0);
    CHECK(remove("notiz2.txt") == 0);
    CHECK(fopen("Notiz2.txt", "r") == NULL);

    /* Puffer nicht geleert: muss beim Programmende geschrieben werden */
    f = fopen("rest.txt", "wb");
    CHECK(f != NULL);
    fputs("ungeleert", f);
    printf("fertig\n");
    return 0;
}
