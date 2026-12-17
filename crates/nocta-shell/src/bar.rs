//! Systemleiste: schwebende Glasleiste oben. Links das aktive Fenster, Mitte die Uhrzeit,
//! rechts das Datum. Nur Inhalte, die echt funktionieren (keine Attrappen-Symbole für
//! Netzwerk/Akku, solange es dafür kein Backend gibt).

use crate::text::{self, Weight};
use nocta_design::tokens;
use tiny_skia::Pixmap;

/// Abstand der schwebenden Leiste zum Bildschirmrand (oben, links, rechts).
pub fn margin() -> i32 {
    tokens().spacing("sm") as i32
}

/// Höhe der Glasleiste selbst.
pub fn height() -> i32 {
    tokens().panel.height as i32
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Model {
    /// Titel des fokussierten Fensters (leer: keines).
    pub title: String,
    pub time: String,
    pub date: String,
}

const WEEKDAYS: [&str; 7] = ["Mo.", "Di.", "Mi.", "Do.", "Fr.", "Sa.", "So."];
const MONTHS: [&str; 12] = ["Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sept.", "Okt.", "Nov.", "Dez."];

/// Uhrzeit und Datum auf Deutsch, z. B. („15:04“, „Do. 17. Dez.“).
pub fn clock<T: chrono::Datelike + chrono::Timelike>(now: &T) -> (String, String) {
    (
        format!("{:02}:{:02}", now.hour(), now.minute()),
        format!("{} {}. {}", WEEKDAYS[now.weekday().num_days_from_monday() as usize], now.day(), MONTHS[now.month0() as usize]),
    )
}

/// Inhalt der Leiste (ARGB8888, vormultipliziert) in der Größe w×h; der Grund bleibt
/// transparent, damit das Compositor-Glas sichtbar ist.
pub fn render(w: i32, h: i32, m: &Model) -> Vec<u8> {
    let t = tokens();
    let mut pm = Pixmap::new(w.max(1) as u32, h.max(1) as u32).unwrap();
    let cy = h as f32 / 2.0;
    let size = t.typography.size_body as f32;
    let pad = t.spacing("lg") as f32;

    // Mitte: Uhrzeit
    let tw = text::measure(&m.time, size, Weight::SemiBold);
    let tx = (w as f32 - tw) / 2.0;
    text::draw(&mut pm, &m.time, size, Weight::SemiBold, tx, cy, t.color("text-primary"));

    // Rechts: Datum
    let dw = text::measure(&m.date, size, Weight::Medium);
    let dx = w as f32 - pad - dw;
    text::draw(&mut pm, &m.date, size, Weight::Medium, dx, cy, t.color("text-secondary"));

    // Links: Lagunen-Punkt + aktives Fenster (oder „Nocta“ als Wortmarke)
    let dot_x = pad + 3.0;
    paint_dot(&mut pm, dot_x, cy, 3.0);
    let (label, color) =
        if m.title.is_empty() { ("Nocta".to_string(), t.color("text-secondary")) } else { (m.title.clone(), t.color("text-primary")) };
    let lx = dot_x + 3.0 + t.spacing("sm") as f32 + 2.0;
    let max = (tx - t.spacing("xl") as f32 - lx).max(0.0);
    let label = text::ellipsize(&label, size, Weight::SemiBold, max);
    text::draw(&mut pm, &label, size, Weight::SemiBold, lx, cy, color);

    let mut out = pm.data().to_vec();
    for p in out.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    out
}

fn paint_dot(pm: &mut Pixmap, x: f32, y: f32, r: f32) {
    let t = tokens();
    let a = t.color("accent");
    let sk = |c: nocta_design::Color, alpha: f32| tiny_skia::Color::from_rgba8(c.r, c.g, c.b, (c.a as f32 * alpha) as u8);
    let mut glow = tiny_skia::Paint::default();
    glow.anti_alias = true;
    glow.shader = tiny_skia::RadialGradient::new(
        (x, y).into(),
        (x, y).into(),
        r + 4.0,
        vec![tiny_skia::GradientStop::new(0.0, sk(a, 0.55)), tiny_skia::GradientStop::new(1.0, sk(a, 0.0))],
        tiny_skia::SpreadMode::Pad,
        tiny_skia::Transform::identity(),
    )
    .unwrap_or(tiny_skia::Shader::SolidColor(sk(a, 0.0)));
    let mut pb = tiny_skia::PathBuilder::new();
    pb.push_circle(x, y, r + 4.0);
    if let Some(p) = pb.finish() {
        pm.fill_path(&p, &glow, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), None);
    }
    let mut dot = tiny_skia::Paint::default();
    dot.anti_alias = true;
    dot.set_color(sk(a, 1.0));
    let mut pb = tiny_skia::PathBuilder::new();
    pb.push_circle(x, y, r);
    if let Some(p) = pb.finish() {
        pm.fill_path(&p, &dot, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{NaiveDate, NaiveTime};

    #[test]
    fn german_clock() {
        let dt = NaiveDate::from_ymd_opt(2026, 12, 17).unwrap().and_time(NaiveTime::from_hms_opt(9, 5, 0).unwrap());
        assert_eq!(clock(&dt), ("09:05".to_string(), "Do. 17. Dez.".to_string()));
        let dt = NaiveDate::from_ymd_opt(2027, 3, 1).unwrap().and_time(NaiveTime::from_hms_opt(23, 59, 0).unwrap());
        assert_eq!(clock(&dt).1, "Mo. 1. März");
    }

    #[test]
    fn background_stays_transparent_and_text_is_drawn() {
        let (w, h) = (800, 30);
        let m = Model { title: "nocta@nocta: ~".into(), time: "15:04".into(), date: "Do. 17. Dez.".into() };
        let img = render(w, h, &m);
        assert_eq!(img[3], 0, "Ecke transparent – das Glas kommt vom Compositor");
        if text::font(Weight::Medium).is_none() {
            eprintln!("ÜBERSPRUNGEN: keine Schrift installiert");
            return;
        }
        let ink = |x0: i32, x1: i32| {
            (x0..x1).flat_map(|x| (0..h).map(move |y| (x, y))).filter(|(x, y)| img[((y * w + x) * 4 + 3) as usize] > 0).count()
        };
        assert!(ink(370, 430) > 30, "Uhrzeit in der Mitte");
        assert!(ink(700, 800) > 30, "Datum rechts");
        assert!(ink(20, 200) > 30, "Fenstertitel links");
    }

    #[test]
    fn long_title_never_reaches_the_clock() {
        if text::font(Weight::Medium).is_none() {
            return;
        }
        let (w, h) = (500, 30);
        let base = Model { title: String::new(), time: "15:04".into(), date: "Do. 17. Dez.".into() };
        let long = Model { title: "Ein unglaublich langer Fenstertitel ".repeat(10), ..base.clone() };
        let (a, b) = (render(w, h, &base), render(w, h, &long));
        let tx = ((w as f32 - text::measure("15:04", 13.0, Weight::SemiBold)) / 2.0) as i32;
        for y in 0..h {
            for x in (tx - 8)..(w - 10) {
                let i = ((y * w + x) * 4) as usize;
                assert_eq!(a[i..i + 4], b[i..i + 4], "Titel ragt in die Uhr bei ({x},{y})");
            }
        }
    }
}
