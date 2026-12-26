//! Kreis unter jedem Finger auf dem Touchscreen (D-158): wächst beim Berühren, folgt dem Finger,
//! läuft beim Loslassen auseinander und verblasst. Liegt über allen Fenstern, auch über Vollbild.
//!
//! Ein ruhender Finger braucht kein neues Bild. Die Bildschirmtastatur hebt ihre Tasten selbst
//! hervor und bekommt keinen Kreis. Maße und Zeiten: `[touch]` der Design-Tokens, abschaltbar in
//! den Einstellungen (`dots` in `~/.config/nocta/touch`).

use crate::render::NoctaElement;
use crate::state::Nocta;
use nocta_design::motion::{ease, prefs, slowdown};
use nocta_design::tokens;
use smithay::backend::allocator::Fourcc;
use smithay::backend::input::TouchSlot;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::{ImportAll, ImportMem};
use smithay::output::Output;
use smithay::utils::{Logical, Point, Transform};
use std::cell::RefCell;
use std::time::Instant;
use tiny_skia::{Color, FillRule, GradientStop, Paint, PathBuilder, Pixmap, RadialGradient, SpreadMode, Stroke};

struct Dot {
    slot: TouchSlot,
    pos: Point<f64, Logical>,
    down: Instant,
    up: Option<Instant>,
}

#[derive(Default)]
pub struct Dots {
    dots: Vec<Dot>,
    /// Puffer dieses Bildes (müssen leben, bis gezeichnet ist)
    bufs: RefCell<Vec<MemoryRenderBuffer>>,
}

/// Anteil einer Zeit (ms aus den Tokens), die seit `since` vergangen ist, 0…1
fn progress(since: Instant, ms: u32) -> f32 {
    (since.elapsed().as_secs_f32() * 1000.0 / (ms.max(1) as f32 * slowdown())).min(1.0)
}

impl Dots {
    fn down(&mut self, slot: TouchSlot, pos: Point<f64, Logical>) {
        self.up(slot);
        self.dots.push(Dot { slot, pos, down: Instant::now(), up: None });
    }

    fn held(&mut self, slot: TouchSlot) -> Option<&mut Dot> {
        self.dots.iter_mut().find(|d| d.slot == slot && d.up.is_none())
    }

    /// `true`, wenn sich dadurch etwas am Bild ändert
    pub fn moved(&mut self, slot: TouchSlot, pos: Point<f64, Logical>) -> bool {
        self.held(slot).is_some_and(|d| std::mem::replace(&mut d.pos, pos) != pos)
    }

    /// `true`, wenn sich dadurch etwas am Bild ändert
    pub fn up(&mut self, slot: TouchSlot) -> bool {
        self.held(slot).map(|d| d.up = Some(Instant::now())).is_some()
    }

    pub fn all_up(&mut self) {
        for d in self.dots.iter_mut().filter(|d| d.up.is_none()) {
            d.up = Some(Instant::now());
        }
    }

    pub fn clear(&mut self) {
        self.dots.clear();
    }

    pub fn count(&self) -> usize {
        self.dots.len()
    }

    /// Nach jedem Bild: verblasste Kreise abräumen; `true`, solange noch ein Bild nötig ist
    /// (auch das eine ohne den letzten Kreis).
    pub fn tick(&mut self) -> bool {
        let t = &tokens().touch;
        let moving = self.dots.iter().any(|d| d.up.is_some() || progress(d.down, t.press) < 1.0);
        self.dots.retain(|d| d.up.is_none_or(|u| progress(u, t.release) < 1.0));
        moving
    }
}

impl Nocta {
    pub fn touch_dot_down(&mut self, slot: TouchSlot, pos: Point<f64, Logical>) {
        let on_keyboard = !self.is_frozen() && self.osk_rect().is_some_and(|r| r.to_f64().contains(pos));
        // Mit dem Stift in der Nähe ist es der Handballen
        if self.tablet.config.dots && !self.pen.near && !on_keyboard {
            self.touch.dots.down(slot, pos);
            self.needs_redraw = true;
        }
    }
}

/// Größe (1 = `radius`) und Deckkraft eines Kreises
fn look(pressed: f32, released: Option<f32>, still: bool) -> (f32, f32) {
    let t = tokens();
    let decel = t.motion.ease_decelerate;
    let size = if still { 1.0 } else { 0.55 + 0.45 * ease(decel, pressed) };
    match released {
        None => (size, 1.0),
        Some(r) => {
            let grown = if still { size } else { size + (t.touch.spread - size) * ease(decel, r) };
            (grown, 1.0 - r)
        }
    }
}

/// Glasscheibe mit hellem Rand; Schatten außen, damit sie auch auf Weiß zu sehen ist.
/// `r` in Gerätepixeln, `s` = Skalierung. Liefert das Bild und den Abstand seiner Mitte vom Rand.
fn draw(r: f32, s: f32, alpha: f32) -> Option<(Pixmap, f32)> {
    let half = (r + 10.0 * s).ceil();
    let mut pm = Pixmap::new(half as u32 * 2, half as u32 * 2)?;
    let accent = tokens().colors.get("accent").copied().unwrap_or(nocta_design::Color { r: 94, g: 232, b: 210, a: 255 });
    let color = |r: u8, g: u8, b: u8, a: f32| Color::from_rgba8(r, g, b, ((a * alpha).clamp(0.0, 1.0) * 255.0).round() as u8);
    let acc = |a: f32| color(accent.r, accent.g, accent.b, a);
    let mid = tiny_skia::Point::from_xy(half, half);
    let radial = |outer: f32, stops: Vec<GradientStop>| {
        RadialGradient::new(mid, mid, outer, stops, SpreadMode::Pad, Default::default()).map(|shader| Paint {
            shader,
            anti_alias: true,
            ..Default::default()
        })
    };
    // Weicher Schatten um die Scheibe
    let outer = r + 9.0 * s;
    let edge = r / outer;
    let shadow = vec![
        GradientStop::new(0.0, color(4, 12, 16, 0.0)),
        GradientStop::new(edge * 0.97, color(4, 12, 16, 0.0)),
        GradientStop::new(edge, color(4, 12, 16, 0.38)),
        GradientStop::new(1.0, color(4, 12, 16, 0.0)),
    ];
    pm.fill_path(&PathBuilder::from_circle(half, half, outer)?, &radial(outer, shadow)?, FillRule::Winding, Default::default(), None);
    // Scheibe: innen fast klar, zum Rand hin Akzentfarbe
    let glass = vec![GradientStop::new(0.0, acc(0.14)), GradientStop::new(0.6, acc(0.2)), GradientStop::new(1.0, acc(0.5))];
    pm.fill_path(&PathBuilder::from_circle(half, half, r)?, &radial(r, glass)?, FillRule::Winding, Default::default(), None);
    // Dünne dunkle Kante außen, sonst verschwindet der helle Rand auf Weiß
    let mut line = Paint { anti_alias: true, ..Default::default() };
    line.set_color(color(4, 40, 44, 0.6));
    let thin = Stroke { width: 1.4 * s, ..Default::default() };
    pm.stroke_path(&PathBuilder::from_circle(half, half, r + 0.6 * s)?, &line, &thin, Default::default(), None);
    let mut rim = Paint { anti_alias: true, ..Default::default() };
    rim.set_color(color(255, 255, 255, 0.9));
    let stroke = Stroke { width: 1.8 * s, ..Default::default() };
    pm.stroke_path(&PathBuilder::from_circle(half, half, r - 0.9 * s)?, &rim, &stroke, Default::default(), None);
    Some((pm, half))
}

/// Kreise auf diesem Ausgang
pub fn elements<R>(renderer: &mut R, state: &Nocta, output: &Output) -> Vec<NoctaElement<R>>
where
    R: ImportAll + ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    let fx = &state.touch.dots;
    let mut bufs = fx.bufs.borrow_mut();
    bufs.clear();
    let Some(geo) = state.space.output_geometry(output).map(|g| g.to_f64()) else { return Vec::new() };
    let scale = output.current_scale().fractional_scale();
    let t = &tokens().touch;
    let still = prefs().all_off;
    let mut out = Vec::new();
    for d in fx.dots.iter().filter(|d| geo.contains(d.pos)) {
        let (size, alpha) = look(progress(d.down, t.press), d.up.map(|u| progress(u, t.release)), still);
        let Some((pm, half)) = draw(t.radius * size * scale as f32, scale as f32, alpha) else { continue };
        let side = (pm.width() as i32, pm.height() as i32);
        let px = crate::chrome::to_argb8888(&pm);
        let buf = MemoryRenderBuffer::from_slice(&px, Fourcc::Argb8888, side, 1, Transform::Normal, None);
        let p = d.pos - geo.loc;
        let loc = (p.x * scale - half as f64, p.y * scale - half as f64);
        if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(renderer, loc, &buf, None, None, None, Kind::Unspecified) {
            out.push(NoctaElement::Memory(e));
        }
        bufs.push(buf);
    }
    out
}
