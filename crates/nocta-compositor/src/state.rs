//! Zentraler Compositor-Zustand.

use crate::headless::HeadlessBackend;
use crate::Options;
use smithay::desktop::{PopupManager, Space, Window, WindowSurfaceType};
use smithay::input::{Seat, SeatState};
use smithay::output::Output;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{EventLoop, Interest, LoopSignal, Mode, PostAction};
use smithay::reexports::wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Display, DisplayHandle};
use smithay::utils::{Logical, Point};
use smithay::wayland::compositor::{with_states, CompositorClientState, CompositorState};
use smithay::wayland::output::OutputManagerState;
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::selection::data_device::DataDeviceState;
use smithay::wayland::shell::wlr_layer::WlrLayerShellState;
use smithay::wayland::shell::xdg::decoration::XdgDecorationState;
use smithay::wayland::shell::xdg::XdgShellState;
use smithay::wayland::shm::ShmState;
use smithay::wayland::socket::ListeningSocketSource;
use std::ffi::OsString;
use std::sync::Arc;
use std::time::Instant;

pub enum Backend {
    None,
    Headless(Box<HeadlessBackend>),
    Winit,
    Drm(Box<crate::drm::DrmBackend>),
    HeadlessGles(Box<crate::headless_gles::HeadlessGlesBackend>),
}

pub struct Nocta {
    pub start_time: Instant,
    pub socket_name: OsString,
    pub display_handle: DisplayHandle,
    pub loop_signal: LoopSignal,
    pub loop_handle: smithay::reexports::calloop::LoopHandle<'static, Nocta>,

    pub space: Space<Window>,
    pub popups: PopupManager,
    pub backend: Backend,
    /// Muss neu gezeichnet werden?
    pub needs_redraw: bool,
    /// Zeiger finden: Schütteln und Strg-Tropfen (pointer_fx.rs)
    pub pointer_fx: crate::pointer_fx::PointerFx,
    /// Zeiger, den der Client unter dem Zeiger wünscht (Form, eigenes Bild oder versteckt)
    pub cursor_status: smithay::input::pointer::CursorImageStatus,
    /// Form, die der Compositor selbst vorgibt (Fensterkanten, Ziehen); hat Vorrang
    pub cursor_override: Option<crate::cursor::Shape>,
    /// Ziehen und Ablegen zwischen Programmen (dnd.rs)
    pub dnd: crate::dnd::Dnd,
    /// Super wurde gedrückt und seitdem keine andere Taste/kein Klick: Loslassen öffnet den Launcher
    pub super_tap: bool,
    /// Eigene und umbelegte Tastenkürzel (shortcuts.rs, D-085)
    pub shortcuts: crate::shortcuts::Shortcuts,
    pub super_launch: bool,
    /// Tasten, die auf das gerade aufgehende Startmenü warten (None: es geht keines auf)
    pub start_keys: Option<Vec<(smithay::input::keyboard::Keycode, smithay::backend::input::KeyState)>>,
    /// Zählt die Aufrufe, damit nur der Zeitgeber des letzten die Tasten freigibt
    pub start_wait: u64,
    /// Fläche, der die festgehaltene Maus abgenommen wurde, und wo sie dabei stand (constraints.rs)
    pub pointer_freed: Option<(WlSurface, smithay::utils::Point<f64, smithay::utils::Logical>)>,
    /// Laufender Alt+Tab-Wechsel (switcher.rs)
    pub switcher: Option<crate::switcher::Switcher>,
    /// Offenes Dia-Karussell (carousel.rs)
    pub carousel: Option<crate::carousel::Carousel>,
    /// Fenstervorschau am Dock (dock_preview.rs)
    pub dock_preview: Option<crate::dock_preview::DockPreview>,
    /// Qualitätsmenü am schwebenden Video (video_window.rs)
    pub video_quality: crate::video_window::QualityMenu,
    /// Maustaste, deren Loslassen nach einem Klick in den Umschalter verschluckt wird
    pub switch_swallow_release: Option<u32>,
    /// Alt wurde während eines Wechsels losgelassen: nach der Taste übernehmen
    pub switch_release: bool,
    /// Letzter Klick auf eine Titelleiste (Doppelklick = maximieren)
    pub last_title_click: Option<(smithay::desktop::Window, std::time::Instant, smithay::utils::Point<f64, smithay::utils::Logical>)>,
    /// Zoom-Anzeige einer App (zoom_pill.rs)
    pub zoom_pill: Option<crate::zoom_pill::ZoomPill>,
    /// Einblendung nach Medientasten (osd.rs)
    pub osd: Option<crate::osd::Osd>,
    /// Vollbild je Bildschirm (Name), das alles darunter verdeckt; gesetzt beim Zeichnen (render.rs)
    pub covered: std::cell::RefCell<std::collections::HashMap<String, Window>>,
    /// Von Super+D versteckte Fenster (unten zuerst)
    pub desktop_shown: Vec<Window>,
    /// Liegt unter dem Zeiger eine Client-Oberfläche? Sonst gilt der Pfeil.
    pub pointer_over_client: bool,
    pub _cursor_shape_state: smithay::wayland::cursor_shape::CursorShapeManagerState,
    /// Zähler für die Kaskadenplatzierung neuer Fenster.
    pub cascade: i32,
    /// Zeigerposition (für Backends ohne Host-Cursor und relative Mausbewegung).
    pub pointer_location: smithay::utils::Point<f64, smithay::utils::Logical>,
    /// Minimierte Fenster mit ihrer letzten Position (zuletzt minimiert = zuletzt in der Liste).
    /// Klang der letzten Fensteraktion, wird nach dem nächsten Bild gespielt (sound.rs)
    pub pending_sound: Option<&'static str>,
    pub minimized: Vec<(Window, smithay::utils::Point<i32, smithay::utils::Logical>)>,
    /// Fenster, die gerade ins Dock fliegen (schon aus dem Space, nur noch gezeichnet)
    pub leaving: Vec<(Window, smithay::utils::Point<i32, smithay::utils::Logical>, crate::anim::WinAnim)>,
    /// Dock-Symbole je Bildschirm (Name) und app_id, relativ zur Dock-Fläche dort (IPC `dock_icons`)
    pub dock_icons: std::collections::HashMap<String, crate::layers::DockIcons>,
    /// Standard-Hintergrund (pro Ausgangsgröße gecacht) samt hochladbarem Puffer.
    pub wallpaper: std::cell::RefCell<crate::background::Backgrounds>,

    pub compositor_state: CompositorState,
    pub xdg_shell_state: XdgShellState,
    #[allow(dead_code)] // Global muss leben, solange der Compositor läuft
    pub xdg_decoration_state: XdgDecorationState,
    /// KDE-Server-Decoration (GTK 3, z. B. Firefox mit Systemtitelleiste, verzichtet dann auf CSD)
    pub kde_decoration_state: smithay::wayland::shell::kde::decoration::KdeDecorationState,
    pub shm_state: ShmState,
    /// linux-dmabuf (GPU-Puffer der Apps); Global nur mit GPU-Backend (drm.rs)
    pub dmabuf_state: smithay::wayland::dmabuf::DmabufState,
    pub dmabuf_global: Option<smithay::wayland::dmabuf::DmabufGlobal>,
    /// linux-drm-syncobj-v1 (explizite Synchronisierung, v. a. für NVIDIA); nur wenn der
    /// DRM-Treiber syncobj_eventfd kann
    pub syncobj_state: Option<smithay::wayland::drm_syncobj::DrmSyncobjState>,
    /// Xwayland (xwayland.rs): Fenstermanager, Displaynummer, eigene X-Verbindung für den Fokus
    pub xwm: Option<smithay::xwayland::X11Wm>,
    pub xdisplay: Option<u32>,
    /// Bildschirme mit neuen App-Bildern, die gleich gezeichnet werden (drm.rs, `kick_commit`)
    pub commit_kicks: Vec<Output>,
    pub x11_focus_conn: Option<smithay::reexports::x11rb::rust_connection::RustConnection>,
    pub xwayland_shell_state: smithay::wayland::xwayland_shell::XWaylandShellState,
    pub layer_shell_state: WlrLayerShellState,
    #[allow(dead_code)]
    pub output_manager_state: OutputManagerState,
    pub seat_state: SeatState<Nocta>,
    pub data_device_state: DataDeviceState,
    pub primary_selection_state: smithay::wayland::selection::primary_selection::PrimarySelectionState,
    /// wlr-data-control: Zwischenablage-Werkzeuge (wl-copy/wl-paste, Verlaufsdienste) ohne Fokus
    pub data_control_state: smithay::wayland::selection::wlr_data_control::DataControlState,
    /// Spiele: Zeiger festhalten/einsperren und rohe Bewegung (constraints.rs)
    /// Bildschirmaufnahme und -freigabe (screencopy.rs)
    pub screencopy: crate::screencopy::ScreencopyState,
    /// Bildschirme und einzelne Fenster teilen (capture.rs)
    pub capture: crate::capture::CaptureState,
    /// Gerade wird eine Aufnahme gezeichnet (screencopy.rs): ohne die Anzeige der GIF-Aufnahme
    pub capturing: bool,
    /// Standbild fürs Bildschirmfoto (freeze.rs)
    pub freeze: Option<crate::freeze::Freeze>,
    /// Gerade wird fürs Standbild aufgenommen
    pub freezing: bool,
    /// Zuletzt geöffnetes Menü mit Zeigergriff (Serial des Griffs)
    pub popup_grab: Option<(smithay::desktop::PopupGrab<Nocta>, smithay::utils::Serial)>,
    /// Leerlauf: Bildschirm aus, Sperren, idle-inhibit/-notify (idle.rs)
    pub idle: crate::idle::Idle,
    pub xdg_activation_state: smithay::wayland::xdg_activation::XdgActivationState,
    pub keyboard_shortcuts_inhibit_state: smithay::wayland::keyboard_shortcuts_inhibit::KeyboardShortcutsInhibitState,
    #[allow(dead_code)] // hält nur das Global am Leben
    pub idle_inhibit_state: smithay::wayland::idle_inhibit::IdleInhibitManagerState,
    #[allow(dead_code)] // hält nur das Global am Leben
    pub pointer_constraints_state: smithay::wayland::pointer_constraints::PointerConstraintsState,
    #[allow(dead_code)] // hält nur das Global am Leben
    pub relative_pointer_state: smithay::wayland::relative_pointer::RelativePointerManagerState,
    /// Gebrochene Skalierung für Clients (wp_fractional_scale_v1 + wp_viewporter)
    // Nur am Leben halten: die Globals verschwinden, wenn der Zustand fällt
    pub _fractional_scale_state: smithay::wayland::fractional_scale::FractionalScaleManagerState,
    pub _viewporter_state: smithay::wayland::viewporter::ViewporterState,
    pub seat: Seat<Nocta>,
    pub session_lock_state: smithay::wayland::session_lock::SessionLockManagerState,
    /// Sperrzustand (lock.rs)
    pub lock: crate::lock::LockData,
    /// Bildschirm-Probezeit und „Identifizieren“ (outputs.rs)
    pub outputs_ui: crate::outputs::OutputsUi,
    /// Während der Zoom wechselt: wohin Fenster gehören, unabhängig von ihrer Fläche (display.rs)
    pub window_homes: Vec<(Window, Output)>,
    /// Bildschirme umschalten mit Super+P (projection.rs)
    pub projection: crate::projection::Projection,
    /// Nachfrage bei Programmen, die nicht mehr antworten (hang.rs)
    pub hang: crate::hang::Hang,
    /// Nachtlicht (night.rs)
    pub night: crate::night::NightLight,
    /// Einrasten während des Ziehens (snap.rs)
    pub snap: Option<crate::snap::SnapUi>,
    /// Gemerkte Fenstergröße und -lage je App
    pub winmem: crate::winmem::Store,
    /// Touchscreen, Stift, Tablet-Modus und Bildschirmtastatur (D-101)
    pub touch: crate::touch::TouchState,
    pub pen: crate::pen::PenState,
    pub tablet: crate::tablet::TabletState,
    /// Laptopdeckel zu, laut Schalter (lid.rs)
    pub lid_closed: bool,
    pub lid: crate::lid::Sensor,
    /// Akkubetrieb und Bereitschaft (sleep.rs)
    pub sleep: crate::sleep::Sleep,
    /// Lämpchen der Tastatur (leds.rs)
    pub leds: crate::leds::Leds,
    /// Scrollrichtung am Touchpad (touchpad.rs)
    pub touchpad: crate::touchpad::TouchpadState,
    /// Laufende Touchpad-Geste (gestures.rs)
    pub gestures: crate::gestures::Gestures,
    #[allow(dead_code)] // hält nur das Global am Leben
    pub pointer_gestures_state: smithay::wayland::pointer_gestures::PointerGesturesState,
    /// Fürs Angleichen des Scrolltempos (scroll.rs)
    pub toolkits: crate::scroll::Toolkits,
    pub text_inputs: crate::textinput::TextInputs,
    pub osk: crate::osk::Osk,
    /// Mausklick galt der Bildschirmtastatur: auch das Loslassen nicht weitergeben
    pub osk_swallow: bool,
}

impl Nocta {
    pub fn new(
        event_loop: &mut EventLoop<'static, Nocta>,
        display: Display<Nocta>,
        opts: &Options,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let dh = display.handle();
        let xwayland_shell_state = smithay::wayland::xwayland_shell::XWaylandShellState::new::<Self>(&dh);
        let compositor_state = CompositorState::new::<Self>(&dh);
        let xdg_shell_state = XdgShellState::new::<Self>(&dh);
        let xdg_decoration_state = XdgDecorationState::new::<Self>(&dh);
        let kde_decoration_state = smithay::wayland::shell::kde::decoration::KdeDecorationState::new::<Self>(
            &dh,
            smithay::reexports::wayland_protocols_misc::server_decoration::server::org_kde_kwin_server_decoration_manager::Mode::Server,
        );
        let shm_state = ShmState::new::<Self>(&dh, vec![]);
        let layer_shell_state = WlrLayerShellState::new::<Self>(&dh);
        let output_manager_state = OutputManagerState::new_with_xdg_output::<Self>(&dh);
        let data_device_state = DataDeviceState::new::<Self>(&dh);
        let primary_selection_state = smithay::wayland::selection::primary_selection::PrimarySelectionState::new::<Self>(&dh);
        let pointer_constraints_state = smithay::wayland::pointer_constraints::PointerConstraintsState::new::<Self>(&dh);
        let pointer_gestures_state = smithay::wayland::pointer_gestures::PointerGesturesState::new::<Self>(&dh);
        let relative_pointer_state = smithay::wayland::relative_pointer::RelativePointerManagerState::new::<Self>(&dh);
        let data_control_state =
            smithay::wayland::selection::wlr_data_control::DataControlState::new::<Self, _>(&dh, Some(&primary_selection_state), |_| true);
        let fractional_scale_state = smithay::wayland::fractional_scale::FractionalScaleManagerState::new::<Self>(&dh);
        let viewporter_state = smithay::wayland::viewporter::ViewporterState::new::<Self>(&dh);
        let cursor_shape_state = smithay::wayland::cursor_shape::CursorShapeManagerState::new::<Self>(&dh);
        let session_lock_state = smithay::wayland::session_lock::SessionLockManagerState::new::<Self, _>(&dh, |_| true);
        let mut seat_state = SeatState::new();
        let mut seat: Seat<Self> = seat_state.new_wl_seat(&dh, "seat0");
        seat.add_keyboard(Default::default(), 400, 30)?;
        seat.add_pointer();

        let source = match &opts.socket {
            Some(name) => ListeningSocketSource::with_name(name)?,
            None => ListeningSocketSource::new_auto()?,
        };
        let socket_name = source.socket_name().to_os_string();
        let handle = event_loop.handle();
        handle.insert_source(source, |stream, _, state: &mut Nocta| {
            if let Err(e) = state.display_handle.insert_client(stream, Arc::new(ClientState::default())) {
                tracing::warn!("Client konnte nicht angenommen werden: {e}");
            }
        })?;
        handle.insert_source(Generic::new(display, Interest::READ, Mode::Level), |_, display, state| {
            // SAFETY: das Display wird nicht freigegeben, solange die Quelle existiert.
            unsafe {
                let _w = crate::watchdog::enter(crate::watchdog::Stage::Clients);
                display.get_mut().dispatch_clients(state).expect("dispatch_clients");
            }
            Ok(PostAction::Continue)
        })?;

        Ok(Nocta {
            start_time: Instant::now(),
            socket_name,
            display_handle: dh.clone(),
            loop_signal: event_loop.get_signal(),
            loop_handle: event_loop.handle(),
            space: Space::default(),
            popups: PopupManager::default(),
            backend: Backend::None,
            needs_redraw: true,
            pointer_fx: Default::default(),
            cursor_status: smithay::input::pointer::CursorImageStatus::default_named(),
            cursor_override: None,
            dnd: Default::default(),
            super_tap: false,
            shortcuts: Default::default(),
            super_launch: false,
            start_keys: None,
            start_wait: 0,
            pointer_freed: None,
            switcher: None,
            carousel: None,
            dock_preview: None,
            video_quality: Default::default(),
            switch_swallow_release: None,
            switch_release: false,
            last_title_click: None,
            zoom_pill: None,
            osd: None,
            covered: Default::default(),
            desktop_shown: Vec::new(),
            pointer_over_client: false,
            _cursor_shape_state: cursor_shape_state,
            cascade: 0,
            pointer_location: Default::default(),
            pending_sound: None,
            minimized: Vec::new(),
            leaving: Vec::new(),
            dock_icons: Default::default(),
            wallpaper: crate::background::Backgrounds::new(&handle, !opts.backend.starts_with("headless")).into(),
            compositor_state,
            xdg_shell_state,
            xdg_decoration_state,
            kde_decoration_state,
            shm_state,
            dmabuf_state: smithay::wayland::dmabuf::DmabufState::new(),
            dmabuf_global: None,
            syncobj_state: None,
            xwm: None,
            xdisplay: None,
            commit_kicks: Vec::new(),
            x11_focus_conn: None,
            xwayland_shell_state,
            layer_shell_state,
            output_manager_state,
            seat_state,
            data_device_state,
            primary_selection_state,
            data_control_state,
            pointer_constraints_state,
            relative_pointer_state,
            screencopy: Default::default(),
            capture: crate::capture::CaptureState::new(&dh),
            capturing: false,
            freeze: None,
            freezing: false,
            popup_grab: None,
            idle: crate::idle::Idle::new(&dh, event_loop.handle()),
            xdg_activation_state: smithay::wayland::xdg_activation::XdgActivationState::new::<Self>(&dh),
            keyboard_shortcuts_inhibit_state: smithay::wayland::keyboard_shortcuts_inhibit::KeyboardShortcutsInhibitState::new::<Self>(&dh),
            idle_inhibit_state: smithay::wayland::idle_inhibit::IdleInhibitManagerState::new::<Self>(&dh),
            _fractional_scale_state: fractional_scale_state,
            _viewporter_state: viewporter_state,
            seat,
            session_lock_state,
            lock: Default::default(),
            outputs_ui: Default::default(),
            window_homes: Vec::new(),
            projection: Default::default(),
            hang: Default::default(),
            night: Default::default(),
            snap: None,
            winmem: crate::winmem::Store::load(),
            touch: Default::default(),
            pen: Default::default(),
            tablet: crate::tablet::TabletState::new(),
            lid_closed: false,
            lid: crate::lid::Sensor::new(),
            sleep: crate::sleep::Sleep::new(),
            leds: Default::default(),
            touchpad: crate::touchpad::TouchpadState::new(),
            gestures: Default::default(),
            pointer_gestures_state,
            toolkits: Default::default(),
            text_inputs: Default::default(),
            osk: Default::default(),
            osk_swallow: false,
        })
    }

    pub fn primary_output(&self) -> Option<Output> {
        self.space.outputs().next().cloned()
    }

    /// Ausgang an einer Position (logische Koordinaten)
    pub fn output_at(&self, pos: Point<f64, Logical>) -> Option<Output> {
        self.space.outputs().find(|o| self.space.output_geometry(o).is_some_and(|g| g.to_f64().contains(pos))).cloned()
    }

    /// Ausgang, auf dem gerade gearbeitet wird: der unter dem Mauszeiger, sonst der erste
    pub fn active_output(&self) -> Option<Output> {
        self.output_at(self.pointer_location).or_else(|| self.primary_output())
    }

    /// Ausgang eines Fensters: der mit der größten Überdeckung, sonst der erste
    pub fn output_of_window(&self, window: &Window) -> Option<Output> {
        if let Some((_, o)) = self.window_homes.iter().find(|(w, _)| w == window) {
            return Some(o.clone());
        }
        let Some(loc) = self.space.element_location(window) else {
            return self.primary_output();
        };
        let r = smithay::utils::Rectangle::new(loc, window.geometry().size);
        self.space
            .outputs()
            .filter_map(|o| {
                let g = self.space.output_geometry(o)?;
                let i = g.intersection(r)?;
                Some((i.size.w as i64 * i.size.h as i64, o.clone()))
            })
            .max_by_key(|(a, _)| *a)
            .map(|(_, o)| o)
            .or_else(|| self.primary_output())
    }

    /// Shell-Ebenen über den Fenstern an einer Position: Im Vollbild verschwindet `Top`
    /// (Leiste, Dock), `Overlay` (Menüs, Mitteilungen) bleibt bedienbar.
    pub fn shell_layers_at(&self, pos: Point<f64, Logical>) -> &'static [smithay::wayland::shell::wlr_layer::Layer] {
        use smithay::wayland::shell::wlr_layer::Layer;
        let full = self.space.output_under(pos).next().is_some_and(|o| self.fullscreen_on(o).is_some());
        if full {
            &[Layer::Overlay]
        } else {
            &[Layer::Overlay, Layer::Top]
        }
    }

    /// Oberfläche (inkl. Unteroberflächen/Popups) unter einer Position.
    pub fn surface_under(&self, pos: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        use smithay::wayland::shell::wlr_layer::Layer;
        if self.osk_covers(pos) {
            return None;
        }
        if self.is_locked() {
            return self.lock_surface_under(pos);
        }
        // Standbild: die Apps dahinter sind nicht zu sehen und bekommen auch nichts ab
        if self.is_frozen() {
            return self.selection_under(pos);
        }
        if let Some(hit) = self.layer_surface_under(pos, self.shell_layers_at(pos)) {
            return Some(hit);
        }
        // Nur das oberste Fenster an dieser Stelle zählt: liegt dort die Titelleiste eines vorderen
        // Fensters, bekommt kein Fenster dahinter (und kein Widget) den Zeiger.
        if let Some((window, on_content)) = self.window_at(pos) {
            if !on_content {
                return None;
            }
            let location = self.space.element_location(&window)? - window.geometry().loc;
            return window.surface_under(pos - location.to_f64(), WindowSurfaceType::ALL).map(|(s, p)| (s, (p + location).to_f64()));
        }
        self.layer_surface_under(pos, &[Layer::Bottom, Layer::Background])
    }

    /// Oberstes Fenster unter dem Punkt, mit Nocta-Titelleiste gerechnet; `true`, wenn der Punkt
    /// auf dem Inhalt (eigener Oberfläche oder Popup) liegt, `false` auf der Titelleiste. Grundlage
    /// für Klick, Zeiger, Greifränder, Knöpfe und Super+Ziehen: ein verdecktes Fenster (auch seine
    /// Titelleiste) wird nie durch ein vorderes hindurch getroffen.
    pub fn window_at(&self, pos: Point<f64, Logical>) -> Option<(Window, bool)> {
        use smithay::desktop::space::SpaceElement;
        // Das Zugbild eines X11-Programms ist ein Fenster am Zeiger und nie selbst das Ziel
        let x_drag = self.dnd.from_x11();
        self.space.elements().rev().filter(|w| !x_drag || w.x11_surface().is_none_or(|x| !x.is_override_redirect())).find_map(|w| {
            let loc = self.space.element_location(w)?;
            let render = loc - w.geometry().loc;
            if w.is_in_input_region(&(pos - render.to_f64())) {
                return Some((w.clone(), true));
            }
            let framed = crate::decorations::WindowData::get(w).placed.get() && crate::decorations::has_frame(w);
            (framed && crate::decorations::titlebar_rect(loc, w.geometry().size).to_f64().contains(pos)).then(|| (w.clone(), false))
        })
    }

    pub fn window_for_surface(&self, surface: &WlSurface) -> Option<Window> {
        self.space.elements().find(|w| w.wl_surface().is_some_and(|s| &*s == surface)).cloned()
    }

    /// Bildschirm, auf dem eine Fläche (Fenster, Shell-Fläche oder deren Unterfläche) zu sehen ist
    pub fn output_of_commit(&self, surface: &WlSurface) -> Option<Output> {
        let mut root = surface.clone();
        while let Some(p) = smithay::wayland::compositor::get_parent(&root) {
            root = p;
        }
        if let Some(w) = self.window_for_surface(&root) {
            return self.output_of_window(&w);
        }
        let layer = |o: &&Output| {
            smithay::desktop::layer_map_for_output(o).layer_for_surface(&root, smithay::desktop::WindowSurfaceType::TOPLEVEL).is_some()
        };
        self.space.outputs().find(layer).cloned()
    }

    /// Fenster in den Vordergrund holen und Tastaturfokus geben.
    /// Fenster minimieren: aus dem Space nehmen (Position merken), Fokus an das nächste Fenster.
    /// Zurückholen über Super+Umschalt+M oder IPC `restore` (bis das Dock existiert).
    pub fn minimize_window(&mut self, window: &Window) {
        let Some(loc) = self.space.element_location(window) else { return };
        self.space.unmap_elem(window);
        self.minimized.push((window.clone(), loc));
        // Dem Programm sagen, dass es nicht mehr aktiv ist: Der Rundruf in focus_window erreicht nur Fenster
        // im Space. Sonst bliebe die Aktivierung beim Zurückholen unverändert und ungemeldet, und Chromium und
        // Electron hielten sich weiter für minimiert und nähmen keine Klicks mehr an (D-229).
        window.set_activated(false);
        if let Some(t) = window.toplevel() {
            t.send_pending_configure();
        }
        // Flug ins Dock-Symbol (Geist zeichnen, bis die Animation vorbei ist)
        crate::decorations::WindowData::get(window).anim.clear();
        *crate::decorations::WindowData::get(window).genie.borrow_mut() = None;
        let target = self.dock_target(window);
        self.leaving.retain(|(w, _, _)| w != window);
        self.leaving.push((window.clone(), loc, crate::anim::WinAnim::new(crate::anim::Kind::Minimize { target })));
        self.queue_sound("minimize");
        let serial = smithay::utils::SERIAL_COUNTER.next_serial();
        if let Some(top) = self.top_window() {
            self.focus_window(&top, serial);
        } else {
            let kb = self.seat.get_keyboard().unwrap();
            kb.set_focus(self, None, serial);
        }
        self.needs_redraw = true;
    }

    /// Super+D: alle sichtbaren Fenster minimieren und merken; nochmal drücken holt genau diese
    /// zurück (in alter Stapelreihenfolge). Wurde inzwischen etwas geöffnet, gilt es als neu.
    pub fn toggle_desktop(&mut self) {
        let visible: Vec<Window> = self
            .space
            .elements()
            .filter(|w| crate::decorations::WindowData::get(w).placed.get() && w.x11_surface().is_none_or(|x| !x.is_override_redirect()))
            .cloned()
            .collect();
        if visible.is_empty() {
            let back = std::mem::take(&mut self.desktop_shown);
            for w in back {
                if let Some(i) = self.minimized.iter().position(|(m, _)| m == &w) {
                    let (window, loc) = self.minimized.remove(i);
                    self.space.map_element(window.clone(), loc, true);
                    self.start_restore_anim(&window);
                    self.focus_window(&window, smithay::utils::SERIAL_COUNTER.next_serial());
                }
            }
        } else {
            for w in &visible {
                self.minimize_window(w);
            }
            self.desktop_shown = visible;
        }
        self.needs_redraw = true;
    }

    /// Zuletzt minimiertes Fenster (samt Gruppe) an alter Stelle zurückholen und fokussieren.
    pub fn restore_minimized(&mut self) -> bool {
        let Some((window, _)) = self.minimized.last().cloned() else { return false };
        self.raise_group(&window);
        true
    }

    /// Dock-Klick auf eine App (`app_id`): fokussiertes Fenster der App → minimieren;
    /// sichtbares Fenster → nach vorn; sonst zuletzt minimiertes Fenster der App zurückholen.
    /// Eingerastete Nachbarn kommen und gehen mit (group.rs).
    /// `None`, wenn die App kein Fenster hat (dann startet das Dock sie).
    pub fn activate_app(&mut self, app_id: &str) -> Option<&'static str> {
        let id_of = |w: &Window| {
            if let Some(x) = w.x11_surface() {
                return x.class();
            }
            w.toplevel()
                .and_then(|t| {
                    with_states(t.wl_surface(), |s| {
                        s.data_map
                            .get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>()
                            .and_then(|d| d.lock().unwrap().app_id.clone())
                    })
                })
                .unwrap_or_default()
        };
        let focused = self.seat.get_keyboard().and_then(|k| k.current_focus());
        let visible: Vec<Window> = self.space.elements().filter(|w| id_of(w) == app_id).cloned().collect();
        if let Some(top) = visible.last() {
            let is_focused = top.wl_surface().is_some_and(|s| focused.as_ref() == Some(&*s));
            if is_focused {
                self.minimize_group(&top.clone());
                return Some("minimized");
            }
            self.raise_group(&top.clone());
            return Some("focused");
        }
        let window = self.minimized.iter().rev().map(|(w, _)| w).find(|w| id_of(w) == app_id).cloned()?;
        self.raise_group(&window);
        Some("restored")
    }

    /// app_id eines Fensters (leer, wenn unbekannt)
    pub fn app_id_of(w: &Window) -> String {
        if let Some(x) = w.x11_surface() {
            return x.class();
        }
        w.toplevel()
            .and_then(|t| {
                with_states(t.wl_surface(), |s| {
                    s.data_map.get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().app_id.clone())
                })
            })
            .unwrap_or_default()
    }

    /// Mitte des Dock-Symbols der App, am liebsten auf dem Bildschirm des Fensters; sonst unten
    /// mittig auf dem Hauptausgang
    pub fn dock_target(&self, window: &Window) -> smithay::utils::Point<f64, smithay::utils::Logical> {
        let id = Self::app_id_of(window);
        let own = self.output_of_window(window);
        if let Some(p) = own.iter().chain(self.space.outputs()).find_map(|o| self.dock_icon_on(o, &id)) {
            return p;
        }
        let out = self.primary_output().and_then(|o| self.space.output_geometry(&o)).unwrap_or_default();
        (out.loc.x as f64 + out.size.w as f64 / 2.0, (out.loc.y + out.size.h) as f64 - 30.0).into()
    }

    pub fn start_restore_anim(&mut self, window: &Window) {
        self.leaving.retain(|(w, _, _)| w != window);
        let from = self.dock_target(window);
        *crate::decorations::WindowData::get(window).genie.borrow_mut() = None;
        crate::decorations::WindowData::get(window).anim.start(crate::anim::Kind::Restore { from });
        self.queue_sound("restore");
        self.needs_redraw = true;
    }

    /// Fenster schließen lassen: Erst nimmt das nächste Bild ein Standbild für die
    /// Schließen-Animation auf (render.rs), dann geht `close` an den Client.
    pub fn request_close(&mut self, window: &Window) {
        // Minimiert: Es kommt kein Bild mehr von ihm, also gleich bitten
        if self.minimized.iter().any(|(w, _)| w == window) {
            if let Some(t) = window.toplevel() {
                t.send_close();
            } else if let Some(x) = window.x11_surface() {
                let _ = x.close();
            }
            return;
        }
        crate::decorations::WindowData::get(window).close_pending.set(true);
        self.needs_redraw = true;
    }

    /// Nach jedem Bild: fertige Animationen abräumen; solange etwas läuft, weiter zeichnen.
    pub fn tick_animations(&mut self) {
        self.flush_sound();
        self.osk_tick();
        self.announce_window_scales();
        let now = std::time::Instant::now();
        if self.pointer_fx.tick() | self.touch.dots.tick() {
            self.needs_redraw = true;
        }
        if self.wallpaper.get_mut().animating() {
            self.needs_redraw = true;
        }
        self.notice_left_browsers();
        crate::snap::tick(self);
        if crate::outputs::animating(self)
            | crate::snap::animating(self)
            | crate::osd::animating(self)
            | crate::zoom_pill::animating(self)
            | crate::switcher::animating(self)
            | self.carousel_tick()
            | crate::projection::animating(self)
            | crate::hang::animating(self)
        {
            self.needs_redraw = true;
        }
        // Hover-Pillen der Fensterknöpfe laufen noch
        if self
            .space
            .elements()
            .any(|w| crate::decorations::WindowData::get(w).btn_anim.borrow().iter().any(|(z, f)| !z.done() || !f.done()))
        {
            self.needs_redraw = true;
        }
        // Schließen, das kein Bild abbekommen hat (z. B. auf keinem Ausgang sichtbar): jetzt senden
        for w in self.space.elements() {
            let d = crate::decorations::WindowData::get(w);
            if d.close_pending.replace(false) {
                if let Some(t) = w.toplevel() {
                    t.send_close();
                } else if let Some(x) = w.x11_surface() {
                    let _ = x.close();
                }
            }
            // Fenster lebt nach 2 s noch (z. B. „Änderungen speichern?“): Standbild verwerfen
            if d.close_snap_at.get().is_some_and(|t| now.duration_since(t).as_secs_f32() > 2.0) {
                d.close_snap_at.set(None);
                if d.anim.get().is_none() {
                    *d.genie.borrow_mut() = None;
                }
            }
        }

        let before = self.leaving.len();
        self.leaving.retain(|(w, _, a)| {
            let keep = !a.done(now);
            if !keep {
                *crate::decorations::WindowData::get(w).genie.borrow_mut() = None;
                // Standbild freigeben
            }
            keep
        });
        let mut active = !self.leaving.is_empty() || before != self.leaving.len();
        for w in self.space.elements() {
            let slot = &crate::decorations::WindowData::get(w).anim;
            if let Some(a) = slot.get() {
                if a.done(now) {
                    slot.clear();
                    *crate::decorations::WindowData::get(w).genie.borrow_mut() = None;
                }
                active = true; // letztes Bild ohne Transformation noch zeichnen
            }
        }
        for o in self.space.outputs() {
            let map = smithay::desktop::layer_map_for_output(o);
            for l in map.layers() {
                if let Some(slot) = l.user_data().get::<crate::anim::AnimSlot>() {
                    if let Some(a) = slot.get() {
                        if a.done(now) {
                            slot.clear();
                        }
                        active = true;
                    }
                }
            }
        }
        if active {
            self.needs_redraw = true;
        }
    }

    /// Immer im Vordergrund umschalten (Pin in der Titelleiste). Angeheftete Fenster liegen in
    /// einer eigenen Höhenstufe: `Space` sortiert sie bei jedem `map_element`/`raise_element`
    /// nach oben. Ein dahinter gezogenes Fenster liegt so auch für kein einzelnes Bild davor.
    pub fn toggle_pin(&mut self, window: &Window) {
        use smithay::desktop::space::RenderZindex;
        let d = crate::decorations::WindowData::get(window);
        let pinned = !d.pinned.get();
        d.pinned.set(pinned);
        window.override_z_index(RenderZindex::Shell as u8 + pinned as u8);
        self.space.raise_element(window, false); // neu einsortieren
        self.needs_redraw = true;
    }

    /// Fenster an eine neue Stelle setzen, ohne seine Lage im Stapel zu ändern. `map_element` von
    /// smithay legt das Element immer ganz nach oben (auch mit activate = false); dadurch rutschte
    /// z. B. ein maximiertes Fenster, das seinen Zustand neu meldete, über alle anderen (D-098).
    pub fn relocate(&mut self, w: &Window, loc: impl Into<smithay::utils::Point<i32, smithay::utils::Logical>>) {
        let mapped = self.space.elements().any(|e| e == w);
        let above: Vec<Window> = self.space.elements().skip_while(|e| *e != w).skip(1).cloned().collect();
        self.space.map_element(w.clone(), loc, false);
        if mapped {
            for e in above {
                self.space.raise_element(&e, false);
            }
        }
    }

    /// Elternfenster eines Dialogs: xdg_toplevel.set_parent (auch über xdg-foreign) oder beim
    /// Dateidialog von Nocta das Fenster, aus dem er kam. Nur Fenster, die noch zu sehen sind.
    pub fn dialog_parent(&self, w: &Window) -> Option<Window> {
        let mapped = |p: &Window| self.space.elements().any(|e| e == p);
        if let Some(p) = crate::decorations::WindowData::get(w).dialog_of.borrow().clone().filter(|p| p != w && mapped(p)) {
            return Some(p);
        }
        let parent = w.toplevel()?.parent()?;
        self.window_for_surface(&parent).filter(|p| p != w)
    }

    /// Dialoge eines Fensters samt deren Dialogen, in Stapelreihenfolge (unten zuerst)
    pub fn dialogs_of(&self, w: &Window) -> Vec<Window> {
        let mut out: Vec<Window> = Vec::new();
        for e in self.space.elements() {
            let mut p = self.dialog_parent(e);
            for _ in 0..8 {
                match p {
                    Some(ref q) if q == w => {
                        out.push(e.clone());
                        break;
                    }
                    Some(q) => p = self.dialog_parent(&q),
                    None => break,
                }
            }
        }
        out
    }

    pub fn focus_window(&mut self, window: &Window, serial: smithay::utils::Serial) {
        // Klick in ein Menü oder eine Auswahlliste eines X11-Programms (override-redirect): Der Fokus
        // bleibt beim Programmfenster, sonst schließt z. B. Java die Liste vor der Auswahl (D-165).
        if window.x11_surface().is_some_and(|x| x.is_override_redirect())
            && self.focused_window().is_some_and(|w| w.x11_surface().is_some())
        {
            self.space.raise_element(window, false);
            self.needs_redraw = true;
            return;
        }
        // Offene Dialoge bleiben über ihrem Fenster und bekommen den Fokus: Ein Klick auf das
        // gesperrte Fenster (z. B. Claude mit offenem Dateidialog) holt den Dialog nach vorn,
        // statt ihn zu verdecken.
        let dialogs = self.dialogs_of(window);
        if let Some(top) = dialogs.last().cloned() {
            self.space.raise_element(window, false);
            for d in &dialogs[..dialogs.len() - 1] {
                self.space.raise_element(d, false);
            }
            return self.focus_window(&top, serial);
        }
        // Ein Spiel mit festgehaltenem Zeiger gibt die Maus frei, sobald ein anderes Fenster
        // den Fokus bekommt (Super+Tab, Launcher), sonst bliebe sie gefangen.
        if let Some(focus) = self.seat.get_pointer().and_then(|p| p.current_focus()) {
            if window.wl_surface().is_none_or(|s| *s != focus) {
                self.release_constraint(&focus);
            }
        }
        self.space.raise_element(window, true);
        if self.is_locked() {
            // Gesperrt: Stapelreihenfolge darf sich ändern, der Tastaturfokus nicht.
            self.needs_redraw = true;
            return;
        }
        for w in self.space.elements() {
            if let Some(t) = w.toplevel() {
                t.send_pending_configure();
            }
        }
        if let Some(t) = window.toplevel() {
            let kb = self.seat.get_keyboard().unwrap();
            kb.set_focus(self, Some(t.wl_surface().clone()), serial);
        } else if let Some(x) = window.x11_surface() {
            if let Some(s) = x.wl_surface() {
                let kb = self.seat.get_keyboard().unwrap();
                kb.set_focus(self, Some(s), serial);
            }
            crate::xwayland::focus_x11(self, x);
        }
        self.needs_redraw = true;
    }
}

#[derive(Default)]
pub struct ClientState {
    pub compositor_state: CompositorClientState,
    /// Hat `wl_touch` bzw. `tablet-v2` angefordert (sonst Übersetzung in Mausereignisse)
    pub touch: std::sync::atomic::AtomicBool,
    pub tablet: std::sync::atomic::AtomicBool,
}

impl ClientData for ClientState {
    fn initialized(&self, _client_id: ClientId) {}
    fn disconnected(&self, _client_id: ClientId, _reason: DisconnectReason) {}
}
