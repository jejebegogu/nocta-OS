//! nocta-snapshot – System-Snapshots auf Btrfs (D-009, D-024).
//!
//!   nocta-snapshot list                 → JSON {"snapshots":[{id, kind, date, description, pre, cleanup}]}
//!   nocta-snapshot create BESCHREIBUNG  → JSON {"id":N}
//!   nocta-snapshot restore ID           → JSON {"ok":true,"reboot_required":true,"backup":N,"old":"@alt-…","esp":"…"}
//!   nocta-snapshot cleanup              → JSON {"deleted":["@alt-…"]} (alte System-Subvolumes)
//!
//! Ohne root holt sich das Programm die Rechte über pkexec (polkit-Aktionen org.nocta.snapshot,
//! für restore org.nocta.snapshot.restore). Exitcodes: 0 ok, 1 Fehler, 2 ungültiger Aufruf,
//! 126 keine Berechtigung.

use nocta_i18n::{tf, tr};
use nocta_sysconf::{snapshot, test_mode};
use std::os::unix::process::CommandExt;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match a.as_slice() {
        ["list"] | ["create", _] | ["restore", _] | ["cleanup"] => {}
        _ => fail(2, tr("Aufruf: nocta-snapshot list | create BESCHREIBUNG | restore ID | cleanup")),
    }
    if let ["create", d] = a.as_slice() {
        if let Err(e) = snapshot::validate_description(d) {
            fail(2, &e);
        }
    }
    let restore_id = match a.as_slice() {
        ["restore", id] => Some(id.parse::<u32>().unwrap_or_else(|_| fail(2, tr("ID muss eine Zahl sein")))),
        _ => None,
    };
    // SAFETY: geteuid hat keine Vorbedingungen.
    if unsafe { libc_geteuid() } != 0 && !test_mode() {
        let exe = std::env::current_exe().unwrap_or_else(|_| "/usr/bin/nocta-snapshot".into());
        let err = std::process::Command::new("pkexec").arg(exe).args(&args).exec();
        fail(126, &tf!("pkexec nicht ausführbar: {err}", "pkexec could not be run: {err}"));
    }
    let out = match a.as_slice() {
        ["list"] => snapshot::list().map(|l| serde_json::json!({ "snapshots": l.iter().map(|s| s.to_json()).collect::<Vec<_>>() })),
        ["create", d] => snapshot::create(d).map(|id| serde_json::json!({ "id": id })),
        ["cleanup"] => snapshot::cleanup().map(|d| serde_json::json!({ "deleted": d })),
        _ => {
            let stamp = stamp();
            snapshot::restore(restore_id.unwrap(), &stamp)
                .map(|r| serde_json::json!({ "ok": true, "reboot_required": true, "backup": r.backup, "old": r.old, "esp": r.esp }))
        }
    };
    match out {
        Ok(v) => println!("{v}"),
        Err(e) => fail(1, &e),
    }
}

/// Zeitstempel für Subvolume-Namen (UTC, nur Ziffern und Bindestriche)
fn stamp() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, rem) = (t / 86400, t % 86400);
    // Kalenderdatum aus Tagen seit 1970 (proleptisch gregorianisch, Algorithmus von H. Hinnant)
    let z = days as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

fn fail(code: i32, msg: &str) -> ! {
    eprintln!("nocta-snapshot: {msg}");
    std::process::exit(code)
}

extern "C" {
    #[link_name = "geteuid"]
    fn libc_geteuid() -> u32;
}
