//! Bilder für das Dia-Karussell (carousel.rs): Diarahmen, Rücken mit Symbol und Name, leeres Dia,
//! Drehteller, Schatten und das Schild über dem gehobenen Dia. Alles in Gerätepixeln.

use crate::carousel_scene::Tex;
use crate::chrome::{
    darken, draw_text, gradient, lighten, monogram, paint, radial, rounded_rect, shadow_layer, vgradient, with_alpha, Frame,
};
use nocta_design::{tokens, Color};
use std::rc::Rc;
use tiny_skia::{FillRule, FilterQuality, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform};

fn canvas(w: i32, h: i32) -> Pixmap {
    Pixmap::new(w.max(1) as u32, h.max(1) as u32).expect("Fläche > 0")
}

fn tex(pm: &Pixmap) -> Rc<Tex> {
    Tex::from_pixels((pm.width() as i32, pm.height() as i32), crate::chrome::to_argb8888(pm))
}

/// Grundton der Rahmen: dunkler, matter Kunststoff
fn body() -> Color {
    lighten(tokens().color("surface-sunken"), 0.07)
}

/// Kennfarbe einer App: Mittel der kräftigen Farben ihres Symbols, sonst aus dem Namen
pub fn tint(icon: Option<&Pixmap>, app: &str) -> Color {
    let t = tokens();
    let mut sum = [0.0f32; 4];
    for p in icon.into_iter().flat_map(|i| i.pixels()).filter(|p| p.alpha() > 128) {
        let c = p.demultiply();
        let c = [c.red(), c.green(), c.blue()].map(|v| v as f32);
        let (hi, lo) = (c.iter().fold(0.0f32, |a, v| a.max(*v)), c.iter().fold(255.0f32, |a, v| a.min(*v)));
        // Bunte Punkte zählen viel, graue kaum
        let k = 0.02 + ((hi - lo) / 255.0).powi(2);
        (0..3).for_each(|i| sum[i] += c[i] * k);
        sum[3] += k;
    }
    if sum[3] > 0.0 {
        let c = |i: usize| (sum[i] / sum[3]).round() as u8;
        return Color { r: c(0), g: c(1), b: c(2), a: 255 };
    }
    let hues = ["glow-lagoon", "glow-coral", "glow-sun", "info"];
    let hash = app.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    t.color(hues[hash as usize % hues.len()])
}

/// Diarahmen mit Loch `hole` (x, y, b, h) für das Fensterbild
pub fn mount(size: (i32, i32), hole: (f32, f32, f32, f32), tint: Color) -> Frame {
    let (w, h) = (size.0 as f32, size.1 as f32);
    let mut pm = canvas(size.0, size.1);
    let id = Transform::identity();
    let c = body();
    let mut pb = PathBuilder::new();
    if let Some(r) = tiny_skia::Rect::from_xywh(0.0, 0.0, w, h) {
        pb.push_rect(r);
    }
    let r = tokens().radius("sm") as f32 * h / 420.0;
    if let Some(p) = rounded_rect(hole.0, hole.1, hole.2, hole.3, [r; 4]) {
        pb.push_path(&p);
    }
    if let Some(p) = pb.finish() {
        let top = lighten(c, 0.12);
        pm.fill_path(&p, &vgradient(0.0, h, top, c), FillRule::EvenOdd, id, None);
        pm.fill_path(&p, &paint(with_alpha(tint, 0.10)), FillRule::EvenOdd, id, None);
    }
    // Innenkante des Fensters: Schatten oben, Licht unten
    if let Some(p) = rounded_rect(hole.0 - 0.5, hole.1 - 0.5, hole.2 + 1.0, hole.3 + 1.0, [r; 4]) {
        let line = Stroke { width: 1.5, ..Stroke::default() };
        let t = tokens();
        pm.stroke_path(&p, &vgradient(hole.1, hole.1 + hole.3, t.color("edge-dark"), t.color("edge-light-soft")), &line, id, None);
    }
    Frame { pixels: crate::chrome::to_argb8888(&pm), size, offset: (0, 0) }
}

/// Leeres Dia: derselbe Rahmen, statt eines Bilds ein Stück dunkles Glas
pub fn blank(size: (i32, i32), hole: (f32, f32, f32, f32)) -> Rc<Tex> {
    let t = tokens();
    let mut pm = canvas(size.0, size.1);
    let f = mount(size, hole, t.color("border"));
    if let Some(r) = tiny_skia::Rect::from_xywh(hole.0, hole.1, hole.2, hole.3) {
        let glass = with_alpha(t.color("surface-sunken"), 0.86);
        pm.fill_rect(r, &paint(glass), Transform::identity(), None);
        let (a, b) = ((hole.0, hole.1), (hole.0 + hole.2, hole.1 + hole.3));
        let shine = with_alpha(t.color("sheen"), 0.5);
        let none = with_alpha(shine, 0.0);
        pm.fill_rect(r, &gradient(a, b, &[(0.0, none), (0.35, shine), (0.5, none), (1.0, none)]), Transform::identity(), None);
    }
    let mut px = crate::chrome::to_argb8888(&pm);
    over(&mut px, &f.pixels);
    Tex::from_pixels(size, px)
}

fn over(dst: &mut [u8], src: &[u8]) {
    for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
        let k = 255 - s[3] as u32;
        (0..4).for_each(|i| d[i] = (s[i] as u32 + (d[i] as u32 * k + 127) / 255).min(255) as u8);
    }
}

/// Schmalseite ohne Beschriftung
pub fn edge(tint: Option<Color>) -> Rc<Tex> {
    let mut pm = canvas(4, 4);
    pm.fill(tiny_skia::Color::BLACK);
    let c = tint.map_or(darken(body(), 0.1), |t| darken(t, 0.52));
    let r = tiny_skia::Rect::from_xywh(0.0, 0.0, 4.0, 4.0).unwrap();
    pm.fill_rect(r, &paint(c), Transform::identity(), None);
    tex(&pm)
}

/// Rücken eines Dias wie bei einer CD-Hülle: oben das Symbol, darunter der Name von oben nach
/// unten. `size`: Breite und Höhe in Pixeln
pub fn spine(size: (i32, i32), name: &str, app: &str, icon: Option<&Pixmap>, tint: Color) -> Rc<Tex> {
    let t = tokens();
    let (w, h) = (size.0 as f32, size.1 as f32);
    // Liegend zeichnen (Text waagerecht), dann im Uhrzeigersinn drehen
    let mut lie = canvas(size.1, size.0);
    let id = Transform::identity();
    let base = darken(tint, 0.46);
    if let Some(r) = tiny_skia::Rect::from_xywh(0.0, 0.0, h, w) {
        lie.fill_rect(r, &gradient((0.0, 0.0), (0.0, w), &[(0.0, darken(base, 0.35)), (0.45, base), (1.0, darken(base, 0.2))]), id, None);
        // Farbband am oberen Ende
        if let Some(b) = tiny_skia::Rect::from_xywh(0.0, 0.0, h * 0.018, w) {
            lie.fill_rect(b, &paint(tint), id, None);
        }
    }
    let is = w * 0.68;
    let top = h * 0.018 + w * 0.22;
    draw_text(&mut lie, name, w * 0.42, top + is + w * 0.3, h - w * 0.3, w / 2.0, t.color("text-primary"), false);
    let mut pm = canvas(size.0, size.1);
    pm.draw_pixmap(0, 0, lie.as_ref(), &PixmapPaint::default(), Transform::from_row(0.0, 1.0, -1.0, 0.0, w, 0.0), None);
    draw_icon(&mut pm, icon, name, app, (w - is) / 2.0, top, is);
    tex(&pm)
}

/// Rücken eines leeren Dias
pub fn blank_spine(size: (i32, i32)) -> Rc<Tex> {
    let (w, h) = (size.0 as f32, size.1 as f32);
    let mut pm = canvas(size.0, size.1);
    let c = body();
    if let Some(r) = tiny_skia::Rect::from_xywh(0.0, 0.0, w, h) {
        let p = gradient((0.0, 0.0), (w, 0.0), &[(0.0, darken(c, 0.3)), (0.5, lighten(c, 0.08)), (1.0, darken(c, 0.35))]);
        pm.fill_rect(r, &p, Transform::identity(), None);
    }
    tex(&pm)
}

fn draw_icon(pm: &mut Pixmap, icon: Option<&Pixmap>, title: &str, app: &str, x: f32, y: f32, size: f32) {
    if let Some(i) = icon {
        let s = size / i.width().max(1) as f32;
        let p = PixmapPaint { quality: FilterQuality::Bicubic, ..Default::default() };
        pm.draw_pixmap(0, 0, i.as_ref(), &p, Transform::from_row(s, 0.0, 0.0, s, x, y), None);
    } else {
        // Die Kachel rechnet mit 20 Punkten Kantenlänge (Schrift 14)
        let k = size / 20.0;
        monogram(pm, title, app, x / k, y / k, 20.0, 1.0, 0.0, 0.0, k, Transform::from_scale(k, k));
    }
}

/// Drehteller von oben, `n` Kerben für die Dias. Kante `size` Pixel
pub fn disc(size: i32, n: usize) -> Rc<Tex> {
    let t = tokens();
    let mut pm = canvas(size, size);
    let id = Transform::identity();
    let c = size as f32 / 2.0;
    let circle = |r: f32| PathBuilder::from_circle(c, c, r);
    let base = body();
    if let Some(p) = circle(c - 1.0) {
        pm.fill_path(&p, &paint(darken(base, 0.45)), FillRule::Winding, id, None);
        pm.fill_path(&p, &radial(c, c, c, with_alpha(t.color("glow-lagoon"), 0.22)), FillRule::Winding, id, None);
    }
    for i in 0..n {
        // Kerbe je Fach; das Fach 0 liegt unten (zum Betrachter)
        let a = i as f32 / n as f32 * std::f32::consts::TAU;
        let (s, k) = a.sin_cos();
        let mut pb = PathBuilder::new();
        pb.move_to(c + s * c * 0.34, c + k * c * 0.34);
        pb.line_to(c + s * c * 0.965, c + k * c * 0.965);
        if let Some(p) = pb.finish() {
            let line = Stroke { width: size as f32 / 110.0, line_cap: tiny_skia::LineCap::Round, ..Stroke::default() };
            pm.stroke_path(&p, &paint(t.color("edge-dark")), &line, id, None);
        }
    }
    for (r, width, color) in
        [(c - 4.0, 3.0, with_alpha(t.color("accent"), 0.55)), (c * 0.95, 1.5, t.color("border")), (c * 0.30, 2.0, t.color("border"))]
    {
        if let Some(p) = circle(r) {
            pm.stroke_path(&p, &paint(color), &Stroke { width, ..Stroke::default() }, id, None);
        }
    }
    tex(&pm)
}

/// Weicher Schatten hinter dem gehobenen Dia. Liefert das Bild und den Rand je Seite als Anteil
/// der Breite und Höhe des Dias
pub fn shadow(aspect: f64) -> (Rc<Tex>, (f64, f64)) {
    let (h, pad) = (120, 44);
    let w = (h as f64 * aspect).round() as i32;
    let mut pm = canvas(w + 2 * pad, h + 2 * pad);
    let (s, c) = &tokens().shadows["popover"];
    let s = nocta_design::Shadow { y: 7.0, blur: 34.0, ..s.clone() };
    shadow_layer(&mut pm, pad, w, h, 6.0, &s, with_alpha(*c, 1.5), 1.0);
    (tex(&pm), (pad as f64 / w as f64, pad as f64 / h as f64))
}

/// Schild über dem gehobenen Dia: Symbol und Titel in einer Pille. `k`: Pixel je Punkt
pub fn label(text: &str, icon: Option<(&str, Option<&Pixmap>)>, max_w: i32, k: i32) -> Frame {
    let t = tokens();
    let kf = k as f32;
    let px = t.typography.size_body_lg as f32;
    let wide = crate::chrome::ui_font().map_or(0.0, |f| f.line(text, px * kf, None).width / kf);
    let (is, pad, h) = (if icon.is_some() { 24.0 } else { 0.0 }, 14.0, 40.0);
    let gap = if icon.is_some() { 10.0 } else { 0.0 };
    let w = (wide + is + gap + 2.0 * pad + 1.0).min(max_w as f32).ceil();
    let mut pm = canvas(w as i32 * k, h as i32 * k);
    let tf = Transform::from_scale(kf, kf);
    if let Some(p) = rounded_rect(0.5, 0.5, w - 1.0, h - 1.0, [h / 2.0; 4]) {
        pm.fill_path(&p, &paint(with_alpha(t.color("background"), 0.72)), FillRule::Winding, tf, None);
        pm.stroke_path(&p, &paint(t.color("border")), &Stroke::default(), tf, None);
    }
    if let Some((app, icon)) = icon {
        draw_icon(&mut pm, icon, text, app, pad * kf, (h - is) / 2.0 * kf, is * kf);
    }
    let x0 = (pad + is + gap) * kf;
    draw_text(&mut pm, text, px * kf, x0, (w - pad + 1.0) * kf, h / 2.0 * kf, t.color("text-primary"), false);
    Frame { pixels: crate::chrome::to_argb8888(&pm), size: (w as i32 * k, h as i32 * k), offset: (0, 0) }
}
