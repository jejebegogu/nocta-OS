//! SIDs von Hand bauen, ACEs einfügen und Sicherheitsbeschreibungen zwischen den beiden Bauarten umwandeln.
//!
//! Quellen: Microsoft-Dokumentation „AddAce“, „InitializeSid“, „GetSidLengthRequired“, „MakeAbsoluteSD“,
//! „MakeSelfRelativeSD“, „DuplicateToken“, „ImpersonateLoggedOnUser“ und „SetKernelObjectSecurity“.

use super::*;

extern "win64" fn GetSidLengthRequired(count: u8) -> u32 {
    8 + 4 * count as u32
}
unsafe extern "win64" fn InitializeSid(sid: *mut u8, authority: *const u8, count: u8) -> Bool {
    if sid.is_null() || authority.is_null() || count > 15 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    sid.write(1);
    sid.add(1).write(count);
    std::ptr::copy_nonoverlapping(authority, sid.add(2), 6);
    TRUE
}
/// Fügt eine Reihe fertiger ACEs vor dem Eintrag `index` ein (0xFFFFFFFF: am Ende)
unsafe extern "win64" fn AddAce(acl: *mut u8, _rev: u32, index: u32, list: *const u8, len: u32) -> Bool {
    if acl.is_null() || list.is_null() || IsValidAcl(acl) == FALSE {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let word = |p: *const u8| (p as *const u16).read_unaligned() as usize;
    let (total, count, len) = (word(acl.add(2)), word(acl.add(4)), len as usize);
    let (mut added, mut at) = (0, 0);
    while at + 4 <= len && word(list.add(at + 2)) >= 4 && at + word(list.add(at + 2)) <= len {
        at += word(list.add(at + 2));
        added += 1;
    }
    let (mut end, mut place) = (8, None);
    for i in 0..count {
        if i == index as usize {
            place = Some(end);
        }
        let n = word(acl.add(end + 2));
        if n < 4 || end + n > total {
            teb::set_last_error(1336); // ERROR_INVALID_ACL
            return FALSE;
        }
        end += n;
    }
    if at != len || added == 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    if end + len > total {
        teb::set_last_error(1344); // ERROR_ALLOTTED_SPACE_EXCEEDED
        return FALSE;
    }
    let place = place.unwrap_or(end);
    std::ptr::copy(acl.add(place), acl.add(place + len), end - place);
    std::ptr::copy_nonoverlapping(list, acl.add(place), len);
    (acl.add(4) as *mut u16).write_unaligned((count + added) as u16);
    TRUE
}

/// Länge eines Teils (0 Besitzer, 1 Gruppe, 2 SACL, 3 DACL)
pub(super) unsafe fn part_len(p: usize, slot: usize) -> usize {
    match p {
        0 => 0,
        p if slot < 2 => sid_len(p as *const u8),
        p => ((p + 2) as *const u16).read_unaligned() as usize,
    }
}
unsafe extern "win64" fn MakeSelfRelativeSD(from: *mut u8, to: *mut u8, len: *mut u32) -> Bool {
    if !absolute(from) || len.is_null() {
        if len.is_null() {
            teb::set_last_error(ERROR_INVALID_PARAMETER);
        }
        return FALSE;
    }
    let parts: [(usize, usize); 4] = std::array::from_fn(|i| {
        let p = descriptor_part(from, i);
        (p, part_len(p, i).next_multiple_of(4))
    });
    let need = 20 + parts.iter().map(|p| p.1).sum::<usize>();
    let cap = len.read_unaligned() as usize;
    len.write_unaligned(need as u32);
    if cap < need || to.is_null() {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return FALSE;
    }
    std::ptr::write_bytes(to, 0, need);
    *to = 1;
    *to.add(1) = *from.add(1);
    (to.add(2) as *mut u16).write_unaligned(sd_control(from) | SE_SELF_RELATIVE);
    let mut at = 20;
    for (i, (p, n)) in parts.into_iter().enumerate() {
        if p != 0 {
            (to.add(4 + 4 * i) as *mut u32).write_unaligned(at as u32);
            std::ptr::copy_nonoverlapping(p as *const u8, to.add(at), part_len(p, i));
            at += n;
        }
    }
    TRUE
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn MakeAbsoluteSD(
    from: *mut u8,
    to: *mut u8,
    size: *mut u32,
    dacl: *mut u8,
    dacl_size: *mut u32,
    sacl: *mut u8,
    sacl_size: *mut u32,
    owner: *mut u8,
    owner_size: *mut u32,
    group: *mut u8,
    group_size: *mut u32,
) -> Bool {
    if !sd_ok(from) || sd_control(from) & SE_SELF_RELATIVE == 0 {
        teb::set_last_error(1361); // ERROR_BAD_DESCRIPTOR_FORMAT
        return FALSE;
    }
    let sizes = [owner_size, group_size, sacl_size, dacl_size];
    if size.is_null() || sizes.iter().any(|s| s.is_null()) {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let mut fits = size.read_unaligned() as usize >= sd_slot(4) && !to.is_null();
    size.write_unaligned(sd_slot(4) as u32);
    let parts: [usize; 4] = std::array::from_fn(|i| rel_part(from, i));
    let out = [owner, group, sacl, dacl];
    for i in 0..4 {
        let n = part_len(parts[i], i);
        fits &= n == 0 || sizes[i].read_unaligned() as usize >= n && !out[i].is_null();
        sizes[i].write_unaligned(n as u32);
    }
    if !fits {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return FALSE;
    }
    std::ptr::write_bytes(to, 0, sd_slot(4));
    *to = 1;
    *to.add(1) = *from.add(1);
    (to.add(2) as *mut u16).write_unaligned(sd_control(from) & !SE_SELF_RELATIVE);
    for i in 0..4 {
        if parts[i] != 0 {
            std::ptr::copy_nonoverlapping(parts[i] as *const u8, out[i], part_len(parts[i], i));
            wow::put_ptr(to.add(sd_slot(i)), out[i] as usize);
        }
    }
    TRUE
}

/// Es gibt nur ein Token, das des angemeldeten Benutzers
unsafe extern "win64" fn DuplicateToken(h: usize, level: u32, out: *mut u8) -> Bool {
    if out.is_null() || level > 3 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    if !is_token(h) {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    }
    wow::put_ptr(out, handles::insert(Object::Token));
    TRUE
}
/// Jedes Token gehört demselben Benutzer; der Thread bekommt nur sein eigenes Token dazu
extern "win64" fn ImpersonateLoggedOnUser(h: usize) -> Bool {
    if is_token(h) {
        super::impersonate(true);
        return TRUE;
    }
    teb::set_last_error(ERROR_INVALID_HANDLE);
    FALSE
}
/// Rechte auf Kernel-Objekte setzt Nocta nicht durch (KI-PE-015)
unsafe extern "win64" fn SetKernelObjectSecurity(h: usize, _info: u32, sd: *mut u8) -> Bool {
    if h == 0 {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    }
    sd_ok(sd) as Bool
}

pub fn exports() -> crate::win::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        AddAce,
        DuplicateToken,
        GetSidLengthRequired,
        ImpersonateLoggedOnUser,
        InitializeSid,
        MakeAbsoluteSD,
        MakeSelfRelativeSD,
        SetKernelObjectSecurity,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptors_survive_the_round_trip() {
        unsafe {
            let sid = user_sid();
            let mut acl = vec![0u8; 256];
            assert_eq!(InitializeAcl(acl.as_mut_ptr(), 256, 2), TRUE);
            assert_eq!(AddAccessAllowedAce(acl.as_mut_ptr(), 2, 0x1F, sid.as_ptr()), TRUE);
            // Verweigern gehört nach vorn
            let mut deny = vec![1u8, 0, (8 + sid.len()) as u8, 0, 7, 0, 0, 0];
            deny.extend(&sid);
            assert_eq!(AddAce(acl.as_mut_ptr(), 2, 0, deny.as_ptr(), deny.len() as u32), TRUE);
            assert_eq!((acl[4], acl[8], acl[8 + deny.len()]), (2, 1, 0));
            assert_eq!(AddAce(acl.as_mut_ptr(), 2, u32::MAX, deny.as_ptr(), 3), FALSE);

            let mut sd = [0u8; 64];
            assert_eq!(InitializeSecurityDescriptor(sd.as_mut_ptr(), 1), TRUE);
            SetSecurityDescriptorOwner(sd.as_mut_ptr(), sid.as_ptr() as usize, 0);
            SetSecurityDescriptorDacl(sd.as_mut_ptr(), 1, acl.as_ptr() as usize, 0);
            let mut n = 0;
            assert_eq!(MakeSelfRelativeSD(sd.as_mut_ptr(), std::ptr::null_mut(), &mut n), FALSE);
            let mut rel = vec![0u8; n as usize];
            assert_eq!(MakeSelfRelativeSD(sd.as_mut_ptr(), rel.as_mut_ptr(), &mut n), TRUE);
            assert_eq!(GetSecurityDescriptorLength(rel.as_mut_ptr()), 20 + sid.len() as u32 + 256);

            let (mut a, mut o, mut d) = ([0u8; 64], [0u8; 64], [0u8; 256]);
            let (mut na, mut no, mut ng, mut ns, mut nd) = (64, 64, 0, 0, 256);
            let none = std::ptr::null_mut();
            let ok = MakeAbsoluteSD(
                rel.as_mut_ptr(),
                a.as_mut_ptr(),
                &mut na,
                d.as_mut_ptr(),
                &mut nd,
                none,
                &mut ns,
                o.as_mut_ptr(),
                &mut no,
                none,
                &mut ng,
            );
            assert_eq!((ok, no as usize, nd, ns), (TRUE, sid.len(), 256, 0));
            assert_eq!(&o[..sid.len()], &sid[..]);
            assert_eq!(&d[..], &acl[..]);
            assert_eq!(descriptor_part(a.as_mut_ptr(), 0), o.as_ptr() as usize);
        }
    }
}
