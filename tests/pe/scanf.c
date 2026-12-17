/* scanf-Familie: sscanf, fscanf, scanf (stdin); gebaut für msvcrt und UCRT. */
#include <stdio.h>
#include <string.h>

int main(void) {
    int a = 0, b = 0, n = 0;
    unsigned x = 0;
    double d = 0;
    float f = 0;
    char word[32] = "", key[32] = "";
    long long big = 0;

    int r = sscanf("  17 -0x10 ff 3.25 1e-2 hallo", "%d %i %x %lf %f %31s", &a, &b, &x, &d, &f, word);
    printf("r=%d a=%d b=%d x=%u d=%.2f f=%.3f w=%s\n", r, a, b, x, d, f, word);
    r = sscanf("name = Nocta OS;", "%31[^ =] = %31[^;]%n", key, word, &n);
    printf("r=%d key=%s val=%s n=%d\n", r, key, word, n);
    r = sscanf("9000000000", "%lld", &big);
    printf("r=%d big=%lld\n", r, big);
    printf("leer=%d fehl=%d\n", sscanf("", "%d", &a), sscanf("x1", "%d", &a));

    FILE *fp = fopen("zahlen.txt", "w");
    fputs("3\n10 20 30\n", fp);
    fclose(fp);
    fp = fopen("zahlen.txt", "r");
    int cnt, sum = 0, v;
    fscanf(fp, "%d", &cnt);
    for (int i = 0; i < cnt; i++) { fscanf(fp, "%d", &v); sum += v; }
    printf("datei summe=%d ende=%d\n", sum, fscanf(fp, "%d", &v));
    fclose(fp);
    remove("zahlen.txt");

    char line[64];
    int age;
    if (scanf("%63s %d", line, &age) == 2) printf("stdin %s %d\n", line, age);
    return 0;
}
