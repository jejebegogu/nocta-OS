//! Bereitschaft, die der Compositor selbst auslöst (D-235):
//!
//! - nach langer Zeit ohne Eingabe (idle.rs), im Akkubetrieb von Haus aus, am Netzteil nur auf Wunsch
//! - wenn der Deckel eine Minute zu ist und logind den Rechner trotzdem nicht schlafen gelegt hat (lid.rs).
//!   Was beim Zuklappen passieren soll, sagt weiter die Einstellung von logind.
//!
//! Läuft Ton, oder sperrt ein Programm die Bereitschaft (Update, Aufnahme), bleibt der Rechner wach.
//! Alles, was dafür nachzufragen ist, läuft in einem eigenen Faden.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Hat es nicht geklappt (Ton läuft, gesperrt), wird es so viel später wieder versucht
const RETRY: Duration = Duration::from_secs(120);
/// So lange stand die Uhr der Sitzung mindestens still, damit es als Aufwachen zählt
const SLEPT: Duration = Duration::from_secs(2);

/// Ein eingebauter Akku und kein Netzteil? `dir` ist `/sys/class/power_supply`.
fn discharging(dir: &Path) -> Option<bool> {
    let line = |p: PathBuf| std::fs::read_to_string(p).map(|s| s.trim().to_string()).unwrap_or_default();
    let (mut battery, mut mains) = (false, false);
    for d in std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()) {
        if line(d.join("type")) != "Battery" {
            mains |= line(d.join("online")) == "1";
        } else if line(d.join("scope")) != "Device" {
            battery = true;
        }
    }
    battery.then_some(!mains)
}

/// Uhr, die auch in der Bereitschaft weiterläuft, minus die, die dann steht
fn time_asleep() -> Duration {
    let read = |id| {
        let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: `t` ist gültig und gehört uns; clock_gettime schreibt nur hinein
        unsafe { libc::clock_gettime(id, &mut t) };
        Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
    };
    let awake = read(libc::CLOCK_MONOTONIC);
    read(libc::CLOCK_BOOTTIME).saturating_sub(awake)
}

pub struct Sleep {
    battery: Arc<AtomicBool>,
    /// Ein Versuch läuft noch
    busy: Arc<AtomicBool>,
    next: Option<Instant>,
    asleep: Duration,
}

impl Sleep {
    /// `NOCTA_POWER_SUPPLY`: anderer Ordner (Tests)
    pub fn new() -> Self {
        let dir = std::env::var_os("NOCTA_POWER_SUPPLY").map_or_else(|| PathBuf::from("/sys/class/power_supply"), PathBuf::from);
        let first = discharging(&dir);
        let battery = Arc::new(AtomicBool::new(first == Some(true)));
        // Ohne Akku (PC) gibt es nichts nachzulesen
        if first.is_some() {
            let seen = Arc::downgrade(&battery);
            let r = std::thread::Builder::new().name("netzteil".into()).spawn(move || {
                while let Some(b) = seen.upgrade() {
                    b.store(discharging(&dir) == Some(true), Ordering::Relaxed);
                    drop(b);
                    std::thread::sleep(Duration::from_secs(5));
                }
            });
            if let Err(e) = r {
                tracing::warn!("Netzteil wird nicht nachgelesen: {e}");
            }
        }
        Sleep { battery, busy: Arc::default(), next: None, asleep: time_asleep() }
    }

    pub fn on_battery(&self) -> bool {
        self.battery.load(Ordering::Relaxed)
    }

    /// Einmal nach jedem Aufwachen wahr
    pub fn woke(&mut self) -> bool {
        let now = time_asleep();
        let woke = now > self.asleep + SLEPT;
        self.asleep = now;
        woke
    }

    /// Niemand hat etwas eingegeben: schlafen, wenn nichts dagegen spricht
    pub fn idle(&mut self) {
        self.request("Leerlauf", |l| {
            if l.blocks("idle") || l.blocks("sleep") {
                return Err("gesperrt von einem Programm".into());
            }
            if sound_runs() {
                return Err("es läuft Ton".into());
            }
            Ok("suspend".into())
        });
    }

    /// Deckel zu, aber noch wach: nachholen, was logind tun sollte
    pub fn lid(&mut self) {
        let battery = self.on_battery();
        self.next = None;
        self.request("Deckel", move |l| {
            if l.blocks("handle-lid-switch") || l.blocks("sleep") {
                return Err("gesperrt von einem Programm".into());
            }
            l.lid_action(battery).ok_or_else(|| "laut Einstellung nicht gewünscht".into())
        });
    }

    fn request(&mut self, why: &'static str, decide: impl FnOnce(&Logind) -> Result<String, String> + Send + 'static) {
        if self.next.is_some_and(|t| Instant::now() < t) || self.busy.swap(true, Ordering::Relaxed) {
            return;
        }
        self.next = Some(Instant::now() + RETRY);
        let busy = self.busy.clone();
        std::thread::spawn(move || {
            match Logind::read().ok_or_else(|| "logind nicht erreichbar".to_string()).and_then(|l| decide(&l)) {
                Ok(verb) => {
                    tracing::info!("{why}: {verb}");
                    let ok = Command::new("systemctl").args([&verb, "--check-inhibitors=yes", "--no-ask-password"]).status();
                    if !ok.as_ref().is_ok_and(|s| s.success()) {
                        tracing::warn!("{why}: {verb} abgelehnt ({ok:?})");
                    }
                }
                Err(e) => tracing::info!("{why}: bleibt wach, {e}"),
            }
            busy.store(false, Ordering::Relaxed);
        });
    }
}

/// Was logind gerade eingestellt hat
#[derive(Debug, Default, PartialEq)]
struct Logind {
    lid: String,
    /// Leer: wie `lid`
    lid_mains: String,
    blocked: String,
}

impl Logind {
    fn read() -> Option<Logind> {
        let o = Command::new("busctl")
            .args(["--timeout=3", "get-property", "org.freedesktop.login1", "/org/freedesktop/login1"])
            .args(["org.freedesktop.login1.Manager", "HandleLidSwitch", "HandleLidSwitchExternalPower", "BlockInhibited"])
            .stderr(Stdio::null())
            .output()
            .ok()?;
        o.status.success().then(|| Logind::parse(&String::from_utf8_lossy(&o.stdout)))?
    }

    /// Je Zeile ein Wert wie `s "suspend"`
    fn parse(text: &str) -> Option<Logind> {
        let mut v = text.lines().map(|l| l.trim().trim_start_matches('s').trim().trim_matches('"').to_string());
        Some(Logind { lid: v.next()?, lid_mains: v.next()?, blocked: v.next()? })
    }

    fn blocks(&self, what: &str) -> bool {
        self.blocked.split(':').any(|b| b == what)
    }

    /// Befehl für systemctl; None, wenn der Rechner beim Zuklappen nicht schlafen soll
    fn lid_action(&self, battery: bool) -> Option<String> {
        let a = if battery || self.lid_mains.is_empty() { &self.lid } else { &self.lid_mains };
        ["suspend", "hibernate", "hybrid-sleep", "suspend-then-hibernate"].contains(&a.as_str()).then(|| a.clone())
    }
}

/// Spielt oder nimmt gerade ein Programm Ton auf? Pausierte zählen nicht.
fn sound_runs() -> bool {
    let Ok(o) = Command::new("timeout").args(["5", "pw-dump"]).stderr(Stdio::null()).output() else { return false };
    playing(&String::from_utf8_lossy(&o.stdout))
}

fn playing(dump: &str) -> bool {
    // Ändert sich dabei etwas, schreibt pw-dump mehrere Listen hintereinander
    serde_json::Deserializer::from_str(dump).into_iter::<Value>().map_while(Result::ok).any(|list| {
        list.as_array().into_iter().flatten().any(|n| {
            let info = &n["info"];
            let text = |k: &str| info["props"][k].as_str().unwrap_or("");
            info["state"] == "running"
                && ["Stream/Output/Audio", "Stream/Input/Audio"].contains(&text("media.class"))
                // eigene: Begrenzer und Pegel der Insel
                && !text("node.name").starts_with("nocta")
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_counts_only_without_charger() {
        let d = std::env::temp_dir().join(format!("nocta-sleep-{}", std::process::id()));
        let put = |n: &str, files: &[(&str, &str)]| {
            std::fs::create_dir_all(d.join(n)).unwrap();
            files.iter().for_each(|(f, v)| std::fs::write(d.join(n).join(f), format!("{v}\n")).unwrap());
        };
        put("hidpp_battery_0", &[("type", "Battery"), ("scope", "Device")]);
        assert_eq!(discharging(&d), None, "der Akku einer Maus macht noch keinen Laptop");
        put("BAT1", &[("type", "Battery"), ("status", "Discharging")]);
        put("ACAD", &[("type", "Mains"), ("online", "0")]);
        assert_eq!(discharging(&d), Some(true));
        put("ucsi-source-psy-1", &[("type", "USB"), ("online", "1")]);
        assert_eq!(discharging(&d), Some(false));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn logind_settings_decide_about_the_lid() {
        let l = Logind::parse("s \"suspend\"\ns \"ignore\"\ns \"shutdown:sleep\"\n").unwrap();
        assert_eq!(l.lid_action(true).as_deref(), Some("suspend"));
        assert_eq!(l.lid_action(false), None);
        assert!(l.blocks("sleep") && !l.blocks("idle") && !l.blocks("handle-lid-switch"));
        let l = Logind::parse("s \"suspend\"\ns \"\"\ns \"\"\n").unwrap();
        assert_eq!(l.lid_action(false).as_deref(), Some("suspend"), "leer heißt: wie im Akkubetrieb");
        assert_eq!(Logind { lid: "poweroff".into(), ..Default::default() }.lid_action(true), None);
        assert_eq!(Logind::parse(""), None);
    }

    #[test]
    fn only_running_streams_of_programs_count_as_sound() {
        let node = |name: &str, class: &str, state: &str| {
            format!(r#"[{{"id":1,"info":{{"state":"{state}","props":{{"node.name":"{name}","media.class":"{class}"}}}}}}]"#)
        };
        assert!(playing(&node("spotify", "Stream/Output/Audio", "running")));
        assert!(playing(&format!("[]\n{}", node("obs", "Stream/Input/Audio", "running"))));
        assert!(!playing(&node("spotify", "Stream/Output/Audio", "idle")));
        assert!(!playing(&node("nocta_limiter_out", "Stream/Output/Audio", "running")));
        assert!(!playing(&node("alsa_output", "Audio/Sink", "running")));
        assert!(!playing(""));
    }
}
