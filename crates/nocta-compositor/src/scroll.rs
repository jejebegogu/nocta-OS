//! Scrolltempo: ein Regler fürs Touchpad, einer fürs Mausrad, gültig in allen Programmen.
//!
//! Wie weit eine Seite je Einheit von libinput wandert, legt unter Wayland jedes Toolkit selbst
//! fest. Gemessen mit Fingerscrollen (Punkte je Einheit): Qt 1, Chromium 2,5, GTK 3 rund 7, über
//! Xwayland 7 bis 14 (dort sind 10 Einheiten eine Raste des Mausrads). Deshalb gleicht Nocta
//! Fingerscrollen je Programm auf `TARGET` an, bevor der Regler wirkt. Das Mausrad ist überall in
//! Rasten gezählt und braucht das nicht.
//!
//! Gespeichert in `~/.config/nocta/touchpad` (`speed=`, `wheel_speed=`; 1 = 100 %).

use crate::state::Nocta;
use smithay::backend::input::AxisSource;
use smithay::input::pointer::AxisFrame;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::Resource;
use std::collections::HashMap;
use std::path::Path;

/// Bereich der Regler
pub const SPEED: std::ops::RangeInclusive<f64> = 0.25..=3.0;
/// Punkte je libinput-Einheit bei 100 %: der Wert von Chromium und GTK 4
const TARGET: f64 = 2.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Toolkit {
    /// Eine Einheit ist ein Punkt: Qt, Noctas eigene Oberfläche, unbekannte Programme
    Pixels,
    /// Dock, Leiste, Widgets: Wischen stellt dort Lautstärke und Ähnliches in Schritten
    Steps,
    /// Chromium, Electron und GTK 4 rechnen selbst mit 2,5
    Native,
    Gtk3,
    Firefox,
    /// Xwayland und nocta-run: 10 Einheiten sind eine Raste
    Notches,
}

impl Toolkit {
    fn factor(self) -> f64 {
        let own = match self {
            Toolkit::Pixels => 1.0,
            Toolkit::Steps | Toolkit::Native => TARGET,
            Toolkit::Gtk3 => 7.1,
            // Nicht gemessen: Vorgabe von apz.gtk.pangesture.pixel_delta_mode_multiplier (40 je 10)
            Toolkit::Firefox => 4.0,
            Toolkit::Notches => 12.0,
        };
        TARGET / own
    }

    /// `exe`: Programmdatei, `has`: liegt eine Datei daneben, `maps`: geladene Bibliotheken
    fn detect(exe: &Path, has: impl Fn(&str) -> bool, maps: impl Fn() -> String) -> Self {
        let name = exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match name.as_str() {
            n if n.starts_with("nocta-run") => return Toolkit::Notches,
            n if ["nocta-dock", "nocta-panel", "nocta-widgets"].iter().any(|p| n.starts_with(p)) => return Toolkit::Steps,
            n if n.starts_with("nocta-") => return Toolkit::Pixels,
            _ => {}
        }
        // Vor GTK prüfen: Chromium und Firefox laden GTK 3 für Dialoge
        if has("icudtl.dat") || has("chrome_crashpad_handler") {
            return Toolkit::Native;
        }
        if has("libxul.so") {
            return Toolkit::Firefox;
        }
        let maps = maps();
        if maps.contains("/libgtk-4.so") {
            Toolkit::Native
        } else if maps.contains("/libgtk-3.so") {
            Toolkit::Gtk3
        } else {
            Toolkit::Pixels
        }
    }

    fn of_pid(pid: i32) -> Self {
        let Ok(exe) = std::fs::read_link(format!("/proc/{pid}/exe")) else { return Toolkit::Pixels };
        // Über root/, weil der Pfad bei Flatpaks nur in deren eigener Sicht stimmt
        let dir = Path::new(&format!("/proc/{pid}/root")).join(exe.parent().unwrap_or(&exe).strip_prefix("/").unwrap_or(&exe));
        Self::detect(&exe, |f| dir.join(f).exists(), || std::fs::read_to_string(format!("/proc/{pid}/maps")).unwrap_or_default())
    }
}

/// Erkanntes Toolkit je Client
#[derive(Default)]
pub struct Toolkits(HashMap<ClientId, Toolkit>);

fn scale(frame: &mut AxisFrame, f: f64) {
    frame.axis = (frame.axis.0 * f, frame.axis.1 * f);
    if let Some((x, y)) = frame.v120.as_mut() {
        *x = (*x as f64 * f).round() as i32;
        *y = (*y as f64 * f).round() as i32;
    }
}

impl Nocta {
    fn toolkit(&mut self, surface: &WlSurface) -> Toolkit {
        let Some(client) = surface.client() else { return Toolkit::Pixels };
        if client.get_data::<smithay::xwayland::XWaylandClientData>().is_some() {
            return Toolkit::Notches;
        }
        if let Some(t) = self.toolkits.0.get(&client.id()) {
            return *t;
        }
        let t = client.get_credentials(&self.display_handle).map(|c| Toolkit::of_pid(c.pid)).unwrap_or(Toolkit::Pixels);
        // Beendete Programme sammeln sich sonst an; neu erkennen kostet kaum etwas
        if self.toolkits.0.len() > 200 {
            self.toolkits.0.clear();
        }
        self.toolkits.0.insert(client.id(), t);
        t
    }

    /// Scrollen an das Programm unter dem Zeiger geben, im eingestellten Tempo
    pub fn send_axis(&mut self, mut frame: AxisFrame) {
        let pointer = self.seat.get_pointer().unwrap();
        let c = self.touchpad.config;
        let f = match frame.source {
            Some(AxisSource::Finger | AxisSource::Continuous) => {
                c.speed * pointer.current_focus().map(|s| self.toolkit(&s).factor()).unwrap_or(1.0)
            }
            _ => c.wheel_speed,
        };
        scale(&mut frame, f);
        pointer.axis(self, frame);
        pointer.frame(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolkits_are_recognized() {
        let t = |exe: &str, near: &'static str, maps: &'static str| Toolkit::detect(Path::new(exe), |f| f == near, || maps.to_string());
        assert_eq!(t("/usr/lib/claude-desktop/claude", "icudtl.dat", "/usr/lib/libgtk-3.so.0"), Toolkit::Native);
        assert_eq!(t("/usr/lib/firefox-esr/firefox-esr", "libxul.so", "/usr/lib/libgtk-3.so.0"), Toolkit::Firefox);
        assert_eq!(t("/usr/bin/gimp", "", "x /usr/lib/libgtk-3.so.0\n"), Toolkit::Gtk3);
        assert_eq!(t("/usr/bin/nautilus", "", "x /usr/lib/libgtk-4.so.1\n"), Toolkit::Native);
        assert_eq!(t("/usr/bin/nocta-run64", "", ""), Toolkit::Notches);
        assert_eq!(t("/usr/bin/nocta-dock", "", ""), Toolkit::Steps);
        assert_eq!(t("/usr/bin/nocta-settings", "", ""), Toolkit::Pixels);
        assert_eq!(t("/usr/bin/foot", "", ""), Toolkit::Pixels);
    }

    #[test]
    fn wheel_notches_scale_too() {
        let mut f =
            AxisFrame::new(0).value(smithay::backend::input::Axis::Vertical, 15.0).v120(smithay::backend::input::Axis::Vertical, 120);
        scale(&mut f, 0.5);
        assert_eq!((f.axis.1, f.v120), (7.5, Some((0, 60))));
    }
}
