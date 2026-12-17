//! Bildschirmskalierung (HiDPI, KI-COMP-006).
//!
//! Skalierung 1–3 für alle Ausgänge, ganzzahlig oder in Viertelschritten (1,25 / 1,5 / 1,75 /
//! 2,5). Gebrochene Werte bekommen Clients über wp_fractional_scale_v1; Clients ohne das
//! Protokoll rendern mit aufgerundeter Ganzzahl und werden verkleinert. Quelle beim Start: `NOCTA_SCALE` (Tests),
//! sonst `~/.config/nocta/display` (Zeile `scale=N`), sonst 1. Zur Laufzeit setzt die IPC
//! `set_scale` (Einstellungen → Anzeige über nocta-ctl) den Wert sofort und speichert ihn.
//! Chrom und Glas werden in Gerätepixeln gerastert (decorations::raster_scale).

use crate::state::Nocta;
use smithay::desktop::layer_map_for_output;
use smithay::output::{Output, Scale};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::{with_surface_tree_downward, TraversalAction};
use std::path::PathBuf;

/// Erlaubte Werte (Viertel: exakt als f64 darstellbar, keine Rundungsfehler bei Pixeln)
pub const STEPS: [f64; 7] = [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];

fn valid(s: f64) -> bool {
    STEPS.iter().any(|v| (v - s).abs() < 1e-6)
}

/// Smithay-Skalierung zu einem Wert
pub fn to_scale(s: f64) -> Scale {
    if s.fract() == 0.0 {
        Scale::Integer(s as i32)
    } else {
        Scale::Fractional(s)
    }
}

/// Aktuelle Skalierung (erster Ausgang)
pub fn current(state: &Nocta) -> f64 {
    state.space.outputs().next().map(|o| o.current_scale().fractional_scale()).unwrap_or(1.0)
}

/// Einer Oberfläche (samt Unteroberflächen) die bevorzugte Skalierung mitteilen.
pub fn announce(surface: &WlSurface, scale: f64) {
    let int = scale.ceil() as i32;
    with_surface_tree_downward(
        surface,
        (),
        |_, _, _| TraversalAction::DoChildren(()),
        |s, data, _| {
            smithay::wayland::compositor::send_surface_state(s, data, int, smithay::utils::Transform::Normal);
            smithay::wayland::fractional_scale::with_fractional_scale(data, |fs| fs.set_preferred_scale(scale));
        },
        |_, _, _| true,
    );
}

fn config_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("nocta").join("display"))
}

fn parse(text: &str) -> Option<f64> {
    text.lines().filter_map(|l| l.trim().strip_prefix("scale=")).filter_map(|v| v.trim().replace(',', ".").parse().ok()).find(|s| valid(*s))
}

/// Skalierung für neue Ausgänge.
pub fn configured_scale() -> f64 {
    if let Some(s) = std::env::var("NOCTA_SCALE").ok().and_then(|v| v.parse().ok()).filter(|s| valid(*s)) {
        return s;
    }
    config_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| parse(&t)).unwrap_or(1.0)
}

fn save(scale: f64) -> std::io::Result<()> {
    let Some(p) = config_path() else { return Ok(()) };
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(p, format!("scale={scale}\n"))
}

/// Skalierung beim Anlegen eines Ausgangs (None = 1, unverändert)
pub fn initial() -> Option<Scale> {
    let s = configured_scale();
    (s != 1.0).then(|| to_scale(s))
}

impl Nocta {
    /// Skalierung aller Ausgänge ändern: Ausgänge neu anordnen, Shell-Flächen und maximierte
    /// Fenster an die neue logische Größe anpassen, Wert speichern.
    pub fn set_scale(&mut self, scale: f64) -> Result<(), String> {
        if !valid(scale) {
            return Err(format!("Skalierung {scale} nicht erlaubt (erlaubt: {STEPS:?})"));
        }
        let outputs: Vec<Output> = self.space.outputs().cloned().collect();
        let mut x = 0;
        use crate::watchdog::{stage, Stage};
        for o in &outputs {
            stage(Stage::ScaleOutputs);
            o.change_current_state(None, None, Some(to_scale(scale)), None);
            self.space.map_output(o, (x, 0));
            let w = o.current_mode().map(|m| m.size.w).unwrap_or(0);
            x += (w as f64 / scale).round() as i32;
            stage(Stage::ScaleLayers);
            layer_map_for_output(o).arrange();
            for l in layer_map_for_output(o).layers() {
                announce(l.wl_surface(), scale);
                l.layer_surface().send_pending_configure();
            }
        }
        // Maximierte Fenster auf den neuen nutzbaren Bereich bringen, andere in den Bildschirm holen
        stage(Stage::ScaleWindows);
        let windows: Vec<_> = self.space.elements().cloned().collect();
        for w in windows {
            if crate::decorations::is_maximized(&w) {
                // Wiederherstellungsgröße bleibt erhalten: nur die maximierte Größe neu setzen
                self.set_maximized(&w, true);
            } else if let (Some(loc), Some(out)) = (self.space.element_location(&w), self.output_of_window(&w)) {
                if let Some(area) = self.usable_area(&out) {
                    let top = area.loc.y + crate::decorations::titlebar_height();
                    // Passt das Fenster nicht mehr in den Bereich, um den Überstand verkleinern
                    // (der Client zeichnet in der neuen Größe nach; Position gilt für die neue Größe)
                    let mut size = w.geometry().size;
                    let (max_w, max_h) = (area.size.w, area.loc.y + area.size.h - top);
                    if size.w > max_w || size.h > max_h {
                        size = (size.w.min(max_w), size.h.min(max_h)).into();
                        if let Some(t) = w.toplevel() {
                            t.with_pending_state(|s| s.size = Some(size));
                        }
                    }
                    let nx = loc.x.clamp(area.loc.x, (area.loc.x + area.size.w - size.w).max(area.loc.x));
                    // Obergrenze nie unter der Untergrenze: ein Fenster, das höher als der Bereich ist,
                    // ließ clamp sonst abstürzen (min > max, VM-Lauf zu 7202b7c, set_scale 2 unter DRM)
                    let ny = loc.y.clamp(top, (area.loc.y + area.size.h - size.h).max(top));
                    self.space.map_element(w.clone(), (nx, ny), false);
                }
            }
            if let Some(t) = w.toplevel() {
                announce(t.wl_surface(), scale);
                t.send_pending_configure();
            }
        }
        // Hintergrundbild mit neuer Pufferskalierung erzeugen
        *self.wallpaper.borrow_mut() = None;
        self.space.refresh();
        self.needs_redraw = true;
        stage(Stage::ScaleSave);
        save(scale).map_err(|e| format!("Skalierung gesetzt, aber nicht gespeichert: {e}"))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_scale_line() {
        assert_eq!(super::parse("# Nocta\nscale=2\n"), Some(2.0));
        assert_eq!(super::parse("scale=1,5"), Some(1.5));
        assert_eq!(super::parse("scale=1.3"), None);
        assert_eq!(super::parse("scale=9"), None);
        assert_eq!(super::parse(""), None);
    }
}
