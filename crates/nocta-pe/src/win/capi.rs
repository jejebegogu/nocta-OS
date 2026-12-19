#![allow(non_snake_case)]
//! advapi32.dll, CryptoAPI-Grundlagen: Anbieterkontexte und Zufallszahlen.
//!
//! Quellen: Microsoft-Dokumentation „CryptAcquireContextA/W“, „CryptReleaseContext“,
//! „CryptContextAddRef“, „CryptGenRandom“.
//! Ein Kontext ist hier nur ein Zähler-Eintrag: Schlüsselcontainer, Schlüssel und Hashes der alten
//! CryptoAPI gibt es noch nicht (KI-PE-037). CRYPT_DELETEKEYSET meldet Erfolg ohne Wirkung,
//! weil nie ein Container angelegt wird.

use crate::teb;
use std::collections::HashMap;
use std::io::Read;
use std::sync::Mutex;

const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INVALID_HANDLE: u32 = 6;
const NTE_FAIL: u32 = 0x8009_0020;
const CRYPT_DELETEKEYSET: u32 = 0x10;

/// Handle → Referenzzähler
static CTX: Mutex<(usize, Option<HashMap<usize, u32>>)> = Mutex::new((0x5C00, None));

fn acquire(out: *mut usize, flags: u32) -> i32 {
    if out.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    if flags & CRYPT_DELETEKEYSET != 0 {
        // SAFETY: Ausgabezeiger vom Programm, oben geprüft.
        unsafe { crate::wow::put_ptr(out as *mut u8, 0) };
        return 1;
    }
    let mut g = CTX.lock().unwrap();
    g.0 += 4;
    let h = g.0;
    g.1.get_or_insert_with(HashMap::new).insert(h, 1);
    // SAFETY: wie oben.
    unsafe { crate::wow::put_ptr(out as *mut u8, h) };
    1
}

extern "win64" fn CryptAcquireContextW(out: *mut usize, _container: *const u16, _prov: *const u16, _ty: u32, flags: u32) -> i32 {
    acquire(out, flags)
}

extern "win64" fn CryptAcquireContextA(out: *mut usize, _container: *const u8, _prov: *const u8, _ty: u32, flags: u32) -> i32 {
    acquire(out, flags)
}

fn with_ctx(h: usize, f: impl FnOnce(&mut HashMap<usize, u32>) -> bool) -> i32 {
    let mut g = CTX.lock().unwrap();
    let m = g.1.get_or_insert_with(HashMap::new);
    if !m.contains_key(&h) {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return 0;
    }
    f(m) as i32
}

extern "win64" fn CryptReleaseContext(h: usize, _flags: u32) -> i32 {
    with_ctx(h, |m| {
        let n = m.get_mut(&h).unwrap();
        *n -= 1;
        if *n == 0 {
            m.remove(&h);
        }
        true
    })
}

extern "win64" fn CryptContextAddRef(h: usize, _reserved: usize, _flags: u32) -> i32 {
    with_ctx(h, |m| {
        *m.get_mut(&h).unwrap() += 1;
        true
    })
}

pub(super) fn random(buf: &mut [u8]) -> bool {
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(buf)).is_ok()
}

unsafe extern "win64" fn CryptGenRandom(h: usize, len: u32, buf: *mut u8) -> i32 {
    if with_ctx(h, |_| true) == 0 {
        return 0;
    }
    if len == 0 {
        return 1;
    }
    if buf.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: Puffer laut Aufrufer len Bytes groß.
    if random(std::slice::from_raw_parts_mut(buf, len as usize)) {
        1
    } else {
        teb::set_last_error(NTE_FAIL);
        0
    }
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![CryptAcquireContextW, CryptAcquireContextA, CryptReleaseContext, CryptContextAddRef, CryptGenRandom]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kontext_und_zufall() {
        let mut h = 0usize;
        assert_eq!(acquire(&mut h, 0), 1);
        assert_ne!(h, 0);
        let mut b = [0u8; 32];
        // SAFETY: Puffer auf dem Stack.
        assert_eq!(unsafe { CryptGenRandom(h, 32, b.as_mut_ptr()) }, 1);
        assert_ne!(b, [0u8; 32]);
        assert_eq!(CryptContextAddRef(h, 0, 0), 1);
        assert_eq!(CryptReleaseContext(h, 0), 1);
        assert_eq!(CryptReleaseContext(h, 0), 1);
        assert_eq!(CryptReleaseContext(h, 0), 0);
    }
}
