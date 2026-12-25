//! Textsatz mit Inter (nocta-text) auf tiny-skia-Pixmaps.

use nocta_design::Color;
use nocta_text::Face;
use std::sync::OnceLock;
use tiny_skia::Pixmap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Light,
    Medium,
    SemiBold,
}

/// Inter in der gewünschten Stärke (Fallback DejaVu Sans). `None` ohne installierte Schrift.
pub fn font(weight: Weight) -> Option<&'static Face> {
    static LIGHT: OnceLock<Option<Face>> = OnceLock::new();
    static MEDIUM: OnceLock<Option<Face>> = OnceLock::new();
    static SEMIBOLD: OnceLock<Option<Face>> = OnceLock::new();
    let fallback = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf";
    match weight {
        Weight::Light => LIGHT.get_or_init(|| {
            Face::load(&["/usr/share/fonts/opentype/inter/Inter-Light.otf", "/usr/share/fonts/truetype/inter/Inter-Light.ttf", fallback])
        }),
        Weight::Medium => MEDIUM.get_or_init(|| {
            Face::load(&["/usr/share/fonts/opentype/inter/Inter-Medium.otf", "/usr/share/fonts/truetype/inter/Inter-Medium.ttf", fallback])
        }),
        Weight::SemiBold => SEMIBOLD.get_or_init(|| {
            Face::load(&[
                "/usr/share/fonts/opentype/inter/Inter-SemiBold.otf",
                "/usr/share/fonts/truetype/inter/Inter-SemiBold.ttf",
                fallback,
            ])
        }),
    }
    .as_ref()
}

/// Ersatzschrift für Zeichen, die Inter nicht hat (Emoji und Symbole, einfarbig): Symbola.
fn symbols() -> Option<&'static Face> {
    static SYM: OnceLock<Option<Face>> = OnceLock::new();
    SYM.get_or_init(|| {
        Face::load(&["/usr/share/fonts/truetype/ancient-scripts/Symbola_hint.ttf", "/usr/share/fonts/truetype/symbola/Symbola.ttf"])
    })
    .as_ref()
}

/// Zeile setzen: Inter, fehlende Zeichen aus Symbola. Variantenwähler (U+FE0F/FE0E) fallen weg,
/// sie haben keine Form.
fn line(s: &str, px: f32, main: &'static Face) -> nocta_text::Line<'static> {
    let s: String = s.chars().filter(|c| !matches!(c, '\u{FE0F}' | '\u{FE0E}' | '\u{200D}')).collect();
    main.line(&s, px, symbols())
}

/// Kann Nocta das Zeichen `c` zeichnen (Hauptschrift oder Symbola)?
pub fn renders(c: char) -> bool {
    font(Weight::Medium).is_some_and(|f| f.has(c)) || symbols().is_some_and(|f| f.has(c))
}

/// Breite von `s` in Pixeln.
pub fn measure(s: &str, px: f32, weight: Weight) -> f32 {
    font(weight).map_or(0.0, |f| line(s, px, f).width)
}

/// Kürzt `s` mit „…“ auf höchstens `max_w` Pixel.
pub fn ellipsize(s: &str, px: f32, weight: Weight, max_w: f32) -> String {
    if measure(s, px, weight) <= max_w {
        return s.to_string();
    }
    let mut t: String = s.to_string();
    while !t.is_empty() && measure(&format!("{t}…"), px, weight) > max_w {
        t.pop();
    }
    if t.is_empty() {
        String::new()
    } else {
        format!("{}…", t.trim_end())
    }
}

/// Zeichnet `s` ab `x` mit vertikaler Mitte `cy` (vormultipliziertes Alpha, Quelle über Ziel).
pub fn draw(pm: &mut Pixmap, s: &str, px: f32, weight: Weight, x: f32, cy: f32, color: Color) {
    let Some(f) = font(weight) else { return };
    let asc = f.font.horizontal_line_metrics(px).map_or(px * 0.8, |m| m.ascent);
    // Optische Mitte: Versalhöhe statt Zeilenhöhe (Ziffern und Großbuchstaben sitzen mittig)
    let cap = f.font.metrics('H', px).height as f32;
    let baseline = (cy - cap / 2.0 - (asc - cap)).round() as i32 + asc.ceil() as i32;
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let data = pm.pixels_mut();
    line(s, px, f).draw(x, baseline, |x, y, cov| {
        let a = cov as f32 / 255.0 * (color.a as f32 / 255.0);
        if a <= 0.0 || x < 0 || y < 0 || x >= w || y >= h {
            return;
        }
        let d = &mut data[(y * w + x) as usize];
        let inv = 1.0 - a;
        let mix = |c: u8, dc: u8| (c as f32 * a + dc as f32 * inv).round() as u8;
        let na = (a * 255.0 + d.alpha() as f32 * inv).round() as u8;
        let (r, gg, b) = (mix(color.r, d.red()), mix(color.g, d.green()), mix(color.b, d.blue()));
        *d = tiny_skia::PremultipliedColorU8::from_rgba(r.min(na), gg.min(na), b.min(na), na).unwrap_or(*d);
    });
}

#[cfg(test)]
mod fallback_tests {
    use super::*;

    #[test]
    fn emoji_runs_use_symbol_font_when_installed() {
        if symbols().is_none() || font(Weight::Medium).is_none() {
            eprintln!("übersprungen: Inter/DejaVu oder Symbola fehlt");
            return;
        }
        assert!(renders('🍵') && renders('🎮'));
        let w = |s| measure(s, 16.0, Weight::Medium);
        assert_eq!(w("Tee 🍵\u{FE0F} gut"), w("Tee 🍵 gut"), "Variantenwähler hat keine Breite");
        assert!(measure("🍵", 16.0, Weight::Medium) > 4.0, "Emoji hat eine Breite");
    }
}
