//! Textsatz mit Inter (fontdue) auf tiny-skia-Pixmaps.

use nocta_design::Color;
use std::sync::OnceLock;
use tiny_skia::Pixmap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Light,
    Medium,
    SemiBold,
}

fn load(candidates: &[&str]) -> Option<fontdue::Font> {
    candidates.iter().find_map(|p| fontdue::Font::from_bytes(std::fs::read(p).ok()?, fontdue::FontSettings::default()).ok())
}

/// Inter in der gewünschten Stärke (Fallback DejaVu Sans). `None` ohne installierte Schrift.
pub fn font(weight: Weight) -> Option<&'static fontdue::Font> {
    static LIGHT: OnceLock<Option<fontdue::Font>> = OnceLock::new();
    static MEDIUM: OnceLock<Option<fontdue::Font>> = OnceLock::new();
    static SEMIBOLD: OnceLock<Option<fontdue::Font>> = OnceLock::new();
    let fallback = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf";
    match weight {
        Weight::Light => LIGHT.get_or_init(|| {
            load(&["/usr/share/fonts/opentype/inter/Inter-Light.otf", "/usr/share/fonts/truetype/inter/Inter-Light.ttf", fallback])
        }),
        Weight::Medium => MEDIUM.get_or_init(|| {
            load(&["/usr/share/fonts/opentype/inter/Inter-Medium.otf", "/usr/share/fonts/truetype/inter/Inter-Medium.ttf", fallback])
        }),
        Weight::SemiBold => SEMIBOLD.get_or_init(|| {
            load(&["/usr/share/fonts/opentype/inter/Inter-SemiBold.otf", "/usr/share/fonts/truetype/inter/Inter-SemiBold.ttf", fallback])
        }),
    }
    .as_ref()
}

/// Ersatzschrift für Zeichen, die Inter nicht hat (Emoji und Symbole, einfarbig): Symbola.
fn symbols() -> Option<&'static fontdue::Font> {
    static SYM: OnceLock<Option<fontdue::Font>> = OnceLock::new();
    SYM.get_or_init(|| {
        load(&["/usr/share/fonts/truetype/ancient-scripts/Symbola_hint.ttf", "/usr/share/fonts/truetype/symbola/Symbola.ttf"])
    })
    .as_ref()
}

/// `s` in Abschnitte (Text, Schriftindex) teilen: 0 = Hauptschrift, 1 = Symbola für Zeichen, die
/// nur dort vorkommen. Variantenwähler (U+FE0F/FE0E) fallen weg, sie haben keine Form.
fn runs(s: &str, main: &fontdue::Font, sym: Option<&fontdue::Font>) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for c in s.chars().filter(|c| !matches!(c, '\u{FE0F}' | '\u{FE0E}' | '\u{200D}')) {
        let idx = match sym {
            Some(y) if main.lookup_glyph_index(c) == 0 && y.lookup_glyph_index(c) != 0 => 1,
            _ => 0,
        };
        match out.last_mut() {
            Some((t, i)) if *i == idx => t.push(c),
            _ => out.push((c.to_string(), idx)),
        }
    }
    out
}

/// Layout mit Ersatzschrift aufbauen; liefert die Schriften in Indexreihenfolge.
fn layout_runs<'a>(layout: &mut fontdue::layout::Layout, s: &str, px: f32, main: &'a fontdue::Font) -> Vec<&'a fontdue::Font> {
    use fontdue::layout::TextStyle;
    let sym = symbols();
    let fonts: Vec<&fontdue::Font> = match sym {
        Some(y) => vec![main, y],
        None => vec![main],
    };
    for (t, i) in runs(s, main, sym) {
        layout.append(&fonts, &TextStyle::new(&t, px, i));
    }
    fonts
}

/// Kann Nocta das Zeichen `c` zeichnen (Hauptschrift oder Symbola)?
pub fn renders(c: char) -> bool {
    font(Weight::Medium).is_some_and(|f| f.lookup_glyph_index(c) != 0) || symbols().is_some_and(|f| f.lookup_glyph_index(c) != 0)
}

/// Breite von `s` in Pixeln.
pub fn measure(s: &str, px: f32, weight: Weight) -> f32 {
    use fontdue::layout::{CoordinateSystem, Layout};
    let Some(f) = font(weight) else { return 0.0 };
    let mut l = Layout::new(CoordinateSystem::PositiveYDown);
    let fonts = layout_runs(&mut l, s, px, f);
    l.glyphs().last().map_or(0.0, |g| g.x + fonts[g.font_index].metrics(g.parent, px).advance_width)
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
    use fontdue::layout::{CoordinateSystem, Layout, LayoutSettings};
    let Some(f) = font(weight) else { return };
    let (asc, desc) = f.horizontal_line_metrics(px).map(|m| (m.ascent, m.descent)).unwrap_or((px * 0.8, -px * 0.2));
    // Optische Mitte: Versalhöhe statt Zeilenhöhe (Ziffern und Großbuchstaben sitzen mittig)
    let cap = f.metrics('H', px).height as f32;
    let mut layout = Layout::new(CoordinateSystem::PositiveYDown);
    layout.reset(&LayoutSettings { x: x.round(), y: (cy - cap / 2.0 - (asc - cap)).round(), ..LayoutSettings::default() });
    let _ = desc;
    let fonts = layout_runs(&mut layout, s, px, f);
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let data = pm.pixels_mut();
    for g in layout.glyphs() {
        if g.width == 0 {
            continue;
        }
        let (_, cov) = fonts[g.font_index].rasterize_config(g.key);
        for gy in 0..g.height {
            for gx in 0..g.width {
                let a = cov[gy * g.width + gx] as f32 / 255.0 * (color.a as f32 / 255.0);
                let (x, y) = (g.x as i32 + gx as i32, g.y as i32 + gy as i32);
                if a <= 0.0 || x < 0 || y < 0 || x >= w || y >= h {
                    continue;
                }
                let d = &mut data[(y * w + x) as usize];
                let inv = 1.0 - a;
                let mix = |c: u8, dc: u8| (c as f32 * a + dc as f32 * inv).round() as u8;
                let na = (a * 255.0 + d.alpha() as f32 * inv).round() as u8;
                let (r, gg, b) = (mix(color.r, d.red()), mix(color.g, d.green()), mix(color.b, d.blue()));
                *d = tiny_skia::PremultipliedColorU8::from_rgba(r.min(na), gg.min(na), b.min(na), na).unwrap_or(*d);
            }
        }
    }
}

#[cfg(test)]
mod fallback_tests {
    use super::*;

    #[test]
    fn emoji_runs_use_symbol_font_when_installed() {
        let (Some(main), Some(sym)) = (font(Weight::Medium), symbols()) else {
            eprintln!("übersprungen: Inter/DejaVu oder Symbola fehlt");
            return;
        };
        let r = runs("Tee 🍵\u{FE0F} und 🎮 gut", main, Some(sym));
        assert_eq!(r.iter().map(|(_, i)| *i).collect::<Vec<_>>(), [0, 1, 0, 1, 0]);
        assert!(r.iter().all(|(t, _)| !t.contains('\u{FE0F}')));
        assert!(measure("🍵", 16.0, Weight::Medium) > 4.0, "Emoji hat eine Breite");
    }
}
