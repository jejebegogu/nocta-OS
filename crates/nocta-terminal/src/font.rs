//! Monospace-Schrift mit Glyphen-Zwischenspeicher. JetBrains Mono (im Image), sonst DejaVu
//! Sans Mono; fehlende Zeichen (z. B. Symbole) aus DejaVu Sans.

use crate::render::Canvas;
use alacritty_terminal::vte::ansi::Rgb;
use nocta_design::Color;
use nocta_text::{raster_at, Face, Line, Raster};
use std::collections::HashMap;
use std::rc::Rc;

const REGULAR: &[&str] =
    &["/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Regular.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"];
const BOLD: &[&str] =
    &["/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Bold.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf"];
const FALLBACK: &[&str] = &["/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"];

fn load(paths: &[&str]) -> Option<fontdue::Font> {
    paths.iter().find_map(|p| fontdue::Font::from_bytes(std::fs::read(p).ok()?, fontdue::FontSettings::default()).ok())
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
    cache: HashMap<(char, bool), Rc<Raster>>,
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

    pub fn glyph(&mut self, c: char, bold: bool) -> &Raster {
        let (regular, boldf, fallback, px) = (&self.regular, &self.bold, &self.fallback, self.px);
        self.cache.entry((c, bold)).or_insert_with(|| {
            let primary = if bold { boldf.as_ref().unwrap_or(regular) } else { regular };
            let font = if primary.lookup_glyph_index(c) != 0 {
                primary
            } else {
                fallback.as_ref().filter(|f| f.lookup_glyph_index(c) != 0).unwrap_or(primary)
            };
            raster_at(font, font.lookup_glyph_index(c), px, 0.0).1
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
    font: Face,
    fallback: Option<Face>,
    px: f32,
}

impl Ui {
    pub fn load(px: f32) -> Option<Ui> {
        Some(Ui { font: Face::load(UI)?, fallback: Face::load(FALLBACK), px })
    }

    pub fn set_px(&mut self, px: f32) {
        self.px = px;
    }

    fn line(&self, text: &str) -> Line<'_> {
        self.font.line(text, self.px, self.fallback.as_ref())
    }

    pub fn width(&self, text: &str) -> f32 {
        self.line(text).width
    }

    /// Kürzt mit „…“, bis der Text in `room` passt; leer, wenn nicht einmal ein Zeichen passt.
    fn fit(&self, text: &str, room: f32) -> String {
        if self.width(text) <= room {
            return text.into();
        }
        let mut out = text.to_string();
        while out.pop().is_some() && !out.is_empty() {
            let short = format!("{out}…");
            if self.width(&short) <= room {
                return short;
            }
        }
        out
    }

    /// Einzeiliger Text ab `x`, senkrecht um `mid` zentriert, höchstens `room` breit.
    #[allow(clippy::too_many_arguments)] // Text, Lage, Farbe – ein Struct brächte nichts
    pub fn text(&self, canvas: &mut Canvas, text: &str, x: f32, mid: f32, room: f32, c: Color, alpha: f32) {
        // Versalhöhe von Inter ist rund 0,72 em
        let baseline = (mid + self.px * 0.36).round() as i32;
        self.line(&self.fit(text, room)).draw(x, baseline, |x, y, a| canvas.cover(x, y, a, Rgb { r: c.r, g: c.g, b: c.b }, alpha));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_titles_are_shortened_to_fit() {
        let Some(ui) = Ui::load(12.0) else {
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
