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

/// Dock-Symbole je app_id, relativ zur Dock-Fläche
pub type DockIcons = std::collections::HashMap<String, Rectangle<f64, Logical>>;

impl WlrLayerShellHandler for Nocta {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.layer_shell_state
    }

    fn new_layer_surface(&mut self, surface: WlrLayerSurface, output: Option<WlOutput>, _layer: Layer, namespace: String) {
        // Ohne Wunschausgang (Starter, Mitteilungen, Kontrollzentrum): Bildschirm mit dem Mauszeiger
        // Der gewünschte kann gerade abgesteckt sein: dann schließen, die Shell richtet sich neu ein
        let output = match output {
            Some(o) => Output::from_resource(&o).filter(|o| self.space.outputs().any(|x| x == o)),
            None => self.active_output(),
        };
        let Some(output) = output else {
            tracing::warn!("Layer-Surface ohne Ausgang – geschlossen");
            surface.send_close();
            return;
        };
        crate::display::announce_layer(surface.wl_surface(), &namespace, output.current_scale().fractional_scale());
        let mut map = layer_map_for_output(&output);
        let bar = namespace == "nocta-panel";
        if let Err(e) = map.map_layer(&LayerSurface::new(surface, namespace)) {
            tracing::warn!("Layer-Surface konnte nicht eingeordnet werden: {e}");
        }
        // Platz wird in Reihenfolge der Flächen vergeben. Die Leiste geht über die ganze Breite,
        // auch wenn das Dock an der Seite schneller gestartet ist: seinen Platzhalter dahinter setzen.
        if bar {
            for edge in map.layers().filter(|l| l.namespace() == "nocta-dock-edge").cloned().collect::<Vec<_>>() {
                map.unmap_layer(&edge);
                let _ = map.map_layer(&edge);
            }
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
            match self.top_window() {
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
        let zone = map.non_exclusive_zone();
        map.arrange();
        let zone_changed = map.non_exclusive_zone() != zone;
        if !initial_sent {
            if let Some(layer) = map.layer_for_surface(surface, WindowSurfaceType::TOPLEVEL) {
                layer.layer_surface().send_configure();
            }
        }
        // Exklusive Tastatur (Launcher, Sperrbildschirm): Fokus an die Fläche, sobald sie sichtbar ist.
        // Unter den Fenstern nur für die Dateien auf dem Desktop, solange dort ein Name getippt wird.
        let exclusive = map.layer_for_surface(surface, WindowSurfaceType::TOPLEVEL).is_some_and(|l| {
            l.cached_state().keyboard_interactivity == smithay::wayland::shell::wlr_layer::KeyboardInteractivity::Exclusive
                && (matches!(l.layer(), Layer::Top | Layer::Overlay) || l.namespace() == "nocta-files")
        });
        // Fläche bleibt offen, braucht die Tastatur aber nicht mehr (Insel klappt zu)
        let released = map
            .layer_for_surface(surface, WindowSurfaceType::TOPLEVEL)
            .is_some_and(|l| l.cached_state().keyboard_interactivity == smithay::wayland::shell::wlr_layer::KeyboardInteractivity::None);
        let start_menu =
            exclusive && map.layer_for_surface(surface, WindowSurfaceType::TOPLEVEL).is_some_and(|l| l.namespace() == "nocta-launcher");
        drop(map);
        if zone_changed {
            self.refit_windows(&output);
        }
        if exclusive && !self.is_locked() {
            let kb = self.seat.get_keyboard().unwrap();
            if kb.current_focus().as_ref() != Some(surface) {
                kb.set_focus(self, Some(surface.clone()), smithay::utils::SERIAL_COUNTER.next_serial());
            }
            if start_menu {
                // Ein Spiel hält den Zeiger vielleicht fest
                if let Some(focus) = self.seat.get_pointer().and_then(|p| p.current_focus()) {
                    self.release_constraint(&focus);
                }
                self.release_start_keys();
            }
        } else if released && !self.is_locked() {
            let kb = self.seat.get_keyboard().unwrap();
            if kb.current_focus().as_ref() == Some(surface) {
                let serial = smithay::utils::SERIAL_COUNTER.next_serial();
                match self.top_window() {
                    Some(top) => self.focus_window(&top, serial),
                    None => kb.set_focus(self, None, serial),
                }
            }
        }
        self.needs_redraw = true;
        true
    }

    /// Der freie Bereich hat sich geändert (Dock größer, woanders oder versteckt): maximierte und
    /// eingerastete Fenster darauf nachziehen.
    pub fn refit_windows(&mut self, output: &Output) {
        let Some(area) = self.usable_area(output) else { return };
        for w in self.space.elements().cloned().collect::<Vec<_>>() {
            let Some(loc) = self.space.element_location(&w) else { continue };
            let slot = crate::decorations::WindowData::get(&w).snapped.get();
            let maximized = crate::decorations::is_maximized(&w);
            let fits = crate::decorations::is_fullscreen(&w)
                || !(maximized || slot.is_some())
                || self.output_of_window(&w).as_ref() != Some(output);
            if fits {
                continue;
            }
            if let Some(t) = w.toplevel() {
                // Maximiert = eingerastet auf die ganze Fläche (gleicher Rand)
                let r = crate::snap::zone_rect(area, if maximized { (0.0, 0.0, 1.0, 1.0) } else { slot.unwrap().fraction() });
                let tb = crate::decorations::frame_top(&w);
                let from = crate::decorations::visual_rect(&w, loc);
                t.with_pending_state(|s| s.size = Some((r.size.w, r.size.h - tb).into()));
                t.send_pending_configure();
                let to: Point<i32, Logical> = (r.loc.x, r.loc.y + tb).into();
                self.relocate(&w, to);
                let to = crate::decorations::visual_rect(&w, to);
                crate::decorations::WindowData::get(&w).anim.start(crate::anim::Kind::Resize { from, to });
            } else {
                self.set_maximized(&w, true);
            }
        }
    }

    /// Mitte des Symbols von `app` im Dock auf diesem Bildschirm. Ist das Dock gerade versteckt,
    /// die nächste Stelle am Bildschirmrand.
    pub fn dock_icon_on(&self, output: &Output, app: &str) -> Option<Point<f64, Logical>> {
        let r = self.dock_icons.get(&output.name())?.get(app)?;
        let screen = self.space.output_geometry(output)?.to_f64();
        let map = layer_map_for_output(output);
        let dock = map.layers().find(|l| l.namespace() == "nocta-dock")?;
        let at = map.layer_geometry(dock)?.loc.to_f64() + r.loc + Point::from((r.size.w / 2.0, r.size.h / 2.0));
        let inside = |v: f64, max: f64| v.clamp(0.0, max);
        Some(screen.loc + Point::from((inside(at.x, screen.size.w), inside(at.y, screen.size.h))))
    }

    /// Ist das Startmenü gerade offen?
    pub fn start_menu_open(&self) -> bool {
        self.space.outputs().any(|o| layer_map_for_output(o).layers().any(|l| l.namespace() == "nocta-launcher"))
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
