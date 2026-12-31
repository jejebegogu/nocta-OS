//! nocta-sounds: Klänge für alles, was kein Fenster ist (D-062): Anmelden, Herunterfahren, Neustart,
//! Ruhemodus, Aufwachen, USB-Geräte, Netzteil, Akku fast leer. Läuft in der Sitzung.
//!
//! Herunterfahren und Ruhemodus meldet logind vorab (PrepareForShutdown…, PrepareForSleep), egal ob
//! über das Menü, die Ein/Aus-Taste, den Deckel oder `systemctl`. Eine Verzögerungssperre
//! (Inhibit „delay“) hält logind so lange auf, bis der Klang zu Ende ist, höchstens
//! `sounds::MAX_HOLD`. Ohne Klang gibt der Dienst sofort frei.

use nocta_i18n::{tf, tr};
use nocta_shell::{control, sounds};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use zbus::blocking::{Connection, MessageIterator, Proxy};

const LOGIN: &str = "org.freedesktop.login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
/// Unter diesem Stand (ohne Netzteil) kommt einmal die Akkuwarnung, über `LOW + 5` ist sie wieder scharf
const LOW: u32 = 15;

/// Zeitpunkt des letzten Aufwachens (s seit 1970): Danach melden sich alle USB-Geräte neu
static WOKE: AtomicU64 = AtomicU64::new(0);

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Klang zu einem logind-Signal: Name des Signals, beginnt/endet, Art (nur …WithMetadata)
fn login_sound(member: &str, start: bool, kind: &str) -> Option<&'static str> {
    match (member, start) {
        ("PrepareForSleep", true) => Some("suspend"),
        ("PrepareForSleep", false) => Some("wake"),
        ("PrepareForShutdownWithMetadata", true) => Some(match kind {
            "reboot" | "soft-reboot" | "kexec" => "reboot",
            _ => "shutdown",
        }),
        _ => None,
    }
}

fn inhibit(login: &Proxy) -> Option<zbus::zvariant::OwnedFd> {
    login
        .call("Inhibit", &("shutdown:sleep", "Nocta", tr("Klang zu Ende spielen"), "delay"))
        .map_err(|e| eprintln!("nocta-sounds: keine Verzögerungssperre: {e}"))
        .ok()
}

fn watch_login() -> zbus::Result<()> {
    let bus = Connection::system()?;
    let login = Proxy::new(&bus, LOGIN, "/org/freedesktop/login1", MANAGER)?;
    let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).sender(LOGIN)?.interface(MANAGER)?.build();
    // Erst lauschen, dann sperren, damit kein Signal dazwischen verloren geht
    let signals = MessageIterator::for_match_rule(rule, &bus, Some(32))?;
    let mut lock = inhibit(&login);
    for msg in signals.flatten() {
        let head = msg.header();
        let member = head.member().map(|m| m.as_str().to_string()).unwrap_or_default();
        let body = msg.body();
        let (start, kind) = if member == "PrepareForShutdownWithMetadata" {
            let Ok((start, meta)) = body.deserialize::<(bool, std::collections::HashMap<String, zbus::zvariant::Value>)>() else {
                continue;
            };
            (start, meta.get("type").and_then(|v| <&str>::try_from(v).ok()).unwrap_or_default().to_string())
        } else if member == "PrepareForSleep" {
            let Ok(start) = body.deserialize::<bool>() else { continue };
            (start, String::new())
        } else {
            continue;
        };
        if start {
            if let Some(id) = login_sound(&member, start, &kind) {
                sounds::play_and_wait(id);
            }
            lock = None; // schließt die Sperre: logind macht weiter
        } else {
            if member == "PrepareForSleep" {
                WOKE.store(now(), Ordering::SeqCst);
            }
            if lock.is_none() {
                lock = inhibit(&login);
            }
            if let Some(id) = login_sound(&member, start, &kind) {
                sounds::play(id);
            }
        }
    }
    Ok(())
}

/// Hängt ein Netzteil am Rechner? None ohne Netzteil-Eintrag (fester Rechner)
fn on_mains(root: &Path) -> Option<bool> {
    let online: Vec<bool> = std::fs::read_dir(root.join("sys/class/power_supply"))
        .ok()?
        .flatten()
        .filter(|e| std::fs::read_to_string(e.path().join("type")).is_ok_and(|t| t.trim() != "Battery"))
        .filter_map(|e| std::fs::read_to_string(e.path().join("online")).ok())
        .map(|s| s.trim() != "0")
        .collect();
    (!online.is_empty()).then(|| online.iter().any(|x| *x))
}

/// Zeile von `udevadm monitor`: Some(true) = USB-Gerät dazu, Some(false) = weg
fn usb_event(line: &str) -> Option<bool> {
    let mut w = line.split_whitespace();
    (w.next()? == "UDEV" && line.trim_end().ends_with("(usb)")).then_some(())?;
    match w.nth(1)? {
        "add" => Some(true),
        "remove" => Some(false),
        _ => None,
    }
}

fn warn_battery(percent: u32) {
    // Ton allein sagt nichts; die Mitteilung erklärt ihn und bringt ihn über den Hinweis gleich mit
    let _ = Command::new("notify-send")
        .args(["-a", tr("Energie"), "-i", "battery-caution", "-u", "critical", "-h", "string:sound-name:battery-low"])
        .args([
            tr("Akku fast leer"),
            &tf!("Noch {percent} %. Bitte das Netzteil anschließen.", "{percent}% left. Please connect the charger."),
        ])
        .status();
}

use std::process::{Command, Stdio};

fn main() {
    sounds::play("login");
    std::thread::spawn(|| {
        if let Err(e) = watch_login() {
            eprintln!("nocta-sounds: logind nicht erreichbar: {e}");
        }
    });

    // Geräte: udevadm meldet USB-Geräte und Änderungen an Netzteil und Akku ohne ständiges Nachsehen
    let (tx, rx) = channel::<String>();
    std::thread::spawn(move || {
        let child = Command::new("udevadm")
            .args(["monitor", "--udev", "--subsystem-match=usb/usb_device", "--subsystem-match=power_supply"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn();
        match child {
            Ok(mut c) => {
                for line in BufReader::new(c.stdout.take().unwrap()).lines().map_while(Result::ok) {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
                let _ = c.wait();
            }
            Err(e) => eprintln!("nocta-sounds: udevadm nicht startbar: {e}"),
        }
        // Sender lebt weiter, damit der Akku auch ohne udev im Minutentakt geprüft wird
        loop {
            std::thread::park();
        }
    });
    let root = &control::sys_root();
    let (mut mains, mut warned) = (on_mains(root), false);
    let mut last: Option<(bool, Instant)> = None;
    let mut saver = nocta_shell::power::Saver::default();
    let mut wanted = nocta_shell::power::saver_below();
    let mut looked = None::<Instant>;
    // Ohne Akku gibt es nichts zu sparen und keine Einstellung zu verfolgen
    let wait = Duration::from_secs(if control::read_battery(root).is_some() { 5 } else { 60 });
    loop {
        match rx.recv_timeout(wait) {
            Ok(line) => {
                if let Some(add) = usb_event(&line) {
                    // Ein Hub meldet viele Geräte auf einmal: ein Klang je Richtung und Sekunde
                    let burst = last.is_some_and(|(a, t)| a == add && t.elapsed() < Duration::from_millis(1200));
                    if !burst && now().saturating_sub(WOKE.load(Ordering::SeqCst)) > 6 {
                        sounds::play(if add { "device-in" } else { "device-out" });
                    }
                    last = Some((add, Instant::now()));
                    continue;
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                // Der Akku reicht im Minutentakt, eine geänderte Einstellung soll gleich gelten
                let below = nocta_shell::power::saver_below();
                if below == wanted && looked.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
                    continue;
                }
                wanted = below;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
        looked = Some(Instant::now());
        let m = on_mains(root);
        if let (Some(a), Some(b)) = (mains, m) {
            if a != b {
                sounds::play(if b { "power-in" } else { "power-out" });
            }
        }
        mains = m;
        if let Some(b) = control::read_battery(root) {
            let plugged = b.charging || mains == Some(true);
            saver.update(!plugged, b.percent);
            if !plugged && b.percent <= LOW && !warned {
                warned = true;
                warn_battery(b.percent);
            } else if plugged || b.percent > LOW + 5 {
                warned = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_signals_map_to_sounds() {
        assert_eq!(login_sound("PrepareForShutdownWithMetadata", true, "reboot"), Some("reboot"));
        assert_eq!(login_sound("PrepareForShutdownWithMetadata", true, "power-off"), Some("shutdown"));
        assert_eq!(login_sound("PrepareForShutdownWithMetadata", false, "power-off"), None);
        assert_eq!(login_sound("PrepareForSleep", true, ""), Some("suspend"));
        assert_eq!(login_sound("PrepareForSleep", false, ""), Some("wake"));
    }

    #[test]
    fn udev_lines() {
        assert_eq!(usb_event("UDEV  [2516.31] add      /devices/pci0000:00/0000:00:14.0/usb1/1-2 (usb)"), Some(true));
        assert_eq!(usb_event("UDEV  [2516.31] remove   /devices/pci0000:00/0000:00:14.0/usb1/1-2 (usb)"), Some(false));
        assert_eq!(usb_event("UDEV  [2516.31] change   /devices/pci0000:00/usb1/1-2 (usb)"), None);
        assert_eq!(usb_event("UDEV  [2516.31] change   /devices/LNXSYSTM:00/power_supply/BAT0 (power_supply)"), None);
        assert_eq!(usb_event("monitor will print the received events for:"), None);
    }
}
