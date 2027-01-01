//! Fenster einrasten (Snap): beim Ziehen an den linken/rechten Rand halbe Breite, in die Ecken
//! ein Viertel, ganz nach oben maximieren. Nähert sich der Zeiger beim Ziehen dem oberen Rand,
//! schwebt eine Layout-Auswahl herein (Hälften, 2/3+1/3, Drittel, Viertel, Hälfte+Viertel,
//! Vollbild); das Feld unter dem Zeiger bestimmt den Platz. Eine Vorschau (Glas mit Akzentkante)
//! gleitet federnd zur Zielfläche – hinter dem gezogenen Fenster.
//!
//! Tastatur: Super+←/→ Hälfte, Super+↑ aus einer Hälfte ins obere Viertel bzw. maximieren,
//! Super+↓ ins untere Viertel bzw. zurück auf die alte Größe.
//!
//! Eingerastete Fenster haben einen Abstand von `spacing.sm` zu Rand und Nachbarn (schwebendes
//! Glas statt Kachelwand). Zieht man sie wieder heraus, bekommen sie ihre alte Größe zurück.

use crate::decorations::{self, WindowData};
use crate::render::NoctaElement;
use crate::state::Nocta;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::ImportMem;
use smithay::desktop::Window;
use smithay::output::Output;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::utils::{Logical, Point, Rectangle, Transform};
use std::cell::RefCell;
use std::time::Instant;

/// Layouts der Auswahl: Zonen als Anteile (x, y, b, h) der nutzbaren Fläche
pub const LAYOUTS: &[&[(f32, f32, f32, f32)]] = &[
    &[(0.0, 0.0, 0.5, 1.0), (0.5, 0.0, 0.5, 1.0)],
    &[(0.0, 0.0, 2.0 / 3.0, 1.0), (2.0 / 3.0, 0.0, 1.0 / 3.0, 1.0)],
    &[(0.0, 0.0, 1.0 / 3.0, 1.0), (1.0 / 3.0, 0.0, 1.0 / 3.0, 1.0), (2.0 / 3.0, 0.0, 1.0 / 3.0, 1.0)],
    &[(0.0, 0.0, 0.5, 0.5), (0.5, 0.0, 0.5, 0.5), (0.0, 0.5, 0.5, 0.5), (0.5, 0.5, 0.5, 0.5)],
    &[(0.0, 0.0, 0.5, 1.0), (0.5, 0.0, 0.5, 0.5), (0.5, 0.5, 0.5, 0.5)],
    &[(0.0, 0.0, 1.0, 1.0)],
];

/// Größe einer Layout-Kachel in der Auswahl und Abstände (logisch)
pub const CELL: (i32, i32) = (84, 54);
const CELL_GAP: i32 = 10;
const PAD: i32 = 12;
/// Abstand der Auswahl vom oberen Rand der nutzbaren Fläche
const CHOOSER_TOP: i32 = 14;
/// Zeiger so nah am oberen Bildschirmrand und dort `motion.snap_hold` gehalten → Auswahl erscheint
/// (vorher reichten 56 px unter der Leiste; das kam beim normalen Verschieben zu früh)
const TOP_HOLD: f64 = 4.0;
/// Zeiger so nah an einem Seitenrand → Hälfte/Viertel
const EDGE: f64 = 6.0;

/// Wohin ein Fenster eingerastet ist (für Super+Pfeile)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    /// Drittel und Zweidrittel (Breitbild, Super+Pfeil mehrfach)
    LeftThird,
    CenterThird,
    RightThird,
    LeftTwoThirds,
    RightTwoThirds,
}

impl Slot {
    pub fn fraction(self) -> (f32, f32, f32, f32) {
        match self {
            Slot::Left => (0.0, 0.0, 0.5, 1.0),
            Slot::Right => (0.5, 0.0, 0.5, 1.0),
            Slot::TopLeft => (0.0, 0.0, 0.5, 0.5),
            Slot::TopRight => (0.5, 0.0, 0.5, 0.5),
            Slot::BottomLeft => (0.0, 0.5, 0.5, 0.5),
            Slot::BottomRight => (0.5, 0.5, 0.5, 0.5),
            Slot::LeftThird => (0.0, 0.0, 1.0 / 3.0, 1.0),
            Slot::CenterThird => (1.0 / 3.0, 0.0, 1.0 / 3.0, 1.0),
            Slot::RightThird => (2.0 / 3.0, 0.0, 1.0 / 3.0, 1.0),
            Slot::LeftTwoThirds => (0.0, 0.0, 2.0 / 3.0, 1.0),
            Slot::RightTwoThirds => (1.0 / 3.0, 0.0, 2.0 / 3.0, 1.0),
        }
    }

    const ALL: [Slot; 11] = [
        Slot::Left,
        Slot::Right,
        Slot::TopLeft,
        Slot::TopRight,
        Slot::BottomLeft,
        Slot::BottomRight,
        Slot::LeftThird,
        Slot::CenterThird,
        Slot::RightThird,
        Slot::LeftTwoThirds,
        Slot::RightTwoThirds,
    ];

    /// Name in der Datei der gemerkten Fenster (winmem.rs)
    pub fn name(self) -> String {
        format!("{self:?}")
    }

    pub fn parse(name: &str) -> Option<Slot> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }

    /// Platz zu einem Feld der Layout-Auswahl (alle Felder außer Vollbild haben einen)
    fn of_zone(f: (f32, f32, f32, f32)) -> Option<Slot> {
        Self::ALL.into_iter().find(|s| s.fraction() == f)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Target {
    /// Fläche (logisch, inkl. Titelleiste) und Art
    Rect(Rectangle<i32, Logical>, Slot),
    Maximize(Rectangle<i32, Logical>),
}

impl Target {
    fn rect(&self) -> Rectangle<i32, Logical> {
        match self {
            Target::Rect(r, _) | Target::Maximize(r) => *r,
        }
    }
}

/// Zustand während eines Zieh-Vorgangs
pub struct SnapUi {
    pub window: Window,
    area: Rectangle<i32, Logical>,
    output: Output,
    target: Option<Target>,
    /// Vorschau: animiertes Rechteck (von, nach, Start) und Sichtbarkeit (von, nach, Start)
    preview: Option<(Rectangle<f64, Logical>, Rectangle<f64, Logical>, Instant)>,
    preview_vis: (f32, f32, Instant),
    chooser: bool,
    chooser_vis: (f32, f32, Instant),
    hover: Option<(usize, usize)>,
    /// Seit wann der Zeiger oben am Rand steht, und die letzte Zeigerposition (für `tick`)
    top_since: Option<Instant>,
    last_pos: Point<f64, Logical>,
}

thread_local! {
    static PREVIEW_BUF: RefCell<Option<((i32, i32, i32), MemoryRenderBuffer)>> = const { RefCell::new(None) };
    static CHOOSER_BUF: RefCell<Option<((Option<(usize, usize)>, i32), MemoryRenderBuffer, (i32, i32))>> = const { RefCell::new(None) };
}

fn gap() -> i32 {
    nocta_design::tokens().spacing.get("sm").copied().unwrap_or(8) as i32
}

/// Zone (Anteile) → Fensterfläche mit Abstand: außen und zwischen Nachbarn je `gap`
pub fn zone_rect(area: Rectangle<i32, Logical>, f: (f32, f32, f32, f32)) -> Rectangle<i32, Logical> {
    let g = gap();
    let (aw, ah) = ((area.size.w - g) as f32, (area.size.h - g) as f32);
    let x0 = area.loc.x + g + (f.0 * aw).round() as i32;
    let y0 = area.loc.y + g + (f.1 * ah).round() as i32;
    let x1 = area.loc.x + ((f.0 + f.2) * aw).round() as i32;
    let y1 = area.loc.y + ((f.1 + f.3) * ah).round() as i32;
    Rectangle::new((x0, y0).into(), (x1 - x0, y1 - y0).into())
}

/// Lage der Layout-Auswahl
pub fn chooser_rect(area: Rectangle<i32, Logical>) -> Rectangle<i32, Logical> {
    let n = LAYOUTS.len() as i32;
    let w = 2 * PAD + n * CELL.0 + (n - 1) * CELL_GAP;
    let h = 2 * PAD + CELL.1;
    Rectangle::new((area.loc.x + (area.size.w - w) / 2, area.loc.y + CHOOSER_TOP).into(), (w, h).into())
}

/// Zone einer Kachel in Auswahl-Koordinaten (relativ zur Auswahl)
pub fn cell_zone(layout: usize, zone: usize) -> Rectangle<f32, Logical> {
    let (fx, fy, fw, fh) = LAYOUTS[layout][zone];
    let x = (PAD + layout as i32 * (CELL.0 + CELL_GAP)) as f32;
    let y = PAD as f32;
    let g = 2.0;
    let (cw, ch) = (CELL.0 as f32 - g, CELL.1 as f32 - g);
    Rectangle::new((x + g + fx * cw, y + g + fy * ch).into(), ((fw * cw - g).max(1.0), (fh * ch - g).max(1.0)).into())
}

fn chooser_hit(area: Rectangle<i32, Logical>, pos: Point<f64, Logical>) -> Option<(usize, usize)> {
    let c = chooser_rect(area);
    let p = pos - c.loc.to_f64();
    for l in 0..LAYOUTS.len() {
        for z in 0..LAYOUTS[l].len() {
            let r = cell_zone(l, z);
            // etwas großzügiger treffen (Fugen zählen zur nächsten Zone)
            if p.x >= (r.loc.x - 1.5) as f64
                && p.x < (r.loc.x + r.size.w + 1.5) as f64
                && p.y >= (r.loc.y - 1.5) as f64
                && p.y < (r.loc.y + r.size.h + 1.5) as f64
            {
                return Some((l, z));
            }
        }
    }
    None
}

/// Liegt neben dieser Kante ein anderer Bildschirm? Dann kein Einrasten (das Fenster soll hinüber).
fn neighbour(state: &Nocta, pos: Point<f64, Logical>, dx: f64) -> bool {
    state.output_at((pos.x + dx, pos.y).into()).is_some()
}

/// Bei jeder Bewegung des Zieh-Grabs
pub fn drag_motion(state: &mut Nocta, window: &Window, pos: Point<f64, Logical>) {
    let Some(output) = state.output_at(pos).or_else(|| state.primary_output()) else { return };
    let (Some(geo), Some(area)) = (state.space.output_geometry(&output), state.usable_area(&output)) else { return };
    let now = Instant::now();
    let ui = state.snap.get_or_insert_with(|| SnapUi {
        window: window.clone(),
        area,
        output: output.clone(),
        target: None,
        preview: None,
        preview_vis: (0.0, 0.0, now),
        chooser: false,
        chooser_vis: (0.0, 0.0, now),
        hover: None,
        top_since: None,
        last_pos: pos,
    });
    ui.area = area;
    ui.output = output;
    ui.last_pos = pos;
    let at_top = pos.y - (geo.loc.y as f64) < TOP_HOLD;
    if !at_top {
        ui.top_since = None;
    } else if ui.top_since.is_none() {
        ui.top_since = Some(now);
    }
    let held = ui.top_since.is_some_and(|t| now.duration_since(t).as_millis() as u32 >= nocta_design::tokens().motion.snap_hold);
    // Einmal offen, bleibt die Auswahl, solange der Zeiger in ihr oder knapp darunter ist
    let c = chooser_rect(area);
    let in_chooser = ui.chooser && pos.y < (c.loc.y + c.size.h + 28) as f64;
    let chooser = held || in_chooser;
    let hover = if chooser { chooser_hit(area, pos) } else { None };
    let left = pos.x - (geo.loc.x as f64) < EDGE && !neighbour(state, pos, -EDGE * 2.0);
    let right = (geo.loc.x + geo.size.w) as f64 - pos.x < EDGE && !neighbour(state, pos, EDGE * 2.0);
    let top_edge = pos.y - (geo.loc.y as f64) < 3.0;
    let qh = area.size.h as f64 / 4.0;
    let (in_top_quarter, in_bottom_quarter) = (pos.y < area.loc.y as f64 + qh, pos.y > (area.loc.y + area.size.h) as f64 - qh);
    let target = if let Some((l, z)) = hover {
        Some(match Slot::of_zone(LAYOUTS[l][z]) {
            Some(slot) => Target::Rect(zone_rect(area, LAYOUTS[l][z]), slot),
            None => Target::Maximize(area),
        })
    } else if left || right {
        let slot = match (left, in_top_quarter, in_bottom_quarter) {
            (true, true, _) => Slot::TopLeft,
            (true, _, true) => Slot::BottomLeft,
            (true, _, _) => Slot::Left,
            (false, true, _) => Slot::TopRight,
            (false, _, true) => Slot::BottomRight,
            (false, _, _) => Slot::Right,
        };
        Some(Target::Rect(zone_rect(area, slot.fraction()), slot))
    } else if top_edge {
        // Oben gegen den Rand: Maximieren ist die Vorgabe, auch wenn die Auswahl schon offen ist
        Some(Target::Maximize(area))
    } else {
        None
    };
    let ui = state.snap.as_mut().unwrap();
    if chooser != ui.chooser {
        let v = vis(ui.chooser_vis, now);
        ui.chooser_vis = (v, if chooser { 1.0 } else { 0.0 }, now);
        ui.chooser = chooser;
    }
    ui.hover = hover;
    if target != ui.target {
        let shown = target.is_some();
        let v = vis(ui.preview_vis, now);
        if shown != ui.target.is_some() {
            ui.preview_vis = (v, if shown { 1.0 } else { 0.0 }, now);
        }
        if let Some(t) = target {
            let to = t.rect().to_f64();
            // Aus dem Fenster heraus wachsen, sonst von der bisherigen Fläche weitergleiten
            let from = match ui.preview {
                Some(p) if ui.target.is_some() => current_rect(p, now),
                _ => state.space.element_location(window).map(|l| decorations::visual_rect(window, l)).unwrap_or(to),
            };
            state.snap.as_mut().unwrap().preview = Some((from, to, now));
        }
        state.snap.as_mut().unwrap().target = target;
    }
    state.needs_redraw = true;
}

fn spring_t(start: Instant, now: Instant) -> f32 {
    let t = nocta_design::tokens();
    let dur = nocta_design::motion::scaled("maximize", t.motion.open).as_secs_f32();
    if dur <= 0.0 {
        return 1.0;
    }
    nocta_design::motion::ease(t.motion.ease_spring, (now.duration_since(start).as_secs_f32() / dur).min(1.0))
}

fn vis(v: (f32, f32, Instant), now: Instant) -> f32 {
    let t = nocta_design::tokens();
    // schnell da, weich weg (DESIGN.md)
    let (ms, curve) = if v.1 > v.0 { (t.motion.fast, t.motion.ease_out) } else { (t.motion.close, t.motion.ease_accelerate) };
    let dur = nocta_design::motion::scaled("maximize", ms).as_secs_f32();
    let p = if dur <= 0.0 { 1.0 } else { (now.duration_since(v.2).as_secs_f32() / dur).min(1.0) };
    v.0 + (v.1 - v.0) * nocta_design::motion::ease(curve, p)
}

fn current_rect(p: (Rectangle<f64, Logical>, Rectangle<f64, Logical>, Instant), now: Instant) -> Rectangle<f64, Logical> {
    let k = spring_t(p.2, now) as f64;
    let lerp = |a: f64, b: f64| a + (b - a) * k;
    Rectangle::new(
        (lerp(p.0.loc.x, p.1.loc.x), lerp(p.0.loc.y, p.1.loc.y)).into(),
        (lerp(p.0.size.w, p.1.size.w).max(1.0), lerp(p.0.size.h, p.1.size.h).max(1.0)).into(),
    )
}

/// Zieh-Vorgang endet (Taste los): Ziel anwenden. `apply` = false bei Abbruch.
pub fn drag_end(state: &mut Nocta, apply: bool) {
    let Some(ui) = state.snap.take() else { return };
    if apply {
        match ui.target {
            Some(Target::Maximize(_)) => state.set_maximized(&ui.window, true),
            Some(Target::Rect(r, slot)) => state.snap_window(&ui.window, r, slot),
            None => {}
        }
    }
    state.needs_redraw = true;
}

/// Je Bild (tick_animations): Hält der Zeiger still oben am Rand, kommt keine Bewegung mehr;
/// die Auswahl muss trotzdem nach `motion.snap_hold` erscheinen.
pub fn tick(state: &mut Nocta) {
    let Some(ui) = state.snap.as_ref() else { return };
    let due = !ui.chooser && ui.top_since.is_some_and(|t| t.elapsed().as_millis() as u32 >= nocta_design::tokens().motion.snap_hold);
    if due {
        let (w, p) = (ui.window.clone(), ui.last_pos);
        drag_motion(state, &w, p);
    }
}

/// Läuft noch etwas? (tick_animations)
pub fn animating(state: &Nocta) -> bool {
    state.snap.is_some()
}

impl Nocta {
    /// Fenster in eine Fläche (logisch, inkl. Titelleiste) setzen; alte Größe merken.
    pub fn snap_window(&mut self, window: &Window, r: Rectangle<i32, Logical>, slot: Slot) {
        let Some(toplevel) = window.toplevel() else { return };
        let data = WindowData::get(window);
        if data.placed.get() {
            self.queue_sound("snap");
        }
        let tb = decorations::frame_top(window);
        let from = self.space.element_location(window).map(|l| decorations::visual_rect(window, l));
        let maximized = toplevel.with_pending_state(|s| s.states.contains(xdg_toplevel::State::Maximized));
        if data.restore.get().is_none() && !maximized {
            let loc = self.space.element_location(window).unwrap_or_default();
            data.restore.set(Some(Rectangle::new(loc, window.geometry().size)));
        }
        data.snapped.set(Some(slot));
        toplevel.with_pending_state(|s| {
            s.states.unset(xdg_toplevel::State::Maximized);
            s.size = Some((r.size.w, r.size.h - tb).into());
        });
        toplevel.send_pending_configure();
        self.relocate(&window, (r.loc.x, r.loc.y + tb));
        if let (Some(from), Some(l)) = (from, self.space.element_location(window)) {
            let to = decorations::visual_rect(window, l);
            data.anim.start(crate::anim::Kind::Resize { from, to });
        }
        self.regroup(window);
        self.note_window(window);
        self.needs_redraw = true;
    }

    /// Eingerastetes Fenster auf die alte Größe zurück. `grab_x`: Zeiger-x beim Herausziehen
    /// (das Fenster bleibt proportional unter dem Zeiger), sonst alte Position.
    pub fn unsnap_window(&mut self, window: &Window, grab: Option<Point<f64, Logical>>) {
        let data = WindowData::get(window);
        data.group.set(None);
        if data.snapped.take().is_none() {
            return;
        }
        let Some(toplevel) = window.toplevel() else { return };
        let Some(restore) = data.restore.take() else { return };
        let from = self.space.element_location(window).map(|l| decorations::visual_rect(window, l));
        toplevel.with_pending_state(|s| s.size = Some(restore.size));
        toplevel.send_pending_configure();
        let loc = match (grab, self.space.element_location(window)) {
            (Some(p), Some(l)) => {
                let cur_w = window.geometry().size.w.max(1) as f64;
                let rel = ((p.x - l.x as f64) / cur_w).clamp(0.0, 1.0);
                Point::from(((p.x - rel * restore.size.w as f64).round() as i32, l.y))
            }
            _ => restore.loc,
        };
        self.relocate(&window, loc);
        if let (Some(from), Some(l)) = (from, self.space.element_location(window)) {
            data.anim.start(crate::anim::Kind::Resize { from, to: decorations::visual_rect(window, l) });
        }
        self.needs_redraw = true;
    }

    /// Super+Pfeil
    pub fn snap_key(&mut self, window: &Window, dir: (i32, i32)) {
        let Some(output) = self.output_of_window(window) else { return };
        let Some(area) = self.usable_area(&output) else { return };
        let maximized = window.toplevel().is_some_and(|t| t.with_pending_state(|s| s.states.contains(xdg_toplevel::State::Maximized)));
        let cur = WindowData::get(window).snapped.get();
        let next = next_slot(cur, dir, area.size.w as f64 / area.size.h.max(1) as f64 >= ULTRAWIDE);
        match (next, dir) {
            (Some(slot), _) => {
                if maximized {
                    self.set_maximized(window, false);
                }
                self.snap_window(window, zone_rect(area, slot.fraction()), slot)
            }
            (None, (0, -1)) => {
                if cur.is_some() {
                    self.unsnap_window(window, None);
                }
                self.set_maximized(window, true)
            }
            (None, (0, 1)) if maximized => self.set_maximized(window, false),
            (None, (0, 1)) if cur.is_some() => self.unsnap_window(window, None),
            (None, (0, 1)) => self.minimize_window(window),
            _ => {}
        }
    }
}

/// Ab diesem Seitenverhältnis der nutzbaren Fläche gibt es Drittel per Tastatur (21:9 ≈ 2,3;
/// 16:9 ≈ 1,8 bleibt bei Hälften und Vierteln).
const ULTRAWIDE: f64 = 2.0;

/// Nächste Stelle für Super+Pfeil. Auf Breitbild wechselt mehrfaches Super+← zwischen Hälfte,
/// Drittel und zwei Dritteln; aus einem Drittel führt der Pfeil zur Mitte hin ins mittlere Drittel.
fn next_slot(cur: Option<Slot>, dir: (i32, i32), wide: bool) -> Option<Slot> {
    use Slot::*;
    match (cur, dir, wide) {
        (Some(Left), (-1, 0), true) => Some(LeftThird),
        (Some(LeftThird), (-1, 0), true) => Some(LeftTwoThirds),
        (Some(LeftTwoThirds), (-1, 0), true) => Some(Left),
        (Some(Right), (1, 0), true) => Some(RightThird),
        (Some(RightThird), (1, 0), true) => Some(RightTwoThirds),
        (Some(RightTwoThirds), (1, 0), true) => Some(Right),
        (Some(RightThird), (-1, 0), true) | (Some(LeftThird), (1, 0), true) => Some(CenterThird),
        (Some(CenterThird), (-1, 0), true) => Some(LeftThird),
        (Some(CenterThird), (1, 0), true) => Some(RightThird),
        (_, (-1, 0), _) => Some(Left),
        (_, (1, 0), _) => Some(Right),
        (Some(Left), (0, -1), _) => Some(TopLeft),
        (Some(Right), (0, -1), _) => Some(TopRight),
        (Some(Left), (0, 1), _) => Some(BottomLeft),
        (Some(Right), (0, 1), _) => Some(BottomRight),
        (Some(BottomLeft), (0, -1), _) | (Some(TopLeft), (0, 1), _) => Some(Left),
        (Some(BottomRight), (0, -1), _) | (Some(TopRight), (0, 1), _) => Some(Right),
        _ => None,
    }
}

/// Vorschau hinter dem gezogenen Fenster (oberstes zuerst)
pub fn preview_elements<R>(renderer: &mut R, state: &Nocta, output: &Output, window: &Window) -> Vec<NoctaElement<R>>
where
    R: ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    let Some(ui) = &state.snap else { return Vec::new() };
    if &ui.window != window {
        return Vec::new();
    }
    let now = Instant::now();
    let alpha = vis(ui.preview_vis, now);
    let (Some(p), Some(geo)) = (ui.preview, state.space.output_geometry(output)) else { return Vec::new() };
    if alpha <= 0.01 || ui.output != *output {
        return Vec::new();
    }
    let rect = current_rect(p, now);
    let scale = output.current_scale().fractional_scale();
    let k = scale.ceil() as i32;
    let size = (p.1.size.w.round() as i32, p.1.size.h.round() as i32);
    PREVIEW_BUF.with(|b| {
        let mut b = b.borrow_mut();
        if b.as_ref().is_none_or(|(key, _)| *key != (size.0, size.1, k)) {
            let px = crate::chrome::snap_preview(size.0, size.1, k);
            *b = Some((
                (size.0, size.1, k),
                MemoryRenderBuffer::from_slice(&px, Fourcc::Argb8888, (size.0 * k, size.1 * k), k, Transform::Normal, None),
            ));
        }
        let buf = &b.as_ref().unwrap().1;
        let loc = ((rect.loc.x - geo.loc.x as f64) * scale, (rect.loc.y - geo.loc.y as f64) * scale);
        MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            loc,
            buf,
            Some(alpha),
            None,
            Some((rect.size.w.round() as i32, rect.size.h.round() as i32).into()),
            Kind::Unspecified,
        )
        .ok()
        .map(NoctaElement::Memory)
        .into_iter()
        .collect()
    })
}

/// Layout-Auswahl über allem
pub fn chooser_elements<R>(renderer: &mut R, state: &Nocta, output: &Output) -> Vec<NoctaElement<R>>
where
    R: ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    let Some(ui) = &state.snap else { return Vec::new() };
    let now = Instant::now();
    let v = vis(ui.chooser_vis, now);
    let Some(geo) = state.space.output_geometry(output) else { return Vec::new() };
    if v <= 0.01 || ui.output != *output {
        return Vec::new();
    }
    let scale = output.current_scale().fractional_scale();
    let k = scale.ceil() as i32;
    let c = chooser_rect(ui.area);
    CHOOSER_BUF.with(|b| {
        let mut b = b.borrow_mut();
        if b.as_ref().is_none_or(|(key, _, _)| *key != (ui.hover, k)) {
            let f = crate::chrome::snap_chooser(c.size.w, c.size.h, ui.hover, k);
            *b = Some((
                (ui.hover, k),
                MemoryRenderBuffer::from_slice(&f.pixels, Fourcc::Argb8888, f.size, k, Transform::Normal, None),
                f.offset,
            ));
        }
        let (_, buf, off) = b.as_ref().unwrap();
        // Hereinschweben: von oben gleiten, beim Ankommen leicht nachfedern
        let dy = -(1.0 - v as f64) * 24.0;
        let loc = (((c.loc.x + off.0 - geo.loc.x) as f64) * scale, ((c.loc.y + off.1 - geo.loc.y) as f64 + dy) * scale);
        MemoryRenderBufferRenderElement::from_buffer(renderer, loc, buf, Some(v), None, None, Kind::Unspecified)
            .ok()
            .map(NoctaElement::Memory)
            .into_iter()
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_leave_even_gaps_and_cover_the_area() {
        let area = Rectangle::new((0, 40).into(), (1600, 860).into());
        let g = gap();
        let l = zone_rect(area, Slot::Left.fraction());
        let r = zone_rect(area, Slot::Right.fraction());
        assert_eq!((l.loc.x, l.loc.y), (g, 40 + g));
        assert_eq!(r.loc.x - (l.loc.x + l.size.w), g, "Fuge zwischen den Hälften");
        assert_eq!(1600 - (r.loc.x + r.size.w), g, "Rand rechts");
        assert_eq!(40 + 860 - (l.loc.y + l.size.h), g, "Rand unten");
        let thirds: Vec<_> = LAYOUTS[2].iter().map(|f| zone_rect(area, *f)).collect();
        assert!(thirds.windows(2).all(|w| w[1].loc.x - (w[0].loc.x + w[0].size.w) == g));
    }

    #[test]
    fn super_arrows_cycle_thirds_only_on_ultrawide() {
        use Slot::*;
        // 16:9: immer Hälften
        assert_eq!(next_slot(Some(Left), (-1, 0), false), Some(Left));
        // 21:9: Hälfte → Drittel → zwei Drittel → Hälfte
        assert_eq!(next_slot(None, (-1, 0), true), Some(Left));
        assert_eq!(next_slot(Some(Left), (-1, 0), true), Some(LeftThird));
        assert_eq!(next_slot(Some(LeftThird), (-1, 0), true), Some(LeftTwoThirds));
        assert_eq!(next_slot(Some(LeftTwoThirds), (-1, 0), true), Some(Left));
        // Zur Mitte hin: mittleres Drittel
        assert_eq!(next_slot(Some(LeftThird), (1, 0), true), Some(CenterThird));
        assert_eq!(next_slot(Some(CenterThird), (1, 0), true), Some(RightThird));
        let (x, _, w, _) = CenterThird.fraction();
        assert!((x - 1.0 / 3.0).abs() < 1e-6 && (w - 1.0 / 3.0).abs() < 1e-6);
    }

    #[test]
    fn every_chooser_zone_has_a_slot() {
        for f in LAYOUTS.iter().filter(|l| l.len() > 1).flat_map(|l| l.iter()) {
            assert!(Slot::of_zone(*f).is_some(), "{f:?}");
        }
        assert_eq!(Slot::of_zone((0.0, 0.0, 1.0, 1.0)), None);
    }

    #[test]
    fn chooser_cells_are_hit_by_the_pointer() {
        let area = Rectangle::new((0, 40).into(), (1600, 860).into());
        let c = chooser_rect(area);
        for l in 0..LAYOUTS.len() {
            for z in 0..LAYOUTS[l].len() {
                let r = cell_zone(l, z);
                let p = (c.loc.x as f64 + (r.loc.x + r.size.w / 2.0) as f64, c.loc.y as f64 + (r.loc.y + r.size.h / 2.0) as f64);
                assert_eq!(chooser_hit(area, p.into()), Some((l, z)));
            }
        }
        assert_eq!(chooser_hit(area, (5.0, 300.0).into()), None);
    }
}
