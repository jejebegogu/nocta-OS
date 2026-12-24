#![allow(non_snake_case)]
//! IDWriteFontFace1 bis IDWriteFontFace3 und IDWriteFontFaceReference.
//!
//! Quellen: Microsoft-Dokumentation dieser Schnittstellen; OpenType-Spezifikation (Tabellen „hhea“,
//! „kern“, „CPAL“). Alle Schriften liegen auf dem Rechner, deshalb ist hier immer alles „lokal“.
//! Senkrechte Ersatzzeichen (GSUB „vert“) gibt es nicht (KI-PE-054).

use super::*;
use crate::win::dwrite::draw::{pixel_size, to_grid};

const DWRITE_LOCALITY_LOCAL: u32 = 2;
const DWRITE_GRID_FIT_MODE_DISABLED: u32 = 1;
const DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC: u32 = 5;

fn table(f: &Face, tag: &[u8; 4]) -> Option<&'static [u8]> {
    // SAFETY: Die Tabellen liegen in der Datei, und die bleibt eingeblendet (siehe `Source::data`)
    f.raw_face().table(Tag::from_bytes(tag)).map(|t| unsafe { std::slice::from_raw_parts(t.as_ptr(), t.len()) })
}
fn be16(t: &[u8], at: usize) -> Option<u16> {
    t.get(at..at + 2).map(|b| u16::from_be_bytes([b[0], b[1]]))
}

// ---- IDWriteFontFace1 --------------------------------------------------------------------------------

/// Maße für eine Pixelgröße: die ersten 20 Byte rundet `draw::gdi_metrics`, der Rest liegt dahinter
pub(super) unsafe extern "win64" fn gdi_metrics1(
    this: usize,
    em: f32,
    pixels_per_dip: f32,
    matrix: *const [f32; 6],
    out: *mut u8,
) -> HResult {
    let (Some(f), Some(size), false) = (parsed(this), pixel_size(em, pixels_per_dip, matrix), out.is_null()) else {
        return E_INVALIDARG;
    };
    font_metrics1(this, out);
    // Bis auf designUnitsPerEm vorn und hasTypographicMetrics hinten sind alle Werte 16 Bit breit
    for i in 1..22 {
        let p = (out as *mut i16).add(i);
        p.write_unaligned(to_grid(p.read_unaligned() as i32, f.units_per_em() as f32, size) as i16);
    }
    S_OK
}
/// DWRITE_CARET_METRICS: Neigung und Versatz der Schreibmarke aus „hhea“
pub(super) unsafe extern "win64" fn caret(this: usize, out: *mut [i16; 3]) {
    let t = parsed(this).and_then(|f| table(&f, b"hhea"));
    let at = |o| t.and_then(|t| be16(t, o)).unwrap_or(0) as i16;
    let v = [at(18), at(20), at(22)];
    out.write_unaligned(if v[0] == 0 && v[1] == 0 { [1, 0, 0] } else { v });
}
unsafe fn advance(f: &Face, glyph: u16, sideways: bool) -> Option<i32> {
    let g = GlyphId(glyph);
    if g.0 >= f.number_of_glyphs() {
        return None;
    }
    let up = || f.glyph_ver_advance(g).map_or(f.ascender() as i32 - f.descender() as i32, |h| h as i32);
    Some(if sideways { up() } else { f.glyph_hor_advance(g).unwrap_or(0) as i32 })
}
pub(super) unsafe extern "win64" fn advances(this: usize, n: u32, glyphs: *const u16, out: *mut i32, sideways: i32) -> HResult {
    let Some(f) = parsed(this).filter(|_| n == 0 || !glyphs.is_null() && !out.is_null()) else { return E_INVALIDARG };
    for i in 0..n as usize {
        let Some(a) = advance(&f, glyphs.add(i).read_unaligned(), sideways != 0) else { return E_INVALIDARG };
        out.add(i).write_unaligned(a);
    }
    S_OK
}
#[allow(clippy::too_many_arguments)]
pub(super) unsafe extern "win64" fn gdi_advances(
    this: usize,
    em: f32,
    pixels_per_dip: f32,
    matrix: *const [f32; 6],
    _natural: i32,
    sideways: i32,
    n: u32,
    glyphs: *const u16,
    out: *mut i32,
) -> HResult {
    let (Some(f), Some(size)) = (parsed(this), pixel_size(em, pixels_per_dip, matrix)) else { return E_INVALIDARG };
    let r = advances(this, n, glyphs, out, sideways);
    if r < 0 {
        return r;
    }
    for i in 0..n as usize {
        let p = out.add(i);
        p.write_unaligned(to_grid(p.read_unaligned(), f.units_per_em() as f32, size));
    }
    S_OK
}
/// Korrektur zwischen zwei Zeichen aus der alten Tabelle „kern“
fn pair(f: &Face, a: u16, b: u16) -> i32 {
    let Some(k) = f.tables().kern else { return 0 };
    let plain = k.subtables.into_iter().filter(|s| s.horizontal && !s.variable && !s.has_cross_stream && !s.has_state_machine);
    plain.filter_map(|s| s.glyphs_kerning(GlyphId(a), GlyphId(b))).map(|v| v as i32).sum()
}
pub(super) unsafe extern "win64" fn kerning(this: usize, n: u32, glyphs: *const u16, out: *mut i32) -> HResult {
    let Some(f) = parsed(this).filter(|_| n == 0 || !glyphs.is_null() && !out.is_null()) else { return E_INVALIDARG };
    let at = |i: usize| glyphs.add(i).read_unaligned();
    for i in 0..n as usize {
        let v = if i + 1 < n as usize { pair(&f, at(i), at(i + 1)) } else { 0 };
        out.add(i).write_unaligned(v);
    }
    S_OK
}
pub(super) unsafe extern "win64" fn has_kerning(this: usize) -> i32 {
    parsed(this).is_some_and(|f| f.tables().kern.is_some()) as i32
}
#[allow(clippy::too_many_arguments)]
pub(super) unsafe extern "win64" fn recommended_mode1(
    _this: usize,
    _em: f32,
    _dpi_x: f32,
    _dpi_y: f32,
    _matrix: usize,
    _sideways: i32,
    _threshold: u32,
    _measuring: u32,
    mode: *mut u32,
) -> HResult {
    if mode.is_null() {
        return E_POINTER;
    }
    mode.write_unaligned(DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC);
    S_OK
}
/// Ohne senkrechte Fassungen bleiben die Zeichen, wie sie sind
pub(super) unsafe extern "win64" fn vertical_variants(_this: usize, n: u32, glyphs: *const u16, out: *mut u16) -> HResult {
    if n != 0 && (glyphs.is_null() || out.is_null()) {
        return E_INVALIDARG;
    }
    std::ptr::copy(glyphs as *const u8, out as *mut u8, 2 * n as usize);
    S_OK
}
pub(super) extern "win64" fn has_vertical_variants(_this: usize) -> i32 {
    0
}

// ---- IDWriteFontFace2 --------------------------------------------------------------------------------

/// Farbpaletten („CPAL“, Fassung 0 und der gleiche Anfang der Fassung 1)
struct Palettes {
    table: &'static [u8],
    /// Farben je Palette
    size: u32,
    count: u32,
}
unsafe fn palettes(this: usize) -> Option<Palettes> {
    let table = parsed(this).and_then(|f| table(&f, b"CPAL"))?;
    Some(Palettes { table, size: be16(table, 2)? as u32, count: be16(table, 4)? as u32 })
}
impl Palettes {
    /// Farbe als DWRITE_COLOR_F (rot, grün, blau, Deckkraft)
    fn color(&self, palette: u32, entry: u32) -> Option<[f32; 4]> {
        let start = be16(self.table, 12 + 2 * palette as usize)? as usize;
        let at = u32::from_be_bytes(self.table.get(8..12)?.try_into().ok()?) as usize;
        let c = self.table.get(at + 4 * (start + entry as usize)..)?.get(..4)?;
        Some([c[2], c[1], c[0], c[3]].map(|v| v as f32 / 255.0))
    }
}
pub(super) unsafe extern "win64" fn palette_count(this: usize) -> u32 {
    palettes(this).map_or(0, |p| p.count)
}
pub(super) unsafe extern "win64" fn palette_size(this: usize) -> u32 {
    palettes(this).map_or(0, |p| p.size)
}
pub(super) unsafe extern "win64" fn palette_entries(this: usize, palette: u32, first: u32, n: u32, out: *mut [f32; 4]) -> HResult {
    const DWRITE_E_NOCOLOR: HResult = 0x8898_500C_u32 as i32;
    let Some(p) = palettes(this).filter(|p| palette < p.count) else { return DWRITE_E_NOCOLOR };
    if out.is_null() || first.checked_add(n).is_none_or(|end| end > p.size) {
        return E_INVALIDARG;
    }
    for i in 0..n {
        let Some(c) = p.color(palette, first + i) else { return DWRITE_E_FILEFORMAT };
        out.add(i as usize).write_unaligned(c);
    }
    S_OK
}
#[allow(clippy::too_many_arguments)]
pub(super) unsafe extern "win64" fn recommended_mode2(
    this: usize,
    em: f32,
    dpi_x: f32,
    dpi_y: f32,
    matrix: usize,
    sideways: i32,
    threshold: u32,
    measuring: u32,
    _params: usize,
    mode: *mut u32,
    grid_fit: *mut u32,
) -> HResult {
    if grid_fit.is_null() {
        return E_POINTER;
    }
    grid_fit.write_unaligned(DWRITE_GRID_FIT_MODE_DISABLED);
    recommended_mode1(this, em, dpi_x, dpi_y, matrix, sideways, threshold, measuring, mode)
}

// ---- IDWriteFontFace3 --------------------------------------------------------------------------------

pub(super) unsafe extern "win64" fn reference(this: usize, out: *mut u8) -> HResult {
    let Data::Face { source, index, simulations } = data(this) else { return fail(out, E_INVALIDARG) };
    give(out, Data::Reference { source: source.clone(), index: *index, simulations: *simulations })
}
pub(super) unsafe extern "win64" fn weight(this: usize) -> u32 {
    parsed(this).map_or(400, |f| f.weight().to_number() as u32)
}
pub(super) unsafe extern "win64" fn stretch(this: usize) -> u32 {
    parsed(this).map_or(5, |f| f.width().to_number() as u32)
}
pub(super) unsafe extern "win64" fn style(this: usize) -> u32 {
    parsed(this).map_or(0, |f| style_of(&f))
}
pub(super) unsafe extern "win64" fn family_names(this: usize, out: *mut u8) -> HResult {
    give(out, Data::Strings(parsed(this).map(|f| names_with_roles(&family_names_of(&f))).unwrap_or_default()))
}
pub(super) unsafe extern "win64" fn face_names(this: usize, out: *mut u8) -> HResult {
    give(out, Data::Strings(parsed(this).map(|f| face_names_of(&f)).unwrap_or_default()))
}
pub(super) unsafe extern "win64" fn has_character(this: usize, c: u32) -> i32 {
    parsed(this).zip(char::from_u32(c)).is_some_and(|(f, c)| f.glyph_index(c).is_some()) as i32
}
pub(super) extern "win64" fn is_local(_this: usize, _what: u32) -> i32 {
    1
}
pub(super) unsafe extern "win64" fn are_local(_this: usize, _what: usize, _n: u32, _enqueue: i32, all: *mut i32) -> HResult {
    if all.is_null() {
        return E_POINTER;
    }
    all.write_unaligned(1);
    S_OK
}

// ---- IDWriteFontFaceReference ------------------------------------------------------------------------

/// IDWriteFactory3::CreateFontFaceReference mit einer Datei
pub(super) unsafe extern "win64" fn create_reference(_this: usize, file: usize, index: u32, simulations: u32, out: *mut u8) -> HResult {
    match file_source(file) {
        Ok(source) => give(out, Data::Reference { source, index, simulations }),
        Err(e) => fail(out, e),
    }
}
/// IDWriteFactory3::CreateFontFaceReference mit einem Pfad
pub(super) unsafe extern "win64" fn create_reference_path(
    _this: usize,
    path: *const u16,
    _time: usize,
    index: u32,
    simulations: u32,
    out: *mut u8,
) -> HResult {
    match fs::str_w(path).and_then(|p| paths::to_unix(&p).ok()) {
        Some(p) => give(out, Data::Reference { source: Source::Local(p), index, simulations }),
        None => fail(out, E_INVALIDARG),
    }
}
unsafe fn parts<'a>(this: usize) -> Option<(&'a Source, u32, u32)> {
    match data(this) {
        Data::Reference { source, index, simulations } => Some((source, *index, *simulations)),
        _ => None,
    }
}
pub(super) unsafe extern "win64" fn reference_face_with(this: usize, simulations: u32, out: *mut u8) -> HResult {
    let Some((source, index, _)) = parts(this) else { return fail(out, E_INVALIDARG) };
    let Some(d) = source.data() else { return fail(out, DWRITE_E_FILENOTFOUND) };
    if Face::parse(d, index).is_err() {
        return fail(out, DWRITE_E_FILEFORMAT);
    }
    give(out, Data::Face { source: source.clone(), index, simulations })
}
pub(super) unsafe extern "win64" fn reference_face(this: usize, out: *mut u8) -> HResult {
    reference_face_with(this, face_simulations(this), out)
}
pub(super) unsafe extern "win64" fn reference_equals(this: usize, other: usize) -> i32 {
    let Some(Data::Reference { source, index, simulations }) = ours(other) else { return 0 };
    (parts(this) == Some((source, *index, *simulations))) as i32
}
pub(super) unsafe extern "win64" fn reference_file(this: usize, out: *mut u8) -> HResult {
    match parts(this) {
        Some((source, ..)) => give(out, file_for(source)),
        None => fail(out, E_INVALIDARG),
    }
}
pub(super) unsafe extern "win64" fn reference_size(this: usize) -> u64 {
    parts(this).and_then(|(s, ..)| s.data()).map_or(0, |d| d.len() as u64)
}
pub(super) unsafe extern "win64" fn reference_time(this: usize, out: *mut u64) -> HResult {
    let time = match parts(this) {
        Some((Source::Local(p), ..)) => modified(p),
        // Lader von Programmen nennen die Zeit nur am Strom; ohne sie gilt 0
        Some(_) => Some(0),
        None => None,
    };
    match time {
        Some(t) if !out.is_null() => {
            out.write_unaligned(t);
            S_OK
        }
        _ => DWRITE_E_FILENOTFOUND,
    }
}
pub(super) extern "win64" fn locality(_this: usize) -> u32 {
    DWRITE_LOCALITY_LOCAL
}
pub(super) extern "win64" fn enqueue(_this: usize) -> HResult {
    S_OK
}
