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

const PIDL_MAGIC: &[u8; 4] = b"NOCT";

/// Ein Element: cb (u16), Kennung, Pfad als UTF-16 mit NUL; danach Abschluss (cb = 0).
pub fn make_pidl(path: &str) -> *mut u8 {
    let w: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let cb = 2 + 4 + w.len() * 2;
    // SAFETY: frischer Block passender Größe; wird per CoTaskMemFree/ILFree (free) freigegeben.
    unsafe {
        let p = super::heap::malloc(cb + 2);
        if p.is_null() {
            return p;
        }
        (p as *mut u16).write_unaligned(cb as u16);
        std::ptr::copy_nonoverlapping(PIDL_MAGIC.as_ptr(), p.add(2), 4);
        std::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, p.add(6), w.len() * 2);
        (p.add(cb) as *mut u16).write_unaligned(0);
        p
    }
}

/// Pfad aus einer eigenen PIDL; fremde PIDLs werden nicht verstanden.
///
/// # Safety
/// `p` ist NULL oder zeigt auf eine gültige ITEMIDLIST.
pub unsafe fn pidl_path(p: *const u8) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let cb = (p as *const u16).read_unaligned() as usize;
    if cb < 8 || std::slice::from_raw_parts(p.add(2), 4) != PIDL_MAGIC {
        return None;
    }
    let n = (cb - 6) / 2;
    let w: Vec<u16> = (0..n).map(|i| (p.add(6 + 2 * i) as *const u16).read_unaligned()).take_while(|&c| c != 0).collect();
    Some(String::from_utf16_lossy(&w))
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

/// SHFILEINFOW: hIcon@0, iIcon@8, dwAttributes@12, szDisplayName[260]@16, szTypeName[80]@536.
pub(crate) unsafe extern "win64" fn SHGetFileInfoW(path: *const u16, attrs: u32, info: *mut u8, size: u32, flags: u32) -> usize {
    let name = if flags & SHGFI_PIDL != 0 { pidl_path(path as *const u8) } else { str_w(path) };
    let Some(name) = name else { return 0 };
    if flags & (SHGFI_ICON | SHGFI_SYSICONINDEX | SHGFI_ICONLOCATION) != 0 {
        // Symbole und die System-Bildliste gibt es noch nicht (KI-PE-013).
        eprintln!("nocta-pe: SHGetFileInfo: Symbole werden noch nicht unterstützt (Flags {flags:#x})");
        return 0;
    }
    let is_dir = if flags & SHGFI_USEFILEATTRIBUTES != 0 {
        attrs & super::fs::FILE_ATTRIBUTE_DIRECTORY != 0
    } else {
        match unix(&name) {
            Some(p) if p.exists() => p.is_dir(),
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
    if info.is_null() || (size as usize) < 696 {
        return 0;
    }
    std::ptr::write_bytes(info, 0, 696);
    let short = name.trim_end_matches('\\').rsplit(['\\', '/']).next().unwrap_or(&name).to_string();
    if flags & SHGFI_DISPLAYNAME != 0 {
        put_path(if short.is_empty() { &name } else { &short }, info.add(16) as *mut u16);
    }
    if flags & SHGFI_TYPENAME != 0 {
        let t = if is_dir {
            "Dateiordner".to_string()
        } else {
            match short.rsplit_once('.') {
                Some((_, ext)) if !ext.is_empty() => format!("{}-Datei", ext.to_uppercase()),
                _ => "Datei".into(),
            }
        };
        let w: Vec<u16> = t.encode_utf16().take(79).collect();
        std::ptr::copy_nonoverlapping(w.as_ptr(), info.add(536) as *mut u16, w.len());
    }
    if flags & SHGFI_ATTRIBUTES != 0 {
        // SFGAO_FILESYSTEM | SFGAO_FOLDER (bei Ordnern) | SFGAO_CANCOPY/MOVE/DELETE/RENAME
        let mut a = 0x4000_0000u32 | 0x1 | 0x2 | 0x20 | 0x10;
        if is_dir {
            a |= 0x2000_0000;
        }
        *(info.add(12) as *mut u32) = a;
    }
    1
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
            if process::create_process(Some(exe), Some(cmd), 0, std::ptr::null(), dir, si.as_ptr(), pi.as_mut_ptr()) == FALSE {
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
    match std::process::Command::new("xdg-open").arg(&target).spawn() {
        Ok(_) => Ok(0),
        Err(_) => Err(1155),
    }
}

/// SHELLEXECUTEINFOW (x64): cbSize@0, fMask@4, hwnd@8, lpVerb@16, lpFile@24, lpParameters@32,
/// lpDirectory@40, nShow@48, hInstApp@56, …, hProcess@104.
pub(crate) unsafe extern "win64" fn ShellExecuteExW(info: *mut u8) -> Bool {
    if info.is_null() || *(info as *const u32) < 112 {
        teb::set_last_error(87);
        return FALSE;
    }
    const SEE_MASK_NOCLOSEPROCESS: u32 = 0x40;
    let mask = *(info.add(4) as *const u32);
    let rd = |o: usize| str_w(*(info.add(o) as *const *const u16));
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

/// IsUserAnAdmin: Nocta-Programme laufen als normaler Benutzer.
extern "win64" fn IsUserAnAdmin() -> Bool {
    FALSE
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        SHGetFolderPathA,
        SHGetFolderPathW,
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
        SHFileOperationW,
        ShellExecuteExW,
        ShellExecuteW,
        IsUserAnAdmin,
    ]
}

#[cfg(test)]
mod tests {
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
