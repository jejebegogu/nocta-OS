//! nocta-dock: das Dock von Nocta (wlr-layer-shell, Namensraum `nocta-dock`).
//!
//! Je nach Einstellung (`nocta_shell::dock::Settings`) steht es nur auf dem Hauptbildschirm,
//! gleich auf allen, oder jeder Bildschirm hat ein eigenes. Zu jedem Dock gehört ein unsichtbarer
//! Streifen am Bildschirmrand (`nocta-dock-edge`): Er hält den Platz frei, solange das Dock stehen
//! bleibt, und klappt es aus, wenn es versteckt oder verdeckt ist.

use nocta_design::motion::Anim;
use nocta_shell::bar;
use nocta_shell::desktop::{self, App};
use nocta_shell::dock::{self, Edge, Entry, Hide, Layout, Look, Running, Settings, Tile, Win, Windows};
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
    frame_pending: bool,
    sent_icons: Option<serde_json::Value>,
    reveal: Reveal,
    /// „Fenster über dem Dock“: gerade nach vorn geholt
    raised: bool,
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
    pointer: Option<wl_pointer::WlPointer>,
    apps: Vec<App>,
    apps_loaded: Instant,
    settings: Settings,
    settings_seen: Option<SystemTime>,
    /// Die obere Leiste hält Platz frei (sie versteckt sich nicht)
    bar_reserves: bool,
    primary: String,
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
            let n = |w: &serde_json::Value, k: &str| w[k].as_i64().unwrap_or(0) as i32;
            self.wins = v["windows"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|w| Win {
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
            configured: None,
            requested: (0, 0),
            margins: None,
            strip_set: None,
            shown: None,
            hov_anim: HashMap::new(),
            press_anim: HashMap::new(),
            frame_pending: false,
            sent_icons: None,
            reveal,
            raised: false,
            layer_now: Layer::Top,
            covered: false,
        });
    }

    /// Kacheln eines Docks neu zusammenstellen
    fn fill(&mut self, i: usize) {
        let v = &self.views[i];
        let screen = self.screen(&v.output);
        let entries = match v.look.running {
            Running::All => dock::entries(&v.items, &self.apps, &self.wins),
            Running::Screen => {
                let here: Vec<Win> = self
                    .wins
                    .iter()
                    // Minimierte haben keinen Platz mehr auf einem Bildschirm, sie bleiben überall greifbar
                    .filter(|w| w.minimized || overlap((w.rect.0 + w.rect.2 / 2, w.rect.1 + w.rect.3 / 2, 1, 1), screen))
                    .cloned()
                    .collect();
                dock::entries(&v.items, &self.apps, &here)
            }
            Running::Off => {
                let mut e = dock::entries(&v.items, &self.apps, &self.wins);
                e.retain(|e| e.pinned && e.key != dock::RUNNING);
                e
            }
        };
        let (_, room) = self.span(v);
        let layout = Layout::new(&entries, &v.look, room);
        let v = &mut self.views[i];
        // Laufende Bewegungen gehören zum Schlüssel, der Zeiger zur Stelle
        v.hover = v.hover.filter(|h| *h < entries.len());
        v.pressed = v.pressed.filter(|h| *h < entries.len());
        (v.entries, v.layout) = (entries, layout);
        let px = v.layout.icon.round() as u32 * v.scale as u32;
        for e in v.entries.iter().filter(|e| e.tile == Tile::App) {
            self.icons.entry((e.key.clone(), px)).or_insert_with(|| icons::for_app(&e.icon, &e.label, px));
        }
        let used: Vec<u32> = self.views.iter().map(|v| v.layout.icon.round() as u32 * v.scale as u32).collect();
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
        let (start, room) = self.span(v);
        let len = if v.upright() { v.layout.h } else { v.layout.w };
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

    /// Entscheiden, ob das Dock gerade zu sehen ist, und es dorthin gleiten lassen
    fn settle(&mut self, i: usize) {
        let v = &self.views[i];
        let area = self.rect(v);
        let covered = self.wins.iter().any(|w| !w.minimized && overlap(w.rect, area));
        let menu = self.menu.as_ref().is_some_and(|m| m.screen == v.name);
        let v = &mut self.views[i];
        v.covered = covered;
        let held = menu || v.reveal.held();
        let layer = match (v.look.hide, v.look.windows) {
            (Hide::Never, Windows::Over) => {
                if !v.raised && covered && v.reveal.summoned() {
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
        if v.requested == (0, 0) {
            return; // noch nicht eingerichtet: `redraw` setzt Größe und Lage zusammen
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
        let v = &mut self.views[i];
        let want = (v.layout.w as u32, v.layout.h as u32);
        if want != v.requested {
            v.requested = want;
            v.layer.set_size(want.0, want.1);
            let across = margin() - v.reveal.offset(v.layout.thickness() + margin());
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
        let animating = v.entries.iter().any(|e| !v.hov_anim[&e.key].done() || !v.press_anim[&e.key].done());
        let live = self.live.as_ref();
        let widgets = v.entries.iter().filter_map(|e| if let Tile::Widget(k) = e.tile { Some(k.key(live)) } else { None }).collect();
        let state =
            Shown { entries: v.entries.clone(), widgets, hover: v.hover, pressed: v.pressed, layout: v.layout.clone(), scale: v.scale };
        if v.shown.as_ref() == Some(&state) && !animating {
            self.send_icons(i);
            return;
        }
        let hov: Vec<f32> = v.entries.iter().map(|e| v.hov_anim[&e.key].value()).collect();
        let prs: Vec<f32> = v.entries.iter().map(|e| v.press_anim[&e.key].value()).collect();
        let px = v.layout.icon.round() as u32 * v.scale as u32;
        let icons: Vec<Option<Pixmap>> = v.entries.iter().map(|e| self.icons.get(&(e.key.clone(), px)).cloned()).collect();
        let c = dock::render(&v.entries, &v.layout, v.scale as f32, &icons, &hov, &prs, |c, k, r, h| dock_widgets::draw(c, k, r, h, live));
        let (w, h) = (c.pm.width() as i32, c.pm.height() as i32);
        let px = c.into_argb();
        let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
        canvas[..px.len()].copy_from_slice(&px); // Slot ist auf 64 Byte aufgerundet
        let s = v.layer.wl_surface();
        s.set_buffer_scale(v.scale);
        s.damage_buffer(0, 0, w, h);
        if animating && !v.frame_pending {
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

    // ---- Menü --------------------------------------------------------------------------------

    /// Kontextmenü über der Kachel `at` öffnen; `None`: auf dem freien Teil des Docks
    fn open_menu(&mut self, i: usize, at: Option<usize>, pos: (f64, f64)) {
        self.menu = None;
        let v = &self.views[i];
        let e = at.and_then(|j| v.entries.get(j)).filter(|e| e.tile != Tile::Separator);
        let own = e.map(dock::menu_items).unwrap_or_default();
        let mut rows: Vec<(menu::Row, Option<dock::MenuAction>)> = Vec::new();
        for (a, l) in own {
            rows.push((if a == dock::MenuAction::Quit { menu::Row::danger(l) } else { menu::Row::item(l) }, Some(a)));
        }
        if !rows.is_empty() {
            rows.push((menu::Row::Separator, None));
        }
        rows.extend(dock::menu_common(&v.look).into_iter().map(|(a, l)| (menu::Row::item(l), Some(a))));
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
        let saved = |r: std::io::Result<()>| {
            if let Err(err) = r {
                eprintln!("nocta-dock: Dock nicht gespeichert: {err}");
            }
        };
        match (a, e) {
            (dock::MenuAction::Settings, _) => nocta_shell::live::settings("Dock"),
            (dock::MenuAction::Hide(on), _) => {
                let mut s = Settings::load();
                let own = s.own.get_mut(&screen).filter(|_| s.screens == dock::Screens::Own);
                own.map_or(&mut s.look, |o| &mut o.look).hide = if on { Hide::Auto } else { Hide::Never };
                saved(s.save());
            }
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
        let v = &mut self.views[i];
        let at = v.layout.hit(ev.position.0, ev.position.1);
        // Trennstriche reagieren nicht
        let tile = at.filter(|j| v.entries.get(*j).is_some_and(|e| e.tile != Tile::Separator));
        match ev.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                v.hover = tile;
                if matches!(ev.kind, PointerEventKind::Enter { .. }) {
                    v.reveal.over(true);
                    self.settle(i);
                }
            }
            PointerEventKind::Leave { .. } => {
                (v.hover, v.pressed) = (None, None);
                v.reveal.over(false);
                self.settle(i);
            }
            PointerEventKind::Press { button: BTN_LEFT, .. } => {
                v.pressed = tile;
                self.close_menu();
            }
            PointerEventKind::Press { button: BTN_RIGHT, .. } => self.open_menu(i, tile, ev.position),
            PointerEventKind::Release { button: BTN_LEFT, .. } => {
                let was = v.pressed.take();
                if let Some(j) = tile.filter(|_| was == tile) {
                    self.click(i, j);
                }
            }
            _ => {}
        }
        // `click` kann die Docks neu aufgebaut haben
        if i < self.views.len() {
            self.redraw(i);
        }
    }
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
        pointer: None,
        apps: desktop::load_all(),
        apps_loaded: Instant::now(),
        settings: Settings::load(),
        settings_seen: settings_mtime(),
        bar_reserves: true,
        primary: String::new(),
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
        // Bildschirm weg: `refresh` öffnet das Dock dort, wo es jetzt hingehört
        self.views.retain(|v| &v.layer != l && &v.strip != l);
    }

    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, l: &LayerSurface, c: LayerSurfaceConfigure, _: u32) {
        if let Some(m) = self.menu.as_mut().filter(|m| &m.layer == l) {
            m.configured = true;
            self.draw_menu();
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
        if let Some(i) = self.views.iter().position(|v| v.layer.wl_surface() == surface) {
            self.views[i].frame_pending = false;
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
