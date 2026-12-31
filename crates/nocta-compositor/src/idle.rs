//! Leerlauf (D-042): Bildschirm aus und optional Sperren nach einer einstellbaren Zeit ohne
//! Eingabe. Apps, die gerade etwas zeigen (Video, Spiel, Präsentation), halten den Bildschirm
//! über idle-inhibit-v1 an. Dazu ext-idle-notify-v1 für Leerlauf-Dienste von Apps.
//!
//! Einstellungen in `~/.config/nocta/idle` (Sekunden, 0 = aus):
//! `screen_off=600`, `lock=0`, `suspend=0` und im Akkubetrieb `battery_screen_off=300`, `battery_suspend=900` (D-235).
//! `NOCTA_IDLE=0` schaltet alles ab (Prüfläufe). Änderbar per IPC `{"cmd":"idle", "screen_off":…, …}`.

use crate::state::Nocta;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::Resource;
use smithay::wayland::idle_inhibit::IdleInhibitHandler;
use smithay::wayland::idle_notify::{IdleNotifierHandler, IdleNotifierState};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdleConfig {
    /// Sekunden bis der Bildschirm ausgeht (0 = nie)
    pub screen_off: u64,
    /// Sekunden bis zur Sperre (0 = nie)
    pub lock: u64,
    /// Sekunden bis zur Bereitschaft am Netzteil (0 = nie)
    pub suspend: u64,
    /// Dasselbe im Akkubetrieb
    pub battery_screen_off: u64,
    pub battery_suspend: u64,
}

/// Akkubetrieb: So viel früher geht der Bildschirm von Haus aus aus
const BATTERY_SCREEN_OFF: u64 = 300;

impl Default for IdleConfig {
    fn default() -> Self {
        IdleConfig { screen_off: 600, lock: 0, suspend: 0, battery_screen_off: BATTERY_SCREEN_OFF, battery_suspend: 900 }
    }
}

fn config_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("nocta").join("idle"))
}

pub fn parse(text: &str) -> IdleConfig {
    let mut c = IdleConfig::default();
    let mut own_battery = false;
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let Ok(v) = v.trim().parse::<u64>() else { continue };
        match k.trim() {
            "screen_off" => c.screen_off = v,
            "lock" => c.lock = v,
            "suspend" => c.suspend = v,
            "battery_suspend" => c.battery_suspend = v,
            "battery_screen_off" => (c.battery_screen_off, own_battery) = (v, true),
            _ => {}
        }
    }
    // Datei von vor D-235: „nie“ und kürzere Zeiten gelten auch im Akkubetrieb
    if !own_battery {
        c.battery_screen_off = c.screen_off.min(BATTERY_SCREEN_OFF);
    }
    c
}

pub fn load() -> IdleConfig {
    // Tests und Prüfläufe: NOCTA_IDLE=0 schaltet alles ab
    if std::env::var("NOCTA_IDLE").is_ok_and(|v| v == "0") {
        return IdleConfig { screen_off: 0, lock: 0, suspend: 0, battery_screen_off: 0, battery_suspend: 0 };
    }
    config_path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse(&t)).unwrap_or_default()
}

pub fn save(c: IdleConfig) -> std::io::Result<()> {
    let p = config_path().ok_or_else(|| std::io::Error::other("kein Konfigurationsordner"))?;
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    let text = format!(
        "screen_off={}\nlock={}\nsuspend={}\nbattery_screen_off={}\nbattery_suspend={}\n",
        c.screen_off, c.lock, c.suspend, c.battery_screen_off, c.battery_suspend
    );
    std::fs::write(p, text)
}

/// Leerlaufzustand im Compositor
pub struct Idle {
    pub config: IdleConfig,
    pub last_activity: Instant,
    /// Flächen, die den Leerlauf gerade verhindern (Video, Spiel)
    pub inhibitors: Vec<WlSurface>,
    /// Bildschirme sind aus (DRM: DPMS aus)
    pub screen_off: bool,
    /// Aus, weil der Deckel zu ist (lid.rs): Maus und Berührung schalten dann nicht wieder ein
    pub lid_dark: bool,
    /// Der Treiber hat das Ausschalten abgelehnt: `idle_tick` versucht es weiter
    pub off_failed: bool,
    /// Sperre wurde in diesem Leerlauf schon ausgelöst
    locked_this_idle: bool,
    pub notifier: IdleNotifierState<Nocta>,
}

impl Idle {
    pub fn new(
        dh: &smithay::reexports::wayland_server::DisplayHandle,
        lh: smithay::reexports::calloop::LoopHandle<'static, Nocta>,
    ) -> Self {
        Idle {
            config: load(),
            last_activity: Instant::now(),
            inhibitors: Vec::new(),
            screen_off: false,
            lid_dark: false,
            off_failed: false,
            locked_this_idle: false,
            notifier: IdleNotifierState::new(dh, lh),
        }
    }

    pub fn inhibited(&self) -> bool {
        self.inhibitors.iter().any(|s| s.is_alive())
    }
}

impl Nocta {
    /// Jede Eingabe: Leerlauf zurücksetzen, Bildschirm wieder an.
    pub fn note_activity(&mut self) {
        self.idle.last_activity = Instant::now();
        self.idle.locked_this_idle = false;
        let seat = self.seat.clone();
        self.idle.notifier.notify_activity(&seat);
        if self.idle.screen_off && !self.idle.lid_dark {
            self.idle.screen_off = false;
            tracing::info!("Bildschirm wieder an");
            crate::drm::screens_on(self);
            self.needs_redraw = true;
        }
    }

    fn idle_tick(&mut self) {
        if self.sleep.woke() {
            tracing::info!("aufgewacht");
            self.lid_woke();
            // Auch die Ein/Aus-Taste weckt: Bild an und Leerlauf von vorn
            self.note_activity();
        }
        self.lid_tick();
        if self.idle.screen_off && self.idle.off_failed {
            crate::drm::screens_off(self);
        }
        self.idle.inhibitors.retain(|s| s.is_alive());
        if self.idle.inhibited() {
            // Video/Spiel läuft: Uhr läuft nicht weiter
            self.idle.last_activity = Instant::now();
            return;
        }
        let idle = self.idle.last_activity.elapsed();
        let c = self.idle.config;
        let (screen_off, suspend) =
            if self.sleep.on_battery() { (c.battery_screen_off, c.battery_suspend) } else { (c.screen_off, c.suspend) };
        if c.lock > 0 && idle >= Duration::from_secs(c.lock) && !self.idle.locked_this_idle {
            self.idle.locked_this_idle = true;
            tracing::info!("Leerlauf: sperren");
            self.spawn_locker();
        }
        if screen_off > 0 && idle >= Duration::from_secs(screen_off) && !self.idle.screen_off {
            self.idle.screen_off = true;
            tracing::info!("Leerlauf: Bildschirm aus");
            crate::drm::screens_off(self);
        }
        if suspend > 0 && idle >= Duration::from_secs(suspend) {
            self.sleep.idle();
        }
    }
}

pub fn init(event_loop: &mut EventLoop<'static, Nocta>) {
    let r = event_loop.handle().insert_source(Timer::from_duration(Duration::from_millis(500)), |_, _, state: &mut Nocta| {
        state.idle_tick();
        TimeoutAction::ToDuration(Duration::from_millis(500))
    });
    if let Err(e) = r {
        tracing::warn!("Leerlauf-Uhr nicht gestartet: {e}");
    }
}

impl IdleInhibitHandler for Nocta {
    fn inhibit(&mut self, surface: WlSurface) {
        self.idle.inhibitors.push(surface);
        self.idle.notifier.set_is_inhibited(true);
    }

    fn uninhibit(&mut self, surface: WlSurface) {
        self.idle.inhibitors.retain(|s| s != &surface && s.is_alive());
        let inhibited = self.idle.inhibited();
        self.idle.notifier.set_is_inhibited(inhibited);
        // Ab jetzt zählt der Leerlauf neu
        self.idle.last_activity = Instant::now();
    }
}
smithay::delegate_idle_inhibit!(Nocta);

impl IdleNotifierHandler for Nocta {
    fn idle_notifier_state(&mut self) -> &mut IdleNotifierState<Self> {
        &mut self.idle.notifier
    }
}
smithay::delegate_idle_notify!(Nocta);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_config_and_keeps_defaults() {
        assert_eq!(parse(""), IdleConfig::default());
        let old = |screen_off, lock| IdleConfig { screen_off, lock, battery_screen_off: screen_off, ..Default::default() };
        assert_eq!(parse("screen_off=30\nlock=60\n"), old(30, 60), "kürzer gilt auch im Akkubetrieb");
        assert_eq!(parse("lock=x\nscreen_off = 0"), old(0, 0), "„nie“ bleibt nie");
        assert_eq!(parse("screen_off=3600\nlock=0\n").battery_screen_off, BATTERY_SCREEN_OFF);
        let c = parse("screen_off=0\nbattery_screen_off=60\nbattery_suspend=0\nsuspend=1800");
        assert_eq!((c.screen_off, c.battery_screen_off, c.battery_suspend, c.suspend), (0, 60, 0, 1800));
    }
}
