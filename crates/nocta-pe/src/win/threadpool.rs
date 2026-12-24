#![allow(non_snake_case)]
//! kernel32: Threadvorrat (Arbeit, Zeitgeber, Warten, Aufräumgruppen) und Zeitgeber-Warteschlangen.
//!
//! Quellen: Microsoft-Dokumentation „Thread Pools“, „CreateThreadpoolWork“, „SetThreadpoolTimer“,
//! „SetThreadpoolWait“, „CloseThreadpoolCleanupGroupMembers“, „CreateTimerQueueTimer“; Aufbau von
//! TP_CALLBACK_ENVIRON aus Microsofts Rust-Kiste `windows`.
//!
//! Ein gemeinsamer Vorrat von Threads für alle: Wartet ein Auftrag und kein Thread ist frei, kommt
//! einer hinzu; nach zehn Sekunden ohne Arbeit geht er wieder. Eigene Vorräte (CreateThreadpool)
//! begrenzen nichts, ihre Aufträge laufen im gemeinsamen (KI-PE-068).

use super::sync;
use crate::{teb, wow};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

type Bool = i32;
const FALSE: Bool = 0;
const TRUE: Bool = 1;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_IO_PENDING: u32 = 997;

/// Obergrenze, wie sie Windows für einen Vorrat vorgibt
const MAX_THREADS: usize = 500;
const IDLE: Duration = Duration::from_secs(10);

fn err(e: u32) -> Bool {
    teb::set_last_error(e);
    FALSE
}

// ---- Arbeiter ----------------------------------------------------------------------------------

type Job = Box<dyn FnOnce() + Send>;
#[derive(Default)]
struct Pool {
    jobs: VecDeque<Job>,
    idle: usize,
    threads: usize,
}
static POOL: Mutex<Pool> = Mutex::new(Pool { jobs: VecDeque::new(), idle: 0, threads: 0 });
static POOL_CV: Condvar = Condvar::new();

fn worker() {
    let mut p = POOL.lock().unwrap();
    loop {
        if let Some(job) = p.jobs.pop_front() {
            drop(p);
            job();
            p = POOL.lock().unwrap();
            continue;
        }
        p.idle += 1;
        let (g, late) = POOL_CV.wait_timeout_while(p, IDLE, |p| p.jobs.is_empty()).unwrap();
        p = g;
        p.idle -= 1;
        if late.timed_out() && p.jobs.is_empty() {
            p.threads -= 1;
            return;
        }
    }
}
/// Auftrag an den Vorrat geben
pub(super) fn run(job: impl FnOnce() + Send + 'static) {
    let mut p = POOL.lock().unwrap();
    p.jobs.push_back(Box::new(job));
    if p.jobs.len() > p.idle && p.threads < MAX_THREADS {
        p.threads += 1;
        drop(p);
        sync::spawn_app_thread(worker);
    } else {
        POOL_CV.notify_one();
    }
}

// ---- Objekte -----------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Einmaliger Rückruf ohne eigenes Objekt (TrySubmitThreadpoolCallback)
    Simple,
    Work,
    Timer,
    Wait,
    /// CreateTimerQueueTimer: Rückruf (Parameter, TRUE)
    Queue,
}

#[derive(Default)]
struct State {
    /// eingereiht, aber noch nicht begonnen
    pending: usize,
    running: usize,
    /// Zählt jedes Verwerfen; ältere Aufträge erkennen sich daran als überholt
    epoch: u64,
    /// Zeitgeber gestellt bzw. Warten im Gang
    armed: bool,
    /// Event, das den Wartethread beendet
    stop: usize,
}

struct Item {
    id: usize,
    kind: Kind,
    f: usize,
    ctx: usize,
    group: usize,
    /// PTP_CLEANUP_GROUP_CANCEL_CALLBACK und PTP_SIMPLE_CALLBACK zum Abschluss
    canceled: usize,
    finished: usize,
    st: Mutex<State>,
    cv: Condvar,
}

static ITEMS: Mutex<Option<HashMap<usize, Arc<Item>>>> = Mutex::new(None);

/// Undurchsichtige Zeiger; so klein, dass sie auch in 32-Bit-Programmen passen
fn new_id() -> usize {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x5450_0010);
    NEXT.fetch_add(16, std::sync::atomic::Ordering::Relaxed)
}
fn item(id: usize) -> Option<Arc<Item>> {
    ITEMS.lock().unwrap().as_ref().and_then(|m| m.get(&id).cloned())
}

/// TP_CALLBACK_ENVIRON: Version, Vorrat, Gruppe, Abbruchrückruf, DLL, Kontext, Abschlussrückruf
unsafe fn create(kind: Kind, f: usize, ctx: usize, env: *const u8) -> Option<Arc<Item>> {
    if f == 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return None;
    }
    let field = |i: usize| if env.is_null() { 0 } else { wow::get_ptr(env.add(i * wow::ptr_size())) };
    let it = Arc::new(Item {
        id: new_id(),
        kind,
        f,
        ctx,
        group: field(2),
        canceled: field(3),
        finished: field(6),
        st: Mutex::new(State::default()),
        cv: Condvar::new(),
    });
    ITEMS.lock().unwrap().get_or_insert_with(HashMap::new).insert(it.id, it.clone());
    Some(it)
}

/// Was nach dem Ende des Rückrufs geschehen soll (…WhenCallbackReturns)
enum After {
    Event(usize),
    Semaphore(usize, i32),
    Mutex(usize),
    Section(usize),
    Library(usize),
}
thread_local! {
    static AFTER: RefCell<Vec<After>> = const { RefCell::new(Vec::new()) };
    /// Laufendes Objekt; None nach DisassociateCurrentThreadFromCallback
    static CURRENT: RefCell<Option<Arc<Item>>> = const { RefCell::new(None) };
    static INSTANCE: Cell<usize> = const { Cell::new(0) };
}

fn leave(it: &Item) {
    it.st.lock().unwrap().running -= 1;
    it.cv.notify_all();
}

/// Rückruf einreihen; `extra` ist das Ergebnis eines Wartens
fn submit(it: &Arc<Item>, extra: usize) {
    let epoch = {
        let mut s = it.st.lock().unwrap();
        s.pending += 1;
        s.epoch
    };
    let it = it.clone();
    run(move || {
        {
            let mut s = it.st.lock().unwrap();
            // Verworfen; `pending` steht dafür schon auf 0
            if s.epoch != epoch {
                return;
            }
            s.pending -= 1;
            s.running += 1;
        }
        CURRENT.with(|c| *c.borrow_mut() = Some(it.clone()));
        let inst = INSTANCE.with(|i| {
            if i.get() == 0 {
                i.set(new_id());
            }
            i.get()
        });
        let args = match it.kind {
            Kind::Simple => vec![inst, it.ctx],
            Kind::Work | Kind::Timer => vec![inst, it.ctx, it.id],
            Kind::Wait => vec![inst, it.ctx, it.id, extra],
            Kind::Queue => vec![it.ctx, 1],
        };
        // SAFETY: Rückrufe des Programms mit den dokumentierten Argumenten
        unsafe {
            wow::call_app(it.f, &args);
            if it.finished != 0 {
                wow::call_app(it.finished, &[inst, it.ctx]);
            }
        }
        for a in AFTER.with(|a| std::mem::take(&mut *a.borrow_mut())) {
            // SAFETY: vom Programm im Rückruf übergebene Objekte
            unsafe {
                match a {
                    After::Event(h) => {
                        sync::set_event(h, true);
                    }
                    After::Semaphore(h, n) => {
                        sync::ReleaseSemaphore(h, n, std::ptr::null_mut());
                    }
                    After::Mutex(h) => {
                        sync::ReleaseMutex(h);
                    }
                    After::Section(cs) => super::kernel32::LeaveCriticalSection(cs as *mut usize),
                    After::Library(m) => {
                        super::crtmisc::FreeLibrary(m);
                    }
                }
            }
        }
        if it.kind == Kind::Simple {
            forget(it.id);
        }
        if CURRENT.with(|c| c.borrow_mut().take()).is_some() {
            leave(&it);
        }
    });
}

/// Wartet auf laufende Rückrufe, auf Wunsch ohne die noch nicht begonnenen; liefert, ob welche
/// verworfen wurden
fn finish(it: &Item, cancel: bool) -> bool {
    let mut s = it.st.lock().unwrap();
    let dropped = cancel && s.pending > 0;
    if cancel {
        s.epoch += 1;
        s.pending = 0;
    }
    while s.pending + s.running > 0 {
        s = it.cv.wait(s).unwrap();
    }
    dropped
}
fn forget(id: usize) -> Option<Arc<Item>> {
    ITEMS.lock().unwrap().as_mut().and_then(|m| m.remove(&id))
}
/// Zeitgeber bzw. Warten abstellen
fn disarm(it: &Item) -> bool {
    let mut s = it.st.lock().unwrap();
    if s.stop != 0 {
        sync::set_event(s.stop, true);
        s.stop = 0;
    }
    std::mem::replace(&mut s.armed, false)
}
extern "win64" fn CloseThreadpoolWork(id: usize) {
    if let Some(it) = forget(id) {
        disarm(&it);
    }
}

// ---- Arbeit ------------------------------------------------------------------------------------

unsafe extern "win64" fn CreateThreadpoolWork(f: usize, ctx: usize, env: *const u8) -> usize {
    create(Kind::Work, f, ctx, env).map_or(0, |i| i.id)
}
extern "win64" fn SubmitThreadpoolWork(w: usize) {
    if let Some(it) = item(w) {
        submit(&it, 0);
    }
}
unsafe extern "win64" fn TrySubmitThreadpoolCallback(f: usize, ctx: usize, env: *const u8) -> Bool {
    let Some(it) = create(Kind::Simple, f, ctx, env) else { return FALSE };
    submit(&it, 0);
    TRUE
}
extern "win64" fn WaitForThreadpoolWorkCallbacks(w: usize, cancel: Bool) {
    if let Some(it) = item(w) {
        finish(&it, cancel != FALSE);
    }
}
unsafe extern "win64" fn QueueUserWorkItem(f: usize, ctx: usize, _flags: u32) -> Bool {
    if f == 0 {
        return err(ERROR_INVALID_PARAMETER);
    }
    run(move || {
        // SAFETY: LPTHREAD_START_ROUTINE des Programms
        unsafe { wow::call_app(f, &[ctx]) };
    });
    TRUE
}

// ---- Zeitgeber ---------------------------------------------------------------------------------

struct Alarm {
    at: Instant,
    period: Duration,
    it: Arc<Item>,
}
#[derive(Default)]
struct Clock {
    alarms: Vec<Alarm>,
    started: bool,
}
static CLOCK: Mutex<Clock> = Mutex::new(Clock { alarms: Vec::new(), started: false });
static CLOCK_CV: Condvar = Condvar::new();

/// Ein Thread schläft bis zum nächsten Zeitpunkt; die Rückrufe laufen im Vorrat
fn clock() {
    let mut c = CLOCK.lock().unwrap();
    loop {
        let now = Instant::now();
        let mut due = Vec::new();
        c.alarms.retain_mut(|a| {
            let mut s = a.it.st.lock().unwrap();
            if !s.armed {
                return false;
            }
            if a.at > now {
                return true;
            }
            due.push(a.it.clone());
            if a.period.is_zero() {
                s.armed = false;
                return false;
            }
            // Verpasste Takte holt Windows nicht einzeln nach
            a.at = (a.at + a.period).max(now);
            true
        });
        for it in due {
            submit(&it, 0);
        }
        let next = c.alarms.iter().map(|a| a.at).min();
        c = match next {
            Some(t) => CLOCK_CV.wait_timeout(c, t.saturating_duration_since(Instant::now())).unwrap().0,
            None => CLOCK_CV.wait(c).unwrap(),
        };
    }
}
/// Liefert, ob der Zeitgeber vorher schon gestellt war
fn arm(it: &Arc<Item>, due: Option<Duration>, period: Duration) -> bool {
    let mut c = CLOCK.lock().unwrap();
    c.alarms.retain(|a| a.it.id != it.id);
    let was = std::mem::replace(&mut it.st.lock().unwrap().armed, due.is_some());
    if let Some(d) = due {
        c.alarms.push(Alarm { at: Instant::now() + d, period, it: it.clone() });
        if !std::mem::replace(&mut c.started, true) {
            std::thread::spawn(clock);
        }
    }
    CLOCK_CV.notify_one();
    was
}
/// FILETIME: negativ = Abstand, sonst Zeitpunkt in UTC (100 ns seit 1601); NULL = abstellen
unsafe fn due_time(p: *const i64) -> Option<Duration> {
    if p.is_null() {
        return None;
    }
    let t = p.read_unaligned();
    let ticks = if t <= 0 {
        t.unsigned_abs()
    } else {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        (t as u64).saturating_sub(now.as_nanos() as u64 / 100 + 116_444_736_000_000_000)
    };
    Some(Duration::from_nanos(ticks.saturating_mul(100)).min(Duration::from_secs(86400 * 365 * 100)))
}
unsafe extern "win64" fn CreateThreadpoolTimer(f: usize, ctx: usize, env: *const u8) -> usize {
    create(Kind::Timer, f, ctx, env).map_or(0, |i| i.id)
}
unsafe extern "win64" fn SetThreadpoolTimerEx(t: usize, due: *const i64, period: u32, _window: u32) -> Bool {
    let Some(it) = item(t) else { return err(ERROR_INVALID_HANDLE) };
    arm(&it, due_time(due), Duration::from_millis(period as u64)) as Bool
}
unsafe extern "win64" fn SetThreadpoolTimer(t: usize, due: *const i64, period: u32, window: u32) {
    SetThreadpoolTimerEx(t, due, period, window);
}
extern "win64" fn IsThreadpoolTimerSet(t: usize) -> Bool {
    item(t).is_some_and(|it| it.st.lock().unwrap().armed) as Bool
}

// ---- Warten auf Objekte ------------------------------------------------------------------------

unsafe extern "win64" fn CreateThreadpoolWait(f: usize, ctx: usize, env: *const u8) -> usize {
    create(Kind::Wait, f, ctx, env).map_or(0, |i| i.id)
}
/// Ein Signal, ein Rückruf; für das nächste stellt das Programm erneut
unsafe extern "win64" fn SetThreadpoolWaitEx(w: usize, h: usize, timeout: *const i64, _reserved: usize) -> Bool {
    let Some(it) = item(w) else { return err(ERROR_INVALID_HANDLE) };
    let was = disarm(&it) as Bool;
    if h == 0 {
        return was;
    }
    let Some(h) = sync::duplicate(h) else { return err(ERROR_INVALID_HANDLE) };
    let ms = due_time(timeout).map_or(u32::MAX, |d| d.as_micros().div_ceil(1000).min(u32::MAX as u128 - 1) as u32);
    let stop = sync::create_event(true, false);
    {
        let mut s = it.st.lock().unwrap();
        s.armed = true;
        s.stop = stop;
    }
    run(move || {
        let r = sync::wait(&[stop, h], false, ms);
        let mine = {
            let mut s = it.st.lock().unwrap();
            let mine = s.stop == stop;
            if mine {
                s.stop = 0;
                s.armed = false;
            }
            mine
        };
        // TP_WAIT_RESULT: WAIT_OBJECT_0 oder WAIT_TIMEOUT
        if mine && r != 0 {
            submit(&it, if r == 0x102 { 0x102 } else { 0 });
        }
        super::handles::close(stop);
        super::handles::close(h);
    });
    was
}
unsafe extern "win64" fn SetThreadpoolWait(w: usize, h: usize, timeout: *const i64) {
    SetThreadpoolWaitEx(w, h, timeout, 0);
}

// ---- Vorräte und Aufräumgruppen ----------------------------------------------------------------

extern "win64" fn CreateThreadpool(_reserved: usize) -> usize {
    new_id()
}
extern "win64" fn CloseThreadpool(_pool: usize) {}
extern "win64" fn SetThreadpoolThreadMaximum(_pool: usize, _n: u32) {}
extern "win64" fn SetThreadpoolThreadMinimum(_pool: usize, _n: u32) -> Bool {
    TRUE
}
extern "win64" fn CreateThreadpoolCleanupGroup() -> usize {
    new_id()
}
extern "win64" fn CloseThreadpoolCleanupGroup(_group: usize) {}
/// Alle Mitglieder abstellen, abwarten und freigeben
extern "win64" fn CloseThreadpoolCleanupGroupMembers(group: usize, cancel: Bool, ctx: usize) {
    let members: Vec<_> = match ITEMS.lock().unwrap().as_ref() {
        Some(m) if group != 0 => m.values().filter(|i| i.group == group).cloned().collect(),
        _ => return,
    };
    for it in members {
        disarm(&it);
        if finish(&it, cancel != FALSE) && it.canceled != 0 {
            // SAFETY: Rückruf des Programms (Objektkontext, Aufräumkontext)
            unsafe { wow::call_app(it.canceled, &[it.ctx, ctx]) };
        }
        forget(it.id);
    }
}

// ---- Im Rückruf --------------------------------------------------------------------------------

fn after(a: After) {
    AFTER.with(|l| l.borrow_mut().push(a));
}
extern "win64" fn SetEventWhenCallbackReturns(_instance: usize, h: usize) {
    after(After::Event(h));
}
extern "win64" fn ReleaseSemaphoreWhenCallbackReturns(_instance: usize, h: usize, n: u32) {
    after(After::Semaphore(h, n as i32));
}
extern "win64" fn ReleaseMutexWhenCallbackReturns(_instance: usize, h: usize) {
    after(After::Mutex(h));
}
extern "win64" fn LeaveCriticalSectionWhenCallbackReturns(_instance: usize, cs: usize) {
    after(After::Section(cs));
}
extern "win64" fn FreeLibraryWhenCallbackReturns(_instance: usize, module: usize) {
    after(After::Library(module));
}
/// Der Vorrat wächst von selbst, ein Thread für andere Aufträge ist also immer da
extern "win64" fn CallbackMayRunLong(_instance: usize) -> Bool {
    TRUE
}
extern "win64" fn DisassociateCurrentThreadFromCallback(_instance: usize) {
    if let Some(it) = CURRENT.with(|c| c.borrow_mut().take()) {
        leave(&it);
    }
}

// ---- Zeitgeber-Warteschlangen ------------------------------------------------------------------

/// Zeitgeber einer Warteschlange merken sie sich in `group`; 0 ist die des Systems
static QUEUES: Mutex<Vec<usize>> = Mutex::new(Vec::new());

extern "win64" fn CreateTimerQueue() -> usize {
    let id = new_id();
    QUEUES.lock().unwrap().push(id);
    id
}
unsafe extern "win64" fn CreateTimerQueueTimer(out: *mut u8, q: usize, f: usize, ctx: usize, due: u32, period: u32, _flags: u32) -> Bool {
    if out.is_null() || f == 0 {
        return err(ERROR_INVALID_PARAMETER);
    }
    if q != 0 && !QUEUES.lock().unwrap().contains(&q) {
        return err(ERROR_INVALID_HANDLE);
    }
    let it = Arc::new(Item {
        id: new_id(),
        kind: Kind::Queue,
        f,
        ctx,
        group: q,
        canceled: 0,
        finished: 0,
        st: Mutex::new(State::default()),
        cv: Condvar::new(),
    });
    ITEMS.lock().unwrap().get_or_insert_with(HashMap::new).insert(it.id, it.clone());
    // Erst das Handle, dann der erste Rückruf: der darf es schon benutzen
    wow::put_ptr(out, it.id);
    arm(&it, (due != u32::MAX).then(|| Duration::from_millis(due as u64)), Duration::from_millis(period as u64));
    TRUE
}
fn queue_timer(t: usize) -> Option<Arc<Item>> {
    item(t).filter(|i| i.kind == Kind::Queue)
}
extern "win64" fn ChangeTimerQueueTimer(_q: usize, t: usize, due: u32, period: u32) -> Bool {
    let Some(it) = queue_timer(t) else { return err(ERROR_INVALID_HANDLE) };
    arm(&it, (due != u32::MAX).then(|| Duration::from_millis(due as u64)), Duration::from_millis(period as u64));
    TRUE
}
/// Abschluss: INVALID_HANDLE_VALUE wartet, ein Event wird danach gesetzt, NULL kehrt sofort zurück
/// (ERROR_IO_PENDING, solange Rückrufe laufen)
fn delete(items: Vec<Arc<Item>>, event: usize) -> Bool {
    for it in &items {
        disarm(it);
        forget(it.id);
    }
    if event == usize::MAX || wow::active() && event as u32 == u32::MAX {
        items.iter().for_each(|it| {
            finish(it, true);
        });
        return TRUE;
    }
    let busy = items.iter().any(|it| {
        let s = it.st.lock().unwrap();
        s.pending + s.running > 0
    });
    if !busy {
        if event != 0 {
            sync::set_event(event, true);
        }
        return TRUE;
    }
    std::thread::spawn(move || {
        items.iter().for_each(|it| {
            finish(it, false);
        });
        if event != 0 {
            sync::set_event(event, true);
        }
    });
    err(ERROR_IO_PENDING)
}
extern "win64" fn DeleteTimerQueueTimer(_q: usize, t: usize, event: usize) -> Bool {
    let Some(it) = queue_timer(t) else { return err(ERROR_INVALID_HANDLE) };
    delete(vec![it], event)
}
extern "win64" fn DeleteTimerQueueEx(q: usize, event: usize) -> Bool {
    {
        let mut g = QUEUES.lock().unwrap();
        let Some(i) = g.iter().position(|x| *x == q) else { return err(ERROR_INVALID_HANDLE) };
        g.swap_remove(i);
    }
    let all: Vec<_> =
        ITEMS.lock().unwrap().iter().flat_map(|m| m.values()).filter(|i| i.kind == Kind::Queue && i.group == q).cloned().collect();
    delete(all, event)
}
extern "win64" fn DeleteTimerQueue(q: usize) -> Bool {
    DeleteTimerQueueEx(q, 0)
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut v: super::ExportTable = t![
        CreateThreadpoolWork,
        SubmitThreadpoolWork,
        CloseThreadpoolWork,
        TrySubmitThreadpoolCallback,
        WaitForThreadpoolWorkCallbacks,
        QueueUserWorkItem,
        CreateThreadpoolTimer,
        SetThreadpoolTimer,
        SetThreadpoolTimerEx,
        IsThreadpoolTimerSet,
        CreateThreadpoolWait,
        SetThreadpoolWait,
        SetThreadpoolWaitEx,
        CreateThreadpool,
        CloseThreadpool,
        SetThreadpoolThreadMaximum,
        SetThreadpoolThreadMinimum,
        CreateThreadpoolCleanupGroup,
        CloseThreadpoolCleanupGroup,
        CloseThreadpoolCleanupGroupMembers,
        SetEventWhenCallbackReturns,
        ReleaseSemaphoreWhenCallbackReturns,
        ReleaseMutexWhenCallbackReturns,
        LeaveCriticalSectionWhenCallbackReturns,
        FreeLibraryWhenCallbackReturns,
        CallbackMayRunLong,
        DisassociateCurrentThreadFromCallback,
        CreateTimerQueue,
        CreateTimerQueueTimer,
        ChangeTimerQueueTimer,
        DeleteTimerQueueTimer,
        DeleteTimerQueueEx,
        DeleteTimerQueue
    ];
    // Gleiches Verhalten unter mehreren Namen
    v.extend([
        ("CloseThreadpoolTimer", CloseThreadpoolWork as *const () as usize),
        ("CloseThreadpoolWait", CloseThreadpoolWork as *const () as usize),
        ("WaitForThreadpoolTimerCallbacks", WaitForThreadpoolWorkCallbacks as *const () as usize),
        ("WaitForThreadpoolWaitCallbacks", WaitForThreadpoolWorkCallbacks as *const () as usize),
    ]);
    v
}
