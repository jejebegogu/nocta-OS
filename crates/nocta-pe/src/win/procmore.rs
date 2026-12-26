#![allow(non_snake_case)]
//! Prozesse und Threads: Attributlisten, fremder Speicher, Abbruch wartender Lesevorgänge, dazu
//! die Prozessfunktionen der C-Laufzeit (_wspawnv, _wexecv, _cwait, raise …).
//!
//! Quellen: Microsoft-Dokumentation der jeweiligen Funktionen.

use super::fs::{errno, errno_to_win, str_w};
use super::kernel32::{Bool, FALSE, TRUE};
use super::msvcrt::set_errno_pub as set_errno;
use crate::{teb, wow};
use std::collections::HashMap;
use std::sync::Mutex;

const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_PARTIAL_COPY: u32 = 299;
const ERROR_NOT_FOUND: u32 = 1168;

fn err(code: u32) -> Bool {
    teb::set_last_error(code);
    FALSE
}

// ---- Attributlisten (STARTUPINFOEX) ---------------------------------------------------------------

const ATTRIBUTE_HANDLE_LIST: u32 = 2;

/// Handles aus PROC_THREAD_ATTRIBUTE_HANDLE_LIST; None, wenn die Liste das Attribut nicht enthält
///
/// # Safety
/// `list` ist 0 oder eine mit InitializeProcThreadAttributeList angelegte Liste, deren Werte noch
/// gültig sind.
pub(super) unsafe fn handle_list(list: usize) -> Option<Vec<usize>> {
    if list == 0 {
        return None;
    }
    let used = ((list + 4) as *const u32).read_unaligned() as usize;
    let entry = |i: usize| std::array::from_fn::<usize, 3, _>(|k| ((list + 24 + 24 * i + 8 * k) as *const usize).read_unaligned());
    let [_, value, size] = (0..used).map(entry).find(|e| e[0] as u32 == ATTRIBUTE_HANDLE_LIST)?;
    let n = wow::ptr_size();
    Some((0..size / n).map(|i| wow::get_ptr((value + i * n) as *const u8)).collect())
}

/// Der Aufbau ist nicht öffentlich: hier Plätze (u32), belegt (u32), ab Byte 24 je Eintrag
/// Attribut, Zeiger auf den Wert und Größe (je 8 Byte).
unsafe extern "win64" fn InitializeProcThreadAttributeList(list: *mut u8, count: u32, _flags: u32, size: *mut u8) -> Bool {
    let need = 24 + 24 * count as usize;
    let have = wow::get_ptr(size);
    wow::put_ptr(size, need);
    if list.is_null() || have < need {
        return err(ERROR_INSUFFICIENT_BUFFER);
    }
    (list as *mut u32).write_unaligned(count);
    (list.add(4) as *mut u32).write_unaligned(0);
    TRUE
}
unsafe extern "win64" fn UpdateProcThreadAttribute(
    list: *mut u8,
    _flags: u32,
    attribute: usize,
    value: usize,
    size: usize,
    _prev: usize,
    _ret: usize,
) -> Bool {
    match attribute & 0xFFFF {
        // HANDLE_LIST wertet CreateProcess aus; Vorgaben zu Prozessorgruppe, Knoten, Prozessor
        // und Schutzmaßnahmen sind Hinweise
        2..=5 | 7 => {
            let (max, used) = ((list as *const u32).read_unaligned(), (list.add(4) as *const u32).read_unaligned());
            if used >= max {
                return err(ERROR_INSUFFICIENT_BUFFER);
            }
            for (k, v) in [attribute & 0xFFFF, value, size].into_iter().enumerate() {
                (list.add(24 + 24 * used as usize + 8 * k) as *mut usize).write_unaligned(v);
            }
            (list.add(4) as *mut u32).write_unaligned(used + 1);
            TRUE
        }
        // Anderer Elternprozess, Pseudokonsole, Job, AppContainer: gibt es nicht (KI-PE-007)
        n => {
            eprintln!("nocta-pe: Prozessattribut {n} wird nicht unterstützt (KI-PE-007)");
            err(ERROR_NOT_SUPPORTED)
        }
    }
}
extern "win64" fn DeleteProcThreadAttributeList(_list: usize) {}

// ---- Speicher eines Prozesses ---------------------------------------------------------------------

unsafe fn copy_memory(h: usize, remote: usize, local: usize, n: usize, done: *mut u8, write: bool) -> Bool {
    let pid = if h == usize::MAX || h as u32 == u32::MAX { Some(std::process::id()) } else { super::sync::process_state(h).map(|s| s.0) };
    let Some(pid) = pid else { return err(ERROR_INVALID_HANDLE) };
    let l = libc::iovec { iov_base: local as *mut _, iov_len: n };
    let r = libc::iovec { iov_base: remote as *mut _, iov_len: n };
    // Über den Kernel auch im eigenen Prozess: ungültige Adressen sind dann ein Fehler, kein Absturz
    let k = if write { libc::process_vm_writev(pid as i32, &l, 1, &r, 1, 0) } else { libc::process_vm_readv(pid as i32, &l, 1, &r, 1, 0) };
    if !done.is_null() {
        wow::put_ptr(done, k.max(0) as usize);
    }
    if k == n as isize {
        TRUE
    } else if k >= 0 || errno() == libc::EFAULT {
        err(ERROR_PARTIAL_COPY)
    } else {
        err(errno_to_win(errno(), None))
    }
}
unsafe extern "win64" fn ReadProcessMemory(h: usize, base: usize, buf: usize, n: usize, done: *mut u8) -> Bool {
    copy_memory(h, base, buf, n, done, false)
}
unsafe extern "win64" fn WriteProcessMemory(h: usize, base: usize, buf: usize, n: usize, done: *mut u8) -> Bool {
    copy_memory(h, base, buf, n, done, true)
}
/// x86 hält Befehls- und Datencache selbst zusammen
extern "win64" fn FlushInstructionCache(_h: usize, _base: usize, _n: usize) -> Bool {
    TRUE
}

// ---- CancelSynchronousIo --------------------------------------------------------------------------

/// Threads in einem wartenden Lesevorgang → Abbruch verlangt
static READING: Mutex<Option<HashMap<u32, bool>>> = Mutex::new(None);

extern "C" fn interrupt(_sig: i32) {}

/// Markiert den Thread während eines Lesevorgangs, der warten kann
pub(super) struct Blocking(u32);
impl Blocking {
    pub fn new() -> Blocking {
        let t = super::sync::tid();
        READING.lock().unwrap().get_or_insert_with(HashMap::new).insert(t, false);
        Blocking(t)
    }
    /// Nach EINTR: hat CancelSynchronousIo unterbrochen?
    pub fn cancelled(&self) -> bool {
        READING.lock().unwrap().as_ref().and_then(|m| m.get(&self.0).copied()).unwrap_or(false)
    }
}
impl Drop for Blocking {
    fn drop(&mut self) {
        if let Some(m) = READING.lock().unwrap().as_mut() {
            m.remove(&self.0);
        }
    }
}

unsafe extern "win64" fn CancelSynchronousIo(thread: usize) -> Bool {
    let Some(tid) = super::sync::thread_tid(thread) else { return err(ERROR_INVALID_HANDLE) };
    let mut g = READING.lock().unwrap();
    let Some(flag) = g.as_mut().and_then(|m| m.get_mut(&tid)) else { return err(ERROR_NOT_FOUND) };
    *flag = true;
    drop(g);
    // Leerer Handler ohne SA_RESTART: read/poll kehren mit EINTR zurück. Trifft das Signal kurz
    // vor dem Systemaufruf ein, geht es ins Leere; deshalb ein paarmal wiederholen.
    let sig = libc::SIGRTMIN() + 7;
    let mut sa: libc::sigaction = std::mem::zeroed();
    sa.sa_sigaction = interrupt as *const () as usize;
    libc::sigaction(sig, &sa, std::ptr::null_mut());
    for _ in 0..50 {
        libc::syscall(libc::SYS_tgkill, std::process::id(), tid, sig);
        libc::usleep(200);
        if !READING.lock().unwrap().as_ref().is_some_and(|m| m.get(&tid) == Some(&true)) {
            break;
        }
    }
    TRUE
}

// ---- Kleinigkeiten --------------------------------------------------------------------------------

/// Kurzer Ton über das Terminal; Tonhöhe und Dauer kennt es nicht. Windows wartet das Ende ab.
extern "win64" fn Beep(freq: u32, ms: u32) -> Bool {
    if !(37..=32767).contains(&freq) {
        return err(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: isatty ohne Vorbedingungen
    if unsafe { libc::isatty(1) } == 1 {
        super::console::write_all(1, b"\x07");
    }
    std::thread::sleep(std::time::Duration::from_millis(ms as u64));
    TRUE
}
unsafe extern "win64" fn CopyFile2(from: *const u16, to: *const u16, ext: *const u8) -> i32 {
    // COPYFILE2_EXTENDED_PARAMETERS: dwSize, dwCopyFlags, pfCancel, Rückruf, Kontext
    let (flags, cancel) = if ext.is_null() { (0, 0) } else { ((ext.add(4) as *const u32).read_unaligned(), wow::get_ptr(ext.add(8))) };
    if super::kernelx::CopyFileExW(from, to, 0, 0, cancel as *const i32, flags) != FALSE {
        return 0;
    }
    (0x8007_0000 | (teb::last_error() & 0xFFFF)) as i32 // HRESULT_FROM_WIN32
}
/// Land nach den Spracheinstellungen, für die Länder, die Nocta kennt. Quelle der Nummern: „Table of Geographical Locations“
fn country(id: i32) -> Option<u32> {
    match id {
        244 => Some(0x409), // Vereinigte Staaten
        94 => Some(0x407),  // Deutschland
        _ => None,
    }
}
fn own_country() -> i32 {
    if super::sysinfo::lang_id() & 0x3FF == 7 {
        94
    } else {
        244
    }
}
/// Nur Länder (GEOCLASS_NATION = 16); sonst GEOID_NOT_AVAILABLE
extern "win64" fn GetUserGeoID(class: u32) -> i32 {
    if class == 16 {
        own_country()
    } else {
        -1
    }
}
/// Text samt NUL ausgeben; ohne Puffer nur die nötige Länge
unsafe fn give_text(s: &str, buf: *mut u16, size: i32) -> i32 {
    let w: Vec<u16> = s.encode_utf16().chain([0]).collect();
    if size == 0 {
        return w.len() as i32;
    }
    if buf.is_null() || size < 0 {
        return err(ERROR_INVALID_PARAMETER);
    }
    if (size as usize) < w.len() {
        return err(122); // ERROR_INSUFFICIENT_BUFFER
    }
    // SAFETY: `size` Zeichen Platz laut Aufrufer, eben geprüft
    std::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
    w.len() as i32
}
unsafe extern "win64" fn GetUserDefaultGeoName(buf: *mut u16, size: i32) -> i32 {
    let name = country(own_country()).and_then(|l| super::nls::locale_value(l, 0x5A)).unwrap_or_default();
    give_text(&name, buf, size)
}
unsafe extern "win64" fn GetGeoInfoW(location: i32, kind: u32, buf: *mut u16, size: i32, _lang: u16) -> i32 {
    let Some(l) = country(location) else { return err(ERROR_INVALID_PARAMETER) };
    let text = match kind {
        1 => Some(location.to_string()),        // GEO_NATION
        4 => super::nls::locale_value(l, 0x5A), // GEO_ISO2
        5 => super::nls::locale_value(l, 0x07), // GEO_ISO3
        8 => super::nls::locale_value(l, 0x06), // GEO_FRIENDLYNAME
        _ => return err(1004),                  // ERROR_INVALID_FLAGS
    };
    give_text(&text.unwrap_or_default(), buf, size)
}
/// 1 = FirmwareTypeBios, 2 = FirmwareTypeUefi
unsafe extern "win64" fn GetFirmwareType(out: *mut u32) -> Bool {
    if out.is_null() {
        return err(ERROR_INVALID_PARAMETER);
    }
    out.write_unaligned(if std::path::Path::new("/sys/firmware/efi").exists() { 2 } else { 1 });
    TRUE
}
/// Vollbild einer Konsole steuert das Terminal, nicht das Programm
unsafe extern "win64" fn GetConsoleDisplayMode(out: *mut u32) -> Bool {
    if out.is_null() {
        return err(ERROR_INVALID_PARAMETER);
    }
    out.write_unaligned(0);
    TRUE
}
/// Den Ruhezustand kann ein Programm noch nicht verhindern; 0 heißt „nicht übernommen“
extern "win64" fn SetThreadExecutionState(_flags: u32) -> u32 {
    0
}
/// WriteConsoleOutput: Rechteck aus Zeichen und Farben ausgeben
unsafe fn write_cells(h: usize, cells: *const u16, size: u32, from: u32, region: *mut i16, wide: bool) -> Bool {
    use std::fmt::Write;
    let Some(fd) = super::console::tty(h) else { return err(ERROR_INVALID_HANDLE) };
    let xy = |c: u32| ((c & 0xFFFF) as i16 as i32, (c >> 16) as i16 as i32);
    let ((w, rows), (x0, y0)) = (xy(size), xy(from));
    let r: Vec<i32> = (0..4).map(|i| region.add(i).read_unaligned() as i32).collect(); // links, oben, rechts, unten
    let mut out = String::from("\x1b7");
    let mut last = None;
    for y in 0..=(r[3] - r[1]).min(rows - y0 - 1) {
        let _ = write!(out, "\x1b[{};{}H", r[1] + y + 1, r[0] + 1);
        for x in 0..=(r[2] - r[0]).min(w - x0 - 1) {
            let c = cells.add(2 * ((y0 + y) * w + x0 + x) as usize);
            let (ch, attr) = (c.read_unaligned(), c.add(1).read_unaligned());
            if last != Some(attr) {
                out.push_str(&super::console::color_sequence(attr));
                last = Some(attr);
            }
            let ch = if wide { ch as u32 } else { ch as u32 & 0xFF };
            out.push(char::from_u32(ch).filter(|c| !c.is_control()).unwrap_or(' '));
        }
    }
    out.push_str("\x1b[0m\x1b8");
    super::stdio::flush_all();
    if super::console::write_all(fd, out.as_bytes()) {
        TRUE
    } else {
        err(errno_to_win(errno(), None))
    }
}
unsafe extern "win64" fn WriteConsoleOutputW(h: usize, cells: *const u16, size: u32, from: u32, region: *mut i16) -> Bool {
    write_cells(h, cells, size, from, region, true)
}
unsafe extern "win64" fn WriteConsoleOutputA(h: usize, cells: *const u16, size: u32, from: u32, region: *mut i16) -> Bool {
    write_cells(h, cells, size, from, region, false)
}

// ---- C-Laufzeit -----------------------------------------------------------------------------------

/// NULL-terminiertes Feld von Zeigern auf Zeichenketten
unsafe fn strings(v: *const u8) -> Vec<String> {
    let mut out = Vec::new();
    let mut p = v;
    while !p.is_null() {
        let s = wow::get_ptr(p);
        if s == 0 {
            break;
        }
        out.push(str_w(s as *const u16).unwrap_or_default());
        p = p.add(wow::ptr_size());
    }
    out
}

const P_WAIT: i32 = 0;
const P_OVERLAY: i32 = 2;
const P_DETACH: i32 = 4;

/// Argumente fügt die C-Laufzeit wie dokumentiert nur mit Leerzeichen aneinander, ohne
/// Anführungszeichen; dafür ist das Programm zuständig.
unsafe fn spawn(mode: i32, path: *const u16, argv: *const u8, envp: *const u8) -> isize {
    let args = strings(argv);
    let Some(path) = str_w(path).filter(|p| !p.is_empty() && !args.is_empty()) else {
        set_errno(libc::EINVAL);
        return -1;
    };
    if !(P_WAIT..=P_DETACH).contains(&mode) {
        set_errno(libc::EINVAL);
        return -1;
    }
    let block: Vec<u16> = strings(envp).iter().flat_map(|s| s.encode_utf16().chain([0]).collect::<Vec<_>>()).chain([0, 0]).collect();
    let env = if envp.is_null() { std::ptr::null() } else { block.as_ptr() as *const u8 };
    let mut pi = [0usize; 3];
    const CREATE_UNICODE_ENVIRONMENT: u32 = 0x400;
    if super::process::create_process(
        Some(path),
        Some(args.join(" ")),
        CREATE_UNICODE_ENVIRONMENT,
        env,
        None,
        std::ptr::null(),
        pi.as_mut_ptr(),
        false,
    ) == FALSE
    {
        set_errno(match teb::last_error() {
            193 => libc::ENOEXEC,
            5 => libc::EACCES,
            _ => libc::ENOENT,
        });
        return -1;
    }
    super::handles::close(pi[1]);
    match mode {
        P_WAIT => wait_exit(pi[0]) as isize,
        // Unter Windows endet der Aufrufer sofort, die Shell bekommt den Exitcode des neuen
        // Programms nie zu sehen. Hier wartet er und reicht ihn weiter.
        P_OVERLAY => super::kernel32::ExitProcess(wait_exit(pi[0]) as u32),
        P_DETACH => {
            super::handles::close(pi[0]);
            0
        }
        _ => pi[0] as isize,
    }
}
fn wait_exit(h: usize) -> i32 {
    super::sync::wait(&[h], false, u32::MAX);
    let code = super::sync::process_state(h).map_or(-1, |s| s.2 as i32);
    super::handles::close(h);
    code
}
unsafe extern "win64" fn _wspawnv(mode: i32, path: *const u16, argv: *const u8) -> isize {
    spawn(mode, path, argv, std::ptr::null())
}
unsafe extern "win64" fn _wspawnve(mode: i32, path: *const u16, argv: *const u8, envp: *const u8) -> isize {
    spawn(mode, path, argv, envp)
}
unsafe extern "win64" fn _wexecv(path: *const u16, argv: *const u8) -> isize {
    spawn(P_OVERLAY, path, argv, std::ptr::null())
}
unsafe extern "win64" fn _wexecve(path: *const u16, argv: *const u8, envp: *const u8) -> isize {
    spawn(P_OVERLAY, path, argv, envp)
}
unsafe extern "win64" fn _cwait(status: *mut i32, h: isize, _action: i32) -> isize {
    if super::sync::process_state(h as usize).is_none() {
        set_errno(libc::ECHILD);
        return -1;
    }
    let code = wait_exit(h as usize);
    if !status.is_null() {
        *status = code;
    }
    h
}
unsafe extern "win64" fn _wsystem(cmd: *const u16) -> i32 {
    let Some(cmd) = str_w(cmd) else { return super::process::shell_available() };
    super::process::run_and_wait(&super::process::shell_command(&cmd)).unwrap_or_else(|| {
        set_errno(libc::ENOENT);
        -1
    })
}

/// raise: Handler einmal aufrufen (danach gilt wieder die Vorgabe); Vorgabe ist Ende mit Code 3
unsafe extern "win64" fn raise(sig: i32) -> i32 {
    const SIG_IGN: usize = 1;
    if !matches!(sig, 2 | 4 | 8 | 11 | 15 | 21 | 22) {
        set_errno(libc::EINVAL);
        return -1;
    }
    match super::msvcrt::take_signal(sig) {
        0 => super::kernel32::ExitProcess(3),
        SIG_IGN => {
            super::msvcrt::signal(sig, SIG_IGN);
        }
        f => {
            wow::call_app(f, &[sig as usize]);
        }
    }
    0
}

/// Ausnahmen aus einer DLL: nur C++-Ausnahmen behandelt die Laufzeit hier, alles andere geht weiter
extern "win64" fn _seh_filter_dll(_code: u32, _ptrs: usize) -> i32 {
    0 // EXCEPTION_CONTINUE_SEARCH
}
extern "win64" fn _heapmin() -> i32 {
    0 // nichts zurückzugeben
}
/// Rundungsart laut <float.h>: 0 abschneiden, 1 nächste, 2 aufwärts, 3 abwärts
extern "win64" fn __fpe_flt_rounds() -> i32 {
    let mut csr = 0u32;
    // SAFETY: MXCSR in eine lokale Variable lesen
    unsafe { std::arch::asm!("stmxcsr [{0}]", in(reg) &mut csr) };
    [1, 3, 2, 0][(csr >> 13 & 3) as usize]
}
static THREAD_HANDLER: Mutex<Option<HashMap<u32, usize>>> = Mutex::new(None);
/// Merkt sich den Handler; ungültige Parameter melden die CRT-Funktionen hier immer über errno
extern "win64" fn _set_thread_local_invalid_parameter_handler(f: usize) -> usize {
    THREAD_HANDLER.lock().unwrap().get_or_insert_with(HashMap::new).insert(super::sync::tid(), f).unwrap_or(0)
}
unsafe extern "win64" fn _wcsrev(s: *mut u16) -> *mut u16 {
    std::slice::from_raw_parts_mut(s, super::wstr_len(s)).reverse();
    s
}
extern "win64" fn _lrotl(v: u32, n: i32) -> u32 {
    v.rotate_left(n as u32 & 31)
}
extern "win64" fn _lrotr(v: u32, n: i32) -> u32 {
    v.rotate_right(n as u32 & 31)
}
extern "win64" fn __sys_nerr() -> *const i32 {
    static N: i32 = 43;
    wow::low_static(crate::win::msvcrt::as_bytes(&N)) as *const i32
}
/// Feld der Meldungen von strerror, Nummern 0 bis 42 und „Unknown error“
extern "win64" fn __sys_errlist() -> usize {
    static LIST: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *LIST.get_or_init(|| {
        let ps = wow::ptr_size();
        // SAFETY: neuer Block mit 44 Zeigern, der so lange lebt wie der Prozess
        unsafe {
            let p = super::heap::malloc(44 * ps);
            for i in 0..44 {
                let s = super::msvcrt::strerror(i);
                wow::put_ptr(p.add(i as usize * ps), s as usize);
            }
            p as usize
        }
    })
}

macro_rules! t {
    ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
}
pub fn exports() -> super::ExportTable {
    t![
        InitializeProcThreadAttributeList,
        UpdateProcThreadAttribute,
        DeleteProcThreadAttributeList,
        ReadProcessMemory,
        WriteProcessMemory,
        FlushInstructionCache,
        CancelSynchronousIo,
        Beep,
        CopyFile2,
        GetUserGeoID,
        GetUserDefaultGeoName,
        GetGeoInfoW,
        GetFirmwareType,
        GetConsoleDisplayMode,
        SetThreadExecutionState,
        WriteConsoleOutputW,
        WriteConsoleOutputA,
    ]
}
pub fn crt_exports() -> super::ExportTable {
    t![
        _wspawnv,
        _wspawnve,
        _wexecv,
        _wexecve,
        _cwait,
        _wsystem,
        raise,
        _seh_filter_dll,
        _heapmin,
        __fpe_flt_rounds,
        _set_thread_local_invalid_parameter_handler,
        _wcsrev,
        _lrotl,
        _lrotr,
        __sys_nerr,
        __sys_errlist,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eigener_speicher() {
        let (a, mut b, mut n) = (0x1234_5678u32, 0u32, 0usize);
        // SAFETY: Adressen auf dem Stapel; Adresse 8 ist absichtlich ungültig
        unsafe {
            let done = &mut n as *mut usize as *mut u8;
            assert_eq!(ReadProcessMemory(usize::MAX, &a as *const _ as usize, &mut b as *mut _ as usize, 4, done), TRUE);
            assert_eq!((a, n), (b, 4));
            assert_eq!(ReadProcessMemory(usize::MAX, 8, &mut b as *mut _ as usize, 4, done), FALSE);
        }
    }

    #[test]
    fn rundung() {
        assert_eq!(__fpe_flt_rounds(), 1);
    }
}
