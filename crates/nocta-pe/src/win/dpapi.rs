#![allow(non_snake_case)]
//! crypt32.dll: Daten für den Nutzer verschlüsselt ablegen (DPAPI). Browser und Electron-Programme
//! schützen damit ihren Schlüssel für Cookies und Passwörter.
//!
//! Quellen: Microsoft-Dokumentation „CryptProtectData“, „CryptUnprotectData“, „DATA_BLOB“.
//! Umgesetzt: Schutz mit AES-256-GCM; Zusatzgeheimnis (`pOptionalEntropy`) und Beschreibung sind
//! mitgeprüft. Das Dateiformat ist unser eigenes: Unter Windows geschützte Daten lassen sich hier
//! nicht öffnen und umgekehrt.
//! Grenzen (KI-PE-058): Der Schlüssel liegt als Datei, die nur der Nutzer lesen darf (0600). Er
//! hängt anders als unter Windows nicht am Anmeldepasswort; wer die Platte unverschlüsselt in die
//! Hand bekommt, kann ihn lesen. Eine gewünschte Rückfrage (`pPromptStruct`) gibt es nicht: Sie
//! wird mit ERROR_NOT_SUPPORTED abgelehnt.

use super::fs::str_w;
use crate::teb;
use crate::wow;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN};
use ring::rand::{SecureRandom, SystemRandom};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const ERROR_INVALID_DATA: u32 = 13;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;
/// NTE_BAD_KEY_STATE: Schlüssel des Nutzers nicht lesbar
const NTE_BAD_KEY_STATE: u32 = 0x8009_000B;

const MAGIC: &[u8; 8] = b"NOCTADP1";
const KEY_LEN: usize = 32;

/// Der Schlüssel liegt neben der Registry des Nutzers.
fn key_path() -> Option<PathBuf> {
    Some(super::advapi32::dir().parent()?.join("dpapi.key"))
}

fn read_key(path: &Path) -> std::io::Result<[u8; KEY_LEN]> {
    let mut key = [0u8; KEY_LEN];
    std::fs::File::open(path)?.read_exact(&mut key)?;
    Ok(key)
}

/// Schlüssel des Nutzers; beim ersten Mal wird er angelegt. Legen zwei Programme ihn gleichzeitig
/// an, gewinnt eines (`hard_link` überschreibt nicht), und beide lesen danach denselben.
fn user_key(path: &Path) -> std::io::Result<[u8; KEY_LEN]> {
    match read_key(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        r => return r,
    }
    let dir = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let mut key = [0u8; KEY_LEN];
    SystemRandom::new().fill(&mut key).map_err(|_| std::io::ErrorKind::Other)?;
    // SAFETY: gettid ohne Argumente.
    let tmp = dir.join(format!(".dpapi.{}.{}", std::process::id(), unsafe { libc::gettid() }));
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
    let written = f.write_all(&key).and_then(|()| f.sync_all());
    let linked = written.and_then(|()| std::fs::hard_link(&tmp, path));
    let _ = std::fs::remove_file(&tmp);
    match linked {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(e),
        _ => read_key(path),
    }
}

fn cipher(key: &[u8; KEY_LEN]) -> Option<LessSafeKey> {
    Some(LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).ok()?))
}

/// Mitgeprüfte, nicht verschlüsselte Angaben: Kopf samt Beschreibung, dahinter das Zusatzgeheimnis
fn aad(head: &[u8], entropy: &[u8]) -> Vec<u8> {
    [head, entropy].concat()
}

/// Aufbau: Kennung, Länge der Beschreibung (u32, UTF-16-Einheiten), Beschreibung, Nonce, Daten
fn seal(key: &[u8; KEY_LEN], data: &[u8], desc: &[u16], entropy: &[u8]) -> Option<Vec<u8>> {
    let mut nonce = [0u8; NONCE_LEN];
    SystemRandom::new().fill(&mut nonce).ok()?;
    let mut out = MAGIC.to_vec();
    out.extend(u32::try_from(desc.len()).ok()?.to_le_bytes());
    out.extend(desc.iter().flat_map(|c| c.to_le_bytes()));
    let mut body = data.to_vec();
    let nonce_value = Nonce::assume_unique_for_key(nonce);
    cipher(key)?.seal_in_place_append_tag(nonce_value, Aad::from(aad(&out, entropy)), &mut body).ok()?;
    out.extend(nonce);
    out.extend(body);
    Some(out)
}

fn open(key: &[u8; KEY_LEN], blob: &[u8], entropy: &[u8]) -> Option<(Vec<u8>, Vec<u16>)> {
    let count = u32::from_le_bytes(blob.strip_prefix(MAGIC)?.get(..4)?.try_into().ok()?) as usize;
    let head = count.checked_mul(2)?.checked_add(MAGIC.len() + 4)?;
    let desc = blob.get(MAGIC.len() + 4..head)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let nonce = Nonce::try_assume_unique_for_key(blob.get(head..head + NONCE_LEN)?).ok()?;
    let mut body = blob.get(head + NONCE_LEN..)?.to_vec();
    let len = cipher(key)?.open_in_place(nonce, Aad::from(aad(&blob[..head], entropy)), &mut body).ok()?.len();
    body.truncate(len);
    Some((body, desc))
}

/// DATA_BLOB lesen: Länge (u32), Zeiger. None bei ungültigem Verweis.
///
/// # Safety
/// `p` ist null oder zeigt auf einen DATA_BLOB, dessen Zeiger auf `cbData` lesbare Bytes zeigt.
unsafe fn blob<'a>(p: *const u8) -> Option<&'a [u8]> {
    if p.is_null() {
        return None;
    }
    let len = (p as *const u32).read_unaligned() as usize;
    let data = wow::get_ptr(p.add(wow::ptr_size())) as *const u8;
    match (len, data.is_null()) {
        (0, _) => Some(&[]),
        (_, true) => None,
        _ => Some(std::slice::from_raw_parts(data, len)),
    }
}

/// Ergebnis mit LocalAlloc anlegen; das Programm gibt es mit LocalFree frei.
///
/// # Safety
/// `out` zeigt auf einen beschreibbaren DATA_BLOB.
unsafe fn put_blob(out: *mut u8, data: &[u8]) {
    let p = super::sysinfo::LocalAlloc(0, data.len().max(1));
    std::ptr::copy_nonoverlapping(data.as_ptr(), p as *mut u8, data.len());
    (out as *mut u32).write_unaligned(data.len() as u32);
    wow::put_ptr(out.add(wow::ptr_size()), p);
}

fn fail(code: u32) -> i32 {
    teb::set_last_error(code);
    0
}

fn load_key() -> Option<[u8; KEY_LEN]> {
    let path = key_path()?;
    user_key(&path).map_err(|e| eprintln!("nocta-pe: Schlüssel {} nicht nutzbar: {e}", path.display())).ok()
}

/// Für andere Ablagen (gespeicherte Zugangsdaten): schützen wie CryptProtectData ohne Zusätze
pub(super) fn seal_for_user(data: &[u8]) -> Option<Vec<u8>> {
    seal(&load_key()?, data, &[], &[])
}
pub(super) fn open_for_user(sealed: &[u8]) -> Option<Vec<u8>> {
    open(&load_key()?, sealed, &[]).map(|(data, _)| data)
}

unsafe extern "win64" fn CryptProtectData(
    input: *const u8,
    desc: *const u16,
    entropy: *const u8,
    _reserved: usize,
    prompt: usize,
    _flags: u32,
    out: *mut u8,
) -> i32 {
    let data = match blob(input) {
        Some(d) if !out.is_null() => d,
        _ => return fail(ERROR_INVALID_PARAMETER),
    };
    if prompt != 0 {
        return fail(ERROR_NOT_SUPPORTED);
    }
    let desc: Vec<u16> = if desc.is_null() { Vec::new() } else { str_w(desc).unwrap_or_default().encode_utf16().collect() };
    let Some(key) = load_key() else { return fail(NTE_BAD_KEY_STATE) };
    let Some(sealed) = seal(&key, data, &desc, blob(entropy).unwrap_or(&[])) else { return fail(ERROR_INVALID_DATA) };
    put_blob(out, &sealed);
    1
}

unsafe extern "win64" fn CryptUnprotectData(
    input: *const u8,
    desc_out: *mut u8,
    entropy: *const u8,
    _reserved: usize,
    prompt: usize,
    _flags: u32,
    out: *mut u8,
) -> i32 {
    let data = match blob(input) {
        Some(d) if !out.is_null() => d,
        _ => return fail(ERROR_INVALID_PARAMETER),
    };
    if prompt != 0 {
        return fail(ERROR_NOT_SUPPORTED);
    }
    let Some(key) = load_key() else { return fail(NTE_BAD_KEY_STATE) };
    let Some((plain, desc)) = open(&key, data, blob(entropy).unwrap_or(&[])) else { return fail(ERROR_INVALID_DATA) };
    if !desc_out.is_null() {
        let p = super::sysinfo::LocalAlloc(0, (desc.len() + 1) * 2) as *mut u16;
        std::ptr::copy_nonoverlapping(desc.as_ptr(), p, desc.len());
        p.add(desc.len()).write(0);
        wow::put_ptr(desc_out, p as usize);
    }
    put_blob(out, &plain);
    1
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![CryptProtectData, CryptUnprotectData]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn schuetzen_und_oeffnen() {
        let key = [7u8; KEY_LEN];
        let desc: Vec<u16> = "Schlüssel".encode_utf16().collect();
        let sealed = seal(&key, b"geheim", &desc, b"salz").unwrap();
        assert_eq!(open(&key, &sealed, b"salz").unwrap(), (b"geheim".to_vec(), desc));
        assert!(open(&key, &sealed, b"").is_none(), "ohne Zusatzgeheimnis");
        assert!(open(&[8; KEY_LEN], &sealed, b"salz").is_none(), "fremder Schlüssel");
        for i in 0..sealed.len() {
            let mut bad = sealed.clone();
            bad[i] ^= 1;
            assert!(open(&key, &bad, b"salz").is_none(), "Byte {i} verändert");
            assert!(open(&key, &sealed[..i], b"salz").is_none(), "auf {i} Bytes gekürzt");
        }
    }

    #[test]
    fn schluessel_bleibt_und_ist_privat() {
        let dir = std::env::temp_dir().join(format!("nocta-dpapi-{}", std::process::id()));
        let path = dir.join("nocta/dpapi.key");
        let key = user_key(&path).unwrap();
        assert_eq!(user_key(&path).unwrap(), key);
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::write(&path, b"kurz").unwrap();
        assert!(user_key(&path).is_err(), "beschädigter Schlüssel wird nicht still ersetzt");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
