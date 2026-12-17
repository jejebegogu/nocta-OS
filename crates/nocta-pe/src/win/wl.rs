//! Wayland-Anbindung für user32 (W6): jedes sichtbare Top-Level-Fenster eines Windows-Programms
//! ist ein xdg_toplevel mit Server-Dekoration (Nocta-Chrom). Die Handler hier sammeln nur
//! Ereignisse; user32 übersetzt sie in Windows-Nachrichten.

use smithay_client_toolkit::reexports::client::{
    globals::registry_queue_init,
    protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
    Connection, EventQueue, Proxy, QueueHandle,
};
use smithay_client_toolkit::reexports::protocols::xdg::shell::client::xdg_surface as xdg_surface_proto;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_compositor, delegate_keyboard, delegate_output, delegate_pointer, delegate_registry, delegate_seat, delegate_shm,
    delegate_xdg_popup, delegate_xdg_shell, delegate_xdg_window,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers},
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        xdg::{
            popup::{Popup, PopupConfigure, PopupHandler},
            window::{Window, WindowConfigure, WindowDecorations, WindowHandler},
            XdgPositioner, XdgShell,
        },
        WaylandSurface,
    },
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use std::os::fd::AsRawFd;
use std::time::Duration;

/// Ereignis aus Wayland, adressiert über die Surface-ID.
#[derive(Debug, Clone)]
pub enum Event {
    Configure {
        surface: u32,
        width: u32,
        height: u32,
    },
    Close {
        surface: u32,
    },
    PointerEnter {
        surface: u32,
        x: f64,
        y: f64,
    },
    PointerLeave {
        surface: u32,
    },
    PointerMotion {
        surface: u32,
        x: f64,
        y: f64,
    },
    Button {
        surface: u32,
        x: f64,
        y: f64,
        button: u32,
        pressed: bool,
    },
    Wheel {
        surface: u32,
        x: f64,
        y: f64,
        delta: f64,
    },
    KeyboardEnter {
        surface: u32,
    },
    KeyboardLeave {
        surface: u32,
    },
    Key {
        surface: u32,
        raw: u32,
        keysym: u32,
        text: Option<String>,
        pressed: bool,
        time: u32,
    },
    Modifiers {
        shift: bool,
        ctrl: bool,
        alt: bool,
    },
    /// Popup darf jetzt Inhalt zeigen
    PopupConfigure {
        surface: u32,
    },
    /// Compositor hat das Popup geschlossen (Klick außerhalb)
    PopupDone {
        surface: u32,
    },
}

/// Lage eines Popups relativ zu seinem Elternteil
#[derive(Clone, Copy, Debug)]
pub enum PopupPlace {
    /// unter einem Rechteck (Menüleiste), nach rechts unten
    Below(i32, i32, i32, i32),
    /// rechts neben einem Rechteck (Untermenü), bei Platzmangel gespiegelt
    Beside(i32, i32, i32, i32),
    /// an einem Punkt (Kontextmenü)
    At(i32, i32),
}

pub struct State {
    registry: RegistryState,
    seat_state: SeatState,
    output_state: OutputState,
    shm: Shm,
    pub pool: Option<SlotPool>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    keyboard_surface: u32,
    pub events: Vec<Event>,
    seat: Option<wl_seat::WlSeat>,
    /// Serial der letzten Eingabe (für Popup-Grabs)
    last_serial: u32,
}

pub struct Wl {
    pub conn: Connection,
    pub queue: EventQueue<State>,
    pub qh: QueueHandle<State>,
    pub state: State,
    compositor: CompositorState,
    xdg: XdgShell,
}

pub fn surface_id(s: &wl_surface::WlSurface) -> u32 {
    s.id().protocol_id()
}

impl Wl {
    pub fn connect() -> Result<Wl, String> {
        let conn = Connection::connect_to_env().map_err(|e| format!("keine Wayland-Verbindung ({e}); läuft eine Nocta-Sitzung?"))?;
        let (globals, queue) = registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
        let qh = queue.handle();
        let compositor = CompositorState::bind(&globals, &qh).map_err(|e| format!("wl_compositor: {e}"))?;
        let xdg = XdgShell::bind(&globals, &qh).map_err(|e| format!("xdg_wm_base: {e}"))?;
        let shm = Shm::bind(&globals, &qh).map_err(|e| format!("wl_shm: {e}"))?;
        let state = State {
            registry: RegistryState::new(&globals),
            seat_state: SeatState::new(&globals, &qh),
            output_state: OutputState::new(&globals, &qh),
            shm,
            pool: None,
            pointer: None,
            keyboard: None,
            keyboard_surface: 0,
            events: Vec::new(),
            seat: None,
            last_serial: 0,
        };
        let mut wl = Wl { conn, queue, qh, state, compositor, xdg };
        // Sitze/Ausgaben kennenlernen
        wl.queue.roundtrip(&mut wl.state).map_err(|e| e.to_string())?;
        Ok(wl)
    }

    pub fn create_window(&mut self, title: &str, app_id: &str, min: (u32, u32)) -> Window {
        let surface = self.compositor.create_surface(&self.qh);
        let w = self.xdg.create_window(surface, WindowDecorations::RequestServer, &self.qh);
        w.set_title(title);
        w.set_app_id(app_id);
        w.set_min_size(Some(min));
        w.commit();
        w
    }

    /// Popup (Menü) unter `parent` anlegen; Grab mit der letzten Eingabe, damit ein Klick
    /// außerhalb es schließt. Inhalt erst nach [`Event::PopupConfigure`] zeigen.
    pub fn create_popup(&mut self, parent: &xdg_surface_proto::XdgSurface, place: PopupPlace, w: i32, h: i32) -> Result<Popup, String> {
        use smithay_client_toolkit::reexports::protocols::xdg::shell::client::xdg_positioner::{Anchor, ConstraintAdjustment, Gravity};
        let pos = XdgPositioner::new(&self.xdg).map_err(|e| e.to_string())?;
        pos.set_size(w.max(1), h.max(1));
        match place {
            PopupPlace::Below(x, y, rw, rh) => {
                pos.set_anchor_rect(x, y, rw.max(1), rh.max(1));
                pos.set_anchor(Anchor::BottomLeft);
                pos.set_gravity(Gravity::BottomRight);
                pos.set_constraint_adjustment(ConstraintAdjustment::SlideX | ConstraintAdjustment::FlipY);
            }
            PopupPlace::Beside(x, y, rw, rh) => {
                pos.set_anchor_rect(x, y, rw.max(1), rh.max(1));
                pos.set_anchor(Anchor::TopRight);
                pos.set_gravity(Gravity::BottomRight);
                pos.set_constraint_adjustment(ConstraintAdjustment::FlipX | ConstraintAdjustment::SlideY);
            }
            PopupPlace::At(x, y) => {
                pos.set_anchor_rect(x, y, 1, 1);
                pos.set_anchor(Anchor::TopLeft);
                pos.set_gravity(Gravity::BottomRight);
                pos.set_constraint_adjustment(
                    ConstraintAdjustment::FlipX | ConstraintAdjustment::FlipY | ConstraintAdjustment::SlideX | ConstraintAdjustment::SlideY,
                );
            }
        }
        let surface = smithay_client_toolkit::compositor::Surface::new(&self.compositor, &self.qh).map_err(|e| e.to_string())?;
        let popup = Popup::from_surface(Some(parent), &pos, &self.qh, surface, &self.xdg).map_err(|e| e.to_string())?;
        if let Some(seat) = &self.state.seat {
            popup.xdg_popup().grab(seat, self.state.last_serial);
        }
        popup.wl_surface().commit();
        let _ = self.conn.flush();
        Ok(popup)
    }

    /// Zeigt `pixels` (0x00RRGGBB, `w`×`h`) auf einer beliebigen Surface an.
    pub fn present_surface(&mut self, s: &wl_surface::WlSurface, pixels: &[u32], w: u32, h: u32) -> Result<(), String> {
        if w == 0 || h == 0 {
            return Ok(());
        }
        let need = (w * h * 4) as usize;
        let pool = match &mut self.state.pool {
            Some(p) => p,
            None => {
                self.state.pool = Some(SlotPool::new(need.max(1 << 20), &self.state.shm).map_err(|e| e.to_string())?);
                self.state.pool.as_mut().unwrap()
            }
        };
        let (buffer, canvas) =
            pool.create_buffer(w as i32, h as i32, (w * 4) as i32, wl_shm::Format::Argb8888).map_err(|e| e.to_string())?;
        for (dst, src) in canvas.chunks_exact_mut(4).zip(pixels.iter()) {
            dst.copy_from_slice(&(src | 0xFF00_0000).to_le_bytes());
        }
        s.damage_buffer(0, 0, w as i32, h as i32);
        buffer.attach_to(s).map_err(|e| e.to_string())?;
        s.commit();
        let _ = self.conn.flush();
        Ok(())
    }

    /// Zeigt `pixels` (0x00RRGGBB, `w`×`h`) im Fenster an.
    pub fn present(&mut self, win: &Window, pixels: &[u32], w: u32, h: u32) -> Result<(), String> {
        if w == 0 || h == 0 {
            return Ok(());
        }
        let need = (w * h * 4) as usize;
        let pool = match &mut self.state.pool {
            Some(p) => p,
            None => {
                self.state.pool = Some(SlotPool::new(need.max(1 << 20), &self.state.shm).map_err(|e| e.to_string())?);
                self.state.pool.as_mut().unwrap()
            }
        };
        let (buffer, canvas) =
            pool.create_buffer(w as i32, h as i32, (w * 4) as i32, wl_shm::Format::Argb8888).map_err(|e| e.to_string())?;
        for (dst, src) in canvas.chunks_exact_mut(4).zip(pixels.iter()) {
            dst.copy_from_slice(&(src | 0xFF00_0000).to_le_bytes());
        }
        let s = win.wl_surface();
        s.damage_buffer(0, 0, w as i32, h as i32);
        buffer.attach_to(s).map_err(|e| e.to_string())?;
        s.commit();
        let _ = self.conn.flush();
        Ok(())
    }

    /// Verarbeitet anstehende Ereignisse; wartet höchstens `timeout` auf neue (None = ewig),
    /// bricht auch ab, wenn `wake_fd` lesbar wird.
    pub fn pump(&mut self, timeout: Option<Duration>, wake_fd: i32) -> Result<(), String> {
        self.queue.dispatch_pending(&mut self.state).map_err(|e| e.to_string())?;
        let _ = self.conn.flush();
        if !self.state.events.is_empty() || timeout == Some(Duration::ZERO) {
            return Ok(());
        }
        let Some(guard) = self.queue.prepare_read() else {
            return self.queue.dispatch_pending(&mut self.state).map(|_| ()).map_err(|e| e.to_string());
        };
        let fd = guard.connection_fd().as_raw_fd();
        let mut fds =
            [libc::pollfd { fd, events: libc::POLLIN, revents: 0 }, libc::pollfd { fd: wake_fd, events: libc::POLLIN, revents: 0 }];
        let ms = timeout.map_or(-1, |t| t.as_millis().min(i32::MAX as u128) as i32);
        // SAFETY: gültiges pollfd-Feld.
        let n = unsafe { libc::poll(fds.as_mut_ptr(), 2, ms) };
        if n > 0 && fds[0].revents & libc::POLLIN != 0 {
            if let Err(e) = guard.read() {
                if !would_block(&e) {
                    return Err(e.to_string());
                }
            }
        } else {
            drop(guard);
        }
        self.queue.dispatch_pending(&mut self.state).map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// EAGAIN beim Lesen ist kein Fehler: Ein anderer Leser war schneller oder poll meldete
/// Daten, die schon verarbeitet sind.
pub fn would_block(e: &smithay_client_toolkit::reexports::client::backend::WaylandError) -> bool {
    matches!(e, smithay_client_toolkit::reexports::client::backend::WaylandError::Io(io) if io.kind() == std::io::ErrorKind::WouldBlock)
}

// ---- Handler (sammeln nur Ereignisse) -------------------------------------------------------

impl CompositorHandler for State {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for State {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl WindowHandler for State {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, w: &Window) {
        self.events.push(Event::Close { surface: surface_id(w.wl_surface()) });
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, w: &Window, c: WindowConfigure, _: u32) {
        self.events.push(Event::Configure {
            surface: surface_id(w.wl_surface()),
            width: c.new_size.0.map_or(0, |v| v.get()),
            height: c.new_size.1.map_or(0, |v| v.get()),
        });
    }
}

impl PopupHandler for State {
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, p: &Popup, _: PopupConfigure) {
        self.events.push(Event::PopupConfigure { surface: surface_id(p.wl_surface()) });
    }
    fn done(&mut self, _: &Connection, _: &QueueHandle<Self>, p: &Popup) {
        self.events.push(Event::PopupDone { surface: surface_id(p.wl_surface()) });
    }
}

impl SeatHandler for State {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, cap: Capability) {
        self.seat.get_or_insert_with(|| seat.clone());
        if cap == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seat_state.get_keyboard(qh, &seat, None).ok();
        }
        if cap == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seat_state.get_pointer(qh, &seat).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Keyboard {
            if let Some(k) = self.keyboard.take() {
                k.release();
            }
        }
        if cap == Capability::Pointer {
            if let Some(p) = self.pointer.take() {
                p.release();
            }
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl KeyboardHandler for State {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        s: &wl_surface::WlSurface,
        serial: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
        self.last_serial = serial;
        self.keyboard_surface = surface_id(s);
        self.events.push(Event::KeyboardEnter { surface: self.keyboard_surface });
    }
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, s: &wl_surface::WlSurface, _: u32) {
        self.events.push(Event::KeyboardLeave { surface: surface_id(s) });
        self.keyboard_surface = 0;
    }
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, serial: u32, e: KeyEvent) {
        self.last_serial = serial;
        self.events.push(Event::Key {
            surface: self.keyboard_surface,
            raw: e.raw_code,
            keysym: e.keysym.raw(),
            text: e.utf8,
            pressed: true,
            time: e.time,
        });
    }
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, e: KeyEvent) {
        self.events.push(Event::Key {
            surface: self.keyboard_surface,
            raw: e.raw_code,
            keysym: e.keysym.raw(),
            text: None,
            pressed: false,
            time: e.time,
        });
    }
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, m: Modifiers, _: u32) {
        self.events.push(Event::Modifiers { shift: m.shift, ctrl: m.ctrl, alt: m.alt });
    }
}

impl PointerHandler for State {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for e in events {
            let surface = surface_id(&e.surface);
            let (x, y) = e.position;
            self.events.push(match e.kind {
                PointerEventKind::Enter { .. } => Event::PointerEnter { surface, x, y },
                PointerEventKind::Leave { .. } => Event::PointerLeave { surface },
                PointerEventKind::Motion { .. } => Event::PointerMotion { surface, x, y },
                PointerEventKind::Press { button, serial, .. } => {
                    self.last_serial = serial;
                    Event::Button { surface, x, y, button, pressed: true }
                }
                PointerEventKind::Release { button, .. } => Event::Button { surface, x, y, button, pressed: false },
                PointerEventKind::Axis { vertical, .. } => {
                    let d = if vertical.discrete != 0 { vertical.discrete as f64 } else { vertical.absolute / 10.0 };
                    Event::Wheel { surface, x, y, delta: d }
                }
            });
        }
    }
}

impl ShmHandler for State {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for State {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(State);
delegate_output!(State);
delegate_shm!(State);
delegate_seat!(State);
delegate_keyboard!(State);
delegate_pointer!(State);
delegate_xdg_shell!(State);
delegate_xdg_window!(State);
delegate_xdg_popup!(State);
delegate_registry!(State);
