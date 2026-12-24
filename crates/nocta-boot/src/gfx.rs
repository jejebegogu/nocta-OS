//! Zeichenfläche mit 0x00RRGGBB-Pixeln (entspricht dem BltPixel von UEFI) und Masken.
use crate::tokens;
use alloc::{vec, vec::Vec};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const WHITE: Color = Color { r: 255, g: 255, b: 255, a: 255 };
    pub const BLACK: Color = Color { r: 0, g: 0, b: 0, a: 255 };
    pub const fn with(self, a: u8) -> Color {
        Color { a, ..self }
    }
    pub fn pack(self) -> u32 {
        (self.r as u32) << 16 | (self.g as u32) << 8 | self.b as u32
    }
    /// Mischung zweier Farben, t = 0..=256
    pub fn mix(self, o: Color, t: i32) -> Color {
        let m = |a: u8, b: u8| (a as i32 + (b as i32 - a as i32) * t / 256) as u8;
        Color { r: m(self.r, o.r), g: m(self.g, o.g), b: m(self.b, o.b), a: m(self.a, o.a) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn grow(self, d: i32) -> Rect {
        Rect::new(self.x - d, self.y - d, self.w + 2 * d, self.h + 2 * d)
    }
    pub fn clip(self, o: Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        let (r, b) = ((self.x + self.w).min(o.x + o.w), (self.y + self.h).min(o.y + o.h));
        Rect::new(x, y, (r - x).max(0), (b - y).max(0))
    }
    pub fn union(self, o: Rect) -> Rect {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect::new(x, y, (self.x + self.w).max(o.x + o.w) - x, (self.y + self.h).max(o.y + o.h) - y)
    }
}

/// `a` (0..=255) von `src` über `dst`; zwei Kanäle auf einmal
#[inline(always)]
pub fn blend(dst: u32, src: u32, a: u32) -> u32 {
    let a = a + (a >> 7); // 0..=256
    let ia = 256 - a;
    let rb = ((dst & 0xff00ff) * ia + (src & 0xff00ff) * a) >> 8 & 0xff00ff;
    let g = ((dst & 0x00ff00) * ia + (src & 0x00ff00) * a) >> 8 & 0x00ff00;
    rb | g
}

fn isqrt(v: u32) -> u32 {
    if v == 0 {
        return 0;
    }
    let mut x = 1u32 << (32 - v.leading_zeros()).div_ceil(2);
    loop {
        let y = (x + v / x) / 2;
        if y >= x {
            return x;
        }
        x = y;
    }
}

/// Deckung (0..=255) eines Pixels in einem Rechteck w×h mit Eckradius r
pub fn round_cov(x: i32, y: i32, w: i32, h: i32, r: i32) -> u32 {
    if x < 0 || y < 0 || x >= w || y >= h {
        return 0;
    }
    let r = r.min(w / 2).min(h / 2);
    let dx = if x < r { r - x } else { x - (w - r) + 1 };
    let dy = if y < r { r - y } else { y - (h - r) + 1 };
    if dx <= 0 || dy <= 0 {
        return 255;
    }
    // Abstand der Pixelmitte zum Eckmittelpunkt in 1/16 Pixeln
    let (fx, fy) = ((dx * 16 - 8) as u32, (dy * 16 - 8) as u32);
    let d = isqrt(fx * fx + fy * fy) as i32;
    (((r * 16 + 8 - d) * 255) / 16).clamp(0, 255) as u32
}

pub struct Canvas {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

impl Canvas {
    pub fn new(w: i32, h: i32) -> Canvas {
        Canvas { w, h, px: vec![0; (w * h) as usize] }
    }
    pub fn rect(&self) -> Rect {
        Rect::new(0, 0, self.w, self.h)
    }
    #[inline(always)]
    pub fn row(&mut self, y: i32, x0: i32, x1: i32) -> &mut [u32] {
        let o = (y * self.w) as usize;
        &mut self.px[o + x0 as usize..o + x1 as usize]
    }
    pub fn copy_from(&mut self, src: &Canvas, r: Rect) {
        let r = r.clip(self.rect());
        for y in r.y..r.y + r.h {
            let o = (y * src.w) as usize;
            let s = &src.px[o + r.x as usize..o + (r.x + r.w) as usize];
            self.row(y, r.x, r.x + r.w).copy_from_slice(s);
        }
    }

    /// Abgerundetes Rechteck; `alpha` 0..=256 zusätzlich zur Deckkraft der Farbe
    pub fn round_rect(&mut self, r: Rect, radius: i32, c: Color, alpha: i32) {
        self.round_grad(r, radius, c, c, alpha)
    }

    /// Abgerundetes Rechteck mit senkrechtem Verlauf
    pub fn round_grad(&mut self, r: Rect, radius: i32, top: Color, bottom: Color, alpha: i32) {
        let k = r.clip(self.rect());
        for y in k.y..k.y + k.h {
            let c = top.mix(bottom, (y - r.y) * 256 / r.h.max(1));
            let (p, a) = (c.pack(), c.a as u32 * alpha.clamp(0, 256) as u32 / 256);
            let corner = y - r.y < radius || r.y + r.h - y <= radius;
            for (i, d) in self.row(y, k.x, k.x + k.w).iter_mut().enumerate() {
                let x = k.x + i as i32 - r.x;
                let cov = if corner { round_cov(x, y - r.y, r.w, r.h, radius) } else { 255 };
                *d = blend(*d, p, a * cov / 255);
            }
        }
    }

    /// Rahmen der Breite t innen am Rand
    pub fn ring(&mut self, r: Rect, radius: i32, t: i32, c: Color, alpha: i32) {
        self.ring_grad(r, radius, t, c, c, alpha)
    }

    pub fn ring_grad(&mut self, r: Rect, radius: i32, t: i32, top: Color, bottom: Color, alpha: i32) {
        let k = r.clip(self.rect());
        let radius = radius.min(r.w / 2).min(r.h / 2);
        let band = radius.max(t);
        for y in k.y..k.y + k.h {
            let c = top.mix(bottom, (y - r.y) * 256 / r.h.max(1));
            let (p, a) = (c.pack(), c.a as u32 * alpha.clamp(0, 256) as u32 / 256);
            let ly = y - r.y;
            let mid = ly >= band && ly < r.h - band;
            let row = self.row(y, k.x, k.x + k.w);
            for (i, d) in row.iter_mut().enumerate() {
                let x = k.x + i as i32 - r.x;
                if mid && x >= t && x < r.w - t {
                    continue;
                }
                let cov = round_cov(x, ly, r.w, r.h, radius)
                    - round_cov(x - t, ly - t, r.w - 2 * t, r.h - 2 * t, (radius - t).max(0)).min(round_cov(x, ly, r.w, r.h, radius));
                if cov > 0 {
                    *d = blend(*d, p, a * cov / 255);
                }
            }
        }
    }

    /// Glasfläche (DESIGN.md): Hintergrund gesättigt, Füllung, Glanz oben, Bauch unten, Lichtkante.
    /// Der Hintergrund ist schon weich, deshalb braucht es hier keinen Weichzeichner.
    pub fn glass(&mut self, r: Rect, radius: i32, line: i32, strong: bool) {
        let k = r.clip(self.rect());
        let fill = if strong { tokens::SURFACE_RAISED } else { tokens::SURFACE };
        for y in k.y..k.y + k.h {
            let t = (y - r.y) * 256 / r.h.max(1);
            let sheen = (26 * (256 - (t * 2).min(256)) / 256) as u32;
            let belly = (34 * (t - 150).max(0) / 106) as u32;
            for (i, d) in self.row(y, k.x, k.x + k.w).iter_mut().enumerate() {
                let cov = round_cov(k.x + i as i32 - r.x, y - r.y, r.w, r.h, radius);
                if cov == 0 {
                    continue;
                }
                let g = saturate(*d);
                let g = blend(g, fill.pack(), fill.a as u32);
                let g = blend(g, 0xffffff, sheen);
                let g = blend(g, 0, belly);
                *d = blend(*d, g, cov);
            }
        }
        self.ring(r, radius, line, tokens::BORDER, 256);
        self.ring_grad(r, radius, line, Color::WHITE.with(90), Color::WHITE.with(0), 256);
    }

    /// Maske einfarbig auftragen
    pub fn mask(&mut self, m: &Mask, x: i32, y: i32, c: Color, alpha: i32) {
        self.mask_clip(m, x, y, c, alpha, self.rect())
    }
    pub fn mask_clip(&mut self, m: &Mask, x: i32, y: i32, c: Color, alpha: i32, clip: Rect) {
        let k = Rect::new(x, y, m.w, m.h).clip(self.rect()).clip(clip);
        let (p, a) = (c.pack(), c.a as u32 * alpha.clamp(0, 256) as u32 / 256);
        if a == 0 {
            return;
        }
        for yy in k.y..k.y + k.h {
            let o = ((yy - y) * m.w + k.x - x) as usize;
            let s = &m.a[o..o + k.w as usize];
            for (d, &cov) in self.row(yy, k.x, k.x + k.w).iter_mut().zip(s) {
                if cov > 0 {
                    *d = blend(*d, p, a * cov as u32 / 255);
                }
            }
        }
    }

    /// Bild mit eigener Deckung auftragen
    pub fn image(&mut self, im: &Image, x: i32, y: i32, alpha: i32) {
        let k = Rect::new(x, y, im.w, im.h).clip(self.rect());
        let al = alpha.clamp(0, 256) as u32;
        for yy in k.y..k.y + k.h {
            let o = ((yy - y) * im.w + k.x - x) as usize;
            let s = &im.px[o..o + k.w as usize];
            for (d, &p) in self.row(yy, k.x, k.x + k.w).iter_mut().zip(s) {
                *d = blend(*d, p & 0xffffff, (p >> 24) * al / 256);
            }
        }
    }

    /// Bild skaliert auftragen (bilinear), Mittelpunkt (cx, cy), Seitenlänge w
    pub fn image_scaled(&mut self, im: &Image, cx: i32, cy: i32, w: i32, alpha: i32) {
        if w == im.w {
            return self.image(im, cx - w / 2, cy - w / 2, alpha);
        }
        if w <= 1 {
            return;
        }
        let r = Rect::new(cx - w / 2, cy - w / 2, w, w);
        let k = r.clip(self.rect());
        let step = ((im.w - 1) << 8) / (w - 1);
        let al = alpha.clamp(0, 256) as u32;
        for y in k.y..k.y + k.h {
            let v = (y - r.y) * step;
            for x in k.x..k.x + k.w {
                let p = im.sample((x - r.x) * step, v);
                let i = (y * self.w + x) as usize;
                self.px[i] = blend(self.px[i], p & 0xffffff, (p >> 24) * al / 256);
            }
        }
    }

    /// Ganzes Bild gegen Schwarz abblenden (0 = schwarz, 256 = unverändert) nach `out`
    pub fn dim_into(&self, out: &mut Canvas, r: Rect, t: i32) {
        let r = r.clip(self.rect());
        let t = t.clamp(0, 256) as u32;
        for y in r.y..r.y + r.h {
            let o = (y * self.w + r.x) as usize;
            for (d, &s) in out.row(y, r.x, r.x + r.w).iter_mut().zip(&self.px[o..o + r.w as usize]) {
                *d = ((((s & 0xff00ff) * t) >> 8) & 0xff00ff) | ((((s & 0xff00) * t) >> 8) & 0xff00);
            }
        }
    }
}

/// Sättigung 180 % (blur.saturation) um die Helligkeit
#[inline(always)]
fn saturate(p: u32) -> u32 {
    let (r, g, b) = ((p >> 16 & 255) as i32, (p >> 8 & 255) as i32, (p & 255) as i32);
    let l = (r * 54 + g * 183 + b * 19) >> 8;
    let f = |v: i32| (l + (v - l) * 230 / 128).clamp(0, 255) as u32;
    f(r) << 16 | f(g) << 8 | f(b)
}

/// 8-Bit-Deckungsmaske
#[derive(Clone)]
pub struct Mask {
    pub w: i32,
    pub h: i32,
    pub a: Vec<u8>,
}

impl Mask {
    pub fn new(w: i32, h: i32) -> Mask {
        Mask { w, h, a: vec![0; (w * h) as usize] }
    }

    /// Weicher Schatten eines abgerundeten Rechtecks; ragt auf jeder Seite `blur` über
    pub fn shadow(w: i32, h: i32, radius: i32, blur: i32) -> Mask {
        let mut m = Mask::new(w + 2 * blur, h + 2 * blur);
        for y in 0..h {
            for x in 0..w {
                m.a[((y + blur) * m.w + x + blur) as usize] = round_cov(x, y, w, h, radius) as u8;
            }
        }
        for _ in 0..3 {
            m.box_blur((blur / 3).max(1));
        }
        m
    }

    fn box_blur(&mut self, r: i32) {
        let n = (2 * r + 1) as u32;
        let mut line = vec![0u8; self.w.max(self.h) as usize];
        for (count, len, stride, step) in [(self.h, self.w, 1, self.w), (self.w, self.h, self.w, 1)] {
            for i in 0..count {
                let base = i * step;
                let at = |k: i32| (base + k * stride) as usize;
                for k in 0..len {
                    line[k as usize] = self.a[at(k)];
                }
                let get = |k: i32| if k < 0 || k >= len { 0 } else { line[k as usize] as u32 };
                let mut sum: u32 = (-r..=r).map(get).sum();
                for k in 0..len {
                    self.a[at(k)] = (sum / n) as u8;
                    sum = sum + get(k + r + 1) - get(k - r);
                }
            }
        }
    }
}

/// Bild 0xAARRGGBB, nicht vormultipliziert
#[derive(Clone)]
pub struct Image {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

impl Image {
    pub fn new(w: i32, h: i32) -> Image {
        Image { w, h, px: vec![0; (w * h) as usize] }
    }
    /// Farbe mit Deckung über das Pixel legen
    pub fn over(&mut self, x: i32, y: i32, c: Color, cov: u32) {
        let d = &mut self.px[(y * self.w + x) as usize];
        let a = c.a as u32 * cov / 255;
        if a == 0 {
            return;
        }
        let da = *d >> 24;
        let oa = a + da * (255 - a) / 255;
        *d = oa << 24 | blend(if da == 0 { c.pack() } else { *d & 0xffffff }, c.pack(), a * 255 / oa);
    }
    /// Probe an (u, v) in 1/256 Pixeln, bilinear
    fn sample(&self, u: i32, v: i32) -> u32 {
        let (x, y) = (u >> 8, v >> 8);
        let (fx, fy) = ((u & 255) as u32, (v & 255) as u32);
        let at = |x: i32, y: i32| self.px[(y.clamp(0, self.h - 1) * self.w + x.clamp(0, self.w - 1)) as usize];
        let mix = |a: u32, b: u32, t: u32| -> u32 {
            // Deckung mitgewichten, damit durchsichtige Ränder keine dunklen Säume ergeben
            let (aa, ba) = ((a >> 24) * (256 - t), (b >> 24) * t);
            let s = aa + ba;
            if s == 0 {
                return 0;
            }
            (s >> 8) << 24 | blend(a & 0xffffff, b & 0xffffff, ba * 255 / s)
        };
        mix(mix(at(x, y), at(x + 1, y), fx), mix(at(x, y + 1), at(x + 1, y + 1), fx), fy)
    }
}

/// Hintergrund „Nocta Glasshaus“ wie nocta-design::wallpaper: grob mit Gleitkomma berechnet,
/// ganzzahlig hochskaliert und gegen Farbstufen verrauscht.
pub fn wallpaper(w: i32, h: i32) -> Canvas {
    const F: i32 = 16;
    let (gw, gh) = (w / F + 2, h / F + 2);
    let mut grid = vec![[0i32; 3]; (gw * gh) as usize];
    let smooth = |e0: f32, e1: f32, x: f32| {
        let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let (wf, hf) = (w as f32, h as f32);
    let ref16 = hf * 16.0 / 9.0;
    let ref_w = if wf > ref16 { libm::sqrtf(wf * ref16) } else { wf };
    let diag = ref_w * 1.147_352_2; // sqrt(1 + (9/16)²)
    let vk = 1.0 / libm::sqrtf(wf / ref_w);
    let bg = tokens::BACKGROUND;
    for gy in 0..gh {
        for gx in 0..gw {
            let (x, y) = ((gx * F) as f32, (gy * F) as f32);
            let (fx, fy) = (x / wf, y / hf);
            let lift = (1.0 - fy) * 6.0;
            let mut c = [bg.r as f32 + lift, bg.g as f32 + lift, bg.b as f32 + lift];
            for (px, py, rad, alpha, col) in tokens::GLOWS {
                let (dx, dy) = (x - px * wf, y - py * hf);
                let d = libm::sqrtf(dx * dx + dy * dy) / (rad * diag);
                if d >= 1.0 {
                    continue;
                }
                let a = alpha * libm::powf(1.0 - smooth(0.0, 1.0, d), 1.6);
                for (ci, cc) in c.iter_mut().zip([col.r, col.g, col.b]) {
                    *ci = *ci * (1.0 - a) + cc as f32 * a;
                }
            }
            let (vx, vy) = ((fx - 0.5) * vk, fy - 0.45);
            // Etwas dunkler als auf dem Desktop: Das Menü ist das Einzige, was leuchten soll
            let v = 0.82 * (1.0 - 0.42 * smooth(0.25, 0.85, libm::sqrtf(vx * vx + vy * vy) * 1.4));
            grid[(gy * gw + gx) as usize] = c.map(|c| (c * v * 256.0) as i32);
        }
    }
    let mut out = Canvas::new(w, h);
    for y in 0..h {
        let (gy, ty) = (y / F, y % F);
        for gx in 0..=(w - 1) / F {
            let at = |a: i32, b: i32| grid[((gy + b) * gw + gx + a) as usize];
            let (a, b, c, d) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
            let mut l = [0i32; 3];
            let mut s = [0i32; 3];
            for i in 0..3 {
                l[i] = a[i] * (F - ty) + c[i] * ty; // ×16
                s[i] = (b[i] * (F - ty) + d[i] * ty - l[i]) / F;
            }
            let x0 = gx * F;
            for x in x0..(x0 + F).min(w) {
                let n = noise(x, y);
                let f = |v: i32| ((v + n) >> 12).clamp(0, 255) as u32;
                out.px[(y * w + x) as usize] = f(l[0]) << 16 | f(l[1]) << 8 | f(l[2]);
                for i in 0..3 {
                    l[i] += s[i];
                }
            }
        }
    }
    out
}

/// Rauschen 0..4095 (eine Helligkeitsstufe) zum Runden
#[inline(always)]
fn noise(x: i32, y: i32) -> i32 {
    let mut h = (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xfff) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_and_blend() {
        assert_eq!(round_cov(50, 50, 100, 100, 20), 255);
        assert_eq!(round_cov(0, 0, 100, 100, 20), 0);
        assert_eq!(round_cov(0, 50, 100, 100, 20), 255);
        // Ecken symmetrisch
        for (x, y) in [(5, 5), (2, 9), (11, 1)] {
            assert_eq!(round_cov(x, y, 100, 80, 20), round_cov(99 - x, 79 - y, 100, 80, 20));
        }
        assert_eq!(blend(0x102030, 0xffffff, 255), 0xffffff);
        assert_eq!(blend(0x102030, 0xffffff, 0), 0x102030);
        for v in [0u32, 1, 2, 3, 4, 15, 16, 17, 99_999, u32::MAX] {
            let r = isqrt(v) as u64;
            assert!(r * r <= v as u64 && (r + 1) * (r + 1) > v as u64, "isqrt({v}) = {r}");
        }
    }

    #[test]
    fn wallpaper_matches_desktop() {
        // Gleiche Stimmung wie der Desktop: Lagune links oben, Koralle rechts
        let c = wallpaper(860, 360);
        let at = |x: i32, y: i32| c.px[(y * 860 + x) as usize];
        let (l, r) = (at(172, 43), at(757, 165));
        assert!((l >> 8 & 255) > (l >> 16 & 255), "links grünlich: {l:06x}");
        assert!((r >> 16 & 255) > (r & 255), "rechts rötlich: {r:06x}");
    }

    #[test]
    fn drawing_outside_is_clipped() {
        let mut c = Canvas::new(40, 30);
        c.glass(Rect::new(-20, -20, 100, 100), 12, 1, true);
        c.ring(Rect::new(30, 20, 40, 40), 8, 2, Color::WHITE, 256);
        c.mask(&Mask::shadow(30, 30, 8, 10), -15, 12, Color::BLACK, 256);
        c.image_scaled(&Image::new(16, 16), 38, 2, 33, 256);
    }
}
