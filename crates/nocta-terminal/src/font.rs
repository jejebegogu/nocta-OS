//! Monospace-Schrift mit Glyphen-Zwischenspeicher. JetBrains Mono (im Image), sonst DejaVu
//! Sans Mono; fehlende Zeichen (z. B. Symbole) aus DejaVu Sans.

use crate::render::Canvas;
use alacritty_terminal::vte::ansi::Rgb;
use nocta_design::Color;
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

const UI: &[&str] = &[
    "/usr/share/fonts/opentype/inter/Inter-Medium.otf",
    "/usr/share/fonts/truetype/inter/Inter-Medium.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
];

/// Schrift der Bedienoberfläche (Inter) in fester Größe: Tab-Titel wachsen nicht mit
/// Strg+Plus, nur mit der Bildschirmskalierung.
pub struct Ui {
    font: fontdue::Font,
    fallback: Option<fontdue::Font>,
    px: f32,
    cache: HashMap<char, (f32, Glyph)>,
}

impl Ui {
    pub fn load(px: f32) -> Option<Ui> {
        Some(Ui { font: load(UI)?, fallback: load(FALLBACK), px, cache: HashMap::new() })
    }

    pub fn set_px(&mut self, px: f32) {
        if self.px != px {
            self.px = px;
            self.cache.clear();
        }
    }

    /// Glyphe samt Vorschub
    fn glyph(&mut self, c: char) -> &(f32, Glyph) {
        let (font, fallback, px) = (&self.font, &self.fallback, self.px);
        self.cache.entry(c).or_insert_with(|| {
            let f = if font.lookup_glyph_index(c) != 0 {
                font
            } else {
                fallback.as_ref().filter(|f| f.lookup_glyph_index(c) != 0).unwrap_or(font)
            };
            let (m, coverage) = f.rasterize(c, px);
            (m.advance_width, Glyph { width: m.width, height: m.height, left: m.xmin, top: m.height as i32 + m.ymin, coverage })
        })
    }

    pub fn width(&mut self, text: &str) -> f32 {
        text.chars().map(|c| self.glyph(c).0).sum()
    }

    /// Kürzt mit „…“, bis der Text in `room` passt; leer, wenn nicht einmal ein Zeichen passt.
    fn fit(&mut self, text: &str, room: f32) -> String {
        if self.width(text) <= room {
            return text.into();
        }
        let dots = self.glyph('…').0;
        let mut used = dots;
        let mut out = String::new();
        for c in text.chars() {
            used += self.glyph(c).0;
            if used > room {
                break;
            }
            out.push(c);
        }
        if !out.is_empty() {
            out.push('…');
        }
        out
    }

    /// Einzeiliger Text ab `x`, senkrecht um `mid` zentriert, höchstens `room` breit.
    #[allow(clippy::too_many_arguments)] // Text, Lage, Farbe – ein Struct brächte nichts
    pub fn text(&mut self, canvas: &mut Canvas, text: &str, x: f32, mid: f32, room: f32, c: Color, alpha: f32) {
        // Versalhöhe von Inter ist rund 0,72 em
        let baseline = (mid + self.px * 0.36).round() as i32;
        let mut pen = x;
        for ch in self.fit(text, room).chars() {
            let (advance, g) = self.glyph(ch);
            canvas.coverage(g, pen.round() as i32, baseline, Rgb { r: c.r, g: c.g, b: c.b }, alpha);
            pen += advance;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_titles_are_shortened_to_fit() {
        let Some(mut ui) = Ui::load(12.0) else {
            eprintln!("ÜBERSPRUNGEN: keine UI-Schrift installiert");
            return;
        };
        let long = "~/Projekte/nocta-os/crates/nocta-terminal";
        let short = ui.fit(long, 80.0);
        assert!(short.ends_with('…') && ui.width(&short) <= 80.0, "{short}");
        assert_eq!(ui.fit("fish", 80.0), "fish");
        assert_eq!(ui.fit(long, 3.0), "");
    }
}
