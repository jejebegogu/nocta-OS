#![allow(non_snake_case)]
//! Threads und Synchronisation (kernel32, Stufe W4 Teil 2).
//!
//! Jeder Windows-Thread ist ein echter Linux-Thread mit eigenem TEB (GS), eigenem statischen TLS
//! und DLL_THREAD_ATTACH/DETACH-Aufrufen der TLS-Callbacks.
//!
//! Wartbare Objekte (Thread, Event, Mutex, Semaphore) liegen in einer Tabelle hinter **einer**
//! Sperre mit **einer** Condvar. Das macht `WaitForMultipleObjects` (auch „alle“) einfach und
//! korrekt; Kosten: jede Zustandsänderung weckt alle Wartenden (bei wenigen Threads unkritisch).
//! Objekte, die mehreren Prozessen gehören, halten ihren Zustand in gemeinsamem Speicher (`shared`).
//!
//! SRW-Sperren und Bedingungsvariablen sind zeigergroße, mit 0 initialisierte Strukturen im
//! Programm. Beim ersten Gebrauch legen wir das eigentliche Objekt an und tragen dessen Adresse per
//! Compare-and-Swap dort ein.

use super::handles::{self, Object};
use super::shared::{self, Shared};
use super::ExportTable;
use crate::teb;
use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

type Bool = i32;
const TRUE: Bool = 1;
const FALSE: Bool = 0;

const INFINITE: u32 = 0xFFFF_FFFF;
const WAIT_OBJECT_0: u32 = 0;
const WAIT_ABANDONED_0: u32 = 0x80;
const WAIT_IO_COMPLETION: u32 = 0xC0;
const WAIT_TIMEOUT: u32 = 0x102;
const WAIT_FAILED: u32 = 0xFFFF_FFFF;
const STILL_ACTIVE: u32 = 259;
const CREATE_SUSPENDED: u32 = 4;
const MAXIMUM_WAIT_OBJECTS: u32 = 64;

const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_TOO_MANY_POSTS: u32 = 298;
const ERROR_NOT_OWNER: u32 = 288;
const ERROR_ALREADY_EXISTS: u32 = 183;
const ERROR_TIMEOUT: u32 = 1460;

/// Pseudo-Handle von `GetCurrentThread()`.
const CURRENT_THREAD: usize = usize::MAX - 1;

#[derive(Debug)]
enum Obj {
    Thread {
        done: bool,
        code: u32,
        suspend: u32,
        tid: u32,
    },
    Event {
        manual: bool,
        set: bool,
    },
    Mutex {
        owner: u32,
        count: u32,
        abandoned: bool,
    },
    Semaphore {
        count: i32,
        max: i32,
    },
    /// Wartbarer Zeitgeber; `gen` zählt SetWaitableTimer/CancelWaitableTimer (alte Weckthreads
    /// erkennen daran, dass sie nichts mehr zu tun haben)
    Timer {
        manual: bool,
        set: bool,
        gen: u64,
    },
    /// Kindprozess (CreateProcess); auch sein Haupt-Thread-Handle zeigt auf so ein Objekt.
    Process {
        done: bool,
        code: u32,
        pid: u32,
    },
    /// Event, Mutex oder Semaphore, das auch anderen Prozessen gehört (benannt oder weitergegeben)
    Shared(Shared),
}

const EVENT: u32 = 1;
const MUTEX: u32 = 2;
const SEMAPHORE: u32 = 3;
const TIMER: u32 = 4;
const MUTEX_ABANDONED: u64 = 1 << 63;

/// Lebt der Thread noch? Thread-IDs von Linux gelten über alle Prozesse.
fn alive(tid: u32) -> bool {
    // SAFETY: Signal 0 prüft nur; EPERM heißt, dass es den Thread gibt
    unsafe { libc::kill(tid as i32, 0) == 0 || *libc::__errno_location() != libc::ESRCH }
}

impl Obj {
    /// Zustand als Art, unveränderliche Angabe und Wort (`shared`); Threads, Prozesse und Zeitgeber
    /// lassen sich nicht teilen
    fn encode(&self) -> Option<shared::Init> {
        let (kind, param, word) = match *self {
            Obj::Event { manual, set } => (EVENT, manual as u32, set as u64),
            Obj::Mutex { owner, count, abandoned } => {
                (MUTEX, 0, owner as u64 | ((count & 0x7FFF_FFFF) as u64) << 32 | if abandoned { MUTEX_ABANDONED } else { 0 })
            }
            Obj::Semaphore { count, max } => (SEMAPHORE, max as u32, count as u32 as u64),
            _ => return None,
        };
        Some(shared::Init { kind, param, word })
    }
    fn decode(s: &Shared, word: u64) -> Obj {
        match s.kind {
            EVENT => Obj::Event { manual: s.param != 0, set: word & 1 != 0 },
            MUTEX => {
                let (owner, count) = (word as u32, (word >> 32) as u32 & 0x7FFF_FFFF);
                if owner != 0 && !alive(owner) {
                    // Besitzer gestorben, ohne den Mutex freizugeben
                    return Obj::Mutex { owner: 0, count: 0, abandoned: true };
                }
                Obj::Mutex { owner, count, abandoned: word & MUTEX_ABANDONED != 0 }
            }
            _ => Obj::Semaphore { count: word as i32, max: s.param as i32 },
        }
    }
    /// Objekt lesen und ändern, egal wem es gehört. Bei gemeinsamen Objekten läuft `f` noch einmal,
    /// wenn ein anderer Prozess dazwischenkam. `wake`: Andere können danach zum Zug kommen.
    fn modify<R>(&mut self, wake: bool, mut f: impl FnMut(&mut Obj) -> Option<R>) -> Option<R> {
        let Obj::Shared(s) = self else { return f(self) };
        loop {
            let old = s.load();
            let mut o = Obj::decode(s, old);
            let r = f(&mut o)?;
            let new = o.encode().map_or(old, |i| i.word);
            if new == old || s.swap(old, new, wake) {
                return Some(r);
            }
        }
    }
    /// Falls signalisiert, nehmen: `Some(true)` = verlassener Mutex
    fn take(&mut self, tid: u32) -> Option<bool> {
        self.modify(false, |o| o.signaled(tid).then(|| o.acquire(tid)))
    }
    /// `take` zurücknehmen, weil „auf alle warten“ an einem anderen Objekt gescheitert ist
    fn give_back(&mut self, was_abandoned: bool) {
        self.modify(true, |o| {
            match o {
                Obj::Event { manual: false, set } | Obj::Timer { manual: false, set, .. } => *set = true,
                Obj::Mutex { owner, count, abandoned } => {
                    *count -= 1;
                    if *count == 0 {
                        *owner = 0;
                    }
                    *abandoned |= was_abandoned;
                }
                Obj::Semaphore { count, .. } => *count += 1,
                _ => {}
            }
            Some(())
        });
    }
    fn kind(&self) -> u32 {
        match self {
            Obj::Event { .. } => EVENT,
            Obj::Mutex { .. } => MUTEX,
            Obj::Semaphore { .. } => SEMAPHORE,
            Obj::Timer { .. } => TIMER,
            Obj::Shared(s) => s.kind,
            _ => 0,
        }
    }
    /// Mutex, dessen Besitzer in einem anderen Prozess sterben kann, ohne dass uns jemand weckt
    fn owned_elsewhere(&self) -> bool {
        matches!(self, Obj::Shared(s) if s.kind == MUTEX && s.load() as u32 != 0)
    }

    fn signaled(&self, tid: u32) -> bool {
        match *self {
            Obj::Thread { done, .. } | Obj::Process { done, .. } => done,
            Obj::Event { set, .. } | Obj::Timer { set, .. } => set,
            Obj::Mutex { owner, .. } => owner == 0 || owner == tid,
            Obj::Semaphore { count, .. } => count > 0,
            Obj::Shared(ref s) => Obj::decode(s, s.load()).signaled(tid),
        }
    }
    /// Nimmt das Objekt nach erfolgreichem Warten (Auto-Reset, Besitz, Zähler). `true` = verlassen.
    fn acquire(&mut self, tid: u32) -> bool {
        match self {
            Obj::Event { manual: false, set } | Obj::Timer { manual: false, set, .. } => *set = false,
            Obj::Mutex { owner, count, abandoned } => {
                *owner = tid;
                *count += 1;
                return std::mem::take(abandoned);
            }
            Obj::Semaphore { count, .. } => *count -= 1,
            _ => {}
        }
        false
    }
}

struct Table {
    objs: HashMap<usize, Obj>,
    /// Benannte Objekte (CreateEvent/Mutex/Semaphore mit Namen) → Handle.
    names: HashMap<String, usize>,
    /// DuplicateHandle: zusätzliches Handle → ursprüngliches Handle des Objekts.
    alias: HashMap<usize, usize>,
    /// Offene Handles je Objekt, falls mehr als eins (fehlt = 1).
    refs: HashMap<usize, u32>,
    /// Wartende APCs je Thread-ID (QueueUserAPC, Abschlussroutinen).
    apcs: HashMap<u32, VecDeque<Apc>>,
}

/// Asynchroner Prozeduraufruf: Funktion des Programms mit bis zu vier Argumenten
type Apc = (usize, Vec<usize>);

static SYNC: Mutex<Option<Table>> = Mutex::new(None);
static CHANGED: Condvar = Condvar::new();
/// Ein Objekt hat sich geändert: alle Wartenden prüfen neu, auch die in MsgWaitForMultipleObjects
fn changed() {
    CHANGED.notify_all();
    super::user32::objects_changed();
}
/// Ein anderer Prozess hat ein gemeinsames Objekt geändert. Die Sperre stellt sicher, dass niemand
/// zwischen Prüfen und Warten steht.
pub(super) fn changed_elsewhere() {
    drop(table());
    changed();
}

fn table() -> std::sync::MutexGuard<'static, Option<Table>> {
    let mut g = SYNC.lock().unwrap();
    g.get_or_insert_with(|| Table {
        objs: HashMap::new(),
        names: HashMap::new(),
        alias: HashMap::new(),
        refs: HashMap::new(),
        apcs: HashMap::new(),
    });
    g
}

pub(crate) fn tid() -> u32 {
    unsafe { libc::gettid() as u32 }
}

thread_local! {
    /// Handle des eigenen Thread-Objekts (0 = Hauptthread).
    static SELF_HANDLE: Cell<usize> = const { Cell::new(0) };
    /// Gesicherter Stackzeiger für ExitThread (0 = Hauptthread).
    static EXIT_SLOT: Cell<usize> = const { Cell::new(0) };
}

fn new_object(o: Obj) -> usize {
    let h = handles::insert(Object::Sync);
    table().as_mut().unwrap().objs.insert(h, o);
    h
}

/// Wird von `CloseHandle` aufgerufen.
pub fn forget(h: usize) {
    let mut g = table();
    let t = g.as_mut().unwrap();
    let canon = t.alias.remove(&h).unwrap_or(h);
    let left = t.refs.get(&canon).copied().unwrap_or(1).saturating_sub(1);
    if left > 0 {
        t.refs.insert(canon, left);
        return;
    }
    t.refs.remove(&canon);
    t.objs.remove(&canon);
    t.names.retain(|_, v| *v != canon);
}

fn resolve(h: usize) -> usize {
    if h == CURRENT_THREAD {
        current_thread_object()
    } else {
        table().as_ref().unwrap().alias.get(&h).copied().unwrap_or(h)
    }
}

/// Objekt des laufenden Threads; der Hauptthread bekommt es erst bei Bedarf.
fn current_thread_object() -> usize {
    let h = SELF_HANDLE.with(|s| s.get());
    if h != 0 {
        return h;
    }
    let h = new_object(Obj::Thread { done: false, code: STILL_ACTIVE, suspend: 0, tid: tid() });
    SELF_HANDLE.with(|s| s.set(h));
    h
}

/// Linux-Thread-ID eines Thread-Handles (0, solange der Thread noch nicht läuft)
pub(crate) fn thread_tid(h: usize) -> Option<u32> {
    let canon = resolve(h);
    match table().as_ref().unwrap().objs.get(&canon) {
        Some(Obj::Thread { tid, .. }) => Some(*tid),
        _ => None,
    }
}

/// Weiteres Handle auf dasselbe Sync-Objekt (DuplicateHandle).
pub(crate) fn duplicate(h: usize) -> Option<usize> {
    let canon = resolve(h);
    if !table().as_ref().unwrap().objs.contains_key(&canon) {
        return None;
    }
    let nh = handles::insert(Object::Sync);
    let mut g = table();
    let t = g.as_mut().unwrap();
    t.alias.insert(nh, canon);
    *t.refs.entry(canon).or_insert(1) += 1;
    Some(nh)
}

/// Geerbtes Handle `at` auf dasselbe Objekt wie `h` zeigen lassen
pub(super) fn alias(h: usize, at: usize) {
    let canon = resolve(h);
    handles::insert_at(at, Object::Sync);
    let mut g = table();
    let t = g.as_mut().unwrap();
    t.alias.insert(at, canon);
    *t.refs.entry(canon).or_insert(1) += 1;
}

/// Deskriptor, mit dem ein anderer Prozess dasselbe Objekt benutzen kann. Ein bisher eigenes Objekt
/// wird dabei zu einem gemeinsamen. `None`: Threads und Zeitgeber
pub(super) fn share(h: usize) -> Option<std::os::fd::OwnedFd> {
    let canon = resolve(h);
    let mut g = table();
    let o = g.as_mut().unwrap().objs.get_mut(&canon)?;
    if let Some(init) = o.encode() {
        *o = Obj::Shared(Shared::anonymous(&init).ok()?);
    }
    let Obj::Shared(s) = o else { return None };
    s.fd().try_clone().ok()
}

/// Gegenstück zu `share` im anderen Prozess
pub(super) fn receive(fd: std::os::fd::OwnedFd, at: Option<usize>) -> Option<usize> {
    let s = Shared::received(fd).ok().filter(|s| (EVENT..=SEMAPHORE).contains(&s.kind))?;
    let h = match at {
        Some(h) => {
            handles::insert_at(h, Object::Sync);
            h
        }
        None => handles::insert(Object::Sync),
    };
    table().as_mut().unwrap().objs.insert(h, Obj::Shared(s));
    Some(h)
}

/// Objektart, wie Windows sie nennt (NtQueryObject)
pub(super) fn kind(h: usize) -> Option<&'static str> {
    let canon = resolve(h);
    Some(match table().as_ref()?.objs.get(&canon)? {
        Obj::Thread { .. } => "Thread",
        Obj::Event { .. } => "Event",
        Obj::Mutex { .. } => "Mutant",
        Obj::Semaphore { .. } => "Semaphore",
        Obj::Timer { .. } => "Timer",
        Obj::Process { .. } => "Process",
        Obj::Shared(s) => match s.kind {
            EVENT => "Event",
            MUTEX => "Mutant",
            _ => "Semaphore",
        },
    })
}

/// Zeigen beide Handles auf dasselbe Objekt?
pub(crate) fn same_object(a: usize, b: usize) -> bool {
    let (a, b) = (resolve(a), resolve(b));
    a == b && table().as_ref().unwrap().objs.contains_key(&a)
}

/// Objekt für den eigenen Prozess (DuplicateHandle von GetCurrentProcess()).
pub(crate) fn own_process_object() -> usize {
    static OWN: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *OWN.get_or_init(|| new_object(Obj::Process { done: false, code: STILL_ACTIVE, pid: std::process::id() }))
}

// ---- Warten --------------------------------------------------------------------------------

pub(crate) fn wait(hs: &[usize], all: bool, ms: u32) -> u32 {
    wait_ex(hs, all, ms, false)
}

/// APC für einen Thread einreihen; er läuft, sobald der Thread alarmierbar wartet
pub(crate) fn queue_apc(tid: u32, f: usize, args: Vec<usize>) {
    table().as_mut().unwrap().apcs.entry(tid).or_default().push_back((f, args));
    changed();
}

/// Alle wartenden APCs dieses Threads ausführen; `true`, wenn es welche gab
pub(crate) fn run_apcs() -> bool {
    let me = tid();
    let mut any = false;
    loop {
        // Einzeln entnehmen: ein APC darf selbst alarmierbar warten
        let next = table().as_mut().unwrap().apcs.get_mut(&me).and_then(|q| q.pop_front());
        let Some((f, args)) = next else { return any };
        any = true;
        // SAFETY: vom Programm übergebene Rückruffunktion mit passender Argumentzahl
        unsafe { crate::wow::call_app(f, &args) };
    }
}

/// SleepEx: alarmierbar schlafen
extern "win64" fn SleepEx(ms: u32, alertable: Bool) -> u32 {
    if alertable == 0 {
        if ms == 0 {
            std::thread::yield_now();
        } else if ms == INFINITE {
            loop {
                std::thread::park();
            }
        } else {
            std::thread::sleep(Duration::from_millis(ms as u64));
        }
        return 0;
    }
    let me = tid();
    let deadline = (ms != INFINITE).then(|| Instant::now() + Duration::from_millis(ms as u64));
    let mut g = table();
    loop {
        if g.as_ref().unwrap().apcs.get(&me).is_some_and(|q| !q.is_empty()) {
            drop(g);
            run_apcs();
            return WAIT_IO_COMPLETION;
        }
        let left = deadline.map_or(Duration::from_secs(3600), |d| d.saturating_duration_since(Instant::now()));
        if left.is_zero() {
            return 0;
        }
        g = CHANGED.wait_timeout(g, left).unwrap().0;
    }
}

extern "win64" fn QueueUserAPC(f: usize, thread: usize, data: usize) -> u32 {
    let Some(t) = thread_tid(thread).filter(|t| *t != 0) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return 0;
    };
    queue_apc(t, f, vec![data]);
    1
}

fn wait_ex(hs: &[usize], all: bool, ms: u32, alertable: bool) -> u32 {
    if hs.is_empty() || hs.len() > MAXIMUM_WAIT_OBJECTS as usize {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return WAIT_FAILED;
    }
    let me = tid();
    let deadline = (ms != INFINITE).then(|| Instant::now() + Duration::from_millis(ms as u64));
    let hs: Vec<usize> = hs.iter().map(|&h| resolve(h)).collect();
    let mut g = table();
    loop {
        if alertable && g.as_ref().unwrap().apcs.get(&me).is_some_and(|q| !q.is_empty()) {
            drop(g);
            run_apcs();
            return WAIT_IO_COMPLETION;
        }
        let t = g.as_mut().unwrap();
        if hs.iter().any(|h| !t.objs.contains_key(h)) {
            teb::set_last_error(ERROR_INVALID_HANDLE);
            return WAIT_FAILED;
        }
        if all {
            if hs.iter().all(|h| t.objs[h].signaled(me)) {
                let mut taken = Vec::new();
                for h in &hs {
                    // Ein anderer Prozess kann schneller sein: dann alles zurückgeben
                    match t.objs.get_mut(h).unwrap().take(me) {
                        Some(ab) => taken.push(ab),
                        None => break,
                    }
                }
                if taken.len() == hs.len() {
                    changed();
                    return taken.iter().position(|ab| *ab).map_or(WAIT_OBJECT_0, |i| WAIT_ABANDONED_0 + i as u32);
                }
                for (h, ab) in hs.iter().zip(taken) {
                    t.objs.get_mut(h).unwrap().give_back(ab);
                }
            }
        } else if let Some((i, ab)) = hs.iter().enumerate().find_map(|(i, h)| Some((i, t.objs.get_mut(h).unwrap().take(me)?))) {
            changed();
            return if ab { WAIT_ABANDONED_0 } else { WAIT_OBJECT_0 } + i as u32;
        }
        let look = hs.iter().any(|h| t.objs[h].owned_elsewhere()).then_some(Duration::from_millis(100));
        g = match deadline {
            None => match look {
                None => CHANGED.wait(g).unwrap(),
                Some(l) => CHANGED.wait_timeout(g, l).unwrap().0,
            },
            Some(d) => {
                let now = Instant::now();
                if now >= d {
                    return WAIT_TIMEOUT;
                }
                CHANGED.wait_timeout(g, look.map_or(d - now, |l| l.min(d - now))).unwrap().0
            }
        };
    }
}

pub(crate) extern "win64" fn WaitForSingleObject(h: usize, ms: u32) -> u32 {
    wait(&[h], false, ms)
}
extern "win64" fn WaitForSingleObjectEx(h: usize, ms: u32, alertable: Bool) -> u32 {
    wait_ex(&[h], false, ms, alertable != 0)
}
unsafe extern "win64" fn WaitForMultipleObjects(n: u32, hs: *const usize, all: Bool, ms: u32) -> u32 {
    WaitForMultipleObjectsEx(n, hs, all, ms, FALSE)
}
unsafe extern "win64" fn WaitForMultipleObjectsEx(n: u32, hs: *const usize, all: Bool, ms: u32, alertable: Bool) -> u32 {
    if hs.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return WAIT_FAILED;
    }
    // Handle-Feld in Zeigerbreite des Programms (D-030)
    let v: Vec<usize> = (0..n as usize).map(|i| crate::wow::get_ptr((hs as *const u8).add(i * crate::wow::ptr_size()))).collect();
    wait_ex(&v, all != 0, ms, alertable != 0)
}

fn with_obj<R>(h: usize, f: impl FnMut(&mut Obj) -> Option<R>) -> Option<R> {
    let h = resolve(h);
    let mut g = table();
    let r = g.as_mut().unwrap().objs.get_mut(&h).and_then(|o| o.modify(true, f));
    if r.is_some() {
        changed();
    } else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
    }
    r
}

// ---- Prozesse (für process.rs) -----------------------------------------------------------

pub(crate) fn new_process_object(pid: u32) -> usize {
    new_object(Obj::Process { done: false, code: STILL_ACTIVE, pid })
}
pub(crate) fn process_finished(h: usize, code: u32) {
    let mut g = table();
    if let Some(Obj::Process { done, code: c, .. }) = g.as_mut().unwrap().objs.get_mut(&h) {
        *done = true;
        *c = code;
    }
    changed();
}
/// (pid, fertig, Exitcode) eines Prozess-Handles.
pub(crate) fn process_state(h: usize) -> Option<(u32, bool, u32)> {
    let h = resolve(h);
    match table().as_ref().unwrap().objs.get(&h) {
        Some(Obj::Process { done, code, pid }) => Some((*pid, *done, *code)),
        _ => None,
    }
}

// ---- Benannte Objekte -----------------------------------------------------------------------

unsafe fn name_a(p: *const u8) -> Option<String> {
    (!p.is_null()).then(|| String::from_utf8_lossy(super::cstr_bytes(p)).into_owned())
}
unsafe fn name_w(p: *const u16) -> Option<String> {
    (!p.is_null()).then(|| String::from_utf16_lossy(std::slice::from_raw_parts(p, super::wstr_len(p))))
}

/// Objektnamen: „Local\“ bezeichnet wie ein Name ohne Vorsilbe den Sitzungs-Namensraum.
fn canonical_name(n: &str) -> String {
    super::clientparts::in_namespace(n.strip_prefix("Local\\").unwrap_or(n))
}

/// Legt ein (ggf. benanntes) Objekt an. Existiert der Name schon, bekommt der Aufrufer ein weiteres
/// Handle auf dasselbe Objekt und LastError = ERROR_ALREADY_EXISTS (anderer Typ: ERROR_INVALID_HANDLE).
/// Namen von Events, Mutexen und Semaphoren gelten für alle Prozesse des Benutzers.
fn create_named(name: Option<String>, o: Obj) -> usize {
    let Some(n) = name.filter(|n| !n.is_empty()).map(|n| canonical_name(&n)) else {
        teb::set_last_error(0);
        return new_object(o);
    };
    let kind = o.kind();
    if let Some(h) = find_named(&n) {
        if table().as_ref().unwrap().objs.get(&h).is_none_or(|e| e.kind() != kind) {
            teb::set_last_error(ERROR_INVALID_HANDLE);
            return 0;
        }
        let d = duplicate(h).unwrap_or(0);
        teb::set_last_error(ERROR_ALREADY_EXISTS);
        return d;
    }
    let (o, existed) = match o.encode().map(|i| shared::named(&n, Some(&i))) {
        Some(Ok(Some((s, existed)))) => {
            if s.kind != kind {
                teb::set_last_error(ERROR_INVALID_HANDLE);
                return 0;
            }
            (Obj::Shared(s), existed)
        }
        Some(Err(e)) => {
            // Eingesperrte Seitenprozesse dürfen nichts anlegen; ihr Name gilt dann nur bei ihnen
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| eprintln!("nocta-pe: benannte Objekte gelten nur in diesem Prozess: {e}"));
            (o, false)
        }
        _ => (o, false),
    };
    let h = new_object(o);
    table().as_mut().unwrap().names.insert(n, h);
    teb::set_last_error(if existed { ERROR_ALREADY_EXISTS } else { 0 });
    h
}

fn find_named(n: &str) -> Option<usize> {
    table().as_ref().unwrap().names.get(n).copied()
}

/// Kennzeichen eines privaten Namensraums: Anlegen gelingt nur, wenn es ihn noch nicht gibt, sonst 0
pub(super) fn namespace_mark(key: &str, create: bool) -> usize {
    let name = Some(format!("{key}\\"));
    if !create {
        return open_named(name, EVENT);
    }
    let h = create_named(name, Obj::Event { manual: true, set: false });
    if h != 0 && teb::last_error() == ERROR_ALREADY_EXISTS {
        super::handles::close(h);
        return 0;
    }
    h
}

/// OpenMutex/OpenEvent/OpenSemaphore: neues Handle auf ein benanntes Objekt des passenden Typs
fn open_named(name: Option<String>, kind: u32) -> usize {
    let Some(n) = name.filter(|n| !n.is_empty()).map(|n| canonical_name(&n)) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let (found, h) = match find_named(&n) {
        Some(h) => (table().as_ref().unwrap().objs.get(&h).map_or(0, |o| o.kind()), Some(h)),
        None => match shared::named(&n, None) {
            Ok(Some((s, _))) if s.kind == kind => {
                let h = new_object(Obj::Shared(s));
                table().as_mut().unwrap().names.insert(n, h);
                teb::set_last_error(0);
                return h;
            }
            Ok(Some((s, _))) => (s.kind, None),
            _ => {
                teb::set_last_error(2); // ERROR_FILE_NOT_FOUND
                return 0;
            }
        },
    };
    if found != kind {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return 0;
    }
    teb::set_last_error(0);
    h.and_then(duplicate).unwrap_or(0)
}
fn opened(h: usize, inherit: Bool) -> usize {
    if h != 0 && inherit != 0 {
        super::kernelmore::SetHandleInformation(h, 1, 1); // HANDLE_FLAG_INHERIT
    }
    h
}
unsafe extern "win64" fn OpenMutexW(_access: u32, inherit: Bool, name: *const u16) -> usize {
    opened(open_named(name_w(name), MUTEX), inherit)
}
unsafe extern "win64" fn OpenMutexA(_access: u32, inherit: Bool, name: *const u8) -> usize {
    opened(open_named(name_a(name), MUTEX), inherit)
}
unsafe extern "win64" fn OpenEventW(_access: u32, inherit: Bool, name: *const u16) -> usize {
    opened(open_named(name_w(name), EVENT), inherit)
}
unsafe extern "win64" fn OpenEventA(_access: u32, inherit: Bool, name: *const u8) -> usize {
    opened(open_named(name_a(name), EVENT), inherit)
}
unsafe extern "win64" fn OpenSemaphoreW(_access: u32, inherit: Bool, name: *const u16) -> usize {
    opened(open_named(name_w(name), SEMAPHORE), inherit)
}
unsafe extern "win64" fn OpenSemaphoreA(_access: u32, inherit: Bool, name: *const u8) -> usize {
    opened(open_named(name_a(name), SEMAPHORE), inherit)
}

// ---- Events -------------------------------------------------------------------------------

unsafe extern "win64" fn CreateEventA(sa: usize, manual: Bool, initial: Bool, name: *const u8) -> usize {
    super::kernelmore::created(create_named(name_a(name), Obj::Event { manual: manual != 0, set: initial != 0 }), sa)
}
unsafe extern "win64" fn CreateEventW(sa: usize, manual: Bool, initial: Bool, name: *const u16) -> usize {
    super::kernelmore::created(create_named(name_w(name), Obj::Event { manual: manual != 0, set: initial != 0 }), sa)
}
/// Unbenanntes Event für andere Module (ws2_32: WSACreateEvent)
pub(crate) fn create_event(manual: bool, initial: bool) -> usize {
    create_named(None, Obj::Event { manual, set: initial })
}
pub(crate) fn set_event(h: usize, v: bool) -> Bool {
    with_obj(h, |o| match o {
        Obj::Event { set, .. } => {
            *set = v;
            Some(TRUE)
        }
        _ => None,
    })
    .unwrap_or(FALSE)
}
/// Setzt ein Event und sagt, ob es vorher schon gesetzt war
pub(super) fn signal_event(h: usize) -> Option<bool> {
    with_obj(h, |o| match o {
        Obj::Event { set, .. } => Some(std::mem::replace(set, true)),
        _ => None,
    })
}
extern "win64" fn SetEvent(h: usize) -> Bool {
    set_event(h, true)
}
/// PulseEvent: Wer gerade wartet, wird geweckt, danach ist das Event wieder aus. Die Wartenden
/// brauchen einen Moment, um es zu bemerken; wer erst in diesem Moment dazukommt, kommt auch durch.
/// Verlassen darf sich laut Dokumentation ohnehin niemand auf diese Funktion.
extern "win64" fn PulseEvent(h: usize) -> Bool {
    if set_event(h, true) == FALSE {
        return FALSE;
    }
    std::thread::sleep(Duration::from_millis(2));
    set_event(h, false)
}
extern "win64" fn ResetEvent(h: usize) -> Bool {
    set_event(h, false)
}

// ---- Wartbare Zeitgeber -------------------------------------------------------------------

const CREATE_WAITABLE_TIMER_MANUAL_RESET: u32 = 0x1;

unsafe extern "win64" fn CreateWaitableTimerW(sa: usize, manual: Bool, name: *const u16) -> usize {
    super::kernelmore::created(create_named(name_w(name), Obj::Timer { manual: manual != 0, set: false, gen: 0 }), sa)
}
unsafe extern "win64" fn CreateWaitableTimerA(sa: usize, manual: Bool, name: *const u8) -> usize {
    super::kernelmore::created(create_named(name_a(name), Obj::Timer { manual: manual != 0, set: false, gen: 0 }), sa)
}
unsafe extern "win64" fn CreateWaitableTimerExW(sa: usize, name: *const u16, flags: u32, _access: u32) -> usize {
    super::kernelmore::created(
        create_named(name_w(name), Obj::Timer { manual: flags & CREATE_WAITABLE_TIMER_MANUAL_RESET != 0, set: false, gen: 0 }),
        sa,
    )
}
unsafe extern "win64" fn OpenWaitableTimerW(_access: u32, inherit: Bool, name: *const u16) -> usize {
    opened(open_named(name_w(name), TIMER), inherit)
}

/// SetWaitableTimerEx: Der Grund (REASON_CONTEXT) dient nur der Energieanzeige; die Toleranz
/// erlaubt Windows, später zu wecken. Wir wecken pünktlich.
unsafe extern "win64" fn SetWaitableTimerEx(
    h: usize,
    due: *const i64,
    period: i32,
    routine: usize,
    arg: usize,
    _reason: usize,
    _late: u32,
) -> Bool {
    SetWaitableTimer(h, due, period, routine, arg, FALSE)
}

/// Fälligkeit: negativ = relativ (100 ns), positiv = absolute FILETIME (UTC)
fn due_in(due: i64) -> std::time::Duration {
    if due < 0 {
        return std::time::Duration::from_nanos(due.unsigned_abs().saturating_mul(100));
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let now_ft = now.as_nanos() as i128 / 100 + 116_444_736_000_000_000;
    let diff = due as i128 - now_ft;
    std::time::Duration::from_nanos((diff.max(0) as u128 * 100).min(u64::MAX as u128) as u64)
}

unsafe extern "win64" fn SetWaitableTimer(h: usize, due: *const i64, period: i32, routine: usize, arg: usize, _resume: Bool) -> Bool {
    if due.is_null() || period < 0 {
        teb::set_last_error(87);
        return FALSE;
    }
    // Die Abschlussroutine läuft als APC im Thread, der den Zeitgeber gestellt hat
    let owner = tid();
    let id = resolve(h);
    let Some(gen) = with_obj(id, |o| match o {
        Obj::Timer { set, gen, .. } => {
            *gen += 1;
            *set = false;
            Some(*gen)
        }
        _ => None,
    }) else {
        return FALSE;
    };
    let first = due_in(due.read_unaligned());
    std::thread::spawn(move || {
        let mut wait = first;
        loop {
            std::thread::sleep(wait);
            let mut g = table();
            match g.as_mut().unwrap().objs.get_mut(&id) {
                Some(Obj::Timer { set, gen: cur, .. }) if *cur == gen => *set = true,
                _ => return, // abgebrochen, neu gesetzt oder geschlossen
            }
            changed();
            drop(g);
            if routine != 0 {
                // TimerAPCProc(lpArg, dwTimerLowValue, dwTimerHighValue)
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
                let ft = super::fs::filetime(now.as_secs() as i64, now.subsec_nanos() as i64);
                queue_apc(owner, routine, vec![arg, ft as u32 as usize, (ft >> 32) as usize]);
            }
            if period == 0 {
                return;
            }
            wait = std::time::Duration::from_millis(period as u64);
        }
    });
    TRUE
}
extern "win64" fn CancelWaitableTimer(h: usize) -> Bool {
    with_obj(h, |o| match o {
        Obj::Timer { gen, .. } => {
            *gen += 1;
            Some(TRUE)
        }
        _ => None,
    })
    .unwrap_or(FALSE)
}

// ---- Mutex und Semaphore ------------------------------------------------------------------

unsafe extern "win64" fn CreateMutexA(sa: usize, own: Bool, name: *const u8) -> usize {
    let me = if own != 0 { tid() } else { 0 };
    super::kernelmore::created(create_named(name_a(name), Obj::Mutex { owner: me, count: (own != 0) as u32, abandoned: false }), sa)
}
unsafe extern "win64" fn CreateMutexW(sa: usize, own: Bool, name: *const u16) -> usize {
    let me = if own != 0 { tid() } else { 0 };
    super::kernelmore::created(create_named(name_w(name), Obj::Mutex { owner: me, count: (own != 0) as u32, abandoned: false }), sa)
}
pub(super) extern "win64" fn ReleaseMutex(h: usize) -> Bool {
    let me = tid();
    let r = with_obj(h, |o| match o {
        Obj::Mutex { owner, count, .. } => {
            if *owner != me {
                return Some(FALSE);
            }
            *count -= 1;
            if *count == 0 {
                *owner = 0;
            }
            Some(TRUE)
        }
        _ => None,
    });
    if r == Some(FALSE) {
        teb::set_last_error(ERROR_NOT_OWNER);
    }
    r.unwrap_or(FALSE)
}

/// Erst `signal` freigeben, dann auf `wait` warten
unsafe extern "win64" fn SignalObjectAndWait(signal: usize, wait: usize, ms: u32, alertable: Bool) -> u32 {
    const WAIT_FAILED: u32 = 0xFFFF_FFFF;
    enum Kind {
        Event,
        Mutex,
        Semaphore,
    }
    let kind = with_obj(signal, |o| match o {
        Obj::Event { .. } => Some(Kind::Event),
        Obj::Mutex { .. } => Some(Kind::Mutex),
        Obj::Semaphore { .. } => Some(Kind::Semaphore),
        _ => None,
    });
    let done = match kind {
        Some(Kind::Event) => SetEvent(signal),
        Some(Kind::Mutex) => ReleaseMutex(signal),
        Some(Kind::Semaphore) => ReleaseSemaphore(signal, 1, std::ptr::null_mut()),
        None => FALSE,
    };
    if done == FALSE {
        return WAIT_FAILED;
    }
    WaitForSingleObjectEx(wait, ms, alertable)
}

unsafe extern "win64" fn CreateSemaphoreA(sa: usize, initial: i32, max: i32, name: *const u8) -> usize {
    if max <= 0 || initial < 0 || initial > max {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    super::kernelmore::created(create_named(name_a(name), Obj::Semaphore { count: initial, max }), sa)
}
unsafe extern "win64" fn CreateSemaphoreW(sa: usize, initial: i32, max: i32, name: *const u16) -> usize {
    if max <= 0 || initial < 0 || initial > max {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    super::kernelmore::created(create_named(name_w(name), Obj::Semaphore { count: initial, max }), sa)
}
pub(super) unsafe extern "win64" fn ReleaseSemaphore(h: usize, n: i32, prev: *mut i32) -> Bool {
    let r = with_obj(h, |o| match o {
        Obj::Semaphore { count, max } => {
            if n <= 0 || *count + n > *max {
                return Some(FALSE);
            }
            if !prev.is_null() {
                *prev = *count;
            }
            *count += n;
            Some(TRUE)
        }
        _ => None,
    });
    if r == Some(FALSE) {
        teb::set_last_error(ERROR_TOO_MANY_POSTS);
    }
    r.unwrap_or(FALSE)
}

// ---- Neuere Schreibweise (…Ex): Eigenschaften als Bits ----------------------------------------

unsafe extern "win64" fn CreateEventExW(sa: usize, name: *const u16, flags: u32, _access: u32) -> usize {
    CreateEventW(sa, (flags & 1) as Bool, (flags & 2) as Bool, name) // MANUAL_RESET, INITIAL_SET
}
unsafe extern "win64" fn CreateEventExA(sa: usize, name: *const u8, flags: u32, _access: u32) -> usize {
    CreateEventA(sa, (flags & 1) as Bool, (flags & 2) as Bool, name)
}
unsafe extern "win64" fn CreateMutexExW(sa: usize, name: *const u16, flags: u32, _access: u32) -> usize {
    CreateMutexW(sa, (flags & 1) as Bool, name) // INITIAL_OWNER
}
unsafe extern "win64" fn CreateMutexExA(sa: usize, name: *const u8, flags: u32, _access: u32) -> usize {
    CreateMutexA(sa, (flags & 1) as Bool, name)
}
unsafe extern "win64" fn CreateSemaphoreExW(sa: usize, initial: i32, max: i32, name: *const u16, _flags: u32, _access: u32) -> usize {
    CreateSemaphoreW(sa, initial, max, name)
}
unsafe extern "win64" fn CreateSemaphoreExA(sa: usize, initial: i32, max: i32, name: *const u8, _flags: u32, _access: u32) -> usize {
    CreateSemaphoreA(sa, initial, max, name)
}

// ---- Threads ------------------------------------------------------------------------------

// Einstieg eines neuen Threads (SysV-ABI, aus Rust gerufen): sichert die callee-saved Register,
// legt den Stackzeiger in *slot ab und ruft `start(param)` mit Windows-ABI (rcx, 32 Byte
// Schattenbereich). `thread_exit_jump` kehrt von überall im Thread hierher zurück (ExitThread),
// ohne durch fremde Frames abzuwickeln – die PE-Frames tragen keine DWARF-Abwicklungsinfo.
#[unsafe(naked)]
unsafe extern "sysv64" fn thread_trampoline(_start: usize, _param: usize, _slot: *mut usize) -> u32 {
    std::arch::naked_asm!(
        "push rbp",
        "push rbx",
        "push r12",
        "push r13",
        "push r14",
        "push r15",
        "mov [rdx], rsp",
        "sub rsp, 40",
        "mov rcx, rsi",
        "call rdi",
        "add rsp, 40",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop rbx",
        "pop rbp",
        "ret",
    )
}

#[unsafe(naked)]
unsafe extern "sysv64" fn thread_exit_jump(_saved_rsp: usize, _code: u32) -> ! {
    std::arch::naked_asm!("mov rsp, rdi", "mov eax, esi", "pop r15", "pop r14", "pop r13", "pop r12", "pop rbx", "pop rbp", "ret",)
}

const DLL_THREAD_ATTACH: u32 = 2;
const DLL_THREAD_DETACH: u32 = 3;

fn tls_callbacks(reason: u32) {
    // Erst die DLLs (DllMain und ihre TLS-Callbacks), dann die EXE – wie Windows bei THREAD_ATTACH
    if reason == DLL_THREAD_ATTACH {
        crate::modules::thread_notify(reason);
    }
    if let Some(s) = crate::loader::THREAD_SETUP.get() {
        for &cb in &s.tls_callbacks {
            // SAFETY: Callback-Adressen wurden beim Laden geprüft (liegen im Image).
            unsafe { crate::wow::call_app(cb, &[s.base, reason as usize, 0]) };
        }
    }
    if reason == DLL_THREAD_DETACH {
        crate::modules::thread_notify(reason);
    }
}

fn thread_main(h: usize, start: usize, param: usize) {
    let tmpl = crate::loader::THREAD_SETUP.get().and_then(|s| s.tls_template.as_deref()).unwrap_or_default();
    let tls = crate::loader::new_tls_array(tmpl);
    if let Err(e) = teb::init_thread(tls) {
        eprintln!("nocta-pe: TEB für neuen Thread fehlgeschlagen: {e}");
        finish(h, 1);
        return;
    }
    SELF_HANDLE.with(|s| s.set(h));
    super::seh::init_thread_signals();
    let me = tid();
    // Thread-ID eintragen und ggf. auf ResumeThread warten (CREATE_SUSPENDED)
    {
        let mut g = table();
        if let Some(Obj::Thread { tid: t, .. }) = g.as_mut().unwrap().objs.get_mut(&h) {
            *t = me;
        }
        changed();
        loop {
            match g.as_ref().unwrap().objs.get(&h) {
                Some(Obj::Thread { suspend, .. }) if *suspend > 0 => g = CHANGED.wait(g).unwrap(),
                _ => break,
            }
        }
    }
    tls_callbacks(DLL_THREAD_ATTACH);
    let slot = EXIT_SLOT.with(|s| s.as_ptr());
    // 32-Bit-Programme (D-030): der Einstieg wechselt über start32 in den Kompatibilitätsmodus;
    // ExitThread springt wie bei 64 Bit zum gesicherten Stapel des Trampolins zurück.
    let (start, param) = if crate::wow::active() {
        crate::wow::thread();
        (start32 as *const () as usize, Box::into_raw(Box::new((start, param))) as usize)
    } else {
        (start, param)
    };
    // SAFETY: Führt den Thread-Code des Programms aus; `start` stammt vom Programm selbst.
    let code = unsafe { thread_trampoline(start, param, slot) };
    EXIT_SLOT.with(|s| s.set(0));
    super::kernel32::fls_thread_exit();
    tls_callbacks(DLL_THREAD_DETACH);
    teb::retire_tls();
    super::stdio::flush_all();
    finish(h, code);
}

/// Rückrufe des Programms in einem eigenen Thread ausführen (TEB, TLS und DLL-Meldungen wie bei
/// CreateThread)
pub(crate) fn spawn_app_thread(f: impl FnOnce() + Send + 'static) {
    let tmpl = crate::loader::THREAD_SETUP.get().and_then(|s| s.tls_template.clone()).unwrap_or_default();
    std::thread::Builder::new()
        .name("win-callback".into())
        .stack_size(1 << 20)
        .spawn(move || {
            if let Err(e) = teb::init_thread(crate::loader::new_tls_array(&tmpl)) {
                eprintln!("nocta-pe: TEB für Rückruf-Thread fehlgeschlagen: {e}");
                return;
            }
            super::seh::init_thread_signals();
            tls_callbacks(DLL_THREAD_ATTACH);
            f();
            super::kernel32::fls_thread_exit();
            tls_callbacks(DLL_THREAD_DETACH);
            teb::retire_tls();
        })
        .expect("nocta-pe: Thread für Rückruf");
}

/// OpenThread: weiteres Handle auf einen Thread dieses Prozesses
extern "win64" fn OpenThread(_access: u32, _inherit: Bool, id: u32) -> usize {
    let found = table().as_ref().unwrap().objs.iter().find(|(_, o)| matches!(o, Obj::Thread { tid, .. } if *tid == id)).map(|(h, _)| *h);
    let h = match found {
        Some(h) => Some(h),
        None if id == tid() => Some(current_thread_object()),
        None => None,
    };
    h.and_then(duplicate).unwrap_or_else(|| {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        0
    })
}

/// Einstieg eines 32-Bit-Threads: `arg` = Box mit (Startfunktion, Parameter)
extern "win64" fn start32(arg: usize) -> u32 {
    // SAFETY: von thread_main angelegt und nur hier verbraucht
    let (start, param) = *unsafe { Box::from_raw(arg as *mut (usize, usize)) };
    crate::wow::call32(start as u32, &[param as u32]) as u32
}

/// Thread beendet: Objekt signalisieren, besessene Mutexe als verlassen markieren.
fn finish(h: usize, code: u32) {
    let me = tid();
    let mut g = table();
    for o in g.as_mut().unwrap().objs.values_mut() {
        o.modify(true, |o| {
            if let Obj::Mutex { owner, count, abandoned } = o {
                if *owner == me {
                    (*owner, *count, *abandoned) = (0, 0, true);
                }
            }
            Some(())
        });
    }
    if let Some(Obj::Thread { done, code: c, .. }) = g.as_mut().unwrap().objs.get_mut(&h) {
        *done = true;
        *c = code;
    }
    changed();
    drop(g);
    forget(h);
}

fn create_thread(stack: usize, start: usize, param: usize, flags: u32, id_out: *mut u32) -> usize {
    if start == 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let suspend = (flags & CREATE_SUSPENDED != 0) as u32;
    let h = new_object(Obj::Thread { done: false, code: STILL_ACTIVE, suspend, tid: 0 });
    // Der laufende Thread hält selbst eine Referenz, auch wenn das Programm sein Handle gleich
    // schließt (Go tut das): GetCurrentThread und OpenThread brauchen das Objekt weiter
    table().as_mut().unwrap().refs.insert(h, 2);
    // Windows-Standard: 1 MiB Stack; kleinere Wünsche aufrunden
    let size = stack.max(1 << 20);
    let spawned = std::thread::Builder::new().name("win-thread".into()).stack_size(size).spawn(move || thread_main(h, start, param));
    if spawned.is_err() {
        forget(h);
        handles::close(h);
        teb::set_last_error(ERROR_NOT_ENOUGH_MEMORY);
        return 0;
    }
    // Thread-ID abwarten (Windows liefert sie sofort)
    let mut g = table();
    let id = loop {
        match g.as_ref().unwrap().objs.get(&h) {
            Some(Obj::Thread { tid: 0, done: false, .. }) => g = CHANGED.wait(g).unwrap(),
            Some(Obj::Thread { tid, .. }) => break *tid,
            _ => break 0,
        }
    };
    if !id_out.is_null() {
        // SAFETY: vom Programm übergebener Ausgabezeiger.
        unsafe { *id_out = id };
    }
    h
}

unsafe extern "win64" fn CreateThread(_sa: usize, stack: usize, start: usize, param: usize, flags: u32, id: *mut u32) -> usize {
    create_thread(stack, start, param, flags, id)
}

/// FreeLibrary, dann ExitThread (für Threads, die in einer DLL laufen)
extern "win64" fn FreeLibraryAndExitThread(module: usize, code: u32) -> ! {
    if module != 0 {
        crate::modules::free(module);
    }
    ExitThread(code)
}
pub(super) extern "win64" fn ExitThread(code: u32) -> ! {
    let saved = EXIT_SLOT.with(|s| s.get());
    if saved == 0 {
        // Hauptthread: ohne eigene Rückkehradresse beenden wir den Prozess (KI-PE-006).
        super::kernel32::ExitProcess(code)
    }
    // SAFETY: `saved` ist der von thread_trampoline gesicherte Stackzeiger dieses Threads.
    unsafe { thread_exit_jump(saved, code) }
}

unsafe extern "win64" fn GetExitCodeThread(h: usize, out: *mut u32) -> Bool {
    match with_obj(h, |o| match o {
        Obj::Thread { done, code, .. } => Some(if *done { *code } else { STILL_ACTIVE }),
        _ => None,
    }) {
        Some(c) if !out.is_null() => {
            *out = c;
            TRUE
        }
        _ => FALSE,
    }
}

extern "win64" fn ResumeThread(h: usize) -> u32 {
    // Hauptthread eines mit CREATE_SUSPENDED gestarteten Kindes
    if let Some((pid, ..)) = process_state(h) {
        return super::process::resume(pid);
    }
    with_obj(h, |o| match o {
        Obj::Thread { suspend: s @ 1.., .. } => {
            *s -= 1;
            Some(*s + 1)
        }
        Obj::Thread { .. } => Some(0),
        _ => None,
    })
    .map(|n| if n == 0 { super::suspend::resume(h).unwrap_or(0) } else { n })
    .unwrap_or(u32::MAX)
}

/// SuspendThread für einen Thread, der mit CREATE_SUSPENDED noch wartet: Zähler erhöhen, bisheriger
/// Stand zurück. None: Er läuft schon.
pub(super) fn suspend_unstarted(h: usize) -> Option<u32> {
    with_obj(h, |o| match o {
        Obj::Thread { suspend: s @ 1.., .. } => {
            *s += 1;
            Some(*s - 1)
        }
        _ => None,
    })
}

pub(super) extern "win64" fn GetThreadId(h: usize) -> u32 {
    if h == CURRENT_THREAD {
        return tid();
    }
    with_obj(h, |o| match o {
        Obj::Thread { tid, .. } => Some(*tid),
        _ => None,
    })
    .unwrap_or(0)
}

extern "win64" fn SwitchToThread() -> Bool {
    unsafe { libc::sched_yield() };
    TRUE
}

// msvcrt: _beginthreadex / _endthreadex / _beginthread
unsafe extern "win64" fn _beginthreadex(_sa: usize, stack: u32, start: usize, arg: usize, flags: u32, id: *mut u32) -> usize {
    let h = create_thread(stack as usize, start, arg, flags, id);
    if h == 0 {
        super::msvcrt::set_errno_pub(libc::EAGAIN);
    }
    h
}
extern "win64" fn _endthreadex(code: u32) -> ! {
    ExitThread(code)
}

/// Startadresse und Argument für `_beginthread` (Aufrufkonvention __cdecl)
struct Begin(usize, usize);
extern "win64" fn begin_thread(b: usize) -> u32 {
    // SAFETY: von _beginthread angelegt, genau einmal übernommen
    let b = unsafe { Box::from_raw(b as *mut Begin) };
    // SAFETY: Startroutine des Programms mit einem Argument
    unsafe { crate::wow::call_app(b.0, &[b.1]) };
    0
}
/// Anders als bei _beginthreadex gehört das Handle dem Thread und wird mit ihm geschlossen
unsafe extern "win64" fn _beginthread(start: usize, stack: u32, arg: usize) -> usize {
    if crate::wow::active() {
        // 32 Bit: __cdecl statt __stdcall ist egal, call32 setzt den Stapel danach zurück
        return _beginthreadex(0, stack, start, arg, 0, std::ptr::null_mut());
    }
    let b = Box::into_raw(Box::new(Begin(start, arg)));
    let h = _beginthreadex(0, stack, begin_thread as *const () as usize, b as usize, 0, std::ptr::null_mut());
    if h == 0 {
        drop(Box::from_raw(b));
        return usize::MAX; // -1
    }
    h
}
extern "win64" fn _endthread() -> ! {
    ExitThread(0)
}

// ---- SRW-Sperren -------------------------------------------------------------------------

/// Holt (oder legt an) das Objekt hinter einem zeigergroßen, mit 0 initialisierten Feld.
unsafe fn lazy<T>(word: *mut usize, make: impl FnOnce() -> T) -> &'static T {
    if crate::wow::active() {
        // 32-Bit-Programme: das Wort ist 4 Byte groß, unsere Objekte liegen unter 2 GiB
        let a = &*(word as *const std::sync::atomic::AtomicU32);
        let cur = a.load(Ordering::Acquire);
        if cur != 0 {
            return &*(cur as usize as *const T);
        }
        let fresh = Box::into_raw(Box::new(make())) as usize;
        return match a.compare_exchange(0, fresh as u32, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => &*(fresh as *const T),
            Err(other) => {
                drop(Box::from_raw(fresh as *mut T));
                &*(other as usize as *const T)
            }
        };
    }
    let a = &*(word as *const AtomicUsize);
    let cur = a.load(Ordering::Acquire);
    if cur != 0 {
        return &*(cur as *const T);
    }
    let fresh = Box::into_raw(Box::new(make())) as usize;
    match a.compare_exchange(0, fresh, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => &*(fresh as *const T),
        Err(other) => {
            drop(Box::from_raw(fresh as *mut T));
            &*(other as *const T)
        }
    }
}

struct RwLock(std::cell::UnsafeCell<libc::pthread_rwlock_t>);
// SAFETY: pthread_rwlock_t ist für gleichzeitigen Zugriff aus mehreren Threads gebaut.
unsafe impl Sync for RwLock {}

unsafe fn srw(l: *mut usize) -> *mut libc::pthread_rwlock_t {
    lazy(l, || RwLock(std::cell::UnsafeCell::new(libc::PTHREAD_RWLOCK_INITIALIZER))).0.get()
}

pub(super) unsafe extern "win64" fn InitializeSRWLock(l: *mut usize) {
    crate::wow::put_ptr(l as *mut u8, 0);
}
pub(super) unsafe extern "win64" fn AcquireSRWLockExclusive(l: *mut usize) {
    libc::pthread_rwlock_wrlock(srw(l));
}
pub(super) unsafe extern "win64" fn AcquireSRWLockShared(l: *mut usize) {
    libc::pthread_rwlock_rdlock(srw(l));
}
unsafe extern "win64" fn TryAcquireSRWLockExclusive(l: *mut usize) -> u8 {
    (libc::pthread_rwlock_trywrlock(srw(l)) == 0) as u8
}
unsafe extern "win64" fn TryAcquireSRWLockShared(l: *mut usize) -> u8 {
    (libc::pthread_rwlock_tryrdlock(srw(l)) == 0) as u8
}
pub(super) unsafe extern "win64" fn ReleaseSRWLockExclusive(l: *mut usize) {
    libc::pthread_rwlock_unlock(srw(l));
}
pub(super) unsafe extern "win64" fn ReleaseSRWLockShared(l: *mut usize) {
    libc::pthread_rwlock_unlock(srw(l));
}

// ---- Bedingungsvariablen -------------------------------------------------------------------

struct Cv {
    seq: Mutex<u64>,
    cond: Condvar,
}

unsafe fn cv(c: *mut usize) -> &'static Cv {
    lazy(c, || Cv { seq: Mutex::new(0), cond: Condvar::new() })
}

/// Wartet auf ein Wecken; `unlock`/`relock` geben die Sperre des Programms frei bzw. nehmen sie
/// wieder. Die interne Sperre wird vor dem Freigeben genommen, so geht kein Wecken verloren.
fn cv_sleep(c: &Cv, ms: u32, unlock: impl FnOnce(), relock: impl FnOnce()) -> Bool {
    let g = c.seq.lock().unwrap();
    let start = *g;
    unlock();
    let deadline = (ms != INFINITE).then(|| Instant::now() + Duration::from_millis(ms as u64));
    let mut g = g;
    let mut timed_out = false;
    while *g == start {
        match deadline {
            None => g = c.cond.wait(g).unwrap(),
            Some(d) => {
                let now = Instant::now();
                if now >= d {
                    timed_out = true;
                    break;
                }
                g = c.cond.wait_timeout(g, d - now).unwrap().0;
            }
        }
    }
    drop(g);
    relock();
    if timed_out {
        teb::set_last_error(ERROR_TIMEOUT);
        FALSE
    } else {
        TRUE
    }
}

unsafe extern "win64" fn InitializeConditionVariable(c: *mut usize) {
    crate::wow::put_ptr(c as *mut u8, 0);
}
unsafe extern "win64" fn WakeConditionVariable(c: *mut usize) {
    let c = cv(c);
    *c.seq.lock().unwrap() += 1;
    c.cond.notify_one();
}
unsafe extern "win64" fn WakeAllConditionVariable(c: *mut usize) {
    let c = cv(c);
    *c.seq.lock().unwrap() += 1;
    c.cond.notify_all();
}
unsafe extern "win64" fn SleepConditionVariableCS(c: *mut usize, cs: *mut usize, ms: u32) -> Bool {
    let m = crate::wow::get_ptr(cs as *const u8) as *mut libc::pthread_mutex_t;
    cv_sleep(cv(c), ms, || unsafe { libc::pthread_mutex_unlock(m) }.ignore(), || unsafe { libc::pthread_mutex_lock(m) }.ignore())
}
unsafe extern "win64" fn SleepConditionVariableSRW(c: *mut usize, l: *mut usize, ms: u32, flags: u32) -> Bool {
    const CONDITION_VARIABLE_LOCKMODE_SHARED: u32 = 1;
    let rw = srw(l);
    let shared = flags & CONDITION_VARIABLE_LOCKMODE_SHARED != 0;
    cv_sleep(
        cv(c),
        ms,
        || unsafe { libc::pthread_rwlock_unlock(rw) }.ignore(),
        || if shared { unsafe { libc::pthread_rwlock_rdlock(rw) } } else { unsafe { libc::pthread_rwlock_wrlock(rw) } }.ignore(),
    )
}

trait Ignore {
    fn ignore(self);
}
impl Ignore for i32 {
    fn ignore(self) {}
}

pub fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        WaitForSingleObject,
        WaitForSingleObjectEx,
        WaitForMultipleObjects,
        WaitForMultipleObjectsEx,
        CreateEventExW,
        CreateEventExA,
        CreateMutexExW,
        CreateMutexExA,
        CreateSemaphoreExW,
        CreateSemaphoreExA,
        CreateEventA,
        CreateEventW,
        SetEvent,
        SignalObjectAndWait,
        PulseEvent,
        ResetEvent,
        CreateMutexA,
        CreateMutexW,
        OpenMutexW,
        OpenMutexA,
        OpenEventW,
        OpenEventA,
        OpenSemaphoreW,
        OpenSemaphoreA,
        ReleaseMutex,
        SleepEx,
        OpenThread,
        QueueUserAPC,
        CreateSemaphoreA,
        CreateSemaphoreW,
        CreateWaitableTimerW,
        CreateWaitableTimerA,
        CreateWaitableTimerExW,
        OpenWaitableTimerW,
        SetWaitableTimer,
        SetWaitableTimerEx,
        CancelWaitableTimer,
        ReleaseSemaphore,
        CreateThread,
        ExitThread,
        FreeLibraryAndExitThread,
        GetExitCodeThread,
        ResumeThread,
        GetThreadId,
        SwitchToThread,
        InitializeSRWLock,
        AcquireSRWLockExclusive,
        AcquireSRWLockShared,
        TryAcquireSRWLockExclusive,
        TryAcquireSRWLockShared,
        ReleaseSRWLockExclusive,
        ReleaseSRWLockShared,
        InitializeConditionVariable,
        WakeConditionVariable,
        WakeAllConditionVariable,
        SleepConditionVariableCS,
        SleepConditionVariableSRW,
    ]
}

pub fn msvcrt_exports() -> ExportTable {
    vec![
        ("_beginthreadex", _beginthreadex as *const () as usize),
        ("_endthreadex", _endthreadex as *const () as usize),
        ("_beginthread", _beginthread as *const () as usize),
        ("_endthread", _endthread as *const () as usize),
    ]
}
