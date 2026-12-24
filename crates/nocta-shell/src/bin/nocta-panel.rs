//! nocta-panel: die Systemleiste von Nocta (wlr-layer-shell, Namensraum `nocta-panel`).
//!
//! Bausteine und ihre Bereiche stehen in `~/.config/nocta/panel` (siehe `bar::Config`); die Datei
//! wird bei jeder Änderung neu gelesen, die Einstellungen schreiben sie ebenfalls. Rechtsklick auf
//! die Leiste öffnet ein Menü zum Hinzufügen, Entfernen und Verschieben (Layer-Fläche
//! `nocta-panel-menu`). Systemwerte (WLAN, Lautstärke, Akku, Auslastung, Medien) liest ein
//! eigener Faden alle 2 s, damit langsame Werkzeuge (`nmcli`, `wpctl`) die Leiste nicht bremsen.
//! Jeder Bildschirm bekommt eine eigene Leiste.

use nocta_design::motion::Anim;
use nocta_shell::bar::{self, Config, Load, Media, Model, Section, Slot, Widget};
use nocta_shell::control::{self, PowerAction};
use nocta_shell::menu::{self, Row};
use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay_client_toolkit::reexports::calloop::EventLoop;
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::protocol::{wl_output, wl_pointer, wl_seat, wl_shm, wl_surface};
use smithay_client_toolkit::reexports::client::{Connection, QueueHandle};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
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
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;

/// Leiste auf einem Bildschirm
struct Bar {
    output: wl_output::WlOutput,
    layer: LayerSurface,
    size: (u32, u32),
    configured: bool,
    shown: Option<(Model, Config)>,
    /// Zeigerposition (x) über dieser Leiste
    pointer: Option<f64>,
    /// Hover-Anteil je Baustein
    hover: Vec<(Widget, Anim)>,
    frame_pending: bool,
}

/// Was ein Menüpunkt tut
#[derive(Clone, Debug, PartialEq)]
enum Act {
    Move(Widget, Section),
    Shift(Widget, i32),
    Remove(Widget),
    Add(Widget, Section, usize),
    Settings,
    Power(PowerAction),
    /// Eintrag im DBusMenu eines Statussymbols (Item, Menü-ID)
    Tray(nocta_shell::tray::Item, i32),
}

struct Menu {
    layer: LayerSurface,
    title: String,
    rows: Vec<Row>,
    acts: Vec<Option<Act>>,
    hover: Option<usize>,
    pressed: Option<usize>,
    anims: Vec<Anim>,
    configured: bool,
    frame_pending: bool,
}

/// Langsame Systemwerte (Hintergrundfaden)
#[derive(Clone, Default)]
struct Sys {
    wifi: Option<control::Wifi>,
    volume: Option<control::Volume>,
    battery: Option<control::Battery>,
    load: Option<Load>,
    media: Option<(String, Media)>,
    tray: Vec<nocta_shell::tray::Item>,
}

struct Panel {
    registry_state: RegistryState,
    seat_state: SeatState,
    pointer: Option<wl_pointer::WlPointer>,
    output_state: OutputState,
    compositor: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    pool: SlotPool,
    qh: QueueHandle<Panel>,
    bars: Vec<Bar>,
    cfg: Config,
    cfg_mtime: Option<SystemTime>,
    sys: Arc<Mutex<Sys>>,
    menu: Option<Menu>,
    tray: Option<Arc<nocta_shell::tray::Host>>,
}

fn cfg_mtime() -> Option<SystemTime> {
    Config::path().and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok())
}

/// Hintergrundfaden: alle 2 s Systemwerte lesen (nur für belegte Bausteine)
fn spawn_sys(sys: Arc<Mutex<Sys>>, tray: Option<Arc<nocta_shell::tray::Host>>) {
    std::thread::spawn(move || {
        let bus = nocta_shell::mpris::connect();
        let mut last_cpu: Option<(u64, u64)> = None;
        loop {
            let cfg = Config::load();
            let used = |w: Widget| cfg.find(w).is_some();
            let mut s = Sys::default();
            if used(Widget::Wifi) || used(Widget::Volume) || used(Widget::Battery) {
                let c = control::read();
                s.wifi = c.wifi;
                s.volume = c.volume;
                s.battery = c.battery;
            }
            if used(Widget::Cpu) {
                let now = std::fs::read_to_string("/proc/stat").ok().as_deref().and_then(bar::parse_stat);
                let cpu = match (last_cpu, now) {
                    (Some((a0, t0)), Some((a1, t1))) if t1 > t0 => Some(((a1 - a0) * 100 / (t1 - t0)) as u32),
                    _ => None,
                };
                last_cpu = now;
                let mem = std::fs::read_to_string("/proc/meminfo").ok().as_deref().and_then(bar::parse_mem);
                if let (Some(cpu), Some((used, total))) = (cpu, mem) {
                    s.load = Some(Load { cpu, mem_used_kb: used, mem_total_kb: total });
                }
            }
            if used(Widget::Media) {
                s.media = bus.as_ref().and_then(nocta_shell::mpris::current);
            }
            if let Some(h) = tray.as_ref().filter(|_| used(Widget::Tray)) {
                s.tray = h.read(bar::TRAY_PX);
            }
            *sys.lock().unwrap() = s;
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}

impl Panel {
    fn model(&self) -> Model {
        let (time, date) = bar::clock(&chrono::Local::now());
        let title = if self.cfg.find(Widget::Title).is_some() { nocta_shell::focused_title().unwrap_or_default() } else { String::new() };
        let s = self.sys.lock().unwrap().clone();
        Model {
            title,
            time,
            date,
            wifi: s.wifi,
            volume: s.volume,
            battery: s.battery,
            load: s.load,
            media: s.media.map(|(_, m)| m),
            tray: s.tray.iter().map(|t| t.icon.clone().unwrap_or_else(|| tray_fallback(&t.title))).collect(),
        }
    }

    fn add_bar(&mut self, qh: &QueueHandle<Self>, output: wl_output::WlOutput) {
        let m = bar::margin();
        let h = bar::height();
        let surface = self.compositor.create_surface(qh);
        let layer = self.layer_shell.create_layer_surface(qh, surface, Layer::Top, Some("nocta-panel"), Some(&output));
        layer.set_anchor(Anchor::TOP | Anchor::LEFT | Anchor::RIGHT);
        layer.set_size(0, h as u32);
        layer.set_margin(m, m, 0, m);
        layer.set_exclusive_zone(h);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.commit();
        self.bars.push(Bar {
            output,
            layer,
            size: (0, h as u32),
            configured: false,
            shown: None,
            pointer: None,
            hover: Vec::new(),
            frame_pending: false,
        });
    }

    fn update(&mut self) {
        let mt = cfg_mtime();
        if mt != self.cfg_mtime {
            self.cfg_mtime = mt;
            self.cfg = Config::load();
        }
        let m = self.model();
        for i in 0..self.bars.len() {
            let want = Some((m.clone(), self.cfg.clone()));
            if self.bars[i].configured && self.bars[i].shown != want {
                self.bars[i].shown = want;
                self.draw(i);
            }
        }
    }

    fn slots(&self, i: usize) -> Vec<Slot> {
        let m = self.bars[i].shown.as_ref().map(|(m, _)| m.clone()).unwrap_or_default();
        bar::layout(self.bars[i].size.0 as i32, &self.cfg, &m)
    }

    /// Hover-Ziel neu setzen (schnell an, weich aus)
    fn retarget_hover(&mut self, i: usize) {
        let mt = &nocta_design::tokens().motion;
        let target = self.bars[i].pointer.and_then(|x| bar::hit(&self.slots(i), x)).map(|s| s.widget).filter(|w| *w != Widget::Title);
        let b = &mut self.bars[i];
        if let Some(w) = target {
            if !b.hover.iter().any(|(x, _)| *x == w) {
                b.hover.push((w, Anim::still(0.0)));
            }
        }
        for (w, a) in b.hover.iter_mut() {
            if Some(*w) == target {
                a.retarget(1.0, mt.hover, mt.ease_out);
            } else {
                a.retarget(0.0, mt.normal, mt.ease_out);
            }
        }
        self.draw(i);
    }

    fn draw(&mut self, i: usize) {
        let (w, h) = (self.bars[i].size.0 as i32, self.bars[i].size.1 as i32);
        if w <= 0 || h <= 0 {
            return;
        }
        let Some((m, _)) = self.bars[i].shown.clone() else { return };
        let b = &mut self.bars[i];
        b.hover.retain(|(_, a)| !(a.done() && a.value() <= 0.001));
        let hov: Vec<(Widget, f32)> = b.hover.iter().map(|(w, a)| (*w, a.value())).collect();
        let animating = b.hover.iter().any(|(_, a)| !a.done());
        let px = bar::render(w, h, &self.cfg, &m, &hov);
        let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else {
            eprintln!("nocta-panel: Puffer konnte nicht angelegt werden");
            return;
        };
        canvas[..px.len()].copy_from_slice(&px); // Slot ist auf 64 Byte aufgerundet
        let b = &mut self.bars[i];
        let s = b.layer.wl_surface();
        s.damage_buffer(0, 0, w, h);
        if animating && !b.frame_pending {
            s.frame(&self.qh, s.clone());
            b.frame_pending = true;
        }
        if buffer.attach_to(s).is_ok() {
            b.layer.commit();
        }
    }

    // ---- Klicks ----------------------------------------------------------------------------

    fn click(&mut self, i: usize, x: f64) {
        let Some(slot) = bar::hit(&self.slots(i), x) else { return };
        let toggle = |name: &str| {
            let _ = nocta_shell::ipc(&serde_json::json!({"cmd": "toggle", "name": name}));
        };
        match slot.widget {
            Widget::Title => {}
            Widget::Clock | Widget::Date => toggle("nocta-notifications"),
            Widget::Wifi | Widget::Volume | Widget::Battery => toggle("nocta-control"),
            Widget::Cpu => {
                // Leistung in den Einstellungen
                let _ = std::process::Command::new("nocta-settings").args(["--page", "Leistung"]).spawn();
            }
            Widget::Media => {
                let name = self.sys.lock().unwrap().media.as_ref().map(|(n, _)| n.clone());
                if let (Some(name), Some(bus)) = (name, nocta_shell::mpris::connect()) {
                    nocta_shell::mpris::play_pause(&bus, &name);
                    if let Some((_, m)) = self.sys.lock().unwrap().media.as_mut() {
                        m.playing = !m.playing; // sofort zeigen, der Faden bestätigt in ≤ 2 s
                    }
                    self.update();
                }
            }
            Widget::Tray => {
                let items = self.sys.lock().unwrap().tray.clone();
                if let (Some(h), Some(it)) = (&self.tray, bar::tray_index(&slot, items.len(), x).and_then(|k| items.get(k))) {
                    let (sx, sy) = self.screen_pos(i, x);
                    if !h.activate(it, sx, sy) {
                        // Manche Apps haben nur ein Menü
                        self.tray_menu(i, x, it.clone());
                    }
                }
            }
            Widget::Power => {
                let rows: Vec<(Row, Option<Act>)> = control::POWER
                    .iter()
                    .map(|(label, a)| {
                        let label = if *a == PowerAction::PowerOff { "Ausschalten" } else { label };
                        let row = if *a == PowerAction::PowerOff { Row::danger(label) } else { Row::item(label) };
                        (row, Some(Act::Power(*a)))
                    })
                    .collect();
                self.open_menu(i, (slot.x0 + slot.x1) as f64 / 2.0, "Ein/Aus".into(), rows);
            }
        }
    }

    fn scroll(&mut self, i: usize, x: f64, dy: f64) {
        let Some(slot) = bar::hit(&self.slots(i), x) else { return };
        if slot.widget != Widget::Volume || dy == 0.0 {
            return;
        }
        let cur = self.sys.lock().unwrap().volume.clone();
        if let Some(v) = cur {
            let level = (v.level - dy.signum() as f32 * 0.05).clamp(0.0, 1.0);
            if control::set_volume(level) {
                if let Some(v) = self.sys.lock().unwrap().volume.as_mut() {
                    v.level = level;
                }
            }
        }
    }

    /// Ungefähre Bildschirmposition (für Apps, die ihr eigenes Menü dort öffnen)
    fn screen_pos(&self, _i: usize, x: f64) -> (i32, i32) {
        (bar::margin() + x as i32, bar::margin() + bar::height())
    }

    /// Menü eines Statussymbols: DBusMenu der App in Noctas Menü, sonst ihr eigenes
    fn tray_menu(&mut self, i: usize, x: f64, it: nocta_shell::tray::Item) {
        let Some(h) = self.tray.clone() else { return };
        let entries = h.menu(&it);
        if entries.is_empty() {
            let (sx, sy) = self.screen_pos(i, x);
            h.context_menu(&it, sx, sy);
            return;
        }
        let rows: Vec<(Row, Option<Act>)> = entries
            .into_iter()
            .map(|e| match e {
                nocta_shell::tray::MenuEntry::Separator => (Row::Separator, None),
                nocta_shell::tray::MenuEntry::Item { id, label, enabled, depth } => {
                    let label = format!("{}{label}", "   ".repeat(depth));
                    if enabled {
                        (Row::item(label), Some(Act::Tray(it.clone(), id)))
                    } else {
                        (Row::Heading(label), None)
                    }
                }
            })
            .collect();
        self.open_menu(i, x, it.title.clone(), rows);
    }

    /// Rechtsklick: Baustein verschieben/entfernen oder hinzufügen
    fn context_menu(&mut self, i: usize, x: f64) {
        let slot = bar::hit(&self.slots(i), x);
        // Rechtsklick auf ein Statussymbol gehört der App
        if let Some(s) = slot.filter(|s| s.widget == Widget::Tray) {
            let items = self.sys.lock().unwrap().tray.clone();
            if let Some(it) = bar::tray_index(&s, items.len(), x).and_then(|k| items.get(k)).cloned() {
                self.tray_menu(i, x, it);
                return;
            }
        }
        let mut rows: Vec<(Row, Option<Act>)> = Vec::new();
        let (title, add_to, add_at) = match slot {
            Some(s) => {
                let w = s.widget;
                let (sec, idx) = self.cfg.find(w).unwrap_or((s.section, 0));
                let len = self.cfg.section(sec).len();
                if idx > 0 {
                    rows.push((Row::item("Weiter nach links"), Some(Act::Shift(w, -1))));
                }
                if idx + 1 < len {
                    rows.push((Row::item("Weiter nach rechts"), Some(Act::Shift(w, 1))));
                }
                for other in Section::ALL.into_iter().filter(|o| *o != sec) {
                    let label = match other {
                        Section::Left => "Nach links verschieben",
                        Section::Center => "In die Mitte verschieben",
                        Section::Right => "Nach rechts verschieben",
                    };
                    rows.push((Row::item(label), Some(Act::Move(w, other))));
                }
                rows.push((Row::danger("Entfernen"), Some(Act::Remove(w))));
                (w.name().to_string(), sec, idx + 1)
            }
            None => {
                let sec = bar::section_at(self.bars[i].size.0 as i32, x);
                ("Leiste anpassen".to_string(), sec, self.cfg.section(sec).len())
            }
        };
        let hidden = self.cfg.hidden();
        if !hidden.is_empty() {
            if !rows.is_empty() {
                rows.push((Row::Separator, None));
            }
            rows.push((Row::Heading(format!("Hinzufügen ({})", add_to.name())), None));
            for w in hidden {
                rows.push((Row::item(w.name()), Some(Act::Add(w, add_to, add_at))));
            }
        }
        rows.push((Row::Separator, None));
        rows.push((Row::item("Leiste einstellen …"), Some(Act::Settings)));
        let cx = slot.map_or(x, |s| (s.x0 + s.x1) as f64 / 2.0);
        self.open_menu(i, cx, title, rows);
    }

    fn open_menu(&mut self, i: usize, cx: f64, title: String, rows: Vec<(Row, Option<Act>)>) {
        self.menu = None;
        let (rows, acts): (Vec<Row>, Vec<Option<Act>>) = rows.into_iter().unzip();
        let (mw, mh) = menu::size(Some(&title), &rows);
        let t = nocta_design::tokens();
        let bw = self.bars[i].size.0 as f64;
        let m = bar::margin();
        let left = m + ((cx - mw as f64 / 2.0).round() as i32).clamp(0, (bw as i32 - mw).max(0));
        let surface = self.compositor.create_surface(&self.qh);
        let output = self.bars[i].output.clone();
        let layer = self.layer_shell.create_layer_surface(&self.qh, surface, Layer::Overlay, Some("nocta-panel-menu"), Some(&output));
        layer.set_anchor(Anchor::TOP | Anchor::LEFT);
        layer.set_exclusive_zone(-1);
        layer.set_margin(m + bar::height() + t.spacing("sm") as i32, 0, 0, left);
        layer.set_size(mw as u32, mh as u32);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.commit();
        let anims = rows.iter().map(|_| Anim::still(0.0)).collect();
        self.menu = Some(Menu { layer, title, rows, acts, hover: None, pressed: None, anims, configured: false, frame_pending: false });
    }

    fn draw_menu(&mut self) {
        let Some(m) = self.menu.as_mut() else { return };
        if !m.configured {
            return;
        }
        let mt = &nocta_design::tokens().motion;
        for (i, a) in m.anims.iter_mut().enumerate() {
            if m.hover == Some(i) {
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

    fn run_act(&mut self, a: Act) {
        self.menu = None;
        let mut cfg = self.cfg.clone();
        match a {
            Act::Tray(it, id) => {
                if let Some(h) = &self.tray {
                    h.menu_click(&it, id);
                }
                return;
            }
            Act::Power(p) => {
                if !control::power(p) {
                    eprintln!("nocta-panel: Energieaktion {p:?} fehlgeschlagen");
                }
                return;
            }
            Act::Settings => {
                if let Err(e) = std::process::Command::new("nocta-settings").args(["--page", "Leiste"]).spawn() {
                    eprintln!("nocta-panel: Einstellungen nicht startbar: {e}");
                }
                return;
            }
            Act::Remove(w) => cfg.remove(w),
            Act::Add(w, s, i) => cfg.place(w, s, i),
            Act::Move(w, s) => {
                // Nach links: ans Ende; nach rechts: an den Anfang; Mitte: ans Ende
                let i = if s == Section::Right { 0 } else { usize::MAX };
                cfg.place(w, s, i)
            }
            Act::Shift(w, d) => {
                if let Some((s, i)) = cfg.find(w) {
                    cfg.place(w, s, (i as i32 + d).max(0) as usize);
                }
            }
        }
        if let Err(e) = cfg.save() {
            eprintln!("nocta-panel: Belegung nicht gespeichert: {e}");
        }
        self.cfg = cfg;
        self.cfg_mtime = cfg_mtime();
        self.update();
    }
}

/// Ersatzsymbol für Items ohne lesbares Symbol: Anfangsbuchstabe in einem Kreis
fn tray_fallback(title: &str) -> Vec<u8> {
    let n = bar::TRAY_PX;
    let name = title.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into());
    nocta_shell::icons::fallback(&name, n).data().to_vec()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Einstellungen → Animationen: Bereich „Dock, Leiste, Starter und Kontrollzentrum“
    nocta_design::motion::set_area("shell");
    let conn = Connection::connect_to_env().map_err(|e| format!("keine Wayland-Verbindung: {e}"))?;
    let (globals, event_queue) = registry_queue_init(&conn)?;
    let qh: QueueHandle<Panel> = event_queue.handle();
    let compositor = CompositorState::bind(&globals, &qh).map_err(|_| "wl_compositor fehlt")?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|_| "wlr-layer-shell fehlt")?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| "wl_shm fehlt")?;

    let pool = SlotPool::new((1920 * bar::height() * 4) as usize, &shm)?;
    let sys = Arc::new(Mutex::new(Sys::default()));
    // Statussymbole: Nocta ist Watcher auf dem Sitzungsbus (ohne Bus: kein Tray)
    let tray = zbus::blocking::Connection::session().ok().map(|c| Arc::new(nocta_shell::tray::Host::start(c)));
    spawn_sys(sys.clone(), tray.clone());
    let mut panel = Panel {
        registry_state: RegistryState::new(&globals),
        seat_state: SeatState::new(&globals, &qh),
        pointer: None,
        output_state: OutputState::new(&globals, &qh),
        compositor,
        layer_shell,
        shm,
        pool,
        qh: qh.clone(),
        bars: Vec::new(),
        cfg: Config::load(),
        cfg_mtime: cfg_mtime(),
        sys,
        menu: None,
        tray,
    };

    let mut event_loop: EventLoop<Panel> = EventLoop::try_new()?;
    WaylandSource::new(conn, event_queue).insert(event_loop.handle()).map_err(|e| format!("Wayland-Quelle: {e}"))?;
    event_loop
        .handle()
        .insert_source(Timer::from_duration(Duration::from_millis(500)), |_, _, p: &mut Panel| {
            p.update();
            TimeoutAction::ToDuration(Duration::from_millis(500))
        })
        .map_err(|e| format!("Timer: {e}"))?;
    // Ausgänge melden sich beim ersten Rundlauf über new_output
    loop {
        event_loop.dispatch(Duration::from_millis(1000), &mut panel)?;
    }
}

impl LayerShellHandler for Panel {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        if self.menu.as_ref().is_some_and(|m| &m.layer == layer) {
            self.menu = None;
            return;
        }
        self.bars.retain(|b| &b.layer != layer);
    }

    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface, c: LayerSurfaceConfigure, _: u32) {
        if let Some(m) = self.menu.as_mut().filter(|m| &m.layer == layer) {
            m.configured = true;
            self.draw_menu();
            return;
        }
        let Some(b) = self.bars.iter_mut().find(|b| &b.layer == layer) else { return };
        let size = (c.new_size.0.max(1), if c.new_size.1 == 0 { bar::height() as u32 } else { c.new_size.1 });
        let changed = size != b.size || !b.configured;
        b.size = size;
        b.configured = true;
        if changed {
            b.shown = None;
            self.update();
        }
    }
}

impl CompositorHandler for Panel {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &wl_surface::WlSurface, _: u32) {
        if let Some(m) = self.menu.as_mut().filter(|m| m.layer.wl_surface() == surface) {
            m.frame_pending = false;
            self.draw_menu();
            return;
        }
        if let Some(i) = self.bars.iter().position(|b| b.layer.wl_surface() == surface) {
            self.bars[i].frame_pending = false;
            self.draw(i);
        }
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for Panel {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, qh: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.add_bar(qh, output);
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.bars.retain(|b| b.output != output);
    }
}

impl ShmHandler for Panel {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for Panel {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(Panel);
delegate_output!(Panel);
delegate_shm!(Panel);
delegate_layer!(Panel);
delegate_registry!(Panel);
delegate_seat!(Panel);
delegate_pointer!(Panel);

impl PointerHandler for Panel {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            // Menü
            if let Some(m) = self.menu.as_mut().filter(|m| m.layer.wl_surface() == &ev.surface) {
                let at = menu::hit(Some(&m.title), &m.rows, ev.position.0, ev.position.1);
                match ev.kind {
                    PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => m.hover = at,
                    PointerEventKind::Leave { .. } => {
                        m.hover = None;
                        m.pressed = None;
                    }
                    PointerEventKind::Press { button: BTN_LEFT | BTN_RIGHT, .. } => m.pressed = at,
                    PointerEventKind::Release { button: BTN_LEFT | BTN_RIGHT, .. } => {
                        if at.is_some() && at == m.pressed.take() {
                            if let Some(a) = at.and_then(|i| m.acts.get(i).cloned().flatten()) {
                                self.run_act(a);
                                continue;
                            }
                        }
                    }
                    _ => {}
                }
                self.draw_menu();
                continue;
            }
            // Leiste
            let Some(i) = self.bars.iter().position(|b| b.layer.wl_surface() == &ev.surface) else { continue };
            let x = ev.position.0;
            match ev.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    self.bars[i].pointer = Some(x);
                    self.retarget_hover(i);
                }
                PointerEventKind::Leave { .. } => {
                    self.bars[i].pointer = None;
                    self.retarget_hover(i);
                }
                PointerEventKind::Press { button: BTN_LEFT, .. } => {
                    let had_menu = self.menu.take().is_some();
                    if !had_menu {
                        self.click(i, x);
                    }
                }
                PointerEventKind::Press { button: BTN_RIGHT, .. } => self.context_menu(i, x),
                PointerEventKind::Axis { vertical, .. } => {
                    let d = if vertical.discrete != 0 { vertical.discrete as f64 } else { vertical.absolute / 10.0 };
                    self.scroll(i, x, d);
                }
                _ => {}
            }
        }
    }
}

impl SeatHandler for Panel {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seat_state.get_pointer(qh, &seat).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, _: Capability) {}
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}
