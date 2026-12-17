# COMPATIBILITY – Softwarekompatibilität

Nur **real getestete** Programme stehen hier. „Läuft“ heißt: automatisierter Test oder
dokumentierter manueller Test mit Datum.

## Linux-Anwendungen
Debian-Basis (D-002): alle Debian-Pakete über APT/DPKG. Wayland-Apps nativ, X11-Apps über
Xwayland (sobald der Compositor M1 erreicht). Noch kein bootfähiges Nocta-Image – Stand siehe PROGRESS.md.

## Windows-Anwendungen (`nocta-pe`, ohne Wine)

### Unterstützte Formate
| Format | Status |
|---|---|
| PE32+ (x86-64) EXE | ✅ Konsolenprogramme mit kernel32/msvcrt |
| PE32 (32 Bit) | ❌ nicht unterstützt (bewusst später; braucht 32-Bit-Umgebung) |
| DLLs aus dem Programmordner | ❌ geplant (W3) |
| .NET-Programme | ❌ erfordert eigene CLR oder .NET-Runtime – Forschungsfrage |
| GUI (user32/gdi32) | ❌ geplant (W6) |
| MSVC-gebaute Programme (ucrtbase/vcruntime140) | 🟡 UCRT-Start und Konsolen-I/O laufen (geprüft mit UCRT-Programmen aus mingw-w64 und einem MSVC-artigen Startcode); echte MSVC-Binärdateien noch nicht getestet, C++-Ausnahmen fehlen (W5) |

### Getestete Programme
| Programm | Herkunft | Ergebnis | Test | Datum |
|---|---|---|---|---|
| `tests/pe/hello.c` | mingw-w64, nur kernel32 | ✅ | `cargo test -p nocta-pe` | 2026-12-17 |
| `tests/pe/crt_hello.c` | mingw-w64 + msvcrt (argv, malloc, Exitcode) | ✅ | dito | 2026-12-17 |
| `tests/pe/features.c` | printf, snprintf, TLS, CriticalSection, Virtual*, UTF-8/16, Heap, atexit | ✅ an Wunschadresse **und** reloziert | dito | 2026-12-17 |
| `tests/pe/files.c` | Dateien, Verzeichnisse, Suche, Laufwerk C:, Groß-/Kleinschreibung, Umgebung, Modulpfad | ✅ | dito | 2026-12-17 |
| `tests/pe/stdio.c` | fopen/fprintf/fgets/fread/fseek/ftell, Textmodus (CRLF), Anhängen, r+, rename/remove, Puffer bei Programmende | ✅ | dito | 2026-12-17 |
| `tests/pe/threads.c` | 4 Threads + CriticalSection, TLS je Thread, ExitThread, CREATE_SUSPENDED, Events, Semaphore, benannter/verlassener Mutex, SRW + Bedingungsvariable, `_beginthreadex` | ✅ (20 Läufe ohne Fehler) | dito | 2026-12-17 |
| `tests/pe/proc.c` | CreateProcess (Befehlszeile mit Anführungszeichen, Umgebungsblock, Arbeitsverzeichnis), Pipe-Umleitung, Exitcode, TerminateProcess, Fehlerfälle | ✅ | dito | 2026-12-17 |
| `tests/pe/ucrt.c` | mingw-w64 gegen UCRT (api-ms-win-crt-*): argv, printf mit C99-Exponent, snprintf-Kürzung, wprintf, fopen-Textmodus, atexit | ✅ | dito | 2026-12-17 |
| `tests/pe/msvc_start.c` | MSVC-Startsequenz ohne mingw-Code: _configure_narrow_argv, _initterm_e/_initterm, onexit-Tabellen, _crt_atexit, exit | ✅ | dito | 2026-12-17 |
| `tests/pe/math.c` | Trigonometrie, exp/log/pow, Runden, frexp/ldexp/modf, strtol/strtod/atoi, errno EDOM/ERANGE – für msvcrt **und** UCRT gebaut | ✅ | dito | 2026-12-17 |
| `tests/pe/scanf.c` | sscanf (%d %i %x %lf %f %s %[ ] %n %lld), fscanf bis Dateiende, scanf von stdin (Pipe) – msvcrt **und** UCRT | ✅ | dito | 2026-12-17 |
| `tests/pe/seh.c` (clang, `-fasync-exceptions`) | `__try/__except/__finally`: Zugriffsverletzung mit Parametern, verschachtelte Filter, `__finally` beim Abwickeln (`AbnormalTermination`), RaiseException mit Parametern, Division durch 0, Vektor-Handler, EXCEPTION_CONTINUE_EXECUTION, Ausnahme in zweitem Thread, 1000 Ausnahmen in Folge | ✅ | dito | 2026-12-17 |
| `tests/pe/cxx_exceptions.cpp` | mingw g++ (libstdc++, winpthreads, statisch): throw/catch über 4 Frames mit Destruktoren, `throw 42`, rethrow, `std::out_of_range` 500× | ✅ | dito | 2026-12-17 |
| `tests/pe/msvc_eh.cpp` | C++ im **MSVC-ABI** (clang `x86_64-pc-windows-msvc`, lld-link, ohne CRT): throw/catch über Frames mit Destruktoren, Basisklassen-Referenz, catch per Wert mit Kopierkonstruktor, catch(...), `throw;` 200 Ausnahmen in Folge | ✅ | dito | 2026-12-17 |
| `tests/pe/unhandled.c` | unbehandelte Zugriffsverletzung: Meldung + Exitcode; `SetUnhandledExceptionFilter` | ✅ | dito | 2026-12-17 |
| `tests/pe/missing_import.c` | ruft `Beep` (fehlt) | ✅ klarer Abbruch mit Exitcode 127 | dito | 2026-12-17 |

### Implementierte API (Stand 2026-12-17)
- **kernel32 (47):** ExitProcess, GetCurrentProcess(Id), GetCurrentThread(Id), GetCommandLineA/W,
  GetModuleHandleA/W (nur NULL), Get/SetLastError, GetStdHandle, WriteFile, ReadFile, CloseHandle,
  VirtualQuery/Protect/Alloc/Free, GetProcessHeap, HeapAlloc/Free/ReAlloc/Size,
  Initialize/Enter/TryEnter/Leave/DeleteCriticalSection(+Ex, +AndSpinCount), Sleep,
  TlsAlloc/Free/GetValue/SetValue, SetUnhandledExceptionFilter (gespeichert, siehe KI-PE-001),
  GetACP, GetOEMCP, IsDBCSLeadByteEx, MultiByteToWideChar, WideCharToMultiByte,
  QueryPerformanceCounter/Frequency, GetTickCount(64), GetSystemTimeAsFileTime.
- **kernel32, Dateisystem (34, W4 Teil 1):** CreateFileA/W (alle 5 Dispositionen, CONIN$/CONOUT$/NUL,
  FILE_FLAG_DELETE_ON_CLOSE; Overlapped-I/O wird abgelehnt), GetFileSize(Ex), GetFileType,
  SetFilePointer(Ex), SetEndOfFile, FlushFileBuffers, DeleteFileA/W, Create/RemoveDirectoryA/W,
  MoveFileA/W, GetFileAttributesA/W, Get/SetCurrentDirectoryA/W, Get/SetEnvironmentVariableA/W,
  GetModuleFileNameA/W, FindFirstFileA/W, FindNextFileA/W, FindClose.
  Pfade: `C:` → `$NOCTA_PE_DRIVE_C` bzw. `~/.local/share/nocta/c`, `Z:` → `/`, andere Laufwerke über
  `NOCTA_PE_DRIVE_<X>`; Namen werden wie unter Windows ohne Groß-/Kleinschreibung aufgelöst (D-016).
- **msvcrt (≈57):** Startcode (`__getmainargs`, `_initterm`, `__iob_func`, …), atexit/_onexit/exit,
  malloc-Familie, mem*/str*, printf-Familie (eigener Formatierer, msvcrt-Semantik), fwrite/fputc/
  fputs/puts, errno, localeconv, signal (gespeichert).
- **kernel32, Threads und Synchronisation (32, W4 Teil 2):** CreateThread (auch CREATE_SUSPENDED),
  ExitThread, GetExitCodeThread, ResumeThread, GetThreadId, SwitchToThread,
  WaitForSingleObject(Ex), WaitForMultipleObjects(Ex) (eins/alle, Zeitlimit, WAIT_ABANDONED),
  CreateEventA/W, SetEvent, ResetEvent, CreateMutexA/W, ReleaseMutex, CreateSemaphoreA/W,
  ReleaseSemaphore, SRW-Sperren (Initialize/Acquire/TryAcquire/Release, exklusiv und geteilt),
  Bedingungsvariablen (Initialize, Wake, WakeAll, SleepConditionVariableCS/SRW). msvcrt:
  `_beginthreadex`, `_endthreadex`. Grenzen: KI-PE-006.
- **kernel32, Prozesse (6, W4 Teil 3):** CreateProcessA/W (Suche: Pfad, Programmverzeichnis,
  aktuelles Verzeichnis, `.exe` ergänzt; Umgebungsblock ANSI/Unicode; Arbeitsverzeichnis;
  STARTF_USESTDHANDLES), GetExitCodeProcess, TerminateProcess, GetProcessId, CreatePipe. Das Kind
  ist ein eigener Linux-Prozess mit `nocta-run` und erhält die Befehlszeile byte-genau
  (`GetCommandLine`); argv wird nach den Regeln der C-Laufzeit zerlegt. Nicht-PE-Ziele →
  ERROR_BAD_EXE_FORMAT; CREATE_SUSPENDED → ERROR_NOT_SUPPORTED. ReadFile auf einer Pipe ohne
  Schreiber meldet wie Windows ERROR_BROKEN_PIPE.
- **UCRT (`ucrtbase`, alle `api-ms-win-crt-*-l1-1-0`, W3):** alle msvcrt-Funktionen oben plus
  Start (_configure_narrow/wide_argv, _initialize_narrow/wide_environment,
  _get_initial_narrow/wide_environment, __p___argc/argv/wargv, __p__environ/wenviron,
  __p__commode/fmode, _set_fmode, _set_app_type, _set_new_mode, _query_new_mode,
  _configthreadlocale, _initterm_e), Ende (_crt_atexit, _crt_at_quick_exit, quick_exit,
  _register_thread_local_exe_atexit_callback, exit, _cexit, _c_exit, onexit-Tabellen), Fehler
  (_set/_get_invalid_parameter_handler, _invalid_parameter_noinfo(_noreturn), terminate,
  _seh_filter_exe), _fpreset, Zeitzone (_tzset, __daylight, __timezone, __tzname), stdio
  (__acrt_iob_func, __stdio_common_vfprintf/vfwprintf/vsprintf/vsprintf_s mit Optionsbits).
- **Mathematik/Umwandlung (msvcrt und UCRT, 90):** sin/cos/tan, asin/acos/atan/atan2, sinh/cosh/tanh
  (+ Areafunktionen), exp/exp2/expm1, log/log10/log2/log1p, pow, sqrt, cbrt, hypot, fmod,
  floor/ceil/round/trunc/rint/nearbyint, lround/llround/lrint/llrint, frexp/ldexp/modf, copysign,
  fmin/fmax, _finite/_isnan, jeweils mit `f`-Varianten; abs/labs/llabs/_abs64; atoi/atol/atoll/
  _atoi64/atof, strtol/strtoul/strtoll/strtoull/_strtoi64/_strtoui64/strtod/strtof. errno wie CRT
  (EDOM/ERANGE), `long` = 32 Bit.
- **scanf-Familie:** sscanf/fscanf/scanf, vsscanf/vfscanf/vscanf (msvcrt), `__stdio_common_vsscanf`/
  `vfscanf` (UCRT); eigener Scanner mit Breite, `*`, Längen hh/h/l/ll/L/I64/z, `%[...]`, `%n`.
- **Zeichenklassen:** isspace/isdigit/isxdigit/isalpha/isalnum/isupper/islower/ispunct/iscntrl/
  isgraph/isprint, toupper/tolower ("C"-Locale), iswspace/iswdigit/iswalpha, towupper/towlower.
- **vcruntime140:** memcpy/memmove/memset/memcmp, strchr/strrchr/strstr, __C_specific_handler,
  __current_exception(_context), __std_type_info_destroy_list, __vcrt_initialize.
- **kernel32 für den MSVC-Start:** IsProcessorFeaturePresent (echte CPU-Abfrage),
  IsDebuggerPresent, InitializeSListHead.
- **msvcrt, Dateiströme (24):** fopen, _wfopen, fclose, fread, fgetc/getc, getchar, fgets, ungetc,
  fseek, _fseeki64, ftell, _ftelli64, rewind, feof, ferror, clearerr, fflush (auch NULL), setvbuf,
  _fileno/fileno, remove/_unlink, rename (überschreibt wie msvcrt nie). Datei-Ströme sind gepuffert
  und im Textmodus (Standard, `_fmode`) wird wie unter Windows `\n` ↔ `\r\n` übersetzt; die
  Standardströme bleiben binär, weil sie auf einem Linux-Terminal landen. Puffer werden bei
  `exit`/`ExitProcess` geleert.

- **Ausnahmen (SEH, W5):** RaiseException, RtlCaptureContext, RtlRestoreContext, RtlUnwind,
  RtlUnwindEx, RtlLookupFunctionEntry, RtlVirtualUnwind, RtlPcToFileHeader,
  Add/RemoveVectoredExceptionHandler, UnhandledExceptionFilter (kernel32 und ntdll), echter
  `__C_specific_handler` (msvcrt, vcruntime140, ntdll). Hardware-Ausnahmen aus Signalen:
  SIGSEGV/SIGBUS → 0xC0000005 (mit Lesen/Schreiben/Ausführen und Adresse), SIGFPE → 0xC0000094/95,
  0xC000008E/90, SIGILL → 0xC000001D. Abwickeln über `.pdata`/UNWIND_INFO (Prolog, Epilog,
  verkettete Einträge, Maschinenrahmen).
- **C++-Ausnahmen (MSVC-ABI, vcruntime140 und msvcrt):** `_CxxThrowException` (auch `throw;`),
  `__CxxFrameHandler3` (try-Blöcke, catch nach Typname mit const/Referenz/Basisklassen-Anpassung inkl.
  virtueller Basen, Kopierkonstruktor, Destruktor-Funclets, UnwindHelp-Zustand), `__std_terminate`.
- **Laufzeithilfen für mingw/libstdc++:** getenv, _putenv, memchr, _strdup, _itoa/_ltoa/_ultoa/
  _i64toa/_ui64toa, _read, _setjmp/longjmp (msvcrt); LoadLibraryA/W/ExA/ExW und GetModuleHandle für
  eingebaute DLLs (Pseudo-Handles), GetProcAddress, FreeLibrary, DuplicateHandle (eigener Prozess),
  Get/SetThreadPriority, GetProcessAffinityMask, OutputDebugStringA/W (kernel32).

### Fehlende Funktionen melden
`nocta-run` bricht beim Aufruf einer fehlenden Funktion mit `DLL!Name` ab. Diese hier eintragen:

| Funktion | Benötigt von | Priorität |
|---|---|---|
| kernel32!Beep | Testprogramm (absichtlich) | niedrig |

## WinGet
Recherche abgeschlossen (D-008): Manifeste aus `microsoft/winget-pkgs` sind nutzbar, sobald
`nocta-pe` Installer ausführen kann. Noch keine Integration.
