//! Kontextmenü der Shell (Dock, Leiste): eigene Layer-Fläche mit Namensraum `nocta-…-menu`.
//! Der Compositor gibt ihr Glas und schließt sie bei einem Klick daneben.

use crate::icons;
use crate::pages::{glyph_on, Glyph};
use crate::text::{self, Weight};
use nocta_design::{tokens, Color};
use tiny_skia::{Pixmap, Transform};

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

fn paint(c: Color, a: f32) -> tiny_skia::Paint<'static> {
    let mut p = tiny_skia::Paint::default();
    p.anti_alias = true;
    p.set_color(tiny_skia::Color::from_rgba8(c.r, c.g, c.b, (c.a as f32 * a).round() as u8));
    p
}

fn separator(pm: &mut Pixmap, y: f32, w: f32, px: f32) {
    if let Some(r) = tiny_skia::Rect::from_xywh(px, y + SEP / 2.0 - 0.5, w - 2.0 * px, 1.0) {
        pm.fill_rect(r, &paint(tokens().color("divider"), 1.0), Transform::identity(), None);
    }
}

/// Menü zeichnen (ARGB8888, transparent; Glas vom Compositor). `hover[i]` 0..1 je Zeile:
/// Die Füllung wächst von links (DESIGN.md: gerichtete Füllung), die Schrift rückt leicht nach.
pub fn render(title: Option<&str>, rows: &[Row], hover: &[f32]) -> (i32, i32, Vec<u8>) {
    let t = tokens();
    let (w, h) = size(title, rows);
    let mut pm = Pixmap::new(w as u32, h as u32).unwrap();
    let body = t.typography.size_body as f32;
    let px = t.spacing("md") as f32;
    let mut y = PAD;
    let glyphs = rows.iter().any(|r| matches!(r, Row::Item { glyph: Some(_), .. }));
    let indent = if glyphs { GLYPH_SPACE } else { 0.0 };
    if let Some(title) = title {
        let head = text::ellipsize(title, body - 1.0, Weight::SemiBold, w as f32 - 2.0 * px);
        text::draw(&mut pm, &head, body - 1.0, Weight::SemiBold, px, y + HEAD / 2.0, t.color("text-tertiary"));
        y += HEAD;
        separator(&mut pm, y, w as f32, px);
        y += SEP;
    }
    for (i, r) in rows.iter().enumerate() {
        match r {
            Row::Separator => separator(&mut pm, y, w as f32, px),
            Row::Heading(s) => {
                let s = text::ellipsize(s, body - 2.0, Weight::SemiBold, w as f32 - 2.0 * px);
                text::draw(&mut pm, &s, body - 2.0, Weight::SemiBold, px, y + HEAD / 2.0 + 2.0, t.color("text-tertiary"));
            }
            Row::Item { label, danger, glyph } => {
                let hv = hover.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                if hv > 0.001 {
                    let full = w as f32 - 2.0 * PAD;
                    if let Some(p) = icons::rounded(PAD, y + 2.0, full * (0.35 + 0.65 * hv), ROW - 4.0, t.radius("md") as f32) {
                        let (c, a) = if *danger { (t.color("danger"), 0.85 * hv) } else { (t.color("state-hover"), hv) };
                        pm.fill_path(&p, &paint(c, a), tiny_skia::FillRule::Winding, Transform::identity(), None);
                    }
                }
                let color = match (*danger, hv > 0.5) {
                    (true, true) => t.color("text-on-danger"),
                    (true, false) => t.color("danger"),
                    _ => t.color("text-primary"),
                };
                if let Some(g) = glyph {
                    let gc = if *danger { color } else { crate::canvas::mix(t.color("text-secondary"), t.color("text-primary"), hv) };
                    glyph_on(&mut pm, *g, px + 8.0 + 2.0 * hv, y + ROW / 2.0, 0.95, gc);
                }
                let s = text::ellipsize(label, body, Weight::Medium, w as f32 - 2.0 * px - 4.0 - indent);
                text::draw(&mut pm, &s, body, Weight::Medium, px + indent + 2.0 * hv, y + ROW / 2.0, color);
            }
        }
        y += r.height();
    }
    let mut out = pm.data().to_vec();
    for p in out.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    (w, h, out)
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
