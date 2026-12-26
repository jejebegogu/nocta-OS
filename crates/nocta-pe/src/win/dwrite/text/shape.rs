//! Zeichen zu Glyphen formen: Schriftwahl je Zeichen, Schriftsysteme, Ligaturen, Unterschneidung.
//!
//! Quellen: OpenType-Spezifikation (GSUB, GPOS), Unicode-Anhang 24 (Script-Eigenschaft); geformt wird
//! mit `rustybuzz`.

use super::super::{catalog, stand_in, Catalog, Data, Source};
use crate::win::fs;
use rustybuzz::ttf_parser::{GlyphId, Tag};
use rustybuzz::{Direction, Feature, UnicodeBuffer};
use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use unicode_script::{Script, UnicodeScript};

/// Geöffnete Schriftseite
pub struct Font {
    source: Source,
    index: u32,
    simulations: u32,
    /// Zeigt in den Inhalt von `source`
    face: rustybuzz::Face<'static>,
}
impl Font {
    /// Der Inhalt gilt, solange `source` lebt, und beide leben gleich lang.
    pub fn open(source: &Source, index: u32, simulations: u32) -> Option<Arc<Font>> {
        type Known = HashMap<(PathBuf, u32, u32), Arc<Font>>;
        static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
        let make = || {
            let face = rustybuzz::Face::from_slice(source.data()?, index)?;
            Some(Arc::new(Font { source: source.clone(), index, simulations, face }))
        };
        let Source::Local(path) = source else { return make() };
        let key = (path.clone(), index, simulations);
        let mut known = KNOWN.lock().unwrap();
        let known = known.get_or_insert_with(HashMap::new);
        if let Some(f) = known.get(&key) {
            return Some(f.clone());
        }
        let f = make()?;
        known.insert(key, f.clone());
        Some(f)
    }
    /// Schriftseite, die ein Programm als IDWriteFontFace übergibt
    pub unsafe fn of(face: usize) -> Option<Arc<Font>> {
        match super::super::ours(face) {
            Some(Data::Face { source, index, simulations }) => Font::open(source, *index, *simulations),
            _ => None,
        }
    }
    /// Die Schriftseite als neues COM-Objekt
    pub fn object(&self) -> usize {
        super::super::new(Data::Face { source: self.source.clone(), index: self.index, simulations: self.simulations })
    }
    pub fn face(&self) -> &rustybuzz::Face<'static> {
        &self.face
    }
    pub fn has(&self, c: char) -> bool {
        self.face.glyph_index(c).is_some()
    }
    fn unit(&self) -> f32 {
        1.0 / self.face.units_per_em().max(1) as f32
    }
    /// Höhe über und unter der Grundlinie und der empfohlene Zwischenraum, für Schriftgröße 1
    pub fn extent(&self) -> [f32; 3] {
        let f = &self.face;
        [f.ascender(), f.descender().saturating_neg(), f.line_gap()].map(|v| v as f32 * self.unit())
    }
    /// Lage (nach oben) und Dicke der Unter- und der Durchstreichung, für Schriftgröße 1
    pub fn rules(&self) -> [[f32; 2]; 2] {
        let rule = |m: Option<rustybuzz::ttf_parser::LineMetrics>, other: [f32; 2]| {
            m.filter(|m| m.thickness > 0).map_or(other, |m| [m.position, m.thickness].map(|v| v as f32 * self.unit()))
        };
        [rule(self.face.underline_metrics(), [-0.1, 0.05]), rule(self.face.strikeout_metrics(), [0.3, 0.05])]
    }
    /// Umriss eines Zeichens [links, oben, rechts, unten] zur Grundlinie, y nach unten, Schriftgröße 1
    pub fn ink(&self, glyph: u16) -> Option<[f32; 4]> {
        let b = self.face.glyph_bounding_box(GlyphId(glyph))?;
        let u = self.unit();
        Some([b.x_min as f32 * u, -(b.y_max as f32) * u, b.x_max as f32 * u, -(b.y_min as f32) * u])
    }
}

/// Ein geformtes Zeichen; die Reihenfolge ist immer die des Textes, auch bei rechtsläufiger Schrift
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub id: u16,
    /// Textstelle, zu der es gehört
    pub cluster: u32,
    pub advance: f32,
    /// Versatz in Schreibrichtung und nach oben (DWRITE_GLYPH_OFFSET)
    pub along: f32,
    pub up: f32,
}

/// Merkmal einer Schrift: OpenType-Kennung im niedrigsten Byte zuerst, Wert, betroffene Textstellen
pub type Wish = (u32, u32, Range<u32>);

pub struct Style<'a> {
    pub size: f32,
    pub rtl: bool,
    pub script: Script,
    pub locale: &'a str,
    pub wishes: &'a [Wish],
}

pub fn shape(font: &Font, text: &[(u32, char)], style: &Style) -> Vec<Glyph> {
    let mut b = UnicodeBuffer::new();
    for &(at, c) in text {
        b.add(c, at);
    }
    b.set_direction(if style.rtl { Direction::RightToLeft } else { Direction::LeftToRight });
    let tag = style.script.short_name().as_bytes().try_into().map(Tag::from_bytes);
    if let Some(s) = tag.ok().and_then(rustybuzz::Script::from_iso15924_tag) {
        b.set_script(s);
    }
    if let Ok(l) = style.locale.parse() {
        b.set_language(l);
    }
    let features: Vec<Feature> = style
        .wishes
        .iter()
        .map(|(tag, value, r)| Feature::new(Tag::from_bytes(&tag.to_le_bytes()), *value, r.start as usize..r.end as usize))
        .collect();
    let done = rustybuzz::shape(&font.face, &features, b);
    let scale = style.size * font.unit();
    let glyph = |(i, p): (&rustybuzz::GlyphInfo, &rustybuzz::GlyphPosition)| Glyph {
        id: i.glyph_id as u16,
        cluster: i.cluster,
        advance: p.x_advance as f32 * scale,
        along: p.x_offset as f32 * if style.rtl { -scale } else { scale },
        up: p.y_offset as f32 * scale,
    };
    let mut v: Vec<Glyph> = done.glyph_infos().iter().zip(done.glyph_positions()).map(glyph).collect();
    if style.rtl {
        v.reverse();
    }
    v
}

/// Zeichen mit ihren Textstellen; einzelne Ersatzhälften werden zu U+FFFD
pub fn chars(text: &[u16]) -> Vec<(u32, char)> {
    let mut at = 0;
    char::decode_utf16(text.iter().copied())
        .map(|c| {
            let c = c.unwrap_or(char::REPLACEMENT_CHARACTER);
            let here = at;
            at += c.len_utf16() as u32;
            (here, c)
        })
        .collect()
}

/// Schriftsystem je Zeichen. Gemeinsame Zeichen folgen dem Text davor, am Anfang dem danach.
pub fn scripts(text: &[(u32, char)]) -> Vec<Script> {
    let own = |c: char| Some(c.script()).filter(|s| !matches!(s, Script::Common | Script::Inherited | Script::Unknown));
    let mut last = text.iter().find_map(|t| own(t.1)).unwrap_or(Script::Common);
    text.iter()
        .map(|t| {
            last = own(t.1).unwrap_or(last);
            last
        })
        .collect()
}

/// Zeichen, die jede Schrift mittragen kann: Leerraum, Steuerzeichen, Formwähler
pub fn neutral(c: char) -> bool {
    c.is_whitespace()
        || c.is_control()
        || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}')
}

/// Schrift nach Familie und Schnitt; fehlt die Familie, die Vorgabe von Windows (Segoe UI)
pub fn pick(c: &Arc<Catalog>, family: &str, weight: u32, stretch: u32, style: u32) -> Option<Arc<Font>> {
    let find = |c: &Arc<Catalog>, name: &str| c.find(name).or_else(|| if Arc::ptr_eq(c, catalog()) { stand_in(c, name) } else { None });
    let (c, f) = match find(c, family) {
        Some(f) => (c, f),
        None => (catalog(), find(catalog(), "Segoe UI").or(if catalog().families.is_empty() { None } else { Some(0) })?),
    };
    open(c, *c.matching(&c.families[f], weight, stretch, style).first()?, weight, style)
}
/// Schnitt öffnen; fehlen Fettung oder Neigung, werden sie nachgebildet (DWRITE_FONT_SIMULATIONS)
fn open(c: &Catalog, i: usize, weight: u32, style: u32) -> Option<Arc<Font>> {
    let r = &c.fonts[i];
    let bold = u32::from(weight >= 600 && r.weight < 550);
    let oblique = if style != 0 && r.style == 0 { 2 } else { 0 };
    Font::open(&r.source, r.index, bold | oblique)
}
/// Ersatzschrift des Systems für ein Zeichen
pub fn fallback(c: char, weight: u32, stretch: u32, style: u32) -> Option<Arc<Font>> {
    type Found = HashMap<(char, u32, u32, u32), Option<usize>>;
    static FOUND: Mutex<Option<Found>> = Mutex::new(None);
    let cat = catalog();
    let mut found = FOUND.lock().unwrap();
    let i = *found.get_or_insert_with(HashMap::new).entry((c, weight, stretch, style)).or_insert_with(|| {
        cat.families.iter().find_map(|f| cat.matching(f, weight, stretch, style).first().copied().filter(|&i| cat.fonts[i].has(c as u32)))
    });
    open(cat, i?, weight, style)
}

pub unsafe fn text_of(p: *const u16, n: u32) -> Vec<u16> {
    if p.is_null() {
        return Vec::new();
    }
    // SAFETY (Aufrufer): `n` Zeichen ab `p`; ausgerichtet kopiert
    (0..n as usize).map(|i| p.add(i).read_unaligned()).collect()
}
pub unsafe fn word(p: *const u16) -> Vec<u16> {
    fs::str_w(p).unwrap_or_default().encode_utf16().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schriftsysteme_folgen_dem_text() {
        let s = scripts(&chars(&"(ab) אב 12".encode_utf16().collect::<Vec<_>>()));
        assert_eq!(s[..5], [Script::Latin; 5]);
        assert_eq!(s[5..], [Script::Hebrew; 5]);
    }

    #[test]
    fn halbe_zeichen() {
        assert_eq!(chars(&[0x41, 0xD83D, 0xDE00, 0xD800]), [(0, 'A'), (1, '😀'), (3, '\u{FFFD}')]);
    }
}
