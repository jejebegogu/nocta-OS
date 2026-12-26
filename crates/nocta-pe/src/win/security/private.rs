//! Sicherheitsbeschreibungen für eigene Objekte eines Programms, samt Vererbung vom übergeordneten Objekt.
//!
//! Programme mit eigener Objektverwaltung (etwa ein Editor für Registry-Dateien) lassen sich so die Beschreibung eines
//! neuen Schlüssels aus der des Elternschlüssels und den eigenen Angaben ausrechnen.
//!
//! Quellen: Microsoft-Dokumentation „CreatePrivateObjectSecurityEx“, „SetPrivateObjectSecurityEx“,
//! „DestroyPrivateObjectSecurity“, „ACE Inheritance Rules“, „DACL for a New Object“ und „ACE“.

use super::convert::part_len;
use super::*;

const OBJECT_INHERIT: u8 = 1;
const CONTAINER_INHERIT: u8 = 2;
const NO_PROPAGATE: u8 = 4;
const INHERIT_ONLY: u8 = 8;
const INHERITED: u8 = 0x10;
/// Alles, was die Weitergabe regelt; übrig bleiben die Bits für Überwachungseinträge
const INHERIT_BITS: u8 = 0x1F;

const SEF_DACL_AUTO_INHERIT: u32 = 1;
const SEF_DEFAULT_DESCRIPTOR_FOR_OBJECT: u32 = 4;
const SEF_AVOID_PRIVILEGE_CHECK: u32 = 8;
const SEF_AVOID_OWNER_CHECK: u32 = 0x10;
const SEF_DEFAULT_OWNER_FROM_PARENT: u32 = 0x20;
const SEF_DEFAULT_GROUP_FROM_PARENT: u32 = 0x40;

const SE_DACL_AUTO_INHERITED: u16 = 0x400;
const SE_DACL_PROTECTED: u16 = 0x1000;

const ERROR_NO_TOKEN: u32 = 1008;
const ERROR_INVALID_OWNER: u32 = 1307;
const ERROR_PRIVILEGE_NOT_HELD: u32 = 1314;
const ERROR_INVALID_ACL: u32 = 1336;
const ERROR_ALLOTTED_SPACE_EXCEEDED: u32 = 1344;

/// Allgemeine Rechte (GENERIC_READ, WRITE, EXECUTE, ALL) in der Reihenfolge von GENERIC_MAPPING
const GENERIC: [u32; 4] = [0x8000_0000, 0x4000_0000, 0x2000_0000, 0x1000_0000];

pub(super) type Ace = Vec<u8>;

fn word(b: &[u8], at: usize) -> usize {
    u16::from_le_bytes([b[at], b[at + 1]]) as usize
}
pub(super) fn dword(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
/// Beginn der SID; Einträge für bestimmte Objektarten haben davor noch bis zu zwei GUIDs
pub(super) fn sid_at(ace: &[u8]) -> Option<usize> {
    let at = match ace[0] {
        5..=8 | 11 | 12 | 15 | 16 if ace.len() >= 12 => 12 + 16 * (dword(ace, 8) & 3).count_ones() as usize,
        0..=3 | 9 | 10 | 13 | 14 | 17 | 19..=21 => 8,
        _ => return None,
    };
    (ace.len() >= at + 8 && ace.len() >= at + 8 + 4 * ace[at + 1] as usize).then_some(at)
}
/// ObjectType: wofür der Eintrag gilt
pub(super) fn object_type(ace: &[u8]) -> Option<&[u8]> {
    if !matches!(ace[0], 5..=8 | 11 | 12 | 15 | 16) || ace.len() < 12 || dword(ace, 8) & 1 == 0 {
        return None;
    }
    ace.get(12..28)
}
/// InheritedObjectType: nur Objekte dieser Art erben den Eintrag
pub(super) fn inherited_type(ace: &[u8]) -> Option<&[u8]> {
    if !matches!(ace[0], 5..=8 | 11 | 12 | 15 | 16) || ace.len() < 12 || dword(ace, 8) & 2 == 0 {
        return None;
    }
    let at = 12 + 16 * (dword(ace, 8) & 1) as usize;
    ace.get(at..at + 16)
}

/// Für wen und in welcher Lage die Einträge umgerechnet werden
struct Target<'a> {
    container: bool,
    /// Geerbte Einträge als geerbt kennzeichnen (SEF_*_AUTO_INHERIT)
    mark: bool,
    types: &'a [[u8; 16]],
    mapping: [u32; 4],
    owner: &'a [u8],
    group: &'a [u8],
}

/// Ersetzt allgemeine Rechte und die Platzhalter CREATOR OWNER und CREATOR GROUP
fn mapped(ace: &[u8], t: &Target) -> Ace {
    let mut a = ace.to_vec();
    let Some(at) = sid_at(ace) else { return a };
    let mask = dword(ace, 4);
    let mut new = mask & 0x0FFF_FFFF;
    for (bit, rights) in GENERIC.iter().zip(t.mapping) {
        if mask & bit != 0 {
            new |= rights;
        }
    }
    a[4..8].copy_from_slice(&new.to_le_bytes());
    let end = at + 8 + 4 * ace[at + 1] as usize;
    let creator = |rid| ace[at..end] == sid_bytes(3, &[rid])[..];
    let real = if creator(0) {
        t.owner
    } else if creator(1) {
        t.group
    } else {
        return a;
    };
    let rest = a.split_off(end);
    a.truncate(at);
    a.extend(real);
    a.extend(rest);
    let n = a.len() as u16;
    a[2..4].copy_from_slice(&n.to_le_bytes());
    a
}
fn with_flags(mut ace: Ace, inheritance: u8) -> Ace {
    ace[1] = ace[1] & !INHERIT_BITS | inheritance;
    ace
}
/// Ein wirksamer Eintrag, der auch weitervererbt wird: Enthält er etwas Allgemeines, braucht es zwei Einträge,
/// einen ausgerechneten für das Objekt selbst und den unveränderten für alles darunter
fn effective(ace: &[u8], pass_on: u8, mark: u8, t: &Target, out: &mut Vec<Ace>) {
    let own = mapped(ace, t);
    if pass_on == 0 || own == ace {
        out.push(with_flags(own, pass_on | mark));
        return;
    }
    out.push(with_flags(own, mark));
    out.push(with_flags(ace.to_vec(), pass_on | INHERIT_ONLY | mark));
}
/// Was ein Eintrag des übergeordneten Objekts beim neuen Objekt bewirkt
fn inherit(ace: &[u8], t: &Target, out: &mut Vec<Ace>) {
    let f = ace[1];
    let mark = if t.mark { INHERITED } else { 0 };
    let mine = inherited_type(ace).is_none_or(|g| t.types.iter().any(|x| x == g));
    if !t.container {
        if f & OBJECT_INHERIT != 0 && mine {
            effective(ace, 0, mark, t, out);
        }
        return;
    }
    let pass_on = if f & NO_PROPAGATE != 0 { 0 } else { f & (OBJECT_INHERIT | CONTAINER_INHERIT) };
    if f & CONTAINER_INHERIT != 0 && mine {
        effective(ace, pass_on, mark, t, out);
    } else if pass_on != 0 {
        out.push(with_flags(ace.to_vec(), pass_on | INHERIT_ONLY | mark));
    }
}
/// Ein Eintrag, der ausdrücklich für das Objekt angegeben ist. Er gilt auch nach dem Aufteilen nicht als geerbt, sonst
/// würde ihn das nächste Setzen der Rechte für einen Eintrag des Elternobjekts halten.
fn explicit(ace: &[u8], t: &Target, out: &mut Vec<Ace>) {
    let f = ace[1];
    let mark = f & INHERITED;
    if f & INHERIT_ONLY != 0 {
        if t.container {
            out.push(ace.to_vec());
        }
        return;
    }
    let pass_on = if t.container { f & (OBJECT_INHERIT | CONTAINER_INHERIT | NO_PROPAGATE) } else { 0 };
    effective(ace, pass_on, mark, t, out);
}

/// Teile einer Sicherheitsbeschreibung, unabhängig von der Bauart
#[derive(Default)]
pub(super) struct Parts {
    pub control: u16,
    pub owner: Option<Vec<u8>>,
    pub group: Option<Vec<u8>>,
    /// SACL und DACL: Kopf (Revision) und Einträge; vorhanden, aber None heißt „NULL-ACL“
    pub acl: [Option<(u8, Vec<Ace>)>; 2],
}
pub(super) const SACL: usize = 0;
pub(super) const DACL: usize = 1;
/// Steuerbits der SACL liegen je zwei bzw. eine Stelle neben denen der DACL
fn present(which: usize) -> u16 {
    [SE_SACL_PRESENT, SE_DACL_PRESENT][which]
}
fn defaulted(which: usize) -> u16 {
    [SE_SACL_DEFAULTED, SE_DACL_DEFAULTED][which]
}
impl Parts {
    pub(super) unsafe fn read(sd: *mut u8) -> Result<Parts, u32> {
        if sd.is_null() {
            return Ok(Parts::default());
        }
        if *sd != 1 {
            return Err(ERROR_INVALID_SECURITY_DESCR);
        }
        let sid = |slot| match descriptor_part(sd, slot) {
            0 => Ok(None),
            p if valid_sid(p as *const u8) => Ok(Some(std::slice::from_raw_parts(p as *const u8, sid_len(p as *const u8)).to_vec())),
            _ => Err(ERROR_INVALID_SECURITY_DESCR),
        };
        let control = sd_control(sd);
        let acl = |which: usize| match descriptor_part(sd, 2 + which) {
            _ if control & present(which) == 0 => Ok(None),
            0 => Ok(None),
            p => read_acl(std::slice::from_raw_parts(p as *const u8, part_len(p, 2 + which))).map(Some),
        };
        Ok(Parts { control, owner: sid(0)?, group: sid(1)?, acl: [acl(SACL)?, acl(DACL)?] })
    }
    pub(super) fn has(&self, which: usize) -> bool {
        self.control & present(which) != 0
    }
    /// Selbstbezogene Fassung
    pub(super) fn build(&self) -> Result<Vec<u8>, u32> {
        let mut b = vec![0u8; 20];
        b[0] = 1;
        b[2..4].copy_from_slice(&(self.control | SE_SELF_RELATIVE).to_le_bytes());
        let mut acls = Vec::new();
        for (which, acl) in self.acl.iter().enumerate() {
            acls.push(match acl {
                Some(a) if self.has(which) => Some(write_acl(a)?),
                _ => None,
            });
        }
        let dacl = acls.pop().flatten();
        let sacl = acls.pop().flatten();
        for (i, part) in [&self.owner, &self.group, &sacl, &dacl].into_iter().enumerate() {
            if let Some(p) = part {
                let at = b.len() as u32;
                b[4 + 4 * i..8 + 4 * i].copy_from_slice(&at.to_le_bytes());
                b.extend(p);
                b.resize(b.len().next_multiple_of(4), 0);
            }
        }
        Ok(b)
    }
}
fn read_acl(b: &[u8]) -> Result<(u8, Vec<Ace>), u32> {
    if b.len() < 8 || !(2..=4).contains(&b[0]) {
        return Err(ERROR_INVALID_ACL);
    }
    let (mut at, mut aces) = (8, Vec::new());
    for _ in 0..word(b, 4) {
        let n = if at + 8 <= b.len() { word(b, at + 2) } else { 0 };
        if n < 8 || at + n > b.len() {
            return Err(ERROR_INVALID_ACL);
        }
        aces.push(b[at..at + n].to_vec());
        at += n;
    }
    Ok((b[0], aces))
}
fn write_acl((rev, aces): &(u8, Vec<Ace>)) -> Result<Vec<u8>, u32> {
    let size = u16::try_from(8 + aces.iter().map(Vec::len).sum::<usize>()).map_err(|_| ERROR_ALLOTTED_SPACE_EXCEEDED)?;
    let mut b = vec![*rev, 0];
    b.extend(size.to_le_bytes());
    b.extend((aces.len() as u16).to_le_bytes());
    b.extend([0, 0]);
    aces.iter().for_each(|a| b.extend(a));
    Ok(b)
}

/// Rechteliste, die das Token für neue Objekte vorgibt: alles für den Benutzer und das System
fn token_dacl() -> (u8, Vec<Ace>) {
    let full = |sid: Vec<u8>| {
        let mut a = vec![0u8, 0];
        a.extend((8 + sid.len() as u16).to_le_bytes());
        a.extend(GENERIC[3].to_le_bytes());
        a.extend(sid);
        a
    };
    (2, vec![full(user_sid()), full(sid_bytes(5, &[18]))])
}
/// Hauptgruppe des Benutzers: die Domänen-Benutzer (RID 513) seines Rechners
fn token_group() -> Vec<u8> {
    let mut s = user_sid();
    let n = s.len();
    s[n - 4..].copy_from_slice(&513u32.to_le_bytes());
    s
}
/// Besitzer darf nur werden, wer das Token selbst ist oder als Gruppe darin steht
fn may_own(sid: &[u8]) -> bool {
    sid == user_sid() || groups().iter().any(|(g, a)| g == sid && a & SE_GROUP_ENABLED != 0)
}

/// Beschreibung eines neuen Objekts aus der des Elternobjekts und den Angaben des Erstellers
fn derive(
    parent: &Parts,
    creator: &Parts,
    types: &[[u8; 16]],
    container: bool,
    flags: u32,
    token: bool,
    mapping: [u32; 4],
) -> Result<Parts, u32> {
    let needs_token = flags & SEF_AVOID_PRIVILEGE_CHECK == 0 || flags & SEF_AVOID_OWNER_CHECK == 0;
    if needs_token && !token {
        return Err(ERROR_NO_TOKEN);
    }
    if creator.has(SACL) && flags & SEF_AVOID_PRIVILEGE_CHECK == 0 && !is_admin() {
        return Err(ERROR_PRIVILEGE_NOT_HELD);
    }
    let pick = |own: &Option<Vec<u8>>, up: &Option<Vec<u8>>, bit: u32, token: fn() -> Vec<u8>| {
        own.clone().or_else(|| if flags & bit != 0 { up.clone() } else { None }).unwrap_or_else(token)
    };
    let owner = pick(&creator.owner, &parent.owner, SEF_DEFAULT_OWNER_FROM_PARENT, user_sid);
    let group = pick(&creator.group, &parent.group, SEF_DEFAULT_GROUP_FROM_PARENT, token_group);
    if flags & SEF_AVOID_OWNER_CHECK == 0 && !may_own(&owner) {
        return Err(ERROR_INVALID_OWNER);
    }
    let mut new = Parts::default();
    for which in [SACL, DACL] {
        // SACL und DACL haben dieselben Schalter, bei der SACL jeweils eine Stelle weiter links
        let shift = 1 - which as u32;
        let auto = flags & (SEF_DACL_AUTO_INHERIT << shift) != 0;
        let protected = creator.control & (SE_DACL_PROTECTED << shift);
        let t = Target { container, mark: auto, types, mapping, owner: &owner, group: &group };
        let mut inherited = Vec::new();
        let parent_acl = parent.acl[which].as_ref().filter(|_| protected == 0);
        for a in parent_acl.iter().flat_map(|a| &a.1) {
            inherit(a, &t, &mut inherited);
        }
        let by_type = parent_acl.iter().flat_map(|a| &a.1).any(|a| inherited_type(a).is_some_and(|g| types.iter().any(|x| x == g)));
        // Eine bloße Vorgabe weicht geerbten Einträgen
        let only_default = creator.control & defaulted(which) != 0 && !auto && !inherited.is_empty()
            || flags & SEF_DEFAULT_DESCRIPTOR_FOR_OBJECT != 0 && by_type;
        let given = creator.has(which) && !only_default;
        let mut rev = parent_acl.map_or(2, |a| a.0);
        let mut aces = Vec::new();
        if given {
            let Some((r, own)) = &creator.acl[which] else {
                // NULL-Liste: jeder darf alles, daran ändert auch Vererbung nichts
                new.control |= present(which) | protected;
                continue;
            };
            rev = rev.max(*r);
            for a in own.iter().filter(|a| !auto || protected != 0 || a[1] & INHERITED == 0) {
                explicit(a, &t, &mut aces);
            }
        }
        // Ohne automatische Vererbung gilt entweder das Angegebene oder das Geerbte
        if auto || !given {
            aces.extend(inherited);
        }
        if auto {
            new.control |= SE_DACL_AUTO_INHERITED << shift;
        }
        if !given && aces.is_empty() {
            if which == SACL {
                continue;
            }
            let (r, own) = token_dacl();
            rev = r;
            own.iter().for_each(|a| explicit(a, &t, &mut aces));
            new.control |= defaulted(which);
        }
        new.control |= present(which) | protected;
        new.acl[which] = Some((rev, aces));
    }
    new.owner = Some(owner);
    new.group = Some(group);
    Ok(new)
}

/// Setzt einzelne Teile neu; geerbte Einträge bleiben bei automatischer Vererbung, wie sie sind
fn modify(old: Parts, change: &Parts, info: u32, flags: u32, token: bool, mapping: [u32; 4]) -> Result<Parts, u32> {
    let mut new = old;
    if info & 1 != 0 {
        let owner = change.owner.clone().ok_or(ERROR_INVALID_OWNER)?;
        if flags & SEF_AVOID_PRIVILEGE_CHECK == 0 {
            if !token {
                return Err(ERROR_NO_TOKEN);
            }
            if !may_own(&owner) {
                return Err(ERROR_INVALID_OWNER);
            }
        }
        new.owner = Some(owner);
    }
    if info & 2 != 0 {
        new.group = Some(change.group.clone().ok_or(1308u32)?); // ERROR_INVALID_PRIMARY_GROUP
    }
    let (owner, group) = (new.owner.clone().unwrap_or_default(), new.group.clone().unwrap_or_default());
    for (which, bit) in [(DACL, 4), (SACL, 8)] {
        if info & bit == 0 {
            continue;
        }
        let shift = 1 - which as u32;
        let auto = flags & (SEF_DACL_AUTO_INHERIT << shift) != 0;
        let guard = SE_DACL_PROTECTED << shift;
        let marks = present(which) | defaulted(which) | guard | SE_DACL_AUTO_INHERITED << shift;
        let (was, is) = (new.control & guard != 0, change.control & guard != 0);
        let old = new.acl[which].take();
        new.control &= !marks;
        new.control |= change.control & (present(which) | defaulted(which) | guard);
        if auto {
            new.control |= SE_DACL_AUTO_INHERITED << shift;
        }
        let Some((mut rev, own)) = change.acl[which].clone() else { continue };
        let merge = auto && !was && !is;
        let t = Target { container: true, mark: auto, types: &[], mapping, owner: &owner, group: &group };
        let mut aces = Vec::new();
        for mut a in own {
            if merge && a[1] & INHERITED != 0 {
                continue;
            }
            if auto && is {
                a[1] &= !INHERITED;
            }
            explicit(&a, &t, &mut aces);
        }
        if let (true, Some((r, list))) = (merge, old) {
            rev = rev.max(r);
            aces.extend(list.into_iter().filter(|a| a[1] & INHERITED != 0));
        }
        new.acl[which] = Some((rev, aces));
    }
    Ok(new)
}

unsafe fn read_mapping(p: *const u32) -> Result<[u32; 4], u32> {
    if p.is_null() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    Ok(std::array::from_fn(|i| p.add(i).read_unaligned()))
}
unsafe fn has_token(h: usize) -> Result<bool, u32> {
    if h != 0 && !is_token(h) {
        return Err(ERROR_INVALID_HANDLE);
    }
    Ok(h != 0)
}
/// Legt das Ergebnis im Prozess-Heap ab, wie es die Dokumentation für diese Beschreibungen verlangt
unsafe fn store(sd: &Parts, out: *mut u8) -> Result<(), u32> {
    let b = sd.build()?;
    let p = crate::win::heap::malloc(b.len());
    if p.is_null() {
        return Err(8); // ERROR_NOT_ENOUGH_MEMORY
    }
    std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
    wow::put_ptr(out, p as usize);
    Ok(())
}
fn answer(r: Result<(), u32>) -> Bool {
    match r {
        Ok(()) => TRUE,
        Err(e) => {
            teb::set_last_error(e);
            FALSE
        }
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn create(
    parent: *mut u8,
    creator: *mut u8,
    out: *mut u8,
    types: &[[u8; 16]],
    container: Bool,
    flags: u32,
    token: usize,
    mapping: *const u32,
) -> Bool {
    if out.is_null() {
        return answer(Err(ERROR_INVALID_PARAMETER));
    }
    let make = || {
        let (p, c) = (Parts::read(parent)?, Parts::read(creator)?);
        store(&derive(&p, &c, types, container != 0, flags, has_token(token)?, read_mapping(mapping)?)?, out)
    };
    answer(make())
}
unsafe extern "win64" fn CreatePrivateObjectSecurity(
    parent: *mut u8,
    creator: *mut u8,
    out: *mut u8,
    container: Bool,
    token: usize,
    mapping: *const u32,
) -> Bool {
    create(parent, creator, out, &[], container, 0, token, mapping)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn CreatePrivateObjectSecurityEx(
    parent: *mut u8,
    creator: *mut u8,
    out: *mut u8,
    kind: *const [u8; 16],
    container: Bool,
    flags: u32,
    token: usize,
    mapping: *const u32,
) -> Bool {
    let types: Vec<[u8; 16]> = if kind.is_null() { Vec::new() } else { vec![kind.read_unaligned()] };
    create(parent, creator, out, &types, container, flags, token, mapping)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn CreatePrivateObjectSecurityWithMultipleInheritance(
    parent: *mut u8,
    creator: *mut u8,
    out: *mut u8,
    kinds: *const u8,
    count: u32,
    container: Bool,
    flags: u32,
    token: usize,
    mapping: *const u32,
) -> Bool {
    let n = if kinds.is_null() { 0 } else { count as usize };
    let list = (0..n).map(|i| wow::get_ptr(kinds.add(i * wow::ptr_size())) as *const [u8; 16]);
    let types: Vec<[u8; 16]> = list.filter(|p| !p.is_null()).map(|p| p.read_unaligned()).collect();
    create(parent, creator, out, &types, container, flags, token, mapping)
}
unsafe extern "win64" fn SetPrivateObjectSecurityEx(
    info: u32,
    change: *mut u8,
    object: *mut u8,
    flags: u32,
    mapping: *const u32,
    token: usize,
) -> Bool {
    if object.is_null() || change.is_null() || wow::get_ptr(object) == 0 {
        return answer(Err(ERROR_INVALID_PARAMETER));
    }
    let old = wow::get_ptr(object) as *mut u8;
    let make = || {
        let (o, c) = (Parts::read(old)?, Parts::read(change)?);
        store(&modify(o, &c, info, flags, has_token(token)?, read_mapping(mapping)?)?, object)?;
        crate::win::heap::free(old);
        Ok(())
    };
    answer(make())
}
unsafe extern "win64" fn SetPrivateObjectSecurity(info: u32, change: *mut u8, object: *mut u8, mapping: *const u32, token: usize) -> Bool {
    SetPrivateObjectSecurityEx(info, change, object, 0, mapping, token)
}
unsafe extern "win64" fn DestroyPrivateObjectSecurity(object: *mut u8) -> Bool {
    if object.is_null() || wow::get_ptr(object) == 0 {
        return answer(Err(ERROR_INVALID_PARAMETER));
    }
    crate::win::heap::free(wow::get_ptr(object) as *mut u8);
    wow::put_ptr(object, 0);
    TRUE
}

pub fn exports() -> crate::win::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        CreatePrivateObjectSecurity,
        CreatePrivateObjectSecurityEx,
        CreatePrivateObjectSecurityWithMultipleInheritance,
        DestroyPrivateObjectSecurity,
        SetPrivateObjectSecurity,
        SetPrivateObjectSecurityEx,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u32; 4] = [0x20019, 0x20006, 0x20019, 0xF003F];

    fn ace(flags: u8, mask: u32, sid: &[u8]) -> Ace {
        let mut a = vec![0, flags];
        a.extend((8 + sid.len() as u16).to_le_bytes());
        a.extend(mask.to_le_bytes());
        a.extend(sid);
        a
    }
    fn with_dacl(control: u16, aces: Vec<Ace>) -> Parts {
        let mut p = Parts { control: SE_DACL_PRESENT | control, ..Parts::default() };
        p.acl[DACL] = Some((2, aces));
        p
    }
    fn dacl(p: &Parts) -> Vec<(u8, u32, usize)> {
        p.acl[DACL].as_ref().unwrap().1.iter().map(|a| (a[1], dword(a, 4), a.len())).collect()
    }

    #[test]
    fn creator_owner_is_split_for_containers() {
        let system = sid_bytes(5, &[18]);
        let up = with_dacl(0, vec![ace(3, GENERIC[3], &sid_bytes(3, &[0])), ace(2, 0xF003F, &system), ace(0, 1, &system)]);
        let me = user_sid().len() + 8;
        let new = derive(&up, &Parts::default(), &[], true, 1, true, KEY).unwrap();
        // eigener Eintrag für den Benutzer, Vorlage für alles darunter, SYSTEM; der nicht vererbbare fehlt
        assert_eq!(dacl(&new), [(0x10, 0xF003F, me), (0x1B, GENERIC[3], 20), (0x12, 0xF003F, 20)]);
        assert_eq!(new.control, SE_DACL_PRESENT | SE_DACL_AUTO_INHERITED);
        // Kein Behälter: nur was Objekte erben, und nichts davon geht weiter
        let leaf = derive(&up, &Parts::default(), &[], false, 0, true, KEY).unwrap();
        assert_eq!(dacl(&leaf), [(0, 0xF003F, me)]);
        // Geschützt: nichts geerbt
        let own = with_dacl(SE_DACL_PROTECTED, vec![ace(0, GENERIC[0], &system)]);
        assert_eq!(dacl(&derive(&up, &own, &[], true, 1, true, KEY).unwrap()), [(0, 0x20019, 20)]);
        // Ohne alles gilt die Vorgabe des Tokens
        let none = derive(&Parts::default(), &Parts::default(), &[], true, 0, true, KEY).unwrap();
        assert_eq!(dacl(&none), [(0, 0xF003F, me), (0, 0xF003F, 20)]);
        assert_eq!(derive(&up, &own, &[], true, 1, false, KEY).err(), Some(ERROR_NO_TOKEN));
    }

    #[test]
    fn setting_rights_keeps_inherited_entries() {
        let system = sid_bytes(5, &[18]);
        let mut old = with_dacl(0, vec![ace(0, 1, &system), ace(0x10, 2, &system)]);
        old.owner = Some(user_sid());
        let change = with_dacl(0, vec![ace(0, GENERIC[0], &system), ace(0x10, 8, &system)]);
        let new = modify(old, &change, 4, 1, true, KEY).unwrap();
        assert_eq!(dacl(&new), [(0, 0x20019, 20), (0x10, 2, 20)]);
        // Schutz einschalten: die alten Einträge fallen weg, geerbte werden zu eigenen
        let guard = with_dacl(SE_DACL_PROTECTED, vec![ace(0x10, 8, &system)]);
        let new = modify(new, &guard, 4, 1, true, KEY).unwrap();
        assert_eq!(dacl(&new), [(0, 8, 20)]);
        assert_eq!(new.owner, Some(user_sid()));
        let mut stranger = Parts::default();
        stranger.owner = Some(sid_bytes(5, &[21, 1, 2, 3, 4]));
        assert_eq!(modify(new, &stranger, 1, 0, true, KEY).err(), Some(ERROR_INVALID_OWNER));
    }
}
