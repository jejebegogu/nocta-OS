//! Touchpad-Einstellungen. Bisher nur die Scrollrichtung; umgesetzt wird sie von libinput je
//! Gerät, damit sie für alle Programme gleich gilt (auch XWayland). Mausräder bleiben unberührt.
//!
//! Gespeichert in `~/.config/nocta/touchpad`: `natural_scroll=on|off` (Vorgabe: off, wie libinput).

use crate::state::Nocta;
use smithay::backend::input::InputEvent;
use smithay::backend::libinput::LibinputInputBackend;
use smithay::reexports::input::Device;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Config {
    /// Der Inhalt folgt den Fingern (sonst: Finger nach unten scrollt nach unten, wie am Mausrad)
    pub natural_scroll: bool,
}

pub fn parse(text: &str) -> Config {
    let mut c = Config::default();
    for (k, v) in text.lines().filter_map(|l| l.split_once('=')) {
        if k.trim() == "natural_scroll" {
            c.natural_scroll = v.trim() == "on";
        }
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
    std::fs::write(p, format!("natural_scroll={}\n", if c.natural_scroll { "on" } else { "off" }))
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
        save(&c).map_err(|e| format!("Touchpad-Einstellung nicht gespeichert: {e}"))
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
    }
}
