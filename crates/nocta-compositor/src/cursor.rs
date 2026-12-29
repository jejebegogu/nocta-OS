//! Eingebaute Mauszeiger (KI-COMP-013): alle Formen als Vektorpfade (tiny-skia), gerastert in
//! Gerätepixeln für jede Skalierung und jede Vergrößerung beim Schütteln – dadurch immer scharf.
//!
//! Stil: heller Körper mit sanftem Verlauf, dunkle Kontur, weicher Schatten. Der Pfeil ist
//! symmetrisch (Pfeilspitze mit zwei gleichen Flügeln, leicht geneigt). Formen für Links (Hand),
//! Text, Größenänderung, Verschieben, Verbot, Warten und Fadenkreuz. Farben aus den Tokens.
//!
//! Gezeichnet wird auf einer Fläche von 32 × 32 logischen Pixeln; `hotspot` liefert den
//! Klickpunkt darin.

use nocta_design::{tokens, Color};
use smithay::input::pointer::CursorIcon;
use tiny_skia::{FillRule, GradientStop, LinearGradient, Paint, Path, PathBuilder, Pixmap, Point, SpreadMode, Stroke, Transform};

/// Kantenlänge der Zeichenfläche in logischen Pixeln
pub const CANVAS: f32 = 32.0;

/// Farbe der Nocta-Zeiger (Einstellungen → Aussehen → Mauszeiger → Zeigerfarbe, `color=` in
/// ~/.config/nocta/pointer). Gilt für den selbst gezeichneten Zeiger, den Wackel-Zeiger und das
/// XCursor-Theme „nocta-zeiger“ für Apps mit eigenen Zeigerbildern.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Style {
    /// Hell mit sanftem Verlauf und dunkler Kontur (Vorgabe)
    #[default]
    Nocta,
    White,
    Black,
    /// Schwarz mit breiter weißer Kontur, ohne Verlauf
    Contrast,
    /// Eigene Füllfarbe; die Kontur wird je nach Helligkeit schwarz oder weiß
    Custom(Color),
}

impl Style {
    pub fn parse(s: &str) -> Style {
        match s.trim() {
            "white" => Style::White,
            "black" => Style::Black,
            "contrast" => Style::Contrast,
            hex if hex.starts_with('#') && hex.len() == 7 => {
                let c = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
                match (c(1), c(3), c(5)) {
                    (Some(r), Some(g), Some(b)) => Style::Custom(Color { r, g, b, a: 255 }),
                    _ => Style::Nocta,
                }
            }
            _ => Style::Nocta,
        }
    }

    pub fn name(&self) -> String {
        match self {
            Style::Nocta => "nocta".into(),
            Style::White => "white".into(),
            Style::Black => "black".into(),
            Style::Contrast => "contrast".into(),
            Style::Custom(c) => format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b),
        }
    }
}

static STYLE: std::sync::Mutex<Style> = std::sync::Mutex::new(Style::Nocta);

/// Zeigerfarbe für alle folgenden `draw`-Aufrufe setzen
pub fn set_style(s: Style) {
    *STYLE.lock().unwrap_or_else(|e| e.into_inner()) = s;
}

pub fn style() -> Style {
    *STYLE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Kontur, Füllung oben/unten und Konturbreite der aktuellen Zeigerfarbe
fn palette(t: &nocta_design::Tokens) -> (Color, Color, Color, f32) {
    let rgb = |r, g, b| Color { r, g, b, a: 255 };
    match style() {
        Style::Nocta => {
            (t.color("background"), t.color("text-primary"), mix(t.color("text-primary"), t.color("text-secondary"), 0.35), 2.3)
        }
        Style::White => (rgb(18, 18, 20), rgb(255, 255, 255), rgb(236, 236, 238), 2.3),
        Style::Black => (rgb(250, 250, 250), rgb(34, 34, 38), rgb(6, 6, 8), 2.3),
        Style::Contrast => (rgb(255, 255, 255), rgb(0, 0, 0), rgb(0, 0, 0), 3.6),
        Style::Custom(c) => {
            let lum = 0.2126 * c.r as f32 + 0.7152 * c.g as f32 + 0.0722 * c.b as f32;
            let ink = if lum > 150.0 { rgb(18, 18, 20) } else { rgb(250, 250, 250) };
            (ink, c, mix(c, rgb(0, 0, 0), 0.18), 2.3)
        }
    }
}
/// Neigung der Pfeilachse gegen die Senkrechte (Grad)
const ARROW_TILT: f32 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    Arrow,
    Hand,
    /// Offene Hand (greifbar) und zugreifende Hand; Nocta zeichnet beide wie `Hand`, Zeigerpakete
    /// bringen eigene Bilder mit
    Grab,
    Grabbing,
    Text,
    ResizeH,
    ResizeV,
    ResizeNwse,
    ResizeNesw,
    Move,
    NotAllowed,
    Wait,
    Progress,
    Crosshair,
    /// Glasring unter dem schwebenden Stift; kein Theme hat dafür ein Bild
    Pen,
}

pub const ALL: [Shape; 14] = [
    Shape::Arrow,
    Shape::Hand,
    Shape::Grab,
    Shape::Grabbing,
    Shape::Text,
    Shape::ResizeH,
    Shape::ResizeV,
    Shape::ResizeNwse,
    Shape::ResizeNesw,
    Shape::Move,
    Shape::NotAllowed,
    Shape::Wait,
    Shape::Progress,
    Shape::Crosshair,
];

impl Shape {
    /// Form zu einem benannten Cursor (wp_cursor_shape_v1 / CSS-Namen)
    pub fn from_icon(icon: CursorIcon) -> Shape {
        use CursorIcon as I;
        match icon {
            I::Pointer => Shape::Hand,
            I::Grab => Shape::Grab,
            I::Grabbing => Shape::Grabbing,
            I::Text | I::VerticalText => Shape::Text,
            I::Wait => Shape::Wait,
            I::Progress => Shape::Progress,
            I::Crosshair | I::Cell => Shape::Crosshair,
            I::Move | I::AllScroll => Shape::Move,
            I::NotAllowed | I::NoDrop => Shape::NotAllowed,
            I::EResize | I::WResize | I::EwResize | I::ColResize => Shape::ResizeH,
            I::NResize | I::SResize | I::NsResize | I::RowResize => Shape::ResizeV,
            I::NwResize | I::SeResize | I::NwseResize => Shape::ResizeNwse,
            I::NeResize | I::SwResize | I::NeswResize => Shape::ResizeNesw,
            _ => Shape::Arrow,
        }
    }

    /// Klickpunkt in logischen Pixeln der Zeichenfläche
    pub fn hotspot(self) -> (f32, f32) {
        match self {
            Shape::Arrow | Shape::Progress => (7.0, 4.0),
            Shape::Hand | Shape::Grab | Shape::Grabbing => (13.5, 3.0),
            _ => (16.0, 16.0),
        }
    }

    /// Eine der Hände? Sie lassen sich einzeln gegen ein Zeigerpaket tauschen.
    pub fn is_hand(self) -> bool {
        matches!(self, Shape::Hand | Shape::Grab | Shape::Grabbing)
    }

    /// Dreht sich die Form (Warten, Fortschritt)?
    pub fn animated(self) -> bool {
        matches!(self, Shape::Wait | Shape::Progress)
    }

    /// Name der Form in Einstellungen und Konfiguration (Hauptname im XCursor-Theme)
    pub fn name(self) -> &'static str {
        self.xcursor_names().first().copied().unwrap_or("")
    }

    pub fn from_name(name: &str) -> Option<Shape> {
        ALL.into_iter().find(|s| s.name() == name)
    }

    /// Namen im XCursor-Theme (erster = Hauptname)
    pub fn xcursor_names(self) -> &'static [&'static str] {
        match self {
            Shape::Arrow => &["default", "left_ptr", "arrow", "top_left_arrow", "context-menu", "help", "copy", "alias"],
            Shape::Hand => &["pointer", "hand2", "hand1", "pointing_hand"],
            Shape::Grab => &["grab", "openhand"],
            Shape::Grabbing => &["grabbing", "closedhand"],
            Shape::Text => &["text", "xterm", "ibeam", "vertical-text"],
            Shape::ResizeH => &[
                "ew-resize",
                "col-resize",
                "e-resize",
                "w-resize",
                "sb_h_double_arrow",
                "h_double_arrow",
                "size_hor",
                "left_side",
                "right_side",
            ],
            Shape::ResizeV => &[
                "ns-resize",
                "row-resize",
                "n-resize",
                "s-resize",
                "sb_v_double_arrow",
                "v_double_arrow",
                "size_ver",
                "top_side",
                "bottom_side",
            ],
            Shape::ResizeNwse => {
                &["nwse-resize", "nw-resize", "se-resize", "top_left_corner", "bottom_right_corner", "size_fdiag", "bd_double_arrow"]
            }
            Shape::ResizeNesw => {
                &["nesw-resize", "ne-resize", "sw-resize", "top_right_corner", "bottom_left_corner", "size_bdiag", "fd_double_arrow"]
            }
            Shape::Move => &["move", "fleur", "all-scroll", "size_all", "dnd-move"],
            Shape::NotAllowed => &["not-allowed", "no-drop", "crossed_circle", "forbidden", "circle"],
            Shape::Wait => &["wait", "watch"],
            Shape::Progress => &["progress", "left_ptr_watch", "half-busy"],
            Shape::Crosshair => &["crosshair", "cross", "cell", "tcross"],
            Shape::Pen => &[],
        }
    }
}

/// Form für eine Fensterkante (Bitmaske aus grabs::edge)
pub fn edge_shape(edges: u32) -> Shape {
    use crate::grabs::edge::{BOTTOM, LEFT, RIGHT, TOP};
    let (v, h) = (edges & (TOP | BOTTOM), edges & (LEFT | RIGHT));
    match (v, h) {
        (0, _) => Shape::ResizeH,
        (_, 0) => Shape::ResizeV,
        _ if edges & TOP != 0 && edges & LEFT != 0 || edges & BOTTOM != 0 && edges & RIGHT != 0 => Shape::ResizeNwse,
        _ => Shape::ResizeNesw,
    }
}

pub struct Image {
    /// ARGB8888 (vormultipliziert), Gerätepixel
    pub pixels: Vec<u8>,
    pub size: (i32, i32),
}

fn rrect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.min(w / 2.0).min(h / 2.0);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

fn poly(pts: &[(f32, f32)], tf: Transform) -> Option<Path> {
    let mut pb = PathBuilder::new();
    let p = |(x, y): (f32, f32)| {
        let mut q = [Point::from_xy(x, y)];
        tf.map_points(&mut q);
        q[0]
    };
    let first = p(pts[0]);
    pb.move_to(first.x, first.y);
    for &pt in &pts[1..] {
        let q = p(pt);
        pb.line_to(q.x, q.y);
    }
    pb.close();
    pb.finish()
}

/// Doppelpfeil um (16,16), Länge ±`len`, in Richtung `deg`
fn double_arrow(deg: f32, len: f32) -> Option<Path> {
    let (h, s, b) = (6.2, len - 5.6, 2.1); // Kopfbreite, Schaftende, halbe Schaftdicke
    let pts = [(-len, 0.0), (-s, -h), (-s, -b), (s, -b), (s, -h), (len, 0.0), (s, h), (s, b), (-s, b), (-s, h)];
    poly(&pts, Transform::from_translate(16.0, 16.0).pre_rotate(deg))
}

/// Körperteile einer Form (werden gemeinsam umrandet und gefüllt) und ob sie ihre eigene
/// Füllfarbe hat (Verbot).
fn parts(shape: Shape) -> Vec<Path> {
    let mut v = Vec::new();
    match shape {
        Shape::Arrow | Shape::Progress => {
            // Symmetrische Pfeilspitze: Spitze, rechter Flügel, Kerbe, linker Flügel; um die
            // Spitze geneigt, damit die Spitze nach oben links zeigt
            let pts = [(0.0, 0.0), (6.8, 19.5), (0.0, 15.2), (-6.8, 19.5)];
            let (hx, hy) = Shape::Arrow.hotspot();
            let tf = Transform::from_translate(hx, hy).pre_rotate(-ARROW_TILT);
            let mut pb = PathBuilder::new();
            let p = |(x, y): (f32, f32)| {
                let mut q = [Point::from_xy(x, y)];
                tf.map_points(&mut q);
                q[0]
            };
            let (a, b, c, d) = (p(pts[0]), p(pts[1]), p(pts[2]), p(pts[3]));
            pb.move_to(a.x, a.y);
            pb.line_to(b.x, b.y);
            // Kerbe leicht gewölbt
            let m = p((0.0, 17.0));
            pb.quad_to(m.x, m.y, c.x, c.y);
            pb.quad_to(m.x, m.y, d.x, d.y);
            pb.close();
            v.extend(pb.finish());
        }
        Shape::Hand | Shape::Grab | Shape::Grabbing => {
            v.extend(rrect(11.0, 1.5, 5.2, 17.0, 2.6)); // Zeigefinger
            v.extend(rrect(15.6, 10.0, 4.8, 10.0, 2.4)); // Mittelfinger
            v.extend(rrect(19.8, 11.2, 4.6, 9.8, 2.3)); // Ringfinger
            v.extend(rrect(24.0, 12.8, 4.2, 8.6, 2.1)); // kleiner Finger
            v.extend(rrect(9.0, 15.0, 19.2, 14.5, 5.2)); // Handfläche
                                                         // Daumen, schräg nach links oben
            if let Some(r) = rrect(-2.5, -2.4, 5.0, 11.0, 2.5) {
                v.extend(r.transform(Transform::from_translate(9.6, 22.0).pre_rotate(-38.0).pre_translate(0.0, -6.0)));
            }
        }
        Shape::Text => {
            v.extend(rrect(14.7, 6.0, 2.6, 20.0, 1.0));
            v.extend(rrect(10.8, 4.2, 10.4, 2.8, 1.4));
            v.extend(rrect(10.8, 25.0, 10.4, 2.8, 1.4));
        }
        Shape::ResizeH => v.extend(double_arrow(0.0, 12.5)),
        Shape::ResizeV => v.extend(double_arrow(90.0, 12.5)),
        Shape::ResizeNwse => v.extend(double_arrow(45.0, 12.5)),
        Shape::ResizeNesw => v.extend(double_arrow(-45.0, 12.5)),
        Shape::Move => {
            v.extend(double_arrow(0.0, 12.0));
            v.extend(double_arrow(90.0, 12.0));
        }
        Shape::NotAllowed => {
            let mut pb = PathBuilder::new();
            pb.push_circle(16.0, 16.0, 10.0);
            pb.push_circle(16.0, 16.0, 6.6);
            v.extend(pb.finish());
            v.extend(rrect(-1.7, -8.0, 3.4, 16.0, 1.2).and_then(|p| p.transform(Transform::from_translate(16.0, 16.0).pre_rotate(-45.0))));
        }
        Shape::Wait => {
            let mut pb = PathBuilder::new();
            pb.push_circle(16.0, 16.0, 10.0);
            pb.push_circle(16.0, 16.0, 6.4);
            v.extend(pb.finish());
        }
        Shape::Crosshair => {
            for (x, y, w, h) in [(15.0, 3.0, 2.0, 9.0), (15.0, 20.0, 2.0, 9.0), (3.0, 15.0, 9.0, 2.0), (20.0, 15.0, 9.0, 2.0)] {
                v.extend(rrect(x, y, w, h, 1.0));
            }
            let mut pb = PathBuilder::new();
            pb.push_circle(16.0, 16.0, 1.6);
            v.extend(pb.finish());
        }
        Shape::Pen => {} // draw_pen
    }
    v
}

fn paint(c: Color, a: f32) -> Paint<'static> {
    let mut p = Paint::default();
    p.anti_alias = true;
    p.set_color(tiny_skia::Color::from_rgba8(c.r, c.g, c.b, (c.a as f32 * a).clamp(0.0, 255.0) as u8));
    p
}

fn mix(a: Color, b: Color, k: f32) -> Color {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * k).round() as u8;
    Color { r: l(a.r, b.r), g: l(a.g, b.g), b: l(a.b, b.b), a: 255 }
}

/// Ring mit Punkt in der Mitte: außen ein dunkler Saum für helles Papier, der Ring selbst in der
/// Akzentfarbe mit heller Innenkante für dunklen Grund.
fn draw_pen(pm: &mut Pixmap, tf: Transform, accent: Color) {
    let dark = Color { r: 4, g: 30, b: 34, a: 255 };
    let white = Color { r: 255, g: 255, b: 255, a: 255 };
    let mut circle = |r: f32, c: Color, a: f32, width: Option<f32>| {
        let Some(p) = PathBuilder::from_circle(16.0, 16.0, r) else { return };
        match width {
            Some(width) => pm.stroke_path(&p, &paint(c, a), &Stroke { width, ..Default::default() }, tf, None),
            None => pm.fill_path(&p, &paint(c, a), FillRule::Winding, tf, None),
        }
    };
    for (r, a, w) in [(8.0, 0.10, 5.0), (8.0, 0.16, 3.4)] {
        circle(r, dark, a, Some(w));
    }
    circle(7.0, accent, 0.16, None);
    circle(8.2, dark, 0.62, Some(1.2));
    circle(7.0, accent, 1.0, Some(1.8));
    circle(5.8, white, 0.75, Some(0.7));
    circle(2.0, dark, 0.62, None);
    circle(1.3, accent, 1.0, None);
}

/// Form `shape` mit Faktor `k` (Gerätepixel je logischem Pixel × Vergrößerung) rastern.
/// `phase` 0…1 dreht den Bogen der Warte-Formen.
pub fn draw(shape: Shape, k: f32, phase: f32) -> Image {
    let t = tokens();
    let k = k.max(0.5);
    let side = (CANVAS * k).ceil() as u32;
    let mut pm = Pixmap::new(side, side).unwrap();
    let tf = Transform::from_scale(k, k);
    if shape == Shape::Pen {
        draw_pen(&mut pm, tf, t.color("accent"));
        return Image { pixels: crate::chrome::to_argb8888(&pm), size: (side as i32, side as i32) };
    }
    let (ink, body_top, body_bottom, outline_w) = palette(t);
    let ps = parts(shape);
    let rule = if matches!(shape, Shape::NotAllowed | Shape::Wait) { FillRule::EvenOdd } else { FillRule::Winding };

    // 1. Weicher Schatten: mehrere Lagen, nach unten versetzt
    for (i, (dy, a, w)) in [(1.6, 0.16, 4.5), (1.2, 0.2, 2.6), (0.9, 0.22, 0.0)].into_iter().enumerate() {
        let stf = tf.pre_translate(0.4 + 0.1 * i as f32, dy);
        for p in &ps {
            if w > 0.0 {
                let s = Stroke { width: w, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
                pm.stroke_path(p, &paint(Color { r: 0, g: 0, b: 0, a: 255 }, a), &s, stf, None);
            }
            pm.fill_path(p, &paint(Color { r: 0, g: 0, b: 0, a: 255 }, a), rule, stf, None);
        }
    }
    // 2. Kontur (alle Teile), danach 3. Füllung darüber: es bleibt nur die äußere Kontur
    let outline =
        Stroke { width: outline_w, line_join: tiny_skia::LineJoin::Round, line_cap: tiny_skia::LineCap::Round, ..Default::default() };
    for p in &ps {
        pm.stroke_path(p, &paint(ink, 1.0), &outline, tf, None);
    }
    let mut fill = Paint::default();
    fill.anti_alias = true;
    let (top, bottom) = match shape {
        Shape::NotAllowed => (t.color("danger"), mix(t.color("danger"), ink, 0.12)),
        _ => (body_top, body_bottom),
    };
    let c = |c: Color| tiny_skia::Color::from_rgba8(c.r, c.g, c.b, 255);
    if let Some(sh) = LinearGradient::new(
        Point::from_xy(0.0, 2.0),
        Point::from_xy(0.0, 30.0),
        vec![GradientStop::new(0.0, c(top)), GradientStop::new(1.0, c(bottom))],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        fill.shader = sh;
    }
    for p in &ps {
        pm.fill_path(p, &fill, rule, tf, None);
    }
    // 4. Einzelheiten
    let thin = Stroke { width: 1.0, line_cap: tiny_skia::LineCap::Round, ..Default::default() };
    if shape.is_hand() {
        // Fingerfugen
        let mut pb = PathBuilder::new();
        for (x, y0, y1) in [(15.8, 15.5, 19.2), (20.0, 16.0, 20.2), (24.2, 16.8, 20.6)] {
            pb.move_to(x, y0);
            pb.line_to(x, y1);
        }
        if let Some(p) = pb.finish() {
            pm.stroke_path(&p, &paint(ink, 0.45), &thin, tf, None);
        }
    }
    if shape.animated() {
        // Drehender Akzentbogen (Warten: großer Ring; Fortschritt: kleiner Ring am Pfeil)
        let (cx, cy, r) = if shape == Shape::Wait { (16.0, 16.0, 8.2) } else { (23.5, 24.5, 4.6) };
        if shape == Shape::Progress {
            let mut pb = PathBuilder::new();
            pb.push_circle(cx, cy, r);
            if let Some(p) = pb.finish() {
                pm.stroke_path(&p, &paint(ink, 1.0), &Stroke { width: 4.6, ..Default::default() }, tf, None);
                pm.stroke_path(&p, &paint(body_bottom, 1.0), &Stroke { width: 2.4, ..Default::default() }, tf, None);
            }
        }
        let a0 = phase * std::f32::consts::TAU;
        let mut pb = PathBuilder::new();
        let steps = 16;
        for i in 0..=steps {
            let a = a0 + i as f32 / steps as f32 * 1.9;
            let (x, y) = (cx + a.cos() * r, cy + a.sin() * r);
            if i == 0 {
                pb.move_to(x, y)
            } else {
                pb.line_to(x, y)
            }
        }
        if let Some(p) = pb.finish() {
            let w = if shape == Shape::Wait { 3.0 } else { 2.4 };
            pm.stroke_path(
                &p,
                &paint(t.color("accent"), 1.0),
                &Stroke { width: w, line_cap: tiny_skia::LineCap::Round, ..Default::default() },
                tf,
                None,
            );
        }
    }
    Image { pixels: crate::chrome::to_argb8888(&pm), size: (side as i32, side as i32) }
}

/// Nenngrößen im XCursor-Theme (logische Größe 24 entspricht der Zeichenfläche 32)
pub const XCURSOR_SIZES: [u32; 6] = [24, 32, 48, 64, 96, 128];

/// Eine Form als XCursor-Datei (alle Nenngrößen; drehende Formen mit 12 Bildern).
pub fn xcursor_file(shape: Shape) -> Vec<u8> {
    let frames = if shape.animated() { 12 } else { 1 };
    let mut images: Vec<(u32, Image, (u32, u32))> = Vec::new();
    for &n in &XCURSOR_SIZES {
        let k = n as f32 / 24.0;
        for f in 0..frames {
            let img = draw(shape, k, f as f32 / frames as f32);
            let (hx, hy) = shape.hotspot();
            images.push((n, img, ((hx * k).round() as u32, (hy * k).round() as u32)));
        }
    }
    let delay = if frames > 1 { 70 } else { 0 };
    let images: Vec<XImage> = images
        .into_iter()
        .map(|(nominal, img, hot)| XImage { nominal, width: img.size.0 as u32, height: img.size.1 as u32, hot, delay, pixels: img.pixels })
        .collect();
    write_xcursor(&images)
}

/// XCursor-Datei aus fertigen Bildern; mehrere Bilder einer Nenngröße sind eine Animation
pub fn write_xcursor(images: &[XImage]) -> Vec<u8> {
    let ntoc = images.len() as u32;
    let mut out = Vec::new();
    let u = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_le_bytes());
    out.extend_from_slice(b"Xcur");
    u(&mut out, 16);
    u(&mut out, 0x1_0000);
    u(&mut out, ntoc);
    let mut pos = 16 + ntoc * 12;
    for i in images {
        u(&mut out, 0xfffd_0002);
        u(&mut out, i.nominal);
        u(&mut out, pos);
        pos += 36 + i.width * i.height * 4;
    }
    for i in images {
        for v in [36, 0xfffd_0002, i.nominal, 1, i.width, i.height, i.hot.0, i.hot.1, i.delay] {
            u(&mut out, v);
        }
        // ARGB vormultipliziert, Little Endian (= B, G, R, A im Speicher) – wie unser Puffer
        out.extend_from_slice(&i.pixels);
    }
    out
}

/// Vollständiges XCursor-Theme „Nocta“ nach `dir` schreiben (dir/index.theme, dir/cursors/…).
pub fn write_xcursor_theme(dir: &std::path::Path) -> std::io::Result<()> {
    let cursors = dir.join("cursors");
    std::fs::create_dir_all(&cursors)?;
    std::fs::write(dir.join("index.theme"), "[Icon Theme]\nName=Nocta Zeiger\nComment=Mauszeiger von Nocta (aus Vektorformen erzeugt)\n")?;
    for shape in ALL {
        write_shape(&cursors, shape, &xcursor_file(shape))?;
    }
    Ok(())
}

/// Eine Form unter allen ihren Namen ablegen (weitere Namen als Verweise, spart Platz)
pub fn write_shape(cursors: &std::path::Path, shape: Shape, data: &[u8]) -> std::io::Result<()> {
    let names = shape.xcursor_names();
    // Erst entfernen: In älteren Themes war „grab“ ein Verweis auf „pointer“, Schreiben ginge hindurch
    for name in names {
        let _ = std::fs::remove_file(cursors.join(name));
    }
    std::fs::write(cursors.join(names[0]), data)?;
    for name in &names[1..] {
        std::os::unix::fs::symlink(names[0], cursors.join(name))?;
    }
    Ok(())
}

/// Ein Bild aus einer Zeigerdatei: Nenngröße, Breite, Höhe, Klickpunkt, Anzeigedauer, ARGB-Pixel
#[derive(Clone)]
pub struct XImage {
    pub nominal: u32,
    pub width: u32,
    pub height: u32,
    pub hot: (u32, u32),
    /// Anzeigedauer in ms (0 = steht still)
    pub delay: u32,
    pub pixels: Vec<u8>,
}

/// Fertiger Zeiger: je Einzelbild alle Größen, nach Nenngröße sortiert. Ein Einzelbild steht still.
pub struct Frames(pub Vec<Vec<XImage>>);

impl Frames {
    /// Welches Einzelbild nach `ms` Millisekunden zu sehen ist
    pub fn at(&self, ms: u64) -> usize {
        let delay = |f: &Vec<XImage>| f.first().map_or(0, |i| i.delay).max(10) as u64;
        let mut t = ms % self.0.iter().map(delay).sum::<u64>().max(1);
        for (n, f) in self.0.iter().enumerate() {
            if t < delay(f) {
                return n;
            }
            t -= delay(f);
        }
        0
    }

    /// Einzelbild in genau `px` Gerätepixeln Nenngröße
    pub fn render(&self, frame: usize, px: f32) -> Option<Image2> {
        scaled(self.0.get(frame)?, px)
    }

    /// Als XCursor-Datei für Apps mit eigenen Zeigerbildern. Alle Größen entstehen aus dem größten
    /// Bild; ist es selbst klein, bleiben die Bilder, wie sie sind.
    pub fn to_xcursor(&self) -> Vec<u8> {
        let moving = self.0.len() > 1;
        let max = if moving { 64 } else { u32::MAX }; // Animationen wären sonst zig Megabyte groß
        let mut out: Vec<XImage> = Vec::new();
        for imgs in &self.0 {
            match imgs.last() {
                Some(big) if big.width >= 128 => {
                    out.extend(XCURSOR_SIZES.iter().filter(|n| **n < big.nominal && **n <= max).map(|n| shrink(big, *n as f32)));
                    if !moving {
                        out.push(big.clone());
                    }
                }
                _ => out.extend(imgs.iter().cloned()),
            }
        }
        out.sort_by_key(|i| i.nominal); // stabil: Einzelbilder bleiben in ihrer Reihenfolge
        write_xcursor(&out)
    }
}

/// XCursor-Datei lesen, mit allen Einzelbildern
pub fn read_xcursor(data: &[u8]) -> Option<Frames> {
    let rd = |o: usize| data.get(o..o.checked_add(4)?).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    if data.get(0..4)? != b"Xcur" {
        return None;
    }
    let ntoc = rd(12)? as usize;
    let mut sizes: std::collections::BTreeMap<u32, Vec<XImage>> = Default::default();
    for i in 0..ntoc.min(4096) {
        let e = 16 + i * 12;
        if rd(e)? != 0xfffd_0002 {
            continue;
        }
        let pos = rd(e + 8)? as usize;
        let nominal = rd(pos + 8)?;
        let (w, h) = (rd(pos + 16)?, rd(pos + 20)?);
        if w == 0 || h == 0 || w > 1024 || h > 1024 {
            continue;
        }
        let px = data.get(pos + 36..pos + 36 + (w * h * 4) as usize)?.to_vec();
        let hot = (rd(pos + 24)?, rd(pos + 28)?);
        sizes.entry(nominal).or_default().push(XImage { nominal, width: w, height: h, hot, delay: rd(pos + 32)?, pixels: px });
    }
    let n = sizes.values().map(Vec::len).max()?;
    let frames = (0..n).map(|f| sizes.values().filter_map(|v| v.get(f).cloned()).collect()).collect();
    Some(Frames(frames))
}

/// Verkleinern: jedes Zielpixel ist der Mittelwert der überdeckten Fläche, damit auch ein großes
/// Bild ohne Treppen klein wird.
pub fn shrink(i: &XImage, nominal: f32) -> XImage {
    let f = i.nominal as f32 / nominal; // Quellpixel je Zielpixel
    let (width, height) = ((i.width as f32 / f).ceil() as u32, (i.height as f32 / f).ceil() as u32);
    // Überdeckte Quellpixel mit ihrem Anteil
    let span = |t: u32, len: u32| {
        let (a, b) = (t as f32 * f, (t + 1) as f32 * f);
        (a as u32..(b.ceil() as u32).min(len)).map(move |s| (s, (b.min(s as f32 + 1.0) - a.max(s as f32)).max(0.0)))
    };
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0f32; 4];
            for (sy, wy) in span(y, i.height) {
                for (sx, wx) in span(x, i.width) {
                    let at = ((sy * i.width + sx) * 4) as usize;
                    for (s, p) in sum.iter_mut().zip(&i.pixels[at..at + 4]) {
                        *s += *p as f32 * wx * wy;
                    }
                }
            }
            pixels.extend(sum.map(|s| (s / (f * f)).round().min(255.0) as u8));
        }
    }
    let hot = ((i.hot.0 as f32 / f) as u32, (i.hot.1 as f32 / f) as u32);
    XImage { nominal: nominal.round() as u32, width, height, hot, delay: i.delay, pixels }
}

/// Ordner, in denen Zeiger-Themes liegen (wie bei XCursor üblich)
pub fn theme_dirs() -> Vec<std::path::PathBuf> {
    let mut v = Vec::new();
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    match std::env::var_os("XDG_DATA_HOME") {
        Some(d) => v.push(std::path::PathBuf::from(d).join("icons")),
        None => v.extend(home.as_ref().map(|h| h.join(".local/share/icons"))),
    }
    v.extend(home.map(|h| h.join(".icons")));
    v.push("/usr/share/icons".into());
    v
}

/// Installierte Zeiger-Themes (Ordner mit Unterordner `cursors`), ohne Doppelte
pub fn installed_themes() -> Vec<String> {
    let mut names: Vec<String> = theme_dirs()
        .into_iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flatten()
        .flatten()
        .filter(|e| e.path().join("cursors").is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    names.dedup();
    names
}

/// XCursor-Datei einer Form aus einem Theme. Fehlt ihm eine greifende Hand, gilt seine Link-Hand.
pub fn theme_file(theme: &str, shape: Shape) -> Option<Vec<u8>> {
    let find = |s: Shape| {
        theme_dirs()
            .into_iter()
            .find_map(|d| s.xcursor_names().iter().find_map(|n| std::fs::read(d.join(theme).join("cursors").join(n)).ok()))
    };
    find(shape).or_else(|| shape.is_hand().then(|| find(Shape::Hand)).flatten())
}

/// Passendes Bild auswählen und auf `px` Gerätepixel Nenngröße bringen
pub fn scaled(imgs: &[XImage], px: f32) -> Option<Image2> {
    // Kleinstes Bild, das mindestens so groß ist; sonst das größte
    let best =
        imgs.iter().filter(|i| i.nominal as f32 >= px).min_by_key(|i| i.nominal).or_else(|| imgs.iter().max_by_key(|i| i.nominal))?;
    if best.nominal as f32 > px {
        let i = shrink(best, px);
        return Some(Image2 { size: (i.width as i32, i.height as i32), hot: (i.hot.0 as i32, i.hot.1 as i32), pixels: i.pixels });
    }
    let f = px / best.nominal as f32;
    let (w, h) = (((best.width as f32 * f).round() as u32).max(1), ((best.height as f32 * f).round() as u32).max(1));
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = (((x as f32 + 0.5) / f - 0.5).max(0.0), ((y as f32 + 0.5) / f - 0.5).max(0.0));
            let (x0, y0) = ((sx as u32).min(best.width - 1), (sy as u32).min(best.height - 1));
            let (x1, y1) = ((x0 + 1).min(best.width - 1), (y0 + 1).min(best.height - 1));
            let (fx, fy) = (sx - x0 as f32, sy - y0 as f32);
            for c in 0..4 {
                let p = |x: u32, y: u32| best.pixels[((y * best.width + x) * 4) as usize + c] as f32;
                let top = p(x0, y0) + (p(x1, y0) - p(x0, y0)) * fx;
                let bot = p(x0, y1) + (p(x1, y1) - p(x0, y1)) * fx;
                out[((y * w + x) * 4) as usize + c] = (top + (bot - top) * fy).round() as u8;
            }
        }
    }
    Some(Image2 {
        pixels: out,
        size: (w as i32, h as i32),
        hot: ((best.hot.0 as f32 * f).round() as i32, (best.hot.1 as f32 * f).round() as i32),
    })
}

/// Bild aus einem fremden Theme mit Klickpunkt (Gerätepixel)
pub struct Image2 {
    pub pixels: Vec<u8>,
    pub size: (i32, i32),
    pub hot: (i32, i32),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(img: &Image, x: f32, y: f32, k: f32) -> u8 {
        let (px, py) = ((x * k) as i32, (y * k) as i32);
        img.pixels[((py * img.size.0 + px) * 4 + 3) as usize]
    }

    #[test]
    fn every_shape_covers_its_hotspot_and_scales_sharp() {
        for s in ALL {
            for k in [1.0, 1.5, 2.0, 3.2] {
                let img = draw(s, k, 0.0);
                assert_eq!(img.size.0, (CANVAS * k).ceil() as i32);
                let (hx, hy) = s.hotspot();
                // Warten: Klickpunkt in der Mitte des Rings, geprüft wird der Ring darüber
                let (hx, hy) = if s == Shape::Wait { (hx, hy - 8.2) } else { (hx, hy) };
                // Klickpunkt liegt auf oder direkt an der Form (Fadenkreuz: Mittelpunkt)
                let near = (-1..=1)
                    .flat_map(|dx| (-1..=1).map(move |dy| (dx as f32, dy as f32)))
                    .any(|(dx, dy)| alpha(&img, hx + dx, hy + dy, k) > 100);
                assert!(near, "{s:?} bei {k}: Klickpunkt nicht auf der Form");
                assert_eq!(img.pixels[3], 0, "{s:?}: Ecke oben links durchsichtig");
            }
        }
    }

    #[test]
    fn pen_ring_is_round_and_shows_what_lies_below() {
        for k in [1.0, 2.0] {
            let img = draw(Shape::Pen, k, 0.0);
            for (x, y) in [(9.0, 16.0), (23.0, 16.0), (16.0, 9.0), (16.0, 23.0), (16.0, 16.0)] {
                assert!(alpha(&img, x, y, k) > 150, "Ring oder Mitte fehlt bei {x},{y}");
            }
            assert!(alpha(&img, 19.0, 17.0, k) < 90, "zwischen Ring und Punkt muss man das Blatt sehen");
        }
    }

    #[test]
    fn arrow_is_mirror_symmetric_along_its_axis() {
        // Spiegelung an der geneigten Achse: Flügelpunkte haben gleichen Abstand zur Achse
        let k = 4.0;
        let img = draw(Shape::Arrow, k, 0.0);
        let (hx, hy) = Shape::Arrow.hotspot();
        let ang = (90.0f32 - ARROW_TILT).to_radians(); // Achsrichtung (y nach unten, gedreht)
        let (ax, ay) = (ang.cos(), ang.sin());
        let (nx, ny) = (-ay, ax);
        let mut diff = 0u32;
        let mut n = 0u32;
        for along in [6.0f32, 10.0, 13.0] {
            for off in [2.0f32, 4.0] {
                let p = |o: f32| (hx + ax * along + nx * o, hy + ay * along + ny * o);
                let (l, r) = (p(-off), p(off));
                diff += (alpha(&img, l.0, l.1, k) as i32 - alpha(&img, r.0, r.1, k) as i32).unsigned_abs();
                n += 1;
            }
        }
        assert!(diff / n < 40, "Pfeil ist nicht symmetrisch ({})", diff / n);
    }

    #[test]
    fn xcursor_file_has_valid_header_and_all_sizes() {
        let d = xcursor_file(Shape::Hand);
        assert_eq!(&d[0..4], b"Xcur");
        let rd = |o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap());
        assert_eq!(rd(12), XCURSOR_SIZES.len() as u32);
        // Letztes Bild: 128er, Größe 32·128/24 und Klickpunkt an der Fingerspitze
        let pos = rd(16 + 12 * (XCURSOR_SIZES.len() - 1) + 8) as usize;
        assert_eq!(rd(pos + 8), 128);
        let w = rd(pos + 16);
        assert_eq!(w, (CANVAS * 128.0 / 24.0).ceil() as u32);
        assert_eq!(d.len(), pos + 36 + (w * w * 4) as usize);
        let dir = std::env::temp_dir().join(format!("nocta-zeiger-{}", std::process::id()));
        write_xcursor_theme(&dir).unwrap();
        assert!(dir.join("cursors/left_ptr").exists() && dir.join("cursors/pointer").exists() && dir.join("cursors/xterm").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn styles_parse_and_change_colors() {
        assert_eq!(Style::parse("#ff8800"), Style::Custom(Color { r: 255, g: 136, b: 0, a: 255 }));
        assert_eq!(Style::parse("#ff8800").name(), "#ff8800");
        assert_eq!(Style::parse("quatsch"), Style::Nocta);
        for s in [Style::White, Style::Black, Style::Contrast] {
            assert_eq!(Style::parse(&s.name()), s);
        }
        // Mitte des Pfeilkörpers: Schwarz dunkel, Weiß hell, eigene Farbe rot
        let center = |s: Style| {
            set_style(s);
            let img = draw(Shape::Arrow, 2.0, 0.0);
            let (w, h) = img.size;
            // Schwerpunkt der deckenden Pixel liegt im Pfeilkörper
            let (mut sx, mut sy, mut n) = (0i64, 0i64, 0i64);
            for y in 0..h {
                for x in 0..w {
                    if img.pixels[((y * w + x) * 4 + 3) as usize] == 255 {
                        sx += x as i64;
                        sy += y as i64;
                        n += 1;
                    }
                }
            }
            let i = (((sy / n) as i32 * w + (sx / n) as i32) * 4) as usize;
            let p = &img.pixels[i..i + 4]; // ARGB8888 little endian: B G R A
            (p[2], p[1], p[0])
        };
        let (r, g, b) = center(Style::Black);
        assert!(r < 60 && g < 60 && b < 60, "schwarz: {r} {g} {b}");
        let (r, g, b) = center(Style::White);
        assert!(r > 220 && g > 220 && b > 220, "weiß: {r} {g} {b}");
        let (r, g, b) = center(Style::Custom(Color { r: 230, g: 30, b: 40, a: 255 }));
        assert!(r > 180 && g < 80 && b < 80, "rot: {r} {g} {b}");
        set_style(Style::Nocta);
    }

    #[test]
    fn icons_map_to_shapes() {
        assert_eq!(Shape::from_icon(CursorIcon::Pointer), Shape::Hand);
        assert_eq!(Shape::from_icon(CursorIcon::Text), Shape::Text);
        assert_eq!(Shape::from_icon(CursorIcon::NwseResize), Shape::ResizeNwse);
        assert_eq!(Shape::from_icon(CursorIcon::Default), Shape::Arrow);
    }

    /// Nur für Sichtprüfungen: `NOCTA_CURSOR_PNG=/pfad.png cargo test cursor_png`
    #[test]
    fn cursor_png() {
        let Some(path) = std::env::var_os("NOCTA_CURSOR_PNG") else { return };
        let k = 4.0;
        let n = ALL.len() as u32;
        let cell = (CANVAS * k) as u32;
        let mut sheet = Pixmap::new(cell * n, cell).unwrap();
        sheet.fill(tiny_skia::Color::from_rgba8(70, 110, 120, 255));
        for (i, s) in ALL.iter().enumerate() {
            let img = draw(*s, k, 0.15);
            let mut pm = Pixmap::new(img.size.0 as u32, img.size.1 as u32).unwrap();
            for (d, s) in pm.pixels_mut().iter_mut().zip(img.pixels.chunks_exact(4)) {
                *d = tiny_skia::PremultipliedColorU8::from_rgba(s[2], s[1], s[0], s[3]).unwrap();
            }
            sheet.draw_pixmap((i as u32 * cell) as i32, 0, pm.as_ref(), &tiny_skia::PixmapPaint::default(), Transform::identity(), None);
        }
        sheet.save_png(path).unwrap();
    }
}
