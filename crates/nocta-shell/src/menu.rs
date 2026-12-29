//! Kontextmenü der Shell (Dock, Leiste): eigene Layer-Fläche mit Namensraum `nocta-…-menu`.
//! Der Compositor gibt ihr Glas und schließt sie bei einem Klick daneben.

use crate::canvas::{fade, Canvas, Rect};
use crate::icons;
use crate::pages::Glyph;
use crate::text::Weight;
use nocta_design::tokens;

/// Ein Menüpunkt
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// Wählbarer Eintrag; `danger` färbt ihn rot (Beenden, Entfernen), `glyph` steht davor
    Item { label: String, danger: bool, glyph: Option<Glyph> },
    /// Nicht wählbare Zwischenüberschrift
    Heading(String),
    /// Trennlinie
    Separator,
}

impl Row {
    pub fn item(label: impl Into<String>) -> Self {
        Row::Item { label: label.into(), danger: false, glyph: None }
    }
    pub fn danger(label: impl Into<String>) -> Self {
        Row::Item { label: label.into(), danger: true, glyph: None }
    }
    /// Zeichen vor dem Eintrag. Hat ein Eintrag eines, rücken alle Einträge gleich weit ein.
    pub fn with_glyph(mut self, g: Glyph) -> Self {
        if let Row::Item { glyph, .. } = &mut self {
            *glyph = Some(g);
        }
        self
    }
    fn height(&self) -> f32 {
        match self {
            Row::Item { .. } => ROW,
            Row::Heading(_) => HEAD,
            Row::Separator => SEP,
        }
    }
}

pub const WIDTH: i32 = 216;
const PAD: f32 = 6.0;
const HEAD: f32 = 30.0;
const ROW: f32 = 34.0;
const SEP: f32 = 9.0;
/// Platz für ein Zeichen vor dem Text (Zeichen 16 px + Abstand)
const GLYPH_SPACE: f32 = 26.0;

/// Breite und Höhe; der Titel (falls vorhanden) ist eine eigene Zeile oben
pub fn size(title: Option<&str>, rows: &[Row]) -> (i32, i32) {
    let h = 2.0 * PAD + title.map_or(0.0, |_| HEAD + SEP) + rows.iter().map(Row::height).sum::<f32>();
    (WIDTH, h.ceil() as i32)
}

/// Index des wählbaren Eintrags unter (x, y), sonst None
pub fn hit(title: Option<&str>, rows: &[Row], x: f64, y: f64) -> Option<usize> {
    if x < 0.0 || x >= WIDTH as f64 {
        return None;
    }
    let mut y0 = (PAD + title.map_or(0.0, |_| HEAD + SEP)) as f64;
    for (i, r) in rows.iter().enumerate() {
        let y1 = y0 + r.height() as f64;
        if y >= y0 && y < y1 {
            return matches!(r, Row::Item { .. }).then_some(i);
        }
        y0 = y1;
    }
    None
}

fn separator(cv: &mut Canvas, y: f32, w: f32, px: f32) {
    // Eine Linie mit ganzen Gerätepixeln, sonst wird sie blass und breit
    let k = cv.k;
    let (top, thick) = (((y + SEP / 2.0 - 0.5) * k).round() / k, k.round().max(1.0) / k);
    cv.rrect(Rect::new(px, top, w - 2.0 * px, thick), 0.0, tokens().color("divider"));
}

/// Menü zeichnen (ARGB8888, transparent; Glas vom Compositor). `hover[i]` 0..1 je Zeile:
/// `k`: Gerätepixel je Punkt. Die Füllung wächst von links (DESIGN.md: gerichtete Füllung), die Schrift rückt leicht nach.
pub fn render(title: Option<&str>, rows: &[Row], hover: &[f32], k: f32) -> Canvas {
    let t = tokens();
    let (w, h) = size(title, rows);
    let mut cv = Canvas::new(w as f32, h as f32, k);
    let body = t.typography.size_body as f32;
    let px = t.spacing("md") as f32;
    let mut y = PAD;
    let glyphs = rows.iter().any(|r| matches!(r, Row::Item { glyph: Some(_), .. }));
    let indent = if glyphs { GLYPH_SPACE } else { 0.0 };
    if let Some(title) = title {
        let head = cv.ellipsize(title, body - 1.0, Weight::SemiBold, w as f32 - 2.0 * px);
        cv.text(&head, body - 1.0, Weight::SemiBold, px, y + HEAD / 2.0, t.color("text-tertiary"));
        y += HEAD;
        separator(&mut cv, y, w as f32, px);
        y += SEP;
    }
    for (i, r) in rows.iter().enumerate() {
        match r {
            Row::Separator => separator(&mut cv, y, w as f32, px),
            Row::Heading(s) => {
                let s = cv.ellipsize(s, body - 2.0, Weight::SemiBold, w as f32 - 2.0 * px);
                cv.text(&s, body - 2.0, Weight::SemiBold, px, y + HEAD / 2.0 + 2.0, t.color("text-tertiary"));
            }
            Row::Item { label, danger, glyph } => {
                let hv = hover.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                if hv > 0.001 {
                    let full = w as f32 - 2.0 * PAD;
                    if let Some(p) = icons::rounded(PAD, y + 2.0, full * (0.35 + 0.65 * hv), ROW - 4.0, t.radius("md") as f32) {
                        let (c, a) = if *danger { (t.color("danger"), 0.85 * hv) } else { (t.color("state-hover"), hv) };
                        cv.fill(&p, fade(c, a));
                    }
                }
                let color = match (*danger, hv > 0.5) {
                    (true, true) => t.color("text-on-danger"),
                    (true, false) => t.color("danger"),
                    _ => t.color("text-primary"),
                };
                if let Some(g) = glyph {
                    let gc = if *danger { color } else { crate::canvas::mix(t.color("text-secondary"), t.color("text-primary"), hv) };
                    crate::pages::glyph(&mut cv, *g, px + 8.0 + 2.0 * hv, y + ROW / 2.0, 0.95, gc);
                }
                let s = cv.ellipsize(label, body, Weight::Medium, w as f32 - 2.0 * px - 4.0 - indent);
                cv.text(&s, body, Weight::Medium, px + indent + 2.0 * hv, y + ROW / 2.0, color);
            }
        }
        y += r.height();
    }
    cv
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_items_are_hit() {
        let rows = vec![Row::item("A"), Row::Separator, Row::Heading("H".into()), Row::danger("B")];
        let (w, h) = size(Some("T"), &rows);
        assert_eq!(w, WIDTH);
        assert_eq!(hit(Some("T"), &rows, 10.0, 5.0), None, "Titel");
        let y_a = (PAD + HEAD + SEP + 1.0) as f64;
        assert_eq!(hit(Some("T"), &rows, 10.0, y_a), Some(0));
        assert_eq!(hit(Some("T"), &rows, 10.0, y_a + ROW as f64 + 2.0), None, "Trennlinie");
        assert_eq!(hit(Some("T"), &rows, 10.0, h as f64 - PAD as f64 - 1.0), Some(3));
        assert_eq!(hit(None, &rows, 10.0, PAD as f64 + 1.0), Some(0));
        assert_eq!(hit(None, &rows, -1.0, 20.0), None);
    }
}
