//! Gebietsschema-Funktionen (NLS) von kernel32 und Groß-/Kleinschreibung von user32.
//!
//! Quelle: Microsoft-Dokumentation zu GetLocaleInfoW, CompareStringW, LCMapStringW,
//! GetDateFormatW, GetCPInfo(Ex), EnumCalendarInfoW, CharUpperW/CharLowerBuffW.
//! Gebietsschemata mit eigenen Daten: Deutsch (Deutschland) und Englisch (USA); alle anderen
//! LCIDs bekommen die englischen Werte (KI-PE-008). Die Codepage ist immer UTF-8 (65001).

#![allow(non_snake_case)]

use super::fs::{put_w, str_w};
use super::kernel32::{Bool, FALSE, TRUE};
use super::zonerule::Zone;
use crate::teb;
use std::cell::Cell;

const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_INVALID_FLAGS: u32 = 1004;

const LOCALE_USER_DEFAULT: u32 = 0x0400;
const LOCALE_SYSTEM_DEFAULT: u32 = 0x0800;
const LOCALE_INVARIANT: u32 = 0x007F;
const LOCALE_NOUSEROVERRIDE: u32 = 0x8000_0000;
const LOCALE_RETURN_NUMBER: u32 = 0x2000_0000;
const LOCALE_USE_CP_ACP: u32 = 0x4000_0000;

thread_local! {
    static THREAD_LOCALE: Cell<u32> = const { Cell::new(0) };
}

/// LCID auflösen: Standardwerte → LCID der Sitzung
fn resolve(lcid: u32) -> u32 {
    match lcid {
        0 | LOCALE_USER_DEFAULT | LOCALE_SYSTEM_DEFAULT => super::sysinfo::lang_id() as u32,
        l => l & 0xFFFF,
    }
}

fn german(lcid: u32) -> bool {
    resolve(lcid) & 0x3FF == 0x07
}

const MONTHS_EN: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const MONTHS_DE: [&str; 12] =
    ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
const DAYS_EN: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const DAYS_DE: [&str; 7] = ["Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag", "Sonntag"];

fn month_abbr(de: bool, i: usize) -> String {
    if de {
        ["Jan", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez"][i].into()
    } else {
        MONTHS_EN[i][..3].into()
    }
}
fn day_abbr(de: bool, i: usize) -> String {
    if de {
        ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"][i].into()
    } else {
        DAYS_EN[i][..3].into()
    }
}

/// Wert eines LCTYPE (ohne Flags) oder None, wenn unbekannt
pub(super) fn locale_value(lcid: u32, t: u32) -> Option<String> {
    let de = german(lcid);
    let id = resolve(lcid);
    let s = |en: &str, d: &str| Some(if de { d } else { en }.to_string());
    match t {
        0x01 => Some(format!("{id:04x}")),                                                   // LOCALE_ILANGUAGE
        0x02 => s("English (United States)", "Deutsch (Deutschland)"),                       // LOCALE_SLANGUAGE
        0x03 => s("ENU", "DEU"),                                                             // LOCALE_SABBREVLANGNAME
        0x04 => s("English", "Deutsch"),                                                     // LOCALE_SNATIVELANGNAME
        0x05 => s("1", "49"),                                                                // LOCALE_ICOUNTRY
        0x06 => s("United States", "Germany"),                                               // LOCALE_SCOUNTRY
        0x07 => s("USA", "DEU"),                                                             // LOCALE_SABBREVCTRYNAME
        0x08 => s("United States", "Deutschland"),                                           // LOCALE_SNATIVECTRYNAME
        0x09 => s("0409", "0407"),                                                           // LOCALE_IDEFAULTLANGUAGE
        0x0A => s("1", "49"),                                                                // LOCALE_IDEFAULTCOUNTRY
        0x0B => Some("65001".into()),                                                        // LOCALE_IDEFAULTCODEPAGE (OEM)
        0x0C => s(",", ";"),                                                                 // LOCALE_SLIST
        0x0D => s("1", "0"),                                                                 // LOCALE_IMEASURE (0 = metrisch)
        0x0E => s(".", ","),                                                                 // LOCALE_SDECIMAL
        0x0F => s(",", "."),                                                                 // LOCALE_STHOUSAND
        0x10 => Some("3;0".into()),                                                          // LOCALE_SGROUPING
        0x11 => Some("2".into()),                                                            // LOCALE_IDIGITS
        0x12 => Some("1".into()),                                                            // LOCALE_ILZERO
        0x13 => Some("0123456789".into()),                                                   // LOCALE_SNATIVEDIGITS
        0x14 => s("$", "€"),                                                                 // LOCALE_SCURRENCY
        0x15 => s("USD", "EUR"),                                                             // LOCALE_SINTLSYMBOL
        0x16 => s(".", ","),                                                                 // LOCALE_SMONDECIMALSEP
        0x17 => s(",", "."),                                                                 // LOCALE_SMONTHOUSANDSEP
        0x18 => Some("3;0".into()),                                                          // LOCALE_SMONGROUPING
        0x19 => Some("2".into()),                                                            // LOCALE_ICURRDIGITS
        0x1A => Some("2".into()),                                                            // LOCALE_IINTLCURRDIGITS
        0x1B => s("0", "3"),                                                                 // LOCALE_ICURRENCY
        0x1C => s("0", "8"),                                                                 // LOCALE_INEGCURR
        0x1D => s("/", "."),                                                                 // LOCALE_SDATE
        0x1E => Some(":".into()),                                                            // LOCALE_STIME
        0x1F => s("M/d/yyyy", "dd.MM.yyyy"),                                                 // LOCALE_SSHORTDATE
        0x20 => s("dddd, MMMM d, yyyy", "dddd, d. MMMM yyyy"),                               // LOCALE_SLONGDATE
        0x21 => s("0", "1"),                                                                 // LOCALE_IDATE
        0x22 => s("0", "1"),                                                                 // LOCALE_ILDATE
        0x23 => s("0", "1"),                                                                 // LOCALE_ITIME (1 = 24 h)
        0x24 => Some("1".into()),                                                            // LOCALE_ICENTURY
        0x25 => s("0", "1"),                                                                 // LOCALE_ITLZERO
        0x26 => s("0", "1"),                                                                 // LOCALE_IDAYLZERO
        0x27 => s("0", "1"),                                                                 // LOCALE_IMONLZERO
        0x28 => s("AM", ""),                                                                 // LOCALE_S1159
        0x29 => s("PM", ""),                                                                 // LOCALE_S2359
        0x2A..=0x30 => Some(if de { DAYS_DE } else { DAYS_EN }[(t - 0x2A) as usize].into()), // SDAYNAME1..7
        0x31..=0x37 => Some(day_abbr(de, (t - 0x31) as usize)),                              // SABBREVDAYNAME1..7
        0x38..=0x43 => Some(if de { MONTHS_DE } else { MONTHS_EN }[(t - 0x38) as usize].into()), // SMONTHNAME1..12
        0x44..=0x4F => Some(month_abbr(de, (t - 0x44) as usize)),                            // SABBREVMONTHNAME1..12
        0x50 => Some(String::new()),                                                         // LOCALE_SPOSITIVESIGN
        0x51 => Some("-".into()),                                                            // LOCALE_SNEGATIVESIGN
        0x52 => Some("3".into()),                                                            // LOCALE_IPOSSIGNPOSN
        0x53 => Some("0".into()),                                                            // LOCALE_INEGSIGNPOSN
        0x54 => s("0", "1"),                                                                 // LOCALE_IPOSSYMPRECEDES
        0x55 => s("0", "1"),                                                                 // LOCALE_IPOSSEPBYSPACE
        0x56 => s("1", "0"),                                                                 // LOCALE_INEGSYMPRECEDES
        0x57 => s("0", "1"),                                                                 // LOCALE_INEGSEPBYSPACE
        0x58 => Some(String::new()),                                                         // LOCALE_FONTSIGNATURE (nicht belegt)
        0x59 => s("en", "de"),                                                               // LOCALE_SISO639LANGNAME
        0x5A => s("US", "DE"),                                                               // LOCALE_SISO3166CTRYNAME
        0x5C => s("en-US", "de-DE"),                                                         // LOCALE_SNAME
        0x1001 => s("English", "German"),                                                    // LOCALE_SENGLANGUAGE
        0x1002 => s("United States", "Germany"),                                             // LOCALE_SENGCOUNTRY
        0x1003 => s("h:mm:ss tt", "HH:mm:ss"),                                               // LOCALE_STIMEFORMAT
        0x1004 => Some("65001".into()),                                                      // LOCALE_IDEFAULTANSICODEPAGE
        0x1005 => s("1", "0"),                                                               // LOCALE_ITIMEMARKPOSN
        0x1006 => s("MMMM yyyy", "MMMM yyyy"),                                               // LOCALE_SYEARMONTH
        0x1009 => Some("1".into()),                                                          // LOCALE_ICALENDARTYPE (gregorianisch)
        0x100B => Some("0".into()),                                                          // LOCALE_IOPTIONALCALENDAR
        0x100C => s("6", "0"),                                                               // LOCALE_IFIRSTDAYOFWEEK (0 = Montag)
        0x100D => s("0", "2"),                                                               // LOCALE_IFIRSTWEEKOFYEAR
        0x1014 => Some("0".into()),                                                          // LOCALE_IDIGITSUBSTITUTION
        0x1007 | 0x1008 => s("US Dollar", "Euro"),                                           // LOCALE_SENGCURRNAME, LOCALE_SNATIVECURRNAME
        0x60..=0x66 => Some(day_abbr(de, (t - 0x60) as usize).chars().take(2).collect()),    // LOCALE_SSHORTESTDAYNAME1..7
        0x6A => Some("∞".into()),                                                            // LOCALE_SPOSINFINITY
        0x6B => Some("-∞".into()),                                                           // LOCALE_SNEGINFINITY
        0x78 => s("MMMM d", "d. MMMM"),                                                      // LOCALE_SMONTHDAY
        _ => None,
    }
}

unsafe extern "win64" fn GetLocaleInfoW(lcid: u32, lctype: u32, buf: *mut u16, cap: i32) -> i32 {
    let t = lctype & !(LOCALE_NOUSEROVERRIDE | LOCALE_RETURN_NUMBER | LOCALE_USE_CP_ACP);
    let Some(v) = locale_value(lcid, t) else {
        teb::set_last_error(ERROR_INVALID_FLAGS);
        return 0;
    };
    if lctype & LOCALE_RETURN_NUMBER != 0 {
        // Zahl als DWORD in den Puffer (Größe in WCHARs: 2)
        let Ok(n) = u32::from_str_radix(&v, if t == 0x01 { 16 } else { 10 }) else {
            teb::set_last_error(ERROR_INVALID_FLAGS);
            return 0;
        };
        if cap == 0 {
            return 2;
        }
        if cap < 2 || buf.is_null() {
            teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
            return 0;
        }
        std::ptr::write_unaligned(buf as *mut u32, n);
        return 2;
    }
    let need = v.encode_utf16().count() as i32 + 1;
    if cap == 0 {
        return need;
    }
    if cap < need || buf.is_null() {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    put_w(&v, buf, cap as u32);
    need
}

unsafe extern "win64" fn GetLocaleInfoA(lcid: u32, lctype: u32, buf: *mut u8, cap: i32) -> i32 {
    let t = lctype & !(LOCALE_NOUSEROVERRIDE | LOCALE_RETURN_NUMBER | LOCALE_USE_CP_ACP);
    let Some(v) = locale_value(lcid, t) else {
        teb::set_last_error(ERROR_INVALID_FLAGS);
        return 0;
    };
    let need = v.len() as i32 + 1;
    if cap == 0 {
        return need;
    }
    if cap < need || buf.is_null() {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    super::fs::put_a(&v, buf, cap as u32);
    need
}

extern "win64" fn IsValidLocale(lcid: u32, _flags: u32) -> Bool {
    // Gültig sind die Sprachen, für die nocta-pe eine LANGID kennt (sysinfo::lang_id)
    let l = resolve(lcid);
    if l == LOCALE_INVARIANT
        || matches!(
            l,
            0x0407
                | 0x0807
                | 0x0C07
                | 0x0409
                | 0x0809
                | 0x040C
                | 0x0C0A
                | 0x0410
                | 0x0413
                | 0x0415
                | 0x0416
                | 0x0816
                | 0x0419
                | 0x041F
                | 0x0411
                | 0x0404
                | 0x0804
        )
    {
        TRUE
    } else {
        FALSE
    }
}

extern "win64" fn GetThreadLocale() -> u32 {
    let l = THREAD_LOCALE.with(|c| c.get());
    if l == 0 {
        super::sysinfo::lang_id() as u32
    } else {
        l
    }
}
extern "win64" fn SetThreadLocale(lcid: u32) -> Bool {
    if IsValidLocale(lcid, 0) == FALSE {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    THREAD_LOCALE.with(|c| c.set(resolve(lcid)));
    TRUE
}

// ---- Codepages ---------------------------------------------------------------------------

fn max_char_size(cp: u32) -> Option<u32> {
    match cp {
        0 | 1 | 2 | 3 | 65001 => Some(4), // CP_ACP/OEMCP/MACCP/THREAD_ACP = UTF-8
        20127 | 1252 | 28591 => Some(1),
        1200 | 1201 => Some(2),
        _ => None,
    }
}

/// Gültig sind die Mehrbyte-Codepages, die nocta-pe umsetzt (UTF-16 zählt laut Doku nicht dazu)
extern "win64" fn IsValidCodePage(cp: u32) -> Bool {
    if matches!(cp, 65001 | 20127 | 1252 | 28591) {
        TRUE
    } else {
        FALSE
    }
}

/// CPINFO {MaxCharSize, DefaultChar[2], LeadByte[12]} – 20 Byte, ohne Zeiger
unsafe extern "win64" fn GetCPInfo(cp: u32, info: *mut u8) -> Bool {
    let Some(m) = max_char_size(cp) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    };
    if info.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    std::ptr::write_bytes(info, 0, 20);
    std::ptr::write_unaligned(info as *mut u32, m);
    *info.add(4) = b'?';
    TRUE
}

/// CPINFOEXW: CPINFO, UnicodeDefaultChar, CodePage, CodePageName[260]
unsafe extern "win64" fn GetCPInfoExW(cp: u32, _flags: u32, info: *mut u8) -> Bool {
    if GetCPInfo(cp, info) == FALSE {
        return FALSE;
    }
    let real = if cp <= 3 { 65001 } else { cp };
    *(info.add(20) as *mut u16) = b'?' as u16;
    std::ptr::write_unaligned(info.add(24) as *mut u32, real);
    let name = match real {
        65001 => "65001 (UTF-8)",
        20127 => "20127 (US-ASCII)",
        1252 => "1252  (ANSI - Latin I)",
        28591 => "28591 (ISO 8859-1 Latin I)",
        1200 => "1200  (Unicode)",
        _ => "1201  (Unicode - Big-Endian)",
    };
    put_w(name, info.add(28) as *mut u16, 260);
    TRUE
}

// ---- Vergleichen und Umwandeln -------------------------------------------------------------

/// UTF-16-Text mit Länge (-1 = bis NUL)
unsafe fn wtext(p: *const u16, n: i32) -> Option<Vec<u16>> {
    if p.is_null() {
        return None;
    }
    let len = if n < 0 { super::wstr_len(p) } else { n as usize };
    Some(std::slice::from_raw_parts(p, len).to_vec())
}

const NORM_IGNORECASE: u32 = 0x1;
const LINGUISTIC_IGNORECASE: u32 = 0x10;
const NORM_IGNORENONSPACE: u32 = 0x2;
const NORM_IGNORESYMBOLS: u32 = 0x4;
const SORT_STRINGSORT: u32 = 0x1000;

fn fold(s: &str, flags: u32) -> String {
    let mut t: String =
        if flags & NORM_IGNORESYMBOLS != 0 { s.chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect() } else { s.into() };
    if flags & (NORM_IGNORECASE | LINGUISTIC_IGNORECASE) != 0 {
        t = t.to_lowercase();
    }
    t
}

/// Zwei Texte wie CompareString ordnen
pub(super) fn compare(a: &str, b: &str, ignore_case: bool) -> std::cmp::Ordering {
    super::sysinfo::lstrcmp_str(a, b, ignore_case).cmp(&0)
}
pub(super) unsafe extern "win64" fn CompareStringW(_lcid: u32, flags: u32, a: *const u16, na: i32, b: *const u16, nb: i32) -> i32 {
    let (Some(a), Some(b)) = (wtext(a, na), wtext(b, nb)) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let _ = (NORM_IGNORENONSPACE, SORT_STRINGSORT); // akzeptiert, Vergleich bleibt ohne Akzentfaltung
    let (a, b) = (String::from_utf16_lossy(&a), String::from_utf16_lossy(&b));
    let ignore = flags & (NORM_IGNORECASE | LINGUISTIC_IGNORECASE) != 0;
    let r = super::sysinfo::lstrcmp_str(&fold(&a, flags & !NORM_IGNORECASE), &fold(&b, flags & !NORM_IGNORECASE), ignore);
    r + 2 // CSTR_LESS_THAN 1, CSTR_EQUAL 2, CSTR_GREATER_THAN 3
}

unsafe extern "win64" fn CompareStringA(lcid: u32, flags: u32, a: *const u8, na: i32, b: *const u8, nb: i32) -> i32 {
    if a.is_null() || b.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let get = |p: *const u8, n: i32| -> Vec<u16> {
        let s = if n < 0 { super::cstr_bytes(p) } else { std::slice::from_raw_parts(p, n as usize) };
        String::from_utf8_lossy(s).encode_utf16().collect()
    };
    let (wa, wb) = (get(a, na), get(b, nb));
    CompareStringW(lcid, flags, wa.as_ptr(), wa.len() as i32, wb.as_ptr(), wb.len() as i32)
}

const LCMAP_LOWERCASE: u32 = 0x100;
const LCMAP_UPPERCASE: u32 = 0x200;

unsafe extern "win64" fn LCMapStringW(_lcid: u32, flags: u32, src: *const u16, n: i32, dst: *mut u16, cap: i32) -> i32 {
    let Some(s) = wtext(src, n) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let mut out: Vec<u16> = if flags & LCMAP_LOWERCASE != 0 {
        s.iter().map(|&c| lower_unit(c)).collect()
    } else if flags & LCMAP_UPPERCASE != 0 {
        s.iter().map(|&c| upper_unit(c)).collect()
    } else if flags & !0x0F00_0000 == 0 || flags & (NORM_IGNORECASE | LINGUISTIC_IGNORECASE) != 0 {
        s.clone()
    } else {
        // LCMAP_SORTKEY, Hiragana/Katakana, Breite usw. sind nicht umgesetzt
        teb::set_last_error(ERROR_INVALID_FLAGS);
        return 0;
    };
    if n < 0 {
        out.push(0);
    }
    if cap == 0 {
        return out.len() as i32;
    }
    if (cap as usize) < out.len() || dst.is_null() {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    std::ptr::copy(out.as_ptr(), dst, out.len());
    out.len() as i32
}

/// Einzelnes UTF-16-Zeichen umwandeln, wenn das Ergebnis wieder ein Zeichen ist (wie Windows:
/// keine Längenänderung, Ersatzzeichen bleiben unverändert)
fn map_unit(c: u16, up: bool) -> u16 {
    let Some(ch) = char::from_u32(c as u32) else { return c };
    let mut it: Vec<char> = if up { ch.to_uppercase().collect() } else { ch.to_lowercase().collect() };
    if it.len() == 1 && (it[0] as u32) < 0x10000 {
        it.pop().unwrap() as u32 as u16
    } else {
        c
    }
}
fn lower_unit(c: u16) -> u16 {
    map_unit(c, false)
}
fn upper_unit(c: u16) -> u16 {
    map_unit(c, true)
}

// user32: CharUpperW/CharLowerW (Zeiger oder einzelnes Zeichen im unteren Wort), *BuffW
unsafe fn char_case_w(p: usize, up: bool) -> usize {
    if p >> 16 == 0 {
        return map_unit(p as u16, up) as usize;
    }
    let s = p as *mut u16;
    let mut i = 0;
    while *s.add(i) != 0 {
        *s.add(i) = map_unit(*s.add(i), up);
        i += 1;
    }
    p
}
unsafe extern "win64" fn CharUpperW(p: usize) -> usize {
    char_case_w(p, true)
}
unsafe extern "win64" fn CharLowerW(p: usize) -> usize {
    char_case_w(p, false)
}
unsafe extern "win64" fn CharUpperBuffW(p: *mut u16, n: u32) -> u32 {
    for i in 0..n as usize {
        *p.add(i) = upper_unit(*p.add(i));
    }
    n
}
unsafe extern "win64" fn CharLowerBuffW(p: *mut u16, n: u32) -> u32 {
    for i in 0..n as usize {
        *p.add(i) = lower_unit(*p.add(i));
    }
    n
}
unsafe fn char_case_a(p: usize, up: bool) -> usize {
    let conv = |b: u8| if up { b.to_ascii_uppercase() } else { b.to_ascii_lowercase() };
    if p >> 16 == 0 {
        return conv(p as u8) as usize;
    }
    let s = p as *mut u8;
    let mut i = 0;
    while *s.add(i) != 0 {
        *s.add(i) = conv(*s.add(i));
        i += 1;
    }
    p
}
unsafe extern "win64" fn CharUpperA(p: usize) -> usize {
    char_case_a(p, true)
}
unsafe extern "win64" fn CharLowerA(p: usize) -> usize {
    char_case_a(p, false)
}

/// CharUpperBuffA/CharLowerBuffA: n Bytes an Ort und Stelle (ASCII-Bereich wie CharUpperA)
unsafe fn char_case_buff_a(p: *mut u8, n: u32, up: bool) -> u32 {
    if p.is_null() {
        return 0;
    }
    // SAFETY: Puffer laut Aufrufer n Bytes lang.
    let b = std::slice::from_raw_parts_mut(p, n as usize);
    for c in b {
        *c = if up { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() };
    }
    n
}
unsafe extern "win64" fn CharUpperBuffA(p: *mut u8, n: u32) -> u32 {
    char_case_buff_a(p, n, true)
}
unsafe extern "win64" fn CharLowerBuffA(p: *mut u8, n: u32) -> u32 {
    char_case_buff_a(p, n, false)
}

// ---- Datum und Uhrzeit ---------------------------------------------------------------------

/// SYSTEMTIME: 8 WORDs (Jahr, Monat, Wochentag, Tag, Stunde, Minute, Sekunde, Millisekunde)
#[derive(Clone, Copy)]
struct SysTime([u16; 8]);

fn local_now() -> SysTime {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: Ausgabestrukturen auf dem Stack
    unsafe {
        libc::clock_gettime(libc::CLOCK_REALTIME, &mut ts);
        libc::localtime_r(&ts.tv_sec, &mut tm);
    }
    SysTime([
        (tm.tm_year + 1900) as u16,
        (tm.tm_mon + 1) as u16,
        tm.tm_wday as u16,
        tm.tm_mday as u16,
        tm.tm_hour as u16,
        tm.tm_min as u16,
        tm.tm_sec as u16,
        (ts.tv_nsec / 1_000_000) as u16,
    ])
}

unsafe extern "win64" fn GetLocalTime(out: *mut u16) {
    let t = local_now();
    std::ptr::copy_nonoverlapping(t.0.as_ptr(), out, 8);
}

/// Wochentag (0 = Sonntag) nach Sakamoto
fn weekday(y: i32, m: i32, d: i32) -> usize {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    ((y + y / 4 - y / 100 + y / 400 + T[(m - 1) as usize] + d).rem_euclid(7)) as usize
}

/// Datumsbild (d, dd, ddd, dddd, M…MMMM, y, yy, yyyy, g/gg, 'Text') anwenden
fn format_date(lcid: u32, pic: &str, t: SysTime) -> Option<String> {
    let de = german(lcid);
    let (y, m, d) = (t.0[0] as i32, t.0[1] as i32, t.0[3] as i32);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let wd = weekday(y, m, d); // 0 = Sonntag
    let wd_mon = (wd + 6) % 7; // 0 = Montag (Tabellen oben)
    let chars: Vec<char> = pic.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            i += 1;
            while i < chars.len() {
                if chars[i] == '\'' {
                    if chars.get(i + 1) == Some(&'\'') {
                        out.push('\'');
                        i += 2;
                        continue;
                    }
                    break;
                }
                out.push(chars[i]);
                i += 1;
            }
            i += 1;
            continue;
        }
        let mut n = 1;
        while i + n < chars.len() && chars[i + n] == c {
            n += 1;
        }
        match c {
            'd' => {
                out += &match n {
                    1 => d.to_string(),
                    2 => format!("{d:02}"),
                    3 => day_abbr(de, wd_mon),
                    _ => (if de { DAYS_DE } else { DAYS_EN })[wd_mon].to_string(),
                }
            }
            'M' => {
                out += &match n {
                    1 => m.to_string(),
                    2 => format!("{m:02}"),
                    3 => month_abbr(de, (m - 1) as usize),
                    _ => (if de { MONTHS_DE } else { MONTHS_EN })[(m - 1) as usize].to_string(),
                }
            }
            'y' => {
                out += &match n {
                    1 => (y % 100).to_string(),
                    2 => format!("{:02}", y % 100),
                    _ => y.to_string(),
                }
            }
            'g' => out += if de { "n. Chr." } else { "A.D." },
            _ => (0..n).for_each(|_| out.push(c)),
        }
        i += n;
    }
    Some(out)
}

const DATE_SHORTDATE: u32 = 1;
const DATE_LONGDATE: u32 = 2;
const DATE_YEARMONTH: u32 = 8;

unsafe extern "win64" fn GetDateFormatW(lcid: u32, flags: u32, st: *const u16, pic: *const u16, buf: *mut u16, cap: i32) -> i32 {
    let t = if st.is_null() {
        local_now()
    } else {
        let mut v = [0u16; 8];
        std::ptr::copy_nonoverlapping(st, v.as_mut_ptr(), 8);
        SysTime(v)
    };
    let picture = match str_w(pic) {
        Some(p) => p,
        None => {
            let ty = if flags & DATE_LONGDATE != 0 {
                0x20
            } else if flags & DATE_YEARMONTH != 0 {
                0x1006
            } else {
                let _ = DATE_SHORTDATE;
                0x1F
            };
            locale_value(lcid, ty).unwrap_or_default()
        }
    };
    let Some(s) = format_date(lcid, &picture, t) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let need = s.encode_utf16().count() as i32 + 1;
    if cap == 0 {
        return need;
    }
    if cap < need || buf.is_null() {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    put_w(&s, buf, cap as u32);
    need
}

/// Angabe zum gregorianischen Kalender (CAL_*); das meiste steht in der Ländereinstellung
fn calendar_value(lcid: u32, cal: u32) -> Option<String> {
    let de = german(lcid);
    let own = |d: &str, e: &str| Some(if de { d } else { e }.to_string());
    let kind = match cal {
        1 => return own("1", "1"),                                         // CAL_ICALINTVALUE
        2 => return own("Gregorianischer Kalender", "Gregorian Calendar"), // CAL_SCALNAME
        3 => return own("0", "0"),                                         // CAL_IYEAROFFSETRANGE: kein Versatz
        4 => return own("n. Chr.", "A.D."),                                // CAL_SERASTRING
        33 | 46 => return own("", ""),                                     // Namen eines 13. Monats
        48 => return own("2049", "2049"),                                  // CAL_ITWODIGITYEARMAX
        5 => 0x1F,                                                         // CAL_SSHORTDATE
        6 => 0x20,                                                         // CAL_SLONGDATE
        7..=13 => 0x2A + cal - 7,                                          // CAL_SDAYNAME1 (Montag) …
        14..=20 => 0x31 + cal - 14,                                        // CAL_SABBREVDAYNAME1 …
        21..=32 => 0x38 + cal - 21,                                        // CAL_SMONTHNAME1 …
        34..=45 => 0x44 + cal - 34,                                        // CAL_SABBREVMONTHNAME1 …
        47 => 0x1006,                                                      // CAL_SYEARMONTH
        49..=55 => 0x60 + cal - 49,                                        // CAL_SSHORTESTDAYNAME1 …
        56 => 0x78,                                                        // CAL_SMONTHDAY
        _ => return None,
    };
    locale_value(lcid, kind)
}
/// GetCalendarInfoEx: hier gibt es nur den gregorianischen Kalender (1)
unsafe extern "win64" fn GetCalendarInfoEx(
    name: *const u16,
    calendar: u32,
    _reserved: *const u16,
    kind: u32,
    buf: *mut u16,
    cap: i32,
    value: *mut u32,
) -> i32 {
    let cal = kind & 0xFFFF;
    let text = match lcid_of(name) {
        Some(lcid) if calendar == 1 && cap >= 0 => calendar_value(lcid, cal),
        _ => None,
    };
    let Some(text) = text else { return bad_locale() };
    // CAL_RETURN_NUMBER gibt es nur für die beiden Zahlen
    if kind & LOCALE_RETURN_NUMBER != 0 {
        let (Ok(n), true, false) = (text.parse(), matches!(cal, 1 | 48), value.is_null()) else { return bad_locale() };
        value.write_unaligned(n);
        return 2;
    }
    let need = text.encode_utf16().count() as i32 + 1;
    if cap == 0 {
        return need;
    }
    if cap < need || buf.is_null() {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    put_w(&text, buf, cap as u32);
    need
}

/// EnumCalendarInfoW: nur der gregorianische Kalender; Rückruf bekommt den Wert als Text
unsafe extern "win64" fn EnumCalendarInfoW(proc_: usize, lcid: u32, calendar: u32, caltype: u32) -> Bool {
    const ENUM_ALL_CALENDARS: u32 = 0xFFFF_FFFF;
    if proc_ == 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    if calendar != 1 && calendar != ENUM_ALL_CALENDARS {
        return TRUE; // andere Kalender gibt es hier nicht: nichts aufzuzählen
    }
    let value = calendar_value(lcid, caltype & 0xFFFF);
    if let Some(v) = value {
        let w: Vec<u16> = v.encode_utf16().chain([0]).collect();
        // Text muss für 32-Bit-Programme unter 2 GiB liegen
        let p = super::heap::malloc(w.len() * 2) as *mut u16;
        std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
        crate::wow::call_app(proc_, &[p as usize]);
        super::heap::free(p as *mut u8);
    }
    TRUE
}

/// CompareStringOrdinal: Vergleich der UTF-16-Werte (mit ignore: nach Großschreibung je Zeichen)
unsafe extern "win64" fn CompareStringOrdinal(a: *const u16, na: i32, b: *const u16, nb: i32, ignore: Bool) -> i32 {
    let (Some(a), Some(b)) = (wtext(a, na), wtext(b, nb)) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let m = |v: Vec<u16>| -> Vec<u16> {
        if ignore != 0 {
            v.into_iter().map(upper_unit).collect()
        } else {
            v
        }
    };
    match m(a).cmp(&m(b)) {
        std::cmp::Ordering::Less => 1,
        std::cmp::Ordering::Equal => 2,
        std::cmp::Ordering::Greater => 3,
    }
}

// ---- Zeitzone ------------------------------------------------------------------------------

/// Versatz zu UTC in Minuten (positiv östlich) und Sommerzeit-Kennung zu einem Zeitpunkt
fn local_info(t: i64) -> (i32, bool, String) {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: Ausgabestruktur auf dem Stack
    unsafe { libc::localtime_r(&t, &mut tm) };
    let name = if tm.tm_zone.is_null() {
        String::new()
    } else {
        // SAFETY: tm_zone zeigt auf einen statischen C-Text der libc
        unsafe { std::ffi::CStr::from_ptr(tm.tm_zone) }.to_string_lossy().into_owned()
    };
    ((tm.tm_gmtoff / 60) as i32, tm.tm_isdst > 0, name)
}

/// Erster Zeitpunkt in (lo, hi], an dem sich die Sommerzeit-Kennung ändert (Minutengenau)
fn transition(mut lo: i64, mut hi: i64) -> i64 {
    let start = local_info(lo).1;
    while hi - lo > 60 {
        let mid = lo + (hi - lo) / 2;
        if local_info(mid).1 == start {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    hi
}

/// Übergang als SYSTEMTIME in Windows-Regelform: Monat, Wochentag, n-tes Vorkommen (5 = letztes),
/// lokale Uhrzeit vor der Umstellung
fn rule_time(t: i64, offset_before: i32) -> [u16; 8] {
    let local = t + offset_before as i64 * 60;
    let days = local.div_euclid(86400);
    let secs = local.rem_euclid(86400);
    // Kalenderdatum aus Tagen seit 1970 (Algorithmus nach H. Hinnant, civil_from_days)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let wd = (days + 4).rem_euclid(7); // 1970-01-01 war Donnerstag
    let mdays = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][(m - 1) as usize] + if m == 2 { 1 } else { 0 };
    let week = if d + 7 > mdays { 5 } else { (d - 1) / 7 + 1 };
    [0, m as u16, wd as u16, week as u16, (secs / 3600) as u16, (secs / 60 % 60) as u16, 0, 0]
}

/// TIME_ZONE_INFORMATION (172 Byte) aus der Linux-Zeitzone des laufenden Jahres
pub(super) unsafe fn fill_tz(out: *mut u8) -> u32 {
    std::ptr::write_bytes(out, 0, 172);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let year_start = now - now.rem_euclid(365 * 86400);
    let (off_now, dst_now, _) = local_info(now);
    // Übergänge im Jahr ab Jahresanfang suchen
    let a = year_start;
    let b = a + 366 * 86400;
    let first = transition(a, b);
    let has_dst = first < b && local_info(first).1 != local_info(a).1;
    let (std_off, dst_off, std_name, dst_name, std_rule, dst_rule) = if has_dst {
        let second = transition(first, b);
        let (o1, d1, n1) = local_info(first);
        let (o0, _, n0) = local_info(a);
        let (to_dst, to_std) = if d1 { (first, second) } else { (second, first) };
        let (std_o, dst_o, sn, dn) = if d1 { (o0, o1, n0, n1) } else { (o1, o0, n1, n0) };
        (std_o, dst_o, sn, dn, rule_time(to_std, dst_o), rule_time(to_dst, std_o))
    } else {
        let (o, _, n) = local_info(now);
        (o, o, n.clone(), n, [0u16; 8], [0u16; 8])
    };
    std::ptr::write_unaligned(out as *mut i32, -std_off); // Bias = UTC − lokal
    put_w(&std_name, out.add(4) as *mut u16, 32);
    std::ptr::copy_nonoverlapping(std_rule.as_ptr() as *const u8, out.add(68), 16);
    std::ptr::write_unaligned(out.add(84) as *mut i32, 0); // StandardBias
    put_w(&dst_name, out.add(88) as *mut u16, 32);
    std::ptr::copy_nonoverlapping(dst_rule.as_ptr() as *const u8, out.add(152), 16);
    std::ptr::write_unaligned(out.add(168) as *mut i32, -(dst_off - std_off)); // DaylightBias
    let _ = off_now;
    if !has_dst {
        0 // TIME_ZONE_ID_UNKNOWN
    } else if dst_now {
        2 // TIME_ZONE_ID_DAYLIGHT
    } else {
        1 // TIME_ZONE_ID_STANDARD
    }
}

/// Regeln für ein bestimmtes Jahr: hier die des laufenden Jahres (Zeitzonenregeln ändern sich selten)
unsafe extern "win64" fn GetTimeZoneInformationForYear(_year: u16, dyn_tz: *const u8, out: *mut u8) -> Bool {
    if !dyn_tz.is_null() || out.is_null() {
        // Fremde Zeitzonen (DYNAMIC_TIME_ZONE_INFORMATION) kennt nocta-pe nicht
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    fill_tz(out);
    TRUE
}

unsafe extern "win64" fn GetTimeZoneInformation(out: *mut u8) -> u32 {
    if out.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return u32::MAX;
    }
    fill_tz(out)
}

// ---- Sprachen der Oberfläche (MUI) ---------------------------------------------------------

const MUI_LANGUAGE_ID: u32 = 0x4;
const MUI_LANGUAGE_NAME: u32 = 0x8;

thread_local! {
    static UI_LANGS: std::cell::RefCell<Option<Vec<u16>>> = const { std::cell::RefCell::new(None) };
}

fn ui_lang() -> u16 {
    super::sysinfo::lang_id()
}

/// Mehrfachtext (durch NUL getrennt, doppelt NUL am Ende) der bevorzugten Sprachen
fn ui_lang_multi(flags: u32) -> (Vec<u16>, u32) {
    let id = ui_lang() as u32;
    let s = if flags & MUI_LANGUAGE_ID != 0 { format!("{id:04X}") } else { locale_value(id, 0x5C).unwrap_or_else(|| "en-US".into()) };
    let mut w: Vec<u16> = s.encode_utf16().collect();
    w.extend([0, 0]);
    (w, 1)
}

unsafe fn put_multi(w: &[u16], count: u32, num: *mut u32, buf: *mut u16, len: *mut u32) -> Bool {
    if len.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    if !num.is_null() {
        *num = count;
    }
    if buf.is_null() || *len == 0 {
        *len = w.len() as u32;
        return TRUE;
    }
    if (*len as usize) < w.len() {
        *len = w.len() as u32;
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return FALSE;
    }
    std::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
    *len = w.len() as u32;
    TRUE
}

unsafe extern "win64" fn GetThreadPreferredUILanguages(flags: u32, num: *mut u32, buf: *mut u16, len: *mut u32) -> Bool {
    let own = UI_LANGS.with(|l| l.borrow().clone());
    let (w, n) = match own {
        Some(w) if flags & MUI_LANGUAGE_ID == 0 => {
            let n = w.split(|&c| c == 0).filter(|s| !s.is_empty()).count() as u32;
            (w, n)
        }
        _ => ui_lang_multi(flags),
    };
    put_multi(&w, n, num, buf, len)
}
unsafe extern "win64" fn GetUserPreferredUILanguages(flags: u32, num: *mut u32, buf: *mut u16, len: *mut u32) -> Bool {
    let (w, n) = ui_lang_multi(flags);
    put_multi(&w, n, num, buf, len)
}
unsafe extern "win64" fn GetSystemPreferredUILanguages(flags: u32, num: *mut u32, buf: *mut u16, len: *mut u32) -> Bool {
    GetUserPreferredUILanguages(flags, num, buf, len)
}
/// Eigene Sprachliste des Threads (nur Namensform; NULL setzt zurück)
unsafe extern "win64" fn SetThreadPreferredUILanguages(flags: u32, langs: *const u16, num: *mut u32) -> Bool {
    let list = if langs.is_null() || flags & MUI_LANGUAGE_NAME == 0 {
        None
    } else {
        let mut v = Vec::new();
        let mut p = langs;
        loop {
            let n = super::wstr_len(p);
            if n == 0 {
                break;
            }
            v.extend_from_slice(std::slice::from_raw_parts(p, n + 1));
            p = p.add(n + 1);
        }
        v.push(0);
        Some(v)
    };
    if !num.is_null() {
        *num = list.as_ref().map_or(0, |v| v.split(|&c| c == 0).filter(|s| !s.is_empty()).count() as u32);
    }
    UI_LANGS.with(|l| *l.borrow_mut() = list);
    TRUE
}
extern "win64" fn GetThreadUILanguage() -> u16 {
    ui_lang()
}
extern "win64" fn SetThreadUILanguage(l: u16) -> u16 {
    if l == 0 {
        ui_lang()
    } else {
        l
    }
}

// ---- Zeitumrechnung (FILETIME ↔ SYSTEMTIME, UTC ↔ Ortszeit) ---------------------------------
//
// FILETIME zählt 100-ns-Schritte seit 1601-01-01 UTC. SYSTEMTIME: Jahr, Monat, Wochentag, Tag,
// Stunde, Minute, Sekunde, Millisekunde (je 16 Bit).

const FT_UNIX_EPOCH: i64 = 11_644_473_600; // Sekunden von 1601 bis 1970

/// Tage seit 1970-01-01 → (Jahr, Monat, Tag) (H. Hinnant, civil_from_days)
pub(super) fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}
/// (Jahr, Monat, Tag) → Tage seit 1970-01-01 (H. Hinnant, days_from_civil)
pub(super) fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub(super) fn ft_to_st(ft: u64) -> Option<[u16; 8]> {
    if ft >> 63 != 0 {
        return None;
    }
    let total_ms = (ft / 10_000) as i64;
    let secs = total_ms.div_euclid(1000) - FT_UNIX_EPOCH;
    let ms = total_ms.rem_euclid(1000);
    let days = secs.div_euclid(86400);
    let sod = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    if y > 30827 {
        return None;
    }
    let wd = (days + 4).rem_euclid(7); // 1970-01-01 war Donnerstag
    Some([y as u16, m as u16, wd as u16, d as u16, (sod / 3600) as u16, (sod / 60 % 60) as u16, (sod % 60) as u16, ms as u16])
}
pub(super) fn st_to_ft(st: &[u16; 8]) -> Option<u64> {
    let [y, m, _, d, h, mi, s, ms] = *st;
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let mdays = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if !(1601..=30827).contains(&y)
        || !(1..=12).contains(&m)
        || d == 0
        || d > mdays[(m - 1) as usize]
        || h > 23
        || mi > 59
        || s > 59
        || ms > 999
    {
        return None;
    }
    let days = days_from_civil(y as i64, m as u32, d as u32);
    let secs = days * 86400 + h as i64 * 3600 + mi as i64 * 60 + s as i64 + FT_UNIX_EPOCH;
    Some(secs as u64 * 10_000_000 + ms as u64 * 10_000)
}

unsafe extern "win64" fn FileTimeToSystemTime(ft: *const u64, st: *mut [u16; 8]) -> i32 {
    match ft_to_st(std::ptr::read_unaligned(ft)) {
        Some(v) => {
            std::ptr::write_unaligned(st, v);
            1
        }
        None => {
            teb::set_last_error(87);
            0
        }
    }
}
unsafe extern "win64" fn SystemTimeToFileTime(st: *const [u16; 8], ft: *mut u64) -> i32 {
    match st_to_ft(&std::ptr::read_unaligned(st)) {
        Some(v) => {
            std::ptr::write_unaligned(ft, v);
            1
        }
        None => {
            teb::set_last_error(87);
            0
        }
    }
}
unsafe extern "win64" fn GetSystemTime(st: *mut [u16; 8]) {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let ft = (d.as_secs() as i64 + FT_UNIX_EPOCH) as u64 * 10_000_000 + d.subsec_nanos() as u64 / 100;
    std::ptr::write_unaligned(st, ft_to_st(ft).unwrap_or_default());
}

/// Abstand Ortszeit − UTC in 100 ns für FileTimeToLocalFileTime. Windows nimmt dafür laut
/// Dokumentation die *aktuelle* Zeitzonen- und Sommerzeiteinstellung, nicht die zum Zeitpunkt.
fn current_bias_ft() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    local_info(now).0 as i64 * 60 * 10_000_000
}
unsafe extern "win64" fn FileTimeToLocalFileTime(ft: *const u64, out: *mut u64) -> i32 {
    let v = std::ptr::read_unaligned(ft) as i64 + current_bias_ft();
    std::ptr::write_unaligned(out, v as u64);
    1
}
unsafe extern "win64" fn LocalFileTimeToFileTime(ft: *const u64, out: *mut u64) -> i32 {
    let v = std::ptr::read_unaligned(ft) as i64 - current_bias_ft();
    std::ptr::write_unaligned(out, v as u64);
    1
}
/// Mit `tz` = NULL gilt die aktuelle Linux-Zeitzone, und zwar wie unter Windows mit der
/// Sommerzeitregel *zum umgerechneten Zeitpunkt*. Eine übergebene TIME_ZONE_INFORMATION rechnet
/// [`Zone`].
unsafe extern "win64" fn SystemTimeToTzSpecificLocalTime(tz: usize, utc: *const [u16; 8], out: *mut [u16; 8]) -> i32 {
    if tz != 0 {
        // SAFETY: laut Dokumentation eine TIME_ZONE_INFORMATION
        let Some(v) = Zone::read(tz as *const u8).to_local(&utc.read_unaligned()) else {
            teb::set_last_error(87);
            return 0;
        };
        out.write_unaligned(v);
        return 1;
    }
    let Some(ft) = st_to_ft(&std::ptr::read_unaligned(utc)) else {
        teb::set_last_error(87);
        return 0;
    };
    let unix = (ft / 10_000_000) as i64 - FT_UNIX_EPOCH;
    let local = ft as i64 + local_info(unix).0 as i64 * 600_000_000;
    match ft_to_st(local as u64) {
        Some(v) => {
            std::ptr::write_unaligned(out, v);
            1
        }
        None => {
            teb::set_last_error(87);
            0
        }
    }
}
unsafe extern "win64" fn TzSpecificLocalTimeToSystemTime(tz: usize, local: *const [u16; 8], out: *mut [u16; 8]) -> i32 {
    if tz != 0 {
        // SAFETY: laut Dokumentation eine TIME_ZONE_INFORMATION
        let Some(v) = Zone::read(tz as *const u8).to_utc(&local.read_unaligned()) else {
            teb::set_last_error(87);
            return 0;
        };
        out.write_unaligned(v);
        return 1;
    }
    let Some(ft) = st_to_ft(&std::ptr::read_unaligned(local)) else {
        teb::set_last_error(87);
        return 0;
    };
    // Versatz am ungefähren UTC-Zeitpunkt bestimmen, dann einmal nachbessern
    let unix_local = (ft / 10_000_000) as i64 - FT_UNIX_EPOCH;
    let mut off = local_info(unix_local).0 as i64 * 60;
    off = local_info(unix_local - off).0 as i64 * 60;
    match ft_to_st((ft as i64 - off * 10_000_000) as u64) {
        Some(v) => {
            std::ptr::write_unaligned(out, v);
            1
        }
        None => {
            teb::set_last_error(87);
            0
        }
    }
}
/// MS-DOS-Datum/Zeit (FAT): Jahr ab 1980, Sekunden in 2-s-Schritten
unsafe extern "win64" fn FileTimeToDosDateTime(ft: *const u64, date: *mut u16, time: *mut u16) -> i32 {
    match ft_to_st(std::ptr::read_unaligned(ft)) {
        Some([y, m, _, d, h, mi, s, _]) if (1980..=2107).contains(&y) => {
            *date = ((y - 1980) << 9) | (m << 5) | d;
            *time = (h << 11) | (mi << 5) | (s / 2);
            1
        }
        _ => {
            teb::set_last_error(87);
            0
        }
    }
}
unsafe extern "win64" fn DosDateTimeToFileTime(date: u16, time: u16, ft: *mut u64) -> i32 {
    let st = [(date >> 9) + 1980, (date >> 5) & 15, 0, date & 31, time >> 11, (time >> 5) & 63, (time & 31) * 2, 0];
    SystemTimeToFileTime(&st, ft)
}

// ---- Gebietsschema-Namen und Ex-Varianten ---------------------------------------------------

/// Bekannte Gebietsschema-Namen ↔ LCID
static LOCALE_NAMES: [(&str, u32); 10] = [
    ("de-DE", 0x0407),
    ("en-US", 0x0409),
    ("en-GB", 0x0809),
    ("de-AT", 0x0C07),
    ("de-CH", 0x0807),
    ("fr-FR", 0x040C),
    ("es-ES", 0x0C0A),
    ("it-IT", 0x0410),
    ("nl-NL", 0x0413),
    ("pl-PL", 0x0415),
];

pub(super) fn locale_names() -> impl Iterator<Item = &'static str> {
    LOCALE_NAMES.iter().map(|(n, _)| *n)
}
/// LCID zu einem Namen: NULL = Benutzerstandard, "" = invariant, "!x-sys-default-locale" = System
unsafe fn lcid_of(name: *const u16) -> Option<u32> {
    let Some(n) = str_w(name) else { return Some(LOCALE_USER_DEFAULT) };
    match n.as_str() {
        "" => Some(LOCALE_INVARIANT),
        "!x-sys-default-locale" => Some(LOCALE_SYSTEM_DEFAULT),
        _ => LOCALE_NAMES.iter().find(|(k, _)| k.eq_ignore_ascii_case(&n) || k[..2].eq_ignore_ascii_case(&n)).map(|(_, l)| *l),
    }
}
fn bad_locale() -> i32 {
    teb::set_last_error(ERROR_INVALID_PARAMETER);
    0
}

unsafe extern "win64" fn LocaleNameToLCID(name: *const u16, _flags: u32) -> u32 {
    lcid_of(name).map(resolve).unwrap_or_else(|| {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        0
    })
}
/// Sprachname zu einer Kennung, z. B. 0x407 → „de-DE“
pub(super) fn locale_of(lcid: u32) -> Option<String> {
    let mut buf = [0u16; 85];
    // SAFETY: Puffer und angegebene Länge stimmen überein
    let n = unsafe { GetLocaleInfoW(lcid, 0x5C, buf.as_mut_ptr(), 85) };
    (n > 1).then(|| String::from_utf16_lossy(&buf[..n as usize - 1]))
}
pub(super) unsafe extern "win64" fn LCIDToLocaleName(lcid: u32, buf: *mut u16, cap: i32, _flags: u32) -> i32 {
    GetLocaleInfoW(lcid, 0x5C, buf, cap)
}
unsafe extern "win64" fn GetUserDefaultLocaleName(buf: *mut u16, cap: i32) -> i32 {
    GetLocaleInfoW(LOCALE_USER_DEFAULT, 0x5C, buf, cap)
}
unsafe extern "win64" fn GetSystemDefaultLocaleName(buf: *mut u16, cap: i32) -> i32 {
    GetLocaleInfoW(LOCALE_SYSTEM_DEFAULT, 0x5C, buf, cap)
}
unsafe extern "win64" fn IsValidLocaleName(name: *const u16) -> Bool {
    (!name.is_null() && lcid_of(name).is_some()) as Bool
}
pub(super) unsafe extern "win64" fn GetLocaleInfoEx(name: *const u16, lctype: u32, buf: *mut u16, cap: i32) -> i32 {
    match lcid_of(name) {
        Some(l) => GetLocaleInfoW(l, lctype, buf, cap),
        None => bad_locale(),
    }
}
/// Auflösen heißt hier: bekannte Namen unverändert, unbekannte mit Region auf die Sprache kürzen
unsafe extern "win64" fn ResolveLocaleName(name: *const u16, buf: *mut u16, cap: i32) -> i32 {
    match lcid_of(name) {
        Some(l) => GetLocaleInfoW(l, 0x5C, buf, cap), // LOCALE_SNAME
        None => bad_locale(),
    }
}
unsafe extern "win64" fn GetDateFormatEx(
    name: *const u16,
    flags: u32,
    st: *const u16,
    pic: *const u16,
    buf: *mut u16,
    cap: i32,
    _cal: usize,
) -> i32 {
    match lcid_of(name) {
        Some(l) => GetDateFormatW(l, flags, st, pic, buf, cap),
        None => bad_locale(),
    }
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn CompareStringEx(
    name: *const u16,
    flags: u32,
    a: *const u16,
    na: i32,
    b: *const u16,
    nb: i32,
    _ver: usize,
    _res: usize,
    _param: isize,
) -> i32 {
    match lcid_of(name) {
        Some(l) => CompareStringW(l, flags, a, na, b, nb),
        None => bad_locale(),
    }
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn LCMapStringEx(
    name: *const u16,
    flags: u32,
    src: *const u16,
    n: i32,
    dst: *mut u16,
    cap: i32,
    _ver: usize,
    _res: usize,
    _param: isize,
) -> i32 {
    match lcid_of(name) {
        Some(l) => LCMapStringW(l, flags, src, n, dst, cap),
        None => bad_locale(),
    }
}
/// A-Fassung: Text ist UTF-8 (ANSI-Codepage von nocta-pe)
unsafe extern "win64" fn LCMapStringA(lcid: u32, flags: u32, src: *const u8, n: i32, dst: *mut u8, cap: i32) -> i32 {
    if src.is_null() {
        return bad_locale();
    }
    let bytes = if n < 0 { super::cstr_bytes(src) } else { std::slice::from_raw_parts(src, n as usize) };
    let w: Vec<u16> = String::from_utf8_lossy(bytes).encode_utf16().collect();
    let mut out = vec![0u16; w.len() + 1];
    let k = LCMapStringW(lcid, flags, w.as_ptr(), w.len() as i32, out.as_mut_ptr(), out.len() as i32);
    if k == 0 {
        return 0;
    }
    let mut a = String::from_utf16_lossy(&out[..k as usize]).into_bytes();
    if n < 0 {
        a.push(0);
    }
    if cap == 0 {
        return a.len() as i32;
    }
    if (cap as usize) < a.len() || dst.is_null() {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    std::ptr::copy_nonoverlapping(a.as_ptr(), dst, a.len());
    a.len() as i32
}

// ---- Uhrzeit formatieren ----------------------------------------------------------------------

const TIME_NOMINUTESORSECONDS: u32 = 1;
const TIME_NOSECONDS: u32 = 2;
const TIME_NOTIMEMARKER: u32 = 4;
const TIME_FORCE24HOURFORMAT: u32 = 8;

/// Zeitbild (h, hh, H, HH, m, mm, s, ss, t, tt, 'Text') anwenden
fn format_time(lcid: u32, pic: &str, t: SysTime, flags: u32) -> Option<String> {
    let (h, m, sec) = (t.0[4] as u32, t.0[5] as u32, t.0[6] as u32);
    if h > 23 || m > 59 || sec > 59 {
        return None;
    }
    let de = german(lcid);
    let chars: Vec<char> = pic.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            i += 1;
            while i < chars.len() && chars[i] != '\'' {
                out.push(chars[i]);
                i += 1;
            }
            i += 1;
            continue;
        }
        let mut n = 1;
        while i + n < chars.len() && chars[i + n] == c {
            n += 1;
        }
        // Weggelassene Teile nehmen das Trennzeichen davor mit (Doku zu TIME_NOSECONDS)
        let skip = match c {
            'm' => flags & TIME_NOMINUTESORSECONDS != 0,
            's' => flags & (TIME_NOSECONDS | TIME_NOMINUTESORSECONDS) != 0,
            't' => flags & (TIME_NOTIMEMARKER | TIME_FORCE24HOURFORMAT) != 0,
            _ => false,
        };
        if skip {
            while out.ends_with([':', '.', ' ']) {
                out.pop();
            }
            i += n;
            continue;
        }
        let h12 = if h % 12 == 0 { 12 } else { h % 12 };
        let force24 = flags & TIME_FORCE24HOURFORMAT != 0;
        match c {
            'h' if !force24 => out += &if n == 1 { h12.to_string() } else { format!("{h12:02}") },
            'h' | 'H' => out += &if n == 1 { h.to_string() } else { format!("{h:02}") },
            'm' => out += &if n == 1 { m.to_string() } else { format!("{m:02}") },
            's' => out += &if n == 1 { sec.to_string() } else { format!("{sec:02}") },
            't' => {
                let mark = if de {
                    ""
                } else if h < 12 {
                    "AM"
                } else {
                    "PM"
                };
                out += if n == 1 { &mark[..mark.len().min(1)] } else { mark };
            }
            _ => (0..n).for_each(|_| out.push(c)),
        }
        i += n;
    }
    Some(out.trim_end().to_string())
}

unsafe fn time_string(lcid: u32, flags: u32, st: *const u16, pic: Option<String>) -> Option<String> {
    let t = if st.is_null() {
        local_now()
    } else {
        let mut v = [0u16; 8];
        std::ptr::copy_nonoverlapping(st, v.as_mut_ptr(), 8);
        SysTime(v)
    };
    let picture = pic.unwrap_or_else(|| locale_value(lcid, 0x1003).unwrap_or_else(|| "HH:mm:ss".into()));
    format_time(lcid, &picture, t, flags)
}
unsafe extern "win64" fn GetTimeFormatW(lcid: u32, flags: u32, st: *const u16, pic: *const u16, buf: *mut u16, cap: i32) -> i32 {
    let Some(s) = time_string(lcid, flags, st, str_w(pic)) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let need = s.encode_utf16().count() as i32 + 1;
    if cap == 0 {
        return need;
    }
    if cap < need || buf.is_null() {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    put_w(&s, buf, cap as u32);
    need
}
unsafe extern "win64" fn GetTimeFormatA(lcid: u32, flags: u32, st: *const u16, pic: *const u8, buf: *mut u8, cap: i32) -> i32 {
    let Some(s) = time_string(lcid, flags, st, super::fs::str_a(pic)) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let need = s.len() as i32 + 1;
    if cap == 0 {
        return need;
    }
    if cap < need || buf.is_null() {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    super::fs::put_a(&s, buf, cap as u32);
    need
}
unsafe extern "win64" fn GetTimeFormatEx(name: *const u16, flags: u32, st: *const u16, pic: *const u16, buf: *mut u16, cap: i32) -> i32 {
    match lcid_of(name) {
        Some(l) => GetTimeFormatW(l, flags, st, pic, buf, cap),
        None => bad_locale(),
    }
}

// ---- Zeichenklassen (GetStringType) ---------------------------------------------------------

const C1_UPPER: u16 = 0x1;
const C1_LOWER: u16 = 0x2;
const C1_DIGIT: u16 = 0x4;
const C1_SPACE: u16 = 0x8;
const C1_PUNCT: u16 = 0x10;
const C1_CNTRL: u16 = 0x20;
const C1_BLANK: u16 = 0x40;
const C1_XDIGIT: u16 = 0x80;
const C1_ALPHA: u16 = 0x100;
const C1_DEFINED: u16 = 0x200;

/// Klassen nach den Unicode-Eigenschaften von Rust (CT_CTYPE1 genau, CTYPE2/3 vereinfacht)
fn char_type(kind: u32, c: char) -> u16 {
    let punct = !c.is_alphanumeric() && !c.is_whitespace() && !c.is_control();
    match kind {
        1 => {
            let mut t = C1_DEFINED;
            for (yes, bit) in [
                (c.is_uppercase(), C1_UPPER),
                (c.is_lowercase(), C1_LOWER),
                (c.is_ascii_digit(), C1_DIGIT),
                (c.is_whitespace(), C1_SPACE),
                (matches!(c, ' ' | '\t' | '\u{A0}' | '\u{3000}'), C1_BLANK),
                (c.is_control(), C1_CNTRL),
                (c.is_ascii_hexdigit(), C1_XDIGIT),
                (c.is_alphabetic(), C1_ALPHA),
                (punct, C1_PUNCT),
            ] {
                if yes {
                    t |= bit;
                }
            }
            t
        }
        // CT_CTYPE2: Leserichtung – L, EN, WS, ON, sonst „nicht zutreffend“
        2 => {
            if c.is_alphabetic() {
                1
            } else if c.is_ascii_digit() {
                3
            } else if c.is_whitespace() {
                0xA
            } else if !c.is_control() {
                0xB
            } else {
                0
            }
        }
        // CT_CTYPE3: nur C3_ALPHA (0x8000) und C3_SYMBOL (0x8)
        4 => {
            if c.is_alphabetic() {
                0x8000
            } else if punct {
                0x8
            } else {
                0
            }
        }
        _ => 0,
    }
}

unsafe extern "win64" fn GetStringTypeW(kind: u32, src: *const u16, n: i32, out: *mut u16) -> Bool {
    if !matches!(kind, 1 | 2 | 4) || src.is_null() || out.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let len = if n < 0 { super::wstr_len(src) + 1 } else { n as usize };
    let units = std::slice::from_raw_parts(src, len);
    // Je UTF-16-Einheit ein Eintrag; Ersatzpaare bekommen die Klasse des ganzen Zeichens
    let mut i = 0;
    while i < len {
        let c = char::decode_utf16(units[i..].iter().copied()).next().and_then(|r| r.ok());
        let w = c.map_or(1, |c| c.len_utf16());
        let t = c.map_or(0, |c| char_type(kind, c));
        for k in 0..w.min(len - i) {
            *out.add(i + k) = t;
        }
        i += w;
    }
    1
}
unsafe extern "win64" fn GetStringTypeExW(_lcid: u32, kind: u32, src: *const u16, n: i32, out: *mut u16) -> Bool {
    GetStringTypeW(kind, src, n, out)
}
/// A-Fassung: je Byte ein Eintrag. Text ist UTF-8; Bytes eines Mehrbytezeichens bekommen
/// die Klasse des ganzen Zeichens.
unsafe extern "win64" fn GetStringTypeExA(_lcid: u32, kind: u32, src: *const u8, n: i32, out: *mut u16) -> Bool {
    if !matches!(kind, 1 | 2 | 4) || src.is_null() || out.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let bytes = if n < 0 { super::cstr_bytes(src) } else { std::slice::from_raw_parts(src, n as usize) };
    let mut i = 0;
    while i < bytes.len() {
        let w = match bytes[i] {
            0xC0..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF7 => 4,
            _ => 1,
        }
        .min(bytes.len() - i);
        let t = std::str::from_utf8(&bytes[i..i + w]).ok().and_then(|s| s.chars().next()).map_or(0, |c| char_type(kind, c));
        for k in 0..w {
            *out.add(i + k) = t;
        }
        i += w;
    }
    if n < 0 {
        *out.add(bytes.len()) = char_type(kind, '\0');
    }
    1
}
unsafe extern "win64" fn GetStringTypeA(lcid: u32, kind: u32, src: *const u8, n: i32, out: *mut u16) -> Bool {
    GetStringTypeExA(lcid, kind, src, n, out)
}

/// Ruft den Rückruf mit jeder bekannten LCID als achtstellige Hexzahl auf
unsafe extern "win64" fn EnumSystemLocalesW(proc_: usize, _flags: u32) -> Bool {
    for (_, l) in &LOCALE_NAMES {
        // Rust-Heap liegt bei 32-Bit-Programmen unter 2 GiB (D-030)
        let s: Vec<u16> = format!("{l:08X}").encode_utf16().chain([0]).collect();
        if crate::wow::call_app(proc_, &[s.as_ptr() as usize]) as u32 == 0 {
            break;
        }
    }
    1
}

pub fn kernel32_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        GetLocaleInfoW,
        GetLocaleInfoA,
        IsValidLocale,
        GetThreadLocale,
        SetThreadLocale,
        GetCPInfo,
        IsValidCodePage,
        GetCPInfoExW,
        CompareStringW,
        CompareStringA,
        LCMapStringW,
        LCMapStringA,
        LCMapStringEx,
        CompareStringEx,
        GetLocaleInfoEx,
        ResolveLocaleName,
        GetDateFormatEx,
        GetTimeFormatW,
        GetTimeFormatA,
        GetTimeFormatEx,
        GetStringTypeW,
        GetStringTypeExW,
        GetStringTypeExA,
        GetStringTypeA,
        EnumSystemLocalesW,
        LocaleNameToLCID,
        LCIDToLocaleName,
        GetUserDefaultLocaleName,
        GetSystemDefaultLocaleName,
        IsValidLocaleName,
        GetLocalTime,
        FileTimeToSystemTime,
        SystemTimeToFileTime,
        GetSystemTime,
        FileTimeToLocalFileTime,
        LocalFileTimeToFileTime,
        SystemTimeToTzSpecificLocalTime,
        TzSpecificLocalTimeToSystemTime,
        FileTimeToDosDateTime,
        DosDateTimeToFileTime,
        GetDateFormatW,
        EnumCalendarInfoW,
        GetCalendarInfoEx,
        GetThreadPreferredUILanguages,
        CompareStringOrdinal,
        GetTimeZoneInformation,
        GetTimeZoneInformationForYear,
        GetUserPreferredUILanguages,
        GetSystemPreferredUILanguages,
        SetThreadPreferredUILanguages,
        GetThreadUILanguage,
        SetThreadUILanguage,
    ]
}

pub fn user32_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![CharUpperW, CharLowerW, CharUpperBuffW, CharLowerBuffW, CharUpperA, CharLowerA, CharUpperBuffA, CharLowerBuffA]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datumsbild() {
        let t = SysTime([2026, 12, 5, 18, 0, 0, 0, 0]);
        assert_eq!(format_date(0x0407, "dddd, d. MMMM yyyy", t).unwrap(), "Freitag, 18. Dezember 2026");
        assert_eq!(format_date(0x0409, "M/d/yy 'um' ddd", t).unwrap(), "12/18/26 um Fri");
    }

    #[test]
    fn zeitzone_regel() {
        // 2026-03-29 01:00 UTC (Umstellung in Mitteleuropa), lokale Zeit vorher UTC+1 → 02:00,
        // letzter Sonntag im März
        let r = rule_time(1_774_746_000, 60);
        assert_eq!(&r[1..6], &[3, 0, 5, 2, 0]);
    }

    #[test]
    fn gross_klein() {
        assert_eq!(upper_unit('ä' as u16), 'Ä' as u16);
        assert_eq!(upper_unit('ß' as u16), 'ß' as u16); // „SS“ wäre länger: bleibt
        assert_eq!(lower_unit('Z' as u16), 'z' as u16);
    }
}
