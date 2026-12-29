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
use crate::text::Weight;
use nocta_design::tokens;
use nocta_i18n::{pick, tr};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use tiny_skia::{Pixmap, Transform};

/// Fenster laut Compositor-IPC.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Win {
    /// Kennung im Compositor
    pub id: u64,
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
    /// Kennungen dieser Fenster, in derselben Reihenfolge
    pub ids: Vec<u64>,
    pub focused: bool,
    pub pinned: bool,
    pub tile: Tile,
    /// Stelle im eingestellten Inhalt; `None`: läuft nur, liegt nicht fest im Dock
    pub item: Option<usize>,
}

/// Was auf einer Kachel liegt
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tile {
    App,
    Widget(Kind),
    /// Schmaler Strich zwischen zwei Gruppen
    Separator,
    /// Platzhalter fester Größe
    Gap,
    /// Platzhalter, der im gestreckten Dock den freien Platz füllt
    Flex,
}

impl Tile {
    /// Reagiert auf Zeiger und Klick
    pub fn live(self) -> bool {
        matches!(self, Tile::App | Tile::Widget(_))
    }
}

impl Entry {
    fn plain(key: String, label: &str, tile: Tile) -> Entry {
        Entry {
            key,
            app: None,
            label: label.into(),
            icon: String::new(),
            windows: Vec::new(),
            ids: Vec::new(),
            focused: false,
            pinned: true,
            tile,
            item: None,
        }
    }

    pub fn running(&self) -> bool {
        !self.windows.is_empty()
    }
}

/// Zeile für einen Trennstrich im Dock-Inhalt
pub const SEPARATOR: &str = "---";
/// Zeilen für Platzhalter: fest und dehnbar
pub const GAP: &str = "gap";
pub const FLEX: &str = "gap:flex";
/// Was mehrmals im Dock liegen darf, mit Namen
pub const SPACERS: [(&str, &str); 3] = [(GAP, "Platzhalter"), (FLEX, "Freier Platz"), (SEPARATOR, "Trennstrich")];
const WIDGET: &str = "widget:";

fn spacer(id: &str) -> Option<(Tile, &'static str)> {
    let name = tr(SPACERS.iter().find(|s| s.0 == id)?.1);
    Some((
        if id == GAP {
            Tile::Gap
        } else if id == FLEX {
            Tile::Flex
        } else {
            Tile::Separator
        },
        name,
    ))
}
/// Schlüssel des Trennstrichs, den das Dock selbst vor die nur laufenden Apps setzt
pub const RUNNING: &str = "sep:running";

/// Belegte Kacheln in der eingestellten Reihenfolge, dahinter laufende, nicht angeheftete Apps.
pub fn entries(items: &[String], apps: &[App], wins: &[Win]) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    for (i, id) in items.iter().enumerate() {
        // Mehrfach Erlaubtes heißt nach seiner laufenden Nummer, alles andere gibt es nur einmal
        let nth = items[..i].iter().filter(|x| *x == id).count();
        let mut e = if let Some((tile, name)) = spacer(id) {
            Entry::plain(format!("{id}#{nth}"), name, tile)
        } else if nth > 0 {
            continue;
        } else if let Some(name) = id.strip_prefix(WIDGET) {
            let Some(k) = Kind::from_id(name) else { continue };
            Entry::plain(id.clone(), k.name(), Tile::Widget(k))
        } else if let Some(a) = apps.iter().find(|a| &a.id == id) {
            Entry { app: Some(a.clone()), icon: a.icon.clone(), ..Entry::plain(a.id.clone(), &a.name, Tile::App) }
        } else {
            continue;
        };
        e.item = Some(i);
        out.push(e);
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
                    ids: Vec::new(),
                    focused: false,
                    pinned: false,
                    tile: Tile::App,
                    item: None,
                });
                out.len() - 1
            }
        };
        out[idx].windows.push(w.app_id.clone());
        out[idx].ids.push(w.id);
        out[idx].focused |= w.focused && !w.minimized;
    }
    let running = out.split_off(own_items);
    if running.is_empty() {
        return out;
    }
    // Laufende gehören zu den Apps: Trennt ein Platzhalter die Apps vom Rest, bleiben sie davor
    let after = out.iter().rposition(|e| e.tile == Tile::App).map_or(0, |i| i + 1);
    let at = if after > 0 && out[after..].iter().any(|e| matches!(e.tile, Tile::Gap | Tile::Flex)) { after } else { out.len() };
    let mark = at > 0 && out[at - 1].tile.live();
    let mark = mark.then(|| Entry::plain(RUNNING.into(), "", Tile::Separator));
    out.splice(at..at, mark.into_iter().chain(running));
    out
}

/// Neue Kachel an ihre übliche Stelle: Apps hinter die letzte App, alles andere ans Ende
pub fn add(items: &mut Vec<String>, id: &str) {
    let app = |x: &str| spacer(x).is_none() && !x.starts_with(WIDGET);
    let last = items.iter().rposition(|x| app(x)).map(|i| i + 1).filter(|_| app(id));
    items.insert(last.unwrap_or(items.len()), id.into());
}

// ---- Einstellungen ------------------------------------------------------------------------------

/// Auswahl mit festem Namen in der Datei
macro_rules! choice {
    ($(#[$doc:meta])* $name:ident { $($(#[$vdoc:meta])* $v:ident = $id:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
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
    /// Titel-Pille der Fenstervorschau
    Pill {
        /// Mit Abstand über dem Bild
        #[default] Float = "float",
        /// Halb auf der Oberkante des Bildes
        Edge = "edge",
    }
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
    /// Laufende Apps zeigen unter dem Zeiger ihre Fenster, sonst nur den Namen
    pub preview: bool,
    pub pill: Pill,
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
            preview: true,
            pill: Pill::default(),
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
            preview: v["preview"].as_bool().unwrap_or(true),
            pill: Pill::from_id(s("pill")).unwrap_or_default(),
        }
    }

    pub fn json(&self) -> Value {
        json!({
            "size": self.size, "edge": self.edge.id(), "align": self.align.id(), "stretch": self.stretch,
            "hide": self.hide.id(), "windows": self.windows.id(), "running": self.running.id(),
            "preview": self.preview,
            "pill": self.pill.id(),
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

    /// Aussehen, das auf diesem Bildschirm gilt, zum Ändern
    pub fn look_mut(&mut self, screen: &str) -> &mut Look {
        let own = self.screens == Screens::Own;
        match self.own.get_mut(screen).filter(|_| own) {
            Some(o) => &mut o.look,
            None => &mut self.look,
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
        // Früher angeheftetes foot wird zum Nocta-Terminal (D-140)
        return s
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(|l| if l == "org.codeberg.dnkl.foot" { "nocta-terminal".to_string() } else { l.to_string() })
            .collect();
    }
    const DEFAULT: &[&str] =
        &["nocta-terminal", "nocta-files", "nocta-settings", "umbra", "firefox-esr", "firefox", "libreoffice-writer", "vim"];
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
    items(apps).into_iter().filter(|i| spacer(i).is_none() && !i.starts_with(WIDGET)).collect()
}

/// Kachel ins Dock legen (ans Ende) bzw. herausnehmen. `screen`: nur das eigene Dock dieses
/// Bildschirms; ohne Angabe überall, wo es ein Dock gibt.
pub fn set_item(apps: &[App], screen: Option<&str>, id: &str, on: bool) -> std::io::Result<()> {
    let change = |list: &mut Vec<String>| {
        let had = list.iter().any(|x| x == id);
        if !on {
            list.retain(|x| x != id);
        } else if !had {
            add(list, id);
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

/// Inhalt des Docks auf diesem Bildschirm ersetzen (eigenes oder gemeinsames)
pub fn set_items(screen: &str, list: &[String]) -> std::io::Result<()> {
    let mut s = Settings::load();
    match s.own.get_mut(screen).filter(|_| s.screens == Screens::Own) {
        Some(o) => {
            o.items = list.to_vec();
            s.save()
        }
        None => save_items(list),
    }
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

/// Freien Platz auf die dehnbaren Platzhalter verteilen. Bei genau zweien steht das, was
/// dazwischen liegt, in der Mitte des Docks, auch wenn die Seiten verschieden lang sind.
fn spread(entries: &[Entry], lens: &mut [f32], gap: f32, free: f32) -> bool {
    let flex: Vec<usize> = entries.iter().enumerate().filter(|(_, e)| e.tile == Tile::Flex).map(|(i, _)| i).collect();
    let Some(last) = flex.last().copied() else { return false };
    if let [a, b] = flex[..] {
        let run = |s: &[f32]| s.iter().sum::<f32>() + gap * s.len() as f32;
        // Gleich viel Platz links und rechts der Mitte
        let first = ((free + run(&lens[b..]) - run(&lens[..=a])) / 2.0).round().clamp(0.0, free);
        lens[a] += first;
        lens[b] += free - first;
        return true;
    }
    let each = (free / flex.len() as f32).floor();
    flex.iter().for_each(|i| lens[*i] += each);
    lens[last] += free - each * flex.len() as f32;
    true
}

/// Radius des Entfernen-Knopfs
const BADGE: f32 = 8.0;
/// Platz für die Punkte unter laufenden Apps
const DOTS: f32 = 4.0;

impl Layout {
    /// `room`: verfügbare Länge entlang des Rands
    pub fn new(entries: &[Entry], look: &Look, room: i32) -> Layout {
        Layout::arrange(entries, look, room, false)
    }

    /// Wie [`Layout::new`]; `edit`: beim Bearbeiten sind auch Trennstriche breit genug zum Greifen
    pub fn arrange(entries: &[Entry], look: &Look, room: i32, edit: bool) -> Layout {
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
                    Tile::Separator if edit => (icon * 0.45).round(),
                    Tile::Separator => 1.0,
                    Tile::Gap | Tile::Flex => (icon * 0.5).round(),
                })
                .collect();
            let len = lens.iter().sum::<f32>() + gap * lens.len().saturating_sub(1) as f32;
            (pad, gap, lens, len.max(icon))
        };
        let mut icon = look.size as f32;
        while icon > 16.0 && sizes(icon).3 + 2.0 * sizes(icon).0 > room as f32 {
            icon -= 1.0;
        }
        let (pad, gap, mut lens, mut len) = sizes(icon);
        if look.stretch {
            let free = room as f32 - 2.0 * pad - len;
            if free > 0.0 && spread(entries, &mut lens, gap, free) {
                len += free;
            }
        }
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

    /// Anfang und Länge einer Kachel entlang des Rands
    pub fn extent(&self, i: usize) -> (f32, f32) {
        let r = self.tiles[i];
        if self.edge == Edge::Bottom {
            (r.x, r.w)
        } else {
            (r.y, r.h)
        }
    }

    /// Kachel entlang des Rands an eine andere Stelle setzen (nur fürs Zeichnen)
    pub fn put(&mut self, i: usize, start: f32) {
        let r = &mut self.tiles[i];
        *(if self.edge == Edge::Bottom { &mut r.x } else { &mut r.y }) = start;
    }

    /// Mitte des Entfernen-Knopfs an der Ecke einer Kachel (nur beim Bearbeiten)
    pub fn badge(&self, i: usize) -> (f32, f32) {
        let r = self.tiles[i];
        let m = BADGE + 1.0;
        ((r.x + r.w - 2.0).min(self.w as f32 - m), (r.y + 2.0).max(m))
    }

    /// Entfernen-Knopf unter dem Zeiger
    pub fn badge_hit(&self, entries: &[Entry], x: f64, y: f64) -> Option<usize> {
        (0..entries.len()).filter(|i| entries[*i].item.is_some()).find(|i| {
            let (cx, cy) = self.badge(*i);
            (x as f32 - cx).hypot(y as f32 - cy) <= BADGE + 2.0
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
        if matches!(e.tile, Tile::Gap | Tile::Flex) {
            continue; // sichtbar nur beim Bearbeiten, siehe `render_marks`
        }
        if e.tile == Tile::Separator {
            let inset = l.icon / 6.0;
            let line = if l.edge == Edge::Bottom {
                Rect::new((r.x + r.w / 2.0).floor(), r.y + inset, 1.0, r.h - 2.0 * inset)
            } else {
                Rect::new(r.x + inset, (r.y + r.h / 2.0).floor(), r.w - 2.0 * inset, 1.0)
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
                // In Ruhe Pixel für Pixel, sonst werden die Symbole unscharf
                let still = hov <= 0.001 && prs <= 0.001 && (q.w * k - icon.width() as f32).abs() < 1.0;
                let tr = if still {
                    Transform::from_translate((q.x * k).round(), (q.y * k).round())
                } else {
                    let s = q.w * k / icon.width() as f32;
                    Transform::from_row(s, 0.0, 0.0, s, q.x * k, q.y * k)
                };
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

/// Umriss eines Platzhalters; der dehnbare trägt einen Doppelpfeil entlang des Rands
pub fn draw_spacer(cv: &mut Canvas, r: Rect, flex: bool, upright: bool) {
    let t = tokens();
    let r = r.scaled(0.98);
    let radius = (t.radius("md") as f32).min(r.w.min(r.h) / 2.0);
    cv.rrect(r, radius, t.color("accent-subtle"));
    cv.outline(r, radius, 1.0, fade(t.color("accent"), 0.7));
    if flex {
        let (long, c) = (if upright { r.h } else { r.w }, t.color("accent"));
        let (a, tip) = ((long / 2.0 - 5.0).clamp(4.0, 40.0), 3.0);
        let p = |u: f32, v: f32| if upright { (r.cx() + v, r.cy() + u) } else { (r.cx() + u, r.cy() + v) };
        cv.line(&[p(-a, 0.0), p(a, 0.0)], 1.5, c);
        for d in [-1.0, 1.0] {
            cv.line(&[p(d * (a - tip), -tip), p(d * a, 0.0), p(d * (a - tip), tip)], 1.5, c);
        }
    }
}

/// Was nur beim Verschieben und Bearbeiten zu sehen ist: Platzhalter und, mit `badges`, an jeder
/// Kachel ein Knopf zum Entfernen (`over`: der unter dem Zeiger)
pub fn render_marks(cv: &mut Canvas, entries: &[Entry], l: &Layout, badges: bool, over: Option<&str>) {
    let t = tokens();
    for (e, r) in entries.iter().zip(&l.tiles) {
        if matches!(e.tile, Tile::Gap | Tile::Flex) {
            draw_spacer(cv, *r, e.tile == Tile::Flex, l.edge != Edge::Bottom);
        }
    }
    for (i, e) in entries.iter().enumerate().filter(|(_, e)| badges && e.item.is_some()) {
        let (x, y) = l.badge(i);
        let on = over == Some(e.key.as_str());
        let (bg, ink) = if on { ("danger", "text-on-danger") } else { ("surface-sunken", "text-primary") };
        let (rad, a) = (if on { BADGE + 1.0 } else { BADGE }, 2.8);
        cv.circle(x, y, rad, t.color(bg));
        cv.line(&[(x - a, y - a), (x + a, y + a)], 1.5, t.color(ink));
        cv.line(&[(x - a, y + a), (x + a, y - a)], 1.5, t.color(ink));
    }
}

// ---- Name unter dem Zeiger ----------------------------------------------------------------------

/// Längster Name im Schild; der Rest wird gekürzt
const TIP_MAX: f32 = 280.0;

fn tip_text(cv: &Canvas, label: &str) -> (String, f32) {
    let size = tokens().typography.size_body as f32;
    let s = cv.ellipsize(label, size, Weight::Medium, TIP_MAX);
    let w = cv.width(&s, size, Weight::Medium);
    (s, w)
}

/// Größe des Namensschilds
pub fn tip_size(label: &str) -> (i32, i32) {
    let w = tip_text(&Canvas::new(1.0, 1.0, 1.0), label).1;
    ((w + 2.0 * tokens().spacing("md") as f32).ceil() as i32, 30)
}

/// Namensschild (transparent; Glas vom Compositor)
pub fn render_tip(label: &str, k: f32) -> Canvas {
    let (t, (w, h)) = (tokens(), tip_size(label));
    let mut cv = Canvas::new(w as f32, h as f32, k);
    let (s, _) = tip_text(&cv, label);
    cv.center(&s, t.typography.size_body as f32, Weight::Medium, w as f32 / 2.0, h as f32 / 2.0, t.color("text-primary"));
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
    /// Direkt am Dock bearbeiten
    Edit,
    Settings,
}

impl MenuAction {
    /// Zeichen vor dem Menüpunkt
    pub fn glyph(self) -> crate::pages::Glyph {
        use crate::pages::Glyph;
        match self {
            MenuAction::Pin | MenuAction::Unpin => Glyph::Pin,
            MenuAction::NewWindow => Glyph::Plus,
            MenuAction::Quit => Glyph::Close,
            MenuAction::Hide(_) => Glyph::Eye,
            MenuAction::Edit => Glyph::Pencil,
            MenuAction::Settings => Glyph::Gear,
        }
    }
}

/// Menüpunkte für einen Eintrag
pub fn menu_items(e: &Entry) -> Vec<(MenuAction, &'static str)> {
    let mut v = Vec::new();
    if e.app.is_some() {
        if e.running() {
            v.push((MenuAction::NewWindow, tr("Neues Fenster")));
        }
        v.push(if e.pinned { (MenuAction::Unpin, tr("Aus dem Dock entfernen")) } else { (MenuAction::Pin, tr("Im Dock behalten")) });
    }
    if matches!(e.tile, Tile::Widget(_)) {
        v.push((MenuAction::Unpin, tr("Aus dem Dock entfernen")));
    }
    if e.running() {
        v.push((MenuAction::Quit, if e.windows.len() > 1 { tr("Alle Fenster schließen") } else { pick("Beenden", "Quit") }));
    }
    v
}

/// Menüpunkte für das Dock selbst, in jedem Menü zuunterst
pub fn menu_common(look: &Look) -> Vec<(MenuAction, &'static str)> {
    let hide = if look.hide == Hide::Never {
        (MenuAction::Hide(true), tr("Automatisch verstecken"))
    } else {
        (MenuAction::Hide(false), tr("Immer zeigen"))
    };
    vec![(MenuAction::Edit, tr("Dock bearbeiten")), hide, (MenuAction::Settings, tr("Dock einstellen …"))]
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
        // Fenstervorschau: ab Werk an, auch in älteren Dateien; ausgeschaltet bleibt sie aus
        assert!(odd.preview && odd.pill == Pill::Float);
        let off = Look { preview: false, pill: Pill::Edge, ..Look::default() };
        assert_eq!(Look::from_json(&off.json()), off);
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

    fn keys(e: &[Entry]) -> Vec<&str> {
        e.iter().map(|e| e.key.as_str()).collect()
    }

    #[test]
    fn running_apps_stay_with_the_apps_when_spacers_split_the_dock() {
        let apps = vec![app("a", "a"), app("b", "b")];
        let wins = vec![Win { app_id: "b".into(), ..Win::default() }];
        let e = entries(&list(&["a", FLEX, "widget:clock"]), &apps, &wins);
        assert_eq!(keys(&e), ["a", RUNNING, "b", "gap:flex#0", "widget:clock"]);
        assert_eq!(e.iter().map(|e| e.item).collect::<Vec<_>>(), [Some(0), None, None, Some(1), Some(2)]);
        // Ohne Platzhalter wie gehabt ganz hinten; hinter einem Platzhalter kein weiterer Strich
        assert_eq!(keys(&entries(&list(&["a", "widget:clock"]), &apps, &wins)), ["a", "widget:clock", RUNNING, "b"]);
        assert_eq!(keys(&entries(&list(&["widget:clock", GAP]), &apps, &wins)), ["widget:clock", "gap#0", "b"]);
        // Platzhalter dürfen mehrfach vorkommen, Apps nicht; Unbekanntes behält seine Zeile
        let e = entries(&list(&["weg", "a", GAP, "a", GAP]), &apps, &[]);
        assert_eq!(keys(&e), ["a", "gap#0", "gap#1"]);
        assert_eq!(e[2].item, Some(4));
    }

    #[test]
    fn flexible_spacers_fill_a_stretched_dock() {
        let apps = vec![app("a", "a"), app("b", "b"), app("c", "c")];
        let make = |ids: &[&str], stretch: bool| {
            let e = entries(&list(ids), &apps, &[]);
            Layout::new(&e, &Look { stretch, ..Look::default() }, 1000)
        };
        let pad = make(&["a"], false).tiles[0].x;
        // Apps links, Widget rechts
        let l = make(&["a", FLEX, "widget:trash"], true);
        assert_eq!(l.tiles[0].x, pad);
        assert_eq!(l.tiles[2].x + l.tiles[2].w, 1000.0 - pad);
        // Zwei: die Mitte steht mittig, obwohl links mehr liegt
        let l = make(&["a", "b", FLEX, "c", FLEX, "widget:trash"], true);
        assert!((l.tiles[3].cx() - 500.0).abs() <= 1.0, "{:?}", l.tiles[3]);
        assert_eq!(l.tiles[5].x + l.tiles[5].w, 1000.0 - pad);
        // Drei: gleich große Stücke
        let l = make(&[FLEX, "a", FLEX, "b", FLEX], true);
        assert!((l.tiles[0].w - l.tiles[4].w).abs() < 3.0);
        // Nicht gestreckt gibt es nichts zu füllen, dann ist er so breit wie der feste
        assert_eq!(make(&["a", FLEX, "b"], false), make(&["a", GAP, "b"], false));
    }

    #[test]
    fn new_tiles_land_with_their_kind() {
        let mut l = list(&["a", FLEX, "widget:clock"]);
        add(&mut l, "b");
        add(&mut l, "widget:trash");
        assert_eq!(l, ["a", "b", FLEX, "widget:clock", "widget:trash"]);
        let mut l = list(&["widget:clock"]);
        add(&mut l, "a");
        assert_eq!(l, ["widget:clock", "a"]);
    }

    #[test]
    fn name_tag_grows_with_the_name_up_to_a_limit() {
        let (short, long) = (tip_size("Uhr"), tip_size(&"Sehr langer Name ".repeat(20)));
        assert!(short.0 < tip_size("Einstellungen").0 && short.1 == long.1);
        assert!(long.0 as f32 <= TIP_MAX + 2.0 * tokens().spacing("md") as f32 + 1.0);
        assert!(render_tip("Uhr", 2.0).pm.data().iter().any(|b| *b > 0));
    }
}
