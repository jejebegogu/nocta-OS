//! Tinte (Tablet PC): InkDisp mit Strichen, Sammlungen, Stifteigenschaften, Rechtecken und Verformungen.
//!
//! Quellen: Microsoft-Dokumentation „Ink Automation“ (`IInkDisp`, `IInkStrokes`, `IInkStrokeDisp`,
//! `IInkDrawingAttributes`, `IInkExtendedProperties`, `IInkCustomStrokes`, `IInkRectangle`,
//! `IInkTransform`), „IEnumVARIANT“; Reihenfolge der Methoden, Kennungen und Fehlerzahlen aus den
//! Windows-Metadaten von Microsoft.
//!
//! Die Kinder halten das InkDisp-Objekt fest, nie umgekehrt. Striche entstehen nur aus Punkten
//! (CreateStroke) oder aus einer Datei und haben genau zwei Werte je Punkt: x und y. Was fehlt, steht in KI-PE-081.

mod isf;
mod model;

use super::crypt32;
use super::dispatch::dual;
use super::gfx::com::*;
use super::ole32;
use super::oleaut32::{self, Name, Variant};
use crate::wow;
use model::{Matrix, Point, Rect};
use std::sync::{Arc, Mutex};

const CLSID_INK: Iid = guid(0x937c_1a34, 0x151d, 0x4610, 0x9ca6_a8cc_9bdb_5d83);
const CLSID_PEN: Iid = guid(0xd8bf_32a2, 0x05a5, 0x44c3, 0xb3aa_5e80_ac7d_2576);
const CLSID_RECT: Iid = guid(0x43b0_7326, 0xaae0, 0x4b62, 0xa83d_5fd7_68b7_353c);
const CLSID_TRANSFORM: Iid = guid(0xe3d5_d93c, 0x1663, 0x4a78, 0xa1a7_2237_5dfe_baee);
/// Klassen mit ihrem Namen, wie sie auch in der Registry stehen
pub const CLASSES: [(Iid, &str); 4] =
    [(CLSID_INK, "InkDisp"), (CLSID_PEN, "InkDrawingAttributes"), (CLSID_RECT, "InkRectangle"), (CLSID_TRANSFORM, "InkTransform")];

const IINK: Iid = guid(0x9d39_8fa0, 0xc4e2, 0x4fcd, 0x9973_975c_aaf4_7ea6);
const ISTROKES: Iid = guid(0xf1f4_c9d8, 0x590a, 0x4963, 0xb3ae_1935_671b_b6f3);
const ISTROKE: Iid = guid(0x4324_2fea, 0x91d1, 0x4a72, 0x963e_fbb9_1829_cfa2);
const IRECT: Iid = guid(0x9794_ff82, 0x6071, 0x4717, 0x8a8b_6ac7_c64a_686e);
const IPEN: Iid = guid(0xbf51_9b75, 0x0a15, 0x4623, 0xadc9_c00d_436a_8092);
const IPROPS: Iid = guid(0x89f2_a8be, 0x95a9, 0x4530, 0x8b8f_88e9_71e3_e25f);
const IPROP: Iid = guid(0xdb48_9209, 0xb7c3, 0x411d, 0x90f6_1548_cfff_271e);
const ITRANSFORM: Iid = guid(0x615f_1d43, 0x8703, 0x4565, 0x88e2_8201_d2ec_d7b7);
const ICUSTOM: Iid = guid(0x7e23_a88f, 0xc30e, 0x420f, 0x9bdb_2890_2543_f0c1);
const IENUM: Iid = guid(0x2_0404, 0, 0, 0xc000_0000_0000_0046);
const PACKET_X: &str = "{598A6A8F-52C0-4BA0-93AF-AF357411A561}";
const PACKET_Y: &str = "{B53F9F75-04E0-4498-A7EE-C30DBB5A9011}";

const E_UNEXPECTED: HResult = 0x8000_FFFF_u32 as i32;
const TPC_E_INVALID_STROKE: HResult = 0x8004_0222_u32 as i32;
const TPC_E_INVALID_PROPERTY: HResult = 0x8004_0241_u32 as i32;

// ---- Inhalt ------------------------------------------------------------------------------------------------

/// Eigene Angaben eines Programms: GUID als Text und Wert
type Props = Arc<Mutex<Vec<(String, Variant)>>>;
fn copy_props(p: &Props) -> Props {
    Arc::new(Mutex::new(p.lock().unwrap().clone()))
}

struct Pen {
    color: i32,
    width: f32,
    height: f32,
    fit_to_curve: bool,
    ignore_pressure: bool,
    smooth: bool,
    transparency: i32,
    raster: i32,
    tip: i32,
    props: Props,
}
type SharedPen = Arc<Mutex<Pen>>;
const TIP_RECTANGLE: i32 = 1;
impl Default for Pen {
    fn default() -> Pen {
        Pen {
            color: 0,
            width: 53.0, // 0,53 mm
            height: 1.0,
            fit_to_curve: false,
            ignore_pressure: false,
            smooth: true,
            transparency: 0,
            raster: 13, // IRO_CopyPen
            tip: 0,
            props: Props::default(),
        }
    }
}
impl Pen {
    fn to_isf(&self) -> isf::Pen {
        let flag = |on: bool, bit: u32| if on { bit } else { 0 };
        let flags = flag(self.fit_to_curve, isf::FIT_TO_CURVE)
            | flag(self.ignore_pressure, isf::IGNORE_PRESSURE)
            | flag(self.smooth, isf::ANTI_ALIASED);
        let other = |v: i32, usual: i32| (v != usual).then_some(v as u32);
        let usual = Pen::default();
        isf::Pen {
            color: other(self.color, usual.color),
            width: Some(self.width),
            height: Some(self.height),
            tip: other(self.tip, usual.tip),
            flags: Some(flags),
            transparency: other(self.transparency, usual.transparency),
            raster: other(self.raster, usual.raster),
        }
    }
    /// Fehlende und ungültige Werte werden zur Vorgabe
    fn from_isf(p: &isf::Pen) -> Pen {
        let d = Pen::default();
        let within = |v: Option<u32>, from: u32, to: u32, usual: i32| v.filter(|v| (from..=to).contains(v)).map_or(usual, |v| v as i32);
        let size = |v: Option<f32>, usual: f32| v.filter(|v| *v > 0.0).unwrap_or(usual);
        let flag = |bit: u32, usual: bool| p.flags.map_or(usual, |f| f & bit != 0);
        Pen {
            color: within(p.color, 0, 0xFF_FFFF, d.color),
            width: size(p.width, d.width),
            height: size(p.height, d.height),
            fit_to_curve: flag(isf::FIT_TO_CURVE, d.fit_to_curve),
            ignore_pressure: flag(isf::IGNORE_PRESSURE, d.ignore_pressure),
            smooth: flag(isf::ANTI_ALIASED, d.smooth),
            transparency: within(p.transparency, 0, 255, d.transparency),
            raster: within(p.raster, 1, 16, d.raster),
            tip: within(p.tip, 0, 1, d.tip),
            props: Props::default(),
        }
    }
    /// Breite und Höhe der Spitze; bei der runden zählt nur die Breite
    fn size(&self) -> (f32, f32) {
        (self.width, if self.tip == TIP_RECTANGLE { self.height } else { self.width })
    }
}
fn copy_pen(p: &SharedPen) -> SharedPen {
    let p = p.lock().unwrap();
    Arc::new(Mutex::new(Pen { props: copy_props(&p.props), ..*p }))
}

struct Line {
    id: i32,
    points: Vec<Point>,
    pen: SharedPen,
    props: Props,
}
impl Line {
    /// Unabhängige Kopie mit anderer Nummer und anderen Punkten
    fn copy(&self, id: i32, points: Vec<Point>) -> Line {
        Line { id, points, pen: copy_pen(&self.pen), props: copy_props(&self.props) }
    }
    fn half_pen(&self) -> f64 {
        let (w, h) = self.pen.lock().unwrap().size();
        w.max(h) as f64 / 2.0
    }
    fn bounds(&self, with_pen: bool) -> Option<Rect> {
        model::bounds(&self.points, if with_pen { self.pen.lock().unwrap().size() } else { (0.0, 0.0) })
    }
    fn near(&self, p: Point) -> Option<(f64, f64)> {
        model::nearest(&self.points, p).map(|(at, d)| (at, d - self.half_pen()))
    }
}

#[derive(Default)]
struct State {
    lines: Vec<Line>,
    last_id: i32,
    dirty: bool,
    custom: Vec<(String, Vec<i32>)>,
}
impl State {
    fn next_id(&mut self) -> i32 {
        self.last_id += 1;
        self.last_id
    }
    fn append(&mut self, from: &Line, points: Vec<Point>) -> i32 {
        let id = self.next_id();
        self.lines.push(from.copy(id, points));
        self.dirty = true;
        id
    }
    fn position(&self, id: i32) -> Option<usize> {
        self.lines.iter().position(|l| l.id == id)
    }
    fn ids(&self) -> Vec<i32> {
        self.lines.iter().map(|l| l.id).collect()
    }
    fn chosen<'a>(&'a self, ids: &'a [i32]) -> impl Iterator<Item = &'a Line> {
        self.lines.iter().filter(|l| ids.contains(&l.id))
    }
    fn bounds(&self, ids: &[i32], with_pen: bool) -> Rect {
        self.chosen(ids).filter_map(|l| l.bounds(with_pen)).reduce(Rect::union).unwrap_or_default()
    }
    fn discard(&mut self, ids: &[i32]) {
        self.lines.retain(|l| !ids.contains(&l.id));
        self.dirty = true;
    }
    /// Von den Strichen nur diese Abschnitte behalten; der erste behält die Nummer.
    /// Ergebnis: Nummern der neu entstandenen Striche
    fn keep(&mut self, ids: &[i32], sections: impl Fn(&Line) -> Vec<(f64, f64)>) -> Vec<i32> {
        let mut new = Vec::new();
        for l in std::mem::take(&mut self.lines) {
            if !ids.contains(&l.id) {
                self.lines.push(l);
                continue;
            }
            for (i, (a, b)) in sections(&l).into_iter().enumerate() {
                let id = if i == 0 { l.id } else { self.next_id() };
                self.lines.push(l.copy(id, model::piece(&l.points, a, b)));
                new.extend((i > 0).then_some(id));
            }
        }
        self.dirty = true;
        new
    }
    fn transform(&mut self, ids: &[i32], m: Matrix, pen_too: bool) {
        let mut pens: Vec<SharedPen> = Vec::new();
        for l in self.lines.iter_mut().filter(|l| ids.contains(&l.id)) {
            l.points.iter_mut().for_each(|p| *p = m.apply(*p));
            // Mehrere Striche können sich eine Eigenschaft teilen, sie wächst trotzdem nur einmal
            if pen_too && !pens.iter().any(|p| Arc::ptr_eq(p, &l.pen)) {
                pens.push(l.pen.clone());
            }
        }
        for p in pens {
            let mut p = p.lock().unwrap();
            let (x, y) = if p.tip == TIP_RECTANGLE { (m.m[0].hypot(m.m[1]), m.m[2].hypot(m.m[3])) } else { (m.det().abs().sqrt(), 1.0) };
            (p.width, p.height) = (p.width * x, p.height * y);
        }
        self.dirty = true;
    }
}

struct Ink {
    state: Mutex<State>,
    props: Props,
}
/// Sammlung: merkt sich Nummern, die Striche selbst gehören dem InkDisp
struct Strokes {
    ink: Ref,
    ids: Mutex<Vec<i32>>,
}
struct Stroke {
    ink: Ref,
    id: i32,
}
struct PenObject(SharedPen);
struct PropsObject(Props);
struct PropObject {
    all: Props,
    guid: String,
}
struct Custom(Ref);
struct RectObject(Mutex<Rect>);
struct Transform(Mutex<Matrix>);
struct Enumerator {
    list: Vec<Ref>,
    at: Mutex<usize>,
}

/// Neues, leeres Objekt einer der Klassen aus [`CLASSES`]
pub unsafe fn create(class: &Iid, iid: *const Iid, out: *mut u8) -> HResult {
    if iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    match *class {
        CLSID_INK => give_as(iid, out, Ink { state: Mutex::default(), props: Props::default() }),
        CLSID_PEN => give_as(iid, out, PenObject(SharedPen::default())),
        CLSID_RECT => give_as(iid, out, RectObject(Mutex::default())),
        _ => give_as(iid, out, Transform(Mutex::new(Matrix::UNIT))),
    }
}

// ---- Argumente ---------------------------------------------------------------------------------------------

/// Zwei Fassungen einer Schnittstelle: Strukturen als Wert (VARIANT, RECT, XFORM) übergibt x64 als
/// Zeiger, x86 als Worte auf dem Stapel. Die Fassung für x86 steht hinter dem zweiten Pfeil.
macro_rules! both {
    ($class:ident, $x64:ident, $x86:ident, [$iid:expr], { $($f:expr => $a:literal $(=> $g:expr)?),* $(,)? }) => {
        dual!($x64, [$iid], { $($f => $a,)* });
        dual!($x86, [$iid], { $(both!(@last $f $(, $g)?) => $a,)* });
        impl Class for $class {
            fn interfaces(&self) -> &'static [&'static Interface] {
                if wow::active() {
                    const { &[&$x86] }
                } else {
                    const { &[&$x64] }
                }
            }
        }
    };
    (@last $f:expr) => { $f };
    (@last $f:expr, $g:expr) => { $g };
}
/// Fassung für x86: vier Worte zu einem VARIANT oder RECT zusammensetzen
macro_rules! words {
    ($name:ident = $f:ident($($a:ident: $t:ty,)* * $(, $b:ident: $u:ty)*)) => {
        #[allow(clippy::too_many_arguments)]
        unsafe extern "win64" fn $name(this: usize, $($a: $t,)* w0: u32, w1: u32, w2: u32, w3: u32 $(, $b: $u)*) -> HResult {
            $f(this, $($a,)* [w0, w1, w2, w3].as_ptr() as *const u8 $(, $b)*)
        }
    };
}
unsafe fn put<T>(out: *mut T, v: T) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write_unaligned(v);
    S_OK
}
unsafe fn put_bool(out: *mut i16, v: bool) -> HResult {
    put(out, -(v as i16)) // VARIANT_TRUE ist -1
}
unsafe fn put_text(out: *mut u8, s: &str) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    wow::put_ptr(out, oleaut32::bstr(s));
    S_OK
}
/// Fehlendes einmal melden
fn missing(what: &'static str) -> HResult {
    if first_time(what) {
        eprintln!("nocta-pe: Tinte: {what} gibt es noch nicht (KI-PE-081)");
    }
    E_NOTIMPL
}
unsafe extern "win64" fn no_object(_: usize, out: *mut u8) -> HResult {
    fail(out, E_NOTIMPL)
}
/// Rechteck aus einem Argument vom Typ IInkRectangle
unsafe fn rect_of(p: usize) -> Result<Rect, HResult> {
    if p == 0 {
        return Err(E_POINTER);
    }
    ours::<RectObject>(p).map(|r| r.0.lock().unwrap().ordered()).ok_or(E_INVALIDARG)
}
unsafe fn give_rect(out: *mut u8, r: Rect) -> HResult {
    give(out, RectObject(Mutex::new(r)))
}
/// Modus für GetBoundingBox; nur IBBM_PointsOnly lässt den Stift weg
fn with_pen(mode: i32) -> Result<bool, HResult> {
    const POINTS_ONLY: i32 = 3;
    if (0..=4).contains(&mode) {
        Ok(mode != POINTS_ONLY)
    } else {
        Err(E_INVALIDARG)
    }
}
/// Fehler als Rückgabewert der Methode
macro_rules! ok {
    ($e:expr) => {
        match $e {
            Ok(v) => v,
            Err(e) => return e,
        }
    };
    ($e:expr, $out:expr) => {
        match $e {
            Ok(v) => v,
            Err(e) => return fail($out, e),
        }
    };
}
fn pairs(v: &[i32]) -> Vec<Point> {
    v.chunks_exact(2).map(|p| (p[0], p[1])).collect()
}
fn flat(v: &[Point]) -> Vec<i32> {
    v.iter().flat_map(|p| [p.0, p.1]).collect()
}
/// Bereich ab `from`; -1 (ISC_AllElements) heißt bis zum Ende
fn range(len: usize, from: i32, count: i32) -> Result<std::ops::Range<usize>, HResult> {
    let from = usize::try_from(from).ok().filter(|f| *f < len).ok_or(E_INVALIDARG)?;
    match count {
        -1 => Ok(from..len),
        0.. => Ok(from..len.min(from + count as usize)),
        _ => Err(E_INVALIDARG),
    }
}

// ---- IInkDisp ----------------------------------------------------------------------------------------------

both!(Ink, INK, INK32, [IINK], {
    all_strokes => b"ww", ink_props => b"ww", ink_dirty => b"ww", set_ink_dirty => b"ww", custom_strokes => b"ww",
    ink_bounds => b"www", delete_strokes => b"ww", delete_stroke => b"ww", extract_strokes => b"wwww",
    extract_rect => b"wwww", clip_ink => b"ww", clone_ink => b"ww", hit_circle => b"wwwfw", hit_rect => b"wwfw",
    hit_lasso => b"wwwwwfww" => hit_lasso32, nearest_stroke => b"wwwwww", create_strokes => b"wwwwww" => create_strokes32,
    add_at_rect => b"www", save_ink => b"wwww", load_ink => b"wwwww" => load_ink32,
    create_stroke => b"wwwwwwwwww" => create_stroke32, copy_rect => b"wwwww", copy_strokes => b"wwwww",
    can_paste => b"www", paste_ink => b"wwwww",
});
unsafe fn state<'a>(ink: usize) -> std::sync::MutexGuard<'a, State> {
    data::<Ink>(ink).state.lock().unwrap()
}
unsafe fn give_strokes(out: *mut u8, ink: usize, ids: Vec<i32>) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    give(out, Strokes { ink: Ref::new(ink), ids: Mutex::new(ids) })
}
/// Nummern einer Sammlung aus diesem InkDisp; 0 steht für alle Striche
unsafe fn ids_or_all(ink: usize, strokes: usize) -> Result<Vec<i32>, HResult> {
    if strokes == 0 {
        return Ok(state(ink).ids());
    }
    own_ids(ink, strokes)
}
unsafe fn own_ids(ink: usize, strokes: usize) -> Result<Vec<i32>, HResult> {
    let s = ours::<Strokes>(strokes).filter(|s| s.ink.ptr() == ink).ok_or(E_INVALIDARG)?;
    let ids = s.ids.lock().unwrap().clone();
    Ok(ids)
}
unsafe fn own_id(ink: usize, stroke: usize) -> Result<i32, HResult> {
    if stroke == 0 {
        return Err(E_POINTER);
    }
    ours::<Stroke>(stroke).filter(|s| s.ink.ptr() == ink).map(|s| s.id).ok_or(E_INVALIDARG)
}
unsafe extern "win64" fn all_strokes(this: usize, out: *mut u8) -> HResult {
    let ids = state(this).ids();
    give_strokes(out, this, ids)
}
unsafe extern "win64" fn ink_props(this: usize, out: *mut u8) -> HResult {
    give(out, PropsObject(data::<Ink>(this).props.clone()))
}
unsafe extern "win64" fn ink_dirty(this: usize, out: *mut i16) -> HResult {
    put_bool(out, state(this).dirty)
}
unsafe extern "win64" fn set_ink_dirty(this: usize, v: i16) -> HResult {
    state(this).dirty = v != 0;
    S_OK
}
unsafe extern "win64" fn custom_strokes(this: usize, out: *mut u8) -> HResult {
    give(out, Custom(Ref::new(this)))
}
unsafe extern "win64" fn ink_bounds(this: usize, mode: i32, out: *mut u8) -> HResult {
    let pen = ok!(with_pen(mode), out);
    let r = {
        let s = state(this);
        s.bounds(&s.ids(), pen)
    };
    give_rect(out, r)
}
unsafe extern "win64" fn delete_strokes(this: usize, strokes: usize) -> HResult {
    let ids = ok!(ids_or_all(this, strokes));
    state(this).discard(&ids);
    S_OK
}
unsafe extern "win64" fn delete_stroke(this: usize, stroke: usize) -> HResult {
    let id = ok!(own_id(this, stroke));
    state(this).discard(&[id]);
    S_OK
}
/// Neues InkDisp aus Kopien; die Nummern beginnen von vorn
fn ink_of<'a>(lines: impl Iterator<Item = (&'a Line, Vec<Point>)>) -> Ink {
    let mut s = State::default();
    lines.for_each(|(l, p)| {
        s.append(l, p);
    });
    Ink { state: Mutex::new(s), props: Props::default() }
}
fn cuts(flags: i32) -> Result<bool, HResult> {
    match flags {
        0 => Ok(false), // IEF_CopyFromOriginal
        1 => Ok(true),  // IEF_RemoveFromOriginal
        _ => Err(E_INVALIDARG),
    }
}
unsafe extern "win64" fn extract_strokes(this: usize, strokes: usize, flags: i32, out: *mut u8) -> HResult {
    let (cut, ids) = (ok!(cuts(flags), out), ok!(ids_or_all(this, strokes), out));
    if out.is_null() {
        return E_POINTER;
    }
    let new = {
        let mut s = state(this);
        let new = ink_of(s.chosen(&ids).map(|l| (l, l.points.clone())));
        if cut {
            s.discard(&ids);
        }
        new
    };
    give(out, new)
}
/// Alles außerhalb dieser Abschnitte eines Strichs, der bis `end` reicht
fn gaps(inside: &[(f64, f64)], end: f64) -> Vec<(f64, f64)> {
    let mut v = Vec::new();
    let mut from = 0.0;
    for &(a, b) in inside {
        v.extend((a > from).then_some((from, a)));
        from = b;
    }
    // Ein Strich ganz außerhalb bleibt auch dann, wenn er nur aus einem Punkt besteht
    v.extend((from < end || inside.is_empty()).then_some((from, end)));
    v
}
unsafe extern "win64" fn extract_rect(this: usize, rect: usize, flags: i32, out: *mut u8) -> HResult {
    let (cut, r) = (ok!(cuts(flags), out), ok!(rect_of(rect), out));
    if out.is_null() {
        return E_POINTER;
    }
    let new = {
        let mut s = state(this);
        let parts = |l: &Line| model::sections(&l.points, &r);
        let new = ink_of(s.lines.iter().flat_map(|l| parts(l).into_iter().map(move |(a, b)| (l, model::piece(&l.points, a, b)))));
        if cut {
            let hit: Vec<i32> = s.lines.iter().filter(|l| !parts(l).is_empty()).map(|l| l.id).collect();
            s.keep(&hit, |l| gaps(&parts(l), l.points.len() as f64 - 1.0));
        }
        new
    };
    give(out, new)
}
unsafe extern "win64" fn clip_ink(this: usize, rect: usize) -> HResult {
    let r = ok!(rect_of(rect));
    let mut s = state(this);
    let ids = s.ids();
    s.keep(&ids, |l| model::sections(&l.points, &r));
    S_OK
}
unsafe extern "win64" fn clone_ink(this: usize, out: *mut u8) -> HResult {
    let new = {
        let s = state(this);
        let lines = s.lines.iter().map(|l| l.copy(l.id, l.points.clone())).collect();
        State { lines, last_id: s.last_id, dirty: false, custom: s.custom.clone() }
    };
    give(out, Ink { state: Mutex::new(new), props: copy_props(&data::<Ink>(this).props) })
}
unsafe fn give_hits(out: *mut u8, ink: usize, hit: impl Fn(&Line) -> bool) -> HResult {
    let ids = state(ink).lines.iter().filter(|l| hit(l)).map(|l| l.id).collect();
    give_strokes(out, ink, ids)
}
unsafe extern "win64" fn hit_circle(this: usize, x: i32, y: i32, radius: f32, out: *mut u8) -> HResult {
    give_hits(out, this, |l| l.near((x, y)).is_some_and(|(_, d)| d <= radius as f64))
}
unsafe extern "win64" fn hit_rect(this: usize, rect: usize, percent: f32, out: *mut u8) -> HResult {
    let r = ok!(rect_of(rect), out);
    give_hits(out, this, |l| model::in_rect(&l.points, &r, percent))
}
words!(hit_lasso32 = hit_lasso(*, percent: f32, used: *mut u8, out: *mut u8));
unsafe extern "win64" fn hit_lasso(this: usize, points: *const u8, percent: f32, used: *mut u8, out: *mut u8) -> HResult {
    let Some(p) = oleaut32::longs(points).filter(|p| p.len() % 2 == 0) else { return fail(out, E_INVALIDARG) };
    let lasso = model::lasso_loop(&pairs(&p));
    if !used.is_null() {
        oleaut32::VariantClear(used);
        let r = oleaut32::put_longs(used, &flat(&lasso));
        if r != S_OK {
            return fail(out, r);
        }
    }
    give_hits(out, this, |l| model::in_lasso(&l.points, &lasso, percent))
}
unsafe extern "win64" fn nearest_stroke(this: usize, x: i32, y: i32, at: *mut f32, distance: *mut f32, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    let found = {
        let s = state(this);
        let near = s.lines.iter().filter_map(|l| l.near((x, y)).map(|n| (l.id, n)));
        near.min_by(|a, b| a.1 .1.total_cmp(&b.1 .1))
    };
    let Some((id, (place, far))) = found else { return fail(out, E_FAIL) };
    // Beide Angaben dürfen fehlen
    put(at, place as f32);
    put(distance, far as f32);
    give(out, Stroke { ink: Ref::new(this), id })
}
words!(create_strokes32 = create_strokes(*, out: *mut u8));
unsafe extern "win64" fn create_strokes(this: usize, ids: *const u8, out: *mut u8) -> HResult {
    let Some(ids) = oleaut32::longs(ids) else { return fail(out, E_INVALIDARG) };
    let known = {
        let s = state(this);
        ids.iter().all(|i| s.position(*i).is_some())
    };
    if !known {
        return fail(out, TPC_E_INVALID_STROKE);
    }
    give_strokes(out, this, ids)
}
unsafe extern "win64" fn add_at_rect(this: usize, strokes: usize, rect: usize) -> HResult {
    let r = ok!(rect_of(rect));
    if r.top == r.bottom || r.left == r.right {
        return E_INVALIDARG;
    }
    let Some(from) = ours::<Strokes>(strokes) else { return if strokes == 0 { E_POINTER } else { E_INVALIDARG } };
    let ids = from.ids.lock().unwrap().clone();
    // Erst kopieren: Die Quelle darf dasselbe InkDisp sein
    let copies: Vec<Line> = {
        let s = state(from.ink.ptr());
        let m = Matrix::fit(s.bounds(&ids, true), r);
        s.chosen(&ids).map(|l| l.copy(0, l.points.iter().map(|p| m.apply(*p)).collect())).collect()
    };
    let mut s = state(this);
    for l in copies {
        let id = s.next_id();
        s.lines.push(Line { id, ..l });
        s.dirty = true;
    }
    S_OK
}
/// Speichern als ISF, roh oder als Base64. Das Packverfahren ist immer dasselbe, `compression` ist nur ein
/// Wunsch. Was die Datei nicht aufnehmen kann, wird nicht still weggelassen (KI-PE-081).
unsafe extern "win64" fn save_ink(this: usize, format: i32, compression: i32, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    if !(0..=3).contains(&format) || !(0..=2).contains(&compression) {
        return fail(out, E_INVALIDARG);
    }
    if format > 1 {
        return fail(out, missing("IInkDisp::Save als GIF"));
    }
    let ink = data::<Ink>(this);
    let mut s = state(this);
    let has = |p: &Props| !p.lock().unwrap().is_empty();
    if !s.custom.is_empty() || has(&ink.props) || s.lines.iter().any(|l| has(&l.props) || has(&l.pen.lock().unwrap().props)) {
        return fail(out, missing("IInkDisp::Save mit eigenen Angaben oder benannten Sammlungen"));
    }
    let mut pens: Vec<isf::Pen> = Vec::new();
    let mut strokes = Vec::new();
    for l in &s.lines {
        let pen = l.pen.lock().unwrap().to_isf();
        let at = pens.iter().position(|p| *p == pen).unwrap_or_else(|| {
            pens.push(pen);
            pens.len() - 1
        });
        strokes.push(isf::Stroke { points: l.points.clone(), pen: at });
    }
    let bytes = isf::write(&pens, &strokes);
    // Base64 endet bei Windows mit einer Null
    let bytes = if format == 1 { format!("{}\0", crypt32::b64_encode(&bytes)).into_bytes() } else { bytes };
    let hr = oleaut32::put_bytes(out, &bytes);
    if hr == S_OK {
        s.dirty = false;
    }
    hr
}
words!(load_ink32 = load_ink(*));
/// Laden geht nur in ein InkDisp, das noch nie Striche oder Angaben hatte.
unsafe extern "win64" fn load_ink(this: usize, from: *const u8) -> HResult {
    let Some(mut bytes) = oleaut32::bytes(from) else { return E_INVALIDARG };
    if bytes.starts_with(b"GIF8") {
        return missing("IInkDisp::Load aus einem GIF");
    }
    // ISF beginnt mit der Version 0, alles andere ist Text in Base64
    if bytes.first().is_some_and(|b| *b != 0) {
        let text: String = bytes.iter().filter(|b| **b != 0 && !b.is_ascii_whitespace()).map(|b| *b as char).collect();
        let Some(b) = crypt32::b64_decode(&text) else { return E_UNEXPECTED };
        bytes = b;
    }
    let content = match isf::read(&bytes) {
        Ok(c) => c,
        Err(isf::Error::Damaged) => return E_UNEXPECTED,
        Err(isf::Error::Unknown(what)) => {
            eprintln!("nocta-pe: Tinte: {what} in einer ISF-Datei versteht Nocta noch nicht (KI-PE-081)");
            return E_NOTIMPL;
        }
    };
    let ink = data::<Ink>(this);
    let mut s = state(this);
    if s.last_id != 0 || !s.custom.is_empty() || !ink.props.lock().unwrap().is_empty() {
        return E_UNEXPECTED;
    }
    if content.skipped {
        eprintln!("nocta-pe: Tinte: Druck oder eigene Angaben in einer ISF-Datei hat Nocta nicht übernommen (KI-PE-081)");
    }
    for l in content.strokes {
        let id = s.next_id();
        let pen = Arc::new(Mutex::new(Pen::from_isf(&content.pens[l.pen])));
        s.lines.push(Line { id, points: l.points, pen, props: Props::default() });
    }
    S_OK
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn create_stroke32(
    this: usize,
    a: u32,
    b: u32,
    c: u32,
    d: u32,
    _e: u32,
    _f: u32,
    _g: u32,
    _h: u32,
    out: *mut u8,
) -> HResult {
    create_stroke(this, [a, b, c, d].as_ptr() as *const u8, std::ptr::null(), out)
}
/// Die Beschreibung der Werte ist laut Dokumentation reserviert und wird nicht gelesen.
unsafe extern "win64" fn create_stroke(this: usize, points: *const u8, _description: *const u8, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    let Some(p) = oleaut32::longs(points).filter(|p| !p.is_empty() && p.len() % 2 == 0) else { return fail(out, E_INVALIDARG) };
    let id = {
        let mut s = state(this);
        let id = s.next_id();
        s.lines.push(Line { id, points: pairs(&p), pen: SharedPen::default(), props: Props::default() });
        s.dirty = true;
        id
    };
    give(out, Stroke { ink: Ref::new(this), id })
}
unsafe extern "win64" fn copy_rect(_: usize, _rect: usize, _formats: i32, _mode: i32, out: *mut u8) -> HResult {
    fail(out, missing("IInkDisp::ClipboardCopyWithRectangle"))
}
unsafe extern "win64" fn copy_strokes(_: usize, _strokes: usize, _formats: i32, _mode: i32, out: *mut u8) -> HResult {
    fail(out, missing("IInkDisp::ClipboardCopy"))
}
/// Tinte aus der Zwischenablage liest Nocta nicht, also passt nie etwas
unsafe extern "win64" fn can_paste(_: usize, _object: usize, out: *mut i16) -> HResult {
    put_bool(out, false)
}
unsafe extern "win64" fn paste_ink(_: usize, _x: i32, _y: i32, _object: usize, out: *mut u8) -> HResult {
    fail(out, missing("IInkDisp::ClipboardPaste"))
}

// ---- Gemeinsames von Strich und Sammlung: verformen --------------------------------------------------------

/// Objekt, das für einen oder mehrere Striche steht
trait Selection: Class {
    fn parent(&self) -> usize;
    fn chosen(&self) -> Vec<i32>;
}
impl Selection for Strokes {
    fn parent(&self) -> usize {
        self.ink.ptr()
    }
    fn chosen(&self) -> Vec<i32> {
        self.ids.lock().unwrap().clone()
    }
}
impl Selection for Stroke {
    fn parent(&self) -> usize {
        self.ink.ptr()
    }
    fn chosen(&self) -> Vec<i32> {
        vec![self.id]
    }
}
unsafe fn change<T: Selection>(this: usize, m: Matrix, pen_too: bool) -> HResult {
    if !m.m.iter().all(|v| v.is_finite()) {
        return E_INVALIDARG;
    }
    let me = data::<T>(this);
    let ids = me.chosen();
    let mut s = state(me.parent());
    if ids.iter().any(|i| s.position(*i).is_none()) {
        return TPC_E_INVALID_STROKE;
    }
    s.transform(&ids, m, pen_too);
    S_OK
}
unsafe extern "win64" fn parent_ink<T: Selection>(this: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    Ref::new(data::<T>(this).parent()).put(out);
    S_OK
}
unsafe extern "win64" fn some_bounds<T: Selection>(this: usize, mode: i32, out: *mut u8) -> HResult {
    let pen = ok!(with_pen(mode), out);
    let me = data::<T>(this);
    let r = state(me.parent()).bounds(&me.chosen(), pen);
    give_rect(out, r)
}
unsafe extern "win64" fn by_transform<T: Selection>(this: usize, m: usize, pen_too: i16) -> HResult {
    let Some(m) = ours::<Transform>(m) else { return if m == 0 { E_POINTER } else { E_INVALIDARG } };
    let m = *m.0.lock().unwrap();
    change::<T>(this, m, pen_too != 0)
}
unsafe extern "win64" fn to_rect<T: Selection>(this: usize, rect: usize) -> HResult {
    let r = ok!(rect_of(rect));
    let me = data::<T>(this);
    let from = state(me.parent()).bounds(&me.chosen(), true);
    change::<T>(this, Matrix::fit(from, r), false)
}
unsafe extern "win64" fn move_by<T: Selection>(this: usize, x: f32, y: f32) -> HResult {
    change::<T>(this, Matrix::shift(x, y), false)
}
unsafe extern "win64" fn turn_by<T: Selection>(this: usize, degrees: f32, x: f32, y: f32) -> HResult {
    change::<T>(this, Matrix::turn(degrees, x, y), false)
}
unsafe extern "win64" fn shear_by<T: Selection>(this: usize, x: f32, y: f32) -> HResult {
    let m = Matrix::shear(x, y);
    if m.det() == 0.0 {
        return E_INVALIDARG;
    }
    change::<T>(this, m, false)
}
unsafe extern "win64" fn scale_by<T: Selection>(this: usize, x: f32, y: f32) -> HResult {
    change::<T>(this, Matrix::scale(x, y), false)
}

// ---- IInkStrokes -------------------------------------------------------------------------------------------

both!(Strokes, STROKES, STROKES32, [ISTROKES], {
    strokes_count => b"ww", strokes_enum => b"ww", parent_ink::<Strokes> => b"ww", no_result => b"ww",
    no_object => b"ww", strokes_item => b"www", add_one => b"ww", add_many => b"ww", take_one => b"ww",
    take_many => b"ww", restyle => b"ww", some_bounds::<Strokes> => b"www", by_transform::<Strokes> => b"www",
    to_rect::<Strokes> => b"ww", move_by::<Strokes> => b"wff", turn_by::<Strokes> => b"wfff",
    shear_by::<Strokes> => b"wff", scale_by::<Strokes> => b"wff", clip_strokes => b"ww", drop_result => b"w",
});
unsafe extern "win64" fn strokes_count(this: usize, out: *mut i32) -> HResult {
    put(out, data::<Strokes>(this).ids.lock().unwrap().len() as i32)
}
unsafe extern "win64" fn strokes_enum(this: usize, out: *mut u8) -> HResult {
    let me = data::<Strokes>(this);
    let one = |id| Ref::adopt(new(Stroke { ink: me.ink.clone(), id }));
    give(out, Enumerator { list: me.chosen().into_iter().map(one).collect(), at: Mutex::default() })
}
/// Ohne Schrifterkennung gibt es nie ein Ergebnis (NULL heißt laut Dokumentation: keins)
unsafe extern "win64" fn no_result(_: usize, out: *mut u8) -> HResult {
    fail(out, if out.is_null() { E_POINTER } else { S_OK })
}
extern "win64" fn drop_result(_: usize) -> HResult {
    S_OK
}
unsafe extern "win64" fn strokes_item(this: usize, i: i32, out: *mut u8) -> HResult {
    let me = data::<Strokes>(this);
    let id = usize::try_from(i).ok().and_then(|i| me.ids.lock().unwrap().get(i).copied());
    match id {
        Some(id) => give(out, Stroke { ink: me.ink.clone(), id }),
        None => fail(out, E_INVALIDARG),
    }
}
unsafe fn join(this: usize, new: Vec<i32>) -> HResult {
    let mut ids = data::<Strokes>(this).ids.lock().unwrap();
    for id in new {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    S_OK
}
unsafe extern "win64" fn add_one(this: usize, stroke: usize) -> HResult {
    let id = ok!(own_id(data::<Strokes>(this).parent(), stroke));
    join(this, vec![id])
}
unsafe extern "win64" fn add_many(this: usize, strokes: usize) -> HResult {
    let ids = ok!(own_ids(data::<Strokes>(this).parent(), strokes));
    join(this, ids)
}
unsafe fn leave(this: usize, gone: &[i32]) -> HResult {
    data::<Strokes>(this).ids.lock().unwrap().retain(|i| !gone.contains(i));
    S_OK
}
unsafe extern "win64" fn take_one(this: usize, stroke: usize) -> HResult {
    let id = ok!(own_id(data::<Strokes>(this).parent(), stroke));
    leave(this, &[id])
}
unsafe extern "win64" fn take_many(this: usize, strokes: usize) -> HResult {
    let ids = ok!(own_ids(data::<Strokes>(this).parent(), strokes));
    leave(this, &ids)
}
/// ModifyDrawingAttributes: Jeder Strich bekommt seine eigene Kopie
unsafe extern "win64" fn restyle(this: usize, pen: usize) -> HResult {
    let Some(pen) = ours::<PenObject>(pen) else { return if pen == 0 { E_POINTER } else { E_INVALIDARG } };
    let me = data::<Strokes>(this);
    let ids = me.chosen();
    let mut s = state(me.parent());
    s.lines.iter_mut().filter(|l| ids.contains(&l.id)).for_each(|l| l.pen = copy_pen(&pen.0));
    s.dirty = true;
    S_OK
}
unsafe extern "win64" fn clip_strokes(this: usize, rect: usize) -> HResult {
    let r = ok!(rect_of(rect));
    let me = data::<Strokes>(this);
    let mut ids = me.chosen();
    {
        let mut s = state(me.parent());
        ids.extend(s.keep(&ids, |l| model::sections(&l.points, &r)));
        ids.retain(|i| s.position(*i).is_some());
    }
    *me.ids.lock().unwrap() = ids;
    S_OK
}

// ---- IInkStrokeDisp ----------------------------------------------------------------------------------------

both!(Stroke, STROKE, STROKE32, [ISTROKE], {
    stroke_id => b"ww", no_curve => b"ww", stroke_pen => b"ww", set_stroke_pen => b"ww", parent_ink::<Stroke> => b"ww",
    stroke_props => b"ww", stroke_cusps => b"ww", no_curve => b"ww", self_hits => b"ww", point_count => b"ww",
    packet_size => b"ww", packet_kinds => b"ww", is_deleted => b"ww", some_bounds::<Stroke> => b"www",
    stroke_hits => b"www", rect_hits => b"www", clip_stroke => b"ww", stroke_circle => b"wwwfw",
    stroke_near => b"wwwww", split_stroke => b"wfw", packet_metrics => b"wwwwww", stroke_points => b"wwww",
    set_points => b"wwwwwwww" => set_points32, stroke_points => b"wwww", packet_values => b"wwwww",
    set_values => b"wwwwwwwww" => set_values32, no_flat_curve => b"www", by_transform::<Stroke> => b"www",
    to_rect::<Stroke> => b"ww", move_by::<Stroke> => b"wff", turn_by::<Stroke> => b"wfff",
    shear_by::<Stroke> => b"wff", scale_by::<Stroke> => b"wff",
});
/// Mit dem Strich arbeiten, solange es ihn noch gibt
unsafe fn line<R>(this: usize, f: impl FnOnce(&mut Line) -> R) -> Result<R, HResult> {
    let me = data::<Stroke>(this);
    let mut s = state(me.parent());
    let i = s.position(me.id).ok_or(TPC_E_INVALID_STROKE)?;
    Ok(f(&mut s.lines[i]))
}
unsafe extern "win64" fn stroke_id(this: usize, out: *mut i32) -> HResult {
    put(out, data::<Stroke>(this).id)
}
/// Bézierkurven aus den Punkten berechnet Nocta nicht (KI-PE-081)
unsafe extern "win64" fn no_curve(_: usize, _out: *mut u8) -> HResult {
    missing("IInkStrokeDisp: Bézierkurven")
}
unsafe extern "win64" fn no_flat_curve(_: usize, _error: i32, _out: *mut u8) -> HResult {
    missing("IInkStrokeDisp::GetFlattenedBezierPoints")
}
/// Das Objekt teilt sich die Eigenschaften mit dem Strich, Änderungen wirken also sofort
unsafe extern "win64" fn stroke_pen(this: usize, out: *mut u8) -> HResult {
    let pen = ok!(line(this, |l| l.pen.clone()), out);
    give(out, PenObject(pen))
}
unsafe extern "win64" fn set_stroke_pen(this: usize, pen: usize) -> HResult {
    let Some(pen) = ours::<PenObject>(pen) else { return if pen == 0 { E_POINTER } else { E_INVALIDARG } };
    ok!(line(this, |l| l.pen = pen.0.clone()));
    state(data::<Stroke>(this).parent()).dirty = true;
    S_OK
}
unsafe extern "win64" fn stroke_props(this: usize, out: *mut u8) -> HResult {
    let props = ok!(line(this, |l| l.props.clone()), out);
    give(out, PropsObject(props))
}
unsafe extern "win64" fn stroke_cusps(this: usize, out: *mut u8) -> HResult {
    let v = ok!(line(this, |l| model::cusps(&l.points)));
    oleaut32::put_longs(out, &v)
}
unsafe fn put_places(out: *mut u8, v: &[f64]) -> HResult {
    oleaut32::put_floats(out, &v.iter().map(|f| *f as f32).collect::<Vec<_>>())
}
unsafe extern "win64" fn self_hits(this: usize, out: *mut u8) -> HResult {
    let v = ok!(line(this, |l| model::self_crossings(&l.points)));
    put_places(out, &v)
}
unsafe extern "win64" fn point_count(this: usize, out: *mut i32) -> HResult {
    let n = ok!(line(this, |l| l.points.len()));
    put(out, n as i32)
}
unsafe extern "win64" fn packet_size(_: usize, out: *mut i32) -> HResult {
    put(out, 8) // x und y zu je vier Byte
}
unsafe extern "win64" fn packet_kinds(_: usize, out: *mut u8) -> HResult {
    oleaut32::put_texts(out, &[PACKET_X, PACKET_Y])
}
unsafe extern "win64" fn is_deleted(this: usize, out: *mut i16) -> HResult {
    put_bool(out, line(this, |_| ()).is_err())
}
unsafe extern "win64" fn stroke_hits(this: usize, strokes: usize, out: *mut u8) -> HResult {
    let me = data::<Stroke>(this);
    let ids = ok!(ids_or_all(me.parent(), strokes));
    let mine = ok!(line(this, |l| l.points.clone()));
    let mut v: Vec<f64> = {
        let s = state(me.parent());
        s.chosen(&ids).filter(|l| l.id != me.id).flat_map(|l| model::crossings(&mine, &l.points)).collect()
    };
    v.sort_by(f64::total_cmp);
    put_places(out, &v)
}
/// Paare aus Anfang und Ende; -1 steht für einen Strich, der im Rechteck beginnt oder endet
unsafe extern "win64" fn rect_hits(this: usize, rect: usize, out: *mut u8) -> HResult {
    let r = ok!(rect_of(rect));
    let (mut v, last) = ok!(line(this, |l| (model::sections(&l.points, &r), l.points.len() as f64 - 1.0)));
    if let Some(first) = v.first_mut().filter(|s| s.0 == 0.0) {
        first.0 = -1.0;
    }
    if let Some(end) = v.last_mut().filter(|s| s.1 == last) {
        end.1 = -1.0;
    }
    put_places(out, &v.iter().flat_map(|s| [s.0, s.1]).collect::<Vec<_>>())
}
unsafe extern "win64" fn clip_stroke(this: usize, rect: usize) -> HResult {
    let r = ok!(rect_of(rect));
    ok!(line(this, |_| ()));
    let me = data::<Stroke>(this);
    state(me.parent()).keep(&[me.id], |l| model::sections(&l.points, &r));
    S_OK
}
unsafe extern "win64" fn stroke_circle(this: usize, x: i32, y: i32, radius: f32, out: *mut i16) -> HResult {
    let near = ok!(line(this, |l| l.near((x, y))));
    put_bool(out, near.is_some_and(|(_, d)| d <= radius as f64))
}
unsafe extern "win64" fn stroke_near(this: usize, x: i32, y: i32, distance: *mut f32, out: *mut f32) -> HResult {
    let Some((at, far)) = ok!(line(this, |l| l.near((x, y)))) else { return E_FAIL };
    put(distance, far as f32); // darf fehlen
    put(out, at as f32)
}
unsafe extern "win64" fn split_stroke(this: usize, at: f32, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    let me = data::<Stroke>(this);
    let id = {
        let mut s = state(me.parent());
        let Some(i) = s.position(me.id) else { return fail(out, TPC_E_INVALID_STROKE) };
        let (at, end) = (at as f64, s.lines[i].points.len() as f64 - 1.0);
        if !(at > 0.0 && at < end) {
            return fail(out, E_INVALIDARG);
        }
        let id = s.next_id();
        let points = &s.lines[i].points;
        let (first, second) = (model::piece(points, 0.0, at), model::piece(points, at, end));
        let new = s.lines[i].copy(id, second);
        s.lines[i].points = first;
        s.lines.insert(i + 1, new);
        s.dirty = true;
        id
    };
    give(out, Stroke { ink: me.ink.clone(), id })
}
/// Welcher der beiden Werte eines Punkts ist gemeint?
unsafe fn axis(name: *const u16) -> Result<usize, HResult> {
    if name.is_null() {
        return Err(E_POINTER);
    }
    let name = oleaut32::text(name);
    [PACKET_X, PACKET_Y].iter().position(|k| k.eq_ignore_ascii_case(&name)).ok_or(TPC_E_INVALID_PROPERTY)
}
/// Einheit und Auflösung des Tintenraums: 1000 Schritte je Zentimeter
unsafe extern "win64" fn packet_metrics(
    _: usize,
    name: *const u16,
    min: *mut i32,
    max: *mut i32,
    unit: *mut i32,
    resolution: *mut f32,
) -> HResult {
    const CENTIMETERS: i32 = 2;
    ok!(axis(name));
    if min.is_null() || max.is_null() || unit.is_null() || resolution.is_null() {
        return E_POINTER;
    }
    put(min, i32::MIN);
    put(max, i32::MAX);
    put(unit, CENTIMETERS);
    put(resolution, 1000.0)
}
/// GetPoints und GetPacketData: Ein Punkt besteht hier nur aus x und y, beide liefern also dasselbe
unsafe extern "win64" fn stroke_points(this: usize, from: i32, count: i32, out: *mut u8) -> HResult {
    let v = ok!(ok!(line(this, |l| range(l.points.len(), from, count).map(|r| flat(&l.points[r])))));
    oleaut32::put_longs(out, &v)
}
unsafe extern "win64" fn packet_values(this: usize, name: *const u16, from: i32, count: i32, out: *mut u8) -> HResult {
    let k = ok!(axis(name));
    let v = ok!(ok!(line(this, |l| range(l.points.len(), from, count).map(|r| flat(&l.points[r])))));
    oleaut32::put_longs(out, &v.into_iter().skip(k).step_by(2).collect::<Vec<_>>())
}
/// Punkte ab `from` überschreiben, höchstens so viele, wie der Strich hat
unsafe fn overwrite(this: usize, new: usize, from: i32, count: i32, out: *mut i32, set: impl Fn(&mut Point, usize)) -> HResult {
    let n = ok!(ok!(line(this, |l| {
        let r = range(l.points.len(), from, count)?;
        Ok(l.points[r].iter_mut().take(new).enumerate().map(|(i, p)| set(p, i)).count())
    })));
    state(data::<Stroke>(this).parent()).dirty = true;
    put(out, n as i32)
}
words!(set_points32 = set_points(*, from: i32, count: i32, out: *mut i32));
unsafe extern "win64" fn set_points(this: usize, points: *const u8, from: i32, count: i32, out: *mut i32) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    let Some(v) = oleaut32::longs(points).filter(|p| p.len() % 2 == 0) else { return E_INVALIDARG };
    let v = pairs(&v);
    overwrite(this, v.len(), from, count, out, |p, i| *p = v[i])
}
words!(set_values32 = set_values(name: *const u16, *, from: i32, count: i32, out: *mut i32));
unsafe extern "win64" fn set_values(this: usize, name: *const u16, values: *const u8, from: i32, count: i32, out: *mut i32) -> HResult {
    let k = ok!(axis(name));
    if out.is_null() {
        return E_POINTER;
    }
    let Some(v) = oleaut32::longs(values) else { return E_INVALIDARG };
    overwrite(this, v.len(), from, count, out, |p, i| *(if k == 0 { &mut p.0 } else { &mut p.1 }) = v[i])
}

// ---- IInkDrawingAttributes ---------------------------------------------------------------------------------

both!(PenObject, PEN, PEN32, [IPEN], {
    pen_color => b"ww", set_pen_color => b"ww", pen_width => b"ww", set_pen_width => b"wf", pen_height => b"ww",
    set_pen_height => b"wf", pen_fit => b"ww", set_pen_fit => b"ww", pen_ignore => b"ww", set_pen_ignore => b"ww",
    pen_smooth => b"ww", set_pen_smooth => b"ww", pen_clear => b"ww", set_pen_clear => b"ww", pen_raster => b"ww",
    set_pen_raster => b"ww", pen_tip => b"ww", set_pen_tip => b"ww", pen_props => b"ww", clone_pen => b"ww",
});
unsafe fn pen<'a>(this: usize) -> std::sync::MutexGuard<'a, Pen> {
    data::<PenObject>(this).0.lock().unwrap()
}
/// Lesen und Schreiben einer Eigenschaft; der Ausdruck am Ende sagt, welche Werte gelten
macro_rules! property {
    ($get:ident, $set:ident, $field:ident: $t:ty, $v:ident => $valid:expr) => {
        unsafe extern "win64" fn $get(this: usize, out: *mut $t) -> HResult {
            put(out, pen(this).$field)
        }
        unsafe extern "win64" fn $set(this: usize, $v: $t) -> HResult {
            if !$valid {
                return E_INVALIDARG;
            }
            pen(this).$field = $v;
            S_OK
        }
    };
    ($get:ident, $set:ident, $field:ident) => {
        unsafe extern "win64" fn $get(this: usize, out: *mut i16) -> HResult {
            put_bool(out, pen(this).$field)
        }
        unsafe extern "win64" fn $set(this: usize, v: i16) -> HResult {
            pen(this).$field = v != 0;
            S_OK
        }
    };
}
property!(pen_color, set_pen_color, color: i32, v => v & 0xFF00_0000_u32 as i32 == 0);
property!(pen_width, set_pen_width, width: f32, v => v.is_finite() && v > 0.0);
property!(pen_height, set_pen_height, height: f32, v => v.is_finite() && v > 0.0);
property!(pen_fit, set_pen_fit, fit_to_curve);
property!(pen_ignore, set_pen_ignore, ignore_pressure);
property!(pen_smooth, set_pen_smooth, smooth);
property!(pen_clear, set_pen_clear, transparency: i32, v => (0..=255).contains(&v));
property!(pen_raster, set_pen_raster, raster: i32, v => (1..=16).contains(&v));
property!(pen_tip, set_pen_tip, tip: i32, v => (0..=1).contains(&v));
unsafe extern "win64" fn pen_props(this: usize, out: *mut u8) -> HResult {
    let p = pen(this).props.clone();
    give(out, PropsObject(p))
}
unsafe extern "win64" fn clone_pen(this: usize, out: *mut u8) -> HResult {
    give(out, PenObject(copy_pen(&data::<PenObject>(this).0)))
}

// ---- IInkExtendedProperties --------------------------------------------------------------------------------

both!(PropsObject, PROPS, PROPS32, [IPROPS], {
    props_count => b"ww", props_enum => b"ww", props_item => b"wwwwww" => props_item32,
    props_add => b"wwwwwww" => props_add32, props_take => b"wwwww" => props_take32, props_clear => b"w",
    props_has => b"www",
});
/// GUID in einheitlicher Schreibweise
fn guid_text(s: &str) -> Option<String> {
    ole32::parse_guid(s).map(|g| ole32::guid_string(g.as_ptr()))
}
/// Stelle eines Eintrags nach Nummer oder Name
unsafe fn place(key: *const u8, len: usize, named: impl Fn(&str) -> Option<usize>) -> Option<usize> {
    match oleaut32::name(key)? {
        Name::Number(i) => usize::try_from(i).ok().filter(|i| *i < len),
        Name::Text(s) => named(&s),
    }
}
unsafe fn prop_place(p: &[(String, Variant)], key: *const u8) -> Option<usize> {
    place(key, p.len(), |s| p.iter().position(|(g, _)| g.eq_ignore_ascii_case(s)))
}
unsafe fn props<'a>(this: usize) -> &'a Props {
    &data::<PropsObject>(this).0
}
unsafe extern "win64" fn props_count(this: usize, out: *mut i32) -> HResult {
    put(out, props(this).lock().unwrap().len() as i32)
}
unsafe extern "win64" fn props_enum(this: usize, out: *mut u8) -> HResult {
    let guids: Vec<String> = props(this).lock().unwrap().iter().map(|p| p.0.clone()).collect();
    let one = |guid| Ref::adopt(new(PropObject { all: props(this).clone(), guid }));
    give(out, Enumerator { list: guids.into_iter().map(one).collect(), at: Mutex::default() })
}
words!(props_item32 = props_item(*, out: *mut u8));
unsafe extern "win64" fn props_item(this: usize, key: *const u8, out: *mut u8) -> HResult {
    let guid = {
        let p = props(this).lock().unwrap();
        prop_place(&p, key).map(|i| p[i].0.clone())
    };
    match guid {
        Some(guid) => give(out, PropObject { all: props(this).clone(), guid }),
        None => fail(out, E_INVALIDARG),
    }
}
words!(props_add32 = props_add(guid: *const u16, *, out: *mut u8));
/// Eine schon vorhandene Angabe bekommt den neuen Wert
unsafe extern "win64" fn props_add(this: usize, guid: *const u16, value: *const u8, out: *mut u8) -> HResult {
    let (Some(guid), Some(value)) = (guid_text(&oleaut32::text(guid)), Variant::of(value)) else {
        return fail(out, E_INVALIDARG);
    };
    if out.is_null() {
        return E_POINTER;
    }
    store(props(this), &guid, value);
    give(out, PropObject { all: props(this).clone(), guid })
}
fn store(all: &Props, guid: &str, value: Variant) {
    let mut p = all.lock().unwrap();
    match p.iter_mut().find(|(g, _)| g == guid) {
        Some(old) => old.1 = value,
        None => p.push((guid.to_string(), value)),
    }
}
words!(props_take32 = props_take(*));
unsafe extern "win64" fn props_take(this: usize, key: *const u8) -> HResult {
    let mut p = props(this).lock().unwrap();
    let Some(i) = prop_place(&p, key) else { return E_INVALIDARG };
    p.remove(i);
    S_OK
}
unsafe extern "win64" fn props_clear(this: usize) -> HResult {
    props(this).lock().unwrap().clear();
    S_OK
}
unsafe extern "win64" fn props_has(this: usize, guid: *const u16, out: *mut i16) -> HResult {
    let guid = oleaut32::text(guid);
    put_bool(out, props(this).lock().unwrap().iter().any(|(g, _)| g.eq_ignore_ascii_case(&guid)))
}

both!(PropObject, PROP, PROP32, [IPROP], {
    prop_guid => b"ww", prop_value => b"ww", set_prop_value => b"wwwww" => set_prop_value32,
});
unsafe extern "win64" fn prop_guid(this: usize, out: *mut u8) -> HResult {
    put_text(out, &data::<PropObject>(this).guid)
}
unsafe extern "win64" fn prop_value(this: usize, out: *mut u8) -> HResult {
    let me = data::<PropObject>(this);
    let p = me.all.lock().unwrap();
    p.iter().find(|(g, _)| *g == me.guid).map_or(E_FAIL, |(_, v)| v.give(out))
}
words!(set_prop_value32 = set_prop_value(*));
unsafe extern "win64" fn set_prop_value(this: usize, value: *const u8) -> HResult {
    let Some(v) = Variant::of(value) else { return E_INVALIDARG };
    let me = data::<PropObject>(this);
    store(&me.all, &me.guid, v);
    S_OK
}

// ---- IInkCustomStrokes -------------------------------------------------------------------------------------

both!(Custom, CUSTOM, CUSTOM32, [ICUSTOM], {
    custom_count => b"ww", custom_enum => b"ww", custom_item => b"wwwwww" => custom_item32, custom_add => b"www",
    custom_take => b"wwwww" => custom_take32, custom_clear => b"w",
});
unsafe fn custom_place(s: &State, key: *const u8) -> Option<usize> {
    place(key, s.custom.len(), |n| s.custom.iter().position(|(k, _)| k == n))
}
unsafe extern "win64" fn custom_count(this: usize, out: *mut i32) -> HResult {
    put(out, state(data::<Custom>(this).0.ptr()).custom.len() as i32)
}
unsafe extern "win64" fn custom_enum(this: usize, out: *mut u8) -> HResult {
    let ink = &data::<Custom>(this).0;
    let all = state(ink.ptr()).custom.clone();
    let one = |(_, ids)| Ref::adopt(new(Strokes { ink: ink.clone(), ids: Mutex::new(ids) }));
    give(out, Enumerator { list: all.into_iter().map(one).collect(), at: Mutex::default() })
}
words!(custom_item32 = custom_item(*, out: *mut u8));
unsafe extern "win64" fn custom_item(this: usize, key: *const u8, out: *mut u8) -> HResult {
    let ink = data::<Custom>(this).0.ptr();
    let ids = {
        let s = state(ink);
        // Gelöschte Striche stehen nicht mehr in der Sammlung
        custom_place(&s, key).map(|i| s.custom[i].1.iter().copied().filter(|id| s.position(*id).is_some()).collect())
    };
    match ids {
        Some(ids) => give_strokes(out, ink, ids),
        None => fail(out, E_INVALIDARG),
    }
}
unsafe extern "win64" fn custom_add(this: usize, name: *const u16, strokes: usize) -> HResult {
    let ink = data::<Custom>(this).0.ptr();
    let (name, ids) = (oleaut32::text(name), ok!(own_ids(ink, strokes)));
    let mut s = state(ink);
    if name.is_empty() || s.custom.iter().any(|(n, _)| *n == name) {
        return E_INVALIDARG;
    }
    s.custom.push((name, ids));
    s.dirty = true;
    S_OK
}
words!(custom_take32 = custom_take(*));
unsafe extern "win64" fn custom_take(this: usize, key: *const u8) -> HResult {
    let mut s = state(data::<Custom>(this).0.ptr());
    let Some(i) = custom_place(&s, key) else { return E_INVALIDARG };
    s.custom.remove(i);
    s.dirty = true;
    S_OK
}
unsafe extern "win64" fn custom_clear(this: usize) -> HResult {
    state(data::<Custom>(this).0.ptr()).custom.clear();
    S_OK
}

// ---- IInkRectangle -----------------------------------------------------------------------------------------

both!(RectObject, RECT, RECT32, [IRECT], {
    rect_side::<0> => b"ww", set_rect_side::<0> => b"ww", rect_side::<1> => b"ww", set_rect_side::<1> => b"ww",
    rect_side::<2> => b"ww", set_rect_side::<2> => b"ww", rect_side::<3> => b"ww", set_rect_side::<3> => b"ww",
    rect_data => b"ww", set_rect_data => b"wwwww" => set_rect_data32, rect_sides => b"wwwww", set_rect_sides => b"wwwww",
});
/// Seiten in der Reihenfolge von GetRectangle: oben, links, unten, rechts
fn side(r: &mut Rect, i: usize) -> &mut i32 {
    [&mut r.top, &mut r.left, &mut r.bottom, &mut r.right].into_iter().nth(i).expect("vier Seiten")
}
unsafe fn rect<'a>(this: usize) -> std::sync::MutexGuard<'a, Rect> {
    data::<RectObject>(this).0.lock().unwrap()
}
unsafe extern "win64" fn rect_side<const I: usize>(this: usize, out: *mut i32) -> HResult {
    put(out, *side(&mut rect(this), I))
}
unsafe extern "win64" fn set_rect_side<const I: usize>(this: usize, v: i32) -> HResult {
    *side(&mut rect(this), I) = v;
    S_OK
}
/// Struktur RECT: links, oben, rechts, unten
unsafe extern "win64" fn rect_data(this: usize, out: *mut [i32; 4]) -> HResult {
    let r = *rect(this);
    put(out, [r.left, r.top, r.right, r.bottom])
}
words!(set_rect_data32 = set_rect_data(*));
unsafe extern "win64" fn set_rect_data(this: usize, v: *const u8) -> HResult {
    if v.is_null() {
        return E_POINTER;
    }
    let [left, top, right, bottom] = (v as *const [i32; 4]).read_unaligned();
    *rect(this) = Rect { left, top, right, bottom };
    S_OK
}
unsafe extern "win64" fn rect_sides(this: usize, top: *mut i32, left: *mut i32, bottom: *mut i32, right: *mut i32) -> HResult {
    let r = *rect(this);
    if top.is_null() || left.is_null() || bottom.is_null() || right.is_null() {
        return E_POINTER;
    }
    put(top, r.top);
    put(left, r.left);
    put(bottom, r.bottom);
    put(right, r.right)
}
unsafe extern "win64" fn set_rect_sides(this: usize, top: i32, left: i32, bottom: i32, right: i32) -> HResult {
    *rect(this) = Rect { left, top, right, bottom };
    S_OK
}

// ---- IInkTransform -----------------------------------------------------------------------------------------

both!(Transform, TRANSFORM, TRANSFORM32, [ITRANSFORM], {
    reset_transform => b"w", shift_transform => b"wff", turn_transform => b"wfff", mirror_transform => b"www",
    shear_transform => b"wff", scale_transform => b"wff", transform_cells => b"wwwwwww", set_cells => b"wffffff",
    cell::<0> => b"ww", set_cell::<0> => b"wf", cell::<1> => b"ww", set_cell::<1> => b"wf",
    cell::<2> => b"ww", set_cell::<2> => b"wf", cell::<3> => b"ww", set_cell::<3> => b"wf",
    cell::<4> => b"ww", set_cell::<4> => b"wf", cell::<5> => b"ww", set_cell::<5> => b"wf",
    transform_data => b"ww", set_transform_data => b"wffffff" => set_cells,
});
unsafe fn matrix<'a>(this: usize) -> std::sync::MutexGuard<'a, Matrix> {
    data::<Transform>(this).0.lock().unwrap()
}
unsafe fn append(this: usize, m: Matrix) -> HResult {
    let mut me = matrix(this);
    *me = me.then(m);
    S_OK
}
unsafe extern "win64" fn reset_transform(this: usize) -> HResult {
    *matrix(this) = Matrix::UNIT;
    S_OK
}
unsafe extern "win64" fn shift_transform(this: usize, x: f32, y: f32) -> HResult {
    append(this, Matrix::shift(x, y))
}
unsafe extern "win64" fn turn_transform(this: usize, degrees: f32, x: f32, y: f32) -> HResult {
    append(this, Matrix::turn(degrees, x, y))
}
unsafe extern "win64" fn mirror_transform(this: usize, across: i16, down: i16) -> HResult {
    let sign = |v: i16| if v != 0 { -1.0 } else { 1.0 };
    append(this, Matrix::scale(sign(across), sign(down)))
}
unsafe extern "win64" fn shear_transform(this: usize, x: f32, y: f32) -> HResult {
    append(this, Matrix::shear(x, y))
}
unsafe extern "win64" fn scale_transform(this: usize, x: f32, y: f32) -> HResult {
    append(this, Matrix::scale(x, y))
}
unsafe extern "win64" fn transform_cells(
    this: usize,
    a: *mut f32,
    b: *mut f32,
    c: *mut f32,
    d: *mut f32,
    e: *mut f32,
    f: *mut f32,
) -> HResult {
    let (m, to) = (matrix(this).m, [a, b, c, d, e, f]);
    if to.iter().any(|p| p.is_null()) {
        return E_POINTER;
    }
    to.into_iter().zip(m).for_each(|(p, v)| p.write_unaligned(v));
    S_OK
}
unsafe extern "win64" fn set_cells(this: usize, a: f32, b: f32, c: f32, d: f32, e: f32, f: f32) -> HResult {
    matrix(this).m = [a, b, c, d, e, f];
    S_OK
}
unsafe extern "win64" fn cell<const I: usize>(this: usize, out: *mut f32) -> HResult {
    put(out, matrix(this).m[I])
}
unsafe extern "win64" fn set_cell<const I: usize>(this: usize, v: f32) -> HResult {
    matrix(this).m[I] = v;
    S_OK
}
/// Die Struktur XFORM hat dieselbe Reihenfolge wie die Matrix
unsafe extern "win64" fn transform_data(this: usize, out: *mut [f32; 6]) -> HResult {
    put(out, matrix(this).m)
}
unsafe extern "win64" fn set_transform_data(this: usize, v: *const [f32; 6]) -> HResult {
    if v.is_null() {
        return E_POINTER;
    }
    matrix(this).m = v.read_unaligned();
    S_OK
}

// ---- IEnumVARIANT ------------------------------------------------------------------------------------------

/// Aufzählung über Objekte, auch für die Sammlungen anderer Bausteine
pub(super) unsafe fn give_enumerator(out: *mut u8, list: Vec<Ref>) -> HResult {
    give(out, Enumerator { list, at: Mutex::default() })
}

interface!(ENUM, [IENUM], { enum_next => b"wwww", enum_skip => b"ww", enum_reset => b"w", enum_clone => b"ww" });
impl Class for Enumerator {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&ENUM] }
    }
}
unsafe extern "win64" fn enum_next(this: usize, n: u32, out: *mut u8, got: *mut u32) -> HResult {
    if out.is_null() || (got.is_null() && n != 1) {
        return E_POINTER;
    }
    let me = data::<Enumerator>(this);
    let mut at = me.at.lock().unwrap();
    let some = &me.list[*at..me.list.len().min(*at + n as usize)];
    for (i, r) in some.iter().enumerate() {
        oleaut32::put_object(out.add(i * oleaut32::variant_bytes()), r.clone().into_raw());
    }
    *at += some.len();
    put(got, some.len() as u32); // darf fehlen
    if some.len() == n as usize {
        S_OK
    } else {
        S_FALSE
    }
}
unsafe extern "win64" fn enum_skip(this: usize, n: u32) -> HResult {
    let me = data::<Enumerator>(this);
    skip_of(me.list.len(), &me.at, n)
}
unsafe extern "win64" fn enum_reset(this: usize) -> HResult {
    *data::<Enumerator>(this).at.lock().unwrap() = 0;
    S_OK
}
unsafe extern "win64" fn enum_clone(this: usize, out: *mut u8) -> HResult {
    let me = data::<Enumerator>(this);
    let at = *me.at.lock().unwrap();
    give(out, Enumerator { list: me.list.clone(), at: Mutex::new(at) })
}
