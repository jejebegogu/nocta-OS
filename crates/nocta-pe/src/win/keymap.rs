//! Übersetzung zwischen Linux-Tasten (evdev), Windows-Scancodes, virtuellen Tasten und Zeichen
//! nach der Tastaturbelegung der Sitzung.
//!
//! Quellen: Microsoft-Dokumentation „Virtual-Key Codes“, „Keyboard Input Overview“ (Scancodes, Satz
//! 1), „ToUnicodeEx“, „MapVirtualKeyExW“; linux/input-event-codes.h; Dokumentation von libxkbcommon.

use std::sync::OnceLock;
use xkbcommon::xkb;

/// Was eine Taste bei bestimmten Umschalttasten liefert
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Out {
    None,
    Char(char),
    /// Tottaste, dargestellt durch das alleinstehende Zeichen
    Dead(char),
}

/// Zustand der Umschalttasten als Index in die Tabelle
pub const SHIFT: usize = 1;
pub const CAPS: usize = 2;
pub const ALTGR: usize = 4;

const KEYS: usize = 128;

/// Scancode und Kennzeichen „erweitert“ zu evdev-Codes, die nicht dem Satz 1 entsprechen
const EXTENDED: &[(u32, u32)] = &[
    (96, 0x1C),
    (97, 0x1D),
    (98, 0x35),
    (99, 0x37),
    (100, 0x38),
    (102, 0x47),
    (103, 0x48),
    (104, 0x49),
    (105, 0x4B),
    (106, 0x4D),
    (107, 0x4F),
    (108, 0x50),
    (109, 0x51),
    (110, 0x52),
    (111, 0x53),
    (113, 0x20),
    (114, 0x2E),
    (115, 0x30),
    (125, 0x5B),
    (126, 0x5C),
    (127, 0x5D),
    (158, 0x6A),
    (159, 0x69),
    (163, 0x19),
    (164, 0x22),
    (165, 0x10),
    (166, 0x24),
];

/// Virtuelle Tasten, die nicht von der Belegung abhängen (evdev-Code, Taste)
const FIXED: &[(u32, u8)] = &[
    (1, 0x1B),
    (14, 0x08),
    (15, 0x09),
    (28, 0x0D),
    (29, 0x11),
    (42, 0x10),
    (54, 0x10),
    (55, 0x6A),
    (56, 0x12),
    (57, 0x20),
    (58, 0x14),
    (69, 0x90),
    (70, 0x91),
    (74, 0x6D),
    (78, 0x6B),
    (96, 0x0D),
    (97, 0x11),
    (98, 0x6F),
    (99, 0x2C),
    (100, 0x12),
    (102, 0x24),
    (103, 0x26),
    (104, 0x21),
    (105, 0x25),
    (106, 0x27),
    (107, 0x23),
    (108, 0x28),
    (109, 0x22),
    (110, 0x2D),
    (111, 0x2E),
    (113, 0xAD),
    (114, 0xAE),
    (115, 0xAF),
    (119, 0x13),
    (125, 0x5B),
    (126, 0x5C),
    (127, 0x5D),
    (158, 0xA6),
    (159, 0xA7),
    (163, 0xB0),
    (164, 0xB3),
    (165, 0xB1),
    (166, 0xB2),
];

/// Ziffernblock: (evdev-Code, mit NumLock, ohne)
const KEYPAD: &[(u32, u8, u8)] = &[
    (71, 0x67, 0x24),
    (72, 0x68, 0x26),
    (73, 0x69, 0x21),
    (75, 0x64, 0x25),
    (76, 0x65, 0x0C),
    (77, 0x66, 0x27),
    (79, 0x61, 0x23),
    (80, 0x62, 0x28),
    (81, 0x63, 0x22),
    (82, 0x60, 0x2D),
    (83, 0x6E, 0x2E),
];

/// evdev-Code → (Scancode, erweitert), wie sie in lParam einer Tastennachricht stehen
pub fn scancode(raw: u32) -> (u32, bool) {
    match raw {
        69 => (0x45, true), // NumLock; ohne Kennzeichen wäre es Pause
        119 => (0x45, false),
        _ => EXTENDED.iter().find(|e| e.0 == raw).map_or((raw & 0xFF, false), |e| (e.1, true)),
    }
}

/// Scancode, auch in der Form 0xE0xx, → evdev-Code
fn evdev(scan: u32) -> u32 {
    let low = scan & 0xFF;
    match scan & 0xFF00 {
        0xE000 if low == 0x45 => 69,
        0xE000 => EXTENDED.iter().find(|e| e.1 == low).map_or(0, |e| e.0),
        0xE100 => 119,
        _ => low,
    }
}

struct Map {
    /// Zeichen je Taste und Umschaltzustand
    out: Vec<[Out; 8]>,
}

fn output(sym: xkb::Keysym) -> Out {
    let raw = sym.raw();
    // Tottasten von xkb und das Zeichen, das Windows für sie meldet
    let dead = match raw {
        0xFE50 => '`',
        0xFE51 => '´',
        0xFE52 => '^',
        0xFE53 => '~',
        0xFE54 => '¯',
        0xFE55 => '˘',
        0xFE56 => '˙',
        0xFE57 => '¨',
        0xFE58 => '°',
        0xFE59 => '˝',
        0xFE5A => 'ˇ',
        0xFE5B => '¸',
        0xFE5C => '˛',
        _ => '\0',
    };
    if dead != '\0' {
        return Out::Dead(dead);
    }
    match char::from_u32(xkb::keysym_to_utf32(sym)) {
        Some('\0') | None => Out::None,
        Some(c) => Out::Char(c),
    }
}

fn build(text: Option<&str>) -> Option<Map> {
    let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let keymap = match text {
        Some(t) => xkb::Keymap::new_from_string(&ctx, t.to_string(), xkb::KEYMAP_FORMAT_TEXT_V1, xkb::KEYMAP_COMPILE_NO_FLAGS)?,
        None => xkb::Keymap::new_from_names(&ctx, "", "", "us", "", None, xkb::KEYMAP_COMPILE_NO_FLAGS)?,
    };
    let bit = |name: &str| match keymap.mod_get_index(name) {
        i if i < 32 => 1u32 << i,
        _ => 0,
    };
    let bits = [bit(xkb::MOD_NAME_SHIFT), bit(xkb::MOD_NAME_CAPS), bit("Mod5")];
    let mut out = vec![[Out::None; 8]; KEYS];
    let mut state = xkb::State::new(&keymap);
    for mods in 0..8usize {
        let mask = (0..3).filter(|i| mods >> i & 1 != 0).fold(0, |m, i| m | bits[i]);
        state.update_mask(mask, 0, 0, 0, 0, 0);
        for (raw, slot) in out.iter_mut().enumerate().skip(1) {
            // xkb-Tastencodes sind evdev-Codes plus 8
            let sym = state.key_get_one_sym(xkb::Keycode::new(raw as u32 + 8));
            // Ohne AltGr-Ebene liefert xkb das normale Zeichen; Windows liefert dann nichts
            let plain = mods & ALTGR != 0 && {
                state.update_mask(mask & !bits[2], 0, 0, 0, 0, 0);
                let same = state.key_get_one_sym(xkb::Keycode::new(raw as u32 + 8)) == sym;
                state.update_mask(mask, 0, 0, 0, 0, 0);
                same
            };
            slot[mods] = if plain { Out::None } else { output(sym) };
        }
    }
    Some(Map { out })
}

fn map() -> Option<&'static Map> {
    static MAP: OnceLock<Option<Map>> = OnceLock::new();
    MAP.get_or_init(|| build(super::display::keymap()).or_else(|| build(None))).as_ref()
}

fn plain(raw: u32) -> Out {
    map().and_then(|m| m.out.get(raw as usize)).map_or(Out::None, |o| o[0])
}

/// Virtuelle Taste einer Taste, die von der Belegung abhängt. Buchstaben und Ziffern stehen für
/// sich, für Sonderzeichen gelten die Tastencodes der deutschen und der US-Belegung; alles andere
/// richtet sich nach der Lage der Taste wie auf einer US-Tastatur.
fn layout_vk(raw: u32) -> u8 {
    // Ziffernreihe: auch wenn die Belegung dort andere Zeichen hat (französisch)
    if let 2..=11 = raw {
        return if raw == 11 { b'0' } else { b'1' + (raw - 2) as u8 };
    }
    let by_place = match raw {
        12 => 0xBD,
        13 => 0xBB,
        16..=25 => b"QWERTYUIOP"[raw as usize - 16],
        26 => 0xDB,
        27 => 0xDD,
        30..=38 => b"ASDFGHJKL"[raw as usize - 30],
        39 => 0xBA,
        40 => 0xDE,
        41 => 0xC0,
        43 => 0xDC,
        44..=50 => b"ZXCVBNM"[raw as usize - 44],
        51 => 0xBC,
        52 => 0xBE,
        53 => 0xBF,
        86 => 0xE2,
        _ => return 0,
    };
    if raw == 86 {
        return by_place;
    }
    match plain(raw) {
        Out::Char(c) if c.is_ascii_alphabetic() => c.to_ascii_uppercase() as u8,
        Out::Char(c) => match c {
            ';' | 'ü' => 0xBA,
            '=' | '+' => 0xBB,
            ',' => 0xBC,
            '-' => 0xBD,
            '.' => 0xBE,
            '/' | '#' => 0xBF,
            '`' | 'ö' => 0xC0,
            '[' | 'ß' => 0xDB,
            '\\' => 0xDC,
            ']' => 0xDD,
            '\'' | 'ä' => 0xDE,
            _ => by_place,
        },
        Out::Dead('^') => 0xDC,
        Out::Dead('´') => 0xDD,
        _ => by_place,
    }
}

/// evdev-Code → virtuelle Taste (0: unbekannt)
pub fn vk_of(raw: u32, numlock: bool) -> u32 {
    if let 59..=68 = raw {
        return 0x70 + raw - 59; // F1 bis F10
    }
    if let 87 | 88 = raw {
        return 0x7A + raw - 87;
    }
    if let 183..=194 = raw {
        return 0x7C + raw - 183; // F13 bis F24
    }
    if let Some(k) = KEYPAD.iter().find(|k| k.0 == raw) {
        return if numlock { k.1 } else { k.2 } as u32;
    }
    FIXED.iter().find(|f| f.0 == raw).map_or_else(|| layout_vk(raw) as u32, |f| f.1 as u32)
}

/// Virtuelle Taste → evdev-Code (0: keine)
fn raw_of(vk: u32) -> u32 {
    match vk {
        0xA0 => return 42,
        0xA1 => return 54,
        0xA2 => return 29,
        0xA3 => return 97,
        0xA4 => return 56,
        0xA5 => return 100,
        0 => return 0,
        _ => {}
    }
    (1..=194).find(|&r| vk_of(r, true) == vk).unwrap_or(0)
}

/// MapVirtualKey MAPVK_VK_TO_VSC (`ex`: MAPVK_VK_TO_VSC_EX, erweiterte Tasten als 0xE0xx)
pub fn vk_to_scan(vk: u32, ex: bool) -> u32 {
    let raw = raw_of(vk);
    if raw == 119 && ex {
        return 0xE11D; // Pause ist eine Folge aus drei Bytes, die mit E1 1D beginnt
    }
    let (scan, extended) = scancode(raw);
    if ex && extended && vk != 0x90 {
        0xE000 | scan
    } else {
        scan
    }
}

/// MapVirtualKey MAPVK_VSC_TO_VK (`ex`: linke und rechte Umschalttasten unterscheiden)
pub fn scan_to_vk(scan: u32, ex: bool) -> u32 {
    let raw = evdev(scan);
    match (raw, ex) {
        (42, true) => 0xA0,
        (54, true) => 0xA1,
        (29, true) => 0xA2,
        (97, true) => 0xA3,
        (56, true) => 0xA4,
        (100, true) => 0xA5,
        _ => vk_of(raw, false),
    }
}

/// MapVirtualKey MAPVK_VK_TO_CHAR: Zeichen ohne Umschalttaste als Großbuchstabe, Tottasten mit Bit 31
pub fn vk_to_char(vk: u32) -> u32 {
    if let Some(c) = keypad_char(vk) {
        return c as u32;
    }
    match plain(raw_of(vk)) {
        Out::Char(c) => c.to_uppercase().next().unwrap_or(c) as u32,
        Out::Dead(c) => 0x8000_0000 | c as u32,
        Out::None => 0,
    }
}

fn keypad_char(vk: u32) -> Option<char> {
    Some(match vk {
        0x60..=0x69 => (b'0' + (vk - 0x60) as u8) as char,
        0x6A => '*',
        0x6B => '+',
        0x6D => '-',
        0x6E => match map()?.out[83][SHIFT] {
            Out::Char(',') => ',',
            _ => '.',
        },
        0x6F => '/',
        _ => return None,
    })
}

/// Zeichen einer Taste. `mods` aus [`SHIFT`], [`CAPS`] und [`ALTGR`]; `ctrl` ohne Alt liefert die
/// Steuerzeichen.
pub fn translate(vk: u32, scan: u32, mods: usize, ctrl: bool) -> Out {
    if ctrl {
        return match vk {
            0x41..=0x5A => Out::Char((vk as u8 - 0x40) as char),
            0x0D => Out::Char('\n'),
            0x08 => Out::Char('\x7f'),
            0x20 => Out::Char(' '),
            _ => Out::None,
        };
    }
    if let Some(c) = keypad_char(vk) {
        return Out::Char(c);
    }
    // Die virtuelle Taste entscheidet; nur wenn sie zu keiner Taste gehört, der Scancode
    let raw = match raw_of(vk) {
        0 => evdev(scan & 0x7FFF),
        r => r,
    };
    map().and_then(|m| m.out.get(raw as usize)).map_or(Out::None, |o| o[mods & 7])
}

/// VkKeyScan: Taste und Umschalttasten, die `c` erzeugen; -1, wenn es keine gibt
pub fn find(c: char) -> i16 {
    let Some(m) = map() else { return -1 };
    for (mods, high) in [(0, 0), (SHIFT, 1), (ALTGR, 6), (SHIFT | ALTGR, 7)] {
        if let Some(raw) = (1..KEYS).find(|&r| m.out[r][mods] == Out::Char(c)) {
            return (high << 8) | vk_of(raw as u32, true) as i16;
        }
    }
    -1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scancodes_gehen_hin_und_zurueck() {
        for raw in (1..=88).chain(EXTENDED.iter().map(|e| e.0)).filter(|r| !matches!(r, 84 | 85)) {
            let (scan, ext) = scancode(raw);
            assert_eq!(evdev(if ext { 0xE000 | scan } else { scan }), raw, "evdev {raw}");
        }
        assert_eq!(scancode(103), (0x48, true)); // Pfeil hoch
    }

    #[test]
    fn us_belegung_ohne_sitzung() {
        let Some(m) = build(None) else { return }; // ohne xkb-Daten nicht prüfbar
        assert_eq!(m.out[30][0], Out::Char('a'));
        assert_eq!(m.out[30][SHIFT], Out::Char('A'));
        assert_eq!(m.out[3][SHIFT], Out::Char('@'));
        assert_eq!(m.out[30][ALTGR], Out::None);
    }
}
