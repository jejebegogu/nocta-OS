//! nocta-panel: die Systemleiste von Nocta (wlr-layer-shell, Namensraum `nocta-panel`).
//!
//! Aktualisiert sich jede Sekunde (Uhr, aktives Fenster über `NOCTA_IPC`) und zeichnet nur,
//! wenn sich der Inhalt geändert hat. Jeder Bildschirm bekommt eine eigene Leiste; kommt ein
//! Bildschirm hinzu oder fällt weg, wird sie angelegt bzw. entfernt.

use nocta_shell::bar::{self, Model};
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
use std::time::Duration;

/// Leiste auf einem Bildschirm
struct Bar {
    output: wl_output::WlOutput,
    layer: LayerSurface,
    size: (u32, u32),
    configured: bool,
    shown: Option<Model>,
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
    bars: Vec<Bar>,
}

fn model() -> Model {
    let (time, date) = bar::clock(&chrono::Local::now());
    let title = nocta_shell::focused_title().unwrap_or_default();
    Model { title, time, date }
}

impl Panel {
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
        self.bars.push(Bar { output, layer, size: (0, h as u32), configured: false, shown: None });
    }

    fn update(&mut self) {
        let m = model();
        for i in 0..self.bars.len() {
            if self.bars[i].configured && self.bars[i].shown.as_ref() != Some(&m) {
                self.draw(i, &m);
                self.bars[i].shown = Some(m.clone());
            }
        }
    }

    fn draw(&mut self, i: usize, m: &Model) {
        let (w, h) = (self.bars[i].size.0 as i32, self.bars[i].size.1 as i32);
        if w <= 0 || h <= 0 {
            return;
        }
        let px = bar::render(w, h, m);
        let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else {
            eprintln!("nocta-panel: Puffer konnte nicht angelegt werden");
            return;
        };
        canvas[..px.len()].copy_from_slice(&px); // Slot ist auf 64 Byte aufgerundet
        let s = self.bars[i].layer.wl_surface();
        s.damage_buffer(0, 0, w, h);
        if buffer.attach_to(s).is_ok() {
            self.bars[i].layer.commit();
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::connect_to_env().map_err(|e| format!("keine Wayland-Verbindung: {e}"))?;
    let (globals, event_queue) = registry_queue_init(&conn)?;
    let qh: QueueHandle<Panel> = event_queue.handle();
    let compositor = CompositorState::bind(&globals, &qh).map_err(|_| "wl_compositor fehlt")?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|_| "wlr-layer-shell fehlt")?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| "wl_shm fehlt")?;

    let pool = SlotPool::new((1920 * bar::height() * 4) as usize, &shm)?;
    let mut panel = Panel {
        registry_state: RegistryState::new(&globals),
        seat_state: SeatState::new(&globals, &qh),
        pointer: None,
        output_state: OutputState::new(&globals, &qh),
        compositor,
        layer_shell,
        shm,
        pool,
        bars: Vec::new(),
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
        self.bars.retain(|b| &b.layer != layer);
    }

    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface, c: LayerSurfaceConfigure, _: u32) {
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
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}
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
            if let PointerEventKind::Press { button: 0x110, .. } = ev.kind {
                // Rechtes Drittel (Datum): Kontrollzentrum; Mitte (Uhr): Mitteilungen
                let Some(b) = self.bars.iter().find(|b| b.layer.wl_surface() == &ev.surface) else { continue };
                let third = b.size.0 as f64 / 3.0;
                let name = if ev.position.0 > 2.0 * third {
                    Some("nocta-control")
                } else if ev.position.0 > third {
                    Some("nocta-notifications")
                } else {
                    None
                };
                if let Some(name) = name {
                    let _ = nocta_shell::ipc(&serde_json::json!({"cmd": "toggle", "name": name}));
                }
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
