//! Auswahl fürs Bildschirmfoto (D-111): Leiste oben wie beim Snipping Tool, Rechnen mit
//! Bereichen und die freie Form. Fenster, Zeiger und Tastatur bedient `nocta-shot`.
//!
//! Alle Koordinaten sind logische Pixel über alle Bildschirme hinweg (wie bei slurp/grim).

use crate::canvas::{fade, mix, Canvas, Rect};
use crate::shotfile::{Format, Prefs, SECONDS};
use crate::text::Weight;
use nocta_design::motion::Anim;
use nocta_design::{tokens, Color};
use nocta_i18n::{pick, tr};
use tiny_skia::{FillRule, Mask, Path, PathBuilder, Pixmap, Transform};

pub type Point = (f32, f32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Rechteck aufziehen
    Region,
    /// Fenster anklicken
    Window,
    /// Bildschirm anklicken (bei nur einem: sofort)
    Screen,
    /// Alle Bildschirme zusammen, sofort (vom letzten Mal vorausgewählt: mit Klick oder Enter)
    All,
    /// Freihand umfahren
    Free,
}

impl Mode {
    const KEYS: [(Mode, &str); 5] =
        [(Mode::Region, "region"), (Mode::Window, "window"), (Mode::Screen, "screen"), (Mode::All, "all"), (Mode::Free, "free")];

    fn from_key(key: &str) -> Option<Mode> {
        Mode::KEYS.iter().find(|(_, k)| *k == key.trim()).map(|(m, _)| *m)
    }

    fn file() -> Option<std::path::PathBuf> {
        crate::timers::Timers::path().map(|p| p.with_file_name("screenshot-mode"))
    }

    /// Womit das letzte Foto entstand (D-199); beim ersten Mal der Ausschnitt
    pub fn last() -> Mode {
        let text = Mode::file().and_then(|f| std::fs::read_to_string(f).ok());
        text.and_then(|t| Mode::from_key(&t)).unwrap_or(Mode::Region)
    }

    pub fn remember(self) {
        let key = Mode::KEYS.iter().find(|(m, _)| *m == self).map_or("region", |(_, k)| k);
        // Geht es schief, fängt das nächste Foto eben mit der vorigen Art an
        let _ = Mode::file().map(|f| crate::write_atomic(&f, key));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Mode(Mode),
    Format(Format),
    /// Dauer des GIFs kürzer und länger, nur bei GIF zu sehen
    Less,
    More,
    Close,
}

/// Knöpfe der Leiste; „Alle Bildschirme“ nur, wenn es mehrere gibt
pub fn buttons(screens: usize) -> Vec<Button> {
    let mut v = vec![Button::Mode(Mode::Region), Button::Mode(Mode::Window), Button::Mode(Mode::Screen)];
    if screens > 1 {
        v.push(Button::Mode(Mode::All));
    }
    v.push(Button::Mode(Mode::Free));
    v.extend(Format::ALL.map(Button::Format));
    v.extend([Button::Less, Button::More, Button::Close]);
    v
}

fn label(b: Button, screens: usize) -> &'static str {
    match b {
        Button::Mode(Mode::Region) => pick("Ausschnitt", "Area"),
        Button::Mode(Mode::Window) => pick("Fenster", "Window"),
        Button::Mode(Mode::Screen) if screens > 1 => tr("Ein Bildschirm"),
        Button::Mode(Mode::Screen) => tr("Ganzer Bildschirm"),
        Button::Mode(Mode::All) => tr("Alle Bildschirme"),
        Button::Mode(Mode::Free) => tr("Freie Form"),
        Button::Format(f) => f.label(),
        Button::Less | Button::More | Button::Close => "",
    }
}

// ---- Bereiche -----------------------------------------------------------------------------------

/// Ganze Pixel zwischen zwei Punkten, beide eingeschlossen
pub fn span(a: Point, b: Point) -> Rect {
    let (x0, x1) = (a.0.min(b.0).floor(), a.0.max(b.0).floor());
    let (y0, y1) = (a.1.min(b.1).floor(), a.1.max(b.1).floor());
    Rect::new(x0, y0, x1 - x0 + 1.0, y1 - y0 + 1.0)
}

/// Umriss der freien Form: kleinstes Rechteck um alle Punkte
pub fn bounds(pts: &[Point]) -> Option<Rect> {
    let first = *pts.first()?;
    let (a, b) = pts.iter().fold((first, first), |(a, b), p| ((a.0.min(p.0), a.1.min(p.1)), (b.0.max(p.0), b.1.max(p.1))));
    Some(span(a, b))
}

pub fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let (x1, y1) = ((a.x + a.w).min(b.x + b.w), (a.y + a.h).min(b.y + b.h));
    (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
}

/// Sichtbarer Teil eines Fensters: ragt es über den Rand, zählt nur, was auf Bildschirmen liegt
pub fn on_screens(r: Rect, screens: &[Rect]) -> Option<Rect> {
    let parts: Vec<Rect> = screens.iter().filter_map(|s| intersect(r, *s)).collect();
    let x0 = parts.iter().map(|p| p.x).reduce(f32::min)?;
    let y0 = parts.iter().map(|p| p.y).reduce(f32::min)?;
    let x1 = parts.iter().map(|p| p.x + p.w).reduce(f32::max)?;
    let y1 = parts.iter().map(|p| p.y + p.h).reduce(f32::max)?;
    Some(Rect::new(x0.round(), y0.round(), x1.round() - x0.round(), y1.round() - y0.round()))
}

/// `X,Y BxH` für grim -g
pub fn geometry(r: Rect) -> String {
    format!("{},{} {}x{}", r.x as i32, r.y as i32, r.w as i32, r.h as i32)
}

// ---- Freie Form ---------------------------------------------------------------------------------

fn closed_path(pts: &[Point]) -> Option<Path> {
    let mut pb = PathBuilder::new();
    let (first, rest) = pts.split_first()?;
    pb.move_to(first.0, first.1);
    rest.iter().for_each(|p| pb.line_to(p.0, p.1));
    pb.close();
    pb.finish()
}

/// Flächen von `screen` außerhalb von `hole`, ohne Überlappung (oben, unten, links, rechts);
/// ohne `hole` der ganze Bildschirm.
pub fn around(screen: Rect, hole: Option<Rect>) -> [Option<Rect>; 4] {
    let Some(h) = hole.and_then(|h| intersect(h, screen)) else { return [Some(screen), None, None, None] };
    let (right, bottom) = (screen.x + screen.w, screen.y + screen.h);
    [
        Rect::new(screen.x, screen.y, screen.w, h.y - screen.y),
        Rect::new(screen.x, h.y + h.h, screen.w, bottom - h.y - h.h),
        Rect::new(screen.x, h.y, h.x - screen.x, h.h),
        Rect::new(h.x + h.w, h.y, right - h.x - h.w, h.h),
    ]
    .map(|r| (r.w > 0.0 && r.h > 0.0).then_some(r))
}

/// Alles außerhalb der Form mit `c` füllen, die Form selbst bleibt durchsichtig
pub fn shade_outside(img: &mut Pixmap, k: f32, pts: &[Point], c: Color) {
    img.fill(tiny_skia::Color::from_rgba8(c.r, c.g, c.b, c.a));
    let Some(path) = closed_path(pts) else { return };
    let clear = tiny_skia::Paint { blend_mode: tiny_skia::BlendMode::Clear, ..Default::default() };
    img.fill_path(&path, &clear, FillRule::Winding, Transform::from_scale(k, k), None);
}

/// Punkte relativ zu `r` als Text: `x,y;x,y;…`
pub fn points_to_text(pts: &[Point], r: Rect) -> String {
    pts.iter().map(|p| format!("{:.1},{:.1}", p.0 - r.x, p.1 - r.y)).collect::<Vec<_>>().join(";")
}

pub fn points_from_text(s: &str) -> Option<Vec<Point>> {
    s.split(';').map(|p| p.split_once(',').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)))).collect()
}

/// Alles außerhalb der Form durchsichtig machen. `w` ist die Breite des Fotos in Punktmaßen.
pub fn cut_out(img: &mut Pixmap, w: f32, pts: &[Point]) -> bool {
    let k = img.width() as f32 / w;
    let (Some(path), Some(mut mask)) = (closed_path(pts), Mask::new(img.width(), img.height())) else { return false };
    mask.fill_path(&path, FillRule::Winding, true, Transform::from_scale(k, k));
    img.apply_mask(&mask);
    true
}

// ---- Zuschneiden --------------------------------------------------------------------------------

/// Bereich `r` (global, logisch) in Gerätepixeln eines Bildschirms, relativ zu dessen Ecke
pub fn device_rect(r: Rect, screen: Rect, scale: f32) -> Rect {
    let px = |v: f32| (v * scale).round();
    let (x0, y0) = (px(r.x - screen.x), px(r.y - screen.y));
    Rect::new(x0, y0, px(r.x + r.w - screen.x) - x0, px(r.y + r.h - screen.y) - y0)
}

/// Ausschnitt aus einem PPM (P6, 8 Bit, wie von `grim -t ppm`). grim selbst rechnet bei 125 % oder
/// 150 % zwischen den Pixeln um, hier bleibt jedes Pixel, wie es war.
pub fn crop_ppm(ppm: &[u8], r: Rect) -> Option<Pixmap> {
    let mut head = Vec::new();
    let mut i = 0;
    while head.len() < 4 {
        while ppm.get(i)?.is_ascii_whitespace() {
            i += 1;
        }
        let start = i;
        while !ppm.get(i)?.is_ascii_whitespace() {
            i += 1;
        }
        head.push(std::str::from_utf8(&ppm[start..i]).ok()?);
    }
    let (w, h) = (head[1].parse::<usize>().ok()?, head[2].parse::<usize>().ok()?);
    let px = ppm.get(i + 1..)?;
    if head[0] != "P6" || head[3] != "255" || px.len() < w * h * 3 {
        return None;
    }
    let (x0, y0) = (r.x.max(0.0) as usize, r.y.max(0.0) as usize);
    let (x1, y1) = (((r.x + r.w) as usize).min(w), ((r.y + r.h) as usize).min(h));
    let mut img = Pixmap::new(x1.checked_sub(x0)? as u32, y1.checked_sub(y0)? as u32)?;
    for (y, row) in img.data_mut().chunks_exact_mut((x1 - x0) * 4).enumerate() {
        let from = &px[((y0 + y) * w + x0) * 3..];
        for (d, s) in row.chunks_exact_mut(4).zip(from.chunks_exact(3)) {
            d.copy_from_slice(&[s[0], s[1], s[2], 255]);
        }
    }
    Some(img)
}

// ---- Leiste -------------------------------------------------------------------------------------

const HEIGHT: f32 = 48.0;
const PAD: f32 = 6.0;
const ICON: f32 = 18.0;
/// Abstand der Leiste vom oberen Bildschirmrand
const TOP: f32 = 24.0;

/// Platz für die Sekunden zwischen − und +
const TIME: f32 = 46.0;

pub struct Bar {
    screens: usize,
    items: Vec<(Button, Rect)>,
    /// Breite ohne die Dauer; danach richtet sich die Mitte, die Leiste springt so nicht unter dem Zeiger weg
    base: f32,
    /// Was die Dauer dazu braucht
    extra: f32,
    /// Nur Zeichen statt Beschriftung, wenn ein Bildschirm zu schmal ist
    compact: bool,
    pub selected: usize,
    pub prefs: Prefs,
    /// Anfang und Breite der Auswahlfläche, gleiten zum neuen Knopf
    pill: (Anim, Anim),
    /// Dasselbe für das Format
    kind: (Anim, Anim),
    /// 0…1: Dauer aufgeklappt
    time: Anim,
    hover: Vec<Anim>,
    /// 0…1: Leiste kommt herein
    enter: Anim,
}

impl Bar {
    /// `narrowest`: Breite des schmalsten Bildschirms
    pub fn new(screens: usize, narrowest: f32, prefs: Prefs) -> Bar {
        let bar = Bar::build(screens, false, prefs);
        if bar.base + bar.extra + 16.0 <= narrowest {
            bar
        } else {
            Bar::build(screens, true, prefs)
        }
    }

    fn build(screens: usize, compact: bool, prefs: Prefs) -> Bar {
        let t = tokens();
        let probe = Canvas::new(1.0, 1.0, 1.0);
        let text = |b: Button| probe.width(label(b, screens), t.typography.size_body as f32, Weight::Medium).ceil();
        let inner = HEIGHT - 2.0 * PAD;
        let (mut x, mut extra) = (PAD, 0.0);
        let mut items = Vec::new();
        for b in buttons(screens) {
            // Vor den Formaten und vor dem Schließen steht ein Trennstrich
            if matches!(b, Button::Format(Format::Png) | Button::Close) {
                x += 2.0 * PAD;
            }
            let w = match b {
                Button::Close => inner,
                Button::Less | Button::More => inner - 8.0,
                Button::Format(_) => 12.0 + text(b) + 12.0,
                Button::Mode(_) if compact => 12.0 + ICON + 12.0,
                Button::Mode(_) => 12.0 + ICON + 8.0 + text(b) + 14.0,
            };
            match b {
                // Die Dauer zählt nicht zur Grundbreite, das Schließen rückt um `extra` nach rechts
                Button::Less | Button::More => {
                    items.push((b, Rect::new(x + extra + 4.0, PAD, w, inner)));
                    extra += w + if b == Button::Less { TIME } else { 6.0 };
                }
                _ => {
                    items.push((b, Rect::new(x, PAD, w, inner)));
                    x += w + 2.0;
                }
            }
        }
        let mut bar = Bar {
            screens,
            hover: vec![Anim::still(0.0); items.len()],
            items,
            base: x - 2.0 + PAD,
            extra,
            compact,
            selected: 0,
            prefs,
            pill: (Anim::still(0.0), Anim::still(0.0)),
            kind: (Anim::still(0.0), Anim::still(0.0)),
            time: Anim::still(if prefs.format == Format::Gif { 1.0 } else { 0.0 }),
            enter: Anim::new(0.0, 1.0, t.motion.open, t.motion.ease_out),
        };
        let (m, f) = (bar.items[0].1, bar.format_rect());
        bar.pill = (Anim::still(m.x), Anim::still(m.w));
        bar.kind = (Anim::still(f.x), Anim::still(f.w));
        bar
    }

    fn format_rect(&self) -> Rect {
        self.items.iter().find(|(b, _)| *b == Button::Format(self.prefs.format)).map_or(self.items[0].1, |(_, r)| *r)
    }

    pub fn width(&self) -> f32 {
        (self.base + self.extra * self.time.value()).ceil()
    }

    /// Lage der Leiste auf einem Bildschirm (oben mittig)
    pub fn rect(&self, screen: Rect) -> Rect {
        let w = self.width();
        // Die Dauer klappt nach rechts auf; reicht der Platz dort nicht, rückt die Leiste nach links
        let x = (screen.x + (screen.w - self.base) / 2.0).min(screen.x + screen.w - w - 8.0).round();
        Rect::new(x, screen.y + TOP, w, HEIGHT)
    }

    /// Knopf samt jetziger Lage; `None`: gerade nicht da
    fn place(&self, i: usize) -> Option<Rect> {
        let (b, r) = self.items[i];
        match b {
            Button::Less | Button::More => (self.prefs.format == Format::Gif).then_some(r),
            Button::Close => Some(Rect::new(r.x + self.extra * self.time.value(), r.y, r.w, r.h)),
            _ => Some(r),
        }
    }

    pub fn hit(&self, bar: Rect, p: Point) -> Option<usize> {
        (0..self.items.len()).find(|i| self.place(*i).is_some_and(|r| r.has(p.0 - bar.x, p.1 - bar.y)))
    }

    pub fn button(&self, i: usize) -> Option<Button> {
        self.items.get(i).map(|(b, _)| *b)
    }

    /// Anzahl der Knöpfe, die sagen, was aufgenommen wird (sie stehen vorn)
    pub fn modes(&self) -> usize {
        self.items.iter().filter(|(b, _)| matches!(b, Button::Mode(_))).count()
    }

    /// Beim Öffnen gleich auf `mode` stehen, ohne Gleiten; `false`, wenn es den Knopf hier nicht gibt
    pub fn start_with(&mut self, mode: Mode) -> bool {
        let Some(i) = self.items.iter().position(|(b, _)| *b == Button::Mode(mode)) else { return false };
        let r = self.items[i].1;
        self.selected = i;
        self.pill = (Anim::still(r.x), Anim::still(r.w));
        true
    }

    pub fn select(&mut self, i: usize) {
        let m = &tokens().motion;
        let r = self.items[i].1;
        self.selected = i;
        self.pill.0.retarget(r.x, m.normal, m.ease_out);
        self.pill.1.retarget(r.w, m.normal, m.ease_out);
    }

    pub fn set_format(&mut self, f: Format) {
        let m = &tokens().motion;
        self.prefs.format = f;
        let r = self.format_rect();
        self.kind.0.retarget(r.x, m.normal, m.ease_out);
        self.kind.1.retarget(r.w, m.normal, m.ease_out);
        self.time.retarget(if f == Format::Gif { 1.0 } else { 0.0 }, m.normal, m.ease_out);
    }

    /// Dauer eine Stufe kürzer oder länger
    pub fn step_time(&mut self, longer: bool) {
        let now = self.prefs.seconds;
        let next = if longer { SECONDS.iter().find(|s| **s > now) } else { SECONDS.iter().rev().find(|s| **s < now) };
        self.prefs.seconds = next.copied().unwrap_or(now);
    }

    /// `true`, wenn sich dadurch etwas ändert
    pub fn set_hover(&mut self, at: Option<usize>) -> bool {
        let m = &tokens().motion;
        let mut changed = false;
        for (i, h) in self.hover.iter_mut().enumerate() {
            let to = if at == Some(i) { 1.0 } else { 0.0 };
            changed |= h.to != to;
            h.retarget(to, m.hover, m.ease_out);
        }
        changed
    }

    pub fn moving(&self) -> bool {
        let slides = [&self.enter, &self.pill.0, &self.pill.1, &self.kind.0, &self.kind.1, &self.time];
        !slides.into_iter().chain(&self.hover).all(Anim::done)
    }

    /// 0…1 beim Hereinkommen; im selben Takt wird der Bildschirm dunkel
    pub fn shown(&self) -> f32 {
        self.enter.value().clamp(0.0, 1.0)
    }

    pub fn entering(&self) -> bool {
        !self.enter.done()
    }

    /// Versatz beim Hereinkommen (nach oben)
    pub fn lift(&self) -> f32 {
        ((1.0 - self.enter.value()) * -(TOP + HEIGHT)).round()
    }

    pub fn draw(&self, k: f32) -> Canvas {
        let t = tokens();
        let mut c = Canvas::new(self.width(), HEIGHT, k);
        let size = t.typography.size_body as f32;
        let all = Rect::new(0.0, 0.0, self.width(), HEIGHT);
        // Fast deckend: Die Leiste liegt über einem Standbild, Glas gibt es dort nicht
        c.rrect(all, HEIGHT / 2.0, fade(t.color("surface-sunken"), 0.96));
        c.outline(all, HEIGHT / 2.0, 1.0, t.color("border-strong"));
        let accent = t.color("accent");
        let inner = HEIGHT - 2.0 * PAD;
        c.rrect(Rect::new(self.pill.0.value(), PAD, self.pill.1.value(), inner), inner / 2.0, accent);
        let kind = Rect::new(self.kind.0.value(), PAD, self.kind.1.value(), inner);
        c.rrect(kind, inner / 2.0, t.color("accent-subtle"));
        c.outline(kind, inner / 2.0, 1.2, fade(accent, 0.7));
        for (i, (b, home)) in self.items.iter().enumerate() {
            let hv = self.hover[i].value();
            let r = self.place(i).unwrap_or(*home);
            // Schrift wird dunkel, sobald die Auswahlfläche unter ihr liegt
            let under = |(x, w): (&Anim, &Anim)| {
                let (p0, p1) = (x.value(), x.value() + w.value());
                (((r.x + r.w).min(p1) - r.x.max(p0)) / r.w).clamp(0.0, 1.0)
            };
            if matches!(b, Button::Close | Button::Format(Format::Png)) {
                let x = r.x - 2.0 * PAD + 3.0;
                c.line(&[(x, PAD + 6.0), (x, HEIGHT - PAD - 6.0)], 1.0, t.color("divider"));
            }
            let plain = mix(t.color("text-secondary"), t.color("text-primary"), hv);
            match *b {
                Button::Close => {
                    c.rrect(r, inner / 2.0, fade(t.color("danger"), 0.85 * hv));
                    let col = mix(t.color("text-secondary"), t.color("text-on-danger"), hv);
                    let d = 5.0;
                    c.line(&[(r.cx() - d, r.cy() - d), (r.cx() + d, r.cy() + d)], 1.8, col);
                    c.line(&[(r.cx() - d, r.cy() + d), (r.cx() + d, r.cy() - d)], 1.8, col);
                }
                Button::Mode(mode) => {
                    let cover = under((&self.pill.0, &self.pill.1));
                    c.rrect(r, inner / 2.0, fade(t.color("border"), hv * (1.0 - cover)));
                    let col = mix(plain, t.color("text-on-accent"), cover);
                    icon(&mut c, mode, r.x + 12.0, r.cy() - ICON / 2.0, col);
                    if !self.compact {
                        c.text(label(*b, self.screens), size, Weight::Medium, r.x + 12.0 + ICON + 8.0, r.cy(), col);
                    }
                }
                Button::Format(_) => {
                    let cover = under((&self.kind.0, &self.kind.1));
                    c.rrect(r, inner / 2.0, fade(t.color("border"), hv * (1.0 - cover)));
                    c.center(label(*b, self.screens), size, Weight::Medium, r.cx(), r.cy(), mix(plain, accent, cover));
                }
                // Erst da, wenn fast aufgeklappt: Vorher läge die Dauer unter dem Schließen
                Button::Less | Button::More => {
                    let a = ((self.time.value() - 0.6) / 0.4).clamp(0.0, 1.0);
                    let more = *b == Button::More;
                    let end = if more { SECONDS[SECONDS.len() - 1] } else { SECONDS[0] };
                    let usable = self.prefs.seconds != end;
                    c.circle(r.cx(), r.cy(), 13.0, fade(t.color("border"), a * if usable { 0.6 + 0.4 * hv } else { 0.3 }));
                    let col = fade(if usable { plain } else { t.color("text-tertiary") }, a);
                    c.line(&[(r.cx() - 4.5, r.cy()), (r.cx() + 4.5, r.cy())], 1.8, col);
                    if more {
                        c.line(&[(r.cx(), r.cy() - 4.5), (r.cx(), r.cy() + 4.5)], 1.8, col);
                    } else {
                        let text = format!("{} s", self.prefs.seconds);
                        c.center(&text, size, Weight::Medium, r.x + r.w + TIME / 2.0, r.cy(), fade(t.color("text-primary"), a));
                    }
                }
            }
        }
        c
    }
}

/// Zeichen eines Knopfs in einem 18er Feld ab (x, y)
fn icon(c: &mut Canvas, mode: Mode, x: f32, y: f32, col: Color) {
    let w = 1.6;
    let at = |r: Rect| Rect::new(x + r.x, y + r.y, r.w, r.h);
    match mode {
        Mode::Region => {
            // Vier Ecken eines Auswahlrahmens
            for (cx, cy, dx, dy) in [(2.0, 3.0, 1.0, 1.0), (16.0, 3.0, -1.0, 1.0), (2.0, 15.0, 1.0, -1.0), (16.0, 15.0, -1.0, -1.0)] {
                c.line(&[(x + cx + 4.0 * dx, y + cy), (x + cx, y + cy), (x + cx, y + cy + 3.5 * dy)], w, col);
            }
        }
        Mode::Window => {
            c.outline(at(Rect::new(1.0, 2.0, 16.0, 14.0)), 3.5, w, col);
            c.line(&[(x + 2.0, y + 6.5), (x + 16.0, y + 6.5)], w, col);
        }
        Mode::Screen => {
            c.outline(at(Rect::new(1.0, 1.5, 16.0, 11.5)), 2.5, w, col);
            c.line(&[(x + 6.0, y + 16.0), (x + 12.0, y + 16.0)], w, col);
        }
        Mode::All => {
            c.outline(at(Rect::new(0.0, 3.0, 8.6, 10.0)), 2.0, w, col);
            c.outline(at(Rect::new(9.4, 3.0, 8.6, 10.0)), 2.0, w, col);
            c.line(&[(x + 5.0, y + 16.0), (x + 13.0, y + 16.0)], w, col);
        }
        Mode::Free => {
            // Lasso: Schlinge mit losem Ende
            let pts: Vec<Point> = (0..=24)
                .map(|i| {
                    let a = i as f32 / 24.0 * std::f32::consts::TAU + 2.0;
                    (x + 9.0 + 7.6 * a.cos(), y + 7.0 + 5.2 * a.sin())
                })
                .collect();
            c.line(&pts, w, col);
            c.line(&[pts[0], (x + 7.4, y + 14.2), (x + 5.0, y + 16.8)], w, col);
        }
    }
}

/// Größe der Auswahl als kleine Pille
pub fn size_label(text: &str, k: f32) -> (f32, f32, Canvas) {
    let t = tokens();
    let size = t.typography.size_body as f32;
    let w = Canvas::new(1.0, 1.0, 1.0).width(text, size, Weight::Medium).ceil() + 20.0;
    let h = 26.0;
    let mut c = Canvas::new(w, h, k);
    c.rrect(Rect::new(0.0, 0.0, w, h), h / 2.0, fade(t.color("surface-sunken"), 0.96));
    c.center(text, size, Weight::Medium, w / 2.0, h / 2.0, t.color("text-primary"));
    (w, h, c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn span_includes_both_ends_in_any_direction() {
        assert_eq!(span((10.7, 20.2), (10.1, 20.9)), Rect::new(10.0, 20.0, 1.0, 1.0));
        assert_eq!(span((30.0, 5.0), (10.0, 25.0)), Rect::new(10.0, 5.0, 21.0, 21.0));
        assert_eq!(geometry(span((-5.0, 0.0), (4.0, 9.0))), "-5,0 10x10");
    }

    #[test]
    fn windows_are_cut_at_the_screen_edge() {
        let screens = [Rect::new(0.0, 0.0, 100.0, 100.0), Rect::new(100.0, 0.0, 50.0, 80.0)];
        assert_eq!(on_screens(Rect::new(80.0, 60.0, 200.0, 200.0), &screens), Some(Rect::new(80.0, 60.0, 70.0, 40.0)));
        assert_eq!(on_screens(Rect::new(500.0, 0.0, 10.0, 10.0), &screens), None);
    }

    #[test]
    fn all_screens_button_only_with_several() {
        assert!(!buttons(1).contains(&Button::Mode(Mode::All)));
        assert!(buttons(2).contains(&Button::Mode(Mode::All)));
        let screen = Rect::new(1000.0, 0.0, 1920.0, 1080.0);
        for format in Format::ALL {
            let mut bar = Bar::new(2, 1920.0, Prefs { format, seconds: 5 });
            let r = bar.rect(screen);
            for i in 0..bar.items.len() {
                let Some(ir) = bar.place(i) else {
                    assert!(format != Format::Gif, "Dauer fehlt");
                    continue;
                };
                assert!(ir.x + ir.w <= r.w);
                assert_eq!(bar.hit(r, (r.x + ir.cx(), r.y + ir.cy())), Some(i));
            }
            assert_eq!(bar.hit(r, (r.x - 1.0, r.y + 10.0)), None);
            // Umschalten auf GIF lässt die Leiste links stehen
            bar.time = Anim::still(1.0);
            assert_eq!(bar.rect(screen).x, r.x);
        }
    }

    #[test]
    fn last_mode_is_selected_when_available() {
        for (m, k) in Mode::KEYS {
            assert_eq!(Mode::from_key(&format!("{k}\n")), Some(m));
        }
        assert_eq!(Mode::from_key("quatsch"), None);
        let mut bar = Bar::new(2, 1920.0, Prefs::default());
        assert!(bar.start_with(Mode::All) && bar.button(bar.selected) == Some(Button::Mode(Mode::All)));
        // Zweiter Bildschirm abgezogen
        let mut bar = Bar::new(1, 1920.0, Prefs::default());
        assert!(!bar.start_with(Mode::All) && bar.selected == 0);
        assert!(bar.start_with(Mode::Free) && bar.button(bar.selected) == Some(Button::Mode(Mode::Free)));
    }

    #[test]
    fn narrow_screens_get_icons_only_and_time_moves_in_steps() {
        // Framework 12 hochkant bei 150 %
        let mut bar = Bar::new(2, 800.0, Prefs { format: Format::Gif, seconds: 5 });
        let r = bar.rect(Rect::new(0.0, 0.0, 800.0, 1280.0));
        assert!(bar.compact && r.x >= 8.0 && r.x + r.w <= 792.0, "{r:?}");
        assert!(!Bar::new(2, 1920.0, Prefs::default()).compact);
        bar.step_time(false);
        assert_eq!(bar.prefs.seconds, 3);
        (0..20).for_each(|_| bar.step_time(true));
        assert_eq!(bar.prefs.seconds, 30);
    }

    #[test]
    fn free_form_keeps_only_the_inside() {
        let mut img = Pixmap::new(40, 40).unwrap();
        img.fill(tiny_skia::Color::WHITE);
        let pts = [(2.0, 2.0), (18.0, 2.0), (2.0, 18.0)]; // Dreieck, Foto mit 200 %
        let text = points_to_text(&pts.map(|p| (p.0 + 100.0, p.1 + 50.0)), Rect::new(100.0, 50.0, 20.0, 20.0));
        assert!(cut_out(&mut img, 20.0, &points_from_text(&text).unwrap()));
        assert_eq!(img.pixel(10, 10).unwrap().alpha(), 255);
        assert_eq!(img.pixel(36, 36).unwrap().alpha(), 0);
        assert_eq!(points_from_text("1,2;x"), None);
    }

    #[test]
    fn shade_covers_everything_but_the_selection_once() {
        let screen = Rect::new(100.0, 0.0, 40.0, 30.0);
        let covered = |hole: Option<Rect>, x: f32, y: f32| around(screen, hole).iter().flatten().filter(|r| r.has(x, y)).count();
        // mittendrin, am Rand, über den Rand hinaus, auf einem anderen Bildschirm
        for h in [(110.0, 5.0, 10.0, 8.0), (100.0, 0.0, 40.0, 30.0), (90.0, 20.0, 25.0, 90.0), (0.0, 0.0, 50.0, 30.0)] {
            let hole = Rect::new(h.0, h.1, h.2, h.3);
            for (x, y) in (0..30).flat_map(|y| (100..140).map(move |x| (x as f32 + 0.5, y as f32 + 0.5))) {
                assert_eq!(covered(Some(hole), x, y), usize::from(!hole.has(x, y)), "{h:?} {x},{y}");
            }
        }
        assert_eq!(covered(None, 120.5, 9.5), 1);
        let mut img = Pixmap::new(20, 20).unwrap();
        shade_outside(&mut img, 2.0, &[(0.0, 0.0), (10.0, 0.0), (0.0, 10.0)], Color { r: 0, g: 0, b: 0, a: 140 });
        assert_eq!((img.pixel(3, 3).unwrap().alpha(), img.pixel(17, 17).unwrap().alpha()), (0, 140));
    }

    #[test]
    fn crop_keeps_exact_pixels() {
        let mut ppm = b"P6\n4 3\n255\n".to_vec();
        ppm.extend((0..12u8).flat_map(|i| [i, 0, 0]));
        let img = crop_ppm(&ppm, Rect::new(1.0, 1.0, 2.0, 2.0)).unwrap();
        assert_eq!(img.pixels().iter().map(|p| p.red()).collect::<Vec<_>>(), [5, 6, 9, 10]);
        assert_eq!(crop_ppm(&ppm, Rect::new(3.0, 0.0, 50.0, 1.0)).unwrap().width(), 1);
        assert!(crop_ppm(&ppm[..20], Rect::new(0.0, 0.0, 1.0, 1.0)).is_none());
        // 150 %: Kanten runden wie im Compositor, benachbarte Bereiche stoßen lückenlos aneinander
        let s = Rect::new(100.0, 0.0, 800.0, 600.0);
        assert_eq!(device_rect(Rect::new(101.0, 307.0, 3.0, 285.0), s, 1.5), Rect::new(2.0, 461.0, 4.0, 427.0));
    }
}
