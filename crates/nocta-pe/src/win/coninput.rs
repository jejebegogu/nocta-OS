#![allow(non_snake_case)]
//! Konsolen-Eingabe als Ereignisse (ReadConsoleInput, PeekConsoleInput, WriteConsoleInput) und
//! Tastenabfrage der C-Laufzeit (_getch …).
//!
//! Quellen: Microsoft-Dokumentation „INPUT_RECORD“, „KEY_EVENT_RECORD“, „ReadConsoleInputW“,
//! „_getch“; Steuerfolgen des Terminals nach ECMA-48 und den xterm-Erweiterungen (Zusatztasten als
//! zweiter Parameter: 1 + Umschalt 1 + Alt 2 + Strg 4).
//!
//! Das Linux-Terminal liefert Zeichen statt Tasten. Jedes Zeichen und jede Steuerfolge wird zu
//! einem Tastendruck samt Loslassen; reines Drücken von Umschalt/Strg/Alt sieht das Programm nicht,
//! Maus und Fenstergröße auch nicht (KI-PE-003). Solange ein Programm so liest, ist die
//! Zeilenbearbeitung des Terminals aus.

use super::console::tty;
use super::kernel32::{Bool, FALSE, TRUE};
use crate::teb;
use std::collections::VecDeque;
use std::sync::Mutex;

const ERROR_INVALID_HANDLE: u32 = 6;

const LEFT_ALT: u32 = 0x2;
const LEFT_CTRL: u32 = 0x8;
const SHIFT: u32 = 0x10;
const ENHANCED: u32 = 0x100;

/// INPUT_RECORD: Art @0, KEY_EVENT_RECORD @4 (gedrückt, Wiederholung, virtuelle Taste, Scancode,
/// Zeichen, Zustand der Zusatztasten)
type Record = [u8; 20];

static QUEUE: Mutex<VecDeque<Record>> = Mutex::new(VecDeque::new());

fn record(down: bool, vk: u16, ch: u16, state: u32) -> Record {
    let mut r = [0u8; 20];
    r[0] = 1; // KEY_EVENT
    r[4] = down as u8;
    r[8] = 1;
    r[10..12].copy_from_slice(&vk.to_le_bytes());
    r[14..16].copy_from_slice(&ch.to_le_bytes());
    r[16..20].copy_from_slice(&state.to_le_bytes());
    r
}

fn press(q: &mut VecDeque<Record>, vk: u16, ch: u16, state: u32) {
    q.push_back(record(true, vk, ch, state));
    q.push_back(record(false, vk, ch, state));
}

fn modifiers(p: u32) -> u32 {
    let m = p.saturating_sub(1);
    (if m & 1 != 0 { SHIFT } else { 0 }) | (if m & 2 != 0 { LEFT_ALT } else { 0 }) | (if m & 4 != 0 { LEFT_CTRL } else { 0 })
}

fn character(q: &mut VecDeque<Record>, c: char, alt: u32) {
    let (vk, state) = match c {
        '\r' | '\n' => return press(q, 0x0D, 13, alt),
        '\t' => (0x09, 0),
        '\x1b' => (0x1B, 0),
        // Die Rücktaste schickt im Terminal DEL; ^H ist Strg+Rücktaste
        '\x7f' => return press(q, 0x08, 8, alt),
        '\x08' => return press(q, 0x08, 0x7F, alt | LEFT_CTRL),
        '\0' => (0x20, LEFT_CTRL),
        '\x01'..='\x1a' => (c as u16 + 0x40, LEFT_CTRL),
        'a'..='z' => (c as u16 - 0x20, 0),
        'A'..='Z' => (c as u16, SHIFT),
        '0'..='9' | ' ' => (c as u16, 0),
        _ => (0, 0),
    };
    let mut b = [0u16; 2];
    for &u in c.encode_utf16(&mut b).iter() {
        press(q, vk, u, state | alt);
    }
}

/// Übersetzt Bytes des Terminals in Ereignisse; liefert die Zahl verbrauchter Bytes (ein
/// angefangenes UTF-8-Zeichen am Ende bleibt liegen).
fn translate(b: &[u8], q: &mut VecDeque<Record>) -> usize {
    let mut i = 0;
    while i < b.len() {
        if b[i] == 0x1B && matches!(b.get(i + 1), Some(b'[' | b'O')) {
            let mut j = i + 2;
            while b.get(j).is_some_and(|c| (0x20..0x40).contains(c)) {
                j += 1;
            }
            if let Some(&end) = b.get(j) {
                let text = std::str::from_utf8(&b[i + 2..j]).unwrap_or("");
                let mut p = text.split(';').map(|x| x.parse::<u32>().unwrap_or(1));
                let (first, state) = (p.next().unwrap_or(1), modifiers(p.next().unwrap_or(1)));
                let vk = match (end, first) {
                    (b'A', _) => 0x26,
                    (b'B', _) => 0x28,
                    (b'C', _) => 0x27,
                    (b'D', _) => 0x25,
                    (b'H', _) | (b'~', 1 | 7) => 0x24,
                    (b'F', _) | (b'~', 4 | 8) => 0x23,
                    (b'~', 2) => 0x2D,
                    (b'~', 3) => 0x2E,
                    (b'~', 5) => 0x21,
                    (b'~', 6) => 0x22,
                    (b'P'..=b'S', _) => 0x70 + (end - b'P') as u16,
                    (b'~', 11..=15) => 0x70 + first as u16 - 11,
                    (b'~', 17..=21) => 0x75 + first as u16 - 17,
                    (b'~', 23 | 24) => 0x7A + first as u16 - 23,
                    (b'Z', _) => {
                        press(q, 0x09, 9, SHIFT);
                        i = j + 1;
                        continue;
                    }
                    _ => 0,
                };
                if vk != 0 {
                    let extra = if vk < 0x70 { ENHANCED } else { 0 };
                    press(q, vk, 0, state | extra);
                }
                i = j + 1;
                continue;
            }
        }
        // ESC direkt vor einem Zeichen: Alt+Zeichen
        let (at, alt) = if b[i] == 0x1B && b.get(i + 1).is_some_and(|c| *c != 0x1B) { (i + 1, LEFT_ALT) } else { (i, 0) };
        let need = match b[at] {
            0xC0..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF7 => 4,
            _ => 1,
        };
        if at + need > b.len() {
            return i;
        }
        let c = std::str::from_utf8(&b[at..at + need]).ok().and_then(|s| s.chars().next()).unwrap_or('\u{FFFD}');
        character(q, c, alt);
        i = at + need;
    }
    i
}

/// Schaltet für die Dauer des Lesens die Zeilenbearbeitung ab
struct Raw(i32, Option<libc::termios>);
impl Raw {
    fn new(fd: i32) -> Raw {
        // SAFETY: termios auf dem Stapel, Deskriptor eines Terminals
        unsafe {
            let mut t: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(fd, &mut t) != 0 || t.c_lflag & (libc::ICANON | libc::ECHO) == 0 {
                return Raw(fd, None);
            }
            let old = t;
            t.c_lflag &= !(libc::ICANON | libc::ECHO);
            libc::tcsetattr(fd, libc::TCSANOW, &t);
            Raw(fd, Some(old))
        }
    }
}
impl Drop for Raw {
    fn drop(&mut self) {
        if let Some(t) = &self.1 {
            // SAFETY: zuvor gelesener Zustand
            unsafe { libc::tcsetattr(self.0, libc::TCSANOW, t) };
        }
    }
}

/// Holt vorhandene Eingabe in die Warteschlange; `wait` wartet, bis mindestens ein Ereignis da ist.
fn fill(fd: i32, wait: bool) {
    let _raw = Raw::new(fd);
    let mut left: Vec<u8> = Vec::new();
    loop {
        let block = wait && QUEUE.lock().unwrap().is_empty();
        let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        // SAFETY: ein pollfd; danach lesen in den eigenen Puffer
        unsafe {
            let n = libc::poll(&mut p, 1, if block || !left.is_empty() { 100 } else { 0 });
            if n <= 0 || p.revents & libc::POLLIN == 0 {
                if block && p.revents == 0 {
                    continue;
                }
                return;
            }
            let mut b = [0u8; 256];
            let n = libc::read(fd, b.as_mut_ptr() as *mut _, b.len());
            if n <= 0 {
                return;
            }
            left.extend_from_slice(&b[..n as usize]);
        }
        let used = translate(&left, &mut QUEUE.lock().unwrap());
        left.drain(..used);
    }
}

unsafe fn input(h: usize, out: *mut u8, n: u32, count: *mut u32, peek: bool, wide: bool) -> Bool {
    let Some(fd) = tty(h) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    };
    fill(fd, !peek);
    let mut q = QUEUE.lock().unwrap();
    let k = q.len().min(n as usize);
    for i in 0..k {
        let mut r = q[i];
        if !wide && r[15] != 0 {
            r[14..16].copy_from_slice(&[b'?', 0]); // A-Fassung: nur ein Byte je Zeichen
        }
        std::ptr::copy_nonoverlapping(r.as_ptr(), out.add(20 * i), 20);
    }
    if !peek {
        q.drain(..k);
    }
    if !count.is_null() {
        *count = k as u32;
    }
    TRUE
}
unsafe extern "win64" fn ReadConsoleInputW(h: usize, out: *mut u8, n: u32, count: *mut u32) -> Bool {
    input(h, out, n, count, false, true)
}
unsafe extern "win64" fn ReadConsoleInputA(h: usize, out: *mut u8, n: u32, count: *mut u32) -> Bool {
    input(h, out, n, count, false, false)
}
unsafe extern "win64" fn PeekConsoleInputW(h: usize, out: *mut u8, n: u32, count: *mut u32) -> Bool {
    input(h, out, n, count, true, true)
}
unsafe extern "win64" fn PeekConsoleInputA(h: usize, out: *mut u8, n: u32, count: *mut u32) -> Bool {
    input(h, out, n, count, true, false)
}
unsafe extern "win64" fn WriteConsoleInputW(h: usize, records: *const u8, n: u32, count: *mut u32) -> Bool {
    if tty(h).is_none() {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    }
    let mut q = QUEUE.lock().unwrap();
    for i in 0..n as usize {
        q.push_back((records.add(20 * i) as *const Record).read_unaligned());
    }
    if !count.is_null() {
        *count = n;
    }
    TRUE
}
unsafe extern "win64" fn GetNumberOfConsoleInputEvents(h: usize, n: *mut u32) -> Bool {
    let Some(fd) = tty(h) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    };
    fill(fd, false);
    if !n.is_null() {
        *n = QUEUE.lock().unwrap().len() as u32;
    }
    TRUE
}
unsafe extern "win64" fn FlushConsoleInputBuffer(h: usize) -> Bool {
    let Some(fd) = tty(h) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    };
    libc::tcflush(fd, libc::TCIFLUSH);
    QUEUE.lock().unwrap().clear();
    TRUE
}

// ---- C-Laufzeit: _getch und Verwandte -----------------------------------------------------------

/// Zeichen aus _ungetch und zweite Hälfte von Sondertasten
static BACK: Mutex<Vec<i32>> = Mutex::new(Vec::new());

/// Nächster Tastendruck als Zeichen. Sondertasten liefern 0xE0 und danach ihren Code.
fn getch() -> i32 {
    if let Some(c) = BACK.lock().unwrap().pop() {
        return c;
    }
    // SAFETY: isatty ohne Vorbedingungen
    if unsafe { libc::isatty(0) } != 1 {
        let mut b = 0u8;
        // SAFETY: eigener Puffer
        return match (unsafe { libc::read(0, &mut b as *mut u8 as *mut _, 1) }, b) {
            (1, b'\n') => 13, // die Eingabetaste liefert unter Windows CR
            (1, b) => b as i32,
            _ => -1,
        };
    }
    loop {
        fill(0, true);
        let Some(r) = QUEUE.lock().unwrap().pop_front() else { return -1 };
        let (vk, ch) = (u16::from_le_bytes([r[10], r[11]]), u16::from_le_bytes([r[14], r[15]]));
        if r[0] != 1 || r[4] == 0 {
            continue;
        }
        if ch != 0 {
            return ch as i32;
        }
        // Codes laut Tabelle „Key Codes“ der C-Laufzeit: F1–F10 mit Vorsilbe 0, übrige 0xE0
        let (prefix, code) = match vk {
            0x26 => (0xE0, 72),
            0x28 => (0xE0, 80),
            0x25 => (0xE0, 75),
            0x27 => (0xE0, 77),
            0x24 => (0xE0, 71),
            0x23 => (0xE0, 79),
            0x21 => (0xE0, 73),
            0x22 => (0xE0, 81),
            0x2D => (0xE0, 82),
            0x2E => (0xE0, 83),
            0x70..=0x79 => (0, 59 + (vk - 0x70) as i32),
            0x7A => (0xE0, 133),
            0x7B => (0xE0, 134),
            _ => continue,
        };
        BACK.lock().unwrap().push(code);
        return prefix;
    }
}
extern "win64" fn _getch() -> i32 {
    getch()
}
extern "win64" fn _getwch() -> u16 {
    getch() as u16
}
fn put(c: u32) -> bool {
    super::stdio::flush_all();
    super::console::write_all(1, char::from_u32(c).unwrap_or('\u{FFFD}').to_string().as_bytes())
}
extern "win64" fn _getche() -> i32 {
    let c = getch();
    if c > 0 {
        put(c as u32);
    }
    c
}
extern "win64" fn _getwche() -> u16 {
    _getche() as u16
}
extern "win64" fn _putch(c: i32) -> i32 {
    if put(c as u32 & 0xFF) {
        c
    } else {
        -1
    }
}
extern "win64" fn _putwch(c: u16) -> u16 {
    if put(c as u32) {
        c
    } else {
        0xFFFF // WEOF
    }
}
extern "win64" fn _ungetch(c: i32) -> i32 {
    BACK.lock().unwrap().push(c);
    c
}
extern "win64" fn _ungetwch(c: u16) -> u16 {
    BACK.lock().unwrap().push(c as i32);
    c
}
extern "win64" fn _kbhit() -> i32 {
    if !BACK.lock().unwrap().is_empty() {
        return 1;
    }
    // SAFETY: isatty und ein pollfd auf dem Stapel
    unsafe {
        if libc::isatty(0) != 1 {
            let mut p = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
            return (libc::poll(&mut p, 1, 0) > 0) as i32;
        }
    }
    fill(0, false);
    QUEUE.lock().unwrap().iter().any(|r| r[0] == 1 && r[4] != 0) as i32
}

macro_rules! t {
    ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
}
pub fn exports() -> super::ExportTable {
    t![
        ReadConsoleInputW,
        ReadConsoleInputA,
        PeekConsoleInputW,
        PeekConsoleInputA,
        WriteConsoleInputW,
        GetNumberOfConsoleInputEvents,
        FlushConsoleInputBuffer,
    ]
}
pub fn crt_exports() -> super::ExportTable {
    t![_getch, _getwch, _getche, _getwche, _putch, _putwch, _ungetch, _ungetwch, _kbhit]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(b: &[u8]) -> Vec<(u16, u16, u32)> {
        let mut q = VecDeque::new();
        assert_eq!(translate(b, &mut q), b.len());
        q.iter()
            .filter(|r| r[4] != 0)
            .map(|r| {
                (
                    u16::from_le_bytes([r[10], r[11]]),
                    u16::from_le_bytes([r[14], r[15]]),
                    u32::from_le_bytes([r[16], r[17], r[18], r[19]]),
                )
            })
            .collect()
    }

    #[test]
    fn tasten_uebersetzen() {
        assert_eq!(keys(b"a\r"), [(0x41, 0x61, 0), (0x0D, 13, 0)]);
        assert_eq!(keys(b"\x1b[A\x1bOP\x1b[1;5C"), [(0x26, 0, ENHANCED), (0x70, 0, 0), (0x27, 0, ENHANCED | LEFT_CTRL)]);
        assert_eq!(keys(b"\x03"), [(0x43, 3, LEFT_CTRL)]);
        assert_eq!(keys("ä".as_bytes()), [(0, 0xE4, 0)]);
        assert_eq!(keys(b"\x1bx\x1b"), [(0x58, 0x78, LEFT_ALT), (0x1B, 0x1B, 0)]);
        // Angefangenes UTF-8-Zeichen bleibt liegen
        assert_eq!(translate(&[b'a', 0xC3], &mut VecDeque::new()), 1);
    }
}
