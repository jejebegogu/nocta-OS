//! Inhalte der Insel und der Desktop-Widgets. Jede Seite zeichnet sich in ein Rechteck und meldet
//! ihre Klickflächen ([`Hit`]); ausgeführt werden sie in `live.rs`.

use crate::build_vm::{self, End, Show, Vm};
use crate::calc;
use crate::canvas::{fade, mix, rgb, smooth, Fx, Rect, Ui};
use crate::levels::BANDS;
use crate::live::Live;
use crate::player::Repeat;
use crate::text::Weight::{self, Light, Medium, SemiBold};
use crate::timers::{clock_text, now_ms, Phase, PLANS, ROUNDS};
use crate::weather::{degrees, describe, Sky};
use chrono::{Datelike, NaiveDate, Timelike};
use nocta_design::{tokens, Color};
use nocta_i18n::{pick, tf, tr};

/// Klickflächen aller Seiten
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hit {
    /// Pille der Insel: auf dieser Seite aufklappen
    Open(Page),
    Tab(Page),
    PlayPause,
    Next,
    Previous,
    Back,
    Forward,
    Seek,
    Volume,
    Mute,
    /// Zufallswiedergabe an und aus
    Shuffle,
    /// Wiederholen: aus, alles, nur dieser Titel
    Repeat,
    Minutes(u16),
    Fewer,
    More,
    TimerStart,
    TimerPause,
    TimerAdd,
    TimerStop,
    Plan(u8),
    PomoStart,
    PomoPause,
    PomoSkip,
    PomoStop,
    Key(char),
    /// Mathe-Teil des Rechners auf- und zuklappen
    Math,
    /// Grad oder Bogenmaß
    Angle,
    Copy,
    Month(i8),
    Setup,
    Calendar,
    System,
    Text,
    /// Bau-VM: weitermachen, anhalten, zuschauen (D-218)
    BuildStart,
    BuildPause,
    BuildView,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Media,
    Timer,
    Pomodoro,
    Calc,
    Weather,
    Agenda,
}

impl Page {
    pub const ALL: [Page; 6] = [Page::Media, Page::Timer, Page::Pomodoro, Page::Calc, Page::Weather, Page::Agenda];
    pub fn id(self) -> &'static str {
        match self {
            Page::Media => "media",
            Page::Timer => "timer",
            Page::Pomodoro => "pomodoro",
            Page::Calc => "calc",
            Page::Weather => "weather",
            Page::Agenda => "agenda",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Page::Media => tr("Medien"),
            Page::Timer => tr("Timer"),
            Page::Pomodoro => tr("Pomodoro"),
            Page::Calc => tr("Taschenrechner"),
            Page::Weather => tr("Wetter"),
            Page::Agenda => tr("Termine"),
        }
    }
    pub fn from_id(s: &str) -> Option<Page> {
        Page::ALL.into_iter().find(|p| p.id() == s)
    }
    pub fn glyph(self) -> Glyph {
        match self {
            Page::Media => Glyph::Note,
            Page::Timer => Glyph::Timer,
            Page::Pomodoro => Glyph::Tomato,
            Page::Calc => Glyph::Calc,
            Page::Weather => Glyph::Sun,
            Page::Agenda => Glyph::Calendar,
        }
    }
    /// Höhe des Inhalts bei [`WIDTH`]
    pub fn height(self) -> f32 {
        match self {
            Page::Media => 182.0,
            Page::Timer | Page::Pomodoro => 150.0,
            Page::Calc => 252.0,
            Page::Weather | Page::Agenda => 166.0,
        }
    }
}

/// Breite des Inhalts einer Inselseite
pub const WIDTH: f32 = 360.0;

fn ink() -> Color {
    tokens().color("text-primary")
}
fn dim() -> Color {
    tokens().color("text-secondary")
}
fn faint() -> Color {
    tokens().color("text-tertiary")
}
fn accent() -> Color {
    tokens().color("accent")
}
const BODY: f32 = 13.0;
const SMALL: f32 = 11.0;

/// Umgebung eines Bilds
pub struct Frame {
    /// Laufende Zeit in Sekunden (für Wetter und Glühen)
    pub time: f32,
    pub levels: [f32; BANDS],
}

// ---- Zeichen ------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Note,
    Timer,
    Tomato,
    Calc,
    Sun,
    Calendar,
    Next,
    Previous,
    Back,
    Forward,
    Speaker,
    Muted,
    Plus,
    Minus,
    Left,
    Right,
    Erase,
    Copy,
    Check,
    Close,
    Hammer,
    /// Energie: Sperren, Standby, Neu starten, Ausschalten (gleich in Leiste, Kontrollzentrum,
    /// Startmenü und Sperrbildschirm)
    Lock,
    Moon,
    Restart,
    Power,
    /// Menüs von Dock, Desktop, Widgets und Leiste
    Pin,
    Pencil,
    Gear,
    Open,
    Image,
    Scissors,
    Trash,
    Info,
    FolderPlus,
    Paste,
    Eye,
}

type C = crate::canvas::Canvas;

/// [`glyph`] direkt auf eine Fläche ohne Canvas (Menü, Kontrollzentrum, Sperrbildschirm)
pub fn glyph_on(pm: &mut tiny_skia::Pixmap, g: Glyph, x: f32, y: f32, s: f32, col: Color) {
    let mut c = C { pm: std::mem::replace(pm, tiny_skia::Pixmap::new(1, 1).expect("Fläche")), k: 1.0 };
    glyph(&mut c, g, x, y, s, col);
    *pm = c.pm;
}

/// Linienzeichen um (x, y), gedacht für ein Raster von 16 px, mit `s` vergrößert
pub fn glyph(c: &mut C, g: Glyph, x: f32, y: f32, s: f32, col: Color) {
    let p = |dx: f32, dy: f32| (x + dx * s, y + dy * s);
    let w = 1.5 * s;
    let l = |c: &mut C, pts: &[(f32, f32)]| c.line(&pts.iter().map(|q| p(q.0, q.1)).collect::<Vec<_>>(), w, col);
    match g {
        Glyph::Note => {
            l(c, &[(-2.5, 4.5), (-2.5, -5.0), (5.0, -6.5), (5.0, 3.0)]);
            c.circle(x - 4.3 * s, y + 4.5 * s, 2.3 * s, col);
            c.circle(x + 3.2 * s, y + 3.0 * s, 2.3 * s, col);
        }
        Glyph::Timer => {
            c.arc(x, y + s, 5.6 * s, 0.0, 1.0, w, col);
            l(c, &[(0.0, 1.0), (0.0, -2.0)]);
            l(c, &[(-1.8, -7.0), (1.8, -7.0)]);
        }
        Glyph::Tomato => {
            c.arc(x, y + 1.2 * s, 5.4 * s, 0.0, 1.0, w, col);
            l(c, &[(-2.8, -5.2), (0.0, -3.0), (2.8, -5.2)]);
            l(c, &[(0.0, -3.0), (0.0, -6.8)]);
        }
        Glyph::Calc => {
            c.outline(Rect::new(x - 5.5 * s, y - 7.0 * s, 11.0 * s, 14.0 * s), 2.5 * s, w, col);
            l(c, &[(-2.5, -3.6), (2.5, -3.6)]);
            for (dx, dy) in [(-2.4, 0.4), (0.0, 0.4), (2.4, 0.4), (-2.4, 3.4), (0.0, 3.4), (2.4, 3.4)] {
                c.circle(x + dx * s, y + dy * s, 0.8 * s, col);
            }
        }
        Glyph::Sun => {
            c.arc(x, y, 3.2 * s, 0.0, 1.0, w, col);
            for i in 0..8 {
                let (sn, cs) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                l(c, &[(cs * 5.6, sn * 5.6), (cs * 7.0, sn * 7.0)]);
            }
        }
        Glyph::Calendar => {
            c.outline(Rect::new(x - 6.5 * s, y - 5.5 * s, 13.0 * s, 12.0 * s), 2.5 * s, w, col);
            l(c, &[(-6.0, -1.6), (6.0, -1.6)]);
            l(c, &[(-3.0, -7.0), (-3.0, -4.8)]);
            l(c, &[(3.0, -7.0), (3.0, -4.8)]);
        }
        Glyph::Next | Glyph::Previous => {
            let d = if g == Glyph::Next { 1.0 } else { -1.0 };
            let tri = [p(-5.0 * d, -4.6), p(2.6 * d, 0.0), p(-5.0 * d, 4.6)];
            c.solid(&tri, 1.4 * s, col);
            l(c, &[(5.2 * d, -4.6), (5.2 * d, 4.6)]);
        }
        Glyph::Back | Glyph::Forward => {
            // Bogenpfeil mit „10“: Der Bogen endet oben in einer Spitze in Laufrichtung
            let d = if g == Glyph::Forward { 1.0 } else { -1.0 };
            let (from, to) = if d > 0.0 { (0.2, 1.0) } else { (0.0, 0.8) };
            c.arc(x, y, 8.0 * s, from, to, w, col);
            c.line(&[p(-1.4 * d, -10.8), p(1.6 * d, -8.0), p(-1.4 * d, -5.2)], w, col);
            c.center("10", 7.5 * s, SemiBold, x, y + 0.5 * s, col);
        }
        Glyph::Speaker | Glyph::Muted => {
            let body = [p(-7.0, -2.2), p(-4.2, -2.2), p(-0.6, -5.4), p(-0.6, 5.4), p(-4.2, 2.2), p(-7.0, 2.2)];
            c.solid(&body, 1.0 * s, col);
            if g == Glyph::Speaker {
                l(c, &[(2.2, -2.4), (3.1, 0.0), (2.2, 2.4)]);
                l(c, &[(4.6, -4.8), (6.4, 0.0), (4.6, 4.8)]);
            } else {
                l(c, &[(2.6, -2.4), (7.0, 2.4)]);
                l(c, &[(7.0, -2.4), (2.6, 2.4)]);
            }
        }
        Glyph::Plus => {
            l(c, &[(-5.0, 0.0), (5.0, 0.0)]);
            l(c, &[(0.0, -5.0), (0.0, 5.0)]);
        }
        Glyph::Minus => l(c, &[(-5.0, 0.0), (5.0, 0.0)]),
        Glyph::Left => l(c, &[(2.0, -4.5), (-2.5, 0.0), (2.0, 4.5)]),
        Glyph::Right => l(c, &[(-2.0, -4.5), (2.5, 0.0), (-2.0, 4.5)]),
        Glyph::Erase => {
            l(c, &[(-7.5, 0.0), (-3.5, -5.0), (6.5, -5.0), (6.5, 5.0), (-3.5, 5.0), (-7.5, 0.0)]);
            l(c, &[(-0.8, -2.0), (3.2, 2.0)]);
            l(c, &[(3.2, -2.0), (-0.8, 2.0)]);
        }
        Glyph::Copy => {
            c.outline(Rect::new(x - 5.5 * s, y - 2.5 * s, 8.5 * s, 8.5 * s), 2.0 * s, w, col);
            l(c, &[(-2.0, -5.5), (4.0, -5.5), (5.5, -4.0), (5.5, 2.0)]);
        }
        Glyph::Hammer => {
            let head = [p(-5.6, -1.6), p(-1.2, -6.0), p(2.2, -5.4), p(3.6, -2.4), p(0.4, 0.8), p(-1.4, -1.0), p(-3.6, 0.6)];
            c.solid(&head, 1.0 * s, col);
            c.line(&[p(0.6, -1.4), p(6.0, 5.6)], 2.4 * s, col);
        }
        Glyph::Lock => {
            c.outline(Rect::new(x - 5.5 * s, y - 1.0 * s, 11.0 * s, 8.0 * s), 2.2 * s, w, col);
            l(c, &[(-3.2, -1.0), (-3.2, -3.4)]);
            l(c, &[(3.2, -1.0), (3.2, -3.4)]);
            c.arc(x, y - 3.4 * s, 3.2 * s, -0.25, 0.25, w, col);
        }
        Glyph::Moon => {
            // Sichel: Teil des großen Kreises außerhalb eines versetzten kleineren Kreises,
            // als ein geschlossener Linienzug (außen lang herum, innen zurück)
            let (r1, r2, ox, oy) = (6.2_f32, 5.0_f32, 3.2_f32, -2.6_f32);
            let tau = std::f32::consts::TAU;
            let mut pts: Vec<(f32, f32)> = Vec::new();
            for i in 0..=96 {
                let a = i as f32 / 96.0 * tau;
                let (px, py) = (a.cos() * r1, a.sin() * r1);
                if (px - ox).hypot(py - oy) >= r2 {
                    pts.push((px, py));
                }
            }
            // Punkte so drehen, dass der Bogen am Schnittpunkt beginnt
            if let Some(k) = (1..pts.len()).find(|&k| {
                let (a, b) = (pts[k - 1], pts[k]);
                (a.0 - b.0).hypot(a.1 - b.1) > r1 * 0.3
            }) {
                pts.rotate_left(k);
            }
            let (first, last) = (pts[0], pts[pts.len() - 1]);
            let ang = |q: (f32, f32)| (q.1 - oy).atan2(q.0 - ox);
            let (a0, a1) = (ang(last), ang(first));
            // innen kurz herum zurück zum Anfang (durch das Innere des großen Kreises)
            let mid = |a: f32| ((ox + a.cos() * r2).hypot(oy + a.sin() * r2)) < r1;
            let mut span = a1 - a0;
            if !mid(a0 + span / 2.0) {
                span = if span > 0.0 { span - tau } else { span + tau };
            }
            for i in 1..=24 {
                let a = a0 + span * i as f32 / 24.0;
                pts.push((ox + a.cos() * r2, oy + a.sin() * r2));
            }
            let pts: Vec<(f32, f32)> = pts.iter().map(|q| p(q.0, q.1)).collect();
            c.line(&pts, w, col);
        }
        Glyph::Restart => {
            c.arc(x, y, 5.8 * s, 0.12, 0.95, w, col);
            // Pfeilspitze am Ende des Bogens (oben, leicht links)
            l(c, &[(-1.6, -8.4), (0.4, -5.8), (-2.6, -4.4)]);
        }
        Glyph::Power => {
            c.arc(x, y + 0.6 * s, 6.0 * s, 0.11, 0.89, w, col);
            l(c, &[(0.0, -7.0), (0.0, -0.8)]);
        }
        Glyph::Pin => {
            // Reißzwecke schräg: Kopf, Teller, Nadel
            l(c, &[(-1.0, -6.5), (5.5, 0.0)]);
            l(c, &[(0.5, -5.0), (-2.5, -0.5), (2.5, 4.5), (4.0, 1.5)]);
            l(c, &[(-2.5, -0.5), (-0.5, -2.5)]);
            l(c, &[(-0.5, 2.0), (-5.5, 7.0)]);
        }
        Glyph::Pencil => {
            l(c, &[(-5.5, 5.5), (-5.0, 2.5), (3.0, -5.5), (5.5, -3.0), (-2.5, 5.0), (-5.5, 5.5)]);
            l(c, &[(1.0, -3.5), (3.5, -1.0)]);
        }
        Glyph::Gear => {
            c.arc(x, y, 2.3 * s, 0.0, 1.0, w, col);
            c.arc(x, y, 5.0 * s, 0.0, 1.0, w, col);
            for i in 0..8 {
                let (sn, cs) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                l(c, &[(cs * 5.6, sn * 5.6), (cs * 7.0, sn * 7.0)]);
            }
        }
        Glyph::Open => {
            l(c, &[(-1.0, -5.5), (-5.5, -5.5), (-5.5, 5.5), (5.5, 5.5), (5.5, 1.0)]);
            l(c, &[(0.5, -6.0), (6.0, -6.0), (6.0, -0.5)]);
            l(c, &[(6.0, -6.0), (-0.5, 0.5)]);
        }
        Glyph::Image => {
            c.outline(Rect::new(x - 6.5 * s, y - 5.5 * s, 13.0 * s, 11.0 * s), 2.0 * s, w, col);
            l(c, &[(-4.5, 3.5), (-1.0, -0.5), (1.5, 2.0), (3.0, 0.5), (5.0, 2.5)]);
            c.circle(x + 2.5 * s, y - 2.5 * s, 1.1 * s, col);
        }
        Glyph::Scissors => {
            c.arc(x - 3.5 * s, y + 4.0 * s, 2.2 * s, 0.0, 1.0, w, col);
            c.arc(x + 3.5 * s, y + 4.0 * s, 2.2 * s, 0.0, 1.0, w, col);
            l(c, &[(-2.2, 2.3), (4.0, -6.5)]);
            l(c, &[(2.2, 2.3), (-4.0, -6.5)]);
        }
        Glyph::Trash => {
            l(c, &[(-6.0, -4.0), (6.0, -4.0)]);
            l(c, &[(-2.0, -4.0), (-2.0, -6.0), (2.0, -6.0), (2.0, -4.0)]);
            l(c, &[(-4.5, -4.0), (-3.8, 6.0), (3.8, 6.0), (4.5, -4.0)]);
            l(c, &[(-1.2, -1.0), (-1.2, 3.5)]);
            l(c, &[(1.2, -1.0), (1.2, 3.5)]);
        }
        Glyph::Info => {
            c.arc(x, y, 6.5 * s, 0.0, 1.0, w, col);
            l(c, &[(0.0, -0.5), (0.0, 3.5)]);
            c.circle(x, y - 3.3 * s, 1.0 * s, col);
        }
        Glyph::FolderPlus => {
            l(c, &[(-6.5, 5.5), (-6.5, -5.0), (-2.5, -5.0), (-1.0, -3.0), (6.5, -3.0), (6.5, 5.5), (-6.5, 5.5)]);
            l(c, &[(-2.5, 1.5), (2.5, 1.5)]);
            l(c, &[(0.0, -1.0), (0.0, 4.0)]);
        }
        Glyph::Paste => {
            c.outline(Rect::new(x - 5.0 * s, y - 5.5 * s, 10.0 * s, 12.0 * s), 2.0 * s, w, col);
            c.outline(Rect::new(x - 2.5 * s, y - 7.0 * s, 5.0 * s, 3.0 * s), 1.0 * s, w, col);
            l(c, &[(-2.5, 0.5), (2.5, 0.5)]);
            l(c, &[(-2.5, 3.0), (1.0, 3.0)]);
        }
        Glyph::Eye => {
            let n = 16;
            let top: Vec<(f32, f32)> = (0..=n)
                .map(|i| {
                    let t = i as f32 / n as f32 * 2.0 - 1.0;
                    (t * 7.0, -(1.0 - t * t) * 4.5)
                })
                .collect();
            let bottom: Vec<(f32, f32)> = top.iter().map(|q| (q.0, -q.1)).collect();
            l(c, &top);
            l(c, &bottom);
            c.arc(x, y, 2.2 * s, 0.0, 1.0, w, col);
        }
        Glyph::Check => l(c, &[(-5.0, 0.5), (-1.5, 4.0), (5.0, -3.5)]),
        Glyph::Close => {
            l(c, &[(-4.0, -4.0), (4.0, 4.0)]);
            l(c, &[(4.0, -4.0), (-4.0, 4.0)]);
        }
    }
}

/// Wiedergabeknopf: `p` = 0 Dreieck (abspielen), 1 zwei Balken (Pause); dazwischen fließen beide
/// Hälften ineinander.
pub fn play_shape(c: &mut C, x: f32, y: f32, s: f32, p: f32, col: Color) {
    let m = |a: (f32, f32), b: (f32, f32)| (x + (a.0 + (b.0 - a.0) * p) * s, y + (a.1 + (b.1 - a.1) * p) * s);
    let left = [((-4.0, -6.5), (-5.0, -6.0)), ((1.4, -3.4), (-1.4, -6.0)), ((1.4, 3.4), (-1.4, 6.0)), ((-4.0, 6.5), (-5.0, 6.0))];
    let right = [((1.0, -3.6), (1.4, -6.0)), ((7.0, 0.0), (5.0, -6.0)), ((7.0, 0.0), (5.0, 6.0)), ((1.0, 3.6), (1.4, 6.0))];
    for half in [left, right] {
        c.solid(&half.map(|(a, b)| m(a, b)), 1.2 * s, col);
    }
}

/// Zufall: zwei Wege, die sich kreuzen
fn shuffle_shape(c: &mut C, x: f32, y: f32, s: f32, col: Color) {
    for d in [1.0, -1.0] {
        let path: Vec<(f32, f32)> = (0..=12)
            .map(|i| {
                let t = i as f32 / 12.0;
                let bend = t * t * (3.0 - 2.0 * t);
                (x + (-7.0 + 13.6 * t) * s, y + d * (4.0 - 8.0 * bend) * s)
            })
            .collect();
        c.line(&path, 1.6 * s, col);
        let p = |a: f32, b: f32| (x + a * s, y + (b - 4.0 * d) * s);
        c.line(&[p(4.6, -2.3), p(7.0, 0.0), p(4.6, 2.3)], 1.6 * s, col);
    }
}

/// Wiederholen: Schleife aus zwei Pfeilen, um `turn` Umdrehungen gedreht, `one` blendet die 1 ein
fn repeat_shape(c: &mut C, x: f32, y: f32, s: f32, turn: f32, one: f32, col: Color) {
    for half in [0.0, 0.5] {
        let (sn, cs) = ((turn + half) * std::f32::consts::TAU).sin_cos();
        let p = |(a, b): (f32, f32)| (x + (a * cs - b * sn) * s, y + (a * sn + b * cs) * s);
        let mut path = vec![(-7.2, 0.4), (-7.2, -2.2)];
        path.extend((1..=6).map(|i| {
            let (sn, cs) = (i as f32 / 6.0 * std::f32::consts::FRAC_PI_2).sin_cos();
            (-4.0 - 3.2 * cs, -2.2 - 3.2 * sn)
        }));
        path.push((6.6, -5.4));
        c.line(&path.into_iter().map(p).collect::<Vec<_>>(), 1.6 * s, col);
        c.line(&[p((4.4, -7.8)), p((6.9, -5.4)), p((4.4, -3.0))], 1.6 * s, col);
    }
    // Eigene Striche statt Schrift: So klein sitzt die Ziffer sonst nicht mittig zwischen den Pfeilen
    let p = |a: f32, b: f32| (x + a * s, y + b * s);
    c.line(&[p(-1.3, -1.3), p(0.5, -2.3), p(0.5, 2.3)], 1.4 * s, fade(col, one));
}

/// Tanzende Balken; `v` sind echte Pegel, still liegen sie als Punkte
/// Pegel ohne Bewegung: ein stehendes Muster, solange etwas spielt
pub fn still_levels(live: &Live) -> [f32; BANDS] {
    if live.track.as_ref().is_some_and(|t| t.playing) {
        [0.35, 0.8, 0.55, 1.0, 0.45]
    } else {
        [0.0; BANDS]
    }
}

pub fn bars(c: &mut C, x: f32, cy: f32, w: f32, h: f32, v: &[f32; BANDS], a: Color, b: Color) {
    let gap = w / (BANDS as f32 * 1.7 - 0.7) * 0.7;
    let bw = (w - gap * (BANDS as f32 - 1.0)) / BANDS as f32;
    for (i, l) in v.iter().enumerate() {
        let bh = bw + (h - bw) * l.clamp(0.0, 1.0);
        c.rrect(Rect::new(x + i as f32 * (bw + gap), cy - bh / 2.0, bw, bh), bw / 2.0, mix(a, b, i as f32 / (BANDS as f32 - 1.0)));
    }
}

/// Wetterbild um (x, y) mit Halbmesser `r`; `t` bewegt Strahlen, Wolken, Tropfen und Flocken
pub fn sky(c: &mut C, k: Sky, day: bool, x: f32, y: f32, r: f32, t: f32) {
    let th = tokens();
    let sun = th.color("warning");
    let cloud = th.color("text-primary");
    let rain = th.color("info");
    let sunny = |c: &mut C, x: f32, y: f32, r: f32| {
        if day {
            c.circle(x, y, r * 0.92, fade(sun, 0.16));
            c.circle(x, y, r * 0.52, sun);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4 + t * 0.35;
                let (s, cs) = a.sin_cos();
                let e = 0.92 + 0.06 * (t * 2.0 + i as f32).sin();
                c.line(&[(x + cs * r * 0.72, y + s * r * 0.72), (x + cs * r * e, y + s * r * e)], r * 0.1, sun);
            }
        } else {
            // Mondsichel: Bogen außen, flacherer Bogen innen zurück
            let pts: Vec<_> = (0..=24)
                .map(|i| {
                    let a = (-60.0 + 240.0 * i as f32 / 24.0f32).to_radians();
                    (x + a.cos() * r * 0.66, y + a.sin() * r * 0.66)
                })
                .chain((0..=24).map(|i| {
                    let a = (180.0 - 240.0 * i as f32 / 24.0f32).to_radians();
                    (x + r * 0.24 + a.cos() * r * 0.54, y - r * 0.2 + a.sin() * r * 0.5)
                }))
                .collect();
            c.solid(&pts, 0.0, mix(sun, cloud, 0.45));
        }
    };
    let puff = |c: &mut C, x: f32, y: f32, r: f32, col: Color| {
        c.circle(x - r * 0.46, y + r * 0.10, r * 0.32, col);
        c.circle(x - r * 0.06, y - r * 0.14, r * 0.44, col);
        c.circle(x + r * 0.42, y + r * 0.06, r * 0.36, col);
        c.rrect(Rect::new(x - r * 0.78, y + r * 0.02, r * 1.56, r * 0.40), r * 0.2, col);
    };
    let drift = (t * 0.8).sin() * r * 0.05;
    let fall = |i: i32, speed: f32| ((t * speed + i as f32 * 0.37).fract(), (i as f32 - 1.0) * r * 0.42);
    match k {
        Sky::Clear => sunny(c, x, y, r),
        Sky::Partly => {
            sunny(c, x + r * 0.3, y - r * 0.28, r * 0.72);
            puff(c, x - r * 0.12 + drift, y + r * 0.28, r * 0.84, cloud);
        }
        Sky::Cloudy => {
            puff(c, x + r * 0.26 - drift, y - r * 0.22, r * 0.68, mix(cloud, th.color("background"), 0.45));
            puff(c, x - r * 0.1 + drift, y + r * 0.14, r * 0.88, cloud);
        }
        Sky::Fog => {
            puff(c, x, y - r * 0.3, r * 0.8, cloud);
            for i in 0..3 {
                let s = (t * 0.9 + i as f32 * 1.7).sin() * r * 0.1;
                let yy = y + r * (0.32 + 0.24 * i as f32);
                c.line(&[(x - r * 0.6 + s, yy), (x + r * 0.6 + s, yy)], r * 0.09, fade(cloud, 0.75 - 0.2 * i as f32));
            }
        }
        Sky::Rain | Sky::Storm => {
            for i in 0..3 {
                let (f, dx) = fall(i, 1.5);
                let yy = y + r * (0.18 + 0.72 * f);
                c.line(&[(x + dx, yy), (x + dx - r * 0.07, yy + r * 0.2)], r * 0.1, fade(rain, smooth(0.0, 0.15, f) * smooth(1.0, 0.7, f)));
            }
            puff(c, x, y - r * 0.22, r * 0.86, if k == Sky::Storm { mix(cloud, th.color("background"), 0.35) } else { cloud });
            if k == Sky::Storm {
                let on = if (t * 0.9).fract() < 0.12 && t > 0.0 { 0.45 } else { 1.0 };
                let b = [(0.12, 0.0), (-0.2, 0.46), (0.02, 0.46), (-0.08, 0.9), (0.28, 0.34), (0.06, 0.34), (0.26, 0.0)];
                c.solid(&b.map(|q| (x + q.0 * r, y + q.1 * r)), 0.0, fade(sun, on));
            }
        }
        Sky::Snow => {
            for i in 0..3 {
                let (f, dx) = fall(i, 0.55);
                let sway = (t * 2.0 + i as f32 * 2.0).sin() * r * 0.06;
                c.circle(x + dx + sway, y + r * (0.24 + 0.72 * f), r * 0.09, fade(cloud, smooth(0.0, 0.15, f) * smooth(1.0, 0.75, f)));
            }
            puff(c, x, y - r * 0.22, r * 0.86, cloud);
        }
    }
}

// ---- Seiten -------------------------------------------------------------------------------------

pub fn draw(ui: &mut Ui<Hit>, p: Page, r: Rect, live: &Live, f: &Frame) {
    match p {
        Page::Media => media(ui, r, live, f),
        Page::Timer => timer(ui, r, live, f),
        Page::Pomodoro => pomodoro(ui, r, live),
        Page::Calc => calculator(ui, r, live),
        Page::Weather => weather(ui, r, live, f),
        Page::Agenda => agenda(ui, r, live),
    }
}

/// Leere Seite: Zeichen, Satz und wahlweise ein Knopf
fn empty(ui: &mut Ui<Hit>, r: Rect, g: Glyph, title: &str, sub: &str, action: Option<(&str, Hit)>) {
    let up = if action.is_some() { 20.0 } else { 0.0 };
    let y = r.cy() - 26.0 - up;
    glyph(ui.c, g, r.cx(), y, 1.7, faint());
    ui.c.center(title, 15.0, SemiBold, r.cx(), y + 34.0, ink());
    let sub = ui.c.ellipsize(sub, BODY, Medium, r.w);
    ui.c.center(&sub, BODY, Medium, r.cx(), y + 54.0, faint());
    if let Some((label, h)) = action {
        let w = ui.c.width(label, BODY, SemiBold) + 32.0;
        ui.pill(Rect::new(r.cx() - w / 2.0, y + 72.0, w, 30.0), label, h, true);
    }
}

/// Farben des laufenden Lieds (Akzent ohne Cover)
pub fn track_colors(live: &Live) -> (Color, Color) {
    match live.track.as_ref().and_then(|t| t.cover.as_ref()) {
        Some(c) => (rgb(c.colors[0]), rgb(c.colors[1])),
        None => (accent(), tokens().color("info")),
    }
}

/// Cover mit Umblättern: das alte klappt schmal zusammen, das neue klappt auf
pub fn cover(ui: &mut Ui<Hit>, key: &'static str, r: Rect, radius: f32, live: &Live) {
    let Some(t) = &live.track else { return };
    let id = t.cover.as_ref().map(|c| c.url.clone()).unwrap_or_default();
    let (_, _, p) = ui.fx.roll(key, &id, tokens().motion.slow * 3 / 2);
    let show = if p < 0.5 { live.last_cover.as_ref() } else { t.cover.as_ref() };
    let fold = if p >= 1.0 { 1.0 } else { (p * std::f32::consts::PI).cos().abs() };
    let q = Rect::new(r.cx() - r.w * fold / 2.0, r.y, r.w * fold, r.h);
    match show {
        Some(cv) if fold > 0.999 => ui.c.image(&cv.image, r, radius, 1.0),
        Some(cv) => ui.c.image_squeezed(&cv.image, q, radius, 1.0),
        None => {
            let (a, _) = track_colors(live);
            ui.c.rrect(q, radius, fade(a, 0.22));
            if fold > 0.6 {
                glyph(ui.c, Glyph::Note, r.cx(), r.cy(), r.h / 34.0, a);
            }
        }
    }
}

/// Breite des Covers zur Höhe `h`: quadratisch, bei Videos bis 16:9
pub fn cover_width(live: &Live, h: f32) -> f32 {
    live.track
        .as_ref()
        .and_then(|t| t.cover.as_ref())
        .map_or(h, |c| (h * c.image.width() as f32 / c.image.height() as f32).clamp(h, h * 16.0 / 9.0))
}

fn media(ui: &mut Ui<Hit>, r: Rect, live: &Live, f: &Frame) {
    let Some(t) = &live.track else {
        return empty(ui, r, Glyph::Note, tr("Gerade läuft nichts"), tr("Starte Musik oder ein Video, dann erscheint es hier."), None);
    };
    let m = tokens().motion.clone();
    let (a, b) = track_colors(live);
    let ch = 76.0;
    let cw = ui.fx.glide("cover-w", cover_width(live, ch), m.slow, m.ease_out);
    cover(ui, "cover", Rect::new(r.x, r.y, cw, ch), 12.0, live);

    // Titel und Interpret schieben sich beim Wechsel nach oben
    let tx = r.x + cw + 14.0;
    let room = r.x + r.w - tx - 38.0;
    for (key, s, size, wt, y, col) in [
        ("title", &t.title, 15.0, SemiBold, 18.0, ink()),
        ("artist", &t.artist, BODY, Medium, 39.0, dim()),
        ("app", &t.app, SMALL, Medium, 60.0, faint()),
    ] {
        let (old, new, p) = ui.fx.roll(key, s, m.slow);
        if p < 1.0 {
            let s = ui.c.ellipsize(&old, size, wt, room);
            ui.c.text(&s, size, wt, tx, r.y + y - 10.0 * p, fade(col, 1.0 - p * 2.0));
        }
        let s = ui.c.ellipsize(&new, size, wt, room);
        ui.c.text(&s, size, wt, tx, r.y + y + 10.0 * (1.0 - p), fade(col, p));
    }
    bars(ui.c, r.x + r.w - 26.0, r.y + 18.0, 26.0, 20.0, &f.levels, a, b);

    // Stelle im Lied
    let y = r.y + ch + 18.0;
    let pos = live.seek.map_or(t.position(), |s| (s as f64 * t.length as f64) as i64);
    if t.length > 0 {
        ui.slider(Rect::new(r.x, y - 2.5, r.w, 5.0), pos as f32 / t.length as f32, Hit::Seek, a);
        ui.c.text(&clock_text(pos - 999), SMALL, Medium, r.x, y + 15.0, faint());
        ui.c.right(&format!("−{}", clock_text(t.length - pos)), SMALL, Medium, r.x + r.w, y + 15.0, faint());
    } else {
        ui.c.rrect(Rect::new(r.x, y - 2.5, r.w, 5.0), 2.5, fade(ink(), 0.16));
        ui.c.text(tr("Live"), SMALL, SemiBold, r.x, y + 15.0, a);
    }

    // Bedienung
    let (cx, cy) = (r.cx(), y + 32.0);
    let off = |ok: bool| if ok { ink() } else { tokens().color("text-disabled") };
    let playing = ui.fx.glide("playing", t.playing as u8 as f32, m.normal, m.ease_out);
    let (z, _) = ui.round(cx, cy, 19.0, Hit::PlayPause, Some(ink()));
    play_shape(ui.c, cx, cy, 1.05 * z, playing, tokens().color("surface-sunken"));
    for (dx, g, h, ok) in [
        (-94.0, Glyph::Previous, Hit::Previous, t.can_prev),
        (-48.0, Glyph::Back, Hit::Back, t.can_seek),
        (48.0, Glyph::Forward, Hit::Forward, t.can_seek),
        (94.0, Glyph::Next, Hit::Next, t.can_next),
    ] {
        let z = if ok { ui.round(cx + dx, cy, 16.0, h, None).0 } else { 1.0 };
        glyph(ui.c, g, cx + dx, cy, 1.1 * z, off(ok));
    }

    // Zufall und Wiederholen außen; was an ist, leuchtet in der Coverfarbe und hat einen Punkt
    let dx = (r.w / 2.0 - 30.0).min(138.0);
    let lit = |ui: &mut Ui<Hit>, x: f32, h: Hit, on: f32| {
        let z = ui.round(x, cy, 14.0, h, None).0;
        ui.c.circle(x, cy + 13.0, 1.5 * on, fade(a, on));
        (z, mix(dim(), a, on))
    };
    if let Some(on) = t.shuffle {
        let on = ui.fx.glide("shuffle", on as u8 as f32, m.normal, m.ease_out);
        let (z, col) = lit(ui, cx - dx, Hit::Shuffle, on);
        shuffle_shape(ui.c, cx - dx, cy, z, col);
    }
    if let Some(rep) = t.repeat {
        let on = ui.fx.glide("repeat", (rep != Repeat::Off) as u8 as f32, m.normal, m.ease_out);
        let one = ui.fx.glide("repeat-one", (rep == Repeat::One) as u8 as f32, m.normal, m.ease_out);
        // Jeder Wechsel dreht die Schleife eine halbe Runde weiter, beim Ausschalten zurück
        let turn = ui.fx.glide("repeat-turn", rep as u8 as f32 / 2.0, m.slow, m.ease_standard);
        let (z, col) = lit(ui, cx + dx, Hit::Repeat, on);
        repeat_shape(ui.c, cx + dx, cy, z, turn, one, col);
    }

    // Lautstärke der App
    let vy = r.y + r.h - 9.0;
    if let Some(v) = &t.volume {
        let mute = ui.round(r.x + 9.0, vy, 12.0, Hit::Mute, None).0;
        glyph(ui.c, if v.muted { Glyph::Muted } else { Glyph::Speaker }, r.x + 9.0, vy, mute, if v.muted { faint() } else { ink() });
        let track = Rect::new(r.x + 30.0, vy - 2.5, r.w - 78.0, 5.0);
        let shown = if v.muted { 0.0 } else { v.level };
        // Über 100 % warnt die Farbe, eine Marke zeigt die 100
        let col = if v.level > 1.005 { tokens().color("warning") } else { dim() };
        ui.slider(track, shown / v.max, Hit::Volume, col);
        if v.max > 1.0 {
            ui.c.rrect(Rect::new(track.x + track.w / v.max - 0.75, vy - 5.5, 1.5, 11.0), 0.75, fade(ink(), 0.35));
        }
        ui.c.right(&tf!("{} %", "{}%", (shown * 100.0).round()), SMALL, Medium, r.x + r.w, vy, dim());
    } else {
        ui.c.center(tr("Dieser Player gibt keine Lautstärke her."), SMALL, Medium, cx, vy, faint());
    }
}

/// Große Zeit, mittig, Ziffern rollen
fn big_time(ui: &mut Ui<Hit>, key: &'static str, s: &str, size: f32, cx: f32, cy: f32, col: Color) {
    let digit = ui.c.width("0", size, Light);
    let w: f32 = s.chars().map(|ch| if ch.is_ascii_digit() { digit } else { ui.c.width(&ch.to_string(), size, Light) }).sum();
    ui.rolling(key, s, size, Light, cx - w / 2.0, cy, col, false);
}

/// Drei gleich breite Pillen
fn buttons(ui: &mut Ui<Hit>, r: Rect, list: &[(&str, Hit, bool)]) {
    let w = (r.w - 8.0 * (list.len() as f32 - 1.0)) / list.len() as f32;
    for (i, (label, h, on)) in list.iter().enumerate() {
        ui.pill(Rect::new(r.x + i as f32 * (w + 8.0), r.y, w, r.h), label, *h, *on);
    }
}

fn progress(ui: &mut Ui<Hit>, r: Rect, p: f32, c: Color) {
    ui.c.rrect(r, r.h / 2.0, fade(ink(), 0.16));
    ui.c.rrect(Rect::new(r.x, r.y, (r.w * p).max(r.h), r.h), r.h / 2.0, c);
}

fn timer(ui: &mut Ui<Hit>, r: Rect, live: &Live, f: &Frame) {
    let t = &live.timers;
    let row = Rect::new(r.x, r.y + r.h - 32.0, r.w, 32.0);
    let mid = r.y + 34.0;
    if t.ringing {
        let pulse = 0.5 + 0.5 * (f.time * 6.0).sin();
        let c = mix(tokens().color("warning"), ink(), pulse * 0.5);
        let sway = (f.time * 26.0).sin() * 1.4 * smooth(0.35, 0.0, (f.time * 0.8).fract());
        glyph(ui.c, Glyph::Timer, r.cx() + sway, mid - 8.0, 2.0 + 0.12 * pulse, c);
        ui.c.center(tr("Die Zeit ist um"), 17.0, SemiBold, r.cx(), mid + 34.0, ink());
        return buttons(ui, row, &[(tr("Noch 1 Minute"), Hit::TimerAdd, false), (tr("Stopp"), Hit::TimerStop, true)]);
    }
    match &t.timer {
        Some(c) => {
            let now = now_ms();
            let col = if c.running() { ink() } else { faint() };
            big_time(ui, "timer", &clock_text(c.left(now)), 46.0, r.cx(), mid, col);
            progress(ui, Rect::new(r.x, mid + 42.0, r.w, 5.0), live.filled(c.progress(now)), if c.running() { accent() } else { faint() });
            let pause = if c.running() { tr("Pause") } else { pick("Weiter", "Continue") };
            buttons(
                ui,
                row,
                &[(tr("Stopp"), Hit::TimerStop, false), (tr("+1 Min."), Hit::TimerAdd, false), (pause, Hit::TimerPause, true)],
            );
        }
        None => {
            big_time(ui, "timer", &clock_text(t.minutes * 60_000), 46.0, r.cx(), mid, ink());
            for (dx, g, h) in [(-112.0, Glyph::Minus, Hit::Fewer), (112.0, Glyph::Plus, Hit::More)] {
                ui.c.circle(r.cx() + dx, mid, 17.0, fade(ink(), 0.10));
                let z = ui.round(r.cx() + dx, mid, 17.0, h, None).0;
                glyph(ui.c, g, r.cx() + dx, mid, z, ink());
            }
            let set = [1u16, 5, 10, 15, 30, 60];
            let w = (r.w - 5.0 * 6.0) / 6.0;
            for (i, m) in set.iter().enumerate() {
                let q = Rect::new(r.x + i as f32 * (w + 6.0), r.y + r.h - 72.0, w, 28.0);
                let on = t.minutes == *m as i64;
                ui.zone(q, Hit::Minutes(*m));
                let hv = ui.fx.hovered(Hit::Minutes(*m));
                ui.c.rrect(q.scaled(1.0 + 0.04 * hv), 14.0, if on { fade(accent(), 0.22) } else { fade(ink(), 0.07 + 0.08 * hv) });
                ui.c.center(&m.to_string(), BODY, SemiBold, q.cx(), q.cy(), if on { accent() } else { dim() });
            }
            ui.pill(row, tr("Timer starten"), Hit::TimerStart, true);
        }
    }
}

/// Farbe einer Pomodoro-Phase
pub fn phase_color(p: Phase) -> Color {
    tokens().color(if p == Phase::Focus { "danger" } else { "success" })
}

fn pomodoro(ui: &mut Ui<Hit>, r: Rect, live: &Live) {
    let t = &live.timers;
    let row = Rect::new(r.x, r.y + r.h - 32.0, r.w, 32.0);
    let Some(p) = &t.pomodoro else {
        let (fo, br, lo) = PLANS[t.plan];
        glyph(ui.c, Glyph::Tomato, r.x + 22.0, r.y + 24.0, 2.4, phase_color(Phase::Focus));
        ui.c.text(
            &tf!("{fo} Minuten Fokus, {br} Minuten Pause", "{fo} minutes focus, {br} minutes break"),
            15.0,
            SemiBold,
            r.x + 52.0,
            r.y + 14.0,
            ink(),
        );
        ui.c.text(
            &tf!("Nach {ROUNDS} Runden {lo} Minuten lange Pause", "After {ROUNDS} rounds, a {lo} minute long break"),
            BODY,
            Medium,
            r.x + 52.0,
            r.y + 36.0,
            dim(),
        );
        let w = (r.w - 16.0) / 3.0;
        for (i, (a, b, _)) in PLANS.iter().enumerate() {
            let h = Hit::Plan(i as u8);
            let q = Rect::new(r.x + i as f32 * (w + 8.0), r.y + r.h - 76.0, w, 30.0);
            ui.zone(q, h);
            let hv = ui.fx.hovered(h);
            let on = i == t.plan;
            ui.c.rrect(q.scaled(1.0 + 0.03 * hv), 15.0, if on { fade(accent(), 0.22) } else { fade(ink(), 0.07 + 0.08 * hv) });
            ui.c.center(&format!("{a} / {b}"), BODY, SemiBold, q.cx(), q.cy(), if on { accent() } else { dim() });
        }
        return ui.pill(row, tr("Runde starten"), Hit::PomoStart, true);
    };
    let now = now_ms();
    let run = p.count.running();
    let col = phase_color(p.phase);
    ui.c.text(p.phase.name(), 15.0, SemiBold, r.x, r.y + 10.0, col);
    // Runden als Punkte, die laufende füllt sich
    for i in 0..ROUNDS {
        let x = r.x + r.w - 8.0 - (ROUNDS - 1 - i) as f32 * 20.0;
        let done = i + 1 < p.round || (i + 1 == p.round && p.phase != Phase::Focus);
        ui.c.circle(x, r.y + 10.0, 5.5, fade(ink(), 0.16));
        if done {
            ui.c.circle(x, r.y + 10.0, 5.5, phase_color(Phase::Focus));
        } else if i + 1 == p.round {
            ui.c.arc(x, r.y + 10.0, 4.5, 0.0, p.count.progress(now), 2.0, phase_color(Phase::Focus));
        }
    }
    big_time(ui, "pomodoro", &clock_text(p.count.left(now)), 46.0, r.cx(), r.y + 50.0, if run { ink() } else { faint() });
    progress(ui, Rect::new(r.x, r.y + 88.0, r.w, 5.0), live.filled(p.count.progress(now)), if run { col } else { faint() });
    let pause = if run { tr("Pause") } else { pick("Weiter", "Continue") };
    buttons(
        ui,
        row,
        &[(pick("Beenden", "Stop"), Hit::PomoStop, false), (tr("Überspringen"), Hit::PomoSkip, false), (pause, Hit::PomoPause, true)],
    );
}

const KEYS: [[char; 4]; 5] = [['c', '(', ')', '÷'], ['7', '8', '9', '×'], ['4', '5', '6', '−'], ['1', '2', '3', '+'], ['0', ',', '%', '=']];
const MATH: [[(char, &str); 6]; 2] = [
    [('²', "x²"), ('^', "xʸ"), ('√', "√"), ('∛', "³√"), (calc::INVERSE, "1/x"), ('!', "n!")],
    [(calc::SIN, "sin"), (calc::COS, "cos"), (calc::TAN, "tan"), (calc::LN, "ln"), (calc::LOG, "log"), ('π', "π")],
];
const MATH_KEY: f32 = 28.0;
/// So viel höher wird der Rechner mit ausgeklapptem Mathe-Teil
pub const MATH_H: f32 = MATH.len() as f32 * (MATH_KEY + 6.0);

/// 0…1: wie weit der Mathe-Teil gerade offen ist
pub fn math_open(fx: &mut Fx<Hit>, live: &Live) -> f32 {
    let m = &tokens().motion;
    fx.glide("math", live.math as u8 as f32, m.slow, m.ease_standard)
}

/// Lange Zahl auf höchstens drei Zeilen in Dreiergruppen; `None`, wenn sie auch so nicht passt
fn number_lines(c: &C, s: &str, room: f32) -> Option<(f32, Vec<String>)> {
    let (sign, digits) = s.strip_prefix('−').map_or(("", s), |d| ("−", d));
    if digits.len() < 16 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let first = (digits.len() - 1) % 3 + 1;
    let mut groups = vec![format!("{sign}{}", &digits[..first])];
    groups.extend(digits.as_bytes()[first..].chunks(3).map(|g| g.iter().map(|b| *b as char).collect()));
    for (size, most) in [(20.0, 1), (16.0, 2), (12.5, 3)] {
        let mut lines: Vec<String> = Vec::new();
        for g in &groups {
            match lines.last_mut() {
                Some(l) if c.width(&format!("{l}\u{2009}{g}"), size, Medium) <= room => *l = format!("{l}\u{2009}{g}"),
                _ => lines.push(g.clone()),
            }
        }
        if lines.len() <= most {
            return Some((size, lines));
        }
    }
    None
}

/// Kleiner Schalter in der Anzeige des Rechners; liefert seine rechte Kante
fn chip(ui: &mut Ui<Hit>, x: f32, cy: f32, label: &str, arrow: Option<f32>, h: Hit, a: f32) -> f32 {
    let w = ui.c.width(label, SMALL, SemiBold) + if arrow.is_some() { 30.0 } else { 18.0 };
    let r = Rect::new(x, cy - 10.0, w, 20.0);
    if a > 0.5 {
        ui.zone(r, h);
    }
    let (hv, pr) = (ui.fx.hovered(h), ui.fx.press(h));
    let on = arrow.unwrap_or(0.0);
    let col = mix(mix(dim(), ink(), hv), accent(), on);
    let q = r.scaled(1.0 - 0.06 * pr);
    ui.c.rrect(q, q.h / 2.0, fade(mix(ink(), accent(), on), (0.07 + 0.07 * hv + 0.06 * on) * a));
    ui.c.text(label, SMALL, SemiBold, x + 9.0, cy, fade(col, a));
    if let Some(p) = arrow {
        // Pfeil klappt mit: ausgeklappt zeigt er nach oben
        let (ax, d) = (x + w - 13.0, 2.0 - 4.0 * p);
        ui.c.line(&[(ax - 3.5, cy - d), (ax, cy + d), (ax + 3.5, cy - d)], 1.5, fade(col, a));
    }
    x + w
}

fn calculator(ui: &mut Ui<Hit>, r: Rect, live: &Live) {
    let c = &live.calc;
    let t = tokens();
    let open = math_open(ui.fx, live);
    // Anzeige: oben die Rechnung bzw. das Zwischenergebnis, unten groß die Eingabe
    let mut left = chip(ui, r.x, r.y + 9.0, tr("Mathe"), Some(open), Hit::Math, 1.0);
    if open > 0.0 {
        left = left.max(chip(ui, left + 6.0, r.y + 9.0, if c.rad { tr("Rad") } else { tr("Grad") }, None, Hit::Angle, open));
    }
    let x1 = r.x + r.w - 34.0;
    let space = x1 - left - 8.0;
    let small = if c.error {
        tr("Das geht so nicht").into()
    } else if let Some(v) = c.preview() {
        let s = format!("= {}", calc::pretty(&v.text()));
        if ui.c.width(&s, BODY, Medium) > space {
            format!("≈ {}", calc::pretty(&v.short()))
        } else {
            s
        }
    } else {
        calc::pretty(&c.last)
    };
    let col = if c.error { t.color("danger") } else { faint() };
    let small = ui.c.ellipsize(&small, BODY, Medium, space);
    ui.c.right(&small, BODY, Medium, x1, r.y + 9.0, col);
    let room = r.w - 74.0;
    let lines = number_lines(ui.c, &c.expr, room);
    if let Some((size, lines)) = lines.filter(|_| c.done) {
        let step = size + 2.0;
        for (i, l) in lines.iter().enumerate() {
            let y = r.y + 40.0 + (i as f32 - (lines.len() as f32 - 1.0) / 2.0) * step;
            ui.c.right(l, size, Medium, x1, y, ink());
        }
    } else {
        let mut main = if c.expr.is_empty() { "0".to_string() } else { calc::pretty(&c.expr) };
        if c.done && ui.c.width(&main, 15.0, Light) > room {
            // Selbst auf drei Zeilen zu lang: gerundet zeigen, kopiert werden alle Stellen
            main = calc::eval(&c.expr, c.rad).map_or(main, |v| format!("≈ {}", calc::pretty(&v.short())));
        }
        let mut size = 30.0;
        while size > 15.0 && ui.c.width(&main, size, Light) > room {
            size -= 1.0;
        }
        // Zu lang: das Ende zählt
        let mut tail: Vec<char> = main.chars().collect();
        while tail.len() > 1 && ui.c.width(&tail.iter().collect::<String>(), size, Light) > room {
            tail.remove(0);
        }
        let shown: String = tail.into_iter().collect();
        ui.c.right(&shown, size, Light, x1, r.y + 38.0, if c.expr.is_empty() { faint() } else { ink() });
    }
    if c.done {
        let copied = live.copied.is_some_and(|t| t.elapsed().as_secs() < 2);
        let z = ui.round(r.x + 13.0, r.y + 40.0, 14.0, Hit::Copy, None).0;
        glyph(ui.c, if copied { Glyph::Check } else { Glyph::Copy }, r.x + 13.0, r.y + 40.0, z, if copied { accent() } else { dim() });
    }
    let z = ui.round(r.x + r.w - 12.0, r.y + 38.0, 14.0, Hit::Key('<'), None).0;
    glyph(ui.c, Glyph::Erase, r.x + r.w - 12.0, r.y + 38.0, z, dim());

    let gap = 6.0;
    let key = |ui: &mut Ui<Hit>, q: Rect, k: char, label: &str, size: f32, a: f32| {
        let hit = Hit::Key(k);
        if a > 0.5 {
            ui.zone(q, hit);
        }
        let (hv, pr) = (ui.fx.hovered(hit), ui.fx.press(hit));
        let q = q.scaled(1.0 + 0.03 * hv - 0.07 * pr);
        let (bg, fg) = match k {
            '=' => (mix(accent(), t.color("accent-hover"), hv), t.color("text-on-accent")),
            '÷' | '×' | '−' | '+' => (fade(accent(), 0.16 + 0.12 * hv), accent()),
            '0'..='9' | ',' => (fade(ink(), 0.10 + 0.09 * hv), ink()),
            _ => (fade(ink(), 0.05 + 0.08 * hv), dim()),
        };
        ui.c.rrect(q, q.h / 2.0, fade(bg, a));
        ui.c.center(label, size, SemiBold, q.cx(), q.cy(), fade(fg, a));
    };
    let top = r.y + 64.0;
    if open > 0.0 {
        // Der Mathe-Teil schiebt die Ziffern nach unten, jede Reihe kommt etwas später
        let w = (r.w - 5.0 * gap) / 6.0;
        for (j, line) in MATH.iter().enumerate() {
            let a = smooth(0.15 + 0.3 * j as f32, 0.6 + 0.4 * j as f32, open);
            for (i, (k, label)) in line.iter().enumerate() {
                let y = top + j as f32 * (MATH_KEY + gap) * open;
                key(ui, Rect::new(r.x + i as f32 * (w + gap), y, w, MATH_KEY), *k, label, 13.0, a);
            }
        }
    }
    let top = top + MATH_H * open;
    let (w, h) = ((r.w - 3.0 * gap) / 4.0, (Page::Calc.height() - 64.0 - 4.0 * gap) / 5.0);
    for (j, line) in KEYS.iter().enumerate() {
        for (i, k) in line.iter().enumerate() {
            let q = Rect::new(r.x + i as f32 * (w + gap), top + j as f32 * (h + gap), w, h);
            let label = if *k == 'c' { "C".into() } else { k.to_string() };
            key(ui, q, *k, &label, 15.0, 1.0);
        }
    }
}

fn weather(ui: &mut Ui<Hit>, r: Rect, live: &Live, f: &Frame) {
    let slow = live.slow();
    if !slow.place {
        let sub = tr("Nocta fragt erst nach dem Wetter, wenn du einen Ort einträgst.");
        return empty(ui, r, Glyph::Sun, tr("Noch kein Ort"), sub, Some((tr("Ort wählen"), Hit::Setup)));
    }
    let Some(w) = &slow.weather else {
        return empty(ui, r, Glyph::Sun, tr("Kein Wetter"), tr("Open-Meteo ist gerade nicht erreichbar."), None);
    };
    let (s, name) = describe(w.code);
    sky(ui.c, s, w.day, r.x + 38.0, r.y + 36.0, 34.0, f.time);
    let temp = degrees(w.temp);
    ui.c.text(&temp, 44.0, Light, r.x + 82.0, r.y + 34.0, ink());
    let tx = r.x + 82.0 + ui.c.width(&temp, 44.0, Light).max(70.0) + 12.0;
    let room = r.x + r.w - tx;
    for (s, size, wt, y, c) in [
        (w.place.clone(), 15.0, SemiBold, 12.0, ink()),
        (name.to_string(), BODY, Medium, 33.0, dim()),
        (tf!("Gefühlt {}, Wind {} km/h", "Feels like {}, wind {} km/h", degrees(w.feels), w.wind.round()), SMALL, Medium, 53.0, faint()),
    ] {
        let s = ui.c.ellipsize(&s, size, wt, room);
        ui.c.text(&s, size, wt, tx, r.y + y, c);
    }
    let y = r.y + 84.0;
    ui.c.rrect(Rect::new(r.x, y - 4.0, r.w, 1.0), 0.0, tokens().color("divider"));
    let n = w.days.len().clamp(1, 5) as f32;
    let cell = r.w / n;
    for (i, d) in w.days.iter().take(5).enumerate() {
        let cx = r.x + cell * (i as f32 + 0.5);
        let label = if i == 0 { tr("Heute") } else { &d.name };
        ui.c.center(label, SMALL, SemiBold, cx, y + 10.0, if i == 0 { ink() } else { dim() });
        sky(ui.c, describe(d.code).0, true, cx, y + 34.0, 12.0, 0.0);
        let (hi, lo) = (degrees(d.max), degrees(d.min));
        let (a, b) = (ui.c.width(&hi, BODY, SemiBold), ui.c.width(&lo, BODY, Medium));
        let x = cx - (a + 5.0 + b) / 2.0;
        ui.c.text(&hi, BODY, SemiBold, x, y + 61.0, ink());
        ui.c.text(&lo, BODY, Medium, x + a + 5.0, y + 61.0, faint());
    }
    ui.c.right(tr("Daten: Open-Meteo.com"), 9.0, Medium, r.x + r.w, r.y + r.h - 3.0, faint());
}

fn agenda(ui: &mut Ui<Hit>, r: Rect, live: &Live) {
    let a = live.slow().agenda;
    if !a.configured {
        let sub = tr("Termine aus deinem Google Kalender");
        return empty(ui, r, Glyph::Calendar, tr("Noch kein Kalender"), sub, Some((tr("Kalender verbinden"), Hit::Setup)));
    }
    let now = chrono::Local::now().naive_local();
    let (_, date) = crate::bar::clock(&now);
    ui.c.text(tr("Heute"), 15.0, SemiBold, r.x, r.y + 9.0, ink());
    let w = ui.c.width(tr("Heute"), 15.0, SemiBold);
    ui.c.text(&date, BODY, Medium, r.x + w + 10.0, r.y + 9.0, faint());
    let label = tr("Google Kalender");
    let bw = ui.c.width(label, BODY, SemiBold) + 28.0;
    ui.pill(Rect::new(r.x + r.w - bw, r.y - 4.0, bw, 26.0), label, Hit::Calendar, false);
    let up = a.upcoming(now);
    if up.is_empty() {
        let s = a.ticker(now);
        return ui.c.center(&s, 15.0, Medium, r.cx(), r.cy() + 14.0, dim());
    }
    let line = 32.0;
    let fit = ((r.h - 32.0) / line) as usize;
    let more = up.len() > fit;
    for (i, e) in up.iter().take(if more { fit - 1 } else { fit }).enumerate() {
        let cy = r.y + 32.0 + line * (i as f32 + 0.5);
        let on = !e.all_day && e.start <= now;
        ui.c.rrect(Rect::new(r.x, cy - 11.0, 3.0, 22.0), 1.5, if on { accent() } else { fade(accent(), 0.45) });
        let time = if e.all_day { tr("ganztägig").into() } else { format!("{} – {}", e.start.format("%H:%M"), e.end.format("%H:%M")) };
        ui.c.text(&time, BODY, Medium, r.x + 12.0, cy, if on { accent() } else { dim() });
        let s = ui.c.ellipsize(&e.title, BODY, SemiBold, r.w - 116.0);
        ui.c.text(&s, BODY, SemiBold, r.x + 116.0, cy, ink());
    }
    if more {
        let s = tf!("und {} weitere", "and {} more", up.len() - (fit - 1));
        ui.c.text(&s, SMALL, Medium, r.x + 12.0, r.y + 32.0 + line * (fit as f32 - 0.5), faint());
    }
}

// ---- nur auf dem Schreibtisch -------------------------------------------------------------------

pub fn clock(ui: &mut Ui<Hit>, r: Rect) {
    let now = chrono::Local::now();
    let (time, _) = crate::bar::clock(&now);
    let days = [tr("Montag"), tr("Dienstag"), tr("Mittwoch"), tr("Donnerstag"), tr("Freitag"), tr("Samstag"), tr("Sonntag")];
    big_time_up(ui, "clock", &time, 58.0, r.cx(), r.y + r.h * 0.42);
    let (day, month) = (days[now.weekday().num_days_from_monday() as usize], tr(MONTHS[now.month0() as usize]));
    let date = tf!("{day}, {}. {month}", "{day}, {} {month}", now.day());
    ui.c.center(&date, BODY, Medium, r.cx(), r.y + r.h - 12.0, dim());
}

fn big_time_up(ui: &mut Ui<Hit>, key: &'static str, s: &str, size: f32, cx: f32, cy: f32) {
    let digit = ui.c.width("0", size, Light);
    let w: f32 = s.chars().map(|ch| if ch.is_ascii_digit() { digit } else { ui.c.width(&ch.to_string(), size, Light) }).sum();
    ui.rolling(key, s, size, Light, cx - w / 2.0, cy, ink(), true);
}

const MONTHS: [&str; 12] =
    ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];

/// Erster Tag des Monats `off` Monate neben `today`
fn month_start(today: NaiveDate, off: i32) -> NaiveDate {
    let m = today.year() * 12 + today.month0() as i32 + off;
    NaiveDate::from_ymd_opt(m.div_euclid(12), m.rem_euclid(12) as u32 + 1, 1).unwrap_or(today)
}

pub fn calendar(ui: &mut Ui<Hit>, r: Rect, live: &Live) {
    let today = chrono::Local::now().date_naive();
    let first = month_start(today, live.month);
    ui.c.text(&format!("{} {}", tr(MONTHS[first.month0() as usize]), first.year()), 15.0, SemiBold, r.x + 4.0, r.y + 10.0, ink());
    let far = live.month != 0;
    if far {
        let z = ui.round(r.x + r.w - 62.0, r.y + 10.0, 12.0, Hit::Month(0), None).0;
        ui.c.circle(r.x + r.w - 62.0, r.y + 10.0, 3.0 * z, accent());
    }
    for (dx, g, h) in [(-38.0, Glyph::Left, Hit::Month(-1)), (-12.0, Glyph::Right, Hit::Month(1))] {
        let z = ui.round(r.x + r.w + dx, r.y + 10.0, 12.0, h, None).0;
        glyph(ui.c, g, r.x + r.w + dx, r.y + 10.0, 0.9 * z, dim());
    }
    let cw = r.w / 7.0;
    for (i, d) in [tr("Mo"), tr("Di"), tr("Mi"), tr("Do"), tr("Fr"), tr("Sa"), tr("So")].iter().enumerate() {
        ui.c.center(d, SMALL, SemiBold, r.x + cw * (i as f32 + 0.5), r.y + 38.0, faint());
    }
    let next = month_start(today, live.month + 1);
    let lead = first.weekday().num_days_from_monday() as i64;
    let line = (r.h - 50.0) / 6.0;
    for d in 0..(next - first).num_days() {
        let i = d + lead;
        let (cx, cy) = (r.x + cw * ((i % 7) as f32 + 0.5), r.y + 50.0 + line * ((i / 7) as f32 + 0.5));
        let date = first + chrono::Duration::days(d);
        let now = date == today;
        if now {
            ui.c.circle(cx, cy, 12.0, accent());
        }
        let c = if now {
            tokens().color("text-on-accent")
        } else if i % 7 >= 5 {
            faint()
        } else {
            ink()
        };
        ui.c.center(&(d + 1).to_string(), BODY, if now { SemiBold } else { Medium }, cx, cy, c);
    }
}

/// Zwei Verlaufsgrafiken der letzten Minute
pub fn system(ui: &mut Ui<Hit>, r: Rect, live: &Live) {
    ui.zone(r, Hit::System);
    let t = tokens();
    let half = (r.h - 14.0) / 2.0;
    let now = live.load.last().copied().unwrap_or((0.0, 0.0));
    for (i, (name, key, v, col)) in
        [(tr("Prozessor"), "cpu", now.0, t.color("accent")), (tr("Speicher"), "ram", now.1, t.color("danger"))].into_iter().enumerate()
    {
        let y = r.y + i as f32 * (half + 14.0);
        ui.c.text(name, BODY, Medium, r.x, y + 8.0, dim());
        let s = tf!("{} %", "{}%", v.round());
        let digit = ui.c.width("0", BODY, SemiBold);
        let w: f32 = s.chars().map(|c| if c.is_ascii_digit() { digit } else { ui.c.width(&c.to_string(), BODY, SemiBold) }).sum();
        ui.rolling(key, &s, BODY, SemiBold, r.x + r.w - w, y + 8.0, ink(), true);
        let (y0, y1) = (y + 20.0, y + half);
        ui.c.rrect(Rect::new(r.x, y1 - 1.0, r.w, 1.0), 0.0, t.color("divider"));
        let pts: Vec<(f32, f32)> = live
            .load
            .iter()
            .rev()
            .enumerate()
            .map(|(j, l)| {
                let v = if i == 0 { l.0 } else { l.1 };
                (r.x + r.w - j as f32 * r.w / 59.0, y1 - 1.0 - (y1 - y0 - 3.0) * v / 100.0)
            })
            .collect();
        if pts.len() > 1 {
            let mut area = pts.clone();
            area.push((pts[pts.len() - 1].0, y1));
            area.push((pts[0].0, y1));
            ui.c.solid(&area, 0.0, fade(col, 0.18));
            ui.c.line(&pts, 1.5, col);
        }
    }
}

/// Bau-VM: woran sie arbeitet, wie weit sie ist, anhalten und weitermachen
pub fn build(ui: &mut Ui<Hit>, r: Rect, live: &Live, f: &Frame) {
    let t = tokens();
    let state = live.build();
    let now = now_ms() / 1000;
    let show = state.show(now);
    let (title, sub, col) = match show {
        Show::Building(j) => (if j.test { tr("Testet gerade") } else { tr("Baut gerade") }, j.title.clone(), accent()),
        Show::Idle(Some(j)) => match j.end {
            Some(End::Good) => {
                (if j.test { tr("Test bestanden") } else { tr("Fertig, wartet auf Arbeit") }, j.title.clone(), t.color("success"))
            }
            Some(End::Cancelled) => (if j.test { tr("Test abgebrochen") } else { tr("Bau abgebrochen") }, j.title.clone(), dim()),
            _ => (
                if j.test { tr("Test gescheitert, GitHub prüft nach") } else { tr("Bau gescheitert, GitHub übernimmt") },
                j.title.clone(),
                t.color("warning"),
            ),
        },
        Show::Idle(None) => (tr("Wartet auf Arbeit"), tr("Seit dem Start kam noch kein Bau an.").into(), dim()),
        Show::Vm(Vm::Off | Vm::Stopping) if state.game => {
            (tr("Pausiert, du spielst"), tr("Danach geht es von selbst weiter.").into(), dim())
        }
        Show::Vm(Vm::Off) => (tr("Pausiert"), tr("Bis zur nächsten Anmeldung baut GitHub.").into(), dim()),
        Show::Vm(Vm::Stopping) => (tr("Hält an …"), tr("Die VM fährt herunter.").into(), dim()),
        Show::Vm(Vm::Starting) => (tr("Startet …"), tr("Die VM fährt hoch.").into(), accent()),
        Show::Vm(Vm::Failed) => (tr("VM startet nicht"), tr("So lange baut GitHub.").into(), t.color("danger")),
        Show::Vm(Vm::Unread) => (tr("Nocta-Bau"), String::new(), dim()),
        Show::Vm(Vm::Missing) => {
            return empty(ui, r, Glyph::Hammer, tr("Keine Bau-VM"), tr("Auf diesem PC ist keine eingerichtet."), None);
        }
        Show::Vm(Vm::Unknown | Vm::On) => {
            return empty(ui, r, Glyph::Hammer, tr("Kein Stand"), tr("Der Systemdienst antwortet gerade nicht."), None);
        }
    };
    let building = matches!(show, Show::Building(_));
    ui.zone(r, Hit::BuildView);

    // Kopf: Zeichen in einer Scheibe, Zustand, Änderung
    let (ix, iy) = (r.x + 19.0, r.y + 19.0);
    ui.c.circle(ix, iy, 19.0, fade(col, 0.18));
    let swing = if building { (f.time * 7.0).sin().max(0.0) * 2.0 } else { 0.0 };
    glyph(ui.c, Glyph::Hammer, ix, iy - swing, 1.25, col);
    let tx = r.x + 50.0;
    let mut right = r.x + r.w;
    if let Show::Building(j) = show {
        let s = build_vm::span(now - j.start);
        ui.c.right(&s, BODY, Medium, right, r.y + 10.0, dim());
        right -= ui.c.width(&s, BODY, Medium) + 10.0;
    }
    let title = ui.c.ellipsize(title, 15.0, SemiBold, right - tx);
    ui.c.text(&title, 15.0, SemiBold, tx, r.y + 10.0, ink());
    let sub = ui.c.ellipsize(&sub, BODY, Medium, r.x + r.w - tx);
    ui.c.text(&sub, BODY, Medium, tx, r.y + 30.0, dim());

    // Mitte: Schritte beim Bauen, sonst wann der letzte Bau war
    let y = r.y + 56.0;
    match show {
        Show::Building(j) if j.test => {
            ui.c.text(tr("Prüft eine Änderung vor dem Einbauen"), SMALL, Medium, r.x, y + 8.0, faint());
        }
        Show::Building(j) => {
            let n = build_vm::STEPS as f32;
            let w = (r.w - 5.0 * (n - 1.0)) / n;
            let m = &t.motion;
            let at = ui.fx.glide("build", j.step as f32, m.slow, m.ease_out);
            for i in 0..build_vm::STEPS {
                let q = Rect::new(r.x + i as f32 * (w + 5.0), y - 3.0, w, 6.0);
                ui.c.rrect(q, 3.0, fade(ink(), 0.14));
                // Fertige Schritte voll, der laufende halb hell; wie weit er ist, weiß niemand
                let (done, on) = ((at - 1.0 - i as f32).clamp(0.0, 1.0), (at - i as f32).clamp(0.0, 1.0));
                let glow = 0.45 + 0.15 * (f.time * 3.0).sin();
                ui.c.rrect(q, 3.0, fade(accent(), on * (glow + (1.0 - glow) * done)));
            }
            let step = tf!("Schritt {} von {}: {}", "Step {} of {}: {}", j.step, build_vm::STEPS, build_vm::step_name(j.step));
            ui.c.text(&step, SMALL, Medium, r.x, y + 16.0, faint());
        }
        Show::Idle(Some(j)) => {
            let (ago, took) = (build_vm::span(now - j.at), build_vm::span(j.at - j.start));
            let s = if now - j.at < 60 {
                tf!("Gerade eben, Dauer {took}", "Just now, took {took}")
            } else {
                tf!("Vor {ago}, Dauer {took}", "{ago} ago, took {took}")
            };
            ui.c.text(&s, SMALL, Medium, r.x, y + 8.0, faint());
        }
        _ => {}
    }

    let row = Rect::new(r.x, r.y + r.h - 32.0, r.w, 32.0);
    let view = (tr("Zuschauen"), Hit::BuildView, false);
    match state.vm {
        Vm::On => buttons(ui, row, &[view, (tr("Pausieren"), Hit::BuildPause, true)]),
        Vm::Off | Vm::Failed => buttons(ui, row, &[view, (tr("Weitermachen"), Hit::BuildStart, true)]),
        // Während sie umschaltet, gibt es nichts zu drücken
        _ => buttons(ui, row, &[view]),
    }
}

/// Notizzettel: `caret` = Zeichenstelle des Cursors, wenn der Zettel den Fokus hat; `lit`: gerade
/// sichtbar (Blinken)
pub fn note(ui: &mut Ui<Hit>, r: Rect, text: &str, caret: Option<usize>, lit: bool) {
    ui.zone(r.grow(12.0), Hit::Text);
    let size = 14.0;
    if text.is_empty() && caret.is_none() {
        ui.c.text(tr("Klicken und losschreiben …"), size, Medium, r.x, r.y + 9.0, faint());
        return;
    }
    let lines = wrap(ui.c, text, size, Medium, r.w);
    let lh = 21.0;
    let fit = (r.h / lh) as usize;
    let at = caret.map(|c| lines.iter().rposition(|l| l.0 <= c).unwrap_or(0));
    // Der Cursor bleibt sichtbar, ohne Fokus zeigt der Zettel den Anfang
    let skip = at.map_or(0, |a| (a + 1).saturating_sub(fit));
    for (i, (start, s)) in lines.iter().enumerate().skip(skip).take(fit) {
        let cy = r.y + lh * (i - skip) as f32 + 9.0;
        ui.c.text(s, size, Medium, r.x, cy, ink());
        if lit && at == Some(i) {
            let head: String = s.chars().take(caret.unwrap_or(0) - start).collect();
            let x = r.x + ui.c.width(&head, size, Medium) + if head.ends_with(' ') { 4.0 } else { 1.0 };
            ui.c.rrect(Rect::new(x.min(r.x + r.w), cy - 9.0, 1.5, 18.0), 0.75, accent());
        }
    }
}

/// Zeichenstelle unter (x, y) auf dem Notizzettel, wie ihn [`note`] mit `caret` zeichnet
pub fn note_at(c: &C, r: Rect, text: &str, caret: Option<usize>, x: f32, y: f32) -> usize {
    let (size, lh) = (14.0, 21.0);
    let lines = wrap(c, text, size, Medium, r.w);
    let at = caret.map(|c| lines.iter().rposition(|l| l.0 <= c).unwrap_or(0));
    let skip = at.map_or(0, |a| (a + 1).saturating_sub((r.h / lh) as usize));
    let row = skip + ((y - r.y) / lh).max(0.0) as usize;
    let Some((start, line)) = lines.get(row) else { return text.chars().count() };
    let mut head = String::new();
    for (i, ch) in line.chars().enumerate() {
        let w0 = c.width(&head, size, Medium);
        head.push(ch);
        if x - r.x < (w0 + c.width(&head, size, Medium)) / 2.0 {
            return start + i;
        }
    }
    start + line.chars().count()
}

/// Umbrechen an Wörtern: (Stelle des ersten Zeichens, Zeile)
fn wrap(c: &C, text: &str, size: f32, wt: Weight, max: f32) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut pos = 0;
    for para in text.split('\n') {
        let chars: Vec<char> = para.chars().collect();
        let mut from = 0;
        loop {
            let mut to = from;
            let mut brk = None;
            let mut line = String::new();
            while to < chars.len() {
                line.push(chars[to]);
                if c.width(line.trim_end(), size, wt) > max && to > from {
                    break;
                }
                to += 1;
                if chars[to - 1] == ' ' {
                    brk = Some(to);
                }
            }
            if to < chars.len() {
                to = brk.unwrap_or(to);
            }
            out.push((pos + from, chars[from..to].iter().collect()));
            from = to;
            if from >= chars.len() {
                break;
            }
        }
        pos += chars.len() + 1;
    }
    out
}

/// Sekunden bis zum nächsten sichtbaren Wechsel der Uhr
pub fn until_next_minute() -> f32 {
    60.0 - chrono::Local::now().second() as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Canvas;
    use crate::player;

    fn paint(p: Page, live: &Live) -> (Vec<(Rect, Hit)>, usize) {
        let mut c = Canvas::new(WIDTH, p.height(), 1.0);
        let mut fx = Fx::default();
        let mut ui = Ui { c: &mut c, fx: &mut fx, hits: Vec::new() };
        let f = Frame { time: 0.3, levels: [0.5; BANDS] };
        draw(&mut ui, p, Rect::new(0.0, 0.0, WIDTH, p.height()), live, &f);
        let hits = ui.hits;
        let ink = c.pm.data().chunks_exact(4).filter(|p| p[3] > 0).count();
        (hits, ink)
    }

    #[test]
    fn every_page_draws_and_keeps_its_zones_inside() {
        let mut live = Live::new(player::Handle::fixed(Some(player::sample("Titel", "Band", true, None))));
        live.timers = Default::default();
        live.timers.start_pomodoro(now_ms());
        for p in Page::ALL {
            let (hits, ink) = paint(p, &live);
            assert!(ink > 300, "{p:?} ist leer");
            assert!(!hits.is_empty(), "{p:?} ohne Bedienung");
            for (r, h) in hits {
                assert!(
                    r.x > -12.0 && r.x + r.w < WIDTH + 12.0 && r.y > -12.0 && r.y + r.h < p.height() + 12.0,
                    "{h:?} ragt hinaus: {r:?}"
                );
            }
        }
    }

    #[test]
    fn math_part_adds_its_keys_below_the_display() {
        let mut live = Live::new(player::Handle::fixed(None));
        let keys = |live: &Live| paint(Page::Calc, live).0.len();
        let closed = keys(&live);
        live.math = true;
        assert_eq!(keys(&live), closed + 13, "zwölf Tasten und das Winkelmaß");
        for e in ["340282366920938463463374607431768211456", "−5", &"9".repeat(300)] {
            (live.calc.expr, live.calc.done) = (e.into(), true);
            for (r, h) in paint(Page::Calc, &live).0 {
                assert!(r.y + r.h < Page::Calc.height() + MATH_H + 12.0, "{h:?} ragt hinaus");
            }
        }
        let c = Canvas::new(1.0, 1.0, 1.0);
        let (_, lines) = number_lines(&c, "340282366920938463463374607431768211456", WIDTH - 74.0).unwrap();
        assert_eq!(lines.concat().replace('\u{2009}', ""), "340282366920938463463374607431768211456");
        assert_eq!(number_lines(&c, &"9".repeat(300), WIDTH), None);
    }

    #[test]
    fn nothing_pretends_to_work_without_backend() {
        let mut live = Live::new(player::Handle::fixed(None));
        assert!(paint(Page::Media, &live).0.is_empty(), "keine Knöpfe ohne Player");
        assert_eq!(paint(Page::Weather, &live).0.iter().map(|h| h.1).collect::<Vec<_>>(), [Hit::Setup]);
        assert_eq!(paint(Page::Agenda, &live).0.iter().map(|h| h.1).collect::<Vec<_>>(), [Hit::Setup]);
        let mut t = player::sample("a", "b", true, None);
        (t.can_seek, t.volume, t.can_next) = (false, None, false);
        (t.shuffle, t.repeat) = (None, None);
        live = Live::new(player::Handle::fixed(Some(t)));
        let hits: Vec<_> = paint(Page::Media, &live).0.into_iter().map(|h| h.1).collect();
        assert!(!hits.iter().any(|h| matches!(h, Hit::Volume | Hit::Next | Hit::Forward | Hit::Shuffle | Hit::Repeat)), "{hits:?}");
    }

    #[test]
    fn note_wraps_without_losing_characters() {
        let c = Canvas::new(10.0, 10.0, 1.0);
        let s = "Milch, Eier und einsehrlangeswortohneleerzeichen\n\nBrot";
        let l = wrap(&c, s, 14.0, Medium, 90.0);
        assert!(l.len() > 4);
        let joined: String = l.iter().map(|x| x.1.as_str()).collect();
        assert_eq!(joined, s.replace('\n', ""));
        for (at, line) in &l {
            let want: String = s.chars().skip(*at).take(line.chars().count()).collect();
            assert_eq!(&want, line);
        }
    }

    #[test]
    fn months_cross_years() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
        assert_eq!(month_start(d, 1), NaiveDate::from_ymd_opt(2027, 1, 1).unwrap());
        assert_eq!(month_start(d, -12), NaiveDate::from_ymd_opt(2025, 12, 1).unwrap());
    }
}
