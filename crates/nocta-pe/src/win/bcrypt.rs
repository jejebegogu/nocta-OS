#![allow(non_snake_case)]
//! bcrypt.dll (CNG): ECDSA mit der Kurve P-256 und Zufallszahlen.
//!
//! Umfang nach Bedarf echter Programme (Inno Setup prüft damit seine `.issig`-Signaturen):
//! Algorithmus „ECDSA_P256“ öffnen, Schlüssel erzeugen, als ECCPUBLICBLOB/ECCPRIVATEBLOB
//! ein- und ausführen, Hashwerte signieren und Signaturen prüfen; dazu BCryptGenRandom.
//! Die Kurvenarithmetik kommt aus der Rust-Bibliothek `p256` (RustCrypto, D-031).
//! Schlüsselformat laut Microsoft-Doku „BCRYPT_ECCKEY_BLOB“: dwMagic, cbKey, dann X, Y (und d).
//! Signaturen sind wie unter Windows r‖s (je 32 Byte, big-endian).
//! Andere Algorithmen liefern STATUS_NOT_FOUND mit Meldung statt einer Attrappe.

use super::fs::str_w;
use crate::wow;
use p256::ecdsa::signature::hazmat::{PrehashSigner, PrehashVerifier};
use p256::ecdsa::{Signature, SigningKey, VerifyingKey};
use std::collections::HashMap;
use std::io::Read;
use std::sync::Mutex;

type NtStatus = u32;
const STATUS_SUCCESS: NtStatus = 0;
const STATUS_INVALID_HANDLE: NtStatus = 0xC000_0008;
const STATUS_INVALID_PARAMETER: NtStatus = 0xC000_000D;
const STATUS_BUFFER_TOO_SMALL: NtStatus = 0xC000_0023;
const STATUS_NOT_SUPPORTED: NtStatus = 0xC000_00BB;
const STATUS_NOT_FOUND: NtStatus = 0xC000_0225;
const STATUS_INVALID_SIGNATURE: NtStatus = 0xC000_A000;

const ECS1_PUBLIC_P256: u32 = 0x3153_4345;
const ECS2_PRIVATE_P256: u32 = 0x3253_4345;
const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x2;

enum Obj {
    /// Geöffneter Algorithmus (nur ECDSA_P256 bzw. RNG)
    Alg(&'static str),
    /// Schlüssel: privat (signieren und prüfen) oder nur öffentlich
    Private(SigningKey),
    Public(VerifyingKey),
    /// Von BCryptGenerateKeyPair erzeugt, vor BCryptFinalizeKeyPair
    Pending(SigningKey),
}

struct Table {
    next: usize,
    objs: HashMap<usize, Obj>,
}

static TABLE: std::sync::LazyLock<Mutex<Table>> = std::sync::LazyLock::new(|| Mutex::new(Table { next: 0xB_C000, objs: HashMap::new() }));

fn insert(o: Obj) -> usize {
    let mut t = TABLE.lock().unwrap();
    let h = t.next;
    t.next += 4;
    t.objs.insert(h, o);
    h
}

fn random_bytes(buf: &mut [u8]) -> bool {
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(buf)).is_ok()
}

/// Neuer privater Schlüssel aus Zufallszahlen (Werte außerhalb der Gruppenordnung verwerfen)
fn random_key() -> Option<SigningKey> {
    for _ in 0..16 {
        let mut b = [0u8; 32];
        if !random_bytes(&mut b) {
            return None;
        }
        if let Ok(k) = SigningKey::from_bytes(&b.into()) {
            return Some(k);
        }
    }
    None
}

fn blob_type(p: *const u16) -> Option<String> {
    if p.is_null() {
        return None;
    }
    // SAFETY: nullterminierte Zeichenkette des Programms
    unsafe { str_w(p) }
}

unsafe extern "win64" fn BCryptOpenAlgorithmProvider(out: *mut u8, alg: *const u16, _impl: *const u16, _flags: u32) -> NtStatus {
    if out.is_null() || alg.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    let name = str_w(alg).unwrap_or_default();
    let id: &'static str = match name.to_ascii_uppercase().as_str() {
        "ECDSA_P256" => "ECDSA_P256",
        "RNG" => "RNG",
        _ => {
            eprintln!("nocta-pe: bcrypt-Algorithmus „{name}“ wird nicht unterstützt (nur ECDSA_P256, RNG)");
            return STATUS_NOT_FOUND;
        }
    };
    wow::put_ptr(out, insert(Obj::Alg(id)));
    STATUS_SUCCESS
}

fn close(h: usize) -> NtStatus {
    match TABLE.lock().unwrap().objs.remove(&h) {
        Some(_) => STATUS_SUCCESS,
        None => STATUS_INVALID_HANDLE,
    }
}

extern "win64" fn BCryptCloseAlgorithmProvider(h: usize, _flags: u32) -> NtStatus {
    close(h)
}
extern "win64" fn BCryptDestroyKey(h: usize) -> NtStatus {
    close(h)
}

fn is_ecdsa(alg: usize) -> bool {
    matches!(TABLE.lock().unwrap().objs.get(&alg), Some(Obj::Alg("ECDSA_P256")))
}

unsafe extern "win64" fn BCryptGenerateKeyPair(alg: usize, out: *mut u8, bits: u32, _flags: u32) -> NtStatus {
    if out.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    if !is_ecdsa(alg) {
        return STATUS_INVALID_HANDLE;
    }
    if bits != 256 {
        return STATUS_NOT_SUPPORTED;
    }
    let Some(k) = random_key() else { return STATUS_NOT_SUPPORTED };
    wow::put_ptr(out, insert(Obj::Pending(k)));
    STATUS_SUCCESS
}

extern "win64" fn BCryptFinalizeKeyPair(key: usize, _flags: u32) -> NtStatus {
    let mut t = TABLE.lock().unwrap();
    match t.objs.remove(&key) {
        Some(Obj::Pending(k)) => {
            t.objs.insert(key, Obj::Private(k));
            STATUS_SUCCESS
        }
        Some(o) => {
            t.objs.insert(key, o);
            STATUS_INVALID_HANDLE
        }
        None => STATUS_INVALID_HANDLE,
    }
}

/// BCRYPT_ECCKEY_BLOB einlesen
fn parse_blob(kind: &str, b: &[u8]) -> Result<Obj, NtStatus> {
    if b.len() < 8 {
        return Err(STATUS_INVALID_PARAMETER);
    }
    let magic = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let len = u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize;
    if len != 32 {
        return Err(STATUS_NOT_SUPPORTED);
    }
    let (x, y) = (b.get(8..40).ok_or(STATUS_INVALID_PARAMETER)?, b.get(40..72).ok_or(STATUS_INVALID_PARAMETER)?);
    let point = p256::EncodedPoint::from_affine_coordinates(x.into(), y.into(), false);
    let vk = VerifyingKey::from_encoded_point(&point).map_err(|_| STATUS_INVALID_PARAMETER)?;
    match (kind, magic) {
        ("ECCPUBLICBLOB", ECS1_PUBLIC_P256) => Ok(Obj::Public(vk)),
        ("ECCPRIVATEBLOB", ECS2_PRIVATE_P256) => {
            let d = b.get(72..104).ok_or(STATUS_INVALID_PARAMETER)?;
            let sk = SigningKey::from_bytes(d.into()).map_err(|_| STATUS_INVALID_PARAMETER)?;
            // Öffentlicher Teil muss zum privaten passen
            if *sk.verifying_key() != vk {
                return Err(STATUS_INVALID_PARAMETER);
            }
            Ok(Obj::Private(sk))
        }
        _ => Err(STATUS_INVALID_PARAMETER),
    }
}

/// BCRYPT_ECCKEY_BLOB erzeugen
fn make_blob(kind: &str, o: &Obj) -> Result<Vec<u8>, NtStatus> {
    let (vk, sk) = match o {
        Obj::Private(k) => (*k.verifying_key(), Some(k)),
        Obj::Public(v) => (*v, None),
        _ => return Err(STATUS_INVALID_HANDLE),
    };
    let p = vk.to_encoded_point(false);
    let (Some(x), Some(y)) = (p.x(), p.y()) else { return Err(STATUS_INVALID_PARAMETER) };
    let magic = match (kind, sk) {
        ("ECCPUBLICBLOB", _) => ECS1_PUBLIC_P256,
        ("ECCPRIVATEBLOB", Some(_)) => ECS2_PRIVATE_P256,
        ("ECCPRIVATEBLOB", None) => return Err(STATUS_INVALID_PARAMETER),
        _ => return Err(STATUS_NOT_SUPPORTED),
    };
    let mut v = Vec::with_capacity(104);
    v.extend_from_slice(&magic.to_le_bytes());
    v.extend_from_slice(&32u32.to_le_bytes());
    v.extend_from_slice(x);
    v.extend_from_slice(y);
    if magic == ECS2_PRIVATE_P256 {
        v.extend_from_slice(&sk.unwrap().to_bytes());
    }
    Ok(v)
}

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn BCryptImportKeyPair(
    alg: usize,
    _import_key: usize,
    kind: *const u16,
    out: *mut u8,
    input: *const u8,
    len: u32,
    _flags: u32,
) -> NtStatus {
    if out.is_null() || input.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    if !is_ecdsa(alg) {
        return STATUS_INVALID_HANDLE;
    }
    let Some(kind) = blob_type(kind) else { return STATUS_INVALID_PARAMETER };
    match parse_blob(&kind, std::slice::from_raw_parts(input, len as usize)) {
        Ok(o) => {
            wow::put_ptr(out, insert(o));
            STATUS_SUCCESS
        }
        Err(e) => e,
    }
}

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn BCryptExportKey(
    key: usize,
    _export_key: usize,
    kind: *const u16,
    out: *mut u8,
    cap: u32,
    result: *mut u32,
    _flags: u32,
) -> NtStatus {
    let Some(kind) = blob_type(kind) else { return STATUS_INVALID_PARAMETER };
    if result.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    let blob = {
        let t = TABLE.lock().unwrap();
        let Some(o) = t.objs.get(&key) else { return STATUS_INVALID_HANDLE };
        make_blob(&kind, o)
    };
    let blob = match blob {
        Ok(b) => b,
        Err(e) => return e,
    };
    *result = blob.len() as u32;
    if out.is_null() {
        return STATUS_SUCCESS;
    }
    if (cap as usize) < blob.len() {
        return STATUS_BUFFER_TOO_SMALL;
    }
    std::ptr::copy_nonoverlapping(blob.as_ptr(), out, blob.len());
    STATUS_SUCCESS
}

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn BCryptSignHash(
    key: usize,
    _padding: usize,
    hash: *const u8,
    hash_len: u32,
    out: *mut u8,
    cap: u32,
    result: *mut u32,
    _flags: u32,
) -> NtStatus {
    if result.is_null() || hash.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    let sk = match TABLE.lock().unwrap().objs.get(&key) {
        Some(Obj::Private(k)) => k.clone(),
        Some(_) => return STATUS_INVALID_PARAMETER,
        None => return STATUS_INVALID_HANDLE,
    };
    *result = 64;
    if out.is_null() {
        return STATUS_SUCCESS;
    }
    if cap < 64 {
        return STATUS_BUFFER_TOO_SMALL;
    }
    let h = std::slice::from_raw_parts(hash, hash_len as usize);
    // Deterministische Nonce nach RFC 6979 (gleich sicher wie zufällige, vgl. Doku der Bibliothek)
    let sig: Signature = match sk.sign_prehash(h) {
        Ok(s) => s,
        Err(_) => return STATUS_INVALID_PARAMETER,
    };
    std::ptr::copy_nonoverlapping(sig.to_bytes().as_ptr(), out, 64);
    STATUS_SUCCESS
}

unsafe extern "win64" fn BCryptVerifySignature(
    key: usize,
    _padding: usize,
    hash: *const u8,
    hash_len: u32,
    sig: *const u8,
    sig_len: u32,
    _flags: u32,
) -> NtStatus {
    if hash.is_null() || sig.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    let vk = match TABLE.lock().unwrap().objs.get(&key) {
        Some(Obj::Private(k)) => *k.verifying_key(),
        Some(Obj::Public(v)) => *v,
        Some(_) => return STATUS_INVALID_PARAMETER,
        None => return STATUS_INVALID_HANDLE,
    };
    if sig_len != 64 {
        return STATUS_INVALID_SIGNATURE;
    }
    let Ok(s) = Signature::from_slice(std::slice::from_raw_parts(sig, 64)) else { return STATUS_INVALID_SIGNATURE };
    let h = std::slice::from_raw_parts(hash, hash_len as usize);
    match vk.verify_prehash(h, &s) {
        Ok(()) => STATUS_SUCCESS,
        Err(_) => STATUS_INVALID_SIGNATURE,
    }
}

unsafe extern "win64" fn BCryptGenRandom(alg: usize, buf: *mut u8, len: u32, flags: u32) -> NtStatus {
    if buf.is_null() && len > 0 {
        return STATUS_INVALID_PARAMETER;
    }
    if flags & BCRYPT_USE_SYSTEM_PREFERRED_RNG == 0 && !matches!(TABLE.lock().unwrap().objs.get(&alg), Some(Obj::Alg("RNG"))) {
        return STATUS_INVALID_HANDLE;
    }
    if random_bytes(std::slice::from_raw_parts_mut(buf, len as usize)) {
        STATUS_SUCCESS
    } else {
        STATUS_NOT_SUPPORTED
    }
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        BCryptOpenAlgorithmProvider,
        BCryptCloseAlgorithmProvider,
        BCryptGenerateKeyPair,
        BCryptFinalizeKeyPair,
        BCryptImportKeyPair,
        BCryptExportKey,
        BCryptDestroyKey,
        BCryptSignHash,
        BCryptVerifySignature,
        BCryptGenRandom,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Erzeugen → exportieren → als öffentlichen Schlüssel einführen → signieren und prüfen
    #[test]
    fn ecdsa_rundlauf() {
        let k = random_key().expect("Zufall");
        let blob = make_blob("ECCPRIVATEBLOB", &Obj::Private(k.clone())).unwrap();
        assert_eq!(blob.len(), 104);
        let Ok(Obj::Private(k2)) = parse_blob("ECCPRIVATEBLOB", &blob) else { panic!("privat") };
        assert_eq!(k2.to_bytes(), k.to_bytes());
        let pubblob = make_blob("ECCPUBLICBLOB", &Obj::Private(k.clone())).unwrap();
        let Ok(Obj::Public(vk)) = parse_blob("ECCPUBLICBLOB", &pubblob) else { panic!("öffentlich") };
        let hash = [7u8; 32];
        let sig: Signature = k.sign_prehash(&hash).unwrap();
        assert!(vk.verify_prehash(&hash, &sig).is_ok());
        assert!(vk.verify_prehash(&[8u8; 32], &sig).is_err());
    }
}
