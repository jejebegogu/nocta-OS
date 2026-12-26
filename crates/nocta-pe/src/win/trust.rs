//! wintrust.dll: Authenticode-Prüfung (`authenticode.rs`, D-077).
//!
//! `WinVerifyTrust` prüft Programmdateien (EXE, DLL und andere PE-Dateien) nach
//! `WINTRUST_ACTION_GENERIC_VERIFY_V2`. Fenster zeigt es nie, auch nicht auf Wunsch. Kataloge,
//! MSI-, Cabinet- und Skriptdateien meldet es als unbekannte Form (KI-PE-022).
//!
//! Quellen: Microsoft-Dokumentation „WinVerifyTrust“, „WINTRUST_DATA“, „WINTRUST_FILE_INFO“,
//! „CRYPT_PROVIDER_DATA“, „CRYPT_PROVIDER_SGNR“, „CRYPT_PROVIDER_CERT“ und „WTHelper…“.

#![allow(non_snake_case)]

use super::authenticode::{self, Signer, TRUST_E_NOSIGNATURE, TRUST_E_SUBJECT_FORM_UNKNOWN};
use super::certchain::{self, Revocation};
use super::{certstore, fs};
use crate::wow;
use std::collections::HashMap;
use std::os::unix::fs::FileExt;
use std::sync::Mutex;

const TRUST_E_PROVIDER_UNKNOWN: u32 = 0x800B_0001;
const TRUST_E_ACTION_UNKNOWN: u32 = 0x800B_0002;
const ERROR_INVALID_PARAMETER: u32 = 87;
const CRYPT_E_FILE_ERROR: u32 = 0x8009_2003;
const CRYPT_E_REVOCATION_OFFLINE: u32 = 0x8009_2013;
const CERT_E_REVOCATION_FAILURE: u32 = 0x800B_010E;

/// WINTRUST_ACTION_GENERIC_VERIFY_V2 {00AAC56B-CD44-11D0-8CC2-00C04FC295EE}
const GENERIC_VERIFY_V2: [u8; 16] = [0x6B, 0xC5, 0xAA, 0x00, 0x44, 0xCD, 0xD0, 0x11, 0x8C, 0xC2, 0x00, 0xC0, 0x4F, 0xC2, 0x95, 0xEE];

/// Ergebnis einer Prüfung mit WTD_STATEACTION_VERIFY, bis das Programm es mit _CLOSE freigibt.
/// Das Handle ist die Adresse der CRYPT_PROVIDER_DATA darin.
struct State {
    contexts: Vec<usize>,
    /// CERT_CHAIN_CONTEXT des Unterzeichners
    chain: usize,
    signer: usize,
    certs: Vec<usize>,
    _block: Box<[u64]>,
}
static STATES: Mutex<Option<HashMap<usize, State>>> = Mutex::new(None);

/// Struktur aus 32-Bit-Werten und Zeigern, ausgerichtet wie beim C-Compiler
struct Layout {
    b: Vec<u8>,
}
impl Layout {
    /// `fields`: (ist Zeiger, Wert); das erste Feld ist die Größe und wird eingesetzt
    fn of(fields: &[(bool, usize)]) -> Vec<u8> {
        let ps = wow::ptr_size();
        let mut s = Layout { b: Vec::new() };
        for &(pointer, v) in fields {
            let n = if pointer { ps } else { 4 };
            s.b.resize(s.b.len().next_multiple_of(n), 0);
            s.b.extend(&v.to_le_bytes()[..n]);
        }
        s.b.resize(s.b.len().next_multiple_of(ps), 0);
        let size = s.b.len() as u32;
        s.b[..4].copy_from_slice(&size.to_le_bytes());
        s.b
    }
}

/// CRYPT_PROVIDER_DATA → CRYPT_PROVIDER_SGNR → CRYPT_PROVIDER_CERT je Zertifikat der Kette
fn new_state(signer: Option<Signer>, error: u32) -> usize {
    const W: bool = false;
    const P: bool = true;
    let chain = signer.as_ref().map(|s| s.chain.clone()).unwrap_or_default();
    let time = signer.as_ref().map_or(0, |s| s.time);
    let contexts: Vec<usize> = certstore::family(&chain);
    let chain_context = certchain::judged_chain(&chain, error);
    let cert = |i: usize| {
        let own = certstore::parse(&chain[i]).is_some_and(|p| p.issuer == p.subject);
        let last = i + 1 == chain.len();
        Layout::of(&[
            (W, 0),
            (P, contexts[i]),
            (W, 0),
            (W, (last && own && error == 0) as usize), // fTrustedRoot
            (W, own as usize),
            (W, 0),
            (W, 0),
            (W, 0),
            (W, if i == 0 { error as usize } else { 0 }),
            (P, 0),
            (W, 0),
            (P, 0),
            (W, 0),
            (W, 0),
            (P, 0),
        ])
    };
    let certs: Vec<Vec<u8>> = (0..chain.len()).map(cert).collect();
    let sgnr = |certs_at: usize| {
        Layout::of(&[
            (W, 0),
            (W, time as u32 as usize),
            (W, (time >> 32) as usize),
            (W, chain.len()),
            (P, certs_at),
            (W, 0),
            (P, 0), // CMSG_SIGNER_INFO gibt Nocta nicht heraus
            (W, error as usize),
            (W, 0),
            (P, 0),
            (P, chain_context),
        ])
    };
    let data = |sgnr_at: usize| {
        let mut f = vec![(W, 0), (P, 0), (W, 0), (P, 0), (P, 0), (P, 0), (W, error as usize), (W, 0), (W, 0), (P, 0), (W, 0), (P, 0)];
        // Speicher, Kodierung (X509_ASN_ENCODING | PKCS_7_ASN_ENCODING), Nachricht, Unterzeichner
        f.extend([(W, 0), (P, 0), (W, 0x1_0001), (P, 0), (W, signer.is_some() as usize), (P, sgnr_at), (W, 0), (P, 0)]);
        // Subjekt, Zweck, Zeit, …, dwFinalError, …
        f.extend([(W, 0), (P, 0), (P, 0), (W, 0), (W, time as u32 as usize), (W, (time >> 32) as usize), (P, 0), (W, 0)]);
        f.extend([(W, error as usize), (P, 0), (W, 0), (W, 0), (P, 0), (P, 0)]);
        Layout::of(&f)
    };
    let data_len = data(0).len().next_multiple_of(8);
    let sgnr_len = sgnr(0).len().next_multiple_of(8);
    let total = data_len + sgnr_len + certs.iter().map(Vec::len).sum::<usize>();
    let mut block = vec![0u64; total.div_ceil(8)].into_boxed_slice();
    let base = block.as_mut_ptr() as usize;
    let (sgnr_at, certs_at) = (base + data_len, base + data_len + sgnr_len);
    let mut image = data(if signer.is_some() { sgnr_at } else { 0 });
    image.resize(data_len, 0);
    image.extend(sgnr(certs_at));
    image.resize(data_len + sgnr_len, 0);
    let mut at = certs_at;
    let mut cert_addresses = Vec::new();
    for c in &certs {
        cert_addresses.push(at);
        at += c.len();
        image.extend(c);
    }
    // SAFETY: Der Block fasst `total` Bytes, genau so viele stehen in `image`
    unsafe { std::ptr::copy_nonoverlapping(image.as_ptr(), base as *mut u8, image.len()) };
    let s =
        State { contexts, chain: chain_context, signer: if signer.is_some() { sgnr_at } else { 0 }, certs: cert_addresses, _block: block };
    STATES.lock().unwrap().get_or_insert_with(HashMap::new).insert(base, s);
    base
}
fn close_state(h: usize) {
    let s = STATES.lock().unwrap().as_mut().and_then(|m| m.remove(&h));
    let Some(s) = s else { return };
    certchain::release_chain(s.chain);
    for c in s.contexts {
        certstore::free_context(c);
    }
}

/// Inhalt der Datei aus WINTRUST_FILE_INFO { cbStruct, pcwszFilePath, hFile, pgKnownSubject }
unsafe fn content(info: *const u8) -> Option<Vec<u8>> {
    let ps = wow::ptr_size();
    let file = match wow::get_ptr(info.add(2 * ps)) {
        0 | usize::MAX => std::fs::File::open(super::paths::to_unix(&fs::str_w(wow::get_ptr(info.add(ps)) as *const u16)?).ok()?).ok()?,
        h => {
            use std::os::fd::BorrowedFd;
            // SAFETY: Der Deskriptor gehört zum offenen Handle des Programms
            BorrowedFd::borrow_raw(fs::fd_of(h)?).try_clone_to_owned().ok()?.into()
        }
    };
    // Mit read_at bleibt die Position im Handle des Programms unverändert
    let mut b = vec![0u8; file.metadata().ok()?.len() as usize];
    file.read_exact_at(&mut b, 0).ok()?;
    Some(b)
}

unsafe extern "win64" fn WinVerifyTrust(_hwnd: usize, action: *const [u8; 16], data: *mut u8) -> u32 {
    const VERIFY: u32 = 1;
    const CLOSE: u32 = 2;
    const WHOLE_CHAIN: u32 = 1;
    if action.is_null() || data.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // WINTRUST_DATA { cbStruct, 2 Zeiger, dwUIChoice, fdwRevocationChecks, dwUnionChoice, Zeiger,
    // dwStateAction, hWVTStateData, … }
    let ps = wow::ptr_size();
    let u = |at: usize| (data.add(at) as *const u32).read_unaligned();
    let info_at = (3 * ps + 12).next_multiple_of(ps);
    let state = data.add(info_at + 2 * ps);
    let state_action = u(info_at + ps);
    if state_action == CLOSE {
        close_state(wow::get_ptr(state));
        wow::put_ptr(state, 0);
        return 0;
    }
    if action.read_unaligned() != GENERIC_VERIFY_V2 {
        eprintln!("nocta-pe: WinVerifyTrust: nur WINTRUST_ACTION_GENERIC_VERIFY_V2 wird unterstützt");
        return TRUST_E_ACTION_UNKNOWN;
    }
    let choice = u(3 * ps + 8);
    if choice != 1 {
        eprintln!("nocta-pe: WinVerifyTrust: Prüfart {choice} (Katalog, Speicher, Zertifikat) wird nicht unterstützt");
        return TRUST_E_PROVIDER_UNKNOWN;
    }
    let revocation = (u(3 * ps + 4) == WHOLE_CHAIN).then_some(Revocation {
        depth: webpki::RevocationCheckDepth::Chain,
        cache_only: u(info_at + 4 * ps) & 0x1000 != 0, // WTD_CACHE_ONLY_URL_RETRIEVAL
    });
    let info = wow::get_ptr(data.add(info_at)) as *const u8;
    let (signer, error) = match if info.is_null() { None } else { content(info) } {
        Some(file) => authenticode::verify(&file, revocation),
        None => (None, CRYPT_E_FILE_ERROR),
    };
    let error = if error == CRYPT_E_REVOCATION_OFFLINE { CERT_E_REVOCATION_FAILURE } else { error };
    if std::env::var_os("NOCTA_PE_TRACE").is_some() && !matches!(error, 0 | TRUST_E_NOSIGNATURE | TRUST_E_SUBJECT_FORM_UNKNOWN) {
        eprintln!("nocta-pe: WinVerifyTrust: Signatur nicht anerkannt (0x{error:08X})");
    }
    if state_action == VERIFY {
        wow::put_ptr(state, new_state(signer, error));
    }
    crate::teb::set_last_error(error);
    error
}
unsafe extern "win64" fn WinVerifyTrustEx(hwnd: usize, action: *const [u8; 16], data: *mut u8) -> u32 {
    WinVerifyTrust(hwnd, action, data)
}

fn with_state<R>(h: usize, f: impl FnOnce(&State) -> Option<R>) -> Option<R> {
    f(STATES.lock().unwrap().as_ref()?.get(&h)?)
}
extern "win64" fn WTHelperProvDataFromStateData(h: usize) -> usize {
    with_state(h, |_| Some(h)).unwrap_or(0)
}
extern "win64" fn WTHelperGetProvSignerFromChain(data: usize, index: u32, counter: i32, _counter_index: u32) -> usize {
    // Gegenzeichner (Zeitstempel) stehen nicht im Ergebnis
    with_state(data, |s| (index == 0 && counter == 0).then_some(s.signer)).unwrap_or(0)
}
extern "win64" fn WTHelperGetProvCertFromChain(signer: usize, index: u32) -> usize {
    let g = STATES.lock().unwrap();
    let s = g.as_ref().and_then(|m| m.values().find(|s| s.signer != 0 && s.signer == signer));
    s.and_then(|s| s.certs.get(index as usize).copied()).unwrap_or(0)
}

// Kataloge (Signaturen für Dateien ohne eigene) liest Nocta nicht (KI-PE-022): Der Dienst lässt sich
// nicht öffnen, alle übrigen Aufrufe treffen deshalb auf ein ungültiges Handle.
unsafe extern "win64" fn CryptCATAdminAcquireContext2(out: *mut u8, _subsystem: usize, _hash: usize, _policy: usize, _flags: u32) -> i32 {
    if !out.is_null() {
        wow::put_ptr(out, 0);
    }
    crate::teb::set_last_error(50); // ERROR_NOT_SUPPORTED
    0
}
extern "win64" fn CryptCATAdminCalcHashFromFileHandle2(_admin: usize, _file: usize, _size: usize, _hash: usize, _flags: u32) -> i32 {
    no_catalog() as i32
}
extern "win64" fn CryptCATAdminEnumCatalogFromHash(_admin: usize, _hash: usize, _size: u32, _flags: u32, _previous: usize) -> usize {
    no_catalog()
}
extern "win64" fn CryptCATCatalogInfoFromContext(_catalog: usize, _info: usize, _flags: u32) -> i32 {
    no_catalog() as i32
}
extern "win64" fn CryptCATAdminReleaseCatalogContext(_admin: usize, _catalog: usize, _flags: u32) -> i32 {
    no_catalog() as i32
}
extern "win64" fn CryptCATAdminReleaseContext(_admin: usize, _flags: u32) -> i32 {
    no_catalog() as i32
}
fn no_catalog() -> usize {
    crate::teb::set_last_error(6); // ERROR_INVALID_HANDLE
    0
}

pub fn wintrust_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        WinVerifyTrust,
        WinVerifyTrustEx,
        WTHelperProvDataFromStateData,
        WTHelperGetProvSignerFromChain,
        WTHelperGetProvCertFromChain,
        CryptCATAdminAcquireContext2,
        CryptCATAdminCalcHashFromFileHandle2,
        CryptCATAdminEnumCatalogFromHash,
        CryptCATCatalogInfoFromContext,
        CryptCATAdminReleaseCatalogContext,
        CryptCATAdminReleaseContext,
    ]
}
