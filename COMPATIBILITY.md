# COMPATIBILITY – Softwarekompatibilität

Nur **real getestete** Programme stehen hier. „Läuft“ heißt: automatisierter Test oder
dokumentierter manueller Test mit Datum.

## Linux-Anwendungen
Debian-Basis (D-002): alle Debian-Pakete über APT/DPKG. Wayland-Apps nativ, X11-Apps über
Xwayland (D-040, Lücken in KI-X11-001). Noch kein bootfähiges Nocta-Image – Stand siehe PROGRESS.md.

## Windows-Anwendungen (`nocta-pe`, ohne Wine)

**Ausdrücklich kein Ziel:** Anti-Cheat auf Kernel-Ebene (Treiber, die im Windows-Kernel laufen,
z. B. für Online-Spiele). Entscheidung des Projektinhabers vom 2026-12-17. Programme, die so einen
Treiber voraussetzen, gelten als nicht unterstützt.

### Unterstützte Formate
| Format | Status |
|---|---|
| PE32+ (x86-64) EXE | ✅ Konsolenprogramme mit kernel32/msvcrt |
| PE32 (32 Bit) | 🟡 Konsolenprogramme (W9 Stufe 1, D-030): laufen im CPU-Kompatibilitätsmodus desselben 64-Bit-Prozesses (Codesegment 0x23, TEB32 über FS/LDT, Speicher unter 2 GiB, Übergangs-Stubs je Funktion, Argumentlayout aus den Rust-Signaturen erzeugt). C-Laufzeit (msvcrt und UCRT), Dateien, Umgebung, CRITICAL_SECTION, GetProcAddress, atexit geprüft (`wow32_console_program`). Fenster, Dialoge aus Ressourcen, Menüs, Standardsteuerelemente, Bildlaufleisten und C++-Ausnahmen (DWARF) laufen: die ganze Testsuite läuft in der CI zusätzlich als 32-Bit-EXEs (`NOCTA_PE_TEST_ARCH=i686`, alle 31 Tests), darunter **echte x86-NSIS-Installer** (still, grafisch mit Installationsseite und Detail-Liste, Komponentenseite mit Baumansicht) samt Deinstallation und Startmenü-Verknüpfung über COM (IShellLink mit 32-Bit-Methodentabellen). Threads laufen (`threads_and_sync`). Strukturen mit Zeigern werden an der Grenze umgesetzt (MSG, WNDCLASS(EX), PAINTSTRUCT, CREATESTRUCT, NMHDR/NMTREEVIEW/NMLISTVIEW, STARTUPINFO, PROCESS_INFORMATION, MEMORY_BASIC_INFORMATION, SHFILEINFO, SHFILEOPSTRUCT, SHELLEXECUTEINFO). Dazu LVITEM/LVCOLUMN/TVITEM/TVINSERTSTRUCT/TVHITTESTINFO vom Programm an Listen- und Baumansicht. Strukturierte Ausnahmen nach x86-Art (Kette ab FS:[0], Hardwarefehler → EXCEPTION_RECORD/CONTEXT (x86) auf dem Programmstapel, Fortsetzen mit geändertem Kontext, RaiseException, RtlUnwind, Vektor-Handler, Top-Level-Filter; Test `wow32_structured_exceptions`). MSVC-`__try` über `_except_handler3` und `_except_handler4_common` (/GS-Art, ScopeTable mit Cookie verknüpft; dazu `_local_unwind2/4`, `_global_unwind2`; `msvc_structured_exceptions` als 32-Bit-EXE in beiden Formen) und C++-Ausnahmen nach MSVC-x86-ABI (`__CxxFrameHandler3` mit FuncInfo in eax, `_CxxThrowException`, Kopierkonstruktor, Basisklassen, `throw;`; `msvc_cxx_exceptions` als 32-Bit-EXE). Gleitkomma-/SSE-Zustand im CONTEXT bei Hardwareausnahmen (FloatSave, ExtendedRegisters; Änderungen gelten beim Fortsetzen). Noch offen: Gleitkommazustand bei RaiseException, Prüfung des /GS-Cookies, /EHa (KI-PE-014) |
| DLLs aus dem Programmordner | ❌ geplant (W3) |
| .NET-Programme | ❌ erfordert eigene CLR oder .NET-Runtime – Forschungsfrage |
| GUI (user32/gdi32) | 🟡 eigene Fenster als Wayland-Fenster im Nocta-Compositor: Fensterklassen, Nachrichtenschleife, Maus, Tastatur, Zeitgeber, Zeichnen mit GDI (Flächen, Linien, Ellipsen, Text, Bitmaps). Eingebaute Steuerelemente BUTTON/EDIT/STATIC und MessageBox laufen; noch keine Listen, Menüs, Dialogressourcen (KI-PE-009) |
| MSVC-gebaute Programme (ucrtbase/vcruntime140) | 🟡 UCRT-Start und Konsolen-I/O laufen (geprüft mit UCRT-Programmen aus mingw-w64 und einem MSVC-artigen Startcode); echte MSVC-Binärdateien noch nicht getestet, C++-Ausnahmen fehlen (W5) |

### Getestete Programme
| Programm | Herkunft | Ergebnis | Test | Datum |
|---|---|---|---|---|
| `tests/pe/hello.c` | mingw-w64, nur kernel32 | ✅ | `cargo test -p nocta-pe` | 2026-12-17 |
| `tests/pe/crt_hello.c` | mingw-w64 + msvcrt (argv, malloc, Exitcode) | ✅ | dito | 2026-12-17 |
| `tests/pe/wow32.c` | i686-mingw-w64, **32 Bit** (argv, printf/scanf-Familie, malloc < 2 GiB, strtol/strtod, getenv, Dateien, CRITICAL_SECTION, GetProcAddress, atexit) | ✅ | `wow32_console_program` | 2026-12-18 |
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
| `tests/pe/msvc_eh.cpp` | C++ im **MSVC-ABI** (clang `x86_64-pc-windows-msvc`, lld-link, ohne CRT): throw/catch über Frames mit Destruktoren, Basisklassen-Referenz, catch per Wert mit Kopierkonstruktor, catch(...), `throw;` 200 Ausnahmen in Folge | ✅ (seit 2026-12-18 auch als 32-Bit-EXE, `i686-pc-windows-msvc`) | dito | 2026-12-17 |
| `tests/pe/seh_msvc.c` (clang `*-pc-windows-msvc`, lld-link, ohne CRT) | MSVC-`__try`: Zugriffsverletzung mit innerem `__finally`, Filter nach Ausnahmecode (innerer lehnt ab, äußerer fängt), `__leave` mit `__finally`; 64 Bit über `__C_specific_handler`, 32 Bit über `_except_handler3` und (Personality im LLVM-IR getauscht, `tests/pe/eh4_stub.c`) über `_except_handler4_common` | ✅ (64 und 32 Bit) | dito | 2026-12-18 |
| `tests/pe/unhandled.c` | unbehandelte Zugriffsverletzung: Meldung + Exitcode; `SetUnhandledExceptionFilter` | ✅ | dito | 2026-12-17 |
| `tests/pe/gui.c` (mingw, `-mwindows`) | Win32-Fensterprogramm im headless Nocta-Compositor: RegisterClassW/CreateWindowExW, Titel und app_id, Größe aus Fensterrahmen, WM_PAINT mit FillRect/Rectangle/TextOutW (Pixel im Bildschirmfoto geprüft), Linksklick mit Client-Koordinaten, InvalidateRect → Neuzeichnen, Taste → WM_CHAR über TranslateMessage, Schließen durch den Compositor → WM_CLOSE → WM_DESTROY → PostQuitMessage-Exitcode | ✅ (5 Läufe ohne Fehler) | dito | 2026-12-17 |
| `tests/pe/controls.c` (mingw, `-mwindows`) | Eingebaute Steuerelemente im headless-Compositor: Textfeld (Klick, Tippen, EN_CHANGE, GetWindowTextA), Kontrollkästchen und Optionsfeld-Gruppe (Haken/Punkt im Bild geprüft, IsDlgButtonChecked), Standardknopf → `MessageBoxW` (Ja/Nein) mit eingegebenem Text, Eingabetaste wählt „Ja“ (IDYES), IsDialogMessageW in der Hauptschleife | ✅ (4 Läufe parallel zum GUI-Test ohne Fehler) | dito | 2026-12-17 |
| `tests/pe/dialog.c` + `dialog.rc` (windres) | Ressourcen: LoadStringW/A (zwei Blöcke, Umlaute, fehlende Kennung), modaler Dialog aus DIALOGEX-Vorlage mit DS_SETFONT (Beschriftung, Textfeld, Kontrollkästchen, OK/Abbrechen), WM_INITDIALOG mit lParam, Tastatur im Dialog (Tippen, Tab, Leertaste, Eingabe → Standardknopf), GetDlgItemTextA, EndDialog-Ergebnis | ✅ | dito | 2026-12-17 |
| `tests/pe/menu.c` + `menu.rc` (windres) | Menüs im headless-Compositor: Menüleiste aus MENU-Ressource als Klassenmenü (`lpszMenuName`), Klick öffnet Popup (eigenes `xdg_popup` mit Grab), Eintrag anklicken → WM_COMMAND, Tastatur (↓/Eingabe), Häkchen per CheckMenuItem/GetMenuState, Untermenü per Zeiger, Escape schließt, Alt+D und Zugriffstaste W, F10, Alt allein, ACCELERATORS (Strg+N → WM_COMMAND mit HIWORD 1), Kontextmenü per Rechtsklick und `TrackPopupMenu(TPM_RETURNCMD)`, „Beenden“ → DestroyWindow → Exitcode | ✅ (3 Läufe ohne Fehler) | dito | 2026-12-17 |
| `tests/pe/lists.c` (mingw, `-mwindows`) | Listenfelder im headless-Compositor: LISTBOX mit 30 Einträgen (LB_ADDSTRING, LB_SETITEMDATA/GETITEMDATA, LB_FINDSTRING ohne Groß/Klein), Klick → LBN_SELCHANGE, Pfeiltaste, Doppelklick → LBN_DBLCLK, Auswahl im Bild geprüft; COMBOBOX CBS_DROPDOWNLIST (Liste klappt als `xdg_popup` auf, Klick wählt, CBN_DROPDOWN/SELCHANGE/CLOSEUP, ↑ im zugeklappten Feld), CBS_DROPDOWN + CBS_SORT (Tippen → CBN_EDITCHANGE, Auswahl aus sortierter Liste schreibt ins Textfeld), GetWindowTextA auf Kombinationsfeldern | ✅ (3 Läufe ohne Fehler) | dito | 2026-12-17 |
| `tests/pe/scroll.c` (mingw, `-mwindows`) | Bildlaufleisten im headless-Compositor: WS_VSCROLL kostet 17 px Client, Pfeil → SB_LINEDOWN, Bahn → SB_PAGEDOWN, Daumen ziehen → SB_THUMBTRACK/SB_THUMBPOSITION mit passender Position, ScrollWindowEx verschiebt den Inhalt (Bildpunkte geprüft), SCROLLBAR waagerecht (Pfeil, Bahn) | ✅ | dito | 2026-12-17 |
| `tests/pe/registry.c` (mingw, Konsole) | Registry über drei Prozesse: Schlüssel anlegen (neu/vorhanden), DWORD/QWORD/SZ/MULTI_SZ/BINARY/EXPAND_SZ schreiben, im zweiten Prozess mit anderer Schreibweise lesen, Größenabfrage und ERROR_MORE_DATA, A-Variante in UTF-8, RegGetValue mit Ersetzung und Typfilter, Aufzählen, Info, Vorbelegung HKLM; dritter Prozess löscht Wert, verweigert Löschen mit Unterschlüsseln, löscht Baum; HKEY_USERS → Fehler | ✅ | dito | 2026-12-18 |
| `tests/pe/sysinfo.c` (mingw, Konsole, shell32) | Windows-/System-/Temp-Ordner, GetVersionExW (10.0.19045), MulDiv-Rundung, ExpandEnvironmentStrings mit unbekannter Variable, GetFullPathName mit `.`/`..` und Dateinamenteil, GetTempFileName legt Datei an, INI schreiben/lesen (Schreibweise egal, Vorgabe ohne Leerzeichen am Ende, Schlüsselliste mit doppeltem NUL), CopyFile mit failIfExists (Fehler 80), MoveFileEx mit/ohne Ersetzen (Fehler 183), SHGetFolderPath (Programme, AppData mit CSIDL_FLAG_CREATE), SHFileOperation (Ordner kopieren, löschen), lstrcmp/lstrcmpi, CommandLineToArgvW, wvsprintfW | ✅ | dito | 2026-12-18 |
| **NSIS 3.09** (`tests/pe/nsis/test.nsi`, makensis, amd64-unicode) | Echter NSIS-Installer still (`SilentInstall`): Datei nach `C:\Program Files\NoctaTest`, CopyFiles in Unterordner, WriteINIStr, WriteRegStr HKCU, WriteUninstaller, CreateShortcut im Startmenü (→ Starter-Eintrag mit Name, Beschreibung, Befehl). Danach das erzeugte `uninstall.exe`: kopiert sich nach %TEMP%, startet die Kopie (CreateProcess), entfernt Dateien, Ordner, Verknüpfung (Starter-Eintrag verschwindet) und Registry-Schlüssel; die per MoveFileEx „beim Neustart“ vorgemerkte Temp-Kopie verschwindet beim Ende | ✅ | dito | 2026-12-18 |
| **NSIS 3.09, grafisch** (`tests/pe/nsis/gui.nsi`, klassische Oberfläche) | Im headless-Compositor: Ordner-Seite (Textfeld mit Zielordner im Gruppenrahmen, Speicherplatz), Eingabetaste löst „Install“ aus, Installer-Thread meldet per thread-übergreifendem SendMessage an Fortschrittsbalken und Detail-Liste, Titel „Completed“, Datei installiert, „Close“ per Eingabetaste (BM_SETSTYLE/WM_NEXTDLGCTL), Exitcode 0, keine Ausweichmeldungen | ✅ | dito | 2026-12-18 |
| **Inno Setup 6.7.3** über `nocta-winget install JRSoftware.InnoSetup` (32 Bit) | Download aus dem WinGet-Manifest, stille Benutzer-Installation, Compil32 /ASSOC, ISCC kompiliert ein Setup (Ressourcen werden aktualisiert), Setup installiert byte-gleich, Deinstaller entfernt alles | ✅ | manuell, Wegwerf-Umgebung | 2026-12-19 |
| `tests/pe/filemap.c` | Dateiabbildungen (benannt, per Datei, Rechte je Handle, Ausrichtung), GetFileInformationByHandle mit hartem Link, MoveFileWithProgress, Datenströme, Get/SetFileSecurity, Laufwerksliste, GlobalMemoryStatusEx, GetProcessTimes, Thread-Affinität, `_get_osfhandle`/`_isatty` | ✅ (64 und 32 Bit) | `file_mapping_and_file_info` | 2026-12-19 |
| **Oh My Posh 33.4.4 x64** über `nocta-winget install JanDeDobbeleer.OhMyPosh` (MSIX, in Go geschrieben) | Stille Installation, Version, Eingabezeile in zwei Designs, Deinstallation | ✅ | manuell, Wegwerf-Umgebung | 2026-12-24 |
| **7-Zip 26.06 x64** über `nocta-winget install 7zip.7zip` (NSIS-artiger `/S`-Installer, msvcrt-Programm) | `7z a` (7z, LZMA2 -mx9 -mmt4), `7z a -tzip`, `7z t`, `7z l`, `7z x`: entpackte Dateien byte-gleich, ZIP zusätzlich mit Pythons zipfile geprüft | ✅ | manuell, Wegwerf-Umgebung | 2026-12-19 |
| `tests/pe/clipboard.c` (`-mwindows`) | Zwei Programme im headless-Compositor: das eine kopiert „Grüße aus Nocta ✓“ (CF_UNICODETEXT, CF_TEXT abgeleitet, Formate zählen/aufzählen, Fehler bei geschlossener Ablage), das andere liest den Text über die Wayland-Auswahl; SHBrowseForFolderW mit Rückruf (BFFM_INITIALIZED → BFFM_SETSELECTIONW, BFFM_SELCHANGED mit PIDL), Eingabetaste → Pfad und Anzeigename | ✅ (64 und 32 Bit) | `clipboard_and_folder_dialog` | 2026-12-19 |
| **7-Zip 26.06 x64, 7zG** (Oberfläche) | Im headless-Compositor: „Add to Archive“ (`7zG a -ad`) zeigt alle Felder samt Speicherbedarf, Eingabetaste erzeugt ein gültiges Archiv (`7z t`: Everything is Ok); `7zG a`/`7zG x` mit Fortschrittsfenster, Ergebnis byte-gleich | ✅ | manuell, Wegwerf-Umgebung | 2026-12-19 |
| `tests/pe/dienste.c` | DPAPI (Rundlauf, falsches Salz, veränderte Daten), 300 Runden MsgWaitForMultipleObjects ohne Wartezeit, vererbte Pipe und verdoppelte Dateiabbildung im Kindprozess, Zeiten eines beendeten Kindes, NtQueryObject, HSTRING, WSAEnumProtocolsW | ✅ (64 und 32 Bit) | `services_for_browsers` | 2026-12-24 |
| `tests/pe/aufklapp.c` | Selbst gezeichnetes Aufklappfenster (UpdateLayeredWindow mit Deckkraft je Pixel, Lage, Mauseinfang, Verschieben, Schließen); zweiter Prozess malt in das Fenster, auch mit verschobenen Weltkoordinaten | ✅ (64 und 32 Bit) | `overlay_window_and_foreign_drawing` | 2026-12-24 |
| `tests/pe/rahmen.c` | Eigene Titelleiste (WM_NCHITTEST): durchsichtiges Kindfenster, Ziehen, Maximieren und zurück, Minimieren, Zurückholen, WM_NCMOUSELEAVE, GetWindowPlacement | ✅ (64 und 32 Bit) | `own_title_bar` | 2026-12-24 |
| `tests/pe/squirrel.c` | Setup der Bauart Squirrel: Prüfsumme, Einrichten, Ereignisse, Verknüpfungen, neue Version, Start über Update.exe, Entfernen (D-073) | ✅ (64 und 32 Bit) | `squirrel_setup` | 2026-12-24 |
| `tests/pe/gemeinsam.c` | Mutex, Event, Semaphore und Speicher über Prozessgrenzen: benannt, vererbt, verdoppelt, verlassener Mutex, Name verschwindet mit dem letzten Handle, drei Prozesse zählen gemeinsam | ✅ (64 und 32 Bit) | `objects_shared_between_processes` | 2026-12-24 |
| Claude für Windows 0.14.10 (Electron, von Anthropic) | Start, Fenster, Menü, Maximieren, Minimieren, Ziehen an der eigenen Titelleiste; ohne Zusatzschalter (Seitenprozesse im Zaun, D-072). Der echte ClaudeSetup richtet ein, legt Verknüpfungen an und startet; Deinstallieren entfernt das Programm; ein zweiter Start gibt an das laufende ab. Die Seite selbst und das Anmelden sind ungeprüft: claude.ai war aus der Testumgebung nicht erreichbar | 🟡 | von Hand im Compositor | 2026-12-24 |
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
  CreateEventA/W, CreateEventExA/W, SetEvent, ResetEvent, CreateMutexA/W, CreateMutexExA/W, ReleaseMutex,
  CreateSemaphoreA/W, CreateSemaphoreExA/W (Namen gelten für alle Prozesse, D-074),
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
  Add/RemoveVectoredExceptionHandler, Add/RemoveVectoredContinueHandler, UnhandledExceptionFilter (kernel32 und ntdll), echter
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

- **Fenster (user32, W6):** Register/UnregisterClass(Ex)A/W, CreateWindowExA/W (WM_NCCREATE,
  WM_CREATE, WM_SIZE, WM_MOVE; Kindfenster werden in das Elternfenster gezeichnet), DefWindowProcA/W,
  Get/PeekMessageA/W, WaitMessage, TranslateMessage (WM_CHAR), DispatchMessageA/W, PostQuitMessage,
  PostMessageA/W, PostThreadMessageA/W, SendMessageA/W (auch an Fenster anderer Threads, mit Antwort), SendMessageTimeoutA/W, CallWindowProcA/W,
  ShowWindow, UpdateWindow, DestroyWindow, IsWindow, IsWindowVisible, Get{Client,Window}Rect,
  AdjustWindowRect(Ex), MoveWindow, SetWindowPos, Set/GetWindowTextA/W, GetWindowTextLengthA/W,
  Get/SetWindowLong(Ptr)A/W, GetParent, GetDlgCtrlID, GetDlgItem, Fokus/Capture/Aktiv,
  EnableWindow, InvalidateRect, ValidateRect, BeginPaint/EndPaint, SetTimer/KillTimer,
  GetSystemMetrics, LoadCursor/LoadIcon (Standardsymbole), SetCursor, GetCursorPos,
  ScreenToClient/ClientToScreen/MapWindowPoints (Bildschirm = Client-Bereich des Hauptfensters,
  Kindfenster werden korrekt verschoben), GetMessagePos/GetMessageTime, GetKeyState/GetAsyncKeyState, GetDesktopWindow,
  GetDoubleClickTime, MessageBeep, GetDC/GetWindowDC/ReleaseDC, FillRect, FrameRect,
  DrawTextA/W (einzeilig, zentriert, Umbruch, DT_CALCRECT), GetSysColor, GetSysColorBrush.
  Jedes Hauptfenster ist ein `xdg_toplevel` mit Server-Dekoration; Maus, Rad und Tastatur
  (xkbcommon → virtuelle Tastencodes) kommen als WM_*-Nachrichten.
- **Steuerelemente und Dialoge (user32, W6b):** Klassen BUTTON (Druckknopf, Standardknopf,
  Kontrollkästchen auch mit 3 Zuständen, Optionsfelder mit WS_GROUP-Gruppen, Gruppenrahmen), STATIC
  (links/zentriert/rechts, Umbruch, SS_NOTIFY), EDIT (einzeilig und mehrzeilig, Auswahl mit Umschalt,
  Strg+A, Pos1/Ende, Entf/Rücktaste, ES_PASSWORD, ES_NUMBER, ES_READONLY, waagerechter Bildlauf);
  BM_GETCHECK/SETCHECK/GETSTATE/SETSTATE/CLICK, EM_GETSEL/SETSEL/REPLACESEL/LIMITTEXT/SETREADONLY/
  GETLINECOUNT, WM_SETFONT/GETFONT, WM_CTLCOLOR* an das Elternfenster, Benachrichtigungen BN_CLICKED,
  EN_CHANGE/SETFOCUS/KILLFOCUS, STN_CLICKED. MessageBoxA/W/ExA/ExW (alle MB_-Knopfsätze,
  MB_DEFBUTTON2/3, modal mit gesperrtem Besitzer, WM_QUIT bleibt erhalten), IsDialogMessageA/W (Tab,
  Eingabe, Escape, Pfeiltasten bei Optionsfeldern), EnableWindow/IsWindowEnabled (WM_ENABLE),
  CheckDlgButton, IsDlgButtonChecked, SendDlgItemMessageA/W, Set/GetDlgItemTextA/W,
  Set/GetDlgItemInt.
- **Ressourcen und Dialogvorlagen (W6c):** FindResourceA/W, FindResourceExA/W, LoadResource,
  LockResource, SizeofResource, FreeResource (kernel32), LoadStringA/W (user32); DialogBoxParamA/W,
  DialogBoxIndirectParamA/W, CreateDialogParamA/W, CreateDialogIndirectParamA/W (DLGTEMPLATE und
  DLGTEMPLATEEX, Schrift aus der Vorlage, Dialog-Einheiten), EndDialog, DefDlgProcA/W, MapDialogRect,
  GetDialogBaseUnits; Dialogklasse „#32770“ mit DWLP_DLGPROC/DWLP_MSGRESULT.
- **Menüs und Tastenkürzel (user32, W6d):** CreateMenu, CreatePopupMenu, DestroyMenu, IsMenu,
  AppendMenuA/W, InsertMenuA/W, ModifyMenuA/W, RemoveMenu, DeleteMenu, CheckMenuItem,
  EnableMenuItem, CheckMenuRadioItem, GetSubMenu, GetMenuItemCount, GetMenuItemID, GetMenuState,
  GetMenuStringA/W, Get/SetMenu, DrawMenuBar, TrackPopupMenu(Ex) (auch TPM_RETURNCMD/TPM_NONOTIFY),
  LoadMenuA/W und LoadMenuIndirectA/W (MENU und MENUEX), Klassenmenüs über `lpszMenuName`,
  LoadAcceleratorsA/W, CreateAcceleratorTableA/W, DestroyAcceleratorTable, TranslateAcceleratorA/W.
  Die Menüleiste wird über dem Client-Bereich gezeichnet; aufgeklappte Menüs sind echte
  `xdg_popup`-Flächen mit Grab (Klick außerhalb schließt). Nachrichten WM_INITMENU,
  WM_INITMENUPOPUP, WM_MENUSELECT, WM_SYSCOMMAND/SC_MOUSEMENU/SC_KEYMENU, WM_COMMAND. Tastatur:
  Alt+Zugriffstaste und F10/Alt öffnen die Leiste, Zugriffstasten im offenen Menü, Alt+F4 → SC_CLOSE
  (DefWindowProc). GetKeyState liefert wie
  Windows den Tastenzustand der zuletzt abgeholten Nachricht.
- **Listen- und Kombinationsfelder (user32, W6e):** Klassen LISTBOX (Einfach-, Mehrfach- und
  erweiterte Auswahl, LBS_SORT, LBS_NOTIFY, LBS_NOSEL; LB_ADDSTRING/INSERTSTRING/DELETESTRING/
  RESETCONTENT/SETSEL/SETCURSEL/GETSEL/GETCURSEL/GETTEXT/GETTEXTLEN/GETCOUNT/SELECTSTRING/
  GETTOPINDEX/SETTOPINDEX/FINDSTRING/FINDSTRINGEXACT/GETSELCOUNT/GETSELITEMS/GETITEMRECT/
  GETITEMDATA/SETITEMDATA/SETCARETINDEX/GETCARETINDEX/GETITEMHEIGHT; Rad, Pfeil-/Bildtasten,
  Buchstabensprung, LBN_SELCHANGE/DBLCLK/SETFOCUS/KILLFOCUS) und COMBOBOX (CBS_DROPDOWNLIST,
  CBS_DROPDOWN mit Textfeld 1001, CBS_SORT; CB_ADDSTRING/INSERTSTRING/DELETESTRING/RESETCONTENT/
  GETCOUNT/GETCURSEL/SETCURSEL/GETLBTEXT/GETLBTEXTLEN/FINDSTRING/FINDSTRINGEXACT/SELECTSTRING/
  GETITEMDATA/SETITEMDATA/SHOWDROPDOWN/GETDROPPEDSTATE/LIMITTEXT/GETEDITSEL/SETEDITSEL, F4 und
  Alt+↓, CBN_SELCHANGE/DROPDOWN/CLOSEUP/SELENDOK/SELENDCANCEL/EDITCHANGE/EDITUPDATE/SETFOCUS/
  KILLFOCUS). CBS_SIMPLE, Owner-Draw, mehrspaltige Listen und LB_DIR melden einen Fehler.
- **Start aus Linux (W7):** `./programm.exe` über binfmt_misc (Kennung „MZ“ → nocta-run),
  Doppelklick über `nocta-run.desktop` bzw. direkt aus dem Dateimanager (`nocta-run --open`:
  Konsolenprogramme bekommen ein nocta-terminal-Fenster). VM-Nachweis für binfmt (Boot-Test `exe`).
- **Registry (advapi32, W7, D-028):** RegOpenKey(Ex)A/W, RegCreateKey(Ex)A/W (Disposition),
  RegCloseKey, RegFlushKey, RegDeleteKey(Ex)A/W (nur ohne Unterschlüssel), RegDeleteTreeA/W,
  RegQueryValueExA/W, RegSetValueExA/W, RegSetKeyValueA/W, RegDeleteValueA/W, RegGetValueA/W
  (RRF_RT_*-Filter, REG_EXPAND_SZ wird ersetzt außer RRF_NOEXPAND, RRF_ZEROONFAILURE),
  RegEnumKey(Ex)A/W, RegEnumValueA/W, RegQueryInfoKeyA/W; Größenabfrage mit NULL-Puffer,
  ERROR_MORE_DATA bei zu kleinem Puffer; A-Funktionen wandeln Zeichenketten nach UTF-8. Wurzeln
  HKCU, HKLM, HKCR (auch in der vorzeichenerweiterten Form der Header). Vorbelegt:
  ProgramFilesDir/CommonFilesDir und Windows-NT-CurrentVersion (ProductName „Nocta
  (Windows-kompatibel)“, Version 10.0, Build 19045). DLL-Namen advapi32 und
  api-ms-win-core-registry-l1-1-0.
- **Systemgrundlagen (kernel32, W7):** SetErrorMode/GetErrorMode, GetVersion(Ex)A/W (10.0.19045,
  Workstation), GetUser/SystemDefault(UI)Language/LangID/LCID (aus `LANG`), MulDiv,
  GetWindows/System(Windows)DirectoryA/W (`C:\Windows`, `C:\Windows\System32`), GetTempPath(2)A/W
  (`%TMP%`, Vorgabe `C:\Users\<Name>\AppData\Local\Temp`), GetTempFileNameA/W,
  ExpandEnvironmentStringsA/W, GetFullPathNameA/W, GetShort/LongPathNameA/W (liefern den langen
  Namen – wie Windows ohne 8.3-Namen), SearchPathA/W, CopyFileA/W, MoveFileExA/W
  (MOVEFILE_DELAY_UNTIL_REBOOT siehe D-029), SetFileAttributesA/W (nur Schreibschutz),
  Get/SetFileTime, CompareFileTime, GetDiskFreeSpace(Ex)A/W, lstrlen/cpy/cpyn/cat/cmp/cmpiA/W,
  Global*/Local* (Alloc, Free, Lock, Unlock, Size, ReAlloc, Handle), Get/WritePrivateProfileStringA/W,
  GetPrivateProfileIntA/W (INI in UTF-8 oder UTF-16 mit BOM). Windows-Umgebungsvariablen
  (SystemRoot, ProgramFiles, APPDATA, LOCALAPPDATA, USERPROFILE, TEMP, USERNAME, COMPUTERNAME …)
  sind vorbelegt; echte Werte gewinnen, sofern sie keine Linux-Pfade sind.
- **shell32 (W7):** SHGetFolderPathA/W, SHGetSpecialFolderPathA/W, SHGetSpecialFolderLocation,
  SHGetFolderLocation, SHGetPathFromIDListA/W, ILFree (≈ 40 CSIDL-Ordner im Profil auf C:, werden
  angelegt), SHFileOperationW (Kopieren, Verschieben, Umbenennen, Löschen, Platzhalter,
  FOF_MULTIDESTFILES, FOF_FILESONLY; FOF_ALLOWUNDO → Papierkorb nach freedesktop.org, also in der
  Nocta-Dateiverwaltung wiederherstellbar), ShellExecuteW/ShellExecuteExW (EXE → nocta-run,
  Dokumente/Adressen → xdg-open, SEE_MASK_NOCLOSEPROCESS; andere Verben als „open“ → Fehler),
  SHGetFileInfoW (Anzeigename, Typname, Attribute, EXE-Typ; Symbole noch nicht → Rückgabe 0),
  CommandLineToArgvW, SHCLSIDFromString, SHChangeNotify (kein Empfänger), IsUserAnAdmin (FALSE).
- **ole32 (W7):** CoInitialize(Ex), CoUninitialize, OleInitialize/OleUninitialize,
  CoTaskMemAlloc/Realloc/Free, CLSIDFromString, IIDFromString, CoCreateInstance mit der Klasse
  **ShellLink** (IShellLinkW/A vollständig, IPersistFile Load/Save/IsDirty/GetCurFile/GetClassID;
  .lnk nach [MS-SHLLINK] mit LinkInfo und Zeichenketten, liest auch übliche Windows-.lnk).
  Verknüpfungen im Startmenü/auf dem Desktop des Windows-Profils erzeugen einen Eintrag im
  Nocta-Starter (`~/.local/share/applications/nocta-win-*.desktop`) mit dem echten Programmsymbol
  (größtes Symbol aus RT_GROUP_ICON/RT_ICON, PNG oder DIB mit Maske → PNG), der beim Löschen
  der .lnk samt Symbol wieder verschwindet. Andere COM-Klassen → REGDB_E_CLASSNOTREG (KI-PE-013). shfolder.dll
  (SHGetFolderPathA/W) ist eingebaut.
- **comctl32 (W7):** InitCommonControls, InitCommonControlsEx. Klassen `msctls_progress32`
  (PBM_SETRANGE/SETRANGE32/GETRANGE/SETPOS/GETPOS/DELTAPOS/SETSTEP/STEPIT/SETBARCOLOR/SETBKCOLOR/
  SETMARQUEE/SETSTATE, PBS_VERTICAL, PBS_MARQUEE mit Animation) und `SysListView32`
  (Berichtsansicht: Spalten einfügen/ändern/löschen, Breite inkl. LVSCW_AUTOSIZE(_USEHEADER),
  Elemente einfügen/ändern/löschen, Unterelement-Texte, Zustände/Auswahl, GETNEXTITEM,
  ENSUREVISIBLE, Farben, LVS_EX_FULLROWSELECT/GRIDLINES, Tastatur, Rad, Bildlaufleiste,
  WM_NOTIFY mit NM_CLICK/NM_DBLCLK/NM_RCLICK/LVN_ITEMCHANGED; A- und W-Nachrichten; seit
  2026-12-19 deutlich erweitert, siehe „WinMerge-Ordnervergleich“) und
  `SysTreeView32` (TVM_INSERTITEM mit TVI_FIRST/LAST/SORT, DELETEITEM, EXPAND inkl. TOGGLE/
  COLLAPSERESET, GETITEM/SETITEM A/W, GETNEXTITEM (ROOT/NEXT/PREVIOUS/PARENT/CHILD/FIRSTVISIBLE/
  NEXTVISIBLE/PREVIOUSVISIBLE/CARET/LASTVISIBLE), SELECTITEM, HITTEST mit allen TVHT_*-Flags,
  GETITEMRECT, ENSUREVISIBLE, SET/GETIMAGELIST (normal + Zustand), SET/GETITEMHEIGHT, INDENT,
  Farben, GETITEMSTATE, GETCOUNT/GETVISIBLECOUNT, EXTENDEDSTYLE; Stile HASBUTTONS/HASLINES/
  LINESATROOT/SHOWSELALWAYS/CHECKBOXES (eigene Kästchen)/SINGLEEXPAND/FULLROWSELECT;
  Benachrichtigungen TVN_SELCHANGING/-CHANGED, ITEMEXPANDING/-EXPANDED, DELETEITEM, GETDISPINFO
  (LPSTR_TEXTCALLBACK), KEYDOWN, NM_CLICK/DBLCLK/RCLICK/SETFOCUS/KILLFOCUS als A- oder W-Code
  je nach CreateWindowExA/W; Maus, Tastatur, Rad, Bildlaufleiste).
  Bildlisten: ImageList_Create/Destroy/Add/AddMasked (auch CLR_DEFAULT)/Replace/Remove/
  Get-/SetImageCount/Get-/SetIconSize/Set-/GetBkColor/Draw/DrawEx/LoadImageA/W (nur Bitmaps);
  32-Bit-Bilder behalten ihren Alphakanal, Masken werden zu Durchsichtigkeit.
  Test: `nsis_installer_components_page` (Klick + Tastatur auf der NSIS-Komponentenseite).
- **user32 (W7):** wsprintfA/W, wvsprintfA/W (max. 1024 Zeichen), CharNextA/W, CharPrevA/W,
  GetClassInfo(Ex)A/W, Get/SetClassLong(Ptr)A/W, GetClassNameA/W, GetSystemMenu (gesperrtes
  SC_CLOSE verhindert das Schließen), BM_SETSTYLE, WM_NEXTDLGCTL, DM_GETDEFID/DM_SETDEFID,
  Gruppenrahmen durchsichtig wie unter Windows (liegen unter Geschwistern, keine Klicks),
  LoadImageA/W und LoadBitmapA/W (Bitmaps aus RT_BITMAP oder .bmp-Datei: 1/4/8/16/24/32 Bit,
  BI_BITFIELDS; Symbole/Zeiger als Pseudo-Handles, Ressource muss existieren), DestroyIcon,
  DestroyCursor.
- **Bildlaufleisten (user32, W6f):** WS_VSCROLL/WS_HSCROLL am Fensterrand (17 px, Client wird
  schmaler, GetWindowRect/MoveWindow rechnen sie ein, AdjustWindowRect wie Windows ohne), Klasse
  SCROLLBAR (SBS_HORZ/SBS_VERT, Standardbereich 0…100). Klick auf Pfeile/Bahn → WM_VSCROLL/
  WM_HSCROLL mit SB_LINEUP/LINEDOWN/PAGEUP/PAGEDOWN, Daumen ziehen → SB_THUMBTRACK, beim
  Loslassen SB_THUMBPOSITION und SB_ENDSCROLL (SCROLLBAR: an das Elternfenster, lParam =
  Steuerelement). SetScrollInfo/GetScrollInfo (SIF_RANGE/PAGE/POS/TRACKPOS/DISABLENOSCROLL; Leiste
  wird wie unter Windows ausgeblendet, wenn nichts zu verschieben ist), SetScrollPos/GetScrollPos,
  SetScrollRange/GetScrollRange, ShowScrollBar, EnableScrollBar (nur ganz an/aus),
  ScrollWindow/ScrollWindowEx (SW_INVALIDATE/ERASE/SCROLLCHILDREN, Aktualisierungsrechteck; ohne
  Regionen), GetSystemMetrics SM_CXVSCROLL/SM_CYHSCROLL. LISTBOX mit WS_VSCROLL bekommt die echte
  Leiste (LBS_DISABLENOSCROLL). Gedrückt halten wiederholt noch nicht; keine Tastatursteuerung
  für SCROLLBAR mit Fokus; WM_ERASEBKGND aus BeginPaint löscht nur den ungültigen Bereich.
  GetWindowTextA/W und GetWindowTextLengthA/W schicken für Fenster des eigenen Threads wie
  Windows WM_GETTEXT bzw. WM_GETTEXTLENGTH.
- **Zeichnen (gdi32, W6):** CreateCompatibleDC, DeleteDC, Save/RestoreDC, GetStockObject,
  CreateSolidBrush, CreatePen, CreateFont(Indirect)A/W (Windows-Schriftnamen → Inter/DejaVu bzw.
  Festbreitenschrift), SelectObject, DeleteObject, SetDCBrush/PenColor, Set/GetTextColor,
  Set/GetBkColor, Set/GetBkMode, GetDCBrush/PenColor, SetTextAlign, SetLayout (ohne Spiegeln),
   Rectangle, Ellipse, MoveToEx/LineTo, Set/GetPixel,
  TextOutA/W, GetTextExtentPoint(32)A/W, GetTextMetricsA/W, CreateCompatibleBitmap,
  CreateDIBSection (32 Bit), GetObjectA/W (Bitmaps), BitBlt/StretchBlt (SRCCOPY, PATCOPY, BLACKNESS,
  WHITENESS), StretchDIBits/SetDIBitsToDevice (24/32 Bit). Andere Rasteroperationen oder Formate
  werden mit Meldung abgelehnt, nicht still ignoriert.
- **Für Delphi-/Inno-Setup-Programme (2026-12-18, Lauf mit echtem Inno Setup 6.4.3):**
  Gebietsschema (kernel32): GetLocaleInfoA/W (Deutsch/Englisch, LOCALE_RETURN_NUMBER),
  IsValidLocale, Get/SetThreadLocale, GetCPInfo, GetCPInfoExW, CompareStringA/W,
  CompareStringOrdinal, LCMapStringW (Groß/klein), GetLocalTime, GetDateFormatW, EnumCalendarInfoW,
  GetTimeZoneInformation (Regeln aus der Linux-Zeitzone), Get/SetThreadPreferredUILanguages,
  GetUser/SystemPreferredUILanguages, Get/SetThreadUILanguage; System: VerSetConditionMask,
  VerifyVersionInfoA/W, GetSystemInfo/GetNativeSystemInfo, GetDriveTypeA/W,
  GetVolumeInformationW, FormatMessageA/W (Systemtexte häufiger Fehler, Einfügungen %1…%99),
  HeapCreate/HeapDestroy, VirtualQueryEx (eigener Prozess), SuspendThread (seit D-121 echt),
  SetDefaultDllDirectories, SetSearchPathMode, SetProcessDEPPolicy, Wow64Disable/Revert/Enable-
  Wow64FsRedirection (keine Umleitung vorhanden), Atome (GlobalAddAtom/Find/Delete/GetAtomName
  A/W, lokale Atome). user32: CharUpper/Lower(Buff)A/W, MsgWaitForMultipleObjects(Ex),
  RegisterWindowMessageA/W, ExitWindowsEx (abgelehnt), SystemParametersInfoA/W (Arbeitsbereich,
  NONCLIENTMETRICS, Schriften, Animations- und Mausschalter), EnumDisplayMonitors, MonitorFrom-
  Window/Point/Rect, GetMonitorInfoA/W, Tastatur (GetKeyboardLayout(List/Name), LoadKeyboardLayout,
  ActivateKeyboardLayout, MapVirtualKey(Ex), GetKeyNameText, GetKeyboardState, OEM↔Char).
  gdi32: GetDeviceCaps, Paletten (Create/Select/RealizePalette, Get/SetPaletteEntries,
  GetSystemPaletteEntries, GetNearestPaletteIndex), GetObjectA/W (Bitmap, Pinsel, Stift, Schrift,
  Palette, in der Zeigerbreite des Programms), GetObjectType. oleaut32 (neu): SysAlloc/Free/ReAlloc-
  String(Len), SysStringLen, VariantInit/Clear/Copy/ChangeType(Ex), SafeArrayCreate/Destroy/Copy/
  AccessData/Lock/PtrOfIndex/Get-/PutElement/GetU-/GetLBound/GetDim. advapi32: OpenProcessToken,
  OpenThreadToken (kein Thread-Token), GetTokenInformation (Benutzer, Gruppen, Erhöhung,
  Integritätsstufe), CheckTokenMembership, LookupPrivilegeValueA/W, AdjustTokenPrivileges,
  AllocateAndInitializeSid, FreeSid, EqualSid, IsValidSid, GetLengthSid, ConvertSidToStringSidA/W,
  ConvertStringSecurityDescriptorToSecurityDescriptorW. Grenzen: KI-PE-015. Unit-Tests für
  Datumsbild, Groß/klein, Zeitzonenregel, Versionsprüfung, FormatMessage, BSTR/VARIANT, SafeArray, Token.
- **Für Delphi-/Inno-Setup-Programme, Teil 2 (2026-12-18):** Symbole und Mauszeiger als echte
  Objekte (user32): LoadIconA/W, LoadCursorA/W, LoadImage mit Größenwunsch, CreateIconFromResource(Ex),
  LookupIconIdFromDirectory(Ex), CreateIconIndirect, CreateIcon, GetIconInfo, DrawIcon(Ex), CopyIcon,
  CopyImage, DestroyIcon/Cursor; ImageList_ReplaceIcon. Fensterverwaltung (user32): SetRect(Empty),
  CopyRect, OffsetRect, InflateRect, IsRectEmpty, EqualRect, Intersect-/Union-/SubtractRect, PtInRect,
  Set/Get/RemovePropA/W (Name = globales Atom), GetWindow, GetTopWindow, GetNextWindow, EnumWindows,
  EnumChildWindows, EnumThreadWindows, GetWindowThreadProcessId, IsWindowUnicode, IsChild,
  IsIconic, IsZoomed, FindWindow(Ex)A/W, SetActiveWindow, GetLastActivePopup, ShowOwnedPopups,
  SetParent, Get/SetWindowPlacement, RedrawWindow, GetUpdateRect, SendNotifyMessageA/W,
  ReplyMessage (FALSE), GetMessageExtraInfo, SetCursorPos (abgelehnt, Wayland), GetCursor,
  WaitForInputIdle (kehrt sofort zurück), WindowFromPoint, ChildWindowFromPoint, TrackMouseEvent
  (TME_LEAVE/HOVER/CANCEL/QUERY), RegisterClipboardFormatA/W; DPI-Funktionen (GetSystemMetricsForDpi,
  AdjustWindowRectExForDpi, SystemParametersInfoForDpi …). comctl32: _TrackMouseEvent, flache
  Bildlaufleisten (InitializeFlatSB, FlatSB_* wie die normalen Leisten, wie ab comctl32 v6).
  uxtheme (Designs aus, echtes BufferedPaint), dwmapi (Komposition aus), shcore (96 dpi), imm32
  (keine Eingabemethode). kernel32: FileTimeToSystemTime, SystemTimeToFileTime, GetSystemTime,
  File-/LocalFileTime-Umrechnung, SystemTimeToTzSpecificLocalTime/TzSpecificLocalTimeToSystemTime
  (aktuelle Zeitzone), FileTimeToDosDateTime, DosDateTimeToFileTime, GetTimeZoneInformationForYear,
  IsWow64Process(2), ProcessIdToSessionId, WTSGetActiveConsoleSessionId, GetSystemTimes,
  OpenMutexA/W, OpenEventA/W, OpenSemaphoreA/W (CreateX auf vorhandenen Namen liefert jetzt wie
  Windows ein weiteres Handle). gdi32: CreateDIBSection in 1/4/8/16/24/32 Bit (Farbtabelle,
  BI_BITFIELDS), StretchDIBits/SetDIBitsToDevice in denselben Formaten, Get/SetDIBColorTable,
  GetObject mit DIBSECTION (bmBits nur bei DIB-Sections), EnumFontsA/W, EnumFontFamiliesA/W,
  EnumFontFamiliesExA/W (die zwei vorhandenen Familien). version.dll (neu):
  GetFileVersionInfoSizeW, GetFileVersionInfoW, …ExW, VerQueryValueW. advapi32:
  Initialize-/IsValidSecurityDescriptor, GetSecurityDescriptorLength, Set/GetSecurityDescriptor-
  Dacl/Sacl/Owner/Group, GetSecurityDescriptorControl, InitializeAcl, IsValidAcl,
  AddAccessAllowedAce(Ex), AddAccessDeniedAce(Ex), GetUserNameA/W. wtsapi32:
  WTSRegister/UnRegisterSessionNotification. Test: `tests/pe/delphi_basics.c` (64 und 32 Bit).
- **Für Inno Setup, Teil 3 (2026-12-18):** gdi32: Regionen (CreateRectRgn(Indirect),
  CreateRoundRectRgn, CreateEllipticRgn(Indirect), CreatePolygonRgn, CombineRgn, SetRectRgn,
  GetRgnBox, OffsetRgn, PtInRegion, RectInRegion, EqualRgn, FillRgn, PaintRgn, InvertRgn,
  FrameRgn), Clipping (SelectClipRgn, ExtSelectClipRgn, IntersectClipRect, ExcludeClipRect,
  OffsetClipRgn, GetClipRgn, GetClipBox, RectVisible, PtVisible), Ursprung und Ausdehnung
  (Set/Get/OffsetWindowOrgEx, …ViewportOrgEx, Window-/ViewportExtEx, SetMapMode nur MM_TEXT,
  LPtoDP/DPtoLP), SaveDC/RestoreDC mit echtem Zustandsstapel, SetBrushOrgEx, Set/GetROP2,
  StretchBltMode, PolyFillMode, GetCurrentPositionEx, allgemeine ROP3 in BitBlt/StretchBlt/PatBlt,
  MaskBlt (ohne Maske), Polygon, Polyline(To), PolyPolygon, PolyPolyline, PolyBezier(To), Arc,
  ArcTo, Pie, Chord, AngleArc, RoundRect, (Ext)FloodFill, LineDDA, ExtTextOutA/W (ETO_OPAQUE,
  ETO_CLIPPED, Abstände, ETO_PDY), CreateBrushIndirect (voll/leer), CreatePenIndirect,
  ExtCreatePen, GdiFlush, UnrealizeObject, CreateHalftonePalette, AddFontResource(Ex)W/
  RemoveFontResource(Ex)W (melden 0). user32: Owner-Draw-Listenfelder (LBS_OWNERDRAWFIXED/
  -VARIABLE, mit/ohne LBS_HASSTRINGS; WM_MEASUREITEM, WM_DRAWITEM, WM_COMPAREITEM,
  WM_DELETEITEM; LB_SETITEMHEIGHT, LB_ITEMFROMPOINT), RichEdit-Klassen (RICHEDIT50W,
  RichEdit20W/A, RICHEDIT; msftedit/riched20/riched32 ladbar) mit RTF ein/aus (WM_SETTEXT,
  EM_STREAMIN/OUT, EM_SET/GETTEXTEX, EM_GETTEXTLENGTHEX, EM_EX(GET|SET)SEL, EM_EXLIMITTEXT).
  shell32: SHGetKnownFolderPath (45 bekannte Ordner). kernel32: GetComputerNameA/W,
  GetComputerNameExA/W. bcrypt.dll (neu): BCryptOpenAlgorithmProvider (ECDSA_P256, RNG),
  BCryptCloseAlgorithmProvider, BCryptGenerateKeyPair, BCryptFinalizeKeyPair,
  BCryptImportKeyPair/BCryptExportKey (ECCPUBLICBLOB, ECCPRIVATEBLOB), BCryptDestroyKey,
  BCryptSignHash, BCryptVerifySignature, BCryptGenRandom. msvcrt: wcscmp, wcsncmp, _wcsicmp,
  _wcsnicmp, wcscpy, wcsncpy, wcscat, wcsncat, wcschr, wcsrchr, wcsstr. Korrekturen:
  VirtualFree(MEM_RELEASE) gibt nur noch die eigene Reservierung frei (vorher auch angrenzenden
  Speicher von nocta-pe), FormatMessage mit ALLOCATE_BUFFER setzt den Puffer bei Fehlern auf NULL.
  Grenzen: KI-PE-017. Nachweis: Test `inno_parts` (64 und 32 Bit), Unit-Tests (Regionen,
  ROP3-Tabelle, RTF, ECDSA).
- **Mitgelieferte DLLs und ISCC (2026-12-19):** PE-DLL-Lader (KI-PE-018): DLLs neben der EXE
  bzw. im Ordner des importierenden Moduls, im Arbeitsverzeichnis, `C:\Windows\System32` und
  `C:\Windows` werden abgebildet, reloziert und rekursiv mit ihren Importen geladen; Importe nach
  Name und Ordinal, Weiterleitungen („DLL.Name“, „DLL.#n“, auch auf eingebaute DLLs), statisches
  TLS mit eigenem Index, TLS-Callbacks und DllMain (PROCESS/THREAD_ATTACH/DETACH, beim Start
  erst nach TEB/PEB). kernel32: LoadLibraryA/W/ExA/ExW (auch LOAD_LIBRARY_AS_DATAFILE/
  AS_IMAGE_RESOURCE), FreeLibrary, FreeLibraryAndExitThread, DisableThreadLibraryCalls,
  GetProcAddress für PE-Module (Name, Ordinal), GetModuleHandleA/W für PE-DLLs und die EXE,
  GetModuleHandleExA/W (FROM_ADDRESS, PIN, UNCHANGED_REFCOUNT), GetModuleFileNameA/W für DLLs;
  API-Sets `api-ms-win-core-*` → kernel32. Konsole (neu): GetConsoleMode/SetConsoleMode
  (termios), WriteConsoleA/W, ReadConsoleA/W, GetConsoleScreenBufferInfo,
  SetConsoleTextAttribute (ANSI-Farben), Get/SetConsoleCP, Get/SetConsoleOutputCP (UTF-8),
  GetConsoleWindow, AllocConsole, AttachConsole, FreeConsole, SetConsoleTitleA/W,
  GetConsoleTitleW, FlushConsoleInputBuffer, GetNumberOfConsoleInputEvents,
  SetConsoleCtrlHandler (Strg+C in eigenem Thread). Weiter: GetEnvironmentStrings(A/W),
  FreeEnvironmentStringsA/W, IsValidCodePage, CreateWaitableTimerA/W/ExW, OpenWaitableTimerW,
  SetWaitableTimer (relativ/absolut, periodisch; ohne APC), CancelWaitableTimer,
  InterlockedPush/Pop/FlushSList, QueryDepthSList, InterlockedPushListSListEx, OpenProcess
  (warten über pidfd), PEB.ProcessParameters (Länge, Flags). ole32: CoGetMalloc; shell32:
  SHGetMalloc (IMalloc mit Alloc/Realloc/Free/GetSize/DidAlloc/HeapMinimize). Absturzmeldungen
  nennen Modul und Versatz. Nachweis: Tests `app_dlls` (zwei eigene DLLs) und `kernel_misc`
  (64 und 32 Bit); manuell: das installierte Inno-Setup-`ISCC.exe` kompiliert ein Skript mit
  LZMA2 (ISCmplr.dll, ISPP.dll, islzma.dll), das erzeugte Setup installiert die Dateien
  byte-gleich.
- **Fensternachrichten zwischen Prozessen (2026-12-19):** HWNDs sind systemweit eindeutig
  (Prozessplatz im HWND, Sperrdatei und Socket im Laufzeitordner des Benutzers). PostMessageA/W,
  SendMessageA/W, SendMessageTimeoutA/W, SendNotifyMessageA/W an Fenster anderer
  nocta-pe-Prozesse; WM_COPYDATA wird umkopiert; IsWindow, GetWindowThreadProcessId und
  FindWindowA/W/FindWindowExA/W (oberste Fenster) über Prozessgrenzen. Grenzen: KI-PE-018.
  Nachweis: Test `window_messages_between_processes` (64 und 32 Bit); manuell: der
  Inno-Deinstaller läuft vollständig durch (Ordner entfernt, beide Phasen beendet).
- **shlwapi.dll (Pfade und Text):** PathFileExists, PathIsDirectory, PathIsRelative, PathIsUNC, PathIsRoot, PathIsURL,
  PathFindFileName, PathFindExtension, PathAddBackslash, PathRemoveBackslash, PathRemoveFileSpec,
  PathStripPath, PathRemoveExtension, PathRenameExtension, PathAppend, PathCombine,
  PathQuoteSpaces, PathUnquoteSpaces (je A/W); StrCmpIW, StrCmpNIW/A, StrStrIW/A;
  SHAutoComplete → E_NOTIMPL. Grenzen: KI-PE-018. Nachweis: Test `shlwapi_paths` (64 und 32 Bit).
- **3D-Ränder und Standardsymbole (user32):** DrawEdge (BDR_*/EDGE_*, BF_RECT-Seiten, BF_MIDDLE,
  BF_ADJUST, BF_FLAT, BF_MONO), DrawFrameControl (DFC_BUTTON Druckknopf/Kästchen/Optionsfeld,
  DFC_CAPTION Schließen/Min/Max/Wiederherstellen/Hilfe, DFC_SCROLL Pfeile/Größengriff,
  DFC_MENU/DFC_POPUPMENU Pfeil/Haken/Punkt), DrawFocusRect (XOR, zweimal = weg), InvertRect.
  Grenzen: KI-PE-018. Nachweis: Test `frames_and_dibits` (64 und 32 Bit), Unit-Test.
- **GetDIBits/SetDIBits (gdi32):** Kopfabfrage (bits = NULL / biBitCount = 0), alle
  unkomprimierten Formate, Zeilenbereiche, beide Zeilenrichtungen; 32 Bit behält Alpha.
- **Einfügemarke (user32):** CreateCaret (voll, grau, Bitmap), DestroyCaret, ShowCaret/HideCaret
  (Zähler), SetCaretPos, GetCaretPos, GetGUIThreadInfo (ohne Menüzustand), Get/SetCaretBlinkTime; eine Marke je Thread, beim Anzeigen
  invertiert über das Fensterbild gelegt. Grenzen: KI-PE-018. Nachweis: Test
  `caret_is_drawn_and_hidden` im Compositor (64 und 32 Bit, Pixel geprüft).
- **Fenster-Hooks (user32):** SetWindowsHookExA/W, SetWindowsHookA/W, UnhookWindowsHookEx,
  CallNextHookEx (Ketten, neuester zuerst) für WH_GETMESSAGE (darf MSG ändern), WH_KEYBOARD und
  WH_MOUSE (Rückgabe ≠ 0 verwirft), WH_CALLWNDPROC/WH_CALLWNDPROCRET (nur gesendete
  Nachrichten), WH_CBT (HCBT_CREATEWND verhindert das Fenster, HCBT_DESTROYWND). Andere Arten:
  NULL mit ERROR_INVALID_HOOK_FILTER und Meldung. Grenzen: KI-PE-018. Nachweis: Test
  `window_hooks` (64 und 32 Bit).
- **Datei-Dialoge (comdlg32):** GetOpenFileNameA/W, GetSaveFileNameA/W als eigener Dialog
  (Ordneranzeige, Liste mit „..“ und Ordnern, Dateiname, Dateityp aus lpstrFilter); Ordnername
  oder „..“ eingeben wechselt, Platzhalter filtern, lpstrDefExt, OFN_FILEMUSTEXIST,
  OFN_PATHMUSTEXIST, OFN_OVERWRITEPROMPT, OFN_CREATEPROMPT, OFN_NOVALIDATE; Ergebnis mit
  nFileOffset/nFileExtension/lpstrFileTitle/nFilterIndex, FNERR_BUFFERTOOSMALL. Ohne Anzeige
  CDERR_INITIALIZATION. CommDlgExtendedError, GetFileTitleA/W. Grenzen: KI-PE-018. Nachweis:
  Tests `file_dialog_in_compositor` (Tastatur: Ordner wechseln, Namen tippen, Escape) und
  `file_dialog_headless` (64 und 32 Bit).
- **System-Bitmaps (OBM_*):** LoadBitmap/LoadImage mit hInstance = NULL für OBM_CLOSE, OBM_REDUCE,
  OBM_ZOOM, OBM_RESTORE (auch …D), Pfeile OBM_UP/DN/RG/LFARROW (auch …D, …I), OBM_COMBO,
  OBM_SIZE/OBM_BTSIZE, OBM_MNARROW, OBM_CHECK; gezeichnet wie DrawFrameControl. Andere OBM_*
  melden einen Fehler. SystemParametersInfo zusätzlich: SPI_GETMOUSEWHEELROUTING (2, Zeiger),
  SPI_GETFOREGROUNDLOCKTIMEOUT, SPI_GETFOREGROUNDFLASHCOUNT, SPI_GETMOUSECLICKLOCKTIME,
  SPI_GETFONTSMOOTHINGCONTRAST/-ORIENTATION. Nachweis: Test `frames_and_dibits`, Unit-Test.
- **Ressourcen ändern (kernel32):** BeginUpdateResourceA/W, UpdateResourceA/W (Hinzufügen,
  Ersetzen, Löschen; Namen und Nummern), EndUpdateResourceA/W (Baum neu geschrieben, letzter
  Abschnitt ersetzt bzw. neuer angehängt, Overlay bleibt, PE-Prüfsumme neu);
  EnumResourceTypes/Names/LanguagesA/W (+ Ex-Fassungen ohne MUI-Filter). Nachweis: Test
  `update_resources_fls_paths` (geänderte Kopie startet), Unit-Test; ISCC 6.7.3 baut damit Setups.
- **Fiber-lokaler Speicher:** FlsAlloc, FlsFree, FlsGetValue, FlsGetValue2, FlsSetValue
  (Rückrufe beim Thread-Ende und bei FlsFree), IsThreadAFiber. Nachweis: dito.
- **Pfade:** GetFinalPathNameByHandleA/W (VOLUME_NAME_DOS/NONE), GetSystemWow64DirectoryA/W,
  SHPathPrepareForWriteA/W (SHPPFW_DIRCREATE, SHPPFW_IGNOREFILENAME), SHGetStockIconInfo
  (Programm, Hilfe, Schild, Warnung, Info, Fehler wie LoadIcon), SHGetImageList → E_NOTIMPL.
  Nachweis: dito.
- **MessageBox ohne Anzeige:** ohne Wayland-Compositor Ausgabe auf stderr, Rückgabe 0 mit
  ERROR_REQUIRES_INTERACTIVE_WINDOWSTATION statt endlosen Wartens.
- **Für mingw-WinMain:** `_acmdln`/`_wcmdln`, `__p__acmdln`/`__p__wcmdln`, `_ismbblead`/`_ismbbtrail`
  (UTF-8 hat keine DBCS-Lead-Bytes) (msvcrt); GetStartupInfoA/W (kernel32).

- **Dateiabbildungen (kernel32):** CreateFileMappingA/W (Datei oder Auslagerungsdatei über
  memfd, Datei wächst auf die Abbildungsgröße, ERROR_ALREADY_EXISTS bei gleichem Namen),
  OpenFileMappingA/W (Rechte je Handle), MapViewOfFile/Ex (FILE_MAP_READ/WRITE/COPY/EXECUTE,
  64-KiB-Ausrichtung, 32-Bit-Programme unter 2 GiB, VirtualQuery meldet MEM_MAPPED),
  UnmapViewOfFile, FlushViewOfFile. Grenzen: KI-PE-019.
- **Dateien, Prozess, System (kernel32):** GetFileInformationByHandle (Kennung = Inode,
  Linkzahl), CreateHardLinkA/W, MoveFileWithProgressA/W, FindFirstStreamW/FindNextStreamW (keine
  Ströme), GetLogicalDrives, GetLogicalDriveStringsA/W, DeviceIoControl (zwei Codes),
  GetProcessTimes, GlobalMemoryStatus/Ex, SetThreadAffinityMask, SetProcessAffinityMask,
  GetLargePageMinimum (0), SetFileApisToOEM/ANSI, AreFileApisANSI. Grenzen: KI-PE-020.
- **advapi32:** GetFileSecurityA/W, SetFileSecurityA/W über Linux-Rechte;
  GetSecurityDescriptorOwner/Group/Dacl/Sacl und GetSecurityDescriptorLength verstehen jetzt
  auch selbstbezogene Beschreibungen. Grenzen: KI-PE-020.
- **msvcrt:** `_isatty`, `_get_osfhandle`, `_iob` (64 Bit), `_c_exit`, `__dllonexit`,
  `_XcptFilter` (weitersuchen), `?terminate@@YAXXZ`, `??1type_info@@UEAA@XZ`,
  `__CxxFrameHandler` (wie `__CxxFrameHandler3`).
- **Zwischenablage (user32):** OpenClipboard, CloseClipboard, EmptyClipboard (WM_DESTROYCLIPBOARD
  an den alten Besitzer), SetClipboardData (auch verzögert über WM_RENDERFORMAT),
  GetClipboardData (CF_TEXT/CF_OEMTEXT/CF_UNICODETEXT gegenseitig abgeleitet),
  IsClipboardFormatAvailable, CountClipboardFormats, EnumClipboardFormats,
  GetPriorityClipboardFormat, GetClipboardOwner, GetOpenClipboardWindow,
  GetClipboardSequenceNumber. Text geht über die Wayland-Auswahl zu und von anderen Programmen.
  Grenzen: KI-PE-021.
- **shell32:** SHBrowseForFolderA/W (eigener Dialog, Rückruf mit BFFM_INITIALIZED/SELCHANGED,
  BFFM_SETSELECTIONA/W, BFFM_ENABLEOK, BFFM_SETOKTEXT; Ergebnis-PIDL für
  SHGetPathFromIDList). **user32:** CheckRadioButton. **kernel32:** SetPriorityClass,
  GetPriorityClass (nice-Werte; höher als normal braucht CAP_SYS_NICE, sonst
  ERROR_PRIVILEGE_NOT_HELD). **msvcrt:** `_purecall` (Abbruch mit R6025). **comctl32:** Ordinal 17
  (InitCommonControls).
- Korrektur: PeekMessage las bei Wartezeit 0 die Wayland-Verbindung nicht – Programme mit reiner
  PeekMessage-Schleife bekamen keine Konfiguration, keinen Fokus und keine Eingaben.
- **Prozessende mit DLLs:** ExitProcess, exit, _exit und die Rückkehr aus main rufen DllMain aller
  initialisierten DLLs mit DLL_PROCESS_DETACH und lpReserved ≠ NULL, in umgekehrter
  Initialisierungsreihenfolge (Test `app_dlls`).
- **oleaut32 per Ordinalzahl:** 2–10, 12, 147, 149, 150 (SysAllocString-Familie, Variant*).
- Korrektur: GetSystemTimeAsFileTime schrieb in 32-Bit-Programmen auf unausgerichtete Adressen
  (Absturz), jetzt unausgerichtet sicher.

- **Für Notepad++ 8.9.9.1 (2026-12-19, Test `notepadpp_parts`, 64 und 32 Bit):**
  **comctl32:** SetWindowSubclass, GetWindowSubclass, RemoveWindowSubclass, DefSubclassProc
  (auch Ordinale 410–413). **bcrypt:** HMAC (BCRYPT_ALG_HANDLE_HMAC_FLAG, Geheimnis bei
  BCryptCreateHash; RFC 4231 geprüft), Hashes MD5/SHA-1/SHA-256/384/512 mit BCryptGetProperty,
  CreateHash, HashData, FinishHash, DuplicateHash, DestroyHash, BCryptHash. **wintrust:**
  WinVerifyTrust (meldet ehrlich TRUST_E_PROVIDER_UNKNOWN, KI-PE-022). **ole32:**
  RegisterDragDrop, RevokeDragDrop (KI-PE-023). **user32:** AddClipboardFormatListener,
  RemoveClipboardFormatListener (WM_CLIPBOARDUPDATE), GetAncestor, BringWindowToTop,
  LockWindowUpdate, ChildWindowFromPointEx, Begin/Defer/EndDeferWindowPos,
  ChangeWindowMessageFilter(Ex), NotifyWinEvent, FlashWindow(Ex), ShowCursor,
  IsCharAlphaW/AlphaNumericW/LowerW/UpperW, GetDCEx, DrawTextExA/W; weitere
  SystemParametersInfo-Abfragen (Maus-Sonar/-Klicksperre/-Verschwinden, Hot-Tracking).
  **gdi32:** CreateBitmap, CreateBitmapIndirect (1/16/24/32 Bit), GetTextExtentExPointA/W.
  **kernel32:** LocaleNameToLCID, LCIDToLocaleName, GetLocaleInfoEx, GetDateFormatEx,
  GetTimeFormatA/W/Ex, CompareStringEx, LCMapStringEx, LCMapStringA, GetStringTypeW/A/ExW/ExA,
  EnumSystemLocalesW, GetFileAttributesExA/W, GetFileInformationByHandleEx (Klassen 0, 1, 2, 9,
  0x12), FindFirstFileExA/W, ReplaceFileA/W, CopyFileExA/W, CancelIo,
  QueryFullProcessImageNameA/W, InitOnceInitialize/BeginInitialize/Complete/ExecuteOnce,
  Encode/DecodePointer, SetStdHandle, GetProductInfo, Register/UnregisterApplicationRestart,
  GetApplicationRestartSettings. **shlwapi:** PathIsNetworkPathA/W, PathGetDriveNumberA/W,
  PathMatchSpecA/W, PathCanonicalizeA/W, PathCompactPathExW, PathCreateFromUrlW,
  AssocQueryStringW, ColorRGBToHLS, ColorHLSToRGB, ColorAdjustLuma.
- **Steuerelemente für Notepad++ (2026-12-19, Test `notepadpp_parts`):** `SysTabControl32`
  (TCM_INSERT/GET/SET/DELETEITEM A/W, Auswahl mit TCN_SELCHANGING/TCN_SELCHANGE, Maus und
  Pfeiltasten, TCM_GETITEMRECT, TCM_HITTEST, TCM_ADJUSTRECT, TCM_SETITEMSIZE, TCM_SETPADDING,
  TCM_SETMINTABWIDTH, Bildlisten, Owner-Draw mit WM_DRAWITEM/ODT_TAB, mehrzeilig, unten,
  Schaltflächen-Stil, Blätterpfeile), `msctls_statusbar32` (Abschnitte, Texte A/W mit
  Tabulator-Ausrichtung, Owner-Draw, einfacher Modus, Symbole, Größengriff, Ausrichtung am
  Elternfenster), `tooltips_class32` (Verwaltung, ohne Anzeige: KI-PE-025). **user32:**
  Get/SetMenuItemInfoA/W, InsertMenuItemA/W, SetMenuItemBitmaps, GetUpdateRgn; GetDCEx
  verknüpft jetzt DCX_INTERSECTRGN/DCX_EXCLUDERGN mit dem Ausschneidebereich. **comctl32:**
  LoadIconWithScaleDown (Ordinal 381), LoadIconMetric (380). **dbghelp/imagehlp:**
  ImageNtHeader. **kernel32:** GetPrivateProfileSectionNamesA/W, GetPrivateProfileSectionA/W.
- Korrektur: SetFocus auf das schon fokussierte Fenster schickte erneut WM_SETFOCUS – mit
  Scintilla/Notepad++ eine Endlosschleife (Editor meldet Fokus → Hauptfenster setzt Fokus …).
- **Werkzeugleiste, Rebar, Doppelpufferung (2026-12-19, Test `notepadpp_parts` 64/32 Bit):**
  `ToolbarWindow32` (TB_BUTTONSTRUCTSIZE, TB_ADDBUTTONS/INSERTBUTTON A/W, TB_DELETEBUTTON,
  TB_BUTTONCOUNT, TB_COMMANDTOINDEX, TB_GETBUTTON, TB_GETITEMRECT, TB_GET/SETSTATE,
  TB_ENABLE/CHECK/PRESS/HIDEBUTTON, TB_IS*, TB_GET/SETBUTTONINFO A/W, TB_ADDBITMAP, TB_ADDSTRING,
  TB_SET/GETIMAGELIST inkl. Hot/Disabled/Pressed, TB_SETBITMAPSIZE/BUTTONSIZE, TB_AUTOSIZE,
  TB_GETMAXSIZE, TB_SET/GETEXTENDEDSTYLE, TB_GETRECT, TB_HITTEST, Klick → WM_COMMAND,
  BTNS_DROPDOWN → TBN_DROPDOWN, CCS-Ausrichtung am Elternfenster), `ReBarWindow32`
  (RB_INSERT/SET/GETBANDINFO A/W, RB_DELETEBAND, RB_GETBANDCOUNT, RB_IDTOINDEX, RB_GETBARHEIGHT,
  RB_GETRECT, RB_SHOWBAND, RB_SETBARINFO, Bänder nehmen ihr Kindfenster auf, RBN_HEIGHTCHANGE,
  WM_COMMAND/WM_NOTIFY gehen ans Elternfenster). **user32:** WM_PRINT (PRF_CHECKVISIBLE,
  PRF_ERASEBKGND, PRF_CLIENT) in DefWindowProc, WM_PRINTCLIENT für alle eingebauten
  Steuerelemente (zeichnen in den übergebenen DC – nötig für Notepad++' Doppelpuffer-Unterklasse),
  WM_ERASEBKGND füllt den übergebenen DC; Z-Reihenfolge der Kindfenster wie Windows (neues Kind
  unten, SetWindowPos mit HWND_TOP/HWND_BOTTOM/Nachfolger, BringWindowToTop; Zeichnen,
  Mausziel, GetWindow und ChildWindowFromPoint folgen ihr); CW_USEDEFAULT bei Kindfenstern ergibt
  Position 0,0 und Mindestgröße 1×1. **comctl32:** ImageList_GetImageInfo. 32-Bit: NMTOOLBAR
  wird für TBN_DROPDOWN/TBN_GETBUTTONINFO/TBN_BEGINDRAG/TBN_ENDDRAG umgesetzt.
- **Datei-Dialoge über COM (2026-12-19, Tests `file_dialog_com_headless` und
  `file_dialog_com_in_compositor` 64/32 Bit):** CoCreateInstance für CLSID_FileOpenDialog und
  CLSID_FileSaveDialog mit IFileDialog/IFileOpenDialog/IFileSaveDialog (Show, SetFileTypes,
  Set/GetFileTypeIndex, Advise/Unadvise mit IFileDialogEvents: OnFileOk, OnFolderChanging,
  OnFolderChange, OnTypeChange; Set/GetOptions inkl. FOS_PICKFOLDERS, FOS_NOCHANGEDIR,
  FOS_FILEMUSTEXIST; SetFolder/SetDefaultFolder/GetFolder/GetCurrentSelection, SetFileName/
  GetFileName, SetTitle, SetOkButtonLabel, SetFileNameLabel, GetResult, GetResults,
  SetDefaultExtension, Close, SetSaveAsItem), IFileDialogCustomize (Zustand wird gespeichert),
  IOleWindow, IShellItem (GetDisplayName, GetParent, Compare, GetAttributes), IShellItemArray,
  IEnumShellItems; **shell32:** SHCreateItemFromParsingName. Der Speichern-Dialog ignoriert
  FOS_FILEMUSTEXIST wie Windows. **user32:** TranslateMessage verliert keine Zeichen mehr, wenn
  dieselbe Taste innerhalb einer Millisekunde zweimal kommt.
- **Suchen-Dialog von Notepad++ (2026-12-19, Test `notepadpp_parts` Abschnitt „suchdialog“,
  64/32 Bit):** `msctls_trackbar32` (TBM_GET/SETPOS, TBM_SETPOSNOTIFY, TBM_SETRANGE/-MIN/-MAX,
  TBM_GETRANGEMIN/MAX, TBM_SET/GETPAGESIZE, TBM_SET/GETLINESIZE, TBM_SETTIC, TBM_GETTIC,
  TBM_GETPTICS, TBM_GETTICPOS, TBM_GETNUMTICS, TBM_SETTICFREQ, TBM_CLEARTICS, TBM_SETSEL/-START/
  -END, TBM_GETSELSTART/END, TBM_CLEARSEL, TBM_GETTHUMBRECT, TBM_GETCHANNELRECT,
  TBM_SET/GETTHUMBLENGTH, TBM_SET/GETBUDDY mit Platzierung, TBM_SET/GETTOOLTIPS, TBM_SETTIPSIDE;
  Maus und Tastatur mit WM_HSCROLL/WM_VSCROLL und TB_*-Codes). **user32:** GetComboBoxInfo.
  **gdi32/msimg32:** GdiAlphaBlend und AlphaBlend (konstante Deckkraft und vormultipliziertes
  ARGB, gestreckt). Notepad++ öffnet damit den Suchen-Dialog und findet Text.
- **Inno Setup 5 und WinMerge-Start (2026-12-19, Test `winmerge_parts` 64/32 Bit):**
  **kernel32:** MultiByteToWideChar/WideCharToMultiByte für die Codepages 1252 (Windows Latin 1)
  und 28591 (ISO 8859-1) mit Ersatzzeichen und lpUsedDefaultChar; IsBadReadPtr, IsBadWritePtr,
  IsBadCodePtr, IsBadStringPtrA/W (über den Speicherzustand); SetDllDirectoryA/W,
  GetDllDirectoryW, AddDllDirectory, RemoveDllDirectory; x86: InterlockedIncrement/-Decrement/
  -Exchange/-ExchangeAdd/-CompareExchange. VirtualAlloc mit Wunschadresse liefert NULL, wenn der
  Kernel eine andere Adresse vergibt. **user32:** GetKeyboardType. **gdi32:**
  GetTextExtentPointA/W als eigene Funktionen (32-Bit-Signatur). **shell32:** ExtractIconA/W,
  ExtractIconExA/W (.exe/.dll über RT_GROUP_ICON, .ico-Dateien), Set-/
  GetCurrentProcessExplicitAppUserModelID.
- **WinMerge startet (2026-12-19, Test `winmerge_start` 64/32 Bit):** **gdiplus (neu, eigene
  Umsetzung):** GdiplusStartup/-Shutdown (mit NotificationHook/-Unhook), GdipAlloc/GdipFree;
  Bitmaps: GdipCreateBitmapFromScan0, -FromHBITMAP, -FromFile, -FromStream (PNG, BMP),
  GdipCloneImage, GdipCloneBitmapAreaI, GdipDisposeImage, GdipGetImageWidth/-Height/
  -PixelFormat, GdipGetImagePaletteSize/-Palette, GdipBitmapLockBits/-UnlockBits (24RGB, 32RGB,
  32ARGB, 32PARGB), GdipGetImageEncodersSize/-Encoders (PNG, BMP), GdipSaveImageToStream;
  Zeichnen: GdipCreateFromHDC, GdipGetImageGraphicsContext, GdipDeleteGraphics,
  GdipSetSmoothingMode/-InterpolationMode/-PixelOffsetMode/-CompositingMode, GdipCreatePen1,
  GdipDeletePen, GdipCreateSolidFill, GdipCloneBrush, GdipDeleteBrush, GdipCreatePath,
  GdipDeletePath, GdipAddPathLineI/-BezierI/-ArcI, GdipStartPathFigure, GdipClosePathFigure,
  GdipDrawLine(I), GdipDrawLinesI, GdipDrawBezierI, GdipFillRectangleI, GdipFillPath,
  GdipDrawPath, GdipDrawImageI, GdipDrawImageRectI, GdipDrawImageRectRectI (KI-PE-030).
  **user32:** MDI – Klasse `mdiclient` (WM_MDICREATE/-DESTROY/-ACTIVATE/-GETACTIVE/-NEXT/
  -SETMENU/-REFRESHMENU, Fenstermenü-Befehle), DefFrameProcA/W, DefMDIChildProcA/W,
  CreateMDIWindowA/W, TranslateMDISysAccel (KI-PE-032); GetProcessWindowStation,
  GetThreadDesktop, OpenInputDesktop, OpenDesktopW, CloseDesktop, SwitchDesktop,
  SetThreadDesktop, CloseWindowStation, GetUserObjectInformationW (UOI_FLAGS/-NAME/-TYPE/
  -USER_SID-Länge). **kernel32:** CreateActCtxA/W, AddRefActCtx, ReleaseActCtx, ActivateActCtx,
  DeactivateActCtx, GetCurrentActCtx, QueryActCtxW (Klassen 1, 2, 3 und 5, auch für Module),
  FindActCtxSectionStringW (KI-PE-031); GetProfileIntA/W, GetProfileStringA/W,
  WriteProfileStringA/W (C:\Windows\win.ini); GetThreadTimes; GetCompressedFileSizeA/W;
  GetSystemTimePreciseAsFileTime. LoadLibrary mit relativem Pfad samt Ordner
  (`darkmodelib\darkmode.dll`) sucht in allen Suchordnern. **gdi32:** GetCharWidthA/W,
  GetCharWidth32A/W. **shlwapi:** SHCreateMemStream (auch Ordinalzahl 12, IStream im Speicher).
  **advapi32:** SystemFunction036 (RtlGenRandom). **ole32:** CoRegisterMessageFilter.
  **oleaut32:** LoadTypeLib/-Ex, LoadRegTypeLib (Fehler TYPE_E_CANTLOADLIBRARY, KI-PE-031).
  **comctl32 (Werkzeugleiste):** TB_GETBUTTON liefert bei Text-Knöpfen einen Zeiger auf die
  eigene Kopie, die beim Wiedereinfügen (auch TB_INSERTBUTTONA, wie MFC es tut) erkannt wird;
  Knöpfe mit I_IMAGENONE bekommen in TBSTYLE_LIST keinen Bildplatz; „&“ in Knopftexten ist
  Zugriffstasten-Präfix. Damit zeigt die WinMerge-Menüleiste ihre Einträge.
- **WinMerge vergleicht Dateien (2026-12-19, Test `winmerge_start` Abschnitt „vergleich“, 64/32
  Bit):** **shlwapi** (auch über shell32): StrSpnA/W, StrCSpnA/W, StrCSpnIA/W, StrPBrkA/W,
  StrChrA/W, StrChrIA/W, StrRChrA/W, StrRChrIA/W, StrStrA/W, StrCmpW, StrCmpCA/W, StrCmpNA/W,
  StrCmpNCA/W, StrCmpICA/W, StrCmpNICA/W, StrIsIntlEqualA/W, StrToIntA/W, StrToIntExA/W
  (STIF_SUPPORT_HEX), StrTrimA/W, StrCpyW, StrCpyNW, StrCatW, StrCatBuffA/W, StrDupA/W,
  PathCompactPathA/W (Pixelbreite mit der Schrift des DC). **oleaut32:** SystemTimeToVariantTime,
  VariantTimeToSystemTime (auch Ordinalzahlen 184/185). **ole32:** CoLockObjectExternal.
  **shell32:** SHAddToRecentDocs (→ `recently-used.xbel` des Linux-Desktops, KI-PE-034), SHGetSettings (liest die
  Ansichtseinstellungen des Explorers aus der Registry).
  **user32:** Fenster dürfen 0×0 Pixel Clientfläche haben (MFC CSplitterWnd rechnet sonst ohne
  Spalten-/Zeilentabelle); Kindfenster werden an der Clientfläche des Elternfensters
  abgeschnitten; maximierte MDI-Kinder mit Rahmen decken den MDI-Client ganz ab.
  SetWindowPos/MoveWindow/DeferWindowPos senden WM_WINDOWPOSCHANGING (Programm darf Lage,
  Größe, Flags ändern; SWP_NOSENDCHANGING) und WM_WINDOWPOSCHANGED; WM_SIZE/WM_MOVE erzeugt
  erst DefWindowProc daraus (SWP_NOCLIENTSIZE/-MOVE, wie unter Windows).
- **WinSCP-Hauptfenster (2026-12-19, Test `netz_und_shell` 64/32 Bit):** WinSCP zeigt Hauptfenster
  (Commander-Ansicht, TBX-Werkzeugleisten, Menüs) und den Anmeldedialog. Neu: **kernel32:**
  FindFirstChangeNotificationA/W, FindNextChangeNotification, FindCloseChangeNotification
  (inotify). **user32:** RegisterDeviceNotificationA/W, UnregisterDeviceNotification (ohne
  Ereignisse, KI-PE-046); COMBOBOX mit CBS_OWNERDRAWFIXED/-VARIABLE (WM_MEASUREITEM für Feld und
  Einträge, WM_DRAWITEM mit ODS_COMBOBOXEDIT, Liste vom Besitzer gezeichnet, CB_GET/SETITEMHEIGHT);
  BeginPaint schickt WM_ERASEBKGND jetzt mit dem Zeichen-DC und beschneidet ihn auf den ungültigen
  Bereich (VCL/TBX zeichnen den Hintergrund selbst in diesen DC). **gdi32:** CreateDIBitmap.
  **shell32:** Shell_NotifyIconA/W (scheitert mangels Infobereich, KI-PE-047).
- **WinSCP 6.7.2 (2026-12-19, Test `netz_und_shell` 64/32 Bit):** Installer (Inno Setup,
  32 Bit) läuft über nocta-winget durch („Installation process succeeded“), WinSCP startet bis
  zu eigenen Dialogen. Neu: **ws2_32/wsock32** (`win/ws2_32.rs`): WSAStartup/Cleanup,
  WSAGet/SetLastError, socket, WSASocketA/W, closesocket, bind, listen, accept, connect (nicht
  blockierend → WSAEWOULDBLOCK), send, sendto, recv, recvfrom, shutdown, getsockname,
  getpeername, set-/getsockopt (SOL_SOCKET, IPPROTO_TCP/IP/IPV6), ioctlsocket (FIONBIO, FIONREAD,
  SIOCATMARK), WSAIoctl (dieselben + SIO_KEEPALIVE_VALS), WSASend/WSARecv (ohne OVERLAPPED),
  select, __WSAFDIsSet, WSAAsyncSelect, WSAEventSelect, WSAEnumNetworkEvents, WSACreate-/Close-/
  Set-/ResetEvent, WSAWaitForMultipleEvents, getaddrinfo, GetAddrInfoW, freeaddrinfo,
  FreeAddrInfoW, getnameinfo, GetNameInfoW, gethostname, GetHostNameW, gethostbyname, inet_addr,
  inet_ntoa, inet_pton/InetPtonA/W, inet_ntop/InetNtopA/W, WSAAddressToStringA/W, htons, ntohs,
  htonl, ntohl, Ordinalzahlen der Winsock-1.1-Exporte. **advapi32:** CryptAcquireContextA/W,
  CryptReleaseContext, CryptContextAddRef, CryptGenRandom. **crypt32/dpapi:**
  CryptStringToBinaryA/W, CryptBinaryToStringA/W, CryptProtectMemory, CryptUnprotectMemory.
  **ole32:** CLSIDFromProgID(Ex), StringFromGUID2, StringFromCLSID, StringFromIID. **kernel32:**
  SetHandleCount, CreateToolhelp32Snapshot, Process32First/Next(W), Module32First/Next(W),
  Thread32First/Next, K32GetModuleFileNameExA/W, K32GetModuleBaseNameA/W, K32EnumProcesses,
  K32EnumProcessModules(Ex), K32GetModuleInformation, K32GetProcessMemoryInfo,
  K32EmptyWorkingSet, K32GetMappedFileNameA/W, K32EnumDeviceDrivers (alle auch ohne „K32“ in
  **psapi.dll**). **user32:** CharUpperBuffA, CharLowerBuffA. **gdi32:** GetNearestColor,
  SetPixelV. **shlwapi:** PathSkipRootA/W, StrRetToStrW, StrRetToBufA/W. **shell32:**
  SHGetDesktopFolder (IShellFolder: ParseDisplayName, EnumObjects, BindToObject, CompareIDs,
  GetAttributesOf, GetDisplayNameOf, SetNameOf; IEnumIDList), SHBindToParent,
  SHParseDisplayName, ILGetSize, ILGetNext, ILClone, ILCloneFirst, ILCombine, ILFindLastID,
  ILRemoveLastID, ILIsEqual, ILIsParent, ILFindChild, ILCreateFromPathA/W (PIDLs jetzt ein
  Eintrag je Pfadteil), SHGetFileInfoA, SHGetFileInfoW mit SHGFI_SYSICONINDEX/ICON/
  ICONLOCATION (System-Bildliste, auch 32-Bit-SHFILEINFO), SHGetImageList,
  SHChangeNotifyRegister/Deregister (Ordinal 2/4), SHChangeNotification_Lock/Unlock (644/645).
  **comctl32:** ImageList_Read, ImageList_Write. **msi:** MsiEnumRelatedProductsA/W
  (Ordinal 205), MsiEnumProductsA/W, MsiQueryProductStateA/W. **winmm:** PlaySoundA/W,
  sndPlaySoundA/W. **regsvr32.exe** eingebaut (CreateProcess startet nocta-run --regsvr32:
  DllRegisterServer/DllUnregisterServer). Überklassierte eingebaute Steuerelemente (VCL: eigene
  Klasse, CallWindowProc an die eingebaute Prozedur) bekommen in 32-Bit-Programmen jetzt die
  umgesetzten Strukturen (TCITEM, LVITEM, TVITEM …) und Benachrichtigungen.
- **WinMerge-Ordnervergleich (2026-12-19, Test `listview` 64/32 Bit):** **comctl32:**
  `SysListView32` neu (`user32/listview.rs`): Spalten liegen in einer echten Kopfzeile
  (LVM_GETHEADER, LVM_GET/SETCOLUMN A/W mit LVCF_FMT/WIDTH/TEXT/SUBITEM/IMAGE/ORDER,
  LVM_GET/SETCOLUMNORDERARRAY, LVN_COLUMNCLICK, Weiterreichen der HDN_*-Meldungen),
  LVS_OWNERDATA (LVM_SETITEMCOUNT, Zustände intern, LVN_ODCACHEHINT, LVN_ODSTATECHANGED,
  LVN_ODFINDITEM), LVN_GETDISPINFO A/W für LPSTR_TEXTCALLBACK, I_IMAGECALLBACK und virtuelle
  Elemente (LVIF_DI_SETITEM, LVIF_NORECOMPUTE), Bildlisten (LVSIL_NORMAL/SMALL/STATE, Symbole in
  der ersten Spalte, Einzug), LVS_EX_CHECKBOXES (Klick und Leertaste), LVM_SORTITEMS/-EX
  (stabil, auch bei widersprüchlichen Vergleichen), LVM_FINDITEM A/W (LVFI_PARAM/STRING/PARTIAL/
  WRAP), Tastatursuche, LVM_HITTEST/SUBITEMHITTEST, LVM_GETITEMRECT/GETSUBITEMRECT/
  GETITEMPOSITION, LVM_GET/SETSELECTIONMARK, LVM_GET/SETVIEW, LVM_ISITEMVISIBLE,
  LVM_GETSTRINGWIDTH, LVM_SET/GETCALLBACKMASK, LVM_SET/GETUNICODEFORMAT, WM_NOTIFYFORMAT,
  waagerechter Bildlauf, Mehrfachauswahl mit Umschalt/Strg, LVN_ITEMCHANGING, LVN_INSERTITEM,
  LVN_DELETEITEM/DELETEALLITEMS (auch beim Zerstören), LVN_KEYDOWN, LVN_ITEMACTIVATE,
  NM_RETURN, NM_SETFOCUS/KILLFOCUS, NMITEMACTIVATE mit Unterelement und Tasten,
  LVS_OWNERDRAWFIXED (WM_MEASUREITEM/WM_DRAWITEM mit ODT_LISTVIEW). Gruppen, Kacheln,
  Bearbeiten melden einen Fehler (KI-PE-013). `SysHeader32` neu (`user32/header.rs`):
  HDM_GETITEMCOUNT, INSERTITEM/GETITEM/SETITEM A/W (HDI_WIDTH/TEXT/FORMAT/LPARAM/IMAGE/BITMAP/
  ORDER), DELETEITEM, LAYOUT, HITTEST, GETITEMRECT, SET/GETIMAGELIST, ORDERTOINDEX,
  GET/SETORDERARRAY, SET/GETUNICODEFORMAT; Ausrichtung, Bild und Sortierpfeil (HDF_SORTUP/
  -DOWN); Klick (HDS_BUTTONS → HDN_ITEMCLICK), Doppelklick, Breite ziehen am Trenner
  (HDN_BEGINTRACK/ITEMCHANGING/ITEMCHANGED/ENDTRACK), HDN_DIVIDERDBLCLICK, NM_RCLICK. Für
  32-Bit-Programme werden LVITEM (mit iIndent), LVCOLUMN (mit iImage/iOrder), LVFINDINFO,
  HDITEM, HDLAYOUT, NMLVDISPINFO, NMLVCACHEHINT, NMLVODSTATECHANGE, NMLVKEYDOWN, NMLVFINDITEM
  und NMHEADER umgesetzt. **propsys.dll (neu, KI-PE-035):** PSGetPropertyKeyFromName,
  PSGetNameFromPropertyKey, PSGetPropertyDescription, PSGetPropertyDescriptionByName,
  PSEnumeratePropertyDescriptions (IPropertyDescription, IPropertyDescriptionList),
  PSFormatForDisplayAlloc, PropVariantCompareEx, InitPropVariantFromBuffer. **shlwapi:**
  StrCmpLogicalW. **gdi32:** CreateDCA/W, CreateICA/W (nur Bildschirm, KI-PE-036).
  **user32:** WM_LBUTTONDBLCLK/RBUTTONDBLCLK/MBUTTONDBLCLK für Klassen mit CS_DBLCLKS
  (GetDoubleClickTime, ±2 Pixel); DefWindowProc macht aus WM_RBUTTONUP ein WM_CONTEXTMENU und
  reicht es von Kind- an Elternfenster weiter.
- **32-Bit-Ausnahmen (2026-12-19):** `__CxxFrameHandler3` und `RtlUnwind` bekamen in 32 Bit die
  Signatur ihrer 64-Bit-Fassung mit `u64`-Argumenten und lasen dadurch falsche Stapelplätze
  (Kontext zeigte auf Zufallsdaten, nach `catch` konnte das Trap-Flag gesetzt sein). Behoben;
  ein Unit-Test prüft jetzt, dass alle 32-Bit-Ersatzfunktionen nur Wortargumente haben.

- **Echte Visual-Studio-Programme (2026-12-24, Tests `overlapped_io`, `runtime_services`,
  C++-Ausnahmen, 64/32 Bit):** neue Funktionen je DLL:
  - **C-Laufzeit (ucrtbase, api-ms-win-crt-*, msvcrt):** strcpy_s, strcat_s, strncpy_s, strncat_s,
    wcscpy_s, wcscat_s, wcsncpy_s, wcsncat_s, memcpy_s, memmove_s, strnlen, wcsnlen, strcspn,
    strspn, wcscspn, wcsspn, strpbrk, wcspbrk, _stricmp, _strnicmp, _memicmp, strcoll, wcscoll,
    strxfrm, wcsxfrm, strtok_s, wcstok_s, strtok, _wcsdup, _strlwr, _strupr, _wcslwr, _wcsupr,
    iswctype, iswalnum, iswupper, iswlower, iswpunct, iswprint, iswxdigit, iswcntrl, wcstombs,
    mbstowcs, wcstombs_s, mbstowcs_s, mbtowc, mbrtowc, wctomb, wcrtomb, btowc, wcstol, wcstoul,
    wcstoll, wcstoull, wcstod, wcstof, _wtoi, _wtoi64, _wtof, _itoa_s, _itow_s, _i64toa_s,
    _i64tow_s, _ui64toa_s, _ui64tow_s, _ultoa_s, _ultow_s, qsort, qsort_s, bsearch, rand, srand,
    rand_s, _aligned_malloc, _aligned_free, _aligned_msize, _aligned_realloc, _msize, _recalloc,
    _set_new_handler, _callnewh, _invoke_watson, _wassert, _assert, perror, strerror_s,
    _set_abort_behavior, _set_error_mode, _getpid, _set_errno, _get_errno, __doserrno,
    _get_wide_winmain_command_line, _get_narrow_winmain_command_line, system, _putenv_s,
    _wputenv_s, _wputenv, _wgetenv, getenv_s, _wgetenv_s, _dupenv_s, _wdupenv_s, _ftime64,
    _ftime64_s, strncat, _time64, _time32, _localtime64, _gmtime64, _localtime64_s, _gmtime64_s,
    _localtime32, _gmtime32, _mktime64, _mktime32, _mkgmtime64, _difftime64, clock, _ctime64_s,
    _ctime64, asctime_s, asctime, strftime, wcsftime, _strftime_l, _Strftime, _Wcsftime, _Getdays,
    _Getmonths, _W_Getdays, _W_Getmonths, _Gettnames, _W_Gettnames, _get_timezone, _get_daylight,
    _get_dstbias, _lock_locales, _unlock_locales, ___lc_collate_cp_func, ___lc_locale_name_func,
    __pctype_func, _dclass, _fdclass, _dtest, _fdtest, _dsign, _fdsign, _dpcomp, nexttoward,
    ilogb, scalbln, scalbn, _open, _wopen, _sopen, _wsopen, _sopen_s, _wsopen_s, _close, _write,
    _lseeki64, _lseek, _telli64, _filelengthi64, _chsize_s, _chsize, _commit, _dup, _dup2,
    _setmode, _open_osfhandle, _pipe, _stat64, _stat64i32, _stat32, _wstat64, _wstat64i32,
    _wstat32, _fstat64, _fstat64i32, _fstat32, _access, _waccess, _waccess_s, _access_s, _chmod,
    _wchmod, _umask, _mkdir, _wmkdir, _rmdir, _wrmdir, _chdir, _wchdir, _utime64, _wutime64,
    _locking, _wunlink, _wrename, _getcwd, _wgetcwd, _fullpath, _wfullpath, _getdrive,
    _splitpath_s, _wsplitpath_s, _splitpath, _wsplitpath, _makepath_s, _wmakepath_s, fopen_s,
    _wfopen_s, _fsopen, _wfsopen, _fdopen, _wfdopen, freopen, _wfreopen, freopen_s, _wfreopen_s,
    fgetpos, fsetpos, _get_stream_buffer_pointers, _lock_file, _unlock_file, fputws, fputwc,
    fgetwc, fgetws, _setmaxstdio, _getmaxstdio, _flushall, _wremove, _popen, _wpopen, _pclose,
    __stdio_common_vswprintf, __stdio_common_vsnprintf_s, __stdio_common_vsnwprintf_s,
    __stdio_common_vswprintf_s, _wsetlocale, setbuf.
  - **vcruntime140, vcruntime140_1, msvcp-Grundlage:** __std_exception_copy,
    __std_exception_destroy, __std_type_info_compare, __std_type_info_hash, __std_type_info_name,
    __RTDynamicCast, __RTtypeid, __RTCastToVoid, __uncaught_exceptions, __uncaught_exception,
    __processing_throw, _set_purecall_handler, _get_purecall_handler, _set_se_translator,
    __CxxFrameHandler4 (FH4 für 64 Bit; verschachtelte catch-Blöcke auch mit FH3).
  - **Überlappte E/A, Completion Ports, benannte Pipes (kernel32, D-060):** RtlNtStatusToDosError,
    GetOverlappedResult, GetOverlappedResultEx, CancelIoEx, ReadFileEx, WriteFileEx,
    CreateIoCompletionPort, PostQueuedCompletionStatus, GetQueuedCompletionStatus,
    GetQueuedCompletionStatusEx, SetFileCompletionNotificationModes, CreateNamedPipeW,
    CreateNamedPipeA, ConnectNamedPipe, DisconnectNamedPipe, WaitNamedPipeW, WaitNamedPipeA,
    SetNamedPipeHandleState, GetNamedPipeHandleStateW, GetNamedPipeInfo,
    GetNamedPipeClientProcessId, GetNamedPipeServerProcessId, PeekNamedPipe, TransactNamedPipe,
    ReadDirectoryChangesW.
  - **ntdll:** NtCreateFile, NtOpenFile, NtCreateNamedPipeFile, NtQueryInformationFile,
    NtSetInformationFile, NtQueryVolumeInformationFile, NtQueryDirectoryFile,
    NtQuerySystemInformation, NtQueryInformationProcess, RtlGetVersion, NtDeviceIoControlFile,
    NtCancelIoFileEx, NtClose.
  - **kernel32, Rest:** GetCurrentThreadStackLimits, CreateFile2, SetHandleInformation,
    GetHandleInformation, LockFileEx, UnlockFileEx, LockFile, UnlockFile,
    SetFileInformationByHandle, CreateSymbolicLinkW, CreateSymbolicLinkA, GetVolumePathNameW,
    GetVolumePathNameA, QueryDosDeviceW, GetBinaryTypeW, CreateDirectoryExW,
    NeedCurrentDirectoryForExePathW, GetActiveProcessorCount, GetActiveProcessorGroupCount,
    GetCurrentProcessorNumber, GetCurrentProcessorNumberEx, SetThreadStackGuarantee, VirtualLock,
    VirtualUnlock, HeapCompact, HeapValidate, HeapSetInformation, HeapQueryInformation,
    GetProcessIoCounters, QueryThreadCycleTime, GetUserProfileDirectoryW, ProcessPrng,
    QueueUserWorkItem, RegisterWaitForSingleObject, UnregisterWaitEx, UnregisterWait,
    WaitOnAddress, WakeByAddressAll, WakeByAddressSingle, RtlAddFunctionTable,
    RtlDeleteFunctionTable, RtlAddGrowableFunctionTable, RtlGrowFunctionTable,
    RtlDeleteGrowableFunctionTable, SetConsoleCursorPosition, GetConsoleCursorInfo,
    SetConsoleCursorInfo, FillConsoleOutputCharacterW, FillConsoleOutputAttribute,
    GetLargestConsoleWindowSize, SetConsoleScreenBufferSize, GenerateConsoleCtrlEvent, DebugBreak,
    GetDynamicTimeZoneInformation, GetVolumeInformationA, NtReadFile, NtWriteFile,
    RtlGetLastNtStatus, InitializeProcThreadAttributeList, UpdateProcThreadAttribute,
    DeleteProcThreadAttributeList, ReadProcessMemory, WriteProcessMemory, FlushInstructionCache,
    CancelSynchronousIo, Beep, CopyFile2, GetUserGeoID, GetUserDefaultGeoName, WriteConsoleOutputW, WriteConsoleOutputA,
    _wspawnv, _wspawnve, _wexecv, _wexecve, _cwait, _wsystem, raise, _seh_filter_dll, _heapmin,
    __fpe_flt_rounds, _set_thread_local_invalid_parameter_handler, _wcsrev, _lrotl, _lrotr,
    __sys_nerr, __sys_errlist, CreateJobObjectW, CreateJobObjectA, AssignProcessToJobObject,
    TerminateJobObject, IsProcessInJob, SetInformationJobObject, QueryInformationJobObject,
    ConvertThreadToFiber, ConvertThreadToFiberEx, ConvertFiberToThread, IsThreadAFiber,
    CreateFiber, CreateFiberEx, SwitchToFiber, DeleteFiber, GetLogicalProcessorInformation,
    GetLogicalProcessorInformationEx, SleepEx, QueueUserAPC, OpenThread, _beginthread, _endthread,
    RtlCaptureStackBackTrace, ResolveLocaleName, CharPrevExA (Fasern nur in 64 Bit).
  - **Konsoleneingabe:** ReadConsoleInputW, ReadConsoleInputA, PeekConsoleInputW,
    PeekConsoleInputA, WriteConsoleInputW, _getch, _getwch, _getche, _getwche, _putch, _putwch,
    _ungetch, _ungetwch, _kbhit.
  - **ws2_32:** WSASendTo, WSARecvFrom, WSAGetOverlappedResult, AcceptEx, GetAcceptExSockaddrs,
    ConnectEx, DisconnectEx, TransmitFile, WSAPoll, WSAStringToAddressW, WSAConnect,
    getservbyname, getservbyport, getprotobyname, getprotobynumber, gethostbyaddr.
  - **iphlpapi:** GetAdaptersAddresses, if_nametoindex, if_indextoname,
    ConvertInterfaceIndexToLuid, ConvertInterfaceLuidToIndex, ConvertInterfaceLuidToNameW,
    GetBestRoute2, NotifyIpInterfaceChange, CancelMibChangeNotify2.
  - **crypt32 und advapi32-Kryptografie:** CertOpenSystemStoreW, CertOpenSystemStoreA,
    CertOpenStore, CertAddStoreToCollection, CertEnumCRLsInStore, CertFreeCRLContext,
    CertCloseStore, CertEnumCertificatesInStore, CertDuplicateCertificateContext,
    CertFreeCertificateContext, CertGetCertificateContextProperty, CertGetEnhancedKeyUsage,
    CryptCreateHash, CryptHashData, CryptGetHashParam, CryptDuplicateHash, CryptDestroyHash
    (Speicher ROOT/CA aus den Zertifikaten des Systems).
  - **secur32, sspicli:** InitSecurityInterfaceA/W, EnumerateSecurityPackagesA/W,
    QuerySecurityPackageInfoA/W, AcquireCredentialsHandleA/W, FreeCredentialsHandle,
    InitializeSecurityContextA/W, DeleteSecurityContext, ApplyControlToken, QueryContextAttributesA/W,
    EncryptMessage, DecryptMessage, FreeContextBuffer (Schannel als Client, D-075, KI-PE-048; Test
    `tests/pe/schannel.c`).
  - **advapi32, eventing:** RegConnectRegistryW, RegLoadKeyW, RegSaveKeyW,
    RegNotifyChangeKeyValue, CopySid, GetSidIdentifierAuthority, GetSidSubAuthorityCount,
    GetSidSubAuthority, LsaNtStatusToWinError, EventRegister, EventUnregister,
    EventSetInformation, EventWriteTransfer, RegisterEventSourceW, DeregisterEventSource,
    ReportEventW
    (Registry-Sicherung und -Überwachung melden nur einen Fehler, KI-PE-010).
  - **rpcrt4 (neu):** UuidCreate, UuidCreateSequential, UuidCreateNil, UuidToStringA,
    UuidToStringW, UuidFromStringA, UuidFromStringW, RpcStringFreeA, RpcStringFreeW, UuidCompare,
    UuidEqual, UuidIsNil.
  - **dbghelp:** SymInitialize, SymInitializeW, SymCleanup, SymSetOptions, SymGetOptions,
    SymFromAddr, SymFromAddrW, SymGetLineFromAddr64, SymGetLineFromAddrW64, SymGetModuleBase64,
    SymRefreshModuleList.
  - **api-ms-win-core-path:** PathCchCanonicalizeEx, PathCchCanonicalize, PathCchCombineEx,
    PathCchCombine, PathCchAppendEx, PathCchAppend, PathCchSkipRoot, PathCchIsRoot,
    PathCchRemoveFileSpec, PathCchRemoveBackslash, PathCchAddBackslash, PathCchStripPrefix.
  - **ole32, oleaut32, shell32, winmm:** CoInitializeSecurity, SetErrorInfo, GetErrorInfo,
    ShellExecuteA, timeGetTime, timeBeginPeriod, timeEndPeriod.

- **Eingabeaufforderung (2026-12-24, D-061, Tests `batch_language`, `cmd_from_programs` 64/32 Bit):**
  `cmd.exe` mit /c /k /s /q /v und Stapeldateien (.bat, .cmd): Variablen mit Teilstrings und
  Ersetzen, `%~dp0`-Zusätze, verzögerte Ersetzung, setlocal, if/else, for (auch /d /f /l /r),
  call, goto, shift, exit /b, set /a und /p, Pipes, Umleitungen, &&, ||, Klammern. Befehle: cd,
  cls, copy, date /t, del, dir, echo, md, mklink, move, path, pause, popd, prompt, pushd, rd, ren,
  start, time /t, title, type, ver, vol. Dazu als eigene Programme in System32: attrib, chcp,
  choice, find, findstr, hostname, more, schtasks, sort, taskkill, timeout, where, whoami, xcopy.
  `system`, `_wsystem`, `_popen` und CreateProcess auf Stapeldateien laufen darüber.

- **Vulkan (2026-12-24, D-065, Test `vulkan_window`):** **vulkan-1.dll (neu):** alle Funktionen des
  Linux-Treibers über vkGetInstanceProcAddr und vkGetDeviceProcAddr, die Kernfunktionen bis 1.3
  auch als direkter Import. Eigene Fassungen: vkCreateWin32SurfaceKHR,
  vkGetPhysicalDeviceWin32PresentationSupportKHR, vkDestroySurfaceKHR,
  vkGetPhysicalDeviceSurfaceCapabilitiesKHR (auch 2KHR), vkCreateInstance,
  vkEnumerateInstanceExtensionProperties. Nur 64 Bit (KI-PE-051).

- **Moderne Oberflächen (2026-12-24, Tests `certificate_chains`, `display_keyboard_and_internal_paint`,
  `directwrite_fonts`, 64/32 Bit):**
  - **crypt32 (D-066):** CertCreateCertificateChainEngine, CertFreeCertificateChainEngine,
    CertGetCertificateChain, CertDuplicateCertificateChain, CertFreeCertificateChain,
    CertVerifyCertificateChainPolicy (BASE, SSL), CertCreateCertificateContext,
    CertAddEncodedCertificateToStore, CertSetCertificateContextProperty.
  - **dwrite.dll (neu):** DWriteCreateFactory mit Systemschriften, Schriftdateien, Maßen, Ersatzschrift
    und GDI-Übergang (Grenzen: KI-PE-054).
  - **user32, Bildschirme:** EnumDisplayDevices, EnumDisplaySettings(Ex), ChangeDisplaySettings(Ex) je A/W,
    GetDisplayConfigBufferSizes, QueryDisplayConfig, DisplayConfigGetDeviceInfo; Größe und Lage aller
    Bildschirme aus der Sitzung.
  - **user32, Tastatur und Maus:** ToUnicode(Ex), VkKeyScan(Ex)A/W, MapVirtualKeyExA nach der Belegung der
    Sitzung; GetClipCursor, ClipCursor, GetPhysicalCursorPos, WindowFromPhysicalPoint, InvalidateRgn,
    RedrawWindow mit RDW_INTERNALPAINT; RegisterRawInputDevices (lehnt ab, KI-PE-052).
  - **gdi32:** GetFontData, GetBitmapBits, SetBitmapBits, GetICMProfileW.
  - **ole32, advapi32, kernel32:** CoCreateGuid, CoFileTimeNow, CoIncrementMTAUsage, CoDecrementMTAUsage, PropVariantClear,
    ImpersonateAnonymousToken (lehnt ab), RevertToSelf, SetThreadErrorMode, GetThreadErrorMode,
    K32GetPerformanceInfo.
  - **Vorhanden, melden aber „gibt es nicht“ (KI-PE-053):** CreateDXGIFactory/1/2, D3D11CreateDevice,
    Uia-Funktionen, WcsGetDefaultColorProfile(Size). Dazu RoInitialize,
    RoUninitialize, RoOriginateErrorW, WcsGetUsePerUserProfiles, GetColorDirectoryW.

- **Für Browser und Electron (2026-12-24, D-069, D-070), 64 und 32 Bit:**
  - **advapi32:** BuildExplicitAccessWithNameW, BuildTrusteeWithSidW, GetAce, GetNamedSecurityInfoW,
    BuildSecurityDescriptorW, GetSecurityInfo, MapGenericMask, SetEntriesInAclW, SetNamedSecurityInfoW, SetSecurityInfo.
  - **combase, ole32:** RoActivateInstance, WindowsCreateString, WindowsCreateStringReference,
    WindowsDeleteString, WindowsDuplicateString, WindowsGetStringLen, WindowsGetStringRawBuffer,
    WindowsIsStringEmpty.
  - **crypt32, dpapi:** CertAddCertificateContextToStore, CertCompareCertificateName, CertControlStore,
    CertFindCertificateInStore, CertFindChainInStore, CertGetIntendedKeyUsage, CertGetNameStringW,
    CertVerifyTimeValidity, CryptAcquireCertificatePrivateKey, CryptMsgClose, CryptMsgGetParam,
    CryptProtectData, CryptQueryObject, CryptUnprotectData, CryptVerifyCertificateSignatureEx.
  - **dwmapi:** DwmEnableBlurBehindWindow, DwmGetCompositionTimingInfo.
  - **gdi32:** ChoosePixelFormat, DescribePixelFormat, GetArcDirection, GetCurrentObject, GetGraphicsMode,
    GetPixelFormat, GetWorldTransform, ModifyWorldTransform, CombineTransform, SetArcDirection, SetGraphicsMode,
    SetPixelFormat, SetWorldTransform, SwapBuffers.
  - **iphlpapi:** CancelIPChangeNotify, GetInterfaceInfo, IpReleaseAddress, IpRenewAddress,
    NotifyAddrChange.
  - **kernel32:** CheckRemoteDebuggerPresent, CompareObjectHandles, CreateRemoteThread,
    CreateRemoteThreadEx, DiscardVirtualMemory, EnumSystemLocalesEx, GetCurrentPackageFamilyName,
    GetCurrentPackageFullName, GetMaximumProcessorCount, GetMaximumProcessorGroupCount,
    GetPackageFamilyName, GetProcessHandleCount, GetProcessHeaps, GetProcessInformation,
    GetProcessMitigationPolicy, GetSystemDefaultLocaleName, GetSystemPowerStatus, GetThreadDescription,
    GetThreadInformation, GetThreadPriorityBoost, GetUserDefaultLocaleName, HeapLock, HeapUnlock, HeapWalk,
    IsValidLocaleName, PowerClearRequest, PowerCreateRequest, PowerSetRequest, PrefetchVirtualMemory,
    QueryProcessCycleTime, QueryUnbiasedInterruptTime, QueryUnbiasedInterruptTimePrecise,
    SetProcessInformation, SetProcessMitigationPolicy, SetProcessShutdownParameters, SetThreadDescription,
    SetThreadInformation, SetThreadPriorityBoost, VirtualAllocEx, VirtualFreeEx, VirtualProtectEx,
    WerRegisterRuntimeExceptionModule, WerUnregisterRuntimeExceptionModule.
  - **ntdll:** NtQueryObject, NtQuerySection. NtSuspendProcess und NtResumeProcess melden STATUS_NOT_SUPPORTED.
  - **powrprof:** CallNtPowerInformation, PowerDeterminePlatformRoleEx.
  - **shell32:** SHAppBarMessage, SHGetPropertyStoreForWindow.
  - **user32:** AllowSetForegroundWindow, CloseTouchInputHandle, CreateDesktopW, CreateWindowStationW,
    DefRawInputProc, EnableNonClientDpiScaling, GetCursorInfo, GetGuiResources, GetLastInputInfo,
    GetLayeredWindowAttributes, GetPointerDevice, GetPointerDevices, GetPointerPenInfo, GetPointerType,
    GetQueueStatus, GetRawInputData, GetRawInputDeviceInfoW, GetRawInputDeviceList,
    GetWindowDisplayAffinity, GetWindowRgn, IsWindowArranged, PrintWindow, RegisterHotKey,
    RegisterPointerDeviceNotifications, RegisterPowerSettingNotification, RegisterSuspendResumeNotification,
    SendInput, SetKeyboardState, SetLayeredWindowAttributes, SetProcessWindowStation, SetWinEventHook,
    SetWindowDisplayAffinity, SetWindowRgn, UnhookWinEvent, UnregisterHotKey,
    UnregisterPowerSettingNotification, UnregisterSuspendResumeNotification, UpdateLayeredWindow,
    UpdateLayeredWindowIndirect, WindowFromDC.
  - **uxtheme:** GetThemeBackgroundContentRect, GetThemePartSize.
  - **winhttp:** WinHttpCloseHandle, WinHttpGetDefaultProxyConfiguration,
    WinHttpGetIEProxyConfigForCurrentUser, WinHttpGetProxyForUrl, WinHttpOpen, WinHttpSetTimeouts.
  - **ws2_32:** WSAEnumProtocolsW, WSALookupServiceBeginW, WSALookupServiceEnd,
    WSALookupServiceNextW, WSASetServiceW.
  - **wtsapi32:** WTSFreeMemory, WTSQuerySessionInformationW.
  - DirectWrite zusätzlich: IDWriteFactory3, Schriftanalyse (Zeichenbilder und Umrisse), Schriftlader und
    Schriftsammlungen des Programms. Statisches TLS spät geladener DLLs in allen Threads. Zeichnen in
    Fenster anderer Prozesse. CreateProcess vererbt Handles, DuplicateHandle arbeitet zwischen Prozessen.
  - Wünsche, die Nocta nicht erfüllt, melden das (KI-PE-057): RegisterHotKey, SendInput, CreateDesktopW,
    SetWinEventHook, SetProcessMitigationPolicy, PowerSetRequest, SHGetPropertyStoreForWindow,
    WTSQuerySessionInformationW, WSALookupServiceBeginW und verwandte. OpenGL-Pixelformate gibt es nicht
    (KI-PE-061).
- **Für Steam und CEF (2026-12-24):**
  - **advapi32:** OpenSCManagerW, OpenSCManagerA, OpenServiceW, OpenServiceA, CreateServiceW, CreateServiceA,
    ChangeServiceConfigW, ChangeServiceConfig2W, DeleteService, CloseServiceHandle, QueryServiceConfigW,
    QueryServiceObjectSecurity, SetServiceObjectSecurity, QueryServiceStatus, QueryServiceStatusEx,
    ControlService, StartServiceW, StartServiceA, StartServiceCtrlDispatcherW, StartServiceCtrlDispatcherA,
    RegisterServiceCtrlHandlerW, RegisterServiceCtrlHandlerA, RegisterServiceCtrlHandlerExW,
    RegisterServiceCtrlHandlerExA, SetServiceStatus.
  - **gdi32:** AddFontResourceW, AddFontResourceA, AddFontResourceExW, AddFontResourceExA, RemoveFontResourceW,
    RemoveFontResourceA, RemoveFontResourceExW, RemoveFontResourceExA, AddFontMemResourceEx,
    RemoveFontMemResourceEx.
  - **iphlpapi:** GetAdaptersInfo, GetBestInterface, GetIfEntry2, GetIfTable2, FreeMibTable,
    ConvertInterfaceGuidToLuid, GetExtendedTcpTable.
  - **kernel32:** GetFirmwareType, GetConsoleDisplayMode, CreateThreadpoolWork, SubmitThreadpoolWork,
    CloseThreadpoolWork, TrySubmitThreadpoolCallback, WaitForThreadpoolWorkCallbacks, CreateThreadpoolTimer,
    SetThreadpoolTimer, SetThreadpoolTimerEx, IsThreadpoolTimerSet, CreateThreadpoolWait, SetThreadpoolWait,
    SetThreadpoolWaitEx, CreateThreadpool, CloseThreadpool, SetThreadpoolThreadMaximum,
    SetThreadpoolThreadMinimum, CreateThreadpoolCleanupGroup, CloseThreadpoolCleanupGroup,
    CloseThreadpoolCleanupGroupMembers, SetEventWhenCallbackReturns, ReleaseSemaphoreWhenCallbackReturns,
    ReleaseMutexWhenCallbackReturns, LeaveCriticalSectionWhenCallbackReturns, FreeLibraryWhenCallbackReturns,
    CallbackMayRunLong, DisassociateCurrentThreadFromCallback, CreateTimerQueue, CreateTimerQueueTimer,
    ChangeTimerQueueTimer, DeleteTimerQueueTimer, DeleteTimerQueueEx, DeleteTimerQueue, CloseThreadpoolTimer,
    CloseThreadpoolWait, WaitForThreadpoolTimerCallbacks, WaitForThreadpoolWaitCallbacks.
  - **msimg32:** GradientFill, TransparentBlt.
  - **msvcrt:** __wgetmainargs, __winitenv, _control87, _controlfp, _controlfp_s, _statusfp, _clearfp,
    __crtGetShowWindowMode.
  - **netapi32:** NetApiBufferFree, NetGetJoinInformation, NetGetAadJoinInformation, NetFreeAadJoinInformation,
    DsRoleGetPrimaryDomainInformation, DsRoleFreeMemory, NetUserGetInfo.
  - **ntdll:** RtlGetUnloadEventTraceEx, NtCreateKey, NtOpenKey, NtOpenKeyEx, NtDeleteKey, NtDeleteValueKey,
    NtSetValueKey, NtQueryValueKey, RtlInitUnicodeString, RtlFreeUnicodeString, RtlFormatCurrentUserKeyPath.
  - **user32:** SetCoalescableTimer, GetWindowInfo, GetClassWord, GetShellWindow, AttachThreadInput,
    EnumDesktopWindows.
  - **userenv:** CreateEnvironmentBlock, DestroyEnvironmentBlock, EnterCriticalPolicySection,
    LeaveCriticalPolicySection, RegisterGPNotification, UnregisterGPNotification.
  - **version:** GetFileVersionInfoSizeA, GetFileVersionInfoA, VerQueryValueA.
  - **wintrust:** WinVerifyTrustEx, WTHelperProvDataFromStateData, WTHelperGetProvSignerFromChain,
    WTHelperGetProvCertFromChain.
  - Klassen-Zusatzspeicher (cbClsExtra), die festen CNG-Handles (`BCRYPT_SHA256_ALG_HANDLE` und Verwandte),
    RegisterTraceGuids ohne Sitzungen. Test: `tests/pe/dienst.c`, `threadvorrat.c`, `systemteile.c`.
- **Für den ArtCraft Launcher und seine Apps (2026-12-24, D-078):**
  - **advapi32:** CredWriteW, CredReadW, CredDeleteW, CredEnumerateW, CredFree (verschlüsselt wie CryptProtectData).
  - **shell32:** DragQueryFileW, DragQueryFileA, DragQueryPoint, DragFinish. **user32:** GetClipboardFormatNameW.
    **oleaut32:** SafeArrayCreateVector.
  - **wintrust:** Signaturen von Installationspaketen (.msi); Microsofts Wurzel für signierte Programme ist dabei.
  - Programme mit wgpu zeichnen ohne Zutun mit Vulkan (`WGPU_BACKEND`). Test: `tests/pe/zugangsdaten.c`.
- **Für die Anmeldung in ChatGPT (2026-12-25, Test `netz_und_shell`, 64/32 Bit):**
  - **ws2_32:** WSADuplicateSocketW, WSADuplicateSocketA (eigener und fremder Prozess), WSASocketW und WSASocketA mit
    WSAPROTOCOL_INFO. bind belegt einen TCP-Port gleich nach dem Ende des Vorgängers wieder; select meldet ein
    gescheitertes connect auch dann in exceptfds, wenn derselbe Socket in writefds steht.
- **Für neuere Chromium-Programme wie ChatGPT (2026-12-24, D-079; Tests `chromium_start`, `directwrite_fonts`, 64/32 Bit):**
  - **ole32:** CoGetApartmentType, CoRegisterInitializeSpy, CoRevokeInitializeSpy, CoRegisterClassObject,
    CoRevokeClassObject, CoResumeClassObjects, CoGetClassObject, CoSetProxyBlanket, CoDisconnectObject,
    CoAllowSetForegroundWindow, CoMarshalInterThreadInterfaceInStream, CoGetInterfaceAndReleaseStream,
    RoGetAgileReference, CreateStreamOnHGlobal, GetHGlobalFromStream, OleDuplicateData, ReleaseStgMedium,
    PropVariantCopy.
  - **oleaut32:** VariantCopy, SafeArrayGetVartype, VarBstrCmp.
  - **propsys:** InitPropVariantFromCLSID, InitPropVariantFromStringVector.
  - **shlwapi:** QISearch, SHStrDupW.
  - **shell32:** SHQueryUserNotificationState.
  - **combase (WinRT):** RoInitialize, RoOriginateError, RoOriginateLanguageException.
  - **advapi32:** AllocateLocallyUniqueId, DuplicateTokenEx, RegDisablePredefinedCache, RegDeleteKeyValueW,
    GetAclInformation, SetSecurityDescriptorControl, EventWrite, RegisterEventSourceA, ReportEventA.
  - **kernel32:** GetVolumeNameForVolumeMountPointW, GetVolumePathNamesForVolumeNameW, FindFirstVolumeW,
    FindNextVolumeW, FindVolumeClose, GetVolumeInformationByHandleW, GetNumberFormatEx, GetCurrencyFormatEx,
    FoldStringW, IsApiSetImplemented, GetProcessIdOfThread, GetThreadGroupAffinity,
    FlushProcessWriteBuffers, QueryInterruptTimePrecise, GetConsoleScreenBufferInfoEx,
    GetConsoleProcessList, GetCurrentApplicationUserModelId, GetPackagePathByFullName,
    GetStagedPackagePathByFullName, GetCurrentPackagePath, GetPackageFullName, FindPackagesByPackageFamily,
    GetPackagesByPackageFamily.
  - **ntdll:** NtMapViewOfSection, NtUnmapViewOfSection.
  - **crypt32:** CertDuplicateStore, CertGetNameStringA, CertFindExtension.
  - **ws2_32:** GetAddrInfoExW, FreeAddrInfoExW, GetAddrInfoExCancel, WSASendMsg,
    WSAEnumNameSpaceProvidersW.
  - **user32:** CharToOemBuffW, GetMenuInfo, SetMenuInfo, SetMenuDefaultItem, GetWindowRgnBox.
  - **userenv, secur32:** GetProfileType, GetUserNameExW.
  - **dwrite:** IDWriteFontFace1, IDWriteFontFace2, IDWriteFontFace3 und IDWriteFontFaceReference samt
    CreateFontFaceReference. Schriften, die eine Windows-Schrift vertreten, nennen deren Namen mit.
  - Jedes Programm bekommt den Kopf von ntdll mit einer lesbaren Exportliste (nur 64 Bit).
- **MSIX und AppX (2026-12-24, D-120):** .msix, .appx und Bündel daraus öffnen sich per Doppelklick. Nocta prüft Signatur
  und jede Datei, entpackt nach `C:\Program Files\WindowsApps`, legt Einträge im Starter an und entfernt sie wieder. Nur
  klassische Programme, keine UWP-Apps; Grenzen in KI-PE-074.
- **Für Sprachen mit eigener Laufzeit, zuerst Go (2026-12-24, D-121, Test `language_runtimes`):**
  - **Threads:** SuspendThread, ResumeThread, GetThreadContext und SetThreadContext im eigenen Prozess (KI-PE-006),
    Get/SetProcessPriorityBoost.
  - **Speicherseite KUSER_SHARED_DATA:** Uhren, Windows-Version, Prozessorfähigkeiten; timeBeginPeriod stellt ihren Takt.
  - **ntdll:** RtlGetCurrentPeb, RtlGetNtVersionNumbers, RtlIsDosDeviceName_U, RtlNtStatusToDosErrorNoTeb.
  - **Sonst:** GetFileInformationByHandleEx mit Ordnerinhalt (Klassen 10, 11, 14, 15), WerGetFlags und WerSetFlags
    (Berichte gibt es nicht, der Wert wird nur gemerkt), GetProfilesDirectoryW, Wow64GetThreadContext (Fehler).
- **Fragefenster (2026-12-26, Test `task_dialogs` 64/32 Bit, Grenzen in KI-PE-080):** **comctl32:** TaskDialog,
  TaskDialogIndirect mit eigenen Knöpfen, Befehlsverknüpfungen, Optionsfeldern, Bestätigungsfeld, Aufklapptext,
  Fußzeile, Fortschrittsbalken, Links, TDM_-Nachrichten und TDN_-Meldungen samt Seitenwechsel (TDM_NAVIGATE_PAGE).
- **Tinte (2026-12-26, Test `ink` 64/32 Bit, Grenzen in KI-PE-081):** COM-Klassen InkDisp (speichert und lädt ISF), InkDrawingAttributes,
  InkRectangle und InkTransform mit IInkDisp, IInkStrokes, IInkStrokeDisp, IInkDrawingAttributes, IInkExtendedProperties,
  IInkExtendedProperty, IInkCustomStrokes, IInkRectangle, IInkTransform und IEnumVARIANT. Anlegen, Treffertests,
  Schnittpunkte, Verformen, Teilen, Zuschneiden und Umziehen von Strichen. Die Klassen stehen auch in der Registry.
- **Objektkennungen (2026-12-26, Test `office_parts` 64/32 Bit):** **ole32:** CreateItemMoniker (Vergleichen, Anmelden in der
  Tabelle laufender Objekte, Anzeigename; Zusammensetzen, Binden und Speichern melden E_NOTIMPL, KI-PE-079).
  **oleaut32:** VarR4FromStr (Ordinal 74, nur Dezimalpunkt).
- **AES-Schlüssel und Lizenzdienst (2026-12-26, Test `keys_and_licenses` 64/32 Bit):** **advapi32:** CryptGenKey, CryptDeriveKey,
  CryptImportKey, CryptExportKey, CryptDuplicateKey, CryptDestroyKey, CryptSetKeyParam, CryptGetKeyParam, CryptEncrypt und
  CryptDecrypt für AES-128/192/256 in CBC und ECB (KI-PE-037). **slc, sppc:** SLOpen, SLClose und die übrigen Funktionen des
  Lizenzdienstes. Er kennt nie eine gültige Lizenz und sagt das auch, Produktschlüssel und Aktivieren lehnt er ab.
  **crypt32, wintrust:** CryptSIPAddProvider, CryptSIPRemoveProvider, WintrustAddActionID, WintrustRemoveActionID tragen
  Prüfmodule in die Registry ein; Nocta ruft sie nicht auf (KI-PE-022). **slc:** SLInstallLicense, SLGetLicenseFileId,
  SLGetLicense und SLUninstallLicense legen Lizenzdokumente nur ab (KI-PE-082).
- **Entfernte Aufrufe und Dateiströme (2026-12-26, Tests `remote_calls` und `client_parts` 64/32 Bit):**
  **rpcrt4 (D-177, KI-PE-085):** NdrClientCall2, NdrServerCall2, RpcBindingCopy, RpcBindingFree, RpcBindingFromStringBindingW,
  RpcBindingInqAuthClientW, RpcBindingSetAuthInfoW, RpcBindingSetAuthInfoExW, RpcBindingToStringBindingW,
  RpcBindingVectorFree, RpcCancelThread (lehnt ab), RpcImpersonateClient, RpcMgmtIsServerListening,
  RpcMgmtSetCancelTimeout, RpcMgmtStopServerListening, RpcMgmtWaitServerListen, RpcRaiseException, RpcRevertToSelf,
  RpcServerInqBindings, RpcServerListen, RpcServerRegisterAuthInfoW, RpcServerRegisterIf, RpcServerRegisterIfEx,
  RpcServerRegisterIf2, RpcServerRegisterIf3, RpcServerUnregisterIf, RpcServerUseProtseqEpW, RpcStringBindingComposeW,
  RpcStringBindingParseW. **shlwapi:** SHCreateStreamOnFileA, SHCreateStreamOnFileW, SHCreateStreamOnFileEx.
- **Für Dienste und Installationsclients (2026-12-26, Test `client_parts` 64/32 Bit):**
  **kernel32:** CreateBoundaryDescriptorW, AddSIDToBoundaryDescriptor, DeleteBoundaryDescriptor, CreatePrivateNamespaceW,
  OpenPrivateNamespaceW, ClosePrivateNamespace. **ntdll:** NtQueryKey (nur der Name), NtSetInformationKey (lehnt ab),
  NtOpenJobObject. **advapi32:** RegGetKeySecurity, RegSetKeySecurity, RegOpenCurrentUser, RegQueryValueW, RegRenameKey,
  RegRestoreKeyW, RegSaveKeyExW, AddAce, DuplicateToken, GetSidLengthRequired, InitializeSid, ImpersonateLoggedOnUser,
  ImpersonateSelf, SetThreadToken, MakeAbsoluteSD, MakeSelfRelativeSD, SetKernelObjectSecurity, EventActivityIdControl,
  ControlTraceW, EnableTraceEx, ReadEventLogW, CloseEventLog. **tdh:** TdhGetProperty, TdhGetPropertySize.
  **ole32, oleaut32:** ProgIDFromCLSID, RegisterTypeLib, QueryPathOfRegTypeLib, UnRegisterTypeLib. **shlwapi, shell32:**
  SHDeleteKeyW, IUnknown_QueryService, PathBuildRootW, SHCreateDirectory, SHCreateDirectoryExW. **userenv:**
  ExpandEnvironmentStringsForUserW, LoadUserProfileW, UnloadUserProfile. **wtsapi32:** WTSEnumerateSessionsW, WTSFreeMemory,
  WTSQueryUserToken, WTSSendMessageW. **netapi32:** DsGetDcNameW. **rstrtmgr:** RmStartSession, RmRegisterResources,
  RmGetList, RmShutdown (lehnt ab, KI-PE-057), RmRestart, RmEndSession. **msvcrt, ucrtbase:** swscanf, vswscanf,
  __stdio_common_vswscanf und die Fassungen mit _s, _wcslwr_s, _wcsupr_s, wmemcpy_s, __strncnt, nan, ungetwc.
- **Vorhanden, melden aber „nicht unterstützt“ (KI-PE-073):**
  - **advapi32:** AccessCheck, AddConditionalAce, AddMandatoryAce, CreateProcessAsUserW,
    CreateProcessWithLogonW, CreateProcessWithTokenW, CreateRestrictedToken,
    CryptEnumProvidersW, CryptGetProvParam, CryptGetUserKey, CryptSetHashParam,
    CryptSignHashW, DeriveCapabilitySidsFromName, ImpersonateNamedPipeClient, LogonUserW,
    LsaAddAccountRights, LsaClose, LsaOpenPolicy, OpenTraceW, SetEntriesInAclA,
    SetTokenInformation.
  - **bthprops:** BluetoothEnableDiscovery, BluetoothEnableIncomingConnections, BluetoothGetRadioInfo,
    BluetoothIsConnectable, BluetoothSdpGetAttributeValue, BluetoothSdpGetContainerElementData.
  - **cfgmgr32:** CM_Register_Notification, CM_Unregister_Notification.
  - **comdlg32:** PrintDlgExW.
  - **crypt32:** CryptDecodeObjectEx, CryptEncodeObjectEx, PFXImportCertStore.
  - **cryptui:** CryptUIDlgCertMgr, CryptUIDlgViewCertificateW.
  - **dbghelp:** MiniDumpWriteDump, StackWalk64, SymFunctionTableAccess64, SymGetModuleInfo64,
    SymGetSearchPathW, SymSetSearchPathW, SymSrvGetFileIndexInfo, UnDecorateSymbolName.
  - **dcomp:** DCompositionCreateDevice, DCompositionCreateSurfaceHandle.
  - **esent:** JetAttachDatabase2W, JetBeginSessionW, JetCloseTable, JetCreateInstanceW,
    JetGetTableColumnInfoW, JetInit, JetMove, JetOpenDatabaseW, JetOpenTableW, JetRetrieveColumn,
    JetSetSystemParameterW, JetTerm.
  - **fwpuclnt:** FwpmEngineClose0, FwpmEngineOpen0, FwpmFilterDeleteByKey0, FwpmProviderDeleteByKey0,
    FwpmSubLayerDeleteByKey0, FwpmTransactionAbort0, FwpmTransactionBegin0, FwpmTransactionCommit0.
  - **gdi32:** BeginPath, CancelDC, CloseEnhMetaFile, CloseFigure, CreateEnhMetaFileW, DeleteEnhMetaFile,
    EndPath, EnumEnhMetaFile, ExtEscape, FillPath, GdiComment, GetEnhMetaFileBits, GetEnhMetaFileHeader,
    GetOutlineTextMetricsW, GetRegionData, GetTextFaceA, PlayEnhMetaFile, PlayEnhMetaFileRecord,
    SelectClipPath, SetAbortProc, SetEnhMetaFileBits, SetMiterLimit, StrokeAndFillPath, StrokePath,
    WidenPath.
  - **hid:** HidP_GetButtonCaps, HidP_GetLinkCollectionNodes, HidP_GetScaledUsageValue, HidP_GetUsageValue,
    HidP_GetUsagesEx, HidP_GetValueCaps.
  - **kernel32:** ClearCommError, CreateConsoleScreenBuffer, EscapeCommFunction,
    FillConsoleOutputCharacterA, GetCommMask, GetCommModemStatus, GetCommState, GetSystemFirmwareTable,
    K32QueryWorkingSetEx, PackageIdFromFullName, PssCaptureSnapshot, PssFreeSnapshot,
    PssWalkMarkerCreate, PssWalkMarkerFree, PssWalkSnapshot, PurgeComm, ReOpenFile, ResizePseudoConsole,
    SetCommMask, SetCommState, SetCommTimeouts, SetConsoleActiveScreenBuffer.
  - **mf:** MFCreateDeviceSource, MFEnumDeviceSources.
  - **mfplat:** MFCreateAlignedMemoryBuffer, MFCreateAsyncResult, MFCreateAttributes,
    MFCreateDXGIDeviceManager, MFCreateDXGISurfaceBuffer, MFCreateEventQueue, MFCreateMediaBufferWrapper,
    MFCreateMediaEvent, MFCreateMediaType, MFCreateMemoryBuffer, MFCreatePresentationDescriptor,
    MFCreateSample, MFCreateStreamDescriptor, MFCreateWaveFormatExFromMFMediaType,
    MFFrameRateToAverageTimePerFrame, MFInitMediaTypeFromWaveFormatEx, MFLockDXGIDeviceManager,
    MFSerializeAttributesToStream, MFTEnumEx, MFUnlockDXGIDeviceManager.
  - **mfreadwrite:** MFCreateSourceReaderFromMediaSource.
  - **ncrypt:** NCryptCreateClaim, NCryptDecrypt.
  - **ndfapi:** NdfCloseIncident, NdfCreateWebIncident, NdfExecuteDiagnosis.
  - **netapi32:** NetLocalGroupDel, NetUserDel, NetUserSetInfo.
  - **powrprof:** PowerGetActiveScheme, PowerReadACValue, PowerReadDCValue,
    PowerRegisterForEffectivePowerModeNotifications, PowerRegisterSuspendResumeNotification,
    PowerUnregisterFromEffectivePowerModeNotifications, PowerUnregisterSuspendResumeNotification.
  - **propsys:** PSCreateMemoryPropertyStore, VariantCompare.
  - **secur32:** AcceptSecurityContext, LsaConnectUntrusted, LsaDeregisterLogonProcess,
    LsaEnumerateLogonSessions, LsaFreeReturnBuffer, LsaGetLogonSessionData, LsaLogonUser.
  - **shell32:** ExtractAssociatedIconW, SHCreateAssociationRegistration, SHOpenFolderAndSelectItems,
    SHOpenWithDialog, Shell_NotifyIconGetRect.
  - **shlwapi:** SHDeleteEmptyKeyW, UrlCreateFromPathW.
  - **tbs:** Tbsi_GetDeviceInfo, Tbsip_Submit_Command.
  - **tdh:** TdhGetEventInformation.
  - **uiautomationcore:** UiaDisconnectProvider.
  - **user32:** DdeClientTransaction, DdeConnect, DdeCreateStringHandleW, DdeDisconnect,
    DdeFreeStringHandle, DdeGetLastError, DdeInitializeW, DdeUninitialize.
  - **userenv:** DeleteProfileW, DeriveAppContainerSidFromAppContainerName.
  - **winhttp:** WinHttpCreateProxyResolver, WinHttpFreeProxyResult, WinHttpGetProxyForUrlEx,
    WinHttpGetProxyResult.
  - **wininet:** GetUrlCacheEntryInfoExW.
  - **wintrust:** CryptCATAdminAcquireContext, CryptCATAdminCalcHashFromFileHandle.
  - **winusb:** WinUsb_ControlTransfer, WinUsb_GetOverlappedResult, WinUsb_ResetPipe,
    WinUsb_SetCurrentAlternateSetting.
  - **ws2_32:** WSCEnumProtocols, WSCGetProviderPath.
  - **wtsapi32:** WTSEnumerateProcessesW.
  - **ole32:** CreateILockBytesOnHGlobal, GetHGlobalFromILockBytes, StgCreateDocfileOnILockBytes, DoDragDrop
    (bricht sofort ab).
- **Vorhanden, finden aber nichts (KI-PE-053, KI-PE-057):**
  - **bthprops.cpl:** BluetoothFindDeviceClose, BluetoothFindFirstDevice, BluetoothFindFirstRadio,
    BluetoothFindNextDevice, BluetoothFindRadioClose.
  - **cfgmgr32:** CM_Get_Child, CM_Get_DevNode_PropertyW, CM_Get_DevNode_Registry_PropertyW,
    CM_Get_DevNode_Status, CM_Get_Device_IDW, CM_Get_Device_ID_ListW, CM_Get_Device_ID_List_SizeW,
    CM_Get_Parent, CM_Get_Sibling, CM_Locate_DevNodeW, CM_Open_DevNode_Key.
  - **hid:** HidD_GetAttributes, HidD_GetPreparsedData.
  - **oleacc:** AccessibleChildren, AccessibleObjectFromWindow, CreateStdAccessibleObject,
    LresultFromObject, WindowFromAccessibleObject.
  - **pdh:** PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterValue,
    PdhOpenQueryW.
  - **setupapi:** SetupDiCreateDeviceInfoList, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo,
    SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
    SetupDiGetDevicePropertyW, SetupDiGetDeviceRegistryPropertyW, SetupDiOpenDevRegKey,
    SetupDiOpenDeviceInfoW, SetupDiOpenDeviceInterfaceW.
  - **uiautomationcore:** UiaDisconnectAllProviders, UiaRaiseStructureChangedEvent.
  - **urlmon:** CoInternetCreateSecurityManager.
  - **winusb:** WinUsb_Initialize.
- **Vorhanden, melden aber ehrlich, dass es das hier nicht gibt (KI-PE-057, KI-PE-067, KI-PE-069, KI-PE-070):**
  - **advapi32:** StartTraceA, StartTraceW, EnableTrace, OpenTraceA, ProcessTrace, CloseTrace, StopTraceA,
    StopTraceW, RegisterTraceGuidsA, RegisterTraceGuidsW, UnregisterTraceGuids, GetTraceLoggerHandle,
    GetTraceEnableLevel, GetTraceEnableFlags, TraceEvent.
  - **cfgmgr32:** CM_Locate_DevNodeA, CM_Get_Device_IDA.
  - **credui:** CredUIPromptForWindowsCredentialsW.
  - **dhcpcsvc:** DhcpCApiInitialize, DhcpCApiCleanup, DhcpRequestParams.
  - **hid:** HidD_GetHidGuid, HidD_FreePreparsedData, HidP_GetCaps.
  - **imm32:** ImmGetContext, ImmCreateContext, ImmDestroyContext, ImmNotifyIME, ImmGetCompositionStringW,
    ImmSetCompositionStringW, ImmGetCandidateListW, ImmGetCandidateListCountW, ImmSetCandidateWindow,
    ImmGetCompositionFontW, ImmGetProperty, ImmGetIMEFileNameA, ImmGetIMEFileNameW, ImmReleaseContext, ImmIsIME,
    ImmAssociateContext, ImmAssociateContextEx, ImmGetConversionStatus, ImmSetConversionStatus,
    ImmSetOpenStatus, ImmGetOpenStatus, ImmSetCompositionWindow, ImmGetDefaultIMEWnd.
  - **kernel32:** GetGeoInfoW, SetThreadExecutionState.
  - **mfplat:** MFStartup, MFShutdown.
  - **ncrypt:** NCryptOpenStorageProvider, NCryptOpenKey, NCryptCreatePersistedKey, NCryptFinalizeKey,
    NCryptDeleteKey, NCryptFreeObject, NCryptIsAlgSupported, NCryptGetProperty, NCryptSetProperty,
    NCryptExportKey, NCryptImportKey, NCryptSignHash.
  - **setupapi:** SetupDiGetClassDevsA, SetupDiClassGuidsFromNameA, SetupDiClassGuidsFromNameW,
    SetupDiGetDeviceInterfaceDetailA, SetupDiGetDeviceRegistryPropertyA, SetupDiGetDeviceInstanceIdA,
    CM_Locate_DevNodeA.
  - **user32:** GetRawInputDeviceInfoA, GetRawInputBuffer, GetPointerInfo, InitializeTouchInjection,
    InjectTouchInput, ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy, OpenDesktopA.
  - **wevtapi:** EvtQuery, EvtNext, EvtCreateRenderContext, EvtRender, EvtClose.
  - **winmm:** waveInGetDevCapsW, waveInGetDevCapsA, waveInClose, waveInStart, waveInStop, waveInReset,
    waveInPrepareHeader, waveInUnprepareHeader, waveInAddBuffer, waveInMessage, midiInGetDevCapsW,
    midiOutGetDevCapsW, midiInOpen, midiOutOpen, midiInClose, midiInStart, midiInReset, midiInPrepareHeader,
    midiInUnprepareHeader, midiInAddBuffer, midiOutClose, midiOutReset, midiOutShortMsg, midiOutLongMsg,
    midiOutPrepareHeader, midiOutUnprepareHeader, mixerOpen, mixerClose, mixerGetID, mixerGetDevCapsA,
    mixerGetLineInfoA, mixerGetLineControlsA, mixerGetControlDetailsA, mixerSetControlDetails.
  - **winspool.drv:** EnumPrintersW, OpenPrinterW, GetDefaultPrinterW, ClosePrinter, GetPrinterW,
    GetPrinterDriverW, DeviceCapabilitiesW, DocumentPropertiesW. Einrichten lehnen ab: UploadPrinterDriverPackageW,
    InstallPrinterDriverFromPackageW, AddPrinterW, DeletePrinter, DeletePrinterDriverExW,
    XcvDataW.
- **Melden einen Fehler, weil der Teil fehlt (KI-PE-022, KI-PE-053, KI-PE-057, KI-PE-067, KI-PE-072):**
  - **advapi32:** RegCreateKeyTransactedW, RegOpenKeyTransactedW. **comdlg32:** ChooseColorW.
    **ole32:** CoCreateFreeThreadedMarshaler.
  - **cfgmgr32:** CM_Get_Device_Interface_List_SizeW und CM_Get_Device_Interface_ListW (leere Liste),
    CM_Get_Device_Interface_PropertyW. **setupapi:** SetupDiGetDeviceInstanceIdW.
  - **gdi32:** SetICMMode (nur ICM_OFF), StartDocW, EndDoc, StartPage, EndPage, AbortDoc.
  - **hid:** HidD_GetIndexedString, HidD_GetManufacturerString, HidD_GetProductString, HidD_GetSerialNumberString,
    HidD_SetFeature, HidD_SetOutputReport, HidD_SetNumInputBuffers. **winusb:** WinUsb_Free,
    WinUsb_GetAssociatedInterface, WinUsb_ReadPipe, WinUsb_WritePipe, WinUsb_SetPipePolicy.
  - **pdh:** PdhOpenQueryA, PdhRemoveCounter, PdhEnumObjectsW. **user32:** GetPointerPenInfoHistory,
    RegisterTouchWindow, GetTouchInputInfo, SetSystemCursor.
  - **wintrust:** CryptCATAdminAcquireContext2, CryptCATAdminCalcHashFromFileHandle2,
    CryptCATAdminEnumCatalogFromHash, CryptCATCatalogInfoFromContext, CryptCATAdminReleaseCatalogContext,
    CryptCATAdminReleaseContext.

### Echte Programme in der Wegwerf-Umgebung (2026-12-24, 64 Bit, von Hand)

| Programm | Geprüft | Ergebnis |
|---|---|---|
| Node.js 22 | HTTP-Server und -Client, Kindprozesse, benannte Pipe, Dateien, crypto | läuft |
| Python 3.15 | Ausnahmen, subprocess, asyncio, Threads, ssl/HTTPS, mmap, sqlite3, winreg | läuft; `multiprocessing` nicht (KI-PE-007) |
| PhotoCraft 0.24.6 (ArtCraft, selbst gebaut) | neues Bild, Namen tippen, Pinselstrich, als PSD speichern, Öffnen-Dialog | läuft mit Software-Vulkan; CPU-Modus nicht (KI-PE-053) |
| SoundCraft 0.21.0 (ArtCraft, selbst gebaut) | WAV importieren und abspielen, auf neuer Spur aufnehmen | läuft mit Software-Vulkan; MIDI-Geräte nicht (KI-PE-042) |
| WordCraft (ArtCraft, selbst gebaut) | Text tippen, als .docx speichern | läuft mit Software-Vulkan |
| VectorCraft (ArtCraft, selbst gebaut) | neues Dokument, Rechteck zeichnen | läuft mit Software-Vulkan |
| Electron 37.2 (64 Bit) | eigene Testseite: Anzeige, Tippen, Klicken, HTTPS-Abruf, Menüs, Schließen; 10 von 10 Starts (diese noch mit `--no-sandbox`) | läuft, zeichnet in Software (KI-PE-062) |
| ArtCraft Launcher 0.21.2 (offizielle Windows-Fassung) | alle 18 ArtCraft-Apps laden, prüfen und installieren; AniCraft daraus öffnen | läuft mit Software-Vulkan; Selbstaktualisierung ungeprüft |
| Offizielle Windows-Fassungen von AniCraft, CADCraft, Craft Anything, DeckCraft, DesignCraft, EffectCraft, FigCraft, FilmCraft, GridCraft, LightCraft, MaterialCraft, PdfCraft, PhotoCraft, SoundCraft, StencilCraft, TextureCraft, VectorCraft, WordCraft | starten bis zum Hauptfenster; in GridCraft Zellen gefüllt | starten alle mit Software-Vulkan; tiefer geprüft sind nur die eigenen Zeilen oben |
| ChatGPT für Windows (offizielles MSIX-Paket vom Dezember 2026) | Installieren, Entfernen, Start, Anmeldeseite, Knöpfe, Wechsel zu den anderen Anmeldewegen; ein zweiter Start gibt an das laufende Programm ab | läuft bis zur Anmeldung; Rückleitung aus dem Browser gegen einen nachgestellten Server geprüft, Anmelden bei OpenAI und Chatten ungeprüft (Server aus der Testumgebung nicht erreichbar), zeichnet ohne Grafikkarte (KI-PE-074) |
| Steam (Client vom 21.12.2026) | Installer, Selbstaktualisierung (Pakete über einen lokalen Spiegel), Dienst, Anmeldefenster: tippen, Tab, Häkchen, Knopf | läuft bis zur Anmeldung; Anmelden, Bibliothek und Spiele ungeprüft (Steams Server sind aus der Testumgebung nicht erreichbar, KI-PE-071) |
| CMake mit Ninja | Projekt einrichten, erzeugen und bauen (`cmake --build`) | läuft |
| npm 10 | `npm run`, `npm install` mit 43 Paketen, Starter aus `node_modules\.bin` | läuft |
| 7-Zip | Archiv packen | läuft; Entpacken nicht geprüft |
| SQLite, ripgrep, clang-format, flatc, Cppcheck, Graphviz | je eine echte Aufgabe | läuft |
| curl 8.24 (Schannel) | HTTPS-Abruf von pypi.org, mit `--ssl-no-revoke` (die Sperrlisten waren aus der Testumgebung nicht erreichbar) | läuft |
| Doxygen | Start | offen, `iconv.dll` fehlte im Paket |

### Geprüft für das App-Center (2026-12-27, 64 Bit, von Hand, D-189)
Installiert mit `nocta-winget verified install`, benutzt, neu gestartet und mit `nocta-winget uninstall` wieder entfernt, alles im
headless-Compositor der Testumgebung. Auf dem echten PC noch ungesehen. Die Liste steht in `crates/nocta-winget/verified.yaml`.

| Programm | Geprüft | Ergebnis |
|---|---|---|
| Obsidian 1.16.2 | Notizbuch und Notiz angelegt, neu gestartet, Notiz noch da | läuft; Sync und Erweiterungen ungeprüft |
| Notepad++ 8.9.9.1 | Text geschrieben, gespeichert, neu gestartet, Datei wieder offen | läuft |
| 7-Zip 26.06 | Ordner durchgesehen, Datei als 7z gepackt; auch aus dem App-Center installiert, geöffnet und entfernt | läuft; kein Eintrag im Rechtsklick-Menü von Dateien |
| VSCodium 1.143.17232 | Python-Datei angelegt, gespeichert, geändert, neu gestartet | läuft; Hauptprozess ohne eigene Sandbox |
| draw.io 33.0.9 | Form gezeichnet, als .drawio gespeichert | läuft |
| WinSCP 6.7.2 | per SFTP mit Passwort angemeldet, Datei hochgeladen | läuft; Dateityp heißt manchmal „T File“ |
| WinMerge 2.16.60.2 | zwei Dateien und zwei Ordner verglichen, Unterschied übernommen, gespeichert | läuft |

### Fehlende Funktionen melden
`nocta-run` bricht beim Aufruf einer fehlenden Funktion mit `DLL!Name` ab. Diese hier eintragen:

| Funktion | Benötigt von | Priorität |
|---|---|---|
| kernel32!GetTapeStatus | Testprogramm (absichtlich) | niedrig |
- **Bedarf der geprüften Programme (2026-12-27, Tests `app_center_parts` und `app_center_window`, 64/32 Bit):**
  **comctl32:** Fensterklasse ComboBoxEx32 (KI-PE-092), CreateStatusWindowA/W, CreateToolbarEx, ImageList_GetIcon. Statusleisten
  übernehmen den Text vom Erzeugen in Abschnitt 0. Listen fragen nie gesetzte Spalten über LVN_GETDISPINFO ab und kürzen lange
  Texte mit „…“. **user32:** WM_MOUSEACTIVATE vor jedem Klick in ein nicht aktives Fenster, WinHelpA/W (melden Misserfolg, das alte
  Hilfeformat zeigt Nocta nicht). **msvcrt:** operator new/delete (auch für Felder); Argument- und Umgebungslisten liegen auf dem
  C-Heap, weil Installer sie freigeben. **oleaut32:** SafeArrayRedim, VarUI4FromStr. **ole32:** IsEqualGUID,
  CoFreeUnusedLibraries, CoFreeUnusedLibrariesEx. **kernel32:** GetProcessWorkingSetSize(Ex), SetProcessWorkingSetSize(Ex) (ohne
  Wirkung auf den Speicher), CheckElevationEnabled. Lesen von 0 Bytes aus einer Pipe wartet auf Daten, CancelSynchronousIo
  bricht es ab. **gdi32:** ResizePalette. **shell32:** DragAcceptFiles (KI-PE-023). **shcore:** CommandLineToArgvW.

## WinGet
`nocta-winget` (D-032): `update` (Index aus `microsoft/winget-pkgs`, derzeit 17 463 Pakete),
`search <Begriff>` (Kennung und Name), `show <Kennung>` (Name, Herausgeber, Installer, Auswahl),
`install <Kennung> [--version V] [--download-only]` (Download mit SHA256-Prüfung, stille
Installation über nocta-pe). Unterstützte Installer-Arten: `inno`, `nullsoft`, `msi`, `wix`, `msix`, `appx`,
`exe` mit Silent-Schalter. `search` nennt auch Kurzbeschreibung, Webseite und Symboladresse. `--json` für das App-Center (Liste, Objekt, Schritt-Zeilen mit Fortschritt).
`verified search|show|install` arbeitet mit der eingebauten Liste geprüfter Programme und braucht keinen Index (D-189).
Grenzen: KI-WG-001. Nachweis: Tests in `crates/nocta-winget/tests/winget.rs`
(echte Manifeste als Vorlage, lokaler Index-Klon mit Aktualisierung, Prüfsumme); manuell in der
Wegwerf-Umgebung (2026-12-19): `nocta-winget install JRSoftware.InnoSetup` lädt Inno Setup 6.7.3
von GitHub, die Prüfsumme stimmt, die Installation endet mit Code 0; mit dem so installierten
ISCC ein Setup gebaut (inkl. Symbol-, Versions- und Manifest-Ressourcen), dieses installiert
(Dateien byte-gleich) und wieder deinstalliert.
- **Windows Installer (2026-12-24, D-063, Tests in `crates/nocta-pe/tests/msi.rs`, 64/32 Bit):**
  `msiexec` mit /i, /x, /f, /qn, /passive, /l und Eigenschaften; .msi-Dateien öffnen sich per
  Doppelklick. **msi.dll:** MsiCloseAllHandles, MsiCloseHandle, MsiConfigureProductA/W,
  MsiConfigureProductExA/W, MsiCreateRecord, MsiDatabaseGetPrimaryKeysA/W,
  MsiDatabaseIsTablePersistentA/W, MsiDatabaseOpenViewA/W, MsiDoActionA/W, MsiEnableLogA/W,
  MsiEnumFeaturesA/W, MsiEnumProductsA/W, MsiEnumProductsExA/W, MsiEnumRelatedProductsA/W,
  MsiEvaluateConditionA/W, MsiFormatRecordA/W, MsiGetActiveDatabase, MsiGetComponentPathA/W,
  MsiGetComponentStateA/W, MsiGetFeatureStateA/W, MsiGetLanguage, MsiGetLastErrorRecord, MsiGetMode,
  MsiGetUserInfoA/W, MsiGetProductCodeA/W, MsiGetProductInfoA/W, MsiGetProductInfoExA/W, MsiGetPropertyA/W,
  MsiGetSummaryInformationA/W, MsiGetTargetPathA/W, MsiInstallProductA/W, MsiLocateComponentA/W,
  MsiOpenDatabaseA/W, MsiProcessMessage, MsiQueryFeatureStateA/W, MsiQueryProductStateA/W,
  MsiRecordClearData, MsiRecordDataSize, MsiRecordGetFieldCount, MsiRecordGetInteger,
  MsiRecordGetStringA/W, MsiRecordIsNull, MsiRecordReadStream, MsiRecordSetInteger,
  MsiRecordSetStringA/W, MsiReinstallProductA/W, MsiSetFeatureStateA/W, MsiSetInternalUI,
  MsiSetPropertyA/W, MsiSetTargetPathA/W, MsiSummaryInfoGetPropertyA/W, MsiVerifyPackageA/W,
  MsiViewClose, MsiViewExecute, MsiViewFetch, MsiViewGetColumnInfo. Grenzen: KI-PE-039.
- **Startbedarf von Office (2026-12-25, Tests `office_start` und `msi_dll_and_msiexec_from_programs`):**
  **kernel32/psapi:** K32GetProcessImageFileNameA/W (GetProcessImageFileNameA/W). CreateProcess nimmt leere Handles in
  STARTUPINFO hin, das Kind bekommt dafür einen leeren Strom. **ucrt:** __initialize_lconv_for_unsigned_char,
  _resetstkoflw (meldet immer „nicht wiederhergestellt“). **msi:** MsiEnumClientsA/W, MsiSetExternalUIA/W,
  MsiEnumComponentQualifiersA/W, MsiProvideQualifiedComponentA/W, MsiProvideQualifiedComponentExA/W, MsiUseFeatureA/W,
  MsiUseFeatureExA/W (Tabelle PublishComponent); alle Ordinalzahlen 5 bis 294. **Melden E_NOTIMPL,
  weil es den Fehlerdienst nicht gibt:** RegisterApplicationRecoveryCallback, UnregisterApplicationRecoveryCallback,
  WerRegisterFile, WerUnregisterFile, WerRegisterMemoryBlock, WerUnregisterMemoryBlock. Grenzen: KI-PE-075.
- **Startbedarf moderner Programme (2026-12-25, D-161, Test `modern_runtime`, 64/32 Bit):**
  **combase:** RoGetActivationFactory und RoActivateInstance für Klassen, die das Manifest des Programms nennt (in der EXE
  oder als `Programm.exe.manifest` daneben); GetRestrictedErrorInfo, SetRestrictedErrorInfo. HSTRINGs haben den
  öffentlichen Aufbau aus C++/WinRT, Programme legen sie auch selbst an. **normaliz, kernel32:** IdnToAscii, IdnToUnicode,
  NormalizeString, IsNormalizedString. **ole32:** CoCreateInstanceEx (nur dieser Rechner). **kernel32:**
  SetWaitableTimerEx; GetCurrentPackageId (kein Paket); VirtualQuery endet am Rand des Programmbereichs.
  **advapi32:** GetTokenInformation mit TokenIsAppContainer; OpenEventLogA/W melden „nicht unterstützt“. **user32:**
  GetMenuCheckMarkDimensions, SetUserObjectInformationW (nur UOI_TIMERPROC_EXCEPTION_SUPPRESSION aus),
  IsMouseInPointerEnabled (nein), EnableMouseInPointer (lehnt Einschalten ab). **imm32:** ImmDisableIME. **shlwapi:**
  PathIsFileSpecA/W. **vcruntime140:** __AdjustPointer, __C_specific_handler_noexcept. **ucrtbase,
  api-ms-win-crt-private:** alle Laufzeitfunktionen auch mit dem Vorsatz `_o_`. Grenzen: KI-PE-053, KI-PE-075.
- **Grafik vom Prozessor (2026-12-26, D-172, Test `software_graphics`, 64/32 Bit):** **d3d10_1, d3d10:**
  D3D10CreateDevice1, D3D10CreateDevice für D3D10_DRIVER_TYPE_WARP; Texturen, Puffer, Ansichten, Zustände, Shader der
  Modelle 4.0 und 4.1, Dreiecke mit Mischung und Ausschnitt. Eine Grafikkarte melden sie nicht. **dxgi:** IDXGIDevice1,
  IDXGIAdapter1, IDXGIFactory2, IDXGISurface1, IDXGISwapChain1, IDXGIResource. **d2d1:** D2D1CreateFactory (auch Ordinalzahl 1),
  D2D1CreateDevice, D2D1CreateDeviceContext, D2D1MakeRotateMatrix, D2D1MakeSkewMatrix, D2D1IsMatrixInvertible,
  D2D1InvertMatrix, D2D1ComputeMaximumScaleFactor, D2D1SinCos, D2D1Tan, D2D1Vec3Length; ID2D1Factory1, ID2D1Device,
  ID2D1DeviceContext und Ziele für DXGI-Flächen, GDI, Fenster und WIC-Bilder (auch IWICBitmap, die das Programm selbst
  mitbringt); Effekte (ID2D1Effect) 2D Affine Transform, 3D Transform, Scale, Atlas, Crop, Border, Tile, Flood, Color
  Matrix, Composite, Gaussian Blur und Shadow, dazu eigene Effekte (RegisterEffectFromString, UnregisterEffect,
  GetRegisteredEffects, ID2D1EffectContext, ID2D1TransformGraph, ID2D1DrawInfo) mit Pixelshadern; Rechteck-, Ellipsen-, Pfad-, Gruppen- und
  bewegte Geometrien; Farb-, Verlaufs- und Bildpinsel, Stricharten, Ebenen, DrawGlyphRun. **windowscodecs:**
  WICCreateImagingFactory_Proxy, WICConvertBitmapSource; IWICImagingFactory mit Bildern, Umrechnen, Skalieren,
  Ausschneiden, Drehen, IWICStream und Lesern für PNG, JPEG, GIF und BMP. Grenzen: KI-PE-077, KI-PE-078.
- **Textsatz (2026-12-26, D-173, Test `text_layout`, 64/32 Bit):** **dwrite:** CreateTextFormat, CreateTextLayout,
  CreateGdiCompatibleTextLayout, CreateEllipsisTrimmingSign, CreateTypography, CreateTextAnalyzer mit IDWriteTextFormat bis
  IDWriteTextFormat2, IDWriteTextLayout bis IDWriteTextLayout3, IDWriteTypography und IDWriteTextAnalyzer bis
  IDWriteTextAnalyzer2. **d2d1:** DrawText, DrawTextLayout. Grenzen: KI-PE-054.
- **Dreiecksnetze (2026-12-26, Test `direct3d10_and_direct2d`, 64/32 Bit, Unit-Test in d2d/mesh.rs):** **d2d1:** CreateMesh,
  ID2D1Mesh, ID2D1TessellationSink, FillMesh, Tessellate aller Geometrien; dazu alle Verrechnungen von DrawImage.
- **SVG in Direct2D (2026-12-27, Test `svg_pictures`, 64/32 Bit, Unit-Tests in d2d/svg):** **d2d1:** ID2D1DeviceContext1 bis
  ID2D1DeviceContext5 mit CreateSvgDocument, DrawSvgDocument, CreateFilledGeometryRealization,
  CreateStrokedGeometryRealization, DrawGeometryRealization, DrawText und DrawTextLayout mit Farbpalette; ID2D1SvgDocument,
  ID2D1SvgElement, ID2D1SvgPaint. Grenzen: KI-PE-077.
- **Internetadressen für moderne Programme (2026-12-27, Test `modern_runtime`, 64/32 Bit, Unit-Test in winrturi.rs):** WinRT-Klasse
  Windows.Foundation.Uri. Grenzen: KI-PE-083.
- **Zweiter Startbedarf von Office (2026-12-26, Test `office_start`, 64/32 Bit):** **gdi32:** CreatePatternBrush,
  CreateDIBPatternBrushPt, GetTextAlign, GetLayout, GetTextFaceA/W, GetTextCharset, GetTextCharsetInfo. **wininet:** InternetCrackUrlA/W,
  InternetOpenA/W, InternetCloseHandle, InternetSetStatusCallback(A/W). **winhttp:** WinHttpCrackUrl.
  **ole32:** CoRegisterActivationFilter, WriteClassStm,
  ReadClassStm, OleSaveToStream, OleLoadFromStream, OleRun; OleLoad, OleCreateLinkEx und MkParseDisplayName(Ex) lehnen ab.
  **user32:** GetAwarenessFromDpiAwarenessContext, IsWinEventHookInstalled, SystemParametersInfo mit SPI_GETANIMATION.
  Grenzen: KI-PE-059, KI-PE-075.
- **Bausteine für Office (2026-12-26, Test `office_parts`, 64/32 Bit):** **gdiplus:** GdipGetDC, GdipReleaseDC, GdipCreatePen2,
  GdipSetPenStartCap, GdipSetPenEndCap, GdipSetPenLineCap197819, GdipAddPathLine, GdipAddPathBezier, GdipAddPathArc,
  GdipAddPathRectangle (je auch mit Endung `I`), GdipFillRectangle, GdipDrawRectangle(I), GdipDrawImage, GdipDrawImageRect,
  GdipGetSmoothingMode, -InterpolationMode, -PixelOffsetMode, -CompositingMode. **COM-Klasse NetworkListManager:**
  INetworkListManager, INetwork, INetworkConnection, ihre Aufzählungen, INetworkCostManager und die Meldung
  INetworkListManagerEvents, alles aus den echten Schnittstellen des Rechners. **ole32:** GetRunningObjectTable (nur im
  eigenen Prozess), CoRegisterPSClsid, CoGetPSClsid. **shell32:** SHGetKnownFolderIDList, SHCreateItemFromIDList.
  **advapi32, shlwapi:** RegCopyTreeA/W, SHCopyKeyA/W, PathStripToRootA/W. **gdi32:** GetSystemPaletteUse. **kernel32:**
  PulseEvent; TerminateProcess am eigenen Prozess endet sofort, ohne DLLs und atexit-Funktionen zu benachrichtigen;
  SetFileShortNameW und GetThreadIOPendingFlag lehnen ab. **user32:** RegisterTouchHitTestingWindow, GetAutoRotationState,
  GetCurrentInputMessageSource, InheritWindowMonitor. **msvcrt:** _wtol. Ein Programm mit eigener riched20.dll oder
  msftedit.dll bekommt diese statt der eingebauten. Grenzen: KI-PE-030, KI-PE-079.
- **XML lesen und schreiben (2026-12-25, Test `modern_runtime`, 64/32 Bit):** **xmllite:** CreateXmlReader (IXmlReader vollständig),
  CreateXmlReaderInputWithEncodingName, CreateXmlReaderInputWithEncodingCodePage (UTF-8, UTF-16, ASCII, ISO-8859-1,
  Windows-1252), CreateXmlWriter (IXmlWriter vollständig), CreateXmlWriterOutputWithEncodingName,
  CreateXmlWriterOutputWithEncodingCodePage (seit 2026-12-26). **ucrt:** _create_locale,
  _wcreate_locale, _get_current_locale, _free_locale (nur „C“) und rund 60 Funktionen mit Endung `_l`. **kernel32:**
  RaiseFailFastException. Grenzen: KI-PE-008, KI-PE-076.
- **Rechte und Registry (2026-12-24, D-064, Test `msi_dll_and_msiexec_from_programs`):**
  **advapi32:** CreateWellKnownSid, IsWellKnownSid, ConvertStringSidToSidA/W, LookupAccountSidA/W,
  LookupAccountNameA/W, HKEY_USERS (der angemeldete Benutzer ist HKEY_CURRENT_USER). **shlwapi:**
  IsOS (Ordinalzahl 437). **shell32:** ShellExecuteExA, Verb „runas“, IsUserAnAdmin auch über
  Ordinalzahl 680. **IShellLink:** IPropertyStore, gespeichert als PropertyStoreDataBlock.
  **gdiplus:** GdipCreateHBITMAPFromBitmap. GetProcAddress findet bekannte Ordinalzahlen auch in
  eingebauten DLLs.
- **Ton (2026-12-24, D-068, Test `sound_playback_and_loopback`):** **mmdevapi:** COM-Klasse
  MMDeviceEnumerator mit IMMDeviceEnumerator, IMMDeviceCollection, IMMDevice, IMMEndpoint, IPropertyStore;
  IAudioClient 1 bis 3, IAudioRenderClient, IAudioCaptureClient (Mikrofon und Mitschnitt der Ausgabe),
  IAudioClock, IAudioClock2, ISimpleAudioVolume, IAudioStreamVolume, IAudioSessionControl (nur Zustand),
  ActivateAudioInterfaceAsync. **avrt:** AvSetMmThreadCharacteristicsA/W, AvSetMmThreadPriority,
  AvRevertMmThreadCharacteristics (melden ehrlich, dass es keinen Vorrang gibt). **winmm:** waveOutOpen,
  -Close, -PrepareHeader, -UnprepareHeader, -Write, -Pause, -Restart, -Reset, -BreakLoop, -GetPosition,
  -SetVolume, -GetVolume, -GetID, -GetNumDevs, -GetDevCapsA/W, -GetErrorTextA/W; waveInGetNumDevs, waveInOpen,
  midiOutGetNumDevs, midiInGetNumDevs, mixerGetNumDevs, auxGetNumDevs (alle: kein Gerät); timeSetEvent,
  timeKillEvent (mit TIME_KILL_SYNCHRONOUS), timeGetDevCaps. Grenzen: KI-PE-042, KI-PE-056.
- **GDI+ mit Abbildungen, Bereichen und Mustern (2026-12-26, Test `gdiplus_shapes`, 64/32 Bit):** **gdiplus:**
  GdipAddPathBeziers, GdipAddPathCurve3, GdipAddPathEllipse, GdipAddPathEllipseI, GdipAddPathLine2, GdipAddPathPath,
  GdipAddPathPie, GdipAddPathPolygon, GdipAddPathRectangles, GdipBeginContainer, GdipBeginContainer2,
  GdipBitmapGetPixel, GdipBitmapSetPixel, GdipCloneBitmapArea, GdipCloneImageAttributes, GdipCloneMatrix,
  GdipClonePath, GdipClonePen, GdipCloneRegion, GdipClosePathFigures, GdipCombineRegionPath, GdipCombineRegionRect,
  GdipCombineRegionRegion, GdipCreateBitmapFromGdiDib, GdipCreateBitmapFromGraphics, GdipCreateBitmapFromHICON,
  GdipCreateBitmapFromResource, GdipCreateHatchBrush, GdipCreateImageAttributes, GdipCreateLineBrush,
  GdipCreateLineBrushFromRect, GdipCreateLineBrushFromRectI, GdipCreateLineBrushFromRectWithAngle,
  GdipCreateLineBrushFromRectWithAngleI, GdipCreateLineBrushI, GdipCreateMatrix, GdipCreateMatrix2, GdipCreateMatrix3,
  GdipCreatePath2, GdipCreateRegion, GdipCreateRegionHrgn, GdipCreateRegionPath, GdipCreateRegionRect,
  GdipCreateTexture, GdipCreateTextureIA, GdipCreateTextureIAI, GdipDeleteMatrix, GdipDeleteRegion,
  GdipDisposeImageAttributes, GdipDrawArc, GdipDrawBeziers, GdipDrawCurve, GdipDrawEllipse, GdipDrawEllipseI,
  GdipDrawImagePointsRect, GdipDrawImageRectRect, GdipDrawLines, GdipDrawPie, GdipDrawPolygon, GdipDrawPolygonI,
  GdipEndContainer, GdipFillEllipse, GdipFillEllipseI, GdipFillPie, GdipFillPolygon, GdipFillPolygonI, GdipFillRegion,
  GdipFlush, GdipGetBrushType, GdipGetClip, GdipGetDpiX, GdipGetDpiY, GdipGetImageBounds, GdipGetImageDimension,
  GdipGetImageHorizontalResolution, GdipGetImageType, GdipGetImageVerticalResolution, GdipGetMatrixElements,
  GdipGetPageScale, GdipGetPageUnit, GdipGetPathFillMode, GdipGetPathWorldBounds, GdipGetPathWorldBoundsI,
  GdipGetPenBrushFill, GdipGetPenColor, GdipGetPenDashCap197819, GdipGetPenDashStyle, GdipGetPenEndCap,
  GdipGetPenFillType, GdipGetPenLineJoin, GdipGetPenMiterLimit, GdipGetPenMode, GdipGetPenStartCap, GdipGetPenWidth,
  GdipGetRegionBounds, GdipGetRegionHRgn, GdipGetSolidFillColor, GdipGetTextRenderingHint, GdipGetTextureTransform,
  GdipGetTextureWrapMode, GdipGetVisibleClipBounds, GdipGetWorldTransform, GdipGraphicsClear, GdipImageRotateFlip,
  GdipInvertMatrix, GdipIsMatrixIdentity, GdipIsOutlineVisiblePathPoint, GdipIsOutlineVisiblePathPointI,
  GdipIsVisiblePathPoint, GdipIsVisiblePathPointI, GdipIsVisibleRegionRect, GdipLoadImageFromFile,
  GdipLoadImageFromStream, GdipMultiplyLineTransform, GdipMultiplyMatrix, GdipMultiplyWorldTransform, GdipResetClip,
  GdipResetPath, GdipResetWorldTransform, GdipRestoreGraphics, GdipRotateMatrix, GdipRotateWorldTransform,
  GdipSaveGraphics, GdipSaveImageToFile, GdipScaleMatrix, GdipScaleWorldTransform, GdipSetClipHrgn, GdipSetClipPath,
  GdipSetClipRect, GdipSetClipRectI, GdipSetClipRegion, GdipSetCompositingQuality, GdipSetEmpty,
  GdipSetImageAttributesColorKeys, GdipSetImageAttributesColorMatrix, GdipSetImageAttributesGamma,
  GdipSetImageAttributesNoOp, GdipSetImageAttributesRemapTable, GdipSetImageAttributesThreshold,
  GdipSetImageAttributesWrapMode, GdipSetInfinite, GdipSetLineBlend, GdipSetLineGammaCorrection,
  GdipSetLineLinearBlend, GdipSetLinePresetBlend, GdipSetLineTransform, GdipSetLineWrapMode, GdipSetMatrixElements,
  GdipSetPageScale, GdipSetPageUnit, GdipSetPathFillMode, GdipSetPenBrushFill, GdipSetPenColor, GdipSetPenDashArray,
  GdipSetPenDashCap197819, GdipSetPenDashOffset, GdipSetPenDashStyle, GdipSetPenLineJoin, GdipSetPenMiterLimit,
  GdipSetPenMode, GdipSetPenWidth, GdipSetSolidFillColor, GdipSetTextRenderingHint, GdipSetTextureTransform,
  GdipSetTextureWrapMode, GdipSetWorldTransform, GdipTransformMatrixPoints, GdipTransformMatrixPointsI,
  GdipTransformPath, GdipTransformPoints, GdipTransformPointsI, GdipTransformRegion, GdipTranslateClip,
  GdipTranslateMatrix, GdipTranslateRegion, GdipTranslateWorldTransform. Grenzen: KI-PE-030.
- **OneNote schreibt (2026-12-26, Tests `modern_runtime` und `office_start`, 64/32 Bit):** **combase:**
  WindowsStringHasEmbeddedNull; RoGetActivationFactory liefert auch Windows.Foundation.PropertyValue,
  Windows.System.DispatcherQueue und Windows.Foundation.Metadata.ApiInformation. **kernel32:** GetPhysicallyInstalledSystemMemory (aus den Speicherblöcken des
  Kernels). **gdi32:** GetCharABCWidthsW. **d2d1:** Ordinalzahlen 2 bis 5. **ntdll:** NtQuerySystemInformation mit
  Klasse 58 (Größe einer Cache-Zeile). Grenzen: KI-PE-075, KI-PE-083.
- **Netzabrufe (2026-12-26, Tests `winhttp_requests`, `winhttp_and_wininet_tls` und `wininet_requests`, 64/32 Bit):**
  **winhttp:** WinHttpAddRequestHeaders, WinHttpCheckPlatform, WinHttpConnect, WinHttpCreateUrl, WinHttpOpenRequest,
  WinHttpQueryAuthSchemes, WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpQueryOption, WinHttpReadData,
  WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetCredentials, WinHttpSetOption, WinHttpSetStatusCallback,
  WinHttpTimeFromSystemTime, WinHttpTimeToSystemTime, WinHttpWebSocketClose, WinHttpWebSocketCompleteUpgrade,
  WinHttpWebSocketQueryCloseStatus, WinHttpWebSocketReceive, WinHttpWebSocketSend, WinHttpWebSocketShutdown,
  WinHttpWriteData. **wininet:** DeleteUrlCacheEntryA/W, FindFirstUrlCacheEntryA/W, GetUrlCacheEntryInfoA/W,
  HttpAddRequestHeadersA/W, HttpEndRequestA/W, HttpOpenRequestA/W, HttpQueryInfoA/W, HttpSendRequestA/W,
  HttpSendRequestExA/W, InternetAttemptConnect, InternetCanonicalizeUrlA/W, InternetCheckConnectionA/W,
  InternetCombineUrlA/W, InternetConnectA/W, InternetCreateUrlA/W, InternetErrorDlg, InternetGetConnectedState,
  InternetGetConnectedStateExA/W, InternetGetCookieA/W, InternetGetCookieExA/W, InternetGetLastResponseInfoA/W,
  InternetOpenUrlA/W, InternetQueryDataAvailable, InternetQueryOptionA/W, InternetReadFile, InternetReadFileExA/W,
  InternetSetCookieA/W, InternetSetCookieExA/W, InternetSetFilePointer, InternetSetOptionA/W,
  InternetTimeFromSystemTimeA/W, InternetTimeToSystemTimeA/W, InternetWriteFile, RetrieveUrlCacheEntryFileA/W.
  HTTP/1.1 mit TLS, Proxy, Weiterleitungen, Cookies, Basic-Anmeldung, gzip und deflate, synchron und asynchron, dazu
  WebSocket über WinHTTP. Die Funktionen für den Zwischenspeicher melden, dass nichts drin liegt; InternetErrorDlg
  zeigt kein Fenster. Grenzen: KI-PE-059.
- **Unterschriften lesen (2026-12-26, Test `signed_messages`, 64/32 Bit):** **crypt32:** CertNameToStrA/W,
  CryptDecodeObject, CryptDecodeObjectEx, CryptMsgClose, CryptMsgDuplicate, CryptMsgGetParam, CryptMsgOpenToDecode,
  CryptMsgUpdate, CryptQueryObject (Zertifikate, PKCS #7 und die Unterschrift in Programmdateien). Grenzen: KI-PE-037.
  **combase** (Test `modern_runtime`): RoGetActivationFactory liefert auch Windows.Management.Deployment.PackageManager.
- **XML-Dokumente (2026-12-26, Test `xml_documents`, 64/32 Bit):** **msxml6:** DllGetClassObject und die Klassen
  Msxml2.DOMDocument.6.0 und Msxml2.FreeThreadedDOMDocument.6.0 mit IXMLDOMDocument bis IXMLDOMDocument3, allen Knotenarten,
  Listen, Attributen, Fehlerangaben und XPath 1.0. Laden aus Text, Datei, Strom und Bytes, Speichern ebenso. Grenzen: KI-PE-084.
  **Umwandlungen und Schemas** (Test `xml_transforms_and_schemas`, Unit-Tests in xslt.rs und xsd.rs): Klassen
  Msxml2.XSLTemplate.6.0 und Msxml2.XMLSchemaCache.6.0, transformNode, transformNodeToObject, validate, validateNode.
- **Bekannte Ordner (2026-12-26, Test `office_parts`, 64/32 Bit):** Klasse KnownFolderManager mit IKnownFolderManager und
  IKnownFolder. Grenzen: KI-PE-087.
- **Installationshilfen (2026-12-26, Test `setup_helpers`, 64/32 Bit, Unit-Tests in setupparts.rs):** **setupapi:**
  SetupIterateCabinetW. **kernel32:** CreateMemoryResourceNotification, QueryMemoryResourceNotification, IsSystemResumeAutomatic.
  **shlwapi:** PathGetArgsA/W, PathGetCharTypeA/W. **iphlpapi:** CreateSortedAddressPairs. Von Hand am Installer von OneNote
  gesehen, ohne eigenen Test: **ole32:** CoEnableCallCancellation, CoDisableCallCancellation, CoCancelCall. **advapi32:**
  EnumDependentServicesW. **bcrypt:** BCryptResolveProviders, BCryptFreeBuffer. **cryptdll:** MD5Init, MD5Update, MD5Final.
  **powrprof:** PowerDeterminePlatformRole. **credui:** CredUIPromptForCredentialsW lehnt immer ab (KI-PE-057).
- **Unterschriften (2026-12-26, Test `certificate_chains`, Unit-Tests in authenticode.rs und certchain.rs):** WinVerifyTrust prüft
  auch Kabinette (D-176). CertGetEnhancedKeyUsage liest den Zweck wirklich, CertVerifyCertificateChainPolicy kennt
  CERT_CHAIN_POLICY_MICROSOFT_ROOT.
- **Rechte und Hilfen für Installer (2026-12-26, Test `private_object_rights_and_ntdll_helpers`, 64/32 Bit, Unit-Tests in
  private.rs, sddl.rs und rtl.rs):** **advapi32:** CreatePrivateObjectSecurity, CreatePrivateObjectSecurityEx,
  CreatePrivateObjectSecurityWithMultipleInheritance, SetPrivateObjectSecurity(Ex), DestroyPrivateObjectSecurity,
  ConvertStringSecurityDescriptorToSecurityDescriptorA/W (liest jetzt den ganzen Text), ConvertSecurityDescriptorToString-
  SecurityDescriptorA/W. **ntdll:** RtlRunOnceInitialize, RtlRunOnceBeginInitialize, RtlRunOnceComplete, RtlRunOnceExecuteOnce,
  RtlInitializeBitMap, RtlFindNextForwardRunClear, RtlNumberOfSetBits, RtlUpcaseUnicodeChar, RtlAllocateHeap, RtlFreeHeap,
  RtlInitializeSRWLock, RtlAcquireSRWLockExclusive/Shared, RtlReleaseSRWLockExclusive/Shared. **kernel32:** InitOnce* auch mit
  INIT_ONCE_ASYNC, GetCalendarInfoEx, GetNumberFormatW, GetCurrencyFormatW, IsDBCSLeadByte. **shlwapi:** PathAddExtensionW,
  PathRemoveArgsW, PathRemoveBlanksW. **ucrt/msvcrt:** fminf, fmaxf, isblank, _isctype. Grenzen: KI-PE-015.
- **Formate aufzählen und Text suchen (2026-12-26, Test `formats_and_text_search`, 64/32 Bit, Unit-Tests in nlsenum.rs):**
  **kernel32:** EnumCalendarInfoA/W, EnumCalendarInfoExW, EnumCalendarInfoExEx, GetCalendarInfoW (nur gregorianischer
  Kalender), EnumDateFormatsExEx, EnumTimeFormatsEx (Format aus den Einstellungen zuerst, weniger Vorschläge als Windows),
  FindNLSStringEx (Groß/klein, Akzente, zusammengesetzte Zeichen), SignalObjectAndWait, ApplicationRecoveryInProgress und
  -Finished (Rettung nach Absturz gibt es nicht). **ucrt/msvcrt:** _fpclass, modff, log1pf, iswascii, iswgraph, _towupper_l,
  _wcstod_l, wmemmove_s, _mbschr, _mbsrchr, _mbsstr, bsearch_s. **shell32:** SHRestricted (keine Richtlinien),
  SHGetPathFromIDListEx, IL* auch über ihre Nummern. **mpr:** WNetGetConnectionA/W, WNetGetUniversalNameW, WNetOpenEnumW,
  WNetEnumResourceW, WNetCloseEnum, WNetGetUserW, WNetGetLastErrorW, WNetGetProviderNameW, WNetGetNetworkInformationW,
  WNetGetResourceInformationW, WNetAddConnectionW, WNetAddConnection2W/3W, WNetUseConnectionW, WNetCancelConnectionW/2W.
  Netzlaufwerke gibt es nicht, die Funktionen melden das (KI-PE-089). **ole32:** CreateBindCtx (IBindCtx vollständig), CoWaitForMultipleHandles.
  **netapi32, davclnt:** DavGetHTTPFromUNCPath, DavGetUNCFromHTTPPath (nur Umrechnen der Schreibweise),
  DavRegisterAuthCallback, DavUnregisterAuthCallback (gefragt wird nie, es gibt keine Verbindungen über WebDAV).
- **Direkte Aufrufe von ntdll (2026-12-26, Test `native_calls`, 64/32 Bit, Unit-Tests in avl.rs und ntstr.rs):** **ntdll:**
  RtlCompareUnicodeString, RtlEqualUnicodeString, RtlPrefixUnicodeString, RtlCopyUnicodeString, RtlIntegerToUnicodeString,
  RtlIsNameInExpression, RtlInitializeGenericTableAvl, RtlInsertElementGenericTableAvl, RtlDeleteElementGenericTableAvl,
  RtlLookupElementGenericTableAvl, RtlEnumerateGenericTableAvl, RtlEnumerateGenericTableWithoutSplayingAvl,
  RtlGetElementGenericTableAvl, RtlNumberGenericTableElementsAvl, RtlIsGenericTableEmptyAvl, NtEnumerateKey,
  NtEnumerateValueKey, NtQueryKey (alle vier üblichen Klassen), NtRenameKey, NtFlushKey, NtDuplicateObject, NtSetEvent,
  NtSetInformationThread (Grundstufe und fremde Kennung), NtQuerySecurityObject, NtSetSecurityObject (KI-PE-015),
  NtNotifyChangeMultipleKeys lehnt ab (KI-PE-010). **kernel32:** FindFirstFileNameW, FindNextFileNameW (nur Dateien mit
  einem einzigen Namen), MultiByteToWideChar und WideCharToMultiByte mit CP_THREAD_ACP und CP_MACCP. **ucrt:**
  _get_heap_handle.
- **Paketordner (2026-12-26, Test `package_folders_over_system_folders`, 64/32 Bit, Unit-Test in pkgvfs.rs):** Programme aus
  einem Paket sehen dessen Ordner `VFS` über den Systemordnern (D-181).
- **Selbst angemeldete Produkte (2026-12-26, Test `products_registered_by_programs`, 64/32 Bit, Unit-Tests in registered.rs):**
  Die Auskünfte von **msi** (MsiGetProductCode, MsiGetComponentPath, MsiProvideQualifiedComponentEx, MsiQueryFeatureState, …)
  kennen auch Produkte, die ein Programm wie Office selbst in der Registry des Windows Installers anmeldet. Entfernen und
  reparieren kann Nocta sie nicht.
- **Windows Web Services (2026-12-26, Test `web_services_soap`, 64/32 Bit, Grenzen KI-PE-090):** **webservices:**
  WsAbandonMessage, WsAbortChannel, WsAbortServiceProxy, WsAddCustomHeader, WsAddErrorString, WsAddMappedHeader,
  WsAlloc, WsCall, WsCloseChannel, WsCloseServiceProxy, WsCreateChannel, WsCreateError, WsCreateHeap,
  WsCreateMessageForChannel, WsCreateReader, WsCreateServiceProxy, WsCreateServiceProxyFromTemplate, WsCreateWriter,
  WsDateTimeToFileTime, WsFileTimeToDateTime, WsFillReader, WsFindAttribute, WsFlushWriter, WsFreeChannel, WsFreeError,
  WsFreeHeap, WsFreeMessage, WsFreeReader, WsFreeServiceProxy, WsFreeWriter, WsGetChannelProperty, WsGetErrorProperty,
  WsGetErrorString, WsGetFaultErrorDetail, WsGetFaultErrorProperty, WsGetHeapProperty, WsGetMappedHeader,
  WsGetMessageProperty, WsGetReaderNode, WsGetReaderProperty, WsGetWriterProperty, WsInitializeMessage, WsOpenChannel,
  WsOpenServiceProxy, WsPullBytes, WsReadBytes, WsReadChars, WsReadElement, WsReadEndAttribute, WsReadEndElement,
  WsReadMessageEnd, WsReadMessageStart, WsReadNode, WsReadStartAttribute, WsReadStartElement, WsReadToStartElement,
  WsReadType, WsReadXmlBuffer, WsResetChannel, WsResetError, WsResetHeap, WsResetMessage, WsSetHeader, WsSetInput,
  WsSetInputToBuffer, WsSetOutput, WsSkipNode, WsWriteBytes, WsWriteChars, WsWriteElement, WsWriteEndAttribute,
  WsWriteEndElement, WsWriteMessageEnd, WsWriteMessageStart, WsWriteStartAttribute, WsWriteStartElement, WsWriteType,
  WsXmlStringEquals.
- **Fensterfunktionen für Office (2026-12-26, Test `modern_runtime`, 64/32 Bit):** **user32:** IsGUIThread, ShowWindowAsync,
  CopyAcceleratorTableA/W, CalculatePopupWindowPosition.
- **Eingebettete Browser-Komponente (2026-12-26, D-184, Test `web_browser_control`, 64/32 Bit, Grenzen KI-PE-091):**
  COM-Klassen „Shell.Explorer.2“ und „Shell.Explorer.1“ mit IWebBrowser2, IOleObject, IOleInPlaceObject,
  IOleInPlaceActiveObject, IOleControl, IPersistStreamInit, IOleCommandTarget, IServiceProvider, IViewObject2 (ohne Zeichnen) und
  DWebBrowserEvents2; Laden samt Kopfzeilen und Formulardaten, Umleitung auf Adressen, die nur das Programm versteht,
  `window.external`, Maus, Tastatur, Zwischenablage, neue Fenster. **ole32:** OleSetContainedObject, OleLockRunning. **urlmon:**
  CoInternetSetFeatureEnabled, CoInternetIsFeatureEnabled (werden gemerkt, ohne Wirkung).
- **Office-Installer (2026-12-27, Tests `accessibility_annotations` und `link_control`, 64/32 Bit, Grenzen KI-PE-095 und KI-PE-093):**
  COM-Klasse CAccPropServices mit IAccPropServices. **comctl32:** Klasse `SysLink` mit LM_HITTEST, LM_GETIDEALHEIGHT,
  LM_GETIDEALSIZE, LM_SETITEM, LM_GETITEM, NM_CLICK, NM_RETURN, LWS_RIGHT und LWS_IGNORERETURN; ICC_LINK_CLASS.
  **user32:** Knöpfe und STATIC-Felder, die das Programm selbst malt (BS_OWNERDRAW, SS_OWNERDRAW mit WM_DRAWITEM).
  WM_CHANGEUISTATE, WM_UPDATEUISTATE, WM_QUERYUISTATE (Fokusrahmen erst nach Tastaturbedienung).
- **Codepages mit MLang (2026-12-27, Test `code_pages_of_mlang`, 64/32 Bit, Grenzen KI-PE-094):** COM-Klasse CMultiLanguage mit
  IMultiLanguage, IMultiLanguage2, IMultiLanguage3, IMLangConvertCharset, IEnumCodePage und IEnumRfc1766. **mlang:**
  ConvertINetString, ConvertINetMultiByteToUnicode, ConvertINetUnicodeToMultiByte, IsConvertINetStringAvailable,
  LcidToRfc1766A/W, Rfc1766ToLcidA/W. **user32:** System-Bitmap OBM_CHECKBOXES (Test `frames_and_dibits`).

| Installer (von Hand, Wegwerf-Umgebung, 2026-12-24) | Art | Installieren | Entfernen |
|---|---|---|---|
| Node.js 22.24.0 | MSI (WiX 4) | ✓, npm im PATH, Reparatur ✓ | ✓ ohne Reste |
| Notepad++ 8.8.8 | NSIS | ✓ | ✓ |
| WinMerge 2.16.50 | Inno Setup 5 | ✓ | ✓ |
