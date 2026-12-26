//! Eingabestift (D-101): Druck, Neigung und Radierer gehen über `tablet-v2` an Programme, die
//! das kennen (Krita, GTK, Qt, Xwayland). Überall sonst wirkt der Stift wie eine Maus: schweben,
//! antippen, ziehen; die Stifttasten sind rechte und mittlere Maustaste. Schwebt er, zeigt ein
//! Glasring (`cursor::Shape::Pen`), wo die Spitze aufsetzen würde (D-174).

use crate::state::{ClientState, Nocta};
use smithay::backend::input::{ButtonState, TabletToolDescriptor};
use smithay::input::pointer::MotionEvent;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::Resource;
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use smithay::wayland::tablet_manager::{TabletDescriptor, TabletManagerState, TabletSeatTrait};
use std::sync::atomic::Ordering;

const BTN_LEFT: u32 = 0x110;

type Focus = Option<(WlSurface, Point<f64, Logical>)>;

#[derive(Default)]
pub struct PenState {
    /// Stift ist in der Nähe des Bildschirms (Finger und Handballen zählen dann nicht)
    pub near: bool,
    manager: Option<TabletManagerState>,
    /// Spitze liegt auf: `Some(Some(…))` echte Stifteingabe an diese Oberfläche, `Some(None)` als Maus
    down: Option<Focus>,
    /// Zeichenprogramm unter dem Stift
    over: Option<WlSurface>,
    /// Das Programm dort zeigt selbst, wo der Stift ist, und will kein Zeigerbild
    pub hidden: bool,
}

/// Achsen eines Stiftereignisses; None = nicht geändert
#[derive(Default, Clone, Copy, Debug)]
pub struct Axes {
    pub pressure: Option<f64>,
    pub distance: Option<f64>,
    pub tilt: Option<(f64, f64)>,
    pub rotation: Option<f64>,
    pub slider: Option<f64>,
    pub wheel: Option<(f64, i32)>,
}

impl PenState {
    /// Spitze liegt auf (der Kreis unter dem Stift zieht sich zusammen)
    pub fn is_down(&self) -> bool {
        self.down.is_some()
    }
}

impl Nocta {
    /// Stifttablett/Stift-Digitizer gefunden: Protokoll anbieten und Gerät anmelden
    pub fn add_pen_device(&mut self, tablet: &TabletDescriptor) {
        let dh = self.display_handle.clone();
        if self.pen.manager.is_none() {
            self.pen.manager = Some(TabletManagerState::new::<Self>(&dh));
            tracing::info!("Stift erkannt: {}", tablet.name);
        }
        self.seat.tablet_seat().add_tablet::<Self>(&dh, tablet);
    }

    pub fn remove_pen_device(&mut self, tablet: &TabletDescriptor) {
        let ts = self.seat.tablet_seat();
        ts.remove_tablet(tablet);
        if ts.count_tablets() == 0 {
            ts.clear_tools();
            self.pen.near = false;
            self.pen.down = None;
        }
    }

    fn client_has_pen(&self, s: &WlSurface) -> bool {
        s.client().is_some_and(|c| match c.get_data::<ClientState>() {
            Some(d) => d.tablet.load(Ordering::Relaxed),
            None => c.get_data::<smithay::xwayland::XWaylandClientData>().is_some(),
        })
    }

    /// Oberfläche, die echte Stiftereignisse bekommt (None: Mausübersetzung)
    fn pen_focus(&self, pos: Point<f64, Logical>) -> Focus {
        if self.compositor_ui_at(pos) || self.seat.get_pointer().is_some_and(|p| p.is_grabbed()) {
            return None;
        }
        self.surface_under(pos).filter(|(s, _)| self.client_has_pen(s))
    }

    /// Stift bewegt sich (schwebend oder aufgesetzt), Achsen inklusive
    pub fn pen_motion(&mut self, tablet: &TabletDescriptor, tool: &TabletToolDescriptor, pos: Point<f64, Logical>, axes: Axes, time: u32) {
        self.pen.near = true;
        self.touch.active = false;
        self.touch.direct = true;
        self.osk_pen_near();
        self.osk_motion(None, pos);
        let focus = match &self.pen.down {
            Some(f) => f.clone(),
            None => self.pen_focus(pos),
        };
        let dh = self.display_handle.clone();
        let ts = self.seat.tablet_seat();
        let handle = ts.add_tool::<Self>(self, &dh, tool);
        let Some(tab) = ts.get_tablet(tablet) else { return };
        if let Some(p) = axes.pressure {
            handle.pressure(p);
        }
        if let Some(d) = axes.distance {
            handle.distance(d);
        }
        if let Some(t) = axes.tilt {
            handle.tilt(t);
        }
        if let Some(r) = axes.rotation {
            handle.rotation(r);
        }
        if let Some(s) = axes.slider {
            handle.slider_position(s);
        }
        if let Some((deg, clicks)) = axes.wheel {
            handle.wheel(deg, clicks);
        }
        let serial = SERIAL_COUNTER.next_serial();
        handle.motion(pos, focus.clone(), &tab, serial, time);
        let over = focus.as_ref().map(|f| f.0.clone());
        if over != self.pen.over {
            self.pen.hidden = false;
            self.pen.over = over;
        }
        if focus.is_some() {
            // Zeigerbild folgt dem Stift, die Maus schwebt nirgends
            self.pointer_location = pos;
            self.cursor_override = None;
            self.clear_button_hover();
            let pointer = self.seat.get_pointer().unwrap();
            if pointer.current_focus().is_some() {
                pointer.motion(self, None, &MotionEvent { location: pos, serial, time });
                pointer.frame(self);
            }
            self.pointer_over_client = false;
            self.needs_redraw = true;
        } else {
            self.pointer_moved(pos, time);
            self.needs_redraw = true;
        }
    }

    /// Stift verlässt den Erfassungsbereich
    pub fn pen_leave(&mut self, tool: &TabletToolDescriptor, time: u32) {
        if self.pen.down.is_some() {
            self.pen_tip(tool, false, time);
        }
        self.pen.near = false;
        self.osk_pen_gone();
        self.pen.over = None;
        self.pen.hidden = false;
        if let Some(h) = self.seat.tablet_seat().get_tool(tool) {
            h.proximity_out(time);
        }
        self.pointer_leave(time);
        // Kein Pfeil dort, wo der Stift zuletzt war; die Maus holt ihn zurück
        self.touch.active = true;
    }

    /// Spitze aufgesetzt/abgehoben (Ort: letzte Bewegung)
    pub fn pen_tip(&mut self, tool: &TabletToolDescriptor, down: bool, time: u32) {
        let pos = self.pointer_location;
        if down {
            if self.osk_down(None, pos, time) {
                return;
            }
            let focus = if self.dismiss_popup_grab(pos, time) { None } else { self.pen_focus(pos) };
            if focus.is_some() {
                let serial = SERIAL_COUNTER.next_serial();
                self.focus_at(pos, serial);
                if let Some(h) = self.seat.tablet_seat().get_tool(tool) {
                    h.tip_down(serial, time);
                }
            } else {
                self.pointer_button(BTN_LEFT, ButtonState::Pressed, time);
            }
            self.pen.down = Some(focus);
        } else {
            self.osk_up(None, time);
            match self.pen.down.take() {
                Some(Some(_)) => {
                    if let Some(h) = self.seat.tablet_seat().get_tool(tool) {
                        h.tip_up(time);
                    }
                    self.osk_tapped(pos);
                }
                Some(None) => {
                    self.pointer_button(BTN_LEFT, ButtonState::Released, time);
                    self.osk_tapped(pos);
                }
                None => {}
            }
        }
    }

    /// Taste am Stift (evdev: BTN_STYLUS 0x14b, BTN_STYLUS2 0x14c)
    pub fn pen_button(&mut self, tool: &TabletToolDescriptor, button: u32, state: ButtonState, time: u32) {
        if self.pen_focus(self.pointer_location).is_some() {
            if let Some(h) = self.seat.tablet_seat().get_tool(tool) {
                h.button(button, state, SERIAL_COUNTER.next_serial(), time);
            }
            return;
        }
        let mouse = if button == 0x14c { 0x112 } else { 0x111 };
        self.pointer_button(mouse, state, time);
    }
}
