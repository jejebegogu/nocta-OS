//! Ziehen und Ablegen zwischen Programmen (wl_data_device, D-138).
//!
//! Smithay 0.7 kann nur Wayland → Wayland und bricht über X11-Fenstern ab; das Zugbild zeichnet
//! es nicht. Deshalb führt Nocta das Ziehen selbst: Quelle ist ein Wayland-Programm (`wl_data_source`)
//! oder ein X11-Programm (xdnd.rs), Ziel eine Wayland-Fläche oder ein X11-Fenster. Die Zwischenablage
//! bleibt bei Smithay.
//!
//! Wayland-Quelle: `DragGrab` hält den Zeiger, keine App sieht ihn. X11-Quelle: Das Programm behält
//! seinen Zeiger (es zieht nach X11-Art selbst), Nocta stellt ihm über Wayland-Flächen ein
//! unsichtbares X-Fenster in den Weg und reicht weiter.

use crate::state::Nocta;
use crate::xdnd::{XSource, XTarget};
use smithay::input::pointer::{
    AxisFrame, ButtonEvent, Focus, GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent, GesturePinchEndEvent,
    GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent, GestureSwipeUpdateEvent, GrabStartData, MotionEvent,
    PointerGrab, PointerInnerHandle, RelativeMotionEvent,
};
use smithay::input::Seat;
use smithay::reexports::wayland_server::backend::protocol::Message;
use smithay::reexports::wayland_server::backend::{ClientId, Handle, ObjectData, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_data_device_manager::DndAction;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::protocol::{
    wl_data_device::{self, WlDataDevice},
    wl_data_offer::{self, WlDataOffer},
    wl_data_source::{self, WlDataSource},
};
use smithay::reexports::wayland_server::{Client, DataInit, Dispatch, DisplayHandle, Resource};
use smithay::utils::{IsAlive, Logical, Point, Serial, SERIAL_COUNTER};
use smithay::wayland::compositor::{give_role, with_states, SurfaceAttributes};
use smithay::wayland::selection::data_device::{with_source_metadata, DataDeviceState, DataDeviceUserData, DND_ICON_ROLE};
use std::os::fd::{AsFd, OwnedFd};
use std::sync::{Arc, Mutex};

/// Woher die gezogenen Daten kommen
#[derive(Debug, Clone)]
pub enum Source {
    Wayland(WlDataSource),
    /// Ohne `wl_data_source`: nur für Flächen des Programms selbst (es kennt die Daten schon)
    Local,
    X11(Arc<XSource>),
}

impl Source {
    fn mimes(&self) -> Vec<String> {
        match self {
            Source::Wayland(s) => with_source_metadata(s, |m| m.mime_types.clone()).unwrap_or_default(),
            Source::Local => Vec::new(),
            Source::X11(x) => x.mimes(),
        }
    }

    fn actions(&self) -> DndAction {
        match self {
            // Quellen vor Version 3 kennen keine Aktionen, sie kopieren
            Source::Wayland(s) if s.version() < 3 => DndAction::Copy,
            Source::Wayland(s) => with_source_metadata(s, |m| m.dnd_action).unwrap_or(DndAction::empty()),
            Source::Local => DndAction::empty(),
            Source::X11(x) => x.action(),
        }
    }

    pub fn alive(&self) -> bool {
        match self {
            Source::Wayland(s) => s.alive(),
            _ => true,
        }
    }

    pub fn target(&self, mime: Option<String>) {
        if let Source::Wayland(s) = self {
            s.target(mime);
        }
    }

    pub fn action_chosen(&self, a: DndAction) {
        if let Source::Wayland(s) = self {
            if s.version() >= wl_data_source::EVT_ACTION_SINCE {
                s.action(a);
            }
        }
    }

    pub fn drop_performed(&self) {
        if let Source::Wayland(s) = self {
            if s.version() >= wl_data_source::EVT_DND_DROP_PERFORMED_SINCE {
                s.dnd_drop_performed();
            }
        }
    }

    pub fn finished(&self) {
        if let Source::Wayland(s) = self {
            if s.version() >= wl_data_source::EVT_DND_FINISHED_SINCE {
                s.dnd_finished();
            }
        }
    }

    pub fn cancelled(&self) {
        if let Source::Wayland(s) = self {
            s.cancelled();
        }
    }
}

/// Zustand eines Angebots an ein Wayland-Programm (`wl_data_offer`)
#[derive(Debug, Default)]
pub struct OfferState {
    /// Das Ziel nimmt eine der Arten an
    accepted: bool,
    /// Vom Ziel gewünschte Aktionen (leer: noch nichts gesagt)
    wanted: Option<(DndAction, DndAction)>,
    chosen: Option<DndAction>,
    /// Noch lesbar (Zeiger darüber oder abgelegt)
    active: bool,
    dropped: bool,
    finished: bool,
}

impl OfferState {
    /// Würde ein Loslassen jetzt etwas ablegen?
    fn would_drop(&self) -> bool {
        self.active && self.accepted && self.chosen.is_some_and(|a| !a.is_empty())
    }
}

struct Offer {
    source: Source,
    state: Arc<Mutex<OfferState>>,
}

impl ObjectData<Nocta> for Offer {
    fn request(
        self: Arc<Self>,
        dh: &Handle,
        state: &mut Nocta,
        _client: ClientId,
        msg: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Nocta>>> {
        let dh = DisplayHandle::from(dh.clone());
        if let Ok((offer, req)) = WlDataOffer::parse_request(&dh, msg) {
            self.handle(state, &offer, req);
        }
        None
    }

    fn destroyed(self: Arc<Self>, _: &Handle, state: &mut Nocta, _: ClientId, id: ObjectId) {
        // Abgelegt, aber nie bestätigt: Programme vor Version 3 kennen `finish` nicht, bei ihnen
        // heißt Wegwerfen „fertig“. Sonst (auch bei Absturz des Ziels) ist das Ablegen gescheitert.
        let (open, legacy) = {
            let mut s = self.state.lock().unwrap();
            let open = s.dropped && !s.finished;
            s.finished |= open;
            s.active = false;
            (open, s.wanted.is_none())
        };
        if open {
            tracing::debug!("Angebot {id} ohne finish beendet");
            match &self.source {
                Source::X11(x) => state.xdnd_finished(x, legacy),
                s if legacy => s.finished(),
                s => s.cancelled(),
            }
        }
    }
}

impl Offer {
    fn handle(&self, state: &mut Nocta, offer: &WlDataOffer, req: wl_data_offer::Request) {
        use wl_data_offer::Request;
        match req {
            Request::Accept { mime_type, .. } => {
                let known = mime_type.filter(|m| self.source.mimes().contains(m));
                {
                    let mut s = self.state.lock().unwrap();
                    if !s.active || s.dropped {
                        return;
                    }
                    s.accepted = known.is_some();
                }
                self.source.target(known);
                state.dnd_state_changed();
            }
            Request::Receive { mime_type, fd } => {
                if !self.state.lock().unwrap().active || !self.source.mimes().contains(&mime_type) {
                    return;
                }
                match &self.source {
                    Source::Wayland(s) if s.alive() => s.send(mime_type, fd.as_fd()),
                    Source::X11(x) => state.xdnd_receive(x, &mime_type, fd),
                    _ => {}
                }
            }
            Request::SetActions { dnd_actions, preferred_action } => {
                let all = dnd_actions.into_result().unwrap_or(DndAction::empty());
                let pref = preferred_action.into_result().unwrap_or(DndAction::empty());
                if pref.bits().count_ones() > 1 {
                    offer.post_error(wl_data_offer::Error::InvalidAction, "preferred_action: genau eine Aktion erlaubt");
                    return;
                }
                self.state.lock().unwrap().wanted = Some((all, pref));
                state.dnd_choose(&self.source, &self.state, std::slice::from_ref(offer));
                state.dnd_state_changed();
            }
            Request::Finish => {
                {
                    let mut s = self.state.lock().unwrap();
                    if !s.dropped || s.finished || !s.accepted || s.chosen.is_none_or(|a| a.is_empty()) {
                        offer.post_error(wl_data_offer::Error::InvalidFinish, "finish ohne angenommenes Ablegen");
                        return;
                    }
                    s.finished = true;
                    s.active = false;
                }
                match &self.source {
                    Source::X11(x) => state.xdnd_finished(x, true),
                    s => s.finished(),
                }
            }
            // Destroy: Rest in `destroyed`
            _ => {}
        }
    }
}

/// Eine Aktion aus den gemeinsamen wählen: erst Umschalt/Strg, dann der Wunsch des Ziels.
fn choose_action(source: DndAction, wanted: DndAction, preferred: DndAction, shift: bool, ctrl: bool) -> DndAction {
    let both = source & wanted;
    let forced = match (shift, ctrl) {
        (true, false) => DndAction::Move,
        (false, true) => DndAction::Copy,
        _ => DndAction::empty(),
    };
    [forced, preferred, DndAction::Copy, DndAction::Move, DndAction::Ask]
        .into_iter()
        .find(|a| !a.is_empty() && both.contains(*a))
        .unwrap_or(DndAction::empty())
}

/// Ziel unter dem Zeiger
pub enum Target {
    None,
    Wayland { surface: WlSurface, devices: Vec<WlDataDevice>, offers: Vec<WlDataOffer>, state: Arc<Mutex<OfferState>> },
    X11(XTarget),
}

pub struct Drag {
    pub source: Source,
    /// Fläche, von der gezogen wird (nur Wayland-Quellen)
    origin: Option<WlSurface>,
    icon: Option<WlSurface>,
    icon_offset: Point<i32, Logical>,
    pub target: Target,
}

#[derive(Default)]
pub struct Dnd {
    pub drag: Option<Drag>,
    pub x: Option<std::rc::Rc<crate::xdnd::XConn>>,
    pub xs: crate::xdnd::XState,
}

impl Dnd {
    /// Zieht gerade ein X11-Programm?
    pub fn from_x11(&self) -> bool {
        matches!(self.drag, Some(Drag { source: Source::X11(_), .. }))
    }

    /// Zugbild am Zeiger mit seinem Versatz
    pub fn icon(&self) -> Option<(&WlSurface, Point<i32, Logical>)> {
        let d = self.drag.as_ref()?;
        d.icon.as_ref().filter(|i| i.alive() && d.source.alive()).map(|i| (i, d.icon_offset))
    }
}

impl Drag {
    pub fn from_x11(x: Arc<XSource>) -> Drag {
        Drag { source: Source::X11(x), origin: None, icon: None, icon_offset: Default::default(), target: Target::None }
    }

    /// Würde ein Loslassen gerade etwas ablegen?
    pub fn accepted(&self) -> bool {
        match &self.target {
            Target::None => false,
            // Eigene Fläche ohne Quelle: Das Programm zeigt selbst, was geht
            Target::Wayland { state, .. } => matches!(self.source, Source::Local) || state.lock().unwrap().would_drop(),
            Target::X11(t) => t.accepted,
        }
    }
}

impl Nocta {
    fn data_devices(&self, client: &Client) -> Vec<WlDataDevice> {
        let mut ids = Vec::new();
        let _ = self.display_handle.backend_handle().with_all_objects_for(client.id(), |id| {
            if id.interface().name == WlDataDevice::interface().name {
                ids.push(id);
            }
        });
        ids.into_iter().filter_map(|id| WlDataDevice::from_id(&self.display_handle, id).ok()).collect()
    }

    /// Aktion neu aushandeln (Ziel hat sich geäußert oder Strg/Umschalt gewechselt)
    fn dnd_choose(&mut self, source: &Source, st: &Arc<Mutex<OfferState>>, offers: &[WlDataOffer]) {
        let mods = self.seat.get_keyboard().map(|k| k.modifier_state()).unwrap_or_default();
        let action = {
            let mut s = st.lock().unwrap();
            let Some((all, pref)) = s.wanted.filter(|_| !s.dropped) else { return };
            let a = choose_action(source.actions(), all, pref, mods.shift, mods.ctrl);
            if s.chosen == Some(a) {
                return;
            }
            s.chosen = Some(a);
            a
        };
        for o in offers.iter().filter(|o| o.version() >= wl_data_offer::EVT_ACTION_SINCE) {
            o.action(action);
        }
        source.action_chosen(action);
    }

    /// Annahme oder Aktion hat sich geändert: Zeigerform und X11-Quelle nachführen
    pub fn dnd_state_changed(&mut self) {
        let Some(d) = &self.dnd.drag else { return };
        let ok = d.accepted();
        if let Source::X11(x) = &d.source {
            let x = x.clone();
            self.xdnd_send_status(&x, ok);
            return;
        }
        let shape = if ok || matches!(d.target, Target::None) { crate::cursor::Shape::Arrow } else { crate::cursor::Shape::NotAllowed };
        if self.cursor_override != Some(shape) {
            self.cursor_override = Some(shape);
            self.needs_redraw = true;
        }
    }

    /// Ziel unter dem Zeiger nachführen
    pub fn dnd_motion(&mut self, focus: Option<(WlSurface, Point<f64, Logical>)>, pos: Point<f64, Logical>, time: u32) {
        let Some(mut d) = self.dnd.drag.take() else { return };
        self.needs_redraw = true;
        if !d.source.alive() {
            // Quelle hat aufgegeben (Escape, Programm beendet)
            self.dnd_leave(&mut d);
            self.dnd.drag = Some(d);
            self.dnd_state_changed();
            return;
        }
        // Ohne Quelle dürfen nur Flächen desselben Programms das Ziel sein
        let focus = focus.filter(|(s, _)| match (&d.source, &d.origin) {
            (Source::Local, Some(o)) => o.id().same_client_as(&s.id()),
            _ => true,
        });
        let same = match (&d.target, &focus) {
            (Target::Wayland { surface, .. }, Some((s, _))) => surface == s,
            (Target::X11(t), Some((s, _))) => &t.surface == s,
            _ => false,
        };
        if !same {
            self.dnd_leave(&mut d);
            if let Some((surface, origin)) = &focus {
                d.target = self.dnd_enter(&d, surface, pos - *origin);
            }
        }
        match (&mut d.target, &focus) {
            (Target::Wayland { devices, offers, state, .. }, Some((_, origin))) => {
                let p = pos - *origin;
                if same {
                    for dev in devices.iter() {
                        dev.motion(time, p.x, p.y);
                    }
                }
                let (offers, state) = (offers.clone(), state.clone());
                self.dnd_choose(&d.source, &state, &offers);
            }
            (Target::X11(t), Some(_)) => self.xdnd_position(t, &d.source, pos, time),
            _ => {}
        }
        self.dnd.drag = Some(d);
        self.dnd_state_changed();
    }

    fn dnd_enter(&mut self, d: &Drag, surface: &WlSurface, p: Point<f64, Logical>) -> Target {
        if let Some(x) = self.window_for_surface(surface).and_then(|w| w.x11_surface().cloned()) {
            // X11 → X11 erledigen die Programme unter sich
            return match d.source {
                Source::Wayland(_) => self.xdnd_enter(&d.source.mimes(), surface, &x).map_or(Target::None, Target::X11),
                _ => Target::None,
            };
        }
        let Some(client) = surface.client() else { return Target::None };
        let devices = self.data_devices(&client);
        let state = Arc::new(Mutex::new(OfferState { active: true, ..Default::default() }));
        let serial = SERIAL_COUNTER.next_serial();
        let mut offers = Vec::new();
        for dev in &devices {
            if matches!(d.source, Source::Local) {
                dev.enter(serial.into(), surface, p.x, p.y, None);
                continue;
            }
            let data = Arc::new(Offer { source: d.source.clone(), state: state.clone() });
            let handle = self.display_handle.backend_handle();
            let Ok(id) = handle.create_object::<Nocta>(client.id(), WlDataOffer::interface(), dev.version(), data) else { continue };
            let Ok(offer) = WlDataOffer::from_id(&self.display_handle, id) else { continue };
            dev.data_offer(&offer);
            for m in d.source.mimes() {
                offer.offer(m);
            }
            if offer.version() >= wl_data_offer::EVT_SOURCE_ACTIONS_SINCE {
                offer.source_actions(d.source.actions());
            } else {
                // Ohne Aktionen (Version 1 und 2) heißt Annehmen Kopieren
                state.lock().unwrap().chosen = Some(DndAction::Copy);
            }
            dev.enter(serial.into(), surface, p.x, p.y, Some(&offer));
            offers.push(offer);
        }
        Target::Wayland { surface: surface.clone(), devices, offers, state }
    }

    fn dnd_leave(&mut self, d: &mut Drag) {
        match std::mem::replace(&mut d.target, Target::None) {
            Target::None => return,
            Target::Wayland { devices, state, .. } => {
                {
                    let mut s = state.lock().unwrap();
                    s.active = s.dropped;
                }
                for dev in devices.iter().filter(|d| d.is_alive()) {
                    dev.leave();
                }
            }
            Target::X11(t) => self.xdnd_leave(&t),
        }
        d.source.target(None);
    }

    /// Losgelassen: ablegen, wenn das Ziel will, sonst abbrechen. `true`, wenn abgelegt wurde.
    pub fn dnd_drop(&mut self, cancel: bool) -> bool {
        let Some(mut d) = self.dnd.drag.take() else { return false };
        self.cursor_override = None;
        self.needs_redraw = true;
        let source = d.source.clone();
        if cancel || !source.alive() {
            self.dnd_leave(&mut d);
            source.cancelled();
            return false;
        }
        match std::mem::replace(&mut d.target, Target::None) {
            Target::X11(t) => {
                // Über Annahme entscheidet die letzte Antwort des Ziels; sie kann noch unterwegs sein
                self.xdnd_drop(t, source);
                return true;
            }
            Target::Wayland { surface, devices, offers, state } => {
                let ok = matches!(source, Source::Local) || state.lock().unwrap().would_drop();
                if ok {
                    state.lock().unwrap().dropped = true;
                    for dev in &devices {
                        dev.drop();
                    }
                    source.drop_performed();
                }
                d.target = Target::Wayland { surface, devices, offers, state };
                self.dnd_leave_after(&mut d, ok);
                if !ok {
                    source.cancelled();
                }
                return ok;
            }
            Target::None => {}
        }
        source.cancelled();
        false
    }

    /// `leave` nach dem Ablegen, ohne der Quelle noch „kein Ziel“ zu melden
    fn dnd_leave_after(&mut self, d: &mut Drag, dropped: bool) {
        if !dropped {
            self.dnd_leave(d);
        } else if let Target::Wayland { devices, .. } = std::mem::replace(&mut d.target, Target::None) {
            for dev in devices.iter().filter(|d| d.is_alive()) {
                dev.leave();
            }
        }
    }

    /// Escape: laufendes Ziehen einer Wayland-App abbrechen
    pub fn dnd_cancel(&mut self) {
        if self.dnd.drag.is_some() && !self.dnd.from_x11() {
            self.dnd_drop(true);
        }
    }

    /// Zugbild hat einen neuen Puffer: Versatz (Greifpunkt) mitnehmen
    pub fn dnd_icon_commit(&mut self, surface: &WlSurface) {
        let Some(d) = self.dnd.drag.as_mut().filter(|d| d.icon.as_ref() == Some(surface)) else { return };
        if let Some(delta) = with_states(surface, |s| s.cached_state.get::<SurfaceAttributes>().current().buffer_delta.take()) {
            d.icon_offset += delta;
        }
    }

    fn start_drag(
        &mut self,
        device: &WlDataDevice,
        source: Option<WlDataSource>,
        origin: WlSurface,
        icon: Option<WlSurface>,
        serial: Serial,
    ) {
        let Some(mut pointer) = self.seat.get_pointer() else { return };
        // Finger in einer App mit eigenem Touch: als Ziehen mit dem Zeiger weiterführen
        let start = if let Some((p, start)) = self.touch_to_drag(&origin, serial) {
            pointer = p;
            start
        } else {
            let start = pointer.grab_start_data().filter(|_| pointer.has_grab(serial));
            let Some(start) = start.filter(|s| s.focus.as_ref().is_some_and(|(f, _)| f.id().same_client_as(&device.id()))) else {
                tracing::debug!("Ziehen ohne gedrückte Maustaste abgelehnt");
                if let Some(s) = source {
                    s.cancelled();
                }
                return;
            };
            start
        };
        if let Some(icon) = &icon {
            if give_role(icon, DND_ICON_ROLE).is_err() {
                device.post_error(wl_data_device::Error::Role, "Zugbild hat schon eine andere Rolle");
                return;
            }
            crate::display::announce(icon, self.scale_for_surface(&origin));
        }
        self.dnd_drop(true);
        self.dnd.drag = Some(Drag {
            source: source.map_or(Source::Local, Source::Wayland),
            origin: Some(origin),
            icon,
            icon_offset: Default::default(),
            target: Target::None,
        });
        pointer.set_grab(self, DragGrab { start }, serial, Focus::Clear);
        // Gleich das Ziel unter dem Zeiger bestimmen, nicht erst bei der nächsten Bewegung
        let (pos, time) = (self.pointer_location, self.start_time.elapsed().as_millis() as u32);
        let under = self.surface_under(pos);
        self.dnd_motion(under, pos, time);
    }
}

/// Zeiger-Grab, solange eine Wayland-App zieht
struct DragGrab {
    start: GrabStartData<Nocta>,
}

impl PointerGrab<Nocta> for DragGrab {
    fn motion(
        &mut self,
        data: &mut Nocta,
        handle: &mut PointerInnerHandle<'_, Nocta>,
        focus: Option<(WlSurface, Point<f64, Logical>)>,
        event: &MotionEvent,
    ) {
        handle.motion(data, None, event);
        data.dnd_motion(focus, event.location, event.time);
    }
    fn relative_motion(
        &mut self,
        data: &mut Nocta,
        handle: &mut PointerInnerHandle<'_, Nocta>,
        _focus: Option<(WlSurface, Point<f64, Logical>)>,
        event: &RelativeMotionEvent,
    ) {
        handle.relative_motion(data, None, event);
    }
    fn button(&mut self, data: &mut Nocta, handle: &mut PointerInnerHandle<'_, Nocta>, event: &ButtonEvent) {
        if !handle.current_pressed().contains(&self.start.button) {
            data.dnd_drop(false);
            handle.unset_grab(self, data, event.serial, event.time, true);
        }
    }
    fn axis(&mut self, data: &mut Nocta, handle: &mut PointerInnerHandle<'_, Nocta>, details: AxisFrame) {
        handle.axis(data, details)
    }
    fn frame(&mut self, data: &mut Nocta, handle: &mut PointerInnerHandle<'_, Nocta>) {
        handle.frame(data);
    }
    fn gesture_swipe_begin(&mut self, d: &mut Nocta, h: &mut PointerInnerHandle<'_, Nocta>, e: &GestureSwipeBeginEvent) {
        h.gesture_swipe_begin(d, e)
    }
    fn gesture_swipe_update(&mut self, d: &mut Nocta, h: &mut PointerInnerHandle<'_, Nocta>, e: &GestureSwipeUpdateEvent) {
        h.gesture_swipe_update(d, e)
    }
    fn gesture_swipe_end(&mut self, d: &mut Nocta, h: &mut PointerInnerHandle<'_, Nocta>, e: &GestureSwipeEndEvent) {
        h.gesture_swipe_end(d, e)
    }
    fn gesture_pinch_begin(&mut self, d: &mut Nocta, h: &mut PointerInnerHandle<'_, Nocta>, e: &GesturePinchBeginEvent) {
        h.gesture_pinch_begin(d, e)
    }
    fn gesture_pinch_update(&mut self, d: &mut Nocta, h: &mut PointerInnerHandle<'_, Nocta>, e: &GesturePinchUpdateEvent) {
        h.gesture_pinch_update(d, e)
    }
    fn gesture_pinch_end(&mut self, d: &mut Nocta, h: &mut PointerInnerHandle<'_, Nocta>, e: &GesturePinchEndEvent) {
        h.gesture_pinch_end(d, e)
    }
    fn gesture_hold_begin(&mut self, d: &mut Nocta, h: &mut PointerInnerHandle<'_, Nocta>, e: &GestureHoldBeginEvent) {
        h.gesture_hold_begin(d, e)
    }
    fn gesture_hold_end(&mut self, d: &mut Nocta, h: &mut PointerInnerHandle<'_, Nocta>, e: &GestureHoldEndEvent) {
        h.gesture_hold_end(d, e)
    }
    fn start_data(&self) -> &GrabStartData<Nocta> {
        &self.start
    }
    fn unset(&mut self, data: &mut Nocta) {
        // Von außen beendet (z. B. Bildschirmsperre); nach einem Ablegen ist hier nichts mehr offen
        data.dnd_drop(true);
    }
}

// Wie `delegate_data_device!`, nur `start_drag` geht an Nocta statt an Smithay
use smithay::reexports::wayland_server::protocol::wl_data_device_manager::WlDataDeviceManager;
use smithay::reexports::wayland_server::{delegate_dispatch, delegate_global_dispatch};
use smithay::wayland::selection::data_device::DataSourceUserData;
delegate_global_dispatch!(Nocta: [WlDataDeviceManager: ()] => DataDeviceState);
delegate_dispatch!(Nocta: [WlDataDeviceManager: ()] => DataDeviceState);
delegate_dispatch!(Nocta: [WlDataSource: DataSourceUserData] => DataDeviceState);

impl Dispatch<WlDataDevice, DataDeviceUserData> for Nocta {
    fn request(
        state: &mut Self,
        client: &Client,
        device: &WlDataDevice,
        request: wl_data_device::Request,
        data: &DataDeviceUserData,
        dh: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        if let wl_data_device::Request::StartDrag { source, origin, icon, serial } = request {
            state.start_drag(device, source, origin, icon, serial.into());
            return;
        }
        <DataDeviceState as Dispatch<WlDataDevice, DataDeviceUserData, Nocta>>::request(state, client, device, request, data, dh, init)
    }

    fn destroyed(state: &mut Self, id: ClientId, device: &WlDataDevice, data: &DataDeviceUserData) {
        <DataDeviceState as Dispatch<WlDataDevice, DataDeviceUserData, Nocta>>::destroyed(state, id, device, data)
    }
}

// Von Smithays Schnittstelle verlangt, hier ohne Aufgabe (Nocta zieht selbst)
impl smithay::wayland::selection::data_device::ClientDndGrabHandler for Nocta {
    fn started(&mut self, _: Option<WlDataSource>, _: Option<WlSurface>, _: Seat<Self>) {}
}
impl smithay::wayland::selection::data_device::ServerDndGrabHandler for Nocta {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_beat_the_wish_of_the_target() {
        let all = DndAction::Copy | DndAction::Move;
        let (copy, mv) = (DndAction::Copy, DndAction::Move);
        assert_eq!(choose_action(all, all, mv, false, false), mv);
        assert_eq!(choose_action(all, all, mv, false, true), copy);
        assert_eq!(choose_action(all, all, copy, true, false), mv);
        // Was die Quelle nicht anbietet, gibt es auch mit Umschalt nicht
        assert_eq!(choose_action(copy, all, mv, true, false), copy);
        assert_eq!(choose_action(copy, mv, mv, false, false), DndAction::empty());
    }
}
