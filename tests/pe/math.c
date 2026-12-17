/* Mathematik und Zahlenumwandlung der C-Laufzeit; gebaut für msvcrt und für UCRT. */
#include <stdio.h>
#include <stdlib.h>
#include <math.h>
#include <errno.h>

static int fails;
static volatile double half = 0.5, zero = 0.0, minus = -1.0, big = 1e308;
#define NEAR(a, b) do { double _a = (a), _b = (b); if (fabs(_a - _b) > 1e-9 * (1 + fabs(_b))) { printf("FEHLER %s = %.12g, erwartet %.12g\n", #a, _a, _b); fails++; } } while (0)
#define EQ(a, b) do { long long _a = (a), _b = (b); if (_a != _b) { printf("FEHLER %s = %lld, erwartet %lld\n", #a, _a, _b); fails++; } } while (0)

int main(void) {
    NEAR(sin(half), 0.479425538604203);
    NEAR(cos(half), 0.877582561890373);
    NEAR(tan(half), 0.546302489843790);
    NEAR(asin(half), 0.523598775598299);
    NEAR(acos(half), 1.047197551196598);
    NEAR(atan2(half, 2), 0.244978663126864);
    NEAR(exp(half), 1.648721270700128);
    NEAR(log(half), -0.693147180559945);
    NEAR(log10(1000 * half), 2.698970004336019);
    NEAR(pow(half, 3), 0.125);
    NEAR(sqrt(2 * half), 1);
    NEAR(hypot(3, 4 * half * 2), 5);
    NEAR(cbrt(27 * half * 2), 3);
    NEAR(fmod(7.5, 2), 1.5);
    NEAR(floor(-half), -1);
    NEAR(ceil(half), 1);
    NEAR(round(2 * half + half), 2);
    NEAR(trunc(-1.7), -1);
    NEAR(sinf((float)half), 0.4794255495f);
    NEAR(powf(2.0f, 10.0f), 1024);
    int e;
    NEAR(frexp(48.0, &e), 0.75); EQ(e, 6);
    NEAR(ldexp(0.75, 6), 48);
    double ip;
    NEAR(modf(-3.25, &ip), -0.25); NEAR(ip, -3);
    EQ(lround(2.5), 3);
    EQ(abs(-3), 3); EQ(labs(-4), 4); EQ(llabs(-5LL), 5);
    EQ(atoi("  -17abc"), -17);
    EQ(strtol("0x1F", NULL, 16), 31);
    EQ(strtol("0x1F", NULL, 0), 31);
    char *end;
    NEAR(strtod("2.5e3x", &end), 2500); EQ(*end, 'x');
    NEAR(atof("-0.125"), -0.125);
    EQ(_strtoi64("-9000000000", NULL, 10), -9000000000LL);

    errno = 0; sqrt(minus); EQ(errno, EDOM);
    errno = 0; log(zero); EQ(errno, ERANGE);
    errno = 0; exp(big); EQ(errno, ERANGE);
    errno = 0; strtol("99999999999", NULL, 10); EQ(errno, ERANGE);
    EQ(strtol("99999999999", NULL, 10), 2147483647);

    printf(fails ? "fehler=%d\n" : "mathe=ok\n", fails);
    return fails != 0;
}
