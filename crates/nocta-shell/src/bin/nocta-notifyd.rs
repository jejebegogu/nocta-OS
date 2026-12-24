//! nocta-notifyd: Notification-Daemon von Nocta (`org.freedesktop.Notifications` auf dem
//! Session-Bus) mit Toasts als Glas-Layer oben rechts (Namensraum `nocta-toast`).
//! Verlauf und „Nicht stören“ teilen sich Daemon und Benachrichtigungszentrum über
//! `$XDG_RUNTIME_DIR/nocta/` (notify.rs).

use nocta_shell::notify::{self, Note};
use smithay_client_toolkit::reexports::calloop::channel::{channel, Event as ChanEvent, Sender};
use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay_client_toolkit::reexports::calloop::{EventLoop, LoopHandle, RegistrationToken};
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
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

enum Ev {
    /// Mitteilung, Anzeigedauer, Klang (sounds.rs)
    Notify(Note, i32, Option<&'static str>),
    Close(u32),
}

struct Server {
    tx: std::sync::Mutex<Sender<Ev>>,
    next: AtomicU32,
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Server {
    fn get_capabilities(&self) -> Vec<String> {
        ["body", "body-markup", "icon-static", "persistence", "actions"].map(String::from).to_vec()
    }

    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        _actions: Vec<String>,
        hints: HashMap<String, zbus::zvariant::OwnedValue>,
        expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id != 0 { replaces_id } else { self.next.fetch_add(1, Ordering::SeqCst) };
        let urgency = hints.get("urgency").and_then(|v| u8::try_from(v).ok()).unwrap_or(1);
        let sound = nocta_shell::sounds::for_notification(
            urgency,
            hints.get("sound-name").and_then(|v| <&str>::try_from(v).ok()),
            hints.get("suppress-sound").and_then(|v| bool::try_from(v).ok()).unwrap_or(false),
        );
        let n = Note {
            id,
            app: app_name,
            summary: notify::strip_markup(&summary),
            body: notify::strip_markup(&body),
            icon: app_icon,
            time: now(),
            urgency,
        };
        let _ = self.tx.lock().unwrap().send(Ev::Notify(n, expire_timeout, sound));
        id
    }

    fn close_notification(&self, id: u32) {
        let _ = self.tx.lock().unwrap().send(Ev::Close(id));
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        ("Nocta".into(), "Nocta".into(), env!("CARGO_PKG_VERSION").into(), "1.2".into())
    }
}

struct Daemon {
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,
    shm: Shm,
    pool: SlotPool,
    compositor: CompositorState,
    layer_shell: LayerShell,
    qh: QueueHandle<Daemon>,
    handle: LoopHandle<'static, Daemon>,
    bus: zbus::blocking::Connection,
    pointer: Option<wl_pointer::WlPointer>,
    toast: Option<(LayerSurface, bool)>,
    current: Vec<Note>,
    expiry: Option<RegistrationToken>,
    /// Mehrere Mitteilungen auf einmal klingen nur einmal
    last_sound: Option<std::time::Instant>,
}

impl Daemon {
    fn closed_signal(&self, id: u32, reason: u32) {
        let _ = self.bus.emit_signal(
            None::<()>,
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
            "NotificationClosed",
            &(id, reason),
        );
    }

    fn show(&mut self, n: Note, expire: i32, sound: Option<&str>) {
        let mut h = notify::load_history();
        notify::push(&mut h, n.clone());
        notify::save_history(&h);
        if notify::dnd() && n.urgency < 2 {
            return; // still im Verlauf, kein Toast (kritische kommen trotzdem)
        }
        // Eine Mitteilung, die nur ihren Text ändert (z. B. Fortschritt), klingt nicht noch einmal
        let update = self.current.iter().any(|x| x.id == n.id);
        if let Some(id) = sound.filter(|_| !update && self.last_sound.is_none_or(|t| t.elapsed() > Duration::from_millis(250))) {
            nocta_shell::sounds::play(id);
            self.last_sound = Some(std::time::Instant::now());
        }
        self.current.retain(|x| x.id != n.id);
        self.current.insert(0, n.clone());
        self.current.truncate(10);
        let (_, hgt, _) = notify::render_toast(&self.current[0], self.current.len() - 1, now());
        match &self.toast {
            Some((l, _)) => {
                l.set_size(notify::WIDTH as u32, hgt as u32);
                l.commit();
                if let Some((_, configured)) = &self.toast {
                    if *configured {
                        self.draw();
                    }
                }
            }
            None => {
                let surface = self.compositor.create_surface(&self.qh);
                let l = self.layer_shell.create_layer_surface(&self.qh, surface, Layer::Overlay, Some("nocta-toast"), None);
                let t = nocta_design::tokens();
                let m = t.spacing("sm") as i32;
                l.set_anchor(Anchor::TOP | Anchor::RIGHT);
                l.set_margin(m + t.panel.height as i32 + m, m, 0, 0);
                l.set_exclusive_zone(-1);
                l.set_keyboard_interactivity(KeyboardInteractivity::None);
                l.set_size(notify::WIDTH as u32, hgt as u32);
                l.commit();
                self.toast = Some((l, false));
            }
        }
        // Ablauf: Angabe des Absenders, -1/0 = Vorgabe (kritisch bleibt länger)
        let ms = match expire {
            e if e > 0 => e as u64,
            _ if n.urgency >= 2 => 15000,
            _ => 6000,
        };
        if let Some(tok) = self.expiry.take() {
            self.handle.remove(tok);
        }
        let id = n.id;
        self.expiry = self
            .handle
            .insert_source(Timer::from_duration(Duration::from_millis(ms)), move |_, _, d: &mut Daemon| {
                d.expiry = None;
                d.hide();
                d.closed_signal(id, 1);
                TimeoutAction::Drop
            })
            .ok();
    }

    fn hide(&mut self) {
        self.toast = None; // LayerSurface fallen lassen = Fläche zerstören
        self.current.clear();
    }

    fn draw(&mut self) {
        let Some(n) = self.current.first() else { return };
        let (w, h, px) = notify::render_toast(n, self.current.len() - 1, now());
        let Some((l, _)) = &self.toast else { return };
        let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
        canvas[..px.len()].copy_from_slice(&px); // Slot ist auf 64 Byte aufgerundet
        l.wl_surface().damage_buffer(0, 0, w, h);
        if buffer.attach_to(l.wl_surface()).is_ok() {
            l.commit();
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (tx, rx) = channel::<Ev>();
    let server = Server { tx: std::sync::Mutex::new(tx), next: AtomicU32::new(1) };
    let bus = zbus::blocking::connection::Builder::session()?
        .name("org.freedesktop.Notifications")?
        .serve_at("/org/freedesktop/Notifications", server)?
        .build()
        .map_err(|e| format!("D-Bus: org.freedesktop.Notifications nicht verfügbar ({e}) – läuft schon ein anderer Daemon?"))?;

    let conn = Connection::connect_to_env().map_err(|e| format!("keine Wayland-Verbindung: {e}"))?;
    let (globals, event_queue) = registry_queue_init(&conn)?;
    let qh: QueueHandle<Daemon> = event_queue.handle();
    let compositor = CompositorState::bind(&globals, &qh).map_err(|_| "wl_compositor fehlt")?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|_| "wlr-layer-shell fehlt")?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| "wl_shm fehlt")?;
    let mut event_loop: EventLoop<'static, Daemon> = EventLoop::try_new()?;
    let mut d = Daemon {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        seat_state: SeatState::new(&globals, &qh),
        pool: SlotPool::new((notify::WIDTH * 200 * 4) as usize, &shm)?,
        shm,
        compositor,
        layer_shell,
        qh: qh.clone(),
        handle: event_loop.handle(),
        bus,
        pointer: None,
        toast: None,
        current: Vec::new(),
        expiry: None,
        last_sound: None,
    };
    WaylandSource::new(conn, event_queue).insert(event_loop.handle()).map_err(|e| format!("Wayland-Quelle: {e}"))?;
    event_loop
        .handle()
        .insert_source(rx, |ev, _, d: &mut Daemon| match ev {
            ChanEvent::Msg(Ev::Notify(n, e, s)) => d.show(n, e, s),
            ChanEvent::Msg(Ev::Close(id)) => {
                if d.current.iter().any(|n| n.id == id) {
                    d.hide();
                }
                d.closed_signal(id, 3);
            }
            ChanEvent::Closed => {}
        })
        .map_err(|e| format!("Kanal: {e}"))?;
    loop {
        event_loop.dispatch(Duration::from_millis(1000), &mut d)?;
    }
}

impl LayerShellHandler for Daemon {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.hide();
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface, _: LayerSurfaceConfigure, _: u32) {
        if let Some((_, c)) = &mut self.toast {
            *c = true;
        }
        self.draw();
    }
}

impl PointerHandler for Daemon {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            if let PointerEventKind::Release { button: 0x110, .. } = ev.kind {
                // Klick auf den Toast: Standardaktion auslösen und schließen
                if let Some(n) = self.current.first().cloned() {
                    let _ = self.bus.emit_signal(
                        None::<()>,
                        "/org/freedesktop/Notifications",
                        "org.freedesktop.Notifications",
                        "ActionInvoked",
                        &(n.id, "default"),
                    );
                    self.hide();
                    self.closed_signal(n.id, 2);
                }
            }
        }
    }
}

impl SeatHandler for Daemon {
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

impl CompositorHandler for Daemon {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for Daemon {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl ShmHandler for Daemon {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for Daemon {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(Daemon);
delegate_output!(Daemon);
delegate_shm!(Daemon);
delegate_seat!(Daemon);
delegate_pointer!(Daemon);
delegate_layer!(Daemon);
delegate_registry!(Daemon);
