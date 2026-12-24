//! Bildschirme an- und abstecken im laufenden Betrieb (D-046). Backend-unabhängig: DRM meldet
//! Änderungen über udev (drm.rs), headless simuliert sie per IPC `{"cmd":"hotplug"}` für Tests.
//!
//! Neuer Bildschirm: rechts an die vorhandenen, danach gilt die gespeicherte Anordnung
//! (outputs.rs). Entfernter Bildschirm: seine Fenster ziehen auf den Hauptbildschirm (relative
//! Lage bleibt, maximierte bleiben maximiert, Vollbild bleibt Vollbild), minimierte Fenster
//! ebenso, der Zeiger springt auf den Hauptbildschirm.

use crate::decorations;
use crate::state::Nocta;
use smithay::output::Output;
use smithay::utils::{Logical, Point, Rectangle};

/// So lange bleibt ein abgemeldeter Bildschirm für Programme noch gültig
const GLOBAL_GRACE: std::time::Duration = std::time::Duration::from_secs(30);

impl Nocta {
    /// `wl_output` eines Bildschirms zurückziehen. Sofort löschen darf man ihn nicht: Hat ein Programm
    /// die Ankündigung schon gelesen und bindet ihn gerade, beendet libwayland die ganze Verbindung
    /// („Invalid binding“). Beim Aufwachen melden sich DisplayPort-Monitore in Sekundenbruchteilen
    /// ab und wieder an; daran starben Dock und Leiste.
    pub fn retire_output_global(&mut self, global: smithay::reexports::wayland_server::backend::GlobalId) {
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        self.display_handle.disable_global::<Nocta>(global.clone());
        let later = self.loop_handle.insert_source(Timer::from_duration(GLOBAL_GRACE), move |_, _, state: &mut Nocta| {
            state.display_handle.remove_global::<Nocta>(global.clone());
            TimeoutAction::Drop
        });
        if let Err(e) = later {
            tracing::warn!("Bildschirm-Global bleibt stehen: {e}");
        }
    }

    /// x-Position rechts neben allen Bildschirmen
    pub fn right_edge(&self) -> i32 {
        self.space.outputs().filter_map(|o| self.space.output_geometry(o)).map(|g| g.loc.x + g.size.w).max().unwrap_or(0)
    }

    /// Ein Bildschirm ist dazugekommen (schon im Space). Gespeicherte Anordnung anwenden.
    pub fn output_added(&mut self, output: &Output) {
        tracing::info!(output = %output.name(), "Bildschirm angeschlossen");
        crate::outputs::apply_saved(self);
        self.needs_redraw = true;
    }

    /// Ein Bildschirm verschwindet. Vor dem Entfernen aus dem Space aufrufen; nimmt ihn heraus.
    pub fn output_removed(&mut self, output: &Output) {
        tracing::info!(output = %output.name(), "Bildschirm abgesteckt");
        let Some(from) = self.space.output_geometry(output) else {
            self.space.unmap_output(output);
            return;
        };
        // Fenster auf diesem Bildschirm: Zustand merken und zurücknehmen
        let windows: Vec<_> = self.space.elements().filter(|w| self.output_of_window(w).as_ref() == Some(output)).cloned().collect();
        let mut states = Vec::new();
        for w in &windows {
            let full = decorations::is_fullscreen(w);
            let max = decorations::is_maximized(w);
            if full {
                self.set_fullscreen(w, false, None);
            }
            if max {
                self.set_maximized(w, false);
            }
            states.push((w.clone(), full, max));
        }
        self.space.unmap_output(output);
        let Some(to) = self.primary_output().and_then(|o| self.space.output_geometry(&o)) else { return };
        for (w, full, max) in states {
            let Some(loc) = self.space.element_location(&w) else { continue };
            let new = map_point(loc, w.geometry().size.w, w.geometry().size.h, from, to);
            self.relocate(&w, new);
            if let Some(x) = w.x11_surface() {
                let _ = x.configure(Rectangle::new(new, x.geometry().size));
            }
            if max {
                self.set_maximized(&w, true);
            }
            if full {
                self.set_fullscreen(&w, true, self.primary_output());
            }
        }
        for (w, loc) in self.minimized.iter_mut() {
            if from.contains(*loc) {
                *loc = map_point(*loc, w.geometry().size.w, w.geometry().size.h, from, to);
            }
        }
        if from.to_f64().contains(self.pointer_location) || self.output_at(self.pointer_location).is_none() {
            self.pointer_location = (to.loc + Point::from((to.size.w / 2, to.size.h / 2))).to_f64();
        }
        self.needs_redraw = true;
    }
}

/// Lage von einem Bildschirm auf einen anderen übertragen (anteilig, ganz sichtbar, Titelleiste
/// unterhalb der Oberkante)
pub fn map_point(
    loc: Point<i32, Logical>,
    w: i32,
    h: i32,
    from: Rectangle<i32, Logical>,
    to: Rectangle<i32, Logical>,
) -> Point<i32, Logical> {
    let fx = (loc.x - from.loc.x) as f64 / from.size.w.max(1) as f64;
    let fy = (loc.y - from.loc.y) as f64 / from.size.h.max(1) as f64;
    let tb = decorations::titlebar_height();
    let nx = (to.loc.x + (fx * to.size.w as f64) as i32).clamp(to.loc.x, (to.loc.x + to.size.w - w).max(to.loc.x));
    let ny = (to.loc.y + (fy * to.size.h as f64) as i32).clamp(to.loc.y + tb, (to.loc.y + to.size.h - h).max(to.loc.y + tb));
    (nx, ny).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_keeps_relative_place_and_stays_visible() {
        let from = Rectangle::new((1920, 0).into(), (2560, 1440).into());
        let to = Rectangle::new((0, 0).into(), (1920, 1080).into());
        // Obere linke Ecke anteilig: 1080/2560 der Breite, 570/1440 der Höhe
        let p = map_point((1920 + 1080, 570).into(), 400, 300, from, to);
        assert_eq!((p.x, p.y), (810, 427));
        // Großes Fenster unten rechts: bleibt ganz sichtbar
        let p = map_point((1920 + 2000, 1200).into(), 1000, 800, from, to);
        assert!(p.x + 1000 <= 1920 && p.y + 800 <= 1080, "{p:?}");
    }
}
