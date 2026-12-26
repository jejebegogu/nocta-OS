#![allow(non_snake_case)]
//! Zeichenketten aus ntdll (`UNICODE_STRING`): anlegen, vergleichen, kopieren, Zahlen schreiben und Namen
//! gegen Muster mit Platzhaltern prüfen.
//!
//! Quellen: Microsoft-Dokumentation „RtlInitUnicodeString“, „RtlFreeUnicodeString“, „RtlCompareUnicodeString“,
//! „RtlEqualUnicodeString“, „RtlPrefixUnicodeString“, „RtlCopyUnicodeString“, „RtlIntegerToUnicodeString“ und
//! „RtlIsNameInExpression“ (Bedeutung von DOS_STAR, DOS_QM und DOS_DOT).

use super::{crtmath::towupper, heap, wstr_len};
use crate::wow;
use std::cmp::Ordering;

const STATUS_BUFFER_OVERFLOW: u32 = 0x8000_0005;
const STATUS_INVALID_PARAMETER: u32 = 0xC000_000D;

/// Zeichen einer UNICODE_STRING { Length (Bytes), MaximumLength, Buffer }
pub(super) unsafe fn units(us: *const u8) -> Vec<u16> {
    if us.is_null() {
        return Vec::new();
    }
    let n = (us as *const u16).read_unaligned() as usize / 2;
    let b = wow::get_ptr(us.add(wow::ptr_size())) as *const u16;
    (0..n).map(|i| b.add(i).read_unaligned()).collect()
}
pub(super) unsafe fn text(us: *const u8) -> String {
    String::from_utf16_lossy(&units(us))
}
pub(super) unsafe fn put_unicode(us: *mut u8, len: usize, max: usize, buf: usize) {
    (us as *mut u16).write_unaligned(len as u16);
    (us as *mut u16).add(1).write_unaligned(max as u16);
    wow::put_ptr(us.add(wow::ptr_size()), buf);
}
/// Füllt den vorhandenen Puffer; das Nullzeichen kommt dazu, wenn es noch passt. `false`: abgeschnitten
unsafe fn fill(us: *mut u8, s: &[u16]) -> bool {
    let max = (us as *const u16).add(1).read_unaligned() as usize / 2;
    let b = wow::get_ptr(us.add(wow::ptr_size())) as *mut u16;
    let n = s.len().min(max);
    for (i, &c) in s[..n].iter().enumerate() {
        b.add(i).write_unaligned(c);
    }
    if n < max {
        b.add(n).write_unaligned(0);
    }
    (us as *mut u16).write_unaligned(n as u16 * 2);
    n == s.len()
}

unsafe extern "win64" fn RtlInitUnicodeString(us: *mut u8, s: *const u16) {
    if s.is_null() {
        return put_unicode(us, 0, 0, 0);
    }
    // Die Längen sind 16 Bit breit; Windows kürzt auf 0xFFFC Bytes
    let n = (wstr_len(s) * 2).min(0xFFFC);
    put_unicode(us, n, n + 2, s as usize);
}
unsafe extern "win64" fn RtlFreeUnicodeString(us: *mut u8) {
    let b = wow::get_ptr(us.add(wow::ptr_size()));
    if b != 0 {
        heap::free(b as *mut u8);
        put_unicode(us, 0, 0, 0);
    }
}
unsafe extern "win64" fn RtlCopyUnicodeString(to: *mut u8, from: *const u8) {
    fill(to, &units(from));
}

fn order(a: &[u16], b: &[u16], ignore_case: bool) -> Ordering {
    if !ignore_case {
        return a.cmp(b);
    }
    a.iter().map(|&c| towupper(c)).cmp(b.iter().map(|&c| towupper(c)))
}
unsafe extern "win64" fn RtlCompareUnicodeString(a: *const u8, b: *const u8, ignore_case: u8) -> i32 {
    order(&units(a), &units(b), ignore_case != 0) as i32
}
unsafe extern "win64" fn RtlEqualUnicodeString(a: *const u8, b: *const u8, ignore_case: u8) -> u8 {
    order(&units(a), &units(b), ignore_case != 0).is_eq() as u8
}
/// Fängt `b` mit `a` an?
unsafe extern "win64" fn RtlPrefixUnicodeString(a: *const u8, b: *const u8, ignore_case: u8) -> u8 {
    let (a, b) = (units(a), units(b));
    b.get(..a.len()).is_some_and(|b| order(&a, b, ignore_case != 0).is_eq()) as u8
}

/// Ziffern zur Basis 2, 8, 10 oder 16 (0 meint 10), Buchstaben groß
fn digits(value: u32, base: u32) -> Option<String> {
    Some(match base {
        0 | 10 => format!("{value}"),
        2 => format!("{value:b}"),
        8 => format!("{value:o}"),
        16 => format!("{value:X}"),
        _ => return None,
    })
}
unsafe extern "win64" fn RtlIntegerToUnicodeString(value: u32, base: u32, us: *mut u8) -> u32 {
    let Some(d) = digits(value, base) else { return STATUS_INVALID_PARAMETER };
    let d: Vec<u16> = d.encode_utf16().collect();
    if ((us as *const u16).add(1).read_unaligned() as usize) < d.len() * 2 {
        return STATUS_BUFFER_OVERFLOW;
    }
    fill(us, &d);
    0
}

/// Prüft einen Namen gegen ein Muster, wie es Dateisysteme tun: `*` und `?`, dazu `<` (bis zum letzten
/// Punkt), `>` (ein Zeichen, vor einem Punkt oder am Ende auch keins) und `"` (ein Punkt oder das Ende).
fn in_expression(pattern: &[u16], name: &[u16]) -> bool {
    const DOT: u16 = b'.' as u16;
    let last_dot = name.iter().rposition(|&c| c == DOT);
    // Welche Stellen des Namens nach den bisher gelesenen Zeichen des Musters erreichbar sind
    let mut at = vec![false; name.len() + 1];
    at[0] = true;
    for &p in pattern {
        let mut next = vec![false; at.len()];
        let kind = u8::try_from(p).unwrap_or(0);
        for i in (0..at.len()).filter(|&i| at[i]) {
            match kind {
                b'*' => next[i..].fill(true),
                b'<' => {
                    let end = last_dot.filter(|&d| d >= i).map_or(name.len(), |d| d + 1);
                    next[i..=end].fill(true);
                }
                b'?' if i < name.len() => next[i + 1] = true,
                b'>' if name.get(i).is_none_or(|&c| c == DOT) => next[i] = true,
                b'>' => next[i + 1] = true,
                b'"' if i == name.len() => next[i] = true,
                b'"' if name[i] == DOT => next[i + 1] = true,
                _ if name.get(i) == Some(&p) => next[i + 1] = true,
                _ => {}
            }
        }
        at = next;
    }
    at[name.len()]
}
/// Ohne Beachtung der Schreibweise ist das Muster laut Dokumentation schon groß geschrieben. Eine eigene
/// Umsetzungstabelle bekommen nur Dateisysteme; die übliche ist die des Systems.
unsafe extern "win64" fn RtlIsNameInExpression(pattern: *const u8, name: *const u8, ignore_case: u8, _upcase: usize) -> u8 {
    let mut n = units(name);
    if ignore_case != 0 {
        n.iter_mut().for_each(|c| *c = towupper(*c));
    }
    in_expression(&units(pattern), &n) as u8
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        RtlCompareUnicodeString,
        RtlCopyUnicodeString,
        RtlEqualUnicodeString,
        RtlFreeUnicodeString,
        RtlInitUnicodeString,
        RtlIntegerToUnicodeString,
        RtlIsNameInExpression,
        RtlPrefixUnicodeString,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn names_against_patterns() {
        for (p, n, yes) in [
            ("*", "", true),
            ("*.TXT", "A.B.TXT", true),
            ("*.TXT", "A.TXT.BAK", false),
            ("A?C", "ABC", true),
            ("A?C", "AC", false),
            ("", "", true),
            ("", "A", false),
            // Aus „*.“ macht Windows „<“ und aus „*.*“ „<.*“ oder „*“
            ("<.TXT", "A.B.TXT", true),
            ("<\"*", "OHNE", true),
            ("A>>>", "AB", true),
            ("A>>>.C", "AB.C", true),
            ("A>", "ABC", false),
            ("A\"", "A", true),
            ("A\"", "A.", true),
            ("A\"", "AB", false),
        ] {
            assert_eq!(in_expression(&w(p), &w(n)), yes, "{p} gegen {n}");
        }
    }
    #[test]
    fn numbers_and_order() {
        assert_eq!(digits(255, 16).as_deref(), Some("FF"));
        assert_eq!(digits(5, 2).as_deref(), Some("101"));
        assert_eq!(digits(5, 3), None);
        assert_eq!(order(&w("Ähre"), &w("ähre"), true), Ordering::Equal);
        assert_eq!(order(&w("a"), &w("B"), false), Ordering::Greater);
        assert_eq!(order(&w("a"), &w("B"), true), Ordering::Less);
    }
}
