//! Glyphen zeichnen: Umrisse (GetGlyphRunOutline), Deckungsbilder (IDWriteGlyphRunAnalysis) und
//! die Vorgaben dafür (IDWriteRenderingParams).
//!
//! Quellen: Microsoft-Dokumentation zu DWRITE_GLYPH_RUN, DWRITE_MATRIX, CreateGlyphRunAnalysis,
//! GetAlphaTextureBounds, CreateAlphaTexture, DWRITE_TEXTURE_TYPE, ID2D1SimplifiedGeometrySink,
//! GetGdiCompatibleMetrics; die Flächensummen des Rasterers sind das Standardverfahren
//! „signed area accumulation“.
//! Grenzen (KI-PE-054): Schriften werden nicht an das Pixelraster angepasst (Hinting), künstlich
//! fette Schnitte sehen aus wie normale, farbige Zeichen erscheinen einfarbig, gedrehte Zeichen
//! für senkrechten Satz (isSideways) melden E_NOTIMPL.

use super::*;
use crate::win::gfx::d2d::path::{Figure, Path, Segment};
use ttf_parser::OutlineBuilder;

const DWRITE_E_NOCOLOR: HResult = 0x8898_500C_u32 as i32;
const DWRITE_FONT_SIMULATIONS_OBLIQUE: u32 = 2;
/// Neigung künstlich schräger Schnitte: 20 Grad
const OBLIQUE: f32 = 0.363_97;

type Point = (f32, f32);

// ---- Vorgaben -------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub(super) struct Params {
    gamma: f32,
    contrast: f32,
    gray_contrast: f32,
    clear_type: f32,
    geometry: u32,
    mode: u32,
    grid_fit: u32,
}
impl Default for Params {
    /// Werte, die Windows ohne eigene Einstellung liefert (Streifenfolge RGB)
    fn default() -> Params {
        Params { gamma: 1.8, contrast: 0.5, gray_contrast: 1.0, clear_type: 1.0, geometry: 1, mode: 0, grid_fit: 0 }
    }
}

pub(super) unsafe extern "win64" fn create_params(_this: usize, out: *mut u8) -> HResult {
    give(out, Data::Params(Params::default()))
}
pub(super) unsafe extern "win64" fn create_monitor_params(_this: usize, _monitor: usize, out: *mut u8) -> HResult {
    give(out, Data::Params(Params::default()))
}
pub(super) unsafe extern "win64" fn create_custom_params(
    this: usize,
    gamma: f32,
    contrast: f32,
    clear_type: f32,
    geometry: u32,
    mode: u32,
    out: *mut u8,
) -> HResult {
    create_custom_params2(this, gamma, contrast, contrast, clear_type, geometry, mode, 0, out)
}
#[allow(clippy::too_many_arguments)]
pub(super) unsafe extern "win64" fn create_custom_params1(
    this: usize,
    gamma: f32,
    contrast: f32,
    gray_contrast: f32,
    clear_type: f32,
    geometry: u32,
    mode: u32,
    out: *mut u8,
) -> HResult {
    create_custom_params2(this, gamma, contrast, gray_contrast, clear_type, geometry, mode, 0, out)
}
#[allow(clippy::too_many_arguments)]
pub(super) unsafe extern "win64" fn create_custom_params2(
    _this: usize,
    gamma: f32,
    contrast: f32,
    gray_contrast: f32,
    clear_type: f32,
    geometry: u32,
    mode: u32,
    grid_fit: u32,
    out: *mut u8,
) -> HResult {
    let valid = gamma > 0.0 && gamma <= 256.0 && contrast >= 0.0 && gray_contrast >= 0.0 && (0.0..=1.0).contains(&clear_type);
    if !valid || geometry > 2 || mode > 6 || grid_fit > 2 {
        return fail(out, E_INVALIDARG);
    }
    give(out, Data::Params(Params { gamma, contrast, gray_contrast, clear_type, geometry, mode, grid_fit }))
}

unsafe fn params(this: usize) -> Params {
    match data(this) {
        Data::Params(p) => *p,
        _ => Params::default(),
    }
}
pub(super) unsafe extern "win64" fn params_gamma(this: usize) -> f32 {
    params(this).gamma
}
pub(super) unsafe extern "win64" fn params_contrast(this: usize) -> f32 {
    params(this).contrast
}
pub(super) unsafe extern "win64" fn params_gray_contrast(this: usize) -> f32 {
    params(this).gray_contrast
}
pub(super) unsafe extern "win64" fn params_clear_type(this: usize) -> f32 {
    params(this).clear_type
}
pub(super) unsafe extern "win64" fn params_geometry(this: usize) -> u32 {
    params(this).geometry
}
pub(super) unsafe extern "win64" fn params_mode(this: usize) -> u32 {
    params(this).mode
}
pub(super) unsafe extern "win64" fn params_grid_fit(this: usize) -> u32 {
    params(this).grid_fit
}

// ---- Umrisse --------------------------------------------------------------------------------------

/// Teil eines Umrisses; die Kurven sind immer kubisch
#[derive(Clone, Copy)]
enum Piece {
    Move(Point),
    Line(Point),
    Curve(Point, Point, Point),
    Close,
}

/// Sammelt den Umriss eines Zeichens. `map` rechnet Entwurfseinheiten (y nach oben) um.
struct Collector<'a, F: Fn(f32, f32) -> Point> {
    map: F,
    /// Letzter Punkt in Entwurfseinheiten
    last: Point,
    out: &'a mut Vec<Piece>,
}
impl<F: Fn(f32, f32) -> Point> OutlineBuilder for Collector<'_, F> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.last = (x, y);
        self.out.push(Piece::Move((self.map)(x, y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.last = (x, y);
        self.out.push(Piece::Line((self.map)(x, y)));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        // Quadratische Kurve als kubische: Stützpunkte auf zwei Dritteln des Wegs
        let (lx, ly) = self.last;
        let toward = |a: f32, b: f32| a + (b - a) * 2.0 / 3.0;
        self.curve_to(toward(lx, cx), toward(ly, cy), toward(x, cx), toward(y, cy), x, y);
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.last = (x, y);
        self.out.push(Piece::Curve((self.map)(ax, ay), (self.map)(bx, by), (self.map)(x, y)));
    }
    fn close(&mut self) {
        self.out.push(Piece::Close);
    }
}

/// Zeichenfolge eines Aufrufs. Zeiger dürfen null sein, wo Windows es erlaubt.
struct Run {
    em: f32,
    count: usize,
    glyphs: *const u16,
    advances: *const f32,
    /// DWRITE_GLYPH_OFFSET { advanceOffset, ascenderOffset }
    offsets: *const [f32; 2],
    right_to_left: bool,
}

/// Umriss der Zeichenfolge in Pixeln zur Grundlinie (y nach unten), noch ohne Matrix
unsafe fn outline(face: &Face, simulations: u32, run: &Run) -> Vec<Piece> {
    let scale = run.em / face.units_per_em() as f32;
    let slant = if simulations & DWRITE_FONT_SIMULATIONS_OBLIQUE != 0 { OBLIQUE } else { 0.0 };
    let mut out = Vec::new();
    let mut pen = 0.0f32;
    for i in 0..run.count {
        let id = GlyphId(run.glyphs.add(i).read_unaligned());
        let advance = match run.advances.is_null() {
            true => face.glyph_hor_advance(id).unwrap_or(0) as f32 * scale,
            false => run.advances.add(i).read_unaligned(),
        };
        let [along, up] = if run.offsets.is_null() { [0.0; 2] } else { run.offsets.add(i).read_unaligned() };
        let x = if run.right_to_left { pen - advance - along } else { pen + along };
        let map = |gx: f32, gy: f32| (x + (gx + gy * slant) * scale, -up - gy * scale);
        face.outline_glyph(id, &mut Collector { map, last: (0.0, 0.0), out: &mut out });
        pen += if run.right_to_left { -advance } else { advance };
    }
    out
}

/// Umriss einer DWRITE_GLYPH_RUN zur Grundlinie, für Direct2D; `None` ohne eigene Schrift dahinter
pub unsafe fn run_path(p: *const u8) -> Option<Path> {
    let n = wow::ptr_size();
    let word = |at: usize| (p.add(at) as *const u32).read_unaligned();
    let ptr = |i: usize| wow::get_ptr(p.add(n + 8 + i * n));
    let face = wow::get_ptr(p);
    if ours(face).is_none() {
        return None;
    }
    let f = parsed(face)?;
    let (sideways, level) = (word(8 + 4 * n), word(12 + 4 * n));
    if sideways != 0 {
        missing();
        return None;
    }
    let run = Run {
        em: f32::from_bits(word(n)),
        count: word(n + 4) as usize,
        glyphs: ptr(0) as *const u16,
        advances: ptr(1) as *const f32,
        offsets: ptr(2) as *const [f32; 2],
        right_to_left: level & 1 == 1,
    };
    let mut out = Path { winding: true, ..Path::default() };
    for piece in outline(&f, face_simulations(face), &run) {
        let last = out.figures.last_mut();
        match (piece, last) {
            (Piece::Move(a), _) => out.figures.push(Figure { closed: true, ..Figure::new(a) }),
            (Piece::Line(a), Some(f)) => f.segments.push(Segment::Line(a)),
            (Piece::Curve(a, b, c), Some(f)) => f.segments.push(Segment::Curve(a, b, c)),
            _ => {}
        }
    }
    Some(out)
}

/// IDWriteFontFace::GetGlyphRunOutline. Die Senke (ID2D1SimplifiedGeometrySink) hat hinter IUnknown:
/// SetFillMode, SetSegmentFlags, BeginFigure, AddLines, AddBeziers, EndFigure, Close. Close ruft
/// laut Dokumentation das Programm selbst.
#[allow(clippy::too_many_arguments)]
pub(super) unsafe extern "win64" fn glyph_run_outline(
    this: usize,
    em: f32,
    glyphs: *const u16,
    advances: *const f32,
    offsets: *const [f32; 2],
    count: u32,
    sideways: i32,
    right_to_left: i32,
    sink: usize,
) -> HResult {
    if sink == 0 || (count > 0 && glyphs.is_null()) {
        return E_INVALIDARG;
    }
    if sideways != 0 {
        return missing();
    }
    let Some(f) = parsed(this) else { return E_INVALIDARG };
    let run = Run { em, count: count as usize, glyphs, advances, offsets, right_to_left: right_to_left != 0 };
    let pieces = outline(&f, face_simulations(this), &run);
    const SET_FILL_MODE: usize = 3;
    const BEGIN_FIGURE: usize = 5;
    const ADD_LINES: usize = 6;
    const ADD_BEZIERS: usize = 7;
    const END_FIGURE: usize = 8;
    const D2D1_FILL_MODE_WINDING: usize = 1;
    const D2D1_FIGURE_END_CLOSED: usize = 1;
    custom::call(sink, SET_FILL_MODE, &[D2D1_FILL_MODE_WINDING]);
    // Punkte liegen auf der Halde, damit 32-Bit-Programme sie erreichen
    let points = heap::malloc(24) as *mut Point;
    for p in pieces {
        match p {
            // Ein Punkt (8 Byte) als Wert: ein Register bei 64 Bit, zwei Wörter bei 32 Bit
            Piece::Move((x, y)) if wow::active() => {
                custom::call(sink, BEGIN_FIGURE, &[x.to_bits() as usize, y.to_bits() as usize, 0]);
            }
            Piece::Move((x, y)) => {
                custom::call(sink, BEGIN_FIGURE, &[(y.to_bits() as usize) << 32 | x.to_bits() as usize, 0]);
            }
            Piece::Line(a) => {
                points.write_unaligned(a);
                custom::call(sink, ADD_LINES, &[points as usize, 1]);
            }
            Piece::Curve(a, b, c) => {
                (points as *mut [Point; 3]).write_unaligned([a, b, c]);
                custom::call(sink, ADD_BEZIERS, &[points as usize, 1]);
            }
            Piece::Close => {
                custom::call(sink, END_FIGURE, &[D2D1_FIGURE_END_CLOSED]);
            }
        }
    }
    heap::free(points as *mut u8);
    S_OK
}

// ---- Rasterer -------------------------------------------------------------------------------------

/// Kurven in Strecken zerlegen; `Close` schließt zum Anfang der Figur.
fn flatten(pieces: &[Piece], map: impl Fn(Point) -> Point) -> Vec<(Point, Point)> {
    let mut out = Vec::new();
    let (mut start, mut at) = ((0.0, 0.0), (0.0, 0.0));
    for p in pieces {
        match *p {
            Piece::Move(a) => {
                start = map(a);
                at = start;
            }
            Piece::Line(a) => {
                let a = map(a);
                out.push((at, a));
                at = a;
            }
            Piece::Curve(a, b, c) => {
                let (a, b, c) = (map(a), map(b), map(c));
                // Zahl der Strecken nach der Krümmung: Abweichung unter etwa 1/20 Pixel
                let bend = |p: Point, q: Point, r: Point| (p.0 - 2.0 * q.0 + r.0).abs() + (p.1 - 2.0 * q.1 + r.1).abs();
                let n = ((bend(at, a, b).max(bend(a, b, c)) * 15.0).sqrt().ceil()).clamp(1.0, 100.0) as u32;
                let p0 = at;
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let u = 1.0 - t;
                    let mix = |w: f32, x: f32, y: f32, z: f32| u * u * u * w + 3.0 * u * u * t * x + 3.0 * u * t * t * y + t * t * t * z;
                    let next = (mix(p0.0, a.0, b.0, c.0), mix(p0.1, a.1, b.1, c.1));
                    out.push((at, next));
                    at = next;
                }
            }
            Piece::Close => {
                out.push((at, start));
                at = start;
            }
        }
    }
    out
}

/// Deckung (0–1) je Pixel eines Bildes mit w × h Pixeln, dessen Ursprung (0, 0) ist. Jede Strecke trägt
/// in ihren Zeilen die Fläche rechts von sich ein; die laufende Summe ergibt die Deckung.
fn coverage(lines: &[(Point, Point)], w: usize, h: usize) -> Vec<f32> {
    let stride = w + 2;
    let mut acc = vec![0.0f32; stride * h];
    for &(p, q) in lines {
        if p.1 == q.1 {
            continue;
        }
        let (dir, a, b) = if p.1 < q.1 { (1.0, p, q) } else { (-1.0, q, p) };
        let slope = (b.0 - a.0) / (b.1 - a.1);
        for y in a.1.max(0.0) as usize..(b.1.ceil().max(0.0) as usize).min(h) {
            let (top, bottom) = (a.1.max(y as f32), b.1.min(y as f32 + 1.0));
            if bottom <= top {
                continue;
            }
            let dy = (bottom - top) * dir;
            let limit = |x: f32| x.clamp(0.0, w as f32);
            let (x0, x1) = (limit(a.0 + (top - a.1) * slope), limit(a.0 + (bottom - a.1) * slope));
            let (left, right) = (x0.min(x1), x0.max(x1));
            let row = &mut acc[y * stride..(y + 1) * stride];
            let (first, last) = (left as usize, (right.ceil() as usize).max(left as usize + 1));
            if last == first + 1 {
                // Ganz in einer Spalte: Anteil rechts der mittleren Lage
                let part = dy * (1.0 - ((left + right) / 2.0 - first as f32));
                row[first] += part;
                row[first + 1] += dy - part;
            } else {
                // Über mehrere Spalten: Fläche rechts der Strecke, aufsummiert bis zur Spalte x
                let inverse = 1.0 / (right - left);
                let mut before = 0.0;
                for (x, cell) in row.iter_mut().enumerate().take(last + 1).skip(first) {
                    let integral = |to: f32| {
                        let t = (to - left).clamp(0.0, right - left);
                        t * t * inverse / 2.0 + (to - right).max(0.0)
                    };
                    let area = dy * (integral(x as f32 + 1.0) - integral(x as f32));
                    *cell += area - before;
                    before = area;
                }
            }
        }
    }
    let mut out = vec![0.0f32; w * h];
    for y in 0..h {
        let mut sum = 0.0;
        for x in 0..w {
            sum += acc[y * stride + x];
            out[y * w + x] = sum.abs().min(1.0);
        }
    }
    out
}

// ---- Deckungsbilder -------------------------------------------------------------------------------

const TEXTURE_ALIASED_1X1: u32 = 0;
const TEXTURE_CLEARTYPE_3X1: u32 = 1;
const MODE_ALIASED: u32 = 1;
const MODE_OUTLINE: u32 = 6;
const ANTIALIAS_GRAYSCALE: u32 = 1;

#[derive(Default)]
pub(super) struct Analysis {
    lines: Vec<(Point, Point)>,
    /// DWRITE_RENDERING_MODE_ALIASED: harte Kanten
    aliased: bool,
    /// Ein Wert je Pixel statt drei
    single: bool,
}

impl Analysis {
    /// RECT der belegten Pixel; bei der Glättung über Farbstreifen ein Pixel breiter
    fn bounds(&self) -> [i32; 4] {
        let points = self.lines.iter().flat_map(|l| [l.0, l.1]);
        let start = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        let r = points.fold(start, |r, p| [r[0].min(p.0), r[1].min(p.1), r[2].max(p.0), r[3].max(p.1)]);
        if r[0] >= r[2] || r[1] >= r[3] {
            return [0; 4];
        }
        let extra = i32::from(!self.single);
        [r[0].floor() as i32 - extra, r[1].floor() as i32, r[2].ceil() as i32 + extra, r[3].ceil() as i32]
    }

    /// Bild für das Rechteck: ein oder drei Bytes je Pixel
    fn texture(&self, [l, t, r, b]: [i32; 4]) -> Vec<u8> {
        let (w, h) = ((r - l) as usize, (b - t) as usize);
        let columns = if self.single { 1 } else { 3 };
        let to = |p: Point| ((p.0 - l as f32) * columns as f32, p.1 - t as f32);
        let lines: Vec<_> = self.lines.iter().map(|&(p, q)| (to(p), to(q))).collect();
        let c = coverage(&lines, w * columns, h);
        let byte = |v: f32| (v * 255.0 + 0.5) as u8;
        if self.aliased {
            return c.iter().map(|&v| if v >= 0.5 { 255 } else { 0 }).collect();
        }
        if self.single {
            return c.iter().map(|&v| byte(v)).collect();
        }
        // Farbsäume dämpfen: jeder Streifen mittelt über fünf Nachbarn (1 2 3 2 1)
        let n = w * columns;
        let smooth = |row: &[f32], x: usize| {
            let at = |d: isize| x.checked_add_signed(d).and_then(|x| row.get(x)).copied().unwrap_or(0.0);
            (at(-2) + 2.0 * at(-1) + 3.0 * at(0) + 2.0 * at(1) + at(2)) / 9.0
        };
        c.chunks(n).flat_map(|row| (0..n).map(move |x| byte(smooth(row, x)))).collect()
    }
}

/// DWRITE_GLYPH_RUN lesen: fontFace, fontEmSize, glyphCount, glyphIndices, glyphAdvances,
/// glyphOffsets, isSideways, bidiLevel
unsafe fn analyze(
    run: *const u8,
    pixels_per_dip: f32,
    matrix: *const [f32; 6],
    aliased: bool,
    single: bool,
    origin: Point,
) -> Result<Analysis, HResult> {
    if run.is_null() {
        return Err(E_INVALIDARG);
    }
    let ps = wow::ptr_size();
    let word = |at: usize| (run.add(at) as *const u32).read_unaligned();
    let ptr = |i: usize| wow::get_ptr(run.add(ps + 8 + i * ps));
    let face = wow::get_ptr(run);
    let Some(Data::Face { simulations, .. }) = ours(face) else { return Err(E_INVALIDARG) };
    let Some(f) = parsed(face) else { return Err(DWRITE_E_FILEFORMAT) };
    let (sideways, level) = (word(4 * ps + 8), word(4 * ps + 12));
    let run = Run {
        em: f32::from_bits(word(ps)),
        count: word(ps + 4) as usize,
        glyphs: ptr(0) as *const u16,
        advances: ptr(1) as *const f32,
        offsets: ptr(2) as *const [f32; 2],
        right_to_left: level & 1 != 0,
    };
    if run.count > 0 && run.glyphs.is_null() {
        return Err(E_INVALIDARG);
    }
    if sideways != 0 {
        return Err(missing());
    }
    let m = if matrix.is_null() { [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] } else { matrix.read_unaligned() };
    let map = |(x, y): Point| {
        let (x, y) = ((x + origin.0) * pixels_per_dip, (y + origin.1) * pixels_per_dip);
        (x * m[0] + y * m[2] + m[4], x * m[1] + y * m[3] + m[5])
    };
    let lines = flatten(&outline(&f, *simulations, &run), map);
    // Unsinnige Matrizen (NaN, riesige Werte) ergeben ein leeres Bild statt riesiger Puffer
    let sane = lines.iter().all(|l| [l.0 .0, l.0 .1, l.1 .0, l.1 .1].iter().all(|v| v.abs() < 32768.0));
    Ok(Analysis { lines: if sane { lines } else { Vec::new() }, aliased, single })
}

/// IDWriteFactory::CreateGlyphRunAnalysis
#[allow(clippy::too_many_arguments)]
pub(super) unsafe extern "win64" fn create_analysis(
    _this: usize,
    run: *const u8,
    pixels_per_dip: f32,
    matrix: *const [f32; 6],
    mode: u32,
    _measuring: u32,
    x: f32,
    y: f32,
    out: *mut u8,
) -> HResult {
    // DEFAULT und OUTLINE sind hier laut Dokumentation nicht erlaubt
    if mode == 0 || mode >= MODE_OUTLINE {
        return fail(out, E_INVALIDARG);
    }
    let aliased = mode == MODE_ALIASED;
    match analyze(run, pixels_per_dip, matrix, aliased, aliased, (x, y)) {
        Ok(a) => give(out, Data::Analysis(a)),
        Err(e) => fail(out, e),
    }
}
/// IDWriteFactory2::CreateGlyphRunAnalysis: Maßstab nur über die Matrix, Glättung wählbar
#[allow(clippy::too_many_arguments)]
pub(super) unsafe extern "win64" fn create_analysis2(
    _this: usize,
    run: *const u8,
    matrix: *const [f32; 6],
    mode: u32,
    _measuring: u32,
    _grid_fit: u32,
    antialias: u32,
    x: f32,
    y: f32,
    out: *mut u8,
) -> HResult {
    if mode == 0 || mode >= MODE_OUTLINE {
        return fail(out, E_INVALIDARG);
    }
    let aliased = mode == MODE_ALIASED;
    match analyze(run, 1.0, matrix, aliased, aliased || antialias == ANTIALIAS_GRAYSCALE, (x, y)) {
        Ok(a) => give(out, Data::Analysis(a)),
        Err(e) => fail(out, e),
    }
}

/// Fassung mit DWRITE_RENDERING_MODE1 (IDWriteFactory3)
#[allow(clippy::too_many_arguments)]
pub(super) unsafe extern "win64" fn create_analysis3(
    this: usize,
    run: *const u8,
    matrix: *const [f32; 6],
    mode: u32,
    measuring: u32,
    grid_fit: u32,
    antialias: u32,
    x: f32,
    y: f32,
    out: *mut u8,
) -> HResult {
    // Verkleinert gezeichnete Glyphen (7) unterscheiden sich ohne Hinting nicht von MODE_OUTLINE - 1
    let mode = if mode == MODE_OUTLINE + 1 { MODE_OUTLINE - 1 } else { mode };
    create_analysis2(this, run, matrix, mode, measuring, grid_fit, antialias, x, y, out)
}

unsafe fn analysis<'a>(this: usize, kind: u32) -> Option<&'a Analysis> {
    match data(this) {
        Data::Analysis(a) if kind == if a.single { TEXTURE_ALIASED_1X1 } else { TEXTURE_CLEARTYPE_3X1 } => Some(a),
        _ => None,
    }
}
/// Passt die Bildart nicht zur Glättung, ist das Rechteck leer.
pub(super) unsafe extern "win64" fn analysis_bounds(this: usize, kind: u32, out: *mut [i32; 4]) -> HResult {
    if out.is_null() || kind > TEXTURE_CLEARTYPE_3X1 {
        return E_INVALIDARG;
    }
    out.write_unaligned(analysis(this, kind).map_or([0; 4], |a| a.bounds()));
    S_OK
}
pub(super) unsafe extern "win64" fn analysis_texture(this: usize, kind: u32, rect: *const [i32; 4], out: *mut u8, size: u32) -> HResult {
    if rect.is_null() || out.is_null() || kind > TEXTURE_CLEARTYPE_3X1 {
        return E_INVALIDARG;
    }
    let r = rect.read_unaligned();
    let columns = if kind == TEXTURE_CLEARTYPE_3X1 { 3 } else { 1 };
    let side = |a: i32, b: i32| usize::try_from(b as i64 - a as i64).ok();
    let need = side(r[0], r[2]).zip(side(r[1], r[3])).and_then(|(w, h)| w.checked_mul(h)?.checked_mul(columns));
    let Some(need) = need.filter(|&n| n <= size as usize) else { return E_BUFFER };
    match analysis(this, kind) {
        Some(a) => std::ptr::copy_nonoverlapping(a.texture(r).as_ptr(), out, need),
        None => std::ptr::write_bytes(out, 0, need),
    }
    S_OK
}
pub(super) unsafe extern "win64" fn analysis_blend(
    _this: usize,
    given: usize,
    gamma: *mut f32,
    contrast: *mut f32,
    clear_type: *mut f32,
) -> HResult {
    if gamma.is_null() || contrast.is_null() || clear_type.is_null() {
        return E_POINTER;
    }
    let p = match ours(given) {
        Some(Data::Params(p)) => *p,
        _ => return E_INVALIDARG,
    };
    gamma.write_unaligned(p.gamma);
    contrast.write_unaligned(p.contrast);
    clear_type.write_unaligned(p.clear_type);
    S_OK
}

/// Farbige Schichten kennen wir nicht: Das Programm zeichnet die Zeichen dann einfarbig.
#[allow(clippy::too_many_arguments)]
pub(super) unsafe extern "win64" fn translate_color_run(
    _this: usize,
    _x: f32,
    _y: f32,
    _run: usize,
    _description: usize,
    _measuring: u32,
    _matrix: usize,
    _palette: u32,
    out: *mut u8,
) -> HResult {
    fail(out, DWRITE_E_NOCOLOR)
}

// ---- Maße im Pixelraster --------------------------------------------------------------------------

/// DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC: ohne Anpassung an das Raster ist das für jede Größe richtig
pub(super) unsafe extern "win64" fn recommended_mode(
    _this: usize,
    _em: f32,
    _pixels_per_dip: f32,
    _measuring: u32,
    _params: usize,
    mode: *mut u32,
) -> HResult {
    if mode.is_null() {
        return E_POINTER;
    }
    mode.write_unaligned(5);
    S_OK
}

/// Entwurfsmaß so ändern, dass es in dieser Größe ganze Pixel ergibt
pub(super) fn to_grid(v: i32, upem: f32, pixels: f32) -> i32 {
    ((v as f32 * pixels / upem).round() * upem / pixels).round() as i32
}
/// Schriftgröße in Pixeln; `matrix` streckt senkrecht mit m22
pub(super) unsafe fn pixel_size(em: f32, pixels_per_dip: f32, matrix: *const [f32; 6]) -> Option<f32> {
    let y = if matrix.is_null() { 1.0 } else { matrix.read_unaligned()[3].abs() };
    Some(em * pixels_per_dip * y).filter(|s| s.is_finite() && *s > 0.0)
}
pub(super) unsafe extern "win64" fn gdi_metrics(
    this: usize,
    em: f32,
    pixels_per_dip: f32,
    matrix: *const [f32; 6],
    out: *mut u8,
) -> HResult {
    let (Some(f), Some(size), false) = (parsed(this), pixel_size(em, pixels_per_dip, matrix), out.is_null()) else {
        return E_INVALIDARG;
    };
    put_metrics(&f, out);
    // Alle Werte hinter designUnitsPerEm sind 16 Bit breit
    for i in 1..10 {
        let p = (out as *mut i16).add(i);
        p.write_unaligned(to_grid(p.read_unaligned() as i32, f.units_per_em() as f32, size) as i16);
    }
    S_OK
}
#[allow(clippy::too_many_arguments)]
pub(super) unsafe extern "win64" fn gdi_glyph_metrics(
    this: usize,
    em: f32,
    pixels_per_dip: f32,
    matrix: *const [f32; 6],
    _natural: i32,
    glyphs: *const u16,
    n: u32,
    out: *mut u8,
    sideways: i32,
) -> HResult {
    let (Some(f), Some(size)) = (parsed(this), pixel_size(em, pixels_per_dip, matrix)) else { return E_INVALIDARG };
    let r = face_glyph_metrics(this, glyphs, n, out, sideways);
    if r < 0 {
        return r;
    }
    for i in 0..n as usize {
        // DWRITE_GLYPH_METRICS: linker Rand, Breite, rechter Rand, oben, Höhe, unten, Ursprung
        let p = out.add(28 * i) as *mut [i32; 7];
        let mut v = p.read_unaligned();
        let width = to_grid(v[1], f.units_per_em() as f32, size);
        v[2] += width - v[1];
        v[1] = width;
        p.write_unaligned(v);
    }
    S_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    fn polygon(p: &[Point]) -> Vec<(Point, Point)> {
        (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()])).collect()
    }

    #[test]
    fn deckung_ist_die_flaeche() {
        // Rechteck von 1,25/0,5 bis 3,5/2: Randspalten und obere Zeile anteilig
        let c = coverage(&polygon(&[(1.25, 0.5), (3.5, 0.5), (3.5, 2.0), (1.25, 2.0)]), 5, 3);
        let want = [0.0, 0.375, 0.5, 0.25, 0.0, 0.0, 0.75, 1.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        assert!(c.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-5), "{c:?}");
        // Schräge Kanten: Summe der Deckung = Fläche des Dreiecks, egal in welcher Umlaufrichtung
        let mut t = vec![(0.3, 0.2), (9.1, 3.7), (2.6, 7.9)];
        let area = ((9.1 - 0.3) * (7.9 - 0.2) - (2.6 - 0.3) * (3.7 - 0.2f32)) / 2.0;
        for _ in 0..2 {
            let sum: f32 = coverage(&polygon(&t), 10, 8).iter().sum();
            assert!((sum - area).abs() < 1e-3, "{sum} statt {area}");
            t.reverse();
        }
    }

    #[test]
    fn bild_und_rechteck_passen_zusammen() {
        let lines = polygon(&[(1.0, 1.0), (3.0, 1.0), (3.0, 4.0), (1.0, 4.0)]);
        let gray = Analysis { lines: lines.clone(), aliased: false, single: true };
        assert_eq!(gray.bounds(), [1, 1, 3, 4]);
        assert_eq!(gray.texture([0, 0, 4, 2]), [0, 0, 0, 0, 0, 255, 255, 0]);
        let color = Analysis { lines, aliased: false, single: false };
        assert_eq!(color.bounds(), [0, 1, 4, 4]);
        let row = &color.texture([0, 1, 4, 2]);
        assert_eq!(row.len(), 12);
        assert_eq!((row[0], row[1], row[2]), (0, 28, 85));
        assert_eq!((row[5], row[6]), (255, 255));
        assert_eq!(Analysis::default().bounds(), [0; 4]);
    }

    #[test]
    fn kurven_enden_am_ziel() {
        let mut out = Vec::new();
        let mut c = Collector { map: |x, y| (x, y), last: (0.0, 0.0), out: &mut out };
        c.move_to(0.0, 0.0);
        c.quad_to(10.0, 0.0, 10.0, 10.0);
        c.close();
        let l = flatten(&out, |p| p);
        assert!(l.len() > 5);
        assert_eq!(l.last().unwrap(), &((10.0, 10.0), (0.0, 0.0)));
        // Mitte der quadratischen Kurve: (7,5 / 2,5)
        let near = l.iter().map(|s| (s.0 .0 - 7.5).hypot(s.0 .1 - 2.5)).fold(f32::MAX, f32::min);
        assert!(near < 1.0, "{near}");
    }
}
