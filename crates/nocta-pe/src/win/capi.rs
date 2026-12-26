#![allow(non_snake_case)]
//! advapi32.dll, CryptoAPI-Grundlagen: Anbieterkontexte, Zufallszahlen und Hashes.
//!
//! Quellen: Microsoft-Dokumentation „CryptAcquireContextA/W“, „CryptReleaseContext“,
//! „CryptContextAddRef“, „CryptGenRandom“, „CryptCreateHash“, „CryptHashData“,
//! „CryptGetHashParam“, „CryptDuplicateHash“.
//! Ein Kontext ist hier nur ein Zähler-Eintrag: Schlüsselcontainer der alten
//! CryptoAPI gibt es noch nicht (KI-PE-037), Schlüssel im Speicher stehen in capikey.rs. CRYPT_DELETEKEYSET meldet Erfolg ohne Wirkung,
//! weil nie ein Container angelegt wird.

use super::hashes::Hasher;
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

// ---- Hashes -----------------------------------------------------------------------------------

const NTE_BAD_ALGID: u32 = 0x8009_0008;
const NTE_BAD_HASH_STATE: u32 = 0x8009_000C;
const NTE_BAD_TYPE: u32 = 0x8009_000A;

/// Handle → Rechenwerk (`None`, sobald der Wert abgeholt wurde), Algorithmus und Ergebnis
struct Hash {
    state: Option<Hasher>,
    alg: u32,
    len: usize,
    value: Vec<u8>,
}
static HASHES: Mutex<(usize, Option<HashMap<usize, Hash>>)> = Mutex::new((0x6C00, None));

fn new_hash(h: Hash, out: *mut usize) -> i32 {
    let mut g = HASHES.lock().unwrap();
    g.0 += 4;
    let id = g.0;
    g.1.get_or_insert_with(HashMap::new).insert(id, h);
    // SAFETY: Ausgabezeiger vom Programm, vom Aufrufer geprüft
    unsafe { crate::wow::put_ptr(out as *mut u8, id) };
    1
}
fn with_hash(h: usize, f: impl FnOnce(&mut Hash) -> Result<(), u32>) -> i32 {
    let r = match HASHES.lock().unwrap().1.get_or_insert_with(HashMap::new).get_mut(&h) {
        Some(x) => f(x),
        None => Err(ERROR_INVALID_HANDLE),
    };
    match r {
        Ok(()) => 1,
        Err(e) => {
            teb::set_last_error(e);
            0
        }
    }
}

/// MD5, SHA-1, SHA-256/384/512 ohne Schlüssel; HMAC über diese Schnittstelle gibt es nicht
extern "win64" fn CryptCreateHash(prov: usize, alg: u32, key: usize, _flags: u32, out: *mut usize) -> i32 {
    if with_ctx(prov, |_| true) == 0 {
        return 0;
    }
    match Hasher::by_alg_id(alg) {
        Some(h) if key == 0 && !out.is_null() => {
            let len = h.len();
            new_hash(Hash { state: Some(h), alg, len, value: Vec::new() }, out)
        }
        _ => {
            teb::set_last_error(NTE_BAD_ALGID);
            0
        }
    }
}
unsafe extern "win64" fn CryptHashData(h: usize, data: *const u8, len: u32, _flags: u32) -> i32 {
    with_hash(h, |x| {
        let s = x.state.as_mut().ok_or(NTE_BAD_HASH_STATE)?;
        if len > 0 {
            // SAFETY: Daten laut Aufrufer len Bytes lang
            s.update(std::slice::from_raw_parts(data, len as usize));
        }
        Ok(())
    })
}
/// HP_ALGID 1, HP_HASHVAL 2 (schließt den Hash ab), HP_HASHSIZE 4
unsafe extern "win64" fn CryptGetHashParam(h: usize, param: u32, out: *mut u8, len: *mut u32, _flags: u32) -> i32 {
    with_hash(h, |x| {
        let v = match param {
            1 => x.alg.to_le_bytes().to_vec(),
            4 => (x.len as u32).to_le_bytes().to_vec(),
            2 => {
                // Die reine Größenabfrage schließt noch nicht ab
                if out.is_null() {
                    vec![0; x.len]
                } else {
                    if let Some(s) = x.state.take() {
                        x.value = s.finish();
                    }
                    x.value.clone()
                }
            }
            _ => return Err(NTE_BAD_TYPE),
        };
        if len.is_null() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        let cap = len.read_unaligned() as usize;
        len.write_unaligned(v.len() as u32);
        if out.is_null() {
            return Ok(());
        }
        if cap < v.len() {
            return Err(234); // ERROR_MORE_DATA
        }
        // SAFETY: Puffer laut Aufrufer mindestens cap Bytes groß
        std::ptr::copy_nonoverlapping(v.as_ptr(), out, v.len());
        Ok(())
    })
}
extern "win64" fn CryptDuplicateHash(h: usize, _res: usize, _flags: u32, out: *mut usize) -> i32 {
    let mut copy = None;
    if with_hash(h, |x| {
        copy = Some(Hash { state: x.state.clone(), alg: x.alg, len: x.len, value: x.value.clone() });
        Ok(())
    }) == 0
    {
        return 0;
    }
    new_hash(copy.unwrap(), out)
}
extern "win64" fn CryptDestroyHash(h: usize) -> i32 {
    if HASHES.lock().unwrap().1.get_or_insert_with(HashMap::new).remove(&h).is_none() {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return 0;
    }
    1
}

/// Gibt es diesen Anbieterkontext?
pub(super) fn known(prov: usize) -> bool {
    with_ctx(prov, |_| true) != 0
}
/// Algorithmus und Ergebnis eines Hashes; schließt ihn ab
pub(super) fn hash_value(h: usize) -> Option<(u32, Vec<u8>)> {
    let mut found = None;
    with_hash(h, |x| {
        if let Some(s) = x.state.take() {
            x.value = s.finish();
        }
        found = Some((x.alg, x.value.clone()));
        Ok(())
    });
    found
}
/// Daten in einem Zug mit diesem Algorithmus hashen (leer, wenn es ihn nicht gibt)
pub(super) fn hash_of(alg: u32, data: &[u8]) -> Vec<u8> {
    let Some(mut h) = Hasher::by_alg_id(alg) else { return Vec::new() };
    h.update(data);
    h.finish()
}
/// Weitere Daten in einen offenen Hash geben
pub(super) fn feed(h: usize, data: &[u8]) -> bool {
    with_hash(h, |x| {
        x.state.as_mut().ok_or(NTE_BAD_HASH_STATE)?.update(data);
        Ok(())
    }) != 0
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        CryptAcquireContextW,
        CryptAcquireContextA,
        CryptReleaseContext,
        CryptContextAddRef,
        CryptGenRandom,
        CryptCreateHash,
        CryptHashData,
        CryptGetHashParam,
        CryptDuplicateHash,
        CryptDestroyHash
    ]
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
