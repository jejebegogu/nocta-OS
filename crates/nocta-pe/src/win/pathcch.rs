#![allow(non_snake_case)]
//! PathCch*: Pfadfunktionen mit Längenangabe (api-ms-win-core-path-l1-1-0, kernelbase).
//!
//! Quellen: Microsoft-Dokumentation „pathcch.h“ (PathCchCanonicalizeEx, PathCchCombineEx,
//! PathCchSkipRoot, PathCchRemoveFileSpec, PathCchAddBackslashEx …).

use super::shlwapi::{canonicalize, root_len};

const S_OK: u32 = 0;
const S_FALSE: u32 = 1;
const E_INVALIDARG: u32 = 0x8007_0057;
const E_INSUFFICIENT_BUFFER: u32 = 0x8007_007A;
const E_FILENAME_EXCED_RANGE: u32 = 0x8007_00CE;

const ALLOW_LONG_PATHS: u32 = 1;
const ENSURE_TRAILING_SLASH: u32 = 0x20;

unsafe fn text(p: *const u16) -> Option<Vec<u16>> {
    (!p.is_null()).then(|| std::slice::from_raw_parts(p, super::wstr_len(p)).to_vec())
}
fn string(v: &[u16]) -> String {
    String::from_utf16_lossy(v)
}
unsafe fn put(s: &str, out: *mut u16, cch: usize, long: bool) -> u32 {
    let w: Vec<u16> = s.encode_utf16().collect();
    if out.is_null() || cch == 0 {
        return E_INVALIDARG;
    }
    if !long && w.len() >= 260 {
        out.write(0);
        return E_FILENAME_EXCED_RANGE;
    }
    if w.len() >= cch {
        out.write(0);
        return E_INSUFFICIENT_BUFFER;
    }
    std::ptr::copy(w.as_ptr(), out, w.len());
    out.add(w.len()).write(0);
    S_OK
}

const BS: u16 = b'\\' as u16;

/// Länge der Wurzel; `\\?\C:\` und `\\?\UNC\server\share\` zählen ganz dazu
fn root(v: &[u16]) -> usize {
    let s = string(v);
    if let Some(r) = s.strip_prefix("\\\\?\\") {
        let r: Vec<u16> = r.encode_utf16().collect();
        if string(&r).to_ascii_uppercase().starts_with("UNC\\") {
            let share: Vec<u16> = [BS, BS].iter().chain(&r[4..]).copied().collect();
            return root_len(&share) + 6;
        }
        return 4 + root_len(&r);
    }
    root_len(v)
}

fn canon(v: &[u16]) -> String {
    let s = string(v).replace('/', "\\");
    match s.strip_prefix("\\\\?\\") {
        Some(r) if r.as_bytes().get(1) == Some(&b':') => {
            let c = canonicalize(r);
            // Der Präfix wird nur behalten, wenn der Pfad sonst zu lang wäre
            if c.encode_utf16().count() >= 260 {
                format!("\\\\?\\{c}")
            } else {
                c
            }
        }
        _ => canonicalize(&s),
    }
}

unsafe extern "win64" fn PathCchCanonicalizeEx(out: *mut u16, cch: usize, p: *const u16, flags: u32) -> u32 {
    let Some(v) = text(p) else { return E_INVALIDARG };
    let mut s = canon(&v);
    if flags & ENSURE_TRAILING_SLASH != 0 && !s.ends_with('\\') {
        s.push('\\');
    }
    put(&s, out, cch, flags & ALLOW_LONG_PATHS != 0)
}
unsafe extern "win64" fn PathCchCanonicalize(out: *mut u16, cch: usize, p: *const u16) -> u32 {
    PathCchCanonicalizeEx(out, cch, p, 0)
}

unsafe extern "win64" fn PathCchCombineEx(out: *mut u16, cch: usize, a: *const u16, b: *const u16, flags: u32) -> u32 {
    let (a, b) = match (text(a), text(b)) {
        (None, None) => return E_INVALIDARG,
        (a, b) => (a.unwrap_or_default(), b.unwrap_or_default()),
    };
    let joined: Vec<u16> = if a.is_empty() || root(&b) > 1 {
        b
    } else if b.is_empty() {
        a
    } else if b[0] == BS {
        // Nur die Wurzel des ersten Pfads bleibt
        let r = root(&a);
        a[..r].iter().copied().chain(b.into_iter().skip(1)).collect()
    } else {
        let mut v = a;
        if v.last() != Some(&BS) {
            v.push(BS);
        }
        v.extend(b);
        v
    };
    put(&canon(&joined), out, cch, flags & ALLOW_LONG_PATHS != 0)
}
unsafe extern "win64" fn PathCchCombine(out: *mut u16, cch: usize, a: *const u16, b: *const u16) -> u32 {
    PathCchCombineEx(out, cch, a, b, 0)
}
unsafe extern "win64" fn PathCchAppendEx(p: *mut u16, cch: usize, more: *const u16, flags: u32) -> u32 {
    // Ein führender Backslash im zweiten Teil gilt hier nicht als Wurzel
    let Some(m) = text(more) else { return E_INVALIDARG };
    let m: Vec<u16> = if root(&m) == 1 { m[1..].to_vec() } else { m }.into_iter().chain([0]).collect();
    PathCchCombineEx(p, cch, p, m.as_ptr(), flags)
}
unsafe extern "win64" fn PathCchAppend(p: *mut u16, cch: usize, more: *const u16) -> u32 {
    PathCchAppendEx(p, cch, more, 0)
}

unsafe extern "win64" fn PathCchSkipRoot(p: *const u16, end: *mut *const u16) -> u32 {
    let Some(v) = text(p) else { return E_INVALIDARG };
    match root(&v) {
        0 => E_INVALIDARG,
        r => {
            crate::wow::put_ptr(end as *mut u8, p.add(r) as usize);
            S_OK
        }
    }
}
unsafe extern "win64" fn PathCchIsRoot(p: *const u16) -> i32 {
    text(p).is_some_and(|v| !v.is_empty() && root(&v) == v.len()) as i32
}

/// Letzten Bestandteil abschneiden; S_FALSE, wenn es nichts abzuschneiden gab
unsafe extern "win64" fn PathCchRemoveFileSpec(p: *mut u16, cch: usize) -> u32 {
    let Some(v) = text(p).filter(|v| v.len() < cch) else { return E_INVALIDARG };
    let r = root(&v);
    let cut = v[r..].iter().rposition(|&c| c == BS).map_or(r, |i| r + i);
    if cut == v.len() {
        return S_FALSE;
    }
    p.add(cut).write(0);
    S_OK
}
unsafe extern "win64" fn PathCchRemoveBackslash(p: *mut u16, cch: usize) -> u32 {
    let Some(v) = text(p).filter(|v| v.len() < cch) else { return E_INVALIDARG };
    if v.last() != Some(&BS) || root(&v) == v.len() {
        return S_FALSE;
    }
    p.add(v.len() - 1).write(0);
    S_OK
}
unsafe extern "win64" fn PathCchAddBackslash(p: *mut u16, cch: usize) -> u32 {
    let Some(v) = text(p) else { return E_INVALIDARG };
    if v.last() == Some(&BS) {
        return S_FALSE;
    }
    if v.len() + 2 > cch {
        return E_INSUFFICIENT_BUFFER;
    }
    p.add(v.len()).write(BS);
    p.add(v.len() + 1).write(0);
    S_OK
}
unsafe extern "win64" fn PathCchStripPrefix(p: *mut u16, cch: usize) -> u32 {
    let Some(v) = text(p).filter(|v| v.len() < cch) else { return E_INVALIDARG };
    match string(&v).strip_prefix("\\\\?\\") {
        Some(r) if r.as_bytes().get(1) == Some(&b':') => put(r, p, cch, true),
        _ => S_FALSE,
    }
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        PathCchCanonicalize,
        PathCchCanonicalizeEx,
        PathCchCombine,
        PathCchCombineEx,
        PathCchAppend,
        PathCchAppendEx,
        PathCchSkipRoot,
        PathCchIsRoot,
        PathCchRemoveFileSpec,
        PathCchRemoveBackslash,
        PathCchAddBackslash,
        PathCchStripPrefix,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    #[test]
    fn verbinden_und_kuerzen() {
        let mut o = [0u16; 300];
        let mut join = |a: &str, b: &str| {
            // SAFETY: nullterminierte Zeichenketten, ausreichend großer Puffer
            unsafe {
                assert_eq!(PathCchCombine(o.as_mut_ptr(), 300, w(a).as_ptr(), w(b).as_ptr()), S_OK);
                string(&text(o.as_ptr()).unwrap())
            }
        };
        assert_eq!(join("C:\\a\\b", "..\\c"), "C:\\a\\c");
        assert_eq!(join("C:\\a", "\\x"), "C:\\x");
        assert_eq!(join("C:\\a", "D:\\y"), "D:\\y");
        let mut p = w("C:\\a\\b");
        // SAFETY: wie oben
        unsafe {
            assert_eq!(PathCchRemoveFileSpec(p.as_mut_ptr(), p.len()), S_OK);
            assert_eq!(string(&text(p.as_ptr()).unwrap()), "C:\\a");
            assert_eq!(PathCchRemoveFileSpec(p.as_mut_ptr(), 7), S_OK);
            assert_eq!(string(&text(p.as_ptr()).unwrap()), "C:\\");
            assert_eq!(PathCchRemoveFileSpec(p.as_mut_ptr(), 7), S_FALSE);
        }
        assert_eq!(root(&"\\\\?\\C:\\x".encode_utf16().collect::<Vec<_>>()), 7);
    }
}
