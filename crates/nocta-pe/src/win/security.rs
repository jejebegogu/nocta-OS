//! advapi32: Zugriffstoken, SIDs und Rechte (für Abfragen wie „Bin ich Administrator?“).
//!
//! Quelle: Microsoft-Dokumentation zu OpenProcessToken, GetTokenInformation, TOKEN_USER,
//! TOKEN_GROUPS, SID-Aufbau (Revision, Anzahl, Autorität[6], Unterautoritäten), AdjustTokenPrivileges,
//! ConvertStringSecurityDescriptorToSecurityDescriptorW.
//!
//! Modell: Ein Windows-Programm läuft als gewöhnlicher Benutzer ohne Administratorrechte (außer
//! sein Manifest oder das Verb „runas“ verlangt sie, D-064) und ohne
//! Erhöhung (UAC). Die Benutzer-SID wird aus der Linux-UID gebildet. Zugriffsrechte (ACLs) setzt
//! nocta-pe nicht durch; Sicherheitsbeschreibungen werden angenommen, aber nicht angewendet
//! (KI-PE-015).

#![allow(non_snake_case)]

mod convert;
mod private;
mod sddl;
pub use convert::exports as more_exports;
pub use private::exports as private_exports;
pub use sddl::exports as sddl_exports;

use super::handles::{self, Object};
use super::kernel32::{Bool, FALSE, TRUE};
use crate::{teb, wow};

const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_NO_TOKEN: u32 = 1008;
const ERROR_NOT_ALL_ASSIGNED: u32 = 1300;
const ERROR_NO_SUCH_PRIVILEGE: u32 = 1313;
const ERROR_INVALID_SID: u32 = 1337;

const SE_GROUP_MANDATORY: u32 = 0x1;
const SE_GROUP_ENABLED_BY_DEFAULT: u32 = 0x2;
const SE_GROUP_ENABLED: u32 = 0x4;
const SE_GROUP_LOGON_ID: u32 = 0xC000_0000;
const SE_GROUP_INTEGRITY: u32 = 0x20;
const SE_GROUP_INTEGRITY_ENABLED: u32 = 0x40;

/// SID als (Autorität, Unterautoritäten)
pub(super) fn sid_bytes(auth: u64, subs: &[u32]) -> Vec<u8> {
    let mut b = vec![1, subs.len() as u8];
    b.extend_from_slice(&auth.to_be_bytes()[2..]);
    for s in subs {
        b.extend_from_slice(&s.to_le_bytes());
    }
    b
}

/// Benutzer-SID: S-1-5-21-a-b-c-RID mit a/b/c aus dem Rechnernamen, RID = 1000 + UID
pub(super) fn user_sid() -> Vec<u8> {
    let host = std::fs::read_to_string("/etc/machine-id").unwrap_or_else(|_| "nocta".into());
    let h = host.bytes().fold(0xCBF2_9CE4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01B3));
    // SAFETY: getuid hat keine Vorbedingungen
    let uid = unsafe { libc::getuid() };
    sid_bytes(5, &[21, h as u32 & 0x7FFF_FFFF, (h >> 32) as u32 & 0x7FFF_FFFF, 0x4E4F_4354 & 0x7FFF_FFFF, 1000 + uid])
}

/// Gesetzt, wenn das Programm erhöht läuft; Kinder erben es wie unter Windows (D-064)
pub const ADMIN_ENV: &str = "NOCTA_PE_ADMIN";

/// Läuft das Programm „als Administrator“? Das betrifft nur, was es über sich selbst erfährt:
/// Laufwerk C: und die Registry gehören dem Benutzer ohnehin ganz, echte Rechte im
/// Linux-System kommen keine dazu.
pub(crate) fn is_admin() -> bool {
    std::env::var_os(ADMIN_ENV).is_some()
}
/// Das Manifest des Programms verlangt Administratorrechte
pub fn become_admin() {
    std::env::set_var(ADMIN_ENV, "1");
}

/// Gruppen des Tokens: Jeder, Benutzer, Interaktiv, Authentifizierte Benutzer, erhöht zusätzlich
/// die Administratoren
fn groups() -> Vec<(Vec<u8>, u32)> {
    let on = SE_GROUP_MANDATORY | SE_GROUP_ENABLED_BY_DEFAULT | SE_GROUP_ENABLED;
    let mut v = vec![
        (sid_bytes(1, &[0]), on),                           // S-1-1-0 Jeder
        (sid_bytes(5, &[32, 545]), on),                     // S-1-5-32-545 Benutzer
        (sid_bytes(5, &[4]), on),                           // S-1-5-4 Interaktiv
        (sid_bytes(5, &[11]), on),                          // S-1-5-11 Authentifizierte Benutzer
        (sid_bytes(5, &[5, 0, 1]), on | SE_GROUP_LOGON_ID), // Anmeldesitzung
    ];
    if is_admin() {
        v.push((sid_bytes(5, &[32, 544]), on)); // S-1-5-32-544 Administratoren
    }
    v
}

unsafe fn sid_len(p: *const u8) -> usize {
    8 + 4 * *p.add(1) as usize
}

// ---- Token ---------------------------------------------------------------------------------

unsafe extern "win64" fn OpenProcessToken(_process: usize, _access: u32, out: *mut u8) -> Bool {
    if out.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    wow::put_ptr(out, handles::insert(Object::Token));
    TRUE
}

thread_local! {
    /// Arbeitet dieser Thread im Namen eines Anrufers? Das ist zwar immer derselbe Benutzer, der Thread hat dann aber ein
    /// eigenes Token, und Dienste fragen danach.
    static IMPERSONATING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
pub(super) fn impersonate(on: bool) {
    IMPERSONATING.set(on);
}
/// Meint `thread` den aufrufenden Thread (Pseudo-Handle oder eigenes Handle)?
fn own_thread(thread: usize) -> bool {
    thread as u32 as i32 == -2 || super::sync::GetThreadId(thread) == super::kernel32::GetCurrentThreadId()
}

/// Ein eigenes Token hat ein Thread nur, solange er im Namen eines anderen arbeitet
unsafe extern "win64" fn OpenThreadToken(thread: usize, _access: u32, _self: Bool, out: *mut u8) -> Bool {
    if !out.is_null() && own_thread(thread) && IMPERSONATING.get() {
        wow::put_ptr(out, handles::insert(Object::Token));
        return TRUE;
    }
    if !out.is_null() {
        wow::put_ptr(out, 0);
    }
    teb::set_last_error(ERROR_NO_TOKEN);
    FALSE
}

pub(super) fn is_token(h: usize) -> bool {
    // Pseudo-Handle GetCurrentProcessToken() = -4
    h as isize == -4 || h as u32 as i32 == -4 || handles::get(h) == Some(Object::Token)
}

/// Inhalt einer Token-Klasse; Zeiger im Ergebnis werden relativ zum Puffer gesetzt
fn token_info(class: u32) -> Option<Vec<u8>> {
    let ps = wow::ptr_size();
    let mut out = Vec::new();
    // Zeigerfelder als Versatz merken, nach dem Kopieren auf echte Adressen umrechnen
    let put_ptr_off = |out: &mut Vec<u8>, off: usize| out.extend_from_slice(&off.to_le_bytes()[..ps]);
    match class {
        1 => {
            // TOKEN_USER: SID_AND_ATTRIBUTES {Sid, Attributes}, dann die SID
            let sid = user_sid();
            let head = 2 * ps.max(4);
            put_ptr_off(&mut out, head);
            out.extend_from_slice(&0u32.to_le_bytes());
            out.resize(head, 0);
            out.extend_from_slice(&sid);
        }
        2 => {
            // TOKEN_GROUPS: GroupCount, Groups[] {Sid, Attributes}, danach die SIDs
            let g = groups();
            let entry = 2 * ps.max(4);
            let head = ps.max(4) + entry * g.len();
            out.extend_from_slice(&(g.len() as u32).to_le_bytes());
            out.resize(ps.max(4), 0);
            let mut at = head;
            for (sid, attr) in &g {
                put_ptr_off(&mut out, at);
                out.extend_from_slice(&attr.to_le_bytes());
                out.resize(out.len().next_multiple_of(ps.max(4)), 0);
                at += sid.len();
            }
            for (sid, _) in &g {
                out.extend_from_slice(sid);
            }
        }
        12 => out.extend_from_slice(&1u32.to_le_bytes()), // TokenSessionId, wie ProcessIdToSessionId
        // TokenElevationType: 1 Default (keine UAC), 2 Full
        18 => out.extend_from_slice(&(1 + is_admin() as u32).to_le_bytes()),
        20 => out.extend_from_slice(&(is_admin() as u32).to_le_bytes()), // TokenElevation
        25 => {
            // TokenIntegrityLevel: TOKEN_MANDATORY_LABEL {SID_AND_ATTRIBUTES}, S-1-16-8192 (mittel) oder 12288 (hoch)
            let sid = sid_bytes(16, &[if is_admin() { 0x3000 } else { 0x2000 }]);
            let head = 2 * ps.max(4);
            put_ptr_off(&mut out, head);
            out.extend_from_slice(&(SE_GROUP_INTEGRITY | SE_GROUP_INTEGRITY_ENABLED).to_le_bytes());
            out.resize(head, 0);
            out.extend_from_slice(&sid);
        }
        29 => out.extend_from_slice(&0u32.to_le_bytes()), // TokenIsAppContainer: Sandkasten für Store-Apps gibt es nicht
        _ => return None,
    }
    Some(out)
}

/// Positionen der Zeigerfelder in `token_info` (für das Umrechnen auf Adressen)
fn pointer_fields(class: u32, count: usize) -> Vec<usize> {
    let ps = wow::ptr_size().max(4);
    match class {
        1 | 25 => vec![0],
        2 => (0..count).map(|i| ps + 2 * ps * i).collect(),
        _ => vec![],
    }
}

unsafe extern "win64" fn GetTokenInformation(h: usize, class: u32, buf: *mut u8, len: u32, ret: *mut u32) -> Bool {
    if !is_token(h) {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    }
    let Some(data) = token_info(class) else {
        eprintln!("nocta-pe: GetTokenInformation-Klasse {class} wird nicht unterstützt");
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    };
    if !ret.is_null() {
        *ret = data.len() as u32;
    }
    if buf.is_null() || (len as usize) < data.len() {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return FALSE;
    }
    std::ptr::copy_nonoverlapping(data.as_ptr(), buf, data.len());
    let count = if class == 2 { groups().len() } else { 1 };
    for off in pointer_fields(class, count) {
        let rel = wow::get_ptr(buf.add(off));
        wow::put_ptr(buf.add(off), buf as usize + rel);
    }
    TRUE
}

// ---- Rechte (Privilegien) --------------------------------------------------------------------

/// LUIDs der Rechte (Werte wie unter Windows: SE_*_PRIVILEGE)
fn privilege_luid(name: &str) -> Option<u32> {
    const P: [&str; 35] = [
        "",
        "",
        "SeCreateTokenPrivilege",
        "SeAssignPrimaryTokenPrivilege",
        "SeLockMemoryPrivilege",
        "SeIncreaseQuotaPrivilege",
        "SeMachineAccountPrivilege",
        "SeTcbPrivilege",
        "SeSecurityPrivilege",
        "SeTakeOwnershipPrivilege",
        "SeLoadDriverPrivilege",
        "SeSystemProfilePrivilege",
        "SeSystemtimePrivilege",
        "SeProfileSingleProcessPrivilege",
        "SeIncreaseBasePriorityPrivilege",
        "SeCreatePagefilePrivilege",
        "SeCreatePermanentPrivilege",
        "SeBackupPrivilege",
        "SeRestorePrivilege",
        "SeShutdownPrivilege",
        "SeDebugPrivilege",
        "SeAuditPrivilege",
        "SeSystemEnvironmentPrivilege",
        "SeChangeNotifyPrivilege",
        "SeRemoteShutdownPrivilege",
        "SeUndockPrivilege",
        "SeSyncAgentPrivilege",
        "SeEnableDelegationPrivilege",
        "SeManageVolumePrivilege",
        "SeImpersonatePrivilege",
        "SeCreateGlobalPrivilege",
        "SeTrustedCredManAccessPrivilege",
        "SeRelabelPrivilege",
        "SeIncreaseWorkingSetPrivilege",
        "SeTimeZonePrivilege",
    ];
    P.iter().position(|p| !p.is_empty() && p.eq_ignore_ascii_case(name)).map(|i| i as u32)
}

unsafe extern "win64" fn LookupPrivilegeValueW(_system: *const u16, name: *const u16, luid: *mut u32) -> Bool {
    let Some(n) = super::fs::str_w(name) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    };
    let Some(v) = privilege_luid(&n) else {
        teb::set_last_error(ERROR_NO_SUCH_PRIVILEGE);
        return FALSE;
    };
    *luid = v;
    *luid.add(1) = 0;
    TRUE
}
unsafe extern "win64" fn LookupPrivilegeValueA(_system: *const u8, name: *const u8, luid: *mut u32) -> Bool {
    let w: Vec<u16> = super::fs::str_a(name).unwrap_or_default().encode_utf16().chain([0]).collect();
    LookupPrivilegeValueW(std::ptr::null(), w.as_ptr(), luid)
}

/// Ein gewöhnlicher Benutzer besitzt nur SeChangeNotifyPrivilege (immer aktiv). Für alle anderen
/// meldet Windows Erfolg mit ERROR_NOT_ALL_ASSIGNED – genau das geschieht hier.
unsafe extern "win64" fn AdjustTokenPrivileges(
    h: usize,
    _disable: Bool,
    state: *const u8,
    _len: u32,
    prev: *mut u8,
    ret: *mut u32,
) -> Bool {
    if !is_token(h) {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    }
    if !prev.is_null() {
        std::ptr::write_unaligned(prev as *mut u32, 0); // PrivilegeCount 0
    }
    if !ret.is_null() {
        *ret = 4;
    }
    let mut all = true;
    if !state.is_null() {
        let n = std::ptr::read_unaligned(state as *const u32) as usize;
        for i in 0..n {
            // LUID_AND_ATTRIBUTES {LUID (8 Byte, 4-Byte-ausgerichtet), Attributes}
            let luid = std::ptr::read_unaligned(state.add(4 + 12 * i) as *const u32);
            all &= luid == 23; // SeChangeNotifyPrivilege
        }
    }
    teb::set_last_error(if all { 0 } else { ERROR_NOT_ALL_ASSIGNED });
    TRUE
}

// ---- SIDs ----------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn AllocateAndInitializeSid(
    auth: *const u8,
    count: u8,
    s0: u32,
    s1: u32,
    s2: u32,
    s3: u32,
    s4: u32,
    s5: u32,
    s6: u32,
    s7: u32,
    out: *mut u8,
) -> Bool {
    if auth.is_null() || out.is_null() || count == 0 || count > 8 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let subs = [s0, s1, s2, s3, s4, s5, s6, s7];
    let mut b = vec![1, count];
    b.extend_from_slice(std::slice::from_raw_parts(auth, 6));
    for s in &subs[..count as usize] {
        b.extend_from_slice(&s.to_le_bytes());
    }
    let p = super::heap::malloc(b.len());
    std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
    wow::put_ptr(out, p as usize);
    TRUE
}

unsafe extern "win64" fn FreeSid(p: *mut u8) -> usize {
    super::heap::free(p);
    0
}

pub(super) unsafe fn valid_sid(p: *const u8) -> bool {
    !p.is_null() && *p == 1 && *p.add(1) <= 15
}

unsafe extern "win64" fn IsValidSid(p: *const u8) -> Bool {
    if valid_sid(p) {
        TRUE
    } else {
        FALSE
    }
}
unsafe extern "win64" fn GetLengthSid(p: *const u8) -> u32 {
    if valid_sid(p) {
        sid_len(p) as u32
    } else {
        0
    }
}

unsafe extern "win64" fn CopySid(n: u32, to: *mut u8, from: *const u8) -> Bool {
    if !valid_sid(from) {
        teb::set_last_error(ERROR_INVALID_SID);
        return FALSE;
    }
    let len = sid_len(from);
    if (n as usize) < len {
        teb::set_last_error(122); // ERROR_INSUFFICIENT_BUFFER
        return FALSE;
    }
    std::ptr::copy_nonoverlapping(from, to, len);
    TRUE
}
// Zeiger in die SID: Kennung der Autorität @2, Anzahl der Unterautoritäten @1, diese ab @8
extern "win64" fn GetSidIdentifierAuthority(p: usize) -> usize {
    p + 2
}
extern "win64" fn GetSidSubAuthorityCount(p: usize) -> usize {
    p + 1
}
extern "win64" fn GetSidSubAuthority(p: usize, i: u32) -> usize {
    p + 8 + 4 * i as usize
}
extern "win64" fn LsaNtStatusToWinError(status: u32) -> u32 {
    super::aio::win32_of(status)
}

unsafe extern "win64" fn EqualSid(a: *const u8, b: *const u8) -> Bool {
    if !valid_sid(a) || !valid_sid(b) {
        teb::set_last_error(ERROR_INVALID_SID);
        return FALSE;
    }
    let (la, lb) = (sid_len(a), sid_len(b));
    teb::set_last_error(0);
    if la == lb && std::slice::from_raw_parts(a, la) == std::slice::from_raw_parts(b, lb) {
        TRUE
    } else {
        FALSE
    }
}

/// SID des angemeldeten Benutzers als Text („S-1-5-21-…“)
pub(super) fn user_sid_text() -> String {
    // SAFETY: eigene, vollständige SID
    unsafe { sid_string(user_sid().as_ptr()) }
}

unsafe fn sid_string(p: *const u8) -> String {
    let n = *p.add(1) as usize;
    let mut auth = [0u8; 8];
    auth[2..].copy_from_slice(std::slice::from_raw_parts(p.add(2), 6));
    let a = u64::from_be_bytes(auth);
    let mut s = if a >= 1 << 32 { format!("S-1-0x{a:012X}") } else { format!("S-1-{a}") };
    for i in 0..n {
        s += &format!("-{}", std::ptr::read_unaligned(p.add(8 + 4 * i) as *const u32));
    }
    s
}

unsafe extern "win64" fn ConvertSidToStringSidW(p: *const u8, out: *mut u8) -> Bool {
    if !valid_sid(p) || out.is_null() {
        teb::set_last_error(ERROR_INVALID_SID);
        return FALSE;
    }
    let w: Vec<u16> = sid_string(p).encode_utf16().chain([0]).collect();
    let b = super::heap::malloc(w.len() * 2) as *mut u16;
    std::ptr::copy_nonoverlapping(w.as_ptr(), b, w.len());
    wow::put_ptr(out, b as usize);
    TRUE
}
unsafe extern "win64" fn ConvertSidToStringSidA(p: *const u8, out: *mut u8) -> Bool {
    if !valid_sid(p) || out.is_null() {
        teb::set_last_error(ERROR_INVALID_SID);
        return FALSE;
    }
    let s = sid_string(p);
    let b = super::heap::malloc(s.len() + 1);
    std::ptr::copy_nonoverlapping(s.as_ptr(), b, s.len());
    *b.add(s.len()) = 0;
    wow::put_ptr(out, b as usize);
    TRUE
}

/// Kurzformen bekannter SIDs aus der Dokumentation „SID Strings“
const SHORT_SIDS: [(&str, u64, &[u32]); 47] = [
    ("WD", 1, &[0]),
    ("CO", 3, &[0]),
    ("CG", 3, &[1]),
    ("OW", 3, &[4]),
    ("NU", 5, &[2]),
    ("IU", 5, &[4]),
    ("SU", 5, &[6]),
    ("AN", 5, &[7]),
    ("ED", 5, &[9]),
    ("PS", 5, &[10]),
    ("AU", 5, &[11]),
    ("RC", 5, &[12]),
    ("SY", 5, &[18]),
    ("LS", 5, &[19]),
    ("NS", 5, &[20]),
    ("WR", 5, &[33]),
    ("BA", 5, &[32, 544]),
    ("BU", 5, &[32, 545]),
    ("BG", 5, &[32, 546]),
    ("PU", 5, &[32, 547]),
    ("AO", 5, &[32, 548]),
    ("SO", 5, &[32, 549]),
    ("PO", 5, &[32, 550]),
    ("BO", 5, &[32, 551]),
    ("RE", 5, &[32, 552]),
    ("RS", 5, &[32, 553]),
    ("RU", 5, &[32, 554]),
    ("RD", 5, &[32, 555]),
    ("NO", 5, &[32, 556]),
    ("MU", 5, &[32, 558]),
    ("LU", 5, &[32, 559]),
    ("IS", 5, &[32, 568]),
    ("CY", 5, &[32, 569]),
    ("ER", 5, &[32, 573]),
    ("CD", 5, &[32, 574]),
    ("RA", 5, &[32, 575]),
    ("ES", 5, &[32, 576]),
    ("HA", 5, &[32, 578]),
    ("AA", 5, &[32, 579]),
    ("UD", 5, &[84, 0, 0, 0, 0, 0]),
    ("AC", 15, &[2, 1]),
    ("LW", 16, &[4096]),
    ("ME", 16, &[8192]),
    ("MP", 16, &[8448]),
    ("HI", 16, &[12288]),
    ("SI", 16, &[16384]),
    ("SS", 18, &[2]),
];

/// „S-1-5-32-544“ oder eine der Kurzformen aus der SDDL-Dokumentation („BA“)
fn parse_sid(s: &str) -> Option<Vec<u8>> {
    if let Some((_, auth, subs)) = SHORT_SIDS.iter().find(|(k, ..)| k.eq_ignore_ascii_case(s)) {
        return Some(sid_bytes(*auth, subs));
    }
    // Konten des Rechners selbst; die der Domäne gibt es ohne Domäne nicht
    if let Some(rid) = [("LA", 500u32), ("LG", 501)].iter().find(|(k, _)| k.eq_ignore_ascii_case(s)).map(|k| k.1) {
        let mut sid = user_sid();
        let n = sid.len();
        sid[n - 4..].copy_from_slice(&rid.to_le_bytes());
        return Some(sid);
    }
    let mut parts = s.strip_prefix("S-1-").or_else(|| s.strip_prefix("s-1-"))?.split('-');
    let a = parts.next()?;
    let auth = match a.strip_prefix("0x") {
        Some(h) => u64::from_str_radix(h, 16).ok()?,
        None => a.parse().ok()?,
    };
    let subs: Vec<u32> = parts.map(|p| p.parse().ok()).collect::<Option<_>>()?;
    (auth < 1 << 48 && subs.len() <= 15).then(|| sid_bytes(auth, &subs))
}

unsafe fn string_to_sid(s: Option<String>, out: *mut u8) -> Bool {
    let Some(s) = s.filter(|_| !out.is_null()) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    };
    let Some(sid) = parse_sid(&s) else {
        teb::set_last_error(ERROR_INVALID_SID);
        return FALSE;
    };
    // Der Aufrufer gibt den Speicher mit LocalFree zurück
    let b = super::heap::malloc(sid.len());
    std::ptr::copy_nonoverlapping(sid.as_ptr(), b, sid.len());
    wow::put_ptr(out, b as usize);
    // Installer prüfen hier nur den letzten Fehler, nicht das Ergebnis (WiX: ExitOnLastError)
    teb::set_last_error(0);
    TRUE
}
unsafe extern "win64" fn ConvertStringSidToSidW(s: *const u16, out: *mut u8) -> Bool {
    string_to_sid(super::fs::str_w(s), out)
}
unsafe extern "win64" fn ConvertStringSidToSidA(s: *const u8, out: *mut u8) -> Bool {
    string_to_sid(super::fs::str_a(s), out)
}

/// SID zu einer Nummer aus WELL_KNOWN_SID_TYPE. SIDs einer Domäne fehlen, Nocta ist in keiner.
fn well_known_sid(kind: u32) -> Option<Vec<u8>> {
    let (auth, subs): (u64, &[u32]) = match kind {
        0 => (0, &[0]),
        1 => (1, &[0]),
        2 => (2, &[0]),
        3..=6 => (3, &[kind - 3]),
        7 => (5, &[]),
        8..=11 => (5, &[kind - 7]),
        12..=20 => (5, &[kind - 6]),
        22..=24 => (5, &[kind - 4]),
        25 => (5, &[32]),
        26..=34 => (5, &[32, kind + 518]),
        35..=37 => (5, &[32, kind + 519]),
        51 => (5, &[64, 10]),
        52 => (5, &[64, 21]),
        53 => (5, &[64, 14]),
        54 => (5, &[15]),
        55 => (5, &[1000]),
        56..=61 => (5, &[32, kind + 501]),
        62 => (5, &[32, 568]),
        63 => (5, &[17]),
        64 => (5, &[32, 569]),
        65..=69 => (16, &[(kind - 65) * 4096]),
        70 => (5, &[33]),
        71 => (3, &[4]),
        76 => (5, &[32, 573]),
        79 => (16, &[8448]),
        84 => (15, &[2, 1]),
        _ => return None,
    };
    Some(sid_bytes(auth, subs))
}

unsafe extern "win64" fn CreateWellKnownSid(kind: u32, _domain: *const u8, sid: *mut u8, cb: *mut u32) -> Bool {
    let Some(bytes) = well_known_sid(kind).filter(|_| !cb.is_null()) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    };
    let room = std::mem::replace(&mut *cb, bytes.len() as u32) as usize;
    if sid.is_null() || room < bytes.len() {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return FALSE;
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), sid, bytes.len());
    TRUE
}
unsafe extern "win64" fn IsWellKnownSid(sid: *const u8, kind: u32) -> Bool {
    let same = valid_sid(sid) && well_known_sid(kind).is_some_and(|w| w == std::slice::from_raw_parts(sid, sid_len(sid)));
    Bool::from(same)
}

const ERROR_NONE_MAPPED: u32 = 1332;

/// Bekanntes Konto: SID, Name, Domäne, SID_NAME_USE. Windows liefert die Namen in der Sprache des Systems.
type Account = (Vec<u8>, String, String, u32);
fn accounts() -> Vec<Account> {
    let german = super::sysinfo::lang_id() & 0x3FF == 7;
    let pick = |de: &str, en: &str| if german { de.to_string() } else { en.to_string() };
    let (alias, group) = (4, 5); // SidTypeAlias, SidTypeWellKnownGroup
    let builtin = pick("VORDEFINIERT", "BUILTIN");
    let nt = pick("NT-AUTORITÄT", "NT AUTHORITY");
    let host = super::sysinfo::windows_env("COMPUTERNAME").unwrap_or_default();
    vec![
        (user_sid(), super::sysinfo::user_name(), host, 1),
        (sid_bytes(1, &[0]), pick("Jeder", "Everyone"), String::new(), group),
        (sid_bytes(3, &[0]), pick("ERSTELLER-BESITZER", "CREATOR OWNER"), String::new(), group),
        (sid_bytes(5, &[4]), pick("INTERAKTIV", "INTERACTIVE"), nt.clone(), group),
        (sid_bytes(5, &[11]), pick("Authentifizierte Benutzer", "Authenticated Users"), nt.clone(), group),
        (sid_bytes(5, &[18]), "SYSTEM".into(), nt.clone(), group),
        (sid_bytes(5, &[19]), pick("LOKALER DIENST", "LOCAL SERVICE"), nt.clone(), group),
        (sid_bytes(5, &[20]), pick("NETZWERKDIENST", "NETWORK SERVICE"), nt, group),
        (sid_bytes(5, &[32, 544]), pick("Administratoren", "Administrators"), builtin.clone(), alias),
        (sid_bytes(5, &[32, 545]), pick("Benutzer", "Users"), builtin.clone(), alias),
        (sid_bytes(5, &[32, 546]), pick("Gäste", "Guests"), builtin, alias),
    ]
}

/// Text samt Nullzeichen in den Puffer; zu klein: benötigte Länge mit Nullzeichen und `false`
unsafe fn put_text(s: &str, buf: usize, cch: *mut u32, wide: bool) -> bool {
    let w: Vec<u16> = s.encode_utf16().collect();
    let n = if wide { w.len() } else { s.len() };
    if (*cch as usize) < n + 1 || buf == 0 {
        *cch = n as u32 + 1;
        return false;
    }
    if wide {
        std::ptr::copy_nonoverlapping(w.as_ptr(), buf as *mut u16, n);
        *(buf as *mut u16).add(n) = 0;
    } else {
        std::ptr::copy_nonoverlapping(s.as_ptr(), buf as *mut u8, n);
        *(buf as *mut u8).add(n) = 0;
    }
    *cch = n as u32;
    true
}

unsafe fn lookup_sid(sid: *const u8, name: usize, cn: *mut u32, dom: usize, cd: *mut u32, kind: *mut u32, wide: bool) -> Bool {
    if !valid_sid(sid) || cn.is_null() || cd.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let want = std::slice::from_raw_parts(sid, sid_len(sid));
    let Some((_, n, d, k)) = accounts().into_iter().find(|a| a.0 == want) else {
        teb::set_last_error(ERROR_NONE_MAPPED);
        return FALSE;
    };
    // Beide Längen melden, auch wenn schon der erste Puffer zu klein ist
    let ok = put_text(&n, name, cn, wide) & put_text(&d, dom, cd, wide);
    if !ok {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return FALSE;
    }
    if !kind.is_null() {
        *kind = k;
    }
    teb::set_last_error(0);
    TRUE
}
unsafe extern "win64" fn LookupAccountSidW(
    _system: *const u16,
    sid: *const u8,
    name: usize,
    cn: *mut u32,
    dom: usize,
    cd: *mut u32,
    kind: *mut u32,
) -> Bool {
    lookup_sid(sid, name, cn, dom, cd, kind, true)
}
unsafe extern "win64" fn LookupAccountSidA(
    _system: *const u8,
    sid: *const u8,
    name: usize,
    cn: *mut u32,
    dom: usize,
    cd: *mut u32,
    kind: *mut u32,
) -> Bool {
    lookup_sid(sid, name, cn, dom, cd, kind, false)
}

/// SID zu einem Kontonamen, auch mit vorangestellter Domäne
pub(super) fn account_sid(account: &str) -> Option<Vec<u8>> {
    let name = account.rsplit('\\').next().unwrap_or("").to_lowercase();
    accounts().into_iter().find(|a| a.1.to_lowercase() == name).map(|a| a.0)
}
unsafe fn lookup_name(account: Option<String>, sid: *mut u8, cs: *mut u32, dom: usize, cd: *mut u32, kind: *mut u32, wide: bool) -> Bool {
    let Some(account) = account.filter(|_| !cs.is_null() && !cd.is_null()) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    };
    let name = account.rsplit('\\').next().unwrap_or("").to_lowercase();
    let Some((bytes, _, d, k)) = accounts().into_iter().find(|a| a.1.to_lowercase() == name) else {
        teb::set_last_error(ERROR_NONE_MAPPED);
        return FALSE;
    };
    let fits = *cs as usize >= bytes.len() && !sid.is_null();
    *cs = bytes.len() as u32;
    if !(put_text(&d, dom, cd, wide) & fits) {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return FALSE;
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), sid, bytes.len());
    if !kind.is_null() {
        *kind = k;
    }
    teb::set_last_error(0);
    TRUE
}
unsafe extern "win64" fn LookupAccountNameW(
    _system: *const u16,
    account: *const u16,
    sid: *mut u8,
    cs: *mut u32,
    dom: usize,
    cd: *mut u32,
    kind: *mut u32,
) -> Bool {
    lookup_name(super::fs::str_w(account), sid, cs, dom, cd, kind, true)
}
unsafe extern "win64" fn LookupAccountNameA(
    _system: *const u8,
    account: *const u8,
    sid: *mut u8,
    cs: *mut u32,
    dom: usize,
    cd: *mut u32,
    kind: *mut u32,
) -> Bool {
    lookup_name(super::fs::str_a(account), sid, cs, dom, cd, kind, false)
}

/// CheckTokenMembership: Token NULL = Token des Threads/Prozesses
unsafe extern "win64" fn CheckTokenMembership(h: usize, sid: *const u8, out: *mut Bool) -> Bool {
    if (h != 0 && !is_token(h)) || out.is_null() || !valid_sid(sid) {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let s = std::slice::from_raw_parts(sid, sid_len(sid));
    let member = user_sid() == s || groups().iter().any(|(g, a)| g == s && a & SE_GROUP_ENABLED != 0);
    *out = if member { TRUE } else { FALSE };
    TRUE
}

// ---- Sicherheitsbeschreibungen und ACLs (nur Datenstrukturen) --------------------------------
//
// nocta-pe setzt keine Windows-Zugriffsrechte durch; Programme bauen diese Strukturen aber für
// CreateMutex/CreateFile & Co. auf. Absolute SECURITY_DESCRIPTOR: Revision, Sbz1, Control, dann
// Owner, Group, Sacl, Dacl als Zeiger in Programmbreite.

const SE_OWNER_DEFAULTED: u16 = 1;
const SE_GROUP_DEFAULTED: u16 = 2;
const SE_DACL_PRESENT: u16 = 4;
const SE_DACL_DEFAULTED: u16 = 8;
const SE_SACL_PRESENT: u16 = 0x10;
const SE_SACL_DEFAULTED: u16 = 0x20;
const SE_SELF_RELATIVE: u16 = 0x8000;
const ERROR_INVALID_SECURITY_DESCR: u32 = 1338;

/// Versatz des n-ten Zeigers (0 Owner, 1 Group, 2 Sacl, 3 Dacl)
fn sd_slot(n: usize) -> usize {
    let ps = wow::ptr_size();
    ps.max(4) + n * ps
}
unsafe fn sd_ok(sd: *mut u8) -> bool {
    if sd.is_null() || *sd != 1 {
        teb::set_last_error(ERROR_INVALID_SECURITY_DESCR);
        return false;
    }
    true
}
unsafe fn sd_control(sd: *mut u8) -> u16 {
    std::ptr::read_unaligned(sd.add(2) as *const u16)
}
unsafe fn sd_set_control(sd: *mut u8, mask: u16, v: u16) {
    let c = (sd_control(sd) & !mask) | (v & mask);
    std::ptr::write_unaligned(sd.add(2) as *mut u16, c);
}

unsafe extern "win64" fn InitializeSecurityDescriptor(sd: *mut u8, rev: u32) -> Bool {
    if sd.is_null() || rev != 1 {
        teb::set_last_error(1305); // ERROR_UNKNOWN_REVISION
        return FALSE;
    }
    std::ptr::write_bytes(sd, 0, sd_slot(4));
    *sd = 1;
    TRUE
}
unsafe extern "win64" fn IsValidSecurityDescriptor(sd: *mut u8) -> Bool {
    if !sd.is_null() && *sd == 1 {
        TRUE
    } else {
        teb::set_last_error(ERROR_INVALID_SECURITY_DESCR);
        FALSE
    }
}
unsafe extern "win64" fn GetSecurityDescriptorLength(sd: *mut u8) -> u32 {
    if sd.is_null() {
        return 0;
    }
    if sd_control(sd) & SE_SELF_RELATIVE != 0 {
        // Kopf plus das am weitesten hinten liegende Teil (SIDs: 8 + 4·n, ACLs: AclSize)
        let mut end = 20usize;
        for slot in 0..4 {
            let p = rel_part(sd, slot);
            if p != 0 {
                let len = if slot < 2 { sid_len(p as *const u8) } else { std::ptr::read_unaligned((p + 2) as *const u16) as usize };
                end = end.max(p - sd as usize + len);
            }
        }
        return end as u32;
    }
    sd_slot(4) as u32
}
/// Teil einer selbstbezogenen Beschreibung (0 Besitzer, 1 Gruppe, 2 SACL, 3 DACL) oder 0
unsafe fn rel_part(sd: *mut u8, slot: usize) -> usize {
    let off = std::ptr::read_unaligned(sd.add(4 + 4 * slot) as *const u32);
    if off == 0 {
        0
    } else {
        sd as usize + off as usize
    }
}
/// Teil einer Sicherheitsbeschreibung beliebiger Bauart (0 Besitzer, 1 Gruppe, 2 SACL, 3 DACL) oder 0
pub(super) unsafe fn descriptor_part(sd: *mut u8, slot: usize) -> usize {
    match sd_control(sd) & SE_SELF_RELATIVE {
        0 => wow::get_ptr(sd.add(sd_slot(slot))),
        _ => rel_part(sd, slot),
    }
}
unsafe fn absolute(sd: *mut u8) -> bool {
    if !sd_ok(sd) {
        return false;
    }
    if sd_control(sd) & SE_SELF_RELATIVE != 0 {
        teb::set_last_error(1340); // ERROR_INVALID_SECURITY_DESCR (selbstbezogen)
        return false;
    }
    true
}
unsafe fn set_acl(sd: *mut u8, slot: usize, present_bit: u16, default_bit: u16, present: Bool, acl: usize, defaulted: Bool) -> Bool {
    if !absolute(sd) {
        return FALSE;
    }
    let (p, a) = if present != 0 { (present_bit, acl) } else { (0, 0) };
    sd_set_control(sd, present_bit | default_bit, p | if defaulted != 0 { default_bit } else { 0 });
    wow::put_ptr(sd.add(sd_slot(slot)), a);
    TRUE
}
unsafe extern "win64" fn SetSecurityDescriptorDacl(sd: *mut u8, present: Bool, acl: usize, defaulted: Bool) -> Bool {
    set_acl(sd, 3, SE_DACL_PRESENT, SE_DACL_DEFAULTED, present, acl, defaulted)
}
unsafe extern "win64" fn SetSecurityDescriptorSacl(sd: *mut u8, present: Bool, acl: usize, defaulted: Bool) -> Bool {
    set_acl(sd, 2, SE_SACL_PRESENT, SE_SACL_DEFAULTED, present, acl, defaulted)
}
unsafe fn get_acl(
    sd: *mut u8,
    slot: usize,
    present_bit: u16,
    default_bit: u16,
    present: *mut Bool,
    acl: *mut u8,
    defaulted: *mut Bool,
) -> Bool {
    if !sd_ok(sd) || present.is_null() {
        return FALSE;
    }
    let c = sd_control(sd);
    *present = (c & present_bit != 0) as Bool;
    let a = if c & SE_SELF_RELATIVE != 0 { rel_part(sd, slot) } else { wow::get_ptr(sd.add(sd_slot(slot))) };
    if !acl.is_null() {
        wow::put_ptr(acl, a);
    }
    if !defaulted.is_null() {
        *defaulted = (c & default_bit != 0) as Bool;
    }
    TRUE
}
unsafe extern "win64" fn GetSecurityDescriptorDacl(sd: *mut u8, present: *mut Bool, acl: *mut u8, defaulted: *mut Bool) -> Bool {
    get_acl(sd, 3, SE_DACL_PRESENT, SE_DACL_DEFAULTED, present, acl, defaulted)
}
unsafe extern "win64" fn GetSecurityDescriptorSacl(sd: *mut u8, present: *mut Bool, acl: *mut u8, defaulted: *mut Bool) -> Bool {
    get_acl(sd, 2, SE_SACL_PRESENT, SE_SACL_DEFAULTED, present, acl, defaulted)
}
unsafe fn set_sid(sd: *mut u8, slot: usize, bit: u16, sid: usize, defaulted: Bool) -> Bool {
    if !absolute(sd) {
        return FALSE;
    }
    sd_set_control(sd, bit, if defaulted != 0 { bit } else { 0 });
    wow::put_ptr(sd.add(sd_slot(slot)), sid);
    TRUE
}
unsafe extern "win64" fn SetSecurityDescriptorOwner(sd: *mut u8, sid: usize, defaulted: Bool) -> Bool {
    set_sid(sd, 0, SE_OWNER_DEFAULTED, sid, defaulted)
}
unsafe extern "win64" fn SetSecurityDescriptorGroup(sd: *mut u8, sid: usize, defaulted: Bool) -> Bool {
    set_sid(sd, 1, SE_GROUP_DEFAULTED, sid, defaulted)
}
unsafe fn get_sid(sd: *mut u8, slot: usize, bit: u16, sid: *mut u8, defaulted: *mut Bool) -> Bool {
    if !sd_ok(sd) || sid.is_null() {
        return FALSE;
    }
    let c = sd_control(sd);
    wow::put_ptr(sid, if c & SE_SELF_RELATIVE != 0 { rel_part(sd, slot) } else { wow::get_ptr(sd.add(sd_slot(slot))) });
    if !defaulted.is_null() {
        *defaulted = (c & bit != 0) as Bool;
    }
    TRUE
}
unsafe extern "win64" fn GetSecurityDescriptorOwner(sd: *mut u8, sid: *mut u8, defaulted: *mut Bool) -> Bool {
    get_sid(sd, 0, SE_OWNER_DEFAULTED, sid, defaulted)
}
unsafe extern "win64" fn GetSecurityDescriptorGroup(sd: *mut u8, sid: *mut u8, defaulted: *mut Bool) -> Bool {
    get_sid(sd, 1, SE_GROUP_DEFAULTED, sid, defaulted)
}
unsafe extern "win64" fn GetSecurityDescriptorControl(sd: *mut u8, control: *mut u16, rev: *mut u32) -> Bool {
    if !sd_ok(sd) || control.is_null() || rev.is_null() {
        return FALSE;
    }
    *control = sd_control(sd);
    *rev = 1;
    TRUE
}

// ACL: AclRevision, Sbz1, AclSize (u16), AceCount (u16), Sbz2 (u16), danach die ACEs.
// ACE_HEADER: AceType, AceFlags, AceSize (u16); ACCESS_*_ACE: Header, Mask (u32), SID.

unsafe extern "win64" fn InitializeAcl(acl: *mut u8, size: u32, rev: u32) -> Bool {
    if acl.is_null() || !(8..=0xFFFF).contains(&size) || !(2..=4).contains(&rev) {
        teb::set_last_error(if size < 8 { ERROR_INSUFFICIENT_BUFFER } else { ERROR_INVALID_PARAMETER });
        return FALSE;
    }
    std::ptr::write_bytes(acl, 0, 8);
    *acl = rev as u8;
    std::ptr::write_unaligned(acl.add(2) as *mut u16, (size & !3) as u16);
    TRUE
}
/// AclRevisionInformation (1) und AclSizeInformation (2: Anzahl, belegt, frei)
unsafe extern "win64" fn GetAclInformation(acl: *const u8, out: *mut u32, len: u32, class: i32) -> Bool {
    if acl.is_null() || out.is_null() || !matches!(class, 1 | 2) {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    if len < if class == 1 { 4 } else { 12 } {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return FALSE;
    }
    if class == 1 {
        out.write_unaligned(*acl as u32);
        return TRUE;
    }
    let word = |i: usize| (acl.add(i) as *const u16).read_unaligned() as usize;
    let (size, count) = (word(2), word(4));
    let mut used = 8;
    for _ in 0..count {
        if used + 4 > size {
            break;
        }
        used += word(used + 2); // AceSize
    }
    out.write_unaligned(count as u32);
    out.add(1).write_unaligned(used as u32);
    out.add(2).write_unaligned(size.saturating_sub(used) as u32);
    TRUE
}
/// Nur die Bits zur Vererbung (SE_DACL_AUTO_INHERIT_REQ … SE_SACL_PROTECTED) lassen sich so setzen
unsafe extern "win64" fn SetSecurityDescriptorControl(sd: *mut u8, mask: u16, bits: u16) -> Bool {
    if sd.is_null() || mask & !0x3F00 != 0 || bits & !mask != 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let c = sd.add(2) as *mut u16;
    c.write_unaligned(c.read_unaligned() & !mask | bits);
    TRUE
}
unsafe extern "win64" fn IsValidAcl(acl: *mut u8) -> Bool {
    (!acl.is_null() && (2..=4).contains(&*acl) && std::ptr::read_unaligned(acl.add(2) as *const u16) >= 8) as Bool
}
/// Hängt einen ACE an (Typ 0 = erlaubt, 1 = verweigert) – Windows erwartet, dass Programme
/// verweigernde ACEs zuerst eintragen; die Reihenfolge bleibt wie aufgerufen.
unsafe fn add_ace(acl: *mut u8, rev: u32, kind: u8, flags: u8, mask: u32, sid: *const u8) -> Bool {
    if acl.is_null() || !valid_sid(sid) || IsValidAcl(acl) == FALSE {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let _ = rev;
    let total = std::ptr::read_unaligned(acl.add(2) as *const u16) as usize;
    let count = std::ptr::read_unaligned(acl.add(4) as *const u16) as usize;
    // Ende der vorhandenen ACEs suchen
    let mut off = 8;
    for _ in 0..count {
        let sz = std::ptr::read_unaligned(acl.add(off + 2) as *const u16) as usize;
        if sz < 4 || off + sz > total {
            teb::set_last_error(1336); // ERROR_INVALID_ACL
            return FALSE;
        }
        off += sz;
    }
    let sl = sid_len(sid);
    let ace = (8 + sl).next_multiple_of(4);
    if off + ace > total {
        teb::set_last_error(1344); // ERROR_ALLOTTED_SPACE_EXCEEDED
        return FALSE;
    }
    let p = acl.add(off);
    std::ptr::write_bytes(p, 0, ace);
    *p = kind;
    *p.add(1) = flags;
    std::ptr::write_unaligned(p.add(2) as *mut u16, ace as u16);
    std::ptr::write_unaligned(p.add(4) as *mut u32, mask);
    std::ptr::copy_nonoverlapping(sid, p.add(8), sl);
    std::ptr::write_unaligned(acl.add(4) as *mut u16, (count + 1) as u16);
    TRUE
}
unsafe extern "win64" fn AddAccessAllowedAce(acl: *mut u8, rev: u32, mask: u32, sid: *const u8) -> Bool {
    add_ace(acl, rev, 0, 0, mask, sid)
}
unsafe extern "win64" fn AddAccessAllowedAceEx(acl: *mut u8, rev: u32, flags: u32, mask: u32, sid: *const u8) -> Bool {
    add_ace(acl, rev, 0, flags as u8, mask, sid)
}
unsafe extern "win64" fn AddAccessDeniedAce(acl: *mut u8, rev: u32, mask: u32, sid: *const u8) -> Bool {
    add_ace(acl, rev, 1, 0, mask, sid)
}
unsafe extern "win64" fn AddAccessDeniedAceEx(acl: *mut u8, rev: u32, flags: u32, mask: u32, sid: *const u8) -> Bool {
    add_ace(acl, rev, 1, flags as u8, mask, sid)
}

/// Benutzername (wie für C:\Users\<Name>), Puffergröße in Zeichen inklusive Nullzeichen
unsafe extern "win64" fn GetUserNameW(buf: *mut u16, size: *mut u32) -> Bool {
    let n: Vec<u16> = super::sysinfo::user_name().encode_utf16().collect();
    if size.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    if buf.is_null() || (*size as usize) < n.len() + 1 {
        *size = n.len() as u32 + 1;
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return FALSE;
    }
    std::ptr::copy_nonoverlapping(n.as_ptr(), buf, n.len());
    *buf.add(n.len()) = 0;
    *size = n.len() as u32 + 1;
    TRUE
}
unsafe extern "win64" fn GetUserNameA(buf: *mut u8, size: *mut u32) -> Bool {
    let n = super::sysinfo::user_name();
    if size.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    if buf.is_null() || (*size as usize) < n.len() + 1 {
        *size = n.len() as u32 + 1;
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return FALSE;
    }
    std::ptr::copy_nonoverlapping(n.as_ptr(), buf, n.len());
    *buf.add(n.len()) = 0;
    *size = n.len() as u32 + 1;
    TRUE
}

/// Unter fremder Kennung zu arbeiten geht nicht: Ein Programm läuft immer als der angemeldete Benutzer
extern "win64" fn ImpersonateAnonymousToken(_thread: usize) -> i32 {
    crate::teb::set_last_error(50); // ERROR_NOT_SUPPORTED
    0
}
extern "win64" fn RevertToSelf() -> i32 {
    impersonate(false);
    TRUE
}
extern "win64" fn ImpersonateSelf(level: u32) -> i32 {
    if level > 3 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    impersonate(true);
    TRUE
}
/// `thread` zeigt auf das Handle, NULL meint den eigenen Thread; ein Token 0 beendet die fremde Kennung
pub(super) unsafe extern "win64" fn SetThreadToken(thread: *const u8, token: usize) -> i32 {
    if !thread.is_null() && !own_thread(wow::get_ptr(thread)) {
        teb::set_last_error(50); // ERROR_NOT_SUPPORTED
        return FALSE;
    }
    if token != 0 && !is_token(token) {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    }
    impersonate(token != 0);
    TRUE
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        GetAclInformation,
        SetSecurityDescriptorControl,
        OpenProcessToken,
        ImpersonateAnonymousToken,
        RevertToSelf,
        ImpersonateSelf,
        SetThreadToken,
        OpenThreadToken,
        CheckTokenMembership,
        GetTokenInformation,
        LookupPrivilegeValueW,
        LookupPrivilegeValueA,
        AdjustTokenPrivileges,
        AllocateAndInitializeSid,
        FreeSid,
        IsValidSid,
        GetLengthSid,
        EqualSid,
        CopySid,
        GetSidIdentifierAuthority,
        GetSidSubAuthorityCount,
        GetSidSubAuthority,
        LsaNtStatusToWinError,
        ConvertSidToStringSidW,
        ConvertStringSidToSidW,
        CreateWellKnownSid,
        IsWellKnownSid,
        ConvertStringSidToSidA,
        LookupAccountSidW,
        LookupAccountSidA,
        LookupAccountNameW,
        LookupAccountNameA,
        ConvertSidToStringSidA,
        InitializeSecurityDescriptor,
        IsValidSecurityDescriptor,
        GetSecurityDescriptorLength,
        SetSecurityDescriptorDacl,
        SetSecurityDescriptorSacl,
        GetSecurityDescriptorDacl,
        GetSecurityDescriptorSacl,
        SetSecurityDescriptorOwner,
        SetSecurityDescriptorGroup,
        GetSecurityDescriptorOwner,
        GetSecurityDescriptorGroup,
        GetSecurityDescriptorControl,
        InitializeAcl,
        IsValidAcl,
        AddAccessAllowedAce,
        AddAccessAllowedAceEx,
        AddAccessDeniedAce,
        AddAccessDeniedAceEx,
        GetUserNameW,
        GetUserNameA,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sid_text_und_gruppen() {
        let s = sid_bytes(5, &[32, 544]);
        // SAFETY: SID im Vec
        assert_eq!(unsafe { sid_string(s.as_ptr()) }, "S-1-5-32-544");
        // Ohne Erhöhung kein Administrator in den Gruppen
        assert!(!groups().iter().any(|(g, _)| *g == s));
        let mut buf = [0u8; 256];
        let mut n = 0u32;
        let h = handles::insert(Object::Token);
        // SAFETY: Puffer auf dem Stack
        assert_eq!(unsafe { GetTokenInformation(h, 2, buf.as_mut_ptr(), 256, &mut n) }, TRUE);
        assert_eq!(u32::from_le_bytes(buf[..4].try_into().unwrap()), 5);
        let first = usize::from_le_bytes(buf[8..16].try_into().unwrap()) as *const u8;
        assert_eq!(unsafe { sid_string(first) }, "S-1-1-0");
    }
}
