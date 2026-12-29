//! nocta-terminal: Terminalfenster der Nocta-Sitzung (D-023).
//!
//!   nocta-terminal                 → Standard-Shell des Benutzers ($SHELL, sonst /bin/sh)
//!   nocta-terminal -e PROGRAMM …   → Programm statt Shell
//!
//! Glas, Titelleiste und Schatten zeichnet der Compositor (serverseitige Dekoration); hier
//! entsteht nur der Text. PTY, Parser, Raster und Scrollback liefert alacritty_terminal.

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop as PtyLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::Scroll;
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::term::{Config, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::{CursorShape, CursorStyle};
use alacritty_terminal::Term;
use nocta_design::terminal::{self as prefs, Prefs};
use nocta_terminal::font::{Mono, Ui};
use nocta_terminal::keys::{encode_key, encode_mouse, encode_text, step_names, Key, Mods, MouseButton};
use nocta_terminal::render::{self, Canvas};
use nocta_terminal::tabs::{Hit, TabBar, FOLDED_H, OPEN_H};
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState};
use smithay_client_toolkit::data_device_manager::data_device::{DataDevice, DataDeviceHandler};
use smithay_client_toolkit::data_device_manager::data_offer::{DataOfferHandler, DragOffer};
use smithay_client_toolkit::data_device_manager::data_source::{CopyPasteSource, DataSourceHandler};
use smithay_client_toolkit::data_device_manager::{DataDeviceManagerState, ReadPipe, WritePipe};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::primary_selection::device::{PrimarySelectionDevice, PrimarySelectionDeviceHandler};
use smithay_client_toolkit::primary_selection::selection::{PrimarySelectionSource, PrimarySelectionSourceHandler};
use smithay_client_toolkit::primary_selection::PrimarySelectionManagerState;
use smithay_client_toolkit::reexports::calloop::channel::{channel, Event as ChannelEvent, Sender};
use smithay_client_toolkit::reexports::calloop::PostAction;
use smithay_client_toolkit::reexports::calloop::{EventLoop, LoopHandle};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::protocol::{
    wl_data_device::WlDataDevice, wl_data_device_manager::DndAction, wl_data_source::WlDataSource, wl_keyboard, wl_output, wl_pointer,
    wl_seat, wl_shm, wl_surface,
};
use smithay_client_toolkit::reexports::client::{Connection, QueueHandle};
use smithay_client_toolkit::reexports::protocols::wp::primary_selection::zv1::client::{
    zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1, zwp_primary_selection_source_v1::ZwpPrimarySelectionSourceV1,
};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::registry_handlers;
use smithay_client_toolkit::seat::keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers};
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::xdg::window::{Window, WindowConfigure, WindowDecorations, WindowHandler};
use smithay_client_toolkit::shell::xdg::XdgShell;
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shm::slot::SlotPool;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{
    delegate_compositor, delegate_data_device, delegate_keyboard, delegate_output, delegate_pointer, delegate_primary_selection,
    delegate_registry, delegate_seat, delegate_shm, delegate_xdg_shell, delegate_xdg_window,
};
use std::cell::RefCell;
use std::io::{Read, Write};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

/// Leitet Ereignisse des PTY-Threads (mit Tab-Nummer) in die Wayland-Ereignisschleife.
#[derive(Clone)]
struct Proxy(u32, Sender<(u32, Event)>);

impl EventListener for Proxy {
    fn send_event(&self, event: Event) {
        let _ = self.1.send((self.0, event));
    }
}

/// Ein Tab: eigenes Terminal mit eigener Shell
struct Tab {
    id: u32,
    term: Arc<FairMutex<Term<Proxy>>>,
    pty: EventLoopSender,
    title: String,
}

/// Terminal + PTY starten (`shell`: None = Standard-Shell des Benutzers)
fn spawn_tab(id: u32, shell: Option<tty::Shell>, grid: (usize, usize), mono: &Mono, tx: &Sender<(u32, Event)>) -> Result<Tab, String> {
    let proxy = Proxy(id, tx.clone());
    let config = Config { default_cursor_style: CursorStyle { shape: CursorShape::Beam, blinking: false }, ..Config::default() };
    let term = Arc::new(FairMutex::new(Term::new(config, &TermSize::new(grid.0, grid.1), proxy.clone())));
    let mut env = std::collections::HashMap::new();
    env.insert("TERM".to_string(), "xterm-256color".to_string());
    env.insert("COLORTERM".to_string(), "truecolor".to_string());
    let options = tty::Options { shell, working_directory: std::env::var_os("HOME").map(Into::into), drain_on_exit: true, env };
    let ws =
        WindowSize { num_lines: grid.1 as u16, num_cols: grid.0 as u16, cell_width: mono.cell_w as u16, cell_height: mono.cell_h as u16 };
    let pty = tty::new(&options, ws, id as u64).map_err(|e| format!("PTY konnte nicht geöffnet werden: {e}"))?;
    let pty_loop = PtyLoop::new(term.clone(), proxy, pty, true, false).map_err(|e| format!("PTY-Schleife: {e}"))?;
    let pty_tx = pty_loop.channel();
    let _thread = pty_loop.spawn();
    Ok(Tab { id, term, pty: pty_tx, title: "Terminal".into() })
}

struct App {
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,
    shm: Shm,
    pool: SlotPool,
    window: Window,
    loop_handle: LoopHandle<'static, App>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    mods: Mods,
    /// Aktiver Tab (Kopien der Griffe aus `tabs[active]`)
    term: Arc<FairMutex<Term<Proxy>>>,
    pty: EventLoopSender,
    tabs: Vec<Tab>,
    active: usize,
    /// Ausklappbare Anzeige der Tabs oben im Fenster
    bar: TabBar,
    ui: Ui,
    /// Einstellungen → Terminal; beim Zurückkehren ins Fenster neu gelesen
    prefs: Prefs,
    logo: bool,
    next_id: u32,
    events: Sender<(u32, Event)>,
    mono: Mono,
    /// Schriftgröße in logischen Pixeln (Strg+Plus/Minus/0)
    font_px: f32,
    /// Puffer-Skalierung (HiDPI), vom Compositor über wl_surface gemeldet
    scale: usize,
    /// Logische Fenstergröße
    size: (usize, usize),
    grid: (usize, usize),
    configured: bool,
    focused: bool,
    dirty: bool,
    frame_pending: bool,
    /// Angefangene Bildlauf-Zeilen (Touchpad liefert Bruchteile)
    scroll_acc: f64,
    // Auswahl und Zwischenablage
    pointer_pos: (f64, f64),
    selecting: bool,
    last_click: Option<(Instant, Point, u8)>,
    serial: u32,
    /// Für Mausberichte an Programme: gedrückte Taste und zuletzt gemeldete Zelle
    mouse_btn: Option<MouseButton>,
    mouse_cell: Option<(usize, usize)>,
    ddm: DataDeviceManagerState,
    data_device: Option<DataDevice>,
    clip_source: Option<CopyPasteSource>,
    clip_text: String,
    psm: Option<PrimarySelectionManagerState>,
    primary_device: Option<PrimarySelectionDevice>,
    primary_source: Option<PrimarySelectionSource>,
    primary_text: String,
    exit: bool,
}

/// Textformate, die wir anbieten bzw. beim Einfügen bevorzugen
const MIME: [&str; 4] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING"];

/// Einstellungen → Terminal öffnen
fn open_settings() {
    match std::process::Command::new("nocta-settings").args(["--page", "Terminal"]).spawn() {
        // Auf das Ende warten, damit kein Zombie bleibt
        Ok(mut c) => drop(std::thread::spawn(move || c.wait())),
        Err(e) => eprintln!("nocta-terminal: nocta-settings: {e}"),
    }
}

/// Schriftgröße der Tab-Anzeige in Gerätepixeln
fn ui_px(scale: usize) -> f32 {
    (nocta_design::tokens().typography.size_caption as usize * scale) as f32
}

impl App {
    /// Tab-Anzeige ein- oder ausklappen; das Terminal bekommt sofort seine neue Größe
    fn set_bar_open(&mut self, open: bool, qh: &QueueHandle<App>) {
        self.bar.set_open(open);
        let (w, h) = self.size;
        self.resize(w, h);
        self.request_draw(qh);
    }

    fn resize(&mut self, w: usize, h: usize) {
        self.size = (w.max(1), h.max(1));
        self.bar.set_width(self.size.0);
        let grid = render::grid_size(&self.mono, w * self.scale, h.saturating_sub(self.bar.height()) * self.scale, self.scale);
        if grid != self.grid {
            self.grid = grid;
            for t in &self.tabs {
                t.term.lock().resize(TermSize::new(grid.0, grid.1));
                let _ = t.pty.send(Msg::Resize(WindowSize {
                    num_lines: grid.1 as u16,
                    num_cols: grid.0 as u16,
                    cell_width: self.mono.cell_w as u16,
                    cell_height: self.mono.cell_h as u16,
                }));
            }
        }
        self.dirty = true;
    }

    /// Neuen Tab mit der Standard-Shell öffnen und dorthin wechseln
    fn new_tab(&mut self, qh: &QueueHandle<App>) {
        let id = self.next_id;
        match spawn_tab(id, None, self.grid, &self.mono, &self.events) {
            Ok(t) => {
                self.next_id += 1;
                self.bar.push(id, &t.title);
                self.tabs.push(t);
                self.switch_tab(self.tabs.len() - 1, qh);
            }
            Err(e) => eprintln!("nocta-terminal: {e}"),
        }
    }

    fn switch_tab(&mut self, i: usize, qh: &QueueHandle<App>) {
        let Some(t) = self.tabs.get(i) else { return };
        self.active = i;
        self.term = t.term.clone();
        self.pty = t.pty.clone();
        self.window.set_title(t.title.clone());
        self.bar.set_active(t.id);
        self.selecting = false;
        self.request_draw(qh);
    }

    /// Tab schließen (Programm beendet oder Strg+Umschalt+W); letzter Tab beendet das Fenster
    fn close_tab(&mut self, id: u32, qh: &QueueHandle<App>) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else { return };
        let t = self.tabs.remove(i);
        self.bar.remove(id);
        let _ = t.pty.send(Msg::Shutdown);
        if self.tabs.is_empty() {
            self.exit = true;
            return;
        }
        let next = if i < self.active || self.active >= self.tabs.len() { self.active.saturating_sub(1) } else { self.active };
        self.switch_tab(next.min(self.tabs.len() - 1), qh);
    }

    /// Neu zeichnen, höchstens einmal pro Bild des Compositors.
    fn request_draw(&mut self, qh: &QueueHandle<App>) {
        self.dirty = true;
        if !self.frame_pending && self.configured {
            self.draw(qh);
        }
    }

    fn draw(&mut self, qh: &QueueHandle<App>) {
        if !self.dirty || !self.configured {
            return;
        }
        self.dirty = false;
        let (w, h) = (self.size.0 * self.scale, self.size.1 * self.scale);
        // Oben die Tab-Anzeige (Höhe im laufenden Bild), darunter das Terminal
        let bar = ((self.bar.shown_height() * self.scale as f32).round().max(0.0) as usize).min(h);
        let Ok((buffer, canvas)) = self.pool.create_buffer(w as i32, h as i32, (w * 4) as i32, wl_shm::Format::Argb8888) else {
            return;
        };
        {
            let pixels = &mut canvas[..w * h * 4];
            let (top, rest) = pixels.split_at_mut(bar * w * 4);
            top.fill(0);
            let term = self.term.lock();
            render::render(&term, &mut Canvas { data: rest, width: w, height: h - bar }, &mut self.mono, self.focused, self.scale);
            self.bar.draw(&mut Canvas { data: pixels, width: w, height: h }, &mut self.ui, self.scale);
        }
        let s = self.window.wl_surface();
        s.set_buffer_scale(self.scale as i32);
        s.damage_buffer(0, 0, w as i32, h as i32);
        s.frame(qh, s.clone());
        self.frame_pending = true;
        if buffer.attach_to(s).is_ok() {
            self.window.commit();
        }
        // Bewegung läuft noch: im nächsten Bild weiterzeichnen
        self.dirty = self.bar.animating();
    }

    fn send(&mut self, bytes: Vec<u8>, qh: &QueueHandle<App>) {
        if bytes.is_empty() {
            return;
        }
        // Tippen springt ans Ende des Verlaufs zurück
        self.term.lock().scroll_display(Scroll::Bottom);
        let _ = self.pty.send(Msg::Input(bytes.into()));
        self.request_draw(qh);
    }

    /// Schrift neu laden (Größe oder Skalierung geändert) und Raster anpassen.
    fn set_font(&mut self, px: f32, qh: &QueueHandle<App>) {
        let px = px.clamp(prefs::FONT_MIN, prefs::FONT_MAX);
        if let Some(m) = self.mono.resized(px * self.scale as f32) {
            self.font_px = px;
            self.ui.set_px(ui_px(self.scale));
            self.mono = m;
            self.grid = (0, 0); // erzwingt Resize ans PTY
            let (w, h) = self.size;
            self.resize(w, h);
            self.request_draw(qh);
        }
    }

    /// Sichtbare Rasterzelle unter einem logischen Punkt (für Mausberichte)
    fn view_cell(&self, (x, y): (f64, f64)) -> (usize, usize) {
        let s = self.scale as f64;
        let col = ((x * s - (render::PAD_X * self.scale) as f64) / self.mono.cell_w as f64).max(0.0) as usize;
        let y = y - self.bar.height() as f64;
        let row = ((y * s - (render::PAD_Y * self.scale) as f64) / self.mono.cell_h as f64).max(0.0) as usize;
        (col.min(self.grid.0.saturating_sub(1)), row.min(self.grid.1.saturating_sub(1)))
    }

    /// Mausbericht an das Programm senden (wenn es die Maus angefordert hat)
    fn report_mouse(&mut self, button: Option<MouseButton>, cell: (usize, usize), release: bool, motion: bool) {
        let sgr = self.term.lock().mode().contains(TermMode::SGR_MOUSE);
        if let Some(b) = encode_mouse(button, cell.0, cell.1, self.mods, release, motion, sgr) {
            let _ = self.pty.send(Msg::Input(b.into()));
        }
    }

    /// Aktion, die der Benutzer auf diese Taste gelegt hat
    fn bound_action(&self, ev: &KeyEvent) -> Option<&'static str> {
        let name = ev.keysym.name()?;
        step_names(name, self.mods, self.logo).iter().find_map(|s| self.prefs.action(s))
    }

    /// Führt eine Aktion aus; false heißt: Die Taste geht doch ans Programm.
    fn run_action(&mut self, action: &str, ev: &KeyEvent, qh: &QueueHandle<App>) -> bool {
        match action {
            "copy" => {
                // Schickt die Taste ein Steuerzeichen (Strg+C), gehört sie ohne Markierung dem Programm.
                // Nach dem Kopieren ist die Markierung weg, das nächste Strg+C bricht also ab.
                let control = !self.mods.shift && ev.utf8.as_ref().is_some_and(|t| t.chars().all(char::is_control));
                let copied = self.copy_clipboard(qh);
                if copied && control {
                    self.term.lock().selection = None;
                    self.request_draw(qh);
                }
                return copied || !control;
            }
            "paste" => self.paste(false),
            "new-tab" => self.new_tab(qh),
            "close-tab" => {
                let id = self.tabs[self.active].id;
                self.close_tab(id, qh);
            }
            "next-tab" | "prev-tab" => {
                // Mit nur einem Tab geht die Taste ans Programm
                let n = self.tabs.len();
                if n < 2 {
                    return false;
                }
                let i = if action == "prev-tab" { self.active + n - 1 } else { self.active + 1 } % n;
                self.switch_tab(i, qh);
            }
            "toggle-tabs" => self.set_bar_open(!self.bar.is_open(), qh),
            "bigger" => self.set_font(self.font_px + 1.0, qh),
            "smaller" => self.set_font(self.font_px - 1.0, qh),
            "reset-font" => self.set_font(self.prefs.font, qh),
            "scroll-up" | "scroll-down" => {
                let lines = self.grid.1 as i32 - 1;
                self.term.lock().scroll_display(Scroll::Delta(if action == "scroll-up" { lines } else { -lines }));
                self.request_draw(qh);
            }
            "settings" => open_settings(),
            _ => return false,
        }
        true
    }

    /// Geänderte Einstellungen übernehmen (offene Fenster behalten ihre Tab-Leiste, wie sie ist)
    fn reload_prefs(&mut self, qh: &QueueHandle<App>) {
        let new = prefs::load();
        let font = new.font;
        let changed = font != self.prefs.font;
        self.prefs = new;
        if changed {
            self.set_font(font, qh);
        }
    }

    fn key(&mut self, ev: KeyEvent, qh: &QueueHandle<App>) {
        let app_cursor = self.term.lock().mode().contains(TermMode::APP_CURSOR);
        let key = match ev.keysym {
            Keysym::Up => Some(Key::Up),
            Keysym::Down => Some(Key::Down),
            Keysym::Right => Some(Key::Right),
            Keysym::Left => Some(Key::Left),
            Keysym::Home => Some(Key::Home),
            Keysym::End => Some(Key::End),
            Keysym::Insert => Some(Key::Insert),
            Keysym::Delete => Some(Key::Delete),
            Keysym::Page_Up => Some(Key::PageUp),
            Keysym::Page_Down => Some(Key::PageDown),
            Keysym::BackSpace => Some(Key::Backspace),
            Keysym::Tab | Keysym::ISO_Left_Tab => Some(Key::Tab),
            Keysym::Return | Keysym::KP_Enter => Some(Key::Enter),
            Keysym::Escape => Some(Key::Escape),
            k if (Keysym::F1.raw()..=Keysym::F12.raw()).contains(&k.raw()) => Some(Key::F((k.raw() - Keysym::F1.raw() + 1) as u8)),
            _ => None,
        };
        let bytes = match key {
            Some(k) => encode_key(k, self.mods, app_cursor),
            None => ev.utf8.map(|t| encode_text(&t, self.mods)).unwrap_or_default(),
        };
        self.send(bytes, qh);
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // `--title T` (vor `-e`): fester Titel für das erste Tab, z. B. für Installer aus dem
    // App-Center („Steam installieren“, Dock-Zuordnung über den Titel)
    let fixed_title = args.iter().position(|a| a == "--title").and_then(|i| args.get(i + 1)).cloned();
    let fixed_title =
        fixed_title.filter(|_| args.iter().position(|a| a == "--title") < args.iter().position(|a| a == "-e").or(Some(usize::MAX)));
    let shell = match args.iter().position(|a| a == "-e") {
        Some(i) if i + 1 < args.len() => Some(tty::Shell::new(args[i + 1].clone(), args[i + 2..].to_vec())),
        _ => None, // alacritty_terminal nimmt $SHELL bzw. den Eintrag aus /etc/passwd
    };
    let prefs = prefs::load();
    if !prefs.aliases_added && shell.is_none() {
        // Einmalig und vor der ersten Shell, damit `..` und Co. gleich im ersten Fenster gehen
        if let Err(e) =
            std::process::Command::new("nocta-ctl").args(["terminal", "alias", "defaults"]).stdout(std::process::Stdio::null()).status()
        {
            eprintln!("nocta-terminal: nocta-ctl: {e}");
        }
    }
    let mono = Mono::load(prefs.font).ok_or("keine Monospace-Schrift gefunden (JetBrains Mono oder DejaVu Sans Mono)")?;

    let ui = Ui::load(ui_px(1)).ok_or("keine UI-Schrift gefunden (Inter oder DejaVu Sans)")?;
    // Bereich für Einstellungen → Animationen
    nocta_design::motion::set_area("apps");

    let conn = Connection::connect_to_env().map_err(|e| format!("keine Wayland-Verbindung: {e}"))?;
    let (globals, event_queue) = registry_queue_init(&conn)?;
    let qh: QueueHandle<App> = event_queue.handle();
    let mut event_loop: EventLoop<App> = EventLoop::try_new()?;
    WaylandSource::new(conn, event_queue).insert(event_loop.handle()).map_err(|e| format!("Wayland-Quelle: {e}"))?;

    let compositor = CompositorState::bind(&globals, &qh).map_err(|_| "wl_compositor fehlt")?;
    let xdg = XdgShell::bind(&globals, &qh).map_err(|_| "xdg_wm_base fehlt")?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| "wl_shm fehlt")?;
    // Zwischenablage anmelden, bevor es das Fenster gibt: Der Compositor nennt ihren Inhalt nur beim
    // Wechsel des Fokus. Danach angemeldet, ginge Einfügen in einem neuen Fenster nicht.
    let seat_state = SeatState::new(&globals, &qh);
    let ddm = DataDeviceManagerState::bind(&globals, &qh).map_err(|_| "wl_data_device_manager fehlt")?;
    let psm = PrimarySelectionManagerState::bind(&globals, &qh).ok();
    let seat = seat_state.seats().next();
    let data_device = seat.as_ref().map(|s| ddm.get_data_device(&qh, s));
    let primary_device = seat.as_ref().and_then(|s| psm.as_ref().map(|m| m.get_selection_device(&qh, s)));
    let surface = compositor.create_surface(&qh);
    let window = xdg.create_window(surface, WindowDecorations::RequestServer, &qh);
    window.set_title(fixed_title.clone().unwrap_or_else(|| "Terminal".into()));
    window.set_app_id("nocta-terminal");
    window.set_min_size(Some((240, 120)));
    window.commit();

    // Terminal + PTY: Startgröße 90×26 Zellen, der Compositor darf anders konfigurieren
    let font_px = prefs.font;
    let grid = (90usize, 26usize);
    let bar_h = if prefs.tabs_open { OPEN_H } else { FOLDED_H };
    let size = (2 * render::PAD_X + grid.0 * mono.cell_w, bar_h + 2 * render::PAD_Y + grid.1 * mono.cell_h);
    let (tx, rx) = channel::<(u32, Event)>();
    let mut first = spawn_tab(0, shell, grid, &mono, &tx)?;
    if let Some(t) = &fixed_title {
        first.title = t.clone();
    }
    let keep_first_title = fixed_title.is_some();

    let qh2 = qh.clone();
    event_loop
        .handle()
        .insert_source(rx, move |ev, _, app: &mut App| {
            let ChannelEvent::Msg((id, ev)) = ev else { return };
            let Some(ti) = app.tabs.iter().position(|t| t.id == id) else { return };
            let is_active = ti == app.active;
            match ev {
                Event::Wakeup if is_active => app.request_draw(&qh2),
                Event::Title(_) | Event::ResetTitle if keep_first_title && id == 0 => {}
                Event::Title(_) | Event::ResetTitle => {
                    let t = if let Event::Title(t) = ev { t } else { "Terminal".into() };
                    app.tabs[ti].title = t.clone();
                    app.bar.set_title(id, &t);
                    if is_active {
                        app.window.set_title(t);
                    }
                    app.request_draw(&qh2);
                }
                Event::PtyWrite(s) => {
                    let _ = app.tabs[ti].pty.send(Msg::Input(s.into_bytes().into()));
                }
                Event::TextAreaSizeRequest(f) => {
                    let s = f(WindowSize {
                        num_lines: app.grid.1 as u16,
                        num_cols: app.grid.0 as u16,
                        cell_width: app.mono.cell_w as u16,
                        cell_height: app.mono.cell_h as u16,
                    });
                    let _ = app.tabs[ti].pty.send(Msg::Input(s.into_bytes().into()));
                }
                Event::ChildExit(_) | Event::Exit => app.close_tab(id, &qh2),
                _ => {}
            }
        })
        .map_err(|e| format!("Kanal: {e}"))?;

    let mut app = App {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        seat_state,
        pool: SlotPool::new(size.0 * size.1 * 4 * 2, &shm)?,
        shm,
        window,
        loop_handle: event_loop.handle(),
        keyboard: None,
        pointer: None,
        mods: Mods::default(),
        term: first.term.clone(),
        pty: first.pty.clone(),
        tabs: vec![first],
        active: 0,
        bar: TabBar::new(0, "Terminal", size.0, prefs.tabs_open),
        ui,
        prefs,
        logo: false,
        next_id: 1,
        events: tx,
        mono,
        font_px,
        scale: 1,
        size,
        grid,
        configured: false,
        focused: true,
        dirty: true,
        frame_pending: false,
        scroll_acc: 0.0,
        pointer_pos: (0.0, 0.0),
        selecting: false,
        last_click: None,
        serial: 0,
        mouse_btn: None,
        mouse_cell: None,
        ddm,
        data_device,
        clip_source: None,
        clip_text: String::new(),
        psm,
        primary_device,
        primary_source: None,
        primary_text: String::new(),
        exit: false,
    };
    while !app.exit {
        event_loop.dispatch(None, &mut app)?;
    }
    for t in &app.tabs {
        let _ = t.pty.send(Msg::Shutdown);
    }
    Ok(())
}

impl WindowHandler for App {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {
        self.exit = true;
    }
    fn configure(&mut self, _: &Connection, qh: &QueueHandle<Self>, _: &Window, c: WindowConfigure, _: u32) {
        let (w, h) = match c.new_size {
            (Some(w), Some(h)) => (w.get() as usize, h.get() as usize),
            _ => self.size,
        };
        self.focused = c.is_activated();
        self.configured = true;
        self.resize(w, h);
        self.frame_pending = false;
        self.draw(qh);
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, qh: &QueueHandle<Self>, _: &wl_surface::WlSurface, factor: i32) {
        // HiDPI: in voller Auflösung zeichnen, Schrift in Gerätepixeln neu rastern
        let scale = factor.clamp(1, 4) as usize;
        if scale != self.scale {
            self.scale = scale;
            self.set_font(self.font_px, qh);
        }
    }
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, qh: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        self.frame_pending = false;
        self.draw(qh);
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl KeyboardHandler for App {
    fn enter(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
        self.focused = true;
        self.reload_prefs(qh);
        self.request_draw(qh);
    }
    fn leave(&mut self, _: &Connection, qh: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32) {
        self.focused = false;
        self.request_draw(qh);
    }
    fn press_key(&mut self, _: &Connection, qh: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, serial: u32, ev: KeyEvent) {
        self.serial = serial;
        if let Some(a) = self.bound_action(&ev) {
            if self.run_action(a, &ev, qh) {
                return;
            }
        }
        if self.mods.shift && ev.keysym == Keysym::Insert {
            return self.paste(true);
        }
        self.key(ev, qh);
    }
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, m: Modifiers, _: u32) {
        self.mods = Mods { shift: m.shift, alt: m.alt, ctrl: m.ctrl };
        self.logo = m.logo;
    }
}

impl PointerHandler for App {
    fn pointer_frame(&mut self, _: &Connection, qh: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            // Tab-Anzeige oben. Ein Ziehen, das im Terminal begann, bleibt beim Terminal.
            let free = !self.selecting && self.mouse_btn.is_none();
            let left = matches!(ev.kind, PointerEventKind::Leave { .. });
            let hit = if free && !left { self.bar.hit(ev.position.0, ev.position.1) } else { None };
            if self.bar.set_hover(hit) {
                self.request_draw(qh);
            }
            if free && !left && (hit.is_some() || ev.position.1 < self.bar.height() as f64) {
                match (&ev.kind, hit) {
                    (PointerEventKind::Press { button: 0x112, .. }, Some(Hit::Tab(id) | Hit::Close(id))) => self.close_tab(id, qh),
                    (PointerEventKind::Press { button: 0x110, .. }, Some(hit)) => match hit {
                        Hit::Toggle => self.set_bar_open(!self.bar.is_open(), qh),
                        Hit::New => self.new_tab(qh),
                        Hit::Settings => open_settings(),
                        Hit::Close(id) => self.close_tab(id, qh),
                        Hit::Tab(id) => {
                            if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
                                self.switch_tab(i, qh);
                            }
                        }
                    },
                    _ => {}
                }
                continue;
            }
            // Programme mit Mausmodus (htop, mc …) bekommen die Maus; Umschalt hält die eigene Auswahl
            let mode = *self.term.lock().mode();
            if mode.intersects(TermMode::MOUSE_MODE) && !self.mods.shift {
                self.pointer_pos = ev.position;
                let cell = self.view_cell(ev.position);
                let btn = |b: u32| match b {
                    0x110 => Some(MouseButton::Left),
                    0x111 => Some(MouseButton::Right),
                    0x112 => Some(MouseButton::Middle),
                    _ => None,
                };
                match ev.kind {
                    PointerEventKind::Press { button, .. } => {
                        if let Some(b) = btn(button) {
                            self.mouse_btn = Some(b);
                            self.mouse_cell = Some(cell);
                            self.report_mouse(Some(b), cell, false, false);
                        }
                    }
                    PointerEventKind::Release { button, .. } => {
                        if let Some(b) = btn(button) {
                            self.mouse_btn = None;
                            self.report_mouse(Some(b), cell, true, false);
                        }
                    }
                    PointerEventKind::Motion { .. } if self.mouse_cell != Some(cell) => {
                        self.mouse_cell = Some(cell);
                        let pressed = self.mouse_btn;
                        if mode.contains(TermMode::MOUSE_MOTION) || (mode.contains(TermMode::MOUSE_DRAG) && pressed.is_some()) {
                            self.report_mouse(pressed, cell, false, true);
                        }
                    }
                    PointerEventKind::Axis { vertical, .. } => {
                        let lines = if vertical.discrete != 0 {
                            -vertical.discrete as f64
                        } else {
                            -vertical.absolute / (self.mono.cell_h as f64 / self.scale as f64)
                        };
                        self.scroll_acc += lines;
                        let whole = self.scroll_acc.trunc() as i32;
                        self.scroll_acc -= whole as f64;
                        let b = if whole > 0 { MouseButton::WheelUp } else { MouseButton::WheelDown };
                        for _ in 0..whole.abs() {
                            self.report_mouse(Some(b), cell, false, false);
                        }
                    }
                    _ => {}
                }
                continue;
            }
            match ev.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    self.pointer_pos = ev.position;
                    if self.selecting {
                        let (p, side) = self.cell_at(ev.position);
                        if let Some(sel) = self.term.lock().selection.as_mut() {
                            sel.update(p, side);
                        }
                        self.request_draw(qh);
                    }
                }
                PointerEventKind::Press { button: 0x110, serial, .. } => {
                    self.serial = serial;
                    let (p, side) = self.cell_at(ev.position);
                    // Doppel-/Dreifachklick: Wort bzw. Zeile
                    let n = match self.last_click {
                        Some((t, lp, n)) if t.elapsed().as_millis() < 400 && lp == p => n % 3 + 1,
                        _ => 1,
                    };
                    self.last_click = Some((Instant::now(), p, n));
                    let ty = match n {
                        2 => SelectionType::Semantic,
                        3 => SelectionType::Lines,
                        _ => SelectionType::Simple,
                    };
                    self.term.lock().selection = Some(Selection::new(ty, p, side));
                    self.selecting = true;
                    self.request_draw(qh);
                }
                PointerEventKind::Release { button: 0x110, .. } => {
                    self.selecting = false;
                    let text = {
                        let mut t = self.term.lock();
                        // Einfacher Klick ohne Ziehen: keine Auswahl stehen lassen
                        if t.selection.as_ref().is_some_and(|s| s.is_empty()) {
                            t.selection = None;
                        }
                        t.selection_to_string()
                    };
                    if let Some(text) = text.filter(|t| !t.is_empty()) {
                        self.set_primary(text, qh);
                    }
                    self.request_draw(qh);
                }
                PointerEventKind::Press { button: 0x112, serial, .. } => {
                    self.serial = serial;
                    self.paste(true);
                }
                _ => {}
            }
            if let PointerEventKind::Axis { vertical, .. } = &ev.kind {
                // Mausrad: 3 Zeilen pro Raste; Touchpad: Pixel in Zeilen umrechnen
                let lines = if vertical.discrete != 0 {
                    -3.0 * vertical.discrete as f64
                } else {
                    -vertical.absolute / (self.mono.cell_h as f64 / self.scale as f64)
                };
                self.scroll_acc += lines;
                let whole = self.scroll_acc.trunc() as i32;
                if whole == 0 {
                    continue;
                }
                self.scroll_acc -= whole as f64;
                let mode = *self.term.lock().mode();
                if mode.contains(TermMode::ALT_SCREEN) && mode.contains(TermMode::ALTERNATE_SCROLL) {
                    // Vollbildprogramme (less, man, vim) bekommen Pfeiltasten statt Verlauf
                    let k = if whole > 0 { Key::Up } else { Key::Down };
                    let bytes: Vec<u8> =
                        (0..whole.abs()).flat_map(|_| encode_key(k, Mods::default(), mode.contains(TermMode::APP_CURSOR))).collect();
                    let _ = self.pty.send(Msg::Input(bytes.into()));
                } else {
                    self.term.lock().scroll_display(Scroll::Delta(whole));
                    self.request_draw(qh);
                }
            }
        }
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Keyboard && self.keyboard.is_none() {
            // Tastenwiederholung über die calloop-Schleife
            self.keyboard = self
                .seat_state
                .get_keyboard_with_repeat(qh, &seat, None, self.loop_handle.clone(), {
                    let qh = qh.clone();
                    Box::new(move |app: &mut App, _, ev| app.repeat(ev, &qh))
                })
                .ok();
        }
        if cap == Capability::Keyboard && self.data_device.is_none() {
            self.data_device = Some(self.ddm.get_data_device(qh, &seat));
            self.primary_device = self.psm.as_ref().map(|m| m.get_selection_device(qh, &seat));
        }
        if cap == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seat_state.get_pointer(qh, &seat).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, _: Capability) {}
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl App {
    /// Zelle unter einem Fensterpunkt (für die Auswahl), samt Zellhälfte
    fn cell_at(&self, (x, y): (f64, f64)) -> (Point, Side) {
        let (cw, ch) = (self.mono.cell_w as f64, self.mono.cell_h as f64);
        let s = self.scale as f64;
        let fx = ((x * s - (render::PAD_X * self.scale) as f64) / cw).max(0.0);
        let fy = (((y - self.bar.height() as f64) * s - (render::PAD_Y * self.scale) as f64) / ch).max(0.0);
        let col = (fx as usize).min(self.grid.0.saturating_sub(1));
        let row = (fy as usize).min(self.grid.1.saturating_sub(1));
        let offset = self.term.lock().grid().display_offset();
        let side = if fx.fract() < 0.5 { Side::Left } else { Side::Right };
        (Point::new(Line(row as i32 - offset as i32), Column(col)), side)
    }

    /// Markierten Text in die Zwischenablage; false, wenn nichts markiert ist
    fn copy_clipboard(&mut self, qh: &QueueHandle<App>) -> bool {
        let Some(text) = self.term.lock().selection_to_string().filter(|t| !t.is_empty()) else { return false };
        let Some(dev) = self.data_device.as_ref() else { return false };
        let src = self.ddm.create_copy_paste_source(qh, MIME);
        src.set_selection(dev, self.serial);
        self.clip_text = text;
        self.clip_source = Some(src);
        true
    }

    fn set_primary(&mut self, text: String, qh: &QueueHandle<App>) {
        let (Some(m), Some(dev)) = (self.psm.as_ref(), self.primary_device.as_ref()) else { return };
        let src = m.create_selection_source(qh, MIME);
        src.set_selection(dev, self.serial);
        self.primary_text = text;
        self.primary_source = Some(src);
    }

    /// Einfügen aus der Zwischenablage (`primary`: Auswahl-Puffer der mittleren Maustaste)
    fn paste(&mut self, primary: bool) {
        let pipe: Option<ReadPipe> = if primary {
            self.primary_device.as_ref().and_then(|d| d.data().selection_offer()).and_then(|o| {
                let mime = o.with_mime_types(|m| MIME.iter().find(|x| m.iter().any(|y| y == *x)).map(|x| x.to_string()))?;
                o.receive(mime).ok()
            })
        } else {
            self.data_device.as_ref().and_then(|d| d.data().selection_offer()).and_then(|o| {
                let mime = o.with_mime_types(|m| MIME.iter().find(|x| m.iter().any(|y| y == *x)).map(|x| x.to_string()))?;
                o.receive(mime).ok()
            })
        };
        let Some(pipe) = pipe else { return };
        // Asynchron lesen: Die Quelle kann dieses Fenster selbst sein und antwortet erst in
        // derselben Ereignisschleife.
        let buf = Rc::new(RefCell::new(Vec::new()));
        let _ = self.loop_handle.insert_source(pipe, move |_, file, app: &mut App| {
            let mut chunk = [0u8; 8192];
            match (&**file).read(&mut chunk) {
                Ok(0) => {
                    let text = String::from_utf8_lossy(&buf.borrow()).into_owned();
                    app.paste_text(&text);
                    PostAction::Remove
                }
                Ok(n) => {
                    buf.borrow_mut().extend_from_slice(&chunk[..n]);
                    PostAction::Continue
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted || e.kind() == std::io::ErrorKind::WouldBlock => PostAction::Continue,
                Err(_) => PostAction::Remove,
            }
        });
    }

    fn paste_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let bracketed = self.term.lock().mode().contains(TermMode::BRACKETED_PASTE);
        let bytes = nocta_terminal::keys::paste_bytes(text, bracketed);
        self.term.lock().scroll_display(Scroll::Bottom);
        let _ = self.pty.send(Msg::Input(bytes.into()));
    }

    /// Tastenwiederholung: wie ein erneuter Druck, gezeichnet beim nächsten Wakeup des PTY
    fn repeat(&mut self, ev: KeyEvent, qh: &QueueHandle<App>) {
        if let Some(a) = self.bound_action(&ev) {
            // Gehalten wiederholt sich nur, was in Schritten geht; Kopieren oder Schließen nicht.
            // Auch ans Programm geht nichts: Gehaltenes Strg+C soll nach dem Kopieren nicht abbrechen.
            if matches!(a, "bigger" | "smaller" | "scroll-up" | "scroll-down") {
                self.run_action(a, &ev, qh);
            }
            if a != "next-tab" && a != "prev-tab" || self.tabs.len() > 1 {
                return;
            }
        }
        let app_cursor = self.term.lock().mode().contains(TermMode::APP_CURSOR);
        let key = match ev.keysym {
            Keysym::Up => Some(Key::Up),
            Keysym::Down => Some(Key::Down),
            Keysym::Right => Some(Key::Right),
            Keysym::Left => Some(Key::Left),
            Keysym::BackSpace => Some(Key::Backspace),
            Keysym::Delete => Some(Key::Delete),
            Keysym::Return | Keysym::KP_Enter => Some(Key::Enter),
            _ => None,
        };
        let bytes = match key {
            Some(k) => encode_key(k, self.mods, app_cursor),
            None => ev.utf8.map(|t| encode_text(&t, self.mods)).unwrap_or_default(),
        };
        if !bytes.is_empty() {
            self.term.lock().scroll_display(Scroll::Bottom);
            let _ = self.pty.send(Msg::Input(bytes.into()));
        }
    }
}

impl DataDeviceHandler for App {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, _: f64, _: f64, _: &wl_surface::WlSurface) {}
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}
    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, _: f64, _: f64) {}
    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}
    fn drop_performed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}
}

impl DataOfferHandler for App {
    fn source_actions(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &mut DragOffer, _: DndAction) {}
    fn selected_action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &mut DragOffer, _: DndAction) {}
}

impl DataSourceHandler for App {
    fn accept_mime(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: Option<String>) {}
    fn send_request(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: String, mut fd: WritePipe) {
        let _ = fd.write_all(self.clip_text.as_bytes());
    }
    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {
        self.clip_source = None; // jemand anderes hat kopiert
    }
    fn dnd_dropped(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}
    fn dnd_finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}
    fn action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: DndAction) {}
}

impl PrimarySelectionDeviceHandler for App {
    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &ZwpPrimarySelectionDeviceV1) {}
}

impl PrimarySelectionSourceHandler for App {
    fn send_request(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &ZwpPrimarySelectionSourceV1, _: String, mut fd: WritePipe) {
        let _ = fd.write_all(self.primary_text.as_bytes());
    }
    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &ZwpPrimarySelectionSourceV1) {
        self.primary_source = None;
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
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

delegate_compositor!(App);
delegate_output!(App);
delegate_shm!(App);
delegate_seat!(App);
delegate_keyboard!(App);
delegate_pointer!(App);
delegate_xdg_shell!(App);
delegate_xdg_window!(App);
delegate_registry!(App);
delegate_data_device!(App);
delegate_primary_selection!(App);
