#![allow(non_snake_case)]
//! normaliz.dll (auch über kernel32.dll): Domainnamen mit Sonderzeichen und Unicode-Normalformen.
//!
//! Quellen: Microsoft-Dokumentation zu IdnToAscii, IdnToUnicode, NormalizeString und
//! IsNormalizedString; Unicode UTS #46 und UAX #15 (Crates `idna` und `icu_normalizer`).

use super::kernel32::{Bool, FALSE, TRUE};
use crate::teb;
use icu_normalizer::{ComposingNormalizerBorrowed as Compose, DecomposingNormalizerBorrowed as Decompose};

const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_INVALID_NAME: u32 = 123;
const ERROR_NO_UNICODE_TRANSLATION: u32 = 1113;
/// Nur Buchstaben, Ziffern und Bindestrich im Namen
const IDN_USE_STD3_ASCII_RULES: u32 = 2;

/// Text des Programms; `true`, wenn das Nullzeichen mitzählt (Länge -1)
unsafe fn input<'a>(s: *const u16, n: i32) -> Option<(&'a [u16], bool)> {
    if s.is_null() || n < -1 || n == 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return None;
    }
    let len = if n < 0 { (0..).take_while(|&i| *s.add(i) != 0).count() } else { n as usize };
    Some((std::slice::from_raw_parts(s, len), n < 0))
}
/// Ergebnis ablegen; mit Puffergröße 0 nur die nötige Länge melden
unsafe fn output(mut text: Vec<u16>, nul: bool, out: *mut u16, n: i32) -> i32 {
    if nul {
        text.push(0);
    }
    if n == 0 {
        return text.len() as i32;
    }
    if out.is_null() || n < 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    if text.len() > n as usize {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    std::ptr::copy_nonoverlapping(text.as_ptr(), out, text.len());
    text.len() as i32
}
fn utf8(s: &[u16]) -> Option<String> {
    let r = String::from_utf16(s).ok();
    if r.is_none() {
        teb::set_last_error(ERROR_NO_UNICODE_TRANSLATION);
    }
    r
}
fn deny(flags: u32) -> idna::AsciiDenyList {
    if flags & IDN_USE_STD3_ASCII_RULES != 0 {
        idna::AsciiDenyList::STD3
    } else {
        idna::AsciiDenyList::EMPTY
    }
}

unsafe extern "win64" fn IdnToAscii(flags: u32, s: *const u16, n: i32, out: *mut u16, size: i32) -> i32 {
    let Some((text, nul)) = input(s, n) else { return 0 };
    let Some(text) = utf8(text) else { return 0 };
    let r = idna::uts46::Uts46::new().to_ascii(
        text.as_bytes(),
        deny(flags),
        idna::uts46::Hyphens::Allow,
        idna::uts46::DnsLength::VerifyAllowRootDot,
    );
    match r {
        Ok(a) => output(a.encode_utf16().collect(), nul, out, size),
        Err(_) => {
            teb::set_last_error(ERROR_INVALID_NAME);
            0
        }
    }
}
unsafe extern "win64" fn IdnToUnicode(flags: u32, s: *const u16, n: i32, out: *mut u16, size: i32) -> i32 {
    let Some((text, nul)) = input(s, n) else { return 0 };
    let Some(text) = utf8(text) else { return 0 };
    let (u, ok) = idna::uts46::Uts46::new().to_unicode(text.as_bytes(), deny(flags), idna::uts46::Hyphens::Allow);
    if ok.is_err() {
        teb::set_last_error(ERROR_INVALID_NAME);
        return 0;
    }
    output(u.encode_utf16().collect(), nul, out, size)
}

/// NORM_FORM: 1 C, 2 D, 5 KC, 6 KD
fn normalize(form: i32, s: &str) -> Option<String> {
    Some(match form {
        1 => Compose::new_nfc().normalize(s).into_owned(),
        2 => Decompose::new_nfd().normalize(s).into_owned(),
        5 => Compose::new_nfkc().normalize(s).into_owned(),
        6 => Decompose::new_nfkd().normalize(s).into_owned(),
        _ => {
            teb::set_last_error(ERROR_INVALID_PARAMETER);
            return None;
        }
    })
}
unsafe extern "win64" fn NormalizeString(form: i32, s: *const u16, n: i32, out: *mut u16, size: i32) -> i32 {
    let Some((text, nul)) = input(s, n) else { return 0 };
    let Some(r) = utf8(text).and_then(|t| normalize(form, &t)) else { return 0 };
    output(r.encode_utf16().collect(), nul, out, size)
}
unsafe extern "win64" fn IsNormalizedString(form: i32, s: *const u16, n: i32) -> Bool {
    let Some((text, _)) = input(s, n) else { return FALSE };
    let Some(t) = utf8(text) else { return FALSE };
    match normalize(form, &t) {
        Some(r) if r == t => {
            teb::set_last_error(0);
            TRUE
        }
        Some(_) => {
            teb::set_last_error(0); // FALSE ohne Fehler: nicht in Normalform
            FALSE
        }
        None => FALSE,
    }
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![IdnToAscii, IdnToUnicode, NormalizeString, IsNormalizedString]
}
