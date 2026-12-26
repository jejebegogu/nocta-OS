#![allow(non_snake_case)]
//! crypt32, wintrust: Module anmelden, die eigene Dateiarten unterschreiben oder prüfen
//! (Subject Interface Packages) und eigene Prüfwege (Action-IDs).
//!
//! Quelle: Microsoft-Dokumentation „CryptSIPAddProvider“ (`mssip.h`) und „WintrustAddActionID“
//! (`wintrust.h`). Angemeldet wird an der Stelle der Registry, die Windows dafür benutzt. Nocta
//! selbst prüft Unterschriften mit eigenem Code und ruft fremde Module nicht auf (KI-PE-022).

use super::fs::str_w;
use super::{advapi32, ole32};
use crate::{teb, wow};

const FALSE: i32 = 0;
const TRUE: i32 = 1;
const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_INVALID_PARAMETER: u32 = 87;
const REG_SZ: u32 = 1;

const SIP: &str = "SOFTWARE\\Microsoft\\Cryptography\\OID\\EncodingType 0";
/// Schlüssel je Funktion, in der Reihenfolge von SIP_ADD_NEWPROVIDER
const SIP_FUNCTIONS: [&str; 8] = [
    "CryptSIPDllIsMyFileType",
    "CryptSIPDllGetSignedDataMsg",
    "CryptSIPDllPutSignedDataMsg",
    "CryptSIPDllCreateIndirectData",
    "CryptSIPDllVerifyIndirectData",
    "CryptSIPDllRemoveSignedDataMsg",
    "CryptSIPDllIsMyFileType2",
    "CryptSIPDllGetCaps",
];
const TRUST: &str = "SOFTWARE\\Microsoft\\Cryptography\\Providers\\Trust";
/// Schlüssel je Schritt, in der Reihenfolge von CRYPT_REGISTER_ACTIONID
const TRUST_STEPS: [&str; 8] =
    ["Initialization", "Message", "Signature", "Certificate", "CertCheck", "FinalPolicy", "DiagnosticPolicy", "Cleanup"];

fn failed(e: u32) -> i32 {
    teb::set_last_error(e);
    FALSE
}
fn sz(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}
/// Text hinter dem Zeiger an `at` (Bytes ab `base`)
unsafe fn text(base: *const u8, at: usize) -> Option<String> {
    str_w(wow::get_ptr(base.add(at)) as *const u16).filter(|s| !s.is_empty())
}
/// (Schlüssel, DLL, Funktion) eintragen
fn register(entries: &[(String, String, String)], names: [&str; 2]) -> i32 {
    let done = advapi32::edit(|reg| {
        for (key, dll, function) in entries {
            reg.set(true, key, names[0], REG_SZ, sz(dll));
            reg.set(true, key, names[1], REG_SZ, sz(function));
        }
    });
    done.map_or_else(|e| failed(e as u32), |_| TRUE)
}
fn unregister(keys: &[String]) -> i32 {
    // Erst nachsehen: Nur was da ist, lässt sich abmelden
    let there: Vec<&String> = advapi32::edit(|reg| keys.iter().filter(|k| reg.has_key(true, k)).collect::<Vec<_>>()).unwrap_or_default();
    if there.is_empty() {
        return failed(ERROR_FILE_NOT_FOUND);
    }
    match there.iter().try_for_each(|k| advapi32::remove_tree(k)) {
        Ok(()) => TRUE,
        Err(e) => failed(e as u32),
    }
}

unsafe extern "win64" fn CryptSIPAddProvider(new: *const u8) -> i32 {
    if new.is_null() {
        return failed(ERROR_INVALID_PARAMETER);
    }
    // cbStruct, Kennung, DLL, „MagicNumber“ (unbenutzt), dann die acht Namen
    let p = wow::ptr_size();
    let subject = wow::get_ptr(new.add(p)) as *const u8;
    let (Some(dll), false) = (text(new, 2 * p), subject.is_null()) else { return failed(ERROR_INVALID_PARAMETER) };
    let id = ole32::guid_string(subject);
    // Ältere Programme übergeben die Struktur ohne die letzten Felder
    let size = (new as *const u32).read_unaligned() as usize;
    let entries: Vec<_> = SIP_FUNCTIONS
        .iter()
        .enumerate()
        .filter(|(i, _)| (i + 5) * p <= size)
        .filter_map(|(i, n)| Some((format!("{SIP}\\{n}\\{id}"), dll.clone(), text(new, (i + 4) * p)?)))
        .collect();
    register(&entries, ["Dll", "FuncName"])
}
unsafe extern "win64" fn CryptSIPRemoveProvider(subject: *const u8) -> i32 {
    if subject.is_null() {
        return failed(ERROR_INVALID_PARAMETER);
    }
    let id = ole32::guid_string(subject);
    unregister(&SIP_FUNCTIONS.map(|n| format!("{SIP}\\{n}\\{id}")))
}
unsafe extern "win64" fn WintrustAddActionID(action: *const u8, _flags: u32, info: *const u8) -> i32 {
    if action.is_null() || info.is_null() {
        return failed(ERROR_INVALID_PARAMETER);
    }
    let p = wow::ptr_size();
    let id = ole32::guid_string(action);
    // Je Schritt eine CRYPT_TRUST_REG_ENTRY: cbStruct, DLL, Funktion
    let entries: Vec<_> = TRUST_STEPS
        .iter()
        .enumerate()
        .filter_map(|(i, n)| {
            let at = p + i * 3 * p;
            Some((format!("{TRUST}\\{n}\\{id}"), text(info, at + p)?, text(info, at + 2 * p)?))
        })
        .collect();
    register(&entries, ["$DLL", "$Function"])
}
unsafe extern "win64" fn WintrustRemoveActionID(action: *const u8) -> i32 {
    if action.is_null() {
        return failed(ERROR_INVALID_PARAMETER);
    }
    let id = ole32::guid_string(action);
    unregister(&TRUST_STEPS.map(|n| format!("{TRUST}\\{n}\\{id}")))
}

pub fn crypt_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![CryptSIPAddProvider, CryptSIPRemoveProvider]
}
pub fn wintrust_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![WintrustAddActionID, WintrustRemoveActionID]
}
