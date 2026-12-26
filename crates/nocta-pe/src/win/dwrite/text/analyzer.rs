//! IDWriteTextAnalyzer bis IDWriteTextAnalyzer2 für Programme mit eigenem Satz.
//!
//! Quellen: Microsoft-Dokumentation dieser Schnittstellen, IDWriteTextAnalysisSource,
//! IDWriteTextAnalysisSink, DWRITE_SCRIPT_ANALYSIS, DWRITE_LINE_BREAKPOINT,
//! DWRITE_SHAPING_TEXT_PROPERTIES, DWRITE_SHAPING_GLYPH_PROPERTIES, DWRITE_SCRIPT_PROPERTIES;
//! ISO 15924 (Nummern der Schriftsysteme).
//! Grenzen (KI-PE-054): kein Blocksatz über Glyphen, keine senkrechte Ausrichtung, keine
//! Ziffernersetzung.

use super::layout::{breaks, space_out};
use super::shape::{chars, scripts, shape, Font, Glyph, Style};
use super::*;
use crate::win::{comrest, heap};
use crate::wow;
use rustybuzz::ttf_parser::GlyphId;
use unicode_bidi::Level;
use unicode_script::Script;

const IANALYZER: Iid = guid(0xb7e6_163e, 0x7f46, 0x43b4, 0x84b3_e4e6_249c_365d);
const IANALYZER1: Iid = guid(0x80da_d800, 0xe21f, 0x4e83, 0x96ce_bfcc_e500_db7c);
const IANALYZER2: Iid = guid(0x553a_9ff3, 0x5693, 0x4df7, 0xb52b_7480_6f7f_2eb9);

struct Analyzer;
interface!(ANALYZER, [IANALYZER, IANALYZER1, IANALYZER2], {
    analyze_script => b"wwwww",
    analyze_bidi => b"wwwww",
    analyze_numbers => b"wwwww",
    analyze_breaks => b"wwwww",
    get_glyphs => b"wwwwwwwwwwwwwwwwww",
    get_placements => b"wwwwwwwwwfwwwwwwwww",
    get_gdi_placements => b"wwwwwwwwwffwwwwwwwwwww",
    // IDWriteTextAnalyzer1
    character_spacing => b"wfffwwwwwwww",
    get_baseline => b"wwwwwqwww",
    missing => b"wwwww", // AnalyzeVerticalGlyphOrientation
    orientation_transform => b"wwww",
    script_properties => b"wqw",
    text_complexity => b"wwwwwww",
    missing => b"wwfqwwwwww", // GetJustificationOpportunities
    missing => b"wfwwwwww", // JustifyGlyphAdvances
    missing => b"wwfqwwwwwwwwwwwwww", // GetJustifiedGlyphs
    // IDWriteTextAnalyzer2
    orientation_transform2 => b"wwwffw",
    typographic_features => b"wwqwwww",
    missing => b"wwqwwwww", // CheckTypographicFeature
});
impl Class for Analyzer {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&ANALYZER] }
    }
}
pub(in crate::win::dwrite) unsafe extern "win64" fn create_analyzer(_this: usize, out: *mut u8) -> HResult {
    give(out, Analyzer)
}

// ---- Zerlegen ---------------------------------------------------------------------------------------

/// Text aus einer IDWriteTextAnalysisSource; sie gibt ihn stückweise heraus.
unsafe fn read(source: usize, at: u32, len: u32) -> Vec<u16> {
    let slots = heap::malloc(16);
    let mut v = Vec::new();
    while (v.len() as u32) < len {
        std::ptr::write_bytes(slots, 0, 16);
        let r = comrest::method(source, 3, &[at as usize + v.len(), slots as usize, slots as usize + 8]) as i32;
        let (p, n) = (wow::get_ptr(slots) as *const u16, (slots.add(8) as *const u32).read_unaligned());
        if r < 0 || p.is_null() || n == 0 {
            break;
        }
        v.extend(text_of(p, n.min(len - v.len() as u32)));
    }
    heap::free(slots);
    v
}
/// Folgen gleicher Werte an die Senke melden; `f` bekommt Stelle, Länge und Wert.
unsafe fn report<T: PartialEq + Copy>(at: u32, values: &[T], mut f: impl FnMut(u32, u32, T) -> usize) -> HResult {
    let mut from = 0;
    for run in values.chunk_by(|a, b| a == b) {
        let r = f(at + from as u32, run.len() as u32, run[0]) as i32;
        if r < 0 {
            return r;
        }
        from += run.len();
    }
    S_OK
}

/// Kennung eines Schriftsystems in DWRITE_SCRIPT_ANALYSIS; die Zahlen gelten nur in diesem Prozess
fn script_id(s: Script) -> u16 {
    let mut v = known_scripts().lock().unwrap();
    let i = v.iter().position(|k| *k == s).unwrap_or_else(|| {
        v.push(s);
        v.len() - 1
    });
    i as u16
}
fn known_scripts() -> &'static Mutex<Vec<Script>> {
    static KNOWN: Mutex<Vec<Script>> = Mutex::new(Vec::new());
    &KNOWN
}
fn script_of(id: u16) -> Script {
    known_scripts().lock().unwrap().get(id as usize).copied().unwrap_or(Script::Common)
}

unsafe extern "win64" fn analyze_script(_this: usize, source: usize, at: u32, len: u32, sink: usize) -> HResult {
    if source == 0 || sink == 0 {
        return E_INVALIDARG;
    }
    let units = read(source, at, len);
    let text = chars(&units);
    /// DWRITE_SCRIPT_SHAPES_NO_VISUAL: Steuerzeichen haben kein Bild
    const NO_VISUAL: u32 = 1;
    let mut per_unit = vec![(0u16, 0u32); units.len()];
    for ((at, c), s) in text.iter().zip(scripts(&text)) {
        let shapes = if c.is_control() { NO_VISUAL } else { 0 };
        per_unit[*at as usize..*at as usize + c.len_utf16()].fill((script_id(s), shapes));
    }
    let slot = heap::malloc(8);
    let r = report(at, &per_unit, |at, n, (script, shapes)| {
        (slot as *mut [u32; 2]).write_unaligned([script as u32, shapes]);
        comrest::method(sink, 3, &[at as usize, n as usize, slot as usize])
    });
    heap::free(slot);
    r
}
unsafe extern "win64" fn analyze_bidi(_this: usize, source: usize, at: u32, len: u32, sink: usize) -> HResult {
    if source == 0 || sink == 0 {
        return E_INVALIDARG;
    }
    let units = read(source, at, len);
    let base = u8::from(comrest::method(source, 5, &[]) as u32 == 1);
    let info = unicode_bidi::utf16::BidiInfo::new(&units, Level::new(base).ok());
    // Aufgelöste Stufe; ausdrückliche Stufen (Steuerzeichen für die Richtung) sind schon darin enthalten
    let levels: Vec<u8> = info.levels.iter().map(|l| l.number()).collect();
    report(at, &levels, |at, n, l| comrest::method(sink, 5, &[at as usize, n as usize, base as usize, l as usize]))
}
/// Ziffern bleiben, wie sie sind; dafür erwartet die Senke keine Meldung.
extern "win64" fn analyze_numbers(_this: usize, _source: usize, _at: u32, _len: u32, _sink: usize) -> HResult {
    S_OK
}
unsafe extern "win64" fn analyze_breaks(_this: usize, source: usize, at: u32, len: u32, sink: usize) -> HResult {
    if source == 0 || sink == 0 {
        return E_INVALIDARG;
    }
    let units = read(source, at, len);
    let text = chars(&units);
    let after = breaks(&text, units.len());
    // DWRITE_LINE_BREAKPOINT: davor (2 Bit), dahinter (2 Bit), Leerraum, weiches Trennzeichen
    const CAN_BREAK: u8 = 1;
    const MAY_NOT_BREAK: u8 = 2;
    const MUST_BREAK: u8 = 3;
    let out = heap::malloc(units.len().max(1));
    let mut before = MAY_NOT_BREAK;
    for (i, (pos, c)) in text.iter().enumerate() {
        let end = *pos as usize + c.len_utf16();
        let hard = matches!(c, '\n' | '\u{B}' | '\u{C}' | '\u{85}' | '\u{2028}' | '\u{2029}')
            || (*c == '\r' && text.get(i + 1).is_none_or(|n| n.1 != '\n'));
        let next = match after[end] {
            _ if hard => MUST_BREAK,
            true => CAN_BREAK,
            false => MAY_NOT_BREAK,
        };
        let extra = (c.is_whitespace() as u8) << 4 | ((*c == '\u{AD}') as u8) << 5;
        for u in *pos as usize..end {
            // Zwischen den Hälften eines Zeichens nie umbrechen
            let here = if u == *pos as usize { before } else { MAY_NOT_BREAK };
            let there = if u + 1 == end { next } else { MAY_NOT_BREAK };
            out.add(u).write(here | there << 2 | extra);
        }
        before = next;
    }
    let r = comrest::method(sink, 4, &[at as usize, units.len(), out as usize]) as i32;
    heap::free(out);
    r
}

// ---- Glyphen ------------------------------------------------------------------------------------------

/// Merkmale je Textbereich: Felder von Zeigern auf DWRITE_TYPOGRAPHIC_FEATURES { features, featureCount }
unsafe fn features(lists: *const u8, lengths: *const u32, n: u32) -> Vec<Wish> {
    let (ps, mut v, mut from) = (wow::ptr_size(), Vec::new(), 0u32);
    if lists.is_null() || lengths.is_null() {
        return v;
    }
    for i in 0..n as usize {
        let end = from.saturating_add(lengths.add(i).read_unaligned());
        let list = wow::get_ptr(lists.add(i * ps)) as *const u8;
        if !list.is_null() {
            let (f, n) = (wow::get_ptr(list) as *const [u32; 2], (list.add(ps) as *const u32).read_unaligned());
            for k in 0..n as usize {
                let [tag, value] = f.add(k).read_unaligned();
                v.push((tag, value, from..end));
            }
        }
        from = end;
    }
    v
}
/// Eine Einheit je Textstelle: DWRITE_SHAPING_TEXT_PROPERTIES.isShapedAlone (Bit 0)
fn alone(glyphs: &[Glyph], at: u32, end: u32) -> bool {
    let mine = glyphs.iter().filter(|g| g.cluster == at).count();
    let next = glyphs.iter().map(|g| g.cluster).filter(|&c| c > at).min().unwrap_or(end);
    mine == 1 && next - at == 1
}

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn get_glyphs(
    _this: usize,
    s: *const u16,
    n: u32,
    face: usize,
    _sideways: i32,
    rtl: i32,
    script: *const u16,
    locale: *const u16,
    _numbers: usize,
    lists: *const u8,
    lengths: *const u32,
    ranges: u32,
    max: u32,
    map: *mut u16,
    text_props: *mut u16,
    ids: *mut u16,
    glyph_props: *mut u16,
    count: *mut u32,
) -> HResult {
    let any = [s as usize, map as usize, text_props as usize, ids as usize, glyph_props as usize, count as usize, script as usize];
    let (Some(font), false) = (Font::of(face), any.contains(&0)) else { return E_INVALIDARG };
    let wishes = features(lists, lengths, ranges);
    let locale = String::from_utf16_lossy(&word(locale));
    let style = Style { size: 1.0, rtl: rtl != 0, script: script_of(script.read_unaligned()), locale: &locale, wishes: &wishes };
    let glyphs = shape(&font, &chars(&text_of(s, n)), &style);
    count.write_unaligned(glyphs.len() as u32);
    if glyphs.len() > max as usize {
        return E_BUFFER;
    }
    let starts = |i: usize| i == 0 || glyphs[i - 1].cluster != glyphs[i].cluster;
    for (i, g) in glyphs.iter().enumerate() {
        ids.add(i).write_unaligned(g.id);
        // DWRITE_SHAPING_GLYPH_PROPERTIES: Blocksatz (4 Bit), isClusterStart, isDiacritic, isZeroWidthSpace
        let mark = !starts(i) && g.advance == 0.0;
        glyph_props.add(i).write_unaligned((starts(i) as u16) << 4 | (mark as u16) << 5);
    }
    let mut at = 0;
    for t in 0..n {
        while at + 1 < glyphs.len() && glyphs[at + 1].cluster <= t {
            at += 1;
        }
        let first = (0..=at.min(glyphs.len().saturating_sub(1))).rev().find(|&i| glyphs.get(i).is_some_and(|_| starts(i))).unwrap_or(0);
        map.add(t as usize).write_unaligned(first as u16);
        text_props.add(t as usize).write_unaligned(alone(&glyphs, t, n) as u16);
    }
    S_OK
}

struct Placing {
    text: Vec<u16>,
    ids: *const u16,
    count: usize,
    face: usize,
    size: f32,
    rtl: bool,
    script: *const u16,
    locale: *const u16,
    wishes: Vec<Wish>,
}
/// Lage der Glyphen aus GetGlyphs. Der Text wird noch einmal geformt; hat das Programm die Glyphen
/// verändert, gelten die Breiten der Schrift.
unsafe fn place(p: &Placing, round: impl Fn(f32) -> f32, advances: *mut f32, offsets: *mut [f32; 2]) -> HResult {
    let (Some(font), false, false) = (Font::of(p.face), advances.is_null() || offsets.is_null(), p.ids.is_null() || p.script.is_null())
    else {
        return E_INVALIDARG;
    };
    let locale = String::from_utf16_lossy(&word(p.locale));
    let script = script_of(p.script.read_unaligned());
    let style = Style { size: p.size, rtl: p.rtl, script, locale: &locale, wishes: &p.wishes };
    let shaped = shape(&font, &chars(&p.text), &style);
    let same = shaped.len() == p.count && shaped.iter().enumerate().all(|(i, g)| p.ids.add(i).read_unaligned() == g.id);
    for i in 0..p.count {
        let (advance, offset) = if same {
            (shaped[i].advance, [shaped[i].along, shaped[i].up])
        } else {
            let f = font.face();
            let a = f.glyph_hor_advance(GlyphId(p.ids.add(i).read_unaligned())).unwrap_or(0);
            (a as f32 * p.size / f.units_per_em().max(1) as f32, [0.0; 2])
        };
        advances.add(i).write_unaligned(round(advance));
        offsets.add(i).write_unaligned(offset);
    }
    S_OK
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn get_placements(
    _this: usize,
    s: *const u16,
    _map: usize,
    _text_props: usize,
    n: u32,
    ids: *const u16,
    _glyph_props: usize,
    count: u32,
    face: usize,
    size: f32,
    _sideways: i32,
    rtl: i32,
    script: *const u16,
    locale: *const u16,
    lists: *const u8,
    lengths: *const u32,
    ranges: u32,
    advances: *mut f32,
    offsets: *mut [f32; 2],
) -> HResult {
    let wishes = features(lists, lengths, ranges);
    let p = Placing { text: text_of(s, n), ids, count: count as usize, face, size, rtl: rtl != 0, script, locale, wishes };
    place(&p, |a| a, advances, offsets)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn get_gdi_placements(
    _this: usize,
    s: *const u16,
    _map: usize,
    _text_props: usize,
    n: u32,
    ids: *const u16,
    _glyph_props: usize,
    count: u32,
    face: usize,
    size: f32,
    scale: f32,
    _matrix: usize,
    _natural: i32,
    _sideways: i32,
    rtl: i32,
    script: *const u16,
    locale: *const u16,
    lists: *const u8,
    lengths: *const u32,
    ranges: u32,
    advances: *mut f32,
    offsets: *mut [f32; 2],
) -> HResult {
    if !fine(scale) {
        return E_INVALIDARG;
    }
    let wishes = features(lists, lengths, ranges);
    let p = Placing { text: text_of(s, n), ids, count: count as usize, face, size, rtl: rtl != 0, script, locale, wishes };
    place(&p, |a| (a * scale).round() / scale, advances, offsets)
}

// ---- IDWriteTextAnalyzer1 und 2 -----------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn character_spacing(
    _this: usize,
    lead: f32,
    trail: f32,
    least: f32,
    n: u32,
    count: u32,
    map: *const u16,
    advances: *const f32,
    offsets: *const [f32; 2],
    _props: usize,
    out_advances: *mut f32,
    out_offsets: *mut [f32; 2],
) -> HResult {
    let any = [map as usize, advances as usize, offsets as usize, out_advances as usize, out_offsets as usize];
    if any.contains(&0) || least < 0.0 {
        return E_INVALIDARG;
    }
    let mut glyphs: Vec<Glyph> = (0..count as usize)
        .map(|i| {
            let [along, up] = offsets.add(i).read_unaligned();
            Glyph { id: 0, cluster: 0, advance: advances.add(i).read_unaligned(), along, up }
        })
        .collect();
    let mut starts: Vec<usize> = (0..n as usize).map(|i| map.add(i).read_unaligned() as usize).filter(|&g| g < glyphs.len()).collect();
    starts.sort_unstable();
    starts.dedup();
    starts.push(glyphs.len());
    for w in starts.windows(2) {
        space_out(&mut glyphs[w[0]..w[1]], [lead, trail, least]);
    }
    for (i, g) in glyphs.iter().enumerate() {
        out_advances.add(i).write_unaligned(g.advance);
        out_offsets.add(i).write_unaligned([g.along, g.up]);
    }
    S_OK
}
/// Die Tabelle „BASE“ wird nicht gelesen: nur die lateinische Grundlinie ist bekannt.
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn get_baseline(
    _this: usize,
    _face: usize,
    baseline: u32,
    _vertical: i32,
    _simulate: i32,
    _script: u64,
    _locale: usize,
    out: *mut i32,
    exists: *mut i32,
) -> HResult {
    if out.is_null() || exists.is_null() {
        return E_POINTER;
    }
    out.write_unaligned(0);
    exists.write_unaligned((baseline <= 1) as i32); // DEFAULT 0, ROMAN 1
    S_OK
}
unsafe extern "win64" fn orientation_transform(this: usize, angle: u32, sideways: i32, out: *mut [f32; 6]) -> HResult {
    orientation_transform2(this, angle, sideways, 0.0, 0.0, out)
}
/// DWRITE_GLYPH_ORIENTATION_ANGLE: Vierteldrehungen im Uhrzeigersinn um den Punkt (x, y)
unsafe extern "win64" fn orientation_transform2(_this: usize, angle: u32, sideways: i32, x: f32, y: f32, out: *mut [f32; 6]) -> HResult {
    if sideways != 0 {
        return missing();
    }
    if out.is_null() || angle > 3 {
        return E_INVALIDARG;
    }
    let [a, b, c, d] = [[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, -1.0, 0.0], [-1.0, 0.0, 0.0, -1.0], [0.0, -1.0, 1.0, 0.0]][angle as usize];
    out.write_unaligned([a, b, c, d, x - x * a - y * c, y - x * b - y * d]);
    S_OK
}
/// DWRITE_SCRIPT_PROPERTIES
unsafe extern "win64" fn script_properties(_this: usize, script: u64, out: *mut [u32; 5]) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    let s = script_of(script as u16);
    const WORDS: u32 = 1 << 1; // usesWordDividers
    const DISCRETE: u32 = 1 << 2;
    const BLOCK: u32 = 1 << 3;
    const INSIDE: u32 = 1 << 4; // isDistributedWithinCluster
    const CONNECTED: u32 = 1 << 5;
    const CURSIVE: u32 = 1 << 6;
    let (number, bits) = match s {
        Script::Latin => (215, WORDS | DISCRETE),
        Script::Greek => (200, WORDS | DISCRETE),
        Script::Cyrillic => (220, WORDS | DISCRETE),
        Script::Hebrew => (125, WORDS | DISCRETE),
        Script::Arabic => (160, WORDS | CONNECTED | CURSIVE),
        Script::Devanagari => (315, WORDS | CONNECTED | 1),
        Script::Thai => (352, DISCRETE | INSIDE),
        Script::Han => (500, BLOCK),
        Script::Hiragana => (410, BLOCK),
        Script::Katakana => (411, BLOCK),
        Script::Hangul => (286, WORDS | BLOCK),
        Script::Common => (998, DISCRETE),
        _ => (0, WORDS | DISCRETE),
    };
    let name: [u8; 4] = s.short_name().as_bytes().try_into().unwrap_or(*b"Zzzz");
    // isoScriptCode: erstes Zeichen im niedrigsten Byte; clusterLookahead; justificationCharacter
    out.write_unaligned([u32::from_le_bytes(name), number, 1, 0x20, bits]);
    S_OK
}
/// Einfach ist Text, den die Schrift ohne jede Umformung Zeichen für Zeichen setzt.
unsafe extern "win64" fn text_complexity(
    _this: usize,
    s: *const u16,
    n: u32,
    face: usize,
    simple: *mut i32,
    read: *mut u32,
    ids: *mut u16,
) -> HResult {
    let (Some(font), false) = (Font::of(face), s.is_null() || simple.is_null() || read.is_null()) else { return E_INVALIDARG };
    let text = chars(&text_of(s, n));
    let f = font.face();
    let plain: Vec<u16> = text.iter().map(|t| f.glyph_index(t.1).map_or(0, |g| g.0)).collect();
    let all_scripts = scripts(&text);
    let easy = |s: &Script| matches!(s, Script::Latin | Script::Greek | Script::Cyrillic | Script::Common);
    let is_simple = all_scripts.iter().all(easy) && text.iter().all(|t| (t.1 as u32) < 0x1_0000) && {
        let style =
            Style { size: 1.0, rtl: false, script: all_scripts.first().copied().unwrap_or(Script::Common), locale: "", wishes: &[] };
        let unit = 1.0 / f.units_per_em().max(1) as f32;
        let same = |(g, &id): (&Glyph, &u16)| {
            let width = f.glyph_hor_advance(GlyphId(id)).unwrap_or(0) as f32 * unit;
            g.id == id && (g.advance - width).abs() < 1e-4 && g.along == 0.0 && g.up == 0.0
        };
        let shaped = shape(&font, &text, &style);
        shaped.len() == plain.len() && shaped.iter().zip(&plain).all(same)
    };
    simple.write_unaligned(is_simple as i32);
    read.write_unaligned(n);
    if is_simple && !ids.is_null() {
        for (i, id) in plain.iter().enumerate() {
            ids.add(i).write_unaligned(*id);
        }
    }
    S_OK
}
unsafe extern "win64" fn typographic_features(
    _this: usize,
    face: usize,
    _script: u64,
    _locale: usize,
    max: u32,
    count: *mut u32,
    out: *mut u32,
) -> HResult {
    let (Some(font), false) = (Font::of(face), count.is_null()) else { return E_INVALIDARG };
    let t = font.face().tables();
    let mut tags: Vec<u32> =
        [t.gsub, t.gpos].iter().flatten().flat_map(|t| t.features.into_iter().map(|f| u32::from_le_bytes(f.tag.to_bytes()))).collect();
    tags.sort_unstable();
    tags.dedup();
    count.write_unaligned(tags.len() as u32);
    if tags.len() > max as usize {
        return E_BUFFER;
    }
    for (i, t) in tags.iter().enumerate() {
        out.add(i).write_unaligned(*t);
    }
    S_OK
}
