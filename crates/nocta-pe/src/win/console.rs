#![allow(non_snake_case)]
//! Konsolen-API (kernel32) auf dem Linux-Terminal.
//!
//! Eine Windows-Konsole entspricht hier dem Terminal, an dem die Standard-Handles hängen
//! (isatty). Umgeleitete Handles (Datei, Pipe) sind wie unter Windows keine Konsole:
//! GetConsoleMode & Co. melden dann ERROR_INVALID_HANDLE – Programme erkennen daran die
//! Umleitung und schreiben mit WriteFile.
//! - Eingabemodus: ENABLE_LINE_INPUT/ENABLE_ECHO_INPUT werden auf termios (ICANON/ECHO)
//!   abgebildet; der ursprüngliche Zustand wird beim Prozessende wiederhergestellt.
//! - Textfarben (SetConsoleTextAttribute) werden als ANSI-Steuerfolgen ausgegeben.
//! - Strg+C: registrierte Handler laufen wie unter Windows in einem eigenen Thread; meldet
//!   keiner TRUE, endet der Prozess mit STATUS_CONTROL_C_EXIT.
//! - Codepage der Konsole ist UTF-8 (65001), andere werden abgelehnt (KI-PE-003).

use super::handles::{self, Object};
use super::kernel32::{Bool, FALSE, TRUE};
use crate::teb;
use std::collections::HashMap;
use std::sync::Mutex;

const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_INVALID_PARAMETER: u32 = 87;

const ENABLE_PROCESSED_INPUT: u32 = 0x1;
const ENABLE_LINE_INPUT: u32 = 0x2;
const ENABLE_ECHO_INPUT: u32 = 0x4;
const ENABLE_PROCESSED_OUTPUT: u32 = 0x1;
const ENABLE_WRAP_AT_EOL_OUTPUT: u32 = 0x2;
const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x4;

const STATUS_CONTROL_C_EXIT: u32 = 0xC000_013A;

/// Terminal-Deskriptor hinter einem Handle (nur wenn es wirklich ein Terminal ist)
pub(super) fn tty(h: usize) -> Option<i32> {
    match handles::get(h) {
        // SAFETY: isatty hat keine Vorbedingungen
        Some(Object::Fd { fd, .. }) if unsafe { libc::isatty(fd) } == 1 => Some(fd),
        _ => None,
    }
}

fn is_input(fd: i32) -> bool {
    // SAFETY: fcntl auf einem gültigen Deskriptor
    let fl = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    fl >= 0 && fl & libc::O_ACCMODE == libc::O_RDONLY || fd == 0
}

static MODES: Mutex<Option<HashMap<i32, u32>>> = Mutex::new(None);
static ORIGINAL: Mutex<Option<(i32, libc::termios)>> = Mutex::new(None);

extern "C" fn restore_termios() {
    if let Some((fd, t)) = ORIGINAL.lock().ok().and_then(|g| *g) {
        // SAFETY: zuvor mit tcgetattr gelesener Zustand
        unsafe { libc::tcsetattr(fd, libc::TCSANOW, &t) };
    }
}

fn default_mode(fd: i32) -> u32 {
    if is_input(fd) {
        ENABLE_PROCESSED_INPUT | ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT
    } else {
        ENABLE_PROCESSED_OUTPUT | ENABLE_WRAP_AT_EOL_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING
    }
}

unsafe extern "win64" fn GetConsoleMode(h: usize, mode: *mut u32) -> Bool {
    let Some(fd) = tty(h) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    };
    if mode.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    *mode = MODES.lock().unwrap().get_or_insert_with(HashMap::new).get(&fd).copied().unwrap_or_else(|| default_mode(fd));
    TRUE
}

unsafe extern "win64" fn SetConsoleMode(h: usize, mode: u32) -> Bool {
    let Some(fd) = tty(h) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    };
    if is_input(fd) {
        let mut t: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(fd, &mut t) == 0 {
            {
                let mut o = ORIGINAL.lock().unwrap();
                if o.is_none() {
                    *o = Some((fd, t));
                    libc::atexit(restore_termios);
                }
            }
            let set = |t: &mut libc::termios, flag: libc::tcflag_t, on: bool| {
                if on {
                    t.c_lflag |= flag
                } else {
                    t.c_lflag &= !flag
                }
            };
            set(&mut t, libc::ICANON, mode & ENABLE_LINE_INPUT != 0);
            set(&mut t, libc::ECHO, mode & ENABLE_ECHO_INPUT != 0);
            set(&mut t, libc::ISIG, mode & ENABLE_PROCESSED_INPUT != 0);
            libc::tcsetattr(fd, libc::TCSANOW, &t);
        }
    }
    MODES.lock().unwrap().get_or_insert_with(HashMap::new).insert(fd, mode);
    TRUE
}

pub(super) fn write_all(fd: i32, b: &[u8]) -> bool {
    let mut done = 0;
    while done < b.len() {
        // SAFETY: Puffer gültig, Deskriptor geprüft
        let n = unsafe { libc::write(fd, b[done..].as_ptr() as *const _, b.len() - done) };
        if n <= 0 {
            return false;
        }
        done += n as usize;
    }
    true
}

unsafe extern "win64" fn WriteConsoleW(h: usize, buf: *const u16, n: u32, written: *mut u32, _r: usize) -> Bool {
    let Some(fd) = tty(h) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    };
    let s = String::from_utf16_lossy(std::slice::from_raw_parts(buf, n as usize));
    super::stdio::flush_all();
    if !write_all(fd, s.as_bytes()) {
        return FALSE;
    }
    if !written.is_null() {
        *written = n;
    }
    TRUE
}
unsafe extern "win64" fn WriteConsoleA(h: usize, buf: *const u8, n: u32, written: *mut u32, _r: usize) -> Bool {
    let Some(fd) = tty(h) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    };
    super::stdio::flush_all();
    if !write_all(fd, std::slice::from_raw_parts(buf, n as usize)) {
        return FALSE;
    }
    if !written.is_null() {
        *written = n;
    }
    TRUE
}

/// Liest höchstens `max` Bytes (im Zeilenmodus bis zum Zeilenende) vom Terminal
fn read_tty(fd: i32, max: usize) -> Option<Vec<u8>> {
    let mut v = vec![0u8; max.max(1)];
    // SAFETY: eigener Puffer
    let n = unsafe { libc::read(fd, v.as_mut_ptr() as *mut _, v.len()) };
    if n < 0 {
        return None;
    }
    v.truncate(n as usize);
    // Windows liefert im Zeilenmodus CR LF
    if v.last() == Some(&b'\n') && v.get(v.len().wrapping_sub(2)) != Some(&b'\r') {
        v.pop();
        v.extend_from_slice(b"\r\n");
    }
    Some(v)
}

unsafe extern "win64" fn ReadConsoleW(h: usize, buf: *mut u16, n: u32, read: *mut u32, _ctl: usize) -> Bool {
    let Some(fd) = tty(h) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    };
    let Some(b) = read_tty(fd, n as usize) else { return FALSE };
    let w: Vec<u16> = String::from_utf8_lossy(&b).encode_utf16().take(n as usize).collect();
    std::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
    if !read.is_null() {
        *read = w.len() as u32;
    }
    TRUE
}
unsafe extern "win64" fn ReadConsoleA(h: usize, buf: *mut u8, n: u32, read: *mut u32, _ctl: usize) -> Bool {
    let Some(fd) = tty(h) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    };
    let Some(b) = read_tty(fd, n as usize) else { return FALSE };
    let k = b.len().min(n as usize);
    std::ptr::copy_nonoverlapping(b.as_ptr(), buf, k);
    if !read.is_null() {
        *read = k as u32;
    }
    TRUE
}

pub(super) fn winsize(fd: i32) -> (i16, i16) {
    // SAFETY: TIOCGWINSZ füllt eine winsize-Struktur
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    if unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut ws) } == 0 && ws.ws_col > 0 {
        (ws.ws_col as i16, ws.ws_row as i16)
    } else {
        (80, 25)
    }
}

static ATTR: Mutex<u16> = Mutex::new(0x07);
pub(super) fn current_attribute() -> u16 {
    *ATTR.lock().unwrap()
}

/// CONSOLE_SCREEN_BUFFER_INFO: dwSize, dwCursorPosition, wAttributes, srWindow, dwMaximumWindowSize.
/// Die Cursorposition ist nicht bekannt (Terminal) und wird als (0, Zeilen − 1) gemeldet.
unsafe extern "win64" fn GetConsoleScreenBufferInfo(h: usize, info: *mut u8) -> Bool {
    let Some(fd) = tty(h) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    };
    if info.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let (w, r) = winsize(fd);
    let v: [i16; 11] = [w, r, 0, r - 1, *ATTR.lock().unwrap() as i16, 0, 0, w - 1, r - 1, w, r];
    std::ptr::copy_nonoverlapping(v.as_ptr() as *const u8, info, 22);
    TRUE
}

/// Wie GetConsoleScreenBufferInfo, dazu Farbtabelle (COLORREF) der 16 Konsolenfarben
unsafe extern "win64" fn GetConsoleScreenBufferInfoEx(h: usize, info: *mut u8) -> Bool {
    if info.is_null() || (info as *const u32).read_unaligned() < 96 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    if GetConsoleScreenBufferInfo(h, info.add(4)) == 0 {
        return FALSE;
    }
    (info.add(26) as *mut u16).write_unaligned(0xF5); // Farben eines Aufklappfensters
    (info.add(28) as *mut u32).write_unaligned(0); // kein Vollbild
    const COLORS: [u32; 16] = [
        0x000000, 0x800000, 0x008000, 0x808000, 0x000080, 0x800080, 0x008080, 0xC0C0C0, 0x808080, 0xFF0000, 0x00FF00, 0xFFFF00, 0x0000FF,
        0xFF00FF, 0x00FFFF, 0xFFFFFF,
    ];
    std::ptr::copy_nonoverlapping(COLORS.as_ptr() as *const u8, info.add(32), 64);
    TRUE
}
/// Bekannt ist nur der eigene Prozess; wer sonst am Terminal hängt, wird nicht gemeldet
unsafe extern "win64" fn GetConsoleProcessList(list: *mut u32, n: u32) -> u32 {
    if list.is_null() || n == 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    list.write_unaligned(libc::getpid() as u32);
    1
}

/// Windows-Farbbits (Blau 1, Grün 2, Rot 4, Hell 8) → ANSI-Farbnummer (Rot 1, Grün 2, Blau 4)
fn ansi_color(bits: u16) -> u16 {
    (bits & 2) | ((bits & 1) << 2) | ((bits & 4) >> 2)
}

/// Steuerfolge für ein Farbattribut
pub(super) fn color_sequence(attr: u16) -> String {
    let fg = ansi_color(attr & 7) + if attr & 8 != 0 { 90 } else { 30 };
    let bg = ansi_color((attr >> 4) & 7) + if attr & 0x80 != 0 { 100 } else { 40 };
    // Standardfarben (Grau auf Schwarz) als Terminal-Standard ausgeben, damit Themes erhalten bleiben
    if attr & 0xFF == 0x07 {
        "\x1b[0m".to_string()
    } else {
        format!("\x1b[0;{fg};{bg}m")
    }
}

unsafe extern "win64" fn SetConsoleTextAttribute(h: usize, attr: u16) -> Bool {
    let Some(fd) = tty(h) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    };
    *ATTR.lock().unwrap() = attr;
    let seq = color_sequence(attr);
    super::stdio::flush_all();
    write_all(fd, seq.as_bytes());
    TRUE
}

extern "win64" fn GetConsoleCP() -> u32 {
    65001
}
extern "win64" fn GetConsoleOutputCP() -> u32 {
    65001
}
fn set_cp(cp: u32) -> Bool {
    if cp == 65001 {
        TRUE
    } else {
        eprintln!("nocta-pe: Konsolen-Codepage {cp} wird nicht unterstützt, nur UTF-8 (KI-PE-003)");
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        FALSE
    }
}
extern "win64" fn SetConsoleCP(cp: u32) -> Bool {
    set_cp(cp)
}
extern "win64" fn SetConsoleOutputCP(cp: u32) -> Bool {
    set_cp(cp)
}

/// Keine Konsole als eigenes Fenster: NULL (laut Doku „kein Konsolenfenster“)
extern "win64" fn GetConsoleWindow() -> usize {
    0
}

fn has_console() -> bool {
    // SAFETY: isatty hat keine Vorbedingungen
    (0..3).any(|fd| unsafe { libc::isatty(fd) } == 1)
}
extern "win64" fn AllocConsole() -> Bool {
    if has_console() {
        teb::set_last_error(ERROR_ACCESS_DENIED); // bereits eine Konsole
        return FALSE;
    }
    eprintln!("nocta-pe: AllocConsole ohne Terminal wird noch nicht unterstützt");
    teb::set_last_error(ERROR_ACCESS_DENIED);
    FALSE
}
extern "win64" fn AttachConsole(_pid: u32) -> Bool {
    teb::set_last_error(ERROR_ACCESS_DENIED); // wie Windows: schon an einer Konsole bzw. keine da
    FALSE
}
extern "win64" fn FreeConsole() -> Bool {
    TRUE
}

static TITLE: Mutex<String> = Mutex::new(String::new());

fn set_title(t: String) -> Bool {
    // SAFETY: isatty ohne Vorbedingungen
    if unsafe { libc::isatty(1) } == 1 {
        write_all(1, format!("\x1b]0;{t}\x07").as_bytes());
    }
    *TITLE.lock().unwrap() = t;
    TRUE
}
unsafe extern "win64" fn SetConsoleTitleW(t: *const u16) -> Bool {
    set_title(super::fs::str_w(t).unwrap_or_default())
}
unsafe extern "win64" fn SetConsoleTitleA(t: *const u8) -> Bool {
    set_title(super::fs::str_a(t).unwrap_or_default())
}
unsafe extern "win64" fn GetConsoleTitleW(buf: *mut u16, n: u32) -> u32 {
    let w: Vec<u16> = TITLE.lock().unwrap().encode_utf16().collect();
    if buf.is_null() || n == 0 {
        return w.len() as u32;
    }
    let k = w.len().min(n as usize - 1);
    std::ptr::copy_nonoverlapping(w.as_ptr(), buf, k);
    *buf.add(k) = 0;
    k as u32
}

// ---- Strg+C ----------------------------------------------------------------------------------

static HANDLERS: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static IGNORE_CTRL_C: Mutex<bool> = Mutex::new(false);
static PIPE: Mutex<Option<(i32, i32)>> = Mutex::new(None);

extern "C" fn on_sigint(_s: libc::c_int) {
    // Im Signal nur in die Pipe schreiben; die Handler laufen im Überwachungs-Thread
    if let Ok(g) = PIPE.try_lock() {
        if let Some((_, w)) = *g {
            let b = 0u8;
            // SAFETY: write ist async-signal-sicher
            unsafe { libc::write(w, &b as *const u8 as *const _, 1) };
        }
    }
}

fn ensure_watcher() {
    let mut p = PIPE.lock().unwrap();
    if p.is_some() {
        return;
    }
    let mut fds = [0i32; 2];
    // SAFETY: pipe2 füllt zwei Deskriptoren
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return;
    }
    *p = Some((fds[0], fds[1]));
    drop(p);
    let rd = fds[0];
    std::thread::spawn(move || {
        // Eigener TEB, damit die Handler des Programms Windows-Code ausführen können
        let tmpl = crate::loader::THREAD_SETUP.get().and_then(|s| s.tls_template.clone()).unwrap_or_default();
        let _ = teb::init_thread(crate::loader::new_tls_array(&tmpl));
        super::seh::init_thread_signals();
        loop {
            let mut b = 0u8;
            // SAFETY: eigener Puffer
            if unsafe { libc::read(rd, &mut b as *mut u8 as *mut _, 1) } != 1 {
                return;
            }
            if *IGNORE_CTRL_C.lock().unwrap() {
                continue;
            }
            let list: Vec<usize> = HANDLERS.lock().unwrap().iter().rev().copied().collect();
            // CTRL_C_EVENT = 0; der zuletzt registrierte Handler kommt zuerst
            // SAFETY: vom Programm registrierte HandlerRoutine(DWORD) -> BOOL
            let handled = list.iter().any(|&f| unsafe { crate::wow::call_app(f, &[0]) } as u32 != 0);
            if !handled {
                super::kernel32::ExitProcess(STATUS_CONTROL_C_EXIT);
            }
        }
    });
    // SAFETY: Signalhandler, der nur async-signal-sichere Funktionen nutzt
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = on_sigint as *const () as usize;
        sa.sa_flags = libc::SA_RESTART;
        libc::sigaction(libc::SIGINT, &sa, std::ptr::null_mut());
    }
}

extern "win64" fn SetConsoleCtrlHandler(f: usize, add: Bool) -> Bool {
    if f == 0 {
        // NULL: Strg+C ignorieren (TRUE) bzw. wieder normal behandeln (FALSE)
        *IGNORE_CTRL_C.lock().unwrap() = add != 0;
        ensure_watcher();
        return TRUE;
    }
    let mut h = HANDLERS.lock().unwrap();
    if add != 0 {
        h.push(f);
    } else if let Some(i) = h.iter().rposition(|&x| x == f) {
        h.remove(i);
    } else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    drop(h);
    ensure_watcher();
    TRUE
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        GetConsoleScreenBufferInfoEx,
        GetConsoleProcessList,
        GetConsoleMode,
        SetConsoleMode,
        WriteConsoleW,
        WriteConsoleA,
        ReadConsoleW,
        ReadConsoleA,
        GetConsoleScreenBufferInfo,
        SetConsoleTextAttribute,
        GetConsoleCP,
        GetConsoleOutputCP,
        SetConsoleCP,
        SetConsoleOutputCP,
        GetConsoleWindow,
        AllocConsole,
        AttachConsole,
        FreeConsole,
        SetConsoleTitleW,
        SetConsoleTitleA,
        GetConsoleTitleW,
        SetConsoleCtrlHandler,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn farben() {
        // FOREGROUND_RED (4) → ANSI Rot (1), FOREGROUND_BLUE (1) → ANSI Blau (4)
        assert_eq!(ansi_color(4), 1);
        assert_eq!(ansi_color(1), 4);
        assert_eq!(ansi_color(2), 2);
        assert_eq!(ansi_color(7), 7);
    }
}
