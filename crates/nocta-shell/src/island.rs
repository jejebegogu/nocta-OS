//! Die Insel: eine lebendige Pille in der oberen Leiste (Baustein `island`, D-090).
//!
//! Zugeklappt zeigt sie, was gerade läuft (Lied mit Cover und tanzenden Balken, Timer, Pomodoro),
//! jede weitere Aktivität schnürt sich als eigene Pille ab. Ein Klick klappt sie federnd zu einer Karte
//! mit Seiten auf. Den Körper zeichnet die Insel selbst als Abstandsfeld (SDF): Nur so können
//! die Pillen ohne Naht verschmelzen und sich teilen. Der Compositor gibt ihr deshalb kein Glas.

use crate::canvas::{fade, mix, smooth, Canvas, Fx, Rect, Spring, Ui};
use crate::levels::BANDS;
use crate::live::Live;
use crate::pages::{self, Frame, Glyph, Hit, Page};
use crate::text::Weight::SemiBold;
use crate::timers::now_ms;
use nocta_design::motion::{self, Anim};
use nocta_design::{tokens, Color};
use nocta_i18n::tr;
use std::time::Instant;
use tiny_skia::Pixmap;

/// Fläche der Insel (logisch): größte Karte plus Platz für ihren Schatten
pub const SURFACE_W: i32 = 760;
pub const SURFACE_H: i32 = 440;
const CARD_W: f32 = pages::WIDTH + 2.0 * PAD;
const PAD: f32 = 18.0;
const TABS_H: f32 = 32.0;
/// Pille in der 30 px hohen Leiste
const TOP: f32 = 3.0;
const PILL: f32 = 24.0;
const GAP: f32 = 6.0;
/// So viele Pillen passen höchstens neben die erste
const EXTRA: usize = 3;

// ---- Einstellungen ------------------------------------------------------------------------------

/// Welche Seiten die Insel hat, in `~/.config/nocta/island`
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub pages: Vec<Page>,
    /// Schnellansicht: was zugeklappt oben erscheinen darf
    pub quick: Vec<Page>,
    /// Kreis und Balken von Timer und Pomodoro: `true` startet leer und geht zu, `false` startet
    /// voll und läuft leer
    pub fill: bool,
    /// Google Kalender als eigenes Fenster statt im Browser
    pub calendar_window: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config { pages: Page::ALL.to_vec(), quick: vec![Page::Media, Page::Timer, Page::Pomodoro], fill: true, calendar_window: false }
    }
}

impl Config {
    pub fn path() -> Option<std::path::PathBuf> {
        crate::config_dir().map(|d| d.join("island"))
    }
    pub fn load() -> Config {
        Self::path().and_then(|p| std::fs::read_to_string(p).ok()).map(|s| Self::parse(&s)).unwrap_or_default()
    }
    pub fn parse(s: &str) -> Config {
        let v: serde_json::Value = serde_json::from_str(s).unwrap_or_default();
        let mut c = Config::default();
        let list = |k: &str| {
            let l = v[k].as_array()?;
            Some(Page::ALL.into_iter().filter(|p| l.iter().any(|x| x.as_str() == Some(p.id()))).collect::<Vec<_>>())
        };
        c.pages = list("pages").unwrap_or(c.pages);
        c.quick = list("quick").unwrap_or(c.quick);
        c.fill = v["fill"].as_bool().unwrap_or(true);
        c.calendar_window = v["calendar_window"].as_bool().unwrap_or(false);
        c
    }
    pub fn json(&self) -> serde_json::Value {
        let ids = |l: &[Page]| l.iter().map(|p| p.id()).collect::<Vec<_>>();
        serde_json::json!({
            "pages": ids(&self.pages), "quick": ids(&self.quick), "fill": self.fill, "calendar_window": self.calendar_window
        })
    }
    pub fn save(&self) -> std::io::Result<()> {
        Self::path().map_or(Ok(()), |p| crate::write_atomic(&p, &self.json().to_string()))
    }
}

// ---- Aktivitäten --------------------------------------------------------------------------------

/// Was gerade läuft, wichtigstes zuerst
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Activity {
    Ringing,
    Media,
    Timer,
    Pomodoro,
    /// Nur auf Wunsch (Schnellansicht), denn sie sind immer da
    Weather,
    Agenda,
    Calc,
}

impl Activity {
    pub fn page(self) -> Page {
        match self {
            Activity::Ringing | Activity::Timer => Page::Timer,
            Activity::Media => Page::Media,
            Activity::Pomodoro => Page::Pomodoro,
            Activity::Weather => Page::Weather,
            Activity::Agenda => Page::Agenda,
            Activity::Calc => Page::Calc,
        }
    }
}

pub fn activities(live: &Live, cfg: &Config) -> Vec<Activity> {
    let t = &live.timers;
    let playing = live.track.as_ref().map(|t| t.playing);
    let mut v = Vec::new();
    for (on, a) in [
        (t.ringing, Activity::Ringing),
        (playing == Some(true), Activity::Media),
        (t.timer.is_some(), Activity::Timer),
        (t.pomodoro.is_some(), Activity::Pomodoro),
        (playing == Some(false), Activity::Media),
        (live.slow().weather.is_some(), Activity::Weather),
        (next_event(live).is_some(), Activity::Agenda),
        (true, Activity::Calc),
    ] {
        if on && cfg.pages.contains(&a.page()) && cfg.quick.contains(&a.page()) {
            v.push(a);
        }
    }
    v
}

/// Der nächste Termin von heute, gekürzt
fn next_event(live: &Live) -> Option<String> {
    let now = chrono::Local::now().naive_local();
    let a = live.slow().agenda;
    // Termine mit Uhrzeit gehen vor, ganztägige füllen nur auf
    let up = a.upcoming(now);
    up.iter().find(|e| !e.all_day).or(up.first()).map(|e| crate::text::ellipsize(&e.label(now), 13.0, SemiBold, 130.0))
}

/// Restzeit für die Pille: „34 min“, „1 h 05 min“, in der letzten Minute „42 s“
pub fn short_time(ms: i64) -> String {
    let s = (ms.max(0) + 999) / 1000;
    let m = (s + 59) / 60;
    match () {
        _ if s <= 60 => format!("{s} s"),
        _ if m < 60 => format!("{m} min"),
        _ if m % 60 == 0 => format!("{} h", m / 60),
        _ => format!("{} h {:02} min", m / 60, m % 60),
    }
}

// ---- Insel --------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Content {
    Idle,
    Compact(Activity),
    Page(Page),
    Tabs,
}

pub struct Island {
    pub open: Option<Page>,
    pub fx: Fx<Hit>,
    pub hits: Vec<(Rect, Hit)>,
    w: Spring,
    h: Spring,
    /// 0 = Pille, 1 = Karte (für Mitte, Schatten und Leuchten)
    o: Spring,
    /// 0 = Tropfen steckt in der Pille, 1 = abgeschnürt
    /// Weitere Pillen rechts daneben
    extra: Vec<Extra>,
    layers: Vec<(Content, Anim)>,
    /// Zuletzt gezeichnete Höhe des Mathe-Teils, solange der Rechner offen ist
    math: Option<f32>,
    pill_w: f32,
    bars: [f32; BANDS],
    colors: [[f32; 3]; 2],
    last: Option<Instant>,
    time: f32,
    /// Zuletzt gezeichneter Körper mit Schatten: muss im nächsten Bild mit gelöscht werden
    dirty: Option<Rect>,
    scratch: Vec<f32>,
}

/// Eine abgeschnürte Pille
struct Extra {
    what: Activity,
    w: f32,
    /// 0 = steckt in der Pille links davon, 1 = abgeschnürt
    s: Spring,
}

impl Extra {
    fn room(&self) -> f32 {
        (GAP + self.w) * self.s.x.clamp(0.0, 1.1)
    }
}

/// Ergebnis eines Bilds
pub struct Drawn {
    pub argb: Vec<u8>,
    pub size: (i32, i32),
    /// Geänderter Bereich in Puffer-Pixeln (x, y, b, h)
    pub damage: (i32, i32, i32, i32),
    /// Eingabebereich (logisch)
    pub input: Vec<Rect>,
    pub moving: bool,
}

impl Default for Island {
    fn default() -> Self {
        let a = tokens().color("accent");
        let c = [a.r as f32, a.g as f32, a.b as f32];
        Island {
            open: None,
            fx: Fx::default(),
            hits: Vec::new(),
            w: Spring::at(0.0),
            h: Spring::at(PILL),
            o: Spring::at(0.0),
            extra: Vec::new(),
            layers: Vec::new(),
            math: None,
            pill_w: 0.0,
            bars: [0.0; BANDS],
            colors: [c; 2],
            last: None,
            time: 0.0,
            dirty: None,
            scratch: Vec::new(),
        }
    }
}

/// Bereich in Einstellungen → Animationen
pub const AREA: &str = "island";

impl Island {
    /// Platz, den die Insel gerade in der Leiste braucht
    pub fn slot(&self) -> f32 {
        self.pill_w + self.extra.iter().map(Extra::room).sum::<f32>()
    }

    /// Nächstes Bild ganz neu (anderer Zeichenfaktor)
    pub fn forget_damage(&mut self) {
        self.dirty = None;
    }

    pub fn open_page(&mut self, p: Page) {
        self.open = Some(p);
        self.fx.pressed = None;
    }

    pub fn close(&mut self) {
        self.open = None;
        self.fx.pressed = None;
        self.fx.hover = None;
    }

    /// Seite, die ein Klick auf die Pille öffnet
    pub fn default_page(live: &Live, cfg: &Config) -> Option<Page> {
        activities(live, cfg).first().map(|a| a.page()).or_else(|| cfg.pages.first().copied())
    }

    /// Nächste (`d` = 1) oder vorige Seite
    pub fn step_page(&mut self, cfg: &Config, d: i32) {
        if let Some(i) = self.open.and_then(|p| cfg.pages.iter().position(|x| *x == p)) {
            let n = cfg.pages.len() as i32;
            self.open = Some(cfg.pages[(i as i32 + d).rem_euclid(n) as usize]);
        }
    }

    /// Federn einen Schritt weiter. Muss vor dem Anordnen der Leiste laufen.
    pub fn advance(&mut self, live: &Live, cfg: &Config, levels: [f32; BANDS]) {
        motion::in_area(AREA, || self.advance_by(live, cfg, levels, motion::prefs().factor(AREA)))
    }

    /// `factor`: Dauer der Bewegungen (Einstellungen → Animationen); 0 = sofort am Ziel
    fn advance_by(&mut self, live: &Live, cfg: &Config, mut levels: [f32; BANDS], factor: f32) {
        let now = Instant::now();
        let still = factor <= 0.0;
        let real = self.last.map_or(1.0 / 60.0, |l| now.duration_since(l).as_secs_f32()).min(0.1) / motion::slowdown();
        // Ohne Bewegung: ein so großer Schritt, dass alle Übergänge fertig sind
        let dt = if still { 10.0 } else { real / factor };
        self.last = Some(now);
        if still {
            levels = pages::still_levels(live);
        } else {
            self.time += real;
        }
        let acts = activities(live, cfg);
        if self.open.is_some_and(|p| !cfg.pages.contains(&p)) {
            self.open = None;
        }
        let main = acts.first().copied();
        // Weitere Aktivitäten: abschnüren, und beim Ende wieder in die Pille links davon fließen
        let want: Vec<Activity> = acts.iter().skip(1).take(EXTRA).copied().collect();
        for (i, a) in want.iter().enumerate() {
            if !self.extra.iter().any(|e| e.what == *a) {
                self.extra.insert(i.min(self.extra.len()), Extra { what: *a, w: self.compact_width(*a, live), s: Spring::at(0.0) });
            }
        }
        // Erst wieder abschnüren, wenn die Karte fast zur Pille geworden ist
        let apart = self.open.is_none() && self.h.x < PILL * 1.5;
        let target = match main {
            None => self.idle_width(live),
            Some(a) => self.compact_width(a, live),
        };
        let first = self.w.x == 0.0;
        if first {
            self.w = Spring::at(target);
        }
        let hv = self.main_hit(live, cfg).map_or(0.0, |h| self.fx.hovered(h));
        let math = if self.open == Some(Page::Calc) { pages::MATH_H * pages::math_open(&mut self.fx, live) } else { 0.0 };
        let shown = (self.open == Some(Page::Calc)).then_some(math);
        // Die Karte wächst im Takt der Tasten; die Feder würde nachhinken und die unterste Reihe abschneiden
        self.h.x += shown.zip(self.math).map_or(0.0, |(now, before)| now - before);
        self.math = shown;
        match self.open {
            Some(p) => (self.w.to, self.h.to, self.o.to) = (CARD_W, p.height() + math + PAD + 14.0 + TABS_H + 8.0, 1.0),
            None => (self.w.to, self.h.to, self.o.to) = (target + 5.0 * hv, PILL + 2.0 * hv, 0.0),
        }
        // Breite zuerst, Höhe zieht nach: Die Insel dehnt sich, statt nur größer zu werden
        let m = &tokens().motion;
        let (s, d) = (m.spring_stiffness, m.spring_damping);
        let opening = self.open.is_some();
        self.w.step(dt, s * if opening { 0.92 } else { 0.8 }, d * if opening { 0.80 } else { 0.9 });
        self.h.step(dt, s * if opening { 0.62 } else { 0.95 }, d * if opening { 0.66 } else { 1.0 });
        self.o.step(dt, s * 0.8, d * 1.05);
        let widths: Vec<f32> = self.extra.iter().map(|e| self.compact_width(e.what, live)).collect();
        for (e, w) in self.extra.iter_mut().zip(widths) {
            e.s.to = (apart && want.contains(&e.what)) as u8 as f32;
            e.s.step(dt, s * 0.42, d * 0.52);
            if still {
                e.s = Spring::at(e.s.to);
            }
            e.s.settle(0.002);
            e.w += (w - e.w) * (1.0 - (-dt * 16.0).exp());
            if (e.w - w).abs() < 0.2 {
                e.w = w;
            }
        }
        self.extra.retain(|e| want.contains(&e.what) || e.s.x > 0.002 || e.s.to > 0.0);
        for (sp, e) in [(&mut self.w, 0.1), (&mut self.h, 0.1), (&mut self.o, 0.002)] {
            if still {
                *sp = Spring::at(sp.to);
            }
            sp.settle(e);
        }
        // In der Leiste zählt nur die Pillenbreite, auch solange die Karte offen ist
        self.pill_w += (target - self.pill_w) * if first { 1.0 } else { 1.0 - (-dt * 16.0).exp() };
        if (self.pill_w - target).abs() < 0.2 {
            self.pill_w = target;
        }
        if self.o.x < 0.02 && !opening {
            self.pill_w = self.w.x - 5.0 * hv;
        }

        // Balken: schnell hoch, weich fallen
        for (b, l) in self.bars.iter_mut().zip(levels) {
            let rate = if l > *b { 30.0 } else { 9.0 };
            *b += (l - *b) * if still { 1.0 } else { 1.0 - (-real * rate).exp() };
            if *b < 0.004 {
                *b = 0.0;
            }
        }
        // Farben fließen von Lied zu Lied
        let (a, b) = match main {
            Some(Activity::Ringing) => (tokens().color("warning"), tokens().color("danger")),
            Some(Activity::Media) => pages::track_colors(live),
            Some(Activity::Pomodoro) => {
                let c = live.timers.pomodoro.map_or(tokens().color("accent"), |p| pages::phase_color(p.phase));
                (c, c)
            }
            _ => (tokens().color("accent"), tokens().color("info")),
        };
        for (c, to) in self.colors.iter_mut().zip([a, b]) {
            for (v, t) in c.iter_mut().zip([to.r, to.g, to.b]) {
                *v += (t as f32 - *v) * (1.0 - (-dt * 7.0).exp());
            }
        }

        // Inhalte überblenden
        let mut want = vec![match (self.open, main) {
            (Some(p), _) => Content::Page(p),
            (None, Some(a)) => Content::Compact(a),
            (None, None) => Content::Idle,
        }];
        if opening {
            want.push(Content::Tabs);
        }
        let mt = tokens().motion.clone();
        for (c, a) in self.layers.iter_mut() {
            if !want.contains(c) {
                a.retarget(0.0, mt.fast, mt.ease_out);
            }
        }
        for c in want {
            match self.layers.iter_mut().find(|(x, _)| *x == c) {
                Some((_, a)) => a.retarget(1.0, mt.slow, mt.ease_standard),
                None => self.layers.push((c, if first { Anim::still(1.0) } else { Anim::new(0.0, 1.0, mt.slow, mt.ease_standard) })),
            }
        }
        self.layers.retain(|(_, a)| !(a.to == 0.0 && a.done()));
    }

    fn idle_width(&self, live: &Live) -> f32 {
        let s = live.slow();
        match &s.weather {
            Some(w) => 30.0 + crate::text::measure(&crate::weather::degrees(w.temp), 13.0, SemiBold) + 11.0,
            None => 42.0,
        }
    }

    /// Klickfläche der ersten Pille
    fn main_hit(&self, live: &Live, cfg: &Config) -> Option<Hit> {
        Self::default_page(live, cfg).map(Hit::Open)
    }

    fn compact_width(&self, a: Activity, live: &Live) -> f32 {
        let text = |s: &str| crate::text::measure(s, 13.0, SemiBold);
        // Zeiten mit gleich breiten Ziffern, sonst zittert die Pille jede Sekunde
        let time = |s: &str| s.chars().map(|c| if c.is_ascii_digit() { text("0") } else { text(&c.to_string()) }).sum::<f32>();
        let now = now_ms();
        match a {
            Activity::Media => {
                let title = live.track.as_ref().map_or(0.0, |t| text(&t.title)).min(TITLE_MAX);
                3.0 + pages::cover_width(live, 18.0) + 8.0 + title + 10.0 + 18.0 + 9.0
            }
            Activity::Ringing => 28.0 + text(tr("Zeit ist um")) + 12.0,
            Activity::Timer => 28.0 + live.timers.timer.map_or(0.0, |t| time(&short_time(t.left(now)))) + 11.0,
            Activity::Pomodoro => 28.0 + live.timers.pomodoro.map_or(0.0, |p| time(&short_time(p.count.left(now)))) + 11.0,
            Activity::Weather => self.idle_width(live),
            Activity::Agenda => 27.0 + next_event(live).map_or(0.0, |s| text(&s)) + 11.0,
            Activity::Calc => 34.0,
        }
    }

    /// Ein Bild zeichnen. `slot_x`: linker Rand des Platzes in der Leiste, bezogen auf diese Fläche;
    /// `room`: kleinster und größter x-Wert der Fläche, der noch auf dem Bildschirm liegt.
    pub fn draw(&mut self, live: &Live, cfg: &Config, k: f32, slot_x: f32, room: (f32, f32)) -> Drawn {
        self.fx.begin();
        let o = self.o.x.clamp(0.0, 1.0);
        let pill_cx = slot_x + self.pill_w / 2.0;
        // Auf dem Bildschirm bleiben und samt Schatten in der eigenen Fläche
        let half = CARD_W / 2.0;
        let (lo, hi) = ((room.0 + half + 6.0).max(half + SHADE), (room.1 - half - 6.0).min(SURFACE_W as f32 - half - SHADE));
        let card_cx = pill_cx.clamp(lo, hi.max(lo));
        let cx = pill_cx + (card_cx - pill_cx) * o;
        let (w, h) = (self.w.x.max(PILL), self.h.x.max(PILL - 1.0));
        let top = TOP * (1.0 - o) - (h - PILL).clamp(0.0, 2.0) / 2.0 * (1.0 - o);
        let body = Rect::new(cx - w / 2.0, top, w, h);
        let radius = (h / 2.0).min(PILL / 2.0 + (28.0 - PILL / 2.0) * smooth(PILL, 120.0, h));
        // Der Hals zwischen zwei Pillen: am weichsten auf halbem Weg, an beiden Enden weg
        let mut right = slot_x + self.pill_w;
        let mut drops = Vec::new();
        for e in self.extra.iter().filter(|e| e.s.x > 0.01) {
            let s = e.s.x.clamp(0.0, 1.0);
            right += e.room();
            let (w, h) = (PILL + (e.w - PILL) * s, PILL * (0.72 + 0.28 * s));
            let q = Rect::new(right - w, TOP + (PILL - h) / 2.0, w, h);
            drops.push(Drop { r: q, neck: 22.0 * (s * std::f32::consts::PI).sin().max(0.0) * smooth(0.4, 0.0, o) });
        }

        let mut c = Canvas::new(SURFACE_W as f32, SURFACE_H as f32, k);
        let shape = Shape { body, radius, drops };
        let beat = self.bars[0] * 0.6 + self.bars[1] * 0.4;
        let ringing = live.timers.ringing;
        let pulse = if ringing { 0.5 + 0.5 * (self.time * 6.0).sin() } else { beat };
        let mut bounds = body;
        for d in &shape.drops {
            bounds.w = bounds.w.max(d.r.x + d.r.w + 2.0 - bounds.x);
            bounds.h = bounds.h.max(PILL);
        }
        let spread = if o > 0.0 { SHADE } else { 2.0 };
        let area = Rect::new(bounds.x - spread, 0.0, bounds.w + 2.0 * spread, bounds.y + bounds.h + spread);
        let glow = self.colors.map(|c| c.map(|v| v / 255.0));
        let px = shape.paint(&mut c.pm, k, area, glow, 0.16 + 0.14 * o + 0.16 * pulse, o, &mut self.scratch);

        let main = self.main_hit(live, cfg);
        // Inhalte: jede Ebene einzeln gezeichnet, unscharf und kleiner, solange sie kommt oder geht
        self.hits.clear();
        let f = Frame { time: self.time, levels: self.bars };
        let layers: Vec<(Content, f32, bool)> = self.layers.iter().map(|(c, a)| (*c, a.value(), a.to > 0.5)).collect();
        for (what, a, coming) in layers {
            if a <= 0.004 && !coming {
                continue;
            }
            let mut lc = Canvas::new(SURFACE_W as f32, SURFACE_H as f32, k);
            let mut ui = Ui { c: &mut lc, fx: &mut self.fx, hits: Vec::new() };
            let bar = Rect::new(cx - self.pill_w / 2.0, body.cy().min(TOP + PILL / 2.0) - PILL / 2.0, self.pill_w, PILL);
            let page_x = cx - pages::WIDTH / 2.0;
            match what {
                Content::Idle => idle(&mut ui, bar, live, main),
                Content::Compact(a) => compact(&mut ui, a, bar, live, &f),
                Content::Page(p) => pages::draw(&mut ui, p, Rect::new(page_x, top + PAD, pages::WIDTH, p.height()), live, &f),
                Content::Tabs => tabs(&mut ui, cfg, self.open, Rect::new(page_x, body.y + body.h - TABS_H - 8.0, pages::WIDTH, TABS_H)),
            }
            if coming {
                self.hits.append(&mut ui.hits);
            }
            let soft = (1.0 - a) * if what == Content::Tabs { 0.0 } else { 1.0 };
            blur(&mut lc.pm, (soft * 5.0 * k).round() as usize, px);
            // Seiten wachsen mit der Karte mit, statt vom Rand abgeschnitten zu werden
            let grown = (w / CARD_W).clamp(0.3, 1.1);
            let (zoom, mid, a) = match what {
                Content::Page(_) => (grown * (1.0 - 0.05 * soft), top, a),
                Content::Tabs => (grown, body.y + body.h, a * smooth(0.72, 0.98, h / self.h.to.max(1.0))),
                _ => (1.0 - 0.07 * soft, body.cy(), a),
            };
            if matches!(what, Content::Page(_)) {
                // Was noch nicht in die Karte passt, läuft unten weich aus
                fade_bottom(&mut lc.pm, top + (body.h - TABS_H - 6.0) / zoom, 14.0, k);
            }
            blit(&mut c.pm, &lc.pm, &self.scratch, px, a, zoom, (cx * k, mid * k));
        }
        for (e, d) in self.extra.iter().filter(|e| e.s.x > 0.01).zip(&shape.drops) {
            let s = e.s.x;
            let mut lc = Canvas::new(SURFACE_W as f32, SURFACE_H as f32, k);
            let mut ui = Ui { c: &mut lc, fx: &mut self.fx, hits: Vec::new() };
            let q = Rect::new(d.r.x + d.r.w - e.w, TOP, e.w, PILL);
            compact(&mut ui, e.what, q, live, &f);
            if s > 0.6 && self.open.is_none() {
                self.hits.append(&mut ui.hits);
            }
            let a = smooth(0.35, 0.85, s) * smooth(0.35, 0.05, o);
            blit(&mut c.pm, &lc.pm, &self.scratch, px, a, 0.6 + 0.4 * a, (d.r.cx() * k, d.r.cy() * k));
        }

        // Erst nach dem Zeichnen weiß man, ob sich noch etwas bewegt
        let endless = self.bars.iter().any(|b| *b > 0.0) || ringing || (self.open == Some(Page::Weather) && live.slow().weather.is_some());
        let moving = self.fx.moving
            || self.layers.iter().any(|(_, a)| !a.done())
            || [self.w, self.h].iter().any(|s| !s.resting(0.1))
            || !self.o.resting(0.002)
            || self.extra.iter().any(|e| !e.s.resting(0.002) || e.w != self.compact_width(e.what, live))
            || (endless && motion::prefs().enabled(AREA))
            || self.colors_moving(live, cfg);
        let mut input = vec![body.grow(if self.open.is_some() { 0.0 } else { 3.0 })];
        if self.open.is_none() {
            input.extend(shape.drops.iter().map(|d| d.r.grow(3.0)));
        }
        let all = match self.dirty.replace(area) {
            Some(d) => {
                let (x, y) = (d.x.min(area.x), d.y.min(area.y));
                Rect::new(x, y, (d.x + d.w).max(area.x + area.w) - x, (d.y + d.h).max(area.y + area.h) - y)
            }
            None => Rect::new(0.0, 0.0, SURFACE_W as f32, SURFACE_H as f32),
        };
        let size = (c.pm.width() as i32, c.pm.height() as i32);
        let (x0, y0, x1, y1) = clip(all, k, size.0, size.1);
        Drawn { argb: c.into_argb(), size, damage: (x0, y0, x1 - x0, y1 - y0), input, moving }
    }

    fn colors_moving(&self, live: &Live, cfg: &Config) -> bool {
        activities(live, cfg).first() == Some(&Activity::Media) && {
            let (a, _) = pages::track_colors(live);
            (self.colors[0][0] - a.r as f32).abs() + (self.colors[0][1] - a.g as f32).abs() + (self.colors[0][2] - a.b as f32).abs() > 3.0
        }
    }
}

const TITLE_MAX: f32 = 150.0;
/// So weit reicht der Schatten der Karte
const SHADE: f32 = 34.0;

fn idle(ui: &mut Ui<Hit>, r: Rect, live: &Live, open: Option<Hit>) {
    let t = tokens();
    if let Some(h) = open {
        ui.zone(r.grow(3.0), h);
    }
    match live.slow().weather {
        Some(w) => {
            pages::sky(ui.c, crate::weather::describe(w.code).0, w.day, r.x + 16.0, r.cy(), 9.0, 0.0);
            ui.c.text(&crate::weather::degrees(w.temp), 13.0, SemiBold, r.x + 30.0, r.cy(), t.color("text-primary"));
        }
        None => {
            // Drei Punkte, die beim Überfahren auseinanderrücken
            let hv = open.map_or(0.0, |h| ui.fx.hovered(h));
            for i in [-1.0f32, 0.0, 1.0] {
                let c = if i == 0.0 { t.color("accent") } else { t.color("text-tertiary") };
                ui.c.circle(r.cx() + i * (7.0 + 2.0 * hv), r.cy(), 2.2 + 0.4 * hv, c);
            }
        }
    }
}

fn compact(ui: &mut Ui<Hit>, a: Activity, r: Rect, live: &Live, f: &Frame) {
    let t = tokens();
    let ink = t.color("text-primary");
    ui.zone(r.grow(3.0), Hit::Open(a.page()));
    let now = now_ms();
    match a {
        Activity::Media => {
            let Some(tr) = &live.track else { return };
            let cw = pages::cover_width(live, 18.0);
            pages::cover(ui, "mini-cover", Rect::new(r.x + 3.0, r.cy() - 9.0, cw, 18.0), 6.0 + 3.0 * (cw <= 18.5) as u8 as f32, live);
            let x = r.x + 3.0 + cw + 8.0;
            let room = r.x + r.w - 9.0 - 18.0 - 10.0 - x;
            let (old, new, p) = ui.fx.roll("mini-title", &tr.title, t.motion.slow);
            if p < 1.0 {
                let s = ui.c.ellipsize(&old, 13.0, SemiBold, room.max(30.0));
                ui.c.text(&s, 13.0, SemiBold, x, r.cy() - 9.0 * p, fade(ink, 1.0 - 2.0 * p));
            }
            let s = if ui.c.width(&new, 13.0, SemiBold) <= room + 1.5 { new } else { ui.c.ellipsize(&new, 13.0, SemiBold, room) };
            ui.c.text(&s, 13.0, SemiBold, x, r.cy() + 9.0 * (1.0 - p), fade(ink, p * if tr.playing { 1.0 } else { 0.65 }));
            let (a, b) = pages::track_colors(live);
            pages::bars(ui.c, r.x + r.w - 9.0 - 18.0, r.cy(), 18.0, 14.0, &f.levels, a, b);
        }
        Activity::Ringing => {
            let c = t.color("warning");
            let sway = (f.time * 26.0).sin() * 1.2 * smooth(0.35, 0.0, (f.time * 0.8).fract());
            pages::glyph(ui.c, Glyph::Timer, r.x + 15.0 + sway, r.cy() - 0.5, 0.95, c);
            ui.c.text(tr("Zeit ist um"), 13.0, SemiBold, r.x + 28.0, r.cy(), ink);
        }
        Activity::Timer => {
            let Some(c) = &live.timers.timer else { return };
            let col = if c.running() { t.color("accent") } else { t.color("text-tertiary") };
            ring(ui, r.x + 14.0, r.cy(), live.filled(c.progress(now)), col);
            ui.rolling("mini-timer", &short_time(c.left(now)), 13.0, SemiBold, r.x + 28.0, r.cy(), ink, false);
        }
        Activity::Pomodoro => {
            let Some(p) = &live.timers.pomodoro else { return };
            let col = if p.count.running() { pages::phase_color(p.phase) } else { t.color("text-tertiary") };
            ring(ui, r.x + 14.0, r.cy(), live.filled(p.count.progress(now)), col);
            ui.rolling("mini-pomo", &short_time(p.count.left(now)), 13.0, SemiBold, r.x + 28.0, r.cy(), ink, false);
        }
        Activity::Weather => idle(ui, r, live, Some(Hit::Open(Page::Weather))),
        Activity::Agenda => {
            pages::glyph(ui.c, Glyph::Calendar, r.x + 15.0, r.cy(), 0.8, t.color("accent"));
            if let Some(s) = next_event(live) {
                ui.c.text(&s, 13.0, SemiBold, r.x + 27.0, r.cy(), ink);
            }
        }
        Activity::Calc => {
            let hv = ui.fx.hovered(Hit::Open(Page::Calc));
            pages::glyph(ui.c, Glyph::Calc, r.cx(), r.cy(), 0.85 + 0.1 * hv, mix(t.color("text-secondary"), ink, hv));
        }
    }
}

/// Kreis einer laufenden Zeit, `p` = gefüllter Anteil ab oben im Uhrzeigersinn
fn ring(ui: &mut Ui<Hit>, x: f32, y: f32, p: f32, c: Color) {
    ui.c.arc(x, y, 6.6, 0.0, 1.0, 2.6, fade(tokens().color("text-primary"), 0.18));
    if p > 0.002 {
        ui.c.arc(x, y, 6.6, 0.0, p, 2.6, c);
    }
}

fn tabs(ui: &mut Ui<Hit>, cfg: &Config, open: Option<Page>, r: Rect) {
    let t = tokens();
    let m = t.motion.clone();
    let n = cfg.pages.len();
    if n < 2 {
        return;
    }
    let step = 46.0f32.min(r.w / n as f32);
    let x0 = r.cx() - step * (n as f32 - 1.0) / 2.0;
    if let Some(i) = open.and_then(|p| cfg.pages.iter().position(|x| *x == p)) {
        // Marke gleitet: führende Kante schnell, hintere zieht nach
        let to = x0 + step * i as f32 - r.x;
        let a = ui.fx.glide("tab-a", to, m.normal, m.ease_out);
        let b = ui.fx.glide("tab-b", to, m.slow, m.ease_spring);
        let (l, rr) = (a.min(b), a.max(b));
        ui.c.rrect(Rect::new(r.x + l - 18.0, r.cy() - 13.0, rr - l + 36.0, 26.0), 13.0, fade(t.color("text-primary"), 0.14));
    }
    for (i, p) in cfg.pages.iter().enumerate() {
        let x = x0 + step * i as f32;
        let h = Hit::Tab(*p);
        ui.zone(Rect::new(x - step / 2.0, r.y, step, r.h), h);
        let hv = ui.fx.hovered(h);
        let col = if open == Some(*p) { t.color("accent") } else { mix(t.color("text-tertiary"), t.color("text-primary"), hv) };
        pages::glyph(ui.c, p.glyph(), x, r.cy(), 1.0 + 0.14 * hv - 0.12 * ui.fx.press(h), col);
    }
}

// ---- Körper als Abstandsfeld --------------------------------------------------------------------

struct Shape {
    body: Rect,
    radius: f32,
    drops: Vec<Drop>,
}

/// Abgeschnürte Pille und wie weich sie mit dem Rest verschmilzt
struct Drop {
    r: Rect,
    neck: f32,
}

/// Abstand zu einem abgerundeten Rechteck (innen negativ)
fn sd_rect(x: f32, y: f32, r: &Rect, radius: f32) -> f32 {
    let qx = (x - r.cx()).abs() - r.w / 2.0 + radius;
    let qy = (y - r.cy()).abs() - r.h / 2.0 + radius;
    (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - radius
}

impl Shape {
    fn dist(&self, x: f32, y: f32) -> f32 {
        self.drops.iter().fold(sd_rect(x, y, &self.body, self.radius), |a, d| {
            let b = sd_rect(x, y, &d.r, d.r.h / 2.0);
            if d.neck < 0.1 {
                return a.min(b);
            }
            let h = (d.neck - (a - b).abs()).max(0.0) / d.neck;
            a.min(b) - h * h * d.neck * 0.25
        })
    }

    /// Körper mit Leuchten, Lichtkante und Schatten malen; schreibt die Deckung je Pixel nach
    /// `cov` und liefert den bearbeiteten Bereich in Pixeln.
    #[allow(clippy::too_many_arguments)]
    fn paint(
        &self,
        pm: &mut Pixmap,
        k: f32,
        area: Rect,
        glow: [[f32; 3]; 2],
        power: f32,
        lift: f32,
        cov: &mut Vec<f32>,
    ) -> (i32, i32, i32, i32) {
        let t = tokens();
        let (w, h) = (pm.width() as i32, pm.height() as i32);
        let px = clip(area, k, w, h);
        cov.clear();
        cov.resize((w * h) as usize, 0.0);
        let deep = t.color("surface-sunken");
        let base = [deep.r, deep.g, deep.b].map(|v| v as f32 / 255.0 * 0.62);
        let b = self.body;
        // Zwei Lichtquellen aus den Coverfarben: links oben und rechts unten
        let g1 = (b.x + 40.0, b.y + b.h * 0.30, (b.w * 0.62).max(40.0));
        let g2 = (b.x + b.w - 20.0, b.y + b.h, (b.w * 0.55).max(30.0));
        let data = pm.data_mut();
        for y in px.1..px.3 {
            let ly = (y as f32 + 0.5) / k;
            for x in px.0..px.2 {
                let lx = (x as f32 + 0.5) / k;
                let d = self.dist(lx, ly);
                let c = (0.5 - d * k).clamp(0.0, 1.0);
                let i = (y * w + x) as usize;
                cov[i] = c;
                let mut out = [0f32; 4];
                if c < 1.0 && lift > 0.0 {
                    // Weicher Schatten: nah und fern, nur solange die Karte schwebt
                    let s = |dy: f32, blur: f32, a: f32| {
                        let e = (1.0 - (sd_rect(lx, ly - dy, &b, self.radius) + blur * 0.5) / blur).clamp(0.0, 1.0);
                        a * e * e * (3.0 - 2.0 * e)
                    };
                    let a = (1.0 - (1.0 - s(3.0, 12.0, 0.22)) * (1.0 - s(10.0, 46.0, 0.34))) * lift.min(1.0);
                    out[3] = a * (1.0 - c);
                }
                if c > 0.0 {
                    let lamp = |(gx, gy, r): (f32, f32, f32)| {
                        let q = 1.0 - (((lx - gx) / r).powi(2) + ((ly - gy) / (r * 0.8)).powi(2)).sqrt().min(1.0);
                        q * q * (3.0 - 2.0 * q)
                    };
                    let (l1, l2) = (lamp(g1) * power, lamp(g2) * power * 0.7);
                    // Lichtkante: oben links hell, unten rechts Gegenlicht
                    let mut rim = 0.0;
                    if d > -1.6 {
                        let e = 0.6;
                        let nx = self.dist(lx + e, ly) - self.dist(lx - e, ly);
                        let ny = self.dist(lx, ly + e) - self.dist(lx, ly - e);
                        let facing = -(nx * 0.5 + ny * 0.85) / (nx * nx + ny * ny).sqrt().max(1e-4);
                        rim = (0.06 + 0.20 * facing.max(0.0) + 0.07 * (-facing).max(0.0)) * (1.0 + d / 1.6).clamp(0.0, 1.0);
                    }
                    // Feines Korn gegen Streifen in den dunklen Verläufen
                    let n = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
                    let n = (n ^ (n >> 15)).wrapping_mul(0x2C1B_3C6D);
                    let grain = ((n >> 24) as f32 / 255.0 - 0.5) / 255.0 * 1.6;
                    for j in 0..3 {
                        let v = base[j] + (glow[0][j] - base[j]) * l1 + (glow[1][j] - base[j]) * l2;
                        out[j] = (v + (1.0 - v) * rim + grain).clamp(0.0, 1.0) * c;
                    }
                    out[3] += c;
                }
                let o = &mut data[i * 4..i * 4 + 4];
                let a = (out[3].min(1.0) * 255.0).round();
                o[3] = a as u8;
                for j in 0..3 {
                    o[j] = (out[j] * 255.0).round().min(a) as u8;
                }
            }
        }
        px
    }
}

fn clip(r: Rect, k: f32, w: i32, h: i32) -> (i32, i32, i32, i32) {
    let x0 = ((r.x * k).floor() as i32).clamp(0, w);
    let y0 = ((r.y * k).floor() as i32).clamp(0, h);
    (x0, y0, ((r.x + r.w) * k).ceil().clamp(x0 as f32, w as f32) as i32, ((r.y + r.h) * k).ceil().clamp(y0 as f32, h as f32) as i32)
}

/// Schnelle Unschärfe (zweimal Mittelwert waagerecht und senkrecht) innerhalb von `px`
fn blur(pm: &mut Pixmap, r: usize, px: (i32, i32, i32, i32)) {
    if r == 0 {
        return;
    }
    let w = pm.width() as usize;
    let data = pm.data_mut();
    let (x0, y0, x1, y1) = (px.0 as usize, px.1 as usize, px.2 as usize, px.3 as usize);
    let mut line: Vec<[u8; 4]> = Vec::new();
    let mut pass = |start: usize, step: usize, n: usize, data: &mut [u8]| {
        line.clear();
        line.extend((0..n).map(|i| {
            let p = (start + i * step) * 4;
            [data[p], data[p + 1], data[p + 2], data[p + 3]]
        }));
        let at = |i: isize| if i < 0 || i >= n as isize { [0; 4] } else { line[i as usize] };
        let mut sum = [0i32; 4];
        for i in 0..=r as isize {
            at(i).iter().zip(&mut sum).for_each(|(v, s)| *s += *v as i32);
        }
        let d = (2 * r + 1) as i32;
        for i in 0..n {
            let p = (start + i * step) * 4;
            for c in 0..4 {
                data[p + c] = (sum[c] / d) as u8;
            }
            let (add, sub) = (at(i as isize + r as isize + 1), at(i as isize - r as isize));
            for c in 0..4 {
                sum[c] += add[c] as i32 - sub[c] as i32;
            }
        }
    };
    for _ in 0..2 {
        for y in y0..y1 {
            pass(y * w + x0, 1, x1 - x0, data);
        }
        for x in x0..x1 {
            pass(y0 * w + x, w, y1 - y0, data);
        }
    }
}

/// Alles unter `y` (logisch) ausblenden, über `soft` weich
fn fade_bottom(pm: &mut Pixmap, y: f32, soft: f32, k: f32) {
    let w = pm.width() as usize * 4;
    for (i, row) in pm.data_mut().chunks_exact_mut(w).enumerate() {
        let a = smooth(y, y - soft, i as f32 / k);
        if a < 1.0 {
            row.iter_mut().for_each(|v| *v = (*v as f32 * a) as u8);
        }
    }
}

/// Ebene `src` auf `dst` legen: um `mid` skaliert, mit Deckkraft und nur innerhalb des Körpers
fn blit(dst: &mut Pixmap, src: &Pixmap, cov: &[f32], px: (i32, i32, i32, i32), alpha: f32, zoom: f32, mid: (f32, f32)) {
    let (w, h) = (dst.width() as i32, dst.height() as i32);
    let s = src.data();
    let d = dst.data_mut();
    let plain = (zoom - 1.0).abs() < 0.001;
    let alpha = alpha.clamp(0.0, 1.0);
    for y in px.1..px.3 {
        for x in px.0..px.2 {
            let i = (y * w + x) as usize;
            let m = cov[i] * alpha;
            if m <= 0.0 {
                continue;
            }
            let c: [f32; 4] = if plain {
                std::array::from_fn(|j| s[i * 4 + j] as f32)
            } else {
                let fx = mid.0 + (x as f32 + 0.5 - mid.0) / zoom - 0.5;
                let fy = mid.1 + (y as f32 + 0.5 - mid.1) / zoom - 0.5;
                let (x0, y0) = (fx.floor(), fy.floor());
                let (tx, ty) = (fx - x0, fy - y0);
                let at = |xx: i32, yy: i32, j: usize| {
                    if xx < 0 || yy < 0 || xx >= w || yy >= h {
                        0.0
                    } else {
                        s[((yy * w + xx) * 4) as usize + j] as f32
                    }
                };
                let (x0, y0) = (x0 as i32, y0 as i32);
                std::array::from_fn(|j| {
                    (at(x0, y0, j) * (1.0 - tx) + at(x0 + 1, y0, j) * tx) * (1.0 - ty)
                        + (at(x0, y0 + 1, j) * (1.0 - tx) + at(x0 + 1, y0 + 1, j) * tx) * ty
                })
            };
            if c[3] < 0.5 {
                continue;
            }
            let inv = 1.0 - c[3] * m / 255.0;
            for j in 0..4 {
                let o = &mut d[i * 4 + j];
                *o = (c[j] * m + *o as f32 * inv).round().min(255.0) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::{self, Handle};

    fn live(playing: Option<bool>) -> Live {
        let mut l = Live::new(Handle::fixed(playing.map(|p| player::sample("Ein Lied", "Band", p, None))));
        l.timers = Default::default();
        l
    }

    fn settle(i: &mut Island, l: &Live, c: &Config) {
        for _ in 0..200 {
            i.last = Some(Instant::now() - std::time::Duration::from_millis(16));
            i.advance(l, c, [0.0; BANDS]);
        }
    }

    #[test]
    fn activities_are_ordered_and_follow_the_settings() {
        let c = Config::default();
        let mut l = live(Some(true));
        l.timers.start_timer(now_ms());
        assert_eq!(activities(&l, &c), [Activity::Media, Activity::Timer]);
        l.timers.ringing = true;
        assert_eq!(activities(&l, &c)[0], Activity::Ringing);
        let only = Config { pages: vec![Page::Calc], ..c.clone() };
        assert!(activities(&l, &only).is_empty());
        assert_eq!(Island::default_page(&l, &only), Some(Page::Calc));
        l.timers.ringing = false;
        let timer = Config { quick: vec![Page::Timer, Page::Calc], ..c };
        assert_eq!(activities(&l, &timer), [Activity::Timer, Activity::Calc], "nur, was in der Schnellansicht steht");
    }

    #[test]
    fn short_times_read_well() {
        for (s, want) in [
            (34 * 60, "34 min"),
            (33 * 60 + 1, "34 min"),
            (61, "2 min"),
            (60, "60 s"),
            (42, "42 s"),
            (0, "0 s"),
            (3600, "1 h"),
            (3900, "1 h 05 min"),
        ] {
            assert_eq!(short_time(s * 1000), want);
        }
    }

    #[test]
    fn without_motion_everything_is_in_place_at_once() {
        let mut l = Live::new(Handle::fixed(Some(player::sample("Ein Lied", "Band", true, None))));
        let c = Config::default();
        l.timers.start_timer(now_ms());
        let mut i = Island::default();
        i.advance_by(&l, &c, [0.0; BANDS], 0.0);
        assert!(!i.extra.is_empty() && i.extra.iter().all(|e| e.s.x == 1.0), "Pillen stehen sofort da");
        i.open_page(Page::Timer);
        i.advance_by(&l, &c, [0.0; BANDS], 0.0);
        assert_eq!((i.w.x, i.o.x), (CARD_W, 1.0));
        // Doppeltes Tempo kommt in derselben Zeit weiter
        let run = |f: f32| {
            let mut i = Island::default();
            i.advance_by(&l, &c, [0.0; BANDS], 1.0);
            i.open_page(Page::Timer);
            i.last = Some(Instant::now() - std::time::Duration::from_millis(40));
            i.advance_by(&l, &c, [0.0; BANDS], f);
            i.o.x
        };
        assert!(run(0.5) > run(1.0) * 1.5);
    }

    #[test]
    fn a_started_timer_gets_its_own_pill() {
        let c = Config::default();
        let mut l = live(Some(true));
        let mut i = Island::default();
        settle(&mut i, &l, &c);
        let alone = i.slot();
        l.timers.start_timer(now_ms());
        l.timers.start_pomodoro(now_ms());
        settle(&mut i, &l, &c);
        assert_eq!(i.extra.len(), 2);
        let grown = i.slot() - alone;
        assert!((130.0..200.0).contains(&grown), "Platz für zwei Pillen mit Text: {grown}");
        i.draw(&l, &c, 1.0, 100.0, (0.0, SURFACE_W as f32));
        let hits: Vec<Hit> = i.hits.iter().map(|h| h.1).collect();
        assert_eq!(hits, [Page::Media, Page::Timer, Page::Pomodoro].map(Hit::Open), "jede Pille öffnet ihren Reiter");
        l.timers = Default::default();
        settle(&mut i, &l, &c);
        assert_eq!((i.extra.len(), i.slot()), (0, alone), "am Ende fließt alles zurück");
    }

    #[test]
    fn opens_and_closes_to_exact_sizes_and_frees_its_slot() {
        let c = Config::default();
        let l = live(None);
        let mut i = Island::default();
        settle(&mut i, &l, &c);
        let small = i.slot();
        assert!((20.0..80.0).contains(&small), "{small}");
        i.open_page(Page::Calc);
        settle(&mut i, &l, &c);
        assert_eq!((i.w.x, i.h.x, i.o.x), (CARD_W, i.h.to, 1.0));
        assert_eq!(i.slot(), small, "die Leiste bleibt ruhig, wenn die Karte aufgeht");
        let d = i.draw(&l, &c, 1.0, 200.0, (0.0, SURFACE_W as f32));
        assert!(i.h.x + 40.0 <= SURFACE_H as f32, "Karte samt Schatten passt in die Fläche");
        assert!(d.input[0].h > 300.0);
        i.close();
        settle(&mut i, &l, &c);
        assert_eq!((i.w.x, i.h.x), (small, PILL));
        let hits = {
            i.draw(&l, &c, 1.0, 200.0, (0.0, SURFACE_W as f32));
            i.hits.iter().map(|h| h.1).collect::<Vec<_>>()
        };
        assert_eq!(hits, [Hit::Open(Page::Media)], "nach dem Zuklappen bleibt kein Knopf übrig");
    }

    #[test]
    fn body_has_no_cracks_at_any_moment() {
        // Jedes Bild des Abschnürens und Aufklappens: Der Körper ist im Innern lückenlos deckend.
        let c = Config::default();
        let mut l = live(Some(true));
        let mut i = Island::default();
        settle(&mut i, &l, &c);
        l.timers.start_timer(now_ms());
        for step in 0..70 {
            if step == 35 {
                i.open_page(Page::Media);
            }
            i.last = Some(Instant::now() - std::time::Duration::from_millis(16));
            i.advance(&l, &c, [0.4; BANDS]);
            let d = i.draw(&l, &c, 1.0, 120.0, (0.0, SURFACE_W as f32));
            let w = d.size.0 as usize;
            for (p, cov) in d.argb.chunks_exact(4).zip(&i.scratch) {
                assert!(*cov < 1.0 || p[3] == 255, "Loch im Körper, Bild {step}");
                assert!(p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3], "ungültige Deckkraft, Bild {step}");
            }
            // Zusammenhängend je Zeile: höchstens zwei Abschnitte (zwei Pillen)
            for row in i.scratch.chunks_exact(w) {
                let runs = row.windows(2).filter(|p| p[0] < 0.5 && p[1] >= 0.5).count();
                assert!(runs <= 2, "{runs} Stücke in Bild {step}");
            }
        }
    }

    #[test]
    fn config_roundtrip_and_defaults() {
        let c = Config { pages: vec![Page::Media, Page::Calc], calendar_window: true, quick: vec![Page::Timer], fill: false };
        assert_eq!(Config::parse(&c.json().to_string()), c);
        assert_eq!(Config::parse("kaputt"), Config::default());
        assert!(Config::parse(r#"{"pages":[]}"#).pages.is_empty());
    }

    /// Bilderbogen zum Ansehen: `NOCTA_DUMP_ISLAND=ordner cargo test -p nocta-shell --lib dump_island`
    #[test]
    fn dump_island() {
        let Some(dir) = std::env::var_os("NOCTA_DUMP_ISLAND").map(std::path::PathBuf::from) else { return };
        let mut cover = Pixmap::new(200, 200).unwrap();
        for (i, p) in cover.data_mut().chunks_exact_mut(4).enumerate() {
            let (x, y) = ((i % 200) as f32 / 200.0, (i / 200) as f32 / 200.0);
            let sun = (((x - 0.5).powi(2) + (y - 0.55).powi(2)).sqrt() < 0.24) as u8 as f32;
            p.copy_from_slice(&[(90.0 + 165.0 * y.max(sun)) as u8, (20.0 + 150.0 * sun * (1.2 - y)) as u8, (150.0 - 60.0 * y) as u8, 255]);
        }
        let c = Config::default();
        let mut l = Live::new(Handle::fixed(Some(player::sample("Nachtlicht über Köln", "Lagune", true, Some(cover)))));
        l.timers = Default::default();
        l.slow.lock().unwrap().weather = crate::weather::parse(&serde_json::from_str(crate::weather::SAMPLE).unwrap(), "Köln", 0);
        l.slow.lock().unwrap().place = true;
        let mut i = Island::default();
        settle(&mut i, &l, &c);
        let k = 2.0;
        let shot = |i: &mut Island, l: &Live, name: String| {
            let d = i.draw(l, &c, k, 180.0, (0.0, SURFACE_W as f32));
            let mut px = d.argb;
            // Über ein helles und dunkles Muster legen, damit Kanten auffallen
            for (n, p) in px.chunks_exact_mut(4).enumerate() {
                let (x, y) = (n as i32 % d.size.0, n as i32 / d.size.0);
                let bg = if x * 760 > y * 960 { [120, 90, 60] } else { [150, 160, 190] };
                p.swap(0, 2);
                for j in 0..3 {
                    p[j] = (p[j] as u32 + bg[j] as u32 * (255 - p[3] as u32) / 255).min(255) as u8;
                }
                p[3] = 255;
            }
            let img = Pixmap::from_vec(px, tiny_skia::IntSize::from_wh(d.size.0 as u32, d.size.1 as u32).unwrap()).unwrap();
            img.save_png(dir.join(name)).unwrap();
        };
        let v = [0.9, 0.6, 0.8, 0.4, 0.5];
        let step = |i: &mut Island, l: &Live, ms: u64| {
            i.last = Some(Instant::now() - std::time::Duration::from_millis(ms));
            i.advance(l, &c, v);
            std::thread::sleep(std::time::Duration::from_millis(ms));
        };
        l.timers.start_timer(now_ms());
        for n in 0..16 {
            step(&mut i, &l, 25);
            shot(&mut i, &l, format!("a{n:02}.png"));
        }
        i.open_page(Page::Media);
        for n in 0..20 {
            step(&mut i, &l, 25);
            shot(&mut i, &l, format!("b{n:02}.png"));
        }
        l.timers.start_pomodoro(now_ms());
        for p in Page::ALL {
            i.open_page(p);
            for _ in 0..60 {
                step(&mut i, &l, 16);
            }
            shot(&mut i, &l, format!("p-{}.png", p.id()));
        }
        i.close();
        for n in 0..24 {
            step(&mut i, &l, 25);
            shot(&mut i, &l, format!("c{n:02}.png"));
        }
    }
}
