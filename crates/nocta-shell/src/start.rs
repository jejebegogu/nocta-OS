//! Startmenü (D-131): öffnet mit der Super-Taste. Oben die Suche, darunter angeheftete Apps als
//! Kacheln oder alle Apps von A bis Z, unten Konto, Einstellungen, Sperren und Ein/Aus. Wer
//! lostippt, sucht (Treffer und Reihenfolge wie bisher aus `launcher.rs`).
//!
//! Hier stehen Einstellungen (`~/.config/nocta/start.json`), Lage, Zustand und Zeichnen; Fläche,
//! Tastatur und Zeiger bedient `nocta-launcher`.

use crate::canvas::{fade, smooth, Canvas, Fx, Rect, Ui};
use crate::control::PowerAction;
use crate::desktop::App;
use crate::dock::{Align, Edge};
use crate::launcher;
use crate::text::Weight;
use nocta_design::motion::Anim;
use nocta_design::tokens;
use nocta_i18n::tr;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use tiny_skia::Pixmap;

// ---- Einstellungen ------------------------------------------------------------------------------

/// Wo das Startmenü aufgeht
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Position {
    /// Am Dock: mittig darüber, bei seitlichem Dock daneben
    #[default]
    Dock,
    Left,
    Right,
    Center,
}

impl Position {
    pub const ALL: [Position; 4] = [Position::Dock, Position::Left, Position::Right, Position::Center];

    pub fn id(self) -> &'static str {
        match self {
            Position::Dock => "dock",
            Position::Left => "left",
            Position::Right => "right",
            Position::Center => "center",
        }
    }
    pub fn from_id(s: &str) -> Option<Position> {
        Position::ALL.into_iter().find(|p| p.id() == s)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    pub position: Position,
    /// Angeheftete Apps (Desktop-IDs); `None`: noch nie geändert, es gilt die Vorgabe
    pub pinned: Option<Vec<String>>,
}

impl Config {
    fn path() -> Option<PathBuf> {
        crate::config_dir().map(|d| d.join("start.json"))
    }

    pub fn load() -> Config {
        let text = Self::path().and_then(|p| std::fs::read_to_string(p).ok());
        text.and_then(|s| serde_json::from_str(&s).ok()).map(|v| Config::from_json(&v)).unwrap_or_default()
    }

    /// Unbekanntes und Fehlendes wird zur Vorgabe
    pub fn from_json(v: &Value) -> Config {
        Config {
            position: v["position"].as_str().and_then(Position::from_id).unwrap_or_default(),
            pinned: v["pinned"].as_array().map(|l| l.iter().filter_map(Value::as_str).map(str::to_string).collect()),
        }
    }

    pub fn json(&self) -> Value {
        let mut v = json!({"position": self.position.id()});
        if let Some(p) = &self.pinned {
            v["pinned"] = json!(p);
        }
        v
    }

    pub fn save(&self) -> std::io::Result<()> {
        Self::path().map_or(Ok(()), |p| crate::write_atomic(&p, &format!("{:#}\n", self.json())))
    }
}

/// Vorgabe: was im Dock liegt, dann das Übliche, soweit installiert
pub fn default_pins(apps: &[App], dock: &[String]) -> Vec<String> {
    const USUAL: &[&str] = &[
        "umbra",
        "firefox-esr",
        "nocta-files",
        "nocta-notes",
        "nocta-battlemap",
        "nocta-store",
        "nocta-settings",
        "nocta-terminal",
        "thunderbird",
        "nocta-tasks",
        "steam",
        "com.spotify.Client",
        "com.discordapp.Discord",
        "md.obsidian.Obsidian",
        "nocta-whatsapp",
        "claude",
        "featherpad",
        "galculator",
        "qimgv",
        "mpv",
    ];
    let mut out: Vec<String> = Vec::new();
    for id in dock.iter().map(String::as_str).chain(USUAL.iter().copied()) {
        if !out.iter().any(|x| x == id) && apps.iter().any(|a| a.id == id && !a.no_display) {
            out.push(id.to_string());
        }
    }
    out.truncate(COLS * GRID_ROWS);
    out
}

// ---- Lage ---------------------------------------------------------------------------------------

/// Abstand zu Dock, Leiste und Bildschirmrand
const GAP: i32 = 10;

/// Was auf dem Bildschirm schon Platz braucht (Koordinaten ab der Bildschirmecke)
#[derive(Clone, Copy, Debug)]
pub struct Room {
    pub screen: (i32, i32),
    /// Unterkante der oberen Leiste, 0 ohne
    pub top: i32,
    pub edge: Edge,
    pub align: Align,
    /// Sichtbares Dock als (x, y, Breite, Höhe)
    pub dock: Option<(i32, i32, i32, i32)>,
}

/// Linke obere Ecke und Höhe des Menüs. Weicht Leiste und Dock aus und wird auf kleinen
/// Bildschirmen niedriger.
pub fn place(pos: Position, r: &Room) -> (i32, i32, i32) {
    let (sw, sh) = r.screen;
    let (mut left, mut right, top, mut bottom) = (GAP, sw - GAP, r.top + GAP, sh - GAP);
    if let Some((x, y, w, _)) = r.dock {
        match r.edge {
            Edge::Bottom => bottom = y - GAP,
            Edge::Left => left = x + w + GAP,
            Edge::Right => right = x - GAP,
        }
    }
    let h = HEIGHT.min(bottom - top).max(MIN_HEIGHT);
    let (x_end, y_end) = ((right - WIDTH).max(left), (bottom - h).max(top));
    let (x_mid, y_mid) = (((sw - WIDTH) / 2).clamp(left, x_end), ((sh - h) / 2).clamp(top, y_end));
    let along = |start: i32, mid: i32, end: i32| match r.align {
        Align::Start => start,
        Align::Center => mid,
        Align::End => end,
    };
    let (x, y) = match (pos, r.edge) {
        (Position::Dock, Edge::Bottom) => (along(left, x_mid, x_end), y_end),
        (Position::Dock, Edge::Left) => (left, along(top, y_mid, y_end)),
        (Position::Dock, Edge::Right) => (x_end, along(top, y_mid, y_end)),
        (Position::Left, _) => (left, y_end),
        (Position::Right, _) => (x_end, y_end),
        (Position::Center, _) => (x_mid, y_mid),
    };
    (x, y, h)
}

// ---- Zustand ------------------------------------------------------------------------------------

pub const WIDTH: i32 = 640;
pub const HEIGHT: i32 = 524;
const MIN_HEIGHT: i32 = 320;
const PAD: f32 = 16.0;
const FIELD: f32 = 48.0;
const HEAD: f32 = 44.0;
const FOOT: f32 = 60.0;
pub const COLS: usize = 6;
const GRID_ROWS: usize = 3;
const CELL_H: f32 = 108.0;
/// Kantenlänge der Symbole auf Kacheln und in Listen
pub const TILE_ICON: u32 = 48;
pub const LIST_ICON: u32 = 28;
const ROW: f32 = 44.0;
const LETTER: f32 = 30.0;
const MENU_W: f32 = 236.0;
const MENU_ROW: f32 = 34.0;
/// Ab so vielen Punkten wird aus dem Klick ein Ziehen
const DRAG: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hit {
    /// App (Stelle in `Start::apps`)
    App(usize),
    AllApps,
    Pinned,
    Account,
    Settings,
    Lock,
    /// Ein/Aus auf- bzw. zuklappen
    Power,
    Action(usize),
    /// Zeile im Rechtsklick-Menü
    Menu(usize),
    /// Fläche des Rechtsklick-Menüs zwischen den Zeilen
    MenuBody,
}

/// Was nach einem Klick oder Tastendruck außerhalb des Menüs zu tun ist
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    Launch(usize),
    Power(PowerAction),
    Settings(&'static str),
    PinStart(usize, bool),
    PinDock(usize, bool),
    /// Reihenfolge der Kacheln geändert
    SavePins,
}

const POWER: [(&str, PowerAction); 3] = [
    (PowerAction::Suspend.label(), PowerAction::Suspend),
    (PowerAction::Reboot.label(), PowerAction::Reboot),
    (PowerAction::PowerOff.label(), PowerAction::PowerOff),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Home,
    All,
    Search,
}

enum Row {
    Letter(char),
    App(usize),
}

struct Menu {
    app: usize,
    x: f32,
    y: f32,
}

struct Drag {
    app: usize,
    from: (f32, f32),
    at: (f32, f32),
    moving: bool,
}

pub struct Start {
    pub apps: Vec<App>,
    /// Angeheftet, als Desktop-IDs
    pub pins: Vec<String>,
    pub dock: Vec<String>,
    pub user: String,
    pub height: f32,
    pub fx: Fx<Hit>,
    query: String,
    all: bool,
    /// Auswahl per Tastatur oder Zeiger; auf der Startseite erst nach der ersten Pfeiltaste
    sel: Option<usize>,
    scroll: [f32; 3],
    power: bool,
    menu: Option<Menu>,
    drag: Option<Drag>,
    pointer: (f32, f32),
    zones: Vec<(Rect, Hit)>,
    /// Gleitende Plätze der Kacheln beim Umsortieren
    spots: HashMap<usize, (Anim, Anim)>,
    intro: Anim,
}

/// Sortierschlüssel: Umlaute wie ihr Grundbuchstabe
fn fold(s: &str) -> String {
    s.to_lowercase().replace('ä', "a").replace('ö', "o").replace('ü', "u").replace('ß', "ss")
}

fn letter(name: &str) -> char {
    fold(name).chars().next().filter(|c| c.is_alphabetic()).map_or('#', |c| c.to_ascii_uppercase())
}

impl Start {
    pub fn new(apps: Vec<App>, pins: Vec<String>, dock: Vec<String>, user: String, query: String) -> Start {
        let m = &tokens().motion;
        let mut s = Start {
            apps,
            pins,
            dock,
            user,
            height: HEIGHT as f32,
            fx: Fx::default(),
            query: String::new(),
            all: false,
            sel: None,
            scroll: [0.0; 3],
            power: false,
            menu: None,
            drag: None,
            pointer: (-1.0, -1.0),
            zones: Vec::new(),
            spots: HashMap::new(),
            intro: Anim::new(0.0, 1.0, m.open + m.normal, [0.0, 0.0, 1.0, 1.0]),
        };
        s.type_text(&query);
        s
    }

    /// Startet die Einblendung (beim ersten Bild, damit das Laden nichts davon verschluckt)
    pub fn begin(&mut self) {
        let m = &tokens().motion;
        self.intro = Anim::new(0.0, 1.0, m.open + m.normal, [0.0, 0.0, 1.0, 1.0]);
    }

    pub fn page(&self) -> Page {
        match (self.query.is_empty(), self.all) {
            (false, _) => Page::Search,
            (true, true) => Page::All,
            (true, false) => Page::Home,
        }
    }

    fn index(&self, id: &str) -> Option<usize> {
        self.apps.iter().position(|a| a.id == id && !a.no_display)
    }

    /// Apps der Seite in Anzeigereihenfolge
    pub fn list(&self, page: Page) -> Vec<usize> {
        match page {
            Page::Home => self.pins.iter().filter_map(|id| self.index(id)).collect(),
            Page::All => {
                // Suche ohne Text liefert alle Apps, aber keine Einstellungsseiten
                let mut v: Vec<usize> =
                    (0..self.apps.len()).filter(|i| !self.apps[*i].no_display && launcher::score(&self.apps[*i], "").is_some()).collect();
                v.sort_by_key(|i| (letter(&self.apps[*i].name) == '#', fold(&self.apps[*i].name)));
                v
            }
            Page::Search => launcher::search(&self.apps, &self.query).iter().filter_map(|a| self.index(&a.id)).collect(),
        }
    }

    /// Zeilen der Listen: bei „Alle Apps“ mit Buchstaben dazwischen
    fn rows(&self, page: Page) -> Vec<Row> {
        let mut last = None;
        let mut out = Vec::new();
        for i in self.list(page) {
            let l = letter(&self.apps[i].name);
            if page == Page::All && last != Some(l) {
                out.push(Row::Letter(l));
                last = Some(l);
            }
            out.push(Row::App(i));
        }
        out
    }

    /// Sichtbarer Bereich der Kacheln bzw. Liste
    fn view(&self, page: Page) -> Rect {
        let top = PAD + FIELD + if page == Page::Search { 10.0 } else { HEAD };
        Rect::new(PAD, top, WIDTH as f32 - 2.0 * PAD, self.height - FOOT - top)
    }

    fn content(&self, page: Page) -> f32 {
        match page {
            Page::Home => self.list(page).len().div_ceil(COLS) as f32 * CELL_H,
            _ => self.rows(page).iter().map(|r| if matches!(r, Row::App(_)) { ROW } else { LETTER }).sum(),
        }
    }

    /// Lage des n-ten Eintrags im Inhalt (oben, unten)
    fn span(&self, page: Page, n: usize) -> (f32, f32) {
        if page == Page::Home {
            let y = (n / COLS) as f32 * CELL_H;
            return (y, y + CELL_H);
        }
        let (mut y, mut k) = (0.0, 0);
        for r in self.rows(page) {
            match r {
                Row::Letter(_) => y += LETTER,
                Row::App(_) if k == n => return (y, y + ROW),
                Row::App(_) => {
                    k += 1;
                    y += ROW;
                }
            }
        }
        (y, y)
    }

    fn scroll_to(&mut self, y: f32) {
        let p = self.page();
        self.scroll[p as usize] = y.clamp(0.0, (self.content(p) - self.view(p).h).max(0.0));
    }

    fn select(&mut self, n: usize) {
        let page = self.page();
        self.sel = Some(n);
        let (y0, y1) = self.span(page, n);
        // Der Buchstabe über der ersten App einer Gruppe bleibt mit im Bild
        let above = if page == Page::All { LETTER } else { 0.0 };
        let (now, h) = (self.scroll[page as usize], self.view(page).h);
        self.scroll_to(now.min(y0 - above).max(y1 - h));
    }

    // ---- Tastatur ----

    pub fn type_text(&mut self, t: &str) {
        if t.is_empty() || t.chars().any(char::is_control) || (self.query.is_empty() && t.trim().is_empty()) {
            return;
        }
        self.query.push_str(t);
        self.searched();
    }

    pub fn backspace(&mut self, word: bool) {
        if word {
            let kept = self.query.trim_end();
            self.query = kept.rfind(' ').map_or(String::new(), |i| kept[..=i].to_string());
        } else {
            self.query.pop();
        }
        self.searched();
    }

    fn searched(&mut self) {
        self.menu = None;
        self.scroll[Page::Search as usize] = 0.0;
        self.sel = (!self.query.is_empty()).then_some(0);
    }

    pub fn show_all(&mut self, on: bool) {
        self.all = on;
        self.sel = None;
        self.menu = None;
        self.query.clear();
        self.scroll[Page::All as usize] = 0.0;
    }

    pub fn toggle_all(&mut self) {
        self.show_all(!self.all);
    }

    /// Pfeiltasten
    pub fn step(&mut self, dx: i32, dy: i32) {
        let page = self.page();
        let n = self.list(page).len() as i32;
        if n == 0 || (page != Page::Home && dy == 0) {
            return;
        }
        let by = if page == Page::Home { dx + dy * COLS as i32 } else { dy };
        let to = match self.sel {
            None => 0,
            // In der letzten, halb vollen Reihe landet man auf der letzten Kachel
            Some(s) if dy > 0 && s as i32 + by >= n && s as i32 / COLS as i32 != (n - 1) / COLS as i32 => n - 1,
            Some(s) if (0..n).contains(&(s as i32 + by)) => s as i32 + by,
            Some(s) if dy.abs() > 1 => (s as i32 + by).clamp(0, n - 1),
            Some(s) => s as i32,
        };
        self.select(to.clamp(0, n - 1) as usize);
    }

    /// Eingabetaste
    pub fn enter(&self) -> Option<Do> {
        self.list(self.page()).get(self.sel?).map(|i| Do::Launch(*i))
    }

    /// Escape: erst das Offene zuklappen; `false`, wenn das ganze Menü zugehen soll
    pub fn escape(&mut self) -> bool {
        if self.drag.take().is_some() || self.menu.take().is_some() {
            return true;
        }
        std::mem::take(&mut self.power)
    }

    // ---- Zeiger ----

    fn at(&self, x: f32, y: f32) -> Option<Hit> {
        crate::canvas::hit_at(&self.zones, x, y).map(|h| h.1)
    }

    pub fn motion(&mut self, x: f32, y: f32) {
        let was = self.pointer;
        self.pointer = (x, y);
        if let Some(d) = &mut self.drag {
            d.at = (x, y);
            d.moving |= (x - d.from.0).hypot(y - d.from.1) > DRAG;
            if d.moving {
                self.fx.pressed = None;
                self.fx.hover = None;
                self.reorder();
                return;
            }
        }
        self.fx.hover = self.at(x, y);
        // In Listen folgt die Auswahl dem Zeiger, aber nur wenn er sich wirklich bewegt
        if let (Some(Hit::App(i)), true, true) = (self.fx.hover, was != (x, y), self.page() != Page::Home && self.menu.is_none()) {
            self.sel = self.list(self.page()).iter().position(|k| *k == i);
        }
    }

    pub fn leave(&mut self) {
        self.pointer = (-1.0, -1.0);
        self.fx.hover = None;
        self.fx.pressed = None;
    }

    pub fn press(&mut self, x: f32, y: f32) {
        self.motion(x, y);
        let hit = self.at(x, y);
        self.fx.pressed = hit;
        if !matches!(hit, Some(Hit::Menu(_) | Hit::MenuBody)) {
            // Klick neben das Rechtsklick-Menü schließt nur dieses
            if self.menu.take().is_some() {
                self.fx.pressed = None;
                return;
            }
        }
        if let (Some(Hit::App(app)), Page::Home) = (hit, self.page()) {
            self.drag = Some(Drag { app, from: (x, y), at: (x, y), moving: false });
        }
    }

    pub fn release(&mut self, x: f32, y: f32) -> Option<Do> {
        let pressed = self.fx.pressed.take();
        if self.drag.take().is_some_and(|d| d.moving) {
            self.motion(x, y);
            return Some(Do::SavePins);
        }
        let hit = self.at(x, y).filter(|h| Some(*h) == pressed)?;
        match hit {
            Hit::App(i) => return Some(Do::Launch(i)),
            Hit::AllApps => self.show_all(true),
            Hit::Pinned => self.show_all(false),
            Hit::Account => return Some(Do::Settings("System")),
            Hit::Settings => return Some(Do::Settings("")),
            Hit::Lock => return Some(Do::Power(PowerAction::Lock)),
            Hit::Power => self.power = !self.power,
            Hit::Action(i) => return POWER.get(i).map(|p| Do::Power(p.1)),
            Hit::Menu(row) => {
                let app = self.menu.take()?.app;
                let id = &self.apps[app].id;
                return Some(match row {
                    0 => Do::Launch(app),
                    1 => Do::PinStart(app, !self.pins.contains(id)),
                    _ => Do::PinDock(app, !self.dock.contains(id)),
                });
            }
            Hit::MenuBody => {}
        }
        None
    }

    /// Rechtsklick auf eine App
    pub fn context(&mut self, x: f32, y: f32) {
        self.menu = match self.at(x, y) {
            // Einstellungsseiten aus der Suche lassen sich nicht anheften
            Some(Hit::App(app)) if launcher::score(&self.apps[app], "").is_some() => {
                Some(Menu { app, x: x.min(WIDTH as f32 - MENU_W - 8.0), y: y.min(self.height - 3.0 * MENU_ROW - 20.0) })
            }
            _ => None,
        };
    }

    pub fn wheel(&mut self, dy: f32) {
        self.menu = None;
        let p = self.page();
        self.scroll_to(self.scroll[p as usize] + dy);
    }

    /// App an- oder abheften; die Kacheln rücken nach
    pub fn pin(&mut self, app: usize, on: bool) {
        let id = self.apps[app].id.clone();
        self.pins.retain(|p| *p != id);
        if on {
            self.pins.push(id);
        }
        self.scroll_to(self.scroll[self.page() as usize]);
    }

    /// Gezogene Kachel an die Stelle unter dem Zeiger setzen
    fn reorder(&mut self) {
        let Some(d) = &self.drag else { return };
        let v = self.view(Page::Home);
        let n = self.list(Page::Home).len();
        let col = ((d.at.0 - v.x) / (v.w / COLS as f32)).clamp(0.0, COLS as f32 - 1.0) as usize;
        let row = ((d.at.1 - v.y + self.scroll[0]) / CELL_H).max(0.0) as usize;
        let to = (row * COLS + col).min(n.saturating_sub(1));
        // Nicht installierte Apps bleiben in der Datei, zählen hier aber nicht mit
        let Some(target) = self.list(Page::Home).get(to).map(|i| self.apps[*i].id.clone()) else { return };
        let id = self.apps[d.app].id.clone();
        let (Some(from), Some(to)) = (self.pins.iter().position(|p| *p == id), self.pins.iter().position(|p| *p == target)) else {
            return;
        };
        let moved = self.pins.remove(from);
        self.pins.insert(to, moved);
    }

    // ---- Zeichnen ----

    /// `icon(App, Kantenlänge)` liefert das Symbol, `None` solange es noch lädt. Zweiter Wert:
    /// es bewegt sich noch etwas.
    pub fn draw(&mut self, k: f32, mut icon: impl FnMut(&App, u32) -> Option<Pixmap>) -> (Canvas, bool) {
        let t = tokens();
        let m = &t.motion;
        let mut fx = std::mem::take(&mut self.fx);
        fx.begin();
        let mut c = Canvas::new(WIDTH as f32, self.height, k);
        let page = self.page();
        let mut zones = Vec::new();
        // 0 Startseite, 1 alle Apps: die Seiten schieben sich aneinander vorbei
        let side = fx.glide("seite", if self.all { 1.0 } else { 0.0 }, m.slow, m.ease_out);
        let intro = self.intro.value();
        fx.moving |= !self.intro.done();
        if page == Page::Search {
            self.draw_list(&mut c, &mut fx, &mut zones, Page::Search, (0.0, 1.0), &mut icon);
        } else {
            if side < 0.999 {
                let mut own = Vec::new();
                self.draw_home(&mut c, &mut fx, &mut own, (-60.0 * side, 1.0 - side), intro, &mut icon);
                if !self.all {
                    zones = own;
                }
            }
            if side > 0.001 {
                let mut own = Vec::new();
                self.draw_list(&mut c, &mut fx, &mut own, Page::All, (60.0 * (1.0 - side), side), &mut icon);
                if self.all {
                    zones = own;
                }
            }
        }
        // Was über den sichtbaren Bereich hinausgescrollt ist, verschwindet weich
        let v = self.view(page);
        clip_rows(&mut c, v.y, v.y + v.h, self.scroll[page as usize] > 0.5, 14.0);
        for z in &mut zones {
            let (y0, y1) = (z.0.y.max(v.y), (z.0.y + z.0.h).min(v.y + v.h));
            (z.0.y, z.0.h) = (y0, (y1 - y0).max(0.0));
        }
        let mut ui = Ui { c: &mut c, fx: &mut fx, hits: zones };
        self.draw_field(&mut ui);
        if page != Page::Search {
            self.draw_head(&mut ui);
        }
        self.draw_foot(&mut ui);
        self.draw_drag(&mut ui, &mut icon);
        self.draw_menu(&mut ui);
        self.zones = ui.hits;
        // Beim Blättern liegt etwas anderes unter dem ruhenden Zeiger
        if self.pointer.0 >= 0.0 && fx.hover.is_some() {
            fx.hover = self.at(self.pointer.0, self.pointer.1);
        }
        let moving = fx.moving;
        self.fx = fx;
        (c, moving)
    }

    /// Suchfeld: eingelassenes Glas mit Lupe
    fn draw_field(&self, ui: &mut Ui<Hit>) {
        let t = tokens();
        let r = Rect::new(PAD, PAD, WIDTH as f32 - 2.0 * PAD, FIELD);
        ui.c.rrect(r, t.radius("lg") as f32, fade(t.color("surface-sunken"), 0.45));
        ui.c.outline(r, t.radius("lg") as f32, 1.0, t.color("border"));
        let (lx, cy) = (r.x + 23.0, r.cy());
        let on = ui.fx.glide("lupe", if self.query.is_empty() { 0.0 } else { 1.0 }, t.motion.normal, t.motion.ease_out);
        let lens = crate::canvas::mix(t.color("text-secondary"), t.color("accent"), on);
        ui.c.arc(lx, cy - 1.5, 6.5, 0.0, 1.0, 1.75, lens);
        ui.c.line(&[(lx + 4.8, cy + 3.3), (lx + 9.0, cy + 7.5)], 1.75, lens);
        let (tx, size) = (lx + 22.0, t.typography.size_body_lg as f32 + 1.0);
        let max = r.x + r.w - tx - 16.0;
        let mut shown = self.query.as_str();
        // Bei langem Text bleibt das Ende sichtbar
        while ui.c.width(shown, size, Weight::Medium) > max {
            shown = &shown[shown.chars().next().map_or(0, char::len_utf8)..];
        }
        if self.query.is_empty() {
            ui.c.text(tr("Apps und Einstellungen suchen"), size, Weight::Medium, tx, cy, t.color("text-tertiary"));
        } else {
            ui.c.text(shown, size, Weight::Medium, tx, cy, t.color("text-primary"));
        }
        let end = if self.query.is_empty() { tx - 3.0 } else { tx + ui.c.width(shown, size, Weight::Medium) + 1.5 };
        ui.c.rrect(Rect::new(end, cy - 10.0, 2.0, 20.0), 1.0, t.color("accent"));
    }

    fn draw_head(&self, ui: &mut Ui<Hit>) {
        let t = tokens();
        let cy = PAD + FIELD + HEAD / 2.0 + 3.0;
        let title = if self.all { tr("Alle Apps") } else { tr("Angeheftet") };
        ui.c.text(title, t.typography.size_body as f32, Weight::SemiBold, PAD + 8.0, cy, t.color("text-secondary"));
        let (label, hit) = if self.all { (tr("Angeheftet"), Hit::Pinned) } else { (tr("Alle Apps"), Hit::AllApps) };
        let w = ui.c.width(label, t.typography.size_body as f32, Weight::SemiBold) + 28.0;
        ui.pill(Rect::new(WIDTH as f32 - PAD - w, cy - 13.0, w, 26.0), label, hit, false);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_home(
        &mut self,
        c: &mut Canvas,
        fx: &mut Fx<Hit>,
        zones: &mut Vec<(Rect, Hit)>,
        (dx, alpha): (f32, f32),
        intro: f32,
        icon: &mut impl FnMut(&App, u32) -> Option<Pixmap>,
    ) {
        let t = tokens();
        let m = &t.motion;
        let v = self.view(Page::Home);
        let scroll = fx.glide("blättern-start", self.scroll[0], m.normal, m.ease_out);
        let list = self.list(Page::Home);
        let cell = v.w / COLS as f32;
        if list.is_empty() {
            let size = t.typography.size_body as f32;
            let col = fade(t.color("text-tertiary"), alpha);
            c.center(tr("Noch nichts angeheftet"), size, Weight::SemiBold, v.cx() + dx, v.y + 90.0, col);
            c.center(tr("Rechtsklick auf eine App, dann „An Startmenü anheften“"), size, Weight::Medium, v.cx() + dx, v.y + 112.0, col);
        }
        self.spots.retain(|i, _| list.contains(i));
        for (n, i) in list.iter().enumerate() {
            let to = ((n % COLS) as f32 * cell, (n / COLS) as f32 * CELL_H);
            let s = self.spots.entry(*i).or_insert_with(|| (Anim::still(to.0), Anim::still(to.1)));
            s.0.retarget(to.0, m.slow, m.ease_spring);
            s.1.retarget(to.1, m.slow, m.ease_spring);
            fx.moving |= !s.0.done() || !s.1.done();
            // Kacheln tauchen nacheinander auf, von oben links nach unten rechts
            let late = 0.045 * (n % COLS + n / COLS) as f32;
            let p = if intro >= 1.0 { 1.0 } else { smooth(late, late + 0.6, intro) };
            let r = Rect::new(v.x + s.0.value() + dx, v.y + s.1.value() - scroll + 18.0 * (1.0 - p), cell, CELL_H);
            if r.y > v.y + v.h || r.y + r.h < v.y {
                continue;
            }
            zones.push((r, Hit::App(*i)));
            if self.drag.as_ref().is_some_and(|d| d.moving && d.app == *i) {
                // Freier Platz: Umriss, wo die Kachel landet
                c.outline(r.grow(-8.0), t.radius("lg") as f32, 1.5, fade(t.color("accent"), 0.5));
                continue;
            }
            let (hv, pr) = (fx.hovered(Hit::App(*i)), fx.press(Hit::App(*i)));
            let ic = icon(&self.apps[*i], TILE_ICON);
            tile(c, r, &self.apps[*i].name, ic.as_ref(), hv, pr, self.sel == Some(n), alpha * p);
        }
    }

    fn draw_list(
        &mut self,
        c: &mut Canvas,
        fx: &mut Fx<Hit>,
        zones: &mut Vec<(Rect, Hit)>,
        page: Page,
        (dx, alpha): (f32, f32),
        icon: &mut impl FnMut(&App, u32) -> Option<Pixmap>,
    ) {
        let t = tokens();
        let m = &t.motion;
        let v = self.view(page);
        let key = if page == Page::All { "blättern-alle" } else { "blättern-suche" };
        let scroll = fx.glide(key, self.scroll[page as usize], m.normal, m.ease_out);
        let rows = self.rows(page);
        let size = t.typography.size_body_lg as f32;
        if rows.is_empty() {
            c.center(tr("Nichts gefunden"), size, Weight::Medium, v.cx() + dx, v.y + 60.0, fade(t.color("text-tertiary"), alpha));
            return;
        }
        // Auswahlmarke gleitet zwischen den Zeilen
        if let Some(n) = self.sel.filter(|_| self.page() == page) {
            let y = fx.glide(if page == Page::All { "marke-alle" } else { "marke-suche" }, self.span(page, n).0, m.normal, m.ease_out);
            let r = Rect::new(v.x + dx, v.y + y - scroll + 2.0, v.w, ROW - 4.0);
            c.rrect(r, t.radius("md") as f32, fade(t.color("state-selected"), alpha));
            c.outline(r, t.radius("md") as f32, 1.0, fade(t.color("accent"), 0.35 * alpha));
        }
        let (mut y, mut n) = (v.y - scroll, 0);
        for row in rows {
            let h = if matches!(row, Row::App(_)) { ROW } else { LETTER };
            let r = Rect::new(v.x + dx, y, v.w, h);
            y += h;
            let seen = r.y < v.y + v.h && r.y + r.h > v.y;
            match row {
                Row::Letter(l) => {
                    if seen {
                        let col = fade(t.color("accent"), alpha);
                        c.text(&l.to_string(), t.typography.size_body as f32, Weight::SemiBold, r.x + 12.0, r.cy() + 3.0, col);
                        c.rrect(Rect::new(r.x + 32.0, r.cy() + 3.0, r.w - 44.0, 1.0), 0.0, fade(t.color("divider"), alpha));
                    }
                }
                Row::App(i) => {
                    let selected = self.sel == Some(n) && self.page() == page;
                    n += 1;
                    if !seen {
                        continue;
                    }
                    zones.push((r, Hit::App(i)));
                    let pr = fx.press(Hit::App(i));
                    let at = Rect::new(r.x + 12.0, r.cy() - LIST_ICON as f32 / 2.0, LIST_ICON as f32, LIST_ICON as f32);
                    if let Some(p) = icon(&self.apps[i], LIST_ICON) {
                        c.image(&p, at.scaled(1.0 - 0.1 * pr), 0.0, alpha);
                    }
                    let col = if selected { t.color("text-primary") } else { t.color("text-secondary") };
                    let name = c.ellipsize(&self.apps[i].name, size, Weight::Medium, r.w - 130.0);
                    c.text(&name, size, Weight::Medium, r.x + 52.0, r.cy(), fade(col, alpha));
                    if selected {
                        let col = fade(t.color("text-tertiary"), alpha);
                        c.right(tr("Enter"), t.typography.size_caption as f32, Weight::Medium, r.x + r.w - 14.0, r.cy(), col);
                    }
                }
            }
        }
    }

    fn draw_foot(&self, ui: &mut Ui<Hit>) {
        let t = tokens();
        let m = &t.motion;
        let (w, top) = (WIDTH as f32, self.height - FOOT);
        let cy = top + FOOT / 2.0 + 1.0;
        let (ink, dim) = (t.color("text-primary"), t.color("text-secondary"));
        ui.c.rrect(Rect::new(PAD, top, w - 2.0 * PAD, 1.0), 0.0, t.color("divider"));
        let open = ui.fx.glide("ein-aus", if self.power { 1.0 } else { 0.0 }, m.slow, m.ease_out);
        // Konto: Kreis mit Anfangsbuchstabe und Name
        let size = t.typography.size_body as f32;
        let name = ui.c.ellipsize(&self.user, size, Weight::SemiBold, 180.0);
        let chip = Rect::new(PAD, cy - 20.0, 46.0 + ui.c.width(&name, size, Weight::SemiBold) + 14.0, 40.0);
        ui.zone(chip, Hit::Account);
        let hv = ui.fx.hovered(Hit::Account);
        ui.c.rrect(chip, 20.0, fade(ink, 0.10 * hv));
        ui.c.circle(chip.x + 20.0, cy, 15.0, t.color("accent"));
        let initial: String = self.user.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
        ui.c.center(&initial, size, Weight::SemiBold, chip.x + 20.0, cy, t.color("text-on-accent"));
        ui.c.text(&name, size, Weight::SemiBold, chip.x + 44.0, cy, ink);
        // Rechts: Einstellungen, Sperren, Ein/Aus. Aufgeklappt stehen dort die drei Aktionen,
        // damit ein einzelner Fehlklick nichts ausschaltet.
        let x = w - PAD - 20.0;
        let (z, hv) = ui.round(x, cy, 18.0, Hit::Power, None);
        let col = crate::canvas::mix(dim, ink, hv);
        if open < 0.5 {
            power_glyph(ui.c, x, cy, z * (1.0 - open), fade(col, 1.0 - 2.0 * open));
        } else {
            let s = 5.5 * z * open;
            let col = fade(col, 2.0 * open - 1.0);
            ui.c.line(&[(x - s, cy - s), (x + s, cy + s)], 1.75, col);
            ui.c.line(&[(x + s, cy - s), (x - s, cy + s)], 1.75, col);
        }
        if open < 0.99 && !self.power {
            let slide = 24.0 * open;
            let (z, hv) = ui.round(x - 44.0 - slide, cy, 18.0, Hit::Lock, None);
            lock_glyph(ui.c, x - 44.0 - slide, cy, z, fade(crate::canvas::mix(dim, ink, hv), 1.0 - open));
            let (z, hv) = ui.round(x - 88.0 - slide, cy, 18.0, Hit::Settings, None);
            gear_glyph(ui.c, x - 88.0 - slide, cy, z, fade(crate::canvas::mix(dim, ink, hv), 1.0 - open));
        }
        if self.power {
            let mut right = x - 28.0 + 40.0 * (1.0 - open);
            for (i, (label, a)) in POWER.iter().enumerate().rev() {
                let label = tr(label);
                let pw = ui.c.width(label, size, Weight::SemiBold) + 28.0 + 22.0;
                let r = Rect::new(right - pw, cy - 16.0, pw, 32.0);
                right -= pw + 8.0;
                let hit = Hit::Action(i);
                ui.zone(r, hit);
                let (hv, pr) = (ui.fx.hovered(hit), ui.fx.press(hit));
                let r = r.scaled(1.0 + 0.03 * hv - 0.05 * pr);
                let off = *a == PowerAction::PowerOff;
                let (base, over) = if off { (t.color("danger"), t.color("text-on-danger")) } else { (ink, ink) };
                ui.c.rrect(r, r.h / 2.0, fade(base, (if off { 0.18 + 0.72 * hv } else { 0.10 + 0.12 * hv }) * open));
                let col = if off { crate::canvas::mix(base, over, hv) } else { ink };
                crate::pages::glyph(ui.c, a.glyph(), r.x + 14.0 + 8.0, r.cy(), 0.85, fade(col, open));
                ui.c.center(label, size, Weight::SemiBold, r.cx() + 11.0, r.cy(), fade(col, open));
            }
        }
    }

    /// Gezogene Kachel am Zeiger, etwas größer als die anderen
    fn draw_drag(&self, ui: &mut Ui<Hit>, icon: &mut impl FnMut(&App, u32) -> Option<Pixmap>) {
        let Some(d) = self.drag.as_ref().filter(|d| d.moving) else { return };
        let s = TILE_ICON as f32;
        let r = Rect::new(d.at.0 - s / 2.0, d.at.1 - s / 2.0, s, s).scaled(1.15);
        if let Some(p) = icon(&self.apps[d.app], TILE_ICON) {
            ui.c.image(&p, r, 0.0, 0.95);
        }
    }

    fn draw_menu(&self, ui: &mut Ui<Hit>) {
        let t = tokens();
        let Some(menu) = &self.menu else { return };
        let id = &self.apps[menu.app].id;
        let rows = [
            tr("Öffnen"),
            if self.pins.contains(id) { tr("Vom Startmenü lösen") } else { tr("An Startmenü anheften") },
            if self.dock.contains(id) { tr("Aus dem Dock entfernen") } else { tr("Im Dock behalten") },
        ];
        let body = Rect::new(menu.x, menu.y, MENU_W, rows.len() as f32 * MENU_ROW + 12.0);
        ui.zone(body, Hit::MenuBody);
        ui.c.rrect(Rect::new(body.x, body.y + 3.0, body.w, body.h).grow(2.0), t.radius("lg") as f32, fade(t.color("belly"), 0.9));
        ui.c.rrect(body, t.radius("lg") as f32, crate::canvas::mix(t.color("background"), t.color("text-tertiary"), 0.14));
        ui.c.outline(body, t.radius("lg") as f32, 1.0, t.color("border"));
        for (i, label) in rows.iter().enumerate() {
            let r = Rect::new(body.x + 6.0, body.y + 6.0 + i as f32 * MENU_ROW, body.w - 12.0, MENU_ROW);
            ui.zone(r, Hit::Menu(i));
            let hv = ui.fx.hovered(Hit::Menu(i));
            // Füllung wächst von links, wie in den Menüs der Shell
            ui.c.rrect(
                Rect::new(r.x, r.y + 2.0, r.w * (0.35 + 0.65 * hv), r.h - 4.0),
                t.radius("md") as f32,
                fade(t.color("state-hover"), hv),
            );
            ui.c.text(label, t.typography.size_body as f32, Weight::Medium, r.x + 10.0 + 2.0 * hv, r.cy(), t.color("text-primary"));
        }
    }
}

/// Kachel: Symbol mit Name darunter; Hover hebt sie an
#[allow(clippy::too_many_arguments)]
fn tile(c: &mut Canvas, r: Rect, name: &str, icon: Option<&Pixmap>, hover: f32, press: f32, selected: bool, alpha: f32) {
    let t = tokens();
    let plate = r.grow(-3.0).scaled(0.96 + 0.04 * hover);
    let radius = t.radius("lg") as f32;
    if selected {
        c.rrect(plate, radius, fade(t.color("state-selected"), alpha));
        c.outline(plate, radius, 1.0, fade(t.color("accent"), 0.5 * alpha));
    } else if hover > 0.001 {
        c.rrect(plate, radius, fade(t.color("state-hover"), hover * alpha));
    }
    let s = TILE_ICON as f32;
    let at = Rect::new(r.cx() - s / 2.0, r.y + 16.0 - 3.0 * hover + 2.0 * press, s, s).scaled(1.0 + 0.06 * hover - 0.10 * press);
    if let Some(p) = icon {
        c.image(p, at, 0.0, alpha);
    }
    let size = t.typography.size_body as f32 - 0.5;
    for (i, l) in label_lines(name, |s| c.width(s, size, Weight::Medium) <= r.w - 6.0).iter().enumerate() {
        let l = c.ellipsize(l, size, Weight::Medium, r.w - 6.0);
        c.center(&l, size, Weight::Medium, r.cx(), r.y + 79.0 + 15.0 * i as f32, fade(t.color("text-primary"), alpha));
    }
}

/// Name auf höchstens zwei Zeilen: getrennt wird hinter einem Leerzeichen oder Bindestrich, so
/// spät wie möglich. Passt schon das erste Wort nicht, bleibt es bei einer (gekürzten) Zeile.
fn label_lines(name: &str, fits: impl Fn(&str) -> bool) -> Vec<&str> {
    if fits(name) {
        return vec![name];
    }
    let cut = name.char_indices().filter(|(_, c)| matches!(c, ' ' | '-')).map(|(i, _)| i + 1);
    match cut.filter(|&i| i < name.len() && fits(name[..i].trim_end())).last() {
        Some(i) => vec![name[..i].trim_end(), name[i..].trim_start()],
        None => vec![name],
    }
}

/// Alles außerhalb von `y0..y1` löschen; an den Rändern weich, oben nur wenn dort etwas weitergeht
pub(crate) fn clip_rows(c: &mut Canvas, y0: f32, y1: f32, above: bool, soft: f32) {
    let (k, w) = (c.k, c.pm.width() as usize * 4);
    for (y, row) in c.pm.data_mut().chunks_exact_mut(w).enumerate() {
        let y = (y as f32 + 0.5) / k;
        let top = if above { (y - y0) / soft } else { y - y0 };
        let a = top.min((y1 - y) / soft).clamp(0.0, 1.0);
        if a <= 0.0 {
            row.fill(0);
        } else if a < 1.0 {
            row.iter_mut().for_each(|v| *v = (*v as f32 * a) as u8);
        }
    }
}

fn power_glyph(c: &mut Canvas, x: f32, y: f32, s: f32, col: nocta_design::Color) {
    c.arc(x, y + 0.5 * s, 7.0 * s, 0.11, 0.89, 1.75, col);
    c.line(&[(x, y - 8.0 * s), (x, y - 1.0 * s)], 1.75, col);
}

fn lock_glyph(c: &mut Canvas, x: f32, y: f32, s: f32, col: nocta_design::Color) {
    c.outline(Rect::new(x - 6.5 * s, y - 1.5 * s, 13.0 * s, 9.5 * s), 2.5 * s, 1.75, col);
    c.line(&[(x - 4.0 * s, y - 1.5 * s), (x - 4.0 * s, y - 4.0 * s)], 1.75, col);
    c.line(&[(x + 4.0 * s, y - 1.5 * s), (x + 4.0 * s, y - 4.0 * s)], 1.75, col);
    c.arc(x, y - 4.0 * s, 4.0 * s, -0.25, 0.25, 1.75, col);
}

fn gear_glyph(c: &mut Canvas, x: f32, y: f32, s: f32, col: nocta_design::Color) {
    c.arc(x, y, 2.6 * s, 0.0, 1.0, 1.75, col);
    c.arc(x, y, 5.8 * s, 0.0, 1.0, 1.75, col);
    for i in 0..8 {
        let (sin, cos) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
        c.line(&[(x + cos * 6.6 * s, y + sin * 6.6 * s), (x + cos * 8.2 * s, y + sin * 8.2 * s)], 2.4, col);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_names_break_between_words() {
        let fits = |s: &str| s.chars().count() <= 12;
        assert_eq!(label_lines("Dateien", fits), ["Dateien"]);
        assert_eq!(label_lines("LibreOffice Writer", fits), ["LibreOffice", "Writer"]);
        assert_eq!(label_lines("Nocta-Terminal", fits), ["Nocta-", "Terminal"]);
        assert_eq!(label_lines("Aufgabenverwaltung", fits), ["Aufgabenverwaltung"]);
        assert_eq!(label_lines("Übergrößenträger für alles", fits), ["Übergrößenträger für alles"]);
    }

    fn app(id: &str, name: &str) -> App {
        crate::desktop::parse(id, &format!("[Desktop Entry]\nType=Application\nName={name}\nExec={id}\n"), "de").unwrap()
    }

    fn start(n: usize) -> Start {
        let apps: Vec<App> = (0..n).map(|i| app(&format!("a{i}"), &format!("App {i:02}"))).collect();
        let pins = apps.iter().map(|a| a.id.clone()).collect();
        let mut s = Start::new(apps, pins, Vec::new(), "Test".into(), String::new());
        s.intro = Anim::still(1.0);
        s
    }

    fn paint(s: &mut Start) -> Canvas {
        s.draw(1.0, |_, px| Pixmap::new(px, px)).0
    }

    fn zone(s: &Start, h: Hit) -> (f32, f32) {
        let r = s.zones.iter().find(|z| z.1 == h).unwrap_or_else(|| panic!("{h:?} fehlt")).0;
        (r.cx(), r.cy())
    }

    fn click(s: &mut Start, h: Hit) -> Option<Do> {
        paint(s);
        let (x, y) = zone(s, h);
        s.press(x, y);
        s.release(x, y)
    }

    #[test]
    fn placement_follows_dock_and_setting() {
        let mut r = Room { screen: (3440, 1440), top: 38, edge: Edge::Bottom, align: Align::Center, dock: Some((1400, 1366, 640, 66)) };
        assert_eq!(place(Position::Dock, &r), ((3440 - WIDTH) / 2, 1356 - HEIGHT, HEIGHT));
        assert_eq!(place(Position::Left, &r).0, GAP);
        assert_eq!(place(Position::Right, &r).0, 3440 - GAP - WIDTH);
        assert_eq!(place(Position::Center, &r).1, (1440 - HEIGHT) / 2);
        // Dock links: daneben statt darunter, auch in der Ecke
        (r.edge, r.dock) = (Edge::Left, Some((8, 300, 66, 800)));
        assert_eq!(place(Position::Dock, &r), (84, (1440 - HEIGHT) / 2, HEIGHT));
        assert_eq!(place(Position::Left, &r), (84, 1430 - HEIGHT, HEIGHT));
        (r.edge, r.dock, r.align) = (Edge::Right, Some((3366, 300, 66, 800)), Align::End);
        assert_eq!(place(Position::Dock, &r), (3356 - WIDTH, 1430 - HEIGHT, HEIGHT));
        // Verstecktes Dock braucht keinen Platz
        (r.edge, r.dock, r.align) = (Edge::Bottom, None, Align::Center);
        assert_eq!(place(Position::Dock, &r).1, 1430 - HEIGHT);
        // Kleiner Bildschirm: niedriger, aber unter der Leiste
        let small = Room { screen: (800, 480), top: 38, dock: Some((200, 410, 400, 62)), ..r };
        let (_, y, h) = place(Position::Dock, &small);
        assert_eq!((y, y + h), (48, 400));
    }

    #[test]
    fn config_roundtrip_and_defaults() {
        let c = Config { position: Position::Right, pinned: Some(vec!["a".into()]) };
        assert_eq!(Config::from_json(&c.json()), c);
        assert_eq!(Config::from_json(&json!({"position": "quatsch"})), Config::default());
        let apps = [app("nocta-files", "Dateien"), app("eigene", "Eigene"), app("mpv", "mpv")];
        assert_eq!(default_pins(&apps, &["eigene".into(), "weg".into()]), ["eigene", "nocta-files", "mpv"]);
    }

    #[test]
    fn typing_searches_and_enter_launches() {
        let mut s = start(20);
        assert_eq!(s.enter(), None, "ohne Auswahl startet nichts");
        s.type_text(" ");
        assert_eq!(s.page(), Page::Home, "Leerzeichen allein sucht nicht");
        s.type_text("app 1");
        assert_eq!(s.page(), Page::Search);
        assert_eq!(s.enter(), Some(Do::Launch(10)));
        s.step(0, 1);
        assert_eq!(s.enter(), Some(Do::Launch(11)));
        s.backspace(true);
        assert_eq!(s.query, "app ");
        s.backspace(true);
        assert_eq!(s.page(), Page::Home);
    }

    #[test]
    fn arrows_walk_the_grid() {
        let mut s = start(COLS + 2);
        s.step(0, 1);
        assert_eq!(s.sel, Some(0));
        s.step(1, 0);
        s.step(0, 1);
        assert_eq!(s.sel, Some(COLS + 1));
        s.step(0, 1);
        assert_eq!(s.sel, Some(COLS + 1), "unten ist Schluss");
        s.sel = Some(COLS - 1);
        s.step(0, 1);
        assert_eq!(s.sel, Some(COLS + 1), "halb volle Reihe: letzte Kachel");
    }

    #[test]
    fn all_apps_are_grouped_and_keep_the_selection_in_view() {
        let mut s = start(40);
        s.apps.extend([app("u", "Übersicht"), app("z", "7-Zip")]);
        s.show_all(true);
        let l = s.list(Page::All);
        assert_eq!((l[40], l[41]), (40, 41), "Ü bei U, Ziffern zuletzt");
        assert_eq!(s.rows(Page::All).iter().filter(|r| matches!(r, Row::Letter(_))).count(), 3);
        for _ in 0..41 {
            s.step(0, 1);
        }
        s.step(0, 1);
        let (y0, y1) = s.span(Page::All, s.sel.unwrap());
        let sc = s.scroll[1];
        assert!(s.sel == Some(41) && y0 >= sc && y1 <= sc + s.view(Page::All).h + 0.1);
    }

    #[test]
    fn power_needs_two_clicks() {
        let mut s = start(3);
        paint(&mut s);
        assert!(!s.zones.iter().any(|z| matches!(z.1, Hit::Action(_))));
        assert_eq!(click(&mut s, Hit::Power), None);
        s.fx = Fx::default();
        assert_eq!(click(&mut s, Hit::Action(2)), Some(Do::Power(PowerAction::PowerOff)));
        assert!(s.escape(), "Escape klappt erst Ein/Aus zu");
        assert!(!s.escape());
    }

    #[test]
    fn dragging_a_tile_reorders_instead_of_launching() {
        let mut s = start(8);
        paint(&mut s);
        let (a, b) = (zone(&s, Hit::App(0)), zone(&s, Hit::App(2)));
        s.press(a.0, a.1);
        s.motion(b.0, b.1);
        assert_eq!(s.release(b.0, b.1), Some(Do::SavePins));
        assert_eq!(&s.pins[..4], ["a1", "a2", "a0", "a3"]);
        s.spots.clear();
        assert_eq!(click(&mut s, Hit::App(1)), Some(Do::Launch(1)));
    }

    #[test]
    fn context_menu_pins_and_unpins() {
        let mut s = start(3);
        paint(&mut s);
        let (x, y) = zone(&s, Hit::App(1));
        s.context(x, y);
        assert_eq!(click(&mut s, Hit::Menu(1)), Some(Do::PinStart(1, false)));
        s.pin(1, false);
        assert_eq!(s.pins, ["a0", "a2"]);
        // Klick daneben schließt nur das Menü
        paint(&mut s);
        s.context(x, y);
        s.press(20.0, 20.0);
        assert!(s.menu.is_none() && s.release(20.0, 20.0).is_none());
    }

    #[test]
    fn scrolled_out_rows_do_not_cover_field_or_footer() {
        let mut s = start(60);
        s.show_all(true);
        s.wheel(300.0);
        let c = paint(&mut s);
        let v = s.view(Page::All);
        for (r, h) in &s.zones {
            assert!(!matches!(h, Hit::App(_)) || r.h == 0.0 || (r.y >= v.y - 0.1 && r.y + r.h <= v.y + v.h + 0.1), "{r:?}");
        }
        assert_eq!(c.pm.pixel(0, 0).unwrap().alpha(), 0, "Ecke transparent");
    }
}
