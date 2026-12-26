#![allow(non_snake_case)]
//! Seltenere Funktionen der C-Laufzeit: Suchen in Mehrbyte-Texten, Zahlenklassen, sortierte Suche mit
//! Kontext, Fassungen mit eigener Locale.
//! Quellen: Microsoft-Dokumentation der C-Laufzeitbibliothek (`_fpclass`, `_mbschr`, `bsearch_s`, …).

use super::crtextra::{mem_s, wide_class};
use super::{crtmath, cstr_bytes, ExportTable};
use crate::wow;

/// `_FPCLASS_*`
extern "win64" fn _fpclass(x: f64) -> i32 {
    use std::num::FpCategory::*;
    const QUIET: u64 = 1 << 51;
    let minus = x.is_sign_negative();
    match x.classify() {
        Nan if x.to_bits() & QUIET == 0 => 1,
        Nan => 2,
        Infinite => [0x200, 4][minus as usize],
        Normal => [0x100, 8][minus as usize],
        Subnormal => [0x80, 0x10][minus as usize],
        Zero => [0x40, 0x20][minus as usize],
    }
}
unsafe extern "win64" fn modff(x: f32, whole: *mut f32) -> f32 {
    whole.write_unaligned(x.trunc());
    if x.is_infinite() {
        0f32.copysign(x)
    } else {
        (x - x.trunc()).copysign(x)
    }
}
extern "win64" fn log1pf(x: f32) -> f32 {
    x.ln_1p()
}

extern "win64" fn iswascii(c: u16) -> i32 {
    (c < 0x80) as i32
}
/// Alles Druckbare außer dem Leerzeichen
extern "win64" fn iswgraph(c: u16) -> i32 {
    (wide_class(c) & 0x117) as i32
}
extern "win64" fn _towupper_l(c: u16, _locale: usize) -> u16 {
    crtmath::towupper(c)
}
unsafe extern "win64" fn _wcstod_l(s: *const u16, end: *mut usize, _locale: usize) -> f64 {
    super::crtextra::wcstod(s, end)
}
unsafe extern "win64" fn wmemmove_s(d: *mut u16, size: usize, s: *const u16, n: usize) -> i32 {
    mem_s(d as *mut u8, size.saturating_mul(2), s as *const u8, n.saturating_mul(2))
}

// Die ANSI-Codepage ist UTF-8 und kennt keine Doppelbyte-Zeichen, die `_mbs`-Funktionen rechnen
// deshalb wie unter Windows in Bytes.
unsafe extern "win64" fn _mbschr(s: *const u8, c: u32) -> usize {
    let b = std::slice::from_raw_parts(s, cstr_bytes(s).len() + 1);
    b.iter().position(|&b| b as u32 == c).map_or(0, |i| s.add(i) as usize)
}
unsafe extern "win64" fn _mbsrchr(s: *const u8, c: u32) -> usize {
    let b = std::slice::from_raw_parts(s, cstr_bytes(s).len() + 1);
    b.iter().rposition(|&b| b as u32 == c).map_or(0, |i| s.add(i) as usize)
}
unsafe extern "win64" fn _mbsstr(s: *const u8, part: *const u8) -> usize {
    let (b, part) = (cstr_bytes(s), cstr_bytes(part));
    if part.is_empty() {
        return s as usize;
    }
    b.windows(part.len()).position(|w| w == part).map_or(0, |i| s.add(i) as usize)
}

/// Wie `bsearch`, der Vergleich bekommt `context` als ersten Wert
unsafe extern "win64" fn bsearch_s(key: usize, base: usize, n: usize, size: usize, cmp: usize, context: usize) -> usize {
    let (mut lo, mut hi) = (0, n);
    while lo < hi {
        let mid = (lo + hi) / 2;
        let p = base + mid * size;
        match wow::call_app(cmp, &[context, key, p]) as i32 {
            0 => return p,
            r if r < 0 => hi = mid,
            _ => lo = mid + 1,
        }
    }
    0
}

pub(super) fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![_fpclass, modff, log1pf, iswascii, iswgraph, _towupper_l, _wcstod_l, wmemmove_s, _mbschr, _mbsrchr, _mbsstr, bsearch_s,]
}
