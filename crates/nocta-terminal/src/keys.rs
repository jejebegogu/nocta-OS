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

/// Maustaste für Mausberichte an Programme (xterm-Kodierung)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
}

/// Mausbericht für Programme, die die Maus angefordert haben (htop, mc, vim mit mouse=a).
/// `col`/`line` zählen ab 0 im sichtbaren Raster. `motion`: Bewegung mit gedrückter (oder ohne,
/// dann `button = None`) Taste. `sgr`: Modus 1006, sonst die alte X10-Kodierung, die nur bis
/// Spalte/Zeile 223 reicht – darüber gibt es keinen Bericht.
pub fn encode_mouse(
    button: Option<MouseButton>,
    col: usize,
    line: usize,
    mods: Mods,
    release: bool,
    motion: bool,
    sgr: bool,
) -> Option<Vec<u8>> {
    let base = match button {
        Some(MouseButton::Left) => 0,
        Some(MouseButton::Middle) => 1,
        Some(MouseButton::Right) => 2,
        Some(MouseButton::WheelUp) => 64,
        Some(MouseButton::WheelDown) => 65,
        None => 3,
    };
    let mut code = base + if motion { 32 } else { 0 };
    if mods.shift {
        code += 4;
    }
    if mods.alt {
        code += 8;
    }
    if mods.ctrl {
        code += 16;
    }
    if sgr {
        return Some(format!("\x1b[<{};{};{}{}", code, col + 1, line + 1, if release { 'm' } else { 'M' }).into_bytes());
    }
    if release {
        code = (code & !3) | 3; // X10 kennt beim Loslassen keine Taste
    }
    if col > 222 || line > 222 {
        return None;
    }
    Some(vec![0x1b, b'[', b'M', 32 + code as u8, 33 + col as u8, 33 + line as u8])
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

/// Mögliche Namen einer gedrückten Taste in der Schreibweise der Kürzel (`ctrl+shift+c`). `name` ist
/// der xkb-Name (`XK_C`). Zeichen, die auf manchen Tastaturen nur mit Umschalt gehen (Plus auf
/// US-Tastaturen), treffen auch ohne Umschalt im Kürzel.
pub fn step_names(name: &str, mods: Mods, logo: bool) -> Vec<String> {
    let name = name.strip_prefix("XK_").unwrap_or(name).to_lowercase();
    let key = match name.as_str() {
        "kp_add" => "plus",
        "kp_subtract" => "minus",
        "kp_enter" => "return",
        "iso_left_tab" => "tab",
        "page_up" => "prior",
        "page_down" => "next",
        n => n.strip_prefix("kp_").filter(|d| d.len() == 1).unwrap_or(n),
    };
    let step = |shift: bool, key: &str| {
        let mut s = String::new();
        for (on, m) in [(logo, "super+"), (mods.ctrl, "ctrl+"), (mods.alt, "alt+"), (shift, "shift+")] {
            if on {
                s.push_str(m);
            }
        }
        s + key
    };
    let mut out = vec![step(mods.shift, key)];
    if mods.shift && matches!(key, "plus" | "underscore" | "question" | "asterisk") {
        out.push(step(false, key));
    }
    if key == "equal" {
        out.push(step(false, "plus")); // Strg+= vergrößert wie bisher
    }
    out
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
    fn mouse_reports() {
        let m = Mods::default();
        assert_eq!(encode_mouse(Some(MouseButton::Left), 4, 2, m, false, false, true).unwrap(), b"\x1b[<0;5;3M");
        assert_eq!(encode_mouse(Some(MouseButton::Left), 4, 2, m, true, false, true).unwrap(), b"\x1b[<0;5;3m");
        assert_eq!(encode_mouse(Some(MouseButton::Left), 0, 0, m, false, true, true).unwrap(), b"\x1b[<32;1;1M");
        assert_eq!(
            encode_mouse(Some(MouseButton::WheelDown), 0, 0, Mods { ctrl: true, ..m }, false, false, true).unwrap(),
            b"\x1b[<81;1;1M"
        );
        assert_eq!(encode_mouse(Some(MouseButton::Right), 0, 0, m, false, false, false).unwrap(), b"\x1b[M\"!!");
        assert_eq!(encode_mouse(Some(MouseButton::Right), 0, 0, m, true, false, false).unwrap(), b"\x1b[M#!!");
        assert_eq!(encode_mouse(Some(MouseButton::Left), 300, 0, m, false, false, false), None);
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

    #[test]
    fn shortcut_names_match_the_settings() {
        let ctrl = Mods { ctrl: true, ..NONE };
        let both = Mods { ctrl: true, shift: true, ..NONE };
        assert_eq!(step_names("XK_c", ctrl, false), ["ctrl+c"]);
        assert_eq!(step_names("XK_C", both, false), ["ctrl+shift+c"]);
        assert_eq!(step_names("XK_Page_Up", Mods { shift: true, ..NONE }, false), ["shift+prior"]);
        assert_eq!(step_names("XK_KP_0", ctrl, false), ["ctrl+0"]);
        assert!(step_names("XK_plus", both, false).contains(&"ctrl+plus".to_string()));
        assert_eq!(step_names("XK_k", NONE, true), ["super+k"]);
    }
}
