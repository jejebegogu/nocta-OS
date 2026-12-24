#![allow(non_snake_case)]
//! crypt32.dll: Zertifikate suchen, vergleichen und benennen.
//!
//! Quellen: Microsoft-Dokumentation „CertFindCertificateInStore“, „CertAddCertificateContextToStore“,
//! „CertCompareCertificateName“, „CertVerifyTimeValidity“, „CertGetIntendedKeyUsage“,
//! „CertGetNameStringW“, „CertFindChainInStore“, „CryptQueryObject“; RFC 5280 (Namen, Erweiterungen).
//!
//! Private Schlüssel, signierte Nachrichten (PKCS #7) und Kataloge gibt es nicht: Diese Aufrufe
//! melden das als Fehler (KI-PE-037).

use super::certstore::{self, tlv};
use crate::{teb, wow};
use sha1::{Digest, Sha1};

const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_HANDLE: u32 = 6;
const CRYPT_E_NOT_FOUND: u32 = 0x8009_2004;
const CRYPT_E_NO_KEY_PROPERTY: u32 = 0x8009_200B;

fn failed(code: u32) -> i32 {
    teb::set_last_error(code);
    0
}

/// CRYPT_DATA_BLOB { DWORD cbData; BYTE* pbData }
unsafe fn blob(p: *const u8) -> Vec<u8> {
    let data = wow::get_ptr(p.add(wow::ptr_size())) as *const u8;
    if data.is_null() {
        return Vec::new();
    }
    std::slice::from_raw_parts(data, (p as *const u32).read_unaligned() as usize).to_vec()
}

// ---- Namen --------------------------------------------------------------------------------------

/// Teile eines Namens in der Reihenfolge des Zertifikats: (OID als Bytes, Text)
fn name_parts(name: &[u8]) -> Vec<(Vec<u8>, String)> {
    let mut out = Vec::new();
    let Some((_, mut sets, ..)) = tlv(name) else { return out };
    while let Some((_, mut set, _, next)) = tlv(sets) {
        while let Some((_, pair, _, more)) = tlv(set) {
            if let Some((_, oid, _, r)) = tlv(pair) {
                if let Some((tag, v, ..)) = tlv(r) {
                    out.push((oid.to_vec(), text(tag, v)));
                }
            }
            set = more;
        }
        sets = next;
    }
    out
}
/// BMPString (0x1E) ist UTF-16, höchstes Byte zuerst; T61String (0x14) lesen wir als Latin-1
fn text(tag: u8, v: &[u8]) -> String {
    match tag {
        0x1E => String::from_utf16_lossy(&v.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        0x14 => v.iter().map(|&b| b as char).collect(),
        _ => String::from_utf8_lossy(v).into_owned(),
    }
}
/// „2.5.4.3“ → Bytes, wie sie im Zertifikat stehen
pub(super) fn oid_bytes(s: &str) -> Option<Vec<u8>> {
    let n: Vec<u32> = s.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let first = n.first()?.checked_mul(40)?.checked_add(*n.get(1)?)?;
    let mut out = Vec::new();
    for v in std::iter::once(first).chain(n[2..].iter().copied()) {
        let groups = (32 - v.leading_zeros()).div_ceil(7).max(1);
        out.extend((0..groups).rev().map(|i| (v >> (7 * i)) as u8 & 0x7F | if i > 0 { 0x80 } else { 0 }));
    }
    Some(out)
}

const CN: &[u8] = &[0x55, 4, 3];
const OU: &[u8] = &[0x55, 4, 11];
const O: &[u8] = &[0x55, 4, 10];
/// emailAddress aus PKCS #9
const MAIL: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 1, 9, 1];
const ALT_NAME: &[u8] = &[0x55, 0x1D, 17];
const KEY_USAGE: &[u8] = &[0x55, 0x1D, 15];

/// Inhalt einer Erweiterung (RFC 5280, 4.2)
fn extension(der: &[u8], oid: &[u8]) -> Option<Vec<u8>> {
    let (_, cert, ..) = tlv(der)?;
    let (_, mut rest, ..) = tlv(cert)?;
    while let Some((tag, inner, _, next)) = tlv(rest) {
        if tag == 0xA3 {
            let (_, mut list, ..) = tlv(inner)?;
            while let Some((_, ext, _, more)) = tlv(list) {
                let (_, id, _, mut r) = tlv(ext)?;
                if id == oid {
                    if r.first() == Some(&1) {
                        r = tlv(r)?.3; // critical
                    }
                    return Some(tlv(r)?.1.to_vec());
                }
                list = more;
            }
        }
        rest = next;
    }
    None
}
/// Erster anderer Name der Art (1: E-Mail, 2: DNS) aus subjectAltName
fn alt_name(der: &[u8], kind: u8) -> Option<String> {
    let e = extension(der, ALT_NAME)?;
    let (_, mut list, ..) = tlv(&e)?;
    while let Some((tag, v, _, next)) = tlv(list) {
        if tag == 0x80 | kind {
            return Some(String::from_utf8_lossy(v).into_owned());
        }
        list = next;
    }
    None
}

/// Werte im Namen des Inhabers, in der Reihenfolge des Zertifikats
pub(super) fn subject_values(der: &[u8]) -> Vec<String> {
    certstore::parse(der).map(|p| name_parts(p.subject).into_iter().map(|n| n.1).collect()).unwrap_or_default()
}

/// CERT_NAME_EMAIL 1, _RDN 2, _ATTR 3, _SIMPLE_DISPLAY 4, _FRIENDLY_DISPLAY 5, _DNS 6
fn name_string(der: &[u8], kind: u32, issuer: bool, attr: Option<&str>) -> Option<String> {
    let p = certstore::parse(der)?;
    let parts = name_parts(if issuer { p.issuer } else { p.subject });
    let get = |oid: &[u8]| parts.iter().find(|(o, _)| o == oid).map(|(_, v)| v.clone());
    // Andere Namen des Ausstellers stehen in einer Erweiterung, die hier niemand auswertet
    let alt = |k| if issuer { None } else { alt_name(der, k) };
    let display = || get(CN).or_else(|| get(OU)).or_else(|| get(O)).or_else(|| get(MAIL)).or_else(|| parts.first().map(|p| p.1.clone()));
    match kind {
        1 => alt(1).or_else(|| get(MAIL)),
        2 => Some(parts.iter().map(|p| p.1.as_str()).collect::<Vec<_>>().join(", ")),
        3 => get(&oid_bytes(attr?)?),
        4 | 5 => display(),
        6 => alt(2).or_else(|| get(CN)),
        _ => None,
    }
}
/// Länge samt abschließender Null; ohne Namen eine leere Zeichenkette (Rückgabe 1)
unsafe extern "win64" fn CertGetNameStringW(ctx: usize, kind: u32, flags: u32, para: *const u8, out: *mut u16, len: u32) -> u32 {
    const ISSUER: u32 = 1;
    let attr = if kind == 3 { super::fs::str_a(para) } else { None };
    let s = certstore::certificate(ctx).and_then(|d| name_string(&d, kind, flags & ISSUER != 0, attr.as_deref()));
    let mut w: Vec<u16> = s.unwrap_or_default().encode_utf16().collect();
    if out.is_null() || len == 0 {
        return w.len() as u32 + 1;
    }
    w.truncate(len as usize - 1);
    w.push(0);
    std::ptr::copy_nonoverlapping(w.as_ptr(), out, w.len());
    w.len() as u32
}
unsafe extern "win64" fn CertGetNameStringA(ctx: usize, kind: u32, flags: u32, para: *const u8, out: *mut u8, len: u32) -> u32 {
    let mut w = vec![0u16; CertGetNameStringW(ctx, kind, flags, para, std::ptr::null_mut(), 0) as usize];
    CertGetNameStringW(ctx, kind, flags, para, w.as_mut_ptr(), w.len() as u32);
    w.pop();
    let mut b = String::from_utf16_lossy(&w).into_bytes();
    if out.is_null() || len == 0 {
        return b.len() as u32 + 1;
    }
    b.truncate(len as usize - 1);
    b.push(0);
    std::ptr::copy_nonoverlapping(b.as_ptr(), out, b.len());
    b.len() as u32
}
/// Eintrag eines Feldes CERT_EXTENSION { pszObjId, fCritical, Value { cbData, pbData } }
unsafe extern "win64" fn CertFindExtension(oid: *const u8, n: u32, list: usize) -> usize {
    let size = 4 * crate::wow::ptr_size();
    let want = super::fs::str_a(oid);
    (0..n as usize)
        .map(|i| list + i * size)
        .find(|e| want.is_some() && super::fs::str_a(crate::wow::get_ptr(*e as *const u8) as *const u8) == want)
        .unwrap_or(0)
}
unsafe extern "win64" fn CertCompareCertificateName(_enc: u32, a: *const u8, b: *const u8) -> i32 {
    (!a.is_null() && !b.is_null() && blob(a) == blob(b)) as i32
}

// ---- Suchen ---------------------------------------------------------------------------------------

/// CERT_FIND_…: Vergleich in den oberen, Feld in den unteren 16 Bit
unsafe fn matcher(find: u32, para: *const u8) -> Result<Box<dyn Fn(&[u8]) -> bool>, u32> {
    const ISSUER: u32 = 4;
    const SUBJECT: u32 = 7;
    let of_issuer = match find & 0xFFFF {
        ISSUER => true,
        0 | SUBJECT => false,
        _ => return Err(ERROR_NOT_SUPPORTED),
    };
    if find >> 16 == 0 {
        return Ok(Box::new(|_| true)); // CERT_FIND_ANY
    }
    if para.is_null() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let given = || certstore::certificate(para as usize).ok_or(ERROR_INVALID_PARAMETER);
    Ok(match find >> 16 {
        1 => {
            let hash = blob(para);
            Box::new(move |d| Sha1::digest(d)[..] == hash[..])
        }
        2 => {
            let name = blob(para);
            Box::new(move |d| certstore::parse(d).is_some_and(|p| name == if of_issuer { p.issuer } else { p.subject }))
        }
        8 => {
            let part = super::fs::str_w(para as *const u16).unwrap_or_default().to_lowercase();
            Box::new(move |d| name_string(d, 2, of_issuer, None).is_some_and(|n| n.to_lowercase().contains(&part)))
        }
        11 => {
            // CERT_INFO: Seriennummer (niedrigstes Byte zuerst) und Aussteller
            let ps = wow::ptr_size();
            let (serial, issuer) = (blob(para.add(ps)), blob(para.add(6 * ps)));
            Box::new(move |d| certstore::parse(d).is_some_and(|p| p.issuer == issuer && p.serial.iter().rev().eq(serial.iter())))
        }
        12 => {
            let child = given()?;
            Box::new(move |d| certstore::parse(&child).zip(certstore::parse(d)).is_some_and(|(c, p)| c.issuer == p.subject))
        }
        13 => {
            let same = given()?;
            Box::new(move |d| d == same)
        }
        _ => return Err(ERROR_NOT_SUPPORTED),
    })
}
/// Nächstes passendes Zertifikat; der vorige Kontext wird in jedem Fall freigegeben
unsafe extern "win64" fn CertFindCertificateInStore(
    store: usize,
    _enc: u32,
    _flags: u32,
    find: u32,
    para: *const u8,
    prev: usize,
) -> usize {
    let from = certstore::position(prev).map_or(0, |i| i + 1);
    // Vor dem Freigeben auswerten: `para` darf im vorigen Kontext liegen
    let m = matcher(find, para);
    certstore::free_context(prev);
    let m = match m {
        Ok(m) => m,
        Err(e) => return failed(e) as usize,
    };
    match certstore::certificates(store).into_iter().enumerate().skip(from).find(|(_, d)| m(d)) {
        Some((i, der)) => certstore::context_in(der, store, i),
        None => failed(CRYPT_E_NOT_FOUND) as usize,
    }
}
unsafe extern "win64" fn CertAddCertificateContextToStore(store: usize, ctx: usize, disposition: u32, out: *mut u8) -> i32 {
    match certstore::certificate(ctx) {
        Some(d) => certstore::CertAddEncodedCertificateToStore(store, 1, d.as_ptr(), d.len() as u32, disposition, out),
        None => failed(ERROR_INVALID_PARAMETER),
    }
}
/// Ketten zu eigenen Zertifikaten mit Schlüssel: Es gibt keine, der Speicher „MY“ ist leer
extern "win64" fn CertFindChainInStore(_store: usize, _enc: u32, _flags: u32, _kind: u32, _para: usize, _prev: usize) -> usize {
    failed(CRYPT_E_NOT_FOUND) as usize
}

// ---- Gültigkeit und Zweck ---------------------------------------------------------------------------

/// -1: noch nicht gültig, 0: gültig, 1: abgelaufen
unsafe extern "win64" fn CertVerifyTimeValidity(time: *const u64, info: *const u8) -> i32 {
    let now = if time.is_null() {
        let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        super::fs::filetime(d.as_secs() as i64, d.subsec_nanos() as i64)
    } else {
        time.read_unaligned()
    };
    let span = info.add(8 * wow::ptr_size()) as *const u64;
    if now < span.read_unaligned() {
        -1
    } else {
        (now > span.add(1).read_unaligned()) as i32
    }
}
/// Ohne Angabe im Zertifikat 0 mit GetLastError 0, wie beschrieben
unsafe extern "win64" fn CertGetIntendedKeyUsage(_enc: u32, info: usize, out: *mut u8, len: u32) -> i32 {
    if out.is_null() {
        return failed(ERROR_INVALID_PARAMETER);
    }
    std::ptr::write_bytes(out, 0, len as usize);
    // CERT_INFO unserer Kontexte liegt fest hinter dem CERT_CONTEXT
    let Some(der) = certstore::certificate(info.wrapping_sub(certstore::info_offset())) else {
        return failed(ERROR_INVALID_PARAMETER);
    };
    let Some(e) = extension(&der, KEY_USAGE) else { return failed(0) };
    // BIT STRING: erstes Byte zählt unbenutzte Bits
    let Some((3, bits, ..)) = tlv(&e) else { return failed(0) };
    for (i, b) in bits.iter().skip(1).take(len as usize).enumerate() {
        out.add(i).write(*b);
    }
    1
}

// ---- Nicht vorhanden ---------------------------------------------------------------------------------

unsafe extern "win64" fn CryptAcquireCertificatePrivateKey(
    _ctx: usize,
    _flags: u32,
    _para: usize,
    key: *mut u8,
    _spec: usize,
    _free: usize,
) -> i32 {
    if !key.is_null() {
        wow::put_ptr(key, 0);
    }
    failed(CRYPT_E_NO_KEY_PROPERTY)
}
#[allow(clippy::too_many_arguments)]
extern "win64" fn CryptQueryObject(
    _object: u32,
    _data: usize,
    _content: u32,
    _format: u32,
    _flags: u32,
    _enc: usize,
    _content_out: usize,
    _format_out: usize,
    _store: usize,
    _message: usize,
    _context: usize,
) -> i32 {
    failed(ERROR_NOT_SUPPORTED)
}
/// Nachrichten vergibt dieses Modul nie; NULL zu schließen ist erlaubt
extern "win64" fn CryptMsgClose(message: usize) -> i32 {
    if message == 0 {
        1
    } else {
        failed(ERROR_INVALID_HANDLE)
    }
}
extern "win64" fn CryptMsgGetParam(_message: usize, _kind: u32, _index: u32, _out: usize, _len: usize) -> i32 {
    failed(ERROR_INVALID_HANDLE)
}
#[allow(clippy::too_many_arguments)]
extern "win64" fn CryptVerifyCertificateSignatureEx(
    _prov: usize,
    _enc: u32,
    _subject_kind: u32,
    _subject: usize,
    _issuer_kind: u32,
    _issuer: usize,
    _flags: u32,
    _extra: usize,
) -> i32 {
    failed(ERROR_NOT_SUPPORTED)
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        CertGetNameStringA,
        CertFindExtension,
        CertGetNameStringW,
        CertCompareCertificateName,
        CertFindCertificateInStore,
        CertAddCertificateContextToStore,
        CertFindChainInStore,
        CertVerifyTimeValidity,
        CertGetIntendedKeyUsage,
        CryptAcquireCertificatePrivateKey,
        CryptQueryObject,
        CryptMsgClose,
        CryptMsgGetParam,
        CryptVerifyCertificateSignatureEx,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oids() {
        assert_eq!(oid_bytes("2.5.4.3").as_deref(), Some(CN));
        assert_eq!(oid_bytes("1.2.840.113549.1.9.1").as_deref(), Some(MAIL));
        assert_eq!(oid_bytes("quatsch"), None);
    }

    #[test]
    fn stammzertifikate_haben_namen_und_zweck() {
        // Auf Rechnern ohne ca-certificates ist die Liste leer
        for d in certstore::system_roots() {
            assert!(name_string(&d, 4, false, None).is_some_and(|n| !n.is_empty()));
            assert!(extension(&d, &[1, 2, 3]).is_none());
        }
    }
}
