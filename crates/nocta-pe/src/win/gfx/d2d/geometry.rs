//! Geometrien von Direct2D samt den Senken, über die ein Programm eigene Umrisse beschreibt.
//!
//! Quellen: Microsoft-Dokumentation „ID2D1Geometry“, „ID2D1PathGeometry1“, „ID2D1GeometrySink“,
//! „D2D1_FIGURE_BEGIN“, „D2D1_PATH_SEGMENT“, „Geometries Overview“.
//! Grenzen (KI-PE-077): Umrisse lassen sich nicht miteinander verrechnen, vergleichen oder von
//! Überschneidungen befreien (CombineWithGeometry, CompareWithGeometry, Outline).

use super::super::com::*;
use super::mesh;
use super::path::{self, Figure, Matrix, Path, Point, Segment};
use super::resources::{style_of, IRESOURCE};
use super::{get_factory, point, WRONG_STATE};
use crate::win::{comrest, heap};
use crate::wow;
use std::sync::{Arc, Mutex, OnceLock};

const IGEOMETRY: Iid = guid(0x2cd9_06a1, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);
const IRECTANGLE: Iid = guid(0x2cd9_06a2, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);
const IROUNDED: Iid = guid(0x2cd9_06a3, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);
const IELLIPSE: Iid = guid(0x2cd9_06a4, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);
const IPATH: Iid = guid(0x2cd9_06a5, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);
const IPATH1: Iid = guid(0x62ba_a2d2, 0xab54, 0x41b7, 0xb872_787e_0106_a421);
const IGROUP: Iid = guid(0x2cd9_06a6, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);
const ITRANSFORMED: Iid = guid(0x2cd9_06bb, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);
const ISIMPLE_SINK: Iid = guid(0x2cd9_069e, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);
const ISINK: Iid = guid(0x2cd9_069f, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);

/// Fertiger Umriss samt der Zahl der Strecken, wie das Programm sie angegeben hat
type Finished = OnceLock<(Path, u32)>;

pub enum Shape {
    /// D2D1_RECT_F
    Rectangle([f32; 4]),
    /// D2D1_ROUNDED_RECT
    Rounded([f32; 6]),
    /// D2D1_ELLIPSE
    Ellipse([f32; 4]),
    Group(Vec<Ref>, bool),
    Transformed(Ref, Matrix),
    Path(Arc<Finished>, Mutex<bool>),
}
pub struct Geometry {
    factory: Ref,
    shape: Shape,
    /// Umriss der festen Formen
    path: Path,
}
impl Class for Geometry {
    fn interfaces(&self) -> &'static [&'static Interface] {
        match self.shape {
            Shape::Rectangle(_) => const { &[&RECTANGLE] },
            Shape::Rounded(_) => const { &[&ROUNDED] },
            Shape::Ellipse(_) => const { &[&ELLIPSE] },
            Shape::Group(..) => const { &[&GROUP] },
            Shape::Transformed(..) => const { &[&TRANSFORMED] },
            Shape::Path(..) => const { &[&PATH] },
        }
    }
}
impl Geometry {
    /// `None`: eine der Quellen ist keine Geometrie von hier oder noch nicht fertig beschrieben
    pub unsafe fn new(factory: Ref, shape: Shape) -> Option<Geometry> {
        let path = match &shape {
            Shape::Rectangle(r) => Path::rect(*r),
            Shape::Rounded([l, t, r, b, x, y]) => Path::rounded([*l, *t, *r, *b], *x, *y),
            Shape::Ellipse([x, y, rx, ry]) => Path::ellipse((*x, *y), *rx, *ry),
            Shape::Group(list, winding) => {
                let mut all = Path { winding: *winding, ..Path::default() };
                let mut lines = Vec::new();
                for g in list {
                    let p = path_of(g.ptr())?;
                    all.figures.extend_from_slice(&p.figures);
                    lines.extend_from_slice(p.lines.as_ref().unwrap_or(&p.figures));
                }
                all.lines = Some(lines);
                all
            }
            Shape::Transformed(g, m) => path_of(g.ptr())?.map(m),
            Shape::Path(..) => Path::default(),
        };
        Some(Geometry { factory, shape, path })
    }
    pub fn path(&self) -> Option<&Path> {
        match &self.shape {
            Shape::Path(p, _) => p.get().map(|p| &p.0),
            _ => Some(&self.path),
        }
    }
}
/// Umriss hinter einer Geometrie des Programms
pub unsafe fn path_of<'a>(p: usize) -> Option<&'a Path> {
    ours::<Geometry>(p)?.path()
}

/// Tabelle einer Geometrie: ID2D1Resource, ID2D1Geometry und die eigenen Methoden dahinter
macro_rules! geometry {
    ($name:ident, [$($iid:expr),*], { $($f:expr => $a:literal),* $(,)? }) => {
        interface!($name, [IRESOURCE, IGEOMETRY, $($iid),*], {
            geometry_factory => b"ww",
            bounds => b"www",
            widened_bounds => b"wfwwfw",
            stroke_contains => b"wqfwwfw",
            fill_contains => b"wqwfw",
            compare => b"wwwfw",
            simplify => b"wwwfw",
            tessellate => b"wwfw",
            combine => b"wwwwfw",
            outline => b"wwfw",
            area => b"wwfw",
            length => b"wwfw",
            point_at => b"wfwfww",
            widen => b"wfwwfw",
            $($f => $a),*
        });
    };
}
geometry!(RECTANGLE, [IRECTANGLE], { get_shape => b"ww" });
geometry!(ROUNDED, [IROUNDED], { get_shape => b"ww" });
geometry!(ELLIPSE, [IELLIPSE], { get_shape => b"ww" });
geometry!(GROUP, [IGROUP], { group_mode => b"w", group_count => b"w", group_sources => b"www" });
geometry!(TRANSFORMED, [ITRANSFORMED], { transformed_source => b"ww", transformed_matrix => b"ww" });
geometry!(PATH, [IPATH, IPATH1], {
    path_open => b"ww",
    path_stream => b"ww",
    path_segments => b"ww",
    path_figures => b"ww",
    path_point_at => b"wfwwfw",
});

unsafe extern "win64" fn geometry_factory(this: usize, out: *mut u8) {
    get_factory(&data::<Geometry>(this).factory, out);
}
/// Umriss mit der Abbildung des Aufrufers
unsafe fn mapped(this: usize, m: *const [f32; 6]) -> Result<Path, HResult> {
    data::<Geometry>(this).path().map(|p| p.map(&Matrix::read(m))).ok_or(WRONG_STATE)
}
unsafe fn write<T>(out: *mut T, v: Result<T, HResult>) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    match v {
        Ok(v) => {
            out.write_unaligned(v);
            S_OK
        }
        Err(e) => e,
    }
}
unsafe extern "win64" fn bounds(this: usize, m: *const [f32; 6], out: *mut [f32; 4]) -> HResult {
    write(out, mapped(this, m).map(|p| p.bounds(0.01)))
}
/// Fläche des Strichs in den Koordinaten nach der Abbildung
unsafe fn stroked(this: usize, width: f32, style: usize, m: *const [f32; 6]) -> Result<Path, HResult> {
    let p = data::<Geometry>(this).path().ok_or(WRONG_STATE)?;
    Ok(path::stroke(p, width, &style_of(style), &Matrix::read(m)))
}
unsafe extern "win64" fn widened_bounds(
    this: usize,
    width: f32,
    style: usize,
    m: *const [f32; 6],
    flat: f32,
    out: *mut [f32; 4],
) -> HResult {
    write(out, stroked(this, width, style, m).map(|p| p.bounds(flat)))
}
unsafe extern "win64" fn stroke_contains(
    this: usize,
    at: u64,
    width: f32,
    style: usize,
    m: *const [f32; 6],
    flat: f32,
    out: *mut i32,
) -> HResult {
    write(out, stroked(this, width, style, m).map(|p| p.contains(point(at), flat) as i32))
}
unsafe extern "win64" fn fill_contains(this: usize, at: u64, m: *const [f32; 6], flat: f32, out: *mut i32) -> HResult {
    write(out, mapped(this, m).map(|p| p.contains(point(at), flat) as i32))
}
unsafe extern "win64" fn compare(_this: usize, _g: usize, _m: usize, _flat: f32, _out: usize) -> HResult {
    gap("Vergleichen von Umrissen (CompareWithGeometry)");
    E_NOTIMPL
}
unsafe extern "win64" fn tessellate(this: usize, m: *const [f32; 6], flat: f32, sink: usize) -> HResult {
    match mapped(this, m) {
        Ok(p) => mesh::emit(&mesh::triangles(&p, flat), sink),
        Err(e) => e,
    }
}
unsafe extern "win64" fn combine(_this: usize, _g: usize, _mode: u32, _m: usize, _flat: f32, _sink: usize) -> HResult {
    gap("Verrechnen von Umrissen (CombineWithGeometry)");
    E_NOTIMPL
}
unsafe extern "win64" fn outline(_this: usize, _m: usize, _flat: f32, _sink: usize) -> HResult {
    gap("Umriss ohne Überschneidungen (Outline)");
    E_NOTIMPL
}
/// D2D1_GEOMETRY_SIMPLIFICATION_OPTION: 0 Kurven und Strecken, 1 nur Strecken
unsafe extern "win64" fn simplify(this: usize, option: u32, m: *const [f32; 6], flat: f32, sink: usize) -> HResult {
    match mapped(this, m) {
        Ok(p) => emit(&p, sink, (option == 1).then_some(flat)),
        Err(e) => e,
    }
}
unsafe extern "win64" fn widen(this: usize, width: f32, style: usize, m: *const [f32; 6], _flat: f32, sink: usize) -> HResult {
    match stroked(this, width, style, m) {
        Ok(p) => emit(&p, sink, None),
        Err(e) => e,
    }
}
unsafe extern "win64" fn area(this: usize, m: *const [f32; 6], flat: f32, out: *mut f32) -> HResult {
    write(out, mapped(this, m).map(|p| p.area(flat)))
}
unsafe extern "win64" fn length(this: usize, m: *const [f32; 6], flat: f32, out: *mut f32) -> HResult {
    write(out, mapped(this, m).map(|p| p.length(flat)))
}
unsafe extern "win64" fn point_at(this: usize, length: f32, m: *const [f32; 6], flat: f32, at: *mut Point, way: *mut Point) -> HResult {
    let p = match mapped(this, m) {
        Ok(p) => p,
        Err(e) => return e,
    };
    let (a, w, _) = p.point_at(length, flat).unwrap_or(((f32::NAN, f32::NAN), (f32::NAN, f32::NAN), 0));
    if !at.is_null() {
        at.write_unaligned(a);
    }
    if !way.is_null() {
        way.write_unaligned(w);
    }
    S_OK
}

/// GetRect, GetRoundedRect, GetEllipse
unsafe extern "win64" fn get_shape(this: usize, out: *mut f32) {
    let v: &[f32] = match &data::<Geometry>(this).shape {
        Shape::Rectangle(v) | Shape::Ellipse(v) => v,
        Shape::Rounded(v) => v,
        _ => return,
    };
    std::ptr::copy_nonoverlapping(v.as_ptr() as *const u8, out as *mut u8, v.len() * 4);
}
unsafe extern "win64" fn group_mode(this: usize) -> u32 {
    matches!(data::<Geometry>(this).shape, Shape::Group(_, true)) as u32
}
unsafe fn sources<'a>(this: usize) -> &'a [Ref] {
    match &data::<Geometry>(this).shape {
        Shape::Group(v, _) => v,
        _ => &[],
    }
}
unsafe extern "win64" fn group_count(this: usize) -> u32 {
    sources(this).len() as u32
}
unsafe extern "win64" fn group_sources(this: usize, out: *mut u8, n: u32) {
    let list = sources(this);
    for i in 0..n as usize {
        let to = out.add(i * wow::ptr_size());
        match list.get(i) {
            Some(g) => g.put(to),
            None => wow::put_ptr(to, 0),
        }
    }
}
unsafe extern "win64" fn transformed_source(this: usize, out: *mut u8) {
    if let Shape::Transformed(g, _) = &data::<Geometry>(this).shape {
        g.put(out);
    }
}
unsafe extern "win64" fn transformed_matrix(this: usize, out: *mut [f32; 6]) {
    if let Shape::Transformed(_, m) = &data::<Geometry>(this).shape {
        out.write_unaligned(m.0);
    }
}

// ---- Eigene Umrisse ------------------------------------------------------------------------------------

unsafe fn finished<'a>(this: usize) -> Option<&'a (Path, u32)> {
    match &data::<Geometry>(this).shape {
        Shape::Path(p, _) => p.get(),
        _ => None,
    }
}
/// Eine Geometrie lässt sich genau einmal beschreiben.
unsafe extern "win64" fn path_open(this: usize, out: *mut u8) -> HResult {
    let Shape::Path(p, opened) = &data::<Geometry>(this).shape else { return fail(out, E_FAIL) };
    if std::mem::replace(&mut *opened.lock().unwrap(), true) {
        return fail(out, WRONG_STATE);
    }
    give(out, Sink { target: p.clone(), build: Mutex::default() })
}
unsafe extern "win64" fn path_stream(this: usize, sink: usize) -> HResult {
    finished(this).map_or(WRONG_STATE, |p| emit(&p.0, sink, None))
}
unsafe extern "win64" fn path_segments(this: usize, out: *mut u32) -> HResult {
    write(out, finished(this).map(|p| p.1).ok_or(WRONG_STATE))
}
unsafe extern "win64" fn path_figures(this: usize, out: *mut u32) -> HResult {
    write(out, finished(this).map(|p| p.0.figures.len() as u32).ok_or(WRONG_STATE))
}
/// D2D1_POINT_DESCRIPTION: Punkt, Richtung, Strecke, Figur, Länge bis zum Ende der Strecke. Die Nummer
/// der Strecke kennt diese Umsetzung nicht, deshalb wird der Aufruf abgelehnt.
unsafe extern "win64" fn path_point_at(_this: usize, _l: f32, _start: u32, _m: usize, _flat: f32, _out: usize) -> HResult {
    gap("Punkt samt Nummer der Strecke (ComputePointAndSegmentAtLength)");
    E_NOTIMPL
}

struct Sink {
    target: Arc<Finished>,
    build: Mutex<Builder>,
}
impl Class for Sink {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&SINK] }
    }
}
/// D2D1_PATH_SEGMENT_FORCE_UNSTROKED
const UNSTROKED: u32 = 1;
#[derive(Default)]
struct Builder {
    path: Path,
    open: Option<Figure>,
    /// Zu ziehende Teile, sobald eine Strecke davon ausgenommen ist
    lines: Vec<Figure>,
    /// Laufender Teil
    part: Option<Figure>,
    skipped: bool,
    flags: u32,
    segments: u32,
    failed: bool,
    closed: bool,
}
impl Builder {
    /// Strecken anhängen; `count` zählt sie so, wie das Programm sie angibt.
    fn add(&mut self, count: u32, f: impl FnOnce(&mut Figure)) {
        let Some(fig) = &mut self.open else {
            self.failed = true;
            return;
        };
        let (from, n) = (fig.end(), fig.segments.len());
        f(fig);
        self.segments += count;
        if self.flags & UNSTROKED != 0 {
            self.skipped = true;
            self.lines.extend(self.part.take());
        } else {
            let part = self.part.get_or_insert_with(|| Figure::new(from));
            part.segments.extend_from_slice(&fig.segments[n..]);
        }
    }
    fn end(&mut self, closed: bool) {
        let Some(mut f) = self.open.take() else {
            self.failed = true;
            return;
        };
        f.closed = closed;
        if let Some(mut part) = self.part.take() {
            if closed && part.segments.len() == f.segments.len() {
                part.closed = true;
            } else if closed && self.flags & UNSTROKED == 0 {
                part.segments.push(Segment::Line(f.start));
            }
            self.lines.push(part);
        }
        self.path.figures.push(f);
    }
}
interface!(SINK, [ISIMPLE_SINK, ISINK], {
    sink_mode => b"ww",
    sink_flags => b"ww",
    sink_begin => b"wqw",
    sink_lines => b"www",
    sink_beziers => b"www",
    sink_end => b"ww",
    sink_close => b"w",
    sink_line => b"wq",
    sink_bezier => b"ww",
    sink_quad => b"ww",
    sink_quads => b"www",
    sink_arc => b"ww",
});
unsafe fn build<'a>(this: usize) -> std::sync::MutexGuard<'a, Builder> {
    data::<Sink>(this).build.lock().unwrap()
}
unsafe extern "win64" fn sink_mode(this: usize, mode: u32) {
    build(this).path.winding = mode == 1;
}
unsafe extern "win64" fn sink_flags(this: usize, flags: u32) {
    build(this).flags = flags;
}
/// D2D1_FIGURE_BEGIN: FILLED 0, HOLLOW 1
unsafe extern "win64" fn sink_begin(this: usize, at: u64, begin: u32) {
    let mut b = build(this);
    b.failed |= b.open.is_some();
    b.open = Some(Figure { filled: begin == 0, ..Figure::new(point(at)) });
    b.part = None;
}
unsafe extern "win64" fn sink_lines(this: usize, p: *const Point, n: u32) {
    build(this).add(n, |f| f.segments.extend((0..n as usize).map(|i| Segment::Line(p.add(i).read_unaligned()))));
}
unsafe extern "win64" fn sink_beziers(this: usize, p: *const [Point; 3], n: u32) {
    let curve = |i: usize| {
        let [a, b, c] = p.add(i).read_unaligned();
        Segment::Curve(a, b, c)
    };
    build(this).add(n, |f| f.segments.extend((0..n as usize).map(curve)));
}
unsafe extern "win64" fn sink_end(this: usize, end: u32) {
    build(this).end(end == 1);
}
unsafe extern "win64" fn sink_close(this: usize) -> HResult {
    let mut b = build(this);
    if b.closed || b.open.is_some() {
        b.failed = true;
    }
    b.closed = true;
    if b.failed {
        return WRONG_STATE;
    }
    let mut path = std::mem::take(&mut b.path);
    if b.skipped {
        path.lines = Some(std::mem::take(&mut b.lines));
    }
    match data::<Sink>(this).target.set((path, b.segments)) {
        Ok(()) => S_OK,
        Err(_) => WRONG_STATE,
    }
}
unsafe extern "win64" fn sink_line(this: usize, at: u64) {
    build(this).add(1, |f| f.segments.push(Segment::Line(point(at))));
}
unsafe extern "win64" fn sink_bezier(this: usize, p: *const [Point; 3]) {
    sink_beziers(this, p, 1);
}
unsafe extern "win64" fn sink_quad(this: usize, p: *const [Point; 2]) {
    sink_quads(this, p, 1);
}
unsafe extern "win64" fn sink_quads(this: usize, p: *const [Point; 2], n: u32) {
    build(this).add(n, |f| {
        for i in 0..n as usize {
            let [c, to] = p.add(i).read_unaligned();
            path::quadratic(f, c, to);
        }
    });
}
/// D2D1_ARC_SEGMENT: Ziel, Radien, Drehung, Richtung (1 im Uhrzeigersinn), Größe (1 der große Bogen)
unsafe extern "win64" fn sink_arc(this: usize, p: *const [u32; 7]) {
    let v = p.read_unaligned();
    let f = v.map(f32::from_bits);
    build(this).add(1, |fig| path::arc(fig, (f[0], f[1]), (f[2], f[3]), f[4], v[5] == 1, v[6] == 1));
}

/// Umriss an eine Senke des Programms geben. Close ruft wie unter Windows das Programm selbst.
/// `flat`: nur Strecken mit dieser Abweichung
unsafe fn emit(p: &Path, sink: usize, flat: Option<f32>) -> HResult {
    if sink == 0 {
        return E_INVALIDARG;
    }
    let call = |slot: usize, args: &[usize]| {
        comrest::method(sink, slot, args);
    };
    // Halde statt Stapel, damit 32-Bit-Programme die Punkte erreichen
    let room = heap::malloc(24);
    call(3, &[p.winding as usize]);
    for f in &p.figures {
        let (x, y) = (f.start.0.to_bits() as usize, f.start.1.to_bits() as usize);
        let hollow = !f.filled as usize;
        // Ein Punkt als Wert: ein Register bei 64 Bit, zwei Wörter bei 32 Bit
        if wow::active() {
            call(5, &[x, y, hollow]);
        } else {
            call(5, &[y << 32 | x, hollow]);
        }
        let straight;
        let segments = match flat {
            Some(t) => {
                straight = f.points(t)[1..].iter().map(|p| Segment::Line(*p)).collect();
                &straight
            }
            None => &f.segments,
        };
        for s in segments {
            match *s {
                Segment::Line(a) => {
                    (room as *mut Point).write_unaligned(a);
                    call(6, &[room as usize, 1]);
                }
                Segment::Curve(a, b, c) => {
                    (room as *mut [Point; 3]).write_unaligned([a, b, c]);
                    call(7, &[room as usize, 1]);
                }
            }
        }
        call(8, &[f.closed as usize]);
    }
    heap::free(room);
    S_OK
}
