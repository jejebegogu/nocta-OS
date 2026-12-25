//! nocta-lock: Sperrbildschirm über ext-session-lock-v1. Der Compositor zeigt nach `locked`
//! nur noch diese Flächen; entsperrt wird ausschließlich nach erfolgreicher PAM-Prüfung
//! (Dienst `nocta-lock`). Stürzt der Client ab, bleibt die Sitzung laut Protokoll gesperrt.

use nocta_design::wallpaper::Choice;
use nocta_i18n::tr;
use nocta_shell::bar;
use nocta_shell::lock::{self, Mode, Status};
use nocta_shell::pam;
use smithay_client_toolkit::reexports::calloop::channel::{self, Event as ChannelEvent, Sender};
use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay_client_toolkit::reexports::calloop::EventLoop;
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface};
use smithay_client_toolkit::reexports::client::{Connection, QueueHandle};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_compositor, delegate_keyboard, delegate_output, delegate_pointer, delegate_registry, delegate_seat, delegate_session_lock,
    delegate_shm,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers},
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
        Capability, SeatHandler, SeatState,
    },
    session_lock::{SessionLock, SessionLockHandler, SessionLockState, SessionLockSurface, SessionLockSurfaceConfigure},
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use std::time::Duration;
use tiny_skia::Pixmap;

struct Surface {
    lock: SessionLockSurface,
    /// Hintergrund dieses Bildschirms (Einstellungen → Hintergrund)
    wallpaper: Choice,
    size: (u32, u32),
    bg: Option<Pixmap>,
}

struct Locker {
    conn: Connection,
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,
    compositor: CompositorState,
    shm: Shm,
    pool: SlotPool,
    _lock_state: SessionLockState,
    session: Option<SessionLock>,
    surfaces: Vec<Surface>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    /// Energieknopf unter dem Zeiger (unten rechts)
    power_hover: Option<usize>,
    user: String,
    password: String,
    status: Status,
    auth_tx: Sender<Result<(), pam::AuthError>>,
    exit: bool,
}

impl Locker {
    fn wipe(&mut self) {
        // Passwort im Speicher überschreiben, nicht nur freigeben
        unsafe { self.password.as_bytes_mut() }.fill(0);
        self.password.clear();
    }

    fn draw_all(&mut self) {
        let (time, date) = bar::clock(&chrono::Local::now());
        let typed = self.password.chars().count();
        for s in &mut self.surfaces {
            let (w, h) = s.size;
            if w == 0 || h == 0 {
                continue;
            }
            let bg = s.bg.get_or_insert_with(|| lock::background(w as i32, h as i32, &s.wallpaper));
            let px = lock::render(bg, &self.user, &time, &date, typed, &self.status, true, Mode::Unlock, self.power_hover);
            let (w, h) = (w as i32, h as i32);
            let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { continue };
            canvas[..px.len()].copy_from_slice(&px); // Slot ist auf 64 Byte aufgerundet
            let surf = s.lock.wl_surface();
            surf.damage_buffer(0, 0, w, h);
            if buffer.attach_to(surf).is_ok() {
                surf.commit();
            }
        }
    }

    fn submit(&mut self) {
        if self.status == Status::Checking || self.password.is_empty() {
            return;
        }
        self.status = Status::Checking;
        let (user, pw, tx) = (self.user.clone(), self.password.clone(), self.auth_tx.clone());
        self.wipe();
        std::thread::spawn(move || {
            let mut pw = pw;
            let r = pam::authenticate("nocta-lock", &user, &pw);
            unsafe { pw.as_bytes_mut() }.fill(0);
            let _ = tx.send(r);
        });
        self.draw_all();
    }

    fn auth_result(&mut self, r: Result<(), pam::AuthError>) {
        match r {
            Ok(()) => {
                nocta_shell::sounds::play("unlock");
                if let Some(s) = self.session.take() {
                    s.unlock();
                }
                let _ = self.conn.roundtrip();
                self.exit = true;
            }
            Err(e) => {
                nocta_shell::sounds::play("error");
                self.status = Status::Failed(match e {
                    pam::AuthError::Denied(_) => tr("Falsches Passwort").into(),
                    pam::AuthError::System(m) => {
                        eprintln!("nocta-lock: PAM: {m}");
                        tr("Anmeldedienst nicht verfügbar").into()
                    }
                });
                self.draw_all();
            }
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let user = pam::current_user().ok_or("aktueller Benutzer unbekannt")?;
    let conn = Connection::connect_to_env().map_err(|e| format!("keine Wayland-Verbindung: {e}"))?;
    let (globals, event_queue) = registry_queue_init(&conn)?;
    let qh: QueueHandle<Locker> = event_queue.handle();
    let mut event_loop: EventLoop<Locker> = EventLoop::try_new()?;
    let (auth_tx, auth_rx) = channel::channel();
    event_loop
        .handle()
        .insert_source(auth_rx, |ev, _, l: &mut Locker| {
            if let ChannelEvent::Msg(r) = ev {
                l.auth_result(r);
            }
        })
        .map_err(|e| format!("Kanal: {e}"))?;
    // Uhr: jede Sekunde prüfen, nur bei Minutenwechsel neu zeichnen
    let mut last = String::new();
    event_loop
        .handle()
        .insert_source(Timer::from_duration(Duration::from_secs(1)), move |_, _, l: &mut Locker| {
            let (t, _) = bar::clock(&chrono::Local::now());
            if t != last {
                last = t;
                l.draw_all();
            }
            TimeoutAction::ToDuration(Duration::from_secs(1))
        })
        .map_err(|e| format!("Timer: {e}"))?;

    let lock_state = SessionLockState::new(&globals, &qh);
    let session = lock_state.lock(&qh).map_err(|_| "ext-session-lock-v1 fehlt im Compositor")?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| "wl_shm fehlt")?;
    let mut l = Locker {
        conn: conn.clone(),
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        seat_state: SeatState::new(&globals, &qh),
        compositor: CompositorState::bind(&globals, &qh).map_err(|_| "wl_compositor fehlt")?,
        pool: SlotPool::new(1920 * 1080 * 4, &shm)?,
        shm,
        _lock_state: lock_state,
        session: Some(session),
        surfaces: Vec::new(),
        keyboard: None,
        pointer: None,
        power_hover: None,
        user,
        password: String::new(),
        status: Status::Idle,
        auth_tx,
        exit: false,
    };
    WaylandSource::new(conn, event_queue).insert(event_loop.handle()).map_err(|e| format!("Wayland-Quelle: {e}"))?;
    while !l.exit {
        event_loop.dispatch(Duration::from_millis(500), &mut l)?;
    }
    l.wipe();
    Ok(())
}

impl SessionLockHandler for Locker {
    fn locked(&mut self, _: &Connection, qh: &QueueHandle<Self>, session: SessionLock) {
        nocta_shell::sounds::play("lock");
        let setting = nocta_design::wallpaper::Setting::load();
        for output in self.output_state.outputs() {
            let name = self.output_state.info(&output).and_then(|i| i.name).unwrap_or_default();
            let wallpaper = setting.for_output(&name).clone();
            let surface = self.compositor.create_surface(qh);
            let lock = session.create_lock_surface(surface, &output, qh);
            self.surfaces.push(Surface { lock, wallpaper, size: (0, 0), bg: None });
        }
    }
    fn finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) {
        // Sperre abgelehnt (z. B. schon gesperrt) – nichts zu tun
        eprintln!("nocta-lock: Compositor hat die Sperre abgelehnt oder beendet");
        self.exit = true;
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: SessionLockSurface, cfg: SessionLockSurfaceConfigure, _: u32) {
        if let Some(s) = self.surfaces.iter_mut().find(|s| s.lock.wl_surface() == surface.wl_surface()) {
            if s.size != cfg.new_size {
                s.size = cfg.new_size;
                s.bg = None;
            }
        }
        self.draw_all();
    }
}

impl KeyboardHandler for Locker {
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
        if self.status == Status::Checking {
            return;
        }
        match ev.keysym {
            Keysym::Return | Keysym::KP_Enter => return self.submit(),
            Keysym::Escape => self.wipe(),
            Keysym::BackSpace => {
                self.password.pop();
            }
            _ => match ev.utf8.filter(|t| t.chars().all(|c| !c.is_control())) {
                Some(t) => self.password.push_str(&t),
                None => return,
            },
        }
        if matches!(self.status, Status::Failed(_)) {
            self.status = Status::Idle;
        }
        self.draw_all();
    }
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: Modifiers, _: u32) {}
}

impl PointerHandler for Locker {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            let (w, h) = self.surfaces.iter().find(|s| s.lock.wl_surface() == &ev.surface).map(|s| s.size).unwrap_or((0, 0));
            let hit = lock::power_hit(w as f32, h as f32, ev.position.0 as f32, ev.position.1 as f32);
            match ev.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } | PointerEventKind::Leave { .. } => {
                    let hit = if matches!(ev.kind, PointerEventKind::Leave { .. }) { None } else { hit };
                    if hit != self.power_hover {
                        self.power_hover = hit;
                        self.draw_all();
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

impl SeatHandler for Locker {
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

impl CompositorHandler for Locker {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for Locker {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl ShmHandler for Locker {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for Locker {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(Locker);
delegate_output!(Locker);
delegate_shm!(Locker);
delegate_seat!(Locker);
delegate_keyboard!(Locker);
delegate_pointer!(Locker);
delegate_session_lock!(Locker);
delegate_registry!(Locker);
