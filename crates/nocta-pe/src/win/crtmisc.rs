#![allow(non_snake_case)]
//! Kleinere CRT- und kernel32-Funktionen, die mingw-Laufzeiten (libstdc++, winpthreads)
//! beim Start brauchen: Umgebung, setjmp/longjmp, Speicher-/Zeichenkettenhilfen,
//! GetProcAddress/LoadLibrary für die eingebauten DLLs, Thread-Priorität, Prozessaffinität.

use super::ExportTable;
use crate::teb;
use std::collections::HashMap;
use std::ffi::{c_char, CStr};
use std::sync::Mutex;

// ---- Umgebung ------------------------------------------------------------------------------

unsafe extern "win64" fn getenv(name: *const c_char) -> *mut c_char {
    if name.is_null() {
        return std::ptr::null_mut();
    }
    let p = libc::getenv(name);
    if p.is_null() || !crate::wow::active() {
        return p;
    }
    // 32-Bit-Programme sehen nur Adressen unter 2 GiB: Wert als Kopie im
    // eigenen Heap ablegen (pro Name zwischengespeichert, damit wiederholte
    // Aufrufe nicht immer neuen Speicher belegen).
    static CACHE: std::sync::Mutex<std::collections::BTreeMap<Vec<u8>, usize>> = std::sync::Mutex::new(std::collections::BTreeMap::new());
    let key = CStr::from_ptr(name).to_bytes().to_vec();
    let val = CStr::from_ptr(p).to_bytes_with_nul();
    let mut c = CACHE.lock().unwrap();
    if let Some(&old) = c.get(&key) {
        if CStr::from_ptr(old as *const c_char).to_bytes_with_nul() == val {
            return old as *mut c_char;
        }
    }
    let low = Box::leak(val.to_vec().into_boxed_slice()).as_mut_ptr() as usize;
    c.insert(key, low);
    low as *mut c_char
}

/// _putenv("NAME=wert") bzw. "NAME=" zum Löschen
unsafe extern "win64" fn _putenv(s: *const c_char) -> i32 {
    if s.is_null() {
        return -1;
    }
    let t = CStr::from_ptr(s).to_string_lossy().into_owned();
    match t.split_once('=') {
        Some((k, v)) if !k.is_empty() => {
            if v.is_empty() {
                std::env::remove_var(k);
            } else {
                std::env::set_var(k, v);
            }
            0
        }
        _ => -1,
    }
}

// ---- Speicher und Zeichenketten -------------------------------------------------------------

unsafe extern "win64" fn memchr(p: *const u8, c: i32, n: usize) -> *const u8 {
    libc::memchr(p as *const _, c, n) as *const u8
}

unsafe extern "win64" fn _strdup(s: *const c_char) -> *mut c_char {
    if s.is_null() {
        return std::ptr::null_mut();
    }
    super::heap::strdup(s as *const u8) as *mut _ // passt zu msvcrt!free
}

unsafe fn utoa(mut v: u64, buf: *mut c_char, radix: i32, neg: bool) -> *mut c_char {
    if buf.is_null() || !(2..=36).contains(&radix) {
        return buf;
    }
    let mut tmp = Vec::with_capacity(66);
    loop {
        let d = (v % radix as u64) as u8;
        tmp.push(if d < 10 { b'0' + d } else { b'a' + d - 10 });
        v /= radix as u64;
        if v == 0 {
            break;
        }
    }
    if neg {
        tmp.push(b'-');
    }
    tmp.reverse();
    tmp.push(0);
    std::ptr::copy_nonoverlapping(tmp.as_ptr(), buf as *mut u8, tmp.len());
    buf
}
unsafe extern "win64" fn _ultoa(v: u32, buf: *mut c_char, radix: i32) -> *mut c_char {
    utoa(v as u64, buf, radix, false)
}
unsafe extern "win64" fn _ui64toa(v: u64, buf: *mut c_char, radix: i32) -> *mut c_char {
    utoa(v, buf, radix, false)
}
unsafe extern "win64" fn _itoa(v: i32, buf: *mut c_char, radix: i32) -> *mut c_char {
    // Wie MS: nur zur Basis 10 mit Vorzeichen, sonst als vorzeichenlose 32-Bit-Zahl
    if radix == 10 && v < 0 {
        utoa((v as i64).unsigned_abs(), buf, radix, true)
    } else {
        utoa(v as u32 as u64, buf, radix, false)
    }
}
unsafe extern "win64" fn _ltoa(v: i32, buf: *mut c_char, radix: i32) -> *mut c_char {
    _itoa(v, buf, radix)
}
unsafe extern "win64" fn _i64toa(v: i64, buf: *mut c_char, radix: i32) -> *mut c_char {
    if radix == 10 && v < 0 {
        utoa(v.unsigned_abs(), buf, radix, true)
    } else {
        utoa(v as u64, buf, radix, false)
    }
}

// ---- setjmp / longjmp ----------------------------------------------------------------------
// _JUMP_BUFFER (x64): Frame 0, Rbx 8, Rsp 0x10, Rbp 0x18, Rsi 0x20, Rdi 0x28, R12–R15 0x30–0x48,
// Rip 0x50, MxCsr 0x58, FpCsr 0x5C, Xmm6–Xmm15 ab 0x60.
// longjmp springt direkt zurück; Abwickeln über Frame (__finally/Destruktoren) fehlt (KI-PE-001).

#[unsafe(naked)]
pub(super) extern "win64" fn _setjmp(_buf: *mut u8, _frame: usize) -> i32 {
    std::arch::naked_asm!(
        "mov [rcx], rdx",
        "mov [rcx+0x08], rbx",
        "lea rax, [rsp+8]",
        "mov [rcx+0x10], rax",
        "mov [rcx+0x18], rbp",
        "mov [rcx+0x20], rsi",
        "mov [rcx+0x28], rdi",
        "mov [rcx+0x30], r12",
        "mov [rcx+0x38], r13",
        "mov [rcx+0x40], r14",
        "mov [rcx+0x48], r15",
        "mov rax, [rsp]",
        "mov [rcx+0x50], rax",
        "stmxcsr [rcx+0x58]",
        "fnstcw [rcx+0x5C]",
        "movdqu [rcx+0x60], xmm6",
        "movdqu [rcx+0x70], xmm7",
        "movdqu [rcx+0x80], xmm8",
        "movdqu [rcx+0x90], xmm9",
        "movdqu [rcx+0xA0], xmm10",
        "movdqu [rcx+0xB0], xmm11",
        "movdqu [rcx+0xC0], xmm12",
        "movdqu [rcx+0xD0], xmm13",
        "movdqu [rcx+0xE0], xmm14",
        "movdqu [rcx+0xF0], xmm15",
        "xor eax, eax",
        "ret",
    )
}

#[unsafe(naked)]
extern "win64" fn longjmp(_buf: *const u8, _val: i32) -> ! {
    std::arch::naked_asm!(
        "mov eax, edx",
        "test eax, eax",
        "jnz 2f",
        "mov eax, 1",
        "2:",
        "mov rbx, [rcx+0x08]",
        "mov rbp, [rcx+0x18]",
        "mov rsi, [rcx+0x20]",
        "mov rdi, [rcx+0x28]",
        "mov r12, [rcx+0x30]",
        "mov r13, [rcx+0x38]",
        "mov r14, [rcx+0x40]",
        "mov r15, [rcx+0x48]",
        "ldmxcsr [rcx+0x58]",
        "fldcw [rcx+0x5C]",
        "movdqu xmm6, [rcx+0x60]",
        "movdqu xmm7, [rcx+0x70]",
        "movdqu xmm8, [rcx+0x80]",
        "movdqu xmm9, [rcx+0x90]",
        "movdqu xmm10, [rcx+0xA0]",
        "movdqu xmm11, [rcx+0xB0]",
        "movdqu xmm12, [rcx+0xC0]",
        "movdqu xmm13, [rcx+0xD0]",
        "movdqu xmm14, [rcx+0xE0]",
        "movdqu xmm15, [rcx+0xF0]",
        "mov rsp, [rcx+0x10]",
        "jmp qword ptr [rcx+0x50]",
    )
}

// ---- Module der eingebauten DLLs ------------------------------------------------------------
// Eingebaute DLLs haben kein Image im Speicher. Ihr Modul-Handle liegt in einem eigenen Bereich;
// dort steht nur ein PE-Kopf zum Lesen (modhead.rs).

const PSEUDO_MODULE_BASE64: usize = 0x7FFF_F000_0000;
/// Pseudo-Handles eingebauter DLLs; in 32-Bit-Programmen unter 2 GiB (D-030)
fn pseudo_base() -> usize {
    if crate::wow::active() {
        crate::wow::PSEUDO_MODULES
    } else {
        PSEUDO_MODULE_BASE64
    }
}
static MODULES: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn module_handle(dll: &str) -> Option<usize> {
    let n = super::normalize_dll(dll);
    if !super::is_builtin(&n) {
        return None;
    }
    let mut m = MODULES.lock().unwrap();
    let i = m.iter().position(|x| *x == n).unwrap_or_else(|| {
        super::modhead::map(&n, pseudo_base() + m.len() * 0x10000);
        m.push(n);
        m.len() - 1
    });
    Some(pseudo_base() + i * 0x10000)
}

/// Ergänzt GetModuleHandle um die eingebauten DLLs.
pub fn builtin_module(name: &str) -> usize {
    module_handle(name).unwrap_or(0)
}

const DONT_RESOLVE_DLL_REFERENCES: u32 = 0x1;
const LOAD_LIBRARY_AS_DATAFILE: u32 = 0x2;
const LOAD_LIBRARY_AS_IMAGE_RESOURCE: u32 = 0x20;
const LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE: u32 = 0x40;

/// Bringt das Programm für diese eingebaute DLL eine eigene Fassung mit, die es laden will?
///
/// Windows sucht zuerst im Ordner des Programms und nimmt einen vollen Pfad beim Wort; nur die
/// „KnownDLLs“ kommen immer aus dem System. RichEdit gehört nicht dazu, und die Fassungen
/// unterscheiden sich stark: Office bringt eine mit eigenen Fensterklassen und Funktionen mit. Bei
/// allen anderen Bibliotheken bleibt es bei der eingebauten, die zum Rest der Schicht passt.
fn own_copy(name: &str, file: &str) -> bool {
    if !matches!(super::normalize_dll(file).as_str(), "riched20" | "msftedit") {
        return false;
    }
    let windows = super::paths::to_unix("C:\\Windows").ok();
    crate::modules::search(name, None).is_some_and(|p| !windows.is_some_and(|w| p.starts_with(w)))
}

unsafe fn load_library(name: Option<String>, flags: u32) -> usize {
    let Some(name) = name else {
        teb::set_last_error(87);
        return 0;
    };
    let file = name.rsplit(['\\', '/']).next().unwrap_or(&name).to_string();
    if own_copy(&name, &file) {
        if let Ok(h) = crate::modules::load(&name, None) {
            return h;
        }
    }
    if let Some(h) = module_handle(&file) {
        return h;
    }
    // Mitgelieferte PE-DLL (KI-PE-018); Suche relativ zum Modul des Aufrufers ist der EXE-Ordner
    let r = if flags & (LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE | LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE) != 0 {
        crate::modules::load_datafile(&name, None)
    } else {
        if flags & DONT_RESOLVE_DLL_REFERENCES != 0 {
            eprintln!("nocta-pe: LoadLibraryEx mit DONT_RESOLVE_DLL_REFERENCES lädt {name} vollständig (KI-PE-018)");
        }
        crate::modules::load(&name, None)
    };
    match r {
        Ok(h) => h,
        Err(e) => {
            if std::env::var_os("NOCTA_PE_TRACE").is_some() {
                eprintln!("nocta-pe: LoadLibrary({name}) → nicht vorhanden");
            }
            teb::set_last_error(e);
            0
        }
    }
}
unsafe extern "win64" fn LoadLibraryA(n: *const u8) -> usize {
    load_library(super::fs::str_a(n), 0)
}
unsafe extern "win64" fn LoadLibraryW(n: *const u16) -> usize {
    load_library(super::fs::str_w(n), 0)
}
unsafe extern "win64" fn LoadLibraryExA(n: *const u8, _f: usize, fl: u32) -> usize {
    load_library(super::fs::str_a(n), fl)
}
unsafe extern "win64" fn LoadLibraryExW(n: *const u16, _f: usize, fl: u32) -> usize {
    load_library(super::fs::str_w(n), fl)
}
pub(super) extern "win64" fn FreeLibrary(h: usize) -> i32 {
    if h >= pseudo_base() && h < pseudo_base() + 256 * 0x10000 {
        return 1; // eingebaute DLLs bleiben immer geladen
    }
    if crate::modules::free(h) {
        1
    } else {
        teb::set_last_error(6); // ERROR_INVALID_HANDLE
        0
    }
}
extern "win64" fn DisableThreadLibraryCalls(h: usize) -> i32 {
    if h >= pseudo_base() && h < pseudo_base() + 256 * 0x10000 {
        return 1;
    }
    crate::modules::disable_thread_calls(h) as i32
}

unsafe extern "win64" fn GetProcAddress(h: usize, name: *const u8) -> usize {
    let main = *super::kernel32::MAIN_IMAGE.lock().unwrap();
    let builtin = h >= pseudo_base() && h < pseudo_base() + 256 * 0x10000;
    // PE-Images (EXE, mitgelieferte DLLs): Exporttabelle im Speicher, auch nach Ordinal
    if !builtin && h != 0 && (h == main || crate::modules::by_base(h).is_some()) {
        let ord = (name as usize) < 0x10000;
        let found = if ord {
            crate::modules::export_address(h, &crate::modules::Sym::Ordinal(name as usize as u16))
        } else {
            match CStr::from_ptr(name as *const c_char).to_str() {
                Ok(s) => crate::modules::export_address(h, &crate::modules::Sym::Name(s)),
                Err(_) => None,
            }
        };
        if let Some(a) = found {
            return a;
        }
        if std::env::var_os("NOCTA_PE_TRACE").is_some() {
            let what =
                if ord { format!("#{}", name as usize) } else { CStr::from_ptr(name as *const c_char).to_string_lossy().into_owned() };
            let m = crate::modules::by_base(h).map_or("EXE".to_string(), |m| m.name);
            eprintln!("nocta-pe: GetProcAddress({m}, {what}) → nicht vorhanden");
        }
        teb::set_last_error(127);
        return 0;
    }
    let sym = if (name as usize) < 0x10000 {
        // Ordinalzahl einer eingebauten DLL: nur die dokumentierten sind bekannt
        let dll = h.checked_sub(pseudo_base()).and_then(|o| MODULES.lock().unwrap().get(o / 0x10000).cloned());
        dll.and_then(|d| super::ordinal_name(&d, name as usize as u16))
    } else {
        CStr::from_ptr(name as *const c_char).to_str().ok()
    };
    let Some(sym) = sym else {
        if std::env::var_os("NOCTA_PE_TRACE").is_some() && (name as usize) < 0x10000 {
            eprintln!("nocta-pe: GetProcAddress(#{}) → Ordinalzahl unbekannt", name as usize);
        }
        teb::set_last_error(127);
        return 0;
    };
    if h >= pseudo_base() {
        let idx = (h - pseudo_base()) / 0x10000;
        let dll = MODULES.lock().unwrap().get(idx).cloned();
        if let Some(t) = dll.and_then(|d| super::builtin_exports(&d)) {
            if let Some((_, a)) = t.iter().find(|(n, _)| *n == sym) {
                if crate::wow::active() {
                    // 32-Bit-Programme bekommen den Übergangs-Stub bzw. die Datenzelle unter 2 GiB
                    let dll = MODULES.lock().unwrap().get(idx).cloned().unwrap_or_default();
                    if let Some(d) = crate::wow::data_import(&dll, sym) {
                        return d;
                    }
                    return crate::wow::thunk_for(&dll, sym, *a) as usize;
                }
                return crate::calltrace64::wrap_loaded(|| MODULES.lock().unwrap().get(idx).cloned().unwrap_or_default(), sym, *a);
            }
        }
    }
    // Exporte des Haupt-Images (selten) werden noch nicht durchsucht
    let _ = main;
    if std::env::var_os("NOCTA_PE_TRACE").is_some() {
        let dll = if h >= pseudo_base() { MODULES.lock().unwrap().get((h - pseudo_base()) / 0x10000).cloned() } else { None };
        eprintln!("nocta-pe: GetProcAddress({}, {sym}) → nicht vorhanden", dll.as_deref().unwrap_or("?"));
    }
    teb::set_last_error(127); // ERROR_PROC_NOT_FOUND
    0
}

// ---- Threads und Prozess ----------------------------------------------------------------------

/// Thread-Prioritäten werden gespeichert und zurückgegeben, ändern aber die Planung unter Linux
/// nicht (ohne Rechte darf ein Prozess seine Priorität nur senken) – siehe KI-PE-006.
/// Zu jedem Thread: Stufe und ob THREAD_MODE_BACKGROUND_BEGIN aktiv ist.
static PRIORITIES: Mutex<Option<HashMap<usize, (i32, bool)>>> = Mutex::new(None);

fn thread_key(h: usize) -> usize {
    if h == usize::MAX - 1 {
        super::sync::tid() as usize | (1 << 62)
    } else {
        h
    }
}
extern "win64" fn GetThreadPriority(h: usize) -> i32 {
    match PRIORITIES.lock().unwrap().as_ref().and_then(|m| m.get(&thread_key(h)).copied()) {
        // Im Hintergrundbetrieb meldet Windows die abgesenkte Grundstufe (4 statt 8)
        Some((_, true)) => -4,
        Some((p, false)) => p,
        None => 0,
    }
}
pub(super) extern "win64" fn SetThreadPriority(h: usize, p: i32) -> i32 {
    let mut g = PRIORITIES.lock().unwrap();
    let (level, background) = g.get_or_insert_with(HashMap::new).entry(thread_key(h)).or_insert((0, false));
    let error = match p {
        0x1_0000 | 0x2_0000 => {
            let begin = p == 0x1_0000; // THREAD_MODE_BACKGROUND_BEGIN, sonst _END
            match std::mem::replace(background, begin) == begin {
                false => return 1,
                true if begin => 400, // ERROR_THREAD_MODE_ALREADY_BACKGROUND
                true => 401,          // ERROR_THREAD_MODE_NOT_BACKGROUND
            }
        }
        -15..=15 => {
            *level = p;
            return 1;
        }
        _ => 87, // ERROR_INVALID_PARAMETER
    };
    teb::set_last_error(error);
    0
}

unsafe extern "win64" fn GetProcessAffinityMask(_p: usize, proc_mask: *mut usize, sys_mask: *mut usize) -> i32 {
    let mut set: libc::cpu_set_t = std::mem::zeroed();
    let mut mask = 0usize;
    if libc::sched_getaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &mut set) == 0 {
        for i in 0..64 {
            if libc::CPU_ISSET(i, &set) {
                mask |= 1 << i;
            }
        }
    } else {
        mask = 1;
    }
    let all = {
        let n = libc::sysconf(libc::_SC_NPROCESSORS_CONF).clamp(1, 64) as u32;
        if n == 64 {
            usize::MAX
        } else {
            (1usize << n) - 1
        }
    };
    if !proc_mask.is_null() {
        crate::wow::put_ptr(proc_mask as *mut u8, mask);
    }
    if !sys_mask.is_null() {
        crate::wow::put_ptr(sys_mask as *mut u8, all);
    }
    1
}

const CURRENT_PROCESS: usize = usize::MAX;
const CURRENT_THREAD: usize = usize::MAX - 1;

/// DuplicateHandle mit einem fremden Prozess auf mindestens einer Seite: über dessen Vermittler
unsafe fn duplicate_across(sp: usize, src: usize, tp: usize, out: *mut usize, access: u32, opts: u32) -> i32 {
    const DUPLICATE_CLOSE_SOURCE: u32 = 1;
    const DUPLICATE_SAME_ACCESS: u32 = 2;
    let pid = |p: usize| if p == CURRENT_PROCESS { Some(std::process::id()) } else { super::sync::process_state(p).map(|s| s.0) };
    let close = opts & DUPLICATE_CLOSE_SOURCE != 0;
    // Ohne Zielprozess und Zielhandle wird die Quelle nur geschlossen
    let keep = !out.is_null();
    let (Some(source), Some(target)) = (pid(sp), if keep { pid(tp) } else { Some(std::process::id()) }) else {
        teb::set_last_error(6); // ERROR_INVALID_HANDLE
        return 0;
    };
    let access = (opts & DUPLICATE_SAME_ACCESS == 0).then_some(access);
    match super::xproc::duplicate(source, src, target, access, close, keep) {
        Ok(new) => {
            if keep {
                crate::wow::put_ptr(out as *mut u8, new);
            }
            1
        }
        Err(e) => {
            teb::set_last_error(e);
            0
        }
    }
}

/// DuplicateHandle innerhalb des eigenen Prozesses: Sync-Objekte bekommen ein zweites Handle
/// auf dasselbe Objekt, Dateideskriptoren werden mit dup() verdoppelt.
pub(super) unsafe extern "win64" fn DuplicateHandle(
    sp: usize,
    src: usize,
    tp: usize,
    out: *mut usize,
    access: u32,
    inherit: i32,
    opts: u32,
) -> i32 {
    use super::handles::{self, Object};
    let own = |p: usize| p == CURRENT_PROCESS || super::sync::process_state(p).is_some_and(|s| s.0 == std::process::id());
    if !own(sp) || !own(tp) {
        return duplicate_across(sp, src, tp, out, access, opts);
    }
    let new = match src {
        CURRENT_THREAD => super::sync::duplicate(CURRENT_THREAD),
        CURRENT_PROCESS => super::sync::duplicate(super::sync::own_process_object()),
        h => match handles::get(h) {
            Some(Object::Sync) => super::sync::duplicate(h),
            Some(Object::Mapping) => {
                const DUPLICATE_SAME_ACCESS: u32 = 2;
                match super::filemap::duplicate(h, (opts & DUPLICATE_SAME_ACCESS == 0).then_some(access)) {
                    Ok(new) => Some(new),
                    Err(e) => {
                        teb::set_last_error(e);
                        return 0;
                    }
                }
            }
            Some(Object::Fd { fd, .. }) => {
                let d = libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3);
                (d >= 0).then(|| {
                    let n = handles::insert(Object::Fd { fd: d, owned: true });
                    super::aio::duplicated(h, n);
                    n
                })
            }
            _ => None,
        },
    };
    let Some(new) = new else {
        teb::set_last_error(6); // ERROR_INVALID_HANDLE
        return 0;
    };
    if opts & 1 != 0 && src != CURRENT_THREAD && src != CURRENT_PROCESS {
        handles::close(src); // DUPLICATE_CLOSE_SOURCE
    }
    if inherit != 0 {
        super::kernelmore::SetHandleInformation(new, 1, 1); // HANDLE_FLAG_INHERIT
    }
    if !out.is_null() {
        crate::wow::put_ptr(out as *mut u8, new);
    } else {
        handles::close(new);
    }
    1
}

/// OutputDebugString geht unter Windows an einen angehängten Debugger, sonst ins Leere.
/// Mit NOCTA_PE_DEBUGSTRING=1 landet der Text auf stderr.
unsafe extern "win64" fn OutputDebugStringA(s: *const u8) {
    if std::env::var_os("NOCTA_PE_DEBUGSTRING").is_some() {
        if let Some(t) = super::fs::str_a(s) {
            eprintln!("[debug] {}", t.trim_end());
        }
    }
}
unsafe extern "win64" fn OutputDebugStringW(s: *const u16) {
    if std::env::var_os("NOCTA_PE_DEBUGSTRING").is_some() {
        if let Some(t) = super::fs::str_w(s) {
            eprintln!("[debug] {}", t.trim_end());
        }
    }
}

/// Mehrbyte-Zeichensatz: Die CRT läuft in UTF-8 (Codepage 65001, siehe ___lc_codepage_func).
/// UTF-8 ist für die _mbc-Tabellen kein DBCS – es gibt keine Lead-Bytes (wie bei MS-CRT).
extern "win64" fn _ismbblead(_c: u32) -> i32 {
    0
}
extern "win64" fn _ismbbtrail(_c: u32) -> i32 {
    0
}

pub fn msvcrt_exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        getenv,
        _putenv,
        memchr,
        _strdup,
        _ultoa,
        _ui64toa,
        _itoa,
        _ltoa,
        _i64toa,
        _setjmp,
        longjmp,
        _ismbblead,
        _ismbbtrail,
        __crtGetShowWindowMode
    ]
}

/// STARTUPINFOA/W (104 Bytes): keine Vorgaben vom Elternprozess (dwFlags = 0),
/// damit gilt für ShowWindow das nCmdShow des Programms (SW_SHOWDEFAULT).
pub(crate) unsafe extern "win64" fn GetStartupInfoA(si: *mut u8) {
    std::ptr::write_bytes(si, 0, 104);
    *(si as *mut u32) = 104;
}
unsafe extern "win64" fn GetStartupInfoW(si: *mut u8) {
    GetStartupInfoA(si)
}

/// Laufzeit 2012/2013: nCmdShow für WinMain; ohne Vorgabe des Elternprozesses SW_SHOWDEFAULT
extern "win64" fn __crtGetShowWindowMode() -> i32 {
    10
}

pub fn kernel32_exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        GetStartupInfoA,
        GetStartupInfoW,
        LoadLibraryA,
        LoadLibraryW,
        LoadLibraryExA,
        LoadLibraryExW,
        FreeLibrary,
        DisableThreadLibraryCalls,
        GetProcAddress,
        GetThreadPriority,
        SetThreadPriority,
        GetProcessAffinityMask,
        DuplicateHandle,
        OutputDebugStringA,
        OutputDebugStringW,
    ]
}
