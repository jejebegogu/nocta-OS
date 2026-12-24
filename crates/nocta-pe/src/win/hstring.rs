#![allow(non_snake_case)]
//! combase.dll: Zeichenketten der Windows-Laufzeit (HSTRING).
//!
//! Quellen: Microsoft-Dokumentation zu WindowsCreateString, WindowsCreateStringReference,
//! WindowsDuplicateString, WindowsDeleteString, WindowsGetStringRawBuffer, WindowsGetStringLen.
//!
//! Ein HSTRING ist undurchsichtig; NULL steht für die leere Zeichenkette. Verweise
//! (…StringReference) liegen im HSTRING_HEADER des Programms und werden nicht freigegeben.

use super::heap;
use crate::wow;

const E_POINTER: i32 = 0x8000_4003_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;

/// Kopf vor dem Text: Art, Länge, Zähler. Beim Verweis liegt er im HSTRING_HEADER (mindestens
/// 20 Byte), dahinter der Zeiger auf den fremden Text.
const REFERENCE: u32 = 1;
const OWNED: u32 = 2;
const HEAD: usize = 12;

unsafe fn field(h: usize, i: usize) -> *mut u32 {
    (h as *mut u32).add(i)
}
unsafe fn text(h: usize) -> (*const u16, u32) {
    static EMPTY: u16 = 0;
    if h == 0 {
        return (&EMPTY, 0);
    }
    let len = field(h, 1).read_unaligned();
    if field(h, 0).read_unaligned() == REFERENCE {
        (wow::get_ptr((h + HEAD) as *const u8) as *const u16, len)
    } else {
        ((h + HEAD) as *const u16, len)
    }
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
    let h = heap::malloc(HEAD + 2 * n + 2) as usize;
    if h == 0 {
        return E_OUTOFMEMORY;
    }
    for (i, v) in [OWNED, len, 1].into_iter().enumerate() {
        field(h, i).write_unaligned(v);
    }
    std::ptr::copy_nonoverlapping(s as *const u8, (h + HEAD) as *mut u8, 2 * n);
    ((h + HEAD + 2 * n) as *mut u16).write_unaligned(0);
    wow::put_ptr(out, h);
    0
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
    wow::put_ptr((header + HEAD) as *mut u8, s as usize);
    wow::put_ptr(out, header);
    0
}
unsafe extern "win64" fn WindowsDuplicateString(h: usize, out: *mut u8) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    if h != 0 && field(h, 0).read_unaligned() == OWNED {
        // Zähler ist ausgerichtet: malloc liefert 16-Byte-Grenzen
        (*(field(h, 2) as *const std::sync::atomic::AtomicU32)).fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        wow::put_ptr(out, h);
        return 0;
    }
    let (s, len) = text(h);
    create(s, len, out)
}
unsafe extern "win64" fn WindowsDeleteString(h: usize) -> i32 {
    if h != 0
        && field(h, 0).read_unaligned() == OWNED
        && (*(field(h, 2) as *const std::sync::atomic::AtomicU32)).fetch_sub(1, std::sync::atomic::Ordering::SeqCst) == 1
    {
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
}
