#![allow(non_snake_case)]
//! Was ein vollständiges Chromium (ChatGPT für Windows) über Electron hinaus aufruft.
//!
//! Chromium lädt viele DLLs verzögert und bricht ab, wenn dabei eine Funktion fehlt. Hier stehen
//! die Funktionen, die echte Antworten geben; die ausdrücklich nicht unterstützten sind in
//! `unsupported.rs`.
//!
//! Quellen: Microsoft-Dokumentation „GetProfileType“, „FindFirstVolumeW“,
//! „GetVolumeNameForVolumeMountPointW“, „GetVolumePathNamesForVolumeNameW“, „FoldStringW“,
//! „GetNumberFormatEx“, „NUMBERFMTW“, „GetCurrencyFormatEx“, „CURRENCYFMTW“, „LOCALE_INEGCURR“,
//! „GetCurrentApplicationUserModelId“, „GetPackagesByPackageFamily“, „GetProcessIdOfThread“,
//! „GetThreadGroupAffinity“, „AllocateLocallyUniqueId“, „DuplicateTokenEx“, „GetUserNameExW“,
//! „SHQueryUserNotificationState“.

use super::fs::{put_w, str_w};
use super::handles::{self, Object};
use super::kernel32::{Bool, FALSE, TRUE};
use crate::{teb, wow};
use std::sync::atomic::{AtomicU64, Ordering};

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_NO_MORE_FILES: u32 = 18;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_INVALID_NAME: u32 = 123;
const ERROR_MORE_DATA: u32 = 234;

fn fail(code: u32) -> Bool {
    teb::set_last_error(code);
    FALSE
}

// ---- Benutzerprofil und Anmeldung ----------------------------------------------------------------

/// Immer ein örtliches Profil (0), nie ein servergespeichertes
unsafe extern "win64" fn GetProfileType(flags: *mut u32) -> Bool {
    if flags.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    flags.write_unaligned(0);
    TRUE
}
/// NameSamCompatible (2): RECHNER\Benutzer; für andere Formen braucht es eine Domäne
unsafe extern "win64" fn GetUserNameExW(format: u32, buf: *mut u16, size: *mut u32) -> u8 {
    if size.is_null() {
        return fail(ERROR_INVALID_PARAMETER) as u8;
    }
    if format != 2 {
        return fail(1332) as u8; // ERROR_NONE_MAPPED
    }
    let s = format!("{}\\{}", super::sysmisc::netbios_name(), super::sysinfo::user_name());
    let cap = if buf.is_null() { 0 } else { *size };
    let n = put_w(&s, buf, cap);
    if n >= cap {
        *size = s.encode_utf16().count() as u32 + 1;
        return fail(ERROR_MORE_DATA) as u8;
    }
    *size = n;
    1
}
/// Eindeutig, solange der Rechner läuft: Startzeit des Prozesses und ein Zähler
unsafe extern "win64" fn AllocateLocallyUniqueId(luid: *mut u64) -> Bool {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if luid.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    if NEXT.load(Ordering::SeqCst) == 0 {
        let _ = NEXT.compare_exchange(0, super::fs::now_filetime(), Ordering::SeqCst, Ordering::SeqCst);
    }
    luid.write_unaligned(NEXT.fetch_add(1, Ordering::SeqCst));
    TRUE
}
/// Es gibt nur ein Token, das des angemeldeten Benutzers; eine Kopie ist ein weiteres Handle darauf
unsafe extern "win64" fn DuplicateTokenEx(h: usize, _access: u32, _attrs: usize, _level: u32, kind: u32, out: *mut u8) -> Bool {
    if out.is_null() || !matches!(kind, 1 | 2) {
        return fail(ERROR_INVALID_PARAMETER);
    }
    wow::put_ptr(out, 0);
    if !super::security::is_token(h) {
        return fail(ERROR_INVALID_HANDLE);
    }
    wow::put_ptr(out, handles::insert(Object::Token));
    TRUE
}
/// Betrifft nur einen Zwischenspeicher für HKEY_CURRENT_USER, den es hier nicht gibt
extern "win64" fn RegDisablePredefinedCache() -> i32 {
    0
}

// ---- Laufwerke unter ihrem Volumenamen -----------------------------------------------------------

/// Kennung eines Laufwerks: fester Teil und der Buchstabe
const VOLUME: &str = "\\\\?\\Volume{4e6f6374-6100-4000-8000-0000000000";

fn volume_name(letter: char) -> String {
    format!("{VOLUME}{:02x}}}\\", letter.to_ascii_uppercase() as u32)
}
/// `\\?\Volume{…}\Rest` → `C:\Rest` (auch für Dateizugriffe, `paths.rs`)
pub(super) fn from_volume(p: &str) -> Option<String> {
    let head = p.get(..VOLUME.len())?;
    if !head.eq_ignore_ascii_case(VOLUME) {
        return None;
    }
    let rest = &p[VOLUME.len()..];
    let letter = u8::from_str_radix(rest.get(..2)?, 16).ok().filter(u8::is_ascii_uppercase)? as char;
    let rest = rest[2..].strip_prefix('}')?;
    Some(format!("{letter}:{rest}"))
}
fn letters() -> impl Iterator<Item = char> {
    ('A'..='Z').filter(|c| super::paths::drive_root(*c).is_some())
}

unsafe extern "win64" fn GetVolumeNameForVolumeMountPointW(point: *const u16, buf: *mut u16, n: u32) -> Bool {
    let Some(p) = str_w(point) else { return fail(ERROR_INVALID_PARAMETER) };
    let p = from_volume(&p).unwrap_or(p);
    let b = p.strip_prefix("\\\\?\\").unwrap_or(&p).as_bytes();
    // Eingehängt wird hier nur an Laufwerksbuchstaben, nie an Ordnern
    if b.len() != 3 || b[1] != b':' || b[2] != b'\\' {
        return fail(if p.ends_with('\\') { 4390 } else { ERROR_INVALID_NAME }); // ERROR_NOT_A_REPARSE_POINT
    }
    let letter = b[0] as char;
    if super::paths::drive_root(letter).is_none() {
        return fail(ERROR_FILE_NOT_FOUND);
    }
    let v = volume_name(letter);
    if (n as usize) <= v.len() {
        return fail(206); // ERROR_FILENAME_EXCED_RANGE
    }
    put_w(&v, buf, n);
    TRUE
}
unsafe extern "win64" fn GetVolumePathNamesForVolumeNameW(name: *const u16, buf: *mut u16, n: u32, need: *mut u32) -> Bool {
    let Some(p) = str_w(name).and_then(|v| from_volume(&v)).filter(|p| p.len() == 3) else { return fail(ERROR_INVALID_NAME) };
    if super::paths::drive_root(p.chars().next().unwrap_or('?')).is_none() {
        return fail(ERROR_FILE_NOT_FOUND);
    }
    if !need.is_null() {
        need.write_unaligned(5);
    }
    if buf.is_null() || n < 5 {
        return fail(ERROR_MORE_DATA);
    }
    put_w(&p, buf, n);
    buf.add(4).write_unaligned(0); // Ende der Liste
    TRUE
}
/// Suchhandles: Kennwert und der nächste Buchstabe
const FIND_BASE: usize = 0x564F_0000;

unsafe fn next_volume(from: char, buf: *mut u16, n: u32) -> Option<char> {
    let c = letters().find(|c| *c >= from)?;
    let v = volume_name(c);
    if n as usize <= v.len() {
        teb::set_last_error(206);
        return None;
    }
    put_w(&v, buf, n);
    Some(c)
}
static FINDS: std::sync::Mutex<Vec<(usize, char)>> = std::sync::Mutex::new(Vec::new());

unsafe extern "win64" fn FindFirstVolumeW(buf: *mut u16, n: u32) -> usize {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    match next_volume('A', buf, n) {
        Some(c) => {
            let h = FIND_BASE + 4 * NEXT.fetch_add(1, Ordering::SeqCst) as usize;
            FINDS.lock().unwrap().push((h, c));
            h
        }
        None => usize::MAX, // INVALID_HANDLE_VALUE
    }
}
unsafe extern "win64" fn FindNextVolumeW(h: usize, buf: *mut u16, n: u32) -> Bool {
    let mut g = FINDS.lock().unwrap();
    let Some(f) = g.iter_mut().find(|f| f.0 == h) else { return fail(ERROR_INVALID_HANDLE) };
    teb::set_last_error(ERROR_NO_MORE_FILES);
    match next_volume((f.1 as u8 + 1) as char, buf, n) {
        Some(c) => {
            f.1 = c;
            TRUE
        }
        None => FALSE,
    }
}
extern "win64" fn FindVolumeClose(h: usize) -> Bool {
    let mut g = FINDS.lock().unwrap();
    let old = g.len();
    g.retain(|f| f.0 != h);
    if g.len() == old {
        return fail(ERROR_INVALID_HANDLE);
    }
    TRUE
}

// ---- Zahlen und Beträge --------------------------------------------------------------------------

/// Schreibweise einer Zahl (NUMBERFMTW bzw. der gemeinsame Teil von CURRENCYFMTW)
struct Format {
    digits: usize,
    leading_zero: bool,
    grouping: u32,
    decimal: String,
    thousand: String,
}
unsafe fn locale(name: *const u16, lctype: u32) -> Option<String> {
    let mut b = [0u16; 32];
    (super::nls::GetLocaleInfoEx(name, lctype, b.as_mut_ptr(), 32) > 0).then(|| str_w(b.as_ptr()).unwrap_or_default())
}
unsafe fn locale_num(name: *const u16, lctype: u32) -> u32 {
    locale(name, lctype).and_then(|v| v.parse().ok()).unwrap_or(0)
}
/// Betrag aufteilen, kaufmännisch runden und gruppieren: (negativ, Text ohne Vorzeichen).
/// Erlaubt sind laut Dokumentation nur Ziffern, ein Punkt und ein Minus am Anfang.
fn number(value: &str, f: &Format) -> Option<(bool, String)> {
    let (neg, v) = value.strip_prefix('-').map_or((false, value), |v| (true, v));
    let (int, frac) = v.split_once('.').unwrap_or((v, ""));
    if (int.is_empty() && frac.is_empty()) || !(int.bytes().chain(frac.bytes())).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut d: Vec<u8> = int.trim_start_matches('0').bytes().chain(frac.bytes().chain(std::iter::repeat(b'0')).take(f.digits)).collect();
    if frac.as_bytes().get(f.digits).is_some_and(|b| *b >= b'5') {
        let mut i = d.len();
        loop {
            if i == 0 {
                d.insert(0, b'1');
                break;
            }
            i -= 1;
            if d[i] == b'9' {
                d[i] = b'0';
            } else {
                d[i] += 1;
                break;
            }
        }
    }
    let neg = neg && d.iter().any(|b| *b != b'0');
    let frac = d.split_off(d.len() - f.digits);
    if d.is_empty() && (f.leading_zero || f.digits == 0) {
        d.push(b'0');
    }
    // Gruppierung 3 → 1.234.567, 32 → 12,34,567; 0 → keine
    let mut sizes: Vec<usize> = f.grouping.to_string().bytes().map(|b| (b - b'0') as usize).collect();
    let once = sizes.len() > 1 && sizes.last() == Some(&0); // „30“: nur einmal trennen
    if once {
        sizes.pop();
    }
    let mut parts: Vec<String> = Vec::new();
    let mut k = 0;
    while sizes[0] != 0 && !(once && k >= sizes.len()) {
        let n = sizes[k.min(sizes.len() - 1)];
        if n == 0 || d.len() <= n {
            break;
        }
        parts.push(String::from_utf8_lossy(&d.split_off(d.len() - n)).into_owned());
        k += 1;
    }
    parts.push(String::from_utf8_lossy(&d).into_owned());
    parts.reverse();
    let mut s = parts.join(&f.thousand);
    if f.digits > 0 {
        s += &f.decimal;
        s += &String::from_utf8_lossy(&frac);
    }
    Some((neg, s))
}
unsafe fn emit(s: &str, buf: *mut u16, cap: i32) -> i32 {
    let n = s.encode_utf16().count() as i32 + 1;
    if cap == 0 {
        return n;
    }
    if buf.is_null() || cap < n {
        return fail(ERROR_INSUFFICIENT_BUFFER);
    }
    put_w(s, buf, cap as u32);
    n
}
/// NUMBERFMTW: NumDigits, LeadingZero, Grouping, lpDecimalSep, lpThousandSep, NegativeOrder;
/// CURRENCYFMTW danach noch PositiveOrder und lpCurrencySymbol
unsafe fn custom(p: *const u8) -> Format {
    let u = |i: usize| (p.add(4 * i) as *const u32).read_unaligned();
    let base = 12usize.next_multiple_of(wow::ptr_size());
    let text = |i: usize| str_w(wow::get_ptr(p.add(base + i * wow::ptr_size())) as *const u16).unwrap_or_default();
    Format { digits: u(0).min(9) as usize, leading_zero: u(1) != 0, grouping: u(2), decimal: text(0), thousand: text(1) }
}
/// Gruppierung aus der Ländereinstellung: „3;0“ → 3, „3;2;0“ → 32, „3“ → 30
unsafe fn grouping(name: *const u16, lctype: u32) -> u32 {
    let g = locale(name, lctype).unwrap_or_default();
    let digits: String = g.split(';').filter(|p| *p != "0").collect();
    digits.parse::<u32>().unwrap_or(0) * if g.ends_with(";0") { 1 } else { 10 }
}

unsafe extern "win64" fn GetNumberFormatEx(
    name: *const u16,
    _flags: u32,
    value: *const u16,
    fmt: *const u8,
    buf: *mut u16,
    cap: i32,
) -> i32 {
    let (f, order) = if fmt.is_null() {
        let f = Format {
            digits: locale_num(name, 0x11) as usize,
            leading_zero: locale_num(name, 0x12) != 0,
            grouping: grouping(name, 0x10),
            decimal: locale(name, 0x0E).unwrap_or_default(),
            thousand: locale(name, 0x0F).unwrap_or_default(),
        };
        (f, 1)
    } else {
        let off = 12usize.next_multiple_of(wow::ptr_size()) + 2 * wow::ptr_size();
        (custom(fmt), (fmt.add(off) as *const u32).read_unaligned())
    };
    let Some((neg, s)) = str_w(value).and_then(|v| number(&v, &f)) else { return fail(ERROR_INVALID_PARAMETER) };
    // LOCALE_INEGNUMBER: (1), -1, - 1, 1-, 1 -
    let s = match (neg, order) {
        (false, _) => s,
        (_, 0) => format!("({s})"),
        (_, 2) => format!("- {s}"),
        (_, 3) => format!("{s}-"),
        (_, 4) => format!("{s} -"),
        _ => format!("-{s}"),
    };
    emit(&s, buf, cap)
}
/// Betrag mit Währungszeichen nach LOCALE_ICURRENCY (positiv) und LOCALE_INEGCURR (negativ)
fn currency(neg: bool, s: &str, c: &str, pos_order: u32, neg_order: u32) -> String {
    if !neg {
        return match pos_order {
            1 => format!("{s}{c}"),
            2 => format!("{c} {s}"),
            3 => format!("{s} {c}"),
            _ => format!("{c}{s}"),
        };
    }
    match neg_order {
        0 => format!("({c}{s})"),
        1 => format!("-{c}{s}"),
        2 => format!("{c}-{s}"),
        3 => format!("{c}{s}-"),
        4 => format!("({s}{c})"),
        5 => format!("-{s}{c}"),
        6 => format!("{s}-{c}"),
        7 => format!("{s}{c}-"),
        9 => format!("-{c} {s}"),
        10 => format!("{s} {c}-"),
        11 => format!("{c} {s}-"),
        12 => format!("{c} -{s}"),
        13 => format!("{s}- {c}"),
        14 => format!("({c} {s})"),
        15 => format!("({s} {c})"),
        _ => format!("-{s} {c}"),
    }
}
unsafe extern "win64" fn GetCurrencyFormatEx(
    name: *const u16,
    _flags: u32,
    value: *const u16,
    fmt: *const u8,
    buf: *mut u16,
    cap: i32,
) -> i32 {
    let (f, pos_order, neg_order, symbol) = if fmt.is_null() {
        let f = Format {
            digits: locale_num(name, 0x19) as usize,
            leading_zero: locale_num(name, 0x12) != 0,
            grouping: grouping(name, 0x18),
            decimal: locale(name, 0x16).unwrap_or_default(),
            thousand: locale(name, 0x17).unwrap_or_default(),
        };
        (f, locale_num(name, 0x1B), locale_num(name, 0x1C), locale(name, 0x14).unwrap_or_default())
    } else {
        let ps = wow::ptr_size();
        let off = 12usize.next_multiple_of(ps) + 2 * ps;
        let u = |o: usize| (fmt.add(o) as *const u32).read_unaligned();
        (custom(fmt), u(off + 4), u(off), str_w(wow::get_ptr(fmt.add(off + 8)) as *const u16).unwrap_or_default())
    };
    let Some((neg, s)) = str_w(value).and_then(|v| number(&v, &f)) else { return fail(ERROR_INVALID_PARAMETER) };
    emit(&currency(neg, &s, &symbol, pos_order, neg_order), buf, cap)
}

/// Name zu einer Sprachkennung, für die älteren Fassungen mit LCID
unsafe fn name_of(lcid: u32) -> Option<[u16; 85]> {
    let mut b = [0u16; 85];
    (super::nls::LCIDToLocaleName(lcid, b.as_mut_ptr(), 85, 0) > 0).then_some(b)
}
unsafe extern "win64" fn GetNumberFormatW(lcid: u32, flags: u32, value: *const u16, fmt: *const u8, buf: *mut u16, cap: i32) -> i32 {
    match name_of(lcid) {
        Some(n) => GetNumberFormatEx(n.as_ptr(), flags, value, fmt, buf, cap),
        None => fail(ERROR_INVALID_PARAMETER),
    }
}
unsafe extern "win64" fn GetCurrencyFormatW(lcid: u32, flags: u32, value: *const u16, fmt: *const u8, buf: *mut u16, cap: i32) -> i32 {
    match name_of(lcid) {
        Some(n) => GetCurrencyFormatEx(n.as_ptr(), flags, value, fmt, buf, cap),
        None => fail(ERROR_INVALID_PARAMETER),
    }
}
/// MAP_FOLDDIGITS (0x80): Ziffern anderer Schriften zu 0–9; MAP_PRECOMPOSED/COMPOSITE,
/// MAP_FOLDCZONE und MAP_EXPAND_LIGATURES brauchen die Unicode-Zerlegung und werden abgelehnt
unsafe extern "win64" fn FoldStringW(flags: u32, src: *const u16, n: i32, dst: *mut u16, cap: i32) -> i32 {
    if src.is_null() || n == 0 || cap < 0 {
        return fail(ERROR_INVALID_PARAMETER);
    }
    if flags != 0x80 {
        eprintln!("nocta-pe: FoldStringW: Umwandlung {flags:#x} wird nicht unterstützt (KI-PE-073)");
        return fail(1004); // ERROR_INVALID_FLAGS
    }
    let n = if n < 0 { (0..).take_while(|&i| *src.add(i) != 0).count() + 1 } else { n as usize };
    if cap == 0 {
        return n as i32;
    }
    if (cap as usize) < n {
        return fail(ERROR_INSUFFICIENT_BUFFER);
    }
    // Anfänge der Zehnerblöcke mit Dezimalziffern in der Basisebene
    const ZERO: [u16; 20] = [
        0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6, 0x0D66, 0x0E50, 0x0ED0, 0x0F20, 0x1040,
        0x17E0, 0x1810, 0x1946, 0xFF10,
    ];
    for i in 0..n {
        let c = *src.add(i);
        let d = ZERO.iter().find(|z| (**z..**z + 10).contains(&c)).map_or(c, |z| c - z + 0x30);
        *dst.add(i) = d;
    }
    n as i32
}

// ---- Pakete aus dem Microsoft Store --------------------------------------------------------------

/// Kein Programm läuft hier als Paket: APPMODEL_ERROR_NO_APPLICATION
extern "win64" fn GetCurrentApplicationUserModelId(_len: usize, _id: usize) -> u32 {
    15703
}
extern "win64" fn GetPackagePathByFullName(_name: usize, _len: usize, _path: usize) -> u32 {
    1168 // ERROR_NOT_FOUND
}
extern "win64" fn GetStagedPackagePathByFullName(_name: usize, _len: usize, _path: usize) -> u32 {
    1168
}
extern "win64" fn GetCurrentPackagePath(_len: usize, _path: usize) -> u32 {
    15700 // APPMODEL_ERROR_NO_PACKAGE
}
extern "win64" fn GetPackageFullName(_process: usize, _len: usize, _name: usize) -> u32 {
    15700
}
unsafe extern "win64" fn FindPackagesByPackageFamily(
    family: usize,
    _filters: u32,
    count: *mut u32,
    names: usize,
    len: *mut u32,
    buf: usize,
    _properties: usize,
) -> u32 {
    GetPackagesByPackageFamily(family, count, names, len, buf)
}
/// Keine Pakete dieser Familie eingerichtet
unsafe extern "win64" fn GetPackagesByPackageFamily(_family: usize, count: *mut u32, _names: usize, len: *mut u32, _buf: usize) -> u32 {
    if count.is_null() || len.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    count.write_unaligned(0);
    len.write_unaligned(0);
    0
}

/// Gibt es diese Funktionsgruppe („api-ms-win-…“)? Gemeint sind Gruppen, die Nocta kennt.
unsafe extern "win64" fn IsApiSetImplemented(name: *const u8) -> Bool {
    let Some(n) = super::fs::str_a(name).map(|n| n.to_ascii_lowercase()) else { return FALSE };
    ((n.starts_with("api-") || n.starts_with("ext-")) && super::builtin_exports(&n).is_some()) as Bool
}

// ---- Threads und Zeit ----------------------------------------------------------------------------

/// Thread-Handles gibt es nur für den eigenen Prozess
extern "win64" fn GetProcessIdOfThread(h: usize) -> u32 {
    if super::sync::GetThreadId(h) == 0 {
        return fail(ERROR_INVALID_HANDLE) as u32;
    }
    // SAFETY: ohne Vorbedingungen
    unsafe { libc::getpid() as u32 }
}
/// GROUP_AFFINITY: Maske und Gruppe 0
unsafe extern "win64" fn GetThreadGroupAffinity(h: usize, out: *mut u8) -> Bool {
    let tid = super::sync::GetThreadId(h);
    if tid == 0 {
        return fail(ERROR_INVALID_HANDLE);
    }
    let mut set: libc::cpu_set_t = std::mem::zeroed();
    if out.is_null() || libc::sched_getaffinity(tid as i32, std::mem::size_of::<libc::cpu_set_t>(), &mut set) != 0 {
        return fail(ERROR_INVALID_PARAMETER);
    }
    let bits = 8 * wow::ptr_size();
    let mask = (0..bits).filter(|&i| libc::CPU_ISSET(i, &set)).fold(0usize, |m, i| m | 1 << i);
    std::ptr::write_bytes(out, 0, wow::ptr_size() + 8);
    wow::put_ptr(out, mask);
    TRUE
}
/// Speicherbarriere für alle Threads des Prozesses (membarrier)
extern "win64" fn FlushProcessWriteBuffers() {
    const GLOBAL: i32 = 1;
    const PRIVATE_EXPEDITED: i32 = 1 << 3;
    const REGISTER: i32 = 1 << 4;
    static READY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // SAFETY: membarrier greift nicht auf Speicher des Programms zu
    unsafe {
        let ready = *READY.get_or_init(|| libc::syscall(libc::SYS_membarrier, REGISTER, 0, 0) == 0);
        libc::syscall(libc::SYS_membarrier, if ready { PRIVATE_EXPEDITED } else { GLOBAL }, 0, 0);
    }
}
/// Alle Laufwerke melden dieselben Angaben (GetVolumeInformationW)
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn GetVolumeInformationByHandleW(
    h: usize,
    name: *mut u16,
    name_len: u32,
    serial: *mut u32,
    max_comp: *mut u32,
    flags: *mut u32,
    fs_name: *mut u16,
    fs_len: u32,
) -> Bool {
    if super::fs::fd_of(h).is_none() {
        return fail(ERROR_INVALID_HANDLE);
    }
    let root: Vec<u16> = "C:\\\0".encode_utf16().collect();
    super::sysmisc::GetVolumeInformationW(root.as_ptr(), name, name_len, serial, max_comp, flags, fs_name, fs_len)
}
/// Läuft auch im Ruhezustand weiter, in 100 ns
unsafe extern "win64" fn QueryInterruptTimePrecise(out: *mut u64) {
    let mut t: libc::timespec = std::mem::zeroed();
    libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut t);
    out.write_unaligned(t.tv_sec as u64 * 10_000_000 + t.tv_nsec as u64 / 100);
}

// ---- Oberfläche ----------------------------------------------------------------------------------

/// QUNS_ACCEPTS_NOTIFICATIONS: Hinweise dürfen erscheinen; „Nicht stören“ regelt Nocta selbst
unsafe extern "win64" fn SHQueryUserNotificationState(out: *mut u32) -> i32 {
    if out.is_null() {
        return 0x8007_0057_u32 as i32;
    }
    out.write_unaligned(5);
    0
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        GetStagedPackagePathByFullName,
        GetCurrentPackagePath,
        GetPackageFullName,
        FindPackagesByPackageFamily,
        IsApiSetImplemented,
        FlushProcessWriteBuffers,
        GetVolumeInformationByHandleW,
        GetVolumeNameForVolumeMountPointW,
        GetVolumePathNamesForVolumeNameW,
        FindFirstVolumeW,
        FindNextVolumeW,
        FindVolumeClose,
        GetNumberFormatEx,
        GetCurrencyFormatEx,
        GetNumberFormatW,
        GetCurrencyFormatW,
        FoldStringW,
        GetCurrentApplicationUserModelId,
        GetPackagePathByFullName,
        GetPackagesByPackageFamily,
        GetProcessIdOfThread,
        GetThreadGroupAffinity,
        QueryInterruptTimePrecise,
    ]
}
pub fn advapi32_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![AllocateLocallyUniqueId, DuplicateTokenEx, RegDisablePredefinedCache]
}
pub fn userenv_exports() -> super::ExportTable {
    vec![("GetProfileType", GetProfileType as *const () as usize)]
}
pub fn secur32_exports() -> super::ExportTable {
    vec![("GetUserNameExW", GetUserNameExW as *const () as usize)]
}
pub fn shell32_exports() -> super::ExportTable {
    vec![("SHQueryUserNotificationState", SHQueryUserNotificationState as *const () as usize)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(digits: usize, grouping: u32) -> Format {
        Format { digits, leading_zero: true, grouping, decimal: ",".into(), thousand: ".".into() }
    }

    #[test]
    fn formats_numbers() {
        let n = |v: &str, d, g| number(v, &f(d, g));
        assert_eq!(n("-1234567.895", 2, 3), Some((true, "1.234.567,90".into())));
        assert_eq!(n("1234567", 0, 32), Some((false, "12.34.567".into())));
        assert_eq!(n("1234567", 0, 30), Some((false, "1234.567".into())));
        assert_eq!(n("999.5", 0, 3), Some((false, "1.000".into())));
        assert_eq!(n("-0.001", 2, 3), Some((false, "0,00".into())));
        assert_eq!(n("1234", 2, 0), Some((false, "1234,00".into())));
        assert_eq!(n("12a", 2, 3), None);
        assert_eq!(n("", 2, 3), None);
        assert_eq!(currency(true, "1,00", "€", 3, 8), "-1,00 €");
        assert_eq!(currency(false, "1.00", "$", 0, 0), "$1.00");
    }

    #[test]
    fn volume_names_lead_back_to_the_drive() {
        let v = volume_name('c');
        assert_eq!(v.len(), 49);
        assert_eq!(from_volume(&v).as_deref(), Some("C:\\"));
        assert_eq!(from_volume(&format!("{}Ordner\\a.txt", v.to_uppercase())).as_deref(), Some("C:\\Ordner\\a.txt"));
        assert_eq!(from_volume("\\\\?\\C:\\a"), None);
        assert_eq!(from_volume("\\\\?\\Volume{4e6f6374-6100-4000-8000-0000000000"), None);
    }
}
