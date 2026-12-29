//! nocta-widgets: Widgets auf dem Schreibtisch (wlr-layer-shell, Ebene „Bottom“, D-091).
//!
//! Jedes Widget ist eine eigene kleine Fläche (Namensraum `nocta-widget`, Glas vom Compositor),
//! damit Klicks daneben den Schreibtisch erreichen. Ziehen verschiebt, Rechtsklick auf ein Widget
//! oder den freien Schreibtisch öffnet ein Menü. Den freien Schreibtisch fängt je Bildschirm eine
//! unsichtbare Fläche (`nocta-desktop`, Ebene „Background“), die der Compositor nicht zeichnet.
//! Die Dateien auf dem Desktop zeichnet files.rs.
//! Anordnung in `~/.config/nocta/widgets`; die Einstellungen schreiben dieselbe Datei.

mod files;

use files::{FileAct, Files};
use nocta_design::motion::{self, Anim};
use nocta_i18n::tr;
use nocta_shell::build_vm;
use nocta_shell::canvas::{hit_at, Canvas, Fx, Rect};
use nocta_shell::island;
use nocta_shell::levels::Levels;
use nocta_shell::live::{Live, Phase};
use nocta_shell::menu::{self, Row};
use nocta_shell::pages::{self, Frame, Glyph, Hit};
use nocta_shell::player;
use nocta_shell::widgets::{self, Item, Kind, Layout, Note};
use smithay_client_toolkit::reexports::calloop::channel;
use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay_client_toolkit::reexports::calloop::{EventLoop, LoopHandle};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface};
use smithay_client_toolkit::reexports::client::{Connection, Dispatch, QueueHandle};
use smithay_client_toolkit::reexports::protocols::wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    data_device_manager::DataDeviceManagerState,
    delegate_compositor, delegate_keyboard, delegate_layer, delegate_output, delegate_pointer, delegate_registry, delegate_seat,
    delegate_shm,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers},
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
        WaylandSurface,
    },
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use std::time::{Duration, Instant, SystemTime};

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
/// So weit muss der Zeiger wandern, bis aus einem Klick ein Ziehen wird
const DRAG: f64 = 4.0;

struct Desk {
    output: wl_output::WlOutput,
    layer: LayerSurface,
    viewport: WpViewport,
}

struct Widget {
    item: Item,
    output: wl_output::WlOutput,
    layer: LayerSurface,
    /// Gezeigte Stelle (die gespeicherte kann auf einem kleineren Bildschirm außerhalb liegen)
    at: (i32, i32),
    /// Zuletzt verlangte Größe der Fläche
    size: (i32, i32),
    configured: bool,
    frame_pending: bool,
    scale: i32,
    fx: Fx<Hit>,
    hits: Vec<(Rect, Hit)>,
    pointer: Option<(f64, f64)>,
    grab: Option<Grab>,
    note: Note,
    key: String,
}

struct Grab {
    hit: Option<(Rect, Hit)>,
    from: (f64, f64),
    start: (i32, i32),
    moved: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Act {
    Add(Kind),
    Remove(u32),
    /// Auswahl der Widgets an derselben Stelle zeigen
    Widgets,
    Settings,
    Wallpaper,
    /// Bau-VM beim Spielen anhalten oder nicht
    GamePause(bool),
    File(FileAct),
}

struct Menu {
    layer: LayerSurface,
    title: String,
    rows: Vec<Row>,
    acts: Vec<Option<Act>>,
    output: wl_output::WlOutput,
    /// Stelle des Rechtsklicks auf dem Bildschirm
    at: (i32, i32),
    hover: Option<usize>,
    pressed: Option<usize>,
    anims: Vec<Anim>,
    configured: bool,
    frame_pending: bool,
}

struct App {
    registry_state: RegistryState,
    seat_state: SeatState,
    output_state: OutputState,
    compositor: CompositorState,
    layer_shell: LayerShell,
    viewporter: WpViewporter,
    shm: Shm,
    pool: SlotPool,
    qh: QueueHandle<App>,
    handle: LoopHandle<'static, App>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    ctrl: bool,
    desks: Vec<Desk>,
    widgets: Vec<Widget>,
    menu: Option<Menu>,
    layout: Layout,
    seen: Option<SystemTime>,
    isle_seen: Option<SystemTime>,
    live: Live,
    levels: Levels,
    /// Widget mit der Tastatur
    focus: Option<u32>,
    typed: Option<Instant>,
    dirty_note: Option<u32>,
    sampled: Option<Instant>,
    started: Instant,
    files: Files,
}

fn layout_mtime() -> Option<SystemTime> {
    Layout::path().and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok())
}

/// Einstellungen der Insel gelten auch hier (Richtung der Balken, Kalenderfenster)
fn isle_mtime() -> Option<SystemTime> {
    island::Config::path().and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok())
}

fn note_exists(id: u32) -> bool {
    Note::path(id).is_some_and(|p| p.exists())
}

impl App {
    fn screen(&self, o: &wl_output::WlOutput) -> (i32, i32) {
        let i = self.output_state.info(o);
        i.and_then(|i| i.logical_size.or_else(|| i.modes.iter().find(|m| m.current).map(|m| m.dimensions))).unwrap_or((1920, 1080))
    }

    fn output_name(&self, o: &wl_output::WlOutput) -> String {
        self.output_state.info(o).and_then(|i| i.name).unwrap_or_default()
    }

    fn save(&mut self) {
        if let Err(e) = self.layout.save() {
            eprintln!("nocta-widgets: Anordnung nicht gespeichert: {e}");
        }
        self.seen = layout_mtime();
        self.sync();
    }

    /// Flächen an die Anordnung angleichen
    fn sync(&mut self) {
        let items = self.layout.items.clone();
        let gone = |w: &Widget| !items.iter().any(|i| i.id == w.item.id && i.kind == w.item.kind);
        if self.widgets.iter().any(|w| gone(w) && Some(w.item.id) == self.focus) {
            self.flush_note();
            self.focus = None;
        }
        self.widgets.retain(|w| !gone(w));
        for item in items {
            // Bildschirm nicht da: solange auf dem ersten zeigen, gespeichert bleibt der alte
            let named = self.desks.iter().map(|d| &d.output).find(|o| self.output_name(o) == item.output);
            let Some(output) = named.or(self.desks.first().map(|d| &d.output)).cloned() else { continue };
            let at = widgets::place(&item, item.kind.full_size(&self.live), self.screen(&output));
            match self.widgets.iter_mut().find(|w| w.item.id == item.id) {
                Some(w) if w.output == output => {
                    if w.grab.is_none() && w.at != at {
                        w.at = at;
                        w.layer.set_margin(at.1, 0, 0, at.0);
                        w.layer.commit();
                    }
                    w.item = item;
                }
                Some(_) => {
                    self.widgets.retain(|w| w.item.id != item.id);
                    self.open(item, output, at);
                }
                None => self.open(item, output, at),
            }
        }
        self.files_layout();
    }

    fn open(&mut self, item: Item, output: wl_output::WlOutput, at: (i32, i32)) {
        let surface = self.compositor.create_surface(&self.qh);
        let layer = self.layer_shell.create_layer_surface(&self.qh, surface, Layer::Bottom, Some("nocta-widget"), Some(&output));
        let (w, h) = item.kind.full_size(&self.live);
        layer.set_anchor(Anchor::TOP | Anchor::LEFT);
        layer.set_exclusive_zone(-1);
        layer.set_margin(at.1, 0, 0, at.0);
        layer.set_size(w as u32, h as u32);
        let keys = if item.kind.typing() { KeyboardInteractivity::OnDemand } else { KeyboardInteractivity::None };
        layer.set_keyboard_interactivity(keys);
        layer.commit();
        let scale = self.output_state.info(&output).map_or(1, |o| o.scale_factor).clamp(1, 2);
        let note = if item.kind == Kind::Notes { Note::load(item.id) } else { Note::default() };
        self.widgets.push(Widget {
            item,
            output,
            layer,
            at,
            size: (w, h),
            configured: false,
            frame_pending: false,
            scale,
            fx: Fx::default(),
            hits: Vec::new(),
            pointer: None,
            grab: None,
            note,
            key: String::new(),
        });
    }

    fn has(&self, k: Kind) -> bool {
        self.widgets.iter().any(|w| w.item.kind == k)
    }

    /// Schreibmarke: nach dem Tippen kurz ruhig, dann blinkend
    fn caret_on(&self) -> bool {
        self.typed.is_none_or(|t| t.elapsed().as_millis() % 1100 < 600)
    }

    fn key_of(&self, w: &Widget) -> String {
        let focus = self.focus == Some(w.item.id);
        let extra = match w.item.kind {
            Kind::Clock => chrono::Local::now().format("%Y%m%d%H%M").to_string(),
            Kind::Calendar => format!("{}{}", chrono::Local::now().date_naive(), self.live.month),
            Kind::System => format!("{:?}{}", self.live.load.last(), self.live.load.len()),
            Kind::Build => format!("{:?}{}", self.live.build(), nocta_shell::timers::now_ms() / 60_000),
            Kind::Notes => format!("{:?}{}", w.note, focus && self.caret_on()),
            k => k.page().map(|p| self.live.page_key(p, true)).unwrap_or_default(),
        };
        format!("{extra}{focus}")
    }

    /// Regelmäßiger Blick auf alles, was sich ändern kann; liefert die Wartezeit bis zum nächsten
    fn pulse(&mut self) -> Duration {
        let m = layout_mtime();
        if m != self.seen {
            self.seen = m;
            self.layout = Layout::load();
            self.sync();
        }
        let m = isle_mtime();
        if m != self.isle_seen {
            self.isle_seen = m;
            self.live.apply(&island::Config::load());
        }
        self.files_pulse();
        if self.widgets.is_empty() {
            self.levels.run(false);
            return Duration::from_millis(500);
        }
        self.live.refresh();
        if self.has(Kind::System) && self.sampled.is_none_or(|t| t.elapsed() >= Duration::from_millis(1000)) {
            self.sampled = Some(Instant::now());
            self.live.sample_load();
        }
        if self.typed.is_some_and(|t| t.elapsed() > Duration::from_millis(600)) {
            self.flush_note();
        }
        let playing = self.has(Kind::Media) && self.live.track.as_ref().is_some_and(|t| t.playing);
        self.levels.run(playing && motion::prefs().enabled(island::AREA));
        let loud = playing && self.levels.get().iter().any(|l| *l > 0.02);
        for i in 0..self.widgets.len() {
            let w = &self.widgets[i];
            if (loud && w.item.kind == Kind::Media) || w.key != self.key_of(w) {
                self.draw(i);
            }
        }
        let t = &self.live.timers;
        let ticking = (self.has(Kind::Timer) && t.timer.is_some()) || (self.has(Kind::Pomodoro) && t.pomodoro.is_some());
        Duration::from_millis(if playing || ticking || self.focus.is_some() { 100 } else { 400 })
    }

    fn flush_note(&mut self) {
        let Some(id) = self.dirty_note.take() else { return };
        if let Some(w) = self.widgets.iter().find(|w| w.item.id == id) {
            if let Err(e) = w.note.save(id) {
                eprintln!("nocta-widgets: Notiz nicht gespeichert: {e}");
            }
        }
    }

    fn draw(&mut self, i: usize) {
        let key = self.key_of(&self.widgets[i]);
        let levels = self.levels.get();
        let (focus, caret_on) = (self.focus == Some(self.widgets[i].item.id), self.caret_on());
        let screen = self.screen(&self.widgets[i].output);
        let w = &mut self.widgets[i];
        if !w.configured || w.frame_pending {
            return;
        }
        w.key = key;
        let lifted = w.grab.as_ref().is_some_and(|g| g.moved);
        w.fx.hover = w.pointer.filter(|_| !lifted).and_then(|(x, y)| hit_at(&w.hits, x as f32, y as f32)).map(|h| h.1);
        let moves = motion::prefs().enabled(island::AREA);
        let time = if moves { self.started.elapsed().as_secs_f32() } else { 0.0 };
        let frame = Frame { time, levels: if moves { levels } else { pages::still_levels(&self.live) } };
        let view = widgets::View { kind: w.item.kind, live: &self.live, frame, note: &w.note, focus, caret_on, lifted };
        let (c, hits) = widgets::draw(&view, &mut w.fx, w.scale as f32);
        w.hits = hits;
        // Fallende Flocken und der Hammer bewegen sich nur, solange man hinsieht
        let alive = w.fx.moving || (moves && matches!(w.item.kind, Kind::Weather | Kind::Build) && w.pointer.is_some());
        let (pw, ph) = (c.pm.width() as i32, c.pm.height() as i32);
        let size = (pw / w.scale, ph / w.scale);
        if size != w.size {
            // Rechner klappt aus oder ein: Fläche mitwachsen lassen und am unteren Rand hochrücken
            w.size = size;
            w.layer.set_size(size.0 as u32, size.1 as u32);
            if w.grab.is_none() {
                w.at = widgets::place(&w.item, size, screen);
                w.layer.set_margin(w.at.1, 0, 0, w.at.0);
            }
        }
        let px = c.into_argb();
        let Ok((buffer, canvas)) = self.pool.create_buffer(pw, ph, pw * 4, wl_shm::Format::Argb8888) else { return };
        canvas[..px.len()].copy_from_slice(&px);
        let s = w.layer.wl_surface();
        s.set_buffer_scale(w.scale);
        s.damage_buffer(0, 0, pw, ph);
        if alive || levels.iter().any(|l| *l > 0.02) && w.item.kind == Kind::Media {
            s.frame(&self.qh, s.clone());
            w.frame_pending = true;
        }
        if buffer.attach_to(s).is_ok() {
            w.layer.commit();
        }
    }

    // ---- Zeiger ----------------------------------------------------------------------------

    fn widget_pointer(&mut self, i: usize, ev: &PointerEvent) {
        let screen = self.screen(&self.widgets[i].output);
        let w = &mut self.widgets[i];
        let pos = ev.position;
        match ev.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                w.pointer = Some(pos);
                let Some(g) = &mut w.grab else {
                    let hover = hit_at(&w.hits, pos.0 as f32, pos.1 as f32).map(|h| h.1);
                    if hover != w.fx.hover {
                        self.draw(i);
                    }
                    return;
                };
                let slider = g.hit.filter(|h| matches!(h.1, Hit::Seek | Hit::Volume));
                if let Some((r, h)) = slider {
                    self.live.act(h, r, pos.0 as f32, Phase::Drag);
                } else {
                    // Der Compositor misst während des Ziehens ab dem Anfang, die Fläche darf mitwandern
                    let (dx, dy) = (pos.0 - g.from.0, pos.1 - g.from.1);
                    if !g.moved && dx.hypot(dy) >= DRAG {
                        g.moved = true;
                        w.fx.pressed = None;
                    }
                    if !g.moved {
                        return;
                    }
                    let at = widgets::clamp(
                        (g.start.0 + dx.round() as i32, g.start.1 + dy.round() as i32),
                        w.item.kind.full_size(&self.live),
                        screen,
                    );
                    if at != w.at {
                        w.at = at;
                        w.layer.set_margin(at.1, 0, 0, at.0);
                        w.layer.commit();
                    }
                }
            }
            PointerEventKind::Leave { .. } => w.pointer = None,
            PointerEventKind::Press { button: BTN_LEFT, .. } => {
                self.menu = None;
                let hit = hit_at(&w.hits, pos.0 as f32, pos.1 as f32);
                w.fx.pressed = hit.map(|h| h.1);
                w.grab = Some(Grab { hit, from: pos, start: w.at, moved: false });
                if let Some((r, h)) = hit {
                    self.live.act(h, r, pos.0 as f32, Phase::Down);
                }
            }
            PointerEventKind::Release { button: BTN_LEFT, .. } => {
                w.fx.pressed = None;
                let Some(g) = w.grab.take() else { return };
                if g.moved {
                    // Mit dem Loslassen gehört das Widget zu diesem Bildschirm
                    let (id, at) = (w.item.id, w.at);
                    let output = w.output.clone();
                    let name = self.output_name(&output);
                    if let Some(it) = self.layout.items.iter_mut().find(|x| x.id == id) {
                        (it.x, it.y, it.output) = (at.0, at.1, name);
                    }
                    self.save();
                } else if let Some((r, h)) = g.hit {
                    let same = hit_at(&w.hits, pos.0 as f32, pos.1 as f32).is_some_and(|x| x.1 == h);
                    if h == Hit::Text {
                        let c = Canvas::new(1.0, 1.0, 1.0);
                        let caret = (self.focus == Some(w.item.id)).then_some(w.note.caret);
                        w.note.caret = pages::note_at(&c, widgets::inner(Kind::Notes), &w.note.text, caret, pos.0 as f32, pos.1 as f32);
                        self.typed = Some(Instant::now());
                    } else if same || matches!(h, Hit::Seek | Hit::Volume) {
                        self.live.act(h, r, pos.0 as f32, Phase::Up);
                    }
                }
            }
            PointerEventKind::Press { button: BTN_RIGHT, .. } => {
                let (item, output) = (w.item.clone(), w.output.clone());
                let at = (w.at.0 + pos.0 as i32, w.at.1 + pos.1 as i32);
                let mut rows = vec![
                    (Row::danger(tr("Entfernen")).with_glyph(Glyph::Trash), Some(Act::Remove(item.id))),
                    (Row::Separator, None),
                    (Row::item(tr("Widgets einstellen …")).with_glyph(Glyph::Gear), Some(Act::Settings)),
                ];
                if item.kind == Kind::Build {
                    let on = build_vm::game_pause();
                    let label = if on { tr("Beim Spielen weiterbauen") } else { tr("Beim Spielen pausieren") };
                    rows.insert(0, (Row::item(label), Some(Act::GamePause(!on))));
                }
                self.open_menu(output, at, item.kind.name().into(), rows);
                return;
            }
            PointerEventKind::Axis { vertical, .. } if w.item.kind == Kind::Media => {
                let d = if vertical.discrete != 0 { vertical.discrete as f32 } else { vertical.absolute as f32 / 10.0 };
                if let Some(v) = self.live.track.as_ref().and_then(|t| t.volume.clone()).filter(|_| d != 0.0) {
                    let to = nocta_shell::control::snap_full(v.level - d.signum() * 0.05).clamp(0.0, v.max);
                    self.live.player.send(player::Cmd::Volume(to));
                    self.live.refresh();
                }
            }
            _ => return,
        }
        self.draw(i);
    }

    // ---- Menü ------------------------------------------------------------------------------

    fn desk_menu(&mut self, output: wl_output::WlOutput, at: (i32, i32)) {
        let mut rows = self.files_desk_rows();
        rows.push((Row::item(tr("Widget hinzufügen …")).with_glyph(Glyph::Plus), Some(Act::Widgets)));
        rows.push((Row::item(tr("Widgets einstellen …")).with_glyph(Glyph::Gear), Some(Act::Settings)));
        rows.push((Row::item(tr("Hintergrund ändern …")).with_glyph(Glyph::Image), Some(Act::Wallpaper)));
        self.open_menu(output, at, tr("Desktop").into(), rows);
    }

    fn open_menu(&mut self, output: wl_output::WlOutput, at: (i32, i32), title: String, rows: Vec<(Row, Option<Act>)>) {
        let (rows, acts): (Vec<Row>, Vec<Option<Act>>) = rows.into_iter().unzip();
        let (mw, mh) = menu::size(Some(&title), &rows);
        let (sw, sh) = self.screen(&output);
        let edge = nocta_design::tokens().spacing("sm") as i32;
        let x = at.0.clamp(edge, (sw - mw - edge).max(edge));
        let y = at.1.clamp(edge, (sh - mh - edge).max(edge));
        let surface = self.compositor.create_surface(&self.qh);
        let layer = self.layer_shell.create_layer_surface(&self.qh, surface, Layer::Overlay, Some("nocta-widget-menu"), Some(&output));
        layer.set_anchor(Anchor::TOP | Anchor::LEFT);
        layer.set_exclusive_zone(-1);
        layer.set_margin(y, 0, 0, x);
        layer.set_size(mw as u32, mh as u32);
        layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        layer.commit();
        let anims = rows.iter().map(|_| Anim::still(0.0)).collect();
        self.menu =
            Some(Menu { layer, title, rows, acts, output, at, hover: None, pressed: None, anims, configured: false, frame_pending: false });
    }

    fn draw_menu(&mut self) {
        let Some(m) = self.menu.as_mut().filter(|m| m.configured) else { return };
        let mt = &nocta_design::tokens().motion;
        for (i, a) in m.anims.iter_mut().enumerate() {
            let on = m.hover == Some(i);
            a.retarget(on as u8 as f32, if on { mt.hover } else { mt.normal }, mt.ease_out);
        }
        let hov: Vec<f32> = m.anims.iter().map(|a| a.value()).collect();
        let c = menu::render(Some(&m.title), &m.rows, &hov, 1.0);
        let (w, h) = (c.pm.width() as i32, c.pm.height() as i32);
        let px = c.into_argb();
        let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
        canvas[..px.len()].copy_from_slice(&px);
        let s = m.layer.wl_surface();
        s.damage_buffer(0, 0, w, h);
        if m.anims.iter().any(|a| !a.done()) && !m.frame_pending {
            s.frame(&self.qh, s.clone());
            m.frame_pending = true;
        }
        if buffer.attach_to(s).is_ok() {
            m.layer.commit();
        }
    }

    fn menu_pointer(&mut self, ev: &PointerEvent) {
        let Some(m) = self.menu.as_mut() else { return };
        let at = menu::hit(Some(&m.title), &m.rows, ev.position.0, ev.position.1);
        match ev.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => m.hover = at,
            PointerEventKind::Leave { .. } => (m.hover, m.pressed) = (None, None),
            PointerEventKind::Press { button: BTN_LEFT | BTN_RIGHT, .. } => m.pressed = at,
            PointerEventKind::Release { button: BTN_LEFT | BTN_RIGHT, .. } => {
                if at.is_some() && at == m.pressed.take() {
                    if let Some(a) = at.and_then(|i| m.acts[i].clone()) {
                        return self.run(a);
                    }
                }
            }
            _ => {}
        }
        self.draw_menu();
    }

    fn run(&mut self, a: Act) {
        let Some(m) = self.menu.take() else { return };
        match a {
            Act::Widgets => {
                let rows = Kind::offered().map(|k| (Row::item(k.name()), Some(Act::Add(k)))).collect();
                self.open_menu(m.output, m.at, tr("Widget hinzufügen").into(), rows);
            }
            Act::File(a) => {
                // Das Menü erst danach schließen: Mit ihm ginge die Tastatur an ein Fenster, und ohne
                // sie lässt sich weder die Zwischenablage füllen noch ein Name eintippen
                self.files_act(a);
                drop(m);
            }
            Act::Settings => nocta_shell::live::settings("Widgets"),
            Act::GamePause(on) => build_vm::set_game_pause(on),
            Act::Wallpaper => nocta_shell::live::settings("Hintergrund"),
            Act::Remove(id) => {
                self.layout.remove(id);
                self.save();
            }
            Act::Add(k) => {
                let (name, screen) = (self.output_name(&m.output), self.screen(&m.output));
                let (w, h) = k.size();
                self.layout.add(k, &name, screen, Some((m.at.0 - w / 2, m.at.1 - h / 2)), note_exists);
                self.save();
            }
        }
    }

    // ---- Tastatur --------------------------------------------------------------------------

    fn key(&mut self, ev: KeyEvent) {
        if self.menu.is_some() {
            if ev.keysym == Keysym::Escape {
                self.menu = None;
            }
            return;
        }
        if self.files.focused {
            return self.files_key(ev);
        }
        let Some(i) = self.focus.and_then(|id| self.widgets.iter().position(|w| w.item.id == id)) else { return };
        if self.widgets[i].item.kind == Kind::Calc {
            match ev.keysym {
                Keysym::Return | Keysym::KP_Enter => self.live.key('='),
                Keysym::BackSpace => self.live.key('⌫'),
                Keysym::Delete | Keysym::Escape => self.live.key('C'),
                Keysym::c if self.ctrl => self.live.copy(),
                _ if self.ctrl => return,
                _ => ev.utf8.unwrap_or_default().chars().filter(|c| !c.is_control()).for_each(|c| self.live.key(c)),
            }
            return self.draw(i);
        }
        let n = &mut self.widgets[i].note;
        let before = n.text.clone();
        match ev.keysym {
            Keysym::BackSpace => n.backspace(),
            Keysym::Delete => n.delete(),
            Keysym::Left => n.step(-1),
            Keysym::Right => n.step(1),
            Keysym::Home => n.line_end(-1),
            Keysym::End => n.line_end(1),
            Keysym::Return | Keysym::KP_Enter => n.insert("\n"),
            Keysym::v if self.ctrl => {
                // Zwischenablage; wl-paste antwortet sofort oder gar nicht
                if let Ok(o) = std::process::Command::new("wl-paste").args(["--no-newline", "--type", "text"]).output() {
                    n.insert(&String::from_utf8_lossy(&o.stdout));
                }
            }
            _ if self.ctrl => return,
            _ => n.insert(&ev.utf8.unwrap_or_default()),
        }
        if n.text != before {
            self.dirty_note = self.focus;
        }
        self.typed = Some(Instant::now());
        self.draw(i);
    }

    fn set_focus(&mut self, id: Option<u32>) {
        self.flush_note();
        let old = std::mem::replace(&mut self.focus, id);
        self.typed = Some(Instant::now());
        for i in 0..self.widgets.len() {
            if [old, id].contains(&Some(self.widgets[i].item.id)) {
                self.draw(i);
            }
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    motion::set_area(island::AREA);
    let conn = Connection::connect_to_env().map_err(|e| format!("keine Wayland-Verbindung: {e}"))?;
    let (globals, event_queue) = registry_queue_init(&conn)?;
    let qh: QueueHandle<App> = event_queue.handle();
    let mut event_loop: EventLoop<'static, App> = EventLoop::try_new()?;
    let compositor = CompositorState::bind(&globals, &qh).map_err(|_| "wl_compositor fehlt")?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|_| "wlr-layer-shell fehlt")?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| "wl_shm fehlt")?;
    let viewporter: WpViewporter = globals.bind(&qh, 1..=1, ()).map_err(|_| "wp_viewporter fehlt")?;
    let pool = SlotPool::new(400 * 400 * 4, &shm)?;

    let (tx, rx) = channel::channel::<()>();
    let wake = tx.clone();
    let mut live = Live::new(player::spawn(move || {
        let _ = wake.send(());
    }));
    live.remember_calc("schreibtisch");
    let wake = tx.clone();
    live.spawn_build(
        || Layout::load().items.iter().any(|i| i.kind == Kind::Build),
        move || {
            let _ = wake.send(());
        },
    );
    live.spawn_slow(
        || {
            let l = Layout::load();
            let on = |k: Kind| l.items.iter().any(|i| i.kind == k);
            (on(Kind::Weather), on(Kind::Agenda))
        },
        move || {
            let _ = tx.send(());
        },
    );
    let (file_tx, file_rx) = channel::channel::<files::Msg>();
    let mut app = App {
        registry_state: RegistryState::new(&globals),
        seat_state: SeatState::new(&globals, &qh),
        output_state: OutputState::new(&globals, &qh),
        compositor,
        layer_shell,
        viewporter,
        shm,
        pool,
        qh: qh.clone(),
        handle: event_loop.handle(),
        pointer: None,
        keyboard: None,
        ctrl: false,
        desks: Vec::new(),
        widgets: Vec::new(),
        menu: None,
        layout: Layout::load(),
        seen: layout_mtime(),
        isle_seen: isle_mtime(),
        live,
        levels: Levels::default(),
        focus: None,
        typed: None,
        dirty_note: None,
        sampled: None,
        started: Instant::now(),
        files: Files::new(DataDeviceManagerState::bind(&globals, &qh).ok(), file_tx),
    };
    app.live.apply(&island::Config::load());

    WaylandSource::new(conn, event_queue).insert(event_loop.handle()).map_err(|e| format!("Wayland-Quelle: {e}"))?;
    event_loop
        .handle()
        .insert_source(Timer::immediate(), |_, _, a: &mut App| TimeoutAction::ToDuration(a.pulse()))
        .map_err(|e| format!("Timer: {e}"))?;
    event_loop
        .handle()
        .insert_source(rx, |ev, _, a: &mut App| {
            if matches!(ev, channel::Event::Msg(())) {
                a.pulse();
            }
        })
        .map_err(|e| format!("Nachrichten: {e}"))?;
    event_loop
        .handle()
        .insert_source(file_rx, |ev, _, a: &mut App| {
            if let channel::Event::Msg(m) = ev {
                a.files_msg(m);
            }
        })
        .map_err(|e| format!("Dateien: {e}"))?;
    loop {
        event_loop.dispatch(None, &mut app)?;
    }
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        if self.menu.as_ref().is_some_and(|m| &m.layer == layer) {
            self.menu = None;
        }
        self.widgets.retain(|w| &w.layer != layer);
        self.desks.retain(|d| &d.layer != layer);
        self.files_closed(layer);
    }

    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface, c: LayerSurfaceConfigure, _: u32) {
        if let Some(m) = self.menu.as_mut().filter(|m| &m.layer == layer) {
            m.configured = true;
            return self.draw_menu();
        }
        if self.files_configure(layer, c.new_size) {
            return;
        }
        if let Some(d) = self.desks.iter().find(|d| &d.layer == layer) {
            // Ein durchsichtiger Bildpunkt, auf den ganzen Schirm gestreckt
            let Ok((buffer, px)) = self.pool.create_buffer(1, 1, 4, wl_shm::Format::Argb8888) else { return };
            px[..4].fill(0);
            d.viewport.set_destination(c.new_size.0.max(1) as i32, c.new_size.1.max(1) as i32);
            let s = d.layer.wl_surface();
            s.damage_buffer(0, 0, 1, 1);
            if buffer.attach_to(s).is_ok() {
                d.layer.commit();
            }
            // Größe des Bildschirms steht fest oder hat sich geändert: Widgets einpassen
            return self.sync();
        }
        if let Some(i) = self.widgets.iter().position(|w| &w.layer == layer) {
            self.widgets[i].configured = true;
            self.draw(i);
        }
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &wl_surface::WlSurface, factor: i32) {
        if let Some(i) = self.widgets.iter().position(|w| w.layer.wl_surface() == surface && w.scale != factor.clamp(1, 2)) {
            self.widgets[i].scale = factor.clamp(1, 2);
            self.draw(i);
        }
        self.files_scale(surface, factor.clamp(1, 2));
    }
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &wl_surface::WlSurface, _: u32) {
        if let Some(m) = self.menu.as_mut().filter(|m| m.layer.wl_surface() == surface) {
            m.frame_pending = false;
            return self.draw_menu();
        }
        if self.files_frame(surface) {
            return;
        }
        if let Some(i) = self.widgets.iter().position(|w| w.layer.wl_surface() == surface) {
            self.widgets[i].frame_pending = false;
            self.draw(i);
        }
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, qh: &QueueHandle<Self>, output: wl_output::WlOutput) {
        let surface = self.compositor.create_surface(qh);
        let viewport = self.viewporter.get_viewport(&surface, qh, ());
        let layer = self.layer_shell.create_layer_surface(qh, surface, Layer::Background, Some("nocta-desktop"), Some(&output));
        layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.commit();
        self.desks.push(Desk { output, layer, viewport });
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        self.sync();
    }
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.desks.retain(|d| d.output != output);
        self.widgets.retain(|w| w.output != output);
        self.files_output_gone(&output);
        self.sync();
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

impl Dispatch<WpViewporter, ()> for App {
    fn event(
        _: &mut Self,
        _: &WpViewporter,
        _: <WpViewporter as smithay_client_toolkit::reexports::client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpViewport, ()> for App {
    fn event(
        _: &mut Self,
        _: &WpViewport,
        _: <WpViewport as smithay_client_toolkit::reexports::client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_compositor!(App);
delegate_output!(App);
delegate_shm!(App);
delegate_layer!(App);
delegate_registry!(App);
delegate_seat!(App);
delegate_pointer!(App);
delegate_keyboard!(App);

impl PointerHandler for App {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            if self.menu.as_ref().is_some_and(|m| m.layer.wl_surface() == &ev.surface) {
                self.menu_pointer(ev);
            } else if let Some(i) = self.widgets.iter().position(|w| w.layer.wl_surface() == &ev.surface) {
                self.widget_pointer(i, ev);
            } else if self.files.owns(&ev.surface) {
                self.files_pointer(ev);
            } else if let Some(d) = self.desks.iter().find(|d| d.layer.wl_surface() == &ev.surface) {
                match ev.kind {
                    PointerEventKind::Press { button: BTN_RIGHT, serial, .. } => {
                        let output = d.output.clone();
                        self.files.serial = serial;
                        self.desk_menu(output, (ev.position.0 as i32, ev.position.1 as i32));
                    }
                    _ => {
                        if let PointerEventKind::Press { .. } = ev.kind {
                            self.menu = None;
                        }
                        let output = d.output.clone();
                        self.loose_pointer(&output, ev);
                    }
                }
            }
        }
    }
}

impl KeyboardHandler for App {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        surface: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
        let id = self.widgets.iter().find(|w| w.layer.wl_surface() == surface).map(|w| w.item.id);
        self.set_focus(id);
        self.files.focused = self.files.owns(surface);
    }
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32) {
        self.set_focus(None);
        self.files_unfocus();
    }
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, serial: u32, ev: KeyEvent) {
        self.files.serial = serial;
        self.key(ev);
    }
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, m: Modifiers, _: u32) {
        self.ctrl = m.ctrl;
        self.files.shift = m.shift;
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seat_state.get_pointer(qh, &seat).ok();
            self.files.device = self.files.manager().map(|m| m.get_data_device(qh, &seat));
        }
        if cap == Capability::Keyboard && self.keyboard.is_none() {
            let repeat = Box::new(|a: &mut App, _: &wl_keyboard::WlKeyboard, ev: KeyEvent| a.key(ev));
            self.keyboard = self.seat_state.get_keyboard_with_repeat(qh, &seat, None, self.handle.clone(), repeat).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, _: Capability) {}
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}
