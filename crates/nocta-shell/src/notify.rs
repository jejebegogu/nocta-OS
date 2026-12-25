//! Benachrichtigungen: Datenmodell, Verlauf (Datei), „Nicht stören“ und Darstellung von
//! Toast und Benachrichtigungszentrum. Der D-Bus-Dienst `org.freedesktop.Notifications`
//! steckt in `nocta-notifyd` (die Shell *ist* der Notification-Daemon, ARCHITECTURE.md).

use crate::icons;
use crate::text::{self, Weight};
use nocta_design::{tokens, Color};
use nocta_i18n::{tf, tr};
use serde_json::{json, Value};
use std::path::PathBuf;
use tiny_skia::{Pixmap, Transform};

pub const WIDTH: i32 = 360;
const PAD: f32 = 14.0;
const ICON: u32 = 32;

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: u32,
    pub app: String,
    pub summary: String,
    pub body: String,
    pub icon: String,
    /// Sekunden seit Unix-Epoche
    pub time: i64,
    pub urgency: u8,
}

impl Note {
    pub fn to_json(&self) -> Value {
        json!({"id": self.id, "app": self.app, "summary": self.summary, "body": self.body, "icon": self.icon, "time": self.time, "urgency": self.urgency})
    }
    pub fn from_json(v: &Value) -> Option<Note> {
        Some(Note {
            id: v["id"].as_u64()? as u32,
            app: v["app"].as_str().unwrap_or("").into(),
            summary: v["summary"].as_str().unwrap_or("").into(),
            body: v["body"].as_str().unwrap_or("").into(),
            icon: v["icon"].as_str().unwrap_or("").into(),
            time: v["time"].as_i64().unwrap_or(0),
            urgency: v["urgency"].as_u64().unwrap_or(1) as u8,
        })
    }
}

/// Einfaches Markup der Spezifikation (b, i, u, a) entfernen, Entitäten auflösen.
pub fn strip_markup(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn runtime_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("nocta")
}

pub fn history_path() -> PathBuf {
    runtime_dir().join("notifications.json")
}

pub fn dnd_path() -> PathBuf {
    runtime_dir().join("dnd")
}

pub fn load_history() -> Vec<Note> {
    std::fs::read_to_string(history_path())
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_array().map(|a| a.iter().filter_map(Note::from_json).collect()))
        .unwrap_or_default()
}

pub fn save_history(h: &[Note]) {
    let _ = std::fs::create_dir_all(runtime_dir());
    let tmp = history_path().with_extension("tmp");
    let data = Value::Array(h.iter().map(Note::to_json).collect());
    if std::fs::write(&tmp, data.to_string()).is_ok() {
        let _ = std::fs::rename(tmp, history_path());
    }
}

/// Neue Benachrichtigung vorn einfügen (ersetzt gleiche ID), höchstens 50 behalten.
pub fn push(history: &mut Vec<Note>, n: Note) {
    history.retain(|x| x.id != n.id);
    history.insert(0, n);
    history.truncate(50);
}

pub fn dnd() -> bool {
    dnd_path().exists()
}

pub fn set_dnd(on: bool) {
    let _ = std::fs::create_dir_all(runtime_dir());
    if on {
        let _ = std::fs::write(dnd_path(), "1");
    } else {
        let _ = std::fs::remove_file(dnd_path());
    }
}

/// „jetzt“, „vor 5 Min.“, „vor 2 Std.“, sonst „HH:MM“.
pub fn ago(then: i64, now: i64) -> String {
    let d = (now - then).max(0);
    match d {
        0..=59 => tr("jetzt").into(),
        60..=3599 => tf!("vor {} Min.", "{} min ago", d / 60),
        3600..=21599 => tf!("vor {} Std.", "{} h ago", d / 3600),
        _ => {
            use chrono::TimeZone;
            chrono::Local.timestamp_opt(then, 0).single().map(|t| t.format("%H:%M").to_string()).unwrap_or_default()
        }
    }
}

fn paint(c: Color, a: f32) -> tiny_skia::Paint<'static> {
    let mut p = tiny_skia::Paint::default();
    p.anti_alias = true;
    p.set_color(tiny_skia::Color::from_rgba8(c.r, c.g, c.b, (c.a as f32 * a).round() as u8));
    p
}

/// Bricht `s` in höchstens `lines` Zeilen der Breite `max_w` um (letzte Zeile mit „…“).
pub fn wrap(s: &str, px: f32, max_w: f32, lines: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in s.split_whitespace() {
        let cand = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if text::measure(&cand, px, Weight::Medium) <= max_w || cur.is_empty() {
            cur = cand;
        } else {
            out.push(std::mem::take(&mut cur));
            cur = word.to_string();
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    if out.len() > lines {
        let rest = out[lines - 1..].join(" ");
        out.truncate(lines - 1);
        out.push(rest);
    }
    if let Some(last) = out.last_mut() {
        *last = text::ellipsize(last, px, Weight::Medium, max_w);
    }
    out
}

pub fn card_height(n: &Note) -> f32 {
    let lines = wrap(&n.body, tokens().typography.size_body as f32, WIDTH as f32 - 2.0 * PAD - ICON as f32 - 12.0, 3).len();
    (PAD + 18.0 + 20.0 + lines as f32 * 18.0 + PAD - 2.0).max(PAD * 2.0 + ICON as f32)
}

/// Eine Karte (Icon, App · Zeit, Titel, Text) ab `y0` zeichnen.
fn card(pm: &mut Pixmap, n: &Note, y0: f32, now: i64, icon: &Pixmap) {
    let t = tokens();
    let x = PAD;
    pm.draw_pixmap(x as i32, (y0 + PAD) as i32, icon.as_ref(), &tiny_skia::PixmapPaint::default(), Transform::identity(), None);
    let tx = x + ICON as f32 + 12.0;
    let maxw = WIDTH as f32 - PAD - tx;
    let cap = t.typography.size_caption as f32;
    let meta = format!("{} · {}", if n.app.is_empty() { tr("System") } else { &n.app }, ago(n.time, now));
    text::draw(pm, &text::ellipsize(&meta, cap, Weight::Medium, maxw), cap, Weight::Medium, tx, y0 + PAD + 6.0, t.color("text-tertiary"));
    let size = t.typography.size_body as f32 + 1.0;
    let title_col = if n.urgency >= 2 { t.color("danger") } else { t.color("text-primary") };
    text::draw(pm, &text::ellipsize(&n.summary, size, Weight::SemiBold, maxw), size, Weight::SemiBold, tx, y0 + PAD + 26.0, title_col);
    for (i, line) in wrap(&n.body, t.typography.size_body as f32, maxw, 3).iter().enumerate() {
        text::draw(
            pm,
            line,
            t.typography.size_body as f32,
            Weight::Medium,
            tx,
            y0 + PAD + 46.0 + i as f32 * 18.0,
            t.color("text-secondary"),
        );
    }
}

fn to_argb(pm: Pixmap) -> Vec<u8> {
    let mut out = pm.data().to_vec();
    for p in out.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    out
}

pub fn icon_for(n: &Note) -> Pixmap {
    let name = if n.icon.is_empty() { &n.app } else { &n.icon };
    icons::for_app(name, if n.app.is_empty() { "Nocta" } else { &n.app }, ICON)
}

/// Toast: neueste Benachrichtigung; `more` weitere werden als Hinweis gezählt.
pub fn render_toast(n: &Note, more: usize, now: i64) -> (i32, i32, Vec<u8>) {
    let t = tokens();
    let extra = if more > 0 { 22.0 } else { 0.0 };
    let h = (card_height(n) + extra).ceil() as i32;
    let mut pm = Pixmap::new(WIDTH as u32, h as u32).unwrap();
    card(&mut pm, n, 0.0, now, &icon_for(n));
    if more > 0 {
        let s = tf!("+{more} weitere", "+{more} more");
        text::draw(
            &mut pm,
            &s,
            t.typography.size_caption as f32,
            Weight::Medium,
            PAD + ICON as f32 + 12.0,
            h as f32 - 16.0,
            t.color("accent"),
        );
    }
    (WIDTH, h, to_argb(pm))
}

pub const CENTER_HEADER: f32 = 52.0;
pub const CENTER_MAX_H: f32 = 560.0;

/// Klickbare Bereiche im Zentrum.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CenterHit {
    Dnd,
    Clear,
}

pub fn center_hit(x: f32, y: f32) -> Option<CenterHit> {
    if !(8.0..CENTER_HEADER - 8.0).contains(&y) {
        return None;
    }
    if x > WIDTH as f32 - PAD - 92.0 {
        Some(CenterHit::Clear)
    } else if x > WIDTH as f32 - PAD - 92.0 - 8.0 - 44.0 {
        Some(CenterHit::Dnd)
    } else {
        None
    }
}

pub fn center_height(h: &[Note]) -> i32 {
    let body: f32 = if h.is_empty() { 90.0 } else { h.iter().map(card_height).sum::<f32>() + (h.len() as f32 - 1.0) * 1.0 };
    (CENTER_HEADER + body + 6.0).min(CENTER_MAX_H).ceil() as i32
}

/// Benachrichtigungszentrum: Kopf (Titel, „Nicht stören“-Schalter, „Alle löschen“), Verlauf.
pub fn render_center(h: &[Note], dnd: bool, hover: Option<CenterHit>, now: i64) -> Vec<u8> {
    let t = tokens();
    let ch = center_height(h);
    let mut pm = Pixmap::new(WIDTH as u32, ch as u32).unwrap();
    let cy = CENTER_HEADER / 2.0;
    text::draw(&mut pm, tr("Mitteilungen"), t.typography.size_body_lg as f32, Weight::SemiBold, PAD + 2.0, cy, t.color("text-primary"));
    // „Alle löschen“ als Glaspille
    let (bx, bw) = (WIDTH as f32 - PAD - 92.0, 92.0);
    if let Some(p) = icons::rounded(bx, cy - 13.0, bw, 26.0, 13.0) {
        let a = if hover == Some(CenterHit::Clear) { 2.0 } else { 1.0 };
        pm.fill_path(&p, &paint(t.color("state-hover"), a), tiny_skia::FillRule::Winding, Transform::identity(), None);
        let s = tiny_skia::Stroke { width: 1.0, ..Default::default() };
        pm.stroke_path(&p, &paint(t.color("border"), 1.0), &s, Transform::identity(), None);
    }
    let lbl = tr("Alle löschen");
    let lw = text::measure(lbl, t.typography.size_caption as f32 + 1.0, Weight::Medium);
    text::draw(&mut pm, lbl, t.typography.size_caption as f32 + 1.0, Weight::Medium, bx + (bw - lw) / 2.0, cy, t.color("text-primary"));
    // Schalter „Nicht stören“ (Mond) – Spur 36×20 laut DESIGN.md
    let sx = bx - 8.0 - 44.0;
    if let Some(track) = icons::rounded(sx + 4.0, cy - 10.0, 36.0, 20.0, 10.0) {
        let c = if dnd { t.color("accent") } else { t.color("surface-sunken") };
        pm.fill_path(&track, &paint(c, if dnd { 1.0 } else { 0.8 }), tiny_skia::FillRule::Winding, Transform::identity(), None);
    }
    let kx = if dnd { sx + 4.0 + 26.0 } else { sx + 4.0 + 10.0 };
    let mut pb = tiny_skia::PathBuilder::new();
    pb.push_circle(kx, cy, 8.0);
    if let Some(k) = pb.finish() {
        pm.fill_path(&k, &paint(t.color("text-primary"), 1.0), tiny_skia::FillRule::Winding, Transform::identity(), None);
    }
    // Mond im Knopf
    let mut moon = tiny_skia::PathBuilder::new();
    moon.push_circle(kx, cy, 4.5);
    if let Some(m) = moon.finish() {
        let c = if dnd { t.color("text-on-accent") } else { t.color("text-tertiary") };
        pm.fill_path(&m, &paint(c, 1.0), tiny_skia::FillRule::Winding, Transform::identity(), None);
    }
    let mut cut = tiny_skia::PathBuilder::new();
    cut.push_circle(kx + 2.5, cy - 2.0, 4.0);
    if let Some(m) = cut.finish() {
        pm.fill_path(&m, &paint(t.color("text-primary"), 1.0), tiny_skia::FillRule::Winding, Transform::identity(), None);
    }
    if let Some(r) = tiny_skia::Rect::from_xywh(PAD, CENTER_HEADER - 1.0, WIDTH as f32 - 2.0 * PAD, 1.0) {
        pm.fill_rect(r, &paint(t.color("divider"), 1.0), Transform::identity(), None);
    }
    if h.is_empty() {
        let msg = if dnd { tr("Nicht stören ist an") } else { tr("Keine Mitteilungen") };
        let mw = text::measure(msg, t.typography.size_body as f32, Weight::Medium);
        text::draw(
            &mut pm,
            msg,
            t.typography.size_body as f32,
            Weight::Medium,
            (WIDTH as f32 - mw) / 2.0,
            CENTER_HEADER + 42.0,
            t.color("text-tertiary"),
        );
    }
    let mut y = CENTER_HEADER;
    for (i, n) in h.iter().enumerate() {
        let hh = card_height(n);
        if y + hh > ch as f32 {
            break;
        }
        if i > 0 {
            if let Some(r) = tiny_skia::Rect::from_xywh(PAD + ICON as f32 + 12.0, y, WIDTH as f32 - 2.0 * PAD - ICON as f32 - 12.0, 1.0) {
                pm.fill_rect(r, &paint(t.color("divider"), 0.7), Transform::identity(), None);
            }
        }
        card(&mut pm, n, y, now, &icon_for(n));
        y += hh + 1.0;
    }
    to_argb(pm)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: u32, body: &str) -> Note {
        Note { id, app: "Test".into(), summary: "Titel".into(), body: body.into(), icon: String::new(), time: 1000, urgency: 1 }
    }

    #[test]
    fn markup_is_stripped() {
        assert_eq!(strip_markup("<b>Fett</b> &amp; <a href=\"x\">Link</a> &lt;3"), "Fett & Link <3");
    }

    #[test]
    fn history_replaces_same_id_and_caps() {
        let mut h = Vec::new();
        for i in 0..60 {
            push(&mut h, note(i, ""));
        }
        assert_eq!(h.len(), 50);
        assert_eq!(h[0].id, 59);
        push(&mut h, note(30, "neu"));
        assert_eq!(h[0].body, "neu");
        assert_eq!(h.iter().filter(|n| n.id == 30).count(), 1);
        let back: Vec<_> = h.iter().map(|n| Note::from_json(&n.to_json()).unwrap()).collect();
        assert_eq!(back, h);
    }

    #[test]
    fn relative_times_in_german() {
        assert_eq!(ago(100, 130), "jetzt");
        assert_eq!(ago(0, 300), "vor 5 Min.");
        assert_eq!(ago(0, 7300), "vor 2 Std.");
    }

    #[test]
    fn wrapping_limits_lines() {
        if text::font(Weight::Medium).is_none() {
            return;
        }
        let long = "Wort ".repeat(80);
        let l = wrap(&long, 13.0, 200.0, 3);
        assert_eq!(l.len(), 3);
        assert!(l[2].ends_with('…'));
        assert_eq!(wrap("kurz", 13.0, 200.0, 3), vec!["kurz".to_string()]);
    }

    #[test]
    fn center_layout_and_hits() {
        assert!(center_height(&[]) < center_height(&[note(1, "x"), note(2, "y")]));
        assert!(center_height(&(0..50).map(|i| note(i, "x")).collect::<Vec<_>>()) as f32 <= CENTER_MAX_H);
        assert_eq!(center_hit(WIDTH as f32 - 30.0, 26.0), Some(CenterHit::Clear));
        assert_eq!(center_hit(WIDTH as f32 - PAD - 92.0 - 30.0, 26.0), Some(CenterHit::Dnd));
        assert_eq!(center_hit(40.0, 26.0), None);
        let img = render_center(&[note(1, "Hallo")], true, None, 2000);
        assert_eq!(img.len(), (WIDTH * center_height(&[note(1, "Hallo")]) * 4) as usize);
        let (w, h, px) = render_toast(&note(1, "Hallo Welt"), 2, 1000);
        assert_eq!(px.len(), (w * h * 4) as usize);
    }
}
