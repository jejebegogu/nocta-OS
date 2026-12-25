//! nocta-launcher: Startmenü (menu.rs; Super antippen oder Super+Leertaste) und die beiden
//! Auswahllisten `--zwischenablage` (Verlauf, Super+V) und `--emoji` (Super+.), siehe picker.rs.
//! Alle sind wlr-layer-shell-Overlays mit Namensraum `nocta-launcher` und exklusiver Tastatur.

mod menu;

use nocta_design::motion::Anim;
use nocta_shell::clipboard;
use nocta_shell::clipview::{self, ClipView};
use nocta_shell::desktop::App;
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
use std::time::{Duration, SystemTime};
use tiny_skia::Pixmap;

/// Abstand vom oberen Bildschirmrand
const MARGIN: i32 = 140;

struct Launcher {
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,
    shm: Shm,
    pool: SlotPool,
    layer: Option<LayerSurface>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    apps: Vec<App>,
    /// Zwischenablage-Verlauf (Super+V) oder Emoji (Super+.)
    mode: picker::Mode,
    /// Liste des Verlaufs (nur bei Super+V) und der Stand des Ordners, den sie zeigt
    clip: Option<ClipView>,
    clip_seen: Option<SystemTime>,
    scale: i32,
    icons: HashMap<String, Pixmap>,
    query: String,
    selected: usize,
    /// Gleitende Position der Auswahlmarke (in Zeilen)
    sel_anim: Anim,
    frame_pending: bool,
    qh: QueueHandle<Launcher>,
    first: usize,
    /// Angefangene Zeile beim Scrollen mit zwei Fingern
    scroll_acc: f64,
    configured: bool,
    had_focus: bool,
    exit: bool,
}

impl Launcher {
    fn hits(&self) -> Vec<usize> {
        let found = picker::search_ordered(&self.apps, &self.query);
        found.iter().map(|a| self.apps.iter().position(|b| b.id == a.id).unwrap()).collect()
    }

    fn draw(&mut self) {
        if !self.configured {
            return;
        }
        if let Some(v) = &mut self.clip {
            let (c, moving) = v.draw(self.scale as f32);
            let (w, h) = (c.pm.width() as i32, c.pm.height() as i32);
            self.show(&c.into_argb(), (w, h), self.scale, moving);
            return;
        }
        let idx = self.hits();
        self.selected = self.selected.min(idx.len().saturating_sub(1));
        self.first = launcher::scroll(self.selected, self.first);
        for &i in idx.iter().skip(self.first).take(ROWS) {
            let a = &self.apps[i];
            let mode = self.mode;
            self.icons.entry(a.id.clone()).or_insert_with(|| match mode {
                picker::Mode::Emoji => picker::emoji_icon(&a.id, ICON),
                _ => icons::fallback("Z", ICON),
            });
        }
        let fallback = icons::fallback("?", ICON);
        let hits: Vec<(&App, &Pixmap)> =
            idx.iter().map(|&i| (&self.apps[i], self.icons.get(&self.apps[i].id).unwrap_or(&fallback))).collect();
        let m = &nocta_design::tokens().motion;
        self.sel_anim.retarget(self.selected as f32, m.normal, m.ease_out);
        let px = launcher::render_with(self.mode.placeholder(), &self.query, &hits, self.selected, self.sel_anim.value(), self.first, true);
        let moving = !self.sel_anim.done();
        self.show(&px, (WIDTH, launcher::height()), 1, moving);
    }

    fn show(&mut self, px: &[u8], (w, h): (i32, i32), scale: i32, moving: bool) {
        let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
        canvas[..px.len()].copy_from_slice(px); // Slot ist auf 64 Byte aufgerundet
        let Some(layer) = &self.layer else { return };
        let s = layer.wl_surface();
        s.set_buffer_scale(scale);
        s.damage_buffer(0, 0, w, h);
        if moving && !self.frame_pending {
            s.frame(&self.qh, s.clone()); // weiterzeichnen, solange die Marke gleitet
            self.frame_pending = true;
        }
        if buffer.attach_to(s).is_ok() {
            layer.commit();
        }
    }

    /// Gewählten Eintrag des Verlaufs in die Zwischenablage legen
    fn take(&mut self) {
        let Some(e) = self.clip.as_ref().and_then(ClipView::chosen) else { return };
        match clipboard::copy(e) {
            Ok(()) => picker::copied(),
            Err(e) => eprintln!("nocta-launcher: nicht kopiert: {e}"),
        }
        self.exit = true;
    }

    /// Verlauf neu lesen, wenn sich sein Ordner geändert hat
    fn refresh(&mut self) {
        let (Some(v), Some(dir)) = (&mut self.clip, clipboard::dir()) else { return };
        let now = dir.metadata().and_then(|m| m.modified()).ok();
        if now != self.clip_seen {
            self.clip_seen = now;
            v.reload(clipboard::load(&dir));
            self.draw();
        }
    }

    fn launch(&mut self, row: usize) {
        if let Some(&i) = self.hits().get(row) {
            if let Err(e) = picker::choose(self.mode, &self.apps[i]) {
                eprintln!("nocta-launcher: {} fehlgeschlagen: {e}", self.apps[i].name);
            }
            self.exit = true;
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Einstellungen → Animationen: Bereich „Dock, Leiste, Starter und Kontrollzentrum“
    nocta_design::motion::set_area("shell");
    let mode = picker::Mode::from_args(&std::env::args().skip(1).collect::<Vec<_>>());
    let query = std::env::args().skip(1).find(|a| !a.starts_with("--")).unwrap_or_default();
    if mode == picker::Mode::Apps {
        return menu::run(query);
    }
    let conn = Connection::connect_to_env().map_err(|e| format!("keine Wayland-Verbindung: {e}"))?;
    let (globals, mut event_queue) = registry_queue_init(&conn)?;
    let qh: QueueHandle<Launcher> = event_queue.handle();
    let compositor = CompositorState::bind(&globals, &qh).map_err(|_| "wl_compositor fehlt")?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|_| "wlr-layer-shell fehlt")?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| "wl_shm fehlt")?;
    let mut l = Launcher {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        seat_state: SeatState::new(&globals, &qh),
        pool: SlotPool::new((WIDTH * launcher::height() * 4 * 2) as usize, &shm)?,
        shm,
        layer: None,
        keyboard: None,
        pointer: None,
        apps: picker::load(mode),
        mode,
        clip: None,
        clip_seen: None,
        scale: 1,
        icons: HashMap::new(),
        query,
        selected: 0,
        sel_anim: Anim::still(0.0),
        frame_pending: false,
        qh: qh.clone(),
        first: 0,
        scroll_acc: 0.0,
        configured: false,
        had_focus: false,
        exit: false,
    };
    let (mut height, mut output) = (launcher::height(), None);
    if mode == picker::Mode::Clipboard {
        // Läuft das Sammeln noch nicht (oder nicht mehr), beginnt es jetzt
        nocta_shell::live::spawn("nocta-ctl", &["clipboard", "watch"]);
        // Bildschirme müssen bekannt sein: Bilder sollen scharf sein und die Liste ganz daraufpassen
        event_queue.roundtrip(&mut l)?;
        event_queue.roundtrip(&mut l)?;
        height = clipview::HEIGHT;
        if let Some((name, room)) = menu::room() {
            height = height.min(room.screen.1 - MARGIN - 40).max(launcher::height());
            output = l.output_state.outputs().find(|o| l.output_state.info(o).is_some_and(|i| i.name.as_deref() == Some(name.as_str())));
        }
        l.scale = output.as_ref().and_then(|o| l.output_state.info(o)).map_or(1, |i| i.scale_factor).clamp(1, 3);
        l.clip = Some(ClipView::new(Vec::new(), l.query.clone(), height));
        l.refresh();
    }
    let surface = compositor.create_surface(&qh);
    let layer = layer_shell.create_layer_surface(&qh, surface, Layer::Overlay, Some("nocta-launcher"), output.as_ref());
    // Oben mittig im oberen Drittel (wie eine Suchleiste), nicht exakt zentriert
    layer.set_anchor(Anchor::TOP);
    layer.set_margin(MARGIN, 0, 0, 0);
    layer.set_size(WIDTH as u32, height as u32);
    layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
    layer.set_exclusive_zone(-1); // Abstand vom Bildschirmrand, nicht von der Leiste
    layer.commit();

    l.layer = Some(layer);
    let mut event_loop: EventLoop<Launcher> = EventLoop::try_new()?;
    WaylandSource::new(conn, event_queue).insert(event_loop.handle()).map_err(|e| format!("Wayland-Quelle: {e}"))?;
    while !l.exit {
        event_loop.dispatch(Duration::from_millis(500), &mut l)?;
        l.refresh();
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
        if let Some(v) = &mut self.clip {
            match ev.keysym {
                Keysym::Escape => self.exit = true,
                Keysym::Return | Keysym::KP_Enter => return self.take(),
                Keysym::Down => v.step(1),
                Keysym::Up => v.step(-1),
                Keysym::Page_Down => v.step(4),
                Keysym::Page_Up => v.step(-4),
                Keysym::BackSpace => v.backspace(),
                _ => v.type_text(ev.utf8.as_deref().unwrap_or("")),
            }
            return self.draw();
        }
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
        if let Some(v) = &mut self.clip {
            let mut take = false;
            for ev in events {
                let y = ev.position.1 as f32;
                match ev.kind {
                    PointerEventKind::Motion { .. } | PointerEventKind::Enter { .. } => _ = v.point(y),
                    PointerEventKind::Release { button: 0x110, .. } => take |= v.point(y),
                    PointerEventKind::Axis { vertical, .. } => {
                        // Eine Raste des Mausrads ist 15
                        v.wheel(vertical.absolute as f32 * if vertical.discrete != 0 { 6.0 } else { 1.0 });
                        v.point(y);
                    }
                    _ => {}
                }
            }
            return if take { self.take() } else { self.draw() };
        }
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
                    // Mausrad: eine Zeile je Raste; zwei Finger: so weit wie der Weg
                    let step = if vertical.discrete != 0 {
                        vertical.discrete as isize
                    } else {
                        self.scroll_acc += vertical.absolute / launcher::ROW_H as f64;
                        let whole = self.scroll_acc.trunc();
                        self.scroll_acc -= whole;
                        whole as isize
                    };
                    self.first = self.first.saturating_add_signed(step).min(max_first);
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
