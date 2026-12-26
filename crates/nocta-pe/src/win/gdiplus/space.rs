//! Räume von GDI+: Matrizen, Regionen, Ausschneidebereiche, Seiteneinheiten und gemerkte Zustände.
//!
//! Quellen: Microsoft-Dokumentation „Matrix Functions (GDI+)“, „Region Functions (GDI+)“, „Graphics Functions
//! (GDI+)“, „CombineMode“, „Unit“, „Graphics::Save“, „Graphics::BeginContainer“.
//! Eine Region merkt sich Umrisse und ihre Verknüpfung; erst mit einer Abbildung werden daraus Pixel.

use super::super::gdi32::region::{self as spans, R};
use super::*;

// CombineMode
const REPLACE: i32 = 0;
/// Was GDI+ als unendlich meldet
const UNIVERSE: (f32, f32, f32, f32) = (-4_194_304.0, -4_194_304.0, 8_388_608.0, 8_388_608.0);
const ALL: R = (-4_194_304, -4_194_304, 4_194_304, 4_194_304);

/// Einstellungen eines Grafikkontexts, die Save/Restore und Container sichern
#[derive(Clone)]
pub(super) struct View {
    pub smoothing: i32,
    pub interp: i32,
    pub pixel_offset: i32,
    pub copy: bool,
    pub quality: i32,
    pub text_hint: i32,
    pub world: Matrix,
    pub unit: i32,
    pub scale: f32,
    /// Lage des Containers auf dem Ziel
    pub base: Matrix,
    /// Ausschneidebereich in Pixeln des Ziels; `None`: unbegrenzt
    pub clip: Option<Vec<R>>,
    /// Ausschneidebereich des umgebenden Containers
    pub outer: Option<Vec<R>>,
}
impl View {
    pub fn new() -> View {
        View {
            smoothing: 0,
            interp: 0,
            pixel_offset: 0,
            copy: false,
            quality: 0,
            text_hint: 0,
            world: Matrix::IDENTITY,
            unit: 1,
            scale: 1.0,
            base: Matrix::IDENTITY,
            clip: None,
            outer: None,
        }
    }
    /// Seite → Pixel des Ziels
    fn page(&self) -> Matrix {
        let k = unit_pixels(self.unit) * self.scale;
        Matrix::scale(k, k).then(&self.base)
    }
    /// Welt → Pixel des Ziels
    pub fn device(&self) -> Matrix {
        self.world.then(&self.page())
    }
    pub fn visible(&self) -> Option<Vec<R>> {
        match (&self.clip, &self.outer) {
            (Some(a), Some(b)) => Some(spans::intersect(a, b)),
            (a, b) => a.as_ref().or(b.as_ref()).cloned(),
        }
    }
    /// Versatz ganzzahliger Koordinaten zur Pixelmitte
    pub fn centre(&self) -> f32 {
        if matches!(self.pixel_offset, 2 | 4) {
            0.0
        } else {
            0.5
        }
    }
}
/// Pixel je Einheit bei 96 dpi (Unit: World, Display, Pixel, Point, Inch, Document, Millimeter)
pub(super) fn unit_pixels(unit: i32) -> f32 {
    match unit {
        3 => 96.0 / 72.0,
        4 => 96.0,
        5 => 96.0 / 300.0,
        6 => 96.0 / 25.4,
        _ => 1.0,
    }
}

pub(super) fn view(g: usize) -> Option<View> {
    with(|t| match t.objs.get(&g) {
        Some(Obj::Graphics(x)) => Some(x.v.clone()),
        _ => None,
    })
}
// ---- Matrizen ----------------------------------------------------------------------------------------------

pub(super) fn matrix(m: usize) -> Option<Matrix> {
    with(|t| match t.objs.get(&m) {
        Some(Obj::Matrix(m)) => Some(*m),
        _ => None,
    })
}
/// Matrix, die auch fehlen darf (NULL: keine Abbildung)
fn optional(m: usize) -> Option<Matrix> {
    if m == 0 {
        Some(Matrix::IDENTITY)
    } else {
        matrix(m)
    }
}
fn change(m: usize, f: impl FnOnce(Matrix) -> Option<Matrix>) -> u32 {
    with(|t| match t.objs.get_mut(&m) {
        Some(Obj::Matrix(x)) => match f(*x) {
            Some(n) => {
                *x = n;
                OK
            }
            None => INVALID_PARAMETER,
        },
        _ => INVALID_PARAMETER,
    })
}
/// `by` davor (MatrixOrderPrepend 0) oder dahinter (Append 1) anwenden
pub(super) fn combine(m: Matrix, by: Matrix, order: i32) -> Option<Matrix> {
    match order {
        0 => Some(by.then(&m)),
        1 => Some(m.then(&by)),
        _ => None,
    }
}
fn rotation(degrees: f32) -> Matrix {
    let (s, c) = degrees.to_radians().sin_cos();
    Matrix([c, s, -s, c, 0.0, 0.0])
}

unsafe extern "win64" fn GdipCreateMatrix(outp: *mut u8) -> u32 {
    out(outp, add(Obj::Matrix(Matrix::IDENTITY)))
}
unsafe extern "win64" fn GdipCreateMatrix2(a: f32, b: f32, c: f32, d: f32, x: f32, y: f32, outp: *mut u8) -> u32 {
    out(outp, add(Obj::Matrix(Matrix([a, b, c, d, x, y]))))
}
/// Abbildung, die das Rechteck auf ein Parallelogramm legt (Punkte: links oben, rechts oben, links unten)
unsafe extern "win64" fn GdipCreateMatrix3(rect: *const [f32; 4], pts: *const [[f32; 2]; 3], outp: *mut u8) -> u32 {
    if rect.is_null() || pts.is_null() {
        return INVALID_PARAMETER;
    }
    let ([x, y, w, h], p) = (rect.read_unaligned(), pts.read_unaligned());
    if w == 0.0 || h == 0.0 {
        return INVALID_PARAMETER;
    }
    out(outp, add(Obj::Matrix(onto((x, y, w, h), p))))
}
/// Rechteck (x, y, b, h) auf das Parallelogramm mit den Ecken links oben, rechts oben, links unten
pub(super) fn onto(r: (f32, f32, f32, f32), p: [[f32; 2]; 3]) -> Matrix {
    let across = [(p[1][0] - p[0][0]) / r.2, (p[1][1] - p[0][1]) / r.2];
    let down = [(p[2][0] - p[0][0]) / r.3, (p[2][1] - p[0][1]) / r.3];
    Matrix::shift(-r.0, -r.1).then(&Matrix([across[0], across[1], down[0], down[1], p[0][0], p[0][1]]))
}
unsafe extern "win64" fn GdipCloneMatrix(m: usize, outp: *mut u8) -> u32 {
    match matrix(m) {
        Some(m) => out(outp, add(Obj::Matrix(m))),
        None => INVALID_PARAMETER,
    }
}
extern "win64" fn GdipDeleteMatrix(m: usize) -> u32 {
    remove(m, |o| matches!(o, Obj::Matrix(_)))
}
unsafe extern "win64" fn GdipGetMatrixElements(m: usize, to: *mut [f32; 6]) -> u32 {
    match matrix(m) {
        Some(m) if !to.is_null() => {
            to.write_unaligned(m.0);
            OK
        }
        _ => INVALID_PARAMETER,
    }
}
extern "win64" fn GdipSetMatrixElements(m: usize, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) -> u32 {
    change(m, |_| Some(Matrix([a, b, c, d, x, y])))
}
extern "win64" fn GdipMultiplyMatrix(m: usize, by: usize, order: i32) -> u32 {
    let Some(b) = matrix(by) else { return INVALID_PARAMETER };
    change(m, |m| combine(m, b, order))
}
extern "win64" fn GdipTranslateMatrix(m: usize, x: f32, y: f32, order: i32) -> u32 {
    change(m, |m| combine(m, Matrix::shift(x, y), order))
}
extern "win64" fn GdipScaleMatrix(m: usize, x: f32, y: f32, order: i32) -> u32 {
    change(m, |m| combine(m, Matrix::scale(x, y), order))
}
extern "win64" fn GdipRotateMatrix(m: usize, degrees: f32, order: i32) -> u32 {
    change(m, |m| combine(m, rotation(degrees), order))
}
extern "win64" fn GdipInvertMatrix(m: usize) -> u32 {
    change(m, |m| m.invert())
}
unsafe extern "win64" fn GdipIsMatrixIdentity(m: usize, yes: *mut i32) -> u32 {
    match matrix(m) {
        Some(m) if !yes.is_null() => {
            yes.write_unaligned((m == Matrix::IDENTITY) as i32);
            OK
        }
        _ => INVALID_PARAMETER,
    }
}
unsafe fn map_floats(m: Matrix, p: *mut [f32; 2], n: i32) -> u32 {
    if p.is_null() || n <= 0 {
        return INVALID_PARAMETER;
    }
    for k in 0..n as usize {
        let [x, y] = p.add(k).read_unaligned();
        let (x, y) = m.map((x, y));
        p.add(k).write_unaligned([x, y]);
    }
    OK
}
unsafe fn map_ints(m: Matrix, p: *mut [i32; 2], n: i32) -> u32 {
    if p.is_null() || n <= 0 {
        return INVALID_PARAMETER;
    }
    for k in 0..n as usize {
        let [x, y] = p.add(k).read_unaligned();
        let (x, y) = m.map((x as f32, y as f32));
        p.add(k).write_unaligned([x.round() as i32, y.round() as i32]);
    }
    OK
}
unsafe extern "win64" fn GdipTransformMatrixPoints(m: usize, p: *mut [f32; 2], n: i32) -> u32 {
    matrix(m).map_or(INVALID_PARAMETER, |m| map_floats(m, p, n))
}
unsafe extern "win64" fn GdipTransformMatrixPointsI(m: usize, p: *mut [i32; 2], n: i32) -> u32 {
    matrix(m).map_or(INVALID_PARAMETER, |m| map_ints(m, p, n))
}

// ---- Abbildung des Grafikkontexts --------------------------------------------------------------------------

fn turn(g: usize, by: Matrix, order: i32) -> u32 {
    let Some(new) = view(g).and_then(|v| combine(v.world, by, order)) else { return INVALID_PARAMETER };
    gfx_set(g, |x| x.world = new)
}
extern "win64" fn GdipSetWorldTransform(g: usize, m: usize) -> u32 {
    match matrix(m) {
        // Mit einer Matrix ohne Umkehrung lässt sich nichts malen, Windows lehnt sie ab
        Some(m) if m.invert().is_some() => gfx_set(g, |x| x.world = m),
        _ => INVALID_PARAMETER,
    }
}
extern "win64" fn GdipGetWorldTransform(g: usize, m: usize) -> u32 {
    let Some(v) = view(g) else { return INVALID_PARAMETER };
    change(m, |_| Some(v.world))
}
extern "win64" fn GdipResetWorldTransform(g: usize) -> u32 {
    gfx_set(g, |x| x.world = Matrix::IDENTITY)
}
extern "win64" fn GdipMultiplyWorldTransform(g: usize, m: usize, order: i32) -> u32 {
    matrix(m).map_or(INVALID_PARAMETER, |m| turn(g, m, order))
}
extern "win64" fn GdipTranslateWorldTransform(g: usize, x: f32, y: f32, order: i32) -> u32 {
    turn(g, Matrix::shift(x, y), order)
}
extern "win64" fn GdipScaleWorldTransform(g: usize, x: f32, y: f32, order: i32) -> u32 {
    if x == 0.0 || y == 0.0 {
        return INVALID_PARAMETER;
    }
    turn(g, Matrix::scale(x, y), order)
}
extern "win64" fn GdipRotateWorldTransform(g: usize, degrees: f32, order: i32) -> u32 {
    turn(g, rotation(degrees), order)
}
/// UnitWorld (0) ist als Seiteneinheit verboten
extern "win64" fn GdipSetPageUnit(g: usize, unit: i32) -> u32 {
    if !(1..=6).contains(&unit) {
        return INVALID_PARAMETER;
    }
    gfx_set(g, |x| x.unit = unit)
}
extern "win64" fn GdipSetPageScale(g: usize, scale: f32) -> u32 {
    if !(scale > 0.0 && scale.is_finite()) {
        return INVALID_PARAMETER;
    }
    gfx_set(g, |x| x.scale = scale)
}
unsafe extern "win64" fn GdipGetPageUnit(g: usize, to: *mut i32) -> u32 {
    gfx_get(g, to, |x| x.unit)
}
unsafe extern "win64" fn GdipGetPageScale(g: usize, to: *mut f32) -> u32 {
    give(to, view(g).map(|v| v.scale))
}
unsafe extern "win64" fn GdipGetDpiX(g: usize, to: *mut f32) -> u32 {
    give(to, view(g).map(|_| 96.0))
}
unsafe extern "win64" fn GdipGetDpiY(g: usize, to: *mut f32) -> u32 {
    give(to, view(g).map(|_| 96.0))
}
extern "win64" fn GdipSetCompositingQuality(g: usize, m: i32) -> u32 {
    gfx_set(g, |x| x.quality = m)
}
extern "win64" fn GdipSetTextRenderingHint(g: usize, m: i32) -> u32 {
    if !(0..=5).contains(&m) {
        return INVALID_PARAMETER;
    }
    gfx_set(g, |x| x.text_hint = m)
}
unsafe extern "win64" fn GdipGetTextRenderingHint(g: usize, to: *mut i32) -> u32 {
    gfx_get(g, to, |x| x.text_hint)
}
/// Abbildung zwischen Welt (0), Seite (1) und Gerät (2)
fn between(g: usize, to: i32, from: i32) -> Option<Matrix> {
    let v = view(g)?;
    let device = |space: i32| match space {
        0 => Some(v.device()),
        1 => Some(v.page()),
        2 => Some(Matrix::IDENTITY),
        _ => None,
    };
    Some(device(from)?.then(&device(to)?.invert()?))
}
unsafe extern "win64" fn GdipTransformPoints(g: usize, to: i32, from: i32, p: *mut [f32; 2], n: i32) -> u32 {
    between(g, to, from).map_or(INVALID_PARAMETER, |m| map_floats(m, p, n))
}
unsafe extern "win64" fn GdipTransformPointsI(g: usize, to: i32, from: i32, p: *mut [i32; 2], n: i32) -> u32 {
    between(g, to, from).map_or(INVALID_PARAMETER, |m| map_ints(m, p, n))
}
/// Gezeichnet wird sofort, zu leeren gibt es nichts
extern "win64" fn GdipFlush(g: usize, _intention: i32) -> u32 {
    view(g).map_or(INVALID_PARAMETER, |_| OK)
}

// ---- Gemerkte Zustände -------------------------------------------------------------------------------------

/// Zustand merken und einen neuen daraus machen; liefert die Kennung
fn push(g: usize, next: impl FnOnce(&View) -> View) -> Option<u32> {
    with(|t| match t.objs.get_mut(&g) {
        Some(Obj::Graphics(x)) => {
            let id = x.saved.last().map_or(1, |s| s.0 + 1);
            let new = next(&x.v);
            x.saved.push((id, std::mem::replace(&mut x.v, new)));
            Some(id)
        }
        _ => None,
    })
}
/// Bis zu dieser Kennung zurück; spätere fallen weg. Eine unbekannte ändert nichts.
fn pop(g: usize, id: u32) -> u32 {
    with(|t| match t.objs.get_mut(&g) {
        Some(Obj::Graphics(x)) => {
            if let Some(at) = x.saved.iter().position(|s| s.0 == id) {
                x.v = x.saved[at].1.clone();
                x.saved.truncate(at);
            }
            OK
        }
        _ => INVALID_PARAMETER,
    })
}
unsafe fn give_state(to: *mut u32, id: Option<u32>) -> u32 {
    match id {
        Some(id) => {
            to.write_unaligned(id);
            OK
        }
        None => INVALID_PARAMETER,
    }
}
unsafe extern "win64" fn GdipSaveGraphics(g: usize, to: *mut u32) -> u32 {
    if to.is_null() {
        return INVALID_PARAMETER;
    }
    give_state(to, push(g, |v| v.clone()))
}
extern "win64" fn GdipRestoreGraphics(g: usize, id: u32) -> u32 {
    pop(g, id)
}
/// Neuer Container: Die bisherige Abbildung und der Ausschnitt gelten außen weiter, innen beginnt alles neu
fn inner(v: &View, fit: Matrix) -> View {
    View { base: fit.then(&v.device()), outer: v.visible(), ..View::new() }
}
unsafe extern "win64" fn GdipBeginContainer2(g: usize, to: *mut u32) -> u32 {
    if to.is_null() {
        return INVALID_PARAMETER;
    }
    give_state(to, push(g, |v| inner(v, Matrix::IDENTITY)))
}
/// Container, in dem `src` (in `unit`) auf `dst` liegt
unsafe extern "win64" fn GdipBeginContainer(g: usize, dst: *const [f32; 4], src: *const [f32; 4], unit: i32, to: *mut u32) -> u32 {
    if to.is_null() || dst.is_null() || src.is_null() || !(2..=6).contains(&unit) {
        return INVALID_PARAMETER;
    }
    let k = unit_pixels(unit);
    let (d, s) = (dst.read_unaligned(), src.read_unaligned().map(|v| v * k));
    if s[2] == 0.0 || s[3] == 0.0 {
        return INVALID_PARAMETER;
    }
    let fit = onto((s[0], s[1], s[2], s[3]), [[d[0], d[1]], [d[0] + d[2], d[1]], [d[0], d[1] + d[3]]]);
    give_state(to, push(g, |v| inner(v, fit)))
}
extern "win64" fn GdipEndContainer(g: usize, id: u32) -> u32 {
    pop(g, id)
}

// ---- Regionen ----------------------------------------------------------------------------------------------

#[derive(Clone)]
pub(super) enum Region {
    Infinite,
    Empty,
    /// Umrisse (Winding?)
    Shape(Vec<Vec<(f32, f32)>>, bool),
    /// Pixel eines HRGN
    Pixels(Vec<R>),
    Both(Box<Region>, Box<Region>, i32),
    Moved(Box<Region>, Matrix),
}
impl Region {
    fn rect(x: f32, y: f32, w: f32, h: f32) -> Region {
        // Negative Maße zählen nach links und oben
        let (x, w) = if w < 0.0 { (x + w, -w) } else { (x, w) };
        let (y, h) = if h < 0.0 { (y + h, -h) } else { (y, h) };
        if w == 0.0 || h == 0.0 {
            Region::Empty
        } else {
            Region::Shape(vec![corners(x, y, w, h)], false)
        }
    }
    fn with(self, other: Region, mode: i32) -> Region {
        match mode {
            REPLACE => other,
            _ => Region::Both(Box::new(self), Box::new(other), mode),
        }
    }
    /// Pixel (Mitte innen) nach der Abbildung `m`
    fn pixels(&self, m: &Matrix) -> Vec<R> {
        match self {
            Region::Infinite => vec![ALL],
            Region::Empty => Vec::new(),
            Region::Shape(figs, winding) => shape_pixels(figs, *winding, m),
            Region::Pixels(v) => {
                let corner = |r: &R| corners(r.0 as f32, r.1 as f32, (r.2 - r.0) as f32, (r.3 - r.1) as f32);
                if *m == Matrix::IDENTITY {
                    v.clone()
                } else {
                    v.iter().fold(Vec::new(), |all, r| spans::union(&all, &shape_pixels(&[corner(r)], false, m)))
                }
            }
            Region::Both(a, b, mode) => join(&a.pixels(m), &b.pixels(m), *mode),
            Region::Moved(r, by) => r.pixels(&by.then(m)),
        }
    }
}
fn join(a: &[R], b: &[R], mode: i32) -> Vec<R> {
    match mode {
        REPLACE => b.to_vec(),
        1 => spans::intersect(a, b),
        2 => spans::union(a, b),
        3 => spans::union(&spans::diff(a, b), &spans::diff(b, a)),
        4 => spans::diff(a, b),
        _ => spans::diff(b, a),
    }
}
/// Umrisse als Rechtecke aus ganzen Pixeln
fn shape_pixels(figs: &[Vec<(f32, f32)>], winding: bool, m: &Matrix) -> Vec<R> {
    let figs: Vec<Vec<(f32, f32)>> = figs.iter().map(|f| f.iter().map(|&p| m.map(p)).collect()).collect();
    if let [f] = &figs[..] {
        if f.len() == 4 && f[0].1 == f[1].1 && f[1].0 == f[2].0 && f[2].1 == f[3].1 && f[3].0 == f[0].0 {
            let at = |v: f32| (v - 0.5).ceil() as i32;
            let r = (at(f[0].0.min(f[2].0)), at(f[0].1.min(f[2].1)), at(f[0].0.max(f[2].0)), at(f[0].1.max(f[2].1)));
            return if r.0 < r.2 && r.1 < r.3 { vec![r] } else { Vec::new() };
        }
    }
    let Some(b) = bounds(&figs) else { return Vec::new() };
    let edge = |v: f32| v.clamp(-32_768.0, 32_768.0) as i32;
    let area = (edge(b.0.floor()), edge(b.1.floor()), edge(b.2.ceil()), edge(b.3.ceil()));
    let mut v: Vec<R> = Vec::new();
    fill_polys(&figs, winding, false, area, &mut |x, y, _| match v.last_mut() {
        Some(r) if r.1 == y && r.2 == x => r.2 += 1,
        _ => v.push((x, y, x + 1, y + 1)),
    });
    v
}
/// Umschließendes Rechteck (links, oben, rechts, unten)
pub(super) fn bounds(figs: &[Vec<(f32, f32)>]) -> Option<(f32, f32, f32, f32)> {
    let mut all = figs.iter().flatten();
    let f = *all.next()?;
    Some(all.fold((f.0, f.1, f.0, f.1), |b, p| (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1))))
}

fn region(r: usize) -> Option<Region> {
    with(|t| match t.objs.get(&r) {
        Some(Obj::Region(r)) => Some(r.clone()),
        _ => None,
    })
}
fn change_region(r: usize, f: impl FnOnce(Region) -> Region) -> u32 {
    with(|t| match t.objs.get_mut(&r) {
        Some(Obj::Region(x)) => {
            let old = std::mem::replace(x, Region::Empty);
            *x = f(old);
            OK
        }
        _ => INVALID_PARAMETER,
    })
}
fn path_region(p: usize) -> Option<Region> {
    path(p, |x| Region::Shape(x.figures.iter().map(|f| f.0.clone()).collect(), x.winding))
}
unsafe fn rect_region(p: *const [f32; 4]) -> Option<Region> {
    if p.is_null() {
        return None;
    }
    let [x, y, w, h] = p.read_unaligned();
    Some(Region::rect(x, y, w, h))
}
unsafe fn new_region(r: Option<Region>, outp: *mut u8) -> u32 {
    match r {
        Some(r) if !outp.is_null() => out(outp, add(Obj::Region(r))),
        _ => INVALID_PARAMETER,
    }
}
fn hrgn(h: usize) -> Option<Region> {
    super::super::gdi32::region_box(h)?;
    Some(Region::Pixels(spans::rects(h)))
}

unsafe extern "win64" fn GdipCreateRegion(outp: *mut u8) -> u32 {
    new_region(Some(Region::Infinite), outp)
}
unsafe extern "win64" fn GdipCreateRegionRect(r: *const [f32; 4], outp: *mut u8) -> u32 {
    new_region(rect_region(r), outp)
}
unsafe extern "win64" fn GdipCreateRegionPath(p: usize, outp: *mut u8) -> u32 {
    new_region(path_region(p), outp)
}
unsafe extern "win64" fn GdipCreateRegionHrgn(h: usize, outp: *mut u8) -> u32 {
    new_region(hrgn(h), outp)
}
unsafe extern "win64" fn GdipCloneRegion(r: usize, outp: *mut u8) -> u32 {
    new_region(region(r), outp)
}
extern "win64" fn GdipDeleteRegion(r: usize) -> u32 {
    remove(r, |o| matches!(o, Obj::Region(_)))
}
extern "win64" fn GdipSetInfinite(r: usize) -> u32 {
    change_region(r, |_| Region::Infinite)
}
extern "win64" fn GdipSetEmpty(r: usize) -> u32 {
    change_region(r, |_| Region::Empty)
}
fn merge(r: usize, with: Option<Region>, mode: i32) -> u32 {
    match with {
        Some(o) if (0..=5).contains(&mode) => change_region(r, |x| x.with(o, mode)),
        _ => INVALID_PARAMETER,
    }
}
unsafe extern "win64" fn GdipCombineRegionRect(r: usize, rect: *const [f32; 4], mode: i32) -> u32 {
    merge(r, rect_region(rect), mode)
}
extern "win64" fn GdipCombineRegionPath(r: usize, p: usize, mode: i32) -> u32 {
    merge(r, path_region(p), mode)
}
extern "win64" fn GdipCombineRegionRegion(r: usize, other: usize, mode: i32) -> u32 {
    merge(r, region(other), mode)
}
extern "win64" fn GdipTranslateRegion(r: usize, x: f32, y: f32) -> u32 {
    change_region(r, |r| Region::Moved(Box::new(r), Matrix::shift(x, y)))
}
extern "win64" fn GdipTransformRegion(r: usize, m: usize) -> u32 {
    let Some(m) = matrix(m) else { return INVALID_PARAMETER };
    change_region(r, |r| Region::Moved(Box::new(r), m))
}
/// Abbildung eines Kontexts, der auch fehlen darf
fn device_of(g: usize) -> Option<Matrix> {
    if g == 0 {
        Some(Matrix::IDENTITY)
    } else {
        view(g).map(|v| v.device())
    }
}
unsafe extern "win64" fn GdipIsVisibleRegionRect(r: usize, x: f32, y: f32, w: f32, h: f32, g: usize, yes: *mut i32) -> u32 {
    let (Some(r), Some(m)) = (region(r), device_of(g)) else { return INVALID_PARAMETER };
    if yes.is_null() {
        return INVALID_PARAMETER;
    }
    let hit = spans::intersect(&r.pixels(&m), &Region::rect(x, y, w, h).pixels(&m));
    yes.write_unaligned(!hit.is_empty() as i32);
    OK
}
/// Kopie als GDI-Region in Pixeln; eine unendliche hat keine (NULL)
unsafe extern "win64" fn GdipGetRegionHRgn(r: usize, g: usize, to: *mut u8) -> u32 {
    let (Some(r), Some(m)) = (region(r), device_of(g)) else { return INVALID_PARAMETER };
    let v = r.pixels(&m);
    out(to, if v == [ALL] { 0 } else { spans::new_region(v) })
}
extern "win64" fn GdipFillRegion(g: usize, brush: usize, r: usize) -> u32 {
    let (Some(r), Some(v)) = (region(r), view(g)) else { return INVALID_PARAMETER };
    let Some(brush) = brush_of(brush) else { return INVALID_PARAMETER };
    let paint = brush.painter(&v);
    render(g, |b, _, put| {
        for r in spans::intersect(&r.pixels(&v.device()), &[b]) {
            for y in r.1..r.3 {
                for x in r.0..r.2 {
                    put(x, y, paint(x, y), 1.0);
                }
            }
        }
    })
}

// ---- Ausschneidebereich ------------------------------------------------------------------------------------

fn clip(g: usize, by: Vec<R>, mode: i32) -> u32 {
    if !(0..=5).contains(&mode) {
        return INVALID_PARAMETER;
    }
    gfx_set(g, |v| {
        let old = v.clip.take().unwrap_or_else(|| vec![ALL]);
        v.clip = Some(join(&old, &by, mode)).filter(|n| n[..] != [ALL]);
    })
}
fn clip_shape(g: usize, by: Option<Region>, mode: i32) -> u32 {
    let (Some(by), Some(v)) = (by, view(g)) else { return INVALID_PARAMETER };
    clip(g, by.pixels(&v.device()), mode)
}
extern "win64" fn GdipSetClipRect(g: usize, x: f32, y: f32, w: f32, h: f32, mode: i32) -> u32 {
    clip_shape(g, Some(Region::rect(x, y, w, h)), mode)
}
extern "win64" fn GdipSetClipRectI(g: usize, x: i32, y: i32, w: i32, h: i32, mode: i32) -> u32 {
    GdipSetClipRect(g, x as f32, y as f32, w as f32, h as f32, mode)
}
extern "win64" fn GdipSetClipPath(g: usize, p: usize, mode: i32) -> u32 {
    clip_shape(g, path_region(p), mode)
}
extern "win64" fn GdipSetClipRegion(g: usize, r: usize, mode: i32) -> u32 {
    clip_shape(g, region(r), mode)
}
/// Ein HRGN liegt schon in Pixeln
extern "win64" fn GdipSetClipHrgn(g: usize, h: usize, mode: i32) -> u32 {
    hrgn(h).map_or(INVALID_PARAMETER, |r| clip(g, r.pixels(&Matrix::IDENTITY), mode))
}
extern "win64" fn GdipResetClip(g: usize) -> u32 {
    gfx_set(g, |v| v.clip = None)
}
extern "win64" fn GdipTranslateClip(g: usize, x: f32, y: f32) -> u32 {
    let Some(v) = view(g) else { return INVALID_PARAMETER };
    let m = v.device();
    let Some(old) = v.clip else { return OK };
    let (a, b) = (m.map((0.0, 0.0)), m.map((x, y)));
    let (dx, dy) = ((b.0 - a.0).round() as i32, (b.1 - a.1).round() as i32);
    gfx_set(g, |v| v.clip = Some(old.iter().map(|r| (r.0 + dx, r.1 + dy, r.2 + dx, r.3 + dy)).collect()))
}
extern "win64" fn GdipGetClip(g: usize, r: usize) -> u32 {
    let Some(v) = view(g) else { return INVALID_PARAMETER };
    let Some(back) = v.device().invert() else { return GENERIC_ERROR };
    change_region(r, |_| match v.clip {
        Some(c) => Region::Moved(Box::new(Region::Pixels(c)), back),
        None => Region::Infinite,
    })
}
/// Umschließendes Rechteck des sichtbaren Teils in Weltkoordinaten
unsafe extern "win64" fn GdipGetVisibleClipBounds(g: usize, to: *mut [f32; 4]) -> u32 {
    let Some(v) = view(g) else { return INVALID_PARAMETER };
    if to.is_null() {
        return INVALID_PARAMETER;
    }
    let mut area = None;
    let r = render(g, |b, _, _| area = Some(b));
    let (Some(area), Some(back)) = (area, v.device().invert()) else { return r };
    let seen = spans::intersect(&v.visible().unwrap_or_else(|| vec![ALL]), &[area]);
    let points: Vec<_> = seen.iter().flat_map(|r| [(r.0, r.1), (r.2, r.1), (r.2, r.3), (r.0, r.3)]).collect();
    let points = points.into_iter().map(|(x, y)| back.map((x as f32, y as f32))).collect();
    let b = bounds(&[points]).unwrap_or_default();
    to.write_unaligned([b.0, b.1, b.2 - b.0, b.3 - b.1]);
    OK
}

// ---- Maße und Treffer von Pfaden ---------------------------------------------------------------------------

/// Umschließendes Rechteck, auf Wunsch abgebildet und um die Breite eines Stifts größer
unsafe extern "win64" fn GdipGetPathWorldBounds(p: usize, to: *mut [f32; 4], m: usize, pen: usize) -> u32 {
    let (Some(figs), Some(m)) = (path(p, |x| x.figures.clone()), optional(m)) else { return INVALID_PARAMETER };
    if to.is_null() {
        return INVALID_PARAMETER;
    }
    let wide = if pen == 0 {
        0.0
    } else {
        let Some(p) = pen_of(pen) else { return INVALID_PARAMETER };
        p.width * m.stretch() / 2.0
    };
    let figs: Vec<Vec<(f32, f32)>> = figs.into_iter().map(|f| f.0.into_iter().map(|p| m.map(p)).collect()).collect();
    to.write_unaligned(match bounds(&figs) {
        Some(b) => [b.0 - wide, b.1 - wide, b.2 - b.0 + 2.0 * wide, b.3 - b.1 + 2.0 * wide],
        None => [0.0; 4],
    });
    OK
}
unsafe extern "win64" fn GdipGetPathWorldBoundsI(p: usize, to: *mut [i32; 4], m: usize, pen: usize) -> u32 {
    let mut f = [0f32; 4];
    if to.is_null() {
        return INVALID_PARAMETER;
    }
    let r = GdipGetPathWorldBounds(p, &mut f, m, pen);
    if r == OK {
        let (l, t) = (f[0].floor(), f[1].floor());
        to.write_unaligned([l as i32, t as i32, ((f[0] + f[2]).ceil() - l) as i32, ((f[1] + f[3]).ceil() - t) as i32]);
    }
    r
}
/// Liegt der Punkt in den Umrissen? (gerade-ungerade oder Umlaufzahl)
fn inside(figs: &[Vec<(f32, f32)>], winding: bool, p: (f32, f32)) -> bool {
    let mut turns = 0;
    for f in figs {
        for k in 0..f.len() {
            let (a, b) = (f[k], f[(k + 1) % f.len()]);
            if (a.1 <= p.1) != (b.1 <= p.1) && p.0 < a.0 + (p.1 - a.1) * (b.0 - a.0) / (b.1 - a.1) {
                turns += if a.1 < b.1 { 1 } else { -1 };
            }
        }
    }
    if winding {
        turns != 0
    } else {
        turns % 2 != 0
    }
}
unsafe extern "win64" fn GdipIsVisiblePathPoint(p: usize, x: f32, y: f32, g: usize, yes: *mut i32) -> u32 {
    let hit = path(p, |o| inside(&o.figures.iter().map(|f| f.0.clone()).collect::<Vec<_>>(), o.winding, (x, y)));
    match hit {
        Some(hit) if !yes.is_null() && device_of(g).is_some() => {
            yes.write_unaligned(hit as i32);
            OK
        }
        _ => INVALID_PARAMETER,
    }
}
unsafe extern "win64" fn GdipIsVisiblePathPointI(p: usize, x: i32, y: i32, g: usize, yes: *mut i32) -> u32 {
    GdipIsVisiblePathPoint(p, x as f32, y as f32, g, yes)
}
/// Liegt der Punkt auf dem Strich eines Stifts entlang des Pfads?
unsafe extern "win64" fn GdipIsOutlineVisiblePathPoint(p: usize, x: f32, y: f32, pen: usize, g: usize, yes: *mut i32) -> u32 {
    let (Some(figs), Some(pen), Some(_)) = (path(p, |x| x.figures.clone()), pen_of(pen), device_of(g)) else {
        return INVALID_PARAMETER;
    };
    if yes.is_null() {
        return INVALID_PARAMETER;
    }
    let hit = figs.iter().any(|(pts, closed)| inside(&pen.outline(pts, *closed, pen.width), true, (x, y)));
    yes.write_unaligned(hit as i32);
    OK
}
unsafe extern "win64" fn GdipIsOutlineVisiblePathPointI(p: usize, x: i32, y: i32, pen: usize, g: usize, yes: *mut i32) -> u32 {
    GdipIsOutlineVisiblePathPoint(p, x as f32, y as f32, pen, g, yes)
}
extern "win64" fn GdipTransformPath(p: usize, m: usize) -> u32 {
    let Some(m) = optional(m) else { return INVALID_PARAMETER };
    path(p, |x| x.figures.iter_mut().flat_map(|f| &mut f.0).for_each(|p| *p = m.map(*p))).map_or(INVALID_PARAMETER, |_| OK)
}
/// Grenzen eines unendlichen Bereichs, wie GetRegionBounds sie meldet
unsafe extern "win64" fn GdipGetRegionBounds(r: usize, g: usize, to: *mut [f32; 4]) -> u32 {
    let (Some(r), Some(v)) = (region(r), view(g)) else { return INVALID_PARAMETER };
    let Some(back) = v.device().invert() else { return GENERIC_ERROR };
    if to.is_null() {
        return INVALID_PARAMETER;
    }
    let px = r.pixels(&v.device());
    let b = if px == [ALL] {
        [UNIVERSE.0, UNIVERSE.1, UNIVERSE.2, UNIVERSE.3]
    } else {
        let points = px.iter().flat_map(|r| [(r.0, r.1), (r.2, r.1), (r.2, r.3), (r.0, r.3)]);
        let b = bounds(&[points.map(|(x, y)| back.map((x as f32, y as f32))).collect()]).unwrap_or_default();
        [b.0, b.1, b.2 - b.0, b.3 - b.1]
    };
    to.write_unaligned(b);
    OK
}

pub(super) fn exports() -> super::super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        GdipCreateMatrix,
        GdipCreateMatrix2,
        GdipCreateMatrix3,
        GdipCloneMatrix,
        GdipDeleteMatrix,
        GdipGetMatrixElements,
        GdipSetMatrixElements,
        GdipMultiplyMatrix,
        GdipTranslateMatrix,
        GdipScaleMatrix,
        GdipRotateMatrix,
        GdipInvertMatrix,
        GdipIsMatrixIdentity,
        GdipTransformMatrixPoints,
        GdipTransformMatrixPointsI,
        GdipSetWorldTransform,
        GdipGetWorldTransform,
        GdipResetWorldTransform,
        GdipMultiplyWorldTransform,
        GdipTranslateWorldTransform,
        GdipScaleWorldTransform,
        GdipRotateWorldTransform,
        GdipSetPageUnit,
        GdipSetPageScale,
        GdipGetPageUnit,
        GdipGetPageScale,
        GdipGetDpiX,
        GdipGetDpiY,
        GdipSetCompositingQuality,
        GdipSetTextRenderingHint,
        GdipGetTextRenderingHint,
        GdipTransformPoints,
        GdipTransformPointsI,
        GdipFlush,
        GdipSaveGraphics,
        GdipRestoreGraphics,
        GdipBeginContainer,
        GdipBeginContainer2,
        GdipEndContainer,
        GdipCreateRegion,
        GdipCreateRegionRect,
        GdipCreateRegionPath,
        GdipCreateRegionHrgn,
        GdipCloneRegion,
        GdipDeleteRegion,
        GdipSetInfinite,
        GdipSetEmpty,
        GdipCombineRegionRect,
        GdipCombineRegionPath,
        GdipCombineRegionRegion,
        GdipTranslateRegion,
        GdipTransformRegion,
        GdipIsVisibleRegionRect,
        GdipGetRegionHRgn,
        GdipGetRegionBounds,
        GdipFillRegion,
        GdipSetClipRect,
        GdipSetClipRectI,
        GdipSetClipPath,
        GdipSetClipRegion,
        GdipSetClipHrgn,
        GdipResetClip,
        GdipTranslateClip,
        GdipGetClip,
        GdipGetVisibleClipBounds,
        GdipGetPathWorldBounds,
        GdipGetPathWorldBoundsI,
        GdipIsVisiblePathPoint,
        GdipIsVisiblePathPointI,
        GdipIsOutlineVisiblePathPoint,
        GdipIsOutlineVisiblePathPointI,
        GdipTransformPath,
    ]
}
