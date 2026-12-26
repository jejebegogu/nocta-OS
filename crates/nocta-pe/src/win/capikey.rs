#![allow(non_snake_case)]
//! advapi32.dll, CryptoAPI: AES-Schlüssel erzeugen, ableiten, austauschen und benutzen.
//!
//! Quellen: Microsoft-Dokumentation „CryptGenKey“, „CryptDeriveKey“, „CryptImportKey“, „CryptExportKey“,
//! „CryptSetKeyParam“, „CryptGetKeyParam“, „CryptEncrypt“, „CryptDecrypt“, „CryptDuplicateKey“,
//! „CryptDestroyKey“ und „PLAINTEXTKEYBLOB“; FIPS 197 über das Paket `aes`.
//! Schlüssel leben nur im Speicher. RSA, RC4, DES und verschlüsselte Schlüsselblöcke gibt es nicht
//! (KI-PE-037).

use super::capi;
use crate::teb;
use aes::cipher::generic_array::GenericArray;
use aes::cipher::{BlockDecrypt, BlockEncrypt, KeyInit};
use std::collections::HashMap;
use std::sync::Mutex;

const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_MORE_DATA: u32 = 234;
const NTE_BAD_LEN: u32 = 0x8009_0004;
const NTE_BAD_DATA: u32 = 0x8009_0005;
const NTE_BAD_VER: u32 = 0x8009_0007;
const NTE_BAD_ALGID: u32 = 0x8009_0008;
const NTE_BAD_FLAGS: u32 = 0x8009_0009;
const NTE_BAD_TYPE: u32 = 0x8009_000A;
const NTE_BAD_KEY_STATE: u32 = 0x8009_000B;
const NTE_FAIL: u32 = 0x8009_0020;
const NTE_BAD_KEY: u32 = 0x8009_0003;

const PLAINTEXTKEYBLOB: u32 = 8;
const BLOB_VERSION: u8 = 2;
const CRYPT_EXPORTABLE: u32 = 1;
const MODE_CBC: u32 = 1;
const MODE_ECB: u32 = 2;
const BLOCK: usize = 16;

/// Länge des Schlüssels zu CALG_AES_128, CALG_AES_192 und CALG_AES_256
fn key_len(alg: u32) -> Option<usize> {
    match alg {
        0x660E => Some(16),
        0x660F => Some(24),
        0x6610 => Some(32),
        _ => None,
    }
}

#[derive(Clone)]
struct Key {
    alg: u32,
    bytes: Vec<u8>,
    exportable: bool,
    mode: u32,
    iv: [u8; BLOCK],
    /// Verkettung mitten in einer Folge von Aufrufen; beginnt nach dem letzten wieder beim IV
    chain: Option<[u8; BLOCK]>,
}
impl Key {
    fn new(alg: u32, bytes: Vec<u8>, flags: u32) -> Key {
        Key { alg, bytes, exportable: flags & CRYPT_EXPORTABLE != 0, mode: MODE_CBC, iv: [0; BLOCK], chain: None }
    }
    /// Ganze Blöcke an Ort und Stelle umrechnen
    fn run(&mut self, data: &mut [u8], encrypt: bool) {
        match self.bytes.len() {
            16 => self.blocks(&aes::Aes128::new(GenericArray::from_slice(&self.bytes)), data, encrypt),
            24 => self.blocks(&aes::Aes192::new(GenericArray::from_slice(&self.bytes)), data, encrypt),
            _ => self.blocks(&aes::Aes256::new(GenericArray::from_slice(&self.bytes)), data, encrypt),
        }
    }
    fn blocks<C>(&mut self, c: &C, data: &mut [u8], encrypt: bool)
    where
        C: BlockEncrypt + BlockDecrypt + aes::cipher::BlockSizeUser<BlockSize = aes::cipher::consts::U16>,
    {
        let cbc = self.mode == MODE_CBC;
        let mut chain = self.chain.unwrap_or(self.iv);
        let mix = |b: &mut [u8], with: &[u8; BLOCK]| b.iter_mut().zip(with).for_each(|(b, w)| *b ^= w);
        for b in data.chunks_exact_mut(BLOCK) {
            if encrypt {
                if cbc {
                    mix(b, &chain);
                }
                c.encrypt_block(GenericArray::from_mut_slice(b));
                chain.copy_from_slice(b);
            } else {
                let mut next = [0; BLOCK];
                next.copy_from_slice(b);
                c.decrypt_block(GenericArray::from_mut_slice(b));
                if cbc {
                    mix(b, &chain);
                }
                chain = next;
            }
        }
        self.chain = Some(chain);
    }
}

static KEYS: Mutex<(usize, Option<HashMap<usize, Key>>)> = Mutex::new((0x7C00, None));

fn answer(r: Result<(), u32>) -> i32 {
    match r {
        Ok(()) => 1,
        Err(e) => {
            teb::set_last_error(e);
            0
        }
    }
}
fn with_key(h: usize, f: impl FnOnce(&mut Key) -> Result<(), u32>) -> i32 {
    let mut g = KEYS.lock().unwrap();
    let key = g.1.get_or_insert_with(HashMap::new).get_mut(&h);
    answer(key.ok_or(ERROR_INVALID_HANDLE).and_then(f))
}
/// Schlüssel ablegen und sein Handle ausgeben
unsafe fn keep(key: Key, out: *mut u8) -> i32 {
    if out.is_null() {
        return answer(Err(ERROR_INVALID_PARAMETER));
    }
    let mut g = KEYS.lock().unwrap();
    g.0 += 4;
    let h = g.0;
    g.1.get_or_insert_with(HashMap::new).insert(h, key);
    crate::wow::put_ptr(out, h);
    1
}
/// Ergebnis nach den Regeln der CryptoAPI ausgeben: Länge immer, Daten nur mit Puffer
unsafe fn give(v: &[u8], out: *mut u8, len: *mut u32) -> Result<(), u32> {
    if len.is_null() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let room = len.read_unaligned() as usize;
    len.write_unaligned(v.len() as u32);
    if out.is_null() {
        return Ok(());
    }
    if room < v.len() {
        return Err(ERROR_MORE_DATA);
    }
    std::ptr::copy_nonoverlapping(v.as_ptr(), out, v.len());
    Ok(())
}

unsafe extern "win64" fn CryptGenKey(prov: usize, alg: u32, flags: u32, out: *mut u8) -> i32 {
    if !capi::known(prov) {
        return answer(Err(ERROR_INVALID_HANDLE));
    }
    let Some(n) = key_len(alg) else { return answer(Err(NTE_BAD_ALGID)) };
    // Die obere Hälfte verlangt eine Schlüssellänge, die bei AES feststeht
    if flags >> 16 != 0 && flags >> 16 != 8 * n as u32 {
        return answer(Err(NTE_BAD_FLAGS));
    }
    let mut bytes = vec![0; n];
    if !capi::random(&mut bytes) {
        return answer(Err(NTE_FAIL));
    }
    keep(Key::new(alg, bytes, flags), out)
}

/// Schlüssel aus einem Hash, wie unter „CryptDeriveKey“ beschrieben: Reicht er nicht oder stammt er
/// nicht aus der SHA-2-Familie, wird er über zwei Füllmuster verlängert.
fn derive(value: &[u8], sha2: bool, n: usize, hash: impl Fn(&[u8]) -> Vec<u8>) -> Vec<u8> {
    if sha2 && value.len() >= n {
        return value[..n].to_vec();
    }
    let half = |fill: u8| {
        let mut b = [fill; 64];
        b.iter_mut().zip(value).for_each(|(b, v)| *b ^= v);
        hash(&b)
    };
    let mut v = [half(0x36), half(0x5C)].concat();
    v.truncate(n);
    v
}
unsafe extern "win64" fn CryptDeriveKey(prov: usize, alg: u32, hash: usize, flags: u32, out: *mut u8) -> i32 {
    if !capi::known(prov) {
        return answer(Err(ERROR_INVALID_HANDLE));
    }
    let Some(n) = key_len(alg) else { return answer(Err(NTE_BAD_ALGID)) };
    let Some((kind, value)) = capi::hash_value(hash) else { return answer(Err(ERROR_INVALID_HANDLE)) };
    const SHA2: std::ops::RangeInclusive<u32> = 0x800C..=0x800E;
    let bytes = derive(&value, SHA2.contains(&kind), n, |b| capi::hash_of(kind, b));
    if bytes.len() < n {
        return answer(Err(NTE_BAD_LEN));
    }
    keep(Key::new(alg, bytes, flags), out)
}

/// Aufbau: Art, Fassung, zwei Nullbytes, Algorithmus, Länge des Schlüssels, Schlüssel
unsafe extern "win64" fn CryptImportKey(prov: usize, blob: *const u8, len: u32, _wrap: usize, flags: u32, out: *mut u8) -> i32 {
    if !capi::known(prov) {
        return answer(Err(ERROR_INVALID_HANDLE));
    }
    if blob.is_null() || len < 12 {
        return answer(Err(NTE_BAD_DATA));
    }
    let b = std::slice::from_raw_parts(blob, len as usize);
    let word = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let r = if b[0] as u32 != PLAINTEXTKEYBLOB {
        Err(NTE_BAD_TYPE)
    } else if b[1] != BLOB_VERSION {
        Err(NTE_BAD_VER)
    } else {
        key_len(word(4)).ok_or(NTE_BAD_ALGID)
    };
    match r {
        Ok(n) if word(8) as usize == n && b.len() >= 12 + n => keep(Key::new(word(4), b[12..12 + n].to_vec(), flags), out),
        Ok(_) => answer(Err(NTE_BAD_DATA)),
        Err(e) => answer(Err(e)),
    }
}
unsafe extern "win64" fn CryptExportKey(h: usize, wrap: usize, kind: u32, flags: u32, out: *mut u8, len: *mut u32) -> i32 {
    with_key(h, |k| {
        if kind != PLAINTEXTKEYBLOB || wrap != 0 {
            return Err(NTE_BAD_TYPE);
        }
        if flags != 0 {
            return Err(NTE_BAD_FLAGS);
        }
        if !k.exportable {
            return Err(NTE_BAD_KEY_STATE);
        }
        let mut v = vec![PLAINTEXTKEYBLOB as u8, BLOB_VERSION, 0, 0];
        v.extend(k.alg.to_le_bytes());
        v.extend((k.bytes.len() as u32).to_le_bytes());
        v.extend(&k.bytes);
        give(&v, out, len)
    })
}
unsafe extern "win64" fn CryptDuplicateKey(h: usize, _reserved: usize, _flags: u32, out: *mut u8) -> i32 {
    let mut copy = None;
    let ok = with_key(h, |k| {
        copy = Some(k.clone());
        Ok(())
    });
    copy.map_or(ok, |k| keep(k, out))
}
extern "win64" fn CryptDestroyKey(h: usize) -> i32 {
    let gone = KEYS.lock().unwrap().1.get_or_insert_with(HashMap::new).remove(&h);
    answer(gone.map(|_| ()).ok_or(ERROR_INVALID_HANDLE))
}

const KP_IV: u32 = 1;
const KP_PADDING: u32 = 3;
const KP_MODE: u32 = 4;
const KP_PERMISSIONS: u32 = 6;
const KP_ALGID: u32 = 7;
const KP_BLOCKLEN: u32 = 8;
const KP_KEYLEN: u32 = 9;
const PKCS5_PADDING: u32 = 1;

unsafe extern "win64" fn CryptSetKeyParam(h: usize, what: u32, data: *const u8, _flags: u32) -> i32 {
    with_key(h, |k| {
        if data.is_null() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        match what {
            KP_IV => std::ptr::copy_nonoverlapping(data, k.iv.as_mut_ptr(), BLOCK),
            KP_MODE => match (data as *const u32).read_unaligned() {
                m @ (MODE_CBC | MODE_ECB) => k.mode = m,
                _ => return Err(NTE_BAD_ALGID), // OFB, CFB und CTS gibt es nicht
            },
            KP_PADDING if (data as *const u32).read_unaligned() == PKCS5_PADDING => {}
            _ => return Err(NTE_BAD_TYPE),
        }
        k.chain = None;
        Ok(())
    })
}
unsafe extern "win64" fn CryptGetKeyParam(h: usize, what: u32, out: *mut u8, len: *mut u32, _flags: u32) -> i32 {
    with_key(h, |k| {
        // CRYPT_ENCRYPT, CRYPT_DECRYPT, CRYPT_READ, CRYPT_WRITE und nach Wunsch CRYPT_EXPORT
        let rights = 0x1 | 0x2 | 0x8 | 0x10 | if k.exportable { 0x4 } else { 0 };
        let v = match what {
            KP_IV => return give(&k.iv, out, len),
            KP_PADDING => PKCS5_PADDING,
            KP_MODE => k.mode,
            KP_PERMISSIONS => rights,
            KP_ALGID => k.alg,
            KP_BLOCKLEN => 8 * BLOCK as u32,
            KP_KEYLEN => 8 * k.bytes.len() as u32,
            _ => return Err(NTE_BAD_TYPE),
        };
        give(&v.to_le_bytes(), out, len)
    })
}

/// Der letzte Aufruf füllt auf ganze Blöcke auf (PKCS #5, immer mindestens ein Byte), alle davor
/// müssen selbst ganze Blöcke liefern.
unsafe extern "win64" fn CryptEncrypt(h: usize, hash: usize, last: i32, _flags: u32, data: *mut u8, len: *mut u32, room: u32) -> i32 {
    with_key(h, |k| {
        if len.is_null() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        let n = len.read_unaligned() as usize;
        if last == 0 && n % BLOCK != 0 {
            return Err(NTE_BAD_LEN);
        }
        let need = if last != 0 { (n / BLOCK + 1) * BLOCK } else { n };
        len.write_unaligned(need as u32);
        if data.is_null() {
            return Ok(());
        }
        if (room as usize) < need {
            return Err(ERROR_MORE_DATA);
        }
        let b = std::slice::from_raw_parts_mut(data, need);
        if hash != 0 && !capi::feed(hash, &b[..n]) {
            return Err(NTE_BAD_KEY);
        }
        b[n..].fill((need - n) as u8);
        k.run(b, true);
        if last != 0 {
            k.chain = None;
        }
        Ok(())
    })
}
unsafe extern "win64" fn CryptDecrypt(h: usize, hash: usize, last: i32, _flags: u32, data: *mut u8, len: *mut u32) -> i32 {
    with_key(h, |k| {
        if len.is_null() || data.is_null() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        let n = len.read_unaligned() as usize;
        if n % BLOCK != 0 || (last != 0 && n == 0) {
            return Err(NTE_BAD_LEN);
        }
        let b = std::slice::from_raw_parts_mut(data, n);
        k.run(b, false);
        let mut left = n;
        if last != 0 {
            k.chain = None;
            let fill = b[n - 1] as usize;
            if fill == 0 || fill > BLOCK || b[n - fill..].iter().any(|x| *x as usize != fill) {
                return Err(NTE_BAD_DATA);
            }
            left -= fill;
        }
        if hash != 0 && !capi::feed(hash, &b[..left]) {
            return Err(NTE_BAD_KEY);
        }
        len.write_unaligned(left as u32);
        Ok(())
    })
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        CryptGenKey,
        CryptDeriveKey,
        CryptImportKey,
        CryptExportKey,
        CryptDuplicateKey,
        CryptDestroyKey,
        CryptSetKeyParam,
        CryptGetKeyParam,
        CryptEncrypt,
        CryptDecrypt,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
    }

    /// Beispiele aus NIST SP 800-38A, Anhang F (ECB und CBC mit AES-128 und AES-256)
    #[test]
    fn nist_vectors() {
        let plain = hex("6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51");
        let k128 = hex("2b7e151628aed2a6abf7158809cf4f3c");
        let k256 = hex("603deb1015ca71be2b73aef0857d77811f352c073b6108d72d9810a30914dff4");
        let cases = [
            (0x660E, &k128, MODE_ECB, "3ad77bb40d7a3660a89ecaf32466ef97f5d3d58503b9699de785895a96fdbaaf"),
            (0x660E, &k128, MODE_CBC, "7649abac8119b246cee98e9b12e9197d5086cb9b507219ee95db113a917678b2"),
            (0x6610, &k256, MODE_CBC, "f58c4c04d6e5f1ba779eabfb5f7bfbd69cfc4e967edb808d679f777bc6702c7d"),
        ];
        for (alg, bytes, mode, want) in cases {
            let mut k = Key::new(alg, bytes.clone(), 0);
            k.mode = mode;
            k.iv.copy_from_slice(&hex("000102030405060708090a0b0c0d0e0f"));
            let mut b = plain.clone();
            // In zwei Aufrufen: Die Verkettung läuft weiter
            k.run(&mut b[..16], true);
            k.run(&mut b[16..], true);
            assert_eq!(b, hex(want));
            k.chain = None;
            k.run(&mut b, false);
            assert_eq!(b, plain);
        }
    }
}
