#![allow(non_snake_case)]
//! Shell-Namensraum für das Dateisystem: ITEMIDLIST-Funktionen (IL*), SHGetDesktopFolder,
//! SHBindToParent, SHParseDisplayName und die COM-Schnittstellen IShellFolder und IEnumIDList.
//!
//! Quellen: Microsoft-Dokumentation „ITEMIDLIST“, „SHITEMID“, „IShellFolder“ (shobjidl_core.h),
//! „IEnumIDList“, „SHCONTF“, „SFGAO“, „SHGDNF“, „STRRET“, „ILCombine“, „SHBindToParent“.
//!
//! PIDL-Format (für Programme undurchsichtig): je Pfadbestandteil ein SHITEMID
//! `cb (u16) | "NOCT" | Name UTF-16 mit NUL`, abgeschlossen mit cb = 0. Der erste Bestandteil
//! eines absoluten Pfads ist die Wurzel („C:\\“, „\\\\server\\share\\“). Die leere Liste ist der
//! Desktop. Abweichung von Windows (KI-PE-041): Der Desktop enthält hier direkt die Laufwerke
//! (kein „Dieser PC“, keine virtuellen Ordner wie Papierkorb oder Netzwerk); Kinder des
//! Desktops sind absolute PIDLs. CreateViewObject, BindToStorage und GetUIObjectOf
//! (Kontextmenü, Symbol, Datenobjekt) liefern E_NOTIMPL bzw. E_NOINTERFACE.

use super::fs::{str_a, str_w, unix};
use crate::wow;
use std::sync::atomic::{AtomicU32, Ordering};

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_NOTIMPL: i32 = 0x8000_4001u32 as i32;
const E_NOINTERFACE: i32 = 0x8000_4002u32 as i32;
const E_POINTER: i32 = 0x8000_4003u32 as i32;
const E_FAIL: i32 = 0x8000_4005u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057u32 as i32;
const E_OUTOFMEMORY: i32 = 0x8007_000Eu32 as i32;
/// HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND)
const E_FILE_NOT_FOUND: i32 = 0x8007_0002u32 as i32;
const TRUE: i32 = 1;
const FALSE: i32 = 0;

const MAGIC: &[u8; 4] = b"NOCT";

const fn guid(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> [u8; 16] {
    let a = d1.to_le_bytes();
    let b = d2.to_le_bytes();
    let c = d3.to_le_bytes();
    [a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d4[0], d4[1], d4[2], d4[3], d4[4], d4[5], d4[6], d4[7]]
}
const IID_IUNKNOWN: [u8; 16] = guid(0, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_ISHELLFOLDER: [u8; 16] = guid(0x0002_14E6, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IENUMIDLIST: [u8; 16] = guid(0x0002_14F2, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);

// ---- ITEMIDLIST ---------------------------------------------------------------------------

/// Bestandteile eines Windows-Pfads: Wurzel zuerst
pub fn split_path(path: &str) -> Vec<String> {
    let p = path.replace('/', "\\");
    let (root, rest) = if p.len() >= 2 && p.as_bytes()[1] == b':' {
        let r = p.get(3..).unwrap_or("");
        (format!("{}\\", &p[..2]), r.to_string())
    } else if let Some(unc) = p.strip_prefix("\\\\") {
        let mut it = unc.splitn(3, '\\');
        let server = it.next().unwrap_or("");
        let share = it.next().unwrap_or("");
        (format!("\\\\{server}\\{share}\\"), it.next().unwrap_or("").to_string())
    } else {
        return p.split('\\').filter(|s| !s.is_empty()).map(String::from).collect();
    };
    let mut v = vec![root];
    v.extend(rest.split('\\').filter(|s| !s.is_empty()).map(String::from));
    v
}

/// Bestandteile wieder zu einem Pfad
pub fn join_path(items: &[String]) -> String {
    let mut s = String::new();
    for (i, it) in items.iter().enumerate() {
        if i > 0 && !s.ends_with('\\') {
            s.push('\\');
        }
        s.push_str(it);
    }
    s
}

/// Neue PIDL (CoTaskMemAlloc-Speicher) aus Bestandteilen
pub fn make(items: &[String]) -> *mut u8 {
    let enc: Vec<Vec<u16>> = items.iter().map(|s| s.encode_utf16().chain([0]).collect()).collect();
    let total: usize = enc.iter().map(|w| 6 + w.len() * 2).sum::<usize>() + 2;
    // SAFETY: frischer Block passender Größe, Freigabe per CoTaskMemFree/ILFree
    unsafe {
        let p = super::heap::malloc(total);
        if p.is_null() {
            return p;
        }
        let mut off = 0;
        for w in &enc {
            let cb = 6 + w.len() * 2;
            (p.add(off) as *mut u16).write_unaligned(cb as u16);
            std::ptr::copy_nonoverlapping(MAGIC.as_ptr(), p.add(off + 2), 4);
            std::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, p.add(off + 6), w.len() * 2);
            off += cb;
        }
        (p.add(off) as *mut u16).write_unaligned(0);
        p
    }
}

/// Bestandteile einer PIDL; None bei fremden Einträgen
///
/// # Safety
/// `p` ist NULL oder eine gültige ITEMIDLIST.
pub unsafe fn items(p: *const u8) -> Option<Vec<String>> {
    if p.is_null() {
        return None;
    }
    let mut v = Vec::new();
    let mut off = 0;
    loop {
        let cb = (p.add(off) as *const u16).read_unaligned() as usize;
        if cb == 0 {
            return Some(v);
        }
        if cb < 8 || std::slice::from_raw_parts(p.add(off + 2), 4) != MAGIC {
            return None;
        }
        let n = (cb - 6) / 2;
        let w: Vec<u16> = (0..n).map(|i| (p.add(off + 6 + 2 * i) as *const u16).read_unaligned()).take_while(|&c| c != 0).collect();
        v.push(String::from_utf16_lossy(&w));
        off += cb;
    }
}

/// Größe in Bytes inklusive Abschluss (ILGetSize)
unsafe fn size_of(p: *const u8) -> usize {
    if p.is_null() {
        return 0;
    }
    let mut off = 0;
    loop {
        let cb = (p.add(off) as *const u16).read_unaligned() as usize;
        if cb == 0 {
            return off + 2;
        }
        off += cb;
    }
}

unsafe fn copy_bytes(p: *const u8, n: usize) -> *mut u8 {
    let q = super::heap::malloc(n + 2);
    if !q.is_null() {
        std::ptr::copy_nonoverlapping(p, q, n);
        (q.add(n) as *mut u16).write_unaligned(0);
    }
    q
}

unsafe extern "win64" fn ILGetSize(p: *const u8) -> u32 {
    size_of(p) as u32
}

unsafe extern "win64" fn ILGetNext(p: *const u8) -> usize {
    if p.is_null() {
        return 0;
    }
    let cb = (p as *const u16).read_unaligned() as usize;
    if cb == 0 {
        0
    } else {
        p.add(cb) as usize
    }
}

unsafe extern "win64" fn ILClone(p: *const u8) -> usize {
    if p.is_null() {
        return 0;
    }
    copy_bytes(p, size_of(p) - 2) as usize
}

unsafe extern "win64" fn ILCloneFirst(p: *const u8) -> usize {
    if p.is_null() {
        return 0;
    }
    copy_bytes(p, (p as *const u16).read_unaligned() as usize) as usize
}

unsafe extern "win64" fn ILCombine(a: *const u8, b: *const u8) -> usize {
    if a.is_null() && b.is_null() {
        return 0;
    }
    let la = if a.is_null() { 0 } else { size_of(a) - 2 };
    let lb = if b.is_null() { 0 } else { size_of(b) - 2 };
    let q = super::heap::malloc(la + lb + 2);
    if q.is_null() {
        return 0;
    }
    if la > 0 {
        std::ptr::copy_nonoverlapping(a, q, la);
    }
    if lb > 0 {
        std::ptr::copy_nonoverlapping(b, q.add(la), lb);
    }
    (q.add(la + lb) as *mut u16).write_unaligned(0);
    q as usize
}

unsafe extern "win64" fn ILFindLastID(p: *const u8) -> usize {
    if p.is_null() {
        return 0;
    }
    let mut off = 0;
    let mut last = 0;
    loop {
        let cb = (p.add(off) as *const u16).read_unaligned() as usize;
        if cb == 0 {
            return p.add(last) as usize;
        }
        last = off;
        off += cb;
    }
}

unsafe extern "win64" fn ILRemoveLastID(p: *mut u8) -> i32 {
    if p.is_null() || (p as *const u16).read_unaligned() == 0 {
        return FALSE;
    }
    let last = ILFindLastID(p) as *mut u8;
    (last as *mut u16).write_unaligned(0);
    TRUE
}

/// Vergleich zweier Einträge (Namen ohne Groß-/Kleinschreibung, wie das Dateisystem)
fn same_item(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

unsafe extern "win64" fn ILIsEqual(a: *const u8, b: *const u8) -> i32 {
    match (items(a), items(b)) {
        (Some(x), Some(y)) => (x.len() == y.len() && x.iter().zip(&y).all(|(p, q)| same_item(p, q))) as i32,
        _ => {
            (!a.is_null()
                && !b.is_null()
                && size_of(a) == size_of(b)
                && std::slice::from_raw_parts(a, size_of(a)) == std::slice::from_raw_parts(b, size_of(b))) as i32
        }
    }
}

unsafe extern "win64" fn ILIsParent(parent: *const u8, child: *const u8, immediate: i32) -> i32 {
    let (Some(p), Some(c)) = (items(parent), items(child)) else { return FALSE };
    if c.len() <= p.len() || !p.iter().zip(&c).all(|(x, y)| same_item(x, y)) {
        return FALSE;
    }
    (immediate == 0 || c.len() == p.len() + 1) as i32
}

/// ILFindChild: Zeiger in `child` hinter dem Teil, der `parent` entspricht
unsafe extern "win64" fn ILFindChild(parent: *const u8, child: *const u8) -> usize {
    let (Some(p), Some(c)) = (items(parent), items(child)) else { return 0 };
    if c.len() < p.len() || !p.iter().zip(&c).all(|(x, y)| same_item(x, y)) {
        return 0;
    }
    let mut off = 0;
    for _ in 0..p.len() {
        off += (child.add(off) as *const u16).read_unaligned() as usize;
    }
    child.add(off) as usize
}

/// Absoluter Windows-Pfad zu einer vorhandenen Datei/einem Ordner
fn exists(path: &str) -> bool {
    unix(path).is_some_and(|p| p.exists())
}

unsafe extern "win64" fn ILCreateFromPathW(p: *const u16) -> usize {
    match str_w(p) {
        Some(s) if exists(&s) => make(&split_path(&s)) as usize,
        _ => 0,
    }
}

unsafe extern "win64" fn ILCreateFromPathA(p: *const u8) -> usize {
    match str_a(p) {
        Some(s) if exists(&s) => make(&split_path(&s)) as usize,
        _ => 0,
    }
}

// ---- Attribute ----------------------------------------------------------------------------

const SFGAO_CANCOPY: u32 = 0x1;
const SFGAO_CANMOVE: u32 = 0x2;
const SFGAO_CANLINK: u32 = 0x4;
const SFGAO_CANRENAME: u32 = 0x10;
const SFGAO_CANDELETE: u32 = 0x20;
const SFGAO_HASPROPSHEET: u32 = 0x40;
const SFGAO_DROPTARGET: u32 = 0x100;
const SFGAO_LINK: u32 = 0x10000;
const SFGAO_READONLY: u32 = 0x40000;
const SFGAO_HIDDEN: u32 = 0x80000;
const SFGAO_STREAM: u32 = 0x40_0000;
const SFGAO_STORAGEANCESTOR: u32 = 0x80_0000;
const SFGAO_STORAGE: u32 = 0x8;
const SFGAO_FILESYSANCESTOR: u32 = 0x1000_0000;
const SFGAO_FOLDER: u32 = 0x2000_0000;
const SFGAO_FILESYSTEM: u32 = 0x4000_0000;
const SFGAO_HASSUBFOLDER: u32 = 0x8000_0000;

/// Attribute einer Datei/eines Ordners (Windows-Pfad); None, wenn es sie nicht gibt
fn attributes(path: &str) -> Option<u32> {
    let up = unix(path)?;
    let md = std::fs::metadata(&up).ok()?;
    let name = path.rsplit('\\').find(|s| !s.is_empty()).unwrap_or("");
    let mut a = SFGAO_FILESYSTEM | SFGAO_CANCOPY | SFGAO_CANMOVE | SFGAO_CANLINK | SFGAO_CANRENAME | SFGAO_CANDELETE | SFGAO_HASPROPSHEET;
    if md.is_dir() {
        a |= SFGAO_FOLDER | SFGAO_FILESYSANCESTOR | SFGAO_STORAGEANCESTOR | SFGAO_STORAGE | SFGAO_DROPTARGET;
        let has_sub = std::fs::read_dir(&up).map(|d| d.flatten().any(|e| e.file_type().is_ok_and(|t| t.is_dir()))).unwrap_or(false);
        if has_sub {
            a |= SFGAO_HASSUBFOLDER;
        }
    } else {
        a |= SFGAO_STREAM;
    }
    if md.permissions().readonly() {
        a |= SFGAO_READONLY;
    }
    if name.starts_with('.') {
        a |= SFGAO_HIDDEN;
    }
    if name.to_ascii_lowercase().ends_with(".lnk") {
        a |= SFGAO_LINK;
    }
    Some(a)
}

// ---- STRRET -------------------------------------------------------------------------------

const STRRET_WSTR: u32 = 0;
const STRRET_OFFSET: u32 = 1;
const STRRET_CSTR: u32 = 2;

/// STRRET { UINT uType; union { LPWSTR pOleStr; UINT uOffset; char cStr[260]; } } – die Union
/// ist zeigerausgerichtet (x64: Versatz 8, x86: 4)
unsafe fn put_strret(out: *mut u8, s: &str) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    let w: Vec<u16> = s.encode_utf16().chain([0]).collect();
    let m = super::heap::malloc(w.len() * 2) as *mut u16;
    if m.is_null() {
        return E_OUTOFMEMORY;
    }
    std::ptr::copy_nonoverlapping(w.as_ptr(), m, w.len());
    (out as *mut u32).write_unaligned(STRRET_WSTR);
    wow::put_ptr(out.add(wow::ptr_size()), m as usize);
    S_OK
}

/// Text eines STRRET (gibt pOleStr frei, wie die Doku für StrRetToStr/StrRetToBuf vorschreibt)
unsafe fn take_strret(sr: *mut u8, pidl: *const u8) -> Option<String> {
    if sr.is_null() {
        return None;
    }
    let ps = wow::ptr_size();
    match (sr as *const u32).read_unaligned() {
        STRRET_WSTR => {
            let p = wow::get_ptr(sr.add(ps)) as *mut u16;
            let s = str_w(p);
            if !p.is_null() {
                super::heap::free(p as *mut u8);
                wow::put_ptr(sr.add(ps), 0);
            }
            s
        }
        STRRET_OFFSET => {
            if pidl.is_null() {
                return None;
            }
            let off = (sr.add(ps) as *const u32).read_unaligned() as usize;
            str_a(pidl.add(off))
        }
        STRRET_CSTR => {
            let b = std::slice::from_raw_parts(sr.add(ps), 260);
            let n = b.iter().position(|&c| c == 0).unwrap_or(260);
            Some(String::from_utf8_lossy(&b[..n]).into_owned())
        }
        _ => None,
    }
}

unsafe extern "win64" fn StrRetToStrW(sr: *mut u8, pidl: *const u8, out: *mut usize) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    wow::put_ptr(out as *mut u8, 0);
    let Some(s) = take_strret(sr, pidl) else { return E_FAIL };
    let w: Vec<u16> = s.encode_utf16().chain([0]).collect();
    let m = super::heap::malloc(w.len() * 2) as *mut u16;
    if m.is_null() {
        return E_OUTOFMEMORY;
    }
    std::ptr::copy_nonoverlapping(w.as_ptr(), m, w.len());
    wow::put_ptr(out as *mut u8, m as usize);
    S_OK
}

unsafe extern "win64" fn StrRetToBufW(sr: *mut u8, pidl: *const u8, buf: *mut u16, cch: u32) -> i32 {
    if buf.is_null() || cch == 0 {
        return E_INVALIDARG;
    }
    let Some(s) = take_strret(sr, pidl) else {
        *buf = 0;
        return E_FAIL;
    };
    let w: Vec<u16> = s.encode_utf16().take(cch as usize - 1).collect();
    std::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
    *buf.add(w.len()) = 0;
    S_OK
}

unsafe extern "win64" fn StrRetToBufA(sr: *mut u8, pidl: *const u8, buf: *mut u8, cch: u32) -> i32 {
    if buf.is_null() || cch == 0 {
        return E_INVALIDARG;
    }
    let Some(s) = take_strret(sr, pidl) else {
        *buf = 0;
        return E_FAIL;
    };
    let b = &s.as_bytes()[..s.len().min(cch as usize - 1)];
    std::ptr::copy_nonoverlapping(b.as_ptr(), buf, b.len());
    *buf.add(b.len()) = 0;
    S_OK
}

// ---- COM-Gerüst ---------------------------------------------------------------------------

/// Funktionszeigertabelle; nur lesend benutzt, daher zwischen Threads teilbar.
struct Vtbl<const N: usize>([*const (); N]);
// SAFETY: unveränderliche Tabelle von Funktionsadressen.
unsafe impl<const N: usize> Sync for Vtbl<N> {}
impl<const N: usize> Vtbl<N> {
    /// In 32-Bit-Programmen Sprungstellen (D-030); `argc` inklusive `this`. Einmal je Prozess.
    fn ptr(&self, argc: &[u8; N], cache: &std::sync::OnceLock<usize>) -> *const usize {
        *cache.get_or_init(|| if wow::active() { wow::com_vtable(&self.0, argc) } else { self.0.as_ptr() as usize }) as *const usize
    }
}
macro_rules! vt {
    ($($f:expr),* $(,)?) => { Vtbl([$($f as *const ()),*]) };
}

// ---- IShellFolder -------------------------------------------------------------------------

#[repr(C)]
struct Folder {
    vtbl: *const usize,
    refs: AtomicU32,
    /// Bestandteile des Ordners; leer = Desktop
    base: Vec<String>,
}

unsafe fn folder<'a>(this: usize) -> &'a mut Folder {
    &mut *(this as *mut Folder)
}

/// Neues IShellFolder-Objekt (Referenz 1) als Schnittstellenzeiger
fn new_folder(base: Vec<String>) -> usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    Box::into_raw(Box::new(Folder { vtbl: FOLDER_VTBL.ptr(&FOLDER_ARGC, &VT), refs: AtomicU32::new(1), base })) as usize
}

fn iid_is(iid: *const u8, want: &[u8; 16]) -> bool {
    // SAFETY: GUID des Programms (16 Bytes)
    !iid.is_null() && unsafe { std::slice::from_raw_parts(iid, 16) } == want
}

unsafe extern "win64" fn f_qi(this: usize, iid: *const u8, out: *mut usize) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    if iid_is(iid, &IID_IUNKNOWN) || iid_is(iid, &IID_ISHELLFOLDER) {
        folder(this).refs.fetch_add(1, Ordering::SeqCst);
        wow::put_ptr(out as *mut u8, this);
        return S_OK;
    }
    wow::put_ptr(out as *mut u8, 0);
    E_NOINTERFACE
}
unsafe extern "win64" fn f_add(this: usize) -> u32 {
    folder(this).refs.fetch_add(1, Ordering::SeqCst) + 1
}
unsafe extern "win64" fn f_rel(this: usize) -> u32 {
    let n = folder(this).refs.fetch_sub(1, Ordering::SeqCst) - 1;
    if n == 0 {
        drop(Box::from_raw(this as *mut Folder));
    }
    n
}

/// Vollständige Bestandteile zu einer PIDL relativ zum Ordner
unsafe fn full(f: &Folder, pidl: *const u8) -> Option<Vec<String>> {
    let rel = items(pidl)?;
    let mut v = f.base.clone();
    v.extend(rel);
    Some(v)
}

unsafe extern "win64" fn f_parse(
    this: usize,
    _hwnd: usize,
    _bc: usize,
    name: *const u16,
    eaten: *mut u32,
    out: *mut usize,
    attrs: *mut u32,
) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    wow::put_ptr(out as *mut u8, 0);
    let Some(s) = str_w(name) else { return E_INVALIDARG };
    let f = folder(this);
    let parts = split_path(&s);
    let absolute = parts.first().is_some_and(|r| r.ends_with('\\'));
    let (full_items, rel) = if absolute {
        if !f.base.is_empty() {
            return E_INVALIDARG;
        }
        (parts.clone(), parts)
    } else if f.base.is_empty() {
        // Desktop: relative Namen liegen im Desktop-Verzeichnis
        let Some(desk) = super::shell32::csidl_path(0x10) else { return E_FAIL };
        let mut v = split_path(&desk);
        v.extend(parts);
        (v.clone(), v)
    } else {
        let mut v = f.base.clone();
        v.extend(parts.iter().cloned());
        (v, parts)
    };
    let path = join_path(&full_items);
    let Some(a) = attributes(&path) else { return E_FILE_NOT_FOUND };
    let p = make(&rel);
    if p.is_null() {
        return E_OUTOFMEMORY;
    }
    if !eaten.is_null() {
        eaten.write_unaligned(s.encode_utf16().count() as u32);
    }
    if !attrs.is_null() {
        attrs.write_unaligned(attrs.read_unaligned() & a);
    }
    wow::put_ptr(out as *mut u8, p as usize);
    S_OK
}

const SHCONTF_FOLDERS: u32 = 0x20;
const SHCONTF_NONFOLDERS: u32 = 0x40;
const SHCONTF_INCLUDEHIDDEN: u32 = 0x80;

unsafe extern "win64" fn f_enum(this: usize, _hwnd: usize, flags: u32, out: *mut usize) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    let f = folder(this);
    let mut list: Vec<Vec<String>> = Vec::new();
    if f.base.is_empty() {
        if flags & SHCONTF_FOLDERS != 0 {
            list = super::paths::drive_letters().into_iter().map(|d| vec![format!("{d}:\\")]).collect();
        }
    } else {
        let path = join_path(&f.base);
        let Some(up) = unix(&path) else { return E_FILE_NOT_FOUND };
        let Ok(rd) = std::fs::read_dir(&up) else { return E_FILE_NOT_FOUND };
        let mut names: Vec<(bool, String)> = rd
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                let dir = e.path().is_dir();
                let want = if dir { flags & SHCONTF_FOLDERS != 0 } else { flags & SHCONTF_NONFOLDERS != 0 };
                let hidden_ok = !n.starts_with('.') || flags & SHCONTF_INCLUDEHIDDEN != 0;
                (want && hidden_ok).then_some((dir, n))
            })
            .collect();
        names.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
        list = names.into_iter().map(|(_, n)| vec![n]).collect();
    }
    wow::put_ptr(out as *mut u8, new_enum(list, 0));
    S_OK
}

unsafe extern "win64" fn f_bind(this: usize, pidl: *const u8, _bc: usize, iid: *const u8, out: *mut usize) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    wow::put_ptr(out as *mut u8, 0);
    let Some(v) = full(folder(this), pidl) else { return E_INVALIDARG };
    if !iid_is(iid, &IID_ISHELLFOLDER) && !iid_is(iid, &IID_IUNKNOWN) {
        return E_NOINTERFACE;
    }
    match attributes(&join_path(&v)) {
        Some(a) if a & SFGAO_FOLDER != 0 => {
            wow::put_ptr(out as *mut u8, new_folder(v));
            S_OK
        }
        Some(_) => E_FAIL,
        None => E_FILE_NOT_FOUND,
    }
}

unsafe extern "win64" fn f_bind_storage(_this: usize, _pidl: *const u8, _bc: usize, _iid: *const u8, out: *mut usize) -> i32 {
    if !out.is_null() {
        wow::put_ptr(out as *mut u8, 0);
    }
    E_NOTIMPL
}

/// Vergleichsergebnis als HRESULT (Code im unteren Wort, laut Doku)
fn cmp_hr(o: std::cmp::Ordering) -> i32 {
    match o {
        std::cmp::Ordering::Less => 0xFFFF,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}

unsafe extern "win64" fn f_compare(this: usize, lparam: isize, a: *const u8, b: *const u8) -> i32 {
    let f = folder(this);
    let (Some(x), Some(y)) = (full(f, a), full(f, b)) else { return E_INVALIDARG };
    let n = f.base.len();
    // erster unterschiedlicher Bestandteil unterhalb des Ordners
    for i in n..x.len().min(y.len()) {
        if !same_item(&x[i], &y[i]) {
            let pa = join_path(&x[..=i]);
            let pb = join_path(&y[..=i]);
            let ma = unix(&pa).and_then(|p| std::fs::metadata(p).ok());
            let mb = unix(&pb).and_then(|p| std::fs::metadata(p).ok());
            let da = ma.as_ref().is_some_and(|m| m.is_dir());
            let db = mb.as_ref().is_some_and(|m| m.is_dir());
            // Ordner vor Dateien, dann die gewünschte Spalte, dann Name
            let by_name = x[i].to_lowercase().cmp(&y[i].to_lowercase());
            let o = db.cmp(&da).then_with(|| match lparam & 0xFFFF {
                1 => ma.as_ref().map(|m| m.len()).cmp(&mb.as_ref().map(|m| m.len())).then(by_name),
                3 => ma.as_ref().and_then(|m| m.modified().ok()).cmp(&mb.as_ref().and_then(|m| m.modified().ok())).then(by_name),
                _ => by_name,
            });
            return cmp_hr(o);
        }
    }
    cmp_hr(x.len().cmp(&y.len()))
}

unsafe extern "win64" fn f_view(_this: usize, _hwnd: usize, _iid: *const u8, out: *mut usize) -> i32 {
    if !out.is_null() {
        wow::put_ptr(out as *mut u8, 0);
    }
    E_NOTIMPL
}

unsafe extern "win64" fn f_attrs(this: usize, n: u32, apidl: *const u8, inout: *mut u32) -> i32 {
    if inout.is_null() {
        return E_POINTER;
    }
    let f = folder(this);
    let mut acc = u32::MAX;
    for i in 0..n as usize {
        let p = wow::get_ptr(apidl.add(i * wow::ptr_size())) as *const u8;
        let Some(v) = full(f, p) else { return E_INVALIDARG };
        let Some(a) = attributes(&join_path(&v)) else { return E_FILE_NOT_FOUND };
        acc &= a;
    }
    if n == 0 {
        acc = if f.base.is_empty() {
            SFGAO_FOLDER | SFGAO_FILESYSANCESTOR | SFGAO_HASSUBFOLDER
        } else {
            attributes(&join_path(&f.base)).unwrap_or(0)
        };
    }
    inout.write_unaligned(inout.read_unaligned() & acc);
    S_OK
}

unsafe extern "win64" fn f_ui(
    _this: usize,
    _hwnd: usize,
    _n: u32,
    _apidl: *const u8,
    _iid: *const u8,
    _r: *mut u32,
    out: *mut usize,
) -> i32 {
    if !out.is_null() {
        wow::put_ptr(out as *mut u8, 0);
    }
    E_NOINTERFACE
}

const SHGDN_INFOLDER: u32 = 0x1;
const SHGDN_FORPARSING: u32 = 0x8000;

unsafe extern "win64" fn f_name(this: usize, pidl: *const u8, flags: u32, out: *mut u8) -> i32 {
    let f = folder(this);
    let Some(v) = full(f, pidl) else { return E_INVALIDARG };
    if v.is_empty() {
        let desk = super::shell32::csidl_path(0x10).unwrap_or_default();
        return put_strret(out, if flags & SHGDN_FORPARSING != 0 { &desk } else { "Desktop" });
    }
    let last = v.last().unwrap();
    let is_root = v.len() == 1;
    let s = if flags & SHGDN_FORPARSING != 0 && flags & SHGDN_INFOLDER == 0 {
        join_path(&v)
    } else if is_root && flags & SHGDN_FORPARSING == 0 {
        // Anzeigename eines Laufwerks
        nocta_i18n::tf!("Laufwerk ({})", "Drive ({})", last.trim_end_matches('\\'))
    } else {
        last.clone()
    };
    put_strret(out, &s)
}

unsafe extern "win64" fn f_set_name(this: usize, _hwnd: usize, pidl: *const u8, name: *const u16, _flags: u32, out: *mut usize) -> i32 {
    if !out.is_null() {
        wow::put_ptr(out as *mut u8, 0);
    }
    let f = folder(this);
    let (Some(v), Some(new)) = (full(f, pidl), str_w(name)) else { return E_INVALIDARG };
    if v.len() < 2 || new.is_empty() || new.contains(['\\', '/']) {
        return E_INVALIDARG;
    }
    let mut w = v.clone();
    *w.last_mut().unwrap() = new.clone();
    let (Some(from), Some(to)) = (unix(&join_path(&v)), unix(&join_path(&w))) else { return E_INVALIDARG };
    if std::fs::rename(&from, &to).is_err() {
        return E_FAIL;
    }
    if !out.is_null() {
        let rel_len = items(pidl).map_or(1, |r| r.len());
        wow::put_ptr(out as *mut u8, make(&w[w.len() - rel_len..]) as usize);
    }
    S_OK
}

// IShellFolder (shobjidl_core.h): IUnknown, ParseDisplayName, EnumObjects, BindToObject,
// BindToStorage, CompareIDs, CreateViewObject, GetAttributesOf, GetUIObjectOf,
// GetDisplayNameOf, SetNameOf
static FOLDER_VTBL: Vtbl<13> =
    vt![f_qi, f_add, f_rel, f_parse, f_enum, f_bind, f_bind_storage, f_compare, f_view, f_attrs, f_ui, f_name, f_set_name];
const FOLDER_ARGC: [u8; 13] = [3, 1, 1, 7, 4, 5, 5, 4, 4, 4, 7, 4, 6];

// ---- IEnumIDList --------------------------------------------------------------------------

#[repr(C)]
struct Enum {
    vtbl: *const usize,
    refs: AtomicU32,
    list: Vec<Vec<String>>,
    pos: usize,
}

unsafe fn enm<'a>(this: usize) -> &'a mut Enum {
    &mut *(this as *mut Enum)
}

fn new_enum(list: Vec<Vec<String>>, pos: usize) -> usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    Box::into_raw(Box::new(Enum { vtbl: ENUM_VTBL.ptr(&ENUM_ARGC, &VT), refs: AtomicU32::new(1), list, pos })) as usize
}

unsafe extern "win64" fn e_qi(this: usize, iid: *const u8, out: *mut usize) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    if iid_is(iid, &IID_IUNKNOWN) || iid_is(iid, &IID_IENUMIDLIST) {
        enm(this).refs.fetch_add(1, Ordering::SeqCst);
        wow::put_ptr(out as *mut u8, this);
        return S_OK;
    }
    wow::put_ptr(out as *mut u8, 0);
    E_NOINTERFACE
}
unsafe extern "win64" fn e_add(this: usize) -> u32 {
    enm(this).refs.fetch_add(1, Ordering::SeqCst) + 1
}
unsafe extern "win64" fn e_rel(this: usize) -> u32 {
    let n = enm(this).refs.fetch_sub(1, Ordering::SeqCst) - 1;
    if n == 0 {
        drop(Box::from_raw(this as *mut Enum));
    }
    n
}
unsafe extern "win64" fn e_next(this: usize, n: u32, out: *mut u8, fetched: *mut u32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    let e = enm(this);
    let mut k = 0;
    while (k as u32) < n && e.pos < e.list.len() {
        wow::put_ptr(out.add(k * wow::ptr_size()), make(&e.list[e.pos]) as usize);
        e.pos += 1;
        k += 1;
    }
    if !fetched.is_null() {
        fetched.write_unaligned(k as u32);
    }
    if k as u32 == n {
        S_OK
    } else {
        S_FALSE
    }
}
unsafe extern "win64" fn e_skip(this: usize, n: u32) -> i32 {
    let e = enm(this);
    let left = e.list.len() - e.pos;
    e.pos += (n as usize).min(left);
    if n as usize <= left {
        S_OK
    } else {
        S_FALSE
    }
}
unsafe extern "win64" fn e_reset(this: usize) -> i32 {
    enm(this).pos = 0;
    S_OK
}
unsafe extern "win64" fn e_clone(this: usize, out: *mut usize) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    let e = enm(this);
    wow::put_ptr(out as *mut u8, new_enum(e.list.clone(), e.pos));
    S_OK
}

static ENUM_VTBL: Vtbl<7> = vt![e_qi, e_add, e_rel, e_next, e_skip, e_reset, e_clone];
const ENUM_ARGC: [u8; 7] = [3, 1, 1, 4, 2, 1, 2];

// ---- shell32-Einstiegspunkte --------------------------------------------------------------

unsafe extern "win64" fn SHGetDesktopFolder(out: *mut usize) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    wow::put_ptr(out as *mut u8, new_folder(Vec::new()));
    S_OK
}

/// SHBindToParent: Ordner der vorletzten Ebene und Zeiger auf den letzten Eintrag in `pidl`
unsafe extern "win64" fn SHBindToParent(pidl: *const u8, iid: *const u8, out: *mut usize, last: *mut usize) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    wow::put_ptr(out as *mut u8, 0);
    let Some(v) = items(pidl) else { return E_INVALIDARG };
    if v.is_empty() {
        return E_INVALIDARG;
    }
    if !iid_is(iid, &IID_ISHELLFOLDER) && !iid_is(iid, &IID_IUNKNOWN) {
        return E_NOINTERFACE;
    }
    wow::put_ptr(out as *mut u8, new_folder(v[..v.len() - 1].to_vec()));
    if !last.is_null() {
        wow::put_ptr(last as *mut u8, ILFindLastID(pidl));
    }
    S_OK
}

unsafe extern "win64" fn SHParseDisplayName(name: *const u16, _bc: usize, out: *mut usize, want: u32, got: *mut u32) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    wow::put_ptr(out as *mut u8, 0);
    let Some(s) = str_w(name) else { return E_INVALIDARG };
    let Some(a) = attributes(&s) else { return E_FILE_NOT_FOUND };
    wow::put_ptr(out as *mut u8, make(&split_path(&s)) as usize);
    if !got.is_null() {
        got.write_unaligned(a & want);
    }
    S_OK
}

pub fn shell32_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        ILGetSize,
        ILGetNext,
        ILClone,
        ILCloneFirst,
        ILCombine,
        ILFindLastID,
        ILRemoveLastID,
        ILIsEqual,
        ILIsParent,
        ILFindChild,
        ILCreateFromPathW,
        ILCreateFromPathA,
        SHGetDesktopFolder,
        SHBindToParent,
        SHParseDisplayName,
    ]
}

pub fn shlwapi_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![StrRetToStrW, StrRetToBufW, StrRetToBufA]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pidl_bestandteile() {
        assert_eq!(split_path("C:\\Users\\x\\"), vec!["C:\\", "Users", "x"]);
        assert_eq!(split_path("\\\\srv\\share\\a"), vec!["\\\\srv\\share\\", "a"]);
        assert_eq!(join_path(&split_path("C:\\Users\\x")), "C:\\Users\\x");
        assert_eq!(join_path(&split_path("C:\\")), "C:\\");
        let p = make(&split_path("C:\\a\\b"));
        // SAFETY: eben erzeugte PIDLs
        unsafe {
            assert_eq!(items(p).unwrap(), vec!["C:\\", "a", "b"]);
            let last = ILFindLastID(p) as *const u8;
            assert_eq!(items(last).unwrap(), vec!["b"]);
            let parent = ILClone(p) as *mut u8;
            assert_eq!(ILRemoveLastID(parent), TRUE);
            assert_eq!(ILIsParent(parent, p, TRUE), TRUE);
            let again = ILCombine(parent, last) as *const u8;
            assert_eq!(ILIsEqual(again, p), TRUE);
            assert_eq!(ILGetSize(p) as usize, size_of(again));
            assert_eq!(items(ILFindChild(parent, p) as *const u8).unwrap(), vec!["b"]);
        }
        assert_eq!(cmp_hr(std::cmp::Ordering::Less), 0xFFFF);
    }
}
