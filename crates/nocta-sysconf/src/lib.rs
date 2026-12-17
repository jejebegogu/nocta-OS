//! Technische Systemeinstellungen für Nocta (D-020).
//!
//! Jede Einstellung hat einen festen Schlüssel (`power.lid_switch` …), einen Typ mit erlaubten
//! Werten und ein Backend, das den echten Systemzustand liest und schreibt:
//! - systemd-logind (Deckel, Ein/Aus-Taste, Leerlauf): Drop-in `/etc/systemd/logind.conf.d/50-nocta.conf`
//! - systemd-journald (Protokollgröße): Drop-in `/etc/systemd/journald.conf.d/50-nocta.conf`
//! - sysctl (Swappiness): `/etc/sysctl.d/60-nocta.conf`
//! - Hostname, Zeitzone, Zeitabgleich (NTP): `/etc/hostname`, `/etc/localtime`, timedatectl
//!
//! Nur Werte aus der Liste werden angenommen; freie Texte (Hostname, Zeitzone) werden streng
//! geprüft. Schreiben braucht root – die Kommandozeile holt sich die Rechte über pkexec/polkit.
//! Mit `NOCTA_SYSCONF_ROOT=/pfad` arbeitet alles in einem Testverzeichnis und führt keine
//! Systembefehle aus.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy)]
pub enum Kind {
    Choice(&'static [(&'static str, &'static str)]),
    Int { min: i64, max: i64, unit: &'static str },
    Bool,
    Text,
}

#[derive(Debug, Clone, Copy)]
pub enum Backend {
    Logind(&'static str),
    Journald(&'static str),
    Sysctl(&'static str),
    Hostname,
    Timezone,
    Ntp,
}

#[derive(Debug, Clone, Copy)]
pub struct Setting {
    pub key: &'static str,
    pub group: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    pub kind: Kind,
    pub default: &'static str,
    pub backend: Backend,
}

/// Aktionen von logind (man logind.conf, HandleLidSwitch=)
const ACTIONS: &[(&str, &str)] = &[
    ("ignore", "Nichts tun"),
    ("lock", "Bildschirm sperren"),
    ("suspend", "Bereitschaft"),
    ("hibernate", "Ruhezustand"),
    ("hybrid-sleep", "Hybrider Schlaf"),
    ("suspend-then-hibernate", "Bereitschaft, später Ruhezustand"),
    ("poweroff", "Ausschalten"),
    ("reboot", "Neu starten"),
];

pub const SETTINGS: &[Setting] = &[
    Setting {
        key: "power.lid_switch",
        group: "Energie",
        label: "Deckel zuklappen (Akku)",
        help: "Was passiert, wenn der Laptopdeckel im Akkubetrieb geschlossen wird.",
        kind: Kind::Choice(ACTIONS),
        default: "suspend",
        backend: Backend::Logind("HandleLidSwitch"),
    },
    Setting {
        key: "power.lid_switch_external_power",
        group: "Energie",
        label: "Deckel zuklappen (Netzteil)",
        help: "Was passiert, wenn der Deckel bei angeschlossenem Netzteil geschlossen wird.",
        kind: Kind::Choice(ACTIONS),
        default: "suspend",
        backend: Backend::Logind("HandleLidSwitchExternalPower"),
    },
    Setting {
        key: "power.lid_switch_docked",
        group: "Energie",
        label: "Deckel zuklappen (externer Bildschirm)",
        help: "Was passiert, wenn der Deckel geschlossen wird, während ein weiterer Bildschirm oder ein Dock angeschlossen ist.",
        kind: Kind::Choice(ACTIONS),
        default: "ignore",
        backend: Backend::Logind("HandleLidSwitchDocked"),
    },
    Setting {
        key: "power.power_key",
        group: "Energie",
        label: "Ein/Aus-Taste",
        help: "Kurzer Druck auf die Ein/Aus-Taste.",
        kind: Kind::Choice(ACTIONS),
        default: "poweroff",
        backend: Backend::Logind("HandlePowerKey"),
    },
    Setting {
        key: "power.power_key_long",
        group: "Energie",
        label: "Ein/Aus-Taste lang gedrückt",
        help: "Langer Druck auf die Ein/Aus-Taste.",
        kind: Kind::Choice(ACTIONS),
        default: "ignore",
        backend: Backend::Logind("HandlePowerKeyLongPress"),
    },
    Setting {
        key: "power.suspend_key",
        group: "Energie",
        label: "Schlaftaste",
        help: "Taste für Bereitschaft auf der Tastatur.",
        kind: Kind::Choice(ACTIONS),
        default: "suspend",
        backend: Backend::Logind("HandleSuspendKey"),
    },
    Setting {
        key: "power.idle_action",
        group: "Energie",
        label: "Bei Inaktivität",
        help: "Was das System tut, wenn es so lange unbenutzt war wie unten eingestellt.",
        kind: Kind::Choice(ACTIONS),
        default: "ignore",
        backend: Backend::Logind("IdleAction"),
    },
    Setting {
        key: "power.idle_minutes",
        group: "Energie",
        label: "Inaktiv nach",
        help: "Minuten ohne Eingabe, nach denen die Aktion bei Inaktivität greift.",
        kind: Kind::Int { min: 1, max: 1440, unit: "min" },
        default: "30",
        backend: Backend::Logind("IdleActionSec"),
    },
    Setting {
        key: "session.kill_user_processes",
        group: "Sitzung",
        label: "Programme beim Abmelden beenden",
        help: "Beendet beim Abmelden alle Programme des Benutzers, auch solche im Hintergrund (z. B. tmux).",
        kind: Kind::Bool,
        default: "false",
        backend: Backend::Logind("KillUserProcesses"),
    },
    Setting {
        key: "system.hostname",
        group: "System",
        label: "Gerätename",
        help: "Name dieses Rechners im Netzwerk (Buchstaben, Ziffern, Bindestrich).",
        kind: Kind::Text,
        default: "nocta",
        backend: Backend::Hostname,
    },
    Setting {
        key: "system.timezone",
        group: "System",
        label: "Zeitzone",
        help: "Zeitzone im Format Region/Stadt, z. B. Europe/Berlin.",
        kind: Kind::Text,
        default: "Etc/UTC",
        backend: Backend::Timezone,
    },
    Setting {
        key: "system.ntp",
        group: "System",
        label: "Uhrzeit automatisch stellen",
        help: "Uhrzeit über das Netzwerk abgleichen (NTP).",
        kind: Kind::Bool,
        default: "true",
        backend: Backend::Ntp,
    },
    Setting {
        key: "memory.swappiness",
        group: "Leistung",
        label: "Auslagerungsneigung (Swappiness)",
        help: "Wie früh der Kernel Arbeitsspeicher auf die Auslagerung schreibt (0–200, Standard 60).",
        kind: Kind::Int { min: 0, max: 200, unit: "" },
        default: "60",
        backend: Backend::Sysctl("vm.swappiness"),
    },
    Setting {
        key: "logs.journal_max_mb",
        group: "Protokolle",
        label: "Maximale Größe der Systemprotokolle",
        help: "Obergrenze für das Systemjournal in MB (0 = automatisch, höchstens 10 % des Datenträgers).",
        kind: Kind::Int { min: 0, max: 65536, unit: "MB" },
        default: "0",
        backend: Backend::Journald("SystemMaxUse"),
    },
];

pub fn find(key: &str) -> Option<&'static Setting> {
    SETTINGS.iter().find(|s| s.key == key)
}

/// Wurzelverzeichnis (Test) oder `/`.
pub fn root() -> PathBuf {
    std::env::var_os("NOCTA_SYSCONF_ROOT").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}
pub fn test_mode() -> bool {
    std::env::var_os("NOCTA_SYSCONF_ROOT").is_some()
}
fn path(rel: &str) -> PathBuf {
    root().join(rel.trim_start_matches('/'))
}

// ---- Prüfung --------------------------------------------------------------------------------

/// Prüft und normalisiert einen Wert. Fehlertext ist für Menschen gedacht.
pub fn validate(s: &Setting, value: &str) -> Result<String, String> {
    match s.kind {
        Kind::Choice(c) => c.iter().find(|(v, _)| *v == value).map(|(v, _)| v.to_string()).ok_or_else(|| {
            format!("„{value}“ ist für {} nicht erlaubt (erlaubt: {})", s.key, c.iter().map(|(v, _)| *v).collect::<Vec<_>>().join(", "))
        }),
        Kind::Int { min, max, .. } => match value.parse::<i64>() {
            Ok(n) if (min..=max).contains(&n) => Ok(n.to_string()),
            _ => Err(format!("{} braucht eine ganze Zahl von {min} bis {max}", s.key)),
        },
        Kind::Bool => match value {
            "true" | "on" | "yes" | "1" => Ok("true".into()),
            "false" | "off" | "no" | "0" => Ok("false".into()),
            _ => Err(format!("{} braucht true oder false", s.key)),
        },
        Kind::Text => match s.backend {
            Backend::Hostname => {
                let ok = !value.is_empty()
                    && value.len() <= 63
                    && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    && !value.starts_with('-')
                    && !value.ends_with('-');
                if ok {
                    Ok(value.to_string())
                } else {
                    Err("Gerätename: 1–63 Zeichen, nur Buchstaben, Ziffern und Bindestrich (nicht am Rand)".into())
                }
            }
            Backend::Timezone => {
                let safe = !value.is_empty()
                    && !value.contains("..")
                    && !value.starts_with('/')
                    && value.bytes().all(|b| b.is_ascii_alphanumeric() || b"/_-+".contains(&b));
                if safe && Path::new("/usr/share/zoneinfo").join(value).is_file() {
                    Ok(value.to_string())
                } else {
                    Err(format!("Unbekannte Zeitzone „{value}“"))
                }
            }
            _ => Err("interner Fehler: Textwert ohne Prüfung".into()),
        },
    }
}

// ---- systemd-Konfiguration ------------------------------------------------------------------

/// Liest Schlüssel einer systemd-Konfiguration samt Drop-ins (spätere überschreiben frühere).
fn read_systemd_conf(main: &str, dropin_dir: &str, section: &str) -> BTreeMap<String, String> {
    let mut files = vec![path(main)];
    let mut dropins: Vec<PathBuf> = Vec::new();
    for d in [format!("/usr/lib/{dropin_dir}"), format!("/etc/{dropin_dir}")] {
        if let Ok(rd) = std::fs::read_dir(path(&d)) {
            dropins.extend(rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "conf")));
        }
    }
    // Reihenfolge nach Dateiname über alle Verzeichnisse (wie systemd); /etc gewinnt bei Gleichnamigen
    dropins.sort_by(|a, b| a.file_name().cmp(&b.file_name()).then(a.cmp(b)));
    files.extend(dropins);
    let mut out = BTreeMap::new();
    for f in files {
        let Ok(text) = std::fs::read_to_string(&f) else { continue };
        let mut in_section = false;
        for line in text.lines() {
            let l = line.trim();
            if l.starts_with('[') {
                in_section = l == format!("[{section}]");
            } else if in_section && !l.starts_with('#') && !l.starts_with(';') {
                if let Some((k, v)) = l.split_once('=') {
                    out.insert(k.trim().to_string(), v.trim().to_string());
                }
            }
        }
    }
    out
}

/// Setzt `key=value` in unserer verwalteten Drop-in-Datei (andere Schlüssel bleiben erhalten).
fn write_dropin(file: &str, section: &str, key: &str, value: &str) -> Result<(), String> {
    let p = path(file);
    let mut keys: BTreeMap<String, String> = BTreeMap::new();
    if let Ok(text) = std::fs::read_to_string(&p) {
        for l in text.lines().map(str::trim) {
            if let Some((k, v)) = l.split_once('=') {
                if !l.starts_with('#') {
                    keys.insert(k.trim().into(), v.trim().into());
                }
            }
        }
    }
    keys.insert(key.into(), value.into());
    let mut text = format!("# Verwaltet von Nocta-Einstellungen (nocta-sysconf). Änderungen hier werden überschrieben.\n[{section}]\n");
    for (k, v) in keys {
        text.push_str(&format!("{k}={v}\n"));
    }
    write_atomic(&p, &text)
}

fn write_atomic(p: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let tmp = p.with_extension("nocta-tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, p).map_err(|e| format!("{}: {e}", p.display()))
}

fn run(cmd: &str, args: &[&str]) -> Result<(), String> {
    if test_mode() {
        return Ok(());
    }
    match Command::new(cmd).args(args).status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("{cmd} {} fehlgeschlagen ({s})", args.join(" "))),
        Err(e) => Err(format!("{cmd} nicht ausführbar: {e}")),
    }
}

fn output(cmd: &str, args: &[&str]) -> Option<String> {
    let o = Command::new(cmd).args(args).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// logind-Dauer („30min“, „1h“, „90s“, Zahl = Sekunden) in Minuten
fn duration_minutes(v: &str) -> Option<i64> {
    let v = v.trim();
    let split = v.find(|c: char| !c.is_ascii_digit()).unwrap_or(v.len());
    let (n, unit) = v.split_at(split);
    let n: i64 = n.parse().ok()?;
    Some(match unit.trim() {
        "" | "s" | "sec" => n / 60,
        "min" | "m" => n,
        "h" | "hr" => n * 60,
        _ => return None,
    })
}

fn yes_no(v: &str) -> Option<&'static str> {
    match v.to_ascii_lowercase().as_str() {
        "yes" | "true" | "on" | "1" => Some("true"),
        "no" | "false" | "off" | "0" => Some("false"),
        _ => None,
    }
}

// ---- Lesen / Schreiben ----------------------------------------------------------------------

/// Aktueller Wert (bzw. Standardwert, wenn nichts konfiguriert ist).
pub fn get(s: &Setting) -> String {
    let v: Option<String> = match s.backend {
        Backend::Logind(k) => {
            let conf = read_systemd_conf("/etc/systemd/logind.conf", "systemd/logind.conf.d", "Login");
            conf.get(k).and_then(|v| match s.kind {
                Kind::Int { .. } => duration_minutes(v).map(|m| m.to_string()),
                Kind::Bool => yes_no(v).map(String::from),
                _ => Some(v.clone()),
            })
        }
        Backend::Journald(k) => {
            let conf = read_systemd_conf("/etc/systemd/journald.conf", "systemd/journald.conf.d", "Journal");
            conf.get(k).and_then(|v| v.strip_suffix('M').and_then(|n| n.parse::<i64>().ok())).map(|n| n.to_string())
        }
        Backend::Sysctl(name) => {
            // Konfiguriert (unsere Datei) oder sonst der laufende Kernelwert
            let ours = std::fs::read_to_string(path("/etc/sysctl.d/60-nocta.conf")).ok().and_then(|t| {
                t.lines().filter_map(|l| l.split_once('=')).find(|(k, _)| k.trim() == name).map(|(_, v)| v.trim().to_string())
            });
            ours.or_else(|| {
                if test_mode() {
                    None
                } else {
                    std::fs::read_to_string(format!("/proc/sys/{}", name.replace('.', "/"))).ok().map(|v| v.trim().to_string())
                }
            })
        }
        Backend::Hostname => std::fs::read_to_string(path("/etc/hostname")).ok().map(|v| v.trim().to_string()),
        Backend::Timezone => std::fs::read_link(path("/etc/localtime"))
            .ok()
            .and_then(|l| l.to_string_lossy().split("zoneinfo/").nth(1).map(String::from))
            .or_else(|| std::fs::read_to_string(path("/etc/timezone")).ok().map(|v| v.trim().to_string())),
        Backend::Ntp => {
            if test_mode() {
                std::fs::read_to_string(path("/etc/nocta-test-ntp")).ok().map(|v| v.trim().to_string())
            } else {
                output("timedatectl", &["show", "-p", "NTP", "--value"]).and_then(|v| yes_no(&v).map(String::from))
            }
        }
    };
    v.filter(|v| !v.is_empty()).unwrap_or_else(|| s.default.to_string())
}

/// Schreibt einen bereits geprüften Wert und wendet ihn an (braucht root).
pub fn apply(s: &Setting, value: &str) -> Result<(), String> {
    let value = validate(s, value)?;
    match s.backend {
        Backend::Logind(k) => {
            let v = match s.kind {
                Kind::Int { .. } => format!("{value}min"),
                Kind::Bool => if value == "true" { "yes" } else { "no" }.to_string(),
                _ => value.clone(),
            };
            write_dropin("/etc/systemd/logind.conf.d/50-nocta.conf", "Login", k, &v)?;
            // logind liest die Konfiguration bei reload neu (systemd ≥ 256), sonst per SIGHUP
            run("systemctl", &["reload", "systemd-logind"]).or_else(|_| run("systemctl", &["kill", "-s", "HUP", "systemd-logind"]))
        }
        Backend::Journald(k) => {
            let path_rel = "/etc/systemd/journald.conf.d/50-nocta.conf";
            if value == "0" {
                // automatisch = Schlüssel entfernen
                remove_key(path_rel, "Journal", k)?;
            } else {
                write_dropin(path_rel, "Journal", k, &format!("{value}M"))?;
            }
            run("systemctl", &["restart", "systemd-journald"])
        }
        Backend::Sysctl(name) => {
            let p = path("/etc/sysctl.d/60-nocta.conf");
            let mut lines: Vec<String> = std::fs::read_to_string(&p)
                .unwrap_or_default()
                .lines()
                .filter(|l| !l.starts_with('#') && l.split_once('=').is_none_or(|(k, _)| k.trim() != name))
                .map(String::from)
                .collect();
            lines.push(format!("{name} = {value}"));
            let text = format!("# Verwaltet von Nocta-Einstellungen (nocta-sysconf).\n{}\n", lines.join("\n"));
            write_atomic(&p, &text)?;
            if !test_mode() {
                std::fs::write(format!("/proc/sys/{}", name.replace('.', "/")), &value).map_err(|e| format!("{name}: {e}"))?;
            }
            Ok(())
        }
        Backend::Hostname => {
            if test_mode() {
                write_atomic(&path("/etc/hostname"), &format!("{value}\n"))
            } else {
                run("hostnamectl", &["set-hostname", &value]).or_else(|_| {
                    write_atomic(Path::new("/etc/hostname"), &format!("{value}\n"))?;
                    run("hostname", &[&value])
                })
            }
        }
        Backend::Timezone => {
            if test_mode() {
                let l = path("/etc/localtime");
                let _ = std::fs::remove_file(&l);
                std::fs::create_dir_all(l.parent().unwrap()).map_err(|e| e.to_string())?;
                std::os::unix::fs::symlink(format!("/usr/share/zoneinfo/{value}"), &l).map_err(|e| e.to_string())
            } else {
                run("timedatectl", &["set-timezone", &value])
            }
        }
        Backend::Ntp => {
            if test_mode() {
                write_atomic(&path("/etc/nocta-test-ntp"), &value)
            } else {
                run("timedatectl", &["set-ntp", &value])
            }
        }
    }
}

fn remove_key(file: &str, section: &str, key: &str) -> Result<(), String> {
    let p = path(file);
    let Ok(text) = std::fs::read_to_string(&p) else { return Ok(()) };
    let kept: Vec<&str> = text
        .lines()
        .filter(|l| !l.split_once('=').is_some_and(|(k, _)| k.trim() == key) && !l.starts_with('[') && !l.starts_with('#'))
        .collect();
    let mut out = format!("# Verwaltet von Nocta-Einstellungen (nocta-sysconf). Änderungen hier werden überschrieben.\n[{section}]\n");
    for l in kept {
        out.push_str(l);
        out.push('\n');
    }
    write_atomic(&p, &out)
}

/// Alle Einstellungen als JSON (für die Einstellungen-App).
pub fn describe_all() -> serde_json::Value {
    let items: Vec<serde_json::Value> = SETTINGS
        .iter()
        .map(|s| {
            let mut o = serde_json::json!({
                "key": s.key, "group": s.group, "label": s.label, "help": s.help,
                "value": get(s), "default": s.default,
            });
            match s.kind {
                Kind::Choice(c) => {
                    o["type"] = "choice".into();
                    o["choices"] = c.iter().map(|(v, l)| serde_json::json!({"value": v, "label": l})).collect();
                }
                Kind::Int { min, max, unit } => {
                    o["type"] = "int".into();
                    o["min"] = min.into();
                    o["max"] = max.into();
                    o["unit"] = unit.into();
                }
                Kind::Bool => o["type"] = "bool".into(),
                Kind::Text => o["type"] = "text".into(),
            }
            o
        })
        .collect();
    serde_json::json!({ "settings": items })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    static ENV: Mutex<()> = Mutex::new(());

    fn with_root<R>(f: impl FnOnce(&Path) -> R) -> R {
        let _g = ENV.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("nocta-sysconf-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: Tests serialisieren den Zugriff auf die Umgebung über ENV.
        unsafe { std::env::set_var("NOCTA_SYSCONF_ROOT", &dir) };
        let r = f(&dir);
        unsafe { std::env::remove_var("NOCTA_SYSCONF_ROOT") };
        let _ = std::fs::remove_dir_all(&dir);
        r
    }

    #[test]
    fn lid_switch_roundtrip_and_dropin_precedence() {
        with_root(|root| {
            let s = find("power.lid_switch").unwrap();
            assert_eq!(get(s), "suspend");
            // Hauptdatei setzt einen Wert, unser Drop-in überschreibt ihn
            std::fs::create_dir_all(root.join("etc/systemd")).unwrap();
            std::fs::write(root.join("etc/systemd/logind.conf"), "[Login]\nHandleLidSwitch=poweroff\n").unwrap();
            assert_eq!(get(s), "poweroff");
            apply(s, "lock").unwrap();
            assert_eq!(get(s), "lock");
            apply(find("power.idle_minutes").unwrap(), "15").unwrap();
            let text = std::fs::read_to_string(root.join("etc/systemd/logind.conf.d/50-nocta.conf")).unwrap();
            assert!(text.contains("[Login]\n"));
            assert!(text.contains("HandleLidSwitch=lock\n"));
            assert!(text.contains("IdleActionSec=15min\n"));
            assert_eq!(get(find("power.idle_minutes").unwrap()), "15");
            // Ein später sortiertes Drop-in gewinnt (wie bei systemd)
            std::fs::write(root.join("etc/systemd/logind.conf.d/90-admin.conf"), "[Login]\nHandleLidSwitch=ignore\n").unwrap();
            assert_eq!(get(s), "ignore");
        });
    }

    #[test]
    fn rejects_invalid_values() {
        with_root(|_| {
            assert!(apply(find("power.lid_switch").unwrap(), "explode").is_err());
            assert!(apply(find("power.idle_minutes").unwrap(), "0").is_err());
            assert!(apply(find("memory.swappiness").unwrap(), "300").is_err());
            assert!(apply(find("system.hostname").unwrap(), "-böse name").is_err());
            assert!(apply(find("system.timezone").unwrap(), "../../etc/shadow").is_err());
            assert!(validate(find("session.kill_user_processes").unwrap(), "vielleicht").is_err());
        });
    }

    #[test]
    fn other_backends_roundtrip() {
        with_root(|root| {
            apply(find("memory.swappiness").unwrap(), "10").unwrap();
            assert_eq!(get(find("memory.swappiness").unwrap()), "10");
            apply(find("memory.swappiness").unwrap(), "20").unwrap();
            let t = std::fs::read_to_string(root.join("etc/sysctl.d/60-nocta.conf")).unwrap();
            assert_eq!(t.matches("vm.swappiness").count(), 1, "{t}");
            apply(find("logs.journal_max_mb").unwrap(), "200").unwrap();
            assert_eq!(get(find("logs.journal_max_mb").unwrap()), "200");
            apply(find("logs.journal_max_mb").unwrap(), "0").unwrap();
            assert_eq!(get(find("logs.journal_max_mb").unwrap()), "0");
            apply(find("system.hostname").unwrap(), "mein-laptop").unwrap();
            assert_eq!(get(find("system.hostname").unwrap()), "mein-laptop");
            apply(find("session.kill_user_processes").unwrap(), "on").unwrap();
            assert_eq!(get(find("session.kill_user_processes").unwrap()), "true");
            if Path::new("/usr/share/zoneinfo/Europe/Berlin").exists() {
                apply(find("system.timezone").unwrap(), "Europe/Berlin").unwrap();
                assert_eq!(get(find("system.timezone").unwrap()), "Europe/Berlin");
            }
            let all = describe_all();
            assert_eq!(all["settings"].as_array().unwrap().len(), SETTINGS.len());
        });
    }

    #[test]
    fn durations() {
        assert_eq!(duration_minutes("30min"), Some(30));
        assert_eq!(duration_minutes("2h"), Some(120));
        assert_eq!(duration_minutes("600"), Some(10));
        assert_eq!(duration_minutes("abc"), None);
    }
}
