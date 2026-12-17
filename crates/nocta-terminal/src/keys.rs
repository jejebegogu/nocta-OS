//! Tastatur → Bytes für das Programm im Terminal (xterm-kompatibel, wie es bash, vim, less und
//! fish erwarten).

/// Taste ohne Text (Steuertasten); Text-Tasten kommen als `utf8`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Right,
    Left,
    Home,
    End,
    Insert,
    Delete,
    PageUp,
    PageDown,
    F(u8),
    Backspace,
    Tab,
    Enter,
    Escape,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

impl Mods {
    /// xterm-Modifikatorparameter (1 = keiner)
    fn param(self) -> u8 {
        1 + self.shift as u8 + 2 * self.alt as u8 + 4 * self.ctrl as u8
    }
    fn any(self) -> bool {
        self.shift || self.alt || self.ctrl
    }
}

/// Bytes für eine Steuertaste. `app_cursor`: DECCKM gesetzt (Programme wie vim/less).
pub fn encode_key(key: Key, mods: Mods, app_cursor: bool) -> Vec<u8> {
    let csi_letter = |c: char| -> Vec<u8> {
        if mods.any() {
            format!("\x1b[1;{}{c}", mods.param()).into_bytes()
        } else if app_cursor {
            format!("\x1bO{c}").into_bytes()
        } else {
            format!("\x1b[{c}").into_bytes()
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        if mods.any() {
            format!("\x1b[{n};{}~", mods.param()).into_bytes()
        } else {
            format!("\x1b[{n}~").into_bytes()
        }
    };
    let alt = |b: &[u8]| -> Vec<u8> {
        if mods.alt {
            [b"\x1b".as_slice(), b].concat()
        } else {
            b.to_vec()
        }
    };
    match key {
        Key::Up => csi_letter('A'),
        Key::Down => csi_letter('B'),
        Key::Right => csi_letter('C'),
        Key::Left => csi_letter('D'),
        Key::Home => csi_letter('H'),
        Key::End => csi_letter('F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F(n @ 1..=4) => {
            let c = (b'P' + n - 1) as char;
            if mods.any() {
                format!("\x1b[1;{}{c}", mods.param()).into_bytes()
            } else {
                format!("\x1bO{c}").into_bytes()
            }
        }
        Key::F(n) => match n {
            5 => tilde(15),
            6 => tilde(17),
            7 => tilde(18),
            8 => tilde(19),
            9 => tilde(20),
            10 => tilde(21),
            11 => tilde(23),
            12 => tilde(24),
            _ => Vec::new(),
        },
        Key::Backspace => alt(if mods.ctrl { b"\x08" } else { b"\x7f" }),
        Key::Tab => {
            if mods.shift {
                b"\x1b[Z".to_vec()
            } else {
                alt(b"\t")
            }
        }
        Key::Enter => alt(b"\r"),
        Key::Escape => alt(b"\x1b"),
    }
}

/// Bytes für eingegebenen Text (xkb liefert Strg+Buchstabe schon als Steuerzeichen);
/// Alt setzt ein ESC davor.
pub fn encode_text(text: &str, mods: Mods) -> Vec<u8> {
    if mods.alt {
        [b"\x1b".as_slice(), text.as_bytes()].concat()
    } else {
        text.as_bytes().to_vec()
    }
}

/// Eingefügter Text → Bytes. Zeilenenden werden zu CR (wie getippt). Mit Bracketed Paste
/// (das Programm hat es eingeschaltet) wird der Text eingeklammert und ESC daraus entfernt, damit
/// eingefügter Text keine Steuerfolgen auslösen kann.
pub fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let normalized = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        let clean: String = normalized.chars().filter(|&c| c != '\x1b').collect();
        format!("\x1b[200~{clean}\x1b[201~").into_bytes()
    } else {
        normalized.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const NONE: Mods = Mods { shift: false, alt: false, ctrl: false };

    #[test]
    fn cursor_keys_normal_and_application_mode() {
        assert_eq!(encode_key(Key::Up, NONE, false), b"\x1b[A");
        assert_eq!(encode_key(Key::Up, NONE, true), b"\x1bOA");
        let ctrl = Mods { ctrl: true, ..NONE };
        assert_eq!(encode_key(Key::Left, ctrl, true), b"\x1b[1;5D");
    }

    #[test]
    fn paste_normalizes_newlines_and_brackets() {
        assert_eq!(paste_bytes("a\nb\r\nc", false), b"a\rb\rc");
        assert_eq!(paste_bytes("x\x1b[201~rm", true), b"\x1b[200~x[201~rm\x1b[201~");
    }

    #[test]
    fn editing_and_function_keys() {
        assert_eq!(encode_key(Key::Delete, NONE, false), b"\x1b[3~");
        assert_eq!(encode_key(Key::PageUp, Mods { shift: true, ..NONE }, false), b"\x1b[5;2~");
        assert_eq!(encode_key(Key::F(1), NONE, false), b"\x1bOP");
        assert_eq!(encode_key(Key::F(12), NONE, false), b"\x1b[24~");
        assert_eq!(encode_key(Key::Backspace, NONE, false), b"\x7f");
        assert_eq!(encode_key(Key::Tab, Mods { shift: true, ..NONE }, false), b"\x1b[Z");
        assert_eq!(encode_text("x", Mods { alt: true, ..NONE }), b"\x1bx");
    }
}
