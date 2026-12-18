//! ole32: COM-Grundgerüst (W7).
//!
//! Apartment-Initialisierung und Aufgabenspeicher sind echt. COM-Klassen: ShellLink
//! (Verknüpfungen, `shelllink.rs`); für alle anderen meldet CoCreateInstance ehrlich
//! REGDB_E_CLASSNOTREG (KI-PE-013).

#![allow(non_snake_case)]

use std::cell::Cell;

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_INVALIDARG: i32 = 0x8007_0057u32 as i32;
const E_POINTER: i32 = 0x8000_4003u32 as i32;
const REGDB_E_CLASSNOTREG: i32 = 0x8004_0154u32 as i32;

thread_local! {
    /// Wie oft dieser Thread COM initialisiert hat.
    static INIT: Cell<u32> = const { Cell::new(0) };
}

fn init() -> i32 {
    INIT.with(|c| {
        c.set(c.get() + 1);
        if c.get() == 1 {
            S_OK
        } else {
            S_FALSE
        }
    })
}
fn uninit() {
    INIT.with(|c| c.set(c.get().saturating_sub(1)));
}

extern "win64" fn CoInitialize(_reserved: usize) -> i32 {
    init()
}
extern "win64" fn CoInitializeEx(_reserved: usize, _model: u32) -> i32 {
    init()
}
extern "win64" fn CoUninitialize() {
    uninit()
}
extern "win64" fn OleInitialize(_reserved: usize) -> i32 {
    init()
}
extern "win64" fn OleUninitialize() {
    uninit()
}

fn guid_string(g: *const u8) -> String {
    if g.is_null() {
        return "(null)".into();
    }
    // SAFETY: GUID ist 16 Bytes groß; Zeiger stammt vom Programm.
    let b = unsafe { std::slice::from_raw_parts(g, 16) };
    let d1 = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let d2 = u16::from_le_bytes([b[4], b[5]]);
    let d3 = u16::from_le_bytes([b[6], b[7]]);
    format!(
        "{{{d1:08X}-{d2:04X}-{d3:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

unsafe extern "win64" fn CoCreateInstance(clsid: *const u8, _outer: usize, _ctx: u32, iid: *const u8, out: *mut usize) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    crate::wow::put_ptr(out as *mut u8, 0);
    if !clsid.is_null() && std::slice::from_raw_parts(clsid, 16) == super::shelllink::CLSID_SHELLLINK {
        return super::shelllink::create(iid, out);
    }
    eprintln!("nocta-pe: COM-Klasse {} ist nicht verfügbar (bisher nur ShellLink).", guid_string(clsid));
    REGDB_E_CLASSNOTREG
}

unsafe extern "win64" fn CoTaskMemAlloc(n: usize) -> *mut u8 {
    super::heap::malloc(n.max(1))
}
unsafe extern "win64" fn CoTaskMemRealloc(p: *mut u8, n: usize) -> *mut u8 {
    super::heap::realloc(p, n.max(1))
}
unsafe extern "win64" fn CoTaskMemFree(p: *mut u8) {
    super::heap::free(p)
}

/// `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}` → 16 Bytes.
pub fn parse_guid(s: &str) -> Option<[u8; 16]> {
    let s = s.trim().strip_prefix('{')?.strip_suffix('}')?;
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 5 || parts.iter().map(|p| p.len()).collect::<Vec<_>>() != [8, 4, 4, 4, 12] {
        return None;
    }
    let mut g = [0u8; 16];
    g[..4].copy_from_slice(&u32::from_str_radix(parts[0], 16).ok()?.to_le_bytes());
    g[4..6].copy_from_slice(&u16::from_str_radix(parts[1], 16).ok()?.to_le_bytes());
    g[6..8].copy_from_slice(&u16::from_str_radix(parts[2], 16).ok()?.to_le_bytes());
    let tail = format!("{}{}", parts[3], parts[4]);
    for i in 0..8 {
        g[8 + i] = u8::from_str_radix(&tail[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(g)
}

unsafe extern "win64" fn CLSIDFromString(s: *const u16, out: *mut u8) -> i32 {
    match super::fs::str_w(s).as_deref().and_then(parse_guid) {
        Some(g) if !out.is_null() => {
            std::ptr::copy_nonoverlapping(g.as_ptr(), out, 16);
            S_OK
        }
        _ => 0x8004_01F3u32 as i32, // CO_E_CLASSSTRING
    }
}
unsafe extern "win64" fn IIDFromString(s: *const u16, out: *mut u8) -> i32 {
    match super::fs::str_w(s).as_deref().and_then(parse_guid) {
        Some(g) if !out.is_null() => {
            std::ptr::copy_nonoverlapping(g.as_ptr(), out, 16);
            S_OK
        }
        _ => E_INVALIDARG,
    }
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        CoInitialize,
        CoInitializeEx,
        CoUninitialize,
        OleInitialize,
        OleUninitialize,
        CoCreateInstance,
        CoTaskMemAlloc,
        CoTaskMemRealloc,
        CoTaskMemFree,
        CLSIDFromString,
        IIDFromString,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_roundtrip() {
        let s = "{00021401-0000-0000-C000-000000000046}";
        let g = parse_guid(s).unwrap();
        assert_eq!(guid_string(g.as_ptr()), s);
        assert!(parse_guid("{0002140-0000-0000-C000-000000000046}").is_none());
    }
}
