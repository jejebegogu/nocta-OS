//! Technische Systemeinstellungen für Nocta (D-020).
//!
//! Jede Einstellung hat einen festen Schlüssel (`power.lid_switch` …), einen Typ mit erlaubten
//! Werten und ein Backend, das den echten Systemzustand liest und schreibt:
//! - systemd-logind (Deckel, Ein/Aus-Taste, Leerlauf): Drop-in `/etc/systemd/logind.conf.d/50-nocta.conf`
//! - systemd-journald (Protokollgröße): Drop-in `/etc/systemd/journald.conf.d/50-nocta.conf`
//! - sysctl (Swappiness): `/etc/sysctl.d/60-nocta.conf`
//! - Hostname, Zeitzone, Zeitabgleich (NTP): `/etc/hostname`, `/etc/localtime`, timedatectl
//! - Tastaturbelegung: `/etc/default/keyboard` (liest der Compositor, auch im laufenden Betrieb)
//! - Sprache: `/etc/default/locale` (fehlende Locales werden mit locale-gen erzeugt)
//! - Automatische Anmeldung: `[initial_session]` in `/etc/greetd/config.toml`
//! - Firewall (nftables mit Nocta-Regeln) und Bluetooth (bluez): systemd-Dienste
//! - Snapshots (D-024): APT-Snapshots an/aus (`/etc/default/snapper`), Anzahl (`/etc/snapper/configs/root`)
//! - Startmenü (D-110): EFI-Variable `NoctaBootConfig`, siehe boot.rs
//!
//! Nur Werte aus der Liste werden angenommen; freie Texte (Hostname, Zeitzone) werden streng
//! geprüft. Schreiben braucht root – die Kommandozeile holt sich die Rechte über pkexec/polkit.
//! Mit `NOCTA_SYSCONF_ROOT=/pfad` arbeitet alles in einem Testverzeichnis und führt keine
//! Systembefehle aus.

pub mod boot;
pub mod snapshot;

use nocta_i18n::{tf, tr};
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
    Keyboard,
    Locale,
    Autologin,
    /// systemd-Dienst an/aus (enable --now / disable --now)
    Service(&'static str),
    /// Variable in einer Shell-Variablendatei (Datei, Name; bei Bool: Wert für „an“, für „aus“)
    ShellVar(&'static str, &'static str, Option<(&'static str, &'static str)>),
    /// Automatische Updates: APT::Periodic in /etc/apt/apt.conf.d/20auto-upgrades (unattended-upgrades)
    AptPeriodic,
    /// Einstellung des Startmenüs (EFI-Variablen, boot.rs)
    Boot(boot::Field),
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

/// Tastaturbelegungen (XKB-Layoutnamen)
const LAYOUTS: &[(&str, &str)] = &[
    ("de", "Deutsch"),
    ("ch", "Deutsch (Schweiz)"),
    ("us", "Englisch (USA)"),
    ("gb", "Englisch (Großbritannien)"),
    ("fr", "Französisch"),
    ("es", "Spanisch"),
    ("it", "Italienisch"),
    ("nl", "Niederländisch"),
    ("pl", "Polnisch"),
    ("se", "Schwedisch"),
    ("dk", "Dänisch"),
    ("no", "Norwegisch"),
    ("fi", "Finnisch"),
    ("tr", "Türkisch"),
    ("ru", "Russisch"),
];

/// Sprachen (Locales mit UTF-8)
const LANGUAGES: &[(&str, &str)] = &[
    ("de_DE.UTF-8", "Deutsch (Deutschland)"),
    ("de_AT.UTF-8", "Deutsch (Österreich)"),
    ("de_CH.UTF-8", "Deutsch (Schweiz)"),
    ("en_US.UTF-8", "Englisch (USA)"),
    ("en_GB.UTF-8", "Englisch (Großbritannien)"),
    ("fr_FR.UTF-8", "Französisch"),
    ("es_ES.UTF-8", "Spanisch"),
    ("it_IT.UTF-8", "Italienisch"),
    ("nl_NL.UTF-8", "Niederländisch"),
    ("pl_PL.UTF-8", "Polnisch"),
    ("tr_TR.UTF-8", "Türkisch"),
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
        key: "input.keyboard_layout",
        group: "Eingabe",
        label: "Tastaturbelegung",
        help: "Belegung der Tastatur für Anmeldung und Sitzung. Gilt sofort.",
        kind: Kind::Choice(LAYOUTS),
        default: "us",
        backend: Backend::Keyboard,
    },
    Setting {
        key: "system.language",
        group: "System",
        label: "Sprache und Formate",
        help: "Sprache von Programmen sowie Datums- und Zahlenformate. Gilt ab der nächsten Anmeldung.",
        kind: Kind::Choice(LANGUAGES),
        default: "en_US.UTF-8",
        backend: Backend::Locale,
    },
    Setting {
        key: "session.autologin",
        group: "Sitzung",
        label: "Automatisch anmelden",
        help: "Meldet beim Systemstart den Benutzer, der diese Einstellung einschaltet, ohne Passwort an. Unsicher bei Geräten, die andere benutzen können.",
        kind: Kind::Bool,
        default: "false",
        backend: Backend::Autologin,
    },
    Setting {
        key: "network.firewall",
        group: "Netzwerk",
        label: "Firewall",
        help: "Blockiert eingehende Verbindungen, die dieses Gerät nicht selbst angefragt hat (nftables).",
        kind: Kind::Bool,
        default: "false",
        backend: Backend::Service("nftables"),
    },
    Setting {
        key: "hardware.bluetooth",
        group: "Geräte",
        label: "Bluetooth",
        help: "Bluetooth-Dienst ein- oder ausschalten.",
        kind: Kind::Bool,
        default: "false",
        backend: Backend::Service("bluetooth"),
    },
    Setting {
        key: "snapshots.apt",
        group: "Wiederherstellung",
        label: "Snapshots bei Softwareänderungen",
        help: "Legt vor und nach jeder Installation, Entfernung oder Aktualisierung von Paketen automatisch einen System-Snapshot an (snapper).",
        kind: Kind::Bool,
        default: "true",
        backend: Backend::ShellVar("/etc/default/snapper", "DISABLE_APT_SNAPSHOT", Some(("no", "yes"))),
    },
    Setting {
        key: "snapshots.limit",
        group: "Wiederherstellung",
        label: "Anzahl aufbewahrter Snapshots",
        help: "So viele nummerierte Snapshots behält das System; ältere werden automatisch gelöscht.",
        kind: Kind::Int { min: 2, max: 50, unit: "" },
        default: "10",
        backend: Backend::ShellVar("/etc/snapper/configs/root", "NUMBER_LIMIT", None),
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
    Setting {
        key: "updates.automatic",
        group: "Updates",
        label: "Sicherheitsupdates automatisch installieren",
        help: "Lädt täglich die Paketlisten und installiert Sicherheitsupdates von Debian im Hintergrund (unattended-upgrades).",
        kind: Kind::Bool,
        default: "true",
        backend: Backend::AptPeriodic,
    },
    Setting {
        key: "network.ssh",
        group: "Netzwerk",
        label: "Fernanmeldung (SSH)",
        help: "Erlaubt die Anmeldung über das Netzwerk mit ssh. Bei eingeschalteter Firewall ist der Zugang trotzdem gesperrt.",
        kind: Kind::Bool,
        default: "false",
        backend: Backend::Service("ssh"),
    },
    Setting {
        key: "memory.zram",
        group: "Leistung",
        label: "Komprimierter Arbeitsspeicher (zram)",
        help: "Lagert zuerst in komprimierten Arbeitsspeicher statt auf den Datenträger aus; hilft bei wenig RAM.",
        kind: Kind::Bool,
        default: "true",
        backend: Backend::Service("zramswap"),
    },
    Setting {
        key: "memory.zram_percent",
        group: "Leistung",
        label: "Größe des komprimierten Speichers",
        help: "Anteil des Arbeitsspeichers, den zram höchstens belegt (in Prozent).",
        kind: Kind::Int { min: 5, max: 100, unit: "%" },
        default: "50",
        backend: Backend::ShellVar("/etc/default/zramswap", "PERCENT", None),
    },
    Setting {
        key: "boot.mode",
        group: "Boot-Manager",
        label: "Beim Einschalten",
        help: "Beim Überspringen zeigt eine Taste direkt nach dem Einschalten das Menü trotzdem.",
        kind: Kind::Choice(&[
            ("timer", "Countdown, dann Start"),
            ("wait", "Kein Timer, ich wähle selbst"),
            ("direct", "Menü überspringen"),
        ]),
        default: "timer",
        backend: Backend::Boot(boot::Field::Mode),
    },
    Setting {
        key: "boot.timeout",
        group: "Boot-Manager",
        label: "Länge des Countdowns",
        help: "Jede Taste hält den Countdown an.",
        kind: Kind::Int { min: 1, max: 120, unit: "s" },
        default: "5",
        backend: Backend::Boot(boot::Field::Timeout),
    },
    Setting {
        key: "boot.default",
        group: "Boot-Manager",
        label: "Standard-System",
        help: "Startet nach dem Countdown und ist im Menü vorausgewählt.",
        kind: Kind::Text,
        default: "nocta.conf",
        backend: Backend::Boot(boot::Field::Default),
    },
    Setting {
        key: "boot.next",
        group: "Boot-Manager",
        label: "Nur beim nächsten Start",
        help: "Startet einmalig dieses System ohne Menü, danach gilt wieder alles wie eingestellt.",
        kind: Kind::Text,
        default: "none",
        backend: Backend::Boot(boot::Field::Next),
    },
    Setting {
        key: "boot.animations",
        group: "Boot-Manager",
        label: "Animationen im Menü",
        help: "Aus: alles steht sofort da.",
        kind: Kind::Bool,
        default: "true",
        backend: Backend::Boot(boot::Field::Animations),
    },
    Setting {
        key: "boot.graphical",
        group: "Boot-Manager",
        label: "Grafischer Boot-Manager",
        help: "Aus: das schlichte Textmenü übernimmt.",
        kind: Kind::Bool,
        default: "true",
        backend: Backend::Boot(boot::Field::Graphical),
    },
    Setting {
        key: "boot.hidden",
        group: "Boot-Manager",
        label: "Ausgeblendete Systeme",
        help: "Kennungen mit Komma getrennt. Nocta und Windows bleiben immer im Menü.",
        kind: Kind::Text,
        default: "",
        backend: Backend::Boot(boot::Field::Hidden),
    },
];

const AUTO_UPGRADES: &str = "/etc/apt/apt.conf.d/20auto-upgrades";

/// `APT::Periodic::Unattended-Upgrade "1";` → true
fn apt_periodic(text: &str) -> Option<bool> {
    text.lines()
        .filter_map(|l| l.trim().strip_prefix("APT::Periodic::Unattended-Upgrade"))
        .next_back()
        .map(|v| v.trim().trim_end_matches(';').trim().trim_matches('"') == "1")
}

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
            tf!(
                "„{value}“ ist für {} nicht erlaubt (erlaubt: {})",
                "“{value}” is not allowed for {} (allowed: {})",
                s.key,
                c.iter().map(|(v, _)| *v).collect::<Vec<_>>().join(", ")
            )
        }),
        Kind::Int { min, max, .. } => match value.parse::<i64>() {
            Ok(n) if (min..=max).contains(&n) => Ok(n.to_string()),
            _ => Err(tf!("{} braucht eine ganze Zahl von {min} bis {max}", "{} needs a whole number from {min} to {max}", s.key)),
        },
        Kind::Bool => match value {
            "true" | "on" | "yes" | "1" => Ok("true".into()),
            "false" | "off" | "no" | "0" => Ok("false".into()),
            _ => Err(tf!("{} braucht true oder false", "{} needs true or false", s.key)),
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
                    Err(tr("Gerätename: 1–63 Zeichen, nur Buchstaben, Ziffern und Bindestrich (nicht am Rand)").into())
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
                    Err(tf!("Unbekannte Zeitzone „{value}“", "Unknown time zone “{value}”"))
                }
            }
            Backend::Boot(f) => boot::validate(f, value),
            _ => Err(tr("interner Fehler: Textwert ohne Prüfung").into()),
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
        Ok(s) => Err(tf!("{cmd} {} fehlgeschlagen ({s})", "{cmd} {} failed ({s})", args.join(" "))),
        Err(e) => Err(tf!("{cmd} nicht ausführbar: {e}", "{cmd} could not be run: {e}")),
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
        Backend::Keyboard => shell_var(&path("/etc/default/keyboard"), "XKBLAYOUT").map(|l| l.split(',').next().unwrap_or("").to_string()),
        Backend::Locale => shell_var(&path("/etc/default/locale"), "LANG").map(|l| l.replace(".utf8", ".UTF-8")),
        Backend::Autologin => Some(autologin_user().is_some().to_string()),
        Backend::ShellVar(file, name, map) => shell_var(&path(file), name).map(|v| match map {
            Some((on, _)) => (v == on).to_string(),
            None => v,
        }),
        Backend::AptPeriodic => std::fs::read_to_string(path(AUTO_UPGRADES)).ok().and_then(|t| apt_periodic(&t)).map(|b| b.to_string()),
        Backend::Boot(f) => Some(boot::get(f)),
        Backend::Service(unit) => {
            if test_mode() {
                Some(path(&format!("/etc/nocta-test-service-{unit}")).exists().to_string())
            } else {
                // „enabled“ = beim Start aktiv; Ausgabe auch bei Exitcode ≠ 0 (disabled) auswerten
                let o = Command::new("systemctl").args(["is-enabled", unit]).output().ok();
                o.map(|o| (String::from_utf8_lossy(&o.stdout).trim() == "enabled").to_string())
            }
        }
    };
    v.filter(|v| !v.is_empty()).unwrap_or_else(|| s.default.to_string())
}

/// `NAME="wert"` aus einer Shell-Variablendatei (/etc/default/*)
fn shell_var(p: &Path, name: &str) -> Option<String> {
    let text = std::fs::read_to_string(p).ok()?;
    text.lines()
        .filter_map(|l| l.trim().strip_prefix(name)?.strip_prefix('='))
        .next_back()
        .map(|v| v.trim().trim_matches('"').trim_matches('\'').to_string())
}

/// zramswap mit neuer Größe neu starten. `systemctl restart` reicht nicht: Ist das alte
/// zram-Gerät beim Start noch nicht zurückgesetzt, scheitert das Schreiben von `disksize` still
/// und die alte Größe bleibt (im VM-Test beobachtet). Daher: anhalten, Geräte ohne Auslagerung
/// zurücksetzen und erst dann starten.
fn restart_zram() -> Result<(), String> {
    run("systemctl", &["stop", "zramswap"])?;
    for _ in 0..50 {
        let busy = std::fs::read_to_string("/proc/swaps").unwrap_or_default().contains("/dev/zram");
        if !busy {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    if let Ok(rd) = std::fs::read_dir("/sys/block") {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.starts_with("zram") {
                continue;
            }
            let size = std::fs::read_to_string(e.path().join("disksize")).unwrap_or_default();
            if size.trim() != "0" {
                // Fehler hier sind nicht fatal: zramswap legt notfalls ein neues Gerät an
                let _ = std::fs::write(e.path().join("reset"), "1");
            }
        }
    }
    run("systemctl", &["start", "zramswap"])
}

/// Setzt `NAME="wert"`; andere Zeilen bleiben erhalten
fn set_shell_var(p: &Path, name: &str, value: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(p).unwrap_or_default();
    let mut lines: Vec<String> = text.lines().filter(|l| !l.trim().starts_with(&format!("{name}="))).map(String::from).collect();
    lines.push(format!("{name}=\"{value}\""));
    write_atomic(p, &(lines.join("\n") + "\n"))
}

const GREETD: &str = "/etc/greetd/config.toml";

/// Benutzer der automatischen Anmeldung aus `[initial_session]`
fn autologin_user() -> Option<String> {
    let text = std::fs::read_to_string(path(GREETD)).ok()?;
    let mut inside = false;
    for l in text.lines().map(str::trim) {
        if l.starts_with('[') {
            inside = l == "[initial_session]";
        } else if inside {
            if let Some(v) = l.strip_prefix("user").map(str::trim).and_then(|v| v.strip_prefix('=')) {
                return Some(v.trim().trim_matches('"').to_string());
            }
        }
    }
    None
}

/// Wer hat die Änderung ausgelöst? pkexec setzt PKEXEC_UID, sudo SUDO_USER.
fn invoking_user() -> Option<String> {
    if let Ok(u) = std::env::var("NOCTA_SYSCONF_USER") {
        return Some(u);
    }
    if let Ok(uid) = std::env::var("PKEXEC_UID") {
        let passwd = std::fs::read_to_string(path("/etc/passwd")).ok()?;
        return passwd.lines().map(|l| l.split(':').collect::<Vec<_>>()).find(|f| f.len() > 2 && f[2] == uid).map(|f| f[0].to_string());
    }
    std::env::var("SUDO_USER").ok()
}

/// greetd-Konfiguration ohne `[initial_session]`, optional mit neuem Abschnitt
fn write_autologin(user: Option<&str>) -> Result<(), String> {
    let p = path(GREETD);
    let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let mut out = String::new();
    let mut skip = false;
    for l in text.lines() {
        let t = l.trim();
        if t.starts_with('[') {
            skip = t == "[initial_session]";
        }
        if !skip && !t.starts_with("# Automatische Anmeldung (Nocta") {
            out.push_str(l);
            out.push('\n');
        }
    }
    let mut out = out.trim_end().to_string() + "\n";
    if let Some(u) = user {
        if !u.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') || u.is_empty() {
            return Err(tf!("ungültiger Benutzername „{u}“", "invalid username “{u}”"));
        }
        out.push_str(&format!("\n# Automatische Anmeldung (Nocta-Einstellungen, nocta-sysconf)\n[initial_session]\ncommand = \"nocta-session\"\nuser = \"{u}\"\n"));
    }
    write_atomic(&p, &out)
}

/// Nocta-Firewall: eingehend nur Antworten, Loopback, ICMP/ICMPv6 und DHCPv6-Antworten
const NFT_RULES: &str = "#!/usr/sbin/nft -f
# Verwaltet von Nocta-Einstellungen (nocta-sysconf): Firewall
flush ruleset

table inet nocta {
    chain input {
        type filter hook input priority filter; policy drop;
        ct state established,related accept
        ct state invalid drop
        iif lo accept
        meta l4proto { icmp, ipv6-icmp } accept
        udp dport 546 ip6 saddr fe80::/10 accept
    }
    chain forward {
        type filter hook forward priority filter; policy drop;
    }
    chain output {
        type filter hook output priority filter; policy accept;
    }
}
";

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
        Backend::ShellVar(file, name, map) => {
            if s.key.starts_with("snapshots.") && !path("/etc/snapper/configs/root").exists() {
                return Err(tr("System-Snapshots sind nicht eingerichtet (kein Btrfs-Root mit snapper)").into());
            }
            let v = match map {
                Some((on, off)) => {
                    if value == "true" {
                        on
                    } else {
                        off
                    }
                }
                None => value.as_str(),
            };
            set_shell_var(&path(file), name, v)?;
            // zramswap übernimmt die Größe erst beim Neustart des Dienstes
            if file == "/etc/default/zramswap" && !test_mode() && run("systemctl", &["is-active", "--quiet", "zramswap"]).is_ok() {
                restart_zram()?;
            }
            Ok(())
        }
        Backend::Boot(f) => boot::set(f, &value),
        Backend::AptPeriodic => {
            if !path("/usr/bin/unattended-upgrade").exists() {
                return Err(tr("unattended-upgrades ist nicht installiert").into());
            }
            let n = if value == "true" { "1" } else { "0" };
            write_atomic(
                &path(AUTO_UPGRADES),
                &format!("// Verwaltet von Nocta-Einstellungen (nocta-sysconf)\nAPT::Periodic::Update-Package-Lists \"{n}\";\nAPT::Periodic::Unattended-Upgrade \"{n}\";\n"),
            )
        }
        Backend::Keyboard => {
            // Der Compositor beobachtet die Datei und lädt die Belegung neu
            set_shell_var(&path("/etc/default/keyboard"), "XKBLAYOUT", &value)?;
            set_shell_var(&path("/etc/default/keyboard"), "XKBVARIANT", "")
        }
        Backend::Locale => {
            ensure_locale(&value)?;
            set_shell_var(&path("/etc/default/locale"), "LANG", &value)?;
            // Ohne UEFI oder bei vollem EFI-Speicher zählt trotzdem die Sprache des Systems
            if let Err(e) = boot::sync_language() {
                eprintln!("nocta-sysconf: Sprache des Boot-Managers: {e}");
            }
            Ok(())
        }
        Backend::Autologin => {
            if value == "true" {
                let u = invoking_user().ok_or(tr("Benutzer für die automatische Anmeldung unbekannt (weder pkexec noch sudo)"))?;
                write_autologin(Some(&u))
            } else {
                write_autologin(None)
            }
        }
        Backend::Service(unit) => {
            if unit == "nftables" && value == "true" {
                write_atomic(&path("/etc/nftables.conf"), NFT_RULES)?;
            }
            if test_mode() {
                let marker = path(&format!("/etc/nocta-test-service-{unit}"));
                return if value == "true" { write_atomic(&marker, "") } else { std::fs::remove_file(&marker).or(Ok(())) };
            }
            if value == "true" {
                run("systemctl", &["enable", "--now", unit])?;
                // Regeln sofort laden, auch wenn der Dienst schon lief
                if unit == "nftables" {
                    run("systemctl", &["restart", unit])?;
                }
                Ok(())
            } else {
                // nftables.service leert beim Stoppen den Regelsatz
                run("systemctl", &["disable", "--now", unit])
            }
        }
    }
}

/// Locale erzeugen, falls sie noch fehlt (Debian: /etc/locale.gen + locale-gen)
fn ensure_locale(lang: &str) -> Result<(), String> {
    if test_mode() {
        return Ok(());
    }
    let have = output("locale", &["-a"]).unwrap_or_default();
    let short = lang.replace(".UTF-8", ".utf8");
    if have.lines().any(|l| l == short || l == lang) {
        return Ok(());
    }
    let gen = Path::new("/etc/locale.gen");
    let text = std::fs::read_to_string(gen).map_err(|e| format!("/etc/locale.gen: {e}"))?;
    let entry = format!("{lang} UTF-8");
    let mut found = false;
    let mut out: Vec<String> = text
        .lines()
        .map(|l| {
            if l.trim_start_matches('#').trim() == entry {
                found = true;
                entry.clone()
            } else {
                l.to_string()
            }
        })
        .collect();
    if !found {
        out.push(entry);
    }
    write_atomic(gen, &(out.join("\n") + "\n"))?;
    run("locale-gen", &[])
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

/// Eingestellte Systemsprache (nicht die des Aufrufers), ab Werk Deutsch
fn system_locale() -> String {
    shell_var(&path("/etc/default/locale"), "LANG").unwrap_or_else(|| "de_DE.UTF-8".into())
}

/// Alle Einstellungen als JSON (für die Einstellungen-App).
pub fn describe_all() -> serde_json::Value {
    let items: Vec<serde_json::Value> = SETTINGS
        .iter()
        .map(|s| {
            let mut o = serde_json::json!({
                "key": s.key, "group": s.group, "label": tr(s.label), "help": tr(s.help),
                "value": get(s), "default": s.default,
            });
            match s.kind {
                Kind::Choice(c) => {
                    o["type"] = "choice".into();
                    o["choices"] = c.iter().map(|(v, l)| serde_json::json!({"value": v, "label": tr(l)})).collect();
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
            if let Backend::Boot(f) = s.backend {
                boot::describe(f, &mut o);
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

    pub(crate) fn with_root<R>(f: impl FnOnce(&Path) -> R) -> R {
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
    fn auto_updates_ssh_zram() {
        with_root(|root| {
            let au = find("updates.automatic").unwrap();
            // ohne unattended-upgrades: Fehler statt wirkungsloser Datei
            assert!(apply(au, "false").is_err());
            std::fs::create_dir_all(root.join("usr/bin")).unwrap();
            std::fs::write(root.join("usr/bin/unattended-upgrade"), "").unwrap();
            apply(au, "false").unwrap();
            assert_eq!(get(au), "false");
            apply(au, "true").unwrap();
            assert_eq!(get(au), "true");
            let t = std::fs::read_to_string(root.join("etc/apt/apt.conf.d/20auto-upgrades")).unwrap();
            assert!(t.contains("APT::Periodic::Update-Package-Lists \"1\";"));
            assert_eq!(apt_periodic("APT::Periodic::Unattended-Upgrade \"0\";"), Some(false));

            let ssh = find("network.ssh").unwrap();
            assert_eq!(get(ssh), "false");
            apply(ssh, "true").unwrap();
            assert_eq!(get(ssh), "true");

            let zp = find("memory.zram_percent").unwrap();
            assert_eq!(get(zp), "50");
            assert!(apply(zp, "150").is_err());
            std::fs::create_dir_all(root.join("etc/default")).unwrap();
            std::fs::write(root.join("etc/default/zramswap"), "# ALGO=lz4\n#PERCENT=50\n").unwrap();
            apply(zp, "25").unwrap();
            assert_eq!(get(zp), "25");
        });
    }

    #[test]
    fn snapshot_settings() {
        with_root(|root| {
            let apt = find("snapshots.apt").unwrap();
            let lim = find("snapshots.limit").unwrap();
            assert_eq!(get(apt), "true");
            // ohne snapper-Konfiguration: klarer Fehler statt stiller Datei
            assert!(apply(lim, "5").is_err());
            std::fs::create_dir_all(root.join("etc/snapper/configs")).unwrap();
            std::fs::write(root.join("etc/snapper/configs/root"), "SUBVOLUME=\"/\"\nNUMBER_LIMIT=\"10\"\n").unwrap();
            apply(lim, "5").unwrap();
            assert_eq!(get(lim), "5");
            assert!(std::fs::read_to_string(root.join("etc/snapper/configs/root")).unwrap().contains("SUBVOLUME=\"/\""));
            apply(apt, "false").unwrap();
            assert_eq!(get(apt), "false");
            assert!(std::fs::read_to_string(root.join("etc/default/snapper")).unwrap().contains("DISABLE_APT_SNAPSHOT"));
            apply(apt, "true").unwrap();
            assert_eq!(get(apt), "true");
            assert!(validate(lim, "1").is_err());
        })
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
    fn keyboard_language_autologin_services() {
        with_root(|root| {
            std::fs::create_dir_all(root.join("etc/default")).unwrap();
            std::fs::write(root.join("etc/default/keyboard"), "XKBMODEL=\"pc105\"\nXKBLAYOUT=\"us\"\n").unwrap();
            apply(find("input.keyboard_layout").unwrap(), "de").unwrap();
            assert_eq!(get(find("input.keyboard_layout").unwrap()), "de");
            let kb = std::fs::read_to_string(root.join("etc/default/keyboard")).unwrap();
            assert!(kb.contains("XKBMODEL=\"pc105\"") && kb.matches("XKBLAYOUT").count() == 1, "{kb}");
            assert!(apply(find("input.keyboard_layout").unwrap(), "de;rm -rf").is_err());

            apply(find("system.language").unwrap(), "en_GB.UTF-8").unwrap();
            assert_eq!(get(find("system.language").unwrap()), "en_GB.UTF-8");

            std::fs::create_dir_all(root.join("etc/greetd")).unwrap();
            let base = "[terminal]\nvt = 7\n\n[default_session]\ncommand = \"/usr/lib/nocta/greeter-session\"\nuser = \"_greetd\"\n";
            std::fs::write(root.join("etc/greetd/config.toml"), base).unwrap();
            let al = find("session.autologin").unwrap();
            assert_eq!(get(al), "false");
            // SAFETY: Umgebung ist über ENV serialisiert
            unsafe { std::env::set_var("NOCTA_SYSCONF_USER", "nocta") };
            apply(al, "true").unwrap();
            unsafe { std::env::remove_var("NOCTA_SYSCONF_USER") };
            assert_eq!(get(al), "true");
            let g = std::fs::read_to_string(root.join("etc/greetd/config.toml")).unwrap();
            assert!(g.contains("[initial_session]\ncommand = \"nocta-session\"\nuser = \"nocta\"\n"), "{g}");
            assert!(g.contains("user = \"_greetd\""), "{g}");
            apply(al, "false").unwrap();
            assert_eq!(get(al), "false");
            assert_eq!(std::fs::read_to_string(root.join("etc/greetd/config.toml")).unwrap(), base);

            let fw = find("network.firewall").unwrap();
            assert_eq!(get(fw), "false");
            apply(fw, "true").unwrap();
            assert_eq!(get(fw), "true");
            assert!(std::fs::read_to_string(root.join("etc/nftables.conf")).unwrap().contains("policy drop"));
            apply(fw, "false").unwrap();
            assert_eq!(get(fw), "false");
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
