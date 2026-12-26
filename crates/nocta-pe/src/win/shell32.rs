//! shell32: Sonderordner, Dateioperationen, Programme/Dokumente öffnen (W7).
//!
//! Quellen: Microsoft-Dokumentation (SHGetFolderPath, CSIDL, SHFileOperation,
//! SHELLEXECUTEINFO, SHGetFileInfo, ITEMIDLIST).
//!
//! Sonderordner liegen im Windows-Profil auf Laufwerk C: (`C:\Users\<Name>\…`).
//! ITEMIDLISTs sind bei uns ein einzelnes Element mit dem Windows-Pfad als UTF-16 – Programme
//! behandeln PIDLs als undurchsichtig und lesen sie nur über SHGetPathFromIDList.

#![allow(non_snake_case)]

use super::fs::{str_w, unix};
use super::kernel32::{Bool, FALSE, TRUE};
use super::sysinfo::{ensure_dir, full_path, profile_dir};
use super::{paths, process};
use crate::teb;
use std::path::{Path, PathBuf};

const S_OK: i32 = 0;
const E_INVALIDARG: i32 = 0x8007_0057u32 as i32;

// ---- Sonderordner (CSIDL) ------------------------------------------------------------------

/// Windows-Pfad eines CSIDL-Ordners; `None` für virtuelle oder unbekannte Ordner.
pub fn csidl_path(csidl: u32) -> Option<String> {
    let p = profile_dir();
    let roaming = format!("{p}\\AppData\\Roaming");
    let local = format!("{p}\\AppData\\Local");
    let start = format!("{roaming}\\Microsoft\\Windows\\Start Menu");
    let cstart = "C:\\ProgramData\\Microsoft\\Windows\\Start Menu".to_string();
    Some(match csidl & 0xFF {
        0x00 | 0x10 => format!("{p}\\Desktop"),
        0x02 => format!("{start}\\Programs"),
        0x05 => format!("{p}\\Documents"),
        0x06 | 0x1F => format!("{p}\\Favorites"),
        0x07 => format!("{start}\\Programs\\Startup"),
        0x08 => format!("{roaming}\\Microsoft\\Windows\\Recent"),
        0x09 => format!("{roaming}\\Microsoft\\Windows\\SendTo"),
        0x0B => start,
        0x0D => format!("{p}\\Music"),
        0x0E => format!("{p}\\Videos"),
        0x14 => "C:\\Windows\\Fonts".into(),
        0x15 => format!("{roaming}\\Microsoft\\Windows\\Templates"),
        0x16 => cstart,
        0x17 => format!("{cstart}\\Programs"),
        0x18 => format!("{cstart}\\Programs\\Startup"),
        0x19 => "C:\\Users\\Public\\Desktop".into(),
        0x1A => roaming,
        0x1C => local,
        0x20 => format!("{local}\\Microsoft\\Windows\\INetCache"),
        0x21 => format!("{local}\\Microsoft\\Windows\\INetCookies"),
        0x22 => format!("{local}\\Microsoft\\Windows\\History"),
        0x23 => "C:\\ProgramData".into(),
        0x24 => "C:\\Windows".into(),
        0x25 => "C:\\Windows\\System32".into(),
        0x26 => "C:\\Program Files".into(),
        0x27 => format!("{p}\\Pictures"),
        0x28 => p,
        0x29 => "C:\\Windows\\SysWOW64".into(),
        0x2A => "C:\\Program Files (x86)".into(),
        0x2B => "C:\\Program Files\\Common Files".into(),
        0x2C => "C:\\Program Files (x86)\\Common Files".into(),
        0x2D => "C:\\ProgramData\\Microsoft\\Windows\\Templates".into(),
        0x2E => "C:\\Users\\Public\\Documents".into(),
        0x2F => format!("{cstart}\\Programs\\Administrative Tools"),
        0x30 => format!("{start}\\Programs\\Administrative Tools"),
        0x35 => "C:\\Users\\Public\\Music".into(),
        0x36 => "C:\\Users\\Public\\Pictures".into(),
        0x37 => "C:\\Users\\Public\\Videos".into(),
        0x38 => "C:\\Windows\\Resources".into(),
        _ => return None,
    })
}

/// Liefert den Ordner und legt ihn an (wir legen immer an: Programme erwarten, dass
/// Standardordner existieren, unter Windows tun sie das auch).
fn folder(csidl: u32) -> Option<String> {
    let p = csidl_path(csidl)?;
    ensure_dir(&p);
    Some(p)
}

unsafe fn put_path(s: &str, buf: *mut u16) {
    // Puffer ist laut Doku MAX_PATH (260) Zeichen groß
    let w: Vec<u16> = s.encode_utf16().take(259).collect();
    std::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
    *buf.add(w.len()) = 0;
}
unsafe fn put_path_a(s: &str, buf: *mut u8) {
    let b = &s.as_bytes()[..s.len().min(259)];
    std::ptr::copy_nonoverlapping(b.as_ptr(), buf, b.len());
    *buf.add(b.len()) = 0;
}

unsafe extern "win64" fn SHGetFolderPathW(_hwnd: usize, csidl: i32, _token: usize, _flags: u32, buf: *mut u16) -> i32 {
    match folder(csidl as u32) {
        Some(p) if !buf.is_null() => {
            put_path(&p, buf);
            S_OK
        }
        _ => E_INVALIDARG,
    }
}
unsafe extern "win64" fn SHGetFolderPathA(_hwnd: usize, csidl: i32, _token: usize, _flags: u32, buf: *mut u8) -> i32 {
    match folder(csidl as u32) {
        Some(p) if !buf.is_null() => {
            put_path_a(&p, buf);
            S_OK
        }
        _ => E_INVALIDARG,
    }
}
unsafe extern "win64" fn SHGetSpecialFolderPathW(_hwnd: usize, buf: *mut u16, csidl: i32, _create: Bool) -> Bool {
    (SHGetFolderPathW(0, csidl, 0, 0, buf) == S_OK) as Bool
}
unsafe extern "win64" fn SHGetSpecialFolderPathA(_hwnd: usize, buf: *mut u8, csidl: i32, _create: Bool) -> Bool {
    (SHGetFolderPathA(0, csidl, 0, 0, buf) == S_OK) as Bool
}

// ---- ITEMIDLIST ----------------------------------------------------------------------------

/// Absolute PIDL zu einem Windows-Pfad (ein SHITEMID je Bestandteil, siehe shellfolder.rs)
pub fn make_pidl(path: &str) -> *mut u8 {
    super::shellfolder::make(&super::shellfolder::split_path(path))
}

/// Pfad aus einer eigenen PIDL; die leere Liste ist der Desktop. Fremde PIDLs werden nicht
/// verstanden.
///
/// # Safety
/// `p` ist NULL oder zeigt auf eine gültige ITEMIDLIST.
pub unsafe fn pidl_path(p: *const u8) -> Option<String> {
    let v = super::shellfolder::items(p)?;
    if v.is_empty() {
        return csidl_path(0x10);
    }
    Some(super::shellfolder::join_path(&v))
}

unsafe extern "win64" fn SHGetSpecialFolderLocation(_hwnd: usize, csidl: i32, out: *mut *mut u8) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    crate::wow::put_ptr(out as *mut u8, 0);
    match folder(csidl as u32) {
        Some(p) => {
            crate::wow::put_ptr(out as *mut u8, make_pidl(&p) as usize);
            S_OK
        }
        None => E_INVALIDARG,
    }
}
unsafe extern "win64" fn SHGetFolderLocation(_hwnd: usize, csidl: i32, _token: usize, _r: u32, out: *mut *mut u8) -> i32 {
    SHGetSpecialFolderLocation(0, csidl, out)
}
unsafe extern "win64" fn SHGetPathFromIDListW(pidl: *const u8, buf: *mut u16) -> Bool {
    match pidl_path(pidl) {
        Some(p) if !buf.is_null() => {
            put_path(&p, buf);
            TRUE
        }
        _ => {
            if !buf.is_null() {
                *buf = 0;
            }
            FALSE
        }
    }
}
unsafe extern "win64" fn SHGetPathFromIDListA(pidl: *const u8, buf: *mut u8) -> Bool {
    match pidl_path(pidl) {
        Some(p) if !buf.is_null() => {
            put_path_a(&p, buf);
            TRUE
        }
        _ => FALSE,
    }
}
unsafe extern "win64" fn ILFree(p: *mut u8) {
    super::heap::free(p)
}

// ---- GUIDs, Befehlszeilen, Benachrichtigungen ----------------------------------------------

unsafe extern "win64" fn SHCLSIDFromString(s: *const u16, out: *mut u8) -> i32 {
    match str_w(s).as_deref().and_then(super::ole32::parse_guid) {
        Some(g) if !out.is_null() => {
            std::ptr::copy_nonoverlapping(g.as_ptr(), out, 16);
            S_OK
        }
        _ => E_INVALIDARG,
    }
}

/// Ein Block: Zeigerfeld, dahinter die Zeichenketten. Freigabe mit LocalFree (= free).
unsafe extern "win64" fn CommandLineToArgvW(cmd: *const u16, argc: *mut i32) -> *mut *mut u16 {
    let line = str_w(cmd).unwrap_or_default();
    let mut args = if line.trim().is_empty() {
        vec![super::fs::EXE_PATH.lock().unwrap().as_deref().map(paths::to_windows).unwrap_or_default()]
    } else {
        process::split_command_line(&line)
    };
    if args.is_empty() {
        args.push(String::new());
    }
    let wide: Vec<Vec<u16>> = args.iter().map(|a| a.encode_utf16().chain(std::iter::once(0)).collect()).collect();
    let ps = crate::wow::ptr_size();
    let head = (wide.len() + 1) * ps;
    let total = head + wide.iter().map(|w| w.len() * 2).sum::<usize>();
    let block = super::heap::malloc(total);
    if block.is_null() {
        teb::set_last_error(8);
        return std::ptr::null_mut();
    }
    let mut off = head;
    for (i, w) in wide.iter().enumerate() {
        let dst = block.add(off) as *mut u16;
        std::ptr::copy_nonoverlapping(w.as_ptr(), dst, w.len());
        crate::wow::put_ptr(block.add(i * ps), dst as usize);
        off += w.len() * 2;
    }
    crate::wow::put_ptr(block.add(wide.len() * ps), 0);
    if !argc.is_null() {
        *argc = wide.len() as i32;
    }
    block as *mut *mut u16
}

/// Benachrichtigt unter Windows den Explorer über Änderungen. Unsere Dateiverwaltung
/// beobachtet das Dateisystem selbst; es gibt keinen Empfänger, also nichts zu tun.
extern "win64" fn SHChangeNotify(_event: i32, _flags: u32, _a: usize, _b: usize) {}

// ---- SHGetFileInfo -------------------------------------------------------------------------

const SHGFI_ICON: u32 = 0x100;
const SHGFI_DISPLAYNAME: u32 = 0x200;
const SHGFI_TYPENAME: u32 = 0x400;
const SHGFI_ATTRIBUTES: u32 = 0x800;
const SHGFI_ICONLOCATION: u32 = 0x1000;
const SHGFI_EXETYPE: u32 = 0x2000;
const SHGFI_SYSICONINDEX: u32 = 0x4000;
const SHGFI_USEFILEATTRIBUTES: u32 = 0x10;
const SHGFI_PIDL: u32 = 0x8;

const SHGFI_SMALLICON: u32 = 0x1;
const SHGFI_OPENICON: u32 = 0x2;

/// SHFILEINFO(W/A): HICON hIcon; int iIcon; DWORD dwAttributes; szDisplayName[260];
/// szTypeName[80] – Versätze hängen an der Zeigergröße (x64: iIcon@8, x86: iIcon@4)
unsafe fn file_info(name: String, attrs: u32, info: *mut u8, size: u32, flags: u32, wide: bool) -> usize {
    let is_dir = if flags & SHGFI_USEFILEATTRIBUTES != 0 {
        attrs & super::fs::FILE_ATTRIBUTE_DIRECTORY != 0
    } else {
        match unix(&name) {
            Some(p) if p.exists() => p.is_dir(),
            // Laufwerkswurzel „C:“ ohne Schrägstrich
            _ if name.len() == 2 && name.as_bytes()[1] == b':' => true,
            _ => return 0,
        }
    };
    if flags & SHGFI_EXETYPE != 0 {
        // Rückgabe: 'PE' im Low-Word, Subsystem-Version im High-Word – nur für echte PE-Dateien
        let Some(p) = unix(&name) else { return 0 };
        let Ok(bytes) = std::fs::read(&p) else { return 0 };
        let Ok(img) = crate::pe::PeFile::parse(&bytes) else { return 0 };
        let gui = img.subsystem == 2;
        let ver = 0x0A00usize; // Windows 10
        return if gui { (ver << 16) | 0x4550 } else { 0x4550 };
    }
    let ps = crate::wow::ptr_size();
    let cw = if wide { 2 } else { 1 };
    let (o_icon, o_attr, o_name) = (ps, ps + 4, ps + 8);
    let o_type = o_name + 260 * cw;
    let total = o_type + 80 * cw;
    let kind = super::sysicons::kind_for(&name, is_dir, flags & SHGFI_OPENICON != 0);
    if info.is_null() || (size as usize) < total {
        // Nur die Bildliste erfragt (laut Doku darf psfi dann fehlen)
        if flags & SHGFI_SYSICONINDEX != 0 && info.is_null() {
            let which = if flags & SHGFI_SMALLICON != 0 { super::sysicons::SHIL_SMALL } else { super::sysicons::SHIL_LARGE };
            super::sysicons::index(&kind);
            return super::sysicons::list(which).unwrap_or(0);
        }
        return 0;
    }
    std::ptr::write_bytes(info, 0, total);
    let put = |off: usize, s: &str, cap: usize| {
        if wide {
            let w: Vec<u16> = s.encode_utf16().take(cap - 1).collect();
            std::ptr::copy_nonoverlapping(w.as_ptr(), info.add(off) as *mut u16, w.len());
        } else {
            let b = &s.as_bytes()[..s.len().min(cap - 1)];
            std::ptr::copy_nonoverlapping(b.as_ptr(), info.add(off), b.len());
        }
    };
    let short = name.trim_end_matches('\\').rsplit(['\\', '/']).next().unwrap_or(&name).to_string();
    if flags & SHGFI_DISPLAYNAME != 0 {
        let shown = if kind == super::sysicons::Kind::Drive {
            nocta_i18n::tf!("Laufwerk ({})", "Drive ({})", name.trim_end_matches('\\'))
        } else {
            short.clone()
        };
        put(o_name, if shown.is_empty() { &name } else { &shown }, 260);
    }
    if flags & SHGFI_TYPENAME != 0 {
        let t = if kind == super::sysicons::Kind::Drive {
            nocta_i18n::pick("Lokaler Datenträger", "Local Disk").to_string()
        } else if is_dir {
            nocta_i18n::pick("Dateiordner", "File folder").to_string()
        } else {
            match short.rsplit_once('.') {
                Some((_, ext)) if !ext.is_empty() => nocta_i18n::tf!("{}-Datei", "{} File", ext.to_uppercase()),
                _ => nocta_i18n::pick("Datei", "File").into(),
            }
        };
        put(o_type, &t, 80);
    }
    if flags & SHGFI_ATTRIBUTES != 0 {
        // SFGAO_FILESYSTEM | SFGAO_FOLDER (bei Ordnern) | SFGAO_CANCOPY/MOVE/DELETE/RENAME
        let mut a = 0x4000_0000u32 | 0x1 | 0x2 | 0x20 | 0x10;
        if is_dir {
            a |= 0x2000_0000;
        }
        (info.add(o_attr) as *mut u32).write_unaligned(a);
    }
    let mut ret = 1usize;
    if flags & (SHGFI_ICON | SHGFI_SYSICONINDEX) != 0 {
        let idx = super::sysicons::index(&kind);
        (info.add(o_icon) as *mut i32).write_unaligned(idx);
        if flags & SHGFI_SYSICONINDEX != 0 {
            let which = if flags & SHGFI_SMALLICON != 0 { super::sysicons::SHIL_SMALL } else { super::sysicons::SHIL_LARGE };
            ret = super::sysicons::list(which).unwrap_or(0);
        }
        if flags & SHGFI_ICON != 0 {
            let sz = if flags & SHGFI_SMALLICON != 0 { 16 } else { 32 };
            let h = super::icons::icon_from_pixels(sz, sz, super::sysicons::render(&kind, sz));
            crate::wow::put_ptr(info, h);
        }
    } else if flags & SHGFI_ICONLOCATION != 0 {
        // Nur Dateien mit eigenen Symbolen haben einen Ort; gezeichnete Symbole nicht
        if let super::sysicons::Kind::OwnIcon(_) = kind {
            put(o_name, &name, 260);
        }
    }
    ret
}

/// Leisten am Bildschirmrand: Die Nocta-Leiste ist kein Windows-Fenster; 0 heißt „keine Leiste“
extern "win64" fn SHAppBarMessage(_message: u32, _data: usize) -> usize {
    0
}
/// Eigenschaften eines Fensters für die Taskleiste von Windows (KI-PE-057)
unsafe extern "win64" fn SHGetPropertyStoreForWindow(_hwnd: usize, _iid: usize, out: *mut u8) -> i32 {
    if !out.is_null() {
        crate::wow::put_ptr(out, 0);
    }
    0x8000_4001_u32 as i32 // E_NOTIMPL
}
pub(crate) unsafe extern "win64" fn SHGetFileInfoW(path: *const u16, attrs: u32, info: *mut u8, size: u32, flags: u32) -> usize {
    let name = if flags & SHGFI_PIDL != 0 { pidl_path(path as *const u8) } else { str_w(path) };
    let Some(name) = name else { return 0 };
    file_info(name, attrs, info, size, flags, true)
}

unsafe extern "win64" fn SHGetFileInfoA(path: *const u8, attrs: u32, info: *mut u8, size: u32, flags: u32) -> usize {
    let name = if flags & SHGFI_PIDL != 0 { pidl_path(path) } else { super::fs::str_a(path) };
    let Some(name) = name else { return 0 };
    file_info(name, attrs, info, size, flags, false)
}

// ---- SHFileOperation -----------------------------------------------------------------------

const FO_MOVE: u32 = 1;
const FO_COPY: u32 = 2;
const FO_DELETE: u32 = 3;
const FO_RENAME: u32 = 4;
const FOF_MULTIDESTFILES: u16 = 0x1;
const FOF_ALLOWUNDO: u16 = 0x40;
const FOF_FILESONLY: u16 = 0x80;

/// Doppelt NUL-terminierte UTF-16-Liste lesen.
unsafe fn multi_sz(mut p: *const u16) -> Vec<String> {
    let mut v = Vec::new();
    if p.is_null() {
        return v;
    }
    loop {
        let n = super::wstr_len(p);
        if n == 0 {
            break;
        }
        v.push(String::from_utf16_lossy(std::slice::from_raw_parts(p, n)));
        p = p.add(n + 1);
    }
    v
}

/// Quellen mit Platzhaltern (`*`, `?` im letzten Teil) auflösen.
fn expand_sources(src: &str, files_only: bool) -> Result<Vec<PathBuf>, u32> {
    let full = full_path(src);
    let (dir, pat) = full.rsplit_once('\\').unwrap_or(("", &full));
    if !pat.contains(['*', '?']) {
        let p = unix(&full).ok_or(0x7Cu32)?;
        return if p.exists() { Ok(vec![p]) } else { Err(2) };
    }
    let d = unix(&format!("{dir}\\")).ok_or(0x7Cu32)?;
    let mut out = Vec::new();
    for e in std::fs::read_dir(&d).map_err(|_| 3u32)?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if paths::wildcard_match(pat, &name) && !(files_only && e.path().is_dir()) {
            out.push(e.path());
        }
    }
    Ok(out)
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            copy_tree(&e.path(), &to.join(e.file_name()))?;
        }
        Ok(())
    } else {
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::copy(from, to).map(|_| ())
    }
}

fn move_path(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(d) = to.parent() {
        std::fs::create_dir_all(d)?;
    }
    match std::fs::rename(from, to) {
        Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
            copy_tree(from, to)?;
            remove_path(from)
        }
        r => r,
    }
}

fn remove_path(p: &Path) -> std::io::Result<()> {
    if p.is_dir() {
        std::fs::remove_dir_all(p)
    } else {
        std::fs::remove_file(p)
    }
}

/// Papierkorb nach freedesktop.org-Spezifikation (`~/.local/share/Trash`), damit gelöschte
/// Dateien in der Nocta-Dateiverwaltung wiederherstellbar sind – wie unter Windows.
pub fn trash(p: &Path) -> std::io::Result<()> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    let base = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".local/share")).join("Trash");
    std::fs::create_dir_all(base.join("files"))?;
    std::fs::create_dir_all(base.join("info"))?;
    let abs = p.canonicalize()?;
    let stem = abs.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "datei".into());
    let mut name = stem.clone();
    let mut i = 1;
    let info = loop {
        let info = base.join("info").join(format!("{name}.trashinfo"));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&info) {
            Ok(_) => break info,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                i += 1;
                name = format!("{stem}.{i}");
            }
            Err(e) => return Err(e),
        }
    };
    let enc: String = abs
        .to_string_lossy()
        .bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect();
    let mut t: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: time(NULL) und localtime_r mit eigenen Puffern.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        libc::localtime_r(&now, &mut t);
    }
    let date = format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", t.tm_year + 1900, t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec);
    std::fs::write(&info, format!("[Trash Info]\nPath={enc}\nDeletionDate={date}\n"))?;
    if let Err(e) = move_path(&abs, &base.join("files").join(&name)) {
        let _ = std::fs::remove_file(&info);
        return Err(e);
    }
    Ok(())
}

fn io_err(e: std::io::Error) -> u32 {
    super::fs::errno_to_win_pub(e.raw_os_error().unwrap_or(0))
}

/// Führt eine SHFileOperation aus; Rückgabe 0 oder Windows-Fehlercode.
pub fn file_operation(func: u32, from: &[String], to: &[String], flags: u16) -> u32 {
    let mut sources = Vec::new();
    for s in from {
        match expand_sources(s, flags & FOF_FILESONLY != 0) {
            Ok(v) => sources.extend(v),
            Err(e) => return e,
        }
    }
    let multi = flags & FOF_MULTIDESTFILES != 0 && to.len() == from.len();
    for (i, src) in sources.iter().enumerate() {
        let result = match func {
            FO_DELETE => {
                if flags & FOF_ALLOWUNDO != 0 {
                    trash(src)
                } else {
                    remove_path(src)
                }
            }
            FO_COPY | FO_MOVE | FO_RENAME => {
                let Some(dst_win) = (if multi { to.get(i) } else { to.first() }) else { return 0x7C };
                let Some(dst) = unix(&full_path(dst_win)) else { return 0x7C };
                // Ziel ist ein vorhandener Ordner (oder mehrere Quellen) → hineinkopieren
                let target = if func != FO_RENAME && !multi && (dst.is_dir() || sources.len() > 1) {
                    if let Err(e) = std::fs::create_dir_all(&dst) {
                        return io_err(e);
                    }
                    dst.join(src.file_name().unwrap_or_default())
                } else {
                    dst
                };
                if func == FO_COPY {
                    copy_tree(src, &target)
                } else {
                    move_path(src, &target)
                }
            }
            _ => return 0x7C, // ERROR_INVALID_NAME
        };
        if let Err(e) = result {
            return io_err(e);
        }
    }
    0
}

/// SHFILEOPSTRUCTW: hwnd@0, wFunc@8, pFrom@16, pTo@24, fFlags@32, fAnyOperationsAborted@36.
pub(crate) unsafe extern "win64" fn SHFileOperationW(op: *mut u8) -> i32 {
    if op.is_null() {
        return E_INVALIDARG;
    }
    let func = *(op.add(8) as *const u32);
    let from = multi_sz(*(op.add(16) as *const *const u16));
    let to = multi_sz(*(op.add(24) as *const *const u16));
    let flags = *(op.add(32) as *const u16);
    *(op.add(36) as *mut Bool) = FALSE;
    file_operation(func, &from, &to, flags) as i32
}

// ---- ShellExecute --------------------------------------------------------------------------

/// Öffnet ein Programm (PE → nocta-run), sonst Datei/Adresse mit xdg-open.
/// Rückgabe: Prozess-Handle oder Windows-Fehlercode.
unsafe fn shell_execute(
    verb: Option<String>,
    file: &str,
    params: Option<String>,
    dir: Option<String>,
    want_process: bool,
) -> Result<usize, u32> {
    let verb = verb.unwrap_or_default().to_lowercase();
    if !matches!(verb.as_str(), "" | "open" | "runas") {
        // „edit“, „print“, „explore“ … haben noch kein Gegenstück
        eprintln!("nocta-pe: ShellExecute-Verb „{verb}“ wird nicht unterstützt");
        return Err(1155); // ERROR_NO_ASSOCIATION
    }
    let is_url = file.contains("://") || file.starts_with("mailto:");
    if !is_url {
        let found = super::sysinfo::search_path(None, file, Some(".exe".into()));
        if let Some(exe) = found.filter(|f| f.to_lowercase().ends_with(".exe") || f.to_lowercase().ends_with(".com")) {
            let cmd = format!("\"{exe}\" {}", params.unwrap_or_default());
            let mut pi = [0usize; 3];
            let si = [0u8; 104];
            let started = process::as_admin(verb == "runas", || {
                process::create_process(Some(exe), Some(cmd), 0, std::ptr::null(), dir, si.as_ptr(), pi.as_mut_ptr(), false)
            });
            if started == FALSE {
                return Err(teb::last_error());
            }
            super::handles::close(pi[1]);
            if !want_process {
                super::handles::close(pi[0]);
                return Ok(0);
            }
            return Ok(pi[0]);
        }
    }
    let target = if is_url {
        file.to_string()
    } else {
        match unix(&full_path(file)) {
            Some(p) if p.exists() => p.to_string_lossy().into_owned(),
            _ => return Err(2),
        }
    };
    match super::host_command("xdg-open").arg(&target).spawn() {
        Ok(_) => Ok(0),
        Err(_) => Err(1155),
    }
}

/// SHELLEXECUTEINFOW (x64): cbSize@0, fMask@4, hwnd@8, lpVerb@16, lpFile@24, lpParameters@32,
/// lpDirectory@40, nShow@48, hInstApp@56, …, hProcess@104.
pub(crate) unsafe extern "win64" fn ShellExecuteExW(info: *mut u8) -> Bool {
    shell_execute_ex(info, true)
}
pub(crate) unsafe extern "win64" fn ShellExecuteExA(info: *mut u8) -> Bool {
    shell_execute_ex(info, false)
}
unsafe fn shell_execute_ex(info: *mut u8, wide: bool) -> Bool {
    if info.is_null() || *(info as *const u32) < 112 {
        teb::set_last_error(87);
        return FALSE;
    }
    const SEE_MASK_NOCLOSEPROCESS: u32 = 0x40;
    let mask = *(info.add(4) as *const u32);
    let rd = |o: usize| {
        let p = *(info.add(o) as *const usize);
        if wide {
            str_w(p as *const u16)
        } else {
            super::fs::str_a(p as *const u8)
        }
    };
    let Some(file) = rd(24) else {
        teb::set_last_error(2);
        return FALSE;
    };
    *(info.add(104) as *mut usize) = 0;
    match shell_execute(rd(16), &file, rd(32), rd(40), mask & SEE_MASK_NOCLOSEPROCESS != 0) {
        Ok(h) => {
            *(info.add(56) as *mut usize) = 33; // > 32 = Erfolg
            *(info.add(104) as *mut usize) = h;
            TRUE
        }
        Err(e) => {
            *(info.add(56) as *mut usize) = if e == 2 { 2 } else { 31 }; // SE_ERR_FNF / SE_ERR_NOASSOC
            teb::set_last_error(e);
            FALSE
        }
    }
}
unsafe extern "win64" fn ShellExecuteW(
    _hwnd: usize,
    verb: *const u16,
    file: *const u16,
    params: *const u16,
    dir: *const u16,
    _show: i32,
) -> usize {
    let Some(f) = str_w(file) else { return 2 };
    match shell_execute(str_w(verb), &f, str_w(params), str_w(dir), false) {
        Ok(_) => 33,
        Err(2) => 2,
        Err(3) => 3,
        Err(_) => 31,
    }
}

unsafe extern "win64" fn ShellExecuteA(
    _hwnd: usize,
    verb: *const u8,
    file: *const u8,
    params: *const u8,
    dir: *const u8,
    _show: i32,
) -> usize {
    let Some(f) = super::fs::str_a(file) else { return 2 };
    let s = |p| super::fs::str_a(p);
    match shell_execute(s(verb), &f, s(params), s(dir), false) {
        Ok(_) => 33,
        Err(e @ (2 | 3)) => e as usize,
        Err(_) => 31,
    }
}

/// Gehört der Ordner (oder ein Ordner darunter) zur Grundausstattung, z. B. „C:\\Program Files“?
pub(crate) fn is_system_dir(win: &str) -> bool {
    // CSIDL: Startmenü, Desktop, Autostart, AppData, Schriften, Windows, Programme, gemeinsame Dateien
    const KNOWN: [u32; 19] =
        [0x00, 0x02, 0x05, 0x07, 0x0B, 0x14, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1C, 0x23, 0x25, 0x26, 0x29, 0x2A, 0x2B, 0x2C];
    let inside = format!("{}\\", win.trim_end_matches('\\').to_lowercase());
    KNOWN
        .iter()
        .filter_map(|id| csidl_path(*id))
        .chain(csidl_path(0x1C).map(|local| format!("{local}\\Programs\\Common")))
        .any(|known| format!("{}\\", known.trim_end_matches('\\').to_lowercase()).starts_with(&inside))
}

/// IsUserAnAdmin: nur erhöht gestartete Programme (D-064)
extern "win64" fn IsUserAnAdmin() -> Bool {
    Bool::from(super::security::is_admin())
}

// ---- Bekannte Ordner (KNOWNFOLDERID, Vista und neuer) ---------------------------------------

/// Pfad eines bekannten Ordners: als CSIDL (Zahl) oder direkt relativ zum Profil
enum Known {
    Csidl(u32),
    Profile(&'static str),
    Fixed(&'static str),
}
/// GUIDs laut Microsoft-Dokumentation „KNOWNFOLDERID“
const KNOWN: [(&str, Known); 45] = [
    ("352481E8-33BE-4251-BA85-6007CAEDCF9D", Known::Csidl(0x20)), // InternetCache
    ("5CD7AEE2-2219-4A67-B85D-6C9CE15660CB", Known::Profile("AppData\\Local\\Programs")), // UserProgramFiles
    ("BCBD3057-CA5C-4622-B42D-BC56DB0AE516", Known::Profile("AppData\\Local\\Programs\\Common")), // UserProgramFilesCommon
    ("905E63B6-C1BF-494E-B29C-65B732D3D21A", Known::Csidl(0x26)), // ProgramFiles
    ("6D809377-6AF0-444B-8957-A3773F02200E", Known::Fixed("C:\\Program Files")), // ProgramFilesX64
    ("7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E", Known::Csidl(0x2A)), // ProgramFilesX86
    ("F7F1ED05-9F6D-47A2-AAAE-29D317C6F066", Known::Csidl(0x2B)), // ProgramFilesCommon
    ("6365D5A7-0F0D-45E5-87F6-0DA56B6A4F7D", Known::Fixed("C:\\Program Files\\Common Files")), // ProgramFilesCommonX64
    ("DE974D24-D9C6-4D3E-BF91-F4455120B917", Known::Csidl(0x2C)), // ProgramFilesCommonX86
    ("F1B32785-6FBA-4FCF-9D55-7B8E7F157091", Known::Csidl(0x1C)), // LocalAppData
    ("A520A1A4-1780-4FF6-BD18-167343C5AF16", Known::Profile("AppData\\LocalLow")), // LocalAppDataLow
    ("3EB685DB-65F9-4CF6-A03A-E3EF65729F3D", Known::Csidl(0x1A)), // RoamingAppData
    ("62AB5D82-FDC1-4DC3-A9DD-070D1D495D97", Known::Csidl(0x23)), // ProgramData
    ("B4BFCC3A-DB2C-424C-B029-7FE99A87C641", Known::Csidl(0x10)), // Desktop
    ("FDD39AD0-238F-46AF-ADB4-6C85480369C7", Known::Csidl(0x05)), // Documents
    ("374DE290-123F-4565-9164-39C4925E467B", Known::Profile("Downloads")), // Downloads
    ("4BD8D571-6D19-48D3-BE97-422220080E43", Known::Csidl(0x0D)), // Music
    ("33E28130-4E1E-4676-835A-98395C3BC3BB", Known::Csidl(0x27)), // Pictures
    ("18989B1D-99B5-455B-841C-AB7C74E4DDFC", Known::Csidl(0x0E)), // Videos
    ("1777F761-68AD-4D8A-87BD-30B759FA33DD", Known::Csidl(0x06)), // Favorites
    ("A77F5D77-2E2B-44C3-A6A2-ABA601054A51", Known::Csidl(0x02)), // Programs
    ("0139D44E-6AFE-49F2-8690-3DAFCAE6FFB8", Known::Csidl(0x17)), // CommonPrograms
    ("625B53C3-AB48-4EC1-BA1F-A1EF4146FC19", Known::Csidl(0x0B)), // StartMenu
    ("A4115719-D62E-491D-AA7C-E74B8BE3B067", Known::Csidl(0x16)), // CommonStartMenu
    ("B97D20BB-F46A-4C97-BA10-5E3608430854", Known::Csidl(0x07)), // Startup
    ("82A5EA35-D9CD-47C5-9629-E15D2F714E6E", Known::Csidl(0x18)), // CommonStartup
    ("C4AA340D-F20F-4863-AFEF-F87EF2E6BA25", Known::Csidl(0x19)), // PublicDesktop
    ("ED4824AF-DCE4-45A8-81E2-FC7965083634", Known::Csidl(0x2E)), // PublicDocuments
    ("DFDF76A2-C82A-4D63-906A-5644AC457385", Known::Fixed("C:\\Users\\Public")), // Public
    ("3214FAB5-9757-4298-BB61-92A9DEAA44FF", Known::Csidl(0x35)), // PublicMusic
    ("B6EBFB86-6907-413C-9AF7-4FC2ABF07CC5", Known::Csidl(0x36)), // PublicPictures
    ("2400183A-6185-49FB-A2D8-4A392A602BA3", Known::Csidl(0x37)), // PublicVideos
    ("F38BF404-1D43-42F2-9305-67DE0B28FC23", Known::Csidl(0x24)), // Windows
    ("1AC14E77-02E7-4E5D-B744-2EB1AE5198B7", Known::Csidl(0x25)), // System
    ("D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27", Known::Csidl(0x29)), // SystemX86
    ("FD228CB7-AE11-4AE3-864C-16F3910AB8FE", Known::Csidl(0x14)), // Fonts
    ("5E6C858F-0E22-4760-9AFE-EA3317B67173", Known::Csidl(0x28)), // Profile
    ("A63293E8-664E-48DB-A079-DF759E0509F7", Known::Csidl(0x15)), // Templates
    ("B94237E7-57AC-4347-9151-B08C6C32D1F7", Known::Csidl(0x2D)), // CommonTemplates
    ("8983036C-27C0-404B-8F08-102D10DCFD74", Known::Csidl(0x09)), // SendTo
    ("AE50C081-EBD2-438A-8655-8A092E34987A", Known::Csidl(0x08)), // Recent
    ("724EF170-A42D-4FEF-9F26-B60E846FBA4F", Known::Csidl(0x30)), // AdminTools
    ("D0384E7D-BAC3-4797-8F14-CBA229B392B5", Known::Csidl(0x2F)), // CommonAdminTools
    ("8AD10C31-2ADB-4296-A8F7-E4701232C972", Known::Csidl(0x38)), // ResourceDir
    ("0762D272-C50A-4BB0-A382-697DCD729B80", Known::Fixed("C:\\Users")), // UserProfiles
];

/// 16 Byte GUID → „XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX“
fn guid_text(g: &[u8; 16]) -> String {
    let d1 = u32::from_le_bytes([g[0], g[1], g[2], g[3]]);
    let d2 = u16::from_le_bytes([g[4], g[5]]);
    let d3 = u16::from_le_bytes([g[6], g[7]]);
    format!(
        "{d1:08X}-{d2:04X}-{d3:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
        g[8], g[9], g[10], g[11], g[12], g[13], g[14], g[15]
    )
}
pub(crate) fn known_folder(g: &[u8; 16]) -> Option<String> {
    let t = guid_text(g);
    let (_, k) = KNOWN.iter().find(|(id, _)| id.eq_ignore_ascii_case(&t))?;
    let p = match k {
        Known::Csidl(c) => csidl_path(*c)?,
        Known::Profile(rel) => format!("{}\\{rel}", profile_dir()),
        Known::Fixed(p) => p.to_string(),
    };
    ensure_dir(&p);
    Some(p)
}
/// Ergebnis mit CoTaskMemAlloc; unbekannte Ordner: HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND)
unsafe extern "win64" fn SHGetKnownFolderPath(id: *const [u8; 16], _flags: u32, _token: usize, out: *mut u8) -> i32 {
    if id.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    match known_folder(&*id) {
        Some(p) => {
            let w: Vec<u16> = p.encode_utf16().chain(std::iter::once(0)).collect();
            let m = super::heap::malloc(w.len() * 2) as *mut u16;
            std::ptr::copy_nonoverlapping(w.as_ptr(), m, w.len());
            crate::wow::put_ptr(out, m as usize);
            S_OK
        }
        None => {
            eprintln!("nocta-pe: SHGetKnownFolderPath: unbekannter Ordner {{{}}}", guid_text(&*id));
            crate::wow::put_ptr(out, 0);
            0x8007_0002u32 as i32
        }
    }
}

unsafe extern "win64" fn SHGetKnownFolderIDList(id: *const [u8; 16], flags: u32, token: usize, out: *mut u8) -> i32 {
    let mut path = [0u8; 8];
    let r = SHGetKnownFolderPath(id, flags, token, if out.is_null() { std::ptr::null_mut() } else { path.as_mut_ptr() });
    if out.is_null() {
        return r;
    }
    crate::wow::put_ptr(out, 0);
    if r == S_OK {
        let text = crate::wow::get_ptr(path.as_ptr());
        crate::wow::put_ptr(out, make_pidl(&super::fs::str_w(text as *const u16).unwrap_or_default()) as usize);
        super::heap::free(text as *mut u8);
    }
    r
}

/// SHPathPrepareForWrite: Pfad muss erreichbar sein; SHPPFW_DIRCREATE (1) legt Ordner an,
/// SHPPFW_IGNOREFILENAME (4) nimmt den letzten Teil als Dateinamen
unsafe fn path_prepare(path: Option<String>, flags: u32) -> u32 {
    let Some(mut p) = path else { return 0x8007_0057 };
    if flags & 4 != 0 {
        if let Some(i) = p.rfind(['\\', '/']) {
            p.truncate(i);
        }
    }
    let Ok(u) = super::paths::to_unix(&p) else { return 0x8007_0003 };
    if u.is_dir() {
        return 0;
    }
    if flags & 1 != 0 && std::fs::create_dir_all(&u).is_ok() {
        return 0;
    }
    0x8007_0003 // HRESULT_FROM_WIN32(ERROR_PATH_NOT_FOUND)
}
unsafe extern "win64" fn SHPathPrepareForWriteW(_hwnd: usize, _unk: usize, path: *const u16, flags: u32) -> u32 {
    path_prepare(super::fs::str_w(path), flags)
}
unsafe extern "win64" fn SHPathPrepareForWriteA(_hwnd: usize, _unk: usize, path: *const u8, flags: u32) -> u32 {
    path_prepare(super::fs::str_a(path), flags)
}

/// SHGetStockIconInfo: Standardsymbole. Abgebildet auf die Systemsymbole von LoadIcon(NULL, IDI_*)
/// (gleiche Pseudo-Handles): Programm, Hilfe, Schild, Warnung, Info, Fehler. Andere melden E_NOTIMPL.
unsafe extern "win64" fn SHGetStockIconInfo(siid: i32, flags: u32, info: *mut u8) -> u32 {
    let idi: u16 = match siid {
        2 => 32512,  // SIID_APPLICATION → IDI_APPLICATION
        23 => 32514, // SIID_HELP → IDI_QUESTION
        77 => 32518, // SIID_SHIELD → IDI_SHIELD
        78 => 32515, // SIID_WARNING → IDI_WARNING
        79 => 32516, // SIID_INFO → IDI_INFORMATION
        80 => 32513, // SIID_ERROR → IDI_ERROR
        _ => {
            eprintln!("nocta-pe: SHGetStockIconInfo({siid}) wird noch nicht unterstützt");
            return 0x8000_4001; // E_NOTIMPL
        }
    };
    if info.is_null() {
        return 0x8007_0057;
    }
    let ps = crate::wow::ptr_size();
    let base = info.add(ps); // hinter cbSize (ausgerichtet)
    crate::wow::put_ptr(base, if flags & 0x100 != 0 { super::rsrc::image_handle(1, &super::rsrc::Id::Num(idi)) } else { 0 });
    std::ptr::write_unaligned(base.add(ps) as *mut i32, -1); // iSysImageIndex: keine Systembildliste
    std::ptr::write_unaligned(base.add(ps + 4) as *mut i32, 0);
    *(base.add(ps + 8) as *mut u16) = 0; // szPath: keine Symboldatei
    0
}

/// SHGetImageList: System-Bildliste der Größe SHIL_*. Geliefert wird das HIMAGELIST-Handle
/// (Programme nutzen es mit den ImageList_*-Funktionen); die IImageList-Methoden selbst gibt es
/// noch nicht (KI-PE-044).
/// Symbole im Infobereich: Nocta hat noch keinen Infobereich (Taskleisten-Tray), daher
/// schlägt der Aufruf wahrheitsgemäß fehl (FALSE). Programme zeigen dann kein Tray-Symbol
/// (KI-PE-047). Quelle: Microsoft-Dokumentation „Shell_NotifyIconW“.
extern "win64" fn Shell_NotifyIconW(msg: u32, _data: usize) -> i32 {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        eprintln!("nocta-pe: Shell_NotifyIcon ({msg}): kein Infobereich vorhanden – Tray-Symbol wird nicht angezeigt (KI-PE-047)")
    });
    crate::teb::set_last_error(50); // ERROR_NOT_SUPPORTED
    0
}
extern "win64" fn Shell_NotifyIconA(msg: u32, data: usize) -> i32 {
    Shell_NotifyIconW(msg, data)
}
extern "win64" fn SHGetImageList(list: i32, _riid: usize, out: *mut usize) -> u32 {
    if out.is_null() {
        return 0x8007_0057; // E_INVALIDARG
    }
    let h = super::sysicons::list(list);
    // SAFETY: Ausgabezeiger des Aufrufers
    unsafe { crate::wow::put_ptr(out as *mut u8, h.unwrap_or(0)) };
    if h.is_some() {
        0
    } else {
        0x8007_0057
    }
}

/// AppUserModelID des Prozesses (Taskleisten-Gruppierung unter Windows); nur gespeichert
static APP_ID: std::sync::Mutex<Option<Vec<u16>>> = std::sync::Mutex::new(None);

unsafe extern "win64" fn SetCurrentProcessExplicitAppUserModelID(id: *const u16) -> u32 {
    let Some(s) = str_w(id).filter(|s| !s.is_empty() && s.len() <= 128) else {
        return 0x8007_0057; // E_INVALIDARG
    };
    *APP_ID.lock().unwrap() = Some(s.encode_utf16().chain([0]).collect());
    0
}
/// Liefert eine mit CoTaskMemAlloc angelegte Kopie; ohne gesetzte Kennung E_FAIL
unsafe extern "win64" fn GetCurrentProcessExplicitAppUserModelID(out: *mut u8) -> u32 {
    if out.is_null() {
        return 0x8000_4003; // E_POINTER
    }
    let Some(w) = APP_ID.lock().unwrap().clone() else {
        crate::wow::put_ptr(out, 0);
        return 0x8000_4005; // E_FAIL
    };
    let m = super::heap::malloc(w.len() * 2) as *mut u16;
    std::ptr::copy_nonoverlapping(w.as_ptr(), m, w.len());
    crate::wow::put_ptr(out, m as usize);
    0
}

// ---- Zuletzt verwendete Dokumente ---------------------------------------------------------------

/// SHAddToRecentDocs: Pfade (SHARD_PATHA 2, SHARD_PATHW 3) landen in der Liste zuletzt benutzter
/// Dateien des Linux-Desktops (`$XDG_DATA_HOME/recently-used.xbel`, freedesktop „Desktop Bookmark
/// Spec“), wo auch Dateiauswahl und Starter sie finden. NULL leert nur die Einträge, die nocta-pe
/// selbst angelegt hat. SHARD_PIDL und die AppID-Varianten werden gemeldet und ignoriert.
unsafe extern "win64" fn SHAddToRecentDocs(flags: u32, pv: usize) {
    let path = match flags {
        _ if pv == 0 => None,
        2 => super::fs::str_a(pv as *const u8),
        3 => str_w(pv as *const u16),
        _ => {
            eprintln!("nocta-pe: SHAddToRecentDocs: Art {flags} wird nicht unterstützt (nur Pfade)");
            return;
        }
    };
    let host = match &path {
        Some(p) => match unix(&full_path(p)) {
            Some(h) => Some(h),
            None => return,
        },
        None => None,
    };
    let Some(file) = xbel_path() else { return };
    if let Err(e) = recent_update(&file, host.as_deref()) {
        eprintln!("nocta-pe: SHAddToRecentDocs: Liste nicht geschrieben: {e}");
    }
}

fn xbel_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
    Some(base.join("recently-used.xbel"))
}

/// Datei-URI mit Prozentkodierung (RFC 8089)
fn file_uri(p: &Path) -> String {
    let mut out = String::from("file://");
    for b in p.to_string_lossy().bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Jetzt als UTC „JJJJ-MM-TTThh:mm:ssZ“
fn utc_now() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let (y, m, d) = super::nls::civil_from_days(t.div_euclid(86400));
    let s = t.rem_euclid(86400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
}

const XBEL_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<xbel version=\"1.0\"\n      xmlns:bookmark=\"http://www.freedesktop.org/standards/desktop-bookmarks\"\n      xmlns:mime=\"http://www.freedesktop.org/standards/shared-mime-info\"\n>\n";
const XBEL_APP: &str = "nocta-pe";

/// Eintrag für `host` hinzufügen/erneuern (None: eigene Einträge entfernen). Bestehende Einträge
/// anderer Programme bleiben Zeichen für Zeichen erhalten.
fn recent_update(file: &Path, host: Option<&Path>) -> std::io::Result<()> {
    let old = std::fs::read_to_string(file).unwrap_or_default();
    let uri = host.map(file_uri);
    // Vorhandene <bookmark>-Blöcke einsammeln
    let mut blocks: Vec<String> = Vec::new();
    let mut rest = old.as_str();
    while let Some(a) = rest.find("<bookmark ") {
        let Some(e) = rest[a..].find("</bookmark>") else { break };
        blocks.push(rest[a..a + e + "</bookmark>".len()].to_string());
        rest = &rest[a + e + "</bookmark>".len()..];
    }
    let ours = |b: &str| b.contains(&format!("bookmark:application name=\"{XBEL_APP}\""));
    match &uri {
        Some(u) => blocks.retain(|b| !b.contains(&format!("href=\"{}\"", xml_escape(u)))),
        None => blocks.retain(|b| !ours(b)),
    }
    if let Some(u) = &uri {
        let now = utc_now();
        let exe = xml_escape(&std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default());
        blocks.push(format!(
            "<bookmark href=\"{}\" added=\"{now}\" modified=\"{now}\" visited=\"{now}\">\n  <info>\n    <metadata owner=\"http://freedesktop.org\">\n      <mime:mime-type type=\"application/octet-stream\"/>\n      <bookmark:applications>\n        <bookmark:application name=\"{XBEL_APP}\" exec=\"&apos;{exe}&apos; %u\" modified=\"{now}\" count=\"1\"/>\n      </bookmark:applications>\n    </metadata>\n  </info>\n</bookmark>",
            xml_escape(u)
        ));
    }
    let mut out = String::from(XBEL_HEAD);
    for b in &blocks {
        out.push_str(b);
        out.push('\n');
    }
    out.push_str("</xbel>\n");
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Atomar ersetzen, damit andere Leser nie eine halbe Datei sehen
    let tmp = file.with_extension("xbel.nocta-tmp");
    std::fs::write(&tmp, out)?;
    std::fs::rename(&tmp, file)
}

/// Ansichtseinstellungen des Explorers: Schalter im Ergebnis, Bit der Abfrage, Wert in der Registry, die Zahl,
/// die „an“ bedeutet, und die Vorgabe von Windows, wenn dort nichts steht
const SHELL_FLAGS: [(u32, u32, &str, u32, bool); 10] = [
    (0, 0x1, "Hidden", 1, false),                 // fShowAllObjects
    (1, 0x2, "HideFileExt", 0, false),            // fShowExtensions
    (3, 0x20, "Hidden", 2, true),                 // fShowSysFiles: „nicht anzeigen“ ist gewählt
    (4, 0x8, "ShowCompColor", 1, false),          // fShowCompColor
    (5, 0x80, "", 1, true),                       // fDoubleClickInWebView: Nocta öffnet mit Doppelklick
    (8, 0x800, "DontPrettyPath", 1, false),       // fDontPrettyPath
    (11, 0x2000, "ShowInfoTip", 1, true),         // fShowInfoTip
    (12, 0x4000, "HideIcons", 1, false),          // fHideIcons
    (13, 0x80_0000, "AutoCheckSelect", 1, false), // fAutoCheckSelect
    (14, 0x100_0000, "IconsOnly", 1, false),      // fIconsOnly
];
/// Schalter ohne Gegenstück in Nocta (Active Desktop, klassischer Stil, Netzlaufwerk-Knopf) bleiben aus.
unsafe extern "win64" fn SHGetSettings(out: *mut u32, mask: u32) {
    if out.is_null() {
        return;
    }
    const KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced";
    let flags = super::advapi32::edit(|reg| {
        let mut flags = 0;
        for (bit, asked, name, on, usual) in SHELL_FLAGS {
            let stored = reg.get(false, KEY, name).and_then(|(_, d)| Some(u32::from_le_bytes(d.get(..4)?.try_into().ok()?)));
            if mask & asked != 0 && stored.map_or(usual, |v| v == on) {
                flags |= 1 << bit;
            }
        }
        flags
    });
    out.write_unaligned(flags.unwrap_or(0));
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        SHAddToRecentDocs,
        SHGetSettings,
        SetCurrentProcessExplicitAppUserModelID,
        GetCurrentProcessExplicitAppUserModelID,
        SHGetKnownFolderPath,
        SHGetKnownFolderIDList,
        SHGetMalloc,
        SHGetFolderPathA,
        SHGetFolderPathW,
        SHPathPrepareForWriteW,
        SHPathPrepareForWriteA,
        SHGetStockIconInfo,
        SHGetImageList,
        SHGetSpecialFolderPathA,
        SHGetSpecialFolderPathW,
        SHGetSpecialFolderLocation,
        SHGetFolderLocation,
        SHGetPathFromIDListA,
        SHGetPathFromIDListW,
        ILFree,
        SHCLSIDFromString,
        CommandLineToArgvW,
        SHChangeNotify,
        SHGetFileInfoW,
        SHAppBarMessage,
        SHGetPropertyStoreForWindow,
        SHGetFileInfoA,
        Shell_NotifyIconW,
        Shell_NotifyIconA,
        SHFileOperationW,
        ShellExecuteExW,
        ShellExecuteExA,
        ShellExecuteW,
        ShellExecuteA,
        IsUserAnAdmin,
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn zuletzt_benutzt_xbel() {
        let dir = std::env::temp_dir().join(format!("nocta-xbel-{}", std::process::id()));
        let f = dir.join("recently-used.xbel");
        std::fs::create_dir_all(&dir).unwrap();
        let fremd = "<bookmark href=\"file:///fremd\" added=\"x\"><info/></bookmark>";
        std::fs::write(&f, format!("<?xml version=\"1.0\"?>\n<xbel version=\"1.0\">\n{fremd}\n</xbel>\n")).unwrap();
        super::recent_update(&f, Some(std::path::Path::new("/tmp/a b&c.txt"))).unwrap();
        super::recent_update(&f, Some(std::path::Path::new("/tmp/a b&c.txt"))).unwrap();
        let s = std::fs::read_to_string(&f).unwrap();
        assert!(s.contains(fremd));
        assert_eq!(s.matches("href=\"file:///tmp/a%20b%26c.txt\"").count(), 1, "{s}");
        super::recent_update(&f, None).unwrap();
        let s = std::fs::read_to_string(&f).unwrap();
        assert!(s.contains(fremd) && !s.contains("a%20b"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
    use super::*;

    #[test]
    fn pidl_roundtrip() {
        let p = make_pidl("C:\\Users\\x\\Desktop");
        assert_eq!(unsafe { pidl_path(p) }.as_deref(), Some("C:\\Users\\x\\Desktop"));
        unsafe { crate::win::heap::free(p) };
    }

    #[test]
    fn csidl_known_folders() {
        assert_eq!(csidl_path(0x26).as_deref(), Some("C:\\Program Files"));
        assert_eq!(csidl_path(0x8023).as_deref(), Some("C:\\ProgramData")); // CSIDL_FLAG_CREATE
        assert!(csidl_path(0x1A).unwrap().ends_with("\\AppData\\Roaming"));
        assert!(csidl_path(0x99).is_none());
    }

    #[test]
    fn file_operation_copy_move_delete() {
        let d = std::env::temp_dir().join(format!("nocta-shfo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("a/sub")).unwrap();
        std::fs::write(d.join("a/eins.txt"), "1").unwrap();
        std::fs::write(d.join("a/sub/zwei.txt"), "2").unwrap();
        let w = |p: &str| format!("Z:{}", d.join(p).to_string_lossy().replace('/', "\\"));
        assert_eq!(file_operation(FO_COPY, &[w("a\\*.*")], &[w("b")], 0), 0);
        assert_eq!(std::fs::read_to_string(d.join("b/sub/zwei.txt")).unwrap(), "2");
        assert_eq!(file_operation(FO_MOVE, &[w("b\\eins.txt")], &[w("c.txt")], 0), 0);
        assert!(d.join("c.txt").exists() && !d.join("b/eins.txt").exists());
        assert_eq!(file_operation(FO_DELETE, &[w("b")], &[], 0), 0);
        assert!(!d.join("b").exists());
        assert_eq!(file_operation(FO_DELETE, &[w("gibtsnicht")], &[], 0), 2);
        let _ = std::fs::remove_dir_all(&d);
    }
}

/// SHGetMalloc: der Task-Allokator (wie CoGetMalloc(MEMCTX_TASK))
unsafe extern "win64" fn SHGetMalloc(out: *mut u8) -> u32 {
    if out.is_null() {
        return 0x8007_0057;
    }
    crate::wow::put_ptr(out, super::ole32::task_malloc());
    0
}
