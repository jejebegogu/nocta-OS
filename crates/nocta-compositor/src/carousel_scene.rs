//! Räumliches Bild des Dia-Karussells (carousel.rs): Lochkamera, Flächen im Raum und deren
//! Zeichnung. Jede Fläche ist ein ebenes Rechteck mit Textur; ihre Projektion ist eine
//! Homographie, die je Bildpunkt umgekehrt wird. Auf der GPU macht das ein Shader (`gpu`), ohne
//! GPU rechnet `raster` dasselbe auf der CPU mit begrenzter Pixelzahl.
//!
//! Koordinaten: x nach rechts, y nach oben, z zum Betrachter, Ursprung in der Bildschirmmitte.
//! In der Ebene z = 0 ist eine Einheit genau ein logischer Punkt.

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexProgram, GlesTexture, Uniform, UniformName, UniformType};
use smithay::backend::renderer::{Bind, Color32F, ContextId, Frame, ImportMem, Renderer};
use smithay::utils::{Buffer as BufferCoord, Physical, Rectangle, Size, Transform};
use std::cell::RefCell;
use std::rc::Rc;

pub type V3 = [f64; 3];
type M3 = [[f64; 3]; 3];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn mul(a: V3, k: f64) -> V3 {
    a.map(|v| v * k)
}
pub fn mix(a: V3, b: V3, t: f64) -> V3 {
    add(mul(a, 1.0 - t), mul(b, t))
}

/// Bild einer Fläche. Fensterbilder liegen mit GLES nur auf der GPU, alles andere als Pixel
/// (ARGB8888, vormultipliziert) und wird beim ersten Zeichnen hochgeladen.
pub struct Tex {
    pub size: (i32, i32),
    pixels: Vec<u8>,
    gpu: RefCell<Option<GlesTexture>>,
}

impl Tex {
    pub fn from_pixels(size: (i32, i32), pixels: Vec<u8>) -> Rc<Tex> {
        debug_assert_eq!(pixels.len(), (size.0 * size.1 * 4) as usize);
        Rc::new(Tex { size, pixels, gpu: RefCell::new(None) })
    }
    pub fn from_gpu(size: (i32, i32), tex: GlesTexture) -> Rc<Tex> {
        Rc::new(Tex { size, pixels: Vec::new(), gpu: RefCell::new(Some(tex)) })
    }

    fn upload(&self, r: &mut GlesRenderer) -> Option<GlesTexture> {
        let mut gpu = self.gpu.borrow_mut();
        if gpu.is_none() {
            *gpu = r.import_memory(&self.pixels, Fourcc::Argb8888, self.size.into(), false).ok();
        }
        gpu.clone()
    }

    /// Bilinear, `u`/`v` 0…1; am Rand wiederholt sich die äußerste Reihe
    fn sample(&self, u: f64, v: f64) -> [f32; 4] {
        if self.pixels.is_empty() {
            return [0.0; 4];
        }
        let (w, h) = self.size;
        let (x, y) = ((u * w as f64 - 0.5).clamp(0.0, (w - 1) as f64), (v * h as f64 - 0.5).clamp(0.0, (h - 1) as f64));
        let (x0, y0) = (x as i32, y as i32);
        let (tx, ty) = ((x - x0 as f64) as f32, (y - y0 as f64) as f32);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let at = |x: i32, y: i32| &self.pixels[((y * w + x) * 4) as usize..][..4];
        let (a, b, c, d) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
        std::array::from_fn(|i| {
            let top = a[i] as f32 * (1.0 - tx) + b[i] as f32 * tx;
            let bottom = c[i] as f32 * (1.0 - tx) + d[i] as f32 * tx;
            top * (1.0 - ty) + bottom * ty
        })
    }
}

/// Rechteck im Raum: linke obere Ecke der Textur und die beiden Kanten von dort (nach rechts,
/// nach unten)
#[derive(Clone, Copy, Debug)]
pub struct Plane {
    pub at: V3,
    pub u: V3,
    pub v: V3,
}

impl Plane {
    /// Mitte `c`, Richtungen nach rechts und oben, Maße
    pub fn centered(c: V3, right: V3, up: V3, w: f64, h: f64) -> Plane {
        let (u, v) = (mul(right, w), mul(up, -h));
        Plane { at: add(c, mul(add(u, v), -0.5)), u, v }
    }
    pub fn lerp(&self, o: &Plane, t: f64) -> Plane {
        Plane { at: mix(self.at, o.at, t), u: mix(self.u, o.u, t), v: mix(self.v, o.v, t) }
    }
    pub fn shift(&self, d: V3) -> Plane {
        Plane { at: add(self.at, d), ..*self }
    }
}

/// Lochkamera in Abstand `d` vor der Ebene z = 0
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub d: f64,
    /// Bildschirm (logisch)
    pub size: (f64, f64),
}

impl Camera {
    #[cfg(test)]
    fn project(&self, p: V3) -> (f64, f64) {
        let k = self.d / (self.d - p[2]);
        (self.size.0 / 2.0 + p[0] * k, self.size.1 / 2.0 - p[1] * k)
    }
    /// Punkt der Ebene z = 0 zu einer Bildschirmstelle
    pub fn unproject(&self, x: f64, y: f64) -> V3 {
        [x - self.size.0 / 2.0, self.size.1 / 2.0 - y, 0.0]
    }
}

/// Zeichenfertige Fläche
#[derive(Clone)]
pub struct Quad {
    pub tex: Rc<Tex>,
    /// Bildschirmstelle (logisch, mit dritter Koordinate 1) → Texturstelle (homogen)
    inv: M3,
    /// Umgebendes Rechteck auf dem Bildschirm (logisch): x0, y0, x1, y1
    pub bounds: [f64; 4],
    /// Maße der Fläche für die Rundung, Radius (gleiche Einheit)
    dim: (f64, f64),
    pub radius: f64,
    pub light: f64,
    pub alpha: f64,
    /// Lichtstreif, der beim Drehen über die Fläche wandert: Stelle, Stärke
    pub gloss: (f64, f64),
}

fn invert(m: M3) -> Option<M3> {
    let c = |a: usize, b: usize, i: usize, j: usize| m[a][i] * m[b][j] - m[a][j] * m[b][i];
    let det = m[0][0] * c(1, 2, 1, 2) - m[0][1] * c(1, 2, 0, 2) + m[0][2] * c(1, 2, 0, 1);
    if det.abs() < 1e-9 {
        return None;
    }
    let k = 1.0 / det;
    Some([
        [c(1, 2, 1, 2) * k, -c(0, 2, 1, 2) * k, c(0, 1, 1, 2) * k],
        [-c(1, 2, 0, 2) * k, c(0, 2, 0, 2) * k, -c(0, 1, 0, 2) * k],
        [c(1, 2, 0, 1) * k, -c(0, 2, 0, 1) * k, c(0, 1, 0, 1) * k],
    ])
}

impl Quad {
    /// Fläche projizieren; `None`, wenn sie mit dem Rücken zum Betrachter oder auf der Kante steht
    pub fn new(cam: &Camera, p: &Plane, tex: &Rc<Tex>) -> Option<Quad> {
        let (cx, cy) = (cam.size.0 / 2.0, cam.size.1 / 2.0);
        let col = |v: V3, w0: f64| {
            let w = w0 - v[2];
            [cam.d * v[0] + cx * w, -cam.d * v[1] + cy * w, w]
        };
        let (a, b, c) = (col(p.u, 0.0), col(p.v, 0.0), col(p.at, cam.d));
        let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(s, t)| {
            let q: V3 = std::array::from_fn(|i| a[i] * s + b[i] * t + c[i]);
            (q[2] > 1e-3).then(|| (q[0] / q[2], q[1] / q[2]))
        });
        let [Some(p0), Some(p1), Some(p2), Some(p3)] = corners else { return None };
        // Umlaufsinn: im Uhrzeigersinn (y nach unten) heißt Vorderseite
        let area = (p2.0 - p0.0) * (p3.1 - p1.1) - (p2.1 - p0.1) * (p3.0 - p1.0);
        if area < 0.5 {
            return None;
        }
        let inv = invert([[a[0], b[0], c[0]], [a[1], b[1], c[1]], [a[2], b[2], c[2]]])?;
        let xs = [p0.0, p1.0, p2.0, p3.0];
        let ys = [p0.1, p1.1, p2.1, p3.1];
        let lo = |v: [f64; 4]| v.into_iter().fold(f64::MAX, f64::min);
        let hi = |v: [f64; 4]| v.into_iter().fold(f64::MIN, f64::max);
        let len = |v: V3| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        Some(Quad {
            tex: tex.clone(),
            inv,
            bounds: [lo(xs), lo(ys), hi(xs), hi(ys)],
            dim: (len(p.u), len(p.v)),
            radius: 0.0,
            light: 1.0,
            alpha: 1.0,
            gloss: (0.0, 0.0),
        })
    }

    fn uv(m: &M3, x: f64, y: f64) -> (f64, f64) {
        let r = |i: usize| m[i][0] * x + m[i][1] * y + m[i][2];
        let w = r(2);
        (r(0) / w, r(1) / w)
    }

    /// Texturstelle unter einem Bildschirmpunkt, wenn die Fläche dort liegt
    pub fn hit(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let (u, v) = Self::uv(&self.inv, x, y);
        ((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)).then_some((u, v))
    }

    /// Umkehrung für Zielpixel der Größe `step` (logische Punkte je Pixel), Zielrechteck in Pixeln
    fn target(&self, size: (i32, i32), step: f64) -> Option<(M3, [i32; 4])> {
        let [x0, y0, x1, y1] = self.bounds.map(|v| v / step);
        let b = [
            ((x0 - 1.5).floor().max(0.0)) as i32,
            ((y0 - 1.5).floor().max(0.0)) as i32,
            ((x1 + 1.5).ceil().min(size.0 as f64)) as i32,
            ((y1 + 1.5).ceil().min(size.1 as f64)) as i32,
        ];
        let m = self.inv.map(|r| [r[0] * step, r[1] * step, r[2]]);
        (b[2] > b[0] && b[3] > b[1]).then_some((m, b))
    }
}

/// Je Bildpunkt: Homographie umkehren, Kante glätten, acht Abgriffe über die Ausdehnung des
/// Bildpunkts (schmale Seitenflächen flimmern sonst), Licht und Glanz. Deckung reicht einen halben
/// Punkt weiter als die Fläche, damit zwischen Rücken und Seite keine helle Naht steht.
const SHADER: &str = r#"
uniform vec4 box;
uniform vec3 hx;
uniform vec3 hy;
uniform vec3 hw;
uniform vec3 dim;
uniform vec4 look;
uniform vec2 texels;

vec2 at(vec2 p) {
    vec3 q = vec3(p, 1.0);
    return vec2(dot(hx, q), dot(hy, q)) / dot(hw, q);
}

void main() {
    vec2 p = box.xy + v_coords * box.zw;
    vec2 uv = at(p);
    vec2 dx = at(p + vec2(1.0, 0.0)) - uv;
    vec2 dy = at(p + vec2(0.0, 1.0)) - uv;
    vec2 g = max(vec2(length(vec2(dx.x, dy.x)), length(vec2(dx.y, dy.y))), vec2(1e-6));
    vec2 e = min(uv, 1.0 - uv) / g;
    float cover = clamp(1.0 + min(e.x, e.y), 0.0, 1.0);
    if (dim.z > 0.0) {
        vec2 q = abs(uv - 0.5) * dim.xy - (dim.xy * 0.5 - dim.z);
        if (q.x > 0.0 && q.y > 0.0) {
            cover = clamp(0.5 + (dim.z - length(q)) / max(g.x * dim.x, g.y * dim.y), 0.0, 1.0);
        }
    }
    if (cover <= 0.0) {
        gl_FragColor = vec4(0.0);
        return;
    }
    // In Originalgröße genau ein Abgriff an derselben Stelle (scharf), verkleinert weit gestreut
    dx *= max(0.0, 1.0 - 1.0 / max(length(dx * texels), 1e-3));
    dy *= max(0.0, 1.0 - 1.0 / max(length(dy * texels), 1e-3));
    vec4 c = vec4(0.0);
    for (int i = 0; i < 8; i++) {
        float a = (float(i) - 3.5) / 8.0;
        float b = (mod(float(i) * 3.0, 8.0) - 3.5) / 8.0;
        c += texture2D(tex, clamp(uv + dx * a + dy * b, 0.0, 1.0));
    }
    c /= 8.0;
    float s = 1.0 - smoothstep(0.0, 0.22, abs(uv.x + uv.y * 0.35 - look.z));
    c.rgb = min(c.rgb * look.x + c.a * look.w * s, vec3(c.a));
    gl_FragColor = c * cover * look.y * alpha;
}
"#;

thread_local! {
    static PROGRAM: RefCell<Option<(ContextId<GlesTexture>, GlesTexProgram)>> = const { RefCell::new(None) };
}

fn program(r: &mut GlesRenderer) -> Option<GlesTexProgram> {
    let ctx = r.context_id();
    if let Some(p) = PROGRAM.with(|c| c.borrow().as_ref().filter(|(k, _)| *k == ctx).map(|(_, p)| p.clone())) {
        return Some(p);
    }
    let v3 = |n: &'static str| UniformName::new(n, UniformType::_3f);
    let v4 = |n: &'static str| UniformName::new(n, UniformType::_4f);
    let src = format!("{}{SHADER}", crate::gpu_glass::HEAD);
    match r.compile_custom_texture_shader(
        src,
        &[v4("box"), v3("hx"), v3("hy"), v3("hw"), v3("dim"), v4("look"), UniformName::new("texels", UniformType::_2f)],
    ) {
        Ok(p) => {
            PROGRAM.with(|c| *c.borrow_mut() = Some((ctx, p.clone())));
            Some(p)
        }
        Err(e) => {
            tracing::warn!("Karussell-Shader: {e}");
            None
        }
    }
}

/// Alle Flächen (hinterste zuerst) in eine durchsichtige Textur der Größe `size` zeichnen;
/// `scale`: Pixel je logischem Punkt
pub fn gpu(r: &mut GlesRenderer, quads: &[Quad], size: (i32, i32), scale: f64) -> Option<GlesTexture> {
    let prog = program(r)?;
    let texs: Vec<GlesTexture> = quads.iter().map(|q| q.tex.upload(r)).collect::<Option<_>>()?;
    let mut out = crate::gpu_glass::texture(r, size)?;
    {
        let mut fb = r.bind(&mut out).ok()?;
        let area = Size::<i32, Physical>::from(size);
        let mut frame = r.render(&mut fb, area, Transform::Normal).ok()?;
        frame.clear(Color32F::TRANSPARENT, &[Rectangle::from_size(area)]).ok()?;
        for (q, tex) in quads.iter().zip(&texs) {
            let Some((m, [x0, y0, x1, y1])) = q.target(size, 1.0 / scale) else { continue };
            let dst = Rectangle::<i32, Physical>::new((x0, y0).into(), (x1 - x0, y1 - y0).into());
            let src = Rectangle::<f64, BufferCoord>::from_size((q.tex.size.0 as f64, q.tex.size.1 as f64).into());
            // Zeilen gemeinsam teilen: Die Homographie bleibt gleich, die Zahlen passen in f32
            let k = m.iter().flatten().fold(0.0f64, |a, v| a.max(v.abs())).max(1e-12);
            let row = |n: &'static str, i: usize| Uniform::new(n, ((m[i][0] / k) as f32, (m[i][1] / k) as f32, (m[i][2] / k) as f32));
            let uniforms = [
                Uniform::new("box", (x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32)),
                row("hx", 0),
                row("hy", 1),
                row("hw", 2),
                Uniform::new("dim", (q.dim.0 as f32, q.dim.1 as f32, q.radius as f32)),
                Uniform::new("look", (q.light as f32, q.alpha as f32, q.gloss.0 as f32, q.gloss.1 as f32)),
                Uniform::new("texels", (q.tex.size.0 as f32, q.tex.size.1 as f32)),
            ];
            let all = [Rectangle::from_size(dst.size)];
            frame.render_texture_from_to(tex, src, dst, &all, &[], Transform::Normal, 1.0, Some(&prog), &uniforms).ok()?;
        }
        let _ = frame.finish().ok()?;
    }
    Some(out)
}

/// So viele Bildpunkte rechnet die CPU höchstens je Bild, darüber wird gröber gezeichnet
const PIXEL_BUDGET: f64 = 480_000.0;

/// Wie `gpu`, auf der CPU: ARGB8888 (vormultipliziert) und Größe in Pixeln
pub fn raster(quads: &[Quad], logical: (f64, f64), scale: f64) -> (Vec<u8>, (i32, i32)) {
    let step = (1.0 / scale).max((logical.0 * logical.1 / PIXEL_BUDGET).sqrt());
    let size = (((logical.0 / step).round() as i32).max(1), ((logical.1 / step).round() as i32).max(1));
    let mut acc = vec![[0.0f32; 4]; (size.0 * size.1) as usize];
    for q in quads {
        let Some((m, [x0, y0, x1, y1])) = q.target(size, step) else { continue };
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                let (u, v) = Quad::uv(&m, px, py);
                let (ux, vx) = Quad::uv(&m, px + 1.0, py);
                let (uy, vy) = Quad::uv(&m, px, py + 1.0);
                let g = ((ux - u).hypot(uy - u).max(1e-9), (vx - v).hypot(vy - v).max(1e-9));
                let mut cover = (1.0 + (u.min(1.0 - u) / g.0).min(v.min(1.0 - v) / g.1)).clamp(0.0, 1.0);
                if q.radius > 0.0 {
                    let a = (u - 0.5).abs() * q.dim.0 - (q.dim.0 / 2.0 - q.radius);
                    let b = (v - 0.5).abs() * q.dim.1 - (q.dim.1 / 2.0 - q.radius);
                    if a > 0.0 && b > 0.0 {
                        cover = (0.5 + (q.radius - a.hypot(b)) / (g.0 * q.dim.0).max(g.1 * q.dim.1)).clamp(0.0, 1.0);
                    }
                }
                if cover <= 0.0 {
                    continue;
                }
                let mut c = [0.0f32; 4];
                for (a, b) in [(-0.25, -0.25), (0.25, 0.25)] {
                    let s = q.tex.sample(u + (ux - u) * a + (uy - u) * b, v + (vx - v) * a + (vy - v) * b);
                    (0..4).for_each(|i| c[i] += s[i] * 0.5);
                }
                let t = ((u + v * 0.35 - q.gloss.0).abs() / 0.22).min(1.0);
                let shine = (q.gloss.1 * (1.0 - t * t * (3.0 - 2.0 * t))) as f32;
                let k = (cover * q.alpha) as f32;
                let a = c[3] * k;
                let d = &mut acc[(y * size.0 + x) as usize];
                for i in 0..3 {
                    let lit = (c[i] * q.light as f32 + c[3] * shine).min(c[3]);
                    d[i] = lit * k + d[i] * (1.0 - a / 255.0);
                }
                d[3] = a + d[3] * (1.0 - a / 255.0);
            }
        }
    }
    (acc.into_iter().flat_map(|p| p.map(|v| (v + 0.5) as u8)).collect(), size)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tex(c: [u8; 4]) -> Rc<Tex> {
        Tex::from_pixels((2, 2), c.repeat(4))
    }

    #[test]
    fn flat_plane_at_zero_is_the_screen_itself() {
        let cam = Camera { d: 900.0, size: (400.0, 300.0) };
        let p = Plane { at: cam.unproject(50.0, 40.0), u: [100.0, 0.0, 0.0], v: [0.0, -80.0, 0.0] };
        let q = Quad::new(&cam, &p, &tex([255; 4])).unwrap();
        assert!(q.bounds.iter().zip([50.0, 40.0, 150.0, 120.0]).all(|(a, b)| (a - b).abs() < 1e-6), "{:?}", q.bounds);
        let (u, v) = q.hit(75.0, 100.0).unwrap();
        assert!((u - 0.25).abs() < 1e-9 && (v - 0.75).abs() < 1e-9);
        assert!(q.hit(151.0, 60.0).is_none());
    }

    #[test]
    fn perspective_maps_every_point_back() {
        let cam = Camera { d: 800.0, size: (640.0, 480.0) };
        // Schräg in die Tiefe
        let p = Plane { at: [-80.0, 60.0, 0.0], u: [90.0, 0.0, -200.0], v: [0.0, -120.0, 10.0] };
        let q = Quad::new(&cam, &p, &tex([255; 4])).unwrap();
        for (s, t) in [(0.1, 0.2), (0.5, 0.5), (0.9, 0.7)] {
            let (x, y) = cam.project(add(p.at, add(mul(p.u, s), mul(p.v, t))));
            let (u, v) = q.hit(x, y).unwrap();
            assert!((u - s).abs() < 1e-6 && (v - t).abs() < 1e-6);
        }
        // Rückseite
        let back = Plane { at: add(p.at, p.u), u: mul(p.u, -1.0), v: p.v };
        assert!(Quad::new(&cam, &back, &tex([255; 4])).is_none());
    }

    #[test]
    fn raster_paints_front_over_back() {
        let cam = Camera { d: 900.0, size: (40.0, 40.0) };
        let whole =
            |c| Quad::new(&cam, &Plane { at: cam.unproject(0.0, 0.0), u: [40.0, 0.0, 0.0], v: [0.0, -40.0, 0.0] }, &tex(c)).unwrap();
        let half =
            Quad::new(&cam, &Plane { at: cam.unproject(0.0, 0.0), u: [20.0, 0.0, 0.0], v: [0.0, -40.0, 0.0] }, &tex([0, 0, 255, 255]));
        let (px, (w, _)) = raster(&[whole([255, 0, 0, 255]), half.unwrap()], cam.size, 1.0);
        let at = |x: i32, y: i32| &px[((y * w + x) * 4) as usize..][..4];
        assert_eq!(at(5, 20), [0, 0, 255, 255]);
        assert_eq!(at(33, 20), [255, 0, 0, 255]);
    }
}
