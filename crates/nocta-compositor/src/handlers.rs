//! Wayland-Protokoll-Handler (wl_compositor, xdg_shell, xdg_decoration, wl_seat, …).

use crate::activation::PASSWORD_APP;
use crate::decorations::{self, WindowData};
use crate::state::{ClientState, Nocta};
use smithay::backend::renderer::utils::on_commit_buffer_handler;
use smithay::desktop::{find_popup_root_surface, get_popup_toplevel_coords, PopupKind, Window};
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as DecorationMode;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::protocol::{wl_buffer, wl_output, wl_seat, wl_surface::WlSurface};
use smithay::reexports::wayland_server::{Client, Resource};
use smithay::utils::{Rectangle, Serial};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    get_parent, is_sync_subsurface, with_states, CompositorClientState, CompositorHandler, CompositorState,
};
use smithay::wayland::output::OutputHandler;
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::selection::data_device::{set_data_device_focus, DataDeviceHandler, DataDeviceState};
use smithay::wayland::selection::primary_selection::{set_primary_focus, PrimarySelectionHandler, PrimarySelectionState};
use smithay::wayland::selection::SelectionHandler;
use smithay::wayland::shell::xdg::decoration::XdgDecorationHandler;
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState, XdgToplevelSurfaceData,
};
use smithay::wayland::shm::{ShmHandler, ShmState};
use smithay::{delegate_compositor, delegate_output, delegate_shm, delegate_xdg_decoration, delegate_xdg_shell};

// ---- wl_compositor ------------------------------------------------------------------------

impl CompositorHandler for Nocta {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        if let Some(x) = client.get_data::<smithay::xwayland::XWaylandClientData>() {
            return &x.compositor_state;
        }
        &client.get_data::<ClientState>().unwrap().compositor_state
    }

    fn new_surface(&mut self, surface: &WlSurface) {
        // GPU-Puffer erst übernehmen, wenn die App fertig gezeichnet hat: mit expliziter
        // Synchronisierung über den Acquire-Punkt, sonst über die implizite Fence des dmabuf.
        // Ohne das zeigt der Compositor halbfertige Bilder (Flackern, v. a. mit NVIDIA).
        smithay::wayland::compositor::add_pre_commit_hook::<Self, _>(surface, |state, _dh, surface| {
            use smithay::wayland::compositor::{add_blocker, BufferAssignment, SurfaceAttributes};
            let mut acquire = None;
            let dmabuf = with_states(surface, |data| {
                acquire
                    .clone_from(&data.cached_state.get::<smithay::wayland::drm_syncobj::DrmSyncobjCachedState>().pending().acquire_point);
                data.cached_state.get::<SurfaceAttributes>().pending().buffer.as_ref().and_then(|b| match b {
                    BufferAssignment::NewBuffer(buffer) => smithay::wayland::dmabuf::get_dmabuf(buffer).cloned().ok(),
                    _ => None,
                })
            });
            let Some(dmabuf) = dmabuf else { return };
            let Some(client) = surface.client() else { return };
            if let Some(point) = acquire {
                if let Ok((blocker, source)) = point.generate_blocker() {
                    let c = client.clone();
                    let res = state.loop_handle.insert_source(source, move |_, _, st: &mut Nocta| {
                        let dh = st.display_handle.clone();
                        st.client_compositor_state(&c).blocker_cleared(st, &dh);
                        Ok(())
                    });
                    if res.is_ok() {
                        add_blocker(surface, blocker);
                        return;
                    }
                }
            }
            if let Ok((blocker, source)) = dmabuf.generate_blocker(smithay::reexports::calloop::Interest::READ) {
                let res = state.loop_handle.insert_source(source, move |_, _, st: &mut Nocta| {
                    let dh = st.display_handle.clone();
                    st.client_compositor_state(&client).blocker_cleared(st, &dh);
                    Ok(())
                });
                if res.is_ok() {
                    add_blocker(surface, blocker);
                }
            }
        });
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);
        if !is_sync_subsurface(surface) {
            let mut root = surface.clone();
            while let Some(parent) = get_parent(&root) {
                root = parent;
            }
            if let Some(window) = self.window_for_surface(&root) {
                window.on_commit();
                WindowData::get(&window).commits.record(std::time::Instant::now());
                if !WindowData::get(&window).placed.get() && window.geometry().size.w > 0 {
                    self.place_new_window(&window);
                }
                self.center_fullscreen(&window);
                self.note_window(&window);
            }
        }
        self.dnd_icon_commit(surface);
        if let Some(output) = self.output_of_commit(surface) {
            crate::drm::kick_commit(self, &output);
        }
        self.handle_layer_commit(surface);
        self.handle_xdg_commit(surface);
        crate::grabs::handle_resize_commit(self, surface);
        self.needs_redraw = true;
    }
}

impl BufferHandler for Nocta {
    fn buffer_destroyed(&mut self, _buffer: &wl_buffer::WlBuffer) {}
}

impl ShmHandler for Nocta {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}

delegate_compositor!(Nocta);
delegate_shm!(Nocta);

// ---- linux-dmabuf und explizite Synchronisierung -------------------------------------------

impl smithay::wayland::dmabuf::DmabufHandler for Nocta {
    fn dmabuf_state(&mut self) -> &mut smithay::wayland::dmabuf::DmabufState {
        &mut self.dmabuf_state
    }

    fn dmabuf_imported(
        &mut self,
        _global: &smithay::wayland::dmabuf::DmabufGlobal,
        dmabuf: smithay::backend::allocator::dmabuf::Dmabuf,
        notifier: smithay::wayland::dmabuf::ImportNotifier,
    ) {
        let ok = match &mut self.backend {
            crate::state::Backend::Drm(b) => b.import_dmabuf(&dmabuf),
            _ => false,
        };
        if ok {
            let _ = notifier.successful::<Nocta>();
        } else {
            notifier.failed();
        }
    }
}
smithay::delegate_dmabuf!(Nocta);

impl smithay::wayland::drm_syncobj::DrmSyncobjHandler for Nocta {
    fn drm_syncobj_state(&mut self) -> Option<&mut smithay::wayland::drm_syncobj::DrmSyncobjState> {
        self.syncobj_state.as_mut()
    }
}
smithay::delegate_drm_syncobj!(Nocta);

// ---- xdg_shell ----------------------------------------------------------------------------

impl XdgShellHandler for Nocta {
    fn client_pong(&mut self, client: smithay::wayland::shell::xdg::ShellClient) {
        crate::hang::pong(&client);
    }

    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell_state
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        // Nocta zeichnet Fensterrahmen selbst (einheitliches Design, DESIGN.md).
        surface.with_pending_state(|s| s.decoration_mode = Some(DecorationMode::ServerSide));
        let window = Window::new_wayland_window(surface);
        WindowData::get(&window);
        // Vorläufig unsichtbar am Ursprung; echte Position nach dem ersten Buffer (place_new_window).
        self.space.map_element(window, (0, 0), false);
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        if let Some(w) = self.window_for_surface(surface.wl_surface()) {
            // Schließen-Animation mit Standbild: aufgenommen vor dem `close` (request_close) oder,
            // wenn die App sich selbst schließt, das zuletzt vorgehaltene Bild (≤ 1 s alt).
            let d = crate::decorations::WindowData::get(&w);
            if d.genie.borrow().is_none() && d.anim.get().is_none() {
                let last = d.last_frame.borrow_mut().take();
                *d.genie_kept.borrow_mut() = last;
            }
            let snap = d.genie.borrow().is_some() || d.genie_kept.borrow().is_some();
            if let (true, Some(loc)) = (snap, self.space.element_location(&w)) {
                self.leaving.retain(|(x, _, _)| x != &w);
                self.leaving.push((w.clone(), loc, crate::anim::WinAnim::new(crate::anim::Kind::Close)));
                self.queue_sound("window-close");
            }
            self.space.unmap_elem(&w);
        }
        self.minimized.retain(|(w, _)| w.wl_surface().is_none_or(|s| &*s != surface.wl_surface()));
        // Fokus an das oberste verbleibende Fenster geben.
        if let Some(top) = self.top_window() {
            self.focus_window(&top, smithay::utils::SERIAL_COUNTER.next_serial());
        }
        self.needs_redraw = true;
    }

    fn new_popup(&mut self, surface: PopupSurface, _positioner: PositionerState) {
        self.unconstrain_popup(&surface);
        crate::display::announce(surface.wl_surface(), self.scale_for_surface(surface.wl_surface()));
        if let Err(e) = self.popups.track_popup(PopupKind::Xdg(surface)) {
            tracing::warn!("Popup konnte nicht verfolgt werden: {e}");
        }
    }

    fn reposition_request(&mut self, surface: PopupSurface, positioner: PositionerState, token: u32) {
        surface.with_pending_state(|state| {
            state.geometry = positioner.get_geometry();
            state.positioner = positioner;
        });
        self.unconstrain_popup(&surface);
        surface.send_repositioned(token);
    }

    fn move_request(&mut self, surface: ToplevelSurface, seat: wl_seat::WlSeat, serial: Serial) {
        let Some(seat) = Seat::<Nocta>::from_resource(&seat) else {
            return;
        };
        let Some(window) = self.window_for_surface(surface.wl_surface()) else {
            return;
        };
        if let Some((p, start)) = self.touch_to_drag(surface.wl_surface(), serial) {
            crate::grabs::start_move(self, &p, window, start, serial);
            return;
        }
        let pointer = seat.get_pointer().unwrap();
        if !pointer.has_grab(serial) {
            return;
        }
        let Some(start) = pointer.grab_start_data() else {
            return;
        };
        if !start.focus.as_ref().is_some_and(|(f, _)| f.id().same_client_as(&surface.wl_surface().id())) {
            return;
        }
        crate::grabs::start_move(self, &pointer, window, start, serial);
    }

    fn resize_request(&mut self, surface: ToplevelSurface, seat: wl_seat::WlSeat, serial: Serial, edges: xdg_toplevel::ResizeEdge) {
        let Some(seat) = Seat::<Nocta>::from_resource(&seat) else {
            return;
        };
        let Some(window) = self.window_for_surface(surface.wl_surface()) else {
            return;
        };
        if let Some((p, start)) = self.touch_to_drag(surface.wl_surface(), serial) {
            crate::grabs::start_resize(self, &p, window, edges as u32, start, serial);
            return;
        }
        let pointer = seat.get_pointer().unwrap();
        if !pointer.has_grab(serial) {
            return;
        }
        let Some(start) = pointer.grab_start_data() else {
            return;
        };
        if !start.focus.as_ref().is_some_and(|(f, _)| f.id().same_client_as(&surface.wl_surface().id())) {
            return;
        }
        crate::grabs::start_resize(self, &pointer, window, edges as u32, start, serial);
    }

    fn maximize_request(&mut self, surface: ToplevelSurface) {
        if let Some(w) = self.window_for_surface(surface.wl_surface()) {
            self.set_maximized(&w, true);
        }
    }

    fn minimize_request(&mut self, surface: ToplevelSurface) {
        if let Some(w) = self.window_for_surface(surface.wl_surface()) {
            self.minimize_group(&w);
        }
    }

    fn fullscreen_request(&mut self, surface: ToplevelSurface, output: Option<wl_output::WlOutput>) {
        if let Some(w) = self.window_for_surface(surface.wl_surface()) {
            let o = output.as_ref().and_then(smithay::output::Output::from_resource);
            self.set_fullscreen(&w, true, o);
        }
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        if let Some(w) = self.window_for_surface(surface.wl_surface()) {
            self.set_fullscreen(&w, false, None);
        }
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        if let Some(w) = self.window_for_surface(surface.wl_surface()) {
            self.set_maximized(&w, false);
        }
    }

    /// Popup-Grab (Menüs): Tastatur und Zeiger gehören dem Popup, ein Klick außerhalb schließt es
    /// (popup_done). Ohne passenden impliziten Grab (Serial) wird das Popup sofort verworfen.
    fn grab(&mut self, surface: PopupSurface, seat: wl_seat::WlSeat, serial: Serial) {
        use smithay::desktop::{PopupKeyboardGrab, PopupPointerGrab, PopupUngrabStrategy};
        use smithay::input::pointer::Focus;
        let Some(seat) = Seat::<Self>::from_resource(&seat) else { return };
        let kind = PopupKind::Xdg(surface);
        let Ok(root) = find_popup_root_surface(&kind) else { return };
        let Ok(mut grab) = self.popups.grab_popup(root, kind, &seat, serial) else { return };
        if let Some(keyboard) = seat.get_keyboard() {
            if keyboard.is_grabbed() && !(keyboard.has_grab(serial) || keyboard.has_grab(grab.previous_serial().unwrap_or(serial))) {
                grab.ungrab(PopupUngrabStrategy::All);
                return;
            }
            keyboard.set_focus(self, grab.current_grab(), serial);
            keyboard.set_grab(self, PopupKeyboardGrab::new(&grab), serial);
        }
        if let Some(pointer) = seat.get_pointer() {
            if pointer.is_grabbed()
                && !(pointer.has_grab(serial) || pointer.has_grab(grab.previous_serial().unwrap_or_else(|| grab.serial())))
            {
                grab.ungrab(PopupUngrabStrategy::All);
                return;
            }
            pointer.set_grab(self, PopupPointerGrab::new(&grab), serial, Focus::Keep);
            self.popup_grab = Some((grab, serial));
        }
    }
}

delegate_xdg_shell!(Nocta);

impl Nocta {
    fn handle_xdg_commit(&mut self, surface: &WlSurface) {
        if let Some(window) = self.window_for_surface(surface) {
            let initial_sent = with_states(surface, |states| {
                states.data_map.get::<XdgToplevelSurfaceData>().map(|d| d.lock().unwrap().initial_configure_sent).unwrap_or(true)
            });
            if !initial_sent {
                // Windows-Programme rechnen mit ihrer eigenen ersten Größe und ziehen danach nach
                if !self.is_windows_program(surface) {
                    self.hint_remembered(&window);
                }
                window.toplevel().unwrap().send_configure();
            }
        }
        self.popups.commit(surface);
        if let Some(PopupKind::Xdg(xdg)) = self.popups.find_popup(surface) {
            if !xdg.is_initial_configure_sent() {
                let _ = xdg.send_configure();
            }
        }
    }

    /// Gehört die Fläche einem Windows-Programm, also einem Prozess von nocta-run?
    fn is_windows_program(&self, surface: &WlSurface) -> bool {
        let client = self.display_handle.get_client(surface.id()).ok();
        let pid = client.and_then(|c| c.get_credentials(&self.display_handle).ok()).map(|c| c.pid);
        let exe = pid.and_then(|p| std::fs::read_link(format!("/proc/{p}/exe")).ok());
        // Nach einem Update im Betrieb hängt der Kernel „ (deleted)“ an
        exe.and_then(|e| Some(e.file_name()?.to_string_lossy().starts_with("nocta-run"))).unwrap_or(false)
    }

    /// Nocta-Rahmen eines Fensters weglassen oder zurückgeben. Windows-Programme zeigen erst nach
    /// dem Öffnen, dass sie ihre Titelleiste selbst zeichnen: Die Oberkante bleibt dann stehen,
    /// maximierte und eingerastete Fenster füllen weiter ihre Fläche.
    fn set_own_titlebar(&mut self, window: &Window, own: bool) {
        let data = WindowData::get(window);
        let before = decorations::frame_top(window);
        data.csd.set(own);
        self.needs_redraw = true;
        let shift = decorations::frame_top(window) - before;
        if shift == 0 || !data.placed.get() {
            return;
        }
        if let Some(mut r) = data.restore.get() {
            r.loc.y += shift;
            data.restore.set(Some(r));
        }
        if decorations::is_maximized(window) || data.snapped.get().is_some() {
            if let Some(output) = self.output_of_window(window) {
                self.refit_windows(&output);
            }
        } else if let Some(loc) = self.space.element_location(window) {
            self.relocate(window, (loc.x, loc.y + shift));
        }
    }

    /// Platziert ein neues Fenster: zentriert, leicht kaskadiert, mit Platz für die Titelleiste.
    pub fn place_new_window(&mut self, window: &Window) {
        // Neue Fenster öffnen auf dem Bildschirm, auf dem der Mauszeiger steht
        let Some(output) = self.active_output() else {
            return;
        };
        let Some(out) = self.space.output_geometry(&output) else {
            return;
        };
        let tb = decorations::frame_top(window);
        let data = WindowData::get(window);
        if data.fullscreen.get().is_some() {
            // Startet im Vollbild (vor dem ersten Buffer angefragt): ganzer Bildschirm; für später
            // eine mittige Lage mit zwei Dritteln der Fläche merken
            let (w, h) = (out.size.w * 2 / 3, out.size.h * 2 / 3);
            let back = Rectangle::new((out.loc.x + (out.size.w - w) / 2, out.loc.y + (out.size.h - h + tb) / 2).into(), (w, h - tb).into());
            data.fullscreen.set(Some(back));
            data.placed.set(true);
            self.space.map_element(window.clone(), out.loc, true);
            self.focus_window(window, smithay::utils::SERIAL_COUNTER.next_serial());
            return;
        }
        // Nutzbarer Bereich (ohne Leiste und Dock). Zu große Fenster (Electron-Apps merken sich
        // ihre letzte Größe, oft von einem anderen Bildschirm) werden passend verkleinert.
        let area = self.usable_area(&output).unwrap_or(out);
        // Abstand zu Leiste, Dock und Rand wie bei eingerasteten Fenstern
        let g = nocta_design::tokens().spacing("sm") as i32;
        let area = if area.size.w > 4 * g && area.size.h > 4 * g {
            Rectangle::new((area.loc.x + g, area.loc.y + g).into(), (area.size.w - 2 * g, area.size.h - 2 * g).into())
        } else {
            area
        };
        if crate::video_window::is_video_window(window) {
            self.place_video_window(window, area);
            return;
        }
        let mut size = window.geometry().size;
        let (max_w, max_h) = (area.size.w, (area.size.h - tb).max(1));
        if size.w > max_w || size.h > max_h {
            size = (size.w.min(max_w), size.h.min(max_h)).into();
            if let Some(t) = window.toplevel() {
                t.with_pending_state(|st| st.size = Some(size));
                t.send_pending_configure();
            }
        }
        // Dateidialog von Nocta: gehört zum Fenster, aus dem er geöffnet wurde (es hat gerade den
        // Fokus), und öffnet mittig darüber
        if Self::app_id_of(window) == "nocta-files-pick" {
            if let Some(parent) = self.focused_window().filter(|p| p != window) {
                *WindowData::get(window).dialog_of.borrow_mut() = Some(parent.clone());
            }
        }
        if let Some(parent) = self.dialog_parent(window) {
            if let Some(pl) = self.space.element_location(&parent) {
                let ps = parent.geometry().size;
                let x = (pl.x + (ps.w - size.w) / 2).min(area.loc.x + area.size.w - size.w).max(area.loc.x);
                let y = (pl.y + (ps.h - size.h) / 2).min(area.loc.y + tb + max_h - size.h).max(area.loc.y + tb);
                WindowData::get(window).placed.set(true);
                WindowData::get(window).anim.start(crate::anim::Kind::Open);
                self.queue_sound("window-open");
                self.space.map_element(window.clone(), (x, y), true);
                self.focus_window(window, smithay::utils::SERIAL_COUNTER.next_serial());
                return;
            }
        }
        // Die Passwortabfrage liegt immer ganz oben, auch über angehefteten Fenstern und Vollbild:
        // Ein Klick daneben verdeckte sie sonst, und das fragende Programm wartet scheinbar grundlos
        let asks = Self::app_id_of(window) == PASSWORD_APP;
        if asks {
            WindowData::get(window).pinned.set(true);
            window.override_z_index(smithay::desktop::space::RenderZindex::Shell as u8 + 2);
        }
        if self.place_remembered(window, &output) {
            WindowData::get(window).placed.set(true);
            WindowData::get(window).anim.start(crate::anim::Kind::Open);
            self.queue_sound("window-open");
            self.focus_window(window, smithay::utils::SERIAL_COUNTER.next_serial());
            return;
        }
        let step = if asks { 0 } else { 28 * (self.cascade % 6) };
        self.cascade += !asks as i32;
        let x = (area.loc.x + (area.size.w - size.w) / 2 + step).min(area.loc.x + area.size.w - size.w).max(area.loc.x);
        let y = (area.loc.y + tb + (max_h - size.h) / 2 + step).min(area.loc.y + tb + max_h - size.h).max(area.loc.y + tb);
        WindowData::get(window).placed.set(true);
        WindowData::get(window).anim.start(crate::anim::Kind::Open);
        self.queue_sound("window-open");
        self.space.map_element(window.clone(), (x, y), true);
        self.focus_window(window, smithay::utils::SERIAL_COUNTER.next_serial());
    }

    /// Vollbild: deckt den ganzen Bildschirm (auch Leiste und Dock), ohne Titelleiste und Rand.
    /// Zurück an die alte Lage und Größe; ein maximiertes Fenster bleibt maximiert.
    pub fn set_fullscreen(&mut self, window: &Window, on: bool, output: Option<smithay::output::Output>) {
        let Some(toplevel) = window.toplevel() else { return };
        let data = WindowData::get(window);
        if on {
            let Some(output) = output.or_else(|| self.output_of_window(window)) else { return };
            let Some(geo) = self.space.output_geometry(&output) else { return };
            if data.fullscreen.get().is_none() {
                let loc = self.space.element_location(window).unwrap_or_default();
                data.fullscreen.set(Some(Rectangle::new(loc, window.geometry().size)));
            }
            toplevel.with_pending_state(|s| {
                s.states.set(xdg_toplevel::State::Fullscreen);
                s.size = Some(geo.size);
            });
            data.anim.clear();
            self.relocate(&window, geo.loc);
        } else {
            let Some(r) = data.fullscreen.take() else { return };
            toplevel.with_pending_state(|s| {
                s.states.unset(xdg_toplevel::State::Fullscreen);
                s.size = Some(r.size);
            });
            self.relocate(&window, r.loc);
        }
        toplevel.send_pending_configure();
        self.focus_window(window, smithay::utils::SERIAL_COUNTER.next_serial());
        self.needs_redraw = true;
    }

    /// Vollbild mit kleinerem Puffer als der Bildschirm (z. B. 16:9-Spiel oder -Video auf 21:9
    /// oder 32:9): mittig setzen, die Ränder werden schwarz (render.rs, Letterbox). Nie strecken.
    pub fn center_fullscreen(&mut self, window: &Window) {
        if WindowData::get(window).fullscreen.get().is_none() || window.toplevel().is_none() {
            return;
        }
        let Some(output) = self.output_of_window(window) else { return };
        let Some(geo) = self.space.output_geometry(&output) else { return };
        let size = window.geometry().size;
        if size.w <= 0 || size.h <= 0 {
            return;
        }
        let want = geo.loc + smithay::utils::Point::from(((geo.size.w - size.w).max(0) / 2, (geo.size.h - size.h).max(0) / 2));
        if self.space.element_location(window) != Some(want) {
            self.relocate(&window, want);
        }
    }

    /// Oberstes Fenster eines Bildschirms, wenn es im Vollbild ist (Leiste und Dock weichen dann)
    pub fn fullscreen_on(&self, output: &smithay::output::Output) -> Option<Window> {
        let geo = self.space.output_geometry(output)?;
        for w in self.space.elements().rev() {
            let Some(rect) = self.space.element_location(w).map(|l| Rectangle::new(l, w.geometry().size)) else { continue };
            // Ragt ein Fenster des Nachbarbildschirms nur herüber, bleibt das Spiel hier Vollbild
            if !rect.overlaps(geo) || self.output_of_window(w).is_some_and(|o| o != *output) {
                continue;
            }
            let popup = w.x11_surface().is_some_and(|x| x.is_override_redirect());
            if decorations::is_fullscreen(w) || (popup && rect.contains_rect(geo)) {
                return Some(w.clone());
            }
            // Menüs, Einblendungen (Steam) und angeheftete Fenster liegen über dem Vollbild, beenden es aber nicht
            if !popup && !WindowData::get(w).pinned.get() {
                return None;
            }
        }
        None
    }

    /// Maximieren: füllt den nutzbaren Bereich (unter der Leiste), Titelleiste eingeschlossen.
    pub fn set_maximized(&mut self, window: &Window, on: bool) {
        if let Some(x) = window.x11_surface() {
            // X11-Fenster mit Nocta-Rahmen (Maximieren-Knopf): wie ihre eigene Anfrage
            if on {
                self.x11_maximize(x);
            } else {
                self.x11_unmaximize(x);
            }
            return;
        }
        let Some(toplevel) = window.toplevel() else {
            return;
        };
        // Maximieren auf dem Bildschirm, auf dem das Fenster überwiegend liegt
        let Some(output) = self.output_of_window(window) else {
            return;
        };
        // Nutzbarer Bereich (ohne Leiste), sonst läge die Titelleiste unter der Leiste
        let Some(area) = self.usable_area(&output).or_else(|| self.space.output_geometry(&output)) else {
            return;
        };
        // Gleicher Rand wie eingerastete Fenster: rund und frei schwebend, nicht randlos
        let g = nocta_design::tokens().spacing("sm") as i32;
        let out = Rectangle::<i32, smithay::utils::Logical>::new(
            (area.loc.x + g, area.loc.y + g).into(),
            (area.size.w - 2 * g, area.size.h - 2 * g).into(),
        );
        let data = WindowData::get(window);
        let tb = decorations::frame_top(window);
        let from = self.space.element_location(window).map(|l| decorations::visual_rect(window, l));
        let was = toplevel.with_pending_state(|s| s.states.contains(xdg_toplevel::State::Maximized));
        if was != on && data.placed.get() {
            self.queue_sound(if on { "maximize" } else { "unmaximize" });
        }
        if on {
            if data.restore.get().is_none() {
                let loc = self.space.element_location(window).unwrap_or_default();
                data.restore.set(Some(Rectangle::new(loc, window.geometry().size)));
            }
            toplevel.with_pending_state(|s| {
                s.states.set(xdg_toplevel::State::Maximized);
                s.size = Some((out.size.w, out.size.h - tb).into());
            });
            self.relocate(&window, (out.loc.x, out.loc.y + tb));
        } else {
            // Ohne brauchbare alte Größe (z. B. App startete maximiert, alte Größe 0×0): zwei
            // Drittel der Fläche, mittig – sonst schrumpfte das Fenster beim Zurückholen auf
            // fast nichts und wirkte wie verschwunden.
            // Eingerastete kommen an ihren Platz zurück (die alte Größe bleibt fürs Herausziehen gemerkt)
            let slot = data.snapped.get().map(|s| crate::snap::zone_rect(area, s.fraction()));
            let slot = slot.map(|r| Rectangle::new((r.loc.x, r.loc.y + tb).into(), (r.size.w, r.size.h - tb).into()));
            let restore = slot.or_else(|| {
                data.restore.take().filter(|r| r.size.w >= 200 && r.size.h >= 150).or_else(|| {
                    let (w, h) = (out.size.w * 2 / 3, (out.size.h * 2 / 3).max(150));
                    Some(Rectangle::new(
                        (out.loc.x + (out.size.w - w) / 2, out.loc.y + (out.size.h - h) / 2 + tb).into(),
                        (w, h - tb).into(),
                    ))
                })
            });
            toplevel.with_pending_state(|s| {
                s.states.unset(xdg_toplevel::State::Maximized);
                s.size = restore.map(|r| r.size);
            });
            if let Some(r) = restore {
                self.relocate(&window, r.loc);
            }
        }
        toplevel.send_pending_configure();
        // Weich von der alten zur neuen Größe gleiten (Inhalt wird gestreckt, bis der Client nachzieht)
        if let (Some(from), Some(l)) = (from, self.space.element_location(window)) {
            let to = decorations::visual_rect(window, l);
            data.anim.start(crate::anim::Kind::Resize { from, to });
        }
        self.note_window(window);
        self.needs_redraw = true;
    }

    fn unconstrain_popup(&self, popup: &PopupSurface) {
        let Ok(root) = find_popup_root_surface(&PopupKind::Xdg(popup.clone())) else {
            return;
        };
        let Some(window) = self.window_for_surface(&root) else {
            return;
        };
        let Some(output) = self.output_of_window(&window) else {
            return;
        };
        let Some(output_geo) = self.space.output_geometry(&output) else {
            return;
        };
        let Some(window_geo) = self.space.element_geometry(&window) else {
            return;
        };
        let mut target = output_geo;
        target.loc -= get_popup_toplevel_coords(&PopupKind::Xdg(popup.clone()));
        target.loc -= window_geo.loc;
        popup.with_pending_state(|state| {
            state.geometry = state.positioner.get_unconstrained_geometry(target);
        });
    }
}

// ---- xdg_decoration ------------------------------------------------------------------------

impl XdgDecorationHandler for Nocta {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        toplevel.with_pending_state(|s| s.decoration_mode = Some(DecorationMode::ServerSide));
        if toplevel.is_initial_configure_sent() {
            toplevel.send_pending_configure();
        }
    }
    fn request_mode(&mut self, toplevel: ToplevelSurface, mode: DecorationMode) {
        // Wünscht eine App ausdrücklich „clientseitig“ (Electron ohne Systemrahmen zeichnet eigene
        // Knöpfe), bekommt sie keinen zweiten Nocta-Rahmen, sondern Schatten und runde Ecken
        // (D-094). Alle anderen bleiben bei Server-Side, damit Fenster einheitlich aussehen.
        // Apps mit unvollständigem eigenem Knopfsatz (Claude) bekommen trotzdem den Nocta-Rahmen
        // (D-105): dann auch „serverseitig“ melden, damit sie keinen eigenen Rahmen zeichnen.
        let app_id = smithay::wayland::compositor::with_states(toplevel.wl_surface(), |s| {
            s.data_map.get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().app_id.clone())
        })
        .unwrap_or_default();
        // Windows-Programme bitten nur darum, wenn sie ihre Knöpfe selbst zeichnen (nocta-pe)
        let windows = self.is_windows_program(toplevel.wl_surface());
        let csd = mode == DecorationMode::ClientSide && (windows || !decorations::incomplete_own_controls(&app_id));
        let window = self.space.elements().find(|w| w.toplevel() == Some(&toplevel)).cloned();
        if let Some(w) = window {
            WindowData::get(&w).windows_program.set(windows);
            self.set_own_titlebar(&w, csd);
        }
        toplevel
            .with_pending_state(|s| s.decoration_mode = Some(if csd { DecorationMode::ClientSide } else { DecorationMode::ServerSide }));
        if toplevel.is_initial_configure_sent() {
            toplevel.send_pending_configure();
        }
    }
    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        let window = self.space.elements().find(|w| w.toplevel() == Some(&toplevel)).cloned();
        if let Some(w) = window {
            self.set_own_titlebar(&w, false);
        }
        self.new_decoration(toplevel);
    }
}
delegate_xdg_decoration!(Nocta);

// GTK 3 kennt xdg-decoration nicht, aber KDEs älteres server-decoration-Protokoll. Wie bei
// xdg-decoration bleibt Nocta bei Server-Side, damit alle Fenster gleich aussehen.
impl smithay::wayland::shell::kde::decoration::KdeDecorationHandler for Nocta {
    fn kde_decoration_state(&self) -> &smithay::wayland::shell::kde::decoration::KdeDecorationState {
        &self.kde_decoration_state
    }
    fn new_decoration(
        &mut self,
        _surface: &WlSurface,
        decoration: &smithay::reexports::wayland_protocols_misc::server_decoration::server::org_kde_kwin_server_decoration::OrgKdeKwinServerDecoration,
    ) {
        decoration
            .mode(smithay::reexports::wayland_protocols_misc::server_decoration::server::org_kde_kwin_server_decoration::Mode::Server);
    }
    fn request_mode(
        &mut self,
        _surface: &WlSurface,
        decoration: &smithay::reexports::wayland_protocols_misc::server_decoration::server::org_kde_kwin_server_decoration::OrgKdeKwinServerDecoration,
        _mode: smithay::reexports::wayland_server::WEnum<
            smithay::reexports::wayland_protocols_misc::server_decoration::server::org_kde_kwin_server_decoration::Mode,
        >,
    ) {
        decoration
            .mode(smithay::reexports::wayland_protocols_misc::server_decoration::server::org_kde_kwin_server_decoration::Mode::Server);
    }
}
smithay::delegate_kde_decoration!(Nocta);

// ---- wl_seat / data_device / output ------------------------------------------------------------

impl SeatHandler for Nocta {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Nocta> {
        &mut self.seat_state
    }

    fn led_state_changed(&mut self, _seat: &Seat<Self>, leds: smithay::input::keyboard::LedState) {
        self.set_leds(leds);
    }

    fn cursor_image(&mut self, _seat: &Seat<Self>, image: smithay::input::pointer::CursorImageStatus) {
        self.cursor_status = image;
        self.needs_redraw = true;
    }

    fn focus_changed(&mut self, seat: &Seat<Self>, focused: Option<&WlSurface>) {
        let dh = &self.display_handle;
        let client = focused.and_then(|s| dh.get_client(s.id()).ok());
        set_data_device_focus(dh, seat, client.clone());
        set_primary_focus(dh, seat, client);
        self.text_inputs.focus(focused);
        self.osk.focus_changed();
        // Aktivierungszustand der Fenster nachführen (für aktive/inaktive Titelleisten).
        for w in self.space.elements() {
            let active = w.wl_surface().is_some_and(|s| Some(&*s) == focused);
            if w.set_activated(active) {
                if let Some(t) = w.toplevel() {
                    t.send_pending_configure();
                }
            }
        }
        self.needs_redraw = true;
    }
}

// Wie `delegate_seat!`, aber mit eigenem wl_seat: Nocta merkt sich, welche Programme `wl_touch`
// anfordern. Alle anderen bekommen Touch als Maus übersetzt (touch.rs).
use smithay::reexports::wayland_server::protocol::{wl_keyboard, wl_pointer, wl_touch};
use smithay::reexports::wayland_server::{
    delegate_dispatch, delegate_global_dispatch, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New,
};
use smithay::wayland::seat::{KeyboardUserData, PointerUserData, SeatGlobalData, SeatUserData, TouchUserData};
delegate_global_dispatch!(Nocta: [wl_seat::WlSeat: SeatGlobalData<Nocta>] => SeatState<Nocta>);
delegate_dispatch!(Nocta: [wl_pointer::WlPointer: PointerUserData<Nocta>] => SeatState<Nocta>);
delegate_dispatch!(Nocta: [wl_keyboard::WlKeyboard: KeyboardUserData<Nocta>] => SeatState<Nocta>);
delegate_dispatch!(Nocta: [wl_touch::WlTouch: TouchUserData<Nocta>] => SeatState<Nocta>);

impl Dispatch<wl_seat::WlSeat, SeatUserData<Nocta>> for Nocta {
    fn request(
        state: &mut Self,
        client: &Client,
        seat: &wl_seat::WlSeat,
        request: wl_seat::Request,
        data: &SeatUserData<Nocta>,
        dh: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        if let (wl_seat::Request::GetTouch { .. }, Some(c)) = (&request, client.get_data::<ClientState>()) {
            c.touch.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        <SeatState<Nocta> as Dispatch<wl_seat::WlSeat, SeatUserData<Nocta>, Nocta>>::request(state, client, seat, request, data, dh, init)
    }

    fn destroyed(
        state: &mut Self,
        id: smithay::reexports::wayland_server::backend::ClientId,
        seat: &wl_seat::WlSeat,
        data: &SeatUserData<Nocta>,
    ) {
        <SeatState<Nocta> as Dispatch<wl_seat::WlSeat, SeatUserData<Nocta>, Nocta>>::destroyed(state, id, seat, data)
    }
}

// Stift: ebenso merken, wer `tablet-v2` spricht (pen.rs)
use smithay::reexports::wayland_protocols::wp::tablet::zv2::server::{
    zwp_tablet_manager_v2::ZwpTabletManagerV2, zwp_tablet_seat_v2::ZwpTabletSeatV2, zwp_tablet_tool_v2::ZwpTabletToolV2,
    zwp_tablet_v2::ZwpTabletV2,
};
use smithay::wayland::tablet_manager::{TabletManagerState, TabletSeatUserData, TabletToolUserData, TabletUserData};
impl GlobalDispatch<ZwpTabletManagerV2, ()> for Nocta {
    fn bind(state: &mut Self, dh: &DisplayHandle, client: &Client, r: New<ZwpTabletManagerV2>, data: &(), init: &mut DataInit<'_, Self>) {
        if let Some(c) = client.get_data::<ClientState>() {
            c.tablet.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        <TabletManagerState as GlobalDispatch<ZwpTabletManagerV2, (), Nocta>>::bind(state, dh, client, r, data, init)
    }
}
delegate_dispatch!(Nocta: [ZwpTabletManagerV2: ()] => TabletManagerState);
delegate_dispatch!(Nocta: [ZwpTabletSeatV2: TabletSeatUserData] => TabletManagerState);
delegate_dispatch!(Nocta: [ZwpTabletToolV2: TabletToolUserData] => TabletManagerState);
delegate_dispatch!(Nocta: [ZwpTabletV2: TabletUserData] => TabletManagerState);

// Cursor-Formen (wp_cursor_shape_v1): Apps nennen eine Form, Nocta zeichnet sie selbst
impl smithay::wayland::tablet_manager::TabletSeatHandler for Nocta {
    /// Zeigerbild für den Stift: Nocta zeichnet überall denselben Ring, außer das Programm will keinen,
    /// weil es selbst zeigt, wo der Stift ist (Penumbra: Farbe und Dicke)
    fn tablet_tool_image(
        &mut self,
        _tool: &smithay::backend::input::TabletToolDescriptor,
        image: smithay::input::pointer::CursorImageStatus,
    ) {
        self.pen.hidden = matches!(image, smithay::input::pointer::CursorImageStatus::Hidden);
        self.needs_redraw = true;
    }
}
smithay::delegate_cursor_shape!(Nocta);

impl SelectionHandler for Nocta {
    type SelectionUserData = ();

    /// Eine Wayland-App hat kopiert: Xwayland erfährt es, damit X-Programme einfügen können.
    fn new_selection(
        &mut self,
        ty: smithay::wayland::selection::SelectionTarget,
        source: Option<smithay::wayland::selection::SelectionSource>,
        _seat: smithay::input::Seat<Self>,
    ) {
        if let Some(xwm) = self.xwm.as_mut() {
            if let Err(e) = xwm.new_selection(ty, source.map(|s| s.mime_types())) {
                tracing::warn!("Zwischenablage an X11 nicht weitergegeben: {e}");
            }
        }
    }

    /// Eine Wayland-App fügt ein, was ein X-Programm kopiert hat.
    fn send_selection(
        &mut self,
        ty: smithay::wayland::selection::SelectionTarget,
        mime_type: String,
        fd: std::os::unix::io::OwnedFd,
        _seat: smithay::input::Seat<Self>,
        _user_data: &(),
    ) {
        if let Some(xwm) = self.xwm.as_mut() {
            if let Err(e) = xwm.send_selection(ty, mime_type, fd, self.loop_handle.clone()) {
                tracing::warn!("Zwischenablage aus X11 nicht lesbar: {e}");
            }
        }
    }
}
impl smithay::wayland::selection::wlr_data_control::DataControlHandler for Nocta {
    fn data_control_state(&self) -> &smithay::wayland::selection::wlr_data_control::DataControlState {
        &self.data_control_state
    }
}
smithay::delegate_data_control!(Nocta);
impl DataDeviceHandler for Nocta {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device_state
    }
}
// Ziehen und Ablegen: dnd.rs

// Primary Selection (markieren = kopieren, mittlere Maustaste = einfügen), z. B. im Terminal
impl PrimarySelectionHandler for Nocta {
    fn primary_selection_state(&self) -> &PrimarySelectionState {
        &self.primary_selection_state
    }
}
smithay::delegate_primary_selection!(Nocta);

impl smithay::wayland::fractional_scale::FractionalScaleHandler for Nocta {
    fn new_fractional_scale(&mut self, surface: WlSurface) {
        // Client kann gebrochen skalieren: gleich die Skalierung seines Bildschirms mitteilen
        let zoom = self.scale_for_surface(&surface);
        let layer = self.space.outputs().find_map(|o| {
            let map = smithay::desktop::layer_map_for_output(o);
            let l = map.layer_for_surface(&surface, smithay::desktop::WindowSurfaceType::TOPLEVEL);
            l.map(|l| l.namespace().to_string())
        });
        match layer {
            Some(n) => crate::display::announce_layer(&surface, &n, zoom),
            None => crate::display::announce(&surface, zoom),
        }
    }
}
smithay::delegate_fractional_scale!(Nocta);
smithay::delegate_viewporter!(Nocta);

impl OutputHandler for Nocta {}
delegate_output!(Nocta);
