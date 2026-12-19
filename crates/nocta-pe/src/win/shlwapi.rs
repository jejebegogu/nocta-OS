#![allow(non_snake_case)]
//! shlwapi.dll: Pfad- und Zeichenkettenhelfer.
//!
//! Verhalten nach der Microsoft-Doku der jeweiligen Funktion. Die Pfadfunktionen arbeiten wie
//! unter Windows auf Puffern mit MAX_PATH Zeichen; A- und W-Fassung teilen sich die Logik über
//! Zeicheneinheiten (Trennzeichen sind ASCII, UTF-8-Folgen bleiben unberührt).
//! SHAutoComplete meldet E_NOTIMPL (keine Autovervollständigung in Textfeldern).

use super::kernel32::{Bool, FALSE, TRUE};

const MAX_PATH: usize = 260;
const E_NOTIMPL: u32 = 0x8000_4001;

trait Unit: Copy + PartialEq + From<u8> + Into<u32> {}
impl Unit for u8 {}
impl Unit for u16 {}

fn c<T: Unit>(b: u8) -> T {
    T::from(b)
}

unsafe fn len<T: Unit>(p: *const T) -> usize {
    let mut n = 0;
    while *p.add(n) != c(0) {
        n += 1;
    }
    n
}
unsafe fn read<T: Unit>(p: *const T) -> Vec<T> {
    if p.is_null() {
        return Vec::new();
    }
    std::slice::from_raw_parts(p, len(p)).to_vec()
}
/// Schreibt mit Nullzeichen; false, wenn es nicht in MAX_PATH passt
unsafe fn write<T: Unit>(p: *mut T, v: &[T]) -> bool {
    if v.len() >= MAX_PATH {
        return false;
    }
    std::ptr::copy(v.as_ptr(), p, v.len());
    *p.add(v.len()) = c(0);
    true
}

fn is_sep<T: Unit>(x: T) -> bool {
    x == c(b'\\') || x == c(b'/')
}
/// Länge des Wurzelteils („C:\\“, „\\\\server\\share\\“, „\\“), der nicht entfernt wird
fn root_len<T: Unit>(v: &[T]) -> usize {
    if v.len() >= 2 && v[1] == c(b':') {
        return if v.len() >= 3 && is_sep(v[2]) { 3 } else { 2 };
    }
    if v.len() >= 2 && is_sep(v[0]) && is_sep(v[1]) {
        // UNC: \\server\share\ …
        let mut seps = 0;
        for (i, &x) in v.iter().enumerate().skip(2) {
            if is_sep(x) {
                seps += 1;
                if seps == 2 {
                    return i + 1;
                }
            }
        }
        return v.len();
    }
    if !v.is_empty() && is_sep(v[0]) {
        return 1;
    }
    0
}
/// Beginn des letzten Bestandteils
fn file_start<T: Unit>(v: &[T]) -> usize {
    let r = root_len(v);
    v.iter().rposition(|&x| is_sep(x) || x == c(b':')).map_or(0, |i| i + 1).max(r.min(v.len()))
}
/// Position des Punkts der Endung im letzten Bestandteil (oder Länge, wenn keine)
fn ext_pos<T: Unit>(v: &[T]) -> usize {
    let f = file_start(v);
    match v[f..].iter().rposition(|&x| x == c(b'.')) {
        Some(i) if !v[f + i + 1..].iter().any(|&x| x == c(b' ')) => f + i,
        _ => v.len(),
    }
}

unsafe fn to_string<T: Unit>(v: &[T]) -> String {
    if std::mem::size_of::<T>() == 1 {
        String::from_utf8_lossy(std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len())).into_owned()
    } else {
        String::from_utf16_lossy(std::slice::from_raw_parts(v.as_ptr() as *const u16, v.len()))
    }
}

// ---- Abfragen ------------------------------------------------------------------------------------

unsafe fn file_exists<T: Unit>(p: *const T) -> Bool {
    if p.is_null() {
        return FALSE;
    }
    match super::paths::to_unix(&to_string(&read(p))) {
        Ok(x) if x.exists() => TRUE,
        _ => {
            crate::teb::set_last_error(2);
            FALSE
        }
    }
}
unsafe extern "win64" fn PathFileExistsW(p: *const u16) -> Bool {
    file_exists(p)
}
unsafe extern "win64" fn PathFileExistsA(p: *const u8) -> Bool {
    file_exists(p)
}
unsafe fn is_directory<T: Unit>(p: *const T) -> Bool {
    match super::paths::to_unix(&to_string(&read(p))) {
        Ok(x) if x.is_dir() => 0x10, // FILE_ATTRIBUTE_DIRECTORY
        _ => FALSE,
    }
}
unsafe extern "win64" fn PathIsDirectoryW(p: *const u16) -> Bool {
    is_directory(p)
}
unsafe extern "win64" fn PathIsDirectoryA(p: *const u8) -> Bool {
    is_directory(p)
}
unsafe fn is_relative<T: Unit>(p: *const T) -> Bool {
    let v = read(p);
    (root_len(&v) == 0) as Bool
}
unsafe extern "win64" fn PathIsRelativeW(p: *const u16) -> Bool {
    is_relative(p)
}
unsafe extern "win64" fn PathIsRelativeA(p: *const u8) -> Bool {
    is_relative(p)
}
unsafe fn is_unc<T: Unit>(p: *const T) -> Bool {
    let v = read(p);
    (v.len() >= 2 && v[0] == c(b'\\') && v[1] == c(b'\\')) as Bool
}
unsafe extern "win64" fn PathIsUNCW(p: *const u16) -> Bool {
    is_unc(p)
}
unsafe extern "win64" fn PathIsUNCA(p: *const u8) -> Bool {
    is_unc(p)
}
unsafe extern "win64" fn PathFindFileNameW(p: *const u16) -> *const u16 {
    p.add(file_start(&read(p)))
}
unsafe extern "win64" fn PathFindFileNameA(p: *const u8) -> *const u8 {
    p.add(file_start(&read(p)))
}
unsafe extern "win64" fn PathFindExtensionW(p: *const u16) -> *const u16 {
    p.add(ext_pos(&read(p)))
}
unsafe extern "win64" fn PathFindExtensionA(p: *const u8) -> *const u8 {
    p.add(ext_pos(&read(p)))
}

// ---- Ändern (im Puffer) ---------------------------------------------------------------------------

unsafe fn add_backslash<T: Unit>(p: *mut T) -> *mut T {
    let mut v = read(p);
    if !v.last().is_some_and(|&x| is_sep(x)) && !v.is_empty() {
        v.push(c(b'\\'));
        if !write(p, &v) {
            return std::ptr::null_mut();
        }
    }
    p.add(v.len())
}
unsafe extern "win64" fn PathAddBackslashW(p: *mut u16) -> *mut u16 {
    add_backslash(p)
}
unsafe extern "win64" fn PathAddBackslashA(p: *mut u8) -> *mut u8 {
    add_backslash(p)
}
unsafe fn remove_backslash<T: Unit>(p: *mut T) -> *mut T {
    let mut v = read(p);
    if v.len() > root_len(&v) && v.last().is_some_and(|&x| is_sep(x)) {
        v.pop();
        write(p, &v);
        return p.add(v.len());
    }
    p.add(v.len().saturating_sub(1))
}
unsafe extern "win64" fn PathRemoveBackslashW(p: *mut u16) -> *mut u16 {
    remove_backslash(p)
}
unsafe extern "win64" fn PathRemoveBackslashA(p: *mut u8) -> *mut u8 {
    remove_backslash(p)
}
unsafe fn remove_file_spec<T: Unit>(p: *mut T) -> Bool {
    let v = read(p);
    let f = file_start(&v);
    let r = root_len(&v);
    // Trennzeichen vor dem Dateinamen mit entfernen, außer es gehört zur Wurzel
    let cut = if f > r && f > 0 && is_sep(v[f - 1]) { f - 1 } else { f.max(r.min(v.len())) };
    if cut == v.len() {
        return FALSE;
    }
    write(p, &v[..cut]);
    TRUE
}
unsafe extern "win64" fn PathRemoveFileSpecW(p: *mut u16) -> Bool {
    remove_file_spec(p)
}
unsafe extern "win64" fn PathRemoveFileSpecA(p: *mut u8) -> Bool {
    remove_file_spec(p)
}
unsafe fn strip_path<T: Unit>(p: *mut T) {
    let v = read(p);
    let f = file_start(&v);
    write(p, &v[f..]);
}
unsafe extern "win64" fn PathStripPathW(p: *mut u16) {
    strip_path(p)
}
unsafe extern "win64" fn PathStripPathA(p: *mut u8) {
    strip_path(p)
}
unsafe fn remove_extension<T: Unit>(p: *mut T) {
    let v = read(p);
    write(p, &v[..ext_pos(&v)]);
}
unsafe extern "win64" fn PathRemoveExtensionW(p: *mut u16) {
    remove_extension(p)
}
unsafe extern "win64" fn PathRemoveExtensionA(p: *mut u8) {
    remove_extension(p)
}
unsafe fn rename_extension<T: Unit>(p: *mut T, ext: *const T) -> Bool {
    let v = read(p);
    let mut out = v[..ext_pos(&v)].to_vec();
    out.extend(read(ext));
    write(p, &out) as Bool
}
unsafe extern "win64" fn PathRenameExtensionW(p: *mut u16, ext: *const u16) -> Bool {
    rename_extension(p, ext)
}
unsafe extern "win64" fn PathRenameExtensionA(p: *mut u8, ext: *const u8) -> Bool {
    rename_extension(p, ext)
}
/// Verbindet zwei Teile mit genau einem Trennzeichen; absoluter zweiter Teil ersetzt (Laufwerk)
fn join<T: Unit>(a: &[T], b: &[T]) -> Vec<T> {
    if b.len() >= 2 && b[1] == c(b':') {
        return b.to_vec();
    }
    let mut out = a.to_vec();
    let b = if !b.is_empty() && is_sep(b[0]) {
        // „\\x“: an die Wurzel von a hängen
        out.truncate(root_len(a).min(out.len()));
        if out.last().is_some_and(|&x| is_sep(x)) {
            &b[1..]
        } else {
            b
        }
    } else {
        b
    };
    if !out.is_empty() && !b.is_empty() && !out.last().is_some_and(|&x| is_sep(x)) {
        out.push(c(b'\\'));
    }
    out.extend_from_slice(b);
    out
}
unsafe fn append<T: Unit>(p: *mut T, more: *const T) -> Bool {
    let a = read(p);
    let b = read(more);
    write(p, &join(&a, &b)) as Bool
}
unsafe extern "win64" fn PathAppendW(p: *mut u16, more: *const u16) -> Bool {
    append(p, more)
}
unsafe extern "win64" fn PathAppendA(p: *mut u8, more: *const u8) -> Bool {
    append(p, more)
}
unsafe fn combine<T: Unit>(dst: *mut T, dir: *const T, file: *const T) -> *mut T {
    if dst.is_null() || (dir.is_null() && file.is_null()) {
        return std::ptr::null_mut();
    }
    let v = join(&read(dir), &read(file));
    let v = if v.is_empty() { vec![c(b'\\')] } else { v };
    if write(dst, &v) {
        dst
    } else {
        *dst = c(0);
        std::ptr::null_mut()
    }
}
unsafe extern "win64" fn PathCombineW(dst: *mut u16, dir: *const u16, file: *const u16) -> *mut u16 {
    combine(dst, dir, file)
}
unsafe extern "win64" fn PathCombineA(dst: *mut u8, dir: *const u8, file: *const u8) -> *mut u8 {
    combine(dst, dir, file)
}
unsafe fn quote_spaces<T: Unit>(p: *mut T) -> Bool {
    let v = read(p);
    if !v.contains(&c(b' ')) || v.first() == Some(&c(b'"')) {
        return FALSE;
    }
    let mut out = vec![c(b'"')];
    out.extend_from_slice(&v);
    out.push(c(b'"'));
    write(p, &out) as Bool
}
unsafe extern "win64" fn PathQuoteSpacesW(p: *mut u16) -> Bool {
    quote_spaces(p)
}
unsafe extern "win64" fn PathQuoteSpacesA(p: *mut u8) -> Bool {
    quote_spaces(p)
}
unsafe fn unquote_spaces<T: Unit>(p: *mut T) -> Bool {
    let v = read(p);
    if v.len() >= 2 && v[0] == c(b'"') && v[v.len() - 1] == c(b'"') {
        write(p, &v[1..v.len() - 1]);
        return TRUE;
    }
    FALSE
}
unsafe extern "win64" fn PathUnquoteSpacesW(p: *mut u16) -> Bool {
    unquote_spaces(p)
}
unsafe extern "win64" fn PathUnquoteSpacesA(p: *mut u8) -> Bool {
    unquote_spaces(p)
}

// ---- Zeichenketten -------------------------------------------------------------------------------

fn fold(x: u32) -> u32 {
    char::from_u32(x).map_or(x, |ch| ch.to_lowercase().next().map_or(x, |l| l as u32))
}
unsafe fn cmp_i<T: Unit>(a: *const T, b: *const T, n: usize) -> i32 {
    for i in 0..n {
        let (x, y) = (fold((*a.add(i)).into()), fold((*b.add(i)).into()));
        if x != y {
            return if x < y { -1 } else { 1 };
        }
        if x == 0 {
            return 0;
        }
    }
    0
}
unsafe extern "win64" fn StrCmpIW(a: *const u16, b: *const u16) -> i32 {
    cmp_i(a, b, usize::MAX)
}
unsafe extern "win64" fn StrCmpNIW(a: *const u16, b: *const u16, n: i32) -> i32 {
    cmp_i(a, b, n.max(0) as usize)
}
unsafe extern "win64" fn StrCmpNIA(a: *const u8, b: *const u8, n: i32) -> i32 {
    cmp_i(a, b, n.max(0) as usize)
}
unsafe fn str_str_i<T: Unit>(h: *const T, n: *const T) -> *const T {
    let (hs, ns) = (read(h), read(n));
    if ns.is_empty() {
        return h;
    }
    let f = |v: &[T]| v.iter().map(|&x| fold(x.into())).collect::<Vec<u32>>();
    let (hf, nf) = (f(&hs), f(&ns));
    hf.windows(nf.len()).position(|w| w == nf.as_slice()).map_or(std::ptr::null(), |i| h.add(i))
}
unsafe extern "win64" fn StrStrIW(h: *const u16, n: *const u16) -> *const u16 {
    str_str_i(h, n)
}
unsafe extern "win64" fn StrStrIA(h: *const u8, n: *const u8) -> *const u8 {
    str_str_i(h, n)
}

/// Autovervollständigung in Textfeldern gibt es nicht: E_NOTIMPL (Programme laufen ohne weiter)
extern "win64" fn SHAutoComplete(_hwnd: usize, _flags: u32) -> u32 {
    E_NOTIMPL
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        PathFileExistsW,
        PathFileExistsA,
        PathIsDirectoryW,
        PathIsDirectoryA,
        PathIsRelativeW,
        PathIsRelativeA,
        PathIsUNCW,
        PathIsUNCA,
        PathFindFileNameW,
        PathFindFileNameA,
        PathFindExtensionW,
        PathFindExtensionA,
        PathAddBackslashW,
        PathAddBackslashA,
        PathRemoveBackslashW,
        PathRemoveBackslashA,
        PathRemoveFileSpecW,
        PathRemoveFileSpecA,
        PathStripPathW,
        PathStripPathA,
        PathRemoveExtensionW,
        PathRemoveExtensionA,
        PathRenameExtensionW,
        PathRenameExtensionA,
        PathAppendW,
        PathAppendA,
        PathCombineW,
        PathCombineA,
        PathQuoteSpacesW,
        PathQuoteSpacesA,
        PathUnquoteSpacesW,
        PathUnquoteSpacesA,
        StrCmpIW,
        StrCmpNIW,
        StrCmpNIA,
        StrStrIW,
        StrStrIA,
        SHAutoComplete,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }
    fn s(v: &[u16]) -> String {
        String::from_utf16_lossy(v)
    }

    #[test]
    fn pfade() {
        assert_eq!(file_start(&w("C:\\a\\b.txt")), 5);
        assert_eq!(ext_pos(&w("C:\\a.b\\datei.tar.gz")), 16);
        assert_eq!(ext_pos(&w("C:\\a.b\\datei")), 12);
        assert_eq!(s(&join(&w("C:\\a"), &w("b\\c"))), "C:\\a\\b\\c");
        assert_eq!(s(&join(&w("C:\\a\\"), &w("b"))), "C:\\a\\b");
        assert_eq!(s(&join(&w("C:\\a\\x"), &w("\\b"))), "C:\\b");
        assert_eq!(s(&join(&w("C:\\a"), &w("D:\\b"))), "D:\\b");
        assert_eq!(root_len(&w("\\\\srv\\share\\x")), 12);
        let mut buf = [0u16; 260];
        // SAFETY: lokaler Puffer mit MAX_PATH Einheiten
        unsafe {
            write(buf.as_mut_ptr(), &w("C:\\Programme\\App\\app.exe"));
            assert_eq!(remove_file_spec(buf.as_mut_ptr()), TRUE);
            assert_eq!(s(&read(buf.as_ptr())), "C:\\Programme\\App");
            write(buf.as_mut_ptr(), &w("C:\\x.exe"));
            remove_file_spec(buf.as_mut_ptr());
            assert_eq!(s(&read(buf.as_ptr())), "C:\\");
            assert_eq!(remove_file_spec(buf.as_mut_ptr()), FALSE);
        }
    }
}
