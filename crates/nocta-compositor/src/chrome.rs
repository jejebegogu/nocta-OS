//! Rasterung des Fenster-Chroms („Nocta Glass“) auf der CPU.
//!
//! Leitprinzip „Tiefe statt Fläche“ (DESIGN.md): Glas aus dem weichgezeichneten Hintergrund,
//! vertikale Lichtverläufe, Lichtkante oben, dunkle Außenkante, erhabene Steuerkapsel mit Glanz,
//! zweilagiger Schatten (Kontakt + Raum).
//!
//! Die Bilder werden als Textur hochgeladen und funktionieren mit jedem Renderer (Pixman, GLES).
//! Ausgabeformat: ARGB8888 (Little Endian: B, G, R, A), vormultipliziertes Alpha.

use nocta_design::{tokens, Color};
use std::sync::OnceLock;
use tiny_skia::{
    FillRule, GradientStop, LinearGradient, Paint, Path, PathBuilder, Pixmap, Point as SkPoint, SpreadMode, Stroke, Transform,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Maximize,
    Close,
}

/// Geometrie der Steuerkapsel rechts in der Titelleiste: (Knopf, x0, x1) je Segment sowie y0, y1.
pub fn capsule(w: i32) -> ([(Button, f32, f32); 2], f32, f32) {
    let t = tokens();
    let h = t.window.titlebar_height as f32;
    let cw = t.window.control_width as f32;
    let ch = t.window.control_height as f32;
    let right = w as f32 - t.spacing("sm") as f32;
    let y0 = (h - ch) / 2.0;
    ([(Button::Maximize, right - 2.0 * cw, right - cw), (Button::Close, right - cw, right)], y0, y0 + ch)
}

/// Welcher Knopf liegt an Position (x, y) relativ zur Titelleiste? Vertikal wird die ganze
/// Leistenhöhe akzeptiert (Fitts' Gesetz: Ziel am Bildschirmrand bei maximierten Fenstern).
pub fn button_at(w: i32, x: f64, y: f64) -> Option<Button> {
    let h = tokens().window.titlebar_height as f64;
    if !(0.0..h).contains(&y) {
        return None;
    }
    let (segs, _, _) = capsule(w);
    segs.into_iter().find(|(_, x0, x1)| x >= *x0 as f64 && x < *x1 as f64).map(|(b, _, _)| b)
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
    pb.cubic_to(x + w - tr + tr * K, y, x + w, y + tr - tr * K, x + w, y + tr);
    pb.line_to(x + w, y + h - br);
    pb.cubic_to(x + w, y + h - br + br * K, x + w - br + br * K, y + h, x + w - br, y + h);
    pb.line_to(x + bl, y + h);
    pb.cubic_to(x + bl - bl * K, y + h, x, y + h - bl + bl * K, x, y + h - bl);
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

/// Zeichnet `text` in [x0, x1] (zentriert oder linksbündig) mit vertikaler Mitte `cy`.
/// Zu lange Titel werden mit „…“ gekürzt.
fn draw_text(pm: &mut Pixmap, text: &str, px: f32, x0: f32, x1: f32, cy: f32, color: Color, center: bool) {
    use fontdue::layout::{CoordinateSystem, Layout, LayoutSettings, TextStyle};
    let Some(font) = ui_font() else { return };
    let max_w = (x1 - x0).max(0.0);
    // Breite so messen, wie das Layout tatsächlich setzt (fontdue rundet Glyphpositionen).
    let measure = |s: &str| -> f32 {
        let mut l = Layout::new(CoordinateSystem::PositiveYDown);
        l.append(&[font], &TextStyle::new(s, px, 0));
        l.glyphs().last().map_or(0.0, |g| g.x + font.metrics(g.parent, px).advance_width)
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
    let lm = font.horizontal_line_metrics(px).map(|m| (m.ascent, m.descent)).unwrap_or((px * 0.8, -px * 0.2));
    let text_h = lm.0 - lm.1;
    layout.reset(&LayoutSettings {
        x: if center { x0 + (max_w - width) / 2.0 } else { x0 },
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
                let (r, gg, b) = (blend(color.r, d.red()), blend(color.g, d.green()), blend(color.b, d.blue()));
                *d = tiny_skia::PremultipliedColorU8::from_rgba(r.min(na), gg.min(na), b.min(na), na).unwrap_or(*d);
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
    /// Position auf dem Bildschirm (Glas zeigt den Hintergrund an dieser Stelle).
    pub pos: (i32, i32),
}

fn with_alpha(c: Color, a: f32) -> Color {
    Color { a: (c.a as f32 * a).round().clamp(0.0, 255.0) as u8, ..c }
}

fn lighten(c: Color, amount: f32) -> Color {
    let l = |v: u8| (v as f32 + (255.0 - v as f32) * amount).round() as u8;
    Color { r: l(c.r), g: l(c.g), b: l(c.b), a: c.a }
}

fn darken(c: Color, amount: f32) -> Color {
    let d = |v: u8| (v as f32 * (1.0 - amount)).round() as u8;
    Color { r: d(c.r), g: d(c.g), b: d(c.b), a: c.a }
}

fn vgradient(y0: f32, y1: f32, top: Color, bottom: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.anti_alias = true;
    p.shader = LinearGradient::new(
        SkPoint::from_xy(0.0, y0),
        SkPoint::from_xy(0.0, y1),
        vec![GradientStop::new(0.0, sk_color(top)), GradientStop::new(1.0, sk_color(bottom))],
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap_or(tiny_skia::Shader::SolidColor(sk_color(top)));
    p
}

/// Rastert die Titelleiste. `backdrop`: weichgezeichneter Hintergrund-Ausschnitt gleicher Größe
/// (ARGB8888) – ohne Backdrop wird eine deckende Fläche gezeichnet.
pub fn titlebar(key: &TitlebarKey, backdrop: Option<&[u8]>) -> Vec<u8> {
    let t = tokens();
    let h = t.window.titlebar_height as i32;
    let w = key.width.max(1);
    let (wf, hf) = (w as f32, h as f32);
    let mut pm = Pixmap::new(w as u32, h as u32).expect("Titelleiste > 0");
    let r = if key.maximized { 0.0 } else { t.radius("lg") as f32 };
    let Some(shape) = rounded_rect(0.0, 0.0, wf, hf, [r, r, 0.0, 0.0]) else { return to_argb8888(&pm) };

    // 1. Glas: Hintergrund durch die Leiste (als Maske in Fensterform)
    let mut glass = Pixmap::new(w as u32, h as u32).unwrap();
    match backdrop {
        Some(b) if b.len() == (w * h * 4) as usize => {
            for (d, s) in glass.pixels_mut().iter_mut().zip(b.chunks_exact(4)) {
                *d = tiny_skia::PremultipliedColorU8::from_rgba(s[2], s[1], s[0], 255).unwrap();
            }
        }
        _ => glass.fill(sk_color(t.color("background"))),
    }
    let mut mask = tiny_skia::Mask::new(w as u32, h as u32).unwrap();
    mask.fill_path(&shape, FillRule::Winding, true, Transform::identity());
    pm.draw_pixmap(0, 0, glass.as_ref(), &tiny_skia::PixmapPaint::default(), Transform::identity(), Some(&mask));

    // 2. Tönung mit Lichtverlauf (oben heller → unten dunkler): wirkt wie eine gewölbte Glasplatte
    let base = if key.active { t.color("surface-raised") } else { t.color("surface") };
    let tint = (t.window.glass_tint + if key.active { 0.0 } else { 0.13 }).min(1.0);
    let top = with_alpha(lighten(base, 0.06), tint);
    let bottom = with_alpha(darken(base, 0.10), tint + 0.08);
    pm.fill_path(&shape, &vgradient(0.0, hf, top, bottom), FillRule::Winding, Transform::identity(), None);

    // 3. Lichtkanten oben (scharf + weich) – „Licht fällt von oben auf die Kante“
    let mut stroke = Stroke::default();
    stroke.width = 1.0;
    if let Some(edge) = rounded_rect(0.5, 0.5, wf - 1.0, hf, [r, r, 0.0, 0.0]) {
        pm.stroke_path(
            &edge,
            &vgradient(0.0, hf * 0.6, t.color("edge-light"), with_alpha(t.color("edge-light"), 0.0)),
            &stroke,
            Transform::identity(),
            None,
        );
    }
    if let Some(soft) = rounded_rect(1.5, 1.5, wf - 3.0, hf, [(r - 1.0).max(0.0), (r - 1.0).max(0.0), 0.0, 0.0]) {
        pm.stroke_path(
            &soft,
            &vgradient(0.0, hf * 0.5, t.color("edge-light-soft"), with_alpha(t.color("edge-light-soft"), 0.0)),
            &stroke,
            Transform::identity(),
            None,
        );
    }
    // 4. Unterkante: dunkle Linie + darunter (im Inhalt) nichts → klare Stufe zum Inhalt
    if let Some(rect) = tiny_skia::Rect::from_xywh(0.0, hf - 1.0, wf, 1.0) {
        pm.fill_rect(rect, &paint(with_alpha(t.color("edge-dark"), 0.8)), Transform::identity(), None);
    }

    // 5. Steuerkapsel (erhaben)
    let (segs, cy0, cy1) = capsule(w);
    let (kx0, kx1) = (segs[0].1, segs[1].2);
    let ch = cy1 - cy0;
    let kr = ch / 2.0;
    if let Some(cap) = rounded_rect(kx0, cy0, kx1 - kx0, ch, [kr; 4]) {
        // Kontaktschatten unter der Kapsel
        if let Some(sh) = rounded_rect(kx0, cy0 + 1.0, kx1 - kx0, ch, [kr; 4]) {
            pm.fill_path(&sh, &paint(with_alpha(t.color("edge-dark"), 0.55)), FillRule::Winding, Transform::identity(), None);
        }
        let face_top = with_alpha(lighten(base, 0.14), 0.95);
        let face_bottom = with_alpha(lighten(base, 0.03), 0.95);
        pm.fill_path(&cap, &vgradient(cy0, cy1, face_top, face_bottom), FillRule::Winding, Transform::identity(), None);
        // Hover-Segment
        for (b, x0, x1) in segs {
            if key.hover == Some(b) {
                let rr = match b {
                    Button::Maximize => [kr, 0.0, 0.0, kr],
                    Button::Close => [0.0, kr, kr, 0.0],
                };
                let (ct, cb) = match b {
                    Button::Close => (lighten(t.color("danger"), 0.12), darken(t.color("danger"), 0.12)),
                    Button::Maximize => (lighten(t.color("accent"), 0.10), darken(t.color("accent"), 0.15)),
                };
                if let Some(seg) = rounded_rect(x0, cy0, x1 - x0, ch, rr) {
                    pm.fill_path(&seg, &vgradient(cy0, cy1, ct, cb), FillRule::Winding, Transform::identity(), None);
                }
            }
        }
        // Glanz im oberen Drittel + Lichtkante
        if let Some(gloss) = rounded_rect(kx0 + 1.0, cy0 + 1.0, kx1 - kx0 - 2.0, ch * 0.45, [kr - 1.0, kr - 1.0, 4.0, 4.0]) {
            pm.fill_path(
                &gloss,
                &vgradient(cy0, cy0 + ch * 0.45, t.color("sheen"), with_alpha(t.color("sheen"), 0.0)),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        if let Some(edge) = rounded_rect(kx0 + 0.5, cy0 + 0.5, kx1 - kx0 - 1.0, ch - 1.0, [kr - 0.5; 4]) {
            pm.stroke_path(
                &edge,
                &vgradient(cy0, cy1, t.color("edge-light"), with_alpha(t.color("edge-dark"), 0.6)),
                &stroke,
                Transform::identity(),
                None,
            );
        }
        // Trennlinie zwischen den Segmenten (Rille: dunkel + hell)
        let mid = segs[0].2.round();
        let (gy, gh) = ((cy0 + 5.0).round(), (ch - 10.0).round());
        if let (Some(a), Some(b)) = (tiny_skia::Rect::from_xywh(mid - 1.0, gy, 1.0, gh), tiny_skia::Rect::from_xywh(mid, gy, 1.0, gh)) {
            pm.fill_rect(a, &paint(with_alpha(t.color("edge-dark"), 0.7)), Transform::identity(), None);
            pm.fill_rect(b, &paint(t.color("edge-light-soft")), Transform::identity(), None);
        }
        // Symbole (immer sichtbar, bei Hover weiß)
        let mut sym = Stroke::default();
        sym.width = 1.6;
        sym.line_cap = tiny_skia::LineCap::Round;
        sym.line_join = tiny_skia::LineJoin::Round;
        for (b, x0, x1) in segs {
            let (cx, cy) = ((x0 + x1) / 2.0, (cy0 + cy1) / 2.0);
            let s = 4.0;
            let color = if key.hover == Some(b) {
                t.color("text-on-accent")
            } else if key.active {
                t.color("text-secondary")
            } else {
                t.color("text-tertiary")
            };
            let mut pb = PathBuilder::new();
            match b {
                Button::Close => {
                    pb.move_to(cx - s, cy - s);
                    pb.line_to(cx + s, cy + s);
                    pb.move_to(cx + s, cy - s);
                    pb.line_to(cx - s, cy + s);
                }
                Button::Maximize if key.maximized => {
                    // „verkleinern“: zwei nach innen zeigende Ecken
                    pb.move_to(cx - s, cy - 1.0);
                    pb.line_to(cx - 1.0, cy - 1.0);
                    pb.line_to(cx - 1.0, cy - s);
                    pb.move_to(cx + s, cy + 1.0);
                    pb.line_to(cx + 1.0, cy + 1.0);
                    pb.line_to(cx + 1.0, cy + s);
                }
                Button::Maximize => {
                    // „vergrößern“: zwei nach außen zeigende Ecken
                    pb.move_to(cx - s, cy - 1.0);
                    pb.line_to(cx - s, cy - s);
                    pb.line_to(cx - 1.0, cy - s);
                    pb.move_to(cx + s, cy + 1.0);
                    pb.line_to(cx + s, cy + s);
                    pb.line_to(cx + 1.0, cy + s);
                }
            }
            if let Some(p) = pb.finish() {
                pm.stroke_path(&p, &paint(color), &sym, Transform::identity(), None);
            }
        }
    }

    // 6. Titel linksbündig, davor ein leuchtender Akzentpunkt für das aktive Fenster
    let pad = t.spacing("lg") as f32;
    let mut x0 = pad;
    if key.active {
        let (dx, dy, dr) = (pad + 4.0, hf / 2.0, 4.0);
        let mut glow = PathBuilder::new();
        glow.push_circle(dx, dy, dr + 3.0);
        if let Some(g) = glow.finish() {
            pm.fill_path(&g, &paint(with_alpha(t.color("accent"), 0.25)), FillRule::Winding, Transform::identity(), None);
        }
        let mut dot = PathBuilder::new();
        dot.push_circle(dx, dy, dr);
        if let Some(d) = dot.finish() {
            pm.fill_path(
                &d,
                &vgradient(dy - dr, dy + dr, lighten(t.color("accent"), 0.35), t.color("accent")),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        x0 += 16.0;
    }
    let x1 = kx0 - t.spacing("md") as f32;
    let color = if key.active { t.color("text-primary") } else { t.color("text-secondary") };
    draw_text(&mut pm, &key.title, t.typography.size_body as f32 + 0.5, x0, x1, hf / 2.0, color, false);
    to_argb8888(&pm)
}

// ---- Schatten + Kanten ------------------------------------------------------------------------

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

fn shadow_layer(pm: &mut Pixmap, pad: i32, w: i32, h: i32, r: f32, y: f32, blur: f32, color: Color) {
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let mut shape = Pixmap::new(pw as u32, ph as u32).unwrap();
    if let Some(p) = rounded_rect(pad as f32, pad as f32 + y, w as f32, h as f32, [r, r, r * 0.5, r * 0.5]) {
        let mut white = Paint::default();
        white.set_color_rgba8(255, 255, 255, 255);
        white.anti_alias = true;
        shape.fill_path(&p, &white, FillRule::Winding, Transform::identity(), None);
    }
    let mut mask: Vec<f32> = shape.pixels().iter().map(|p| p.alpha() as f32 / 255.0).collect();
    let radius = ((blur / 2.0) / 3.0_f32.sqrt()).round().max(1.0) as i32;
    for _ in 0..3 {
        box_blur(&mut mask, pw, ph, radius);
    }
    let ca = color.a as f32 / 255.0;
    for (d, m) in pm.pixels_mut().iter_mut().zip(&mask) {
        // Quelle über Ziel (beide vormultipliziert)
        let a = (m * ca).clamp(0.0, 1.0);
        let inv = 1.0 - a;
        let na = a + d.alpha() as f32 / 255.0 * inv;
        let mix = |c: u8, dc: u8| (c as f32 * a + dc as f32 * inv).round().min(na * 255.0) as u8;
        *d = tiny_skia::PremultipliedColorU8::from_rgba(
            mix(color.r, d.red()),
            mix(color.g, d.green()),
            mix(color.b, d.blue()),
            (na * 255.0).round() as u8,
        )
        .unwrap_or(*d);
    }
}

/// Zweilagiger Schatten (Raum + Kontakt) und Bevel-Kanten um ein Fenster der Außengröße w×h.
pub fn frame(key: &FrameKey) -> Frame {
    let t = tokens();
    let (amb, amb_c) = &t.shadows[if key.active { "window-active" } else { "window-inactive" }];
    let (con, con_c) = &t.shadows["window-contact"];
    let (w, h) = (key.width.max(1), key.height.max(1));
    let pad = if key.maximized { 2 } else { (amb.blur.ceil() as i32) + amb.y.abs().ceil() as i32 + 2 };
    let (pw, ph) = (w + 2 * pad, h + 2 * pad);
    let r = if key.maximized { 0.0 } else { t.radius("lg") as f32 };
    let mut pm = Pixmap::new(pw as u32, ph as u32).expect("Rahmen > 0");

    if !key.maximized {
        shadow_layer(&mut pm, pad, w, h, r, amb.y, amb.blur, *amb_c);
        shadow_layer(&mut pm, pad, w, h, r, con.y, con.blur, *con_c);
        // Unter dem Fenster selbst keinen Schatten lassen (sonst scheint er durch transparente Clients).
        if let Some(p) = rounded_rect(pad as f32, pad as f32, w as f32, h as f32, [r, r, 0.0, 0.0]) {
            let mut clear = Paint::default();
            clear.blend_mode = tiny_skia::BlendMode::Clear;
            pm.fill_path(&p, &clear, FillRule::Winding, Transform::identity(), None);
        }
    }

    // Bevel: dunkle Außenkante rundum, darüber eine Lichtkante, die nach unten ausblendet.
    let mut s = Stroke::default();
    s.width = 1.0;
    if let Some(p) = rounded_rect(pad as f32 - 0.5, pad as f32 - 0.5, w as f32 + 1.0, h as f32 + 1.0, [r + 0.5, r + 0.5, 0.0, 0.0]) {
        pm.stroke_path(&p, &paint(t.color("edge-dark")), &s, Transform::identity(), None);
    }
    let border = if key.active { t.color("border-strong") } else { t.color("border") };
    if let Some(p) = rounded_rect(pad as f32 - 1.5, pad as f32 - 1.5, w as f32 + 3.0, h as f32 + 3.0, [r + 1.5, r + 1.5, 0.0, 0.0]) {
        pm.stroke_path(&p, &vgradient(pad as f32, pad as f32 + h as f32, border, with_alpha(border, 0.3)), &s, Transform::identity(), None);
    }
    Frame { pixels: to_argb8888(&pm), size: (pw, ph), offset: (-pad, -pad) }
}

/// Separabler Boxblur auf einer Alpha-Maske.
pub fn box_blur(m: &mut [f32], w: i32, h: i32, r: i32) {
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
            acc += m[row + (x + r + 1).clamp(0, w - 1) as usize] - m[row + (x - r).clamp(0, w - 1) as usize];
        }
    }
    for x in 0..w {
        let mut acc = 0.0;
        for y in -r..=r {
            acc += tmp[(y.clamp(0, h - 1) * w + x) as usize];
        }
        for y in 0..h {
            m[(y * w + x) as usize] = acc / n;
            acc += tmp[((y + r + 1).clamp(0, h - 1) * w + x) as usize] - tmp[((y - r).clamp(0, h - 1) * w + x) as usize];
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

    fn key(w: i32, title: &str, active: bool, maximized: bool) -> TitlebarKey {
        TitlebarKey { width: w, title: title.into(), active, hover: None, maximized, pos: (0, 0) }
    }

    #[test]
    fn titlebar_has_rounded_top_corners() {
        let img = titlebar(&key(400, "Test", true, false), None);
        let h = tokens().window.titlebar_height as i32;
        assert_eq!(img.len(), (400 * h * 4) as usize);
        assert_eq!(px(&img, 400, 0, 0)[3], 0, "Ecke oben links transparent");
        assert_eq!(px(&img, 400, 399, 0)[3], 0, "Ecke oben rechts transparent");
        assert_eq!(px(&img, 400, 0, h - 2)[3], 255, "unten deckend");
    }

    #[test]
    fn titlebar_has_vertical_light_gradient() {
        // Tiefe: oben heller als unten (ohne Text/Knöpfe zu treffen)
        let img = titlebar(&key(600, "", false, false), None);
        let h = tokens().window.titlebar_height as i32;
        let lum = |p: [u8; 4]| p[0] as u32 + p[1] as u32 + p[2] as u32;
        assert!(lum(px(&img, 600, 300, 4)) > lum(px(&img, 600, 300, h - 4)));
    }

    #[test]
    fn backdrop_shows_through_glass() {
        let h = tokens().window.titlebar_height as i32;
        let red: Vec<u8> = (0..400 * h).flat_map(|_| [0u8, 0, 255, 255]).collect();
        let blue: Vec<u8> = (0..400 * h).flat_map(|_| [255u8, 0, 0, 255]).collect();
        let a = titlebar(&key(400, "", true, false), Some(&red));
        let b = titlebar(&key(400, "", true, false), Some(&blue));
        let (pa, pb) = (px(&a, 400, 200, h / 2), px(&b, 400, 200, h / 2));
        assert!(pa[2] > pb[2] && pb[0] > pa[0], "Glas muss den Hintergrund durchscheinen lassen: {pa:?} {pb:?}");
    }

    #[test]
    fn hover_close_turns_danger() {
        let h = tokens().window.titlebar_height as i32;
        let (segs, _, _) = capsule(400);
        let cx = ((segs[1].1 + segs[1].2) / 2.0) as i32 + 6;
        let mut k = key(400, "", true, false);
        let plain = titlebar(&k, None);
        k.hover = Some(Button::Close);
        let hov = titlebar(&k, None);
        let p = px(&hov, 400, cx, h / 2 + 7);
        assert!(p[2] > 150 && p[2] > p[1] + 60, "rot erwartet: {p:?}");
        assert_ne!(px(&plain, 400, cx, h / 2 + 7), p);
    }

    #[test]
    fn maximized_titlebar_is_square() {
        assert_eq!(px(&titlebar(&key(300, "", false, true), None), 300, 0, 0)[3], 255);
    }

    #[test]
    fn title_text_is_drawn_when_font_available() {
        if ui_font().is_none() {
            eprintln!("ÜBERSPRUNGEN: keine Schrift installiert");
            return;
        }
        let with = titlebar(&key(400, "Nocta", true, false), None);
        let without = titlebar(&key(400, "", true, false), None);
        let diff = with.chunks(4).zip(without.chunks(4)).filter(|(a, b)| a != b).count();
        assert!(diff > 50, "Titeltext sollte sichtbar sein ({diff} Pixel)");
    }

    #[test]
    fn long_titles_do_not_overlap_capsule() {
        let long = "Ein sehr sehr sehr langer Fenstertitel, der niemals passt ".repeat(4);
        let a = titlebar(&key(300, &long, true, false), None);
        let b = titlebar(&key(300, "", true, false), None);
        let (segs, _, _) = capsule(300);
        let h = tokens().window.titlebar_height as i32;
        for y in 0..h {
            for x in (segs[0].1 as i32 - 4)..300 {
                assert_eq!(px(&a, 300, x, y), px(&b, 300, x, y), "Text ragt in die Kapsel bei ({x},{y})");
            }
        }
    }

    #[test]
    fn button_hit_testing() {
        let (segs, _, _) = capsule(500);
        let h = tokens().window.titlebar_height as f64;
        let mid = |i: usize| ((segs[i].1 + segs[i].2) / 2.0) as f64;
        assert_eq!(button_at(500, mid(1), h / 2.0), Some(Button::Close));
        assert_eq!(button_at(500, mid(0), 2.0), Some(Button::Maximize));
        assert_eq!(button_at(500, 20.0, h / 2.0), None);
        assert_eq!(button_at(500, mid(1), h + 1.0), None);
    }

    #[test]
    fn shadow_has_two_layers_and_stays_outside() {
        let f = frame(&FrameKey { width: 200, height: 150, active: true, maximized: false });
        let (pw, _) = f.size;
        let pad = -f.offset.0;
        assert_eq!(px(&f.pixels, pw, pad + 100, pad + 75)[3], 0, "innen transparent");
        let a1 = px(&f.pixels, pw, pad + 100, pad + 150 + 3)[3];
        let a2 = px(&f.pixels, pw, pad + 100, pad + 150 + 20)[3];
        let a3 = px(&f.pixels, pw, pad + 100, pad + 150 + 45)[3];
        assert!(a1 > a2 && a2 > a3 && a3 > 0, "Schatten muss weich abnehmen: {a1} {a2} {a3}");
        assert!(px(&f.pixels, pw, pad - 1, pad + 75)[3] > 0, "Außenkante");
    }
}
