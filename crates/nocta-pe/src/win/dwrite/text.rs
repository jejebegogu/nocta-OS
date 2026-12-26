#![allow(non_snake_case)]
//! Textsatz: IDWriteTextFormat, IDWriteTextLayout, IDWriteTypography, Kürzungszeichen und
//! IDWriteTextAnalyzer.
//!
//! Quellen: Microsoft-Dokumentation dieser Schnittstellen; Reihenfolge der Methoden und
//! Schnittstellenkennungen aus den Windows-Metadaten von Microsoft.
//! Grenzen (KI-PE-054): kein senkrechter Satz, keine Trennung, keine Ziffernersetzung, eigene
//! Ersatzschriften (IDWriteFontFallback) werden gemerkt, aber nicht befragt.

mod analyzer;
mod layout;
mod object;
mod shape;

pub(super) use analyzer::create_analyzer;
pub use object::{draw_layout, inline_draw, layout_for, size_of, IPIXEL_SNAPPING, IRENDERER};

use super::{catalog, missing, Catalog, Data, E_BUFFER};
use crate::win::gfx::com::*;
use layout::Layout;
use shape::{text_of, word, Wish};
use std::sync::{Arc, Mutex};

const IFORMAT: Iid = guid(0x9c90_6818, 0x31d7, 0x4fd3, 0xa151_7c5e_225d_b55a);
const IFORMAT1: Iid = guid(0x5f17_4b49, 0x0d8b, 0x4cfb, 0x8bca_f1cc_e9d0_6c67);
const IFORMAT2: Iid = guid(0xf67e_0edd, 0x9e3d, 0x4ecc, 0x8c32_4183_253d_fe70);
const ITYPOGRAPHY: Iid = guid(0x55f1_112b, 0x1dc2, 0x4b3c, 0x9541_f468_94ed_85b6);

// ---- Inhalt ---------------------------------------------------------------------------------------

/// Formatierung einzelner Zeichen
#[derive(Clone)]
pub struct Props {
    catalog: Arc<Catalog>,
    family: Vec<u16>,
    locale: Vec<u16>,
    weight: u32,
    style: u32,
    stretch: u32,
    size: f32,
    underline: bool,
    strike: bool,
    kerning: bool,
    /// Davor, dahinter, Mindestbreite
    spacing: [f32; 3],
    effect: Ref,
    object: Ref,
    typography: Ref,
}
impl Props {
    fn family_name(&self) -> String {
        String::from_utf16_lossy(&self.family)
    }
    /// Gewünschte OpenType-Merkmale
    fn wishes(&self) -> Vec<Wish> {
        // SAFETY: `typography` hält das Objekt
        let own = unsafe { ours::<Typography>(self.typography.ptr()) };
        let mut v: Vec<Wish> = own.map_or(Vec::new(), |t| t.0.lock().unwrap().iter().map(|f| (f[0], f[1], 0..u32::MAX)).collect());
        if !self.kerning {
            v.push((u32::from_le_bytes(*b"kern"), 0, 0..u32::MAX));
        }
        v
    }
}
/// Bereich gleicher Formatierung; er beginnt, wo der vorige endet
#[derive(Clone)]
struct Span {
    end: u32,
    props: Arc<Props>,
}
/// DWRITE_LINE_SPACING
#[derive(Clone, Copy)]
struct Laying {
    method: u32,
    height: f32,
    baseline: f32,
    before: f32,
    gap: u32,
}
/// Formatierung des Absatzes
#[derive(Clone)]
struct Para {
    align: u32,
    paragraph: u32,
    wrapping: u32,
    reading: u32,
    /// 0: noch nie gesetzt, dann gilt die Vorgabe
    tab: f32,
    /// DWRITE_TRIMMING: Einheit, Trenner, Zahl der Trenner
    trimming: [u32; 3],
    sign: Ref,
    laying: Laying,
    orientation: u32,
    last_wrap: bool,
    optical: u32,
    fallback: Ref,
}
#[derive(Clone)]
struct State {
    base: Arc<Props>,
    para: Para,
    text: Arc<[u16]>,
    spans: Vec<Span>,
    size: [f32; 2],
    /// Satz auf ganze Bildpunkte (CreateGdiCompatibleTextLayout): Bildpunkte je Einheit, natürliche Breiten
    grid: Option<(f32, bool)>,
}
impl State {
    fn span_at(&self, at: u32) -> (usize, &Span) {
        let i = self.spans.partition_point(|s| s.end <= at).min(self.spans.len() - 1);
        (i, &self.spans[i])
    }
    /// Formatierung in einem Bereich ändern
    fn change(&mut self, [start, len]: [u32; 2], f: impl Fn(&mut Props)) {
        let end = start.saturating_add(len);
        let mut out: Vec<Span> = Vec::new();
        let mut from = 0;
        for s in &self.spans {
            for (a, b, inside) in [(from, s.end.min(start), false), (from.max(start), s.end.min(end), true), (from.max(end), s.end, false)]
            {
                if a >= b {
                    continue;
                }
                let mut props = s.props.clone();
                if inside {
                    f(Arc::make_mut(&mut props));
                }
                out.push(Span { end: b, props });
            }
            from = s.end;
        }
        self.spans = out;
    }
    /// Wert an einer Stelle und der Bereich, in dem er gleich bleibt
    fn value<T: PartialEq>(&self, at: u32, f: impl Fn(&Props) -> T) -> (T, [u32; 2]) {
        let (i, _) = self.span_at(at);
        let v = f(&self.spans[i].props);
        let (mut a, mut b) = (i, i);
        while a > 0 && f(&self.spans[a - 1].props) == v {
            a -= 1;
        }
        while b + 1 < self.spans.len() && f(&self.spans[b + 1].props) == v {
            b += 1;
        }
        let start = if a == 0 { 0 } else { self.spans[a - 1].end };
        (v, [start, self.spans[b].end - start])
    }
}

/// IDWriteTextFormat oder, mit Text, IDWriteTextLayout
pub struct Text {
    state: Mutex<Arc<State>>,
    /// Ergebnis des Satzes, bis sich etwas ändert
    done: Mutex<Option<Arc<Layout>>>,
    is_layout: bool,
}
impl Class for Text {
    fn interfaces(&self) -> &'static [&'static Interface] {
        if self.is_layout {
            const { &[&object::LAYOUT, &FORMAT] }
        } else {
            const { &[&FORMAT] }
        }
    }
}
impl Text {
    fn new(state: State, is_layout: bool) -> Text {
        Text { state: Mutex::new(Arc::new(state)), done: Mutex::new(None), is_layout }
    }
    fn state(&self) -> Arc<State> {
        self.state.lock().unwrap().clone()
    }
    /// Ändern ohne Sperre: Verweise auf Objekte des Programms werden dabei gezählt.
    fn edit(&self, f: impl FnOnce(&mut State)) -> HResult {
        let mut new = self.state();
        f(Arc::make_mut(&mut new));
        let old = std::mem::replace(&mut *self.state.lock().unwrap(), new);
        let done = self.done.lock().unwrap().take();
        drop((old, done));
        S_OK
    }
    fn layout(&self) -> Arc<Layout> {
        if let Some(l) = &*self.done.lock().unwrap() {
            return l.clone();
        }
        // SAFETY: Der Zustand hält alle Objekte, die der Satz befragt
        let l = Arc::new(unsafe { Layout::new(&self.state()) });
        *self.done.lock().unwrap() = Some(l.clone());
        l
    }
}
unsafe fn text<'a>(this: usize) -> &'a Text {
    data(this)
}
fn check(ok: bool, f: impl FnOnce() -> HResult) -> HResult {
    if ok {
        f()
    } else {
        E_INVALIDARG
    }
}
unsafe fn put<T>(out: *mut T, v: T) {
    if !out.is_null() {
        out.write_unaligned(v);
    }
}
/// Text samt Nullzeichen in den Puffer des Programms
unsafe fn put_name(s: &[u16], out: *mut u16, size: u32) -> HResult {
    if out.is_null() || size as usize <= s.len() {
        return E_BUFFER;
    }
    for (i, c) in s.iter().chain([&0]).enumerate() {
        out.add(i).write_unaligned(*c);
    }
    S_OK
}
/// Sammlung hinter einem IDWriteFontCollection; ohne eine gilt die des Systems
unsafe fn collection(p: usize) -> Arc<Catalog> {
    match super::ours(p) {
        Some(Data::Collection(c)) => c.clone(),
        _ => catalog().clone(),
    }
}

// ---- Fabrik ---------------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub(super) unsafe extern "win64" fn create_format(
    _this: usize,
    family: *const u16,
    fonts: usize,
    weight: u32,
    style: u32,
    stretch: u32,
    size: f32,
    locale: *const u16,
    out: *mut u8,
) -> HResult {
    if family.is_null() || locale.is_null() || !fine(size) || !(1..=999).contains(&weight) || style > 2 || stretch > 9 {
        return fail(out, E_INVALIDARG);
    }
    let props = Arc::new(Props {
        catalog: collection(fonts),
        family: word(family),
        locale: word(locale),
        weight,
        style,
        stretch: if stretch == 0 { 5 } else { stretch },
        size,
        underline: false,
        strike: false,
        kerning: true,
        spacing: [0.0; 3],
        effect: Ref::NONE,
        object: Ref::NONE,
        typography: Ref::NONE,
    });
    let para = Para {
        align: 0,
        paragraph: 0,
        wrapping: 0,
        reading: 0,
        tab: 0.0,
        trimming: [0; 3],
        sign: Ref::NONE,
        laying: Laying { method: 0, height: 0.0, baseline: 0.0, before: 0.0, gap: 0 },
        orientation: 0,
        last_wrap: true,
        optical: 0,
        fallback: Ref::NONE,
    };
    let spans = vec![Span { end: u32::MAX, props: props.clone() }];
    give(out, Text::new(State { base: props, para, text: Arc::new([]), spans, size: [0.0; 2], grid: None }, false))
}
/// Schriftgröße: endlich und größer als null
fn fine(size: f32) -> bool {
    size.is_finite() && size > 0.0
}
/// Neuer Satz in der Formatierung eines IDWriteTextFormat
unsafe fn compose(text: Vec<u16>, format: usize, size: [f32; 2], grid: Option<(f32, bool)>) -> Option<Text> {
    let from = ours::<Text>(format)?.state();
    if size.iter().any(|v| v.is_nan() || *v < 0.0) {
        return None;
    }
    let spans = vec![Span { end: u32::MAX, props: from.base.clone() }];
    Some(Text::new(State { text: text.into(), spans, size, grid, ..(*from).clone() }, true))
}
pub(super) unsafe extern "win64" fn create_layout(
    _this: usize,
    s: *const u16,
    n: u32,
    format: usize,
    width: f32,
    height: f32,
    out: *mut u8,
) -> HResult {
    if s.is_null() && n > 0 {
        return fail(out, E_INVALIDARG);
    }
    match compose(text_of(s, n), format, [width, height], None) {
        Some(t) => give(out, t),
        None => fail(out, E_INVALIDARG),
    }
}
#[allow(clippy::too_many_arguments)]
pub(super) unsafe extern "win64" fn create_gdi_layout(
    _this: usize,
    s: *const u16,
    n: u32,
    format: usize,
    width: f32,
    height: f32,
    scale: f32,
    _matrix: usize,
    natural: i32,
    out: *mut u8,
) -> HResult {
    if (s.is_null() && n > 0) || !fine(scale) {
        return fail(out, E_INVALIDARG);
    }
    match compose(text_of(s, n), format, [width, height], Some((scale, natural != 0))) {
        Some(t) => give(out, t),
        None => fail(out, E_INVALIDARG),
    }
}
pub(super) unsafe extern "win64" fn create_sign(_this: usize, format: usize, out: *mut u8) -> HResult {
    match compose(vec![0x2026], format, [0.0; 2], None) {
        Some(t) => {
            // Das Zeichen selbst wird weder umbrochen noch ausgerichtet oder gekürzt
            t.edit(|s| {
                (s.para.wrapping, s.para.align, s.para.paragraph, s.para.reading) = (1, 0, 0, 0);
                (s.para.trimming, s.para.sign) = ([0; 3], Ref::NONE);
            });
            give(out, object::Sign(t))
        }
        None => fail(out, E_INVALIDARG),
    }
}
pub(super) unsafe extern "win64" fn create_typography(_this: usize, out: *mut u8) -> HResult {
    give(out, Typography(Mutex::default()))
}

// ---- IDWriteTypography ------------------------------------------------------------------------------

/// Merkmale: Kennung und Wert
pub struct Typography(Mutex<Vec<[u32; 2]>>);
interface!(TYPOGRAPHY, [ITYPOGRAPHY], {
    add_feature => b"wq",
    feature_count => b"w",
    get_feature => b"www",
});
impl Class for Typography {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&TYPOGRAPHY] }
    }
}
unsafe extern "win64" fn add_feature(this: usize, f: u64) -> HResult {
    data::<Typography>(this).0.lock().unwrap().push([f as u32, (f >> 32) as u32]);
    S_OK
}
unsafe extern "win64" fn feature_count(this: usize) -> u32 {
    data::<Typography>(this).0.lock().unwrap().len() as u32
}
unsafe extern "win64" fn get_feature(this: usize, i: u32, out: *mut [u32; 2]) -> HResult {
    match data::<Typography>(this).0.lock().unwrap().get(i as usize) {
        Some(f) if !out.is_null() => {
            out.write_unaligned(*f);
            S_OK
        }
        _ => E_INVALIDARG,
    }
}

// ---- IDWriteTextFormat --------------------------------------------------------------------------------

/// Schnittstelle, die mit den Methoden von IDWriteTextFormat beginnt
macro_rules! text_interface {
    ($vis:vis $name:ident, $iids:tt, { $($f:expr => $a:literal),* $(,)? }) => {
        interface!($vis $name, $iids, {
            $crate::win::dwrite::text::set_align => b"ww",
            $crate::win::dwrite::text::set_paragraph => b"ww",
            $crate::win::dwrite::text::set_wrapping => b"ww",
            $crate::win::dwrite::text::set_reading => b"ww",
            $crate::win::dwrite::text::set_flow => b"ww",
            $crate::win::dwrite::text::set_tab => b"wf",
            $crate::win::dwrite::text::set_trimming => b"www",
            $crate::win::dwrite::text::set_spacing => b"wwff",
            $crate::win::dwrite::text::get_align => b"w",
            $crate::win::dwrite::text::get_paragraph => b"w",
            $crate::win::dwrite::text::get_wrapping => b"w",
            $crate::win::dwrite::text::get_reading => b"w",
            $crate::win::dwrite::text::get_flow => b"w",
            $crate::win::dwrite::text::get_tab => b"w>f",
            $crate::win::dwrite::text::get_trimming => b"www",
            $crate::win::dwrite::text::get_spacing => b"wwww",
            $crate::win::dwrite::text::get_fonts => b"ww",
            $crate::win::dwrite::text::get_family_len => b"w",
            $crate::win::dwrite::text::get_family_name => b"www",
            $crate::win::dwrite::text::get_weight => b"w",
            $crate::win::dwrite::text::get_style => b"w",
            $crate::win::dwrite::text::get_stretch => b"w",
            $crate::win::dwrite::text::get_size => b"w>f",
            $crate::win::dwrite::text::get_locale_len => b"w",
            $crate::win::dwrite::text::get_locale_name => b"www",
            $($f => $a,)*
        });
    };
}
use text_interface;

text_interface!(FORMAT, [IFORMAT, IFORMAT1, IFORMAT2], {
    set_orientation => b"ww",
    get_orientation => b"w",
    set_last_wrap => b"ww",
    get_last_wrap => b"w",
    set_optical => b"ww",
    get_optical => b"w",
    set_fallback => b"ww",
    get_fallback => b"ww",
    set_spacing1 => b"ww",
    get_spacing1 => b"ww",
});

/// Aufzählungswerte des Absatzes: setzen, wenn gültig, und lesen
macro_rules! choice {
    ($set:ident, $get:ident, $field:ident, $max:literal) => {
        unsafe extern "win64" fn $set(this: usize, v: u32) -> HResult {
            check(v <= $max, || text(this).edit(|s| s.para.$field = v))
        }
        unsafe extern "win64" fn $get(this: usize) -> u32 {
            text(this).state().para.$field
        }
    };
}
choice!(set_align, get_align, align, 3);
choice!(set_paragraph, get_paragraph, paragraph, 2);
choice!(set_wrapping, get_wrapping, wrapping, 4);
choice!(set_orientation, get_orientation, orientation, 1);
choice!(set_optical, get_optical, optical, 1);

/// DWRITE_READING_DIRECTION: waagerecht 0 und 1, senkrecht (2, 3) gibt es nicht
unsafe extern "win64" fn set_reading(this: usize, v: u32) -> HResult {
    if matches!(v, 2 | 3) {
        return missing();
    }
    check(v < 2, || text(this).edit(|s| s.para.reading = v))
}
unsafe extern "win64" fn get_reading(this: usize) -> u32 {
    text(this).state().para.reading
}
/// DWRITE_FLOW_DIRECTION: nur von oben nach unten (0)
unsafe extern "win64" fn set_flow(_this: usize, v: u32) -> HResult {
    match v {
        0 => S_OK,
        1..=3 => missing(),
        _ => E_INVALIDARG,
    }
}
extern "win64" fn get_flow(_this: usize) -> u32 {
    0
}
unsafe extern "win64" fn set_tab(this: usize, v: f32) -> HResult {
    check(fine(v), || text(this).edit(|s| s.para.tab = v))
}
unsafe extern "win64" fn get_tab(this: usize) -> f32 {
    let s = text(this).state();
    if s.para.tab > 0.0 {
        s.para.tab
    } else {
        4.0 * s.base.size
    }
}
unsafe extern "win64" fn set_trimming(this: usize, t: *const [u32; 3], sign: usize) -> HResult {
    if t.is_null() || t.read_unaligned()[0] > 2 {
        return E_INVALIDARG;
    }
    text(this).edit(|s| (s.para.trimming, s.para.sign) = (t.read_unaligned(), Ref::new(sign)))
}
unsafe extern "win64" fn get_trimming(this: usize, t: *mut [u32; 3], sign: *mut u8) -> HResult {
    let s = text(this).state();
    put(t, s.para.trimming);
    s.para.sign.put(sign);
    S_OK
}
unsafe extern "win64" fn set_spacing(this: usize, method: u32, height: f32, baseline: f32) -> HResult {
    check(method <= 2 && height >= 0.0 && baseline.is_finite(), || {
        text(this).edit(|s| s.para.laying = Laying { method, height, baseline, ..s.para.laying })
    })
}
unsafe extern "win64" fn get_spacing(this: usize, method: *mut u32, height: *mut f32, baseline: *mut f32) -> HResult {
    let l = text(this).state().para.laying;
    put(method, l.method);
    put(height, l.height);
    put(baseline, l.baseline);
    S_OK
}
/// DWRITE_LINE_SPACING: Art, Höhe, Grundlinie, Anteil davor, Zwischenraum der Schrift
unsafe extern "win64" fn set_spacing1(this: usize, l: *const [u32; 5]) -> HResult {
    if l.is_null() {
        return E_INVALIDARG;
    }
    let [method, height, baseline, before, gap] = l.read_unaligned();
    let [height, baseline, before] = [height, baseline, before].map(f32::from_bits);
    let ok = method <= 2 && height >= 0.0 && baseline.is_finite() && (0.0..=1.0).contains(&before) && gap <= 2;
    check(ok, || text(this).edit(|s| s.para.laying = Laying { method, height, baseline, before, gap }))
}
unsafe extern "win64" fn get_spacing1(this: usize, out: *mut [u32; 5]) -> HResult {
    let l = text(this).state().para.laying;
    put(out, [l.method, l.height.to_bits(), l.baseline.to_bits(), l.before.to_bits(), l.gap]);
    S_OK
}
unsafe extern "win64" fn get_fonts(this: usize, out: *mut u8) -> HResult {
    super::give(out, Data::Collection(text(this).state().base.catalog.clone()))
}
unsafe extern "win64" fn get_family_len(this: usize) -> u32 {
    text(this).state().base.family.len() as u32
}
unsafe extern "win64" fn get_family_name(this: usize, out: *mut u16, size: u32) -> HResult {
    put_name(&text(this).state().base.family, out, size)
}
unsafe extern "win64" fn get_weight(this: usize) -> u32 {
    text(this).state().base.weight
}
unsafe extern "win64" fn get_style(this: usize) -> u32 {
    text(this).state().base.style
}
unsafe extern "win64" fn get_stretch(this: usize) -> u32 {
    text(this).state().base.stretch
}
unsafe extern "win64" fn get_size(this: usize) -> f32 {
    text(this).state().base.size
}
unsafe extern "win64" fn get_locale_len(this: usize) -> u32 {
    text(this).state().base.locale.len() as u32
}
unsafe extern "win64" fn get_locale_name(this: usize, out: *mut u16, size: u32) -> HResult {
    put_name(&text(this).state().base.locale, out, size)
}
unsafe extern "win64" fn set_last_wrap(this: usize, v: i32) -> HResult {
    text(this).edit(|s| s.para.last_wrap = v != 0)
}
unsafe extern "win64" fn get_last_wrap(this: usize) -> i32 {
    text(this).state().para.last_wrap as i32
}
unsafe extern "win64" fn set_fallback(this: usize, p: usize) -> HResult {
    text(this).edit(|s| s.para.fallback = Ref::new(p))
}
unsafe extern "win64" fn get_fallback(this: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    crate::wow::put_ptr(out, 0);
    text(this).state().para.fallback.put(out);
    S_OK
}
