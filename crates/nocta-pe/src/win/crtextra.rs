#![allow(non_snake_case)]
//! C-Laufzeit, zweiter Teil: was Programme aus Visual Studio außer dem Grundstock (msvcrt.rs,
//! stdio.rs, ucrt.rs) importieren – Zeichenketten samt `_s`-Varianten, Sortieren, Zeit, Umgebung,
//! ausgerichteter Speicher, Gleitkomma-Klassen. Quelle: Microsoft-Doku „C runtime library (CRT)
//! reference“. Gebietsschema ist immer „C“ (Zeichenketten sind UTF-8, KI-PE-003).

use super::msvcrt::set_errno_pub as set_errno;
use super::ExportTable;
use crate::wow;
use std::cell::Cell;
use std::ffi::{c_char, CStr, CString};

const EINVAL: i32 = 22;
const ERANGE: i32 = 34;
const STRUNCATE: i32 = 80;
/// `_TRUNCATE` als Anzahl: kopieren, was passt
const TRUNCATE: usize = usize::MAX;

unsafe fn bytes<'a>(p: *const u8) -> &'a [u8] {
    super::cstr_bytes(p)
}
unsafe fn units<'a>(p: *const u16) -> &'a [u16] {
    if p.is_null() {
        &[]
    } else {
        std::slice::from_raw_parts(p, super::wstr_len(p))
    }
}

/// Zeicheneinheit char oder wchar_t
trait Unit: Copy + PartialEq + Default {}
impl Unit for u8 {}
impl Unit for u16 {}

unsafe fn len_max<T: Unit>(p: *const T, max: usize) -> usize {
    (0..max).find(|&i| *p.add(i) == T::default()).unwrap_or(max)
}

fn invalid() {
    super::ucrt::invalid_parameter();
}

/// `str[n]cpy_s`/`str[n]cat_s`: hängt höchstens `n` Einheiten an den Inhalt ab `at` an.
unsafe fn put_s<T: Unit>(d: *mut T, size: usize, append: bool, s: *const T, n: usize) -> i32 {
    if d.is_null() || size == 0 {
        if n == 0 && d.is_null() && size == 0 {
            return 0;
        }
        set_errno(EINVAL);
        invalid();
        return EINVAL;
    }
    let at = if append { len_max(d, size) } else { 0 };
    if at == size || (s.is_null() && n != 0) {
        *d = T::default();
        set_errno(EINVAL);
        invalid();
        return EINVAL;
    }
    // Ohne Längenangabe (n = MAX-1) und mit _TRUNCATE nie weiter lesen, als Platz ist
    let len = if n == 0 { 0 } else { len_max(s, n.min(size - at)) };
    if at + len < size {
        std::ptr::copy(s, d.add(at), len);
        *d.add(at + len) = T::default();
        return 0;
    }
    if n == TRUNCATE {
        std::ptr::copy(s, d.add(at), size - at - 1);
        *d.add(size - 1) = T::default();
        return STRUNCATE;
    }
    *d = T::default();
    set_errno(ERANGE);
    invalid();
    ERANGE
}
const WHOLE: usize = usize::MAX - 1;

unsafe extern "win64" fn strcpy_s(d: *mut u8, size: usize, s: *const u8) -> i32 {
    put_s(d, size, false, s, WHOLE)
}
unsafe extern "win64" fn strcat_s(d: *mut u8, size: usize, s: *const u8) -> i32 {
    put_s(d, size, true, s, WHOLE)
}
unsafe extern "win64" fn strncpy_s(d: *mut u8, size: usize, s: *const u8, n: usize) -> i32 {
    put_s(d, size, false, s, n)
}
unsafe extern "win64" fn strncat_s(d: *mut u8, size: usize, s: *const u8, n: usize) -> i32 {
    put_s(d, size, true, s, n)
}
unsafe extern "win64" fn wcscpy_s(d: *mut u16, size: usize, s: *const u16) -> i32 {
    put_s(d, size, false, s, WHOLE)
}
unsafe extern "win64" fn wcscat_s(d: *mut u16, size: usize, s: *const u16) -> i32 {
    put_s(d, size, true, s, WHOLE)
}
unsafe extern "win64" fn wcsncpy_s(d: *mut u16, size: usize, s: *const u16, n: usize) -> i32 {
    put_s(d, size, false, s, n)
}
unsafe extern "win64" fn wcsncat_s(d: *mut u16, size: usize, s: *const u16, n: usize) -> i32 {
    put_s(d, size, true, s, n)
}

pub(super) unsafe fn mem_s(d: *mut u8, size: usize, s: *const u8, n: usize) -> i32 {
    if n == 0 {
        return 0;
    }
    if d.is_null() || s.is_null() || size < n {
        let e = if d.is_null() || s.is_null() { EINVAL } else { ERANGE };
        if !d.is_null() {
            std::ptr::write_bytes(d, 0, size);
        }
        set_errno(e);
        invalid();
        return e;
    }
    std::ptr::copy(s, d, n);
    0
}
unsafe extern "win64" fn memcpy_s(d: *mut u8, size: usize, s: *const u8, n: usize) -> i32 {
    mem_s(d, size, s, n)
}
unsafe extern "win64" fn memmove_s(d: *mut u8, size: usize, s: *const u8, n: usize) -> i32 {
    mem_s(d, size, s, n)
}

// ---- Suchen und Vergleichen ------------------------------------------------------------------

unsafe extern "win64" fn strnlen(s: *const u8, n: usize) -> usize {
    len_max(s, n)
}
unsafe extern "win64" fn wcsnlen(s: *const u16, n: usize) -> usize {
    len_max(s, n)
}
unsafe extern "win64" fn strcspn(s: *const u8, set: *const u8) -> usize {
    let (s, set) = (bytes(s), bytes(set));
    s.iter().position(|c| set.contains(c)).unwrap_or(s.len())
}
unsafe extern "win64" fn strspn(s: *const u8, set: *const u8) -> usize {
    let (s, set) = (bytes(s), bytes(set));
    s.iter().position(|c| !set.contains(c)).unwrap_or(s.len())
}
unsafe extern "win64" fn wcscspn(s: *const u16, set: *const u16) -> usize {
    let (s, set) = (units(s), units(set));
    s.iter().position(|c| set.contains(c)).unwrap_or(s.len())
}
unsafe extern "win64" fn wcsspn(s: *const u16, set: *const u16) -> usize {
    let (s, set) = (units(s), units(set));
    s.iter().position(|c| !set.contains(c)).unwrap_or(s.len())
}
unsafe extern "win64" fn strpbrk(s: *const u8, set: *const u8) -> *const u8 {
    let set = bytes(set);
    bytes(s).iter().position(|c| set.contains(c)).map_or(std::ptr::null(), |i| s.add(i))
}
unsafe extern "win64" fn wcspbrk(s: *const u16, set: *const u16) -> *const u16 {
    let set = units(set);
    units(s).iter().position(|c| set.contains(c)).map_or(std::ptr::null(), |i| s.add(i))
}

unsafe fn icmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    for i in 0..n {
        let (x, y) = ((*a.add(i)).to_ascii_lowercase(), (*b.add(i)).to_ascii_lowercase());
        if x != y || x == 0 {
            return x as i32 - y as i32;
        }
    }
    0
}
unsafe extern "win64" fn _stricmp(a: *const u8, b: *const u8) -> i32 {
    icmp(a, b, usize::MAX)
}
unsafe extern "win64" fn _strnicmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    icmp(a, b, n)
}
unsafe extern "win64" fn _memicmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    (0..n).map(|i| (*a.add(i)).to_ascii_lowercase() as i32 - (*b.add(i)).to_ascii_lowercase() as i32).find(|d| *d != 0).unwrap_or(0)
}
// Sortierreihenfolge im Gebietsschema „C“ = Zeichencodes
unsafe extern "win64" fn strcoll(a: *const u8, b: *const u8) -> i32 {
    bytes(a).cmp(bytes(b)) as i32
}
unsafe extern "win64" fn wcscoll(a: *const u16, b: *const u16) -> i32 {
    units(a).cmp(units(b)) as i32
}
unsafe fn xfrm<T: Unit>(d: *mut T, s: &[T], n: usize) -> usize {
    if s.len() < n {
        std::ptr::copy(s.as_ptr(), d, s.len());
        *d.add(s.len()) = T::default();
    }
    s.len()
}
unsafe extern "win64" fn strxfrm(d: *mut u8, s: *const u8, n: usize) -> usize {
    xfrm(d, bytes(s), n)
}
unsafe extern "win64" fn wcsxfrm(d: *mut u16, s: *const u16, n: usize) -> usize {
    xfrm(d, units(s), n)
}

unsafe fn tok<T: Unit>(s: *mut T, set: &[T], next: *mut u8) -> *mut T {
    let mut p = if s.is_null() { wow::get_ptr(next) as *mut T } else { s };
    if p.is_null() {
        return p;
    }
    while *p != T::default() && set.contains(&*p) {
        p = p.add(1);
    }
    if *p == T::default() {
        wow::put_ptr(next, p as usize);
        return std::ptr::null_mut();
    }
    let start = p;
    while *p != T::default() && !set.contains(&*p) {
        p = p.add(1);
    }
    if *p != T::default() {
        *p = T::default();
        p = p.add(1);
    }
    wow::put_ptr(next, p as usize);
    start
}
unsafe extern "win64" fn strtok_s(s: *mut u8, set: *const u8, next: *mut usize) -> *mut u8 {
    tok(s, bytes(set), next as *mut u8)
}
unsafe extern "win64" fn wcstok_s(s: *mut u16, set: *const u16, next: *mut usize) -> *mut u16 {
    tok(s, units(set), next as *mut u8)
}
thread_local! {
    static STRTOK: Cell<usize> = const { Cell::new(0) };
    static RAND: Cell<u32> = const { Cell::new(1) };
}
unsafe extern "win64" fn strtok(s: *mut u8, set: *const u8) -> *mut u8 {
    STRTOK.with(|n| tok(s, bytes(set), n.as_ptr() as *mut u8))
}

unsafe extern "win64" fn _wcsdup(s: *const u16) -> *mut u16 {
    if s.is_null() {
        return std::ptr::null_mut();
    }
    let n = super::wstr_len(s) + 1;
    let p = super::heap::malloc(n * 2) as *mut u16;
    if !p.is_null() {
        std::ptr::copy_nonoverlapping(s, p, n);
    }
    p
}
unsafe extern "win64" fn _strlwr(s: *mut u8) -> *mut u8 {
    std::slice::from_raw_parts_mut(s, bytes(s).len()).make_ascii_lowercase();
    s
}
unsafe extern "win64" fn _strupr(s: *mut u8) -> *mut u8 {
    std::slice::from_raw_parts_mut(s, bytes(s).len()).make_ascii_uppercase();
    s
}
unsafe fn map_wide(s: *mut u16, f: fn(u16) -> u16) -> *mut u16 {
    for i in 0..super::wstr_len(s) {
        *s.add(i) = f(*s.add(i));
    }
    s
}
unsafe extern "win64" fn _wcslwr(s: *mut u16) -> *mut u16 {
    map_wide(s, |c| super::crtmath::towlower(c))
}
unsafe extern "win64" fn _wcsupr(s: *mut u16) -> *mut u16 {
    map_wide(s, |c| super::crtmath::towupper(c))
}

/// Zeichenklassen-Bits aus <ctype.h>
pub(super) fn wide_class(c: u16) -> u32 {
    let Some(ch) = char::from_u32(c as u32) else { return 0 };
    let mut m = 0;
    let mut set = |on: bool, bit: u32| m |= if on { bit } else { 0 };
    set(ch.is_uppercase(), 0x01);
    set(ch.is_lowercase(), 0x02);
    set(ch.is_ascii_digit(), 0x04);
    set(ch.is_whitespace(), 0x08);
    set(ch.is_ascii_punctuation() || (c >= 0xA1 && !ch.is_alphanumeric() && !ch.is_control() && !ch.is_whitespace()), 0x10);
    set(ch.is_control(), 0x20);
    set(c == b' ' as u16 || c == 0xA0, 0x40);
    set(ch.is_ascii_hexdigit(), 0x80);
    set(ch.is_alphabetic(), 0x100);
    m
}
extern "win64" fn iswctype(c: u16, mask: u16) -> i32 {
    (wide_class(c) & mask as u32) as i32
}
extern "win64" fn iswalnum(c: u16) -> i32 {
    (wide_class(c) & 0x107) as i32
}
extern "win64" fn iswupper(c: u16) -> i32 {
    (wide_class(c) & 1) as i32
}
extern "win64" fn iswlower(c: u16) -> i32 {
    (wide_class(c) & 2) as i32
}
extern "win64" fn iswpunct(c: u16) -> i32 {
    (wide_class(c) & 0x10) as i32
}
extern "win64" fn iswprint(c: u16) -> i32 {
    (wide_class(c) & 0x157) as i32
}
extern "win64" fn iswxdigit(c: u16) -> i32 {
    (wide_class(c) & 0x80) as i32
}
extern "win64" fn iswcntrl(c: u16) -> i32 {
    (wide_class(c) & 0x20) as i32
}

// ---- Umwandlung zwischen char und wchar_t ----------------------------------------------------

/// UTF-16 → UTF-8. `d` NULL: nur die Länge. Ohne Platz für das Nullzeichen bleibt es weg.
unsafe extern "win64" fn wcstombs(d: *mut u8, s: *const u16, n: usize) -> usize {
    let t = String::from_utf16_lossy(units(s));
    if d.is_null() {
        return t.len();
    }
    // Nur ganze Zeichen schreiben
    let fit = t.char_indices().map(|(i, c)| i + c.len_utf8()).take_while(|e| *e <= n).last().unwrap_or(0);
    std::ptr::copy_nonoverlapping(t.as_ptr(), d, fit);
    if fit == t.len() && fit < n {
        *d.add(fit) = 0;
    }
    fit
}
unsafe extern "win64" fn mbstowcs(d: *mut u16, s: *const u8, n: usize) -> usize {
    let Ok(t) = std::str::from_utf8(bytes(s)) else {
        set_errno(libc::EILSEQ);
        return usize::MAX;
    };
    let w: Vec<u16> = t.encode_utf16().collect();
    if d.is_null() {
        return w.len();
    }
    let k = w.len().min(n);
    std::ptr::copy_nonoverlapping(w.as_ptr(), d, k);
    if k < n {
        *d.add(k) = 0;
    }
    k
}
unsafe extern "win64" fn wcstombs_s(out: *mut usize, d: *mut u8, size: usize, s: *const u16, n: usize) -> i32 {
    let t = String::from_utf16_lossy(units(s));
    let need = t.len().min(if n == TRUNCATE { size.saturating_sub(1).max(if d.is_null() { usize::MAX } else { 0 }) } else { n });
    if !out.is_null() {
        wow::put_ptr(out as *mut u8, need + 1);
    }
    if d.is_null() {
        return 0;
    }
    if need >= size {
        if size > 0 {
            *d = 0;
        }
        set_errno(ERANGE);
        return ERANGE;
    }
    std::ptr::copy_nonoverlapping(t.as_ptr(), d, need);
    *d.add(need) = 0;
    if need < t.len() && n == TRUNCATE {
        STRUNCATE
    } else {
        0
    }
}
unsafe extern "win64" fn mbstowcs_s(out: *mut usize, d: *mut u16, size: usize, s: *const u8, n: usize) -> i32 {
    let w: Vec<u16> = String::from_utf8_lossy(bytes(s)).encode_utf16().collect();
    let need = if d.is_null() {
        w.len()
    } else if n == TRUNCATE {
        w.len().min(size.saturating_sub(1))
    } else {
        w.len().min(n)
    };
    if !out.is_null() {
        wow::put_ptr(out as *mut u8, need + 1);
    }
    if d.is_null() {
        return 0;
    }
    if need >= size {
        if size > 0 {
            *d = 0;
        }
        set_errno(ERANGE);
        return ERANGE;
    }
    std::ptr::copy_nonoverlapping(w.as_ptr(), d, need);
    *d.add(need) = 0;
    if need < w.len() && n == TRUNCATE {
        STRUNCATE
    } else {
        0
    }
}
/// Ein UTF-8-Zeichen lesen: (Länge, Zeichen); `Err(true)` = unvollständig, `Err(false)` = ungültig
unsafe fn one_char(s: *const u8, n: usize) -> Result<(usize, char), bool> {
    let len = match *s {
        0..=0x7F => 1,
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => return Err(false),
    };
    if n < len {
        return Err(true);
    }
    std::str::from_utf8(std::slice::from_raw_parts(s, len)).map(|t| (len, t.chars().next().unwrap_or('\0'))).map_err(|_| false)
}
unsafe extern "win64" fn mbtowc(d: *mut u16, s: *const u8, n: usize) -> i32 {
    if s.is_null() || n == 0 {
        return 0;
    }
    match one_char(s, n) {
        Ok((len, c)) => {
            if !d.is_null() {
                *d = if (c as u32) < 0x10000 { c as u16 } else { 0xFFFD };
            }
            if c == '\0' {
                0
            } else {
                len as i32
            }
        }
        Err(_) => {
            set_errno(libc::EILSEQ);
            -1
        }
    }
}
unsafe extern "win64" fn mbrtowc(d: *mut u16, s: *const u8, n: usize, _state: usize) -> usize {
    if s.is_null() {
        return 0;
    }
    if n == 0 {
        return usize::MAX - 1;
    }
    match one_char(s, n) {
        Err(true) => usize::MAX - 1,
        _ => mbtowc(d, s, n) as isize as usize,
    }
}
unsafe extern "win64" fn wctomb(d: *mut u8, c: u16) -> i32 {
    if d.is_null() {
        return 0;
    }
    let Some(ch) = char::from_u32(c as u32) else {
        set_errno(libc::EILSEQ);
        return -1;
    };
    ch.encode_utf8(std::slice::from_raw_parts_mut(d, ch.len_utf8())).len() as i32
}
unsafe extern "win64" fn wcrtomb(d: *mut u8, c: u16, _state: usize) -> usize {
    if d.is_null() {
        return 1;
    }
    wctomb(d, c) as isize as usize
}
extern "win64" fn btowc(c: i32) -> u16 {
    if (0..0x80).contains(&c) {
        c as u16
    } else {
        0xFFFF
    }
}

unsafe fn wide_number(s: *const u16, end: *mut usize, f: impl FnOnce(*const c_char, *mut *mut c_char)) {
    // Zahlen bestehen nur aus ASCII: 1 Einheit = 1 Byte, damit stimmt auch das Ende
    let mut b: Vec<u8> = units(s).iter().take_while(|c| **c < 0x80).map(|c| *c as u8).collect();
    b.push(0);
    let start = b.as_ptr() as *const c_char;
    let mut e = start as *mut c_char;
    f(start, &mut e);
    if !end.is_null() {
        wow::put_ptr(end as *mut u8, s.add(e as usize - start as usize) as usize);
    }
}
fn clamp32(v: i64) -> i32 {
    if v < i32::MIN as i64 || v > i32::MAX as i64 {
        set_errno(ERANGE);
    }
    v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}
unsafe extern "win64" fn wcstol(s: *const u16, end: *mut usize, base: i32) -> i32 {
    let mut r = 0;
    wide_number(s, end, |p, e| r = libc::strtoll(p, e, base));
    clamp32(r)
}
unsafe extern "win64" fn wcstoul(s: *const u16, end: *mut usize, base: i32) -> u32 {
    let mut r = 0;
    wide_number(s, end, |p, e| r = libc::strtoll(p, e, base));
    if r > u32::MAX as i64 || r < -(u32::MAX as i64) {
        set_errno(ERANGE);
        return u32::MAX;
    }
    r as u32
}
unsafe extern "win64" fn wcstoll(s: *const u16, end: *mut usize, base: i32) -> i64 {
    let mut r = 0;
    wide_number(s, end, |p, e| r = libc::strtoll(p, e, base));
    r
}
unsafe extern "win64" fn wcstoull(s: *const u16, end: *mut usize, base: i32) -> u64 {
    let mut r = 0;
    wide_number(s, end, |p, e| r = libc::strtoull(p, e, base));
    r
}
pub(super) unsafe extern "win64" fn wcstod(s: *const u16, end: *mut usize) -> f64 {
    let mut r = 0.0;
    wide_number(s, end, |p, e| r = libc::strtod(p, e));
    r
}
unsafe extern "win64" fn wcstof(s: *const u16, end: *mut usize) -> f32 {
    let mut r = 0.0;
    wide_number(s, end, |p, e| r = libc::strtof(p, e));
    r
}
unsafe extern "win64" fn _wtoi(s: *const u16) -> i32 {
    wcstoll(s, std::ptr::null_mut(), 10) as i32
}
/// long ist unter Windows 32 Bit breit
unsafe extern "win64" fn _wtol(s: *const u16) -> i32 {
    _wtoi(s)
}
unsafe extern "win64" fn _wtoi64(s: *const u16) -> i64 {
    wcstoll(s, std::ptr::null_mut(), 10)
}
unsafe extern "win64" fn _wtof(s: *const u16) -> f64 {
    wcstod(s, std::ptr::null_mut())
}

fn digits(neg: bool, mut v: u64, radix: u64) -> Vec<u8> {
    let mut b = Vec::new();
    loop {
        b.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(v % radix) as usize]);
        v /= radix;
        if v == 0 {
            break;
        }
    }
    if neg {
        b.push(b'-');
    }
    b.reverse();
    b
}
unsafe fn num_s<T: Unit + From<u8>>(neg: bool, v: u64, d: *mut T, size: usize, radix: i32) -> i32 {
    if d.is_null() || size == 0 || !(2..=36).contains(&radix) {
        set_errno(EINVAL);
        invalid();
        return EINVAL;
    }
    let t: Vec<T> = digits(neg, v, radix as u64).into_iter().chain([0]).map(T::from).collect();
    if t.len() > size {
        *d = T::default();
        set_errno(ERANGE);
        invalid();
        return ERANGE;
    }
    std::ptr::copy_nonoverlapping(t.as_ptr(), d, t.len());
    0
}
/// Nur zur Basis 10 bekommt eine negative Zahl ein Vorzeichen, sonst gilt ihr Bitmuster
fn signed32(v: i32, radix: i32) -> (bool, u64) {
    if radix == 10 {
        (v < 0, v.unsigned_abs() as u64)
    } else {
        (false, v as u32 as u64)
    }
}
fn signed64(v: i64, radix: i32) -> (bool, u64) {
    if radix == 10 {
        (v < 0, v.unsigned_abs())
    } else {
        (false, v as u64)
    }
}
unsafe extern "win64" fn _itoa_s(v: i32, d: *mut u8, size: usize, radix: i32) -> i32 {
    let (n, u) = signed32(v, radix);
    num_s(n, u, d, size, radix)
}
unsafe extern "win64" fn _itow_s(v: i32, d: *mut u16, size: usize, radix: i32) -> i32 {
    let (n, u) = signed32(v, radix);
    num_s(n, u, d, size, radix)
}
unsafe extern "win64" fn _i64toa_s(v: i64, d: *mut u8, size: usize, radix: i32) -> i32 {
    let (n, u) = signed64(v, radix);
    num_s(n, u, d, size, radix)
}
unsafe extern "win64" fn _i64tow_s(v: i64, d: *mut u16, size: usize, radix: i32) -> i32 {
    let (n, u) = signed64(v, radix);
    num_s(n, u, d, size, radix)
}
unsafe extern "win64" fn _ui64toa_s(v: u64, d: *mut u8, size: usize, radix: i32) -> i32 {
    num_s(false, v, d, size, radix)
}
unsafe extern "win64" fn _ui64tow_s(v: u64, d: *mut u16, size: usize, radix: i32) -> i32 {
    num_s(false, v, d, size, radix)
}
unsafe extern "win64" fn _ultoa_s(v: u32, d: *mut u8, size: usize, radix: i32) -> i32 {
    num_s(false, v as u64, d, size, radix)
}
unsafe extern "win64" fn _ultow_s(v: u32, d: *mut u16, size: usize, radix: i32) -> i32 {
    num_s(false, v as u64, d, size, radix)
}

// ---- Sortieren, Suchen, Zufall ------------------------------------------------------------------

/// Heapsort: braucht keinen Zusatzspeicher und kommt mit widersprüchlichen Vergleichen klar
unsafe fn sort(base: *mut u8, n: usize, size: usize, cmp: &dyn Fn(*const u8, *const u8) -> i32) {
    let at = |i: usize| base.add(i * size);
    let sift = |mut root: usize, end: usize| loop {
        let mut child = 2 * root + 1;
        if child >= end {
            break;
        }
        if child + 1 < end && cmp(at(child), at(child + 1)) < 0 {
            child += 1;
        }
        if cmp(at(root), at(child)) >= 0 {
            break;
        }
        std::ptr::swap_nonoverlapping(at(root), at(child), size);
        root = child;
    };
    if n < 2 || size == 0 {
        return;
    }
    for i in (0..n / 2).rev() {
        sift(i, n);
    }
    for end in (1..n).rev() {
        std::ptr::swap_nonoverlapping(at(0), at(end), size);
        sift(0, end);
    }
}
unsafe extern "win64" fn qsort(base: *mut u8, n: usize, size: usize, cmp: usize) {
    sort(base, n, size, &|a, b| wow::call_app(cmp, &[a as usize, b as usize]) as i32)
}
unsafe extern "win64" fn qsort_s(base: *mut u8, n: usize, size: usize, cmp: usize, ctx: usize) {
    sort(base, n, size, &|a, b| wow::call_app(cmp, &[ctx, a as usize, b as usize]) as i32)
}
unsafe extern "win64" fn bsearch(key: *const u8, base: *const u8, n: usize, size: usize, cmp: usize) -> *const u8 {
    let (mut lo, mut hi) = (0, n);
    while lo < hi {
        let mid = (lo + hi) / 2;
        let p = base.add(mid * size);
        match wow::call_app(cmp, &[key as usize, p as usize]) as i32 {
            0 => return p,
            r if r < 0 => hi = mid,
            _ => lo = mid + 1,
        }
    }
    std::ptr::null()
}
/// Je Thread ein eigener Zustand; Werte 0..=RAND_MAX (0x7FFF)
extern "win64" fn rand() -> i32 {
    RAND.with(|r| {
        let v = r.get().wrapping_mul(214_013).wrapping_add(2_531_011);
        r.set(v);
        (v >> 16 & 0x7FFF) as i32
    })
}
extern "win64" fn srand(seed: u32) {
    RAND.with(|r| r.set(seed))
}
unsafe extern "win64" fn rand_s(out: *mut u32) -> i32 {
    if out.is_null() || libc::getrandom(out as *mut _, 4, 0) != 4 {
        return EINVAL;
    }
    0
}

// ---- Speicher --------------------------------------------------------------------------------

/// Vor dem ausgerichteten Block steht der Zeiger auf den eigentlichen Block
unsafe extern "win64" fn _aligned_malloc(size: usize, align: usize) -> *mut u8 {
    if !align.is_power_of_two() {
        set_errno(EINVAL);
        return std::ptr::null_mut();
    }
    let align = align.max(16);
    let Some(total) = size.checked_add(align + 8) else {
        set_errno(12);
        return std::ptr::null_mut();
    };
    let raw = super::heap::malloc(total) as usize;
    if raw == 0 {
        set_errno(12);
        return std::ptr::null_mut();
    }
    let p = (raw + 8 + align - 1) & !(align - 1);
    *(p as *mut usize).sub(1) = raw;
    p as *mut u8
}
unsafe extern "win64" fn _aligned_free(p: *mut u8) {
    if !p.is_null() {
        super::heap::free(*(p as *mut usize).sub(1) as *mut u8);
    }
}
unsafe extern "win64" fn _aligned_msize(p: *mut u8, _align: usize, _offset: usize) -> usize {
    let raw = *(p as *mut usize).sub(1);
    super::heap::size(raw as *mut u8) - (p as usize - raw)
}
unsafe extern "win64" fn _aligned_realloc(p: *mut u8, size: usize, align: usize) -> *mut u8 {
    if p.is_null() {
        return _aligned_malloc(size, align);
    }
    if size == 0 {
        _aligned_free(p);
        return std::ptr::null_mut();
    }
    let n = _aligned_malloc(size, align);
    if !n.is_null() {
        std::ptr::copy_nonoverlapping(p, n, size.min(_aligned_msize(p, align, 0)));
        _aligned_free(p);
    }
    n
}
unsafe extern "win64" fn _msize(p: *mut u8) -> usize {
    super::heap::size(p)
}
unsafe extern "win64" fn _recalloc(p: *mut u8, n: usize, size: usize) -> *mut u8 {
    let Some(total) = n.checked_mul(size) else { return std::ptr::null_mut() };
    let old = if p.is_null() { 0 } else { super::heap::size(p) };
    let r = super::heap::realloc(p, total);
    if !r.is_null() && total > old {
        std::ptr::write_bytes(r.add(old), 0, total - old);
    }
    r
}
/// new-Handler gibt es nicht: 0 = Speicheranforderung schlägt fehl (operator new wirft bad_alloc)
/// Behandlung bei Speichermangel; `_callnewh` ruft sie nicht auf, weil malloc hier nie wegen
/// eines vollen Heaps scheitert, sondern höchstens am ganzen Adressraum
extern "win64" fn _set_new_handler(f: usize) -> usize {
    static H: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    H.swap(f, std::sync::atomic::Ordering::SeqCst)
}
/// Der Heap, aus dem malloc schöpft; es ist der des Prozesses
extern "win64" fn _get_heap_handle() -> usize {
    super::kernel32::PROCESS_HEAP
}
extern "win64" fn _callnewh(_size: usize) -> i32 {
    0
}

// ---- Laufzeitfehler und Prozess -----------------------------------------------------------------

unsafe extern "win64" fn _invoke_watson(_expr: usize, _func: usize, _file: usize, _line: u32, _reserved: usize) -> ! {
    super::stdio::flush_all();
    eprintln!("nocta-pe: Programm meldet einen ungültigen Parameter (_invoke_watson) und wird beendet");
    super::process::note_exit_code(0xC000_0417u32 as i32);
    libc::_exit(0xC000_0417u32 as i32)
}
fn assert_failed(expr: &str, file: &str, line: u32) -> ! {
    super::stdio::flush_all();
    eprintln!("Assertion failed: {expr}, file {file}, line {line}");
    // SAFETY: beendet den Prozess wie abort() (Exitcode 3)
    super::process::note_exit_code(3);
    unsafe { libc::_exit(3) }
}
unsafe extern "win64" fn _wassert(expr: *const u16, file: *const u16, line: u32) -> ! {
    assert_failed(&String::from_utf16_lossy(units(expr)), &String::from_utf16_lossy(units(file)), line)
}
unsafe extern "win64" fn _assert(expr: *const u8, file: *const u8, line: u32) -> ! {
    assert_failed(&String::from_utf8_lossy(bytes(expr)), &String::from_utf8_lossy(bytes(file)), line)
}
unsafe extern "win64" fn perror(s: *const u8) {
    let e = CStr::from_ptr(libc::strerror(super::msvcrt::errno_pub())).to_string_lossy().into_owned();
    let p = String::from_utf8_lossy(bytes(s));
    let line = if p.is_empty() { format!("{e}\n") } else { format!("{p}: {e}\n") };
    super::stdio::write(super::msvcrt::std_file(2), line.as_bytes());
}
unsafe extern "win64" fn strerror_s(d: *mut u8, size: usize, e: i32) -> i32 {
    match put_s(d, size, false, libc::strerror(e) as *const u8, TRUNCATE) {
        STRUNCATE => 0,
        r => r,
    }
}
extern "win64" fn _set_abort_behavior(_flags: u32, _mask: u32) -> u32 {
    0
}
extern "win64" fn _set_error_mode(_mode: i32) -> i32 {
    0
}
extern "win64" fn _getpid() -> i32 {
    std::process::id() as i32
}
unsafe extern "win64" fn _set_errno(e: i32) -> i32 {
    set_errno(e);
    0
}
unsafe extern "win64" fn _get_errno(out: *mut i32) -> i32 {
    *out = super::msvcrt::errno_pub();
    0
}
thread_local! {
    static DOSERRNO: Cell<u32> = const { Cell::new(0) };
}
extern "win64" fn __doserrno() -> *mut u32 {
    DOSERRNO.with(|c| c.as_ptr())
}
/// Befehlszeile für WinMain: alles hinter dem Programmnamen
fn after_program(cmd: &[u16]) -> usize {
    let mut quoted = false;
    let mut i = 0;
    while i < cmd.len() && (quoted || (cmd[i] != 32 && cmd[i] != 9)) {
        quoted ^= cmd[i] == b'"' as u16;
        i += 1;
    }
    i + cmd[i..].iter().take_while(|c| **c == 32 || **c == 9).count()
}
unsafe extern "win64" fn _get_wide_winmain_command_line() -> *const u16 {
    let p = super::msvcrt::command_line().1;
    p.add(after_program(units(p)))
}
unsafe extern "win64" fn _get_narrow_winmain_command_line() -> *const u8 {
    let p = super::msvcrt::command_line().0;
    let w: Vec<u16> = bytes(p).iter().map(|b| *b as u16).collect();
    p.add(after_program(&w))
}
/// Führt den Befehl über `cmd /c` aus – cmd.exe gibt es nicht, daher startet ein einfacher
/// Programmaufruf direkt; `system(NULL)` meldet „kein Befehlsinterpreter“.
unsafe extern "win64" fn system(cmd: *const u8) -> i32 {
    if cmd.is_null() {
        return super::process::shell_available();
    }
    super::process::run_and_wait(&super::process::shell_command(&String::from_utf8_lossy(bytes(cmd)))).unwrap_or_else(|| {
        set_errno(libc::ENOENT);
        -1
    })
}

// ---- Umgebung ----------------------------------------------------------------------------------

fn env(name: &str) -> Option<String> {
    if name.is_empty() || name.contains(['=', '\0']) {
        return None;
    }
    std::env::var_os(name).map(|v| v.to_string_lossy().into_owned()).or_else(|| super::sysinfo::windows_env(name))
}
fn set_env(name: &str, value: &str) -> i32 {
    if name.is_empty() || name.contains(['=', '\0']) {
        set_errno(EINVAL);
        return EINVAL;
    }
    if value.is_empty() {
        std::env::remove_var(name);
    } else {
        std::env::set_var(name, value);
    }
    0
}
unsafe extern "win64" fn _putenv_s(name: *const u8, value: *const u8) -> i32 {
    set_env(&String::from_utf8_lossy(bytes(name)), &String::from_utf8_lossy(bytes(value)))
}
unsafe extern "win64" fn _wputenv_s(name: *const u16, value: *const u16) -> i32 {
    set_env(&String::from_utf16_lossy(units(name)), &String::from_utf16_lossy(units(value)))
}
unsafe extern "win64" fn _wputenv(s: *const u16) -> i32 {
    let t = String::from_utf16_lossy(units(s));
    match t.split_once('=') {
        Some((k, v)) if set_env(k, v) == 0 => 0,
        _ => -1,
    }
}
unsafe extern "win64" fn _wgetenv(name: *const u16) -> *const u16 {
    use std::collections::HashMap;
    use std::sync::Mutex;
    // Der Zeiger gehört der Laufzeit: je Name einen Puffer behalten, bis sich der Wert ändert
    static CACHE: Mutex<Option<HashMap<String, &'static [u16]>>> = Mutex::new(None);
    let n = String::from_utf16_lossy(units(name));
    let Some(v) = env(&n) else { return std::ptr::null() };
    let w: Vec<u16> = v.encode_utf16().chain([0]).collect();
    let mut g = CACHE.lock().unwrap();
    let e = g.get_or_insert_with(HashMap::new).entry(n).or_insert(&[]);
    if **e != w[..] {
        *e = Box::leak(w.into_boxed_slice());
    }
    e.as_ptr()
}
unsafe fn getenv_into<T: Unit>(out: *mut usize, d: *mut T, size: usize, v: Option<Vec<T>>) -> i32 {
    if out.is_null() || (d.is_null() && size != 0) {
        set_errno(EINVAL);
        return EINVAL;
    }
    if !d.is_null() && size > 0 {
        *d = T::default();
    }
    let Some(v) = v else {
        wow::put_ptr(out as *mut u8, 0);
        return 0;
    };
    wow::put_ptr(out as *mut u8, v.len() + 1);
    if size == 0 {
        return 0;
    }
    if v.len() >= size {
        return ERANGE;
    }
    std::ptr::copy_nonoverlapping(v.as_ptr(), d, v.len());
    *d.add(v.len()) = T::default();
    0
}
unsafe extern "win64" fn getenv_s(out: *mut usize, d: *mut u8, size: usize, name: *const u8) -> i32 {
    getenv_into(out, d, size, env(&String::from_utf8_lossy(bytes(name))).map(String::into_bytes))
}
unsafe extern "win64" fn _wgetenv_s(out: *mut usize, d: *mut u16, size: usize, name: *const u16) -> i32 {
    getenv_into(out, d, size, env(&String::from_utf16_lossy(units(name))).map(|v| v.encode_utf16().collect()))
}
unsafe fn dupenv<T: Unit>(out: *mut usize, count: *mut usize, v: Option<Vec<T>>) -> i32 {
    let (p, n) = match v {
        None => (0, 0),
        Some(v) => {
            let p = super::heap::malloc((v.len() + 1) * std::mem::size_of::<T>()) as *mut T;
            if p.is_null() {
                return 12;
            }
            std::ptr::copy_nonoverlapping(v.as_ptr(), p, v.len());
            *p.add(v.len()) = T::default();
            (p as usize, v.len() + 1)
        }
    };
    wow::put_ptr(out as *mut u8, p);
    if !count.is_null() {
        wow::put_ptr(count as *mut u8, n);
    }
    0
}
unsafe extern "win64" fn _dupenv_s(out: *mut usize, count: *mut usize, name: *const u8) -> i32 {
    dupenv(out, count, env(&String::from_utf8_lossy(bytes(name))).map(String::into_bytes))
}
unsafe extern "win64" fn _wdupenv_s(out: *mut usize, count: *mut usize, name: *const u16) -> i32 {
    dupenv(out, count, env(&String::from_utf16_lossy(units(name))).map(|v| v.encode_utf16().collect::<Vec<u16>>()))
}

// ---- Zeit ----------------------------------------------------------------------------------------

/// Letzter Zeitpunkt, den die CRT umrechnet: 31.12.3000, 23:59:59 UTC
const MAX_TIME: i64 = 32_535_215_999;

fn broken_down(t: i64, local: bool) -> Option<libc::tm> {
    if !(-43_200..=MAX_TIME).contains(&t) {
        return None;
    }
    // SAFETY: gültige Zeiger auf lokale Variablen
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        let r = if local { libc::localtime_r(&t, &mut tm) } else { libc::gmtime_r(&t, &mut tm) };
        (!r.is_null()).then_some(tm)
    }
}
/// `struct tm` von Windows: neun int in der Reihenfolge von C
unsafe fn put_tm(out: *mut i32, tm: &libc::tm) {
    let v = [tm.tm_sec, tm.tm_min, tm.tm_hour, tm.tm_mday, tm.tm_mon, tm.tm_year, tm.tm_wday, tm.tm_yday, tm.tm_isdst];
    std::ptr::copy_nonoverlapping(v.as_ptr(), out, 9);
}
unsafe fn get_tm(p: *const i32) -> libc::tm {
    let mut tm: libc::tm = std::mem::zeroed();
    let v = std::slice::from_raw_parts(p, 9);
    (tm.tm_sec, tm.tm_min, tm.tm_hour, tm.tm_mday, tm.tm_mon, tm.tm_year) = (v[0], v[1], v[2], v[3], v[4], v[5]);
    (tm.tm_wday, tm.tm_yday, tm.tm_isdst) = (v[6], v[7], v[8]);
    tm
}
/// Puffer je Thread für Funktionen, die einen Zeiger auf eigenen Speicher liefern
unsafe fn static_buf() -> *mut u8 {
    thread_local! {
        static BUF: usize = Box::leak(vec![0u64; 16].into_boxed_slice()).as_mut_ptr() as usize;
    }
    BUF.with(|b| *b) as *mut u8
}
/// _timeb: Sekunden, Millisekunden, Minuten westlich von UTC (Normalzeit), Sommerzeit-Kennzeichen
unsafe extern "win64" fn _ftime64(out: *mut u8) {
    let mut ts: libc::timespec = std::mem::zeroed();
    libc::clock_gettime(libc::CLOCK_REALTIME, &mut ts);
    let mut tm: libc::tm = std::mem::zeroed();
    libc::localtime_r(&ts.tv_sec, &mut tm);
    let dst = tm.tm_isdst > 0;
    (out as *mut i64).write_unaligned(ts.tv_sec);
    (out.add(8) as *mut u16).write_unaligned((ts.tv_nsec / 1_000_000) as u16);
    (out.add(10) as *mut i16).write_unaligned((-tm.tm_gmtoff / 60 + if dst { 60 } else { 0 }) as i16);
    (out.add(12) as *mut i16).write_unaligned(dst as i16);
}
unsafe extern "win64" fn _ftime64_s(out: *mut u8) -> i32 {
    if out.is_null() {
        return libc::EINVAL;
    }
    _ftime64(out);
    0
}
unsafe extern "win64" fn strncat(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    libc::strncat(d as *mut _, s as *const _, n) as *mut u8
}
unsafe extern "win64" fn _time64(out: *mut i64) -> i64 {
    let t = libc::time(std::ptr::null_mut());
    if !out.is_null() {
        out.write_unaligned(t);
    }
    t
}
unsafe extern "win64" fn _time32(out: *mut i32) -> i32 {
    let t = libc::time(std::ptr::null_mut()) as i32;
    if !out.is_null() {
        *out = t;
    }
    t
}
unsafe fn tm_static(t: *const i64, local: bool) -> *mut i32 {
    match broken_down(t.read_unaligned(), local) {
        Some(tm) => {
            let p = static_buf() as *mut i32;
            put_tm(p, &tm);
            p
        }
        None => {
            set_errno(EINVAL);
            std::ptr::null_mut()
        }
    }
}
unsafe fn tm_s(out: *mut i32, t: *const i64, local: bool) -> i32 {
    if !out.is_null() && !t.is_null() {
        if let Some(tm) = broken_down(t.read_unaligned(), local) {
            put_tm(out, &tm);
            return 0;
        }
        std::slice::from_raw_parts_mut(out, 9).fill(-1);
    }
    set_errno(EINVAL);
    EINVAL
}
unsafe extern "win64" fn _localtime64(t: *const i64) -> *mut i32 {
    tm_static(t, true)
}
unsafe extern "win64" fn _gmtime64(t: *const i64) -> *mut i32 {
    tm_static(t, false)
}
unsafe extern "win64" fn _localtime64_s(out: *mut i32, t: *const i64) -> i32 {
    tm_s(out, t, true)
}
unsafe extern "win64" fn _gmtime64_s(out: *mut i32, t: *const i64) -> i32 {
    tm_s(out, t, false)
}
unsafe extern "win64" fn _localtime32(t: *const i32) -> *mut i32 {
    tm_static(&(*t as i64), true)
}
unsafe extern "win64" fn _gmtime32(t: *const i32) -> *mut i32 {
    tm_static(&(*t as i64), false)
}
unsafe extern "win64" fn _mktime64(tm: *mut i32) -> i64 {
    let mut t = get_tm(tm);
    let r = libc::mktime(&mut t);
    if !(0..=MAX_TIME).contains(&r) {
        set_errno(EINVAL);
        return -1;
    }
    put_tm(tm, &t);
    r
}
unsafe extern "win64" fn _mktime32(tm: *mut i32) -> i32 {
    i32::try_from(_mktime64(tm)).unwrap_or(-1)
}
unsafe extern "win64" fn _mkgmtime64(tm: *mut i32) -> i64 {
    let mut t = get_tm(tm);
    let r = libc::timegm(&mut t);
    if !(0..=MAX_TIME).contains(&r) {
        set_errno(EINVAL);
        return -1;
    }
    put_tm(tm, &t);
    r
}
extern "win64" fn _difftime64(a: i64, b: i64) -> f64 {
    (a - b) as f64
}
/// Millisekunden seit Programmstart (CLOCKS_PER_SEC = 1000)
extern "win64" fn clock() -> i32 {
    super::kernelx::process_age_ms() as i32
}
fn asc(tm: &libc::tm) -> Option<Vec<u8>> {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (d, m) = (DAYS.get(tm.tm_wday as usize)?, MONTHS.get(tm.tm_mon as usize)?);
    let year = tm.tm_year + 1900;
    Some(format!("{d} {m} {:2} {:02}:{:02}:{:02} {year}\n\0", tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec).into_bytes())
}
unsafe fn asc_out(tm: Option<libc::tm>, d: *mut u8, size: usize) -> i32 {
    match tm.as_ref().and_then(asc) {
        Some(b) if !d.is_null() && b.len() <= size => {
            std::ptr::copy_nonoverlapping(b.as_ptr(), d, b.len());
            0
        }
        _ => {
            set_errno(EINVAL);
            EINVAL
        }
    }
}
unsafe extern "win64" fn _ctime64_s(d: *mut u8, size: usize, t: *const i64) -> i32 {
    asc_out(broken_down(t.read_unaligned(), true), d, size)
}
unsafe extern "win64" fn _ctime64(t: *const i64) -> *mut u8 {
    let p = static_buf();
    if asc_out(broken_down(t.read_unaligned(), true), p, 64) == 0 {
        p
    } else {
        std::ptr::null_mut()
    }
}
unsafe extern "win64" fn asctime_s(d: *mut u8, size: usize, tm: *const i32) -> i32 {
    asc_out(Some(get_tm(tm)), d, size)
}
unsafe extern "win64" fn asctime(tm: *const i32) -> *mut u8 {
    let p = static_buf();
    if asc_out(Some(get_tm(tm)), p, 64) == 0 {
        p
    } else {
        std::ptr::null_mut()
    }
}

/// strftime im Gebietsschema „C“. `%#d` (ohne führende Null) gibt es nur unter Windows.
unsafe fn format_time(f: &str, tm: *const i32) -> Option<String> {
    let mut t = get_tm(tm);
    // Zeitzone (%z, %Z) kennt die Windows-Struktur nicht: aus der Ortszeit ergänzen
    let mut zone = t;
    libc::mktime(&mut zone);
    (t.tm_gmtoff, t.tm_zone) = (zone.tm_gmtoff, zone.tm_zone);
    let mut out = String::new();
    let mut it = f.chars();
    while let Some(c) = it.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let mut k = it.next()?;
        let alt = k == '#';
        if alt || k == 'E' || k == 'O' {
            k = it.next()?;
        }
        if k == '%' {
            out.push('%');
            continue;
        }
        if !k.is_ascii_alphabetic() {
            return None;
        }
        // Reihenfolge im Gebietsschema „C“ von Windows
        let spec = match k {
            'c' if alt => "%A, %B %d, %Y %H:%M:%S".to_string(),
            'x' if alt => "%A, %B %d, %Y".to_string(),
            _ => format!("%{k}"),
        };
        let spec = CString::new(spec).ok()?;
        let mut b = [0u8; 256];
        let n = libc::strftime(b.as_mut_ptr() as *mut c_char, b.len(), spec.as_ptr(), &t);
        let s = std::str::from_utf8(&b[..n]).ok()?;
        let numeric = matches!(k, 'd' | 'H' | 'I' | 'j' | 'm' | 'M' | 'S' | 'U' | 'w' | 'W' | 'y' | 'Y');
        out.push_str(if alt && numeric { Some(s.trim_start_matches('0')).filter(|s| !s.is_empty()).unwrap_or("0") } else { s });
    }
    Some(out)
}
unsafe fn time_out<T: Unit>(d: *mut T, size: usize, v: Option<Vec<T>>) -> usize {
    if d.is_null() || size == 0 {
        set_errno(EINVAL);
        return 0;
    }
    *d = T::default();
    match v {
        Some(v) if v.len() < size => {
            std::ptr::copy_nonoverlapping(v.as_ptr(), d, v.len());
            *d.add(v.len()) = T::default();
            v.len()
        }
        Some(_) => {
            set_errno(ERANGE);
            0
        }
        None => {
            set_errno(EINVAL);
            0
        }
    }
}
unsafe extern "win64" fn strftime(d: *mut u8, size: usize, f: *const u8, tm: *const i32) -> usize {
    time_out(d, size, format_time(&String::from_utf8_lossy(bytes(f)), tm).map(String::into_bytes))
}
unsafe extern "win64" fn wcsftime(d: *mut u16, size: usize, f: *const u16, tm: *const i32) -> usize {
    time_out(d, size, format_time(&String::from_utf16_lossy(units(f)), tm).map(|s| s.encode_utf16().collect()))
}
unsafe extern "win64" fn _strftime_l(d: *mut u8, size: usize, f: *const u8, tm: *const i32, _loc: usize) -> usize {
    strftime(d, size, f, tm)
}
unsafe extern "win64" fn _Strftime(d: *mut u8, size: usize, f: *const u8, tm: *const i32, _names: usize) -> usize {
    strftime(d, size, f, tm)
}
unsafe extern "win64" fn _Wcsftime(d: *mut u16, size: usize, f: *const u16, tm: *const i32, _names: usize) -> usize {
    wcsftime(d, size, f, tm)
}
/// Namenslisten für die C++-Bibliothek, Form „:Sun:Sunday:Mon:Monday…“ (malloc, Aufrufer gibt frei)
const DAY_NAMES: &str = ":Sun:Sunday:Mon:Monday:Tue:Tuesday:Wed:Wednesday:Thu:Thursday:Fri:Friday:Sat:Saturday";
const MONTH_NAMES: &str = ":Jan:January:Feb:February:Mar:March:Apr:April:May:May:Jun:June:Jul:July:Aug:August\
                           :Sep:September:Oct:October:Nov:November:Dec:December";
unsafe fn heap_str<T: Unit>(v: Vec<T>) -> *mut T {
    let mut p = 0usize;
    dupenv(&mut p, std::ptr::null_mut(), Some(v));
    p as *mut T
}
unsafe extern "win64" fn _Getdays() -> *mut u8 {
    heap_str(DAY_NAMES.as_bytes().to_vec())
}
unsafe extern "win64" fn _Getmonths() -> *mut u8 {
    heap_str(MONTH_NAMES.as_bytes().to_vec())
}
unsafe extern "win64" fn _W_Getdays() -> *mut u16 {
    heap_str(DAY_NAMES.encode_utf16().collect())
}
unsafe extern "win64" fn _W_Getmonths() -> *mut u16 {
    heap_str(MONTH_NAMES.encode_utf16().collect())
}
/// Zeitnamen-Struktur für `_Strftime`; unser `_Strftime` liest sie nicht, sie muss nur freigebbar sein
unsafe extern "win64" fn _Gettnames() -> *mut u8 {
    super::heap::calloc(1, 512)
}
unsafe extern "win64" fn _W_Gettnames() -> *mut u8 {
    super::heap::calloc(1, 512)
}
unsafe extern "win64" fn _get_timezone(out: *mut i32) -> i32 {
    *out = super::ucrt::zone().0;
    0
}
unsafe extern "win64" fn _get_daylight(out: *mut i32) -> i32 {
    *out = super::ucrt::zone().1;
    0
}
unsafe extern "win64" fn _get_dstbias(out: *mut i32) -> i32 {
    *out = if super::ucrt::zone().1 != 0 { -3600 } else { 0 };
    0
}

// ---- _locale_t ------------------------------------------------------------------------------------
// Es gibt nur das Gebietsschema „C“ (KI-PE-008). Ein _locale_t beschreibt es; die Funktionen mit
// Endung _l nehmen es als letztes Argument und verhalten sich wie die ohne.

/// __crt_locale_pointers {locinfo, mbcinfo}; aus locinfo lesen die Makros in ctype.h die
/// Klassentabelle, die Bytes je Zeichen und die Codepage. Anderes Gebietsschema: NULL.
fn new_locale(name: Option<&str>) -> usize {
    if !matches!(name, Some("" | "C" | "POSIX")) {
        return 0;
    }
    let ps = crate::wow::ptr_size();
    // SAFETY: frischer Block: zwei Zeiger, dann {Tabelle, 1, 0 (Codepage)}, dann Nullen für mbcinfo
    unsafe {
        let p = super::heap::calloc(1, 64) as *mut u8;
        if !p.is_null() {
            crate::wow::put_ptr(p, p as usize + 2 * ps);
            crate::wow::put_ptr(p.add(ps), p as usize + 48);
            crate::wow::put_ptr(p.add(2 * ps), __pctype_func() as usize);
            (p.add(3 * ps) as *mut u32).write(1);
        }
        p as usize
    }
}
unsafe extern "win64" fn _create_locale(_category: i32, name: *const u8) -> usize {
    new_locale(super::fs::str_a(name).as_deref())
}
unsafe extern "win64" fn _wcreate_locale(_category: i32, name: *const u16) -> usize {
    new_locale(super::fs::str_w(name).as_deref())
}
extern "win64" fn _get_current_locale() -> usize {
    new_locale(Some("C"))
}
unsafe extern "win64" fn _free_locale(p: usize) {
    super::heap::free(p as *mut u8)
}
/// Dieselben Funktionen unter ihrem Namen mit _l: Das Gebietsschema steht als letztes Argument, der
/// Aufrufer räumt es ab (cdecl), es muss also niemand lesen.
pub fn with_locale(table: &super::ExportTable) -> super::ExportTable {
    const BASE: [&str; 62] = [
        "_stricmp",
        "_strnicmp",
        "_wcsicmp",
        "_wcsnicmp",
        "strcoll",
        "wcscoll",
        "_strlwr",
        "_strupr",
        "_wcslwr",
        "_wcsupr",
        "_strlwr_s",
        "_strupr_s",
        "_wcslwr_s",
        "_wcsupr_s",
        "iswctype",
        "strtod",
        "strtof",
        "wcstod",
        "wcstof",
        "strtol",
        "strtoul",
        "strtoll",
        "strtoull",
        "wcstol",
        "wcstoul",
        "wcstoll",
        "wcstoull",
        "_strtoi64",
        "_strtoui64",
        "_wcstoi64",
        "_wcstoui64",
        "atof",
        "atoi",
        "_atoi64",
        "_wtof",
        "_wtoi",
        "_wtoi64",
        "toupper",
        "tolower",
        "towupper",
        "towlower",
        "isspace",
        "isdigit",
        "isxdigit",
        "isalpha",
        "isalnum",
        "isupper",
        "islower",
        "ispunct",
        "iscntrl",
        "isgraph",
        "isprint",
        "iswspace",
        "iswdigit",
        "iswalpha",
        "iswalnum",
        "iswupper",
        "iswlower",
        "iswpunct",
        "iswprint",
        "iswxdigit",
        "iswcntrl",
    ];
    static NAMES: std::sync::OnceLock<Vec<(&str, String)>> = std::sync::OnceLock::new();
    let names = NAMES.get_or_init(|| BASE.iter().map(|b| (*b, format!("_{}_l", b.trim_start_matches('_')))).collect());
    let find = |b: &str| table.iter().find(|e| e.0 == b).map(|e| e.1);
    names.iter().filter_map(|(b, l)| Some((l.as_str(), find(b)?))).collect()
}
/// Name der Funktion hinter einem Namen aus `with_locale`
pub fn without_locale(name: &str) -> Option<&str> {
    name.strip_suffix("_l").filter(|n| n.starts_with('_'))
}

// ---- Gebietsschema („C“) für die C++-Bibliothek -----------------------------------------------------

extern "win64" fn _lock_locales() {}
extern "win64" fn _unlock_locales() {}
extern "win64" fn ___lc_collate_cp_func() -> u32 {
    0
}
/// Je Kategorie ein Name; NULL = „C“
extern "win64" fn ___lc_locale_name_func() -> usize {
    static ZERO: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *ZERO.get_or_init(|| Box::leak(vec![0u64; 8].into_boxed_slice()).as_ptr() as usize)
}
/// Klassentabelle für char, Index -1 (EOF) bis 255
extern "win64" fn __pctype_func() -> *const u16 {
    static T: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let p = *T.get_or_init(|| {
        let mut t = vec![0u16; 257];
        for c in 0..128u16 {
            let mut m = wide_class(c) as u16;
            // In der char-Tabelle steht Alphabetisch nur über Groß/Klein; Tabulator ist auch „blank“
            m &= 0xFF;
            t[c as usize + 1] = m;
        }
        Box::leak(t.into_boxed_slice()).as_ptr() as usize
    });
    (p as *const u16).wrapping_add(1)
}

// ---- Gleitkomma -------------------------------------------------------------------------------------

const FP_INFINITE: i16 = 1;
const FP_NAN: i16 = 2;
const FP_NORMAL: i16 = -1;
const FP_SUBNORMAL: i16 = -2;
fn class(c: std::num::FpCategory) -> i16 {
    use std::num::FpCategory::*;
    match c {
        Nan => FP_NAN,
        Infinite => FP_INFINITE,
        Zero => 0,
        Subnormal => FP_SUBNORMAL,
        Normal => FP_NORMAL,
    }
}
extern "win64" fn _dclass(x: f64) -> i16 {
    class(x.classify())
}
extern "win64" fn _fdclass(x: f32) -> i16 {
    class(x.classify())
}
unsafe extern "win64" fn _dtest(x: *const f64) -> i16 {
    class(x.read_unaligned().classify())
}
unsafe extern "win64" fn _fdtest(x: *const f32) -> i16 {
    class((*x).classify())
}
extern "win64" fn _dsign(x: f64) -> i32 {
    x.is_sign_negative() as i32 * 0x8000
}
extern "win64" fn _fdsign(x: f32) -> i32 {
    x.is_sign_negative() as i32 * 0x8000
}
/// Bits: 1 kleiner, 2 gleich, 4 größer; ungeordnet 0
extern "win64" fn _dpcomp(a: f64, b: f64) -> i32 {
    a.partial_cmp(&b).map_or(0, |o| 2 << (o as i32 + 1) >> 1)
}

mod libm {
    unsafe extern "C" {
        pub fn remainder(a: f64, b: f64) -> f64;
        pub fn nextafter(a: f64, b: f64) -> f64;
        pub fn logb(a: f64) -> f64;
        pub fn lgamma(a: f64) -> f64;
        pub fn tgamma(a: f64) -> f64;
        pub fn ilogb(a: f64) -> i32;
        pub fn fdim(a: f64, b: f64) -> f64;
        pub fn erf(a: f64) -> f64;
        pub fn erfc(a: f64) -> f64;
        pub fn fma(a: f64, b: f64, c: f64) -> f64;
        pub fn scalbln(a: f64, n: std::ffi::c_long) -> f64;
    }
}
macro_rules! math {
    ($($name:ident($($a:ident),*);)*) => { $(extern "win64" fn $name($($a: f64),*) -> f64 {
        // SAFETY: reine Rechenfunktionen
        unsafe { libm::$name($($a),*) }
    })* };
}
math! { remainder(a, b); nextafter(a, b); logb(a); lgamma(a); tgamma(a); fdim(a, b); erf(a); erfc(a); fma(a, b, c); }
// long double = double
extern "win64" fn nexttoward(a: f64, b: f64) -> f64 {
    // SAFETY: reine Rechenfunktion
    unsafe { libm::nextafter(a, b) }
}
extern "win64" fn ilogb(a: f64) -> i32 {
    // SAFETY: reine Rechenfunktion
    unsafe { libm::ilogb(a) }
}
extern "win64" fn scalbln(a: f64, n: i32) -> f64 {
    // SAFETY: reine Rechenfunktion
    unsafe { libm::scalbln(a, n as std::ffi::c_long) }
}
extern "win64" fn scalbn(a: f64, n: i32) -> f64 {
    scalbln(a, n)
}

/// Funktionen, die es in msvcrt und UCRT gleichermaßen gibt
pub fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut v = t![
        strcpy_s,
        strcat_s,
        strncpy_s,
        strncat_s,
        strncat,
        _ftime64,
        _ftime64_s,
        wcscpy_s,
        wcscat_s,
        wcsncpy_s,
        wcsncat_s,
        memcpy_s,
        memmove_s,
        strnlen,
        wcsnlen,
        strcspn,
        strspn,
        wcscspn,
        wcsspn,
        strpbrk,
        wcspbrk,
        _stricmp,
        _strnicmp,
        _memicmp,
        strcoll,
        wcscoll,
        strxfrm,
        wcsxfrm,
        strtok_s,
        wcstok_s,
        strtok,
        _wcsdup,
        _strlwr,
        _strupr,
        _wcslwr,
        _wcsupr,
        iswctype,
        iswalnum,
        iswupper,
        iswlower,
        iswpunct,
        iswprint,
        iswxdigit,
        iswcntrl,
        wcstombs,
        mbstowcs,
        wcstombs_s,
        mbstowcs_s,
        mbtowc,
        mbrtowc,
        wctomb,
        wcrtomb,
        btowc,
        wcstol,
        wcstoul,
        wcstoll,
        wcstoull,
        wcstod,
        wcstof,
        _wtoi,
        _wtol,
        _wtoi64,
        _wtof,
        _itoa_s,
        _itow_s,
        _i64toa_s,
        _i64tow_s,
        _ui64toa_s,
        _ui64tow_s,
        _ultoa_s,
        _ultow_s,
        qsort,
        qsort_s,
        bsearch,
        rand,
        srand,
        rand_s,
        _aligned_malloc,
        _aligned_free,
        _aligned_msize,
        _aligned_realloc,
        _msize,
        _recalloc,
        _callnewh,
        _get_heap_handle,
        _set_new_handler,
        _invoke_watson,
        _wassert,
        _assert,
        perror,
        strerror_s,
        _set_abort_behavior,
        _set_error_mode,
        _getpid,
        _set_errno,
        _get_errno,
        __doserrno,
        _get_wide_winmain_command_line,
        _get_narrow_winmain_command_line,
        system,
        _putenv_s,
        _wputenv_s,
        _wputenv,
        _wgetenv,
        getenv_s,
        _wgetenv_s,
        _dupenv_s,
        _wdupenv_s,
        _time64,
        _time32,
        _localtime64,
        _gmtime64,
        _localtime64_s,
        _gmtime64_s,
        _localtime32,
        _gmtime32,
        _mktime64,
        _mktime32,
        _mkgmtime64,
        _difftime64,
        clock,
        _ctime64_s,
        _ctime64,
        asctime_s,
        asctime,
        strftime,
        wcsftime,
        _strftime_l,
        _create_locale,
        _wcreate_locale,
        _get_current_locale,
        _free_locale,
        _Strftime,
        _Wcsftime,
        _Getdays,
        _Getmonths,
        _W_Getdays,
        _W_Getmonths,
        _Gettnames,
        _W_Gettnames,
        _get_timezone,
        _get_daylight,
        _get_dstbias,
        _lock_locales,
        _unlock_locales,
        ___lc_collate_cp_func,
        ___lc_locale_name_func,
        __pctype_func,
        _dclass,
        _fdclass,
        _dtest,
        _fdtest,
        _dsign,
        _fdsign,
        _dpcomp,
        remainder,
        nextafter,
        nexttoward,
        logb,
        lgamma,
        tgamma,
        ilogb,
        fdim,
        erf,
        erfc,
        fma,
        scalbln,
        scalbn,
    ];
    // Andere Namen für dieselbe Funktion
    v.push(("strtoimax", super::crtmath::strtoll as *const () as usize));
    v.push(("strtoumax", super::crtmath::strtoull as *const () as usize));
    v.push(("_wcstoi64", wcstoll as *const () as usize));
    v.push(("_wcstoui64", wcstoull as *const () as usize));
    v.push(("_strcmpi", _stricmp as *const () as usize));
    v.push(("_ldclass", _dclass as *const () as usize));
    v.push(("_ldsign", _dsign as *const () as usize));
    v.push(("_ldtest", _dtest as *const () as usize));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secure_copies_report_errors_and_truncate() {
        let mut b = [b'x'; 6];
        // SAFETY: Puffergrößen stimmen, Quellen sind nullterminiert
        unsafe {
            assert_eq!(strcpy_s(b.as_mut_ptr(), 6, c"abc".as_ptr() as _), 0);
            assert_eq!(strncat_s(b.as_mut_ptr(), 6, c"defgh".as_ptr() as _, 2), 0);
            assert_eq!(&b, b"abcde\0");
            assert_eq!(strncpy_s(b.as_mut_ptr(), 6, c"1234567".as_ptr() as _, TRUNCATE), STRUNCATE);
            assert_eq!(&b, b"12345\0");
        }
    }

    #[test]
    fn tokens_and_sort() {
        let mut s = *b",a,,bc;\0";
        let mut next = 0usize;
        // SAFETY: nullterminierter Puffer
        unsafe {
            let sep = c",;".as_ptr() as *const u8;
            let t = strtok_s(s.as_mut_ptr(), sep, &mut next);
            assert_eq!(bytes(t), b"a");
            assert_eq!(bytes(strtok_s(std::ptr::null_mut(), sep, &mut next)), b"bc");
            assert!(strtok_s(std::ptr::null_mut(), sep, &mut next).is_null());
            let mut v: Vec<u32> = (0..200).map(|i| i * 7919 % 211).collect();
            sort(v.as_mut_ptr() as *mut u8, v.len(), 4, &|a, b| (*(a as *const u32)).cmp(&*(b as *const u32)) as i32);
            assert!(v.is_sorted());
        }
    }

    #[test]
    fn time_formatting() {
        let mut tm = [0i32; 9];
        let mut b = [0u8; 64];
        let t = 1_766_448_065i64; // 2025-12-23 00:01:05 UTC
                                  // SAFETY: Puffer passen zu den Funktionen
        unsafe {
            assert_eq!(_gmtime64_s(tm.as_mut_ptr(), &t), 0);
            assert_eq!(_mkgmtime64(tm.as_mut_ptr()), t);
            let n = strftime(b.as_mut_ptr(), 64, c"%Y-%m-%d %#M:%S %%".as_ptr() as _, tm.as_ptr());
            assert_eq!(&b[..n], b"2025-12-23 1:05 %");
            assert_eq!(asctime_s(b.as_mut_ptr(), 64, tm.as_ptr()), 0);
            assert_eq!(bytes(b.as_ptr()), b"Tue Dec 23 00:01:05 2025\n");
        }
    }

    #[test]
    fn float_comparison_bits() {
        assert_eq!((_dpcomp(1.0, 2.0), _dpcomp(2.0, 2.0), _dpcomp(3.0, 2.0), _dpcomp(f64::NAN, 1.0)), (1, 2, 4, 0));
    }
}
