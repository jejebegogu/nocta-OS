#![allow(non_snake_case)]
//! crypt32.dll: signierte Nachrichten (PKCS #7) lesen, Dateien nach Unterschriften befragen, einzelne
//! ASN.1-Strukturen auspacken.
//!
//! Quellen: Microsoft-Dokumentation „CryptQueryObject“, „CryptMsgOpenToDecode“, „CryptMsgUpdate“,
//! „CryptMsgGetParam“, „CMSG_SIGNER_INFO“, „CRYPT_ATTRIBUTE“, „CryptDecodeObjectEx“, „CertNameToStrW“ und
//! „Windows Authenticode Portable Executable Signature Format“ (SpcSpOpusInfo); RFC 2315 und RFC 5652.
//!
//! Nur lesen: Prüfen (CryptMsgControl), Unterschreiben, verschlüsselte und an Dateien angehängte Nachrichten ohne
//! feste Länge (BER) fehlen (KI-PE-037). Ob eine Unterschrift echt ist, sagt `WinVerifyTrust`.

use super::certfind::{blob, failed, text};
use super::certstore::{self, der_time, parse, tlv};
use super::{authenticode, crypt32, fs};
use crate::wow;
use std::collections::BTreeMap;
use std::sync::Mutex;

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_MORE_DATA: u32 = 234;
const CRYPT_E_MSG_ERROR: u32 = 0x8009_1001;
const CRYPT_E_INVALID_MSG_TYPE: u32 = 0x8009_1004;
const CRYPT_E_INVALID_INDEX: u32 = 0x8009_1008;
const CRYPT_E_ATTRIBUTES_MISSING: u32 = 0x8009_100F;
const CRYPT_E_NO_MATCH: u32 = 0x8009_2009;
const CRYPT_E_ASN1_BADTAG: u32 = 0x8009_310B;
/// X509_ASN_ENCODING | PKCS_7_ASN_ENCODING
const ENCODING: u32 = 0x1_0001;
/// 1.2.840.113549.1.7.2 und .1
const SIGNED_DATA: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 1, 7, 2];
const DATA: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 1, 7, 1];

// ---- Strukturen für das Programm -----------------------------------------------------------------------------

/// Struktur samt allem, worauf sie zeigt, in einem Stück. Die Strukturen hier bestehen nur aus Feldern in
/// Zeigergröße (Zahlen sind durch den Zeiger dahinter aufgefüllt), deshalb zählt `Image` in Feldern.
pub(super) struct Image {
    ps: usize,
    bytes: Vec<u8>,
    /// Stellen, an denen ein Abstand steht, der zur Adresse werden muss
    pointers: Vec<usize>,
}
impl Image {
    pub(super) fn new(fields: usize) -> Image {
        let ps = wow::ptr_size();
        Image { ps, bytes: vec![0; fields * ps], pointers: Vec::new() }
    }
    /// Platz für `fields` Felder am Ende
    pub(super) fn more(&mut self, fields: usize) -> usize {
        self.bytes.resize(self.bytes.len().next_multiple_of(8), 0);
        let at = self.bytes.len();
        self.bytes.resize(at + fields * self.ps, 0);
        at
    }
    /// Zahl in Feld `i` der Struktur bei `at`
    pub(super) fn number(&mut self, at: usize, i: usize, v: u32) {
        let o = at + i * self.ps;
        self.bytes[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }
    pub(super) fn point(&mut self, at: usize, i: usize, to: usize) {
        let o = at + i * self.ps;
        self.bytes[o..o + 4].copy_from_slice(&(to as u32).to_le_bytes());
        self.pointers.push(o);
    }
    fn data(&mut self, at: usize, i: usize, v: &[u8]) {
        let to = self.more(0);
        self.bytes.extend(v);
        self.point(at, i, to);
    }
    /// CRYPT_DATA_BLOB; leer bleibt der Zeiger NULL
    fn blob(&mut self, at: usize, i: usize, v: &[u8]) {
        self.number(at, i, v.len() as u32);
        if !v.is_empty() {
            self.data(at, i + 1, v);
        }
    }
    fn oid(&mut self, at: usize, i: usize, id: &[u8]) {
        let mut s = oid_string(id).into_bytes();
        s.push(0);
        self.data(at, i, &s);
    }
    pub(super) fn wide(&mut self, at: usize, i: usize, s: &str) {
        let b: Vec<u8> = s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        self.data(at, i, &b);
    }
    /// CRYPT_ALGORITHM_IDENTIFIER { pszObjId, Parameters } aus der SEQUENCE
    fn algorithm(&mut self, at: usize, i: usize, seq: &[u8]) -> Option<()> {
        let (6, id, _, params) = tlv(tlv(seq)?.1)? else { return None };
        self.oid(at, i, id);
        self.blob(at, i + 1, params);
        Some(())
    }
    /// CRYPT_ATTRIBUTES { cAttr, rgAttr } mit CRYPT_ATTRIBUTE { pszObjId, cValue, rgValue }
    fn attributes(&mut self, at: usize, i: usize, list: &[u8]) -> Option<()> {
        let all = elements(list);
        if all.is_empty() {
            return Some(());
        }
        let first = self.more(3 * all.len());
        self.number(at, i, all.len() as u32);
        self.point(at, i + 1, first);
        for (n, a) in all.iter().enumerate() {
            self.attribute(first + 3 * n * self.ps, a)?;
        }
        Some(())
    }
    fn attribute(&mut self, at: usize, a: &[u8]) -> Option<()> {
        let (6, id, _, r) = tlv(tlv(a)?.1)? else { return None };
        let values = elements(tlv(r)?.1);
        self.oid(at, 0, id);
        self.number(at, 1, values.len() as u32);
        let list = self.more(2 * values.len());
        self.point(at, 2, list);
        for (n, v) in values.iter().enumerate() {
            self.blob(list, 2 * n, v);
        }
        Some(())
    }
    pub(super) fn len(&self) -> usize {
        self.bytes.len()
    }
    /// Für die Adresse `base` fertige Bytes
    pub(super) fn placed(&self, base: usize) -> Vec<u8> {
        let mut b = self.bytes.clone();
        for &o in &self.pointers {
            let to = base + u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) as usize;
            b[o..o + self.ps].copy_from_slice(&to.to_le_bytes()[..self.ps]);
        }
        b
    }
    fn plain(bytes: Vec<u8>) -> Image {
        Image { ps: wow::ptr_size(), bytes, pointers: Vec::new() }
    }
    fn dword(v: u32) -> Image {
        Self::plain(v.to_le_bytes().to_vec())
    }
    /// Übliche Ausgabe: ohne Puffer nur die Größe, zu klein ist ERROR_MORE_DATA
    unsafe fn hand_out(&self, out: *mut u8, len: *mut u32) -> i32 {
        if len.is_null() {
            return failed(ERROR_INVALID_PARAMETER);
        }
        let have = len.read_unaligned() as usize;
        len.write_unaligned(self.bytes.len() as u32);
        if out.is_null() {
            return 1;
        }
        if have < self.bytes.len() {
            return failed(ERROR_MORE_DATA);
        }
        std::ptr::copy_nonoverlapping(self.placed(out as usize).as_ptr(), out, self.bytes.len());
        1
    }
}

fn elements(mut b: &[u8]) -> Vec<&[u8]> {
    let mut v = Vec::new();
    while let Some((_, _, all, rest)) = tlv(b) {
        v.push(all);
        b = rest;
    }
    v
}
/// Bytes einer Kennung → „1.3.6.1…“
pub(super) fn oid_string(id: &[u8]) -> String {
    let mut parts = Vec::new();
    let mut v = 0u64;
    for &b in id {
        v = v << 7 | (b & 0x7F) as u64;
        if b & 0x80 == 0 {
            if parts.is_empty() {
                let first = (v / 40).min(2);
                parts.push(first.to_string());
                v -= 40 * first;
            }
            parts.push(v.to_string());
            v = 0;
        }
    }
    parts.join(".")
}

// ---- Nachricht -----------------------------------------------------------------------------------------------

struct SignedMessage<'a> {
    version: u32,
    kind: &'a [u8],
    /// Inhalt mit Kennung und Länge; leer bei getrennten Unterschriften
    content: &'a [u8],
    certs: Vec<&'a [u8]>,
    lists: Vec<&'a [u8]>,
    signers: Vec<&'a [u8]>,
    /// SignedData ohne die äußere ContentInfo
    bare: &'a [u8],
}
impl<'a> SignedMessage<'a> {
    fn parse(der: &'a [u8]) -> Option<SignedMessage<'a>> {
        let (0x30, info, ..) = tlv(der)? else { return None };
        let (6, id, _, r) = tlv(info)? else { return None };
        let (0xA0, bare, ..) = tlv(r)? else { return None };
        let (0x30, sd, ..) = tlv(bare)? else { return None };
        if id != SIGNED_DATA {
            return None;
        }
        let (2, version, _, r) = tlv(sd)? else { return None };
        let (0x31, _, _, r) = tlv(r)? else { return None };
        let (0x30, inner, _, mut r) = tlv(r)? else { return None };
        let (6, kind, _, c) = tlv(inner)? else { return None };
        let content = match tlv(c) {
            Some((0xA0, content, ..)) => content,
            _ => &[],
        };
        let (mut certs, mut lists) = (Vec::new(), Vec::new());
        if let Some((0xA0, list, _, rest)) = tlv(r) {
            (certs, r) = (elements(list), rest);
        }
        if let Some((0xA1, list, _, rest)) = tlv(r) {
            (lists, r) = (elements(list), rest);
        }
        let (0x31, signers, ..) = tlv(r)? else { return None };
        Some(SignedMessage { version: *version.last()? as u32, kind, content, certs, lists, signers: elements(signers), bare })
    }
}
struct SignerParts<'a> {
    version: u32,
    issuer: &'a [u8],
    serial: Vec<u8>,
    hash: &'a [u8],
    signed: &'a [u8],
    algorithm: &'a [u8],
    signature: &'a [u8],
    unsigned: &'a [u8],
}
impl<'a> SignerParts<'a> {
    fn parse(der: &'a [u8]) -> Option<SignerParts<'a>> {
        let (0x30, b, ..) = tlv(der)? else { return None };
        let (2, version, _, r) = tlv(b)? else { return None };
        // Unterzeichner nur nach Aussteller und Nummer, nicht nach Schlüsselkennung ([0])
        let (0x30, id, _, r) = tlv(r)? else { return None };
        let (_, _, issuer, s) = tlv(id)?;
        let (2, serial, ..) = tlv(s)? else { return None };
        let (_, _, hash, mut r) = tlv(r)?;
        let mut signed: &[u8] = &[];
        if let Some((0xA0, list, _, rest)) = tlv(r) {
            (signed, r) = (list, rest);
        }
        let (_, _, algorithm, r) = tlv(r)?;
        let (4, signature, _, r) = tlv(r)? else { return None };
        let unsigned = tlv(r).filter(|t| t.0 == 0xA1).map_or(&[][..], |t| t.1);
        // CRYPT_INTEGER_BLOB: niedrigstes Byte zuerst
        let serial = serial.iter().rev().copied().collect();
        Some(SignerParts { version: *version.last()? as u32, issuer, serial, hash, signed, algorithm, signature, unsigned })
    }
    /// CMSG_SIGNER_INFO { dwVersion, Issuer, SerialNumber, HashAlgorithm, HashEncryptionAlgorithm, EncryptedHash,
    /// AuthAttrs, UnauthAttrs }
    fn info(&self) -> Option<Image> {
        let mut m = Image::new(17);
        m.number(0, 0, self.version);
        m.blob(0, 1, self.issuer);
        m.blob(0, 3, &self.serial);
        m.algorithm(0, 5, self.hash)?;
        m.algorithm(0, 8, self.algorithm)?;
        m.blob(0, 11, self.signature);
        m.attributes(0, 13, self.signed)?;
        m.attributes(0, 15, self.unsigned)?;
        Some(m)
    }
    /// CERT_INFO, in dem nur Aussteller und Nummer gelten
    fn cert_info(&self) -> Image {
        let ps = wow::ptr_size();
        let mut m = Image::new(24 + 16 / ps);
        m.blob(0, 1, &self.serial);
        m.blob(0, 6, self.issuer);
        m
    }
}

struct Message {
    refs: u32,
    data: Vec<u8>,
    complete: bool,
}
static MESSAGES: Mutex<BTreeMap<usize, Message>> = Mutex::new(BTreeMap::new());

fn new_message(data: Vec<u8>, complete: bool) -> usize {
    let mut all = MESSAGES.lock().unwrap();
    let h = all.last_key_value().map_or(0x1000, |(h, _)| h + 8);
    all.insert(h, Message { refs: 1, data, complete });
    h
}
/// Inhalt einer Nachricht vom Programm: mit äußerer ContentInfo oder nur SignedData (dann `kind` = CMSG_SIGNED)
fn with_info(data: Vec<u8>) -> Option<Vec<u8>> {
    if SignedMessage::parse(&data).is_some() {
        return Some(data);
    }
    let id = [&[6, SIGNED_DATA.len() as u8], SIGNED_DATA].concat();
    let whole = wrap(0x30, &[id, wrap(0xA0, &data)].concat());
    SignedMessage::parse(&whole).is_some().then_some(whole)
}
fn wrap(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut b = vec![tag];
    if body.len() < 0x80 {
        b.push(body.len() as u8);
    } else {
        b.push(0x84);
        b.extend((body.len() as u32).to_be_bytes());
    }
    b.extend(body);
    b
}

unsafe extern "win64" fn CryptMsgOpenToDecode(_enc: u32, _flags: u32, kind: u32, _prov: usize, _to: usize, stream: usize) -> usize {
    const CMSG_SIGNED: u32 = 2;
    if stream != 0 || !matches!(kind, 0 | CMSG_SIGNED) {
        return failed(if stream != 0 { ERROR_NOT_SUPPORTED } else { CRYPT_E_INVALID_MSG_TYPE }) as usize;
    }
    new_message(Vec::new(), false)
}
unsafe extern "win64" fn CryptMsgUpdate(h: usize, data: *const u8, len: u32, last: i32) -> i32 {
    let mut all = MESSAGES.lock().unwrap();
    let Some(m) = all.get_mut(&h) else { return failed(ERROR_INVALID_HANDLE) };
    if m.complete {
        return failed(CRYPT_E_MSG_ERROR);
    }
    if !data.is_null() {
        m.data.extend(std::slice::from_raw_parts(data, len as usize));
    }
    if last != 0 {
        let Some(whole) = with_info(std::mem::take(&mut m.data)) else { return failed(CRYPT_E_ASN1_BADTAG) };
        (m.data, m.complete) = (whole, true);
    }
    1
}
extern "win64" fn CryptMsgDuplicate(h: usize) -> usize {
    if let Some(m) = MESSAGES.lock().unwrap().get_mut(&h) {
        m.refs += 1;
    }
    h
}
extern "win64" fn CryptMsgClose(h: usize) -> i32 {
    if h == 0 {
        return 1;
    }
    let mut all = MESSAGES.lock().unwrap();
    let Some(m) = all.get_mut(&h) else { return failed(ERROR_INVALID_HANDLE) };
    m.refs -= 1;
    if m.refs == 0 {
        all.remove(&h);
    }
    1
}
unsafe extern "win64" fn CryptMsgGetParam(h: usize, kind: u32, index: u32, out: *mut u8, len: *mut u32) -> i32 {
    let data = match MESSAGES.lock().unwrap().get(&h) {
        Some(m) if m.complete => m.data.clone(),
        Some(_) => return failed(CRYPT_E_MSG_ERROR),
        None => return failed(ERROR_INVALID_HANDLE),
    };
    match param(&data, kind, index as usize) {
        Ok(m) => m.hand_out(out, len),
        Err(e) => failed(e),
    }
}
fn param(data: &[u8], kind: u32, index: usize) -> Result<Image, u32> {
    let m = SignedMessage::parse(data).ok_or(CRYPT_E_ASN1_BADTAG)?;
    let signer = || {
        let der = m.signers.get(index).ok_or(CRYPT_E_INVALID_INDEX)?;
        Ok::<_, u32>((*der, SignerParts::parse(der).ok_or(CRYPT_E_ASN1_BADTAG)?))
    };
    let nth = |list: &[&[u8]]| list.get(index).map(|c| Image::plain(c.to_vec())).ok_or(CRYPT_E_INVALID_INDEX);
    let attributes = |list: &[u8]| {
        if list.is_empty() {
            return Err(CRYPT_E_ATTRIBUTES_MISSING);
        }
        let mut i = Image::new(2);
        i.attributes(0, 0, list).ok_or(CRYPT_E_ASN1_BADTAG)?;
        Ok(i)
    };
    match kind {
        1 => Ok(Image::dword(2)), // CMSG_TYPE_PARAM: CMSG_SIGNED
        2 => {
            // CMSG_CONTENT_PARAM: bei „data“ die Bytes darin, sonst der Inhalt samt Kennung
            let inner = tlv(m.content).filter(|_| m.kind == DATA).map_or(m.content, |t| t.1);
            Ok(Image::plain(inner.to_vec()))
        }
        3 => Ok(Image::plain(m.bare.to_vec())), // CMSG_BARE_CONTENT_PARAM
        4 => Ok(Image::plain([oid_string(m.kind).as_bytes(), &[0]].concat())), // CMSG_INNER_CONTENT_TYPE_PARAM
        5 => Ok(Image::dword(m.signers.len() as u32)),
        6 => signer()?.1.info().ok_or(CRYPT_E_ASN1_BADTAG),
        7 => Ok(signer()?.1.cert_info()),
        8 => {
            let mut i = Image::new(3);
            i.algorithm(0, 0, signer()?.1.hash).ok_or(CRYPT_E_ASN1_BADTAG)?;
            Ok(i)
        }
        9 => attributes(signer()?.1.signed),
        10 => attributes(signer()?.1.unsigned),
        11 => Ok(Image::dword(m.certs.len() as u32)),
        12 => nth(&m.certs),
        13 => Ok(Image::dword(m.lists.len() as u32)),
        14 => nth(&m.lists),
        27 => Ok(Image::plain(signer()?.1.signature.to_vec())), // CMSG_ENCRYPTED_DIGEST
        28 => Ok(Image::plain(signer()?.0.to_vec())),           // CMSG_ENCODED_SIGNER
        29 => Ok(Image::plain(data.to_vec())),                  // CMSG_ENCODED_MESSAGE
        30 => Ok(Image::dword(m.version)),                      // CMSG_VERSION_PARAM
        _ => {
            eprintln!("nocta-pe: CryptMsgGetParam: Angabe {kind} wird nicht unterstützt (KI-PE-037)");
            Err(CRYPT_E_INVALID_MSG_TYPE)
        }
    }
}

// ---- Dateien und Daten befragen ------------------------------------------------------------------------------

/// CERT_QUERY_CONTENT_…
const CERT: u32 = 1;
const SIGNED: u32 = 8;
const EMBEDDED: u32 = 10;

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn CryptQueryObject(
    object: u32,
    what: *const u8,
    contents: u32,
    formats: u32,
    _flags: u32,
    enc: *mut u32,
    content: *mut u32,
    format: *mut u32,
    store: *mut u8,
    message: *mut u8,
    context: *mut u8,
) -> i32 {
    const BINARY: u32 = 1;
    const BASE64: u32 = 2;
    for p in [store, message, context] {
        if !p.is_null() {
            wow::put_ptr(p, 0);
        }
    }
    if what.is_null() {
        return failed(ERROR_INVALID_PARAMETER);
    }
    let data = match object {
        1 => {
            // CERT_QUERY_OBJECT_FILE
            let name = fs::str_w(what as *const u16).unwrap_or_default();
            match super::paths::to_unix(&name).ok().and_then(|p| std::fs::read(p).ok()) {
                Some(d) => d,
                None => return failed(ERROR_FILE_NOT_FOUND),
            }
        }
        2 => blob(what),
        _ => return failed(ERROR_INVALID_PARAMETER),
    };
    let wants = |c: u32| contents & 1 << c != 0;
    let decoded = || crypt32::b64_decode(crypt32::strip_header(std::str::from_utf8(&data).ok()?)?);
    let mut forms = vec![(BINARY, data.clone())];
    forms.extend(decoded().map(|d| (BASE64, d)));
    for (f, d) in forms.into_iter().filter(|(f, _)| formats & 1 << f != 0) {
        let (kind, certs, der) = if wants(CERT) && parse(&d).is_some() {
            (CERT, vec![d.clone()], None)
        } else {
            let (kind, der) = if wants(EMBEDDED) && f == BINARY && d.starts_with(b"MZ") {
                (EMBEDDED, authenticode::embedded(&d))
            } else {
                (SIGNED, Some(d.clone()).filter(|_| wants(SIGNED)))
            };
            let Some(der) = der else { continue };
            let Some(m) = SignedMessage::parse(&der) else { continue };
            let certs = m.certs.iter().map(|c| c.to_vec()).collect();
            (kind, certs, Some(der))
        };
        for (p, v) in [(enc, ENCODING), (content, kind), (format, f)] {
            if !p.is_null() {
                p.write_unaligned(v);
            }
        }
        if !context.is_null() && kind == CERT {
            wow::put_ptr(context, certstore::context(d));
        }
        if !store.is_null() {
            wow::put_ptr(store, certstore::new_store(certs));
        }
        if let (false, Some(der)) = (message.is_null(), der) {
            // Hinter der Nachricht steht in Programmdateien noch Füllmaterial
            let whole = tlv(&der).map_or(0, |t| t.2.len());
            wow::put_ptr(message, new_message(der[..whole].to_vec(), true));
        }
        return 1;
    }
    failed(CRYPT_E_NO_MATCH)
}

// ---- Einzelne Strukturen -------------------------------------------------------------------------------------

/// Text aus SpcString: [0] UTF-16 mit dem höchsten Byte zuerst oder [1] ASCII
fn spc_string(b: &[u8]) -> Option<String> {
    let (tag, v, ..) = tlv(b)?;
    match tag {
        0x80 => Some(text(0x1E, v)),
        0x81 => Some(text(0x16, v)),
        _ => None,
    }
}
/// SPC_SP_OPUS_INFO { pwszProgramName, pMoreInfo, pPublisherInfo } mit SPC_LINK { dwLinkChoice, … }
fn opus(der: &[u8]) -> Option<Image> {
    let (0x30, mut r, ..) = tlv(der)? else { return None };
    let mut m = Image::new(3);
    if let Some((0xA0, name, _, rest)) = tlv(r) {
        m.wide(0, 0, &spc_string(name)?);
        r = rest;
    }
    if let Some((0xA1, link, ..)) = tlv(r) {
        let (choice, target) = match tlv(link)? {
            (0x80, url, ..) => (1, text(0x16, url)),
            (0xA2, file, ..) => (3, spc_string(file)?),
            _ => return None, // Verweis auf ein gespeichertes Objekt
        };
        let at = m.more(3 + 16 / m.ps);
        m.number(at, 0, choice);
        m.wide(at, 1, &target);
        m.point(0, 1, at);
    }
    Some(m)
}
/// `None`: Nocta kennt die Struktur nicht. `Some(None)`: Die Daten passen nicht dazu.
fn decode(kind: &str, der: &[u8]) -> Option<Option<Image>> {
    let time = || {
        let (tag @ (0x17 | 0x18), v, ..) = tlv(der)? else { return None };
        Some(Image::plain(der_time(tag, v)?.to_le_bytes().to_vec()))
    };
    let body = |want: u8| tlv(der).filter(|t| t.0 == want).map(|t| t.1);
    let as_blob = |v: &[u8]| {
        let mut m = Image::new(2);
        m.blob(0, 0, v);
        m
    };
    let number = |v: &[u8]| {
        let start = if v.first()? & 0x80 != 0 { -1i32 } else { 0 };
        (v.len() <= 4).then(|| Image::dword(v.iter().fold(start, |a, &b| a << 8 | b as i32) as u32))
    };
    Some(match kind {
        "1.3.6.1.4.1.311.2.1.12" => opus(der),
        "17" | "30" | "1.2.840.113549.1.9.5" => time(),
        "22" => {
            let mut m = Image::new(3);
            m.attribute(0, der).map(|_| m)
        }
        "25" | "1.2.840.113549.1.9.4" => body(4).map(as_blob),
        "27" => body(2).and_then(number),
        "28" => body(2).map(|v| as_blob(&v.iter().rev().copied().collect::<Vec<_>>())),
        "29" => body(10).and_then(number),
        "500" => SignerParts::parse(der).and_then(|s| s.info()),
        _ => return None,
    })
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn CryptDecodeObjectEx(
    _enc: u32,
    kind: *const u8,
    data: *const u8,
    len: u32,
    flags: u32,
    _para: usize,
    out: *mut u8,
    size: *mut u32,
) -> i32 {
    const ALLOC: u32 = 0x8000;
    if data.is_null() {
        return failed(ERROR_INVALID_PARAMETER);
    }
    // Eingebaute Strukturen haben Nummern statt eines Textes
    let name = if (kind as usize) < 0x1_0000 { (kind as usize).to_string() } else { fs::str_a(kind).unwrap_or_default() };
    let m = match decode(&name, std::slice::from_raw_parts(data, len as usize)) {
        Some(Some(m)) => m,
        Some(None) => return failed(CRYPT_E_ASN1_BADTAG),
        None => {
            eprintln!("nocta-pe: CryptDecodeObject: Struktur {name} ist nicht bekannt (KI-PE-037)");
            return failed(ERROR_FILE_NOT_FOUND); // so meldet Windows eine Struktur ohne Entschlüssler
        }
    };
    if flags & ALLOC == 0 {
        return m.hand_out(out, size);
    }
    if out.is_null() || size.is_null() {
        return failed(ERROR_INVALID_PARAMETER);
    }
    // Der Aufrufer gibt den Speicher mit LocalFree frei
    let p = super::sysinfo::LocalAlloc(0, m.bytes.len());
    size.write_unaligned(m.bytes.len() as u32);
    wow::put_ptr(out, p);
    if p == 0 {
        return 0;
    }
    m.hand_out(p as *mut u8, size)
}
unsafe extern "win64" fn CryptDecodeObject(
    enc: u32,
    kind: *const u8,
    data: *const u8,
    len: u32,
    _flags: u32,
    out: *mut u8,
    size: *mut u32,
) -> i32 {
    CryptDecodeObjectEx(enc, kind, data, len, 0, 0, out, size)
}

// ---- Namen als Text ------------------------------------------------------------------------------------------

/// Kürzel der Namensteile bei CERT_X500_NAME_STR
const KEYS: [(&str, &str); 14] = [
    ("2.5.4.3", "CN"),
    ("2.5.4.4", "SN"),
    ("2.5.4.5", "SERIALNUMBER"),
    ("2.5.4.6", "C"),
    ("2.5.4.7", "L"),
    ("2.5.4.8", "S"),
    ("2.5.4.9", "STREET"),
    ("2.5.4.10", "O"),
    ("2.5.4.11", "OU"),
    ("2.5.4.12", "T"),
    ("2.5.4.42", "G"),
    ("2.5.4.43", "I"),
    ("1.2.840.113549.1.9.1", "E"),
    ("0.9.2342.19200300.100.1.25", "DC"),
];
fn name_text(name: &[u8], how: u32) -> String {
    const SEMICOLON: u32 = 0x4000_0000;
    const NO_PLUS: u32 = 0x2000_0000;
    const NO_QUOTING: u32 = 0x1000_0000;
    const CRLF: u32 = 0x0800_0000;
    const REVERSE: u32 = 0x0200_0000;
    let format = how & 0xFFFF;
    let quoted = |v: String| {
        let special = v.is_empty() || v != v.trim() || v.contains([',', '+', '=', '"', '\n', '<', '>', '#', ';']);
        if special && how & NO_QUOTING == 0 {
            format!("\"{}\"", v.replace('"', "\"\""))
        } else {
            v
        }
    };
    let one = |pair: &[u8]| {
        let (6, id, _, r) = tlv(tlv(pair)?.1)? else { return None };
        let (tag, v, ..) = tlv(r)?;
        let v = quoted(text(tag, v));
        let id = oid_string(id);
        Some(match format {
            2 => format!("{id}={v}"),
            3 => match KEYS.iter().find(|k| k.0 == id) {
                Some((_, key)) => format!("{key}={v}"),
                None => format!("OID.{id}={v}"),
            },
            _ => v,
        })
    };
    let plus = if how & NO_PLUS != 0 { " " } else { " + " };
    let set = |s: &&[u8]| tlv(s).map(|t| elements(t.1).into_iter().filter_map(one).collect::<Vec<_>>().join(plus));
    let mut parts: Vec<String> = tlv(name).map(|t| elements(t.1).iter().filter_map(set).collect()).unwrap_or_default();
    if how & REVERSE != 0 {
        parts.reverse();
    }
    parts.join(match how {
        h if h & SEMICOLON != 0 => "; ",
        h if h & CRLF != 0 => "\r\n",
        _ => ", ",
    })
}
/// Zeichen samt Endnull; ein zu kurzer Puffer bekommt den Anfang des Textes
unsafe fn put_name<T: Copy + Default>(mut s: Vec<T>, out: *mut T, len: u32) -> u32 {
    if !out.is_null() && len != 0 {
        s.truncate(len as usize - 1);
        std::ptr::copy_nonoverlapping(s.as_ptr(), out, s.len());
        out.add(s.len()).write_unaligned(T::default());
    }
    s.len() as u32 + 1
}
unsafe extern "win64" fn CertNameToStrW(_enc: u32, name: *const u8, how: u32, out: *mut u16, len: u32) -> u32 {
    let s = if name.is_null() { String::new() } else { name_text(&blob(name), how) };
    put_name(s.encode_utf16().collect(), out, len)
}
unsafe extern "win64" fn CertNameToStrA(_enc: u32, name: *const u8, how: u32, out: *mut u8, len: u32) -> u32 {
    let s = if name.is_null() { String::new() } else { name_text(&blob(name), how) };
    put_name(s.into_bytes(), out, len)
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        CryptMsgOpenToDecode,
        CryptMsgUpdate,
        CryptMsgDuplicate,
        CryptMsgClose,
        CryptMsgGetParam,
        CryptQueryObject,
        CryptDecodeObject,
        CryptDecodeObjectEx,
        CertNameToStrA,
        CertNameToStrW,
    ]
}

#[cfg(test)]
mod tests {
    use super::super::certfind::oid_bytes;
    use super::*;

    #[test]
    fn kennungen_hin_und_zurueck() {
        for s in ["1.2.840.113549.1.7.2", "2.5.4.3", "2.16.840.1.101.3.4.2.1", "1.3.6.1.4.1.311.2.1.12"] {
            assert_eq!(oid_string(&oid_bytes(s).unwrap()), s);
        }
    }

    #[test]
    fn namen_als_text() {
        let part = |id: &str, v: &str| wrap(0x30, &[wrap(6, &oid_bytes(id).unwrap()), wrap(0x13, v.as_bytes())].concat());
        let sets = [
            wrap(0x31, &part("2.5.4.6", "DE")),
            wrap(0x31, &part("2.5.4.10", "Mond, Stern")),
            wrap(0x31, &[part("2.5.4.3", "Nocta"), part("1.2.3", "x")].concat()),
        ];
        let name = wrap(0x30, &sets.concat());
        assert_eq!(name_text(&name, 1), "DE, \"Mond, Stern\", Nocta + x");
        assert_eq!(name_text(&name, 3), "C=DE, O=\"Mond, Stern\", CN=Nocta + OID.1.2.3=x");
        assert_eq!(name_text(&name, 3 | 0x5200_0000), "CN=Nocta + OID.1.2.3=x; O=Mond, Stern; C=DE");
    }
}
