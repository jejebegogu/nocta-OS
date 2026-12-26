#![allow(non_snake_case)]
//! slc, sppc: Lizenzdienst von Windows (Software Licensing Client), wahrheitsgemäß ohne Lizenzen.
//!
//! Quelle: Microsoft-Dokumentation der einzelnen Funktionen („slpublic.h“) samt ihrer Fehlerzahlen.
//!
//! Jede Frage, ob ein Programm lizenziert ist, wird mit „nicht installiert“ beantwortet, nie mit
//! „gültig“. Produktschlüssel und Aktivieren gibt es nicht. Lizenzdokumente (`.xrm-ms`) legt der
//! Dienst ab und gibt sie wieder heraus, mehr nicht: Er prüft ihre Unterschrift nicht, und keine
//! Antwort über Rechte stützt sich auf sie. Programme gehen so ihren eigenen Weg, etwa die
//! Anmeldung mit einem Konto (KI-PE-082).

use super::gfx::com::{HResult, Iid, E_FAIL, E_INVALIDARG, S_OK};
use super::msxml::tree::{Rules, Tree};
use crate::wow;
use std::sync::atomic::{AtomicU32, Ordering};

const RIGHT_NOT_CONSUMED: HResult = 0xC004_F002_u32 as i32;
const LICENSE_FILE_NOT_INSTALLED: HResult = 0xC004_F011_u32 as i32;
const VALUE_NOT_FOUND: HResult = 0xC004_F012_u32 as i32;
const PKEY_NOT_INSTALLED: HResult = 0xC004_F014_u32 as i32;
const PRODUCT_SKU_NOT_INSTALLED: HResult = 0xC004_F015_u32 as i32;
const INVALID_LICENSE: HResult = 0xC004_F01F_u32 as i32;
const NOT_SUPPORTED: HResult = 0xC004_F016_u32 as i32;

/// Verbindung zum Dienst: Es gibt nur eine fortlaufende Nummer, sie trägt keinen Zustand
unsafe extern "win64" fn SLOpen(out: *mut u8) -> HResult {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    if out.is_null() {
        return E_INVALIDARG;
    }
    wow::put_ptr(out, NEXT.fetch_add(1, Ordering::SeqCst) as usize);
    S_OK
}
extern "win64" fn SLClose(h: usize) -> HResult {
    if h == 0 {
        E_INVALIDARG
    } else {
        S_OK
    }
}

/// Anzahl und Zeiger des Ergebnisses leeren
unsafe fn nothing(n: *mut u32, out: *mut u8, why: HResult) -> HResult {
    if n.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    n.write_unaligned(0);
    wow::put_ptr(out, 0);
    why
}
unsafe extern "win64" fn SLGetSLIDList(_h: usize, _by: u32, _id: *const Iid, _what: u32, n: *mut u32, out: *mut u8) -> HResult {
    nothing(n, out, VALUE_NOT_FOUND)
}
unsafe extern "win64" fn SLGetLicensingStatusInformation(
    _h: usize,
    app: *const Iid,
    sku: *const Iid,
    right: *const u16,
    n: *mut u32,
    out: *mut u8,
) -> HResult {
    if !right.is_null() {
        return E_INVALIDARG;
    }
    // Ohne Kennung ist das Ergebnis der letzten SLConsumeRight gemeint, die hier nie gelingt
    nothing(n, out, if app.is_null() && sku.is_null() { RIGHT_NOT_CONSUMED } else { PRODUCT_SKU_NOT_INSTALLED })
}
extern "win64" fn SLConsumeRight(_h: usize, app: *const Iid, _sku: *const Iid, _right: *const u16, _reserved: usize) -> HResult {
    if app.is_null() {
        E_INVALIDARG
    } else {
        PRODUCT_SKU_NOT_INSTALLED
    }
}

// ---- Angaben: Es gibt keine --------------------------------------------------------------------------------

unsafe extern "win64" fn SLGetPolicyInformation(_h: usize, _name: *const u16, _t: *mut u32, n: *mut u32, out: *mut u8) -> HResult {
    nothing(n, out, VALUE_NOT_FOUND)
}
extern "win64" fn SLGetPolicyInformationDWORD(_h: usize, _name: *const u16, _out: *mut u32) -> HResult {
    VALUE_NOT_FOUND
}
unsafe extern "win64" fn SLGetServiceInformation(_h: usize, _name: *const u16, _t: *mut u32, n: *mut u32, out: *mut u8) -> HResult {
    nothing(n, out, VALUE_NOT_FOUND)
}
unsafe extern "win64" fn SLGetApplicationInformation(
    _h: usize,
    _app: *const Iid,
    _name: *const u16,
    _t: *mut u32,
    n: *mut u32,
    out: *mut u8,
) -> HResult {
    nothing(n, out, VALUE_NOT_FOUND)
}
unsafe extern "win64" fn SLGetProductSkuInformation(
    _h: usize,
    _sku: *const Iid,
    _name: *const u16,
    _t: *mut u32,
    n: *mut u32,
    out: *mut u8,
) -> HResult {
    nothing(n, out, VALUE_NOT_FOUND)
}
unsafe extern "win64" fn SLGetPKeyInformation(
    _h: usize,
    _key: *const Iid,
    _name: *const u16,
    _t: *mut u32,
    n: *mut u32,
    out: *mut u8,
) -> HResult {
    nothing(n, out, PKEY_NOT_INSTALLED)
}
extern "win64" fn SLGetPKeyId(_h: usize, _kind: *const u16, _key: *const u16, _n: u32, _data: *const u8, _out: *mut Iid) -> HResult {
    PKEY_NOT_INSTALLED
}
unsafe extern "win64" fn SLGetWindowsInformation(_name: *const u16, _t: *mut u32, n: *mut u32, out: *mut u8) -> HResult {
    nothing(n, out, VALUE_NOT_FOUND)
}
extern "win64" fn SLGetWindowsInformationDWORD(_name: *const u16, _out: *mut u32) -> HResult {
    VALUE_NOT_FOUND
}

// ---- Lizenzdokumente: abgelegt, aber ohne Wirkung ----------------------------------------------------------

/// Kennung eines Dokuments: aus dem Inhalt, dasselbe Dokument hat also immer dieselbe
fn document_id(blob: &[u8]) -> Iid {
    use sha2::Digest;
    let mut id: Iid = sha2::Sha256::digest(blob)[..16].try_into().unwrap_or_default();
    // Als Zufallskennung (Fassung 4) ausweisen
    id[7] = id[7] & 0x0F | 0x40;
    id[8] = id[8] & 0x3F | 0x80;
    id
}
fn document_file(id: &Iid) -> std::path::PathBuf {
    let name: String = id.iter().map(|b| format!("{b:02x}")).collect();
    super::advapi32::dir().join("licenses").join(format!("{name}.xrm-ms"))
}
/// Dokument aus dem Speicher des Programms, wenn es eine Lizenz (XrML) ist
unsafe fn document<'a>(n: u32, blob: *const u8) -> Result<&'a [u8], HResult> {
    if blob.is_null() || n == 0 {
        return Err(E_INVALIDARG);
    }
    let bytes = std::slice::from_raw_parts(blob, n as usize);
    let text = String::from_utf8_lossy(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes));
    let mut tree = Tree::new();
    let read = tree.parse(text.trim_end_matches('\0'), &Rules { keep_space: true, dtd: false, max_depth: 256 });
    let top = read.ok().and_then(|_| tree.document_element()).ok_or(INVALID_LICENSE)?;
    let known = matches!(tree[top].local(), "license" | "licenseGroup")
        && tree.namespace(top, tree[top].prefix()).as_deref() == Some("urn:mpeg:mpeg21:2003:01-REL-R-NS");
    known.then_some(bytes).ok_or(INVALID_LICENSE)
}
unsafe extern "win64" fn SLInstallLicense(_h: usize, n: u32, blob: *const u8, out: *mut Iid) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let bytes = match document(n, blob) {
        Ok(b) => b,
        Err(e) => return e,
    };
    let id = document_id(bytes);
    let file = document_file(&id);
    let tmp = file.with_extension(std::process::id().to_string());
    let dir = file.parent().unwrap_or(&file);
    let done = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&tmp, bytes)).and_then(|_| std::fs::rename(&tmp, &file));
    if let Err(e) = done {
        eprintln!("nocta-pe: Lizenzdokument {}: {e}", file.display());
        return E_FAIL;
    }
    out.write_unaligned(id);
    S_OK
}
unsafe extern "win64" fn SLGetLicenseFileId(_h: usize, n: u32, blob: *const u8, out: *mut Iid) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    match document(n, blob).map(document_id) {
        Err(e) => e,
        Ok(id) if !document_file(&id).exists() => LICENSE_FILE_NOT_INSTALLED,
        Ok(id) => {
            out.write_unaligned(id);
            S_OK
        }
    }
}
unsafe extern "win64" fn SLGetLicense(_h: usize, file: *const Iid, n: *mut u32, out: *mut u8) -> HResult {
    if file.is_null() || n.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    let Ok(bytes) = std::fs::read(document_file(&file.read_unaligned())) else {
        return nothing(n, out, LICENSE_FILE_NOT_INSTALLED);
    };
    // Das Programm gibt den Speicher mit LocalFree frei
    let p = super::sysinfo::LocalAlloc(0, bytes.len()) as *mut u8;
    if p.is_null() {
        return E_FAIL;
    }
    p.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
    n.write_unaligned(bytes.len() as u32);
    wow::put_ptr(out, p as usize);
    S_OK
}
unsafe extern "win64" fn SLUninstallLicense(_h: usize, file: *const Iid) -> HResult {
    if file.is_null() {
        return E_INVALIDARG;
    }
    match std::fs::remove_file(document_file(&file.read_unaligned())) {
        Ok(()) => S_OK,
        Err(_) => LICENSE_FILE_NOT_INSTALLED,
    }
}

// ---- Produktschlüssel und Aktivieren gibt es nicht ---------------------------------------------------------

extern "win64" fn SLInstallProofOfPurchase(
    _h: usize,
    _kind: *const u16,
    _key: *const u16,
    _n: u32,
    _data: *const u8,
    _out: *mut Iid,
) -> HResult {
    NOT_SUPPORTED
}
extern "win64" fn SLUninstallProofOfPurchase(_h: usize, _key: *const Iid) -> HResult {
    PKEY_NOT_INSTALLED
}
extern "win64" fn SLSetCurrentProductKey(_h: usize, _sku: *const Iid, _key: *const Iid) -> HResult {
    PKEY_NOT_INSTALLED
}
extern "win64" fn SLActivateProduct(
    _h: usize,
    _sku: *const Iid,
    _n: u32,
    _data: *const u8,
    _info: *const u8,
    _proxy: *const u16,
    _port: u16,
) -> HResult {
    PRODUCT_SKU_NOT_INSTALLED
}
unsafe extern "win64" fn SLGenerateOfflineInstallationId(_h: usize, _sku: *const Iid, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    wow::put_ptr(out, 0);
    PKEY_NOT_INSTALLED
}
extern "win64" fn SLDepositOfflineConfirmationId(_h: usize, _sku: *const Iid, _install: *const u16, _confirm: *const u16) -> HResult {
    PRODUCT_SKU_NOT_INSTALLED
}

unsafe extern "win64" fn SLGetInstalledProductKeyIds(_h: usize, _sku: *const Iid, n: *mut u32, out: *mut u8) -> HResult {
    nothing(n, out, PKEY_NOT_INSTALLED)
}
extern "win64" fn SLDepositMigrationBlob(_file: usize) -> HResult {
    NOT_SUPPORTED
}
unsafe extern "win64" fn SLGetAuthenticationResult(_h: usize, n: *mut u32, out: *mut u8) -> HResult {
    nothing(n, out, NOT_SUPPORTED)
}
extern "win64" fn SLSetAuthenticationData(_h: usize, _n: u32, _data: *const u8) -> HResult {
    NOT_SUPPORTED
}

// ---- Richtlinien eines Programms: Ohne Lizenz gibt es keine ------------------------------------------------

unsafe extern "win64" fn SLLoadApplicationPolicies(_app: *const Iid, _sku: *const Iid, _flags: u32, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    wow::put_ptr(out, 0);
    PRODUCT_SKU_NOT_INSTALLED
}
extern "win64" fn SLUnloadApplicationPolicies(_context: usize, _flags: u32) -> HResult {
    E_INVALIDARG
}
extern "win64" fn SLPersistApplicationPolicies(_app: *const Iid, _sku: *const Iid, _flags: u32) -> HResult {
    PRODUCT_SKU_NOT_INSTALLED
}
unsafe extern "win64" fn SLGetApplicationPolicy(_context: usize, _name: *const u16, _t: *mut u32, n: *mut u32, out: *mut u8) -> HResult {
    nothing(n, out, VALUE_NOT_FOUND)
}

/// Funktionen, deren Argumente Microsoft nicht beschreibt. Office lädt den Dienst nur, wenn es alle
/// findet. Die Absage liest kein Argument; in 32 Bit müsste sie wissen, wie viele sie abräumt, dort
/// fehlen sie deshalb.
const UNDOCUMENTED: [&str; 10] = [
    "SLDepositTokenActivationResponse",
    "SLFreeTokenActivationCertificates",
    "SLFreeTokenActivationGrants",
    "SLGenerateTokenActivationChallenge",
    "SLGetTokenActivationCertificates",
    "SLGetTokenActivationGrants",
    "SLPersistRTSPayloadOverride",
    "SLReArm",
    "SLRegisterPlugin",
    "SLSignTokenActivationChallenge",
];
extern "win64" fn undocumented() -> HResult {
    NOT_SUPPORTED
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut all = t![
        SLOpen,
        SLClose,
        SLGetSLIDList,
        SLGetLicensingStatusInformation,
        SLConsumeRight,
        SLGetPolicyInformation,
        SLGetPolicyInformationDWORD,
        SLGetServiceInformation,
        SLGetApplicationInformation,
        SLGetProductSkuInformation,
        SLGetPKeyInformation,
        SLGetPKeyId,
        SLGetLicense,
        SLGetLicenseFileId,
        SLGetWindowsInformation,
        SLGetWindowsInformationDWORD,
        SLInstallLicense,
        SLUninstallLicense,
        SLInstallProofOfPurchase,
        SLUninstallProofOfPurchase,
        SLSetCurrentProductKey,
        SLActivateProduct,
        SLGenerateOfflineInstallationId,
        SLDepositOfflineConfirmationId,
        SLGetInstalledProductKeyIds,
        SLDepositMigrationBlob,
        SLGetAuthenticationResult,
        SLSetAuthenticationData,
        SLLoadApplicationPolicies,
        SLUnloadApplicationPolicies,
        SLPersistApplicationPolicies,
        SLGetApplicationPolicy,
    ];
    if !wow::active() {
        all.extend(UNDOCUMENTED.map(|name| (name, undocumented as *const () as usize)));
    }
    all
}
