//! Brücke vom App-Center zu Flathub (D-044). Gleiche Schnittstelle wie nocta-winget, damit
//! die Store-Seite beide gleich bedient:
//!
//! - `nocta-flatpak --json search BEGRIFF` → JSON-Liste `[{"id","name","publisher","version","summary","icon"}]`
//!   (`icon`: Pfad zum Symbol aus den lokalen Flathub-AppStream-Daten, fehlt ohne Symbol)
//! - `nocta-flatpak --json show ID` → JSON-Objekt mit `description`, `license`, `size`, `installed`
//! - `nocta-flatpak --json install ID` → JSON-Zeilen `{"stage","progress","message"}` bzw. `{"error"}`
//! - `nocta-flatpak --json update` → Apps und Laufzeiten aktualisieren
//! - `nocta-flatpak --json uninstall ID` → JSON-Zeilen wie install
//!
//! Die letzte Zeile von install ist `{"stage":"done",…,"desktop":PFAD,"exec":BEFEHL}`
//! (Desktop-Eintrag der App und Startbefehl, für „Öffnen“, Verknüpfung, Dock).
//!
//! Installiert wird ins Benutzerkonto (`--user`, ohne Passwort); die Quelle „flathub“ trägt
//! nocta-session ein. `NOCTA_FLATPAK_BIN` ersetzt das flatpak-Programm (Tests).

use nocta_i18n::{tf, tr};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

const REMOTE: &str = "flathub";

fn flatpak() -> Command {
    Command::new(std::env::var("NOCTA_FLATPAK_BIN").unwrap_or_else(|_| "flatpak".into()))
}

/// Tabellen-Ausgabe von flatpak (ohne Terminal tab-getrennt) in Spalten
fn rows(out: &str) -> Vec<Vec<String>> {
    out.lines().filter(|l| !l.trim().is_empty()).map(|l| l.split('\t').map(|c| c.trim().to_string()).collect()).collect()
}

/// Suchtreffer: nur Apps von Flathub, je ID einmal (Zweige stable/beta)
pub fn parse_search(out: &str) -> Vec<Value> {
    let mut seen = std::collections::HashSet::new();
    let mut list = Vec::new();
    for r in rows(out) {
        let [id, name, summary, version, remotes, ..] = r.as_slice() else { continue };
        if !remotes.split(',').any(|x| x.trim() == REMOTE) || !seen.insert(id.clone()) {
            continue;
        }
        list.push(json!({"id": id, "name": name, "summary": summary, "version": version, "publisher": "Flathub"}));
    }
    list
}

/// Symbol einer Flathub-App aus den AppStream-Daten, die flatpak für die Suche ohnehin lokal hält
/// (Benutzerkonto vor System, 128 px vor 64 px)
fn icon_for(id: &str) -> Option<String> {
    let user = std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/share")))
        .map(|d| d.join("flatpak"));
    let bases = user.into_iter().chain(std::iter::once(std::path::PathBuf::from("/var/lib/flatpak")));
    icon_in(bases, id)
}

pub fn icon_in(bases: impl IntoIterator<Item = std::path::PathBuf>, id: &str) -> Option<String> {
    let arch = std::env::consts::ARCH;
    for base in bases {
        for size in ["128x128", "64x64"] {
            let p = base.join("appstream").join(REMOTE).join(arch).join("active/icons").join(size).join(format!("{id}.png"));
            if p.is_file() {
                return Some(p.to_string_lossy().into_owned());
            }
        }
    }
    None
}

/// `flatpak remote-info`: erste Zeile „Name - Zusammenfassung“, dann „Schlüssel: Wert“
pub fn parse_info(id: &str, out: &str) -> Value {
    let mut lines = out.lines().map(str::trim).filter(|l| !l.is_empty());
    let head = lines.next().unwrap_or_default();
    let (name, summary) = head.split_once(" - ").unwrap_or((head, ""));
    let mut o = json!({"id": id, "name": name, "description": summary, "publisher": "Flathub", "installable": true});
    for l in lines {
        let Some((k, v)) = l.split_once(':') else { continue };
        let v = v.trim();
        match k.trim() {
            "Version" => o["version"] = json!(v),
            "License" | "Lizenz" => o["license"] = json!(v),
            "Download" | "Herunterladen" => {
                if let Some(b) = parse_size(v) {
                    o["size"] = json!(b);
                }
            }
            "Runtime" | "Laufzeitumgebung" => o["installer_type"] = json!(format!("Flatpak ({v})")),
            _ => {}
        }
    }
    o
}

/// „71.2 MB“, „1,3 GB“, „900 kB“ → Bytes
pub fn parse_size(v: &str) -> Option<u64> {
    let v = v.replace('\u{a0}', " ").replace(',', ".");
    let (num, unit) = v.trim().split_once(' ')?;
    let n: f64 = num.parse().ok()?;
    let f = match unit.trim() {
        "bytes" | "B" => 1.0,
        "kB" | "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        _ => return None,
    };
    Some((n * f) as u64)
}

fn installed() -> Vec<String> {
    match flatpak().args(["list", "--app", "--columns=application"]).output() {
        Ok(o) => String::from_utf8_lossy(&o.stdout).lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect(),
        Err(_) => Vec::new(),
    }
}

fn fail(msg: &str) -> ! {
    println!("{}", json!({"error": msg}));
    std::process::exit(1);
}

fn line(stage: &str, progress: f64, message: &str) {
    println!("{}", json!({"stage": stage, "progress": progress, "message": message}));
    let _ = std::io::stdout().flush();
}

/// Exportierter Desktop-Eintrag einer im Benutzerkonto installierten App.
fn desktop_file(id: &str) -> Option<String> {
    let home = std::env::var_os("HOME")?;
    let data =
        std::env::var_os("XDG_DATA_HOME").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::Path::new(&home).join(".local/share"));
    let p = data.join("flatpak/exports/share/applications").join(format!("{id}.desktop"));
    p.exists().then(|| p.to_string_lossy().into_owned())
}

/// Startwerte für Apps, die ohne sie nicht laufen (D-167). Scheitert das, ist die App trotzdem installiert.
fn app_defaults(id: &str) {
    let script = std::env::var("NOCTA_APP_DEFAULTS").unwrap_or_else(|_| "/usr/lib/nocta/app-defaults".into());
    let _ = Command::new(script).arg(id).stdout(Stdio::null()).status();
}

/// install/update/uninstall: flatpak-Ausgabe zeilenweise in Fortschritt übersetzen. `app`: bei
/// install die App, deren Desktop-Eintrag und Startbefehl in die done-Zeile kommen.
fn run_with_progress(args: &[&str], done: &str, app: Option<&str>) {
    line("download", 0.05, tr("Verbinde mit Flathub"));
    let mut child = match flatpak().args(args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() {
        Ok(c) => c,
        Err(e) => fail(&tf!("flatpak nicht startbar: {e}", "flatpak could not be started: {e}")),
    };
    let mut steps = 0.0;
    let mut last_err = String::new();
    if let Some(out) = child.stdout.take() {
        for l in BufReader::new(out).lines().map_while(Result::ok) {
            let l = l.trim();
            if ["Installing", "Updating", "Uninstalling", "Installiere", "Aktualisiere", "Deinstalliere"].iter().any(|p| l.starts_with(p)) {
                steps += 1.0;
                // Anzahl der Teile (App, Laufzeit, Treiber) ist vorab unbekannt: nähert sich 90 %
                line("install", 0.1 + 0.8 * (1.0 - 0.6f64.powf(steps)), l);
            }
        }
    }
    if let Some(err) = child.stderr.take() {
        for l in BufReader::new(err).lines().map_while(Result::ok) {
            if !l.trim().is_empty() {
                last_err = l.trim().to_string();
            }
        }
    }
    match child.wait() {
        Ok(s) if s.success() => match app {
            Some(id) => {
                app_defaults(id);
                println!(
                    "{}",
                    json!({"stage": "done", "progress": 1.0, "message": done, "desktop": desktop_file(id), "exec": format!("flatpak run {id}")})
                );
            }
            None => line("done", 1.0, done),
        },
        _ => fail(if last_err.is_empty() { tr("flatpak ist mit Fehler beendet") } else { &last_err }),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let rest = match args.as_slice() {
        ["--json", rest @ ..] => rest,
        _ => {
            eprintln!("Aufruf: nocta-flatpak --json search|show|install|uninstall|update …");
            std::process::exit(2);
        }
    };
    match rest {
        ["search", q] => {
            let o = flatpak()
                .args(["search", "--columns=application,name,description,version,remotes", q])
                .output()
                .unwrap_or_else(|e| fail(&tf!("flatpak nicht startbar: {e}", "flatpak could not be started: {e}")));
            if !o.status.success() {
                fail(String::from_utf8_lossy(&o.stderr).trim());
            }
            let mut list = parse_search(&String::from_utf8_lossy(&o.stdout));
            for v in &mut list {
                if let Some(i) = v["id"].as_str().and_then(icon_for) {
                    v["icon"] = json!(i);
                }
            }
            println!("{}", Value::Array(list));
        }
        ["show", id] => {
            let o = flatpak()
                .args(["remote-info", "--user", REMOTE, id])
                .output()
                .unwrap_or_else(|e| fail(&tf!("flatpak nicht startbar: {e}", "flatpak could not be started: {e}")));
            if !o.status.success() {
                fail(String::from_utf8_lossy(&o.stderr).trim());
            }
            let mut v = parse_info(id, &String::from_utf8_lossy(&o.stdout));
            v["installed"] = json!(installed().iter().any(|i| i == id));
            if let Some(i) = icon_for(id) {
                v["icon"] = json!(i);
            }
            println!("{v}");
        }
        ["install", id] => run_with_progress(&["install", "--user", "-y", "--noninteractive", REMOTE, id], tr("Installiert"), Some(id)),
        ["update"] => run_with_progress(&["update", "--user", "-y", "--noninteractive"], tr("Alles aktuell"), None),
        ["uninstall", id] => run_with_progress(&["uninstall", "--user", "-y", "--noninteractive", id], tr("Entfernt"), None),
        _ => {
            eprintln!("unbekannter Befehl");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_from_local_appstream() {
        let dir = std::env::temp_dir().join(format!("nocta-fp-icon-{}", std::process::id()));
        let p = dir.join("appstream/flathub").join(std::env::consts::ARCH).join("active/icons/64x64");
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join("com.discordapp.Discord.png"), b"png").unwrap();
        let got = icon_in([dir.join("nichts"), dir.clone()], "com.discordapp.Discord").unwrap();
        assert!(got.ends_with("64x64/com.discordapp.Discord.png"));
        assert_eq!(icon_in([dir.clone()], "org.example.Fehlt"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn search_keeps_flathub_apps_once() {
        let out = "com.discordapp.Discord\tDiscord\tMessaging, voice and video\t0.0.80\tflathub\n\
                   com.discordapp.Discord\tDiscord\tMessaging\t0.0.81\tflathub-beta\n\
                   org.example.Other\tOther\tx\t1\tfremd\n";
        let l = parse_search(out);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0]["id"], "com.discordapp.Discord");
        assert_eq!(l[0]["version"], "0.0.80");
    }

    #[test]
    fn info_fields_and_sizes() {
        let out = "Discord - Messaging, voice and video client\n\n          ID: com.discordapp.Discord\n         Ref: app/com.discordapp.Discord/x86_64/stable\n     Version: 0.0.80\n     License: LicenseRef-proprietary\n    Download: 98.1 MB\n     Runtime: org.freedesktop.Platform/x86_64/24.08\n";
        let v = parse_info("com.discordapp.Discord", out);
        assert_eq!(v["name"], "Discord");
        assert_eq!(v["description"], "Messaging, voice and video client");
        assert_eq!(v["version"], "0.0.80");
        assert_eq!(v["size"], 98_100_000);
        assert_eq!(parse_size("1,5\u{a0}GB"), Some(1_500_000_000));
        assert_eq!(parse_size("??"), None);
    }
}
