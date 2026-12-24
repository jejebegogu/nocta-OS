//! wlr-layer-shell: Flächen der Shell (Systemleiste, Dock, Launcher, Hintergrund, Sperr-Overlays).
//!
//! Die Nocta-Shell (M3) besteht aus Layer-Surfaces. Der Compositor ordnet sie ein, reserviert
//! exklusive Zonen (z. B. für die Systemleiste) und berücksichtigt diese beim Platzieren und
//! Maximieren von Fenstern.

use crate::state::Nocta;
use smithay::delegate_layer_shell;
use smithay::desktop::{layer_map_for_output, LayerSurface, WindowSurfaceType};
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::{wl_output::WlOutput, wl_surface::WlSurface};
use smithay::utils::{Logical, Point, Rectangle};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::wlr_layer::{
    Layer, LayerSurface as WlrLayerSurface, LayerSurfaceData, WlrLayerShellHandler, WlrLayerShellState,
};

impl WlrLayerShellHandler for Nocta {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.layer_shell_state
    }

    fn new_layer_surface(&mut self, surface: WlrLayerSurface, output: Option<WlOutput>, _layer: Layer, namespace: String) {
        // Ohne Wunschausgang (Starter, Mitteilungen, Kontrollzentrum): Bildschirm mit dem Mauszeiger
        let output = output.as_ref().and_then(Output::from_resource).or_else(|| self.active_output());
        let Some(output) = output else {
            tracing::warn!("Layer-Surface ohne Ausgang – geschlossen");
            surface.send_close();
            return;
        };
        let mut map = layer_map_for_output(&output);
        if let Err(e) = map.map_layer(&LayerSurface::new(surface, namespace)) {
            tracing::warn!("Layer-Surface konnte nicht eingeordnet werden: {e}");
        }
    }

    fn layer_destroyed(&mut self, surface: WlrLayerSurface) {
        for output in self.space.outputs().cloned().collect::<Vec<_>>() {
            let mut map = layer_map_for_output(&output);
            let found = map.layers().find(|l| l.layer_surface() == &surface).cloned();
            if let Some(layer) = found {
                map.unmap_layer(&layer);
            }
        }
        // Hatte die Fläche den Tastaturfokus (Launcher), geht er an das oberste Fenster zurück.
        let kb = self.seat.get_keyboard().unwrap();
        if !self.is_locked() && (kb.current_focus().as_ref() == Some(surface.wl_surface()) || kb.current_focus().is_none()) {
            let serial = smithay::utils::SERIAL_COUNTER.next_serial();
            match self.space.elements().last().cloned() {
                Some(top) => self.focus_window(&top, serial),
                None => kb.set_focus(self, None, serial),
            }
        }
        self.needs_redraw = true;
    }
}
delegate_layer_shell!(Nocta);

impl Nocta {
    /// Nach einem Commit: Layer neu anordnen und die erste Konfiguration senden.
    pub fn handle_layer_commit(&mut self, surface: &WlSurface) -> bool {
        let Some(output) = self
            .space
            .outputs()
            .find(|o| layer_map_for_output(o).layer_for_surface(surface, WindowSurfaceType::TOPLEVEL).is_some())
            .cloned()
        else {
            return false;
        };
        let initial_sent = with_states(surface, |s| {
            s.data_map.get::<LayerSurfaceData>().map(|d| d.lock().unwrap().initial_configure_sent).unwrap_or(true)
        });
        let mut map = layer_map_for_output(&output);
        map.arrange();
        if !initial_sent {
            if let Some(layer) = map.layer_for_surface(surface, WindowSurfaceType::TOPLEVEL) {
                layer.layer_surface().send_configure();
            }
        }
        // Exklusive Tastatur (Launcher, Sperrbildschirm): Fokus an die Fläche, sobald sie sichtbar ist.
        let exclusive = map.layer_for_surface(surface, WindowSurfaceType::TOPLEVEL).is_some_and(|l| {
            l.cached_state().keyboard_interactivity == smithay::wayland::shell::wlr_layer::KeyboardInteractivity::Exclusive
                && matches!(l.layer(), Layer::Top | Layer::Overlay)
        });
        // Fläche bleibt offen, braucht die Tastatur aber nicht mehr (Insel klappt zu)
        let released = map
            .layer_for_surface(surface, WindowSurfaceType::TOPLEVEL)
            .is_some_and(|l| l.cached_state().keyboard_interactivity == smithay::wayland::shell::wlr_layer::KeyboardInteractivity::None);
        drop(map);
        if exclusive && !self.is_locked() {
            let kb = self.seat.get_keyboard().unwrap();
            if kb.current_focus().as_ref() != Some(surface) {
                kb.set_focus(self, Some(surface.clone()), smithay::utils::SERIAL_COUNTER.next_serial());
            }
        } else if released && !self.is_locked() {
            let kb = self.seat.get_keyboard().unwrap();
            if kb.current_focus().as_ref() == Some(surface) {
                let serial = smithay::utils::SERIAL_COUNTER.next_serial();
                match self.space.elements().last().cloned() {
                    Some(top) => self.focus_window(&top, serial),
                    None => kb.set_focus(self, None, serial),
                }
            }
        }
        self.needs_redraw = true;
        true
    }

    /// Shell-Fläche mit diesem Namensraum schließen; `true`, wenn es eine gab.
    pub fn close_layer(&mut self, namespace: &str) -> bool {
        let mut found = false;
        for output in self.space.outputs() {
            let map = layer_map_for_output(output);
            for l in map.layers().filter(|l| l.namespace() == namespace) {
                l.layer_surface().send_close();
                found = true;
            }
        }
        found
    }

    /// Fläche unter den Fenstern (Desktop-Widget), die auf Klick die Tastatur haben will
    pub fn desktop_focus_under(&self, pos: Point<f64, Logical>) -> Option<WlSurface> {
        use smithay::wayland::shell::wlr_layer::KeyboardInteractivity;
        let (s, _) = self.layer_surface_under(pos, &[Layer::Bottom, Layer::Background])?;
        self.space.outputs().find_map(|o| {
            let map = layer_map_for_output(o);
            let l = map.layer_for_surface(&s, WindowSurfaceType::ALL)?;
            (l.cached_state().keyboard_interactivity != KeyboardInteractivity::None).then(|| l.wl_surface().clone())
        })
    }

    /// Auswahl fürs Bildschirmfoto unter einem Punkt (freeze.rs)
    pub fn selection_under(&self, pos: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        let output = self.space.outputs().find(|o| self.space.output_geometry(o).is_some_and(|g| g.to_f64().contains(pos)))?;
        let og = self.space.output_geometry(output)?;
        let map = layer_map_for_output(output);
        let hit = map.layers().rev().filter(|l| crate::freeze::is_selection(l)).find_map(|l| {
            let loc = map.layer_geometry(l)?.loc + og.loc;
            let (s, p) = l.surface_under(pos - loc.to_f64(), WindowSurfaceType::ALL)?;
            Some((s, (p + loc).to_f64()))
        });
        hit
    }

    /// Nutzbarer Bereich eines Ausgangs (ohne exklusive Zonen der Shell) in Space-Koordinaten.
    pub fn usable_area(&self, output: &Output) -> Option<Rectangle<i32, Logical>> {
        let geo = self.space.output_geometry(output)?;
        let mut zone = layer_map_for_output(output).non_exclusive_zone();
        zone.loc += geo.loc;
        // Bildschirmtastatur: Fenster bekommen nur den Platz darüber
        if let Some(r) = self.osk_rect().filter(|r| !self.is_locked() && geo.overlaps(*r)) {
            zone.size.h = zone.size.h.min((r.loc.y - zone.loc.y).max(1));
        }
        Some(zone)
    }

    /// Layer-Surface unter einem Punkt auf den gegebenen Ebenen (oberste zuerst).
    pub fn layer_surface_under(&self, pos: Point<f64, Logical>, layers: &[Layer]) -> Option<(WlSurface, Point<f64, Logical>)> {
        let output = self.space.outputs().find(|o| self.space.output_geometry(o).is_some_and(|g| g.to_f64().contains(pos)))?;
        let og = self.space.output_geometry(output)?;
        let map = layer_map_for_output(output);
        let local_out = pos - og.loc.to_f64();
        for &layer in layers {
            // Alle Flächen der Ebene, oberste (zuletzt geöffnete) zuerst. Eine Fläche mit kleinerem
            // Eingabebereich (z. B. die Insel) lässt Klicks daneben auf die Fläche darunter durch.
            for l in map.layers_on(layer).rev() {
                let Some(lg) = map.layer_geometry(l) else { continue };
                if let Some((s, p)) = l.surface_under(local_out - lg.loc.to_f64(), WindowSurfaceType::ALL) {
                    return Some((s, (p + lg.loc + og.loc).to_f64()));
                }
            }
        }
        None
    }
}
