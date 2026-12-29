//! Integrationstests: echte Windows-Programme, mit mingw-w64 aus `tests/pe/*.c` gebaut,
//! werden mit `nocta-run` ausgeführt. Ohne mingw-w64 werden die Tests mit Hinweis
//! übersprungen; in der CI ist mingw-w64 installiert und `NOCTA_REQUIRE_MINGW=1` gesetzt.

mod webserver;

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

fn src_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/pe")
}

/// mingw-Werkzeug für die Zielarchitektur der Tests: x86_64, mit `NOCTA_PE_TEST_ARCH=i686`
/// laufen dieselben Programme als 32-Bit-EXEs (W9, D-030).
fn mingw(tool: &str) -> String {
    let arch = std::env::var("NOCTA_PE_TEST_ARCH").unwrap_or_else(|_| "x86_64".into());
    format!("{arch}-w64-mingw32-{tool}")
}

/// Laufen die Tests als 32-Bit-EXEs?
fn i686() -> bool {
    mingw("gcc").starts_with("i686")
}

/// NSIS-Quelle in den Arbeitsordner kopieren; bei 32-Bit-Läufen als x86-Installer bauen
fn copy_nsis(f: &str, work: &Path) {
    let src = src_dir().join("nsis").join(f);
    if f.ends_with(".nsi") && mingw("gcc").starts_with("i686") {
        let t = std::fs::read_to_string(&src).unwrap().replace("Target amd64-unicode", "Target x86-unicode");
        std::fs::write(work.join(f), t).unwrap();
    } else {
        std::fs::copy(&src, work.join(f)).unwrap();
    }
}

/// Einsprung-Symbol für `-e`: i686 setzt C-Namen einen Unterstrich voran
fn entry_symbol(name: &str) -> &'static str {
    let s = if mingw("gcc").starts_with("i686") { format!("_{name}") } else { name.to_string() };
    Box::leak(s.into_boxed_str())
}

fn build(name: &str, out_name: &str, extra: &[&str]) -> Option<PathBuf> {
    let out_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pe");
    std::fs::create_dir_all(&out_dir).unwrap();
    let exe = out_dir.join(format!("{out_name}.exe"));
    let status = Command::new(mingw("gcc")).arg("-O2").arg("-o").arg(&exe).arg(src_dir().join(format!("{name}.c"))).args(extra).status();
    match status {
        Ok(s) if s.success() => Some(exe),
        Ok(s) => panic!("mingw-Build von {name} fehlgeschlagen: {s}"),
        Err(_) if std::env::var("NOCTA_REQUIRE_MINGW").is_ok() => {
            panic!("x86_64-w64-mingw32-gcc fehlt")
        }
        Err(_) => {
            eprintln!("ÜBERSPRUNGEN: x86_64-w64-mingw32-gcc nicht installiert");
            None
        }
    }
}

/// Baut eine Test-EXE mit einem beliebigen Compiler (clang für __try, g++ für C++).
fn build_with(compiler: &str, src: &str, out_name: &str, args: &[&str]) -> Option<PathBuf> {
    let out_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pe");
    std::fs::create_dir_all(&out_dir).unwrap();
    let exe = out_dir.join(format!("{out_name}.exe"));
    let status = Command::new(compiler).arg(src_dir().join(src)).args(args).arg("-o").arg(&exe).status();
    match status {
        Ok(s) if s.success() => Some(exe),
        Ok(s) => panic!("Build von {src} mit {compiler} fehlgeschlagen: {s}"),
        Err(_) if std::env::var("NOCTA_REQUIRE_MINGW").is_ok() => panic!("{compiler} fehlt"),
        Err(_) => {
            eprintln!("ÜBERSPRUNGEN: {compiler} nicht installiert");
            None
        }
    }
}

fn run(exe: &Path, flags: &[&str], args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_nocta-run")).args(flags).arg(exe).args(args).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn minimal_kernel32_program() {
    let Some(exe) = build("hello", "hello", &["-nostdlib", "-e", entry_symbol("start"), "-lkernel32"]) else {
        return;
    };
    let (code, out, err) = run(&exe, &["--strict"], &[]);
    assert_eq!((code, out.as_str()), (0, "Hallo von Nocta!\n"), "stderr: {err}");
}

#[test]
fn crt_program_with_arguments() {
    let Some(exe) = build("crt_hello", "crt_hello", &[]) else {
        return;
    };
    let (code, out, err) = run(&exe, &["--strict"], &["eins", "zwei drei"]);
    assert_eq!(code, 42, "stderr: {err}");
    assert!(out.starts_with("argc=3\n"), "{out}");
    assert!(out.contains("argv[1]=eins\nargv[2]=zwei drei\n"), "{out}");
    assert!(out.contains("malloc funktioniert\n"));
}

/// %p hat Zeigerbreite: 16 Ziffern in 64-Bit-, 8 in 32-Bit-Programmen
fn features_expected() -> String {
    if mingw("gcc").starts_with("i686") {
        FEATURES_EXPECTED.replace("0000000000001234", "00001234")
    } else {
        FEATURES_EXPECTED.to_string()
    }
}

const FEATURES_EXPECTED: &str = "ints: -12    42|7   |00ff 18446744073709551615
floats: 3.142 1.234568e+04 0.0001
snprintf: abc-z-% (7)
reloc: reloc
tls: 6
critical section ok
TlsGetValue: 0000000000001234
virtual: ok=1 old=4 now=2 size=4096
utf: 6 8 Grüße
lasterror: 1234
heap ok
qpf>0: 1
atexit lief
";

#[test]
fn feature_program() {
    let Some(exe) = build("features", "features", &[]) else {
        return;
    };
    let (code, out, err) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 7, "stderr: {err}");
    assert_eq!(out, features_expected());
    assert_eq!(err, "stderr geht\n");
}

#[test]
fn feature_program_relocated() {
    let Some(exe) = build("features", "features_reloc", &[]) else {
        return;
    };
    let (code, out, err) = run(&exe, &["--strict", "--report", "--force-relocate"], &[]);
    assert!(err.contains("(reloziert)"), "{err}");
    assert_eq!(code, 7, "stderr: {err}");
    assert_eq!(out, features_expected());
}

#[test]
fn missing_function_fails_loudly_when_called() {
    let Some(exe) = build("missing_import", "missing_import", &[]) else {
        return;
    };
    let (code, out, err) = run(&exe, &[], &[]);
    assert_eq!(out, "vor dem Aufruf\n");
    assert_eq!(code, 127);
    assert!(err.contains("kernel32!GetTapeStatus"), "{err}");
    // Im strikten Modus wird schon das Laden abgelehnt.
    let (code, _, err) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 2);
    assert!(err.contains("kernel32!GetTapeStatus"), "{err}");
}

#[test]
fn rejects_non_pe_files() {
    let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join("kein.exe");
    std::fs::write(&p, b"#!/bin/sh\necho nope\n").unwrap();
    let (code, _, err) = run(&p, &[], &[]);
    assert_eq!(code, 2);
    assert!(err.contains("keine gültige PE-Datei"), "{err}");
}

#[test]
fn file_system_api() {
    let Some(exe) = build("files", "files", &[]) else {
        return;
    };
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("files-run-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let c = tmp.join("c");
    std::fs::create_dir_all(&c).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_nocta-run"))
        .arg("--strict")
        .arg(&exe)
        .env("NOCTA_PE_DRIVE_C", &c)
        .current_dir(&tmp)
        .output()
        .unwrap();
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(out.status.code(), Some(0), "stdout:\n{stdout}\nstderr:\n{stderr}");
    for want in [
        "cwd=C:\\Spiele\n",
        "size=23 high=0\n",
        "gelesen=Datei\n",
        "fehlt=2\n",
        "pfad_fehlt=3\n",
        "existiert=80\n",
        "eintrag=./\n",
        "eintrag=../\n",
        "eintrag=Daten.TXT\n",
        "eintrag=Spielstand/\n",
        "sav=eins.sav\n",
        "env=ja\n",
        "modul_endet_mit_exe=1\n",
        "fertig\n",
    ] {
        assert!(stdout.contains(want), "fehlt {want:?} in:\n{stdout}");
    }
    // Die Datei liegt wirklich im Linux-Verzeichnis des Laufwerks C:
    assert_eq!(std::fs::read_to_string(c.join("Spiele/Daten.TXT")).unwrap(), "Hallo Datei\nZeile zwei\n");
    std::fs::remove_dir_all(&tmp).unwrap();
}

#[test]
fn crt_file_streams() {
    let Some(exe) = build("stdio", "stdio", &[]) else {
        return;
    };
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("stdio-run-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_nocta-run")).arg("--strict").arg(&exe).current_dir(&tmp).output().unwrap();
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(out.status.code(), Some(0), "stdout:\n{stdout}\nstderr:\n{stderr}");
    // 300 Zeilen "Zeile N\r\n": 9 Ziffern×1 + 90×2 + 201×3 = 792 Ziffern, + 300×8 + "Ende"
    for want in [
        "binaer=3196\n",
        "crlf=1\n",
        "z300=Zeile 300\n",
        "zeilen=301 letzte=Ende\n",
        "feof=1 ferror=0\n",
        "pos2=9\n",
        "nach_seek=Zeile 2\n",
        "ende=Ende!\n",
        "anfang=ZEILE 1\n",
        "errno_fehlt=2\n",
        "fertig\n",
    ] {
        assert!(stdout.contains(want), "fehlt {want:?} in:\n{stdout}");
    }
    assert_eq!(std::fs::read_to_string(tmp.join("rest.txt")).unwrap(), "ungeleert");
    std::fs::remove_dir_all(&tmp).unwrap();
}

#[test]
fn threads_and_sync() {
    let Some(exe) = build("threads", "threads", &[]) else {
        return;
    };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    for want in [
        "zaehler=40000\n",
        "thread0=8\n",
        "thread3=11\n",
        "haupt_tls=7 slot=1234\n",
        "exitthread=42\n",
        "aktiv=259\n",
        "event=1\n",
        "multi_any=1\n",
        "name_existiert=1\n",
        "verlassen=1\n",
        "verbraucht=5050\n",
        "beginthreadex=42\n",
        "fertig\n",
    ] {
        assert!(stdout.contains(want), "fehlt {want:?} in:\n{stdout}");
    }
}

/// Grundlagen für Delphi-/Inno-Setup-Programme (KI-PE-015): Fensterliste, Eigenschaften,
/// Zeit, Versionsressource (per windres eingebunden), Sicherheitsbeschreibung, 8-Bit-DIB, Schriften.
#[test]
fn delphi_basics() {
    let out_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pe");
    std::fs::create_dir_all(&out_dir).unwrap();
    let res = out_dir.join(format!("delphi_basics_{}.o", if i686() { "x86" } else { "x64" }));
    match Command::new(mingw("windres")).arg(src_dir().join("delphi_basics.rc")).args(["-O", "coff", "-o"]).arg(&res).status() {
        Ok(s) if s.success() => {}
        Ok(s) => panic!("windres fehlgeschlagen: {s}"),
        Err(_) if std::env::var("NOCTA_REQUIRE_MINGW").is_ok() => panic!("windres fehlt"),
        Err(_) => return eprintln!("ÜBERSPRUNGEN: windres nicht installiert"),
    }
    let res = res.to_string_lossy().into_owned();
    let Some(exe) = build("delphi_basics", "delphi_basics", &[&res, "-lversion", "-lgdi32"]) else {
        return;
    };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    for want in [
        "rechtecke=ok\n",
        "kinder=3\n",
        "abgebrochen=2\n",
        "fenster=ok\n",
        "filetime=133536836967890000\n",
        "dos=585d 645c\n",
        "zeit=ok\n",
        "version=6.4.3\n",
        "produkt=Nocta-Test (11)\n",
        "sicherheit=ok\n",
        "pixel=0 1 1 0 / 0\n",
        "getpixel=00ff00\n",
        "dib=ok\n",
        "schriften=4\n",
        "consolas=2\n",
        "fertig\n",
    ] {
        assert!(stdout.contains(want), "fehlt {want:?} in:\n{stdout}");
    }
}

/// Bausteine für den Inno-Setup-Installer, Teil 3: Regionen/Clipping, Ursprung, ROP, Polygone,
/// Owner-Draw-Listenfelder, RichEdit mit RTF, bekannte Ordner, Rechnername, ECDSA (bcrypt),
/// FormatMessage-Fehlerfall, VirtualFree.
#[test]
fn inno_parts() {
    let Some(exe) = build("inno_parts", "inno_parts", &["-lgdi32", "-lbcrypt", "-lshell32", "-lole32"]) else {
        return;
    };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    for want in [
        "regionen=ok\n",
        "clipping=ok\n",
        "ursprung=ok\n",
        "rop=ok\n",
        "polygon=ok\n",
        "ownerdraw=ok\n",
        "richedit=zeilen\n",
        "richedit_rtf=ok\n",
        "programme=ok\n",
        "rechnername=ok\n",
        "ecdsa=ok\n",
        "formatmessage=ok\n",
        "virtualfree=ok\n",
        "fertig\n",
    ] {
        assert!(stdout.contains(want), "fehlt {want:?} in:\n{stdout}");
    }
}

/// Mitgelieferte DLLs (KI-PE-018): Importe aus einer PE-DLL, die selbst eine weitere DLL
/// importiert, LoadLibrary/GetProcAddress (Name, Ordinal, Weiterleitung, Daten), DllMain.
#[test]
fn app_dlls() {
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("dlls_{}", if i686() { "x86" } else { "x64" }));
    std::fs::create_dir_all(&work).unwrap();
    let d = src_dir().join("dll");
    let gcc = |args: &[&std::ffi::OsStr]| Command::new(mingw("gcc")).args(args).status();
    let o = |s: &str| work.join(s).into_os_string();
    let steps: [Vec<std::ffi::OsString>; 3] = [
        vec!["-O2".into(), "-shared".into(), "-o".into(), o("dep.dll"), d.join("dep.c").into()],
        vec!["-O2".into(), "-shared".into(), "-o".into(), o("lib.dll"), d.join("lib.c").into(), d.join("lib.def").into(), o("dep.dll")],
        vec!["-O2".into(), "-o".into(), o("user.exe"), d.join("user.c").into(), o("lib.dll")],
    ];
    for s in &steps {
        let a: Vec<&std::ffi::OsStr> = s.iter().map(|x| x.as_os_str()).collect();
        match gcc(&a) {
            Ok(st) if st.success() => {}
            Ok(st) => panic!("mingw-Build fehlgeschlagen: {st} ({s:?})"),
            Err(_) if std::env::var("NOCTA_REQUIRE_MINGW").is_ok() => panic!("mingw fehlt"),
            Err(_) => return eprintln!("ÜBERSPRUNGEN: mingw nicht installiert"),
        }
    }
    let (code, stdout, stderr) = run(&work.join("user.exe"), &[], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    for want in ["import=5 42\n", "daten=42\n", "attach=1\n", "pfad=ok\n", "getprocaddress=ok\n", "threads=11\n", "fertig\n"] {
        assert!(stdout.contains(want), "fehlt {want:?} in:\n{stdout}\nstderr:\n{stderr}");
    }
    // Prozessende: DLL_PROCESS_DETACH, zuerst lib.dll, dann ihre Abhängigkeit
    assert!(stdout.ends_with("fertig\nlib-detach\ndep-detach\n"), "{stdout}");
}

/// Kernfunktionen für ISCC und die MSVC-Laufzeit: Konsolenmodus, Umgebungsblock, Zeitgeber,
/// SList, OpenProcess, Codepages, Task-Allokator.
#[test]
fn kernel_misc() {
    let Some(exe) = build("kernel_misc", "kernel_misc", &["-lole32", "-lshell32", "-luuid"]) else {
        return;
    };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    for want in
        ["konsole=ok\n", "umgebung=ok\n", "zeitgeber=ok\n", "slist=ok\n", "openprocess=ok\n", "codepage=ok\n", "imalloc=ok\n", "fertig\n"]
    {
        assert!(stdout.contains(want), "fehlt {want:?} in:\n{stdout}");
    }
}

/// Überlappte E/A: Datei, benannte Pipe am Completion Port, Netzwerk, Ordnerüberwachung
#[test]
fn overlapped_io() {
    let Some(exe) = build("overlapped", "overlapped", &["-lws2_32"]) else {
        return;
    };
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("overlapped");
    std::fs::create_dir_all(&work).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_nocta-run")).arg("--strict").arg(&exe).current_dir(&work).output().unwrap();
    let out = String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
    assert_eq!(out, "datei=ok\npipe=ok\nabbrechen=ok\nnetz=ok\nordner=ok\nfertig\n", "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(o.status.code(), Some(0));
}

/// Speicherverwaltung, Jobs, angehaltene Prozesse, Fasern, WaitOnAddress, CancelSynchronousIo
#[test]
fn runtime_services() {
    let Some(exe) = build("runtime", "runtime", &["-lsynchronization", "-lrpcrt4"]) else {
        return;
    };
    let (code, out, err) = run(&exe, &["--strict"], &[]);
    assert_eq!(
        out, "speicher=ok\nangehalten\nkind laeuft\njob=ok\nwarten=ok\nabbruch=ok\nsystem=ok\nfasern=ok\nfertig\n",
        "stderr:\n{err}"
    );
    assert_eq!(code, 0);
}

/// 3D-Ränder, Standardsymbole, Fokusrahmen, GetDIBits/SetDIBits
#[test]
fn frames_and_dibits() {
    let Some(exe) = build("frames", "frames", &["-lgdi32"]) else {
        return;
    };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    for want in ["rand=ok\n", "symbole=ok\n", "fokus=ok\n", "dibits=ok\n", "systembitmaps=ok\n", "fertig\n"] {
        assert!(stdout.contains(want), "fehlt {want:?} in:\n{stdout}");
    }
}

/// Fenster-Hooks (SetWindowsHookEx) im eigenen Prozess
#[test]
fn window_hooks() {
    let Some(exe) = build("hooks", "hooks", &[]) else {
        return;
    };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    for want in ["cbt=ok\n", "callwndproc=ok\n", "getmessage=ok\n", "tastatur=ok\n", "abgelehnt=ok\n", "fertig\n"] {
        assert!(stdout.contains(want), "fehlt {want:?} in:\n{stdout}");
    }
}

/// Ressourcen in einer Kopie des Programms ändern, aufzählen, Kopie starten; FLS; Pfad-Hilfen
#[test]
fn update_resources_fls_paths() {
    let Some(exe) = build("resupdate", "resupdate", &["-lshell32"]) else {
        return;
    };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    for want in ["ressourcen=ok\n", "lauffaehig=ok\n", "fls=ok\n", "pfade=ok\n", "fertig\n"] {
        assert!(stdout.contains(want), "fehlt {want:?} in:\n{stdout}");
    }
}

/// shlwapi.dll: Pfad- und Zeichenkettenhelfer
#[test]
fn shlwapi_paths() {
    let Some(exe) = build("shlwapi", "shlwapi", &["-lshlwapi"]) else {
        return;
    };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    for want in ["pfade=ok\n", "ansi=ok\n", "dateisystem=ok\n", "zeichen=ok\n", "fertig\n"] {
        assert!(stdout.contains(want), "fehlt {want:?} in:\n{stdout}");
    }
}

/// Vererbte Rechte eigener Objekte, RtlRunOnce und Bitfelder, Kalender und Zahlen nach LCID
#[test]
fn private_object_rights_and_ntdll_helpers() {
    let Some(exe) = build("erbrecht", "erbrecht", &["-lshlwapi"]) else {
        return;
    };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "ntdll=ok\nrechte=ok\nformate=ok\npfade=ok\n");
}

/// Fensternachrichten zwischen zwei Prozessen (FindWindow, SendMessage, WM_COPYDATA,
/// SendNotifyMessage, PostMessage); Fenster werden nie angezeigt.
#[test]
fn window_messages_between_processes() {
    let Some(exe) = build("ipc", "ipc", &[]) else {
        return;
    };
    let rt = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ipc_rt");
    std::fs::create_dir_all(&rt).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_nocta-run")).arg(&exe).env("XDG_RUNTIME_DIR", &rt).output().unwrap();
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(out.status.code(), Some(0), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("kind=ok\n") && stdout.contains("eltern=ok\n"), "stdout:\n{stdout}\nstderr:\n{stderr}");
}

#[test]
fn processes_and_pipes() {
    let Some(exe) = build("proc", "proc", &[]) else {
        return;
    };
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("proc-run-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_nocta-run")).arg("--strict").arg(&exe).current_dir(&tmp).output().unwrap();
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(out.status.code(), Some(0), "stdout:\n{stdout}\nstderr:\n{stderr}");
    for want in [
        "pipe_ende=1\n",
        "kind argc=4 [zwei Worte] [a\"b] env=ja cwd_ok=1\n",
        "kind cmdline=\"",
        "\" kind \"zwei Worte\" a\\\"b\n",
        "kind_exit=7 pid_ok=1\n",
        "fehlt=2\n",
        "kein_pe=193\n",
        "laeuft=259\n",
        "beendet=99\n",
        "fertig\n",
    ] {
        assert!(stdout.contains(want), "fehlt {want:?} in:\n{stdout}");
    }
    std::fs::remove_dir_all(&tmp).unwrap();
}

const UCRT_LIBS: &[&str] = &["-D_UCRT", "-nodefaultlibs", "-lucrt", "-lmingw32", "-lmingwex", "-lgcc", "-lkernel32", "-lucrt"];

#[test]
fn ucrt_program() {
    let Some(exe) = build("ucrt", "ucrt", UCRT_LIBS) else {
        return;
    };
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ucrt-run-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_nocta-run")).arg("--strict").arg(&exe).arg("hallo").current_dir(&tmp).output().unwrap();
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(out.status.code(), Some(4), "stdout:\n{stdout}\nstderr:\n{stderr}");
    for want in [
        "argc=2 arg1=hallo\n",
        "exp=1.234500e+03 g=0.0001234\n",
        "snprintf=26 [abcdefghijklmno]\n",
        "laenge=9\n",
        "wide=Grüße 7\n",
        "textmodus=1\n",
        "atexit2\natexit1\n",
    ] {
        assert!(stdout.contains(want), "fehlt {want:?} in:\n{stdout}");
    }
    std::fs::remove_dir_all(&tmp).unwrap();
}

#[test]
fn msvc_style_startup() {
    let Some(exe) = build(
        "msvc_start",
        "msvc_start",
        &["-nostartfiles", "-nodefaultlibs", "-e", entry_symbol("mainCRTStartup"), "-lucrt", "-lkernel32"],
    ) else {
        return;
    };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &["x", "letztes"]);
    assert_eq!(code, 9, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "schritte=12 argc=3 env=1\nletztes\nonexit2\nonexit1\ncrt_atexit\n");
}

#[test]
fn crt_math_msvcrt_and_ucrt() {
    for (out, extra) in [
        ("math_msvcrt", &["-fno-builtin"][..]),
        (
            "math_ucrt",
            &["-fno-builtin", "-D_UCRT", "-nodefaultlibs", "-lucrt", "-lmingw32", "-lmingwex", "-lgcc", "-lkernel32", "-lucrt"][..],
        ),
    ] {
        let Some(exe) = build("math", out, extra) else {
            return;
        };
        let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
        assert_eq!((code, stdout.as_str()), (0, "mathe=ok\n"), "{out}: stderr:\n{stderr}");
    }
}

#[test]
fn scanf_family_msvcrt_and_ucrt() {
    use std::io::Write;
    for (out, extra) in [("scanf_msvcrt", &[][..]), ("scanf_ucrt", UCRT_LIBS)] {
        let Some(exe) = build("scanf", out, extra) else {
            return;
        };
        let tmp = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{out}-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_nocta-run"))
            .arg("--strict")
            .arg(&exe)
            .current_dir(&tmp)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(b"Linus 19\n").unwrap();
        let o = child.wait_with_output().unwrap();
        let (stdout, stderr) = (String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        assert_eq!(o.status.code(), Some(0), "{out}: {stdout}\n{stderr}");
        assert_eq!(
            stdout,
            "r=6 a=17 b=-16 x=255 d=3.25 f=0.010 w=hallo\nr=2 key=name val=Nocta OS n=15\nr=1 big=9000000000\nleer=-1 fehl=0\n\
             datei summe=60 ende=-1\nstdin Linus 19\n",
            "{out}"
        );
        std::fs::remove_dir_all(&tmp).unwrap();
    }
}

const SEH_EXPECTED: &str = "filter av code=C0000005
av gefangen
filter innen code=C0000005
filter aussen code=C0000005
finally innen abnormal=1
aussen gefangen, finally=1
raise gefangen E0000001
div gefangen C0000094
normal
finally normal abnormal=0
veh sieht E0000042, weiter
nach veh
fortgesetzt retry=1
thread: gefangen E0000001
thread exit=7
schleife 1000
";

#[test]
fn structured_exception_handling() {
    let Some(exe) = build_with(
        "clang",
        "seh.c",
        "seh",
        &["--target=x86_64-w64-mingw32", "-fms-extensions", "-fasync-exceptions", "-O1", "-Wno-everything"],
    ) else {
        return;
    };
    let (code, out, err) = run(&exe, &["--strict"], &[]);
    assert_eq!((code, out.as_str()), (0, SEH_EXPECTED), "stderr: {err}");
}

#[test]
fn cxx_exceptions_gpp() {
    let Some(exe) = build_with(&mingw("g++"), "cxx_exceptions.cpp", "cxx_exceptions", &["-O1", "-static"]) else {
        return;
    };
    let (code, out, err) = run(&exe, &[], &[]);
    assert_eq!(code, 0, "stderr: {err}");
    assert_eq!(
        out,
        "destruktor tief\ndestruktor tief\ndestruktor tief\ndestruktor tief\ngefangen: kaputt in der tiefe\nint 42\nrethrow innen\naussen innen\nschleife 500\n"
    );
}

#[test]
fn unhandled_exception() {
    let Some(exe) = build("unhandled", "unhandled", &[]) else {
        return;
    };
    // Windows-Exitcode 0xC0000005; Linux reicht nur das unterste Byte weiter
    let state = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("absturz-{}", mingw("gcc")));
    let _ = std::fs::remove_dir_all(&state);
    let o = Command::new(env!("CARGO_BIN_EXE_nocta-run")).arg("--strict").arg(&exe).env("XDG_STATE_HOME", &state).output().unwrap();
    assert_eq!((o.status.code(), &o.stdout[..]), (Some(5), &b"vor absturz\n"[..]));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("Zugriffsverletzung (Schreiben nach 0x8)"), "{err}");
    // Der Absturzbericht nennt die Stelle, den Speicher und bei 64 Bit die Aufrufkette bis zum Programmeinstieg
    let files: Vec<_> = std::fs::read_dir(state.join("nocta/windows")).unwrap().flatten().collect();
    assert_eq!(files.len(), 1);
    let report = std::fs::read_to_string(files[0].path()).unwrap().to_lowercase();
    assert!(report.contains("schreiben nach 0x8") && report.contains("nicht belegt"), "{report}");
    if !i686() {
        let chain = report.split("aufrufkette\n").nth(1).unwrap().split("\nregister").next().unwrap();
        assert!(chain.lines().filter(|l| l.contains("unhandled.exe+0x")).count() >= 3, "{report}");
    }
    let (code, out, err) = run(&exe, &["--strict"], &["filter"]);
    assert_eq!((code, out.as_str(), err.as_str()), (5, "vor absturz\ntop-filter C0000005\n", ""));
}

/// MSVC-ABI-C++ ohne MSVC: clang (Ziel x86_64-pc-windows-msvc), Importbibliotheken mit
/// llvm-dlltool, Linken mit lld-link.
fn build_msvc_eh() -> Option<PathBuf> {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pe-msvc");
    std::fs::create_dir_all(&dir).unwrap();
    // 32 Bit: stdcall-Namen mit @n, Importnamen ohne Dekoration (-k)
    let x86 = i686();
    let (vcrt, k32, machine, target) = if x86 {
        (
            "_CxxThrowException@8\n__CxxFrameHandler3\n__std_terminate\n",
            "GetStdHandle@4\nWriteFile@20\nExitProcess@4\n",
            "i386",
            "i686-pc-windows-msvc",
        )
    } else {
        (
            "_CxxThrowException\n__CxxFrameHandler3\n__std_terminate\n",
            "GetStdHandle\nWriteFile\nExitProcess\n",
            "i386:x86-64",
            "x86_64-pc-windows-msvc",
        )
    };
    std::fs::write(dir.join("vcrt.def"), format!("LIBRARY vcruntime140.dll\nEXPORTS\n{vcrt}")).unwrap();
    std::fs::write(dir.join("k32.def"), format!("LIBRARY kernel32.dll\nEXPORTS\n{k32}")).unwrap();
    let dlltool = |def: &str, lib: &str| -> Vec<String> {
        let mut a: Vec<String> = vec!["-m".into(), machine.into(), "-d".into(), def.into(), "-l".into(), lib.into()];
        if x86 {
            a.insert(0, "-k".into());
        }
        a
    };
    let mut link: Vec<String> =
        ["/nologo", "/entry:start", "/subsystem:console", "/nodefaultlib", "eh.o", "vcrt.lib", "k32.lib", "/out:msvc_eh.exe"]
            .iter()
            .map(|s| s.to_string())
            .collect();
    if x86 {
        link.push("/safeseh:no".into());
    }
    let steps: Vec<(&str, Vec<String>)> = vec![
        ("llvm-dlltool", dlltool("vcrt.def", "vcrt.lib")),
        ("llvm-dlltool", dlltool("k32.def", "k32.lib")),
        (
            "clang",
            vec![
                format!("--target={target}"),
                "-O1".into(),
                "-fexceptions".into(),
                "-fcxx-exceptions".into(),
                "-fno-builtin".into(),
                "-c".into(),
                src_dir().join("msvc_eh.cpp").to_string_lossy().into_owned(),
                "-o".into(),
                "eh.o".into(),
            ],
        ),
        ("lld-link", link),
    ];
    for (tool, args) in steps {
        match Command::new(tool).args(&args).current_dir(&dir).status() {
            Ok(s) if s.success() => {}
            Ok(s) => panic!("{tool} fehlgeschlagen: {s}"),
            Err(_) if std::env::var("NOCTA_REQUIRE_MINGW").is_ok() => panic!("{tool} fehlt"),
            Err(_) => {
                eprintln!("ÜBERSPRUNGEN: {tool} nicht installiert");
                return None;
            }
        }
    }
    Some(dir.join("msvc_eh.exe"))
}

/// MSVC-SEH (`__try`/`__except`/`__finally`) mit clang/lld-link: 32 Bit über `_except_handler3`,
/// mit `eh4` über `_except_handler4` (/GS-Art: ScopeTable mit dem Sicherheitscookie verknüpft).
/// clang erzeugt für x86 selbst nur EH3; für EH4 wird die Personality im LLVM-IR getauscht.
fn build_seh_msvc(eh4: bool) -> Option<PathBuf> {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(if eh4 { "pe-seh-msvc4" } else { "pe-seh-msvc" });
    std::fs::create_dir_all(&dir).unwrap();
    let x86 = i686();
    let (crt, k32, machine, target) = if x86 {
        (
            if eh4 { "_except_handler4_common\n" } else { "_except_handler3\n" },
            "ExitProcess@4\nRaiseException@16\n",
            "i386",
            "i686-pc-windows-msvc",
        )
    } else {
        ("__C_specific_handler\n", "ExitProcess\nRaiseException\n", "i386:x86-64", "x86_64-pc-windows-msvc")
    };
    std::fs::write(dir.join("crt.def"), format!("LIBRARY msvcrt.dll\nEXPORTS\n{crt}")).unwrap();
    std::fs::write(dir.join("k32.def"), format!("LIBRARY kernel32.dll\nEXPORTS\n{k32}")).unwrap();
    let dlltool = |def: &str, lib: &str| -> Vec<String> {
        let mut a: Vec<String> = vec!["-m".into(), machine.into(), "-d".into(), def.into(), "-l".into(), lib.into()];
        if x86 {
            a.insert(0, "-k".into());
        }
        a
    };
    let mut link: Vec<String> =
        ["/nologo", "/entry:mainCRTStartup", "/subsystem:console", "/nodefaultlib", "seh.o", "crt.lib", "k32.lib", "/out:seh_msvc.exe"]
            .iter()
            .map(|s| s.to_string())
            .collect();
    if x86 {
        link.push("/safeseh:no".into());
    }
    let cc = |src: String, out: &str| -> Vec<String> {
        vec![format!("--target={target}"), "-O1".into(), "-fno-builtin".into(), "-c".into(), src, "-o".into(), out.into()]
    };
    let src = src_dir().join("seh_msvc.c").to_string_lossy().into_owned();
    let mut steps: Vec<(&str, Vec<String>)> =
        vec![("llvm-dlltool", dlltool("crt.def", "crt.lib")), ("llvm-dlltool", dlltool("k32.def", "k32.lib"))];
    if eh4 {
        let mut ir = cc(src, "seh.ll");
        ir.splice(3..4, ["-S".to_string(), "-emit-llvm".to_string()]);
        steps.push(("clang", ir));
        steps.push(("sed", vec!["-i".into(), "s/_except_handler3/_except_handler4/g".into(), "seh.ll".into()]));
        steps.push(("clang", vec![format!("--target={target}"), "-O1".into(), "-c".into(), "seh.ll".into(), "-o".into(), "seh.o".into()]));
        steps.push(("clang", cc(src_dir().join("eh4_stub.c").to_string_lossy().into_owned(), "stub.o")));
        link.insert(5, "stub.o".into());
    } else {
        steps.push(("clang", cc(src, "seh.o")));
    }
    steps.push(("lld-link", link));
    for (tool, args) in steps {
        match Command::new(tool).args(&args).current_dir(&dir).status() {
            Ok(s) if s.success() => {}
            Ok(s) => panic!("{tool} fehlgeschlagen: {s}"),
            Err(_) if std::env::var("NOCTA_REQUIRE_MINGW").is_ok() => panic!("{tool} fehlt"),
            Err(_) => {
                eprintln!("ÜBERSPRUNGEN: {tool} nicht installiert");
                return None;
            }
        }
    }
    Some(dir.join("seh_msvc.exe"))
}

#[test]
fn msvc_structured_exceptions() {
    for eh4 in [false, true] {
        if eh4 && !i686() {
            continue; // EH4 gibt es nur in x86
        }
        let Some(exe) = build_seh_msvc(eh4) else {
            return;
        };
        let (code, _out, err) = run(&exe, &["--strict"], &[]);
        assert_eq!(code, 5, "eh4={eh4} stderr: {err}");
    }
}

#[test]
fn msvc_cxx_exceptions() {
    let Some(exe) = build_msvc_eh() else {
        return;
    };
    let (code, out, err) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stderr: {err}");
    assert_eq!(
        out,
        "int 42\n~Guard tief0\n~Guard tief\n~Guard tief\nBase& code=7\ncopy\nCopyable v=1005\n~Copyable\n~Copyable\ncatch(...)\ninnen 11\naussen 11\nschleife 200\nverschachtelt 42\n~Copyable\n~Guard tief0\naus Funktion\nweiter 21\n~Guard im catch\nwieder 21\nersetzt 5\n"
    );
}

// ---- W6: Fensterprogramm im headless-Compositor ----------------------------------------------

/// Compositor-Prozess (headless), wird beim Verlassen beendet.
struct Compositor {
    child: std::process::Child,
    runtime: PathBuf,
    socket: String,
}
impl Drop for Compositor {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.runtime);
    }
}

fn compositor_bin() -> PathBuf {
    // Liegt im selben Zielordner wie nocta-run (cargo build/test --workspace baut ihn mit).
    let p = Path::new(env!("CARGO_BIN_EXE_nocta-run")).with_file_name("nocta-compositor");
    assert!(p.exists(), "{} fehlt – zuerst `cargo build -p nocta-compositor` (die CI baut den ganzen Workspace)", p.display());
    p
}

fn start_compositor() -> Compositor {
    start_compositor_layout("us")
}
/// Compositor mit einer bestimmten Tastaturbelegung
fn start_compositor_layout(layout: &str) -> Compositor {
    use std::io::BufRead;
    // Tests laufen parallel: jeder Compositor bekommt eigenen Ordner und Socket
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let runtime = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("gui-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&runtime).unwrap();
    let socket = format!("nocta-pe-gui-{}-{n}", std::process::id());
    let mut child = Command::new(compositor_bin())
        .args(["--backend", "headless", "--size", "800x600", "--socket", &socket, "--ipc"])
        .arg(runtime.join("ipc.sock"))
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("XKB_DEFAULT_LAYOUT", layout)
        .env("RUST_LOG", "warn")
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("Compositor startet");
    let mut line = String::new();
    std::io::BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    assert!(line.starts_with("WAYLAND_DISPLAY="), "unerwartete Ausgabe: {line}");
    Compositor { child, runtime, socket }
}

fn ipc(c: &Compositor, req: serde_json::Value) -> serde_json::Value {
    use std::io::{BufRead, Write};
    let mut s = std::os::unix::net::UnixStream::connect(c.runtime.join("ipc.sock")).expect("IPC");
    writeln!(s, "{req}").unwrap();
    let mut line = String::new();
    std::io::BufReader::new(&s).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}

fn pixel(c: &Compositor, x: u32, y: u32) -> [u8; 3] {
    let shot = c.runtime.join("shot.png");
    assert_eq!(ipc(c, serde_json::json!({"cmd": "screenshot", "path": shot}))["ok"], true);
    let dec = png::Decoder::new(std::fs::File::open(&shot).unwrap());
    let mut r = dec.read_info().unwrap();
    let mut buf = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).unwrap();
    let i = ((y * info.width + x) * 4) as usize;
    [buf[i], buf[i + 1], buf[i + 2]]
}

/// Wartet, bis die Programmausgabe eine Zeile enthält (Ausgabe läuft in einem Lesethread).
fn wait_line(lines: &std::sync::mpsc::Receiver<String>, seen: &mut Vec<String>, want: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !seen.iter().any(|l| l.starts_with(want)) {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        match lines.recv_timeout(left) {
            Ok(l) => seen.push(l),
            Err(_) => panic!("„{want}“ kam nicht; bisher: {seen:?}"),
        }
    }
}

#[test]
fn win32_window_paints_and_reacts() {
    use std::io::BufRead;
    let Some(exe) = build("gui", "gui", &["-mwindows"]) else {
        return;
    };
    let c = start_compositor();
    /// Programm auch bei fehlgeschlagener Prüfung beenden
    struct Prog(std::process::Child);
    impl Drop for Prog {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut prog = Prog(
        Command::new(env!("CARGO_BIN_EXE_nocta-run"))
            .arg(&exe)
            .env("XDG_RUNTIME_DIR", &c.runtime)
            .env("WAYLAND_DISPLAY", &c.socket)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let out = prog.0.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for l in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            let _ = tx.send(l);
        }
    });
    let mut seen = Vec::new();
    wait_line(&rx, &mut seen, "paint 1 blau 300x215");

    // Fenster ist da: Titel aus CreateWindowExW, app_id aus dem Programmnamen, Client 316x254 minus Rahmen
    // Der Compositor platziert das Fenster nach dem ersten Puffer – kurz darauf warten
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let win = loop {
        let w = ipc(&c, serde_json::json!({"cmd": "windows"}));
        if let Some(win) = w["windows"].as_array().unwrap().iter().find(|w| w["title"] == "Nocta GUI Test") {
            break win.clone();
        }
        assert!(std::time::Instant::now() < deadline, "Fenster erscheint nicht: {w}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    assert_eq!(win["app_id"], "gui");
    assert_eq!((win["width"].as_i64(), win["height"].as_i64()), (Some(300), Some(215)));
    let (x, y) = (win["x"].as_u64().unwrap() as u32, win["y"].as_u64().unwrap() as u32);

    // Gemalt (Öffnen-Animation abwarten): blauer Hintergrund, rotes Rechteck (20,20)-(120,80) mit schwarzem Rand
    std::thread::sleep(std::time::Duration::from_millis(600));
    assert_eq!(pixel(&c, x + 200, y + 150), [0, 0, 255]);
    assert_eq!(pixel(&c, x + 60, y + 50), [255, 0, 0]);
    assert_eq!(pixel(&c, x + 20, y + 50), [0, 0, 0]);

    // Klick im Client: Koordinaten kommen relativ zum Client an, Fenster wird grün
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": x + 200, "y": y + 150, "button": "press"}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": x + 200, "y": y + 150, "button": "release"}));
    wait_line(&rx, &mut seen, "click 200 150");
    wait_line(&rx, &mut seen, "paint 3 gruen");
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(pixel(&c, x + 200, y + 150), [0, 200, 0]);

    // Taste A (evdev 30) → WM_CHAR 'a' über TranslateMessage
    ipc(&c, serde_json::json!({"cmd": "key", "code": 30, "state": "press"}));
    ipc(&c, serde_json::json!({"cmd": "key", "code": 30, "state": "release"}));
    wait_line(&rx, &mut seen, "char a");

    // Super+Q (Compositor schickt xdg_toplevel.close): WM_CLOSE → DestroyWindow → WM_QUIT(7)
    for (code, st) in [(125, "press"), (16, "press"), (16, "release"), (125, "release")] {
        ipc(&c, serde_json::json!({"cmd": "key", "code": code, "state": st}));
    }
    wait_line(&rx, &mut seen, "destroy");
    wait_line(&rx, &mut seen, "quit 7");
    assert_eq!(prog.0.wait().unwrap().code(), Some(7));
}

/// Einfügemarke: wird über das Bild gelegt (invertiert) und verschwindet mit HideCaret
#[test]
fn caret_is_drawn_and_hidden() {
    let Some(exe) = build("caret", "caret", &["-mwindows"]) else {
        return;
    };
    let c = start_compositor();
    let (_prog, rx) = spawn_gui(&c, &exe);
    let mut seen = Vec::new();
    wait_line(&rx, &mut seen, "bereit");
    assert!(seen.iter().any(|l| l == "api=ok"), "{seen:?}");
    let win = find_window(&c, "Nocta Caret Test");
    let (x, y) = (win["x"].as_u64().unwrap() as u32, win["y"].as_u64().unwrap() as u32);
    std::thread::sleep(std::time::Duration::from_millis(600));
    // Marke 4×20 bei (50, 40): Weiß invertiert = Schwarz; daneben Weiß
    assert_eq!(pixel(&c, x + 52, y + 50), [0, 0, 0]);
    assert_eq!(pixel(&c, x + 60, y + 50), [255, 255, 255]);
    for (ch, line, want) in [(35, "versteckt", [255, 255, 255]), (31, "gezeigt", [0, 0, 0])] {
        // evdev 35 = H, 31 = S
        ipc(&c, serde_json::json!({"cmd": "key", "code": ch, "state": "press"}));
        ipc(&c, serde_json::json!({"cmd": "key", "code": ch, "state": "release"}));
        wait_line(&rx, &mut seen, line);
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(pixel(&c, x + 52, y + 50), want, "nach {line}");
    }
}

/// Datei-Dialoge ohne Anzeige: klare Fehler; GetFileTitle
#[test]
fn file_dialog_headless() {
    let Some(exe) = build("filedlg", "filedlg_a", &["-lcomdlg32"]) else {
        return;
    };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    for want in ["titel=0 datei.txt\n", "titelgroesse=9\n", "struktur=0 1\n", "ohneanzeige=0 2\n"] {
        assert!(stdout.contains(want), "fehlt {want:?} in:\n{stdout}");
    }
}

/// Speichern-Dialog im Compositor: in einen Unterordner wechseln, Namen tippen, Standarderweiterung
#[test]
fn file_dialog_in_compositor() {
    use std::io::BufRead;
    let Some(exe) = build("filedlg", "filedlg_b", &["-lcomdlg32"]) else {
        return;
    };
    let c = start_compositor();
    let work = c.runtime.join("arbeit");
    std::fs::create_dir_all(&work).unwrap();
    let win_dir = format!("Z:{}", work.to_string_lossy().replace('/', "\\"));
    let mut child = Command::new(env!("CARGO_BIN_EXE_nocta-run"))
        .arg(&exe)
        .arg(&win_dir)
        .env("XDG_RUNTIME_DIR", &c.runtime)
        .env("WAYLAND_DISPLAY", &c.socket)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let out = child.stdout.take().unwrap();
    let _prog = GuiProg(child);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for l in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            let _ = tx.send(l);
        }
    });
    let mut seen = Vec::new();
    wait_line(&rx, &mut seen, "bereit");
    find_window(&c, "Speichern unter");
    std::thread::sleep(std::time::Duration::from_millis(300));
    let typ = |codes: &[u32]| {
        for &k in codes {
            ipc(&c, serde_json::json!({"cmd": "key", "code": k, "state": "press"}));
            ipc(&c, serde_json::json!({"cmd": "key", "code": k, "state": "release"}));
        }
    };
    // „sub“ + Enter: Ordner wechseln; „neu“ + Enter: speichern (evdev: s31 u22 b48 n49 e18, Enter 28)
    typ(&[31, 22, 48, 28]);
    std::thread::sleep(std::time::Duration::from_millis(300));
    typ(&[49, 18, 22, 28]);
    wait_line(&rx, &mut seen, "speichern=");
    let line = seen.iter().find(|l| l.starts_with("speichern=")).unwrap();
    assert_eq!(line, "speichern=1 \\sub\\neu.txt neu.txt off=5 ext=9 filter=1", "{seen:?}");
    // Zweiter Dialog: Escape bricht ab (Rückgabe 0, kein Fehlercode)
    wait_line(&rx, &mut seen, "zweiter");
    find_window(&c, "Zweiter");
    std::thread::sleep(std::time::Duration::from_millis(300));
    typ(&[1]);
    wait_line(&rx, &mut seen, "abbruch=");
    assert!(seen.iter().any(|l| l == "abbruch=0 0"), "{seen:?}");
}

/// IFileSaveDialog/IFileOpenDialog ohne Anzeige: Methoden, Zusatz-Steuerelemente, Shell-Elemente
#[test]
fn file_dialog_com_headless() {
    let Some(exe) = build("filedlgcom", "filedlgcom_a", &["-lole32", "-lshell32", "-luuid"]) else {
        return;
    };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("ohneanzeige=ok\n"), "{stdout}");
}

/// IFileSaveDialog im Compositor mit IFileDialogEvents (OnFileOk lehnt einmal ab), danach
/// IFileOpenDialog mit GetResults
#[test]
fn file_dialog_com_in_compositor() {
    let Some(exe) = build("filedlgcom", "filedlgcom_b", &["-lole32", "-lshell32", "-luuid"]) else {
        return;
    };
    let c = start_compositor();
    let work = c.runtime.join("komarbeit");
    std::fs::create_dir_all(&work).unwrap();
    let win_dir = format!("Z:{}", work.to_string_lossy().replace('/', "\\"));
    let (_prog, rx) = spawn_gui_args(&c, &exe, &[&win_dir]);
    let mut seen = Vec::new();
    wait_line(&rx, &mut seen, "bereit");
    find_window(&c, "KomSpeichern");
    std::thread::sleep(std::time::Duration::from_millis(300));
    let typ = |codes: &[u32]| {
        for &k in codes {
            ipc(&c, serde_json::json!({"cmd": "key", "code": k, "state": "press"}));
            ipc(&c, serde_json::json!({"cmd": "key", "code": k, "state": "release"}));
        }
    };
    // „neu“ + Enter (OnFileOk lehnt ab, Dialog bleibt), dann nochmals Enter
    typ(&[49, 18, 22, 28]);
    wait_line(&rx, &mut seen, "imok=");
    std::thread::sleep(std::time::Duration::from_millis(300));
    typ(&[28]);
    wait_line(&rx, &mut seen, "speichern=");
    let line = seen.iter().find(|l| l.starts_with("speichern=")).unwrap();
    assert_eq!(line, "speichern=0 \\neu.txt ok=2 ordner=1 typ=1", "{seen:?}");
    assert!(!seen.iter().any(|l| l.starts_with("FEHLER")), "{seen:?}");
    wait_line(&rx, &mut seen, "zweiter");
    find_window(&c, "KomOeffnen");
    std::thread::sleep(std::time::Duration::from_millis(800));
    typ(&[49, 18, 22, 52, 20, 45, 20, 28]); // neu.txt
    wait_line(&rx, &mut seen, "oeffnen=");
    assert!(seen.iter().any(|l| l == "oeffnen=0 1 \\neu.txt"), "{seen:?}");
}

/// Startet eine GUI-EXE im Compositor; Ausgabezeilen kommen über den Empfänger.
fn spawn_gui(c: &Compositor, exe: &Path) -> (GuiProg, std::sync::mpsc::Receiver<String>) {
    spawn_gui_args(c, exe, &[])
}
/// Wie [`spawn_gui`], mit Argumenten für das Programm
fn spawn_gui_args(c: &Compositor, exe: &Path, args: &[&str]) -> (GuiProg, std::sync::mpsc::Receiver<String>) {
    use std::io::BufRead;
    let mut child = Command::new(env!("CARGO_BIN_EXE_nocta-run"))
        .arg(exe)
        .args(args)
        .env("XDG_RUNTIME_DIR", &c.runtime)
        .env("WAYLAND_DISPLAY", &c.socket)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let out = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for l in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            let _ = tx.send(l);
        }
    });
    (GuiProg(child), rx)
}
struct GuiProg(std::process::Child);
impl Drop for GuiProg {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn find_window(c: &Compositor, title: &str) -> serde_json::Value {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let w = ipc(c, serde_json::json!({"cmd": "windows"}));
        if let Some(win) = w["windows"].as_array().unwrap().iter().find(|w| w["title"] == title) {
            return win.clone();
        }
        assert!(std::time::Instant::now() < deadline, "Fenster „{title}“ erscheint nicht: {w}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Wartet, bis das Fenster den Fokus hat (Tasten und Super+Q gelten dem fokussierten Fenster)
fn wait_focus(c: &Compositor, title: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while find_window(c, title)["focused"] != true {
        assert!(std::time::Instant::now() < deadline, "Fenster „{title}“ bekommt den Fokus nicht");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn click(c: &Compositor, x: u32, y: u32) {
    ipc(c, serde_json::json!({"cmd": "pointer", "x": x, "y": y, "button": "press"}));
    ipc(c, serde_json::json!({"cmd": "pointer", "x": x, "y": y, "button": "release"}));
}
fn key(c: &Compositor, code: u32) {
    ipc(c, serde_json::json!({"cmd": "key", "code": code, "state": "press"}));
    ipc(c, serde_json::json!({"cmd": "key", "code": code, "state": "release"}));
}

#[test]
fn win32_controls_and_message_box() {
    let Some(exe) = build("controls", "controls", &["-mwindows"]) else {
        return;
    };
    let c = start_compositor();
    let (mut prog, rx) = spawn_gui(&c, &exe);
    let mut seen = Vec::new();
    wait_line(&rx, &mut seen, "create");
    let win = find_window(&c, "Steuerelemente");
    let (x, y) = (win["x"].as_u64().unwrap() as u32, win["y"].as_u64().unwrap() as u32);
    std::thread::sleep(std::time::Duration::from_millis(600));

    // Das Programm ist beschäftigt, Klick und Tasten kommen danach auf einmal an. Sie gehören
    // trotzdem ins Textfeld, denn das Ziel einer Taste steht erst beim Abholen fest.
    key(&c, 63); // F5
    wait_line(&rx, &mut seen, "schlaf");
    // Textfeld anklicken und tippen: EN_CHANGE je Zeichen, Text per GetWindowTextA
    click(&c, x + 150, y + 30);
    for k in [38, 23, 49, 30] {
        key(&c, k); // l i n a
    }
    wait_line(&rx, &mut seen, "edit lina");
    // Kontrollkästchen (BS_AUTOCHECKBOX) und Optionsfeld-Gruppe (BS_AUTORADIOBUTTON)
    click(&c, x + 170, y + 75);
    wait_line(&rx, &mut seen, "check 1");
    click(&c, x + 140, y + 115);
    wait_line(&rx, &mut seen, "radio 0 1");
    // Haken und Auswahlpunkt sind gezeichnet (Akzentfarbe)
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(pixel(&c, x + 162, y + 75), [0x00, 0x67, 0xC0], "Kontrollkästchen");
    assert_eq!(pixel(&c, x + 133, y + 115), [0x00, 0x67, 0xC0], "Optionsfeld");
    assert_eq!(pixel(&c, x + 138, y + 115), [0xFF, 0xFF, 0xFF], "Optionsfeld-Punkt");
    // Standardknopf zeigt MessageBox (Ja/Nein) mit dem eingegebenen Namen
    click(&c, x + 80, y + 75);
    wait_line(&rx, &mut seen, "button");
    let mb = find_window(&c, "Frage");
    assert_eq!(mb["focused"], true, "{mb}");
    // Eingabetaste löst den Standardknopf „Ja“ aus (IsDialogMessage in der MessageBox)
    std::thread::sleep(std::time::Duration::from_millis(300));
    key(&c, 28);
    wait_line(&rx, &mut seen, "msgbox 6");
    wait_focus(&c, "Steuerelemente"); // das Schließen der MessageBox kommt beim Compositor später an

    for (code, st) in [(125, "press"), (16, "press"), (16, "release"), (125, "release")] {
        ipc(&c, serde_json::json!({"cmd": "key", "code": code, "state": st}));
    }
    wait_line(&rx, &mut seen, "quit 3");
    assert_eq!(prog.0.wait().unwrap().code(), Some(3));
}

#[test]
fn win32_resources_and_dialog_box() {
    // Ressourcen mit windres übersetzen, dann mit dem Programm linken
    let out_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pe");
    std::fs::create_dir_all(&out_dir).unwrap();
    let res = out_dir.join("dialog-res.o");
    match Command::new(mingw("windres")).arg(src_dir().join("dialog.rc")).args(["-O", "coff", "-o"]).arg(&res).status() {
        Ok(s) => assert!(s.success(), "windres fehlgeschlagen"),
        Err(_) if std::env::var("NOCTA_REQUIRE_MINGW").is_ok() => panic!("x86_64-w64-mingw32-windres fehlt"),
        Err(_) => {
            eprintln!("ÜBERSPRUNGEN: windres nicht installiert");
            return;
        }
    }
    let Some(exe) = build("dialog", "dialog", &["-mwindows", res.to_str().unwrap()]) else {
        return;
    };
    let c = start_compositor();
    let (mut prog, rx) = spawn_gui(&c, &exe);
    let mut seen = Vec::new();
    // LoadStringW/A: Block 1 und 2, Umlaute aus UTF-8-.rc, fehlende Kennung → 0 und leerer Puffer
    wait_line(&rx, &mut seen, "string 23 Hallo aus der Ressource|Zweiter Block: äöü|0 0");
    // WM_INITDIALOG mit lParam aus DialogBoxParamW
    wait_line(&rx, &mut seen, "init 1234");
    let win = find_window(&c, "Profil");
    assert_eq!(win["focused"], true);
    std::thread::sleep(std::time::Duration::from_millis(500));
    // Fokus liegt im Textfeld (erstes WS_TABSTOP): „x“ anhängen, Tab zum Kontrollkästchen,
    // Leertaste hakt an, Eingabe löst den Standardknopf OK aus → EndDialog(42)
    for k in [45, 15, 57, 28] {
        key(&c, k);
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    wait_line(&rx, &mut seen, "ok Noctax 1");
    wait_line(&rx, &mut seen, "dialog 42");
    assert_eq!(prog.0.wait().unwrap().code(), Some(0));
}

/// Wartet, bis ein Bildpunkt die erwartete Farbe hat (der Debug-Compositor rendert langsam).
fn wait_pixel(c: &Compositor, x: u32, y: u32, want: [u8; 3], what: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let got = pixel(c, x, y);
        if got == want {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "{what}: ({x}, {y}) ist {got:?}, erwartet {want:?}");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

fn motion(c: &Compositor, x: u32, y: u32) {
    ipc(c, serde_json::json!({"cmd": "pointer", "x": x, "y": y}));
}

#[test]
fn win32_menus_accelerators_and_context_menu() {
    let out_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pe");
    std::fs::create_dir_all(&out_dir).unwrap();
    let res = out_dir.join("menu-res.o");
    match Command::new(mingw("windres")).arg(src_dir().join("menu.rc")).args(["-O", "coff", "-o"]).arg(&res).status() {
        Ok(s) => assert!(s.success(), "windres fehlgeschlagen"),
        Err(_) if std::env::var("NOCTA_REQUIRE_MINGW").is_ok() => panic!("x86_64-w64-mingw32-windres fehlt"),
        Err(_) => {
            eprintln!("ÜBERSPRUNGEN: windres nicht installiert");
            return;
        }
    }
    let Some(exe) = build("menu", "menu", &["-mwindows", res.to_str().unwrap()]) else {
        return;
    };
    let ms = |n| std::thread::sleep(std::time::Duration::from_millis(n));
    let c = start_compositor();
    let (mut prog, rx) = spawn_gui(&c, &exe);
    let mut seen = Vec::new();
    // Klassenmenü aus der MENU-Ressource: zwei Einträge in der Leiste
    wait_line(&rx, &mut seen, "create 2");
    let win = find_window(&c, "Menüs");
    let (x, y) = (win["x"].as_u64().unwrap() as u32, win["y"].as_u64().unwrap() as u32);
    ms(600);
    // Menüleiste oben (26 px), darunter der Client-Bereich (dunkelblau gemalt)
    wait_pixel(&c, x + 300, y + 13, [0xF9, 0xF9, 0xF9], "Menüleiste");
    wait_pixel(&c, x + 300, y + 100, [30, 40, 90], "Client-Bereich");

    // 1. „Datei“ anklicken → Popup (xdg_popup) unter dem Eintrag, „Neu“ anklicken → WM_COMMAND 101
    seen.clear(); // nur neue Zeilen zählen
    click(&c, x + 20, y + 13);
    wait_line(&rx, &mut seen, "initpopup 0");
    wait_pixel(&c, x + 12, y + 26 + 3, [0xFF, 0xFF, 0xFF], "Popup sichtbar");
    if let Ok(p) = std::env::var("NOCTA_MENU_SHOT") {
        motion(&c, x + 40, y + 26 + 48);
        ms(200);
        ipc(&c, serde_json::json!({"cmd": "screenshot", "path": p}));
    }
    click(&c, x + 40, y + 26 + 20);
    wait_line(&rx, &mut seen, "cmd 101 0");
    ms(200);
    wait_pixel(&c, x + 12, y + 26 + 3, [30, 40, 90], "Popup geschlossen");

    // 2. Tastatur: Menü öffnen, ↓ ↓ Eingabe → „Wortumbruch“ (Häkchen wird umgeschaltet)
    seen.clear(); // nur neue Zeilen zählen
    click(&c, x + 20, y + 13);
    wait_line(&rx, &mut seen, "initpopup 0");
    wait_pixel(&c, x + 12, y + 26 + 3, [0xFF, 0xFF, 0xFF], "Popup sichtbar");
    for k in [108, 108, 28] {
        key(&c, k);
        ms(80);
    }
    wait_line(&rx, &mut seen, "cmd 102 checked 0");

    // 3. Untermenü per Zeiger öffnen („Zuletzt“, Position 3), dann ↓ Eingabe → 111
    seen.clear(); // nur neue Zeilen zählen
    click(&c, x + 20, y + 13);
    wait_line(&rx, &mut seen, "initpopup 0");
    wait_pixel(&c, x + 12, y + 26 + 3, [0xFF, 0xFF, 0xFF], "Popup sichtbar");
    motion(&c, x + 40, y + 26 + 85);
    wait_line(&rx, &mut seen, "initpopup 3");
    ms(200);
    for k in [108, 28] {
        key(&c, k);
        ms(80);
    }
    wait_line(&rx, &mut seen, "cmd 111 0");

    // 4. Tastenkürzel Strg+N (ACCELERATORS) → WM_COMMAND mit HIWORD 1
    ms(200);
    for (code, st) in [(29, "press"), (49, "press"), (49, "release"), (29, "release")] {
        ipc(&c, serde_json::json!({"cmd": "key", "code": code, "state": st}));
    }
    wait_line(&rx, &mut seen, "cmd 101 1");

    // 5. Kontextmenü: Rechtsklick → TrackPopupMenu(TPM_RETURNCMD), ↓ Eingabe → 301
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": x + 200, "y": y + 150, "button": "press", "which": "right"}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": x + 200, "y": y + 150, "button": "release", "which": "right"}));
    ms(400);
    wait_pixel(&c, x + 208, y + 150 + 3, [0xFF, 0xFF, 0xFF], "Kontextmenü am Zeiger");
    for k in [108, 28] {
        key(&c, k);
        ms(80);
    }
    wait_line(&rx, &mut seen, "ctx 301");

    // 5b. Tastatur-Menü: Alt+D öffnet „Datei“ (Zugriffstaste), W wählt „Wortumbruch“
    seen.clear();
    for (code, st) in [(56, "press"), (32, "press"), (32, "release"), (56, "release")] {
        ipc(&c, serde_json::json!({"cmd": "key", "code": code, "state": st}));
    }
    wait_line(&rx, &mut seen, "initpopup 0");
    wait_pixel(&c, x + 12, y + 26 + 3, [0xFF, 0xFF, 0xFF], "Popup per Alt+D");
    key(&c, 17);
    wait_line(&rx, &mut seen, "cmd 102 checked 1");
    // F10 öffnet das erste Menü, Escape schließt; Alt allein ebenso
    for opener in [vec![68], vec![56]] {
        seen.clear();
        for k in opener {
            key(&c, k);
        }
        wait_line(&rx, &mut seen, "initpopup 0");
        wait_pixel(&c, x + 12, y + 26 + 3, [0xFF, 0xFF, 0xFF], "Popup per F10/Alt");
        key(&c, 1);
        wait_pixel(&c, x + 12, y + 26 + 3, [30, 40, 90], "Escape schließt");
    }

    // 6. Escape schließt ohne Befehl; danach „Datei → Beenden“ → DestroyWindow → WM_QUIT(5)
    seen.clear(); // nur neue Zeilen zählen
    click(&c, x + 20, y + 13);
    wait_line(&rx, &mut seen, "initpopup 0");
    wait_pixel(&c, x + 12, y + 26 + 3, [0xFF, 0xFF, 0xFF], "Popup sichtbar");
    key(&c, 1);
    ms(300);
    wait_pixel(&c, x + 12, y + 26 + 3, [30, 40, 90], "Escape schließt");
    seen.clear(); // nur neue Zeilen zählen
    click(&c, x + 20, y + 13);
    wait_line(&rx, &mut seen, "initpopup 0");
    wait_pixel(&c, x + 12, y + 26 + 3, [0xFF, 0xFF, 0xFF], "Popup sichtbar");
    click(&c, x + 40, y + 26 + 113);
    wait_line(&rx, &mut seen, "cmd 103 0");
    wait_line(&rx, &mut seen, "quit 5");
    assert_eq!(prog.0.wait().unwrap().code(), Some(5));
}

#[test]
fn win32_listbox_and_combobox() {
    let Some(exe) = build("lists", "lists", &["-mwindows"]) else {
        return;
    };
    let ms = |n| std::thread::sleep(std::time::Duration::from_millis(n));
    let c = start_compositor();
    let (mut prog, rx) = spawn_gui(&c, &exe);
    let mut seen = Vec::new();
    // 30 Einträge, Präfixsuche ohne Groß/Klein, Elementdaten, Feldhöhe 26, sortiertes Klappfeld
    wait_line(&rx, &mut seen, "create 30 10 1007 26 ");
    let created = seen.iter().find(|l| l.starts_with("create")).unwrap().clone();
    let f: Vec<&str> = created.split(' ').collect();
    assert_eq!(&f[6..], ["Apfel", "0", "-1"], "{created}");
    let rh: u32 = f[5].parse().unwrap();
    let win = find_window(&c, "Listen");
    let (x, y) = (win["x"].as_u64().unwrap() as u32, win["y"].as_u64().unwrap() as u32);
    ms(600);
    let row = |k: u32| y + 10 + 2 + k * rh + rh / 2;

    // Listenfeld: Klick wählt (LBN_SELCHANGE), Pfeil ↓ wählt den nächsten, Doppelklick
    click(&c, x + 60, row(2));
    wait_line(&rx, &mut seen, "lbsel 2 Eintrag 02");
    key(&c, 108);
    wait_line(&rx, &mut seen, "lbsel 3 Eintrag 03");
    click(&c, x + 60, row(3));
    click(&c, x + 60, row(3));
    wait_line(&rx, &mut seen, "lbdbl 3");
    // Auswahl ist in Akzentfarbe gezeichnet
    wait_pixel(&c, x + 14, row(3), [0x00, 0x67, 0xC0], "gewählte Zeile");

    // Klappliste: Klick öffnet Popup unter dem Feld, Klick auf „Blau“ (Index 3)
    seen.clear();
    click(&c, x + 330, y + 23);
    wait_line(&rx, &mut seen, "cb auf");
    let prow = |k: u32| y + 36 + 2 + k * rh + rh / 2;
    wait_pixel(&c, x + 330, y + 36 + 1, [0xFF, 0xFF, 0xFF], "aufgeklappte Liste");
    if let Ok(p) = std::env::var("NOCTA_LISTS_SHOT") {
        motion(&c, x + 330, prow(3));
        ms(300);
        ipc(&c, serde_json::json!({"cmd": "screenshot", "path": p}));
    }
    click(&c, x + 330, prow(3));
    wait_line(&rx, &mut seen, "cbsel 3 Blau");
    wait_line(&rx, &mut seen, "cb zu");
    // Fokus bleibt im Feld: ↑ wählt „Grün“ ohne Aufklappen
    ms(200);
    key(&c, 103);
    wait_line(&rx, &mut seen, "cbsel 2 Grün");

    // Klappfeld mit Textfeld: tippen → CBN_EDITCHANGE, Pfeil öffnet sortierte Liste, „Banane“ wählen
    click(&c, x + 300, y + 73);
    ms(100);
    key(&c, 45); // x
    wait_line(&rx, &mut seen, "cbedit x");
    click(&c, x + 419, y + 73);
    wait_pixel(&c, x + 330, y + 86 + 1, [0xFF, 0xFF, 0xFF], "zweite Liste");
    click(&c, x + 330, y + 86 + 2 + rh + rh / 2);
    wait_line(&rx, &mut seen, "cb2sel 1 Banane");

    for (code, st) in [(125, "press"), (16, "press"), (16, "release"), (125, "release")] {
        ipc(&c, serde_json::json!({"cmd": "key", "code": code, "state": st}));
    }
    wait_line(&rx, &mut seen, "quit 4");
    assert_eq!(prog.0.wait().unwrap().code(), Some(4));
}

/// Super+Q wirkt auch, solange eine Klappliste offen ist: Die Tastatur gehört dann dem Popup,
/// gemeint ist das Fenster darunter.
#[test]
fn super_q_closes_the_window_under_an_open_list() {
    let Some(exe) = build("lists", "lists_popup", &["-mwindows"]) else {
        return;
    };
    let c = start_compositor();
    let (mut prog, rx) = spawn_gui(&c, &exe);
    let mut seen = Vec::new();
    wait_line(&rx, &mut seen, "create");
    let win = find_window(&c, "Listen");
    let (x, y) = (win["x"].as_u64().unwrap() as u32, win["y"].as_u64().unwrap() as u32);
    std::thread::sleep(std::time::Duration::from_millis(600));
    click(&c, x + 330, y + 23);
    wait_line(&rx, &mut seen, "cb auf");
    wait_pixel(&c, x + 330, y + 36 + 1, [0xFF, 0xFF, 0xFF], "aufgeklappte Liste");
    for (code, st) in [(125, "press"), (16, "press"), (16, "release"), (125, "release")] {
        ipc(&c, serde_json::json!({"cmd": "key", "code": code, "state": st}));
    }
    wait_line(&rx, &mut seen, "quit 4");
    assert_eq!(prog.0.wait().unwrap().code(), Some(4));
}

#[test]
fn win32_scrollbars() {
    let Some(exe) = build("scroll", "scroll", &["-mwindows"]) else {
        return;
    };
    let ms = |n| std::thread::sleep(std::time::Duration::from_millis(n));
    let c = start_compositor();
    let (mut prog, rx) = spawn_gui(&c, &exe);
    let mut seen = Vec::new();
    // WS_VSCROLL kostet 17 px Client-Breite; SCROLLBAR mit Bereich 0…10
    wait_line(&rx, &mut seen, "create client=");
    let created = seen.iter().find(|l| l.starts_with("create")).unwrap().clone();
    assert!(created.ends_with("vscroll=1 ctl=0..10 metrics=17"), "{created}");
    let cw: u32 = created.split(' ').nth(1).unwrap().trim_start_matches("client=").parse().unwrap();
    // Erst nach dem ersten Bild hat das Fenster seine Größe
    let mut win = find_window(&c, "Bildlauf");
    for _ in 0..50 {
        if win["width"].as_u64().unwrap() > 100 {
            break;
        }
        ms(100);
        win = find_window(&c, "Bildlauf");
    }
    let (x, y) = (win["x"].as_u64().unwrap() as u32, win["y"].as_u64().unwrap() as u32);
    let h = win["height"].as_u64().unwrap() as u32;
    assert_eq!(win["width"].as_u64().unwrap() as u32, cw + 17, "{win}");
    let row = |k: u32| [(k * 2) as u8, 100, (250 - k * 2) as u8];
    wait_pixel(&c, x + 10, y + 10, row(0), "Zeile 0 oben");
    ms(300);
    let bx = x + cw + 8;

    // Pfeil unten: SB_LINEDOWN, die Anwendung verschiebt mit ScrollWindowEx und zeichnet nach
    click(&c, bx, y + h - 8);
    wait_line(&rx, &mut seen, "vscroll 1 1");
    wait_line(&rx, &mut seen, "vend 1");
    wait_pixel(&c, x + 10, y + 10, row(1), "nach SB_LINEDOWN");
    // Bahn unter dem Daumen: SB_PAGEDOWN
    click(&c, bx, y + h - 40);
    wait_line(&rx, &mut seen, "vscroll 3 11");
    wait_pixel(&c, x + 10, y + 10, row(11), "nach SB_PAGEDOWN");

    // Daumen ziehen: SB_THUMBTRACK während der Bewegung, SB_THUMBPOSITION beim Loslassen
    let track = h - 34;
    let tl = (track * 10 / 100).max(8);
    let ts = 17 + (track - tl) * 11 / 90;
    let ty = y + ts + tl / 2;
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": bx, "y": ty, "button": "press"}));
    for d in [10, 30, 60] {
        ms(100);
        motion(&c, bx, ty + d);
    }
    ms(200);
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": bx, "y": ty + 60, "button": "release"}));
    wait_line(&rx, &mut seen, "vscroll 4 ");
    assert!(seen.iter().any(|l| l.starts_with("vscroll 5 ")), "kein SB_THUMBTRACK: {seen:?}");
    let last = seen.iter().rev().find(|l| l.starts_with("vscroll 4 ")).unwrap().clone();
    let p: u32 = last.split(' ').nth(2).unwrap().parse().unwrap();
    // 60 px auf (Bahn − Daumen) verteilt über 90 Positionen
    let want = 11 + 60 * 90 / (track - tl);
    assert!(p.abs_diff(want) <= 2, "{last}: erwartet etwa {want}");
    wait_pixel(&c, x + 10, y + 10, row(p), "nach dem Ziehen");

    // SCROLLBAR (waagerecht) an (180, 20), 160 × 17: Pfeil rechts und Bahn rechts
    click(&c, x + 180 + 152, y + 28);
    wait_line(&rx, &mut seen, "hscroll 1 1");
    ms(100);
    click(&c, x + 180 + 120, y + 28);
    wait_line(&rx, &mut seen, "hscroll 3 4");

    // Rad wirkt weiter über WM_MOUSEWHEEL
    if let Ok(path) = std::env::var("NOCTA_SCROLL_SHOT") {
        ms(300);
        ipc(&c, serde_json::json!({"cmd": "screenshot", "path": path}));
    }
    for (code, st) in [(125, "press"), (16, "press"), (16, "release"), (125, "release")] {
        ipc(&c, serde_json::json!({"cmd": "key", "code": code, "state": st}));
    }
    wait_line(&rx, &mut seen, "quit 6");
    assert_eq!(prog.0.wait().unwrap().code(), Some(6));
}

/// Drei Prozesse schreiben gleichzeitig tausende Einträge (D-179): keiner geht verloren, und es geht zügig
#[test]
fn registry_keeps_changes_of_parallel_processes() {
    let Some(exe) = build("registry", "registry_viele", &[]) else { return };
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("registry-viele{}", if i686() { "-x86" } else { "" }));
    let _ = std::fs::remove_dir_all(&dir);
    let start = |mode: &str, who: &str| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_nocta-run"));
        c.arg(&exe).args([mode, who]).env("NOCTA_PE_REGISTRY", &dir).stdout(std::process::Stdio::piped());
        c.stderr(std::process::Stdio::piped()).spawn().unwrap()
    };
    let writers: Vec<_> = ["a", "b", "c"].map(|who| start("viele", who)).into_iter().collect();
    for w in writers {
        let out = w.wait_with_output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{err}");
        eprint!("{err}");
    }
    assert!(dir.join("hklm.log").exists(), "ein großer Bestand wächst über das Protokoll");
    let out = start("zaehlen", "abc").wait_with_output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "viele 2100 fehler 0", "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn registry_persists_between_runs() {
    let Some(exe) = build("registry", "registry", &[]) else {
        return;
    };
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("registry-test");
    let _ = std::fs::remove_dir_all(&dir);
    let run_reg = |mode: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_nocta-run"))
            .arg(&exe)
            .arg(mode)
            .env("NOCTA_PE_REGISTRY", &dir)
            .env("NOCTA_REG_HOME", "C:\\Benutzer\\lina")
            .output()
            .unwrap();
        let so = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(out.status.success(), "{mode}: {so}\n{}", String::from_utf8_lossy(&out.stderr));
        so
    };
    // Erster Prozess schreibt, zweiter liest (Ablage auf der Platte), dritter räumt auf
    let w = run_reg("write");
    assert_eq!(w, "disp 1\ndisp 2\ngeschrieben\n");
    assert!(dir.join("hkcu.json").exists());
    let r = run_reg("read");
    let want = [
        "zahl 0 4 42 4",
        "qword 1122334455667788",
        "text 0 32 234 Grüße aus Nocta",
        "textA Grüße aus Nocta 18",
        "pfad 0 1 C:\\Benutzer\\lina\\daten",
        "falscher typ 1630",
        "liste eins|zwei 22",
        "bin 3 0102ff",
        "info 2 6 5",
        "keys Unter1 Unter2",
        "values Bin:3 Gross:11 Liste:7 Pfad:2 Text:1 Zahl:4",
        "fehlt 2",
        "programfiles C:\\Program Files",
    ];
    let got: Vec<&str> = r.lines().collect();
    assert_eq!(got, want, "{r}");
    let c = run_reg("clean");
    assert_eq!(c, "delval 0\ndelval2 2\ndelkey 5\ndeltree 0\nweg 2\nhku 0\n");
}

#[test]
fn system_folders_ini_and_shell_operations() {
    let Some(exe) = build("sysinfo", "sysinfo", &["-lshell32"]) else {
        return;
    };
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sysinfo-test");
    let _ = std::fs::remove_dir_all(&root);
    let out = Command::new(env!("CARGO_BIN_EXE_nocta-run"))
        .arg("--strict")
        .arg(&exe)
        .env("NOCTA_PE_DRIVE_C", root.join("c"))
        .env("NOCTA_PE_REGISTRY", root.join("reg"))
        .env("USER", "lina")
        .env_remove("TMP")
        .env_remove("TEMP")
        .output()
        .unwrap();
    let so = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{so}\n{}", String::from_utf8_lossy(&out.stderr));
    let want = [
        "win C:\\Windows sys C:\\Windows\\System32",
        "version 10.0.19045",
        "muldiv 8 -1",
        "expand C:\\Windows\\x;%GIBTSNICHT%",
        "full C:\\eins\\drei.txt part drei.txt",
        "tempfile 1 exists 1",
        "ini Nocta 42 [vorgabe]",
        "keys 10 Name+Zahl",
        "copy 1 again 0 err 80",
        "move 1 0 err 183 replace 1",
        "programfiles C:\\Program Files",
        "appdata 1",
        "shfileop 0 1 0 gone 1",
        "lstrcmpi 0 lstrcmp 1",
        "argv 3 [a b] [c]",
        "verweis 1 0 fehler 183 attribute 0x420 0x20",
        "fund 0x420 0xa000000c 0 daten 0x420 0 inhalt 5",
        "punkt 0x420 0xa000000c lesen 1 0xa000000c ziel 1 laenge 1",
        "ohne ziel 0x420 weg 1",
        "land 3 3 0 fehler 122 gleich 1",
        "zeitzone 8 7 zurueck 12",
    ];
    assert_eq!(so.lines().collect::<Vec<_>>(), want, "{so}");
    // Temp-Ordner liegt im Windows-Profil des Benutzers
    assert!(root.join("c/Users/lina/AppData/Local/Temp").is_dir());
}

/// Ein echter NSIS-Installer (makensis, amd64-unicode): stille Installation schreibt Dateien,
/// INI und Registry; das Deinstallationsprogramm (kopiert sich nach %TEMP% und startet sich
/// neu) entfernt alles wieder, inklusive der „beim Neustart“ vorgemerkten Temp-Kopie.
#[test]
fn nsis_installer_silent_install_and_uninstall() {
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("nsis-test");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    for f in ["test.nsi", "daten.txt"] {
        copy_nsis(f, &work);
    }
    match Command::new("makensis").arg("-V1").arg("test.nsi").current_dir(&work).status() {
        Ok(s) if s.success() => {}
        Ok(s) => panic!("makensis fehlgeschlagen: {s}"),
        Err(_) if std::env::var("NOCTA_REQUIRE_MINGW").is_ok() => panic!("makensis fehlt (Paket nsis)"),
        Err(_) => {
            eprintln!("ÜBERSPRUNGEN: makensis nicht installiert");
            return;
        }
    }
    let c = work.join("c");
    let reg = work.join("reg");
    let run_exe = |exe: &Path| {
        let out = Command::new(env!("CARGO_BIN_EXE_nocta-run"))
            .arg(exe)
            .env("NOCTA_PE_DRIVE_C", &c)
            .env("NOCTA_PE_REGISTRY", &reg)
            .env("USER", "lina")
            .env("XDG_DATA_HOME", work.join("xdg"))
            .env_remove("TMP")
            .env_remove("TEMP")
            .output()
            .unwrap();
        assert!(out.status.success(), "{}: {}", exe.display(), String::from_utf8_lossy(&out.stderr));
    };
    let desktop_entries = || -> Vec<String> {
        std::fs::read_dir(work.join("xdg/applications"))
            .map(|r| r.flatten().filter_map(|e| std::fs::read_to_string(e.path()).ok()).collect())
            .unwrap_or_default()
    };
    run_exe(&work.join("nocta-test-installer.exe"));
    let inst = c.join("Program Files/NoctaTest");
    assert_eq!(std::fs::read_to_string(inst.join("daten.txt")).unwrap(), "Hallo aus dem NSIS-Installer!\n");
    assert_eq!(std::fs::read_to_string(inst.join("Unterordner/daten.txt")).unwrap(), "Hallo aus dem NSIS-Installer!\n");
    assert!(std::fs::read_to_string(inst.join("einstellungen.ini")).unwrap().contains("Sprache=Deutsch"));
    assert!(inst.join("uninstall.exe").is_file());
    let hkcu = std::fs::read_to_string(reg.join("hkcu.json")).unwrap();
    assert!(hkcu.contains("Software\\\\NoctaTest"), "{hkcu}");
    // Verknüpfung im Startmenü (IShellLink) → .lnk im Profil und Eintrag im Nocta-Starter
    let lnk = c.join("Users/lina/AppData/Roaming/Microsoft/Windows/Start Menu/Programs/Nocta Test/Nocta Test entfernen.lnk");
    assert!(lnk.is_file(), "Verknüpfung fehlt");
    let entries = desktop_entries();
    assert_eq!(entries.len(), 1, "{entries:?}");
    let e = &entries[0];
    assert!(e.contains("Name=Nocta Test entfernen\n"), "{e}");
    assert!(e.contains("Comment=Entfernt Nocta Test\n"), "{e}");
    assert!(e.contains("nocta-run --open \"") && e.contains("uninstall.exe\" \"/S\""), "{e}");
    // Symbol aus der EXE (NSIS-Standardsymbol) als PNG neben dem Eintrag
    let icon = e.lines().find_map(|l| l.strip_prefix("Icon=")).unwrap();
    assert!(icon.ends_with(".png") && icon.contains("/xdg/icons/nocta-win/"), "{icon}");
    assert!(std::fs::read(icon).unwrap().starts_with(b"\x89PNG"));

    run_exe(&inst.join("uninstall.exe"));
    // Das Deinstallationsprogramm startet seine Temp-Kopie und endet sofort: kurz warten.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let temp = c.join("Users/lina/AppData/Local/Temp");
    let leftovers =
        || std::fs::read_dir(&temp).map(|r| r.flatten().any(|e| e.file_name().to_string_lossy().starts_with("~nsu"))).unwrap_or(false);
    while (inst.exists() || leftovers()) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    assert!(!inst.exists(), "Installationsordner noch da");
    assert!(!leftovers(), "Temp-Kopie des Deinstallationsprogramms noch da");
    assert!(desktop_entries().is_empty(), "Starter-Eintrag nach Deinstallation noch da");
    assert_eq!(std::fs::read_dir(work.join("xdg/icons/nocta-win")).unwrap().count(), 0, "Symbol nach Deinstallation noch da");
    let hkcu = std::fs::read_to_string(reg.join("hkcu.json")).unwrap();
    assert!(!hkcu.contains("NoctaTest"), "{hkcu}");
}

/// Grafischer NSIS-Installer im headless-Compositor: Ordner-Seite (Textfeld im Gruppenrahmen),
/// Eingabetaste löst „Install“ aus, der Installer-Thread meldet Fortschritt über SendMessage
/// (Fortschrittsbalken, Detail-Liste), danach „Completed“ und Schließen mit Eingabetaste.
#[test]
fn nsis_installer_components_page() {
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("nsis-comp-test");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    for f in ["components.nsi", "daten.txt"] {
        copy_nsis(f, &work);
    }
    match Command::new("makensis").arg("-V1").arg("components.nsi").current_dir(&work).status() {
        Ok(s) if s.success() => {}
        Ok(s) => panic!("makensis fehlgeschlagen: {s}"),
        Err(_) if std::env::var("NOCTA_REQUIRE_MINGW").is_ok() => panic!("makensis fehlt (Paket nsis)"),
        Err(_) => {
            eprintln!("ÜBERSPRUNGEN: makensis nicht installiert");
            return;
        }
    }
    let c = start_compositor();
    let child = Command::new(env!("CARGO_BIN_EXE_nocta-run"))
        .arg(work.join("nocta-comp-installer.exe"))
        .env("XDG_RUNTIME_DIR", &c.runtime)
        .env("WAYLAND_DISPLAY", &c.socket)
        .env("NOCTA_PE_DRIVE_C", work.join("c"))
        .env("NOCTA_PE_REGISTRY", work.join("reg"))
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut prog = GuiProg(child);
    // Liefert die Lage des Client-Bereichs, sobald ein Fenster mit diesem Titelende da ist
    let wait_title = |suffix: &str| -> (i64, i64) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let w = ipc(&c, serde_json::json!({"cmd": "windows"}));
            if let Some(w) = w["windows"].as_array().unwrap().iter().find(|w| w["title"].as_str().is_some_and(|t| t.ends_with(suffix))) {
                return (w["x"].as_i64().unwrap(), w["y"].as_i64().unwrap());
            }
            assert!(std::time::Instant::now() < deadline, "Titel „…{suffix}“ erscheint nicht: {w}");
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    };
    let key = |code: u32| {
        for st in ["press", "release"] {
            ipc(&c, serde_json::json!({"cmd": "key", "code": code, "state": st}));
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    };
    let (x, y) = wait_title("Installation Options");
    std::thread::sleep(std::time::Duration::from_millis(500));
    // Kästchen „Extras“ (dritte Zeile der Baumansicht) anklicken: NSIS fragt bei NM_CLICK die
    // Position per GetMessagePos ab und prüft per TVM_HITTEST auf TVHT_ONITEMSTATEICON
    let (cx, cy) = (x + 190, y + 124);
    for b in ["press", "release"] {
        ipc(&c, serde_json::json!({"cmd": "pointer", "x": cx, "y": cy, "button": b}));
    }
    std::thread::sleep(std::time::Duration::from_millis(300));
    // Per Tastatur: ↑ auf „Beispiele“, Leertaste wählt es ab
    key(103);
    key(57);
    key(28); // Eingabe → Ordnerseite
    wait_title("Installation Folder");
    std::thread::sleep(std::time::Duration::from_millis(300));
    key(28);
    wait_title("Completed");
    let dir = work.join("c/Program Files/NoctaComp");
    assert!(dir.join("daten.txt").exists(), "Pflichtkomponente fehlt");
    assert!(dir.join("Extras/daten.txt").exists(), "angeklickte Komponente „Extras“ fehlt");
    assert!(!dir.join("Beispiele").exists(), "abgewählte Komponente „Beispiele“ wurde installiert");
    key(28);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let status = loop {
        if let Some(s) = prog.0.try_wait().unwrap() {
            break s;
        }
        assert!(std::time::Instant::now() < deadline, "Installer schließt nicht");
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    let mut err = String::new();
    use std::io::Read;
    prog.0.stderr.take().unwrap().read_to_string(&mut err).unwrap();
    assert!(status.success(), "{status}: {err}");
    assert!(!err.contains("nicht registriert"), "{err}");
}

#[test]
fn nsis_installer_gui_click_through() {
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("nsis-gui-test");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    for f in ["gui.nsi", "daten.txt"] {
        copy_nsis(f, &work);
    }
    match Command::new("makensis").arg("-V1").arg("gui.nsi").current_dir(&work).status() {
        Ok(s) if s.success() => {}
        Ok(s) => panic!("makensis fehlgeschlagen: {s}"),
        Err(_) if std::env::var("NOCTA_REQUIRE_MINGW").is_ok() => panic!("makensis fehlt (Paket nsis)"),
        Err(_) => {
            eprintln!("ÜBERSPRUNGEN: makensis nicht installiert");
            return;
        }
    }
    let c = start_compositor();
    let child = Command::new(env!("CARGO_BIN_EXE_nocta-run"))
        .arg(work.join("nocta-gui-installer.exe"))
        .env("XDG_RUNTIME_DIR", &c.runtime)
        .env("WAYLAND_DISPLAY", &c.socket)
        .env("NOCTA_PE_DRIVE_C", work.join("c"))
        .env("NOCTA_PE_REGISTRY", work.join("reg"))
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut prog = GuiProg(child);
    let wait_title = |suffix: &str| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let w = ipc(&c, serde_json::json!({"cmd": "windows"}));
            if w["windows"].as_array().unwrap().iter().any(|w| w["title"].as_str().is_some_and(|t| t.ends_with(suffix))) {
                return;
            }
            assert!(std::time::Instant::now() < deadline, "Titel „…{suffix}“ erscheint nicht: {w}");
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    };
    let enter = || {
        for st in ["press", "release"] {
            ipc(&c, serde_json::json!({"cmd": "key", "code": 28, "state": st}));
        }
    };
    wait_title("Installation Folder");
    std::thread::sleep(std::time::Duration::from_millis(500));
    enter();
    wait_title("Completed");
    let inst = work.join("c/Program Files/NoctaGui/daten.txt");
    assert_eq!(std::fs::read_to_string(&inst).unwrap(), "Hallo aus dem NSIS-Installer!\n");
    std::thread::sleep(std::time::Duration::from_millis(300));
    enter();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let status = loop {
        if let Some(s) = prog.0.try_wait().unwrap() {
            break s;
        }
        assert!(std::time::Instant::now() < deadline, "Installer schließt nicht");
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    let mut err = String::new();
    use std::io::Read;
    prog.0.stderr.take().unwrap().read_to_string(&mut err).unwrap();
    assert!(status.success(), "{status}: {err}");
    // Keine Ausweichmeldungen: thread-übergreifendes SendMessage wird zugestellt, nicht gepostet
    assert!(!err.contains("anderen Threads"), "{err}");
}

/// W9 Stufe 1 (D-030): ein 32-Bit-Konsolenprogramm (PE32, i686-mingw) läuft im
/// Kompatibilitätsmodus des 64-Bit-Prozesses – C-Laufzeit, Dateien, Umgebung, atexit.
#[test]
fn wow32_console_program() {
    let Some(exe) = build_with("i686-w64-mingw32-gcc", "wow32.c", "wow32", &["-O2"]) else {
        return;
    };
    let out = Command::new(env!("CARGO_BIN_EXE_nocta-run"))
        .arg("--strict")
        .arg(&exe)
        .arg("eins")
        .env("NOCTA_WOW_TEST", "gesetzt")
        .output()
        .unwrap();
    let (code, out, err) = (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    );
    assert_eq!(code, 7, "stdout: {out}\nstderr: {err}");
    for want in [
        "argc=2 argv1=eins",
        "malloc unter 2 GiB: ja",
        "strtol: 123 rest=abc",
        "getenv: gesetzt",
        "cmdline enthaelt arg: ja",
        "critical section ok",
        "fgets: Datei 32 Bit",
        "GetProcAddress: ok",
        "atexit ok",
    ] {
        assert!(out.contains(want), "fehlt: {want}\nstdout: {out}\nstderr: {err}");
    }
}

/// W9 Stufe 3: x86-SEH – Kette ab FS:[0], Hardwarefehler mit geändertem Kontext fortsetzen,
/// RaiseException mit Parametern, RtlUnwind, Vektor-Handler.
#[test]
fn wow32_structured_exceptions() {
    let Some(exe) = build_with("i686-w64-mingw32-gcc", "seh32.c", "seh32", &["-O2"]) else {
        return;
    };
    let (code, out, err) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 3, "stdout: {out}\nstderr: {err}");
    assert_eq!(
        out,
        "av code=C0000005 lesen=0 adresse=0\ngelesen=42\ndiv code=C0000094\nquotient=5\n\
         fpu flags=1 xmm1=15 mxcsr=1F80 fcw=037F\nxmm1=25\n\
         raise code=E0000001 n=2 p=7,9\nkette=r2\nreihenfolge=123\nveh E0000002\n\
         eigener Eintrag=1\nabgewickelt=1\nim fangenden Rahmen E0000004 verschachtelt=1\n\
         aussen E0000004 verschachtelt=0\nkette danach=1\nfertig\n"
    );
}

/// Dateiabbildungen, Dateikennung, harte Links, Dateisicherheit, Laufwerke und Systemstatus
#[test]
fn file_mapping_and_file_info() {
    let Some(exe) = build("filemap", "filemap", &["-ladvapi32"]) else {
        return;
    };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    for want in ["mapping=ok\n", "dateien=ok\n", "sicherheit=ok\n", "system=ok\n", "crt=ok\n", "fertig\n"] {
        assert!(stdout.contains(want), "fehlt {want:?} in:\n{stdout}");
    }
}

/// Zwischenablage über Wayland zwischen zwei Windows-Programmen; SHBrowseForFolder mit
/// Rückruf (Startordner per BFFM_SETSELECTION), Eingabetaste bestätigt
#[test]
fn clipboard_and_folder_dialog() {
    let Some(exe) = build("clipboard", "clipboard", &["-mwindows", "-lshell32", "-lole32"]) else {
        return;
    };
    let c = start_compositor();
    let (_setter, rx1) = spawn_gui_args(&c, &exe, &["setze"]);
    let mut seen1 = Vec::new();
    wait_line(&rx1, &mut seen1, "gesetzt");
    assert!(seen1.iter().any(|l| l == "intern=ok"), "{seen1:?}");
    let (_reader, rx2) = spawn_gui_args(&c, &exe, &["lies"]);
    let mut seen2 = Vec::new();
    wait_line(&rx2, &mut seen2, "gelesen=");
    assert!(seen2.iter().any(|l| l == "gelesen=Grüße aus Nocta ✓"), "{seen2:?}");
    // Ordnerdialog
    let (_dlg, rx3) = spawn_gui_args(&c, &exe, &["ordner"]);
    let mut seen3 = Vec::new();
    wait_line(&rx3, &mut seen3, "init");
    find_window(&c, "Ordner suchen");
    std::thread::sleep(std::time::Duration::from_millis(400));
    ipc(&c, serde_json::json!({"cmd": "key", "code": 28, "state": "press"}));
    ipc(&c, serde_json::json!({"cmd": "key", "code": 28, "state": "release"}));
    wait_line(&rx3, &mut seen3, "ordner=");
    let line = seen3.iter().find(|l| l.starts_with("ordner=")).unwrap();
    assert!(line.ends_with("\\ziel anzeige=ziel"), "{seen3:?}");
    assert!(seen3.iter().any(|l| l.starts_with("wechsel=") && l.ends_with("\\ziel")), "{seen3:?}");
}

/// Was Notepad++ beim Start braucht: Unterklassen, Fokus ohne Doppelmeldung, DeferWindowPos,
/// Zwischenablage-Listener, RegisterDragDrop, HMAC, CreateBitmap, Textmessung, Gebietsschemata
#[test]
fn notepadpp_parts() {
    let Some(exe) = build("npp_parts", "npp_parts", &["-lcomctl32", "-lbcrypt", "-lole32", "-lshlwapi", "-lgdi32", "-lmsimg32"]) else {
        return;
    };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    for want in [
        "unterklassen=ok\n",
        "fokus=ok\n",
        "fenster=ok\n",
        "zwischenablage=ok\n",
        "ziehen=ok\n",
        "hmac=ok\n",
        "gdi=ok\n",
        "gebietsschema=ok\n",
        "dateien=ok\n",
        "kernel=ok\n",
        "shlwapi=ok\n",
        "steuerelemente=ok\n",
        "werkzeugleiste=ok\n",
        "zeichnen=ok\n",
        "suchdialog=ok\n",
        "fertig\n",
    ] {
        assert!(stdout.contains(want), "fehlt {want:?} in:\n{stdout}");
    }
}

/// Inno-Setup-5-Installer und WinMerge-Start: Codepage 1252, IsBad*Ptr, ExtractIcon(Ex),
/// DLL-Suchordner, GetKeyboardType, AppUserModelID, GetTextExtentPointW, Interlocked*
#[test]
fn winmerge_parts() {
    let Some(exe) = build("winmerge_parts", "winmerge_parts", &["-lshell32", "-lgdi32", "-lole32"]) else {
        return;
    };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    for want in ["codepage=ok\n", "zeiger=ok\n", "symbole=ok\n", "dllordner=ok\n", "sonstiges=ok\n", "fertig\n"] {
        assert!(stdout.contains(want), "fehlt {want:?} in:\n{stdout}");
    }
}

#[test]
fn winmerge_start() {
    let libs = ["-lshell32", "-lgdi32", "-lole32", "-loleaut32", "-lshlwapi", "-lgdiplus", "-ladvapi32", "-luuid", "-lcomctl32"];
    let Some(exe) = build("winmerge_start", "winmerge_start", &libs) else {
        return;
    };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    for want in [
        "aktkontext=ok\n",
        "desktop=ok\n",
        "mdi=ok\n",
        "fensterlage=ok\n",
        "werkzeugleiste=ok\n",
        "speicherstrom=ok\n",
        "gdiplus=ok\n",
        "zeichenbreite=ok\n",
        "profil=ok\n",
        "sonstiges=ok\n",
        "vergleich=ok\n",
        "fertig\n",
    ] {
        assert!(stdout.contains(want), "fehlt {want:?} in:\n{stdout}");
    }
}

/// Listenansicht mit Kopfzeile (W7): Spalten, Rückfragen, Sortieren, virtuelle Liste,
/// Trefferprüfung, Kopf-Klick und -Ziehen, Bildliste, Kontrollkästchen, Suche, Löschen
#[test]
fn listview() {
    let Some(exe) = build("listview", "listview", &["-lcomctl32", "-lgdi32", "-lshlwapi", "-lpropsys", "-lole32", "-luuid"]) else {
        return;
    };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    for want in ["bericht=ok\n", "virtuell=ok\n", "sonstiges=ok\n", "fertig\n"] {
        assert!(stdout.contains(want), "fehlt {want:?} in:\n{stdout}");
    }
}

/// WinSCP-Bausteine: Winsock (Verbindung über 127.0.0.1, select, WSAEventSelect), crypt32 und
/// CryptoAPI, Tool Help/psapi, Shell-Namensraum, System-Bildliste, ImageList_Write/Read, msi
#[test]
fn netz_und_shell() {
    let libs =
        ["-lws2_32", "-lcrypt32", "-ladvapi32", "-lpsapi", "-lshell32", "-lole32", "-lshlwapi", "-lcomctl32", "-lmsi", "-luuid", "-lgdi32"];
    let Some(exe) = build("netshell", "netshell", &libs) else {
        return;
    };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    for want in
        ["netz=ok\n", "socketdoppel=ok\n", "krypto=ok\n", "prozesse=ok\n", "shell=ok\n", "ansicht=ok\n", "sonstiges=ok\n", "fertig\n"]
    {
        assert!(stdout.contains(want), "fehlt {want:?} in:\n{stdout}");
    }
}

/// Meldungen folgen der Sprache der Oberfläche (D-160)
#[test]
fn messages_in_english_and_german() {
    let bat = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sprache.bat");
    std::fs::write(&bat, "@echo off\r\necho\r\ngibtsnicht\r\n").unwrap();
    for (lang, state, missing) in [
        ("en_US.UTF-8", "ECHO is off.", "The command “gibtsnicht” was not found."),
        ("de_DE.UTF-8", "ECHO ist ausgeschaltet (OFF).", "Der Befehl „gibtsnicht“ wurde nicht gefunden."),
    ] {
        let done = Command::new(env!("CARGO_BIN_EXE_nocta-run")).arg(&bat).env("NOCTA_LANG", lang).output().unwrap();
        let (out, err) = (String::from_utf8_lossy(&done.stdout), String::from_utf8_lossy(&done.stderr));
        assert!(out.contains(state) && err.contains(missing), "{lang}:\n{out}\n{err}");
    }
}

/// Netzwerkstatus, laufende Objekte, weitere GDI+-Funktionen, kleine Helfer und ein RichEdit, das das
/// Programm selbst mitbringt
#[test]
fn office_parts() {
    let libs = ["-municode", "-lole32", "-loleaut32", "-luuid", "-lgdiplus", "-lgdi32", "-lshlwapi", "-lshell32"];
    let Some(exe) = build("bausteine", "bausteine", &libs) else { return };
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("eigen_{}", if i686() { "x86" } else { "x64" }));
    std::fs::create_dir_all(&dir).unwrap();
    let dll = dir.join("RICHED20.DLL");
    let made = Command::new(mingw("gcc")).args(["-shared", "-DALS_DLL", "-o"]).arg(&dll).arg(src_dir().join("bausteine.c")).status();
    assert!(made.unwrap().success());
    let path = format!("Z:{}", dll.to_str().unwrap().replace('/', "\\"));
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[&path]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "netz=ok\nobjekte=ok\ngdiplus=ok\nkleines=ok\nrichedit=ok\nende=ok\nfertig\n", "{stderr}");
}

/// GDI+: Abbildungen, Regionen, Verläufe, Muster, Stifte, Pfade und Bildfarben
#[test]
fn gdiplus_shapes() {
    let Some(exe) = build("zeichnen", "zeichnen", &["-lgdiplus", "-lgdi32", "-luser32"]) else { return };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(
        stdout.replace("\r\n", "\n"),
        "abbildungen=ok\nregionen=ok\npinsel=ok\nstifte=ok\nformen=ok\nbilder=ok\nim_dc=ok\n",
        "{stderr}"
    );
}

/// AES-Schlüssel der CryptoAPI und der leere Lizenzdienst
#[test]
fn keys_and_licenses() {
    let Some(exe) = build("schluessel", "schluessel", &["-ladvapi32", "-lcrypt32", "-lwintrust"]) else { return };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    let want = "erzeugt 1 rc4 0 0x80090008
block 44 zu klein 0 0xea gross genug 1
eingelesen 1 geschuetzt 0 0x8009000b
laenge 256 block 128
platz 1 32 verschluesselt 1 32 anders 1 zurueck 1 22 Nocta kann Schluessel!
halber block 0 0x80090004
nist 7649abac8119b246cee98e9b12e9197d
abgeleitet 1 gleich 1
weg 1 0 0x6
module 1 0 C:\\pruefer.dll 0 Ablegen ab 1 0 0x2 pruefweg 1 0 weg.dll 0 Urteil ab 1 2 -
dokument 0xc004f011 falsch 0xc004f01f ablegen 0x0 finden 0x0 gleich 1 lesen 0x0 1 status 0xc004f015 weg 0x0 0xc004f011
slc.dll 0x0 1 status 0xc004f015 0 1 recht 0xc004f015 liste 0xc004f012 zu 0x0
sppc.dll 0x0 1 status 0xc004f015 0 1 recht 0xc004f015 liste 0xc004f012 zu 0x0
fertig
";
    assert_eq!(stdout, want, "{stderr}");
}

/// Tinten-Klassen des Tablet PC (InkDisp und Verwandte)
#[test]
fn ink() {
    let Some(exe) = build("tinte", "tinte", &["-lole32", "-loleaut32", "-luuid"]) else { return };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    let want = "angemeldet 1
InkDisp 0x0
leer 0 veraendert 0
strich 1 punkte 3 groesse 8 alle 3 veraendert -1
punkte 0x0: 0 0 0 1000 1000 1000
angaben 0x0: {598A6A8F {B53F9F75
ecken 0x0: 0 1 2
nur y 0x0: 1000 1000
falscher anfang 0x80070057:
kreuzungen 0x0: 0.50
kein feld 0x80070057
naechster 0x0 strich 1 stelle 1.50 abstand 73.5
kreis 0 1
rechteck 2 1
im rechteck 0x0: -1.00 1.60
lasso 1
schleife 0x0: 4500 4000 7000 4000 7000 7000 4500 7000
breite 53 falsch 0x80070057
farbe 0000ff
umriss -50 -50 1050 1050
nur punkte 0 0 1000 1000
angabe 0x0 Nocta -1
verschoben 0x0: 0 0 1000 0
gedreht 0x0: 0 0 0 1000
matrix 2 0 0 2 10 20
verformt 0x0: 10 20 10 2020
breite 106 nicht umkehrbar 0x80070057
gesetzt 1
neu 0x0: 10 20 1 2
teilen 0x0 neu 4 alle 4
vorn 0x0: 0 0 0 1000 500 1000
hinten 0x0: 500 1000 1000 1000
zugeschnitten 0x0: 5200 5000 5400 5000
unbekannt 0x80040222 sammlung 0x0
aufzaehlung 0x1 2 zweiter 3
gehoert dazu 1
benannt 0x0 doppelt 0x80070057 2
kopie 4 veraendert 0
fremd 0x80070057 ausgeschnitten 2 rest 2 geloescht -1 0x80040222
dazu 6
alles weg 0
mit namen 0x80004001 speichern 0x0 art 0x2011 veraendert 0 laden 0x0 nochmal 0x8000ffff
base64 0x0 ADQCGxNE/4GBAUgRUMgBRWobAgA4/0YBBkgQRTVGAQoMA4Zob4BrE4CHWPKgCQEKBQGFoIWg
laden 0x0 farbe 0x2040ff breite 105.8 durchsichtig 200
punkte 0x0: 0 0 100 -50 90000 7
gif 0x80004001
ueberlebt 0x0: 10 20 1 2
letzter verweis 0
stift allein 13
fertig
";
    assert_eq!(stdout, want, "{stderr}");
}

/// Textsatz: IDWriteTextFormat, IDWriteTextLayout, IDWriteTextAnalyzer, DrawText und DrawTextLayout
#[test]
fn text_layout() {
    let Some(exe) = build("satz", "satz", &["-ldwrite", "-ld2d1", "-lole32", "-luuid", "-lwindowscodecs"]) else { return };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    let want = "fabrik 0x0 0x0
format Segoe UI 8 de-de 400 0 5 20 tab 80, zu eng 0x8007007a, falsch 0x80070057 0x80070057, abstand 0
umbruch 0x8007007a zeilen 2: 8/1 3/0, breite 1 mit rand 1 hoehe 1, einheiten 11 leer 1 umbruch 1 0, mindestens 1
ohne umbruch 1, im wort 6: 2 2, breite 0: 9
absaetze 3: 3/2 2/1 0/0 hoch 1
fester abstand 150 ab -50, grundlinie 40.00, leer 1/0 hoch 1
tabulator 1
mittig ohne grenze 1
ausrichtung 1 1 1, blocksatz 1
kuerzen 0x0 zeichen 1, gekuerzt 1 0x0 laeufe 2 objekte 1 passt 1 versteckt 1, schluss ab 18 passt 1
bereiche 1 5+3, alles 0+ffffffff, laeufe 4 striche 1 1 breit 1 wirkung 1 sprache en-us
objekt 1 bei 5 oben 1, text danach 1, hoch 1
merkmale 1 1, ohne ligatur 3
frei 0 0
treffer 9, rechtslaeufig 1, ende 1, daneben 1 0, bereich 0x8007007a 3: 1+2 3+3 6+1 stufe 1 versatz 1
laeufe 4 zeichen 9, von rechts 1 1, senkrecht 0x80004001
schrift 0+3 3+3 6+2, richtung 0+3=0/0 3+2=0/1 5+3=0/0, umbruch 0:22,22,21_12,22,21_12,21,
glyphen 0x8007007a 0x0 0x0 3 karte 012 gleich 1 anfang 1 breite 1, hebraeisch 2 1, ganze punkte 1, Latn 215, einfach 1 3, gesperrt 1 1
frei 0
gemalt 0x0 rechts 1 links 0, satz 0x0 rot 1 nur rot 1 schwarz 1 beschnitten 1
am Ende 0
";
    assert_eq!(stdout.replace("\r\n", "\n"), want, "{stderr}");
}

/// Startbedarf von Office: Kind mit nur einem umgelenkten Strom, Gerätepfad, lconv, Fehlerdienst
#[test]
fn office_start() {
    let Some(exe) = build("officestart", "officestart", &["-lpsapi", "-lole32", "-luuid", "-lgdi32", "-lwininet"]) else {
        return;
    };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    let want = "start=1 code=5 kind liest=0
abbild=1 1 officestart.exe
lconv=127 0 255
fehlerdienst=80004001 80004001
muster=1 ff0000 00ff00 0000ff ffffff schraffur=2
schrift=1 4 Seg richtung=2 0 satz=0 1
adresse=1 4 8080 beispiel.example /a%20b@29 ohne name 1 zu eng 122 7 falsch 0
sitzung=1 1 0
filter=0x80040154 0 0x800401f1 danach 0x20001 1
strom=0 0x8003001e 0 1
";
    assert_eq!(stdout.replace("\r\n", "\n"), want, "{stderr}");
}

/// Startbedarf moderner Programme: WinRT-Klassen aus dem Manifest neben der EXE, HSTRING-Aufbau,
/// Aktivierungskontext, Domainnamen, Adressraum, zweite Namen der C-Laufzeit
#[test]
fn modern_runtime() {
    let Some(exe) = build("modern", "modern", &["-lole32", "-ladvapi32", "-lshlwapi"]) else { return };
    let dll = exe.with_file_name("modernklasse.dll");
    let made =
        Command::new(mingw("gcc")).args(["-O2", "-shared", "-Wl,--kill-at", "-o"]).arg(&dll).arg(src_dir().join("modernklasse.c")).status();
    assert!(made.unwrap().success());
    let manifest = r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" xmlns:w="urn:schemas-microsoft-com:winrt.v1" manifestVersion="1.0">
        <file name="modernklasse.dll"><w:activatableClass name="Nocta.Test.Gruss" threadingModel="both"/></file></assembly>"#;
    std::fs::write(exe.with_file_name("Modern.exe.MANIFEST"), manifest).unwrap();
    let (code, stdout, stderr) = run(&exe, &[], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    let want = "klasse=0 4711\nfabrik=0 1 offen=0\nfremd=80040154\n\
        kontext=0 122 1 1 Modern.exe.MANIFEST 1\nbaugruppe=1 1 Modern.exe.MANIFEST\n\
        idn=23 xn--mnchen-3ya.example groesse=23 zurueck=16 1 falsch=0 123\nnormal=2 fc 1 0\n\
        xml=0 0 0 17:xml:0:0 1:a:0:0[1&2] 8::1:1 1:b:0:1 3::2:2 15:b:0:1 15:a:0:0 ende=1\nfrei=0 0\nkaputt=2 c00cee3b\nnur IStream=3 1\n\
        schreiben=0 8000ffff 0 0 c00cef04 0 0 danach=o 1\n\
        [<?xml version=\"1.0\" encoding=\"UTF-8\"?><a xmlns=\"u\" xmlns:p=\"v\" p:x=\"&lt;&quot;ü&quot;\"><b>1 &amp; 2</b><n k=\"1\">a<m /></n></a>]\n\
        utf16=feff <z /> frei=0 0 0\n\
        speicher=1 87\nwecker=1 0\nlaufzeit=6 1\nfenster=1 2 1 1 1 100,110,150,130 0 0\nschema=1 1 0 2.5\nmehrfach=80012 1 80004002 1\nname=1 0\nsandkasten=1 0 paket=15700\n\
        wert=0 0 4 1 -300 -300 8002000a 7 0 -300 80004002\nname=Windows.Foundation.IReference`1<Int32> 3 1 0\n\
        komma=2 2.75 text=0 1 80028ca0 guid=0 1 feld=80004001 1\n\
        adresse=0 0 https://nocta.example:8443/a/b%20c.svg?x=1#y .svg #y nocta.example /a/b%20c.svg ?x=1 https 8443 0 \
        https://nocta.example:8443/d falsch=80070057 1\nschlange=0 0 1 auskunft=0 1 0 0 0 nullzeichen=0 1\n\
         pakete=0 0 0 0 ende=8000000b einzeln=0 1 entfernen=80073cf1\n\
        zeile=0 1 4 nummern=5 ram=1 0 87\n";
    assert_eq!(stdout.replace("\r\n", "\n"), want, "{stderr}");
}

/// Sprachumfang der eingebauten Eingabeaufforderung anhand einer Stapeldatei
#[test]
fn batch_language() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cmd-sprache");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("c")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_nocta-run"))
        .arg(src_dir().join("sprache.bat"))
        .args(["eins", "zwei drei"])
        .env("NOCTA_PE_DRIVE_C", dir.join("c"))
        .env("TEMP", "C:\\")
        .current_dir(&dir)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let expected = "1:Hallo Nocta Welt eins zwei drei [eins \"zwei drei\"]
2:sprache.bat
3:gleich
4:a 
4:b
5:1 rot 0
5:2 gr un 0
5:3 blau 0
6:10
6:5
6:0
7:x z rest;ende
8:zwei
18::unter drei vier fuenf innen
19:fuenf
9:zurueck 7
eins
zwei
10:2 Zeilen mit e
a b.txt
11:nicht gefunden 0 9009
a 
b
c 
12:20 2
13:kopiert
14:C:\\t 
15:kopie.txt 12
16:weg
17:<>& \"a & b\" 100%

20:Hallo Welt
21:Hallo Welt []
22:Rest 
";
    // „popd“ und „cd u“ laufen in derselben Shell, %CD% wird beim Lesen der Zeile ersetzt
    let expected =
        expected.replace("14:C:\\t ", &format!("14:Z:{} ", dir.canonicalize().unwrap().display().to_string().replace('/', "\\")));
    assert_eq!(text, expected, "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(out.status.code(), Some(42));
}

/// Aufgabenplanung: Aufgabe aus XML wie bei Office, Auslöser beim Anlegen, Schalten, Abfragen, Löschen
#[test]
fn scheduled_tasks_run() {
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join("aufgaben");
    let _ = std::fs::remove_dir_all(&home);
    let c = home.join(".local/share/nocta/c");
    std::fs::create_dir_all(&c).unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_nocta-run"))
            .args(args)
            .env("HOME", &home)
            .env("NOCTA_LANG", "en")
            .env("LANG", "en_US.UTF-8")
            .env_remove("LC_ALL")
            .env_remove("NOCTA_PE_REGISTRY")
            .env_remove("WAYLAND_DISPLAY")
            .current_dir(&c)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).replace("\r\n", "\n");
        (out.status.code().unwrap_or(-1), text)
    };
    run(&["--programs"]);
    let tool = c.join("Windows/System32/schtasks.exe");
    let tasks = |args: &[&str]| run(&[&[tool.to_str().unwrap()], args].concat());
    let until = |what: &str, ok: &dyn Fn() -> bool| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !ok() {
            assert!(std::time::Instant::now() < end, "{what}");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    };
    let xml = r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers><RegistrationTrigger /><IdleTrigger /></Triggers>
  <Settings><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries></Settings>
  <Actions><Exec><Command>%windir%\System32\cmd.exe</Command><Arguments>/c "echo lief>>C:\lief.txt&amp; exit 7"</Arguments></Exec></Actions>
</Task>"#;
    let utf16: Vec<u8> = std::iter::once(0xFEFF).chain(xml.encode_utf16()).flat_map(u16::to_le_bytes).collect();
    std::fs::write(c.join("a.xml"), utf16).unwrap();
    let name = "Firma\\Mit Leer";
    let ran = || std::fs::read_to_string(c.join("lief.txt")).unwrap_or_default().lines().count();
    let list = || tasks(&["/query", "/tn", name, "/fo", "csv", "/nh", "/v"]).1;

    assert_eq!(tasks(&["/Delete", "/F", "/tn", name]).0, 1);
    let (code, text) = tasks(&["/Create", "/tn", name, "/XML", "C:\\a.xml"]);
    assert_eq!((code, text.contains("SUCCESS"), text.contains("IdleTrigger")), (0, true, true), "{text}");
    until("der Planer startet die Aufgabe", &|| list().contains("\"7\""));
    assert_eq!(ran(), 1);
    assert_eq!(tasks(&["/change", "/tn", name, "/disable"]).0, 0);
    assert!(list().contains("Disabled"), "{}", list());
    assert_eq!(tasks(&["/change", "/tn", name, "/enable"]).0, 0);
    assert_eq!(tasks(&["/run", "/tn", name]).0, 0);
    until("/run startet die Aufgabe", &|| ran() == 2);
    // Ohne /f fragt schtasks; ohne Antwort bleibt alles, wie es ist
    assert_eq!(tasks(&["/delete", "/tn", name]).0, 1);

    let warten = "C:\\Windows\\System32\\timeout.exe /t 600 /nobreak";
    let (code, text) = tasks(&["/create", "/tn", "Lang", "/tr", warten, "/sc", "monthly", "/mo", "LASTDAY", "/st", "03:00"]);
    assert_eq!(code, 0, "{text}");
    assert_eq!(tasks(&["/run", "/tn", "Lang"]).0, 0);
    until("die lange Aufgabe läuft", &|| tasks(&["/query"]).1.contains("Running"));
    assert_eq!(tasks(&["/end", "/tn", "lang"]).0, 0);
    let (_, table) = tasks(&["/query", "/tn", "lang"]);
    assert!(table.contains("03:00:00") && table.contains("Ready"), "{table}");

    assert_eq!(tasks(&["/delete", "/tn", "*", "/f"]).0, 0);
    assert!(!c.join("Windows/System32/Tasks/Firma").exists());
    assert!(tasks(&["/query"]).1.contains("no scheduled tasks"));
}

/// cmd aus Programmen heraus: system, _popen, ComSpec, Stapeldateien über CreateProcess
#[test]
fn cmd_from_programs() {
    let Some(exe) = build("cmdstart", "cmdstart", &[]) else { return };
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cmd-start");
    std::fs::create_dir_all(dir.join("c")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_nocta-run"))
        .arg("--strict")
        .arg(&exe)
        .env("NOCTA_PE_DRIVE_C", dir.join("c"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let expected = "shell 1
direkt 
system 5
popen a
popen b
pclose 0
comspec 1
\"zwei Worte\" & mehr
app 0
Stapel x y z
bat 9
C:\\Windows\\System32\\cmd.exe
where 0
";
    assert_eq!(text, expected, "stderr: {}", String::from_utf8_lossy(&out.stderr));
}

/// Vulkan-Fenster: Bild vom Grafiktreiber über dem Windows-Fenster, Maus geht ans Fenster
#[test]
fn vulkan_window() {
    // Die Köpfe von Vulkan gelten für alle Systeme; mingw liefert sie nicht mit
    let headers = Path::new(env!("CARGO_TARGET_TMPDIR")).join("vulkan-include");
    std::fs::create_dir_all(&headers).unwrap();
    for d in ["vulkan", "vk_video"] {
        let _ = std::os::unix::fs::symlink(Path::new("/usr/include").join(d), headers.join(d));
    }
    if !headers.join("vulkan/vulkan.h").exists() {
        eprintln!("ÜBERSPRUNGEN: libvulkan-dev nicht installiert");
        return;
    }
    let Some(exe) = build("vulkan", "vulkan", &["-I", headers.to_str().unwrap(), "-lgdi32"]) else { return };
    if i686() {
        let (code, out, _) = run(&exe, &[], &[]);
        assert_eq!((code, out.as_str()), (0, "kein vulkan\n"), "KI-PE-051");
        return;
    }
    let c = start_compositor();
    let (mut prog, rx) = spawn_gui(&c, &exe);
    let mut seen = Vec::new();
    let first = rx.recv_timeout(std::time::Duration::from_secs(20)).expect("Ausgabe").trim().to_string();
    if first == "kein vulkan" {
        eprintln!("ÜBERSPRUNGEN: kein Vulkan-Treiber");
        return;
    }
    assert_eq!(first, "erweiterungen 1 0");
    wait_line(&rx, &mut seen, "flaeche");
    if seen.iter().any(|l| l.starts_with("fehler geraet")) {
        return;
    }
    assert!(seen.iter().any(|l| l.trim() == "flaeche 1 1 320x200"), "{seen:?}");
    wait_line(&rx, &mut seen, "bilder 5");
    let win = find_window(&c, "Nocta Vulkan Test");
    assert_eq!((win["width"].as_i64(), win["height"].as_i64()), (Some(320), Some(200)));
    let (x, y) = (win["x"].as_u64().unwrap() as u32, win["y"].as_u64().unwrap() as u32);
    wait_pixel(&c, x + 160, y + 100, [255, 0, 255], "Bild von Vulkan");
    click(&c, x + 100, y + 50);
    wait_line(&rx, &mut seen, "klick 100 50");
    // Super+Q schließt; danach räumt das Programm alles auf
    for (code, st) in [(125, "press"), (16, "press"), (16, "release"), (125, "release")] {
        ipc(&c, serde_json::json!({"cmd": "key", "code": code, "state": st}));
    }
    wait_line(&rx, &mut seen, "ende");
    assert_eq!(prog.0.wait().unwrap().code(), Some(0));
}

/// Zertifikatsketten mit eigener Wurzel: nur die richtige Kette besteht, jeder Mangel wird gemeldet
#[test]
fn certificate_chains() {
    let Some(exe) = build("certkette", "certkette", &["-lcrypt32"]) else { return };
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("certs-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let ssl = |args: &str| {
        let o = Command::new("openssl").args(args.split(' ')).current_dir(&d).output().expect("openssl");
        assert!(o.status.success(), "openssl {args}: {}", String::from_utf8_lossy(&o.stderr));
    };
    ssl("req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -keyout ca.key -out ca.pem -days 9000 -subj /CN=Wurzel");
    ssl("req -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -keyout s.key -out s.csr -subj /CN=nocta.test");
    std::fs::write(d.join("ext"), "subjectAltName=DNS:nocta.test\nextendedKeyUsage=serverAuth\nbasicConstraints=CA:FALSE\n").unwrap();
    ssl("x509 -req -in s.csr -CA ca.pem -CAkey ca.key -CAcreateserial -out s.pem -days 9001 -extfile ext"); // überlebt die Wurzel um einen Tag
    ssl("x509 -in ca.pem -outform DER -out ca.der");
    ssl("x509 -in s.pem -outform DER -out s.der");
    let (code, out, err) = run(&exe, &[], &[d.join("ca.der").to_str().unwrap(), d.join("s.der").to_str().unwrap()]);
    let _ = std::fs::remove_dir_all(&d);
    assert_eq!(code, 0, "{out}{err}");
    let want = "speicher 1 0, zertifikat 1
maschine 1
gut: 2 Glieder, Status 0, Richtlinie 1 0
falscher Name: 2 Glieder, Status 0, Richtlinie 1 0x800b010f
Name egal: 2 Glieder, Status 0, Richtlinie 1 0
abgelaufen: 2 Glieder, Status 0x1, Richtlinie 1 0x800b0101
Datum egal: 2 Glieder, Status 0x1, Richtlinie 1 0
falscher Zweck: 2 Glieder, Status 0x10, Richtlinie 1 0x800b0110
System kennt sie nicht: 2 Glieder, Status 0x20, Richtlinie 1 0x800b0109
fremd und abgelaufen, Datum egal: 2 Glieder, Status 0x21, Richtlinie 1 0x800b0109
Aussteller fehlt: 1 Glieder, Status 0x10000, Richtlinie 1 0x800b010a
Sperrung unbekannt: 2 Glieder, Status 0x1000040, Richtlinie 1 0x80092013
Zweck Server: Größe 1 1, 1 0 1 1.3.6.1.5.5.7.3.1
Zweck Wurzel: Größe 1 1, 1 0x80092004 0 -
Wurzel von Microsoft: 1 0x800b0109
veraendert: 2 Glieder, Status 0x8, Richtlinie 1 0x80096004
";
    assert_eq!(out.replace('\r', ""), want);
}

/// XML-Dokumente mit MSXML 6: lesen, suchen, umbauen, speichern, Fehler melden
#[test]
fn xml_documents() {
    let Some(exe) = build("xml", "xml", &["-lole32", "-loleaut32", "-luuid"]) else { return };
    let (code, out, err) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "{out}{err}");
    let want = r#"Name 0 1
neu 0
Dokument 0 1
laden 0 -1
xml 0 <?xml version="1.0"?>\r\n<v xmlns:n="u:n"><p id="1" art="a&amp;b"> eins </p><p id="2">zwei<b/></p><n:q/><!--k--></v>\r\n
Kinder 4 1:p 1:p 1:n:q 8:#comment
Suche 0
Text 0 eins
Attribut 0 8 a&b
ohne Länge 0 1
keins 1 1
setzen 0
Attribute 3
Knoten 0 <p id="1" art="a&amp;b" neu="42"> eins </p>
ohne Präfix 80004005
mit Präfix 0 1
einfügen 0 1
entfernen 0
anhängen 0
Schleife 80004005
Knoten 0
Stück 0 rü
Baum 0 <v xmlns:n="u:n"><x>a&lt;b</x><p id="2">zwei<b/></p><n:q/><!--k--><p id="1" art="a&amp;b" neu="42"> eins </p><y:z xmlns:y="u:y">grün</y:z></v>
Strom 0 0 -1
Datei 0 0 -1
Anfang <?xml version="1.0" encoding="UTF-8"?>
fehlt 1 0 800c0006
kaputt 1 0 c00ce56d Zeile 2
Base64 0 Tm9jdGE=
Bytes 0 2011 Nocta
Ende 0 0
"#;
    assert_eq!(out.replace("\r\n", "\n"), want, "{err}");
}

/// Umwandlungen (XSLT) und Prüfung gegen XML-Schemas über die Klassen von MSXML
#[test]
fn xml_transforms_and_schemas() {
    let Some(exe) = build("xmlregeln", "xmlregeln", &["-lole32", "-loleaut32", "-luuid"]) else { return };
    let (code, out, err) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "{out}{err}");
    let want = r#"Text 0 <?xml version="1.0" encoding="UTF-16"?><r><c n="1">eins</c><c n="2">zwei</c></r>
Baum 0 <?xml version="1.0"?>\r\n<r><c n="1">eins</c><c n="2">zwei</c></r>\r\n
Vorlage 0 80004005
Prozessor 0 0 0 2
umwandeln 0 0 -1
Ergebnis 0 <?xml version="1.0" encoding="UTF-16"?><r>Jürgen<c n="1">eins</c><c n="2">zwei</c></r>
Strom 0 0 <?xml version="1.0" encoding="UTF-8"?><r><c n="1">eins</c><c n="2">zwei</c></r>
Strom frei 1
Vorlage frei 0
unbekannt 80004005 
Sammlung 0 falsch 80004005 erstes 0 unvollständig 80004005 zweites 0 alle 0 Zahl 2
Name 0 u:z
ohne Schema 1 c00ce224 Grund
Schemas 0 0 9
gültig 0 0 -
laden 1 0 ohne Prüfung 0 -1
zu lang 1 c00ce169 Grund
fremd 1 c00ce014 Grund
Attribut fehlt 1 c00ce020 Grund
Sammlung frei 0
"#;
    assert_eq!(out.replace("\r\n", "\n"), want, "{err}");
}

/// Kleine Helfer der Installer: Kabinette auspacken, Speicherwarnung, Pfadargumente, Zieladressen, Fehlernummern
#[test]
fn setup_helpers() {
    let libs = ["-lsetupapi", "-lshlwapi", "-liphlpapi", "-lwinhttp", "-lws2_32"];
    let Some(exe) = build("einrichten", "einrichten", &libs) else { return };
    let (code, out, err) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "{out}{err}");
    let want = r#"im kabinett a.txt 8
im kabinett sub\b.txt 9
ausgepackt 0
kabinett 1 gesehen 2
inhalt [ zweizwei]
weg 0 fehler 2
speicher 1 1 1
falsche art 0
argumente [/x 1] [-y] []
zeichen 3 8 4
adressen 0 2
zuerst ::1 1
anfrage 1 fehler 0
"#;
    assert_eq!(out.replace("\r\n", "\n"), want, "{err}");
}

/// Signierte Nachrichten lesen: aus dem Speicher und aus der Zertifikatstabelle einer Programmdatei
#[test]
fn signed_messages() {
    let Some(exe) = build("nachricht", "nachricht", &["-lcrypt32"]) else { return };
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("nachricht-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let ssl = |args: &str| {
        let o = Command::new("openssl").args(args.split(' ')).current_dir(&d).output().expect("openssl");
        assert!(o.status.success(), "openssl {args}: {}", String::from_utf8_lossy(&o.stderr));
    };
    ssl("req -x509 -newkey rsa:2048 -nodes -keyout k.pem -out c.pem -days 90 -set_serial 0x1234 -subj /O=Mond/CN=Nocta");
    std::fs::write(d.join("text"), "Hallo").unwrap();
    ssl("cms -sign -binary -nodetach -md sha256 -in text -signer c.pem -inkey k.pem -outform DER -out m.der");
    // Unterschrift an eine Kopie des Programms hängen: WIN_CERTIFICATE und Eintrag im Datenverzeichnis
    let (mut pe, message) = (std::fs::read(&exe).unwrap(), std::fs::read(d.join("m.der")).unwrap());
    pe.resize(pe.len().next_multiple_of(8), 0);
    let (at, len) = (pe.len() as u32, (8 + message.len()).next_multiple_of(8) as u32);
    let nt = u32::from_le_bytes(pe[0x3C..0x40].try_into().unwrap()) as usize;
    let dirs = nt + 24 + if pe[nt + 24..nt + 26] == [0x0B, 1] { 96 } else { 112 };
    pe[dirs + 32..dirs + 36].copy_from_slice(&at.to_le_bytes());
    pe[dirs + 36..dirs + 40].copy_from_slice(&len.to_le_bytes());
    pe.extend(len.to_le_bytes());
    pe.extend([0, 2, 2, 0]);
    pe.extend(&message);
    pe.resize((at + len) as usize, 0);
    std::fs::write(d.join("signiert.exe"), pe).unwrap();
    let (code, out, err) = run(&exe, &["--strict"], &[d.join("m.der").to_str().unwrap(), d.join("signiert.exe").to_str().unwrap()]);
    let _ = std::fs::remove_dir_all(&d);
    let shown = "unterzeichner=1 zertifikate=1 inhalt=1.2.840.113549.1.7.1
aussteller=O=Mond, CN=Nocta nummer=2,34 hash=2.16.840.1.101.3.4.2.1 verfahren=1.2.840.113549.1.1.1 unterschrift=256
zeit=1 8 1
pruefsumme=1 32
ohne=0 8009100f index=0 80091008
zertifikat=Mond, Nocta
";
    let want = format!(
        "stuecke=0 1 1 art=2\ninhalt=Hallo\nzu=1\nabfrage=1 10001 8 1\n{shown}abfrage=1 10001 10 1\n{shown}\
         falsche art=0 80092009\nopus=1 Mond 1 http://xy 1\nunbekannt=0 2\nfertig\n"
    );
    assert_eq!(out.replace('\r', ""), want, "{err}");
    assert_eq!(code, 0, "{err}");
}

/// Eine wartende Pipe-Instanz lässt sich vererben; das Kind bedient sie, auch wenn der Elternprozess
/// seine schließt
#[test]
fn inherited_pipe_server() {
    let Some(exe) = build("pipeerbe", "pipeerbe", &[]) else { return };
    let (code, out, err) = run(&exe, &[], &[]);
    assert_eq!(code, 0, "{out}{err}");
    let out = out.replace('\r', "");
    let (child, parent): (Vec<&str>, Vec<&str>) = out.lines().partition(|l| l.starts_with("Kind:"));
    assert_eq!(child, ["Kind: Name \\nocta_erbe, zweite Instanz 1, dritte 0 Fehler 231"], "{err}");
    assert_eq!(parent, ["Name frei 0", "1 Kast 1", "1 Kast 2", "1 Kast 3", "Kind endet mit 7, danach frei 1"], "{err}");
}

/// Ein Programm legt sich selbst als Windows-Dienst an, startet und steuert ihn (D-076)
#[test]
fn windows_services() {
    let Some(exe) = build("dienst", "dienst", &["-municode", "-ladvapi32"]) else { return };
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("dienst-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_nocta-run"))
        .arg(&exe)
        .env("NOCTA_PE_REGISTRY", d.join("reg"))
        .env("XDG_RUNTIME_DIR", &d)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&d);
    let (out, err) = (String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert_eq!((o.status.code(), out.trim()), (Some(0), "alles in Ordnung"), "{err}");
}

/// Threadvorrat: Arbeit, Zeitgeber, Warten, Aufräumgruppen, Zeitgeber-Warteschlangen
#[test]
fn thread_pool() {
    let Some(exe) = build("threadvorrat", "threadvorrat", &[]) else { return };
    let o = Command::new(env!("CARGO_BIN_EXE_nocta-run")).arg(&exe).output().unwrap();
    let (out, err) = (String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert_eq!((o.status.code(), out.trim()), (Some(0), "alles in Ordnung"), "{err}");
}

/// Gespeicherte Zugangsdaten: verschlüsselt auf der Platte, dazu Dateilisten und Formatnamen
#[test]
fn stored_credentials() {
    let Some(exe) = build("zugangsdaten", "zugangsdaten", &["-ladvapi32", "-lshell32", "-loleaut32"]) else { return };
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("zugangsdaten-{}", std::process::id()));
    let run = dir.join("run");
    std::fs::create_dir_all(&run).unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_nocta-run"));
    let o = c.arg(&exe).env("NOCTA_PE_REGISTRY", dir.join("reg")).env("XDG_RUNTIME_DIR", &run).output().unwrap();
    let text = String::from_utf8_lossy(&o.stdout);
    assert!(o.status.success() && text.contains("alles in Ordnung"), "{text}\n{}", String::from_utf8_lossy(&o.stderr));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Zeichenketten, sortierte Tabellen, Registry und Handles über ntdll; dazu die Namen einer Datei
#[test]
fn native_calls() {
    let Some(exe) = build("kern", "kern", &["-ladvapi32"]) else { return };
    let reg = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("kern-reg-{}", std::process::id()));
    let out = Command::new(env!("CARGO_BIN_EXE_nocta-run")).arg(&exe).env("NOCTA_PE_REGISTRY", &reg).output().unwrap();
    let _ = std::fs::remove_dir_all(&reg);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.contains("alles in Ordnung"), "{text}{}", String::from_utf8_lossy(&out.stderr));
}

/// Formate aufzählen, Text in Text suchen, SignalObjectAndWait, seltenere Laufzeitfunktionen, Netzlaufwerke,
/// Bindungskontext
#[test]
fn formats_and_text_search() {
    let Some(exe) = build("aufzaehlen", "aufzaehlen", &["-lmpr", "-lshell32", "-lole32"]) else { return };
    let out = Command::new(env!("CARGO_BIN_EXE_nocta-run")).arg(&exe).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.contains("alles in Ordnung"), "{text}{}", String::from_utf8_lossy(&out.stderr));
}

/// Angaben für Bedienungshilfen (IAccPropServices): Kennungen gehen auf, falsche Fenster fallen auf
#[test]
fn accessibility_annotations() {
    let Some(exe) = build("zugang", "zugang", &["-lole32", "-loleaut32", "-luuid"]) else { return };
    let (code, stdout, stderr) = run(&exe, &[], &[]);
    let want = "dienst 00000000 1\nfenster 00000000 00000000 falsch 80070578\nkennung 00000000 00000000 1 1 7\n\
        wert 00000000 kurz 80070057 als_menue 80070057\nweg 00000000 menue 00000000\nfrei 0\n";
    assert_eq!((code, stdout.replace("\r\n", "\n").as_str()), (0, want), "{stderr}");
}

/// Text mit Verweisen (SysLink): lesen, ändern, umbrechen, Klick, Tab und Eingabetaste. Dazu Knopf
/// und Bild, die das Programm selbst malt
#[test]
fn link_control() {
    let Some(exe) = build("verweis", "verweis", &["-lcomctl32", "-lgdi32"]) else { return };
    let c = start_compositor();
    let (mut prog, rx) = spawn_gui(&c, &exe);
    let mut seen = Vec::new();
    wait_line(&rx, &mut seen, "ende");
    assert_eq!(prog.0.wait().unwrap().code(), Some(0));
    let want = [
        "klasse 1",
        "lesen 1 erster https://eins.test/ 2",
        "fehlt 0",
        "setzen 1",
        "umbruch 1 1",
        "treffer 1 0 erster",
        "daneben 0",
        "klick 7 von 7: 0 erster https://eins.test/",
        "eingabe 7 von 7: 1 zweiter https://zwei.test/",
        "befehl 1 0", // zweiter Verweis gesperrt: Eingabe geht an den Standardknopf des Dialogs
        "malen 8 art 4 kennung 8 zustand 0 flaeche 60 20 dc 1 fenster 1",
        "malen 8 art 4 kennung 8 zustand 11 flaeche 60 20 dc 1 fenster 1",
        "befehl 8 0",
        "malen 8 art 4 kennung 8 zustand 4 flaeche 60 20 dc 1 fenster 1",
        "malen 9 art 5 kennung 9 zustand 0 flaeche 30 20 dc 1 fenster 1",
        "malen 8 art 4 kennung 8 zustand 304 flaeche 60 20 dc 1 fenster 1",
        "rahmen 0 3 3 3",
        "rahmen 2",
        "ende",
    ];
    assert_eq!(seen, want);
}

/// Codepages umsetzen und erkennen über CMultiLanguage und mlang.dll
#[test]
fn code_pages_of_mlang() {
    let Some(exe) = build("mlang", "mlang", &["-lole32", "-loleaut32", "-luuid"]) else { return };
    let (code, stdout, stderr) = run(&exe, &[], &[]);
    let want = "dienst 0 1\nseite 0 1252 windows-1252 572\nfehlt 80004005\nname 0 utf-8 65001\nzu_unicode 0 4 | 0 5 4 e4 20ac\n\
        von_unicode 0 4 e4 80 78 3f\nersatz 0 &#8364;\nunbekannt 1 0\nerkannt 0 1 65001\nsprache 0 en-us | 0 407\n\
        aufzaehlung 0 2 1200 1201 | 1 4\nsprachen 1\nwandler 0 0 2 | 65001 1200\nstrom 0 3 a?b\nziel 0 2 65001 1200\ndll 0 1\nfrei 0\n";
    assert_eq!((code, stdout.replace("\r\n", "\n").as_str()), (0, want), "{stderr}");
}

/// Programme aus einem Paket sehen dessen Ordner VFS über den Systemordnern (D-181)
#[test]
fn package_folders_over_system_folders() {
    let Some(exe) = build("kern", "kern-paket", &["-ladvapi32"]) else { return };
    let c = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("paket-c-{}", std::process::id()));
    let (app, shared) = (c.join("Program Files/Paket"), c.join("Program Files/Common Files/Firma"));
    let package = app.join("VFS/ProgramFilesCommonX64/Firma");
    for d in [&package, &shared, &app.join("Programm")] {
        std::fs::create_dir_all(d).unwrap();
    }
    let own = app.join("Programm/kern.exe");
    std::fs::copy(&exe, &own).unwrap();
    std::fs::write(package.join("Teil.txt"), "Paket").unwrap();
    std::fs::write(shared.join("teil.txt"), "System").unwrap();
    std::fs::write(shared.join("echt.txt"), "").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_nocta-run"))
        .args([own.as_os_str(), "paket".as_ref()])
        .env("NOCTA_PE_DRIVE_C", &c)
        .env("NOCTA_PE_REGISTRY", c.join("reg"))
        .output()
        .unwrap();
    let landed = shared.join("neu.txt").is_file() && !package.join("neu.txt").exists();
    let _ = std::fs::remove_dir_all(&c);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && landed, "{text}{}", String::from_utf8_lossy(&out.stderr));
}

/// Office meldet sich selbst in der Registry an; msi.dll findet Produkt, Features und Komponenten
#[test]
fn products_registered_by_programs() {
    let Some(exe) = build("anmeldung", "anmeldung", &["-lmsi", "-ladvapi32"]) else { return };
    let c = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("anmeldung-c-{}", std::process::id()));
    std::fs::create_dir_all(&c).unwrap();
    let mut run = Command::new(env!("CARGO_BIN_EXE_nocta-run"));
    let out = run.arg(&exe).env("NOCTA_PE_DRIVE_C", &c).env("NOCTA_PE_REGISTRY", c.join("reg")).output().unwrap();
    let _ = std::fs::remove_dir_all(&c);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.contains("alles in Ordnung"), "{text}{}", String::from_utf8_lossy(&out.stderr));
}

/// Systemteile, die Steam und Chromium beim Start brauchen
#[test]
fn system_parts() {
    let libs = ["-lbcrypt", "-liphlpapi", "-lnetapi32", "-lwinmm", "-luserenv", "-lwinspool", "-lmsimg32", "-lgdi32", "-ladvapi32"];
    let Some(exe) = build("systemteile", "systemteile", &libs) else { return };
    let reg = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("systemteile-reg-{}", std::process::id()));
    let mut c = Command::new(env!("CARGO_BIN_EXE_nocta-run"));
    c.arg(&exe).env("NOCTA_PE_REGISTRY", &reg);
    // Schrift unter einem Namen, den es im System nicht gibt
    let font = reg.with_extension("ttf");
    match std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf") {
        Ok(mut f) => {
            let (from, to) = (b"DejaVu Sans Mono", b"Nocta Testletter");
            // Namen stehen einfach (Mac) und als UTF-16 (Windows) in der Datei
            for step in [1, 2] {
                for i in 1..f.len() - from.len() * step {
                    if (0..from.len()).all(|k| f[i + k * step] == from[k]) {
                        (0..to.len()).for_each(|k| f[i + k * step] = to[k]);
                    }
                }
            }
            std::fs::write(&font, f).unwrap();
            c.env("NOCTA_SCHRIFT", format!("Z:{}", font.display()).replace('/', "\\"));
        }
        Err(_) => eprintln!("DejaVu Sans Mono fehlt, mitgebrachte Schriften bleiben ungeprüft"),
    }
    let o = c.output().unwrap();
    let _ = std::fs::remove_dir_all(&reg);
    let _ = std::fs::remove_file(&font);
    let (out, err) = (String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert_eq!((o.status.code(), out.trim()), (Some(0), "alles in Ordnung"), "{err}");
}

/// openssl s_server auf einem freien Port; endet mit dem Test
struct TlsServer {
    child: std::process::Child,
    lines: std::sync::mpsc::Receiver<String>,
    port: String,
}
impl TlsServer {
    fn start(dir: &Path, cert: &str, args: &str) -> TlsServer {
        let mut c = Command::new("openssl");
        c.args(["s_server", "-accept", "127.0.0.1:0", "-alpn", "http/1.1", "-cert", &format!("{cert}.pem"), "-key", "s.key"]);
        c.args(["-cert_chain", "zwischen.pem"]).args(args.split(' ').filter(|a| !a.is_empty())).current_dir(dir);
        let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("openssl s_server");
        let out = std::io::BufReader::new(child.stdout.take().unwrap());
        let (tx, lines) = std::sync::mpsc::channel();
        std::thread::spawn(move || out.lines().map_while(Result::ok).try_for_each(|l| tx.send(l)));
        let mut s = TlsServer { child, lines, port: String::new() };
        s.port = s.wait("ACCEPT").rsplit(':').next().unwrap().to_string();
        s
    }
    fn wait(&self, part: &str) -> String {
        loop {
            let l = self.lines.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|_| panic!("„{part}“ kam nicht vom Server"));
            if l.contains(part) {
                return l;
            }
        }
    }
    fn say(&mut self, line: &str) {
        self.child.stdin.as_mut().unwrap().write_all(line.as_bytes()).unwrap();
    }
}
impl Drop for TlsServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Windows-eigenes TLS (Schannel): Abruf mit TLS 1.2 und 1.3, Schlüsselwechsel, und jedes Zertifikat,
/// das nicht passt, wird abgelehnt
#[test]
fn schannel_tls_client() {
    let Some(exe) = build("schannel", "schannel", &["-lsecur32", "-lws2_32", "-lcrypt32"]) else { return };
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("tls-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let ssl = |args: &str| {
        let o = Command::new("openssl").args(args.split(' ')).current_dir(&d).output().expect("openssl");
        assert!(o.status.success(), "openssl {args}: {}", String::from_utf8_lossy(&o.stderr));
    };
    // Sperrliste unter einer http-Adresse, die in den Zertifikaten steht
    let crl = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let crl_port = crl.local_addr().unwrap().port();
    let hits = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let (served, dir) = (hits.clone(), d.clone());
    std::thread::spawn(move || {
        for s in crl.incoming() {
            let mut s = s.unwrap();
            let mut line = String::new();
            std::io::BufReader::new(&s).read_line(&mut line).unwrap();
            let file = line.split(' ').nth(1).unwrap_or("").trim_start_matches('/').to_string();
            let body = std::fs::read(dir.join(&file)).unwrap_or_default();
            served.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let code = if body.is_empty() { "404 Not Found" } else { "200 OK" };
            let _ = write!(s, "HTTP/1.1 {code}\r\nContent-Length: {}\r\n\r\n", body.len());
            let _ = s.write_all(&body);
        }
    });

    let key = "-newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes";
    let ca = "[ca]\ndefault_ca=c\n[c]\ndatabase=index\ndefault_md=sha256\ndefault_crl_days=9\ncrlnumber=nummer\ncrl_extensions=x\n[x]\nauthorityKeyIdentifier=keyid\n";
    std::fs::write(d.join("nummer"), "01\n").unwrap();
    std::fs::write(d.join("ca.cnf"), ca).unwrap();
    std::fs::write(d.join("index"), "").unwrap();
    ssl(&format!("req -x509 {key} -keyout ca.key -out ca.pem -days 9 -subj /CN=Wurzel"));
    ssl(&format!("req {key} -keyout z.key -out z.csr -subj /CN=Zwischenstelle"));
    ssl(&format!("req {key} -keyout s.key -out s.csr -subj /CN=nocta.test"));
    let points = |list: &str| format!("crlDistributionPoints=URI:http://127.0.0.1:{crl_port}/{list}\n");
    let server = "subjectAltName=DNS:nocta.test\nextendedKeyUsage=serverAuth\nbasicConstraints=CA:FALSE\n";
    let sign = |csr: &str, by: &str, out: &str, ext: String| {
        std::fs::write(d.join("ext"), ext).unwrap();
        ssl(&format!(
            "x509 -req -in {csr}.csr -CA {by}.pem -CAkey {} -CAcreateserial -out {out}.pem -days 8 -extfile ext",
            if by == "ca" { "ca.key" } else { "z.key" }
        ));
    };
    sign("z", "ca", "zwischen", format!("basicConstraints=critical,CA:TRUE\nkeyUsage=keyCertSign,cRLSign\n{}", points("wurzel.crl")));
    sign("s", "zwischen", "gut", format!("{server}{}", points("zwischen.crl")));
    sign("s", "zwischen", "gesperrt", format!("{server}{}", points("zwischen.crl")));
    sign("s", "zwischen", "ohne", server.to_string());
    sign("s", "zwischen", "weg", format!("{server}{}", points("fehlt.crl")));
    let z = "-config ca.cnf -cert zwischen.pem -keyfile z.key";
    ssl(&format!("ca {z} -revoke gesperrt.pem"));
    for (args, name) in [(z, "zwischen"), ("-config ca.cnf -cert ca.pem -keyfile ca.key", "wurzel")] {
        ssl(&format!("ca {args} -gencrl -out {name}.crl.pem"));
        ssl(&format!("crl -in {name}.crl.pem -outform DER -out {name}.crl"));
    }
    let data: Vec<u8> = (0..150_000u32).map(|i| (i * 7 + i / 251) as u8).collect();
    std::fs::write(d.join("daten"), &data).unwrap();

    let run = |trust: bool, args: &[&str]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_nocta-run"));
        c.arg(&exe).args(args).env("XDG_CACHE_HOME", d.join("cache")).env_remove("http_proxy").env_remove("HTTP_PROXY");
        if trust {
            c.env("SSL_CERT_FILE", d.join("ca.pem"));
        }
        let o = c.output().unwrap();
        String::from_utf8_lossy(&o.stdout).replace('\r', "") + &String::from_utf8_lossy(&o.stderr)
    };
    let good = TlsServer::start(&d, "gut", "-WWW");
    let fetch = |s: &TlsServer, trust, name: &str, rest: &[&str]| run(trust, &[&["holen", &s.port, name, "daten"], rest].concat());
    // s_server schickt einen kurzen Kopf vor der Datei
    let body: Vec<u8> = [b"HTTP/1.0 200 ok\r\nContent-type: text/plain\r\n\r\n".as_slice(), &data].concat();
    let sum = body.iter().fold(0u32, |s, b| s.wrapping_mul(31).wrapping_add(u32::from(*b)));
    let ok = |protocol: &str| {
        format!("Protokoll {protocol}, 256 Bit, ALPN http/1.1, Zertifikate 2\ngesendet 0, gelesen {}, Summe {sum:#x}, Schluss 0\nEnde 0 0, frei 0 0\n", body.len())
    };
    assert_eq!(fetch(&good, true, "nocta.test", &[]), ok("0x800"));
    assert_eq!(fetch(&good, true, "nocta.test", &["13"]), ok("0x2000"));
    assert_eq!(fetch(&good, true, "boese.test", &["13"]), "Aufbau 0x80090322\n");
    assert_eq!(fetch(&good, true, "-", &["12"]), "Aufbau 0x80090322\n");
    assert_eq!(fetch(&good, true, "boese.test", &["12", "name-egal"]), ok("0x800"));
    assert_eq!(fetch(&good, false, "nocta.test", &[]), "Aufbau 0x80090325\n");
    assert_eq!(fetch(&good, false, "boese.test", &["13", "selbst"]), ok("0x2000"));
    assert!(fetch(&good, true, "nocta.test", &["10"]).contains("Anmeldung 0x80090331\n"));

    // Sperrlisten: je Adresse nur einmal geholt, danach aus dem Zwischenspeicher
    let count = || hits.load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(count(), 0, "ohne Auftrag wird nichts abgerufen");
    assert_eq!(fetch(&good, true, "nocta.test", &["12", "sperre"]), ok("0x800"));
    assert_eq!(fetch(&good, true, "nocta.test", &["13", "sperre"]), ok("0x2000"));
    assert_eq!(count(), 2);
    let revoked = TlsServer::start(&d, "gesperrt", "-WWW");
    assert_eq!(fetch(&revoked, true, "nocta.test", &["12", "sperre"]), "Aufbau 0x80092010\n");
    assert_eq!(fetch(&revoked, true, "nocta.test", &["12", "sperre-egal"]), "Aufbau 0x80092010\n");
    let without = TlsServer::start(&d, "ohne", "-WWW");
    assert_eq!(fetch(&without, true, "nocta.test", &["12", "sperre"]), "Aufbau 0x80092012\n");
    let gone = TlsServer::start(&d, "weg", "-WWW");
    assert_eq!(fetch(&gone, true, "nocta.test", &["12", "sperre"]), "Aufbau 0x80092013\n");
    assert_eq!(fetch(&gone, true, "nocta.test", &["12", "sperre-egal"]), ok("0x800"));

    // Gespräch mit Schlüsselwechsel (K verlangt von der Gegenseite eine Antwort)
    let mut talk = TlsServer::start(&d, "gut", "");
    let port = talk.port.clone();
    std::thread::scope(|t| {
        let client = t.spawn(|| run(true, &["reden", &port, "nocta.test"]));
        talk.wait("erste Zeile");
        talk.say("K\n");
        std::thread::sleep(Duration::from_millis(300));
        talk.say("Antwort eins\n");
        talk.wait("zweite Zeile");
        talk.say("Antwort zwei\n");
        let want = "gesendet 0\nAntwort: Antwort eins\ngesendet 0\nAntwort: Antwort zwei\nerneuert 1\nEnde 0 0, frei 0 0\n";
        assert_eq!(client.join().unwrap(), want);
    });
    drop((good, revoked, without, gone, talk));
    let _ = std::fs::remove_dir_all(&d);
}

/// Bildschirme und Tastaturbelegung kommen aus der Sitzung; RDW_INTERNALPAINT bestellt Bilder;
/// ein Fenster ohne verstellbaren Rand behält seine Größe
#[test]
fn display_keyboard_and_internal_paint() {
    let Some(exe) = build("anzeige", "anzeige", &["-lgdi32"]) else { return };
    let c = start_compositor_layout("de");
    let (mut prog, rx) = spawn_gui(&c, &exe);
    let mut seen = Vec::new();
    wait_line(&rx, &mut seen, "bilder 5, zuletzt ungueltig 0");
    let head: Vec<&str> = seen.iter().map(|l| l.trim()).take_while(|l| !l.starts_with("bilder")).collect();
    assert_eq!(
        head,
        [
            "groesse 800x600",
            "monitor 0,0 800x600 haupt 1 \\\\.\\DISPLAY1",
            "geraet 1 \\\\.\\DISPLAY1, modus 1 800x600 32 Bit",
            "wege 0 1",
            "zeigerbereich 1 800x600, frei 1",
            "vk 0x5a 0x11, scan 0x10",
            "taste z-Taste: 1 U+007A",
            "taste ^oe-Taste: 1 U+00D6",
            "taste @q-Taste: 1 U+0040",
        ]
    );
    let win = find_window(&c, "Nocta Anzeige Test");
    let key = |code: u32, st: &str| ipc(&c, serde_json::json!({"cmd": "key", "code": code, "state": st}));
    // ö (evdev 39) und Pfeil nach rechts (106, erweiterte Taste)
    for k in [39, 106] {
        key(k, "press");
        key(k, "release");
    }
    wait_line(&rx, &mut seen, "runter vk 0xc0 scan 0x27 erweitert 0");
    wait_line(&rx, &mut seen, "zeichen U+00F6");
    wait_line(&rx, &mut seen, "runter vk 0x27 scan 0x4d erweitert 1");
    // An der rechten unteren Ecke ziehen ändert nichts
    let at = |k: &str| win[k].as_i64().unwrap();
    let (x, y) = (at("x") + at("width"), at("y") + at("height"));
    let ptr = |x: i64, y: i64, b: Option<&str>| {
        let mut r = serde_json::json!({"cmd": "pointer", "x": x, "y": y});
        if let Some(b) = b {
            r["button"] = b.into();
        }
        ipc(&c, r)
    };
    ptr(x + 1, y + 1, None);
    ptr(x + 1, y + 1, Some("press"));
    ptr(x + 60, y + 50, None);
    ptr(x + 60, y + 50, Some("release"));
    std::thread::sleep(std::time::Duration::from_millis(300));
    let after = find_window(&c, "Nocta Anzeige Test");
    assert_eq!((&after["width"], &after["height"]), (&win["width"], &win["height"]));
    for (code, st) in [(125, "press"), (16, "press"), (16, "release"), (125, "release")] {
        key(code, st);
    }
    wait_line(&rx, &mut seen, "ende");
    assert_eq!(prog.0.wait().unwrap().code(), Some(0));
}

/// DPAPI, Aufwecken, Handles zwischen Prozessen, Zeiten beendeter Prozesse, Angaben zu Handles
#[test]
fn services_for_browsers() {
    let Some(exe) = build("dienste", "dienste", &["-lcrypt32", "-lws2_32"]) else { return };
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join("dienste-home");
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_nocta-run"))
        .arg(&exe)
        .env("HOME", &home)
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_RUNTIME_DIR", &home)
        .output()
        .unwrap();
    let want = "schuetzen 1, im Klartext 0
oeffnen 1, geheim, Testdaten
falsches Salz 0
veraendert 0
geweckt 300, zuegig 1
vererbt: Gruss vom Kind
verdoppelt: 42, Code 7
zeiten 1, gerechnet 1, Ende nach Anfang 1
art 0 Event
hstring Nocta 5, weg 0
protokolle -1 10055 4
beschreibung 0 0, gueltig 1, laenge 1 1, besitzer 1, liste 1 1
ladesperre 1, besitzer 0
";
    let text = String::from_utf8_lossy(&out.stdout).replace('\r', "");
    assert_eq!((out.status.code(), text.as_str()), (Some(0), want), "{}", String::from_utf8_lossy(&out.stderr));
}

/// Selbst gezeichnetes Aufklappfenster: richtige Stelle, durchsichtig, Mauseinfang; ein zweiter
/// Prozess malt in das Fenster
#[test]
fn overlay_window_and_foreign_drawing() {
    let Some(exe) = build("aufklapp", "aufklapp", &["-lgdi32"]) else { return };
    let c = start_compositor();
    let (mut prog, rx) = spawn_gui(&c, &exe);
    let mut seen = Vec::new();
    wait_line(&rx, &mut seen, "bereit");
    let win = find_window(&c, "Nocta Aufklapp Test");
    let (x, y) = (win["x"].as_u64().unwrap() as u32, win["y"].as_u64().unwrap() as u32);
    let (red, blue, green) = ([255, 0, 0], [0, 0, 255], [0, 200, 0]);
    wait_pixel(&c, x + 150, y + 150, blue, "Fenster");
    // Der Streifen stünde sonst dort, wohin die Fensterlage aus Sicht des Programms (100, 100) führt.
    let beside = |c: &Compositor| (400..440).map(|dx| pixel(c, x + dx, y + 150)).collect::<Vec<_>>();
    let before = beside(&c);
    click(&c, x + 20, y + 20);
    wait_line(&rx, &mut seen, "schatten 1 sichtbar 1");
    wait_line(&rx, &mut seen, "setzen 1");
    wait_line(&rx, &mut seen, "offen, unter dem Punkt 1");
    wait_pixel(&c, x + 110, y + 80, red, "deckende Hälfte");
    assert_eq!(pixel(&c, x + 160, y + 80), blue, "durchsichtige Hälfte");
    assert_eq!(beside(&c), before, "Schattenstreifen");
    // Klick im Popup: Koordinaten zählen ab seiner Ecke; danach rückt es nach 10,100
    motion(&c, x + 110, y + 70);
    click(&c, x + 110, y + 70);
    wait_line(&rx, &mut seen, "popup 10,20 im Fenster 110,70 drin 1");
    wait_pixel(&c, x + 20, y + 130, red, "verschoben");
    assert_eq!(pixel(&c, x + 110, y + 80), blue, "alte Stelle");
    // Klick daneben: kommt wegen SetCapture trotzdem beim Popup an, das sich dann schließt
    motion(&c, x + 250, y + 30);
    click(&c, x + 250, y + 30);
    wait_line(&rx, &mut seen, "popup 240,-70 im Fenster 250,30 drin 0");
    wait_pixel(&c, x + 20, y + 130, blue, "geschlossen");
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": x + 20, "y": y + 20, "button": "press", "which": "right"}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": x + 20, "y": y + 20, "button": "release", "which": "right"}));
    wait_line(&rx, &mut seen, "fremd 1 300x200, modus 1, welt 1");
    wait_line(&rx, &mut seen, "gemalt");
    wait_pixel(&c, x + 240, y + 50, green, "vom zweiten Prozess");
    wait_pixel(&c, x + 220, y + 120, green, "mit verschobenen Weltkoordinaten");
    assert_eq!(pixel(&c, x + 150, y + 150), blue);
    for (code, st) in [(125, "press"), (16, "press"), (16, "release"), (125, "release")] {
        ipc(&c, serde_json::json!({"cmd": "key", "code": code, "state": st}));
    }
    wait_line(&rx, &mut seen, "ende");
    assert_eq!(prog.0.wait().unwrap().code(), Some(0));
}

/// Aufgabendialoge: Mitteilungen und Nachrichten, Verweis, Aufklapper, Befehlsverweis, Seitenwechsel
#[test]
fn task_dialogs() {
    let Some(exe) = build("aufgabe", "aufgabe", &["-lcomctl32"]) else { return };
    let c = start_compositor();
    let (mut prog, rx) = spawn_gui(&c, &exe);
    let mut seen = Vec::new();
    wait_line(&rx, &mut seen, "zweiter 0 0");
    let place = |title: &str| {
        let w = find_window(&c, title);
        let n = |k: &str| w[k].as_u64().unwrap() as u32;
        (n("x"), n("y"), n("height"))
    };
    let (x, y, h) = place("Aufgabe Zwei");
    click(&c, x + 30, y + 22);
    wait_line(&rx, &mut seen, "verweis https://example.com/");
    click(&c, x + 40, y + h - 57);
    wait_line(&rx, &mut seen, "zweiter 10 1");
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while place("Aufgabe Zwei").2 <= h {
        assert!(std::time::Instant::now() < end, "Einzelheiten nicht aufgeklappt");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    // Aufklapper hat den Fokus: Die Eingabetaste klappt wieder zu.
    let key = |code: u32| ipc(&c, serde_json::json!({"cmd": "key", "code": code}));
    key(28);
    wait_line(&rx, &mut seen, "zweiter 10 0");
    let (x, y, _) = place("Aufgabe Zwei");
    click(&c, x + 100, y + 80);
    wait_line(&rx, &mut seen, "zweiter 1 0");
    find_window(&c, "Aufgabe Drei");
    key(1);
    wait_line(&rx, &mut seen, "zweiter fertig 0 knopf 2");
    find_window(&c, "Aufgabe Vier");
    key(28);
    wait_line(&rx, &mut seen, "ende");
    assert_eq!(prog.0.wait().unwrap().code(), Some(0));
    let want = "falsche groesse 0x80070057 knopf 0, ohne 0x80070057
meldung 7 0 0 daten 1
meldung 0 0 0 daten 1
sichtbar 1
meldung 6 202 0 daten 1
meldung 8 1 0 daten 1
balken vorher 0, danach 20, bereich 320000
gewachsen 1
takt 1
meldung 2 6 0 daten 1
meldung 2 101 0 daten 1
meldung 5 0 0 daten 1
erster 0 knopf 101 feld 202 haken 1
zweiter 7 0
zweiter 0 0
verweis https://example.com/
zweiter 10 1
zweiter 10 0
zweiter 2 301
zweiter 7 0
zweiter 1 0
zweiter 2 2
zweiter 5 0
zweiter fertig 0 knopf 2
vierter 0 knopf 4
ende";
    assert_eq!(seen.join("\n"), want);
}

/// Eigene Titelleiste (WM_NCHITTEST): ziehen, maximieren, zurück, minimieren und zurückholen
#[test]
fn own_title_bar() {
    let Some(exe) = build("rahmen", "rahmen", &["-lgdi32"]) else { return };
    let c = start_compositor();
    let (mut prog, rx) = spawn_gui(&c, &exe);
    let mut seen = Vec::new();
    wait_line(&rx, &mut seen, "Punkt daneben 0");
    wait_line(&rx, &mut seen, "bereit");
    let title = "Nocta Rahmen Test";
    let place = |c: &Compositor| {
        let w = find_window(c, title);
        let n = |k: &str| w[k].as_u64().unwrap() as u32;
        (n("x"), n("y"), n("width"), n("height"))
    };
    // Eigener Titel, eigene Knöpfe: Nocta setzt keine zweite Titelleiste darüber
    let frame = |c: &Compositor, title: &str, want: bool| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while find_window(c, title)["frame"] != want {
            assert!(std::time::Instant::now() < end, "Rahmen von „{title}“ sollte {want} sein");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    };
    frame(&c, title, false);
    let (x, y, w, h) = place(&c);
    wait_pixel(&c, x + 200, y + 150, [0, 0, 255], "Fenster");
    // Durchsichtiges Kindfenster: der Klick landet beim Elternfenster, in dessen Koordinaten
    motion(&c, x + 60, y + 110);
    wait_line(&rx, &mut seen, "ueber dem Inhalt");
    click(&c, x + 60, y + 110);
    wait_line(&rx, &mut seen, "Klick bei 60,110");
    wait_line(&rx, &mut seen, "verfolgt 1, warten 200");
    wait_line(&rx, &mut seen, "ruht bei 60,110, danach nur noch Verlassen 1");
    motion(&c, x + 50, y + 10);
    wait_line(&rx, &mut seen, "Inhalt verlassen");
    wait_line(&rx, &mut seen, "ueber dem Titel 2");
    // Behandelt das Programm das Drücken selbst, tut DefWindowProc beim Loslassen nichts
    motion(&c, x + 175, y + 10);
    click(&c, x + 175, y + 10);
    wait_line(&rx, &mut seen, "Schliessen gedrueckt");
    wait_line(&rx, &mut seen, "Schliessen losgelassen");
    // Am Titel ziehen
    let button = |c: &Compositor, x: u32, y: u32, how: &str| ipc(c, serde_json::json!({"cmd": "pointer", "x": x, "y": y, "button": how}));
    button(&c, x + 50, y + 10, "press");
    let until = |what: &str, ok: &dyn Fn((u32, u32, u32, u32)) -> bool| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !ok(place(&c)) {
            assert!(std::time::Instant::now() < end, "{what}: {:?}", place(&c));
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    };
    // Bis der Compositor die Bitte des Programms bekommen hat, bewegt sich noch nichts
    std::thread::sleep(std::time::Duration::from_millis(500));
    motion(&c, x + 70, y + 30);
    motion(&c, x + 90, y + 50);
    button(&c, x + 90, y + 50, "release");
    until("gezogen", &|p| p == (x + 40, y + 40, w, h));
    let (x, y) = (x + 40, y + 40);
    motion(&c, x + 145, y + 10);
    click(&c, x + 145, y + 10);
    wait_line(&rx, &mut seen, "neue Lage passt 1");
    wait_line(&rx, &mut seen, "Groesse Art 2, zoom 1, klein 0, zeigen 3, normal 300");
    until("maximiert", &|p| p.2 > w && p.3 > h);
    let (mx, my, ..) = place(&c);
    motion(&c, mx + 145, my + 10);
    click(&c, mx + 145, my + 10);
    wait_line(&rx, &mut seen, "Groesse Art 0, zoom 0, klein 0, zeigen 1, normal 300");
    until("wieder normal", &|p| p == (x, y, w, h));
    motion(&c, x + 115, y + 10);
    click(&c, x + 115, y + 10);
    wait_line(&rx, &mut seen, "Groesse Art 1, zoom 0, klein 1, zeigen 2");
    // Während ein Knopf gedrückt ist, holt DefWindowProc die Mausnachrichten selbst ab
    assert!(!seen.iter().any(|l| l.starts_with("WM_CLOSE") || l.starts_with("Loslassen kam")), "ein Klick wirkte doppelt: {seen:?}");
    seen.clear();
    wait_line(&rx, &mut seen, "zurueckholen 1");
    wait_line(&rx, &mut seen, "Groesse Art 0, zoom 0, klein 0, zeigen 1, normal 300");
    let (x, y, nw, nh) = place(&c);
    assert_eq!((nw, nh), (w, h));
    wait_pixel(&c, x + 200, y + 150, [0, 0, 255], "wieder da");
    frame(&c, title, false);
    ipc(&c, serde_json::json!({"cmd": "key", "code": 44}));
    wait_line(&rx, &mut seen, "ziehbar");
    find_window(&c, "Nocta Ziehbar");
    find_window(&c, "Nocta Ohne Rahmen");
    frame(&c, "Nocta Ohne Rahmen", false);
    // Nocta sieht mehrmals nach; auch danach bleibt der Rahmen
    std::thread::sleep(std::time::Duration::from_millis(1500));
    frame(&c, "Nocta Ziehbar", true);
    ipc(&c, serde_json::json!({"cmd": "key", "code": 16}));
    wait_line(&rx, &mut seen, "ende");
    assert_eq!(prog.0.wait().unwrap().code(), Some(0));
}

/// DirectWrite: Systemschriften, Schriftdatei, Zeichen und Maße
#[test]
fn directwrite_fonts() {
    let Some(exe) = build("directwrite", "directwrite", &["-ldwrite"]) else { return };
    if !Path::new("/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf").exists() {
        eprintln!("ÜBERSPRUNGEN: DejaVu-Schriften nicht installiert");
        return;
    }
    let (code, out, err) = run(&exe, &[], &[]);
    let want = "fabrik 0
sammlung 0, mehrere 1
gefunden 0 1
quatsch 0 0xffffffff
familie DejaVu Sans
fett 0 700
schnitt 0, em 2048, A 1, fehlt 0, breite 1
pfad 0, laenge stimmt 1, datei da 1
strom 0, kopf 1, gross 1
hinter dem Ende abgelehnt 1
verweis 0 0, lokal 1, gross 1
gleich 1, fett 700, schritt 1, A da 1, fest 0, farbig 0, paletten 0
modus 0 5 1, schriftsatz 0x80004001
ende
";
    assert_eq!((code, out.replace('\r', "").as_str()), (0, want), "{err}");
}

/// Direct3D 10 (Software-Gerät), Direct2D und WIC: gemalt wird wirklich, geprüft werden einzelne Punkte
#[test]
fn software_graphics() {
    let Some(exe) = build("grafik", "grafik", &["-lole32", "-luuid", "-lgdi32", "-lwindowscodecs"]) else { return };
    let (code, out, err) = run(&exe, &[], &[]);
    let want = "karte 0x887a0004, prozessor 0 stufe a100
ansichten 0 0, shader 0 0 0, kaputt abgelehnt 1
dreiecke grund rot gruen blau weiss rand
textur frei 0
fabrik 0 geraet 0 kontext 0 ziel 0 32x32
formen 0 rot gemischt halb kante kreis neben strich darunter gedreht beschnitten
umriss 0 flaeche 78.5 drin 1 draussen 1 figuren 1 bis 12.0 12.0
bild 0, gemalt 0 bogen ausserhalb verlauf kachel kachel links rechts ebene davor
fehler 0x88990014 marken 7 100000009, danach 0
netz 0 0 zweimal 1 zerlegt 0 0 gemalt 0 mitte rand ecke geglaettet abgelehnt 1
frei 0
gdi 0 0 blau 1 weiss 1
schrift 0, balken 2, strich 1, darunter 1
wic 0, png 0 2x1 1 1, zu frueh 0x88982f0c, umgerechnet 0 0 ffff0000 80008000, zu klein 0x88982f8c
gif 0 1 blau 1, jpeg 0 1 8x8 grau 1, unsinn 0x88982f50
wic-ziel 0 0 rot gemischt halb kante kreis neben strich darunter gedreht beschnitten
kette 0 0 0 gedreht 2x4, ffff0000 ffff0000
eigenes geraet 1
bild frei 0
am Ende 0 0
";
    assert_eq!((code, out.replace('\r', "").as_str()), (0, want), "{err}");
}

/// SVG in Direct2D: ID2D1DeviceContext5, ID2D1SvgDocument, ID2D1SvgElement, ID2D1SvgPaint
#[test]
fn svg_pictures() {
    let Some(exe) = build("svgbild", "svgbild", &["-ld2d1", "-lole32", "-luuid", "-lwindowscodecs", "-lshlwapi"]) else { return };
    let (code, out, err) = run(&exe, &[], &[]);
    let want = "fabrik 0 ziel 0 kontext 0
dokument 0, kaputt 1 1
gemalt ff000000 ff0000ff ffffffff ffffffff doppelt ff0000ff
finden 0 1, marke 8007007a 0 path, kinder 1 0
davor 0 g
rot 0 ffff0000 geerbt 1 1, falsch 80070057 zurueck 0 1 0
farbe 0 0 ff00ff00 lebt ffff0000, objekt 0 art 1
text 0 0 #00ff00
neu 0 ffff0000 weg 0 ffffffff kreis 1
ausgabe 0 1 1
leer 0 ffffffff
frei 0
am Ende 0
";
    assert_eq!((code, out.replace('\r', "").as_str()), (0, want), "{err}");
}

/// Direct2D-Effekte (eingebaute und eigene mit Pixelshader), gemalt in ein IWICBitmap des Programms
#[test]
fn software_effects() {
    let args = ["-O2", "-static", "-Wno-delete-non-virtual-dtor", "-ld2d1", "-lole32", "-luuid", "-lwindowscodecs"];
    let Some(exe) = build_with(&mingw("g++"), "effekte.cpp", "effekte", &args) else { return };
    let (code, out, err) = run(&exe, &[], &[]);
    let want = "fabrik 0, ziel 0, kontext 0
fremdes bild 0 gelesen 1 geschrieben 1 offen 0 behalten gemalt leer
umkehren 0 umgekehrt durchsichtig daneben
eigenschaften 1 0 0 Color 16, gesetzt 0 0 1, falsch 0x80070057 0x88990029
ausschnitt 0, rahmen 0 2 2 6 6 gefuellt bis daneben
farben 0 blau rot, doppelt 0 rand rot rot blau ende, kacheln 0 rot blau
weich 0 mitte 1 rand 1 fern 1, aus 0 scharf neben, schatten 0 darueber dunkel frei
unbekannt 0x88990028, angemeldet 0x80070057 0, gelistet 1
anfang 2, kaputt 1 shader 0 1 0, schritt 0, plan 0 0 0 0 0 0, falsch 0x80070057 0x80070057 0x80070057
ohne zweites bild 1, anteil 0 0.5, gemischt 0 links rechts, verschoben 0 leer gruen unten
kreis 0x88990020, danach 0
abgemeldet 0, uebrig 0, eigene 0, bild 1 offen 0
";
    assert_eq!((code, out.replace('\r', "").as_str()), (0, want), "{err}");
}

/// Was neuere Chromium-Fassungen (ChatGPT) beim Start brauchen
#[test]
fn chromium_start() {
    let Some(exe) = build("chromium", "chromium", &["-lole32", "-luuid", "-lws2_32"]) else { return };
    let (code, out, err) = run(&exe, &[], &[]);
    let want = "ohne 0x800401f0
sta 0 3, wechsel 0x80010106
frei 0 1
unbekannt 0x80040154
eigene 0, gebaut 1
speicher 0, 11 geschrieben, Hallo Strom
gelesen 0 Hallo
abgemeldet 1
band 1, form 1
zurueck 1 C:\\
darunter 1
zahl -1.234.567,89
ziffern 34
abschnitt 0, gross 1, geteilt
weg 0
name 0, 127.0.0.1:80
ende
";
    assert_eq!((code, out.replace('\r', "").as_str()), (0, want), "{err}");
}

/// Eigener Tonserver mit Ausgabe ins Leere, damit Tests ohne Lautsprecher Töne mitschneiden können
struct SoundServer(std::process::Child, PathBuf);
impl SoundServer {
    fn start() -> Option<SoundServer> {
        let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ton-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let child = Command::new("pulseaudio")
            .args(["-n", "--daemonize=no", "--use-pid-file=no", "--exit-idle-time=-1", "--disable-shm=yes"])
            .arg("--load=module-null-sink sink_name=leer")
            .arg(format!("--load=module-native-protocol-unix auth-anonymous=1 socket={}", d.join("s").display()))
            .env("HOME", &d)
            .env("XDG_RUNTIME_DIR", &d)
            .stderr(std::process::Stdio::null())
            .spawn();
        match child {
            Ok(c) => {
                let s = SoundServer(c, d);
                for _ in 0..500 {
                    if s.1.join("s").exists() {
                        return Some(s);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                panic!("Tonserver startet nicht");
            }
            Err(_) if std::env::var("NOCTA_REQUIRE_MINGW").is_ok() => panic!("pulseaudio fehlt"),
            Err(_) => {
                eprintln!("ÜBERSPRUNGEN: pulseaudio nicht installiert");
                None
            }
        }
    }
}
impl Drop for SoundServer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_dir_all(&self.1);
    }
}

/// Gespielte Töne kommen mit richtiger Höhe, Länge und Lautstärke beim Tonserver an
#[test]
fn sound_playback_and_loopback() {
    let Some(exe) = build("ton", "ton", &["-lole32", "-lwinmm", "-lm"]) else { return };
    let Some(server) = SoundServer::start() else { return };
    let out = Command::new(env!("CARGO_BIN_EXE_nocta-run"))
        .arg(&exe)
        .env("PULSE_SERVER", format!("unix:{}", server.1.join("s").display()))
        .output()
        .unwrap();
    let want = "1 x Lautsprecher (Nocta Audio), Richtung 0, Zustand 1
1 x Mikrofon (Nocta Audio), Richtung 1, Zustand 1
Mischformat 0xfffe, 2 Kanaele, 48000 Hz, 32 Bit
zweimal: 0x88890002, ohne Ereignis: 0x88890014
Puffer 2205, Lautstaerke 1.00, gespielt 0.5 s
nach Reset 0
WASAPI: gehoert
zweimal: 0x88890002, ohne Ereignis: 0x88890014
Puffer 2205, Lautstaerke 0.50, gespielt 0.5 s
nach Reset 0
WASAPI halb so laut: gehoert
Mischformat 0xfffe, 2 Kanaele, 48000 Hz, 32 Bit
waveOut: 1 Geraet, 2 Kanaele
schliessen beim Spielen: 33
fertig 4, Stelle 11024, Kennzeichen 0x3
waveOut ueber das Mikrofon: gehoert
Takt stimmt, danach 0
";
    let text = String::from_utf8_lossy(&out.stdout).replace('\r', "");
    assert_eq!(text, want, "{}", String::from_utf8_lossy(&out.stderr));
}

/// ZIP mit unverdichteten Einträgen
fn stored_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let crc =
        |d: &[u8]| !d.iter().fold(!0u32, |c, b| (0..8).fold(c ^ *b as u32, |c, _| if c & 1 != 0 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 }));
    let (mut out, mut dir) = (Vec::new(), Vec::new());
    for (name, d) in files {
        // gemeinsamer Teil beider Köpfe: Version, Kennzeichen, Verfahren, Zeit, Summe, Größen, Längen
        let mut head = [20u16, 0, 0, 0, 0].map(u16::to_le_bytes).concat();
        head.extend([crc(d), d.len() as u32, d.len() as u32, name.len() as u32].map(u32::to_le_bytes).concat());
        let at = out.len() as u32;
        out.extend([&b"PK\x03\x04"[..], &head, name.as_bytes(), d].concat());
        dir.extend([&b"PK\x01\x02\x14\x00"[..], &head, &[0; 10], &at.to_le_bytes(), name.as_bytes()].concat());
    }
    let n = (files.len() as u16).to_le_bytes();
    let (size, at) = ((dir.len() as u32).to_le_bytes(), (out.len() as u32).to_le_bytes());
    [&out[..], &dir, b"PK\x05\x06\0\0\0\0", &n, &n, &size, &at, &[0, 0]].concat()
}

fn windres(rc: &Path, res: &Path) -> bool {
    match Command::new(mingw("windres")).arg(rc).args(["-O", "coff", "-o"]).arg(res).status() {
        Ok(s) if s.success() => true,
        Ok(s) => panic!("windres fehlgeschlagen: {s}"),
        Err(_) if std::env::var("NOCTA_REQUIRE_MINGW").is_ok() => panic!("windres fehlt"),
        Err(_) => {
            eprintln!("ÜBERSPRUNGEN: windres nicht installiert");
            false
        }
    }
}

/// Setup der Bauart Squirrel: einrichten, auf eine neue Version bringen, starten, entfernen
#[test]
fn squirrel_setup() {
    use sha1::Digest;
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("squirrel-{}", mingw("gcc")));
    let _ = std::fs::remove_dir_all(&work);
    let home = work.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let res = work.join("probe.o");
    if !windres(&src_dir().join("squirrel.rc"), &res) {
        return;
    }
    let Some(app) = build("squirrel", "squirrel_probe", &[&res.to_string_lossy()]) else { return };
    let app = std::fs::read(app).unwrap();
    let setup = |version: &str, damaged: bool| {
        let spec = format!(
            "<package><metadata><id>NoctaProbe</id><version>{version}</version><title>Nocta Probe</title><authors>Nocta</authors></metadata></package>"
        );
        let pack = stored_zip(&[("NoctaProbe.nuspec", spec.as_bytes()), ("lib/net45/probe.exe", &app), ("lib/net45/da%20ten/x.txt", b"x")]);
        let sum: String = sha1::Sha1::digest(&pack).iter().map(|b| format!("{b:02X}")).collect();
        let name = format!("NoctaProbe-{version}-full.nupkg");
        let releases = format!("{} {name} {}", if damaged { "0".repeat(40) } else { sum }, pack.len());
        let zip = work.join(format!("paket-{version}-{damaged}.zip"));
        std::fs::write(&zip, stored_zip(&[("RELEASES", releases.as_bytes()), (&name, &pack)])).unwrap();
        let rc = zip.with_extension("rc");
        std::fs::write(&rc, format!("131 DATA \"{}\"\n", zip.display())).unwrap();
        let o = zip.with_extension("o");
        windres(&rc, &o);
        build("squirrel", &format!("squirrel_setup_{version}_{damaged}"), &[&o.to_string_lossy()]).unwrap()
    };
    let nocta = |exe: &Path, args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_nocta-run"))
            .arg(exe)
            .args(args)
            .env("HOME", &home)
            .env_remove("XDG_DATA_HOME")
            .env_remove("WAYLAND_DISPLAY")
            .output()
            .unwrap();
        (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stderr).into_owned())
    };
    let c = home.join(".local/share/nocta/c");
    let events = || std::fs::read_to_string(c.join("ereignisse.txt")).unwrap_or_default().replace('\r', "");
    let links = || {
        let mut v = Vec::new();
        let mut open = vec![c.join("Users")];
        while let Some(d) = open.pop() {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                match e.path() {
                    p if p.is_dir() => open.push(p),
                    p if p.extension().is_some_and(|x| x == "lnk") => v.push(e.file_name().to_string_lossy().into_owned()),
                    _ => {}
                }
            }
        }
        v
    };
    let starters = || std::fs::read_dir(home.join(".local/share/applications")).map_or(0, |d| d.count());

    let (code, err) = nocta(&setup("1.2.0", true), &["--silent"]);
    assert!(code == 1 && err.contains("Prüfsumme"), "{code} {err}");

    // Mit --silent startet das Programm nicht von selbst
    let (code, err) = nocta(&setup("1.2.0", false), &["--silent"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(events(), "--squirrel-install 1.2.0 0\n", "{err}");
    let user = std::fs::read_dir(c.join("Users")).unwrap().flatten().find(|e| e.path().join("AppData/Local/NoctaProbe").is_dir());
    let root = user.expect("Programmordner fehlt").path().join("AppData/Local/NoctaProbe");
    assert_eq!(std::fs::read(root.join("app-1.2.0/da ten/x.txt")).unwrap(), b"x");
    assert_eq!(links(), ["Nocta Probe.lnk", "Nocta Probe.lnk"]);
    assert!(starters() > 0, "kein Eintrag im Starter");

    // Zweites Setup: neue Version; ohne --silent startet sie danach
    let (code, err) = nocta(&setup("1.10.0", false), &[]);
    assert_eq!(code, 0, "{err}");
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !events().contains("ohne") && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(events().ends_with("--squirrel-obsolete 1.2.0 0\n--squirrel-updated 1.10.0 0\nohne - 0\n"), "{}\n{err}", events());

    // Update.exe startet die neueste Version und reicht Argumente durch
    let update = root.join("Update.exe");
    let (code, err) = nocta(&update, &["--processStartAndWait", "probe.exe", "-a", "--squirrel-firstrun"]);
    assert_eq!(code, 0, "{err}");
    assert!(events().ends_with("--squirrel-firstrun - -1\n"), "{}\n{err}", events());

    let (code, err) = nocta(&update, &["--uninstall"]);
    assert_eq!(code, 0, "{err}");
    assert!(events().ends_with("--squirrel-uninstall 1.10.0 0\n"), "{}\n{err}", events());
    assert!(!root.exists() && links().is_empty() && starters() == 0, "Reste: {:?}, {} Einträge", links(), starters());
}

/// Events, Mutexe und Semaphoren zwischen Prozessen: benannt, vererbt, verdoppelt, verlassen
#[test]
fn objects_shared_between_processes() {
    let Some(exe) = build("gemeinsam", "gemeinsam", &[]) else { return };
    let rt = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("gemeinsam_rt_{}", mingw("gcc")));
    let _ = std::fs::remove_dir_all(&rt);
    std::fs::create_dir_all(&rt).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_nocta-run")).arg(&exe).current_dir(&rt).env("XDG_RUNTIME_DIR", &rt).output().unwrap();
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout).replace('\r', ""), String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        stdout, "speicher=ok\nbenannt und geerbt=ok\nverlassen=ok\nvergessen=ok\nverdoppelt=ok\ngezaehlt=600\n",
        "{:?}\nstderr:\n{stderr}",
        out.status
    );
}

/// Threads anhalten, umleiten und fortsetzen, Fortsetzungs-Handler, KUSER_SHARED_DATA (D-121)
#[test]
fn language_runtimes() {
    let Some(exe) = build("laufzeit", "laufzeit", &["-O1"]) else { return };
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(if i686() { "laufzeit32" } else { "laufzeit64" });
    std::fs::create_dir_all(&dir).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_nocta-run")).arg("--strict").arg(&exe).current_dir(&dir).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let want = "laufend 0\n\
        anhalten 0 1 bewegt 0\n\
        kontext 1 1 1\n\
        einmal weiter 2 bewegt 0\n\
        weiter 1 bewegt 1\n\
        nochmal 0\n\
        reihe 100\n\
        umleiten 1 1 9\n\
        wartend 0 258 0\n\
        selbst 258 1 0\n\
        neu 1 2 1\n\
        orphan 1\n\
        seite 1 1 10 19045\n\
        teb 1\n\
        ordner 3 1 18\n\
        fortsetzen 1 0\n\
        entfernen 1 1 0\n\
        unbehandelt e0005678\n";
    assert_eq!(text, want, "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(out.status.code(), Some(42));
}

/// Netzprogramm ausführen; `proxy` steht für beide Protokolle in der Umgebung
fn run_net(exe: &Path, args: &[&str], proxy: Option<&str>, roots: Option<&Path>) -> String {
    let mut c = Command::new(env!("CARGO_BIN_EXE_nocta-run"));
    c.arg(exe).args(args);
    for v in ["http_proxy", "https_proxy", "no_proxy"] {
        c.env_remove(v).env_remove(v.to_uppercase());
        if let Some(p) = proxy.filter(|_| v != "no_proxy") {
            c.env(v, p);
        }
    }
    if let Some(r) = roots {
        c.env("SSL_CERT_FILE", r);
    }
    let o = c.output().unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(0), "{}\n{err}", String::from_utf8_lossy(&o.stdout));
    String::from_utf8_lossy(&o.stdout).replace('\r', "")
}
/// Selbst ausgestelltes Zertifikat für `localhost` und ein Server damit, der die Datei `daten` schickt
fn local_tls(name: &str) -> (PathBuf, TlsServer) {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let args = "req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -keyout s.key -out eigen.pem -days 9 -subj /CN=localhost -addext subjectAltName=DNS:localhost";
    let o = Command::new("openssl").args(args.split(' ')).current_dir(&d).output().expect("openssl");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    std::fs::copy(d.join("eigen.pem"), d.join("zwischen.pem")).unwrap();
    std::fs::write(d.join("daten"), "gut verpackt").unwrap();
    let s = TlsServer::start(&d, "eigen", "-WWW");
    (d, s)
}

/// SOAP-Dienst für `seife.c`; schreibt mit, was ankam
fn soap_server() -> (u16, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::Read;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = log.clone();
    let answer = move |s: std::net::TcpStream| {
        let mut r = std::io::BufReader::new(s.try_clone().unwrap());
        let mut w = s;
        loop {
            let (mut head, mut length) = (String::new(), 0);
            while !head.ends_with("\r\n\r\n") {
                let at = head.len();
                if r.read_line(&mut head).unwrap_or(0) == 0 {
                    return;
                }
                if let Some(v) = head[at..].to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            r.read_exact(&mut body).unwrap();
            let body = String::from_utf8(body).unwrap();
            let wanted = |l: &&str| ["content-type", "soapaction", "x-extra"].iter().any(|n| l.to_ascii_lowercase().starts_with(n));
            let mut lines = head.lines();
            let first = lines.next().unwrap().to_string();
            seen.lock().unwrap().push([&[&first[..]], &lines.filter(wanted).collect::<Vec<_>>()[..], &[&body[..]]].concat().join("\n"));
            let number = |n: &str| -> i32 {
                let at = body.find(&format!("<{n}>")).expect("Zahl fehlt") + n.len() + 2;
                body[at..].split('<').next().unwrap().parse().unwrap()
            };
            let new = body.contains("http://www.w3.org/2003/05/soap-envelope");
            let (soap, kind) = match new {
                true => ("http://www.w3.org/2003/05/soap-envelope", "application/soap+xml; charset=utf-8"),
                false => ("http://schemas.xmlsoap.org/soap/envelope/", "text/xml"),
            };
            let envelope =
                |inner: String| format!("<?xml version=\"1.0\"?>\n<S:Envelope xmlns:S='{soap}'>\n <S:Body>{inner}</S:Body>\n</S:Envelope>");
            let (status, kind, text) = match first.split(' ').nth(1).unwrap() {
                "/rechner" => {
                    let (a, b) = (number("a"), number("b"));
                    let inner = format!(
                        "<l:SummeAntwort xmlns:l='urn:laden'>\n<l:ergebnis> {} </l:ergebnis><l:teile><l:teil>{a}</l:teil><l:teil>{b}</l:teil></l:teile></l:SummeAntwort>",
                        a + b
                    );
                    ("200 OK", kind, envelope(inner))
                }
                "/fehler" => {
                    let inner = "<S:Fault><faultcode>S:Client</faultcode><faultstring>Das geht so nicht</faultstring><detail><Grund xmlns='urn:laden'>zu wenig Seife</Grund></detail></S:Fault>";
                    ("500 Internal Server Error", kind, envelope(inner.into()))
                }
                "/verboten" => ("401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"x\"", "text/plain", "wer da".into()),
                "/haengt" => {
                    // Wartet, bis der Anrufer auflegt
                    let _ = r.read(&mut [0]);
                    return;
                }
                _ => ("404 Not Found", "text/plain", "gibt es nicht".into()),
            };
            let _ = write!(w, "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\r\n{text}", text.len());
        }
    };
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            let answer = answer.clone();
            std::thread::spawn(move || answer(s));
        }
    });
    (port, log)
}

/// Windows Web Services: Strukturen als XML, SOAP-Dienst aufrufen, Fehler, Abbruch, einfaches HTTP
#[test]
fn web_services_soap() {
    let Some(exe) = build("seife", "seife", &[]) else { return };
    let (port, log) = soap_server();
    let out = run_net(&exe, &[&port.to_string()], None, None);
    let lines: Vec<&str> = out.lines().filter(|l| !l.ends_with(": 00000000")).collect();
    let want = [
        r#"<Bestellung nr="7" xmlns="urn:laden"><Name>Jürgen &amp; Co</Name><Preis>2.5</Preis><Waren><Ware>Äpfel</Ware><Ware>&lt;Nuß&gt;</Ware></Waren><Roh>YWJjZA==</Roh><bezahlt>true</bezahlt></Bestellung>"#,
        "7 1 2.5 2 1 1 Notiz 0 Roh 4 abcd 1",
        "falsche Zahl: 803d0000 ['x' is not a valid value of this type.]",
        "42 aus 2: 30 12",
        "Hintergrund 003d0000",
        "Rueckruf 00000000 1 da",
        "3",
        "zu: 803d0003 [The service proxy is not open.]",
        "1",
        "Fehler 803d0013",
        "Grund 00000000 zu wenig Seife",
        "Text: 00000000 [The server returned a fault: Das geht so nicht]",
        "verboten: 803d001c [The server returned HTTP status code '401' with text 'Unauthorized'.]",
        "haengt 003d0000",
        "Rueckruf 803d0004 1 Abbruch",
        "abbrechen 00000000",
        "abgebrochen: 803d0004 [The operation was aborted.]",
        "404 text/plain [gibt es nicht]",
        "Zustand 5",
        "Schluss",
    ];
    assert_eq!(lines, want, "{out}");
    let log = log.lock().unwrap();
    let old = |path: &str, a: i32, b: i32| {
        format!(
            "POST /{path} HTTP/1.1\nContent-Type: text/xml; charset=utf-8\nSOAPAction: \"urn:laden/Summe\"\n\
             <s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><Summe xmlns=\"urn:laden\"><a>{a}</a><b>{b}</b></Summe></s:Body></s:Envelope>"
        )
    };
    assert_eq!(log[0], old("rechner", 30, 12));
    assert_eq!(log[1], old("rechner", 1, 2));
    // SOAP 1.2 mit WS-Addressing; nur die Kennung der Nachricht ist jedes Mal anders
    let (head, id) = log[2].split_once("urn:uuid:").expect("MessageID");
    assert_eq!(
        format!("{head}{}", &id[36..]),
        format!(
            "POST /rechner HTTP/1.1\nContent-Type: application/soap+xml; charset=utf-8; action=\"urn:laden/Summe\"\n\
             <s:Envelope xmlns:s=\"http://www.w3.org/2003/05/soap-envelope\" xmlns:a=\"http://www.w3.org/2005/08/addressing\"><s:Header>\
             <a:MessageID></a:MessageID><a:Action s:mustUnderstand=\"1\">urn:laden/Summe</a:Action>\
             <a:To s:mustUnderstand=\"1\">http://127.0.0.1:{port}/rechner</a:To></s:Header>\
             <s:Body><Summe xmlns=\"urn:laden\"><a>-5</a><b>6</b></Summe></s:Body></s:Envelope>"
        )
    );
    assert_eq!(log[6], "GET /roh HTTP/1.1\nX-Extra: eins\n");
}

#[test]
fn winhttp_requests() {
    let Some(exe) = build("netz", "netz", &["-lwinhttp", "-lcrypt32"]) else { return };
    let web = webserver::WebServer::start();
    let port = web.port.to_string();
    let out = run_net(&exe, &["sofort", &port], None, None);
    assert_eq!(out, "einfach: 200 text/plain [GET /echo?a%20b HTTP/1.1|User-Agent=Netz/1|]\n\
             Stuecke: 200 text/plain [eins und zwei!]\n\
             bis Schluss: 200 text/plain [bis zum Ende]\n\
             Umleitung: 200 text/plain [GET /echo?da=1 HTTP/1.1|User-Agent=Netz/1|Cookie=keks=krumm|]\n\
             Kreis: Fehler 12156\n\
             Cookie: 200 text/plain [GET /echo HTTP/1.1|User-Agent=Netz/1|Cookie=keks=krumm|]\n\
             Felder 1 1 0 12155\n\
             gesendet 1 1 4\n\
             Post: 200 text/plain [POST /echo HTTP/1.1|User-Agent=Netz/1|Accept=text/a, text/b|Referer=http://her/|Cookie=keks=krumm|X-Eins=neu|X-Zwei=2|X-Drei=3|Anfang Ende]\n\
             vorher 0 12019\n\
             Laenge 0 122 10\n\
             Mehr 1 eins 8\n\
             Mehr 2 zwei 8\n\
             dann 12150\n\
             Datum 1 1994-11-06 08:49:37 Tag 0\n\
             Sun, 06 Nov 1994 08:49:37 GMT 1\n\
             Text Alles gut 18, HTTP/1.1\n\
             URL 1 ja\n\
             Art 3 4\n\
             Passport 1\n\
             Anmeldestufe 2\n\
             Entpacken 1\n\
             je Anfrage 1\n\
             gzip: 200 text/plain [klein klein klein klein klein ]\n\
             roh: 200 text/plain [ungepackt]\n\
             ohne Umleitung: 302 text/plain [dort]\n\
             ohne Anmeldung: 401 text/plain [wer da]\n\
             Verfahren 1 1 1 0\n\
             mit Anmeldung: 200 text/plain [herein]\n\
             Frist: Fehler 12002\n\
             kaputt: Fehler 12152\n\
             abgerissen: Daten 12030\n\
             zu 0 6\n\
             falsch 0 12018\n\
             Name: Senden 12007\n\
             Port: Senden 12029\n", "{out}");
    assert!(web.connections.load(std::sync::atomic::Ordering::SeqCst) <= 10, "Verbindungen werden wiederverwendet");
    let out = run_net(&exe, &["hintergrund", &port], None, None);
    assert_eq!(
        out,
        "verbinde 127.0.0.1 10\n\
             sende eins\n\
             gesendet 5 Paket, Antwort 1\n\
             Kopf 200\n\
             fertig [POST /echo HTTP/1.1|User-Agent=Netz/1|Paket]\n\
             los 1\n\
             zu ja\n\
             sende zwei\n\
             gesendet 0 -, Antwort 1\n\
             weiter nach /echo?da=1\n\
             sende zwei\n\
             Kopf 200\n\
             fertig [GET /echo?da=1 HTTP/1.1|User-Agent=Netz/1|Cookie=keks=krumm|]\n\
             zu ja\n\
             sende drei\n\
             gesendet 0 -, Antwort 1\n\
             Fehler 12017 bei 1\n\
             zu ja\n",
        "{out}"
    );
    let out = run_net(&exe, &["websocket", &port], None, None);
    assert_eq!(
        out,
        "Umstieg 1\n\
             Antwort 1\n\
             offen 1\n\
             gesendet 0 0\n\
             Teil 0 3 [Hallo We]\n\
             Teil 0 2 [lt]\n\
             gross 0 70000 0 0\n\
             Schluss 0 0 1000 [Tschuess]\n\
             danach 4317\n",
        "{out}"
    );
}

/// Zertifikate: gültig, unbekannte Wurzel, falscher Name, ausdrücklich hingenommen, und durch einen Proxy
#[test]
fn winhttp_and_wininet_tls() {
    let Some(exe) = build("netz", "netz-tls", &["-lwinhttp", "-lcrypt32"]) else { return };
    let Some(inet) = build("internet", "internet-tls", &["-lwininet"]) else { return };
    let (d, server) = local_tls("netz-tls");
    let own = d.join("eigen.pem");
    let good = "sicher: 200 text/plain [gut verpackt]\nFlaggen 0x20000001, Zertifikat ja\n";
    let get = |host: &str, ignore: &str, protocols: &str, roots, proxy| {
        run_net(&exe, &["tls", &server.port, host, ignore, protocols], proxy, roots)
    };
    assert_eq!(get("localhost", "0", "0", Some(&own), None), good);
    assert_eq!(get("localhost", "0", "0x800", Some(&own), None), good);
    assert_eq!(get("localhost", "0", "0", None, None), "abgelehnt 12175 0x8\n");
    assert_eq!(get("127.0.0.1", "0", "0", Some(&own), None), "abgelehnt 12175 0x10\n");
    // Die unbekannte Wurzel hinzunehmen heißt nicht, auch den falschen Namen hinzunehmen
    assert_eq!(get("127.0.0.1", "0x100", "0", None, None), "abgelehnt 12175 0x10\n");
    assert_eq!(get("127.0.0.1", "0x1100", "0", None, None), good.replace("0x20000001", "0x20001101"));
    let web = webserver::WebServer::start();
    let proxy = format!("http://127.0.0.1:{}", web.port);
    assert_eq!(get("localhost", "0", "0", Some(&own), Some(&proxy)), good);
    assert_eq!(web.connections.load(std::sync::atomic::Ordering::SeqCst), 1, "durch den Proxy");

    let url = |host: &str| format!("https://{host}:{}/daten", server.port);
    let open = |host: &str, flags: &str, roots| run_net(&inet, &["tls", "0", &url(host), flags], None, roots);
    assert_eq!(open("localhost", "0", Some(&own)), "sicher: 200 [gut verpackt]\n");
    assert_eq!(open("localhost", "0", None), "abgelehnt 12045\n");
    assert_eq!(open("127.0.0.1", "0", Some(&own)), "abgelehnt 12038\n");
    assert_eq!(open("127.0.0.1", "0x1000", Some(&own)), "sicher: 200 [gut verpackt]\n");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn wininet_requests() {
    let Some(exe) = build("internet", "internet", &["-lwininet"]) else { return };
    let web = webserver::WebServer::start();
    let port = web.port.to_string();
    let out = run_net(&exe, &["sofort", &port], None, None);
    assert_eq!(
        out,
        "einfach: 200 [GET /echo?x=1 HTTP/1.1|User-Agent=Internet/1|Accept=*/*|X-Eins=1|]\n\
             Umleitung: 200 [GET /echo?da=1 HTTP/1.1|User-Agent=Internet/1|Accept=*/*|Cookie=keks=krumm|X-Eins=1|]\n\
             Stuecke: 200 [eins und zwei!]\n\
             abgerissen: Lesen 12030\n\
             Senden 1\n\
             Post: 200 [POST /echo HTTP/1.1|User-Agent=Internet/1|Content-Type=text/x|Cookie=keks=krumm|a=1&b=2]\n\
             URL 1 ja 1\n\
             Beginn 1 1 5 1 4 1\n\
             Put: 200 [PUT /echo HTTP/1.1|User-Agent=Internet/1|eins zwei]\n\
             Mehr eins 4\n\
             Mehr zwei 4\n\
             dann 12150\n\
             knapp 0 122 20\n\
             Datum 1 Sun, 06 Nov 1994 08:49:37 GMT\n\
             Cookie 1 [keks=krumm] 10\n\
             eigen 1 1 11 1 [eigen=wert] 0 259\n\
             http://a.b/e?f%20g 18\n\
             http://a.b/f#g\n\
             1 https://rechner:444/pfad?frage 30\n\
             knapp 0 122 31\n\
             zu 0 6\n\
             Verbindung 1 0 12029\n",
        "{out}"
    );
    let out = run_net(&exe, &["hintergrund", &port], None, None);
    assert_eq!(
        out,
        "weiter /echo?da=1\n\
             offen 0 997\n\
             Handle 1 0\n\
             fertig [GET /echo?da=1 HTTP/1.1|User-Agent=Internet/1|Accept=*/*|Cookie=keks=krumm|]\n\
             Ende 7\n\
             Fehler 0 12029\n\
             Ende 8\n",
        "{out}"
    );
    // Unverschlüsselt fragt man den Proxy nach der ganzen Adresse
    let proxy = format!("http://ich:ge%20heim@127.0.0.1:{port}");
    let out = run_net(&exe, &["tls", "0", "http://fern.example/echo", "0"], Some(&proxy), None);
    assert_eq!(out, "sicher: 200 [GET http://fern.example/echo HTTP/1.1|User-Agent=Internet/1|Accept=*/*|Proxy-Authorization=Basic aWNoOmdlIGhlaW0=|]\n", "{out}");
}

/// Dienst und Aufrufer in zwei Prozessen; die Stubs erzeugt widl aus fern.idl
#[test]
fn remote_calls() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("fern-{}", mingw("gcc")));
    std::fs::create_dir_all(&dir).unwrap();
    let bits = if i686() { "--win32" } else { "--win64" };
    let widl = Command::new(mingw("widl"))
        .args([bits, "-Oicf", "-h", "-c", "-s", "--prefix-server=S_"])
        .arg(src_dir().join("fern.idl"))
        .current_dir(&dir)
        .status();
    match widl {
        Ok(s) => assert!(s.success(), "widl: {s}"),
        Err(_) if std::env::var("NOCTA_REQUIRE_MINGW").is_ok() => panic!("widl fehlt (Paket mingw-w64-tools)"),
        Err(_) => {
            eprintln!("ÜBERSPRUNGEN: widl nicht installiert");
            return;
        }
    }
    let (include, client, server) = (format!("-I{}", dir.display()), dir.join("fern_c.c"), dir.join("fern_s.c"));
    let args = ["-municode", "-w", "-DUSE_COMPILER_EXCEPTIONS", &include, client.to_str().unwrap(), server.to_str().unwrap(), "-lrpcrt4"];
    let Some(exe) = build("fern", "fern", &args) else { return };
    let (code, out, err) = run(&exe, &[], &[]);
    assert_eq!(
        (code, out.replace('\r', "").as_str()),
        (
            0,
            "ohne Dienst 1722 1722\n\
             mit Dienst 0\n\
             Summe 1047\n\
             Drehen 5 atcoN\n\
             Laenge 11 -100\n\
             Fuellen 10 5: 0 3 6 9 12\n\
             Struktur 42: 11 40 100 20\n\
             Text 8: 6 Ein Name! 3 5\n\
             Text ohne Zusatz 8 1\n\
             Offen 4010, Kette 123\n\
             Farbig 5 5 0\n\
             Bereich 20, daneben 1734\n\
             Anmeldung -1746, 0 610\n\
             Freigabe 0 1, noch einmal 1702\n\
             Netz 1\n\
             Dienst endet mit 7, Aufrufer sieht 1726, Speicher 0\n"
        ),
        "stderr: {err}"
    );
}

/// Bausteine für Dienste und Installationsclients (client.c)
#[test]
fn client_parts() {
    let libs = ["-lshlwapi", "-lshell32", "-lwtsapi32", "-luserenv", "-lrstrtmgr", "-ladvapi32", "-lole32", "-luuid"];
    let Some(exe) = build("client", "client", &libs) else { return };
    let (code, out, err) = run(&exe, &[], &[]);
    assert_eq!((code, out.replace('\r', "").as_str()), (0, CLIENT_PARTS), "stderr: {err}");
}
const CLIENT_PARTS: &str = "\
grenze 1 1
noch keiner 0 3
angelegt 1 1 aussen 0
grenze 1 1
kind anlegen 0 183
kind ohne raum 0
kind oeffnen 1 ereignis 1
zu 0 1
standard 0 wert 10
leer 0 [] 2
umbenannt 0 offen 0
neu 0 wert alt 2
rechte 0 1 0
benutzer 0 0
weg 0 2
sitzungen 1 1: 1 Console 0
token 1 0
profil 1 0 1
als er 1
neustart 0 32 0
zu klein 234 1
liste 0 1 ich 1 name client.exe zeit 1 grund 0
frei 0 0 ende 0 6
strom 0x80070002 0 0x80070050 1
schreiben 0 10, springen 0 6, lesen 0x1 4 6789
groesse 0 0 7 art 2 modus 2 name 1 zeit 1
kopie 0 5 5 23456, clone 0x80004001, frage 0, rest 0
nur lesen 0 1 0
laut endet mit 0x5
schnell endet mit 0xc0000409
taetigkeit 0 1 1 1
lesen 3 1 kurz
ordner 0 183 161 C:\\
name 0x80040154 -
";

/// Seiten für `web_browser_control`; das Protokoll enthält zu jeder Anfrage Methode, Pfad, eigene Kopfzeile und Inhalt
fn page_server() -> (u16, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::Read;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = log.clone();
    const PAGE: &str = "<!doctype html><title>x</title><body style='margin:0;background:#00f'>\
        <input id=i style='position:absolute;left:10px;top:10px;width:100px' onkeydown='try { external.Taste() } catch (e) {}'>\
        <button style='position:absolute;left:10px;top:50px;width:80px;height:30px' onclick='external.Klick(i.value, 7, true, 2.5)'>x</button>\
        <script>external.Farbe = external.Frage('wie?') + (external.Farbe + 1) + ('Fehlt' in external) + typeof external.Fehlt</script>";
    let answer = move |mut s: std::net::TcpStream| {
        let mut r = std::io::BufReader::new(s.try_clone().unwrap());
        let (mut head, mut length) = (String::new(), 0);
        while !head.ends_with("\r\n\r\n") {
            let at = head.len();
            if r.read_line(&mut head).unwrap_or(0) == 0 {
                return;
            }
            if let Some(v) = head[at..].to_ascii_lowercase().strip_prefix("content-length:") {
                length = v.trim().parse().unwrap();
            }
        }
        let mut body = vec![0; length];
        r.read_exact(&mut body).unwrap();
        let path = head.split(' ').nth(1).unwrap().to_string();
        let own =
            head.lines().filter(|l| l.to_ascii_lowercase().starts_with("x-nocta") || l.to_ascii_lowercase().starts_with("content-type"));
        let mut line = head.split(" HTTP").next().unwrap().to_string();
        own.for_each(|l| line += &format!("|{}", l.to_ascii_lowercase()));
        seen.lock().unwrap().push(format!("{line}|{}", String::from_utf8_lossy(&body)));
        let (status, page) = match path.as_str() {
            "/weiter" => ("302 Found\r\nLocation: urn:nocta:fertig?code=7", ""),
            "/" => ("200 OK", PAGE),
            "/formular" => ("200 OK", "<title>danke</title>"),
            _ => ("404 Not Found", "gibt es nicht"),
        };
        let _ =
            write!(s, "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{page}", page.len());
    };
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            let answer = answer.clone();
            std::thread::spawn(move || answer(s));
        }
    });
    (port, log)
}

/// Die eingebettete Browser-Komponente lädt, zeigt und bedient eine Seite, die mit dem Programm spricht (D-184)
#[test]
fn web_browser_control() {
    let own = std::env::var_os("NOCTA_PE_CHROMIUM").map(PathBuf::from);
    let usual = ["/usr/bin/chromium", "/usr/bin/chromium-browser", "/usr/bin/google-chrome"].map(PathBuf::from);
    if !own.into_iter().chain(usual).any(|p| p.exists()) {
        eprintln!("ÜBERSPRUNGEN: Chromium nicht installiert (NOCTA_PE_CHROMIUM)");
        return;
    }
    let Some(exe) = build("browser", "browser", &["-lole32", "-loleaut32", "-luuid", "-lgdi32", "-lurlmon"]) else { return };
    let (port, log) = page_server();
    let out = run_net(&exe, &[&port.to_string()], None, None);
    let want = "Name 1\nanmelden 0 0 1\nRahmen 0 0 1 0\nDokument 1\nanzeigen 0 0 internet explorer_server 200x100 1 1\n\
        vorher / 7 1\nsteht / \nFrage [wie?] 1\nFarbe [Grüße6falseundefined] 1 -3\nfertig / 4\n\
        Dokument 0 0\nAdresse /\nFarbe ff0000\nFokus 1\nKlick [Hä] 7 1 2.5\nTasten 1\n\
        vorher /formular 7 1 mit Daten\nsteht /formular\nfertig /formular 4\nHTML 0 danke complete neu\nschreiben 0 0\nFrage [geschrieben] 1\n\
        vorher /weiter 7 1\nvorher urn:nocta:fertig?code=7 7 1\nweg 0 0 0\nabmelden 0 80040200\nfrei 0\n";
    assert_eq!(out, want.replace("steht / \n", "steht /\n"), "{out}");
    let log = log.lock().unwrap();
    let pages: Vec<&String> = log.iter().filter(|l| !l.contains("favicon")).collect();
    let form = "POST /formular|content-type: application/x-www-form-urlencoded|x-nocta: ja|a=b&c";
    assert_eq!(pages[..], ["GET /|", form, "GET /weiter|"], "{log:?}");
}

/// Lücken, an denen die geprüften Programme des App-Centers hingen: ComboBoxEx32, alte Erzeuger von
/// comctl32, new/delete, freigegebene Argumentlisten, SafeArrayRedim, abbrechbares Lesen
#[test]
fn app_center_parts() {
    let Some(exe) = build("appcenter", "appcenter", APP_CENTER_LIBS) else { return };
    let (code, stdout, stderr) = run(&exe, &["--strict"], &[]);
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");
    for want in ["auswahlliste=ok\n", "erzeuger=ok\n", "laufzeit=ok\n", "varianten=ok\n", "sonstiges=ok\n", "abbrechen=ok\n", "fertig\n"] {
        assert!(stdout.contains(want), "fehlt {want:?} in:\n{stdout}");
    }
}
const APP_CENTER_LIBS: &[&str] = &["-lcomctl32", "-lole32", "-loleaut32", "-lshell32", "-lgdi32", "-luuid"];

/// WM_MOUSEACTIVATE geht vor dem Klick an die Kindfläche bis zum Hauptfenster, und nie gesetzte
/// Listenspalten fragt die Liste über LVN_GETDISPINFO ab
#[test]
fn app_center_window() {
    let Some(exe) = build("appcenter", "appcenter_fenster", APP_CENTER_LIBS) else { return };
    let c = start_compositor();
    let (mut prog, rx) = spawn_gui_args(&c, &exe, &["fenster"]);
    let mut seen = Vec::new();
    wait_line(&rx, &mut seen, "nachgefragt 1");
    wait_line(&rx, &mut seen, "bereit");
    let win = find_window(&c, "Nocta AppCenter Test");
    let (x, y) = (win["x"].as_u64().unwrap() as u32, win["y"].as_u64().unwrap() as u32);
    wait_focus(&c, "Nocta AppCenter Test");
    motion(&c, x + 300, y + 150);
    click(&c, x + 300, y + 150);
    wait_line(&rx, &mut seen, "kind geklickt");
    for (code, st) in [(125, "press"), (16, "press"), (16, "release"), (125, "release")] {
        ipc(&c, serde_json::json!({"cmd": "key", "code": code, "state": st}));
    }
    assert_eq!(prog.0.wait().unwrap().code(), Some(0));
}

/// Ein immer fälliger Zeitgeber verdrängt andere nicht; Nachsehen und Filter verbrauchen keinen (OneNotes Anmeldefenster)
#[test]
fn timers_take_turns() {
    let Some(exe) = build("zeitgeber", "zeitgeber", &[]) else { return };
    let out = run_net(&exe, &[], None, None);
    assert_eq!(out, "langsamer 1, schneller lief 1\nnachsehen 1 gefiltert 0 holen 1 2 danach 0\n");
}
