#![allow(non_snake_case)]
//! version.dll: Versionsressource (RT_VERSION) einer PE-Datei lesen und darin suchen.
//!
//! Aufbau laut Microsoft-Doku „VS_VERSIONINFO“: Knoten aus wLength, wValueLength, wType, szKey
//! (UTF-16 mit Null), Auffüllung auf 4 Byte, Wert, Auffüllung, Kinder bis wLength. Wurzel ist
//! „VS_VERSION_INFO“ mit VS_FIXEDFILEINFO als Wert; darunter StringFileInfo und VarFileInfo.

use super::fs::str_w;
use crate::pe::PeFile;
use crate::{teb, wow};
use std::collections::BTreeSet;
use std::sync::Mutex;

const RT_VERSION: u32 = 16;
const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_RESOURCE_DATA_NOT_FOUND: u32 = 1812;
const ERROR_RESOURCE_TYPE_NOT_FOUND: u32 = 1813;

/// Rohdaten der ersten RT_VERSION-Ressource (erste Kennung, erste Sprache) einer PE-Datei
pub(crate) fn version_resource(bytes: &[u8]) -> Result<Vec<u8>, u32> {
    let pe = PeFile::parse(bytes).map_err(|_| ERROR_RESOURCE_DATA_NOT_FOUND)?;
    let dir = pe.dir(2);
    if dir.size == 0 {
        return Err(ERROR_RESOURCE_TYPE_NOT_FOUND);
    }
    let root = pe.rva_to_offset(dir.rva).ok_or(ERROR_RESOURCE_DATA_NOT_FOUND)?;
    let rd16 = |o: usize| bytes.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let rd32 = |o: usize| bytes.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    // Eintrag im Verzeichnis bei `d`: gesuchte Kennung oder (None) den ersten
    let entry = |d: usize, want: Option<u32>| -> Option<u32> {
        let named = rd16(d + 12)? as usize;
        let ids = rd16(d + 14)? as usize;
        for i in 0..named + ids {
            let e = d + 16 + 8 * i;
            let name = rd32(e)?;
            if want.is_none_or(|w| name & 0x8000_0000 == 0 && name == w) {
                return rd32(e + 4);
            }
        }
        None
    };
    let sub = |v: u32| (v & 0x8000_0000 != 0).then(|| root + (v & 0x7FFF_FFFF) as usize);
    let t = entry(root, Some(RT_VERSION)).ok_or(ERROR_RESOURCE_TYPE_NOT_FOUND)?;
    let names = sub(t).ok_or(ERROR_RESOURCE_DATA_NOT_FOUND)?;
    let langs = sub(entry(names, None).ok_or(ERROR_RESOURCE_DATA_NOT_FOUND)?).ok_or(ERROR_RESOURCE_DATA_NOT_FOUND)?;
    let leaf = entry(langs, None).ok_or(ERROR_RESOURCE_DATA_NOT_FOUND)?;
    if leaf & 0x8000_0000 != 0 {
        return Err(ERROR_RESOURCE_DATA_NOT_FOUND);
    }
    let de = root + leaf as usize;
    let (rva, size) = (rd32(de).ok_or(ERROR_RESOURCE_DATA_NOT_FOUND)?, rd32(de + 4).ok_or(ERROR_RESOURCE_DATA_NOT_FOUND)?);
    let off = pe.rva_to_offset(rva).ok_or(ERROR_RESOURCE_DATA_NOT_FOUND)?;
    bytes.get(off..off + size as usize).map(|b| b.to_vec()).ok_or(ERROR_RESOURCE_DATA_NOT_FOUND)
}

/// Einen Knoten des Versionsbaums anhängen; `vlen` zählt bei Text Zeichen, sonst Bytes
fn push_node(out: &mut Vec<u8>, key: &str, typ: u16, value: &[u8], vlen: u16, children: &[Vec<u8>]) {
    let start = out.len();
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(&vlen.to_le_bytes());
    out.extend_from_slice(&typ.to_le_bytes());
    for c in key.encode_utf16().chain(std::iter::once(0)) {
        out.extend_from_slice(&c.to_le_bytes());
    }
    out.resize(out.len().next_multiple_of(4), 0);
    out.extend_from_slice(value);
    out.resize(out.len().next_multiple_of(4), 0);
    for c in children {
        out.resize(out.len().next_multiple_of(4), 0);
        out.extend_from_slice(c);
    }
    let l = (out.len() - start) as u16;
    out[start..start + 2].copy_from_slice(&l.to_le_bytes());
}

/// Versionsangaben unserer eingebauten DLLs. Sie liegen nicht als Datei im System32-Ordner,
/// Programme fragen aber über sie nach der Windows-Version (Chromium: kernelbase.dll).
fn builtin_version(path: &str) -> Option<Vec<u8>> {
    let lower = path.to_ascii_lowercase().replace('/', "\\");
    let (dir, name) = lower.rsplit_once('\\').unwrap_or(("", &lower));
    let system = matches!(dir.rsplit('\\').next(), Some("" | "system32" | "syswow64"));
    let dll = name.strip_suffix(".dll")?;
    if !system || !super::is_builtin(dll) {
        return None;
    }
    let (major, minor, build) = super::sysinfo::VERSION;
    let high = major << 16 | minor;
    let low = build << 16;
    // VS_FIXEDFILEINFO: Kennung, Fassung 1.0, Datei- und Produktversion, Maske, keine Merkmale,
    // VOS_NT_WINDOWS32, VFT_DLL, keine Unterart, kein Datum
    let fixed: Vec<u8> =
        [0xFEEF_04BD, 0x1_0000, high, low, high, low, 0x3F, 0, 0x4_0004, 2, 0, 0, 0].iter().flat_map(|v: &u32| v.to_le_bytes()).collect();
    let version = format!("{major}.{minor}.{build}.0");
    let strings: Vec<Vec<u8>> = [
        ("CompanyName", "Nocta"),
        ("FileDescription", "Windows-Schicht von Nocta OS"),
        ("FileVersion", &version),
        ("InternalName", dll),
        ("OriginalFilename", name),
        ("ProductName", "Nocta OS"),
        ("ProductVersion", &version),
    ]
    .iter()
    .map(|(key, text)| {
        let value: Vec<u16> = text.encode_utf16().chain([0]).collect();
        let bytes: Vec<u8> = value.iter().flat_map(|c| c.to_le_bytes()).collect();
        let mut out = Vec::new();
        push_node(&mut out, key, 1, &bytes, value.len() as u16, &[]);
        out
    })
    .collect();
    let parent = |key: &str, children: &[Vec<u8>]| {
        let mut out = Vec::new();
        push_node(&mut out, key, 1, &[], 0, children);
        out
    };
    // Sprache 0x0407 (Deutsch), Zeichensatz 1200 (UTF-16)
    let string_info = parent("StringFileInfo", &[parent("040704b0", &strings)]);
    let mut translation = Vec::new();
    push_node(&mut translation, "Translation", 0, &[0x07, 0x04, 0xB0, 0x04], 4, &[]);
    let var_info = parent("VarFileInfo", &[translation]);
    let mut root = Vec::new();
    push_node(&mut root, "VS_VERSION_INFO", 0, &fixed, fixed.len() as u16, &[string_info, var_info]);
    Some(root)
}

/// Versionsressource der Datei `path`, ersatzweise die einer eingebauten DLL
unsafe fn load(path: *const u16) -> Result<Vec<u8>, u32> {
    let name = str_w(path).ok_or(ERROR_INVALID_PARAMETER)?;
    let unix = super::paths::to_unix(&name).map_err(|_| 3u32)?; // ERROR_PATH_NOT_FOUND
    match std::fs::read(unix) {
        Ok(b) => version_resource(&b),
        Err(_) => builtin_version(&name).ok_or(ERROR_FILE_NOT_FOUND),
    }
}

unsafe extern "win64" fn GetFileVersionInfoSizeW(path: *const u16, handle: *mut u32) -> u32 {
    if !handle.is_null() {
        *handle = 0;
    }
    match load(path) {
        Ok(v) => v.len() as u32,
        Err(e) => {
            teb::set_last_error(e);
            0
        }
    }
}
unsafe extern "win64" fn GetFileVersionInfoW(path: *const u16, _handle: u32, len: u32, out: *mut u8) -> i32 {
    if out.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    match load(path) {
        Ok(v) => {
            let n = v.len().min(len as usize);
            std::ptr::copy_nonoverlapping(v.as_ptr(), out, n);
            1
        }
        Err(e) => {
            teb::set_last_error(e);
            0
        }
    }
}
unsafe fn path_w(path: *const u8) -> Vec<u16> {
    String::from_utf8_lossy(super::cstr_bytes(path)).encode_utf16().chain([0]).collect()
}
unsafe extern "win64" fn GetFileVersionInfoSizeA(path: *const u8, handle: *mut u32) -> u32 {
    GetFileVersionInfoSizeW(path_w(path).as_ptr(), handle)
}
unsafe extern "win64" fn GetFileVersionInfoA(path: *const u8, handle: u32, len: u32, out: *mut u8) -> i32 {
    GetFileVersionInfoW(path_w(path).as_ptr(), handle, len, out)
}
unsafe extern "win64" fn GetFileVersionInfoSizeExW(_flags: u32, path: *const u16, handle: *mut u32) -> u32 {
    GetFileVersionInfoSizeW(path, handle)
}
unsafe extern "win64" fn GetFileVersionInfoExW(_flags: u32, path: *const u16, handle: u32, len: u32, out: *mut u8) -> i32 {
    GetFileVersionInfoW(path, handle, len, out)
}

/// Knoten bei `off` in `b`: (Länge, Wertlänge, Typ, Schlüssel, Versatz des Werts, Versatz der Kinder)
fn node(b: &[u8], off: usize) -> Option<(usize, usize, u16, String, usize, usize)> {
    let rd = |o: usize| b.get(o..o + 2).map(|x| u16::from_le_bytes([x[0], x[1]]));
    let len = rd(off)? as usize;
    let vlen = rd(off + 2)? as usize;
    let typ = rd(off + 4)?;
    let mut k = off + 6;
    let mut key = Vec::new();
    loop {
        let c = rd(k)?;
        k += 2;
        if c == 0 {
            break;
        }
        key.push(c);
    }
    let value = k.next_multiple_of(4);
    let vbytes = if typ == 1 { vlen * 2 } else { vlen };
    let children = (value + vbytes).next_multiple_of(4);
    if len < 6 || off + len > b.len() {
        return None;
    }
    Some((len, vlen, typ, String::from_utf16_lossy(&key), value, children))
}

/// Sucht `path` („\“, „\VarFileInfo\Translation“, „\StringFileInfo\040904B0\FileVersion“ …):
/// (Versatz des Werts, Länge – Text in Zeichen, sonst Byte)
pub(crate) fn query(b: &[u8], path: &str) -> Option<(usize, usize)> {
    query_typed(b, path).map(|(at, n, _)| (at, n))
}
/// Wie [`query`], dazu die Angabe, ob der Wert Text ist
fn query_typed(b: &[u8], path: &str) -> Option<(usize, usize, bool)> {
    let (len, vlen, mut typ, _, mut value, mut children) = node(b, 0)?;
    let mut end = len;
    let mut vl = vlen;
    for part in path.split('\\').filter(|p| !p.is_empty()) {
        let mut o = children;
        let mut found = None;
        while o + 6 <= end {
            let (l, v, t, key, val, ch) = node(b, o)?;
            if key.eq_ignore_ascii_case(part) {
                found = Some((o + l, v, t, val, ch));
                break;
            }
            o = (o + l).next_multiple_of(4);
        }
        let (e, v, t, val, ch) = found?;
        end = e;
        typ = t;
        vl = v;
        value = val;
        children = ch;
    }
    Some((value, vl, typ == 1))
}

unsafe extern "win64" fn VerQueryValueW(block: *const u8, sub: *const u16, out: *mut u8, len: *mut u32) -> i32 {
    if block.is_null() || out.is_null() {
        return 0;
    }
    let total = std::ptr::read_unaligned(block as *const u16) as usize;
    let b = std::slice::from_raw_parts(block, total);
    let path = str_w(sub).unwrap_or_default();
    match query(b, &path) {
        Some((off, vl)) if vl > 0 => {
            wow::put_ptr(out, block as usize + off);
            if !len.is_null() {
                *len = vl as u32;
            }
            1
        }
        _ => {
            teb::set_last_error(ERROR_RESOURCE_TYPE_NOT_FOUND);
            0
        }
    }
}

/// Umgewandelte Texte für [`VerQueryValueA`]: Das Programm bekommt einen Zeiger, den es nie freigibt;
/// jeder Text steht deshalb nur einmal hier.
static ANSI: Mutex<BTreeSet<&'static [u8]>> = Mutex::new(BTreeSet::new());

unsafe extern "win64" fn VerQueryValueA(block: *const u8, sub: *const u8, out: *mut u8, len: *mut u32) -> i32 {
    if block.is_null() || sub.is_null() || out.is_null() {
        return 0;
    }
    let total = std::ptr::read_unaligned(block as *const u16) as usize;
    let b = std::slice::from_raw_parts(block, total);
    let Some((off, n, text)) = query_typed(b, &String::from_utf8_lossy(super::cstr_bytes(sub))).filter(|q| q.1 > 0) else {
        teb::set_last_error(ERROR_RESOURCE_TYPE_NOT_FOUND);
        return 0;
    };
    let (at, n) = if text {
        let w: Vec<u16> = b[off..].chunks_exact(2).take(n).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
        let mut s = String::from_utf16_lossy(&w).into_bytes();
        s.push(0);
        let mut known = ANSI.lock().unwrap();
        let s: &'static [u8] = match known.get(s.as_slice()) {
            Some(k) => k,
            None => {
                let new: &'static [u8] = Box::leak(s.into_boxed_slice());
                known.insert(new);
                new
            }
        };
        (s.as_ptr() as usize, s.len())
    } else {
        (block as usize + off, n)
    };
    wow::put_ptr(out, at);
    if !len.is_null() {
        *len = n as u32;
    }
    1
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        GetFileVersionInfoSizeW,
        GetFileVersionInfoSizeA,
        GetFileVersionInfoW,
        GetFileVersionInfoA,
        GetFileVersionInfoSizeExW,
        GetFileVersionInfoExW,
        VerQueryValueW,
        VerQueryValueA,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versionsbaum_durchsuchen() {
        let text: Vec<u8> = "6.4.3\0".encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
        let mut s = Vec::new();
        push_node(&mut s, "FileVersion", 1, &text, 6, &[]);
        let mut table = Vec::new();
        push_node(&mut table, "040904b0", 1, &[], 0, &[s]);
        let mut sfi = Vec::new();
        push_node(&mut sfi, "StringFileInfo", 1, &[], 0, &[table]);
        let mut root = Vec::new();
        push_node(&mut root, "VS_VERSION_INFO", 0, &[0xBD, 0x04, 0xEF, 0xFE], 4, &[sfi]);
        assert_eq!(query(&root, "\\").map(|q| q.1), Some(4));
        let (off, n) = query(&root, "\\StringFileInfo\\040904B0\\FileVersion").unwrap();
        assert_eq!(n, 6);
        assert_eq!(&root[off..off + 10], &text[..10]);
        assert!(query(&root, "\\StringFileInfo\\040904B0\\ProductName").is_none());
    }

    #[test]
    fn eingebaute_dlls() {
        let v = builtin_version("C:\\Windows\\System32\\KernelBase.dll").unwrap();
        let (at, n) = query(&v, "\\").unwrap();
        assert_eq!((n, &v[at..at + 4]), (52, &0xFEEF_04BDu32.to_le_bytes()[..]));
        assert_eq!(v[at + 14..at + 16], 19045u16.to_le_bytes());
        let (at, n) = query(&v, "\\StringFileInfo\\040704b0\\ProductVersion").unwrap();
        let text: Vec<u16> = v[at..at + 2 * n].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        assert_eq!(String::from_utf16_lossy(&text), "10.0.19045.0\0");
        assert!(query(&v, "\\VarFileInfo\\Translation").is_some());
        assert!(builtin_version("C:\\Programme\\kernel32.dll").is_none());
        assert!(builtin_version("C:\\Windows\\System32\\gibtsnicht.dll").is_none());
    }
}
