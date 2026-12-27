//! d2d1.dll: Direct2D, vom Prozessor gemalt.
//!
//! Grundlage ist das Software-Gerät (siehe [`super`]); Fabrik und Gerät stehen hier, alles Weitere in
//! den Untermodulen. Quellen: Microsoft-Dokumentation „Direct2D“ (ID2D1Factory1, ID2D1Device,
//! ID2D1Multithread, D2D1CreateFactory, D2D1CreateDevice, D2D1CreateDeviceContext); Reihenfolge der
//! Methoden und Schnittstellenkennungen aus den Windows-Metadaten von Microsoft.

mod author;
mod effects;
mod filter;
mod geometry;
mod mesh;
pub mod paint;
pub mod path;
mod resources;
mod svg;
mod target;
mod text;

use super::com::*;
use super::dxgi;
use super::surface::{self, Surface};
use crate::win::{desktop, wic};
use crate::wow;
use geometry::{Geometry, Shape};
use path::{Matrix, Point, Style};
use resources::*;
use std::cell::Cell;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use target::{Kind, Target};

const IFACTORY: Iid = guid(0x0615_2247, 0x6f50, 0x465a, 0x9245_118b_fd3b_6007);
const IFACTORY1: Iid = guid(0xbb12_d362, 0xdaee, 0x4b9a, 0xaa1d_14ba_401c_fa1f);
const IMULTITHREAD: Iid = guid(0x31e6_e7bc, 0xe0ff, 0x4d46, 0x8c64_a0a8_c41c_15d3);
const IDEVICE: Iid = guid(0x47dd_575d, 0xac05, 0x4cdd, 0x8049_9b02_cd16_f44c);

const WRONG_STATE: HResult = 0x8899_0001_u32 as i32;
const BITMAP_CANNOT_DRAW: HResult = 0x8899_0021_u32 as i32;
/// WINCODEC_ERR_UNSUPPORTEDPIXELFORMAT, so meldet es auch Direct2D
const UNSUPPORTED_FORMAT: HResult = 0x8898_2F80_u32 as i32;

/// D2D1_POINT_2F, D2D1_SIZE_F als Wert: zwei Zahlen in einem Register
fn point(v: u64) -> Point {
    (f32::from_bits(v as u32), f32::from_bits((v >> 32) as u32))
}
/// ID2D1Resource::GetFactory
unsafe fn get_factory(f: &Ref, out: *mut u8) {
    f.put(out);
}

// ---- Fabrik --------------------------------------------------------------------------------------------

/// D2D1_FACTORY_TYPE: SINGLE_THREADED 0, MULTI_THREADED 1
struct Factory {
    multithreaded: bool,
    /// Sperre von ID2D1Multithread: Fadennummer und Tiefe
    lock: Mutex<(u64, u32)>,
    freed: Condvar,
    /// Eigene Effekte von Programmen; die Anmeldung gilt nur für diese Fabrik.
    effects: Mutex<Vec<Arc<author::Registration>>>,
}
impl Class for Factory {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&FACTORY, &MULTITHREAD] }
    }
}
interface!(FACTORY, [IFACTORY, IFACTORY1], {
    reload_metrics => b"w",
    desktop_dpi => b"www",
    create_rectangle => b"www",
    create_rounded => b"www",
    create_ellipse => b"www",
    create_group => b"wwwww",
    create_transformed => b"wwww",
    create_path => b"ww",
    create_style::<false> => b"wwwww",
    create_state::<false> => b"wwww",
    create_wic_target => b"wwww",
    create_window_target => b"wwww",
    create_dxgi_target => b"wwww",
    create_dc_target => b"www",
    create_device => b"www",
    create_style::<true> => b"wwwww",
    create_path => b"ww",
    create_state::<true> => b"wwww",
    create_metafile => b"www",
    register_effect_stream => b"wwwwww",
    register_effect => b"wwwwww",
    unregister_effect => b"ww",
    registered_effects => b"wwwww",
    effect_properties => b"www",
});
interface!(MULTITHREAD, [IMULTITHREAD], { is_protected => b"w", enter => b"w", leave => b"w" });

unsafe extern "win64" fn is_protected(this: usize) -> i32 {
    data::<Factory>(this).multithreaded as i32
}
/// Laufende Nummer des Fadens
fn thread() -> u64 {
    static NEXT: Mutex<u64> = Mutex::new(1);
    thread_local!(static ID: Cell<u64> = const { Cell::new(0) });
    ID.with(|c| {
        if c.get() == 0 {
            let mut n = NEXT.lock().unwrap();
            c.set(*n);
            *n += 1;
        }
        c.get()
    })
}
/// Bei einer Fabrik für nur einen Faden ohne Wirkung
unsafe extern "win64" fn enter(this: usize) {
    let f = data::<Factory>(this);
    if !f.multithreaded {
        return;
    }
    let me = thread();
    let mut l = f.lock.lock().unwrap();
    while l.1 != 0 && l.0 != me {
        l = f.freed.wait(l).unwrap();
    }
    *l = (me, l.1 + 1);
}
unsafe extern "win64" fn leave(this: usize) {
    let f = data::<Factory>(this);
    let mut l = f.lock.lock().unwrap();
    if l.1 > 0 && l.0 == thread() {
        l.1 -= 1;
        if l.1 == 0 {
            f.freed.notify_one();
        }
    }
}

/// D2D1CreateFactory
#[allow(non_snake_case)]
unsafe extern "win64" fn D2D1CreateFactory(kind: u32, iid: *const Iid, _options: *const u32, out: *mut u8) -> HResult {
    if out.is_null() || iid.is_null() || kind > 1 {
        return E_INVALIDARG;
    }
    give_as(iid, out, Factory { multithreaded: kind == 1, lock: Mutex::new((0, 0)), freed: Condvar::new(), effects: Mutex::default() })
}
extern "win64" fn reload_metrics(_this: usize) -> HResult {
    S_OK
}
fn system_dpi() -> f32 {
    desktop::GetDpiForSystem() as f32
}
unsafe extern "win64" fn desktop_dpi(_this: usize, x: *mut f32, y: *mut f32) {
    x.write_unaligned(system_dpi());
    y.write_unaligned(system_dpi());
}
unsafe fn give_shape(this: usize, out: *mut u8, shape: Shape) -> HResult {
    match Geometry::new(Ref::new(this), shape) {
        Some(g) => give(out, g),
        None => fail(out, E_INVALIDARG),
    }
}
unsafe extern "win64" fn create_rectangle(this: usize, r: *const [f32; 4], out: *mut u8) -> HResult {
    if r.is_null() {
        return fail(out, E_INVALIDARG);
    }
    give_shape(this, out, Shape::Rectangle(r.read_unaligned()))
}
unsafe extern "win64" fn create_rounded(this: usize, r: *const [f32; 6], out: *mut u8) -> HResult {
    if r.is_null() {
        return fail(out, E_INVALIDARG);
    }
    give_shape(this, out, Shape::Rounded(r.read_unaligned()))
}
unsafe extern "win64" fn create_ellipse(this: usize, e: *const [f32; 4], out: *mut u8) -> HResult {
    if e.is_null() {
        return fail(out, E_INVALIDARG);
    }
    give_shape(this, out, Shape::Ellipse(e.read_unaligned()))
}
unsafe extern "win64" fn create_group(this: usize, mode: u32, list: *const u8, n: u32, out: *mut u8) -> HResult {
    if list.is_null() && n > 0 {
        return fail(out, E_INVALIDARG);
    }
    let sources = (0..n as usize).map(|i| Ref::new(wow::get_ptr(list.add(i * wow::ptr_size())))).collect();
    give_shape(this, out, Shape::Group(sources, mode == 1))
}
unsafe extern "win64" fn create_transformed(this: usize, g: usize, m: *const [f32; 6], out: *mut u8) -> HResult {
    give_shape(this, out, Shape::Transformed(Ref::new(g), Matrix::read(m)))
}
unsafe extern "win64" fn create_path(this: usize, out: *mut u8) -> HResult {
    give_shape(this, out, Shape::Path(Arc::new(OnceLock::new()), Mutex::new(false)))
}
/// D2D1_STROKE_STYLE_PROPERTIES(1); eigene Muster nur mit D2D1_DASH_STYLE_CUSTOM (5)
unsafe extern "win64" fn create_style<const MORE: bool>(this: usize, p: *const u32, dashes: *const f32, n: u32, out: *mut u8) -> HResult {
    if p.is_null() {
        return fail(out, E_INVALIDARG);
    }
    let at = |i: usize| p.add(i).read_unaligned();
    let custom = at(5) == 5;
    if custom != (n > 0) || (custom && dashes.is_null()) || at(5) > 5 {
        return fail(out, E_INVALIDARG);
    }
    let style = Style {
        caps: [at(0), at(1), at(2)],
        join: at(3),
        miter: f32::from_bits(at(4)),
        dash: at(5),
        offset: f32::from_bits(at(6)),
        transform: if MORE { at(7) } else { 0 },
        dashes: (0..n as usize).map(|i| dashes.add(i).read_unaligned()).collect(),
    };
    give(out, StrokeStyle { factory: Ref::new(this), style })
}
unsafe extern "win64" fn create_state<const MORE: bool>(this: usize, p: *const u8, params: usize, out: *mut u8) -> HResult {
    let mut d = Description::default();
    d.read(p, if MORE { size_of::<Description>() } else { DESCRIPTION_OLD });
    give(out, StateBlock { factory: Ref::new(this), state: Mutex::new((d, Ref::new(params))) })
}
unsafe extern "win64" fn create_metafile(_this: usize, _stream: usize, out: *mut u8) -> HResult {
    gap("Metadateien (CreateGdiMetafile)");
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn register_effect(
    this: usize,
    id: *const Iid,
    xml: *const u16,
    bindings: *const u8,
    n: u32,
    create: usize,
) -> HResult {
    match author::register(id, xml, bindings, n, create) {
        Ok(r) => {
            // Zweimal dieselbe Kennung: Es gilt die neue Anmeldung.
            let mut all = data::<Factory>(this).effects.lock().unwrap();
            all.retain(|e| e.id != r.id);
            all.push(Arc::new(r));
            S_OK
        }
        Err(e) => e,
    }
}
unsafe extern "win64" fn register_effect_stream(_t: usize, _id: usize, _xml: usize, _b: usize, _n: u32, _create: usize) -> HResult {
    gap("Anmeldung eines Effekts aus einem IStream");
    E_NOTIMPL
}
unsafe extern "win64" fn unregister_effect(this: usize, id: *const Iid) -> HResult {
    if id.is_null() {
        return E_INVALIDARG;
    }
    let id = id.read_unaligned();
    let mut all = data::<Factory>(this).effects.lock().unwrap();
    let was = all.len();
    all.retain(|e| e.id != id);
    if all.len() < was {
        S_OK
    } else {
        effects::NOT_REGISTERED
    }
}
unsafe extern "win64" fn registered_effects(this: usize, ids: *mut Iid, n: u32, returned: *mut u32, all: *mut u32) -> HResult {
    let custom = data::<Factory>(this).effects.lock().unwrap().clone();
    effects::list(&custom, ids, n, returned, all)
}
unsafe extern "win64" fn effect_properties(_this: usize, _id: usize, out: *mut u8) -> HResult {
    gap("Eigenschaften eines Effekts ohne den Effekt (GetEffectProperties)");
    fail(out, E_NOTIMPL)
}

// ---- Zeichenziele --------------------------------------------------------------------------------------

/// D2D1_RENDER_TARGET_PROPERTIES: Art, Format, Deckkraft, Auflösung, Verwendung, Mindeststufe
unsafe fn target_props(p: *const [u32; 7], format: u32, dpi: f32) -> Result<Props, HResult> {
    let v = if p.is_null() { [0; 7] } else { p.read_unaligned() };
    if v[0] == 2 {
        return Err(0x8899_000B_u32 as i32); // D2DERR_NO_HARDWARE_DEVICE
    }
    let given = [v[3], v[4]].map(f32::from_bits);
    let out = Props {
        format: if v[1] == 0 { format } else { v[1] },
        alpha: if v[2] == 0 { PREMULTIPLIED } else { v[2] },
        dpi: if given == [0.0; 2] { [dpi; 2] } else { given },
        options: 0,
    };
    if surface::pixel_bytes(out.format).is_none() || out.alpha == 2 {
        return Err(UNSUPPORTED_FORMAT);
    }
    Ok(out)
}
unsafe fn give_target(this: usize, out: *mut u8, kind: Kind, s: Option<Arc<Surface>>, p: Result<Props, HResult>) -> HResult {
    match p {
        Ok(p) => give(out, Target::new(Ref::new(this), own_device(this), kind, s, p)),
        Err(e) => fail(out, e),
    }
}
unsafe extern "win64" fn create_wic_target(this: usize, bitmap: usize, p: *const [u32; 7], out: *mut u8) -> HResult {
    if bitmap == 0 {
        return fail(out, E_INVALIDARG);
    }
    // Eine Bitmap des Programms selbst wird nur über ihre Methoden gelesen und beschrieben.
    let (s, kind) = match wic::surface_of(bitmap) {
        Some(s) => (s, Kind::Shared(Ref::new(bitmap))),
        None => {
            let (w, h, format) = match wic::describe(bitmap) {
                Ok(v) => v,
                Err(e) => return fail(out, e),
            };
            let Some(s) = Surface::new(w, h, format) else { return fail(out, E_INVALIDARG) };
            (Arc::new(s), Kind::Foreign(Ref::new(bitmap)))
        }
    };
    let mut q = target_props(p, s.format, 96.0);
    if let Ok(q) = &mut q {
        if q.format != s.format {
            return fail(out, UNSUPPORTED_FORMAT);
        }
        if s.format == surface::B8G8R8X8_UNORM {
            q.alpha = IGNORE;
        }
    }
    give_target(this, out, kind, Some(s), q)
}
unsafe extern "win64" fn create_dxgi_target(this: usize, p: usize, props: *const [u32; 7], out: *mut u8) -> HResult {
    let Some(s) = dxgi::surface_of(p) else { return fail(out, E_INVALIDARG) };
    let mut q = target_props(props, s.format, 96.0);
    if let Ok(q) = &mut q {
        q.format = s.format;
    }
    give_target(this, out, Kind::Shared(Ref::new(p)), Some(s), q)
}
/// D2D1_HWND_RENDER_TARGET_PROPERTIES { hwnd, pixelSize, presentOptions }
unsafe extern "win64" fn create_window_target(this: usize, p: *const [u32; 7], w: *const u8, out: *mut u8) -> HResult {
    if w.is_null() {
        return fail(out, E_INVALIDARG);
    }
    let hwnd = wow::get_ptr(w);
    let size = (w.add(wow::ptr_size()) as *const [u32; 2]).read_unaligned();
    let q = match target_props(p, surface::B8G8R8A8_UNORM, system_dpi()) {
        Ok(q) => Props { alpha: if p.is_null() || (*p)[2] == 0 { IGNORE } else { q.alpha }, ..q },
        Err(e) => return fail(out, e),
    };
    let Some(s) = Surface::new(size[0].max(1), size[1].max(1), q.format) else { return fail(out, E_INVALIDARG) };
    give_target(this, out, Kind::Window(hwnd), Some(Arc::new(s)), Ok(q))
}
unsafe extern "win64" fn create_dc_target(this: usize, p: *const [u32; 7], out: *mut u8) -> HResult {
    give_target(this, out, Kind::Dc, None, target_props(p, surface::B8G8R8A8_UNORM, 96.0))
}

// ---- Gerät ---------------------------------------------------------------------------------------------

/// Vorgabe für GetMaximumTextureMemory
const MEMORY: u64 = 256 << 20;
struct Device {
    factory: Ref,
    /// Hält das Gerät am Leben, dem die Ziele gehören
    _dxgi: Ref,
    memory: Mutex<u64>,
}
impl Class for Device {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&DEVICE] }
    }
}
interface!(DEVICE, [IRESOURCE, IDEVICE], {
    device_factory => b"ww",
    device_context => b"www",
    device_print => b"wwwww",
    device_set_memory => b"wq",
    device_memory => b"w>q",
    device_clear => b"ww",
});
unsafe extern "win64" fn create_device(this: usize, dxgi: usize, out: *mut u8) -> HResult {
    let device = Ref::new(dxgi);
    // Es muss ein DXGI-Gerät sein, gleich unter welcher Schnittstelle es kommt.
    let Some(dxgi) = device.query(&dxgi::IDEVICE) else { return fail(out, E_INVALIDARG) };
    give(out, Device { factory: Ref::new(this), _dxgi: dxgi, memory: Mutex::new(MEMORY) })
}
/// Gerät für ein Ziel, das die Fabrik ohne eines anlegt: auch dort liefert GetDevice immer eins
unsafe fn own_device(factory: usize) -> Ref {
    Ref::adopt(new(Device { factory: Ref::new(factory), _dxgi: Ref::NONE, memory: Mutex::new(MEMORY) }))
}
unsafe extern "win64" fn device_factory(this: usize, out: *mut u8) {
    get_factory(&data::<Device>(this).factory, out);
}
unsafe extern "win64" fn device_context(this: usize, _options: u32, out: *mut u8) -> HResult {
    let p = Props { format: 0, alpha: 0, dpi: [96.0; 2], options: 0 };
    give(out, Target::new(data::<Device>(this).factory.clone(), Ref::new(this), Kind::Context, None, p))
}
unsafe extern "win64" fn device_print(_this: usize, _wic: usize, _document: usize, _p: usize, out: *mut u8) -> HResult {
    gap("Drucken über Direct2D (CreatePrintControl)");
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn device_set_memory(this: usize, n: u64) {
    *data::<Device>(this).memory.lock().unwrap() = n;
}
unsafe extern "win64" fn device_memory(this: usize) -> u64 {
    *data::<Device>(this).memory.lock().unwrap()
}
/// Zwischengespeichertes gibt es nicht.
unsafe extern "win64" fn device_clear(_this: usize, _age: u32) {}

/// Fabrik passend zu D2D1_CREATION_PROPERTIES { threadingMode, … }
unsafe fn own_factory(p: *const [u32; 3]) -> Ref {
    let multithreaded = !p.is_null() && p.read_unaligned()[0] == 1;
    Ref::adopt(new(Factory { multithreaded, lock: Mutex::new((0, 0)), freed: Condvar::new(), effects: Mutex::default() }))
}
#[allow(non_snake_case)]
unsafe extern "win64" fn D2D1CreateDevice(dxgi: usize, p: *const [u32; 3], out: *mut u8) -> HResult {
    create_device(own_factory(p).ptr(), dxgi, out)
}
/// Gerätekontext, der gleich auf eine DXGI-Fläche malt
#[allow(non_snake_case)]
unsafe extern "win64" fn D2D1CreateDeviceContext(p: usize, q: *const [u32; 3], out: *mut u8) -> HResult {
    let Some(s) = dxgi::surface_of(p) else { return fail(out, E_INVALIDARG) };
    let f = own_factory(q);
    let props = Props { format: s.format, alpha: PREMULTIPLIED, dpi: [96.0; 2], options: 0 };
    let device = own_device(f.ptr());
    give(out, Target::new(f, device, Kind::Shared(Ref::new(p)), Some(s), props))
}

// ---- Hilfsfunktionen -----------------------------------------------------------------------------------

/// Drehung im Uhrzeigersinn (y nach unten) um einen Punkt, Winkel in Grad
#[allow(non_snake_case)]
unsafe extern "win64" fn D2D1MakeRotateMatrix(angle: f32, center: u64, out: *mut [f32; 6]) {
    let ((s, c), p) = ((angle as f64).to_radians().sin_cos(), point(center));
    let (s, c) = (s as f32, c as f32);
    let m = Matrix::shift(-p.0, -p.1).then(&Matrix([c, s, -s, c, 0.0, 0.0])).then(&Matrix::shift(p.0, p.1));
    out.write_unaligned(m.0);
}
#[allow(non_snake_case)]
unsafe extern "win64" fn D2D1MakeSkewMatrix(x: f32, y: f32, center: u64, out: *mut [f32; 6]) {
    let p = point(center);
    let skew = Matrix([1.0, y.to_radians().tan(), x.to_radians().tan(), 1.0, 0.0, 0.0]);
    out.write_unaligned(Matrix::shift(-p.0, -p.1).then(&skew).then(&Matrix::shift(p.0, p.1)).0);
}
#[allow(non_snake_case)]
unsafe extern "win64" fn D2D1IsMatrixInvertible(m: *const [f32; 6]) -> i32 {
    Matrix::read(m).invert().is_some() as i32
}
#[allow(non_snake_case)]
unsafe extern "win64" fn D2D1InvertMatrix(m: *mut [f32; 6]) -> i32 {
    match Matrix::read(m).invert() {
        Some(i) => {
            m.write_unaligned(i.0);
            1
        }
        None => 0,
    }
}
#[allow(non_snake_case)]
unsafe extern "win64" fn D2D1ComputeMaximumScaleFactor(m: *const [f32; 6]) -> f32 {
    Matrix::read(m).stretch()
}
#[allow(non_snake_case)]
unsafe extern "win64" fn D2D1SinCos(angle: f32, s: *mut f32, c: *mut f32) {
    s.write_unaligned(angle.sin());
    c.write_unaligned(angle.cos());
}
#[allow(non_snake_case)]
extern "win64" fn D2D1Tan(angle: f32) -> f32 {
    angle.tan()
}
#[allow(non_snake_case)]
extern "win64" fn D2D1Vec3Length(x: f32, y: f32, z: f32) -> f32 {
    (x * x + y * y + z * z).sqrt()
}

pub fn exports() -> crate::win::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        D2D1CreateFactory,
        D2D1CreateDevice,
        D2D1CreateDeviceContext,
        D2D1MakeRotateMatrix,
        D2D1MakeSkewMatrix,
        D2D1IsMatrixInvertible,
        D2D1InvertMatrix,
        D2D1ComputeMaximumScaleFactor,
        D2D1SinCos,
        D2D1Tan,
        D2D1Vec3Length,
    ]
}
