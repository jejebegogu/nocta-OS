//! Dock: schwebende Glasleiste mit angehefteten und laufenden Apps und kleinen Widgets.
//!
//! Aussehen und Verhalten ([`Look`]) stehen in `~/.config/nocta/dock.json`, der Inhalt in
//! `~/.config/nocta/dock` (eine Zeile je Kachel: Desktop-ID, `widget:NAME` oder `---`). Jeder
//! Bildschirm kann dasselbe Dock zeigen oder ein eigenes bekommen ([`Screens`], D-104).
//!
//! Klick auf eine App ohne Fenster startet sie; mit Fenster übernimmt der Compositor
//! (`activate_app`): aktives Fenster minimieren, sonst nach vorn holen oder zurückholen.

use crate::canvas::{fade, Canvas, Rect};
use crate::desktop::App;
use crate::dock_widgets::Kind;
use nocta_design::tokens;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use tiny_skia::{Pixmap, Transform};

/// Fenster laut Compositor-IPC.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Win {
    pub app_id: String,
    pub focused: bool,
    pub minimized: bool,
    /// Fenstertitel: Ersatz, wenn zur app_id keine Starterdatei passt (z. B. zenity-Dialog
    /// „Steam installer“ → Steam)
    pub title: String,
    /// Fläche in globalen Koordinaten: x, y, Breite, Höhe
    pub rect: (i32, i32, i32, i32),
}

/// App eines Fensters: über die app_id; passt nur eine versteckte Starterdatei (NoDisplay, z. B.
/// org.gnome.Zenity) oder keine, zählt der Titel (zenity-Dialog „Steam installer“ → Steam).
/// Mehrere Treffer: genaueste Zuordnung zuerst (Desktop-ID vor Programmname), außer der Titel
/// nennt genau eine der passenden Apps (Installer im Terminal: „Steam installieren“).
fn app_for<'a>(apps: &'a [App], w: &Win) -> Option<&'a App> {
    let titled =
        apps.iter().find(|a| !a.no_display && a.matches(&w.app_id) && !w.title.is_empty() && a.name.eq_ignore_ascii_case(w.title.trim()));
    if titled.is_some() {
        return titled;
    }
    // Gleiche ID geht vor (Rang 0): Eine andere App kann dasselbe Programm starten („Erste
    // Schritte“ ist `nocta-settings --welcome`)
    let by_id = apps.iter().filter_map(|a| Some((a, a.match_rank(&w.app_id)?))).min_by_key(|(a, r)| (a.no_display, *r)).map(|(a, _)| a);
    match by_id {
        Some(a) if !a.no_display => Some(a),
        hidden => app_by_title(apps, &w.title).or(hidden),
    }
}

/// App zu einem Fenster ohne passende Starterdatei über den Titel finden: Das erste Wort des
/// Titels ist der Name einer App (mindestens drei Zeichen, Groß-/Kleinschreibung egal).
fn app_by_title<'a>(apps: &'a [App], title: &str) -> Option<&'a App> {
    let first = title.split_whitespace().next()?.trim_matches(|c: char| !c.is_alphanumeric());
    if first.chars().count() < 3 {
        return None;
    }
    // Name, erstes Wort des Namens („Steam (Runtime)“), Desktop-ID oder Programmname
    apps.iter().filter(|a| !a.no_display).find(|a| {
        let name_first = a.name.split_whitespace().next().unwrap_or("");
        a.name.eq_ignore_ascii_case(first) || name_first.eq_ignore_ascii_case(first) || a.matches(first)
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Eindeutiger Schlüssel (Desktop-ID oder `window:<app_id>`).
    pub key: String,
    pub app: Option<App>,
    pub label: String,
    pub icon: String,
    /// `app_id`s der Fenster dieser App (leer: läuft nicht).
    pub windows: Vec<String>,
    pub focused: bool,
    pub pinned: bool,
    pub tile: Tile,
}

/// Was auf einer Kachel liegt
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tile {
    App,
    Widget(Kind),
    /// Schmaler Strich zwischen zwei Gruppen
    Separator,
}

impl Entry {
    fn plain(key: String, label: &str, tile: Tile) -> Entry {
        Entry { key, app: None, label: label.into(), icon: String::new(), windows: Vec::new(), focused: false, pinned: true, tile }
    }

    pub fn running(&self) -> bool {
        !self.windows.is_empty()
    }
}

/// Zeile für einen Trennstrich im Dock-Inhalt
pub const SEPARATOR: &str = "---";
const WIDGET: &str = "widget:";
/// Schlüssel des Trennstrichs, den das Dock selbst vor die nur laufenden Apps setzt
pub const RUNNING: &str = "sep:running";

/// Belegte Kacheln in der eingestellten Reihenfolge, dahinter laufende, nicht angeheftete Apps.
pub fn entries(items: &[String], apps: &[App], wins: &[Win]) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    for (i, id) in items.iter().enumerate() {
        if id == SEPARATOR {
            out.push(Entry::plain(format!("sep:{i}"), "Trennstrich", Tile::Separator));
        } else if let Some(name) = id.strip_prefix(WIDGET) {
            if let Some(k) = Kind::from_id(name) {
                out.push(Entry::plain(id.clone(), k.name(), Tile::Widget(k)));
            }
        } else if let Some(a) = apps.iter().find(|a| &a.id == id) {
            out.push(Entry { app: Some(a.clone()), icon: a.icon.clone(), ..Entry::plain(a.id.clone(), &a.name, Tile::App) });
        }
    }
    let own_items = out.len();
    for w in wins.iter().filter(|w| !w.app_id.is_empty()) {
        let own = app_for(apps, w);
        let idx = out.iter().position(|e| {
            e.app.as_ref().is_some_and(|a| match own {
                // Pinned-Eintrag derselben App, auch wenn mehrere Starterdateien passen
                Some(o) => {
                    // Andere Starterdatei: nur ein angepinnter Eintrag, der mindestens so genau
                    // passt, und nicht, wenn der Fenstertitel die eigene App nennt (Installer)
                    o.id == a.id
                        || (e.pinned
                            && !o.no_display
                            && !o.name.eq_ignore_ascii_case(w.title.trim())
                            && a.match_rank(&w.app_id).is_some_and(|r| o.match_rank(&w.app_id).is_some_and(|ro| r <= ro)))
                }
                None => false,
            }) || e.key == format!("window:{}", w.app_id)
        });
        let idx = match idx {
            Some(i) => i,
            None => {
                let app = own.cloned();
                out.push(Entry {
                    key: app.as_ref().map(|a| a.id.clone()).unwrap_or_else(|| format!("window:{}", w.app_id)),
                    label: app.as_ref().map(|a| a.name.clone()).unwrap_or_else(|| w.app_id.clone()),
                    icon: app.as_ref().map(|a| a.icon.clone()).unwrap_or_else(|| w.app_id.clone()),
                    app,
                    windows: Vec::new(),
                    focused: false,
                    pinned: false,
                    tile: Tile::App,
                });
                out.len() - 1
            }
        };
        out[idx].windows.push(w.app_id.clone());
        out[idx].focused |= w.focused && !w.minimized;
    }
    if own_items > 0 && out.len() > own_items && out[own_items - 1].tile != Tile::Separator {
        out.insert(own_items, Entry::plain(RUNNING.into(), "", Tile::Separator));
    }
    out
}

// ---- Einstellungen ------------------------------------------------------------------------------

/// Auswahl mit festem Namen in der Datei
macro_rules! choice {
    ($(#[$doc:meta])* $name:ident { $($(#[$vdoc:meta])* $v:ident = $id:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub enum $name { $($(#[$vdoc])* $v),+ }
        impl $name {
            pub fn id(self) -> &'static str {
                match self { $($name::$v => $id),+ }
            }
            pub fn from_id(s: &str) -> Option<$name> {
                match s { $($id => Some($name::$v),)+ _ => None }
            }
        }
    };
}

choice! {
    /// Bildschirmrand, an dem das Dock liegt
    Edge { #[default] Bottom = "bottom", Left = "left", Right = "right" }
}
choice! {
    /// Lage entlang des Rands
    Align { Start = "start", #[default] Center = "center", End = "end" }
}
choice! {
    Hide {
        #[default] Never = "never",
        /// Immer weg, bis der Zeiger den Rand berührt
        Auto = "auto",
        /// Nur weg, solange ein Fenster an seiner Stelle liegt
        Smart = "smart",
    }
}
choice! {
    /// Verhältnis zu den Fenstern, wenn das Dock stehen bleibt
    Windows {
        /// Platz freihalten: Fenster liegen zwischen Dock und Leiste
        #[default] Beside = "beside",
        /// Dock liegt über den Fenstern
        Under = "under",
        /// Fenster liegen über dem Dock; am Rand kommt es nach vorn
        Over = "over",
    }
}
choice! {
    /// Welche laufenden, nicht angehefteten Apps erscheinen
    Running { #[default] All = "all", /** nur Fenster auf diesem Bildschirm */ Screen = "screen", Off = "off" }
}
choice! {
    Screens {
        /// Nur auf dem Hauptbildschirm
        #[default] Primary = "primary",
        /// Dasselbe Dock auf jedem Bildschirm
        Mirror = "mirror",
        /// Jeder Bildschirm hat sein eigenes
        Own = "own",
    }
}

/// Symbolgröße in Pixeln
pub const MIN_SIZE: u32 = 28;
pub const MAX_SIZE: u32 = 96;

/// Aussehen und Verhalten eines Docks
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub size: u32,
    pub edge: Edge,
    pub align: Align,
    pub stretch: bool,
    pub hide: Hide,
    pub windows: Windows,
    pub running: Running,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            size: tokens().dock.icon_size,
            edge: Edge::default(),
            align: Align::default(),
            stretch: false,
            hide: Hide::default(),
            windows: Windows::default(),
            running: Running::default(),
        }
    }
}

impl Look {
    /// Unbekanntes und Fehlendes wird zur Vorgabe
    pub fn from_json(v: &Value) -> Look {
        let d = Look::default();
        let s = |k: &str| v[k].as_str().unwrap_or("");
        Look {
            size: v["size"].as_f64().map_or(d.size, |n| n.round().clamp(MIN_SIZE as f64, MAX_SIZE as f64) as u32),
            edge: Edge::from_id(s("edge")).unwrap_or_default(),
            align: Align::from_id(s("align")).unwrap_or_default(),
            stretch: v["stretch"].as_bool().unwrap_or(false),
            hide: Hide::from_id(s("hide")).unwrap_or_default(),
            windows: Windows::from_id(s("windows")).unwrap_or_default(),
            running: Running::from_id(s("running")).unwrap_or_default(),
        }
    }

    pub fn json(&self) -> Value {
        json!({
            "size": self.size, "edge": self.edge.id(), "align": self.align.id(), "stretch": self.stretch,
            "hide": self.hide.id(), "windows": self.windows.id(), "running": self.running.id(),
        })
    }

    /// Hält das Dock Platz frei?
    pub fn reserves(&self) -> bool {
        self.hide == Hide::Never && self.windows == Windows::Beside
    }
}

/// Eigenes Dock eines Bildschirms
#[derive(Clone, Debug, PartialEq)]
pub struct Own {
    /// `false`: auf diesem Bildschirm kein Dock
    pub on: bool,
    pub look: Look,
    pub items: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    pub screens: Screens,
    /// Gemeinsames Dock (Hauptbildschirm bzw. alle)
    pub look: Look,
    /// Eigene Docks nach Bildschirmname, z. B. `DP-1`
    pub own: BTreeMap<String, Own>,
}

fn strings(v: &Value) -> Vec<String> {
    let clean = |s: &str| s.trim().replace(['\n', '\r'], "");
    v.as_array().into_iter().flatten().filter_map(Value::as_str).map(clean).filter(|s| !s.is_empty()).collect()
}

impl Settings {
    pub fn path() -> Option<PathBuf> {
        crate::config_dir().map(|d| d.join("dock.json"))
    }

    pub fn load() -> Settings {
        let text = Self::path().and_then(|p| std::fs::read_to_string(p).ok());
        text.and_then(|s| serde_json::from_str(&s).ok()).map(|v| Settings::from_json(&v)).unwrap_or_default()
    }

    pub fn from_json(v: &Value) -> Settings {
        let own = v["own"].as_object().into_iter().flatten();
        Settings {
            screens: v["screens"].as_str().and_then(Screens::from_id).unwrap_or_default(),
            look: Look::from_json(&v["look"]),
            own: own
                .map(|(k, o)| {
                    let on = o["on"].as_bool().unwrap_or(true);
                    (k.clone(), Own { on, look: Look::from_json(&o["look"]), items: strings(&o["items"]) })
                })
                .collect(),
        }
    }

    pub fn json(&self) -> Value {
        let own: serde_json::Map<String, Value> =
            self.own.iter().map(|(k, o)| (k.clone(), json!({"on": o.on, "look": o.look.json(), "items": o.items}))).collect();
        json!({"screens": self.screens.id(), "look": self.look.json(), "own": own})
    }

    pub fn save(&self) -> std::io::Result<()> {
        Self::path().map_or(Ok(()), |p| crate::write_atomic(&p, &format!("{:#}\n", self.json())))
    }

    /// Dock für den Bildschirm `name`, falls er eines zeigt. Ohne eigene Einrichtung zeigt ein
    /// Bildschirm bei „eigenes Dock“ das gemeinsame. `shared`: gemeinsamer Inhalt.
    pub fn on(&self, name: &str, primary: bool, shared: &[String]) -> Option<(Look, Vec<String>)> {
        match (self.screens, self.own.get(name)) {
            (Screens::Primary, _) if !primary => None,
            (Screens::Own, Some(o)) => o.on.then(|| (o.look.clone(), o.items.clone())),
            _ => Some((self.look.clone(), shared.to_vec())),
        }
    }

    /// Kommt dieses Widget in irgendeinem Dock vor?
    pub fn uses(&self, k: Kind, shared: &[String]) -> bool {
        let id = format!("{WIDGET}{}", k.id());
        shared.contains(&id) || (self.screens == Screens::Own && self.own.values().any(|o| o.on && o.items.contains(&id)))
    }
}

fn items_path() -> Option<PathBuf> {
    crate::config_dir().map(|d| d.join("dock"))
}

/// Gemeinsamer Inhalt aus `~/.config/nocta/dock`; ohne Datei die Vorgabe.
pub fn items(apps: &[App]) -> Vec<String> {
    if let Some(s) = items_path().and_then(|p| std::fs::read_to_string(p).ok()) {
        return s.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(str::to_string).collect();
    }
    const DEFAULT: &[&str] =
        &["org.codeberg.dnkl.foot", "nocta-files", "nocta-settings", "firefox-esr", "firefox", "chromium", "libreoffice-writer", "vim"];
    DEFAULT.iter().filter(|id| apps.iter().any(|a| a.id == **id)).map(|s| s.to_string()).collect()
}

pub fn save_items(list: &[String]) -> std::io::Result<()> {
    items_path().map_or(Ok(()), |p| crate::write_atomic(&p, &list.iter().map(|l| format!("{l}\n")).collect::<String>()))
}

/// Alles speichern, was die Einstellungen schicken: wie [`Settings::json`], dazu `items`
pub fn save_json(v: &Value) -> std::io::Result<()> {
    if v["items"].is_array() {
        save_items(&strings(&v["items"]))?;
    }
    Settings::from_json(v).save()
}

/// Angeheftete Apps (ohne Widgets und Striche)
pub fn pinned(apps: &[App]) -> Vec<String> {
    items(apps).into_iter().filter(|i| i != SEPARATOR && !i.starts_with(WIDGET)).collect()
}

/// Kachel ins Dock legen (ans Ende) bzw. herausnehmen. `screen`: nur das eigene Dock dieses
/// Bildschirms; ohne Angabe überall, wo es ein Dock gibt.
pub fn set_item(apps: &[App], screen: Option<&str>, id: &str, on: bool) -> std::io::Result<()> {
    let change = |list: &mut Vec<String>| {
        let had = list.iter().any(|x| x == id);
        if !on {
            list.retain(|x| x != id);
        } else if !had {
            list.push(id.to_string());
        }
    };
    let mut s = Settings::load();
    let only = screen.filter(|n| s.screens == Screens::Own && s.own.contains_key(*n));
    let mut touched = false;
    let own = s.screens == Screens::Own;
    for (_, o) in s.own.iter_mut().filter(|(n, _)| own && only.is_none_or(|x| x == n.as_str())) {
        change(&mut o.items);
        touched = true;
    }
    if touched {
        s.save()?;
    }
    if only.is_none() {
        let mut list = items(apps);
        change(&mut list);
        save_items(&list)?;
    }
    Ok(())
}

/// Anheften bzw. lösen (App-Center, `nocta-ctl dock pin`)
pub fn set_pinned(apps: &[App], id: &str, on: bool) -> std::io::Result<Vec<String>> {
    set_item(apps, None, id, on)?;
    Ok(pinned(apps))
}

// ---- Geometrie ----------------------------------------------------------------------------------

/// Kacheln und Maße eines Docks. Entlang des Rands reihen sich die Kacheln, quer dazu liegt eine.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub edge: Edge,
    /// Symbolgröße; kleiner als eingestellt, wenn sonst nicht alles auf den Bildschirm passt
    pub icon: f32,
    pub gap: f32,
    pub tiles: Vec<Rect>,
    pub w: i32,
    pub h: i32,
}

/// Platz für die Punkte unter laufenden Apps
const DOTS: f32 = 4.0;

impl Layout {
    /// `room`: verfügbare Länge entlang des Rands
    pub fn new(entries: &[Entry], look: &Look, room: i32) -> Layout {
        let t = tokens();
        let base = t.dock.icon_size as f32;
        let upright = look.edge != Edge::Bottom;
        let sizes = |icon: f32| {
            let pad = (t.dock.padding as f32 * icon / base).clamp(6.0, 14.0).round();
            let gap = (t.spacing("sm") as f32 * icon / base).clamp(4.0, 14.0).round();
            let lens: Vec<f32> = entries
                .iter()
                .map(|e| match e.tile {
                    Tile::App => icon,
                    Tile::Widget(k) => (icon * k.length(upright)).round(),
                    Tile::Separator => 1.0,
                })
                .collect();
            let len = lens.iter().sum::<f32>() + gap * lens.len().saturating_sub(1) as f32;
            (pad, gap, lens, len.max(icon))
        };
        let mut icon = look.size as f32;
        while icon > 16.0 && sizes(icon).3 + 2.0 * sizes(icon).0 > room as f32 {
            icon -= 1.0;
        }
        let (pad, gap, lens, len) = sizes(icon);
        let long = if look.stretch { room as f32 } else { (len + 2.0 * pad).ceil() };
        let thick = (icon + 2.0 * pad + DOTS).ceil();
        let mut at = match look.align {
            Align::Start => pad,
            Align::Center => ((long - len) / 2.0).round(),
            Align::End => long - pad - len,
        };
        let cross = if look.edge == Edge::Left { pad + DOTS } else { pad };
        let tiles = lens
            .iter()
            .map(|l| {
                let r = if upright { Rect::new(cross, at, icon, *l) } else { Rect::new(at, cross, *l, icon) };
                at += l + gap;
                r
            })
            .collect();
        let (w, h) = if upright { (thick, long) } else { (long, thick) };
        Layout { edge: look.edge, icon, gap, tiles, w: w as i32, h: h as i32 }
    }

    /// Breite quer zum Rand
    pub fn thickness(&self) -> i32 {
        if self.edge == Edge::Bottom {
            self.h
        } else {
            self.w
        }
    }

    /// Kachel unter dem Zeiger; auch die halbe Lücke daneben und der Rand des Docks zählen
    pub fn hit(&self, x: f64, y: f64) -> Option<usize> {
        if x < 0.0 || y < 0.0 || x >= self.w as f64 || y >= self.h as f64 {
            return None;
        }
        let g = self.gap / 2.0;
        self.tiles.iter().position(|r| {
            let (v, a, l) = if self.edge == Edge::Bottom { (x as f32, r.x, r.w) } else { (y as f32, r.y, r.h) };
            v >= a - g && v < a + l + g
        })
    }

    /// Punkt einer laufenden App am äußeren Rand der Kachel
    fn dot(&self, r: Rect) -> (f32, f32) {
        match self.edge {
            Edge::Bottom => (r.cx(), self.h as f32 - 4.0),
            Edge::Left => (4.0, r.cy()),
            Edge::Right => (self.w as f32 - 4.0, r.cy()),
        }
    }
}

// ---- Zeichnen -----------------------------------------------------------------------------------

/// Inhalt des Docks (transparent; Glas vom Compositor), `k`: Gerätepixel je Punkt. `icons[i]`
/// gehört zu `entries[i]` (`None` bei Widgets), `hover[i]`/`press[i]` sind animierte Anteile 0..1.
/// Widgets zeichnet `widget` in ihre Kachel.
pub fn render(
    entries: &[Entry],
    l: &Layout,
    k: f32,
    icons: &[Option<Pixmap>],
    hover: &[f32],
    press: &[f32],
    mut widget: impl FnMut(&mut Canvas, Kind, Rect, f32),
) -> Canvas {
    let t = tokens();
    let mut cv = Canvas::new(l.w as f32, l.h as f32, k);
    // Hover hebt vom Bildschirmrand weg
    let up = match l.edge {
        Edge::Bottom => (0.0, -1.0),
        Edge::Left => (1.0, 0.0),
        Edge::Right => (-1.0, 0.0),
    };
    for (i, (e, r)) in entries.iter().zip(&l.tiles).enumerate() {
        if e.tile == Tile::Separator {
            let inset = l.icon / 6.0;
            let line = if l.edge == Edge::Bottom {
                Rect::new(r.x, r.y + inset, 1.0, r.h - 2.0 * inset)
            } else {
                Rect::new(r.x + inset, r.y, r.w - 2.0 * inset, 1.0)
            };
            cv.rrect(line, 0.0, t.color("divider"));
            continue;
        }
        let (hov, prs) = (hover.get(i).copied().unwrap_or(0.0), press.get(i).copied().unwrap_or(0.0));
        if hov > 0.001 {
            // Glaskachel hinter dem Symbol, blendet mit dem Hover ein und wächst leicht mit
            let g = 2.0 + 2.0 * hov;
            cv.rrect(r.grow(g), t.radius("md") as f32 + g, fade(t.color("state-hover"), hov));
        }
        // Hover hebt um bis zu 3 px (Feder darf leicht überschießen), Drücken senkt und staucht
        let lift = 3.0 * hov - 3.0 * prs;
        let zoom = 1.0 + 0.04 * hov - 0.08 * prs;
        let at = Rect::new(r.x + up.0 * lift, r.y + up.1 * lift, r.w, r.h);
        match (e.tile, icons.get(i).and_then(Option::as_ref)) {
            (Tile::Widget(kind), _) => widget(&mut cv, kind, at, hov),
            (_, Some(icon)) => {
                let q = at.scaled(zoom);
                let s = q.w * k / icon.width() as f32;
                let tr = Transform::from_row(s, 0.0, 0.0, s, q.x * k, q.y * k);
                let paint = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
                cv.pm.draw_pixmap(0, 0, icon.as_ref(), &paint, tr, None);
            }
            _ => {}
        }
        if e.running() {
            let (cx, cy) = l.dot(*r);
            let (c, radius) = if e.focused { (t.color("accent"), 2.5) } else { (t.color("text-secondary"), 2.0) };
            cv.circle(cx, cy, radius, c);
        }
    }
    cv
}

// ---- Kontextmenü (Rechtsklick) ------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    Pin,
    Unpin,
    NewWindow,
    Quit,
    /// Automatisch verstecken ein- bzw. ausschalten
    Hide(bool),
    Settings,
}

/// Menüpunkte für einen Eintrag
pub fn menu_items(e: &Entry) -> Vec<(MenuAction, &'static str)> {
    let mut v = Vec::new();
    if e.app.is_some() {
        if e.running() {
            v.push((MenuAction::NewWindow, "Neues Fenster"));
        }
        v.push(if e.pinned { (MenuAction::Unpin, "Aus dem Dock entfernen") } else { (MenuAction::Pin, "Im Dock behalten") });
    }
    if matches!(e.tile, Tile::Widget(_)) {
        v.push((MenuAction::Unpin, "Aus dem Dock entfernen"));
    }
    if e.running() {
        v.push((MenuAction::Quit, if e.windows.len() > 1 { "Alle Fenster schließen" } else { "Beenden" }));
    }
    v
}

/// Menüpunkte für das Dock selbst, in jedem Menü zuunterst
pub fn menu_common(look: &Look) -> Vec<(MenuAction, &'static str)> {
    let hide = if look.hide == Hide::Never {
        (MenuAction::Hide(true), "Automatisch verstecken")
    } else {
        (MenuAction::Hide(false), "Immer zeigen")
    };
    vec![hide, (MenuAction::Settings, "Dock einstellen …")]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::parse;

    fn app(id: &str, exec: &str) -> App {
        parse(id, &format!("[Desktop Entry]\nType=Application\nName={id}\nIcon={exec}\nExec={exec}\n"), "de").unwrap()
    }

    #[test]
    fn pinned_first_then_running_with_flags() {
        let apps = vec![app("org.codeberg.dnkl.foot", "foot"), app("files", "nocta-files")];
        let wins = vec![
            Win { app_id: "foot".into(), focused: true, minimized: false, ..Win::default() },
            Win { app_id: "foot".into(), focused: false, minimized: true, ..Win::default() },
            Win { app_id: "fremd".into(), focused: false, minimized: false, ..Win::default() },
        ];
        let e = entries(&["org.codeberg.dnkl.foot".into(), "files".into()], &apps, &wins);
        assert_eq!(
            e.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(),
            ["org.codeberg.dnkl.foot", "files", "sep:running", "window:fremd"]
        );
        assert_eq!(e[0].windows.len(), 2);
        assert!(e[0].focused && e[0].running());
        assert!(!e[1].running());
        assert!(!e[3].pinned && e[3].running());
    }

    #[test]
    fn terminal_windows_keep_terminal_icon_installer_window_its_own() {
        // Installer, die über foot starten, stehen alphabetisch oft vor foot
        let mut inst = parse(
            "nocta-steam-install",
            "[Desktop Entry]\nType=Application\nName=Steam installieren\nIcon=steam\nExec=foot --title \"Steam installieren\" /usr/bin/nocta-steam-install\n",
            "de",
        )
        .unwrap();
        inst.name = "Steam installieren".into();
        let apps = vec![inst, app("org.codeberg.dnkl.foot", "foot")];
        let wins = vec![
            Win { app_id: "foot".into(), focused: true, minimized: false, title: "~".into(), ..Win::default() },
            Win { app_id: "foot".into(), focused: false, minimized: false, title: "Steam installieren".into(), ..Win::default() },
        ];
        let e = entries(&[], &apps, &wins);
        assert_eq!(
            e.iter().map(|e| (e.key.as_str(), e.icon.as_str())).collect::<Vec<_>>(),
            [("org.codeberg.dnkl.foot", "foot"), ("nocta-steam-install", "steam")]
        );
        // Angepinnter Installer sammelt keine fremden Terminalfenster ein
        let e = entries(&["nocta-steam-install".into()], &apps, &wins[..1]);
        assert_eq!(
            e.iter().map(|e| (e.key.as_str(), e.windows.len())).collect::<Vec<_>>(),
            [("nocta-steam-install", 0), ("sep:running", 0), ("org.codeberg.dnkl.foot", 1)]
        );
    }

    #[test]
    fn dialog_without_desktop_file_joins_app_by_title() {
        let mut steam = app("steam", "steam");
        steam.name = "Steam".into();
        let apps = vec![steam];
        let zenity =
            parse("org.gnome.Zenity", "[Desktop Entry]\nType=Application\nName=Zenity\nExec=zenity\nNoDisplay=true\n", "de").unwrap();
        let apps = vec![apps[0].clone(), zenity];
        let wins = vec![
            Win { app_id: "zenity".into(), focused: true, minimized: false, title: "Steam installer".into(), ..Win::default() },
            Win { app_id: "zenity".into(), focused: false, minimized: false, title: "Frage".into(), ..Win::default() },
        ];
        let e = entries(&[], &apps, &wins);
        assert_eq!(e.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(), ["steam", "org.gnome.Zenity"]);
        assert_eq!(e[0].icon, "steam");
        // Debian nennt die App anders als den Fenstertitel: Treffer über Desktop-ID
        let mut deb = app("steam", "steam");
        deb.name = "Steam (Runtime)".into();
        let e = entries(&[], &[deb.clone(), apps[1].clone()], &wins[..1]);
        assert_eq!(e[0].key, "steam");
        deb.name = "Valve-Spiele".into();
        let e = entries(&[], &[deb, apps[1].clone()], &wins[..1]);
        assert_eq!(e[0].key, "steam");
    }

    #[test]
    fn window_belongs_to_the_app_with_its_id_not_to_one_sharing_the_program() {
        let mut welcome = app("nocta-welcome", "nocta-settings --welcome");
        welcome.name = "Erste Schritte".into();
        let apps = vec![welcome, app("nocta-settings", "nocta-settings")];
        let w = Win { app_id: "nocta-settings".into(), ..Win::default() };
        assert_eq!(entries(&[], &apps, &[w])[0].key, "nocta-settings");
    }

    fn list(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn layout_hit_testing_matches_tiles_on_every_edge() {
        let apps = vec![app("a", "a"), app("b", "b")];
        let e = entries(&list(&["a", "widget:clock", "---", "b", "widget:gibtsnicht"]), &apps, &[]);
        assert_eq!(e.len(), 4, "Unbekanntes fällt weg");
        for edge in [Edge::Bottom, Edge::Left, Edge::Right] {
            let l = Layout::new(&e, &Look { edge, ..Look::default() }, 1000);
            for (i, r) in l.tiles.iter().enumerate() {
                assert_eq!(l.hit(r.cx() as f64, r.cy() as f64), Some(i), "{edge:?}");
                assert!(r.x >= 0.0 && r.x + r.w <= l.w as f32 && r.y >= 0.0 && r.y + r.h <= l.h as f32, "{edge:?} {r:?}");
            }
            assert_eq!(l.hit(10.0, l.h as f64 + 1.0), None);
            assert_eq!(l.thickness(), 68, "Vorgabe wie bisher: 48 + 2·8 + Punkte");
        }
    }

    #[test]
    fn stretch_and_alignment_and_shrinking_to_fit() {
        let apps = vec![app("a", "a"), app("b", "b")];
        let e = entries(&list(&["a", "b"]), &apps, &[]);
        let look = |align| Look { stretch: true, align, ..Look::default() };
        let start = Layout::new(&e, &look(Align::Start), 1000);
        assert_eq!((start.w, start.tiles[0].x), (1000, 8.0));
        let end = Layout::new(&e, &look(Align::End), 1000);
        assert_eq!(end.tiles[1].x + end.tiles[1].w, 992.0);
        let mid = Layout::new(&e, &look(Align::Center), 1000);
        assert_eq!(mid.tiles[0].x + mid.tiles[1].x + mid.tiles[1].w, 1000.0);
        let tight = Layout::new(&e, &Look { size: 96, ..Look::default() }, 120);
        assert!(tight.w <= 120 && tight.icon < 60.0, "{tight:?}");
    }

    #[test]
    fn settings_round_trip_and_pick_the_dock_for_a_screen() {
        let shared = list(&["a"]);
        let mut s = Settings { look: Look { size: 64, hide: Hide::Smart, ..Look::default() }, ..Settings::default() };
        s.own.insert(
            "DP-1".into(),
            Own { on: true, look: Look { edge: Edge::Left, ..Look::default() }, items: list(&["b", "widget:clock"]) },
        );
        s.own.insert("DP-2".into(), Own { on: false, look: Look::default(), items: vec![] });
        assert_eq!(Settings::from_json(&s.json()), s);
        assert_eq!(s.on("HDMI-A-1", true, &shared), Some((s.look.clone(), shared.clone())));
        assert_eq!(s.on("DP-1", false, &shared), None, "nur der Hauptbildschirm");
        s.screens = Screens::Mirror;
        assert_eq!(s.on("DP-1", false, &shared).unwrap().1, shared);
        assert!(!s.uses(Kind::Clock, &shared));
        s.screens = Screens::Own;
        assert_eq!(s.on("DP-1", false, &shared).unwrap().0.edge, Edge::Left);
        assert_eq!(s.on("DP-2", false, &shared), None, "dort abgeschaltet");
        assert_eq!(s.on("DP-3", false, &shared).unwrap().1, shared, "noch nicht eingerichtet: das gemeinsame");
        assert!(s.uses(Kind::Clock, &shared));
        // Kaputtes und Übertriebenes
        let odd = Look::from_json(&json!({"size": 5000, "edge": "oben", "hide": 3}));
        assert_eq!((odd.size, odd.edge, odd.hide), (MAX_SIZE, Edge::Bottom, Hide::Never));
    }

    #[test]
    fn render_marks_running_and_focused_apps() {
        let apps = vec![app("a", "a"), app("b", "b")];
        let wins = vec![Win { app_id: "a".into(), focused: true, ..Win::default() }];
        let e = entries(&list(&["a", "b"]), &apps, &wins);
        let ic: Vec<_> = e.iter().map(|e| Some(crate::icons::fallback(&e.label, 48))).collect();
        for edge in [Edge::Bottom, Edge::Left, Edge::Right] {
            let l = Layout::new(&e, &Look { edge, ..Look::default() }, 1000);
            let c = render(&e, &l, 1.0, &ic, &[], &[], |_, _, _, _| {});
            let at = |i: usize| {
                let (x, y) = l.dot(l.tiles[i]);
                c.pm.pixel(x as u32, y as u32).unwrap()
            };
            assert!(at(0).alpha() > 200 && at(0).green() > 150, "Lagunen-Punkt an der aktiven App ({edge:?})");
            assert_eq!(at(1).alpha(), 0, "kein Punkt an nicht laufender App ({edge:?})");
            assert_eq!(c.pm.pixel(0, 0).unwrap().alpha(), 0, "Grund transparent");
        }
    }
}
