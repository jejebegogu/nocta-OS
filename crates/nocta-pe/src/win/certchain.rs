#![allow(non_snake_case)]
//! crypt32.dll: Zertifikatsketten bilden und prüfen.
//!
//! Quellen: Microsoft-Dokumentation „CertGetCertificateChain“, „CERT_CHAIN_CONTEXT“,
//! „CERT_SIMPLE_CHAIN“, „CERT_CHAIN_ELEMENT“, „CERT_TRUST_STATUS“,
//! „CertVerifyCertificateChainPolicy“, „CERT_CHAIN_POLICY_PARA“, „HTTPSPolicyCallbackData“.
//!
//! Das Urteil fällt die Bibliothek rustls-webpki (D-066): Unterschriften, Gültigkeit, Zweck,
//! Namensbeschränkungen. Der Kettenaufbau hier dient nur der Anzeige. Jeder Fehler, den dieses Modul
//! nicht kennt, macht die Kette ungültig. Sperrungen fragt es auf Wunsch über Sperrlisten ab
//! (`crl.rs`, D-075); ohne passende Liste steht im Ergebnis „unbekannt“, nie „nicht gesperrt“.

use super::appchain::{self, Fault};
use super::{certstore, crl};
use crate::{teb, wow};
use rustls_pki_types::{CertificateDer, ServerName, UnixTime};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use webpki::{
    anchor_from_trusted_cert, CertRevocationList, EndEntityCert, Error, ExpirationPolicy, ExtendedKeyUsageValidator, KeyPurposeIdIter,
    OwnedCertRevocationList, RevocationCheckDepth, RevocationOptions, RevocationOptionsBuilder, UnknownStatusPolicy,
};

const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_FILE_NOT_FOUND: u32 = 2;

// CERT_TRUST_STATUS.dwErrorStatus
const NOT_TIME_VALID: u32 = 0x1;
const REVOKED: u32 = 0x4;
const NOT_SIGNATURE_VALID: u32 = 0x8;
const NOT_VALID_FOR_USAGE: u32 = 0x10;
const UNTRUSTED_ROOT: u32 = 0x20;
const REVOCATION_UNKNOWN: u32 = 0x40;
const INVALID_EXTENSION: u32 = 0x100;
const INVALID_NAME_CONSTRAINTS: u32 = 0x800;
const PARTIAL_CHAIN: u32 = 0x1_0000;
const OFFLINE_REVOCATION: u32 = 0x100_0000;
// CERT_TRUST_STATUS.dwInfoStatus
const HAS_NAME_MATCH_ISSUER: u32 = 0x4;
const IS_SELF_SIGNED: u32 = 0x8;

/// Verlangte Zwecke (OID-Texte); `all`: alle müssen passen, sonst genügt einer
pub(super) struct Usage {
    pub oids: Vec<String>,
    pub all: bool,
}
impl ExtendedKeyUsageValidator for &Usage {
    fn validate(&self, ids: KeyPurposeIdIter<'_, '_>) -> Result<(), Error> {
        let mut have = Vec::new();
        for id in ids {
            have.push(id?.to_decoded_oid().iter().map(|n| n.to_string()).collect::<Vec<_>>().join("."));
        }
        // Ohne Angabe im Zertifikat gilt es für jeden Zweck, ebenso mit anyExtendedKeyUsage
        let ok = |o: &String| have.contains(o) || have.iter().any(|h| h == "2.5.29.37.0");
        if have.is_empty() || self.oids.is_empty() || if self.all { self.oids.iter().all(ok) } else { self.oids.iter().any(ok) } {
            Ok(())
        } else {
            Err(Error::CaUsedAsEndEntity) // Platzhalter, wird unten als falscher Zweck gelesen
        }
    }
}

/// Fehlercode zu einem Urteil von webpki
fn status_of(e: &Error, usage_failed: bool, self_signed_end: bool) -> u32 {
    match e {
        _ if usage_failed => NOT_VALID_FOR_USAGE,
        Error::CertExpired { .. } | Error::CertNotValidYet { .. } | Error::InvalidCertValidity => NOT_TIME_VALID,
        Error::CertRevoked => REVOKED,
        Error::InvalidSignatureForPublicKey => NOT_SIGNATURE_VALID,
        Error::NameConstraintViolation => INVALID_NAME_CONSTRAINTS,
        Error::UnknownIssuer | Error::CaUsedAsEndEntity if self_signed_end => UNTRUSTED_ROOT,
        Error::UnknownIssuer => PARTIAL_CHAIN,
        Error::UnsupportedCriticalExtension | Error::ExtensionValueInvalid | Error::MalformedExtensions => INVALID_EXTENSION,
        _ => PARTIAL_CHAIN,
    }
}

/// Wie weit nach Sperrungen gefragt wird
#[derive(Clone, Copy)]
pub(super) struct Revocation {
    pub depth: RevocationCheckDepth,
    pub cache_only: bool,
}

/// Ergebnis: Zertifikate vom geprüften bis zur Wurzel und der Fehlerstatus (0: vertrauenswürdig)
pub(super) fn check(
    end: &[u8],
    others: &[Vec<u8>],
    roots: &[Vec<u8>],
    now: u64,
    usage: &Usage,
    revocation: Option<Revocation>,
) -> (Vec<Vec<u8>>, u32) {
    let chain = display_chain(end, others, roots);
    let parsed = certstore::parse(end);
    let self_signed = parsed.as_ref().is_some_and(|p| p.issuer == p.subject);
    if roots.iter().any(|r| r == end) {
        // Das Zertifikat ist selbst eine vertraute Wurzel: nur die Gültigkeit zählt
        let valid = parsed.is_some_and(|p| (p.not_before..=p.not_after).contains(&now));
        return (chain, if valid { 0 } else { NOT_TIME_VALID });
    }
    if usage.all && appchain::applies(end) {
        let status = match appchain::check(&chain, roots, now, &usage.oids) {
            Ok(()) => 0,
            Err(Fault::Signature) => NOT_SIGNATURE_VALID,
            Err(Fault::Time) => NOT_TIME_VALID,
            Err(Fault::Usage) => NOT_VALID_FOR_USAGE,
            Err(Fault::Extension) => INVALID_EXTENSION,
            Err(Fault::Chain) => PARTIAL_CHAIN,
        };
        // Sperrlisten fragt dieser Weg nicht ab und sagt das auch
        let unknown = if revocation.is_some() { REVOCATION_UNKNOWN | OFFLINE_REVOCATION } else { 0 };
        return (chain, status | unknown);
    }
    let end_der = CertificateDer::from(end);
    let Ok(cert) = EndEntityCert::try_from(&end_der) else { return (chain, NOT_SIGNATURE_VALID | PARTIAL_CHAIN) };
    let root_ders: Vec<CertificateDer> = roots.iter().map(|r| CertificateDer::from(r.as_slice())).collect();
    let anchors: Vec<_> = root_ders.iter().filter_map(|r| anchor_from_trusted_cert(r).ok()).collect();
    let between: Vec<CertificateDer> = others.iter().map(|r| CertificateDer::from(r.as_slice())).collect();
    let run = |at: u64, u: &Usage, lists: Option<RevocationOptions>| {
        // FILETIME zählt 100-ns-Schritte seit 1601
        let secs = (at / 10_000_000).saturating_sub(11_644_473_600);
        let time = UnixTime::since_unix_epoch(Duration::from_secs(secs));
        cert.verify_for_usage(webpki::ALL_VERIFICATION_ALGS, &anchors, &between, time, u, lists, None).map(|_| ())
    };
    let root_missing = chain.last().and_then(|c| certstore::parse(c)).is_some_and(|p| p.issuer == p.subject);
    let judge = |at: u64| match run(at, usage, None) {
        Ok(()) => 0,
        Err(e) => {
            // Läge es nur am Zweck, wäre die Kette ohne diese Bedingung gültig
            let usage_failed = !usage.oids.is_empty() && run(at, &Usage { oids: Vec::new(), all: true }, None).is_ok();
            status_of(&e, usage_failed, self_signed || root_missing)
        }
    };
    let mut status = judge(now);
    if status == NOT_TIME_VALID {
        // webpki meldet nur den ersten Fehler. Programme dürfen ein abgelaufenes Datum übergehen;
        // was außerdem nicht stimmt, muss dann trotzdem im Ergebnis stehen: nochmals prüfen zu
        // einem Zeitpunkt, an dem die ganze Kette galt. Ein Zertifikat darf seinen Aussteller
        // überleben, deshalb zählt nicht nur das Ende.
        let all: Vec<_> = chain.iter().filter_map(|c| certstore::parse(c)).collect();
        let from = all.iter().map(|p| p.not_before).max().unwrap_or(now);
        let until = all.iter().map(|p| p.not_after).min().unwrap_or(now);
        let rest = judge(until.min(from.max(now)));
        status |= if rest == NOT_TIME_VALID { PARTIAL_CHAIN } else { rest };
    }
    if let Some(r) = revocation {
        // Nur für sonst einwandfreie Ketten: Ein fremdes Zertifikat soll Nocta nicht dazu bringen,
        // beliebige Adressen abzurufen.
        let lists = if status == 0 { lists_for(&chain, r) } else { Vec::new() };
        let refs: Vec<&CertRevocationList> = lists.iter().collect();
        let verdict = RevocationOptionsBuilder::new(&refs).ok().map(|b| {
            let b = b.with_depth(r.depth).with_status_policy(UnknownStatusPolicy::Deny);
            run(now, usage, Some(b.with_expiration_policy(ExpirationPolicy::Enforce).build()))
        });
        status |= match verdict {
            Some(Ok(())) => 0,
            Some(Err(Error::CertRevoked)) => REVOKED,
            _ => REVOCATION_UNKNOWN | OFFLINE_REVOCATION,
        };
    }
    (chain, status)
}

/// Sperrlisten für die Zertifikate der Kette; die Wurzel braucht keine
fn lists_for(chain: &[Vec<u8>], r: Revocation) -> Vec<CertRevocationList<'static>> {
    let n = if matches!(r.depth, RevocationCheckDepth::EndEntity) { 1 } else { chain.len().saturating_sub(1) };
    let first = |cert: &Vec<u8>| crl::urls(cert).iter().find_map(|u| OwnedCertRevocationList::from_der(&crl::get(u, r.cache_only)?).ok());
    chain.iter().take(n).filter_map(first).map(CertRevocationList::from).collect()
}

/// Wünsche an die Prüfung eines Servers beim Verbindungsaufbau (Schannel)
#[derive(Clone, Copy, Default, Debug)]
pub(super) struct ServerCheck {
    /// Sperrung prüfen: für das Zertifikat des Servers, für die ganze Kette
    pub revocation_end: bool,
    pub revocation_chain: bool,
    /// Kette ohne Angaben zu Sperrungen hinnehmen
    pub ignore_no_check: bool,
    /// Nicht erreichbare Sperrlisten hinnehmen
    pub ignore_offline: bool,
    /// Fehler, die das Programm ausdrücklich übergeht (Zahlen wie bei [`policy_error`])
    pub ignore: u32,
}
/// Fehler, mit dem Windows dieses Zertifikat ablehnt; 0: gültig für `name` (None: Name egal)
pub(super) fn server_error(end: &[u8], others: &[Vec<u8>], name: Option<&str>, want: ServerCheck) -> u32 {
    const SERVER_AUTH: &str = "1.3.6.1.5.5.7.3.1";
    const CRYPT_E_NO_REVOCATION_CHECK: u32 = 0x8009_2012;
    let usage = Usage { oids: vec![SERVER_AUTH.into()], all: true };
    let depth = match want {
        ServerCheck { revocation_chain: true, .. } => Some(RevocationCheckDepth::Chain),
        ServerCheck { revocation_end: true, .. } => Some(RevocationCheckDepth::EndEntity),
        _ => None,
    };
    let revocation = depth.map(|depth| Revocation { depth, cache_only: false });
    let (chain, status) = check(end, others, &certstore::system_roots(), super::fs::now_filetime(), &usage, revocation);
    let mut error = policy_error(status, want.ignore);
    if error == CRYPT_E_REVOCATION_OFFLINE {
        let asked = if want.revocation_chain { chain.len().saturating_sub(1) } else { 1 };
        let no_list = chain.iter().take(asked).any(|c| crl::urls(c).is_empty());
        error = match no_list {
            true if want.ignore_no_check => 0,
            true => CRYPT_E_NO_REVOCATION_CHECK,
            false if want.ignore_offline => 0,
            false => error,
        };
    }
    match error {
        0 if name.is_some_and(|n| !name_matches(end, n)) => CERT_E_CN_NO_MATCH,
        e => e,
    }
}

/// Kette nach Namen: vom Zertifikat zu seinem Aussteller, bis zur Wurzel oder bis einer fehlt
fn display_chain(end: &[u8], others: &[Vec<u8>], roots: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut chain = vec![end.to_vec()];
    while chain.len() < 16 {
        let last = chain.last().expect("nie leer").clone();
        let Some(p) = certstore::parse(&last) else { break };
        if p.issuer == p.subject {
            break;
        }
        let issued = |c: &&Vec<u8>| certstore::parse(c).is_some_and(|q| q.subject == p.issuer) && !chain.contains(c);
        let Some(next) = roots.iter().find(issued).or_else(|| others.iter().find(issued)).cloned() else { break };
        chain.push(next);
    }
    chain
}

// ---- Handles ------------------------------------------------------------------------------------

struct Chain {
    refs: u32,
    status: u32,
    end: Vec<u8>,
    /// Letztes Zertifikat der Kette
    root: Vec<u8>,
    contexts: Vec<usize>,
    /// Strukturen und Zeigerfelder; Adressen darin stehen im Programm
    _block: Box<[u64]>,
}
static CHAINS: Mutex<Option<HashMap<usize, Chain>>> = Mutex::new(None);
/// Eigene Prüfmaschinen: Handle → Wurzeln, die statt der des Systems gelten
static ENGINES: Mutex<Option<HashMap<usize, Vec<Vec<u8>>>>> = Mutex::new(None);

/// CERT_CHAIN_ENGINE_CONFIG: hExclusiveRoot steht hinter drei Speichern, einem Feld und vier Zahlen
unsafe extern "win64" fn CertCreateCertificateChainEngine(config: *const u8, out: *mut u8) -> i32 {
    if config.is_null() || out.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let ps = wow::ptr_size();
    let size = (config as *const u32).read_unaligned() as usize;
    // cbSize, hRestrictedRoot, -Trust, -Other, cAdditionalStore, rghAdditionalStore, vier DWORD
    let at = 6 * ps + 16;
    let restricted = wow::get_ptr(config.add(ps));
    let exclusive = if size >= at + ps { wow::get_ptr(config.add(at)) } else { 0 };
    let roots = match (exclusive, restricted) {
        (0, 0) => certstore::system_roots(),
        // Eingeschränkte Wurzeln gelten nur, soweit das System ihnen auch vertraut
        (0, r) => {
            let system = certstore::system_roots();
            certstore::certificates(r).into_iter().filter(|c| system.contains(c)).collect()
        }
        (e, _) => certstore::certificates(e),
    };
    let mut g = ENGINES.lock().unwrap();
    let m = g.get_or_insert_with(HashMap::new);
    let h = 0x4345_0000 + 8 * (m.keys().map(|k| (k - 0x4345_0000) / 8).max().unwrap_or(0) + 1);
    m.insert(h, roots);
    wow::put_ptr(out, h);
    1
}
/// Handle 0 und 1 (HCCE_CURRENT_USER, HCCE_LOCAL_MACHINE) sind die eingebauten Maschinen
extern "win64" fn CertFreeCertificateChainEngine(h: usize) {
    if let Some(m) = ENGINES.lock().unwrap().as_mut() {
        m.remove(&h);
    }
}

/// CERT_USAGE_MATCH { dwType, CTL_USAGE { Anzahl, Zeiger auf Texte } } in CERT_CHAIN_PARA
unsafe fn usage(para: *const u8) -> Usage {
    let ps = wow::ptr_size();
    if para.is_null() || ((para as *const u32).read_unaligned() as usize) < 4 * ps {
        return Usage { oids: Vec::new(), all: true };
    }
    let all = (para.add(ps) as *const u32).read_unaligned() == 0; // USAGE_MATCH_TYPE_AND
    let n = (para.add(2 * ps) as *const u32).read_unaligned() as usize;
    let list = wow::get_ptr(para.add(3 * ps)) as *const u8;
    let oids = if list.is_null() {
        Vec::new()
    } else {
        (0..n.min(64)).filter_map(|i| super::fs::str_a(wow::get_ptr(list.add(i * ps)) as *const u8)).collect()
    };
    Usage { oids, all }
}

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn CertGetCertificateChain(
    engine: usize,
    cert: usize,
    time: *const u64,
    store: usize,
    para: *const u8,
    flags: u32,
    _reserved: usize,
    out: *mut u8,
) -> i32 {
    let Some(end) = certstore::certificate(cert).filter(|_| !out.is_null()) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let roots = match engine {
        // Unter Windows gehören Microsofts Programmwurzeln zum System; für Server zählen sie hier nie
        0 | 1 if super::certfind::signs_code_only(&end) => super::authenticode::code_roots(),
        0 | 1 => certstore::system_roots(),
        e => match ENGINES.lock().unwrap().as_ref().and_then(|m| m.get(&e)).cloned() {
            Some(r) => r,
            None => {
                teb::set_last_error(ERROR_INVALID_PARAMETER);
                return 0;
            }
        },
    };
    let now = if time.is_null() { super::fs::now_filetime() } else { time.read_unaligned() };
    let mut others = certstore::certificates(store);
    others.extend(certstore::companions(cert));
    // CERT_CHAIN_REVOCATION_CHECK_CHAIN und _CHAIN_EXCLUDE_ROOT, _END_CERT, _CACHE_ONLY
    let depth = match flags {
        f if f & 0x6000_0000 != 0 => Some(RevocationCheckDepth::Chain),
        f if f & 0x1000_0000 != 0 => Some(RevocationCheckDepth::EndEntity),
        _ => None,
    };
    let revocation = depth.map(|depth| Revocation { depth, cache_only: flags & 0x8000_0000 != 0 });
    let (chain, status) = check(&end, &others, &roots, now, &usage(para), revocation);
    wow::put_ptr(out, new_chain(end, &chain, status));
    1
}

/// Kette einer Unterschrift, die WinVerifyTrust schon beurteilt hat, für CRYPT_PROVIDER_SGNR.pChainContext
pub(super) fn judged_chain(chain: &[Vec<u8>], error: u32) -> usize {
    let Some(end) = chain.first() else { return 0 };
    let status = match error {
        0 => 0,
        CERT_E_UNTRUSTEDROOT => UNTRUSTED_ROOT,
        CERT_E_CHAINING => PARTIAL_CHAIN,
        CERT_E_EXPIRED => NOT_TIME_VALID,
        CERT_E_REVOKED => REVOKED,
        CERT_E_WRONG_USAGE => NOT_VALID_FOR_USAGE,
        CRYPT_E_REVOCATION_OFFLINE => REVOCATION_UNKNOWN,
        _ => NOT_SIGNATURE_VALID,
    };
    // SAFETY: new_chain schreibt nur in den Block, den es selbst anlegt
    unsafe { new_chain(end.clone(), chain, status) }
}

/// CERT_CHAIN_CONTEXT mit einer CERT_SIMPLE_CHAIN und ihren Elementen in einem Block
unsafe fn new_chain(end: Vec<u8>, chain: &[Vec<u8>], status: u32) -> usize {
    let ps = wow::ptr_size();
    let contexts: Vec<usize> = chain.iter().map(|c| certstore::context(c.clone())).collect();
    let n = contexts.len();
    let (ctx_size, simple_size) = (4 * ps + 40, 2 * ps + 24);
    let element_size = 6 * ps + 8;
    let chains_at = ctx_size;
    let simple_at = chains_at + ps.max(8);
    let list_at = simple_at + simple_size;
    let elements_at = (list_at + n * ps).next_multiple_of(8);
    let mut block = vec![0u64; (elements_at + n * element_size).div_ceil(8)].into_boxed_slice();
    let base = block.as_mut_ptr() as usize;
    let put32 = |at: usize, v: u32| ((base + at) as *mut u32).write_unaligned(v);
    let put = |at: usize, v: usize| wow::put_ptr((base + at) as *mut u8, v);
    // CERT_CHAIN_CONTEXT: Größe, Fehler, Hinweise, Anzahl, Ketten; Rest 0
    put32(0, ctx_size as u32);
    put32(4, status);
    put32(12, 1);
    put(16, base + chains_at);
    put(chains_at, base + simple_at);
    // CERT_SIMPLE_CHAIN: Größe, Fehler, Hinweise, Anzahl, Elemente
    put32(simple_at, simple_size as u32);
    put32(simple_at + 4, status);
    put32(simple_at + 12, n as u32);
    put(simple_at + 16, base + list_at);
    for (i, &c) in contexts.iter().enumerate() {
        let e = elements_at + i * element_size;
        put(list_at + i * ps, base + e);
        let root = i + 1 == n && certstore::parse(&chain[i]).is_some_and(|p| p.issuer == p.subject);
        // CERT_CHAIN_ELEMENT: Größe, Zertifikat, Fehler, Hinweise; Zwecke NULL = jeder
        put32(e, element_size as u32);
        put(e + ps, c);
        // Der Fehler gehört zur Wurzel, wenn sie das Problem ist, sonst zum geprüften Zertifikat
        let at_root = status & (UNTRUSTED_ROOT | PARTIAL_CHAIN);
        let own = if i == 0 { status & !at_root } else { 0 };
        put32(e + 2 * ps, own | if i + 1 == n { at_root } else { 0 });
        put32(e + 2 * ps + 4, HAS_NAME_MATCH_ISSUER | if root { IS_SELF_SIGNED } else { 0 });
    }
    let c = Chain { refs: 1, status, end, root: chain.last().cloned().unwrap_or_default(), contexts, _block: block };
    CHAINS.lock().unwrap().get_or_insert_with(HashMap::new).insert(base, c);
    base
}

extern "win64" fn CertDuplicateCertificateChain(chain: usize) -> usize {
    if let Some(c) = CHAINS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&chain)) {
        c.refs += 1;
    }
    chain
}
extern "win64" fn CertFreeCertificateChain(chain: usize) {
    release_chain(chain);
}
pub(super) fn release_chain(chain: usize) {
    let mut g = CHAINS.lock().unwrap();
    let Some(m) = g.as_mut() else { return };
    let last = m.get_mut(&chain).is_some_and(|c| {
        c.refs -= 1;
        c.refs == 0
    });
    if last {
        for c in m.remove(&chain).map(|c| c.contexts).unwrap_or_default() {
            certstore::free_context(c);
        }
    }
}

// ---- Richtlinien ---------------------------------------------------------------------------------

pub(super) const CERT_E_EXPIRED: u32 = 0x800B_0101;
pub(super) const CERT_E_UNTRUSTEDROOT: u32 = 0x800B_0109;
pub(super) const CERT_E_CHAINING: u32 = 0x800B_010A;
pub(super) const CERT_E_REVOKED: u32 = 0x800B_010C;
pub(super) const CERT_E_CN_NO_MATCH: u32 = 0x800B_010F;
const CERT_E_WRONG_USAGE: u32 = 0x800B_0110;
const CERT_E_INVALID_NAME: u32 = 0x800B_0114;
const TRUST_E_CERT_SIGNATURE: u32 = 0x8009_6004;
const CRYPT_E_REVOCATION_OFFLINE: u32 = 0x8009_2013;

/// Schwerster Fehler nach Abzug dessen, was das Programm ausdrücklich übergeht
pub(super) fn policy_error(status: u32, flags: u32) -> u32 {
    let ignored = |bit: u32| flags & bit != 0;
    let list = [
        (NOT_SIGNATURE_VALID, false, TRUST_E_CERT_SIGNATURE),
        (REVOKED, false, CERT_E_REVOKED),
        (UNTRUSTED_ROOT, ignored(0x10), CERT_E_UNTRUSTEDROOT), // ALLOW_UNKNOWN_CA_FLAG
        (PARTIAL_CHAIN, ignored(0x10), CERT_E_CHAINING),
        (NOT_TIME_VALID, ignored(0x1), CERT_E_EXPIRED),
        (NOT_VALID_FOR_USAGE, ignored(0x20), CERT_E_WRONG_USAGE),
        (INVALID_NAME_CONSTRAINTS, ignored(0x40), CERT_E_INVALID_NAME),
        (INVALID_EXTENSION, false, CERT_E_CHAINING),
        (REVOCATION_UNKNOWN, ignored(0xF00), CRYPT_E_REVOCATION_OFFLINE), // IGNORE_ALL_REV_UNKNOWN_FLAGS
    ];
    list.iter().find(|(bit, skip, _)| status & bit != 0 && !skip).map_or(0, |e| e.2)
}

/// CERT_CHAIN_POLICY_MICROSOFT_ROOT: Gehört der Schlüssel am Ende der Kette zu einer Wurzel von Microsoft? Mit
/// MICROSOFT_ROOT_CERT_CHAIN_POLICY_CHECK_APPLICATION_ROOT_FLAG zählt nur die Anwendungswurzel von 2011. Die
/// Prüfwurzeln, die ein weiteres Flag zulässt, erkennt Nocta nie an.
fn microsoft_root_error(root: &[u8], flags: u32) -> u32 {
    const APPLICATION_ROOT: u32 = 0x2_0000;
    let known = certstore::pem(include_str!("../../certs/microsoft-root-2010-2011.pem"));
    let wanted = &known[(flags & APPLICATION_ROOT != 0) as usize]; // Reihenfolge in der Datei: 2010, 2011
    let key = super::authenticode::public_key(root);
    if key.is_some() && key == super::authenticode::public_key(wanted) {
        0
    } else {
        CERT_E_UNTRUSTEDROOT
    }
}

/// Umgesetzt: CERT_CHAIN_POLICY_BASE (1), CERT_CHAIN_POLICY_SSL (4) und CERT_CHAIN_POLICY_MICROSOFT_ROOT (7)
unsafe extern "win64" fn CertVerifyCertificateChainPolicy(policy: usize, chain: usize, para: *const u8, out: *mut u8) -> i32 {
    if !matches!(policy, 1 | 4 | 7) {
        teb::set_last_error(ERROR_FILE_NOT_FOUND); // so meldet Windows eine nicht installierte Richtlinie
        return 0;
    }
    let known = CHAINS.lock().unwrap().as_ref().and_then(|m| m.get(&chain)).map(|c| (c.status, c.end.clone(), c.root.clone()));
    let Some((status, end, root)) = known.filter(|_| !out.is_null()) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let ps = wow::ptr_size();
    let mut flags = if para.is_null() { 0 } else { (para.add(4) as *const u32).read_unaligned() };
    let extra = if para.is_null() { 0 } else { wow::get_ptr(para.add(8)) } as *const u8;
    let mut name_error = 0;
    if policy == 4 && !extra.is_null() {
        // HTTPSPolicyCallbackData { cbSize, dwAuthType, fdwChecks, pwszServerName }
        let checks = (extra.add(8) as *const u32).read_unaligned();
        for (theirs, ours) in [(0x100, 0x10), (0x200, 0x20), (0x1000, 0x40), (0x2000, 0x1)] {
            if checks & theirs != 0 {
                flags |= ours;
            }
        }
        let server = (extra.add(4) as *const u32).read_unaligned() == 2; // AUTHTYPE_SERVER
        let name = super::fs::str_w(wow::get_ptr(extra.add(12usize.next_multiple_of(ps))) as *const u16);
        if let Some(name) = name.filter(|_| server && flags & 0x40 == 0) {
            if !name_matches(&end, &name) {
                name_error = CERT_E_CN_NO_MATCH;
            }
        }
    }
    let error = match policy {
        7 => microsoft_root_error(&root, flags),
        _ => match policy_error(status, flags) {
            0 => name_error,
            e => e,
        },
    };
    // CERT_CHAIN_POLICY_STATUS { cbSize, dwError, lChainIndex, lElementIndex, pvExtra }
    let index = if error == 0 { -1i32 } else { 0 };
    (out.add(4) as *mut u32).write_unaligned(error);
    (out.add(8) as *mut [i32; 2]).write_unaligned([index, index]);
    1
}

fn name_matches(end: &[u8], name: &str) -> bool {
    let der = CertificateDer::from(end);
    let (Ok(cert), Ok(name)) = (EndEntityCert::try_from(&der), ServerName::try_from(name)) else { return false };
    cert.verify_is_valid_for_subject_name(&name).is_ok()
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        CertCreateCertificateChainEngine,
        CertFreeCertificateChainEngine,
        CertGetCertificateChain,
        CertDuplicateCertificateChain,
        CertFreeCertificateChain,
        CertVerifyCertificateChainPolicy,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_microsofts_own_roots_pass_the_microsoft_policy() {
        let own = certstore::pem(include_str!("../../certs/microsoft-root-2010-2011.pem"));
        let name = |c: &[u8]| super::super::certfind::subject_values(c).join(" ");
        assert!(name(&own[0]).contains("2010") && name(&own[1]).contains("2011"), "Reihenfolge der Wurzeln");
        assert_eq!([0, 0x2_0000].map(|f| microsoft_root_error(&own[0], f)), [0, CERT_E_UNTRUSTEDROOT]);
        assert_eq!([0, 0x2_0000].map(|f| microsoft_root_error(&own[1], f)), [CERT_E_UNTRUSTEDROOT, 0]);
        for other in certstore::system_roots().iter().chain([&Vec::new()]) {
            assert_eq!(microsoft_root_error(other, 0), CERT_E_UNTRUSTEDROOT);
        }
    }
}
