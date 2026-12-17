/* Start wie ein MSVC-Programm (mainCRTStartup), ohne mingw-Startcode: nur UCRT-Importe.
 * Reihenfolge nach der öffentlich beschriebenen MSVC-Startsequenz: Apptyp, argv/Umgebung
 * konfigurieren, C-Initialisierer (_initterm_e) und C++-Initialisierer (_initterm), main, exit. */
typedef int (*init_e_fn)(void);
typedef void (*init_fn)(void);
typedef struct { void **first, **last, **end; } onexit_table;

__declspec(dllimport) void _set_app_type(int);
__declspec(dllimport) int _configure_narrow_argv(int);
__declspec(dllimport) int _initialize_narrow_environment(void);
__declspec(dllimport) int _initterm_e(init_e_fn *, init_e_fn *);
__declspec(dllimport) void _initterm(init_fn *, init_fn *);
__declspec(dllimport) int *__p___argc(void);
__declspec(dllimport) char ***__p___argv(void);
__declspec(dllimport) char **_get_initial_narrow_environment(void);
__declspec(dllimport) int _initialize_onexit_table(onexit_table *);
__declspec(dllimport) int _register_onexit_function(onexit_table *, void *);
__declspec(dllimport) int _execute_onexit_table(onexit_table *);
__declspec(dllimport) int _crt_atexit(void *);
__declspec(dllimport) void exit(int);
__declspec(dllimport) int puts(const char *);
__declspec(dllimport) unsigned long long strlen(const char *);

static int step;
static int init_c(void) { step = step * 10 + 1; return 0; }
static void init_cpp(void) { step = step * 10 + 2; }
static init_e_fn c_inits[] = {0, init_c, 0};
static init_fn cpp_inits[] = {init_cpp, 0};

static onexit_table table;
static void on1(void) { puts("onexit1"); }
static void on2(void) { puts("onexit2"); }
static void at(void) { puts("crt_atexit"); }

static int main_(int argc, char **argv, char **envp) {
    static char msg[] = "schritte=00 argc=0 env=0";
    msg[9] = '0' + step / 10;
    msg[10] = '0' + step % 10;
    msg[17] = '0' + argc;
    msg[23] = (envp && envp[0] && strlen(envp[0]) > 0) ? '1' : '0';
    puts(msg);
    puts(argv[argc - 1]);
    _initialize_onexit_table(&table);
    _register_onexit_function(&table, (void *)on1);
    _register_onexit_function(&table, (void *)on2);
    _execute_onexit_table(&table); /* rückwärts: onexit2, onexit1 */
    _crt_atexit((void *)at);
    return 9;
}

void mainCRTStartup(void) {
    _set_app_type(1);
    _configure_narrow_argv(2);
    _initialize_narrow_environment();
    if (_initterm_e(c_inits, c_inits + 3) != 0) exit(255);
    _initterm(cpp_inits, cpp_inits + 2);
    int r = main_(*__p___argc(), *__p___argv(), _get_initial_narrow_environment());
    exit(r);
}
