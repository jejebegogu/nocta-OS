//! advapi32: GetFileSecurity/SetFileSecurity über Linux-Dateirechte.
//!
//! Quelle: Microsoft-Dokumentation zu GetFileSecurityW, SetFileSecurityW,
//! SECURITY_DESCRIPTOR_RELATIVE, ACL, ACCESS_ALLOWED_ACE und den FILE_GENERIC_*-Rechten.
//!
//! Abbildung: Besitzer und Gruppe einer Datei werden zu SIDs (eigener Benutzer = Token-SID,
//! sonst S-1-22-1-UID bzw. S-1-22-2-GID, wie bei Samba). Die DACL besteht aus drei erlaubenden
//! Einträgen für Besitzer, Gruppe und „Jeder“ aus den rwx-Bits. SetFileSecurity schreibt eine
//! DACL in die rwx-Bits zurück; was sich nicht abbilden lässt (verweigernde Einträge, fremde
//! Besitzer), wird mit Fehler abgelehnt statt still übergangen.

#![allow(non_snake_case)]

use super::fs::{cpath, errno, errno_to_win, str_a, str_w, unix};
use super::kernel32::{Bool, FALSE, TRUE};
use super::security::{sid_bytes, user_sid};
use crate::teb;

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_INVALID_OWNER: u32 = 1307;
const ERROR_INVALID_PRIMARY_GROUP: u32 = 1308;
const ERROR_PRIVILEGE_NOT_HELD: u32 = 1314;
const ERROR_INVALID_ACL: u32 = 1336;
const ERROR_INVALID_SECURITY_DESCR: u32 = 1338;

pub(super) const OWNER: u32 = 1;
pub(super) const GROUP: u32 = 2;
pub(super) const DACL: u32 = 4;
pub(super) const SACL: u32 = 8;

const FILE_GENERIC_READ: u32 = 0x0012_0089;
const FILE_GENERIC_WRITE: u32 = 0x0012_0116;
const FILE_GENERIC_EXECUTE: u32 = 0x0012_00A0;
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const GENERIC_EXECUTE: u32 = 0x2000_0000;
const GENERIC_ALL: u32 = 0x1000_0000;
const FILE_ALL_ACCESS: u32 = 0x001F_01FF;

fn owner_sid(uid: u32) -> Vec<u8> {
    // SAFETY: getuid hat keine Vorbedingungen
    if uid == unsafe { libc::getuid() } {
        user_sid()
    } else {
        sid_bytes(22, &[1, uid])
    }
}
fn group_sid(gid: u32) -> Vec<u8> {
    sid_bytes(22, &[2, gid])
}
fn everyone() -> Vec<u8> {
    sid_bytes(1, &[0])
}

fn bits_to_mask(rwx: u32) -> u32 {
    let mut m = 0;
    if rwx & 4 != 0 {
        m |= FILE_GENERIC_READ;
    }
    if rwx & 2 != 0 {
        m |= FILE_GENERIC_WRITE | 0x0001_0040; // DELETE, FILE_DELETE_CHILD
    }
    if rwx & 1 != 0 {
        m |= FILE_GENERIC_EXECUTE;
    }
    m
}
/// Ein Recht zählt, wenn alle spezifischen Bits der FILE_GENERIC_*-Gruppe enthalten sind
fn mask_to_bits(mask: u32) -> u32 {
    let mask = if mask & GENERIC_ALL != 0 { FILE_ALL_ACCESS } else { mask };
    let has = |g: u32, generic: u32| mask & generic != 0 || mask & g & 0xFFFF == g & 0xFFFF;
    (has(FILE_GENERIC_READ, GENERIC_READ) as u32) << 2
        | (has(FILE_GENERIC_WRITE, GENERIC_WRITE) as u32) << 1
        | has(FILE_GENERIC_EXECUTE, GENERIC_EXECUTE) as u32
}

/// Selbstbezogene Sicherheitsbeschreibung für eine Datei
pub(crate) fn descriptor(st: &libc::stat, info: u32) -> Vec<u8> {
    let mut sd = vec![0u8; 20];
    sd[0] = 1;
    let mut control: u16 = 0x8000; // SE_SELF_RELATIVE
    let put_off = |sd: &mut Vec<u8>, at: usize, data: &[u8]| {
        let off = sd.len() as u32;
        sd[at..at + 4].copy_from_slice(&off.to_le_bytes());
        sd.extend_from_slice(data);
    };
    if info & OWNER != 0 {
        put_off(&mut sd, 4, &owner_sid(st.st_uid));
    }
    if info & GROUP != 0 {
        put_off(&mut sd, 8, &group_sid(st.st_gid));
    }
    if info & DACL != 0 {
        control |= 0x0004; // SE_DACL_PRESENT
        let mode = st.st_mode;
        let aces = [(owner_sid(st.st_uid), (mode >> 6) & 7), (group_sid(st.st_gid), (mode >> 3) & 7), (everyone(), mode & 7)];
        let mut acl = vec![2u8, 0, 0, 0, 0, 0, 0, 0];
        let mut n = 0u16;
        for (sid, rwx) in aces {
            if rwx == 0 {
                continue;
            }
            let size = 8 + sid.len() as u16;
            acl.extend_from_slice(&[0, 0]); // ACCESS_ALLOWED_ACE_TYPE, keine Flags
            acl.extend_from_slice(&size.to_le_bytes());
            acl.extend_from_slice(&bits_to_mask(rwx).to_le_bytes());
            acl.extend_from_slice(&sid);
            n += 1;
        }
        let len = acl.len() as u16;
        acl[2..4].copy_from_slice(&len.to_le_bytes());
        acl[4..6].copy_from_slice(&n.to_le_bytes());
        put_off(&mut sd, 16, &acl);
    }
    sd[2..4].copy_from_slice(&control.to_le_bytes());
    sd
}

pub(super) fn stat_of(name: Option<String>) -> Result<(std::path::PathBuf, libc::stat), u32> {
    let p = name.and_then(|n| unix(&n)).ok_or(ERROR_FILE_NOT_FOUND)?;
    // SAFETY: Puffer passender Größe, gültiger C-String
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::stat(cpath(&p).as_ptr(), &mut st) } != 0 {
        return Err(errno_to_win(errno(), Some(&p)));
    }
    Ok((p, st))
}

unsafe fn get(name: Option<String>, info: u32, sd: *mut u8, len: u32, needed: *mut u32) -> Bool {
    if info & SACL != 0 {
        teb::set_last_error(ERROR_PRIVILEGE_NOT_HELD); // SeSecurityPrivilege fehlt dem Token
        return FALSE;
    }
    let st = match stat_of(name) {
        Ok((_, st)) => st,
        Err(e) => {
            teb::set_last_error(e);
            return FALSE;
        }
    };
    let d = descriptor(&st, info);
    if !needed.is_null() {
        needed.write_unaligned(d.len() as u32);
    }
    if (len as usize) < d.len() || sd.is_null() {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return FALSE;
    }
    std::ptr::copy_nonoverlapping(d.as_ptr(), sd, d.len());
    TRUE
}
unsafe extern "win64" fn GetFileSecurityW(name: *const u16, info: u32, sd: *mut u8, len: u32, needed: *mut u32) -> Bool {
    get(str_w(name), info, sd, len, needed)
}
unsafe extern "win64" fn GetFileSecurityA(name: *const u8, info: u32, sd: *mut u8, len: u32, needed: *mut u32) -> Bool {
    get(str_a(name), info, sd, len, needed)
}

/// Teil einer Sicherheitsbeschreibung (absolut oder selbstbezogen): Zeiger auf SID bzw. ACL
unsafe fn part(sd: *const u8, idx: usize) -> *const u8 {
    let control = (sd.add(2) as *const u16).read_unaligned();
    if control & 0x8000 != 0 {
        let off = (sd.add(4 + 4 * idx) as *const u32).read_unaligned();
        if off == 0 {
            std::ptr::null()
        } else {
            sd.add(off as usize)
        }
    } else {
        // Absolute Form: Zeiger in Programmbreite, ausgerichtet nach dem 4-Byte-Kopf
        let w = crate::wow::ptr_size();
        crate::wow::get_ptr(sd.add(w + w * idx) as *const u8) as *const u8
    }
}
pub(super) unsafe fn sid_vec(p: *const u8) -> Vec<u8> {
    std::slice::from_raw_parts(p, 8 + 4 * *p.add(1) as usize).to_vec()
}

unsafe fn set(name: Option<String>, info: u32, sd: *const u8) -> Bool {
    if sd.is_null() || *sd != 1 {
        teb::set_last_error(ERROR_INVALID_SECURITY_DESCR);
        return FALSE;
    }
    if info & SACL != 0 {
        teb::set_last_error(ERROR_PRIVILEGE_NOT_HELD);
        return FALSE;
    }
    let (path, st) = match stat_of(name) {
        Ok(v) => v,
        Err(e) => {
            teb::set_last_error(e);
            return FALSE;
        }
    };
    let control = (sd.add(2) as *const u16).read_unaligned();
    let acl = if control & 0x0004 == 0 { std::ptr::null() } else { part(sd, 3) };
    match apply(&path, &st, info, part(sd, 0), part(sd, 1), acl) {
        Ok(()) => TRUE,
        Err(e) => {
            teb::set_last_error(e);
            FALSE
        }
    }
}

/// Setzt, was `info` nennt. Ohne DACL (NULL) hat jeder vollen Zugriff (Doku).
///
/// # Safety
/// Die Zeiger sind NULL oder zeigen auf SID bzw. ACL.
pub(super) unsafe fn apply(
    path: &std::path::Path,
    st: &libc::stat,
    info: u32,
    owner: *const u8,
    group: *const u8,
    acl: *const u8,
) -> Result<(), u32> {
    // Besitzer/Gruppe ändern hieße chown: nur erlaubt, wenn sie gleich bleiben
    if info & OWNER != 0 && (owner.is_null() || sid_vec(owner) != owner_sid(st.st_uid)) {
        return Err(ERROR_INVALID_OWNER);
    }
    if info & GROUP != 0 && (group.is_null() || sid_vec(group) != group_sid(st.st_gid)) {
        return Err(ERROR_INVALID_PRIMARY_GROUP);
    }
    if info & DACL == 0 {
        return Ok(());
    }
    if acl.is_null() {
        return chmod(path, (st.st_mode & 0o7000) | 0o777);
    }
    let count = (acl.add(4) as *const u16).read_unaligned();
    let total = (acl.add(2) as *const u16).read_unaligned() as usize;
    let (me, grp, all) = (owner_sid(st.st_uid), group_sid(st.st_gid), everyone());
    let (mut u, mut g, mut o) = (0u32, 0u32, 0u32);
    let mut at = 8usize;
    for _ in 0..count {
        if at + 8 > total {
            return Err(ERROR_INVALID_ACL);
        }
        let ace = acl.add(at);
        let (kind, size) = (*ace, (ace.add(2) as *const u16).read_unaligned() as usize);
        let mask = (ace.add(4) as *const u32).read_unaligned();
        if size < 16 || at + size > total {
            return Err(ERROR_INVALID_ACL);
        }
        let flags = *ace.add(1);
        at += size;
        if flags & 0x08 != 0 {
            continue; // INHERIT_ONLY_ACE: gilt nicht für das Objekt selbst
        }
        if kind != 0 {
            // Verweigernde oder Objekt-Einträge lassen sich in rwx nicht ausdrücken
            return Err(ERROR_NOT_SUPPORTED);
        }
        let sid = sid_vec(ace.add(8));
        let bits = mask_to_bits(mask);
        if sid == all {
            (u, g, o) = (u | bits, g | bits, o | bits);
        } else if sid == me {
            u |= bits;
        } else if sid == grp {
            g |= bits;
        }
        // Andere SIDs (z. B. SYSTEM, Administratoren) gibt es hier nicht; sie bekommen nichts.
    }
    chmod(path, (st.st_mode & 0o7000) | u << 6 | g << 3 | o)
}

fn chmod(p: &std::path::Path, mode: u32) -> Result<(), u32> {
    // SAFETY: gültiger C-String
    if unsafe { libc::chmod(cpath(p).as_ptr(), mode) } == 0 {
        Ok(())
    } else {
        Err(errno_to_win(errno(), Some(p)))
    }
}

unsafe extern "win64" fn SetFileSecurityW(name: *const u16, info: u32, sd: *const u8) -> Bool {
    set(str_w(name), info, sd)
}
unsafe extern "win64" fn SetFileSecurityA(name: *const u8, info: u32, sd: *const u8) -> Bool {
    set(str_a(name), info, sd)
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![GetFileSecurityW, GetFileSecurityA, SetFileSecurityW, SetFileSecurityA]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rwx_round_trip() {
        for b in 0..8 {
            assert_eq!(mask_to_bits(bits_to_mask(b)), b);
        }
        assert_eq!(mask_to_bits(GENERIC_ALL), 7);
        assert_eq!(mask_to_bits(GENERIC_READ | GENERIC_EXECUTE), 5);
    }
}
