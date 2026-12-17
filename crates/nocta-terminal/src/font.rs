//! Monospace-Schrift mit Glyphen-Zwischenspeicher. JetBrains Mono (im Image), sonst DejaVu
//! Sans Mono; fehlende Zeichen (z. B. Symbole) aus DejaVu Sans.

use std::collections::HashMap;

const REGULAR: &[&str] =
    &["/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Regular.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"];
const BOLD: &[&str] =
    &["/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Bold.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf"];
const FALLBACK: &[&str] = &["/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"];

fn load(paths: &[&str]) -> Option<fontdue::Font> {
    paths.iter().find_map(|p| fontdue::Font::from_bytes(std::fs::read(p).ok()?, fontdue::FontSettings::default()).ok())
}

/// Gerasterte Glyphe: Abdeckung 0–255, Lage relativ zur Zelle (links, Grundlinie).
pub struct Glyph {
    pub width: usize,
    pub height: usize,
    pub left: i32,
    /// Abstand Oberkante Bitmap → Grundlinie
    pub top: i32,
    pub coverage: Vec<u8>,
}

pub struct Mono {
    regular: fontdue::Font,
    bold: Option<fontdue::Font>,
    fallback: Option<fontdue::Font>,
    pub px: f32,
    pub cell_w: usize,
    pub cell_h: usize,
    /// Grundlinie ab Zellenoberkante
    pub baseline: i32,
    cache: HashMap<(char, bool), Glyph>,
}

impl Mono {
    pub fn load(px: f32) -> Option<Mono> {
        Self::build(load(REGULAR)?, load(BOLD), load(FALLBACK), px)
    }

    /// Gleiche Schriften in anderer Größe, ohne die Dateien neu zu lesen (Zoom, HiDPI).
    pub fn resized(&self, px: f32) -> Option<Mono> {
        Self::build(self.regular.clone(), self.bold.clone(), self.fallback.clone(), px)
    }

    fn build(regular: fontdue::Font, bold: Option<fontdue::Font>, fallback: Option<fontdue::Font>, px: f32) -> Option<Mono> {
        let lm = regular.horizontal_line_metrics(px)?;
        let cell_w = regular.metrics('M', px).advance_width.round().max(1.0) as usize;
        // Etwas Zeilenabstand für Lesbarkeit (wie foot mit Standardeinstellungen)
        let cell_h = (lm.ascent - lm.descent + lm.line_gap).ceil().max(1.0) as usize + 2;
        let baseline = (lm.ascent.round() as i32) + 1;
        Some(Mono { regular, bold, fallback, px, cell_w, cell_h, baseline, cache: HashMap::new() })
    }

    pub fn glyph(&mut self, c: char, bold: bool) -> &Glyph {
        let (regular, boldf, fallback, px) = (&self.regular, &self.bold, &self.fallback, self.px);
        self.cache.entry((c, bold)).or_insert_with(|| {
            let primary = if bold { boldf.as_ref().unwrap_or(regular) } else { regular };
            let font = if primary.lookup_glyph_index(c) != 0 {
                primary
            } else {
                fallback.as_ref().filter(|f| f.lookup_glyph_index(c) != 0).unwrap_or(primary)
            };
            let (m, coverage) = font.rasterize(c, px);
            Glyph { width: m.width, height: m.height, left: m.xmin, top: m.height as i32 + m.ymin, coverage }
        })
    }
}
