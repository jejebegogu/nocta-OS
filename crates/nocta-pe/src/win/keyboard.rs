//! user32: Tastaturlayouts, Scancodes und Tastennamen.
//!
//! Quelle: Microsoft-Dokumentation zu GetKeyboardLayout, LoadKeyboardLayoutW, MapVirtualKeyW,
//! GetKeyNameTextW, GetKeyboardState und den Scancodes (Satz 1). Die Linux-evdev-Codes, die
//! nocta-pe aus dem Compositor bekommt, entsprechen für die Haupttastatur den Satz-1-Codes.
//! Die Belegung ist die der Sitzung (`keymap.rs`), die Kennung nennt die Sprache aus LANG.

#![allow(non_snake_case)]

use super::kernel32::{Bool, TRUE};
use super::keymap;
use crate::{teb, wow};

/// (virtueller Code auf einer US-Tastatur, Scancode, Name)
const KEYS: &[(u8, u16, &str)] = &[
    (0x1B, 1, "Esc"),
    (0x31, 2, "1"),
    (0x32, 3, "2"),
    (0x33, 4, "3"),
    (0x34, 5, "4"),
    (0x35, 6, "5"),
    (0x36, 7, "6"),
    (0x37, 8, "7"),
    (0x38, 9, "8"),
    (0x39, 10, "9"),
    (0x30, 11, "0"),
    (0xBD, 12, "-"),
    (0xBB, 13, "="),
    (0x08, 14, "Backspace"),
    (0x09, 15, "Tab"),
    (0x51, 16, "Q"),
    (0x57, 17, "W"),
    (0x45, 18, "E"),
    (0x52, 19, "R"),
    (0x54, 20, "T"),
    (0x59, 21, "Y"),
    (0x55, 22, "U"),
    (0x49, 23, "I"),
    (0x4F, 24, "O"),
    (0x50, 25, "P"),
    (0xDB, 26, "["),
    (0xDD, 27, "]"),
    (0x0D, 28, "Enter"),
    (0x11, 29, "Ctrl"),
    (0x41, 30, "A"),
    (0x53, 31, "S"),
    (0x44, 32, "D"),
    (0x46, 33, "F"),
    (0x47, 34, "G"),
    (0x48, 35, "H"),
    (0x4A, 36, "J"),
    (0x4B, 37, "K"),
    (0x4C, 38, "L"),
    (0xBA, 39, ";"),
    (0xDE, 40, "'"),
    (0xC0, 41, "`"),
    (0x10, 42, "Shift"),
    (0xDC, 43, "\\"),
    (0x5A, 44, "Z"),
    (0x58, 45, "X"),
    (0x43, 46, "C"),
    (0x56, 47, "V"),
    (0x42, 48, "B"),
    (0x4E, 49, "N"),
    (0x4D, 50, "M"),
    (0xBC, 51, ","),
    (0xBE, 52, "."),
    (0xBF, 53, "/"),
    (0xA1, 54, "Right Shift"),
    (0x6A, 55, "Num *"),
    (0x12, 56, "Alt"),
    (0x20, 57, "Space"),
    (0x14, 58, "Caps Lock"),
    (0x70, 59, "F1"),
    (0x71, 60, "F2"),
    (0x72, 61, "F3"),
    (0x73, 62, "F4"),
    (0x74, 63, "F5"),
    (0x75, 64, "F6"),
    (0x76, 65, "F7"),
    (0x77, 66, "F8"),
    (0x78, 67, "F9"),
    (0x79, 68, "F10"),
    (0x90, 69, "Pause"),
    (0x91, 70, "Scroll Lock"),
    (0x67, 71, "Num 7"),
    (0x68, 72, "Num 8"),
    (0x69, 73, "Num 9"),
    (0x6D, 74, "Num -"),
    (0x64, 75, "Num 4"),
    (0x65, 76, "Num 5"),
    (0x66, 77, "Num 6"),
    (0x6B, 78, "Num +"),
    (0x61, 79, "Num 1"),
    (0x62, 80, "Num 2"),
    (0x63, 81, "Num 3"),
    (0x60, 82, "Num 0"),
    (0x6E, 83, "Num Del"),
    (0xE2, 86, "\\"),
    (0x7A, 87, "F11"),
    (0x7B, 88, "F12"),
];

/// Erweiterte Tasten (E0-Präfix): gleicher Scancode wie die Ziffernblock-Taste, Bit 24 gesetzt
const EXTENDED: &[(u8, u16, &str)] = &[
    (0x24, 71, "Home"),
    (0x26, 72, "Up"),
    (0x21, 73, "Page Up"),
    (0x25, 75, "Left"),
    (0x27, 77, "Right"),
    (0x23, 79, "End"),
    (0x28, 80, "Down"),
    (0x22, 81, "Page Down"),
    (0x2D, 82, "Insert"),
    (0x2E, 83, "Delete"),
    (0x6F, 53, "Num /"),
    (0x5B, 91, "Left Windows"),
    (0x5C, 92, "Right Windows"),
    (0x5D, 93, "Application"),
];

fn hkl() -> usize {
    let l = super::sysinfo::lang_id() as usize;
    (l << 16) | l
}

extern "win64" fn GetKeyboardLayout(_tid: u32) -> usize {
    hkl()
}

unsafe extern "win64" fn GetKeyboardLayoutList(n: i32, list: *mut u8) -> i32 {
    if n > 0 && !list.is_null() {
        wow::put_ptr(list, hkl());
    }
    1
}

unsafe extern "win64" fn GetKeyboardLayoutNameW(buf: *mut u16) -> Bool {
    super::fs::put_w(&format!("{:08X}", super::sysinfo::lang_id()), buf, 9);
    TRUE
}
unsafe extern "win64" fn GetKeyboardLayoutNameA(buf: *mut u8) -> Bool {
    super::fs::put_a(&format!("{:08X}", super::sysinfo::lang_id()), buf, 9);
    TRUE
}

/// Nur das Layout der Sitzung ist verfügbar: andere Namen liefern trotzdem dieses (wie Windows
/// mit KLF_SUBSTITUTE_OK, wenn das gewünschte fehlt)
unsafe extern "win64" fn LoadKeyboardLayoutW(_name: *const u16, _flags: u32) -> usize {
    hkl()
}
unsafe extern "win64" fn LoadKeyboardLayoutA(_name: *const u8, _flags: u32) -> usize {
    hkl()
}
extern "win64" fn ActivateKeyboardLayout(h: usize, _flags: u32) -> usize {
    if h == 0 || h == 1 || h == hkl() || h == (hkl() & 0xFFFF_FFFF) {
        hkl()
    } else {
        teb::set_last_error(87);
        0
    }
}

extern "win64" fn MapVirtualKeyW(code: u32, kind: u32) -> u32 {
    match kind {
        0 | 4 => keymap::vk_to_scan(code, kind == 4), // MAPVK_VK_TO_VSC(_EX)
        1 | 3 => keymap::scan_to_vk(code, kind == 3), // MAPVK_VSC_TO_VK(_EX)
        2 => keymap::vk_to_char(code),                // MAPVK_VK_TO_CHAR
        _ => 0,
    }
}
extern "win64" fn MapVirtualKeyA(code: u32, kind: u32) -> u32 {
    MapVirtualKeyW(code, kind)
}
extern "win64" fn MapVirtualKeyExW(code: u32, kind: u32, _hkl: usize) -> u32 {
    MapVirtualKeyW(code, kind)
}
extern "win64" fn MapVirtualKeyExA(code: u32, kind: u32, _hkl: usize) -> u32 {
    MapVirtualKeyW(code, kind)
}

/// Zeichen einer Taste beim Tastaturzustand `state` (256 Byte, Bit 7 gedrückt, Bit 0 eingerastet).
/// Rückgabe: Zahl der Zeichen, -1 für eine Tottaste (ihr Zeichen steht im Puffer), 0 für keins.
/// Eine Tottaste wirkt hier nicht auf den nächsten Aufruf; fertig zusammengesetzte Zeichen kommen
/// über WM_CHAR (KI-PE-015).
unsafe extern "win64" fn ToUnicodeEx(vk: u32, scan: u32, state: *const u8, buf: *mut u16, len: i32, _flags: u32, _hkl: usize) -> i32 {
    // Bit 15 im Scancode: Taste losgelassen, liefert nie ein Zeichen
    if buf.is_null() || len <= 0 || scan & 0x8000 != 0 {
        return 0;
    }
    let key = |vk: usize| if state.is_null() { 0 } else { *state.add(vk) };
    let down = |vks: [usize; 3]| vks.iter().any(|&v| key(v) & 0x80 != 0);
    let (ctrl, alt) = (down([0x11, 0xA2, 0xA3]), down([0x12, 0xA4, 0xA5]));
    let mut mods = 0;
    if down([0x10, 0xA0, 0xA1]) {
        mods |= keymap::SHIFT;
    }
    if key(0x14) & 1 != 0 {
        mods |= keymap::CAPS;
    }
    if ctrl && alt {
        mods |= keymap::ALTGR; // Windows meldet AltGr als Strg+Alt
    }
    let (c, n) = match keymap::translate(vk, scan, mods, ctrl && !alt) {
        keymap::Out::None => return 0,
        keymap::Out::Char(c) => (c, 0),
        keymap::Out::Dead(c) => (c, -1),
    };
    let mut units = [0u16; 2];
    let units = c.encode_utf16(&mut units);
    if units.len() > len as usize {
        return 0;
    }
    std::ptr::copy_nonoverlapping(units.as_ptr(), buf, units.len());
    if len as usize > units.len() {
        *buf.add(units.len()) = 0;
    }
    if n < 0 {
        n
    } else {
        units.len() as i32
    }
}
unsafe extern "win64" fn ToUnicode(vk: u32, scan: u32, state: *const u8, buf: *mut u16, len: i32, flags: u32) -> i32 {
    ToUnicodeEx(vk, scan, state, buf, len, flags, 0)
}
/// VkKeyScan: Taste im unteren, Umschalttasten (1 Umschalt, 2 Strg, 4 Alt) im oberen Byte
extern "win64" fn VkKeyScanExW(c: u16, _hkl: usize) -> i16 {
    keymap::find(char::from_u32(c as u32).unwrap_or('\0'))
}
extern "win64" fn VkKeyScanW(c: u16) -> i16 {
    VkKeyScanExW(c, 0)
}
extern "win64" fn VkKeyScanExA(c: u8, _hkl: usize) -> i16 {
    keymap::find(char::from_u32(super::kernel32::cp1252_char(c) as u32).unwrap_or('\0'))
}
extern "win64" fn VkKeyScanA(c: u8) -> i16 {
    VkKeyScanExA(c, 0)
}

fn key_name(lparam: i32) -> Option<&'static str> {
    let scan = ((lparam >> 16) & 0xFF) as u16;
    let ext = lparam & (1 << 24) != 0;
    if ext {
        if let Some(k) = EXTENDED.iter().find(|k| k.1 == scan) {
            return Some(k.2);
        }
        if scan == 28 {
            return Some("Num Enter");
        }
        if scan == 29 {
            return Some("Right Ctrl");
        }
        if scan == 56 {
            return Some("Right Alt");
        }
    }
    KEYS.iter().find(|k| k.1 == scan).map(|k| k.2)
}

unsafe extern "win64" fn GetKeyNameTextW(lparam: i32, buf: *mut u16, size: i32) -> i32 {
    let Some(n) = key_name(lparam) else { return 0 };
    if buf.is_null() || size <= 0 {
        return 0;
    }
    let w: Vec<u16> = n.encode_utf16().take(size as usize - 1).collect();
    std::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
    *buf.add(w.len()) = 0;
    w.len() as i32
}
unsafe extern "win64" fn GetKeyNameTextA(lparam: i32, buf: *mut u8, size: i32) -> i32 {
    let Some(n) = key_name(lparam) else { return 0 };
    if buf.is_null() || size <= 0 {
        return 0;
    }
    let b: Vec<u8> = n.bytes().take(size as usize - 1).collect();
    std::ptr::copy_nonoverlapping(b.as_ptr(), buf, b.len());
    *buf.add(b.len()) = 0;
    b.len() as i32
}

/// GetKeyboardState: Zustand der Tasten zur zuletzt abgeholten Nachricht (Umschalt/Strg/Alt;
/// andere Tasten werden nicht verfolgt und gelten als losgelassen)
unsafe extern "win64" fn GetKeyboardState(out: *mut u8) -> Bool {
    if out.is_null() {
        teb::set_last_error(87);
        return 0;
    }
    for vk in 0..256 {
        let s = super::user32::vk_state(vk);
        *out.add(vk as usize) = (if s < 0 { 0x80 } else { 0 }) | (s & 1) as u8;
    }
    TRUE
}

/// OEM-Codepage ist wie die ANSI-Codepage UTF-8: Umwandlung ist eine Kopie
unsafe extern "win64" fn OemToCharBuffA(src: *const u8, dst: *mut u8, n: u32) -> Bool {
    std::ptr::copy(src, dst, n as usize);
    TRUE
}
unsafe extern "win64" fn CharToOemBuffA(src: *const u8, dst: *mut u8, n: u32) -> Bool {
    std::ptr::copy(src, dst, n as usize);
    TRUE
}
unsafe extern "win64" fn CharToOemBuffW(src: *const u16, dst: *mut u8, n: u32) -> Bool {
    let s = String::from_utf16_lossy(std::slice::from_raw_parts(src, n as usize));
    // Der Zielpuffer hat nur `n` Bytes: Zeichen außerhalb von ASCII werden zu „?“
    for (i, c) in s.chars().take(n as usize).enumerate() {
        *dst.add(i) = if c.is_ascii() { c as u8 } else { b'?' };
    }
    TRUE
}
unsafe extern "win64" fn OemToCharA(src: *const u8, dst: *mut u8) -> Bool {
    std::ptr::copy(src, dst, super::cstr_bytes(src).len() + 1);
    TRUE
}
unsafe extern "win64" fn CharToOemA(src: *const u8, dst: *mut u8) -> Bool {
    std::ptr::copy(src, dst, super::cstr_bytes(src).len() + 1);
    TRUE
}

/// GetKeyboardType: 0 = Typ (4: erweiterte 101/102-Tasten-Tastatur, wie jede PC-Tastatur unter
/// Linux/evdev), 1 = Untertyp (0, herstellerabhängig), 2 = Anzahl Funktionstasten (12)
extern "win64" fn GetKeyboardType(which: i32) -> i32 {
    match which {
        0 => 4,
        1 => 0,
        2 => 12,
        _ => 0,
    }
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        GetKeyboardType,
        GetKeyboardLayout,
        GetKeyboardLayoutList,
        GetKeyboardLayoutNameW,
        GetKeyboardLayoutNameA,
        LoadKeyboardLayoutW,
        LoadKeyboardLayoutA,
        ActivateKeyboardLayout,
        MapVirtualKeyW,
        MapVirtualKeyA,
        MapVirtualKeyExW,
        MapVirtualKeyExA,
        ToUnicodeEx,
        ToUnicode,
        VkKeyScanExW,
        VkKeyScanExA,
        VkKeyScanW,
        VkKeyScanA,
        GetKeyNameTextW,
        GetKeyNameTextA,
        GetKeyboardState,
        OemToCharBuffA,
        CharToOemBuffA,
        CharToOemBuffW,
        OemToCharA,
        CharToOemA,
    ]
}
