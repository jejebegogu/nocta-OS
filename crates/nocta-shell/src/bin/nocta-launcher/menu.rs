//! Startmenü (Super antippen, Super+Leertaste): Fläche, Tastatur und Zeiger. Inhalt und Lage
//! stehen in `nocta_shell::start`.

use nocta_design::motion::Anim;
use nocta_shell::desktop::{self, App};
use nocta_shell::dock::{self, Edge};
use nocta_shell::start::{self, Config, Do, Room, Start, WIDTH};
use nocta_shell::{control, icons, picker};
use smithay_client_toolkit::reexports::calloop::{EventLoop, LoopHandle};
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
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;

/// Höchstens so lange je Bild Symbole laden; der Rest erscheint in den nächsten Bildern
const ICON_BUDGET: Duration = Duration::from_millis(12);
/// So weit gleitet das Menü beim Öffnen von unten herein
const RISE: f32 = 28.0;

struct StartMenu {
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,
    shm: Shm,
    pool: SlotPool,
    layer: Option<LayerSurface>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    mods: Modifiers,
    start: Start,
    icons: HashMap<(String, u32), Pixmap>,
    config: Config,
    at: (i32, i32),
    rise: Anim,
    scale: i32,
    frame_pending: bool,
    configured: bool,
    had_focus: bool,
    exit: bool,
    conn: Connection,
    qh: QueueHandle<StartMenu>,
    handle: LoopHandle<'static, StartMenu>,
}

/// Verstecktes Dock dorthin rechnen, wo es ausgeklappt steht
fn unfolded((x, y, w, h): (i32, i32, i32, i32), screen: (i32, i32), edge: Edge) -> (i32, i32, i32, i32) {
    let m = nocta_design::tokens().dock.margin as i32;
    match edge {
        Edge::Bottom => (x, screen.1 - m - h, w, h),
        Edge::Left => (m, y, w, h),
        Edge::Right => (screen.0 - m - w, y, w, h),
    }
}

/// Bildschirm mit dem Zeiger (Name) und was dort schon Platz braucht
pub fn room() -> Option<(String, Room)> {
    // Geduldiger als üblich: Zeichnet der Compositor gerade lange, soll das Menü lieber etwas
    // später am eingestellten Ort erscheinen als sofort in der Bildschirmmitte
    let ask = |cmd: &str| nocta_shell::ipc_timeout(&serde_json::json!({ "cmd": cmd }), 5000);
    let outs = ask("outputs")?;
    let list = outs["outputs"].as_array()?;
    let o = list.iter().find(|o| o["pointer"] == true).or(list.iter().find(|o| o["primary"] == true)).or(list.first())?;
    let name = o["name"].as_str()?.to_string();
    let n = |v: &serde_json::Value, k: &str| v[k].as_i64().unwrap_or(0) as i32;
    let screen = (n(o, "width"), n(o, "height"));
    let layers = ask("layers").unwrap_or_default();
    let rect = |ns: &str| {
        let l = layers["layers"].as_array()?.iter().find(|l| l["output"] == name.as_str() && l["namespace"] == ns)?;
        Some((n(l, "x"), n(l, "y"), n(l, "width"), n(l, "height")))
    };
    // Eine versteckte Leiste liegt (größtenteils) außerhalb des Bilds
    let seen = |(x, y, w, h): (i32, i32, i32, i32)| {
        let (cx, cy) = (x + w / 2, y + h / 2);
        (0..screen.0).contains(&cx) && (0..screen.1).contains(&cy)
    };
    let top = rect("nocta-panel").filter(|r| seen(*r)).map_or(0, |r| r.1 + r.3);
    let look = dock::Settings::load().on(&name, o["primary"] == true, &[]).map(|d| d.0);
    let shown = look.is_some();
    let (edge, align) = look.map_or((Edge::Bottom, dock::Align::Center), |l| (l.edge, l.align));
    // Das Dock klappt mit dem Menü aus, auch wenn es gerade versteckt ist
    let dock = rect("nocta-dock").filter(|r| shown && r.2 > 0).map(|r| unfolded(r, screen, edge));
    Some((name, Room { screen, top, edge, align, dock }))
}

pub fn run(query: String) -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::connect_to_env().map_err(|e| format!("keine Wayland-Verbindung: {e}"))?;
    let (globals, mut event_queue) = registry_queue_init(&conn)?;
    let qh: QueueHandle<StartMenu> = event_queue.handle();
    let compositor = CompositorState::bind(&globals, &qh).map_err(|_| "wl_compositor fehlt")?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|_| "wlr-layer-shell fehlt")?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| "wl_shm fehlt")?;
    let mut event_loop: EventLoop<'static, StartMenu> = EventLoop::try_new()?;

    let apps = picker::load(picker::Mode::Apps);
    let in_dock = dock::pinned(&apps);
    let config = Config::load();
    let pins = config.pinned.clone().unwrap_or_else(|| start::default_pins(&apps, &in_dock));
    let user = nocta_shell::account::info().map(|(u, full, _)| if full.is_empty() { u } else { full }).unwrap_or_default();
    let mut a = StartMenu {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        seat_state: SeatState::new(&globals, &qh),
        pool: SlotPool::new((WIDTH * start::HEIGHT * 4 * 2) as usize, &shm)?,
        shm,
        layer: None,
        keyboard: None,
        pointer: None,
        mods: Modifiers::default(),
        start: Start::new(apps, pins, in_dock, user, query),
        icons: HashMap::new(),
        config,
        at: (0, 0),
        rise: Anim::still(1.0),
        scale: 1,
        frame_pending: false,
        configured: false,
        had_focus: false,
        exit: false,
        conn: conn.clone(),
        qh: qh.clone(),
        handle: event_loop.handle(),
    };
    // Tastatur und Bildschirme müssen bekannt sein, bevor die Fläche den Fokus bekommt: der
    // Compositor schickt dann sofort, was seit dem Druck auf Super getippt wurde.
    event_queue.roundtrip(&mut a)?;
    event_queue.roundtrip(&mut a)?;

    let place = room();
    // Verbindung bleibt bis zum Programmende offen, siehe `unfold_dock`
    let _dock = place.as_ref().and_then(|(name, _)| nocta_shell::unfold_dock(name));
    let output = place.as_ref().and_then(|(name, _)| {
        a.output_state.outputs().find(|o| a.output_state.info(o).is_some_and(|i| i.name.as_deref() == Some(name.as_str())))
    });
    a.scale = output.as_ref().and_then(|o| a.output_state.info(o)).map_or(1, |i| i.scale_factor).clamp(1, 3);
    let surface = compositor.create_surface(&qh);
    let layer = layer_shell.create_layer_surface(&qh, surface, Layer::Overlay, Some("nocta-launcher"), output.as_ref());
    let mut height = start::HEIGHT;
    if let Some((_, r)) = &place {
        let (x, y, h) = start::place(a.config.position, r);
        (a.at, height) = ((x, y), h);
        layer.set_anchor(Anchor::TOP | Anchor::LEFT);
        layer.set_margin(y + RISE as i32, 0, 0, x);
    }
    // Ohne Auskunft vom Compositor bleibt die Bildschirmmitte (keine Kante verankert)
    a.start.height = height as f32;
    layer.set_size(WIDTH as u32, height as u32);
    layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
    layer.set_exclusive_zone(-1); // Abstände ab Bildschirmkante, `place` weicht selbst aus
    layer.commit();
    a.layer = Some(layer);

    WaylandSource::new(conn, event_queue).insert(event_loop.handle()).map_err(|e| format!("Wayland-Quelle: {e}"))?;
    while !a.exit {
        event_loop.dispatch(Duration::from_millis(1000), &mut a)?;
    }
    Ok(())
}

impl StartMenu {
    fn draw(&mut self) {
        let Some(layer) = self.layer.as_ref().filter(|_| self.configured && !self.exit) else { return };
        let k = self.scale;
        let (began, mut waiting) = (Instant::now(), false);
        let cache = &mut self.icons;
        let icon = |app: &App, size: u32| {
            let key = (app.id.clone(), size * k as u32);
            if !cache.contains_key(&key) {
                if began.elapsed() > ICON_BUDGET {
                    waiting = true;
                    return None;
                }
                cache.insert(key.clone(), icons::for_app(&app.icon, &app.name, key.1));
            }
            cache.get(&key).cloned()
        };
        let (c, moving) = self.start.draw(k as f32, icon);
        let (w, h) = (c.pm.width() as i32, c.pm.height() as i32);
        let px = c.into_argb();
        let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
        canvas[..px.len()].copy_from_slice(&px); // Slot ist auf 64 Byte aufgerundet
        let s = layer.wl_surface();
        s.set_buffer_scale(k);
        s.damage_buffer(0, 0, w, h);
        let rising = !self.rise.done();
        if self.at != (0, 0) {
            layer.set_margin(self.at.1 + (RISE * (1.0 - self.rise.value())).round() as i32, 0, 0, self.at.0);
        }
        if (moving || waiting || rising) && !self.frame_pending {
            s.frame(&self.qh, s.clone());
            self.frame_pending = true;
        }
        if buffer.attach_to(s).is_ok() {
            layer.commit();
        }
    }

    fn act(&mut self, d: Option<Do>) {
        let Some(d) = d else { return };
        match d {
            Do::Launch(i) => {
                let app = &self.start.apps[i];
                if let Err(e) = desktop::launch(app) {
                    eprintln!("nocta-launcher: {} startet nicht: {e}", app.name);
                }
                self.exit = true;
            }
            Do::Power(p) => {
                // Menü zuerst weg, damit es nach Sperre oder Standby nicht noch offen steht
                self.layer = None;
                let _ = self.conn.flush();
                if !control::power(p) {
                    eprintln!("nocta-launcher: {p:?} fehlgeschlagen");
                }
                self.exit = true;
            }
            Do::Settings(page) => {
                let args: &[&str] = if page.is_empty() { &[] } else { &["--page", page] };
                nocta_shell::live::spawn("nocta-settings", args);
                self.exit = true;
            }
            Do::PinStart(i, on) => {
                self.start.pin(i, on);
                self.save_pins();
            }
            Do::SavePins => self.save_pins(),
            Do::PinDock(i, on) => {
                let id = self.start.apps[i].id.clone();
                match dock::set_pinned(&self.start.apps, &id, on) {
                    Ok(list) => self.start.dock = list,
                    Err(e) => eprintln!("nocta-launcher: Dock nicht geändert: {e}"),
                }
            }
        }
    }

    fn save_pins(&mut self) {
        self.config.pinned = Some(self.start.pins.clone());
        if let Err(e) = self.config.save() {
            eprintln!("nocta-launcher: Startmenü nicht gespeichert: {e}");
        }
    }

    fn key(&mut self, ev: KeyEvent) {
        let s = &mut self.start;
        let mut todo = None;
        match ev.keysym {
            Keysym::Escape => self.exit = !s.escape(),
            Keysym::Return | Keysym::KP_Enter => todo = s.enter(),
            Keysym::Down => s.step(0, 1),
            Keysym::Up => s.step(0, -1),
            Keysym::Left => s.step(-1, 0),
            Keysym::Right => s.step(1, 0),
            Keysym::Page_Down => s.step(0, 6),
            Keysym::Page_Up => s.step(0, -6),
            Keysym::Tab | Keysym::ISO_Left_Tab => s.toggle_all(),
            Keysym::BackSpace => s.backspace(self.mods.ctrl),
            _ if self.mods.ctrl || self.mods.logo => {}
            _ => s.type_text(ev.utf8.as_deref().unwrap_or("")),
        }
        self.act(todo);
        self.draw();
    }
}

impl LayerShellHandler for StartMenu {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.exit = true;
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface, _: LayerSurfaceConfigure, _: u32) {
        if !std::mem::replace(&mut self.configured, true) {
            let m = &nocta_design::tokens().motion;
            self.rise = Anim::new(0.0, 1.0, m.open, m.ease_spring);
            self.start.begin();
            self.draw();
        }
    }
}

impl KeyboardHandler for StartMenu {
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
        // Klick woandershin schließt
        self.exit |= self.had_focus;
    }
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, ev: KeyEvent) {
        self.key(ev);
    }
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, m: Modifiers, _: u32) {
        self.mods = m;
    }
}

impl PointerHandler for StartMenu {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            let (x, y) = (ev.position.0 as f32, ev.position.1 as f32);
            match ev.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => self.start.motion(x, y),
                PointerEventKind::Leave { .. } => self.start.leave(),
                PointerEventKind::Press { button: 0x110, .. } => self.start.press(x, y),
                PointerEventKind::Release { button: 0x110, .. } => {
                    let d = self.start.release(x, y);
                    self.act(d);
                }
                PointerEventKind::Press { button: 0x111, .. } => self.start.context(x, y),
                PointerEventKind::Axis { vertical, .. } if vertical.absolute != 0.0 => {
                    // Eine Raste des Mausrads (15) blättert gut zwei Zeilen
                    self.start.wheel(vertical.absolute as f32 * if vertical.discrete != 0 { 6.0 } else { 1.0 });
                }
                _ => {}
            }
        }
        self.draw();
    }
}

impl SeatHandler for StartMenu {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Keyboard && self.keyboard.is_none() {
            // Mit Wiederholung: Pfeile und Rücktaste lassen sich halten
            let repeat = Box::new(|a: &mut StartMenu, _: &wl_keyboard::WlKeyboard, ev: KeyEvent| a.key(ev));
            self.keyboard = self.seat_state.get_keyboard_with_repeat(qh, &seat, None, self.handle.clone(), repeat).ok();
        }
        if cap == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seat_state.get_pointer(qh, &seat).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, _: Capability) {}
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl CompositorHandler for StartMenu {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, factor: i32) {
        if self.scale != factor.clamp(1, 3) {
            self.scale = factor.clamp(1, 3);
            self.draw();
        }
    }
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        self.frame_pending = false;
        self.draw();
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for StartMenu {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl ShmHandler for StartMenu {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for StartMenu {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(StartMenu);
delegate_output!(StartMenu);
delegate_shm!(StartMenu);
delegate_seat!(StartMenu);
delegate_keyboard!(StartMenu);
delegate_pointer!(StartMenu);
delegate_layer!(StartMenu);
delegate_registry!(StartMenu);
