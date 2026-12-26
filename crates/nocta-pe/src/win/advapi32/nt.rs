//! Registry über die native Schnittstelle von ntdll (`NtCreateKey`, `NtOpenKey`, …). Chromium liest und schreibt damit seine Startwerte, bevor advapi32
//! geladen ist. Dahinter steht dieselbe Registry wie bei den Reg*-Funktionen.
//!
//! Quellen: Microsoft-Dokumentation „ZwCreateKey“, „ZwOpenKeyEx“, „ZwQueryValueKey“,
//! „KEY_VALUE_PARTIAL_INFORMATION“, „ZwEnumerateKey“, „ZwEnumerateValueKey“, „ZwQueryKey“,
//! „KEY_FULL_INFORMATION“, „ZwFlushKey“, „NtRenameKey“ und „Registry Key Object Routines“
//! (Schreibweise der Pfade).

use super::super::ntstr::{put_unicode, text};
use super::super::{heap, ntfile::object_name};
use super::*;
use crate::wow;

const STATUS_BUFFER_OVERFLOW: u32 = 0x8000_0005;
const STATUS_NO_MORE_ENTRIES: u32 = 0x8000_001A;
const STATUS_INVALID_INFO_CLASS: u32 = 0xC000_0003;
const STATUS_UNSUCCESSFUL: u32 = 0xC000_0001;
const STATUS_INVALID_HANDLE: u32 = 0xC000_0008;
const STATUS_INVALID_PARAMETER: u32 = 0xC000_000D;
const STATUS_ACCESS_DENIED: u32 = 0xC000_0022;
const STATUS_BUFFER_TOO_SMALL: u32 = 0xC000_0023;
const STATUS_OBJECT_NAME_NOT_FOUND: u32 = 0xC000_0034;
const STATUS_OBJECT_PATH_SYNTAX_BAD: u32 = 0xC000_003B;
const STATUS_CANNOT_DELETE: u32 = 0xC000_0121;
const STATUS_NO_MEMORY: u32 = 0xC000_0017;

fn status(e: i32) -> u32 {
    match e {
        ERROR_SUCCESS => 0,
        ERROR_FILE_NOT_FOUND => STATUS_OBJECT_NAME_NOT_FOUND,
        ERROR_INVALID_HANDLE => STATUS_INVALID_HANDLE,
        ERROR_ACCESS_DENIED => STATUS_ACCESS_DENIED,
        _ => STATUS_UNSUCCESSFUL,
    }
}

/// `\REGISTRY\MACHINE\…` und `\REGISTRY\USER\…` → vordefinierter Schlüssel und Rest
fn split_root(path: &str) -> Result<(usize, String), u32> {
    let mut p = path.split('\\').filter(|p| !p.is_empty());
    if !path.starts_with('\\') || !p.next().is_some_and(|r| r.eq_ignore_ascii_case("registry")) {
        return Err(STATUS_OBJECT_PATH_SYNTAX_BAD);
    }
    let root = match p.next().map(str::to_ascii_lowercase).as_deref() {
        Some("machine") => HKEY_LOCAL_MACHINE,
        Some("user") => HKEY_USERS,
        _ => return Err(STATUS_OBJECT_NAME_NOT_FOUND),
    };
    Ok((root, p.collect::<Vec<_>>().join("\\")))
}

unsafe fn open_nt(out: *mut u8, oa: *const u8, create: bool, disp: *mut u32) -> u32 {
    if out.is_null() || oa.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    let Some((root, name)) = object_name(oa) else { return STATUS_INVALID_PARAMETER };
    let (key, sub) = match root {
        0 => match split_root(&name) {
            Ok(r) => r,
            Err(e) => return e,
        },
        r => (r, name),
    };
    match open(key, &sub, create) {
        Ok((h, new)) => {
            wow::put_ptr(out, h);
            // REG_CREATED_NEW_KEY / REG_OPENED_EXISTING_KEY
            if !disp.is_null() {
                disp.write_unaligned(if new { 1 } else { 2 });
            }
            0
        }
        Err(e) => status(e),
    }
}

unsafe extern "win64" fn NtCreateKey(
    out: *mut u8,
    _access: u32,
    oa: *const u8,
    _title: u32,
    _class: usize,
    _options: u32,
    disp: *mut u32,
) -> u32 {
    open_nt(out, oa, true, disp)
}
unsafe extern "win64" fn NtOpenKey(out: *mut u8, _access: u32, oa: *const u8) -> u32 {
    open_nt(out, oa, false, std::ptr::null_mut())
}
unsafe extern "win64" fn NtOpenKeyEx(out: *mut u8, _access: u32, oa: *const u8, _options: u32) -> u32 {
    open_nt(out, oa, false, std::ptr::null_mut())
}

/// Löscht den Schlüssel hinter dem Handle; das Handle selbst schließt das Programm noch
extern "win64" fn NtDeleteKey(h: usize) -> u32 {
    let parent = with(|r| {
        let (hive, path) = r.handles.get(&h).cloned().ok_or(STATUS_INVALID_HANDLE)?;
        if !children(r, hive, &path).is_empty() {
            return Err(STATUS_CANNOT_DELETE);
        }
        let (up, last) = path.rsplit_once('\\').unwrap_or(("", &path));
        if last.is_empty() {
            return Err(STATUS_CANNOT_DELETE);
        }
        Ok((new_handle(r, hive, up.to_string()), last.to_string()))
    });
    match parent {
        Ok((up, last)) => {
            let e = delete_key(up, &last, false);
            RegCloseKey(up);
            status(e)
        }
        Err(e) => e,
    }
}

unsafe extern "win64" fn NtDeleteValueKey(h: usize, name: *const u8) -> u32 {
    status(delete_value(h, &text(name)))
}
unsafe extern "win64" fn NtSetValueKey(h: usize, name: *const u8, _title: u32, t: u32, data: *const u8, cb: u32) -> u32 {
    if data.is_null() && cb != 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let d = if cb == 0 { Vec::new() } else { std::slice::from_raw_parts(data, cb as usize).to_vec() };
    status(set(h, "", &text(name), t, d))
}

/// KEY_VALUE_BASIC_, _FULL_ und _PARTIAL_INFORMATION (Klassen 0 bis 2)
unsafe extern "win64" fn NtQueryValueKey(h: usize, name: *const u8, class: u32, out: *mut u8, cap: u32, need: *mut u32) -> u32 {
    let name = text(name);
    match query(h, "", &name) {
        Ok((t, d)) => value_info(&name, t, &d, class, out, cap, need),
        Err(e) => status(e),
    }
}
/// Dieselben Klassen, der Wert kommt über seine laufende Nummer
unsafe extern "win64" fn NtEnumerateValueKey(h: usize, index: u32, class: u32, out: *mut u8, cap: u32, need: *mut u32) -> u32 {
    match values_of(h) {
        Ok(v) => match v.get(index as usize) {
            Some((name, t, d)) => value_info(name, *t, d, class, out, cap, need),
            None => STATUS_NO_MORE_ENTRIES,
        },
        Err(e) => status(e),
    }
}
unsafe fn value_info(name: &str, t: u32, d: &[u8], class: u32, out: *mut u8, cap: u32, need: *mut u32) -> u32 {
    let wide: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut b = [0u32.to_le_bytes(), t.to_le_bytes()].concat();
    let mut put = |v: usize| b.extend((v as u32).to_le_bytes());
    let fixed = match class {
        0 => {
            put(wide.len());
            b.extend(&wide);
            12
        }
        1 => {
            // Daten hinter dem Namen, auf acht Bytes ausgerichtet
            let at = (20 + wide.len()).next_multiple_of(8);
            put(at);
            put(d.len());
            put(wide.len());
            b.extend(&wide);
            b.resize(at, 0);
            b.extend(d);
            20
        }
        2 => {
            put(d.len());
            b.extend(d);
            12
        }
        _ => {
            eprintln!("nocta-pe: Registrywert über ntdll: Informationsklasse {class} wird nicht unterstützt");
            return STATUS_INVALID_PARAMETER;
        }
    };
    hand_out(&b, fixed, out, cap, need)
}
/// Kopiert, was passt. Reicht der Platz nicht einmal für den festen Teil, bleibt der Puffer unberührt.
unsafe fn hand_out(b: &[u8], fixed: usize, out: *mut u8, cap: u32, need: *mut u32) -> u32 {
    if !need.is_null() {
        need.write_unaligned(b.len() as u32);
    }
    if (cap as usize) < fixed || out.is_null() {
        return STATUS_BUFFER_TOO_SMALL;
    }
    let n = b.len().min(cap as usize);
    std::ptr::copy_nonoverlapping(b.as_ptr(), out, n);
    if n < b.len() {
        STATUS_BUFFER_OVERFLOW
    } else {
        0
    }
}

/// KEY_BASIC_, _NODE_, _FULL_ und _NAME_INFORMATION (Klassen 0 bis 3); Klassennamen und Schreibzeiten von
/// Schlüsseln führt Nocta nicht, sie sind leer
unsafe fn key_info(h: usize, class: u32, out: *mut u8, cap: u32, need: *mut u32) -> u32 {
    let path = match more::native_path(h) {
        Ok(p) => p,
        Err(e) => return status(e),
    };
    let wide = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    let name = wide(path.rsplit('\\').next().unwrap_or(&path));
    const NO_CLASS: u32 = u32::MAX; // ClassOffset ohne Klasse
    let mut b = vec![0u8; 12]; // LastWriteTime, TitleIndex
    let mut put = |v: &[u32]| b.extend(v.iter().flat_map(|v| v.to_le_bytes()));
    let fixed = match class {
        0 => {
            put(&[name.len() as u32]);
            b.extend(&name);
            16
        }
        1 => {
            put(&[NO_CLASS, 0, name.len() as u32]);
            b.extend(&name);
            24
        }
        2 => {
            let (kids, vals) = match (subkeys_of(h), values_of(h)) {
                (Ok(k), Ok(v)) => (k, v),
                (Err(e), _) | (_, Err(e)) => return status(e),
            };
            let len = |s: &str| s.encode_utf16().count() as u32 * 2;
            put(&[NO_CLASS, 0, kids.len() as u32, kids.iter().map(|k| len(k)).max().unwrap_or(0), 0, vals.len() as u32]);
            put(&[vals.iter().map(|v| len(&v.0)).max().unwrap_or(0), vals.iter().map(|v| v.2.len() as u32).max().unwrap_or(0)]);
            44
        }
        3 => {
            let full = wide(&path);
            b = (full.len() as u32).to_le_bytes().to_vec();
            b.extend(full);
            4
        }
        _ => return STATUS_INVALID_INFO_CLASS,
    };
    hand_out(&b, fixed, out, cap, need)
}
unsafe extern "win64" fn NtQueryKey(h: usize, class: u32, out: *mut u8, cap: u32, need: *mut u32) -> u32 {
    key_info(h, class, out, cap, need)
}
/// Auskunft über den Unterschlüssel mit der laufenden Nummer
unsafe extern "win64" fn NtEnumerateKey(h: usize, index: u32, class: u32, out: *mut u8, cap: u32, need: *mut u32) -> u32 {
    if class > 2 {
        return STATUS_INVALID_INFO_CLASS;
    }
    let kids = match subkeys_of(h) {
        Ok(k) => k,
        Err(e) => return status(e),
    };
    let Some(name) = kids.get(index as usize) else { return STATUS_NO_MORE_ENTRIES };
    match open(h, name, false) {
        Ok((sub, _)) => {
            let r = key_info(sub, class, out, cap, need);
            RegCloseKey(sub);
            r
        }
        Err(e) => status(e),
    }
}
extern "win64" fn NtFlushKey(h: usize) -> u32 {
    status(RegFlushKey(h))
}
/// Der Schlüssel behält sein Handle, der neue Name gilt neben dem alten Elternschlüssel
unsafe extern "win64" fn NtRenameKey(h: usize, name: *const u8) -> u32 {
    let mut n = super::super::ntstr::units(name);
    n.push(0);
    match more::RegRenameKey(h, std::ptr::null(), n.as_ptr()) {
        183 => 0xC000_0035, // STATUS_OBJECT_NAME_COLLISION
        87 => STATUS_INVALID_PARAMETER,
        e => status(e),
    }
}
/// Änderungen an der Registry werden nicht gemeldet, wie bei RegNotifyChangeKeyValue (KI-PE-010)
#[allow(clippy::too_many_arguments)]
extern "win64" fn NtNotifyChangeMultipleKeys(
    h: usize,
    _count: u32,
    _others: usize,
    _event: usize,
    _apc: usize,
    _apc_context: usize,
    _iosb: usize,
    _filter: u32,
    _tree: u8,
    _buffer: usize,
    _size: u32,
    _async: u8,
) -> u32 {
    match more::native_path(h) {
        Ok(_) => 0xC000_0002, // STATUS_NOT_IMPLEMENTED
        Err(e) => status(e),
    }
}

/// `\REGISTRY\USER\<SID>` des angemeldeten Benutzers; freigeben mit RtlFreeUnicodeString
unsafe extern "win64" fn RtlFormatCurrentUserKeyPath(us: *mut u8) -> u32 {
    let w = utf16(&format!("\\REGISTRY\\USER\\{}", super::super::security::user_sid_text()));
    let p = heap::malloc(w.len());
    if p.is_null() {
        return STATUS_NO_MEMORY;
    }
    std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
    put_unicode(us, w.len() - 2, w.len(), p as usize);
    0
}

pub fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        NtCreateKey,
        NtOpenKey,
        NtOpenKeyEx,
        NtDeleteKey,
        NtDeleteValueKey,
        NtSetValueKey,
        NtQueryValueKey,
        NtEnumerateKey,
        NtEnumerateValueKey,
        NtFlushKey,
        NtNotifyChangeMultipleKeys,
        NtQueryKey,
        NtRenameKey,
        RtlFormatCurrentUserKeyPath,
    ]
}
