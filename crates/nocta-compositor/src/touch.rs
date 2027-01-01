//! Touchscreen (D-101).
//!
//! Ein Finger landet entweder als echtes `wl_touch` bei der App (GTK, Qt, Firefox, Electron,
//! Xwayland) oder wird in Mausereignisse übersetzt: auf Noctas Fensterrahmen, in der Shell und
//! bei allen Programmen, die kein `wl_touch` kennen. Dabei gilt:
//! - Tippen = Klick, langes Drücken (`motion.hold`) = Rechtsklick
//! - senkrecht wischen in Listen der Shell und im Terminal = Bildlauf, sonst Ziehen
//! - vom unteren Rand hochwischen und halten öffnet das Dia-Karussell (carousel.rs, D-231)
//! - weitere Finger zählen nur für Apps mit echtem Touch (Zoomen macht die App selbst)
//!
//! Touch gehört zum eingebauten Bildschirm und folgt dessen Drehung. Während der Bedienung mit
//! dem Finger ist der Mauszeiger ausgeblendet; die nächste Mausbewegung holt ihn zurück.

use crate::state::{ClientState, Nocta};
use smithay::backend::input::{Axis, AxisSource, ButtonState, TouchSlot};
use smithay::input::pointer::{AxisFrame, GrabStartData, MotionEvent as PointerMotion, PointerHandle};
use smithay::input::touch::{DownEvent, MotionEvent, UpEvent};
use smithay::output::Output;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::Resource;
use smithay::utils::{Logical, Point, Rectangle, Serial, Transform, SERIAL_COUNTER};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::Duration;

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
/// So weit darf ein Finger beim Tippen verrutschen (logische Pixel)
const SLOP: f64 = 12.0;
/// So nah am Rand gilt ein Finger als „am Rand“ (Streifen von verstecktem Dock/Leiste sind 2 px)
const EDGE: f64 = 8.0;
/// Streifen am unteren Rand, in dem das Hochwischen beginnt. In Millimetern, weil eine Fingerkuppe
/// auf jedem Bildschirm gleich groß ist; in Pixeln, wo die Größe unbekannt ist oder die
/// Bildschirmtastatur ihre unterste Reihe hat
const RISE_EDGE_MM: f64 = 6.0;
const RISE_EDGE: f64 = 20.0;
/// So lange darf ein Finger dort ruhen, bevor er doch ein gewöhnlicher Finger ist
const RISE_WAIT: Duration = Duration::from_millis(200);
/// So weit hochwischen, damit es aufgeht: Anteil der Bildschirmhöhe, höchstens aber so viele Millimeter
const RISE_MIN: f64 = 0.11;
const RISE_MIN_MM: f64 = 18.0;
/// Halten: so lange nicht weiter als `RISE_REST` bewegt. Ein ruhender Finger zittert und rollt ab
const RISE_HOLD: Duration = Duration::from_millis(170);
const RISE_REST_MM: f64 = 3.0;
const RISE_REST: f64 = 16.0;
/// Kürzer geruht ist geschnipst: Das holt ein verstecktes Dock
const RISE_FLICK: Duration = Duration::from_millis(60);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    /// Finger liegt still: noch offen, ob Tippen, langes Drücken, Ziehen oder Bildlauf
    Pending,
    /// Linke Maustaste ist gedrückt, der Finger zieht
    Drag,
    Scroll,
    /// Rechtsklick ist schon ausgelöst
    Done,
    /// Am Rand, hinter dem Dock oder Leiste versteckt sind: herausholen statt klicken
    Edge,
}

struct Emulated {
    slot: TouchSlot,
    start: Point<f64, Logical>,
    last: Point<f64, Logical>,
    phase: Phase,
    /// Senkrechtes Wischen scrollt (Listen der Shell, Terminal)
    scrolls: bool,
    /// Unterscheidet Zeitgeber für langes Drücken
    id: u64,
}

enum Finger {
    /// Als wl_touch an eine App
    Native,
    /// Taste der Bildschirmtastatur
    Osk,
    /// Hochwischen vom unteren Rand
    Rise,
    /// Bedient das offene Karussell
    Carousel,
    /// Zählt nicht (weiterer Finger neben der Mausübersetzung, Handballen neben dem Stift)
    Ignored,
}

/// Finger, der am unteren Rand aufgesetzt hat
struct Rise {
    slot: TouchSlot,
    start: Point<f64, Logical>,
    output: Output,
    /// Ab dieser Strecke geht es auf
    far: f64,
    /// So weit darf ein ruhender Finger wandern
    calm: f64,
    /// Zieht schon hoch, das Karussell folgt
    pulling: bool,
    last: Point<f64, Logical>,
    /// Hier ruht der Finger seit
    rest: (Point<f64, Logical>, std::time::Instant),
    id: u64,
}

#[derive(Default)]
pub struct TouchState {
    /// Es gibt einen Touchscreen
    pub present: bool,
    /// Zuletzt wurde mit dem Finger bedient (Zeiger aus, Tastaturknopf an)
    pub active: bool,
    /// Zuletzt Finger oder Stift statt Maus/Touchpad
    pub direct: bool,
    fingers: HashMap<TouchSlot, (Finger, Point<f64, Logical>)>,
    emulated: Option<Emulated>,
    rise: Option<Rise>,
    /// Kreise unter den Fingern
    pub dots: crate::touch_fx::Dots,
    next_id: u64,
}

/// Logische Pixel je Millimeter, falls der Bildschirm seine Größe kennt
fn px_per_mm(output: &Output, height: i32) -> Option<f64> {
    let mm = output.current_transform().transform_size(output.physical_properties().size).h;
    let k = height as f64 / mm as f64;
    // Manche Geräte melden Unsinn
    (mm > 0 && (1.5..20.0).contains(&k)).then_some(k)
}

/// Zeiten der Geste laufen in der Zeitlupe (NOCTA_ANIM_SLOW) mit
fn slowed(d: Duration) -> Duration {
    d.mul_f32(nocta_design::motion::slowdown())
}

impl TouchState {
    /// Liegt schon ein Finger auf?
    pub fn others_down(&self) -> bool {
        !self.fingers.is_empty() || self.emulated.is_some()
    }
}

/// Lage eines Fingers oder Stifts: `pos` in der unveränderten Ausrichtung des Panels
/// (0…1 je Achse) → globale logische Koordinaten des gedrehten Bildschirms.
pub fn map_to_output(norm: (f64, f64), geo: Rectangle<i32, Logical>, transform: Transform) -> Point<f64, Logical> {
    let native = transform.invert().transform_size(geo.size).to_f64();
    let p: Point<f64, Logical> = (norm.0 * native.w, norm.1 * native.h).into();
    let q = transform.transform_point_in(p, &native) + geo.loc.to_f64();
    let max = geo.loc + Point::from((geo.size.w - 1, geo.size.h - 1));
    (q.x.clamp(geo.loc.x as f64, max.x as f64), q.y.clamp(geo.loc.y as f64, max.y as f64)).into()
}

impl Nocta {
    /// Eingebauter Bildschirm (Laptop-Panel), sonst der Hauptbildschirm
    pub fn builtin_output(&self) -> Option<Output> {
        self.space.outputs().find(|o| crate::lid::is_builtin(&o.name())).cloned().or_else(|| self.primary_output())
    }

    /// Normierte Panel-Koordinaten (0…1) → global
    pub fn map_builtin(&self, norm: (f64, f64)) -> Option<Point<f64, Logical>> {
        let o = self.builtin_output()?;
        Some(map_to_output(norm, self.space.output_geometry(&o)?, o.current_transform()))
    }

    /// Touchscreen gefunden: erst jetzt bietet der Seat `wl_touch` und `text-input` an, damit
    /// sich auf Rechnern ohne Touch für Apps nichts ändert.
    pub fn ensure_touch(&mut self) {
        if self.touch.present {
            return;
        }
        self.touch.present = true;
        self.seat.add_touch();
        self.text_input_enable();
        self.sensor_update();
        tracing::info!("Touchscreen erkannt");
    }

    /// Hat das Programm hinter dieser Oberfläche `wl_touch` angefordert?
    fn client_has_touch(&self, s: &WlSurface) -> bool {
        s.client().is_some_and(|c| match c.get_data::<ClientState>() {
            Some(d) => d.touch.load(Ordering::Relaxed),
            None => c.get_data::<smithay::xwayland::XWaylandClientData>().is_some(),
        })
    }

    /// Bedient der Compositor diese Stelle selbst (Umschalter, Super+P-Karte, Videoqualität)?
    pub fn compositor_ui_at(&self, pos: Point<f64, Logical>) -> bool {
        self.switcher.is_some()
            || self.carousel_active()
            || self.projection_picking()
            || self.projection_asking()
            || self.hang_hit(pos)
            || self.quality_at(pos)
            || self.zoom_at(pos)
    }

    /// Fenster oder Widget unter dem Finger/Stift nach vorn holen, wie bei einem Mausklick
    pub fn focus_at(&mut self, pos: Point<f64, Logical>, serial: Serial) {
        if self.is_locked() {
            if let Some((s, _)) = self.lock_surface_under(pos) {
                let kb = self.seat.get_keyboard().unwrap();
                kb.set_focus(self, Some(s), serial);
            }
            return;
        }
        self.close_shell_menus_except(pos);
        if self.layer_surface_under(pos, self.shell_layers_at(pos)).is_some() {
            return;
        }
        if let Some((w, _)) = self.window_at(pos) {
            self.focus_window(&w, serial);
        } else {
            let widget = self.desktop_focus_under(pos);
            let kb = self.seat.get_keyboard().unwrap();
            kb.set_focus(self, widget, serial);
        }
    }

    /// Offenes Menü einer App (Popup-Grab): Berührung außerhalb schließt es, wie ein Klick
    /// daneben. `true`, wenn die Berührung damit verbraucht ist.
    pub fn dismiss_popup_grab(&mut self, pos: Point<f64, Logical>, time: u32) -> bool {
        if !self.seat.get_pointer().unwrap().is_grabbed() {
            return false;
        }
        let owner = self.seat.get_keyboard().and_then(|k| k.current_focus());
        let target = self.surface_under(pos).map(|(s, _)| s);
        if let (Some(a), Some(b)) = (&owner, &target) {
            if a.id().same_client_as(&b.id()) {
                return false;
            }
        }
        self.pointer_moved(pos, time);
        self.pointer_button(BTN_LEFT, ButtonState::Pressed, time);
        self.pointer_button(BTN_LEFT, ButtonState::Released, time);
        self.pointer_leave(time);
        true
    }

    /// Listen der Shell und das Terminal: senkrechtes Wischen ist Bildlauf
    fn swipe_scrolls(&self, pos: Point<f64, Logical>) -> bool {
        if self.is_locked() {
            return false;
        }
        if let Some((s, _)) = self.layer_surface_under(pos, self.shell_layers_at(pos)) {
            return self.space.outputs().any(|o| {
                let map = smithay::desktop::layer_map_for_output(o);
                map.layer_for_surface(&s, smithay::desktop::WindowSurfaceType::ALL)
                    .is_some_and(|l| matches!(l.namespace(), "nocta-launcher" | "nocta-notifications" | "nocta-panel"))
            });
        }
        self.window_at(pos).is_some_and(|(w, content)| content && Nocta::app_id_of(&w) == "nocta-terminal")
    }

    /// Finger am Rand eines versteckten Docks (oder der Leiste): Stelle auf dessen Streifen
    fn hidden_edge_at(&self, pos: Point<f64, Logical>) -> Option<Point<f64, Logical>> {
        if self.is_locked() {
            return None;
        }
        let output = self.space.output_under(pos).next()?;
        let geo = self.space.output_geometry(output)?.to_f64();
        let on_strip = |p: Point<f64, Logical>| {
            // Erst suchen, dann die Ebenenliste sperren: die Suche sperrt sie selbst
            self.layer_surface_under(p, self.shell_layers_at(p)).is_some_and(|(s, _)| {
                let map = smithay::desktop::layer_map_for_output(output);
                let layer = map.layer_for_surface(&s, smithay::desktop::WindowSurfaceType::ALL);
                layer.is_some_and(|l| l.namespace().starts_with("nocta-") && l.namespace().ends_with("-edge"))
            })
        };
        let (right, bottom) = (geo.loc.x + geo.size.w - 1.0, geo.loc.y + geo.size.h - 1.0);
        // Je Kante: Punkt darauf und Richtung ins Bild
        let edges = [
            ((geo.loc.x, pos.y), (1.0, 0.0)),
            ((right, pos.y), (-1.0, 0.0)),
            ((pos.x, geo.loc.y), (0.0, 1.0)),
            ((pos.x, bottom), (0.0, -1.0)),
        ];
        // Der Streifen nimmt nur am äußersten Rand Eingaben an, solange etwas versteckt ist
        edges.into_iter().find_map(|(p, d)| {
            let p: Point<f64, Logical> = p.into();
            let inner = p + Point::from((d.0 * 3.0, d.1 * 3.0));
            ((p.x - pos.x).hypot(p.y - pos.y) <= EDGE && on_strip(p) && !on_strip(inner)).then_some(p)
        })
    }

    pub fn touch_down(&mut self, slot: TouchSlot, pos: Point<f64, Logical>, time: u32) {
        self.ensure_touch();
        self.super_tap = false;
        self.touch.direct = true;
        if !self.touch.active {
            self.touch.active = true;
            self.needs_redraw = true;
        }
        self.touch_dot_down(slot, pos);
        // Zwei Berührungen zugleich: Wer auf dem Tastaturknopf liegt, ist die Hand
        self.osk_let_go();
        // Handballen: solange der Stift in der Nähe ist, zählt kein Finger
        if self.pen.near {
            self.touch.fingers.insert(slot, (Finger::Ignored, pos));
            return;
        }
        if self.carousel.is_some() {
            // Ein Finger bedient, die anderen zählen nicht; während es zugeht, keiner
            let busy = self.touch.fingers.values().any(|(f, _)| matches!(f, Finger::Rise | Finger::Carousel));
            let finger = if busy || !self.carousel_active() {
                Finger::Ignored
            } else {
                self.carousel_down(pos, false);
                Finger::Carousel
            };
            self.touch.fingers.insert(slot, (finger, pos));
            return;
        }
        if self.rise_begin(slot, pos) {
            return;
        }
        self.touch_press(slot, pos, time);
    }

    /// Setzt der Finger am unteren Rand auf? Dann erst abwarten, ob er hochwischt. Tut er es nicht,
    /// bekommt die Stelle ihre Berührung nachgereicht (`rise_let_go`)
    fn rise_begin(&mut self, slot: TouchSlot, pos: Point<f64, Logical>) -> bool {
        if self.touch.others_down() || self.is_locked() || self.is_frozen() || self.projection_picking() || self.projection_asking() {
            return false;
        }
        let Some(output) = self.space.output_under(pos).next().cloned() else { return false };
        let Some(geo) = self.space.output_geometry(&output) else { return false };
        let mm = px_per_mm(&output, geo.size.h);
        let keyboard = [self.osk_rect(), self.osk_button_rect(), self.osk_switch_rect()];
        let edge = match mm {
            Some(mm) if !keyboard.iter().flatten().any(|r| r.to_f64().contains(pos)) => (RISE_EDGE_MM * mm).max(RISE_EDGE),
            _ => RISE_EDGE,
        };
        if pos.y < (geo.loc.y + geo.size.h) as f64 - edge {
            return false;
        }
        self.touch.next_id += 1;
        let id = self.touch.next_id;
        let now = std::time::Instant::now();
        let far = mm.map_or(f64::MAX, |mm| RISE_MIN_MM * mm).min(RISE_MIN * geo.size.h as f64);
        let calm = mm.map_or(RISE_REST, |mm| RISE_REST_MM * mm);
        self.touch.rise = Some(Rise { slot, start: pos, output, far, calm, pulling: false, last: pos, rest: (pos, now), id });
        self.touch.fingers.insert(slot, (Finger::Rise, pos));
        let tick = Duration::from_millis(30);
        let r = self.loop_handle.insert_source(Timer::from_duration(tick), move |_, _, state: &mut Nocta| match state.rise_tick(id) {
            true => TimeoutAction::ToDuration(tick),
            false => TimeoutAction::Drop,
        });
        if let Err(e) = r {
            tracing::warn!("Zeitgeber fürs Hochwischen: {e}");
        }
        true
    }

    /// Ruht der Finger? `false`, sobald nichts mehr zu entscheiden ist
    fn rise_tick(&mut self, id: u64) -> bool {
        let Some(r) = self.touch.rise.as_ref().filter(|r| r.id == id) else { return false };
        let rested = r.rest.1.elapsed();
        let (slot, last) = (r.slot, r.last);
        if !r.pulling {
            if rested >= slowed(RISE_WAIT) {
                let time = self.start_time.elapsed().as_millis() as u32;
                self.rise_let_go(time);
                return false;
            }
        } else if rested >= slowed(RISE_HOLD) && r.start.y - last.y >= r.far {
            self.touch.rise = None;
            self.carousel_open();
            // Derselbe Finger darf gleich weiterdrehen
            self.carousel_down(last, true);
            self.touch.fingers.insert(slot, (Finger::Carousel, last));
            return false;
        }
        true
    }

    /// Doch kein Hochwischen: Berührung an der ursprünglichen Stelle nachreichen
    fn rise_let_go(&mut self, time: u32) {
        let Some(r) = self.touch.rise.take() else { return };
        self.touch.fingers.remove(&r.slot);
        self.touch_press(r.slot, r.start, time);
        if r.last != r.start {
            self.touch_follow(r.slot, r.last, time);
        }
        self.touch_frame();
    }

    fn rise_motion(&mut self, pos: Point<f64, Logical>, time: u32) {
        let Some(r) = self.touch.rise.as_mut() else { return };
        r.last = pos;
        if (pos.x - r.rest.0.x).hypot(pos.y - r.rest.0.y) > r.calm {
            r.rest = (pos, std::time::Instant::now());
        }
        let d = pos - r.start;
        if !r.pulling {
            if d.x.hypot(d.y) < SLOP {
                return;
            }
            let output = r.output.clone();
            if -d.y <= d.x.abs() || !self.carousel_begin(&output) {
                return self.rise_let_go(time);
            }
        }
        let Some(r) = self.touch.rise.as_mut() else { return };
        r.pulling = true;
        let height = self.space.output_geometry(&r.output).map_or(1.0, |g| g.size.h as f64);
        // Erst direkt, dann immer zäher: Ganz auf geht es beim Halten oder Loslassen
        let p = 0.7 * (1.0 - (-(-d.y).max(0.0) / (0.32 * height)).exp());
        self.carousel_pull(p);
    }

    fn rise_up(&mut self, time: u32) {
        // Hält das Zeichnen gerade auf, kann das Loslassen vor dem Zeitgeber ankommen
        if let Some(id) = self.touch.rise.as_ref().filter(|r| r.pulling).map(|r| r.id) {
            self.rise_tick(id);
        }
        let Some(r) = self.touch.rise.as_ref() else {
            self.touch.fingers.retain(|_, (f, _)| !matches!(f, Finger::Carousel));
            return self.carousel_up(false);
        };
        let (slot, start, way, rested) = (r.slot, r.start, r.start.y - r.last.y, r.rest.1.elapsed());
        let far = way >= r.far;
        if !r.pulling {
            // Angetippt
            self.rise_let_go(time);
            return self.touch_up(slot, time);
        }
        self.touch.rise = None;
        self.touch.fingers.remove(&slot);
        let hidden = self.hidden_edge_at(Point::from((start.x, start.y.max(self.bottom_of(start) - EDGE))));
        // Weit genug oben losgelassen heißt auch ohne Stillhalten: aufmachen
        let open = far && (hidden.is_none() || rested >= slowed(RISE_FLICK));
        tracing::info!("Hochgewischt: {way:.0} px, {} ms geruht, {}", rested.as_millis(), if open { "auf" } else { "wieder zu" });
        if open {
            self.carousel_open();
            return;
        }
        self.carousel_cancel();
        // Kurz hochgewischt, während Dock oder Leiste versteckt sind: Das holt sie weiterhin heraus
        if let Some(p) = hidden {
            self.pointer_moved(p, time);
        }
    }

    fn bottom_of(&self, pos: Point<f64, Logical>) -> f64 {
        let geo = self.space.output_under(pos).next().and_then(|o| self.space.output_geometry(o));
        geo.map_or(pos.y, |g| (g.loc.y + g.size.h - 1) as f64)
    }

    /// Finger setzt auf (nach allem, was Rand und Karussell für sich beanspruchen)
    fn touch_press(&mut self, slot: TouchSlot, pos: Point<f64, Logical>, time: u32) {
        if self.osk_down(Some(slot), pos, time) {
            self.touch.fingers.insert(slot, (Finger::Osk, pos));
            return;
        }
        if self.touch.emulated.is_some() {
            self.touch.fingers.insert(slot, (Finger::Ignored, pos));
            return;
        }
        // Neue Fenster öffnen dort, wo zuletzt bedient wurde
        self.pointer_location = pos;
        if self.dismiss_popup_grab(pos, time) {
            self.touch.fingers.insert(slot, (Finger::Ignored, pos));
            return;
        }
        let under = self.surface_under(pos).filter(|(s, _)| !self.compositor_ui_at(pos) && self.client_has_touch(s));
        if let Some(focus) = under {
            let serial = SERIAL_COUNTER.next_serial();
            self.focus_at(pos, serial);
            let touch = self.seat.get_touch().unwrap();
            touch.down(self, Some(focus), &DownEvent { slot, location: pos, serial, time });
            self.touch.fingers.insert(slot, (Finger::Native, pos));
            return;
        }
        // Läuft gerade echtes Touch in einer App, bleibt es dabei
        if self.touch.fingers.values().any(|(f, _)| matches!(f, Finger::Native)) {
            self.touch.fingers.insert(slot, (Finger::Ignored, pos));
            return;
        }
        self.touch.next_id += 1;
        let id = self.touch.next_id;
        if let Some(p) = self.hidden_edge_at(pos) {
            self.touch.emulated = Some(Emulated { slot, start: p, last: p, phase: Phase::Edge, scrolls: false, id });
            self.pointer_moved(p, time);
            return;
        }
        let scrolls = self.swipe_scrolls(pos);
        self.touch.emulated = Some(Emulated { slot, start: pos, last: pos, phase: Phase::Pending, scrolls, id });
        self.pointer_moved(pos, time);
        let hold = Duration::from_millis(nocta_design::tokens().motion.hold as u64).mul_f32(nocta_design::motion::slowdown());
        let r = self.loop_handle.insert_source(Timer::from_duration(hold), move |_, _, state: &mut Nocta| {
            state.touch_long_press(id);
            TimeoutAction::Drop
        });
        if let Err(e) = r {
            tracing::warn!("Zeitgeber für langes Drücken: {e}");
        }
    }

    fn touch_long_press(&mut self, id: u64) {
        let Some(e) = self.touch.emulated.as_mut().filter(|e| e.id == id && e.phase == Phase::Pending) else { return };
        e.phase = Phase::Done;
        let time = self.start_time.elapsed().as_millis() as u32;
        self.pointer_button(BTN_RIGHT, ButtonState::Pressed, time);
        self.pointer_button(BTN_RIGHT, ButtonState::Released, time);
        self.needs_redraw = true;
    }

    pub fn touch_motion(&mut self, slot: TouchSlot, pos: Point<f64, Logical>, time: u32) {
        if self.touch.dots.moved(slot, pos) {
            self.needs_redraw = true;
        }
        self.touch_follow(slot, pos, time);
    }

    fn touch_follow(&mut self, slot: TouchSlot, pos: Point<f64, Logical>, time: u32) {
        if let Some((finger, last)) = self.touch.fingers.get_mut(&slot) {
            *last = pos;
            if matches!(finger, Finger::Rise) {
                self.rise_motion(pos, time);
            } else if matches!(finger, Finger::Carousel) {
                self.carousel_move(pos);
            } else if matches!(finger, Finger::Osk) {
                self.osk_motion(Some(slot), pos);
            } else if matches!(finger, Finger::Native) {
                self.pointer_location = pos;
                let under = self.surface_under(pos);
                let touch = self.seat.get_touch().unwrap();
                touch.motion(self, under, &MotionEvent { slot, location: pos, time });
            }
            return;
        }
        let Some(e) = self.touch.emulated.as_mut().filter(|e| e.slot == slot) else { return };
        let d = pos - e.start;
        let start = e.start;
        if e.phase == Phase::Pending && d.x.hypot(d.y) >= SLOP {
            e.phase = if e.scrolls && d.y.abs() > d.x.abs() { Phase::Scroll } else { Phase::Drag };
            if e.phase == Phase::Drag {
                self.pointer_button(BTN_LEFT, ButtonState::Pressed, time);
            }
        }
        // pointer_button kann den Zustand nicht ersetzen, aber der Borrow muss neu geholt werden
        let Some(e) = self.touch.emulated.as_mut() else { return };
        let step = pos - e.last;
        e.last = pos;
        match e.phase {
            Phase::Drag => self.pointer_moved(pos, time),
            Phase::Scroll => self.emulated_scroll(-step.y, time),
            Phase::Pending => self.pointer_location = start,
            Phase::Done | Phase::Edge => {}
        }
    }

    fn emulated_scroll(&mut self, dy: f64, time: u32) {
        let frame = AxisFrame::new(time).source(AxisSource::Finger);
        let frame = if dy == 0.0 { frame.stop(Axis::Vertical) } else { frame.value(Axis::Vertical, dy) };
        let pointer = self.seat.get_pointer().unwrap();
        pointer.axis(self, frame);
        pointer.frame(self);
    }

    pub fn touch_up(&mut self, slot: TouchSlot, time: u32) {
        if self.touch.dots.up(slot) {
            self.needs_redraw = true;
        }
        if self.touch.rise.as_ref().is_some_and(|r| r.slot == slot) {
            return self.rise_up(time);
        }
        if let Some((finger, pos)) = self.touch.fingers.remove(&slot) {
            match finger {
                Finger::Native => {
                    let serial = SERIAL_COUNTER.next_serial();
                    let touch = self.seat.get_touch().unwrap();
                    touch.up(self, &UpEvent { slot, serial, time });
                    self.osk_tapped(pos);
                }
                Finger::Osk => self.osk_up(Some(slot), time),
                Finger::Carousel => self.carousel_up(false),
                Finger::Ignored | Finger::Rise => {}
            }
            return;
        }
        let Some(e) = self.touch.emulated.take_if(|e| e.slot == slot) else { return };
        match e.phase {
            Phase::Pending => {
                self.pointer_button(BTN_LEFT, ButtonState::Pressed, time);
                self.pointer_button(BTN_LEFT, ButtonState::Released, time);
                self.osk_tapped(e.start);
            }
            Phase::Drag => self.pointer_button(BTN_LEFT, ButtonState::Released, time),
            Phase::Scroll => self.emulated_scroll(0.0, time),
            Phase::Done => {}
            // Der Zeiger bleibt gedacht am Rand, bis woanders getippt wird: so lange steht das Dock
            Phase::Edge => return,
        }
        self.pointer_leave(time);
    }

    /// Apps mit echtem Touch mitteilen, dass ihre Berührungen nicht mehr gelten. Smithay
    /// überspringt dabei Finger, zu denen seit dem letzten `frame` nichts kam; sie blieben in der
    /// App für immer liegen. Eine Bewegung auf der Stelle macht sie wieder „neu“.
    fn cancel_native(&mut self, fingers: &HashMap<TouchSlot, (Finger, Point<f64, Logical>)>, time: u32) {
        let Some(touch) = self.seat.get_touch() else { return };
        let native: Vec<_> = fingers.iter().filter(|(_, (f, _))| matches!(f, Finger::Native)).map(|(s, (_, p))| (*s, *p)).collect();
        for (slot, location) in &native {
            let under = self.surface_under(*location);
            touch.motion(self, under, &MotionEvent { slot: *slot, location: *location, time });
        }
        if !native.is_empty() {
            touch.cancel(self);
        }
    }

    /// Alle Berührungen verwerfen (vom Gerät gemeldet, z. B. Handballen)
    pub fn touch_cancel(&mut self, time: u32) {
        self.touch.dots.all_up();
        self.osk_let_go();
        self.needs_redraw = true;
        let fingers = std::mem::take(&mut self.touch.fingers);
        if self.touch.rise.take().is_some_and(|r| r.pulling) {
            self.carousel_cancel();
        }
        if fingers.values().any(|(f, _)| matches!(f, Finger::Carousel)) {
            self.carousel_up(true);
        }
        self.cancel_native(&fingers, time);
        for (slot, (f, _)) in fingers {
            if matches!(f, Finger::Osk) {
                self.osk_up(Some(slot), time);
            }
        }
        if let Some(e) = self.touch.emulated.take() {
            if e.phase == Phase::Drag {
                self.pointer_button(BTN_LEFT, ButtonState::Released, time);
            }
            self.pointer_leave(time);
        }
    }

    pub fn touch_frame(&mut self) {
        if let Some(touch) = self.seat.get_touch() {
            touch.frame(self);
        }
    }

    /// Nach dem Loslassen schwebt kein Finger mehr: Hervorhebungen (Dock, Knöpfe) zurücknehmen.
    pub fn pointer_leave(&mut self, time: u32) {
        let pointer = self.seat.get_pointer().unwrap();
        if pointer.is_grabbed() {
            return; // offenes Menü behält seinen Grab
        }
        self.clear_button_hover();
        let serial = SERIAL_COUNTER.next_serial();
        pointer.motion(self, None, &PointerMotion { location: self.pointer_location, serial, time });
        pointer.frame(self);
        self.pointer_over_client = false;
        self.needs_redraw = true;
    }

    /// Eine App mit eigener Titelleiste möchte per Finger verschoben oder in der Größe geändert
    /// werden: Berührung der App entziehen und als Ziehen mit der Maus weiterführen.
    pub fn touch_to_drag(&mut self, surface: &WlSurface, serial: Serial) -> Option<(PointerHandle<Nocta>, GrabStartData<Nocta>)> {
        let touch = self.seat.get_touch()?;
        if !touch.has_grab(serial) {
            return None;
        }
        let start = touch.grab_start_data()?;
        if !start.focus.as_ref().is_some_and(|(f, _)| f.id().same_client_as(&surface.id())) {
            return None;
        }
        let slot = start.slot;
        let pos = self.touch.fingers.get(&slot).map(|(_, p)| *p)?;
        let time = self.start_time.elapsed().as_millis() as u32;
        let mut fingers = std::mem::take(&mut self.touch.fingers);
        self.cancel_native(&fingers, time);
        fingers.remove(&slot);
        for (f, _) in fingers.values_mut() {
            *f = Finger::Ignored;
        }
        self.touch.fingers = fingers;
        self.touch.next_id += 1;
        let id = self.touch.next_id;
        self.touch.emulated = Some(Emulated { slot, start: start.location, last: pos, phase: Phase::Drag, scrolls: false, id });
        let pointer = self.seat.get_pointer()?;
        let s = SERIAL_COUNTER.next_serial();
        pointer.motion(self, None, &PointerMotion { location: pos, serial: s, time });
        // Taste ohne Fokus drücken: keine App sieht sie, der Grab endet beim Loslassen
        let s = SERIAL_COUNTER.next_serial();
        pointer.button(self, &smithay::input::pointer::ButtonEvent { button: BTN_LEFT, state: ButtonState::Pressed, serial: s, time });
        pointer.frame(self);
        Some((pointer, GrabStartData { focus: None, button: BTN_LEFT, location: start.location }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finger_follows_rotation() {
        // Panel 1920×1200 quer; Ecke oben links des Panels je Drehung
        let land = Rectangle::new((0, 0).into(), (1920, 1200).into());
        let port = Rectangle::new((100, 0).into(), (1200, 1920).into());
        let near = |p: Point<f64, Logical>, x: f64, y: f64| (p.x - x).abs() < 2.0 && (p.y - y).abs() < 2.0;
        assert!(near(map_to_output((0.25, 0.5), land, Transform::Normal), 480.0, 600.0));
        assert!(near(map_to_output((0.0, 0.0), land, Transform::_180), 1919.0, 1199.0));
        assert!(near(map_to_output((0.0, 0.0), port, Transform::_90), 1299.0, 0.0));
        assert!(near(map_to_output((0.0, 0.0), port, Transform::_270), 100.0, 1919.0));
        assert!(near(map_to_output((0.5, 0.5), port, Transform::_90), 700.0, 960.0));
    }
}
