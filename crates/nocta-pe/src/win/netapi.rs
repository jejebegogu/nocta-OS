#![allow(non_snake_case)]
//! netapi32, dhcpcsvc, wevtapi, winspool und credui: Auskünfte über Dienste, die ein Rechner
//! ohne Domäne, Drucker und Ereigniskanäle nicht hat.
//!
//! Quellen: Microsoft-Dokumentation „NetGetJoinInformation“, „NetGetAadJoinInformation“,
//! „DsRoleGetPrimaryDomainInformation“, „NetUserGetInfo“, „DhcpRequestParams“, „EvtQuery“,
//! „EnumPrinters“, „DocumentProperties“, „CredUIPromptForWindowsCredentials“.
//! Alle Antworten sind die, die Windows in derselben Lage gibt. Drucken fehlt noch (KI-PE-067).

use super::{heap, sysmisc};
use crate::{teb, wow};

const FALSE: i32 = 0;
const TRUE: i32 = 1;
const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_UNKNOWN_PRINTER_DRIVER: u32 = 1797;
const ERROR_INVALID_PRINTER_NAME: u32 = 1801;
const ERROR_EVT_CHANNEL_NOT_FOUND: u32 = 15007;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn fail(e: u32) -> i32 {
    teb::set_last_error(e);
    FALSE
}

// ---- netapi32 ----------------------------------------------------------------------------------

/// Arbeitsgruppe, wie Windows sie ohne Einstellung nennt
const WORKGROUP: &str = "WORKGROUP";

unsafe fn net_string(s: &str) -> *mut u8 {
    let w = wide(s);
    let p = heap::malloc(w.len() * 2);
    if !p.is_null() {
        std::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, p, w.len() * 2);
    }
    p
}
unsafe extern "win64" fn NetApiBufferFree(p: *mut u8) -> u32 {
    heap::free(p);
    0
}
/// Fremde Rechner lassen sich nicht befragen
unsafe fn local(server: *const u16) -> bool {
    match super::fs::str_w(server) {
        None => true,
        Some(s) => {
            let s = s.trim_start_matches('\\');
            s.is_empty() || s.eq_ignore_ascii_case("localhost") || s.eq_ignore_ascii_case(&sysmisc::netbios_name())
        }
    }
}
const ERROR_BAD_NETPATH: u32 = 53;

unsafe extern "win64" fn NetGetJoinInformation(server: *const u16, name: *mut u8, status: *mut u32) -> u32 {
    if name.is_null() || status.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    if !local(server) {
        return ERROR_BAD_NETPATH;
    }
    wow::put_ptr(name, net_string(WORKGROUP) as usize);
    status.write_unaligned(2); // NetSetupWorkgroupName
    0
}
/// Nicht bei Microsoft Entra angemeldet: Erfolg mit NULL
unsafe extern "win64" fn NetGetAadJoinInformation(_tenant: usize, out: *mut u8) -> i32 {
    if out.is_null() {
        return 0x8007_0057_u32 as i32;
    }
    wow::put_ptr(out, 0);
    0
}
extern "win64" fn NetFreeAadJoinInformation(_info: usize) {}

/// DSROLE_PRIMARY_DOMAIN_INFO_BASIC: Rolle, Flags, drei Namen, GUID
unsafe extern "win64" fn DsRoleGetPrimaryDomainInformation(server: *const u16, level: u32, out: *mut u8) -> u32 {
    if out.is_null() || !(1..=3).contains(&level) {
        return ERROR_INVALID_PARAMETER;
    }
    if !local(server) {
        return ERROR_BAD_NETPATH;
    }
    // Upgrade- (2) und Vorgangszustand (3) sind einzelne Nullen: nichts im Gange
    let ps = wow::ptr_size();
    let name = wide(WORKGROUP);
    let head = 8 + 3 * ps + 16;
    let p = heap::calloc(1, head + name.len() * 2);
    if p.is_null() {
        return 8; // ERROR_NOT_ENOUGH_MEMORY
    }
    if level == 1 {
        // Rolle 0 = DsRole_RoleStandaloneWorkstation
        std::ptr::copy_nonoverlapping(name.as_ptr() as *const u8, p.add(head), name.len() * 2);
        wow::put_ptr(p.add(8), p as usize + head);
    }
    wow::put_ptr(out, p as usize);
    0
}
unsafe extern "win64" fn DsRoleFreeMemory(p: *mut u8) {
    heap::free(p);
}
/// Kontodaten (Ablauf des Kennworts, Rechte) führt Nocta nicht
unsafe extern "win64" fn NetUserGetInfo(_server: usize, _user: usize, _level: u32, out: *mut u8) -> u32 {
    if !out.is_null() {
        wow::put_ptr(out, 0);
    }
    ERROR_NOT_SUPPORTED
}

pub fn netapi32_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        NetApiBufferFree,
        NetGetJoinInformation,
        NetGetAadJoinInformation,
        NetFreeAadJoinInformation,
        DsRoleGetPrimaryDomainInformation,
        DsRoleFreeMemory,
        NetUserGetInfo
    ]
}

// ---- dhcpcsvc ----------------------------------------------------------------------------------

unsafe extern "win64" fn DhcpCApiInitialize(version: *mut u32) -> u32 {
    if !version.is_null() {
        version.write_unaligned(2);
    }
    0
}
extern "win64" fn DhcpCApiCleanup() {}
/// Den DHCP-Austausch führt der NetworkManager; einzelne Optionen gibt er Programmen nicht weiter
#[allow(clippy::too_many_arguments)]
extern "win64" fn DhcpRequestParams(
    _flags: u32,
    _reserved: usize,
    _adapter: usize,
    _class: usize,
    _send: usize,
    _want: usize,
    _buf: usize,
    _size: usize,
    _id: usize,
) -> u32 {
    ERROR_FILE_NOT_FOUND
}

pub fn dhcpcsvc_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![DhcpCApiInitialize, DhcpCApiCleanup, DhcpRequestParams]
}

// ---- wevtapi -----------------------------------------------------------------------------------

/// Ereigniskanäle zum Lesen gibt es nicht; Einträge stehen im Systemprotokoll
extern "win64" fn EvtQuery(_session: usize, _path: usize, _query: usize, _flags: u32) -> usize {
    fail(ERROR_EVT_CHANNEL_NOT_FOUND) as usize
}
extern "win64" fn EvtNext(_results: usize, _n: u32, _events: usize, _timeout: u32, _flags: u32, _got: usize) -> i32 {
    fail(ERROR_INVALID_HANDLE)
}
extern "win64" fn EvtCreateRenderContext(_n: u32, _paths: usize, _flags: u32) -> usize {
    fail(ERROR_NOT_SUPPORTED) as usize
}
extern "win64" fn EvtRender(_ctx: usize, _event: usize, _flags: u32, _size: u32, _buf: usize, _used: usize, _count: usize) -> i32 {
    fail(ERROR_INVALID_HANDLE)
}
extern "win64" fn EvtClose(_h: usize) -> i32 {
    fail(ERROR_INVALID_HANDLE)
}

pub fn wevtapi_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![EvtQuery, EvtNext, EvtCreateRenderContext, EvtRender, EvtClose]
}

// ---- winspool ----------------------------------------------------------------------------------
//
// Ein Windows ohne eingerichteten Drucker: Die Liste ist leer, öffnen lässt sich nichts.

unsafe extern "win64" fn EnumPrintersW(
    _flags: u32,
    _name: usize,
    _level: u32,
    _buf: usize,
    _size: u32,
    needed: *mut u32,
    count: *mut u32,
) -> i32 {
    if needed.is_null() || count.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    needed.write_unaligned(0);
    count.write_unaligned(0);
    TRUE
}
unsafe extern "win64" fn OpenPrinterW(_name: usize, out: *mut u8, _defaults: usize) -> i32 {
    if !out.is_null() {
        wow::put_ptr(out, 0);
    }
    fail(ERROR_INVALID_PRINTER_NAME)
}
extern "win64" fn GetDefaultPrinterW(_buf: usize, _size: usize) -> i32 {
    fail(ERROR_FILE_NOT_FOUND)
}
extern "win64" fn ClosePrinter(_h: usize) -> i32 {
    fail(ERROR_INVALID_HANDLE)
}
extern "win64" fn GetPrinterW(_h: usize, _level: u32, _buf: usize, _size: u32, _needed: usize) -> i32 {
    fail(ERROR_INVALID_HANDLE)
}
extern "win64" fn GetPrinterDriverW(_h: usize, _env: usize, _level: u32, _buf: usize, _size: u32, _needed: usize) -> i32 {
    fail(ERROR_INVALID_HANDLE)
}
extern "win64" fn DeviceCapabilitiesW(_device: usize, _port: usize, _what: u16, _out: usize, _mode: usize) -> i32 {
    fail(ERROR_INVALID_PRINTER_NAME);
    -1
}
extern "win64" fn DocumentPropertiesW(_hwnd: usize, _h: usize, _name: usize, _out: usize, _in: usize, _mode: u32) -> i32 {
    fail(ERROR_INVALID_HANDLE);
    -1
}
// Druckertreiber für Windows kann Nocta nicht laden; Einrichten lehnt es deshalb ab
const NO_DRIVERS: i32 = 0x8007_0032_u32 as i32; // HRESULT_FROM_WIN32(ERROR_NOT_SUPPORTED)
unsafe extern "win64" fn UploadPrinterDriverPackageW(
    _server: usize,
    _inf: usize,
    _env: usize,
    _flags: u32,
    _hwnd: usize,
    _dest: usize,
    len: *mut u32,
) -> i32 {
    if !len.is_null() {
        len.write_unaligned(0);
    }
    NO_DRIVERS
}
extern "win64" fn InstallPrinterDriverFromPackageW(_server: usize, _inf: usize, _name: usize, _env: usize, _flags: u32) -> i32 {
    NO_DRIVERS
}
extern "win64" fn AddPrinterW(_server: usize, _level: u32, _printer: usize) -> usize {
    fail(ERROR_NOT_SUPPORTED);
    0
}
extern "win64" fn DeletePrinter(_h: usize) -> i32 {
    fail(ERROR_INVALID_HANDLE)
}
/// Befehle an einen Druckeranschluss; ein Handle dafür gibt OpenPrinter nie heraus
unsafe extern "win64" fn XcvDataW(
    _h: usize,
    _name: usize,
    _in: usize,
    _in_len: u32,
    _out: usize,
    _out_len: u32,
    needed: *mut u32,
    status: *mut u32,
) -> i32 {
    if !needed.is_null() {
        needed.write_unaligned(0);
    }
    if !status.is_null() {
        status.write_unaligned(ERROR_INVALID_HANDLE);
    }
    fail(ERROR_INVALID_HANDLE)
}
extern "win64" fn DeletePrinterDriverExW(_server: usize, _env: usize, _name: usize, _flags: u32, _version: u32) -> i32 {
    fail(ERROR_UNKNOWN_PRINTER_DRIVER)
}

pub fn winspool_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        EnumPrintersW,
        OpenPrinterW,
        GetDefaultPrinterW,
        ClosePrinter,
        GetPrinterW,
        GetPrinterDriverW,
        DeviceCapabilitiesW,
        DocumentPropertiesW,
        UploadPrinterDriverPackageW,
        InstallPrinterDriverFromPackageW,
        AddPrinterW,
        DeletePrinter,
        DeletePrinterDriverExW,
        XcvDataW,
    ]
}

// ---- credui ------------------------------------------------------------------------------------

/// Die Anmeldemaske von Windows prüft Kennwörter von Windows-Konten; die gibt es hier nicht
#[allow(clippy::too_many_arguments)]
extern "win64" fn CredUIPromptForWindowsCredentialsW(
    _info: usize,
    _error: u32,
    _package: usize,
    _in: usize,
    _in_size: u32,
    _out: usize,
    _out_size: usize,
    _save: usize,
    _flags: u32,
) -> u32 {
    ERROR_NOT_SUPPORTED
}

pub fn credui_exports() -> super::ExportTable {
    vec![("CredUIPromptForWindowsCredentialsW", CredUIPromptForWindowsCredentialsW as *const () as usize)]
}
