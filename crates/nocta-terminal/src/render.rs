//! Zeichnet den sichtbaren Teil eines `Term` in einen ARGB8888-Puffer (vormultipliziert, wie
//! wl_shm ihn erwartet). Der Fenstergrund bleibt durchsichtig: Das Glas zeichnet der Compositor
//! (wie bei den anderen Nocta-Fenstern); nur Zellen mit eigener Hintergrundfarbe werden gefüllt.

use crate::font::{Glyph, Mono};
use crate::palette;
use alacritty_terminal::index::Point;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Rgb};
use alacritty_terminal::Term;
use nocta_design::Color as Token;

pub struct Canvas<'a> {
    pub data: &'a mut [u8],
    pub width: usize,
    pub height: usize,
}

impl Canvas<'_> {
    pub fn clear(&mut self) {
        self.data.fill(0);
    }

    /// Rechteck mit Deckkraft `a` darüberlegen.
    pub fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, c: Rgb, a: f32) {
        let (x0, y0) = (x.max(0) as usize, y.max(0) as usize);
        let (x1, y1) = (((x + w).max(0) as usize).min(self.width), ((y + h).max(0) as usize).min(self.height));
        for yy in y0..y1 {
            for xx in x0..x1 {
                self.blend(xx, yy, c, a);
            }
        }
    }

    #[inline]
    fn blend(&mut self, x: usize, y: usize, c: Rgb, a: f32) {
        let i = (y * self.width + x) * 4;
        let p = &mut self.data[i..i + 4];
        let k = 1.0 - a;
        p[0] = (c.b as f32 * a + p[0] as f32 * k).round() as u8;
        p[1] = (c.g as f32 * a + p[1] as f32 * k).round() as u8;
        p[2] = (c.r as f32 * a + p[2] as f32 * k).round() as u8;
        p[3] = (255.0 * a + p[3] as f32 * k).round() as u8;
    }

    #[allow(clippy::too_many_arguments)] // Zeichen, Lage, Farbe – ein Struct brächte nichts
    fn glyph(&mut self, mono: &mut Mono, ch: char, bold: bool, x: i32, top: i32, c: Rgb, alpha: f32) {
        let baseline = top + mono.baseline;
        self.coverage(mono.glyph(ch, bold), x, baseline, c, alpha);
    }

    /// Gerasterte Glyphe auf die Grundlinie setzen
    pub fn coverage(&mut self, g: &Glyph, x: i32, baseline: i32, c: Rgb, alpha: f32) {
        let (gx, gy) = (x + g.left, baseline - g.top);
        for row in 0..g.height {
            let yy = gy + row as i32;
            if yy < 0 || yy as usize >= self.height {
                continue;
            }
            for col in 0..g.width {
                let xx = gx + col as i32;
                if xx < 0 || xx as usize >= self.width {
                    continue;
                }
                let a = g.coverage[row * g.width + col] as f32 / 255.0 * alpha;
                if a > 0.0 {
                    self.blend(xx as usize, yy as usize, c, a);
                }
            }
        }
    }

    /// Fläche mit geglätteter Kante: `dist` ist der Abstand zur Form (innen negativ)
    fn shape(&mut self, (x0, y0, x1, y1): (f32, f32, f32, f32), c: Token, alpha: f32, dist: impl Fn(f32, f32) -> f32) {
        let c = Rgb { r: c.r, g: c.g, b: c.b };
        let (xa, xb) = ((x0 - 1.0).max(0.0) as usize, ((x1 + 1.0).max(0.0) as usize).min(self.width));
        let (ya, yb) = ((y0 - 1.0).max(0.0) as usize, ((y1 + 1.0).max(0.0) as usize).min(self.height));
        for y in ya..yb {
            for x in xa..xb {
                let a = (0.5 - dist(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0) * alpha.min(1.0);
                if a > 0.0 {
                    self.blend(x, y, c, a);
                }
            }
        }
    }

    /// Rechteck mit runden Ecken (Gerätepixel, Zwischenwerte erlaubt); die Deckkraft kommt aus
    /// `alpha`, nicht aus der Farbe.
    #[allow(clippy::too_many_arguments)] // Lage, Radius, Farbe – ein Struct brächte nichts
    pub fn rounded(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Token, alpha: f32) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let r = r.min(w / 2.0).min(h / 2.0);
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        self.shape((x, y, x + w, y + h), c, alpha, |px, py| {
            let (dx, dy) = ((px - cx).abs() - (w / 2.0 - r), (py - cy).abs() - (h / 2.0 - r));
            dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r
        });
    }

    /// Linienzug mit runden Enden
    pub fn stroke(&mut self, pts: &[(f32, f32)], width: f32, c: Token, alpha: f32) {
        let r = width / 2.0;
        let min = pts.iter().fold((f32::MAX, f32::MAX), |m, p| (m.0.min(p.0), m.1.min(p.1)));
        let max = pts.iter().fold((f32::MIN, f32::MIN), |m, p| (m.0.max(p.0), m.1.max(p.1)));
        self.shape((min.0 - r, min.1 - r, max.0 + r, max.1 + r), c, alpha, |px, py| {
            let segment = |a: (f32, f32), b: (f32, f32)| {
                let (vx, vy) = (b.0 - a.0, b.1 - a.1);
                let t = (((px - a.0) * vx + (py - a.1) * vy) / (vx * vx + vy * vy).max(1e-6)).clamp(0.0, 1.0);
                (px - a.0 - t * vx).hypot(py - a.1 - t * vy)
            };
            pts.windows(2).map(|w| segment(w[0], w[1])).fold(f32::MAX, f32::min) - r
        });
    }
}

/// Innenabstand des Textes zum Fensterrand (wie foot: pad=14x12)
pub const PAD_X: usize = 14;
pub const PAD_Y: usize = 12;

/// Spalten und Zeilen, die in `width`×`height` Pufferpixel passen (`scale`: Puffer-Skalierung,
/// der Innenabstand wächst mit).
pub fn grid_size(mono: &Mono, width: usize, height: usize, scale: usize) -> (usize, usize) {
    let cols = width.saturating_sub(2 * PAD_X * scale) / mono.cell_w;
    let lines = height.saturating_sub(2 * PAD_Y * scale) / mono.cell_h;
    (cols.max(2), lines.max(1))
}

pub fn render<T: alacritty_terminal::event::EventListener>(
    term: &Term<T>,
    canvas: &mut Canvas,
    mono: &mut Mono,
    focused: bool,
    scale: usize,
) {
    canvas.clear();
    let content = term.renderable_content();
    let colors = content.colors;
    let over = |i: usize| colors[i];
    let offset = content.display_offset as i32;
    let (cw, ch) = (mono.cell_w as i32, mono.cell_h as i32);
    let (px, py) = ((PAD_X * scale) as i32, (PAD_Y * scale) as i32);
    let origin = |p: Point| (px + p.column.0 as i32 * cw, py + (p.line.0 + offset) * ch);
    // Linien (Unterstrich, Schreibmarke) wachsen mit der Skalierung
    let l = scale as i32;
    let selection = content.selection;
    for cell in content.display_iter {
        let flags = cell.flags;
        if flags.contains(Flags::WIDE_CHAR_SPACER) {
            continue;
        }
        let (x, y) = origin(cell.point);
        let width = if flags.contains(Flags::WIDE_CHAR) { 2 * cw } else { cw };
        let mut fg = cell.fg;
        let mut bg = cell.bg;
        if flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        let selected = selection.is_some_and(|s| s.contains(cell.point));
        let default_bg = matches!(bg, Color::Named(NamedColor::Background));
        if selected {
            canvas.fill(x, y, width, ch, palette::SELECTION, 1.0);
        } else if !default_bg {
            // Inverse Default-Farben: Hintergrund wird zur Schriftfarbe
            canvas.fill(x, y, width, ch, palette::resolve(bg, &over), 1.0);
        }
        if cell.c == ' ' || cell.c == '\0' || flags.contains(Flags::HIDDEN) {
            continue;
        }
        let fg_rgb = if flags.contains(Flags::INVERSE) && matches!(fg, Color::Named(NamedColor::Background)) {
            palette::BACKGROUND
        } else {
            palette::resolve(fg, &over)
        };
        let alpha = if flags.contains(Flags::DIM) { 0.66 } else { 1.0 };
        canvas.glyph(mono, cell.c, flags.contains(Flags::BOLD), x, y, fg_rgb, alpha);
        if flags.intersects(Flags::ALL_UNDERLINES) {
            canvas.fill(x, y + mono.baseline + 2 * l, width, l, fg_rgb, alpha);
        }
        if flags.contains(Flags::STRIKEOUT) {
            canvas.fill(x, y + ch / 2, width, l, fg_rgb, alpha);
        }
    }
    // Schreibmarke: schmaler Strich (Nocta-Stil), Block/Unterstrich wenn das Programm es will;
    // ohne Fokus nur ein hohler Rahmen.
    let cur = content.cursor;
    if cur.shape != CursorShape::Hidden {
        let (x, y) = origin(cur.point);
        let c = over(NamedColor::Cursor as usize).unwrap_or(palette::CURSOR);
        if !focused {
            canvas.fill(x, y, cw, l, c, 0.8);
            canvas.fill(x, y + ch - l, cw, l, c, 0.8);
            canvas.fill(x, y, l, ch, c, 0.8);
            canvas.fill(x + cw - l, y, l, ch, c, 0.8);
        } else {
            match cur.shape {
                CursorShape::Block => canvas.fill(x, y, cw, ch, c, 0.75),
                CursorShape::Underline => canvas.fill(x, y + ch - 2 * l, cw, 2 * l, c, 1.0),
                _ => canvas.fill(x, y + l, 2 * l, ch - 2 * l, c, 1.0),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::test::TermSize;
    use alacritty_terminal::term::Config;
    use alacritty_terminal::vte::ansi::Processor;

    fn term(bytes: &[u8]) -> Term<VoidListener> {
        let mut t = Term::new(Config::default(), &TermSize::new(20, 4), VoidListener);
        let mut p: Processor = Processor::new();
        p.advance(&mut t, bytes);
        t
    }

    fn px(buf: &[u8], w: usize, x: usize, y: usize) -> [u8; 4] {
        let i = (y * w + x) * 4;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    }

    #[test]
    fn draws_colored_text_and_background_cells() {
        let Some(mut mono) = Mono::load(15.0) else {
            eprintln!("ÜBERSPRUNGEN: keine Monospace-Schrift installiert");
            return;
        };
        // „A“ in Rot, danach ein Leerzeichen mit grünem Hintergrund (SGR 42)
        let t = term(b"\x1b[31mA\x1b[0m\x1b[42m \x1b[0m");
        let (w, h) = (2 * PAD_X + 20 * mono.cell_w, 2 * PAD_Y + 4 * mono.cell_h);
        let mut buf = vec![0u8; w * h * 4];
        render(&t, &mut Canvas { data: &mut buf, width: w, height: h }, &mut mono, true, 1);
        // Zelle 0: irgendwo rote Glyphenpixel
        let red = palette::indexed(1);
        let mut found = false;
        for y in PAD_Y..PAD_Y + mono.cell_h {
            for x in PAD_X..PAD_X + mono.cell_w {
                let p = px(&buf, w, x, y);
                if p[3] > 200 && p[2] == red.r && p[1] == red.g {
                    found = true;
                }
            }
        }
        assert!(found, "rote Glyphe gezeichnet");
        // Zelle 1: voll grün gefüllt
        let green = palette::indexed(2);
        let mid = px(&buf, w, PAD_X + mono.cell_w + mono.cell_w / 2, PAD_Y + mono.cell_h / 2);
        assert_eq!(mid, [green.b, green.g, green.r, 255]);
        // Hintergrund außerhalb bleibt durchsichtig (Glas vom Compositor)
        assert_eq!(px(&buf, w, w - 2, h - 2), [0, 0, 0, 0]);
    }

    #[test]
    fn grid_size_respects_padding() {
        let Some(mono) = Mono::load(15.0) else { return };
        let (c, l) = grid_size(&mono, 2 * PAD_X + 80 * mono.cell_w + 3, 2 * PAD_Y + 24 * mono.cell_h, 1);
        assert_eq!((c, l), (80, 24));
    }
}
