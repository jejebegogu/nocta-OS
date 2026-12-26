//! Sicherheitsbeschreibungen als Text (SDDL) lesen und schreiben.
//!
//! Quellen: Microsoft-Dokumentation „Security Descriptor String Format“, „ACE Strings“, „SID Strings“,
//! „ConvertStringSecurityDescriptorToSecurityDescriptor“ und „ConvertSecurityDescriptorToStringSecurityDescriptor“.
//! Einträge mit Bedingungen oder Ressourcenattributen (XA, XD, XU, ZA, RA) werden abgelehnt.

use super::private::{dword, inherited_type, object_type, sid_at, Ace, Parts, DACL, SACL};
use super::*;

const ERROR_INVALID_ACL: u32 = 1336;
const ERROR_NOT_SUPPORTED: u32 = 50;

const ACE_TYPES: [(&str, u8); 12] =
    [("A", 0), ("D", 1), ("AU", 2), ("AL", 3), ("OA", 5), ("OD", 6), ("OU", 7), ("OL", 8), ("ML", 17), ("SP", 19), ("TL", 20), ("FL", 21)];
/// Einträge, deren Zusatzteil hier nicht übersetzt wird
const CONDITIONAL: [&str; 5] = ["XA", "XD", "XU", "ZA", "RA"];
const ACE_FLAGS: [(&str, u32); 7] = [("OI", 1), ("CI", 2), ("NP", 4), ("IO", 8), ("ID", 0x10), ("SA", 0x40), ("FA", 0x80)];
/// Zusammengesetzte Rechte stehen vorn, damit sie beim Schreiben zuerst passen
const RIGHTS: [(&str, u32); 25] = [
    ("FA", 0x1F01FF),
    ("FR", 0x120089),
    ("FW", 0x120116),
    ("FX", 0x1200A0),
    ("KA", 0xF003F),
    ("KR", 0x20019),
    ("KW", 0x20006),
    ("KX", 0x20019),
    ("GA", 0x1000_0000),
    ("GR", 0x8000_0000),
    ("GW", 0x4000_0000),
    ("GX", 0x2000_0000),
    ("CC", 0x1),
    ("DC", 0x2),
    ("LC", 0x4),
    ("SW", 0x8),
    ("RP", 0x10),
    ("WP", 0x20),
    ("DT", 0x40),
    ("LO", 0x80),
    ("CR", 0x100),
    ("SD", 0x10000),
    ("RC", 0x20000),
    ("WD", 0x40000),
    ("WO", 0x80000),
];
/// Bei Verbindlichkeitsstufen haben die Rechte eigene Namen
const LABEL_RIGHTS: [(&str, u32); 3] = [("NW", 1), ("NR", 2), ("NX", 4)];

/// Zerlegt aneinandergereihte Kürzel aus je zwei Buchstaben
fn codes(s: &str, table: &[(&str, u32)]) -> Option<u32> {
    let mut v = 0;
    let mut rest = s;
    while !rest.is_empty() {
        let head = rest.get(..2)?;
        v |= table.iter().find(|(k, _)| k.eq_ignore_ascii_case(head))?.1;
        rest = &rest[2..];
    }
    Some(v)
}
fn number(s: &str) -> Option<u32> {
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => u32::from_str_radix(h, 16).ok(),
        None if s.len() > 1 && s.starts_with('0') => u32::from_str_radix(&s[1..], 8).ok(),
        None => s.parse().ok(),
    }
}
fn parse_ace(s: &str) -> Result<Ace, u32> {
    let f: Vec<&str> = s.split(';').map(str::trim).collect();
    if CONDITIONAL.iter().any(|k| k.eq_ignore_ascii_case(f[0])) {
        eprintln!("nocta-pe: SDDL: Eintrag ({s}) mit Bedingung wird nicht unterstützt (KI-PE-015)");
        return Err(ERROR_NOT_SUPPORTED);
    }
    let make = || {
        let [kind, flags, rights, object, inherited, sid] = f[..] else { return None };
        let kind = ACE_TYPES.iter().find(|(k, _)| k.eq_ignore_ascii_case(kind))?.1;
        let mut a = vec![kind, codes(flags, &ACE_FLAGS)? as u8, 0, 0];
        let table = if kind == 17 { &LABEL_RIGHTS[..] } else { &RIGHTS[..] };
        a.extend(number(rights).or_else(|| codes(rights, table))?.to_le_bytes());
        let guid = |g: &str| crate::win::ole32::parse_guid(&format!("{{{g}}}"));
        if (5..=8).contains(&kind) {
            a.extend((!object.is_empty() as u32 | (!inherited.is_empty() as u32) << 1).to_le_bytes());
            for g in [object, inherited].into_iter().filter(|g| !g.is_empty()) {
                a.extend(guid(g)?);
            }
        } else if !object.is_empty() || !inherited.is_empty() {
            return None;
        }
        a.extend(parse_sid(sid)?);
        let n = a.len() as u16;
        a[2..4].copy_from_slice(&n.to_le_bytes());
        Some(a)
    };
    make().ok_or(ERROR_INVALID_ACL)
}
/// Kennungen der Liste (P, AR, AI) und danach die Einträge
fn parse_acl(s: &str, which: usize, p: &mut Parts) -> Result<(), u32> {
    let shift = 1 - which as u32;
    p.control |= [SE_SACL_PRESENT, SE_DACL_PRESENT][which];
    let open = s.find('(').unwrap_or(s.len());
    let mut head = s[..open].trim().to_ascii_uppercase();
    let null = head.contains("NO_ACCESS_CONTROL");
    head = head.replace("NO_ACCESS_CONTROL", "");
    let mut head = head.as_str();
    while !head.is_empty() {
        let (bit, n) = match head {
            h if h.starts_with("AR") => (0x100, 2),
            h if h.starts_with("AI") => (0x400, 2),
            h if h.starts_with('P') => (0x1000, 1),
            _ => return Err(ERROR_INVALID_ACL),
        };
        p.control |= bit << shift;
        head = head[n..].trim_start();
    }
    let mut rest = s[open..].trim();
    if null {
        return if rest.is_empty() { Ok(()) } else { Err(ERROR_INVALID_ACL) };
    }
    let mut aces = Vec::new();
    while !rest.is_empty() {
        // Bedingungen enthalten selbst Klammern; der Eintrag endet bei der passenden
        let mut depth = 0;
        let end = rest.char_indices().find_map(|(i, c)| {
            depth += (c == '(') as i32 - (c == ')') as i32;
            (depth <= 0).then_some(i)
        });
        let end = end.filter(|_| rest.starts_with('(')).ok_or(ERROR_INVALID_ACL)?;
        aces.push(parse_ace(&rest[1..end])?);
        rest = rest[end + 1..].trim_start();
    }
    // Einträge für bestimmte Objektarten gibt es erst ab Revision 4
    let rev = if aces.iter().any(|a| (5..=8).contains(&a[0])) { 4 } else { 2 };
    p.acl[which] = Some((rev, aces));
    Ok(())
}
fn parse(s: &str) -> Result<Parts, u32> {
    // Jeder Teil beginnt mit einem Buchstaben und Doppelpunkt; in Klammern zählt keiner
    let (mut depth, mut starts) = (0, Vec::new());
    for (i, c) in s.char_indices() {
        depth += (c == '(') as i32 - (c == ')') as i32;
        if c == ':' && depth == 0 {
            starts.push(i.checked_sub(1).filter(|&k| s.is_char_boundary(k)).ok_or(ERROR_INVALID_ACL)?);
        }
    }
    if starts.first().map_or(!s.trim().is_empty(), |&f| !s[..f].trim().is_empty()) {
        return Err(ERROR_INVALID_ACL);
    }
    let mut p = Parts::default();
    for (i, &at) in starts.iter().enumerate() {
        let body = s.get(at + 2..starts.get(i + 1).copied().unwrap_or(s.len())).ok_or(ERROR_INVALID_ACL)?;
        let sid = || parse_sid(body.trim()).ok_or(ERROR_INVALID_SID);
        match s.as_bytes()[at].to_ascii_uppercase() {
            b'O' if p.owner.is_none() => p.owner = Some(sid()?),
            b'G' if p.group.is_none() => p.group = Some(sid()?),
            b'D' if !p.has(DACL) => parse_acl(body, DACL, &mut p)?,
            b'S' if !p.has(SACL) => parse_acl(body, SACL, &mut p)?,
            _ => return Err(ERROR_INVALID_ACL),
        }
    }
    Ok(p)
}

fn sid_text(sid: &[u8]) -> String {
    if let Some((k, ..)) = SHORT_SIDS.iter().find(|(_, auth, subs)| sid_bytes(*auth, subs) == sid) {
        return k.to_string();
    }
    // SAFETY: vollständige SID aus einer geprüften Beschreibung
    unsafe { sid_string(sid.as_ptr()) }
}
fn rights_text(mask: u32, label: bool) -> String {
    let table = if label { &LABEL_RIGHTS[..] } else { &RIGHTS[..] };
    if !label {
        if let Some((k, _)) = table[..8].iter().find(|(_, v)| *v == mask) {
            return k.to_string();
        }
    }
    let single = if label { table } else { &table[8..] };
    let (mut left, mut s) = (mask, String::new());
    for (k, v) in single {
        if left & v != 0 {
            left &= !v;
            s += k;
        }
    }
    if left != 0 {
        return format!("{mask:#x}");
    }
    s
}
fn ace_text(a: &[u8]) -> Result<String, u32> {
    let kind = ACE_TYPES.iter().find(|(_, t)| *t == a[0]).ok_or(ERROR_NOT_SUPPORTED)?.0;
    let at = sid_at(a).ok_or(ERROR_INVALID_ACL)?;
    let flags: String = ACE_FLAGS.iter().filter(|(_, v)| a[1] as u32 & v != 0).map(|(k, _)| *k).collect();
    let guid = |g: Option<&[u8]>| {
        g.map_or(String::new(), |g| crate::win::ole32::guid_string(g.as_ptr()).trim_matches(['{', '}']).to_ascii_lowercase())
    };
    let rights = rights_text(dword(a, 4), a[0] == 17);
    let sid = sid_text(&a[at..at + 8 + 4 * a[at + 1] as usize]);
    Ok(format!("({kind};{flags};{rights};{};{};{sid})", guid(object_type(a)), guid(inherited_type(a))))
}
/// `info` wählt die Teile aus (OWNER 1, GROUP 2, DACL 4, SACL 8 samt Verbindlichkeitsstufe 0x10)
fn text(p: &Parts, info: u32) -> Result<String, u32> {
    let mut s = String::new();
    for (bit, name, sid) in [(1, "O:", &p.owner), (2, "G:", &p.group)] {
        if let (true, Some(sid)) = (info & bit != 0, sid) {
            s += name;
            s += &sid_text(sid);
        }
    }
    for (bits, name, which) in [(4, "D:", DACL), (0x18, "S:", SACL)] {
        if info & bits == 0 || !p.has(which) {
            continue;
        }
        let shift = 1 - which as u32;
        s += name;
        for (bit, k) in [(0x1000u16, "P"), (0x100, "AR"), (0x400, "AI")] {
            if p.control & (bit << shift) != 0 {
                s += k;
            }
        }
        match &p.acl[which] {
            None => s += "NO_ACCESS_CONTROL",
            Some((_, aces)) => {
                for a in aces {
                    // Stufen und Überwachung stehen beide in der SACL und lassen sich einzeln abfragen
                    let wanted = if a[0] == 17 { 0x10 } else { bits & !0x10 };
                    if info & wanted != 0 {
                        s += &ace_text(a)?;
                    }
                }
            }
        }
    }
    Ok(s)
}

unsafe fn from_text(s: Option<String>, rev: u32, out: *mut u8, size: *mut u32) -> Bool {
    let r = match s {
        Some(s) if !out.is_null() && rev == 1 => parse(&s).and_then(|p| p.build()),
        Some(_) if !out.is_null() => Err(1305), // ERROR_UNKNOWN_REVISION
        _ => Err(ERROR_INVALID_PARAMETER),
    };
    let b = match r {
        Ok(b) => b,
        Err(e) => {
            teb::set_last_error(e);
            return FALSE;
        }
    };
    // Der Aufrufer gibt den Speicher mit LocalFree zurück
    let p = crate::win::heap::malloc(b.len());
    std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
    wow::put_ptr(out, p as usize);
    if !size.is_null() {
        size.write_unaligned(b.len() as u32);
    }
    TRUE
}
unsafe extern "win64" fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
    sddl: *const u16,
    rev: u32,
    out: *mut u8,
    size: *mut u32,
) -> Bool {
    from_text(crate::win::fs::str_w(sddl), rev, out, size)
}
unsafe extern "win64" fn ConvertStringSecurityDescriptorToSecurityDescriptorA(
    sddl: *const u8,
    rev: u32,
    out: *mut u8,
    size: *mut u32,
) -> Bool {
    from_text(crate::win::fs::str_a(sddl), rev, out, size)
}
unsafe fn to_text(sd: *mut u8, rev: u32, info: u32, out: *mut u8, chars: *mut u32, wide: bool) -> Bool {
    let r = if sd.is_null() || out.is_null() {
        Err(ERROR_INVALID_PARAMETER)
    } else if rev != 1 {
        Err(1305) // ERROR_UNKNOWN_REVISION
    } else {
        Parts::read(sd).and_then(|p| text(&p, info))
    };
    let s = match r {
        Ok(s) => s,
        Err(e) => {
            teb::set_last_error(e);
            return FALSE;
        }
    };
    // Reines ASCII: ein Zeichen je Byte, in der breiten Fassung zwei Bytes
    let step = 1 + wide as usize;
    let p = crate::win::heap::calloc(s.len() + 1, step);
    s.bytes().enumerate().for_each(|(i, b)| p.add(i * step).write(b));
    wow::put_ptr(out, p as usize);
    if !chars.is_null() {
        chars.write_unaligned(s.len() as u32 + 1);
    }
    TRUE
}
unsafe extern "win64" fn ConvertSecurityDescriptorToStringSecurityDescriptorW(
    sd: *mut u8,
    rev: u32,
    info: u32,
    out: *mut u8,
    chars: *mut u32,
) -> Bool {
    to_text(sd, rev, info, out, chars, true)
}
unsafe extern "win64" fn ConvertSecurityDescriptorToStringSecurityDescriptorA(
    sd: *mut u8,
    rev: u32,
    info: u32,
    out: *mut u8,
    chars: *mut u32,
) -> Bool {
    to_text(sd, rev, info, out, chars, false)
}

pub fn exports() -> crate::win::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        ConvertSecurityDescriptorToStringSecurityDescriptorA,
        ConvertSecurityDescriptorToStringSecurityDescriptorW,
        ConvertStringSecurityDescriptorToSecurityDescriptorA,
        ConvertStringSecurityDescriptorToSecurityDescriptorW,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_survives_the_round_trip() {
        for s in [
            "O:BAG:SYD:PAI(A;OICI;FA;;;SY)(D;IO;GRGX;;;WD)(A;ID;0x1200a9;;;S-1-5-21-1-2-3-1001)",
            "D:NO_ACCESS_CONTROL",
            "D:",
            "D:(OA;CI;CCDC;aaaaaaaa-0000-1111-2222-bbbbbbbbbbbb;;AO)(OA;;RP;;bbbbbbbb-1111-2222-3333-cccccccccccc;PS)",
            "S:AR(AU;SAFA;SDWDWO;;;WD)(ML;;NWNR;;;LW)",
        ] {
            assert_eq!(text(&parse(s).unwrap(), 0x1F).unwrap(), s);
        }
        // Beispiel aus „ACE Strings“
        let p = parse("D:(A;;RPWPCCDCLCSWRCWDWOGA;;;S-1-1-0)").unwrap();
        assert_eq!(dword(&p.acl[DACL].as_ref().unwrap().1[0], 4), 0x100E_003F);
        assert_eq!(p.build().unwrap().len(), 20 + 8 + 20);
        assert_eq!(text(&parse("S:(AU;SA;GA;;;WD)(ML;;NW;;;ME)").unwrap(), 0x10).unwrap(), "S:(ML;;NW;;;ME)");
        assert!(parse("").is_ok());
        for bad in ["D", "X:BA", "D:(A;;GA;;;BA", "D:(A;;QQ;;;BA)", "D:(A;;GA;;BA)", "O:??", "D:Z", "D:D:"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert_eq!(parse("D:(XA;;FX;;;WD;(@User.Title==\"PM\"))").err(), Some(ERROR_NOT_SUPPORTED));
    }
}
