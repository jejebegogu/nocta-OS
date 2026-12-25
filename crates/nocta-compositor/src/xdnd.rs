//! Ziehen und Ablegen mit X11-Programmen (XDND, https://www.freedesktop.org/wiki/Specifications/XDND/).
//!
//! Eigene X-Verbindung neben der des Fenstermanagers. Zwei Rollen:
//! - Wayland → X11: `own` besitzt `XdndSelection` und spricht das Fenster unter dem Zeiger an;
//!   verlangt es Daten, liefert sie die Wayland-Quelle über eine Pipe.
//! - X11 → Wayland: Übernimmt ein X-Programm mit gedrückter Maustaste `XdndSelection`, zieht es.
//!   Solange der Zeiger nicht über einem X-Fenster steht, liegt das unsichtbare Fenster `proxy`
//!   über allen X-Fenstern und nimmt seine Nachrichten entgegen; dnd.rs spricht mit dem Wayland-Ziel.

use crate::dnd::{Drag, Source};
use crate::state::Nocta;
use smithay::reexports::calloop::channel::{channel, Event as ChannelEvent, Sender};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{Interest, Mode, PostAction};
use smithay::reexports::wayland_server::protocol::wl_data_device_manager::DndAction;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::x11rb::connection::Connection;
use smithay::reexports::x11rb::errors::ReplyOrIdError;
use smithay::reexports::x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use smithay::reexports::x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, EventMask,
    PropMode, Property, SelectionNotifyEvent, SelectionRequestEvent, StackMode, Window as XWindow, WindowClass, SELECTION_NOTIFY_EVENT,
};
use smithay::reexports::x11rb::protocol::Event;
use smithay::reexports::x11rb::rust_connection::RustConnection;
use smithay::reexports::x11rb::wrapper::ConnectionExt as _;
use smithay::reexports::x11rb::{CURRENT_TIME, NONE};
use smithay::utils::{Logical, Point};
use smithay::xwayland::X11Surface;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Größere Daten gehen stückweise (INCR), damit eine einzelne X-Anfrage klein bleibt
const CHUNK: usize = 256 * 1024;
const VERSION: u32 = 5;
/// So lange darf ein X-Ziel nach dem Ablegen lesen, bevor die Quelle freigegeben wird
const FINISH_TIMEOUT: Duration = Duration::from_secs(60);
/// So lange darf ein X-Programm nach dem Loslassen brauchen, um „abgelegt“ zu melden
const RELEASE_TIMEOUT: Duration = Duration::from_secs(3);

smithay::reexports::x11rb::atom_manager! {
    Atoms: AtomsCookie {
        XdndAware, XdndSelection, XdndEnter, XdndPosition, XdndStatus, XdndLeave, XdndDrop, XdndFinished, XdndTypeList,
        XdndActionCopy, XdndActionMove, XdndActionAsk,
        TARGETS, INCR, UTF8_STRING, STRING,
    }
}

pub struct XConn {
    conn: RustConnection,
    atoms: Atoms,
    /// Besitzt die Auswahl beim Ziehen aus Wayland und empfängt Daten beim Ziehen aus X11
    own: XWindow,
    proxy: XWindow,
    ready: Sender<(u64, Vec<u8>)>,
}

/// Ziehendes X-Programm
#[derive(Debug)]
pub struct XSource {
    window: XWindow,
    info: Mutex<XSourceInfo>,
}

#[derive(Debug, Default)]
struct XSourceInfo {
    types: Vec<(Atom, String)>,
    action: Option<DndAction>,
    time: u32,
}

impl XSource {
    pub fn mimes(&self) -> Vec<String> {
        self.info.lock().unwrap().types.iter().map(|(_, m)| m.clone()).collect()
    }
    pub fn action(&self) -> DndAction {
        self.info.lock().unwrap().action.unwrap_or(DndAction::Copy)
    }
}

/// X-Fenster unter dem Zeiger, über dem eine Wayland-App zieht
pub struct XTarget {
    pub surface: WlSurface,
    x: X11Surface,
    window: XWindow,
    pub accepted: bool,
    /// Auf die letzte Position steht die Antwort noch aus; `next` wartet so lange
    waiting: bool,
    next: Option<(Point<f64, Logical>, u32)>,
    time: u32,
}

struct Incoming {
    property: Atom,
    out: std::sync::mpsc::Sender<Vec<u8>>,
    incr: bool,
}

struct Outgoing {
    id: u64,
    request: SelectionRequestEvent,
    data: Vec<u8>,
    sent: usize,
}

#[derive(Default)]
pub struct XState {
    counter: u64,
    /// Wayland → X11: angebotene Arten und ihre Quelle, auch nach dem Ablegen noch
    offered: Vec<(Atom, String)>,
    source: Option<Source>,
    /// Abgelegt, Ziel liest noch (oder hat die letzte Position noch nicht beantwortet)
    dropped: Option<(u64, XTarget, Source, bool)>,
    outgoing: Vec<Outgoing>,
    incoming: Vec<Incoming>,
    /// X11 → Wayland: Ersatzfenster sichtbar, Programm hat es angesprochen, letzte Antwort
    proxy_mapped: bool,
    ready: bool,
    status: Option<bool>,
}

/// Verbindung aufbauen, sobald Xwayland läuft
pub fn init(state: &mut Nocta) {
    let Some(d) = state.xdisplay else { return };
    match connect(state, d) {
        Ok(x) => state.dnd.x = Some(Rc::new(x)),
        Err(e) => tracing::warn!("Ziehen und Ablegen mit X11-Programmen nicht verfügbar: {e}"),
    }
}

fn connect(state: &mut Nocta, display: u32) -> Result<XConn, Box<dyn std::error::Error>> {
    let (conn, screen) = RustConnection::connect(Some(&format!(":{display}")))?;
    let atoms = Atoms::new(&conn)?.reply()?;
    let root = conn.setup().roots[screen].root;
    conn.xfixes_query_version(5, 0)?.reply()?;
    let (own, proxy) = create_windows(&conn, root, &atoms)?;
    conn.xfixes_select_selection_input(own, atoms.XdndSelection, SelectionEventMask::SET_SELECTION_OWNER)?;
    conn.flush()?;

    let fd = conn.stream().as_fd().try_clone_to_owned()?;
    state.loop_handle.insert_source(Generic::new(fd, Interest::READ, Mode::Level), |_, _, state: &mut Nocta| {
        if !state.xdnd_pump() {
            tracing::warn!("X-Verbindung für Ziehen und Ablegen beendet");
            state.dnd.x = None;
            return Ok(PostAction::Remove);
        }
        Ok(PostAction::Continue)
    })?;
    let (ready, rx) = channel();
    state.loop_handle.insert_source(rx, |ev, _, state: &mut Nocta| {
        if let ChannelEvent::Msg((id, data)) = ev {
            state.xdnd_data_ready(id, data);
        }
    })?;
    Ok(XConn { conn, atoms, own, proxy, ready })
}

fn create_windows(conn: &RustConnection, root: XWindow, atoms: &Atoms) -> Result<(XWindow, XWindow), ReplyOrIdError> {
    let own = conn.generate_id()?;
    let aux = CreateWindowAux::new().override_redirect(1).event_mask(EventMask::PROPERTY_CHANGE);
    conn.create_window(0, own, root, -10, -10, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &aux)?;
    let proxy = conn.generate_id()?;
    let aux = CreateWindowAux::new().override_redirect(1);
    conn.create_window(0, proxy, root, 0, 0, i16::MAX as u16, i16::MAX as u16, 0, WindowClass::INPUT_ONLY, 0, &aux)?;
    conn.change_property32(PropMode::REPLACE, proxy, atoms.XdndAware, AtomEnum::ATOM, &[VERSION])?;
    Ok((own, proxy))
}

impl XConn {
    /// Nachricht an ein XDND-Fenster. Fehler (Fenster gerade weg) sind harmlos, die Verbindung
    /// selbst überwacht `xdnd_pump`.
    fn send(&self, to: XWindow, kind: Atom, data: [u32; 5]) {
        let _ = self.conn.send_event(false, to, EventMask::NO_EVENT, ClientMessageEvent::new(32, to, kind, data));
        let _ = self.conn.flush();
    }

    fn action_atom(&self, a: DndAction) -> Atom {
        match a {
            DndAction::Move => self.atoms.XdndActionMove,
            DndAction::Ask => self.atoms.XdndActionAsk,
            _ => self.atoms.XdndActionCopy,
        }
    }

    fn atoms_property(&self, w: XWindow, p: Atom) -> Vec<Atom> {
        let reply = self.conn.get_property(false, w, p, AtomEnum::ANY, 0, 1024).ok().and_then(|c| c.reply().ok());
        reply.and_then(|r| r.value32().map(|v| v.collect())).unwrap_or_default()
    }

    /// X-Datenarten als MIME-Namen; alte X-Textarten werden zu text/plain
    fn mime_types(&self, atoms: &[Atom]) -> Vec<(Atom, String)> {
        let cookies: Vec<_> = atoms.iter().filter(|a| **a != NONE).map(|a| (*a, self.conn.get_atom_name(*a))).collect();
        let mut out: Vec<(Atom, String)> = Vec::new();
        for (a, c) in cookies {
            let Some(name) = c.ok().and_then(|c| c.reply().ok()).and_then(|r| String::from_utf8(r.name).ok()) else { continue };
            if name.contains('/') && !out.iter().any(|(_, m)| *m == name) {
                out.push((a, name));
            }
        }
        for (atom, mime) in [(self.atoms.UTF8_STRING, "text/plain;charset=utf-8"), (self.atoms.STRING, "text/plain")] {
            if atoms.contains(&atom) && !out.iter().any(|(_, m)| m == mime) {
                out.push((atom, mime.into()));
            }
        }
        out
    }

    fn map_proxy(&self, on: bool) {
        if on {
            let _ = self.conn.configure_window(self.proxy, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
            let _ = self.conn.map_window(self.proxy);
        } else {
            let _ = self.conn.unmap_window(self.proxy);
        }
        let _ = self.conn.flush();
    }

    fn notify(&self, r: &SelectionRequestEvent, property: Atom) {
        let ev = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: r.time,
            requestor: r.requestor,
            selection: r.selection,
            target: r.target,
            property,
        };
        let _ = self.conn.send_event(false, r.requestor, EventMask::NO_EVENT, ev);
        let _ = self.conn.flush();
    }
}

impl Nocta {
    /// Gehört das X-Fenster zur XDND-Brücke? (Der Fenstermanager darf es nicht anfassen.)
    pub fn is_xdnd_window(&self, id: u32) -> bool {
        self.dnd.x.as_ref().is_some_and(|x| x.proxy == id || x.own == id)
    }

    fn is_x11_surface(&self, s: &WlSurface) -> bool {
        self.window_for_surface(s).is_some_and(|w| w.x11_surface().is_some())
    }

    /// Alle anstehenden X-Ereignisse abarbeiten; `false`, wenn die Verbindung weg ist.
    fn xdnd_pump(&mut self) -> bool {
        let Some(x) = self.dnd.x.clone() else { return false };
        loop {
            match x.conn.poll_for_event() {
                Ok(Some(ev)) => self.xdnd_event(&x, ev),
                Ok(None) => return true,
                Err(_) => return false,
            }
        }
    }

    /// Nach synchronen Abfragen können Ereignisse schon im Puffer der Verbindung liegen, dann
    /// meldet sich der Socket nicht mehr: gleich im nächsten Durchlauf nachsehen.
    fn xdnd_pump_soon(&self) {
        self.loop_handle.insert_idle(|state| {
            state.xdnd_pump();
        });
    }

    fn xdnd_event(&mut self, x: &Rc<XConn>, ev: Event) {
        let a = &x.atoms;
        match ev {
            Event::XfixesSelectionNotify(n) if n.selection == a.XdndSelection && n.owner != x.own => self.xdnd_owner_changed(n.owner),
            Event::ClientMessage(m) if m.window == x.proxy && m.format == 32 => self.xdnd_proxy_message(x, m.type_, m.data.as_data32()),
            Event::ClientMessage(m) if m.window == x.own && m.format == 32 => {
                let d = m.data.as_data32();
                if m.type_ == a.XdndStatus {
                    self.xdnd_status(x, d);
                } else if m.type_ == a.XdndFinished && self.dnd.xs.dropped.as_ref().is_some_and(|(_, t, _, sent)| *sent && t.window == d[0])
                {
                    if let Some((_, _, source, _)) = self.dnd.xs.dropped.take() {
                        // Annahme-Bit gibt es erst ab Version 5; ältere Ziele füllen mit 0 auf
                        tracing::debug!("X-Ziel fertig, angenommen: {}", d[1] & 1);
                        source.finished();
                    }
                }
            }
            Event::SelectionRequest(r) if r.selection == a.XdndSelection => self.xdnd_request(x, r),
            Event::SelectionNotify(n) if n.requestor == x.own => {
                // Ablehnung nennt keine Eigenschaft: der Reihe nach gehört sie zur ältesten Anfrage
                if n.property == NONE {
                    if let Some(i) = self.dnd.xs.incoming.iter().position(|j| !j.incr) {
                        self.dnd.xs.incoming.remove(i);
                    }
                } else {
                    self.xdnd_read(x, n.property);
                }
            }
            Event::PropertyNotify(p) if p.window == x.own && p.state == Property::NEW_VALUE => {
                if self.dnd.xs.incoming.iter().any(|j| j.incr && j.property == p.atom) {
                    self.xdnd_read(x, p.atom);
                }
            }
            Event::PropertyNotify(p) if p.state == Property::DELETE => self.xdnd_next_chunk(x, p.window, p.atom),
            _ => {}
        }
    }

    // ---- Wayland → X11 ------------------------------------------------------------------------

    /// Zeiger kommt über ein X-Fenster. `None`, wenn es kein Ablegen kennt.
    pub fn xdnd_enter(&mut self, mimes: &[String], surface: &WlSurface, xs: &X11Surface) -> Option<XTarget> {
        let x = self.dnd.x.clone()?;
        let window = xs.window_id();
        let theirs = x.atoms_property(window, x.atoms.XdndAware).first().copied();
        self.xdnd_pump_soon();
        let version = theirs.filter(|v| *v >= 3)?.min(VERSION);
        let cookies: Vec<_> = mimes.iter().map(|m| (m, x.conn.intern_atom(false, m.as_bytes()))).collect();
        let mut types: Vec<(Atom, String)> =
            cookies.into_iter().filter_map(|(m, c)| Some((c.ok()?.reply().ok()?.atom, m.clone()))).collect();
        for (atom, mime) in [(x.atoms.UTF8_STRING, "text/plain;charset=utf-8"), (x.atoms.STRING, "text/plain")] {
            if mimes.iter().any(|m| m == mime) {
                types.push((atom, mime.into()));
            }
        }
        let atoms: Vec<Atom> = types.iter().map(|t| t.0).collect();
        let _ = x.conn.change_property32(PropMode::REPLACE, x.own, x.atoms.XdndTypeList, AtomEnum::ATOM, &atoms);
        let _ = x.conn.set_selection_owner(x.own, x.atoms.XdndSelection, CURRENT_TIME);
        let at = |i: usize| atoms.get(i).copied().unwrap_or(NONE);
        x.send(window, x.atoms.XdndEnter, [x.own, version << 24 | u32::from(atoms.len() > 3), at(0), at(1), at(2)]);
        self.dnd.xs.offered = types;
        self.dnd.xs.source = None;
        Some(XTarget { surface: surface.clone(), x: xs.clone(), window, accepted: false, waiting: false, next: None, time: CURRENT_TIME })
    }

    pub fn xdnd_position(&mut self, t: &mut XTarget, source: &Source, pos: Point<f64, Logical>, time: u32) {
        if self.dnd.xs.source.is_none() {
            self.dnd.xs.source = Some(source.clone());
        }
        if t.waiting {
            t.next = Some((pos, time));
            return;
        }
        let Some(x) = self.dnd.x.clone() else { return };
        let Some(loc) = self.window_for_surface(&t.surface).and_then(|w| self.space.element_location(&w)) else { return };
        let p = (t.x.geometry().loc.to_f64() + (pos - loc.to_f64())).to_i32_round::<i32>();
        let shift = self.seat.get_keyboard().is_some_and(|k| k.modifier_state().shift);
        let can_move = matches!(source, Source::Wayland(s) if smithay::wayland::selection::data_device::with_source_metadata(s, |m| m.dnd_action.contains(DndAction::Move)).unwrap_or(false));
        let action = if shift && can_move { x.atoms.XdndActionMove } else { x.atoms.XdndActionCopy };
        x.send(t.window, x.atoms.XdndPosition, [x.own, 0, (p.x.max(0) as u32) << 16 | (p.y.max(0) as u32 & 0xffff), time, action]);
        t.waiting = true;
        t.next = None;
        t.time = time;
    }

    /// Antwort des Ziels auf eine Position
    fn xdnd_status(&mut self, x: &Rc<XConn>, d: [u32; 5]) {
        let accepted = d[1] & 1 != 0;
        let action = if d[4] == x.atoms.XdndActionMove { DndAction::Move } else { DndAction::Copy };
        if let Some((id, mut t, source, sent)) = self.dnd.xs.dropped.take() {
            if !sent && t.window == d[0] {
                (t.waiting, t.accepted) = (false, accepted);
                self.xdnd_drop_now(id, t, source);
            } else {
                self.dnd.xs.dropped = Some((id, t, source, sent));
            }
            return;
        }
        let Some(mut drag) = self.dnd.drag.take() else { return };
        if let crate::dnd::Target::X11(t) = &mut drag.target {
            if t.window == d[0] {
                (t.waiting, t.accepted) = (false, accepted);
                drag.source.target(self.dnd.xs.offered.first().filter(|_| accepted).map(|(_, m)| m.clone()));
                drag.source.action_chosen(if accepted { action } else { DndAction::empty() });
                if let Some((pos, time)) = t.next.take() {
                    self.xdnd_position(t, &drag.source, pos, time);
                }
            }
        }
        self.dnd.drag = Some(drag);
        self.dnd_state_changed();
    }

    pub fn xdnd_leave(&mut self, t: &XTarget) {
        if let Some(x) = &self.dnd.x {
            x.send(t.window, x.atoms.XdndLeave, [x.own, 0, 0, 0, 0]);
        }
    }

    pub fn xdnd_drop(&mut self, t: XTarget, source: Source) {
        // Ein früheres Ablegen, das nie bestätigt wurde, hält nichts mehr auf
        if let Some((_, _, old, _)) = self.dnd.xs.dropped.take() {
            old.cancelled();
        }
        self.dnd.xs.counter += 1;
        let id = self.dnd.xs.counter;
        self.xdnd_drop_now(id, t, source);
        let timer = Timer::from_duration(FINISH_TIMEOUT);
        let _ = self.loop_handle.insert_source(timer, move |_, _, state: &mut Nocta| {
            if state.dnd.xs.dropped.as_ref().is_some_and(|d| d.0 == id) {
                if let Some((_, _, source, _)) = state.dnd.xs.dropped.take() {
                    tracing::debug!("X-Ziel hat das Ablegen nie bestätigt");
                    source.cancelled();
                }
            }
            TimeoutAction::Drop
        });
    }

    fn xdnd_drop_now(&mut self, id: u64, mut t: XTarget, source: Source) {
        if let Some((pos, time)) = t.next.take() {
            self.xdnd_position(&mut t, &source, pos, time);
        }
        if t.waiting {
            self.dnd.xs.dropped = Some((id, t, source, false));
            return;
        }
        let Some(x) = self.dnd.x.clone().filter(|_| t.accepted) else {
            self.xdnd_leave(&t);
            source.cancelled();
            return;
        };
        x.send(t.window, x.atoms.XdndDrop, [x.own, 0, t.time, 0, 0]);
        source.drop_performed();
        self.dnd.xs.dropped = Some((id, t, source, true));
    }

    /// Ein X-Programm will die gezogenen Daten
    fn xdnd_request(&mut self, x: &Rc<XConn>, r: SelectionRequestEvent) {
        if r.property == NONE {
            x.notify(&r, NONE);
            return;
        }
        if r.target == x.atoms.TARGETS {
            let list: Vec<Atom> = std::iter::once(x.atoms.TARGETS).chain(self.dnd.xs.offered.iter().map(|t| t.0)).collect();
            let _ = x.conn.change_property32(PropMode::REPLACE, r.requestor, r.property, AtomEnum::ATOM, &list);
            x.notify(&r, r.property);
            return;
        }
        let mime = self.dnd.xs.offered.iter().find(|t| t.0 == r.target).map(|t| t.1.clone());
        let source = match &self.dnd.xs.source {
            Some(Source::Wayland(s)) if self.dnd.xs.source.as_ref().is_some_and(|s| s.alive()) => Some(s),
            _ => None,
        };
        let (Some(mime), Some(source), Ok((mut rd, wr))) = (mime, source, std::io::pipe()) else {
            x.notify(&r, NONE);
            return;
        };
        source.send(mime, wr.as_fd());
        drop(wr);
        self.dnd.xs.counter += 1;
        let id = self.dnd.xs.counter;
        self.dnd.xs.outgoing.push(Outgoing { id, request: r, data: Vec::new(), sent: 0 });
        let ready = x.ready.clone();
        // Eigener Thread: Die Quelle darf beliebig langsam schreiben, der Compositor läuft weiter
        std::thread::spawn(move || {
            let mut data = Vec::new();
            if rd.read_to_end(&mut data).is_err() {
                data.clear();
            }
            let _ = ready.send((id, data));
        });
    }

    fn xdnd_data_ready(&mut self, id: u64, data: Vec<u8>) {
        let Some(x) = self.dnd.x.clone() else { return };
        let Some(i) = self.dnd.xs.outgoing.iter().position(|o| o.id == id) else { return };
        let r = self.dnd.xs.outgoing[i].request;
        if data.len() <= CHUNK {
            let _ = x.conn.change_property8(PropMode::REPLACE, r.requestor, r.property, r.target, &data);
            self.dnd.xs.outgoing.remove(i);
        } else {
            let aux = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
            let _ = x.conn.change_window_attributes(r.requestor, &aux);
            let _ = x.conn.change_property32(PropMode::REPLACE, r.requestor, r.property, x.atoms.INCR, &[data.len() as u32]);
            self.dnd.xs.outgoing[i].data = data;
        }
        x.notify(&r, r.property);
    }

    /// Ziel hat ein Stück gelesen (Eigenschaft gelöscht): das nächste; ein leeres beendet
    fn xdnd_next_chunk(&mut self, x: &Rc<XConn>, window: XWindow, property: Atom) {
        let out = &mut self.dnd.xs.outgoing;
        let Some(i) = out.iter().position(|o| !o.data.is_empty() && o.request.requestor == window && o.request.property == property) else {
            return;
        };
        let o = &mut out[i];
        let end = (o.sent + CHUNK).min(o.data.len());
        let _ = x.conn.change_property8(PropMode::REPLACE, window, property, o.request.target, &o.data[o.sent..end]);
        let _ = x.conn.flush();
        if o.sent == end {
            out.remove(i);
        } else {
            o.sent = end;
        }
    }

    // ---- X11 → Wayland ------------------------------------------------------------------------

    /// Neuer Besitzer der Zieh-Auswahl: Ein X-Programm fängt an zu ziehen, wenn die Maustaste
    /// über ihm gedrückt ist.
    fn xdnd_owner_changed(&mut self, owner: XWindow) {
        if owner == NONE {
            return;
        }
        let start = self.seat.get_pointer().and_then(|p| p.grab_start_data());
        let from_x = start.and_then(|s| s.focus).is_some_and(|(s, _)| self.is_x11_surface(&s));
        if !from_x || self.dnd.drag.as_ref().is_some_and(|d| !matches!(d.source, Source::X11(_))) {
            return;
        }
        self.xdnd_end();
        self.dnd.drag = Some(Drag::from_x11(Arc::new(XSource { window: owner, info: Default::default() })));
        let pos = self.pointer_location;
        self.xdnd_source_motion(self.surface_under(pos), pos, self.start_time.elapsed().as_millis() as u32);
    }

    /// Zeiger bewegt sich, während ein X-Programm zieht (vor der Weitergabe an das Programm)
    pub fn xdnd_source_motion(&mut self, under: Option<(WlSurface, Point<f64, Logical>)>, pos: Point<f64, Logical>, time: u32) {
        let Some(x) = self.dnd.x.clone() else { return };
        let over_x = under.as_ref().is_some_and(|(s, _)| self.is_x11_surface(s));
        if self.dnd.xs.proxy_mapped == over_x {
            x.map_proxy(!over_x);
            self.dnd.xs.proxy_mapped = !over_x;
        }
        let under = under.filter(|_| !over_x && self.dnd.xs.ready);
        self.dnd_motion(under, pos, time);
    }

    /// Maustaste losgelassen: Das Programm meldet gleich Ablegen oder Verlassen
    pub fn xdnd_source_released(&mut self) {
        let Some(Drag { source: Source::X11(s), .. }) = &self.dnd.drag else { return };
        if !self.dnd.xs.proxy_mapped {
            self.xdnd_end();
            return;
        }
        let s = s.clone();
        let _ = self.loop_handle.insert_source(Timer::from_duration(RELEASE_TIMEOUT), move |_, _, state: &mut Nocta| {
            if matches!(&state.dnd.drag, Some(Drag { source: Source::X11(cur), .. }) if Arc::ptr_eq(cur, &s)) {
                state.xdnd_end();
            }
            TimeoutAction::Drop
        });
    }

    fn xdnd_end(&mut self) {
        if self.dnd.from_x11() {
            self.dnd_drop(true);
        }
        if std::mem::take(&mut self.dnd.xs.proxy_mapped) {
            if let Some(x) = &self.dnd.x {
                x.map_proxy(false);
            }
        }
        self.dnd.xs.ready = false;
        self.dnd.xs.status = None;
    }

    /// Nachricht des ziehenden X-Programms an das Ersatzfenster
    fn xdnd_proxy_message(&mut self, x: &Rc<XConn>, kind: Atom, d: [u32; 5]) {
        let a = &x.atoms;
        let source = match &self.dnd.drag {
            Some(Drag { source: Source::X11(s), .. }) => s.clone(),
            _ => {
                if kind == a.XdndDrop {
                    x.send(d[0], a.XdndFinished, [x.proxy, 0, NONE, 0, 0]);
                }
                return;
            }
        };
        let (pos, time) = (self.pointer_location, self.start_time.elapsed().as_millis() as u32);
        if kind == a.XdndEnter {
            let list = if d[1] & 1 != 0 { x.atoms_property(d[0], a.XdndTypeList) } else { d[2..].to_vec() };
            source.info.lock().unwrap().types = x.mime_types(&list);
            self.xdnd_pump_soon();
        } else if kind == a.XdndPosition {
            {
                let mut i = source.info.lock().unwrap();
                i.time = d[3];
                i.action = Some(if d[4] == a.XdndActionMove { DndAction::Move } else { DndAction::Copy });
            }
            self.dnd.xs.status = None;
            if !std::mem::replace(&mut self.dnd.xs.ready, true) {
                self.xdnd_source_motion(self.surface_under(pos), pos, time);
            }
            let ok = self.dnd.drag.as_ref().is_some_and(|d| d.accepted());
            self.xdnd_send_status(&source, ok);
        } else if kind == a.XdndLeave {
            self.dnd.xs.ready = false;
            self.dnd_motion(None, pos, time);
            if self.seat.get_pointer().is_some_and(|p| !p.is_grabbed()) {
                self.xdnd_end();
            }
        } else if kind == a.XdndDrop {
            source.info.lock().unwrap().time = d[2];
            if !self.dnd_drop(false) {
                self.xdnd_finished(&source, false);
            }
            self.xdnd_end();
        }
    }

    /// Dem X-Programm sagen, ob das Wayland-Ziel gerade annimmt (nur bei Änderung)
    pub fn xdnd_send_status(&mut self, s: &XSource, ok: bool) {
        if !self.dnd.xs.ready || self.dnd.xs.status.replace(ok) == Some(ok) {
            return;
        }
        if let Some(x) = &self.dnd.x {
            // Bit 1: jede Bewegung melden
            let action = if ok { x.action_atom(s.action()) } else { NONE };
            x.send(s.window, x.atoms.XdndStatus, [x.proxy, 2 | u32::from(ok), 0, 0, action]);
        }
    }

    pub fn xdnd_finished(&mut self, s: &XSource, ok: bool) {
        if let Some(x) = &self.dnd.x {
            let action = if ok { x.action_atom(s.action()) } else { NONE };
            x.send(s.window, x.atoms.XdndFinished, [x.proxy, u32::from(ok), action, 0, 0]);
        }
    }

    /// Wayland-Ziel liest: Daten vom X-Programm holen und in die Pipe schreiben
    pub fn xdnd_receive(&mut self, s: &XSource, mime: &str, fd: OwnedFd) {
        let Some(x) = self.dnd.x.clone() else { return };
        let (target, time) = {
            let i = s.info.lock().unwrap();
            let Some(t) = i.types.iter().find(|t| t.1 == mime) else { return };
            (t.0, i.time)
        };
        self.dnd.xs.counter += 1;
        let name = format!("NOCTA_DND_{}", self.dnd.xs.counter % 64);
        let Some(property) = x.conn.intern_atom(false, name.as_bytes()).ok().and_then(|c| c.reply().ok()).map(|r| r.atom) else { return };
        let _ = x.conn.convert_selection(x.own, x.atoms.XdndSelection, target, property, time);
        let _ = x.conn.flush();
        let (out, rx) = std::sync::mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            let mut f = std::fs::File::from(fd);
            for part in rx {
                if write_patient(&mut f, &part).is_err() {
                    return;
                }
            }
        });
        self.dnd.xs.incoming.push(Incoming { property, out, incr: false });
        self.xdnd_pump_soon();
    }

    fn xdnd_read(&mut self, x: &Rc<XConn>, property: Atom) {
        let Some(i) = self.dnd.xs.incoming.iter().position(|j| j.property == property) else { return };
        let reply = x.conn.get_property(true, x.own, property, AtomEnum::ANY, 0, u32::MAX / 4).ok().and_then(|c| c.reply().ok());
        self.xdnd_pump_soon();
        let Some(r) = reply else {
            self.dnd.xs.incoming.remove(i);
            return;
        };
        let j = &mut self.dnd.xs.incoming[i];
        if r.type_ == x.atoms.INCR {
            j.incr = true;
            return;
        }
        let done = !j.incr || r.value.is_empty();
        // Empfänger weg heißt: Das Ziel liest nicht mehr. Ein INCR muss trotzdem zu Ende laufen.
        let _ = j.out.send(r.value);
        if done {
            self.dnd.xs.incoming.remove(i);
        }
    }
}

/// In eine Pipe schreiben, die das Ziel vielleicht nicht blockierend geöffnet hat (Qt)
fn write_patient(f: &mut std::fs::File, mut data: &[u8]) -> std::io::Result<()> {
    while !data.is_empty() {
        match f.write(data) {
            Ok(0) => return Err(ErrorKind::WriteZero.into()),
            Ok(n) => data = &data[n..],
            Err(e) if e.kind() == ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(2)),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}
