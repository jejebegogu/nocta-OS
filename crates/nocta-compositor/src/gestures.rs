//! Touchpad-Gesten (D-157), ab Werk aus (`gestures=` in touchpad.rs).
//!
//! - Drei Finger zur Seite: Fensterwechsel wie Alt+Tab, Abheben übernimmt
//! - Drei Finger hoch: Übersicht (dasselbe Raster, bleibt offen), runter schließt sie
//! - Alles andere (Zoomen und Drehen mit zwei Fingern, Ruhen, Wischen mit vier) bekommt die App
//!   unter dem Zeiger über `zwp_pointer_gestures_v1`
//!
//! Wischen mit zwei Fingern ist bei libinput Scrollen und kommt hier nie an.

use crate::state::Nocta;
use smithay::input::pointer::{
    GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent, GesturePinchEndEvent, GesturePinchUpdateEvent,
    GestureSwipeBeginEvent, GestureSwipeEndEvent, GestureSwipeUpdateEvent,
};
use smithay::utils::{Logical, Point, SERIAL_COUNTER};

/// Weg in libinput-Einheiten, ab dem die Richtung feststeht
const DECIDE: f64 = 40.0;
/// Weg je weiterem Fenster
const STEP: f64 = 100.0;

/// Laufendes Wischen mit drei Fingern
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Swipe {
    #[default]
    None,
    /// Richtung noch offen, bisheriger Weg
    Undecided(f64, f64),
    /// Zur Seite: Weg seit dem letzten Schritt
    Switch(f64),
    /// Hoch oder runter, schon ausgeführt
    Done,
}

#[derive(Debug, PartialEq)]
enum Effect {
    Step(i32),
    Overview,
    Close,
}

impl Swipe {
    fn update(&mut self, dx: f64, dy: f64) -> Vec<Effect> {
        match self {
            Swipe::None | Swipe::Done => Vec::new(),
            Swipe::Undecided(x, y) => {
                let (x, y) = (*x + dx, *y + dy);
                if x.abs().max(y.abs()) < DECIDE {
                    *self = Swipe::Undecided(x, y);
                    Vec::new()
                } else if x.abs() >= y.abs() {
                    *self = Swipe::Switch(0.0);
                    vec![Effect::Step(if x > 0.0 { 1 } else { -1 })]
                } else {
                    *self = Swipe::Done;
                    vec![if y < 0.0 { Effect::Overview } else { Effect::Close }]
                }
            }
            Swipe::Switch(x) => {
                *x += dx;
                let n = (*x / STEP).trunc();
                *x -= n * STEP;
                (0..n.abs() as i32).map(|_| Effect::Step(n.signum() as i32)).collect()
            }
        }
    }
}

/// Was gerade läuft. Nur was mit Beginn an die App ging, bekommt sie auch weiter, sonst sähe sie
/// ein Ende ohne Anfang (Schalter mitten in der Geste umgelegt).
#[derive(Debug, Default)]
pub struct Gestures {
    swipe: Swipe,
    swipe_to_app: bool,
    pinch_to_app: bool,
    hold_to_app: bool,
}

impl Nocta {
    /// Darf die App unter dem Zeiger eine neue Geste bekommen?
    fn gesture_for_app(&self) -> bool {
        self.touchpad.config.gestures && self.switcher.is_none() && !self.is_frozen()
    }

    pub fn swipe_begin(&mut self, fingers: u32, time: u32) {
        self.gestures.swipe = Swipe::None;
        // Spiel oder VM, die alle Kürzel will, bekommt auch das Wischen (wie Alt+Tab)
        let own = fingers == 3 && !self.is_locked() && !self.shortcuts_inhibited();
        if own {
            if self.touchpad.config.gestures && !self.is_frozen() {
                self.gestures.swipe = Swipe::Undecided(0.0, 0.0);
            }
        } else if self.gesture_for_app() {
            self.gestures.swipe_to_app = true;
            let serial = SERIAL_COUNTER.next_serial();
            self.seat.get_pointer().unwrap().gesture_swipe_begin(self, &GestureSwipeBeginEvent { serial, time, fingers });
        }
    }

    pub fn swipe_update(&mut self, delta: Point<f64, Logical>, time: u32) {
        if self.gestures.swipe_to_app {
            self.seat.get_pointer().unwrap().gesture_swipe_update(self, &GestureSwipeUpdateEvent { time, delta });
        }
        for e in self.gestures.swipe.update(delta.x, delta.y) {
            match e {
                Effect::Step(dir) => self.switch_step(dir),
                Effect::Overview => self.switch_overview(),
                Effect::Close if self.switcher.is_some() => self.switch_cancel(),
                Effect::Close => {}
            }
        }
    }

    pub fn swipe_end(&mut self, cancelled: bool, time: u32) {
        if std::mem::take(&mut self.gestures.swipe_to_app) {
            let serial = SERIAL_COUNTER.next_serial();
            self.seat.get_pointer().unwrap().gesture_swipe_end(self, &GestureSwipeEndEvent { serial, time, cancelled });
        }
        if let Swipe::Switch(_) = std::mem::take(&mut self.gestures.swipe) {
            if cancelled {
                self.switch_cancel();
            } else {
                self.switch_commit();
            }
        }
    }

    pub fn pinch_begin(&mut self, fingers: u32, time: u32) {
        if self.gesture_for_app() {
            self.gestures.pinch_to_app = true;
            let serial = SERIAL_COUNTER.next_serial();
            self.seat.get_pointer().unwrap().gesture_pinch_begin(self, &GesturePinchBeginEvent { serial, time, fingers });
        }
    }

    /// `scale` gilt gegenüber dem Beginn, `rotation` (Grad) gegenüber dem letzten Ereignis
    pub fn pinch_update(&mut self, delta: Point<f64, Logical>, scale: f64, rotation: f64, time: u32) {
        if self.gestures.pinch_to_app {
            let event = GesturePinchUpdateEvent { time, delta, scale, rotation };
            self.seat.get_pointer().unwrap().gesture_pinch_update(self, &event);
        }
    }

    pub fn pinch_end(&mut self, cancelled: bool, time: u32) {
        if std::mem::take(&mut self.gestures.pinch_to_app) {
            let serial = SERIAL_COUNTER.next_serial();
            self.seat.get_pointer().unwrap().gesture_pinch_end(self, &GesturePinchEndEvent { serial, time, cancelled });
        }
    }

    /// Finger ruhen auf dem Touchpad: Apps halten damit nachlaufendes Scrollen an
    pub fn hold_begin(&mut self, fingers: u32, time: u32) {
        if self.gesture_for_app() {
            self.gestures.hold_to_app = true;
            let serial = SERIAL_COUNTER.next_serial();
            self.seat.get_pointer().unwrap().gesture_hold_begin(self, &GestureHoldBeginEvent { serial, time, fingers });
        }
    }

    pub fn hold_end(&mut self, cancelled: bool, time: u32) {
        if std::mem::take(&mut self.gestures.hold_to_app) {
            let serial = SERIAL_COUNTER.next_serial();
            self.seat.get_pointer().unwrap().gesture_hold_end(self, &GestureHoldEndEvent { serial, time, cancelled });
        }
    }
}

smithay::delegate_pointer_gestures!(Nocta);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swipe_decides_once_and_counts_steps() {
        let mut s = Swipe::Undecided(0.0, 0.0);
        assert_eq!(s.update(20.0, -5.0), []);
        assert_eq!(s.update(25.0, -5.0), [Effect::Step(1)]);
        assert_eq!(s.update(60.0, -300.0), [], "Richtung steht fest, hoch zählt nicht mehr");
        assert_eq!(s.update(150.0, 0.0), [Effect::Step(1), Effect::Step(1)]);
        assert_eq!(s.update(-120.0, 0.0), [Effect::Step(-1)], "zurückwischen geht zurück");

        let mut s = Swipe::Undecided(0.0, 0.0);
        assert_eq!(s.update(10.0, -50.0), [Effect::Overview]);
        assert_eq!(s.update(0.0, -500.0), [], "nur einmal je Geste");
        let mut s = Swipe::Undecided(0.0, 0.0);
        assert_eq!(s.update(0.0, 50.0), [Effect::Close]);
        assert_eq!(Swipe::None.update(900.0, 0.0), []);
    }
}
