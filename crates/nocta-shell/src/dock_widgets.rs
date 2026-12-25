//! Kleine Widgets fürs Dock: so hoch wie ein App-Symbol, liegend teils breiter. Steht das Dock am
//! Seitenrand, passen sie sich in ein Quadrat. Was nichts zu zeigen hat, zeigt sein Zeichen
//! gedämpft, statt etwas zu erfinden.

use crate::canvas::{fade, Canvas, Rect};
use crate::live::Live;
use crate::pages::{self, Glyph, Page};
use crate::text::Weight;
use crate::timers::now_ms;
use crate::weather::{degrees, describe};
use nocta_design::{tokens, Color};
use nocta_i18n::tr;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Launcher,
    Clock,
    Weather,
    Media,
    Timer,
    System,
    Trash,
}

impl Kind {
    pub const ALL: [Kind; 7] = [Kind::Launcher, Kind::Clock, Kind::Weather, Kind::Media, Kind::Timer, Kind::System, Kind::Trash];

    pub fn id(self) -> &'static str {
        match self {
            Kind::Launcher => "launcher",
            Kind::Clock => "clock",
            Kind::Weather => "weather",
            Kind::Media => "media",
            Kind::Timer => "timer",
            Kind::System => "system",
            Kind::Trash => "trash",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Launcher => tr("Startmenü"),
            Kind::Clock => tr("Uhr"),
            Kind::Weather => tr("Wetter"),
            Kind::Media => tr("Medien"),
            Kind::Timer => tr("Timer"),
            Kind::System => tr("Auslastung"),
            Kind::Trash => tr("Papierkorb"),
        }
    }

    pub fn from_id(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.id() == s)
    }

    /// Länge entlang des Rands in Symbolgrößen
    pub fn length(self, upright: bool) -> f32 {
        match self {
            _ if upright => 1.0,
            Kind::Clock => 1.5,
            Kind::Weather | Kind::System => 1.8,
            Kind::Media => 3.4,
            _ => 1.0,
        }
    }

    /// Braucht Wiedergabe, Timer, Wetter oder Auslastung
    pub fn live(self) -> bool {
        matches!(self, Kind::Weather | Kind::Media | Kind::Timer | Kind::System)
    }

    /// Alles, was das Widget gerade zeigt, als Vergleichstext
    pub fn key(self, live: Option<&Live>) -> String {
        match (self, live) {
            (Kind::Clock, _) => clock(),
            (Kind::Trash, _) => trash_full().to_string(),
            (Kind::Weather, Some(l)) => l.page_key(Page::Weather, false),
            (Kind::Media, Some(l)) => l.page_key(Page::Media, false),
            (Kind::Timer, Some(l)) => l.page_key(Page::Timer, false),
            (Kind::System, Some(l)) => l.load.last().map(|(c, r)| format!("{} {}", c.round(), r.round())).unwrap_or_default(),
            _ => String::new(),
        }
    }
}

fn clock() -> String {
    let (time, date) = crate::bar::clock(&chrono::Local::now());
    format!("{time}|{date}")
}

fn trash_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".local/share")))
        .map(|d| d.join("Trash/files"))
}

pub fn trash_full() -> bool {
    trash_dir().and_then(|d| std::fs::read_dir(d).ok()).is_some_and(|mut d| d.next().is_some())
}

/// Klick auf ein Widget
pub fn click(k: Kind, live: Option<&Live>) {
    let toggle = |name: &str| {
        crate::ipc(&serde_json::json!({"cmd": "toggle", "name": name}));
    };
    // Seite der Insel; ohne Insel in der Leiste die Einstellungen dazu
    let island = |page: &str| {
        let shown = crate::bar::Config::load().find(crate::bar::Widget::Island).is_some();
        if !shown || !crate::island_command(page) {
            crate::live::settings("Widgets");
        }
    };
    match k {
        Kind::Launcher => toggle("nocta-launcher"),
        Kind::Clock => toggle("nocta-notifications"),
        Kind::Weather if live.is_some_and(|l| !l.slow().place) => crate::live::settings("Widgets"),
        Kind::Weather => island("weather"),
        Kind::Media => {
            if let Some(l) = live.filter(|l| l.track.is_some()) {
                l.player.send(crate::player::Cmd::PlayPause);
            }
        }
        Kind::Timer => island("timer"),
        Kind::System => {
            crate::live::spawn("nocta-tasks", &[]);
        }
        Kind::Trash => {
            let Some(d) = trash_dir() else { return };
            // Vor dem ersten Löschen gibt es den Ordner noch nicht
            let _ = std::fs::create_dir_all(&d);
            crate::live::spawn("nocta-files", &[&d.to_string_lossy()]);
        }
    }
}

/// Widget in seine Kachel zeichnen. `hover` 0…1.
pub fn draw(c: &mut Canvas, k: Kind, r: Rect, hover: f32, live: Option<&Live>) {
    let t = tokens();
    let (ink, dim, quiet) = (t.color("text-primary"), t.color("text-secondary"), t.color("text-tertiary"));
    // Maße in Anteilen der Symbolgröße, damit alles mit dem Dock wächst
    let s = r.w.min(r.h);
    let wide = r.w > r.h * 1.2;
    let (cx, cy) = (r.cx(), r.cy());
    match k {
        Kind::Launcher => {
            plate(c, r, hover);
            for i in 0..9 {
                let (dx, dy) = ((i % 3) as f32 - 1.0, (i / 3) as f32 - 1.0);
                let d = s * (0.2 + 0.015 * hover);
                c.circle(cx + dx * d, cy + dy * d, s * 0.058, if i == 4 { t.color("accent") } else { ink });
            }
        }
        Kind::Clock => {
            let now = clock();
            let (time, date) = now.split_once('|').unwrap_or((&now, ""));
            let (big, small) = if wide { (s * 0.42, s * 0.23) } else { (s * 0.34, s * 0.2) };
            c.center(time, big, Weight::SemiBold, cx, cy - s * 0.14, ink);
            // Hochkant ohne Wochentag, sonst passt es nicht
            let date = if wide { date } else { date.split_once(' ').map_or(date, |d| d.1) };
            c.center(date, small, Weight::Medium, cx, cy + s * 0.25, dim);
        }
        Kind::Weather => {
            let slow = live.map(Live::slow).unwrap_or_default();
            let (x, y, rad) = if wide { (r.x + s * 0.42, cy, s * 0.36) } else { (cx, cy - s * 0.16, s * 0.27) };
            match slow.weather {
                Some(w) => {
                    pages::sky(c, describe(w.code).0, w.day, x, y, rad, 0.0);
                    let temp = degrees(w.temp);
                    if wide {
                        c.center(&temp, s * 0.4, Weight::SemiBold, r.x + s * 1.3, cy, ink);
                    } else {
                        c.center(&temp, s * 0.3, Weight::SemiBold, cx, cy + s * 0.32, ink);
                    }
                }
                None => {
                    // Kein Ort eingestellt oder noch nichts geladen
                    pages::sky(c, crate::weather::Sky::Cloudy, true, x, y, rad, 0.0);
                    let label = if slow.place { "…" } else { tr("Ort?") };
                    if wide {
                        c.center(label, s * 0.28, Weight::Medium, r.x + s * 1.28, cy, quiet);
                    } else {
                        c.center(label, s * 0.24, Weight::Medium, cx, cy + s * 0.32, quiet);
                    }
                }
            }
        }
        Kind::Media => media(c, r, s, wide, live, (ink, dim, quiet)),
        Kind::Timer => {
            let count = live.and_then(|l| {
                let of = |n: &crate::timers::Countdown| (n.left(now_ms()), l.filled(n.progress(now_ms())), n.running());
                l.timers.timer.as_ref().map(of).or(l.timers.pomodoro.as_ref().map(|p| of(&p.count)))
            });
            let rad = s * 0.42;
            c.arc(cx, cy, rad, 0.0, 1.0, s * 0.07, fade(ink, 0.14));
            match count {
                Some((left, p, running)) => {
                    let col = if running { t.color("accent") } else { dim };
                    if p > 0.001 {
                        c.arc(cx, cy, rad, 0.0, p.min(1.0), s * 0.07, col);
                    }
                    // Minuten aufgerundet wie in der Insel, die letzte Minute in Sekunden
                    let secs = (left.max(0) + 999) / 1000;
                    let (n, unit) = if secs <= 60 { (secs, "s") } else { ((secs + 59) / 60, "min") };
                    c.center(&n.to_string(), s * 0.34, Weight::SemiBold, cx, cy - s * 0.06, ink);
                    c.center(unit, s * 0.17, Weight::Medium, cx, cy + s * 0.2, dim);
                }
                None => pages::glyph(c, Glyph::Timer, cx, cy, s * 0.03, dim),
            }
        }
        Kind::System => {
            let (cpu, ram) = live.and_then(|l| l.load.last().copied()).unwrap_or((0.0, 0.0));
            let rings: [(f32, &str, Color); 2] = [(cpu, "CPU", t.color("accent")), (ram, "RAM", t.color("danger"))];
            for (i, (v, name, col)) in rings.into_iter().enumerate() {
                // Liegend nebeneinander mit Zahl, hochkant ineinander
                let (x, rad) = if wide { (cx + (i as f32 - 0.5) * s * 0.92, s * 0.39) } else { (cx, s * (0.43 - 0.13 * i as f32)) };
                c.arc(x, cy, rad, 0.0, 1.0, s * 0.075, fade(col, 0.2));
                if v >= 0.5 {
                    c.arc(x, cy, rad, 0.0, (v / 100.0).min(1.0), s * 0.075, col);
                }
                if wide {
                    c.center(&format!("{}", v.round()), s * 0.27, Weight::SemiBold, x, cy - s * 0.05, ink);
                    c.center(name, s * 0.15, Weight::Medium, x, cy + s * 0.17, dim);
                }
            }
        }
        Kind::Trash => {
            plate(c, r, hover);
            let full = trash_full();
            let u = s / 48.0;
            let col = if full { ink } else { dim };
            // Der Deckel hebt sich unter dem Zeiger
            let lid = cy - 9.0 * u - 2.5 * u * hover;
            c.line(&[(cx - 10.0 * u, lid), (cx + 10.0 * u, lid)], 2.0 * u, col);
            c.line(&[(cx - 3.5 * u, lid), (cx - 3.5 * u, lid - 3.0 * u), (cx + 3.5 * u, lid - 3.0 * u), (cx + 3.5 * u, lid)], 2.0 * u, col);
            let bin =
                [(cx - 8.0 * u, cy - 5.5 * u), (cx - 6.8 * u, cy + 12.0 * u), (cx + 6.8 * u, cy + 12.0 * u), (cx + 8.0 * u, cy - 5.5 * u)];
            if full {
                c.solid(&bin, 1.0, fade(t.color("accent"), 0.45));
            }
            c.line(&bin, 2.0 * u, col);
            for dx in [-2.6, 2.6] {
                c.line(&[(cx + dx * u, cy - 1.5 * u), (cx + dx * u, cy + 8.0 * u)], 1.6 * u, fade(col, 0.7));
            }
        }
    }
}

/// Grundplatte in der Form eines App-Symbols
fn plate(c: &mut Canvas, r: Rect, hover: f32) {
    let t = tokens();
    let q = r.grow(-r.w * 0.04);
    c.rrect(q, r.w * 0.22, fade(t.color("text-primary"), 0.1 + 0.05 * hover));
    c.outline(q, r.w * 0.22, 1.0, t.color("edge-light-soft"));
}

fn media(c: &mut Canvas, r: Rect, s: f32, wide: bool, live: Option<&Live>, (ink, dim, quiet): (Color, Color, Color)) {
    let art = Rect::new(r.x, r.y, s, s).grow(-s * 0.05);
    let radius = s * 0.2;
    let Some((live, track)) = live.and_then(|l| Some((l, l.track.as_ref()?))) else {
        c.rrect(art, radius, fade(ink, 0.08));
        pages::glyph(c, Glyph::Note, art.cx(), art.cy(), s * 0.028, quiet);
        if wide {
            c.text(tr("Nichts läuft"), s * 0.25, Weight::Medium, r.x + s * 1.12, r.cy(), quiet);
        }
        return;
    };
    match &track.cover {
        Some(cv) => {
            // Ganz einpassen: Vorschaubilder von Videos sind breiter als hoch
            let (iw, ih) = (cv.image.width() as f32, cv.image.height() as f32);
            let f = (art.w / iw).min(art.h / ih);
            let fit = Rect::new(art.cx() - iw * f / 2.0, art.cy() - ih * f / 2.0, iw * f, ih * f);
            c.image(&cv.image, fit, radius.min(fit.h * 0.2), 1.0);
        }
        None => {
            let a = pages::track_colors(live).0;
            c.rrect(art, radius, fade(a, 0.22));
            pages::glyph(c, Glyph::Note, art.cx(), art.cy(), s * 0.028, a);
        }
    }
    if !track.playing {
        // Angehalten: abgedunkelt mit Abspielzeichen
        c.rrect(art, radius, fade(tokens().color("background"), 0.55));
        pages::play_shape(c, art.cx(), art.cy(), s * 0.022, 0.0, ink);
    }
    if wide {
        let (x, w) = (r.x + s * 1.12, r.w - s * 1.16);
        let title = c.ellipsize(&track.title, s * 0.27, Weight::SemiBold, w);
        if track.artist.is_empty() {
            c.text(&title, s * 0.27, Weight::SemiBold, x, r.cy(), ink);
        } else {
            c.text(&title, s * 0.27, Weight::SemiBold, x, r.cy() - s * 0.16, ink);
            let artist = c.ellipsize(&track.artist, s * 0.23, Weight::Medium, w);
            c.text(&artist, s * 0.23, Weight::Medium, x, r.cy() + s * 0.19, dim);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_widget_draws_something_at_every_size() {
        let mut live = Live::new(crate::player::Handle::fixed(Some(crate::player::sample("Lied", "Band", true, None))));
        live.load.push((40.0, 60.0));
        for k in Kind::ALL {
            assert_eq!(Kind::from_id(k.id()), Some(k));
            for upright in [false, true] {
                for size in [28.0, 48.0, 96.0] {
                    for l in [Some(&live), None] {
                        let w = size * k.length(upright);
                        let mut c = Canvas::new(w, size, 1.0);
                        draw(&mut c, k, Rect::new(0.0, 0.0, w, size), 0.0, l);
                        let ink = c.pm.pixels().iter().filter(|p| p.alpha() > 16).count();
                        // Ohne Schrift (CI) bleibt die Uhr leer
                        assert!(ink > 10 || crate::text::font(Weight::Medium).is_none(), "{k:?} {size} {upright}");
                    }
                }
            }
        }
    }
}
