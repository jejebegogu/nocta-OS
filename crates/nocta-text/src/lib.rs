//! Weiche, formtreue Schrift (D-153): Zeichen sitzen auf Drittelpixeln statt auf ganzen, behalten
//! ihren echten Vorschub samt Unterschneidung und werden etwas kräftiger gedeckt. Kein Hinting,
//! keine farbigen Kanten (die stören auf Glas, bei Drehung und bei krummem Zoom).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;
use ttf_parser::gpos::{PairAdjustment, PositioningSubtable};

/// Schriftdatei mit Zeichenformen (fontdue) und Unterschneidung.
pub struct Face {
    pub font: fontdue::Font,
    data: Vec<u8>,
}

/// Gerastertes Zeichen: Deckung 0–255, Lage relativ zum Stift auf der Grundlinie.
pub struct Raster {
    pub width: usize,
    pub height: usize,
    pub left: i32,
    /// Abstand Oberkante → Grundlinie
    pub top: i32,
    pub coverage: Vec<u8>,
}

struct Placed<'a> {
    font: &'a fontdue::Font,
    index: u16,
    x: f32,
}

/// Gesetzte Zeile
pub struct Line<'a> {
    glyphs: Vec<Placed<'a>>,
    px: f32,
    pub width: f32,
}

impl Face {
    /// Erste lesbare Schrift aus `paths`
    pub fn load(paths: &[&str]) -> Option<Face> {
        paths.iter().find_map(|p| {
            let data = std::fs::read(p).ok()?;
            let font = fontdue::Font::from_bytes(data.as_slice(), fontdue::FontSettings::default()).ok()?;
            Some(Face { font, data })
        })
    }

    pub fn has(&self, c: char) -> bool {
        self.font.lookup_glyph_index(c) != 0
    }

    /// Setzt `text` in einer Zeile; Zeichen, die hier fehlen, kommen aus `fallback`.
    pub fn line<'a>(&'a self, text: &str, px: f32, fallback: Option<&'a Face>) -> Line<'a> {
        let kern = Kerning::new(&self.data);
        let mut line = Line { glyphs: Vec::with_capacity(text.len()), px, width: 0.0 };
        let mut prev = None;
        for c in text.chars().filter(|c| !c.is_control()) {
            let face = if self.has(c) { self } else { fallback.filter(|f| f.has(c)).unwrap_or(self) };
            let index = face.font.lookup_glyph_index(c);
            let own = std::ptr::eq(face, self);
            if let (true, Some(p), Some(k)) = (own, prev, &kern) {
                line.width += k.pair(p, index) * px;
            }
            line.glyphs.push(Placed { font: &face.font, index, x: line.width });
            line.width += face.font.metrics_indexed(index, px).advance_width;
            prev = own.then_some(index);
        }
        line
    }
}

impl Line<'_> {
    /// Ruft `put(x, y, deckung)` für jeden berührten Pixel; `x` darf krumm sein.
    pub fn draw(&self, x: f32, baseline: i32, mut put: impl FnMut(i32, i32, u8)) {
        for g in &self.glyphs {
            let (cell, r) = raster_at(g.font, g.index, self.px, x + g.x);
            r.each(cell, baseline, &mut put);
        }
    }
}

impl Raster {
    pub fn each(&self, x: i32, baseline: i32, mut put: impl FnMut(i32, i32, u8)) {
        if self.width == 0 {
            return;
        }
        for (row, line) in self.coverage.chunks_exact(self.width).enumerate() {
            for (col, a) in line.iter().enumerate().filter(|(_, a)| **a > 0) {
                put(x + self.left + col as i32, baseline - self.top + row as i32, *a);
            }
        }
    }
}

/// Unterschneidung: Paarabstände der Funktion `kern` in GPOS (Inter hat keine alte kern-Tabelle).
struct Kerning<'a> {
    subtables: Vec<PairAdjustment<'a>>,
    em: f32,
}

impl<'a> Kerning<'a> {
    fn new(data: &'a [u8]) -> Option<Self> {
        let face = ttf_parser::Face::parse(data, 0).ok()?;
        let gpos = face.tables().gpos?;
        let mut lookups: Vec<u16> =
            gpos.features.into_iter().filter(|f| f.tag == ttf_parser::Tag::from_bytes(b"kern")).flat_map(|f| f.lookup_indices).collect();
        lookups.sort_unstable();
        lookups.dedup();
        let subtables = lookups
            .into_iter()
            .filter_map(|i| gpos.lookups.get(i))
            .flat_map(|l| l.subtables.into_iter::<PositioningSubtable>())
            .filter_map(|s| match s {
                PositioningSubtable::Pair(p) => Some(p),
                _ => None,
            })
            .collect();
        Some(Kerning { subtables, em: face.units_per_em() as f32 })
    }

    /// Abstandsänderung zwischen `a` und `b` in em
    fn pair(&self, a: u16, b: u16) -> f32 {
        let (a, b) = (ttf_parser::GlyphId(a), ttf_parser::GlyphId(b));
        let found = self.subtables.iter().find_map(|s| {
            let row = s.coverage().get(a)?;
            match s {
                PairAdjustment::Format1 { sets, .. } => sets.get(row)?.get(b),
                PairAdjustment::Format2 { classes, matrix, .. } => matrix.get((classes.0.get(a), classes.1.get(b))),
            }
        });
        found.map_or(0.0, |(v, _)| v.x_advance as f32 / self.em)
    }
}

/// Etwas mehr Deckung an den Kanten. Ohne das wirken dünne helle Striche auf dunklem Glas mager.
fn strengthen(a: u8) -> u8 {
    static LUT: OnceLock<[u8; 256]> = OnceLock::new();
    LUT.get_or_init(|| std::array::from_fn(|i| ((i as f32 / 255.0).powf(0.8) * 255.0).round() as u8))[a as usize]
}

/// Zeichen `index`, dessen Stift um `third` Drittelpixel (0–2) rechts der Pixelgrenze steht.
fn raster(font: &fontdue::Font, index: u16, px: f32, third: i32) -> Raster {
    // Dreifach fein rastern und je 3×3 Teilpixel mitteln: exakte Deckung an jeder Drittelstelle.
    // (`rasterize_indexed_subpixel` von fontdue setzt den Nachkommateil der Lage falsch.)
    let (m, fine) = font.rasterize_indexed(index, px * 3.0);
    if m.width == 0 || m.height == 0 {
        return Raster { width: 0, height: 0, left: 0, top: 0, coverage: Vec::new() };
    }
    let (x0, top3) = (m.xmin + third, m.height as i32 + m.ymin);
    let left = x0.div_euclid(3);
    let top = top3.div_euclid(3) + (top3.rem_euclid(3) > 0) as i32;
    let (lead_x, lead_y) = ((x0 - left * 3) as usize, (top * 3 - top3) as usize);
    let (width, height) = ((m.width + lead_x).div_ceil(3), (m.height + lead_y).div_ceil(3));
    let mut sums = vec![0u16; width * height];
    for (y, row) in fine.chunks_exact(m.width).enumerate() {
        for (x, a) in row.iter().enumerate() {
            sums[(y + lead_y) / 3 * width + (x + lead_x) / 3] += *a as u16;
        }
    }
    let coverage = sums.into_iter().map(|s| strengthen(((s + 4) / 9) as u8)).collect();
    Raster { width, height, left, top, coverage }
}

/// (Schrift, Zeichen, Größe, Drittel)
type Key = (usize, u16, u32, i32);

/// Zeichen für einen Stift bei `pen` (Pixel, krumm erlaubt): ganzer Pixel und Bild dazu.
pub fn raster_at(font: &fontdue::Font, index: u16, px: f32, pen: f32) -> (i32, Rc<Raster>) {
    /// Obergrenze des Zwischenspeichers in Byte
    const LIMIT: usize = 2 << 20;
    thread_local! {
        static CACHE: RefCell<(HashMap<Key, Rc<Raster>>, usize)> = RefCell::default();
    }
    let thirds = (pen * 3.0).round() as i32;
    let (cell, third) = (thirds.div_euclid(3), thirds.rem_euclid(3));
    let r = CACHE.with_borrow_mut(|(map, bytes)| {
        let key = (font.file_hash(), index, px.to_bits(), third);
        if let Some(r) = map.get(&key) {
            return r.clone();
        }
        let r = Rc::new(raster(font, index, px, third));
        if *bytes > LIMIT {
            map.clear();
            *bytes = 0;
        }
        *bytes += r.coverage.len() + 96;
        map.insert(key, r.clone());
        r
    });
    (cell, r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inter() -> Option<Face> {
        let f = Face::load(&["/usr/share/fonts/opentype/inter/Inter-Medium.otf"]);
        if f.is_none() {
            eprintln!("übersprungen: Inter fehlt");
        }
        f
    }

    /// Schwerpunkt der Deckung in x
    fn center(l: &Line, x: f32) -> f32 {
        let (mut sum, mut mass) = (0.0, 0.0);
        l.draw(x, 40, |x, _, a| {
            let a = (a as f32 / 255.0).powf(1.25); // Kräftigung herausrechnen
            sum += (x as f32 + 0.5) * a;
            mass += a;
        });
        sum / mass
    }

    #[test]
    fn spacing_is_true_to_the_font() {
        let Some(f) = inter() else { return };
        // Doppelte Größe, doppelte Breite: kein Aufrunden je Zeichen
        let (a, b) = (f.line("Einstellungen", 13.0, None).width, f.line("Einstellungen", 130.0, None).width);
        assert!((a * 10.0 - b).abs() < 0.1, "{a} {b}");
    }

    #[test]
    fn kerning_pulls_pairs_together() {
        let Some(f) = inter() else { return };
        let w = |s| f.line(s, 100.0, None).width;
        assert!(w("Te") < w("T") + w("e") - 3.0, "{} {}", w("Te"), w("T") + w("e"));
        assert!((w("nn") - 2.0 * w("n")).abs() < 0.5);
    }

    #[test]
    fn glyphs_move_in_thirds_of_a_pixel() {
        let Some(f) = inter() else { return };
        for c in ["l", "o", "j", "W", "e"] {
            let line = f.line(c, 14.0, None);
            // Lage der Form in der Schrift, großes Bild als Maßstab. Erlaubt: ein Sechstelpixel
            // Rundung plus ein Zehntel, um das der Schwerpunkt beim Mitteln auf Pixel wandert.
            let truth = center(&f.line(c, 280.0, None), 0.0) / 20.0;
            for i in 0..12 {
                let x = 10.0 + i as f32 / 12.0;
                let off = center(&line, x) - x - truth;
                assert!(off.abs() < 0.28, "{c} bei {x}: {off}");
            }
            let step = center(&line, 10.0 + 1.0 / 3.0) - center(&line, 10.0);
            assert!((step - 1.0 / 3.0).abs() < 0.12, "{c}: {step}");
        }
    }

    #[test]
    fn fallback_and_empty() {
        let Some(f) = inter() else { return };
        assert_eq!(f.line("", 14.0, None).width, 0.0);
        f.line(" ", 14.0, None).draw(0.0, 0, |_, _, _| panic!("Leerzeichen hat keine Farbe"));
        let Some(d) = Face::load(&["/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"]) else { return };
        let c = '\u{2801}'; // Braille, nur in DejaVu
        if d.has(c) && !f.has(c) {
            let l = f.line(&c.to_string(), 14.0, Some(&d));
            assert!(std::ptr::eq(l.glyphs[0].font, &d.font));
        }
    }
}
