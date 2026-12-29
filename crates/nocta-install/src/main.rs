//! nocta-install – Backend des Installers (D-026).
//!
//!   nocta-install disks   → JSON {"can_encrypt":…,"disks":[…]} (Platte mit dem laufenden System: "system":true)
//!   nocta-install check   → Plan (JSON auf stdin) prüfen: {"ok":true,"warnings":[…]}
//!   nocta-install run     → Plan (JSON auf stdin) ausführen; je Schritt eine JSON-Zeile
//!                           {"step","percent","message"}, Fehler als {"error":…}
//!
//! Der Plan kommt über stdin, damit das Passwort in keiner Datei und keiner Befehlszeile steht.
//! `run` braucht root und holt sich die Rechte über pkexec (polkit-Aktion org.nocta.install).
//! Exitcodes: 0 ok, 1 Fehler bei der Installation, 2 ungültiger Aufruf/Plan, 126 keine Berechtigung.

use nocta_i18n::{tf, tr};
use nocta_install::{can_encrypt, cleanup, disks, parse_plan, run, Runner};
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("disks") => match disks() {
            Ok(d) => println!(
                "{}",
                serde_json::json!({ "can_encrypt": can_encrypt(), "disks": d.iter().map(|d| d.to_json()).collect::<Vec<_>>() })
            ),
            Err(e) => fail(1, &e),
        },
        Some(cmd @ ("check" | "run")) => {
            let dry = std::env::var_os("NOCTA_INSTALL_DRYRUN").is_some();
            // SAFETY: geteuid hat keine Vorbedingungen.
            if cmd == "run" && !dry && unsafe { libc_geteuid() } != 0 {
                // Plan bleibt auf stdin und wird an das Kind weitergereicht
                let exe = std::env::current_exe().unwrap_or_else(|_| "/usr/bin/nocta-install".into());
                let err = std::process::Command::new("pkexec").arg(exe).arg("run").exec();
                fail(126, &tf!("pkexec nicht ausführbar: {err}", "pkexec could not be run: {err}"));
            }
            let mut text = String::new();
            if std::io::stdin().read_to_string(&mut text).is_err() {
                fail(2, tr("Plan auf stdin nicht lesbar"));
            }
            let d = disks().unwrap_or_else(|e| fail(1, &e));
            let root = std::env::var("NOCTA_INSTALL_ROOT").unwrap_or_else(|_| "/".into());
            let (plan, warnings) = match parse_plan(&text, &d, Path::new(&root)) {
                Ok(p) => p,
                Err(e) => fail(2, &e),
            };
            if plan.encryption.is_some() && !dry && !can_encrypt() {
                fail(2, tr("Dieses Nocta kann die Festplatte noch nicht verschlüsseln, dafür braucht es ein neueres Installationsabbild"));
            }
            if cmd == "check" {
                println!("{}", serde_json::json!({ "ok": true, "warnings": warnings }));
                return;
            }
            let mut r = Runner::new(dry);
            if let Err(e) = run(&plan, &mut r) {
                cleanup(&mut r);
                println!("{}", serde_json::json!({ "error": e }));
                fail(1, &e);
            }
            if dry {
                for l in &r.log {
                    eprintln!("{l}");
                }
            }
        }
        _ => fail(2, tr("Aufruf: nocta-install disks | check < plan.json | run < plan.json")),
    }
}

fn fail(code: i32, msg: &str) -> ! {
    eprintln!("nocta-install: {msg}");
    std::process::exit(code)
}

extern "C" {
    #[link_name = "geteuid"]
    fn libc_geteuid() -> u32;
}
