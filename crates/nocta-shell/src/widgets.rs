//! Desktop-Widgets (`nocta-widgets`): welche es gibt, wo sie liegen und wie sie sich zeichnen.
//! Den Glaskörper gibt der Compositor (Namensraum `nocta-widget`), gezeichnet wird nur der Inhalt.
//! Anordnung in `~/.config/nocta/widgets`, Notizen in `~/.local/share/nocta/notes/`.

use crate::canvas::{fade, Canvas, Fx, Rect, Ui};
use crate::live::Live;
use crate::pages::{self, Frame, Hit, Page};
use nocta_design::tokens;
use nocta_i18n::tr;
use serde_json::{json, Value};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Clock,
    Media,
    Weather,
    Calendar,
    Agenda,
    Timer,
    Pomodoro,
    Notes,
    System,
    Calc,
    Build,
}

/// Innenabstand eines Widgets
pub const PAD: f32 = 18.0;
/// Raster beim Verschieben
pub const GRID: i32 = 8;
/// Platz für Leiste (oben) und Dock (unten), den neue Widgets meiden
const TOP: i32 = 56;
const BOTTOM: i32 = 96;

impl Kind {
    pub const ALL: [Kind; 11] = [
        Kind::Clock,
        Kind::Media,
        Kind::Weather,
        Kind::Calendar,
        Kind::Agenda,
        Kind::Timer,
        Kind::Pomodoro,
        Kind::Notes,
        Kind::System,
        Kind::Calc,
        Kind::Build,
    ];

    /// Was man neu hinzufügen kann: „Nocta-Bau“ nur, wo die Bau-VM eingerichtet ist
    pub fn offered() -> impl Iterator<Item = Kind> {
        Kind::ALL.into_iter().filter(|k| *k != Kind::Build || crate::build_vm::installed())
    }

    pub fn id(self) -> &'static str {
        match self {
            Kind::Clock => "clock",
            Kind::Media => "media",
            Kind::Weather => "weather",
            Kind::Calendar => "calendar",
            Kind::Agenda => "agenda",
            Kind::Timer => "timer",
            Kind::Pomodoro => "pomodoro",
            Kind::Notes => "notes",
            Kind::System => "system",
            Kind::Calc => "calc",
            Kind::Build => "build",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Clock => tr("Uhr"),
            Kind::Media => tr("Medien"),
            Kind::Weather => tr("Wetter"),
            Kind::Calendar => tr("Monatsblatt"),
            Kind::Agenda => tr("Termine"),
            Kind::Timer => tr("Timer"),
            Kind::Pomodoro => tr("Pomodoro"),
            Kind::Notes => tr("Notizzettel"),
            Kind::System => tr("Auslastung"),
            Kind::Calc => tr("Taschenrechner"),
            Kind::Build => tr("Nocta-Bau"),
        }
    }

    pub fn from_id(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.id() == s)
    }

    /// Inselseite mit demselben Inhalt
    pub fn page(self) -> Option<Page> {
        Some(match self {
            Kind::Media => Page::Media,
            Kind::Weather => Page::Weather,
            Kind::Agenda => Page::Agenda,
            Kind::Timer => Page::Timer,
            Kind::Pomodoro => Page::Pomodoro,
            Kind::Calc => Page::Calc,
            _ => return None,
        })
    }

    /// Größe samt Innenabstand
    pub fn size(self) -> (i32, i32) {
        let (w, h) = match self {
            Kind::Clock => (228.0, 108.0),
            Kind::Calendar => (228.0, 218.0),
            Kind::Notes => (228.0, 189.0),
            Kind::System => (228.0, 154.0),
            Kind::Build => (pages::WIDTH - 32.0, 134.0),
            Kind::Calc => (264.0, Page::Calc.height()),
            Kind::Agenda => (pages::WIDTH - 32.0, Page::Agenda.height()),
            _ => (pages::WIDTH - 32.0, self.page().map_or(150.0, Page::height)),
        };
        ((w + 2.0 * PAD) as i32, (h + 2.0 * PAD) as i32)
    }

    /// Größe mit allem, was gerade ausgeklappt ist
    pub fn full_size(self, live: &Live) -> (i32, i32) {
        let (w, h) = self.size();
        (w, if self == Kind::Calc && live.math { h + pages::MATH_H as i32 } else { h })
    }

    /// Nimmt Tasten an, wenn man hineinklickt
    pub fn typing(self) -> bool {
        matches!(self, Kind::Notes | Kind::Calc)
    }
}

// ---- Anordnung ----------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: u32,
    pub kind: Kind,
    /// Name des Bildschirms (z. B. `DP-1`)
    pub output: String,
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub items: Vec<Item>,
}

impl Layout {
    pub fn path() -> Option<PathBuf> {
        crate::config_dir().map(|d| d.join("widgets"))
    }

    pub fn load() -> Layout {
        Self::path().and_then(|p| std::fs::read_to_string(p).ok()).map(|s| Self::parse(&s)).unwrap_or_default()
    }

    /// Unbekannte Arten und doppelte Nummern fallen weg
    pub fn parse(s: &str) -> Layout {
        let v: Value = serde_json::from_str(s).unwrap_or_default();
        let mut l = Layout::default();
        for i in v["items"].as_array().into_iter().flatten() {
            let (Some(id), Some(kind)) = (i["id"].as_u64(), i["kind"].as_str().and_then(Kind::from_id)) else { continue };
            let n = |k: &str| i[k].as_i64().unwrap_or(0).clamp(0, 100_000) as i32;
            if l.items.iter().all(|x| x.id as u64 != id) {
                l.items.push(Item { id: id as u32, kind, output: i["output"].as_str().unwrap_or("").into(), x: n("x"), y: n("y") });
            }
        }
        l
    }

    pub fn json(&self) -> Value {
        let items: Vec<Value> =
            self.items.iter().map(|i| json!({"id": i.id, "kind": i.kind.id(), "output": i.output, "x": i.x, "y": i.y})).collect();
        json!({ "items": items })
    }

    pub fn save(&self) -> std::io::Result<()> {
        Self::path().map_or(Ok(()), |p| crate::write_atomic(&p, &self.json().to_string()))
    }

    /// Neues Widget: an `at`, sonst auf den ersten freien Platz (spaltenweise von links oben).
    /// `used`: Nummern, zu denen noch ein alter Notizzettel gehört, werden nicht wiederverwendet.
    pub fn add(&mut self, kind: Kind, output: &str, screen: (i32, i32), at: Option<(i32, i32)>, used: impl Fn(u32) -> bool) -> u32 {
        let id = (1..).find(|n| self.items.iter().all(|i| i.id != *n) && !used(*n)).unwrap_or(u32::MAX);
        let (x, y) = at.map_or_else(|| self.free(kind.size(), output, screen), |p| clamp(p, kind.size(), screen));
        self.items.push(Item { id, kind, output: output.into(), x, y });
        id
    }

    pub fn remove(&mut self, id: u32) {
        self.items.retain(|i| i.id != id);
    }

    fn free(&self, (w, h): (i32, i32), output: &str, (sw, sh): (i32, i32)) -> (i32, i32) {
        let gap = 2 * GRID;
        let hit = |x: i32, y: i32| {
            self.items.iter().filter(|i| i.output == output).any(|i| {
                let (iw, ih) = i.kind.size();
                x < i.x + iw + gap && i.x < x + w + gap && y < i.y + ih + gap && i.y < y + h + gap
            })
        };
        let cols = (4 * GRID..=(sw - w - gap).max(4 * GRID)).step_by(GRID as usize);
        let mut spots = cols.flat_map(|x| (TOP + GRID..=(sh - h - BOTTOM).max(TOP + GRID)).step_by(GRID as usize).map(move |y| (x, y)));
        // Alles voll: leicht versetzt obenauf
        let n = self.items.len() as i32;
        spots.find(|(x, y)| !hit(*x, *y)).unwrap_or_else(|| clamp((4 * GRID + n * 3 * GRID, TOP + GRID + n * 3 * GRID), (w, h), (sw, sh)))
    }
}

/// Stelle eines Widgets: am gespeicherten Platz, ausgeklappt nur so weit höher wie nötig
pub fn place(i: &Item, (_, h): (i32, i32), screen: (i32, i32)) -> (i32, i32) {
    let (x, y) = clamp((i.x, i.y), i.kind.size(), screen);
    (x, y.min((screen.1 - h).max(0)))
}

/// Auf den Bildschirm und ins Raster holen; unter die Leiste, aber gern an jeden Rand
pub fn clamp((x, y): (i32, i32), (w, h): (i32, i32), (sw, sh): (i32, i32)) -> (i32, i32) {
    let snap = |v: i32| (v + GRID / 2).div_euclid(GRID) * GRID;
    (snap(x).clamp(0, (sw - w).max(0)), snap(y).clamp(TOP - GRID, (sh - h).max(TOP - GRID)))
}

// ---- Notizen ------------------------------------------------------------------------------------

/// Text eines Notizzettels mit Schreibmarke (Stelle in Zeichen)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    pub text: String,
    pub caret: usize,
}

const NOTE_MAX: usize = 4000;

impl Note {
    pub fn path(id: u32) -> Option<PathBuf> {
        let base = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
        Some(base.join(format!("nocta/notes/{id}.txt")))
    }

    pub fn load(id: u32) -> Note {
        let text = Self::path(id).and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        Note { caret: text.chars().count(), text }
    }

    pub fn save(&self, id: u32) -> std::io::Result<()> {
        Self::path(id).map_or(Ok(()), |p| crate::write_atomic(&p, &self.text))
    }

    fn byte(&self, at: usize) -> usize {
        self.text.char_indices().nth(at).map_or(self.text.len(), |(b, _)| b)
    }

    pub fn insert(&mut self, s: &str) {
        let room = NOTE_MAX.saturating_sub(self.text.chars().count());
        let s: String = s.replace("\r\n", "\n").chars().filter(|c| *c == '\n' || !c.is_control()).take(room).collect();
        self.text.insert_str(self.byte(self.caret), &s);
        self.caret += s.chars().count();
    }

    pub fn backspace(&mut self) {
        if self.caret > 0 {
            self.caret -= 1;
            self.delete();
        }
    }

    pub fn delete(&mut self) {
        let b = self.byte(self.caret);
        if b < self.text.len() {
            self.text.remove(b);
        }
    }

    pub fn step(&mut self, d: i32) {
        self.caret = self.caret.saturating_add_signed(d as isize).min(self.text.chars().count());
    }

    /// An den Anfang (−1) oder das Ende (+1) der Zeile
    pub fn line_end(&mut self, d: i32) {
        let chars: Vec<char> = self.text.chars().collect();
        while if d < 0 { self.caret > 0 && chars[self.caret - 1] != '\n' } else { self.caret < chars.len() && chars[self.caret] != '\n' } {
            self.caret = self.caret.saturating_add_signed(d as isize);
        }
    }
}

// ---- Zeichnen -----------------------------------------------------------------------------------

/// Bereich des Inhalts in der Widgetfläche
pub fn inner(kind: Kind) -> Rect {
    let (w, h) = kind.size();
    Rect::new(PAD, PAD, w as f32 - 2.0 * PAD, h as f32 - 2.0 * PAD)
}

pub struct View<'a> {
    pub kind: Kind,
    pub live: &'a Live,
    pub frame: Frame,
    pub note: &'a Note,
    /// Schreibt gerade hinein
    pub focus: bool,
    /// Schreibmarke im sichtbaren Teil ihres Blinkens
    pub caret_on: bool,
    /// Wird gezogen
    pub lifted: bool,
}

/// Inhalt eines Widgets; liefert Bild und Klickflächen
pub fn draw(v: &View, fx: &mut Fx<Hit>, k: f32) -> (Canvas, Vec<(Rect, Hit)>) {
    let t = tokens();
    fx.begin();
    let (w, h) = v.kind.size();
    let h = if v.kind == Kind::Calc { h + (pages::MATH_H * pages::math_open(fx, v.live)).round() as i32 } else { h };
    let mut c = Canvas::new(w as f32, h as f32, k);
    let lift = fx.glide("lift", v.lifted as u8 as f32, t.motion.normal, t.motion.ease_out);
    let focus = fx.glide("focus", v.focus as u8 as f32, t.motion.normal, t.motion.ease_out);
    let edge = Rect::new(1.0, 1.0, w as f32 - 2.0, h as f32 - 2.0);
    let radius = t.radius("xl") as f32 - 1.0;
    if v.kind == Kind::Media {
        glow(&mut c, v.live, w as f32, h as f32, radius);
    }
    if lift > 0.0 {
        c.rrect(edge, radius, fade(t.color("text-primary"), 0.07 * lift));
    }
    if focus.max(lift) > 0.0 {
        c.outline(edge, radius, 1.5, fade(t.color("accent"), 0.75 * focus.max(lift)));
    }
    let mut ui = Ui { c: &mut c, fx, hits: Vec::new() };
    let r = inner(v.kind);
    match (v.kind.page(), v.kind) {
        (Some(p), _) => pages::draw(&mut ui, p, r, v.live, &v.frame),
        (_, Kind::Clock) => pages::clock(&mut ui, r),
        (_, Kind::Calendar) => pages::calendar(&mut ui, r, v.live),
        (_, Kind::System) => pages::system(&mut ui, r, v.live),
        (_, Kind::Build) => pages::build(&mut ui, r, v.live, &v.frame),
        _ => {
            pages::note(&mut ui, r, &v.note.text, v.focus.then_some(v.note.caret), v.caret_on);
        }
    }
    let hits = ui.hits;
    (c, hits)
}

/// Farbiger Schein vom Cover hinter dem Medien-Widget
fn glow(c: &mut Canvas, live: &Live, w: f32, h: f32, radius: f32) {
    if live.track.is_none() {
        return;
    }
    let (a, b) = pages::track_colors(live);
    let sk = |c: nocta_design::Color, x: f32| tiny_skia::Color::from_rgba8(c.r, c.g, c.b, (255.0 * x) as u8);
    let k = c.k;
    for (col, x, y, r, s) in [(a, 0.15 * w, 0.3 * h, 0.6 * w, 0.34), (b, w, h, 0.6 * w, 0.26)] {
        let stops = [1.0f32, 0.72, 0.35, 0.1, 0.0];
        let stops = stops.iter().enumerate().map(|(i, v)| tiny_skia::GradientStop::new(i as f32 / 4.0, sk(col, s * v))).collect();
        let (p, spread) = ((x * k, y * k).into(), tiny_skia::SpreadMode::Pad);
        let Some(shader) = tiny_skia::RadialGradient::new(p, p, r * k, stops, spread, tiny_skia::Transform::identity()) else { continue };
        let paint = tiny_skia::Paint { shader, anti_alias: true, ..Default::default() };
        if let Some(path) = crate::icons::rounded(0.0, 0.0, w * k, h * k, (radius + 1.0) * k) {
            c.pm.fill_path(&path, &paint, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::{self, Handle};

    #[test]
    fn layout_roundtrip_ignores_garbage() {
        let l = Layout { items: vec![Item { id: 3, kind: Kind::Notes, output: "DP-1".into(), x: 40, y: 64 }] };
        assert_eq!(Layout::parse(&l.json().to_string()), l);
        let bad = r#"{"items":[{"id":1,"kind":"gibtsnicht"},{"id":2,"kind":"clock","x":-5},{"id":2,"kind":"calc"}]}"#;
        let l = Layout::parse(bad);
        assert_eq!((l.items.len(), l.items[0].kind, l.items[0].x), (1, Kind::Clock, 0));
        assert_eq!(Layout::parse("kaputt"), Layout::default());
    }

    #[test]
    fn new_widgets_find_free_places() {
        for screen in [(1280, 720), (1920, 1080), (3440, 1440)] {
            let mut l = Layout::default();
            for k in [Kind::Clock, Kind::Weather, Kind::Notes, Kind::Media] {
                l.add(k, "A", screen, None, |_| false);
            }
            for (i, a) in l.items.iter().enumerate() {
                let (w, h) = a.kind.size();
                assert!(a.x >= 0 && a.y >= TOP && a.x + w <= screen.0 && a.y + h <= screen.1 - BOTTOM, "{a:?} auf {screen:?}");
                for b in &l.items[i + 1..] {
                    let (bw, bh) = b.kind.size();
                    let apart = a.x + w <= b.x || b.x + bw <= a.x || a.y + h <= b.y || b.y + bh <= a.y;
                    assert!(apart, "{a:?} überlappt {b:?}");
                }
            }
        }
        let mut l = Layout::default();
        assert_eq!(l.add(Kind::Notes, "A", (1920, 1080), None, |n| n < 3), 3, "alte Zettel bleiben unberührt");
        for _ in 0..40 {
            l.add(Kind::Media, "A", (1280, 720), None, |_| false);
        }
        assert!(l.items.iter().all(|i| i.x + i.kind.size().0 <= 1920 && i.y >= TOP - GRID), "auch übervoll bleibt alles sichtbar");
    }

    #[test]
    fn unfolded_widget_moves_up_only_at_the_bottom_edge() {
        let mut i = Item { id: 1, kind: Kind::Calc, output: String::new(), x: 80, y: 80 };
        let (w, h) = i.kind.size();
        assert_eq!(place(&i, (w, h + 68), (1920, 1080)), (80, 80));
        i.y = 1080;
        assert_eq!(place(&i, (w, h + 68), (1920, 1080)).1, 1080 - h - 68);
        assert_eq!(i.y, 1080, "der gespeicherte Platz bleibt");
    }

    #[test]
    fn clamps_to_grid_and_screen() {
        assert_eq!(clamp((-50, 0), (200, 100), (1000, 600)), (0, 48));
        assert_eq!(clamp((995, 900), (200, 100), (1000, 600)), (800, 500));
        assert_eq!(clamp((101, 203), (200, 100), (1000, 600)), (104, 200));
    }

    #[test]
    fn note_editing_handles_umlauts() {
        let mut n = Note::default();
        n.insert("Käse\r\nBrötchen");
        n.step(-8);
        assert_eq!(n.caret, 5);
        n.backspace();
        assert_eq!(n.text, "KäseBrötchen");
        n.line_end(-1);
        n.delete();
        n.insert("k");
        n.line_end(1);
        n.insert("!\u{7}");
        assert_eq!(n.text, "käseBrötchen!");
        n.insert(&"x".repeat(2 * NOTE_MAX));
        assert_eq!(n.text.chars().count(), NOTE_MAX);
    }

    #[test]
    fn every_widget_draws_inside_and_keeps_hits_inside() {
        if crate::text::font(crate::text::Weight::Medium).is_none() {
            return;
        }
        let mut live = Live::new(Handle::fixed(Some(player::sample("Lied", "Band", true, None))));
        live.timers = Default::default();
        live.load = (0..60).map(|i| ((i * 7 % 90) as f32, 40.0 + (i % 5) as f32)).collect();
        live.slow.lock().unwrap().weather = crate::weather::parse(&serde_json::from_str(crate::weather::SAMPLE).unwrap(), "Köln", 0);
        live.slow.lock().unwrap().place = true;
        let note = Note { text: "Milch, Eier und ein ziemlich langer Satz, der umbricht\nZweite Zeile".into(), caret: 5 };
        let dir = std::env::var_os("NOCTA_DUMP_WIDGETS").map(PathBuf::from);
        for kind in Kind::ALL {
            let mut fx = Fx::default();
            let frame = Frame { time: 1.0, levels: [0.8, 0.5, 0.9, 0.4, 0.6] };
            let v = View { kind, live: &live, frame, note: &note, focus: false, caret_on: true, lifted: false };
            let (c, hits) = draw(&v, &mut fx, 2.0);
            let (w, h) = kind.size();
            let ink = c.pm.data().chunks_exact(4).filter(|p| p[3] > 120).count();
            assert!(ink > 300, "{kind:?} zeichnet nichts");
            for (r, hit) in &hits {
                assert!(r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= w as f32 && r.y + r.h <= h as f32, "{kind:?} {hit:?}");
            }
            if let Some(d) = &dir {
                c.pm.save_png(d.join(format!("w-{}.png", kind.id()))).unwrap();
            }
        }
    }

    #[test]
    fn build_widget_offers_only_what_works_now() {
        use crate::build_vm::{End, Job, State, Vm};
        if crate::text::font(crate::text::Weight::Medium).is_none() {
            return;
        }
        let live = Live::new(Handle::fixed(None));
        let now = crate::timers::now_ms() / 1000;
        let job = |end| Job {
            title: "Dock: Der Pfeil zum Verschieben ist nicht mehr abgeschnitten".into(),
            sha: "872e36e".into(),
            test: false,
            step: 3,
            start: now - 12 * 60,
            at: now - 60,
            run: 77,
            end,
        };
        let (all, view, pause, start) = (Hit::BuildView, Hit::BuildView, Hit::BuildPause, Hit::BuildStart);
        let dir = std::env::var_os("NOCTA_DUMP_WIDGETS").map(PathBuf::from);
        for (name, vm, job, want) in [
            ("spiel", Vm::Off, None, vec![all, view, start]),
            ("baut", Vm::On, Some(job(None)), vec![all, view, pause]),
            ("testet", Vm::On, Some(Job { test: true, ..job(None) }), vec![all, view, pause]),
            ("fertig", Vm::On, Some(job(Some(End::Good))), vec![all, view, pause]),
            ("gescheitert", Vm::On, Some(job(Some(End::Bad))), vec![all, view, pause]),
            ("wartet", Vm::On, None, vec![all, view, pause]),
            ("pausiert", Vm::Off, None, vec![all, view, start]),
            ("haelt-an", Vm::Stopping, None, vec![all, view]),
            ("startet-nicht", Vm::Failed, None, vec![all, view, start]),
            ("fehlt", Vm::Missing, None, vec![]),
        ] {
            *live.build.lock().unwrap() = State { vm, job, game: name == "spiel" };
            let frame = Frame { time: 0.0, levels: Default::default() };
            let note = Note::default();
            let v = View { kind: Kind::Build, live: &live, frame, note: &note, focus: false, caret_on: false, lifted: false };
            let (c, hits) = draw(&v, &mut Fx::default(), 2.0);
            assert_eq!(hits.iter().map(|h| h.1).collect::<Vec<_>>(), want, "{name}");
            if let Some(d) = &dir {
                c.pm.save_png(d.join(format!("bau-{name}.png"))).unwrap();
            }
        }
    }
}
