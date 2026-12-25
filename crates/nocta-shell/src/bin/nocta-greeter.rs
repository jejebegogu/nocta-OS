//! nocta-greeter: Anmeldeoberfläche für greetd. Läuft als einziger Client eines eigenen
//! nocta-compositor (als Greeter-Benutzer), fragt Benutzer und Passwort ab und lässt greetd
//! anmelden – PAM macht greetd. Bei Erfolg beendet er den Compositor über IPC `quit`; danach
//! startet greetd die Sitzung (`nocta-session`, änderbar mit `--cmd "…"`).

use nocta_i18n::tr;
use nocta_shell::bar;
use nocta_shell::greetd::{self, LoginError};
use nocta_shell::lock::{self, Mode, Status};
use smithay_client_toolkit::reexports::calloop::channel::{self, Event as ChannelEvent, Sender};
use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay_client_toolkit::reexports::calloop::EventLoop;
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface};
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
use std::time::Duration;
use tiny_skia::Pixmap;

struct Greeter {
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,
    shm: Shm,
    pool: SlotPool,
    layer: LayerSurface,
    size: (u32, u32),
    bg: Option<Pixmap>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    /// Energieknopf unter dem Zeiger (unten rechts)
    power_hover: Option<usize>,
    /// Anmeldbare Benutzer; leer → Name wird eingetippt
    users: Vec<String>,
    current: usize,
    typed_user: String,
    name_done: bool,
    password: String,
    status: Status,
    sock: std::path::PathBuf,
    cmd: Vec<String>,
    auth_tx: Sender<Result<(), LoginError>>,
    exit: bool,
}

impl Greeter {
    fn user(&self) -> String {
        if self.users.is_empty() {
            self.typed_user.clone()
        } else {
            self.users[self.current].clone()
        }
    }

    fn entering_name(&self) -> bool {
        self.users.is_empty() && !self.name_done
    }

    fn wipe(&mut self) {
        unsafe { self.password.as_bytes_mut() }.fill(0);
        self.password.clear();
    }

    fn draw(&mut self) {
        let (w, h) = self.size;
        if w == 0 || h == 0 {
            return;
        }
        let (time, date) = bar::clock(&chrono::Local::now());
        let user = if self.entering_name() {
            if self.typed_user.is_empty() {
                tr("Benutzername").to_string()
            } else {
                format!("{}|", self.typed_user)
            }
        } else {
            self.user()
        };
        let bg = self.bg.get_or_insert_with(|| lock::background(w as i32, h as i32, &Default::default()));
        let mode = Mode::Login { can_switch: self.users.len() > 1 };
        let px = lock::render(bg, &user, &time, &date, self.password.chars().count(), &self.status, true, mode, self.power_hover);
        let (w, h) = (w as i32, h as i32);
        let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
        canvas[..px.len()].copy_from_slice(&px); // Slot ist auf 64 Byte aufgerundet
        let surf = self.layer.wl_surface();
        surf.damage_buffer(0, 0, w, h);
        if buffer.attach_to(surf).is_ok() {
            self.layer.commit();
        }
    }

    fn submit(&mut self) {
        if self.status == Status::Checking || self.password.is_empty() {
            return;
        }
        self.status = Status::Checking;
        let (user, pw, tx) = (self.user(), self.password.clone(), self.auth_tx.clone());
        let (sock, cmd) = (self.sock.clone(), self.cmd.clone());
        self.wipe();
        std::thread::spawn(move || {
            let mut pw = pw;
            let r = greetd::login(&sock, &user, &pw, &cmd);
            unsafe { pw.as_bytes_mut() }.fill(0);
            let _ = tx.send(r);
        });
        self.draw();
    }

    fn login_result(&mut self, r: Result<(), LoginError>) {
        match r {
            Ok(()) => {
                // greetd startet die Sitzung, sobald der Greeter-Compositor beendet ist
                if nocta_shell::ipc(&serde_json::json!({"cmd": "quit"})).is_none() {
                    eprintln!("nocta-greeter: Compositor-IPC nicht erreichbar (NOCTA_IPC)");
                }
                self.exit = true;
            }
            Err(e) => {
                self.status = Status::Failed(match e {
                    LoginError::Denied => tr("Falsches Passwort").into(),
                    LoginError::System(m) => {
                        eprintln!("nocta-greeter: {m}");
                        tr("Anmeldung nicht möglich").into()
                    }
                });
                if self.users.is_empty() {
                    self.name_done = false; // Name kann falsch gewesen sein
                }
                self.draw();
            }
        }
    }

    fn key(&mut self, ev: KeyEvent) {
        if self.status == Status::Checking {
            return;
        }
        let n = self.users.len();
        match ev.keysym {
            Keysym::Return | Keysym::KP_Enter if self.entering_name() => {
                if !self.typed_user.is_empty() {
                    self.name_done = true;
                }
            }
            Keysym::Return | Keysym::KP_Enter => return self.submit(),
            Keysym::Escape => {
                self.wipe();
                if self.users.is_empty() {
                    self.name_done = false;
                }
            }
            Keysym::Left if n > 1 => {
                self.current = (self.current + n - 1) % n;
                self.wipe();
            }
            Keysym::Right | Keysym::Tab if n > 1 => {
                self.current = (self.current + 1) % n;
                self.wipe();
            }
            Keysym::BackSpace if self.entering_name() => {
                self.typed_user.pop();
            }
            Keysym::BackSpace => {
                self.password.pop();
            }
            _ => match ev.utf8.filter(|t| t.chars().all(|c| !c.is_control())) {
                Some(t) if self.entering_name() => self.typed_user.push_str(&t),
                Some(t) => self.password.push_str(&t),
                None => return,
            },
        }
        if matches!(self.status, Status::Failed(_)) {
            self.status = Status::Idle;
        }
        self.draw();
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut cmd = vec!["nocta-session".to_string()];
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--cmd" => cmd = args.next().ok_or("--cmd braucht einen Befehl")?.split_whitespace().map(String::from).collect(),
            other => return Err(format!("unbekanntes Argument: {other}").into()),
        }
    }
    let sock = std::env::var_os("GREETD_SOCK").ok_or("GREETD_SOCK fehlt – nocta-greeter läuft nur unter greetd")?.into();
    let users = greetd::users(&std::fs::read_to_string("/etc/passwd").unwrap_or_default());
    let conn = Connection::connect_to_env().map_err(|e| format!("keine Wayland-Verbindung: {e}"))?;
    let (globals, event_queue) = registry_queue_init(&conn)?;
    let qh: QueueHandle<Greeter> = event_queue.handle();
    let mut event_loop: EventLoop<Greeter> = EventLoop::try_new()?;
    let (auth_tx, auth_rx) = channel::channel();
    event_loop
        .handle()
        .insert_source(auth_rx, |ev, _, g: &mut Greeter| {
            if let ChannelEvent::Msg(r) = ev {
                g.login_result(r);
            }
        })
        .map_err(|e| format!("Kanal: {e}"))?;
    let mut last = String::new();
    event_loop
        .handle()
        .insert_source(Timer::from_duration(Duration::from_secs(1)), move |_, _, g: &mut Greeter| {
            let (t, _) = bar::clock(&chrono::Local::now());
            if t != last {
                last = t;
                g.draw();
            }
            TimeoutAction::ToDuration(Duration::from_secs(1))
        })
        .map_err(|e| format!("Timer: {e}"))?;

    let compositor = CompositorState::bind(&globals, &qh).map_err(|_| "wl_compositor fehlt")?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|_| "wlr-layer-shell fehlt")?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| "wl_shm fehlt")?;
    let surface = compositor.create_surface(&qh);
    // Kein `nocta-*`-Namensraum: deckend, der Compositor legt kein Glas darunter
    let layer = layer_shell.create_layer_surface(&qh, surface, Layer::Overlay, Some("greeter"), None);
    layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
    layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
    layer.set_exclusive_zone(-1);
    layer.commit();
    let mut g = Greeter {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        seat_state: SeatState::new(&globals, &qh),
        pool: SlotPool::new(1920 * 1080 * 4, &shm)?,
        shm,
        layer,
        size: (0, 0),
        bg: None,
        keyboard: None,
        pointer: None,
        power_hover: None,
        users,
        current: 0,
        typed_user: String::new(),
        name_done: false,
        password: String::new(),
        status: Status::Idle,
        sock,
        cmd,
        auth_tx,
        exit: false,
    };
    WaylandSource::new(conn, event_queue).insert(event_loop.handle()).map_err(|e| format!("Wayland-Quelle: {e}"))?;
    while !g.exit {
        event_loop.dispatch(Duration::from_millis(500), &mut g)?;
    }
    g.wipe();
    Ok(())
}

impl LayerShellHandler for Greeter {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.exit = true;
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface, cfg: LayerSurfaceConfigure, _: u32) {
        if self.size != cfg.new_size {
            self.size = cfg.new_size;
            self.bg = None;
        }
        self.draw();
    }
}

impl KeyboardHandler for Greeter {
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
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32) {}
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, ev: KeyEvent) {
        self.key(ev);
    }
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: Modifiers, _: u32) {}
}

impl PointerHandler for Greeter {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            let (w, h) = self.size;
            let hit = lock::power_hit(w as f32, h as f32, ev.position.0 as f32, ev.position.1 as f32);
            match ev.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } | PointerEventKind::Leave { .. } => {
                    let hit = if matches!(ev.kind, PointerEventKind::Leave { .. }) { None } else { hit };
                    if hit != self.power_hover {
                        self.power_hover = hit;
                        self.draw();
                    }
                }
                PointerEventKind::Release { button: 0x110, .. } => {
                    if let Some(i) = hit {
                        if !nocta_shell::control::power(lock::POWER[i].1) {
                            eprintln!("nocta: {} fehlgeschlagen", lock::POWER[i].0);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

impl SeatHandler for Greeter {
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

impl CompositorHandler for Greeter {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for Greeter {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl ShmHandler for Greeter {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for Greeter {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(Greeter);
delegate_output!(Greeter);
delegate_shm!(Greeter);
delegate_seat!(Greeter);
delegate_keyboard!(Greeter);
delegate_pointer!(Greeter);
delegate_layer!(Greeter);
delegate_registry!(Greeter);
