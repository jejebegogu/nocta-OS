//! Fenster-Hooks (SetWindowsHookEx) nach der Microsoft-Doku „Hooks“.
//!
//! Unterstützt: WH_GETMESSAGE, WH_KEYBOARD, WH_MOUSE, WH_CALLWNDPROC, WH_CALLWNDPROCRET und
//! WH_CBT (HCBT_CREATEWND, HCBT_DESTROYWND). Alle wirken im eigenen Prozess: Ein „globaler“ Hook
//! (dwThreadId = 0) gilt für alle Threads dieses Programms, nicht für andere Programme.
//! Andere Arten (Low-Level-, Journal-, Shell-Hooks …) werden mit Fehler abgelehnt.

use super::*;
use crate::wow;
use std::cell::Cell;

pub(super) const WH_KEYBOARD: i32 = 2;
pub(super) const WH_GETMESSAGE: i32 = 3;
pub(super) const WH_CALLWNDPROC: i32 = 4;
pub(super) const WH_CBT: i32 = 5;
pub(super) const WH_MOUSE: i32 = 7;
pub(super) const WH_CALLWNDPROCRET: i32 = 12;
const HC_ACTION: i32 = 0;
const HC_NOREMOVE: i32 = 3;
pub(super) const HCBT_CREATEWND: i32 = 3;
pub(super) const HCBT_DESTROYWND: i32 = 4;
const ERROR_INVALID_HOOK_FILTER: u32 = 1426;
const ERROR_INVALID_HOOK_HANDLE: u32 = 1404;

/// 32-Bit-Formen: MSG, CWPSTRUCT, CWPRETSTRUCT, MOUSEHOOKSTRUCT
const MSG_L: &[u8] = b"pwppwww";
const CWP_L: &[u8] = b"ppwap";
const CWPRET_L: &[u8] = b"pppwap";
const MOUSE_L: &[u8] = b"wwpwap";

#[derive(Clone, Copy)]
struct Hook {
    handle: usize,
    kind: i32,
    proc_: usize,
    /// 0 = alle Threads des Prozesses
    thread: u32,
}

static HOOKS: Mutex<Vec<Hook>> = Mutex::new(Vec::new());
static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x7000);

thread_local! {
    /// Während DispatchMessage: WH_CALLWNDPROC gilt nur für gesendete Nachrichten
    static DISPATCHING: Cell<bool> = const { Cell::new(false) };
    /// Gegen Rekursion: Ein Hook, der selbst Nachrichten sendet, löst sich nicht erneut aus
    static IN_HOOK: Cell<bool> = const { Cell::new(false) };
}

/// Hooks einer Art für den aktuellen Thread, neueste zuerst
fn chain(kind: i32) -> Vec<Hook> {
    let me = tid();
    HOOKS.lock().unwrap().iter().rev().filter(|h| h.kind == kind && (h.thread == 0 || h.thread == me)).copied().collect()
}

pub(super) fn any(kind: i32) -> bool {
    !IN_HOOK.with(|c| c.get()) && !chain(kind).is_empty()
}

/// Ruft eine Hook-Prozedur auf; `layout`: Struktur hinter lParam (für 32-Bit-Programme umgesetzt)
fn invoke(f: usize, code: i32, wp: usize, lp: isize, layout: Option<&'static [u8]>) -> isize {
    type HookProc = extern "win64" fn(i32, usize, isize) -> isize;
    let native = if wow::active() { wow::native_of(f) } else { Some(f) };
    if let Some(n) = native {
        // SAFETY: Hook-Prozedur eines 64-Bit-Programms (bzw. eingebaut)
        let p: HookProc = unsafe { std::mem::transmute(n) };
        return p(code, wp, lp);
    }
    let call = |lp: u32| wow::call32(f as u32, &[code as u32, wp as u32, lp]) as u32 as i32 as isize;
    match layout {
        Some(l) if lp != 0 => {
            let mut buf = vec![0u64; wow::layout_size(l, false).div_ceil(8)];
            let lp32 = buf.as_mut_ptr() as *mut u8;
            // SAFETY: lp zeigt auf die 64-Bit-Struktur, buf fasst die 32-Bit-Form
            unsafe { wow::convert(l, lp as *const u8, true, lp32) };
            let old = buf.clone();
            let r = call(lp32 as usize as u32);
            // SAFETY: wie oben; vom Hook geänderte Felder zurück
            unsafe { wow::convert_back(l, lp32, old.as_ptr() as *const u8, lp as *mut u8) };
            r
        }
        _ => call(lp as u32),
    }
}

/// Erste Prozedur der Kette aufrufen (die weiteren ruft sie über CallNextHookEx)
fn run(kind: i32, code: i32, wp: usize, lp: isize, layout: Option<&'static [u8]>) -> isize {
    if IN_HOOK.with(|c| c.get()) {
        return 0;
    }
    let Some(first) = chain(kind).first().copied() else { return 0 };
    IN_HOOK.with(|c| c.set(true));
    let r = invoke(first.proc_, code, wp, lp, layout);
    IN_HOOK.with(|c| c.set(false));
    r
}

// ---- Aufrufstellen ------------------------------------------------------------------------------

/// Vor der Rückgabe einer Nachricht aus GetMessage/PeekMessage: WH_KEYBOARD/WH_MOUSE.
/// true = Hook verwirft die Nachricht (nur bei `remove`).
pub(super) fn filter_input(m: &Msg, remove: bool) -> bool {
    let code = if remove { HC_ACTION } else { HC_NOREMOVE };
    let r = match m.message {
        0x100..=0x109 if any(WH_KEYBOARD) => run(WH_KEYBOARD, code, m.wparam, m.lparam, None),
        0x200..=0x20E if any(WH_MOUSE) => {
            // MOUSEHOOKSTRUCT: pt, hwnd, wHitTestCode (HTCLIENT), dwExtraInfo
            #[repr(C)]
            struct Mhs {
                pt: [i32; 2],
                hwnd: usize,
                hit: u32,
                extra: usize,
            }
            let mut s = Mhs { pt: [m.pt.0, m.pt.1], hwnd: m.hwnd, hit: 1, extra: 0 };
            run(WH_MOUSE, code, m.message as usize, &mut s as *mut Mhs as isize, Some(MOUSE_L))
        }
        _ => 0,
    };
    remove && r != 0
}

/// WH_GETMESSAGE mit der fertig geschriebenen MSG (der Hook darf sie ändern)
pub(super) fn get_message(out: *mut MSG, remove: bool) {
    if !out.is_null() && any(WH_GETMESSAGE) {
        run(WH_GETMESSAGE, HC_ACTION, remove as usize, out as isize, Some(MSG_L));
    }
}

/// DispatchMessage ausführen, ohne WH_CALLWNDPROC auszulösen
pub(super) fn dispatching<R>(f: impl FnOnce() -> R) -> R {
    let old = DISPATCHING.with(|d| d.replace(true));
    let r = f();
    DISPATCHING.with(|d| d.set(old));
    r
}

/// Um einen SendMessage-Aufruf derselben Threads: WH_CALLWNDPROC vorher, WH_CALLWNDPROCRET nachher
pub(super) fn around_send(hwnd: usize, msg: u32, wp: usize, lp: isize, f: impl FnOnce(usize, u32, usize, isize) -> isize) -> isize {
    // Eine Nachricht aus DispatchMessage gilt nur auf oberster Ebene als „nicht gesendet“
    let sent = !DISPATCHING.with(|d| d.replace(false));
    #[repr(C)]
    struct Cwp {
        lp: isize,
        wp: usize,
        msg: u32,
        hwnd: usize,
    }
    if sent && any(WH_CALLWNDPROC) {
        // Doku: Der Hook darf die Nachricht nicht ändern; sie geht unverändert weiter
        let mut s = Cwp { lp, wp, msg, hwnd };
        run(WH_CALLWNDPROC, HC_ACTION, 1, &mut s as *mut Cwp as isize, Some(CWP_L));
    }
    let r = f(hwnd, msg, wp, lp);
    if sent && any(WH_CALLWNDPROCRET) {
        #[repr(C)]
        struct Ret {
            result: isize,
            lp: isize,
            wp: usize,
            msg: u32,
            hwnd: usize,
        }
        let mut s = Ret { result: r, lp, wp, msg, hwnd };
        run(WH_CALLWNDPROCRET, HC_ACTION, 1, &mut s as *mut Ret as isize, Some(CWPRET_L));
    }
    r
}

/// WH_CBT/HCBT_CREATEWND vor WM_NCCREATE; true = Hook verhindert das Fenster.
/// `cs` zeigt auf die 64-Bit-CREATESTRUCT.
pub(super) fn cbt_create(hwnd: usize, cs: isize) -> bool {
    if !any(WH_CBT) {
        return false;
    }
    let f = chain(WH_CBT)[0].proc_;
    let thirty_two = wow::active() && wow::native_of(f).is_none();
    let r = if thirty_two {
        // CBT_CREATEWND32 { LPCREATESTRUCT lpcs; HWND hwndInsertAfter; } mit 32-Bit-CREATESTRUCT
        const CREATE_L: &[u8] = b"ppppwwwwwppw";
        let mut cs32 = vec![0u64; wow::layout_size(CREATE_L, false).div_ceil(8)];
        // SAFETY: cs zeigt auf eine vollständige 64-Bit-CREATESTRUCT
        unsafe { wow::convert(CREATE_L, cs as *const u8, true, cs32.as_mut_ptr() as *mut u8) };
        let mut cbt = [cs32.as_ptr() as usize as u32, 0u32];
        run(WH_CBT, HCBT_CREATEWND, hwnd, cbt.as_mut_ptr() as isize, None)
    } else {
        let mut cbt = [cs as usize, 0usize];
        run(WH_CBT, HCBT_CREATEWND, hwnd, cbt.as_mut_ptr() as isize, None)
    };
    r != 0
}

/// WH_CBT/HCBT_DESTROYWND vor WM_DESTROY; true = Hook verhindert das Zerstören
pub(super) fn cbt_destroy(hwnd: usize) -> bool {
    any(WH_CBT) && run(WH_CBT, HCBT_DESTROYWND, hwnd, 0, None) != 0
}

// ---- API ----------------------------------------------------------------------------------------

fn set_hook(kind: i32, proc_: usize, thread: u32) -> usize {
    if !matches!(kind, WH_KEYBOARD | WH_GETMESSAGE | WH_CALLWNDPROC | WH_CBT | WH_MOUSE | WH_CALLWNDPROCRET) {
        let name = match kind {
            -1 => "WH_MSGFILTER",
            0 => "WH_JOURNALRECORD",
            1 => "WH_JOURNALPLAYBACK",
            6 => "WH_SYSMSGFILTER",
            9 => "WH_DEBUG",
            10 => "WH_SHELL",
            11 => "WH_FOREGROUNDIDLE",
            13 => "WH_KEYBOARD_LL",
            14 => "WH_MOUSE_LL",
            _ => "unbekannt",
        };
        eprintln!("nocta-pe: SetWindowsHookEx({kind} = {name}) wird noch nicht unterstützt");
        teb::set_last_error(ERROR_INVALID_HOOK_FILTER);
        return 0;
    }
    if proc_ == 0 {
        teb::set_last_error(87);
        return 0;
    }
    let handle = NEXT.fetch_add(4, std::sync::atomic::Ordering::Relaxed);
    HOOKS.lock().unwrap().push(Hook { handle, kind, proc_, thread });
    handle
}
extern "win64" fn SetWindowsHookExA(kind: i32, proc_: usize, _module: usize, thread: u32) -> usize {
    set_hook(kind, proc_, thread)
}
extern "win64" fn SetWindowsHookExW(kind: i32, proc_: usize, _module: usize, thread: u32) -> usize {
    set_hook(kind, proc_, thread)
}
/// Altes SetWindowsHook(A/W): Hook für den aktuellen Thread
extern "win64" fn SetWindowsHookA(kind: i32, proc_: usize) -> usize {
    set_hook(kind, proc_, tid())
}
extern "win64" fn SetWindowsHookW(kind: i32, proc_: usize) -> usize {
    set_hook(kind, proc_, tid())
}

extern "win64" fn UnhookWindowsHookEx(h: usize) -> i32 {
    let mut v = HOOKS.lock().unwrap();
    match v.iter().position(|x| x.handle == h) {
        Some(i) => {
            v.remove(i);
            1
        }
        None => {
            teb::set_last_error(ERROR_INVALID_HOOK_HANDLE);
            0
        }
    }
}

/// Nächste Prozedur nach `h` in seiner Kette; ohne weitere: 0
extern "win64" fn CallNextHookEx(h: usize, code: i32, wp: usize, lp: isize) -> isize {
    let Some(kind) = HOOKS.lock().unwrap().iter().find(|x| x.handle == h).map(|x| x.kind) else { return 0 };
    let c = chain(kind);
    let Some(i) = c.iter().position(|x| x.handle == h) else { return 0 };
    let Some(next) = c.get(i + 1) else { return 0 };
    // lParam hat schon die Form des Programms (ein Prozess hat nur einen Modus): unverändert weiter
    invoke(next.proc_, code, wp, lp, None)
}

pub(super) fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![SetWindowsHookExA, SetWindowsHookExW, SetWindowsHookA, SetWindowsHookW, UnhookWindowsHookEx, CallNextHookEx]
}
