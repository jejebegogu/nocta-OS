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
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::term::{Config, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::{CursorShape, CursorStyle};
use alacritty_terminal::Term;
use nocta_terminal::font::Mono;
use nocta_terminal::keys::{encode_key, encode_text, Key, Mods};
use nocta_terminal::render::{self, Canvas};
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::calloop::channel::{channel, Event as ChannelEvent, Sender};
use smithay_client_toolkit::reexports::calloop::{EventLoop, LoopHandle};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface};
use smithay_client_toolkit::reexports::client::{Connection, QueueHandle};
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
    delegate_compositor, delegate_keyboard, delegate_output, delegate_pointer, delegate_registry, delegate_seat, delegate_shm,
    delegate_xdg_shell, delegate_xdg_window,
};
use std::sync::Arc;

/// Leitet Ereignisse des PTY-Threads in die Wayland-Ereignisschleife.
#[derive(Clone)]
struct Proxy(Sender<Event>);

impl EventListener for Proxy {
    fn send_event(&self, event: Event) {
        let _ = self.0.send(event);
    }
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
    term: Arc<FairMutex<Term<Proxy>>>,
    pty: EventLoopSender,
    mono: Mono,
    size: (usize, usize),
    grid: (usize, usize),
    configured: bool,
    focused: bool,
    dirty: bool,
    frame_pending: bool,
    /// Angefangene Bildlauf-Zeilen (Touchpad liefert Bruchteile)
    scroll_acc: f64,
    exit: bool,
}

impl App {
    fn resize(&mut self, w: usize, h: usize) {
        self.size = (w.max(1), h.max(1));
        let grid = render::grid_size(&self.mono, w, h);
        if grid != self.grid {
            self.grid = grid;
            self.term.lock().resize(TermSize::new(grid.0, grid.1));
            let _ = self.pty.send(Msg::Resize(WindowSize {
                num_lines: grid.1 as u16,
                num_cols: grid.0 as u16,
                cell_width: self.mono.cell_w as u16,
                cell_height: self.mono.cell_h as u16,
            }));
        }
        self.dirty = true;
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
        let (w, h) = self.size;
        let Ok((buffer, canvas)) = self.pool.create_buffer(w as i32, h as i32, (w * 4) as i32, wl_shm::Format::Argb8888) else {
            return;
        };
        {
            let term = self.term.lock();
            render::render(&term, &mut Canvas { data: &mut canvas[..w * h * 4], width: w, height: h }, &mut self.mono, self.focused);
        }
        let s = self.window.wl_surface();
        s.damage_buffer(0, 0, w as i32, h as i32);
        s.frame(qh, s.clone());
        self.frame_pending = true;
        if buffer.attach_to(s).is_ok() {
            self.window.commit();
        }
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

    fn key(&mut self, ev: KeyEvent, qh: &QueueHandle<App>) {
        let app_cursor = self.term.lock().mode().contains(TermMode::APP_CURSOR);
        // Verlauf blättern: Umschalt+Bild↑/↓
        if self.mods.shift && matches!(ev.keysym, Keysym::Page_Up | Keysym::Page_Down) {
            let lines = self.grid.1 as i32 - 1;
            let d = if ev.keysym == Keysym::Page_Up { lines } else { -lines };
            self.term.lock().scroll_display(Scroll::Delta(d));
            self.request_draw(qh);
            return;
        }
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
    let shell = match args.iter().position(|a| a == "-e") {
        Some(i) if i + 1 < args.len() => Some(tty::Shell::new(args[i + 1].clone(), args[i + 2..].to_vec())),
        _ => None, // alacritty_terminal nimmt $SHELL bzw. den Eintrag aus /etc/passwd
    };
    let mono = Mono::load(15.0).ok_or("keine Monospace-Schrift gefunden (JetBrains Mono oder DejaVu Sans Mono)")?;

    let conn = Connection::connect_to_env().map_err(|e| format!("keine Wayland-Verbindung: {e}"))?;
    let (globals, event_queue) = registry_queue_init(&conn)?;
    let qh: QueueHandle<App> = event_queue.handle();
    let mut event_loop: EventLoop<App> = EventLoop::try_new()?;
    WaylandSource::new(conn, event_queue).insert(event_loop.handle()).map_err(|e| format!("Wayland-Quelle: {e}"))?;

    let compositor = CompositorState::bind(&globals, &qh).map_err(|_| "wl_compositor fehlt")?;
    let xdg = XdgShell::bind(&globals, &qh).map_err(|_| "xdg_wm_base fehlt")?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| "wl_shm fehlt")?;
    let surface = compositor.create_surface(&qh);
    let window = xdg.create_window(surface, WindowDecorations::RequestServer, &qh);
    window.set_title("Terminal");
    window.set_app_id("nocta-terminal");
    window.set_min_size(Some((240, 120)));
    window.commit();

    // Terminal + PTY: Startgröße 90×26 Zellen, der Compositor darf anders konfigurieren
    let grid = (90usize, 26usize);
    let size = (2 * render::PAD_X + grid.0 * mono.cell_w, 2 * render::PAD_Y + grid.1 * mono.cell_h);
    let (tx, rx) = channel::<Event>();
    let proxy = Proxy(tx);
    let config = Config { default_cursor_style: CursorStyle { shape: CursorShape::Beam, blinking: false }, ..Config::default() };
    let term = Arc::new(FairMutex::new(Term::new(config, &TermSize::new(grid.0, grid.1), proxy.clone())));
    let mut env = std::collections::HashMap::new();
    env.insert("TERM".to_string(), "xterm-256color".to_string());
    env.insert("COLORTERM".to_string(), "truecolor".to_string());
    let options = tty::Options { shell, working_directory: std::env::var_os("HOME").map(Into::into), drain_on_exit: true, env };
    let ws =
        WindowSize { num_lines: grid.1 as u16, num_cols: grid.0 as u16, cell_width: mono.cell_w as u16, cell_height: mono.cell_h as u16 };
    let pty = tty::new(&options, ws, 0).map_err(|e| format!("PTY konnte nicht geöffnet werden: {e}"))?;
    let pty_loop = PtyLoop::new(term.clone(), proxy, pty, true, false)?;
    let pty_tx = pty_loop.channel();
    let _pty_thread = pty_loop.spawn();

    let qh2 = qh.clone();
    event_loop
        .handle()
        .insert_source(rx, move |ev, _, app: &mut App| {
            let ChannelEvent::Msg(ev) = ev else { return };
            match ev {
                Event::Wakeup => app.request_draw(&qh2),
                Event::Title(t) => app.window.set_title(t),
                Event::ResetTitle => app.window.set_title("Terminal"),
                Event::PtyWrite(s) => {
                    let _ = app.pty.send(Msg::Input(s.into_bytes().into()));
                }
                Event::TextAreaSizeRequest(f) => {
                    let s = f(WindowSize {
                        num_lines: app.grid.1 as u16,
                        num_cols: app.grid.0 as u16,
                        cell_width: app.mono.cell_w as u16,
                        cell_height: app.mono.cell_h as u16,
                    });
                    let _ = app.pty.send(Msg::Input(s.into_bytes().into()));
                }
                Event::ChildExit(_) | Event::Exit => app.exit = true,
                _ => {}
            }
        })
        .map_err(|e| format!("Kanal: {e}"))?;

    let mut app = App {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        seat_state: SeatState::new(&globals, &qh),
        pool: SlotPool::new(size.0 * size.1 * 4 * 2, &shm)?,
        shm,
        window,
        loop_handle: event_loop.handle(),
        keyboard: None,
        pointer: None,
        mods: Mods::default(),
        term,
        pty: pty_tx,
        mono,
        size,
        grid,
        configured: false,
        focused: true,
        dirty: true,
        frame_pending: false,
        scroll_acc: 0.0,
        exit: false,
    };
    while !app.exit {
        event_loop.dispatch(None, &mut app)?;
    }
    let _ = app.pty.send(Msg::Shutdown);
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
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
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
        self.request_draw(qh);
    }
    fn leave(&mut self, _: &Connection, qh: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32) {
        self.focused = false;
        self.request_draw(qh);
    }
    fn press_key(&mut self, _: &Connection, qh: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, ev: KeyEvent) {
        self.key(ev, qh);
    }
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, m: Modifiers, _: u32) {
        self.mods = Mods { shift: m.shift, alt: m.alt, ctrl: m.ctrl };
    }
}

impl PointerHandler for App {
    fn pointer_frame(&mut self, _: &Connection, qh: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            if let PointerEventKind::Axis { vertical, .. } = &ev.kind {
                // Mausrad: 3 Zeilen pro Raste; Touchpad: Pixel in Zeilen umrechnen
                let lines =
                    if vertical.discrete != 0 { -3.0 * vertical.discrete as f64 } else { -vertical.absolute / self.mono.cell_h as f64 };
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
                .get_keyboard_with_repeat(qh, &seat, None, self.loop_handle.clone(), Box::new(|app: &mut App, _, ev| app.repeat(ev)))
                .ok();
        }
        if cap == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seat_state.get_pointer(qh, &seat).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, _: Capability) {}
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl App {
    /// Tastenwiederholung: wie ein erneuter Druck, gezeichnet beim nächsten Wakeup des PTY
    fn repeat(&mut self, ev: KeyEvent) {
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
