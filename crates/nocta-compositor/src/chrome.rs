//! Rasterung des Fenster-Chroms („Nocta Glass“) auf der CPU.
//!
//! Leitprinzip „Tiefe statt Fläche“ (DESIGN.md): Glas aus dem weichgezeichneten Hintergrund,
//! vertikale Lichtverläufe, Lichtkante oben, dunkle Außenkante, erhabene Steuerkapsel mit Glanz,
//! zweilagiger Schatten (Kontakt + Raum).
//!
//! Die Bilder werden als Textur hochgeladen und funktionieren mit jedem Renderer (Pixman, GLES).
//! Ausgabeformat: ARGB8888 (Little Endian: B, G, R, A), vormultipliziertes Alpha.

use nocta_design::{tokens, Color};
use nocta_i18n::tf;
use std::sync::OnceLock;
use tiny_skia::{
    FillRule, GradientStop, LinearGradient, Paint, Path, PathBuilder, Pixmap, Point as SkPoint, SpreadMode, Stroke, Transform,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    /// Immer im Vordergrund (Pin)
    Pin,
    Minimize,
    Maximize,
    Close,
}

/// Alle Knöpfe von links nach rechts
pub const BUTTONS: [Button; 4] = [Button::Pin, Button::Minimize, Button::Maximize, Button::Close];

/// Geometrie der Steuerkapsel rechts in der Titelleiste: (Knopf, x0, x1) je Segment sowie y0, y1.
pub fn capsule(w: i32) -> ([(Button, f32, f32); 4], f32, f32) {
    let t = tokens();
    let h = t.window.titlebar_height as f32;
    let cw = t.window.control_width as f32;
    let ch = t.window.control_height as f32;
    let right = w as f32 - t.spacing("sm") as f32;
    let y0 = (h - ch) / 2.0;
    (
        [
            (Button::Pin, right - 4.0 * cw, right - 3.0 * cw),
            (Button::Minimize, right - 3.0 * cw, right - 2.0 * cw),
            (Button::Maximize, right - 2.0 * cw, right - cw),
            (Button::Close, right - cw, right),
        ],
        y0,
        y0 + ch,
    )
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

pub(crate) fn paint(c: Color) -> Paint<'static> {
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

/// Leinwand für logisch `w`×`h` bei ganzzahliger Skalierung `scale`: Pixmap in Gerätepixeln und
/// die Transformation, mit der alle Pfade weiter in logischen Koordinaten gezeichnet werden.
fn canvas(w: i32, h: i32, scale: i32) -> (Pixmap, Transform) {
    let s = scale.max(1);
    let pm = Pixmap::new((w.max(1) * s) as u32, (h.max(1) * s) as u32).expect("Fläche > 0");
    (pm, Transform::from_scale(s as f32, s as f32))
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
pub fn ui_font() -> Option<&'static nocta_text::Face> {
    static FONT: OnceLock<Option<nocta_text::Face>> = OnceLock::new();
    FONT.get_or_init(|| {
        let f = nocta_text::Face::load(FONT_CANDIDATES);
        if f.is_none() {
            tracing::warn!("keine nutzbare Schrift gefunden, Titel bleiben leer");
        }
        f
    })
    .as_ref()
}

/// Zeichnet `text` in [x0, x1] (zentriert oder linksbündig) mit vertikaler Mitte `cy`.
/// Zu lange Titel werden mit „…“ gekürzt.
pub(crate) fn draw_text(pm: &mut Pixmap, text: &str, px: f32, x0: f32, x1: f32, cy: f32, color: Color, center: bool) {
    let Some(font) = ui_font() else { return };
    let max_w = (x1 - x0).max(0.0);
    let measure = |s: &str| font.line(s, px, None).width;
    let mut s = text.to_string();
    if measure(&s) > max_w {
        while !s.is_empty() && measure(&format!("{s}…")) > max_w {
            s.pop();
        }
        s.push('…');
    }
    let line = font.line(&s, px, None);
    let (asc, desc) = font.font.horizontal_line_metrics(px).map_or((px * 0.8, -px * 0.2), |m| (m.ascent, m.descent));
    let x = if center { x0 + (max_w - line.width) / 2.0 } else { x0 };
    let baseline = (cy - (asc - desc) / 2.0).floor() as i32 + asc.ceil() as i32;
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let data = pm.pixels_mut();
    line.draw(x, baseline, |x, y, cov| {
        let a = cov as f32 / 255.0 * (color.a as f32 / 255.0);
        if a <= 0.0 || x < 0 || y < 0 || x >= w || y >= h {
            return;
        }
        let d = &mut data[(y * w + x) as usize];
        // Quelle-über-Ziel mit vormultipliziertem Alpha
        let blend = |s: u8, dv: u8| (s as f32 * a + dv as f32 * (1.0 - a)).round() as u8;
        let na = (a * 255.0 + d.alpha() as f32 * (1.0 - a)).round() as u8;
        let (r, gg, b) = (blend(color.r, d.red()), blend(color.g, d.green()), blend(color.b, d.blue()));
        *d = tiny_skia::PremultipliedColorU8::from_rgba(r.min(na), gg.min(na), b.min(na), na).unwrap_or(*d);
    });
}

/// Symbol eines Fensterknopfs mit Mittelpunkt (cx, cy) und halber Größe `s` (logisch).
#[allow(clippy::too_many_arguments)]
/// `on`: Maximieren → „Wiederherstellen“-Symbol, Pin → angeheftet (aufrecht, gefüllt)
fn glyph(pm: &mut Pixmap, b: Button, on: bool, cx: f32, cy: f32, s: f32, color: Color, sym: &Stroke, tf: Transform) {
    let maximized = on;
    let mut pb = PathBuilder::new();
    match b {
        Button::Pin => {
            // Reißzwecke: Kopfleiste, Körper, Nadel; lose = schräg, angeheftet = aufrecht und gefüllt
            let mut head = PathBuilder::new();
            head.move_to(cx - 0.55 * s, cy - 1.05 * s);
            head.line_to(cx + 0.55 * s, cy - 1.05 * s);
            head.line_to(cx + 0.7 * s, cy + 0.2 * s);
            head.line_to(cx - 0.7 * s, cy + 0.2 * s);
            head.close();
            let rot = if on { Transform::identity() } else { Transform::from_rotate_at(40.0, cx, cy) };
            let ptf = tf.pre_concat(rot);
            if let Some(p) = head.finish() {
                if on {
                    pm.fill_path(&p, &paint(color), FillRule::Winding, ptf, None);
                }
                pm.stroke_path(&p, &paint(color), sym, ptf, None);
            }
            let mut pb2 = PathBuilder::new();
            pb2.move_to(cx - 1.0 * s, cy + 0.2 * s);
            pb2.line_to(cx + 1.0 * s, cy + 0.2 * s);
            pb2.move_to(cx, cy + 0.2 * s);
            pb2.line_to(cx, cy + 1.3 * s);
            if let Some(p) = pb2.finish() {
                pm.stroke_path(&p, &paint(color), sym, ptf, None);
            }
            return;
        }
        Button::Close => {
            pb.move_to(cx - s, cy - s);
            pb.line_to(cx + s, cy + s);
            pb.move_to(cx + s, cy - s);
            pb.line_to(cx - s, cy + s);
        }
        Button::Minimize => {
            pb.move_to(cx - s, cy);
            pb.line_to(cx + s, cy);
        }
        Button::Maximize if maximized => {
            // „Wiederherstellen“: Pfeile nach innen
            pb.move_to(cx - s, cy - 0.5);
            pb.line_to(cx - 0.5, cy - 0.5);
            pb.line_to(cx - 0.5, cy - s);
            pb.move_to(cx + s, cy + 0.5);
            pb.line_to(cx + 0.5, cy + 0.5);
            pb.line_to(cx + 0.5, cy + s);
        }
        Button::Maximize => {
            // „Maximieren“: zwei diagonale Ecken nach außen
            pb.move_to(cx - s, cy - 0.5);
            pb.line_to(cx - s, cy - s);
            pb.line_to(cx - 0.5, cy - s);
            pb.move_to(cx + s, cy + 0.5);
            pb.line_to(cx + s, cy + s);
            pb.line_to(cx + 0.5, cy + s);
        }
    }
    if let Some(p) = pb.finish() {
        pm.stroke_path(&p, &paint(color), sym, tf, None);
    }
}

/// Hover-Pille eines Fensterknopfs als eigenes Bild über der Titelleiste (DESIGN.md,
/// Bewegungsprinzipien: Zoom + einlaufende Füllung). `zoom` 0…1 lässt die Pille aus 60 % auf
/// 110 % wachsen (Kante und Symbol folgen), `fill` 0…1 füllt sie von unten nach oben mit Farbe.
/// Liefert Pixel (ARGB, Gerätepixel), Größe und Versatz (logisch; x ab dem rechten Rand der
/// Titelleiste, y ab ihrer Oberkante).
/// `on`: Maximieren → maximiert, Pin → angeheftet
pub fn button_overlay(b: Button, on: bool, zoom: f32, fill: f32, k: i32) -> (Vec<u8>, (i32, i32), (i32, i32)) {
    let t = tokens();
    let (segs, cy0, cy1) = capsule(1000);
    let (_, x0, x1) = segs.iter().copied().find(|(sb, _, _)| *sb == b).unwrap();
    const M: f32 = 4.0;
    let (bw, bh) = (x1 - x0 + 2.0 * M, cy1 - cy0 + 2.0 * M);
    let (w, h) = (bw.ceil() as i32, bh.ceil() as i32);
    let (mut pm, tf) = canvas(w, h, k);
    let (cx, cy) = (bw / 2.0, bh / 2.0);
    let sc = 0.6 + 0.5 * zoom.clamp(0.0, 1.2);
    let (pw, ph) = ((x1 - x0 - 2.0) * sc, (cy1 - cy0) * sc);
    let pr = ph / 2.0;
    let (px0, py0) = (cx - pw / 2.0, cy - ph / 2.0);
    if let Some(pill) = rounded_rect(px0, py0, pw, ph, [pr; 4]) {
        let (top, bottom) = match b {
            Button::Close => (lighten(t.color("danger"), 0.15), darken(t.color("danger"), 0.06)),
            _ => (with_alpha(t.color("sheen"), 0.9), t.color("state-hover")),
        };
        // Glaskörper der Pille (erscheint mit dem Zoom)
        let a = zoom.clamp(0.0, 1.0);
        pm.fill_path(
            &pill,
            &vgradient(py0, py0 + ph, with_alpha(t.color("sheen"), 0.35 * a), with_alpha(t.color("state-hover"), a)),
            FillRule::Winding,
            tf,
            None,
        );
        // Farbe steigt von unten auf
        let f = fill.clamp(0.0, 1.0);
        if f > 0.0 {
            let mut mask = tiny_skia::Mask::new(pm.width(), pm.height()).unwrap();
            if let Some(r) = tiny_skia::Rect::from_xywh(0.0, py0 + ph * (1.0 - f), bw, ph * f + 1.0) {
                mask.fill_path(&PathBuilder::from_rect(r), FillRule::Winding, true, tf);
            }
            pm.fill_path(&pill, &vgradient(py0, py0 + ph, top, bottom), FillRule::Winding, tf, Some(&mask));
        }
        let mut stroke = Stroke::default();
        stroke.width = 1.0;
        if let Some(edge) = rounded_rect(px0 + 0.5, py0 + 0.5, pw - 1.0, ph - 1.0, [pr - 0.5; 4]) {
            let e = with_alpha(t.color("edge-light"), a);
            pm.stroke_path(&edge, &vgradient(py0, py0 + ph, e, with_alpha(e, 0.1)), &stroke, tf, None);
        }
    }
    let mut sym = Stroke::default();
    sym.width = 1.5;
    sym.line_cap = tiny_skia::LineCap::Round;
    sym.line_join = tiny_skia::LineJoin::Round;
    let color = match b {
        Button::Close if fill > 0.5 => t.color("text-on-danger"),
        Button::Pin if on => t.color("accent"),
        _ => t.color("text-primary"),
    };
    let gs = 3.5 * (1.0 + 0.14 * zoom.clamp(0.0, 1.2));
    glyph(&mut pm, b, on, cx.round(), cy.round(), gs, with_alpha(color, zoom.clamp(0.0, 1.0)), &sym, tf);
    // Versatz x relativ zum rechten Rand der Titelleiste (capsule hängt nur von ihm ab)
    let off = ((x0 - M - 1000.0).floor() as i32, (cy0 - M).floor() as i32);
    (to_argb8888(&pm), (w * k, h * k), off)
}

// ---- Gemeinsame Helfer ------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitlebarKey {
    pub width: i32,
    pub title: String,
    pub active: bool,
    pub hover: Option<Button>,
    pub maximized: bool,
    /// Immer im Vordergrund (Pin-Symbol angeheftet, in Akzentfarbe)
    pub pinned: bool,
    /// Prüfsumme des Hintergrunds hinter dem Glas (ändert sich → neu zeichnen).
    pub backdrop: u64,
    /// Ganzzahlige Ausgabe-Skalierung: gerastert wird in Gerätepixeln (HiDPI)
    pub scale: i32,
}

pub fn with_alpha(c: Color, a: f32) -> Color {
    Color { a: (c.a as f32 * a).round().clamp(0.0, 255.0) as u8, ..c }
}

pub(crate) fn lighten(c: Color, amount: f32) -> Color {
    let l = |v: u8| (v as f32 + (255.0 - v as f32) * amount).round() as u8;
    Color { r: l(c.r), g: l(c.g), b: l(c.b), a: c.a }
}

pub(crate) fn darken(c: Color, amount: f32) -> Color {
    let d = |v: u8| (v as f32 * (1.0 - amount)).round() as u8;
    Color { r: d(c.r), g: d(c.g), b: d(c.b), a: c.a }
}

pub(crate) fn gradient(p0: (f32, f32), p1: (f32, f32), stops: &[(f32, Color)]) -> Paint<'static> {
    let mut p = Paint::default();
    p.anti_alias = true;
    p.shader = LinearGradient::new(
        SkPoint::from_xy(p0.0, p0.1),
        SkPoint::from_xy(p1.0, p1.1),
        stops.iter().map(|(o, c)| GradientStop::new(*o, sk_color(*c))).collect(),
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap_or(tiny_skia::Shader::SolidColor(sk_color(stops[0].1)));
    p
}

pub(crate) fn vgradient(y0: f32, y1: f32, top: Color, bottom: Color) -> Paint<'static> {
    gradient((0.0, y0), (0.0, y1), &[(0.0, top), (1.0, bottom)])
}

pub(crate) fn radial(cx: f32, cy: f32, r: f32, inner: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.anti_alias = true;
    p.shader = tiny_skia::RadialGradient::new(
        SkPoint::from_xy(cx, cy),
        SkPoint::from_xy(cx, cy),
        r,
        vec![GradientStop::new(0.0, sk_color(inner)), GradientStop::new(1.0, sk_color(with_alpha(inner, 0.0)))],
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap_or(tiny_skia::Shader::SolidColor(sk_color(with_alpha(inner, 0.0))));
    p
}

/// Fensterradius (0 bei maximierten Fenstern).
/// Fensterradius. Maximierte und eingerastete Fenster bleiben rund: Sie liegen mit einem
/// gleichmäßigen Abstand (spacing.sm) im nutzbaren Bereich, wie Leiste und Dock frei schwebend.
pub fn window_radius(_maximized: bool) -> f32 {
    tokens().radius("lg") as f32
}

/// ARGB8888-Puffer (deckend) als Pixmap übernehmen.
fn pixmap_from_argb(w: i32, h: i32, src: &[u8]) -> Option<Pixmap> {
    if src.len() != (w * h * 4) as usize {
        return None;
    }
    let mut pm = Pixmap::new(w as u32, h as u32)?;
    for (d, s) in pm.pixels_mut().iter_mut().zip(src.chunks_exact(4)) {
        *d = tiny_skia::PremultipliedColorU8::from_rgba(s[2], s[1], s[0], 255).unwrap();
    }
    Some(pm)
}

/// Füllt `shape` mit dem Glas-Hintergrund `backdrop` (oder deckendem canvas ohne Backdrop).
fn fill_backdrop(pm: &mut Pixmap, shape: &Path, backdrop: Option<&[u8]>, tf: Transform) {
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let glass = backdrop.and_then(|b| pixmap_from_argb(w, h, b)).unwrap_or_else(|| {
        let mut g = Pixmap::new(w as u32, h as u32).unwrap();
        g.fill(sk_color(tokens().color("background")));
        g
    });
    let mut mask = tiny_skia::Mask::new(w as u32, h as u32).unwrap();
    mask.fill_path(shape, FillRule::Winding, true, tf);
    pm.draw_pixmap(0, 0, glass.as_ref(), &tiny_skia::PixmapPaint::default(), Transform::identity(), Some(&mask));
}

/// Feine Mattglas-Körnung: macht das Glas auch über glattem Grund als Material sichtbar.
/// Deterministisch (gleiches Bild bei gleicher Eingabe), Stärke in 8-Bit-Stufen.
fn grain(pm: &mut Pixmap, strength: f32) {
    let w = pm.width() as usize;
    for (i, p) in pm.pixels_mut().iter_mut().enumerate() {
        if p.alpha() != 255 {
            continue;
        }
        let (x, y) = ((i % w) as u32, (i / w) as u32);
        let mut h = x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263);
        h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
        let n = (((h ^ (h >> 16)) & 0xff) as f32 / 255.0 - 0.5) * 2.0 * strength;
        let f = |c: u8| (c as f32 + n).round().clamp(0.0, 255.0) as u8;
        *p = tiny_skia::PremultipliedColorU8::from_rgba(f(p.red()), f(p.green()), f(p.blue()), 255).unwrap_or(*p);
    }
}

/// Glastönung: `surface` (Körper) bzw. `surface-raised` (aktive Titelleiste) über dem Blur.
fn glass_fill(raised: bool) -> Color {
    let t = tokens();
    with_alpha(t.color(if raised { "surface-raised" } else { "surface" }), t.window.glass_tint)
}

// ---- Titelleiste ---------------------------------------------------------------------------

/// Rastert die Titelleiste. `backdrop`: weichgezeichneter Szenen-Ausschnitt gleicher Größe
/// (ARGB8888) – ohne Backdrop wird canvas als Grund genommen.
///
/// Titelleiste und Körper sind **eine** Glasscheibe: gleiche Tönung, keine Trennlinie. Die
/// Knöpfe sind freistehende Glyphen; erst unter dem Zeiger hebt sich eine kleine Glaspille ab.
pub fn titlebar(key: &TitlebarKey, backdrop: Option<&[u8]>) -> Vec<u8> {
    titlebar_impl(key, Some(backdrop))
}

/// Titelleiste ohne Glasgrund (durchsichtig): Grund, Tönung und Körnung zeichnet die GPU
/// (gpu_glass.rs) darunter.
pub fn titlebar_overlay(key: &TitlebarKey) -> Vec<u8> {
    titlebar_impl(key, None)
}

/// Tönung des Glases als RGB (0..1) und Deckkraft – für den GPU-Weg (gleich `glass_fill(false)`).
pub fn glass_tint_rgba() -> [f32; 4] {
    let c = glass_fill(false);
    [c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0, c.a as f32 / 255.0]
}

fn titlebar_impl(key: &TitlebarKey, backdrop: Option<Option<&[u8]>>) -> Vec<u8> {
    let t = tokens();
    let h = t.window.titlebar_height as i32;
    let w = key.width.max(1);
    let (wf, hf) = (w as f32, h as f32);
    let (mut pm, tf) = canvas(w, h, key.scale);
    let sc = key.scale.max(1) as f32;
    let r = window_radius(key.maximized);
    let Some(shape) = rounded_rect(0.0, 0.0, wf, hf, [r, r, 0.0, 0.0]) else { return to_argb8888(&pm) };

    // 1. Glas: Szene dahinter (weichgezeichnet, gebrochen, gesättigt) + Tönung wie der Körper
    if let Some(backdrop) = backdrop {
        fill_backdrop(&mut pm, &shape, backdrop, tf);
        pm.fill_path(&shape, &paint(glass_fill(false)), FillRule::Winding, tf, None);
        grain(&mut pm, nocta_design::look::look().window_grain());
    }
    // 2a. Kopfzeile minimal heller als der Körper (gleiches Glas, nur etwas mehr Licht) und
    // eine hauchfeine Kante zum Inhalt, die zu den Seiten ausläuft – Unterschied ja, Deckel nein.
    let lift = with_alpha(t.color("sheen"), if key.active { 0.3 } else { 0.15 });
    pm.fill_path(&shape, &paint(lift), FillRule::Winding, tf, None);
    if let Some(rect) = tiny_skia::Rect::from_xywh(0.0, hf - 1.0, wf, 1.0) {
        let d = with_alpha(t.color("divider"), 0.7);
        let clear = with_alpha(d, 0.0);
        pm.fill_rect(rect, &gradient((0.0, 0.0), (wf, 0.0), &[(0.0, clear), (0.15, d), (0.85, d), (1.0, clear)]), tf, None);
    }
    // 2. Glanzlicht oben links (glass-sheen, radial)
    let mut sheen_mask = tiny_skia::Mask::new(pm.width(), pm.height()).unwrap();
    sheen_mask.fill_path(&shape, FillRule::Winding, true, tf);
    if let Some(rect) = tiny_skia::Rect::from_xywh(0.0, 0.0, wf, hf) {
        pm.fill_rect(
            rect,
            &radial(wf * 0.15, 0.0, wf * 0.3, with_alpha(t.color("sheen"), if key.active { 0.5 } else { 0.25 })),
            tf,
            Some(&sheen_mask),
        );
    }

    // 4. Fensterknöpfe: Glyphen ohne Kapsel; Hover = Glaspille (Schließen: Koralle)
    let (segs, cy0, cy1) = capsule(w);
    let kx0 = segs[0].1;
    let mut stroke = Stroke::default();
    stroke.width = 1.0;
    for (b, x0, x1) in segs {
        if key.hover != Some(b) {
            continue;
        }
        let (px0, px1) = (x0 + 1.0, x1 - 1.0);
        let pr = (cy1 - cy0) / 2.0;
        let Some(pill) = rounded_rect(px0, cy0, px1 - px0, cy1 - cy0, [pr; 4]) else { continue };
        let fill = match b {
            Button::Close => vgradient(cy0, cy1, lighten(t.color("danger"), 0.15), darken(t.color("danger"), 0.06)),
            _ => vgradient(cy0, cy1, with_alpha(t.color("sheen"), 0.9), t.color("state-hover")),
        };
        pm.fill_path(&pill, &fill, FillRule::Winding, tf, None);
        if let Some(edge) = rounded_rect(px0 + 0.5, cy0 + 0.5, px1 - px0 - 1.0, cy1 - cy0 - 1.0, [pr - 0.5; 4]) {
            let e = t.color("edge-light");
            pm.stroke_path(&edge, &vgradient(cy0, cy1, e, with_alpha(e, 0.1)), &stroke, tf, None);
        }
    }
    let mut sym = Stroke::default();
    sym.width = 1.5;
    sym.line_cap = tiny_skia::LineCap::Round;
    sym.line_join = tiny_skia::LineJoin::Round;
    for (b, x0, x1) in segs {
        let (cx, cy) = (((x0 + x1) / 2.0).round(), ((cy0 + cy1) / 2.0).round());
        let s = 3.5;
        let color = match (key.hover == Some(b), b) {
            (true, Button::Close) => t.color("text-on-danger"),
            (_, Button::Pin) if key.pinned => t.color("accent"),
            (true, _) => t.color("text-primary"),
            _ if key.active => t.color("text-secondary"),
            _ => t.color("text-tertiary"),
        };
        let on = if b == Button::Pin { key.pinned } else { key.maximized };
        glyph(&mut pm, b, on, cx, cy, s, color, &sym, tf);
    }

    // 5. Titel linksbündig; aktives Fenster mit leuchtendem Lagunen-Punkt
    let pad = t.spacing("md") as f32 + 2.0;
    let mut x0 = pad;
    if key.active {
        let (dx, dy, dr) = (pad + 3.0, hf / 2.0, 3.0);
        let mut glow = PathBuilder::new();
        glow.push_circle(dx, dy, dr + 4.0);
        if let Some(g) = glow.finish() {
            pm.fill_path(&g, &radial(dx, dy, dr + 4.0, with_alpha(t.color("accent"), 0.55)), FillRule::Winding, tf, None);
        }
        let mut dot = PathBuilder::new();
        dot.push_circle(dx, dy, dr);
        if let Some(d) = dot.finish() {
            pm.fill_path(
                &d,
                &vgradient(dy - dr, dy + dr, lighten(t.color("accent"), 0.45), t.color("accent")),
                FillRule::Winding,
                tf,
                None,
            );
        }
        x0 += 13.0;
    }
    let x1 = kx0 - t.spacing("md") as f32;
    let color = if key.active { t.color("text-primary") } else { t.color("text-secondary") };
    draw_text(&mut pm, &key.title, t.typography.size_body as f32 * sc, x0 * sc, x1 * sc, hf / 2.0 * sc, color, false);
    to_argb8888(&pm)
}

// ---- Fensterkörper ----------------------------------------------------------------------------

/// Glas unter dem Client-Inhalt: Szene dahinter weichgezeichnet + Tönung + Glaskörper
/// (dunkler Bauch unten, dunkle Unterkante). Untere Ecken gerundet.
pub fn body(w: i32, h: i32, maximized: bool, backdrop: Option<&[u8]>, scale: i32) -> Vec<u8> {
    body_impl(w, h, maximized, Some(backdrop), scale)
}

/// Körper ohne Glasgrund: nur der Bauch, ein Streifen am unteren Rand (darüber ist alles
/// durchsichtig). Liefert Pixel und Höhe (logisch). Grund, Tönung, Körnung kommen von der GPU.
pub fn body_overlay(w: i32, h: i32, maximized: bool, scale: i32) -> (Vec<u8>, i32) {
    // doppelter Radius: `rounded_rect` begrenzt Radien auf die halbe Höhe
    let strip = h.max(1).min((2.0 * window_radius(maximized)).max(BELLY).ceil() as i32 + 1);
    (body_impl(w, strip, maximized, None, scale), strip)
}

/// Höhe des Bauchschattens am unteren Fensterrand
const BELLY: f32 = 14.0;

fn body_impl(w: i32, h: i32, maximized: bool, backdrop: Option<Option<&[u8]>>, scale: i32) -> Vec<u8> {
    let t = tokens();
    let (w, h) = (w.max(1), h.max(1));
    let (wf, hf) = (w as f32, h as f32);
    let (mut pm, tf) = canvas(w, h, scale);
    let r = window_radius(maximized);
    let Some(shape) = rounded_rect(0.0, 0.0, wf, hf, [0.0, 0.0, r, r]) else { return to_argb8888(&pm) };
    if let Some(backdrop) = backdrop {
        fill_backdrop(&mut pm, &shape, backdrop, tf);
        pm.fill_path(&shape, &paint(glass_fill(false)), FillRule::Winding, tf, None);
        grain(&mut pm, nocta_design::look::look().window_grain());
    }
    // Bauch: inset 0 -14px 24px -12px belly
    let belly = BELLY.min(hf);
    pm.fill_path(&shape, &vgradient(hf - belly, hf, with_alpha(t.color("belly"), 0.0), t.color("belly")), FillRule::Winding, tf, None);
    to_argb8888(&pm)
}

/// Ecken-Flicken über dem Client: außerhalb der Rundung zeigen sie die Szene hinter dem Fenster
/// (`scene`, ungeweichzeichnet, Größe r×r), innen sind sie transparent. So wirken die unteren
/// Ecken rund, ohne den Client-Puffer beschneiden zu müssen. `right`: rechte Ecke.
pub fn corner_patch(r: i32, right: bool, scene: &[u8]) -> Vec<u8> {
    let rf = r as f32;
    let mut cov = Pixmap::new(r.max(1) as u32, r.max(1) as u32).unwrap();
    let x = if right { -rf } else { 0.0 };
    let radii = if right { [0.0, 0.0, rf, 0.0] } else { [0.0, 0.0, 0.0, rf] };
    if let Some(p) = rounded_rect(x, -rf, 2.0 * rf, 2.0 * rf, radii) {
        let mut white = Paint::default();
        white.set_color_rgba8(255, 255, 255, 255);
        white.anti_alias = true;
        cov.fill_path(&p, &white, FillRule::Winding, Transform::identity(), None);
    }
    let mut out = vec![0u8; (r * r * 4) as usize];
    for (i, c) in cov.pixels().iter().enumerate() {
        let a = 1.0 - c.alpha() as f32 / 255.0; // außerhalb der Rundung deckend
        let s = &scene[i * 4..i * 4 + 4];
        out[i * 4] = (s[0] as f32 * a).round() as u8;
        out[i * 4 + 1] = (s[1] as f32 * a).round() as u8;
        out[i * 4 + 2] = (s[2] as f32 * a).round() as u8;
        out[i * 4 + 3] = (255.0 * a).round() as u8;
    }
    out
}

/// Wie `corner_patch`, auch für die oberen Ecken (`top`): Szene und Ergebnis werden dafür
/// senkrecht gespiegelt.
pub fn corner_patch_any(r: i32, right: bool, top: bool, scene: &[u8]) -> Vec<u8> {
    if !top {
        return corner_patch(r, right, scene);
    }
    let row = (r * 4) as usize;
    let flip = |v: &[u8]| -> Vec<u8> { v.chunks(row).rev().flatten().copied().collect() };
    flip(&corner_patch(r, right, &flip(scene)))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RimKey {
    pub width: i32,
    pub height: i32,
    pub active: bool,
    pub maximized: bool,
    pub scale: i32,
}

/// Lichtkante über dem ganzen Fenster: Haarlinie (glass-line) plus Rim-Verlauf, hell
/// oben-links und unten-rechts, in der Mitte frei – wie Licht, das an der Glaskante bricht.
#[cfg(test)]
fn rim(key: &RimKey) -> Vec<u8> {
    rim_part(key, (0, 0, key.width.max(1), key.height.max(1)))
}

/// Teil der Lichtkante: Pixel und Rechteck (x, y, Breite, Höhe; logisch, im Fenster)
pub struct RimPart {
    pub pixels: Vec<u8>,
    pub rect: (i32, i32, i32, i32),
}

/// Lichtkante als vier Randstreifen: oben und unten mit den Rundungen, dazwischen links und rechts.
/// Die Mitte ist leer; als ganzes Bild wären das bei einem großen Fenster 20 MB, neu bei jedem
/// Fokuswechsel.
///
/// Bei gebrochener Skalierung (`exact` = false) bleibt es ein Bild: Verkleinerte Streifen hätten
/// sichtbare Nähte.
pub fn rim_parts(key: &RimKey, exact: bool) -> Vec<RimPart> {
    let (w, h) = (key.width.max(1), key.height.max(1));
    let band = window_radius(key.maximized).ceil() as i32 + 2;
    let side = 3; // Haarlinie und linke Innenkante
    let rects = if exact && w > 2 * side && h > 2 * band {
        vec![(0, 0, w, band), (0, h - band, w, band), (0, band, side, h - 2 * band), (w - side, band, side, h - 2 * band)]
    } else {
        vec![(0, 0, w, h)]
    };
    rects.into_iter().map(|rect| RimPart { pixels: rim_part(key, rect), rect }).collect()
}

fn rim_part(key: &RimKey, (px, py, pw, ph): (i32, i32, i32, i32)) -> Vec<u8> {
    let t = tokens();
    let (w, h) = (key.width.max(1), key.height.max(1));
    let (wf, hf) = (w as f32, h as f32);
    let (mut pm, tf) = canvas(pw, ph, key.scale);
    let tf = tf.pre_translate(-px as f32, -py as f32);
    let r = window_radius(key.maximized);
    let mut s = Stroke::default();
    s.width = 1.0;
    if let Some(p) = rounded_rect(0.5, 0.5, wf - 1.0, hf - 1.0, [r - 0.5; 4].map(|v| v.max(0.0))) {
        pm.stroke_path(&p, &paint(t.color("border")), &s, tf, None);
        let e = with_alpha(t.color("edge-light"), if key.active { 1.0 } else { 0.6 });
        let clear = with_alpha(e, 0.0);
        let d = wf.min(hf);
        pm.stroke_path(&p, &gradient((0.0, 0.0), (d, d), &[(0.0, e), (0.38, clear), (1.0, clear)]), &s, tf, None);
        pm.stroke_path(&p, &gradient((wf, hf), (wf - d, hf - d), &[(0.0, with_alpha(e, 0.8)), (0.38, clear), (1.0, clear)]), &s, tf, None);
    }
    // linke Innenkante (inset 1px 0 0)
    if let Some(rect) = tiny_skia::Rect::from_xywh(1.0, r.max(1.0), 1.0, (hf - 2.0 * r).max(1.0)) {
        pm.fill_rect(rect, &paint(t.color("edge-light-soft")), tf, None);
    }
    to_argb8888(&pm)
}

// ---- Shell-Glas (Systemleiste, Dock) -------------------------------------------------------

/// Glasscheibe einer Shell-Fläche (Layer-Surface mit Namensraum `nocta-*`): weichgezeichneter,
/// an der Kante gebrochener Hintergrund (`backdrop`, w×h), Tönung `surface`, Körnung,
/// Glanzlicht oben links und Lichtkante – dasselbe Material wie die Fenster.
pub fn panel(w: i32, h: i32, radius: f32, backdrop: &[u8], scale: i32) -> Vec<u8> {
    panel_impl(w, h, radius, Some(backdrop), scale)
}

/// Shell-Glas ohne Grund, Tönung und Körnung (die kommen von der GPU darunter).
pub fn panel_overlay(w: i32, h: i32, radius: f32, scale: i32) -> Vec<u8> {
    panel_impl(w, h, radius, None, scale)
}

fn panel_impl(w: i32, h: i32, radius: f32, backdrop: Option<&[u8]>, scale: i32) -> Vec<u8> {
    let t = tokens();
    let (w, h) = (w.max(1), h.max(1));
    let (wf, hf) = (w as f32, h as f32);
    let (mut pm, tf) = canvas(w, h, scale);
    let Some(shape) = rounded_rect(0.0, 0.0, wf, hf, [radius; 4]) else { return to_argb8888(&pm) };
    if let Some(backdrop) = backdrop {
        fill_backdrop(&mut pm, &shape, Some(backdrop), tf);
        pm.fill_path(&shape, &paint(glass_fill(false)), FillRule::Winding, tf, None);
    }
    pm.fill_path(&shape, &paint(with_alpha(t.color("sheen"), 0.25)), FillRule::Winding, tf, None);
    if backdrop.is_some() {
        grain(&mut pm, nocta_design::look::look().window_grain());
    }
    let mut mask = tiny_skia::Mask::new(pm.width(), pm.height()).unwrap();
    mask.fill_path(&shape, FillRule::Winding, true, tf);
    if let Some(rect) = tiny_skia::Rect::from_xywh(0.0, 0.0, wf, hf) {
        pm.fill_rect(rect, &radial(wf * 0.12, 0.0, wf.min(600.0) * 0.5, with_alpha(t.color("sheen"), 0.45)), tf, Some(&mask));
    }
    let mut s = Stroke::default();
    s.width = 1.0;
    if let Some(p) = rounded_rect(0.5, 0.5, wf - 1.0, hf - 1.0, [(radius - 0.5).max(0.0); 4]) {
        pm.stroke_path(&p, &paint(t.color("border")), &s, tf, None);
        let e = t.color("edge-light");
        pm.stroke_path(&p, &vgradient(0.0, hf, e, with_alpha(e, 0.15)), &s, tf, None);
    }
    to_argb8888(&pm)
}

const PANEL_SHADOWS: [&str; 2] = ["window-contact", "window-inactive"];

/// Weicher Schatten unter einer Shell-Fläche (eine Ebene unter den Fenstern: `window-inactive`).
pub fn panel_shadow(w: i32, h: i32, radius: f32, scale: i32) -> Frame {
    let t = tokens();
    let k = scale.max(1);
    let names = PANEL_SHADOWS;
    let pad = names.iter().map(|n| (t.shadows[*n].0.blur + t.shadows[*n].0.y.abs()).ceil() as i32).max().unwrap_or(0) + 2;
    let (pw, ph) = ((w.max(1) + 2 * pad) * k, (h.max(1) + 2 * pad) * k);
    let mut pm = Pixmap::new(pw as u32, ph as u32).unwrap();
    for n in names {
        let (sh, c) = &t.shadows[n];
        shadow_layer(&mut pm, pad * k, w, h, radius, sh, with_alpha(*c, 0.7), k as f32);
    }
    let kf = k as f32;
    if let Some(p) = rounded_rect((pad * k) as f32, (pad * k) as f32, w as f32 * kf, h as f32 * kf, [radius * kf; 4]) {
        let mut clear = Paint::default();
        clear.blend_mode = tiny_skia::BlendMode::Clear;
        clear.anti_alias = true;
        pm.fill_path(&p, &clear, FillRule::Winding, Transform::identity(), None);
    }
    Frame { pixels: to_argb8888(&pm), size: (pw, ph), offset: (-pad, -pad) }
}

// ---- Schatten ---------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameKey {
    pub width: i32,
    pub height: i32,
    pub active: bool,
    pub maximized: bool,
    pub scale: i32,
}

/// Ergebnis der Schattenrasterung: Bild + Versatz der linken oberen Ecke relativ zur
/// linken oberen Ecke des Fensters (inkl. Titelleiste). `size` in Gerätepixeln, `offset` logisch.
pub struct Frame {
    pub pixels: Vec<u8>,
    pub size: (i32, i32),
    pub offset: (i32, i32),
}

/// Ein Schattenlayer (wie CSS box-shadow: y, blur, spread) in Vormultiplikation über `pm`.
/// `pad` in Gerätepixeln, alles andere logisch und mit `k` (Skalierung) multipliziert.
#[allow(clippy::too_many_arguments)] // Geometrie, Schatten, Farbe und Skalierung gehören zusammen
pub(crate) fn shadow_layer(pm: &mut Pixmap, pad: i32, w: i32, h: i32, r: f32, s: &nocta_design::Shadow, color: Color, k: f32) {
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let mut shape = Pixmap::new(pw as u32, ph as u32).unwrap();
    let (sp, sy, r) = (s.spread * k, s.y * k, r * k);
    let (w, h) = (w as f32 * k, h as f32 * k);
    if let Some(p) = rounded_rect(pad as f32 - sp, pad as f32 + sy - sp, w + 2.0 * sp, h + 2.0 * sp, [(r + sp).max(0.0); 4]) {
        let mut white = Paint::default();
        white.set_color_rgba8(255, 255, 255, 255);
        white.anti_alias = true;
        shape.fill_path(&p, &white, FillRule::Winding, Transform::identity(), None);
    }
    let mut mask: Vec<f32> = shape.pixels().iter().map(|p| p.alpha() as f32 / 255.0).collect();
    let radius = ((s.blur * k / 2.0) / 3.0_f32.sqrt()).round().max(1.0) as i32;
    for _ in 0..3 {
        box_blur(&mut mask, pw, ph, radius);
    }
    let ca = color.a as f32 / 255.0;
    for (d, m) in pm.pixels_mut().iter_mut().zip(&mask) {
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

fn frame_shadows(active: bool) -> &'static [&'static str] {
    if active {
        &["window-active-far", "window-active", "window-contact"]
    } else {
        &["window-inactive-far", "window-inactive", "window-contact"]
    }
}

/// Tiefenebene eines Fensters: Kontakt + nahe + ferne Schattenschicht. Unter dem Fenster
/// selbst bleibt der Puffer leer (sonst würde der Schatten durch das Glas scheinen).
pub fn frame(key: &FrameKey) -> Frame {
    let t = tokens();
    let names = frame_shadows(key.active);
    let (w, h) = (key.width.max(1), key.height.max(1));
    let pad = {
        names
            .iter()
            .map(|n| (t.shadows[*n].0.blur + t.shadows[*n].0.y.abs() + t.shadows[*n].0.spread.max(0.0)).ceil() as i32)
            .max()
            .unwrap_or(0)
            + 2
    };
    let k = key.scale.max(1);
    let kf = k as f32;
    let (pw, ph) = ((w + 2 * pad) * k, (h + 2 * pad) * k);
    let r = window_radius(key.maximized);
    let mut pm = Pixmap::new(pw as u32, ph as u32).expect("Rahmen > 0");
    {
        for n in names {
            let (s, c) = &t.shadows[*n];
            shadow_layer(&mut pm, pad * k, w, h, r, s, *c, kf);
        }
        if let Some(p) = rounded_rect((pad * k) as f32, (pad * k) as f32, w as f32 * kf, h as f32 * kf, [r * kf; 4]) {
            let mut clear = Paint::default();
            clear.blend_mode = tiny_skia::BlendMode::Clear;
            clear.anti_alias = true;
            pm.fill_path(&p, &clear, FillRule::Winding, Transform::identity(), None);
        }
    }
    Frame { pixels: to_argb8888(&pm), size: (pw, ph), offset: (-pad, -pad) }
}

/// Ein Bild, dessen Mitte sich waagerecht und senkrecht wiederholt: `small` wird an der Spalte
/// `cut.0` und der Zeile `cut.1` auf `size` gestreckt (Neun-Felder-Schnitt). Gerätepixel.
pub struct Stretch {
    pub small: std::rc::Rc<Frame>,
    pub cut: (i32, i32),
    pub size: (i32, i32),
}

impl Stretch {
    /// Felder als (Quelle, Ziel), jeweils (x, y, Breite, Höhe)
    #[allow(clippy::type_complexity)]
    pub fn parts(&self) -> Vec<((i32, i32, i32, i32), (i32, i32, i32, i32))> {
        // (Quelle, Länge, Ziel, Ziellänge) je Achse: Anfang, gestreckte Mitte, Ende
        let axis = |small: i32, cut: i32, size: i32| {
            let end = small - cut - 1;
            [(0, cut, 0, cut), (cut, 1, cut, size - cut - end), (cut + 1, end, size - end, end)]
        };
        let xs = axis(self.small.size.0, self.cut.0, self.size.0);
        let ys = axis(self.small.size.1, self.cut.1, self.size.1);
        let mut v = Vec::with_capacity(9);
        for (sy, sh, dy, dh) in ys {
            for (sx, sw, dx, dw) in xs {
                if dw > 0 && dh > 0 {
                    v.push(((sx, sy, sw, sh), (dx, dy, dw, dh)));
                }
            }
        }
        v
    }

    /// Auf der CPU ausschreiben (Renderer ohne `compose`)
    pub fn expand(&self) -> Vec<u8> {
        let (sw, w) = (self.small.size.0 as usize * 4, self.size.0 as usize * 4);
        let (cx, cy) = (self.cut.0 as usize * 4, self.cut.1);
        let tail = sw - cx - 4;
        let mut out = Vec::with_capacity(w * self.size.1 as usize);
        let grow = self.size.1 - self.small.size.1;
        for y in 0..self.size.1 {
            let sy = if y <= cy { y } else { (y - grow).max(cy) } as usize;
            let src = &self.small.pixels[sy * sw..(sy + 1) * sw];
            out.extend_from_slice(&src[..cx]);
            for _ in 0..(w - cx - tail) / 4 {
                out.extend_from_slice(&src[cx..cx + 4]);
            }
            out.extend_from_slice(&src[sw - tail..]);
        }
        out
    }
}

/// So weit reicht ein Fensterschatten höchstens über den Rahmen hinaus
pub fn window_shadow_reach() -> i32 {
    let r = window_radius(false);
    shadow_reach(frame_shadows(true), r).max(shadow_reach(frame_shadows(false), r))
}

/// Wie weit ein Schatten von der Fensterkante nach innen wirkt (logisch): ab da ist er gleichmäßig
fn shadow_reach(names: &[&str], r: f32) -> i32 {
    let t = tokens();
    let far = names.iter().map(|n| &t.shadows[*n].0).map(|s| s.blur + s.y.abs() + s.spread.abs()).fold(0.0, f32::max);
    (far + r).ceil() as i32 + 4
}

/// Schatten in voller Größe aus einem kleinen gerechneten Bild (`make` für die kleine Größe).
/// None: Fenster zu klein zum Strecken.
fn stretch_shadow(w: i32, h: i32, k: i32, reach: i32, small: impl FnOnce(i32, i32) -> std::rc::Rc<Frame>) -> Option<Stretch> {
    let side = 2 * reach + 1;
    if w <= side || h <= side {
        return None;
    }
    let f = small(side, side);
    let cut = (f.size.0 / 2, f.size.1 / 2);
    let size = (f.size.0 + (w - side) * k, f.size.1 + (h - side) * k);
    Some(Stretch { small: f, cut, size })
}

/// Tiefenebene eines Fensters wie `frame`, aber ohne die ganze Fläche zu rechnen: Der Schatten
/// ändert sich nur an Kanten und Ecken. Das kleine Bild gilt für alle Fenstergrößen und wird
/// einmal gerechnet. In voller Größe dauerte das auf 3440×1440 rund eine Sekunde, bei jedem
/// Fokuswechsel, und hielt den ganzen Bildschirm an.
pub fn frame_stretch(key: &FrameKey) -> Option<Stretch> {
    type Cache = Vec<((bool, bool, i32), std::rc::Rc<Frame>)>;
    thread_local! { static SMALL: std::cell::RefCell<Cache> = const { std::cell::RefCell::new(Vec::new()) }; }
    let reach = shadow_reach(frame_shadows(key.active), window_radius(key.maximized));
    stretch_shadow(key.width, key.height, key.scale.max(1), reach, |w, h| {
        let id = (key.active, key.maximized, key.scale);
        SMALL.with(|c| {
            let mut c = c.borrow_mut();
            if let Some((_, f)) = c.iter().find(|(k, _)| *k == id) {
                return f.clone();
            }
            let f = std::rc::Rc::new(frame(&FrameKey { width: w, height: h, ..key.clone() }));
            c.push((id, f.clone()));
            f
        })
    })
}

/// Schatten einer Shell-Fläche wie `panel_shadow`, gestreckt aus einem kleinen Bild
pub fn panel_shadow_stretch(w: i32, h: i32, radius: f32, scale: i32) -> Option<Stretch> {
    let reach = shadow_reach(&PANEL_SHADOWS, radius);
    stretch_shadow(w, h, scale.max(1), reach, |sw, sh| std::rc::Rc::new(panel_shadow(sw, sh, radius, scale)))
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
    // Senkrecht zeilenweise mit einer Summe je Spalte: dieselbe Rechnung wie Spalte für Spalte,
    // aber ohne für jedes Pixel eine andere Speicherzeile anzufassen
    let wu = w as usize;
    let row = |y: i32| (y.clamp(0, h - 1) * w) as usize;
    let mut acc = vec![0f32; wu];
    for y in -r..=r {
        for (a, t) in acc.iter_mut().zip(&tmp[row(y)..row(y) + wu]) {
            *a += t;
        }
    }
    for y in 0..h {
        let (add, sub) = (row(y + r + 1), row(y - r));
        let out = &mut m[row(y)..row(y) + wu];
        for (((o, a), p), q) in out.iter_mut().zip(acc.iter_mut()).zip(&tmp[add..add + wu]).zip(&tmp[sub..sub + wu]) {
            *o = *a / n;
            *a += p - q;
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
        TitlebarKey { width: w, title: title.into(), active, hover: None, maximized, pinned: false, backdrop: 0, scale: 1 }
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
    fn body_has_dark_belly_and_round_bottom() {
        let img = body(300, 200, false, None, 1);
        let lum = |p: [u8; 4]| p[0] as u32 + p[1] as u32 + p[2] as u32;
        assert!(lum(px(&img, 300, 150, 100)) > lum(px(&img, 300, 150, 198)), "Bauch unten dunkler");
        assert_eq!(px(&img, 300, 0, 199)[3], 0, "Ecke unten links transparent");
        assert_eq!(px(&img, 300, 150, 0)[3], 255);
    }

    #[test]
    fn corner_patch_covers_only_outside_the_curve() {
        let r = 20;
        let scene: Vec<u8> = (0..r * r).flat_map(|_| [10u8, 200, 30, 255]).collect();
        let left = corner_patch(r, false, &scene);
        assert_eq!(px(&left, r, 0, r - 1), [10, 200, 30, 255], "äußerste Ecke zeigt die Szene");
        assert_eq!(px(&left, r, r - 1, 0)[3], 0, "innen transparent");
        let right = corner_patch(r, true, &scene);
        assert_eq!(px(&right, r, r - 1, r - 1)[3], 255);
        assert_eq!(px(&right, r, 0, 0)[3], 0);
    }

    #[test]
    fn rim_is_bright_top_left_and_clear_in_the_middle() {
        let img = rim(&RimKey { width: 400, height: 300, active: true, maximized: false, scale: 1 });
        let top_left = px(&img, 400, 40, 0);
        let middle_top = px(&img, 400, 300, 0);
        assert!(top_left[3] > middle_top[3], "{top_left:?} vs {middle_top:?}");
        assert_eq!(px(&img, 400, 200, 150)[3], 0, "Innenfläche frei");
    }

    /// Die Streifen ergeben zusammen dasselbe Bild wie die Lichtkante am Stück.
    #[test]
    fn rim_parts_match_the_whole() {
        for (width, height, maximized, scale) in [(400, 300, false, 1), (1400, 834, true, 1), (333, 251, false, 2), (120, 20, false, 1)] {
            let key = RimKey { width, height, active: true, maximized, scale };
            let whole = rim(&key);
            let (w, h) = ((width * scale) as usize, (height * scale) as usize);
            let mut built = vec![0u8; w * h * 4];
            let parts = rim_parts(&key, true);
            for p in &parts {
                let (x, y, pw, ph) = p.rect;
                let [x, y, pw, ph] = [x, y, pw, ph].map(|v| (v * scale) as usize);
                for row in 0..ph {
                    let at = ((y + row) * w + x) * 4;
                    built[at..at + pw * 4].copy_from_slice(&p.pixels[row * pw * 4..(row + 1) * pw * 4]);
                }
            }
            let worst = whole.iter().zip(&built).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
            assert!(worst <= 1, "{width}x{height}@{scale}: Abweichung {worst}");
            if height > 100 {
                let bytes: usize = parts.iter().map(|p| p.pixels.len()).sum();
                assert!(bytes * 5 < whole.len(), "Streifen sparen kaum: {bytes} von {}", whole.len());
            }
        }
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
        let close = segs.iter().find(|s| s.0 == Button::Close).unwrap();
        let cx = ((close.1 + close.2) / 2.0) as i32 + 6;
        let mut k = key(400, "", true, false);
        let plain = titlebar(&k, None);
        k.hover = Some(Button::Close);
        let hov = titlebar(&k, None);
        let p = px(&hov, 400, cx, h / 2 + 7);
        assert!(p[2] > 150 && p[2] > p[1] + 60, "rot erwartet: {p:?}");
        assert_ne!(px(&plain, 400, cx, h / 2 + 7), p);
    }

    #[test]
    fn maximized_titlebar_keeps_round_corners() {
        assert_eq!(px(&titlebar(&key(300, "", false, true), None), 300, 0, 0)[3], 0);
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
        assert_eq!(button_at(500, mid(3), h / 2.0), Some(Button::Close));
        assert_eq!(button_at(500, mid(0), h / 2.0), Some(Button::Pin));
        assert_eq!(button_at(500, mid(1), h / 2.0), Some(Button::Minimize));
        assert_eq!(button_at(500, mid(2), 2.0), Some(Button::Maximize));
        assert_eq!(button_at(500, 20.0, h / 2.0), None);
        assert_eq!(button_at(500, mid(3), h + 1.0), None);
    }

    #[test]
    fn shadow_has_two_layers_and_stays_outside() {
        let f = frame(&FrameKey { width: 200, height: 150, active: true, maximized: false, scale: 1 });
        let (pw, _) = f.size;
        let pad = -f.offset.0;
        assert_eq!(px(&f.pixels, pw, pad + 100, pad + 75)[3], 0, "innen transparent");
        let a1 = px(&f.pixels, pw, pad + 100, pad + 150 + 3)[3];
        let a2 = px(&f.pixels, pw, pad + 100, pad + 150 + 20)[3];
        let a3 = px(&f.pixels, pw, pad + 100, pad + 150 + 45)[3];
        assert!(a1 > a2 && a2 > a3 && a3 > 0, "Schatten muss weich abnehmen: {a1} {a2} {a3}");
        assert!(px(&f.pixels, pw, pad - 1, pad + 75)[3] > 0, "Außenkante");
    }

    #[test]
    fn panel_is_rounded_glass_with_backdrop() {
        let (w, h) = (300, 30);
        let red: Vec<u8> = (0..w * h).flat_map(|_| [0u8, 0, 255, 255]).collect();
        let img = panel(w, h, 15.0, &red, 1);
        assert_eq!(px(&img, w, 0, 0)[3], 0, "Pill-Ecke transparent");
        let c = px(&img, w, 150, 15);
        assert_eq!(c[3], 255);
        assert!(c[2] > c[0], "Hintergrund scheint durch: {c:?}");
        let f = panel_shadow(w, h, 15.0, 1);
        let pad = -f.offset.0;
        assert_eq!(px(&f.pixels, f.size.0, pad + 150, pad + 15)[3], 0, "unter dem Glas kein Schatten");
        assert!(px(&f.pixels, f.size.0, pad + 150, pad + h + 4)[3] > 0);
    }
}

// ---- Bildschirm identifizieren ----------------------------------------------------------------

/// Logische Größe der Kennzeichnung (ohne Schatten).
pub const IDENTIFY_SIZE: (i32, i32) = (232, 188);

/// Kennzeichnung für „Bildschirme identifizieren“: schwebende Glaskachel mit großer Nummer
/// und darunter Anschluss und Modus. Liegt schwebend über allem und hat deshalb einen weichen
/// Schatten (DESIGN.md, Schattenregel). `primary` hebt die Nummer in Akzentfarbe hervor.
pub fn identify_badge(number: usize, name: &str, mode: &str, primary: bool, scale: i32) -> Frame {
    let t = tokens();
    let k = scale.max(1);
    let kf = k as f32;
    let (w, h) = IDENTIFY_SIZE;
    let (wf, hf) = (w as f32, h as f32);
    let (mut pm, pad) = floating_card(w, h, k);
    let (ox, oy) = (pad as f32 * kf, pad as f32 * kf);
    let num_color = if primary { t.color("accent") } else { t.color("text-primary") };
    draw_text(&mut pm, &number.to_string(), 96.0 * kf, ox, ox + wf * kf, oy + 66.0 * kf, num_color, true);
    let (x0, x1) = (ox + 14.0 * kf, ox + (wf - 14.0) * kf);
    draw_text(&mut pm, mode, 15.0 * kf, x0, x1, oy + (hf - 42.0) * kf, t.color("text-primary"), true);
    draw_text(&mut pm, name, 12.0 * kf, x0, x1, oy + (hf - 22.0) * kf, t.color("text-tertiary"), true);
    Frame { pixels: to_argb8888(&pm), size: (pm.width() as i32, pm.height() as i32), offset: (-pad, -pad) }
}

const CARD_SHADOWS: [&str; 2] = ["window-contact", "window-active"];

/// Schatten einer schwebenden Kachel, RGBA. Große Kacheln strecken ein kleines gemerktes Bild:
/// Den Weichzeichner über die ganze Bildschirmtastatur laufen zu lassen, kostet je Bild mehr als
/// 50 ms, und sie ändert beim Ziehen mit jedem Bild ihre Größe (D-238).
fn card_shadow(w: i32, h: i32, k: i32) -> (Pixmap, i32) {
    thread_local!(static SMALL: std::cell::RefCell<Option<(i32, std::rc::Rc<Frame>)>> = const { std::cell::RefCell::new(None) });
    let radius = tokens().radius("xl") as f32;
    let small = |w, h| {
        SMALL.with_borrow_mut(|c| match c {
            Some((old, f)) if *old == k => f.clone(),
            _ => {
                let (pm, pad) = card_shadow_full(w, h, k);
                let size = (pm.width() as i32, pm.height() as i32);
                let f = std::rc::Rc::new(Frame { pixels: pm.take(), size, offset: (-pad, -pad) });
                *c = Some((k, f.clone()));
                f
            }
        })
    };
    stretch_shadow(w, h, k, shadow_reach(&CARD_SHADOWS, radius), small)
        .and_then(|s| {
            let size = tiny_skia::IntSize::from_wh(s.size.0 as u32, s.size.1 as u32)?;
            Some((Pixmap::from_vec(s.expand(), size)?, -s.small.offset.0))
        })
        .unwrap_or_else(|| card_shadow_full(w, h, k))
}

fn card_shadow_full(w: i32, h: i32, k: i32) -> (Pixmap, i32) {
    let t = tokens();
    let pad = CARD_SHADOWS.iter().map(|n| (t.shadows[*n].0.blur + t.shadows[*n].0.y.abs()).ceil() as i32).max().unwrap_or(0) + 2;
    let mut pm = Pixmap::new(((w + 2 * pad) * k) as u32, ((h + 2 * pad) * k) as u32).expect("Fläche > 0");
    for n in CARD_SHADOWS {
        let (sh, c) = &t.shadows[n];
        shadow_layer(&mut pm, pad * k, w, h, t.radius("xl") as f32, sh, *c, k as f32);
    }
    (pm, pad)
}

/// Schwebende Glaskachel `w`×`h` (logisch) mit weichem Schatten, Lichtkante und Glanz. Gibt die
/// Fläche in Gerätepixeln und den Schattenrand (logisch) zurück. Fast deckend und ohne
/// Hintergrund-Blur, damit sie auf jedem Bildinhalt lesbar bleibt.
fn floating_card(w: i32, h: i32, k: i32) -> (Pixmap, i32) {
    let t = tokens();
    let kf = k as f32;
    let (wf, hf) = (w as f32, h as f32);
    let radius = t.radius("xl") as f32;
    let (mut pm, pad) = card_shadow(w, h, k);
    let tf = Transform::from_scale(kf, kf).pre_translate(pad as f32, pad as f32);
    if let Some(shape) = rounded_rect(0.0, 0.0, wf, hf, [radius; 4]) {
        // Schatten unter der Kachel ausstanzen, dann fast deckendes Glas
        let mut clear = Paint::default();
        clear.blend_mode = tiny_skia::BlendMode::Clear;
        clear.anti_alias = true;
        pm.fill_path(&shape, &clear, FillRule::Winding, tf, None);
        pm.fill_path(&shape, &paint(with_alpha(t.color("background"), 0.96)), FillRule::Winding, tf, None);
        pm.fill_path(&shape, &paint(t.color("surface-raised")), FillRule::Winding, tf, None);
        let mut mask = tiny_skia::Mask::new(pm.width(), pm.height()).unwrap();
        mask.fill_path(&shape, FillRule::Winding, true, tf);
        if let Some(rect) = tiny_skia::Rect::from_xywh(0.0, 0.0, wf, hf) {
            pm.fill_rect(rect, &radial(wf * 0.2, 0.0, wf * 0.9, with_alpha(t.color("sheen"), 0.55)), tf, Some(&mask));
        }
        let mut s = Stroke::default();
        s.width = 1.0;
        if let Some(p) = rounded_rect(0.5, 0.5, wf - 1.0, hf - 1.0, [(radius - 0.5).max(0.0); 4]) {
            pm.stroke_path(&p, &paint(t.color("border")), &s, tf, None);
            let e = t.color("edge-light");
            pm.stroke_path(&p, &vgradient(0.0, hf, e, with_alpha(e, 0.1)), &s, tf, None);
        }
    }
    (pm, pad)
}

// ---- Fensterwechsel (Alt+Tab) ----------------------------------------------------------------

/// Vorschaufläche je Fenster (logisch): Die Live-Miniatur wird mit festem Seitenverhältnis
/// hineingesetzt (render: switcher.rs), darunter Icon und Titel.
pub const SWITCHER_THUMB: (i32, i32) = (232, 144);
/// Kantenlänge des App-Icons unter der Vorschau (logisch).
pub const SWITCHER_ICON: i32 = 20;
const SWITCHER_LABEL: i32 = 34;
const SWITCHER_CELL_PAD: i32 = 10;
const SWITCHER_GAP: i32 = 8;
const SWITCHER_PAD: i32 = 14;
const SWITCHER_MAX_COLS: i32 = 6;

/// Rasteraufteilung des Umschalters, alles logisch und relativ zur Kachel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwitcherGrid {
    pub n: usize,
    pub cols: usize,
    /// sichtbare Zeilen
    pub rows: usize,
    /// erste sichtbare Zeile (die Auswahl bleibt immer sichtbar)
    pub first_row: usize,
    pub size: (i32, i32),
}

impl SwitcherGrid {
    /// Raster für `n` Fenster in einem Bereich `area` (logisch), Auswahl `sel`.
    pub fn new(n: usize, area: (i32, i32), sel: usize) -> Self {
        let (cw, ch) = Self::cell_size();
        let fit = |avail: i32, cell: i32| ((avail - 2 * SWITCHER_PAD + SWITCHER_GAP) / (cell + SWITCHER_GAP)).max(1);
        let max_cols = fit(area.0 * 92 / 100, cw).min(SWITCHER_MAX_COLS) as usize;
        let cols = n.clamp(1, max_cols);
        let total_rows = n.div_ceil(cols).max(1);
        let rows = total_rows.min(fit(area.1 * 85 / 100, ch) as usize);
        let sel_row = sel.min(n.saturating_sub(1)) / cols;
        let first_row = sel_row.saturating_sub(rows - 1).min(total_rows - rows);
        let w = cols as i32 * cw + (cols as i32 - 1) * SWITCHER_GAP + 2 * SWITCHER_PAD;
        let h = rows as i32 * ch + (rows as i32 - 1) * SWITCHER_GAP + 2 * SWITCHER_PAD;
        SwitcherGrid { n, cols, rows, first_row, size: (w, h) }
    }

    fn cell_size() -> (i32, i32) {
        (SWITCHER_THUMB.0 + 2 * SWITCHER_CELL_PAD, SWITCHER_THUMB.1 + SWITCHER_LABEL + 2 * SWITCHER_CELL_PAD)
    }

    /// Sichtbare Einträge (Index-Bereich).
    pub fn visible(&self) -> std::ops::Range<usize> {
        let start = self.first_row * self.cols;
        start..(start + self.rows * self.cols).min(self.n)
    }

    /// Zelle von Eintrag `i` (x, y, w, h), falls sichtbar.
    pub fn cell(&self, i: usize) -> Option<(i32, i32, i32, i32)> {
        if !self.visible().contains(&i) {
            return None;
        }
        let (cw, ch) = Self::cell_size();
        let (r, c) = (i / self.cols - self.first_row, i % self.cols);
        Some((SWITCHER_PAD + c as i32 * (cw + SWITCHER_GAP), SWITCHER_PAD + r as i32 * (ch + SWITCHER_GAP), cw, ch))
    }

    /// Vorschaufläche von Eintrag `i` (x, y, w, h).
    pub fn thumb(&self, i: usize) -> Option<(i32, i32, i32, i32)> {
        let (x, y, _, _) = self.cell(i)?;
        Some((x + SWITCHER_CELL_PAD, y + SWITCHER_CELL_PAD, SWITCHER_THUMB.0, SWITCHER_THUMB.1))
    }

    /// Eintrag unter dem Punkt (relativ zur Kachel).
    pub fn hit(&self, x: f64, y: f64) -> Option<usize> {
        self.visible().find(|&i| {
            self.cell(i).is_some_and(|(cx, cy, cw, ch)| x >= cx as f64 && x < (cx + cw) as f64 && y >= cy as f64 && y < (cy + ch) as f64)
        })
    }
}

/// Miniatur eines Fensters der Größe `win` (logisch) in der Vorschaufläche: Faktor (nie größer
/// als 1) und Versatz innerhalb der Fläche, mittig.
pub fn switcher_fit(win: (i32, i32)) -> (f64, (f64, f64)) {
    let (tw, th) = (SWITCHER_THUMB.0 as f64, SWITCHER_THUMB.1 as f64);
    let (ww, wh) = (win.0.max(1) as f64, win.1.max(1) as f64);
    let f = (tw / ww).min(th / wh).min(1.0);
    (f, ((tw - ww * f) / 2.0, (th - wh * f) / 2.0))
}

/// Inhalt einer Zelle: ein Fenster oder eine Gruppe eingerasteter Fenster (dann mehrere Icons)
pub struct SwitcherCell {
    pub label: String,
    pub minimized: bool,
    /// Titel und App (für das Monogramm), Icon in Gerätepixeln `SWITCHER_ICON`·scale
    pub icons: Vec<(String, String, Option<Pixmap>)>,
}

/// So viele App-Icons zeigt eine Gruppe höchstens
const SWITCHER_MAX_ICONS: usize = 4;

/// Alt+Tab-Raster: schwebende Glaskachel mit einer Zelle je Fenster. Jede Zelle hat eine
/// eingelassene Vorschaufläche (darüber legt switcher.rs die Live-Miniatur), darunter App-Icon
/// (ohne Icon eine Monogramm-Kachel) und Titel, bei Gruppen alle Icons nebeneinander.
/// Die Auswahl zeichnet `switcher_mark` als eigene, gleitende Fläche; die Zelle unter der Maus
/// bekommt nur state-hover. Minimierte Fenster stehen gedämpft da.
pub fn switcher(cells: &[SwitcherCell], grid: &SwitcherGrid, sel: usize, hover: Option<usize>, scale: i32) -> Frame {
    let t = tokens();
    let k = scale.max(1);
    let kf = k as f32;
    let (w, h) = grid.size;
    let (mut pm, pad) = floating_card(w, h, k);
    let tf = Transform::from_scale(kf, kf).pre_translate(pad as f32, pad as f32);
    let r = t.radius("lg") as f32;
    let rs = t.radius("md") as f32;
    let (ox, oy) = (pad as f32 * kf, pad as f32 * kf);
    for i in grid.visible() {
        let Some(SwitcherCell { label, minimized, icons }) = cells.get(i) else { continue };
        let (Some((cx, cy, cw, ch)), Some((tx, ty, tw, th))) = (grid.cell(i), grid.thumb(i)) else { continue };
        let (cx, cy, cw, ch) = (cx as f32, cy as f32, cw as f32, ch as f32);
        if hover == Some(i) && i != sel {
            if let Some(p) = rounded_rect(cx, cy, cw, ch, [r; 4]) {
                pm.fill_path(&p, &paint(t.color("state-hover")), FillRule::Winding, tf, None);
            }
        }
        // Eingelassene Vorschaufläche (sichtbar, solange die Miniatur kleiner ist oder fehlt)
        if let Some(p) = rounded_rect(tx as f32, ty as f32, tw as f32, th as f32, [rs; 4]) {
            pm.fill_path(&p, &paint(with_alpha(t.color("surface-sunken"), 0.55)), FillRule::Winding, tf, None);
        }
        let dim = if *minimized { 0.45 } else { 1.0 };
        let is = SWITCHER_ICON as f32;
        let mut ix = cx + SWITCHER_CELL_PAD as f32;
        let iy = (ty + th) as f32 + (SWITCHER_LABEL as f32 - is) / 2.0 + 2.0;
        for (title, app, icon) in icons.iter().take(SWITCHER_MAX_ICONS) {
            if let Some(icon) = icon {
                let p = tiny_skia::PixmapPaint { opacity: dim, quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() };
                let s = is * kf / icon.width().max(1) as f32;
                pm.draw_pixmap(0, 0, icon.as_ref(), &p, Transform::from_row(s, 0.0, 0.0, s, ox + ix * kf, oy + iy * kf), None);
            } else {
                monogram(&mut pm, title, app, ix, iy, is, dim, ox, oy, kf, tf);
            }
            ix += is + 4.0;
        }
        let c = if *minimized { t.color("text-tertiary") } else { t.color("text-primary") };
        let label = if *minimized { format!("{label} · minimiert") } else { label.clone() };
        let (lx0, lx1) = (ox + (ix + 4.0) * kf, ox + (cx + cw - SWITCHER_CELL_PAD as f32) * kf);
        draw_text(&mut pm, &label, 13.0 * kf, lx0, lx1, oy + (iy + is / 2.0) * kf, c, false);
    }
    Frame { pixels: to_argb8888(&pm), size: ((w + 2 * pad) * k, (h + 2 * pad) * k), offset: (-pad, -pad) }
}

/// Auswahlmarke des Umschalters in Zellgröße: state-selected mit leichtem Glanz und 1 px
/// Akzent-Haarlinie (55 %), keine volle Akzentfläche. Gleitet beim Wechsel (switcher.rs).
pub fn switcher_mark(scale: i32) -> Frame {
    selection_mark(SwitcherGrid::cell_size(), scale)
}

fn selection_mark((cw, ch): (i32, i32), scale: i32) -> Frame {
    let t = tokens();
    let k = scale.max(1);
    let kf = k as f32;
    let mut pm = Pixmap::new((cw * k) as u32, (ch * k) as u32).expect("Fläche > 0");
    let tf = Transform::from_scale(kf, kf);
    let r = t.radius("lg") as f32;
    let (w, h) = (cw as f32, ch as f32);
    if let Some(p) = rounded_rect(0.0, 0.0, w, h, [r; 4]) {
        pm.fill_path(&p, &paint(t.color("state-selected")), FillRule::Winding, tf, None);
        pm.fill_path(
            &p,
            &vgradient(0.0, h, with_alpha(t.color("sheen"), 0.3), with_alpha(t.color("sheen"), 0.0)),
            FillRule::Winding,
            tf,
            None,
        );
    }
    if let Some(p) = rounded_rect(0.5, 0.5, w - 1.0, h - 1.0, [r - 0.5; 4]) {
        let hair = Stroke { width: 1.0, ..Stroke::default() };
        pm.stroke_path(&p, &paint(with_alpha(t.color("accent"), 0.55)), &hair, tf, None);
    }
    Frame { pixels: to_argb8888(&pm), size: (cw * k, ch * k), offset: (0, 0) }
}

// ---- Bildschirme umschalten (Super+P) ---------------------------------------------------------

const PROJECTION_TILE: (i32, i32) = (176, 124);
const PROJECTION_PAD: i32 = 16;
const PROJECTION_GAP: i32 = 8;
/// Logische Größe der Karte (ohne Schatten): vier Felder, darunter eine Hinweiszeile
pub const PROJECTION_SIZE: (i32, i32) =
    (2 * PROJECTION_PAD + 4 * PROJECTION_TILE.0 + 3 * PROJECTION_GAP, 2 * PROJECTION_PAD + PROJECTION_TILE.1 + 28);
/// Logische Größe von Nachfrage und Hinweis
pub const MESSAGE_SIZE: (i32, i32) = (460, 92);

/// Feld `i` der Karte (x, y, w, h)
pub fn projection_tile(i: usize) -> (i32, i32, i32, i32) {
    let (w, h) = PROJECTION_TILE;
    (PROJECTION_PAD + i as i32 * (w + PROJECTION_GAP), PROJECTION_PAD, w, h)
}

pub fn projection_hit(x: f64, y: f64) -> Option<usize> {
    (0..4).find(|&i| {
        let (tx, ty, w, h) = projection_tile(i);
        x >= tx as f64 && x < (tx + w) as f64 && y >= ty as f64 && y < (ty + h) as f64
    })
}

pub fn projection_mark(scale: i32) -> Frame {
    selection_mark(PROJECTION_TILE, scale)
}

/// Karte mit den vier Arten, mehrere Bildschirme zu nutzen (Reihenfolge projection::MODES). Das
/// Bild je Feld zeigt zwei Monitore: leuchtend = an, blass = aus; der helle Balken ist die
/// Arbeitsfläche (doppelt beim Duplizieren, durchgehend beim Erweitern). Unter dem geltenden
/// Modus steht „Aktiv“, nicht wählbare Felder sind gedämpft.
pub fn projection_card(labels: [&str; 4], current: usize, hover: Option<usize>, enabled: [bool; 4], hint: &str, scale: i32) -> Frame {
    let t = tokens();
    let k = scale.max(1);
    let kf = k as f32;
    let (w, h) = PROJECTION_SIZE;
    let (mut pm, pad) = floating_card(w, h, k);
    let tf = Transform::from_scale(kf, kf).pre_translate(pad as f32, pad as f32);
    let (ox, oy) = (pad as f32 * kf, pad as f32 * kf);
    let line = Stroke { width: 1.75, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Stroke::default() };
    for (i, label) in labels.iter().enumerate() {
        let (tx, ty, tw, th) = projection_tile(i);
        let (tx, ty, tw, th) = (tx as f32, ty as f32, tw as f32, th as f32);
        let dim = if enabled[i] { 1.0 } else { 0.35 };
        if hover == Some(i) && enabled[i] {
            if let Some(p) = rounded_rect(tx, ty, tw, th, [t.radius("lg") as f32; 4]) {
                pm.fill_path(&p, &paint(t.color("state-hover")), FillRule::Winding, tf, None);
            }
        }
        let accent = t.color("accent");
        let (mw, mh, gap) = (50.0, 34.0, 8.0);
        let (gx, gy) = (tx + (tw - 2.0 * mw - gap) / 2.0, ty + 20.0);
        for (side, on) in [(0.0, i != 3), (1.0, i != 0)] {
            let x = gx + side * (mw + gap);
            let col = if on { with_alpha(accent, dim) } else { with_alpha(t.color("text-tertiary"), 0.45 * dim) };
            if let Some(p) = rounded_rect(x, gy, mw, mh, [6.0; 4]) {
                if on {
                    pm.fill_path(&p, &paint(with_alpha(accent, 0.18 * dim)), FillRule::Winding, tf, None);
                }
                pm.stroke_path(&p, &paint(col), &line, tf, None);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(x + mw / 2.0, gy + mh + 1.0);
            pb.line_to(x + mw / 2.0, gy + mh + 6.0);
            pb.move_to(x + mw / 2.0 - 8.0, gy + mh + 6.0);
            pb.line_to(x + mw / 2.0 + 8.0, gy + mh + 6.0);
            if let Some(p) = pb.finish() {
                pm.stroke_path(&p, &paint(col), &line, tf, None);
            }
        }
        let right = gx + mw + gap;
        let content: &[(f32, f32)] = match i {
            0 => &[(gx + 12.0, mw - 24.0)],
            1 => &[(gx + 12.0, mw - 24.0), (right + 12.0, mw - 24.0)],
            2 => &[(gx + 12.0, 2.0 * mw + gap - 24.0)],
            _ => &[(right + 12.0, mw - 24.0)],
        };
        for (x, cw) in content {
            if let Some(p) = rounded_rect(*x, gy + 13.0, *cw, 8.0, [4.0; 4]) {
                pm.fill_path(&p, &paint(with_alpha(t.color("text-primary"), 0.9 * dim)), FillRule::Winding, tf, None);
            }
        }
        let (x0, x1) = (ox + (tx + 6.0) * kf, ox + (tx + tw - 6.0) * kf);
        draw_text(&mut pm, label, 13.0 * kf, x0, x1, oy + (ty + 84.0) * kf, with_alpha(t.color("text-primary"), dim), true);
        if i == current {
            draw_text(&mut pm, "Aktiv", 11.0 * kf, x0, x1, oy + (ty + 103.0) * kf, accent, true);
        }
    }
    let cy = oy + (h - PROJECTION_PAD - 4) as f32 * kf;
    draw_text(&mut pm, hint, 12.0 * kf, ox, ox + w as f32 * kf, cy, t.color("text-secondary"), true);
    Frame { pixels: to_argb8888(&pm), size: (pm.width() as i32, pm.height() as i32), offset: (-pad, -pad) }
}

/// Kleine Karte mit Überschrift und einer Zeile Text
pub fn message_card(title: &str, text: &str, scale: i32) -> Frame {
    let t = tokens();
    let k = scale.max(1);
    let kf = k as f32;
    let (w, h) = MESSAGE_SIZE;
    let (mut pm, pad) = floating_card(w, h, k);
    let (ox, oy) = (pad as f32 * kf, pad as f32 * kf);
    let (x0, x1) = (ox + 16.0 * kf, ox + (w as f32 - 16.0) * kf);
    draw_text(&mut pm, title, 16.0 * kf, x0, x1, oy + 32.0 * kf, t.color("text-primary"), true);
    draw_text(&mut pm, text, 13.0 * kf, x0, x1, oy + 60.0 * kf, t.color("text-secondary"), true);
    Frame { pixels: to_argb8888(&pm), size: (pm.width() as i32, pm.height() as i32), offset: (-pad, -pad) }
}

// ---- Programm reagiert nicht (hang.rs) --------------------------------------------------------

/// Logische Größe der Karte (ohne Schatten)
pub const HANG_SIZE: (i32, i32) = (520, 172);

/// Knopf `i` von `n` (x, y, w, h)
pub fn hang_button(i: usize, n: usize) -> (i32, i32, i32, i32) {
    let (pad, gap, h, n) = (20, 8, 40, n.max(1) as i32);
    let w = (HANG_SIZE.0 - 2 * pad - (n - 1) * gap) / n;
    (pad + i as i32 * (w + gap), HANG_SIZE.1 - pad - h, w, h)
}

pub fn hang_hit(n: usize, x: f64, y: f64) -> Option<usize> {
    (0..n).find(|&i| {
        let (bx, by, w, h) = hang_button(i, n);
        x >= bx as f64 && x < (bx + w) as f64 && y >= by as f64 && y < (by + h) as f64
    })
}

/// Überschrift, zwei Zeilen Text, darunter die Knöpfe (Beschriftung, gefährlich?). Der erste ist
/// der empfohlene, `sel` trägt den Ring der Tastatur.
pub fn hang_card(title: &str, lines: [&str; 2], buttons: &[(&str, bool)], sel: usize, hover: Option<usize>, scale: i32) -> Frame {
    let t = tokens();
    let k = scale.max(1);
    let kf = k as f32;
    let (w, h) = HANG_SIZE;
    let (mut pm, pad) = floating_card(w, h, k);
    let tf = Transform::from_scale(kf, kf).pre_translate(pad as f32, pad as f32);
    let (ox, oy) = (pad as f32 * kf, pad as f32 * kf);
    let (x0, x1) = (ox + 20.0 * kf, ox + (w as f32 - 20.0) * kf);
    draw_text(&mut pm, title, 16.0 * kf, x0, x1, oy + 32.0 * kf, t.color("text-primary"), false);
    for (i, l) in lines.iter().enumerate() {
        draw_text(&mut pm, l, 13.0 * kf, x0, x1, oy + (60.0 + 20.0 * i as f32) * kf, t.color("text-secondary"), false);
    }
    for (i, (label, danger)) in buttons.iter().enumerate() {
        let (bx, by, bw, bh) = hang_button(i, buttons.len());
        let (bx, by, bw, bh) = (bx as f32, by as f32, bw as f32, bh as f32);
        let r = t.radius("md") as f32;
        let over = hover == Some(i);
        let (fill, ink) = match (i, danger) {
            (0, _) => (t.color(if over { "accent-hover" } else { "accent" }), t.color("text-on-accent")),
            (_, true) if over => (t.color("danger"), t.color("text-on-danger")),
            (_, true) => (t.color("state-hover"), t.color("danger")),
            _ => (t.color(if over { "border" } else { "state-hover" }), t.color("text-primary")),
        };
        if let Some(p) = rounded_rect(bx, by, bw, bh, [r; 4]) {
            pm.fill_path(&p, &paint(fill), FillRule::Winding, tf, None);
        }
        if sel == i {
            if let Some(p) = rounded_rect(bx - 3.0, by - 3.0, bw + 6.0, bh + 6.0, [r + 3.0; 4]) {
                pm.stroke_path(&p, &paint(t.color("accent")), &Stroke { width: 1.5, ..Stroke::default() }, tf, None);
            }
        }
        let (tx0, tx1) = (ox + (bx + 8.0) * kf, ox + (bx + bw - 8.0) * kf);
        draw_text(&mut pm, label, 13.0 * kf, tx0, tx1, oy + (by + bh / 2.0) * kf, ink, true);
    }
    Frame { pixels: to_argb8888(&pm), size: (pm.width() as i32, pm.height() as i32), offset: (-pad, -pad) }
}

// ---- Zoom-Anzeige (zoom_pill.rs) --------------------------------------------------------------

/// Undurchsichtige Pille mit Schatten, wenn es kein GPU-Glas gibt
pub fn solid_pill(w: i32, h: i32, scale: i32) -> Frame {
    let k = scale.max(1);
    let r = h as f32 / 2.0;
    let mut f = panel_shadow(w, h, r, k);
    let (pad_x, pad_y) = (-f.offset.0 as f32, -f.offset.1 as f32);
    let Some(mut pm) = Pixmap::new(f.size.0 as u32, f.size.1 as u32) else { return f };
    let t = tokens();
    let tf = Transform::from_scale(k as f32, k as f32).pre_translate(pad_x, pad_y);
    if let Some(p) = rounded_rect(0.5, 0.5, w as f32 - 1.0, h as f32 - 1.0, [r; 4]) {
        pm.fill_path(&p, &paint(with_alpha(t.color("surface-raised"), 1.0)), FillRule::Winding, tf, None);
        pm.stroke_path(&p, &paint(t.color("border")), &Stroke { width: 1.0, ..Stroke::default() }, tf, None);
    }
    for (d, s) in f.pixels.chunks_exact_mut(4).zip(to_argb8888(&pm).chunks_exact(4)) {
        let rest = 255 - s[3] as u32;
        for (d, s) in d.iter_mut().zip(s) {
            *d = (*s as u32 + *d as u32 * rest / 255).min(255) as u8;
        }
    }
    f
}

const ZOOM_TEXT: f32 = 15.0;
const ZOOM_LABEL: f32 = 13.0;

/// Breite der Pille „Zurücksetzen“ (logisch)
pub fn zoom_reset_width(label: &str) -> i32 {
    let text = ui_font().map_or(80.0, |f| f.line(label, ZOOM_LABEL, None).width);
    text.ceil() as i32 + 36
}

/// Zahl, deren Ziffern gerade von `before` nach `now` rollen (`progress` 0…1)
pub struct Rolling {
    pub before: u32,
    pub now: u32,
    pub progress: f32,
}

/// Prozentzahl um (`cx`, `cy`): Geänderte Ziffern rollen wie bei einem Zahlenschloss, die alte wandert hinaus,
/// wird gestaucht und dunkler, die neue rollt nach (DESIGN.md, Regel 6).
fn rolling_percent(pm: &mut Pixmap, r: &Rolling, px: f32, cx: f32, cy: f32, color: Color) {
    let Some(font) = ui_font() else { return };
    let digit = font.line("0", px, None).width;
    let (a, b) = (r.before.to_string(), r.now.to_string());
    let suffix = tf!("{} %", "{}%", b).trim_start_matches(|c: char| c.is_ascii_digit()).to_string();
    let tail = font.line(&suffix, px, None).width;
    // Kommt eine Stelle dazu, rückt die Zahl weich zur Seite
    let places = a.len() as f32 + (b.len() as f32 - a.len() as f32) * r.progress;
    let end = cx + (places * digit + tail) / 2.0;
    draw_text(pm, &suffix, px, end - tail, end + px, cy, color, false);
    let up = if r.now > r.before { 1.0 } else { -1.0 };
    let place = |s: &str, i: usize| s.chars().rev().nth(i);
    for i in 0..a.len().max(b.len()) {
        let x = end - tail - (i + 1) as f32 * digit;
        let (old, new) = (place(&a, i), place(&b, i));
        if old == new || r.progress >= 1.0 {
            if let Some(c) = new {
                rolling_digit(pm, c, px, (x, cy), digit, 0.0, color);
            }
            continue;
        }
        for (c, turn) in [(old, -up * r.progress), (new, up * (1.0 - r.progress))] {
            if let Some(c) = c {
                rolling_digit(pm, c, px, (x, cy), digit, turn, color);
            }
        }
    }
}

/// Eine Ziffer auf der Walze: `turn` −1 (oben hinaus) … 0 (Mitte) … 1 (unten)
fn rolling_digit(pm: &mut Pixmap, c: char, px: f32, (x, cy): (f32, f32), digit: f32, turn: f32, color: Color) {
    if turn == 0.0 {
        return draw_text(pm, &c.to_string(), px, x, x + 2.0 * px, cy, color, false);
    }
    let (w, h) = ((digit + 4.0).ceil(), (px * 1.8).ceil());
    let Some(mut tmp) = Pixmap::new(w as u32, h as u32) else { return };
    draw_text(&mut tmp, &c.to_string(), px, 2.0, w + px, h / 2.0, color, false);
    let away = turn.abs().min(1.0);
    let squish = 1.0 - 0.55 * away;
    let paint =
        tiny_skia::PixmapPaint { opacity: (1.0 - away).powf(1.5), quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
    let (x, y) = (x - 2.0, cy + turn * px * 1.25 - h / 2.0 * squish);
    pm.draw_pixmap(0, 0, tmp.as_ref(), &paint, Transform::from_row(1.0, 0.0, 0.0, squish, x, y), None);
}

/// Inhalt beider Pillen: Zahl links (`number` breit), nach `gap` die Beschriftung zum Zurücksetzen
pub fn zoom_text(size: (i32, i32), number: i32, gap: i32, value: &Rolling, label: &str, hover: bool, scale: i32) -> Frame {
    let t = tokens();
    let k = scale.max(1);
    let kf = k as f32;
    let (mut pm, tf) = canvas(size.0, size.1, k);
    let (h, left) = (size.1 as f32, (number + gap) as f32);
    let cy = h / 2.0 * kf;
    rolling_percent(&mut pm, value, ZOOM_TEXT * kf, number as f32 / 2.0 * kf, cy, t.color("text-primary"));
    if hover {
        let w = size.0 as f32 - left;
        if let Some(p) = rounded_rect(left + 4.0, 4.0, w - 8.0, h - 8.0, [h / 2.0 - 4.0; 4]) {
            pm.fill_path(&p, &paint(t.color("state-hover")), FillRule::Winding, tf, None);
        }
    }
    let ink = t.color(if hover { "text-primary" } else { "text-secondary" });
    draw_text(&mut pm, label, ZOOM_LABEL * kf, left * kf, size.0 as f32 * kf, cy, ink, true);
    Frame { pixels: to_argb8888(&pm), size: (pm.width() as i32, pm.height() as i32), offset: (0, 0) }
}

// ---- Videoqualität ---------------------------------------------------------------------------

/// Durchmesser des Zahnrads am schwebenden Video (logisch)
pub const QUALITY_GEAR: i32 = 26;
const QUALITY_ROW: i32 = 28;
const QUALITY_PAD: i32 = 8;

/// Größe der Liste mit `n` Stufen (logisch)
pub fn quality_size(n: usize) -> (i32, i32) {
    (136, n as i32 * QUALITY_ROW + 2 * QUALITY_PAD)
}

/// Zeile der Liste in der Höhe `y` ab ihrer Oberkante
pub fn quality_row(y: f64) -> Option<usize> {
    let y = y - QUALITY_PAD as f64;
    (y >= 0.0).then_some((y / QUALITY_ROW as f64) as usize)
}

/// Offene Liste: Lage, Stufen (Beschriftung, gewählt) und die Zeile unter dem Zeiger
type QualityList<'a> = ((i32, i32), &'a [(&'a str, bool)], Option<usize>);

/// Zahnrad (bei `gear`) und, falls offen, die Liste in einer Fläche `size` (alles logisch)
pub fn video_quality(size: (i32, i32), gear: (i32, i32), hover: bool, list: Option<QualityList>, scale: i32) -> Frame {
    let t = tokens();
    let k = scale.max(1);
    let kf = k as f32;
    let menu = list.map(|(at, rows, row)| {
        let (w, h) = quality_size(rows.len());
        let (mut card, pad) = floating_card(w, h, k);
        for (i, (label, on)) in rows.iter().enumerate() {
            let y = (QUALITY_PAD + i as i32 * QUALITY_ROW) as f32;
            if row == Some(i) {
                let tf = Transform::from_scale(kf, kf).pre_translate(pad as f32, pad as f32);
                if let Some(p) = rounded_rect(6.0, y, w as f32 - 12.0, QUALITY_ROW as f32, [t.radius("sm") as f32; 4]) {
                    card.fill_path(&p, &paint(t.color("state-hover")), FillRule::Winding, tf, None);
                }
            }
            let color = if *on { t.color("accent") } else { t.color("text-primary") };
            let mid = (pad as f32 + y + QUALITY_ROW as f32 / 2.0) * kf;
            draw_text(&mut card, label, 13.0 * kf, pad as f32 * kf, (pad + w) as f32 * kf, mid, color, true);
        }
        (at, card, pad)
    });
    let pad = menu.as_ref().map_or(0, |(_, _, pad)| *pad);
    let mut pm = Pixmap::new(((size.0 + 2 * pad) * k) as u32, ((size.1 + 2 * pad) * k) as u32).expect("Fläche > 0");
    if let Some((at, card, _)) = &menu {
        pm.draw_pixmap(at.0 * k, at.1 * k, card.as_ref(), &tiny_skia::PixmapPaint::default(), Transform::identity(), None);
    }
    let r = QUALITY_GEAR as f32 / 2.0;
    let tf = Transform::from_scale(kf, kf).pre_translate((pad + gear.0) as f32 + r, (pad + gear.1) as f32 + r);
    if hover || menu.is_some() {
        if let Some(p) = PathBuilder::from_circle(0.0, 0.0, r) {
            pm.fill_path(&p, &paint(t.color("state-hover")), FillRule::Winding, tf, None);
        }
    }
    if let Some(p) = gear_path(7.5) {
        pm.fill_path(&p, &paint(t.color("text-primary")), FillRule::EvenOdd, tf, None);
    }
    Frame { pixels: to_argb8888(&pm), size: (pm.width() as i32, pm.height() as i32), offset: (-pad, -pad) }
}

/// Zahnrad mit acht Zähnen um den Ursprung, Loch in der Mitte (gerade-ungerade füllen)
fn gear_path(outer: f32) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    let step = std::f32::consts::TAU / 8.0;
    for i in 0..8 {
        for (turn, d) in [(-0.32, 0.76), (-0.2, 1.0), (0.2, 1.0), (0.32, 0.76)] {
            let (sin, cos) = ((i as f32 + turn) * step).sin_cos();
            let (x, y) = (cos * outer * d, sin * outer * d);
            if pb.is_empty() {
                pb.move_to(x, y)
            } else {
                pb.line_to(x, y)
            }
        }
    }
    pb.close();
    pb.push_circle(0.0, 0.0, outer * 0.38);
    pb.finish()
}

// ---- Einblendung für Medientasten ------------------------------------------------------------

/// Logische Größe der Lautstärke-/Helligkeits-Einblendung (ohne Schatten).
pub const OSD_SIZE: (i32, i32) = (320, 76);

/// Einblendung nach einer Medientaste: Überschrift mit Prozentwert und ein Balken. Über 100 %
/// (nur Lautstärke, bis `max`) wird der überstehende Teil in Warnfarbe gezeichnet, eine feine
/// Marke zeigt die 100-%-Grenze. Stumm: Balken gedämpft, Text „Stumm“.
pub fn osd(kind: &str, label: &str, level: Option<f32>, max: f32, muted: bool, scale: i32) -> Frame {
    let t = tokens();
    let k = scale.max(1);
    let kf = k as f32;
    let (w, h) = OSD_SIZE;
    let (mut pm, pad) = floating_card(w, h, k);
    let tf = Transform::from_scale(kf, kf).pre_translate(pad as f32, pad as f32);
    let (ox, oy) = (pad as f32 * kf, pad as f32 * kf);
    let max = max.max(1.0);
    let lv = level.unwrap_or(0.0).clamp(0.0, max);
    let pct = match (muted, level) {
        (true, _) => "Stumm".to_string(),
        (false, Some(l)) => tf!("{} %", "{}%", (l * 100.0).round() as i32),
        (false, None) => String::new(),
    };
    // Symbol links in einer eingelassenen runden Mulde, Beschriftung und Balken rechts daneben
    let (gc, gr) = ((18.0 + 20.0, h as f32 / 2.0), 20.0);
    if let Some(p) = PathBuilder::from_circle(gc.0, gc.1, gr) {
        pm.fill_path(&p, &paint(with_alpha(t.color("surface-sunken"), 0.55)), FillRule::Winding, tf, None);
        pm.stroke_path(&p, &paint(t.color("border")), &Stroke { width: 1.0, ..Stroke::default() }, tf, None);
    }
    let gcol = if muted {
        t.color("text-tertiary")
    } else if lv > 1.0 {
        t.color("warning")
    } else {
        t.color("accent")
    };
    osd_glyph(&mut pm, kind, lv, muted, gc, gcol, tf);
    let x0 = 70.0;
    let x1 = w as f32 - 22.0;
    if !pct.is_empty() {
        let c = if muted {
            t.color("text-tertiary")
        } else if lv > 1.0 {
            t.color("warning")
        } else {
            t.color("text-secondary")
        };
        // Rechtsbündig an der Balkenkante, damit Zahl und Balkenende eine Linie bilden
        let pw = text_width(&pct, 13.0 * kf) / kf;
        draw_text(&mut pm, &pct, 13.0 * kf, ox + (x1 - pw) * kf, ox + (x1 + 1.0) * kf, oy + 27.0 * kf, c, false);
        draw_text(&mut pm, label, 14.0 * kf, ox + x0 * kf, ox + (x1 - pw - 12.0) * kf, oy + 27.0 * kf, t.color("text-primary"), false);
    } else {
        draw_text(&mut pm, label, 14.0 * kf, ox + x0 * kf, ox + x1 * kf, oy + 27.0 * kf, t.color("text-primary"), false);
    }
    // Balken: eingelassene Rinne, Füllung mit Lichtkante oben
    let (by, bh) = (44.0, 8.0);
    let tw = x1 - x0;
    if let Some(p) = rounded_rect(x0, by, tw, bh, [bh / 2.0; 4]) {
        pm.fill_path(&p, &paint(with_alpha(t.color("surface-sunken"), 0.7)), FillRule::Winding, tf, None);
        pm.fill_path(&p, &paint(with_alpha(t.color("text-primary"), 0.06)), FillRule::Winding, tf, None);
    }
    if level.is_some() {
        let full = tw / max; // Breite für 100 %
        let base = if muted { with_alpha(t.color("text-tertiary"), 0.6) } else { t.color("accent") };
        let normal = lv.min(1.0) * full;
        if normal > 0.5 {
            if let Some(p) = rounded_rect(x0, by, normal.max(bh), bh, [bh / 2.0; 4]) {
                pm.fill_path(&p, &vgradient(by, by + bh, lighten(base, 0.25), base), FillRule::Winding, tf, None);
            }
        }
        if lv > 1.0 && !muted {
            let over = (lv - 1.0) * full;
            if let Some(p) = rounded_rect(x0 + full - bh / 2.0, by, over + bh / 2.0, bh, [0.0, bh / 2.0, bh / 2.0, 0.0]) {
                let wc = t.color("warning");
                pm.fill_path(&p, &vgradient(by, by + bh, lighten(wc, 0.25), wc), FillRule::Winding, tf, None);
            }
        }
        if max > 1.0 {
            if let Some(r) = tiny_skia::Rect::from_xywh(x0 + full - 0.75, by - 3.0, 1.5, bh + 6.0) {
                pm.fill_rect(r, &paint(with_alpha(t.color("text-primary"), 0.55)), tf, None);
            }
        }
    }
    Frame { pixels: to_argb8888(&pm), size: (pm.width() as i32, pm.height() as i32), offset: (-pad, -pad) }
}

/// Breite eines Texts in Pixeln (wie `draw_text` setzt).
fn text_width(text: &str, px: f32) -> f32 {
    ui_font().map_or(0.0, |f| f.line(text, px, None).width)
}

/// Symbol der Einblendung um `c` (logisch): Lautsprecher mit 0–3 Wellen je nach Pegel (stumm:
/// Kreuz), Sonne mit Strahlen für Helligkeit, Mikrofon.
fn osd_glyph(pm: &mut Pixmap, kind: &str, level: f32, muted: bool, c: (f32, f32), col: Color, tf: Transform) {
    let (cx, cy) = c;
    let line = Stroke { width: 1.8, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Stroke::default() };
    let pt = paint(col);
    match kind {
        "brightness" => {
            if let Some(p) = PathBuilder::from_circle(cx, cy, 4.2) {
                pm.fill_path(&p, &pt, FillRule::Winding, tf, None);
            }
            let mut pb = PathBuilder::new();
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                let (s, co) = a.sin_cos();
                pb.move_to(cx + co * 7.0, cy + s * 7.0);
                pb.line_to(cx + co * 9.5, cy + s * 9.5);
            }
            if let Some(p) = pb.finish() {
                pm.stroke_path(&p, &pt, &line, tf, None);
            }
        }
        "mic" => {
            if let Some(p) = rounded_rect(cx - 3.5, cy - 9.0, 7.0, 12.0, [3.5; 4]) {
                pm.fill_path(&p, &pt, FillRule::Winding, tf, None);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 6.5, cy - 1.0);
            pb.quad_to(cx - 6.5, cy + 6.0, cx, cy + 6.0);
            pb.quad_to(cx + 6.5, cy + 6.0, cx + 6.5, cy - 1.0);
            pb.move_to(cx, cy + 6.0);
            pb.line_to(cx, cy + 9.5);
            if muted {
                pb.move_to(cx - 8.0, cy - 9.0);
                pb.line_to(cx + 8.0, cy + 9.0);
            }
            if let Some(p) = pb.finish() {
                pm.stroke_path(&p, &pt, &line, tf, None);
            }
        }
        _ => {
            let bx = cx - 4.5;
            let mut body = PathBuilder::new();
            body.move_to(bx - 5.0, cy - 3.2);
            body.line_to(bx - 1.5, cy - 3.2);
            body.line_to(bx + 3.5, cy - 7.5);
            body.line_to(bx + 3.5, cy + 7.5);
            body.line_to(bx - 1.5, cy + 3.2);
            body.line_to(bx - 5.0, cy + 3.2);
            body.close();
            if let Some(p) = body.finish() {
                pm.fill_path(&p, &pt, FillRule::Winding, tf, None);
                pm.stroke_path(&p, &pt, &Stroke { width: 1.2, line_join: tiny_skia::LineJoin::Round, ..Stroke::default() }, tf, None);
            }
            let mut pb = PathBuilder::new();
            if muted {
                pb.move_to(bx + 7.0, cy - 3.5);
                pb.line_to(bx + 14.0, cy + 3.5);
                pb.move_to(bx + 14.0, cy - 3.5);
                pb.line_to(bx + 7.0, cy + 3.5);
            } else {
                let waves = if level <= 0.0 {
                    0
                } else if level < 0.34 {
                    1
                } else if level < 0.67 {
                    2
                } else {
                    3
                };
                for i in 0..waves {
                    let r = 6.0 + i as f32 * 3.6;
                    let (a0, a1) = (-0.85f32, 0.85f32);
                    let (s0, c0) = a0.sin_cos();
                    let (s1, c1) = a1.sin_cos();
                    let (mx, my) = (bx + 3.5, cy);
                    // Bogen als quadratische Kurve: Kontrollpunkt auf der Winkelhalbierenden
                    pb.move_to(mx + c0 * r, my + s0 * r);
                    pb.quad_to(mx + r / (0.85f32).cos(), my, mx + c1 * r, my + s1 * r);
                }
            }
            if let Some(p) = pb.finish() {
                pm.stroke_path(&p, &pt, &line, tf, None);
            }
        }
    }
}

/// Monogramm-Kachel für Apps ohne Icon im Alt+Tab-Umschalter (logische Koordinaten).
#[allow(clippy::too_many_arguments)]
pub(crate) fn monogram(
    pm: &mut Pixmap,
    title: &str,
    app: &str,
    ix: f32,
    iy: f32,
    is: f32,
    dim: f32,
    ox: f32,
    oy: f32,
    kf: f32,
    tf: Transform,
) {
    let t = tokens();
    let hair = Stroke { width: 1.0, ..Stroke::default() };
    let name = if app.is_empty() { title } else { app };
    let hues = ["glow-lagoon", "glow-coral", "glow-sun", "info"];
    let hash = name.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    let base = t.color(hues[(hash as usize) % hues.len()]);
    if let Some(p) = rounded_rect(ix, iy, is, is, [is * 0.26; 4]) {
        pm.fill_path(
            &p,
            &vgradient(iy, iy + is, with_alpha(lighten(base, 0.18), dim), with_alpha(darken(base, 0.18), dim)),
            FillRule::Winding,
            tf,
            None,
        );
        pm.stroke_path(&p, &paint(with_alpha(t.color("edge-light-soft"), dim)), &hair, tf, None);
    }
    // Monogramm aus dem eigentlichen App-Namen: „org.codeberg.dnkl.foot“ → f, „nocta-files“ → f
    let short = name.rsplit('.').next().unwrap_or(name);
    let short = short.strip_prefix("nocta-").unwrap_or(short);
    let initial: String = short.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
    draw_text(
        pm,
        &initial,
        14.0 * kf,
        ox + ix * kf,
        ox + (ix + is) * kf,
        oy + (iy + is / 2.0) * kf,
        with_alpha(t.color("text-primary"), dim),
        true,
    );
}

// ---- Einrasten -------------------------------------------------------------------------------

/// Vorschau der Zielfläche beim Einrasten: zartes Akzentglas mit Lichtkante (ARGB8888 in
/// Gerätepixeln, `w`×`h` logisch). Liegt hinter dem gezogenen Fenster.
pub fn snap_preview(w: i32, h: i32, scale: i32) -> Vec<u8> {
    let t = tokens();
    let (mut pm, tf) = canvas(w, h, scale);
    let (wf, hf) = (w as f32, h as f32);
    let r = window_radius(false);
    if let Some(shape) = rounded_rect(0.0, 0.0, wf, hf, [r; 4]) {
        pm.fill_path(&shape, &paint(with_alpha(t.color("surface-raised"), 0.55)), FillRule::Winding, tf, None);
        pm.fill_path(&shape, &paint(with_alpha(t.color("accent"), 0.16)), FillRule::Winding, tf, None);
        let mut mask = tiny_skia::Mask::new(pm.width(), pm.height()).unwrap();
        mask.fill_path(&shape, FillRule::Winding, true, tf);
        if let Some(rect) = tiny_skia::Rect::from_xywh(0.0, 0.0, wf, hf) {
            pm.fill_rect(rect, &radial(wf * 0.15, 0.0, wf.max(hf) * 0.8, with_alpha(t.color("sheen"), 0.5)), tf, Some(&mask));
        }
    }
    let mut s = Stroke::default();
    s.width = 2.0;
    if let Some(p) = rounded_rect(1.0, 1.0, wf - 2.0, hf - 2.0, [(r - 1.0).max(0.0); 4]) {
        pm.stroke_path(&p, &paint(with_alpha(t.color("accent"), 0.85)), &s, tf, None);
    }
    to_argb8888(&pm)
}

/// Layout-Auswahl beim Ziehen an den oberen Rand: schwebende Glasleiste mit Mini-Bildschirmen,
/// deren Felder unter dem Zeiger sich mit Akzent füllen. Schwebt → weicher Schatten.
pub fn snap_chooser(w: i32, h: i32, hover: Option<(usize, usize)>, scale: i32) -> Frame {
    let t = tokens();
    let k = scale.max(1);
    let kf = k as f32;
    let radius = t.radius("xl") as f32;
    let names = ["window-contact", "window-active"];
    let pad = names.iter().map(|n| (t.shadows[*n].0.blur + t.shadows[*n].0.y.abs()).ceil() as i32).max().unwrap_or(0) + 2;
    let (pw, ph) = ((w + 2 * pad) * k, (h + 2 * pad) * k);
    let mut pm = Pixmap::new(pw as u32, ph as u32).expect("Fläche > 0");
    for n in names {
        let (sh, c) = &t.shadows[n];
        shadow_layer(&mut pm, pad * k, w, h, radius, sh, *c, kf);
    }
    let tf = Transform::from_scale(kf, kf).pre_translate(pad as f32, pad as f32);
    let (wf, hf) = (w as f32, h as f32);
    if let Some(shape) = rounded_rect(0.0, 0.0, wf, hf, [radius; 4]) {
        let mut clear = Paint::default();
        clear.blend_mode = tiny_skia::BlendMode::Clear;
        clear.anti_alias = true;
        pm.fill_path(&shape, &clear, FillRule::Winding, tf, None);
        pm.fill_path(&shape, &paint(t.color("background")), FillRule::Winding, tf, None);
        pm.fill_path(&shape, &paint(t.color("surface-raised")), FillRule::Winding, tf, None);
        let mut s = Stroke::default();
        s.width = 1.0;
        if let Some(p) = rounded_rect(0.5, 0.5, wf - 1.0, hf - 1.0, [radius - 0.5; 4]) {
            pm.stroke_path(&p, &paint(t.color("border")), &s, tf, None);
            let e = t.color("edge-light");
            pm.stroke_path(&p, &vgradient(0.0, hf, e, with_alpha(e, 0.1)), &s, tf, None);
        }
    }
    for (l, zones) in crate::snap::LAYOUTS.iter().enumerate() {
        let hovered_layout = hover.is_some_and(|(hl, _)| hl == l);
        for z in 0..zones.len() {
            let r = crate::snap::cell_zone(l, z);
            let on = hover == Some((l, z));
            let fill = if on {
                t.color("accent")
            } else if hovered_layout {
                with_alpha(t.color("text-primary"), 0.22)
            } else {
                with_alpha(t.color("text-primary"), 0.12)
            };
            if let Some(p) = rounded_rect(r.loc.x, r.loc.y, r.size.w, r.size.h, [5.0; 4]) {
                pm.fill_path(&p, &paint(fill), FillRule::Winding, tf, None);
            }
        }
    }
    Frame { pixels: to_argb8888(&pm), size: (pw, ph), offset: (-pad, -pad) }
}

// ---- Bildschirmtastatur (osk.rs) ---------------------------------------------------------------

/// Eine Taste in `pm` zeichnen; `ox`/`oy` Versatz in logischen Pixeln, `kf` Skalierung
fn osk_key(pm: &mut Pixmap, key: &crate::osk::Key, pressed: bool, ox: f32, oy: f32, kf: f32) {
    let t = tokens();
    let tf = Transform::from_scale(kf, kf).pre_translate(ox, oy);
    let (x, y, w, h) = key.rect;
    let fill = if pressed || key.on {
        t.color("accent")
    } else if key.special {
        with_alpha(t.color("text-primary"), 0.05)
    } else {
        with_alpha(t.color("text-primary"), 0.12)
    };
    if let Some(p) = rounded_rect(x, y, w, h, [t.radius("md") as f32; 4]) {
        pm.fill_path(&p, &paint(fill), FillRule::Winding, tf, None);
        let e = t.color("edge-light");
        let s = Stroke { width: 1.0, ..Stroke::default() };
        pm.stroke_path(&p, &vgradient(y, y + h, with_alpha(e, 0.25), with_alpha(e, 0.03)), &s, tf, None);
    }
    // Schrift und Symbole wachsen mit der Taste (D-238)
    let f = (h / 54.0).min(w / 48.0).clamp(0.55, 1.8);
    let col = t.color(if pressed || key.on { "text-on-accent" } else { "text-primary" });
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    if key.special && osk_symbol(pm, &key.label, 0.0, 0.0, col, tf.pre_translate(cx, cy).pre_scale(f, f)) {
        return;
    }
    let px = f * if key.special { 14.0 } else { 20.0 };
    draw_text(pm, &key.label, px * kf, (x + ox + 2.0) * kf, (x + w + ox - 2.0) * kf, (cy + oy) * kf, col, true);
    if !key.hint.is_empty() {
        let hc = t.color("text-tertiary");
        draw_text(pm, &key.hint, 11.0 * f * kf, (x + w + ox - 18.0 * f) * kf, (x + w + ox - 4.0) * kf, (y + oy + 10.0 * f) * kf, hc, true);
    }
}

/// Symbole der Sondertasten als Linien; false = Text zeichnen
fn osk_symbol(pm: &mut Pixmap, name: &str, cx: f32, cy: f32, col: Color, tf: Transform) -> bool {
    let mut b = PathBuilder::new();
    let mut line = |pts: &[(f32, f32)], close: bool| {
        for (i, (x, y)) in pts.iter().enumerate() {
            if i == 0 {
                b.move_to(cx + x, cy + y);
            } else {
                b.line_to(cx + x, cy + y);
            }
        }
        if close {
            b.close();
        }
    };
    match name {
        "backspace" => {
            line(&[(-11.0, 0.0), (-4.0, -7.0), (10.0, -7.0), (10.0, 7.0), (-4.0, 7.0)], true);
            line(&[(0.0, -3.0), (6.0, 3.0)], false);
            line(&[(6.0, -3.0), (0.0, 3.0)], false);
        }
        "enter" => {
            line(&[(8.0, -7.0), (8.0, 2.0), (-8.0, 2.0)], false);
            line(&[(-3.0, -3.0), (-8.0, 2.0), (-3.0, 7.0)], false);
        }
        "shift" => {
            line(&[(0.0, -8.0), (8.0, 0.0), (4.0, 0.0), (4.0, 7.0), (-4.0, 7.0), (-4.0, 0.0), (-8.0, 0.0)], true);
        }
        "up" => line(&[(-5.0, 3.0), (0.0, -3.0), (5.0, 3.0)], false),
        "down" => line(&[(-5.0, -3.0), (0.0, 3.0), (5.0, -3.0)], false),
        "left" => line(&[(3.0, -5.0), (-3.0, 0.0), (3.0, 5.0)], false),
        "right" => line(&[(-3.0, -5.0), (3.0, 0.0), (-3.0, 5.0)], false),
        "hide" => {
            line(&[(-10.0, -9.0), (10.0, -9.0), (10.0, 2.0), (-10.0, 2.0)], true);
            line(&[(-5.0, -1.5), (5.0, -1.5)], false);
            line(&[(-4.0, 6.0), (0.0, 10.0), (4.0, 6.0)], false);
        }
        "keyboard" => {
            line(&[(-12.0, -8.0), (12.0, -8.0), (12.0, 8.0), (-12.0, 8.0)], true);
            line(&[(-6.0, 4.0), (6.0, 4.0)], false);
            for x in [-7.5, -2.5, 2.5, 7.5] {
                line(&[(x - 0.6, -3.0), (x + 0.6, -3.0)], false);
            }
        }
        "lock" | "unlock" => {
            line(&[(-7.0, -1.0), (7.0, -1.0), (7.0, 8.0), (-7.0, 8.0)], true);
            // Offen: Bügel hebt sich rechts heraus
            let bow = [(-4.5, -1.0), (-4.5, -5.0), (-3.2, -8.0), (0.0, -9.3), (3.2, -8.0), (4.5, -5.0), (4.5, -1.0)];
            line(&bow[..if name == "lock" { 7 } else { 6 }], false);
            line(&[(0.0, 2.8), (0.0, 4.4)], false);
        }
        // Super öffnet den Starter: Raster wie im Dock
        "nocta" => {
            for (x, y) in [(-6.0, -6.0), (2.0, -6.0), (-6.0, 2.0), (2.0, 2.0)] {
                line(&[(x, y), (x + 4.0, y), (x + 4.0, y + 4.0), (x, y + 4.0)], true);
            }
        }
        _ => return false,
    }
    if let Some(p) = b.finish() {
        let s = Stroke { width: 1.7, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Stroke::default() };
        pm.stroke_path(&p, &paint(col), &s, tf, None);
    }
    true
}

/// Ganze Bildschirmtastatur `w`×`h` (logisch) mit Schatten; `held` = Teil der Griffleiste, an dem
/// gerade gezogen wird
pub fn osk(w: i32, h: i32, keys: &[crate::osk::Key], held: Option<crate::osk::Grip>, scale: i32) -> Frame {
    use crate::osk::Grip;
    let k = scale.max(1);
    let (mut pm, pad) = floating_card(w, h, k);
    let tf = Transform::from_scale(k as f32, k as f32).pre_translate(pad as f32, pad as f32);
    for grip in [Grip::Left, Grip::Middle, Grip::Right] {
        let mut b = PathBuilder::new();
        let (wf, mid) = (w as f32, w as f32 / 2.0);
        match grip {
            Grip::Middle => {
                b.move_to(mid - 22.0, 14.0);
                b.line_to(mid + 22.0, 14.0);
            }
            // Winkel, der der Ecke folgt
            _ => {
                let x = |v: f32| if grip == Grip::Left { v } else { wf - v };
                b.move_to(x(11.0), 24.0);
                b.quad_to(x(11.0), 11.0, x(24.0), 11.0);
            }
        }
        let col = tokens().color(if held == Some(grip) { "accent" } else { "text-tertiary" });
        if let Some(p) = b.finish() {
            let s =
                Stroke { width: if grip == Grip::Middle { 4.0 } else { 3.0 }, line_cap: tiny_skia::LineCap::Round, ..Stroke::default() };
            pm.stroke_path(&p, &paint(col), &s, tf, None);
        }
    }
    for key in keys {
        osk_key(&mut pm, key, false, pad as f32, pad as f32, k as f32);
    }
    Frame { pixels: to_argb8888(&pm), size: (pm.width() as i32, pm.height() as i32), offset: (-pad, -pad) }
}

/// Gedrückte Taste als eigenes kleines Bild, damit nicht bei jedem Tippen alles neu entsteht.
/// Versatz gilt ab der abgerundeten linken oberen Ecke der Taste.
pub fn osk_pressed(key: &crate::osk::Key, scale: i32) -> Frame {
    let k = scale.max(1);
    let (w, h) = (key.rect.2.ceil() as i32 + 3, key.rect.3.ceil() as i32 + 3);
    let mut pm = Pixmap::new((w * k) as u32, (h * k) as u32).expect("Fläche > 0");
    osk_key(&mut pm, key, true, 1.0 - key.rect.0.floor(), 1.0 - key.rect.1.floor(), k as f32);
    Frame { pixels: to_argb8888(&pm), size: (w * k, h * k), offset: (-1, -1) }
}

/// Ring um das Schloss, `part` (0…1) gefüllt, im Uhrzeigersinn ab oben. Er liegt außerhalb des
/// Knopfs und des Kreises unter dem Finger (touch_fx.rs), sonst verdeckte ihn der Finger.
pub fn osk_ring(button: i32, part: f32, scale: i32) -> Frame {
    let k = scale.max(1);
    let size = button + 24;
    let mut pm = Pixmap::new((size * k) as u32, (size * k) as u32).expect("Fläche > 0");
    let (c, r) = (size as f32 / 2.0, size as f32 / 2.0 - 2.0);
    let tf = Transform::from_scale(k as f32, k as f32);
    let mut arc = |part: f32, col: Color| {
        let steps = (part.clamp(0.0, 1.0) * 90.0).round() as i32;
        let mut b = PathBuilder::new();
        b.move_to(c, c - r);
        for i in 1..=steps {
            let a = i as f32 / 90.0 * std::f32::consts::TAU;
            b.line_to(c + r * a.sin(), c - r * a.cos());
        }
        if let Some(p) = b.finish().filter(|_| steps > 0) {
            let s = Stroke { width: 4.0, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Stroke::default() };
            pm.stroke_path(&p, &paint(col), &s, tf, None);
        }
    };
    arc(1.0, with_alpha(tokens().color("text-primary"), 0.2));
    arc(part, tokens().color("accent"));
    Frame { pixels: to_argb8888(&pm), size: (size * k, size * k), offset: (-12, -12) }
}

/// Runder Knopf neben der Bildschirmtastatur: Tastatur oder Schloss
pub fn osk_button(name: &str, size: i32, scale: i32) -> Frame {
    let k = scale.max(1);
    let (mut pm, pad) = floating_card(size, size, k);
    let tf = Transform::from_scale(k as f32, k as f32).pre_translate(pad as f32, pad as f32);
    let c = size as f32 / 2.0;
    osk_symbol(&mut pm, name, c, c, tokens().color("text-primary"), tf);
    Frame { pixels: to_argb8888(&pm), size: (pm.width() as i32, pm.height() as i32), offset: (-pad, -pad) }
}

#[cfg(test)]
mod stretch_tests {
    use super::*;

    #[test]
    fn card_shadow_equals_full_raster() {
        for (w, h, k) in [(1120, 352, 1), (583, 301, 2), (48, 48, 1)] {
            let ((a, pa), (b, pb)) = (card_shadow(w, h, k), card_shadow_full(w, h, k));
            assert_eq!((a.width(), a.height(), pa), (b.width(), b.height(), pb));
            let worst = a.data().iter().zip(b.data()).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(worst <= 1, "{w}x{h}: Abweichung {worst}");
        }
    }

    /// Gestreckter Schatten = voll gerechneter Schatten (höchstens Rundung um eine Stufe)
    #[test]
    fn stretched_shadow_equals_full_raster() {
        let same = |full: &Frame, st: &Stretch, what: &str| {
            assert_eq!(full.size, st.size, "{what}");
            assert_eq!(full.offset, st.small.offset, "{what}");
            let e = st.expand();
            assert_eq!(e.len(), full.pixels.len(), "{what}");
            let worst = e.iter().zip(&full.pixels).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(worst <= 1, "{what}: Abweichung {worst}");
        };
        for active in [true, false] {
            for scale in [1, 2] {
                let k = FrameKey { width: 700, height: 460, active, maximized: false, scale };
                same(&frame(&k), &frame_stretch(&k).unwrap(), &format!("Fenster {active} {scale}"));
            }
        }
        same(&panel_shadow(500, 300, 22.0, 1), &panel_shadow_stretch(500, 300, 22.0, 1).unwrap(), "Shell");
        assert!(frame_stretch(&FrameKey { width: 120, height: 90, active: true, maximized: false, scale: 1 }).is_none());
        assert!(panel_shadow_stretch(1200, 40, 20.0, 1).is_none());
    }

    #[test]
    fn stretch_parts_cover_target_once() {
        let small = std::rc::Rc::new(Frame { pixels: vec![0; 7 * 5 * 4], size: (7, 5), offset: (0, 0) });
        let st = Stretch { small, cut: (3, 2), size: (20, 11) };
        let mut hit = vec![0; 20 * 11];
        for (_, (x, y, w, h)) in st.parts() {
            for yy in y..y + h {
                for xx in x..x + w {
                    hit[(yy * 20 + xx) as usize] += 1;
                }
            }
        }
        assert!(hit.iter().all(|h| *h == 1));
        assert_eq!(st.expand().len(), 20 * 11 * 4);
    }

    /// Bauch-Streifen = unterer Rand des ganzen Körpers, darüber ist nichts
    #[test]
    fn belly_strip_equals_full_body() {
        let (w, h) = (300, 200);
        let full = body_impl(w, h, false, None, 1);
        let (strip, sh) = body_overlay(w, h, false, 1);
        let at = ((h - sh) * w * 4) as usize;
        assert!(full[..at].iter().all(|b| *b == 0));
        assert_eq!(full.len() - at, strip.len());
        let worst = full[at..].iter().zip(&strip).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(worst <= 1, "Abweichung {worst}");
    }
}
