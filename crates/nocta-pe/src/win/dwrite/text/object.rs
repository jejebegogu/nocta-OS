//! IDWriteTextLayout bis IDWriteTextLayout3, das Kürzungszeichen und das Zeichnen über den
//! IDWriteTextRenderer des Programms.
//!
//! Quellen: Microsoft-Dokumentation zu IDWriteTextLayout::Draw, HitTestPoint, HitTestTextPosition,
//! HitTestTextRange, IDWriteTextRenderer, IDWritePixelSnapping, IDWriteInlineObject,
//! DWRITE_GLYPH_RUN, DWRITE_UNDERLINE, DWRITE_STRIKETHROUGH.

use super::layout::{Cluster, Item, Kind, Layout, Line, Piece};
use super::*;
use crate::win::{comrest, heap};
use crate::wow;

const ILAYOUT: Iid = guid(0x5373_7037, 0x6d14, 0x410b, 0x9bfe_0b18_2bb7_0961);
const ILAYOUT1: Iid = guid(0x9064_d822, 0x80a7, 0x465c, 0xa986_df65_f78b_8feb);
const ILAYOUT2: Iid = guid(0x1093_c18f, 0x8d5e, 0x43f0, 0xb064_0917_311b_525e);
const ILAYOUT3: Iid = guid(0x07dd_cd52, 0x020e, 0x4de8, 0xac33_6c95_3d83_f92d);
const IINLINE: Iid = guid(0x8339_fde3, 0x106f, 0x47ab, 0x8373_1c62_95eb_10b3);
pub const IRENDERER: Iid = guid(0xef8a_8135, 0x5cc6, 0x45fe, 0x8825_c5a0_724e_b819);
pub const IPIXEL_SNAPPING: Iid = guid(0xeaf3_a2da, 0xecf4, 0x4d24, 0xb644_b34f_6842_024b);

text_interface!(pub LAYOUT, [IFORMAT, ILAYOUT, ILAYOUT1, ILAYOUT2, ILAYOUT3], {
    set_max_width => b"wf",
    set_max_height => b"wf",
    span_fonts => b"wwq",
    span_family => b"wwq",
    span_weight => b"wwq",
    span_style => b"wwq",
    span_stretch => b"wwq",
    span_size => b"wfq",
    span_underline => b"wwq",
    span_strike => b"wwq",
    span_effect => b"wwq",
    span_object => b"wwq",
    span_typography => b"wwq",
    span_locale => b"wwq",
    max_width => b"w>f",
    max_height => b"w>f",
    fonts_at => b"wwww",
    family_len_at => b"wwww",
    family_at => b"wwwww",
    weight_at => b"wwww",
    style_at => b"wwww",
    stretch_at => b"wwww",
    size_at => b"wwww",
    underline_at => b"wwww",
    strike_at => b"wwww",
    effect_at => b"wwww",
    object_at => b"wwww",
    typography_at => b"wwww",
    locale_len_at => b"wwww",
    locale_at => b"wwwww",
    draw => b"wwwff",
    line_metrics => b"wwww",
    metrics => b"ww",
    overhang => b"ww",
    cluster_metrics => b"wwww",
    min_width => b"ww",
    hit_point => b"wffwww",
    hit_position => b"wwwwww",
    hit_range => b"wwwffwww",
    // IDWriteTextLayout1
    span_kerning => b"wwq",
    kerning_at => b"wwww",
    span_spacing => b"wfffq",
    spacing_at => b"wwwwww",
    // IDWriteTextLayout2
    metrics1 => b"ww",
    set_orientation => b"ww",
    get_orientation => b"w",
    set_last_wrap => b"ww",
    get_last_wrap => b"w",
    set_optical => b"ww",
    get_optical => b"w",
    set_fallback => b"ww",
    get_fallback => b"ww",
    // IDWriteTextLayout3
    invalidate => b"w",
    set_spacing1 => b"ww",
    get_spacing1 => b"ww",
    line_metrics1 => b"wwww",
});

// ---- Formatieren ----------------------------------------------------------------------------------------

unsafe extern "win64" fn set_max_width(this: usize, v: f32) -> HResult {
    check(v >= 0.0, || text(this).edit(|s| s.size[0] = v))
}
unsafe extern "win64" fn set_max_height(this: usize, v: f32) -> HResult {
    check(v >= 0.0, || text(this).edit(|s| s.size[1] = v))
}
unsafe extern "win64" fn max_width(this: usize) -> f32 {
    text(this).state().size[0]
}
unsafe extern "win64" fn max_height(this: usize) -> f32 {
    text(this).state().size[1]
}
/// DWRITE_TEXT_RANGE als Wert
unsafe fn change(this: usize, range: u64, f: impl Fn(&mut Props)) -> HResult {
    text(this).edit(|s| s.change([range as u32, (range >> 32) as u32], f))
}
unsafe fn at<T: PartialEq>(this: usize, pos: u32, range: *mut [u32; 2], f: impl Fn(&Props) -> T) -> T {
    let (v, r) = text(this).state().value(pos, f);
    put(range, r);
    v
}
/// Einfache Werte je Bereich
macro_rules! span_value {
    ($set:ident, $get:ident, $field:ident, $ok:expr) => {
        unsafe extern "win64" fn $set(this: usize, v: u32, range: u64) -> HResult {
            let ok: fn(u32) -> bool = $ok;
            check(ok(v), || change(this, range, |p| p.$field = v))
        }
        unsafe extern "win64" fn $get(this: usize, pos: u32, out: *mut u32, range: *mut [u32; 2]) -> HResult {
            put(out, at(this, pos, range, |p| p.$field));
            S_OK
        }
    };
}
macro_rules! span_flag {
    ($set:ident, $get:ident, $field:ident) => {
        unsafe extern "win64" fn $set(this: usize, v: i32, range: u64) -> HResult {
            change(this, range, |p| p.$field = v != 0)
        }
        unsafe extern "win64" fn $get(this: usize, pos: u32, out: *mut i32, range: *mut [u32; 2]) -> HResult {
            put(out, at(this, pos, range, |p| p.$field) as i32);
            S_OK
        }
    };
}
/// Objekte des Programms je Bereich; 0 nimmt sie weg
macro_rules! span_ref {
    ($set:ident, $get:ident, $field:ident) => {
        unsafe extern "win64" fn $set(this: usize, v: usize, range: u64) -> HResult {
            let r = Ref::new(v);
            change(this, range, |p| p.$field = r.clone())
        }
        unsafe extern "win64" fn $get(this: usize, pos: u32, out: *mut u8, range: *mut [u32; 2]) -> HResult {
            if out.is_null() {
                return E_POINTER;
            }
            let s = text(this).state();
            put(range, s.value(pos, |p| p.$field.ptr()).1);
            wow::put_ptr(out, 0);
            s.span_at(pos).1.props.$field.put(out);
            S_OK
        }
    };
}
macro_rules! span_name {
    ($set:ident, $len:ident, $get:ident, $field:ident) => {
        unsafe extern "win64" fn $set(this: usize, v: *const u16, range: u64) -> HResult {
            check(!v.is_null(), || {
                let v = word(v);
                change(this, range, |p| p.$field = v.clone())
            })
        }
        unsafe extern "win64" fn $len(this: usize, pos: u32, out: *mut u32, range: *mut [u32; 2]) -> HResult {
            put(out, at(this, pos, range, |p| p.$field.clone()).len() as u32);
            S_OK
        }
        unsafe extern "win64" fn $get(this: usize, pos: u32, out: *mut u16, size: u32, range: *mut [u32; 2]) -> HResult {
            put_name(&at(this, pos, range, |p| p.$field.clone()), out, size)
        }
    };
}
span_value!(span_weight, weight_at, weight, |v| (1..=999).contains(&v));
span_value!(span_style, style_at, style, |v| v <= 2);
span_value!(span_stretch, stretch_at, stretch, |v| (1..=9).contains(&v));
span_flag!(span_underline, underline_at, underline);
span_flag!(span_strike, strike_at, strike);
span_flag!(span_kerning, kerning_at, kerning);
span_ref!(span_effect, effect_at, effect);
span_ref!(span_object, object_at, object);
span_ref!(span_typography, typography_at, typography);
span_name!(span_family, family_len_at, family_at, family);
span_name!(span_locale, locale_len_at, locale_at, locale);

unsafe extern "win64" fn span_size(this: usize, v: f32, range: u64) -> HResult {
    check(fine(v), || change(this, range, |p| p.size = v))
}
unsafe extern "win64" fn size_at(this: usize, pos: u32, out: *mut f32, range: *mut [u32; 2]) -> HResult {
    put(out, at(this, pos, range, |p| p.size));
    S_OK
}
unsafe extern "win64" fn span_fonts(this: usize, fonts: usize, range: u64) -> HResult {
    let c = collection(fonts);
    change(this, range, |p| p.catalog = c.clone())
}
unsafe extern "win64" fn fonts_at(this: usize, pos: u32, out: *mut u8, range: *mut [u32; 2]) -> HResult {
    let s = text(this).state();
    put(range, s.value(pos, |p| Arc::as_ptr(&p.catalog)).1);
    crate::win::dwrite::give(out, Data::Collection(s.span_at(pos).1.props.catalog.clone()))
}
unsafe extern "win64" fn span_spacing(this: usize, lead: f32, trail: f32, least: f32, range: u64) -> HResult {
    let ok = lead.is_finite() && trail.is_finite() && least >= 0.0;
    check(ok, || change(this, range, |p| p.spacing = [lead, trail, least]))
}
unsafe extern "win64" fn spacing_at(
    this: usize,
    pos: u32,
    lead: *mut f32,
    trail: *mut f32,
    least: *mut f32,
    range: *mut [u32; 2],
) -> HResult {
    let v = at(this, pos, range, |p| p.spacing);
    put(lead, v[0]);
    put(trail, v[1]);
    put(least, v[2]);
    S_OK
}
unsafe extern "win64" fn invalidate(this: usize) -> HResult {
    text(this).edit(|_| ())
}

// ---- Maße ------------------------------------------------------------------------------------------------

/// Liste in den Puffer des Programms; die Zahl steht immer in `count`
unsafe fn put_list<T>(items: impl ExactSizeIterator<Item = T>, out: *mut T, max: u32, count: *mut u32) -> HResult {
    if count.is_null() {
        return E_POINTER;
    }
    let n = items.len();
    count.write_unaligned(n as u32);
    if out.is_null() || (max as usize) < n {
        return if n == 0 { S_OK } else { E_BUFFER };
    }
    for (i, v) in items.enumerate() {
        out.add(i).write_unaligned(v);
    }
    S_OK
}
fn line_words(l: &Line) -> [u32; 6] {
    [l.len, l.trailing, l.newline, l.height.to_bits(), l.baseline.to_bits(), l.trimmed as u32]
}
unsafe extern "win64" fn line_metrics(this: usize, out: *mut [u32; 6], max: u32, count: *mut u32) -> HResult {
    put_list(text(this).layout().lines.iter().map(line_words), out, max, count)
}
unsafe extern "win64" fn line_metrics1(this: usize, out: *mut [u32; 8], max: u32, count: *mut u32) -> HResult {
    let l = text(this).layout();
    let words = |l: &Line| {
        let [a, b, c, d, e, f] = line_words(l);
        [a, b, c, d, e, f, 0, 0]
    };
    put_list(l.lines.iter().map(words), out, max, count)
}
unsafe extern "win64" fn cluster_metrics(this: usize, out: *mut (f32, u16, u16), max: u32, count: *mut u32) -> HResult {
    let l = text(this).layout();
    let entry = |c: &Cluster| {
        let rtl = l.items[c.item].level & 1 == 1;
        let bits = [c.wrap_after, c.space, c.newline, c.hyphen, rtl];
        (c.width, c.len as u16, bits.iter().enumerate().map(|(i, &b)| (b as u16) << i).sum())
    };
    put_list(l.clusters.iter().map(entry), out, max, count)
}
/// DWRITE_TEXT_METRICS
fn text_metrics(s: &State, l: &Layout) -> [u32; 9] {
    let left = l.lines.iter().map(|l| l.x).fold(f32::MAX, f32::min);
    // Alle Zeilen sind gleich ausgerichtet, also gibt die breiteste das Maß. Aus x + Breite gerechnet
    // bliebe bei fast unbegrenztem Platz (Office fragt mit 2^30) nichts übrig, x hat dann zu wenig Stellen.
    let width = l.lines.iter().map(|l| l.width).fold(0.0, f32::max);
    let full = l.lines.iter().map(|l| l.full).fold(0.0, f32::max);
    let f = [left, l.top, width, full, l.height, s.size[0], s.size[1]].map(f32::to_bits);
    [f[0], f[1], f[2], f[3], f[4], f[5], f[6], l.depth.max(1), l.lines.len() as u32]
}
unsafe extern "win64" fn metrics(this: usize, out: *mut [u32; 9]) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    let t = text(this);
    out.write_unaligned(text_metrics(&t.state(), &t.layout()));
    S_OK
}
unsafe extern "win64" fn metrics1(this: usize, out: *mut [u32; 10]) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    let l = text(this).layout();
    metrics(this, out as *mut [u32; 9]);
    (out as *mut f32).add(9).write_unaligned(l.height);
    S_OK
}
unsafe extern "win64" fn overhang(this: usize, out: *mut [f32; 4]) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write_unaligned(text(this).layout().overhang(text(this).state().size));
    S_OK
}
unsafe extern "win64" fn min_width(this: usize, out: *mut f32) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write_unaligned(text(this).layout().min_width());
    S_OK
}

// ---- Treffer ------------------------------------------------------------------------------------------------

/// DWRITE_HIT_TEST_METRICS
type Hit = [u32; 9];
fn hit(l: &Layout, c: &Cluster) -> Hit {
    let line = &l.lines[c.line];
    let is_text = !matches!(l.items[c.item].kind, Kind::Object { .. });
    let f = [c.x, line.top, c.width, line.height].map(f32::to_bits);
    [c.start, c.len, f[0], f[1], f[2], f[3], c.level as u32, is_text as u32, c.hidden as u32]
}
/// Leere Stelle am Ende einer Zeile, etwa hinter dem letzten Absatzzeichen
fn hit_end(line: &Line, x: f32) -> Hit {
    let f = [x, line.top, 0.0, line.height].map(f32::to_bits);
    [line.start + line.len, 0, f[0], f[1], f[2], f[3], 0, 0, 0]
}
/// Kante einer Einheit in Schreibrichtung
fn edge(c: &Cluster, trailing: bool) -> f32 {
    if trailing == (c.level & 1 == 1) {
        c.x
    } else {
        c.x + c.width
    }
}

unsafe extern "win64" fn hit_point(this: usize, x: f32, y: f32, trailing: *mut i32, inside: *mut i32, out: *mut Hit) -> HResult {
    if trailing.is_null() || inside.is_null() || out.is_null() {
        return E_POINTER;
    }
    let l = text(this).layout();
    let line = l.line_at(y);
    let mine = l.clusters[line.clusters.clone()].iter().filter(|c| !c.hidden && !c.newline);
    let near = mine.min_by(|a, b| {
        let far = |c: &Cluster| (c.x - x).max(x - c.x - c.width).max(0.0);
        far(a).total_cmp(&far(b))
    });
    let Some(c) = near else {
        put(trailing, 0);
        put(inside, 0);
        put(out, hit_end(&Line { len: 0, start: line.start, top: line.top, height: line.height, ..Line::default() }, line.x));
        return S_OK;
    };
    put(trailing, ((x >= c.x + c.width / 2.0) != (c.level & 1 == 1)) as i32);
    put(inside, (x >= c.x && x < c.x + c.width && y >= line.top && y < line.top + line.height) as i32);
    put(out, hit(&l, c));
    S_OK
}
unsafe extern "win64" fn hit_position(this: usize, pos: u32, trailing: i32, x: *mut f32, y: *mut f32, out: *mut Hit) -> HResult {
    if x.is_null() || y.is_null() || out.is_null() {
        return E_POINTER;
    }
    let l = text(this).layout();
    let i = l.clusters.partition_point(|c| c.start + c.len <= pos);
    let (px, line, h) = match l.clusters.get(i) {
        Some(c) => (edge(c, trailing != 0), &l.lines[c.line], hit(&l, c)),
        None => {
            // Hinter dem Text: Ende der letzten Einheit, nach einem Absatzzeichen der Anfang der Zeile
            let line = &l.lines[l.lines.len() - 1];
            let px = l.clusters.last().filter(|_| !line.clusters.is_empty()).map_or(line.x, |c| edge(c, true));
            (px, line, hit_end(line, px))
        }
    };
    put(x, px);
    put(y, line.top);
    put(out, h);
    S_OK
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn hit_range(this: usize, pos: u32, len: u32, dx: f32, dy: f32, out: *mut Hit, max: u32, count: *mut u32) -> HResult {
    let l = text(this).layout();
    let end = pos.saturating_add(len);
    let mut v: Vec<([f32; 4], Hit)> = Vec::new();
    let mut last: Option<(usize, u8)> = None;
    for c in l.clusters.iter().filter(|c| c.start < end && c.start + c.len > pos && !c.hidden) {
        let h = hit(&l, c);
        match v.last_mut().filter(|_| last == Some((c.line, c.level)) && h[7] == 1) {
            // Benachbarte Einheiten gleicher Richtung zu einem Kasten
            Some((r, first)) if first[7] == 1 => {
                (r[0], r[1]) = (r[0].min(c.x), r[1].max(c.x + c.width));
                first[1] += c.len;
            }
            _ => v.push(([c.x, c.x + c.width, l.lines[c.line].top, l.lines[c.line].height], h)),
        }
        last = Some((c.line, c.level));
    }
    if v.is_empty() {
        let mut h: Hit = [0; 9];
        let (mut x, mut y) = (0.0, 0.0);
        hit_position(this, pos, 0, &mut x, &mut y, &mut h);
        v.push(([x, x, y, f32::from_bits(h[5])], [pos, 0, 0, 0, 0, 0, h[6], 0, 0]));
    }
    let hits = v.into_iter().map(|(r, mut h)| {
        let f = [r[0] + dx, r[2] + dy, r[1] - r[0], r[3]].map(f32::to_bits);
        h[2..6].copy_from_slice(&f);
        h
    });
    put_list(hits, out, max, count)
}

// ---- Zeichnen ---------------------------------------------------------------------------------------------

/// Methode (this, Kontext, x, y, …) eines IDWriteTextRenderer rufen. Die beiden Gleitkommazahlen stehen bei
/// 64 Bit in eigenen Registern, deshalb reicht `call_app` nicht.
unsafe fn render(obj: usize, slot: usize, ctx: usize, x: f32, y: f32, rest: &[usize]) -> HResult {
    let f = wow::get_ptr((wow::get_ptr(obj as *const u8) + slot * wow::ptr_size()) as *const u8);
    if wow::active() {
        let mut a = vec![obj, ctx, x.to_bits() as usize, y.to_bits() as usize];
        a.extend(rest);
        return wow::call_app(f, &a) as i32;
    }
    match *rest {
        [a, b] => {
            type F = extern "win64" fn(usize, usize, f32, f32, usize, usize) -> i32;
            std::mem::transmute::<usize, F>(f)(obj, ctx, x, y, a, b)
        }
        [a, b, c, d] => {
            type F = extern "win64" fn(usize, usize, f32, f32, usize, usize, usize, usize) -> i32;
            std::mem::transmute::<usize, F>(f)(obj, ctx, x, y, a, b, c, d)
        }
        _ => unreachable!("Der Zeichner hat zwei oder vier weitere Argumente"),
    }
}
/// IDWriteInlineObject::Draw(Kontext, Zeichner, x, y, seitlich, rechtsläufig, Wirkung)
pub unsafe fn inline_draw(obj: usize, ctx: usize, renderer: usize, x: f32, y: f32, rest: [usize; 3]) -> HResult {
    let f = wow::get_ptr((wow::get_ptr(obj as *const u8) + 3 * wow::ptr_size()) as *const u8);
    let [a, b, c] = rest;
    if wow::active() {
        return wow::call_app(f, &[obj, ctx, renderer, x.to_bits() as usize, y.to_bits() as usize, a, b, c]) as i32;
    }
    type F = extern "win64" fn(usize, usize, usize, f32, f32, usize, usize, usize) -> i32;
    std::mem::transmute::<usize, F>(f)(obj, ctx, renderer, x, y, a, b, c)
}
/// Breite, Höhe und Grundlinie eines eingebetteten Objekts (IDWriteInlineObject::GetMetrics)
pub unsafe fn inline_metrics(obj: &Ref) -> [f32; 3] {
    let b = Block::new(16);
    comrest::method(obj.ptr(), 4, &[b.0 as usize]);
    (b.0 as *const [f32; 3]).read_unaligned()
}

/// Genullter Speicher, den auch 32-Bit-Programme erreichen
struct Block(*mut u8);
impl Block {
    fn new(n: usize) -> Block {
        // SAFETY: eben mit `n` Bytes angelegt
        unsafe {
            let p = heap::malloc(n.max(1));
            std::ptr::write_bytes(p, 0, n);
            Block(p)
        }
    }
    fn from<T: Copy>(v: &[T]) -> Block {
        let b = Block::new(std::mem::size_of_val(v));
        // SAFETY: genau so groß wie `v`
        unsafe { std::ptr::copy_nonoverlapping(v.as_ptr() as *const u8, b.0, std::mem::size_of_val(v)) };
        b
    }
}
impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: in `new` angelegt, nur hier freigegeben
        unsafe { heap::free(self.0) };
    }
}

/// Grundlinie auf ganze Bildpunkte legen, wenn der Zeichner das nicht abbestellt (IDWritePixelSnapping)
unsafe fn snapping(renderer: usize, ctx: usize) -> impl Fn(f32) -> f32 {
    let b = Block::new(32);
    let word = |i: usize| b.0.add(4 * i);
    let ask = |slot: usize| comrest::method(renderer, slot, &[ctx, b.0 as usize]) as i32 >= 0;
    let off = !ask(3) || (word(0) as *const i32).read_unaligned() != 0;
    let mut grid = None;
    if !off && ask(4) {
        let m = (b.0 as *const [f32; 6]).read_unaligned();
        if ask(5) {
            let scale = (b.0 as *const f32).read_unaligned();
            // Gedrehter Text hat kein Raster
            grid = Some((m[3] * scale, m[5] * scale)).filter(|g| m[1] == 0.0 && m[2] == 0.0 && g.0 != 0.0);
        }
    }
    move |y| grid.map_or(y, |(k, d)| ((y * k + d).round() - d) / k)
}

/// Einen Satz zeichnen (IDWriteTextLayout::Draw), `false` bei einem fremden Objekt
pub unsafe fn draw_layout(layout: usize, ctx: usize, renderer: usize, x: f32, y: f32) -> bool {
    let Some(t) = ours::<Text>(layout).filter(|t| t.is_layout) else { return false };
    paint(t, ctx, renderer, x, y, 0) >= 0
}
/// Größe des Kastens, in den ein Satz gelegt ist
pub unsafe fn size_of(layout: usize) -> Option<[f32; 2]> {
    ours::<Text>(layout).map(|t| t.state().size)
}
/// Satz ohne den Umweg über die Fabrik, für ID2D1RenderTarget::DrawText
pub unsafe fn layout_for(s: *const u16, n: u32, format: usize, size: [f32; 2]) -> Option<Ref> {
    Some(Ref::adopt(new(compose(text_of(s, n), format, size.map(|v| v.max(0.0)), None)?)))
}
unsafe extern "win64" fn draw(this: usize, ctx: usize, renderer: usize, x: f32, y: f32) -> HResult {
    if renderer == 0 {
        return E_INVALIDARG;
    }
    paint(text(this), ctx, renderer, x, y, 0)
}
/// `effect`: Zeichenwirkung für Text ohne eigene
unsafe fn paint(t: &Text, ctx: usize, renderer: usize, x: f32, y: f32, effect: usize) -> HResult {
    let (s, l) = (t.state(), t.layout());
    let snap = snapping(renderer, ctx);
    for line in &l.lines {
        let base = snap(y + line.top + line.baseline);
        for p in &line.pieces {
            let r = match p.item {
                Some(i) => piece(&s, &l, p, &l.items[i], ctx, renderer, x + p.x, base, effect),
                None => render(renderer, 9, ctx, x + p.x, base - l.sign[2], &[s.para.sign.ptr(), 0, 0, effect]),
            };
            if r < 0 {
                return r;
            }
        }
    }
    S_OK
}
#[allow(clippy::too_many_arguments)]
unsafe fn piece(s: &State, l: &Layout, p: &Piece, item: &Item, ctx: usize, renderer: usize, x: f32, base: f32, effect: usize) -> HResult {
    let props = &item.props;
    let rtl = p.level & 1 == 1;
    let effect = if props.effect.ptr() != 0 { props.effect.ptr() } else { effect };
    let (font, glyphs) = match &item.kind {
        Kind::Object { object } if object.ptr() != 0 => {
            return render(renderer, 9, ctx, x, base - item.extent[0], &[object.ptr(), 0, rtl as usize, effect]);
        }
        Kind::Text { font, glyphs } => (font, glyphs),
        _ => return S_OK,
    };
    let clusters = &l.clusters[p.clusters.clone()];
    let (Some(first), Some(last)) = (clusters.first(), clusters.last()) else { return S_OK };
    let (from, to) = (first.start, last.start + last.len);
    let (mut ids, mut advances, mut offsets) = (Vec::new(), Vec::new(), Vec::new());
    let mut map = vec![0u16; (to - from) as usize];
    for c in clusters {
        map[(c.start - from) as usize..(c.start + c.len - from) as usize].fill(ids.len() as u16);
        let mut width = 0.0;
        for g in &glyphs[c.glyphs.clone()] {
            ids.push(g.id);
            advances.push(g.advance);
            offsets.push([g.along, g.up]);
            width += g.advance;
        }
        // Blocksatz verbreitert Leerstellen
        if let Some(a) = advances.last_mut() {
            *a += c.width - width;
        }
    }
    let face = Ref::adopt(font.object());
    let (ids_at, advances_at, offsets_at) = (Block::from(&ids), Block::from(&advances), Block::from(&offsets));
    let ps = wow::ptr_size();
    // DWRITE_GLYPH_RUN: fontFace, fontEmSize, glyphCount, glyphIndices, glyphAdvances, glyphOffsets,
    // isSideways, bidiLevel
    let run = Block::new(16 + 4 * ps);
    wow::put_ptr(run.0, face.ptr());
    (run.0.add(ps) as *mut f32).write_unaligned(props.size);
    (run.0.add(ps + 4) as *mut u32).write_unaligned(ids.len() as u32);
    for (i, b) in [&ids_at, &advances_at, &offsets_at].iter().enumerate() {
        wow::put_ptr(run.0.add(ps + 8 + i * ps), b.0 as usize);
    }
    (run.0.add(12 + 4 * ps) as *mut u32).write_unaligned(p.level as u32);
    // DWRITE_GLYPH_RUN_DESCRIPTION: localeName, string, stringLength, clusterMap, textPosition
    let locale = Block::from(&props.locale.iter().copied().chain([0]).collect::<Vec<u16>>());
    let (string, map) = (Block::from(&s.text[from as usize..to as usize]), Block::from(&map));
    let about = Block::new(5 * ps);
    wow::put_ptr(about.0, locale.0 as usize);
    wow::put_ptr(about.0.add(ps), string.0 as usize);
    (about.0.add(2 * ps) as *mut u32).write_unaligned(to - from);
    wow::put_ptr(about.0.add(3 * ps), map.0 as usize);
    (about.0.add(4 * ps) as *mut u32).write_unaligned(from);
    // DWRITE_MEASURING_MODE: NATURAL 0, GDI_CLASSIC 1, GDI_NATURAL 2
    let measuring = s.grid.map_or(0, |(_, natural)| 1 + natural as usize);
    let origin = if rtl { x + p.width } else { x };
    let r = render(renderer, 6, ctx, origin, base, &[measuring, run.0 as usize, about.0 as usize, effect]);
    if r < 0 || !(props.underline || props.strike) {
        return r;
    }
    let width: f32 = {
        let line = &l.lines[first.line];
        // Leerraum am Zeilenende bekommt keinen Strich
        let end = line.start + line.len - line.trailing;
        clusters.iter().filter(|c| c.start < end).map(|c| c.width).sum()
    };
    let left = if rtl { x + p.width - width } else { x };
    let [under, strike] = font.rules().map(|r| r.map(|v| v * props.size));
    let rule = Block::new(24 + 2 * ps);
    let float = |i: usize, v: f32| (rule.0.add(4 * i) as *mut f32).write_unaligned(v);
    for (on, slot, [at, thick]) in [(props.underline, 7, under), (props.strike, 8, strike)] {
        if !on || width <= 0.0 {
            continue;
        }
        float(0, width);
        float(1, thick);
        float(2, -at);
        // DWRITE_UNDERLINE hat dahinter runHeight; dann Leserichtung, Zeilenrichtung, localeName, Messart
        let words = if slot == 7 {
            float(3, item.extent[0] + item.extent[1]);
            4
        } else {
            3
        };
        (rule.0.add(4 * words) as *mut [u32; 2]).write_unaligned([0, 0]);
        let name = (4 * (words + 2)).next_multiple_of(ps);
        wow::put_ptr(rule.0.add(name), locale.0 as usize);
        (rule.0.add(name + ps) as *mut u32).write_unaligned(measuring as u32);
        let r = render(renderer, slot, ctx, left, base, &[rule.0 as usize, effect]);
        if r < 0 {
            return r;
        }
    }
    S_OK
}

// ---- Kürzungszeichen -----------------------------------------------------------------------------------------

/// Auslassungspunkte in einer Formatierung (CreateEllipsisTrimmingSign)
pub struct Sign(pub Text);
interface!(SIGN, [IINLINE], {
    sign_draw => b"wwwffwww",
    sign_metrics => b"ww",
    sign_overhang => b"ww",
    sign_breaks => b"www",
});
impl Class for Sign {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&SIGN] }
    }
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn sign_draw(
    this: usize,
    ctx: usize,
    renderer: usize,
    x: f32,
    y: f32,
    _sideways: i32,
    _rtl: i32,
    effect: usize,
) -> HResult {
    if renderer == 0 {
        return E_INVALIDARG;
    }
    paint(&data::<Sign>(this).0, ctx, renderer, x, y, effect)
}
/// DWRITE_INLINE_OBJECT_METRICS: Breite, Höhe, Grundlinie, seitlich erlaubt
unsafe extern "win64" fn sign_metrics(this: usize, out: *mut [f32; 4]) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    let l = data::<Sign>(this).0.layout();
    out.write_unaligned([l.lines[0].width, l.lines[0].height, l.lines[0].baseline, 0.0]);
    S_OK
}
unsafe extern "win64" fn sign_overhang(_this: usize, out: *mut [f32; 4]) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write_unaligned([0.0; 4]);
    S_OK
}
/// DWRITE_BREAK_CONDITION_NEUTRAL auf beiden Seiten
unsafe extern "win64" fn sign_breaks(_this: usize, before: *mut u32, after: *mut u32) -> HResult {
    put(before, 0);
    put(after, 0);
    S_OK
}
