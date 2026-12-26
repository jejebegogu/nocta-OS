//! Pinsel, Stifte, Umrisse und Bildfarben von GDI+.
//!
//! Quellen: Microsoft-Dokumentation „Brush Functions (GDI+)“, „LinearGradientBrush“, „TextureBrush“, „HatchStyle“,
//! „Pen Functions (GDI+)“, „DashStyle“, „LineJoin“, „ImageAttributes Functions (GDI+)“, „ColorMatrix“, „WrapMode“.
//! Verläufe rechnen in nicht vormultiplizierten Farben. Von den Schraffuren gibt es die sechs einfachen und die
//! Prozentmuster; andere lehnt GdipCreateHatchBrush ab (KI-PE-030).

use super::*;

// ---- Pinsel ------------------------------------------------------------------------------------------------

const WRAP_CLAMP: i32 = 4;

#[derive(Clone)]
pub(super) enum Brush {
    Solid(u32),
    /// (HatchStyle, Vordergrund, Hintergrund)
    Hatch(i32, u32, u32),
    Line(Line),
    Texture(Texture),
}
/// Verlauf: `t = a·x + b·y + c` läuft von 0 (Anfang) bis 1 (Ende)
#[derive(Clone)]
pub(super) struct Line {
    ramp: [f32; 3],
    ends: [u32; 2],
    /// Farben an ihren Stellen, aufsteigend; ersetzt `ends`
    preset: Vec<(f32, u32)>,
    /// Anteile der Endfarbe an ihren Stellen, aufsteigend
    blend: Vec<(f32, f32)>,
    wrap: i32,
    gamma: bool,
    transform: Matrix,
}
#[derive(Clone)]
pub(super) struct Texture {
    w: i32,
    h: i32,
    px: std::sync::Arc<Vec<u32>>,
    wrap: i32,
    transform: Matrix,
}
type Painter = Box<dyn Fn(i32, i32) -> u32>;

impl Brush {
    /// Farbe an einem Pixel des Ziels
    pub fn painter(&self, v: &View) -> Painter {
        let half = 0.5 - v.centre();
        let place = |m: &Matrix| m.then(&v.device()).invert();
        match self.clone() {
            Brush::Solid(c) => Box::new(move |_, _| c),
            // Schraffuren hängen am Ziel, nicht an der Welt
            Brush::Hatch(style, fore, back) => Box::new(move |x, y| if hatched(style, x, y) == Some(true) { fore } else { back }),
            Brush::Line(l) => match place(&l.transform) {
                Some(m) => Box::new(move |x, y| l.color(m.map((x as f32 + half, y as f32 + half)))),
                None => Box::new(|_, _| 0),
            },
            Brush::Texture(t) => match place(&t.transform) {
                Some(m) => Box::new(move |x, y| {
                    // Pixelmitte: ohne Abbildung trifft jedes Pixel genau eines der Vorlage
                    let p = m.map((x as f32 + 0.5, y as f32 + 0.5));
                    let at = (wrapped(p.0.floor() as i32, t.w, t.wrap, 1), wrapped(p.1.floor() as i32, t.h, t.wrap, 2));
                    match at {
                        (Some(x), Some(y)) => t.px[(y * t.w + x) as usize],
                        _ => 0,
                    }
                }),
                None => Box::new(|_, _| 0),
            },
        }
    }
    /// Farbe für alles, was nur eine kennt
    fn single(&self) -> Option<u32> {
        match self {
            Brush::Solid(c) => Some(*c),
            _ => None,
        }
    }
    /// BrushType und (für Stifte) PenType: beide zählen gleich
    fn kind(&self) -> i32 {
        match self {
            Brush::Solid(_) => 0,
            Brush::Hatch(..) => 1,
            Brush::Texture(_) => 2,
            Brush::Line(_) => 4,
        }
    }
}
/// Stelle in einer Kachel der Länge `n`; `flip` ist das Bit für diese Achse (WrapMode). Außerhalb bei Clamp: nichts
pub(super) fn wrapped(i: i32, n: i32, wrap: i32, flip: i32) -> Option<i32> {
    if wrap == WRAP_CLAMP {
        return (0..n).contains(&i).then_some(i);
    }
    let at = i.rem_euclid(n);
    Some(if wrap & flip != 0 && i.div_euclid(n) % 2 != 0 { n - 1 - at } else { at })
}
/// Gehört das Pixel zum Vordergrund der Schraffur? `None`: Muster gibt es noch nicht
fn hatched(style: i32, x: i32, y: i32) -> Option<bool> {
    let (x, y) = (x.rem_euclid(8), y.rem_euclid(8));
    // Geordnetes Raster (Bayer) für die Prozentmuster
    const ORDER: [[i32; 8]; 8] = [
        [0, 32, 8, 40, 2, 34, 10, 42],
        [48, 16, 56, 24, 50, 18, 58, 26],
        [12, 44, 4, 36, 14, 46, 6, 38],
        [60, 28, 52, 20, 62, 30, 54, 22],
        [3, 35, 11, 43, 1, 33, 9, 41],
        [51, 19, 59, 27, 49, 17, 57, 25],
        [15, 47, 7, 39, 13, 45, 5, 37],
        [63, 31, 55, 23, 61, 29, 53, 21],
    ];
    const PERCENT: [i32; 12] = [5, 10, 20, 25, 30, 40, 50, 60, 70, 75, 80, 90];
    Some(match style {
        0 => y == 0,               // Horizontal
        1 => x == 0,               // Vertical
        2 => x == y,               // ForwardDiagonal
        3 => x + y == 7,           // BackwardDiagonal
        4 => x == 0 || y == 0,     // Cross
        5 => x == y || x + y == 7, // DiagonalCross
        6..=17 => ORDER[y as usize][x as usize] * 100 < PERCENT[style as usize - 6] * 64,
        _ => return None,
    })
}
fn lerp(a: u32, b: u32, t: f32, gamma: bool) -> u32 {
    let ch = |k: u32| {
        let (p, q) = (((a >> k) & 0xFF) as f32, ((b >> k) & 0xFF) as f32);
        let v = if gamma && k != 24 {
            let up = |v: f32| (v / 255.0).powf(2.2);
            (up(p) + (up(q) - up(p)) * t).powf(1.0 / 2.2) * 255.0
        } else {
            p + (q - p) * t
        };
        (v.round().clamp(0.0, 255.0) as u32) << k
    };
    ch(24) | ch(16) | ch(8) | ch(0)
}
/// Nachbarn von `t` in aufsteigenden Stellen und der Anteil dazwischen
fn between<T: Copy>(v: &[(f32, T)], t: f32) -> (T, T, f32) {
    let k = v.partition_point(|s| s.0 <= t).clamp(1, v.len() - 1);
    let (a, b) = (v[k - 1], v[k]);
    let part = if b.0 > a.0 { ((t - a.0) / (b.0 - a.0)).clamp(0.0, 1.0) } else { 1.0 };
    (a.1, b.1, part)
}
impl Line {
    fn color(&self, p: (f32, f32)) -> u32 {
        let t = self.ramp[0] * p.0 + self.ramp[1] * p.1 + self.ramp[2];
        // Quer zum Verlauf ist er gleich, deshalb spiegelt nur TileFlipX (und XY)
        let back = self.wrap & 1 != 0 && t.floor().rem_euclid(2.0) == 1.0;
        let t = t - t.floor();
        let t = if back { 1.0 - t } else { t };
        if self.preset.len() > 1 {
            let (a, b, part) = between(&self.preset, t);
            return lerp(a, b, part, self.gamma);
        }
        let part = if self.blend.len() > 1 {
            let (a, b, k) = between(&self.blend, t);
            a + (b - a) * k
        } else {
            t
        };
        lerp(self.ends[0], self.ends[1], part, self.gamma)
    }
}

pub(super) fn brush_of(b: usize) -> Option<Brush> {
    with(|t| match t.objs.get(&b) {
        Some(Obj::Brush(b)) => Some(b.clone()),
        _ => None,
    })
}
fn set_brush(b: usize, f: impl FnOnce(&mut Brush) -> bool) -> u32 {
    with(|t| match t.objs.get_mut(&b) {
        Some(Obj::Brush(b)) => {
            if f(b) {
                OK
            } else {
                INVALID_PARAMETER
            }
        }
        _ => INVALID_PARAMETER,
    })
}
fn set_line(b: usize, f: impl FnOnce(&mut Line) -> bool) -> u32 {
    set_brush(b, |b| match b {
        Brush::Line(l) => f(l),
        _ => false,
    })
}
fn set_texture(b: usize, f: impl FnOnce(&mut Texture)) -> u32 {
    set_brush(b, |b| match b {
        Brush::Texture(t) => {
            f(t);
            true
        }
        _ => false,
    })
}
unsafe extern "win64" fn GdipCreateSolidFill(argb: u32, outp: *mut u8) -> u32 {
    out(outp, add(Obj::Brush(Brush::Solid(argb))))
}
extern "win64" fn GdipSetSolidFillColor(b: usize, argb: u32) -> u32 {
    set_brush(b, |b| match b {
        Brush::Solid(c) => {
            *c = argb;
            true
        }
        _ => false,
    })
}
unsafe extern "win64" fn GdipGetSolidFillColor(b: usize, to: *mut u32) -> u32 {
    give(to, brush_of(b).and_then(|b| b.single()))
}
unsafe extern "win64" fn GdipGetBrushType(b: usize, to: *mut i32) -> u32 {
    give(to, brush_of(b).map(|b| b.kind()))
}
unsafe extern "win64" fn GdipCloneBrush(b: usize, outp: *mut u8) -> u32 {
    match brush_of(b) {
        Some(b) => out(outp, add(Obj::Brush(b))),
        None => INVALID_PARAMETER,
    }
}
extern "win64" fn GdipDeleteBrush(b: usize) -> u32 {
    remove(b, |o| matches!(o, Obj::Brush(_)))
}
unsafe extern "win64" fn GdipCreateHatchBrush(style: i32, fore: u32, back: u32, outp: *mut u8) -> u32 {
    if !(0..=52).contains(&style) {
        return INVALID_PARAMETER;
    }
    if hatched(style, 0, 0).is_none() {
        eprintln!("nocta-pe: GDI+: Schraffur {style} gibt es noch nicht (KI-PE-030)");
        return NOT_IMPLEMENTED;
    }
    out(outp, add(Obj::Brush(Brush::Hatch(style, fore, back))))
}

/// Verläufe kennen kein WrapModeClamp
fn new_line(ramp: [f32; 3], ends: [u32; 2], wrap: i32) -> Option<Brush> {
    ((0..WRAP_CLAMP).contains(&wrap) && ramp.iter().all(|v| v.is_finite())).then_some(Brush::Line(Line {
        ramp,
        ends,
        preset: Vec::new(),
        blend: Vec::new(),
        wrap,
        gamma: false,
        transform: Matrix::IDENTITY,
    }))
}
unsafe fn give_brush(b: Option<Brush>, outp: *mut u8) -> u32 {
    match b {
        Some(b) if !outp.is_null() => out(outp, add(Obj::Brush(b))),
        _ => INVALID_PARAMETER,
    }
}
unsafe extern "win64" fn GdipCreateLineBrush(p: *const [f32; 2], q: *const [f32; 2], a: u32, b: u32, wrap: i32, outp: *mut u8) -> u32 {
    if p.is_null() || q.is_null() {
        return INVALID_PARAMETER;
    }
    let ([x, y], [x2, y2]) = (p.read_unaligned(), q.read_unaligned());
    let (dx, dy) = (x2 - x, y2 - y);
    let len = dx * dx + dy * dy;
    if len == 0.0 {
        return INVALID_PARAMETER;
    }
    let (kx, ky) = (dx / len, dy / len);
    give_brush(new_line([kx, ky, -(kx * x + ky * y)], [a, b], wrap), outp)
}
unsafe extern "win64" fn GdipCreateLineBrushI(p: *const [i32; 2], q: *const [i32; 2], a: u32, b: u32, wrap: i32, outp: *mut u8) -> u32 {
    if p.is_null() || q.is_null() {
        return INVALID_PARAMETER;
    }
    let (p, q) = (p.read_unaligned().map(|v| v as f32), q.read_unaligned().map(|v| v as f32));
    GdipCreateLineBrush(&p, &q, a, b, wrap, outp)
}
/// Verlauf quer durch ein Rechteck. Skalierbare Winkel gelten für das Quadrat, aus dem das Rechteck durch Strecken
/// entsteht: Bei 45° läuft der Verlauf dann genau von Ecke zu Ecke.
fn across(r: [f32; 4], degrees: f32, scalable: bool) -> Option<[f32; 3]> {
    let [x, y, w, h] = r;
    if w == 0.0 || h == 0.0 {
        return None;
    }
    let (s, c) = degrees.to_radians().sin_cos();
    let (kx, ky) = if scalable { (c / w, s / h) } else { (c, s) };
    let reach = (kx * w).abs() + (ky * h).abs();
    let (kx, ky) = (kx / reach, ky / reach);
    Some([kx, ky, 0.5 - kx * (x + w / 2.0) - ky * (y + h / 2.0)])
}
unsafe extern "win64" fn GdipCreateLineBrushFromRectWithAngle(
    r: *const [f32; 4],
    a: u32,
    b: u32,
    degrees: f32,
    scalable: i32,
    wrap: i32,
    outp: *mut u8,
) -> u32 {
    if r.is_null() {
        return INVALID_PARAMETER;
    }
    give_brush(across(r.read_unaligned(), degrees, scalable != 0).and_then(|l| new_line(l, [a, b], wrap)), outp)
}
unsafe extern "win64" fn GdipCreateLineBrushFromRectWithAngleI(
    r: *const [i32; 4],
    a: u32,
    b: u32,
    degrees: f32,
    scalable: i32,
    wrap: i32,
    outp: *mut u8,
) -> u32 {
    if r.is_null() {
        return INVALID_PARAMETER;
    }
    let r = r.read_unaligned().map(|v| v as f32);
    GdipCreateLineBrushFromRectWithAngle(&r, a, b, degrees, scalable, wrap, outp)
}
/// LinearGradientMode: waagerecht, senkrecht, nach rechts unten, nach links unten
unsafe extern "win64" fn GdipCreateLineBrushFromRect(r: *const [f32; 4], a: u32, b: u32, mode: i32, wrap: i32, outp: *mut u8) -> u32 {
    let degrees = match mode {
        0 => 0.0,
        1 => 90.0,
        2 => 45.0,
        3 => 135.0,
        _ => return INVALID_PARAMETER,
    };
    GdipCreateLineBrushFromRectWithAngle(r, a, b, degrees, 1, wrap, outp)
}
unsafe extern "win64" fn GdipCreateLineBrushFromRectI(r: *const [i32; 4], a: u32, b: u32, mode: i32, wrap: i32, outp: *mut u8) -> u32 {
    if r.is_null() {
        return INVALID_PARAMETER;
    }
    let r = r.read_unaligned().map(|v| v as f32);
    GdipCreateLineBrushFromRect(&r, a, b, mode, wrap, outp)
}
/// Stellen von 0 bis 1, aufsteigend
unsafe fn stops<T: Copy>(v: *const T, at: *const f32, n: i32) -> Option<Vec<(f32, T)>> {
    if v.is_null() || at.is_null() || n < 2 {
        return None;
    }
    let s: Vec<(f32, T)> = (0..n as usize).map(|k| (at.add(k).read_unaligned(), v.add(k).read_unaligned())).collect();
    (s[0].0 == 0.0 && s[s.len() - 1].0 == 1.0 && s.windows(2).all(|w| w[0].0 <= w[1].0)).then_some(s)
}
unsafe extern "win64" fn GdipSetLinePresetBlend(b: usize, colors: *const u32, at: *const f32, n: i32) -> u32 {
    let Some(s) = stops(colors, at, n) else { return INVALID_PARAMETER };
    set_line(b, |l| {
        l.preset = s;
        l.blend.clear();
        true
    })
}
unsafe extern "win64" fn GdipSetLineBlend(b: usize, parts: *const f32, at: *const f32, n: i32) -> u32 {
    // Ein einzelner Anteil stellt den gleichmäßigen Verlauf wieder her
    let s = if n == 1 && !parts.is_null() { Vec::new() } else { stops(parts, at, n).unwrap_or(vec![(0.0, 0.0)]) };
    if s.len() == 1 {
        return INVALID_PARAMETER;
    }
    set_blend(b, s)
}
fn set_blend(b: usize, s: Vec<(f32, f32)>) -> u32 {
    set_line(b, |l| {
        l.blend = s;
        l.preset.clear();
        true
    })
}
/// Bis `focus` zur Endfarbe (zum Anteil `scale`), danach zurück zur Anfangsfarbe
extern "win64" fn GdipSetLineLinearBlend(b: usize, focus: f32, scale: f32) -> u32 {
    if !(0.0..=1.0).contains(&focus) || !(0.0..=1.0).contains(&scale) {
        return INVALID_PARAMETER;
    }
    let mut s = vec![(0.0, 0.0), (focus, scale), (1.0, 0.0)];
    if focus == 0.0 {
        s.remove(0);
    } else if focus == 1.0 {
        s.pop();
    }
    set_blend(b, s)
}
extern "win64" fn GdipSetLineWrapMode(b: usize, wrap: i32) -> u32 {
    set_line(b, |l| {
        l.wrap = wrap;
        (0..WRAP_CLAMP).contains(&wrap)
    })
}
extern "win64" fn GdipSetLineGammaCorrection(b: usize, on: i32) -> u32 {
    set_line(b, |l| {
        l.gamma = on != 0;
        true
    })
}
extern "win64" fn GdipSetLineTransform(b: usize, m: usize) -> u32 {
    let Some(m) = space::matrix(m) else { return INVALID_PARAMETER };
    set_line(b, |l| {
        l.transform = m;
        true
    })
}
extern "win64" fn GdipMultiplyLineTransform(b: usize, m: usize, order: i32) -> u32 {
    let Some(m) = space::matrix(m) else { return INVALID_PARAMETER };
    set_line(b, |l| match space::combine(l.transform, m, order) {
        Some(n) => {
            l.transform = n;
            true
        }
        None => false,
    })
}

/// Musterpinsel aus einem Ausschnitt des Bildes
unsafe fn new_texture(im: usize, r: Option<[f32; 4]>, wrap: i32, attrs: Option<Attributes>, outp: *mut u8) -> u32 {
    if outp.is_null() || !(0..=WRAP_CLAMP).contains(&wrap) {
        return INVALID_PARAMETER;
    }
    let made = img(im, |i| {
        i.pull();
        let [x, y, w, h] = r.map_or([0, 0, i.w, i.h], |r| r.map(|v| v.round() as i32));
        if x < 0 || y < 0 || w <= 0 || h <= 0 || x + w > i.w || y + h > i.h {
            return None;
        }
        let rows = (y..y + h).flat_map(|k| &i.px[(k * i.w + x) as usize..(k * i.w + x + w) as usize]);
        let px = rows.map(|&c| attrs.as_ref().map_or(c, |a| a.apply(c))).collect();
        Some(Texture { w, h, px: std::sync::Arc::new(px), wrap, transform: Matrix::IDENTITY })
    });
    match made.flatten() {
        Some(t) => out(outp, add(Obj::Brush(Brush::Texture(t)))),
        None => INVALID_PARAMETER,
    }
}
unsafe extern "win64" fn GdipCreateTexture(im: usize, wrap: i32, outp: *mut u8) -> u32 {
    new_texture(im, None, wrap, None, outp)
}
/// Ausschnitt mit Farbänderungen; die Kachelung steht in den Attributen
unsafe extern "win64" fn GdipCreateTextureIA(im: usize, attrs: usize, x: f32, y: f32, w: f32, h: f32, outp: *mut u8) -> u32 {
    let a = attributes(attrs);
    if attrs != 0 && a.is_none() {
        return INVALID_PARAMETER;
    }
    new_texture(im, Some([x, y, w, h]), a.as_ref().map_or(0, |a| a.wrap.0), a, outp)
}
unsafe extern "win64" fn GdipCreateTextureIAI(im: usize, attrs: usize, x: i32, y: i32, w: i32, h: i32, outp: *mut u8) -> u32 {
    GdipCreateTextureIA(im, attrs, x as f32, y as f32, w as f32, h as f32, outp)
}
extern "win64" fn GdipSetTextureTransform(b: usize, m: usize) -> u32 {
    let Some(m) = space::matrix(m) else { return INVALID_PARAMETER };
    set_texture(b, |t| t.transform = m)
}
extern "win64" fn GdipGetTextureTransform(b: usize, m: usize) -> u32 {
    let Some(Brush::Texture(t)) = brush_of(b) else { return INVALID_PARAMETER };
    with(|o| match o.objs.get_mut(&m) {
        Some(Obj::Matrix(m)) => {
            *m = t.transform;
            OK
        }
        _ => INVALID_PARAMETER,
    })
}
extern "win64" fn GdipSetTextureWrapMode(b: usize, wrap: i32) -> u32 {
    if !(0..=WRAP_CLAMP).contains(&wrap) {
        return INVALID_PARAMETER;
    }
    set_texture(b, |t| t.wrap = wrap)
}
unsafe extern "win64" fn GdipGetTextureWrapMode(b: usize, to: *mut i32) -> u32 {
    give(
        to,
        match brush_of(b) {
            Some(Brush::Texture(t)) => Some(t.wrap),
            _ => None,
        },
    )
}

// ---- Stifte ------------------------------------------------------------------------------------------------

/// Stift: Pinsel, Breite, Linienenden (GpLineCap), Gelenke (LineJoin) und Strichmuster in Stiftbreiten
#[derive(Clone)]
pub(super) struct Pen {
    pub brush: Brush,
    pub width: f32,
    /// Breite in Pixeln (UnitPixel) statt in Welteinheiten
    pub fixed: bool,
    pub caps: [i32; 2],
    join: i32,
    miter: f32,
    mode: i32,
    style: i32,
    dashes: Vec<f32>,
    offset: f32,
    dash_cap: i32,
}
const DASH_CUSTOM: i32 = 5;

impl Pen {
    pub fn new(brush: Brush, width: f32, fixed: bool) -> Pen {
        Pen { brush, width, fixed, caps: [0; 2], join: 0, miter: 10.0, mode: 0, style: 0, dashes: Vec::new(), offset: 0.0, dash_cap: 0 }
    }
    /// Striche und Lücken in Stiftbreiten (DashStyle)
    fn pattern(&self) -> &[f32] {
        match self.style {
            1 => &[3.0, 1.0],
            2 => &[1.0, 1.0],
            3 => &[3.0, 1.0, 1.0, 1.0],
            4 => &[3.0, 1.0, 1.0, 1.0, 1.0, 1.0],
            DASH_CUSTOM => &self.dashes,
            _ => &[],
        }
    }
    /// Fläche des Strichs entlang der Punkte
    pub fn outline(&self, pts: &[(f32, f32)], closed: bool, width: f32) -> Vec<Vec<(f32, f32)>> {
        let pattern = self.pattern();
        if pattern.is_empty() {
            let mut polys = stroke(pts, closed, width, self.join, self.miter);
            if !closed {
                polys.extend(cap_polys(pts, width, self.caps));
            }
            return polys;
        }
        let unit = width.max(1.0);
        dashed(pts, closed, &pattern.iter().map(|d| d * unit).collect::<Vec<_>>(), self.offset * unit)
            .iter()
            .flat_map(|d| stroke(d, false, width, self.join, self.miter))
            .collect()
    }
}
/// Linienzug nach einem Muster aus Strich und Lücke zerlegen
fn dashed(pts: &[(f32, f32)], closed: bool, pattern: &[f32], offset: f32) -> Vec<Vec<(f32, f32)>> {
    let total: f32 = pattern.iter().sum();
    if !(total > 0.0 && total.is_finite() && offset.is_finite()) {
        return vec![pts.to_vec()];
    }
    let (mut k, mut left) = (0, offset.rem_euclid(total));
    while left >= pattern[k] {
        left -= pattern[k];
        k = (k + 1) % pattern.len();
    }
    let mut rest = pattern[k] - left;
    let (mut done, mut run) = (Vec::new(), Vec::new());
    let ends = pts.iter().copied().chain(closed.then(|| pts[0]));
    let mut from: Option<(f32, f32)> = None;
    for to in ends {
        let Some(mut a) = from.replace(to) else {
            run.push(to);
            continue;
        };
        let mut len = (to.0 - a.0).hypot(to.1 - a.1);
        while len > rest {
            let t = rest / len;
            a = (a.0 + (to.0 - a.0) * t, a.1 + (to.1 - a.1) * t);
            len -= rest;
            if k % 2 == 0 {
                run.push(a);
                done.push(std::mem::take(&mut run));
            }
            k = (k + 1) % pattern.len();
            rest = pattern[k].max(1e-3);
            if k % 2 == 0 {
                run = vec![a];
            }
        }
        rest -= len;
        if k % 2 == 0 {
            run.push(to);
        }
    }
    if k % 2 == 0 {
        done.push(run);
    }
    done.retain(|d| d.len() > 1);
    done
}

pub(super) fn pen_of(p: usize) -> Option<Pen> {
    with(|t| match t.objs.get(&p) {
        Some(Obj::Pen(x)) => Some(x.clone()),
        _ => None,
    })
}
pub(super) fn set_pen(p: usize, f: impl FnOnce(&mut Pen)) -> u32 {
    with(|t| match t.objs.get_mut(&p) {
        Some(Obj::Pen(x)) => {
            f(x);
            OK
        }
        _ => INVALID_PARAMETER,
    })
}
unsafe fn get_pen<T>(p: usize, to: *mut T, f: impl FnOnce(&Pen) -> Option<T>) -> u32 {
    give(to, pen_of(p).and_then(|p| f(&p)))
}
/// GdipCreatePen1(ARGB, Breite, Einheit, Stift*)
unsafe extern "win64" fn GdipCreatePen1(argb: u32, width: f32, unit: i32, outp: *mut u8) -> u32 {
    new_pen(Brush::Solid(argb), width, unit, outp)
}
unsafe extern "win64" fn GdipCreatePen2(brush: usize, width: f32, unit: i32, outp: *mut u8) -> u32 {
    match brush_of(brush) {
        Some(b) => new_pen(b, width, unit, outp),
        None => INVALID_PARAMETER,
    }
}
unsafe fn new_pen(brush: Brush, width: f32, unit: i32, outp: *mut u8) -> u32 {
    // Feste Einheiten rechnen in Pixel um, UnitWorld folgt der Abbildung
    let width = width * space::unit_pixels(unit);
    out(outp, add(Obj::Pen(Pen::new(brush, width, unit != 0))))
}
unsafe extern "win64" fn GdipClonePen(p: usize, outp: *mut u8) -> u32 {
    match pen_of(p) {
        Some(p) => out(outp, add(Obj::Pen(p))),
        None => INVALID_PARAMETER,
    }
}
extern "win64" fn GdipDeletePen(p: usize) -> u32 {
    remove(p, |o| matches!(o, Obj::Pen(..)))
}
extern "win64" fn GdipSetPenColor(p: usize, argb: u32) -> u32 {
    set_pen(p, |x| x.brush = Brush::Solid(argb))
}
unsafe extern "win64" fn GdipGetPenColor(p: usize, to: *mut u32) -> u32 {
    get_pen(p, to, |x| x.brush.single())
}
extern "win64" fn GdipSetPenBrushFill(p: usize, brush: usize) -> u32 {
    brush_of(brush).map_or(INVALID_PARAMETER, |b| set_pen(p, |x| x.brush = b))
}
unsafe extern "win64" fn GdipGetPenBrushFill(p: usize, outp: *mut u8) -> u32 {
    match pen_of(p) {
        Some(p) => out(outp, add(Obj::Brush(p.brush))),
        None => INVALID_PARAMETER,
    }
}
unsafe extern "win64" fn GdipGetPenFillType(p: usize, to: *mut i32) -> u32 {
    get_pen(p, to, |x| Some(x.brush.kind()))
}
extern "win64" fn GdipSetPenWidth(p: usize, width: f32) -> u32 {
    set_pen(p, |x| x.width = width)
}
unsafe extern "win64" fn GdipGetPenWidth(p: usize, to: *mut f32) -> u32 {
    get_pen(p, to, |x| Some(x.width))
}
extern "win64" fn GdipSetPenLineJoin(p: usize, join: i32) -> u32 {
    if !(0..=3).contains(&join) {
        return INVALID_PARAMETER;
    }
    set_pen(p, |x| x.join = join)
}
unsafe extern "win64" fn GdipGetPenLineJoin(p: usize, to: *mut i32) -> u32 {
    get_pen(p, to, |x| Some(x.join))
}
extern "win64" fn GdipSetPenMiterLimit(p: usize, limit: f32) -> u32 {
    set_pen(p, |x| x.miter = limit.max(1.0))
}
unsafe extern "win64" fn GdipGetPenMiterLimit(p: usize, to: *mut f32) -> u32 {
    get_pen(p, to, |x| Some(x.miter))
}
/// Nur Mitte (0) und innen (1) sind laut Dokumentation erlaubt; innen wird noch wie Mitte gezeichnet
extern "win64" fn GdipSetPenMode(p: usize, mode: i32) -> u32 {
    if !(0..=1).contains(&mode) {
        return INVALID_PARAMETER;
    }
    if mode == 1 && first_time("GDI+-Stift innen") {
        eprintln!("nocta-pe: GDI+: Stift innerhalb der Form (PenAlignmentInset) wird mittig gezeichnet (KI-PE-030)");
    }
    set_pen(p, |x| x.mode = mode)
}
unsafe extern "win64" fn GdipGetPenMode(p: usize, to: *mut i32) -> u32 {
    get_pen(p, to, |x| Some(x.mode))
}
/// Eigenes Muster (5) nur über GdipSetPenDashArray
extern "win64" fn GdipSetPenDashStyle(p: usize, style: i32) -> u32 {
    if !(0..=DASH_CUSTOM).contains(&style) {
        return INVALID_PARAMETER;
    }
    set_pen(p, |x| x.style = style)
}
unsafe extern "win64" fn GdipGetPenDashStyle(p: usize, to: *mut i32) -> u32 {
    get_pen(p, to, |x| Some(x.style))
}
unsafe extern "win64" fn GdipSetPenDashArray(p: usize, dashes: *const f32, n: i32) -> u32 {
    if dashes.is_null() || n <= 0 {
        return INVALID_PARAMETER;
    }
    let mut v: Vec<f32> = (0..n as usize).map(|k| dashes.add(k).read_unaligned()).collect();
    if v.iter().any(|d| *d <= 0.0 || !d.is_finite()) {
        return INVALID_PARAMETER;
    }
    if v.len() % 2 == 1 {
        v.extend_from_within(..); // ungerade Zahl: Strich und Lücke tauschen beim zweiten Durchgang
    }
    set_pen(p, |x| {
        x.dashes = v;
        x.style = DASH_CUSTOM;
    })
}
extern "win64" fn GdipSetPenDashOffset(p: usize, offset: f32) -> u32 {
    set_pen(p, |x| x.offset = offset)
}
/// Enden der einzelnen Striche: gemerkt, gezeichnet werden sie flach
extern "win64" fn GdipSetPenDashCap197819(p: usize, cap: i32) -> u32 {
    set_pen(p, |x| x.dash_cap = cap)
}
unsafe extern "win64" fn GdipGetPenDashCap197819(p: usize, to: *mut i32) -> u32 {
    get_pen(p, to, |x| Some(x.dash_cap))
}
fn set_cap(p: usize, end: usize, cap: i32) -> u32 {
    if cap > 3 {
        eprintln!("nocta-pe: GDI+: Linienende {cap:#x} wird flach gezeichnet (KI-PE-030)");
    }
    set_pen(p, |x| x.caps[end] = cap)
}
extern "win64" fn GdipSetPenStartCap(p: usize, cap: i32) -> u32 {
    set_cap(p, 0, cap)
}
extern "win64" fn GdipSetPenEndCap(p: usize, cap: i32) -> u32 {
    set_cap(p, 1, cap)
}
unsafe extern "win64" fn GdipGetPenStartCap(p: usize, to: *mut i32) -> u32 {
    get_pen(p, to, |x| Some(x.caps[0]))
}
unsafe extern "win64" fn GdipGetPenEndCap(p: usize, to: *mut i32) -> u32 {
    get_pen(p, to, |x| Some(x.caps[1]))
}
extern "win64" fn GdipSetPenLineCap197819(p: usize, start: i32, end: i32, dash: i32) -> u32 {
    if set_cap(p, 0, start) != OK {
        return INVALID_PARAMETER;
    }
    set_cap(p, 1, end);
    GdipSetPenDashCap197819(p, dash)
}

// ---- Bildfarben --------------------------------------------------------------------------------------------

/// ImageAttributes: Farbänderungen beim Zeichnen und das Verhalten am Bildrand
#[derive(Clone)]
pub(super) struct Attributes {
    matrix: Option<[f32; 25]>,
    gamma: Option<f32>,
    threshold: Option<f32>,
    keys: Option<(u32, u32)>,
    remap: Vec<(u32, u32)>,
    off: bool,
    /// (WrapMode, Farbe außerhalb bei Clamp); ohne Angabe Clamp mit den Randpixeln
    pub wrap: (i32, u32),
}
impl Attributes {
    fn new() -> Attributes {
        Attributes { matrix: None, gamma: None, threshold: None, keys: None, remap: Vec::new(), off: false, wrap: (WRAP_CLAMP, 0) }
    }
    pub fn apply(&self, c: u32) -> u32 {
        if self.off {
            return c;
        }
        let c = self.remap.iter().find(|m| m.0 == c).map_or(c, |m| m.1);
        let part = |k: u32| (c >> k) & 0xFF;
        if let Some((low, high)) = self.keys {
            if [16, 8, 0].iter().all(|&k| ((low >> k) & 0xFF..=(high >> k) & 0xFF).contains(&part(k))) {
                return 0;
            }
        }
        if self.matrix.is_none() && self.gamma.is_none() && self.threshold.is_none() {
            return c;
        }
        // Zeilenvektor (R, G, B, A, 1) mal Matrix
        let mut v = [part(16), part(8), part(0), part(24)].map(|v| v as f32 / 255.0);
        if let Some(m) = &self.matrix {
            let from = [v[0], v[1], v[2], v[3], 1.0];
            v = std::array::from_fn(|col| (0..5).map(|row| from[row] * m[row * 5 + col]).sum::<f32>().clamp(0.0, 1.0));
        }
        for v in &mut v[..3] {
            if let Some(t) = self.threshold {
                *v = if *v > t { 1.0 } else { 0.0 };
            }
            if let Some(g) = self.gamma {
                *v = v.powf(g);
            }
        }
        let [r, g, b, a] = v.map(|v| (v * 255.0).round() as u32);
        a << 24 | r << 16 | g << 8 | b
    }
}
pub(super) fn attributes(a: usize) -> Option<Attributes> {
    with(|t| match t.objs.get(&a) {
        Some(Obj::Attributes(a)) => Some(a.clone()),
        _ => None,
    })
}
/// `kind` ist ColorAdjustType: Bilder folgen Default (0) und Bitmap (1), die übrigen Arten betreffen Metadateien
fn adjust(a: usize, kind: i32, f: impl FnOnce(&mut Attributes)) -> u32 {
    if !(0..=6).contains(&kind) {
        return INVALID_PARAMETER;
    }
    with(|t| match t.objs.get_mut(&a) {
        Some(Obj::Attributes(a)) => {
            if kind <= 1 {
                f(a);
            }
            OK
        }
        _ => INVALID_PARAMETER,
    })
}
unsafe extern "win64" fn GdipCreateImageAttributes(outp: *mut u8) -> u32 {
    out(outp, add(Obj::Attributes(Attributes::new())))
}
unsafe extern "win64" fn GdipCloneImageAttributes(a: usize, outp: *mut u8) -> u32 {
    match attributes(a) {
        Some(a) => out(outp, add(Obj::Attributes(a))),
        None => INVALID_PARAMETER,
    }
}
extern "win64" fn GdipDisposeImageAttributes(a: usize) -> u32 {
    remove(a, |o| matches!(o, Obj::Attributes(_)))
}
/// Die eigene Matrix für Grautöne (`flags` 1 und 2) wertet Nocta nicht aus
unsafe extern "win64" fn GdipSetImageAttributesColorMatrix(
    a: usize,
    kind: i32,
    on: i32,
    m: *const [f32; 25],
    _gray: usize,
    flags: i32,
) -> u32 {
    if on != 0 && m.is_null() {
        return INVALID_PARAMETER;
    }
    if flags != 0 {
        eprintln!("nocta-pe: GDI+: eigene Farbmatrix für Grautöne gibt es noch nicht (KI-PE-030)");
        return NOT_IMPLEMENTED;
    }
    let m = (on != 0).then(|| m.read_unaligned());
    adjust(a, kind, |a| a.matrix = m)
}
extern "win64" fn GdipSetImageAttributesGamma(a: usize, kind: i32, on: i32, gamma: f32) -> u32 {
    if on != 0 && gamma <= 0.0 {
        return INVALID_PARAMETER;
    }
    adjust(a, kind, |a| a.gamma = (on != 0).then_some(gamma))
}
extern "win64" fn GdipSetImageAttributesThreshold(a: usize, kind: i32, on: i32, limit: f32) -> u32 {
    adjust(a, kind, |a| a.threshold = (on != 0).then_some(limit))
}
extern "win64" fn GdipSetImageAttributesNoOp(a: usize, kind: i32, on: i32) -> u32 {
    adjust(a, kind, |a| a.off = on != 0)
}
/// Farben zwischen den beiden (jeder Anteil einzeln) werden durchsichtig
extern "win64" fn GdipSetImageAttributesColorKeys(a: usize, kind: i32, on: i32, low: u32, high: u32) -> u32 {
    adjust(a, kind, |a| a.keys = (on != 0).then_some((low, high)))
}
/// Feld aus ColorMap { alte Farbe, neue Farbe }
unsafe extern "win64" fn GdipSetImageAttributesRemapTable(a: usize, kind: i32, on: i32, n: u32, map: *const [u32; 2]) -> u32 {
    if on != 0 && (map.is_null() || n == 0) {
        return INVALID_PARAMETER;
    }
    let v = if on != 0 { (0..n as usize).map(|k| map.add(k).read_unaligned().into()).collect() } else { Vec::new() };
    adjust(a, kind, |a| a.remap = v)
}
extern "win64" fn GdipSetImageAttributesWrapMode(a: usize, wrap: i32, argb: u32, _clamp: i32) -> u32 {
    if !(0..=WRAP_CLAMP).contains(&wrap) {
        return INVALID_PARAMETER;
    }
    adjust(a, 0, |a| a.wrap = (wrap, argb))
}

// ---- Umrisse -----------------------------------------------------------------------------------------------

unsafe fn floats(p: *const [f32; 2], n: i32) -> Option<Vec<(f32, f32)>> {
    (!p.is_null() && n > 0).then(|| (0..n as usize).map(|k| p.add(k).read_unaligned().into()).collect())
}
unsafe fn ints(p: *const [i32; 2], n: i32) -> Option<Vec<(f32, f32)>> {
    (!p.is_null() && n > 0).then(|| {
        let at = |k: usize| p.add(k).read_unaligned();
        (0..n as usize).map(|k| (at(k)[0] as f32, at(k)[1] as f32)).collect()
    })
}
/// Zusammenhängende Kurven: 1 + 3·k Punkte
fn curves(v: &[(f32, f32)]) -> Option<Vec<(f32, f32)>> {
    if v.len() < 4 || v.len() % 3 != 1 {
        return None;
    }
    Some((0..v.len() / 3).flat_map(|k| bezier([v[3 * k], v[3 * k + 1], v[3 * k + 2], v[3 * k + 3]])).collect())
}
/// Kardinalkurve durch die Punkte, davon die Abschnitte `part`; die Tangente eines Punkts ist `tension` mal der Abstand seiner Nachbarn
fn cardinal(v: &[(f32, f32)], tension: f32, part: std::ops::Range<usize>) -> Option<Vec<(f32, f32)>> {
    if part.is_empty() || part.end >= v.len() {
        return None;
    }
    let last = v.len() - 1;
    let tangent = |k: usize| {
        let (a, b) = (v[k.saturating_sub(1)], v[(k + 1).min(last)]);
        ((b.0 - a.0) * tension / 3.0, (b.1 - a.1) * tension / 3.0)
    };
    let piece = |k: usize| {
        let (a, b, s, e) = (v[k], v[k + 1], tangent(k), tangent(k + 1));
        bezier([a, (a.0 + s.0, a.1 + s.1), (b.0 - e.0, b.1 - e.1), b])
    };
    Some(part.flat_map(piece).collect())
}
fn extend(p: usize, pts: Option<Vec<(f32, f32)>>) -> u32 {
    let Some(v) = pts else { return INVALID_PARAMETER };
    path(p, |x| x.extend(&v)).map_or(INVALID_PARAMETER, |_| OK)
}
/// Eigene, geschlossene Figur
fn figure(p: usize, pts: Option<Vec<(f32, f32)>>) -> u32 {
    let Some(v) = pts else { return INVALID_PARAMETER };
    path(p, |x| {
        x.figures.push((v, true));
        x.open_new = true;
    })
    .map_or(INVALID_PARAMETER, |_| OK)
}
fn ellipse(x: f32, y: f32, w: f32, h: f32) -> Option<Vec<(f32, f32)>> {
    (w > 0.0 && h > 0.0).then(|| {
        let mut v = arc(x, y, w, h, 0.0, 360.0);
        v.pop(); // der letzte Punkt ist der erste
        v
    })
}
fn pie(x: f32, y: f32, w: f32, h: f32, start: f32, sweep: f32) -> Option<Vec<(f32, f32)>> {
    (w > 0.0 && h > 0.0).then(|| {
        let mut v = arc(x, y, w, h, start, sweep);
        v.push((x + w / 2.0, y + h / 2.0));
        v
    })
}
unsafe extern "win64" fn GdipAddPathBeziers(p: usize, pts: *const [f32; 2], n: i32) -> u32 {
    extend(p, floats(pts, n).and_then(|v| curves(&v)))
}
unsafe extern "win64" fn GdipAddPathLine2(p: usize, pts: *const [f32; 2], n: i32) -> u32 {
    extend(p, floats(pts, n))
}
unsafe extern "win64" fn GdipAddPathCurve3(p: usize, pts: *const [f32; 2], n: i32, from: i32, segments: i32, tension: f32) -> u32 {
    if from < 0 || segments < 1 {
        return INVALID_PARAMETER;
    }
    let part = from as usize..from as usize + segments as usize;
    extend(p, floats(pts, n).and_then(|v| cardinal(&v, tension, part)))
}
unsafe extern "win64" fn GdipAddPathPolygon(p: usize, pts: *const [f32; 2], n: i32) -> u32 {
    figure(p, floats(pts, n).filter(|v| v.len() > 2))
}
extern "win64" fn GdipAddPathEllipse(p: usize, x: f32, y: f32, w: f32, h: f32) -> u32 {
    figure(p, ellipse(x, y, w, h))
}
extern "win64" fn GdipAddPathEllipseI(p: usize, x: i32, y: i32, w: i32, h: i32) -> u32 {
    GdipAddPathEllipse(p, x as f32, y as f32, w as f32, h as f32)
}
extern "win64" fn GdipAddPathPie(p: usize, x: f32, y: f32, w: f32, h: f32, start: f32, sweep: f32) -> u32 {
    figure(p, pie(x, y, w, h, start, sweep))
}
unsafe extern "win64" fn GdipAddPathRectangles(p: usize, r: *const [f32; 4], n: i32) -> u32 {
    if r.is_null() || n <= 0 {
        return INVALID_PARAMETER;
    }
    for k in 0..n as usize {
        let [x, y, w, h] = r.add(k).read_unaligned();
        if figure(p, Some(corners(x, y, w, h))) != OK {
            return INVALID_PARAMETER;
        }
    }
    OK
}
/// Pfad anhängen, mit `connect` durch eine Linie verbunden
extern "win64" fn GdipAddPathPath(p: usize, other: usize, connect: i32) -> u32 {
    let Some(mut o) = path(other, |x| x.clone()) else { return INVALID_PARAMETER };
    path(p, |x| {
        if connect != 0 && !x.open_new && !o.figures.is_empty() {
            let (pts, closed) = o.figures.remove(0);
            x.extend(&pts);
            x.figures.last_mut().unwrap().1 = closed;
        }
        x.open_new = if o.figures.is_empty() { x.open_new } else { o.open_new };
        x.figures.append(&mut o.figures);
    })
    .map_or(INVALID_PARAMETER, |_| OK)
}
/// Pfad aus Punkten und Arten: 0 Anfang, 1 Linie, 3 Kurve; 0x80 schließt die Figur
unsafe extern "win64" fn GdipCreatePath2(pts: *const [f32; 2], kinds: *const u8, n: i32, mode: i32, outp: *mut u8) -> u32 {
    let Some(v) = floats(pts, n).filter(|_| !kinds.is_null()) else { return INVALID_PARAMETER };
    let mut p = Path { figures: Vec::new(), open_new: true, winding: mode == 1 };
    let mut k = 0;
    while k < v.len() {
        let mut kind = *kinds.add(k);
        match kind & 7 {
            0 => {
                p.open_new = true;
                p.extend(&[v[k]]);
            }
            1 if k > 0 => p.extend(&[v[k]]),
            3 if k > 0 && k + 2 < v.len() => {
                p.extend(&bezier([v[k - 1], v[k], v[k + 1], v[k + 2]]));
                k += 2;
                kind = *kinds.add(k);
            }
            _ => return INVALID_PARAMETER,
        }
        if kind & 0x80 != 0 {
            p.figures.last_mut().unwrap().1 = true;
            p.open_new = true;
        }
        k += 1;
    }
    out(outp, add(Obj::Path(p)))
}
unsafe extern "win64" fn GdipClonePath(p: usize, outp: *mut u8) -> u32 {
    match path(p, |x| x.clone()) {
        Some(p) => out(outp, add(Obj::Path(p))),
        None => INVALID_PARAMETER,
    }
}
extern "win64" fn GdipResetPath(p: usize) -> u32 {
    path(p, |x| *x = Path { figures: Vec::new(), open_new: true, winding: false }).map_or(INVALID_PARAMETER, |_| OK)
}
extern "win64" fn GdipSetPathFillMode(p: usize, mode: i32) -> u32 {
    path(p, |x| x.winding = mode == 1).map_or(INVALID_PARAMETER, |_| OK)
}
unsafe extern "win64" fn GdipGetPathFillMode(p: usize, to: *mut i32) -> u32 {
    give(to, path(p, |x| x.winding as i32))
}
extern "win64" fn GdipClosePathFigures(p: usize) -> u32 {
    path(p, |x| {
        x.figures.iter_mut().for_each(|f| f.1 = true);
        x.open_new = true;
    })
    .map_or(INVALID_PARAMETER, |_| OK)
}

// ---- Formen zeichnen ---------------------------------------------------------------------------------------

/// Ganze Fläche innerhalb des Ausschneidebereichs auf eine Farbe setzen, ohne zu mischen
extern "win64" fn GdipGraphicsClear(g: usize, argb: u32) -> u32 {
    render_as(g, Some(true), |b, _, put| {
        for y in b.1..b.3 {
            for x in b.0..b.2 {
                put(x, y, argb, 1.0);
            }
        }
    })
}
fn draw(g: usize, pen: usize, pts: Option<Vec<(f32, f32)>>, closed: bool) -> u32 {
    pts.map_or(INVALID_PARAMETER, |v| draw_lines(g, pen, v, closed))
}
fn fill(g: usize, brush: usize, pts: Option<Vec<(f32, f32)>>, winding: bool) -> u32 {
    pts.map_or(INVALID_PARAMETER, |v| fill_figures(g, brush, &[v], winding, true))
}
extern "win64" fn GdipDrawEllipse(g: usize, pen: usize, x: f32, y: f32, w: f32, h: f32) -> u32 {
    draw(g, pen, ellipse(x, y, w, h), true)
}
extern "win64" fn GdipDrawEllipseI(g: usize, pen: usize, x: i32, y: i32, w: i32, h: i32) -> u32 {
    GdipDrawEllipse(g, pen, x as f32, y as f32, w as f32, h as f32)
}
extern "win64" fn GdipFillEllipse(g: usize, brush: usize, x: f32, y: f32, w: f32, h: f32) -> u32 {
    fill(g, brush, ellipse(x, y, w, h), false)
}
extern "win64" fn GdipFillEllipseI(g: usize, brush: usize, x: i32, y: i32, w: i32, h: i32) -> u32 {
    GdipFillEllipse(g, brush, x as f32, y as f32, w as f32, h as f32)
}
extern "win64" fn GdipDrawArc(g: usize, pen: usize, x: f32, y: f32, w: f32, h: f32, start: f32, sweep: f32) -> u32 {
    draw(g, pen, (w > 0.0 && h > 0.0).then(|| arc(x, y, w, h, start, sweep)), false)
}
extern "win64" fn GdipDrawPie(g: usize, pen: usize, x: f32, y: f32, w: f32, h: f32, start: f32, sweep: f32) -> u32 {
    draw(g, pen, pie(x, y, w, h, start, sweep), true)
}
extern "win64" fn GdipFillPie(g: usize, brush: usize, x: f32, y: f32, w: f32, h: f32, start: f32, sweep: f32) -> u32 {
    fill(g, brush, pie(x, y, w, h, start, sweep), false)
}
unsafe extern "win64" fn GdipDrawLines(g: usize, pen: usize, p: *const [f32; 2], n: i32) -> u32 {
    draw(g, pen, floats(p, n).filter(|v| v.len() > 1), false)
}
unsafe extern "win64" fn GdipDrawPolygon(g: usize, pen: usize, p: *const [f32; 2], n: i32) -> u32 {
    draw(g, pen, floats(p, n).filter(|v| v.len() > 1), true)
}
unsafe extern "win64" fn GdipDrawPolygonI(g: usize, pen: usize, p: *const [i32; 2], n: i32) -> u32 {
    draw(g, pen, ints(p, n).filter(|v| v.len() > 1), true)
}
/// FillMode: 0 gerade-ungerade, 1 Umlaufzahl
unsafe extern "win64" fn GdipFillPolygon(g: usize, brush: usize, p: *const [f32; 2], n: i32, mode: i32) -> u32 {
    fill(g, brush, floats(p, n), mode == 1)
}
unsafe extern "win64" fn GdipFillPolygonI(g: usize, brush: usize, p: *const [i32; 2], n: i32, mode: i32) -> u32 {
    fill(g, brush, ints(p, n), mode == 1)
}
unsafe extern "win64" fn GdipDrawCurve(g: usize, pen: usize, p: *const [f32; 2], n: i32) -> u32 {
    draw(g, pen, floats(p, n).and_then(|v| cardinal(&v, 0.5, 0..v.len() - 1)), false)
}
unsafe extern "win64" fn GdipDrawBeziers(g: usize, pen: usize, p: *const [f32; 2], n: i32) -> u32 {
    draw(g, pen, floats(p, n).and_then(|v| curves(&v)), false)
}

pub(super) fn exports() -> super::super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        GdipCreateSolidFill,
        GdipSetSolidFillColor,
        GdipGetSolidFillColor,
        GdipGetBrushType,
        GdipCloneBrush,
        GdipDeleteBrush,
        GdipCreateHatchBrush,
        GdipCreateLineBrush,
        GdipCreateLineBrushI,
        GdipCreateLineBrushFromRect,
        GdipCreateLineBrushFromRectI,
        GdipCreateLineBrushFromRectWithAngle,
        GdipCreateLineBrushFromRectWithAngleI,
        GdipSetLinePresetBlend,
        GdipSetLineBlend,
        GdipSetLineLinearBlend,
        GdipSetLineWrapMode,
        GdipSetLineGammaCorrection,
        GdipSetLineTransform,
        GdipMultiplyLineTransform,
        GdipCreateTexture,
        GdipCreateTextureIA,
        GdipCreateTextureIAI,
        GdipSetTextureTransform,
        GdipGetTextureTransform,
        GdipSetTextureWrapMode,
        GdipGetTextureWrapMode,
        GdipCreatePen1,
        GdipCreatePen2,
        GdipClonePen,
        GdipDeletePen,
        GdipSetPenColor,
        GdipGetPenColor,
        GdipSetPenBrushFill,
        GdipGetPenBrushFill,
        GdipGetPenFillType,
        GdipSetPenWidth,
        GdipGetPenWidth,
        GdipSetPenLineJoin,
        GdipGetPenLineJoin,
        GdipSetPenMiterLimit,
        GdipGetPenMiterLimit,
        GdipSetPenMode,
        GdipGetPenMode,
        GdipSetPenDashStyle,
        GdipGetPenDashStyle,
        GdipSetPenDashArray,
        GdipSetPenDashOffset,
        GdipSetPenDashCap197819,
        GdipGetPenDashCap197819,
        GdipSetPenStartCap,
        GdipSetPenEndCap,
        GdipGetPenStartCap,
        GdipGetPenEndCap,
        GdipSetPenLineCap197819,
        GdipCreateImageAttributes,
        GdipCloneImageAttributes,
        GdipDisposeImageAttributes,
        GdipSetImageAttributesColorMatrix,
        GdipSetImageAttributesGamma,
        GdipSetImageAttributesThreshold,
        GdipSetImageAttributesNoOp,
        GdipSetImageAttributesColorKeys,
        GdipSetImageAttributesRemapTable,
        GdipSetImageAttributesWrapMode,
        GdipAddPathBeziers,
        GdipAddPathLine2,
        GdipAddPathCurve3,
        GdipAddPathPolygon,
        GdipAddPathEllipse,
        GdipAddPathEllipseI,
        GdipAddPathPie,
        GdipAddPathRectangles,
        GdipAddPathPath,
        GdipCreatePath2,
        GdipClonePath,
        GdipResetPath,
        GdipSetPathFillMode,
        GdipGetPathFillMode,
        GdipClosePathFigures,
        GdipGraphicsClear,
        GdipDrawEllipse,
        GdipDrawEllipseI,
        GdipFillEllipse,
        GdipFillEllipseI,
        GdipDrawArc,
        GdipDrawPie,
        GdipFillPie,
        GdipDrawLines,
        GdipDrawPolygon,
        GdipDrawPolygonI,
        GdipFillPolygon,
        GdipFillPolygonI,
        GdipDrawCurve,
        GdipDrawBeziers,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skalierter_winkel_trifft_die_ecken() {
        let l = across([10.0, 20.0, 100.0, 50.0], 45.0, true).unwrap();
        let t = |x: f32, y: f32| l[0] * x + l[1] * y + l[2];
        assert!(t(10.0, 20.0).abs() < 1e-4 && (t(110.0, 70.0) - 1.0).abs() < 1e-4);
        assert!((t(110.0, 20.0) - 0.5).abs() < 1e-4);
    }

    #[test]
    fn striche_und_luecken() {
        let d = dashed(&[(0.0, 0.0), (10.0, 0.0)], false, &[3.0, 1.0], 0.0);
        assert_eq!(d.len(), 3);
        assert!((d[1][0].0 - 4.0).abs() < 1e-4 && (d[1][1].0 - 7.0).abs() < 1e-4);
        // Um die Ecke läuft ein Strich weiter
        let d = dashed(&[(0.0, 0.0), (2.0, 0.0), (2.0, 5.0)], false, &[3.0, 1.0], 0.0);
        assert_eq!(d[0], [(0.0, 0.0), (2.0, 0.0), (2.0, 1.0)]);
    }

    #[test]
    fn prozentmuster_decken_ihren_anteil() {
        let count = |style| (0..64).filter(|i| hatched(style, i % 8, i / 8) == Some(true)).count();
        assert_eq!((count(12), count(9), count(15)), (32, 16, 48)); // 50, 25 und 75 Prozent
    }
}
