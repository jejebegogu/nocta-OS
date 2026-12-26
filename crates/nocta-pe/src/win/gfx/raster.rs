//! Dreiecke zeichnen: Ecken durch den Vertexshader, Flächen rastern, Pixelshader, Mischen ins Ziel.
//!
//! Quellen: Microsoft-Dokumentation „Rasterization Rules“ (Pixelmitten, Regel „oben links“),
//! „Texture Addressing Modes“, „D3D10_BLEND“, „D3D10_BLEND_OP“, „D3D10_FILTER“, „Viewports and Clipping“.
//! Grenzen (KI-PE-077): nur Dreieckslisten und -streifen, keine Tiefen- und Schablonenprüfung, Texturen
//! ohne verkleinerte Ebenen; ob vergrößert oder verkleinert wird, entscheidet deshalb nicht über den Filter.

use super::shader::{Bindings, Blend, Reg, Shader, State, N, ZERO};
use super::surface::{is_bgr, Surface, A8_UNORM, B8G8R8X8_UNORM, R8_UNORM};
use std::sync::Arc;

type Lanes = [u32; N];

// ---- Texturen lesen --------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub struct Sampler {
    pub linear: bool,
    /// D3D10_TEXTURE_ADDRESS_MODE für u und v
    pub address: [u32; 2],
    pub border: [f32; 4],
}
impl Default for Sampler {
    /// Ohne gebundenen Zustand gilt die Vorgabe: linear, am Rand festhalten
    fn default() -> Sampler {
        Sampler { linear: true, address: [3, 3], border: [1.0; 4] }
    }
}
/// Eine Textur, wie ein Shader sie sieht
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub surface: &'a Surface,
}

const ONE: f32 = 1.0 / 255.0;
impl View<'_> {
    pub fn size(&self) -> (u32, u32) {
        (self.surface.w, self.surface.h)
    }
    /// Texel als RGBA; (x, y) liegt in der Fläche.
    #[inline(always)]
    fn texel(&self, x: usize, y: usize) -> [f32; 4] {
        let s = self.surface;
        match s.format {
            A8_UNORM => [0.0, 0.0, 0.0, s.bytes()[y * s.pitch + x] as f32 * ONE],
            R8_UNORM => [s.bytes()[y * s.pitch + x] as f32 * ONE, 0.0, 0.0, 1.0],
            _ => {
                let [a, b, c, d] = s.words()[y * s.w as usize + x].to_le_bytes().map(|v| v as f32 * ONE);
                match () {
                    _ if s.format == B8G8R8X8_UNORM => [c, b, a, 1.0],
                    _ if is_bgr(s.format) => [c, b, a, d],
                    _ => [a, b, c, d],
                }
            }
        }
    }
    /// Befehl „ld“: ganzzahlige Lage, außerhalb 0
    pub fn load(&self, x: &Lanes, y: &Lanes, offset: [i32; 2], active: u64) -> Reg {
        let mut out = ZERO;
        for l in (0..N).filter(|l| active >> l & 1 != 0) {
            let (x, y) = ((x[l] as i32).wrapping_add(offset[0]), (y[l] as i32).wrapping_add(offset[1]));
            if (0..self.surface.w as i32).contains(&x) && (0..self.surface.h as i32).contains(&y) {
                for (c, v) in self.texel(x as usize, y as usize).into_iter().enumerate() {
                    out[c][l] = v.to_bits();
                }
            }
        }
        out
    }
    pub fn sample(&self, s: &Sampler, u: &[f32; N], v: &[f32; N], offset: [i32; 2], active: u64) -> Reg {
        let (w, h) = (self.surface.w as i32, self.surface.h as i32);
        let at = |x: i32, y: i32| match (wrap(x, w, s.address[0]), wrap(y, h, s.address[1])) {
            (Some(x), Some(y)) => self.texel(x, y),
            _ => s.border,
        };
        let mut out = ZERO;
        for l in (0..N).filter(|l| active >> l & 1 != 0) {
            let (x, y) = (u[l] * w as f32 + offset[0] as f32, v[l] * h as f32 + offset[1] as f32);
            let c = if s.linear {
                let (x, y) = (x - 0.5, y - 0.5);
                let (fx, fy) = (x - x.floor(), y - y.floor());
                let (x, y) = (x.floor() as i32, y.floor() as i32);
                if fx == 0.0 && fy == 0.0 {
                    at(x, y)
                } else {
                    let (a, b) = (at(x, y), at(x.saturating_add(1), y));
                    let (c, d) = (at(x, y.saturating_add(1)), at(x.saturating_add(1), y.saturating_add(1)));
                    std::array::from_fn(|i| (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy)
                }
            } else {
                at(x.floor() as i32, y.floor() as i32)
            };
            for (i, v) in c.into_iter().enumerate() {
                out[i][l] = v.to_bits();
            }
        }
        out
    }
}
/// Adressierung am Rand: WRAP 1, MIRROR 2, CLAMP 3, BORDER 4, MIRROR_ONCE 5; `None`: Randfarbe
#[inline(always)]
fn wrap(x: i32, n: i32, mode: u32) -> Option<usize> {
    let x = match mode {
        1 => x.rem_euclid(n),
        2 => {
            let x = x.rem_euclid(2 * n);
            if x < n {
                x
            } else {
                2 * n - 1 - x
            }
        }
        4 if !(0..n).contains(&x) => return None,
        5 => (if x < 0 { !x } else { x }).min(n - 1),
        _ => x.clamp(0, n - 1),
    };
    Some(x as usize)
}

// ---- Zustand ---------------------------------------------------------------------------------------------

/// Mischen eines Ziels (D3D10_RENDER_TARGET_BLEND_DESC1)
#[derive(Clone, Copy)]
pub struct Mix {
    pub on: bool,
    /// Quelle, Ziel, Verknüpfung für Farbe und danach für Alpha
    pub color: [u32; 3],
    pub alpha: [u32; 3],
    pub mask: u8,
}
impl Default for Mix {
    fn default() -> Mix {
        Mix { on: false, color: [2, 1, 1], alpha: [2, 1, 1], mask: 15 }
    }
}
/// Eine Eigenschaft einer Ecke: Eingangsregister, Pufferplatz, Versatz, DXGI-Format, je Instanz
#[derive(Clone, Copy)]
pub struct Element {
    pub register: usize,
    pub slot: usize,
    pub offset: usize,
    pub format: u32,
    /// 0: je Ecke; sonst alle so viele Instanzen ein neuer Wert
    pub step: Option<u32>,
}
/// Lage eines Eckenpuffers
#[derive(Clone, Copy)]
pub struct Stream<'a> {
    pub data: &'a [u32],
    pub stride: usize,
    pub offset: usize,
}
pub struct Stage<'a> {
    pub shader: &'a Shader,
    pub bindings: Bindings<'a>,
}
/// Alles, was ein Zeichenaufruf braucht
pub struct Draw<'a> {
    pub vertex: Stage<'a>,
    pub pixel: Option<Stage<'a>>,
    pub elements: &'a [Element],
    pub streams: &'a [Option<Stream<'a>>],
    pub targets: Vec<Option<Arc<Surface>>>,
    pub mix: [Mix; 8],
    pub factor: [f32; 4],
    pub strip: bool,
    /// D3D10_CULL_MODE: NONE 1, FRONT 2, BACK 3
    pub cull: u32,
    pub front_ccw: bool,
    /// x, y, Breite, Höhe, kleinste und größte Tiefe
    pub viewport: [f32; 6],
    pub scissor: Option<[i32; 4]>,
}

/// Byte einer DXGI-Eckeneigenschaft als vier Werte; fehlende Komponenten sind (0, 0, 0, 1).
fn attribute(e: &Element, s: &Stream, i: usize) -> Option<[u32; 4]> {
    let at = s.offset + s.stride * i + e.offset;
    let byte = |k: usize| s.data.get((at + k) / 4).map(|w| (w >> (8 * ((at + k) % 4))) as u8);
    let half = |k: usize| Some(byte(2 * k)? as u16 | (byte(2 * k + 1)? as u16) << 8);
    let word = |k: usize| Some(half(2 * k)? as u32 | (half(2 * k + 1)? as u32) << 16);
    let one = 1f32.to_bits();
    let words = |n: usize, one: u32| -> Option<[u32; 4]> {
        let mut v = [0, 0, 0, one];
        for (k, v) in v.iter_mut().enumerate().take(n) {
            *v = word(k)?;
        }
        Some(v)
    };
    let unorm = |k: usize| byte(k).map(|b| (b as f32 * ONE).to_bits());
    match e.format {
        2 => words(4, one),
        6 => words(3, one),
        16 => words(2, one),
        41 => words(1, one),
        3 | 4 => words(4, 1),
        7 | 8 => words(3, 1),
        17 | 18 => words(2, 1),
        42 | 43 => words(1, 1),
        28 => Some([unorm(0)?, unorm(1)?, unorm(2)?, unorm(3)?]),
        87 => Some([unorm(2)?, unorm(1)?, unorm(0)?, unorm(3)?]),
        88 => Some([unorm(2)?, unorm(1)?, unorm(0)?, one]),
        30 => Some([byte(0)? as u32, byte(1)? as u32, byte(2)? as u32, byte(3)? as u32]),
        35 => Some([(half(0)? as f32 / 65535.0).to_bits(), (half(1)? as f32 / 65535.0).to_bits(), 0, one]),
        37 => {
            let snorm = |v: u16| (v as i16 as f32 / 32767.0).max(-1.0).to_bits();
            Some([snorm(half(0)?), snorm(half(1)?), 0, one])
        }
        _ => None,
    }
}
/// Größe einer Eckeneigenschaft in Byte; `None`: Format, das es hier nicht gibt
pub fn attribute_size(format: u32) -> Option<usize> {
    Some(match format {
        2..=4 => 16,
        6..=8 => 12,
        16..=18 => 8,
        28 | 30 | 35 | 37 | 41..=43 | 87 | 88 => 4,
        _ => return None,
    })
}

#[derive(Clone)]
struct Vertex {
    /// Ausgangsregister des Vertexshaders
    regs: Vec<[f32; 4]>,
    pos: [f32; 4],
}

const NAME_POSITION: u32 = 1;
const NAME_VERTEX_ID: u32 = 6;
const NAME_INSTANCE_ID: u32 = 8;
const NAME_FRONT_FACE: u32 = 9;

impl Draw<'_> {
    /// Zeichnet die Ecken mit den Nummern `indices` in den Instanzen `instances`.
    pub fn run(&self, indices: &[u32], instances: std::ops::Range<u32>, first_instance: u32) {
        let Some((w, h)) = self.targets.iter().flatten().map(|t| (t.w, t.h)).reduce(|a, b| (a.0.min(b.0), a.1.min(b.1))) else { return };
        let v = self.viewport;
        let mut clip = [v[0].max(0.0) as i32, v[1].max(0.0) as i32, (v[0] + v[2]).ceil() as i32, (v[1] + v[3]).ceil() as i32];
        if let Some(s) = self.scissor {
            clip = [clip[0].max(s[0]), clip[1].max(s[1]), clip[2].min(s[2]), clip[3].min(s[3])];
        }
        let clip = [clip[0].max(0), clip[1].max(0), clip[2].min(w as i32), clip[3].min(h as i32)];
        if clip[0] >= clip[2] || clip[1] >= clip[3] {
            return;
        }
        let mut state = self.pixel.as_ref().map(|p| State::new(p.shader));
        for i in instances {
            let v = self.vertices(indices, i, first_instance);
            let n = if self.strip { v.len().saturating_sub(2) } else { v.len() / 3 };
            for t in 0..n {
                // Im Streifen dreht jedes zweite Dreieck die Reihenfolge um.
                let (a, b, c) = match self.strip {
                    false => (3 * t, 3 * t + 1, 3 * t + 2),
                    true if t % 2 == 0 => (t, t + 1, t + 2),
                    true => (t, t + 2, t + 1),
                };
                self.clipped([&v[a], &v[b], &v[c]], clip, state.as_mut());
            }
        }
    }

    fn vertices(&self, indices: &[u32], instance: u32, first_instance: u32) -> Vec<Vertex> {
        let s = self.vertex.shader;
        let mut state = State::new(s);
        let position = s.outputs.iter().find(|o| o.system == NAME_POSITION).map(|o| o.register);
        let mut out = Vec::with_capacity(indices.len());
        for batch in indices.chunks(N) {
            for e in self.elements {
                let Some(Some(stream)) = self.streams.get(e.slot) else { continue };
                for (l, &i) in batch.iter().enumerate() {
                    let i = match e.step {
                        None => i,
                        Some(step) => first_instance + instance.checked_div(step).unwrap_or(0),
                    };
                    let v = attribute(e, stream, i as usize).unwrap_or_default();
                    for c in 0..4 {
                        state.inputs[e.register][c][l] = v[c];
                    }
                }
            }
            for i in &s.inputs {
                let value = |l: usize| match i.system {
                    NAME_VERTEX_ID => Some(batch[l]),
                    NAME_INSTANCE_ID => Some(instance),
                    _ => None,
                };
                if i.system != 0 {
                    for l in 0..batch.len() {
                        if let (Some(v), Some(r)) = (value(l), state.inputs.get_mut(i.register)) {
                            r[i.mask.trailing_zeros() as usize & 3][l] = v;
                        }
                    }
                }
            }
            let active = if batch.len() == N { u64::MAX } else { (1 << batch.len()) - 1 };
            state.run(s, &self.vertex.bindings, active);
            for l in 0..batch.len() {
                let regs: Vec<[f32; 4]> = state.outputs.iter().map(|r| std::array::from_fn(|c| f32::from_bits(r[c][l]))).collect();
                let pos = position.and_then(|p| regs.get(p).copied()).unwrap_or_default();
                out.push(Vertex { regs, pos });
            }
        }
        out
    }

    /// Dreieck an der Ebene vor dem Auge beschneiden und die Teile zeichnen
    fn clipped(&self, t: [&Vertex; 3], clip: [i32; 4], mut state: Option<&mut State>) {
        const NEAR: f32 = 1e-6;
        if t.iter().any(|v| v.pos.iter().any(|x| !x.is_finite())) {
            return;
        }
        if t.iter().all(|v| v.pos[3] > NEAR) {
            self.triangle(t, t[0], clip, state);
            return;
        }
        let mut poly: Vec<Vertex> = Vec::new();
        for i in 0..3 {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            let (da, db) = (a.pos[3] - NEAR, b.pos[3] - NEAR);
            if da > 0.0 {
                poly.push(a.clone());
            }
            if (da > 0.0) != (db > 0.0) {
                let k = da / (da - db);
                let mix = |a: &[f32; 4], b: &[f32; 4]| std::array::from_fn(|c| a[c] + (b[c] - a[c]) * k);
                poly.push(Vertex { regs: a.regs.iter().zip(&b.regs).map(|(a, b)| mix(a, b)).collect(), pos: mix(&a.pos, &b.pos) });
            }
        }
        for i in 1..poly.len().saturating_sub(1) {
            self.triangle([&poly[0], &poly[i], &poly[i + 1]], t[0], clip, state.as_deref_mut());
        }
    }

    /// `first` liefert die Werte der Eingänge, die nicht verlaufen.
    fn triangle(&self, t: [&Vertex; 3], first: &Vertex, clip: [i32; 4], state: Option<&mut State>) {
        let vp = self.viewport;
        // Bildpunkte mit 8 Bit hinter dem Komma, wie es die Rasterregeln vorschreiben
        const SUB: f64 = 256.0;
        let mut p: [(i64, i64); 3] = t.map(|v| {
            let (x, y) = (v.pos[0] / v.pos[3], v.pos[1] / v.pos[3]);
            let (x, y) = (vp[0] + (x + 1.0) * 0.5 * vp[2], vp[1] + (1.0 - y) * 0.5 * vp[3]);
            let fix = |v: f32| (v as f64 * SUB).round().clamp(-1e9, 1e9) as i64;
            (fix(x), fix(y))
        });
        let cross = |a: (i64, i64), b: (i64, i64), c: (i64, i64)| (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
        let mut area = cross(p[0], p[1], p[2]);
        if area == 0 {
            return;
        }
        // y zeigt nach unten: positive Fläche heißt im Uhrzeigersinn
        let front = (area > 0) != self.front_ccw;
        if (self.cull == 2 && front) || (self.cull == 3 && !front) {
            return;
        }
        let mut order = [0, 1, 2];
        if area < 0 {
            p.swap(1, 2);
            order.swap(1, 2);
            area = -area;
        }
        let (Some(pixel), Some(state)) = (&self.pixel, state) else { return };
        let v = order.map(|i| t[i]);
        let bound = |f: fn(i64, i64) -> i64, g: fn(&(i64, i64)) -> i64| f(f(g(&p[0]), g(&p[1])), g(&p[2]));
        let (left, top) = (bound(i64::min, |p| p.0) >> 8, bound(i64::min, |p| p.1) >> 8);
        let (right, bottom) = ((bound(i64::max, |p| p.0) + 255) >> 8, (bound(i64::max, |p| p.1) + 255) >> 8);
        let (left, top) = (left.max(clip[0] as i64), top.max(clip[1] as i64));
        let (right, bottom) = (right.min(clip[2] as i64), bottom.min(clip[3] as i64));
        // Kanten: Wert > 0 liegt innen; auf der Kante zählen nur obere und linke
        let edge = |a: (i64, i64), b: (i64, i64)| {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let inclusive = dy < 0 || (dy == 0 && dx > 0);
            (-dy, dx, dy * a.0 - dx * a.1, if inclusive { 0 } else { 1 })
        };
        let edges = [edge(p[1], p[2]), edge(p[2], p[0]), edge(p[0], p[1])];
        let inverse = 1.0 / area as f64;
        let rows = N / 2;
        let plan = Plan::new(self, pixel.shader, v, first, front);
        let mut y = top & !1;
        while y < bottom {
            let mut x = left & !1;
            while x < right {
                let mut cover = 0u64;
                let mut weights = [[0f32; N]; 3];
                for l in 0..N {
                    let (px, py) = (x + (l % rows) as i64, y + (l / rows) as i64);
                    let (cx, cy) = (px * 256 + 128, py * 256 + 128);
                    let mut inside = px >= left && px < right && py >= top && py < bottom;
                    for (k, e) in edges.iter().enumerate() {
                        let d = e.0 * cx + e.1 * cy + e.2;
                        inside &= d >= e.3;
                        weights[k][l] = (d as f64 * inverse) as f32;
                    }
                    cover |= (inside as u64) << l;
                }
                if cover != 0 {
                    plan.inputs(state, &weights, x as f32, y as f32);
                    // Alle Spuren rechnen, damit Ableitungen am Rand stimmen; geschrieben wird nur die Deckung.
                    let kept = state.run(pixel.shader, &pixel.bindings, u64::MAX) & cover;
                    if kept != 0 {
                        self.output(pixel.shader, state, kept, x as usize, y as usize);
                    }
                }
                x += rows as i64;
            }
            y += 2;
        }
    }

    fn output(&self, shader: &Shader, state: &State, kept: u64, x: usize, y: usize) {
        for (n, target) in self.targets.iter().enumerate() {
            let Some(s) = target else { continue };
            let Some(o) = shader.outputs.iter().find(|o| o.name == "SV_TARGET" && o.index as usize == n) else { continue };
            let (reg, m) = (&state.outputs[o.register], &self.mix[n]);
            let view = View { surface: s };
            for l in (0..N).filter(|l| kept >> l & 1 != 0) {
                let (px, py) = (x + l % (N / 2), y + l / (N / 2));
                let mut c: [f32; 4] = std::array::from_fn(|c| f32::from_bits(reg[c][l]));
                let whole = m.mask & 15 == 15;
                if m.on || !whole {
                    let d = view.texel(px, py);
                    let c0 = c;
                    if m.on {
                        c = mix(m, &c0, &d, &self.factor);
                    }
                    if !whole {
                        c = std::array::from_fn(|i| if m.mask >> i & 1 != 0 { c[i] } else { d[i] });
                    }
                }
                store(s, px, py, c);
            }
        }
    }
}
/// Farbe in das Format der Fläche wandeln und schreiben
#[inline(always)]
fn store(s: &Surface, x: usize, y: usize, c: [f32; 4]) {
    // max vor min: NaN wird 0
    #[allow(clippy::manual_clamp)]
    let [r, g, b, a] = c.map(|v| (v.max(0.0).min(1.0) * 255.0 + 0.5) as u8);
    match s.format {
        A8_UNORM => s.bytes()[y * s.pitch + x] = a,
        R8_UNORM => s.bytes()[y * s.pitch + x] = r,
        f => s.words()[y * s.w as usize + x] = u32::from_le_bytes(if is_bgr(f) { [b, g, r, a] } else { [r, g, b, a] }),
    }
}
pub fn mix(m: &Mix, s: &[f32; 4], d: &[f32; 4], factor: &[f32; 4]) -> [f32; 4] {
    let s = s.map(|v| v.clamp(0.0, 1.0));
    // D3D10_BLEND
    let weight = |kind: u32, c: usize| match kind {
        1 => 0.0,
        2 => 1.0,
        3 => s[c],
        4 => 1.0 - s[c],
        5 => s[3],
        6 => 1.0 - s[3],
        7 => d[3],
        8 => 1.0 - d[3],
        9 => d[c],
        10 => 1.0 - d[c],
        11 if c == 3 => 1.0,
        11 => s[3].min(1.0 - d[3]),
        14 => factor[c],
        15 => 1.0 - factor[c],
        _ => 1.0,
    };
    std::array::from_fn(|c| {
        let [a, b, op] = if c == 3 { m.alpha } else { m.color };
        let (x, y) = (s[c] * weight(a, c), d[c] * weight(b, c));
        match op {
            2 => x - y,
            3 => y - x,
            4 => s[c].min(d[c]),
            5 => s[c].max(d[c]),
            _ => x + y,
        }
    })
}

/// Woher ein Eingangsregister des Pixelshaders seine Werte bekommt
struct Plan {
    /// Kehrwerte von w an den Ecken
    iw: [f32; 3],
    z: [f32; 3],
    regs: Vec<Source>,
}
enum Source {
    /// Register, beschriebene Komponenten, Verlauf, Werte an den Ecken
    Values(usize, u8, Blend, [[f32; 4]; 3]),
    Position(usize),
    Constant(usize, u8, [u32; 4]),
}
impl Plan {
    fn new(d: &Draw, p: &Shader, v: [&Vertex; 3], first: &Vertex, front: bool) -> Plan {
        let outputs = &d.vertex.shader.outputs;
        let (near, far) = (d.viewport[4], d.viewport[5]);
        let iw = v.map(|v| 1.0 / v.pos[3]);
        let z = std::array::from_fn(|i| near + v[i].pos[2] * iw[i] * (far - near));
        let mut regs = Vec::new();
        for i in p.inputs.iter().filter(|i| i.register < p.in_regs) {
            if i.system == NAME_POSITION {
                regs.push(Source::Position(i.register));
            } else if i.system == NAME_FRONT_FACE {
                regs.push(Source::Constant(i.register, i.mask, [if front { u32::MAX } else { 0 }; 4]));
            } else if let Some(o) = outputs.iter().find(|o| o.name == i.name && o.index == i.index && o.register < d.vertex.shader.out_regs)
            {
                let blend = p.blend[i.register];
                regs.push(match blend {
                    Blend::Constant => Source::Constant(i.register, i.mask, first.regs[o.register].map(f32::to_bits)),
                    _ => Source::Values(i.register, i.mask, blend, v.map(|v| v.regs[o.register])),
                });
            }
        }
        Plan { iw, z, regs }
    }
    fn inputs(&self, state: &mut State, w: &[[f32; N]; 3], x: f32, y: f32) {
        let rows = N / 2;
        let mut denominator = [0f32; N];
        for l in 0..N {
            denominator[l] = w[0][l] * self.iw[0] + w[1][l] * self.iw[1] + w[2][l] * self.iw[2];
        }
        for r in &self.regs {
            match r {
                Source::Constant(r, mask, v) => {
                    for c in (0..4).filter(|c| mask >> c & 1 != 0) {
                        state.inputs[*r][c] = [v[c]; N];
                    }
                }
                Source::Position(r) => {
                    let r = &mut state.inputs[*r];
                    for l in 0..N {
                        r[0][l] = (x + (l % rows) as f32 + 0.5).to_bits();
                        r[1][l] = (y + (l / rows) as f32 + 0.5).to_bits();
                        r[2][l] = (w[0][l] * self.z[0] + w[1][l] * self.z[1] + w[2][l] * self.z[2]).to_bits();
                        r[3][l] = denominator[l].to_bits();
                    }
                }
                Source::Values(r, mask, blend, v) => {
                    // Mehrere Eingänge teilen sich ein Register, deshalb nur die eigenen Komponenten
                    let flat = *blend == Blend::Screen || self.iw[0] == self.iw[1] && self.iw[1] == self.iw[2];
                    for c in (0..4).filter(|c| mask >> c & 1 != 0) {
                        let to = &mut state.inputs[*r][c];
                        if flat {
                            for l in 0..N {
                                to[l] = (w[0][l] * v[0][c] + w[1][l] * v[1][c] + w[2][l] * v[2][c]).to_bits();
                            }
                        } else {
                            let k = [v[0][c] * self.iw[0], v[1][c] * self.iw[1], v[2][c] * self.iw[2]];
                            for l in 0..N {
                                to[l] = ((w[0][l] * k[0] + w[1][l] * k[1] + w[2][l] * k[2]) / denominator[l]).to_bits();
                            }
                        }
                    }
                }
            }
        }
    }
}
