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

pub(super) trait Unit: Copy + PartialEq + From<u8> + Into<u32> {}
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
pub(super) fn root_len<T: Unit>(v: &[T]) -> usize {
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
/// PathSkipRoot: Zeiger hinter den Wurzelteil („C:\\“, „\\\\server\\share\\“), NULL ohne Wurzel
unsafe fn skip_root<T: Unit>(p: *const T) -> usize {
    if p.is_null() {
        return 0;
    }
    let r = root_len(&read(p));
    if r == 0 {
        0
    } else {
        // SAFETY: r ≤ Länge der Zeichenkette
        p.add(r) as usize
    }
}
unsafe extern "win64" fn PathSkipRootW(p: *const u16) -> usize {
    skip_root(p)
}
unsafe extern "win64" fn PathSkipRootA(p: *const u8) -> usize {
    skip_root(p)
}
/// Nur den Wurzelteil stehen lassen; ohne Wurzel wird der Puffer leer
unsafe fn strip_to_root<T: Unit>(p: *mut T) -> Bool {
    if p.is_null() {
        return FALSE;
    }
    let r = root_len(&read(p));
    *p.add(r) = c(0);
    (r > 0) as Bool
}
unsafe extern "win64" fn PathStripToRootW(p: *mut u16) -> Bool {
    strip_to_root(p)
}
unsafe extern "win64" fn PathStripToRootA(p: *mut u8) -> Bool {
    strip_to_root(p)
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
/// Nur ein Dateiname, ohne Laufwerk und Ordner
unsafe extern "win64" fn PathIsFileSpecW(p: *const u16) -> Bool {
    if p.is_null() {
        return FALSE;
    }
    !(0..).map(|i| *p.add(i)).take_while(|&c| c != 0).any(|c| c == b':' as u16 || c == b'\\' as u16) as Bool
}
unsafe extern "win64" fn PathIsFileSpecA(p: *const u8) -> Bool {
    if p.is_null() {
        return FALSE;
    }
    !(0..).map(|i| *p.add(i)).take_while(|&c| c != 0).any(|c| c == b':' || c == b'\\') as Bool
}
unsafe fn is_unc<T: Unit>(p: *const T) -> Bool {
    let v = read(p);
    (v.len() >= 2 && v[0] == c(b'\\') && v[1] == c(b'\\')) as Bool
}
/// `\`, `X:\`, `\\server` und `\\server\share`
fn is_root(p: &str) -> bool {
    if let Some(rest) = p.strip_prefix(r"\\") {
        let parts: Vec<&str> = rest.split('\\').collect();
        return parts.len() <= 2 && parts.iter().all(|s| !s.is_empty());
    }
    let b = p.as_bytes();
    p == r"\" || b.len() == 3 && b[0].is_ascii_alphabetic() && &b[1..] == br":\"
}
/// Ein Schema aus mindestens zwei Zeichen und Doppelpunkt; ein Laufwerk ist keine Adresse
fn has_scheme(p: &str) -> bool {
    p.split_once(':').is_some_and(|(s, _)| s.len() >= 2 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b)))
}
unsafe extern "win64" fn PathIsRootW(p: *const u16) -> Bool {
    (!p.is_null() && is_root(&to_string(&read(p)))) as Bool
}
unsafe extern "win64" fn PathIsRootA(p: *const u8) -> Bool {
    (!p.is_null() && is_root(&to_string(&read(p)))) as Bool
}
unsafe extern "win64" fn PathIsURLW(p: *const u16) -> Bool {
    (!p.is_null() && has_scheme(&to_string(&read(p)))) as Bool
}
unsafe extern "win64" fn PathIsURLA(p: *const u8) -> Bool {
    (!p.is_null() && has_scheme(&to_string(&read(p)))) as Bool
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
/// Hängt eine Endung an, wenn der Name noch keine hat; ohne Angabe „.exe“
unsafe extern "win64" fn PathAddExtensionW(p: *mut u16, ext: *const u16) -> Bool {
    if p.is_null() {
        return FALSE;
    }
    let mut v = read(p);
    let add = if ext.is_null() { ".exe".encode_utf16().collect() } else { read(ext) };
    if ext_pos(&v) != v.len() || v.len() + add.len() >= 260 {
        return FALSE;
    }
    v.extend(add);
    write(p, &v);
    TRUE
}
/// Schneidet die Argumente samt dem Leerzeichen davor ab
unsafe extern "win64" fn PathRemoveArgsW(p: *mut u16) {
    if !p.is_null() {
        let v = read(p);
        let at = super::setupparts::args_at(&v);
        if at != v.len() || v.last() == Some(&(b' ' as u16)) {
            write(p, &v[..at - 1]);
        }
    }
}
unsafe extern "win64" fn PathRemoveBlanksW(p: *mut u16) {
    if !p.is_null() {
        let v = read(p);
        let blank = |x: &u16| *x == b' ' as u16;
        let from = v.iter().take_while(|x| blank(x)).count();
        let to = v.len() - v[from..].iter().rev().take_while(|x| blank(x)).count();
        write(p, &v[from..to]);
    }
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
/// StrCmpLogicalW: wie die Sortierung im Explorer – Ziffernfolgen werden als Zahlen verglichen
/// („Datei2“ vor „Datei10“), übriger Text ohne Beachtung der Groß-/Kleinschreibung.
unsafe extern "win64" fn StrCmpLogicalW(a: *const u16, b: *const u16) -> i32 {
    let a = if a.is_null() { String::new() } else { wstring(a) };
    let b = if b.is_null() { String::new() } else { wstring(b) };
    logical_cmp(&a, &b)
}
fn logical_cmp(a: &str, b: &str) -> i32 {
    use std::cmp::Ordering as O;
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let (si, sj) = (i, j);
            while i < a.len() && a[i].is_ascii_digit() {
                i += 1;
            }
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            // führende Nullen zählen nicht für den Wert
            let x: String = a[si..i].iter().skip_while(|c| **c == '0').collect();
            let y: String = b[sj..j].iter().skip_while(|c| **c == '0').collect();
            let o = x.len().cmp(&y.len()).then_with(|| x.cmp(&y));
            if o != O::Equal {
                return if o == O::Less { -1 } else { 1 };
            }
            continue;
        }
        let (x, y) = (a[i].to_lowercase().next().unwrap_or(a[i]), b[j].to_lowercase().next().unwrap_or(b[j]));
        if x != y {
            return if x < y { -1 } else { 1 };
        }
        i += 1;
        j += 1;
    }
    match (a.len() - i).cmp(&(b.len() - j)) {
        O::Less => -1,
        O::Equal => 0,
        O::Greater => 1,
    }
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

// ---- Zeichenketten (StrSpn, StrChr, StrCmp, StrToInt, StrTrim …) ---------------------------

unsafe fn in_set<T: Unit>(set: &[T], x: T, ci: bool) -> bool {
    if ci {
        let f = fold(x.into());
        set.iter().any(|&s| fold(s.into()) == f)
    } else {
        set.contains(&x)
    }
}
/// Länge des Anfangsstücks, dessen Zeichen in `set` liegen (`inside`) bzw. nicht liegen
unsafe fn span<T: Unit>(s: *const T, set: *const T, inside: bool, ci: bool) -> i32 {
    if s.is_null() {
        return 0;
    }
    let set = read(set);
    let v = read(s);
    v.iter().take_while(|&&x| in_set(&set, x, ci) == inside).count() as i32
}
unsafe extern "win64" fn StrSpnW(s: *const u16, set: *const u16) -> i32 {
    span(s, set, true, false)
}
unsafe extern "win64" fn StrSpnA(s: *const u8, set: *const u8) -> i32 {
    span(s, set, true, false)
}
unsafe extern "win64" fn StrCSpnW(s: *const u16, set: *const u16) -> i32 {
    span(s, set, false, false)
}
unsafe extern "win64" fn StrCSpnA(s: *const u8, set: *const u8) -> i32 {
    span(s, set, false, false)
}
unsafe extern "win64" fn StrCSpnIW(s: *const u16, set: *const u16) -> i32 {
    span(s, set, false, true)
}
unsafe extern "win64" fn StrCSpnIA(s: *const u8, set: *const u8) -> i32 {
    span(s, set, false, true)
}
unsafe fn pbrk<T: Unit>(s: *const T, set: *const T) -> *const T {
    let n = span(s, set, false, false) as usize;
    if s.is_null() || *s.add(n) == c(0) {
        std::ptr::null()
    } else {
        s.add(n)
    }
}
unsafe extern "win64" fn StrPBrkW(s: *const u16, set: *const u16) -> *const u16 {
    pbrk(s, set)
}
unsafe extern "win64" fn StrPBrkA(s: *const u8, set: *const u8) -> *const u8 {
    pbrk(s, set)
}
/// Erstes (oder mit `rev` letztes) Vorkommen von `ch` in [s, end) bzw. bis zum Nullzeichen
unsafe fn chr<T: Unit>(s: *const T, end: *const T, ch: u32, ci: bool, rev: bool) -> *const T {
    if s.is_null() {
        return std::ptr::null();
    }
    let n = if end.is_null() { len(s) } else { (end.offset_from(s).max(0) as usize).min(len(s)) };
    let hit = |i: &usize| {
        let x: u32 = (*s.add(*i)).into();
        if ci {
            fold(x) == fold(ch)
        } else {
            x == ch
        }
    };
    let pos = if rev { (0..n).rev().find(hit) } else { (0..n).find(hit) };
    pos.map_or(std::ptr::null(), |i| s.add(i))
}
unsafe extern "win64" fn StrChrW(s: *const u16, ch: u32) -> *const u16 {
    chr(s, std::ptr::null(), ch & 0xFFFF, false, false)
}
unsafe extern "win64" fn StrChrA(s: *const u8, ch: u32) -> *const u8 {
    chr(s, std::ptr::null(), ch & 0xFF, false, false)
}
unsafe extern "win64" fn StrChrIW(s: *const u16, ch: u32) -> *const u16 {
    chr(s, std::ptr::null(), ch & 0xFFFF, true, false)
}
unsafe extern "win64" fn StrChrIA(s: *const u8, ch: u32) -> *const u8 {
    chr(s, std::ptr::null(), ch & 0xFF, true, false)
}
unsafe extern "win64" fn StrRChrW(s: *const u16, end: *const u16, ch: u32) -> *const u16 {
    chr(s, end, ch & 0xFFFF, false, true)
}
unsafe extern "win64" fn StrRChrA(s: *const u8, end: *const u8, ch: u32) -> *const u8 {
    chr(s, end, ch & 0xFF, false, true)
}
unsafe extern "win64" fn StrRChrIW(s: *const u16, end: *const u16, ch: u32) -> *const u16 {
    chr(s, end, ch & 0xFFFF, true, true)
}
unsafe extern "win64" fn StrRChrIA(s: *const u8, end: *const u8, ch: u32) -> *const u8 {
    chr(s, end, ch & 0xFF, true, true)
}
unsafe fn str_str<T: Unit>(h: *const T, n: *const T) -> *const T {
    if h.is_null() || n.is_null() {
        return std::ptr::null();
    }
    let (hs, ns) = (read(h), read(n));
    if ns.is_empty() {
        return h;
    }
    hs.windows(ns.len()).position(|w| w == ns.as_slice()).map_or(std::ptr::null(), |i| h.add(i))
}
unsafe extern "win64" fn StrStrW(h: *const u16, n: *const u16) -> *const u16 {
    str_str(h, n)
}
unsafe extern "win64" fn StrStrA(h: *const u8, n: *const u8) -> *const u8 {
    str_str(h, n)
}
/// Vergleich nach Codeeinheiten (StrCmpC, ordinal); Windows' StrCmp/StrCmpN vergleichen
/// sprachabhängig, für ASCII stimmt die Reihenfolge überein
unsafe fn cmp<T: Unit>(a: *const T, b: *const T, n: usize) -> i32 {
    for i in 0..n {
        let (x, y): (u32, u32) = ((*a.add(i)).into(), (*b.add(i)).into());
        if x != y {
            return if x < y { -1 } else { 1 };
        }
        if x == 0 {
            return 0;
        }
    }
    0
}
unsafe extern "win64" fn StrCmpW(a: *const u16, b: *const u16) -> i32 {
    cmp(a, b, usize::MAX)
}
unsafe extern "win64" fn StrCmpCW(a: *const u16, b: *const u16) -> i32 {
    cmp(a, b, usize::MAX)
}
unsafe extern "win64" fn StrCmpCA(a: *const u8, b: *const u8) -> i32 {
    cmp(a, b, usize::MAX)
}
unsafe extern "win64" fn StrCmpNW(a: *const u16, b: *const u16, n: i32) -> i32 {
    cmp(a, b, n.max(0) as usize)
}
unsafe extern "win64" fn StrCmpNA(a: *const u8, b: *const u8, n: i32) -> i32 {
    cmp(a, b, n.max(0) as usize)
}
unsafe extern "win64" fn StrCmpICW(a: *const u16, b: *const u16) -> i32 {
    cmp_i(a, b, usize::MAX)
}
unsafe extern "win64" fn StrCmpICA(a: *const u8, b: *const u8) -> i32 {
    cmp_i(a, b, usize::MAX)
}
/// StrIsIntlEqual: die ersten n Zeichen gleich (mit/ohne Groß-/Kleinschreibung)
unsafe fn intl_equal<T: Unit>(case: Bool, a: *const T, b: *const T, n: i32) -> Bool {
    let n = n.max(0) as usize;
    (if case != 0 { cmp(a, b, n) } else { cmp_i(a, b, n) } == 0) as Bool
}
unsafe extern "win64" fn StrIsIntlEqualW(case: Bool, a: *const u16, b: *const u16, n: i32) -> Bool {
    intl_equal(case, a, b, n)
}
unsafe extern "win64" fn StrIsIntlEqualA(case: Bool, a: *const u8, b: *const u8, n: i32) -> Bool {
    intl_equal(case, a, b, n)
}
unsafe extern "win64" fn StrCmpNCW(a: *const u16, b: *const u16, n: i32) -> i32 {
    cmp(a, b, n.max(0) as usize)
}
unsafe extern "win64" fn StrCmpNCA(a: *const u8, b: *const u8, n: i32) -> i32 {
    cmp(a, b, n.max(0) as usize)
}
unsafe extern "win64" fn StrCmpNICW(a: *const u16, b: *const u16, n: i32) -> i32 {
    cmp_i(a, b, n.max(0) as usize)
}
unsafe extern "win64" fn StrCmpNICA(a: *const u8, b: *const u8, n: i32) -> i32 {
    cmp_i(a, b, n.max(0) as usize)
}
/// StrToIntEx: Dezimal mit Vorzeichen, mit STIF_SUPPORT_HEX (1) auch „0x…“; führende Leerzeichen
/// werden übersprungen. Rückgabe: ob am Anfang eine Zahl stand
unsafe fn to_int<T: Unit>(s: *const T, flags: u32) -> Option<i64> {
    let v: Vec<u32> = read(s).into_iter().map(Into::into).collect();
    let mut i = v.iter().take_while(|&&x| x == 0x20 || x == 0x09).count();
    let neg = v.get(i) == Some(&('-' as u32));
    if neg || v.get(i) == Some(&('+' as u32)) {
        i += 1;
    }
    let hex = flags & 1 != 0 && v.get(i) == Some(&('0' as u32)) && matches!(v.get(i + 1), Some(&0x78) | Some(&0x58));
    let (radix, start) = if hex { (16, i + 2) } else { (10, i) };
    let mut val: i64 = 0;
    let mut any = false;
    for &x in &v[start.min(v.len())..] {
        let Some(d) = char::from_u32(x).and_then(|ch| ch.to_digit(radix)) else { break };
        val = val.wrapping_mul(radix as i64).wrapping_add(d as i64);
        any = true;
    }
    any.then_some(if neg { -val } else { val })
}
unsafe extern "win64" fn StrToIntW(s: *const u16) -> i32 {
    to_int(s, 0).unwrap_or(0) as i32
}
unsafe extern "win64" fn StrToIntA(s: *const u8) -> i32 {
    to_int(s, 0).unwrap_or(0) as i32
}
unsafe extern "win64" fn StrToIntExW(s: *const u16, flags: u32, out: *mut i32) -> Bool {
    let r = to_int(s, flags);
    if !out.is_null() {
        out.write_unaligned(r.unwrap_or(0) as i32);
    }
    r.is_some() as Bool
}
unsafe extern "win64" fn StrToIntExA(s: *const u8, flags: u32, out: *mut i32) -> Bool {
    let r = to_int(s, flags);
    if !out.is_null() {
        out.write_unaligned(r.unwrap_or(0) as i32);
    }
    r.is_some() as Bool
}
/// StrTrim: Zeichen aus `set` vorn und hinten entfernen (am Ort); TRUE, wenn etwas entfernt wurde
unsafe fn trim<T: Unit>(s: *mut T, set: *const T) -> Bool {
    if s.is_null() {
        return 0;
    }
    let set = read(set);
    let v = read(s as *const T);
    let a = v.iter().take_while(|&&x| set.contains(&x)).count();
    let b = v.len() - v[a..].iter().rev().take_while(|&&x| set.contains(&x)).count();
    if a == 0 && b == v.len() {
        return 0;
    }
    std::ptr::copy(s.add(a), s, b - a);
    *s.add(b - a) = c(0);
    1
}
unsafe extern "win64" fn StrTrimW(s: *mut u16, set: *const u16) -> Bool {
    trim(s, set)
}
unsafe extern "win64" fn StrTrimA(s: *mut u8, set: *const u8) -> Bool {
    trim(s, set)
}
/// StrCpyN/StrCatBuff: höchstens n-1 Zeichen, immer mit Nullzeichen
unsafe fn copy_n<T: Unit>(dst: *mut T, src: *const T, n: i32) -> *mut T {
    if dst.is_null() || n <= 0 {
        return dst;
    }
    let v = read(src);
    let k = v.len().min(n as usize - 1);
    std::ptr::copy_nonoverlapping(v.as_ptr(), dst, k);
    *dst.add(k) = c(0);
    dst
}
unsafe extern "win64" fn StrCpyW(dst: *mut u16, src: *const u16) -> *mut u16 {
    copy_n(dst, src, i32::MAX)
}
unsafe extern "win64" fn StrCpyNW(dst: *mut u16, src: *const u16, n: i32) -> *mut u16 {
    copy_n(dst, src, n)
}
unsafe extern "win64" fn StrCatW(dst: *mut u16, src: *const u16) -> *mut u16 {
    if !dst.is_null() {
        copy_n(dst.add(len(dst as *const u16)), src, i32::MAX);
    }
    dst
}
unsafe fn cat_buff<T: Unit>(dst: *mut T, src: *const T, size: i32) -> *mut T {
    if dst.is_null() {
        return dst;
    }
    let l = len(dst as *const T) as i32;
    if l < size {
        copy_n(dst.add(l as usize), src, size - l);
    }
    dst
}
unsafe extern "win64" fn StrCatBuffW(dst: *mut u16, src: *const u16, size: i32) -> *mut u16 {
    cat_buff(dst, src, size)
}
unsafe extern "win64" fn StrCatBuffA(dst: *mut u8, src: *const u8, size: i32) -> *mut u8 {
    cat_buff(dst, src, size)
}
/// StrDup: Kopie mit LocalAlloc (freigeben mit LocalFree)
unsafe fn dup<T: Unit>(s: *const T) -> *mut T {
    let v = read(s);
    let p = super::sysinfo::LocalAlloc(0, (v.len() + 1) * std::mem::size_of::<T>()) as *mut T;
    if !p.is_null() {
        std::ptr::copy_nonoverlapping(v.as_ptr(), p, v.len());
        *p.add(v.len()) = c(0);
    }
    p
}
unsafe extern "win64" fn StrDupW(s: *const u16) -> *mut u16 {
    dup(s)
}
unsafe extern "win64" fn StrDupA(s: *const u8) -> *mut u8 {
    dup(s)
}

/// Kopie mit CoTaskMemAlloc
unsafe extern "win64" fn SHStrDupW(s: *const u16, out: *mut u8) -> i32 {
    if out.is_null() || s.is_null() {
        return 0x8007_0057_u32 as i32; // E_INVALIDARG
    }
    let p = dup(s);
    crate::wow::put_ptr(out, p as usize);
    if p.is_null() {
        0x8007_000E_u32 as i32 // E_OUTOFMEMORY
    } else {
        0
    }
}

/// Autovervollständigung in Textfeldern gibt es nicht: E_NOTIMPL (Programme laufen ohne weiter)
extern "win64" fn SHAutoComplete(_hwnd: usize, _flags: u32) -> u32 {
    E_NOTIMPL
}

// ---- Weitere Pfadfunktionen (Bedarf von Notepad++) ----------------------------------------------

unsafe fn wstring(p: *const u16) -> String {
    String::from_utf16_lossy(&read(p))
}
unsafe fn put_wz(p: *mut u16, s: &str) {
    let w: Vec<u16> = s.encode_utf16().chain([0]).collect();
    std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
}

/// Netzwerkpfad: UNC (\\server\…). Laufwerksbuchstaben sind hier nie Netzlaufwerke.
unsafe extern "win64" fn PathIsNetworkPathW(p: *const u16) -> Bool {
    is_unc(p)
}
unsafe extern "win64" fn PathIsNetworkPathA(p: *const u8) -> Bool {
    is_unc(p)
}
/// Auch in der langen Schreibweise `\\?\C:\…`
unsafe fn drive_number<T: Unit>(p: *const T) -> i32 {
    let mut v = read(p);
    if v.starts_with(&[c(b'\\'), c(b'\\'), c(b'?'), c(b'\\')]) {
        v.drain(..4);
    }
    if v.len() >= 2 && v[1] == c(b':') {
        let l = v[0].into();
        if (b'A' as u32..=b'Z' as u32).contains(&l) {
            return (l - b'A' as u32) as i32;
        }
        if (b'a' as u32..=b'z' as u32).contains(&l) {
            return (l - b'a' as u32) as i32;
        }
    }
    -1
}
unsafe extern "win64" fn PathGetDriveNumberW(p: *const u16) -> i32 {
    drive_number(p)
}
unsafe extern "win64" fn PathGetDriveNumberA(p: *const u8) -> i32 {
    drive_number(p)
}

/// Mehrere Muster durch „;“ getrennt; ohne Beachtung der Schreibweise
fn match_spec(file: &str, spec: &str) -> bool {
    let name = file.rsplit(['\\', '/']).next().unwrap_or(file);
    spec.split(';').map(str::trim).filter(|s| !s.is_empty()).any(|s| {
        super::paths::wildcard_match(&s.to_lowercase(), &name.to_lowercase())
            || super::paths::wildcard_match(&s.to_lowercase(), &file.to_lowercase())
    })
}
unsafe extern "win64" fn PathMatchSpecW(file: *const u16, spec: *const u16) -> Bool {
    match_spec(&wstring(file), &wstring(spec)) as Bool
}
unsafe extern "win64" fn PathMatchSpecA(file: *const u8, spec: *const u8) -> Bool {
    match_spec(&to_string(&read(file)), &to_string(&read(spec))) as Bool
}

/// „.“ und „..“ auflösen, ohne über die Wurzel hinauszugehen
pub(super) fn canonicalize(s: &str) -> String {
    let v: Vec<u16> = s.encode_utf16().collect();
    let r = root_len(&v);
    let (root, rest) = s.split_at(String::from_utf16_lossy(&v[..r]).len());
    let mut parts: Vec<&str> = Vec::new();
    for p in rest.split('\\') {
        match p {
            "." | "" => {}
            ".." => {
                parts.pop();
            }
            x => parts.push(x),
        }
    }
    let mut out = root.to_string() + &parts.join("\\");
    if rest.ends_with('\\') && !parts.is_empty() {
        out.push('\\');
    }
    if out.is_empty() {
        out.push('\\');
    }
    out
}
unsafe extern "win64" fn PathCanonicalizeW(dst: *mut u16, src: *const u16) -> Bool {
    if dst.is_null() || src.is_null() {
        return FALSE;
    }
    let out = canonicalize(&wstring(src));
    let w: Vec<u16> = out.encode_utf16().collect();
    write(dst, &w) as Bool
}
unsafe extern "win64" fn PathCanonicalizeA(dst: *mut u8, src: *const u8) -> Bool {
    if dst.is_null() || src.is_null() {
        return FALSE;
    }
    let out = canonicalize(&to_string(&read(src)));
    write(dst, out.as_bytes()) as Bool
}

/// Kürzt auf `max` Zeichen (mit Nullzeichen): Anfang + „...\“ + Dateiname
fn compact(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if max == 0 {
        return String::new();
    }
    if n < max {
        return s.to_string();
    }
    let name = s.rsplit('\\').next().unwrap_or(s);
    let nlen = name.chars().count();
    let room = max - 1; // Platz ohne Nullzeichen
    if nlen + 4 > room {
        // Schon der Dateiname passt nicht: kürzen und „...“ anhängen
        if room <= 3 {
            return ".".repeat(room);
        }
        return name.chars().take(room - 3).collect::<String>() + "...";
    }
    let head: String = s.chars().take(room - nlen - 4).collect();
    format!("{head}...\\{name}")
}
unsafe extern "win64" fn PathCompactPathExW(out: *mut u16, src: *const u16, max: u32, _flags: u32) -> Bool {
    if out.is_null() || src.is_null() {
        return FALSE;
    }
    put_wz(out, &compact(&wstring(src), max as usize));
    TRUE
}

/// PathCompactPath: Pfad am Ort so kürzen („…\\Name“), dass er mit der Schrift von `hdc` in
/// `dx` Pixel passt; TRUE, wenn er passt
fn compact_px(hdc: usize, s: &str, dx: u32) -> (String, bool) {
    let fits = |t: &str| super::gdi32::api::text_size(hdc, t).0 <= dx as i32;
    if fits(s) {
        return (s.to_string(), true);
    }
    let n = s.chars().count();
    for room in (2..=n).rev() {
        let c = compact(s, room);
        if fits(&c) {
            return (c, true);
        }
    }
    (compact(s, 4), false)
}
unsafe extern "win64" fn PathCompactPathW(hdc: usize, path: *mut u16, dx: u32) -> Bool {
    if path.is_null() {
        return FALSE;
    }
    let (c, ok) = compact_px(hdc, &wstring(path), dx);
    put_wz(path, &c);
    ok as Bool
}
unsafe extern "win64" fn PathCompactPathA(hdc: usize, path: *mut u8, dx: u32) -> Bool {
    if path.is_null() {
        return FALSE;
    }
    let s = String::from_utf8_lossy(&read(path as *const u8)).into_owned();
    let (c, ok) = compact_px(hdc, &s, dx);
    let b: Vec<u8> = c.bytes().collect();
    std::ptr::copy_nonoverlapping(b.as_ptr(), path, b.len());
    *path.add(b.len()) = 0;
    ok as Bool
}

/// file:-Adresse → Pfad (%XX dekodiert als UTF-8)
fn path_from_url(url: &str) -> Option<String> {
    let rest = url.strip_prefix("file:")?;
    let rest = rest.trim_start_matches('/');
    let mut bytes = Vec::new();
    let b = rest.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).ok()?, 16) {
                bytes.push(v);
                i += 3;
                continue;
            }
        }
        bytes.push(if b[i] == b'/' { b'\\' } else { b[i] });
        i += 1;
    }
    let p = String::from_utf8(bytes).ok()?;
    // Ohne Laufwerk: Rechnername → UNC
    if p.len() >= 2 && p.as_bytes()[1] == b':' {
        Some(p)
    } else {
        Some(format!("\\\\{p}"))
    }
}
unsafe extern "win64" fn PathCreateFromUrlW(url: *const u16, out: *mut u16, cch: *mut u32, _res: u32) -> u32 {
    let Some(p) = path_from_url(&wstring(url)) else { return 0x8007_0057 }; // E_INVALIDARG
    let w: Vec<u16> = p.encode_utf16().collect();
    if cch.is_null() || out.is_null() || (*cch as usize) < w.len() + 1 {
        if !cch.is_null() {
            *cch = w.len() as u32 + 1;
        }
        return 0x8007_007A; // HRESULT_FROM_WIN32(ERROR_INSUFFICIENT_BUFFER)
    }
    put_wz(out, &p);
    *cch = w.len() as u32;
    0
}

/// Dateizuordnungen werden nicht ausgewertet: „keine Zuordnung“ (HRESULT_FROM_WIN32(1155))
unsafe extern "win64" fn AssocQueryStringW(
    _flags: u32,
    _what: u32,
    _assoc: *const u16,
    _extra: *const u16,
    _out: *mut u16,
    _cch: *mut u32,
) -> u32 {
    0x8007_0483
}

// ---- Farben (HLS mit Wertebereich 0…240, wie in der Windows-Farbauswahl) -----------------------

const HLSMAX: i32 = 240;

fn rgb_to_hls(rgb: u32) -> (i32, i32, i32) {
    let (r, g, b) = ((rgb & 0xFF) as i32, ((rgb >> 8) & 0xFF) as i32, ((rgb >> 16) & 0xFF) as i32);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let l = ((mx + mn) * HLSMAX + 255) / 510;
    if mx == mn {
        return (160, l, 0); // unbunt: Farbton laut Doku 160 (2/3 von HLSMAX)
    }
    let d = mx - mn;
    let s = if l <= HLSMAX / 2 { (d * HLSMAX + (mx + mn) / 2) / (mx + mn) } else { (d * HLSMAX + (510 - mx - mn) / 2) / (510 - mx - mn) };
    let rd = ((mx - r) * (HLSMAX / 6) + d / 2) / d;
    let gd = ((mx - g) * (HLSMAX / 6) + d / 2) / d;
    let bd = ((mx - b) * (HLSMAX / 6) + d / 2) / d;
    let mut h = if r == mx {
        bd - gd
    } else if g == mx {
        HLSMAX / 3 + rd - bd
    } else {
        2 * HLSMAX / 3 + gd - rd
    };
    if h < 0 {
        h += HLSMAX;
    }
    if h > HLSMAX {
        h -= HLSMAX;
    }
    (h, l, s)
}
fn hue_to_rgb(n1: i32, n2: i32, mut h: i32) -> i32 {
    if h < 0 {
        h += HLSMAX;
    }
    if h > HLSMAX {
        h -= HLSMAX;
    }
    if h < HLSMAX / 6 {
        n1 + ((n2 - n1) * h + HLSMAX / 12) / (HLSMAX / 6)
    } else if h < HLSMAX / 2 {
        n2
    } else if h < 2 * HLSMAX / 3 {
        n1 + ((n2 - n1) * (2 * HLSMAX / 3 - h) + HLSMAX / 12) / (HLSMAX / 6)
    } else {
        n1
    }
}
fn hls_to_rgb(h: i32, l: i32, s: i32) -> u32 {
    let (r, g, b) = if s == 0 {
        let v = l * 255 / HLSMAX;
        (v, v, v)
    } else {
        let m2 = if l <= HLSMAX / 2 { (l * (HLSMAX + s) + HLSMAX / 2) / HLSMAX } else { l + s - (l * s + HLSMAX / 2) / HLSMAX };
        let m1 = 2 * l - m2;
        let f = |x: i32| ((hue_to_rgb(m1, m2, x) * 255 + HLSMAX / 2) / HLSMAX).clamp(0, 255);
        (f(h + HLSMAX / 3), f(h), f(h - HLSMAX / 3))
    };
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}
unsafe extern "win64" fn ColorRGBToHLS(rgb: u32, h: *mut u16, l: *mut u16, s: *mut u16) {
    let (hh, ll, ss) = rgb_to_hls(rgb);
    for (p, v) in [(h, hh), (l, ll), (s, ss)] {
        if !p.is_null() {
            *p = v as u16;
        }
    }
}
extern "win64" fn ColorHLSToRGB(h: u16, l: u16, s: u16) -> u32 {
    hls_to_rgb(h as i32, l as i32, s as i32)
}
/// Helligkeit ändern: `n` in Promille; relativ zur aktuellen Helligkeit, wenn `scale`, sonst von HLSMAX
extern "win64" fn ColorAdjustLuma(rgb: u32, n: i32, scale: Bool) -> u32 {
    if n == 0 {
        return rgb;
    }
    let (h, l, s) = rgb_to_hls(rgb);
    let l = if scale != 0 { l + l * n / 1000 } else { l + HLSMAX * n / 1000 };
    hls_to_rgb(h, l.clamp(0, HLSMAX), s)
}

/// IsOS (Ordinalzahl 437), Werte laut Microsoft-Dokumentation. NSIS-Installer entscheiden damit,
/// ob es eine 64-Bit-Sicht der Registry gibt; ohne sie lassen sie ihre Einträge still weg.
extern "win64" fn IsOS(what: u32) -> i32 {
    match what {
        // NT, NT 4 oder neuer, Windows 2000 oder neuer, XP oder neuer, Professional
        1 | 3 | 7 | 18 | 20 => 1,
        30 => crate::wow::active() as i32, // OS_WOW6432
        _ => 0,
    }
}

/// QISearch (Ordinalzahl 219): Schnittstelle in einer Tabelle QITAB { piid, dwOffset } suchen.
/// IUnknown meint den ersten Eintrag. Dokumentation „QISearch function“.
unsafe extern "win64" fn QISearch(this: usize, tab: *const u8, iid: *const u8, out: *mut u8) -> i32 {
    const IUNKNOWN: [u8; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
    let ps = crate::wow::ptr_size();
    if out.is_null() {
        return 0x8000_4003_u32 as i32; // E_POINTER
    }
    let want = (iid as *const [u8; 16]).read_unaligned();
    let mut e = tab;
    loop {
        let id = crate::wow::get_ptr(e) as *const [u8; 16];
        if id.is_null() {
            crate::wow::put_ptr(out, 0);
            return 0x8000_4002_u32 as i32; // E_NOINTERFACE
        }
        if id.read_unaligned() == want || want == IUNKNOWN {
            let obj = this.wrapping_add_signed((e.add(ps) as *const i32).read_unaligned() as isize);
            let vt = crate::wow::get_ptr(obj as *const u8) as *const u8;
            crate::wow::call_app(crate::wow::get_ptr(vt.add(ps)), &[obj]); // AddRef
            crate::wow::put_ptr(out, obj);
            return 0;
        }
        e = e.add(2 * ps);
    }
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut v = t![
        SHStrDupW,
        QISearch,
        IsOS,
        PathFileExistsW,
        PathFileExistsA,
        PathIsDirectoryW,
        PathIsDirectoryA,
        PathIsRelativeW,
        PathSkipRootW,
        PathSkipRootA,
        PathStripToRootW,
        PathStripToRootA,
        PathIsRelativeA,
        PathIsFileSpecW,
        PathIsFileSpecA,
        PathIsUNCW,
        PathIsRootW,
        PathIsRootA,
        PathIsURLW,
        PathIsURLA,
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
        PathAddExtensionW,
        PathRemoveArgsW,
        PathRemoveBlanksW,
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
        StrCmpLogicalW,
        StrCmpNIW,
        StrCmpNIA,
        StrStrIW,
        StrStrIA,
        StrSpnW,
        StrSpnA,
        StrCSpnW,
        StrCSpnA,
        StrCSpnIW,
        StrCSpnIA,
        StrPBrkW,
        StrPBrkA,
        StrChrW,
        StrChrA,
        StrChrIW,
        StrChrIA,
        StrRChrW,
        StrRChrA,
        StrRChrIW,
        StrRChrIA,
        StrStrW,
        StrStrA,
        StrCmpW,
        StrCmpCW,
        StrCmpCA,
        StrCmpNW,
        StrCmpNA,
        StrCmpICW,
        StrCmpICA,
        StrToIntW,
        StrToIntA,
        StrToIntExW,
        StrToIntExA,
        StrTrimW,
        StrTrimA,
        StrCpyW,
        StrCpyNW,
        StrCatW,
        StrCatBuffW,
        StrCatBuffA,
        StrDupW,
        StrDupA,
        StrIsIntlEqualW,
        StrIsIntlEqualA,
        StrCmpNCW,
        StrCmpNCA,
        StrCmpNICW,
        StrCmpNICA,
        SHAutoComplete,
        PathIsNetworkPathW,
        PathIsNetworkPathA,
        PathGetDriveNumberW,
        PathGetDriveNumberA,
        PathMatchSpecW,
        PathMatchSpecA,
        PathCanonicalizeW,
        PathCanonicalizeA,
        PathCompactPathExW,
        PathCompactPathW,
        PathCompactPathA,
        PathCreateFromUrlW,
        AssocQueryStringW,
        ColorRGBToHLS,
        ColorHLSToRGB,
        ColorAdjustLuma,
    ];
    v.push(("SHCreateMemStream", super::memstream::SHCreateMemStream as *const () as usize));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logischer_vergleich() {
        assert_eq!(logical_cmp("Datei2", "Datei10"), -1);
        assert_eq!(logical_cmp("datei10", "Datei2"), 1);
        assert_eq!(logical_cmp("a01", "a1"), 0);
        assert_eq!(logical_cmp("abc", "ABD"), -1);
        assert_eq!(logical_cmp("ab", "abc"), -1);
    }
    #[test]
    fn pfade_farben_adressen() {
        assert_eq!(canonicalize("C:\\a\\.\\b\\..\\c"), "C:\\a\\c");
        assert_eq!(canonicalize("C:\\.."), "C:\\");
        assert_eq!(compact("C:\\Programme\\Notepad++\\notepad++.exe", 25), "C:\\Prog...\\notepad++.exe");
        assert!(match_spec("C:\\x\\Brief.TXT", "*.doc;*.txt"));
        assert_eq!(path_from_url("file:///C:/a%20b/c.txt").as_deref(), Some("C:\\a b\\c.txt"));
        for rgb in [0x000000, 0xFFFFFF, 0x0000FF, 0x00FF00, 0xFF0000, 0x336699] {
            let (h, l, s) = rgb_to_hls(rgb);
            let back = hls_to_rgb(h, l, s);
            for k in 0..3 {
                let d = ((back >> (8 * k)) & 0xFF) as i32 - ((rgb >> (8 * k)) & 0xFF) as i32;
                assert!(d.abs() <= 2, "{rgb:06x} → {h},{l},{s} → {back:06x}");
            }
        }
        assert_eq!(rgb_to_hls(0x0000FF), (0, 120, 240));
    }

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
