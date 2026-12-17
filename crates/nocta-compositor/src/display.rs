//! Bildschirmskalierung (HiDPI, KI-COMP-006).
//!
//! Ganzzahlige Skalierung 1–3 für alle Ausgänge. Quelle beim Start: `NOCTA_SCALE` (Tests),
//! sonst `~/.config/nocta/display` (Zeile `scale=N`), sonst 1. Zur Laufzeit setzt die IPC
//! `set_scale` (Einstellungen → Anzeige über nocta-ctl) den Wert sofort und speichert ihn.
//! Chrom und Glas werden in Gerätepixeln gerastert (decorations::raster_scale).

use crate::state::Nocta;
use smithay::desktop::layer_map_for_output;
use smithay::output::{Output, Scale};
use std::path::PathBuf;

pub const MIN: i32 = 1;
pub const MAX: i32 = 3;

fn config_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("nocta").join("display"))
}

fn parse(text: &str) -> Option<i32> {
    text.lines().filter_map(|l| l.trim().strip_prefix("scale=")).filter_map(|v| v.trim().parse().ok()).find(|s| (MIN..=MAX).contains(s))
}

/// Skalierung für neue Ausgänge.
pub fn configured_scale() -> i32 {
    if let Some(s) = std::env::var("NOCTA_SCALE").ok().and_then(|v| v.parse().ok()).filter(|s| (MIN..=MAX).contains(s)) {
        return s;
    }
    config_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| parse(&t)).unwrap_or(1)
}

fn save(scale: i32) -> std::io::Result<()> {
    let Some(p) = config_path() else { return Ok(()) };
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(p, format!("scale={scale}\n"))
}

/// Skalierung beim Anlegen eines Ausgangs (None = 1, unverändert)
pub fn initial() -> Option<Scale> {
    let s = configured_scale();
    (s != 1).then_some(Scale::Integer(s))
}

impl Nocta {
    /// Skalierung aller Ausgänge ändern: Ausgänge neu anordnen, Shell-Flächen und maximierte
    /// Fenster an die neue logische Größe anpassen, Wert speichern.
    pub fn set_scale(&mut self, scale: i32) -> Result<(), String> {
        if !(MIN..=MAX).contains(&scale) {
            return Err(format!("Skalierung {scale} außerhalb {MIN}–{MAX}"));
        }
        let outputs: Vec<Output> = self.space.outputs().cloned().collect();
        let mut x = 0;
        for o in &outputs {
            o.change_current_state(None, None, Some(Scale::Integer(scale)), None);
            self.space.map_output(o, (x, 0));
            let w = o.current_mode().map(|m| m.size.w).unwrap_or(0);
            x += w / scale;
            layer_map_for_output(o).arrange();
            for l in layer_map_for_output(o).layers() {
                l.layer_surface().send_pending_configure();
            }
        }
        // Maximierte Fenster auf den neuen nutzbaren Bereich bringen, andere in den Bildschirm holen
        let windows: Vec<_> = self.space.elements().cloned().collect();
        for w in windows {
            if crate::decorations::is_maximized(&w) {
                // Wiederherstellungsgröße bleibt erhalten: nur die maximierte Größe neu setzen
                self.set_maximized(&w, true);
            } else if let (Some(loc), Some(out)) = (self.space.element_location(&w), self.primary_output()) {
                if let Some(area) = self.usable_area(&out) {
                    let size = w.geometry().size;
                    let nx = loc.x.clamp(area.loc.x, (area.loc.x + area.size.w - size.w).max(area.loc.x));
                    let ny = loc
                        .y
                        .clamp(area.loc.y + crate::decorations::titlebar_height(), (area.loc.y + area.size.h - size.h).max(area.loc.y));
                    self.space.map_element(w.clone(), (nx, ny), false);
                }
            }
            if let Some(t) = w.toplevel() {
                t.send_pending_configure();
            }
        }
        // Hintergrundbild mit neuer Pufferskalierung erzeugen
        *self.wallpaper.borrow_mut() = None;
        self.space.refresh();
        self.needs_redraw = true;
        save(scale).map_err(|e| format!("Skalierung gesetzt, aber nicht gespeichert: {e}"))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_scale_line() {
        assert_eq!(super::parse("# Nocta\nscale=2\n"), Some(2));
        assert_eq!(super::parse("scale=9"), None);
        assert_eq!(super::parse(""), None);
    }
}
