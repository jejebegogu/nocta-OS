//! Updates im Hintergrund prüfen (nocta-update-check): Einstellungen und PackageKit-Abfrage.
//!
//! Es wird nur *gesucht* (RefreshCache + GetUpdates), nie installiert. Installieren bleibt im
//! App-Center (bzw. später eine Systemeinstellung des Kern-Threads für automatische
//! Sicherheitsupdates).

use nocta_i18n::{tf, tr};
use std::path::PathBuf;

/// Einstellungen aus `~/.config/nocta/updates` (Zeilen `check=on|off`, `interval_hours=N`).
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub check: bool,
    pub interval_hours: u32,
}

impl Default for Config {
    fn default() -> Self {
        Config { check: true, interval_hours: 6 }
    }
}

pub fn config_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("nocta").join("updates"))
}

pub fn parse(text: &str) -> Config {
    let mut c = Config::default();
    for line in text.lines() {
        match line.trim().split_once('=') {
            Some(("check", v)) => c.check = v.trim() != "off",
            Some(("interval_hours", v)) => {
                if let Ok(h) = v.trim().parse::<u32>() {
                    c.interval_hours = h.clamp(1, 168);
                }
            }
            _ => {}
        }
    }
    c
}

pub fn load() -> Config {
    config_path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse(&t)).unwrap_or_default()
}

pub fn save(c: &Config) -> std::io::Result<()> {
    let Some(p) = config_path() else { return Ok(()) };
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(p, format!("check={}\ninterval_hours={}\n", if c.check { "on" } else { "off" }, c.interval_hours))
}

/// Ergebnis einer Prüfung
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Found {
    pub total: usize,
    pub security: usize,
}

const SVC: &str = "org.freedesktop.PackageKit";
const TX: &str = "org.freedesktop.PackageKit.Transaction";
/// PackageKit-Info „security“ (PkInfoEnum)
const INFO_SECURITY: u32 = 8;

/// Eine PackageKit-Transaktion ausführen; liefert die gemeldeten Pakete (info, id).
fn transaction(
    sys: &zbus::blocking::Connection,
    call: impl FnOnce(&zbus::blocking::Proxy) -> zbus::Result<()>,
) -> Result<Vec<(u32, String)>, String> {
    use zbus::message::Type;
    use zbus::MatchRule;
    let pk = zbus::blocking::Proxy::new(sys, SVC, "/org/freedesktop/PackageKit", SVC).map_err(|e| e.to_string())?;
    let path: zbus::zvariant::OwnedObjectPath = pk.call("CreateTransaction", &()).map_err(|e| format!("PackageKit: {e}"))?;
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(SVC)
        .and_then(|b| b.path(path.as_str()))
        .and_then(|b| b.interface(TX))
        .map_err(|e| e.to_string())?
        .build();
    let it = zbus::blocking::MessageIterator::for_match_rule(rule, sys, Some(256)).map_err(|e| e.to_string())?;
    let tx = zbus::blocking::Proxy::new(sys, SVC, path.as_str(), TX).map_err(|e| e.to_string())?;
    let _ = tx.call_method("SetHints", &(vec!["background=true", "interactive=false", &format!("locale={}", nocta_i18n::locale())]));
    call(&tx).map_err(|e| format!("PackageKit: {e}"))?;
    let mut pkgs = Vec::new();
    let mut error = None;
    for msg in it {
        let msg = msg.map_err(|e| e.to_string())?;
        let member = msg.header().member().map(|m| m.to_string()).unwrap_or_default();
        match member.as_str() {
            "Package" => {
                if let Ok((info, id, _summary)) = msg.body().deserialize::<(u32, String, String)>() {
                    pkgs.push((info, id));
                }
            }
            "ErrorCode" => {
                if let Ok((_code, details)) = msg.body().deserialize::<(u32, String)>() {
                    error = Some(details);
                }
            }
            "Finished" => {
                let (exit, _runtime) = msg.body().deserialize::<(u32, u32)>().map_err(|e| e.to_string())?;
                return if exit == 1 {
                    Ok(pkgs)
                } else {
                    Err(error.unwrap_or_else(|| tf!("PackageKit-Abbruch ({exit})", "PackageKit aborted ({exit})")))
                };
            }
            _ => {}
        }
    }
    Err(tr("PackageKit-Transaktion ohne Ende").into())
}

/// Paketlisten auffrischen und verfügbare Updates zählen.
pub fn check(refresh: bool) -> Result<Found, String> {
    let sys = zbus::blocking::Connection::system().map_err(|e| tf!("Systembus: {e}", "System bus: {e}"))?;
    if refresh {
        // Auffrischen darf scheitern (offline): dann zählt der Stand der letzten Paketlisten
        if let Err(e) = transaction(&sys, |t| t.call_method("RefreshCache", &(false,)).map(|_| ())) {
            eprintln!("nocta-update-check: Paketlisten nicht aufgefrischt: {e}");
        }
    }
    // Filter „none“ = 1 << 1
    let pkgs = transaction(&sys, |t| t.call_method("GetUpdates", &(2u64,)).map(|_| ()))?;
    Ok(Found { total: pkgs.len(), security: pkgs.iter().filter(|(i, _)| *i == INFO_SECURITY).count() })
}

/// Text der Mitteilung
pub fn message(f: &Found) -> (String, String) {
    let summary =
        if f.total == 1 { tr("1 Update verfügbar").to_string() } else { tf!("{} Updates verfügbar", "{} updates available", f.total) };
    let body = match f.security {
        0 => tr("Zum Anzeigen klicken.").to_string(),
        1 => tr("Davon 1 Sicherheitsupdate. Zum Anzeigen klicken.").to_string(),
        n => tf!("Davon {n} Sicherheitsupdates. Zum Anzeigen klicken.", "{n} of them are security updates. Click to view."),
    };
    (summary, body)
}

/// Zeigt der Verweis (`/proc/…/exe`) auf ein Programm, das ein Update inzwischen ersetzt hat?
pub fn replaced(exe: &std::path::Path) -> bool {
    std::fs::read_link(exe).is_ok_and(|t| t.to_string_lossy().ends_with(" (deleted)"))
}

/// Mitteilung, wenn Nocta aktualisiert wurde, die Sitzung aber noch die alte Fassung ist
pub fn restart_message() -> (String, String) {
    (tr("Nocta ist aktualisiert").to_string(), tr("Starte den PC neu, erst dann ist alles Neue da.").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sees_a_replaced_program() {
        let dir = std::env::temp_dir().join(format!("nocta-ersetzt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let prog = dir.join("schlaf");
        // Mit `cp`, nicht selbst schreiben: Startet ein anderer Test gerade etwas, wäre die Datei sonst „busy“
        let copy = |to: &std::path::Path| assert!(std::process::Command::new("cp").arg("/bin/sleep").arg(to).status().unwrap().success());
        copy(&prog);
        let mut child = std::process::Command::new(&prog).arg("30").spawn().unwrap();
        let exe = std::path::PathBuf::from(format!("/proc/{}/exe", child.id()));
        assert!(!replaced(&exe));
        // Wie dpkg: neue Datei daneben, dann umbenennen
        copy(&dir.join("schlaf.dpkg-new"));
        std::fs::rename(dir.join("schlaf.dpkg-new"), &prog).unwrap();
        assert!(replaced(&exe));
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_config_with_defaults_and_limits() {
        assert_eq!(parse(""), Config::default());
        assert_eq!(parse("check=off\ninterval_hours=12"), Config { check: false, interval_hours: 12 });
        assert_eq!(parse("interval_hours=0").interval_hours, 1);
        assert_eq!(parse("interval_hours=x").interval_hours, 6);
    }

    #[test]
    fn message_texts() {
        assert_eq!(message(&Found { total: 1, security: 0 }).0, "1 Update verfügbar");
        assert_eq!(message(&Found { total: 5, security: 2 }).1, "Davon 2 Sicherheitsupdates. Zum Anzeigen klicken.");
    }
}
