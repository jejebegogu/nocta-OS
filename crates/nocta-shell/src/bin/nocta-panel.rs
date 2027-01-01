//! nocta-panel: die Systemleiste von Nocta (wlr-layer-shell, Namensraum `nocta-panel`).
//!
//! Bausteine und ihre Bereiche stehen in `~/.config/nocta/panel` (siehe `bar::Config`); die Datei
//! wird bei jeder Änderung neu gelesen, die Einstellungen schreiben sie ebenfalls. Rechtsklick auf
//! die Leiste öffnet ein Menü (Layer-Fläche `nocta-panel-menu`); „Leiste anpassen“ macht die
//! Bausteine greifbar und zeigt darunter den Vorrat (`nocta-panel-edit`, D-215). Systemwerte (WLAN, Lautstärke, Akku, Auslastung, Medien) lesen
//! eigene Fäden je Quelle alle 2 s: Ein Werkzeug, das nicht antwortet (`nmcli`, `wpctl`), hält weder die
//! Leiste noch die anderen Werte auf.
//! Jeder Bildschirm bekommt eine eigene Leiste.
//!
//! Der Baustein „Insel“ lebt auf einer eigenen Fläche über der Leiste (Namensraum `nocta-island`,
//! D-090): Aufgeklappt ragt er weit unter die Leiste, ohne dass sie größer wird. Klicks neben dem
//! gezeichneten Körper gehen über den Eingabebereich an das, was darunter liegt. `nocta-ctl island
//! SEITE` klappt sie über den Socket `nocta-panel-$WAYLAND_DISPLAY.sock` auf.

use nocta_design::motion::{self, Anim};
use nocta_i18n::{tf, tr};
use nocta_shell::bar::{self, Config, Load, Marks, Media, Model, Place, Section, Slot, Ticker, Widget};
use nocta_shell::bar_edit;
use nocta_shell::canvas::{hit_at, Rect};
use nocta_shell::control::{self, PowerAction};
use nocta_shell::devices;
use nocta_shell::island::{self, Island};
use nocta_shell::levels::Levels;
use nocta_shell::live::{Live, Phase};
use nocta_shell::menu::{self, Row};
use nocta_shell::pages::{Glyph, Hit, Page};
use nocta_shell::player::{self, Cmd};
use nocta_shell::reveal::{self, Reveal};
use nocta_shell::sheet::{ui_of, Sheet, Sheets, Zoomed};
use smithay_client_toolkit::reexports::calloop::channel;
use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay_client_toolkit::reexports::calloop::{EventLoop, LoopHandle};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_surface};
use smithay_client_toolkit::reexports::client::{Connection, QueueHandle};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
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
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;

/// Leiste auf einem Bildschirm
struct Bar {
    output: wl_output::WlOutput,
    layer: Sheet,
    /// Größe in eigenen Punkten (sheet.rs)
    size: (u32, u32),
    configured: bool,
    shown: Option<(Model, Config)>,
    /// Zeigerposition (x) über dieser Leiste
    pointer: Option<f64>,
    /// Hover-Anteil je Baustein
    hover: Vec<(Place, Anim)>,
    frame_pending: bool,
    isle: Option<Isle>,
    /// Automatisch verstecken: Streifen am oberen Rand (`nocta-panel-edge`)
    strip: Option<Sheet>,
    /// Zuletzt gesetzter Eingabebereich des Streifens
    strip_set: i32,
    reveal: Reveal,
    /// Zuletzt gesetzt: Verschiebung nach oben und freigehaltener Platz
    placed: (i32, i32),
}

/// Die Insel über einer Leiste
struct Isle {
    layer: Sheet,
    island: Island,
    configured: bool,
    frame_pending: bool,
    /// Linker Rand der Fläche auf dem Bildschirm
    left: i32,
    pointer: Option<(f32, f32)>,
    /// Gedrückte Klickfläche mit der Taste
    grab: Option<(Rect, Hit)>,
    /// Von selbst aufgeklappt (Timer klingelt): klappt von selbst wieder zu
    auto_until: Option<Instant>,
    /// Zuletzt gezeigter Inhalt; ändert er sich, wird neu gezeichnet
    key: String,
}

/// Nachrichten aus Hintergrundfäden
enum Msg {
    /// Player, Wetter oder Termine haben sich geändert
    Wake,
    /// `nocta-ctl island …`
    Open(String),
}

/// Was ein Menüpunkt tut
#[derive(Clone, Debug, PartialEq)]
enum Act {
    /// Baustein an eine andere Stelle, gezählt ohne ihn selbst
    Move(Place, Section, usize),
    Remove(Place),
    Edit,
    Settings,
    Power(PowerAction),
    /// Eintrag im DBusMenu eines Statussymbols (Item, Menü-ID)
    Tray(nocta_shell::tray::Item, i32),
    /// Statussymbol aus- (`true`) oder wieder einblenden; die App läuft weiter
    HideTray(nocta_shell::tray::Item, bool),
}

struct Menu {
    layer: Sheet,
    output: wl_output::WlOutput,
    title: String,
    rows: Vec<Row>,
    acts: Vec<Option<Act>>,
    hover: Option<usize>,
    pressed: Option<usize>,
    anims: Vec<Anim>,
    configured: bool,
    frame_pending: bool,
}

/// Ab hier wird aus einem Klick ein Ziehen
const DRAG: f64 = 4.0;
/// So weit darf der Zeiger unter die Leiste geraten, ohne dass der Baustein sie verlässt
const REACH: f64 = 26.0;

/// Bearbeitungsmodus an einer Leiste
struct Edit {
    output: wl_output::WlOutput,
    /// Tafel mit dem Vorrat; ist sie weg, gleiten die Bausteine nur noch an ihren Platz zurück
    layer: Option<Sheet>,
    configured: bool,
    frame_pending: bool,
    /// Linker Rand der Tafel auf der Leiste
    left: i32,
    panel: bar_edit::Panel,
    /// Wie weit der Modus da ist (0…1)
    on: Anim,
    /// Belegung, zu der `keys` gehören
    cfg: Config,
    /// Jeder Baustein hat eine Nummer, auch gleiche nebeneinander
    keys: [Vec<u32>; 3],
    next_key: u32,
    /// Linke Kante je Baustein, gleitend
    xs: std::collections::HashMap<u32, Anim>,
    slots: Vec<Slot>,
    drag: Option<Drag>,
    badge: Option<Place>,
    /// Gedrückt auf der Leiste: wo, und welcher Baustein (`true`: sein ×)
    press: Option<((f64, f64), Place, bool)>,
    /// Gedrückt auf der Tafel
    pressed_at: (f64, f64),
}

/// Ein Baustein hängt am Zeiger
struct Drag {
    widget: Widget,
    key: u32,
    /// Belegung ohne ihn
    rest: Config,
    keys: [Vec<u32>; 3],
    /// Woher; `None`: aus dem Vorrat
    home: Option<Place>,
    /// Wohin er käme; `None`: Zeiger neben der Leiste
    at: Option<Place>,
    /// Zeiger auf der Leiste und Abstand zur linken Kante des Bausteins
    x: f64,
    grab: f64,
}

impl Edit {
    /// Belegung, wie sie gerade zu sehen ist, samt Nummern und Platz des gezogenen Bausteins
    fn view(&self) -> (Config, [Vec<u32>; 3], Option<Place>) {
        let Some(d) = &self.drag else { return (self.cfg.clone(), self.keys.clone(), None) };
        let (mut cfg, mut keys) = (d.rest.clone(), d.keys.clone());
        if let Some((s, i)) = d.at.or(d.home) {
            cfg.section_mut(s).insert(i, d.widget);
            keys[s as usize].insert(i, d.key);
        }
        (cfg, keys, d.at)
    }

    /// Von außen geänderte Belegung übernehmen
    fn sync(&mut self, cfg: &Config) {
        let same = Section::ALL.into_iter().all(|s| cfg.section(s) == self.cfg.section(s));
        self.cfg = cfg.clone();
        if !same {
            for s in Section::ALL {
                self.keys[s as usize] = cfg.section(s).iter().map(|_| self.fresh()).collect();
            }
        }
    }

    fn fresh(&mut self) -> u32 {
        self.next_key += 1;
        self.next_key
    }

    fn moving(&self) -> bool {
        !self.on.done() || self.xs.values().any(|a| !a.done())
    }

    /// Bausteine einen Schritt weiter an ihre Plätze gleiten lassen
    fn glide(&mut self, w: i32, m: &Model) {
        let mt = &nocta_design::tokens().motion;
        let (cfg, keys, lifted) = self.view();
        let mut slots = if self.layer.is_some() { bar::edit_layout(w, &cfg, m) } else { bar::layout(w, &cfg, m) };
        for s in &mut slots {
            let key = keys[s.section as usize][s.index];
            let n = s.x1 - s.x0;
            let a = self.xs.entry(key).or_insert_with(|| Anim::still(s.x0));
            match &self.drag {
                Some(d) if lifted == Some(s.place()) => {
                    // Hängt am Zeiger und bleibt auf der Leiste
                    *a = Anim::still(((d.x - d.grab) as f32).clamp(8.0, (w as f32 - n - 8.0).max(8.0)))
                }
                _ => a.retarget(s.x0, mt.normal, mt.ease_out),
            }
            s.x0 = a.value();
            s.x1 = s.x0 + n;
        }
        self.xs.retain(|k, _| keys.iter().any(|v| v.contains(k)));
        self.slots = slots;
    }

    fn marks(&self) -> Marks {
        Marks { badge: self.badge, lifted: self.view().2, k: self.on.value() }
    }
}

/// Langsame Systemwerte (Hintergrundfaden)
#[derive(Clone, Default)]
struct Sys {
    wifi: Option<control::Wifi>,
    volume: Option<control::Volume>,
    battery: Option<control::Battery>,
    load: Option<Load>,
    gpu: Option<u32>,
    cpu_temp: Option<i32>,
    media: Option<(String, Media)>,
    tray: Vec<nocta_shell::tray::Item>,
    /// Ausgeblendete Symbole laufender Apps
    tray_hidden: Vec<nocta_shell::tray::Item>,
    devices: Vec<devices::Device>,
}

struct Panel {
    registry_state: RegistryState,
    seat_state: SeatState,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    output_state: OutputState,
    compositor: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    pool: SlotPool,
    sheets: Sheets,
    qh: QueueHandle<Panel>,
    handle: LoopHandle<'static, Panel>,
    bars: Vec<Bar>,
    cfg: Config,
    cfg_mtime: Option<SystemTime>,
    sys: Arc<Mutex<Sys>>,
    menu: Option<Menu>,
    edit: Option<Edit>,
    tray: Option<Arc<nocta_shell::tray::Host>>,
    live: Live,
    levels: Levels,
    isle_cfg: island::Config,
    isle_mtime: Option<SystemTime>,
    /// Laufzeit des Lauftexts in Sekunden (steht, solange der Zeiger darauf liegt)
    ticker: f32,
    ticker_at: Option<Instant>,
}

fn mtime(p: Option<std::path::PathBuf>) -> Option<SystemTime> {
    p.and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok())
}

fn cfg_mtime() -> Option<SystemTime> {
    mtime(Config::path())
}

/// Befehle von `nocta-ctl island …` annehmen: eine Zeile je Verbindung
fn listen(tx: channel::Sender<Msg>) {
    let Some(path) = nocta_shell::panel_socket() else { return };
    let _ = std::fs::remove_file(&path);
    let l = match std::os::unix::net::UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => return eprintln!("nocta-panel: Befehls-Socket nicht verfügbar: {e}"),
    };
    std::thread::spawn(move || {
        use std::io::{BufRead, BufReader, Read};
        for c in l.incoming().flatten() {
            let _ = c.set_read_timeout(Some(Duration::from_millis(500)));
            let mut line = String::new();
            if BufReader::new(c.take(256)).read_line(&mut line).is_ok() && tx.send(Msg::Open(line.trim().into())).is_err() {
                return;
            }
        }
    });
}

/// Eine Quelle für Systemwerte: eigener Faden, alle 2 s. `read` liest und legt nur die eigenen Werte ab.
/// Hängt eine Quelle oder stürzt sie ab, laufen die anderen weiter.
fn source(name: &'static str, sys: &Arc<Mutex<Sys>>, mut read: impl FnMut(&dyn Fn(Widget) -> bool, &Mutex<Sys>) + Send + 'static) {
    let sys = sys.clone();
    std::thread::spawn(move || loop {
        let cfg = Config::load();
        let used = |w: Widget| cfg.find(w).is_some();
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(&used, &sys))).is_err() {
            eprintln!("nocta-panel: Quelle „{name}“ ist abgestürzt und wird weiter versucht");
        }
        std::thread::sleep(Duration::from_secs(2));
    });
}

/// Hintergrundfäden für die Systemwerte (nur für belegte Bausteine)
fn spawn_sys(sys: Arc<Mutex<Sys>>, tray: Option<Arc<nocta_shell::tray::Host>>) {
    // Nur Dateien des Kernels: antwortet immer
    let gpu = nocta_shell::gpu::Meter::spawn();
    // Zum Ausprobieren ohne Messfühler: Ordner mit nachgestelltem sys/class/hwmon
    let root = std::env::var_os("NOCTA_SENSOR_ROOT").map_or_else(|| "/".into(), std::path::PathBuf::from);
    let mut last_cpu: Option<(u64, u64)> = None;
    source("Prozessor", &sys, move |used, sys| {
        let mut load = None;
        if used(Widget::Cpu) {
            let now = std::fs::read_to_string("/proc/stat").ok().as_deref().and_then(bar::parse_stat);
            let cpu = match (last_cpu, now) {
                (Some((a0, t0)), Some((a1, t1))) if t1 > t0 => Some(((a1 - a0) * 100 / (t1 - t0)) as u32),
                _ => None,
            };
            last_cpu = now;
            let mem = std::fs::read_to_string("/proc/meminfo").ok().as_deref().and_then(bar::parse_mem);
            if let (Some(cpu), Some((used, total))) = (cpu, mem) {
                load = Some(Load { cpu, mem_used_kb: used, mem_total_kb: total });
            }
        }
        let gpu = gpu.percent(used(Widget::Gpu));
        let temp = used(Widget::CpuTemp).then(|| nocta_shell::heat::cpu_celsius(&root)).flatten();
        let battery = used(Widget::Battery).then(control::read_files).and_then(|c| c.battery);
        let mut s = sys.lock().unwrap();
        (s.load, s.gpu, s.cpu_temp, s.battery) = (load, gpu, temp, battery);
    });
    source("Netzwerk und Ton", &sys, |used, sys| {
        let c = (used(Widget::Wifi) || used(Widget::Volume)).then(control::read_basic).unwrap_or_default();
        let mut s = sys.lock().unwrap();
        (s.wifi, s.volume) = (c.wifi, c.volume);
    });
    let mut bus = None;
    source("Medien", &sys, move |used, sys| {
        if used(Widget::Media) && bus.is_none() {
            bus = nocta_shell::mpris::connect();
        }
        let media = bus.as_ref().filter(|_| used(Widget::Media)).and_then(nocta_shell::mpris::current);
        sys.lock().unwrap().media = media;
    });
    source("Statussymbole", &sys, move |used, sys| {
        let hidden = nocta_shell::tray::hidden();
        let items = tray.as_ref().filter(|_| used(Widget::Tray)).map(|h| h.read(bar::TRAY_PX)).unwrap_or_default();
        let (gone, shown) = items.into_iter().partition(|t| hidden.contains(&t.id));
        let mut s = sys.lock().unwrap();
        (s.tray_hidden, s.tray) = (gone, shown);
    });
    let bolt = nocta_shell::bolt::Watch::spawn();
    let mut power = None;
    source("Geräte", &sys, move |used, sys| {
        let direct = bolt.devices(used(Widget::Devices));
        let mut found = Vec::new();
        if used(Widget::Devices) {
            power = power.take().or_else(devices::connect);
            found = nocta_shell::bolt::merge(power.as_ref().map(devices::read).unwrap_or_default(), direct);
        }
        sys.lock().unwrap().devices = found;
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
            gpu: s.gpu,
            cpu_temp: s.cpu_temp,
            media: s.media.map(|(_, m)| m),
            tray: s.tray.iter().map(|t| t.icon.clone().unwrap_or_else(|| tray_fallback(&t.title))).collect(),
            island: 0.0,
            devices: s.devices,
            folded: self.cfg.find(Widget::Shot).is_some() && folded(),
            agenda: self.cfg.find(Widget::Agenda).map(|_| {
                let a = self.live.slow().agenda;
                let now = chrono::Local::now().naive_local();
                Ticker { text: a.ticker(now), scroll: motion::prefs().enabled("shell") && !a.upcoming(now).is_empty() }
            }),
        }
    }

    /// Neue Fläche auf einem Bildschirm, in dessen Größe von Leiste und Dock
    fn sheet(&self, layer: Layer, namespace: &str, output: &wl_output::WlOutput) -> Sheet {
        let surface = self.compositor.create_surface(&self.qh);
        let l = self.layer_shell.create_layer_surface(&self.qh, surface, layer, Some(namespace), Some(output));
        let info = self.output_state.info(output);
        let ui = info.as_ref().and_then(|o| o.name.as_deref()).map_or(1.0, ui_of);
        self.sheets.sheet(&self.qh, l, ui, info.map_or(1, |o| o.scale_factor).max(1) as f64)
    }

    fn add_bar(&mut self, output: wl_output::WlOutput) {
        let m = bar::margin();
        let h = bar::height();
        let layer = self.sheet(Layer::Top, "nocta-panel", &output);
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
            isle: None,
            strip: None,
            strip_set: 0,
            reveal: Reveal::default(),
            placed: (0, h),
        });
    }

    // ---- Verstecken ------------------------------------------------------------------------

    /// Entscheiden, ob die Leiste zu sehen ist, und sie (samt Insel) dorthin gleiten lassen
    fn settle(&mut self, i: usize) {
        let hide = self.cfg.autohide;
        match (hide, self.bars[i].strip.is_some()) {
            (true, false) => self.add_strip(i),
            (false, true) => self.bars[i].strip = None,
            _ => {}
        }
        let menu = self.menu.as_ref().is_some_and(|m| m.output == self.bars[i].output) || self.editing(i);
        let m = bar::margin();
        let b = &mut self.bars[i];
        let open = b.isle.as_ref().is_some_and(|s| s.island.open.is_some());
        b.reveal.show(!hide || menu || open || b.reveal.held());
        let off = b.reveal.offset(bar::height() + m);
        let zone = if hide { 0 } else { bar::height() };
        let moving = !b.reveal.slide.done() && !b.frame_pending;
        if b.placed != (off, zone) || moving {
            b.placed = (off, zone);
            b.layer.set_margin(m - off, m, 0, m);
            b.layer.set_exclusive_zone(zone);
            if moving {
                let s = b.layer.wl_surface();
                s.frame(&self.qh, s.clone());
                b.frame_pending = true;
            }
            b.layer.commit();
            if let Some(s) = &b.isle {
                s.layer.set_margin(m - off, 0, 0, s.left);
                s.layer.commit();
            }
        }
        // Ausgeklappt gehört die Lücke zwischen Rand und Leiste dazu, sonst klappt sie darin zu
        let input = if b.reveal.hidden() { reveal::STRIP } else { m };
        if let Some(s) = b.strip.as_ref().filter(|_| b.strip_set != input) {
            b.strip_set = input;
            s.set_input(&self.compositor, [(0.0, 0.0, 65536.0, input as f32)]);
            s.commit();
        }
        if let Some(t) = b.reveal.next().filter(|_| hide) {
            let output = b.output.clone();
            let _ = self.handle.insert_source(Timer::from_duration(t), move |_, _, p: &mut Panel| {
                if let Some(i) = p.bars.iter().position(|b| b.output == output) {
                    p.settle(i);
                }
                TimeoutAction::Drop
            });
        }
    }

    fn add_strip(&mut self, i: usize) {
        let strip = self.sheet(Layer::Top, "nocta-panel-edge", &self.bars[i].output);
        strip.set_anchor(Anchor::TOP | Anchor::LEFT | Anchor::RIGHT);
        strip.set_exclusive_zone(-1);
        strip.set_size(0, bar::margin() as u32);
        strip.set_keyboard_interactivity(KeyboardInteractivity::None);
        strip.commit();
        let b = &mut self.bars[i];
        b.strip = Some(strip);
        b.strip_set = 0;
        // Gerade eingeschaltet: kurz stehen lassen, dann weggleiten
        b.reveal.hold();
    }

    /// Unsichtbarer Inhalt für den Streifen (ohne Puffer gilt er nicht als vorhanden)
    fn draw_strip(&mut self, i: usize) {
        if let Some(strip) = &self.bars[i].strip {
            strip.show(&mut self.pool, (0, 0), &[], None);
        }
    }

    /// Menü weg; die Leiste darf danach wieder verschwinden
    fn close_menu(&mut self) {
        let Some(m) = self.menu.take() else { return };
        if let Some(i) = self.bars.iter().position(|b| b.output == m.output) {
            self.bars[i].reveal.hold();
            self.settle(i);
        }
    }

    /// Größe von Leiste und Dock wurde geändert: diese Leiste neu aufbauen
    fn resize_bars(&mut self) {
        let old = |b: &Bar| {
            let name = self.output_state.info(&b.output).and_then(|o| o.name);
            name.is_some_and(|n| (ui_of(&n) - b.layer.ui).abs() > 1e-6) && self.sheets.fine()
        };
        let stale: Vec<_> = self.bars.iter().filter(|b| old(b)).map(|b| b.output.clone()).collect();
        for output in stale {
            if self.menu.as_ref().is_some_and(|m| m.output == output) {
                self.menu = None;
            }
            if self.edit.as_ref().is_some_and(|e| e.output == output) {
                self.edit = None;
            }
            self.bars.retain(|b| b.output != output);
            self.add_bar(output);
        }
    }

    fn update(&mut self) {
        let mt = cfg_mtime();
        // Beim Ziehen steht der Platz des Bausteins noch nicht fest
        let dragging = self.edit.as_ref().is_some_and(|e| e.drag.is_some());
        if mt != self.cfg_mtime && !dragging {
            self.cfg_mtime = mt;
            self.cfg = Config::load();
            self.sync_edit();
        }
        let mt = mtime(island::Config::path());
        if mt != self.isle_mtime {
            self.isle_mtime = mt;
            self.isle_cfg = island::Config::load();
            self.live.apply(&self.isle_cfg);
        }
        self.resize_bars();
        let m = self.model();
        for i in 0..self.bars.len() {
            if !self.bars[i].configured {
                continue;
            }
            match (self.cfg.find(Widget::Island).is_some(), self.bars[i].isle.is_some()) {
                (true, false) => self.add_isle(i),
                (false, true) => self.bars[i].isle = None,
                _ => {}
            }
            self.settle(i);
            let island = self.bars[i].isle.as_ref().map_or(0.0, |s| s.island.slot());
            let want = Some((Model { island, ..m.clone() }, self.cfg.clone()));
            if self.bars[i].shown != want {
                self.bars[i].shown = want;
                self.draw(i);
                self.draw_isle(i); // ihr Platz kann gewandert sein
            }
        }
    }

    fn slots(&self, i: usize) -> Vec<Slot> {
        // Beim Bearbeiten sind die Bausteine unterwegs
        if let Some(e) = self.edit.as_ref().filter(|e| e.output == self.bars[i].output && !e.slots.is_empty()) {
            return e.slots.clone();
        }
        let m = self.bars[i].shown.as_ref().map(|(m, _)| m.clone()).unwrap_or_default();
        bar::layout(self.bars[i].size.0 as i32, &self.cfg, &m)
    }

    /// Hover-Ziel neu setzen (schnell an, weich aus)
    fn retarget_hover(&mut self, i: usize) {
        let mt = &nocta_design::tokens().motion;
        let editing = self.editing(i);
        let hit = self.bars[i].pointer.and_then(|x| bar::hit(&self.slots(i), x));
        let target = hit.filter(|s| editing || s.widget != Widget::Title).map(|s| s.place());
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
        let hov: Vec<(Place, f32)> = b.hover.iter().map(|(w, a)| (*w, a.value())).collect();
        let mut animating = b.hover.iter().any(|(_, a)| !a.done());
        let k = b.layer.k();
        let c = if let Some(e) = self.edit.as_mut().filter(|e| e.output == b.output) {
            e.glide(w, &m);
            animating |= e.moving();
            bar::draw((w, h), k, &e.slots, &m, &hov, self.ticker, Some(e.marks()))
        } else {
            bar::render((w, h), k, &self.cfg, &m, &hov, self.ticker)
        };
        let size = (c.pm.width() as i32, c.pm.height() as i32);
        let s = b.layer.wl_surface();
        if animating && !b.frame_pending {
            s.frame(&self.qh, s.clone());
            b.frame_pending = true;
        }
        b.layer.show(&mut self.pool, size, &c.into_argb(), None);
    }

    // ---- Lauftext --------------------------------------------------------------------------

    /// Einen Schritt weiter; liefert die Wartezeit bis zum nächsten
    fn step_ticker(&mut self) -> Duration {
        let mut slow = Duration::from_millis(500);
        let dt = self.ticker_at.replace(Instant::now()).map_or(0.0, |t| t.elapsed().as_secs_f32());
        let runs = |b: &Bar| b.configured && b.shown.as_ref().is_some_and(|(m, _)| m.agenda.as_ref().is_some_and(|a| a.scroll));
        for i in 0..self.bars.len() {
            if !runs(&self.bars[i]) {
                continue;
            }
            // Ein Bildpunkt je Schritt: ruhiger Lauf ohne unnötige Bilder
            slow = Duration::from_secs_f32(1.0 / bar::TICKER_SPEED);
            let held = self.bars[i].pointer.and_then(|x| bar::hit(&self.slots(i), x)).is_some_and(|s| s.widget == Widget::Agenda);
            if held {
                return slow;
            }
        }
        self.ticker += dt.min(0.2) / nocta_design::motion::slowdown();
        for i in 0..self.bars.len() {
            // Verdeckt (Vollbild) kommt kein Bild-Rückruf: dann auch nicht weiterzeichnen
            if runs(&self.bars[i]) && !self.bars[i].frame_pending {
                let s = self.bars[i].layer.wl_surface().clone();
                s.frame(&self.qh, s.clone());
                self.bars[i].frame_pending = true;
                self.draw(i);
            }
        }
        slow
    }

    // ---- Insel -----------------------------------------------------------------------------

    fn add_isle(&mut self, i: usize) {
        let layer = self.sheet(Layer::Top, "nocta-island", &self.bars[i].output);
        layer.set_zoom(self.bars[i].layer.zoom());
        let left = (self.bars[i].size.0 as i32 - island::SURFACE_W) / 2 + bar::margin();
        layer.set_anchor(Anchor::TOP | Anchor::LEFT);
        layer.set_exclusive_zone(-1);
        layer.set_margin(bar::margin() - self.bars[i].placed.0, 0, 0, left);
        layer.set_size(island::SURFACE_W as u32, island::SURFACE_H as u32);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        // Bis zum ersten Bild nichts abfangen
        layer.set_input(&self.compositor, []);
        layer.commit();
        self.bars[i].isle = Some(Isle {
            layer,
            island: Island::default(),
            configured: false,
            frame_pending: false,
            left,
            pointer: None,
            grab: None,
            auto_until: None,
            key: String::new(),
        });
    }

    /// Was die Insel gerade zeigt, als Vergleichstext
    fn isle_key(&self, open: Option<Page>) -> String {
        let pages: String = Page::ALL.into_iter().map(|p| self.live.page_key(p, open == Some(p))).collect();
        format!("{pages}{:?}", self.isle_cfg.pages)
    }

    /// Regelmäßiger Blick auf alles, was die Insel bewegt; liefert die Wartezeit bis zum nächsten
    fn pulse(&mut self) -> Duration {
        if self.bars.iter().all(|b| b.isle.is_none()) {
            self.levels.run(false);
            // Timer laufen auch ohne Insel ab (Desktop-Widget)
            self.live.refresh();
            self.live.advance_timers();
            return Duration::from_millis(500);
        }
        self.live.refresh();
        let rang = !self.live.advance_timers().is_empty() && self.live.timers.ringing;
        if rang {
            if let Some(i) = self.pointed_bar().filter(|_| self.isle_cfg.pages.contains(&Page::Timer)) {
                // Von selbst, also ohne die Tastatur an sich zu reißen
                self.open_isle(i, Page::Timer, false);
            }
        }
        let playing = self.live.track.as_ref().is_some_and(|t| t.playing) && self.isle_cfg.pages.contains(&Page::Media);
        self.levels.run(playing && motion::prefs().enabled(island::AREA));
        let loud = playing && self.levels.get().iter().any(|l| *l > 0.02);
        for i in 0..self.bars.len() {
            let Some(s) = &self.bars[i].isle else { continue };
            let done = s.auto_until.is_some_and(|t| Instant::now() > t || !self.live.timers.ringing) && s.pointer.is_none();
            if done {
                self.close_isle(i);
            }
            let Some(s) = &self.bars[i].isle else { continue };
            if loud || self.live.timers.ringing || s.key != self.isle_key(s.island.open) {
                self.draw_isle(i);
            }
        }
        let busy = playing || self.live.timers.timer.is_some() || self.live.timers.pomodoro.is_some();
        Duration::from_millis(if busy { 100 } else { 400 })
    }

    /// Leiste auf dem Bildschirm mit dem Mauszeiger, sonst die erste
    fn pointed_bar(&self) -> Option<usize> {
        let name = nocta_shell::ipc(&serde_json::json!({"cmd": "outputs"}))
            .and_then(|v| v["outputs"].as_array()?.iter().find(|o| o["pointer"] == true)?["name"].as_str().map(String::from));
        let at = |b: &Bar| self.output_state.info(&b.output).and_then(|o| o.name) == name;
        self.bars.iter().position(|b| b.isle.is_some() && at(b)).or_else(|| self.bars.iter().position(|b| b.isle.is_some()))
    }

    fn open_isle(&mut self, i: usize, page: Page, keys: bool) {
        if self.editing(i) {
            return;
        }
        let Some(s) = self.bars[i].isle.as_mut() else { return };
        s.island.open_page(page);
        s.auto_until = (!keys).then(|| Instant::now() + Duration::from_secs(12));
        if keys {
            s.layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        }
        self.settle(i);
        self.draw_isle(i);
    }

    fn close_isle(&mut self, i: usize) {
        let Some(s) = self.bars[i].isle.as_mut().filter(|s| s.island.open.is_some()) else { return };
        s.island.close();
        s.grab = None;
        s.auto_until = None;
        s.layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        self.live.seek = None;
        self.bars[i].reveal.hold();
        self.settle(i);
        self.draw_isle(i);
    }

    /// Befehl von außen: Seite auf- oder zuklappen
    fn command(&mut self, cmd: &str) {
        let Some(i) = self.pointed_bar() else { return };
        let open = self.bars[i].isle.as_ref().and_then(|s| s.island.open);
        match (cmd, Page::from_id(cmd)) {
            ("close", _) => self.close_isle(i),
            (_, Some(p)) if open == Some(p) => self.close_isle(i),
            (_, Some(p)) if self.isle_cfg.pages.contains(&p) => self.open_isle(i, p, true),
            ("toggle", _) if open.is_some() => self.close_isle(i),
            ("toggle", _) => {
                if let Some(p) = Island::default_page(&self.live, &self.isle_cfg) {
                    self.open_isle(i, p, true);
                }
            }
            _ => {}
        }
    }

    /// Ein Bild der Insel. Bewegt sie sich, folgt über den Bild-Rückruf das nächste.
    fn draw_isle(&mut self, i: usize) {
        let levels = self.levels.get();
        let margin = bar::margin();
        {
            let Some(s) = self.bars[i].isle.as_mut() else { return };
            if !s.configured || s.frame_pending {
                return; // das nächste Bild ist schon bestellt und zeigt den neuen Stand
            }
            if let Some((x, y)) = s.pointer {
                s.island.fx.hover = hit_at(&s.island.hits, x, y).map(|h| h.1);
            } else {
                s.island.fx.hover = None;
            }
            s.island.advance(&self.live, &self.isle_cfg, levels);
        }
        // Erst der Platz in der Leiste, dann die Insel darauf
        let slot = self.bars[i].isle.as_ref().map_or(0.0, |s| s.island.slot());
        if self.bars[i].shown.as_ref().is_some_and(|(m, _)| (m.island - slot).abs() > 0.01) {
            if let Some((m, _)) = self.bars[i].shown.as_mut() {
                m.island = slot;
            }
            self.draw(i);
        }
        let Some(x0) = self.slots(i).iter().find(|s| s.widget == Widget::Island).map(|s| s.x0 + margin as f32) else { return };
        let key = self.isle_key(self.bars[i].isle.as_ref().and_then(|s| s.island.open));
        let screen = self.bars[i].size.0 as f32 + 2.0 * margin as f32;
        let off = self.bars[i].placed.0;
        // Beim Bearbeiten greift der Zeiger durch sie hindurch in die Leiste
        let editing = self.editing(i);
        let Some(s) = self.bars[i].isle.as_mut() else { return };
        s.key = key;
        let left = (x0 + slot / 2.0).round() as i32 - island::SURFACE_W / 2;
        let room = (-left as f32 + margin as f32, screen - left as f32 - margin as f32);
        let d = motion::in_area(island::AREA, || s.island.draw(&self.live, &self.isle_cfg, s.layer.k(), x0 - left as f32, room));
        let sf = s.layer.wl_surface();
        if left != s.left {
            s.left = left;
            s.layer.set_margin(margin - off, 0, 0, left);
        }
        s.layer.set_input(&self.compositor, d.input.iter().filter(|_| !editing).map(|q| (q.x, q.y, q.w, q.h)));
        if d.moving {
            sf.frame(&self.qh, sf.clone());
            s.frame_pending = true;
        }
        s.layer.show(&mut self.pool, d.size, &d.argb, Some(d.damage));
    }

    fn isle_pointer(&mut self, i: usize, ev: &PointerEvent) {
        let ev = &self.bars[i].layer.pointer(ev);
        match ev.kind {
            PointerEventKind::Enter { .. } => self.over(i, true),
            PointerEventKind::Leave { .. } => self.over(i, false),
            _ => {}
        }
        let (x, y) = (ev.position.0 as f32, ev.position.1 as f32);
        let Some(s) = self.bars[i].isle.as_mut() else { return };
        match ev.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                s.pointer = Some((x, y));
                let hover = hit_at(&s.island.hits, x, y).map(|h| h.1);
                match s.grab {
                    Some((r, h)) => self.live.act(h, r, x, Phase::Drag),
                    None if hover == s.island.fx.hover => return,
                    None => {}
                }
            }
            PointerEventKind::Leave { .. } => s.pointer = None,
            PointerEventKind::Press { button: BTN_LEFT, .. } => {
                self.menu = None;
                s.grab = hit_at(&s.island.hits, x, y);
                s.island.fx.pressed = s.grab.map(|g| g.1);
                if s.auto_until.take().is_some() {
                    s.layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
                }
                if let Some((r, h)) = s.grab {
                    self.live.act(h, r, x, Phase::Down);
                }
            }
            PointerEventKind::Release { button: BTN_LEFT, .. } => {
                s.island.fx.pressed = None;
                let Some((r, h)) = s.grab.take() else { return };
                let same = hit_at(&s.island.hits, x, y).is_some_and(|g| g.1 == h);
                if same || matches!(h, Hit::Seek | Hit::Volume) {
                    self.isle_click(i, h, r, x);
                }
            }
            PointerEventKind::Press { button: BTN_RIGHT, .. } => {
                let bar_x = (s.left - bar::margin()) as f64 + ev.position.0;
                if s.island.open.is_none() {
                    self.context_menu(i, bar_x);
                }
                return;
            }
            PointerEventKind::Axis { vertical, .. } => {
                let d = if vertical.discrete != 0 { vertical.discrete as f32 } else { vertical.absolute as f32 / 10.0 };
                let media = matches!(s.island.open, None | Some(Page::Media));
                if let Some(v) = self.live.track.as_ref().and_then(|t| t.volume.clone()).filter(|_| media && d != 0.0) {
                    self.live.player.send(Cmd::Volume(control::snap_full(v.level - d.signum() * 0.05).clamp(0.0, v.max)));
                    self.live.refresh();
                }
            }
            _ => return,
        }
        self.draw_isle(i);
    }

    /// Zeiger auf Leiste oder Insel (sie liegen übereinander) bzw. nicht mehr
    fn over(&mut self, i: usize, on: bool) {
        self.bars[i].reveal.over(on);
        self.settle(i);
    }

    fn isle_click(&mut self, i: usize, h: Hit, r: Rect, x: f32) {
        match h {
            Hit::Open(p) | Hit::Tab(p) => self.open_isle(i, p, true),
            _ => {
                self.live.act(h, r, x, Phase::Up);
                if matches!(h, Hit::Setup | Hit::Calendar | Hit::System) {
                    self.close_isle(i);
                }
            }
        }
    }

    fn isle_keys(&mut self, ev: KeyEvent) {
        let Some(i) = self.bars.iter().position(|b| b.isle.as_ref().is_some_and(|s| s.island.open.is_some())) else { return };
        let page = self.bars[i].isle.as_ref().and_then(|s| s.island.open);
        let none = Rect::default();
        let act = |live: &mut Live, h: Hit| live.act(h, none, 0.0, Phase::Up);
        let now_hit = |running: Option<bool>, start: Hit, pause: Hit| if running.is_some() { pause } else { start };
        match (ev.keysym, page) {
            (Keysym::Escape, _) => return self.close_isle(i),
            (Keysym::Tab | Keysym::ISO_Left_Tab, _) => {
                let back = ev.keysym == Keysym::ISO_Left_Tab;
                if let Some(s) = self.bars[i].isle.as_mut() {
                    s.island.step_page(&self.isle_cfg, if back { -1 } else { 1 });
                }
            }
            (Keysym::Return | Keysym::KP_Enter, Some(Page::Calc)) => self.live.key('='),
            (Keysym::BackSpace, Some(Page::Calc)) => self.live.key('⌫'),
            (Keysym::Delete, Some(Page::Calc)) => self.live.key('C'),
            (_, Some(Page::Calc)) => {
                for c in ev.utf8.unwrap_or_default().chars().filter(|c| !c.is_control()) {
                    self.live.key(c);
                }
            }
            (Keysym::space | Keysym::Return, Some(Page::Media)) => act(&mut self.live, Hit::PlayPause),
            (Keysym::Left, Some(Page::Media)) => act(&mut self.live, Hit::Back),
            (Keysym::Right, Some(Page::Media)) => act(&mut self.live, Hit::Forward),
            (Keysym::space | Keysym::Return, Some(Page::Timer)) => {
                let h = if self.live.timers.ringing {
                    Hit::TimerStop
                } else {
                    now_hit(self.live.timers.timer.map(|t| t.running()), Hit::TimerStart, Hit::TimerPause)
                };
                act(&mut self.live, h)
            }
            (Keysym::Up, Some(Page::Timer)) => act(&mut self.live, Hit::More),
            (Keysym::Down, Some(Page::Timer)) => act(&mut self.live, Hit::Fewer),
            (Keysym::space | Keysym::Return, Some(Page::Pomodoro)) => {
                let h = now_hit(self.live.timers.pomodoro.map(|p| p.count.running()), Hit::PomoStart, Hit::PomoPause);
                act(&mut self.live, h)
            }
            _ => return,
        }
        self.draw_isle(i);
    }

    // ---- Klicks ----------------------------------------------------------------------------

    fn click(&mut self, i: usize, x: f64) {
        let Some(slot) = bar::hit(&self.slots(i), x) else { return };
        let toggle = |name: &str| {
            let _ = nocta_shell::ipc(&serde_json::json!({"cmd": "toggle", "name": name}));
        };
        match slot.widget {
            Widget::Title | Widget::Island | Widget::Separator => {}
            Widget::Agenda => self.live.act(Hit::Calendar, Rect::default(), 0.0, Phase::Up),
            Widget::Devices => {
                let list = self.sys.lock().unwrap().devices.clone();
                let rows = list
                    .iter()
                    .map(|d| (Row::Heading(format!("{} %{}   {}", d.percent, if d.charging { tr(", lädt") } else { "" }, d.name)), None))
                    .collect();
                self.open_menu(i, (slot.x0 + slot.x1) as f64 / 2.0, tr("Verbundene Geräte").into(), rows);
            }
            Widget::Clock | Widget::Date => toggle("nocta-notifications"),
            Widget::Shot => self.screenshot(i),
            Widget::Wifi | Widget::Volume | Widget::Battery => toggle("nocta-control"),
            Widget::Cpu | Widget::CpuTemp | Widget::Gpu => {
                nocta_shell::live::spawn("nocta-tasks", &[]);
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
                        let label = tr(label);
                        let row = if *a == PowerAction::PowerOff { Row::danger(label) } else { Row::item(label) };
                        let row = row.with_glyph(a.glyph());
                        (row, Some(Act::Power(*a)))
                    })
                    .collect();
                self.open_menu(i, (slot.x0 + slot.x1) as f64 / 2.0, tr("Ein/Aus").into(), rows);
            }
        }
    }

    /// Auswahl fürs Bildschirmfoto öffnen
    fn screenshot(&mut self, i: usize) {
        // Die Hervorhebung des Knopfs soll nicht mit aufs Foto
        self.bars[i].pointer = None;
        self.bars[i].hover.clear();
        self.draw(i);
        let mut cmd = std::process::Command::new("nocta-screenshot");
        cmd.arg("--bereich");
        if let Some(name) = self.output_state.info(&self.bars[i].output).and_then(|o| o.name) {
            cmd.env("NOCTA_SHOT_OUTPUT", name);
        }
        match cmd.spawn() {
            // Abwarten: Das Standbild endet erst, wenn das Programm ganz weg ist
            Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
            Err(e) => eprintln!("nocta-panel: Bildschirmfoto nicht startbar: {e}"),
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
    fn screen_pos(&self, i: usize, x: f64) -> (i32, i32) {
        let l = &self.bars[i].layer;
        (l.out(bar::margin() + x as i32), l.out(bar::margin() + bar::height()))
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
        let mut rows: Vec<(Row, Option<Act>)> = entries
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
        rows.push((Row::Separator, None));
        rows.push((Row::item(tr("Symbol ausblenden")).with_glyph(Glyph::Eye), Some(Act::HideTray(it.clone(), true))));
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
        let title = match slot {
            Some(s) => {
                let at = s.place();
                let (sec, idx) = at;
                if idx > 0 {
                    rows.push((Row::item(tr("Weiter nach links")).with_glyph(Glyph::Left), Some(Act::Move(at, sec, idx - 1))));
                }
                if idx + 1 < self.cfg.section(sec).len() {
                    rows.push((Row::item(tr("Weiter nach rechts")).with_glyph(Glyph::Right), Some(Act::Move(at, sec, idx + 1))));
                }
                for other in Section::ALL.into_iter().filter(|o| *o != sec) {
                    let label = match other {
                        Section::Left => tr("Nach links verschieben"),
                        Section::Center => tr("In die Mitte verschieben"),
                        Section::Right => tr("Nach rechts verschieben"),
                    };
                    // Nach rechts: an den Anfang, sonst ans Ende
                    let end = if other == Section::Right { 0 } else { usize::MAX };
                    let g = match other {
                        Section::Left => Glyph::Left,
                        Section::Center => Glyph::Minus,
                        Section::Right => Glyph::Right,
                    };
                    rows.push((Row::item(label).with_glyph(g), Some(Act::Move(at, other, end))));
                }
                rows.push((Row::danger(tr("Entfernen")).with_glyph(Glyph::Trash), Some(Act::Remove(at))));
                rows.push((Row::Separator, None));
                s.widget.name()
            }
            None => tr("Leiste"),
        }
        .to_string();
        rows.push((Row::item(tr("Leiste anpassen")).with_glyph(Glyph::Pencil), Some(Act::Edit)));
        rows.push((Row::item(tr("Leiste einstellen …")).with_glyph(Glyph::Gear), Some(Act::Settings)));
        let gone = self.sys.lock().unwrap().tray_hidden.clone();
        if !gone.is_empty() {
            rows.push((Row::Separator, None));
            rows.push((Row::Heading(tr("Ausgeblendete Symbole").into()), None));
            rows.extend(
                gone.into_iter()
                    .map(|t| (Row::item(tf!("{} einblenden", "Show {}", t.title)).with_glyph(Glyph::Eye), Some(Act::HideTray(t, false)))),
            );
        }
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
        let output = self.bars[i].output.clone();
        let layer = self.sheet(Layer::Overlay, "nocta-panel-menu", &output);
        layer.set_zoom(self.bars[i].layer.zoom());
        layer.set_anchor(Anchor::TOP | Anchor::LEFT);
        layer.set_exclusive_zone(-1);
        layer.set_margin(m + bar::height() + t.spacing("sm") as i32, 0, 0, left);
        layer.set_size(mw as u32, mh as u32);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.commit();
        let anims = rows.iter().map(|_| Anim::still(0.0)).collect();
        self.menu =
            Some(Menu { layer, output, title, rows, acts, hover: None, pressed: None, anims, configured: false, frame_pending: false });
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
        let c = menu::render(Some(&m.title), &m.rows, &hov, m.layer.k());
        let size = (c.pm.width() as i32, c.pm.height() as i32);
        let s = m.layer.wl_surface();
        if animating && !m.frame_pending {
            s.frame(&self.qh, s.clone());
            m.frame_pending = true;
        }
        m.layer.show(&mut self.pool, size, &c.into_argb(), None);
    }

    fn run_act(&mut self, a: Act) {
        let at = self.menu.as_ref().and_then(|m| self.bars.iter().position(|b| b.output == m.output));
        self.close_menu();
        let mut cfg = self.cfg.clone();
        match a {
            Act::Tray(it, id) => {
                if let Some(h) = &self.tray {
                    h.menu_click(&it, id);
                }
                return;
            }
            Act::HideTray(it, hide) => {
                if let Err(e) = nocta_shell::tray::set_hidden(&it.id, hide) {
                    eprintln!("nocta-panel: Symbol nicht gemerkt: {e}");
                    return;
                }
                // Sofort zeigen, der Faden liest in ≤ 2 s nach
                let mut s = self.sys.lock().unwrap();
                let Sys { tray, tray_hidden, .. } = &mut *s;
                let (from, to) = if hide { (tray, tray_hidden) } else { (tray_hidden, tray) };
                if let Some(k) = from.iter().position(|t| t.id == it.id) {
                    to.push(from.remove(k));
                }
                drop(s);
                self.update();
                return;
            }
            Act::Power(p) => {
                if !control::power(p) {
                    eprintln!("nocta-panel: Energieaktion {p:?} fehlgeschlagen");
                }
                return;
            }
            Act::Settings => {
                nocta_shell::live::settings("Leiste");
                return;
            }
            Act::Edit => {
                if let Some(i) = at {
                    self.start_edit(i);
                }
                return;
            }
            Act::Remove(at) => drop(cfg.take(at)),
            Act::Move(from, to, i) => cfg.shift(from, to, i),
        }
        self.apply(cfg);
    }

    /// Neue Belegung speichern und zeigen
    fn apply(&mut self, cfg: Config) {
        if let Err(e) = cfg.save() {
            eprintln!("nocta-panel: Belegung nicht gespeichert: {e}");
        }
        self.cfg = cfg;
        self.cfg_mtime = cfg_mtime();
        for b in &mut self.bars {
            b.hover.clear(); // die Stellen haben sich verschoben
        }
        self.sync_edit();
        self.update();
    }

    // ---- Bearbeiten ------------------------------------------------------------------------

    /// Wird diese Leiste gerade bearbeitet?
    fn editing(&self, i: usize) -> bool {
        self.edit.as_ref().is_some_and(|e| e.layer.is_some() && e.output == self.bars[i].output)
    }

    fn sync_edit(&mut self) {
        if let Some(e) = &mut self.edit {
            e.sync(&self.cfg);
            e.panel.offers = self.cfg.offers();
            e.panel.autohide = self.cfg.autohide;
        }
        self.draw_edit();
    }

    fn start_edit(&mut self, i: usize) {
        if let Some(k) = self.edit.as_ref().and_then(|e| self.bars.iter().position(|b| b.output == e.output)) {
            self.end_edit(k);
            self.edit = None;
        }
        self.close_isle(i);
        let old = self.slots(i);
        let output = self.bars[i].output.clone();
        let (m, sm) = (bar::margin(), nocta_design::tokens().spacing("sm") as i32);
        let left = ((self.bars[i].size.0 as i32 - bar_edit::WIDTH) / 2).max(0);
        let layer = self.sheet(Layer::Overlay, "nocta-panel-edit", &output);
        layer.set_zoom(self.bars[i].layer.zoom());
        layer.set_anchor(Anchor::TOP | Anchor::LEFT);
        layer.set_exclusive_zone(-1);
        layer.set_margin(m + bar::height() + sm, 0, 0, m + left);
        layer.set_size(bar_edit::WIDTH as u32, bar_edit::height() as u32);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.commit();
        let mt = &nocta_design::tokens().motion;
        let mut e = Edit {
            output,
            layer: Some(layer),
            configured: false,
            frame_pending: false,
            left,
            panel: bar_edit::Panel::default(),
            on: Anim::new(0.0, 1.0, mt.normal, mt.ease_out),
            cfg: Config { left: vec![], center: vec![], right: vec![], autohide: false },
            keys: Default::default(),
            next_key: 0,
            xs: Default::default(),
            slots: Vec::new(),
            drag: None,
            badge: None,
            press: None,
            pressed_at: (0.0, 0.0),
        };
        e.sync(&self.cfg);
        // Die Bausteine rücken von da auseinander, wo sie gerade stehen
        for s in &old {
            e.xs.insert(e.keys[s.section as usize][s.index], Anim::still(s.x0));
        }
        self.edit = Some(e);
        self.sync_edit();
        self.settle(i);
        self.draw_both(i);
    }

    /// Fertig: Tafel zu, Bausteine zurück an ihre Plätze
    fn end_edit(&mut self, i: usize) {
        let mt = &nocta_design::tokens().motion;
        let Some(e) = &mut self.edit else { return };
        e.layer = None;
        e.drag = None;
        e.press = None;
        e.badge = None;
        e.on.retarget(0.0, mt.normal, mt.ease_out);
        self.bars[i].reveal.hold();
        self.settle(i);
        self.draw_both(i);
    }

    /// Leiste und die Insel, die darauf mitwandert
    fn draw_both(&mut self, i: usize) {
        self.draw(i);
        self.draw_isle(i);
    }

    fn draw_edit(&mut self) {
        let Some(e) = self.edit.as_mut() else { return };
        let Some(layer) = e.layer.as_ref().filter(|_| e.configured && !e.frame_pending) else { return };
        let c = e.panel.render(layer.k());
        let size = (c.pm.width() as i32, c.pm.height() as i32);
        let s = layer.wl_surface();
        if e.panel.fx.moving {
            s.frame(&self.qh, s.clone());
            e.frame_pending = true;
        }
        layer.show(&mut self.pool, size, &c.into_argb(), None);
    }

    /// Zeiger über dem Vorrat
    fn edit_pointer(&mut self, i: usize, ev: &PointerEvent) {
        use bar_edit::Hit;
        let Some(e) = self.edit.as_mut() else { return };
        let (x, y) = ev.position;
        let at = hit_at(&e.panel.hits, x as f32, y as f32).map(|h| h.1);
        match ev.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                e.panel.fx.hover = at.filter(|_| e.drag.is_none());
                if let Some(Hit::Add(w)) = e.panel.fx.pressed {
                    let far = (x - e.pressed_at.0).hypot(y - e.pressed_at.1) > DRAG;
                    if e.drag.is_none() && far {
                        let key = e.fresh();
                        e.panel.full = false;
                        e.drag = Some(Drag {
                            widget: w,
                            key,
                            rest: e.cfg.clone(),
                            keys: e.keys.clone(),
                            home: None,
                            at: None,
                            x: 0.0,
                            grab: 0.0,
                        });
                    }
                    if e.drag.is_some() {
                        // Zwischen Tafel und Leiste gehört er schon zur Leiste
                        let over = y < 0.0;
                        e.panel.carried = Some((w, x as f32, if over { -999.0 } else { y as f32 }));
                        let bar_x = x + e.left as f64;
                        return self.carry(i, bar_x, over);
                    }
                }
            }
            PointerEventKind::Leave { .. } => e.panel.fx.hover = None,
            PointerEventKind::Press { button: BTN_LEFT, .. } => {
                e.panel.fx.pressed = at;
                e.pressed_at = ev.position;
            }
            PointerEventKind::Release { button: BTN_LEFT, .. } => {
                let pressed = e.panel.fx.pressed.take();
                if let Some((w, ..)) = e.panel.carried.take() {
                    e.panel.pop(w);
                    return self.drop_block(i);
                }
                match pressed.filter(|p| at == Some(*p)) {
                    Some(Hit::Done) => return self.end_edit(i),
                    Some(Hit::More) => {
                        self.end_edit(i);
                        nocta_shell::live::settings("Leiste");
                        return;
                    }
                    Some(Hit::Hide(on)) => {
                        let cfg = Config { autohide: on, ..self.cfg.clone() };
                        return self.apply(cfg);
                    }
                    Some(Hit::Add(w)) => {
                        // Ohne Ziehen: rechts an den Anfang, da verrutscht nur die Innenseite
                        let mut cfg = self.cfg.clone();
                        cfg.place(w, Section::Right, 0);
                        e.panel.pop(w);
                        let fits = self.fits(i, &cfg, 1);
                        if let Some(e) = self.edit.as_mut() {
                            e.panel.full = !fits;
                        }
                        if fits {
                            return self.insert(cfg, (Section::Right, 0), None);
                        }
                    }
                    None => {}
                }
            }
            _ => return,
        }
        self.draw_edit();
    }

    /// Hat die Leiste Platz für `cfg` mit `added` Bausteinen mehr als jetzt?
    fn fits(&self, i: usize, cfg: &Config, added: usize) -> bool {
        let m = self.bars[i].shown.as_ref().map(|(m, _)| m.clone()).unwrap_or_default();
        let w = self.bars[i].size.0 as i32;
        added == 0 || bar::missing(w, cfg, &m) <= bar::missing(w, &self.cfg, &m)
    }

    /// Neuen Baustein übernehmen; die anderen behalten ihre Nummern und gleiten zur Seite
    fn insert(&mut self, cfg: Config, (s, k): Place, key: Option<u32>) {
        if let Some(e) = &mut self.edit {
            let key = key.unwrap_or_else(|| e.fresh());
            e.keys[s as usize].insert(k, key);
            e.cfg = cfg.clone();
        }
        self.apply(cfg);
        if let Some(i) = self.edit.as_ref().and_then(|e| self.bars.iter().position(|b| b.output == e.output)) {
            self.draw_both(i);
        }
    }

    /// Baustein hängt am Zeiger bei `x` auf der Leiste (`over`) oder daneben
    fn carry(&mut self, i: usize, x: f64, over: bool) {
        let w = self.bars[i].size.0 as i32;
        let m = self.bars[i].shown.as_ref().map(|(m, _)| m.clone()).unwrap_or_default();
        let Some(e) = self.edit.as_mut() else { return };
        let Some(d) = e.drag.as_mut() else { return };
        d.x = x;
        d.at = over.then(|| bar::drop_at(w, &d.rest, &m, x as f32));
        if d.home.is_none() {
            // Aus dem Vorrat: mittig am Zeiger
            let half = e.slots.iter().find(|s| Some(s.place()) == d.at && s.widget == d.widget).map_or(0.0, |s| s.x1 - s.x0) / 2.0;
            d.grab = half as f64;
            self.draw_edit();
        }
        self.draw_both(i);
    }

    /// Loslassen: hier bleibt er, neben der Leiste geht es zurück
    fn drop_block(&mut self, i: usize) {
        let Some(e) = self.edit.as_mut() else { return };
        let Some(d) = e.drag.take() else { return };
        if let Some((s, k)) = d.at {
            let mut cfg = d.rest.clone();
            cfg.section_mut(s).insert(k, d.widget);
            let fits = self.fits(i, &cfg, usize::from(d.home.is_none()));
            if let Some(e) = self.edit.as_mut() {
                e.panel.full = !fits;
                if fits {
                    e.keys = d.keys;
                }
            }
            if fits {
                return self.insert(cfg, (s, k), Some(d.key));
            }
        }
        self.draw_edit();
        self.draw_both(i);
    }

    /// Zeiger auf der Leiste, während sie bearbeitet wird
    fn edit_bar(&mut self, i: usize, ev: &PointerEvent) {
        let (x, y) = ev.position;
        let Some(e) = self.edit.as_mut() else { return };
        let on_badge = e.slots.iter().find(|s| s.on_badge(x, y)).map(|s| s.place());
        match ev.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                if let Some((from, at, false)) = e.press {
                    if e.drag.is_none() && (x - from.0).hypot(y - from.1) > DRAG {
                        let grab = e.slots.iter().find(|s| s.place() == at).map_or(0.0, |s| from.0 - s.x0 as f64);
                        let (mut rest, mut keys) = (e.cfg.clone(), e.keys.clone());
                        if let Some(widget) = rest.take(at) {
                            let key = keys[at.0 as usize].remove(at.1);
                            e.drag = Some(Drag { widget, key, rest, keys, home: Some(at), at: Some(at), x, grab });
                            e.badge = None;
                            self.bars[i].hover.clear();
                        }
                    }
                }
                if self.edit.as_ref().is_some_and(|e| e.drag.is_some()) {
                    return self.carry(i, x, y < bar::height() as f64 + REACH);
                }
                if let Some(e) = self.edit.as_mut() {
                    e.badge = on_badge;
                }
                self.bars[i].pointer = Some(x);
                self.retarget_hover(i);
            }
            PointerEventKind::Leave { .. } => {
                e.badge = None;
                self.bars[i].pointer = None;
                self.retarget_hover(i);
            }
            PointerEventKind::Press { button: BTN_LEFT, .. } => {
                let block = bar::hit(&e.slots, x).map(|s| s.place());
                e.press = on_badge.map(|p| (ev.position, p, true)).or(block.map(|p| (ev.position, p, false)));
            }
            PointerEventKind::Release { button: BTN_LEFT, .. } => {
                let press = e.press.take();
                if e.drag.is_some() {
                    return self.drop_block(i);
                }
                if let Some((_, at, true)) = press.filter(|p| on_badge == Some(p.1)) {
                    let mut cfg = e.cfg.clone();
                    if cfg.take(at).is_some() {
                        e.keys[at.0 as usize].remove(at.1);
                        e.cfg = cfg.clone();
                        e.panel.full = false;
                        e.badge = None;
                        self.apply(cfg);
                        self.draw_both(i);
                    }
                }
            }
            _ => {}
        }
    }

    /// Nach dem Ausgleiten ist der Modus ganz vorbei
    fn finish_edit(&mut self, i: usize) {
        let over = |e: &Edit| e.layer.is_none() && !e.moving() && e.output == self.bars[i].output;
        if self.edit.as_ref().is_some_and(over) {
            self.edit = None;
        }
    }
}

/// Ist der Laptop umgeklappt (Tablet-Modus des Compositors)?
fn folded() -> bool {
    nocta_shell::ipc(&serde_json::json!({"cmd": "tablet"})).is_some_and(|v| v["touch"] == true && v["tablet_mode"] == true)
}

/// Ersatzsymbol für Items ohne lesbares Symbol: Anfangsbuchstabe in einem Kreis
fn tray_fallback(title: &str) -> Vec<u8> {
    let n = bar::TRAY_PX;
    let name = title.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into());
    nocta_shell::icons::fallback(&name, n).data().to_vec()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Einstellungen → Animationen: Bereich „Dock, Leiste, Starter und Kontrollzentrum“
    motion::set_area("shell");
    let conn = Connection::connect_to_env().map_err(|e| format!("keine Wayland-Verbindung: {e}"))?;
    let (globals, event_queue) = registry_queue_init(&conn)?;
    let qh: QueueHandle<Panel> = event_queue.handle();
    let compositor = CompositorState::bind(&globals, &qh).map_err(|_| "wl_compositor fehlt")?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|_| "wlr-layer-shell fehlt")?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| "wl_shm fehlt")?;

    let sheets = Sheets::bind(&globals, &qh);
    let pool = SlotPool::new((1920 * bar::height() * 4) as usize, &shm)?;
    let sys = Arc::new(Mutex::new(Sys::default()));
    // Statussymbole: Nocta ist Watcher auf dem Sitzungsbus (ohne Bus: kein Tray)
    let tray = nocta_shell::tray::Host::session().ok().map(Arc::new);
    spawn_sys(sys.clone(), tray.clone());
    nocta_shell::network::watch_portal();
    nocta_shell::wifi::keep_connected();
    let (tx, rx) = channel::channel();
    let wake = tx.clone();
    let mut live = Live::new(player::spawn(move || {
        let _ = wake.send(Msg::Wake);
    }));
    live.remember_calc("insel");
    let wake = tx.clone();
    live.spawn_slow(
        || {
            // Nur laden, was jemand sehen kann
            let (bar, isle) = (Config::load(), island::Config::load());
            let on = |p: Page| bar.find(Widget::Island).is_some() && isle.pages.contains(&p);
            (on(Page::Weather), on(Page::Agenda) || bar.find(Widget::Agenda).is_some())
        },
        move || {
            let _ = wake.send(Msg::Wake);
        },
    );
    listen(tx);
    let isle_cfg = island::Config::load();
    live.apply(&isle_cfg);
    let mut event_loop: EventLoop<Panel> = EventLoop::try_new()?;
    let mut panel = Panel {
        registry_state: RegistryState::new(&globals),
        seat_state: SeatState::new(&globals, &qh),
        pointer: None,
        keyboard: None,
        output_state: OutputState::new(&globals, &qh),
        compositor,
        layer_shell,
        shm,
        pool,
        sheets,
        qh: qh.clone(),
        handle: event_loop.handle(),
        bars: Vec::new(),
        cfg: Config::load(),
        cfg_mtime: cfg_mtime(),
        sys,
        menu: None,
        edit: None,
        tray,
        live,
        levels: Levels::default(),
        isle_cfg,
        isle_mtime: mtime(island::Config::path()),
        ticker: 0.0,
        ticker_at: None,
    };

    WaylandSource::new(conn, event_queue).insert(event_loop.handle()).map_err(|e| format!("Wayland-Quelle: {e}"))?;
    event_loop
        .handle()
        .insert_source(Timer::from_duration(Duration::from_millis(500)), |_, _, p: &mut Panel| {
            p.update();
            TimeoutAction::ToDuration(Duration::from_millis(500))
        })
        .map_err(|e| format!("Timer: {e}"))?;
    let timer_err = |e| format!("Timer: {e}");
    event_loop
        .handle()
        .insert_source(Timer::immediate(), |_, _, p: &mut Panel| TimeoutAction::ToDuration(p.pulse()))
        .map_err(|e| timer_err(e.to_string()))?;
    event_loop
        .handle()
        .insert_source(Timer::immediate(), |_, _, p: &mut Panel| TimeoutAction::ToDuration(p.step_ticker()))
        .map_err(|e| timer_err(e.to_string()))?;
    event_loop
        .handle()
        .insert_source(rx, |ev, _, p: &mut Panel| match ev {
            channel::Event::Msg(Msg::Wake) => {
                p.pulse();
            }
            channel::Event::Msg(Msg::Open(cmd)) => p.command(&cmd),
            channel::Event::Closed => {}
        })
        .map_err(|e| format!("Nachrichten: {e}"))?;
    // Ausgänge melden sich beim ersten Rundlauf über new_output
    loop {
        event_loop.dispatch(Duration::from_millis(1000), &mut panel)?;
    }
}

impl LayerShellHandler for Panel {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        if self.menu.as_ref().is_some_and(|m| m.layer == *layer) {
            self.close_menu();
            return;
        }
        if self.edit.as_ref().is_some_and(|e| e.layer.as_ref().is_some_and(|l| *l == *layer)) {
            match self.edit.as_ref().and_then(|e| self.bars.iter().position(|b| b.output == e.output)) {
                Some(i) => self.end_edit(i),
                None => self.edit = None,
            }
            return;
        }
        if let Some(b) = self.bars.iter_mut().find(|b| b.strip.as_ref().is_some_and(|s| *s == *layer)) {
            b.strip = None;
            return;
        }
        if let Some(b) = self.bars.iter_mut().find(|b| b.isle.as_ref().is_some_and(|s| s.layer == *layer)) {
            b.isle = None;
            return;
        }
        self.bars.retain(|b| b.layer != *layer);
    }

    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface, c: LayerSurfaceConfigure, _: u32) {
        if let Some(m) = self.menu.as_mut().filter(|m| m.layer == *layer) {
            m.layer.configured(c.new_size);
            m.configured = true;
            self.draw_menu();
            return;
        }
        if let Some(e) = self.edit.as_mut().filter(|e| e.layer.as_ref().is_some_and(|l| *l == *layer)) {
            if let Some(l) = &e.layer {
                l.configured(c.new_size);
            }
            e.configured = true;
            self.draw_edit();
            return;
        }
        if let Some(i) = self.bars.iter().position(|b| b.isle.as_ref().is_some_and(|s| s.layer == *layer)) {
            if let Some(s) = self.bars[i].isle.as_mut() {
                s.layer.configured(c.new_size);
                s.configured = true;
            }
            self.draw_isle(i);
            return;
        }
        if let Some(i) = self.bars.iter().position(|b| b.strip.as_ref().is_some_and(|s| *s == *layer)) {
            if let Some(s) = &self.bars[i].strip {
                s.configured(c.new_size);
            }
            self.draw_strip(i);
            return;
        }
        let Some(b) = self.bars.iter_mut().find(|b| b.layer == *layer) else { return };
        let (w, h) = b.layer.configured(c.new_size);
        let size = (w.max(1), h);
        let changed = size != b.size || !b.configured;
        b.size = size;
        b.configured = true;
        if changed {
            b.shown = None;
            self.update();
        }
    }
}

impl Zoomed for Panel {
    fn zoomed(&mut self, surface: &wl_surface::WlSurface, zoom: f64) {
        if let Some(m) = self.menu.as_ref().filter(|m| m.layer.wl_surface() == surface) {
            if m.layer.set_zoom(zoom) {
                self.draw_menu();
            }
            return;
        }
        if let Some(l) = self.edit.as_ref().and_then(|e| e.layer.as_ref()).filter(|l| l.wl_surface() == surface) {
            if l.set_zoom(zoom) {
                self.draw_edit();
            }
            return;
        }
        for i in 0..self.bars.len() {
            let b = &mut self.bars[i];
            if b.layer.wl_surface() == surface && b.layer.set_zoom(zoom) && b.configured {
                return self.draw(i);
            }
            if let Some(s) = b.isle.as_mut().filter(|s| s.layer.wl_surface() == surface && s.layer.set_zoom(zoom)) {
                s.island.forget_damage();
                return self.draw_isle(i);
            }
            if b.strip.as_ref().is_some_and(|s| s.wl_surface() == surface && s.set_zoom(zoom)) {
                return self.draw_strip(i);
            }
        }
    }
}
nocta_shell::delegate_sheets!(Panel);

impl CompositorHandler for Panel {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &wl_surface::WlSurface, factor: i32) {
        if self.sheets.fine() {
            return; // genauer über wp_fractional_scale_v1
        }
        self.zoomed(surface, factor.max(1) as f64);
    }
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &wl_surface::WlSurface, _: u32) {
        if let Some(m) = self.menu.as_mut().filter(|m| m.layer.wl_surface() == surface) {
            m.frame_pending = false;
            self.draw_menu();
            return;
        }
        if let Some(e) = self.edit.as_mut().filter(|e| e.layer.as_ref().is_some_and(|l| l.wl_surface() == surface)) {
            e.frame_pending = false;
            self.draw_edit();
            return;
        }
        if let Some(i) = self.bars.iter().position(|b| b.isle.as_ref().is_some_and(|s| s.layer.wl_surface() == surface)) {
            if let Some(s) = self.bars[i].isle.as_mut() {
                s.frame_pending = false;
            }
            self.draw_isle(i);
            return;
        }
        if let Some(i) = self.bars.iter().position(|b| b.layer.wl_surface() == surface) {
            self.bars[i].frame_pending = false;
            self.settle(i);
            if self.edit.as_ref().is_some_and(|e| e.output == self.bars[i].output) {
                self.finish_edit(i);
                if self.edit.as_ref().is_none_or(|e| e.moving() || e.drag.is_some()) {
                    self.draw_both(i);
                    return;
                }
            }
            // Den Lauftext treibt sein eigener Takt an
            if self.bars[i].hover.iter().any(|(_, a)| !a.done() || a.value() > 0.001) {
                self.draw(i);
            }
        }
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for Panel {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.add_bar(output);
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.edit.take_if(|e| e.output == output);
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
delegate_keyboard!(Panel);

impl KeyboardHandler for Panel {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
    }
    /// Tastatur weg (Klick in ein Fenster, Launcher): Insel zuklappen
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, surface: &wl_surface::WlSurface, _: u32) {
        if let Some(i) = self.bars.iter().position(|b| b.isle.as_ref().is_some_and(|s| s.layer.wl_surface() == surface)) {
            self.close_isle(i);
        }
    }
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, ev: KeyEvent) {
        self.isle_keys(ev);
    }
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: Modifiers, _: u32) {}
}

impl PointerHandler for Panel {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            // Menü
            if let Some(m) = self.menu.as_mut().filter(|m| m.layer.wl_surface() == &ev.surface) {
                let ev = &m.layer.pointer(ev);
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
            // Vorrat beim Bearbeiten
            if let Some((e, l)) =
                self.edit.as_ref().and_then(|e| Some((e, e.layer.as_ref()?))).filter(|(_, l)| l.wl_surface() == &ev.surface)
            {
                let ev = l.pointer(ev);
                if let Some(i) = self.bars.iter().position(|b| b.output == e.output) {
                    self.edit_pointer(i, &ev);
                }
                continue;
            }
            // Insel
            if let Some(i) = self.bars.iter().position(|b| b.isle.as_ref().is_some_and(|s| s.layer.wl_surface() == &ev.surface)) {
                self.isle_pointer(i, ev);
                continue;
            }
            // Streifen am Rand: klappt die versteckte Leiste aus
            if let Some(i) = self.bars.iter().position(|b| b.strip.as_ref().is_some_and(|s| s.wl_surface() == &ev.surface)) {
                match ev.kind {
                    PointerEventKind::Enter { .. } => self.bars[i].reveal.at_edge(true),
                    PointerEventKind::Leave { .. } => self.bars[i].reveal.at_edge(false),
                    _ => continue,
                }
                self.settle(i);
                continue;
            }
            // Leiste
            let Some(i) = self.bars.iter().position(|b| b.layer.wl_surface() == &ev.surface) else { continue };
            let ev = &self.bars[i].layer.pointer(ev);
            let x = ev.position.0;
            match ev.kind {
                PointerEventKind::Enter { .. } => self.over(i, true),
                PointerEventKind::Leave { .. } => self.over(i, false),
                _ => {}
            }
            if self.editing(i) {
                self.edit_bar(i, ev);
                continue;
            }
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
                    self.close_isle(i);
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
        if cap == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seat_state.get_keyboard(qh, &seat, None).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, _: Capability) {}
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}
