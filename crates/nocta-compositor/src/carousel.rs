//! Dia-Karussell (D-231): die offenen Fenster als Dias in einem Rundmagazin, gedacht für den
//! Finger. Vom unteren Rand hochwischen und halten (touch.rs) öffnet es.
//!
//! Die Dias stecken hochkant im Drehteller, man sieht ihre Rücken mit Symbol und Name und durch die
//! Perspektive ein Stück vom Fensterbild. Das Dia in der Mitte wird herausgedrückt und dreht sich mit
//! dem Bild nach vorn; wie weit, hängt nur von der Drehung ab, es folgt also dem Finger.
//! - zur Seite wischen dreht, mit Schwung mehrere Dias weit
//! - antippen öffnet das Fenster, auch ein Dia an der Seite (es kommt dabei nach vorn)
//! - ein Dia hochschieben schließt sein Fenster
//! - daneben tippen oder Escape: zurück
//!
//! Der Teller ist immer voll: Fächer ohne Fenster tragen leere Dias, an denen er nie stehen bleibt.
//! Geometrie und Zeichnung: carousel_scene.rs, Bilder: carousel_art.rs.

use crate::carousel_scene::{add, mix, mul, Camera, Plane, Quad, Tex, V3};
use crate::decorations::WindowData;
use crate::render::{NoctaElement, SceneCapture, WinElement};
use crate::state::Nocta;
use nocta_design::motion::Anim;
use nocta_design::tokens;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::backend::renderer::element::utils::{Relocate, RelocateRenderElement, RescaleRenderElement};
use smithay::backend::renderer::element::{AsRenderElements, Id, Kind};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::desktop::Window;
use smithay::output::Output;
use smithay::utils::{IsAlive, Logical, Physical, Point, Rectangle, Scale, Transform, SERIAL_COUNTER};
use std::cell::{Cell, RefCell};
use std::f64::consts::{FRAC_PI_2, TAU};
use std::rc::Rc;
use std::time::{Duration, Instant};

const AREA: &str = "switcher";
/// So viele Fächer hat der Teller mindestens
const SLOTS: usize = 24;
/// Ab diesem Weg (logische Pixel) ist es Wischen statt Tippen
const SLOP: f64 = 10.0;
/// So weit hochgeschoben (Anteil der Bildschirmhöhe) schließt das Loslassen das Fenster
const CLOSE_AT: f64 = 0.16;
/// So schnell hochgeschnipst (Bildschirmhöhen je Sekunde) schließt es auch auf kürzerem Weg
const CLOSE_SPEED: f64 = 0.9;
/// Fragt ein Programm vor dem Schließen nach, kommt sein Dia nach dieser Zeit zurück
const CLOSE_WAIT: Duration = Duration::from_millis(1500);
/// So viele Fensterbilder entstehen höchstens je Bild, damit das Öffnen nicht ruckt
const FACES_PER_FRAME: usize = 3;
/// Bilder der Dias im Teller laufen in diesem Abstand mit, das vordere in jedem Bild
const FACE_REST: Duration = Duration::from_millis(500);
/// Neigung der Kamera auf den Teller
const PITCH: f64 = 0.23;

fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Wie weit ist ein Dia herausgehoben, das `x` Fächer neben der Mitte steckt?
fn lifted(x: f64) -> f64 {
    ((0.5 - x.abs()) / 0.44).clamp(0.0, 1.0)
}

/// Abstand von Fach `slot` zur Mitte auf dem kürzeren Weg um den Teller
fn wrap(x: f64, slots: usize) -> f64 {
    let n = slots as f64;
    x - n * (x / n).round()
}

/// Reihenfolge der Fächer: 0, 1, −1, 2, −2 … Das zuletzt benutzte Fenster steht vorn, die nächsten
/// abwechselnd daneben, so ist jedes mit möglichst kurzem Wischen da
fn slot_for(i: usize) -> i32 {
    let k = i.div_ceil(2) as i32;
    if i % 2 == 1 {
        k
    } else {
        -k
    }
}

/// Maße, abgeleitet aus der Bildschirmgröße (logische Punkte)
#[derive(Clone, Copy, Debug)]
struct Shape {
    cam: Camera,
    /// Skalierung des Bildschirms
    scale: f64,
    slots: usize,
    /// Dia im Teller: Breite (Tiefe im Teller), Höhe, Dicke
    slide: (f64, f64, f64),
    /// Außenradius des Tellers bis zu den Rücken
    radius: f64,
    /// Mitte des vordersten Dias im Teller
    ring_y: f64,
    /// Gehobenes Dia: Mitte und Vergrößerung
    card: V3,
    zoom: f64,
}

impl Shape {
    fn new(size: (f64, f64), scale: f64, slots: usize) -> Shape {
        let (w, h) = size;
        let aspect = (w / h).clamp(0.85, 1.8);
        // Gehobenes Dia auf ganze Gerätepixel, damit sein Bild scharf ist
        let even = |v: f64| (v * scale / 2.0).round() * 2.0 / scale;
        let ch = even((0.45 * h).min(0.8 * w / aspect));
        let cw = even(ch * aspect);
        let cam = Camera { d: 2.2 * h.max(0.7 * w), size };
        let sh = 0.65 * ch;
        let zoom = ch / sh;
        let sw = cw / zoom;
        let radius = (2.6 * sh).min((0.62 * w).max(1.25 * sw));
        let step = TAU / slots as f64;
        let thick = (0.15 * sh).min((radius - sw) * step * 0.8);
        let z = cam.d * (1.0 - 1.0 / zoom);
        // Knapp über den Rücken im Teller, damit deren Symbole frei bleiben; auf ganze Pixel
        let top = ((h * 0.565 - ch) * scale).round() / scale;
        let left = ((w - cw) / 2.0 * scale).round() / scale;
        let k = 1.0 / zoom;
        let card = [(left + cw / 2.0 - w / 2.0) * k, (h / 2.0 - top - ch / 2.0) * k, z];
        Shape { cam, scale, slots, slide: (sw, sh, thick), radius, ring_y: -0.275 * h, card, zoom }
    }

    fn step(&self) -> f64 {
        TAU / self.slots as f64
    }

    /// Fingerweg je Fach: Die vorderen Rücken bleiben unter dem Finger
    fn per_slot(&self) -> f64 {
        self.radius * self.step()
    }

    /// Größe des gehobenen Dias in Gerätepixeln
    fn face_size(&self) -> (i32, i32) {
        let px = |v: f64| ((v * self.zoom * self.scale).round() as i32).max(8);
        (px(self.slide.0), px(self.slide.1))
    }

    /// Loch im Rahmen (Gerätepixel) für ein Fenster der Größe `win`: im Seitenverhältnis eingepasst
    fn hole(&self, win: Option<(i32, i32)>) -> (f32, f32, f32, f32) {
        let (w, h) = self.face_size();
        let b = (h as f64 * 0.034).round();
        let (iw, ih) = (w as f64 - 2.0 * b, h as f64 - 2.0 * b);
        let Some((ww, wh)) = win.filter(|(w, h)| *w > 0 && *h > 0) else { return (b as f32, b as f32, iw as f32, ih as f32) };
        let f = (iw / ww as f64).min(ih / wh as f64);
        let (hw, hh) = ((ww as f64 * f).round(), (wh as f64 * f).round());
        (((w as f64 - hw) / 2.0).round() as f32, ((h as f64 - hh) / 2.0).round() as f32, hw as f32, hh as f32)
    }

    fn rotate_x(p: V3, a: f64) -> V3 {
        let (s, c) = a.sin_cos();
        [p[0], p[1] * c - p[2] * s, p[1] * s + p[2] * c]
    }

    /// Punkt des Tellers (Ursprung: Drehachse auf Höhe der Diamitten) → Raum vor der Kamera
    fn ring(&self, p: V3, drop: f64) -> V3 {
        let front = [p[0], p[1], p[2] - self.radius];
        add(Self::rotate_x(front, PITCH), [0.0, self.ring_y - drop, 0.0])
    }

    /// Lage eines Dias, das `x` Fächer neben der Mitte steckt. `drop`: so weit ist der Teller noch
    /// unter dem Bildrand
    fn pose(&self, x: f64, drop: f64) -> Pose {
        let f = lifted(x);
        // Erst herausdrücken, dann nach vorn holen und umdrehen
        let (up, turn) = (smooth(0.0, 0.75, f), smooth(0.22, 1.0, f));
        // Nachbarn machen dem gehobenen Dia Platz
        let phi = self.step() * (x + 0.45 * (2.5 * x).tanh() * (1.0 - turn));
        let (s, c) = phi.sin_cos();
        let (radial, tangent): (V3, V3) = ([s, 0.0, c], [c, 0.0, -s]);
        let at = self.ring(mul(radial, self.radius - self.slide.0 / 2.0), drop);
        // Zur Mitte zeigt immer die Seite, die man schon sieht; genau vorn ist der Wechsel unsichtbar
        let side = if x >= 0.0 { 1.0 } else { -1.0 };
        let (ts, tc) = (turn * FRAC_PI_2).sin_cos();
        let tilt = PITCH * (1.0 - turn);
        let normal = Self::rotate_x(add(mul(tangent, -side * tc), mul(radial, ts)), tilt);
        let spine = Self::rotate_x(add(mul(radial, tc), mul(tangent, side * ts)), tilt);
        let up_dir = Self::rotate_x([0.0, 1.0, 0.0], tilt);
        let center = [
            at[0] * (1.0 - turn) + self.card[0] * turn,
            at[1] * (1.0 - up) + (self.card[1] - drop) * up,
            at[2] * (1.0 - turn) + self.card[2] * turn,
        ];
        // Hinten im Teller wird es dunkel
        let fog = 0.36 + 0.64 * smooth(-0.55, 0.95, c);
        Pose { center, normal, spine, up: up_dir, lift: f, light: fog + (1.0 - fog) * turn }
    }
}

struct Pose {
    center: V3,
    /// Blickrichtung des Fensterbilds
    normal: V3,
    /// Blickrichtung des Rückens
    spine: V3,
    up: V3,
    lift: f64,
    light: f64,
}

fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

struct Face {
    tex: Rc<Tex>,
    key: u64,
    at: Instant,
}

/// Beschriftung eines Dias, neu nur bei anderem Titel oder anderer Größe
struct Art {
    key: (String, String, (i32, i32)),
    spine: Rc<Tex>,
    edge: Rc<Tex>,
    mount: MemoryRenderBuffer,
    label: (MemoryRenderBuffer, (i32, i32)),
}

struct Slide {
    window: Window,
    /// Fach; gleitet, wenn daneben eins frei wird
    slot: Anim,
    /// Hochgeschoben um diesen Anteil der Bildschirmhöhe
    push: Anim,
    /// Schließen erbeten
    closing: Option<Instant>,
    face: RefCell<Option<Face>>,
    art: RefCell<Option<Art>>,
}

impl Slide {
    fn new(window: Window, slot: i32) -> Slide {
        let still = |v: f32| Anim { area: AREA, ..Anim::still(v) };
        Slide { window, slot: still(slot as f32), push: still(0.0), closing: None, face: Default::default(), art: Default::default() }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    Undecided,
    Turn,
    /// Dieses Dia hochschieben
    Push(usize),
    /// Finger, der das Karussell geöffnet hat: dreht nur, tippt nicht
    Opened,
}

struct Drag {
    start: Point<f64, Logical>,
    last: Point<f64, Logical>,
    at: Instant,
    /// Geglättete Geschwindigkeit (Punkte je Sekunde)
    speed: (f64, f64),
    turn: f32,
    hit: Option<Hit>,
    mode: Mode,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Slide(usize),
    /// Leeres Dia oder Teller
    Tray,
}

/// Bilder, die für alle Dias gleich sind
struct Stock {
    face: (i32, i32),
    spine: (i32, i32),
    blank: Rc<Tex>,
    blank_spine: Rc<Tex>,
    edge: Rc<Tex>,
    disc: Rc<Tex>,
    shadow: (Rc<Tex>, (f64, f64)),
    empty: (MemoryRenderBuffer, (i32, i32)),
}

pub struct Carousel {
    output: Output,
    slides: Vec<Slide>,
    /// Drehung in Fächern: Dieses Fach steht vorn
    turn: Anim,
    /// 0 = zu, 1 = ganz offen; dazwischen folgt es dem Finger
    show: Anim,
    /// Ganz geöffnet (nicht nur mit dem Finger angehoben)
    open: bool,
    leaving: bool,
    /// Fenster, aus dessen Platz auf dem Bildschirm das Dia kommt bzw. in den es zurückkehrt
    home: Option<Window>,
    drag: Option<Drag>,
    stock: RefCell<Option<Stock>>,
    /// Gezeichnete Flächen (hinterste zuerst) für Berührungen
    hits: RefCell<Vec<(Quad, Hit)>>,
    /// Es fehlen noch Fensterbilder
    loading: Cell<bool>,
    dim: Id,
    frame: RefCell<Option<Rendered>>,
}

/// Zuletzt gezeichnetes Bild: Inhaltsschlüssel, Element
struct Rendered {
    key: u64,
    image: Box<dyn std::any::Any>,
}

impl Carousel {
    fn slots(&self) -> usize {
        // Auch mit sehr vielen Fenstern bleibt eine Lücke zwischen dem letzten links und rechts
        SLOTS.max(self.slides.len() + 4)
    }

    /// Fach (ohne Umlauf) und Nummer des Dias, das `turn` am nächsten steht
    fn nearest(&self, turn: f64) -> Option<(usize, f64)> {
        let n = self.slots();
        let offset = |s: &Slide| wrap(s.slot.to as f64 - turn, n);
        let near = |a: &(usize, f64), b: &(usize, f64)| a.1.abs().total_cmp(&b.1.abs());
        let (i, x) = self.slides.iter().enumerate().map(|(i, s)| (i, offset(s))).min_by(near)?;
        Some((i, turn + x))
    }

    fn turn_to(&mut self, i: usize, ms: u32, curve: [f32; 4]) {
        let now = self.turn.value() as f64;
        let x = wrap(self.slides[i].slot.to as f64 - now, self.slots());
        self.turn = Anim::new_in(AREA, now as f32, (now + x) as f32, ms, curve);
    }

    /// Lücke nach einem geschlossenen Fenster: Die weiter außen rücken nach
    fn close_gap(&mut self, gap: i32) {
        let m = &tokens().motion;
        let right = self.slides.iter().any(|s| s.slot.to > gap as f32);
        for s in &mut self.slides {
            let k = s.slot.to.round() as i32;
            let to = match gap {
                0 if right && k > 0 => k - 1,
                0 if !right && k < 0 => k + 1,
                g if g > 0 && k > g => k - 1,
                g if g < 0 && k < g => k + 1,
                _ => k,
            };
            if to != k {
                s.slot.retarget(to as f32, m.slow, m.ease_spring);
            }
        }
    }

    fn hit(&self, pos: Point<f64, Logical>) -> Option<Hit> {
        self.hits.borrow().iter().rev().find(|(q, _)| q.hit(pos.x, pos.y).is_some()).map(|(_, h)| *h)
    }

    fn moving(&self) -> bool {
        !self.turn.done()
            || !self.show.done()
            || self.leaving
            || self.loading.get()
            || self.slides.iter().any(|s| !s.slot.done() || !s.push.done() || s.closing.is_some())
    }
}

/// Seite des Fensters `w` auf dem Bildschirm `out`, falls es dort gerade zu sehen ist
fn on_screen(state: &Nocta, w: &Window, out: Rectangle<i32, Logical>) -> Option<Rectangle<f64, Logical>> {
    let r = Rectangle::new(state.space.element_location(w)?, w.geometry().size);
    (r.overlaps(out) && r.size.w > 0 && r.size.h > 0).then(|| Rectangle::new(r.loc - out.loc, r.size).to_f64())
}

impl Nocta {
    /// Karussell auf `output` anlegen, noch zu. Danach `carousel_pull` oder `carousel_open`
    pub fn carousel_begin(&mut self, output: &Output) -> bool {
        if self.is_locked() || self.is_frozen() {
            return false;
        }
        if self.carousel.as_ref().is_some_and(|c| !c.leaving) {
            return true;
        }
        self.switcher = None;
        let slides: Vec<Slide> = self.switch_candidates().into_iter().enumerate().map(|(i, (w, _))| Slide::new(w, slot_for(i))).collect();
        let geo = self.space.output_geometry(output);
        let home = slides.first().map(|s| s.window.clone()).filter(|w| geo.is_some_and(|g| on_screen(self, w, g).is_some()));
        self.free_pointer_for_switcher();
        let still = || Anim { area: AREA, ..Anim::still(0.0) };
        self.carousel = Some(Carousel {
            output: output.clone(),
            slides,
            turn: still(),
            show: still(),
            open: false,
            leaving: false,
            home,
            drag: None,
            stock: Default::default(),
            hits: Default::default(),
            loading: Cell::new(true),
            dim: Id::new(),
            frame: Default::default(),
        });
        self.needs_redraw = true;
        true
    }

    /// Finger zieht es hoch: `p` 0…1
    pub fn carousel_pull(&mut self, p: f64) {
        if let Some(c) = self.carousel.as_mut().filter(|c| !c.open && !c.leaving) {
            c.show = Anim { area: AREA, ..Anim::still(p as f32) };
            self.needs_redraw = true;
        }
    }

    /// Ganz aufmachen
    pub fn carousel_open(&mut self) {
        let m = &tokens().motion;
        let Some(c) = self.carousel.as_mut().filter(|c| !c.open && !c.leaving) else { return };
        c.open = true;
        c.show = Anim::new_in(AREA, c.show.value(), 1.0, m.slow + m.fast, m.ease_out);
        self.osk_dismiss();
        self.needs_redraw = true;
    }

    /// Zugehen, ohne etwas zu wählen
    pub fn carousel_cancel(&mut self) {
        let m = &tokens().motion;
        let Some(c) = self.carousel.as_mut().filter(|c| !c.leaving) else { return };
        c.drag = None;
        // Das Fenster vom Anfang kehrt an seinen Platz zurück, dafür dreht der Teller zu ihm
        if let Some(i) = c.home.as_ref().and_then(|h| c.slides.iter().position(|s| &s.window == h)) {
            c.turn_to(i, m.normal, m.ease_out);
        }
        c.show = Anim::new_in(AREA, c.show.value(), 0.0, m.slow, m.ease_standard);
        c.leaving = true;
        self.needs_redraw = true;
    }

    /// Fenster von Dia `i` öffnen: Es kommt nach vorn und wächst an seinen Platz
    fn carousel_pick(&mut self, i: usize) {
        let m = &tokens().motion;
        let Some(c) = self.carousel.as_mut().filter(|c| !c.leaving) else { return };
        let Some(w) = c.slides.get(i).map(|s| s.window.clone()) else { return };
        let turned = wrap(c.slides[i].slot.to as f64 - c.turn.value() as f64, c.slots()).abs();
        c.drag = None;
        c.turn_to(i, m.slow, m.ease_out);
        c.show = Anim::new_in(AREA, c.show.value(), 0.0, m.slow + if turned > 0.5 { m.normal } else { 0 }, m.ease_standard);
        c.leaving = true;
        c.home = Some(w.clone());
        self.unminimize(&w);
        // Das Zurückholen aus dem Dock wäre eine zweite Animation an derselben Stelle
        *WindowData::get(&w).anim.0.borrow_mut() = None;
        if self.space.elements().any(|e| e == &w) {
            self.focus_window(&w, SERIAL_COUNTER.next_serial());
        }
        self.settle_pointer_after_switch();
        self.needs_redraw = true;
    }

    /// Eingabetaste: das vordere Fenster öffnen
    pub fn carousel_commit(&mut self) {
        match self.carousel.as_ref().and_then(|c| c.nearest(c.turn.to as f64)) {
            Some((i, _)) => self.carousel_pick(i),
            None => self.carousel_cancel(),
        }
    }

    /// Pfeiltasten und Mausrad: zum nächsten Fenster in Richtung `dir`
    pub fn carousel_step(&mut self, dir: i32) {
        let m = &tokens().motion;
        let Some(c) = self.carousel.as_mut().filter(|c| !c.leaving) else { return };
        let (n, from) = (c.slots(), c.turn.to as f64);
        let ahead = |s: &Slide| ((s.slot.to as f64 - from) * dir as f64).rem_euclid(n as f64);
        let next = c.slides.iter().map(ahead).filter(|d| *d > 0.5 && *d < n as f64 - 0.5).min_by(f64::total_cmp);
        if let Some(d) = next {
            c.turn.retarget((from + d * dir as f64) as f32, m.slow, m.ease_out);
            self.needs_redraw = true;
        }
    }

    /// Fängt das Karussell gerade alle Eingaben ab?
    pub fn carousel_active(&self) -> bool {
        self.carousel.as_ref().is_some_and(|c| c.open && !c.leaving)
    }

    pub fn carousel_down(&mut self, pos: Point<f64, Logical>, opened: bool) {
        let Some(c) = self.carousel.as_mut() else { return };
        let Some(geo) = self.space.output_geometry(&c.output) else { return };
        let pos = pos - geo.loc.to_f64();
        // Drehenden Teller anhalten
        c.turn = Anim { area: AREA, ..Anim::still(c.turn.value()) };
        let hit = c.hit(pos);
        let mode = if opened { Mode::Opened } else { Mode::Undecided };
        c.drag = Some(Drag { start: pos, last: pos, at: Instant::now(), speed: (0.0, 0.0), turn: c.turn.value(), hit, mode });
        self.needs_redraw = true;
    }

    pub fn carousel_move(&mut self, pos: Point<f64, Logical>) {
        let Some(c) = self.carousel.as_mut() else { return };
        let Some(geo) = self.space.output_geometry(&c.output) else { return };
        let shape = Shape::new((geo.size.w as f64, geo.size.h as f64), 1.0, c.slots());
        let Some(d) = c.drag.as_mut() else { return };
        let pos = pos - geo.loc.to_f64();
        let now = Instant::now();
        let dt = (now.duration_since(d.at).as_secs_f64() / nocta_design::motion::slowdown() as f64).max(0.002);
        // Gleitendes Mittel über rund 50 ms, unabhängig vom Takt des Touchscreens
        let k = 1.0 - (-dt / 0.05).exp();
        let v = ((pos.x - d.last.x) / dt, (pos.y - d.last.y) / dt);
        d.speed = (d.speed.0 + (v.0 - d.speed.0) * k, d.speed.1 + (v.1 - d.speed.1) * k);
        (d.last, d.at) = (pos, now);
        let way = pos - d.start;
        if d.mode == Mode::Undecided && way.x.hypot(way.y) >= SLOP {
            d.mode = match d.hit {
                Some(Hit::Slide(i)) if -way.y > way.x.abs() => Mode::Push(i),
                _ => Mode::Turn,
            };
        }
        match d.mode {
            Mode::Turn | Mode::Opened => {
                c.turn = Anim { area: AREA, ..Anim::still((d.turn as f64 - way.x / shape.per_slot()) as f32) };
            }
            Mode::Push(i) => {
                if let Some(s) = c.slides.get_mut(i).filter(|s| s.closing.is_none()) {
                    s.push = Anim { area: AREA, ..Anim::still((-way.y / geo.size.h as f64).max(0.0) as f32) };
                }
            }
            Mode::Undecided => {}
        }
        self.needs_redraw = true;
    }

    /// Finger ab. `cancelled`: Berührung verworfen, nichts auslösen
    pub fn carousel_up(&mut self, cancelled: bool) {
        let m = &tokens().motion;
        let Some(c) = self.carousel.as_mut() else { return };
        let Some(d) = c.drag.take() else { return };
        self.needs_redraw = true;
        let Some(geo) = self.space.output_geometry(&c.output) else { return };
        let shape = Shape::new((geo.size.w as f64, geo.size.h as f64), 1.0, c.slots());
        let slow = nocta_design::motion::slowdown() as f64;
        // Wer vor dem Loslassen ruht, hat keinen Schwung mehr
        let still = cancelled || d.at.elapsed().as_secs_f64() / slow > 0.09;
        let speed = if still { (0.0, 0.0) } else { d.speed };
        let mut pick = None;
        match d.mode {
            Mode::Undecided if !cancelled => match d.hit {
                Some(Hit::Slide(i)) => pick = Some(i),
                Some(Hit::Tray) => {}
                None => return self.carousel_cancel(),
            },
            Mode::Push(i) => {
                let Some(s) = c.slides.get_mut(i).filter(|s| s.closing.is_none()) else { return };
                let far = s.push.value() as f64 > CLOSE_AT || -speed.1 / geo.size.h as f64 > CLOSE_SPEED;
                if far && !cancelled {
                    s.push = Anim::new_in(AREA, s.push.value(), 1.0, m.slow, m.ease_out);
                    s.closing = Some(Instant::now());
                    let w = s.window.clone();
                    if let Some(t) = w.toplevel() {
                        t.send_close();
                    } else if let Some(x) = w.x11_surface() {
                        let _ = x.close();
                    }
                } else {
                    s.push.retarget(0.0, m.normal, m.ease_spring);
                }
            }
            _ => {}
        }
        if let Some(i) = pick {
            return self.carousel_pick(i);
        }
        // Ausrollen und auf dem nächsten Fenster stehen bleiben
        let now = c.turn.value() as f64;
        let v = -speed.0 / shape.per_slot();
        let Some((mut i, _)) = c.nearest(now + v * 0.22) else { return };
        if c.nearest(d.turn as f64).is_some_and(|(j, _)| j == i) && v.abs() > 2.0 {
            // Kurz geschnipst: wenigstens eins weiter, wenn dort eins steckt
            if let Some((j, x)) = c.nearest(d.turn as f64 + v.signum() * 1.2) {
                if (x - d.turn as f64) * v > 0.0 {
                    i = j;
                }
            }
        }
        let far = wrap(c.slides[i].slot.to as f64 - now, c.slots()).abs();
        c.turn_to(i, m.slow + (far * 90.0).min(600.0) as u32, m.ease_out);
    }

    /// Nach jedem Bild: Fenster nachführen, die auf- oder zugegangen sind. `true`, solange sich etwas
    /// bewegt
    pub fn carousel_tick(&mut self) -> bool {
        if self.carousel.is_none() {
            return false;
        }
        let open: Vec<Window> = self.switch_candidates().into_iter().map(|(w, _)| w).collect();
        let Some(c) = self.carousel.as_mut() else { return false };
        if c.leaving && c.show.done() {
            self.carousel = None;
            self.needs_redraw = true;
            return false;
        }
        let m = &tokens().motion;
        // Geschlossene Fenster: Dia weg, sobald es oben hinaus ist, die anderen rücken nach
        while let Some(i) = c.slides.iter().position(|s| s.push.done() && !(s.window.alive() && open.contains(&s.window))) {
            let gone = c.slides.remove(i);
            // Nummern in einer laufenden Berührung stimmen nicht mehr
            if let Some(d) = c.drag.as_mut() {
                d.hit = Some(Hit::Tray);
                if let Mode::Push(_) = d.mode {
                    d.mode = Mode::Turn;
                }
            }
            c.close_gap(gone.slot.to.round() as i32);
            if c.drag.is_none() && !c.leaving {
                if let Some((j, _)) = c.nearest(c.turn.to as f64) {
                    c.turn_to(j, m.slow, m.ease_out);
                }
            }
        }
        // Fragt das Programm erst nach („Speichern?“), kommt sein Dia zurück
        for s in &mut c.slides {
            if s.closing.is_some_and(|t| t.elapsed() > CLOSE_WAIT.mul_f32(nocta_design::motion::slowdown())) {
                s.closing = None;
                s.push.retarget(0.0, m.slow, m.ease_spring);
            }
        }
        // Neue Fenster (auch diese Nachfrage) stecken sich außen dazu
        for w in open {
            if !c.slides.iter().any(|s| s.window == w) {
                let taken = |k: i32| c.slides.iter().any(|s| s.slot.to.round() as i32 == k);
                let free = (0..).map(slot_for).find(|k| !taken(*k)).unwrap_or(0);
                c.slides.push(Slide::new(w, free));
                self.needs_redraw = true;
            }
        }
        c.moving()
    }

    /// Minimierte Fenster im Karussell weiterlaufen lassen (die anderen bekommen ihren Takt ohnehin)
    pub fn carousel_send_frames(&self, output: &Output, time: Duration) {
        let Some(c) = self.carousel.as_ref().filter(|c| &c.output == output) else { return };
        for (w, _) in self.minimized.iter().filter(|(w, _)| c.slides.iter().any(|s| &s.window == w)) {
            w.send_frame(output, time, Some(FACE_REST), |_, _| Some(output.clone()));
        }
    }

    /// Für IPC und Tests
    pub fn carousel_state(&self) -> serde_json::Value {
        use serde_json::json;
        let Some(c) = &self.carousel else { return json!({"ok": true, "active": false}) };
        let hits = c.hits.borrow();
        let front = c.nearest(c.turn.to as f64).map(|(i, _)| i);
        let slides: Vec<_> = c
            .slides
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let boxes = hits.iter().filter(|(_, h)| *h == Hit::Slide(i)).map(|(q, _)| q.bounds);
                let area = boxes.reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]);
                json!({"title": crate::decorations::window_title(&s.window), "app_id": Nocta::app_id_of(&s.window),
                    "slot": s.slot.to, "front": front == Some(i), "bounds": area})
            })
            .collect();
        json!({"ok": true, "active": true, "open": c.open, "leaving": c.leaving, "show": c.show.value(), "turn": c.turn.value(),
            "slots": c.slots(), "slides": slides, "moving": c.moving()})
    }
}

fn buffer(f: &crate::chrome::Frame) -> (MemoryRenderBuffer, (i32, i32)) {
    (MemoryRenderBuffer::from_slice(&f.pixels, Fourcc::Argb8888, f.size, 1, Transform::Normal, None), f.size)
}

fn stock(shape: &Shape) -> Stock {
    use crate::carousel_art as art;
    let face = shape.face_size();
    let spine = spine_size(shape);
    // Leere Dias sind nie groß zu sehen
    let small = (face.0 / 2, face.1 / 2);
    let hole = shape.hole(None);
    let half = (hole.0 / 2.0, hole.1 / 2.0, hole.2 / 2.0, hole.3 / 2.0);
    let k = shape.scale.ceil() as i32;
    Stock {
        face,
        spine,
        blank: art::blank(small, half),
        blank_spine: art::blank_spine(spine),
        edge: art::edge(None),
        disc: art::disc(768, shape.slots),
        shadow: art::shadow(shape.slide.0 / shape.slide.1),
        empty: buffer(&art::label(nocta_i18n::tr("Keine offenen Apps"), None, 400, k)),
    }
}

/// Rücken in der Auflösung, in der er vorn im Teller steht
fn spine_size(shape: &Shape) -> (i32, i32) {
    let px = |v: f64| ((v * shape.scale).round() as i32).max(4);
    (px(shape.slide.2), px(shape.slide.1))
}

fn art_for(w: &Window, shape: &Shape) -> Art {
    use crate::carousel_art as art;
    let app = Nocta::app_id_of(w);
    let title = crate::decorations::window_title(w);
    let name = crate::app_icon::name_for_app_id(&app).unwrap_or_else(|| if title.is_empty() { app.clone() } else { title.clone() });
    let geo = w.geometry().size;
    let icon = crate::app_icon::for_app_id(&app, 128);
    let tint = art::tint(icon.as_ref(), &app);
    let face = shape.face_size();
    let k = shape.scale.ceil() as i32;
    let text = if title.is_empty() { &name } else { &title };
    let max_w = (shape.slide.0 * shape.zoom) as i32;
    Art {
        spine: art::spine(spine_size(shape), &name, &app, icon.as_ref(), tint),
        edge: art::edge(Some(tint)),
        mount: buffer(&art::mount(face, shape.hole(Some((geo.w, geo.h))), tint)).0,
        label: buffer(&art::label(text, Some((&app, icon.as_ref())), max_w, k)),
        key: (title, app, (geo.w, geo.h)),
    }
}

/// Fensterbild samt Rahmen als Textur, neu nur bei neuem Inhalt
fn draw_face<R>(renderer: &mut R, w: &Window, mount: &MemoryRenderBuffer, shape: &Shape, old: Option<&Face>) -> Option<Face>
where
    R: SceneCapture,
    R::TextureId: Clone + Send + 'static,
{
    let geo = w.geometry();
    let (size, hole) = (shape.face_size(), shape.hole(Some((geo.size.w, geo.size.h))));
    let mut out: Vec<NoctaElement<R>> = Vec::new();
    let top = MemoryRenderBufferRenderElement::from_buffer(renderer, (0.0, 0.0), mount, None, None, None, Kind::Unspecified).ok()?;
    out.push(NoctaElement::Memory(top));
    let f = hole.2 as f64 / geo.size.w.max(1) as f64;
    let at = (hole.0 as f64 - geo.loc.x as f64 * f, hole.1 as f64 - geo.loc.y as f64 * f);
    let at: Point<i32, Physical> = (at.0.round() as i32, at.1.round() as i32).into();
    let elems: Vec<WaylandSurfaceRenderElement<R>> = w.render_elements(renderer, at, Scale::from(1.0), 1.0);
    out.extend(elems.into_iter().map(|e| {
        let r = RescaleRenderElement::from_element(WinElement::Surface(e), at, Scale::from(f));
        NoctaElement::Anim(RelocateRenderElement::from_element(r, (0, 0), Relocate::Relative))
    }));
    let key = crate::render::scene_key(&out, size, 1.0);
    let tex = match old.filter(|o| o.key == key && o.tex.size == size) {
        Some(o) => o.tex.clone(),
        None => {
            let c = tokens().color("surface-sunken");
            renderer.picture(&out, size, [c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0, 1.0])?
        }
    };
    Some(Face { tex, key, at: Instant::now() })
}

/// Schild über einem gehobenen Dia: Puffer, Größe in Pixeln, Mitte und Unterkante, Deckkraft
type Label = (MemoryRenderBuffer, (i32, i32), (f64, f64), f32);

/// Flächen des Tellers, hinterste zuerst
fn scene(state: &Nocta, c: &Carousel, shape: &Shape, st: &Stock, out: Rectangle<i32, Logical>) -> (Vec<(Quad, Option<Hit>)>, Vec<Label>) {
    let show = c.show.value() as f64;
    let turn = c.turn.value() as f64;
    let (sw, sh, th) = shape.slide;
    let height = out.size.h as f64;
    let drop = (1.0 - show) * 0.62 * height;
    let mut quads: Vec<(Quad, Option<Hit>)> = Vec::new();
    // Drehteller, dreht sich mit
    let r = shape.radius * 1.05;
    let (s, k) = (-turn * shape.step()).sin_cos();
    let spin = |x: f64, z: f64| [x * k + z * s, -sh / 2.0, -x * s + z * k];
    let (a, b, d) = (spin(-r, -r), spin(r, -r), spin(-r, r));
    let [a, b, d] = [a, b, d].map(|p| shape.ring(p, drop));
    let plane = Plane { at: a, u: add(b, mul(a, -1.0)), v: add(d, mul(a, -1.0)) };
    quads.extend(Quad::new(&shape.cam, &plane, &st.disc).map(|q| (q, Some(Hit::Tray))));
    // Alle Fächer, das hinterste zuerst, das gehobene zuletzt
    let n = shape.slots;
    let mut items: Vec<(f64, Option<usize>)> =
        c.slides.iter().enumerate().map(|(i, s)| (wrap(s.slot.value() as f64 - turn, n), Some(i))).collect();
    for f in 0..n {
        // Neben gleitenden Dias kurz keins, sonst steckten zwei in einem Fach
        if !c.slides.iter().any(|s| wrap(s.slot.value() as f64 - f as f64, n).abs() < 0.7) {
            items.push((wrap(f as f64 - turn, n), None));
        }
    }
    items.sort_by(|a, b| b.0.abs().total_cmp(&a.0.abs()));
    let mut labels = Vec::new();
    for (x, i) in items {
        let slide = i.map(|i| &c.slides[i]);
        let push = slide.map_or(0.0, |s| s.push.value() as f64);
        // Leere Dias bleiben stecken
        let mut pose = if slide.is_some() { shape.pose(x, drop) } else { resting(shape, x, drop) };
        let k = if pose.lift > 0.0 { 1.0 / shape.zoom } else { 1.0 };
        pose.center[1] += push * height * k;
        let alpha = 1.0 - smooth(0.25, 0.7, push);
        if alpha <= 0.0 {
            continue;
        }
        let hit = Some(i.map_or(Hit::Tray, Hit::Slide));
        let art = slide.map(|s| s.art.borrow());
        let art = art.as_ref().and_then(|a| a.as_ref());
        let face = slide.map(|s| s.face.borrow());
        let image = match (&face, slide) {
            (Some(f), _) if f.is_some() => f.as_ref().unwrap().tex.clone(),
            _ => st.blank.clone(),
        };
        let front = add(pose.center, mul(pose.normal, th / 2.0));
        let mut plane = Plane::centered(front, cross(pose.up, pose.normal), pose.up, sw, sh);
        let radius = smooth(0.55, 1.0, pose.lift) * sh * 0.035;
        let gloss = (1.5 - 1.9 * smooth(0.1, 1.0, pose.lift), 0.16 * (1.0 - smooth(0.85, 1.0, pose.lift)));
        // Vom Platz des Fensters auf dem Bildschirm in den Teller (und zurück)
        let home = slide.filter(|s| c.home.as_ref() == Some(&s.window) && show < 1.0).and_then(|s| on_screen(state, &s.window, out));
        if let Some(rect) = home {
            let t = show.clamp(0.0, 1.0);
            let (fw, fh) = shape.face_size();
            let g = slide.map(|s| s.window.geometry().size).unwrap_or_default();
            let hole = shape.hole(Some((g.w, g.h)));
            // Ganzer Rahmen so groß, dass sein Loch genau auf dem Fenster liegt
            let (w, h) = (rect.size.w * fw as f64 / hole.2 as f64, rect.size.h * fh as f64 / hole.3 as f64);
            let at = shape.cam.unproject(rect.loc.x - w * hole.0 as f64 / fw as f64, rect.loc.y - h * hole.1 as f64 / fh as f64);
            // Der gehobene Platz ohne die Verschiebung des noch versenkten Tellers
            let seat = plane.shift([0.0, drop * smooth(0.0, 0.75, pose.lift), 0.0]);
            plane = Plane { at, u: [w, 0.0, 0.0], v: [0.0, -h, 0.0] }.lerp(&seat, t);
        }
        if pose.lift > 0.3 {
            let (tex, (px, py)) = &st.shadow;
            let (u, v) = (mul(plane.u, 1.0 + 2.0 * px), mul(plane.v, 1.0 + 2.0 * py));
            let at = add(plane.at, add(mul(plane.u, -px), mul(plane.v, -py)));
            if let Some(mut q) = Quad::new(&shape.cam, &Plane { at, u, v }, tex) {
                q.alpha = alpha * smooth(0.3, 1.0, pose.lift) * show.clamp(0.0, 1.0);
                quads.push((q, None));
            }
        }
        let mut faces = Vec::new();
        if home.is_none() {
            // Schmalseiten: Rücken, Innenkante, Oberseite; Rückseite mit demselben Bild
            let (spine, edge) = match art {
                Some(a) => (&a.spine, &a.edge),
                None => (&st.blank_spine, &st.edge),
            };
            let side = |dir: V3, tex: &Rc<Tex>, w: f64, off: f64, light: f64| {
                let p = Plane::centered(add(pose.center, mul(dir, off)), cross(pose.up, dir), pose.up, w, sh);
                Quad::new(&shape.cam, &p, tex).map(|mut q| {
                    q.light = light * pose.light;
                    q
                })
            };
            let lit = |dir: V3, dark: f64| dark + (1.0 - dark) * dir[2].max(0.0);
            let (n, sp) = (pose.normal, pose.spine);
            faces.extend(side(mul(n, -1.0), &image, sw, th / 2.0, lit(mul(n, -1.0), 0.5)));
            faces.extend(side(mul(sp, -1.0), edge, th, sw / 2.0, 0.6));
            faces.extend(side(sp, spine, th, sw / 2.0, lit(sp, 0.6)));
            let right = cross(pose.up, n);
            let corner = add(pose.center, add(mul(pose.up, sh / 2.0), add(mul(right, -sw / 2.0), mul(n, -th / 2.0))));
            if let Some(mut q) = Quad::new(&shape.cam, &Plane { at: corner, u: mul(right, sw), v: mul(n, th) }, edge) {
                q.light = 1.25 * pose.light;
                faces.push(q);
            }
        }
        if let Some(mut q) = Quad::new(&shape.cam, &plane, &image) {
            let l = 0.5 + 0.5 * pose.normal[2].max(0.0);
            q.light = l * pose.light;
            q.radius = radius;
            q.gloss = gloss;
            // Über dem echten Fenster ausblenden, damit der Rahmen nicht hart verschwindet
            q.alpha = if home.is_some() { smooth(0.0, 0.16, show) } else { 1.0 };
            faces.push(q);
        }
        for mut q in faces {
            q.alpha *= alpha;
            quads.push((q, hit));
        }
        let strength = smooth(0.7, 1.0, pose.lift) * smooth(0.55, 1.0, show) * alpha;
        if let (Some(a), true) = (art, strength > 0.0) {
            let [l, t, r, _] = quads.last().map(|(q, _)| q.bounds).unwrap_or_default();
            labels.push((a.label.0.clone(), a.label.1, ((l + r) / 2.0, t - 14.0), strength as f32));
        }
    }
    if c.slides.is_empty() {
        let at = (out.size.w as f64 / 2.0, height * 0.42);
        labels.push((st.empty.0.clone(), st.empty.1, at, smooth(0.4, 1.0, show) as f32));
    }
    (quads, labels)
}

/// Lage eines Dias, das im Teller bleibt, auch in der Mitte
fn resting(shape: &Shape, x: f64, drop: f64) -> Pose {
    // Außerhalb der Mitte ist die Lage dieselbe; dort ohnehin nie gehoben
    let side = if x >= 0.0 { 1.0 } else { -1.0 };
    let edge = shape.pose(0.5 * side, drop);
    if x.abs() >= 0.5 {
        return shape.pose(x, drop);
    }
    let mid = shape.ring([0.0, 0.0, shape.radius - shape.slide.0 / 2.0], drop);
    let t = x.abs() * 2.0;
    let phi = shape.step() * (0.5 + 0.45 * 1.25f64.tanh()) * t * side;
    let (s, c) = phi.sin_cos();
    Pose {
        center: mix(mid, edge.center, t),
        normal: Shape::rotate_x([-side * c, 0.0, side * s], PITCH),
        spine: Shape::rotate_x([s, 0.0, c], PITCH),
        ..edge
    }
}

fn scene_hash(quads: &[(Quad, Option<Hit>)], size: (i32, i32)) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    size.hash(&mut h);
    for (q, _) in quads {
        (Rc::as_ptr(&q.tex) as usize).hash(&mut h);
        for v in q.bounds.iter().chain([&q.light, &q.alpha, &q.radius, &q.gloss.0, &q.gloss.1]) {
            v.to_bits().hash(&mut h);
        }
    }
    h.finish()
}

/// Karussell über allem anderen. `backdrop`: Hintergrundbild mit der gegebenen Deckkraft
pub fn elements<R>(
    renderer: &mut R,
    state: &Nocta,
    output: &Output,
    backdrop: impl FnOnce(&mut R, f32) -> Vec<NoctaElement<R>>,
) -> Vec<NoctaElement<R>>
where
    R: SceneCapture,
    R::TextureId: Clone + Send + 'static,
{
    let Some(c) = state.carousel.as_ref().filter(|c| &c.output == output) else { return Vec::new() };
    let Some(geo) = state.space.output_geometry(output) else { return Vec::new() };
    let scale = output.current_scale().fractional_scale();
    let shape = Shape::new((geo.size.w as f64, geo.size.h as f64), scale, c.slots());
    let mut stock_slot = c.stock.borrow_mut();
    if stock_slot.as_ref().is_none_or(|s| s.face != shape.face_size() || s.spine != spine_size(&shape)) {
        *stock_slot = Some(stock(&shape));
    }
    let Some(st) = stock_slot.as_ref() else { return Vec::new() };
    // Beschriftungen und Fensterbilder, die vorderen zuerst
    let turn = c.turn.value() as f64;
    let away = |s: &Slide| wrap(s.slot.value() as f64 - turn, c.slots()).abs();
    let mut order: Vec<&Slide> = c.slides.iter().filter(|s| s.window.alive()).collect();
    order.sort_by(|a, b| away(a).total_cmp(&away(b)));
    let (mut budget, mut missing) = (FACES_PER_FRAME, false);
    for s in order {
        let g = s.window.geometry().size;
        if g.w <= 0 || g.h <= 0 {
            continue; // schließt gerade: letztes Bild behalten
        }
        let mut art = s.art.borrow_mut();
        let key = (crate::decorations::window_title(&s.window), Nocta::app_id_of(&s.window), (g.w, g.h));
        let face = shape.face_size();
        let mut slot = s.face.borrow_mut();
        let resized = slot.as_ref().is_some_and(|f| f.tex.size != face);
        let fresh = slot.is_none() || resized;
        let due = fresh || away(s) < 0.5 || slot.as_ref().is_some_and(|f| f.at.elapsed() >= FACE_REST);
        if !due {
            continue;
        }
        if fresh {
            if budget == 0 {
                missing = true;
                continue;
            }
            budget -= 1;
        }
        if resized || art.as_ref().is_none_or(|a| a.key != key) {
            *art = Some(art_for(&s.window, &shape));
        }
        let Some(a) = art.as_ref() else { continue };
        if let Some(f) = draw_face(renderer, &s.window, &a.mount, &shape, slot.as_ref()) {
            *slot = Some(f);
        }
    }
    c.loading.set(missing);
    let (quads, labels) = scene(state, c, &shape, st, geo);
    let size = geo.size.to_f64().to_physical(scale).to_i32_round::<i32>();
    let size = (size.w, size.h);
    let mut out: Vec<NoctaElement<R>> = Vec::new();
    for (buf, (w, h), (cx, bottom), alpha) in labels {
        let k = scale.ceil();
        let (lw, lh) = (w as f64 / k, h as f64 / k);
        let at = (((cx - lw / 2.0) * scale).round(), ((bottom - lh) * scale).round());
        let src = Rectangle::from_size((w as f64, h as f64).into());
        let to = (lw.round() as i32, lh.round() as i32).into();
        if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(renderer, at, &buf, Some(alpha), Some(src), Some(to), Kind::Unspecified)
        {
            out.push(NoctaElement::Memory(e));
        }
    }
    // Bild des Tellers: auf der GPU, sonst gerechnet; neu nur, wenn sich etwas bewegt hat
    let key = scene_hash(&quads, size);
    let plain: Vec<Quad> = quads.iter().map(|(q, _)| q.clone()).collect();
    let mut frame = c.frame.borrow_mut();
    if frame.as_ref().is_none_or(|f| f.key != key) {
        let image: Box<dyn std::any::Any> = match renderer.draw_planes(&plain, size, scale) {
            Some(t) => Box::new((t, Id::new())),
            None => {
                let (px, size) = crate::carousel_scene::raster(&plain, shape.cam.size, scale);
                Box::new((MemoryRenderBuffer::from_slice(&px, Fourcc::Argb8888, size, 1, Transform::Normal, None), size))
            }
        };
        *frame = Some(Rendered { key, image });
    }
    if let Some(f) = frame.as_ref() {
        if let Some(t) = f.image.downcast_ref::<(R::TextureId, Id)>() {
            out.push(NoctaElement::Texture(crate::decorations::texture_element(renderer, t, (0, 0).into(), geo.size, scale)));
        } else if let Some((buf, (w, h))) = f.image.downcast_ref::<(MemoryRenderBuffer, (i32, i32))>() {
            let src = Rectangle::from_size((*w as f64, *h as f64).into());
            let e =
                MemoryRenderBufferRenderElement::from_buffer(renderer, (0.0, 0.0), buf, None, Some(src), Some(geo.size), Kind::Unspecified);
            out.extend(e.map(NoctaElement::Memory));
        }
    }
    *c.hits.borrow_mut() = quads.into_iter().filter_map(|(q, h)| h.map(|h| (q, h))).collect();
    // Dahinter das abgedunkelte Hintergrundbild statt der Fenster
    let veil = smooth(0.0, 0.3, c.show.value() as f64) as f32;
    let o = tokens().color("overlay");
    let a = o.a as f32 / 255.0 * veil;
    let color = [o.r, o.g, o.b].map(|v| v as f32 / 255.0 * a);
    out.push(NoctaElement::Solid(SolidColorRenderElement::new(
        c.dim.clone(),
        Rectangle::from_size(size.into()),
        CommitCounter::from((veil * 1000.0) as usize),
        [color[0], color[1], color[2], a],
        Kind::Unspecified,
    )));
    out.extend(backdrop(renderer, veil));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn middle_slide_is_lifted_and_faces_the_viewer() {
        let s = Shape::new((1200.0, 800.0), 1.0, SLOTS);
        let mid = s.pose(0.0, 0.0);
        assert!((mid.normal[2] - 1.0).abs() < 1e-6, "Bild zeigt nach vorn: {:?}", mid.normal);
        assert_eq!(mid.lift, 1.0);
        // Nachbarn stecken, ihr Rücken zeigt nach vorn und ihr Bild zur Mitte
        for x in [1.0, -1.0] {
            let p = s.pose(x, 0.0);
            assert_eq!(p.lift, 0.0);
            assert!(p.spine[2] > 0.8, "Rücken vorn: {:?}", p.spine);
            assert!(p.normal[0] * x < 0.0 && p.normal[2] > 0.0, "Bild von der Mitte aus zu sehen: {:?}", p.normal);
            assert!(p.center[1] < mid.center[1]);
        }
    }

    #[test]
    fn turning_never_jumps() {
        let s = Shape::new((1200.0, 800.0), 1.0, SLOTS);
        let mut last = s.pose(-1.5, 0.0).center;
        for i in 1..=3000 {
            let p = s.pose(-1.5 + i as f64 / 1000.0, 0.0);
            let d = add(p.center, mul(last, -1.0));
            assert!(d.iter().all(|v| v.abs() < 6.0), "Sprung bei {}", -1.5 + i as f64 / 1000.0);
            last = p.center;
        }
        // Leeres Dia geht an der Mitte vorbei, ohne sich zu heben
        let (a, b) = (resting(&s, 0.499, 0.0), resting(&s, 0.5, 0.0));
        assert!(add(a.center, mul(b.center, -1.0)).iter().all(|v| v.abs() < 1.5));
    }

    #[test]
    fn slides_fit_every_screen_and_leave_room() {
        for size in [(1200.0, 800.0), (800.0, 1200.0), (3440.0, 1440.0), (1280.0, 720.0)] {
            for slots in [SLOTS, 60] {
                let s = Shape::new(size, 1.5, slots);
                assert!(s.slide.0 * s.zoom <= size.0 * 0.81 && s.slide.1 * s.zoom <= size.1 * 0.6, "{size:?}");
                assert!((s.radius - s.slide.0) * s.step() > s.slide.2, "innen berühren sich Dias: {size:?}");
            }
        }
    }

    #[test]
    fn order_and_wrapping() {
        assert_eq!((0..5).map(slot_for).collect::<Vec<_>>(), [0, 1, -1, 2, -2]);
        assert_eq!(wrap(23.0, 24), -1.0);
        assert_eq!(wrap(-25.0, 24), -1.0);
        assert_eq!(lifted(0.0), 1.0);
        assert_eq!(lifted(0.5), 0.0);
    }
}
