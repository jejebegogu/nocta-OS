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

static mut ARGC: i32 = 0;
static mut ARGV: *mut *mut c_char = std::ptr::null_mut();
static mut WARGV: *mut *mut u16 = std::ptr::null_mut();
static mut ENVIRON: *mut *mut c_char = std::ptr::null_mut();
static mut WENVIRON: *mut *mut u16 = std::ptr::null_mut();

fn leak_wstrs(items: impl Iterator<Item = String>) -> *mut *mut u16 {
    let mut ptrs: Vec<*mut u16> = items
        .map(|s| {
            let mut w: Vec<u16> = s.encode_utf16().collect();
            w.push(0);
            Box::leak(w.into_boxed_slice()).as_mut_ptr()
        })
        .collect();
    ptrs.push(std::ptr::null_mut());
    Box::leak(ptrs.into_boxed_slice()).as_mut_ptr()
}

unsafe extern "win64" fn _configure_narrow_argv(_mode: i32) -> i32 {
    let a = super::msvcrt::args();
    ARGC = a.len() as i32;
    ARGV = super::msvcrt::leak_cstrs(a.into_iter().map(String::into_bytes).collect());
    0
}
unsafe extern "win64" fn _configure_wide_argv(_mode: i32) -> i32 {
    let a = super::msvcrt::args();
    ARGC = a.len() as i32;
    WARGV = leak_wstrs(a.into_iter());
    0
}
unsafe extern "win64" fn _initialize_narrow_environment() -> i32 {
    ENVIRON = super::msvcrt::leak_cstrs(super::msvcrt::env_entries());
    0
}
unsafe extern "win64" fn _initialize_wide_environment() -> i32 {
    WENVIRON = leak_wstrs(super::msvcrt::env_entries().into_iter().map(|e| String::from_utf8_lossy(&e).into_owned()));
    0
}
unsafe extern "win64" fn _get_initial_narrow_environment() -> *mut *mut c_char {
    if ENVIRON.is_null() {
        _initialize_narrow_environment();
    }
    ENVIRON
}
unsafe extern "win64" fn _get_initial_wide_environment() -> *mut *mut u16 {
    if WENVIRON.is_null() {
        _initialize_wide_environment();
    }
    WENVIRON
}
extern "win64" fn __p___argc() -> *mut i32 {
    &raw mut ARGC
}
unsafe extern "win64" fn __p___argv() -> *mut *mut *mut c_char {
    if ARGV.is_null() {
        _configure_narrow_argv(1);
    }
    &raw mut ARGV
}
unsafe extern "win64" fn __p___wargv() -> *mut *mut *mut u16 {
    if WARGV.is_null() {
        _configure_wide_argv(1);
    }
    &raw mut WARGV
}
unsafe extern "win64" fn __p__environ() -> *mut *mut *mut c_char {
    _get_initial_narrow_environment();
    &raw mut ENVIRON
}
unsafe extern "win64" fn __p__wenviron() -> *mut *mut *mut u16 {
    _get_initial_wide_environment();
    &raw mut WENVIRON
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
unsafe extern "win64" fn _initterm_e(mut begin: *const usize, end: *const usize) -> i32 {
    while begin < end {
        let f = *begin;
        if f != 0 {
            let f: extern "win64" fn() -> i32 = std::mem::transmute(f);
            let r = f();
            if r != 0 {
                return r;
            }
        }
        begin = begin.add(1);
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
            // SAFETY: vom Programm registrierte Funktion ohne Argumente.
            Some(f) => unsafe { std::mem::transmute::<usize, extern "win64" fn()>(f)() },
            None => break,
        }
    }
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
        let f: extern "win64" fn(usize, u32, usize) = unsafe { std::mem::transmute(cb) };
        f(base, DLL_PROCESS_DETACH, 0);
    }
    super::msvcrt::run_atexit();
}
extern "win64" fn exit(code: i32) -> ! {
    run_exit();
    std::process::exit(code)
}
extern "win64" fn _cexit() {
    run_exit();
}
extern "win64" fn _c_exit() {
    super::stdio::flush_all();
}

/// onexit-Tabelle der UCRT: drei Zeiger {first, last, end} auf ein Array von Funktionszeigern.
#[repr(C)]
struct OnexitTable {
    first: *mut usize,
    last: *mut usize,
    end: *mut usize,
}
unsafe extern "win64" fn _initialize_onexit_table(t: *mut OnexitTable) -> i32 {
    if t.is_null() {
        return -1;
    }
    (*t).first = std::ptr::null_mut();
    (*t).last = std::ptr::null_mut();
    (*t).end = std::ptr::null_mut();
    0
}
unsafe extern "win64" fn _register_onexit_function(t: *mut OnexitTable, f: usize) -> i32 {
    if t.is_null() {
        return -1;
    }
    let t = &mut *t;
    let len = if t.first.is_null() { 0 } else { t.last.offset_from(t.first) as usize };
    let cap = if t.first.is_null() { 0 } else { t.end.offset_from(t.first) as usize };
    if len == cap {
        let new_cap = (cap * 2).max(8);
        let p = super::heap::realloc(t.first as *mut u8, new_cap * 8) as *mut usize;
        if p.is_null() {
            return -1;
        }
        t.first = p;
        t.end = p.add(new_cap);
    }
    *t.first.add(len) = f;
    t.last = t.first.add(len + 1);
    0
}
unsafe extern "win64" fn _execute_onexit_table(t: *mut OnexitTable) -> i32 {
    if t.is_null() {
        return -1;
    }
    let t = &mut *t;
    let (first, last) = (t.first, t.last);
    t.first = std::ptr::null_mut();
    t.last = std::ptr::null_mut();
    t.end = std::ptr::null_mut();
    if !first.is_null() {
        let mut p = last;
        while p > first {
            p = p.sub(1);
            if *p != 0 {
                std::mem::transmute::<usize, extern "win64" fn()>(*p)();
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
extern "win64" fn _invalid_parameter_noinfo() {
    let h = INVALID_PARAM_HANDLER.load(Ordering::Relaxed);
    if h != 0 {
        // (expression, function, file, line, reserved) – ohne Debug-Infos alles 0
        let f: extern "win64" fn(usize, usize, usize, u32, usize) = unsafe { std::mem::transmute(h) };
        f(0, 0, 0, 0, 0);
        return;
    }
    eprintln!("nocta-pe: ungültiger Parameter an eine CRT-Funktion – Programm wird beendet");
    unsafe { libc::_exit(0xC000_0417u32 as i32) } // STATUS_INVALID_CRUNTIME_PARAMETER
}
extern "win64" fn _invalid_parameter_noinfo_noreturn() -> ! {
    _invalid_parameter_noinfo();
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

static mut DAYLIGHT: i32 = 0;
static mut TIMEZONE: i32 = 0;
static mut TZNAME: [*mut c_char; 2] = [std::ptr::null_mut(); 2];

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
    TIMEZONE = -(offs[std_i] as i32);
    DAYLIGHT = dst as i32;
    for (slot, i) in [(0, std_i), (1, dst_i)] {
        let mut b = names[i].clone().into_bytes();
        b.push(0);
        TZNAME[slot] = Box::leak(b.into_boxed_slice()).as_mut_ptr() as *mut c_char;
    }
}
unsafe extern "win64" fn __daylight() -> *mut i32 {
    &raw mut DAYLIGHT
}
unsafe extern "win64" fn __timezone() -> *mut i32 {
    &raw mut TIMEZONE
}
unsafe extern "win64" fn __tzname() -> *mut *mut c_char {
    if TZNAME[0].is_null() {
        _tzset();
    }
    (&raw mut TZNAME) as *mut *mut c_char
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
    CURRENT_EXCEPTION.with(|c| c.as_ptr())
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
    ]);
    v
}

pub fn vcruntime_exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut v: ExportTable = super::msvcrt::exports()
        .into_iter()
        .filter(|(n, _)| {
            matches!(*n, "memcpy" | "memmove" | "memset" | "memcmp" | "strchr" | "strrchr" | "strstr" | "__C_specific_handler")
        })
        .collect();
    v.extend(t![__current_exception, __current_exception_context, __std_type_info_destroy_list, __vcrt_initialize]);
    v.extend(super::cxxeh::vcruntime_exports());
    v
}

/// Ist `dll` (normalisiert) ein Name der UCRT?
pub fn is_ucrt_name(dll: &str) -> bool {
    dll == "ucrtbase" || (dll.starts_with("api-ms-win-crt-") && dll.ends_with("-l1-1-0"))
}
