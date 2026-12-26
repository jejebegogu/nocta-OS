#![allow(non_snake_case)]
//! Kalender-, Datums- und Uhrzeitformate aufzählen und Text in Text suchen (kernel32).
//! Quellen: Microsoft-Dokumentation „EnumCalendarInfoExEx“, „EnumDateFormatsExEx“,
//! „EnumTimeFormatsEx“, „FindNLSStringEx“.
//! Es gibt nur den gregorianischen Kalender. Aufgezählt wird zuerst das Format aus den
//! Einstellungen, dann übliche weitere; die Liste ist kürzer als unter Windows.

use super::kernel32::{Bool, FALSE, TRUE};
use super::nls::{calendar_value, fold, lcid_of, locale_value, wtext};
use super::ExportTable;
use crate::teb;
use icu_normalizer::DecomposingNormalizerBorrowed;

const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INVALID_FLAGS: u32 = 1004;
const CAL_GREGORIAN: usize = 1;

fn refuse(code: u32) -> Bool {
    teb::set_last_error(code);
    FALSE
}

/// Ruft `callback` mit jedem Text als erstem Wert und `rest` dahinter, bis er 0 liefert
unsafe fn each(callback: usize, texts: &[String], wide: bool, rest: &[usize]) {
    for text in texts {
        let bytes: Vec<u8> =
            if wide { text.encode_utf16().chain([0]).flat_map(u16::to_ne_bytes).collect() } else { text.bytes().chain([0]).collect() };
        // Der Text muss für 32-Bit-Programme unter 2 GiB liegen
        let p = super::heap::malloc(bytes.len());
        if p.is_null() {
            return;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        let args: Vec<usize> = [p as usize].iter().chain(rest).copied().collect();
        let go_on = crate::wow::call_app(callback, &args) as i32;
        super::heap::free(p);
        if go_on == 0 {
            return;
        }
    }
}

// ---- Kalender --------------------------------------------------------------------------------

unsafe fn calendars(callback: usize, lcid: Option<u32>, calendar: u32, kind: u32, wide: bool, rest: &[usize]) -> Bool {
    const ENUM_ALL_CALENDARS: u32 = 0xFFFF_FFFF;
    let (Some(lcid), true) = (lcid, callback != 0) else { return refuse(ERROR_INVALID_PARAMETER) };
    // Andere Kalender gibt es hier nicht: nichts aufzuzählen
    if calendar == CAL_GREGORIAN as u32 || calendar == ENUM_ALL_CALENDARS {
        let text = calendar_value(lcid, kind & 0xFFFF);
        each(callback, text.as_slice(), wide, rest);
    }
    TRUE
}
unsafe extern "win64" fn EnumCalendarInfoW(callback: usize, lcid: u32, calendar: u32, kind: u32) -> Bool {
    calendars(callback, Some(lcid), calendar, kind, true, &[])
}
unsafe extern "win64" fn EnumCalendarInfoA(callback: usize, lcid: u32, calendar: u32, kind: u32) -> Bool {
    calendars(callback, Some(lcid), calendar, kind, false, &[])
}
unsafe extern "win64" fn EnumCalendarInfoExW(callback: usize, lcid: u32, calendar: u32, kind: u32) -> Bool {
    calendars(callback, Some(lcid), calendar, kind, true, &[CAL_GREGORIAN])
}
unsafe extern "win64" fn EnumCalendarInfoExEx(
    callback: usize,
    name: *const u16,
    calendar: u32,
    _reserved: *const u16,
    kind: u32,
    param: usize,
) -> Bool {
    calendars(callback, lcid_of(name), calendar, kind, true, &[CAL_GREGORIAN, 0, param])
}

// ---- Datum und Uhrzeit -----------------------------------------------------------------------

/// Eingestelltes Format zuerst, die weiteren ohne Doppelte dahinter
fn formats(lcid: u32, setting: u32, english: &[&str], german: &[&str]) -> Vec<String> {
    let more = if super::nls::german(lcid) { german } else { english };
    let mut all: Vec<String> = locale_value(lcid, setting).into_iter().collect();
    for f in more {
        if !all.iter().any(|a| a == f) {
            all.push(f.to_string());
        }
    }
    all
}
fn date_formats(lcid: u32, flags: u32) -> Option<Vec<String>> {
    const DATE_SHORTDATE: u32 = 1;
    const DATE_LONGDATE: u32 = 2;
    const DATE_YEARMONTH: u32 = 8;
    const DATE_MONTHDAY: u32 = 0x10;
    Some(match flags & !0x4000_0000 {
        // LOCALE_USE_CP_ACP ändert nichts
        0 | DATE_SHORTDATE => {
            formats(lcid, 0x1F, &["M/d/yy", "MM/dd/yy", "MM/dd/yyyy", "yyyy-MM-dd"], &["dd.MM.yy", "d.M.yy", "d.M.yyyy", "yyyy-MM-dd"])
        }
        DATE_LONGDATE => formats(lcid, 0x20, &["MMMM d, yyyy", "dddd, d MMMM, yyyy", "d MMMM, yyyy"], &["d. MMMM yyyy", "d. MMM yyyy"]),
        DATE_YEARMONTH => formats(lcid, 0x1006, &[], &[]),
        DATE_MONTHDAY => formats(lcid, 0x78, &[], &[]),
        _ => return None,
    })
}
fn time_formats(lcid: u32, flags: u32) -> Option<Vec<String>> {
    const TIME_NOSECONDS: u32 = 2;
    Some(match flags & !0x4000_0000 {
        0 => formats(lcid, 0x1003, &["hh:mm:ss tt", "H:mm:ss", "HH:mm:ss"], &["H:mm:ss"]),
        TIME_NOSECONDS => formats(lcid, 0x79, &["hh:mm tt", "H:mm", "HH:mm"], &["H:mm"]),
        _ => return None,
    })
}
unsafe extern "win64" fn EnumDateFormatsExEx(callback: usize, name: *const u16, flags: u32, param: usize) -> Bool {
    let (Some(lcid), true) = (lcid_of(name), callback != 0) else { return refuse(ERROR_INVALID_PARAMETER) };
    let Some(list) = date_formats(lcid, flags) else { return refuse(ERROR_INVALID_FLAGS) };
    each(callback, &list, true, &[CAL_GREGORIAN, param]);
    TRUE
}
unsafe extern "win64" fn EnumTimeFormatsEx(callback: usize, name: *const u16, flags: u32, param: usize) -> Bool {
    let (Some(lcid), true) = (lcid_of(name), callback != 0) else { return refuse(ERROR_INVALID_PARAMETER) };
    let Some(list) = time_formats(lcid, flags) else { return refuse(ERROR_INVALID_FLAGS) };
    each(callback, &list, true, &[param]);
    TRUE
}

// ---- Suchen ----------------------------------------------------------------------------------

fn combining(c: char) -> bool {
    matches!(c as u32, 0x300..=0x36F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
}
/// Zerlegt und nach den Flags vereinheitlicht; leer = zählt beim Vergleich nicht
fn key(text: &str, flags: u32) -> String {
    const IGNORE_MARKS: u32 = 0x2 | 0x20; // NORM_IGNORENONSPACE, LINGUISTIC_IGNOREDIACRITIC
    let text = DecomposingNormalizerBorrowed::new_nfd().normalize(text);
    fold(&text, flags).chars().filter(|&c| flags & IGNORE_MARKS == 0 || !combining(c)).collect()
}
/// Alle Fundstellen als (Anfang, Länge) in UTF-16-Einheiten
fn matches_in(source: &[u16], value: &[u16], flags: u32) -> Vec<(usize, usize)> {
    let wanted = key(&String::from_utf16_lossy(value), flags);
    let mut at = 0;
    let units: Vec<(usize, String)> = char::decode_utf16(source.iter().copied())
        .map(|c| {
            let c = c.unwrap_or('\u{FFFD}');
            let start = at;
            at += c.len_utf16();
            (start, key(c.encode_utf8(&mut [0; 4]), flags))
        })
        .collect();
    let end_of = |i: usize| units.get(i).map_or(source.len(), |u| u.0);
    let mut found = Vec::new();
    for first in 0..units.len() {
        let (mut rest, mut i) = (wanted.as_str(), first);
        while let Some((_, k)) = units.get(i).filter(|_| !rest.is_empty()) {
            let Some(r) = rest.strip_prefix(k.as_str()) else { break };
            rest = r;
            i += 1;
        }
        // Folgt noch ein Akzent, gehört er zum letzten Zeichen: überlesen oder kein Treffer
        while units.get(i).is_some_and(|u| u.1.is_empty()) {
            i += 1;
        }
        let split = units.get(i).is_some_and(|u| u.1.starts_with(combining));
        if rest.is_empty() && !split && i > first {
            found.push((units[first].0, end_of(i) - units[first].0));
        }
    }
    found
}
unsafe extern "win64" fn FindNLSStringEx(
    name: *const u16,
    flags: u32,
    source: *const u16,
    source_len: i32,
    value: *const u16,
    value_len: i32,
    found: *mut i32,
    _version: usize,
    _reserved: usize,
    _sort: isize,
) -> i32 {
    const FIND_STARTSWITH: u32 = 0x10_0000;
    const FIND_ENDSWITH: u32 = 0x20_0000;
    const FIND_FROMSTART: u32 = 0x40_0000;
    const FIND_FROMEND: u32 = 0x80_0000;
    let mode = flags & 0xF0_0000;
    if mode.count_ones() > 1 {
        refuse(ERROR_INVALID_FLAGS);
        return -1;
    }
    let bad_len = |n: i32| n == 0 || n < -1;
    let (Some(_), Some(s), Some(v), false) =
        (lcid_of(name), wtext(source, source_len), wtext(value, value_len), bad_len(source_len) || bad_len(value_len))
    else {
        refuse(ERROR_INVALID_PARAMETER);
        return -1;
    };
    let all = matches_in(&s, &v, flags);
    let hit = match mode {
        FIND_STARTSWITH => all.iter().find(|m| m.0 == 0),
        FIND_ENDSWITH => all.iter().find(|m| m.0 + m.1 == s.len()),
        FIND_FROMEND => all.last(),
        _ => {
            let _ = FIND_FROMSTART;
            all.first()
        }
    };
    // Nichts gefunden heißt -1 mit ERROR_SUCCESS
    let Some(&(at, len)) = hit else {
        teb::set_last_error(0);
        return -1;
    };
    if !found.is_null() {
        found.write_unaligned(len as i32);
    }
    at as i32
}

pub(super) fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        EnumCalendarInfoA,
        EnumCalendarInfoW,
        EnumCalendarInfoExW,
        EnumCalendarInfoExEx,
        EnumDateFormatsExEx,
        EnumTimeFormatsEx,
        FindNLSStringEx,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(source: &str, value: &str, flags: u32) -> Vec<(usize, usize)> {
        let w = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        matches_in(&w(source), &w(value), flags)
    }

    #[test]
    fn finds_equivalent_text() {
        assert_eq!(at("abcABC", "abc", 0), [(0, 3)]);
        assert_eq!(at("abcABC", "abc", 1), [(0, 3), (3, 3)]);
        // Zusammengesetztes und zerlegtes Ä sind dasselbe, ein blankes A nicht
        assert_eq!(at("xA\u{308}y", "\u{C4}", 0), [(1, 2)]);
        assert_eq!(at("xA\u{308}y", "A", 0), []);
        assert_eq!(at("xA\u{308}y", "a", 1 | 2), [(1, 2)]);
        assert_eq!(at("\u{1F600}b", "b", 0), [(2, 1)]);
        assert_eq!(at("ab", "abc", 0), []);
    }

    #[test]
    fn setting_comes_first() {
        assert_eq!(date_formats(0x407, 1).unwrap()[0], "dd.MM.yyyy");
        assert_eq!(time_formats(0x409, 0).unwrap()[0], "h:mm:ss tt");
        assert!(date_formats(0x409, 3).is_none());
    }
}
