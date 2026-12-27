//! Zeichenfläche und Bewegung für Insel und Desktop-Widgets. Alle Maße sind logische Pixel, die
//! Fläche rechnet mit `k` auf Gerätepixel um (scharf bei 200 %).
//!
//! [`Ui`] ist „immediate mode“: Eine Seite zeichnet sich in jedem Bild ganz neu und meldet dabei
//! ihre Klickflächen. Hover, Drücken, gleitende Werte und rollende Zahlen merkt sich [`Fx`] unter
//! einem Schlüssel, damit jede Bewegung unterbrechbar bleibt (DESIGN.md, Bewegungsprinzipien).

use crate::icons::rounded;
use crate::text::{self, Weight};
use nocta_design::motion::{ease, Anim};
use nocta_design::{tokens, Color};
use std::collections::HashMap;
use std::hash::Hash;
use tiny_skia::{FillRule, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

pub fn rgb(c: [u8; 3]) -> Color {
    Color { r: c[0], g: c[1], b: c[2], a: 255 }
}

pub fn fade(c: Color, a: f32) -> Color {
    Color { a: (c.a as f32 * a.clamp(0.0, 1.0)).round() as u8, ..c }
}

pub fn mix(a: Color, b: Color, p: f32) -> Color {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * p.clamp(0.0, 1.0)).round() as u8;
    Color { r: m(a.r, b.r), g: m(a.g, b.g), b: m(a.b, b.b), a: m(a.a, b.a) }
}

pub fn paint(c: Color) -> Paint<'static> {
    let mut p = Paint { anti_alias: true, ..Default::default() };
    p.set_color(tiny_skia::Color::from_rgba8(c.r, c.g, c.b, c.a));
    p
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
    pub fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }
    pub fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }
    pub fn grow(&self, d: f32) -> Rect {
        Rect::new(self.x - d, self.y - d, self.w + 2.0 * d, self.h + 2.0 * d)
    }
    /// Um die eigene Mitte skaliert
    pub fn scaled(&self, s: f32) -> Rect {
        Rect::new(self.cx() - self.w * s / 2.0, self.cy() - self.h * s / 2.0, self.w * s, self.h * s)
    }
}

pub struct Canvas {
    pub pm: Pixmap,
    pub k: f32,
}

impl Canvas {
    pub fn new(w: f32, h: f32, k: f32) -> Canvas {
        let px = |v: f32| ((v * k).ceil() as u32).max(1);
        Canvas { pm: Pixmap::new(px(w), px(h)).expect("Fläche"), k }
    }

    fn t(&self) -> Transform {
        Transform::from_scale(self.k, self.k)
    }

    pub fn fill(&mut self, p: &Path, c: Color) {
        let t = self.t();
        self.pm.fill_path(p, &paint(c), FillRule::Winding, t, None);
    }

    pub fn stroke(&mut self, p: &Path, w: f32, c: Color) {
        let s = Stroke { width: w, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
        let t = self.t();
        self.pm.stroke_path(p, &paint(c), &s, t, None);
    }

    pub fn rrect(&mut self, r: Rect, radius: f32, c: Color) {
        if let Some(p) = rounded(r.x, r.y, r.w, r.h, radius) {
            self.fill(&p, c);
        }
    }

    /// Rundes Rechteck wieder durchsichtig machen
    pub fn erase(&mut self, r: Rect, radius: f32) {
        if let Some(p) = rounded(r.x, r.y, r.w, r.h, radius) {
            let paint = Paint { blend_mode: tiny_skia::BlendMode::Clear, anti_alias: true, ..Paint::default() };
            self.pm.fill_path(&p, &paint, FillRule::Winding, self.t(), None);
        }
    }

    pub fn outline(&mut self, r: Rect, radius: f32, w: f32, c: Color) {
        if let Some(p) = rounded(r.x + w / 2.0, r.y + w / 2.0, r.w - w, r.h - w, radius - w / 2.0) {
            self.stroke(&p, w, c);
        }
    }

    pub fn circle(&mut self, x: f32, y: f32, r: f32, c: Color) {
        let mut pb = PathBuilder::new();
        pb.push_circle(x, y, r);
        if let Some(p) = pb.finish() {
            self.fill(&p, c);
        }
    }

    pub fn line(&mut self, pts: &[(f32, f32)], w: f32, c: Color) {
        self.poly(pts, false).inspect(|p| self.stroke(p, w, c));
    }

    fn poly(&self, pts: &[(f32, f32)], close: bool) -> Option<Path> {
        let mut pb = PathBuilder::new();
        for (i, (x, y)) in pts.iter().enumerate() {
            if i == 0 {
                pb.move_to(*x, *y)
            } else {
                pb.line_to(*x, *y)
            }
        }
        if close {
            pb.close();
        }
        pb.finish()
    }

    /// Gefülltes Vieleck mit weichen Ecken (Strich in derselben Farbe rundet sie)
    pub fn solid(&mut self, pts: &[(f32, f32)], round: f32, c: Color) {
        let Some(p) = self.poly(pts, true) else { return };
        if round > 0.0 && c.a == 255 {
            self.stroke(&p, round, c);
        }
        self.fill(&p, c);
    }

    /// Kreisbogen ab 12 Uhr im Uhrzeigersinn; `from`, `to` in Umdrehungen
    pub fn arc(&mut self, x: f32, y: f32, r: f32, from: f32, to: f32, w: f32, c: Color) {
        if to - from <= 0.0005 {
            return;
        }
        let n = ((to - from) * 64.0).ceil().max(2.0) as i32;
        let pts: Vec<_> = (0..=n)
            .map(|i| {
                let a = (from + (to - from) * i as f32 / n as f32) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                (x + a.cos() * r, y + a.sin() * r)
            })
            .collect();
        self.line(&pts, w, c);
    }

    pub fn text(&mut self, s: &str, size: f32, wt: Weight, x: f32, cy: f32, c: Color) {
        if c.a > 0 {
            let k = self.k;
            text::draw(&mut self.pm, s, size * k, wt, x * k, cy * k, c);
        }
    }

    pub fn width(&self, s: &str, size: f32, wt: Weight) -> f32 {
        text::measure(s, size * self.k, wt) / self.k
    }

    pub fn center(&mut self, s: &str, size: f32, wt: Weight, cx: f32, cy: f32, c: Color) {
        let w = self.width(s, size, wt);
        self.text(s, size, wt, cx - w / 2.0, cy, c);
    }

    pub fn right(&mut self, s: &str, size: f32, wt: Weight, x1: f32, cy: f32, c: Color) {
        let w = self.width(s, size, wt);
        self.text(s, size, wt, x1 - w, cy, c);
    }

    pub fn ellipsize(&self, s: &str, size: f32, wt: Weight, max: f32) -> String {
        text::ellipsize(s, size * self.k, wt, max * self.k)
    }

    /// Bild deckend in `r` (überstehendes abgeschnitten), mit runden Ecken
    pub fn image(&mut self, img: &Pixmap, r: Rect, radius: f32, alpha: f32) {
        if r.w < 0.5 || r.h < 0.5 {
            return;
        }
        let (iw, ih) = (img.width() as f32, img.height() as f32);
        let s = (r.w / iw).max(r.h / ih);
        let (dx, dy) = (r.cx() - iw * s / 2.0, r.cy() - ih * s / 2.0);
        self.image_with(img, r, radius, alpha, Transform::from_row(s, 0.0, 0.0, s, dx, dy));
    }

    /// Bild auf `r` gestaucht (Umblättern des Covers)
    pub fn image_squeezed(&mut self, img: &Pixmap, r: Rect, radius: f32, alpha: f32) {
        if r.w < 0.5 || r.h < 0.5 {
            return;
        }
        let (sx, sy) = (r.w / img.width() as f32, r.h / img.height() as f32);
        self.image_with(img, r, radius.min(r.w / 2.0), alpha, Transform::from_row(sx, 0.0, 0.0, sy, r.x, r.y));
    }

    fn image_with(&mut self, img: &Pixmap, r: Rect, radius: f32, alpha: f32, t: Transform) {
        let Some(p) = rounded(r.x, r.y, r.w, r.h, radius) else { return };
        let q = tiny_skia::FilterQuality::Bilinear;
        let shader = tiny_skia::Pattern::new(img.as_ref(), tiny_skia::SpreadMode::Pad, q, alpha.clamp(0.0, 1.0), t);
        let paint = Paint { shader, anti_alias: true, ..Default::default() };
        let t = self.t();
        self.pm.fill_path(&p, &paint, FillRule::Winding, t, None);
    }

    /// Waagerechter Bereich, in dem alles außerhalb weggeblendet wird (Lauftext)
    pub fn fade_sides(&mut self, r: Rect, soft: f32) {
        let k = self.k;
        let w = self.pm.width() as i32;
        let (y0, y1) = (((r.y * k) as i32).max(0), (((r.y + r.h) * k).ceil() as i32).min(self.pm.height() as i32));
        let data = self.pm.data_mut();
        for y in y0..y1 {
            for x in ((r.x * k) as i32).max(0)..(((r.x + r.w) * k).ceil() as i32).min(w) {
                let lx = x as f32 / k - r.x;
                let a = (lx / soft).min((r.w - lx) / soft).clamp(0.0, 1.0);
                if a < 1.0 {
                    let i = ((y * w + x) * 4) as usize;
                    data[i..i + 4].iter_mut().for_each(|v| *v = (*v as f32 * a) as u8);
                }
            }
        }
    }

    /// Als ARGB8888 für wl_shm
    pub fn into_argb(self) -> Vec<u8> {
        let mut v = self.pm.take();
        v.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
        v
    }
}

// ---- Bewegung -----------------------------------------------------------------------------------

/// Echte Feder (Masse 1): schwingt nach, behält beim Zielwechsel ihr Tempo
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
    pub to: f32,
}

impl Spring {
    pub fn at(x: f32) -> Spring {
        Spring { x, v: 0.0, to: x }
    }
    /// `dt` Sekunden weiter; in kleinen Schritten, damit auch Aussetzer stabil bleiben
    pub fn step(&mut self, dt: f32, stiffness: f32, damping: f32) {
        let n = (dt / 0.002).ceil().clamp(1.0, 200.0);
        let h = dt.min(0.4) / n;
        for _ in 0..n as i32 {
            self.v += ((self.to - self.x) * stiffness - self.v * damping) * h;
            self.x += self.v * h;
        }
    }
    pub fn resting(&self, eps: f32) -> bool {
        (self.to - self.x).abs() < eps && self.v.abs() < eps * 10.0
    }
    pub fn settle(&mut self, eps: f32) {
        if self.resting(eps) {
            (self.x, self.v) = (self.to, 0.0);
        }
    }
}

/// Gemerkte Bewegungen einer Fläche; `H` ist die Art ihrer Klickflächen
pub struct Fx<H> {
    pub hover: Option<H>,
    pub pressed: Option<H>,
    hovers: HashMap<H, Anim>,
    presses: HashMap<H, Anim>,
    values: HashMap<&'static str, Anim>,
    rolls: HashMap<&'static str, (String, String, Anim)>,
    /// Seit [`Fx::begin`] bewegt sich noch etwas
    pub moving: bool,
}

impl<H> Default for Fx<H> {
    fn default() -> Self {
        Fx {
            hover: None,
            pressed: None,
            hovers: HashMap::new(),
            presses: HashMap::new(),
            values: HashMap::new(),
            rolls: HashMap::new(),
            moving: false,
        }
    }
}

impl<H: Copy + Eq + Hash> Fx<H> {
    pub fn begin(&mut self) {
        self.moving = false;
        self.hovers.retain(|_, a| !(a.done() && a.to == 0.0));
        self.presses.retain(|_, a| !(a.done() && a.to == 0.0));
    }

    fn track(map: &mut HashMap<H, Anim>, h: H, on: bool, (inn, out): (u32, u32), moving: &mut bool) -> f32 {
        let m = &tokens().motion;
        if !on && !map.contains_key(&h) {
            return 0.0;
        }
        let a = map.entry(h).or_insert_with(|| Anim::still(0.0));
        a.retarget(if on { 1.0 } else { 0.0 }, if on { inn } else { out }, m.ease_out);
        *moving |= !a.done();
        a.value()
    }

    /// 0…1: Zeiger über `h`
    pub fn hovered(&mut self, h: H) -> f32 {
        let m = &tokens().motion;
        Self::track(&mut self.hovers, h, self.hover == Some(h), (m.hover, m.normal), &mut self.moving)
    }

    /// 0…1: `h` gedrückt
    pub fn press(&mut self, h: H) -> f32 {
        let m = &tokens().motion;
        Self::track(&mut self.presses, h, self.pressed == Some(h), (m.press, m.slow), &mut self.moving)
    }

    /// Wert, der weich zu seinem Ziel gleitet (beim ersten Mal steht er gleich dort)
    pub fn glide(&mut self, key: &'static str, to: f32, ms: u32, curve: [f32; 4]) -> f32 {
        let a = self.values.entry(key).or_insert_with(|| Anim::still(to));
        a.retarget(to, ms, curve);
        self.moving |= !a.done();
        a.value()
    }

    /// Wechselnder Text: (vorher, jetzt, Fortschritt 0…1)
    pub fn roll(&mut self, key: &'static str, now: &str, ms: u32) -> (String, String, f32) {
        let m = &tokens().motion;
        let e = self.rolls.entry(key).or_insert_with(|| (now.into(), now.into(), Anim::still(1.0)));
        if e.1 != now {
            *e = (std::mem::replace(&mut e.1, now.into()), now.into(), Anim::new(0.0, 1.0, ms, m.ease_out));
        }
        self.moving |= !e.2.done();
        (e.0.clone(), e.1.clone(), e.2.value())
    }
}

/// Eine Seite beim Zeichnen
pub struct Ui<'a, H> {
    pub c: &'a mut Canvas,
    pub fx: &'a mut Fx<H>,
    /// Klickflächen, spätere liegen oben
    pub hits: Vec<(Rect, H)>,
}

pub fn hit_at<H: Copy>(hits: &[(Rect, H)], x: f32, y: f32) -> Option<(Rect, H)> {
    hits.iter().rev().find(|(r, _)| r.has(x, y)).copied()
}

impl<H: Copy + Eq + Hash> Ui<'_, H> {
    pub fn zone(&mut self, r: Rect, h: H) {
        self.hits.push((r, h));
    }

    /// Runder Knopf: Füllung wächst aus der Mitte, das Zeichen zoomt mit; liefert (Zoom, Hover)
    pub fn round(&mut self, x: f32, y: f32, r: f32, h: H, solid: Option<Color>) -> (f32, f32) {
        let t = tokens();
        self.zone(Rect::new(x - r, y - r, 2.0 * r, 2.0 * r), h);
        let (hv, pr) = (self.fx.hovered(h), self.fx.press(h));
        let zoom = 1.0 + 0.08 * hv - 0.14 * pr;
        match solid {
            Some(c) => self.c.circle(x, y, r * zoom, mix(c, t.color("text-primary"), 0.18 * hv)),
            None if hv > 0.001 => self.c.circle(x, y, r * (0.55 + 0.45 * hv) * zoom, fade(t.color("text-primary"), 0.13 * hv)),
            None => {}
        }
        (zoom, hv)
    }

    /// Pille mit Beschriftung; `on` = ausgewählt oder Hauptaktion
    pub fn pill(&mut self, r: Rect, label: &str, h: H, on: bool) {
        let t = tokens();
        self.zone(r, h);
        let (hv, pr) = (self.fx.hovered(h), self.fx.press(h));
        let r = r.scaled(1.0 + 0.03 * hv - 0.05 * pr);
        let ink = t.color("text-primary");
        let (bg, fg) =
            if on { (mix(t.color("accent"), t.color("accent-hover"), hv), t.color("text-on-accent")) } else { (fade(ink, 0.10), ink) };
        self.c.rrect(r, r.h / 2.0, bg);
        if !on && hv > 0.001 {
            // Füllung fließt von links ein
            self.c.rrect(Rect::new(r.x, r.y, (r.w * (0.35 + 0.65 * hv)).max(r.h), r.h), r.h / 2.0, fade(ink, 0.12 * hv));
        }
        let size = t.typography.size_body as f32;
        self.c.center(label, size, Weight::SemiBold, r.cx(), r.cy(), fg);
    }

    /// Text, dessen geänderte Zeichen wie an einem Zahlenschloss weiterrollen (rechtsbündig verglichen)
    #[allow(clippy::too_many_arguments)]
    pub fn rolling(&mut self, key: &'static str, s: &str, size: f32, wt: Weight, x: f32, cy: f32, c: Color, up: bool) -> f32 {
        let (old, new, p) = self.fx.roll(key, s, tokens().motion.slow);
        let digit = self.c.width("0", size, wt);
        let w = |cv: &Canvas, ch: char| if ch.is_ascii_digit() { digit } else { cv.width(&ch.to_string(), size, wt) };
        let (o, n): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
        let total: f32 = n.iter().map(|ch| w(self.c, *ch)).sum();
        let mut px = x;
        for (i, ch) in n.iter().enumerate() {
            let cw = w(self.c, *ch);
            let before = (i + o.len()).checked_sub(n.len()).and_then(|j| o.get(j)).copied();
            let put = |cv: &mut Canvas, ch: char, dy: f32, a: f32| {
                let own = cv.width(&ch.to_string(), size, wt);
                cv.text(&ch.to_string(), size, wt, px + (cw - own) / 2.0, cy + dy, fade(c, a));
            };
            if p >= 1.0 || before == Some(*ch) {
                put(self.c, *ch, 0.0, 1.0);
            } else {
                let d = if up { -1.0 } else { 1.0 } * size * 0.85;
                if let Some(b) = before {
                    put(self.c, b, d * p, (1.0 - p * 1.6).max(0.0));
                }
                put(self.c, *ch, -d * (1.0 - p), ((p - 0.25) / 0.75).max(0.0));
            }
            px += cw;
        }
        total
    }

    /// Regler: Spur, Füllung und Knopf, der beim Überfahren wächst. `h` wird mit dem Rechteck der
    /// Spur gemeldet, der Wert ergibt sich aus der x-Position.
    pub fn slider(&mut self, r: Rect, value: f32, h: H, color: Color) {
        let t = tokens();
        self.zone(Rect::new(r.x, r.cy() - 11.0, r.w, 22.0), h);
        let (hv, pr) = (self.fx.hovered(h), self.fx.press(h));
        let a = hv.max(pr);
        let th = r.h * (1.0 + 0.5 * a);
        let v = value.clamp(0.0, 1.0) * r.w;
        self.c.rrect(Rect::new(r.x, r.cy() - th / 2.0, r.w, th), th / 2.0, fade(t.color("text-primary"), 0.16));
        self.c.rrect(Rect::new(r.x, r.cy() - th / 2.0, v.max(th), th), th / 2.0, color);
        if a > 0.01 {
            self.c.circle(
                (r.x + v).clamp(r.x + th / 2.0, r.x + r.w - th / 2.0),
                r.cy(),
                (4.0 + 3.0 * a) * a.sqrt(),
                t.color("text-primary"),
            );
        }
    }
}

/// Weiche Stufe 0…1 zwischen `a` und `b`
pub fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn ease_out(p: f32) -> f32 {
    ease(tokens().motion.ease_out, p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_overshoots_a_little_and_settles() {
        let mut s = Spring::at(0.0);
        s.to = 100.0;
        let mut peak = 0f32;
        for _ in 0..120 {
            s.step(1.0 / 60.0, 300.0, 22.0);
            peak = peak.max(s.x);
        }
        s.settle(0.05);
        assert!((102.0..125.0).contains(&peak), "{peak}");
        assert_eq!(s.x, 100.0);
        // Aussetzer (Standby) darf nicht explodieren
        s.to = 0.0;
        s.step(1000.0, 300.0, 22.0);
        assert!(s.x.abs() < 130.0);
    }

    #[test]
    fn later_zones_win() {
        let hits = [(Rect::new(0.0, 0.0, 100.0, 100.0), 1), (Rect::new(10.0, 10.0, 10.0, 10.0), 2)];
        assert_eq!(hit_at(&hits, 15.0, 15.0).map(|h| h.1), Some(2));
        assert_eq!(hit_at(&hits, 50.0, 50.0).map(|h| h.1), Some(1));
        assert_eq!(hit_at(&hits, 100.0, 50.0), None);
    }

    #[test]
    fn roll_restarts_from_the_shown_text() {
        let mut fx: Fx<u8> = Fx::default();
        assert_eq!(fx.roll("t", "5:00", 200).2, 1.0, "erstes Bild ohne Bewegung");
        let (o, n, p) = fx.roll("t", "4:59", 200);
        assert_eq!((o.as_str(), n.as_str()), ("5:00", "4:59"));
        assert!(p < 0.5 && fx.moving);
    }
}
