//! Xwayland: X11-Programme (z. B. Steam, ältere Spiele) als Fenster im Compositor.
//!
//! Der Compositor startet Xwayland selbst (smithay `XWayland::spawn`), setzt `DISPLAY` für
//! seine Kindprozesse und führt als X11-Fenstermanager (smithay `X11Wm`): Fenster werden wie
//! Wayland-Fenster in den Space gelegt, Menüs/Tooltips (override-redirect) an ihrer Lage,
//! Vollbild deckt den Bildschirm, die Zwischenablage wird in beide Richtungen weitergereicht.
//! X11-Fenster bekommen keine Nocta-Titelleiste (sie zeichnen ihren Rahmen meist selbst).
//! Tastaturfokus: Wayland-Fokus auf die Fläche plus X-Eingabefokus (`focus_x11`).

use crate::decorations::WindowData;
use crate::state::Nocta;
use smithay::desktop::Window;
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::selection::data_device::{
    clear_data_device_selection, current_data_device_selection_userdata, request_data_device_client_selection, set_data_device_selection,
};
use smithay::wayland::selection::primary_selection::{
    clear_primary_selection, current_primary_selection_userdata, request_primary_client_selection, set_primary_selection,
};
use smithay::wayland::selection::SelectionTarget;
use smithay::wayland::xwayland_shell::{XWaylandShellHandler, XWaylandShellState};
use smithay::xwayland::xwm::{Reorder, ResizeEdge, WmWindowProperty, XwmId};
use smithay::xwayland::{X11Surface, X11Wm, XWayland, XWaylandEvent, XwmHandler};
use std::os::unix::io::OwnedFd;

/// Xwayland starten. `DISPLAY` gilt sofort (die Sockets lauschen schon; X-Programme, die vor
/// „bereit“ verbinden, warten einfach). Fehlt Xwayland, läuft der Compositor ohne X11 weiter.
pub fn start(event_loop: &mut EventLoop<'static, Nocta>, state: &mut Nocta) {
    if std::env::var("NOCTA_XWAYLAND").is_ok_and(|v| v == "0") {
        return;
    }
    let (xwayland, client) = match XWayland::spawn(
        &state.display_handle,
        None,
        std::iter::empty::<(String, String)>(),
        true,
        std::process::Stdio::null(),
        std::process::Stdio::null(),
        |_| (),
    ) {
        Ok(x) => x,
        Err(e) => {
            tracing::warn!("Xwayland nicht gestartet (X11-Programme gehen nicht): {e}");
            return;
        }
    };
    let xdisp = xwayland.display_number();
    // SAFETY: single-threaded beim Start; DISPLAY gilt für danach gestartete Kindprozesse.
    unsafe { std::env::set_var("DISPLAY", format!(":{xdisp}")) };
    state.xdisplay = Some(xdisp);
    let res = event_loop.handle().insert_source(xwayland, move |event, _, state: &mut Nocta| match event {
        XWaylandEvent::Ready { x11_socket, display_number } => {
            match X11Wm::start_wm(state.loop_handle.clone(), x11_socket, client.clone()) {
                Ok(wm) => {
                    state.xwm = Some(wm);
                    crate::xdnd::init(state);
                    tracing::info!("Xwayland bereit auf :{display_number}");
                }
                Err(e) => tracing::warn!("X11-Fenstermanager nicht gestartet: {e}"),
            }
        }
        XWaylandEvent::Error => tracing::warn!("Xwayland ist beim Start abgestürzt"),
    });
    if let Err(e) = res {
        tracing::warn!("Xwayland-Ereignisquelle: {e}");
    }
    tracing::info!("Xwayland gestartet auf :{xdisp}");
}

/// Eigene, schlanke X-Verbindung für Fokus und Eigenschaften, die smithay nicht liest
fn x11_conn(state: &mut Nocta) -> Option<&smithay::reexports::x11rb::rust_connection::RustConnection> {
    if state.x11_focus_conn.is_none() {
        let d = state.xdisplay?;
        match smithay::reexports::x11rb::rust_connection::RustConnection::connect(Some(&format!(":{d}"))) {
            Ok((c, _)) => state.x11_focus_conn = Some(c),
            Err(e) => tracing::debug!("X-Verbindung: {e}"),
        }
    }
    state.x11_focus_conn.as_ref()
}

/// Liegt der X-Eingabefokus schon im Fenster `id` oder in einem seiner Kinder? Java legt ihn in ein
/// unsichtbares Kindfenster.
fn x11_focus_inside(state: &mut Nocta, id: u32) -> bool {
    use smithay::reexports::x11rb::protocol::xproto::ConnectionExt;
    let Some(c) = x11_conn(state) else { return false };
    let Some(mut at) = c.get_input_focus().ok().and_then(|r| r.reply().ok()).map(|r| r.focus) else { return false };
    // 0 und 1 heißen „keiner“ und „Fenster unter dem Zeiger“. Die Tiefe ist zur Sicherheit begrenzt.
    for _ in 0..32 {
        if at == id {
            return true;
        }
        if at <= 1 {
            return false;
        }
        let Some(tree) = c.query_tree(at).ok().and_then(|r| r.reply().ok()) else { return false };
        at = tree.parent;
    }
    false
}

/// X-Eingabefokus auf ein X11-Fenster setzen (der Wayland-Fokus allein reicht Xwayland nicht).
/// Hat das Fenster ihn schon, bleibt er unangetastet: Neu setzen nähme ihn dem Kindfenster weg, und
/// Java schließt bei jedem Fokusverlust seine offenen Auswahllisten (D-165).
/// Schlägt die Verbindung fehl, bleibt es beim Wayland-Fokus.
fn set_x11_focus(state: &mut Nocta, x: &X11Surface) {
    use smithay::reexports::x11rb::connection::Connection;
    use smithay::reexports::x11rb::protocol::xproto::{ConnectionExt, InputFocus};
    if x11_focus_inside(state, x.window_id()) {
        return;
    }
    if let Some(c) = x11_conn(state) {
        let ok = c.set_input_focus(InputFocus::POINTER_ROOT, x.window_id(), smithay::reexports::x11rb::CURRENT_TIME).is_ok()
            && c.flush().is_ok();
        if !ok {
            state.x11_focus_conn = None;
        }
    }
}

/// X11-Fenster fokussieren und im X-Stapel nach vorn holen
pub fn focus_x11(state: &mut Nocta, x: &X11Surface) {
    set_x11_focus(state, x);
    if let Some(wm) = state.xwm.as_mut() {
        let _ = wm.raise_window(x);
    }
}

/// Lage nach dem Abbilden noch einmal melden. Java verwirft die erste Meldung, wenn sie zusammen mit
/// dem Umhängen in den Rahmen ankommt, hält das Fenster dann für oben links und wertet jeden Klick in
/// eine Auswahlliste als Klick daneben (D-165). Zweimal, falls das Programm beim Start lange beschäftigt ist.
fn repeat_position(state: &mut Nocta, x: &X11Surface) {
    use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
    for ms in [150, 1000] {
        let x = x.clone();
        let timer = Timer::from_duration(std::time::Duration::from_millis(ms));
        let armed = state.loop_handle.insert_source(timer, move |_, _, state: &mut Nocta| {
            if window_of(state, &x).is_some() {
                let _ = x.configure(None);
            }
            TimeoutAction::Drop
        });
        if let Err(e) = armed {
            tracing::warn!("Uhr für die Fensterlage: {e}");
        }
    }
}

/// Linke obere Ecke für ein Vollbild der Größe `size`, mittig auf dem Bildschirm `out`.
pub fn fullscreen_centered(out: Rectangle<i32, Logical>, size: smithay::utils::Size<i32, Logical>) -> smithay::utils::Point<i32, Logical> {
    (out.loc.x + (out.size.w - size.w).max(0) / 2, out.loc.y + (out.size.h - size.h).max(0) / 2).into()
}

/// Freier Bereich mit demselben Abstand zu Leiste, Dock und Rand wie eingerastete Fenster
fn inset(a: Rectangle<i32, Logical>) -> Rectangle<i32, Logical> {
    let g = nocta_design::tokens().spacing("sm") as i32;
    if a.size.w <= 4 * g || a.size.h <= 4 * g {
        return a;
    }
    Rectangle::new((a.loc.x + g, a.loc.y + g).into(), (a.size.w - 2 * g, a.size.h - 2 * g).into())
}

/// Wie `decorations::has_frame`, aber schon vor dem Abbilden (ohne `Window`)
fn x11_wants_frame(x: &X11Surface) -> bool {
    use smithay::xwayland::xwm::WmWindowType as T;
    matches!(x.window_type(), None | Some(T::Normal | T::Dialog | T::Utility | T::Toolbar))
        && !x.is_override_redirect()
        && !x.is_decorated()
        && !x.is_fullscreen()
}

/// Randloses X11-Fenster? Spiele im „randlosen Fenstermodus“ nehmen einfach die Bildschirmgröße an,
/// ohne Vollbild zu verlangen.
fn x11_borderless(x: &X11Surface) -> bool {
    use smithay::xwayland::xwm::WmWindowType as T;
    matches!(x.window_type(), None | Some(T::Normal)) && !x.is_override_redirect() && x.is_decorated()
}

/// Steht Vollbild schon vor dem Abbilden in `_NET_WM_STATE`? So startet Wine/Proton Spiele. smithay
/// liest die Eigenschaft nicht, sondern kennt nur spätere Anfragen. Erst nach `set_mapped` aufrufen:
/// Vorher hält der Fenstermanager den X-Server noch gesperrt, und das Lesen würde hängen.
fn x11_wants_fullscreen(state: &mut Nocta, x: &X11Surface) -> bool {
    use smithay::reexports::x11rb::protocol::xproto::{AtomEnum, ConnectionExt};
    let Some(c) = x11_conn(state) else { return false };
    let atom = |name: &[u8]| c.intern_atom(false, name).ok()?.reply().ok().map(|r| r.atom);
    let (Some(prop), Some(full)) = (atom(b"_NET_WM_STATE"), atom(b"_NET_WM_STATE_FULLSCREEN")) else { return false };
    let reply = c.get_property(false, x.window_id(), prop, AtomEnum::ATOM, 0, 64).ok().and_then(|r| r.reply().ok());
    reply.and_then(|r| r.value32().map(|mut v| v.any(|a| a == full))).unwrap_or(false)
}

fn window_of(state: &Nocta, x: &X11Surface) -> Option<Window> {
    state.space.elements().find(|w| w.x11_surface() == Some(x)).cloned()
}

impl Nocta {
    /// Lage für ein neues X11-Fenster: im nutzbaren Bereich (ohne Leiste und Dock) des
    /// Bildschirms unter dem Mauszeiger, mit Platz für die Nocta-Titelleiste, falls es eine bekommt.
    fn x11_placement(&self, x: &X11Surface) -> Rectangle<i32, Logical> {
        let mut geo = x.geometry();
        // Vollbild genau auf einem Bildschirm verlangt: dort bleibt es, auch wenn der Zeiger woanders ist
        let exact = || self.space.outputs().find(|o| self.space.output_geometry(o) == Some(geo)).cloned();
        let Some(out) = x.is_fullscreen().then(exact).flatten().or_else(|| self.active_output()) else { return geo };
        let Some(full) = self.space.output_geometry(&out) else { return geo };
        if x.is_fullscreen() {
            return full;
        }
        if x.is_override_redirect() {
            return geo;
        }
        let area = self.usable_area(&out).unwrap_or(full);
        let top = if x11_wants_frame(x) { crate::decorations::titlebar_height() } else { 0 };
        let area = inset(Rectangle::new((area.loc.x, area.loc.y + top).into(), (area.size.w, (area.size.h - top).max(1)).into()));
        geo.size.w = geo.size.w.clamp(1, area.size.w);
        geo.size.h = geo.size.h.clamp(1, area.size.h);
        // Programme, die eine eigene Lage wünschen (≠ 0,0 und ganz im nutzbaren Bereich), behalten sie
        if geo.loc == (0, 0).into() || !area.contains_rect(geo) {
            geo.loc = (area.loc.x + (area.size.w - geo.size.w) / 2, area.loc.y + (area.size.h - geo.size.h) / 2).into();
        }
        geo
    }

    /// Maximieren in den nutzbaren Bereich, unter der Nocta-Titelleiste (falls vorhanden)
    pub fn x11_maximize(&mut self, x: &X11Surface) {
        let Some(w) = window_of(self, x) else { return };
        let Some(area) = self.output_of_window(&w).and_then(|o| self.usable_area(&o)) else { return };
        let top = crate::decorations::frame_top(&w);
        let area = Rectangle::new((area.loc.x, area.loc.y + top).into(), (area.size.w, area.size.h - top).into());
        let data = WindowData::get(&w);
        // Im Vollbild nur vormerken: Spiele verlangen gern beides, und Verschieben risse das Bild vom Rand
        if let Some(before) = data.fullscreen.get() {
            if data.restore.get().is_none() {
                data.restore.set(Some(before));
            }
            data.fullscreen.set(Some(area));
            let _ = x.set_maximized(true);
            return;
        }
        if data.restore.get().is_none() {
            data.restore.set(Some(Rectangle::new(self.space.element_location(&w).unwrap_or_default(), x.geometry().size)));
        }
        if !x.is_maximized() && data.placed.get() {
            self.queue_sound("maximize");
        }
        let _ = x.set_maximized(true);
        let _ = x.configure(area);
        self.relocate(&w, area.loc);
        self.needs_redraw = true;
    }

    pub fn x11_unmaximize(&mut self, x: &X11Surface) {
        let Some(w) = window_of(self, x) else { return };
        let data = WindowData::get(&w);
        if data.fullscreen.get().is_some() {
            let _ = x.set_maximized(false);
            if let Some(back) = data.restore.take() {
                data.fullscreen.set(Some(back));
            }
            return;
        }
        if x.is_maximized() {
            self.queue_sound("unmaximize");
        }
        let _ = x.set_maximized(false);
        if let Some(back) = WindowData::get(&w).restore.take() {
            let _ = x.configure(back);
            self.relocate(&w, back.loc);
        }
        self.needs_redraw = true;
    }

    fn x11_set_fullscreen(&mut self, x: &X11Surface, on: bool) {
        let Some(window) = window_of(self, x) else { return };
        let data = WindowData::get(&window);
        if on {
            let Some(out) = self.output_of_window(&window).or_else(|| self.active_output()) else { return };
            let Some(geo) = self.space.output_geometry(&out) else { return };
            if data.fullscreen.get().is_none() {
                let loc = self.space.element_location(&window).unwrap_or_default();
                data.fullscreen.set(Some(Rectangle::new(loc, x.geometry().size)));
            }
            let _ = x.set_fullscreen(true);
            let _ = x.configure(geo);
            self.relocate(&window, geo.loc);
        } else {
            let _ = x.set_fullscreen(false);
            data.fullscreen_auto.set(false);
            data.wants_screen.set(false);
            if let Some(back) = data.fullscreen.take() {
                let _ = x.configure(back);
                self.relocate(&window, back.loc);
            }
        }
        self.needs_redraw = true;
    }
}

impl XWaylandShellHandler for Nocta {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState {
        &mut self.xwayland_shell_state
    }

    /// Erst jetzt hat das X-Fenster eine Wayland-Fläche, die Tastaturfokus bekommen kann.
    fn surface_associated(&mut self, _xwm: XwmId, _wl: WlSurface, surface: X11Surface) {
        if surface.is_override_redirect() {
            return;
        }
        if let Some(w) = window_of(self, &surface) {
            self.focus_window(&w, smithay::utils::SERIAL_COUNTER.next_serial());
        }
    }
}
smithay::delegate_xwayland_shell!(Nocta);

impl XwmHandler for Nocta {
    fn xwm_state(&mut self, _xwm: XwmId) -> &mut X11Wm {
        self.xwm.as_mut().expect("X11-Fenstermanager läuft")
    }

    fn new_window(&mut self, _xwm: XwmId, _window: X11Surface) {}
    fn new_override_redirect_window(&mut self, _xwm: XwmId, _window: X11Surface) {}

    fn map_window_request(&mut self, _xwm: XwmId, x: X11Surface) {
        if let Err(e) = x.set_mapped(true) {
            tracing::warn!("X11-Fenster nicht abbildbar: {e}");
            return;
        }
        let auto =
            x11_borderless(&x) && self.space.outputs().any(|o| self.space.output_geometry(o).is_some_and(|g| g.size == x.geometry().size));
        let before = x.geometry();
        if !x.is_fullscreen() && (x11_wants_fullscreen(self, &x) || auto) {
            let _ = x.set_fullscreen(true);
        }
        let top = if x11_wants_frame(&x) { crate::decorations::titlebar_height() } else { 0 };
        let recalled = self.recall_x11(&x, top);
        let geo = recalled.map_or_else(|| self.x11_placement(&x), |(r, _)| r);
        let _ = x.configure(geo);
        let window = Window::new_x11_window(x.clone());
        WindowData::get(&window).placed.set(true);
        if x.is_fullscreen() {
            WindowData::get(&window).fullscreen.set(Some(before));
            WindowData::get(&window).fullscreen_auto.set(auto);
        }
        self.space.map_element(window.clone(), geo.loc, true);
        if recalled.is_some_and(|(_, maximized)| maximized) {
            WindowData::get(&window).placed.set(false); // ohne Ton für das Maximieren
            self.x11_maximize(&x);
            WindowData::get(&window).placed.set(true);
        }
        if !x.is_override_redirect() {
            repeat_position(self, &x);
            self.queue_sound("window-open");
            self.focus_window(&window, smithay::utils::SERIAL_COUNTER.next_serial());
        }
        self.needs_redraw = true;
    }

    fn mapped_override_redirect_window(&mut self, _xwm: XwmId, x: X11Surface) {
        if self.is_xdnd_window(x.window_id()) {
            return;
        }
        let loc = x.geometry().loc;
        let window = Window::new_x11_window(x);
        WindowData::get(&window).placed.set(true);
        // Menüs und Tipps liegen oben, das Fenster darunter bleibt das aktive
        self.space.map_element(window, loc, false);
        self.needs_redraw = true;
    }

    fn unmapped_window(&mut self, _xwm: XwmId, x: X11Surface) {
        if self.is_xdnd_window(x.window_id()) {
            return;
        }
        let focus = self.seat.get_keyboard().and_then(|k| k.current_focus());
        if let Some(w) = window_of(self, &x) {
            self.space.unmap_elem(&w);
            if !x.is_override_redirect() {
                self.queue_sound("window-close");
            }
        }
        if !x.is_override_redirect() {
            let _ = x.set_mapped(false);
        }
        // Ein Menü oder Tipp ohne Tastaturfokus lässt den Fokus, wo er ist. Nur ein X11-Fenster
        // bekommt den X-Eingabefokus zurück, falls das Menü ihn sich selbst genommen hatte.
        if x.is_override_redirect() {
            if let Some(focus) = focus.filter(|f| smithay::utils::IsAlive::alive(f) && x.wl_surface().as_ref() != Some(f)) {
                if let Some(w) = self.window_for_surface(&focus) {
                    if let Some(below) = w.x11_surface() {
                        set_x11_focus(self, below);
                    }
                }
                self.needs_redraw = true;
                return;
            }
        }
        // Fokus an das oberste verbleibende Fenster
        let top = self.space.elements().rev().find(|w| w.x11_surface().is_none_or(|s| !s.is_override_redirect())).cloned();
        if let Some(top) = top {
            self.focus_window(&top, smithay::utils::SERIAL_COUNTER.next_serial());
        }
        self.needs_redraw = true;
    }

    fn destroyed_window(&mut self, _xwm: XwmId, _x: X11Surface) {}

    fn configure_request(
        &mut self,
        _xwm: XwmId,
        x: X11Surface,
        px: Option<i32>,
        py: Option<i32>,
        w: Option<u32>,
        h: Option<u32>,
        _reorder: Option<Reorder>,
    ) {
        // Vollbild bleibt Vollbild. Will ein Spiel darin kleiner sein (z. B. 1920×1080 auf einem
        // 3440×1440-Bildschirm), bekommt es die Größe und sitzt mittig; render.rs zeichnet
        // schwarze Ränder (D-049). Sonst Größe (und vor dem Abbilden auch Lage) zulassen.
        if let Some(win) = window_of(self, &x) {
            let full = self.output_of_window(&win).and_then(|o| self.space.output_geometry(&o)).map(|g| g.size);
            let size = (w.map_or(x.geometry().size.w, |w| w as i32), h.map_or(x.geometry().size.h, |h| h as i32));
            let covers = full.is_some_and(|f| size == (f.w, f.h));
            WindowData::get(&win).wants_screen.set(covers);
            if !crate::decorations::is_fullscreen(&win) && covers && x11_borderless(&x) {
                WindowData::get(&win).fullscreen_auto.set(true);
                self.x11_set_fullscreen(&x, true);
                return;
            }
            if WindowData::get(&win).fullscreen_auto.get() && !covers {
                self.x11_set_fullscreen(&x, false);
            }
            if crate::decorations::is_fullscreen(&win) {
                let out = self.output_of_window(&win).and_then(|o| self.space.output_geometry(&o));
                let geo = match (out, w, h) {
                    (Some(out), Some(w), Some(h)) if (w as i32) <= out.size.w && (h as i32) <= out.size.h => {
                        let size: smithay::utils::Size<i32, Logical> = (w as i32, h as i32).into();
                        Rectangle::new(fullscreen_centered(out, size), size)
                    }
                    (Some(out), _, _) => Rectangle::new(fullscreen_centered(out, x.geometry().size), x.geometry().size),
                    _ => x.geometry(),
                };
                let _ = x.configure(geo);
                self.relocate(&win, geo.loc);
                self.needs_redraw = true;
                return;
            }
            // Maximiert bleibt maximiert: Größer hinge das Fenster unten über den Bildschirm hinaus
            if x.is_maximized() && !x.is_override_redirect() {
                let _ = x.configure(x.geometry());
                return;
            }
        }
        let mut geo = x.geometry();
        if let Some(w) = w {
            geo.size.w = w as i32;
        }
        if let Some(h) = h {
            geo.size.h = h as i32;
        }
        if window_of(self, &x).is_none() {
            if let Some(px) = px {
                geo.loc.x = px;
            }
            if let Some(py) = py {
                geo.loc.y = py;
            }
        } else if let Some(win) = window_of(self, &x).filter(|_| !x.is_override_redirect() && !x.is_maximized()) {
            // Abgebildete Fenster (Electron stellt nach dem Öffnen oft seine alte Größe ein)
            // bleiben im nutzbaren Bereich: nicht unter Leiste und Dock, Titelleiste sichtbar
            if let Some(area) = self.output_of_window(&win).and_then(|o| self.usable_area(&o)) {
                let top = crate::decorations::frame_top(&win);
                let area: Rectangle<i32, Logical> =
                    inset(Rectangle::new((area.loc.x, area.loc.y + top).into(), (area.size.w, (area.size.h - top).max(1)).into()));
                geo.size.w = geo.size.w.clamp(1, area.size.w);
                geo.size.h = geo.size.h.clamp(1, area.size.h);
                geo.loc.x = geo.loc.x.clamp(area.loc.x, area.loc.x + area.size.w - geo.size.w);
                geo.loc.y = geo.loc.y.clamp(area.loc.y, area.loc.y + area.size.h - geo.size.h);
                if geo.loc != x.geometry().loc {
                    self.relocate(&win, geo.loc);
                    self.needs_redraw = true;
                }
            }
        }
        let _ = x.configure(geo);
    }

    fn configure_notify(&mut self, _xwm: XwmId, x: X11Surface, geometry: Rectangle<i32, Logical>, _above: Option<u32>) {
        // Die Lage normaler Fenster bestimmt Nocta. Die Meldung dazu kommt verspätet und schöbe ein
        // Fenster, das inzwischen Vollbild ist, wieder an seinen alten Platz.
        if !x.is_override_redirect() {
            return;
        }
        if let Some(w) = window_of(self, &x) {
            self.relocate(&w, geometry.loc);
            self.needs_redraw = true;
        }
    }

    fn property_notify(&mut self, _xwm: XwmId, x: X11Surface, property: WmWindowProperty) {
        // Den Rahmen legen Spiele oft erst nach dem Maximieren oder nach der neuen Größe ab, etwa wenn
        // DLSS Frame Generation das Bild neu anlegt
        if property != WmWindowProperty::MotifHints || x.is_override_redirect() {
            return;
        }
        let Some(win) = window_of(self, &x) else { return };
        let data = WindowData::get(&win);
        if data.fullscreen.get().is_some() {
            return;
        }
        if x11_borderless(&x) && data.wants_screen.get() {
            data.fullscreen_auto.set(true);
            self.x11_set_fullscreen(&x, true);
        } else if x.is_maximized() {
            // Mit oder ohne Titelleiste: neu in den nutzbaren Bereich einpassen
            self.x11_maximize(&x);
        }
        self.needs_redraw = true;
    }

    fn maximize_request(&mut self, _xwm: XwmId, x: X11Surface) {
        self.x11_maximize(&x);
    }

    fn unmaximize_request(&mut self, _xwm: XwmId, x: X11Surface) {
        self.x11_unmaximize(&x);
    }

    fn fullscreen_request(&mut self, _xwm: XwmId, x: X11Surface) {
        self.x11_set_fullscreen(&x, true);
    }

    fn unfullscreen_request(&mut self, _xwm: XwmId, x: X11Surface) {
        self.x11_set_fullscreen(&x, false);
    }

    fn minimize_request(&mut self, _xwm: XwmId, x: X11Surface) {
        if let Some(w) = window_of(self, &x) {
            self.minimize_window(&w);
        }
    }

    fn resize_request(&mut self, _xwm: XwmId, _x: X11Surface, _button: u32, _edge: ResizeEdge) {
        // Größe ziehen für X11-Fenster ohne Nocta-Rahmen: noch nicht unterstützt (KI-X11-001)
    }

    fn move_request(&mut self, _xwm: XwmId, x: X11Surface, _button: u32) {
        let Some(w) = window_of(self, &x) else { return };
        let Some(pointer) = self.seat.get_pointer() else { return };
        let Some(start) = pointer.grab_start_data() else { return };
        crate::grabs::start_move(self, &pointer, w, start, smithay::utils::SERIAL_COUNTER.next_serial());
    }

    fn allow_selection_access(&mut self, xwm: XwmId, _selection: SelectionTarget) -> bool {
        // Nur das X-Programm mit dem Tastaturfokus darf die Zwischenablage lesen
        let focused = self.seat.get_keyboard().and_then(|k| k.current_focus());
        self.space
            .elements()
            .filter_map(|w| w.x11_surface())
            .any(|s| s.xwm_id() == Some(xwm) && s.wl_surface().is_some() && s.wl_surface() == focused)
    }

    fn send_selection(&mut self, _xwm: XwmId, selection: SelectionTarget, mime_type: String, fd: OwnedFd) {
        let r = match selection {
            SelectionTarget::Clipboard => request_data_device_client_selection(&self.seat, mime_type, fd).map_err(|e| e.to_string()),
            SelectionTarget::Primary => request_primary_client_selection(&self.seat, mime_type, fd).map_err(|e| e.to_string()),
        };
        if let Err(e) = r {
            tracing::debug!("Zwischenablage für X11 nicht lesbar: {e}");
        }
    }

    fn new_selection(&mut self, _xwm: XwmId, selection: SelectionTarget, mime_types: Vec<String>) {
        match selection {
            SelectionTarget::Clipboard => set_data_device_selection(&self.display_handle, &self.seat, mime_types, ()),
            SelectionTarget::Primary => set_primary_selection(&self.display_handle, &self.seat, mime_types, ()),
        }
    }

    fn cleared_selection(&mut self, _xwm: XwmId, selection: SelectionTarget) {
        match selection {
            SelectionTarget::Clipboard => {
                if current_data_device_selection_userdata(&self.seat).is_some() {
                    clear_data_device_selection(&self.display_handle, &self.seat)
                }
            }
            SelectionTarget::Primary => {
                if current_primary_selection_userdata(&self.seat).is_some() {
                    clear_primary_selection(&self.display_handle, &self.seat)
                }
            }
        }
    }
}
