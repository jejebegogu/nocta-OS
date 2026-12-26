#![allow(non_snake_case)]
//! slc, sppc: Lizenzdienst von Windows (Software Licensing Client), wahrheitsgemäß leer.
//!
//! Quelle: Microsoft-Dokumentation der einzelnen Funktionen („slpublic.h“) samt ihrer Fehlerzahlen.
//!
//! In Nocta ist nie eine Lizenz oder ein Produktschlüssel hinterlegt. Jede Frage nach einer Lizenz
//! wird deshalb mit „nicht installiert“ beantwortet, nie mit „gültig“. Installieren und Aktivieren gibt
//! es nicht. Programme können so ihren eigenen Weg gehen, etwa die Anmeldung mit einem Konto
//! (KI-PE-082).

use super::gfx::com::{HResult, Iid, E_INVALIDARG, S_OK};
use crate::wow;
use std::sync::atomic::{AtomicU32, Ordering};

const RIGHT_NOT_CONSUMED: HResult = 0xC004_F002_u32 as i32;
const LICENSE_FILE_NOT_INSTALLED: HResult = 0xC004_F011_u32 as i32;
const VALUE_NOT_FOUND: HResult = 0xC004_F012_u32 as i32;
const PKEY_NOT_INSTALLED: HResult = 0xC004_F014_u32 as i32;
const PRODUCT_SKU_NOT_INSTALLED: HResult = 0xC004_F015_u32 as i32;
const NOT_SUPPORTED: HResult = 0xC004_F016_u32 as i32;

/// Verbindung zum Dienst: Es gibt nur eine fortlaufende Nummer, der Dienst selbst hat keinen Zustand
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
unsafe extern "win64" fn SLGetLicense(_h: usize, _file: *const Iid, n: *mut u32, out: *mut u8) -> HResult {
    nothing(n, out, LICENSE_FILE_NOT_INSTALLED)
}
extern "win64" fn SLGetLicenseFileId(_h: usize, _n: u32, _blob: *const u8, _out: *mut Iid) -> HResult {
    LICENSE_FILE_NOT_INSTALLED
}
unsafe extern "win64" fn SLGetWindowsInformation(_name: *const u16, _t: *mut u32, n: *mut u32, out: *mut u8) -> HResult {
    nothing(n, out, VALUE_NOT_FOUND)
}
extern "win64" fn SLGetWindowsInformationDWORD(_name: *const u16, _out: *mut u32) -> HResult {
    VALUE_NOT_FOUND
}

// ---- Installieren und Aktivieren gibt es nicht -------------------------------------------------------------

extern "win64" fn SLInstallLicense(_h: usize, _n: u32, _blob: *const u8, _out: *mut Iid) -> HResult {
    NOT_SUPPORTED
}
extern "win64" fn SLUninstallLicense(_h: usize, _file: *const Iid) -> HResult {
    LICENSE_FILE_NOT_INSTALLED
}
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
