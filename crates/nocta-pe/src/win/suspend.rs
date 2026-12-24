//! SuspendThread, ResumeThread, GetThreadContext und SetThreadContext für Threads dieses Prozesses.
//!
//! Quellen: Microsoft-Dokumentation der Funktionen und „CONTEXT“ (winnt.h); Linux: signal(7),
//! rt_tgsigqueueinfo(2), futex(2).
//!
//! Angehalten wird mit einem Echtzeitsignal: Der Handler des Zielthreads legt seine Register ab und
//! wartet, bis jemand ihn weiterlaufen lässt. Er hält nur dort, wo er keine Sperre von nocta-pe oder
//! der C-Bibliothek besitzen kann: im Code des Programms oder in einem wartenden Systemaufruf.
//! Trifft ihn das Signal in unserem Code, läuft er weiter, und SuspendThread versucht es gleich
//! noch einmal.

#![allow(non_snake_case)]

use super::fs::errno;
use super::kernel32::{Bool, FALSE, TRUE};
use super::{seh, seh32, sync};
use crate::teb;
use crate::unwind::{self, Context};
use crate::wow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;
const FAILED: u32 = u32::MAX;
const MAXIMUM_SUSPEND_COUNT: u32 = 127;
const ERROR_SIGNAL_REFUSED: u32 = 156;

/// Zustände eines [`Slot`]
const ASKED: u32 = 1;
const STOPPED: u32 = 2;
const REFUSED: u32 = 3;
const GO: u32 = 4;

/// Ein Thread, der angehalten wird oder war. Wird nie freigegeben, weil sein Signalhandler die
/// Adresse noch benutzen kann.
struct Slot {
    state: AtomicU32,
    /// ucontext_t im Signalrahmen, gültig solange `state` STOPPED ist
    uc: AtomicUsize,
    /// 32-Bit-Programme: CONTEXT des Aufrufers, wenn der Thread in einer eingebauten Funktion steht
    caller32: AtomicUsize,
    /// Der Thread hält sich selbst an: keine Sperren offen, also immer stehen bleiben
    own: AtomicBool,
}
impl Slot {
    fn new() -> &'static Slot {
        Box::leak(Box::new(Slot {
            state: AtomicU32::new(GO),
            uc: AtomicUsize::new(0),
            caller32: AtomicUsize::new(0),
            own: AtomicBool::new(false),
        }))
    }
}

#[derive(Default)]
struct Threads {
    /// Je Linux-Thread: wie oft angehalten und womit
    stopped: HashMap<u32, (u32, &'static Slot)>,
    /// Slots früherer Aufrufe zum Wiederverwenden. Der Handler des Threads ist dann fertig, oder er
    /// sieht beim Aufwachen, dass der Zustand nicht mehr STOPPED ist, und kehrt zurück.
    idle: HashMap<u32, &'static Slot>,
    /// Ausführbare Bereiche von nocta-run und allen Linux-Bibliotheken, samt Stand des Laders
    host: &'static [(usize, usize)],
    host_version: u64,
}
static THREADS: Mutex<Option<Threads>> = Mutex::new(None);
/// Bereiche für den Signalhandler (Zeiger auf ein `&'static [(usize, usize)]`, 0: keine)
static HOST: AtomicUsize = AtomicUsize::new(0);

fn fail(e: u32) -> u32 {
    teb::set_last_error(e);
    FAILED
}

fn signal() -> i32 {
    libc::SIGRTMIN() + 8
}

unsafe fn futex_wait(word: &AtomicU32, value: u32, timeout: Option<Duration>) {
    let t = timeout.map(|d| libc::timespec { tv_sec: d.as_secs() as _, tv_nsec: d.subsec_nanos() as _ });
    let t = t.as_ref().map_or(std::ptr::null(), |t| t as *const _);
    libc::syscall(libc::SYS_futex, word.as_ptr(), libc::FUTEX_WAIT | libc::FUTEX_PRIVATE_FLAG, value, t);
}
unsafe fn futex_wake(word: &AtomicU32) {
    libc::syscall(libc::SYS_futex, word.as_ptr(), libc::FUTEX_WAKE | libc::FUTEX_PRIVATE_FLAG, i32::MAX);
}

/// Steht der Thread in einem Systemaufruf? Nach einem Signal zeigt RIP auf den Befehl `syscall`
/// (0F 05), wenn der Aufruf neu startet, sonst dahinter und RAX ist -EINTR.
unsafe fn in_syscall(rip: usize, rax: i64) -> bool {
    let at = |p: usize| (p as *const [u8; 2]).read_unaligned() == [0x0F, 0x05];
    at(rip) || rax == -(libc::EINTR as i64) && at(rip - 2)
}

/// Signalhandler im Zielthread. Nur Aufrufe, die in Signalhandlern erlaubt sind.
pub(crate) extern "C" fn on_suspend(_sig: i32, info: *mut libc::siginfo_t, uctx: *mut libc::c_void) {
    // SAFETY: Das Signal kommt von `stop` und trägt die Adresse eines Slots, der nie freigegeben
    // wird. Fremde Signale (kill) haben einen anderen si_code.
    unsafe {
        if (*info).si_code != libc::SI_QUEUE || (*info).si_pid() != libc::getpid() {
            return;
        }
        let slot = &*((*info).si_value().sival_ptr as *const Slot);
        let saved = *libc::__errno_location();
        let uc = &mut *(uctx as *mut libc::ucontext_t);
        let g = &uc.uc_mcontext.gregs;
        let rip = g[libc::REG_RIP as usize] as usize;
        let is32 = g[libc::REG_CSGSFS as usize] as u16 == 0x23;
        let host = HOST.load(Ordering::Acquire) as *const &'static [(usize, usize)];
        let in_host = !is32 && !host.is_null() && (*host).iter().any(|&(a, b)| (a..b).contains(&rip));
        if in_host && !slot.own.load(Ordering::Relaxed) && !in_syscall(rip, g[libc::REG_RAX as usize]) {
            if slot.state.compare_exchange(ASKED, REFUSED, Ordering::AcqRel, Ordering::Relaxed).is_ok() {
                futex_wake(&slot.state);
            }
            return;
        }
        let mut caller = [0u32; seh32::CONTEXT_SIZE / 4];
        if wow::active() && !is32 {
            seh32::caller_context(caller.as_mut_ptr() as usize, 0);
        }
        slot.caller32.store(caller.as_ptr() as usize, Ordering::Relaxed);
        slot.uc.store(uctx as usize, Ordering::Relaxed);
        // Wer zu lange gewartet hat, hat seine Bitte zurückgezogen (Zustand GO)
        if slot.state.compare_exchange(ASKED, STOPPED, Ordering::AcqRel, Ordering::Relaxed).is_ok() {
            futex_wake(&slot.state);
            while slot.state.load(Ordering::Acquire) == STOPPED {
                futex_wait(&slot.state, STOPPED, None);
            }
        }
        *libc::__errno_location() = saved;
    }
}

/// Ausführbare Bereiche aller ELF-Dateien neu einlesen, wenn seitdem welche dazukamen
fn refresh_host(t: &mut Threads) {
    extern "C" fn version(info: *mut libc::dl_phdr_info, _: usize, out: *mut libc::c_void) -> i32 {
        // SAFETY: Aufruf durch dl_iterate_phdr mit gültigen Zeigern
        unsafe { *(out as *mut u64) = (*info).dlpi_adds + (*info).dlpi_subs };
        1
    }
    extern "C" fn collect(info: *mut libc::dl_phdr_info, _: usize, out: *mut libc::c_void) -> i32 {
        // SAFETY: wie oben; dlpi_phdr hat dlpi_phnum Einträge
        unsafe {
            let (i, v) = (&*info, &mut *(out as *mut Vec<(usize, usize)>));
            for p in std::slice::from_raw_parts(i.dlpi_phdr, i.dlpi_phnum as usize) {
                if p.p_type == libc::PT_LOAD && p.p_flags & libc::PF_X != 0 {
                    let a = i.dlpi_addr as usize + p.p_vaddr as usize;
                    v.push((a, a + p.p_memsz as usize));
                }
            }
        }
        0
    }
    // SAFETY: Die Rückrufe schreiben nur in die übergebenen lokalen Werte.
    unsafe {
        let mut now = 0u64;
        libc::dl_iterate_phdr(Some(version), &mut now as *mut u64 as *mut _);
        if now == t.host_version && !t.host.is_empty() {
            return;
        }
        let mut v: Vec<(usize, usize)> = Vec::new();
        libc::dl_iterate_phdr(Some(collect), &mut v as *mut Vec<_> as *mut _);
        t.host_version = now;
        // Ein Handler kann die alte Liste noch lesen; Bibliotheken kommen selten dazu
        t.host = Box::leak(v.into_boxed_slice());
        HOST.store(Box::leak(Box::new(t.host)) as *const _ as usize, Ordering::Release);
    }
}

fn install() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: eigener Handler für ein Signal, das sonst niemand benutzt; Einstieg wie bei seh::install
    ONCE.call_once(|| unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = if wow::active() { wow::suspend_entry() } else { on_suspend as *const () as usize };
        sa.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK | libc::SA_RESTART;
        libc::sigemptyset(&mut sa.sa_mask);
        libc::sigaction(signal(), &sa, std::ptr::null_mut());
    });
}

/// Schickt dem Thread das Signal mit der Adresse des Slots
fn ask(tid: u32, slot: &'static Slot) -> bool {
    // SAFETY: siginfo_t vollständig belegt (signo, code, pid, uid, value) nach rt_sigqueueinfo(2)
    unsafe {
        let mut info: libc::siginfo_t = std::mem::zeroed();
        info.si_signo = signal();
        info.si_code = libc::SI_QUEUE;
        let p = &mut info as *mut libc::siginfo_t as *mut u8;
        (p.add(16) as *mut i32).write(libc::getpid());
        (p.add(20) as *mut u32).write(libc::getuid());
        (p.add(24) as *mut usize).write(slot as *const Slot as usize);
        libc::syscall(libc::SYS_rt_tgsigqueueinfo, libc::getpid(), tid, signal(), p) == 0
    }
}

fn stop(tid: u32, slot: &'static Slot) -> Result<(), u32> {
    slot.own.store(false, Ordering::Relaxed);
    // Meist reicht ein Versuch; rechnet der Thread gerade in unserem Code, dauert es etwas
    for round in 0..400u32 {
        slot.state.store(ASKED, Ordering::Release);
        if !ask(tid, slot) {
            return Err(if errno() == libc::ESRCH { ERROR_ACCESS_DENIED } else { ERROR_SIGNAL_REFUSED });
        }
        let until = std::time::Instant::now() + Duration::from_millis(500);
        while slot.state.load(Ordering::Acquire) == ASKED && std::time::Instant::now() < until {
            // SAFETY: Slot lebt für immer
            unsafe { futex_wait(&slot.state, ASKED, Some(Duration::from_millis(50))) };
        }
        match slot.state.load(Ordering::Acquire) {
            STOPPED => return Ok(()),
            REFUSED => std::thread::sleep(Duration::from_micros(if round < 20 { 20 } else { 200 })),
            // Signal kam nicht an (Thread endet gerade oder blockiert Signale)
            _ if slot.state.compare_exchange(ASKED, GO, Ordering::AcqRel, Ordering::Acquire).is_ok() => return Err(ERROR_ACCESS_DENIED),
            _ if slot.state.load(Ordering::Acquire) == STOPPED => return Ok(()),
            _ => {}
        }
    }
    Err(ERROR_SIGNAL_REFUSED)
}

/// Zurück kommt, wie oft der Thread vorher schon angehalten war
extern "win64" fn SuspendThread(h: usize) -> u32 {
    let Some(tid) = sync::thread_tid(h) else { return fail(ERROR_INVALID_HANDLE) };
    // Mit CREATE_SUSPENDED angelegt und noch nicht losgelaufen: der Zähler genügt
    if let Some(before) = sync::suspend_unstarted(h) {
        return before;
    }
    install();
    if tid == sync::tid() {
        return suspend_self(tid);
    }
    let mut g = THREADS.lock().unwrap();
    let t = g.get_or_insert_with(Default::default);
    if let Some((n, _)) = t.stopped.get_mut(&tid) {
        if *n >= MAXIMUM_SUSPEND_COUNT {
            return fail(ERROR_SIGNAL_REFUSED);
        }
        *n += 1;
        return *n - 1;
    }
    refresh_host(t);
    let slot = t.idle.remove(&tid).unwrap_or_else(Slot::new);
    match stop(tid, slot) {
        Ok(()) => {
            t.stopped.insert(tid, (1, slot));
            0
        }
        Err(e) => fail(e),
    }
}

/// Der Thread hält sich selbst an und läuft erst nach ResumeThread eines anderen weiter
fn suspend_self(tid: u32) -> u32 {
    let slot = Slot::new();
    slot.own.store(true, Ordering::Relaxed);
    slot.state.store(ASKED, Ordering::Release);
    THREADS.lock().unwrap().get_or_insert_with(Default::default).stopped.insert(tid, (1, slot));
    // Die Sperre ist wieder frei, bevor das Signal diesen Thread stoppt
    if ask(tid, slot) {
        return 0;
    }
    if let Some(t) = THREADS.lock().unwrap().as_mut() {
        t.stopped.remove(&tid);
    }
    fail(ERROR_SIGNAL_REFUSED)
}

/// ResumeThread für Threads, die SuspendThread angehalten hat. None: dieser war es nicht.
pub(super) fn resume(h: usize) -> Option<u32> {
    let tid = sync::thread_tid(h)?;
    let mut g = THREADS.lock().unwrap();
    let t = g.as_mut()?;
    let (n, slot) = t.stopped.get_mut(&tid)?;
    let (before, slot) = (*n, *slot);
    *n -= 1;
    if *n == 0 {
        // SAFETY: Slot lebt für immer
        unsafe {
            slot.state.store(GO, Ordering::Release);
            futex_wake(&slot.state);
        }
        t.idle.insert(tid, slot);
        t.stopped.remove(&tid);
    }
    Some(before)
}

/// Führt `f` mit dem Slot eines angehaltenen Threads aus
fn with_stopped(h: usize, f: impl FnOnce(&Slot) -> Bool) -> Bool {
    let Some(tid) = sync::thread_tid(h) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    };
    let g = THREADS.lock().unwrap();
    match g.as_ref().and_then(|t| t.stopped.get(&tid)) {
        Some((_, slot)) if slot.state.load(Ordering::Acquire) == STOPPED => f(slot),
        // Läuft der Thread noch, wären die Werte Zufall (Microsoft: „must be suspended“)
        _ => {
            teb::set_last_error(ERROR_NOT_SUPPORTED);
            FALSE
        }
    }
}

unsafe extern "win64" fn GetThreadContext(h: usize, out: *mut u8) -> Bool {
    if out.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    with_stopped(h, |slot| {
        let uc = &*(slot.uc.load(Ordering::Relaxed) as *const libc::ucontext_t);
        if wow::active() {
            return seh32::read_context(uc, slot.caller32.load(Ordering::Relaxed), out as usize) as Bool;
        }
        let to = &mut *(out as *mut Context);
        seh::context_of(uc).copy_parts(to.u64_at(unwind::CTX_FLAGS) as u32, to);
        TRUE
    })
}

/// Neue Register gelten, sobald der Thread weiterläuft. Steht er in einer eingebauten Funktion,
/// geht das nicht: Sie liefe mit fremden Registern weiter.
unsafe extern "win64" fn SetThreadContext(h: usize, ctx: *const u8) -> Bool {
    if ctx.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    with_stopped(h, |slot| {
        let uc = &mut *(slot.uc.load(Ordering::Relaxed) as *mut libc::ucontext_t);
        let rip = uc.uc_mcontext.gregs[libc::REG_RIP as usize] as usize;
        let is32 = uc.uc_mcontext.gregs[libc::REG_CSGSFS as usize] as u16 == 0x23;
        let host = HOST.load(Ordering::Acquire) as *const &'static [(usize, usize)];
        let in_host = slot.own.load(Ordering::Relaxed) || (!host.is_null() && (*host).iter().any(|&(a, b)| (a..b).contains(&rip)));
        if in_host || wow::active() != is32 {
            teb::set_last_error(ERROR_NOT_SUPPORTED);
            return FALSE;
        }
        if is32 {
            seh32::write_context(uc, ctx as usize);
        } else {
            seh::apply_context(uc, &*(ctx as *const Context));
        }
        TRUE
    })
}

/// Wow64GetThreadContext fragt aus einem 64-Bit-Programm nach 32-Bit-Threads; die gibt es in dessen
/// Prozess nie.
extern "win64" fn Wow64GetThreadContext(_h: usize, _ctx: usize) -> Bool {
    teb::set_last_error(ERROR_INVALID_PARAMETER);
    FALSE
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![SuspendThread, GetThreadContext, SetThreadContext, Wow64GetThreadContext]
}

const _: () = assert!(unwind::CONTEXT_SIZE == std::mem::size_of::<Context>());
