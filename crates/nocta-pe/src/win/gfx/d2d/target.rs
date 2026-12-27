//! Zeichenziele von Direct2D: Gerätekontext, Bild, Fenster, GDI-Gerätekontext, WIC-Bild, DXGI-Fläche.
//!
//! Alle Ziele sind dasselbe Objekt; sie unterscheiden sich nur darin, woher ihr Bild kommt und wohin es
//! nach EndDraw geht. Quellen: Microsoft-Dokumentation „ID2D1RenderTarget“, „ID2D1DeviceContext“,
//! „ID2D1HwndRenderTarget“, „ID2D1DCRenderTarget“, „ID2D1GdiInteropRenderTarget“, „Layers Overview“,
//! „How to Clip with an Axis-Aligned Clip Rectangle“.
//! Grenzen (KI-PE-077): keine aufgezeichneten Befehlslisten; Schrift ist in Graustufen geglättet.

use super::super::com::*;
use super::super::surface::{self, Surface};
use super::super::{dxgi, surface::pixel_bytes};
use super::effects::{self, Effect, Scene, Source};
use super::mesh::Mesh;
use super::paint::*;
use super::path::{self, Matrix, Path, Point};
use super::resources::*;
use super::{filter, geometry, get_factory, point, svg, text, UNSUPPORTED_FORMAT, WRONG_STATE};
use crate::win::{dwrite, gdi32, user32, wic};
use std::sync::{Arc, Mutex, MutexGuard};

const ITARGET: Iid = guid(0x2cd9_0694, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);
const IBITMAP_TARGET: Iid = guid(0x2cd9_0695, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);
const IHWND_TARGET: Iid = guid(0x2cd9_0698, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);
const IDC_TARGET: Iid = guid(0x1c51_bc64, 0xde61, 0x46fd, 0x9899_63a5_d8f0_3950);
const IGDI_INTEROP: Iid = guid(0xe0db_51c3, 0x6f77, 0x4bae, 0xb3d5_e475_09b3_5838);
const ICONTEXT1: Iid = guid(0xd37f_57e4, 0x6908, 0x459f, 0xa199_e72f_24f7_9987);
const ICONTEXT2: Iid = guid(0x394e_a6a3, 0x0c34, 0x4321, 0x950b_6ca2_0f0b_e6c7);
const ICONTEXT3: Iid = guid(0x235a_7496, 0x8351, 0x414c, 0xbcd4_6672_ab2d_8e00);
const ICONTEXT4: Iid = guid(0x8c42_7831, 0x3d90, 0x4476, 0xb647_c4fa_e349_e4db);
const ICONTEXT5: Iid = guid(0x7836_d248, 0x68cc, 0x4df6, 0xb9e8_de99_1bf6_2eb7);
const ICONTEXT: Iid = guid(0xe8f7_fe7a, 0x191c, 0x466d, 0xad95_9756_78bd_a998);

pub const POP_WITHOUT_PUSH: HResult = 0x8899_0014_u32 as i32;
const UNBALANCED: HResult = 0x8899_0016_u32 as i32;

/// Wohin das Bild nach EndDraw geht
pub enum Kind {
    /// ID2D1DeviceContext mit wechselndem Ziel
    Context,
    /// Eigenes Bild (CreateCompatibleRenderTarget)
    Bitmap,
    /// Fremdes Bild: WIC oder DXGI; der Verweis hält es am Leben
    Shared(#[allow(dead_code)] Ref),
    /// IWICBitmap, die das Programm selbst umsetzt: BeginDraw liest sie, EndDraw schreibt sie zurück
    Foreign(Ref),
    Window(usize),
    Dc,
}
/// Ebene oder Beschneidung, in der Reihenfolge der Push-Aufrufe
enum Level {
    Clip { limit: Rect, trims: usize },
    Layer { limit: Rect, trims: Vec<[f32; 4]>, below: Canvas, mask: Mask, opacity: f32, fade: Option<Paint>, opaque: bool },
}
struct State {
    canvas: Option<Canvas>,
    /// Aktuelles Ziel als Bild (Gerätekontext) und das eigene Bild
    bitmap: Ref,
    format: u32,
    alpha: u32,
    dpi: [f32; 2],
    d: Description,
    params: Ref,
    controls: [u32; 3],
    /// Beschneidung in ganzen Bildpunkten und dazu Rechtecke mit angeschnittenen Kanten
    limit: Rect,
    trims: Vec<[f32; 4]>,
    levels: Vec<Level>,
    /// Erster Fehler seit BeginDraw samt den Marken dieses Aufrufs
    error: Option<(HResult, [u64; 2])>,
    /// Gerätekontext und Rechteck darin (ID2D1DCRenderTarget)
    dc: Option<(usize, [i32; 4])>,
}
pub struct Target {
    factory: Ref,
    device: Ref,
    kind: Kind,
    state: Mutex<State>,
}
impl Class for Target {
    /// Seit Windows 8 ist jedes Ziel auch ein ID2D1DeviceContext.
    fn interfaces(&self) -> &'static [&'static Interface] {
        match self.kind {
            Kind::Context | Kind::Shared(_) | Kind::Foreign(_) => const { &[&CONTEXT, &GDI_INTEROP] },
            Kind::Bitmap => const { &[&BITMAP_TARGET, &CONTEXT, &GDI_INTEROP] },
            Kind::Window(_) => const { &[&WINDOW_TARGET, &CONTEXT, &GDI_INTEROP] },
            Kind::Dc => const { &[&DC_TARGET, &CONTEXT, &GDI_INTEROP] },
        }
    }
}
impl Target {
    /// `props`: Format, Deckkraft und Auflösung; ohne `surface` gibt es (noch) kein Bild.
    pub unsafe fn new(factory: Ref, device: Ref, kind: Kind, surface: Option<Arc<Surface>>, p: Props) -> Target {
        let bitmap = match (&surface, &kind) {
            (Some(s), Kind::Bitmap | Kind::Shared(_) | Kind::Foreign(_)) => {
                Ref::adopt(new(Bitmap::over(factory.clone(), s.clone(), Props { options: OPTION_TARGET, ..p }, Ref::NONE)))
            }
            _ => Ref::NONE,
        };
        let mut s = State {
            canvas: None,
            bitmap,
            format: p.format,
            alpha: p.alpha,
            dpi: p.dpi,
            d: Description::default(),
            params: Ref::NONE,
            controls: [0, 1024, 1024],
            limit: [0; 4],
            trims: Vec::new(),
            levels: Vec::new(),
            error: None,
            dc: None,
        };
        s.attach(surface);
        Target { factory, device, kind, state: Mutex::new(s) }
    }
}
impl State {
    fn attach(&mut self, surface: Option<Arc<Surface>>) {
        self.levels.clear();
        self.trims.clear();
        self.canvas = surface.map(|surface| Canvas { surface, origin: (0, 0) });
        self.limit = self.canvas.as_ref().map_or([0; 4], |c| c.rect());
    }
    fn fail(&mut self, e: HResult) {
        self.error.get_or_insert((e, self.d.tags));
    }
    /// D2D1_UNIT_MODE_PIXELS (1) lässt die Auflösung außer Acht.
    fn dip(&self) -> Matrix {
        if self.d.unit == 1 {
            Matrix::IDENTITY
        } else {
            Matrix::scale(self.dpi[0] / 96.0, self.dpi[1] / 96.0)
        }
    }
    fn world(&self) -> Matrix {
        Matrix(self.d.transform).then(&self.dip())
    }
    /// D2D1_ANTIALIAS_MODE: PER_PRIMITIVE 0, ALIASED 1
    fn smooth(&self) -> bool {
        self.d.smooth == 0
    }
    fn mask(&self, p: &Path, smooth: bool) -> Mask {
        self.trimmed(Mask::fill(p, self.limit, smooth))
    }
    fn trimmed(&self, mut m: Mask) -> Mask {
        for t in &self.trims {
            m.trim(*t);
        }
        m
    }
    fn paint(&mut self, mask: &Mask, paint: Result<Paint, HResult>, fade: Option<&Paint>) {
        match (paint, Blend::primitive(self.d.blend), &self.canvas) {
            (Ok(p), Some(b), Some(c)) => c.draw_faded(mask, &p, b, fade),
            (Err(e), _, _) => self.fail(e),
            (_, None, _) => self.fail(E_INVALIDARG),
            (_, _, None) => self.fail(WRONG_STATE),
        }
    }
    /// Umriss in Einheiten des Programms füllen
    unsafe fn fill(&mut self, p: &Path, brush: usize) {
        let world = self.world();
        let m = self.mask(&p.map(&world), self.smooth());
        self.paint(&m, paint_of(brush, &world), None);
    }
    unsafe fn stroke(&mut self, p: &Path, brush: usize, width: f32, style: usize) {
        let world = self.world();
        let m = self.mask(&path::stroke(p, width, &style_of(style), &world), self.smooth());
        self.paint(&m, paint_of(brush, &world), None);
    }
    /// Umschließendes Rechteck in Bildpunkten
    fn place(&self, r: [f32; 4], m: &Matrix) -> [f32; 4] {
        // Unendliche Grenzen (D2D1::InfiniteRect) bleiben rechenbar.
        Path::rect(r.map(|v| v.clamp(-1e7, 1e7))).map(m).bounds(1.0)
    }
    fn push_clip(&mut self, r: [f32; 4], smooth: bool) {
        let mut r = self.place(r, &self.world());
        self.levels.push(Level::Clip { limit: self.limit, trims: self.trims.len() });
        if !smooth {
            r = r.map(|v| (v - 0.5).ceil());
        }
        self.limit = cut(self.limit, outer(r));
        if r.iter().any(|v| v.fract() != 0.0) {
            self.trims.push(r);
        }
    }
    unsafe fn push_layer(&mut self, l: &LayerParameters) {
        let (world, was) = (self.world(), self.limit);
        let limit = cut(was, outer(self.place(l.bounds, &world)));
        let shape = match l.mask {
            0 => None,
            g => match geometry::path_of(g) {
                Some(p) => Some(p.map(&l.transform.then(&world))),
                None => return self.refuse_layer(E_INVALIDARG),
            },
        };
        let fade = match l.fade {
            0 => None,
            b => match paint_of(b, &world) {
                Ok(p) => Some(p),
                Err(e) => return self.refuse_layer(e),
            },
        };
        let whole = l.bounds.iter().all(|v| v.abs() > 1e6);
        let mut mask = Mask::full(limit);
        if let Some(p) = &shape {
            mask = Mask::fill(p, limit, l.smooth);
        }
        if !whole {
            mask.trim(self.place(l.bounds, &world));
        }
        let mask = self.trimmed(mask);
        let Some(below) = self.canvas.clone() else { return self.refuse_layer(WRONG_STATE) };
        let limit = mask.rect;
        let (w, h) = ((limit[2] - limit[0]).max(1) as u32, (limit[3] - limit[1]).max(1) as u32);
        let format = match below.surface.format {
            f if pixel_bytes(f) == Some(1) => f,
            f if surface::is_bgr(f) => surface::B8G8R8A8_UNORM,
            _ => surface::R8G8B8A8_UNORM,
        };
        let Some(s) = Surface::new(w, h, format) else { return self.refuse_layer(E_FAIL) };
        let canvas = Canvas { surface: Arc::new(s), origin: (limit[0], limit[1]) };
        if l.options & 1 != 0 {
            // D2D1_LAYER_OPTIONS1_INITIALIZE_FROM_BACKGROUND
            canvas.draw(&Mask::full(limit), &picture_of(&below, false, 1.0), Blend::Copy);
        }
        // Die Kanten stecken schon in der Maske, innerhalb der Ebene zählen sie nicht noch einmal.
        let trims = std::mem::take(&mut self.trims);
        self.levels.push(Level::Layer { limit: was, trims, below, mask, opacity: l.opacity, fade, opaque: l.options & 2 != 0 });
        self.canvas = Some(canvas);
        self.limit = limit;
    }
    /// Damit PopLayer trotzdem zu seinem PushLayer passt, zeichnet die Ebene ins Leere.
    fn refuse_layer(&mut self, e: HResult) {
        self.fail(e);
        self.levels.push(Level::Clip { limit: self.limit, trims: self.trims.len() });
        self.limit = [0; 4];
    }
    fn pop(&mut self) {
        match self.levels.pop() {
            Some(Level::Clip { limit, trims }) => {
                self.limit = limit;
                self.trims.truncate(trims);
            }
            Some(Level::Layer { limit, below, mask, opacity, fade, opaque, trims }) => {
                self.trims = trims;
                let top = self.canvas.replace(below);
                self.limit = limit;
                if let (Some(top), Some(c)) = (top, &self.canvas) {
                    c.draw_faded(&mask, &picture_of(&top, opaque, opacity), Blend::Over, fade.as_ref());
                }
            }
            None => self.fail(POP_WITHOUT_PUSH),
        }
    }
    unsafe fn bitmap(&mut self, b: &Bitmap, dest: Option<[f32; 4]>, opacity: f32, quality: u32, source: Option<[f32; 4]>) {
        let picture = match b.picture(quality) {
            Ok(p) => p,
            Err(e) => return self.fail(e),
        };
        let size = [b.surface.w as f32 * 96.0 / b.dpi[0], b.surface.h as f32 * 96.0 / b.dpi[1]];
        let src = source.unwrap_or([0.0, 0.0, size[0], size[1]]);
        let dest = dest.unwrap_or([0.0, 0.0, size[0], size[1]]);
        let (w, h) = (src[2] - src[0], src[3] - src[1]);
        let world = self.world();
        // Vom Bild zum Ziel, rückwärts ausgewertet
        let fit = Matrix::shift(-src[0], -src[1])
            .then(&Matrix::scale((dest[2] - dest[0]) / w, (dest[3] - dest[1]) / h))
            .then(&Matrix::shift(dest[0], dest[1]))
            .then(&world);
        let Some(inverse) = fit.invert() else { return };
        let px = b.to_pixels();
        let (lt, rb) = (px.map((src[0], src[1])), px.map((src[2], src[3])));
        let area = [lt.0.min(rb.0), lt.1.min(rb.1), lt.0.max(rb.0), lt.1.max(rb.1)];
        let paint = Paint { ink: Ink::Picture(Picture { area, ..picture }), inverse: inverse.then(&px), opacity };
        let m = self.mask(&Path::rect(dest).map(&world), self.smooth());
        self.paint(&m, Ok(paint), None);
    }
    unsafe fn text(&mut self, at: Point, run: *const u8, brush: usize) {
        let Some(p) = dwrite::run_path(run) else { return self.fail(E_NOTIMPL) };
        let world = self.world();
        let mut m = Matrix::shift(at.0, at.1).then(&world);
        if world.is_upright() {
            // Grundlinie auf ganze Bildpunkte, damit waagerechte Striche scharf bleiben
            m.0[5] = m.0[5].round();
        }
        // D2D1_TEXT_ANTIALIAS_MODE_ALIASED 3
        let mask = self.mask(&p.map(&m), self.d.smooth_text != 3);
        self.paint(&mask, paint_of(brush, &world), None);
    }
    fn clear(&mut self, c: Option<[f32; 4]>) {
        let c = c.unwrap_or([0.0; 4]);
        let c = if self.alpha == IGNORE { [c[0], c[1], c[2], 1.0] } else { c };
        let m = self.trimmed(Mask::full(self.limit));
        if let Some(canvas) = &self.canvas {
            canvas.draw(&m, &Paint { ink: Ink::Solid(c), inverse: Matrix::IDENTITY, opacity: 1.0 }, Blend::Copy);
        }
    }
    /// Fehler seit dem letzten Mal melden und vergessen
    unsafe fn report(&mut self, a: *mut u64, b: *mut u64) -> HResult {
        let (e, tags) = self.error.take().unwrap_or((S_OK, self.d.tags));
        for (p, v) in [(a, tags[0]), (b, tags[1])] {
            if !p.is_null() {
                p.write_unaligned(v);
            }
        }
        e
    }
    fn pixel_size(&self) -> [u32; 2] {
        // Unterstes Bild, auch während eine Ebene offen ist
        let first = self.levels.iter().find_map(|l| match l {
            Level::Layer { below, .. } => Some(below),
            _ => None,
        });
        first.or(self.canvas.as_ref()).map_or([0; 2], |c| [c.surface.w, c.surface.h])
    }
}
/// Eine Zeichenfläche als Farbquelle an ihrem Platz
fn picture_of(c: &Canvas, opaque: bool, opacity: f32) -> Paint {
    let s = &c.surface;
    let area = [0.0, 0.0, s.w as f32, s.h as f32];
    let picture = Picture { surface: s.clone(), opaque, area, extend: [0, 0], quality: 0 };
    Paint { ink: Ink::Picture(picture), inverse: Matrix::shift(-c.origin.0 as f32, -c.origin.1 as f32), opacity }
}

/// D2D1_LAYER_PARAMETERS(1): Grenzen, Maske, Glättung, Abbildung der Maske, Deckkraft, Pinsel, Optionen
struct LayerParameters {
    bounds: [f32; 4],
    mask: usize,
    smooth: bool,
    transform: Matrix,
    opacity: f32,
    fade: usize,
    options: u32,
}
impl LayerParameters {
    unsafe fn read(p: *const u8) -> LayerParameters {
        let n = crate::wow::ptr_size();
        let word = |at: usize| (p.add(at) as *const u32).read_unaligned();
        // Hinter der Deckkraft folgt ein Zeiger auf einer Adresse, die durch seine Größe teilbar ist.
        let fade = (16 + n + 4 + 24 + 4_usize).next_multiple_of(n);
        LayerParameters {
            bounds: (p as *const [f32; 4]).read_unaligned(),
            mask: crate::wow::get_ptr(p.add(16)),
            smooth: word(16 + n) == 0,
            transform: Matrix::read(p.add(20 + n) as *const [f32; 6]),
            opacity: f32::from_bits(word(44 + n)),
            fade: crate::wow::get_ptr(p.add(fade)),
            options: word(fade + n),
        }
    }
}

/// Bild hinter einem Zeichenziel
pub unsafe fn surface_of(p: usize) -> Option<Arc<Surface>> {
    ours::<Target>(p)?.state.lock().unwrap().canvas.as_ref().map(|c| c.surface.clone())
}
unsafe fn target<'a>(this: usize) -> &'a Target {
    data::<Target>(this)
}
unsafe fn state<'a>(this: usize) -> MutexGuard<'a, State> {
    target(this).state.lock().unwrap()
}
unsafe fn opt<T: Copy>(p: *const T) -> Option<T> {
    (!p.is_null()).then(|| p.read_unaligned())
}

// ---- Methodentabellen ----------------------------------------------------------------------------------

/// Tabelle eines Ziels: ID2D1Resource, ID2D1RenderTarget und die eigenen Methoden dahinter
macro_rules! face {
    ($name:ident, [$($iid:expr),*], { $($f:expr => $a:literal),* $(,)? }) => {
        interface!($name, [IRESOURCE, ITARGET, $($iid),*], {
            target_factory => b"ww",
            create_bitmap::<false> => b"wqwwww",
            create_from_wic::<false> => b"wwww",
            create_shared => b"wwwww",
            create_bitmap_brush::<false> => b"wwwww",
            create_solid => b"wwww",
            create_stops => b"wwwwww",
            create_linear => b"wwwww",
            create_radial => b"wwwww",
            create_compatible => b"wwwwww",
            create_layer => b"www",
            create_mesh => b"ww",
            draw_line => b"wqqwfw",
            draw_rectangle => b"wwwfw",
            fill_rectangle => b"www",
            draw_rounded => b"wwwfw",
            fill_rounded => b"www",
            draw_ellipse => b"wwwfw",
            fill_ellipse => b"www",
            draw_geometry => b"wwwfw",
            fill_geometry => b"wwww",
            fill_mesh => b"www",
            fill_mask => b"wwwwww",
            draw_bitmap => b"wwwfww",
            draw_text => b"wwwwwwww",
            draw_layout => b"wqwww",
            draw_glyphs => b"wqwww",
            set_transform => b"ww",
            get_transform => b"ww",
            set_smooth => b"ww",
            get_smooth => b"w",
            set_smooth_text => b"ww",
            get_smooth_text => b"w",
            set_params => b"ww",
            get_params => b"ww",
            set_tags => b"wqq",
            get_tags => b"www",
            push_layer => b"www",
            pop => b"w",
            flush => b"www",
            save => b"ww",
            restore => b"ww",
            push_clip => b"www",
            pop => b"w",
            clear => b"ww",
            begin => b"w",
            end => b"www",
            get_format => b"ww",
            set_dpi => b"wff",
            get_dpi => b"www",
            get_size => b"ww",
            get_pixel_size => b"ww",
            max_bitmap => b"w",
            is_supported => b"ww",
            $($f => $a),*
        });
    };
}
face!(BITMAP_TARGET, [IBITMAP_TARGET], { get_bitmap => b"ww" });
face!(WINDOW_TARGET, [IHWND_TARGET], { window_state => b"w", window_resize => b"ww", window_handle => b"w" });
face!(DC_TARGET, [IDC_TARGET], { bind_dc => b"www" });
face!(CONTEXT, [ICONTEXT, ICONTEXT1, ICONTEXT2, ICONTEXT3, ICONTEXT4, ICONTEXT5], {
    create_bitmap::<true> => b"wqwwww",
    create_from_wic::<true> => b"wwww",
    create_color => b"wwwww",
    create_color_file => b"www",
    create_color_file => b"www",
    create_from_dxgi => b"wwww",
    create_effect => b"www",
    create_stops1 => b"wwwwwwwww",
    create_image_brush => b"wwwww",
    create_bitmap_brush::<true> => b"wwwww",
    create_commands => b"ww",
    format_supported => b"ww",
    precision_supported => b"ww",
    image_bounds::<false> => b"www",
    image_bounds::<true> => b"www",
    glyph_bounds => b"wqwww",
    get_device => b"ww",
    set_target => b"ww",
    get_target => b"ww",
    set_controls => b"ww",
    get_controls => b"ww",
    set_blend => b"ww",
    get_blend => b"w",
    set_unit => b"ww",
    get_unit => b"w",
    draw_glyphs1 => b"wqwwww",
    draw_image => b"wwwwww",
    draw_metafile => b"www",
    draw_bitmap1 => b"wwwfwww",
    push_layer => b"www",
    effect_invalidate => b"wwww",
    effect_count => b"www",
    effect_rects => b"wwww",
    effect_inputs => b"wwwwww",
    fill_mask1 => b"wwwww",
    // ID2D1DeviceContext1
    create_filled => b"wwfw",
    create_stroked => b"wwffww",
    draw_realization => b"www",
    // ID2D1DeviceContext2
    create_ink => b"www",
    create_ink_style => b"www",
    create_gradient_mesh => b"wwww",
    create_source_wic => b"wwwww",
    create_lookup => b"wwwwwww",
    create_source_dxgi => b"wwwwww",
    gradient_mesh_bounds => b"www",
    draw_ink => b"wwww",
    draw_gradient_mesh => b"ww",
    draw_metafile2 => b"wwww",
    create_transformed_source => b"wwww",
    // ID2D1DeviceContext3
    create_sprites => b"ww",
    draw_sprites => b"wwwwwww",
    // ID2D1DeviceContext4
    create_glyph_style => b"ww",
    draw_text4 => b"wwwwwwwwww",
    draw_layout4 => b"wqwwwww",
    draw_color_bitmaps => b"wwqwww",
    draw_svg_glyphs => b"wqwwwww",
    color_bitmap_glyph => b"wwqwfwwwffww",
    svg_glyph => b"wqwfwwwwwwww",
    // ID2D1DeviceContext5
    create_svg => b"wwqw",
    draw_svg => b"ww",
    create_color_dxgi => b"www",
    create_color_simple => b"www",
});
interface!(GDI_INTEROP, [IGDI_INTEROP], { interop_get => b"www", interop_release => b"ww" });

unsafe extern "win64" fn target_factory(this: usize, out: *mut u8) {
    get_factory(&target(this).factory, out);
}
/// Neues Objekt mit Verweis auf die Fabrik
unsafe fn factory(this: usize) -> Ref {
    target(this).factory.clone()
}

// ---- Bilder anlegen ------------------------------------------------------------------------------------

/// Vorgaben eines neuen Bildes: Format und Auflösung des Ziels
unsafe fn props<const MORE: bool>(this: usize, p: *const u32) -> Props {
    let s = state(this);
    let alpha = if s.alpha == 0 { PREMULTIPLIED } else { s.alpha };
    Props::read(p, MORE, s.format, alpha, s.dpi)
}
unsafe fn give_bitmap(out: *mut u8, b: Result<Bitmap, HResult>) -> HResult {
    match b {
        Ok(b) => give(out, b),
        Err(e) => fail(out, e),
    }
}
unsafe extern "win64" fn create_bitmap<const MORE: bool>(
    this: usize,
    size: u64,
    src: *const u8,
    pitch: u32,
    p: *const u32,
    out: *mut u8,
) -> HResult {
    let p = props::<MORE>(this, p);
    give_bitmap(out, Bitmap::new(factory(this), size as u32, (size >> 32) as u32, src, pitch, p))
}
unsafe extern "win64" fn create_from_wic<const MORE: bool>(this: usize, source: usize, p: *const u32, out: *mut u8) -> HResult {
    let (w, h, format, alpha, bytes) = match wic::read(source) {
        Ok(v) => v,
        Err(e) => return fail(out, e),
    };
    let mut q = props::<MORE>(this, p);
    if p.is_null() || p.read_unaligned() == 0 {
        (q.format, q.alpha) = (format, alpha);
    }
    if q.format != format {
        return fail(out, UNSUPPORTED_FORMAT);
    }
    let pitch = w * pixel_bytes(format).unwrap_or(4) as u32;
    give_bitmap(out, Bitmap::new(factory(this), w, h, bytes.as_ptr(), pitch, q))
}
unsafe extern "win64" fn create_shared(this: usize, iid: *const Iid, p: usize, props: *const u32, out: *mut u8) -> HResult {
    if iid.is_null() {
        return fail(out, E_INVALIDARG);
    }
    if iid.read_unaligned() == IBITMAP {
        let Some(b) = ours::<Bitmap>(p) else { return fail(out, E_INVALIDARG) };
        let q = Props::read(props, false, b.surface.format, b.alpha, b.dpi);
        let new = Bitmap::over(factory(this), b.surface.clone(), Props { options: b.options, ..q }, b.dxgi.clone());
        return give(out, new);
    }
    match dxgi::surface_of(p) {
        Some(_) => create_from_dxgi_with::<false>(this, p, props, out),
        None => {
            gap("gemeinsames Bild aus einer WIC-Sperre (CreateSharedBitmap)");
            fail(out, E_NOTIMPL)
        }
    }
}
unsafe fn create_from_dxgi_with<const MORE: bool>(this: usize, p: usize, q: *const u32, out: *mut u8) -> HResult {
    let Some(s) = dxgi::surface_of(p) else { return fail(out, E_INVALIDARG) };
    let alpha = if s.format == surface::B8G8R8X8_UNORM { IGNORE } else { PREMULTIPLIED };
    let mut q = Props::read(q, MORE, s.format, alpha, [96.0; 2]);
    q.format = s.format;
    if !MORE {
        q.options = 0;
    }
    give(out, Bitmap::over(factory(this), s, q, Ref::new(p)))
}
unsafe extern "win64" fn create_from_dxgi(this: usize, p: usize, q: *const u32, out: *mut u8) -> HResult {
    if q.is_null() {
        // Ohne Angaben richtet sich das Bild nach der Fläche: Sie ist ein Zeichenziel.
        let [f, a] = [0u32, 0];
        let own = [f, a, 0, 0, OPTION_TARGET];
        return create_from_dxgi_with::<true>(this, p, own.as_ptr(), out);
    }
    create_from_dxgi_with::<true>(this, p, q, out)
}

// ---- Pinsel und Hilfsmittel anlegen --------------------------------------------------------------------

/// D2D1_BITMAP_BRUSH_PROPERTIES(1): Fortsetzung in x und y, Verfahren
unsafe extern "win64" fn create_bitmap_brush<const MORE: bool>(
    this: usize,
    bitmap: usize,
    p: *const [u32; 3],
    q: *const [f32; 7],
    out: *mut u8,
) -> HResult {
    let mode = opt(p).unwrap_or([0, 0, 1]);
    give(out, Brush::new(factory(this), Brush1::Bitmap(Ref::new(bitmap), mode), q))
}
use super::resources::Kind as Brush1;
unsafe extern "win64" fn create_image_brush(this: usize, image: usize, p: *const [u32; 7], q: *const [f32; 7], out: *mut u8) -> HResult {
    let Some(v) = opt(p) else { return fail(out, E_INVALIDARG) };
    let rect = [v[0], v[1], v[2], v[3]].map(f32::from_bits);
    give(out, Brush::new(factory(this), Brush1::Image(Ref::new(image), [v[4], v[5], v[6]], rect), q))
}
unsafe extern "win64" fn create_solid(this: usize, c: *const [f32; 4], q: *const [f32; 7], out: *mut u8) -> HResult {
    let Some(c) = opt(c) else { return fail(out, E_INVALIDARG) };
    give(out, Brush::new(factory(this), Brush1::Solid(c), q))
}
unsafe fn give_stops(out: *mut u8, s: Option<Stops>) -> HResult {
    match s {
        Some(s) => give(out, s),
        None => fail(out, E_INVALIDARG),
    }
}
unsafe extern "win64" fn create_stops(this: usize, p: *const [f32; 5], n: u32, gamma: u32, extend: u32, out: *mut u8) -> HResult {
    give_stops(out, Stops::new(factory(this), p, n, gamma, extend, None))
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn create_stops1(
    this: usize,
    p: *const [f32; 5],
    n: u32,
    pre: u32,
    post: u32,
    precision: u32,
    extend: u32,
    mode: u32,
    out: *mut u8,
) -> HResult {
    // Gemischt wird im Farbraum „danach“: 2 ist scRGB, also lineares Licht.
    give_stops(out, Stops::new(factory(this), p, n, (post == 2) as u32, extend, Some([pre, post, precision, mode])))
}
unsafe extern "win64" fn create_linear(this: usize, p: *const [f32; 4], q: *const [f32; 7], stops: usize, out: *mut u8) -> HResult {
    match (opt(p), ours::<Stops>(stops)) {
        (Some(v), Some(_)) => give(out, Brush::new(factory(this), Brush1::Linear(v, Ref::new(stops)), q)),
        _ => fail(out, E_INVALIDARG),
    }
}
unsafe extern "win64" fn create_radial(this: usize, p: *const [f32; 6], q: *const [f32; 7], stops: usize, out: *mut u8) -> HResult {
    match (opt(p), ours::<Stops>(stops)) {
        (Some(v), Some(_)) => give(out, Brush::new(factory(this), Brush1::Radial(v, Ref::new(stops)), q)),
        _ => fail(out, E_INVALIDARG),
    }
}
/// Größe in Einheiten und in Bildpunkten dürfen einzeln fehlen; die andere ergibt sich.
unsafe extern "win64" fn create_compatible(
    this: usize,
    size: *const [f32; 2],
    pixels: *const [u32; 2],
    format: *const [u32; 2],
    _options: u32,
    out: *mut u8,
) -> HResult {
    let (own, mut p) = {
        let s = state(this);
        (s.pixel_size(), Props { format: s.format, alpha: PREMULTIPLIED, dpi: s.dpi, options: 0 })
    };
    let dips = opt(size);
    let px = opt(pixels).unwrap_or_else(|| match dips {
        Some(d) => std::array::from_fn(|i| (d[i] * p.dpi[i] / 96.0).ceil() as u32),
        None => own,
    });
    if let (Some(d), false) = (dips, pixels.is_null()) {
        p.dpi = std::array::from_fn(|i| if d[i] > 0.0 { px[i] as f32 * 96.0 / d[i] } else { p.dpi[i] });
    }
    if let Some([f, a]) = opt(format) {
        p.format = if f == 0 { p.format } else { f };
        p.alpha = if a == 0 { p.alpha } else { a };
    }
    if pixel_bytes(p.format).is_none() {
        return fail(out, UNSUPPORTED_FORMAT);
    }
    let Some(s) = Surface::new(px[0].max(1), px[1].max(1), p.format) else { return fail(out, E_INVALIDARG) };
    give(out, Target::new(factory(this), target(this).device.clone(), Kind::Bitmap, Some(Arc::new(s)), p))
}
unsafe extern "win64" fn create_layer(this: usize, size: *const [f32; 2], out: *mut u8) -> HResult {
    give(out, Layer { factory: factory(this), size: opt(size).unwrap_or_default() })
}
unsafe extern "win64" fn create_mesh(this: usize, out: *mut u8) -> HResult {
    give(out, Mesh::new(factory(this)))
}
unsafe extern "win64" fn create_color(_this: usize, _space: u32, _p: usize, _n: u32, out: *mut u8) -> HResult {
    gap("Farbprofile (CreateColorContext)");
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn create_color_file(_this: usize, _p: usize, out: *mut u8) -> HResult {
    gap("Farbprofile (CreateColorContext)");
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn create_effect(this: usize, id: *const Iid, out: *mut u8) -> HResult {
    if id.is_null() {
        return fail(out, E_INVALIDARG);
    }
    effects::create(factory(this), &id.read_unaligned(), out)
}
unsafe extern "win64" fn create_commands(_this: usize, out: *mut u8) -> HResult {
    gap("aufgezeichnete Befehlslisten (CreateCommandList)");
    fail(out, E_NOTIMPL)
}

// ---- Zeichnen ------------------------------------------------------------------------------------------

unsafe extern "win64" fn draw_line(this: usize, a: u64, b: u64, brush: usize, width: f32, style: usize) {
    state(this).stroke(&Path::line(point(a), point(b)), brush, width, style);
}
unsafe extern "win64" fn draw_rectangle(this: usize, r: *const [f32; 4], brush: usize, width: f32, style: usize) {
    state(this).stroke(&Path::rect(r.read_unaligned()), brush, width, style);
}
unsafe extern "win64" fn fill_rectangle(this: usize, r: *const [f32; 4], brush: usize) {
    state(this).fill(&Path::rect(r.read_unaligned().map(|v| v.clamp(-1e7, 1e7))), brush);
}
unsafe fn rounded(r: *const [f32; 6]) -> Path {
    let [l, t, r, b, x, y] = r.read_unaligned();
    Path::rounded([l, t, r, b], x, y)
}
unsafe extern "win64" fn draw_rounded(this: usize, r: *const [f32; 6], brush: usize, width: f32, style: usize) {
    state(this).stroke(&rounded(r), brush, width, style);
}
unsafe extern "win64" fn fill_rounded(this: usize, r: *const [f32; 6], brush: usize) {
    state(this).fill(&rounded(r), brush);
}
unsafe fn ellipse(e: *const [f32; 4]) -> Path {
    let [x, y, rx, ry] = e.read_unaligned();
    Path::ellipse((x, y), rx, ry)
}
unsafe extern "win64" fn draw_ellipse(this: usize, e: *const [f32; 4], brush: usize, width: f32, style: usize) {
    state(this).stroke(&ellipse(e), brush, width, style);
}
unsafe extern "win64" fn fill_ellipse(this: usize, e: *const [f32; 4], brush: usize) {
    state(this).fill(&ellipse(e), brush);
}
unsafe extern "win64" fn draw_geometry(this: usize, g: usize, brush: usize, width: f32, style: usize) {
    let mut s = state(this);
    match geometry::path_of(g) {
        Some(p) => s.stroke(p, brush, width, style),
        None => s.fail(E_INVALIDARG),
    }
}
/// `fade`: Die Deckkraft dieses Pinsels wirkt zusätzlich.
unsafe extern "win64" fn fill_geometry(this: usize, g: usize, brush: usize, fade: usize) {
    let mut s = state(this);
    let Some(p) = geometry::path_of(g) else { return s.fail(E_INVALIDARG) };
    if fade == 0 {
        return s.fill(p, brush);
    }
    let world = s.world();
    let m = s.mask(&p.map(&world), s.smooth());
    match paint_of(fade, &world) {
        Ok(f) => s.paint(&m, paint_of(brush, &world), Some(&f)),
        Err(e) => s.fail(e),
    }
}
unsafe extern "win64" fn fill_mesh(this: usize, mesh: usize, brush: usize) {
    let mut s = state(this);
    let Some(m) = ours::<Mesh>(mesh) else { return s.fail(E_INVALIDARG) };
    // Netze haben keine geglätteten Kanten, geglättetes Zeichnen lehnt Direct2D dafür ab
    let (Some(path), false) = (m.path(), s.smooth()) else { return s.fail(WRONG_STATE) };
    let world = s.world();
    let mask = s.mask(&path.map(&world), false);
    s.paint(&mask, paint_of(brush, &world), None);
}
/// Pinsel durch die Deckkraft eines Bildes malen
unsafe extern "win64" fn fill_mask1(this: usize, mask: usize, brush: usize, dest: *const [f32; 4], source: *const [f32; 4]) {
    let mut s = state(this);
    let Some(b) = ours::<Bitmap>(mask) else { return s.fail(E_INVALIDARG) };
    let size = [b.surface.w as f32 * 96.0 / b.dpi[0], b.surface.h as f32 * 96.0 / b.dpi[1]];
    let whole = [0.0, 0.0, size[0], size[1]];
    let (d, r) = (opt(dest).unwrap_or(whole), opt(source).unwrap_or(whole));
    let world = s.world();
    let fit = Matrix::shift(-r[0], -r[1])
        .then(&Matrix::scale((d[2] - d[0]) / (r[2] - r[0]), (d[3] - d[1]) / (r[3] - r[1])))
        .then(&Matrix::shift(d[0], d[1]))
        .then(&world);
    let (Some(inverse), Ok(picture)) = (fit.invert(), b.picture(1)) else { return };
    let fade = Paint { ink: Ink::Picture(picture), inverse: inverse.then(&b.to_pixels()), opacity: 1.0 };
    let m = s.mask(&Path::rect(d).map(&world), s.smooth());
    s.paint(&m, paint_of(brush, &world), Some(&fade));
}
unsafe extern "win64" fn fill_mask(this: usize, mask: usize, brush: usize, _content: u32, dest: *const [f32; 4], source: *const [f32; 4]) {
    fill_mask1(this, mask, brush, dest, source);
}
unsafe extern "win64" fn draw_bitmap(this: usize, b: usize, dest: *const [f32; 4], opacity: f32, mode: u32, source: *const [f32; 4]) {
    let mut s = state(this);
    match ours::<Bitmap>(b) {
        Some(b) => s.bitmap(b, opt(dest), opacity, mode, opt(source)),
        None => s.fail(E_INVALIDARG),
    }
}
unsafe extern "win64" fn draw_bitmap1(
    this: usize,
    b: usize,
    dest: *const [f32; 4],
    opacity: f32,
    mode: u32,
    source: *const [f32; 4],
    perspective: *const [f32; 16],
) {
    if !perspective.is_null() {
        gap("Bilder in Perspektive (DrawBitmap)");
        return state(this).fail(E_NOTIMPL);
    }
    draw_bitmap(this, b, dest, opacity, mode, source);
}
/// Den sichtbaren Teil eines Effekts ausrechnen: das Bild und wo seine linke obere Ecke liegt.
/// Dabei läuft Code des Programms, deshalb ist das Ziel hier nur zum Nachsehen gesperrt.
unsafe fn evaluate(this: usize, image: usize, at: Option<Point>, rect: Option<[f32; 4]>) -> Result<Option<(Bitmap, Point)>, HResult> {
    let (dpi, world, limit) = {
        let s = state(this);
        let dpi = if s.d.unit == 1 { [96.0; 2] } else { s.dpi };
        (dpi, s.world(), s.limit)
    };
    let (image, v) = (Ref::new(image), Scene { dpi, depth: 0 });
    let k = Matrix::scale(dpi[0] / 96.0, dpi[1] / 96.0);
    // Ein Ausschnitt beginnt an der verlangten Stelle, sonst liegt dort der Ursprung des Bildes.
    let at = at.unwrap_or((0.0, 0.0));
    let shift = rect.map_or(at, |r| (at.0 - r[0], at.1 - r[1]));
    let mut want = image.bounds(v)?;
    if let Some(r) = rect {
        want = effects::limited(want, filter::pixels(Path::rect(r.map(|v| v.clamp(-1e7, 1e7))).map(&k).bounds(1.0)));
    }
    let Some(back) = Matrix::shift(shift.0, shift.1).then(&world).invert() else { return Ok(None) };
    let seen = Path::rect(limit.map(|v| v as f32)).map(&back.then(&k)).bounds(1.0);
    want = effects::limited(want, filter::grow(filter::pixels(seen), 1, 1));
    if is_empty(limit) || is_empty(want) {
        return Ok(None);
    }
    let sheet = image.render(want, v)?;
    if is_empty(sheet.rect) {
        return Ok(None);
    }
    let surface = sheet.surface().ok_or(effects::TOO_LARGE)?;
    let props = Props { format: surface.format, alpha: PREMULTIPLIED, dpi, options: 0 };
    let corner = (sheet.rect[0] as f32 * 96.0 / dpi[0] + shift.0, sheet.rect[1] as f32 * 96.0 / dpi[1] + shift.1);
    Ok(Some((Bitmap::over(factory(this), Arc::new(surface), props, Ref::NONE), corner)))
}
/// Bild an seinem Platz mit einer der Verrechnungen von D2D1_COMPOSITE_MODE
unsafe extern "win64" fn draw_image(this: usize, image: usize, at: *const Point, rect: *const [f32; 4], mode: u32, composite: u32) {
    let result; // hält das Ergebnis eines Effekts bis zum Schluss
    let (mut b, mut own) = (ours::<Bitmap>(image), None);
    if ours::<Effect>(image).is_some() {
        match evaluate(this, image, opt(at), opt(rect)) {
            Ok(Some((image, place))) => {
                result = image;
                (b, own) = (Some(&result), Some(place));
            }
            Ok(None) => return,
            Err(e) => return state(this).fail(e),
        }
    }
    let mut s = state(this);
    let Some(b) = b else {
        gap("DrawImage mit etwas anderem als einem Bild oder Effekt");
        return s.fail(E_NOTIMPL);
    };
    let Some(blend) = Blend::composite(composite) else { return s.fail(E_INVALIDARG) };
    let size = [b.surface.w as f32 * 96.0 / b.dpi[0], b.surface.h as f32 * 96.0 / b.dpi[1]];
    let r = opt(rect).filter(|_| own.is_none()).unwrap_or([0.0, 0.0, size[0], size[1]]);
    let r = [r[0].max(0.0), r[1].max(0.0), r[2].min(size[0]), r[3].min(size[1])];
    if r[0] >= r[2] || r[1] >= r[3] {
        return;
    }
    let (x, y) = own.or(opt(at)).unwrap_or((0.0, 0.0));
    let dest = [x, y, x + r[2] - r[0], y + r[3] - r[1]];
    if composite == 0 {
        return s.bitmap(b, Some(dest), 1.0, mode, Some(r));
    }
    // Außerhalb des Bildes ist die Quelle durchsichtig; das wirkt bei manchen Arten auch auf das Ziel.
    let Some(below) = s.canvas.clone() else { return };
    let limit = s.limit;
    if is_empty(limit) {
        return;
    }
    let format = if surface::is_bgr(below.surface.format) { surface::B8G8R8A8_UNORM } else { surface::R8G8B8A8_UNORM };
    let Some(top) = Surface::new((limit[2] - limit[0]) as u32, (limit[3] - limit[1]) as u32, format) else { return s.fail(E_FAIL) };
    let top = Canvas { surface: Arc::new(top), origin: (limit[0], limit[1]) };
    s.canvas = Some(top.clone());
    let (primitive, trims) = (std::mem::replace(&mut s.d.blend, 0), std::mem::take(&mut s.trims));
    s.bitmap(b, Some(dest), 1.0, mode, Some(r));
    (s.d.blend, s.trims, s.canvas) = (primitive, trims, Some(below.clone()));
    let mask = if composite == 11 {
        // D2D1_COMPOSITE_MODE_BOUNDED_SOURCE_COPY wirkt nur unter dem Bild.
        s.mask(&Path::rect(dest).map(&s.world()), s.smooth())
    } else {
        s.trimmed(Mask::full(limit))
    };
    below.draw(&mask, &picture_of(&top, false, 1.0), blend);
}
unsafe extern "win64" fn draw_metafile(this: usize, _file: usize, _at: usize) {
    gap("Metadateien (DrawGdiMetafile)");
    state(this).fail(E_NOTIMPL);
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn draw_text(
    this: usize,
    s: *const u16,
    n: u32,
    format: usize,
    area: *const [f32; 4],
    brush: usize,
    options: u32,
    _measuring: u32,
) {
    let [l, t, r, b] = area.read_unaligned();
    let size = [(r - l).max(0.0), (b - t).max(0.0)];
    let done = dwrite::text::layout_for(s, n, format, size).is_some_and(|x| text::draw(this, x.ptr(), (l, t), Some(size), brush, options));
    if !done {
        state(this).fail(E_INVALIDARG);
    }
}
unsafe extern "win64" fn draw_layout(this: usize, at: u64, layout: usize, brush: usize, options: u32) {
    let size = dwrite::text::size_of(layout);
    if !text::draw(this, layout, point(at), size, brush, options) {
        state(this).fail(E_INVALIDARG);
    }
}
// Bausteine für den Zeichner in `text`: Jeder nimmt die Sperre nur für sich, weil dazwischen Programmcode läuft.
pub unsafe fn glyphs(this: usize, at: Point, run: *const u8, brush: usize) {
    state(this).text(at, run, brush);
}
pub unsafe fn fill_box(this: usize, p: &Path, brush: usize) {
    state(this).fill(p, brush);
}
pub unsafe fn push_box(this: usize, r: [f32; 4]) {
    state(this).push_clip(r, true);
}
pub unsafe fn pop_box(this: usize) {
    state(this).pop();
}
/// Umrechnung des Programms und Bildpunkte je Einheit
pub unsafe fn transform_and_scale(this: usize) -> (Matrix, f32) {
    let s = state(this);
    (Matrix(s.d.transform), s.dip().0[0])
}
unsafe extern "win64" fn draw_glyphs(this: usize, at: u64, run: *const u8, brush: usize, _mode: u32) {
    state(this).text(point(at), run, brush);
}
unsafe extern "win64" fn draw_glyphs1(this: usize, at: u64, run: *const u8, _text: usize, brush: usize, mode: u32) {
    draw_glyphs(this, at, run, brush, mode);
}
unsafe extern "win64" fn clear(this: usize, c: *const [f32; 4]) {
    state(this).clear(opt(c));
}

// ---- Erweiterungen des Gerätekontexts (ID2D1DeviceContext1 bis 5) ----------------------------------------

const IREALIZATION: Iid = guid(0xa169_07d7, 0xbc02, 0x4801, 0x99e8_8cf7_f485_f774);
/// ID2D1GeometryRealization: Umriss, fertig zum Füllen
struct Realization {
    factory: Ref,
    path: Path,
}
impl Class for Realization {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&REALIZATION] }
    }
}
interface!(REALIZATION, [IRESOURCE, IREALIZATION], { realization_factory => b"ww" });
unsafe extern "win64" fn realization_factory(this: usize, out: *mut u8) {
    get_factory(&data::<Realization>(this).factory, out);
}
unsafe extern "win64" fn create_filled(this: usize, geometry: usize, _tolerance: f32, out: *mut u8) -> HResult {
    match geometry::path_of(geometry) {
        Some(p) => give(out, Realization { factory: factory(this), path: p.clone() }),
        None => fail(out, E_INVALIDARG),
    }
}
unsafe extern "win64" fn create_stroked(this: usize, geometry: usize, _tolerance: f32, width: f32, style: usize, out: *mut u8) -> HResult {
    let Some(p) = geometry::path_of(geometry) else { return fail(out, E_INVALIDARG) };
    let path = path::stroke(p, width, &style_of(style), &Matrix::IDENTITY);
    give(out, Realization { factory: factory(this), path })
}
unsafe extern "win64" fn draw_realization(this: usize, r: usize, brush: usize) {
    match ours::<Realization>(r) {
        Some(r) => state(this).fill(&r.path, brush),
        None => state(this).fail(E_INVALIDARG),
    }
}
/// SVG auf den Platz (0,0) bis zur Größe seines Sichtfensters malen, scharf in der Auflösung des Ziels
unsafe extern "win64" fn draw_svg(this: usize, document: usize) {
    let Some(d) = ours::<svg::Document>(document) else { return state(this).fail(E_INVALIDARG) };
    let Some(picture) = d.picture() else { return };
    let mut s = state(this);
    let (world, size) = (s.world(), picture.size());
    let edge = Path::rect([0.0, 0.0, size.width(), size.height()]).map(&world);
    let place = cut(s.limit, outer(edge.bounds(1.0)));
    if is_empty(place) {
        return;
    }
    let (w, h) = ((place[2] - place[0]) as u32, (place[3] - place[1]) as u32);
    let to = world.then(&Matrix::shift(-place[0] as f32, -place[1] as f32));
    let Some(pixels) = svg::render(&picture, &to, w, h) else { return s.fail(E_FAIL) };
    let Some(sheet) = Surface::new(w, h, surface::R8G8B8A8_UNORM) else { return s.fail(E_FAIL) };
    sheet.write([0, 0, w, h], pixels.data().as_ptr(), w as usize * 4);
    let sheet = Canvas { surface: Arc::new(sheet), origin: (place[0], place[1]) };
    let mask = s.mask(&edge, s.smooth());
    s.paint(&mask, Ok(picture_of(&sheet, false, 1.0)), None);
}
unsafe extern "win64" fn create_svg(this: usize, stream: usize, viewport: u64, out: *mut u8) -> HResult {
    match svg::Document::new(factory(this), stream, viewport) {
        Ok(d) => give(out, d),
        Err(e) => fail(out, e),
    }
}
/// Farbige Zeichen kennt [`text`] nicht, dann gilt wie unter Windows die Farbe des Pinsels.
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn draw_text4(
    this: usize,
    s: *const u16,
    n: u32,
    format: usize,
    area: *const [f32; 4],
    brush: usize,
    _style: usize,
    _palette: u32,
    options: u32,
    measuring: u32,
) {
    draw_text(this, s, n, format, area, brush, options, measuring);
}
unsafe extern "win64" fn draw_layout4(this: usize, at: u64, layout: usize, brush: usize, _style: usize, _palette: u32, options: u32) {
    draw_layout(this, at, layout, brush, options);
}
unsafe fn no_object(what: &'static str, out: *mut u8) -> HResult {
    gap(what);
    fail(out, E_NOTIMPL)
}
unsafe fn no_drawing(this: usize, what: &'static str) {
    gap(what);
    state(this).fail(E_NOTIMPL);
}
unsafe extern "win64" fn create_ink(_: usize, _start: usize, out: *mut u8) -> HResult {
    no_object("Tinte (CreateInk)", out)
}
unsafe extern "win64" fn create_ink_style(_: usize, _props: usize, out: *mut u8) -> HResult {
    no_object("Stiftformen (CreateInkStyle)", out)
}
unsafe extern "win64" fn create_gradient_mesh(_: usize, _patches: usize, _n: u32, out: *mut u8) -> HResult {
    no_object("Verlaufsnetze (CreateGradientMesh)", out)
}
unsafe extern "win64" fn create_source_wic(_: usize, _source: usize, _options: u32, _alpha: u32, out: *mut u8) -> HResult {
    no_object("Bildquellen (CreateImageSourceFromWic)", out)
}
unsafe extern "win64" fn create_lookup(
    _: usize,
    _precision: u32,
    _extents: usize,
    _data: usize,
    _n: u32,
    _strides: usize,
    out: *mut u8,
) -> HResult {
    no_object("Farbtabellen (CreateLookupTable3D)", out)
}
unsafe extern "win64" fn create_source_dxgi(_: usize, _all: usize, _n: u32, _space: u32, _options: u32, out: *mut u8) -> HResult {
    no_object("Bildquellen (CreateImageSourceFromDxgi)", out)
}
unsafe extern "win64" fn gradient_mesh_bounds(_: usize, _mesh: usize, out: *mut [f32; 4]) -> HResult {
    gap("Verlaufsnetze (GetGradientMeshWorldBounds)");
    if !out.is_null() {
        out.write_unaligned([0.0; 4]);
    }
    E_NOTIMPL
}
unsafe extern "win64" fn draw_ink(this: usize, _ink: usize, _brush: usize, _style: usize) {
    no_drawing(this, "Tinte (DrawInk)");
}
unsafe extern "win64" fn draw_gradient_mesh(this: usize, _mesh: usize) {
    no_drawing(this, "Verlaufsnetze (DrawGradientMesh)");
}
unsafe extern "win64" fn draw_metafile2(this: usize, file: usize, _dest: usize, _source: usize) {
    draw_metafile(this, file, 0);
}
unsafe extern "win64" fn create_transformed_source(_: usize, _source: usize, _props: usize, out: *mut u8) -> HResult {
    no_object("Bildquellen (CreateTransformedImageSource)", out)
}
unsafe extern "win64" fn create_sprites(_: usize, out: *mut u8) -> HResult {
    no_object("Bilderstapel (CreateSpriteBatch)", out)
}
unsafe extern "win64" fn draw_sprites(this: usize, _batch: usize, _start: u32, _n: u32, _bitmap: usize, _mode: u32, _options: u32) {
    no_drawing(this, "Bilderstapel (DrawSpriteBatch)");
}
unsafe extern "win64" fn create_glyph_style(_: usize, out: *mut u8) -> HResult {
    no_object("Farben für SVG-Zeichen (CreateSvgGlyphStyle)", out)
}
unsafe extern "win64" fn draw_color_bitmaps(this: usize, _format: u32, _at: u64, _run: usize, _measuring: u32, _snap: u32) {
    no_drawing(this, "farbige Zeichen (DrawColorBitmapGlyphRun)");
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn draw_svg_glyphs(this: usize, _at: u64, _run: usize, _brush: usize, _style: usize, _palette: u32, _measuring: u32) {
    no_drawing(this, "SVG-Zeichen (DrawSvgGlyphRun)");
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn color_bitmap_glyph(
    _: usize,
    _format: u32,
    _at: u64,
    _face: usize,
    _em: f32,
    _glyph: u32,
    _sideways: i32,
    _world: usize,
    _x: f32,
    _y: f32,
    _m: usize,
    out: *mut u8,
) -> HResult {
    no_object("farbige Zeichen (GetColorBitmapGlyphImage)", out)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn svg_glyph(
    _: usize,
    _at: u64,
    _face: usize,
    _em: f32,
    _glyph: u32,
    _sideways: i32,
    _world: usize,
    _brush: usize,
    _style: usize,
    _palette: u32,
    _m: usize,
    out: *mut u8,
) -> HResult {
    no_object("SVG-Zeichen (GetSvgGlyphImage)", out)
}
unsafe extern "win64" fn create_color_dxgi(_: usize, _space: u32, out: *mut u8) -> HResult {
    no_object("Farbprofile (CreateColorContextFromDxgiColorSpace)", out)
}
unsafe extern "win64" fn create_color_simple(_: usize, _profile: usize, out: *mut u8) -> HResult {
    no_object("Farbprofile (CreateColorContextFromSimpleColorProfile)", out)
}

// ---- Zustand -------------------------------------------------------------------------------------------

unsafe extern "win64" fn set_transform(this: usize, m: *const [f32; 6]) {
    state(this).d.transform = Matrix::read(m).0;
}
unsafe extern "win64" fn get_transform(this: usize, out: *mut [f32; 6]) {
    out.write_unaligned(state(this).d.transform);
}
unsafe extern "win64" fn set_smooth(this: usize, v: u32) {
    state(this).d.smooth = v;
}
unsafe extern "win64" fn get_smooth(this: usize) -> u32 {
    state(this).d.smooth
}
unsafe extern "win64" fn set_smooth_text(this: usize, v: u32) {
    state(this).d.smooth_text = v;
}
unsafe extern "win64" fn get_smooth_text(this: usize) -> u32 {
    state(this).d.smooth_text
}
unsafe extern "win64" fn set_params(this: usize, p: usize) {
    let old = std::mem::replace(&mut state(this).params, Ref::new(p));
    drop(old);
}
unsafe extern "win64" fn get_params(this: usize, out: *mut u8) {
    state(this).params.put(out);
}
unsafe extern "win64" fn set_tags(this: usize, a: u64, b: u64) {
    state(this).d.tags = [a, b];
}
unsafe extern "win64" fn get_tags(this: usize, a: *mut u64, b: *mut u64) {
    let t = state(this).d.tags;
    for (p, v) in [(a, t[0]), (b, t[1])] {
        if !p.is_null() {
            p.write_unaligned(v);
        }
    }
}
unsafe extern "win64" fn push_layer(this: usize, p: *const u8, _layer: usize) {
    state(this).push_layer(&LayerParameters::read(p));
}
unsafe extern "win64" fn push_clip(this: usize, r: *const [f32; 4], smooth: u32) {
    state(this).push_clip(r.read_unaligned(), smooth == 0);
}
unsafe extern "win64" fn pop(this: usize) {
    state(this).pop();
}
unsafe extern "win64" fn save(this: usize, block: usize) {
    if let Some(b) = ours::<StateBlock>(block) {
        let s = state(this);
        let old = std::mem::replace(&mut *b.state.lock().unwrap(), (s.d, s.params.clone()));
        drop(s);
        drop(old);
    }
}
unsafe extern "win64" fn restore(this: usize, block: usize) {
    if let Some(b) = ours::<StateBlock>(block) {
        let (d, params) = b.state.lock().unwrap().clone();
        let mut s = state(this);
        s.d = d;
        let old = std::mem::replace(&mut s.params, params);
        drop(s);
        drop(old);
    }
}
unsafe extern "win64" fn begin(this: usize) {
    let mut s = state(this);
    s.error = None;
    let surface = s.canvas.as_ref().map(|c| c.surface.clone());
    drop(s);
    if let (Kind::Foreign(b), Some(image)) = (&target(this).kind, surface) {
        let r = wic::exchange(b.ptr(), &image, false);
        if r < 0 {
            state(this).fail(r);
        }
    }
}
unsafe extern "win64" fn flush(this: usize, a: *mut u64, b: *mut u64) -> HResult {
    state(this).report(a, b)
}
unsafe extern "win64" fn end(this: usize, a: *mut u64, b: *mut u64) -> HResult {
    let mut s = state(this);
    if !s.levels.is_empty() {
        s.fail(UNBALANCED);
        while !s.levels.is_empty() {
            s.pop();
        }
    }
    let mut r = s.report(a, b);
    let (surface, dc) = (s.canvas.as_ref().map(|c| c.surface.clone()), s.dc);
    drop(s); // Fensternachrichten des Programms dürfen das Ziel wieder benutzen
    if let Some(image) = surface {
        match (&target(this).kind, dc) {
            (Kind::Window(hwnd), _) => image.show(*hwnd),
            (Kind::Foreign(b), _) if r >= 0 => r = wic::exchange(b.ptr(), &image, true),
            (Kind::Dc, Some((hdc, r))) => image.blit(hdc, (r[0], r[1]), (image.w, image.h)),
            _ => {}
        }
    }
    r
}
unsafe extern "win64" fn get_format(this: usize, out: *mut [u32; 2]) -> *mut [u32; 2] {
    let s = state(this);
    out.write_unaligned([s.format, s.alpha]);
    out
}
/// Null in beiden Richtungen heißt „Vorgabe“.
unsafe extern "win64" fn set_dpi(this: usize, x: f32, y: f32) {
    let mut s = state(this);
    if x == 0.0 && y == 0.0 {
        s.dpi = [96.0; 2];
    } else if x > 0.0 && y > 0.0 {
        s.dpi = [x, y];
    }
}
unsafe extern "win64" fn get_dpi(this: usize, x: *mut f32, y: *mut f32) {
    let d = state(this).dpi;
    x.write_unaligned(d[0]);
    y.write_unaligned(d[1]);
}
unsafe extern "win64" fn get_size(this: usize, out: *mut [f32; 2]) -> *mut [f32; 2] {
    let s = state(this);
    let ([w, h], d) = (s.pixel_size(), if s.d.unit == 1 { [96.0; 2] } else { s.dpi });
    out.write_unaligned([w as f32 * 96.0 / d[0], h as f32 * 96.0 / d[1]]);
    out
}
unsafe extern "win64" fn get_pixel_size(this: usize, out: *mut [u32; 2]) -> *mut [u32; 2] {
    out.write_unaligned(state(this).pixel_size());
    out
}
extern "win64" fn max_bitmap(_this: usize) -> u32 {
    surface::MAX_SIDE
}
/// D2D1_RENDER_TARGET_PROPERTIES: Eine Grafikkarte (Art 2) gibt es nicht.
unsafe extern "win64" fn is_supported(_this: usize, p: *const [u32; 7]) -> i32 {
    opt(p).is_some_and(|v| v[0] != 2 && (v[1] == 0 || pixel_bytes(v[1]).is_some()) && v[2] != 2) as i32
}

// ---- Eigenes der einzelnen Ziele -----------------------------------------------------------------------

unsafe extern "win64" fn get_bitmap(this: usize, out: *mut u8) -> HResult {
    state(this).bitmap.put(out);
    S_OK
}
/// D2D1_WINDOW_STATE: NONE 0, OCCLUDED 1. Verdeckt gilt nur ein verkleinertes Fenster.
unsafe extern "win64" fn window_state(this: usize) -> u32 {
    user32::IsIconic(window_handle(this)) as u32
}
unsafe extern "win64" fn window_resize(this: usize, size: *const [u32; 2]) -> HResult {
    let Some([w, h]) = opt(size) else { return E_INVALIDARG };
    let mut s = state(this);
    if s.pixel_size() == [w, h] {
        return S_OK;
    }
    let Some(new) = Surface::new(w.max(1), h.max(1), s.format) else { return E_INVALIDARG };
    s.attach(Some(Arc::new(new)));
    S_OK
}
unsafe extern "win64" fn window_handle(this: usize) -> usize {
    match target(this).kind {
        Kind::Window(h) => h,
        _ => 0,
    }
}
/// Das Bild beginnt mit dem, was schon im Gerätekontext steht.
unsafe extern "win64" fn bind_dc(this: usize, hdc: usize, rect: *const [i32; 4]) -> HResult {
    let Some(r) = opt(rect) else { return E_INVALIDARG };
    let mut s = state(this);
    if hdc == 0 || is_empty(r) {
        return E_INVALIDARG;
    }
    let (w, h) = ((r[2] - r[0]) as u32, (r[3] - r[1]) as u32);
    let image = match &s.canvas {
        Some(c) if s.pixel_size() == [w, h] => c.surface.clone(),
        _ => match Surface::new(w, h, s.format) {
            Some(i) => Arc::new(i),
            None => return E_INVALIDARG,
        },
    };
    s.attach(Some(image.clone()));
    s.dc = Some((hdc, r));
    drop(s);
    if let Some(to) = image.get_dc(true) {
        const SRCCOPY: u32 = 0x00CC_0020;
        gdi32::BitBlt(to, 0, 0, w as i32, h as i32, hdc, r[0], r[1], SRCCOPY);
        image.release_dc();
        for p in image.words() {
            *p |= 0xFF00_0000; // GDI kennt keine Deckkraft
        }
    }
    S_OK
}
/// D2D1_DC_INITIALIZE_MODE: COPY 0, CLEAR 1
unsafe extern "win64" fn interop_get(this: usize, mode: u32, out: *mut u8) -> HResult {
    let s = state(this);
    match s.canvas.as_ref().and_then(|c| c.surface.get_dc(mode == 1)) {
        Some(h) => {
            crate::wow::put_ptr(out, h);
            S_OK
        }
        None => fail(out, WRONG_STATE),
    }
}
unsafe extern "win64" fn interop_release(this: usize, _changed: *const [i32; 4]) -> HResult {
    match state(this).canvas.as_ref().is_some_and(|c| c.surface.release_dc()) {
        true => S_OK,
        false => WRONG_STATE,
    }
}

// ---- ID2D1DeviceContext --------------------------------------------------------------------------------

unsafe extern "win64" fn format_supported(_this: usize, format: u32) -> i32 {
    pixel_bytes(format).is_some() as i32
}
/// D2D1_BUFFER_PRECISION: 8BPC_UNORM 1, 8BPC_UNORM_SRGB 2
unsafe extern "win64" fn precision_supported(_this: usize, p: u32) -> i32 {
    (p <= 2) as i32
}
/// Grenzen eines Bildes, mit `WORLD` nach der Abbildung des Ziels
unsafe extern "win64" fn image_bounds<const WORLD: bool>(this: usize, image: usize, out: *mut [f32; 4]) -> HResult {
    let mut r = match ours::<Bitmap>(image) {
        Some(b) => [0.0, 0.0, b.surface.w as f32 * 96.0 / b.dpi[0], b.surface.h as f32 * 96.0 / b.dpi[1]],
        None if ours::<Effect>(image).is_some() => {
            let dpi = state(this).dpi;
            match Ref::new(image).bounds(Scene { dpi, depth: 0 }) {
                Ok(r) => std::array::from_fn(|i| r[i] as f32 * 96.0 / dpi[i % 2]),
                Err(e) => return e,
            }
        }
        None => return E_NOTIMPL,
    };
    let s = state(this);
    if WORLD {
        r = s.place(r, &Matrix(s.d.transform));
    }
    out.write_unaligned(r);
    S_OK
}
unsafe extern "win64" fn glyph_bounds(this: usize, at: u64, run: *const u8, _mode: u32, out: *mut [f32; 4]) -> HResult {
    let Some(p) = dwrite::run_path(run) else { return E_NOTIMPL };
    let at = point(at);
    out.write_unaligned(p.map(&Matrix::shift(at.0, at.1).then(&Matrix(state(this).d.transform))).bounds(0.1));
    S_OK
}
unsafe extern "win64" fn get_device(this: usize, out: *mut u8) {
    target(this).device.put(out);
}
unsafe extern "win64" fn set_target(this: usize, image: usize) {
    let mut s = state(this);
    if !s.levels.is_empty() {
        return s.fail(UNBALANCED);
    }
    let new = Ref::new(image);
    let old = match (image, ours::<Bitmap>(image)) {
        (0, _) => {
            s.attach(None);
            std::mem::replace(&mut s.bitmap, new)
        }
        (_, Some(b)) if b.options & OPTION_TARGET != 0 => {
            s.attach(Some(b.surface.clone()));
            (s.format, s.alpha) = (b.surface.format, b.alpha);
            std::mem::replace(&mut s.bitmap, new)
        }
        (_, Some(_)) => {
            s.fail(0x8899_0024_u32 as i32); // D2DERR_INVALID_TARGET
            new
        }
        (_, None) => {
            gap("Zeichnen in eine Befehlsliste (SetTarget)");
            s.fail(E_NOTIMPL);
            new
        }
    };
    drop(s);
    drop(old);
}
unsafe extern "win64" fn get_target(this: usize, out: *mut u8) {
    state(this).bitmap.put(out);
}
unsafe extern "win64" fn set_controls(this: usize, p: *const [u32; 3]) {
    state(this).controls = p.read_unaligned();
}
unsafe extern "win64" fn get_controls(this: usize, out: *mut [u32; 3]) {
    out.write_unaligned(state(this).controls);
}
unsafe extern "win64" fn set_blend(this: usize, v: u32) {
    state(this).d.blend = v;
}
unsafe extern "win64" fn get_blend(this: usize) -> u32 {
    state(this).d.blend
}
unsafe extern "win64" fn set_unit(this: usize, v: u32) {
    state(this).d.unit = v;
}
unsafe extern "win64" fn get_unit(this: usize) -> u32 {
    state(this).d.unit
}
// Effekte merken sich keine Bilder, es gibt also nie einen veralteten Teil.
unsafe extern "win64" fn effect_invalidate(_this: usize, e: usize, _i: u32, _r: usize) -> HResult {
    ours::<Effect>(e).map_or(E_INVALIDARG, |_| S_OK)
}
unsafe extern "win64" fn effect_count(_this: usize, e: usize, n: *mut u32) -> HResult {
    if ours::<Effect>(e).is_none() || n.is_null() {
        return E_INVALIDARG;
    }
    n.write_unaligned(0);
    S_OK
}
unsafe extern "win64" fn effect_rects(_this: usize, e: usize, _r: usize, n: u32) -> HResult {
    if ours::<Effect>(e).is_none() || n != 0 {
        return E_INVALIDARG;
    }
    S_OK
}
unsafe extern "win64" fn effect_inputs(_this: usize, _e: usize, _r: usize, _d: usize, _i: usize, _n: u32) -> HResult {
    gap("Bedarf eines Effekts an seinen Eingängen (GetEffectRequiredInputRectangles)");
    E_NOTIMPL
}
