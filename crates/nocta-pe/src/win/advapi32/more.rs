//! Seltenere Registry-Funktionen: Standardwert, Umbenennen, Rechte und der Name hinter einem Handle.
//!
//! Quellen: Microsoft-Dokumentation „RegOpenCurrentUser“, „RegQueryValueW“, „RegRenameKey“, „RegGetKeySecurity“,
//! „RegSetKeySecurity“, „RegSaveKeyExW“, „RegRestoreKeyW“, „ZwQueryKey“, „KEY_NAME_INFORMATION“ und „SHDeleteKeyW“.

use super::*;
use crate::win::{aclapi, security};

const ERROR_INVALID_PARAMETER: i32 = 87;
const ERROR_INSUFFICIENT_BUFFER: i32 = 122;
const ERROR_ALREADY_EXISTS: i32 = 183;
const ERROR_PRIVILEGE_NOT_HELD: i32 = 1314;
const ERROR_INVALID_SECURITY_DESCR: i32 = 1338;

/// Threads geben sich nie als ein anderer Benutzer aus: Es ist immer der angemeldete
unsafe extern "win64" fn RegOpenCurrentUser(sam: u32, out: *mut usize) -> i32 {
    RegOpenKeyExW(HKEY_CURRENT_USER, std::ptr::null(), 0, sam, out)
}
/// Standardwert eines Schlüssels als Text; fehlt er, ist er leer
unsafe extern "win64" fn RegQueryValueW(hkey: usize, sub: *const u16, data: *mut u8, cb: *mut u32) -> i32 {
    let sub = arg_w(sub);
    match query(hkey, &sub, "") {
        Ok((t, d)) if is_str(t) => out_data(&d, data, cb),
        Ok(_) => 13, // ERROR_INVALID_DATA
        Err(ERROR_FILE_NOT_FOUND) => match open(hkey, &sub, false) {
            Ok((h, _)) => {
                RegCloseKey(h);
                out_data(&[0, 0], data, cb)
            }
            Err(e) => e,
        },
        Err(e) => e,
    }
}
/// Hängt den Schlüssel samt allem darunter unter einen neuen Namen
unsafe extern "win64" fn RegRenameKey(hkey: usize, sub: *const u16, new: *const u16) -> i32 {
    let (sub, new) = (norm(&arg_w(sub)), arg_w(new));
    if new.is_empty() || new.contains('\\') {
        return ERROR_INVALID_PARAMETER;
    }
    // Ohne `sub` geht es um den Schlüssel hinter dem Handle: Umbenannt wird er von seinem Elternschlüssel aus
    let place = with(|r| {
        let (h, path) = locate(r, hkey, &sub)?;
        if !exists(r, h, &path) {
            return Err(ERROR_FILE_NOT_FOUND);
        }
        let (up, last) = path.rsplit_once('\\').unwrap_or(("", &path));
        if last.is_empty() {
            return Err(ERROR_ACCESS_DENIED);
        }
        let target = join(up, &new);
        if !last.eq_ignore_ascii_case(&new) && exists(r, h, &target) {
            return Err(ERROR_ALREADY_EXISTS);
        }
        Ok((new_handle(r, h, up.to_string()), last.to_string(), h, path.clone(), target))
    });
    let (up, last, hive, old, target) = match place {
        Ok(p) => p,
        Err(e) => return e,
    };
    let e = if last.eq_ignore_ascii_case(&new) { ERROR_SUCCESS } else { rename(up, &last, &new) };
    RegCloseKey(up);
    if e == ERROR_SUCCESS {
        // Offene Handles zeigen weiter auf denselben Schlüssel
        let (from, under) = (lower(&old), format!("{}\\", lower(&old)));
        with(|r| {
            for (h, p) in r.handles.values_mut() {
                let l = lower(p);
                if *h == hive && (l == from || l.starts_with(&under)) {
                    *p = format!("{target}{}", &p[old.len()..]);
                }
            }
        });
    }
    e
}
fn rename(up: usize, old: &str, new: &str) -> i32 {
    let (to, _) = match open(up, new, true) {
        Ok(h) => h,
        Err(e) => return e,
    };
    let e = copy_tree(up, old, to);
    RegCloseKey(to);
    match e {
        ERROR_SUCCESS => delete_key(up, old, true),
        e => e,
    }
}
/// Sichern und Einspielen ganzer Zweige verlangt Rechte, die das Token nie hat (wie RegSaveKeyW)
extern "win64" fn RegSaveKeyExW(_hkey: usize, _file: usize, _sec: usize, _flags: u32) -> i32 {
    ERROR_PRIVILEGE_NOT_HELD
}
extern "win64" fn RegRestoreKeyW(_hkey: usize, _file: usize, _flags: u32) -> i32 {
    ERROR_PRIVILEGE_NOT_HELD
}
fn known(hkey: usize) -> Result<(), i32> {
    with(|r| {
        let (h, p) = base(r, hkey)?;
        exists(r, h, &p).then_some(()).ok_or(ERROR_FILE_NOT_FOUND)
    })
}
unsafe extern "win64" fn RegGetKeySecurity(hkey: usize, info: u32, sd: *mut u8, cb: *mut u32) -> i32 {
    if let Err(e) = known(hkey) {
        return e;
    }
    if cb.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    if info & 8 != 0 {
        return ERROR_PRIVILEGE_NOT_HELD; // SACL: SeSecurityPrivilege fehlt dem Token
    }
    let d = aclapi::own_descriptor(info);
    let cap = cb.read_unaligned();
    cb.write_unaligned(d.len() as u32);
    if (cap as usize) < d.len() || sd.is_null() {
        return ERROR_INSUFFICIENT_BUFFER;
    }
    std::ptr::copy_nonoverlapping(d.as_ptr(), sd, d.len());
    ERROR_SUCCESS
}
/// Die Registry gehört ganz dem Benutzer, Rechte je Schlüssel setzt Nocta nicht durch (KI-PE-015)
unsafe extern "win64" fn RegSetKeySecurity(hkey: usize, _info: u32, sd: *mut u8) -> i32 {
    match known(hkey) {
        Err(e) => e,
        Ok(()) if sd.is_null() || *sd != 1 => ERROR_INVALID_SECURITY_DESCR,
        Ok(()) => ERROR_SUCCESS,
    }
}
unsafe extern "win64" fn SHDeleteKeyW(hkey: usize, sub: *const u16) -> i32 {
    let sub = arg_w(sub);
    if sub.is_empty() {
        return ERROR_INVALID_PARAMETER;
    }
    delete_key(hkey, &sub, true)
}

// ---- ntdll ---------------------------------------------------------------------------------------------

/// Pfad des Schlüssels, wie ihn der Kernel nennt
fn native_path(hkey: usize) -> Result<String, i32> {
    let (h, p) = with(|r| base(r, hkey))?;
    let root = match h {
        Hive::Machine => "\\REGISTRY\\MACHINE".to_string(),
        Hive::User => format!("\\REGISTRY\\USER\\{}", security::user_sid_text()),
        Hive::Users => "\\REGISTRY\\USER".to_string(),
    };
    Ok(join(&root, &p))
}
/// KeyNameInformation (3): Länge in Bytes, dann der Name ohne Nullzeichen
unsafe extern "win64" fn NtQueryKey(h: usize, class: u32, out: *mut u8, cap: u32, need: *mut u32) -> u32 {
    let Ok(path) = native_path(h) else { return 0xC000_0008 }; // STATUS_INVALID_HANDLE
    if class != 3 {
        return 0xC000_0003; // STATUS_INVALID_INFO_CLASS
    }
    let name = utf16(&path);
    let name = &name[..path.encode_utf16().count() * 2];
    if !need.is_null() {
        need.write_unaligned(4 + name.len() as u32);
    }
    if cap < 4 {
        return 0xC000_0023; // STATUS_BUFFER_TOO_SMALL
    }
    (out as *mut u32).write_unaligned(name.len() as u32);
    let n = name.len().min(cap as usize - 4);
    std::ptr::copy_nonoverlapping(name.as_ptr(), out.add(4), n);
    if n < name.len() {
        0x8000_0005 // STATUS_BUFFER_OVERFLOW
    } else {
        0
    }
}
/// Schreibzeit und Umleitung für alte Programme: Beides führt Nocta nicht
extern "win64" fn NtSetInformationKey(h: usize, _class: u32, _data: usize, _len: u32) -> u32 {
    match native_path(h) {
        Ok(_) => 0xC000_00BB, // STATUS_NOT_SUPPORTED
        Err(_) => 0xC000_0008,
    }
}

pub fn exports(dll: &str) -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    match dll {
        "advapi32" => {
            t![RegGetKeySecurity, RegOpenCurrentUser, RegQueryValueW, RegRenameKey, RegRestoreKeyW, RegSaveKeyExW, RegSetKeySecurity,]
        }
        "shlwapi" => t![SHDeleteKeyW],
        "ntdll" => t![NtQueryKey, NtSetInformationKey],
        _ => Vec::new(),
    }
}
