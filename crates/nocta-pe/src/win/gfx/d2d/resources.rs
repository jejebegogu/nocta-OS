//! Was ein Zeichenziel von Direct2D benutzt: Bilder, Pinsel, Farbverläufe, Strichstile, Ebenen und
//! gemerkte Zeichenzustände.
//!
//! Quellen: Microsoft-Dokumentation „ID2D1Bitmap1“, „ID2D1Brush“ und die davon abgeleiteten Pinsel,
//! „ID2D1GradientStopCollection1“, „ID2D1StrokeStyle1“, „ID2D1DrawingStateBlock1“,
//! „D2D1_BITMAP_OPTIONS“, „D2D1_MAP_OPTIONS“.

use super::super::com::*;
use super::super::surface::{pixel_bytes, Surface};
use super::paint::{Ink, Paint, Picture, Ramp};
use super::path::{Matrix, Point, Style};
use super::{get_factory, point, target, BITMAP_CANNOT_DRAW, UNSUPPORTED_FORMAT, WRONG_STATE};
use std::sync::{Arc, Mutex};

pub const IRESOURCE: Iid = guid(0x2cd9_0691, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);
pub const IIMAGE: Iid = guid(0x6501_9f75, 0x8da2, 0x497c, 0xb32c_dfa3_4e48_ede6);
pub const IBITMAP: Iid = guid(0xa229_6057, 0xea42, 0x4099, 0x983b_539f_b650_5426);
const IBITMAP1: Iid = guid(0xa898_a84c, 0x3873, 0x4588, 0xb08b_ebbf_978d_f041);
pub const IBRUSH: Iid = guid(0x2cd9_06a8, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);
const ISOLID: Iid = guid(0x2cd9_06a9, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);
const IBITMAP_BRUSH: Iid = guid(0x2cd9_06aa, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);
const IBITMAP_BRUSH1: Iid = guid(0x4134_3a53, 0xe41a, 0x49a2, 0x91cd_2179_3bbb_62e5);
const ILINEAR: Iid = guid(0x2cd9_06ab, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);
const IRADIAL: Iid = guid(0x2cd9_06ac, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);
const IIMAGE_BRUSH: Iid = guid(0xfe9e_984d, 0x3f95, 0x407c, 0xb5db_cb94_d4e8_f87c);
const ISTOPS: Iid = guid(0x2cd9_06a7, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);
const ISTOPS1: Iid = guid(0xae15_72f4, 0x5dd0, 0x4777, 0x998b_9279_472a_e63b);
const ILAYER: Iid = guid(0x2cd9_069b, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);
const ISTYLE: Iid = guid(0x2cd9_069d, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);
const ISTYLE1: Iid = guid(0x10a7_2a66, 0xe91c, 0x43f4, 0x993f_ddf4_b82b_0b4a);
const ISTATE: Iid = guid(0x2850_6e39, 0xebf6, 0x46a1, 0xbb47_fd85_565a_b957);
const ISTATE1: Iid = guid(0x689f_1f85, 0xc72e, 0x4e33, 0x8f19_8575_4efd_5ace);

// ---- Bilder --------------------------------------------------------------------------------------------

/// D2D1_ALPHA_MODE: UNKNOWN 0, PREMULTIPLIED 1, STRAIGHT 2, IGNORE 3
pub const PREMULTIPLIED: u32 = 1;
pub const IGNORE: u32 = 3;
/// D2D1_BITMAP_OPTIONS
pub const OPTION_TARGET: u32 = 1;
const OPTION_CANNOT_DRAW: u32 = 2;
const OPTION_CPU_READ: u32 = 4;

pub struct Bitmap {
    pub factory: Ref,
    pub surface: Arc<Surface>,
    pub alpha: u32,
    pub dpi: [f32; 2],
    pub options: u32,
    /// DXGI-Fläche, von der das Bild stammt
    pub dxgi: Ref,
}
impl Class for Bitmap {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&BITMAP] }
    }
}
/// Eigenschaften eines neuen Bildes: Format, Deckkraft, Auflösung, Verwendung
#[derive(Clone, Copy)]
pub struct Props {
    pub format: u32,
    pub alpha: u32,
    pub dpi: [f32; 2],
    pub options: u32,
}
impl Props {
    /// D2D1_BITMAP_PROPERTIES, mit `more` auch D2D1_BITMAP_PROPERTIES1. Null heißt „wie die Vorlage“.
    pub unsafe fn read(p: *const u32, more: bool, format: u32, alpha: u32, dpi: [f32; 2]) -> Props {
        let mut out = Props { format, alpha, dpi, options: 0 };
        if p.is_null() {
            return out;
        }
        let at = |i: usize| p.add(i).read_unaligned();
        if at(0) != 0 {
            out.format = at(0);
        }
        if at(1) != 0 {
            out.alpha = at(1);
        }
        let own = [at(2), at(3)].map(f32::from_bits);
        if own != [0.0; 2] {
            out.dpi = own;
        } else {
            out.dpi = [96.0; 2];
        }
        if more {
            out.options = at(4);
        }
        out
    }
}
impl Bitmap {
    /// Neues Bild, auf Wunsch mit Inhalt
    pub unsafe fn new(factory: Ref, w: u32, h: u32, src: *const u8, pitch: u32, p: Props) -> Result<Bitmap, HResult> {
        if pixel_bytes(p.format).is_none() || !matches!(p.alpha, PREMULTIPLIED | IGNORE) {
            // Vorverrechnen verlangt auch Windows vom Programm; A8 kennt nur eine Art von Deckkraft.
            return Err(UNSUPPORTED_FORMAT);
        }
        let surface = Surface::new(w, h, p.format).ok_or(E_INVALIDARG)?;
        if !src.is_null() {
            surface.write([0, 0, w, h], src, pitch as usize);
        }
        Ok(Bitmap::over(factory, Arc::new(surface), p, Ref::NONE))
    }
    pub fn over(factory: Ref, surface: Arc<Surface>, p: Props, dxgi: Ref) -> Bitmap {
        Bitmap { factory, surface, alpha: p.alpha, dpi: p.dpi, options: p.options, dxgi }
    }
    /// Ganzes Bild als Quelle zum Malen
    pub fn picture(&self, quality: u32) -> Result<Picture, HResult> {
        if self.options & OPTION_CANNOT_DRAW != 0 {
            return Err(BITMAP_CANNOT_DRAW);
        }
        let area = [0.0, 0.0, self.surface.w as f32, self.surface.h as f32];
        Ok(Picture { surface: self.surface.clone(), opaque: self.alpha == IGNORE, area, extend: [0, 0], quality })
    }
    /// Geräteunabhängige Einheiten in Bildpunkte
    pub fn to_pixels(&self) -> Matrix {
        Matrix::scale(self.dpi[0] / 96.0, self.dpi[1] / 96.0)
    }
}
interface!(BITMAP, [IRESOURCE, IIMAGE, IBITMAP, IBITMAP1], {
    bitmap_factory => b"ww",
    bitmap_size => b"ww",
    bitmap_pixel_size => b"ww",
    bitmap_format => b"ww",
    bitmap_dpi => b"www",
    bitmap_copy => b"wwww",
    bitmap_copy_target => b"wwww",
    bitmap_copy_memory => b"wwww",
    bitmap_color_context => b"ww",
    bitmap_options => b"w",
    bitmap_surface => b"ww",
    bitmap_map => b"www",
    bitmap_unmap => b"w",
});
unsafe fn bitmap<'a>(this: usize) -> &'a Bitmap {
    data::<Bitmap>(this)
}
unsafe extern "win64" fn bitmap_factory(this: usize, out: *mut u8) {
    get_factory(&bitmap(this).factory, out);
}
unsafe extern "win64" fn bitmap_size(this: usize, out: *mut [f32; 2]) -> *mut [f32; 2] {
    let b = bitmap(this);
    out.write_unaligned([b.surface.w as f32 * 96.0 / b.dpi[0], b.surface.h as f32 * 96.0 / b.dpi[1]]);
    out
}
unsafe extern "win64" fn bitmap_pixel_size(this: usize, out: *mut [u32; 2]) -> *mut [u32; 2] {
    out.write_unaligned([bitmap(this).surface.w, bitmap(this).surface.h]);
    out
}
unsafe extern "win64" fn bitmap_format(this: usize, out: *mut [u32; 2]) -> *mut [u32; 2] {
    out.write_unaligned([bitmap(this).surface.format, bitmap(this).alpha]);
    out
}
unsafe extern "win64" fn bitmap_dpi(this: usize, x: *mut f32, y: *mut f32) {
    x.write_unaligned(bitmap(this).dpi[0]);
    y.write_unaligned(bitmap(this).dpi[1]);
}
/// Ausschnitt nach `at` (Bildpunkte) kopieren; beide dürfen fehlen
unsafe fn copy(to: &Surface, at: *const [u32; 2], from: &Surface, rect: *const [u32; 4]) -> HResult {
    let [x, y] = if at.is_null() { [0, 0] } else { at.read_unaligned() };
    let rect = (!rect.is_null()).then(|| rect.read_unaligned());
    if to.copy(x, y, from, rect) {
        S_OK
    } else {
        UNSUPPORTED_FORMAT
    }
}
unsafe extern "win64" fn bitmap_copy(this: usize, at: *const [u32; 2], from: usize, rect: *const [u32; 4]) -> HResult {
    ours::<Bitmap>(from).map_or(E_INVALIDARG, |b| copy(&bitmap(this).surface, at, &b.surface, rect))
}
unsafe extern "win64" fn bitmap_copy_target(this: usize, at: *const [u32; 2], from: usize, rect: *const [u32; 4]) -> HResult {
    target::surface_of(from).map_or(E_INVALIDARG, |s| copy(&bitmap(this).surface, at, &s, rect))
}
unsafe extern "win64" fn bitmap_copy_memory(this: usize, rect: *const [u32; 4], src: *const u8, pitch: u32) -> HResult {
    let s = &bitmap(this).surface;
    let r = if rect.is_null() { [0, 0, s.w, s.h] } else { rect.read_unaligned() };
    if src.is_null() || r[0] > r[2] || r[1] > r[3] || r[2] > s.w || r[3] > s.h {
        return E_INVALIDARG;
    }
    s.write(r, src, pitch as usize);
    S_OK
}
/// Ohne Farbprofil gibt es keins zurück.
unsafe extern "win64" fn bitmap_color_context(_this: usize, out: *mut u8) {
    fail(out, S_OK);
}
unsafe extern "win64" fn bitmap_options(this: usize) -> u32 {
    bitmap(this).options
}
unsafe extern "win64" fn bitmap_surface(this: usize, out: *mut u8) -> HResult {
    let b = bitmap(this);
    if b.dxgi.ptr() == 0 {
        return fail(out, E_FAIL);
    }
    b.dxgi.put(out);
    S_OK
}
/// D2D1_MAPPED_RECT { pitch, bits }, bei 64 Bit mit Lücke dazwischen
unsafe extern "win64" fn bitmap_map(this: usize, _options: u32, out: *mut u8) -> HResult {
    let b = bitmap(this);
    if out.is_null() || b.options & OPTION_CPU_READ == 0 {
        return E_INVALIDARG;
    }
    (out as *mut u32).write_unaligned(b.surface.pitch as u32);
    crate::wow::put_ptr(out.add(crate::wow::ptr_size()), b.surface.ptr() as usize);
    S_OK
}
unsafe extern "win64" fn bitmap_unmap(_this: usize) -> HResult {
    S_OK
}

// ---- Farbverläufe --------------------------------------------------------------------------------------

pub struct Stops {
    pub factory: Ref,
    /// D2D1_GRADIENT_STOP: Stelle, Rot, Grün, Blau, Deckkraft
    stops: Vec<[f32; 5]>,
    /// D2D1_GAMMA, D2D1_EXTEND_MODE
    gamma: u32,
    extend: u32,
    /// Farbräume davor und danach, Genauigkeit, Mischung (0 mit, 1 ohne Vorverrechnen)
    more: [u32; 4],
    ramp: Arc<Ramp>,
}
impl Class for Stops {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&STOPS] }
    }
}
impl Stops {
    /// `more`: siehe Feld; `None` bei der alten Fassung ohne diese Angaben
    pub unsafe fn new(factory: Ref, p: *const [f32; 5], n: u32, gamma: u32, extend: u32, more: Option<[u32; 4]>) -> Option<Stops> {
        if p.is_null() || n == 0 || extend > 2 {
            return None;
        }
        let stops: Vec<[f32; 5]> = (0..n as usize).map(|i| p.add(i).read_unaligned()).collect();
        // D2D1_COLOR_SPACE_SRGB 1, D2D1_COLOR_SPACE_SCRGB 2 (linear)
        let more = more.unwrap_or([1, 1 + gamma, 1, 0]);
        let list: Vec<_> = stops.iter().map(|s| (s[0], [s[1], s[2], s[3], s[4]])).collect();
        let ramp = Arc::new(Ramp::new(&list, gamma == 1, more[3] == 0));
        Some(Stops { factory, stops, gamma, extend, more, ramp })
    }
}
interface!(STOPS, [IRESOURCE, ISTOPS, ISTOPS1], {
    stops_factory => b"ww",
    stops_count => b"w",
    stops_get => b"www",
    stops_gamma => b"w",
    stops_extend => b"w",
    stops_get => b"www",
    stops_pre => b"w",
    stops_post => b"w",
    stops_precision => b"w",
    stops_mode => b"w",
});
unsafe fn stops<'a>(this: usize) -> &'a Stops {
    data::<Stops>(this)
}
unsafe extern "win64" fn stops_factory(this: usize, out: *mut u8) {
    get_factory(&stops(this).factory, out);
}
unsafe extern "win64" fn stops_count(this: usize) -> u32 {
    stops(this).stops.len() as u32
}
unsafe extern "win64" fn stops_get(this: usize, out: *mut [f32; 5], n: u32) {
    for i in 0..n as usize {
        out.add(i).write_unaligned(stops(this).stops.get(i).copied().unwrap_or_default());
    }
}
unsafe extern "win64" fn stops_gamma(this: usize) -> u32 {
    stops(this).gamma
}
unsafe extern "win64" fn stops_extend(this: usize) -> u32 {
    stops(this).extend
}
unsafe extern "win64" fn stops_pre(this: usize) -> u32 {
    stops(this).more[0]
}
unsafe extern "win64" fn stops_post(this: usize) -> u32 {
    stops(this).more[1]
}
unsafe extern "win64" fn stops_precision(this: usize) -> u32 {
    stops(this).more[2]
}
unsafe extern "win64" fn stops_mode(this: usize) -> u32 {
    stops(this).more[3]
}

// ---- Pinsel --------------------------------------------------------------------------------------------

#[derive(Clone)]
pub enum Kind {
    Solid([f32; 4]),
    /// Anfang und Ende
    Linear([f32; 4], Ref),
    /// Mitte, Versatz des Ausgangspunkts, Radien
    Radial([f32; 6], Ref),
    /// Bild, Fortsetzung in beiden Richtungen, Verfahren
    Bitmap(Ref, [u32; 3]),
    /// Dazu der Ausschnitt
    Image(Ref, [u32; 3], [f32; 4]),
}
struct Look {
    opacity: f32,
    transform: Matrix,
    kind: Kind,
}
pub struct Brush {
    factory: Ref,
    interfaces: &'static [&'static Interface],
    look: Mutex<Look>,
}
impl Class for Brush {
    fn interfaces(&self) -> &'static [&'static Interface] {
        self.interfaces
    }
}
impl Brush {
    /// `props`: D2D1_BRUSH_PROPERTIES { opacity, transform }, darf null sein
    pub unsafe fn new(factory: Ref, kind: Kind, props: *const [f32; 7]) -> Brush {
        let interfaces: &'static [&'static Interface] = match kind {
            Kind::Solid(_) => const { &[&SOLID] },
            Kind::Linear(..) => const { &[&LINEAR] },
            Kind::Radial(..) => const { &[&RADIAL] },
            Kind::Bitmap(..) => const { &[&BITMAP_BRUSH] },
            Kind::Image(..) => const { &[&IMAGE_BRUSH] },
        };
        let (opacity, transform) = match props.is_null() {
            true => (1.0, Matrix::IDENTITY),
            false => {
                let [o, a, b, c, d, e, f] = props.read_unaligned();
                (o, Matrix([a, b, c, d, e, f]))
            }
        };
        Brush { factory, interfaces, look: Mutex::new(Look { opacity, transform, kind }) }
    }
    /// Farbquelle für ein Ziel, dessen Abbildung `world` ist
    pub unsafe fn paint(&self, world: &Matrix) -> Result<Paint, HResult> {
        let l = self.look.lock().unwrap();
        let picture = |image: &Ref, m: &[u32; 3]| {
            if image.ptr() == 0 {
                return Err(WRONG_STATE);
            }
            let Some(b) = ours::<Bitmap>(image.ptr()) else {
                gap("Pinsel aus etwas anderem als einem Bild");
                return Err(E_NOTIMPL);
            };
            Ok((Picture { extend: [m[0], m[1]], ..b.picture(m[2])? }, b.to_pixels()))
        };
        let gradient = |s: &Ref| ours::<Stops>(s.ptr()).map(|s| (s.ramp.clone(), s.extend)).ok_or(E_INVALIDARG);
        let mut last = Matrix::IDENTITY;
        let ink = match &l.kind {
            Kind::Solid(c) => return Ok(Paint { ink: Ink::Solid(*c), inverse: Matrix::IDENTITY, opacity: l.opacity }),
            Kind::Linear(v, s) => {
                let (ramp, extend) = gradient(s)?;
                Ink::Linear { ramp, extend, from: (v[0], v[1]), to: (v[2], v[3]) }
            }
            Kind::Radial(v, s) => {
                let (ramp, extend) = gradient(s)?;
                Ink::Radial { ramp, extend, center: (v[0], v[1]), offset: (v[2], v[3]), radius: (v[4], v[5]) }
            }
            Kind::Bitmap(b, m) => {
                let (p, m) = picture(b, m)?;
                last = m;
                Ink::Picture(p)
            }
            Kind::Image(b, m, r) => {
                let (mut p, m) = picture(b, m)?;
                let (a, b) = (m.map((r[0], r[1])), m.map((r[2], r[3])));
                p.area = [a.0, a.1, b.0, b.1];
                // Der Ausschnitt beginnt im Ursprung des Pinsels.
                last = Matrix::shift(r[0], r[1]).then(&m);
                Ink::Picture(p)
            }
        };
        let Some(back) = l.transform.then(world).invert() else {
            // Auf null zusammengedrückt: nichts zu sehen
            return Ok(Paint { ink: Ink::Solid([0.0; 4]), inverse: Matrix::IDENTITY, opacity: 0.0 });
        };
        Ok(Paint { ink, inverse: back.then(&last), opacity: l.opacity })
    }
}
/// Farbquelle hinter einem Pinsel des Programms
pub unsafe fn paint_of(p: usize, world: &Matrix) -> Result<Paint, HResult> {
    ours::<Brush>(p).ok_or(E_INVALIDARG)?.paint(world)
}

/// Tabelle eines Pinsels: ID2D1Resource, ID2D1Brush und die eigenen Methoden dahinter
macro_rules! brush {
    ($name:ident, [$($iid:expr),*], { $($f:expr => $a:literal),* $(,)? }) => {
        interface!($name, [IRESOURCE, IBRUSH, $($iid),*], {
            brush_factory => b"ww",
            brush_set_opacity => b"wf",
            brush_set_transform => b"ww",
            brush_opacity => b"w>f",
            brush_transform => b"ww",
            $($f => $a),*
        });
    };
}
brush!(SOLID, [ISOLID], { solid_set => b"ww", solid_get => b"ww" });
brush!(LINEAR, [ILINEAR], {
    set_pair::<0> => b"wq",
    set_pair::<2> => b"wq",
    get_pair::<0> => b"ww",
    get_pair::<2> => b"ww",
    get_stops => b"ww",
});
brush!(RADIAL, [IRADIAL], {
    set_pair::<0> => b"wq",
    set_pair::<2> => b"wq",
    set_number::<4> => b"wf",
    set_number::<5> => b"wf",
    get_pair::<0> => b"ww",
    get_pair::<2> => b"ww",
    get_number::<4> => b"w>f",
    get_number::<5> => b"w>f",
    get_stops => b"ww",
});
brush!(BITMAP_BRUSH, [IBITMAP_BRUSH, IBITMAP_BRUSH1], {
    set_mode::<0> => b"ww",
    set_mode::<1> => b"ww",
    set_mode::<2> => b"ww",
    set_image => b"ww",
    get_mode::<0> => b"w",
    get_mode::<1> => b"w",
    get_simple_mode => b"w",
    get_image => b"ww",
    set_mode::<2> => b"ww",
    get_mode::<2> => b"w",
});
brush!(IMAGE_BRUSH, [IIMAGE_BRUSH], {
    set_image => b"ww",
    set_mode::<0> => b"ww",
    set_mode::<1> => b"ww",
    set_mode::<2> => b"ww",
    set_source => b"ww",
    get_image => b"ww",
    get_mode::<0> => b"w",
    get_mode::<1> => b"w",
    get_mode::<2> => b"w",
    get_source => b"ww",
});
unsafe fn look<'a>(this: usize) -> std::sync::MutexGuard<'a, Look> {
    data::<Brush>(this).look.lock().unwrap()
}
unsafe extern "win64" fn brush_factory(this: usize, out: *mut u8) {
    get_factory(&data::<Brush>(this).factory, out);
}
unsafe extern "win64" fn brush_set_opacity(this: usize, v: f32) {
    look(this).opacity = v;
}
unsafe extern "win64" fn brush_set_transform(this: usize, m: *const [f32; 6]) {
    look(this).transform = Matrix::read(m);
}
unsafe extern "win64" fn brush_opacity(this: usize) -> f32 {
    look(this).opacity
}
unsafe extern "win64" fn brush_transform(this: usize, out: *mut [f32; 6]) {
    out.write_unaligned(look(this).transform.0);
}
unsafe extern "win64" fn solid_set(this: usize, c: *const [f32; 4]) {
    look(this).kind = Kind::Solid(c.read_unaligned());
}
unsafe extern "win64" fn solid_get(this: usize, out: *mut [f32; 4]) -> *mut [f32; 4] {
    if let Kind::Solid(c) = look(this).kind {
        out.write_unaligned(c);
    }
    out
}
/// Zahlen eines Farbverlaufs
fn numbers(k: &mut Kind) -> &mut [f32] {
    match k {
        Kind::Linear(v, _) => v,
        Kind::Radial(v, _) => v,
        _ => &mut [],
    }
}
unsafe extern "win64" fn set_pair<const I: usize>(this: usize, v: u64) {
    if let Some(n) = numbers(&mut look(this).kind).get_mut(I..I + 2) {
        let p = point(v);
        n.copy_from_slice(&[p.0, p.1]);
    }
}
unsafe extern "win64" fn get_pair<const I: usize>(this: usize, out: *mut Point) -> *mut Point {
    if let Some(n) = numbers(&mut look(this).kind).get(I..I + 2) {
        out.write_unaligned((n[0], n[1]));
    }
    out
}
unsafe extern "win64" fn set_number<const I: usize>(this: usize, v: f32) {
    if let Some(n) = numbers(&mut look(this).kind).get_mut(I) {
        *n = v;
    }
}
unsafe extern "win64" fn get_number<const I: usize>(this: usize) -> f32 {
    numbers(&mut look(this).kind).get(I).copied().unwrap_or(0.0)
}
unsafe extern "win64" fn get_stops(this: usize, out: *mut u8) {
    if let Kind::Linear(_, s) | Kind::Radial(_, s) = &look(this).kind {
        s.put(out);
    }
}
unsafe extern "win64" fn set_mode<const I: usize>(this: usize, v: u32) {
    if let Kind::Bitmap(_, m) | Kind::Image(_, m, _) = &mut look(this).kind {
        m[I] = v;
    }
}
unsafe extern "win64" fn get_mode<const I: usize>(this: usize) -> u32 {
    match &look(this).kind {
        Kind::Bitmap(_, m) | Kind::Image(_, m, _) => m[I],
        _ => 0,
    }
}
/// Die alte Fassung kennt nur „nächster Punkt“ und „linear“.
unsafe extern "win64" fn get_simple_mode(this: usize) -> u32 {
    get_mode::<2>(this).min(1)
}
unsafe extern "win64" fn set_image(this: usize, p: usize) {
    let new = Ref::new(p);
    let mut l = look(this);
    if let Kind::Bitmap(b, _) | Kind::Image(b, _, _) = &mut l.kind {
        let old = std::mem::replace(b, new);
        drop(l); // Release erst ohne die Sperre
        drop(old);
    }
}
unsafe extern "win64" fn get_image(this: usize, out: *mut u8) {
    if let Kind::Bitmap(b, _) | Kind::Image(b, _, _) = &look(this).kind {
        b.put(out);
    }
}
unsafe extern "win64" fn set_source(this: usize, r: *const [f32; 4]) {
    if let Kind::Image(_, _, v) = &mut look(this).kind {
        *v = r.read_unaligned();
    }
}
unsafe extern "win64" fn get_source(this: usize, out: *mut [f32; 4]) {
    if let Kind::Image(_, _, v) = &look(this).kind {
        out.write_unaligned(*v);
    }
}

// ---- Strichstile, Ebenen, gemerkte Zustände ------------------------------------------------------------

pub struct StrokeStyle {
    pub factory: Ref,
    pub style: Style,
}
impl Class for StrokeStyle {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&STYLE] }
    }
}
/// Strichstil des Programms; ohne Angabe die Vorgabe
pub unsafe fn style_of(p: usize) -> Style {
    ours::<StrokeStyle>(p).map(|s| s.style.clone()).unwrap_or_default()
}
interface!(STYLE, [IRESOURCE, ISTYLE, ISTYLE1], {
    style_factory => b"ww",
    style_cap::<0> => b"w",
    style_cap::<1> => b"w",
    style_cap::<2> => b"w",
    style_miter => b"w>f",
    style_join => b"w",
    style_offset => b"w>f",
    style_dash => b"w",
    style_dash_count => b"w",
    style_dashes => b"www",
    style_transform => b"w",
});
unsafe fn style<'a>(this: usize) -> &'a Style {
    &data::<StrokeStyle>(this).style
}
unsafe extern "win64" fn style_factory(this: usize, out: *mut u8) {
    get_factory(&data::<StrokeStyle>(this).factory, out);
}
unsafe extern "win64" fn style_cap<const I: usize>(this: usize) -> u32 {
    style(this).caps[I]
}
unsafe extern "win64" fn style_miter(this: usize) -> f32 {
    style(this).miter
}
unsafe extern "win64" fn style_join(this: usize) -> u32 {
    style(this).join
}
unsafe extern "win64" fn style_offset(this: usize) -> f32 {
    style(this).offset
}
unsafe extern "win64" fn style_dash(this: usize) -> u32 {
    style(this).dash
}
unsafe extern "win64" fn style_dash_count(this: usize) -> u32 {
    style(this).dashes.len() as u32
}
unsafe extern "win64" fn style_dashes(this: usize, out: *mut f32, n: u32) {
    for i in 0..n as usize {
        out.add(i).write_unaligned(style(this).dashes.get(i).copied().unwrap_or(0.0));
    }
}
unsafe extern "win64" fn style_transform(this: usize) -> u32 {
    style(this).transform
}

/// Platzhalter für eine Ebene; den Speicher legt PushLayer selbst an.
pub struct Layer {
    pub factory: Ref,
    pub size: [f32; 2],
}
impl Class for Layer {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&LAYER] }
    }
}
interface!(LAYER, [IRESOURCE, ILAYER], { layer_factory => b"ww", layer_size => b"ww" });
unsafe extern "win64" fn layer_factory(this: usize, out: *mut u8) {
    get_factory(&data::<Layer>(this).factory, out);
}
unsafe extern "win64" fn layer_size(this: usize, out: *mut [f32; 2]) -> *mut [f32; 2] {
    out.write_unaligned(data::<Layer>(this).size);
    out
}

/// D2D1_DRAWING_STATE_DESCRIPTION1: Kantenglättung, Glättung der Schrift, zwei Marken, Abbildung,
/// Verrechnung, Einheit. Die alte Fassung endet nach der Abbildung.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Description {
    pub smooth: u32,
    pub smooth_text: u32,
    pub tags: [u64; 2],
    pub transform: [f32; 6],
    pub blend: u32,
    pub unit: u32,
}
pub const DESCRIPTION_OLD: usize = 48;
impl Default for Description {
    fn default() -> Description {
        Description { smooth: 0, smooth_text: 0, tags: [0; 2], transform: Matrix::IDENTITY.0, blend: 0, unit: 0 }
    }
}
impl Description {
    pub unsafe fn read(&mut self, p: *const u8, size: usize) {
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(p, self as *mut Description as *mut u8, size);
        }
    }
}
pub struct StateBlock {
    pub factory: Ref,
    /// Beschreibung und Einstellungen der Schrift (IDWriteRenderingParams)
    pub state: Mutex<(Description, Ref)>,
}
impl Class for StateBlock {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&STATE] }
    }
}
interface!(STATE, [IRESOURCE, ISTATE, ISTATE1], {
    state_factory => b"ww",
    state_get::<DESCRIPTION_OLD> => b"ww",
    state_set::<DESCRIPTION_OLD> => b"ww",
    state_set_params => b"ww",
    state_params => b"ww",
    state_get::<{ size_of::<Description>() }> => b"ww",
    state_set::<{ size_of::<Description>() }> => b"ww",
});
unsafe fn state<'a>(this: usize) -> std::sync::MutexGuard<'a, (Description, Ref)> {
    data::<StateBlock>(this).state.lock().unwrap()
}
unsafe extern "win64" fn state_factory(this: usize, out: *mut u8) {
    get_factory(&data::<StateBlock>(this).factory, out);
}
unsafe extern "win64" fn state_get<const N: usize>(this: usize, out: *mut u8) {
    let d = state(this).0;
    std::ptr::copy_nonoverlapping(&d as *const Description as *const u8, out, N);
}
unsafe extern "win64" fn state_set<const N: usize>(this: usize, p: *const u8) {
    state(this).0.read(p, N);
}
unsafe extern "win64" fn state_set_params(this: usize, p: usize) {
    let old = std::mem::replace(&mut state(this).1, Ref::new(p));
    drop(old);
}
unsafe extern "win64" fn state_params(this: usize, out: *mut u8) {
    state(this).1.put(out);
}
