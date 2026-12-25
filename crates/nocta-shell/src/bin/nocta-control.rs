//! nocta-control: Kontrollzentrum (wlr-layer-shell Overlay, Namensraum `nocta-control`,
//! oben rechts unter der Systemleiste). Öffnen/Schließen per Klick auf die rechte Seite der
//! Leiste (IPC `toggle`). Esc oder Klick außerhalb schließt.

use nocta_design::motion::Anim;
use nocta_shell::control::{self, Hit, State, Tile, WIDTH};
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

struct Control {
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,
    shm: Shm,
    pool: SlotPool,
    layer: LayerSurface,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    state: State,
    hover: Option<Hit>,
    /// Hover füllt sich schnell (Feder) und klingt weich aus
    tiles: [TileAnim; 2],
    mute_anim: Anim,
    /// Bluetooth schaltet im Hintergrund (Sekunden): so lange den gewünschten Zustand zeigen
    bluetooth_target: Option<(bool, std::time::Instant)>,
    /// Regler: Dehnung (je nach Zieh-Tempo) und rollende Zahl, je [Lautstärke, Helligkeit]
    sliders: [SliderAnim; 2],
    frame_pending: bool,
    qh: QueueHandle<Control>,
    dragging: Option<Hit>,
    size: (u32, u32),
    configured: bool,
    had_focus: bool,
    exit: bool,
}

/// Bewegungszustand einer Kachel: Schweben, Füllung, Zahnrad
struct TileAnim {
    lift: Anim,
    fill: Anim,
    gear: Anim,
}

impl Default for TileAnim {
    fn default() -> Self {
        TileAnim { lift: Anim::still(0.0), fill: Anim::still(0.0), gear: Anim::still(0.0) }
    }
}

impl TileAnim {
    /// Ziele nach dem, was unter dem Zeiger liegt; Werte für dieses Bild
    fn frame(&mut self, tile: Tile, hover: Option<Hit>) -> control::TileHover {
        let m = &nocta_design::tokens().motion;
        let gear = hover == Some(Hit::TileSettings(tile));
        let on = gear || hover == Some(Hit::Tile(tile));
        let target = |on: bool| if on { 1.0 } else { 0.0 };
        self.lift.retarget(target(on), m.normal, m.ease_out);
        // Farbe fliegt erst langsam, dann schnell ein; beim Verlassen weich zurück. Über dem
        // Zahnrad bleibt sie weg: Der Klick schaltet dort nicht um
        if on && !gear {
            self.fill.retarget(1.0, m.slow, m.ease_accelerate);
        } else {
            self.fill.retarget(0.0, m.normal, m.ease_out);
        }
        self.gear.retarget(target(gear), m.normal, m.ease_out);
        control::TileHover { lift: self.lift.value(), fill: self.fill.value(), gear: self.gear.value() }
    }

    fn done(&self) -> bool {
        self.lift.done() && self.fill.done() && self.gear.done()
    }
}

/// Bewegungszustand eines Reglers
struct SliderAnim {
    stretch: Anim,
    last: Option<(std::time::Instant, f32)>,
    shown: Option<u32>,
    roll: Option<(u32, Anim)>,
}

impl Default for SliderAnim {
    fn default() -> Self {
        SliderAnim { stretch: Anim::still(0.0), last: None, shown: None, roll: None }
    }
}

impl SliderAnim {
    /// Neuer Wert beim Ziehen: Dehnung folgt dem Tempo (Pegel je Sekunde)
    fn dragged(&mut self, level: f32) {
        let now = std::time::Instant::now();
        if let Some((t, l)) = self.last {
            let dt = now.duration_since(t).as_secs_f32().max(0.004);
            let v = (level - l) / dt;
            let m = &nocta_design::tokens().motion;
            self.stretch = Anim::new(self.stretch.value(), (v / 2.5).clamp(-1.0, 1.0), m.press, m.ease_out);
        }
        self.last = Some((now, level));
    }

    fn released(&mut self) {
        self.last = None;
    }

    /// Werte für dieses Bild; true, solange etwas läuft
    fn frame(&mut self, level: f32) -> (control::SliderMotion, bool) {
        let m = &nocta_design::tokens().motion;
        // Dehnung federt zurück, sobald das Tempo-Ziel erreicht ist
        if self.stretch.done() && self.stretch.to.abs() > 0.01 {
            self.stretch.retarget(0.0, m.open, m.ease_spring);
        }
        let pct = (level * 100.0).round() as u32;
        match self.shown {
            Some(old) if old != pct => {
                // Wert springt weiter, während noch gerollt wird: ab dem bisher gezeigten Wert
                self.roll = Some((old, Anim::new(0.0, 1.0, m.normal, m.ease_out)));
            }
            _ => {}
        }
        self.shown = Some(pct);
        if self.roll.as_ref().is_some_and(|(_, a)| a.done()) {
            self.roll = None;
        }
        let motion = control::SliderMotion { stretch: self.stretch.value(), roll: self.roll.as_ref().map(|(o, a)| (*o, a.value())) };
        (motion, !self.stretch.done() || self.stretch.to.abs() > 0.01 || self.roll.is_some())
    }
}

impl Control {
    fn resize_if_needed(&mut self) -> bool {
        let want = (WIDTH as u32, control::height(&self.state) as u32);
        if want != self.size {
            self.size = want;
            self.layer.set_size(want.0, want.1);
            self.layer.commit();
            self.configured = false;
            return true;
        }
        false
    }

    fn draw(&mut self) {
        if self.resize_if_needed() || !self.configured {
            return;
        }
        let m = &nocta_design::tokens().motion;
        let target = |on: bool| if on { 1.0 } else { 0.0 };
        let mute_on = matches!(self.hover, Some(Hit::Mute));
        let pick = |on: bool| if on { (m.hover, m.ease_out) } else { (m.normal, m.ease_out) };
        let tiles = [Tile::Wifi, Tile::Bluetooth].map(|t| self.tiles[t as usize].frame(t, self.hover));
        let (d, c) = pick(mute_on);
        self.mute_anim.retarget(target(mute_on), d, c);
        let vol = self.state.volume.as_ref().map(|v| v.level.min(1.0)).unwrap_or(0.0);
        let bri = self.state.brightness.unwrap_or(0.0);
        let (vm, va) = self.sliders[0].frame(vol);
        let (bm, ba) = self.sliders[1].frame(bri);
        let amount = control::HoverAmount {
            tiles,
            mute: self.mute_anim.value(),
            volume: vm,
            brightness: bm,
            power: match self.hover {
                Some(Hit::Power(i)) => Some(i),
                _ => None,
            },
            app_mute: match self.hover {
                Some(Hit::AppMute(i)) => Some(i),
                _ => None,
            },
        };
        let animating = !self.tiles.iter().all(TileAnim::done) || !self.mute_anim.done() || va || ba;
        let px = control::render(&self.state, amount);
        let (w, h) = (self.size.0 as i32, self.size.1 as i32);
        let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
        canvas[..px.len()].copy_from_slice(&px); // Slot ist auf 64 Byte aufgerundet
        let s = self.layer.wl_surface();
        s.damage_buffer(0, 0, w, h);
        if animating && !self.frame_pending {
            s.frame(&self.qh, s.clone()); // weiterzeichnen, solange der Hover sich füllt
            self.frame_pending = true;
        }
        if buffer.attach_to(s).is_ok() {
            self.layer.commit();
        }
    }

    fn apply(&mut self, h: Hit, release: bool) {
        let ok = match h {
            Hit::Tile(Tile::Wifi) if release => control::set_wifi(!self.state.wifi.as_ref().is_some_and(|w| w.enabled)),
            Hit::Tile(Tile::Bluetooth) if release => {
                let on = !self.state.bluetooth.as_ref().is_some_and(|b| b.enabled);
                self.bluetooth_target = Some((on, std::time::Instant::now()));
                // Eigener Prozess: Einschalten dauert, und bei abgeschaltetem Dienst fragt polkit nach
                nocta_shell::live::spawn("nocta-ctl", &["set", "bluetooth", if on { "on" } else { "off" }])
            }
            Hit::TileSettings(t) if release => {
                self.exit = true;
                nocta_shell::live::spawn("nocta-settings", &["--page", t.page()])
            }
            Hit::Mute if release => control::toggle_mute(),
            Hit::Volume(v) => {
                self.sliders[0].dragged(v);
                if let Some(vol) = &mut self.state.volume {
                    vol.level = v; // sofort zeigen, Backend folgt
                }
                control::set_volume(v)
            }
            Hit::AppVolume(i, v) => match self.state.apps.get_mut(i) {
                Some(a) => {
                    a.level = v;
                    nocta_shell::audio::set_volume(&a.id.to_string(), v)
                }
                None => true,
            },
            Hit::AppMute(i) if release => self.state.apps.get(i).is_some_and(|a| nocta_shell::audio::set_mute(&a.id.to_string(), None)),
            Hit::Power(i) if release => {
                // Kontrollzentrum zuerst schließen, damit es nach dem Aufwachen nicht offen steht
                self.exit = true;
                control::power(control::POWER[i].1)
            }
            Hit::Brightness(v) => {
                self.sliders[1].dragged(v);
                self.state.brightness = Some(v);
                let ok = control::set_brightness(v);
                if !ok {
                    // Nichts vortäuschen: Regler springt auf die echte Helligkeit zurück
                    self.state.brightness = control::read_backlight(std::path::Path::new("/"));
                }
                ok
            }
            _ => true,
        };
        if !ok {
            eprintln!("nocta-control: Einstellung {h:?} fehlgeschlagen");
        }
        if release {
            self.sliders.iter_mut().for_each(SliderAnim::released);
            self.state = self.read();
        }
        self.draw();
    }

    fn read(&mut self) -> State {
        let mut s = control::read();
        if let (Some((on, since)), Some(b)) = (self.bluetooth_target, &mut s.bluetooth) {
            if b.enabled == on || since.elapsed() > Duration::from_secs(8) {
                self.bluetooth_target = None;
            } else {
                b.enabled = on;
            }
        }
        s
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Einstellungen → Animationen: Bereich „Dock, Leiste, Starter und Kontrollzentrum“
    nocta_design::motion::set_area("shell");
    let conn = Connection::connect_to_env().map_err(|e| format!("keine Wayland-Verbindung: {e}"))?;
    let (globals, event_queue) = registry_queue_init(&conn)?;
    let qh: QueueHandle<Control> = event_queue.handle();
    let compositor = CompositorState::bind(&globals, &qh).map_err(|_| "wl_compositor fehlt")?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|_| "wlr-layer-shell fehlt")?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| "wl_shm fehlt")?;
    let surface = compositor.create_surface(&qh);
    let layer = layer_shell.create_layer_surface(&qh, surface, Layer::Overlay, Some("nocta-control"), None);
    let t = nocta_design::tokens();
    let m = t.spacing("sm") as i32;
    layer.set_anchor(Anchor::TOP | Anchor::RIGHT);
    layer.set_margin(m + t.panel.height as i32 + m, m, 0, 0);
    layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
    layer.set_exclusive_zone(-1); // Abstand vom Bildschirmrand, nicht von der Leiste
    let state = control::read();
    let size = (WIDTH as u32, control::height(&state) as u32);
    layer.set_size(size.0, size.1);
    layer.commit();

    let mut c = Control {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        seat_state: SeatState::new(&globals, &qh),
        pool: SlotPool::new((WIDTH * 400 * 4) as usize, &shm)?,
        shm,
        layer,
        keyboard: None,
        pointer: None,
        state,
        hover: None,
        tiles: Default::default(),
        mute_anim: Anim::still(0.0),
        bluetooth_target: None,
        sliders: Default::default(),
        frame_pending: false,
        qh: qh.clone(),
        dragging: None,
        size,
        configured: false,
        had_focus: false,
        exit: false,
    };
    let mut event_loop: EventLoop<Control> = EventLoop::try_new()?;
    WaylandSource::new(conn, event_queue).insert(event_loop.handle()).map_err(|e| format!("Wayland-Quelle: {e}"))?;
    event_loop
        .handle()
        .insert_source(Timer::from_duration(Duration::from_secs(1)), |_, _, c: &mut Control| {
            if c.dragging.is_none() {
                let s = c.read();
                if s != c.state {
                    c.state = s;
                    c.draw();
                }
            }
            TimeoutAction::ToDuration(Duration::from_secs(1))
        })
        .map_err(|e| format!("Timer: {e}"))?;
    while !c.exit {
        event_loop.dispatch(Duration::from_millis(1000), &mut c)?;
    }
    Ok(())
}

impl LayerShellHandler for Control {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.exit = true;
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface, _: LayerSurfaceConfigure, _: u32) {
        self.configured = true;
        self.draw();
    }
}

impl KeyboardHandler for Control {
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
            self.exit = true;
        }
    }
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, ev: KeyEvent) {
        if ev.keysym == Keysym::Escape {
            self.exit = true;
        }
    }
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: Modifiers, _: u32) {}
}

impl PointerHandler for Control {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            let h = control::hit(&self.state, ev.position.0 as f32, ev.position.1 as f32);
            match ev.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    match (self.dragging, h) {
                        (Some(Hit::Volume(_)), Some(Hit::Volume(v))) => self.apply(Hit::Volume(v), false),
                        (Some(Hit::Brightness(_)), Some(Hit::Brightness(v))) => self.apply(Hit::Brightness(v), false),
                        (Some(Hit::AppVolume(a, _)), Some(Hit::AppVolume(b, v))) if a == b => self.apply(Hit::AppVolume(b, v), false),
                        _ => {}
                    }
                    let kind = |x: Option<Hit>| x.map(|h| std::mem::discriminant(&h));
                    let differs = match (h, self.hover) {
                        (Some(Hit::Power(a)), Some(Hit::Power(b))) => a != b,
                        (Some(Hit::AppMute(a)), Some(Hit::AppMute(b))) => a != b,
                        (Some(Hit::Tile(a)), Some(Hit::Tile(b))) => a != b,
                        (Some(Hit::TileSettings(a)), Some(Hit::TileSettings(b))) => a != b,
                        _ => kind(h) != kind(self.hover),
                    };
                    if differs {
                        self.hover = h;
                        self.draw();
                    }
                }
                PointerEventKind::Leave { .. } => {
                    self.hover = None;
                    self.draw();
                }
                PointerEventKind::Press { button: 0x110, .. } => {
                    self.dragging = h;
                    if let Some(h @ (Hit::Volume(_) | Hit::Brightness(_) | Hit::AppVolume(..))) = h {
                        self.apply(h, false);
                    }
                }
                PointerEventKind::Release { button: 0x110, .. } => {
                    if let Some(start) = self.dragging.take() {
                        let end = match (start, h) {
                            (Hit::Volume(_), Some(Hit::Volume(v))) => Hit::Volume(v),
                            (Hit::Brightness(_), Some(Hit::Brightness(v))) => Hit::Brightness(v),
                            (Hit::AppVolume(a, _), Some(Hit::AppVolume(b, v))) if a == b => Hit::AppVolume(b, v),
                            (Hit::Power(a), Some(Hit::Power(b))) if a != b => continue,
                            (Hit::Tile(a), Some(Hit::Tile(b))) | (Hit::TileSettings(a), Some(Hit::TileSettings(b))) if a != b => continue,
                            (s, Some(e)) if std::mem::discriminant(&s) == std::mem::discriminant(&e) => e,
                            _ => continue,
                        };
                        self.apply(end, true);
                    }
                }
                _ => {}
            }
        }
    }
}

impl SeatHandler for Control {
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

impl CompositorHandler for Control {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        self.frame_pending = false;
        self.draw();
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for Control {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl ShmHandler for Control {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for Control {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(Control);
delegate_output!(Control);
delegate_shm!(Control);
delegate_seat!(Control);
delegate_keyboard!(Control);
delegate_pointer!(Control);
delegate_layer!(Control);
delegate_registry!(Control);
