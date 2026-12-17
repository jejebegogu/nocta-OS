//! Farben: Glasshaus-Palette (dieselben Werte wie system/overlay/etc/xdg/foot/foot.ini, Herkunft
//! design/tokens.toml) plus die üblichen 256 Farben (6×6×6-Würfel, Graustufen).

use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};

const ANSI: [u32; 16] = [
    0x24343F, 0xFF9A80, 0x5EE8D2, 0xFFD866, 0x8CCBF2, 0xD4A5FF, 0x7EEAD9, 0xBCCDD0, // normal
    0x8FA4A9, 0xFFB8A6, 0x8AF0E0, 0xFFE599, 0xB3DDF7, 0xE4C6FF, 0xA6F2E6, 0xF4FBFA, // hell
];
pub const FOREGROUND: Rgb = rgb(0xF4FBFA);
pub const BACKGROUND: Rgb = rgb(0x1E2B35);
pub const CURSOR: Rgb = rgb(0x5EE8D2);
pub const SELECTION: Rgb = rgb(0x2A6E66);

const fn rgb(v: u32) -> Rgb {
    Rgb { r: (v >> 16) as u8, g: (v >> 8) as u8, b: v as u8 }
}

/// Farbe 0–255 der Standardtabelle.
pub fn indexed(i: u8) -> Rgb {
    match i {
        0..=15 => rgb(ANSI[i as usize]),
        16..=231 => {
            let i = i - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Rgb { r: level(i / 36), g: level((i / 6) % 6), b: level(i % 6) }
        }
        232..=255 => {
            let v = 8 + (i - 232) * 10;
            Rgb { r: v, g: v, b: v }
        }
    }
}

fn dim(c: Rgb) -> Rgb {
    let d = |v: u8| (v as f32 * 0.66) as u8;
    Rgb { r: d(c.r), g: d(c.g), b: d(c.b) }
}

/// Löst eine Zellfarbe auf; `overrides` sind per OSC gesetzte Farben des Programms.
pub fn resolve(c: Color, overrides: &dyn Fn(usize) -> Option<Rgb>) -> Rgb {
    match c {
        Color::Spec(rgb) => rgb,
        Color::Indexed(i) => overrides(i as usize).unwrap_or_else(|| indexed(i)),
        Color::Named(n) => overrides(n as usize).unwrap_or_else(|| named(n)),
    }
}

fn named(n: NamedColor) -> Rgb {
    use NamedColor::*;
    match n {
        Foreground | BrightForeground => FOREGROUND,
        Background => BACKGROUND,
        Cursor => CURSOR,
        DimForeground => dim(FOREGROUND),
        DimBlack | DimRed | DimGreen | DimYellow | DimBlue | DimMagenta | DimCyan | DimWhite => {
            dim(indexed((n as usize - DimBlack as usize) as u8))
        }
        other => indexed((other as usize).min(15) as u8), // Black..BrightWhite = 0..15
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_matches_xterm_layout() {
        assert_eq!(indexed(16), Rgb { r: 0, g: 0, b: 0 });
        assert_eq!(indexed(231), Rgb { r: 255, g: 255, b: 255 });
        assert_eq!(indexed(196), Rgb { r: 255, g: 0, b: 0 });
        assert_eq!(indexed(232), Rgb { r: 8, g: 8, b: 8 });
        assert_eq!(resolve(Color::Named(NamedColor::Red), &|_| None), rgb(0xFF9A80));
        assert_eq!(resolve(Color::Indexed(1), &|i| (i == 1).then_some(rgb(0x123456))), rgb(0x123456));
        assert_eq!(resolve(Color::Named(NamedColor::DimRed), &|_| None), dim(rgb(0xFF9A80)));
    }
}
