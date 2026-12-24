#![allow(non_snake_case)]
//! ncrypt.dll: dauerhaft gespeicherte Schlüssel (CNG-Schlüsselspeicher).
//!
//! Quellen: Microsoft-Dokumentation „NCryptOpenStorageProvider“, „CNG Key Storage Providers“ und die
//! Rückgabewerte der übrigen NCrypt-Funktionen.
//! Nocta hat keinen Schlüsselspeicher, weder im TPM noch auf der Platte (KI-PE-070). Schon das Öffnen
//! schlägt fehl; Programme wie Chromium verzichten dann auf gerätegebundene Schlüssel. Schlüssel im
//! Arbeitsspeicher bietet bcrypt.dll.

use super::fs::str_w;
use crate::wow;

const NTE_INVALID_PARAMETER: i32 = 0x8009_0027_u32 as i32;
const NTE_INVALID_HANDLE: i32 = 0x8009_0026_u32 as i32;
const NTE_NOT_SUPPORTED: i32 = 0x8009_0029_u32 as i32;
const NTE_DEVICE_NOT_READY: i32 = 0x8009_0030_u32 as i32;

unsafe extern "win64" fn NCryptOpenStorageProvider(out: *mut u8, name: *const u16, _flags: u32) -> i32 {
    if out.is_null() {
        return NTE_INVALID_PARAMETER;
    }
    wow::put_ptr(out, 0);
    // „Microsoft Platform Crypto Provider“ ist das TPM: So antwortet Windows auf Rechnern ohne eines
    if str_w(name).is_some_and(|n| n == "Microsoft Platform Crypto Provider") {
        NTE_DEVICE_NOT_READY
    } else {
        NTE_NOT_SUPPORTED
    }
}
extern "win64" fn NCryptOpenKey(_provider: usize, _key: usize, _name: usize, _spec: u32, _flags: u32) -> i32 {
    NTE_INVALID_HANDLE
}
extern "win64" fn NCryptCreatePersistedKey(_provider: usize, _key: usize, _alg: usize, _name: usize, _spec: u32, _flags: u32) -> i32 {
    NTE_INVALID_HANDLE
}
extern "win64" fn NCryptFinalizeKey(_key: usize, _flags: u32) -> i32 {
    NTE_INVALID_HANDLE
}
extern "win64" fn NCryptDeleteKey(_key: usize, _flags: u32) -> i32 {
    NTE_INVALID_HANDLE
}
extern "win64" fn NCryptFreeObject(_object: usize) -> i32 {
    NTE_INVALID_HANDLE
}
extern "win64" fn NCryptIsAlgSupported(_provider: usize, _alg: usize, _flags: u32) -> i32 {
    NTE_INVALID_HANDLE
}
extern "win64" fn NCryptGetProperty(_object: usize, _name: usize, _out: usize, _size: u32, _done: usize, _flags: u32) -> i32 {
    NTE_INVALID_HANDLE
}
extern "win64" fn NCryptSetProperty(_object: usize, _name: usize, _value: usize, _size: u32, _flags: u32) -> i32 {
    NTE_INVALID_HANDLE
}
#[allow(clippy::too_many_arguments)]
extern "win64" fn NCryptExportKey(
    _key: usize,
    _with: usize,
    _kind: usize,
    _params: usize,
    _out: usize,
    _size: u32,
    _done: usize,
    _flags: u32,
) -> i32 {
    NTE_INVALID_HANDLE
}
#[allow(clippy::too_many_arguments)]
extern "win64" fn NCryptImportKey(
    _provider: usize,
    _with: usize,
    _kind: usize,
    _params: usize,
    _key: usize,
    _data: usize,
    _size: u32,
    _flags: u32,
) -> i32 {
    NTE_INVALID_HANDLE
}
#[allow(clippy::too_many_arguments)]
extern "win64" fn NCryptSignHash(
    _key: usize,
    _padding: usize,
    _hash: usize,
    _hash_len: u32,
    _out: usize,
    _size: u32,
    _done: usize,
    _flags: u32,
) -> i32 {
    NTE_INVALID_HANDLE
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        NCryptOpenStorageProvider,
        NCryptOpenKey,
        NCryptCreatePersistedKey,
        NCryptFinalizeKey,
        NCryptDeleteKey,
        NCryptFreeObject,
        NCryptIsAlgSupported,
        NCryptGetProperty,
        NCryptSetProperty,
        NCryptExportKey,
        NCryptImportKey,
        NCryptSignHash
    ]
}
