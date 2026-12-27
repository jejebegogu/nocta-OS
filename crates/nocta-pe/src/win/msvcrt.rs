#![allow(non_snake_case, non_upper_case_globals)]
//! msvcrt.dll – eigene Implementierung der C-Laufzeit, wie sie mingw-w64-Programme nutzen.
//!
//! `FILE`-Objekte: Die Standardströme liegen im Array, das `__iob_func` liefert
//! (msvcrt-`FILE` ist auf x64 48 Bytes groß). Weitere Ströme (fopen …) in stdio.rs.

use super::printf::{self, VaList};
use super::ExportTable;
use std::cell::Cell;
use std::ffi::c_char;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Mutex;

const FILE_SIZE: usize = 48;
const EOF: i32 = -1;

#[repr(C, align(16))]
struct Iob([u8; FILE_SIZE * 3]);
static mut IOB: Iob = Iob([0; FILE_SIZE * 3]);
/// 32-Bit-Programme (D-030): `_iob` unter 2 GiB mit 32-Byte-`FILE`
static IOB32: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
const FILE_SIZE32: usize = 32;

/// Anfang und Elementgröße des `_iob`-Arrays
fn iob() -> (usize, usize) {
    match IOB32.load(std::sync::atomic::Ordering::Relaxed) {
        0 => (&raw const IOB as usize, FILE_SIZE),
        b => (b, FILE_SIZE32),
    }
}

/// Ordnet einen `FILE*` einem Dateideskriptor zu.
fn file_fd(f: usize) -> Option<i32> {
    let (base, size) = iob();
    if f >= base && f < base + size * 3 && (f - base) % size == 0 {
        Some(((f - base) / size) as i32)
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
    let (base, size) = iob();
    base + i * size
}
pub fn set_errno_pub(e: i32) {
    set_errno(e)
}
pub fn errno_pub() -> i32 {
    // SAFETY: Zelle des aktuellen Threads
    unsafe { *errno_ptr() }
}
/// Befehlszeile (UTF-8, UTF-16) wie `_acmdln`/`_wcmdln`
pub(crate) fn command_line() -> (*const u8, *const u16) {
    // SAFETY: einmalig vor dem Programmstart gesetzt (set_cmdln)
    unsafe {
        (
            super::super::wow::get_ptr(acmdln_ptr() as *const u8) as *const u8,
            super::super::wow::get_ptr(wcmdln_ptr() as *const u8) as *const u16,
        )
    }
}
/// Aktueller Wert von `_fmode` (Standard-Textmodus für fopen).
///
/// # Safety
/// Liest eine vom Programm beschreibbare globale Variable; Zugriff nur aus dem Programmthread.
pub unsafe fn fmode() -> i32 {
    std::ptr::read_volatile(fmode_ptr())
}

// ---- errno ------------------------------------------------------------------------------

thread_local! {
    static ERRNO: Cell<i32> = const { Cell::new(0) };
}
/// errno des Threads; 32-Bit-Programme bekommen eine Zelle im TEB32 (unter 2 GiB)
fn errno_ptr() -> *mut i32 {
    if crate::wow::active() {
        (crate::wow::thread().teb + crate::wow::TEB_ERRNO) as *mut i32
    } else {
        ERRNO.with(|c| c.as_ptr())
    }
}
/// Bis 34 zählen Linux und Windows gleich, danach nicht mehr (Werte aus <errno.h> der UCRT)
fn windows_errno(e: i32) -> i32 {
    match e {
        libc::EDEADLK => 36,
        libc::ENAMETOOLONG => 38,
        libc::ENOLCK => 39,
        libc::ENOSYS => 40,
        libc::ENOTEMPTY => 41,
        libc::EILSEQ => 42,
        libc::ELOOP => 114,
        libc::EOVERFLOW => 132,
        libc::ETIMEDOUT => 138,
        libc::ENOTSUP => 129,
        _ => e,
    }
}
fn set_errno(e: i32) {
    let e = windows_errno(e);
    // SAFETY: Zelle des aktuellen Threads
    unsafe { *errno_ptr() = e };
}
extern "win64" fn _errno() -> *mut i32 {
    errno_ptr()
}

// ---- Programmstart (mingw-CRT) ----------------------------------------------------------

static mut _commode: i32 = 0;
static mut _fmode: i32 = 0;
static mut __initenv: *mut *mut c_char = std::ptr::null_mut();
static mut __winitenv: usize = 0;
/// Datenexporte `_acmdln`/`_wcmdln` (mingw-WinMain liest daraus lpCmdLine).
static mut _acmdln: *const u8 = std::ptr::null();
static mut _wcmdln: *const u16 = std::ptr::null();

/// Vom Setzen der Kommandozeile (kernel32) aufgerufen; die Puffer leben bis Prozessende.
pub(crate) fn set_cmdln(a: *const u8, w: *const u16) {
    // SAFETY: einmalig vor dem Programmstart gesetzt; 32 Bit: 4-Byte-Zellen (Puffer liegen
    // dann bereits unter 2 GiB)
    unsafe {
        match DATA32.get() {
            Some(d) => {
                *(d.acmdln as *mut u32) = a as u32;
                *(d.wcmdln as *mut u32) = w as u32;
            }
            None => {
                _acmdln = a;
                _wcmdln = w;
            }
        }
    }
}
/// Zeiger auf die Variable `_acmdln` (32 Bit: 4-Byte-Zelle unter 2 GiB, siehe [`data32`])
pub(crate) fn acmdln_ptr() -> *mut *const u8 {
    match DATA32.get() {
        Some(d) => d.acmdln as *mut *const u8,
        None => &raw mut _acmdln,
    }
}
pub(crate) fn wcmdln_ptr() -> *mut *const u16 {
    match DATA32.get() {
        Some(d) => d.wcmdln as *mut *const u16,
        None => &raw mut _wcmdln,
    }
}

/// Datenexporte für 32-Bit-Programme: Zellen unter 2 GiB (Zeiger 4 Byte)
struct Data32 {
    commode: usize,
    fmode: usize,
    initenv: usize,
    acmdln: usize,
    wcmdln: usize,
}
static DATA32: std::sync::OnceLock<Data32> = std::sync::OnceLock::new();

/// Beim Umschalten auf 32 Bit (wow::activate): `_iob` und Datenzellen unter 2 GiB anlegen.
pub(crate) fn activate32() {
    // Nach wow::activate liefert der Allokator Speicher unter 2 GiB
    let block = Box::leak(vec![0u8; FILE_SIZE32 * 3 + 64].into_boxed_slice()).as_mut_ptr() as usize;
    IOB32.store(block, std::sync::atomic::Ordering::Relaxed);
    let cells = Box::leak(vec![0u32; 8].into_boxed_slice()).as_mut_ptr() as usize;
    let _ = DATA32.set(Data32 { commode: cells, fmode: cells + 4, initenv: cells + 8, acmdln: cells + 12, wcmdln: cells + 16 });
}

/// Adresse eines Datenexports für 32-Bit-Programme
pub(crate) fn data32(name: &str) -> Option<usize> {
    let d = DATA32.get()?;
    match name {
        "_commode" => Some(d.commode),
        "_fmode" => Some(d.fmode),
        "__initenv" => Some(d.initenv),
        "__winitenv" => Some(d.commode + 24),
        "_acmdln" => Some(d.acmdln),
        "_wcmdln" => Some(d.wcmdln),
        "_iob" => Some(iob().0),
        "__mb_cur_max" => {
            // SAFETY: eigene Zelle unter 2 GiB
            unsafe { *((d.commode + 20) as *mut i32) = ___mb_cur_max_func() };
            Some(d.commode + 20)
        }
        _ => None,
    }
}

static ARGS: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn set_args(args: Vec<String>) {
    *ARGS.lock().unwrap() = args;
}
pub(crate) fn args() -> Vec<String> {
    ARGS.lock().unwrap().clone()
}
pub(crate) fn commode_ptr() -> *mut i32 {
    match DATA32.get() {
        Some(d) => d.commode as *mut i32,
        None => &raw mut _commode,
    }
}
pub(crate) fn fmode_ptr() -> *mut i32 {
    match DATA32.get() {
        Some(d) => d.fmode as *mut i32,
        None => &raw mut _fmode,
    }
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

/// Kopie im C-Speicher: Programme geben argv und seine Einträge mit `free` frei (StdUtils.dll in den
/// Installern von electron-builder).
fn on_heap<T: Copy>(v: &[T]) -> usize {
    // SAFETY: frischer Block in passender Größe, 16-Byte-Ausrichtung reicht für jeden Typ hier
    unsafe {
        let p = super::heap::malloc(std::mem::size_of_val(v)) as *mut T;
        assert!(!p.is_null(), "nocta-pe: kein Speicher für die Programmargumente");
        std::ptr::copy_nonoverlapping(v.as_ptr(), p, v.len());
        p as usize
    }
}

/// NULL-terminiertes Feld von Zeichenketten samt Abschlusszeichen; Einträge in Zeigergröße des
/// Programms.
pub(super) fn string_array<T: Copy>(items: impl Iterator<Item = Vec<T>>) -> usize {
    let ptrs: Vec<usize> = items.map(|v| on_heap(&v)).chain([0]).collect();
    if crate::wow::active() {
        let p32: Vec<u32> = ptrs.iter().map(|&p| p as u32).collect();
        return on_heap(&p32);
    }
    on_heap(&ptrs)
}

fn leak_cstr_array(items: impl Iterator<Item = Vec<u8>>) -> *mut *mut c_char {
    string_array(items.map(|mut v| {
        v.push(0);
        v
    })) as *mut *mut c_char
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
    crate::wow::put_ptr(argv as *mut u8, leak_cstr_array(args.into_iter().map(String::into_bytes)) as usize);
    let env = leak_cstr_array(std::env::vars_os().map(|(k, v)| {
        let mut e = k.into_encoded_bytes();
        e.push(b'=');
        e.extend(v.into_encoded_bytes());
        e
    }));
    crate::wow::put_ptr(envp as *mut u8, env as usize);
    match DATA32.get() {
        Some(d) => *(d.initenv as *mut u32) = env as u32,
        None => __initenv = env,
    }
    0
}

/// Wie `__getmainargs`, mit UTF-16 (Programme mit wmain)
unsafe extern "win64" fn __wgetmainargs(argc: *mut i32, argv: *mut u8, envp: *mut u8, _wildcard: i32, _startinfo: usize) -> i32 {
    let args = args();
    *argc = args.len() as i32;
    crate::wow::put_ptr(argv, super::ucrt::leak_wstrs(args.into_iter()));
    let env = super::ucrt::leak_wstrs(env_entries().into_iter().map(|e| String::from_utf8_lossy(&e).into_owned()));
    crate::wow::put_ptr(envp, env);
    match data32("__winitenv") {
        Some(cell) => *(cell as *mut u32) = env as u32,
        None => __winitenv = env,
    }
    0
}

extern "win64" fn __set_app_type(_t: i32) {}
extern "win64" fn __setusermatherr(_f: usize) {}

unsafe extern "win64" fn _initterm(mut begin: *const usize, end: *const usize) {
    while begin < end {
        let f = crate::wow::get_ptr(begin as *const u8);
        if f != 0 {
            crate::wow::call_app(f, &[]);
        }
        begin = (begin as *const u8).add(crate::wow::ptr_size()) as *const usize;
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
            // SAFETY: vom Programm registrierte Exit-Funktion
            Some(f) => unsafe {
                crate::wow::call_app(f, &[]);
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
/// Wie `_cexit`, aber ohne atexit-Funktionen: nur Ströme leeren (Doku)
extern "win64" fn _c_exit() {
    super::stdio::flush_all();
}
/// DLL-eigene onexit-Tabelle: nocta-pe entlädt DLLs erst bei Prozessende, daher landen die
/// Funktionen in der Tabelle des Prozesses und laufen bei `exit`.
extern "win64" fn __dllonexit(f: usize, _begin: usize, _end: usize) -> usize {
    ATEXIT.lock().unwrap().push(f);
    f
}
/// Ausnahmefilter des alten CRT-Startcodes: wendet per `signal` gesetzte Handler an. Für
/// Hardware-Ausnahmen verteilt nocta-pe Signale selbst; hier bleibt nur „weitersuchen“.
extern "win64" fn _XcptFilter(_code: u32, _ep: usize) -> i32 {
    0 // EXCEPTION_CONTINUE_SEARCH
}
extern "win64" fn _isatty(fd: i32) -> i32 {
    // SAFETY: einfacher Systemaufruf
    if unsafe { libc::isatty(fd) } == 1 {
        0x40
    } else {
        0
    }
}
/// Betriebssystem-Handle zu einem CRT-Deskriptor (= Linux-Deskriptor, siehe _fileno)
extern "win64" fn _get_osfhandle(fd: i32) -> isize {
    use super::handles::{self, Object};
    // SAFETY: prüft nur, ob der Deskriptor offen ist
    if fd < 0 || unsafe { libc::fcntl(fd, libc::F_GETFD) } < 0 {
        set_errno(libc::EBADF);
        return -1;
    }
    if (0..3).contains(&fd) {
        return handles::std_handle(fd as usize) as isize;
    }
    handles::find_fd(fd).unwrap_or_else(|| handles::insert(Object::Fd { fd, owned: false })) as isize
}
/// Aufruf einer rein virtuellen Funktion: wie die CRT mit Meldung (R6025) abbrechen
extern "win64" fn _purecall() -> i32 {
    super::stdio::flush_all();
    eprintln!("nocta-pe: R6025 – Aufruf einer rein virtuellen Funktion (_purecall)");
    std::process::exit(3)
}
/// Destruktor von `type_info` (vtable-Eintrag): nocta-pe legt keine Namenspuffer an
extern "win64" fn type_info_dtor(_this: usize) {}

extern "win64" fn _cexit() {
    run_atexit();
}
extern "win64" fn exit(code: i32) -> ! {
    run_atexit();
    crate::modules::process_detach();
    std::process::exit(code)
}
/// Ohne atexit-Funktionen, aber wie ExitProcess mit DLL_PROCESS_DETACH (Doku)
extern "win64" fn _exit(code: i32) -> ! {
    crate::modules::process_detach();
    // SAFETY: beendet den Prozess sofort
    super::process::note_exit_code(code);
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
    c: [AtomicU8; 8],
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
    c: [const { AtomicU8::new(127) }; 8], // CHAR_MAX = „nicht verfügbar“ (C-Locale)
};
/// Nur die C-Locale (KI-PE-008): Abfrage (NULL) und "C"/"" liefern "C", alles andere NULL.
unsafe extern "win64" fn setlocale(_cat: i32, loc: *const u8) -> *const u8 {
    let c = crate::wow::low_static(b"C\0");
    if loc.is_null() {
        return c;
    }
    match super::cstr_bytes(loc) {
        b"" | b"C" | b"POSIX" => c,
        _ => std::ptr::null(),
    }
}
unsafe extern "win64" fn _wsetlocale(_cat: i32, loc: *const u16) -> *const u16 {
    // Statische UTF-16-Fassung von "C"
    static C: [u8; 4] = *b"C\0\0\0";
    let c = crate::wow::low_static(&C) as *const u16;
    if loc.is_null() {
        return c;
    }
    match super::fs::str_w(loc).as_deref() {
        Some("" | "C" | "POSIX") => c,
        _ => std::ptr::null(),
    }
}
extern "win64" fn localeconv() -> *const Lconv {
    if crate::wow::active() {
        // 32 Bit: 10 Zeiger zu je 4 Byte + 8 char, alles unter 2 GiB
        static L32: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        return *L32.get_or_init(|| {
            let mut b = vec![0u8; 48 + 4];
            let dot = crate::wow::low_static(b".\0") as u32;
            let empty = crate::wow::low_static(b"\0") as u32;
            for i in 0..10 {
                b[i * 4..i * 4 + 4].copy_from_slice(&(if i == 0 { dot } else { empty }).to_le_bytes());
            }
            b[40..48].fill(127);
            Box::leak(b.into_boxed_slice()).as_ptr() as usize
        }) as *const Lconv;
    }
    &LCONV
}
/// Programme, die mit /J übersetzt sind (dort ist `char` vorzeichenlos), wollen für „nicht verfügbar“
/// in lconv UCHAR_MAX statt CHAR_MAX. Steht als C-Initialisierer in der Tabelle für `_initterm_e`,
/// 0 heißt also „weiter“.
extern "win64" fn __initialize_lconv_for_unsigned_char() -> i32 {
    let chars = localeconv() as usize + 10 * crate::wow::ptr_size();
    for i in 0..8 {
        // SAFETY: localeconv liefert hinter zehn Zeigern acht Bytes in beschreibbarem Speicher
        let c = unsafe { &*((chars + i) as *const AtomicU8) };
        let _ = c.compare_exchange(127, 255, Ordering::Relaxed, Ordering::Relaxed);
    }
    0
}
/// Setzt unter Windows nach einem Stapelüberlauf die Wächterseite neu. Nocta kann das nicht und
/// meldet deshalb wie vorgesehen 0 („nicht wiederhergestellt“).
extern "win64" fn _resetstkoflw() -> i32 {
    0
}

// ---- Signale -----------------------------------------------------------------------------
// Handler werden gespeichert; Zustellung von Signalen an Windows-Programme folgt mit SEH (W5).
static SIGNALS: Mutex<[usize; 32]> = Mutex::new([0; 32]);
pub(super) extern "win64" fn signal(sig: i32, handler: usize) -> usize {
    match SIGNALS.lock().unwrap().get_mut(sig as usize) {
        Some(slot) => std::mem::replace(slot, handler),
        None => {
            set_errno(libc::EINVAL);
            usize::MAX // SIG_ERR
        }
    }
}

/// Handler für `raise` entnehmen; danach gilt wieder die Vorgabe (0 = SIG_DFL)
pub(super) fn take_signal(sig: i32) -> usize {
    SIGNALS.lock().unwrap().get_mut(sig as usize).map_or(0, std::mem::take)
}

/// Bytes eines statischen Werts, für `wow::low_static`
pub(super) fn as_bytes(v: &'static i32) -> &'static [u8] {
    // SAFETY: i32 hat keine Füllbytes und lebt ewig
    unsafe { std::slice::from_raw_parts(v as *const i32 as *const u8, 4) }
}

pub(crate) use super::seh::__C_specific_handler;

// ---- Speicher ----------------------------------------------------------------------------

unsafe extern "win64" fn malloc(n: usize) -> *mut u8 {
    super::heap::malloc(n)
}
unsafe extern "win64" fn calloc(n: usize, s: usize) -> *mut u8 {
    super::heap::calloc(n, s)
}
unsafe extern "win64" fn realloc(p: *mut u8, n: usize) -> *mut u8 {
    super::heap::realloc(p, n)
}
unsafe extern "win64" fn free(p: *mut u8) {
    super::heap::free(p)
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

// ---- Breite Zeichenketten (wchar_t = 16 Bit, UTF-16-Einheiten) ------------------------------

/// Kleinbuchstabe einer UTF-16-Einheit (nur Zeichen, die einzeln abbildbar sind)
fn wlower(c: u16) -> u16 {
    char::from_u32(c as u32)
        .and_then(|ch| {
            let mut l = ch.to_lowercase();
            match (l.next(), l.next()) {
                (Some(x), None) if (x as u32) < 0x10000 => Some(x as u16),
                _ => None,
            }
        })
        .unwrap_or(c)
}
unsafe fn wcmp(a: *const u16, b: *const u16, n: usize, fold: bool) -> i32 {
    for i in 0..n {
        let (mut x, mut y) = (*a.add(i), *b.add(i));
        if fold {
            (x, y) = (wlower(x), wlower(y));
        }
        if x != y {
            return if x < y { -1 } else { 1 };
        }
        if x == 0 {
            return 0;
        }
    }
    0
}
unsafe extern "win64" fn wcscmp(a: *const u16, b: *const u16) -> i32 {
    wcmp(a, b, usize::MAX, false)
}
unsafe extern "win64" fn wcsncmp(a: *const u16, b: *const u16, n: usize) -> i32 {
    wcmp(a, b, n, false)
}
unsafe extern "win64" fn _wcsicmp(a: *const u16, b: *const u16) -> i32 {
    wcmp(a, b, usize::MAX, true)
}
unsafe extern "win64" fn _wcsnicmp(a: *const u16, b: *const u16, n: usize) -> i32 {
    wcmp(a, b, n, true)
}
unsafe extern "win64" fn wcscpy(d: *mut u16, s: *const u16) -> *mut u16 {
    std::ptr::copy(s, d, super::wstr_len(s) + 1);
    d
}
/// Wie strncpy: höchstens n Einheiten, Rest mit Nullen auffüllen, ohne Nullzeichen bei Überlänge
unsafe extern "win64" fn wcsncpy(d: *mut u16, s: *const u16, n: usize) -> *mut u16 {
    let len = super::wstr_len(s).min(n);
    std::ptr::copy(s, d, len);
    for i in len..n {
        *d.add(i) = 0;
    }
    d
}
unsafe extern "win64" fn wcscat(d: *mut u16, s: *const u16) -> *mut u16 {
    wcscpy(d.add(super::wstr_len(d)), s);
    d
}
unsafe extern "win64" fn wcsncat(d: *mut u16, s: *const u16, n: usize) -> *mut u16 {
    let end = d.add(super::wstr_len(d));
    let len = super::wstr_len(s).min(n);
    std::ptr::copy(s, end, len);
    *end.add(len) = 0;
    d
}
unsafe extern "win64" fn wcschr(s: *const u16, c: u16) -> *mut u16 {
    let mut p = s;
    loop {
        if *p == c {
            return p as *mut u16;
        }
        if *p == 0 {
            return std::ptr::null_mut();
        }
        p = p.add(1);
    }
}
unsafe extern "win64" fn wcsrchr(s: *const u16, c: u16) -> *mut u16 {
    let mut found = std::ptr::null_mut();
    let mut p = s;
    loop {
        if *p == c {
            found = p as *mut u16;
        }
        if *p == 0 {
            return found;
        }
        p = p.add(1);
    }
}
unsafe extern "win64" fn wcsstr(h: *const u16, n: *const u16) -> *mut u16 {
    let nl = super::wstr_len(n);
    let hl = super::wstr_len(h);
    if nl == 0 {
        return h as *mut u16;
    }
    let hs = std::slice::from_raw_parts(h, hl);
    let ns = std::slice::from_raw_parts(n, nl);
    hs.windows(nl).position(|w| w == ns).map_or(std::ptr::null_mut(), |i| h.add(i) as *mut u16)
}

/// Windows-Fehlertexte entsprechen für die klassischen errno-Werte (1–42) denen von glibc
/// nicht exakt; wir liefern die msvcrt-Texte für die gängigen Codes.
pub(super) extern "win64" fn strerror(e: i32) -> *const u8 {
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
    crate::wow::low_static(s)
}

// ---- Ein-/Ausgabe ------------------------------------------------------------------------

extern "win64" fn __iob_func() -> *mut u8 {
    iob().0 as *mut u8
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

pub(crate) unsafe extern "win64" fn vfprintf(f: usize, fmt: *const u8, va: *const u64) -> i32 {
    let out = printf::format(super::cstr_bytes(fmt), &mut VaList(va), false);
    if write_file(f, &out) {
        out.len() as i32
    } else {
        -1
    }
}
pub(crate) unsafe extern "win64" fn vprintf(fmt: *const u8, va: *const u64) -> i32 {
    let out = printf::format(super::cstr_bytes(fmt), &mut VaList(va), false);
    if write_all(1, &out) {
        out.len() as i32
    } else {
        -1
    }
}
pub(crate) unsafe extern "win64" fn vsnprintf_impl(buf: *mut u8, cap: usize, fmt: *const u8, va: *const u64) -> i32 {
    let out = printf::format(super::cstr_bytes(fmt), &mut VaList(va), false);
    if cap > 0 && !buf.is_null() {
        let n = out.len().min(cap - 1);
        std::ptr::copy_nonoverlapping(out.as_ptr(), buf, n);
        *buf.add(n) = 0;
    }
    out.len() as i32
}
/// msvcrt-`_vsnprintf`: liefert -1, wenn der Puffer nicht reicht, und terminiert dann nicht.
pub(crate) unsafe extern "win64" fn _vsnprintf(buf: *mut u8, cap: usize, fmt: *const u8, va: *const u64) -> i32 {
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
pub(crate) unsafe extern "win64" fn vsprintf(buf: *mut u8, fmt: *const u8, va: *const u64) -> i32 {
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
        __wgetmainargs,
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
        __initialize_lconv_for_unsigned_char,
        _resetstkoflw,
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
        wcscmp,
        wcsncmp,
        _wcsicmp,
        _wcsnicmp,
        wcscpy,
        wcsncpy,
        wcscat,
        wcsncat,
        wcschr,
        wcsrchr,
        wcsstr,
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
    v.push(("putc", fputc as *const () as usize));
    v.push(("_fwrite_nolock", fwrite as *const () as usize));
    v.push(("_fputc_nolock", fputc as *const () as usize));
    v.push(("vsnprintf", vsnprintf_impl as *const () as usize));
    v.extend(t![_c_exit, __dllonexit, _XcptFilter, _isatty, _get_osfhandle, _purecall]);
    v.push(("??1type_info@@UEAA@XZ", type_info_dtor as *const () as usize));
    // operator new/delete, 32 und 64 Bit, auch für Felder. Anders als unter Windows wird bei
    // Speichermangel kein std::bad_alloc geworfen, sondern 0 zurückgegeben.
    for name in ["??2@YAPAXI@Z", "??_U@YAPAXI@Z", "??2@YAPEAX_K@Z", "??_U@YAPEAX_K@Z"] {
        v.push((name, malloc as *const () as usize));
    }
    for name in ["??3@YAXPAX@Z", "??_V@YAXPAX@Z", "??3@YAXPEAX@Z", "??_V@YAXPEAX@Z"] {
        v.push((name, free as *const () as usize));
    }
    v.push(("?terminate@@YAXXZ", super::cxxeh::__std_terminate as *const () as usize));
    // Altes msvcrt.dll (x64): gleiche FuncInfo-Struktur wie __CxxFrameHandler3
    v.push(("__CxxFrameHandler", super::cxxeh::__CxxFrameHandler3 as *const () as usize));
    // SAFETY: nur die Adresse wird genommen
    v.push(("_iob", &raw const IOB as usize));
    // Datenexporte: der IAT-Eintrag erhält die Adresse der Variablen.
    v.push(("_commode", &raw mut _commode as usize));
    v.push(("_fmode", &raw mut _fmode as usize));
    v.push(("__initenv", &raw mut __initenv as usize));
    v.push(("__winitenv", &raw mut __winitenv as usize));
    v.push(("_acmdln", &raw mut _acmdln as usize));
    v.push(("_wcmdln", &raw mut _wcmdln as usize));
    v.push(("__p__acmdln", __p__acmdln as *const () as usize));
    v.push(("__p__fmode", __p__fmode as *const () as usize));
    v.push(("setlocale", setlocale as *const () as usize));
    v.push(("_wsetlocale", _wsetlocale as *const () as usize));
    v.push(("__p__commode", __p__commode as *const () as usize));
    v.push(("__p__wcmdln", __p__wcmdln as *const () as usize));
    v
}

extern "win64" fn __p__fmode() -> *mut i32 {
    fmode_ptr()
}
extern "win64" fn __p__commode() -> *mut i32 {
    commode_ptr()
}
extern "win64" fn __p__acmdln() -> *mut *const u8 {
    acmdln_ptr()
}
extern "win64" fn __p__wcmdln() -> *mut *const u16 {
    wcmdln_ptr()
}
