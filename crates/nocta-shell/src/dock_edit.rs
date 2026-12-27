//! Bearbeiten direkt am Dock (Rechtsklick → „Dock bearbeiten“): Tafel neben dem Dock mit allem,
//! was sich hinzufügen lässt, und den wichtigsten Einstellungen. Die Kacheln selbst verschiebt und
//! entfernt man im Dock (`nocta-dock`); jede Änderung gilt sofort.

use crate::canvas::{fade, Canvas, Fx, Rect, Ui};
use crate::desktop::App;
use crate::dock::{self, Align, Edge, Hide, Look, Pill, MAX_SIZE, MIN_SIZE};
use crate::dock_widgets::{self, Kind};
use crate::live::Live;
use crate::text::Weight;
use nocta_design::tokens;
use nocta_i18n::{pick, tr};
use tiny_skia::Pixmap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hit {
    Done,
    /// Angebot mit dieser Nummer
    Add(usize),
    Size,
    Stretch,
    Edge(Edge),
    Align(Align),
    Hide(Hide),
    /// Fenstervorschau: Lage der Titel-Pille, None = aus
    Preview(Option<Pill>),
    /// Seite „Dock“ in den Einstellungen
    More,
}

/// Was sich ins Dock legen lässt
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub id: String,
    pub label: String,
    /// Name des App-Symbols; leer bei Widgets und Platzhaltern
    pub icon: String,
}

/// Platzhalter, dann Widgets, dann Apps, ohne das, was schon im Dock `items` liegt
pub fn offers(items: &[String], apps: &[App]) -> Vec<Offer> {
    let offer = |id: String, label: &str, icon: &str| Offer { id, label: label.into(), icon: icon.into() };
    let mut out: Vec<Offer> = dock::SPACERS.iter().map(|(id, name)| offer(id.to_string(), tr(name), "")).collect();
    out.extend(Kind::ALL.iter().map(|k| offer(format!("widget:{}", k.id()), k.name(), "")).filter(|o| !items.contains(&o.id)));
    let mut list: Vec<&App> = apps.iter().filter(|a| !a.no_display && !items.contains(&a.id)).collect();
    list.sort_by_key(|a| a.name.to_lowercase());
    out.extend(list.iter().map(|a| offer(a.id.clone(), &a.name, &a.icon)));
    out
}

const PAD: f32 = 20.0;
const HEAD: f32 = 74.0;
const COLS: usize = 6;
const CELL: (f32, f32) = (88.0, 80.0);
/// Kantenlänge der Bilder im Angebot
pub const ICON: f32 = 40.0;
const ROW: f32 = 42.0;
const ROWS: f32 = 5.0;
pub const WIDTH: i32 = 568;

/// Höhe bei `rows` sichtbaren Zeilen Angebot
pub fn height(rows: usize) -> i32 {
    (HEAD + rows as f32 * CELL.1 + 14.0 + ROWS * ROW + PAD - 6.0) as i32
}

/// So viele Zeilen Angebot passen in `room` Pixel Höhe
pub fn rows(room: i32) -> usize {
    (1..=3).rev().find(|r| height(*r) <= room).unwrap_or(1)
}

#[derive(Default)]
pub struct Panel {
    pub look: Look,
    pub offers: Vec<Offer>,
    pub rows: usize,
    /// Dehnbare Platzhalter füllen das gestreckte Dock: Die Ausrichtung ändert dann nichts
    pub filled: bool,
    /// Oberste sichtbare Zeile
    pub scroll: usize,
    pub fx: Fx<Hit>,
    pub hits: Vec<(Rect, Hit)>,
    /// Angebot, das gerade unter dem Zeiger hängt, und wo
    pub carried: Option<(usize, f32, f32)>,
}

impl Panel {
    fn lines(&self) -> usize {
        self.offers.len().div_ceil(COLS)
    }

    /// Angebot um `d` Zeilen weiterschieben
    pub fn scroll_by(&mut self, d: i32) {
        let max = self.lines().saturating_sub(self.rows);
        self.scroll = (self.scroll as i32 + d).clamp(0, max as i32) as usize;
    }

    /// Größe, die der Zeiger an Stelle `x` des Reglers meint
    pub fn size_at(&self, x: f32) -> Option<u32> {
        let r = self.hits.iter().find(|(_, h)| *h == Hit::Size)?.0;
        let v = ((x - r.x) / r.w).clamp(0.0, 1.0);
        // In Zweierschritten, damit die Symbole scharf bleiben
        Some(MIN_SIZE + ((MAX_SIZE - MIN_SIZE) as f32 * v / 2.0).round() as u32 * 2)
    }

    /// Zeichnen; `icon` liefert das Bild eines App-Symbols
    pub fn render(&mut self, k: f32, live: Option<&Live>, icon: impl Fn(&Offer) -> Option<Pixmap>) -> Canvas {
        self.scroll_by(0);
        let t = tokens();
        let (ink, dim) = (t.color("text-primary"), t.color("text-secondary"));
        let body = t.typography.size_body as f32;
        let small = t.typography.size_caption as f32;
        let w = WIDTH as f32;
        let mut cv = Canvas::new(w, height(self.rows) as f32, k);
        self.fx.begin();
        let mut ui = Ui { c: &mut cv, fx: &mut self.fx, hits: Vec::new() };

        ui.c.text(tr("Dock bearbeiten"), t.typography.size_title as f32, Weight::SemiBold, PAD, 28.0, ink);
        ui.c.text(tr("Im Dock ziehen zum Verschieben, × entfernt."), body, Weight::Medium, PAD, 50.0, dim);
        ui.pill(Rect::new(w - PAD - 92.0, 20.0, 92.0, 34.0), tr("Fertig"), Hit::Done, true);

        let x0 = (w - COLS as f32 * CELL.0) / 2.0;
        let first = self.scroll * COLS;
        for (n, o) in self.offers.iter().enumerate().skip(first).take(self.rows * COLS) {
            let (c, l) = ((n - first) % COLS, (n - first) / COLS);
            let cell = Rect::new(x0 + c as f32 * CELL.0, HEAD + l as f32 * CELL.1, CELL.0, CELL.1);
            ui.zone(cell, Hit::Add(n));
            let (hv, pr) = (ui.fx.hovered(Hit::Add(n)), ui.fx.press(Hit::Add(n)));
            if hv > 0.001 {
                ui.c.rrect(cell.scaled(0.9 + 0.06 * hv), t.radius("md") as f32, fade(t.color("state-hover"), hv));
            }
            let carried = self.carried.is_some_and(|c| c.0 == n);
            let r = Rect::new(cell.cx() - ICON / 2.0, cell.y + 10.0, ICON, ICON).scaled(1.0 + 0.05 * hv - 0.08 * pr);
            if !carried {
                picture(ui.c, o, r, hv, live, &icon);
            }
            let label = ui.c.ellipsize(&o.label, small, Weight::Medium, CELL.0 - 10.0);
            ui.c.center(&label, small, Weight::Medium, cell.cx(), cell.y + CELL.1 - 15.0, if carried { fade(ink, 0.35) } else { ink });
        }
        // Wie weit im Angebot
        let lines = self.offers.len().div_ceil(COLS);
        if lines > self.rows {
            let track = self.rows as f32 * CELL.1 - 12.0;
            let part = self.rows as f32 / lines as f32;
            let len = (track * part).max(24.0);
            let at = ui.fx.glide("scroll", self.scroll as f32 / (lines - self.rows) as f32, t.motion.normal, t.motion.ease_out);
            ui.c.rrect(Rect::new(w - 11.0, HEAD + 6.0 + (track - len) * at, 3.0, len), 1.5, fade(ink, 0.35));
        }

        let mut y = HEAD + self.rows as f32 * CELL.1 + 6.0;
        ui.c.rrect(Rect::new(PAD, y, w - 2.0 * PAD, 1.0), 0.0, t.color("divider"));
        y += 8.0 + ROW / 2.0;
        let look = &self.look;
        const LEFT: f32 = PAD + 104.0;
        const PILL: f32 = 100.0;
        let head = |ui: &mut Ui<Hit>, s: &str, y: f32| ui.c.text(s, body, Weight::SemiBold, PAD, y, ink);
        let pill = |n: usize, y: f32| Rect::new(LEFT + n as f32 * (PILL + 8.0), y - 15.0, PILL, 30.0);

        head(&mut ui, tr("Größe"), y);
        let v = (look.size.clamp(MIN_SIZE, MAX_SIZE) - MIN_SIZE) as f32 / (MAX_SIZE - MIN_SIZE) as f32;
        ui.slider(Rect::new(LEFT, y - 3.0, 270.0, 6.0), v, Hit::Size, t.color("accent"));
        ui.c.text(&format!("{} px", look.size), body, Weight::Medium, LEFT + 282.0, y, dim);
        y += ROW;

        head(&mut ui, tr("Position"), y);
        for (n, (e, s)) in [(Edge::Left, tr("Links")), (Edge::Bottom, tr("Unten")), (Edge::Right, tr("Rechts"))].into_iter().enumerate() {
            ui.pill(pill(n, y), s, Hit::Edge(e), look.edge == e);
        }
        ui.pill(pill(3, y), tr("Strecken"), Hit::Stretch, look.stretch);
        y += ROW;

        head(&mut ui, pick("Ausrichtung", "Alignment"), y);
        let names =
            if look.edge == Edge::Bottom { [tr("Links"), tr("Mitte"), tr("Rechts")] } else { [tr("Oben"), tr("Mitte"), tr("Unten")] };
        if self.filled {
            ui.c.text(tr("Freier Platz füllt das Dock schon aus."), body, Weight::Medium, LEFT, y, dim);
        } else {
            for (n, a) in [Align::Start, Align::Center, Align::End].into_iter().enumerate() {
                ui.pill(pill(n, y), names[n], Hit::Align(a), look.align == a);
            }
        }
        y += ROW;

        head(&mut ui, tr("Verstecken"), y);
        for (n, (h, s)) in
            [(Hide::Never, tr("Nie")), (Hide::Auto, tr("Automatisch")), (Hide::Smart, tr("Vor Fenstern"))].into_iter().enumerate()
        {
            ui.pill(pill(n, y), s, Hit::Hide(h), look.hide == h);
        }
        y += ROW;

        head(&mut ui, tr("Vorschau"), y);
        let names = [(Some(Pill::Float), tr("Schwebend")), (Some(Pill::Edge), tr("Auf der Kante")), (None, tr("Aus"))];
        for (n, (p, s)) in names.into_iter().enumerate() {
            ui.pill(pill(n, y), s, Hit::Preview(p), look.preview.then_some(look.pill) == p);
        }
        ui.pill(pill(3, y), tr("Mehr …"), Hit::More, false);

        if let Some((o, x, y)) = self.carried.and_then(|(n, x, y)| Some((self.offers.get(n)?, x, y))) {
            picture(ui.c, o, Rect::new(x - ICON / 2.0, y - ICON / 2.0, ICON, ICON).scaled(1.1), 1.0, live, &icon);
        }
        self.hits = ui.hits;
        cv
    }
}

fn picture(c: &mut Canvas, o: &Offer, r: Rect, hover: f32, live: Option<&Live>, icon: &impl Fn(&Offer) -> Option<Pixmap>) {
    if let Some(k) = o.id.strip_prefix("widget:").and_then(Kind::from_id) {
        dock_widgets::draw(c, k, r, hover, live);
    } else if o.id == dock::SEPARATOR {
        c.rrect(Rect::new(r.cx() - 0.5, r.y + 4.0, 1.5, r.h - 8.0), 0.0, tokens().color("text-secondary"));
    } else if o.id == dock::GAP {
        dock::draw_spacer(c, Rect::new(r.cx() - r.w * 0.28, r.y + 3.0, r.w * 0.56, r.h - 6.0), false, false);
    } else if o.id == dock::FLEX {
        dock::draw_spacer(c, Rect::new(r.cx() - r.w * 0.8, r.y + 3.0, r.w * 1.6, r.h - 6.0), true, false);
    } else if let Some(p) = icon(o) {
        c.image(&p, r, 0.0, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::parse;

    fn app(id: &str) -> App {
        parse(id, &format!("[Desktop Entry]\nType=Application\nName={id}\nExec={id}\n"), "de").unwrap()
    }

    #[test]
    fn offers_leave_out_what_is_in_the_dock_but_never_spacers() {
        let items: Vec<String> = ["b", dock::GAP, "widget:clock"].map(String::from).into();
        let ids: Vec<String> = offers(&items, &[app("c"), app("b"), app("a")]).into_iter().map(|o| o.id).collect();
        assert_eq!(ids[..3], [dock::GAP, dock::FLEX, dock::SEPARATOR]);
        assert!(!ids.iter().any(|i| i == "widget:clock" || i == "b"));
        assert_eq!(ids[ids.len() - 2..], ["a", "c"]);
    }

    #[test]
    fn everything_can_be_hit_and_scrolling_stops_at_the_ends() {
        let apps: Vec<App> = (0..40).map(|i| app(&format!("app{i:02}"))).collect();
        let mut p = Panel { offers: offers(&[], &apps), rows: rows(1000), ..Panel::default() };
        let c = p.render(1.0, None, |_| None);
        assert_eq!((c.pm.width() as i32, c.pm.height() as i32), (WIDTH, height(3)));
        for h in [
            Hit::Done,
            Hit::Add(17),
            Hit::Size,
            Hit::Stretch,
            Hit::Edge(Edge::Left),
            Hit::Align(Align::End),
            Hit::Hide(Hide::Smart),
            Hit::Preview(Some(Pill::Edge)),
            Hit::Preview(None),
            Hit::More,
        ] {
            let r = p.hits.iter().find(|x| x.1 == h).unwrap_or_else(|| panic!("{h:?} fehlt")).0;
            assert!(r.x >= 0.0 && r.x + r.w <= WIDTH as f32 && r.y + r.h <= height(3) as f32, "{h:?} {r:?}");
        }
        assert!(!p.hits.iter().any(|x| x.1 == Hit::Add(18)));
        p.filled = true;
        p.scroll_by(99);
        p.render(1.0, None, |_| None);
        assert!(p.hits.iter().any(|x| x.1 == Hit::Add(p.offers.len() - 1)), "letztes Angebot erreichbar");
        assert!(!p.hits.iter().any(|x| matches!(x.1, Hit::Align(_))), "wirkungslose Auswahl bleibt weg");
        p.scroll_by(-99);
        assert_eq!(p.scroll, 0);
        assert_eq!((p.size_at(-5.0), p.size_at(9999.0)), (Some(MIN_SIZE), Some(MAX_SIZE)));
        assert!(rows(100) == 1 && height(rows(480)) <= 480);
    }
}
