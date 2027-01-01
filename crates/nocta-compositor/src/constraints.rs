//! Zeiger festhalten und einsperren (pointer-constraints-v1) und rohe Mausbewegung
//! (relative-pointer-v1). Spiele mit Mausblick (Ego-Perspektive, Strategie-Kanten-Scrollen) und
//! Xwayland (für X11-Spiele) brauchen beides: der Zeiger bleibt stehen oder im Fenster, das Spiel
//! bekommt trotzdem jede Bewegung.

use crate::state::Nocta;
use smithay::desktop::{find_popup_root_surface, Window};
use smithay::input::pointer::{CursorImageStatus, PointerHandle, RelativeMotionEvent};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point};
use smithay::wayland::compositor::get_parent;
use smithay::wayland::pointer_constraints::{with_pointer_constraint, PointerConstraint, PointerConstraintsHandler};
use smithay::wayland::seat::WaylandFocus;

/// Was mit einer relativen Mausbewegung geschieht.
pub enum Motion {
    /// Normal bewegen (keine oder keine aktive Einschränkung)
    Free,
    /// Zeiger steht (festgehalten) oder würde das erlaubte Gebiet verlassen
    Hold,
}

/// Zeiger-Fokusfläche und deren Ursprung (globale Koordinaten).
fn focus_surface(state: &Nocta, pointer: &PointerHandle<Nocta>) -> Option<(WlSurface, Point<f64, Logical>)> {
    let focus = pointer.current_focus()?;
    let surface = focus.wl_surface()?.into_owned();
    // Ursprung aus der Trefferprüfung an der aktuellen Position (gleiche Rechnung wie für die Eingabe)
    let (s, origin) = state.surface_under(pointer.current_location())?;
    (s == surface).then_some((surface, origin))
}

/// Ob `pos` (global) im erlaubten Gebiet einer eingesperrten Fläche liegt.
fn inside(
    state: &Nocta,
    surface: &WlSurface,
    origin: Point<f64, Logical>,
    region: Option<&smithay::wayland::compositor::RegionAttributes>,
    pos: Point<f64, Logical>,
) -> bool {
    match state.surface_under(pos) {
        Some((s, _)) if &s == surface => {}
        _ => return false,
    }
    match region {
        None => true,
        Some(r) => r.contains((pos - origin).to_i32_floor()),
    }
}

impl Nocta {
    /// Rohe Bewegung an die Fokus-App melden und prüfen, ob sich der Zeiger bewegen darf.
    pub fn constrain_motion(
        &mut self,
        delta: Point<f64, Logical>,
        delta_unaccel: Point<f64, Logical>,
        utime: u64,
        target: Point<f64, Logical>,
    ) -> Motion {
        let pointer = self.seat.get_pointer().unwrap();
        // Ein verlassenes Spiel soll nicht mitdrehen, während die Maus von ihm wegwandert
        if !self.pointer_left_game() {
            let under = self.surface_under(self.pointer_location);
            pointer.relative_motion(self, under, &RelativeMotionEvent { delta, delta_unaccel, utime });
        }

        let Some((surface, origin)) = focus_surface(self, &pointer) else {
            return Motion::Free;
        };
        // Egal auf welchem Weg der Fokus gewechselt hat: ohne ihn hält niemand die Maus
        if !self.may_hold_pointer(&surface) {
            self.release_constraint(&surface);
            return Motion::Free;
        }
        let verdict = with_pointer_constraint(&surface, &pointer, |c| {
            let c = c.filter(|c| c.is_active())?;
            match &*c {
                PointerConstraint::Locked(_) => Some(None),
                PointerConstraint::Confined(cf) => Some(Some(cf.region().cloned())),
            }
        });
        match verdict {
            None => Motion::Free,
            Some(None) => Motion::Hold,
            Some(Some(region)) => {
                if inside(self, &surface, origin, region.as_ref(), target) {
                    Motion::Free
                } else {
                    Motion::Hold
                }
            }
        }
    }

    /// Nach jeder Zeigerbewegung: eine wartende Einschränkung der Fläche unter dem Zeiger
    /// einschalten (das Protokoll verlangt, dass sie erst greift, wenn der Zeiger drin ist).
    pub fn maybe_activate_constraint(&mut self) {
        let pointer = self.seat.get_pointer().unwrap();
        let Some((surface, origin)) = focus_surface(self, &pointer) else {
            return;
        };
        if !self.may_hold_pointer(&surface) {
            return;
        }
        let pos = self.pointer_location;
        let region_ok = with_pointer_constraint(&surface, &pointer, |c| {
            let c = c?;
            if c.is_active() {
                return None;
            }
            Some(c.region().cloned())
        });
        if let Some(region) = region_ok {
            if inside(self, &surface, origin, region.as_ref(), pos) {
                with_pointer_constraint(&surface, &pointer, |c| {
                    if let Some(c) = c {
                        c.activate();
                    }
                });
                self.pointer_freed = None;
            }
        }
    }

    /// Die Einschränkung einer Fläche aufheben, die den Zeigerfokus verliert (Fensterwechsel,
    /// Alt+Tab, Super-Taste): sonst bliebe die Maus im Spiel gefangen.
    pub fn release_constraint(&mut self, surface: &WlSurface) {
        let pointer = self.seat.get_pointer().unwrap();
        let was_active = with_pointer_constraint(surface, &pointer, |c| match c {
            Some(c) if c.is_active() => {
                c.deactivate();
                true
            }
            _ => false,
        });
        if was_active {
            self.pointer_freed = Some((surface.clone(), self.pointer_location));
            self.needs_redraw = true;
        }
    }

    /// Hält gerade ein Programm die Maus fest oder eingesperrt (für IPC und Tests)?
    pub fn pointer_held(&self) -> bool {
        let Some(pointer) = self.seat.get_pointer() else { return false };
        let Some(focus) = pointer.current_focus() else { return false };
        with_pointer_constraint(&focus, &pointer, |c| c.is_some_and(|c| c.is_active()))
    }

    /// Darf diese Fläche die Maus halten? Nur mit Tastaturfokus: Sonst finge die nächste Bewegung
    /// über einem Spiel, das man mit Alt+Tab verlassen hat, die Maus gleich wieder ein. Umschalter,
    /// Startmenü samt Dock und die Nachfrage zum hängenden Spiel brauchen sie ebenfalls frei.
    fn may_hold_pointer(&self, surface: &WlSurface) -> bool {
        if self.hang_showing() || self.start_menu_open() || self.switcher.is_some() || self.carousel.is_some() {
            return false;
        }
        let (Some(w), Some(focused)) = (self.window_of_tree(surface), self.focused_window()) else { return false };
        // Menüs und Einblendungen von X11-Programmen bekommen nie selbst den Fokus
        w == focused || (w.x11_surface().is_some_and(|x| x.is_override_redirect()) && focused.x11_surface().is_some())
    }

    /// Fenster, zu dem eine Fläche gehört, auch über Unterflächen und Popups
    fn window_of_tree(&self, surface: &WlSurface) -> Option<Window> {
        let mut root = surface.clone();
        while let Some(p) = get_parent(&root) {
            root = p;
        }
        self.window_for_surface(&root).or_else(|| {
            let popup = self.popups.find_popup(&root)?;
            self.window_for_surface(&find_popup_root_surface(&popup).ok()?)
        })
    }

    /// Steht der Zeiger noch über dem Spiel, dem er gerade abgenommen wurde?
    fn pointer_left_game(&self) -> bool {
        let Some((freed, _)) = &self.pointer_freed else { return false };
        self.seat.get_pointer().and_then(|p| p.current_focus()).as_ref() == Some(freed) && !self.may_hold_pointer(freed)
    }

    /// Spiele blenden den Zeiger aus. Ist die Maus frei, muss man sie trotzdem sehen.
    pub fn freed_wants_arrow(&self) -> bool {
        matches!(self.cursor_status, CursorImageStatus::Hidden) && self.pointer_left_game()
    }

    /// Alt+Tab geht auf: Maus frei, damit man auch in den Umschalter klicken kann.
    pub fn free_pointer_for_switcher(&mut self) {
        // Ein Spiel, das die Maus diesmal gar nicht hält, bekommt sie beim Zurückwechseln nicht geschenkt
        if self.freed_window().is_some_and(|w| self.focused_window() == Some(w)) {
            self.pointer_freed = None;
        }
        if let Some(focus) = self.seat.get_pointer().and_then(|p| p.current_focus()) {
            self.release_constraint(&focus);
        }
    }

    /// Der Umschalter ist zu: Zeigerfokus an das, was jetzt unter der Maus liegt. Geht es zurück in
    /// das Spiel, das sie hielt, springt sie dorthin, wo sie war; sonst bliebe sie auf dem anderen
    /// Bildschirm und das Spiel könnte sie nicht wieder fangen.
    pub fn settle_pointer_after_switch(&mut self) {
        let mut pos = self.pointer_location;
        if let (Some(game), Some((_, back))) = (self.freed_window(), self.pointer_freed.clone()) {
            let over = |p| self.surface_under(p).and_then(|(s, _)| self.window_of_tree(&s)).as_ref() == Some(&game);
            if self.focused_window().as_ref() == Some(&game) && !over(pos) && over(back) {
                pos = back;
            }
        }
        let time = self.start_time.elapsed().as_millis() as u32;
        self.pointer_moved(pos, time);
    }

    fn freed_window(&self) -> Option<Window> {
        self.window_of_tree(&self.pointer_freed.as_ref()?.0)
    }
}

impl PointerConstraintsHandler for Nocta {
    fn new_constraint(&mut self, _surface: &WlSurface, _pointer: &PointerHandle<Self>) {
        self.maybe_activate_constraint();
    }

    fn cursor_position_hint(&mut self, surface: &WlSurface, pointer: &PointerHandle<Self>, location: Point<f64, Logical>) {
        // Beim Loslassen soll der Zeiger dort auftauchen, wo das Spiel ihn zuletzt gezeichnet hat.
        let active = with_pointer_constraint(surface, pointer, |c| c.is_some_and(|c| c.is_active()));
        if !active {
            return;
        }
        if let Some((_, origin)) = focus_surface(self, pointer) {
            let pos = origin + location;
            self.pointer_location = pos;
            pointer.set_location(pos);
            self.needs_redraw = true;
        }
    }
}
smithay::delegate_pointer_constraints!(Nocta);
smithay::delegate_relative_pointer!(Nocta);
