#![allow(non_snake_case, non_upper_case_globals)]
//! Universal C Runtime (ucrtbase.dll bzw. `api-ms-win-crt-*-l1-1-0.dll`) und vcruntime140.dll –
//! die Laufzeit, gegen die MSVC-Programme (und mingw mit UCRT) gebaut sind (Stufe W3).
//!
//! Gemeinsame Funktionen (malloc, str*, fopen …) stammen aus msvcrt.rs/stdio.rs. Hier steht nur,
//! was die UCRT anders macht: Start über `_configure_narrow_argv`/`__p___argc`, `_initterm_e`,
//! onexit-Tabellen, die printf-Familie über `__stdio_common_v*` mit Optionsbits, zweistellige
//! Exponenten (C99) und `__acrt_iob_func` statt `__iob_func`.

use super::printf::{self, VaList, TWO_DIGIT_EXPONENT};
use super::ExportTable;
use std::ffi::c_char;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

// ---- Start ------------------------------------------------------------------------------

/// Datenzellen, deren Adressen das Programm bekommt (__p___argc …). Ein Block auf dem Heap,
/// damit er in 32-Bit-Programmen unter 2 GiB liegt (D-030); Zeiger in Zeigergröße des Programms.
mod cell {
    pub const ARGC: usize = 0;
    pub const ARGV: usize = 8;
    pub const WARGV: usize = 16;
    pub const ENVIRON: usize = 24;
    pub const WENVIRON: usize = 32;
    pub const DAYLIGHT: usize = 40;
    pub const TIMEZONE: usize = 48;
    /// char *_tzname[2]: zwei Zeiger hintereinander
    pub const TZNAME: usize = 56;
    pub const SIZE: usize = 72;
}
fn cells() -> *mut u8 {
    static BLOCK: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *BLOCK.get_or_init(|| Box::leak(vec![0u8; cell::SIZE].into_boxed_slice()).as_mut_ptr() as usize) as *mut u8
}
fn at(off: usize) -> *mut u8 {
    // SAFETY: innerhalb des Blocks
    unsafe { cells().add(off) }
}
fn get(off: usize) -> usize {
    // SAFETY: Zelle im Block
    unsafe { crate::wow::get_ptr(at(off)) }
}
fn set(off: usize, v: usize) {
    // SAFETY: Zelle im Block
    unsafe { crate::wow::put_ptr(at(off), v) }
}

pub(super) fn leak_wstrs(items: impl Iterator<Item = String>) -> usize {
    let ptrs: Vec<usize> = items
        .map(|s| {
            let mut w: Vec<u16> = s.encode_utf16().collect();
            w.push(0);
            Box::leak(w.into_boxed_slice()).as_mut_ptr() as usize
        })
        .chain(std::iter::once(0))
        .collect();
    if crate::wow::active() {
        let p32: Vec<u32> = ptrs.iter().map(|&p| p as u32).collect();
        return Box::leak(p32.into_boxed_slice()).as_mut_ptr() as usize;
    }
    Box::leak(ptrs.into_boxed_slice()).as_mut_ptr() as usize
}

unsafe extern "win64" fn _configure_narrow_argv(_mode: i32) -> i32 {
    let a = super::msvcrt::args();
    *(at(cell::ARGC) as *mut i32) = a.len() as i32;
    set(cell::ARGV, super::msvcrt::leak_cstrs(a.into_iter().map(String::into_bytes).collect()) as usize);
    0
}
unsafe extern "win64" fn _configure_wide_argv(_mode: i32) -> i32 {
    let a = super::msvcrt::args();
    *(at(cell::ARGC) as *mut i32) = a.len() as i32;
    set(cell::WARGV, leak_wstrs(a.into_iter()));
    0
}
unsafe extern "win64" fn _initialize_narrow_environment() -> i32 {
    set(cell::ENVIRON, super::msvcrt::leak_cstrs(super::msvcrt::env_entries()) as usize);
    0
}
unsafe extern "win64" fn _initialize_wide_environment() -> i32 {
    set(cell::WENVIRON, leak_wstrs(super::msvcrt::env_entries().into_iter().map(|e| String::from_utf8_lossy(&e).into_owned())));
    0
}
unsafe extern "win64" fn _get_initial_narrow_environment() -> *mut *mut c_char {
    if get(cell::ENVIRON) == 0 {
        _initialize_narrow_environment();
    }
    get(cell::ENVIRON) as *mut *mut c_char
}
unsafe extern "win64" fn _get_initial_wide_environment() -> *mut *mut u16 {
    if get(cell::WENVIRON) == 0 {
        _initialize_wide_environment();
    }
    get(cell::WENVIRON) as *mut *mut u16
}
extern "win64" fn __p___argc() -> *mut i32 {
    at(cell::ARGC) as *mut i32
}
unsafe extern "win64" fn __p___argv() -> *mut *mut *mut c_char {
    if get(cell::ARGV) == 0 {
        _configure_narrow_argv(1);
    }
    at(cell::ARGV) as *mut *mut *mut c_char
}
unsafe extern "win64" fn __p___wargv() -> *mut *mut *mut u16 {
    if get(cell::WARGV) == 0 {
        _configure_wide_argv(1);
    }
    at(cell::WARGV) as *mut *mut *mut u16
}
unsafe extern "win64" fn __p__environ() -> *mut *mut *mut c_char {
    _get_initial_narrow_environment();
    at(cell::ENVIRON) as *mut *mut *mut c_char
}
unsafe extern "win64" fn __p__wenviron() -> *mut *mut *mut u16 {
    _get_initial_wide_environment();
    at(cell::WENVIRON) as *mut *mut *mut u16
}
extern "win64" fn __p__commode() -> *mut i32 {
    super::msvcrt::commode_ptr()
}
extern "win64" fn __p__fmode() -> *mut i32 {
    super::msvcrt::fmode_ptr()
}
unsafe extern "win64" fn _set_fmode(m: i32) -> i32 {
    *super::msvcrt::fmode_ptr() = m;
    0
}
extern "win64" fn _set_app_type(_t: i32) {}
static NEW_MODE: AtomicUsize = AtomicUsize::new(0);
extern "win64" fn _set_new_mode(m: i32) -> i32 {
    NEW_MODE.swap(m as usize, Ordering::Relaxed) as i32
}
extern "win64" fn _query_new_mode() -> i32 {
    NEW_MODE.load(Ordering::Relaxed) as i32
}
/// Wir führen kein Locale pro Thread: Einstellung wird gespeichert und zurückgegeben.
static THREAD_LOCALE: AtomicUsize = AtomicUsize::new(2); // _DISABLE_PER_THREAD_LOCALE
extern "win64" fn _configthreadlocale(v: i32) -> i32 {
    if v == 0 {
        THREAD_LOCALE.load(Ordering::Relaxed) as i32
    } else {
        THREAD_LOCALE.swap(v as usize, Ordering::Relaxed) as i32
    }
}

/// `_initterm_e`: Initialisierer mit Rückgabewert; der erste Fehler bricht ab.
unsafe extern "win64" fn _initterm_e(begin: *const u8, end: *const u8) -> i32 {
    let mut p = begin;
    while p < end {
        let f = crate::wow::get_ptr(p);
        if f != 0 {
            let r = crate::wow::call_app(f, &[]) as i32;
            if r != 0 {
                return r;
            }
        }
        p = p.add(crate::wow::ptr_size());
    }
    0
}

// ---- Programmende -------------------------------------------------------------------------

extern "win64" fn _crt_atexit(f: usize) -> i32 {
    super::msvcrt::push_atexit(f);
    0
}
static QUICK_EXIT: Mutex<Vec<usize>> = Mutex::new(Vec::new());
extern "win64" fn _crt_at_quick_exit(f: usize) -> i32 {
    QUICK_EXIT.lock().unwrap().push(f);
    0
}
extern "win64" fn quick_exit(code: i32) -> ! {
    loop {
        let f = QUICK_EXIT.lock().unwrap().pop();
        match f {
            Some(f) => {
                // SAFETY: vom Programm registrierte Funktion ohne Argumente
                unsafe { crate::wow::call_app(f, &[]) };
            }
            None => break,
        }
    }
    super::process::note_exit_code(code);
    unsafe { libc::_exit(code) }
}
static TLS_EXIT_CB: AtomicUsize = AtomicUsize::new(0);
extern "win64" fn _register_thread_local_exe_atexit_callback(cb: usize) {
    TLS_EXIT_CB.store(cb, Ordering::Relaxed);
}
fn run_exit() {
    let cb = TLS_EXIT_CB.swap(0, Ordering::Relaxed);
    if cb != 0 {
        const DLL_PROCESS_DETACH: u32 = 0;
        let base = crate::loader::THREAD_SETUP.get().map_or(0, |s| s.base);
        // SAFETY: vom Programm registrierter TLS-Callback.
        unsafe { crate::wow::call_app(cb, &[base, DLL_PROCESS_DETACH as usize, 0]) };
    }
    super::msvcrt::run_atexit();
}
extern "win64" fn exit(code: i32) -> ! {
    run_exit();
    crate::modules::process_detach();
    std::process::exit(code)
}
extern "win64" fn _cexit() {
    run_exit();
}
extern "win64" fn _c_exit() {
    super::stdio::flush_all();
}

/// onexit-Tabelle der UCRT: drei Zeiger {first, last, end} auf ein Array von Funktionszeigern
/// (Zeiger in der Breite des Programms, D-030).
unsafe fn ot_get(t: *mut u8, i: usize) -> usize {
    crate::wow::get_ptr(t.add(i * crate::wow::ptr_size()))
}
unsafe fn ot_set(t: *mut u8, i: usize, v: usize) {
    crate::wow::put_ptr(t.add(i * crate::wow::ptr_size()), v)
}
unsafe extern "win64" fn _initialize_onexit_table(t: *mut u8) -> i32 {
    if t.is_null() {
        return -1;
    }
    for i in 0..3 {
        ot_set(t, i, 0);
    }
    0
}
unsafe extern "win64" fn _register_onexit_function(t: *mut u8, f: usize) -> i32 {
    if t.is_null() {
        return -1;
    }
    let ps = crate::wow::ptr_size();
    let (first, last, end) = (ot_get(t, 0), ot_get(t, 1), ot_get(t, 2));
    let len = if first == 0 { 0 } else { (last - first) / ps };
    let cap = if first == 0 { 0 } else { (end - first) / ps };
    let mut first = first;
    if len == cap {
        let new_cap = (cap * 2).max(8);
        let p = super::heap::realloc(first as *mut u8, new_cap * ps) as usize;
        if p == 0 {
            return -1;
        }
        first = p;
        ot_set(t, 0, p);
        ot_set(t, 2, p + new_cap * ps);
    }
    crate::wow::put_ptr((first + len * ps) as *mut u8, f);
    ot_set(t, 1, first + (len + 1) * ps);
    0
}
unsafe extern "win64" fn _execute_onexit_table(t: *mut u8) -> i32 {
    if t.is_null() {
        return -1;
    }
    let ps = crate::wow::ptr_size();
    let (first, last) = (ot_get(t, 0), ot_get(t, 1));
    for i in 0..3 {
        ot_set(t, i, 0);
    }
    if first != 0 {
        let mut p = last;
        while p > first {
            p -= ps;
            let f = crate::wow::get_ptr(p as *const u8);
            if f != 0 {
                crate::wow::call_app(f, &[]);
            }
        }
        super::heap::free(first as *mut u8);
    }
    0
}

// ---- Fehlerbehandlung ------------------------------------------------------------------------

static INVALID_PARAM_HANDLER: AtomicUsize = AtomicUsize::new(0);
extern "win64" fn _set_invalid_parameter_handler(h: usize) -> usize {
    INVALID_PARAM_HANDLER.swap(h, Ordering::Relaxed)
}
extern "win64" fn _get_invalid_parameter_handler() -> usize {
    INVALID_PARAM_HANDLER.load(Ordering::Relaxed)
}
pub(super) fn invalid_parameter() {
    _invalid_parameter_noinfo()
}
/// (Versatz der Normalzeit in Sekunden, Sommerzeit vorhanden)
pub(super) fn zone() -> (i32, i32) {
    // SAFETY: eigene Zellen
    unsafe {
        _tzset();
        (*__timezone(), *__daylight())
    }
}
extern "win64" fn _invalid_parameter_noinfo() {
    let h = INVALID_PARAM_HANDLER.load(Ordering::Relaxed);
    if h != 0 {
        // (expression, function, file, line, reserved) – ohne Debug-Infos alles 0
        // SAFETY: vom Programm gesetzter Handler (expr, func, file, line, reserved)
        unsafe { crate::wow::call_app(h, &[0, 0, 0, 0, 0]) };
        return;
    }
    eprintln!("nocta-pe: ungültiger Parameter an eine CRT-Funktion – Programm wird beendet");
    super::process::note_exit_code(0xC000_0417u32 as i32);
    unsafe { libc::_exit(0xC000_0417u32 as i32) } // STATUS_INVALID_CRUNTIME_PARAMETER
}
extern "win64" fn _invalid_parameter_noinfo_noreturn() -> ! {
    _invalid_parameter_noinfo();
    super::process::note_exit_code(0xC000_0417u32 as i32);
    unsafe { libc::_exit(0xC000_0417u32 as i32) }
}
extern "win64" fn terminate() -> ! {
    eprintln!("nocta-pe: terminate() aufgerufen");
    unsafe { libc::_exit(3) }
}
/// SEH-Filter des MSVC-Starts. Ohne SEH-Zustellung (KI-PE-001) kommt hier nie eine Ausnahme an;
/// „weitersuchen“ ist die neutrale Antwort.
extern "win64" fn _seh_filter_exe(_code: u32, _ptrs: usize) -> i32 {
    0 // EXCEPTION_CONTINUE_SEARCH
}
/// Gleitkommazustand zurücksetzen: x87 initialisieren, MXCSR auf Standard.
extern "win64" fn _fpreset() {
    // SAFETY: setzt nur den Gleitkomma-Steuerzustand des aktuellen Threads zurück.
    unsafe {
        let mxcsr: u32 = 0x1F80;
        std::arch::asm!("fninit", "ldmxcsr [{0}]", in(reg) &mxcsr);
    }
}

// ---- Zeitzone -----------------------------------------------------------------------------

unsafe extern "C" {
    fn tzset();
}

unsafe extern "win64" fn _tzset() {
    tzset();
    let now = libc::time(std::ptr::null_mut());
    let year_start = now - now % (365 * 86400);
    let mut names = [String::new(), String::new()];
    let mut offs = [0i64; 2];
    let mut dst = false;
    for (i, t) in [year_start + 15 * 86400, year_start + 196 * 86400].into_iter().enumerate() {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        offs[i] = tm.tm_gmtoff;
        dst |= tm.tm_isdst > 0;
        if !tm.tm_zone.is_null() {
            names[i] = std::ffi::CStr::from_ptr(tm.tm_zone).to_string_lossy().into_owned();
        }
    }
    // Normalzeit = kleinerer Versatz (gilt für Nord- und Südhalbkugel)
    let (std_i, dst_i) = if offs[0] <= offs[1] { (0, 1) } else { (1, 0) };
    *(at(cell::TIMEZONE) as *mut i32) = -(offs[std_i] as i32);
    *(at(cell::DAYLIGHT) as *mut i32) = dst as i32;
    for (slot, i) in [(0, std_i), (1, dst_i)] {
        let mut b = names[i].clone().into_bytes();
        b.push(0);
        let p = Box::leak(b.into_boxed_slice()).as_mut_ptr() as usize;
        crate::wow::put_ptr(at(cell::TZNAME + slot * crate::wow::ptr_size()), p);
    }
}
unsafe extern "win64" fn __daylight() -> *mut i32 {
    at(cell::DAYLIGHT) as *mut i32
}
unsafe extern "win64" fn __timezone() -> *mut i32 {
    at(cell::TIMEZONE) as *mut i32
}
unsafe extern "win64" fn __tzname() -> *mut *mut c_char {
    if get(cell::TZNAME) == 0 {
        _tzset();
    }
    at(cell::TZNAME) as *mut *mut c_char
}

// ---- stdio ----------------------------------------------------------------------------

extern "win64" fn __acrt_iob_func(i: u32) -> usize {
    super::msvcrt::std_file(i.min(2) as usize)
}

const LEGACY_VSPRINTF_NULL_TERMINATION: u64 = 1;
const STANDARD_SNPRINTF_BEHAVIOR: u64 = 2;
const LEGACY_THREE_DIGIT_EXPONENTS: u64 = 16;

unsafe fn fmt(options: u64, f: &[u8], va: *const u64, wide: bool) -> Vec<u8> {
    TWO_DIGIT_EXPONENT.with(|t| t.set(options & LEGACY_THREE_DIGIT_EXPONENTS == 0));
    let out = printf::format(f, &mut VaList(va), wide);
    TWO_DIGIT_EXPONENT.with(|t| t.set(false));
    out
}

unsafe extern "win64" fn __stdio_common_vfprintf(options: u64, file: usize, f: *const u8, _loc: usize, va: *const u64) -> i32 {
    let out = fmt(options, super::cstr_bytes(f), va, false);
    if super::stdio::write(file, &out) {
        out.len() as i32
    } else {
        -1
    }
}

/// Wide-Variante: Format als UTF-16, `%s` meint Breitzeichen; Ausgabe als UTF-8 (unsere
/// ANSI-Codepage, KI-PE-003).
unsafe extern "win64" fn __stdio_common_vfwprintf(options: u64, file: usize, f: *const u16, _loc: usize, va: *const u64) -> i32 {
    let w = std::slice::from_raw_parts(f, super::wstr_len(f));
    let narrow = String::from_utf16_lossy(w).into_bytes();
    let out = fmt(options, &narrow, va, true);
    let chars = String::from_utf8_lossy(&out).encode_utf16().count();
    if super::stdio::write(file, &out) {
        chars as i32
    } else {
        -1
    }
}

unsafe extern "win64" fn __stdio_common_vsprintf(
    options: u64,
    buf: *mut u8,
    count: usize,
    f: *const u8,
    _loc: usize,
    va: *const u64,
) -> i32 {
    let out = fmt(options, super::cstr_bytes(f), va, false);
    if buf.is_null() {
        // Längenabfrage: snprintf(NULL, 0, …)
        return out.len() as i32;
    }
    if out.len() < count {
        std::ptr::copy_nonoverlapping(out.as_ptr(), buf, out.len());
        *buf.add(out.len()) = 0;
        return out.len() as i32;
    }
    // Zu klein
    if count > 0 {
        let n = if options & (STANDARD_SNPRINTF_BEHAVIOR | LEGACY_VSPRINTF_NULL_TERMINATION) != 0 { count - 1 } else { count };
        std::ptr::copy_nonoverlapping(out.as_ptr(), buf, n);
        if n < count {
            *buf.add(n) = 0;
        }
    }
    if options & STANDARD_SNPRINTF_BEHAVIOR != 0 {
        out.len() as i32
    } else {
        -1
    }
}

/// `sprintf_s`-Familie: Puffer zu klein → leerer String und -1 (nach Aufruf des Handlers).
unsafe extern "win64" fn __stdio_common_vsprintf_s(
    options: u64,
    buf: *mut u8,
    count: usize,
    f: *const u8,
    _loc: usize,
    va: *const u64,
) -> i32 {
    let out = fmt(options, super::cstr_bytes(f), va, false);
    if buf.is_null() || count == 0 {
        _invalid_parameter_noinfo();
        return -1;
    }
    if out.len() >= count {
        *buf = 0;
        _invalid_parameter_noinfo();
        return -1;
    }
    std::ptr::copy_nonoverlapping(out.as_ptr(), buf, out.len());
    *buf.add(out.len()) = 0;
    out.len() as i32
}

// ---- vcruntime140 -----------------------------------------------------------------------

thread_local! {
    static CURRENT_EXCEPTION: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static CURRENT_EXCEPTION_CONTEXT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
extern "win64" fn __current_exception() -> *mut usize {
    // Zeiger auf die Zelle des Threads; ihr Inhalt folgt den laufenden catch-Blöcken
    CURRENT_EXCEPTION.with(|c| {
        let rec = super::cxxeh::current_record();
        if rec != 0 {
            c.set(rec);
        } else if c.get() != 0 {
            c.set(0);
        }
        c.as_ptr()
    })
}
extern "win64" fn __current_exception_context() -> *mut usize {
    CURRENT_EXCEPTION_CONTEXT.with(|c| c.as_ptr())
}
/// Gibt bei Programmende die Namenspuffer von `type_info::name()` frei. Wir legen keine an.
extern "win64" fn __std_type_info_destroy_list(_head: usize) {}
/// vcruntime-Startinitialisierung: nichts zu tun, Erfolg (1 = true).
extern "win64" fn __vcrt_initialize() -> u8 {
    1
}

/// Exporttabelle für ucrtbase und alle `api-ms-win-crt-*`-Namen (eine gemeinsame Tabelle).
pub fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut v = super::msvcrt::exports();
    v.retain(|(n, _)| !matches!(*n, "exit" | "_cexit"));
    v.extend(super::stdio::exports());
    v.extend(super::sync::msvcrt_exports());
    v.extend(super::crtmath::exports());
    v.extend(super::scanf::msvcrt_exports());
    v.extend(super::scanf::ucrt_exports());
    v.extend(super::crtmisc::msvcrt_exports());
    v.extend(super::crtextra::exports());
    v.extend(super::crtrest::exports());
    v.extend(super::crtfiles::exports());
    v.extend(super::coninput::crt_exports());
    v.extend(super::procmore::crt_exports());
    v.extend(t![
        _configure_narrow_argv,
        _configure_wide_argv,
        _initialize_narrow_environment,
        _initialize_wide_environment,
        _get_initial_narrow_environment,
        _get_initial_wide_environment,
        __p___argc,
        __p___argv,
        __p___wargv,
        __p__environ,
        __p__wenviron,
        __p__commode,
        __p__fmode,
        _set_fmode,
        _set_app_type,
        _set_new_mode,
        _query_new_mode,
        _configthreadlocale,
        _initterm_e,
        _crt_atexit,
        _crt_at_quick_exit,
        quick_exit,
        _register_thread_local_exe_atexit_callback,
        exit,
        _cexit,
        _c_exit,
        _initialize_onexit_table,
        _register_onexit_function,
        _execute_onexit_table,
        _set_invalid_parameter_handler,
        _get_invalid_parameter_handler,
        _invalid_parameter_noinfo,
        _invalid_parameter_noinfo_noreturn,
        terminate,
        _seh_filter_exe,
        _fpreset,
        _tzset,
        __daylight,
        __timezone,
        __tzname,
        __acrt_iob_func,
        __stdio_common_vfprintf,
        __stdio_common_vfwprintf,
        __stdio_common_vsprintf,
        __stdio_common_vsprintf_s,
        __stdio_common_vswprintf,
        __stdio_common_vswprintf_s,
        __stdio_common_vsnprintf_s,
        __stdio_common_vsnwprintf_s,
    ]);
    v.push(("__stdio_common_vfprintf_s", __stdio_common_vfprintf as *const () as usize));
    v.push(("__stdio_common_vfwprintf_s", __stdio_common_vfwprintf as *const () as usize));
    v.extend(super::crtextra::with_locale(&v));
    v
}

/// ucrtbase.dll unter allen Namen: dieselben Funktionen noch einmal mit dem Vorsatz `_o_` (so
/// binden Programme, die mit der Laufzeit aus dem Windows-SDK gebaut sind), dazu die Funktionen
/// aus vcruntime, die ucrtbase mitliefert.
pub fn private_exports() -> ExportTable {
    static ALL: std::sync::OnceLock<ExportTable> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        let mut v = exports();
        let prefixed: ExportTable = v.iter().map(|&(n, a)| (&*Box::leak(format!("_o_{n}").into_boxed_str()), a)).collect();
        v.extend(vcruntime_exports());
        v.extend(prefixed);
        v
    })
    .clone()
}

pub fn vcruntime_exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut v: ExportTable = super::msvcrt::exports()
        .into_iter()
        .filter(|(n, _)| {
            matches!(
                *n,
                "wcschr"
                    | "wcsrchr"
                    | "wcsstr"
                    | "_purecall"
                    | "memcpy"
                    | "memmove"
                    | "memset"
                    | "memcmp"
                    | "strchr"
                    | "strrchr"
                    | "strstr"
                    | "__C_specific_handler"
            )
        })
        .collect();
    v.extend(t![__current_exception, __current_exception_context, __std_type_info_destroy_list, __vcrt_initialize]);
    v.extend(super::cxxeh::vcruntime_exports());
    v.extend(super::vcrt::exports());
    v.extend(super::crtmisc::msvcrt_exports().into_iter().filter(|(n, _)| matches!(*n, "memchr" | "longjmp")));
    v.push(("__intrinsic_setjmp", super::crtmisc::_setjmp as *const () as usize));
    v
}

unsafe fn wide_fmt(options: u64, f: *const u16, va: *const u64) -> Vec<u16> {
    let narrow = String::from_utf16_lossy(std::slice::from_raw_parts(f, super::wstr_len(f))).into_bytes();
    String::from_utf8_lossy(&fmt(options, &narrow, va, true)).encode_utf16().collect()
}
unsafe extern "win64" fn __stdio_common_vswprintf(
    options: u64,
    buf: *mut u16,
    count: usize,
    f: *const u16,
    _loc: usize,
    va: *const u64,
) -> i32 {
    let out = wide_fmt(options, f, va);
    if buf.is_null() {
        return out.len() as i32;
    }
    if out.len() < count {
        std::ptr::copy_nonoverlapping(out.as_ptr(), buf, out.len());
        *buf.add(out.len()) = 0;
        return out.len() as i32;
    }
    if count > 0 {
        let n = if options & (STANDARD_SNPRINTF_BEHAVIOR | LEGACY_VSPRINTF_NULL_TERMINATION) != 0 { count - 1 } else { count };
        std::ptr::copy_nonoverlapping(out.as_ptr(), buf, n);
        if n < count {
            *buf.add(n) = 0;
        }
    }
    if options & STANDARD_SNPRINTF_BEHAVIOR != 0 {
        out.len() as i32
    } else {
        -1
    }
}
/// `_snprintf_s`/`_snwprintf_s`: höchstens `max` Zeichen (_TRUNCATE = so viel wie passt); -1 bei
/// Kürzung. Passt das Ergebnis trotz `max` nicht in den Puffer, ist es ein Parameterfehler.
unsafe fn store_s<T: Copy + Default>(out: &[T], buf: *mut T, size: usize, max: usize) -> i32 {
    if buf.is_null() || size == 0 {
        if buf.is_null() && size == 0 && max == 0 {
            return 0;
        }
        _invalid_parameter_noinfo();
        return -1;
    }
    let fits = out.len() < size;
    if out.len() > max || (!fits && max == usize::MAX) {
        let n = max.min(size - 1);
        if max != usize::MAX && max >= size {
            *buf = T::default();
            _invalid_parameter_noinfo();
            return -1;
        }
        std::ptr::copy_nonoverlapping(out.as_ptr(), buf, n);
        *buf.add(n) = T::default();
        return -1;
    }
    if !fits {
        *buf = T::default();
        _invalid_parameter_noinfo();
        return -1;
    }
    std::ptr::copy_nonoverlapping(out.as_ptr(), buf, out.len());
    *buf.add(out.len()) = T::default();
    out.len() as i32
}
unsafe extern "win64" fn __stdio_common_vsnprintf_s(
    options: u64,
    buf: *mut u8,
    size: usize,
    max: usize,
    f: *const u8,
    _loc: usize,
    va: *const u64,
) -> i32 {
    store_s(&fmt(options, super::cstr_bytes(f), va, false), buf, size, max)
}
unsafe extern "win64" fn __stdio_common_vsnwprintf_s(
    options: u64,
    buf: *mut u16,
    size: usize,
    max: usize,
    f: *const u16,
    _loc: usize,
    va: *const u64,
) -> i32 {
    store_s(&wide_fmt(options, f, va), buf, size, max)
}
unsafe extern "win64" fn __stdio_common_vswprintf_s(
    options: u64,
    buf: *mut u16,
    size: usize,
    f: *const u16,
    _loc: usize,
    va: *const u64,
) -> i32 {
    // Wie store_s, nur ist Überlänge hier immer ein Parameterfehler
    let out = wide_fmt(options, f, va);
    store_s(&out, buf, size, out.len())
}

/// Ist `dll` (normalisiert) ein Name der UCRT?
pub fn is_ucrt_name(dll: &str) -> bool {
    dll == "ucrtbase" || (dll.starts_with("api-ms-win-crt-") && dll.ends_with("-l1-1-0"))
}
