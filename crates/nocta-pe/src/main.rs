//! `nocta-run` – startet eine Windows-EXE (x86-64 PE32+ oder i386 PE32, D-030).
//!
//! Benutzung: `nocta-run [--strict] [--report] [--open] programm.exe [argumente…]`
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
    let mut report = false;
    let mut force_relocate = false;
    let mut open = false;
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
    let data = match std::fs::read(&path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("nocta-run: {path}: {e}");
            return ExitCode::from(2);
        }
    };
    let pe = match PeFile::parse(&data) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("nocta-run: {path}: {e}");
            return ExitCode::from(2);
        }
    };
    if pe.is_dll() {
        eprintln!("nocta-run: {path} ist eine DLL, kein Programm");
        return ExitCode::from(2);
    }
    // IMAGE_SUBSYSTEM_WINDOWS_CUI = 3; ohne Terminal ein Konsolenfenster öffnen
    // SAFETY: isatty hat keine Vorbedingungen.
    if open && pe.subsystem == 3 && unsafe { libc::isatty(1) } == 0 {
        use std::os::unix::process::CommandExt;
        let term = std::env::var("NOCTA_TERMINAL").unwrap_or_else(|_| "nocta-terminal".into());
        let me = std::env::current_exe().unwrap_or_else(|_| "nocta-run".into());
        let err = std::process::Command::new(&term).arg("-e").arg(me).args(&args).exec();
        eprintln!("nocta-run: Konsolenfenster ({term}) nicht startbar: {err}");
        return ExitCode::from(2);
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
