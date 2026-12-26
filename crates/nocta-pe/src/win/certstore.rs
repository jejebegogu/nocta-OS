#![allow(non_snake_case)]
//! crypt32.dll: Zertifikatspeicher (die des Systems nur lesend, eigene im Speicher).
//!
//! Quellen: Microsoft-Dokumentation „CertOpenSystemStoreW“, „CertOpenStore“,
//! „CertEnumCertificatesInStore“, „CERT_CONTEXT“, „CERT_INFO“, „CertGetEnhancedKeyUsage“;
//! RFC 5280 (Aufbau eines X.509-Zertifikats).
//!
//! Der Speicher „ROOT“ liefert die Stammzertifikate des Systems (ca-certificates) – damit prüfen
//! Programme wie Python oder curl HTTPS-Verbindungen. „CA“ und „MY“ sind leer. Ketten prüft
//! `certchain.rs`; PFX-Dateien gibt es nicht (KI-PE-037).

use crate::{teb, wow};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_NOT_SUPPORTED: u32 = 50;
const CRYPT_E_NOT_FOUND: u32 = 0x8009_2004;
const X509_ASN_ENCODING: u32 = 1;

const BUNDLES: &[&str] = &["/etc/ssl/certs/ca-certificates.crt", "/etc/pki/tls/certs/ca-bundle.crt", "/etc/ssl/cert.pem"];

/// Stammzertifikate des Systems als DER
pub(super) fn system_roots() -> Vec<Vec<u8>> {
    static ROOTS: std::sync::OnceLock<Vec<Vec<u8>>> = std::sync::OnceLock::new();
    ROOTS.get_or_init(read_roots).clone()
}
fn read_roots() -> Vec<Vec<u8>> {
    // Übliche Vorgabe unter Linux (OpenSSL, curl): eine andere Sammlung für diesen einen Start
    let own = std::env::var("SSL_CERT_FILE").ok().filter(|p| !p.is_empty());
    let Some(text) = own.as_deref().into_iter().chain(BUNDLES.iter().copied()).find_map(|p| std::fs::read_to_string(p).ok()) else {
        eprintln!("nocta-pe: keine Stammzertifikate gefunden (Paket ca-certificates)");
        return Vec::new();
    };
    pem(&text)
}
pub(super) fn pem(text: &str) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for part in text.split("-----BEGIN CERTIFICATE-----").skip(1) {
        let body = part.split("-----END").next().unwrap_or("");
        out.extend(super::crypt32::b64_decode(body));
    }
    out
}
/// Vom Verwalter dieses Rechners ergänzte Stammzertifikate. Es zählen nur Dateien, die
/// update-ca-certificates auch übernommen hat; was dort fehlt, ist nicht vertrauenswürdig.
fn local_roots() -> Vec<Vec<u8>> {
    let roots = system_roots();
    let dirs = ["/usr/local/share/ca-certificates", "/etc/pki/ca-trust/source/anchors"];
    let files = dirs.iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten();
    let all = files.filter_map(|f| std::fs::read_to_string(f.path()).ok()).flat_map(|t| pem(&t));
    all.filter(|c| roots.contains(c)).collect()
}

// ---- DER --------------------------------------------------------------------------------------

/// Ein Element: (Kennung, Inhalt, ganzes Element, Rest dahinter)
type Tlv<'a> = (u8, &'a [u8], &'a [u8], &'a [u8]);

pub(super) fn tlv(b: &[u8]) -> Option<Tlv<'_>> {
    let (&tag, &l) = (b.first()?, b.get(1)?);
    let (head, len) = if l < 0x80 {
        (2, l as usize)
    } else {
        let n = (l & 0x7F) as usize;
        if n == 0 || n > 4 {
            return None;
        }
        (2 + n, b.get(2..2 + n)?.iter().fold(0usize, |a, &x| a << 8 | x as usize))
    };
    let all = b.get(..head.checked_add(len)?)?;
    Some((tag, &all[head..], all, &b[all.len()..]))
}

#[derive(Debug, PartialEq)]
pub(super) struct Parsed<'a> {
    pub serial: &'a [u8],
    pub issuer: &'a [u8],
    /// Gültigkeit als FILETIME
    pub not_before: u64,
    pub not_after: u64,
    pub subject: &'a [u8],
}

/// UTCTime (0x17) bzw. GeneralizedTime (0x18) → FILETIME
pub(super) fn der_time(tag: u8, b: &[u8]) -> Option<u64> {
    let s = std::str::from_utf8(b).ok()?.strip_suffix('Z')?;
    let (y, r) = if tag == 0x17 {
        let y: i64 = s.get(..2)?.parse().ok()?;
        (if y >= 50 { 1900 + y } else { 2000 + y }, s.get(2..)?)
    } else {
        (s.get(..4)?.parse().ok()?, s.get(4..)?)
    };
    let p = |i: usize| r.get(i..i + 2)?.parse::<i64>().ok();
    let (m, d, hh, mm, ss) = (p(0)?, p(2)?, p(4)?, p(6)?, p(8)?);
    // Tage seit 1970 (gregorianisch)
    let (yy, mo) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = yy.div_euclid(400);
    let yoe = yy.rem_euclid(400);
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + (153 * mo + 2) / 5 + d - 1 - 719_468;
    Some(super::fs::filetime(days * 86400 + hh * 3600 + mm * 60 + ss, 0))
}

pub(super) fn parse(der: &[u8]) -> Option<Parsed<'_>> {
    let (_, cert, ..) = tlv(der)?;
    let (_, mut rest, ..) = tlv(cert)?; // tbsCertificate
    if rest.first() == Some(&0xA0) {
        rest = tlv(rest)?.3; // [0] version
    }
    let (_, serial, _, r) = tlv(rest)?;
    let (.., r) = tlv(r)?; // signature
    let (_, _, issuer, r) = tlv(r)?;
    let (_, validity, _, r) = tlv(r)?;
    let (_, _, subject, _) = tlv(r)?;
    let (t1, a, _, v) = tlv(validity)?;
    let (t2, b, ..) = tlv(v)?;
    Some(Parsed { serial, issuer, not_before: der_time(t1, a)?, not_after: der_time(t2, b)?, subject })
}

// ---- Kontexte ---------------------------------------------------------------------------------

struct Context {
    refs: u32,
    /// Position im Speicher, für CertEnumCertificatesInStore
    index: usize,
    store: usize,
    /// Zertifikate, die mit diesem zusammen kamen (aus derselben Unterschrift)
    family: Arc<Vec<Vec<u8>>>,
    /// Eigenschaften mit frei wählbarem Inhalt (CertSetCertificateContextProperty)
    props: HashMap<u32, Vec<u8>>,
    der: Vec<u8>,
    /// Speicher des Kontexts samt Zertifikat; Adressen darin stehen in der Struktur
    _block: Box<[u64]>,
}
#[derive(Default)]
struct State {
    next: usize,
    stores: HashMap<usize, Vec<Vec<u8>>>,
    /// Weitere Verweise auf einen Speicher (CertDuplicateStore)
    shared: HashMap<usize, u32>,
    contexts: HashMap<usize, Context>,
}
static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(STATE.lock().unwrap().get_or_insert_with(State::default))
}

/// CERT_CONTEXT { DWORD Encoding; BYTE* pbCert; DWORD cbCert; CERT_INFO* pInfo; HCERTSTORE store }
/// mit CERT_INFO und den Zertifikatbytes in einem Block. In CERT_INFO stehen Seriennummer,
/// Aussteller, Gültigkeit und Inhaber; die übrigen Felder bleiben 0.
fn new_context(s: &mut State, der: Vec<u8>, store: usize, index: usize) -> usize {
    let ps = wow::ptr_size();
    let info_at = info_offset();
    let der_at = info_at + 208;
    let mut serial: Vec<u8> = Vec::new();
    let p = parse(&der);
    if let Some(p) = &p {
        serial.extend(p.serial.iter().rev()); // CRYPT_INTEGER_BLOB: niedrigstes Byte zuerst
    }
    let serial_at = der_at + der.len();
    let mut block = vec![0u64; (serial_at + serial.len()).div_ceil(8) + 1].into_boxed_slice();
    let base = block.as_mut_ptr() as usize;
    // SAFETY: alle Adressen liegen im gerade angelegten Block
    unsafe {
        let put = |at: usize, v: usize| wow::put_ptr((base + at) as *mut u8, v);
        let put32 = |at: usize, v: u32| ((base + at) as *mut u32).write_unaligned(v);
        put32(0, X509_ASN_ENCODING);
        put(ps, base + der_at);
        put32(2 * ps, der.len() as u32);
        put(3 * ps, base + info_at);
        put(4 * ps, store);
        std::ptr::copy_nonoverlapping(der.as_ptr(), (base + der_at) as *mut u8, der.len());
        std::ptr::copy_nonoverlapping(serial.as_ptr(), (base + serial_at) as *mut u8, serial.len());
        if let Some(p) = &p {
            // CERT_INFO: Version, Serial{cb,p}, Algorithmus{OID, {cb,p}}, Issuer{cb,p},
            // NotBefore, NotAfter, Subject{cb,p}; DWORDs auf Zeigergröße aufgefüllt
            let i = info_at;
            let inside = |x: &[u8]| base + der_at + (x.as_ptr() as usize - der.as_ptr() as usize);
            put32(i, 2);
            put32(i + ps, serial.len() as u32);
            put(i + 2 * ps, base + serial_at);
            put32(i + 6 * ps, p.issuer.len() as u32);
            put(i + 7 * ps, inside(p.issuer));
            ((base + i + 8 * ps) as *mut u64).write_unaligned(p.not_before);
            ((base + i + 8 * ps + 8) as *mut u64).write_unaligned(p.not_after);
            put32(i + 8 * ps + 16, p.subject.len() as u32);
            put(i + 9 * ps + 16, inside(p.subject));
        }
    }
    s.contexts.insert(base, Context { refs: 1, index, store, family: Arc::default(), props: HashMap::new(), der, _block: block });
    base
}

/// Abstand von CERT_CONTEXT zu seinem CERT_INFO
pub(super) fn info_offset() -> usize {
    5 * wow::ptr_size()
}
/// Platz eines Kontexts in seinem Speicher
pub(super) fn position(ctx: usize) -> Option<usize> {
    with(|s| s.contexts.get(&ctx).map(|c| c.index))
}
pub(super) fn context_in(der: Vec<u8>, store: usize, index: usize) -> usize {
    with(|s| new_context(s, der, store, index))
}
/// Alle Zertifikate eines Speichers (leer bei unbekanntem Handle)
pub(super) fn certificates(store: usize) -> Vec<Vec<u8>> {
    with(|s| s.stores.get(&store).cloned().unwrap_or_default())
}
/// Zertifikat eines Kontexts
pub(super) fn certificate(ctx: usize) -> Option<Vec<u8>> {
    with(|s| s.contexts.get(&ctx).map(|c| c.der.clone()))
}
/// Kontext ohne Speicher (Element einer Kette)
pub(super) fn context(der: Vec<u8>) -> usize {
    with(|s| new_context(s, der, 0, 0))
}
/// Kontexte für alle Zertifikate einer Unterschrift. Wie unter Windows findet eine spätere Kettenprüfung über einen
/// von ihnen auch die übrigen, selbst wenn die Unterschrift längst freigegeben ist.
pub(super) fn family(list: &[Vec<u8>]) -> Vec<usize> {
    let all = Arc::new(list.to_vec());
    with(|s| {
        let one = |der: &Vec<u8>| {
            let h = new_context(s, der.clone(), 0, 0);
            if let Some(c) = s.contexts.get_mut(&h) {
                c.family = all.clone();
            }
            h
        };
        list.iter().map(one).collect()
    })
}
/// Womit sich die Kette eines Kontexts ergänzen lässt: sein Speicher und die Zertifikate, die mit ihm kamen
pub(super) fn companions(ctx: usize) -> Vec<Vec<u8>> {
    with(|s| {
        let Some(c) = s.contexts.get(&ctx) else { return Vec::new() };
        c.family.iter().chain(s.stores.get(&c.store).into_iter().flatten()).cloned().collect()
    })
}
pub(super) fn free_context(ctx: usize) {
    with(|s| release(s, ctx));
}

fn open(name: &str) -> usize {
    let list = match name.to_ascii_uppercase().rsplit('\\').next().unwrap_or("") {
        "ROOT" => system_roots(),
        "CA" | "MY" | "TRUST" | "DISALLOWED" => Vec::new(),
        _ => {
            teb::set_last_error(ERROR_FILE_NOT_FOUND);
            return 0;
        }
    };
    new_store(list)
}
/// Speicher mit diesen Zertifikaten; `close_store` gibt ihn frei
pub(super) fn new_store(list: Vec<Vec<u8>>) -> usize {
    with(|s| {
        s.next += 8;
        let h = 0x4353_0000 + s.next;
        s.stores.insert(h, list);
        h
    })
}

unsafe extern "win64" fn CertOpenSystemStoreW(_prov: usize, name: *const u16) -> usize {
    open(&super::fs::str_w(name).unwrap_or_default())
}
unsafe extern "win64" fn CertOpenSystemStoreA(_prov: usize, name: *const u8) -> usize {
    open(&super::fs::str_a(name).unwrap_or_default())
}
/// Nur was in der Registry dieses Orts steht (CERT_STORE_PROV_SYSTEM_REGISTRY): Browser holen sich
/// damit selbst ergänzte Zertifikate, die mitgelieferten kennen sie schon.
fn open_registry(name: &str, flags: u32) -> usize {
    const LOCATION: u32 = 0x00FF_0000;
    const LOCAL_MACHINE: u32 = 2 << 16;
    match name.to_ascii_uppercase().as_str() {
        "ROOT" if flags & LOCATION == LOCAL_MACHINE => new_store(local_roots()),
        "ROOT" | "CA" | "MY" | "TRUST" | "DISALLOWED" | "TRUSTEDPEOPLE" => new_store(Vec::new()),
        _ => {
            teb::set_last_error(ERROR_FILE_NOT_FOUND);
            0
        }
    }
}
/// CERT_STORE_PROV_MEMORY 2, _COLLECTION 11, _SYSTEM_A 9, _SYSTEM_W 10, _SYSTEM_REGISTRY_A 12, _W 13
unsafe extern "win64" fn CertOpenStore(provider: usize, _enc: u32, _prov: usize, flags: u32, para: usize) -> usize {
    match provider {
        2 | 11 => new_store(Vec::new()),
        9 => CertOpenSystemStoreA(0, para as *const u8),
        10 => CertOpenSystemStoreW(0, para as *const u16),
        12 => open_registry(&super::fs::str_a(para as *const u8).unwrap_or_default(), flags),
        13 => open_registry(&super::fs::str_w(para as *const u16).unwrap_or_default(), flags),
        _ => {
            teb::set_last_error(ERROR_NOT_SUPPORTED);
            0
        }
    }
}
/// Sammelspeicher: übernimmt die Zertifikate des Mitglieds zum Zeitpunkt des Aufrufs
extern "win64" fn CertAddStoreToCollection(collection: usize, member: usize, _flags: u32, _priority: u32) -> i32 {
    with(|s| {
        // NULL als Mitglied prüft laut Dokumentation nur, ob es ein Sammelspeicher ist
        let list = if member == 0 { Some(Vec::new()) } else { s.stores.get(&member).cloned() };
        let (Some(list), true) = (list, s.stores.contains_key(&collection)) else {
            teb::set_last_error(ERROR_INVALID_PARAMETER);
            return 0;
        };
        s.stores.entry(collection).or_default().extend(list);
        1
    })
}
/// Unsere Speicher ändern sich außerhalb des Programms nicht: Neu einlesen (CERT_STORE_CTRL_RESYNC,
/// _AUTO_RESYNC) hat nichts zu tun, auf Änderungen warten (_NOTIFY_CHANGE) wird abgelehnt.
extern "win64" fn CertControlStore(store: usize, _flags: u32, control: u32, _para: usize) -> i32 {
    const RESYNC: u32 = 1;
    const AUTO_RESYNC: u32 = 4;
    let error = match control {
        _ if !with(|s| s.stores.contains_key(&store)) => ERROR_INVALID_PARAMETER,
        RESYNC | AUTO_RESYNC => return 1,
        _ => ERROR_NOT_SUPPORTED,
    };
    teb::set_last_error(error);
    0
}
/// Sperrlisten gibt es in keinem Speicher
extern "win64" fn CertEnumCRLsInStore(_store: usize, _prev: usize) -> usize {
    teb::set_last_error(CRYPT_E_NOT_FOUND);
    0
}
extern "win64" fn CertFreeCRLContext(_ctx: usize) -> i32 {
    1
}
pub(super) fn close_store(store: usize) {
    with(|s| s.stores.remove(&store));
}
/// Kontexte bleiben gültig, bis sie freigegeben werden (sie enthalten ihre Daten selbst)
/// Derselbe Speicher mit einem Verweis mehr; er bleibt bis zum letzten CertCloseStore
extern "win64" fn CertDuplicateStore(store: usize) -> usize {
    with(|s| {
        if s.stores.contains_key(&store) {
            *s.shared.entry(store).or_insert(0) += 1;
        }
    });
    store
}
extern "win64" fn CertCloseStore(store: usize, _flags: u32) -> i32 {
    let more = with(|s| s.shared.get_mut(&store).filter(|n| **n > 0).map(|n| *n -= 1)).is_some();
    if more {
        return 1;
    }
    if store != 0 && with(|s| s.stores.remove(&store)).is_none() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    1
}

fn release(s: &mut State, ctx: usize) {
    if let Some(c) = s.contexts.get_mut(&ctx) {
        c.refs -= 1;
        if c.refs == 0 {
            s.contexts.remove(&ctx);
        }
    }
}

/// Nächstes Zertifikat; der vorige Kontext wird dabei freigegeben
extern "win64" fn CertEnumCertificatesInStore(store: usize, prev: usize) -> usize {
    with(|s| {
        let i = if prev == 0 { 0 } else { s.contexts.get(&prev).map_or(usize::MAX - 1, |c| c.index) + 1 };
        release(s, prev);
        let Some(der) = s.stores.get(&store).and_then(|l| l.get(i)).cloned() else {
            teb::set_last_error(CRYPT_E_NOT_FOUND);
            return 0;
        };
        new_context(s, der, store, i)
    })
}
extern "win64" fn CertDuplicateCertificateContext(ctx: usize) -> usize {
    with(|s| {
        if let Some(c) = s.contexts.get_mut(&ctx) {
            c.refs += 1;
        }
    });
    ctx
}
extern "win64" fn CertFreeCertificateContext(ctx: usize) -> i32 {
    with(|s| release(s, ctx));
    1
}
/// Einzelnes Zertifikat ohne Speicher
unsafe extern "win64" fn CertCreateCertificateContext(_enc: u32, data: *const u8, len: u32) -> usize {
    if data.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let der = std::slice::from_raw_parts(data, len as usize).to_vec();
    if parse(&der).is_none() {
        teb::set_last_error(0x8009_310B); // CRYPT_E_ASN1_BADTAG
        return 0;
    }
    context(der)
}
/// Zertifikat aufnehmen. Vorhandenes: CERT_STORE_ADD_NEW (1) lehnt ab, _USE_EXISTING (2) und
/// _REPLACE_EXISTING (3) behalten eines, _ALWAYS (4) fügt es erneut an.
pub(super) unsafe extern "win64" fn CertAddEncodedCertificateToStore(
    store: usize,
    _enc: u32,
    data: *const u8,
    len: u32,
    disposition: u32,
    out: *mut u8,
) -> i32 {
    if data.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let der = std::slice::from_raw_parts(data, len as usize).to_vec();
    if parse(&der).is_none() {
        teb::set_last_error(0x8009_310B); // CRYPT_E_ASN1_BADTAG
        return 0;
    }
    with(|s| {
        // Ohne Speicher legt der Aufruf nur einen Kontext an
        let mut index = 0;
        if store != 0 {
            let Some(l) = s.stores.get_mut(&store) else {
                teb::set_last_error(ERROR_INVALID_PARAMETER);
                return 0;
            };
            match l.iter().position(|c| *c == der) {
                Some(_) if disposition == 1 => {
                    teb::set_last_error(0x8009_2005); // CRYPT_E_EXISTS
                    return 0;
                }
                Some(i) if disposition != 4 => index = i,
                _ => {
                    index = l.len();
                    l.push(der.clone());
                }
            }
        }
        if !out.is_null() {
            let c = new_context(s, der, store, index);
            wow::put_ptr(out, c);
        }
        1
    })
}

/// Eigenschaften, deren Wert ein CRYPT_DATA_BLOB ist: Anzeigename (11), OCSP-Antwort (70) und
/// eigene ab CERT_FIRST_USER_PROP_ID
fn is_blob(id: u32) -> bool {
    matches!(id, 11 | 70) || id >= 0x8000
}
/// Gilt für diesen Kontext; `value` NULL löscht. Andere Arten (Verweise auf Schlüssel) lehnt der
/// Aufruf ab, statt sie still zu vergessen.
unsafe extern "win64" fn CertSetCertificateContextProperty(ctx: usize, id: u32, _flags: u32, value: *const u8) -> i32 {
    if !is_blob(id) {
        teb::set_last_error(ERROR_NOT_SUPPORTED);
        return 0;
    }
    let data = (!value.is_null()).then(|| {
        let (n, p) = ((value as *const u32).read_unaligned() as usize, wow::get_ptr(value.add(wow::ptr_size())) as *const u8);
        if p.is_null() {
            Vec::new()
        } else {
            std::slice::from_raw_parts(p, n).to_vec()
        }
    });
    with(|s| {
        let Some(c) = s.contexts.get_mut(&ctx) else {
            teb::set_last_error(ERROR_INVALID_PARAMETER);
            return 0;
        };
        match data {
            Some(d) => c.props.insert(id, d),
            None => c.props.remove(&id),
        };
        1
    })
}
unsafe extern "win64" fn CertGetCertificateContextProperty(ctx: usize, id: u32, out: *mut u8, len: *mut u32) -> i32 {
    let Some(d) = with(|s| s.contexts.get(&ctx).and_then(|c| c.props.get(&id)).cloned()) else {
        teb::set_last_error(CRYPT_E_NOT_FOUND);
        return 0;
    };
    if len.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let have = len.read_unaligned() as usize;
    len.write_unaligned(d.len() as u32);
    if !out.is_null() {
        if have < d.len() {
            teb::set_last_error(234); // ERROR_MORE_DATA
            return 0;
        }
        std::ptr::copy_nonoverlapping(d.as_ptr(), out, d.len());
    }
    1
}
/// Zwecke aus einer ExtKeyUsageSyntax (RFC 5280, 4.2.1.12) als Text
fn purposes(list: &[u8]) -> Vec<String> {
    let mut rest = tlv(list).map_or(&[][..], |t| t.1);
    let mut all = Vec::new();
    while let Some((6, id, _, more)) = tlv(rest) {
        all.push(super::certmsg::oid_string(id));
        rest = more;
    }
    all
}
/// Zwecke eines Zertifikats aus der Erweiterung und aus der angehefteten Eigenschaft. Gibt es beides, gilt ohne Flag
/// nur, was in beiden steht. Eine leere Liste mit CRYPT_E_NOT_FOUND heißt „für jeden Zweck“, mit 0 „für keinen“.
unsafe extern "win64" fn CertGetEnhancedKeyUsage(ctx: usize, flags: u32, usage: *mut u8, len: *mut u32) -> i32 {
    const EXTENSION_ONLY: u32 = 2; // CERT_FIND_EXT_ONLY_ENHKEY_USAGE_FLAG
    const PROPERTY_ONLY: u32 = 4; // CERT_FIND_PROP_ONLY_ENHKEY_USAGE_FLAG
    const PROPERTY: u32 = 9; // CERT_ENHKEY_USAGE_PROP_ID
    let found = with(|s| s.contexts.get(&ctx).map(|c| (c.der.clone(), c.props.get(&PROPERTY).cloned())));
    let Some((der, property)) = found.filter(|_| !len.is_null()) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let extension = super::certfind::extension(&der, &[0x55, 0x1D, 37]).filter(|_| flags & PROPERTY_ONLY == 0).map(|l| purposes(&l));
    let property = property.filter(|_| flags & EXTENSION_ONLY == 0).map(|l| purposes(&l));
    let list = match (extension, property) {
        (Some(e), Some(p)) => Some(e.into_iter().filter(|o| p.contains(o)).collect()),
        (e, p) => e.or(p),
    };
    if list.is_none() && flags & (EXTENSION_ONLY | PROPERTY_ONLY) != 0 {
        teb::set_last_error(CRYPT_E_NOT_FOUND);
        return 0;
    }
    let result = if list.is_none() { CRYPT_E_NOT_FOUND } else { 0 };
    let list: Vec<String> = list.unwrap_or_default();
    // CTL_USAGE { cUsageIdentifier, rgpszUsageIdentifier }, dahinter die Zeiger und die Texte
    let ps = wow::ptr_size();
    let texts_at = (2 + list.len()) * ps;
    let need = texts_at + list.iter().map(|o| o.len() + 1).sum::<usize>();
    let have = len.read_unaligned() as usize;
    len.write_unaligned(need as u32);
    if !usage.is_null() {
        if have < need {
            teb::set_last_error(234); // ERROR_MORE_DATA
            return 0;
        }
        std::ptr::write_bytes(usage, 0, need);
        (usage as *mut u32).write_unaligned(list.len() as u32);
        if !list.is_empty() {
            wow::put_ptr(usage.add(ps), usage as usize + 2 * ps);
        }
        let mut at = texts_at;
        for (i, o) in list.iter().enumerate() {
            wow::put_ptr(usage.add((2 + i) * ps), usage as usize + at);
            std::ptr::copy_nonoverlapping(o.as_ptr(), usage.add(at), o.len());
            at += o.len() + 1;
        }
    }
    teb::set_last_error(result);
    1
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        CertDuplicateStore,
        CertOpenSystemStoreW,
        CertOpenSystemStoreA,
        CertOpenStore,
        CertCloseStore,
        CertAddStoreToCollection,
        CertControlStore,
        CertEnumCRLsInStore,
        CertFreeCRLContext,
        CertEnumCertificatesInStore,
        CertDuplicateCertificateContext,
        CertFreeCertificateContext,
        CertCreateCertificateContext,
        CertAddEncodedCertificateToStore,
        CertSetCertificateContextProperty,
        CertGetCertificateContextProperty,
        CertGetEnhancedKeyUsage,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zeiten() {
        assert_eq!(der_time(0x17, b"700101000000Z"), Some(116_444_736_000_000_000));
        assert_eq!(der_time(0x18, b"20240229120000Z"), Some(116_444_736_000_000_000 + 1_709_208_000 * 10_000_000));
        assert_eq!(der_time(0x17, b"kaputt"), None);
    }

    #[test]
    fn beschaedigte_daten() {
        assert_eq!(parse(&[0x30, 0x82, 0xFF, 0xFF, 0x30]), None);
        assert_eq!(tlv(&[0x30]), None);
    }
}
