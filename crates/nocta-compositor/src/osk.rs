//! Bildschirmtastatur (D-101), vom Compositor selbst gezeichnet.
//!
//! Warum im Compositor und nicht als eigenes Programm: So funktioniert sie auch auf dem
//! Sperrbildschirm und bei der Anmeldung (dort sieht man keine fremden Flächen), und sie tippt
//! über denselben Weg wie eine echte Tastatur, also in jeder App einschließlich X11 und
//! Windows-Programmen. Die Beschriftung kommt aus der eingestellten Tastaturbelegung.
//!
//! Von selbst erscheint sie beim Antippen eines Textfelds (textinput.rs) im Tablet-Modus. Für
//! Apps, die Textfelder nicht melden, gibt es unten rechts einen Knopf, solange mit dem Finger
//! oder Stift bedient wird. Er lässt sich an jede Stelle ziehen und achtet darauf, dass ihn beim
//! Schreiben nicht der Handballen auslöst (D-178). Daneben sitzt ein
//! Schloss: Antippen sperrt die Tastatur, sie klappt dann nicht mehr auf; Halten entsperrt sie
//! wieder (D-187). Der Griff oben zieht die Tastatur höher, flacher oder zur Seite, die oberen
//! Ecken auch breiter und schmaler; doppelt antippen stellt sie zurück (D-238). Umschalt, Strg und AltGr gelten für die
//! nächste Taste; Umschalt zweimal antippen rastet ein.

use crate::outputs::empty_buffer;
use crate::render::NoctaElement;
use crate::state::Nocta;
use crate::tablet::{OskMode, OskSize};
use nocta_i18n::tr;
use smithay::backend::allocator::Fourcc;
use smithay::backend::input::{KeyState, TouchSlot};
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::ImportMem;
use smithay::desktop::Window;
use smithay::input::keyboard::{xkb, Keycode};
use smithay::output::Output;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle, Size, Transform};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const SHIFT: u32 = 42;
const CTRL: u32 = 29;
const ALTGR: u32 = 100;
/// Pseudo-Code: Tastatur zuklappen
const HIDE: u32 = 0;

/// Tasten je Reihe: evdev-Code und Breite in Tasteneinheiten (jede Reihe 13,5)
const ROWS: [&[(u32, f32)]; 5] = [
    &[(2, 1.), (3, 1.), (4, 1.), (5, 1.), (6, 1.), (7, 1.), (8, 1.), (9, 1.), (10, 1.), (11, 1.), (12, 1.), (13, 1.), (14, 1.5)],
    &[(15, 1.5), (16, 1.), (17, 1.), (18, 1.), (19, 1.), (20, 1.), (21, 1.), (22, 1.), (23, 1.), (24, 1.), (25, 1.), (26, 1.), (27, 1.)],
    &[(30, 1.), (31, 1.), (32, 1.), (33, 1.), (34, 1.), (35, 1.), (36, 1.), (37, 1.), (38, 1.), (39, 1.), (40, 1.), (43, 1.), (28, 1.5)],
    &[(42, 1.5), (86, 1.), (44, 1.), (45, 1.), (46, 1.), (47, 1.), (48, 1.), (49, 1.), (50, 1.), (51, 1.), (52, 1.), (53, 1.), (42, 1.)],
    &[(1, 1.), (29, 1.), (125, 1.), (100, 1.5), (57, 4.), (105, 1.), (103, 1.), (108, 1.), (106, 1.), (HIDE, 1.)],
];
const UNITS: f32 = 13.5;
const PAD: f32 = 10.0;
/// Griffleiste über den Tasten
const TOP: f32 = 28.0;
/// Breite der Ecken in der Griffleiste
const CORNER: f32 = 72.0;
/// Kleinste Tastatur: darunter trifft kein Finger mehr
const MIN_W: i32 = 340;
const MIN_ROW: f32 = 28.0;
/// Höchstens dieser Anteil des Bildschirms, sonst bleibt kein Platz für die App
const MAX_H: f32 = 0.6;
/// So nah an der Mitte rastet die verschobene Tastatur dort ein
const SNAP: i32 = 16;
/// Zweimal kurz angetippt: Größe zurücksetzen
const DOUBLE_TAP_MS: u32 = 400;
/// Ruht der Finger beim Ziehen so lange, wird die Tastatur wieder scharf gezeichnet
const SHARPEN: Duration = Duration::from_millis(120);
const GAP: f32 = 6.0;
/// Abstand der Tastatur zum Bildschirmrand
const MARGIN: i32 = 8;
const BUTTON: i32 = 48;
/// Abstand des Knopfs zum Bildschirmrand
const BUTTON_MARGIN: i32 = 12;
/// Ab diesem Weg wird der Knopf gezogen statt angetippt (wie SLOP in touch.rs)
const DRAG: f64 = 12.0;
/// So lange nach dem Stift gilt eine Berührung des Knopfs noch als Handballen
const PEN_REST: Duration = Duration::from_secs(4);
/// Ein Finger, der länger auf dem Tastaturknopf liegt, will nichts öffnen (aufgelegte Hand)
const REST: Duration = Duration::from_millis(700);
/// Abstand zwischen Tastaturknopf und Schloss
const SWITCH_GAP: i32 = 10;
/// So lange muss man das Schloss halten, bis es aufgeht (der Ring ist dann voll)
const UNLOCK: Duration = Duration::from_millis(1000);
/// So lange nach dem Verlassen eines Textfelds bleibt die Tastatur stehen (Wechsel ins nächste Feld)
const LINGER: Duration = Duration::from_millis(180);

/// Eine Taste, wie sie gezeichnet wird (logisch, relativ zur Tastatur)
#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub code: u32,
    pub label: String,
    /// Zweitbelegung klein in der Ecke
    pub hint: String,
    pub rect: (f32, f32, f32, f32),
    /// Sondertaste (dunkler)
    pub special: bool,
    /// Umschalt/Strg/AltGr gerade aktiv
    pub on: bool,
}

/// Finger oder Stift liegt auf dem Knopf oder dem Schloss daneben
struct Hold {
    /// Es ist das Schloss
    switch: bool,
    /// Schloss links vom Knopf (bleibt beim Ziehen auf seiner Seite)
    left: bool,
    slot: Option<TouchSlot>,
    start: Point<f64, Logical>,
    since: Instant,
    /// Lage des Knopfs beim Aufsetzen
    from: Point<i32, Logical>,
    /// Gezogen: Lage jetzt
    to: Option<Point<i32, Logical>>,
}

/// Teil der Griffleiste
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Left,
    Middle,
    Right,
}

/// Finger, Stift oder Maus zieht an der Griffleiste
struct Sizing {
    grip: Grip,
    slot: Option<TouchSlot>,
    start: Point<f64, Logical>,
    /// Lage der Tastatur beim Aufsetzen
    from: Rectangle<i32, Logical>,
    /// Gezogen statt angetippt; in der Mitte: `true` = zur Seite, `false` = in der Höhe
    sideways: Option<bool>,
}

type Cache = (String, MemoryRenderBuffer, (i32, i32));

#[derive(Default)]
pub struct Osk {
    pub visible: bool,
    /// Über den Knopf geöffnet: bleibt, bis man sie schließt
    manual: bool,
    /// Von Hand geschlossen: kommt erst beim nächsten Antippen eines Textfelds wieder
    dismissed: bool,
    /// Zustand neu bewerten (Fokus, Textfeld oder Modus hat sich geändert)
    pending: bool,
    hide_at: Option<Instant>,
    since: Option<Instant>,
    /// 0 aus, 1 nächste Taste, 2 eingerastet
    shift: u8,
    ctrl: bool,
    altgr: bool,
    /// Gedrückte Taste: wer drückt, Code und mitgeschickte Umschalttasten
    pressed: Option<(Option<TouchSlot>, u32, Vec<u32>, usize)>,
    /// Hochgeschobenes Fenster: ursprüngliche und verschobene Lage
    moved: Option<(Window, Point<i32, Logical>, Point<i32, Logical>)>,
    /// Beschriftung je Taste: normal, mit Umschalt, mit AltGr
    labels: HashMap<u32, (String, String, String)>,
    hold: Option<Hold>,
    sizing: Option<Sizing>,
    /// Größe zuletzt beim Ziehen geändert
    resized: Option<Instant>,
    /// Größe, in der das gemerkte Bild gezeichnet ist
    drawn: Cell<Size<i32, Logical>>,
    /// Griffleiste zuletzt angetippt, Zeit des Ereignisses: Hängt der Compositor kurz, zählt trotzdem,
    /// wie schnell der Finger war
    grip_tap: Option<u32>,
    /// Stift zuletzt am Bildschirm
    pen_seen: Option<Instant>,
    switch_cache: RefCell<Option<Cache>>,
    ring_cache: RefCell<Option<Cache>>,
    cache: RefCell<Option<Cache>>,
    press_cache: RefCell<Option<Cache>>,
    button_cache: RefCell<Option<Cache>>,
}

impl Osk {
    pub fn focus_changed(&mut self) {
        self.pending = true;
    }
}

/// Wo die linke obere Ecke des Knopfs liegen darf
fn button_area(geo: Rectangle<i32, Logical>) -> Rectangle<i32, Logical> {
    let wide = (geo.size.w - BUTTON - 2 * BUTTON_MARGIN).max(0);
    let high = (geo.size.h - BUTTON - 2 * BUTTON_MARGIN).max(0);
    Rectangle::new(geo.loc + Point::from((BUTTON_MARGIN, BUTTON_MARGIN)), (wide, high).into())
}

/// Lage des Knopfs aus seinem gemerkten Platz (Anteile 0…1, gilt so auch nach dem Drehen)
fn button_at(geo: Rectangle<i32, Logical>, part: (f32, f32)) -> Point<i32, Logical> {
    let a = button_area(geo);
    a.loc + Point::from(((a.size.w as f32 * part.0).round() as i32, (a.size.h as f32 * part.1).round() as i32))
}

fn row_height(out: (i32, i32)) -> f32 {
    (out.1 as f32 * 0.07).clamp(40.0, 58.0)
}

fn height(row: f32) -> f32 {
    TOP + PAD + ROWS.len() as f32 * row + (ROWS.len() - 1) as f32 * GAP
}

/// Kleinste und größte Tastatur auf einem Bildschirm
fn limits(out: (i32, i32)) -> ((i32, i32), (i32, i32)) {
    let max = ((out.0 - 2 * MARGIN).max(200), (out.1 as f32 * MAX_H) as i32);
    let min = (MIN_W.min(max.0), height(MIN_ROW).round() as i32);
    (min, (max.0, max.1.max(min.1)))
}

/// Lage der Tastatur auf einem Bildschirm (logisch, global), `size` = von Hand gezogen
fn place(geo: Rectangle<i32, Logical>, size: Option<OskSize>) -> Rectangle<i32, Logical> {
    let out = (geo.size.w, geo.size.h);
    let (min, max) = limits(out);
    let (w, h, x) = match size {
        Some(s) => ((s.w * out.0 as f32).round() as i32, (s.h * out.1 as f32).round() as i32, s.x),
        None => (max.0.min(1120), height(row_height(out)).round() as i32, 0.5),
    };
    let (w, h) = (w.clamp(min.0, max.0), h.clamp(min.1, max.1));
    let left = MARGIN + ((out.0 - 2 * MARGIN - w).max(0) as f32 * x).round() as i32;
    Rectangle::new(geo.loc + Point::from((left, out.1 - h - MARGIN)), (w, h).into())
}

/// Gegenstück zu `place`
fn measure(geo: Rectangle<i32, Logical>, r: Rectangle<i32, Logical>) -> OskSize {
    let free = geo.size.w - 2 * MARGIN - r.size.w;
    let x = if free > 0 { (r.loc.x - geo.loc.x - MARGIN) as f32 / free as f32 } else { 0.5 };
    OskSize { w: r.size.w as f32 / geo.size.w as f32, h: r.size.h as f32 / geo.size.h as f32, x: x.clamp(0.0, 1.0) }
}

/// Lage nach dem Ziehen um `d`: Der untere Rand bleibt stehen, an einer Ecke auch die andere Seite
fn dragged(
    geo: Rectangle<i32, Logical>,
    from: Rectangle<i32, Logical>,
    grip: Grip,
    sideways: bool,
    d: Point<i32, Logical>,
) -> Rectangle<i32, Logical> {
    let (min, max) = limits((geo.size.w, geo.size.h));
    let (lo, hi) = (geo.loc.x + MARGIN, geo.loc.x + geo.size.w - MARGIN);
    let (mut l, mut r) = (from.loc.x, from.loc.x + from.size.w);
    let bottom = from.loc.y + from.size.h;
    let mut h = from.size.h;
    match grip {
        Grip::Left => l = (l + d.x).clamp(lo.min(r - min.0), r - min.0),
        Grip::Right => r = (r + d.x).clamp(l + min.0, hi.max(l + min.0)),
        Grip::Middle if sideways => {
            let mid = lo + (hi - lo - from.size.w) / 2;
            l = (l + d.x).clamp(lo, (hi - from.size.w).max(lo));
            if (l - mid).abs() < SNAP {
                l = mid;
            }
            r = l + from.size.w;
        }
        Grip::Middle => {}
    }
    if !sideways {
        h = (h - d.y).clamp(min.1, max.1);
    }
    Rectangle::new((l, bottom - h).into(), (r - l, h).into())
}

/// Beschriftung einer Taste auf Ebene `level` der Belegung
fn label(map: &xkb::Keymap, layout: u32, code: u32, level: u32) -> String {
    let Some(sym) = map.key_get_syms_by_level(Keycode::new(code + 8), layout, level).first().copied() else {
        return String::new();
    };
    let name = xkb::keysym_get_name(sym);
    if let Some(dead) = name.strip_prefix("dead_") {
        return match dead {
            "acute" => "´",
            "grave" => "`",
            "circumflex" => "^",
            "tilde" => "~",
            "diaeresis" => "¨",
            "caron" => "ˇ",
            "cedilla" => "¸",
            "abovering" => "°",
            _ => "",
        }
        .into();
    }
    xkb::keysym_to_utf8(sym).trim_end_matches('\0').chars().filter(|c| !c.is_control() && !c.is_whitespace()).collect()
}

fn special(code: u32) -> Option<&'static str> {
    Some(match code {
        HIDE => "hide",
        1 => "Esc",
        14 => "backspace",
        15 => "Tab",
        28 => "enter",
        CTRL => tr("Strg"),
        SHIFT => "shift",
        ALTGR => "@€{",
        103 => "up",
        105 => "left",
        106 => "right",
        108 => "down",
        125 => "nocta",
        _ => return None,
    })
}

impl Nocta {
    /// Bildschirm, auf dem die Tastatur liegt
    fn osk_output(&self) -> Option<Output> {
        self.builtin_output()
    }

    /// Lage der sichtbaren Tastatur, global
    pub fn osk_rect(&self) -> Option<Rectangle<i32, Logical>> {
        if !self.osk.visible {
            return None;
        }
        let geo = self.space.output_geometry(&self.osk_output()?)?;
        let c = &self.tablet.config;
        Some(place(geo, if geo.size.h > geo.size.w { c.osk_tall } else { c.osk_wide }))
    }

    /// Größe merken, quer und hochkant getrennt; None = Vorgabe
    fn osk_set_size(&mut self, geo: Rectangle<i32, Logical>, size: Option<OskSize>) {
        let c = &mut self.tablet.config;
        *(if geo.size.h > geo.size.w { &mut c.osk_tall } else { &mut c.osk_wide }) = size;
        self.needs_redraw = true;
    }

    /// Griffleiste losgelassen: Größe behalten, zweimal angetippt zurück zur Vorgabe
    fn osk_grip_up(&mut self, s: Sizing, time: u32) {
        self.needs_redraw = true;
        if s.sideways.is_none() {
            if self.osk.grip_tap.take().is_none_or(|t| time.wrapping_sub(t) > DOUBLE_TAP_MS) {
                self.osk.grip_tap = Some(time);
                return;
            }
            let Some(geo) = self.osk_output().and_then(|o| self.space.output_geometry(&o)) else { return };
            self.osk_set_size(geo, None);
        }
        self.osk_save();
        if self.osk.visible {
            self.osk_restore_window();
            self.osk_make_room();
        }
    }

    /// Knopf zum Öffnen (anfangs unten rechts), solange mit Finger oder Stift bedient wird
    pub fn osk_button_rect(&self) -> Option<Rectangle<i32, Logical>> {
        // Beim Bildschirmfoto ist sie im Weg und gehört nicht aufs Bild
        if self.osk.visible
            || self.freezing
            || self.carousel.is_some()
            || self.is_frozen()
            || !self.touch.direct
            || !self.touch.present
            || self.tablet.config.osk == OskMode::Off
        {
            return None;
        }
        let geo = self.space.output_geometry(&self.osk_output()?)?;
        let loc = match self.osk.hold.as_ref().and_then(|h| h.to) {
            Some(p) => p,
            None => button_at(geo, self.tablet.config.button),
        };
        Some(Rectangle::new(loc, (BUTTON, BUTTON).into()))
    }

    /// Es wird gerade geschrieben: Finger auf dem Knopf sind dann der Handballen
    fn osk_writing(&self) -> bool {
        self.pen.near || self.osk.pen_seen.is_some_and(|t| t.elapsed() < PEN_REST)
    }

    /// Stift ist da: Was schon auf dem Knopf liegt, war die Hand
    pub fn osk_pen_near(&mut self) {
        self.osk.pen_seen = Some(Instant::now());
        if self.osk.hold.as_ref().is_some_and(|h| h.slot.is_some()) {
            self.osk_let_go();
        }
    }

    /// Stift ist weg: Der Knopf gilt nach kurzer Pause wieder für Finger
    pub fn osk_pen_gone(&mut self) {
        self.osk.pen_seen = Some(Instant::now());
        self.osk_redraw_in(PEN_REST);
    }

    /// Berührung des Knopfs verwerfen; ein gezogener Knopf springt zurück
    pub fn osk_let_go(&mut self) {
        if self.osk.hold.take().is_some() {
            self.needs_redraw = true;
        }
    }

    /// Finger oder Stift bewegt sich, während er auf dem Knopf liegt
    pub fn osk_motion(&mut self, slot: Option<TouchSlot>, pos: Point<f64, Logical>) {
        let Some(geo) = self.osk_output().and_then(|o| self.space.output_geometry(&o)) else { return };
        if let Some(s) = self.osk.sizing.as_mut().filter(|s| s.slot == slot) {
            let d = pos - s.start;
            if s.sideways.is_none() && d.x.hypot(d.y) < DRAG {
                return;
            }
            let sideways = *s.sideways.get_or_insert(s.grip == Grip::Middle && d.x.abs() > d.y.abs());
            let r = dragged(geo, s.from, s.grip, sideways, d.to_i32_round());
            self.osk_set_size(geo, Some(measure(geo, r)));
            self.osk.resized = Some(Instant::now());
            return;
        }
        let Some(h) = self.osk.hold.as_mut().filter(|h| h.slot == slot) else { return };
        let d = pos - h.start;
        if h.to.is_none() && d.x.hypot(d.y) < DRAG {
            return;
        }
        let area = button_area(geo);
        let p = h.from + d.to_i32_round();
        h.to = Some((p.x.clamp(area.loc.x, area.loc.x + area.size.w), p.y.clamp(area.loc.y, area.loc.y + area.size.h)).into());
        self.needs_redraw = true;
    }

    /// Losgelassen: angetippt öffnet die Tastatur, gezogen behält der Knopf seinen Platz
    fn osk_button_up(&mut self, h: Hold) {
        self.needs_redraw = true;
        let Some(to) = h.to else {
            if h.switch {
                // Aufgehen tut es nur durch Halten (osk_tick)
                self.osk_set_lock(true);
            } else if !self.osk_locked() && (h.slot.is_none() || h.since.elapsed() < REST) {
                self.osk_show(true);
            }
            return;
        };
        let Some(geo) = self.osk_output().and_then(|o| self.space.output_geometry(&o)) else { return };
        let area = button_area(geo);
        let part = |v: i32, len: i32| (v as f32 / len.max(1) as f32).clamp(0.0, 1.0);
        self.tablet.config.button = (part(to.x - area.loc.x, area.size.w), part(to.y - area.loc.y, area.size.h));
        self.osk_save();
    }

    fn osk_save(&self) {
        if let Err(e) = crate::tablet::save(&self.tablet.config) {
            tracing::warn!("Tastaturknopf nicht gespeichert: {e}");
        }
    }

    /// Schloss ist zu. Auf dem Sperrbildschirm gilt es nicht, sonst käme man umgeklappt nicht rein.
    pub fn osk_locked(&self) -> bool {
        self.tablet.config.lock && !self.is_locked()
    }

    /// Schloss neben dem Tastaturknopf (D-187)
    pub fn osk_switch_rect(&self) -> Option<Rectangle<i32, Logical>> {
        let b = self.osk_button_rect().filter(|_| !self.is_locked())?;
        let left = match &self.osk.hold {
            Some(h) => h.left,
            None => {
                let geo = self.space.output_geometry(&self.osk_output()?)?;
                b.loc.x + b.size.w / 2 > geo.loc.x + geo.size.w / 2
            }
        };
        let d = BUTTON + SWITCH_GAP;
        Some(Rectangle::new(b.loc + Point::from((if left { -d } else { d }, 0)), b.size))
    }

    /// Wie weit das Schloss schon aufgehalten ist (0…1)
    pub fn osk_unlocking(&self) -> Option<f32> {
        let h = self.osk.hold.as_ref().filter(|h| h.switch && h.to.is_none())?;
        self.osk_locked().then(|| (h.since.elapsed().as_secs_f32() / UNLOCK.as_secs_f32()).min(1.0))
    }

    /// Schloss zu- oder aufmachen; zu klappt die Tastatur ein
    pub fn osk_set_lock(&mut self, on: bool) {
        if self.tablet.config.lock == on {
            return;
        }
        self.tablet.config.lock = on;
        self.osk_save();
        if on {
            self.osk_dismiss();
        }
        self.osk_text_changed();
    }

    fn osk_redraw_in(&mut self, after: Duration) {
        let r = self.loop_handle.insert_source(Timer::from_duration(after), |_, _, state: &mut Nocta| {
            state.needs_redraw = true;
            TimeoutAction::Drop
        });
        if let Err(e) = r {
            tracing::warn!("Zeitgeber für den Tastaturknopf: {e}");
        }
    }

    pub fn osk_covers(&self, pos: Point<f64, Logical>) -> bool {
        // Auf dem Standbild fürs Bildschirmfoto ist die Tastatur nur abgebildet
        !self.is_frozen() && self.osk_rect().is_some_and(|r| r.to_f64().contains(pos))
            || self.osk_button_rect().is_some_and(|r| r.to_f64().contains(pos))
            || self.osk_switch_rect().is_some_and(|r| r.to_f64().contains(pos))
    }

    pub fn osk_keys(&self) -> Vec<Key> {
        let Some(r) = self.osk_rect() else { return Vec::new() };
        let rh = (r.size.h as f32 - TOP - PAD - (ROWS.len() - 1) as f32 * GAP) / ROWS.len() as f32;
        let unit = (r.size.w as f32 - 2.0 * PAD) / UNITS;
        let mut keys = Vec::new();
        let shifted = self.osk.shift > 0;
        for (y, row) in ROWS.iter().enumerate() {
            let mut x = PAD;
            for &(code, w) in row.iter() {
                let rect = (x + GAP / 2.0, TOP + y as f32 * (rh + GAP), w * unit - GAP, rh);
                x += w * unit;
                let (text, hint) = match special(code) {
                    Some(s) => (s.to_string(), String::new()),
                    None if code == 57 => (String::new(), String::new()),
                    None => {
                        let (base, up, alt) = self.osk.labels.get(&code).cloned().unwrap_or_default();
                        if self.osk.altgr {
                            (alt, String::new())
                        } else if shifted {
                            (if up.is_empty() { base } else { up }, String::new())
                        } else {
                            // Buchstaben brauchen keinen Hinweis auf ihre Großform
                            let hint = if up.to_lowercase() == base { String::new() } else { up };
                            (base, hint)
                        }
                    }
                };
                let on = match code {
                    SHIFT => shifted,
                    CTRL => self.osk.ctrl,
                    ALTGR => self.osk.altgr,
                    _ => false,
                };
                keys.push(Key { code, label: text, hint, rect, special: special(code).is_some(), on });
            }
        }
        keys
    }

    /// Beschriftung aus der eingestellten Tastaturbelegung lesen
    fn osk_read_labels(&mut self) {
        let Some(kb) = self.seat.get_keyboard() else { return };
        self.osk.labels = kb.with_xkb_state(self, |ctx| {
            let x = ctx.xkb().lock().unwrap();
            let layout = x.active_layout().0;
            // SAFETY: die Keymap wird nur innerhalb der Sperre gelesen und nicht aufgehoben.
            let map = unsafe { x.keymap() };
            let codes = ROWS.iter().flat_map(|r| r.iter()).map(|k| k.0).filter(|c| special(*c).is_none());
            codes.map(|c| (c, (label(map, layout, c, 0), label(map, layout, c, 1), label(map, layout, c, 2)))).collect()
        });
    }

    /// Finger/Stift/Maus drückt auf Tastatur oder Knopf; `true` = gehört der Tastatur
    pub fn osk_down(&mut self, slot: Option<TouchSlot>, pos: Point<f64, Logical>, time: u32) -> bool {
        let switch = self.osk_switch_rect();
        let on_switch = switch.is_some_and(|r| r.to_f64().contains(pos));
        if let Some(b) = self.osk_button_rect().filter(|r| on_switch || r.to_f64().contains(pos)) {
            let palm = slot.is_some() && (self.osk_writing() || self.touch.others_down());
            if !palm {
                self.osk.hold = Some(Hold {
                    switch: on_switch,
                    left: switch.is_some_and(|s| s.loc.x < b.loc.x),
                    slot,
                    start: pos,
                    since: Instant::now(),
                    from: b.loc,
                    to: None,
                });
                if on_switch && self.osk_locked() {
                    self.needs_redraw = true;
                    self.osk_redraw_in(UNLOCK);
                }
            }
            return true;
        }
        let Some(r) = self.osk_rect().filter(|r| !self.is_frozen() && r.to_f64().contains(pos)) else { return false };
        let (x, y) = ((pos.x - r.loc.x as f64) as f32, (pos.y - r.loc.y as f64) as f32);
        if self.osk.sizing.is_some() {
            // Während des Ziehens tippt kein zweiter Finger
            return true;
        }
        if y < TOP - GAP / 2.0 {
            let grip = match x {
                x if x < CORNER => Grip::Left,
                x if x > r.size.w as f32 - CORNER => Grip::Right,
                _ => Grip::Middle,
            };
            self.osk.sizing = Some(Sizing { grip, slot, start: pos, from: r, sideways: None });
            self.needs_redraw = true;
            return true;
        }
        self.osk.grip_tap = None;
        // Auch die Lücke zwischen zwei Tasten zählt zur nächstgelegenen Taste
        let dist = |k: &Key| {
            let dx = (k.rect.0 - x).max(x - k.rect.0 - k.rect.2).max(0.0);
            let dy = (k.rect.1 - y).max(y - k.rect.1 - k.rect.3).max(0.0);
            dx.hypot(dy)
        };
        let keys = self.osk_keys();
        let Some((i, key)) = keys.iter().enumerate().min_by(|a, b| dist(a.1).total_cmp(&dist(b.1))) else { return true };
        self.osk_release(time);
        self.needs_redraw = true;
        match key.code {
            HIDE => self.osk_dismiss(),
            SHIFT => self.osk.shift = (self.osk.shift + 1) % 3,
            CTRL => self.osk.ctrl = !self.osk.ctrl,
            ALTGR => self.osk.altgr = !self.osk.altgr,
            code => {
                let mut mods = Vec::new();
                if self.osk.shift > 0 {
                    mods.push(SHIFT);
                }
                if self.osk.ctrl {
                    mods.push(CTRL);
                }
                if self.osk.altgr {
                    mods.push(ALTGR);
                }
                for m in &mods {
                    self.osk_send(*m, KeyState::Pressed, time);
                }
                self.osk_send(code, KeyState::Pressed, time);
                self.osk.pressed = Some((slot, code, mods, i));
            }
        }
        true
    }

    pub fn osk_up(&mut self, slot: Option<TouchSlot>, time: u32) {
        if let Some(h) = self.osk.hold.take_if(|h| h.slot == slot) {
            self.osk_button_up(h);
            return;
        }
        if let Some(s) = self.osk.sizing.take_if(|s| s.slot == slot) {
            self.osk_grip_up(s, time);
            return;
        }
        if self.osk.pressed.as_ref().is_some_and(|p| p.0 == slot) {
            self.osk_release(time);
        }
    }

    fn osk_release(&mut self, time: u32) {
        let Some((_, code, mods, _)) = self.osk.pressed.take() else { return };
        self.osk_send(code, KeyState::Released, time);
        for m in mods.iter().rev() {
            self.osk_send(*m, KeyState::Released, time);
        }
        if self.osk.shift == 1 {
            self.osk.shift = 0;
        }
        self.osk.ctrl = false;
        self.osk.altgr = false;
        self.needs_redraw = true;
    }

    fn osk_send(&mut self, code: u32, state: KeyState, time: u32) {
        self.keyboard_key(Keycode::new(code + 8), state, time);
    }

    /// Diese Fläche nimmt Text an, meldet es aber nicht über text-input
    fn osk_plain_text(&self, s: &WlSurface) -> bool {
        if self.is_lock_surface(s) {
            return true;
        }
        let greeter = self.space.outputs().any(|o| {
            smithay::desktop::layer_map_for_output(o)
                .layer_for_surface(s, smithay::desktop::WindowSurfaceType::TOPLEVEL)
                .is_some_and(|l| l.namespace() == "nocta-greeter")
        });
        greeter || self.window_for_surface(s).is_some_and(|w| Nocta::app_id_of(&w) == "nocta-terminal")
    }

    fn osk_allowed(&self) -> bool {
        self.touch.present
            && !self.osk_locked()
            && match self.tablet.config.osk {
                OskMode::Off => false,
                OskMode::Always => true,
                OskMode::Auto => self.tablet_like(),
            }
    }

    /// Fokus, Textfeld oder Modus hat sich geändert: beim nächsten Bild neu bewerten
    pub fn osk_text_changed(&mut self) {
        self.osk.pending = true;
        self.needs_redraw = true;
    }

    /// Angetippt: Steht der Cursor schon im Textfeld, meldet die App nichts Neues. Ein Tipp in
    /// seine Nähe holt die Tastatur trotzdem zurück.
    pub fn osk_tapped(&mut self, pos: Point<f64, Logical>) {
        self.osk.dismissed = false;
        self.osk_text_changed();
        if self.osk.visible || !self.osk_allowed() {
            return;
        }
        let near = self.osk_cursor().is_some_and(|c| (pos.y - (c.loc.y as f64 + c.size.h as f64 / 2.0)).abs() < 40.0);
        self.osk.dismissed = !near && self.text_inputs.active().is_some();
    }

    /// Textcursor in globalen Koordinaten, soweit die App ihn meldet
    fn osk_cursor(&self) -> Option<Rectangle<i32, Logical>> {
        let (s, cursor) = self.text_inputs.active()?;
        let mut c = cursor?;
        if let Some(w) = self.window_for_surface(&s) {
            c.loc += self.space.element_location(&w)? - w.geometry().loc;
            return Some(c);
        }
        self.space.outputs().find_map(|o| {
            let map = smithay::desktop::layer_map_for_output(o);
            let l = map.layer_for_surface(&s, smithay::desktop::WindowSurfaceType::TOPLEVEL)?;
            let mut c = c;
            c.loc += map.layer_geometry(l)?.loc + self.space.output_geometry(o)?.loc;
            Some(c)
        })
    }

    /// Nach jedem Bild (und vom Zeitgeber): ein- oder ausblenden, was fällig ist
    pub fn osk_tick(&mut self) {
        if let Some(p) = self.osk_unlocking() {
            self.needs_redraw = true;
            if p >= 1.0 {
                self.osk.hold = None;
                self.osk_set_lock(false);
            }
        }
        if std::mem::take(&mut self.osk.pending) {
            let focus = self.seat.get_keyboard().and_then(|k| k.current_focus());
            let wants = self.text_inputs.active().is_some() || focus.is_some_and(|f| self.osk_plain_text(&f));
            if self.tablet.config.osk == OskMode::Off {
                self.osk_hide();
            } else if wants && self.osk_allowed() {
                self.osk.hide_at = None;
                if self.touch.direct && !self.osk.dismissed && !self.osk.visible {
                    self.osk_show(false);
                }
            } else {
                if !wants {
                    self.osk.dismissed = false;
                }
                if self.osk.visible && !self.osk.manual && self.osk.hide_at.is_none() {
                    self.osk.hide_at = Some(Instant::now() + LINGER);
                    let r = self.loop_handle.insert_source(Timer::from_duration(LINGER), |_, _, state: &mut Nocta| {
                        state.osk_tick();
                        TimeoutAction::Drop
                    });
                    if r.is_err() {
                        self.osk_hide();
                    }
                }
            }
        }
        if self.osk.hide_at.is_some_and(|t| Instant::now() >= t) {
            self.osk_hide();
        }
        if self.osk_stretching() {
            self.needs_redraw = true;
        }
        if self.osk.since.is_some_and(|t| t.elapsed().as_secs_f32() < anim_secs()) {
            self.needs_redraw = true;
        }
    }

    /// Es wird gerade gezogen: Das fertige Bild strecken statt neu zeichnen, damit es flüssig bleibt
    fn osk_stretching(&self) -> bool {
        self.osk.sizing.is_some() && self.osk.resized.is_some_and(|t| t.elapsed() < SHARPEN)
    }

    pub fn osk_show(&mut self, manual: bool) {
        self.osk.manual = manual;
        self.osk.dismissed = false;
        self.osk.hide_at = None;
        if self.osk.visible {
            return;
        }
        self.osk_read_labels();
        self.osk.visible = true;
        self.osk.since = Some(Instant::now());
        self.osk_make_room();
        self.needs_redraw = true;
    }

    /// Von Hand schließen: bleibt zu, bis wieder ein Textfeld angetippt wird
    pub fn osk_dismiss(&mut self) {
        self.osk.dismissed = true;
        self.osk_hide();
    }

    pub fn osk_hide(&mut self) {
        self.osk.hide_at = None;
        if !self.osk.visible {
            return;
        }
        let time = self.start_time.elapsed().as_millis() as u32;
        self.osk_release(time);
        if self.osk.sizing.take().is_some_and(|s| s.sideways.is_some()) {
            self.osk_save();
        }
        self.osk.visible = false;
        self.osk.manual = false;
        self.osk.shift = 0;
        self.osk.ctrl = false;
        self.osk.altgr = false;
        self.osk_restore_window();
        self.osk_refit();
        self.needs_redraw = true;
    }

    /// Hochgeschobenes Fenster zurück an seinen Platz
    fn osk_restore_window(&mut self) {
        if let Some((w, from, to)) = self.osk.moved.take() {
            // Nur zurück, wenn es niemand inzwischen verschoben hat
            if self.space.element_location(&w) == Some(to) {
                self.relocate(&w, from);
            }
        }
    }

    /// Maximierte und eingerastete Fenster an den Platz mit oder ohne Tastatur anpassen
    fn osk_refit(&mut self) {
        if let Some(out) = self.osk_output() {
            self.refit_windows(&out);
        }
    }

    /// Das bediente Fenster darf nicht hinter der Tastatur verschwinden
    fn osk_make_room(&mut self) {
        if self.is_locked() {
            return;
        }
        self.osk_refit();
        let Some(r) = self.osk_rect() else { return };
        let Some(w) = self.seat.get_keyboard().and_then(|k| k.current_focus()).and_then(|f| self.window_for_surface(&f)) else { return };
        let fitted = crate::decorations::is_maximized(&w) || crate::decorations::WindowData::get(&w).snapped.get().is_some();
        if fitted || crate::decorations::is_fullscreen(&w) {
            return;
        }
        let (Some(loc), Some(out)) = (self.space.element_location(&w), self.osk_output()) else { return };
        let Some(area) = self.usable_area(&out) else { return };
        let bottom = r.loc.y - MARGIN;
        let need = loc.y + w.geometry().size.h - bottom;
        if need <= 0 || !Rectangle::new(loc, w.geometry().size).overlaps(r) {
            return;
        }
        // Höchstens bis unter die Leiste, es sei denn, der Textcursor läge sonst verdeckt
        let mut up = need.min((loc.y - crate::decorations::frame_top(&w) - area.loc.y).max(0));
        if let Some(c) = self.osk_cursor() {
            up = up.max(c.loc.y + c.size.h + 24 - bottom).min(need);
        }
        if up > 0 {
            let to = loc - Point::from((0, up));
            self.relocate(&w, to);
            self.osk.moved = Some((w, loc, to));
        }
    }
}

fn anim_secs() -> f32 {
    nocta_design::tokens().motion.fast as f32 / 1000.0 * nocta_design::motion::slowdown()
}

fn cached(
    cell: &RefCell<Option<Cache>>,
    key: String,
    k: i32,
    draw: impl FnOnce() -> crate::chrome::Frame,
) -> (MemoryRenderBuffer, (i32, i32)) {
    let mut c = cell.borrow_mut();
    if c.as_ref().is_none_or(|(old, _, _)| *old != key) {
        let f = draw();
        *c = Some((key, MemoryRenderBuffer::from_slice(&f.pixels, Fourcc::Argb8888, f.size, k, Transform::Normal, None), f.offset));
    }
    c.as_ref().map(|(_, b, o)| (b.clone(), *o)).unwrap_or((empty_buffer(), (0, 0)))
}

/// Tastatur bzw. Knopf eines Ausgangs, vorderstes zuerst. Liegt über allem, auch gesperrt.
pub fn elements<R>(renderer: &mut R, state: &Nocta, output: &Output) -> Vec<NoctaElement<R>>
where
    R: ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    let mut out = Vec::new();
    if state.osk_output().as_ref() != Some(output) {
        return out;
    }
    let Some(geo) = state.space.output_geometry(output) else { return out };
    let scale = output.current_scale().fractional_scale();
    let k = scale.ceil() as i32;
    let mut push = |buf: &MemoryRenderBuffer, x: f64, y: f64, alpha: f32| {
        let loc = ((x - geo.loc.x as f64) * scale, (y - geo.loc.y as f64) * scale);
        if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(renderer, loc, buf, Some(alpha), None, None, Kind::Unspecified) {
            out.push(NoctaElement::Memory(e));
        }
    };
    if let Some(r) = state.osk_button_rect() {
        let locked = state.osk_locked();
        let resting = state.osk_writing() && state.osk.hold.is_none();
        let dim = if locked || resting { 0.4 } else { 1.0 };
        let (b, o) = cached(&state.osk.button_cache, format!("{k}"), k, || crate::chrome::osk_button("keyboard", BUTTON, k));
        push(&b, (r.loc.x + o.0) as f64, (r.loc.y + o.1) as f64, dim);
        if let Some(s) = state.osk_switch_rect() {
            let progress = state.osk_unlocking();
            if let Some(p) = progress {
                let step = (p * 90.0) as i32;
                let (b, o) =
                    cached(&state.osk.ring_cache, format!("{step} {k}"), k, || crate::chrome::osk_ring(BUTTON, step as f32 / 90.0, k));
                push(&b, (s.loc.x + o.0) as f64, (s.loc.y + o.1) as f64, 1.0);
            }
            let name = if locked { "lock" } else { "unlock" };
            let (b, o) = cached(&state.osk.switch_cache, format!("{name}{k}"), k, || crate::chrome::osk_button(name, BUTTON, k));
            push(&b, (s.loc.x + o.0) as f64, (s.loc.y + o.1) as f64, if progress.is_some() { 1.0 } else { dim });
        }
    }
    let Some(r) = state.osk_rect() else { return out };
    let p = state.osk.since.map_or(1.0, |t| (t.elapsed().as_secs_f32() / anim_secs().max(0.001)).min(1.0));
    let e = nocta_design::motion::ease(nocta_design::tokens().motion.ease_out, p);
    let dy = (1.0 - e as f64) * 40.0;
    let keys = state.osk_keys();
    let (rx, ry) = (r.loc.x as f64, r.loc.y as f64 + dy);
    if let Some(key) = state.osk.pressed.as_ref().and_then(|p| keys.get(p.3)) {
        let (b, o) = cached(&state.osk.press_cache, format!("{key:?}{k}"), k, || crate::chrome::osk_pressed(key, k));
        push(&b, rx + key.rect.0.floor() as f64 + o.0 as f64, ry + key.rect.1.floor() as f64 + o.1 as f64, e);
    }
    let grip = state.osk.sizing.as_ref().map(|s| s.grip);
    let held = state.osk.cache.borrow().as_ref().filter(|_| state.osk_stretching()).map(|(_, b, o)| (b.clone(), *o));
    if let Some((b, o)) = held {
        let from = state.osk.drawn.get();
        let (sx, sy) = (r.size.w as f64 / from.w.max(1) as f64, r.size.h as f64 / from.h.max(1) as f64);
        // Der Schattenrand (o ist sein negativer Versatz) streckt sich mit
        let whole = ((from.w - 2 * o.0) as f64 * sx, (from.h - 2 * o.1) as f64 * sy);
        let loc = ((rx - geo.loc.x as f64 + o.0 as f64 * sx) * scale, (ry - geo.loc.y as f64 + o.1 as f64 * sy) * scale);
        // Ohne Quelle nähme smithay einen Ausschnitt in Zielgröße, statt zu strecken
        let src = Rectangle::from_size(Size::from(((from.w - 2 * o.0) as f64, (from.h - 2 * o.1) as f64)));
        let size = Size::from((whole.0.round() as i32, whole.1.round() as i32));
        if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(renderer, loc, &b, Some(e), Some(src), Some(size), Kind::Unspecified) {
            out.push(NoctaElement::Memory(e));
        }
        return out;
    }
    state.osk.drawn.set(r.size);
    let id = format!("{:?}{:?}{grip:?}{k}", r.size, keys);
    let (b, o) = cached(&state.osk.cache, id, k, || crate::chrome::osk(r.size.w, r.size.h, &keys, grip, k));
    push(&b, rx + o.0 as f64, ry + o.1 as f64, e);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn dragged_size_survives_saving() {
        // Framework Laptop 12, quer und hochkant, dazu ein Bildschirm daneben
        for geo in [rect(0, 0, 1920, 1200), rect(0, 0, 1200, 1920), rect(-1280, 40, 1280, 800)] {
            let from = place(geo, None);
            for (grip, sideways) in [(Grip::Left, false), (Grip::Right, false), (Grip::Middle, false), (Grip::Middle, true)] {
                for d in [(0, 0), (37, -51), (-90, 13), (5000, 5000), (-5000, -5000)] {
                    let r = dragged(geo, from, grip, sideways, d.into());
                    assert!(geo.contains_rect(r), "{geo:?} {grip:?} {d:?}: {r:?}");
                    assert_eq!(r.loc.y + r.size.h, geo.loc.y + geo.size.h - MARGIN);
                    assert_eq!(place(geo, Some(measure(geo, r))), r, "{grip:?} {d:?}");
                }
            }
            let r = dragged(geo, from, Grip::Right, false, (-100, -40).into());
            assert_eq!((r.loc.x, r.size.w, r.size.h), (from.loc.x, from.size.w - 100, from.size.h + 40));
        }
    }
}
