//! Rasterung des Fenster-Chroms (Titelleiste, Knöpfe, Schatten) auf der CPU.
//!
//! Die Bilder werden als Textur hochgeladen und funktionieren so mit jedem Renderer
//! (Pixman und GLES). Ausgabeformat: ARGB8888 (Little Endian: B, G, R, A), vormultipliziertes Alpha.
//! Ergebnisse werden pro Fenster zwischengespeichert und nur bei Änderung neu gerastert.

use nocta_design::{tokens, Color};
use std::sync::OnceLock;
use tiny_skia::{FillRule, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Maximize,
    Close,
}

/// Knopf-Mittelpunkte relativ zur Titelleiste (x von links, y von oben) für eine Breite `w`.
/// Rechts angeordnet (DESIGN.md): […] [Maximieren] [Schließen].
pub fn button_centers(w: i32) -> [(Button, f32, f32); 2] {
    let t = tokens();
    let h = t.window.titlebar_height as f32;
    let size = t.window.control_size as f32;
    let gap = t.spacing("sm") as f32;
    let right = w as f32 - t.spacing("md") as f32 - size / 2.0;
    [
        (Button::Maximize, right - size - gap, h / 2.0),
        (Button::Close, right, h / 2.0),
    ]
}

/// Welcher Knopf liegt an Position (x, y) relativ zur Titelleiste? Trefferradius etwas größer als
/// der sichtbare Kreis (Fitts' Gesetz).
pub fn button_at(w: i32, x: f64, y: f64) -> Option<Button> {
    let r = tokens().window.control_size as f64 / 2.0 + 3.0;
    button_centers(w)
        .into_iter()
        .find(|(_, cx, cy)| (x - *cx as f64).hypot(y - *cy as f64) <= r)
        .map(|(b, _, _)| b)
}

fn sk_color(c: Color) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8(c.r, c.g, c.b, c.a)
}

fn paint(c: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(sk_color(c));
    p.anti_alias = true;
    p
}

/// Rechteck mit individuellen Eckradien (oben links, oben rechts, unten rechts, unten links).
pub fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: [f32; 4]) -> Option<Path> {
    const K: f32 = 0.552_284_8; // Bézier-Näherung des Viertelkreises
    let [tl, tr, br, bl] = r.map(|v| v.min(w / 2.0).min(h / 2.0).max(0.0));
    let mut pb = PathBuilder::new();
    pb.move_to(x + tl, y);
    pb.line_to(x + w - tr, y);
    pb.cubic_to(
        x + w - tr + tr * K,
        y,
        x + w,
        y + tr - tr * K,
        x + w,
        y + tr,
    );
    pb.line_to(x + w, y + h - br);
    pb.cubic_to(
        x + w,
        y + h - br + br * K,
        x + w - br + br * K,
        y + h,
        x + w - br,
        y + h,
    );
    pb.line_to(x + bl, y + h);
    pb.cubic_to(
        x + bl - bl * K,
        y + h,
        x,
        y + h - bl + bl * K,
        x,
        y + h - bl,
    );
    pb.line_to(x, y + tl);
    pb.cubic_to(x, y + tl - tl * K, x + tl - tl * K, y, x + tl, y);
    pb.close();
    pb.finish()
}

/// Pixmap (RGBA, vormultipliziert) → ARGB8888-Bytes (B, G, R, A).
pub fn to_argb8888(p: &Pixmap) -> Vec<u8> {
    let mut out = p.data().to_vec();
    for px in out.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    out
}

// ---- Schrift ---------------------------------------------------------------------------------

const FONT_CANDIDATES: &[&str] = &[
    "/usr/share/fonts/opentype/inter/Inter-Medium.otf",
    "/usr/share/fonts/truetype/inter/Inter-Medium.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
];

/// UI-Schrift (Inter Medium, Fallback DejaVu Sans). `None`, wenn keine Schrift installiert ist –
/// dann wird kein Titel gezeichnet (Fenster bleiben bedienbar).
pub fn ui_font() -> Option<&'static fontdue::Font> {
    static FONT: OnceLock<Option<fontdue::Font>> = OnceLock::new();
    FONT.get_or_init(|| {
        FONT_CANDIDATES.iter().find_map(|p| {
            let data = std::fs::read(p).ok()?;
            match fontdue::Font::from_bytes(data, fontdue::FontSettings::default()) {
                Ok(f) => Some(f),
                Err(e) => {
                    tracing::warn!("Schrift {p} nicht nutzbar: {e}");
                    None
                }
            }
        })
    })
    .as_ref()
}

/// Zeichnet `text` horizontal zentriert in [x0, x1] mit vertikaler Mitte `cy`.
/// Zu lange Titel werden mit „…“ gekürzt.
fn draw_text(pm: &mut Pixmap, text: &str, px: f32, x0: f32, x1: f32, cy: f32, color: Color) {
    use fontdue::layout::{CoordinateSystem, Layout, LayoutSettings, TextStyle};
    let Some(font) = ui_font() else { return };
    let max_w = (x1 - x0).max(0.0);
    // Breite so messen, wie das Layout tatsächlich setzt (fontdue rundet Glyphpositionen).
    let measure = |s: &str| -> f32 {
        let mut l = Layout::new(CoordinateSystem::PositiveYDown);
        l.append(&[font], &TextStyle::new(s, px, 0));
        l.glyphs()
            .last()
            .map_or(0.0, |g| g.x + font.metrics(g.parent, px).advance_width)
    };
    let mut s = text.to_string();
    if measure(&s) > max_w {
        while !s.is_empty() && measure(&format!("{s}…")) > max_w {
            s.pop();
        }
        s.push('…');
    }
    let width = measure(&s);
    let mut layout = Layout::new(CoordinateSystem::PositiveYDown);
    let lm = font
        .horizontal_line_metrics(px)
        .map(|m| (m.ascent, m.descent))
        .unwrap_or((px * 0.8, -px * 0.2));
    let text_h = lm.0 - lm.1;
    layout.reset(&LayoutSettings {
        x: x0 + (max_w - width) / 2.0,
        y: cy - text_h / 2.0,
        ..LayoutSettings::default()
    });
    layout.append(&[font], &TextStyle::new(&s, px, 0));
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let data = pm.pixels_mut();
    for g in layout.glyphs() {
        if g.width == 0 {
            continue;
        }
        let (_, cov) = font.rasterize_config(g.key);
        for gy in 0..g.height {
            for gx in 0..g.width {
                let a = cov[gy * g.width + gx] as f32 / 255.0 * (color.a as f32 / 255.0);
                if a <= 0.0 {
                    continue;
                }
                let (x, y) = (g.x as i32 + gx as i32, g.y as i32 + gy as i32);
                if x < 0 || y < 0 || x >= w || y >= h {
                    continue;
                }
                let d = &mut data[(y * w + x) as usize];
                // Quelle-über-Ziel mit vormultipliziertem Alpha
                let blend = |s: u8, dv: u8| (s as f32 * a + dv as f32 * (1.0 - a)).round() as u8;
                let na = (a * 255.0 + d.alpha() as f32 * (1.0 - a)).round() as u8;
                let (r, gg, b) = (
                    blend(color.r, d.red()),
                    blend(color.g, d.green()),
                    blend(color.b, d.blue()),
                );
                *d = tiny_skia::PremultipliedColorU8::from_rgba(
                    r.min(na),
                    gg.min(na),
                    b.min(na),
                    na,
                )
                .unwrap_or(*d);
            }
        }
    }
}

// ---- Titelleiste ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitlebarKey {
    pub width: i32,
    pub title: String,
    pub active: bool,
    pub hover: Option<Button>,
    pub maximized: bool,
}

/// Rastert die Titelleiste (Breite × titlebar-height) mit abgerundeten oberen Ecken.
pub fn titlebar(key: &TitlebarKey) -> Vec<u8> {
    let t = tokens();
    let h = t.window.titlebar_height as i32;
    let w = key.width.max(1);
    let mut pm = Pixmap::new(w as u32, h as u32).expect("Titelleiste > 0");
    let bg = t.color("background");
    let bar = if key.active {
        t.color("surface-raised")
    } else {
        t.color("surface")
    }
    .over(bg);
    let r = if key.maximized {
        0.0
    } else {
        t.radius("lg") as f32
    };
    if let Some(path) = rounded_rect(0.0, 0.0, w as f32, h as f32, [r, r, 0.0, 0.0]) {
        pm.fill_path(
            &path,
            &paint(bar),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    // Trennlinie zum Inhalt
    if let Some(rect) = tiny_skia::Rect::from_xywh(0.0, h as f32 - 1.0, w as f32, 1.0) {
        pm.fill_rect(
            rect,
            &paint(t.color("divider")),
            Transform::identity(),
            None,
        );
    }

    // Knöpfe
    let size = t.window.control_size as f32;
    let mut text_right = w as f32;
    for (b, cx, cy) in button_centers(w) {
        text_right = text_right.min(cx - size);
        let hovered = key.hover == Some(b);
        let fill = match (b, key.active || hovered) {
            (Button::Close, true) => t.color("danger"),
            (Button::Maximize, true) => t.color("accent"),
            (_, false) => t.color("text-disabled"),
        };
        let mut pb = PathBuilder::new();
        pb.push_circle(cx, cy, size / 2.0);
        if let Some(c) = pb.finish() {
            pm.fill_path(
                &c,
                &paint(fill),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        if hovered {
            // Symbol nur bei Hover (DESIGN.md)
            let glyph = t.color("background");
            let mut stroke = Stroke::default();
            stroke.width = 1.5;
            stroke.line_cap = tiny_skia::LineCap::Round;
            let s = size * 0.22;
            let mut pb = PathBuilder::new();
            match b {
                Button::Close => {
                    pb.move_to(cx - s, cy - s);
                    pb.line_to(cx + s, cy + s);
                    pb.move_to(cx + s, cy - s);
                    pb.line_to(cx - s, cy + s);
                }
                Button::Maximize => {
                    pb.move_to(cx - s, cy + s);
                    pb.line_to(cx + s, cy - s);
                    pb.move_to(cx - s * 0.2, cy - s);
                    pb.line_to(cx + s, cy - s);
                    pb.line_to(cx + s, cy + s * 0.2);
                }
            }
            if let Some(p) = pb.finish() {
                pm.stroke_path(&p, &paint(glyph), &stroke, Transform::identity(), None);
            }
        }
    }

    // Titel, zentriert über die ganze Breite, aber nie unter den Knöpfen
    let margin = t.spacing("xl") as f32;
    let span = (text_right - margin).min(w as f32 - margin) - margin;
    let center_span_left = (w as f32 - span) / 2.0;
    let x0 = center_span_left.max(margin);
    let x1 = (x0 + span).min(text_right - t.spacing("sm") as f32);
    let color = if key.active {
        t.color("text-primary")
    } else {
        t.color("text-secondary")
    };
    draw_text(
        &mut pm,
        &key.title,
        t.typography.size_body as f32,
        x0,
        x1,
        h as f32 / 2.0,
        color,
    );
    to_argb8888(&pm)
}

// ---- Schatten + Kontur ------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameKey {
    pub width: i32,
    pub height: i32,
    pub active: bool,
    pub maximized: bool,
}

/// Ergebnis der Schattenrasterung: Bild + Versatz der linken oberen Ecke relativ zur
/// linken oberen Ecke des Fensters (inkl. Titelleiste).
pub struct Frame {
    pub pixels: Vec<u8>,
    pub size: (i32, i32),
    pub offset: (i32, i32),
}

/// Schatten (weich, aus Tokens) und 1-px-Kontur um ein Fenster der Außengröße w×h.
pub fn frame(key: &FrameKey) -> Frame {
    let t = tokens();
    let (shadow, color) = &t.shadows[if key.active {
        "window-active"
    } else {
        "window-inactive"
    }];
    let blur = if key.maximized { 0.0 } else { shadow.blur };
    let pad = (blur.ceil() as i32) + shadow.y.abs().ceil() as i32 + 2;
    let (w, h) = (key.width.max(1), key.height.max(1));
    let (pw, ph) = (w + 2 * pad, h + 2 * pad);
    let r = if key.maximized {
        0.0
    } else {
        t.radius("lg") as f32
    };
    let mut pm = Pixmap::new(pw as u32, ph as u32).expect("Rahmen > 0");

    if blur > 0.0 {
        // Schattenmaske: Fensterform, um offset-y verschoben, dann weichgezeichnet (3× Boxblur ≈ Gauß).
        let mut mask = vec![0f32; (pw * ph) as usize];
        let mut shape = Pixmap::new(pw as u32, ph as u32).unwrap();
        if let Some(p) = rounded_rect(
            pad as f32,
            pad as f32 + shadow.y,
            w as f32,
            h as f32,
            [r, r, 0.0, 0.0],
        ) {
            let mut white = Paint::default();
            white.set_color_rgba8(255, 255, 255, 255);
            white.anti_alias = true;
            shape.fill_path(&p, &white, FillRule::Winding, Transform::identity(), None);
        }
        for (m, px) in mask.iter_mut().zip(shape.pixels()) {
            *m = px.alpha() as f32 / 255.0;
        }
        let radius = ((blur / 2.0) / 3.0_f32.sqrt()).round().max(1.0) as i32; // σ ≈ blur/2
        for _ in 0..3 {
            box_blur(&mut mask, pw, ph, radius);
        }
        let ca = color.a as f32 / 255.0;
        let data = pm.pixels_mut();
        for (d, m) in data.iter_mut().zip(&mask) {
            let a = (m * ca).clamp(0.0, 1.0);
            let a8 = (a * 255.0).round() as u8;
            let pr = |c: u8| ((c as f32) * a).round() as u8;
            *d = tiny_skia::PremultipliedColorU8::from_rgba(
                pr(color.r),
                pr(color.g),
                pr(color.b),
                a8,
            )
            .unwrap();
        }
        // Unter dem Fenster selbst keinen Schatten lassen (sonst scheint er durch transparente Clients).
        if let Some(p) = rounded_rect(pad as f32, pad as f32, w as f32, h as f32, [r, r, 0.0, 0.0])
        {
            let mut clear = Paint::default();
            clear.set_color_rgba8(0, 0, 0, 0);
            clear.blend_mode = tiny_skia::BlendMode::Clear;
            clear.anti_alias = false;
            pm.fill_path(&p, &clear, FillRule::Winding, Transform::identity(), None);
        }
    }

    // Kontur (1 px, halber Pixel nach außen versetzt, damit sie nicht in den Inhalt ragt)
    let border = if key.active {
        t.color("border-strong")
    } else {
        t.color("border")
    };
    if let Some(p) = rounded_rect(
        pad as f32 - 0.5,
        pad as f32 - 0.5,
        w as f32 + 1.0,
        h as f32 + 1.0,
        [r + 0.5, r + 0.5, 0.0, 0.0],
    ) {
        let mut s = Stroke::default();
        s.width = t.window.border_width as f32;
        pm.stroke_path(&p, &paint(border), &s, Transform::identity(), None);
    }
    Frame {
        pixels: to_argb8888(&pm),
        size: (pw, ph),
        offset: (-pad, -pad),
    }
}

/// Separabler Boxblur auf einer Alpha-Maske.
fn box_blur(m: &mut [f32], w: i32, h: i32, r: i32) {
    let mut tmp = vec![0f32; m.len()];
    let n = (2 * r + 1) as f32;
    for y in 0..h {
        let row = (y * w) as usize;
        let mut acc = 0.0;
        for x in -r..=r {
            acc += m[row + x.clamp(0, w - 1) as usize];
        }
        for x in 0..w {
            tmp[row + x as usize] = acc / n;
            acc += m[row + (x + r + 1).clamp(0, w - 1) as usize]
                - m[row + (x - r).clamp(0, w - 1) as usize];
        }
    }
    for x in 0..w {
        let mut acc = 0.0;
        for y in -r..=r {
            acc += tmp[(y.clamp(0, h - 1) * w + x) as usize];
        }
        for y in 0..h {
            m[(y * w + x) as usize] = acc / n;
            acc += tmp[((y + r + 1).clamp(0, h - 1) * w + x) as usize]
                - tmp[((y - r).clamp(0, h - 1) * w + x) as usize];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(buf: &[u8], w: i32, x: i32, y: i32) -> [u8; 4] {
        let i = ((y * w + x) * 4) as usize;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]] // B G R A
    }

    #[test]
    fn titlebar_has_rounded_top_corners_and_buttons() {
        let key = TitlebarKey {
            width: 400,
            title: "Test".into(),
            active: true,
            hover: None,
            maximized: false,
        };
        let img = titlebar(&key);
        let h = tokens().window.titlebar_height as i32;
        assert_eq!(img.len(), (400 * h * 4) as usize);
        assert_eq!(
            px(&img, 400, 0, 0)[3],
            0,
            "Ecke oben links muss transparent sein"
        );
        assert_eq!(
            px(&img, 400, 399, 0)[3],
            0,
            "Ecke oben rechts muss transparent sein"
        );
        assert_eq!(px(&img, 400, 0, h - 2)[3], 255, "unten links deckend");
        // Schließen-Knopf in Gefahrenfarbe
        let (_, cx, cy) = button_centers(400)[1];
        let d = tokens().color("danger");
        assert_eq!(px(&img, 400, cx as i32, cy as i32), [d.b, d.g, d.r, 255]);
    }

    #[test]
    fn maximized_titlebar_is_square() {
        let key = TitlebarKey {
            width: 300,
            title: String::new(),
            active: false,
            hover: None,
            maximized: true,
        };
        assert_eq!(px(&titlebar(&key), 300, 0, 0)[3], 255);
    }

    #[test]
    fn title_text_is_drawn_when_font_available() {
        if ui_font().is_none() {
            eprintln!("ÜBERSPRUNGEN: keine Schrift installiert");
            return;
        }
        let with = titlebar(&TitlebarKey {
            width: 400,
            title: "Nocta".into(),
            active: true,
            hover: None,
            maximized: false,
        });
        let without = titlebar(&TitlebarKey {
            width: 400,
            title: String::new(),
            active: true,
            hover: None,
            maximized: false,
        });
        let diff = with
            .chunks(4)
            .zip(without.chunks(4))
            .filter(|(a, b)| a != b)
            .count();
        assert!(diff > 50, "Titeltext sollte sichtbar sein ({diff} Pixel)");
    }

    #[test]
    fn long_titles_do_not_overlap_buttons() {
        let long = "Ein sehr sehr sehr langer Fenstertitel, der niemals passt ".repeat(4);
        let a = titlebar(&TitlebarKey {
            width: 300,
            title: long,
            active: true,
            hover: None,
            maximized: false,
        });
        let b = titlebar(&TitlebarKey {
            width: 300,
            title: String::new(),
            active: true,
            hover: None,
            maximized: false,
        });
        let (_, cx, _) = button_centers(300)[0];
        let h = tokens().window.titlebar_height as i32;
        for y in 0..h {
            for x in (cx as i32 - 10)..300 {
                assert_eq!(
                    px(&a, 300, x, y),
                    px(&b, 300, x, y),
                    "Text ragt in Knopfbereich bei ({x},{y})"
                );
            }
        }
    }

    #[test]
    fn button_hit_testing() {
        let [(b0, x0, y0), (b1, x1, y1)] = button_centers(500);
        assert_eq!((b0, b1), (Button::Maximize, Button::Close));
        assert_eq!(button_at(500, x1 as f64, y1 as f64), Some(Button::Close));
        assert_eq!(
            button_at(500, x0 as f64 + 2.0, y0 as f64),
            Some(Button::Maximize)
        );
        assert_eq!(button_at(500, 20.0, y0 as f64), None);
    }

    #[test]
    fn shadow_is_soft_and_outside_window() {
        let f = frame(&FrameKey {
            width: 200,
            height: 150,
            active: true,
            maximized: false,
        });
        let (pw, _) = f.size;
        let pad = -f.offset.0;
        // innen transparent (Fenster liegt darüber) …
        assert_eq!(px(&f.pixels, pw, pad + 100, pad + 75)[3], 0);
        // … unterhalb des Fensters Schatten, nach außen abnehmend
        let near = px(&f.pixels, pw, pad + 100, pad + 150 + 4)[3];
        let far = px(&f.pixels, pw, pad + 100, pad + 150 + 30)[3];
        assert!(near > far && far > 0, "near={near} far={far}");
        // Kontur an der linken Kante
        assert!(px(&f.pixels, pw, pad - 1, pad + 75)[3] > 0);
    }
}
