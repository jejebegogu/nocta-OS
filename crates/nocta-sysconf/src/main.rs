//! nocta-sysconf – technische Systemeinstellungen (D-020).
//!
//!   nocta-sysconf get              → JSON aller Einstellungen (Wert, Typ, erlaubte Werte, Hilfe)
//!   nocta-sysconf get SCHLÜSSEL    → nur der Wert
//!   nocta-sysconf set SCHLÜSSEL WERT
//!
//! Ohne root holt sich `set` die Rechte über pkexec (polkit-Aktion org.nocta.sysconf).
//! Exitcodes: 0 ok, 1 Fehler beim Anwenden, 2 ungültiger Aufruf/Wert, 126 keine Berechtigung.

use nocta_i18n::tf;
use nocta_sysconf::{apply, describe_all, find, get, test_mode, validate};
use std::os::unix::process::CommandExt;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match a.as_slice() {
        ["get"] => println!("{}", describe_all()),
        ["get", key] => match find(key) {
            Some(s) => println!("{}", get(s)),
            None => fail(2, &tf!("Unbekannte Einstellung „{key}“", "Unknown setting “{key}”")),
        },
        ["set", key, value] => {
            let Some(s) = find(key) else { fail(2, &tf!("Unbekannte Einstellung „{key}“", "Unknown setting “{key}”")) };
            if let Err(e) = validate(s, value) {
                fail(2, &e);
            }
            // SAFETY: geteuid hat keine Vorbedingungen.
            if unsafe { libc_geteuid() } != 0 && !test_mode() {
                // Rechte über polkit holen; pkexec prüft die Aktion org.nocta.sysconf
                let exe = std::env::current_exe().unwrap_or_else(|_| "/usr/bin/nocta-sysconf".into());
                let err = std::process::Command::new("pkexec").arg(exe).args(["set", key, value]).exec();
                fail(126, &tf!("pkexec nicht ausführbar: {err}", "pkexec could not be run: {err}"));
            }
            if let Err(e) = apply(s, value) {
                fail(1, &e);
            }
        }
        // Beim Start (nocta-boot-menu.service, root)
        ["boot-language"] => {
            if let Err(e) = nocta_sysconf::boot::sync_language() {
                fail(1, &e);
            }
        }
        _ => {
            eprintln!("Aufruf: nocta-sysconf get [SCHLÜSSEL] | set SCHLÜSSEL WERT");
            std::process::exit(2);
        }
    }
}

fn fail(code: i32, msg: &str) -> ! {
    eprintln!("nocta-sysconf: {msg}");
    std::process::exit(code)
}

extern "C" {
    #[link_name = "geteuid"]
    fn libc_geteuid() -> u32;
}
