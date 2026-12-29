//! nocta-dock: das Dock von Nocta (wlr-layer-shell, Namensraum `nocta-dock`).
//!
//! Je nach Einstellung (`nocta_shell::dock::Settings`) steht es nur auf dem Hauptbildschirm,
//! gleich auf allen, oder jeder Bildschirm hat ein eigenes. Zu jedem Dock gehört ein unsichtbarer
//! Streifen am Bildschirmrand (`nocta-dock-edge`): Er hält den Platz frei, solange das Dock stehen
//! bleibt, und klappt es aus, wenn es versteckt oder verdeckt ist.
//!
//! Kacheln lassen sich jederzeit mit der Maus verschieben; Rechtsklick → „Dock bearbeiten“ öffnet
//! daneben die Tafel aus `nocta_shell::dock_edit` (D-119).

use nocta_design::motion::Anim;
use nocta_shell::bar;
use nocta_shell::canvas;
use nocta_shell::desktop::{self, App};
use nocta_shell::dock::{self, Edge, Entry, Hide, Layout, Look, Running, Settings, Tile, Win, Windows};
use nocta_shell::dock_edit::{self, Panel};
use nocta_shell::dock_preview::{self, Cell, Grid};
use nocta_shell::dock_widgets::{self, Kind};
use nocta_shell::icons;
use nocta_shell::live::Live;
use nocta_shell::menu;
use nocta_shell::player;
use nocta_shell::reveal::{self, Reveal};
use smithay_client_toolkit::reexports::calloop::channel;
use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay_client_toolkit::reexports::calloop::{EventLoop, LoopHandle};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::protocol::{wl_output, wl_pointer, wl_seat, wl_shm, wl_surface};
use smithay_client_toolkit::reexports::client::{Connection, QueueHandle};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_compositor, delegate_layer, delegate_output, delegate_pointer, delegate_registry, delegate_seat, delegate_shm,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
        WaylandSurface,
    },
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime};
use tiny_skia::Pixmap;

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;
/// So weit muss der Zeiger gehen, bis aus einem Klick ein Verschieben wird
const DRAG: f64 = 8.0;

/// So lange muss der Zeiger auf einer Kachel stehen, bis ihr Name erscheint
const TIP_WAIT: Duration = Duration::from_millis(250);
/// Bei laufenden Apps: bis die Vorschau ihrer Fenster erscheint
const PREVIEW_WAIT: Duration = Duration::from_millis(400);
/// Bei offener Vorschau, bis sie zur Nachbarkachel wechselt (der Weg zu ihr führt oft schräg darüber)
const PREVIEW_NEXT: Duration = Duration::from_millis(120);
/// So lange bleibt die Vorschau stehen, nachdem der Zeiger Kachel oder Vorschau verlassen hat
const PREVIEW_LINGER: Duration = Duration::from_millis(300);

/// Name der Kachel unter dem Zeiger (Layer-Fläche `nocta-dock-tip`, lässt Klicks durch)
struct Tip {
    layer: LayerSurface,
    screen: String,
    label: String,
    scale: i32,
    pos: (i32, i32),
    requested: (u32, u32),
    configured: Option<(u32, u32)>,
}

/// Vorschau der Fenster einer laufenden App (Layer-Fläche `nocta-dock-preview`)
struct Preview {
    layer: LayerSurface,
    screen: String,
    /// Kachel, zu der sie gehört
    key: String,
    cells: Vec<Cell>,
    grid: Grid,
    icon: Option<Pixmap>,
    scale: i32,
    pos: (i32, i32),
    requested: (u32, u32),
    configured: Option<(u32, u32)>,
    frame_pending: bool,
    hover: Option<dock_preview::Hit>,
    pressed: Option<dock_preview::Hit>,
    /// Hover-Anteil je Fenster
    glow: HashMap<u64, Anim>,
    /// Zeiger auf der Vorschau
    inside: bool,
    /// Seit wann er weder auf ihr noch auf der Kachel steht
    left: Option<Instant>,
    /// Zuletzt gemeldete Felder
    sent: Option<serde_json::Value>,
}

/// Offenes Kontextmenü (eigene Layer-Fläche `nocta-dock-menu`; der Compositor schließt sie bei
/// einem Klick daneben)
struct Menu {
    layer: LayerSurface,
    /// Bildschirm des Docks, zu dem es gehört
    screen: String,
    /// Kachel, auf die geklickt wurde
    key: Option<String>,
    title: String,
    rows: Vec<menu::Row>,
    acts: Vec<Option<dock::MenuAction>>,
    hover: Option<usize>,
    pressed: Option<usize>,
    anims: Vec<Anim>,
    configured: bool,
    frame_pending: bool,
}

/// Tafel zum Bearbeiten (Layer-Fläche `nocta-dock-edit`)
struct Edit {
    layer: LayerSurface,
    /// Bildschirm des Docks, das bearbeitet wird
    screen: String,
    panel: Panel,
    /// Lage auf dem Bildschirm
    pos: (i32, i32),
    scale: i32,
    requested: (u32, u32),
    configured: Option<(u32, u32)>,
    frame_pending: bool,
    /// Wo die Taste gedrückt wurde
    pressed_at: (f64, f64),
}

/// Kachel, die gerade am Zeiger hängt
struct Drag {
    screen: String,
    /// Zeile im Inhalt des Docks
    id: String,
    /// Inhalt ohne sie
    rest: Vec<String>,
    /// Wo sie jetzt läge; `None`: nicht (mehr) fest im Dock
    at: Option<usize>,
    /// Wo sie herkommt; `None`: aus der Tafel oder eine nur laufende App
    home: Option<usize>,
    /// Nummer des Angebots, wenn sie aus der Tafel kommt
    offer: Option<usize>,
    /// Zeiger über dem Dock (aus der Tafel erst nach dem Hinüberziehen)
    over: bool,
    /// Abstand des Zeigers von der Mitte der Kachel
    grab: f32,
    /// Mitte der Kachel entlang des Bildschirmrands
    pos: f32,
}

/// Dock auf einem Bildschirm
struct View {
    output: wl_output::WlOutput,
    /// Name des Bildschirms
    name: String,
    layer: LayerSurface,
    strip: LayerSurface,
    strip_size: Option<(u32, u32)>,
    look: Look,
    items: Vec<String>,
    entries: Vec<Entry>,
    layout: Layout,
    scale: i32,
    hover: Option<usize>,
    pressed: Option<usize>,
    /// Kachel, auf der die Taste gedrückt wurde, und wo (entlang des Rands zählt fürs Verschieben)
    grabbed: Option<(usize, (f64, f64))>,
    /// Entfernen-Knopf unter dem Zeiger
    badge: Option<usize>,
    configured: Option<(u32, u32)>,
    requested: (u32, u32),
    /// Zuletzt gesetzter Abstand (quer zum Rand, entlang des Rands)
    margins: Option<(i32, i32)>,
    /// Zuletzt gesetzter Eingabebereich des Streifens und freigehaltener Platz
    strip_set: Option<(i32, i32)>,
    shown: Option<Shown>,
    /// Animierte Hover-/Druck-Anteile je Eintrag (Schlüssel = Entry::key)
    hov_anim: HashMap<String, Anim>,
    press_anim: HashMap<String, Anim>,
    /// Anfang jeder Kachel entlang des Bildschirmrands: Beim Umordnen gleiten sie
    slots: HashMap<String, Anim>,
    /// Bis dahin gleiten sie auch ohne Zeiger noch an ihren Platz
    glide_until: Instant,
    frame_pending: bool,
    sent_icons: Option<serde_json::Value>,
    reveal: Reveal,
    /// „Fenster über dem Dock“: gerade nach vorn geholt
    raised: bool,
    /// Beim Startmenü über ein Vollbild gelegt
    over_full: bool,
    layer_now: Layer,
    /// Ein Fenster liegt an der Stelle des Docks
    covered: bool,
}

/// Was zuletzt gezeichnet wurde
#[derive(Clone, PartialEq)]
struct Shown {
    entries: Vec<Entry>,
    widgets: Vec<String>,
    hover: Option<usize>,
    pressed: Option<usize>,
    layout: Layout,
    scale: i32,
    editing: bool,
    badge: Option<usize>,
    /// Gezogene Kachel und ihre Stelle
    carried: Option<(usize, i32)>,
}

struct Dock {
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,
    shm: Shm,
    pool: SlotPool,
    compositor: CompositorState,
    layer_shell: LayerShell,
    handle: LoopHandle<'static, Dock>,
    views: Vec<View>,
    menu: Option<Menu>,
    edit: Option<Edit>,
    tip: Option<Tip>,
    preview: Option<Preview>,
    /// Angeklickte Kachel: Name und Vorschau erst wieder, wenn der Zeiger sie verlassen hat
    quiet: Option<String>,
    /// Kachel unter dem Zeiger (Bildschirm, Schlüssel) und seit wann
    pointed: Option<(String, String, Instant)>,
    drag: Option<Drag>,
    pointer: Option<wl_pointer::WlPointer>,
    apps: Vec<App>,
    apps_loaded: Instant,
    settings: Settings,
    settings_seen: Option<SystemTime>,
    /// Die obere Leiste hält Platz frei (sie versteckt sich nicht)
    bar_reserves: bool,
    primary: String,
    /// Bildschirme, auf denen ein Vollbild das Dock verdrängt
    full: Vec<String>,
    /// Bildschirme mit offenem Startmenü, je Verbindung
    starts: Vec<(u64, String)>,
    wins: Vec<Win>,
    icons: HashMap<(String, u32), Pixmap>,
    /// Wiedergabe, Timer, Wetter, Auslastung; erst da, wenn ein Widget sie braucht
    live: Option<Live>,
    sampled: Option<Instant>,
    wake: channel::Sender<()>,
    qh: QueueHandle<Dock>,
}

fn settings_mtime() -> Option<SystemTime> {
    Settings::path().and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok())
}

/// Überlappen sich zwei Flächen (x, y, Breite, Höhe)?
fn overlap(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

fn saved(r: std::io::Result<()>) {
    if let Err(err) = r {
        eprintln!("nocta-dock: Dock nicht gespeichert: {err}");
    }
}

impl Drag {
    /// Inhalt, wenn die Kachel an Stelle `at` liegt
    fn with(&self, at: Option<usize>) -> Vec<String> {
        let mut l = self.rest.clone();
        if let Some(n) = at {
            l.insert(n.min(l.len()), self.id.clone());
        }
        l
    }

    fn find(&self, entries: &[Entry]) -> Option<usize> {
        self.find_at(entries, self.at)
    }

    fn find_at(&self, entries: &[Entry], at: Option<usize>) -> Option<usize> {
        entries.iter().position(|e| if at.is_some() { e.item == at } else { e.item.is_none() && e.key == self.id })
    }
}

fn margin() -> i32 {
    nocta_design::tokens().dock.margin as i32
}

impl View {
    fn upright(&self) -> bool {
        self.look.edge != Edge::Bottom
    }
}

impl Dock {
    // ---- Bildschirme und Inhalt --------------------------------------------------------------

    fn output_name(&self, o: &wl_output::WlOutput) -> String {
        self.output_state.info(o).and_then(|i| i.name).unwrap_or_default()
    }

    /// Lage und Größe eines Bildschirms (logisch)
    fn screen(&self, o: &wl_output::WlOutput) -> (i32, i32, i32, i32) {
        let Some(i) = self.output_state.info(o) else { return (0, 0, 1920, 1080) };
        let (x, y) = i.logical_position.unwrap_or(i.location);
        let (w, h) = i.logical_size.or_else(|| i.modes.iter().find(|m| m.current).map(|m| m.dimensions)).unwrap_or((1920, 1080));
        (x, y, w, h)
    }

    /// Bereich entlang des Rands, in dem das Dock liegen darf: (Anfang, Länge)
    fn span(&self, v: &View) -> (i32, i32) {
        let (_, _, w, h) = self.screen(&v.output);
        let gap = bar::margin();
        if !v.upright() {
            return (gap, w - 2 * gap);
        }
        // Seitlich beginnt es unter der Leiste, sofern sie stehen bleibt
        let top = if self.bar_reserves { bar::margin() + bar::height() } else { 0 };
        (top + gap, h - top - 2 * gap)
    }

    fn refresh(&mut self) {
        if self.apps_loaded.elapsed() > Duration::from_secs(10) {
            self.apps = desktop::load_all();
            self.apps_loaded = Instant::now();
        }
        let seen = settings_mtime();
        if seen != self.settings_seen {
            self.settings_seen = seen;
            self.settings = Settings::load();
        }
        self.bar_reserves = !bar::Config::load().autohide;
        if let Some(v) = nocta_shell::ipc(&serde_json::json!({"cmd": "windows"})) {
            if let Some(p) = v["primary"].as_str() {
                self.primary = p.into();
            }
            self.full = v["fullscreen_on"].as_array().into_iter().flatten().filter_map(|n| Some(n.as_str()?.to_string())).collect();
            let n = |w: &serde_json::Value, k: &str| w[k].as_i64().unwrap_or(0) as i32;
            self.wins = v["windows"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|w| Win {
                    id: w["id"].as_u64().unwrap_or(0),
                    app_id: w["app_id"].as_str().unwrap_or("").to_string(),
                    focused: w["focused"].as_bool().unwrap_or(false),
                    minimized: w["minimized"].as_bool().unwrap_or(false),
                    title: w["title"].as_str().unwrap_or("").to_string(),
                    rect: (n(w, "x"), n(w, "y"), n(w, "width"), n(w, "height")),
                })
                .collect();
        }
        self.sync();
        self.feed_widgets();
        for i in 0..self.views.len() {
            self.fill(i);
            self.settle(i);
            self.redraw(i);
        }
        self.update_edit();
        self.update_tip();
    }

    /// Docks an Bildschirme und Einstellungen angleichen
    fn sync(&mut self) {
        let shared = dock::items(&self.apps);
        let outputs: Vec<_> = self.output_state.outputs().map(|o| (self.output_name(&o), o)).collect();
        // Der Compositor kennt den Hauptbildschirm; ohne ihn (fremde Sitzung) der erste
        let primary = outputs.iter().find(|(n, _)| *n == self.primary).or(outputs.first()).map(|(n, _)| n.clone());
        let want: Vec<_> = outputs
            .into_iter()
            .filter_map(|(n, o)| {
                let (look, items) = self.settings.on(&n, Some(&n) == primary.as_ref(), &shared)?;
                Some((n, o, look, items))
            })
            .collect();
        // Anderer Rand: neue Flächen, sie blenden dort ein
        self.views.retain(|v| want.iter().any(|(_, o, l, _)| *o == v.output && l.edge == v.look.edge));
        for (name, output, look, items) in want {
            match self.views.iter_mut().find(|v| v.output == output) {
                Some(v) => (v.name, v.look, v.items) = (name, look, items),
                None => self.open(name, output, look, items),
            }
        }
        if self.menu.as_ref().is_some_and(|m| !self.views.iter().any(|v| v.name == m.screen)) {
            self.menu = None;
        }
        if self.edit.as_ref().is_some_and(|e| !self.views.iter().any(|v| v.name == e.screen)) {
            self.edit = None;
        }
        if self.drag.as_ref().is_some_and(|d| !self.views.iter().any(|v| v.name == d.screen)) {
            self.drag = None;
        }
    }

    fn open(&mut self, name: String, output: wl_output::WlOutput, look: Look, items: Vec<String>) {
        let surface = self.compositor.create_surface(&self.qh);
        let layer = self.layer_shell.create_layer_surface(&self.qh, surface, Layer::Top, Some("nocta-dock"), Some(&output));
        // Die Lage rechnet das Dock selbst aus (`place`), unabhängig von anderen Flächen
        layer.set_anchor(match look.edge {
            Edge::Bottom => Anchor::BOTTOM | Anchor::LEFT,
            Edge::Left => Anchor::LEFT | Anchor::TOP,
            Edge::Right => Anchor::RIGHT | Anchor::TOP,
        });
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        let surface = self.compositor.create_surface(&self.qh);
        let strip = self.layer_shell.create_layer_surface(&self.qh, surface, Layer::Top, Some("nocta-dock-edge"), Some(&output));
        let depth = margin() as u32;
        match look.edge {
            Edge::Bottom => {
                strip.set_anchor(Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
                strip.set_size(0, depth);
            }
            Edge::Left => {
                strip.set_anchor(Anchor::LEFT | Anchor::TOP | Anchor::BOTTOM);
                strip.set_size(depth, 0);
            }
            Edge::Right => {
                strip.set_anchor(Anchor::RIGHT | Anchor::TOP | Anchor::BOTTOM);
                strip.set_size(depth, 0);
            }
        }
        strip.set_keyboard_interactivity(KeyboardInteractivity::None);
        let scale = self.output_state.info(&output).map_or(1, |o| o.scale_factor).clamp(1, 3);
        let layout = Layout::new(&[], &look, 1);
        let mut reveal = Reveal::default();
        if look.hide != Hide::Never {
            // Neu und zum Verstecken eingerichtet: kurz zeigen, wo es ist
            reveal.hold();
        }
        self.views.push(View {
            output,
            name,
            layer,
            strip,
            strip_size: None,
            look,
            items,
            entries: Vec::new(),
            layout,
            scale,
            hover: None,
            pressed: None,
            grabbed: None,
            badge: None,
            configured: None,
            requested: (0, 0),
            margins: None,
            strip_set: None,
            shown: None,
            hov_anim: HashMap::new(),
            press_anim: HashMap::new(),
            slots: HashMap::new(),
            glide_until: Instant::now(),
            frame_pending: false,
            sent_icons: None,
            reveal,
            raised: false,
            over_full: false,
            layer_now: Layer::Top,
            covered: false,
        });
    }

    fn editing(&self, v: &View) -> bool {
        self.edit.as_ref().is_some_and(|e| e.screen == v.name)
    }

    fn dragging(&self, v: &View) -> Option<&Drag> {
        self.drag.as_ref().filter(|d| d.screen == v.name)
    }

    /// Was das Dock gerade zeigt: der gespeicherte Inhalt, beim Verschieben schon umgeordnet
    fn shown_items(&self, v: &View) -> Vec<String> {
        match self.dragging(v) {
            Some(d) => d.with(d.at),
            None => v.items.clone(),
        }
    }

    /// Kacheln und Maße für einen Inhalt
    fn compose(&self, v: &View, items: &[String]) -> (Vec<Entry>, Layout) {
        let screen = self.screen(&v.output);
        let entries = match v.look.running {
            Running::All => dock::entries(items, &self.apps, &self.wins),
            Running::Screen => {
                let here: Vec<Win> = self
                    .wins
                    .iter()
                    // Minimierte haben keinen Platz mehr auf einem Bildschirm, sie bleiben überall greifbar
                    .filter(|w| w.minimized || overlap((w.rect.0 + w.rect.2 / 2, w.rect.1 + w.rect.3 / 2, 1, 1), screen))
                    .cloned()
                    .collect();
                dock::entries(items, &self.apps, &here)
            }
            Running::Off => {
                let mut e = dock::entries(items, &self.apps, &self.wins);
                e.retain(|e| e.pinned && e.key != dock::RUNNING);
                e
            }
        };
        let layout = Layout::arrange(&entries, &v.look, self.span(v).1, self.editing(v));
        (entries, layout)
    }

    /// Kacheln eines Docks neu zusammenstellen
    fn fill(&mut self, i: usize) {
        let v = &self.views[i];
        let (entries, layout) = self.compose(v, &self.shown_items(v));
        let v = &mut self.views[i];
        // Laufende Bewegungen gehören zum Schlüssel, der Zeiger zur Stelle
        v.hover = v.hover.filter(|h| *h < entries.len());
        v.pressed = v.pressed.filter(|h| *h < entries.len());
        (v.entries, v.layout) = (entries, layout);
        let px = v.layout.icon.round() as u32 * v.scale as u32;
        for e in v.entries.iter().filter(|e| e.tile == Tile::App) {
            self.icons.entry((e.key.clone(), px)).or_insert_with(|| icons::for_app(&e.icon, &e.label, px));
        }
        let mut used: Vec<u32> = self.views.iter().map(|v| v.layout.icon.round() as u32 * v.scale as u32).collect();
        used.extend(self.edit.as_ref().map(|e| dock_edit::ICON as u32 * e.scale as u32));
        self.icons.retain(|(_, s), _| used.contains(s));
    }

    fn has(&self, f: impl Fn(Kind) -> bool) -> bool {
        self.views.iter().flat_map(|v| &v.items).filter_map(|i| i.strip_prefix("widget:")).filter_map(Kind::from_id).any(f)
    }

    /// Daten für die Widgets nachladen
    fn feed_widgets(&mut self) {
        if self.live.is_none() && self.has(Kind::live) {
            let wake = self.wake.clone();
            let live = Live::new(player::spawn(move || {
                let _ = wake.send(());
            }));
            let wake = self.wake.clone();
            live.spawn_slow(
                || (Settings::load().uses(Kind::Weather, &dock::items(&[])), false),
                move || {
                    let _ = wake.send(());
                },
            );
            self.live = Some(live);
        }
        let system = self.has(|k| k == Kind::System);
        let Some(l) = &mut self.live else { return };
        l.refresh();
        l.apply(&nocta_shell::island::Config::load());
        if system && self.sampled.is_none_or(|t| t.elapsed() >= Duration::from_millis(1900)) {
            self.sampled = Some(Instant::now());
            l.sample_load();
        }
    }

    // ---- Lage und Verstecken -----------------------------------------------------------------

    /// Stelle des ausgeklappten Docks auf seinem Bildschirm: Abstand entlang des Rands
    fn along(&self, v: &View) -> i32 {
        self.along_of(v, &v.layout)
    }

    fn along_of(&self, v: &View, l: &Layout) -> i32 {
        let (start, room) = self.span(v);
        let len = if v.upright() { l.h } else { l.w };
        match v.look.align {
            _ if v.look.stretch => start,
            dock::Align::Start => start,
            // Mitte des Bildschirms, nicht der Restfläche
            dock::Align::Center if !v.upright() => (self.screen(&v.output).2 - len) / 2,
            dock::Align::Center => start + (room - len) / 2,
            dock::Align::End => start + room - len,
        }
    }

    /// Fläche des ausgeklappten Docks in globalen Koordinaten
    fn rect(&self, v: &View) -> (i32, i32, i32, i32) {
        let (sx, sy, sw, sh) = self.screen(&v.output);
        let (a, m, l) = (self.along(v), margin(), &v.layout);
        match v.look.edge {
            Edge::Bottom => (sx + a, sy + sh - m - l.h, l.w, l.h),
            Edge::Left => (sx + m, sy + a, l.w, l.h),
            Edge::Right => (sx + sw - m - l.w, sy + a, l.w, l.h),
        }
    }

    /// Klappt dieses Dock gerade zum Startmenü aus? Hat der Bildschirm des Menüs kein Dock, alle anderen.
    fn starting(&self, v: &View) -> bool {
        self.starts.iter().any(|(_, s)| *s == v.name || !self.views.iter().any(|o| o.name == *s))
    }

    /// Entscheiden, ob das Dock gerade zu sehen ist, und es dorthin gleiten lassen
    fn settle(&mut self, i: usize) {
        let v = &self.views[i];
        let area = self.rect(v);
        let covered = self.wins.iter().any(|w| !w.minimized && overlap(w.rect, area));
        // Menü, Bearbeiten und Verschieben halten es offen
        let busy = self.editing(v) || self.dragging(v).is_some();
        let menu =
            busy || self.menu.as_ref().is_some_and(|m| m.screen == v.name) || self.preview.as_ref().is_some_and(|p| p.screen == v.name);
        let (start, full) = (self.starting(v), self.full.contains(&v.name));
        let v = &mut self.views[i];
        v.covered = covered;
        let held = start || menu || v.reveal.held();
        if !full {
            v.over_full = false;
        } else if start && !v.over_full {
            // Im Vollbild ist das Dock gar nicht zu sehen: vom Rand her davor schieben
            v.over_full = true;
            v.reveal.slide = Anim::still(1.0);
        }
        if v.over_full {
            v.reveal.show(held);
            if v.reveal.hidden() && v.reveal.slide.done() {
                v.over_full = false;
                if v.look.hide == Hide::Never {
                    v.reveal.slide = Anim::still(0.0);
                }
            }
        }
        let layer = match (v.look.hide, v.look.windows) {
            _ if v.over_full => Layer::Overlay,
            (Hide::Never, Windows::Over) => {
                if !v.raised && covered && (busy || start || v.reveal.summoned()) {
                    // Liegt hinter einem Fenster: vom Rand her davor schieben
                    v.raised = true;
                    v.reveal.slide = Anim::still(1.0);
                }
                if v.raised {
                    v.reveal.show(held || !covered);
                    let gone = v.reveal.hidden() && v.reveal.slide.done();
                    if gone || (!held && !covered && v.reveal.slide.done()) {
                        v.raised = false;
                        v.reveal.slide = Anim::still(0.0);
                    }
                } else {
                    v.reveal.show(true);
                }
                if v.raised {
                    Layer::Top
                } else {
                    Layer::Bottom
                }
            }
            (Hide::Never, _) => {
                v.reveal.show(true);
                Layer::Top
            }
            (Hide::Auto, _) => {
                v.reveal.show(held);
                Layer::Top
            }
            (Hide::Smart, _) => {
                v.reveal.show(held || !covered);
                Layer::Top
            }
        };
        if !(v.look.hide == Hide::Never && v.look.windows == Windows::Over) {
            v.raised = false;
        }
        if layer != v.layer_now {
            v.layer_now = layer;
            v.layer.set_layer(layer);
            v.margins = None; // mit dem nächsten Commit übernehmen
        }
        if let Some(t) = v.reveal.next() {
            let name = v.name.clone();
            let _ = self.handle.insert_source(Timer::from_duration(t), move |_, _, d: &mut Dock| {
                if let Some(i) = d.views.iter().position(|v| v.name == name) {
                    d.settle(i);
                }
                TimeoutAction::Drop
            });
        }
        self.set_strip(i);
        self.place(i);
    }

    /// Randabstand (samt Gleiten) setzen und das nächste Bild anfordern, solange es gleitet
    fn place(&mut self, i: usize) {
        let along = self.along(&self.views[i]);
        let v = &mut self.views[i];
        // Noch nicht eingerichtet oder gleich in neuer Größe: `redraw` setzt Größe und Lage zusammen
        if v.requested != (v.layout.w as u32, v.layout.h as u32) {
            return;
        }
        let across = margin() - v.reveal.offset(v.layout.thickness() + margin());
        let moving = !v.reveal.slide.done() && !v.frame_pending;
        if v.margins == Some((across, along)) && !moving {
            return;
        }
        Self::apply_margins(v, across, along);
        if moving {
            let s = v.layer.wl_surface();
            s.frame(&self.qh, s.clone());
            v.frame_pending = true;
        }
        v.layer.commit();
    }

    fn apply_margins(v: &mut View, across: i32, along: i32) {
        v.margins = Some((across, along));
        match v.look.edge {
            Edge::Bottom => v.layer.set_margin(0, 0, across, along),
            Edge::Left => v.layer.set_margin(along, 0, 0, across),
            Edge::Right => v.layer.set_margin(along, across, 0, 0),
        }
    }

    /// Streifen am Rand: Platz freihalten und auf den Zeiger warten
    fn set_strip(&mut self, i: usize) {
        let v = &mut self.views[i];
        let reserve = if v.look.reserves() { v.layout.thickness() + margin() } else { 0 };
        let waits = v.look.hide != Hide::Never || v.look.windows == Windows::Over;
        let away = v.reveal.hidden() || (v.layer_now == Layer::Bottom && v.covered);
        // Ausgeklappt gehört auch die Lücke zwischen Rand und Dock dazu, sonst klappt es darin zu
        let input = match (waits, away) {
            (false, _) => 0,
            (true, true) => reveal::STRIP,
            (true, false) => margin(),
        };
        if v.strip_set == Some((reserve, input)) {
            return;
        }
        v.strip_set = Some((reserve, input));
        v.strip.set_exclusive_zone(reserve);
        if let Ok(r) = Region::new(&self.compositor) {
            if input > 0 {
                let (d, far) = (margin(), 1 << 16);
                match v.look.edge {
                    Edge::Bottom => r.add(0, d - input, far, input),
                    Edge::Left => r.add(0, 0, input, far),
                    Edge::Right => r.add(d - input, 0, input, far),
                }
            }
            v.strip.wl_surface().set_input_region(Some(r.wl_region()));
        }
        v.strip.commit();
    }

    // ---- Zeichnen ----------------------------------------------------------------------------

    fn redraw(&mut self, i: usize) {
        let along = self.along(&self.views[i]);
        let editing = self.editing(&self.views[i]);
        let drag = self.drag.as_ref().filter(|d| d.screen == self.views[i].name && d.over);
        let v = &mut self.views[i];
        let across = margin() - v.reveal.offset(v.layout.thickness() + margin());
        let want = (v.layout.w as u32, v.layout.h as u32);
        if want != v.requested {
            v.requested = want;
            v.layer.set_size(want.0, want.1);
            // Lage gleich mit: Der Compositor kürzt, was am alten Platz über den Bildschirm ragte
            Self::apply_margins(v, across, along);
            v.layer.commit();
            return; // nach dem Configure zeichnen
        }
        if v.configured != Some(want) {
            return;
        }
        // Ziele der Animationen nachführen (unterbrechbar, ab aktuellem Wert)
        let m = &nocta_design::tokens().motion;
        for (j, e) in v.entries.iter().enumerate() {
            let h = if v.hover == Some(j) { 1.0 } else { 0.0 };
            let p = if v.pressed == Some(j) { 1.0 } else { 0.0 };
            let (dh, ch) = if h > 0.5 { (m.open, m.ease_spring) } else { (m.hover, m.ease_out) };
            v.hov_anim.entry(e.key.clone()).or_insert_with(|| Anim::still(0.0)).retarget(h, dh, ch);
            v.press_anim.entry(e.key.clone()).or_insert_with(|| Anim::still(0.0)).retarget(p, m.press, m.ease_out);
        }
        // Gezeichnete Stellen: Beim Umordnen gleiten die Kacheln, die gezogene hängt am Zeiger
        let carried = drag.and_then(|d| Some((d.find(&v.entries)?, d.pos)));
        let glide = editing || drag.is_some() || Instant::now() < v.glide_until;
        let mut drawn = v.layout.clone();
        for (j, e) in v.entries.iter().enumerate() {
            let (start, len) = v.layout.extent(j);
            let a = v.slots.entry(e.key.clone()).or_insert_with(|| Anim::still(start + along as f32));
            if let Some((_, pos)) = carried.filter(|c| c.0 == j) {
                let end = if v.look.edge == Edge::Bottom { drawn.w } else { drawn.h } as f32;
                let at = (pos - len / 2.0 - along as f32).round().clamp(0.0, (end - len).max(0.0));
                *a = Anim::still(at + along as f32);
            } else if glide {
                a.retarget(start + along as f32, m.normal, m.ease_out);
            } else if a.to != start + along as f32 {
                *a = Anim::still(start + along as f32);
            }
            // Auf ganze Pixel, sonst werden die Symbole unscharf
            drawn.put(j, a.value().round() - along as f32);
        }
        let carried = carried.map(|(j, _)| (j, drawn.extent(j).0 as i32));
        let animating = v.entries.iter().any(|e| !v.hov_anim[&e.key].done() || !v.press_anim[&e.key].done() || !v.slots[&e.key].done());
        let live = self.live.as_ref();
        let widgets = v.entries.iter().filter_map(|e| if let Tile::Widget(k) = e.tile { Some(k.key(live)) } else { None }).collect();
        let state = Shown {
            entries: v.entries.clone(),
            widgets,
            hover: v.hover,
            pressed: v.pressed,
            layout: v.layout.clone(),
            scale: v.scale,
            editing,
            badge: v.badge,
            carried,
        };
        if v.shown.as_ref() == Some(&state) && !animating {
            self.send_icons(i);
            return;
        }
        if carried.is_some() && v.frame_pending {
            return; // schnelle Mäuse melden sich öfter, als der Bildschirm zeigt
        }
        let mut hov: Vec<f32> = v.entries.iter().map(|e| v.hov_anim[&e.key].value()).collect();
        let prs: Vec<f32> = v.entries.iter().map(|e| v.press_anim[&e.key].value()).collect();
        let px = v.layout.icon.round() as u32 * v.scale as u32;
        let mut icons: Vec<Option<Pixmap>> = v.entries.iter().map(|e| self.icons.get(&(e.key.clone(), px)).cloned()).collect();
        let (mut entries, mut prs) = (v.entries.clone(), prs);
        if let Some((j, _)) = carried {
            // Die gezogene Kachel angehoben und über allen anderen
            hov[j] = 1.0;
            entries[j..].rotate_left(1);
            drawn.tiles[j..].rotate_left(1);
            icons[j..].rotate_left(1);
            hov[j..].rotate_left(1);
            prs[j..].rotate_left(1);
        }
        let mut c = dock::render(&entries, &drawn, v.scale as f32, &icons, &hov, &prs, |c, k, r, h| dock_widgets::draw(c, k, r, h, live));
        if editing || carried.is_some() {
            let over = v.badge.and_then(|j| v.entries.get(j)).map(|e| e.key.as_str());
            dock::render_marks(&mut c, &entries, &drawn, editing && carried.is_none(), over);
        }
        let (w, h) = (c.pm.width() as i32, c.pm.height() as i32);
        let px = c.into_argb();
        let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
        canvas[..px.len()].copy_from_slice(&px); // Slot ist auf 64 Byte aufgerundet
        let s = v.layer.wl_surface();
        s.set_buffer_scale(v.scale);
        s.damage_buffer(0, 0, w, h);
        if (animating || carried.is_some()) && !v.frame_pending {
            s.frame(&self.qh, s.clone()); // nächstes Bild, solange sich etwas bewegt
            v.frame_pending = true;
        }
        if buffer.attach_to(s).is_ok() {
            v.layer.commit();
            v.shown = Some(state);
        }
        self.send_icons(i);
    }

    /// Dem Compositor sagen, wo welches App-Symbol sitzt (Ziel für Minimieren/Zurückholen).
    fn send_icons(&mut self, i: usize) {
        let v = &mut self.views[i];
        let mut map = serde_json::Map::new();
        for (e, r) in v.entries.iter().zip(&v.layout.tiles) {
            for id in &e.windows {
                map.insert(id.clone(), serde_json::json!([r.x, r.y, r.w, r.h]));
            }
        }
        let icons = serde_json::Value::Object(map);
        if v.sent_icons.as_ref() != Some(&icons)
            && nocta_shell::ipc(&serde_json::json!({"cmd": "dock_icons", "output": v.name, "icons": icons})).is_some()
        {
            v.sent_icons = Some(icons);
        }
    }

    /// Unsichtbarer Inhalt für den Randstreifen (ohne Puffer gilt er nicht als vorhanden)
    fn draw_strip(&mut self, i: usize) {
        let Some((w, h)) = self.views[i].strip_size.filter(|(w, h)| *w > 0 && *h > 0) else { return };
        let (w, h) = (w as i32, h as i32);
        let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
        canvas.fill(0);
        let strip = &self.views[i].strip;
        if buffer.attach_to(strip.wl_surface()).is_ok() {
            strip.commit();
        }
    }

    // ---- Name und Vorschau unter dem Zeiger --------------------------------------------------

    /// In `wait` noch einmal nach dem Zeiger sehen
    fn look_again(&self, wait: Duration) {
        let timer = Timer::from_duration(wait + Duration::from_millis(5));
        let _ = self.handle.insert_source(timer, |_, _, d: &mut Dock| {
            d.update_tip();
            TimeoutAction::Drop
        });
    }

    /// Namensschild bzw. Fenstervorschau zeigen, versetzen oder wegnehmen, je nachdem, wo der
    /// Zeiger steht: laufende Apps zeigen ihre Fenster, alles andere seinen Namen
    fn update_tip(&mut self) {
        let editing = self.edit.is_some();
        let busy = self.menu.is_some() || self.drag.is_some();
        let at = self.views.iter().enumerate().find_map(|(i, v)| {
            let j = v.hover.filter(|_| !busy && !v.reveal.hidden())?;
            Some((i, j, v.entries.get(j).filter(|e| !e.label.is_empty())?))
        });
        let Some((i, j, e)) = at else {
            (self.tip, self.pointed, self.quiet) = (None, None, None);
            return self.keep_preview(busy);
        };
        if self.quiet.as_ref().is_some_and(|k| *k != e.key) {
            self.quiet = None;
        }
        if self.quiet.is_some() {
            self.tip = None;
            return self.close_preview();
        }
        let v = &self.views[i];
        let (screen, label, scale) = (v.name.clone(), e.label.clone(), v.scale);
        let (key, windows) = (e.key.clone(), e.tile == Tile::App && !e.ids.is_empty() && !editing && v.look.preview);
        let known = self.pointed.as_ref().filter(|(s, k, _)| *s == screen && *k == key).map(|p| p.2);
        let since = known.unwrap_or_else(Instant::now);
        self.pointed = Some((screen.clone(), key.clone(), since));
        // Das erste wartet kurz, zum Nachbarn wandert ein sichtbares Schild sofort mit
        let wait = if let Some(p) = self.preview.as_ref().filter(|p| p.screen == screen) {
            if p.key == key {
                Duration::ZERO
            } else {
                PREVIEW_NEXT
            }
        } else if self.tip.as_ref().is_some_and(|t| t.screen == screen) {
            Duration::ZERO
        } else if windows {
            PREVIEW_WAIT
        } else {
            TIP_WAIT
        };
        if let Some(rest) = wait.checked_sub(since.elapsed()).filter(|r| !r.is_zero()) {
            // Ein Wecker je Kachel genügt, der Zeiger meldet sich bei jeder Bewegung
            if known.is_none() {
                self.look_again(rest);
            }
            return;
        }
        if windows {
            self.tip = None;
            return self.show_preview(i, j);
        }
        self.close_preview();
        let Some(v) = self.views.get(i) else { return };
        let (w, h) = dock::tip_size(&label);
        let (sx, sy, sw, sh) = self.screen(&v.output);
        let (dx, dy, dw, _) = self.rect(v);
        let (dx, dy, tile) = (dx - sx, dy - sy, v.layout.tiles[j]);
        let gap = nocta_design::tokens().spacing("sm") as i32;
        let (cx, cy) = (dx + tile.cx() as i32, dy + tile.cy() as i32);
        let (x, y) = match v.look.edge {
            Edge::Bottom => (cx - w / 2, dy - gap - h),
            Edge::Left => (dx + dw + gap, cy - h / 2),
            Edge::Right => (dx - gap - w, cy - h / 2),
        };
        let pos = (x.clamp(gap, (sw - w - gap).max(gap)), y.clamp(gap, (sh - h - gap).max(gap)));
        if self.tip.as_ref().is_none_or(|t| t.screen != screen) {
            let surface = self.compositor.create_surface(&self.qh);
            let layer = self.layer_shell.create_layer_surface(&self.qh, surface, Layer::Overlay, Some("nocta-dock-tip"), Some(&v.output));
            layer.set_anchor(Anchor::TOP | Anchor::LEFT);
            layer.set_exclusive_zone(-1);
            layer.set_keyboard_interactivity(KeyboardInteractivity::None);
            if let Ok(none) = Region::new(&self.compositor) {
                layer.wl_surface().set_input_region(Some(none.wl_region()));
            }
            self.tip = Some(Tip { layer, screen, label: String::new(), scale, pos: (0, 0), requested: (0, 0), configured: None });
        }
        let Some(t) = &mut self.tip else { return };
        let want = (w as u32, h as u32);
        if t.label == label && t.pos == pos && t.scale == scale {
            return;
        }
        let same = t.requested == want;
        (t.label, t.pos, t.scale, t.requested) = (label, pos, scale, want);
        t.layer.set_margin(pos.1, 0, 0, pos.0);
        t.layer.set_size(want.0, want.1);
        t.layer.commit();
        if same {
            self.draw_tip(); // gleiche Größe: Es kommt kein Configure
        }
    }

    /// Vorschau der Fenster von Kachel `j` öffnen, versetzen oder auffrischen
    fn show_preview(&mut self, i: usize, j: usize) {
        let v = &self.views[i];
        let Some(e) = v.entries.get(j) else { return };
        let mut cells: Vec<Cell> = self
            .wins
            .iter()
            .filter(|w| e.ids.contains(&w.id))
            .map(|w| Cell {
                id: w.id,
                title: if w.title.trim().is_empty() { e.label.clone() } else { w.title.clone() },
                minimized: w.minimized,
                size: (w.rect.2, w.rect.3),
            })
            .collect();
        // In der Reihenfolge des Öffnens: Beim Anklicken soll nichts den Platz tauschen
        cells.sort_by_key(|c| c.id);
        if cells.is_empty() {
            return self.close_preview();
        }
        let (sx, sy, sw, sh) = self.screen(&v.output);
        let (dx, dy, dw, _) = self.rect(v);
        let (dx, dy, tile) = (dx - sx, dy - sy, v.layout.tiles[j]);
        let gap = nocta_design::tokens().spacing("sm") as i32;
        let top = if self.bar_reserves { bar::margin() + bar::height() } else { 0 } + gap;
        let room = match v.look.edge {
            Edge::Bottom => (sw - 2 * gap, dy - gap - top),
            Edge::Left => (sw - dx - dw - 2 * gap, sh - gap - top),
            Edge::Right => (dx - 2 * gap, sh - gap - top),
        };
        let grid = Grid::new(&cells, room, v.upright(), v.look.pill);
        let (w, h) = grid.size;
        let (cx, cy) = (dx + tile.cx() as i32, dy + tile.cy() as i32);
        let (x, y) = match v.look.edge {
            Edge::Bottom => (cx - w / 2, dy - gap - h),
            Edge::Left => (dx + dw + gap, cy - h / 2),
            Edge::Right => (dx - gap - w, cy - h / 2),
        };
        let pos = (x.clamp(gap, (sw - w - gap).max(gap)), y.clamp(gap, (sh - h - gap).max(gap)));
        let (screen, key, scale) = (v.name.clone(), e.key.clone(), v.scale);
        if self.preview.as_ref().is_some_and(|p| p.screen != screen) {
            self.close_preview();
        }
        let v = &self.views[i];
        let Some(e) = v.entries.get(j) else { return };
        let icon = || Some(icons::for_app(&e.icon, &e.label, (dock_preview::ICON * scale) as u32));
        if self.preview.is_none() {
            let surface = self.compositor.create_surface(&self.qh);
            let ns = Some("nocta-dock-preview");
            let layer = self.layer_shell.create_layer_surface(&self.qh, surface, Layer::Overlay, ns, Some(&v.output));
            layer.set_anchor(Anchor::TOP | Anchor::LEFT);
            layer.set_exclusive_zone(-1);
            layer.set_keyboard_interactivity(KeyboardInteractivity::None);
            self.preview = Some(Preview {
                layer,
                screen,
                key: key.clone(),
                cells: Vec::new(),
                grid: Grid::default(),
                icon: icon(),
                scale,
                pos: (0, 0),
                requested: (0, 0),
                configured: None,
                frame_pending: false,
                hover: None,
                pressed: None,
                glow: HashMap::new(),
                inside: false,
                left: None,
                sent: None,
            });
        }
        let Some(p) = &mut self.preview else { return };
        if !p.inside {
            p.left = None;
        }
        if p.key != key || p.scale != scale {
            p.icon = icon();
        }
        let want = (w as u32, h as u32);
        if p.key == key && p.cells == cells && p.pos == pos && p.requested == want && p.scale == scale {
            return;
        }
        // Andere Fenster unter dem Zeiger als eben: Hervorhebung und Druck gelten nicht mehr
        if p.cells.iter().map(|c| c.id).ne(cells.iter().map(|c| c.id)) {
            (p.hover, p.pressed) = (None, None);
            p.glow.retain(|id, _| cells.iter().any(|c| c.id == *id));
        }
        let same = p.requested == want;
        (p.key, p.cells, p.grid, p.pos, p.scale, p.requested) = (key, cells, grid, pos, scale, want);
        p.layer.set_margin(pos.1, 0, 0, pos.0);
        p.layer.set_size(want.0, want.1);
        p.layer.commit();
        if same {
            self.draw_preview(); // gleiche Größe: Es kommt kein Configure
        }
    }

    /// Kein Zeiger auf einer Kachel: Die Vorschau bleibt, solange er auf ihr steht oder gerade
    /// zu ihr unterwegs ist
    fn keep_preview(&mut self, busy: bool) {
        let Some(p) = &mut self.preview else { return };
        if busy {
            return self.close_preview();
        }
        if !p.inside {
            match p.left {
                None => {
                    p.left = Some(Instant::now());
                    return self.look_again(PREVIEW_LINGER);
                }
                Some(t) if t.elapsed() < PREVIEW_LINGER => return,
                Some(_) => return self.close_preview(),
            }
        }
        p.left = None;
        // Titel, neue und geschlossene Fenster nachführen
        let at = self.views.iter().position(|v| v.name == p.screen);
        let tile = at.and_then(|i| Some((i, self.views[i].entries.iter().position(|e| e.key == p.key && !e.ids.is_empty())?)));
        match tile {
            Some((i, j)) => self.show_preview(i, j),
            None => self.close_preview(),
        }
    }

    fn close_preview(&mut self) {
        let Some(p) = self.preview.take() else { return };
        nocta_shell::ipc(&serde_json::json!({"cmd": "dock_preview", "thumbs": []}));
        // Ein verstecktes Dock darf jetzt wieder einklappen
        if let Some(i) = self.views.iter().position(|v| v.name == p.screen) {
            self.settle(i);
        }
    }

    fn draw_preview(&mut self) {
        let Some(p) = self.preview.as_mut().filter(|p| p.configured == Some(p.requested)) else { return };
        let m = &nocta_design::tokens().motion;
        let on = p.hover.map(|h| h.cell());
        let glow: Vec<f32> = p
            .cells
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let a = p.glow.entry(c.id).or_insert_with(|| Anim::still(0.0));
                a.retarget(if on == Some(i) { 1.0 } else { 0.0 }, m.hover, m.ease_out);
                a.value()
            })
            .collect();
        let c = dock_preview::render(&p.cells, &p.grid, p.hover, &glow, p.icon.as_ref(), p.scale as f32);
        let (w, h) = (c.pm.width() as i32, c.pm.height() as i32);
        let px = c.into_argb();
        let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
        canvas[..px.len()].copy_from_slice(&px);
        let thumbs: Vec<_> = p
            .cells
            .iter()
            .take(p.grid.len())
            .enumerate()
            .map(|(i, c)| serde_json::json!({"id": c.id, "rect": p.grid.thumb(i), "pill": p.grid.pill(i)}))
            .collect();
        let fields = serde_json::json!({"cmd": "dock_preview", "output": p.screen, "size": [p.grid.size.0, p.grid.size.1], "radius": Grid::radius(), "thumbs": thumbs});
        if p.sent.as_ref() != Some(&fields) && nocta_shell::ipc(&fields).is_some() {
            p.sent = Some(fields);
        }
        let s = p.layer.wl_surface();
        s.set_buffer_scale(p.scale);
        s.damage_buffer(0, 0, w, h);
        if !p.frame_pending && p.glow.values().any(|a| !a.done()) {
            s.frame(&self.qh, s.clone());
            p.frame_pending = true;
        }
        if buffer.attach_to(s).is_ok() {
            p.layer.commit();
        }
    }

    fn preview_pointer(&mut self, ev: &PointerEvent) {
        use dock_preview::Hit;
        let Some(p) = &mut self.preview else { return };
        let at = p.grid.hit(ev.position.0, ev.position.1);
        match ev.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                (p.inside, p.left) = (true, None);
                if p.hover == at {
                    return;
                }
                p.hover = at;
            }
            PointerEventKind::Leave { .. } => {
                (p.inside, p.hover, p.pressed) = (false, None, None);
                self.draw_preview();
                return self.update_tip();
            }
            PointerEventKind::Press { button: BTN_LEFT | BTN_MIDDLE, .. } => p.pressed = at,
            PointerEventKind::Release { button: button @ (BTN_LEFT | BTN_MIDDLE), .. } => {
                let Some(hit) = p.pressed.take().filter(|h| at == Some(*h)) else { return };
                let Some(id) = p.cells.get(hit.cell()).map(|c| c.id) else { return };
                // × oder Mausrad-Klick schließt das Fenster, sonst kommt es nach vorn
                let close = button == BTN_MIDDLE || matches!(hit, Hit::Close(_));
                let cmd = if close { "close_window" } else { "activate_window" };
                if nocta_shell::ipc(&serde_json::json!({"cmd": cmd, "id": id})).is_none() {
                    eprintln!("nocta-dock: Compositor nicht erreichbar");
                }
                if !close {
                    self.close_preview();
                }
                return self.refresh();
            }
            _ => return,
        }
        self.draw_preview();
    }

    fn draw_tip(&mut self) {
        let Some(t) = self.tip.as_ref().filter(|t| t.configured == Some(t.requested)) else { return };
        let c = dock::render_tip(&t.label, t.scale as f32);
        let (w, h) = (c.pm.width() as i32, c.pm.height() as i32);
        let px = c.into_argb();
        let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
        canvas[..px.len()].copy_from_slice(&px);
        let s = t.layer.wl_surface();
        s.set_buffer_scale(t.scale);
        s.damage_buffer(0, 0, w, h);
        if buffer.attach_to(s).is_ok() {
            t.layer.commit();
        }
    }

    // ---- Verschieben -------------------------------------------------------------------------

    /// Kachel `j` von ihrem Platz nehmen
    fn lift(&mut self, i: usize, j: usize, from: f32) {
        let along = self.along(&self.views[i]) as f32;
        let v = &mut self.views[i];
        let Some(e) = v.entries.get(j) else { return };
        // Fenster ohne Startdatei lassen sich nicht ablegen
        if e.item.is_none() && e.app.is_none() {
            return;
        }
        let (start, len) = v.layout.extent(j);
        let mut rest = v.items.clone();
        let id = match e.item {
            Some(n) if n < rest.len() => rest.remove(n),
            _ => e.key.clone(),
        };
        let pos = start + len / 2.0;
        let (screen, home) = (v.name.clone(), e.item);
        (v.hover, v.pressed, v.badge) = (None, None, None);
        self.drag = Some(Drag { screen, id, rest, at: home, home, offer: None, over: true, grab: from - pos, pos: pos + along });
    }

    /// Die gezogene Kachel dorthin sortieren, wo sie dem Zeiger am nächsten liegt
    fn drag_step(&mut self) {
        let Some(d) = &self.drag else { return };
        let Some(i) = self.views.iter().position(|v| v.name == d.screen) else { return };
        if self.views[i].frame_pending {
            return; // mit dem nächsten Bild
        }
        let v = &self.views[i];
        let mut best: (Option<usize>, f32) = (None, f32::MAX);
        if d.over {
            // Eine nur laufende App darf auch bleiben, was sie ist
            let loose = (d.home.is_none() && d.offer.is_none()).then_some(None);
            for at in (0..=d.rest.len()).map(Some).chain(loose) {
                let (entries, l) = self.compose(v, &d.with(at));
                let Some(j) = d.find_at(&entries, at) else { continue };
                let (start, len) = l.extent(j);
                let off = (self.along_of(v, &l) as f32 + start + len / 2.0 - d.pos).abs();
                if off < best.1 {
                    best = (at, off);
                }
            }
        }
        if let Some(d) = &mut self.drag {
            d.at = best.0;
        }
        self.fill(i);
        self.settle(i);
        self.redraw(i);
    }

    /// Loslassen: neue Reihenfolge speichern
    fn drop_tile(&mut self) {
        let Some(name) = self.drag.as_ref().map(|d| d.screen.clone()) else { return };
        if let Some(v) = self.views.iter_mut().find(|v| v.name == name) {
            v.frame_pending = false;
            v.glide_until = Instant::now() + Duration::from_millis(nocta_design::tokens().motion.slow as u64);
        }
        self.drag_step();
        let Some(d) = self.drag.take() else { return };
        if let Some(e) = &mut self.edit {
            e.panel.carried = None;
        }
        if d.at.is_some() && d.at != d.home {
            self.store(&d.screen, d.with(d.at), &d.id);
        }
        self.refresh();
    }

    /// Inhalt speichern. `new`: was dazukam; ein dehnbarer Platzhalter braucht ein gestrecktes Dock
    fn store(&mut self, screen: &str, items: Vec<String>, new: &str) {
        saved(dock::set_items(screen, &items));
        let stretched = self.views.iter().any(|v| v.name == screen && v.look.stretch);
        if new == dock::FLEX && !stretched {
            self.change_look(screen, true, |l| l.stretch = true);
        }
        if let Some(v) = self.views.iter_mut().find(|v| v.name == screen) {
            v.items = items;
        }
    }

    fn remove(&mut self, i: usize, j: usize) {
        let v = &mut self.views[i];
        let Some(n) = v.entries.get(j).and_then(|e| e.item).filter(|n| *n < v.items.len()) else { return };
        let (mut items, name) = (v.items.clone(), v.name.clone());
        v.badge = None;
        items.remove(n);
        self.store(&name, items, "");
        self.refresh();
    }

    // ---- Bearbeiten --------------------------------------------------------------------------

    /// Aussehen ändern; ohne `save` nur vorläufig (Regler wird noch gezogen)
    fn change_look(&mut self, screen: &str, save: bool, f: impl FnOnce(&mut Look)) {
        if save {
            let mut s = Settings::load();
            f(s.look_mut(screen));
            saved(s.save());
            self.settings = s;
            self.settings_seen = settings_mtime();
        } else {
            f(self.settings.look_mut(screen));
        }
    }

    fn start_edit(&mut self, screen: String) {
        let Some(v) = self.views.iter().find(|v| v.name == screen) else { return };
        let surface = self.compositor.create_surface(&self.qh);
        let layer = self.layer_shell.create_layer_surface(&self.qh, surface, Layer::Overlay, Some("nocta-dock-edit"), Some(&v.output));
        layer.set_anchor(Anchor::TOP | Anchor::LEFT);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        self.edit = Some(Edit {
            layer,
            screen,
            panel: Panel::default(),
            pos: (0, 0),
            scale: v.scale,
            requested: (0, 0),
            configured: None,
            frame_pending: false,
            pressed_at: (0.0, 0.0),
        });
    }

    fn end_edit(&mut self) {
        self.edit = None;
        self.drag = None;
        for v in &mut self.views {
            v.badge = None;
            v.glide_until = Instant::now() + Duration::from_millis(nocta_design::tokens().motion.slow as u64);
        }
        self.refresh();
    }

    /// Tafel an Dock und Einstellungen angleichen
    fn update_edit(&mut self) {
        let Some(e) = &self.edit else { return };
        let Some(v) = self.views.iter().find(|v| v.name == e.screen) else { return };
        let (sx, sy, sw, sh) = self.screen(&v.output);
        let (dx, dy, dw, _) = self.rect(v);
        let (dx, dy) = (dx - sx, dy - sy);
        let gap = nocta_design::tokens().spacing("sm") as i32;
        let top = if self.bar_reserves { bar::margin() + bar::height() } else { 0 } + gap;
        let bottom = if v.upright() { sh - gap } else { dy - gap };
        let rows = dock_edit::rows(bottom - top);
        let (w, h) = (dock_edit::WIDTH, dock_edit::height(rows));
        let (x, y) = match v.look.edge {
            Edge::Bottom => (dx + dw / 2 - w / 2, bottom - h),
            Edge::Left => (dx + dw + gap, top + (bottom - top - h) / 2),
            Edge::Right => (dx - gap - w, top + (bottom - top - h) / 2),
        };
        let pos = (x.clamp(gap, (sw - w - gap).max(gap)), y.max(0));
        let (look, scale) = (v.look.clone(), v.scale);
        let offers = if self.drag.is_none() { Some(dock_edit::offers(&v.items, &self.apps)) } else { None };
        let filled = look.stretch && v.entries.iter().any(|e| e.tile == Tile::Flex);
        let Some(e) = &mut self.edit else { return };
        e.panel.filled = filled;
        e.panel.look = look;
        e.panel.rows = rows;
        e.scale = scale;
        if let Some(o) = offers {
            e.panel.offers = o;
        }
        let want = (w as u32, h as u32);
        // Solange der Größenregler gezogen wird, bleibt die Tafel unter dem Zeiger stehen
        let still = e.panel.fx.pressed == Some(dock_edit::Hit::Size);
        if want != e.requested || (pos != e.pos && !still) {
            e.pos = pos;
            e.requested = want;
            e.layer.set_margin(pos.1, 0, 0, pos.0);
            e.layer.set_size(want.0, want.1);
            e.layer.commit();
        }
        self.draw_edit();
    }

    fn draw_edit(&mut self) {
        let Some(e) = self.edit.as_mut() else { return };
        if e.configured != Some(e.requested) || e.frame_pending {
            return;
        }
        let px = dock_edit::ICON as u32 * e.scale as u32;
        for o in e.panel.offers.iter().filter(|o| !o.icon.is_empty()).skip(e.panel.scroll.saturating_sub(4) * 6).take(48) {
            self.icons.entry((o.id.clone(), px)).or_insert_with(|| icons::for_app(&o.icon, &o.label, px));
        }
        let icons = &self.icons;
        let c = e.panel.render(e.scale as f32, self.live.as_ref(), |o| icons.get(&(o.id.clone(), px)).cloned());
        let (w, h) = (c.pm.width() as i32, c.pm.height() as i32);
        let px = c.into_argb();
        let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
        canvas[..px.len()].copy_from_slice(&px);
        let s = e.layer.wl_surface();
        s.set_buffer_scale(e.scale);
        s.damage_buffer(0, 0, w, h);
        if e.panel.fx.moving || e.panel.carried.is_some() {
            s.frame(&self.qh, s.clone());
            e.frame_pending = true;
        }
        if buffer.attach_to(s).is_ok() {
            e.layer.commit();
        }
    }

    fn edit_pointer(&mut self, ev: &PointerEvent) {
        use dock_edit::Hit;
        let Some(e) = self.edit.as_mut() else { return };
        let (x, y) = (ev.position.0 as f32, ev.position.1 as f32);
        let at = canvas::hit_at(&e.panel.hits, x, y).map(|h| h.1);
        let screen = e.screen.clone();
        match ev.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                e.panel.fx.hover = at.filter(|_| self.drag.is_none());
                match e.panel.fx.pressed {
                    Some(Hit::Size) => return self.edit_size(x, false),
                    Some(Hit::Add(n)) => {
                        let far = (ev.position.0 - e.pressed_at.0).hypot(ev.position.1 - e.pressed_at.1) > DRAG;
                        if far && self.drag.is_none() {
                            let id = e.panel.offers.get(n).map(|o| o.id.clone());
                            let rest = self.views.iter().find(|v| v.name == screen).map(|v| v.items.clone());
                            if let (Some(id), Some(rest)) = (id, rest) {
                                let drag =
                                    Drag { screen, id, rest, at: None, home: None, offer: Some(n), over: false, grab: 0.0, pos: 0.0 };
                                self.drag = Some(drag);
                            }
                        }
                        if self.drag.is_some() {
                            return self.carry(n, ev.position);
                        }
                    }
                    _ => {}
                }
            }
            PointerEventKind::Leave { .. } => e.panel.fx.hover = None,
            PointerEventKind::Press { button: BTN_LEFT, .. } => {
                e.panel.fx.pressed = at;
                e.pressed_at = ev.position;
                if at == Some(Hit::Size) {
                    return self.edit_size(x, false);
                }
            }
            PointerEventKind::Release { button: BTN_LEFT, .. } => {
                let was = e.panel.fx.pressed;
                if was == Some(Hit::Size) {
                    self.edit_size(x, true);
                    if let Some(e) = &mut self.edit {
                        e.panel.fx.pressed = None;
                    }
                    return self.refresh();
                }
                e.panel.fx.pressed = None;
                if self.drag.is_some() {
                    return self.drop_tile();
                }
                if let Some(h) = at.filter(|_| was == at) {
                    return self.edit_action(screen, h);
                }
            }
            PointerEventKind::Axis { vertical, .. } => {
                let d = if vertical.discrete != 0 { vertical.discrete } else { (vertical.absolute / 10.0).round() as i32 };
                e.panel.scroll_by(d);
            }
            _ => {}
        }
        self.draw_edit();
    }

    /// Größe nach dem Regler; gespeichert wird beim Loslassen
    fn edit_size(&mut self, x: f32, save: bool) {
        let Some(e) = &self.edit else { return };
        let (Some(size), screen) = (e.panel.size_at(x), e.screen.clone()) else { return };
        if save || size != e.panel.look.size {
            self.change_look(&screen, save, |l| l.size = size);
            self.refresh();
        }
        self.draw_edit();
    }

    /// Angebot `n` aus der Tafel hängt am Zeiger (`pos` in der Tafel)
    fn carry(&mut self, n: usize, pos: (f64, f64)) {
        let (Some(e), Some(d)) = (self.edit.as_mut(), self.drag.as_mut()) else { return };
        let on_screen = (e.pos.0 as f32 + pos.0 as f32, e.pos.1 as f32 + pos.1 as f32);
        let Some(i) = self.views.iter().position(|v| v.name == d.screen) else { return };
        let upright = self.views[i].upright();
        d.pos = if upright { on_screen.1 } else { on_screen.0 };
        let (sx, sy, ..) = self.screen(&self.views[i].output);
        let (dx, dy, dw, dh) = self.rect(&self.views[i]);
        let near = |p: f32, a: i32, l: i32| p >= a as f32 - 24.0 && p <= (a + l) as f32 + 24.0;
        let over = near(on_screen.0, dx - sx, dw) && near(on_screen.1, dy - sy, dh);
        if let Some(d) = &mut self.drag {
            d.over = over;
        }
        if let Some(e) = &mut self.edit {
            e.panel.carried = Some(if over { (n, -200.0, -200.0) } else { (n, pos.0 as f32, pos.1 as f32) });
        }
        self.drag_step();
        self.draw_edit();
    }

    fn edit_action(&mut self, screen: String, h: dock_edit::Hit) {
        use dock_edit::Hit;
        match h {
            Hit::Done => return self.end_edit(),
            Hit::More => {
                self.end_edit();
                return nocta_shell::live::settings("Dock");
            }
            Hit::Add(n) => {
                let id = self.edit.as_ref().and_then(|e| e.panel.offers.get(n)).map(|o| o.id.clone());
                let items = self.views.iter().find(|v| v.name == screen).map(|v| v.items.clone());
                let (Some(id), Some(mut items)) = (id, items) else { return };
                dock::add(&mut items, &id);
                self.store(&screen, items, &id);
            }
            Hit::Size => {}
            Hit::Stretch => self.change_look(&screen, true, |l| l.stretch = !l.stretch),
            Hit::Edge(x) => self.change_look(&screen, true, |l| l.edge = x),
            Hit::Align(x) => self.change_look(&screen, true, |l| l.align = x),
            Hit::Hide(x) => self.change_look(&screen, true, |l| l.hide = x),
            Hit::Preview(on) => self.change_look(&screen, true, |l| {
                l.preview = on.is_some();
                l.pill = on.unwrap_or(l.pill);
            }),
        }
        self.refresh();
    }

    // ---- Menü --------------------------------------------------------------------------------

    /// Kontextmenü über der Kachel `at` öffnen; `None`: auf dem freien Teil des Docks
    fn open_menu(&mut self, i: usize, at: Option<usize>, pos: (f64, f64)) {
        self.menu = None;
        let v = &self.views[i];
        let e = at.and_then(|j| v.entries.get(j)).filter(|e| e.tile.live());
        let own = e.map(dock::menu_items).unwrap_or_default();
        let mut rows: Vec<(menu::Row, Option<dock::MenuAction>)> = Vec::new();
        for (a, l) in own {
            let row = if a == dock::MenuAction::Quit { menu::Row::danger(l) } else { menu::Row::item(l) };
            rows.push((row.with_glyph(a.glyph()), Some(a)));
        }
        if !rows.is_empty() {
            rows.push((menu::Row::Separator, None));
        }
        rows.extend(dock::menu_common(&v.look).into_iter().map(|(a, l)| (menu::Row::item(l).with_glyph(a.glyph()), Some(a))));
        let (rows, acts): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
        let title = e.map_or("Dock".to_string(), |e| e.label.clone());
        let key = e.map(|e| e.key.clone());
        let (mw, mh) = menu::size(Some(&title), &rows);
        // Neben dem Dock, mittig zur Kachel, im Bildschirm gehalten
        let (sx, sy, sw, sh) = self.screen(&v.output);
        let (dx, dy, dw, _) = self.rect(v);
        let (dx, dy) = (dx - sx, dy - sy);
        let gap = nocta_design::tokens().spacing("sm") as i32;
        let (cx, cy) = match (e, at) {
            (Some(_), Some(j)) => (v.layout.tiles[j].cx() as i32, v.layout.tiles[j].cy() as i32),
            _ => (pos.0 as i32, pos.1 as i32),
        };
        let (x, y) = match v.look.edge {
            Edge::Bottom => (dx + cx - mw / 2, dy - gap - mh),
            Edge::Left => (dx + dw + gap, dy + cy - mh / 2),
            Edge::Right => (dx - gap - mw, dy + cy - mh / 2),
        };
        let (x, y) = (x.clamp(gap, (sw - mw - gap).max(gap)), y.clamp(gap, (sh - mh - gap).max(gap)));
        let surface = self.compositor.create_surface(&self.qh);
        let layer = self.layer_shell.create_layer_surface(&self.qh, surface, Layer::Overlay, Some("nocta-dock-menu"), Some(&v.output));
        layer.set_anchor(Anchor::TOP | Anchor::LEFT);
        layer.set_margin(y, 0, 0, x);
        layer.set_size(mw as u32, mh as u32);
        // Ränder ab Bildschirmkante, nicht ab der Sperrzone des Docks
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.commit();
        let anims = rows.iter().map(|_| Anim::still(0.0)).collect();
        let screen = v.name.clone();
        self.menu = Some(Menu {
            layer,
            screen,
            key,
            title,
            rows,
            acts,
            hover: None,
            pressed: None,
            anims,
            configured: false,
            frame_pending: false,
        });
        self.views[i].hover = None;
    }

    /// Menü weg; das Dock darf danach wieder verschwinden
    fn close_menu(&mut self) {
        let Some(m) = self.menu.take() else { return };
        if let Some(i) = self.views.iter().position(|v| v.name == m.screen) {
            self.views[i].reveal.hold();
            self.settle(i);
        }
    }

    fn draw_menu(&mut self) {
        let Some(m) = self.menu.as_mut() else { return };
        if !m.configured {
            return;
        }
        let mt = &nocta_design::tokens().motion;
        for (i, a) in m.anims.iter_mut().enumerate() {
            let on = m.hover == Some(i);
            // schnell hinein, weich hinaus
            if on {
                a.retarget(1.0, mt.hover, mt.ease_out);
            } else {
                a.retarget(0.0, mt.normal, mt.ease_out);
            }
        }
        let hov: Vec<f32> = m.anims.iter().map(|a| a.value()).collect();
        let animating = m.anims.iter().any(|a| !a.done());
        let (w, h, px) = menu::render(Some(&m.title), &m.rows, &hov);
        let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
        canvas[..px.len()].copy_from_slice(&px);
        let s = m.layer.wl_surface();
        s.damage_buffer(0, 0, w, h);
        if animating && !m.frame_pending {
            s.frame(&self.qh, s.clone());
            m.frame_pending = true;
        }
        if buffer.attach_to(s).is_ok() {
            m.layer.commit();
        }
    }

    fn menu_action(&mut self, idx: usize) {
        let Some(m) = &self.menu else { return };
        let (Some(a), screen, key) = (m.acts.get(idx).copied().flatten(), m.screen.clone(), m.key.clone()) else { return };
        self.close_menu();
        let e = self.views.iter().find(|v| v.name == screen).and_then(|v| v.entries.iter().find(|e| Some(&e.key) == key.as_ref())).cloned();
        match (a, e) {
            (dock::MenuAction::Settings, _) => nocta_shell::live::settings("Dock"),
            (dock::MenuAction::Edit, _) => self.start_edit(screen),
            (dock::MenuAction::Hide(on), _) => self.change_look(&screen, true, |l| l.hide = if on { Hide::Auto } else { Hide::Never }),
            (dock::MenuAction::Pin | dock::MenuAction::Unpin, Some(e)) => {
                saved(dock::set_item(&self.apps, Some(&screen), &e.key, a == dock::MenuAction::Pin))
            }
            (dock::MenuAction::NewWindow, Some(e)) => self.launch(&e),
            (dock::MenuAction::Quit, Some(e)) => {
                for id in &e.windows {
                    nocta_shell::ipc(&serde_json::json!({"cmd": "close_app", "app_id": id}));
                }
            }
            _ => {}
        }
        self.refresh();
    }

    fn launch(&self, e: &Entry) {
        let Some(app) = &e.app else { return };
        if let Err(err) = desktop::launch(app) {
            eprintln!("nocta-dock: {} konnte nicht gestartet werden: {err}", app.name);
        }
    }

    fn click(&mut self, i: usize, j: usize) {
        let Some(e) = self.views[i].entries.get(j).cloned() else { return };
        if let Tile::Widget(k) = e.tile {
            dock_widgets::click(k, self.live.as_ref());
        } else if let Some(id) = e.windows.first() {
            if nocta_shell::ipc(&serde_json::json!({"cmd": "activate_app", "app_id": id})).is_none() {
                eprintln!("nocta-dock: Compositor nicht erreichbar");
            }
        } else {
            self.launch(&e);
        }
        self.refresh();
    }

    // ---- Zeiger ------------------------------------------------------------------------------

    fn menu_pointer(&mut self, ev: &PointerEvent) {
        let Some(m) = self.menu.as_mut() else { return };
        let at = menu::hit(Some(&m.title), &m.rows, ev.position.0, ev.position.1);
        match ev.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => m.hover = at,
            PointerEventKind::Leave { .. } => (m.hover, m.pressed) = (None, None),
            PointerEventKind::Press { button: BTN_LEFT | BTN_RIGHT, .. } => m.pressed = at,
            PointerEventKind::Release { button: BTN_LEFT | BTN_RIGHT, .. } => {
                if let Some(k) = at.filter(|_| at == m.pressed.take()) {
                    return self.menu_action(k);
                }
            }
            _ => {}
        }
        self.draw_menu();
    }

    fn strip_pointer(&mut self, i: usize, ev: &PointerEvent) {
        match ev.kind {
            PointerEventKind::Enter { .. } => self.views[i].reveal.at_edge(true),
            PointerEventKind::Leave { .. } => self.views[i].reveal.at_edge(false),
            _ => return,
        }
        self.settle(i);
    }

    fn dock_pointer(&mut self, i: usize, ev: &PointerEvent) {
        let along = self.along(&self.views[i]);
        let editing = self.editing(&self.views[i]);
        let v = &mut self.views[i];
        let (x, y) = ev.position;
        let any = v.layout.hit(x, y);
        // Striche und Platzhalter reagieren nicht, lassen sich aber verschieben
        let tile = any.filter(|j| v.entries.get(*j).is_some_and(|e| e.tile.live()));
        let badge = if editing { v.layout.badge_hit(&v.entries, x, y) } else { None };
        let line = if v.upright() { y } else { x } as f32;
        match ev.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                if let Some(d) = self.drag.as_mut().filter(|d| d.offer.is_none()) {
                    d.pos = along as f32 + line - d.grab;
                    return self.drag_step();
                }
                (v.hover, v.badge) = (tile, badge);
                if let Some((j, (px, py))) = v.grabbed.filter(|(_, p)| (x - p.0).hypot(y - p.1) > DRAG) {
                    v.grabbed = None;
                    let from = if v.upright() { py } else { px } as f32;
                    self.lift(i, j, from);
                    self.update_tip();
                    return self.drag_step();
                }
                if matches!(ev.kind, PointerEventKind::Enter { .. }) {
                    v.reveal.over(true);
                    self.settle(i);
                }
            }
            PointerEventKind::Leave { .. } => {
                (v.hover, v.pressed, v.badge, v.grabbed) = (None, None, None, None);
                v.reveal.over(false);
                self.settle(i);
            }
            PointerEventKind::Press { button: BTN_LEFT, .. } => {
                (v.pressed, v.badge) = (tile, badge);
                v.grabbed = any.filter(|_| badge.is_none()).map(|j| (j, ev.position));
                self.quiet = tile.and_then(|j| v.entries.get(j)).filter(|e| e.tile == Tile::App).map(|e| e.key.clone());
                self.close_menu();
            }
            PointerEventKind::Press { button: BTN_RIGHT, .. } if !editing && self.drag.is_none() => self.open_menu(i, tile, ev.position),
            PointerEventKind::Release { button: BTN_LEFT, .. } => {
                let was = v.pressed.take();
                let free = v.grabbed.take().is_none();
                if self.drag.is_some() {
                    return self.drop_tile();
                }
                if let Some(j) = badge.filter(|_| free) {
                    return self.remove(i, j);
                }
                if let Some(j) = tile.filter(|_| was == tile && !editing) {
                    self.click(i, j);
                }
            }
            _ => {}
        }
        // `click` kann die Docks neu aufgebaut haben
        if i < self.views.len() {
            self.redraw(i);
        }
        self.update_tip();
    }
}

/// Auf Startmenüs warten (`nocta_shell::unfold_dock`): meldet je Verbindung den Bildschirm und, wenn
/// sie endet, `None`
fn listen(tx: channel::Sender<(u64, Option<String>)>) {
    use std::io::{BufRead, BufReader, Read};
    let Some(path) = nocta_shell::dock_socket() else { return };
    let _ = std::fs::remove_file(&path);
    let l = match std::os::unix::net::UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => return eprintln!("nocta-dock: Socket fürs Startmenü nicht verfügbar: {e}"),
    };
    std::thread::spawn(move || {
        for (id, c) in (0..).zip(l.incoming().flatten()) {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let mut c = BufReader::new(c.take(256));
                let mut line = String::new();
                if c.read_line(&mut line).is_ok_and(|n| n > 0) && tx.send((id, Some(line.trim().into()))).is_ok() {
                    let _ = c.read_line(&mut String::new()); // kehrt zurück, wenn das Menü zu ist
                    let _ = tx.send((id, None));
                }
            });
        }
    });
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Einstellungen → Animationen: Bereich „Dock, Leiste, Starter und Kontrollzentrum“
    nocta_design::motion::set_area("shell");
    let conn = Connection::connect_to_env().map_err(|e| format!("keine Wayland-Verbindung: {e}"))?;
    let (globals, mut event_queue) = registry_queue_init(&conn)?;
    let qh: QueueHandle<Dock> = event_queue.handle();
    let compositor = CompositorState::bind(&globals, &qh).map_err(|_| "wl_compositor fehlt")?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|_| "wlr-layer-shell fehlt")?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| "wl_shm fehlt")?;
    let mut event_loop: EventLoop<Dock> = EventLoop::try_new()?;
    let (wake, woken) = channel::channel();
    let mut d = Dock {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        seat_state: SeatState::new(&globals, &qh),
        pool: SlotPool::new(1024 * 128 * 4, &shm)?,
        shm,
        compositor,
        layer_shell,
        handle: event_loop.handle(),
        views: Vec::new(),
        menu: None,
        edit: None,
        tip: None,
        preview: None,
        quiet: None,
        pointed: None,
        drag: None,
        pointer: None,
        apps: desktop::load_all(),
        apps_loaded: Instant::now(),
        settings: Settings::load(),
        settings_seen: settings_mtime(),
        bar_reserves: true,
        primary: String::new(),
        full: Vec::new(),
        starts: Vec::new(),
        wins: Vec::new(),
        icons: HashMap::new(),
        live: None,
        sampled: None,
        wake,
        qh: qh.clone(),
    };
    // Erst die Bildschirme mit Namen und Größe kennenlernen
    event_queue.roundtrip(&mut d)?;
    event_queue.roundtrip(&mut d)?;
    d.refresh();

    WaylandSource::new(conn, event_queue).insert(event_loop.handle()).map_err(|e| format!("Wayland-Quelle: {e}"))?;
    event_loop
        .handle()
        .insert_source(Timer::from_duration(Duration::from_millis(400)), |_, _, d: &mut Dock| {
            d.refresh();
            TimeoutAction::ToDuration(Duration::from_millis(400))
        })
        .map_err(|e| format!("Timer: {e}"))?;
    event_loop
        .handle()
        .insert_source(woken, |ev, _, d: &mut Dock| {
            if let channel::Event::Msg(()) = ev {
                if let Some(l) = &mut d.live {
                    l.refresh();
                }
                for i in 0..d.views.len() {
                    d.redraw(i);
                }
            }
        })
        .map_err(|e| format!("Nachrichten: {e}"))?;
    let (menus, opened) = channel::channel();
    listen(menus);
    event_loop
        .handle()
        .insert_source(opened, |ev, _, d: &mut Dock| {
            if let channel::Event::Msg((id, screen)) = ev {
                d.starts.retain(|s| s.0 != id);
                d.starts.extend(screen.map(|s| (id, s)));
                d.refresh();
            }
        })
        .map_err(|e| format!("Startmenü: {e}"))?;
    loop {
        event_loop.dispatch(Duration::from_millis(1000), &mut d)?;
    }
}

impl LayerShellHandler for Dock {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, l: &LayerSurface) {
        // Menü geschlossen (Klick daneben)
        if self.menu.as_ref().is_some_and(|m| &m.layer == l) {
            self.close_menu();
            return;
        }
        if self.edit.as_ref().is_some_and(|e| &e.layer == l) {
            self.end_edit();
            return;
        }
        if self.tip.as_ref().is_some_and(|t| &t.layer == l) {
            self.tip = None;
            return;
        }
        if self.preview.as_ref().is_some_and(|p| &p.layer == l) {
            return self.close_preview();
        }
        // Bildschirm weg: `refresh` öffnet das Dock dort, wo es jetzt hingehört
        self.views.retain(|v| &v.layer != l && &v.strip != l);
    }

    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, l: &LayerSurface, c: LayerSurfaceConfigure, _: u32) {
        if let Some(m) = self.menu.as_mut().filter(|m| &m.layer == l) {
            m.configured = true;
            self.draw_menu();
            return;
        }
        if let Some(t) = self.tip.as_mut().filter(|t| &t.layer == l) {
            t.configured = Some(if c.new_size.0 == 0 || c.new_size.1 == 0 { t.requested } else { c.new_size });
            self.draw_tip();
            return;
        }
        if let Some(p) = self.preview.as_mut().filter(|p| &p.layer == l) {
            p.configured = Some(if c.new_size.0 == 0 || c.new_size.1 == 0 { p.requested } else { c.new_size });
            self.draw_preview();
            return;
        }
        if let Some(e) = self.edit.as_mut().filter(|e| &e.layer == l) {
            e.configured = Some(if c.new_size.0 == 0 || c.new_size.1 == 0 { e.requested } else { c.new_size });
            e.frame_pending = false;
            self.draw_edit();
            return;
        }
        if let Some(i) = self.views.iter().position(|v| &v.strip == l) {
            if self.views[i].strip_size != Some(c.new_size) {
                self.views[i].strip_size = Some(c.new_size);
                self.draw_strip(i);
            }
            return;
        }
        let Some(i) = self.views.iter().position(|v| &v.layer == l) else { return };
        let v = &mut self.views[i];
        let size = if c.new_size.0 == 0 || c.new_size.1 == 0 { v.requested } else { c.new_size };
        v.configured = Some(size);
        v.shown = None;
        self.redraw(i);
    }
}

impl PointerHandler for Dock {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            if self.menu.as_ref().is_some_and(|m| m.layer.wl_surface() == &ev.surface) {
                self.menu_pointer(ev);
            } else if self.edit.as_ref().is_some_and(|e| e.layer.wl_surface() == &ev.surface) {
                self.edit_pointer(ev);
            } else if self.preview.as_ref().is_some_and(|p| p.layer.wl_surface() == &ev.surface) {
                self.preview_pointer(ev);
            } else if let Some(i) = self.views.iter().position(|v| v.strip.wl_surface() == &ev.surface) {
                self.strip_pointer(i, ev);
            } else if let Some(i) = self.views.iter().position(|v| v.layer.wl_surface() == &ev.surface) {
                self.dock_pointer(i, ev);
            }
        }
    }
}

impl SeatHandler for Dock {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seat_state.get_pointer(qh, &seat).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Pointer {
            if let Some(p) = self.pointer.take() {
                p.release();
            }
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl CompositorHandler for Dock {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &wl_surface::WlSurface, factor: i32) {
        let Some(i) = self.views.iter().position(|v| v.layer.wl_surface() == surface) else { return };
        if self.views[i].scale != factor.clamp(1, 3) {
            self.views[i].scale = factor.clamp(1, 3);
            self.fill(i);
            self.redraw(i);
        }
    }
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &wl_surface::WlSurface, _: u32) {
        if let Some(m) = self.menu.as_mut().filter(|m| m.layer.wl_surface() == surface) {
            m.frame_pending = false;
            self.draw_menu();
            return;
        }
        if let Some(p) = self.preview.as_mut().filter(|p| p.layer.wl_surface() == surface) {
            p.frame_pending = false;
            self.draw_preview();
            return;
        }
        if let Some(e) = self.edit.as_mut().filter(|e| e.layer.wl_surface() == surface) {
            e.frame_pending = false;
            self.draw_edit();
            return;
        }
        if let Some(i) = self.views.iter().position(|v| v.layer.wl_surface() == surface) {
            self.views[i].frame_pending = false;
            if self.dragging(&self.views[i]).is_some() {
                return self.drag_step();
            }
            self.settle(i);
            self.redraw(i);
        }
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for Dock {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.views.retain(|v| v.output != output);
    }
}

impl ShmHandler for Dock {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for Dock {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(Dock);
delegate_output!(Dock);
delegate_shm!(Dock);
delegate_seat!(Dock);
delegate_pointer!(Dock);
delegate_layer!(Dock);
delegate_registry!(Dock);
