//! Wayland-Anbindung für user32 (W6): jedes sichtbare Top-Level-Fenster eines Windows-Programms
//! ist ein xdg_toplevel mit Server-Dekoration (Nocta-Chrom). Die Handler hier sammeln nur
//! Ereignisse; user32 übersetzt sie in Windows-Nachrichten.

use smithay_client_toolkit::data_device_manager::{
    data_device::{DataDevice, DataDeviceHandler},
    data_offer::{DataOfferHandler, DragOffer},
    data_source::{CopyPasteSource, DataSourceHandler},
    DataDeviceManagerState, WritePipe,
};
use smithay_client_toolkit::reexports::client::protocol::{wl_data_device::WlDataDevice, wl_data_source::WlDataSource};
use smithay_client_toolkit::reexports::client::{
    delegate_noop,
    globals::registry_queue_init,
    protocol::{wl_keyboard, wl_output, wl_pointer, wl_region, wl_seat, wl_shm, wl_subcompositor, wl_subsurface, wl_surface},
    Connection, EventQueue, Proxy, QueueHandle,
};
use smithay_client_toolkit::reexports::protocols::xdg::shell::client::xdg_surface as xdg_surface_proto;
use smithay_client_toolkit::reexports::protocols::xdg::shell::client::xdg_toplevel::ResizeEdge;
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
            window::{DecorationMode, Window, WindowConfigure, WindowDecorations, WindowHandler},
            XdgPositioner, XdgShell,
        },
        WaylandSurface,
    },
    shm::{
        slot::{Buffer, SlotPool},
        Shm, ShmHandler,
    },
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
        maximized: bool,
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
    /// Popup darf jetzt Inhalt zeigen; (x, y) ist seine Lage auf der Elternfläche
    PopupConfigure {
        surface: u32,
        x: i32,
        y: i32,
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

/// So viele Bilder einer Fläche darf der Compositor gleichzeitig halten. Ohne Grenze wächst der gemeinsame Speicher,
/// wenn ein Programm schneller zeichnet, als der Compositor nachkommt, bis über die 2 GiB, die Wayland zulässt.
const IN_FLIGHT: usize = 3;

/// Bilder einer Fläche, die unterwegs sind
struct Frames {
    surface: wl_surface::WlSurface,
    sent: Vec<Buffer>,
    /// Jüngstes Bild (Breite, Höhe, 0xAARRGGBB), wenn schon [`IN_FLIGHT`] unterwegs sind; ältere wartende verfallen
    waiting: Option<(u32, u32, Vec<u32>)>,
}

pub struct State {
    registry: RegistryState,
    seat_state: SeatState,
    output_state: OutputState,
    shm: Shm,
    pool: Option<SlotPool>,
    /// Je Fläche: was der Compositor noch liest und das Bild, das deshalb warten muss
    frames: Vec<Frames>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    keyboard_surface: u32,
    pub events: Vec<Event>,
    seat: Option<wl_seat::WlSeat>,
    /// Serial der letzten Eingabe (für Popup-Grabs)
    last_serial: u32,
    /// Zwischenablage (wl_data_device); fehlt, wenn der Compositor sie nicht anbietet
    data_manager: Option<DataDeviceManagerState>,
    data_device: Option<DataDevice>,
    /// Eigene Auswahl: Quelle und Text, den wir auf Anfrage liefern
    clip_source: Option<CopyPasteSource>,
    clip_text: Option<String>,
    /// Text wartet auf Tastaturfokus, um angeboten zu werden
    clip_pending: bool,
}

impl State {
    fn frames_of(&mut self, s: &wl_surface::WlSurface) -> &mut Frames {
        self.frames.retain(|f| f.surface.is_alive());
        let at = self.frames.iter().position(|f| f.surface == *s).unwrap_or_else(|| {
            self.frames.push(Frames { surface: s.clone(), sent: Vec::new(), waiting: None });
            self.frames.len() - 1
        });
        let f = &mut self.frames[at];
        f.sent.retain(|b| b.slot().has_active_buffers());
        f
    }

    /// Wartende Bilder, für die der Compositor inzwischen etwas freigegeben hat
    fn take_ready(&mut self) -> Vec<(wl_surface::WlSurface, (u32, u32, Vec<u32>))> {
        self.frames.retain(|f| f.surface.is_alive());
        self.frames
            .iter_mut()
            .filter(|f| f.waiting.is_some())
            .filter_map(|f| {
                f.sent.retain(|b| b.slot().has_active_buffers());
                let next = (f.sent.len() < IN_FLIGHT).then(|| f.waiting.take())??;
                Some((f.surface.clone(), next))
            })
            .collect()
    }

    fn send_frame(&mut self, s: &wl_surface::WlSurface, pixels: impl Iterator<Item = u32>, w: u32, h: u32) -> Result<(), String> {
        let need = w as usize * h as usize * 4;
        let pool = match &mut self.pool {
            Some(p) => p,
            None => self.pool.insert(SlotPool::new(need.max(1 << 20), &self.shm).map_err(|e| e.to_string())?),
        };
        let (buffer, canvas) =
            pool.create_buffer(w as i32, h as i32, (w * 4) as i32, wl_shm::Format::Argb8888).map_err(|e| e.to_string())?;
        for (dst, src) in canvas.chunks_exact_mut(4).zip(pixels) {
            dst.copy_from_slice(&src.to_le_bytes());
        }
        s.damage_buffer(0, 0, w as i32, h as i32);
        buffer.attach_to(s).map_err(|e| e.to_string())?;
        s.commit();
        self.frames_of(s).sent.push(buffer);
        Ok(())
    }

    fn offer_selection(&mut self, qh: &QueueHandle<Self>) {
        if let (Some(m), Some(d)) = (self.data_manager.as_ref(), self.data_device.as_ref()) {
            let src = m.create_copy_paste_source(qh, TEXT_MIMES);
            src.set_selection(d, self.last_serial);
            self.clip_source = Some(src);
        }
    }
}

/// MIME-Typen für Text in der Zwischenablage, bevorzugte zuerst
const TEXT_MIMES: [&str; 4] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT"];

pub struct Wl {
    pub conn: Connection,
    pub queue: EventQueue<State>,
    pub qh: QueueHandle<State>,
    pub state: State,
    compositor: CompositorState,
    subcompositor: Option<wl_subcompositor::WlSubcompositor>,
    xdg: XdgShell,
}

/// Fläche, die ein Grafiktreiber (Vulkan) selbst füllt. Sie liegt als Unterfläche über der
/// Clientfläche des Windows-Fensters und überlebt dessen Verbergen: Der Treiber hält sie, bis das
/// Programm seine Grafikfläche schließt.
pub struct GpuSurface {
    pub surface: wl_surface::WlSurface,
    sub: Option<wl_subsurface::WlSubsurface>,
    parent: u32,
    pos: (i32, i32),
}
impl GpuSurface {
    /// Zeiger auf das `wl_surface` der C-Bibliothek
    pub fn ptr(&self) -> usize {
        self.surface.id().as_ptr() as usize
    }
    /// Vom Fenster lösen (verborgen oder geschlossen); die Fläche selbst bleibt bestehen
    pub fn detach(&mut self) {
        if let Some(s) = self.sub.take() {
            s.destroy();
        }
    }
    pub fn destroy(mut self) {
        self.detach();
        self.surface.destroy();
    }
}

pub fn surface_id(s: &wl_surface::WlSurface) -> u32 {
    s.id().protocol_id()
}

/// Titel ohne die unsichtbaren Zeichen für die Schreibrichtung, mit denen Programme ihn gern einfassen. Schriften ohne sie
/// zeigen dort Kästchen; das Programm selbst bekommt seinen Titel unverändert zurück.
pub fn visible_title(t: &str) -> String {
    t.chars().filter(|&c| !direction_mark(c)).collect()
}
/// Unsichtbare Steuerzeichen für die Schreibrichtung (Unicode, Eigenschaft Bidi_Control ohne U+061C)
pub fn direction_mark(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Das Programm zeichnet Titel und Knöpfe selbst: Nocta lässt seinen Rahmen weg (D-094)
pub fn own_title(w: &Window) {
    w.request_decoration_mode(Some(DecorationMode::Client));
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
            frames: Vec::new(),
            events: Vec::new(),
            seat: None,
            last_serial: 0,
            data_manager: DataDeviceManagerState::bind(&globals, &qh).ok(),
            data_device: None,
            clip_source: None,
            clip_text: None,
            clip_pending: false,
        };
        let subcompositor = globals.bind(&qh, 1..=1, ()).ok();
        let mut wl = Wl { conn, queue, qh, state, compositor, subcompositor, xdg };
        // Sitze/Ausgaben kennenlernen
        wl.queue.roundtrip(&mut wl.state).map_err(|e| e.to_string())?;
        Ok(wl)
    }

    fn ensure_data_device(&mut self) -> bool {
        if self.state.data_device.is_none() {
            if let (Some(m), Some(seat)) = (self.state.data_manager.as_ref(), self.state.seat.as_ref()) {
                self.state.data_device = Some(m.get_data_device(&self.qh, seat));
                let _ = self.queue.roundtrip(&mut self.state);
            }
        }
        self.state.data_device.is_some()
    }

    /// Text als Auswahl anbieten (CloseClipboard nach SetClipboardData). `false`, wenn der
    /// Compositor keine Zwischenablage hat.
    pub fn set_clipboard_text(&mut self, text: String) -> bool {
        if !self.ensure_data_device() {
            return false;
        }
        self.state.clip_text = Some(text);
        if self.state.keyboard_surface == 0 {
            // Noch kein Fokus: beim nächsten keyboard.enter anbieten
            self.state.clip_pending = true;
            self.state.clip_source = None;
        } else {
            self.state.offer_selection(&self.qh);
        }
        let _ = self.conn.flush();
        true
    }

    /// Hält dieses Programm die aktuelle Auswahl?
    pub fn owns_clipboard(&self) -> bool {
        self.state.clip_source.is_some() || self.state.clip_pending
    }

    /// Text der aktuellen Auswahl eines anderen Programms (wartet höchstens 1 s auf die Daten)
    pub fn clipboard_text(&mut self) -> Option<String> {
        if !self.ensure_data_device() {
            return None;
        }
        // Die Auswahl sieht nur, wer den Tastaturfokus hat; ein eben geöffnetes Fenster bekommt
        // ihn kurz danach – bis zu 1 s darauf warten
        let deadline = std::time::Instant::now() + Duration::from_secs(1);
        loop {
            let _ = self.queue.roundtrip(&mut self.state);
            if self.state.keyboard_surface != 0 || std::time::Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if let Some(t) = self.state.clip_text.clone().filter(|_| self.state.clip_source.is_some() || self.state.clip_pending) {
            return Some(t);
        }
        let offer = self.state.data_device.as_ref()?.data().selection_offer()?;
        let mime = offer.with_mime_types(|ms| TEXT_MIMES.iter().find(|t| ms.iter().any(|m| m == *t)).map(|t| t.to_string()))?;
        let pipe = offer.receive(mime).ok()?;
        let _ = self.conn.flush();
        let fd = pipe.as_raw_fd();
        let mut out = Vec::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(1);
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return None;
            }
            let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
            // SAFETY: ein gültiger pollfd
            if unsafe { libc::poll(&mut p, 1, left.as_millis() as i32) } <= 0 {
                continue;
            }
            let mut buf = [0u8; 8192];
            // SAFETY: Puffer passender Größe
            let n = unsafe { libc::read(fd, buf.as_mut_ptr() as *mut _, buf.len()) };
            if n <= 0 {
                break;
            }
            out.extend_from_slice(&buf[..n as usize]);
        }
        Some(String::from_utf8_lossy(&out).into_owned())
    }

    pub fn create_window(&mut self, title: &str, app_id: &str, min: (u32, u32)) -> Window {
        let surface = self.compositor.create_surface(&self.qh);
        let w = self.xdg.create_window(surface, WindowDecorations::RequestServer, &self.qh);
        w.set_title(visible_title(title));
        w.set_app_id(app_id);
        w.set_min_size(Some(min));
        w.commit();
        w
    }

    /// Zeiger auf das `wl_display` der C-Bibliothek
    pub fn display_ptr(&self) -> usize {
        self.conn.backend().display_ptr() as usize
    }

    pub fn create_gpu_surface(&mut self) -> GpuSurface {
        let surface = self.compositor.create_surface(&self.qh);
        // Maus und Finger gehören dem Fenster darunter
        let region = self.compositor.wl_compositor().create_region(&self.qh, ());
        surface.set_input_region(Some(&region));
        region.destroy();
        GpuSurface { surface, sub: None, parent: 0, pos: (0, 0) }
    }

    /// Fläche an `pos` in ein Fenster setzen. Wirkt mit dem nächsten Commit des Fensters.
    pub fn place_gpu_surface(&mut self, g: &mut GpuSurface, parent: &wl_surface::WlSurface, pos: (i32, i32)) {
        let id = surface_id(parent);
        if g.parent != id {
            g.detach();
        }
        let new = g.sub.is_none();
        if new {
            let Some(sc) = &self.subcompositor else { return };
            let s = sc.get_subsurface(&g.surface, parent, &self.qh, ());
            // Der Treiber zeigt Bilder in seinem eigenen Takt
            s.set_desync();
            g.sub = Some(s);
            g.parent = id;
        }
        if let Some(s) = g.sub.as_ref().filter(|_| new || g.pos != pos) {
            s.set_position(pos.0, pos.1);
            g.pos = pos;
        }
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
        let popup = self.popup_on(parent, &pos)?;
        if let Some(seat) = &self.state.seat {
            popup.xdg_popup().grab(seat, self.state.last_serial);
        }
        popup.wl_surface().commit();
        let _ = self.conn.flush();
        Ok(popup)
    }

    fn popup_on(&mut self, parent: &xdg_surface_proto::XdgSurface, pos: &XdgPositioner) -> Result<Popup, String> {
        let surface = smithay_client_toolkit::compositor::Surface::new(&self.compositor, &self.qh).map_err(|e| e.to_string())?;
        Popup::from_surface(Some(parent), pos, &self.qh, surface, &self.xdg).map_err(|e| e.to_string())
    }

    /// Lage, die ein Programm selbst gewählt hat; am Bildschirmrand schiebt der Compositor es herein
    fn overlay_positioner(&self, (x, y): (i32, i32), (w, h): (i32, i32)) -> Result<XdgPositioner, String> {
        use smithay_client_toolkit::reexports::protocols::xdg::shell::client::xdg_positioner::{Anchor, ConstraintAdjustment, Gravity};
        let pos = XdgPositioner::new(&self.xdg).map_err(|e| e.to_string())?;
        pos.set_size(w.max(1), h.max(1));
        pos.set_anchor_rect(x, y, 1, 1);
        pos.set_anchor(Anchor::TopLeft);
        pos.set_gravity(Gravity::BottomRight);
        pos.set_constraint_adjustment(ConstraintAdjustment::SlideX | ConstraintAdjustment::SlideY);
        Ok(pos)
    }

    /// Popup für ein Fenster, das ein Programm selbst zeichnet, ohne Grab
    pub fn create_overlay(&mut self, parent: &xdg_surface_proto::XdgSurface, at: (i32, i32), size: (i32, i32)) -> Result<Popup, String> {
        let pos = self.overlay_positioner(at, size)?;
        let popup = self.popup_on(parent, &pos)?;
        popup.wl_surface().commit();
        let _ = self.conn.flush();
        Ok(popup)
    }

    /// Popup an eine andere Stelle setzen; `false`, wenn der Compositor das nicht kann
    pub fn move_overlay(&mut self, popup: &Popup, at: (i32, i32), size: (i32, i32)) -> bool {
        if popup.xdg_popup().version() < 3 {
            return false;
        }
        let Ok(pos) = self.overlay_positioner(at, size) else { return false };
        popup.xdg_popup().reposition(&pos, 0);
        let _ = self.conn.flush();
        true
    }

    /// Zeigt `pixels` (0x00RRGGBB, `w`×`h`) deckend auf einer beliebigen Surface an.
    pub fn present_surface(&mut self, s: &wl_surface::WlSurface, pixels: &[u32], w: u32, h: u32) -> Result<(), String> {
        self.present_with(s, pixels, w, h, |p| p | 0xFF00_0000)
    }

    /// Zeigt `pixels` an; `convert` macht daraus 0xAARRGGBB mit eingerechneter Deckkraft.
    pub fn present_with(
        &mut self,
        s: &wl_surface::WlSurface,
        pixels: &[u32],
        w: u32,
        h: u32,
        convert: impl Fn(u32) -> u32,
    ) -> Result<(), String> {
        if w == 0 || h == 0 {
            return Ok(());
        }
        self.read_releases();
        self.state.frames_of(s).waiting = None;
        self.send_waiting();
        let pixels = pixels.iter().map(|p| convert(*p));
        let f = self.state.frames_of(s);
        if f.sent.len() >= IN_FLIGHT {
            f.waiting = Some((w, h, pixels.collect()));
            return Ok(());
        }
        self.state.send_frame(s, pixels, w, h)?;
        let _ = self.conn.flush();
        Ok(())
    }

    /// Liest, was der Compositor geschickt hat, ohne zu warten: Ein Programm, das nur zeichnet und keine Nachrichten
    /// abholt, erführe sonst nie, welche Bilder wieder frei sind. Ereignisse bleiben für [`Wl::pump`] liegen.
    fn read_releases(&mut self) {
        if let Some(guard) = self.queue.prepare_read() {
            let mut fd = libc::pollfd { fd: guard.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: ein gültiger pollfd
            if unsafe { libc::poll(&mut fd, 1, 0) } > 0 {
                // Einen Fehler meldet das nächste pump
                let _ = guard.read();
            }
        }
    }

    /// Schickt wartende Bilder, für die wieder Platz ist
    fn send_waiting(&mut self) {
        let ready = self.state.take_ready();
        if ready.is_empty() {
            return;
        }
        for (s, (w, h, pixels)) in ready {
            if let Err(e) = self.state.send_frame(&s, pixels.into_iter(), w, h) {
                eprintln!("nocta-pe: Fensterinhalt nicht angezeigt: {e}");
            }
        }
        let _ = self.conn.flush();
    }

    /// Fenster ab dem letzten Mausklick vom Compositor verschieben (`None`) oder an einer Kante ziehen
    pub fn drag_window(&self, win: &Window, edge: Option<ResizeEdge>) -> bool {
        let Some(seat) = self.state.seat.as_ref() else { return false };
        match edge {
            None => win.move_(seat, self.state.last_serial),
            Some(e) => win.resize(seat, self.state.last_serial, e),
        }
        let _ = self.conn.flush();
        true
    }

    /// Verarbeitet anstehende Ereignisse; wartet höchstens `timeout` auf neue (None = ewig),
    /// bricht auch ab, wenn `wake_fd` lesbar wird.
    pub fn pump(&mut self, timeout: Option<Duration>, wake_fd: i32) -> Result<(), String> {
        let r = self.pump_events(timeout, wake_fd);
        self.send_waiting();
        r
    }

    fn pump_events(&mut self, timeout: Option<Duration>, wake_fd: i32) -> Result<(), String> {
        self.queue.dispatch_pending(&mut self.state).map_err(|e| e.to_string())?;
        let _ = self.conn.flush();
        // Auch bei Wartezeit 0 lesen (poll mit 0 ms): sonst bekämen Programme, die nur
        // PeekMessage aufrufen (Spiele-Schleifen), nie neue Wayland-Ereignisse
        if !self.state.events.is_empty() {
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

delegate_noop!(State: ignore wl_region::WlRegion);
delegate_noop!(State: ignore wl_subcompositor::WlSubcompositor);
delegate_noop!(State: ignore wl_subsurface::WlSubsurface);

impl OutputHandler for State {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        super::display::set_screens(&self.output_state);
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        super::display::set_screens(&self.output_state);
    }
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        super::display::set_screens(&self.output_state);
    }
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
            maximized: c.is_maximized(),
        });
    }
}

impl PopupHandler for State {
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, p: &Popup, c: PopupConfigure) {
        let (x, y) = c.position;
        self.events.push(Event::PopupConfigure { surface: surface_id(p.wl_surface()), x, y });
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
            // Datengerät gleich anlegen: der Compositor meldet die Auswahl beim Fokuswechsel
            if self.data_device.is_none() {
                self.data_device = self.data_manager.as_ref().map(|m| m.get_data_device(qh, &seat));
            }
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
        qh: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        s: &wl_surface::WlSurface,
        serial: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
        self.last_serial = serial;
        self.keyboard_surface = surface_id(s);
        // Ohne Fokus kopierter Text: jetzt anbieten (Wayland erlaubt das nur mit Tastaturfokus)
        if self.clip_pending {
            self.clip_pending = false;
            self.offer_selection(qh);
        }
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
smithay_client_toolkit::delegate_data_device!(State);

impl DataDeviceHandler for State {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, _: f64, _: f64, _: &wl_surface::WlSurface) {}
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}
    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, _: f64, _: f64) {}
    /// Neue Auswahl: wird bei Bedarf über `selection_offer()` gelesen
    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}
    fn drop_performed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}
}

impl DataOfferHandler for State {
    fn source_actions(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: smithay_client_toolkit::reexports::client::protocol::wl_data_device_manager::DndAction,
    ) {
    }
    fn selected_action(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: smithay_client_toolkit::reexports::client::protocol::wl_data_device_manager::DndAction,
    ) {
    }
}

impl DataSourceHandler for State {
    fn accept_mime(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: Option<String>) {}
    /// Ein anderes Programm fügt ein: Text in einem eigenen Thread schreiben, damit ein
    /// langsamer Leser die Ereignisschleife nicht aufhält
    fn send_request(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: String, mut fd: WritePipe) {
        let text = self.clip_text.clone().unwrap_or_default();
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = fd.write_all(text.as_bytes());
        });
    }
    /// Ein anderes Programm hat die Auswahl übernommen
    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &WlDataSource) {
        if self.clip_source.as_ref().is_some_and(|s| s.inner() == source) {
            self.clip_source = None;
            self.clip_text = None;
        }
        source.destroy();
    }
    fn dnd_dropped(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}
    fn dnd_finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}
    fn action(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlDataSource,
        _: smithay_client_toolkit::reexports::client::protocol::wl_data_device_manager::DndAction,
    ) {
    }
}
