#![allow(non_snake_case)]
//! advapi32.dll: Zugriffslisten bauen (aclapi.h) und Sicherheitsangaben zu Handles und Namen.
//!
//! Quellen: Microsoft-Dokumentation zu GetSecurityInfo, GetNamedSecurityInfoW, SetSecurityInfo,
//! SetNamedSecurityInfoW, SetEntriesInAclW, EXPLICIT_ACCESS_W, TRUSTEE_W, GetAce, MapGenericMask.
//!
//! Dateien bilden ihre Linux-Rechte ab (`filesec.rs`). Andere Objekte (Prozesse, Threads, Events,
//! Fenster, Registry) gehören immer dem Benutzer, der allein vollen Zugriff hat; ändern lässt
//! sich das nicht (ERROR_NOT_SUPPORTED).

use super::filesec::{self, DACL, GROUP, OWNER, SACL};
use super::fs::{str_w, unix};
use super::handles::{self, Object};
use super::{heap, security};
use crate::{teb, wow};

const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INVALID_SID: u32 = 1337;
const ERROR_PRIVILEGE_NOT_HELD: u32 = 1314;
const ERROR_NONE_MAPPED: u32 = 1332;

const SE_FILE_OBJECT: u32 = 1;

// ---- Einträge ----------------------------------------------------------------------------------

/// Bytes einer ACL ohne Kopf, höchstens 64 KiB
unsafe fn aces(acl: *const u8) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    if acl.is_null() {
        return out;
    }
    let total = (acl.add(2) as *const u16).read_unaligned() as usize;
    let count = (acl.add(4) as *const u16).read_unaligned();
    let mut at = 8;
    for _ in 0..count {
        if at + 4 > total {
            break;
        }
        let size = (acl.add(at + 2) as *const u16).read_unaligned() as usize;
        if size < 4 || at + size > total {
            break;
        }
        out.push(std::slice::from_raw_parts(acl.add(at), size).to_vec());
        at += size;
    }
    out
}
fn ace(kind: u8, flags: u8, mask: u32, sid: &[u8]) -> Vec<u8> {
    let mut v = vec![kind, flags];
    v.extend_from_slice(&(8 + sid.len() as u16).to_le_bytes());
    v.extend_from_slice(&mask.to_le_bytes());
    v.extend_from_slice(sid);
    v
}
/// ACL aus Einträgen, mit LocalAlloc angelegt (das Programm gibt sie mit LocalFree frei)
unsafe fn local_acl(aces: &[Vec<u8>]) -> Option<*mut u8> {
    let size = 8 + aces.iter().map(Vec::len).sum::<usize>();
    let short = u16::try_from(size).ok()?;
    let mut b = vec![2u8, 0];
    b.extend_from_slice(&short.to_le_bytes());
    b.extend_from_slice(&(aces.len() as u16).to_le_bytes());
    b.extend_from_slice(&[0, 0]);
    aces.iter().for_each(|a| b.extend_from_slice(a));
    let p = heap::malloc(size);
    if p.is_null() {
        return None;
    }
    std::ptr::copy_nonoverlapping(b.as_ptr(), p, size);
    Some(p)
}

/// Versatz der Felder von TRUSTEE_W: Form, Art, Name
fn trustee_fields() -> (usize, usize, usize) {
    let ps = wow::ptr_size();
    (ps + 4, ps + 8, if ps == 8 { 24 } else { 16 })
}
unsafe fn trustee_sid(t: *const u8) -> Result<Vec<u8>, u32> {
    let (form, _, name) = trustee_fields();
    let p = wow::get_ptr(t.add(name)) as *const u8;
    match (t.add(form) as *const u32).read_unaligned() {
        // TRUSTEE_IS_SID
        0 if security::valid_sid(p) => Ok(filesec::sid_vec(p)),
        0 => Err(ERROR_INVALID_SID),
        // TRUSTEE_IS_NAME; CURRENT_USER ist ein fester Name der ACL-Funktionen
        1 => match str_w(p as *const u16) {
            Some(n) if n == "CURRENT_USER" => Ok(security::user_sid()),
            Some(n) => security::account_sid(&n).ok_or(ERROR_NONE_MAPPED),
            None => Err(ERROR_INVALID_PARAMETER),
        },
        _ => Err(ERROR_NOT_SUPPORTED),
    }
}

/// Liefert einen Fehlercode, 0 = gut
unsafe extern "win64" fn SetEntriesInAclW(n: u32, entries: *const u8, old: *const u8, out: *mut u8) -> u32 {
    if out.is_null() || (n > 0 && entries.is_null()) {
        return ERROR_INVALID_PARAMETER;
    }
    wow::put_ptr(out, 0);
    let ps = wow::ptr_size();
    let (trustee, size) = if ps == 8 { (16, 48) } else { (12, 32) };
    let mut list = aces(old);
    let mut deny = Vec::new();
    let mut allow = Vec::new();
    for i in 0..n as usize {
        let e = entries.add(i * size);
        let d = |at: usize| (e.add(at) as *const u32).read_unaligned();
        let sid = match trustee_sid(e.add(trustee)) {
            Ok(s) => s,
            Err(e) => return e,
        };
        let (mask, mode, flags) = (d(0), d(4), d(8) as u8);
        // SET_ACCESS und REVOKE_ACCESS ersetzen, was für diesen Benutzer schon da steht
        if matches!(mode, 2 | 4) {
            list.retain(|a| a.len() < 8 || a[8..] != sid[..]);
        }
        match mode {
            1 | 2 => allow.push(ace(0, flags, mask, &sid)),
            3 => deny.push(ace(1, flags, mask, &sid)),
            4 => {}
            _ => return ERROR_INVALID_PARAMETER,
        }
    }
    // Übliche Reihenfolge: verweigernde Einträge zuerst, geerbte zuletzt
    let (inherited, own): (Vec<_>, Vec<_>) = list.into_iter().partition(|a| a[1] & 0x10 != 0);
    let (old_deny, old_allow): (Vec<_>, Vec<_>) = own.into_iter().partition(|a| a[0] == 1);
    let all: Vec<Vec<u8>> = [deny, old_deny, allow, old_allow, inherited].concat();
    match local_acl(&all) {
        Some(p) => {
            wow::put_ptr(out, p as usize);
            0
        }
        None => ERROR_INVALID_PARAMETER,
    }
}

/// Selbstbezogene Beschreibung aus Besitzer, Gruppe und Zugriffslisten; Teile, die der Aufruf nicht
/// nennt, kommen aus `old`. Das Programm gibt sie mit LocalFree frei.
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn BuildSecurityDescriptorW(
    owner: *const u8,
    group: *const u8,
    access: u32,
    access_list: *const u8,
    audit: u32,
    audit_list: *const u8,
    old: *mut u8,
    size: *mut u32,
    out: *mut u8,
) -> u32 {
    if out.is_null() || size.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // Überwacht wird nichts (kein Ereignisprotokoll für Zugriffe)
    if audit != 0 && !audit_list.is_null() {
        return ERROR_NOT_SUPPORTED;
    }
    let old_part = |slot: usize| if old.is_null() { 0 } else { security::descriptor_part(old, slot) };
    let sid = |t: *const u8, slot: usize| match (t.is_null(), old_part(slot)) {
        (false, _) => trustee_sid(t).map(Some),
        (true, 0) => Ok(None),
        (true, p) => Ok(Some(filesec::sid_vec(p as *const u8))),
    };
    let (owner, group) = match (sid(owner, 0), sid(group, 1)) {
        (Ok(o), Ok(g)) => (o, g),
        (Err(e), _) | (_, Err(e)) => return e,
    };
    let old_acl = old_part(3);
    let mut acl = None;
    if access > 0 || old_acl != 0 {
        let mut p = 0usize;
        // `p` ist breit genug: put_ptr schreibt je nach Programm 4 oder 8 Byte
        let e = SetEntriesInAclW(access, access_list, old_acl as *const u8, &mut p as *mut usize as *mut u8);
        if e != 0 {
            return e;
        }
        let len = (p as *const u16).add(1).read_unaligned() as usize;
        acl = Some(std::slice::from_raw_parts(p as *const u8, len).to_vec());
        heap::free(p as *mut u8);
    }
    let mut sd = vec![0u8; 20];
    sd[0] = 1;
    let control: u16 = 0x8000 | if acl.is_some() { 4 } else { 0 }; // SE_SELF_RELATIVE, SE_DACL_PRESENT
    sd[2..4].copy_from_slice(&control.to_le_bytes());
    for (at, part) in [(4, owner), (8, group), (16, acl)] {
        if let Some(d) = part {
            let off = sd.len() as u32;
            sd[at..at + 4].copy_from_slice(&off.to_le_bytes());
            sd.extend_from_slice(&d);
        }
    }
    let p = heap::malloc(sd.len());
    if p.is_null() {
        return 14; // ERROR_OUTOFMEMORY
    }
    std::ptr::copy_nonoverlapping(sd.as_ptr(), p, sd.len());
    size.write_unaligned(sd.len() as u32);
    wow::put_ptr(out, p as usize);
    0
}
unsafe extern "win64" fn BuildTrusteeWithSidW(t: *mut u8, sid: usize) {
    if t.is_null() {
        return;
    }
    let (_, _, name) = trustee_fields();
    std::ptr::write_bytes(t, 0, name); // Form 0: SID, Art 0: unbekannt
    wow::put_ptr(t.add(name), sid);
}
unsafe extern "win64" fn BuildExplicitAccessWithNameW(e: *mut u8, name: usize, mask: u32, mode: u32, inherit: u32) {
    if e.is_null() {
        return;
    }
    let trustee = e.add(if wow::ptr_size() == 8 { 16 } else { 12 });
    for (i, v) in [mask, mode, inherit].into_iter().enumerate() {
        (e as *mut u32).add(i).write_unaligned(v);
    }
    let (form, _, at) = trustee_fields();
    std::ptr::write_bytes(trustee, 0, at);
    (trustee.add(form) as *mut u32).write_unaligned(1);
    wow::put_ptr(trustee.add(at), name);
}

unsafe extern "win64" fn GetAce(acl: *const u8, index: u32, out: *mut u8) -> i32 {
    let mut at = 8;
    if !acl.is_null() && !out.is_null() {
        for (i, a) in aces(acl).iter().enumerate() {
            if i == index as usize {
                wow::put_ptr(out, acl as usize + at);
                return 1;
            }
            at += a.len();
        }
    }
    teb::set_last_error(ERROR_INVALID_PARAMETER);
    0
}
/// GENERIC_MAPPING { Lesen, Schreiben, Ausführen, Alles }
unsafe extern "win64" fn MapGenericMask(mask: *mut u32, map: *const [u32; 4]) {
    let (mut m, map) = (mask.read_unaligned(), map.read_unaligned());
    for (bit, rights) in [31u32, 30, 29, 28].into_iter().zip(map) {
        if m >> bit & 1 != 0 {
            m = m & !(1 << bit) | rights;
        }
    }
    mask.write_unaligned(m);
}

// ---- Objekte -----------------------------------------------------------------------------------

enum Target {
    File(std::path::PathBuf, libc::stat),
    Other,
}
unsafe fn by_handle(h: usize, kind: u32) -> Result<Target, u32> {
    if kind != SE_FILE_OBJECT && !(kind == 6 && matches!(handles::get(h), Some(Object::Fd { .. }))) {
        return Ok(Target::Other);
    }
    let Some(Object::Fd { fd, .. }) = handles::get(h) else { return Err(ERROR_INVALID_HANDLE) };
    let mut st: libc::stat = std::mem::zeroed();
    if libc::fstat(fd, &mut st) != 0 {
        return Err(ERROR_INVALID_HANDLE);
    }
    Ok(Target::File(format!("/proc/self/fd/{fd}").into(), st))
}
unsafe fn by_name(name: *const u16, kind: u32) -> Result<Target, u32> {
    if kind != SE_FILE_OBJECT {
        return Ok(Target::Other);
    }
    filesec::stat_of(str_w(name).filter(|n| unix(n).is_some())).map(|(p, st)| Target::File(p, st))
}

/// Beschreibung anlegen (LocalFree) und Zeiger auf ihre Teile herausgeben
unsafe fn describe(t: Result<Target, u32>, info: u32, parts: [*mut u8; 4], sd: *mut u8) -> u32 {
    let t = match t {
        Ok(t) => t,
        Err(e) => return e,
    };
    if info & SACL != 0 {
        return ERROR_PRIVILEGE_NOT_HELD; // SeSecurityPrivilege fehlt dem Token
    }
    if sd.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    let d = match t {
        Target::File(_, st) => filesec::descriptor(&st, info),
        Target::Other => own_descriptor(info),
    };
    let p = heap::malloc(d.len());
    std::ptr::copy_nonoverlapping(d.as_ptr(), p, d.len());
    wow::put_ptr(sd, p as usize);
    // Reihenfolge der Ausgaben: Besitzer, Gruppe, DACL, SACL; in der Beschreibung SACL vor DACL
    for (out, at) in parts.into_iter().zip([4usize, 8, 16, 12]) {
        if !out.is_null() {
            let off = u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]]) as usize;
            wow::put_ptr(out, if off == 0 { 0 } else { p as usize + off });
        }
    }
    0
}
/// Beschreibung für alles, was keine Datei ist: Es gehört dem Benutzer, nur er darf alles
pub(super) unsafe fn own_descriptor(info: u32) -> Vec<u8> {
    let mut st: libc::stat = std::mem::zeroed();
    (st.st_uid, st.st_gid) = (libc::getuid(), libc::getgid());
    let mut d = filesec::descriptor(&st, info);
    if info & DACL != 0 {
        // STANDARD_RIGHTS_ALL und alle Rechte des Objekts
        let a = ace(0, 0, 0x001F_FFFF, &security::user_sid());
        let at = u32::from_le_bytes([d[16], d[17], d[18], d[19]]) as usize;
        d.truncate(at);
        d.extend_from_slice(&[2, 0]);
        d.extend_from_slice(&(8 + a.len() as u16).to_le_bytes());
        d.extend_from_slice(&[1, 0, 0, 0]);
        d.extend_from_slice(&a);
    }
    d
}
unsafe extern "win64" fn GetSecurityInfo(
    h: usize,
    kind: u32,
    info: u32,
    owner: *mut u8,
    group: *mut u8,
    dacl: *mut u8,
    sacl: *mut u8,
    sd: *mut u8,
) -> u32 {
    describe(by_handle(h, kind), info, [owner, group, dacl, sacl], sd)
}
/// Dieselbe Beschreibung unter dem Namen von ntdll; auch für Registry-Schlüssel
unsafe extern "win64" fn NtQuerySecurityObject(h: usize, info: u32, out: *mut u8, cap: u32, need: *mut u32) -> u32 {
    if info & SACL != 0 {
        return 0xC000_0061; // STATUS_PRIVILEGE_NOT_HELD
    }
    let d = match by_handle(h, 6) {
        Ok(Target::File(_, st)) => filesec::descriptor(&st, info),
        Ok(Target::Other) if handles::get(h).is_some() || super::advapi32::is_key(h) => own_descriptor(info),
        _ => return 0xC000_0008, // STATUS_INVALID_HANDLE
    };
    if !need.is_null() {
        need.write_unaligned(d.len() as u32);
    }
    if out.is_null() || (cap as usize) < d.len() {
        return 0xC000_0023; // STATUS_BUFFER_TOO_SMALL
    }
    std::ptr::copy_nonoverlapping(d.as_ptr(), out, d.len());
    0
}
pub fn ntdll_exports() -> super::ExportTable {
    vec![("NtQuerySecurityObject", NtQuerySecurityObject as *const () as usize)]
}
unsafe extern "win64" fn GetNamedSecurityInfoW(
    name: *const u16,
    kind: u32,
    info: u32,
    owner: *mut u8,
    group: *mut u8,
    dacl: *mut u8,
    sacl: *mut u8,
    sd: *mut u8,
) -> u32 {
    describe(by_name(name, kind), info, [owner, group, dacl, sacl], sd)
}
unsafe fn change(t: Result<Target, u32>, info: u32, owner: *const u8, group: *const u8, dacl: *const u8) -> u32 {
    // Vererbung ein- und ausschalten (obere Bits) hat bei rwx-Rechten keine Entsprechung
    let info = info & 0xFFFF;
    match t {
        Err(e) => e,
        Ok(_) if info & SACL != 0 => ERROR_PRIVILEGE_NOT_HELD,
        Ok(Target::Other) => ERROR_NOT_SUPPORTED,
        Ok(Target::File(..)) if info & !(OWNER | GROUP | DACL) != 0 => ERROR_NOT_SUPPORTED,
        Ok(Target::File(p, st)) => filesec::apply(&p, &st, info, owner, group, dacl).err().unwrap_or(0),
    }
}
unsafe extern "win64" fn SetSecurityInfo(
    h: usize,
    kind: u32,
    info: u32,
    owner: *const u8,
    group: *const u8,
    dacl: *const u8,
    _sacl: *const u8,
) -> u32 {
    change(by_handle(h, kind), info, owner, group, dacl)
}
unsafe extern "win64" fn SetNamedSecurityInfoW(
    name: *const u16,
    kind: u32,
    info: u32,
    owner: *const u8,
    group: *const u8,
    dacl: *const u8,
    _sacl: *const u8,
) -> u32 {
    change(by_name(name, kind), info, owner, group, dacl)
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        SetEntriesInAclW,
        BuildSecurityDescriptorW,
        BuildTrusteeWithSidW,
        BuildExplicitAccessWithNameW,
        GetAce,
        MapGenericMask,
        GetSecurityInfo,
        GetNamedSecurityInfoW,
        SetSecurityInfo,
        SetNamedSecurityInfoW,
    ]
}
