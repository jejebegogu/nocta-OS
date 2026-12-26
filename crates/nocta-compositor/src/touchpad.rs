//! Touchpad-Einstellungen. Scrollrichtung und Tippen zum Klicken setzt libinput je Gerät um, damit sie für alle
//! Programme gleich gilt (auch XWayland); Mausräder bleiben dabei unberührt. Das Tempo: scroll.rs.
//!
//! Gespeichert in `~/.config/nocta/touchpad`: `natural_scroll=on|off` (Vorgabe: off, wie libinput),
//! `speed=` (ein Scrolltempo für Touchpad und Mausrad, 1 = 100 %), `gestures=on|off` (Gesten mit
//! mehreren Fingern, gestures.rs; Vorgabe: off), `tap=on|off` (Tippen klickt; Vorgabe: on). Ältere Dateien haben zusätzlich `wheel_speed=`.

use crate::state::Nocta;
use nocta_i18n::tf;
use smithay::backend::input::InputEvent;
use smithay::backend::libinput::LibinputInputBackend;
use smithay::reexports::input::Device;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Config {
    /// Der Inhalt folgt den Fingern (sonst: Finger nach unten scrollt nach unten, wie am Mausrad)
    pub natural_scroll: bool,
    /// Scrolltempo, mit zwei Fingern wie am Mausrad (1 = 100 %)
    pub speed: f64,
    /// Gesten mit mehreren Fingern (gestures.rs)
    pub gestures: bool,
    /// Tippen klickt: ein Finger links, zwei rechts, drei Mitte
    pub tap: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config { natural_scroll: false, speed: 1.0, gestures: false, tap: true }
    }
}

/// Tempo auf den Bereich der Regler begrenzen; None bei Unsinn
pub fn valid_speed(v: f64) -> Option<f64> {
    v.is_finite().then(|| v.clamp(*crate::scroll::SPEED.start(), *crate::scroll::SPEED.end()))
}

pub fn parse(text: &str) -> Config {
    let mut c = Config::default();
    let mut wheel = None;
    for (k, v) in text.lines().filter_map(|l| l.split_once('=')) {
        let speed = || v.trim().parse().ok().and_then(valid_speed);
        match k.trim() {
            "natural_scroll" => c.natural_scroll = v.trim() == "on",
            "gestures" => c.gestures = v.trim() == "on",
            "tap" => c.tap = v.trim() != "off",
            "speed" => c.speed = speed().unwrap_or(c.speed),
            "wheel_speed" => wheel = speed(),
            _ => {}
        }
    }
    // Früher zwei Regler: war nur der fürs Mausrad verstellt, gilt sein Wert weiter
    if c.speed == 1.0 {
        c.speed = wheel.unwrap_or(1.0);
    }
    c
}

fn config_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("nocta").join("touchpad"))
}

fn load() -> Config {
    config_path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse(&t)).unwrap_or_default()
}

fn save(c: &Config) -> std::io::Result<()> {
    let p = config_path().ok_or_else(|| std::io::Error::other("kein Konfigurationsordner"))?;
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    let on = |b| if b { "on" } else { "off" };
    let (natural, gestures, tap) = (on(c.natural_scroll), on(c.gestures), on(c.tap));
    std::fs::write(p, format!("natural_scroll={natural}\nspeed={}\ngestures={gestures}\ntap={tap}\n", c.speed))
}

pub struct TouchpadState {
    pub config: Config,
    /// Angeschlossene Touchpads
    devices: Vec<Device>,
}

impl TouchpadState {
    pub fn new() -> Self {
        TouchpadState { config: load(), devices: Vec::new() }
    }

    pub fn present(&self) -> bool {
        !self.devices.is_empty()
    }

    /// Geräte an- und abmelden; nach einem Sitzungswechsel meldet libinput alle neu
    pub fn device_event(&mut self, event: &InputEvent<LibinputInputBackend>) {
        match event {
            // Tippen zum Klicken können nur Touchpads, daran erkennt man sie bei libinput
            InputEvent::DeviceAdded { device } if device.config_tap_finger_count() > 0 => {
                let mut device = device.clone();
                apply(&mut device, self.config);
                self.devices.push(device);
            }
            InputEvent::DeviceRemoved { device } => self.devices.retain(|d| d != device),
            _ => {}
        }
    }
}

fn apply(device: &mut Device, c: Config) {
    // libinput lässt das ab Werk aus
    if let Err(e) = device.config_tap_set_enabled(c.tap) {
        tracing::warn!("Tippen zum Klicken für {} nicht gesetzt: {e:?}", device.name());
    }
    if !device.config_scroll_has_natural_scroll() {
        return;
    }
    if let Err(e) = device.config_scroll_set_natural_scroll_enabled(c.natural_scroll) {
        tracing::warn!("Scrollrichtung für {} nicht gesetzt: {e:?}", device.name());
    }
}

impl Nocta {
    /// Gilt sofort und wird gespeichert
    pub fn set_touchpad_config(&mut self, c: Config) -> Result<(), String> {
        self.touchpad.config = c;
        for d in &mut self.touchpad.devices {
            apply(d, c);
        }
        save(&c).map_err(|e| tf!("Touchpad-Einstellung nicht gespeichert: {e}", "Touchpad setting not saved: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_lines() {
        assert!(!parse("").natural_scroll);
        assert!(parse("natural_scroll=on\n").natural_scroll);
        assert!(!parse("natural_scroll=off\nunbekannt=1\n").natural_scroll);
        assert!(parse("speed=1\n").tap && !parse("tap=off\n").tap);
        assert_eq!(parse("speed=99\n").speed, 3.0);
        assert_eq!(parse("speed=0.5\nwheel_speed=2\n").speed, 0.5);
        assert_eq!(parse("speed=1\nwheel_speed=0.55\n").speed, 0.55);
        assert_eq!(parse("speed=NaN\nwheel_speed=x\n"), Config::default());
    }
}
