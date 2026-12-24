//! Registry über die native Schnittstelle von ntdll (`NtCreateKey`, `NtOpenKey`, …) samt der dafür
//! nötigen Rtl-Zeichenketten. Chromium liest und schreibt damit seine Startwerte, bevor advapi32
//! geladen ist. Dahinter steht dieselbe Registry wie bei den Reg*-Funktionen.
//!
//! Quellen: Microsoft-Dokumentation „ZwCreateKey“, „ZwOpenKeyEx“, „ZwQueryValueKey“,
//! „KEY_VALUE_PARTIAL_INFORMATION“, „RtlInitUnicodeString“, „RtlFreeUnicodeString“ und „Registry
//! Key Object Routines“ (Schreibweise der Pfade).

use super::super::{heap, ntfile::object_name, wstr_len};
use super::*;
use crate::wow;

const STATUS_BUFFER_OVERFLOW: u32 = 0x8000_0005;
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

/// Text einer UNICODE_STRING { Length (Bytes), MaximumLength, Buffer }
unsafe fn text(us: *const u8) -> String {
    if us.is_null() {
        return String::new();
    }
    let n = (us as *const u16).read_unaligned() as usize / 2;
    let b = wow::get_ptr(us.add(wow::ptr_size())) as *const u16;
    let w: Vec<u16> = (0..n).map(|i| b.add(i).read_unaligned()).collect();
    String::from_utf16_lossy(&w)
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
    let (t, d) = match query(h, "", &name) {
        Ok(v) => v,
        Err(e) => return status(e),
    };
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
            b.extend(&d);
            20
        }
        2 => {
            put(d.len());
            b.extend(&d);
            12
        }
        _ => {
            eprintln!("nocta-pe: NtQueryValueKey: Informationsklasse {class} wird nicht unterstützt");
            return STATUS_INVALID_PARAMETER;
        }
    };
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

// ---- Rtl-Zeichenketten ------------------------------------------------------------------------

unsafe fn put_unicode(us: *mut u8, len: usize, max: usize, buf: usize) {
    (us as *mut u16).write_unaligned(len as u16);
    (us as *mut u16).add(1).write_unaligned(max as u16);
    wow::put_ptr(us.add(wow::ptr_size()), buf);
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
        RtlInitUnicodeString,
        RtlFreeUnicodeString,
        RtlFormatCurrentUserKeyPath,
    ]
}
