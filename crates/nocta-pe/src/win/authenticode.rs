//! Authenticode: Signaturen in Programmdateien und Installationspaketen prüfen (D-077, D-078, D-120).
//!
//! Geprüft wird alles, was Windows bei `WINTRUST_ACTION_GENERIC_VERIFY_V2` prüft: Prüfsumme der
//! Datei, Unterschrift über die Prüfsumme, Zertifikatskette bis zu einer vertrauten Wurzel mit dem
//! Zweck „Code signieren“ und der Zeitstempel. Mit gültigem Zeitstempel zählt dessen Zeitpunkt, so
//! bleiben Dateien nach Ablauf des Zertifikats gültig. SHA-1 gilt nicht als Nachweis; trägt eine
//! Datei zusätzlich eine SHA-256-Signatur, zählt die. Was dieses Modul nicht versteht, ist nie
//! gültig.
//!
//! Quellen: Microsoft „Windows Authenticode Portable Executable Signature Format“ und
//! „PE Format“ (Attribute Certificate Table), RFC 2315 (PKCS #7), RFC 5652 (CMS), RFC 3161
//! (Zeitstempel), „Microsoft Cabinet Format“ (CFHEADER). Wo die Unterschrift eines Kabinetts steht und welche
//! Bytes sie abdeckt, beschreibt Microsoft nicht; das ist an seinen eigenen Kabinetten nachgerechnet (D-176).

use super::certchain::{self, Revocation, Usage};
use super::certstore::{self, parse, tlv};
use super::{certfind, msisign, msixsign};
use ring::signature::{self as sig, UnparsedPublicKey, VerificationAlgorithm};
use sha2::Digest;
use std::cell::RefCell;

pub(super) const TRUST_E_NOSIGNATURE: u32 = 0x800B_0100;
pub(super) const TRUST_E_SUBJECT_FORM_UNKNOWN: u32 = 0x800B_0003;
pub(super) const TRUST_E_BAD_DIGEST: u32 = 0x8009_6010;
const TRUST_E_CERT_SIGNATURE: u32 = 0x8009_6004;
const TRUST_E_NO_SIGNER_CERT: u32 = 0x8009_6002;
const NTE_BAD_ALGID: u32 = 0x8009_0008;
const CRYPT_E_ASN1_BADTAG: u32 = 0x8009_310B;

const SIGNED_DATA: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x02];
const SPC_INDIRECT_DATA: &[u8] = &[0x2B, 0x06, 0x01, 0x04, 0x01, 0x82, 0x37, 0x02, 0x01, 0x04];
const TST_INFO: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x09, 0x10, 0x01, 0x04];
const ATTR_CONTENT_TYPE: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x09, 0x03];
const ATTR_MESSAGE_DIGEST: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x09, 0x04];
const PKCS7_DATA: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x01];
const ATTR_SIGNING_TIME: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x09, 0x05];
const ATTR_COUNTERSIGNATURE: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x09, 0x06];
/// szOID_RFC3161_counterSign und szOID_NESTED_SIGNATURE
const ATTR_TIMESTAMP: &[u8] = &[0x2B, 0x06, 0x01, 0x04, 0x01, 0x82, 0x37, 0x03, 0x03, 0x01];
const ATTR_NESTED: &[u8] = &[0x2B, 0x06, 0x01, 0x04, 0x01, 0x82, 0x37, 0x02, 0x04, 0x01];
const CODE_SIGNING: &str = "1.3.6.1.5.5.7.3.3";
const TIME_STAMPING: &str = "1.3.6.1.5.5.7.3.8";

/// Kette eines Unterzeichners: vom Zertifikat zur Wurzel
#[derive(Clone, Debug)]
pub(super) struct Signer {
    pub chain: Vec<Vec<u8>>,
    /// Zeitpunkt (FILETIME), zu dem geprüft wurde: laut Zeitstempel, sonst jetzt
    pub time: u64,
}

/// PKCS-#7-Nachricht aus einer Programmdatei oder einem Kabinett, ungeprüft
pub(super) fn embedded(file: &[u8]) -> Option<Vec<u8>> {
    match Pe::parse(file) {
        Some(pe) => pe.signature(),
        None => Cabinet::parse(file)?.signature,
    }
    .map(<[u8]>::to_vec)
}

/// Prüft eine Programmdatei. Der Unterzeichner steht auch bei einem Fehler im Ergebnis, sofern er
/// sich bestimmen lässt.
pub(super) fn verify(file: &[u8], revocation: Option<Revocation>) -> (Option<Signer>, u32) {
    verify_with(file, revocation, &code_roots(), super::fs::now_filetime())
}

/// Gültige Signatur eines Pakets; Ergebnis sind die Angaben zum Inhaber (Name, Firma, Ort …)
pub(crate) fn signed_by(file: &[u8]) -> Result<Vec<String>, u32> {
    match verify(file, None) {
        (Some(s), 0) => Ok(s.chain.first().map(|c| certfind::subject_values(c)).unwrap_or_default()),
        (_, e) => Err(e),
    }
}

/// Wurzeln für signierte Programme: die des Systems und die von Microsoft. Linux bringt sie nicht mit,
/// weil sie nur für Programme gelten; für HTTPS zählen sie deshalb auch hier nicht.
pub(super) fn code_roots() -> Vec<Vec<u8>> {
    let mut roots = certstore::system_roots();
    roots.extend(certstore::pem(include_str!("../../certs/microsoft-identity-2020.pem")));
    roots.extend(certstore::pem(include_str!("../../certs/microsoft-root-2010-2011.pem")));
    roots
}

fn verify_with(file: &[u8], revocation: Option<Revocation>, roots: &[Vec<u8>], now: u64) -> (Option<Signer>, u32) {
    let subject = if msisign::is_compound(file) {
        msisign::Package::parse(file).map(|p| Subject::Msi(RefCell::new(p)))
    } else if file.starts_with(b"PK\x03\x04") {
        msixsign::Package::parse(file).map(Subject::Msix)
    } else if file.starts_with(b"MSCF") {
        Cabinet::parse(file).map(Subject::Cab)
    } else {
        Pe::parse(file).map(Subject::Pe)
    };
    let Some(subject) = subject else { return (None, TRUST_E_SUBJECT_FORM_UNKNOWN) };
    let Some(first) = subject.signature() else { return (None, TRUST_E_NOSIGNATURE) };
    let first = first.as_slice();
    let env = Env { subject, roots, now, revocation };
    let main = env.signature(first);
    if main.1 == 0 {
        return main;
    }
    // Zweite Signatur mit stärkerer Prüfsumme (doppelt signierte Dateien)
    let nested = nested(first).into_iter().map(|s| env.signature(s)).find(|r| r.1 == 0);
    nested.unwrap_or(main)
}

// ---- Geprüfte Datei ------------------------------------------------------------------------------

enum Subject<'a> {
    Pe(Pe<'a>),
    /// Lesen verschiebt die Position in der Verbunddatei
    Msi(RefCell<msisign::Package<'a>>),
    Msix(msixsign::Package<'a>),
    Cab(Cabinet<'a>),
}
impl Subject<'_> {
    fn signature(&self) -> Option<Vec<u8>> {
        match self {
            Subject::Pe(pe) => pe.signature().map(<[u8]>::to_vec),
            Subject::Msi(p) => p.borrow_mut().signature(),
            Subject::Msix(p) => p.signature(),
            Subject::Cab(c) => c.signature.map(<[u8]>::to_vec),
        }
    }
    fn digest(&self, alg: Hash) -> Option<Vec<u8>> {
        match self {
            Subject::Pe(pe) => pe.digest(alg),
            Subject::Msi(p) => p.borrow_mut().digest(|parts| alg.digest(parts)),
            Subject::Msix(p) => p.digest(|parts| alg.digest(parts)),
            Subject::Cab(c) => Some(alg.digest(&c.covered)),
        }
    }
}

// ---- Programmdatei -------------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Pe<'a> {
    file: &'a [u8],
    checksum: usize,
    /// Eintrag der Zertifikatstabelle im Datenverzeichnis
    entry: usize,
    table: (usize, usize),
}
impl<'a> Pe<'a> {
    fn parse(file: &'a [u8]) -> Option<Pe<'a>> {
        let u32_at = |o: usize| Some(u32::from_le_bytes(file.get(o..o + 4)?.try_into().ok()?) as usize);
        if !file.starts_with(b"MZ") {
            return None;
        }
        let nt = u32_at(0x3C)?;
        if file.get(nt..nt + 4)? != b"PE\0\0" {
            return None;
        }
        let opt = nt + 24;
        let (count, dirs) = match u32_at(opt)? & 0xFFFF {
            0x10B => (opt + 92, opt + 96),
            0x20B => (opt + 108, opt + 112),
            _ => return None,
        };
        let entry = dirs + 4 * 8;
        let table = if u32_at(count)? > 4 { (u32_at(entry)?, u32_at(entry + 4)?) } else { (0, 0) };
        Some(Pe { file, checksum: opt + 64, entry, table })
    }
    /// PKCS-#7-Daten aus der Zertifikatstabelle: WIN_CERTIFICATE { Länge, Fassung, Art, Daten }
    fn signature(&self) -> Option<&'a [u8]> {
        let t = self.file.get(self.table.0..self.table.0.checked_add(self.table.1)?)?;
        let len = u32::from_le_bytes(t.get(..4)?.try_into().ok()?) as usize;
        (t.get(6..8)? == [2, 0]).then_some(())?; // WIN_CERT_TYPE_PKCS_SIGNED_DATA
        t.get(8..len)
    }
    /// Alles außer Prüfsummenfeld, Verzeichniseintrag und Zertifikatstabelle
    fn digest(&self, alg: Hash) -> Option<Vec<u8>> {
        let (at, len) = self.table;
        let parts = [
            self.file.get(..self.checksum)?,
            self.file.get(self.checksum + 4..self.entry)?,
            self.file.get(self.entry + 8..at)?,
            self.file.get(at.checked_add(len)?..)?,
        ];
        Some(alg.digest(&parts))
    }
}

// ---- Kabinett ------------------------------------------------------------------------------------

/// Ein unterschriebenes Kabinett hat im Kopf einen reservierten Bereich von 20 Bytes ab 40: vier Bytes Kennung,
/// Beginn und Länge der Unterschrift, acht Bytes frei. Die Unterschrift hängt am Ende der Datei.
#[derive(Clone, Copy)]
struct Cabinet<'a> {
    signature: Option<&'a [u8]>,
    /// Was die Prüfsumme abdeckt: alles bis zur Unterschrift ohne die Felder, die das Unterschreiben selbst setzt
    /// (Prüfsumme des Kopfes, Nummer im Satz, Größen und Inhalt des reservierten Bereichs bis auf dessen Ende)
    covered: [&'a [u8]; 3],
}
impl<'a> Cabinet<'a> {
    fn parse(file: &'a [u8]) -> Option<Cabinet<'a>> {
        const RESERVED: u8 = 4; // cfhdrRESERVE_PRESENT
        let u32_at = |o: usize| Some(u32::from_le_bytes(file.get(o..o + 4)?.try_into().ok()?) as usize);
        if !file.starts_with(b"MSCF") {
            return None;
        }
        let bare = Cabinet { signature: None, covered: [&[]; 3] };
        if file.get(30)? & RESERVED == 0 || file.get(36..40)? != [20, 0, 0, 0] {
            return Some(bare);
        }
        let (at, len) = (u32_at(44)?, u32_at(48)?);
        // Hinter der Unterschrift darf nichts stehen: Es wäre von niemandem bestätigt
        if len == 0 || at < 60 || at.checked_add(len) != Some(file.len()) {
            return Some(bare);
        }
        Some(Cabinet { signature: Some(&file[at..]), covered: [&file[..4], &file[8..34], &file[56..at]] })
    }
}

// ---- Algorithmen ---------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Hash {
    Sha256,
    Sha384,
    Sha512,
}
impl Hash {
    /// Aus einem AlgorithmIdentifier
    fn from(alg: &[u8]) -> Result<Hash, u32> {
        match oid(alg).ok_or(CRYPT_E_ASN1_BADTAG)? {
            [0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01] => Ok(Hash::Sha256),
            [0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02] => Ok(Hash::Sha384),
            [0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03] => Ok(Hash::Sha512),
            _ => Err(NTE_BAD_ALGID),
        }
    }
    fn digest(self, parts: &[&[u8]]) -> Vec<u8> {
        fn run<D: Digest>(parts: &[&[u8]]) -> Vec<u8> {
            let mut d = D::new();
            parts.iter().for_each(|p| d.update(p));
            d.finalize().to_vec()
        }
        match self {
            Hash::Sha256 => run::<sha2::Sha256>(parts),
            Hash::Sha384 => run::<sha2::Sha384>(parts),
            Hash::Sha512 => run::<sha2::Sha512>(parts),
        }
    }
}
/// Verfahren passend zum Schlüssel im Zertifikat
pub(super) fn algorithm(key_alg: &[u8], h: Hash) -> Option<&'static dyn VerificationAlgorithm> {
    let (_, seq, ..) = tlv(key_alg)?;
    let (_, id, _, rest) = tlv(seq)?;
    Some(match (id, h) {
        ([0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x01], Hash::Sha256) => &sig::RSA_PKCS1_2048_8192_SHA256,
        ([0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x01], Hash::Sha384) => &sig::RSA_PKCS1_2048_8192_SHA384,
        ([0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x01], Hash::Sha512) => &sig::RSA_PKCS1_2048_8192_SHA512,
        // id-ecPublicKey: die Kurve steht in den Parametern
        ([0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01], _) => match (tlv(rest)?.1, h) {
            ([0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x03, 0x01, 0x07], Hash::Sha256) => &sig::ECDSA_P256_SHA256_ASN1,
            ([0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x03, 0x01, 0x07], Hash::Sha384) => &sig::ECDSA_P256_SHA384_ASN1,
            ([0x2B, 0x81, 0x04, 0x00, 0x22], Hash::Sha256) => &sig::ECDSA_P384_SHA256_ASN1,
            ([0x2B, 0x81, 0x04, 0x00, 0x22], Hash::Sha384) => &sig::ECDSA_P384_SHA384_ASN1,
            _ => return None,
        },
        _ => return None,
    })
}
/// (AlgorithmIdentifier, Schlüssel) aus einem Zertifikat
pub(super) fn public_key(cert: &[u8]) -> Option<(&[u8], &[u8])> {
    let (_, tbs, ..) = tlv(tlv(cert)?.1)?;
    let mut rest = tbs;
    // [0] Fassung, dann Nummer, Verfahren, Aussteller, Gültigkeit, Inhaber
    let skip = if rest.first() == Some(&0xA0) { 6 } else { 5 };
    for _ in 0..skip {
        rest = tlv(rest)?.3;
    }
    let (_, spki, ..) = tlv(rest)?;
    let (_, _, alg, r) = tlv(spki)?;
    let (tag, bits, ..) = tlv(r)?;
    (tag == 3 && bits.first() == Some(&0)).then(|| (alg, &bits[1..]))
}

// ---- PKCS #7 ----------------------------------------------------------------------------------------

/// Kennung am Anfang einer SEQUENCE
fn oid(seq: &[u8]) -> Option<&[u8]> {
    let (0x30, body, ..) = tlv(seq)? else { return None };
    let (6, id, ..) = tlv(body)? else { return None };
    Some(id)
}
fn elements(mut b: &[u8]) -> Vec<&[u8]> {
    let mut v = Vec::new();
    while let Some((_, _, all, rest)) = tlv(b) {
        v.push(all);
        b = rest;
    }
    v
}

struct SignedData<'a> {
    kind: &'a [u8],
    /// Inhalt ohne äußere Kennung und Länge; darüber geht die Prüfsumme
    content: &'a [u8],
    certs: Vec<Vec<u8>>,
    signer: SignerInfo<'a>,
}
struct SignerInfo<'a> {
    issuer: &'a [u8],
    serial: &'a [u8],
    hash: &'a [u8],
    /// Unterschriebene Merkmale, Inhalt von [0]
    signed: &'a [u8],
    signature: &'a [u8],
    unsigned: &'a [u8],
}
impl<'a> SignedData<'a> {
    fn parse(der: &'a [u8]) -> Option<SignedData<'a>> {
        // ContentInfo { signedData, [0] SignedData }
        let (0x30, info, ..) = tlv(der)? else { return None };
        let (6, id, _, r) = tlv(info)? else { return None };
        let (0xA0, wrapped, ..) = tlv(r)? else { return None };
        let (0x30, sd, ..) = tlv(wrapped)? else { return None };
        if id != SIGNED_DATA {
            return None;
        }
        let (2, _, _, r) = tlv(sd)? else { return None };
        let (0x31, _, _, r) = tlv(r)? else { return None };
        let (0x30, inner, _, mut r) = tlv(r)? else { return None };
        let (6, kind, _, c) = tlv(inner)? else { return None };
        let (0xA0, content, ..) = tlv(c)? else { return None };
        let content = tlv(content)?.1;
        let mut certs = Vec::new();
        if r.first() == Some(&0xA0) {
            let (_, list, _, rest) = tlv(r)?;
            certs = elements(list).into_iter().map(<[u8]>::to_vec).collect();
            r = rest;
        }
        if r.first() == Some(&0xA1) {
            r = tlv(r)?.3; // Sperrlisten
        }
        let (0x31, signers, ..) = tlv(r)? else { return None };
        Some(SignedData { kind, content, certs, signer: SignerInfo::parse(tlv(signers)?.1)? })
    }
}
impl<'a> SignerInfo<'a> {
    fn parse(b: &'a [u8]) -> Option<SignerInfo<'a>> {
        let (2, _, _, r) = tlv(b)? else { return None };
        let (0x30, id, _, r) = tlv(r)? else { return None };
        let (_, _, issuer, s) = tlv(id)?;
        let (2, serial, ..) = tlv(s)? else { return None };
        let (_, _, hash, r) = tlv(r)?;
        let (0xA0, signed, _, r) = tlv(r)? else { return None };
        let (.., r) = tlv(r)?; // Verfahren; maßgeblich ist der Schlüssel im Zertifikat
        let (4, signature, _, r) = tlv(r)? else { return None };
        let unsigned = tlv(r).filter(|t| t.0 == 0xA1).map_or(&[][..], |t| t.1);
        Some(SignerInfo { issuer, serial, hash, signed, signature, unsigned })
    }
    /// Der eine Wert eines Merkmals: Attribute { Kennung, SET OF Wert }
    fn attribute<'b>(list: &'b [u8], id: &[u8]) -> Vec<&'b [u8]> {
        let one = |a: &'b [u8]| {
            let (_, body, ..) = tlv(a)?;
            let (6, have, _, r) = tlv(body)? else { return None };
            (have == id).then_some(())?;
            Some(elements(tlv(r)?.1))
        };
        elements(list).into_iter().filter_map(one).flatten().collect()
    }
}

/// Unterschrift über den Inhalt prüfen; Ergebnis ist das Zertifikat des Unterzeichners
fn check_signer(s: &SignerInfo, kind: &[u8], content: &[u8], certs: &[Vec<u8>]) -> Result<Vec<u8>, u32> {
    let hash = Hash::from(s.hash)?;
    let cert = certs.iter().find(|c| parse(c).is_some_and(|p| p.issuer == s.issuer && p.serial == s.serial));
    let cert = cert.ok_or(TRUST_E_NO_SIGNER_CERT)?;
    let single = |id| match SignerInfo::attribute(s.signed, id)[..] {
        [v] => tlv(v).map(|t| t.1).ok_or(CRYPT_E_ASN1_BADTAG),
        _ => Err(CRYPT_E_ASN1_BADTAG),
    };
    if single(ATTR_CONTENT_TYPE)? != kind || single(ATTR_MESSAGE_DIGEST)? != hash.digest(&[content]) {
        return Err(TRUST_E_BAD_DIGEST);
    }
    // Unterschrieben ist die Liste als SET OF (0x31), nicht mit der Kennung [0]
    let mut message = Vec::with_capacity(s.signed.len() + 6);
    message.push(0x31);
    let n = s.signed.len();
    match n {
        0..=0x7F => message.push(n as u8),
        0x80..=0xFF => message.extend([0x81, n as u8]),
        0x100..=0xFFFF => message.extend([0x82, (n >> 8) as u8, n as u8]),
        _ => return Err(CRYPT_E_ASN1_BADTAG),
    }
    message.extend(s.signed);
    let (alg, key) = public_key(cert).ok_or(CRYPT_E_ASN1_BADTAG)?;
    let alg = algorithm(alg, hash).ok_or(NTE_BAD_ALGID)?;
    UnparsedPublicKey::new(alg, key).verify(&message, s.signature).map_err(|_| TRUST_E_CERT_SIGNATURE)?;
    Ok(cert.clone())
}

fn nested(der: &[u8]) -> Vec<&[u8]> {
    SignedData::parse(der).map(|sd| SignerInfo::attribute(sd.signer.unsigned, ATTR_NESTED)).unwrap_or_default()
}

struct Env<'a> {
    subject: Subject<'a>,
    roots: &'a [Vec<u8>],
    now: u64,
    revocation: Option<Revocation>,
}
impl Env<'_> {
    fn chain(&self, cert: &[u8], others: &[Vec<u8>], time: u64, usage: &str, revocation: Option<Revocation>) -> (Vec<Vec<u8>>, u32) {
        let usage = Usage { oids: vec![usage.into()], all: true };
        let (chain, status) = certchain::check(cert, others, self.roots, time, &usage, revocation);
        (chain, certchain::policy_error(status, 0))
    }

    fn signature(&self, der: &[u8]) -> (Option<Signer>, u32) {
        let Some(sd) = SignedData::parse(der) else { return (None, CRYPT_E_ASN1_BADTAG) };
        let cert = match check_signer(&sd.signer, sd.kind, sd.content, &sd.certs) {
            Ok(c) => c,
            Err(e) => return (None, e),
        };
        let time = self.timestamp(&sd).unwrap_or(self.now);
        let (chain, error) = self.chain(&cert, &sd.certs, time, CODE_SIGNING, self.revocation);
        let error = match self.check_file(&sd) {
            Ok(()) => error,
            Err(e) => e,
        };
        (Some(Signer { chain, time }), error)
    }

    /// SpcIndirectDataContent { Art der Daten, DigestInfo { Verfahren, Prüfsumme } }
    fn check_file(&self, sd: &SignedData) -> Result<(), u32> {
        if sd.kind != SPC_INDIRECT_DATA {
            return Err(TRUST_E_SUBJECT_FORM_UNKNOWN);
        }
        let read = || {
            let (0x30, info, ..) = tlv(tlv(sd.content)?.3)? else { return None };
            let (_, _, alg, r) = tlv(info)?;
            let (4, digest, ..) = tlv(r)? else { return None };
            Some((alg, digest))
        };
        let (alg, digest) = read().ok_or(CRYPT_E_ASN1_BADTAG)?;
        if self.subject.digest(Hash::from(alg)?).is_some_and(|d| d == digest) {
            Ok(())
        } else {
            Err(TRUST_E_BAD_DIGEST)
        }
    }

    /// Zeitpunkt aus einem gültigen Zeitstempel über diese Unterschrift
    fn timestamp(&self, sd: &SignedData) -> Option<u64> {
        self.token(sd).or_else(|| self.countersignature(sd))
    }
    /// Kette des Zeitstempeldienstes: Er muss zum bescheinigten Zeitpunkt gültig gewesen sein
    fn trusted_time(&self, cert: &[u8], certs: &[Vec<u8>], time: u64) -> Option<u64> {
        let (_, error) = self.chain(cert, certs, time, TIME_STAMPING, None);
        (error == 0 && time <= self.now).then_some(time)
    }
    /// Ältere Form nach PKCS #9: Gegenzeichnung mit Zeitangabe, Zertifikate stehen in der Hauptsignatur
    fn countersignature(&self, sd: &SignedData) -> Option<u64> {
        let counter = *SignerInfo::attribute(sd.signer.unsigned, ATTR_COUNTERSIGNATURE).first()?;
        let s = SignerInfo::parse(tlv(counter)?.1)?;
        let cert = check_signer(&s, PKCS7_DATA, sd.signer.signature, &sd.certs).ok()?;
        let (tag, time, ..) = tlv(SignerInfo::attribute(s.signed, ATTR_SIGNING_TIME).first()?)?;
        self.trusted_time(&cert, &sd.certs, certstore::der_time(tag, time)?)
    }
    /// Zeitstempel nach RFC 3161
    fn token(&self, sd: &SignedData) -> Option<u64> {
        let token = *SignerInfo::attribute(sd.signer.unsigned, ATTR_TIMESTAMP).first()?;
        let ts = SignedData::parse(token)?;
        if ts.kind != TST_INFO {
            return None;
        }
        // TSTInfo { Fassung, Richtlinie, messageImprint { Verfahren, Prüfsumme }, Nummer, Zeit … }
        let (0x30, info, ..) = tlv(ts.content)? else { return None };
        let f = elements(info);
        let (0x30, imprint, ..) = tlv(f.get(2)?)? else { return None };
        let (_, _, alg, r) = tlv(imprint)?;
        if tlv(r)?.1 != Hash::from(alg).ok()?.digest(&[sd.signer.signature]) {
            return None;
        }
        let (0x18, time, ..) = tlv(f.get(4)?)? else { return None };
        let time = certstore::der_time(0x18, time)?;
        let cert = check_signer(&ts.signer, ts.kind, ts.content, &ts.certs).ok()?;
        self.trusted_time(&cert, &ts.certs, time)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn der(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
        let body = parts.concat();
        let mut v = vec![tag];
        match body.len() {
            n @ 0..=0x7F => v.push(n as u8),
            n => v.extend([0x82, (n >> 8) as u8, n as u8]),
        }
        v.extend(body);
        v
    }

    /// Kleinste Datei, die ein Programmkopf ist; Platz für die Signatur folgt dahinter
    fn program() -> Vec<u8> {
        let mut f = vec![0u8; 0x200];
        f[..2].copy_from_slice(b"MZ");
        f[0x3C] = 0x40;
        f[0x40..0x44].copy_from_slice(b"PE\0\0");
        f[0x58..0x5A].copy_from_slice(&[0x0B, 0x02]);
        f[0x58 + 108] = 16;
        f.extend(b"Programmcode....");
        f
    }
    const ENTRY: usize = 0x58 + 112 + 32;

    /// Signatur anhängen: WIN_CERTIFICATE und Eintrag im Datenverzeichnis
    fn attach(mut f: Vec<u8>, sig: &[u8]) -> Vec<u8> {
        let (at, len) = (f.len() as u32, sig.len() as u32 + 8);
        f[ENTRY..ENTRY + 4].copy_from_slice(&at.to_le_bytes());
        f[ENTRY + 4..ENTRY + 8].copy_from_slice(&len.to_le_bytes());
        f.extend(len.to_le_bytes());
        f.extend([0, 2, 2, 0]);
        f.extend(sig);
        f
    }

    /// openssl signiert losgelöst; hier kommen der Inhalt und auf Wunsch ein Zeitstempel hinein
    fn assemble(cms: &[u8], content: &[u8], token: Option<&[u8]>) -> Vec<u8> {
        let info = elements(tlv(cms).unwrap().1);
        let mut sd: Vec<Vec<u8>> = elements(tlv(tlv(info[1]).unwrap().1).unwrap().1).into_iter().map(<[u8]>::to_vec).collect();
        let kind = der(6, &[SPC_INDIRECT_DATA]);
        sd[2] = der(0x30, &[&kind, &der(0xA0, &[&der(0x30, &[content])])]);
        if let Some(t) = token {
            let last = sd.last_mut().unwrap();
            let signer = tlv(tlv(last).unwrap().1).unwrap().1;
            let stamp = der(0xA1, &[&der(0x30, &[&der(6, &[ATTR_TIMESTAMP]), &der(0x31, &[t])])]);
            *last = der(0x31, &[&der(0x30, &[signer, &stamp])]);
        }
        let parts: Vec<&[u8]> = sd.iter().map(Vec::as_slice).collect();
        der(0x30, &[&der(6, &[SIGNED_DATA]), &der(0xA0, &[&der(0x30, &parts)])])
    }

    #[test]
    fn signatures_with_own_certificates() {
        let d = std::env::temp_dir().join(format!("nocta-signatur-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let ssl = |args: &str| {
            let o = Command::new("openssl").args(args.split(' ')).current_dir(&d).output().expect("openssl");
            assert!(o.status.success(), "openssl {args}: {}", String::from_utf8_lossy(&o.stderr));
        };
        let read = |n: &str| std::fs::read(d.join(n)).unwrap();
        ssl("req -x509 -newkey rsa:2048 -nodes -keyout ca.key -out ca.pem -days 9000 -subj /CN=Wurzel");
        std::fs::write(d.join("code"), "extendedKeyUsage=codeSigning\n").unwrap();
        std::fs::write(d.join("zeit"), "extendedKeyUsage=critical,timeStamping\n").unwrap();
        std::fs::write(d.join("web"), "extendedKeyUsage=serverAuth\n").unwrap();
        for (name, days) in [("code", 10), ("zeit", 9000), ("web", 10)] {
            ssl(&format!("req -newkey rsa:2048 -nodes -keyout {name}.key -out {name}.csr -subj /CN={name}"));
            ssl(&format!("x509 -req -in {name}.csr -CA ca.pem -CAkey ca.key -CAcreateserial -out {name}.pem -days {days} -extfile {name}"));
        }
        ssl("x509 -in ca.pem -outform DER -out ca.der");

        // SpcIndirectDataContent { SpcAttributeTypeAndOptionalValue, DigestInfo }, ohne äußere Kennung
        let sha256 = der(0x30, &[&der(6, &[&[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01]]), &[5, 0]]);
        let file = program();
        let digest = {
            // Der Eintrag selbst zählt nicht zur Prüfsumme, sagt aber, wo die Signatur beginnt
            let placed = attach(file.clone(), &[]);
            Pe::parse(&placed).unwrap().digest(Hash::Sha256).unwrap()
        };
        let kind = der(0x30, &[&der(6, &[&[0x2B, 0x06, 0x01, 0x04, 0x01, 0x82, 0x37, 0x02, 0x01, 0x0F]])]);
        let content = [kind, der(0x30, &[&sha256, &der(4, &[&digest])])].concat();
        std::fs::write(d.join("inhalt"), &content).unwrap();
        let sign = |name: &str| {
            ssl(&format!(
                "cms -sign -binary -in inhalt -signer {name}.pem -inkey {name}.key -md sha256 -econtent_type 1.3.6.1.4.1.311.2.1.4 -outform DER -out {name}.sig"
            ));
            read(&format!("{name}.sig"))
        };
        let roots = [read("ca.der")];
        let now = super::super::fs::now_filetime();
        let day = 86400 * 10_000_000u64;
        let check = |f: &[u8], at: u64| verify_with(f, None, &roots, at).1;

        let cms = sign("code");
        let good = attach(file.clone(), &assemble(&cms, &content, None));
        assert_eq!(check(&good, now), 0);
        assert_eq!(verify_with(&good, None, &roots, now).0.unwrap().chain.len(), 2);
        assert_eq!(verify_with(&good, None, &[], now).1, 0x800B_010A, "Wurzel fehlt: CERT_E_CHAINING");
        assert_eq!(check(&good, now + 30 * day), 0x800B_0101, "abgelaufen: CERT_E_EXPIRED");
        assert_eq!(check(&file, now), TRUST_E_NOSIGNATURE);
        assert_eq!(check(b"Text", now), TRUST_E_SUBJECT_FORM_UNKNOWN);
        let mut bad = good.clone();
        bad[0x205] ^= 1;
        assert_eq!(check(&bad, now), TRUST_E_BAD_DIGEST, "Programm verändert");
        // Prüfsumme in der Signatur passend gemacht: Dann stimmt die Unterschrift nicht mehr
        let forged_digest = Pe::parse(&bad).unwrap().digest(Hash::Sha256).unwrap();
        let mut forged = content.clone();
        let n = forged.len();
        forged[n - 32..].copy_from_slice(&forged_digest);
        let mut changed = file.clone();
        changed[0x205] ^= 1;
        assert_eq!(check(&attach(changed, &assemble(&cms, &forged, None)), now), TRUST_E_BAD_DIGEST);
        let web = attach(file.clone(), &assemble(&sign("web"), &content, None));
        assert_eq!(check(&web, now), 0x800B_0110, "falscher Zweck: CERT_E_WRONG_USAGE");

        // Zeitstempel: Die Datei bleibt nach Ablauf des Zertifikats gültig
        let full = assemble(&cms, &content, None);
        std::fs::write(d.join("unterschrift"), SignedData::parse(&full).unwrap().signer.signature).unwrap();
        std::fs::write(
            d.join("ts.cnf"),
            "[tsa]\ndefault_tsa=t\n[t]\nserial=nr\ndefault_policy=1.2.3.4\nsigner_digest=sha256\ndigests=sha256\n",
        )
        .unwrap();
        std::fs::write(d.join("nr"), "01").unwrap();
        ssl("ts -query -data unterschrift -sha256 -cert -no_nonce -out frage");
        ssl("ts -reply -config ts.cnf -queryfile frage -signer zeit.pem -inkey zeit.key -token_out -out marke");
        let stamped = attach(file.clone(), &assemble(&cms, &content, Some(&read("marke"))));
        let (signer, error) = verify_with(&stamped, None, &roots, now + 30 * day);
        assert_eq!(error, 0);
        assert!(signer.unwrap().time.abs_diff(now) < day);

        // Installationspaket: Inhalt, Namen und Zeiten gehören zur Prüfsumme
        let build = |text: &[u8], name: &str, sig: Option<&[u8]>, facts: Option<&[u8]>| {
            let mut c = cfb::CompoundFile::create(std::io::Cursor::new(Vec::new())).unwrap();
            c.create_storage("/ordner").unwrap();
            for (path, data) in [
                (name, Some(text)),
                ("/ordner/b", Some(&b"zwei"[..])),
                ("/\u{5}DigitalSignature", sig),
                ("/\u{5}MsiDigitalSignatureEx", facts),
            ] {
                if let Some(data) = data {
                    std::io::Write::write_all(&mut c.create_stream(path).unwrap(), data).unwrap();
                }
            }
            c.set_created_time("/ordner", std::time::UNIX_EPOCH).unwrap();
            c.set_modified_time("/ordner", std::time::UNIX_EPOCH).unwrap();
            c.into_inner().into_inner()
        };
        let digest = |f: &[u8]| msisign::Package::parse(f).unwrap().digest(|p| Hash::Sha256.digest(p));
        let plain = build(b"eins", "/a", None, None);
        let sum = digest(&plain).unwrap();
        let n = content.len();
        std::fs::write(d.join("inhalt"), [&content[..n - 32], &sum].concat()).unwrap();
        let sig = assemble(&sign("code"), &std::fs::read(d.join("inhalt")).unwrap(), None);
        assert_eq!(check(&plain, now), TRUST_E_NOSIGNATURE);
        assert_eq!(check(&build(b"eins", "/a", Some(&sig), None), now), 0);
        assert_eq!(check(&build(b"EINS", "/a", Some(&sig), None), now), TRUST_E_BAD_DIGEST);
        assert_eq!(check(&build(b"eins", "/a", Some(&sig), Some(&[0; 32])), now), TRUST_E_BAD_DIGEST);
        assert_eq!(check(&plain[..600], now), TRUST_E_SUBJECT_FORM_UNKNOWN);

        // MSIX-Paket: Die Signatur ist der letzte Eintrag, unterschrieben sind mehrere Prüfsummen
        let build = |text: &[u8], sig: &[u8]| {
            let mut files = vec![
                ("a.txt", text, true),
                ("AppxBlockMap.xml", &b"<BlockMap/>"[..], true),
                ("[Content_Types].xml", &b"<Types/>"[..], false),
            ];
            if !sig.is_empty() {
                files.push(("AppxSignature.p7x", sig, true));
            }
            crate::zip::build(&files)
        };
        let sum = msixsign::Package::parse(&build(b"eins", b"PKCX")).unwrap().digest(|p| Hash::Sha256.digest(p)).unwrap();
        assert_eq!(sum.len(), 4 + 4 * 36);
        // Ohne Signatur ist das Paket genau die Datei, über die unterschrieben wird
        let bare = build(b"eins", b"");
        let zip = crate::zip::Zip::open(&bare).unwrap();
        assert_eq!(sum[8..40], Hash::Sha256.digest(&[&bare[..zip.directory.0]]));
        assert_eq!(sum[44..76], Hash::Sha256.digest(&[&bare[zip.directory.0..]]));
        let kind = tlv(&content).unwrap().2.to_vec();
        let content = [kind, der(0x30, &[&sha256, &der(4, &[&sum])])].concat();
        std::fs::write(d.join("inhalt"), &content).unwrap();
        let sig = [b"PKCX".to_vec(), assemble(&sign("code"), &content, None)].concat();
        assert_eq!(check(&bare, now), TRUST_E_NOSIGNATURE);
        assert_eq!(check(&build(b"eins", &sig), now), 0);
        assert_eq!(check(&build(b"EINS", &sig), now), TRUST_E_BAD_DIGEST);

        // Kabinett: der Kopf mit reserviertem Bereich, dann der Inhalt, dann die Unterschrift
        let mut plain = [&b"MSCF"[..], &[0; 56], b"Ordner und Daten"].concat();
        plain[30] = 4;
        plain[36] = 20;
        let build = |sig: &[u8]| {
            let mut f = plain.clone();
            f[44..48].copy_from_slice(&(plain.len() as u32).to_le_bytes());
            f[48..52].copy_from_slice(&(sig.len() as u32).to_le_bytes());
            [&f, sig].concat()
        };
        let sum = Hash::Sha256.digest(&[&plain[..4], &plain[8..34], &plain[56..]]);
        let kind = tlv(&content).unwrap().2.to_vec();
        let content = [kind, der(0x30, &[&sha256, &der(4, &[&sum])])].concat();
        std::fs::write(d.join("inhalt"), &content).unwrap();
        let mut signed = build(&assemble(&sign("code"), &content, None));
        assert_eq!(check(&signed, now), 0);
        assert_eq!(check(&plain, now), TRUST_E_NOSIGNATURE);
        assert_eq!(check(&[&signed[..], b"x"].concat(), now), TRUST_E_NOSIGNATURE, "Angehängtes deckt niemand");
        signed[62] ^= 1;
        assert_eq!(check(&signed, now), TRUST_E_BAD_DIGEST);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Mitgelieferte Wurzel: Fingerabdruck, wie ihn Microsoft veröffentlicht
    #[test]
    fn microsoft_root_is_the_published_one() {
        let roots = certstore::pem(include_str!("../../certs/microsoft-identity-2020.pem"));
        let print: String = sha1::Sha1::digest(&roots[0]).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!((roots.len(), print.as_str()), (1, "f40042e2e5f7e8ef8189fed15519aece42c3bfa2"));
        assert!(!certstore::system_roots().contains(&roots[0]), "nicht für HTTPS");
        let roots = certstore::pem(include_str!("../../certs/microsoft-root-2010-2011.pem"));
        let prints: Vec<String> = roots.iter().map(|r| sha1::Sha1::digest(r).iter().map(|b| format!("{b:02x}")).collect()).collect();
        assert_eq!(prints, ["3b1efd3a66ea28b16697394703a72ca340a05bd5", "8f43288ad272f3103b6fb1428485ea3014c0bcfe"]);
        assert!(roots.iter().all(|r| !certstore::system_roots().contains(r)), "nicht für HTTPS");
    }

    /// Echte Datei von Hand prüfen: NOCTA_PE_SIGNED=/pfad/zur.exe
    #[test]
    #[ignore]
    fn signed_file_from_env() {
        let p = std::env::var("NOCTA_PE_SIGNED").unwrap();
        for p in p.split(':') {
            let mut f = std::fs::read(p).unwrap();
            let (s, e) = verify(&f, None);
            println!("{p}: {e:08X}, Kette {:?}, Zeit {:?}", s.as_ref().map(|s| s.chain.len()), s.map(|s| s.time));
            let n = f.len() / 2;
            f[n] ^= 1;
            println!("  verändert: {:08X}", verify(&f, None).1);
        }
    }
}
