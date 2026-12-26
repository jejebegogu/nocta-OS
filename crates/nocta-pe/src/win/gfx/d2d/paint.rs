//! Malen für Direct2D: Umrisse in Deckung wandeln, Pinsel auswerten, mit dem Ziel verrechnen.
//!
//! Alle Farben sind mit ihrer Deckkraft vorverrechnet (premultiplied), ein Byte je Kanal, so wie sie in
//! den Bildern stehen. Quellen: Microsoft-Dokumentation „Supported Pixel Formats and Alpha Modes“,
//! „D2D1_EXTEND_MODE“, „D2D1_GAMMA“, „D2D1_COMPOSITE_MODE“ und „D2D1_PRIMITIVE_BLEND“ (Formeln).

use super::super::surface::{is_bgr, Surface};
use super::path::{Matrix, Path, Point};
use std::sync::Arc;

/// Rechteck in Bildpunkten: links, oben, rechts, unten
pub type Rect = [i32; 4];
pub fn cut(a: Rect, b: Rect) -> Rect {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
}
pub fn is_empty(r: Rect) -> bool {
    r[0] >= r[2] || r[1] >= r[3]
}
/// Kleinstes Rechteck aus ganzen Bildpunkten um `r`
pub fn outer(r: [f32; 4]) -> Rect {
    [r[0].floor() as i32, r[1].floor() as i32, r[2].ceil() as i32, r[3].ceil() as i32]
}

// ---- Deckung -------------------------------------------------------------------------------------------

/// Deckung einer Form innerhalb von `rect`, 255 heißt ganz bedeckt
pub struct Mask {
    pub rect: Rect,
    /// Zeilenweise; `None`: überall ganz bedeckt
    cover: Option<Vec<u8>>,
}
/// Unterzeilen je Bildpunkt; waagerecht wird die Fläche genau gerechnet.
const SUB: i32 = 16;
/// Erlaubte Abweichung zerlegter Kurven in Bildpunkten
const FLAT: f32 = 0.02;

impl Mask {
    pub fn full(rect: Rect) -> Mask {
        Mask { rect, cover: None }
    }
    /// Umriss in Bildpunkten füllen. `smooth`: mit Kantenglättung, sonst entscheidet die Mitte des Punkts.
    pub fn fill(path: &Path, clip: Rect, smooth: bool) -> Mask {
        if let Some(r) = upright(path) {
            return Mask::rect(r, clip, smooth);
        }
        let b = path.bounds(FLAT);
        let rect = if b[0] <= b[2] { cut(outer(b), clip) } else { [0; 4] };
        if is_empty(rect) {
            return Mask::full([0; 4]);
        }
        let (w, h) = ((rect[2] - rect[0]) as usize, (rect[3] - rect[1]) as usize);
        let (rows, top) = (if smooth { SUB } else { 1 }, rect[1]);
        // Schnittpunkte der Kanten mit der Mitte jeder Unterzeile
        let mut cuts: Vec<(u32, f32, i32)> = Vec::new();
        for (a, b) in path.edges(FLAT) {
            let (a, b, turn) = if a.1 <= b.1 { (a, b, 1) } else { (b, a, -1) };
            let line = |y: f32| ((y - top as f32) * rows as f32 - 0.5).ceil().clamp(0.0, (h as i32 * rows) as f32) as u32;
            let slope = (b.0 - a.0) / (b.1 - a.1);
            for i in line(a.1)..line(b.1) {
                let y = top as f32 + (i as f32 + 0.5) / rows as f32;
                cuts.push((i, a.0 + (y - a.1) * slope - rect[0] as f32, turn));
            }
        }
        cuts.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let mut cover = vec![0u8; w * h];
        // Zuwachs der Deckung von Punkt zu Punkt; die laufende Summe ergibt die Deckung.
        let mut delta = vec![0f32; w + 2];
        let step = |delta: &mut [f32], x: f32, sign: f32| {
            let x = if smooth { x.clamp(0.0, w as f32) } else { (x - 0.5).ceil().clamp(0.0, w as f32) };
            let (i, f) = (x as usize, x.fract());
            delta[i] += sign * (1.0 - f);
            delta[i + 1] += sign * f;
        };
        let mut at = 0;
        for y in 0..h {
            let end = (y as u32 + 1) * rows as u32;
            let first = at;
            while at < cuts.len() && cuts[at].0 < end {
                let line = cuts[at].0;
                let mut turns = 0;
                while at < cuts.len() && cuts[at].0 == line {
                    let was = turns;
                    turns += cuts[at].2;
                    let inside = |t: i32| if path.winding { t != 0 } else { t & 1 != 0 };
                    match (inside(was), inside(turns)) {
                        (false, true) => step(&mut delta, cuts[at].1, 1.0),
                        (true, false) => step(&mut delta, cuts[at].1, -1.0),
                        _ => {}
                    }
                    at += 1;
                }
            }
            if at > first {
                let mut sum = 0.0;
                for (c, d) in cover[y * w..(y + 1) * w].iter_mut().zip(&delta) {
                    sum += d;
                    *c = (sum * 255.0 / rows as f32).round() as u8;
                }
                delta.fill(0.0);
            }
        }
        Mask { rect, cover: Some(cover) }
    }
    /// Rechteck ohne Umweg über Kanten
    pub fn rect(r: [f32; 4], clip: Rect, smooth: bool) -> Mask {
        let r = if smooth { r } else { r.map(|v| (v - 0.5).ceil()) };
        let rect = cut(outer(r), clip);
        if is_empty(rect) {
            return Mask::full([0; 4]);
        }
        let mut m = Mask::full(rect);
        m.trim(r);
        m
    }
    /// Auf ein Rechteck mit beliebigen Kanten beschneiden
    pub fn trim(&mut self, r: [f32; 4]) {
        let new = cut(self.rect, outer(r));
        if is_empty(new) {
            *self = Mask::full([0; 4]);
            return;
        }
        let share = |from: i32, to: i32, a: f32, b: f32| -> Vec<u32> {
            (from..to).map(|i| (((i + 1) as f32).min(b) - (i as f32).max(a)).clamp(0.0, 1.0)).map(|v| (v * 255.0).round() as u32).collect()
        };
        let (cols, rows) = (share(new[0], new[2], r[0], r[2]), share(new[1], new[3], r[1], r[3]));
        let whole = cols.iter().chain(&rows).all(|v| *v == 255);
        if whole && (self.cover.is_none() || new == self.rect) {
            self.rect = new;
            return;
        }
        let mut cover = Vec::with_capacity(cols.len() * rows.len());
        for (y, v) in (new[1]..).zip(&rows) {
            let old = self.row(y);
            for (i, u) in cols.iter().enumerate() {
                let c = old.map_or(255, |o| o[(new[0] - self.rect[0]) as usize + i] as u32);
                cover.push(div255(div255(c * u) * v) as u8);
            }
        }
        *self = Mask { rect: new, cover: Some(cover) };
    }
    /// Deckung einer Zeile; `None`: ganz bedeckt
    pub fn row(&self, y: i32) -> Option<&[u8]> {
        let w = (self.rect[2] - self.rect[0]) as usize;
        let i = (y - self.rect[1]) as usize * w;
        self.cover.as_ref().map(|c| &c[i..i + w])
    }
}
/// Ist die Form genau ein Rechteck mit waagerechten und senkrechten Kanten?
fn upright(p: &Path) -> Option<[f32; 4]> {
    use super::path::Segment::Line;
    let [f] = &p.figures[..] else { return None };
    let (a, s) = (f.start, &f.segments[..]);
    let (Line(b), Line(c), Line(d)) = (*s.first()?, *s.get(1)?, *s.get(2)?) else { return None };
    if s.len() > 4 || (s.len() == 4 && s[3] != Line(a)) || !f.filled {
        return None;
    }
    let one = a.1 == b.1 && b.0 == c.0 && c.1 == d.1 && d.0 == a.0;
    let two = a.0 == b.0 && b.1 == c.1 && c.0 == d.0 && d.1 == a.1;
    (one || two).then(|| [a.0.min(c.0), a.1.min(c.1), a.0.max(c.0), a.1.max(c.1)])
}

// ---- Pinsel --------------------------------------------------------------------------------------------

/// Farbverlauf als Tabelle vorverrechneter Farben (Rot, Grün, Blau, Deckkraft) über 0..=1
pub struct Ramp(Vec<[f32; 4]>);
const RAMP: usize = 1024;
impl Ramp {
    /// `stops`: Stelle und Farbe. `linear`: im linearen Licht mischen (D2D1_GAMMA_1_0).
    pub fn new(stops: &[(f32, [f32; 4])], linear: bool, premultiplied: bool) -> Ramp {
        let mut stops = stops.to_vec();
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        let bend = |c: f32, f: fn(f32) -> f32| if linear { f(c) } else { c };
        let prepare = |c: [f32; 4]| {
            let a = if premultiplied { c[3] } else { 1.0 };
            [bend(c[0], to_light) * a, bend(c[1], to_light) * a, bend(c[2], to_light) * a, c[3]]
        };
        let mut next = 0;
        let table = (0..=RAMP).map(|i| {
            let t = i as f32 / RAMP as f32;
            while next < stops.len() && stops[next].0 <= t {
                next += 1;
            }
            let c = match (next.checked_sub(1).map(|i| stops[i]), stops.get(next)) {
                (Some(a), Some(b)) => {
                    let f = (t - a.0) / (b.0 - a.0);
                    let (x, y) = (prepare(a.1), prepare(b.1));
                    std::array::from_fn(|i| x[i] + (y[i] - x[i]) * f)
                }
                (Some(a), None) => prepare(a.1),
                (None, Some(b)) => prepare(b.1),
                (None, None) => [0.0; 4],
            };
            let straight = if premultiplied && c[3] > 0.0 { 1.0 / c[3] } else { 1.0 };
            let out = |v: f32| bend(v * straight, from_light).clamp(0.0, 1.0) * c[3];
            [out(c[0]), out(c[1]), out(c[2]), c[3]]
        });
        Ramp(table.collect())
    }
}
/// sRGB-Kennlinie (IEC 61966-2-1)
fn to_light(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}
fn from_light(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Ein Bild als Quelle
#[derive(Clone)]
pub struct Picture {
    pub surface: Arc<Surface>,
    /// Deckkraft der Punkte nicht beachten
    pub opaque: bool,
    /// Benutzter Ausschnitt in Bildpunkten
    pub area: [f32; 4],
    /// D2D1_EXTEND_MODE: CLAMP 0, WRAP 1, MIRROR 2
    pub extend: [u32; 2],
    /// D2D1_INTERPOLATION_MODE: NEAREST_NEIGHBOR 0, LINEAR 1, die feineren ab 2
    pub quality: u32,
}
#[derive(Clone)]
pub enum Ink {
    /// Rot, Grün, Blau, Deckkraft, nicht vorverrechnet
    Solid([f32; 4]),
    Linear {
        ramp: Arc<Ramp>,
        extend: u32,
        from: Point,
        to: Point,
    },
    Radial {
        ramp: Arc<Ramp>,
        extend: u32,
        center: Point,
        offset: Point,
        radius: Point,
    },
    Picture(Picture),
}
/// Farbquelle samt ihrer Lage: `inverse` führt von Bildpunkten des Ziels zu Koordinaten des Pinsels.
#[derive(Clone)]
pub struct Paint {
    pub ink: Ink,
    pub inverse: Matrix,
    pub opacity: f32,
}

fn pack(c: [f32; 4], bgr: bool) -> u32 {
    let [r, g, b, a] = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u32);
    let (hi, lo) = if bgr { (r, b) } else { (b, r) };
    a << 24 | hi << 16 | g << 8 | lo
}
/// Vorverrechnete Farbe in der Reihenfolge des Ziels
pub fn solid([r, g, b, a]: [f32; 4], bgr: bool) -> u32 {
    let a = a.clamp(0.0, 1.0);
    let part = |v: f32| v.clamp(0.0, 1.0) * a;
    pack([part(r), part(g), part(b), a], bgr)
}
fn swap(p: u32) -> u32 {
    p & 0xFF00_FF00 | (p >> 16) & 0xFF | (p & 0xFF) << 16
}
fn div255(v: u32) -> u32 {
    (v + 128 + ((v + 128) >> 8)) >> 8
}
/// Alle vier Kanäle mit c/255 malnehmen
pub fn scale(p: u32, c: u32) -> u32 {
    if c == 255 {
        return p;
    }
    let pair = |v: u32| {
        let v = v * c + 0x0080_0080;
        ((v + ((v >> 8) & 0x00FF_00FF)) >> 8) & 0x00FF_00FF
    };
    pair(p & 0x00FF_00FF) | pair((p >> 8) & 0x00FF_00FF) << 8
}
fn extend(t: f32, mode: u32) -> f32 {
    match mode {
        1 => t - t.floor(),
        2 => 1.0 - ((t.rem_euclid(2.0)) - 1.0).abs(),
        _ => t.clamp(0.0, 1.0),
    }
}
impl Picture {
    fn get(&self, x: i32, y: i32) -> u32 {
        let [l, t, r, b] = [self.area[0].floor(), self.area[1].floor(), self.area[2].ceil(), self.area[3].ceil()].map(|v| v as i32);
        let place = |v: i32, from: i32, to: i32, mode: u32| {
            let n = to - from;
            from + match mode {
                1 => (v - from).rem_euclid(n),
                2 => {
                    let k = (v - from).rem_euclid(2 * n);
                    k.min(2 * n - 1 - k)
                }
                _ => (v - from).clamp(0, n - 1),
            }
        };
        let s = &*self.surface;
        let (x, y) = (place(x, l, r, self.extend[0]), place(y, t, b, self.extend[1]));
        let (x, y) = (x.clamp(0, s.w as i32 - 1) as usize, y.clamp(0, s.h as i32 - 1) as usize);
        if s.pixel() == 1 {
            return (s.bytes()[y * s.pitch + x] as u32) << 24;
        }
        s.words()[y * s.pitch / 4 + x] | if self.opaque { 0xFF00_0000 } else { 0 }
    }
    fn sample(&self, p: Point) -> u32 {
        if self.quality == 0 {
            return self.get(p.0.floor() as i32, p.1.floor() as i32);
        }
        let (x, y) = (p.0 - 0.5, p.1 - 0.5);
        let (u, v) = (((x - x.floor()) * 256.0) as u32, ((y - y.floor()) * 256.0) as u32);
        let (x, y) = (x.floor() as i32, y.floor() as i32);
        let mix = |a: u32, b: u32, f: u32| {
            if f == 0 || a == b {
                return a;
            }
            let pair = |a: u32, b: u32| ((a * (256 - f) + b * f + 0x0080_0080) >> 8) & 0x00FF_00FF;
            pair(a & 0x00FF_00FF, b & 0x00FF_00FF) | pair((a >> 8) & 0x00FF_00FF, (b >> 8) & 0x00FF_00FF) << 8
        };
        let line = |y: i32| if u == 0 { self.get(x, y) } else { mix(self.get(x, y), self.get(x + 1, y), u) };
        if v == 0 {
            line(y)
        } else {
            mix(line(y), line(y + 1), v)
        }
    }
}
impl Paint {
    /// Durchgehend dieselbe Farbe?
    fn flat(&self, bgr: bool) -> Option<u32> {
        match self.ink {
            Ink::Solid([r, g, b, a]) => Some(solid([r, g, b, a * self.opacity], bgr)),
            _ => None,
        }
    }
    /// Farben der Bildpunkte ab (x, y) nach rechts
    fn row(&self, x: i32, y: i32, out: &mut [u32], bgr: bool) {
        let m = &self.inverse.0;
        let start = self.inverse.map((x as f32 + 0.5, y as f32 + 0.5));
        let at = |i: usize| (start.0 + m[0] * i as f32, start.1 + m[1] * i as f32);
        let opacity = (self.opacity.clamp(0.0, 1.0) * 255.0).round() as u32;
        let ramp = |r: &Ramp, t: f32, mode: u32| {
            if t.is_nan() {
                return 0;
            }
            scale(pack(r.0[(extend(t, mode) * RAMP as f32).round() as usize], bgr), opacity)
        };
        match &self.ink {
            Ink::Solid(_) => out.fill(self.flat(bgr).unwrap_or(0)),
            Ink::Linear { ramp: r, extend, from, to } => {
                let d = (to.0 - from.0, to.1 - from.1);
                let n = d.0 * d.0 + d.1 * d.1;
                for (i, o) in out.iter_mut().enumerate() {
                    let p = at(i);
                    // Ohne Länge gilt überall die letzte Farbe.
                    let t = if n > 0.0 { ((p.0 - from.0) * d.0 + (p.1 - from.1) * d.1) / n } else { 1.0 };
                    *o = ramp(r, t, *extend);
                }
            }
            Ink::Radial { ramp: r, extend, center, offset, radius } => {
                // Im Maßstab des Einheitskreises: t mit |f + (p - f)/t| = 1, f ist der Ausgangspunkt.
                let f = (offset.0 / radius.0, offset.1 / radius.1);
                let c = 1.0 - (f.0 * f.0 + f.1 * f.1).min(0.9999);
                for (i, o) in out.iter_mut().enumerate() {
                    let p = at(i);
                    let d = ((p.0 - center.0) / radius.0 - f.0, (p.1 - center.1) / radius.1 - f.1);
                    let (a, b) = (d.0 * d.0 + d.1 * d.1, d.0 * f.0 + d.1 * f.1);
                    *o = ramp(r, (b + (b * b + a * c).sqrt()) / c, *extend);
                }
            }
            Ink::Picture(p) => {
                // Punkt auf Punkt: ohne Zwischenrechnen kopieren
                let (l, t) = (start.0.floor(), start.1.floor());
                let exact = m[..4] == [1.0, 0.0, 0.0, 1.0] && start == (l + 0.5, t + 0.5) && p.surface.pixel() == 4;
                let end = l + out.len() as f32;
                if exact
                    && l >= p.area[0].max(0.0)
                    && t >= p.area[1].max(0.0)
                    && end <= p.area[2].min(p.surface.w as f32)
                    && t < p.area[3].min(p.surface.h as f32)
                {
                    out.copy_from_slice(&p.surface.words()[t as usize * p.surface.pitch / 4 + l as usize..][..out.len()]);
                    let turn = is_bgr(p.surface.format) != bgr;
                    if turn || p.opaque || opacity != 255 {
                        for o in out {
                            let c = *o | if p.opaque { 0xFF00_0000 } else { 0 };
                            *o = scale(if turn { swap(c) } else { c }, opacity);
                        }
                    }
                    return;
                }
                let turn = is_bgr(p.surface.format) != bgr && p.surface.pixel() == 4;
                let shrink = self.inverse.stretch();
                // Feinere Verfahren mitteln beim Verkleinern über alle Punkte, die zusammenfallen.
                let n = if p.quality >= 2 && shrink > 1.01 { shrink.ceil().min(8.0) as u32 } else { 1 };
                for (i, o) in out.iter_mut().enumerate() {
                    let q = at(i);
                    let c = if n == 1 {
                        p.sample(q)
                    } else {
                        let mut sum = [0u32; 4];
                        for k in 0..n * n {
                            let part = |k: u32| (k as f32 + 0.5) / n as f32 - 0.5;
                            let (u, v) = (part(k % n), part(k / n));
                            let s = p.sample((q.0 + u * m[0] + v * m[2], q.1 + u * m[1] + v * m[3]));
                            for (t, b) in sum.iter_mut().zip(s.to_le_bytes()) {
                                *t += b as u32;
                            }
                        }
                        u32::from_le_bytes(sum.map(|v| ((v + n * n / 2) / (n * n)) as u8))
                    };
                    *o = scale(if turn { swap(c) } else { c }, opacity);
                }
            }
        }
    }
}

// ---- Verrechnen ----------------------------------------------------------------------------------------

/// Wie Quelle und Ziel zusammenkommen
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Blend {
    Over,
    Copy,
    Min,
    Add,
    Max,
    /// Anteile (Fa, Fb) nach Porter und Duff, siehe [`Share`]
    Factors(Share, Share),
    /// Farbe dort umkehren, wo die Quelle deckt: (1 - D) · S + (1 - SA) · D; die Deckkraft des Ziels bleibt
    MaskInvert,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Share {
    None,
    All,
    /// Deckkraft der anderen Seite
    Other,
    /// Was die andere Seite frei lässt
    Rest,
}
impl Blend {
    pub fn primitive(v: u32) -> Option<Blend> {
        [Blend::Over, Blend::Copy, Blend::Min, Blend::Add, Blend::Max].get(v as usize).copied()
    }
    pub fn composite(v: u32) -> Option<Blend> {
        use Share::*;
        Some(match v {
            0 => Blend::Over,
            1 => Blend::Factors(Rest, All),
            2 => Blend::Factors(Other, None),
            3 => Blend::Factors(None, Other),
            4 => Blend::Factors(Rest, None),
            5 => Blend::Factors(None, Rest),
            6 => Blend::Factors(Other, Rest),
            7 => Blend::Factors(Rest, Other),
            8 => Blend::Factors(Rest, Rest),
            9 => Blend::Add,
            10 | 11 => Blend::Copy,
            12 => Blend::MaskInvert,
            _ => return Option::None,
        })
    }
    fn mix(self, s: u32, d: u32, cover: u32) -> u32 {
        let each = |f: &dyn Fn(u32, u32) -> u32| {
            let (s, d) = (s.to_le_bytes(), d.to_le_bytes());
            u32::from_le_bytes(std::array::from_fn(|i| f(s[i] as u32, d[i] as u32).min(255) as u8))
        };
        let full = match self {
            Blend::Over => {
                let s = scale(s, cover);
                // Summe kann durch Rundung nie über 255 steigen: s ≤ Deckkraft, Rest ≤ 255 - Deckkraft
                return match s >> 24 {
                    255 => s,
                    a => s.wrapping_add(scale(d, 255 - a)),
                };
            }
            Blend::Copy => s,
            Blend::Min => each(&|s, d| s.min(d)),
            Blend::Max => each(&|s, d| s.max(d)),
            Blend::Add => each(&|s, d| s + d),
            Blend::MaskInvert => {
                let rest = 255 - (s >> 24);
                let color = each(&|s, d| ((255 - d) * s + rest * d + 127) / 255);
                color & 0x00FF_FFFF | d & 0xFF00_0000
            }
            Blend::Factors(a, b) => {
                let share = |f: Share, other: u32| match f {
                    Share::None => 0,
                    Share::All => 255,
                    Share::Other => other >> 24,
                    Share::Rest => 255 - (other >> 24),
                };
                let (a, b) = (share(a, d), share(b, s));
                each(&|s, d| div255(s * a) + div255(d * b))
            }
        };
        if cover == 255 {
            full
        } else {
            scale(full, cover).wrapping_add(scale(d, 255 - cover))
        }
    }
}

/// Bild, auf das gemalt wird; sein linker oberer Punkt liegt bei `origin`.
#[derive(Clone)]
pub struct Canvas {
    pub surface: Arc<Surface>,
    pub origin: (i32, i32),
}
impl Canvas {
    pub fn rect(&self) -> Rect {
        let (x, y) = self.origin;
        [x, y, x + self.surface.w as i32, y + self.surface.h as i32]
    }
    pub fn draw(&self, mask: &Mask, paint: &Paint, blend: Blend) {
        self.draw_faded(mask, paint, blend, None);
    }
    /// `fade`: Deckkraft eines zweiten Pinsels wirkt zusätzlich als Maske.
    pub fn draw_faded(&self, mask: &Mask, paint: &Paint, blend: Blend, fade: Option<&Paint>) {
        let r = cut(mask.rect, self.rect());
        if is_empty(r) {
            return;
        }
        let s = &*self.surface;
        let (w, bgr, thin) = ((r[2] - r[0]) as usize, is_bgr(s.format), s.pixel() == 1);
        let flat = paint.flat(bgr);
        let mut line = vec![flat.unwrap_or(0); w];
        let mut second = vec![0u32; if fade.is_some() { w } else { 0 }];
        for y in r[1]..r[3] {
            let cover = mask.row(y).map(|c| &c[(r[0] - mask.rect[0]) as usize..][..w]);
            if cover.is_some_and(|c| c.iter().all(|v| *v == 0)) {
                continue;
            }
            if flat.is_none() {
                paint.row(r[0], y, &mut line, bgr);
            }
            if let Some(f) = fade {
                f.row(r[0], y, &mut second, bgr);
            }
            let cover = |i: usize| {
                let c = cover.map_or(255, |c| c[i] as u32);
                match second.get(i) {
                    Some(f) => div255(c * (f >> 24)),
                    None => c,
                }
            };
            let at = (y - self.origin.1) as usize * s.pitch;
            let x = (r[0] - self.origin.0) as usize;
            if thin {
                for (i, d) in s.bytes()[at + x..][..w].iter_mut().enumerate() {
                    *d = (blend.mix(line[i], (*d as u32) << 24, cover(i)) >> 24) as u8;
                }
                continue;
            }
            for (i, d) in s.words()[at / 4 + x..][..w].iter_mut().enumerate() {
                let c = cover(i);
                if c != 0 {
                    *d = blend.mix(line[i], *d, c);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::surface::{A8_UNORM, B8G8R8A8_UNORM, R8G8B8A8_UNORM};
    use super::super::path::Figure;
    use super::*;
    fn canvas(w: u32, h: u32, format: u32) -> Canvas {
        Canvas { surface: Arc::new(Surface::new(w, h, format).unwrap()), origin: (0, 0) }
    }
    fn plain(c: [f32; 4]) -> Paint {
        Paint { ink: Ink::Solid(c), inverse: Matrix::IDENTITY, opacity: 1.0 }
    }
    const ALL: Rect = [0, 0, 100, 100];
    #[test]
    fn coverage_is_area() {
        let m = Mask::fill(&Path::rect([1.5, 1.0, 3.25, 2.0]), ALL, true);
        assert_eq!((m.rect, m.row(1).unwrap()), ([1, 1, 4, 2], &[128u8, 255, 64][..]));
        // Halbes Quadrat: Punkte auf der Schräge halb bedeckt
        let t = Path { figures: vec![Figure::polygon(&[(0.0, 0.0), (4.0, 4.0), (0.0, 4.0)])], winding: false, lines: None };
        let m = Mask::fill(&t, ALL, true);
        assert_eq!(m.row(2).unwrap(), &[255, 255, 128, 0]);
        // Ohne Glättung entscheidet die Punktmitte
        let m = Mask::fill(&Path::rect([1.4, 0.0, 3.6, 1.0]), ALL, false);
        assert_eq!((m.rect, m.row(0)), ([1, 0, 4, 1], None));
        let total: u32 = {
            let m = Mask::fill(&Path::ellipse((20.0, 20.0), 10.0, 10.0), ALL, true);
            (m.rect[1]..m.rect[3]).flat_map(|y| m.row(y).unwrap().to_vec()).map(u32::from).sum()
        };
        assert!((total as f32 / 255.0 - 314.16).abs() < 1.0);
    }
    #[test]
    fn fill_rules_and_trim() {
        let mut p = Path::rect([0.0, 0.0, 6.0, 6.0]);
        p.figures.extend(Path::rect([2.0, 2.0, 4.0, 4.0]).figures);
        assert_eq!(Mask::fill(&p, ALL, true).row(3).unwrap(), &[255, 255, 0, 0, 255, 255]);
        p.winding = true;
        assert_eq!(Mask::fill(&p, ALL, true).row(3).unwrap(), &[255; 6]);
        let mut m = Mask::fill(&p, ALL, true);
        m.trim([1.0, 3.5, 3.0, 20.0]);
        assert_eq!((m.rect, m.row(3).unwrap(), m.row(5).unwrap()), ([1, 3, 3, 6], &[128u8, 128][..], &[255u8, 255][..]));
    }
    #[test]
    fn colours_and_blending() {
        for (format, red) in [(B8G8R8A8_UNORM, 0xFFFF_0000), (R8G8B8A8_UNORM, 0xFF00_00FF)] {
            let c = canvas(2, 1, format);
            c.draw(&Mask::full([0, 0, 2, 1]), &plain([1.0, 0.0, 0.0, 1.0]), Blend::Over);
            assert_eq!(c.surface.words()[0], red);
        }
        let c = canvas(1, 1, B8G8R8A8_UNORM);
        let all = Mask::full([0, 0, 1, 1]);
        c.draw(&all, &plain([1.0; 4]), Blend::Copy);
        c.draw(&all, &plain([0.0, 0.0, 0.0, 0.5]), Blend::Over);
        assert_eq!(c.surface.words()[0], 0xFF7F_7F7F);
        c.draw(&all, &plain([0.0, 0.0, 0.0, 1.0]), Blend::composite(5).unwrap()); // Ziel ausstanzen
        assert_eq!(c.surface.words()[0], 0);
        let c = canvas(3, 1, A8_UNORM);
        c.draw(&Mask::fill(&Path::rect([0.5, 0.0, 2.0, 1.0]), ALL, true), &plain([1.0; 4]), Blend::Over);
        assert_eq!(&c.surface.bytes()[..3], &[128, 255, 0]);
    }
    #[test]
    fn gradients_and_pictures() {
        let ramp = Arc::new(Ramp::new(&[(0.0, [0.0, 0.0, 0.0, 1.0]), (1.0, [1.0, 1.0, 1.0, 1.0])], false, false));
        let mut p = plain([0.0; 4]);
        p.ink = Ink::Linear { ramp: ramp.clone(), extend: 0, from: (0.0, 0.0), to: (4.0, 0.0) };
        let mut out = [0; 5];
        p.row(0, 0, &mut out, true);
        assert_eq!(out.map(|v| v & 0xFF), [32, 96, 159, 223, 255]);
        p.ink = Ink::Radial { ramp, extend: 0, center: (2.5, 0.5), offset: (0.0, 0.0), radius: (2.0, 2.0) };
        p.row(0, 0, &mut out, true);
        assert_eq!(out.map(|v| v & 0xFF), [255, 128, 0, 128, 255]);

        let s = Arc::new(Surface::new(2, 1, R8G8B8A8_UNORM).unwrap());
        s.words().copy_from_slice(&[0xFF00_00FF, 0xFFFF_0000]); // rot, blau
        let picture = Picture { surface: s, opaque: false, area: [0.0, 0.0, 2.0, 1.0], extend: [2, 0], quality: 0 };
        p.ink = Ink::Picture(picture.clone());
        p.row(0, 0, &mut out, true);
        assert_eq!(out, [0xFFFF_0000, 0xFF00_00FF, 0xFF00_00FF, 0xFFFF_0000, 0xFFFF_0000]);
        // Zwischen zwei Punkten linear gemischt
        p.ink = Ink::Picture(Picture { quality: 1, ..picture });
        p.inverse = Matrix::shift(0.5, 0.0);
        p.row(0, 0, &mut out[..1], true);
        assert_eq!(out[0], 0xFF80_0080);
    }
}
