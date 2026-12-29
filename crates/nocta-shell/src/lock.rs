//! Sperrbildschirm: Darstellung (der Ablauf steckt in `bin/nocta-lock.rs`).
//! Der Compositor zeigt im gesperrten Zustand nur noch diese Fläche – deshalb zeichnet sie
//! Hintergrund und Glas selbst (weichgezeichneter Nocta-Hintergrund, Glaskarte).

use crate::icons;
use crate::text::{self, Weight};
use nocta_design::{picture, tokens, wallpaper, Color};
use nocta_i18n::tr;
use tiny_skia::{Pixmap, Transform};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Idle,
    Checking,
    Failed(String),
}

fn paint(c: Color, a: f32) -> tiny_skia::Paint<'static> {
    let mut p = tiny_skia::Paint::default();
    p.anti_alias = true;
    p.set_color(tiny_skia::Color::from_rgba8(c.r, c.g, c.b, (c.a as f32 * a).round() as u8));
    p
}

/// Hintergrund: Hintergrundbild stark verkleinert, weich hochskaliert (wirkt wie starker Blur),
/// abgedunkelt (helle Bilder stärker, damit die weiße Schrift lesbar bleibt). Einmal pro Größe
/// berechnen und wiederverwenden.
pub fn background(w: i32, h: i32, choice: &wallpaper::Choice) -> Pixmap {
    let (sw, sh) = ((w / 8).max(2), (h / 8).max(2));
    let small = wallpaper::render(choice, sw, sh, true).unwrap_or_else(|_| wallpaper::generate(sw, sh));
    let mean = small.pixels.chunks_exact(4).map(|p| (p[0] as u64 + 2 * p[1] as u64 + p[2] as u64) / 4).sum::<u64>() as f32
        / (sw * sh) as f32
        / 255.0;
    // Noch einmal verkleinern: harte Kanten in Fotos (Dächer, Berge) wären sonst als Stufen zu sehen
    let small = picture::Picture { width: sw, height: sh, pixels: small.pixels.to_vec() };
    let (tw, th) = ((sw / 5).max(2), (sh / 5).max(2));
    let tiny = picture::resample(&small, (0.0, 0.0, sw as f32, sh as f32), tw, th);
    let (sw, sh) = (tw, th);
    let mut sp = Pixmap::new(sw as u32, sh as u32).unwrap();
    for (d, s) in sp.pixels_mut().iter_mut().zip(tiny.chunks_exact(4)) {
        *d = tiny_skia::PremultipliedColorU8::from_rgba(s[2], s[1], s[0], 255).unwrap();
    }
    let mut pm = Pixmap::new(w as u32, h as u32).unwrap();
    let pp = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() };
    pm.draw_pixmap(0, 0, sp.as_ref(), &pp, Transform::from_scale(w as f32 / sw as f32, h as f32 / sh as f32), None);
    let dark = Color { r: 0, g: 0, b: 0, a: 255 };
    if let Some(r) = tiny_skia::Rect::from_xywh(0.0, 0.0, w as f32, h as f32) {
        pm.fill_rect(r, &paint(dark, 0.28 + 0.55 * (mean - 0.3).max(0.0)), Transform::identity(), None);
    }
    pm
}

pub const CARD_W: f32 = 340.0;
pub const CARD_H: f32 = 236.0;

/// Was neben dem Passwortfeld gilt: Sperrbildschirm (fester Benutzer) oder Anmeldung
/// (Benutzer mit ←/→ wechselbar, wenn es mehrere gibt).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Unlock,
    Login { can_switch: bool },
}

/// Sperr-/Anmeldebildschirm zeichnen: Uhr, Datum, Glaskarte mit Avatar, Name, Passwortfeld, Status.
#[allow(clippy::too_many_arguments)]
/// Energieknöpfe unten rechts auf Anmelde- und Sperrbildschirm
pub const POWER: [(&str, crate::control::PowerAction); 3] = [
    (crate::control::PowerAction::Suspend.label(), crate::control::PowerAction::Suspend),
    (crate::control::PowerAction::Reboot.label(), crate::control::PowerAction::Reboot),
    (crate::control::PowerAction::PowerOff.label(), crate::control::PowerAction::PowerOff),
];
const POWER_BW: f32 = 116.0;
const POWER_BH: f32 = 38.0;

/// Lage der Energieknöpfe (x, y, b, h) bei Bildschirmgröße w×h
pub fn power_rects(w: f32, h: f32) -> Vec<(f32, f32, f32, f32)> {
    let n = POWER.len() as f32;
    let x0 = w - 28.0 - n * POWER_BW - (n - 1.0) * 10.0;
    (0..POWER.len()).map(|i| (x0 + i as f32 * (POWER_BW + 10.0), h - 28.0 - POWER_BH, POWER_BW, POWER_BH)).collect()
}

/// Energieknopf an (x, y)
pub fn power_hit(w: f32, h: f32, x: f32, y: f32) -> Option<usize> {
    power_rects(w, h).iter().position(|&(rx, ry, rw, rh)| x >= rx && x < rx + rw && y >= ry && y < ry + rh)
}

#[allow(clippy::too_many_arguments)]
pub fn render(
    bg: &Pixmap,
    user: &str,
    time: &str,
    date: &str,
    typed: usize,
    status: &Status,
    caret: bool,
    mode: Mode,
    power_hover: Option<usize>,
) -> Vec<u8> {
    let t = tokens();
    let mut pm = bg.clone();
    let (w, h) = (pm.width() as f32, pm.height() as f32);
    // Uhr und Datum im oberen Drittel
    let big = 112.0;
    let tw = text::measure(time, big, Weight::Light);
    text::draw(&mut pm, time, big, Weight::Light, (w - tw) / 2.0, h * 0.27, t.color("text-primary"));
    let ds = t.typography.size_title as f32 + 2.0;
    let dw = text::measure(date, ds, Weight::Medium);
    text::draw(&mut pm, date, ds, Weight::Medium, (w - dw) / 2.0, h * 0.27 + 78.0, t.color("text-secondary"));

    // Glaskarte
    let (cx, cy) = ((w - CARD_W) / 2.0, h * 0.52);
    if let Some(card) = icons::rounded(cx, cy, CARD_W, CARD_H, t.radius("xl") as f32) {
        // Schatten (zwei weiche Ebenen über versetzte, transparente Flächen)
        for (dy, a) in [(18.0, 0.10), (8.0, 0.12), (2.0, 0.16)] {
            if let Some(s) = icons::rounded(cx - dy / 3.0, cy + dy, CARD_W + dy / 1.5, CARD_H, t.radius("xl") as f32 + dy / 3.0) {
                pm.fill_path(&s, &paint(Color { r: 0, g: 0, b: 0, a: 255 }, a), tiny_skia::FillRule::Winding, Transform::identity(), None);
            }
        }
        pm.fill_path(&card, &paint(t.color("surface"), 1.0), tiny_skia::FillRule::Winding, Transform::identity(), None);
        // Körnung wie beim Fensterglas (Token window.grain), nur innerhalb der Karte
        let mut mask = tiny_skia::Mask::new(pm.width(), pm.height()).unwrap();
        mask.fill_path(&card, tiny_skia::FillRule::Winding, true, Transform::identity());
        let g = t.window.grain;
        let (mw, md) = (mask.width() as usize, mask.data().to_vec());
        for (i, p) in pm.pixels_mut().iter_mut().enumerate() {
            let m = md[i];
            if m == 0 {
                continue;
            }
            let (x, y) = ((i % mw) as u32, (i / mw) as u32);
            let mut hsh = x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263);
            hsh = (hsh ^ (hsh >> 13)).wrapping_mul(1_274_126_177);
            let n = ((hsh >> 24) as f32 / 255.0 - 0.5) * 2.0 * g * m as f32 / 255.0;
            let c = |v: u8| (v as f32 + n).clamp(0.0, 255.0) as u8;
            *p = tiny_skia::PremultipliedColorU8::from_rgba(c(p.red()), c(p.green()), c(p.blue()), 255).unwrap();
        }
        let mut sheen = tiny_skia::Paint::default();
        sheen.anti_alias = true;
        let sh = t.color("sheen");
        sheen.shader = tiny_skia::LinearGradient::new(
            (cx, cy).into(),
            (cx, cy + CARD_H).into(),
            vec![
                tiny_skia::GradientStop::new(0.0, tiny_skia::Color::from_rgba8(sh.r, sh.g, sh.b, sh.a)),
                tiny_skia::GradientStop::new(0.5, tiny_skia::Color::from_rgba8(sh.r, sh.g, sh.b, 0)),
            ],
            tiny_skia::SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap();
        pm.fill_path(&card, &sheen, tiny_skia::FillRule::Winding, Transform::identity(), None);
        let mut rim = tiny_skia::Paint::default();
        rim.anti_alias = true;
        let e = t.color("edge-light");
        rim.shader = tiny_skia::LinearGradient::new(
            (cx, cy).into(),
            (cx + CARD_W, cy + CARD_H).into(),
            vec![
                tiny_skia::GradientStop::new(0.0, tiny_skia::Color::from_rgba8(e.r, e.g, e.b, e.a)),
                tiny_skia::GradientStop::new(0.4, tiny_skia::Color::from_rgba8(e.r, e.g, e.b, 20)),
                tiny_skia::GradientStop::new(1.0, tiny_skia::Color::from_rgba8(e.r, e.g, e.b, e.a / 2)),
            ],
            tiny_skia::SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap();
        pm.stroke_path(&card, &rim, &tiny_skia::Stroke { width: 1.0, ..Default::default() }, Transform::identity(), None);
    }
    // Avatar: Kreis mit Initial
    let (ax, ay, ar) = (w / 2.0, cy + 48.0, 30.0);
    let mut pb = tiny_skia::PathBuilder::new();
    pb.push_circle(ax, ay, ar);
    if let Some(c) = pb.finish() {
        let mut g = tiny_skia::Paint::default();
        g.anti_alias = true;
        let (a1, a2) = (t.color("accent"), t.color("glow-lagoon"));
        g.shader = tiny_skia::LinearGradient::new(
            (ax, ay - ar).into(),
            (ax, ay + ar).into(),
            vec![
                tiny_skia::GradientStop::new(0.0, tiny_skia::Color::from_rgba8(a1.r, a1.g, a1.b, 255)),
                tiny_skia::GradientStop::new(1.0, tiny_skia::Color::from_rgba8(a2.r, a2.g, a2.b, 255)),
            ],
            tiny_skia::SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap();
        pm.fill_path(&c, &g, tiny_skia::FillRule::Winding, Transform::identity(), None);
        pm.stroke_path(
            &c,
            &paint(t.color("edge-light"), 1.0),
            &tiny_skia::Stroke { width: 1.5, ..Default::default() },
            Transform::identity(),
            None,
        );
    }
    let initial: String = user.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
    let iw = text::measure(&initial, 26.0, Weight::SemiBold);
    text::draw(&mut pm, &initial, 26.0, Weight::SemiBold, ax - iw / 2.0, ay, t.color("text-on-accent"));
    let ns = t.typography.size_body_lg as f32 + 1.0;
    let nw = text::measure(user, ns, Weight::SemiBold);
    text::draw(&mut pm, user, ns, Weight::SemiBold, (w - nw) / 2.0, cy + 98.0, t.color("text-primary"));
    if mode == (Mode::Login { can_switch: true }) {
        // Chevrons links/rechts vom Namen: Benutzer wechseln mit ←/→
        let stroke = tiny_skia::Stroke {
            width: 1.75,
            line_cap: tiny_skia::LineCap::Round,
            line_join: tiny_skia::LineJoin::Round,
            ..Default::default()
        };
        for (dir, x) in [(-1.0f32, (w - nw) / 2.0 - 22.0), (1.0, (w + nw) / 2.0 + 22.0)] {
            let mut pb = tiny_skia::PathBuilder::new();
            let y = cy + 98.0;
            pb.move_to(x - dir * 3.0, y - 6.0);
            pb.line_to(x + dir * 3.0, y);
            pb.line_to(x - dir * 3.0, y + 6.0);
            if let Some(p) = pb.finish() {
                pm.stroke_path(&p, &paint(t.color("text-secondary"), 1.0), &stroke, Transform::identity(), None);
            }
        }
    }

    // Passwortfeld (eingelassen), Punkte statt Zeichen
    let (fx, fy, fw, fh) = (cx + 28.0, cy + 122.0, CARD_W - 56.0, 44.0);
    let failed = matches!(status, Status::Failed(_));
    if let Some(f) = icons::rounded(fx, fy, fw, fh, fh / 2.0) {
        pm.fill_path(&f, &paint(t.color("surface-sunken"), 0.6), tiny_skia::FillRule::Winding, Transform::identity(), None);
        let edge = if failed { t.color("danger") } else { t.color("focus-ring") };
        pm.stroke_path(
            &f,
            &paint(edge, if failed { 0.9 } else { 0.6 }),
            &tiny_skia::Stroke { width: 1.5, ..Default::default() },
            Transform::identity(),
            None,
        );
    }
    let fcy = fy + fh / 2.0;
    if typed == 0 {
        let ph = tr("Passwort");
        text::draw(&mut pm, ph, t.typography.size_body_lg as f32, Weight::Medium, fx + 20.0, fcy, t.color("text-tertiary"));
    }
    let n = typed.min(24);
    let dots_w = n as f32 * 14.0;
    let start = if typed == 0 { fx + 20.0 } else { (w - dots_w) / 2.0 + 7.0 };
    for i in 0..n {
        let mut d = tiny_skia::PathBuilder::new();
        d.push_circle(start + i as f32 * 14.0, fcy, 4.0);
        if let Some(p) = d.finish() {
            pm.fill_path(&p, &paint(t.color("text-primary"), 1.0), tiny_skia::FillRule::Winding, Transform::identity(), None);
        }
    }
    if caret && typed > 0 && *status == Status::Idle {
        let x = start + n as f32 * 14.0 - 4.0;
        if let Some(r) = tiny_skia::Rect::from_xywh(x, fcy - 9.0, 2.0, 18.0) {
            pm.fill_rect(r, &paint(t.color("accent"), 1.0), Transform::identity(), None);
        }
    }
    // Statuszeile
    let (msg, col) = match status {
        Status::Idle => (
            match mode {
                Mode::Unlock => tr("Enter zum Entsperren"),
                Mode::Login { can_switch: true } => tr("Enter zum Anmelden · ← → Benutzer"),
                Mode::Login { can_switch: false } => tr("Enter zum Anmelden"),
            }
            .to_string(),
            t.color("text-tertiary"),
        ),
        Status::Checking => (tr("Wird geprüft …").to_string(), t.color("text-secondary")),
        Status::Failed(m) => (m.clone(), t.color("danger")),
    };
    let ms = t.typography.size_caption as f32 + 1.0;
    let mw = text::measure(&msg, ms, Weight::Medium);
    text::draw(&mut pm, &msg, ms, Weight::Medium, (w - mw) / 2.0, fy + fh + 22.0, col);

    // Energieknöpfe unten rechts
    let bs = t.typography.size_body as f32;
    for (i, &(rx, ry, rw, rh)) in power_rects(w, h).iter().enumerate() {
        let hot = power_hover == Some(i);
        if let Some(r) = icons::rounded(rx, ry, rw, rh, rh / 2.0) {
            let bg = match (hot, POWER[i].1) {
                (true, crate::control::PowerAction::PowerOff) => t.color("danger"),
                (true, _) => t.color("state-hover"),
                _ => t.color("surface"),
            };
            pm.fill_path(&r, &paint(bg, if hot { 0.45 } else { 0.7 }), tiny_skia::FillRule::Winding, Transform::identity(), None);
            pm.stroke_path(
                &r,
                &paint(t.color("edge-light"), 0.8),
                &tiny_skia::Stroke { width: 1.0, ..Default::default() },
                Transform::identity(),
                None,
            );
        }
        let label = tr(POWER[i].0);
        let lw = text::measure(label, bs, Weight::SemiBold);
        let col = if hot { t.color("text-primary") } else { t.color("text-secondary") };
        // Zeichen und Wort zusammen mittig
        let gw = 16.0 + 7.0;
        let x0 = rx + (rw - lw - gw) / 2.0;
        crate::pages::glyph_on(&mut pm, POWER[i].1.glyph(), x0 + 8.0, ry + rh / 2.0, 0.9, col);
        text::draw(&mut pm, label, bs, Weight::SemiBold, x0 + gw, ry + rh / 2.0 - bs * 0.45, col);
    }

    let mut out = pm.data().to_vec();
    for p in out.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_is_opaque_and_never_shows_the_password() {
        let bg = background(800, 600, &wallpaper::Choice::default());
        let a = render(&bg, "nocta", "15:04", "Do. 17. Dez.", 5, &Status::Idle, false, Mode::Unlock, None);
        assert!(a.chunks(4).all(|p| p[3] == 255), "Sperrbildschirm muss deckend sein");
        // Gleiche Länge, gleiche Punkte – egal was getippt wurde (nur die Anzahl zählt)
        let b = render(&bg, "nocta", "15:04", "Do. 17. Dez.", 5, &Status::Idle, false, Mode::Unlock, None);
        assert_eq!(a, b);
        let c = render(&bg, "nocta", "15:04", "Do. 17. Dez.", 6, &Status::Idle, false, Mode::Unlock, None);
        assert_ne!(a, c, "Eingabe sichtbar als Punkte");
        let f = render(&bg, "nocta", "15:04", "Do. 17. Dez.", 0, &Status::Failed("Falsches Passwort".into()), false, Mode::Unlock, None);
        assert_ne!(f, render(&bg, "nocta", "15:04", "Do. 17. Dez.", 0, &Status::Idle, false, Mode::Unlock, None));
        let l = render(&bg, "nocta", "15:04", "Do. 17. Dez.", 0, &Status::Idle, false, Mode::Login { can_switch: true }, None);
        assert_ne!(l, render(&bg, "nocta", "15:04", "Do. 17. Dez.", 0, &Status::Idle, false, Mode::Login { can_switch: false }, None));
        // Energieknöpfe: Treffer unten rechts, Hover sichtbar
        let (x, y, bw, bh) = power_rects(800.0, 600.0)[2];
        assert_eq!(power_hit(800.0, 600.0, x + bw / 2.0, y + bh / 2.0), Some(2));
        assert_eq!(power_hit(800.0, 600.0, 400.0, 300.0), None);
        assert_ne!(a, render(&bg, "nocta", "15:04", "Do. 17. Dez.", 5, &Status::Idle, false, Mode::Unlock, Some(2)));
    }
}
