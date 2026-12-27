//! „Reagiert nicht“: Antwortet das Programm mit der Tastatur nicht mehr, fragt Nocta nach, ob man
//! warten, neu starten oder schließen will (D-192).
//!
//! Erkennung: Nocta fragt das Fenster mit dem Fokus alle paar Sekunden, ob es noch da ist (Wayland:
//! `xdg_wm_base.ping`, X11 samt Wine/Proton: `_NET_WM_PING`). Keine Antwort allein reicht nicht,
//! denn viele Spiele antworten beim Laden minutenlang nicht. Deshalb gilt zusätzlich:
//! - Kommen noch neue Bilder, läuft das Programm.
//! - Rechnet oder liest es, lädt es vermutlich; dann fragt Nocta erst nach [`Limits::busy`].
//! - Steht es ganz still, fragt Nocta nach [`Limits::idle`].
//!
//! Die Karte zeichnet der Compositor selbst, sie liegt also auch über einem Vollbildspiel. Meldet
//! sich das Programm wieder, verschwindet sie von allein.

use crate::decorations::{self, WindowData};
use crate::hang_proc::{self, Plan};
use crate::outputs::empty_buffer;
use crate::projection::centered;
use crate::render::NoctaElement;
use crate::state::Nocta;
use nocta_design::motion::Anim;
use nocta_i18n::{tf, tr};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::ImportMem;
use smithay::desktop::Window;
use smithay::output::Output;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::wayland_server::Resource;
use smithay::utils::{IsAlive, Logical, Point, Transform, SERIAL_COUNTER};
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::shell::xdg::ShellClient;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Bildzeitpunkte eines Fensters (letzte Sekunde), in WindowData.
#[derive(Default)]
pub struct CommitLog(RefCell<VecDeque<Instant>>);

impl CommitLog {
    pub fn record(&self, now: Instant) {
        let mut q = self.0.borrow_mut();
        q.push_back(now);
        while q.front().is_some_and(|t| now.duration_since(*t) > Duration::from_secs(1)) {
            q.pop_front();
        }
        while q.len() > 240 {
            q.pop_front();
        }
    }

    /// Wann das letzte Bild kam
    pub fn last(&self) -> Option<Instant> {
        self.0.borrow().back().copied()
    }

    /// Bilder in der Sekunde vor `now`.
    pub fn rate(&self, now: Instant) -> usize {
        self.0.borrow().iter().filter(|t| now.duration_since(**t) <= Duration::from_secs(1)).count()
    }
}

const TICK: Duration = Duration::from_secs(1);
/// So oft wird ein Programm gefragt, das zuletzt geantwortet hat
const ASK_EVERY: Duration = Duration::from_secs(3);
/// Mehr als ein Fünftel eines Kerns oder 1 MB gelesen je Sekunde heißt: Es arbeitet
const BUSY_TICKS: u64 = 20;
const BUSY_BYTES: u64 = 1_000_000;
/// Nach „Schließen“ und „Neu starten“ nicht noch einmal nachfragen, solange beendet wird
const ENDING: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy)]
struct Limits {
    idle: Duration,
    busy: Duration,
}

impl Default for Limits {
    /// `NOCTA_HANG=<Sekunden still>,<Sekunden beschäftigt>` für Prüfläufe
    fn default() -> Self {
        let set = std::env::var("NOCTA_HANG").ok().and_then(|v| {
            let (a, b) = v.split_once(',')?;
            Some((a.parse().ok()?, b.parse().ok()?))
        });
        let (idle, busy) = set.unwrap_or((12, 60));
        Limits { idle: Duration::from_secs(idle), busy: Duration::from_secs(busy) }
    }
}

impl Limits {
    fn due(&self, waited: Duration, quiet: Duration) -> bool {
        waited >= self.busy || (waited >= self.idle && quiet + Duration::from_secs(3) >= self.idle)
    }

    /// „Warten“: so lange Ruhe, bis bei anhaltendem Hänger noch einmal gefragt wird
    fn snooze(&self) -> Duration {
        self.idle * 10
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Wait,
    Restart,
    Close,
}

impl Answer {
    pub fn name(self) -> &'static str {
        match self {
            Answer::Wait => "wait",
            Answer::Restart => "restart",
            Answer::Close => "close",
        }
    }
    pub fn parse(s: &str) -> Option<Answer> {
        [Answer::Wait, Answer::Restart, Answer::Close].into_iter().find(|a| a.name() == s)
    }
}

/// Tasten bei offener Karte
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Key {
    Step(i32),
    Commit,
    Cancel,
}

/// Ein Fenster unter Beobachtung
struct Probe {
    window: Window,
    /// Erst ab hier zählt das Warten (Fenster verdeckt, Nocta selbst stand)
    floor: Instant,
    /// So lange tut das Programm schon nichts mehr
    quiet: Duration,
    usage: Option<(u64, u64)>,
}

struct Card {
    window: Window,
    pid: u32,
    name: String,
    plan: Plan,
    output: Output,
    buttons: Vec<Answer>,
    sel: usize,
    hover: Option<usize>,
    shown: Anim,
    closing: bool,
    /// Zuletzt gezeichnet: (Auswahl, Zeiger, Skalierung), Puffer, Schattenrand
    #[allow(clippy::type_complexity)]
    cache: RefCell<(Option<(usize, Option<usize>, i32)>, MemoryRenderBuffer, (i32, i32))>,
}

#[derive(Default)]
pub struct Hang {
    limits: Limits,
    probes: Vec<Probe>,
    card: Option<Card>,
    /// Prozesse, zu denen gerade nicht gefragt wird
    snoozed: Vec<(u32, Instant)>,
    x11: Option<XPing>,
    last_tick: Option<Instant>,
    last_ask: Option<Instant>,
    /// Fehler beim Beenden oder Neustarten, aus dem Thread dafür
    failed: Arc<Mutex<Option<String>>>,
}

// ---- Fragen und Antworten ---------------------------------------------------------------------

/// Älteste unbeantwortete Frage an ein Wayland-Programm
#[derive(Default)]
struct Pending(Cell<Option<Instant>>);

fn pending<T>(client: &ShellClient, f: impl FnOnce(&Cell<Option<Instant>>) -> T) -> Option<T> {
    client.with_data(|d| f(&d.get_or_insert(Pending::default).0)).ok()
}

/// Ein Wayland-Programm hat geantwortet (handlers.rs)
pub fn pong(client: &ShellClient) {
    pending(client, |p| p.set(None));
}

#[derive(Default, Clone, Copy)]
struct XState {
    /// Älteste unbeantwortete Frage
    asked: Option<Instant>,
    pid: Option<u32>,
}

/// Fragen an X11-Programme. Läuft über eine eigene Verbindung in eigenen Threads, damit Nocta nie
/// auf den X-Server wartet.
struct XPing {
    ask: Sender<u32>,
    state: Arc<Mutex<HashMap<u32, XState>>>,
}

smithay::reexports::x11rb::atom_manager! {
    Atoms: AtomsCookie { WM_PROTOCOLS, _NET_WM_PING, }
}

impl XPing {
    fn start(display: u32) -> XPing {
        let (ask, asked) = channel::<u32>();
        let state: Arc<Mutex<HashMap<u32, XState>>> = Default::default();
        let shared = state.clone();
        std::thread::spawn(move || {
            if let Err(e) = Self::serve(display, asked, shared) {
                tracing::warn!("Hängende X11-Programme werden nicht erkannt: {e}");
            }
        });
        XPing { ask, state }
    }

    fn serve(
        display: u32,
        asked: std::sync::mpsc::Receiver<u32>,
        state: Arc<Mutex<HashMap<u32, XState>>>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        use smithay::reexports::x11rb::connection::Connection;
        use smithay::reexports::x11rb::protocol::res::{ClientIdMask, ClientIdSpec, ConnectionExt as _};
        use smithay::reexports::x11rb::protocol::xproto::{
            AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ConnectionExt as _, EventMask,
        };
        use smithay::reexports::x11rb::protocol::Event;
        use smithay::reexports::x11rb::rust_connection::RustConnection;
        let (conn, screen) = RustConnection::connect(Some(&format!(":{display}")))?;
        let conn = Arc::new(conn);
        let atoms = Atoms::new(&*conn)?.reply()?;
        let root = conn.setup().roots[screen].root;
        // Antworten gehen an das Wurzelfenster
        conn.change_window_attributes(root, &ChangeWindowAttributesAux::new().event_mask(EventMask::SUBSTRUCTURE_NOTIFY))?.check()?;
        conn.res_query_version(1, 2)?.reply()?;
        let (events, answers) = (conn.clone(), state.clone());
        std::thread::spawn(move || {
            while let Ok(e) = events.wait_for_event() {
                match e {
                    Event::ClientMessage(m) if m.type_ == atoms.WM_PROTOCOLS && m.format == 32 => {
                        let d = m.data.as_data32();
                        if d[0] == atoms._NET_WM_PING {
                            if let Some(s) = answers.lock().unwrap().get_mut(&d[2]) {
                                s.asked = None;
                            }
                        }
                    }
                    Event::DestroyNotify(d) => {
                        answers.lock().unwrap().remove(&d.window);
                    }
                    _ => {}
                }
            }
        });
        while let Ok(w) = asked.recv() {
            let protocols = conn.get_property(false, w, atoms.WM_PROTOCOLS, AtomEnum::ATOM, 0, 64)?.reply();
            let answers_pings = protocols.is_ok_and(|r| r.value32().is_some_and(|mut v| v.any(|a| a == atoms._NET_WM_PING)));
            if !answers_pings {
                continue;
            }
            // Der X-Server kennt den wahren Prozess; _NET_WM_PID stimmt in Containern (Flatpak) nicht
            let ids = conn.res_query_client_ids(&[ClientIdSpec { client: w, mask: ClientIdMask::LOCAL_CLIENT_PID }])?.reply();
            let pid = ids.ok().and_then(|r| r.ids.first()?.value.first().copied());
            state.lock().unwrap().insert(w, XState { asked: Some(Instant::now()), pid });
            let time = smithay::utils::Clock::<smithay::utils::Monotonic>::new().now().as_millis();
            let ev = ClientMessageEvent::new(32, w, atoms.WM_PROTOCOLS, [atoms._NET_WM_PING, time.max(1), w, 0, 0]);
            conn.send_event(false, w, EventMask::NO_EVENT, ev)?;
            conn.flush()?;
        }
        Ok(())
    }

    fn get(&self, w: u32) -> XState {
        self.state.lock().unwrap().get(&w).copied().unwrap_or_default()
    }
}

/// Fragen, falls keine Antwort mehr aussteht
fn ask(state: &mut Nocta, w: &Window) {
    if let Some(t) = w.toplevel() {
        let client = t.client();
        if client.send_ping(SERIAL_COUNTER.next_serial()).is_ok() {
            pending(&client, |p| p.set(Some(Instant::now())));
        }
    } else if let Some(x) = w.x11_surface() {
        if state.hang.x11.is_none() {
            state.hang.x11 = state.xdisplay.filter(|_| state.xwm.is_some()).map(XPing::start);
        }
        if let Some(p) = state.hang.x11.as_ref().filter(|p| p.get(x.window_id()).asked.is_none()) {
            let _ = p.ask.send(x.window_id());
        }
    }
}

/// Seit wann steht eine Antwort aus?
fn unanswered(state: &Nocta, w: &Window) -> Option<Instant> {
    if let Some(t) = w.toplevel() {
        return pending(&t.client(), |p| p.get()).flatten();
    }
    state.hang.x11.as_ref()?.get(w.x11_surface()?.window_id()).asked
}

fn pid_of(state: &Nocta, w: &Window) -> Option<u32> {
    if let Some(x) = w.x11_surface() {
        return state.hang.x11.as_ref()?.get(x.window_id()).pid;
    }
    let c = w.wl_surface()?.client()?.get_credentials(&state.display_handle).ok()?;
    u32::try_from(c.pid).ok()
}

/// Bekommt das Fenster gerade Bilder abgenommen? Verdeckt oder bei dunklem Bildschirm steht ein
/// Spiel zu Recht still.
fn on_screen(state: &Nocta, w: &Window) -> bool {
    if state.idle.screen_off || state.is_locked() || state.is_frozen() || !state.space.elements().any(|e| e == w) {
        return false;
    }
    let Some(o) = state.output_of_window(w) else { return false };
    let covered = state.covered.borrow();
    covered.get(&o.name()).is_none_or(|c| c == w)
}

pub fn init(event_loop: &mut EventLoop<'static, Nocta>) {
    let r = event_loop.handle().insert_source(Timer::from_duration(TICK), |_, _, state: &mut Nocta| {
        tick(state);
        TimeoutAction::ToDuration(TICK)
    });
    if let Err(e) = r {
        tracing::warn!("Uhr für hängende Programme nicht gestartet: {e}");
    }
}

fn tick(state: &mut Nocta) {
    let now = Instant::now();
    if let Some(e) = state.hang.failed.clone().lock().unwrap().take() {
        crate::projection::notice(state, tr("Das hat nicht geklappt"), &e);
    }
    let gap = state.hang.last_tick.replace(now).map_or(TICK, |t| now.duration_since(t));
    // Nocta selbst stand (oder der Rechner schlief): Die Antworten liegen noch ungelesen da
    let stalled = gap > TICK * 3;
    state.hang.snoozed.retain(|(_, until)| *until > now);

    if let Some(w) = state.focused_window().filter(|w| on_screen(state, w)) {
        if !state.hang.probes.iter().any(|p| p.window == w) {
            state.hang.probes.push(Probe { window: w.clone(), floor: now, quiet: Duration::ZERO, usage: None });
        }
        if state.hang.last_ask.is_none_or(|t| now.duration_since(t) >= ASK_EVERY) {
            state.hang.last_ask = Some(now);
            ask(state, &w);
        }
    }
    let mut due = None;
    let mut probes = std::mem::take(&mut state.hang.probes);
    probes.retain_mut(|p| {
        let since = if p.window.alive() { unanswered(state, &p.window) } else { None };
        let Some(since) = since else { return false };
        if stalled || !on_screen(state, &p.window) {
            (p.floor, p.quiet, p.usage) = (now, Duration::ZERO, None);
            return true;
        }
        let pid = pid_of(state, &p.window);
        let usage = pid.and_then(hang_proc::usage);
        let still = matches!((p.usage, usage), (Some(a), Some(b))
            if b.0.saturating_sub(a.0) < BUSY_TICKS && b.1.saturating_sub(a.1) < BUSY_BYTES);
        p.quiet = if still { p.quiet + gap } else { Duration::ZERO };
        p.usage = usage;
        let from = since.max(p.floor).max(WindowData::get(&p.window).commits.last().unwrap_or(since));
        if state.hang.limits.due(now.saturating_duration_since(from), p.quiet) {
            due = due.take().or(pid.map(|pid| (p.window.clone(), pid)));
        }
        true
    });
    state.hang.probes = probes;

    // Antwortet wieder, liefert wieder flüssig Bilder oder ist weg: Die Frage hat sich erledigt
    let over = state.hang.card.as_ref().filter(|c| !c.closing).is_some_and(|c| {
        !state.hang.probes.iter().any(|p| p.window == c.window)
            || !state.space.elements().any(|w| *w == c.window)
            || WindowData::get(&c.window).commits.rate(now) >= 5
    });
    if over {
        state.hang_dismiss();
    }
    if let Some((w, pid)) = due.filter(|(_, pid)| state.hang.card.is_none() && !state.hang.snoozed.iter().any(|(p, _)| p == pid)) {
        open(state, w, pid);
    }
}

fn open(state: &mut Nocta, window: Window, pid: u32) {
    let (Some(plan), Some(output)) = (Plan::new(pid), state.output_of_window(&window)) else { return };
    let title = decorations::window_title(&window);
    let name = if title.trim().is_empty() { Nocta::app_id_of(&window) } else { title };
    let name = if name.trim().is_empty() { tr("Das Programm").to_string() } else { short(name.trim()) };
    tracing::warn!(pid, app = Nocta::app_id_of(&window), "Programm reagiert nicht");
    let mut shown = Anim { area: "switcher", ..Anim::still(0.0) };
    let m = &nocta_design::tokens().motion;
    shown.retarget(1.0, m.open, m.ease_out);
    let buttons = if plan.can_restart() { vec![Answer::Wait, Answer::Restart, Answer::Close] } else { vec![Answer::Wait, Answer::Close] };
    // Ein Spiel hält den Zeiger womöglich fest
    if let Some(s) = state.seat.get_pointer().and_then(|p| p.current_focus()).and_then(|f| f.wl_surface().map(|s| s.into_owned())) {
        state.release_constraint(&s);
    }
    let cache = RefCell::new((None, empty_buffer(), (0, 0)));
    state.hang.card = Some(Card { window, pid, name, plan, output, buttons, sel: 0, hover: None, shown, closing: false, cache });
    state.needs_redraw = true;
}

/// Lange Fenstertitel kürzen, damit „reagiert nicht“ in der Überschrift stehen bleibt
fn short(name: &str) -> String {
    const MAX: usize = 28;
    if name.chars().count() <= MAX {
        return name.to_string();
    }
    let cut: String = name.chars().take(MAX - 1).collect();
    format!("{}…", cut.trim_end())
}

// ---- Karte ------------------------------------------------------------------------------------

impl Nocta {
    /// Karte sichtbar? Arbeitet man in einem anderen Fenster weiter, ist sie so lange weg.
    pub fn hang_showing(&self) -> bool {
        self.hang.card.as_ref().is_some_and(|c| !c.closing && self.hang_in_front(c))
    }

    fn hang_in_front(&self, c: &Card) -> bool {
        on_screen(self, &c.window) && self.focused_window().is_none_or(|w| w == c.window)
    }

    /// Das hängende Spiel hat den Zeiger ausgeblendet, oder er steht auf der Karte
    pub fn hang_wants_arrow(&self) -> bool {
        self.hang_showing()
            && (matches!(self.cursor_status, smithay::input::pointer::CursorImageStatus::Hidden) || self.hang_hit(self.pointer_location))
    }

    /// Liegt der Punkt auf der Karte?
    pub fn hang_hit(&self, pos: Point<f64, Logical>) -> bool {
        let Some(c) = self.hang.card.as_ref().filter(|_| self.hang_showing()) else { return false };
        centered(self, &c.output, crate::chrome::HANG_SIZE).is_some_and(|r| r.to_f64().contains(pos))
    }

    fn hang_button_at(&self, pos: Point<f64, Logical>) -> Option<usize> {
        let c = self.hang.card.as_ref().filter(|_| self.hang_hit(pos))?;
        let r = centered(self, &c.output, crate::chrome::HANG_SIZE)?;
        crate::chrome::hang_hit(c.buttons.len(), pos.x - r.loc.x as f64, pos.y - r.loc.y as f64)
    }

    pub fn hang_motion(&mut self, pos: Point<f64, Logical>) {
        let hit = self.hang_button_at(pos);
        if let Some(c) = self.hang.card.as_mut().filter(|c| c.hover != hit) {
            c.hover = hit;
            self.needs_redraw = true;
        }
    }

    /// Mausklick. `true`: verbraucht.
    pub fn hang_click(&mut self, pos: Point<f64, Logical>) -> bool {
        if !self.hang_hit(pos) {
            return false;
        }
        if let Some(a) = self.hang_button_at(pos).and_then(|i| Some(self.hang.card.as_ref()?.buttons[i])) {
            self.hang_answer(a);
        }
        true
    }

    pub fn hang_key(&mut self, key: Key) {
        let Some(c) = self.hang.card.as_mut().filter(|c| !c.closing) else { return };
        match key {
            Key::Step(d) => c.sel = (c.sel as i32 + d).rem_euclid(c.buttons.len() as i32) as usize,
            Key::Commit => {
                let a = c.buttons[c.sel];
                self.hang_answer(a);
            }
            Key::Cancel => {
                self.hang_answer(Answer::Wait);
            }
        }
        self.needs_redraw = true;
    }

    fn hang_dismiss(&mut self) {
        if let Some(c) = self.hang.card.as_mut().filter(|c| !c.closing) {
            let m = &nocta_design::tokens().motion;
            c.closing = true;
            c.shown.retarget(0.0, m.close, m.ease_accelerate);
            self.needs_redraw = true;
        }
    }

    /// `false`: Es wartet keine Nachfrage mit dieser Antwort.
    pub fn hang_answer(&mut self, a: Answer) -> bool {
        let Some(c) = self.hang.card.as_ref().filter(|c| !c.closing && c.buttons.contains(&a)) else { return false };
        let (pid, plan) = (c.pid, c.plan.clone());
        self.hang_dismiss();
        let quiet = if a == Answer::Wait { self.hang.limits.snooze() } else { ENDING };
        self.hang.snoozed.push((pid, Instant::now() + quiet));
        if a != Answer::Wait {
            tracing::info!(pid, antwort = a.name(), "Hängendes Programm wird beendet");
            let failed = self.hang.failed.clone();
            std::thread::spawn(move || {
                if let Err(e) = plan.run(a == Answer::Restart) {
                    tracing::warn!(pid, "{e}");
                    *failed.lock().unwrap() = Some(e);
                }
            });
        }
        true
    }

    /// Für IPC und Tests
    pub fn hang_state(&self) -> serde_json::Value {
        let card = self.hang.card.as_ref().filter(|c| !c.closing).map(|c| {
            let r = centered(self, &c.output, crate::chrome::HANG_SIZE).unwrap_or_default();
            let buttons: Vec<_> = (0..c.buttons.len())
                .map(|i| {
                    let (x, y, w, h) = crate::chrome::hang_button(i, c.buttons.len());
                    serde_json::json!({"answer": c.buttons[i].name(), "x": r.loc.x + x + w / 2, "y": r.loc.y + y + h / 2})
                })
                .collect();
            serde_json::json!({
                "id": WindowData::get(&c.window).id, "name": c.name, "pid": c.pid, "showing": self.hang_showing(),
                "selected": c.buttons[c.sel].name(), "buttons": buttons,
            })
        });
        serde_json::json!({"ok": true, "card": card})
    }
}

/// Läuft eine Animation der Karte? Räumt eine ausgeblendete weg.
pub fn animating(state: &mut Nocta) -> bool {
    let Some(c) = state.hang.card.as_ref() else { return false };
    if c.closing && c.shown.done() {
        state.hang.card = None;
        return true; // ein letztes Bild ohne Karte
    }
    !c.shown.done()
}

pub fn elements<R>(renderer: &mut R, state: &Nocta, output: &Output) -> Vec<NoctaElement<R>>
where
    R: ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    let Some(c) = state.hang.card.as_ref().filter(|c| &c.output == output) else { return Vec::new() };
    if !c.closing && !state.hang_in_front(c) {
        return Vec::new();
    }
    let (Some(geo), Some(r)) = (state.space.output_geometry(output), centered(state, output, crate::chrome::HANG_SIZE)) else {
        return Vec::new();
    };
    let scale = output.current_scale().fractional_scale();
    let k = scale.ceil() as i32;
    let mut cache = c.cache.borrow_mut();
    if cache.0 != Some((c.sel, c.hover, k)) {
        let name = &c.name;
        let title = tf!("{name} reagiert nicht", "{name} is not responding");
        let restart = c.buttons.contains(&Answer::Restart);
        let lines = if restart {
            [
                tr("Du kannst warten, neu starten oder schließen."),
                tr("Bei Neustart und Schließen geht nicht gespeicherter Fortschritt verloren."),
            ]
        } else {
            [tr("Du kannst warten oder das Programm schließen."), tr("Beim Schließen geht nicht gespeicherter Fortschritt verloren.")]
        };
        let labels: Vec<(&str, bool)> = c
            .buttons
            .iter()
            .map(|a| match a {
                Answer::Wait => (tr("Warten"), false),
                Answer::Restart => (tr("Neu starten"), false),
                Answer::Close => (tr("Schließen"), true),
            })
            .collect();
        let f = crate::chrome::hang_card(&title, lines, &labels, c.sel, c.hover, k);
        let buf = MemoryRenderBuffer::from_slice(&f.pixels, Fourcc::Argb8888, f.size, k, Transform::Normal, None);
        *cache = (Some((c.sel, c.hover, k)), buf, f.offset);
    }
    let alpha = c.shown.value().clamp(0.0, 1.0);
    let x = (r.loc.x - geo.loc.x + cache.2 .0) as f64;
    let y = (r.loc.y - geo.loc.y + cache.2 .1) as f64 + (1.0 - alpha as f64) * 12.0;
    MemoryRenderBufferRenderElement::from_buffer(renderer, (x * scale, y * scale), &cache.1, Some(alpha), None, None, Kind::Unspecified)
        .ok()
        .map(NoctaElement::Memory)
        .into_iter()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loading_programs_get_more_time() {
        let l = Limits { idle: Duration::from_secs(12), busy: Duration::from_secs(60) };
        let s = Duration::from_secs;
        assert!(!l.due(s(11), s(11)), "zu früh");
        assert!(l.due(s(12), s(9)), "steht still");
        assert!(!l.due(s(40), s(2)), "lädt noch");
        assert!(l.due(s(60), s(0)), "zu lange, auch wenn es rechnet");
    }

    #[test]
    fn commit_rate_counts_last_second_only() {
        let log = CommitLog::default();
        let t0 = Instant::now();
        for i in 0..30 {
            log.record(t0 + Duration::from_millis(i * 33));
        }
        assert!(log.rate(t0 + Duration::from_millis(990)) >= 29);
        assert_eq!(log.rate(t0 + Duration::from_secs(5)), 0);
    }

    #[test]
    fn long_titles_are_cut() {
        assert_eq!(short("Doom"), "Doom");
        assert_eq!(short("The Last Caretaker – Early Access Build 1234"), "The Last Caretaker – Early…");
    }
}
