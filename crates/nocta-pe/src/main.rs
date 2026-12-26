//! `nocta-run` – startet eine Windows-EXE (x86-64 PE32+ oder i386 PE32, D-030).
//!
//! Benutzung: `nocta-run [--strict] [--report] [--open] programm.exe [argumente…]`
//!
//! `nocta-run --regsvr32 [/s] [/u] datei.dll`: eingebautes regsvr32 (Windows hat es als
//! eigenes Programm; CreateProcess auf `regsvr32.exe` landet hier, KI-PE-037).
//!
//! `nocta-run --programs`: installierte Windows-Programme als JSON; `nocta-run --command "…"`:
//! eine Windows-Befehlszeile ausführen (beides für nocta-winget).
//!
//! `--open` (Doppelklick im Dateimanager, nocta-run.desktop): Konsolenprogramme bekommen wie unter
//! Windows ein eigenes Konsolenfenster (nocta-terminal), wenn keines da ist.

use nocta_pe::loader::{self, MissingPolicy};
use nocta_pe::pe::PeFile;
use std::process::ExitCode;

/// 32-Bit-Programme brauchen Speicher unter 2 GiB (D-030); vorher der System-Allokator
#[global_allocator]
static ALLOC: nocta_pe::wow::Alloc = nocta_pe::wow::Alloc;

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut policy = MissingPolicy::LazyFail;
    // Muss vor dem ersten Thread kommen
    nocta_pe::fence::prepare(&mut args);
    nocta_pe::win::xproc::start();
    nocta_pe::win::process::wait_for_resume();
    nocta_pe::win::process::report_exit_code();
    if nocta_pe::win::remember_host_path() {
        nocta_pe::msi::apply_environment();
    }
    nocta_pe::builtin::install();
    nocta_pe::win::sysinfo::link_user_folders();
    let mut report = false;
    let mut force_relocate = false;
    let mut open = false;
    if args.first().map(String::as_str) == Some("--regsvr32") {
        nocta_pe::win::sysinfo::register_pending_ops_at_exit();
        return regsvr32(&args[1..]);
    }
    match args.first().map(String::as_str) {
        Some("--programs") => {
            println!("{}", nocta_pe::programs::list());
            return ExitCode::SUCCESS;
        }
        Some("--command") => {
            nocta_pe::win::sysinfo::register_pending_ops_at_exit();
            let line = args.get(1).map_or("", String::as_str);
            let Some(code) = nocta_pe::programs::command(line) else {
                eprintln!("nocta-run: „{line}“ wurde nicht gefunden");
                return ExitCode::from(2);
            };
            std::process::exit(code);
        }
        Some("--tasks") => std::process::exit(nocta_pe::tasks::planner(args.get(1).is_some_and(|a| a == "logon"))),
        Some("--task") => {
            nocta_pe::win::sysinfo::register_pending_ops_at_exit();
            std::process::exit(nocta_pe::tasks::run(args.get(1).map_or("", String::as_str)));
        }
        _ => {}
    }
    if args.first().map(String::as_str) == Some("--msi-aktion") {
        // DLL-Aktion eines Installationspakets, gestartet vom eingebauten msiexec
        std::process::exit(nocta_pe::msi::action::child(args.get(1).map_or("", String::as_str)));
    }
    while let Some(a) = args.first() {
        match a.as_str() {
            "--strict" => policy = MissingPolicy::Strict,
            "--report" => report = true,
            "--open" => open = true,
            // Testhilfe: Wunschadresse vorher belegen, damit Relokationen geprüft werden.
            "--force-relocate" => force_relocate = true,
            "--help" | "-h" => {
                println!("Benutzung: nocta-run [--strict] [--report] [--open] [--force-relocate] programm.exe [argumente…]");
                return ExitCode::SUCCESS;
            }
            _ => break,
        }
        args.remove(0);
    }
    // „Beim Neustart“ vorgemerkte Datei-Operationen: erledigt, wenn das letzte Windows-Programm
    // endet (auf jedem Weg über exit(), daher atexit).
    nocta_pe::win::sysinfo::register_pending_ops_at_exit();
    let Some(path) = args.first().cloned() else {
        eprintln!("Benutzung: nocta-run [--strict] [--report] [--open] [--force-relocate] programm.exe [argumente…]");
        return ExitCode::from(2);
    };
    // Paket aus dem Microsoft Store oder von einer Webseite; oft fast ein Gigabyte groß
    if nocta_pe::msix::is_package(std::path::Path::new(&path)) {
        std::process::exit(nocta_pe::msix::open(std::path::Path::new(&path), &args[1..]));
    }
    let data = match std::fs::read(&path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("nocta-run: {path}: {e}");
            return ExitCode::from(2);
        }
    };
    // Installationspaket (Doppelklick oder `nocta-run paket.msi /passive`)
    if data.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) && nocta_pe::msi::db::is_package(std::path::Path::new(&path)) {
        let line: Vec<String> = std::iter::once("/i".to_string()).chain(args).collect();
        std::process::exit(nocta_pe::msi::msiexec(&line));
    }
    // Platzhalter für cmd.exe & Co. und Stapeldateien führt nocta-run selbst aus
    let batch = nocta_pe::win::process::is_batch(std::path::Path::new(&path));
    if let Some(name) = nocta_pe::builtin::name_of(&data).or_else(|| batch.then(|| "cmd".into())) {
        if open && in_console(&args) {
            return ExitCode::from(2);
        }
        let given = std::env::var(nocta_pe::win::process::CMDLINE_ENV).ok();
        std::env::remove_var(nocta_pe::win::process::CMDLINE_ENV);
        let line = given.unwrap_or_else(|| {
            // Wie bei echten Programmen steht vorn der Windows-Pfad; cmd sucht darin nach „/c“
            let mut args = args.clone();
            let p = std::path::Path::new(&path);
            args[0] = nocta_pe::win::paths::to_windows(&p.canonicalize().unwrap_or_else(|_| p.to_path_buf()));
            nocta_pe::win::process::join_command_line(&args)
        });
        let line = if batch { nocta_pe::win::process::batch_command_line(&line) } else { line };
        if name == "squirrel" {
            // Update.exe im Ordner eines Programms: arbeitet dort, wo die Datei liegt
            let args = nocta_pe::win::process::split_command_line(&line);
            std::process::exit(nocta_pe::squirrel::update(std::path::Path::new(&path), args.get(1..).unwrap_or(&[])));
        }
        if name == "msix" {
            // Entfernen: Das Programm liegt im Ordner des Pakets
            let args = nocta_pe::win::process::split_command_line(&line);
            std::process::exit(nocta_pe::msix::remove(std::path::Path::new(&path), args.get(1..).unwrap_or(&[])));
        }
        std::process::exit(nocta_pe::builtin::run(&name, &line));
    }
    let pe = match PeFile::parse(&data) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("nocta-run: {path}: {e}");
            return ExitCode::from(2);
        }
    };
    if let Some(pack) = nocta_pe::squirrel::package(&pe) {
        std::process::exit(nocta_pe::squirrel::setup(pack, &args[1..]));
    }
    if pe.is_dll() {
        eprintln!("nocta-run: {path} ist eine DLL, kein Programm");
        return ExitCode::from(2);
    }
    // IMAGE_SUBSYSTEM_WINDOWS_CUI = 3
    if open && pe.subsystem == 3 && in_console(&args) {
        return ExitCode::from(2);
    }
    if nocta_pe::icon::wants_admin(&pe) {
        nocta_pe::win::security::become_admin();
    }
    if force_relocate {
        unsafe {
            libc::mmap(
                pe.image_base as *mut _,
                4096,
                libc::PROT_NONE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_FIXED_NOREPLACE,
                -1,
                0,
            );
        }
    }
    // Mitgelieferte DLLs werden neben der EXE gesucht; ihre DllMain läuft erst nach TEB/PEB
    {
        let p = std::path::Path::new(&path);
        *nocta_pe::win::fs::EXE_PATH.lock().unwrap() = Some(p.canonicalize().unwrap_or_else(|_| p.to_path_buf()));
    }
    nocta_pe::modules::defer_init();
    let img = match loader::load(&pe, policy) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("nocta-run: {path}: {e}");
            return ExitCode::from(2);
        }
    };
    nocta_pe::win::vulkan::prefer_for_wgpu(&data);
    if report {
        let r = &img.report;
        eprintln!("nocta-run: geladen bei 0x{:x}{}", r.base, if r.relocated { " (reloziert)" } else { "" });
        eprintln!("nocta-run: {} Importe aufgelöst, {} fehlen", r.resolved.len(), r.missing.len());
        for m in &r.missing {
            eprintln!("nocta-run:   fehlt: {m}");
        }
    }
    // Windows-Programme erwarten argv[0] als Programmpfad.
    match unsafe { loader::run(&img, args) } {
        Ok(code) => {
            nocta_pe::win::msvcrt::run_atexit();
            nocta_pe::modules::process_detach();
            std::process::exit(code as i32)
        }
        Err(e) => {
            eprintln!("nocta-run: {e}");
            ExitCode::from(2)
        }
    }
}

/// Ohne Terminal ein Konsolenfenster öffnen und dieses Programm darin starten. Kommt nur mit
/// `true` zurück, wenn das Fenster nicht startbar ist, sonst mit `false` (Terminal vorhanden).
fn in_console(args: &[String]) -> bool {
    // SAFETY: isatty hat keine Vorbedingungen.
    if unsafe { libc::isatty(1) } != 0 {
        return false;
    }
    use std::os::unix::process::CommandExt;
    let term = std::env::var("NOCTA_TERMINAL").unwrap_or_else(|_| "nocta-terminal".into());
    let me = std::env::current_exe().unwrap_or_else(|_| "nocta-run".into());
    let err = nocta_pe::win::host_command(&term).arg("-e").arg(me).args(args).exec();
    eprintln!("nocta-run: Konsolenfenster ({term}) nicht startbar: {err}");
    true
}

/// Eingebautes regsvr32: DLL laden, DllRegisterServer bzw. (mit /u) DllUnregisterServer rufen.
/// Exitcodes wie das Original: 0 Erfolg, 1 falsche Argumente, 3 Laden fehlgeschlagen,
/// 4 Einsprungpunkt fehlt, 5 die Funktion meldete einen Fehler. Meldungen gehen auf stderr
/// (statt eines Meldungsfensters ohne /s). /i und /n (DllInstall) werden nicht unterstützt.
fn regsvr32(args: &[String]) -> ExitCode {
    let mut unregister = false;
    let mut dll = None;
    for a in args {
        let l = a.to_ascii_lowercase();
        match l.as_str() {
            "/s" | "-s" => {}
            "/u" | "-u" => unregister = true,
            x if x.starts_with("/i") || x.starts_with("-i") || x == "/n" || x == "-n" => {
                eprintln!("regsvr32 (nocta-pe): {a} (DllInstall) wird nicht unterstützt (KI-PE-037)");
                return ExitCode::from(1);
            }
            _ => dll = Some(a.clone()),
        }
    }
    let Some(dll) = dll else {
        eprintln!("regsvr32 (nocta-pe): keine DLL angegeben");
        return ExitCode::from(1);
    };
    let unix = if dll.contains(':') || dll.contains('\\') {
        nocta_pe::win::paths::to_unix(&dll).ok()
    } else {
        Some(std::path::PathBuf::from(&dll))
    };
    let Some(data) = unix.as_ref().and_then(|p| std::fs::read(p).ok()) else {
        eprintln!("regsvr32 (nocta-pe): {dll} nicht gefunden");
        return ExitCode::from(3);
    };
    let pe = match PeFile::parse(&data) {
        Ok(p) if p.is_dll() => p,
        _ => {
            eprintln!("regsvr32 (nocta-pe): {dll} ist keine DLL");
            return ExitCode::from(3);
        }
    };
    let p = unix.unwrap();
    *nocta_pe::win::fs::EXE_PATH.lock().unwrap() = Some(p.canonicalize().unwrap_or(p));
    nocta_pe::modules::defer_init();
    let img = match loader::load(&pe, MissingPolicy::LazyFail) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("regsvr32 (nocta-pe): {dll}: {e}");
            return ExitCode::from(3);
        }
    };
    let export = if unregister { "DllUnregisterServer" } else { "DllRegisterServer" };
    // SAFETY: frisch geladenes Modul; die Funktionen haben laut Doku keine Parameter
    match unsafe { loader::run_dll_export(&img, &dll, export, &[]) } {
        Ok(0) => {
            nocta_pe::modules::process_detach();
            std::process::exit(0)
        }
        Ok(hr) => {
            eprintln!("regsvr32 (nocta-pe): {export} in {dll} meldet 0x{hr:08x}");
            std::process::exit(5)
        }
        Err(e) => {
            eprintln!("regsvr32 (nocta-pe): {e}");
            ExitCode::from(4)
        }
    }
}
