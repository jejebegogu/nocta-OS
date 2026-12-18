//! advapi32: Zugriffstoken, SIDs und Rechte (für Abfragen wie „Bin ich Administrator?“).
//!
//! Quelle: Microsoft-Dokumentation zu OpenProcessToken, GetTokenInformation, TOKEN_USER,
//! TOKEN_GROUPS, SID-Aufbau (Revision, Anzahl, Autorität[6], Unterautoritäten), AdjustTokenPrivileges,
//! ConvertStringSecurityDescriptorToSecurityDescriptorW.
//!
//! Modell: Ein Windows-Programm läuft als gewöhnlicher Benutzer ohne Administratorrechte und ohne
//! Erhöhung (UAC). Die Benutzer-SID wird aus der Linux-UID gebildet. Zugriffsrechte (ACLs) setzt
//! nocta-pe nicht durch; Sicherheitsbeschreibungen werden angenommen, aber nicht angewendet
//! (KI-PE-015).

#![allow(non_snake_case)]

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
fn sid_bytes(auth: u64, subs: &[u32]) -> Vec<u8> {
    let mut b = vec![1, subs.len() as u8];
    b.extend_from_slice(&auth.to_be_bytes()[2..]);
    for s in subs {
        b.extend_from_slice(&s.to_le_bytes());
    }
    b
}

/// Benutzer-SID: S-1-5-21-a-b-c-RID mit a/b/c aus dem Rechnernamen, RID = 1000 + UID
fn user_sid() -> Vec<u8> {
    let host = std::fs::read_to_string("/etc/machine-id").unwrap_or_else(|_| "nocta".into());
    let h = host.bytes().fold(0xCBF2_9CE4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01B3));
    // SAFETY: getuid hat keine Vorbedingungen
    let uid = unsafe { libc::getuid() };
    sid_bytes(5, &[21, h as u32 & 0x7FFF_FFFF, (h >> 32) as u32 & 0x7FFF_FFFF, 0x4E4F_4354 & 0x7FFF_FFFF, 1000 + uid])
}

/// Gruppen des Tokens: Jeder, Benutzer, Interaktiv, Authentifizierte Benutzer (keine Administratoren)
fn groups() -> Vec<(Vec<u8>, u32)> {
    let on = SE_GROUP_MANDATORY | SE_GROUP_ENABLED_BY_DEFAULT | SE_GROUP_ENABLED;
    vec![
        (sid_bytes(1, &[0]), on),                           // S-1-1-0 Jeder
        (sid_bytes(5, &[32, 545]), on),                     // S-1-5-32-545 Benutzer
        (sid_bytes(5, &[4]), on),                           // S-1-5-4 Interaktiv
        (sid_bytes(5, &[11]), on),                          // S-1-5-11 Authentifizierte Benutzer
        (sid_bytes(5, &[5, 0, 1]), on | SE_GROUP_LOGON_ID), // Anmeldesitzung
    ]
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

/// Threads geben sich nie als ein anderer Benutzer aus: kein eigenes Thread-Token
unsafe extern "win64" fn OpenThreadToken(_thread: usize, _access: u32, _self: Bool, out: *mut u8) -> Bool {
    if !out.is_null() {
        wow::put_ptr(out, 0);
    }
    teb::set_last_error(ERROR_NO_TOKEN);
    FALSE
}

fn is_token(h: usize) -> bool {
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
        18 => out.extend_from_slice(&1u32.to_le_bytes()), // TokenElevationType: Default (keine UAC)
        20 => out.extend_from_slice(&0u32.to_le_bytes()), // TokenElevation: nicht erhöht
        25 => {
            // TokenIntegrityLevel: TOKEN_MANDATORY_LABEL {SID_AND_ATTRIBUTES}, S-1-16-8192 (mittel)
            let sid = sid_bytes(16, &[0x2000]);
            let head = 2 * ps.max(4);
            put_ptr_off(&mut out, head);
            out.extend_from_slice(&(SE_GROUP_INTEGRITY | SE_GROUP_INTEGRITY_ENABLED).to_le_bytes());
            out.resize(head, 0);
            out.extend_from_slice(&sid);
        }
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

unsafe fn valid_sid(p: *const u8) -> bool {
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

/// SDDL wird nur auf Grundform geprüft (O:/G:/D:/S:-Abschnitte) und in eine leere, selbstbezogene
/// Sicherheitsbeschreibung übersetzt: nocta-pe setzt keine Windows-Zugriffsrechte durch.
unsafe extern "win64" fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
    sddl: *const u16,
    rev: u32,
    out: *mut u8,
    size: *mut u32,
) -> Bool {
    let Some(s) = super::fs::str_w(sddl) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    };
    let well_formed =
        s.is_empty() || (s.len() >= 2 && matches!(&s[..2], "O:" | "G:" | "D:" | "S:") && s.matches('(').count() == s.matches(')').count());
    if rev != 1 || out.is_null() || !well_formed {
        teb::set_last_error(1336); // ERROR_INVALID_ACL
        return FALSE;
    }
    // SECURITY_DESCRIPTOR_RELATIVE: Revision 1, Sbz1, Control SE_SELF_RELATIVE, 4 Versätze 0
    let p = super::heap::calloc(1, 20);
    *p = 1;
    std::ptr::write_unaligned(p.add(2) as *mut u16, 0x8000);
    wow::put_ptr(out, p as usize);
    if !size.is_null() {
        *size = 20;
    }
    TRUE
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

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        OpenProcessToken,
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
        ConvertSidToStringSidW,
        ConvertSidToStringSidA,
        ConvertStringSecurityDescriptorToSecurityDescriptorW,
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
        // Kein Administrator in den Gruppen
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
