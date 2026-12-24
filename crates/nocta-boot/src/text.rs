//! Text mit Inter (eingebettete Teilmenge). Glyphen werden einmal je Größe gerastert.
use crate::gfx::{Canvas, Color, Mask, Rect};
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use alloc::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Weight {
    Light,
    Regular,
    SemiBold,
}

struct Glyph {
    mask: Mask,
    dx: i32,
    dy: i32,
    /// Vorschub in 1/64 Pixeln
    adv: i32,
}

pub struct Text {
    fonts: [FontRef<'static>; 3],
    cache: BTreeMap<(Weight, i32, char), Glyph>,
}

impl Default for Text {
    fn default() -> Self {
        Self::new()
    }
}

impl Text {
    pub fn new() -> Text {
        let f = |b: &'static [u8]| FontRef::try_from_slice(b).expect("eingebettete Schrift");
        Text {
            fonts: [
                f(include_bytes!("../fonts/Inter-Light.otf")),
                f(include_bytes!("../fonts/Inter-Regular.otf")),
                f(include_bytes!("../fonts/Inter-SemiBold.otf")),
            ],
            cache: BTreeMap::new(),
        }
    }

    fn glyph(&mut self, w: Weight, size: i32, c: char) -> &Glyph {
        let font = &self.fonts[w as usize];
        self.cache.entry((w, size, c)).or_insert_with(|| {
            // ab_glyph misst von Ober- bis Unterlänge; gemeint ist die Schriftgröße (em)
            let em = font.units_per_em().unwrap_or(2048.0);
            let scale = PxScale::from(size as f32 * font.height_unscaled() / em);
            let id = font.glyph_id(c);
            let adv = (font.as_scaled(scale).h_advance(id) * 64.0) as i32;
            match font.outline_glyph(id.with_scale(scale)) {
                Some(o) => {
                    let b = o.px_bounds();
                    let mut m = Mask::new(b.width() as i32, b.height() as i32);
                    let w = m.w as usize;
                    o.draw(|x, y, v| m.a[y as usize * w + x as usize] = (v * 255.0).clamp(0.0, 255.0) as u8);
                    Glyph { mask: m, dx: b.min.x as i32, dy: b.min.y as i32, adv }
                }
                None => Glyph { mask: Mask::new(0, 0), dx: 0, dy: 0, adv },
            }
        })
    }

    pub fn width(&mut self, w: Weight, size: i32, s: &str) -> i32 {
        s.chars().map(|c| self.glyph(w, size, c).adv).sum::<i32>() / 64
    }

    /// Text ab x auf der Grundlinie y; liefert die Breite
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, cv: &mut Canvas, w: Weight, size: i32, x: i32, y: i32, s: &str, c: Color, alpha: i32) -> i32 {
        let clip = cv.rect();
        self.draw_clip(cv, w, size, x, y, s, c, alpha, clip)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_clip(&mut self, cv: &mut Canvas, w: Weight, size: i32, x: i32, y: i32, s: &str, c: Color, alpha: i32, clip: Rect) -> i32 {
        let mut pen = 0;
        for ch in s.chars() {
            let g = self.glyph(w, size, ch);
            cv.mask_clip(&g.mask, x + pen / 64 + g.dx, y + g.dy, c, alpha, clip);
            pen += g.adv;
        }
        pen / 64
    }

    /// Kürzt mit „…“, bis der Text in `max` Pixel passt
    pub fn fit(&mut self, w: Weight, size: i32, s: &str, max: i32) -> alloc::string::String {
        let mut out = alloc::string::String::from(s);
        if self.width(w, size, s) <= max {
            return out;
        }
        while !out.is_empty() {
            out.pop();
            let t = alloc::format!("{}…", out.trim_end());
            if self.width(w, size, &t) <= max {
                return t;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_and_shortens() {
        let mut t = Text::new();
        let w = t.width(Weight::Regular, 20, "Windows");
        assert!((70..100).contains(&w), "{w}");
        assert_eq!(t.fit(Weight::Regular, 20, "Windows", 200), "Windows");
        let s = t.fit(Weight::Regular, 20, "Ein sehr langer Name eines Systems", 120);
        assert!(s.ends_with('…') && t.width(Weight::Regular, 20, &s) <= 120);
    }

    #[test]
    fn embedded_font_has_our_characters() {
        let t = Text::new();
        for f in &t.fonts {
            for c in "Wähle ÄÖÜß „Nocta“ – ← → ↑ ↓ ↵ · …".chars().filter(|c| *c != ' ') {
                assert_ne!(f.glyph_id(c).0, 0, "Zeichen {c} fehlt");
            }
        }
    }
}
