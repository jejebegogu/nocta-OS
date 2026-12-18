#![allow(non_snake_case, non_upper_case_globals)]
//! msvcrt.dll – eigene Implementierung der C-Laufzeit, wie sie mingw-w64-Programme nutzen.
//!
//! `FILE`-Objekte: Die Standardströme liegen im Array, das `__iob_func` liefert
//! (msvcrt-`FILE` ist auf x64 48 Bytes groß). Weitere Ströme (fopen …) in stdio.rs.

use super::printf::{self, VaList};
use super::ExportTable;
use std::cell::Cell;
use std::ffi::c_char;
use std::sync::Mutex;

const FILE_SIZE: usize = 48;
const EOF: i32 = -1;

#[repr(C, align(16))]
struct Iob([u8; FILE_SIZE * 3]);
static mut IOB: Iob = Iob([0; FILE_SIZE * 3]);

/// Ordnet einen `FILE*` einem Dateideskriptor zu.
fn file_fd(f: usize) -> Option<i32> {
    let base = &raw const IOB as usize;
    if f >= base && f < base + FILE_SIZE * 3 && (f - base) % FILE_SIZE == 0 {
        Some(((f - base) / FILE_SIZE) as i32)
    } else {
        None
    }
}

pub fn write_all(fd: i32, mut b: &[u8]) -> bool {
    while !b.is_empty() {
        let n = unsafe { libc::write(fd, b.as_ptr() as *const _, b.len()) };
        if n < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            set_errno(std::io::Error::last_os_error().raw_os_error().unwrap_or(libc::EIO));
            return false;
        }
        b = &b[n as usize..];
    }
    true
}

fn write_file(f: usize, b: &[u8]) -> bool {
    super::stdio::write(f, b)
}

/// Dateideskriptor eines Standardstroms (`None` für andere `FILE*`).
pub fn std_fd(f: usize) -> Option<i32> {
    file_fd(f)
}
/// `FILE*` des Standardstroms `i` (0 = stdin, 1 = stdout, 2 = stderr).
pub fn std_file(i: usize) -> usize {
    &raw const IOB as usize + i * FILE_SIZE
}
pub fn set_errno_pub(e: i32) {
    set_errno(e)
}
/// Aktueller Wert von `_fmode` (Standard-Textmodus für fopen).
///
/// # Safety
/// Liest eine vom Programm beschreibbare globale Variable; Zugriff nur aus dem Programmthread.
pub unsafe fn fmode() -> i32 {
    std::ptr::read_volatile(&raw const _fmode)
}

// ---- errno ------------------------------------------------------------------------------

thread_local! {
    static ERRNO: Cell<i32> = const { Cell::new(0) };
}
fn set_errno(e: i32) {
    ERRNO.with(|c| c.set(e));
}
extern "win64" fn _errno() -> *mut i32 {
    ERRNO.with(|c| c.as_ptr())
}

// ---- Programmstart (mingw-CRT) ----------------------------------------------------------

static mut _commode: i32 = 0;
static mut _fmode: i32 = 0;
static mut __initenv: *mut *mut c_char = std::ptr::null_mut();
/// Datenexporte `_acmdln`/`_wcmdln` (mingw-WinMain liest daraus lpCmdLine).
static mut _acmdln: *const u8 = std::ptr::null();
static mut _wcmdln: *const u16 = std::ptr::null();

/// Vom Setzen der Kommandozeile (kernel32) aufgerufen; die Puffer leben bis Prozessende.
pub(crate) fn set_cmdln(a: *const u8, w: *const u16) {
    // SAFETY: einmalig vor dem Programmstart gesetzt
    unsafe {
        _acmdln = a;
        _wcmdln = w;
    }
}
pub(crate) fn acmdln_ptr() -> *mut *const u8 {
    &raw mut _acmdln
}
pub(crate) fn wcmdln_ptr() -> *mut *const u16 {
    &raw mut _wcmdln
}

static ARGS: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn set_args(args: Vec<String>) {
    *ARGS.lock().unwrap() = args;
}
pub(crate) fn args() -> Vec<String> {
    ARGS.lock().unwrap().clone()
}
pub(crate) fn commode_ptr() -> *mut i32 {
    &raw mut _commode
}
pub(crate) fn fmode_ptr() -> *mut i32 {
    &raw mut _fmode
}
pub(crate) fn push_atexit(f: usize) {
    ATEXIT.lock().unwrap().push(f);
}
/// Umgebung als `KEY=VALUE`-Bytefolgen (für argv/envp-Tabellen).
pub(crate) fn env_entries() -> Vec<Vec<u8>> {
    std::env::vars_os()
        .map(|(k, v)| {
            let mut e = k.into_encoded_bytes();
            e.push(b'=');
            e.extend(v.into_encoded_bytes());
            e
        })
        .collect()
}
pub(crate) fn leak_cstrs(items: Vec<Vec<u8>>) -> *mut *mut c_char {
    leak_cstr_array(items.into_iter())
}

fn leak_cstr_array(items: impl Iterator<Item = Vec<u8>>) -> *mut *mut c_char {
    let mut ptrs: Vec<*mut c_char> = items
        .map(|mut v| {
            v.push(0);
            Box::leak(v.into_boxed_slice()).as_mut_ptr() as *mut c_char
        })
        .collect();
    ptrs.push(std::ptr::null_mut());
    Box::leak(ptrs.into_boxed_slice()).as_mut_ptr()
}

unsafe extern "win64" fn __getmainargs(
    argc: *mut i32,
    argv: *mut *mut *mut c_char,
    envp: *mut *mut *mut c_char,
    _wildcard: i32,
    _startinfo: usize,
) -> i32 {
    let args = ARGS.lock().unwrap().clone();
    *argc = args.len() as i32;
    *argv = leak_cstr_array(args.into_iter().map(String::into_bytes));
    let env = leak_cstr_array(std::env::vars_os().map(|(k, v)| {
        let mut e = k.into_encoded_bytes();
        e.push(b'=');
        e.extend(v.into_encoded_bytes());
        e
    }));
    *envp = env;
    __initenv = env;
    0
}

extern "win64" fn __set_app_type(_t: i32) {}
extern "win64" fn __setusermatherr(_f: usize) {}

unsafe extern "win64" fn _initterm(mut begin: *const usize, end: *const usize) {
    while begin < end {
        let f = *begin;
        if f != 0 {
            let f: extern "win64" fn() = std::mem::transmute(f);
            f();
        }
        begin = begin.add(1);
    }
}

unsafe extern "win64" fn _amsg_exit(code: i32) -> ! {
    eprintln!("runtime error R60{code:02}");
    std::process::exit(255)
}

// ---- atexit / onexit ---------------------------------------------------------------------

static ATEXIT: Mutex<Vec<usize>> = Mutex::new(Vec::new());

/// Führt registrierte Exit-Funktionen in umgekehrter Reihenfolge aus (genau einmal).
pub fn run_atexit() {
    loop {
        let f = ATEXIT.lock().unwrap().pop();
        match f {
            Some(f) => unsafe {
                let f: extern "win64" fn() = std::mem::transmute(f);
                f();
            },
            None => break,
        }
    }
    super::stdio::flush_all();
}

extern "win64" fn _onexit(f: usize) -> usize {
    ATEXIT.lock().unwrap().push(f);
    f
}
extern "win64" fn atexit(f: usize) -> i32 {
    ATEXIT.lock().unwrap().push(f);
    0
}
extern "win64" fn _cexit() {
    run_atexit();
}
extern "win64" fn exit(code: i32) -> ! {
    run_atexit();
    std::process::exit(code)
}
extern "win64" fn _exit(code: i32) -> ! {
    unsafe { libc::_exit(code) }
}
extern "win64" fn abort() -> ! {
    eprintln!("\nThis application has requested the Runtime to terminate it in an unusual way.");
    std::process::exit(3) // Windows-Exitcode von abort()
}

// ---- Sperren (_lock/_unlock) ---------------------------------------------------------------

const NLOCKS: usize = 64;
static LOCKS: Mutex<[usize; NLOCKS]> = Mutex::new([0; NLOCKS]);

fn crt_lock(n: i32) -> *mut libc::pthread_mutex_t {
    let mut l = LOCKS.lock().unwrap();
    let slot = &mut l[(n as usize) % NLOCKS];
    if *slot == 0 {
        let mut cs = 0usize;
        unsafe { super::kernel32_init_cs(&mut cs) };
        *slot = cs;
    }
    *slot as *mut libc::pthread_mutex_t
}
extern "win64" fn _lock(n: i32) {
    unsafe { libc::pthread_mutex_lock(crt_lock(n)) };
}
extern "win64" fn _unlock(n: i32) {
    unsafe { libc::pthread_mutex_unlock(crt_lock(n)) };
}

// ---- Locale / Zeichensatz ----------------------------------------------------------------

extern "win64" fn ___lc_codepage_func() -> u32 {
    65001
}
extern "win64" fn ___mb_cur_max_func() -> i32 {
    4 // UTF-8
}

/// msvcrt-`struct lconv` (10 Zeiger + 8 char).
#[repr(C)]
struct Lconv {
    p: [*const u8; 10],
    c: [u8; 8],
}
unsafe impl Sync for Lconv {}
static LCONV: Lconv = Lconv {
    p: [
        b".\0".as_ptr(),
        b"\0".as_ptr(),
        b"\0".as_ptr(),
        b"\0".as_ptr(),
        b"\0".as_ptr(),
        b"\0".as_ptr(),
        b"\0".as_ptr(),
        b"\0".as_ptr(),
        b"\0".as_ptr(),
        b"\0".as_ptr(),
    ],
    c: [127; 8], // CHAR_MAX = „nicht verfügbar“ (C-Locale)
};
extern "win64" fn localeconv() -> *const Lconv {
    &LCONV
}

// ---- Signale -----------------------------------------------------------------------------
// Handler werden gespeichert; Zustellung von Signalen an Windows-Programme folgt mit SEH (W5).
static SIGNALS: Mutex<[usize; 32]> = Mutex::new([0; 32]);
extern "win64" fn signal(sig: i32, handler: usize) -> usize {
    match SIGNALS.lock().unwrap().get_mut(sig as usize) {
        Some(slot) => std::mem::replace(slot, handler),
        None => {
            set_errno(libc::EINVAL);
            usize::MAX // SIG_ERR
        }
    }
}

pub(crate) use super::seh::__C_specific_handler;

// ---- Speicher ----------------------------------------------------------------------------

unsafe extern "win64" fn malloc(n: usize) -> *mut u8 {
    libc::malloc(n) as *mut u8
}
unsafe extern "win64" fn calloc(n: usize, s: usize) -> *mut u8 {
    libc::calloc(n, s) as *mut u8
}
unsafe extern "win64" fn realloc(p: *mut u8, n: usize) -> *mut u8 {
    libc::realloc(p as *mut _, n) as *mut u8
}
unsafe extern "win64" fn free(p: *mut u8) {
    libc::free(p as *mut _)
}
unsafe extern "win64" fn memcpy(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    std::ptr::copy_nonoverlapping(s, d, n);
    d
}
unsafe extern "win64" fn memmove(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    std::ptr::copy(s, d, n);
    d
}
unsafe extern "win64" fn memset(d: *mut u8, c: i32, n: usize) -> *mut u8 {
    std::ptr::write_bytes(d, c as u8, n);
    d
}
unsafe extern "win64" fn memcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    libc::memcmp(a as *const _, b as *const _, n)
}

// ---- Zeichenketten -----------------------------------------------------------------------

unsafe extern "win64" fn strlen(s: *const c_char) -> usize {
    libc::strlen(s)
}
unsafe extern "win64" fn strcmp(a: *const c_char, b: *const c_char) -> i32 {
    libc::strcmp(a, b)
}
unsafe extern "win64" fn strncmp(a: *const c_char, b: *const c_char, n: usize) -> i32 {
    libc::strncmp(a, b, n)
}
unsafe extern "win64" fn strcpy(d: *mut c_char, s: *const c_char) -> *mut c_char {
    libc::strcpy(d, s)
}
unsafe extern "win64" fn strncpy(d: *mut c_char, s: *const c_char, n: usize) -> *mut c_char {
    libc::strncpy(d, s, n)
}
unsafe extern "win64" fn strcat(d: *mut c_char, s: *const c_char) -> *mut c_char {
    libc::strcat(d, s)
}
unsafe extern "win64" fn strchr(s: *const c_char, c: i32) -> *mut c_char {
    libc::strchr(s, c)
}
unsafe extern "win64" fn strrchr(s: *const c_char, c: i32) -> *mut c_char {
    libc::strrchr(s, c)
}
unsafe extern "win64" fn strstr(h: *const c_char, n: *const c_char) -> *mut c_char {
    libc::strstr(h, n)
}
unsafe extern "win64" fn wcslen(s: *const u16) -> usize {
    super::wstr_len(s)
}

/// Windows-Fehlertexte entsprechen für die klassischen errno-Werte (1–42) denen von glibc
/// nicht exakt; wir liefern die msvcrt-Texte für die gängigen Codes.
extern "win64" fn strerror(e: i32) -> *const u8 {
    let s: &'static [u8] = match e {
        0 => b"No error\0",
        1 => b"Operation not permitted\0",
        2 => b"No such file or directory\0",
        3 => b"No such process\0",
        4 => b"Interrupted function call\0",
        5 => b"Input/output error\0",
        9 => b"Bad file descriptor\0",
        12 => b"Not enough space\0",
        13 => b"Permission denied\0",
        17 => b"File exists\0",
        22 => b"Invalid argument\0",
        24 => b"Too many open files\0",
        28 => b"No space left on device\0",
        32 => b"Broken pipe\0",
        33 => b"Domain error\0",
        34 => b"Result too large\0",
        _ => b"Unknown error\0",
    };
    s.as_ptr()
}

// ---- Ein-/Ausgabe ------------------------------------------------------------------------

extern "win64" fn __iob_func() -> *mut u8 {
    &raw mut IOB as *mut u8
}

unsafe extern "win64" fn fwrite(p: *const u8, size: usize, n: usize, f: usize) -> usize {
    let Some(total) = size.checked_mul(n) else {
        return 0;
    };
    if total == 0 {
        return 0;
    }
    if write_file(f, std::slice::from_raw_parts(p, total)) {
        n
    } else {
        0
    }
}
unsafe extern "win64" fn fputc(c: i32, f: usize) -> i32 {
    if write_file(f, &[c as u8]) {
        c & 0xff
    } else {
        EOF
    }
}
unsafe extern "win64" fn fputs(s: *const u8, f: usize) -> i32 {
    if write_file(f, super::cstr_bytes(s)) {
        0
    } else {
        EOF
    }
}
unsafe extern "win64" fn putchar(c: i32) -> i32 {
    if write_all(1, &[c as u8]) {
        c & 0xff
    } else {
        EOF
    }
}
unsafe extern "win64" fn puts(s: *const u8) -> i32 {
    let mut b = super::cstr_bytes(s).to_vec();
    b.push(b'\n');
    if write_all(1, &b) {
        0
    } else {
        EOF
    }
}

unsafe extern "win64" fn vfprintf(f: usize, fmt: *const u8, va: *const u64) -> i32 {
    let out = printf::format(super::cstr_bytes(fmt), &mut VaList(va), false);
    if write_file(f, &out) {
        out.len() as i32
    } else {
        -1
    }
}
unsafe extern "win64" fn vprintf(fmt: *const u8, va: *const u64) -> i32 {
    let out = printf::format(super::cstr_bytes(fmt), &mut VaList(va), false);
    if write_all(1, &out) {
        out.len() as i32
    } else {
        -1
    }
}
unsafe extern "win64" fn vsnprintf_impl(buf: *mut u8, cap: usize, fmt: *const u8, va: *const u64) -> i32 {
    let out = printf::format(super::cstr_bytes(fmt), &mut VaList(va), false);
    if cap > 0 && !buf.is_null() {
        let n = out.len().min(cap - 1);
        std::ptr::copy_nonoverlapping(out.as_ptr(), buf, n);
        *buf.add(n) = 0;
    }
    out.len() as i32
}
/// msvcrt-`_vsnprintf`: liefert -1, wenn der Puffer nicht reicht, und terminiert dann nicht.
unsafe extern "win64" fn _vsnprintf(buf: *mut u8, cap: usize, fmt: *const u8, va: *const u64) -> i32 {
    let out = printf::format(super::cstr_bytes(fmt), &mut VaList(va), false);
    let n = out.len().min(cap);
    std::ptr::copy_nonoverlapping(out.as_ptr(), buf, n);
    if out.len() < cap {
        *buf.add(out.len()) = 0;
        out.len() as i32
    } else if out.len() == cap {
        out.len() as i32
    } else {
        -1
    }
}
unsafe extern "win64" fn vsprintf(buf: *mut u8, fmt: *const u8, va: *const u64) -> i32 {
    let out = printf::format(super::cstr_bytes(fmt), &mut VaList(va), false);
    std::ptr::copy_nonoverlapping(out.as_ptr(), buf, out.len());
    *buf.add(out.len()) = 0;
    out.len() as i32
}

// Variadische Einstiegspunkte: Die Register-Argumente werden in den vom Aufrufer
// bereitgestellten Home-Bereich geschrieben; danach liegen alle Argumente zusammenhängend im
// Speicher (genau so ist ein Windows-va_list definiert) und die va_list-Variante wird aufgerufen.
macro_rules! variadic {
    ($name:ident, $impl:ident, $reg:literal, $fixed:literal) => {
        #[unsafe(naked)]
        extern "win64" fn $name() {
            std::arch::naked_asm!(
                "mov [rsp+8], rcx",
                "mov [rsp+16], rdx",
                "mov [rsp+24], r8",
                "mov [rsp+32], r9",
                "sub rsp, 40",
                concat!("lea ", $reg, ", [rsp+40+8+8*", $fixed, "]"),
                "call {f}",
                "add rsp, 40",
                "ret",
                f = sym $impl,
            )
        }
    };
}
pub(crate) use variadic;
variadic!(printf, vprintf, "rdx", 1);
variadic!(fprintf, vfprintf, "r8", 2);
variadic!(sprintf, vsprintf, "r8", 2);
variadic!(snprintf, vsnprintf_impl, "r9", 3);
variadic!(_snprintf, _vsnprintf, "r9", 3);

pub fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut v = t![
        _errno,
        __getmainargs,
        __set_app_type,
        __setusermatherr,
        _initterm,
        _amsg_exit,
        _onexit,
        atexit,
        _cexit,
        exit,
        _exit,
        abort,
        _lock,
        _unlock,
        ___lc_codepage_func,
        ___mb_cur_max_func,
        localeconv,
        signal,
        __C_specific_handler,
        malloc,
        calloc,
        realloc,
        free,
        memcpy,
        memmove,
        memset,
        memcmp,
        strlen,
        strcmp,
        strncmp,
        strcpy,
        strncpy,
        strcat,
        strchr,
        strrchr,
        strstr,
        wcslen,
        strerror,
        __iob_func,
        fwrite,
        fputc,
        fputs,
        putchar,
        puts,
        vfprintf,
        vprintf,
        _vsnprintf,
        vsprintf,
        printf,
        fprintf,
        sprintf,
        snprintf,
        _snprintf,
    ];
    v.push(("vsnprintf", vsnprintf_impl as *const () as usize));
    // Datenexporte: der IAT-Eintrag erhält die Adresse der Variablen.
    v.push(("_commode", &raw mut _commode as usize));
    v.push(("_fmode", &raw mut _fmode as usize));
    v.push(("__initenv", &raw mut __initenv as usize));
    v.push(("_acmdln", &raw mut _acmdln as usize));
    v.push(("_wcmdln", &raw mut _wcmdln as usize));
    v.push(("__p__acmdln", __p__acmdln as *const () as usize));
    v.push(("__p__wcmdln", __p__wcmdln as *const () as usize));
    v
}

extern "win64" fn __p__acmdln() -> *mut *const u8 {
    acmdln_ptr()
}
extern "win64" fn __p__wcmdln() -> *mut *const u16 {
    wcmdln_ptr()
}
