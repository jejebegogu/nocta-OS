//! nocta-dock: das Dock von Nocta (wlr-layer-shell, Namensraum `nocta-dock`, unten mittig).

use nocta_shell::desktop::{self, App};
use nocta_shell::dock::{self, Entry, Layout, Win};
use nocta_shell::icons;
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
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;

const BTN_LEFT: u32 = 0x110;

struct Dock {
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,
    shm: Shm,
    pool: SlotPool,
    layer: LayerSurface,
    pointer: Option<wl_pointer::WlPointer>,
    apps: Vec<App>,
    apps_loaded: Instant,
    entries: Vec<Entry>,
    icons: HashMap<String, Pixmap>,
    hover: Option<usize>,
    pressed: Option<usize>,
    configured: Option<(u32, u32)>,
    requested: (u32, u32),
    shown: Option<(Vec<Entry>, Option<usize>, Option<usize>, (u32, u32))>,
    exit: bool,
}

impl Dock {
    fn refresh(&mut self) {
        if self.apps_loaded.elapsed() > Duration::from_secs(10) {
            self.apps = desktop::load_all();
            self.apps_loaded = Instant::now();
        }
        let wins: Vec<Win> = nocta_shell::windows()
            .iter()
            .map(|w| Win {
                app_id: w["app_id"].as_str().unwrap_or("").to_string(),
                focused: w["focused"].as_bool().unwrap_or(false),
                minimized: w["minimized"].as_bool().unwrap_or(false),
            })
            .filter(|w| !w.app_id.is_empty())
            .collect();
        self.entries = dock::entries(&dock::pinned(&self.apps), &self.apps, &wins);
        let size = nocta_design::tokens().dock.icon_size;
        for e in &self.entries {
            self.icons.entry(e.key.clone()).or_insert_with(|| icons::for_app(&e.icon, &e.label, size));
        }
        self.redraw();
    }

    fn redraw(&mut self) {
        let (w, h) = Layout::new(&self.entries).size();
        let want = (w as u32, h as u32);
        if want != self.requested {
            self.requested = want;
            self.layer.set_size(want.0, want.1);
            self.layer.set_exclusive_zone(h);
            self.layer.commit();
            return; // nach dem Configure zeichnen
        }
        let Some(size) = self.configured else { return };
        let state = (self.entries.clone(), self.hover, self.pressed, size);
        if self.shown.as_ref() == Some(&state) {
            return;
        }
        let icons: Vec<Pixmap> = self.entries.iter().map(|e| self.icons[&e.key].clone()).collect();
        let (w, h, px) = dock::render(&self.entries, &icons, self.hover, self.pressed);
        if (w as u32, h as u32) != size {
            return;
        }
        let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
        canvas[..px.len()].copy_from_slice(&px); // Slot ist auf 64 Byte aufgerundet
        let s = self.layer.wl_surface();
        s.damage_buffer(0, 0, w, h);
        if buffer.attach_to(s).is_ok() {
            self.layer.commit();
            self.shown = Some(state);
        }
    }

    fn click(&mut self, i: usize) {
        let Some(e) = self.entries.get(i).cloned() else { return };
        if let Some(id) = e.windows.first() {
            if nocta_shell::ipc(&serde_json::json!({"cmd": "activate_app", "app_id": id})).is_none() {
                eprintln!("nocta-dock: Compositor nicht erreichbar");
            }
        } else if let Some(app) = &e.app {
            if let Err(err) = desktop::launch(app) {
                eprintln!("nocta-dock: {} konnte nicht gestartet werden: {err}", app.name);
            }
        }
        self.refresh();
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::connect_to_env().map_err(|e| format!("keine Wayland-Verbindung: {e}"))?;
    let (globals, event_queue) = registry_queue_init(&conn)?;
    let qh: QueueHandle<Dock> = event_queue.handle();
    let compositor = CompositorState::bind(&globals, &qh).map_err(|_| "wl_compositor fehlt")?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|_| "wlr-layer-shell fehlt")?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| "wl_shm fehlt")?;

    let surface = compositor.create_surface(&qh);
    let layer = layer_shell.create_layer_surface(&qh, surface, Layer::Top, Some("nocta-dock"), None);
    layer.set_anchor(Anchor::BOTTOM);
    layer.set_margin(0, 0, nocta_design::tokens().dock.margin as i32, 0);
    layer.set_keyboard_interactivity(KeyboardInteractivity::None);

    let apps = desktop::load_all();
    let mut d = Dock {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        seat_state: SeatState::new(&globals, &qh),
        pool: SlotPool::new(1024 * 128 * 4, &shm)?,
        shm,
        layer,
        pointer: None,
        apps,
        apps_loaded: Instant::now(),
        entries: Vec::new(),
        icons: HashMap::new(),
        hover: None,
        pressed: None,
        configured: None,
        requested: (0, 0),
        shown: None,
        exit: false,
    };
    d.refresh();

    let mut event_loop: EventLoop<Dock> = EventLoop::try_new()?;
    WaylandSource::new(conn, event_queue).insert(event_loop.handle()).map_err(|e| format!("Wayland-Quelle: {e}"))?;
    event_loop
        .handle()
        .insert_source(Timer::from_duration(Duration::from_millis(400)), |_, _, d: &mut Dock| {
            d.refresh();
            TimeoutAction::ToDuration(Duration::from_millis(400))
        })
        .map_err(|e| format!("Timer: {e}"))?;
    while !d.exit {
        event_loop.dispatch(Duration::from_millis(1000), &mut d)?;
    }
    Ok(())
}

impl LayerShellHandler for Dock {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.exit = true;
    }

    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface, c: LayerSurfaceConfigure, _: u32) {
        let size = if c.new_size.0 == 0 || c.new_size.1 == 0 { self.requested } else { c.new_size };
        self.configured = Some(size);
        self.shown = None;
        self.redraw();
    }
}

impl PointerHandler for Dock {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            let l = Layout::new(&self.entries);
            match ev.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    self.hover = l.hit(ev.position.0, ev.position.1);
                }
                PointerEventKind::Leave { .. } => {
                    self.hover = None;
                    self.pressed = None;
                }
                PointerEventKind::Press { button: BTN_LEFT, .. } => self.pressed = l.hit(ev.position.0, ev.position.1),
                PointerEventKind::Release { button: BTN_LEFT, .. } => {
                    let target = l.hit(ev.position.0, ev.position.1);
                    let was = self.pressed.take();
                    if let (Some(a), Some(b)) = (was, target) {
                        if a == b {
                            self.click(a);
                        }
                    }
                }
                _ => {}
            }
        }
        self.redraw();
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
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for Dock {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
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
