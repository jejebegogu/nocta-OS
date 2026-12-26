//! Rechenwerk der Bildeffekte: Bildstücke mit Fließkomma-Farben und was man mit ihnen anstellt.
//!
//! Alles rechnet in Bildpunkten des Ziels. Bilder dürfen unbegrenzt sein (Farbfläche, Kachel); gerechnet
//! wird immer nur das verlangte Stück. Quellen: Microsoft-Dokumentation „Built-in Effects“ (3D
//! transform, Gaussian blur, Border, Tile, Color matrix, Composite: Formeln, Grenzen und Ränder).

use super::super::surface::{self, Surface};
use super::paint::{cut, is_empty, outer, Rect};
use super::path::Point;

/// Rot, Grün, Blau, Deckkraft; die Farbe ist mit der Deckkraft vorverrechnet.
pub type Px = [f32; 4];
/// Ab hier gilt ein Bild als unbegrenzt.
const WIDE: i32 = 1 << 24;
pub const EVERYWHERE: Rect = [-WIDE, -WIDE, WIDE, WIDE];
pub const NOWHERE: Rect = [0; 4];
/// Obergrenze für ein Stück, gut 4000 × 4000 Punkte
const LARGEST: usize = 1 << 24;

pub fn grow(r: Rect, x: i32, y: i32) -> Rect {
    if is_empty(r) {
        return NOWHERE;
    }
    cut([r[0].saturating_sub(x), r[1].saturating_sub(y), r[2].saturating_add(x), r[3].saturating_add(y)], EVERYWHERE)
}
pub fn union(a: Rect, b: Rect) -> Rect {
    match (is_empty(a), is_empty(b)) {
        (true, _) => b,
        (_, true) => a,
        _ => [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])],
    }
}
/// Kleinste ganze Bildpunkte um ein Rechteck; ±FLT_MAX heißt unbegrenzt
pub fn pixels(r: [f32; 4]) -> Rect {
    // Rundungsreste der Umrechnung sollen keinen ganzen Punkt kosten.
    let near = |v: f32| if (v - v.round()).abs() < 1e-3 { v.round() } else { v };
    cut(outer(r.map(near)), EVERYWHERE)
}

/// Ein Stück Bild
pub struct Sheet {
    pub rect: Rect,
    px: Vec<Px>,
}
impl Sheet {
    /// Jeden Punkt ausrechnen; `None`, wenn das Stück zu groß ist
    pub fn each(rect: Rect, mut f: impl FnMut(i32, i32) -> Px) -> Option<Sheet> {
        if is_empty(rect) {
            return Some(Sheet { rect: NOWHERE, px: Vec::new() });
        }
        let n = (rect[2] as i64 - rect[0] as i64) as usize * (rect[3] as i64 - rect[1] as i64) as usize;
        if n > LARGEST {
            return None;
        }
        let mut px = Vec::with_capacity(n);
        for y in rect[1]..rect[3] {
            px.extend((rect[0]..rect[2]).map(|x| f(x, y)));
        }
        Some(Sheet { rect, px })
    }
    /// Außerhalb des Stücks ist alles durchsichtig.
    pub fn get(&self, x: i32, y: i32) -> Px {
        let r = self.rect;
        if x < r[0] || y < r[1] || x >= r[2] || y >= r[3] {
            return [0.0; 4];
        }
        self.px[(y - r[1]) as usize * (r[2] - r[0]) as usize + (x - r[0]) as usize]
    }
    fn sample(&self, p: Point, linear: bool) -> Px {
        if !linear {
            return self.get(p.0.floor() as i32, p.1.floor() as i32);
        }
        let (x, y) = (p.0 - 0.5, p.1 - 0.5);
        let (u, v) = (x - x.floor(), y - y.floor());
        let (x, y) = (x.floor() as i32, y.floor() as i32);
        let row = |y: i32| match u {
            0.0 => self.get(x, y),
            _ => blend(self.get(x, y), self.get(x + 1, y), u),
        };
        match v {
            0.0 => row(y),
            _ => blend(row(y), row(y + 1), v),
        }
    }
    /// Alle Punkte einzeln umfärben
    pub fn recolor(mut self, f: impl Fn(Px) -> Px) -> Sheet {
        self.px.iter_mut().for_each(|p| *p = f(*p));
        self
    }
    /// Als Bild mit einem Byte je Kanal
    pub fn surface(&self) -> Option<Surface> {
        let r = self.rect;
        let s = Surface::new((r[2] - r[0]) as u32, (r[3] - r[1]) as u32, surface::B8G8R8A8_UNORM)?;
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        for (to, [r, g, b, a]) in s.words().iter_mut().zip(&self.px) {
            *to = byte(*a) << 24 | byte(*r) << 16 | byte(*g) << 8 | byte(*b);
        }
        Some(s)
    }
}
fn blend(a: Px, b: Px, t: f32) -> Px {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

// ---- Abbilden --------------------------------------------------------------------------------------------

/// Abbildung eines Bildes, auch in Perspektive: Zeilenvektor (x, y, 1) mal Matrix
pub struct Warp {
    to: [[f64; 3]; 3],
    back: [[f64; 3]; 3],
    /// D2D1_INTERPOLATION_MODE: NEAREST_NEIGHBOR 0, LINEAR 1, die feineren ab 2
    pub quality: u32,
    /// D2D1_BORDER_MODE_HARD: Der Rand des Bildes bleibt scharf.
    pub hard: bool,
}
fn through(m: &[[f64; 3]; 3], x: f64, y: f64) -> Option<(f64, f64)> {
    let part = |c: usize| x * m[0][c] + y * m[1][c] + m[2][c];
    let w = part(2);
    // Dahinter liegt, was die Kamera im Rücken hat.
    (w > 1e-9).then(|| (part(0) / w, part(1) / w))
}
impl Warp {
    /// `scale`: Bildpunkte je Einheit des Programms; `None` bei einer Matrix, die alles zusammendrückt
    pub fn new(m: [[f32; 3]; 3], scale: [f32; 2], quality: u32, hard: bool) -> Option<Warp> {
        let k = [scale[0] as f64, scale[1] as f64, 1.0];
        let m: [[f64; 3]; 3] = std::array::from_fn(|i| std::array::from_fn(|j| m[i][j] as f64 * k[j] / k[i]));
        let minor = |a: usize, b: usize, c: usize, d: usize| m[a][c] * m[b][d] - m[a][d] * m[b][c];
        let det = m[0][0] * minor(1, 2, 1, 2) - m[0][1] * minor(1, 2, 0, 2) + m[0][2] * minor(1, 2, 0, 1);
        if det.abs() < 1e-12 || !det.is_finite() {
            return None;
        }
        let back = [
            [minor(1, 2, 1, 2), -minor(0, 2, 1, 2), minor(0, 1, 1, 2)],
            [-minor(1, 2, 0, 2), minor(0, 2, 0, 2), -minor(0, 1, 0, 2)],
            [minor(1, 2, 0, 1), -minor(0, 2, 0, 1), minor(0, 1, 0, 1)],
        ];
        Some(Warp { to: m, back: back.map(|r| r.map(|v| v / det)), quality, hard })
    }
    /// Verschiebung um ganze Punkte: Sie bekommt keinen weichen Rand.
    fn is_shift(&self) -> bool {
        let m = &self.to;
        m[0] == [1.0, 0.0, 0.0] && m[1] == [0.0, 1.0, 0.0] && m[2][0].fract() == 0.0 && m[2][1].fract() == 0.0
    }
    fn around(m: &[[f64; 3]; 3], r: Rect, by: f64) -> Rect {
        if is_empty(r) {
            return NOWHERE;
        }
        let (l, t, r, b) = (r[0] as f64 - by, r[1] as f64 - by, r[2] as f64 + by, r[3] as f64 + by);
        let mut out = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for (x, y) in [(l, t), (r, t), (l, b), (r, b)] {
            let Some((x, y)) = through(m, x, y) else { return EVERYWHERE };
            out = [out[0].min(x), out[1].min(y), out[2].max(x), out[3].max(y)];
        }
        pixels(out.map(|v| v as f32))
    }
    pub fn bounds(&self, source: Rect) -> Rect {
        let soft = self.quality > 0 && !self.hard && !self.is_shift();
        Warp::around(&self.to, source, if soft { 0.5 } else { 0.0 })
    }
    /// Was vom Bild gebraucht wird, um `want` zu malen
    pub fn need(&self, want: Rect) -> Rect {
        grow(Warp::around(&self.back, want, 1.0), 1, 1)
    }
    /// `source`: das gebrauchte Stück, `whole`: Grenzen des ganzen Bildes
    pub fn draw(&self, source: &Sheet, whole: Rect, want: Rect) -> Option<Sheet> {
        let edge = whole.map(|v| v as f32);
        let pick = |x: f64, y: f64| {
            let Some((x, y)) = through(&self.back, x, y) else { return [0.0; 4] };
            let mut p = (x as f32, y as f32);
            if self.hard {
                if p.0 < edge[0] || p.1 < edge[1] || p.0 >= edge[2] || p.1 >= edge[3] {
                    return [0.0; 4];
                }
                // Am Rand zählt der äußerste Punkt doppelt statt des Durchsichtigen daneben.
                p = (p.0.clamp(edge[0] + 0.5, edge[2] - 0.5), p.1.clamp(edge[1] + 0.5, edge[3] - 0.5));
            }
            source.sample(p, self.quality > 0)
        };
        Sheet::each(want, |x, y| {
            let (x, y) = (x as f64 + 0.5, y as f64 + 0.5);
            // Feinere Verfahren mitteln beim Verkleinern über alle Punkte, die zusammenfallen.
            let n = if self.quality >= 2 { self.shrink(x, y) } else { 1 };
            if n == 1 {
                return pick(x, y);
            }
            let mut sum = [0.0; 4];
            for i in 0..n * n {
                let part = |k: u32| (k as f64 + 0.5) / n as f64 - 0.5;
                let c = pick(x + part(i % n), y + part(i / n));
                sum = std::array::from_fn(|i| sum[i] + c[i]);
            }
            sum.map(|v| v / (n * n) as f32)
        })
    }
    /// Wie viele Punkte des Bildes je Richtung in den Punkt (x, y) fallen
    fn shrink(&self, x: f64, y: f64) -> u32 {
        let at = |x: f64, y: f64| through(&self.back, x, y);
        let (Some(o), Some(a), Some(b)) = (at(x, y), at(x + 1.0, y), at(x, y + 1.0)) else { return 1 };
        let far = |p: (f64, f64)| (p.0 - o.0).hypot(p.1 - o.1);
        let s = far(a).max(far(b));
        if s > 1.01 {
            s.ceil().min(8.0) as u32
        } else {
            1
        }
    }
}

// ---- Ränder ----------------------------------------------------------------------------------------------

/// D2D1_EXTEND_MODE: CLAMP 0, WRAP 1, MIRROR 2; `v` in den Bereich `from..to` holen
pub fn extend(v: i32, from: i32, to: i32, mode: u32) -> i32 {
    let n = to - from;
    from + match mode {
        1 => (v - from).rem_euclid(n),
        2 => {
            let k = (v - from).rem_euclid(2 * n);
            k.min(2 * n - 1 - k)
        }
        _ => (v - from).clamp(0, n - 1),
    }
}
/// Bild über seine Kanten hinaus fortsetzen; `source` ist das ganze Bild.
pub fn border(source: &Sheet, modes: [u32; 2], want: Rect) -> Option<Sheet> {
    let r = source.rect;
    if is_empty(r) {
        return Sheet::each(NOWHERE, |_, _| [0.0; 4]);
    }
    Sheet::each(want, |x, y| source.get(extend(x, r[0], r[2], modes[0]), extend(y, r[1], r[3], modes[1])))
}
/// Auf ein Rechteck zuschneiden, dessen Kanten zwischen den Punkten liegen dürfen
pub fn crop(source: Sheet, r: [f32; 4], hard: bool) -> Sheet {
    let share = |i: i32, a: f32, b: f32| ((i as f32 + 1.0).min(b) - (i as f32).max(a)).clamp(0.0, 1.0);
    let Sheet { rect, mut px } = source;
    let w = (rect[2] - rect[0]).max(1) as usize;
    for (i, p) in px.iter_mut().enumerate() {
        let c = share(rect[0] + (i % w) as i32, r[0], r[2]) * share(rect[1] + (i / w) as i32, r[1], r[3]);
        let c = if hard && c > 0.0 { 1.0 } else { c };
        *p = p.map(|v| v * c);
    }
    Sheet { rect, px }
}

// ---- Weichzeichnen ---------------------------------------------------------------------------------------

/// Reichweite in Bildpunkten: dreimal die Standardabweichung
pub fn reach(sigma: f32) -> i32 {
    (sigma.clamp(0.0, 250.0) * 3.0).ceil() as i32
}
/// Gaußscher Weichzeichner, erst waagerecht, dann senkrecht. `mirror`: Grenzen des ganzen Bildes, an denen
/// es sich spiegelt (D2D1_BORDER_MODE_HARD)
pub fn blur(source: &Sheet, sigma: [f32; 2], mirror: Option<Rect>, want: Rect) -> Option<Sheet> {
    let weights = |s: f32| -> Vec<f32> {
        let n = reach(s);
        if n == 0 {
            return vec![1.0];
        }
        let w: Vec<f32> = (-n..=n).map(|i| (-((i * i) as f32) / (2.0 * s * s)).exp()).collect();
        let sum: f32 = w.iter().sum();
        w.iter().map(|v| v / sum).collect()
    };
    let gather = |weights: &[f32], at: &dyn Fn(i32) -> Px| {
        let n = weights.len() as i32 / 2;
        let mut sum = [0.0; 4];
        for (w, i) in weights.iter().zip(-n..) {
            let c = at(i);
            sum = std::array::from_fn(|k| sum[k] + c[k] * w);
        }
        sum
    };
    let read = |x: i32, y: i32| match mirror {
        Some(r) if is_empty(r) => [0.0; 4],
        Some(r) => source.get(extend(x, r[0], r[2], 2), extend(y, r[1], r[3], 2)),
        None => source.get(x, y),
    };
    let (across, down) = (weights(sigma[0]), weights(sigma[1]));
    let tall = grow(want, 0, reach(sigma[1]));
    let first = Sheet::each(tall, |x, y| gather(&across, &|i| read(x + i, y)))?;
    Sheet::each(want, |x, y| gather(&down, &|i| first.get(x, y + i)))
}

// ---- Farben ----------------------------------------------------------------------------------------------

/// Farben mit einer 5×4-Matrix umrechnen, wahlweise begrenzt und wieder vorverrechnet
pub fn matrix(m: &[f32], c: Px, clamp: bool, premultiply: bool) -> Px {
    let a = c[3];
    let one = if a > 0.0 { [c[0] / a, c[1] / a, c[2] / a, a] } else { [0.0; 4] };
    let mut out: Px = std::array::from_fn(|k| (0..4).map(|i| one[i] * m[i * 4 + k]).sum::<f32>() + m[16 + k]);
    if clamp {
        out = out.map(|v| v.clamp(0.0, 1.0));
    }
    if premultiply {
        out = [out[0] * out[3], out[1] * out[3], out[2] * out[3], out[3]];
    }
    out
}
/// Zwei Bilder nach D2D1_COMPOSITE_MODE verrechnen. `inside`: Hier gibt es die Quelle.
pub fn composite(mode: u32, s: Px, d: Px, inside: bool) -> Px {
    let (sa, da) = (s[3], d[3]);
    let sum = |a: f32, b: f32| std::array::from_fn(|i| s[i] * a + d[i] * b);
    match mode {
        1 => sum(1.0 - da, 1.0),
        2 => sum(da, 0.0),
        3 => sum(0.0, sa),
        4 => sum(1.0 - da, 0.0),
        5 => sum(0.0, 1.0 - sa),
        6 => sum(da, 1.0 - sa),
        7 => sum(1.0 - da, sa),
        8 => sum(1.0 - da, 1.0 - sa),
        9 => sum(1.0, 1.0),
        10 => s,
        11 => {
            if inside {
                s
            } else {
                d
            }
        }
        12 => {
            [(1.0 - d[0]) * s[0] + (1.0 - sa) * d[0], (1.0 - d[1]) * s[1] + (1.0 - sa) * d[1], (1.0 - d[2]) * s[2] + (1.0 - sa) * d[2], da]
        }
        _ => sum(1.0, 1.0 - sa),
    }
}
/// Grenzen des Ergebnisses von [`composite`]
pub fn composite_bounds(mode: u32, s: Rect, d: Rect) -> Rect {
    match mode {
        2 | 3 => cut(s, d),
        4 | 7 | 10 => s,
        5 | 6 => d,
        _ => union(s, d),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dot() -> Sheet {
        Sheet::each([0, 0, 3, 3], |x, y| if (x, y) == (1, 1) { [1.0; 4] } else { [0.0; 4] }).unwrap()
    }
    #[test]
    fn warp_shifts_and_scales() {
        let shift = Warp::new([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [5.0, -2.0, 1.0]], [1.0; 2], 1, false).unwrap();
        assert_eq!(shift.bounds([0, 0, 3, 3]), [5, -2, 8, 1]);
        let s = shift.draw(&dot(), [0, 0, 3, 3], [5, -2, 8, 1]).unwrap();
        assert_eq!((s.get(6, -1), s.get(5, -1)), ([1.0; 4], [0.0; 4]));
        // Maße in Einheiten des Programms: bei doppelter Auflösung doppelt so weit
        let shift = Warp::new([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [5.0, 0.0, 1.0]], [2.0; 2], 1, false).unwrap();
        assert_eq!(shift.bounds([0, 0, 3, 3]), [10, 0, 13, 3]);
        let double = Warp::new([[2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 1.0]], [1.0; 2], 0, true).unwrap();
        assert_eq!(double.bounds([0, 0, 3, 3]), [0, 0, 6, 6]);
        let s = double.draw(&dot(), [0, 0, 3, 3], [0, 0, 6, 6]).unwrap();
        assert_eq!([s.get(2, 2), s.get(3, 3), s.get(1, 2), s.get(4, 3)], [[1.0; 4], [1.0; 4], [0.0; 4], [0.0; 4]]);
        assert!(Warp::new([[0.0; 3]; 3], [1.0; 2], 1, false).is_none());
    }
    #[test]
    fn warp_in_perspective() {
        // Nach rechts hin weiter weg: w wächst mit x
        let w = Warp::new([[1.0, 0.0, 0.1], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], [1.0; 2], 0, true).unwrap();
        assert_eq!(w.bounds([0, 0, 10, 10]), [0, 0, 5, 10]);
        let need = w.need([0, 0, 5, 5]);
        assert!(need[2] >= 10 && need[3] >= 10, "{need:?}");
    }
    #[test]
    fn blur_keeps_the_sum() {
        let s = blur(&dot(), [1.0; 2], None, [-4, -4, 7, 7]).unwrap();
        let sum: f32 = s.px.iter().map(|p| p[3]).sum();
        assert!((sum - 1.0).abs() < 0.01, "{sum}");
        assert!(s.get(1, 1)[3] > s.get(2, 1)[3] && s.get(0, 1) == s.get(2, 1));
        // Gespiegelter Rand: Eine gleichmäßige Fläche bleibt gleichmäßig.
        let flat = Sheet::each([0, 0, 4, 4], |_, _| [0.5; 4]).unwrap();
        let s = blur(&flat, [2.0; 2], Some(flat.rect), flat.rect).unwrap();
        assert!(s.px.iter().all(|p| (p[0] - 0.5).abs() < 1e-3));
    }
    #[test]
    fn borders_and_crop() {
        assert_eq!([-1, 0, 2, 3, 4].map(|v| extend(v, 0, 3, 1)), [2, 0, 2, 0, 1]);
        assert_eq!([-1, 0, 2, 3, 4].map(|v| extend(v, 0, 3, 2)), [0, 0, 2, 2, 1]);
        assert_eq!([-1, 0, 2, 3, 4].map(|v| extend(v, 0, 3, 0)), [0, 0, 2, 2, 2]);
        let flat = || Sheet::each([0, 0, 3, 1], |_, _| [1.0; 4]).unwrap();
        let s = crop(flat(), [0.5, 0.0, 2.0, 1.0], false);
        assert_eq!([s.get(0, 0)[0], s.get(1, 0)[0], s.get(2, 0)[0]], [0.5, 1.0, 0.0]);
        assert_eq!(crop(flat(), [0.5, 0.0, 2.0, 1.0], true).get(0, 0)[0], 1.0);
    }
}
