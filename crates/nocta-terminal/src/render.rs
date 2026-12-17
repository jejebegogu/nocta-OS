//! Zeichnet den sichtbaren Teil eines `Term` in einen ARGB8888-Puffer (vormultipliziert, wie
//! wl_shm ihn erwartet). Der Fenstergrund bleibt durchsichtig: Das Glas zeichnet der Compositor
//! (wie bei den anderen Nocta-Fenstern); nur Zellen mit eigener Hintergrundfarbe werden gefüllt.

use crate::font::Mono;
use crate::palette;
use alacritty_terminal::index::Point;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Rgb};
use alacritty_terminal::Term;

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
        let g = mono.glyph(ch, bold);
        let (gx, gy) = (x + g.left, baseline - g.top);
        let (w, h) = (g.width, g.height);
        // Abdeckung kopieren, damit `self` frei ist (Glyphen sind klein)
        let cov = g.coverage.clone();
        for row in 0..h {
            let yy = gy + row as i32;
            if yy < 0 || yy as usize >= self.height {
                continue;
            }
            for col in 0..w {
                let xx = gx + col as i32;
                if xx < 0 || xx as usize >= self.width {
                    continue;
                }
                let a = cov[row * w + col] as f32 / 255.0 * alpha;
                if a > 0.0 {
                    self.blend(xx as usize, yy as usize, c, a);
                }
            }
        }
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

/// Höhe der Tableiste (logisch); erscheint erst ab zwei Tabs.
pub const TAB_H: usize = 30;

/// Tab unter x (Gerätepixel) in einer Leiste der Breite `width` mit `n` Tabs.
pub fn tab_at(x: usize, width: usize, n: usize, scale: usize) -> Option<usize> {
    let tw = tab_width(width, n, scale);
    (n > 0 && tw > 0).then(|| x / tw).filter(|i| *i < n)
}

fn tab_width(width: usize, n: usize, scale: usize) -> usize {
    (width / n.max(1)).min(220 * scale)
}

/// Tableiste oben im Fenster: aktiver Tab als helle Glasfläche mit Akzentstrich, Titel gekürzt.
pub fn tab_bar(canvas: &mut Canvas, mono: &mut Mono, titles: &[String], active: usize, scale: usize) {
    let s = scale as i32;
    let h = (TAB_H * scale) as i32;
    let tw = tab_width(canvas.width, titles.len(), scale) as i32;
    // feine Trennlinie zum Terminalbereich
    canvas.fill(0, h - s, canvas.width as i32, s, palette::FOREGROUND, 0.08);
    for (i, t) in titles.iter().enumerate() {
        let x = i as i32 * tw;
        if i == active {
            canvas.fill(x + 4 * s, 4 * s, tw - 8 * s, h - 8 * s, palette::FOREGROUND, 0.09);
            canvas.fill(x + 12 * s, h - 3 * s, tw - 24 * s, 2 * s, palette::CURSOR, 1.0);
        } else if i + 1 != active && i + 1 < titles.len() {
            canvas.fill(x + tw - s, 9 * s, s, h - 18 * s, palette::FOREGROUND, 0.12);
        }
        // Titel: so viele Zeichen, wie hineinpassen, sonst mit „…“ gekürzt
        let pad = 14 * s;
        let room = ((tw - 2 * pad).max(0) / mono.cell_w as i32) as usize;
        let chars: Vec<char> = t.chars().collect();
        let text: String = if chars.len() > room && room > 1 {
            chars[..room - 1].iter().collect::<String>() + "…"
        } else {
            chars.iter().take(room).collect()
        };
        let top = (h - mono.cell_h as i32) / 2;
        let alpha = if i == active { 1.0 } else { 0.6 };
        for (k, c) in text.chars().enumerate() {
            canvas.glyph(mono, c, false, x + pad + k as i32 * mono.cell_w as i32, top, palette::FOREGROUND, alpha);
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
    fn tab_hit_testing() {
        assert_eq!(tab_at(10, 800, 3, 1), Some(0));
        assert_eq!(tab_at(230, 800, 3, 1), Some(1));
        assert_eq!(tab_at(700, 800, 3, 1), None); // rechts neben dem letzten Tab
        assert_eq!(tab_at(500, 800, 3, 2), Some(1));
    }

    #[test]
    fn grid_size_respects_padding() {
        let Some(mono) = Mono::load(15.0) else { return };
        let (c, l) = grid_size(&mono, 2 * PAD_X + 80 * mono.cell_w + 3, 2 * PAD_Y + 24 * mono.cell_h, 1);
        assert_eq!((c, l), (80, 24));
    }
}
