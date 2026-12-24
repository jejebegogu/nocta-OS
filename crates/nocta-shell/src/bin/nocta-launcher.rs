//! nocta-launcher: App-Starter (wlr-layer-shell Overlay, Namensraum `nocta-launcher`,
//! exklusive Tastatur). Öffnen/Schließen mit Super+Leertaste (Compositor).
//! `--zwischenablage`: Verlauf (Super+V), `--emoji`: Emoji-Auswahl (Super+.), siehe picker.rs.

use nocta_design::motion::Anim;
use nocta_shell::desktop::{self, App};
use nocta_shell::icons;
use nocta_shell::launcher::{self, ICON, ROWS, WIDTH};
use nocta_shell::picker;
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
use std::collections::HashMap;
use std::time::Duration;
use tiny_skia::Pixmap;

struct Launcher {
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,
    shm: Shm,
    pool: SlotPool,
    layer: LayerSurface,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    apps: Vec<App>,
    /// Apps, Zwischenablage-Verlauf (Super+V) oder Emoji (Super+.)
    mode: picker::Mode,
    icons: HashMap<String, Pixmap>,
    query: String,
    selected: usize,
    /// Gleitende Position der Auswahlmarke (in Zeilen)
    sel_anim: Anim,
    frame_pending: bool,
    qh: QueueHandle<Launcher>,
    first: usize,
    configured: bool,
    had_focus: bool,
    exit: bool,
}

impl Launcher {
    fn hits(&self) -> Vec<usize> {
        let found = match self.mode {
            picker::Mode::Apps => launcher::search(&self.apps, &self.query),
            _ => picker::search_ordered(&self.apps, &self.query),
        };
        found.iter().map(|a| self.apps.iter().position(|b| b.id == a.id).unwrap()).collect()
    }

    fn draw(&mut self) {
        if !self.configured {
            return;
        }
        let idx = self.hits();
        self.selected = self.selected.min(idx.len().saturating_sub(1));
        self.first = launcher::scroll(self.selected, self.first);
        for &i in idx.iter().skip(self.first).take(ROWS) {
            let a = &self.apps[i];
            let mode = self.mode;
            self.icons.entry(a.id.clone()).or_insert_with(|| match mode {
                picker::Mode::Apps => icons::for_app(&a.icon, &a.name, ICON),
                picker::Mode::Clipboard => icons::fallback("Z", ICON),
                picker::Mode::Emoji => picker::emoji_icon(&a.id, ICON),
            });
        }
        let fallback = icons::fallback("?", ICON);
        let hits: Vec<(&App, &Pixmap)> =
            idx.iter().map(|&i| (&self.apps[i], self.icons.get(&self.apps[i].id).unwrap_or(&fallback))).collect();
        let m = &nocta_design::tokens().motion;
        self.sel_anim.retarget(self.selected as f32, m.normal, m.ease_out);
        let px = launcher::render_with(self.mode.placeholder(), &self.query, &hits, self.selected, self.sel_anim.value(), self.first, true);
        let (w, h) = (WIDTH, launcher::height());
        let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
        canvas[..px.len()].copy_from_slice(&px); // Slot ist auf 64 Byte aufgerundet
        let s = self.layer.wl_surface();
        s.damage_buffer(0, 0, w, h);
        if !self.sel_anim.done() && !self.frame_pending {
            s.frame(&self.qh, s.clone()); // weiterzeichnen, solange die Marke gleitet
            self.frame_pending = true;
        }
        if buffer.attach_to(s).is_ok() {
            self.layer.commit();
        }
    }

    fn launch(&mut self, row: usize) {
        if let Some(&i) = self.hits().get(row) {
            let r = match self.mode {
                picker::Mode::Apps => desktop::launch(&self.apps[i]),
                m => picker::choose(m, &self.apps[i]),
            };
            if let Err(e) = r {
                eprintln!("nocta-launcher: {} fehlgeschlagen: {e}", self.apps[i].name);
            }
            self.exit = true;
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Einstellungen → Animationen: Bereich „Dock, Leiste, Starter und Kontrollzentrum“
    nocta_design::motion::set_area("shell");
    let conn = Connection::connect_to_env().map_err(|e| format!("keine Wayland-Verbindung: {e}"))?;
    let (globals, event_queue) = registry_queue_init(&conn)?;
    let qh: QueueHandle<Launcher> = event_queue.handle();
    let compositor = CompositorState::bind(&globals, &qh).map_err(|_| "wl_compositor fehlt")?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|_| "wlr-layer-shell fehlt")?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| "wl_shm fehlt")?;
    let surface = compositor.create_surface(&qh);
    let mode = picker::Mode::from_args(&std::env::args().skip(1).collect::<Vec<_>>());
    let layer = layer_shell.create_layer_surface(&qh, surface, Layer::Overlay, Some("nocta-launcher"), None);
    // Oben mittig im oberen Drittel (wie eine Suchleiste), nicht exakt zentriert
    layer.set_anchor(Anchor::TOP);
    layer.set_margin(140, 0, 0, 0);
    layer.set_size(WIDTH as u32, launcher::height() as u32);
    layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
    layer.set_exclusive_zone(-1); // Abstand vom Bildschirmrand, nicht von der Leiste
    layer.commit();

    let mut l = Launcher {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        seat_state: SeatState::new(&globals, &qh),
        pool: SlotPool::new((WIDTH * launcher::height() * 4 * 2) as usize, &shm)?,
        shm,
        layer,
        keyboard: None,
        pointer: None,
        apps: picker::load(mode),
        mode,
        icons: HashMap::new(),
        query: std::env::args().skip(1).find(|a| !a.starts_with("--")).unwrap_or_default(),
        selected: 0,
        sel_anim: Anim::still(0.0),
        frame_pending: false,
        qh: qh.clone(),
        first: 0,
        configured: false,
        had_focus: false,
        exit: false,
    };
    let mut event_loop: EventLoop<Launcher> = EventLoop::try_new()?;
    WaylandSource::new(conn, event_queue).insert(event_loop.handle()).map_err(|e| format!("Wayland-Quelle: {e}"))?;
    while !l.exit {
        event_loop.dispatch(Duration::from_millis(1000), &mut l)?;
    }
    Ok(())
}

impl LayerShellHandler for Launcher {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.exit = true;
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface, _: LayerSurfaceConfigure, _: u32) {
        self.configured = true;
        self.draw();
    }
}

impl KeyboardHandler for Launcher {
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
        self.had_focus = true;
    }
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32) {
        if self.had_focus {
            self.exit = true; // Fokus woanders hin (z. B. Klick in ein Fenster) → schließen
        }
    }
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, ev: KeyEvent) {
        self.key(ev);
    }
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: Modifiers, _: u32) {}
}

impl Launcher {
    fn key(&mut self, ev: KeyEvent) {
        let n = self.hits().len();
        match ev.keysym {
            Keysym::Escape => self.exit = true,
            Keysym::Return | Keysym::KP_Enter => self.launch(self.selected),
            Keysym::Down => self.selected = (self.selected + 1).min(n.saturating_sub(1)),
            Keysym::Up => self.selected = self.selected.saturating_sub(1),
            Keysym::BackSpace => {
                self.query.pop();
                self.selected = 0;
            }
            _ => {
                if let Some(t) = ev.utf8.filter(|t| t.chars().all(|c| !c.is_control())) {
                    self.query.push_str(&t);
                    self.selected = 0;
                    self.first = 0;
                }
            }
        }
        if !self.exit {
            self.draw();
        }
    }
}

impl PointerHandler for Launcher {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        let n = self.hits().len();
        let mut changed = false;
        for ev in events {
            match ev.kind {
                PointerEventKind::Motion { .. } | PointerEventKind::Enter { .. } => {
                    if let Some(r) = launcher::row_at(ev.position.1, self.first, n) {
                        changed |= r != self.selected;
                        self.selected = r;
                    }
                }
                PointerEventKind::Release { button: 0x110, .. } => {
                    if let Some(r) = launcher::row_at(ev.position.1, self.first, n) {
                        self.launch(r);
                    }
                }
                PointerEventKind::Axis { vertical, .. } => {
                    let max_first = n.saturating_sub(ROWS);
                    if vertical.absolute > 0.0 {
                        self.first = (self.first + 1).min(max_first);
                    } else if vertical.absolute < 0.0 {
                        self.first = self.first.saturating_sub(1);
                    }
                    self.selected = self.selected.clamp(self.first, (self.first + ROWS - 1).min(n.saturating_sub(1)));
                    changed = true;
                }
                _ => {}
            }
        }
        if changed && !self.exit {
            self.draw();
        }
    }
}

impl SeatHandler for Launcher {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seat_state.get_keyboard(qh, &seat, None).ok();
        }
        if cap == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seat_state.get_pointer(qh, &seat).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, _: Capability) {}
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl CompositorHandler for Launcher {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        self.frame_pending = false;
        self.draw();
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for Launcher {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl ShmHandler for Launcher {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for Launcher {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(Launcher);
delegate_output!(Launcher);
delegate_shm!(Launcher);
delegate_seat!(Launcher);
delegate_keyboard!(Launcher);
delegate_pointer!(Launcher);
delegate_layer!(Launcher);
delegate_registry!(Launcher);
