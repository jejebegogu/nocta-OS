#![allow(non_snake_case)]
//! mpr.dll: Netzlaufwerke und Netzwerkumgebung (WNet*).
//! Quellen: Microsoft-Dokumentation „Windows Networking (WNet) Functions“ (winnetwk.h).
//!
//! Nocta hat keinen Netzwerkanbieter: Kein Laufwerksbuchstabe zeigt auf eine Freigabe, Aufzählungen
//! sind leer, und Verbinden meldet, dass kein Netz den Pfad kennt (KI-PE-089).

use super::fs::{put_w, str_a, str_w};
use super::ExportTable;
use std::sync::Mutex;

const NO_ERROR: u32 = 0;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_BAD_NET_NAME: u32 = 67;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_MORE_DATA: u32 = 234;
const ERROR_NO_MORE_ITEMS: u32 = 259;
const ERROR_BAD_DEVICE: u32 = 1200;
const ERROR_NO_NET_OR_BAD_PATH: u32 = 1203;
const ERROR_BAD_PROVIDER: u32 = 1204;
const ERROR_NO_NETWORK: u32 = 1222;
const ERROR_NOT_CONNECTED: u32 = 2250;

/// Offene Aufzählungen; alle sind leer
static ENUMS: Mutex<Vec<usize>> = Mutex::new(Vec::new());

/// Ein gültiger Gerätename ist hier immer lokal
fn local_device(name: Option<String>) -> u32 {
    let name = name.unwrap_or_default().to_ascii_uppercase();
    let b = name.as_bytes();
    let drive = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
    if drive || name.starts_with("LPT") {
        ERROR_NOT_CONNECTED
    } else {
        ERROR_BAD_DEVICE
    }
}
unsafe extern "win64" fn WNetGetConnectionW(local: *const u16, _remote: *mut u16, _len: *mut u32) -> u32 {
    local_device(str_w(local))
}
unsafe extern "win64" fn WNetGetConnectionA(local: *const u8, _remote: *mut u8, _len: *mut u32) -> u32 {
    local_device(str_a(local))
}
unsafe extern "win64" fn WNetGetUniversalNameW(local: *const u16, _level: u32, _buf: *mut u8, _len: *mut u32) -> u32 {
    local_device(str_w(local))
}

unsafe extern "win64" fn WNetOpenEnumW(scope: u32, _kind: u32, _usage: u32, resource: *const u8, out: *mut u8) -> u32 {
    const RESOURCE_GLOBALNET: u32 = 2;
    const RESOURCE_CONTEXT: u32 = 5;
    if out.is_null() || scope == 0 || scope > RESOURCE_CONTEXT || (scope != RESOURCE_GLOBALNET && !resource.is_null()) {
        return ERROR_INVALID_PARAMETER;
    }
    let mut open = ENUMS.lock().unwrap();
    let handle = open.iter().max().map_or(0x4D50_0004, |h| h + 4);
    open.push(handle);
    crate::wow::put_ptr(out, handle);
    NO_ERROR
}
unsafe extern "win64" fn WNetEnumResourceW(handle: usize, count: *mut u32, _buf: *mut u8, _len: *mut u32) -> u32 {
    if !ENUMS.lock().unwrap().contains(&handle) {
        return ERROR_INVALID_HANDLE;
    }
    if !count.is_null() {
        count.write_unaligned(0);
    }
    ERROR_NO_MORE_ITEMS
}
extern "win64" fn WNetCloseEnum(handle: usize) -> u32 {
    let mut open = ENUMS.lock().unwrap();
    match open.iter().position(|&h| h == handle) {
        Some(i) => {
            open.swap_remove(i);
            NO_ERROR
        }
        None => ERROR_INVALID_HANDLE,
    }
}

unsafe extern "win64" fn WNetGetProviderNameW(_kind: u32, _buf: *mut u16, _len: *mut u32) -> u32 {
    ERROR_NO_NETWORK
}
unsafe extern "win64" fn WNetGetNetworkInformationW(_provider: *const u16, _info: *mut u8) -> u32 {
    ERROR_BAD_PROVIDER
}
unsafe extern "win64" fn WNetGetResourceInformationW(_resource: *const u8, _buf: *mut u8, _len: *mut u32, _system: *mut u8) -> u32 {
    ERROR_BAD_NET_NAME
}

unsafe extern "win64" fn WNetAddConnectionW(_remote: *const u16, _password: *const u16, _local: *const u16) -> u32 {
    ERROR_NO_NET_OR_BAD_PATH
}
unsafe extern "win64" fn WNetAddConnection2W(_resource: *const u8, _password: *const u16, _user: *const u16, _flags: u32) -> u32 {
    ERROR_NO_NET_OR_BAD_PATH
}
unsafe extern "win64" fn WNetAddConnection3W(
    _owner: usize,
    _resource: *const u8,
    _password: *const u16,
    _user: *const u16,
    _flags: u32,
) -> u32 {
    ERROR_NO_NET_OR_BAD_PATH
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn WNetUseConnectionW(
    _owner: usize,
    _resource: *const u8,
    _password: *const u16,
    _user: *const u16,
    _flags: u32,
    _name: *mut u16,
    _len: *mut u32,
    _result: *mut u32,
) -> u32 {
    ERROR_NO_NET_OR_BAD_PATH
}
unsafe extern "win64" fn WNetCancelConnectionW(_name: *const u16, _force: i32) -> u32 {
    ERROR_NOT_CONNECTED
}
unsafe extern "win64" fn WNetCancelConnection2W(_name: *const u16, _flags: u32, _force: i32) -> u32 {
    ERROR_NOT_CONNECTED
}

/// Ohne Gerät: der angemeldete Benutzer
unsafe extern "win64" fn WNetGetUserW(name: *const u16, user: *mut u16, len: *mut u32) -> u32 {
    if let Some(device) = str_w(name) {
        return local_device(Some(device));
    }
    if user.is_null() || len.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    let own = super::sysinfo::user_name();
    let need = own.encode_utf16().count() as u32 + 1;
    if len.read_unaligned() < need {
        len.write_unaligned(need);
        return ERROR_MORE_DATA;
    }
    put_w(&own, user, need);
    NO_ERROR
}
/// Kein Anbieter, also auch keine Meldung von einem
unsafe extern "win64" fn WNetGetLastErrorW(code: *mut u32, text: *mut u16, text_len: u32, name: *mut u16, name_len: u32) -> u32 {
    if code.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    code.write_unaligned(0);
    for (p, n) in [(text, text_len), (name, name_len)] {
        if !p.is_null() && n > 0 {
            p.write_unaligned(0);
        }
    }
    NO_ERROR
}

pub(super) fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        WNetGetConnectionW,
        WNetGetConnectionA,
        WNetGetUniversalNameW,
        WNetOpenEnumW,
        WNetEnumResourceW,
        WNetCloseEnum,
        WNetGetProviderNameW,
        WNetGetNetworkInformationW,
        WNetGetResourceInformationW,
        WNetAddConnectionW,
        WNetAddConnection2W,
        WNetAddConnection3W,
        WNetUseConnectionW,
        WNetCancelConnectionW,
        WNetCancelConnection2W,
        WNetGetUserW,
        WNetGetLastErrorW,
    ]
}
