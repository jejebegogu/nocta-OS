#![allow(non_snake_case)]
//! combase.dll: Zeichenketten der Windows-Laufzeit (HSTRING).
//!
//! Quellen: Microsoft-Dokumentation zu WindowsCreateString, WindowsCreateStringReference,
//! WindowsDuplicateString, WindowsDeleteString, WindowsGetStringRawBuffer, WindowsGetStringLen.
//!
//! NULL steht für die leere Zeichenkette. Der Aufbau ist fest: C++/WinRT legt HSTRINGs selbst an,
//! zählt und löscht sie, ohne diese DLL zu fragen (Microsofts cppwinrt, `strings/base_string.h`,
//! `hstring_header` und `shared_hstring_header`). Verweise (…StringReference) liegen im
//! HSTRING_HEADER des Programms und werden nicht freigegeben.

use super::heap;
use crate::wow;
use std::sync::atomic::{AtomicU32, Ordering};

const E_POINTER: i32 = 0x8000_4003_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;

/// Kopf: Merkmale, Länge, zwei freie Felder, Zeiger auf den Text. Bei eigenen Texten folgen der
/// Zähler und der Text selbst.
const REFERENCE: u32 = 1;
const PTR: usize = 16;

fn count_at() -> usize {
    PTR + wow::ptr_size()
}
unsafe fn field(h: usize, i: usize) -> *mut u32 {
    (h as *mut u32).add(i)
}
unsafe fn owned(h: usize) -> bool {
    h != 0 && field(h, 0).read_unaligned() & REFERENCE == 0
}
/// Zähler eines eigenen Textes; ausgerichtet, weil der Heap 16-Byte-Grenzen liefert
unsafe fn count<'a>(h: usize) -> &'a AtomicU32 {
    &*((h + count_at()) as *const AtomicU32)
}
unsafe fn text(h: usize) -> (*const u16, u32) {
    static EMPTY: [u8; 2] = [0; 2];
    if h == 0 {
        return (wow::low_static(&EMPTY) as *const u16, 0);
    }
    (wow::get_ptr((h + PTR) as *const u8) as *const u16, field(h, 1).read_unaligned())
}
/// Inhalt eines HSTRING des Programms
pub(super) unsafe fn to_string(h: usize) -> String {
    let (s, n) = text(h);
    String::from_utf16_lossy(std::slice::from_raw_parts(s, n as usize))
}
unsafe fn create(s: *const u16, len: u32, out: *mut u8) -> i32 {
    if out.is_null() || (s.is_null() && len > 0) {
        return E_POINTER;
    }
    wow::put_ptr(out, 0);
    if len == 0 {
        return 0;
    }
    let n = len as usize;
    let head = count_at() + 4;
    // Derselbe Heap wie HeapAlloc(GetProcessHeap()): Das Programm gibt den Text selbst frei
    let h = heap::malloc(head + 2 * n + 2) as usize;
    if h == 0 {
        return E_OUTOFMEMORY;
    }
    for (i, v) in [0, len, 0, 0].into_iter().enumerate() {
        field(h, i).write_unaligned(v);
    }
    wow::put_ptr((h + PTR) as *mut u8, h + head);
    count(h).store(1, Ordering::SeqCst);
    std::ptr::copy_nonoverlapping(s as *const u8, (h + head) as *mut u8, 2 * n);
    ((h + head + 2 * n) as *mut u16).write_unaligned(0);
    wow::put_ptr(out, h);
    0
}

/// Text als neues HSTRING an den Aufrufer geben
pub(super) unsafe fn give(s: &str, out: *mut u8) -> i32 {
    let w: Vec<u16> = s.encode_utf16().collect();
    create(w.as_ptr(), w.len() as u32, out)
}
pub(super) unsafe fn duplicate(h: usize, out: *mut u8) -> i32 {
    WindowsDuplicateString(h, out)
}
pub(super) unsafe fn delete(h: usize) {
    WindowsDeleteString(h);
}

unsafe extern "win64" fn WindowsCreateString(s: *const u16, len: u32, out: *mut u8) -> i32 {
    create(s, len, out)
}
/// Der Text muss mit einem Nullzeichen enden und so lange leben wie der Verweis
unsafe extern "win64" fn WindowsCreateStringReference(s: *const u16, len: u32, header: usize, out: *mut u8) -> i32 {
    if out.is_null() || header == 0 || (s.is_null() && len > 0) {
        return E_POINTER;
    }
    wow::put_ptr(out, 0);
    if len == 0 {
        return 0;
    }
    if s.add(len as usize).read_unaligned() != 0 {
        return 0x8000_0017_u32 as i32; // E_STRING_NOT_NULL_TERMINATED
    }
    field(header, 0).write_unaligned(REFERENCE);
    field(header, 1).write_unaligned(len);
    field(header, 2).write_unaligned(0);
    field(header, 3).write_unaligned(0);
    wow::put_ptr((header + PTR) as *mut u8, s as usize);
    wow::put_ptr(out, header);
    0
}
unsafe extern "win64" fn WindowsDuplicateString(h: usize, out: *mut u8) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    if owned(h) {
        count(h).fetch_add(1, Ordering::SeqCst);
        wow::put_ptr(out, h);
        return 0;
    }
    let (s, len) = text(h);
    create(s, len, out)
}
unsafe extern "win64" fn WindowsDeleteString(h: usize) -> i32 {
    if owned(h) && count(h).fetch_sub(1, Ordering::SeqCst) == 1 {
        heap::free(h as *mut u8);
    }
    0
}
unsafe extern "win64" fn WindowsGetStringRawBuffer(h: usize, len: *mut u32) -> *const u16 {
    let (s, n) = text(h);
    if !len.is_null() {
        len.write_unaligned(n);
    }
    s
}
unsafe extern "win64" fn WindowsGetStringLen(h: usize) -> u32 {
    text(h).1
}
extern "win64" fn WindowsIsStringEmpty(h: usize) -> i32 {
    (h == 0) as i32
}
/// Steht mitten im Text ein Nullzeichen? Dann sähe eine C-Funktion nur den Anfang.
unsafe extern "win64" fn WindowsStringHasEmbeddedNull(h: usize, out: *mut i32) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let (s, n) = text(h);
    out.write_unaligned((0..n as usize).any(|i| s.add(i).read_unaligned() == 0) as i32);
    0
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        WindowsCreateString,
        WindowsCreateStringReference,
        WindowsDuplicateString,
        WindowsDeleteString,
        WindowsGetStringRawBuffer,
        WindowsGetStringLen,
        WindowsIsStringEmpty,
        WindowsStringHasEmbeddedNull,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn anlegen_verweisen_verdoppeln() {
        let s: Vec<u16> = "Größe\0".encode_utf16().collect();
        // SAFETY: eigene Puffer passender Größe
        unsafe {
            let (mut a, mut b, mut c) = (0usize, 0usize, 0usize);
            assert_eq!(WindowsCreateString(s.as_ptr(), 5, &mut a as *mut usize as *mut u8), 0);
            assert_eq!(WindowsDuplicateString(a, &mut b as *mut usize as *mut u8), 0);
            assert_eq!(a, b);
            WindowsDeleteString(a);
            let mut n = 0;
            let p = WindowsGetStringRawBuffer(b, &mut n);
            assert_eq!(std::slice::from_raw_parts(p, n as usize), &s[..5]);
            WindowsDeleteString(b);
            let mut head = [0u64; 3];
            assert_eq!(WindowsCreateStringReference(s.as_ptr(), 5, head.as_mut_ptr() as usize, &mut c as *mut usize as *mut u8), 0);
            assert_eq!(WindowsGetStringRawBuffer(c, &mut n), s.as_ptr());
            assert_eq!(WindowsGetStringLen(0), 0);
        }
    }

    /// Aufbau aus cppwinrt: Kopf mit Zeiger bei 16, Zähler dahinter, dann der Text
    #[test]
    fn aufbau_wie_cppwinrt() {
        let s: Vec<u16> = "ab\0".encode_utf16().collect();
        // SAFETY: eigene Puffer; die Lesestellen liegen im angelegten Block
        unsafe {
            let mut a = 0usize;
            WindowsCreateString(s.as_ptr(), 2, &mut a as *mut usize as *mut u8);
            assert_eq!([*field(a, 0), *field(a, 1), *field(a, 6)], [0, 2, 1]);
            assert_eq!(*((a + 16) as *const usize), a + 28);
            assert_eq!(std::slice::from_raw_parts((a + 28) as *const u16, 3), &s[..]);
            WindowsDeleteString(a);
        }
    }
}
