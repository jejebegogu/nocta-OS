//! Zeiger festhalten und einsperren (pointer-constraints-v1) und rohe Mausbewegung
//! (relative-pointer-v1). Spiele mit Mausblick (Ego-Perspektive, Strategie-Kanten-Scrollen) und
//! Xwayland (für X11-Spiele) brauchen beides: der Zeiger bleibt stehen oder im Fenster, das Spiel
//! bekommt trotzdem jede Bewegung.

use crate::state::Nocta;
use smithay::input::pointer::{PointerHandle, RelativeMotionEvent};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point};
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
        let under = self.surface_under(self.pointer_location);
        pointer.relative_motion(self, under, &RelativeMotionEvent { delta, delta_unaccel, utime });

        let Some((surface, origin)) = focus_surface(self, &pointer) else {
            return Motion::Free;
        };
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
        // Die Nachfrage zum hängenden Spiel, Startmenü und Dock müssen mit der Maus erreichbar sein
        if self.hang_showing() || self.start_menu_open() {
            return;
        }
        let pointer = self.seat.get_pointer().unwrap();
        let Some((surface, origin)) = focus_surface(self, &pointer) else {
            return;
        };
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
            }
        }
    }

    /// Die Einschränkung einer Fläche aufheben, die den Zeigerfokus verliert (Fensterwechsel,
    /// Alt+Tab, Super-Taste): sonst bliebe die Maus im Spiel gefangen.
    pub fn release_constraint(&mut self, surface: &WlSurface) {
        let pointer = self.seat.get_pointer().unwrap();
        with_pointer_constraint(surface, &pointer, |c| {
            if let Some(c) = c {
                if c.is_active() {
                    c.deactivate();
                }
            }
        });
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
