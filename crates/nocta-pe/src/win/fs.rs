#![allow(non_snake_case)]
//! kernel32: Dateisystem, Arbeitsverzeichnis, Umgebungsvariablen, Modulpfad (Stufe W4, Teil 1).
//! Referenz: öffentliche Win32-Dokumentation (fileapi.h, processenv.h, libloaderapi.h).
//!
//! Pfade werden über `paths.rs` übersetzt (Laufwerke, `\`, Groß-/Kleinschreibung).
//! Nicht unterstützte Optionen (z. B. asynchrone E/A, Sicherheitsattribute mit Inhalt)
//! führen zu einem klaren Fehler statt zu stillem Erfolg.

use super::handles::{self, Object, INVALID_HANDLE_VALUE};
use super::kernel32::{Bool, FALSE, TRUE};
use super::paths;
use crate::teb;
use std::collections::HashMap;
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_PATH_NOT_FOUND: u32 = 3;
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_NO_MORE_FILES: u32 = 18;
const ERROR_FILE_EXISTS: u32 = 80;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_DIR_NOT_EMPTY: u32 = 145;
const ERROR_ALREADY_EXISTS: u32 = 183;
const ERROR_ENVVAR_NOT_FOUND: u32 = 203;
const ERROR_INVALID_DRIVE: u32 = 15;

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_APPEND_DATA: u32 = 0x0004;
const FILE_WRITE_DATA: u32 = 0x0002;
const FILE_READ_DATA: u32 = 0x0001;
const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

pub const FILE_ATTRIBUTE_READONLY: u32 = 0x01;
pub const FILE_ATTRIBUTE_HIDDEN: u32 = 0x02;
pub const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
/// Art der Verknüpfung in WIN32_FIND_DATA
pub(crate) const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;
pub const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
pub const FILE_ATTRIBUTE_ARCHIVE: u32 = 0x20;
const INVALID_FILE_ATTRIBUTES: u32 = u32::MAX;

/// Linux-Pfad, der zum Exe gehört (für GetModuleFileName), vom Loader gesetzt.
pub static EXE_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);

pub(crate) fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// Für andere Module (ohne Pfadbezug).
pub fn errno_to_win_pub(e: i32) -> u32 {
    errno_to_win(e, None)
}

pub(crate) fn errno_to_win(e: i32, path: Option<&Path>) -> u32 {
    match e {
        libc::ENOENT => {
            // Fehlt schon das Verzeichnis, meldet Windows PATH_NOT_FOUND.
            let parent_missing = path.and_then(|p| p.parent()).is_some_and(|d| !d.as_os_str().is_empty() && !d.exists());
            if parent_missing {
                ERROR_PATH_NOT_FOUND
            } else {
                ERROR_FILE_NOT_FOUND
            }
        }
        libc::ENOTDIR => ERROR_PATH_NOT_FOUND,
        libc::EACCES | libc::EPERM | libc::EISDIR => ERROR_ACCESS_DENIED,
        libc::EEXIST => ERROR_FILE_EXISTS,
        libc::ENOTEMPTY => ERROR_DIR_NOT_EMPTY,
        libc::EBADF => ERROR_INVALID_HANDLE,
        _ => 31,
    }
}

pub(crate) unsafe fn str_a(p: *const u8) -> Option<String> {
    if p.is_null() {
        return None;
    }
    Some(String::from_utf8_lossy(super::cstr_bytes(p)).into_owned())
}

pub(crate) unsafe fn str_w(p: *const u16) -> Option<String> {
    if p.is_null() {
        return None;
    }
    Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, super::wstr_len(p))))
}

/// Übersetzt einen Windows-Pfad; bei unbekanntem Laufwerk LastError setzen.
pub(crate) fn unix(win: &str) -> Option<PathBuf> {
    match paths::to_unix(win) {
        Ok(p) => Some(p),
        Err(_) => {
            teb::set_last_error(ERROR_INVALID_DRIVE);
            None
        }
    }
}

pub(crate) fn cpath(p: &Path) -> CString {
    CString::new(p.as_os_str().as_bytes()).unwrap_or_default()
}

/// Ergebnis in einen A-Puffer schreiben (Windows-Semantik: zu klein → benötigte Größe inkl. NUL).
pub(crate) unsafe fn put_a(s: &str, buf: *mut u8, size: u32) -> u32 {
    let b = s.as_bytes();
    if buf.is_null() || (size as usize) < b.len() + 1 {
        return b.len() as u32 + 1;
    }
    std::ptr::copy_nonoverlapping(b.as_ptr(), buf, b.len());
    *buf.add(b.len()) = 0;
    b.len() as u32
}

pub(crate) unsafe fn put_w(s: &str, buf: *mut u16, size: u32) -> u32 {
    let w: Vec<u16> = s.encode_utf16().collect();
    if buf.is_null() || (size as usize) < w.len() + 1 {
        return w.len() as u32 + 1;
    }
    std::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
    *buf.add(w.len()) = 0;
    w.len() as u32
}

// ---- CreateFile ----------------------------------------------------------------------------

pub(super) fn create_file(name: Option<String>, access: u32, disposition: u32, flags: u32) -> usize {
    let Some(name) = name else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return INVALID_HANDLE_VALUE;
    };
    if let Some(pipe) = super::aio::pipe_name(&name) {
        return super::aio::open_pipe(&pipe, flags & FILE_FLAG_OVERLAPPED != 0).unwrap_or_else(|e| {
            teb::set_last_error(e);
            INVALID_HANDLE_VALUE
        });
    }
    // Gerätenamen
    let upper = name.to_ascii_uppercase();
    let dev = match upper.as_str() {
        "CONOUT$" => Some(1),
        "CONIN$" => Some(0),
        _ => None,
    };
    if let Some(fd) = dev {
        let d = unsafe { libc::dup(fd) };
        return handles::insert(Object::Fd { fd: d, owned: true });
    }
    let path = if upper == "NUL" || upper.ends_with("\\NUL") {
        PathBuf::from("/dev/null")
    } else {
        match unix(&name) {
            Some(p) => p,
            None => return INVALID_HANDLE_VALUE,
        }
    };
    let read = access & (GENERIC_READ | FILE_READ_DATA) != 0;
    let write = access & (GENERIC_WRITE | FILE_WRITE_DATA | FILE_APPEND_DATA) != 0;
    let mut oflags = match (read, write) {
        (_, false) => libc::O_RDONLY,
        (false, true) => libc::O_WRONLY,
        (true, true) => libc::O_RDWR,
    };
    if access & FILE_APPEND_DATA != 0 && access & FILE_WRITE_DATA == 0 && access & GENERIC_WRITE == 0 {
        oflags |= libc::O_APPEND;
    }
    if flags & FILE_FLAG_OPEN_REPARSE_POINT != 0 && matches!(disposition, 3 | 4) && is_program_link(&path) {
        // Die Verknüpfung selbst: Angaben lesen und löschen geht, Inhalt hat sie keinen
        // SAFETY: gültiger Pfad mit NUL am Ende
        let fd = unsafe { libc::open(cpath(&path).as_ptr(), libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
        if fd < 0 {
            teb::set_last_error(errno_to_win(errno(), Some(&path)));
            return INVALID_HANDLE_VALUE;
        }
        if flags & FILE_FLAG_DELETE_ON_CLOSE != 0 {
            let _ = std::fs::remove_file(&path);
        }
        teb::set_last_error(if disposition == 4 { ERROR_ALREADY_EXISTS } else { 0 });
        return handles::insert(Object::Fd { fd, owned: true });
    }
    let existed = path.exists();
    match disposition {
        1 => oflags |= libc::O_CREAT | libc::O_EXCL,  // CREATE_NEW
        2 => oflags |= libc::O_CREAT | libc::O_TRUNC, // CREATE_ALWAYS
        3 => {}                                       // OPEN_EXISTING
        4 => oflags |= libc::O_CREAT,                 // OPEN_ALWAYS
        5 => oflags |= libc::O_TRUNC,                 // TRUNCATE_EXISTING
        _ => {
            teb::set_last_error(ERROR_INVALID_PARAMETER);
            return INVALID_HANDLE_VALUE;
        }
    }
    if path.is_dir() {
        // Verzeichnisse lassen sich (mit FILE_FLAG_BACKUP_SEMANTICS) nur lesend öffnen
        oflags = libc::O_RDONLY | libc::O_DIRECTORY;
    }
    let fd = unsafe { libc::open(cpath(&path).as_ptr(), oflags | libc::O_CLOEXEC, 0o666) };
    if fd < 0 {
        teb::set_last_error(errno_to_win(errno(), Some(&path)));
        return INVALID_HANDLE_VALUE;
    }
    if flags & FILE_FLAG_DELETE_ON_CLOSE != 0 {
        // Unter Linux sofort entfernen: der Inhalt bleibt erreichbar, bis das Handle zu ist.
        unsafe { libc::unlink(cpath(&path).as_ptr()) };
    }
    // Windows setzt bei CREATE_ALWAYS/OPEN_ALWAYS auf bestehender Datei ERROR_ALREADY_EXISTS
    teb::set_last_error(if existed && (disposition == 2 || disposition == 4) { ERROR_ALREADY_EXISTS } else { 0 });
    let h = handles::insert(Object::Fd { fd, owned: true });
    if flags & FILE_FLAG_OVERLAPPED != 0 {
        super::aio::mark_overlapped(h);
    }
    h
}

unsafe extern "win64" fn CreateFileA(name: *const u8, access: u32, _share: u32, sec: usize, disp: u32, flags: u32, _tmpl: usize) -> usize {
    super::kernelmore::created(create_file(str_a(name), access, disp, flags), sec)
}

pub(super) unsafe extern "win64" fn CreateFileW(
    name: *const u16,
    access: u32,
    _share: u32,
    sec: usize,
    disp: u32,
    flags: u32,
    _tmpl: usize,
) -> usize {
    super::kernelmore::created(create_file(str_w(name), access, disp, flags), sec)
}

pub(crate) fn fd_of(h: usize) -> Option<i32> {
    match handles::get(h) {
        Some(Object::Fd { fd, .. }) => Some(fd),
        _ => {
            teb::set_last_error(ERROR_INVALID_HANDLE);
            None
        }
    }
}

unsafe fn fstat(fd: i32) -> Option<libc::stat> {
    let mut st: libc::stat = std::mem::zeroed();
    if libc::fstat(fd, &mut st) != 0 {
        teb::set_last_error(errno_to_win(errno(), None));
        return None;
    }
    Some(st)
}

unsafe extern "win64" fn GetFileSize(h: usize, high: *mut u32) -> u32 {
    let Some(st) = fd_of(h).and_then(|fd| fstat(fd)) else { return u32::MAX };
    let size = st.st_size as u64;
    if !high.is_null() {
        *high = (size >> 32) as u32;
    }
    teb::set_last_error(0);
    size as u32
}

pub(super) unsafe extern "win64" fn GetFileSizeEx(h: usize, out: *mut i64) -> Bool {
    let Some(st) = fd_of(h).and_then(|fd| fstat(fd)) else { return FALSE };
    out.write_unaligned(st.st_size);
    TRUE
}

pub(super) unsafe extern "win64" fn GetFileType(h: usize) -> u32 {
    let Some(st) = fd_of(h).and_then(|fd| fstat(fd)) else { return 0 };
    match st.st_mode & libc::S_IFMT {
        libc::S_IFCHR => 2,                  // FILE_TYPE_CHAR
        libc::S_IFIFO | libc::S_IFSOCK => 3, // FILE_TYPE_PIPE
        _ => 1,                              // FILE_TYPE_DISK
    }
}

fn seek(h: usize, dist: i64, method: u32) -> Option<i64> {
    let fd = fd_of(h)?;
    let whence = match method {
        0 => libc::SEEK_SET,
        1 => libc::SEEK_CUR,
        2 => libc::SEEK_END,
        _ => {
            teb::set_last_error(ERROR_INVALID_PARAMETER);
            return None;
        }
    };
    let r = unsafe { libc::lseek(fd, dist, whence) };
    if r < 0 {
        teb::set_last_error(if errno() == libc::EINVAL { 131 } else { errno_to_win(errno(), None) }); // ERROR_NEGATIVE_SEEK
        return None;
    }
    Some(r)
}

unsafe extern "win64" fn SetFilePointer(h: usize, low: i32, high: *mut i32, method: u32) -> u32 {
    let dist = if high.is_null() { low as i64 } else { ((*high as i64) << 32) | (low as u32 as i64) };
    match seek(h, dist, method) {
        Some(pos) => {
            if !high.is_null() {
                *high = (pos >> 32) as i32;
            }
            teb::set_last_error(0);
            pos as u32
        }
        None => u32::MAX, // INVALID_SET_FILE_POINTER
    }
}

pub(super) unsafe extern "win64" fn SetFilePointerEx(h: usize, dist: i64, new: *mut i64, method: u32) -> Bool {
    match seek(h, dist, method) {
        Some(pos) => {
            if !new.is_null() {
                new.write_unaligned(pos);
            }
            TRUE
        }
        None => FALSE,
    }
}

pub(super) extern "win64" fn SetEndOfFile(h: usize) -> Bool {
    let Some(fd) = fd_of(h) else { return FALSE };
    let pos = unsafe { libc::lseek(fd, 0, libc::SEEK_CUR) };
    if pos < 0 || unsafe { libc::ftruncate(fd, pos) } != 0 {
        teb::set_last_error(errno_to_win(errno(), None));
        return FALSE;
    }
    TRUE
}

extern "win64" fn FlushFileBuffers(h: usize) -> Bool {
    let Some(fd) = fd_of(h) else { return FALSE };
    // Konsole/Pipe: nichts zu tun (Windows meldet dort ebenfalls Erfolg bzw. ignoriert)
    if unsafe { libc::fsync(fd) } != 0 && errno() != libc::EINVAL {
        teb::set_last_error(errno_to_win(errno(), None));
        return FALSE;
    }
    TRUE
}

// ---- Dateien und Verzeichnisse -----------------------------------------------------------------

fn path_op(name: Option<String>, op: impl FnOnce(&CString) -> i32) -> Bool {
    let Some(p) = name.and_then(|n| unix(&n)) else {
        teb::set_last_error(ERROR_PATH_NOT_FOUND);
        return FALSE;
    };
    if op(&cpath(&p)) != 0 {
        teb::set_last_error(errno_to_win(errno(), Some(&p)));
        return FALSE;
    }
    TRUE
}

unsafe extern "win64" fn DeleteFileA(n: *const u8) -> Bool {
    path_op(str_a(n), |c| libc::unlink(c.as_ptr()))
}
pub(super) unsafe extern "win64" fn DeleteFileW(n: *const u16) -> Bool {
    path_op(str_w(n), |c| libc::unlink(c.as_ptr()))
}
/// CreateDirectory meldet ein vorhandenes Ziel als ERROR_ALREADY_EXISTS (183), nicht 80.
fn create_dir(name: Option<String>) -> Bool {
    let ok = path_op(name, |c| unsafe { libc::mkdir(c.as_ptr(), 0o777) });
    if ok == FALSE && teb::last_error() == ERROR_FILE_EXISTS {
        teb::set_last_error(ERROR_ALREADY_EXISTS);
    }
    ok
}
unsafe extern "win64" fn CreateDirectoryA(n: *const u8, _sec: usize) -> Bool {
    create_dir(str_a(n))
}
pub(super) unsafe extern "win64" fn CreateDirectoryW(n: *const u16, _sec: usize) -> Bool {
    create_dir(str_w(n))
}
fn remove_dir(n: Option<String>) -> Bool {
    // „C:\\Program Files“ und Ähnliches ist unter Windows nie leer; Deinstallationsprogramme
    // verlassen sich darauf und versuchen auch die Elternordner zu löschen
    if n.as_ref().is_some_and(|n| super::shell32::is_system_dir(&super::sysinfo::full_path(n))) {
        teb::set_last_error(145); // ERROR_DIR_NOT_EMPTY
        return FALSE;
    }
    // SAFETY: gültige Zeichenkette mit Nullzeichen
    path_op(n, |c| unsafe { libc::rmdir(c.as_ptr()) })
}
unsafe extern "win64" fn RemoveDirectoryA(n: *const u8) -> Bool {
    remove_dir(str_a(n))
}
unsafe extern "win64" fn RemoveDirectoryW(n: *const u16) -> Bool {
    remove_dir(str_w(n))
}

fn move_file(from: Option<String>, to: Option<String>) -> Bool {
    let (Some(a), Some(b)) = (from.and_then(|n| unix(&n)), to.and_then(|n| unix(&n))) else {
        teb::set_last_error(ERROR_PATH_NOT_FOUND);
        return FALSE;
    };
    if b.exists() {
        teb::set_last_error(ERROR_ALREADY_EXISTS); // MoveFile ersetzt nie
        return FALSE;
    }
    if unsafe { libc::rename(cpath(&a).as_ptr(), cpath(&b).as_ptr()) } != 0 {
        teb::set_last_error(errno_to_win(errno(), Some(&a)));
        return FALSE;
    }
    TRUE
}
unsafe extern "win64" fn MoveFileA(a: *const u8, b: *const u8) -> Bool {
    move_file(str_a(a), str_a(b))
}
unsafe extern "win64" fn MoveFileW(a: *const u16, b: *const u16) -> Bool {
    move_file(str_w(a), str_w(b))
}

pub(crate) fn attributes_of(p: &Path, meta: &std::fs::Metadata) -> u32 {
    let mut a = if meta.is_dir() { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_ARCHIVE };
    if meta.permissions().readonly() {
        a |= FILE_ATTRIBUTE_READONLY;
    }
    if p.file_name().is_some_and(|n| n.as_bytes().first() == Some(&b'.') && n != "." && n != "..") {
        a |= FILE_ATTRIBUTE_HIDDEN; // Linux-Konvention: Punktdateien sind versteckt
    }
    a
}

/// Verknüpfung innerhalb von Laufwerk C:, also von einem Windows-Programm angelegt (CreateSymbolicLink). Alle anderen
/// gehören zum Linux-System oder führen zu den Ordnern des Benutzers; Programme sehen dort gleich das Ziel, weil viele beim
/// Durchsuchen Verknüpfungen auslassen.
fn is_program_link(p: &Path) -> bool {
    if !p.is_symlink() {
        return false;
    }
    let (Ok(to), Some(c)) = (std::fs::read_link(p), paths::drive_root('C')) else { return false };
    p.starts_with(&c) && (to.is_relative() || to.starts_with(&c))
}
/// Angaben, Attribute und Größe zu einem Pfad. Bei Verknüpfungen von Programmen wie unter Windows die der Verknüpfung selbst,
/// auch wenn ihr Ziel fehlt.
pub(crate) fn describe(p: &Path) -> std::io::Result<(std::fs::Metadata, u32, u64)> {
    if is_program_link(p) {
        let kind = if p.is_dir() { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_ARCHIVE };
        return Ok((std::fs::symlink_metadata(p)?, kind | FILE_ATTRIBUTE_REPARSE_POINT, 0));
    }
    let m = std::fs::metadata(p)?;
    let (a, n) = (attributes_of(p, &m), if m.is_dir() { 0 } else { m.len() });
    Ok((m, a, n))
}

/// Attribute einer Verknüpfung, die selbst geöffnet ist (FILE_FLAG_OPEN_REPARSE_POINT); sonst `None`
pub(crate) fn open_link(fd: i32, st: &libc::stat) -> Option<u32> {
    if st.st_mode & libc::S_IFMT != libc::S_IFLNK {
        return None;
    }
    let p = std::fs::read_link(format!("/proc/self/fd/{fd}")).ok()?;
    describe(&p).ok().map(|d| d.1)
}

fn get_attributes(name: Option<String>) -> u32 {
    let Some(p) = name.and_then(|n| unix(&n)) else { return INVALID_FILE_ATTRIBUTES };
    match describe(&p) {
        Ok((_, a, _)) => a,
        Err(e) => {
            teb::set_last_error(errno_to_win(e.raw_os_error().unwrap_or(0), Some(&p)));
            INVALID_FILE_ATTRIBUTES
        }
    }
}
unsafe extern "win64" fn GetFileAttributesA(n: *const u8) -> u32 {
    get_attributes(str_a(n))
}
unsafe extern "win64" fn GetFileAttributesW(n: *const u16) -> u32 {
    get_attributes(str_w(n))
}

/// GetCompressedFileSize: belegter Plattenplatz. Nicht komprimierte Dateien melden ihre Größe,
/// dünn besetzte (sparse) Dateien nur die belegten Blöcke – wie unter Windows.
fn compressed_size(name: Option<String>, high: *mut u32) -> u32 {
    use std::os::unix::fs::MetadataExt;
    let Some(p) = name.and_then(|n| unix(&n)) else {
        teb::set_last_error(3);
        return u32::MAX;
    };
    match std::fs::metadata(&p) {
        Ok(m) => {
            let v = if m.is_dir() { 0 } else { m.len().min(m.blocks() * 512) };
            if !high.is_null() {
                // SAFETY: lpFileSizeHigh zeigt laut Vertrag auf ein DWORD
                unsafe { *high = (v >> 32) as u32 };
            }
            teb::set_last_error(0);
            v as u32
        }
        Err(e) => {
            teb::set_last_error(errno_to_win(e.raw_os_error().unwrap_or(0), Some(&p)));
            u32::MAX
        }
    }
}
unsafe extern "win64" fn GetCompressedFileSizeW(n: *const u16, high: *mut u32) -> u32 {
    compressed_size(str_w(n), high)
}
unsafe extern "win64" fn GetCompressedFileSizeA(n: *const u8, high: *mut u32) -> u32 {
    compressed_size(str_a(n), high)
}

// ---- Arbeitsverzeichnis ----------------------------------------------------------------------

unsafe extern "win64" fn GetCurrentDirectoryA(size: u32, buf: *mut u8) -> u32 {
    put_a(&paths::current_dir_windows(), buf, size)
}
unsafe extern "win64" fn GetCurrentDirectoryW(size: u32, buf: *mut u16) -> u32 {
    put_w(&paths::current_dir_windows(), buf, size)
}
unsafe extern "win64" fn SetCurrentDirectoryA(n: *const u8) -> Bool {
    path_op(str_a(n), |c| libc::chdir(c.as_ptr()))
}
unsafe extern "win64" fn SetCurrentDirectoryW(n: *const u16) -> Bool {
    path_op(str_w(n), |c| libc::chdir(c.as_ptr()))
}

// ---- Umgebung ------------------------------------------------------------------------------

pub(crate) fn env_get(name: Option<String>) -> Option<String> {
    let name = name?;
    if drive_var(&name) {
        return DRIVE_DIRS.lock().unwrap().iter().find(|e| e.0.eq_ignore_ascii_case(&name)).map(|e| e.1.clone());
    }
    if let Some(v) = super::sysinfo::windows_env(&name) {
        return Some(v);
    }
    // Windows: Groß-/Kleinschreibung egal
    std::env::vars_os().find(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case(&name)).map(|(_, v)| v.to_string_lossy().into_owned())
}
unsafe extern "win64" fn GetEnvironmentVariableA(n: *const u8, buf: *mut u8, size: u32) -> u32 {
    match env_get(str_a(n)) {
        Some(v) => put_a(&v, buf, size),
        None => {
            teb::set_last_error(ERROR_ENVVAR_NOT_FOUND);
            0
        }
    }
}
unsafe extern "win64" fn GetEnvironmentVariableW(n: *const u16, buf: *mut u16, size: u32) -> u32 {
    match env_get(str_w(n)) {
        Some(v) => put_w(&v, buf, size),
        None => {
            teb::set_last_error(ERROR_ENVVAR_NOT_FOUND);
            0
        }
    }
}
/// Umgebungsblock wie unter Windows: „NAME=Wert\0…\0\0“, ohne Beachtung der Schreibweise
/// sortiert. Windows-Variablen (Profil, SystemRoot …) ersetzen gleichnamige Linux-Variablen.
pub(crate) fn env_block() -> Vec<(String, String)> {
    const WINDOWS_VARS: &[&str] = &[
        "ALLUSERSPROFILE",
        "APPDATA",
        "COMMONPROGRAMFILES",
        "COMMONPROGRAMFILES(X86)",
        "COMMONPROGRAMW6432",
        "COMPUTERNAME",
        "COMSPEC",
        "HOMEDRIVE",
        "HOMEPATH",
        "LOCALAPPDATA",
        "NUMBER_OF_PROCESSORS",
        "OS",
        "PATH",
        "PATHEXT",
        "PROCESSOR_ARCHITECTURE",
        "PROGRAMDATA",
        "PROGRAMFILES",
        "PROGRAMFILES(X86)",
        "PROGRAMW6432",
        "PUBLIC",
        "SYSTEMDRIVE",
        "SYSTEMROOT",
        "TEMP",
        "TMP",
        "USERDOMAIN",
        "USERNAME",
        "USERPROFILE",
        "WINDIR",
    ];
    let mut v: Vec<(String, String)> = Vec::new();
    for n in WINDOWS_VARS {
        if let Some(x) = super::sysinfo::windows_env(n) {
            v.push((n.to_string(), x));
        }
    }
    for (k, x) in std::env::vars_os() {
        let k = k.to_string_lossy().into_owned();
        if k.is_empty() || k.contains('=') || v.iter().any(|(n, _)| n.eq_ignore_ascii_case(&k)) {
            continue;
        }
        v.push((k, x.to_string_lossy().into_owned()));
    }
    v.sort_by_key(|(k, _)| k.to_uppercase());
    v
}
unsafe extern "win64" fn GetEnvironmentStringsW() -> *mut u16 {
    let mut w: Vec<u16> = Vec::new();
    for (k, x) in env_block() {
        w.extend(format!("{k}={x}").encode_utf16());
        w.push(0);
    }
    w.push(0);
    let p = super::heap::malloc(w.len() * 2) as *mut u16;
    if !p.is_null() {
        std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
    }
    p
}
/// ANSI-Fassung (ANSI-Codepage ist UTF-8, KI-PE-003)
unsafe extern "win64" fn GetEnvironmentStringsA() -> *mut u8 {
    let mut b: Vec<u8> = Vec::new();
    for (k, x) in env_block() {
        b.extend(format!("{k}={x}").bytes());
        b.push(0);
    }
    b.push(0);
    let p = super::heap::malloc(b.len());
    if !p.is_null() {
        std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
    }
    p
}
/// Alter Name ohne Endung (ANSI)
unsafe extern "win64" fn GetEnvironmentStrings() -> *mut u8 {
    GetEnvironmentStringsA()
}
unsafe extern "win64" fn FreeEnvironmentStringsW(p: *mut u16) -> Bool {
    super::heap::free(p as *mut u8);
    TRUE
}
unsafe extern "win64" fn FreeEnvironmentStringsA(p: *mut u8) -> Bool {
    super::heap::free(p);
    TRUE
}

/// Aktueller Ordner je Laufwerk in versteckten Variablen („=Z:“), die Laufzeitbibliotheken nach
/// jedem Ordnerwechsel setzen. Linux erlaubt „=“ in Namen nicht, daher eigene Ablage.
static DRIVE_DIRS: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());
fn drive_var(name: &str) -> bool {
    matches!(name.as_bytes(), [b'=', d, b':'] if d.is_ascii_alphabetic())
}

fn env_set(name: Option<String>, value: Option<String>) -> Bool {
    if let Some(n) = name.as_ref().filter(|n| drive_var(n)) {
        let mut d = DRIVE_DIRS.lock().unwrap();
        d.retain(|e| !e.0.eq_ignore_ascii_case(n));
        d.extend(value.map(|v| (n.clone(), v)));
        return TRUE;
    }
    let Some(name) = name.filter(|n| !n.is_empty() && !n.contains('=')) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    };
    match value {
        Some(v) => std::env::set_var(&name, v),
        // Auch eine Variable, die es nicht gibt, lässt sich löschen: Rusts `remove_var` verlässt
        // sich darauf und bricht das Programm sonst ab (codex.exe)
        None => std::env::remove_var(&name),
    }
    TRUE
}
unsafe extern "win64" fn SetEnvironmentVariableA(n: *const u8, v: *const u8) -> Bool {
    env_set(str_a(n), str_a(v))
}
unsafe extern "win64" fn SetEnvironmentVariableW(n: *const u16, v: *const u16) -> Bool {
    env_set(str_w(n), str_w(v))
}

// ---- Modulpfad ------------------------------------------------------------------------------

pub(crate) fn module_path(h: usize) -> Option<String> {
    let main = *super::kernel32::MAIN_IMAGE.lock().unwrap();
    if h != 0 && h != main {
        if let Some(m) = crate::modules::by_base(h) {
            return Some(paths::to_windows(&m.path));
        }
        teb::set_last_error(126); // ERROR_MOD_NOT_FOUND: eingebaute DLLs haben keine Datei
        return None;
    }
    let p = EXE_PATH.lock().unwrap().clone()?;
    Some(paths::to_windows(&p))
}
/// GetModuleFileName kürzt bei zu kleinem Puffer, terminiert und setzt ERROR_INSUFFICIENT_BUFFER.
unsafe extern "win64" fn GetModuleFileNameA(h: usize, buf: *mut u8, size: u32) -> u32 {
    let Some(s) = module_path(h) else { return 0 };
    if size == 0 || buf.is_null() {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    let b = s.as_bytes();
    let n = b.len().min(size as usize - 1);
    std::ptr::copy_nonoverlapping(b.as_ptr(), buf, n);
    *buf.add(n) = 0;
    teb::set_last_error(if n < b.len() { ERROR_INSUFFICIENT_BUFFER } else { 0 });
    if n < b.len() {
        size
    } else {
        n as u32
    }
}
pub(crate) unsafe extern "win64" fn GetModuleFileNameW(h: usize, buf: *mut u16, size: u32) -> u32 {
    let Some(s) = module_path(h) else { return 0 };
    if size == 0 || buf.is_null() {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    let w: Vec<u16> = s.encode_utf16().collect();
    let n = w.len().min(size as usize - 1);
    std::ptr::copy_nonoverlapping(w.as_ptr(), buf, n);
    *buf.add(n) = 0;
    teb::set_last_error(if n < w.len() { ERROR_INSUFFICIENT_BUFFER } else { 0 });
    if n < w.len() {
        size
    } else {
        n as u32
    }
}

// ---- Verzeichnisse durchsuchen ------------------------------------------------------------------

struct Entry {
    name: String,
    attrs: u32,
    size: u64,
    mtime: u64,
}

static FINDS: Mutex<Option<HashMap<usize, (Vec<Entry>, usize)>>> = Mutex::new(None);

#[repr(C)]
pub struct FindDataA {
    attrs: u32,
    creation: [u32; 2],
    access: [u32; 2],
    write: [u32; 2],
    size_high: u32,
    size_low: u32,
    reserved0: u32,
    reserved1: u32,
    name: [u8; 260],
    alt_name: [u8; 14],
}

#[repr(C)]
pub struct FindDataW {
    attrs: u32,
    creation: [u32; 2],
    access: [u32; 2],
    write: [u32; 2],
    size_high: u32,
    size_low: u32,
    reserved0: u32,
    reserved1: u32,
    name: [u16; 260],
    alt_name: [u16; 14],
}

/// Jetzige Zeit als FILETIME
pub(crate) fn now_filetime() -> u64 {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    filetime(d.as_secs() as i64, d.subsec_nanos() as i64)
}
pub(crate) fn filetime(unix_secs: i64, nsec: i64) -> u64 {
    const EPOCH_DIFF: u64 = 116_444_736_000_000_000;
    EPOCH_DIFF.wrapping_add((unix_secs as u64).wrapping_mul(10_000_000)).wrapping_add(nsec as u64 / 100)
}

fn list(pattern: &str) -> Option<Vec<Entry>> {
    let norm = pattern.replace('\\', "/");
    let (dir_win, pat) = match norm.rfind('/') {
        Some(i) => (&pattern[..i + 1], &norm[i + 1..]),
        None => ("", norm.as_str()),
    };
    let dir = if dir_win.is_empty() { PathBuf::from(".") } else { unix(dir_win)? };
    let rd = match std::fs::read_dir(&dir) {
        Ok(r) => r,
        Err(e) => {
            teb::set_last_error(if e.kind() == std::io::ErrorKind::NotFound {
                ERROR_PATH_NOT_FOUND
            } else {
                errno_to_win(e.raw_os_error().unwrap_or(0), None)
            });
            return None;
        }
    };
    let mut entries = Vec::new();
    let mut push = |name: String, p: &Path| {
        if let Ok((m, attrs, size)) = describe(p) {
            use std::os::unix::fs::MetadataExt;
            entries.push(Entry { attrs, size, mtime: filetime(m.mtime(), m.mtime_nsec()), name });
        }
    };
    // Windows liefert „.“ und „..“ für Unterverzeichnisse mit
    if dir != Path::new("/") {
        for special in [".", ".."] {
            if paths::wildcard_match(pat, special) {
                push(special.to_string(), &dir.join(special));
            }
        }
    }
    let name = |e: std::fs::DirEntry| e.file_name().to_string_lossy().into_owned();
    let mut names: Vec<(String, PathBuf)> = rd.filter_map(|e| e.ok()).map(|e| (name(e), dir.clone())).collect();
    // Programme aus einem Paket sehen dessen Dateien dazu; bei gleichem Namen gilt die Datei des Pakets
    if let Some((twin, rd)) = super::pkgvfs::twin(&dir).and_then(|t| std::fs::read_dir(&t).ok().map(|rd| (t, rd))) {
        for e in rd.filter_map(|e| e.ok()) {
            let (file, n) = (e.path().is_file(), name(e));
            match names.iter_mut().find(|(have, _)| have.to_lowercase() == n.to_lowercase()) {
                Some(have) if file => *have = (n, twin.clone()),
                Some(_) => {}
                None => names.push((n, twin.clone())),
            }
        }
    }
    names.sort_by_key(|n| n.0.to_lowercase());
    for (n, dir) in names {
        if paths::wildcard_match(pat, &n) {
            push(n.clone(), &dir.join(&n));
        }
    }
    if entries.is_empty() {
        teb::set_last_error(ERROR_FILE_NOT_FOUND);
        return None;
    }
    Some(entries)
}

unsafe fn fill_a(e: &Entry, out: *mut FindDataA) {
    let o = &mut *out;
    std::ptr::write_bytes(out, 0, 1);
    o.attrs = e.attrs;
    o.reserved0 = if e.attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 { IO_REPARSE_TAG_SYMLINK } else { 0 };
    o.write = [e.mtime as u32, (e.mtime >> 32) as u32];
    o.creation = o.write;
    o.access = o.write;
    o.size_high = (e.size >> 32) as u32;
    o.size_low = e.size as u32;
    let b = e.name.as_bytes();
    let n = b.len().min(259);
    o.name[..n].copy_from_slice(&b[..n]);
}

unsafe fn fill_w(e: &Entry, out: *mut FindDataW) {
    let o = &mut *out;
    std::ptr::write_bytes(out, 0, 1);
    o.attrs = e.attrs;
    o.reserved0 = if e.attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 { IO_REPARSE_TAG_SYMLINK } else { 0 };
    o.write = [e.mtime as u32, (e.mtime >> 32) as u32];
    o.creation = o.write;
    o.access = o.write;
    o.size_high = (e.size >> 32) as u32;
    o.size_low = e.size as u32;
    let w: Vec<u16> = e.name.encode_utf16().collect();
    let n = w.len().min(259);
    o.name[..n].copy_from_slice(&w[..n]);
}

fn find_first(pattern: Option<String>) -> Option<(usize, usize)> {
    let entries = list(&pattern?)?;
    let h = handles::insert(Object::Find);
    FINDS.lock().unwrap().get_or_insert_with(HashMap::new).insert(h, (entries, 1));
    Some((h, 0))
}

fn with_entry<R>(h: usize, idx: usize, f: impl FnOnce(&Entry) -> R) -> Option<R> {
    let g = FINDS.lock().unwrap();
    g.as_ref()?.get(&h).and_then(|(v, _)| v.get(idx)).map(f)
}

pub(crate) unsafe extern "win64" fn FindFirstFileA(p: *const u8, out: *mut FindDataA) -> usize {
    match find_first(str_a(p)) {
        Some((h, i)) => {
            with_entry(h, i, |e| fill_a(e, out));
            h
        }
        None => INVALID_HANDLE_VALUE,
    }
}
pub(crate) unsafe extern "win64" fn FindFirstFileW(p: *const u16, out: *mut FindDataW) -> usize {
    match find_first(str_w(p)) {
        Some((h, i)) => {
            with_entry(h, i, |e| fill_w(e, out));
            h
        }
        None => INVALID_HANDLE_VALUE,
    }
}

fn find_next(h: usize) -> Option<usize> {
    let mut g = FINDS.lock().unwrap();
    let Some((v, next)) = g.as_mut().and_then(|m| m.get_mut(&h)) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return None;
    };
    if *next >= v.len() {
        teb::set_last_error(ERROR_NO_MORE_FILES);
        return None;
    }
    *next += 1;
    Some(*next - 1)
}
unsafe extern "win64" fn FindNextFileA(h: usize, out: *mut FindDataA) -> Bool {
    match find_next(h) {
        Some(i) => {
            with_entry(h, i, |e| fill_a(e, out));
            TRUE
        }
        None => FALSE,
    }
}
unsafe extern "win64" fn FindNextFileW(h: usize, out: *mut FindDataW) -> Bool {
    match find_next(h) {
        Some(i) => {
            with_entry(h, i, |e| fill_w(e, out));
            TRUE
        }
        None => FALSE,
    }
}
extern "win64" fn FindClose(h: usize) -> Bool {
    let removed = FINDS.lock().unwrap().as_mut().and_then(|m| m.remove(&h)).is_some();
    if removed && handles::close(h) {
        TRUE
    } else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        FALSE
    }
}

/// Schreibt einen Namen samt Nullzeichen; `len` nennt vorher den Platz und nachher den Bedarf
unsafe fn put_link_name(name: &str, len: *mut u32, out: *mut u16) -> Bool {
    let w: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let room = len.read_unaligned() as usize;
    len.write_unaligned(w.len() as u32);
    if out.is_null() || room < w.len() {
        teb::set_last_error(234); // ERROR_MORE_DATA
        return FALSE;
    }
    std::ptr::copy_nonoverlapping(w.as_ptr(), out, w.len());
    TRUE
}
/// Alle Namen (harten Links) einer Datei, ohne Laufwerk. Bei mehreren Namen müsste Nocta das ganze
/// Dateisystem absuchen, denn Linux führt keine Liste davon; das lehnt es ab.
unsafe extern "win64" fn FindFirstFileNameW(file: *const u16, flags: u32, len: *mut u32, out: *mut u16) -> usize {
    if flags != 0 || len.is_null() {
        teb::set_last_error(87); // ERROR_INVALID_PARAMETER
        return INVALID_HANDLE_VALUE;
    }
    let Some(path) = str_w(file).and_then(|f| unix(&f)) else { return INVALID_HANDLE_VALUE };
    let links = match std::fs::metadata(&path) {
        Ok(m) => std::os::unix::fs::MetadataExt::nlink(&m),
        Err(_) => {
            teb::set_last_error(ERROR_FILE_NOT_FOUND);
            return INVALID_HANDLE_VALUE;
        }
    };
    if links > 1 {
        teb::set_last_error(50); // ERROR_NOT_SUPPORTED
        return INVALID_HANDLE_VALUE;
    }
    let win = super::paths::to_windows(&path.canonicalize().unwrap_or(path));
    if put_link_name(win.get(2..).unwrap_or(&win), len, out) == FALSE {
        return INVALID_HANDLE_VALUE;
    }
    let h = handles::insert(Object::Find);
    FINDS.lock().unwrap().get_or_insert_with(HashMap::new).insert(h, (Vec::new(), 0));
    h
}
/// Mehr als einen Namen gibt FindFirstFileNameW nie her
extern "win64" fn FindNextFileNameW(h: usize, _len: *mut u32, _out: *mut u16) -> Bool {
    let known = FINDS.lock().unwrap().as_ref().is_some_and(|m| m.contains_key(&h));
    teb::set_last_error(if known { 38 } else { ERROR_INVALID_HANDLE }); // ERROR_HANDLE_EOF
    FALSE
}

/// GetFinalPathNameByHandle: Pfad zu einem Datei-Handle (über /proc/self/fd). VOLUME_NAME_DOS (0)
/// liefert „\\?\\C:\\…“, VOLUME_NAME_NONE (4) den Pfad ohne Laufwerk; VOLUME_NAME_NT (2)
/// den Gerätenamen; Namen mit GUID fehlen.
fn final_path(h: usize, flags: u32) -> Result<String, u32> {
    let fd = fd_of(h).ok_or(ERROR_INVALID_HANDLE)?;
    let p = std::fs::read_link(format!("/proc/self/fd/{fd}")).map_err(|_| ERROR_INVALID_HANDLE)?;
    let win = super::paths::to_windows(&p);
    match flags & 0x7 {
        0 => Ok(format!("\\\\?\\{win}")),
        // dieselbe Zählung wie QueryDosDevice: A: ist das erste Laufwerk
        2 if win.as_bytes().get(1) == Some(&b':') && win.as_bytes()[0].is_ascii_alphabetic() => {
            let volume = win.as_bytes()[0].to_ascii_uppercase() - b'A' + 1;
            Ok(format!("\\Device\\HarddiskVolume{volume}{}", &win[2..]))
        }
        4 => Ok(win.get(2..).unwrap_or("").to_string()),
        v => {
            eprintln!("nocta-pe: GetFinalPathNameByHandle mit VOLUME_NAME {v} wird nicht unterstützt");
            Err(87)
        }
    }
}
/// Pfad mit Gerätenamen (NtQueryObject)
pub(super) fn nt_path(h: usize) -> Option<String> {
    const VOLUME_NAME_NT: u32 = 2;
    final_path(h, VOLUME_NAME_NT).ok()
}
unsafe extern "win64" fn GetFinalPathNameByHandleW(h: usize, buf: *mut u16, size: u32, flags: u32) -> u32 {
    match final_path(h, flags) {
        Ok(s) => {
            let w: Vec<u16> = s.encode_utf16().collect();
            if buf.is_null() || w.len() + 1 > size as usize {
                return w.len() as u32 + 1;
            }
            std::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
            *buf.add(w.len()) = 0;
            w.len() as u32
        }
        Err(e) => {
            teb::set_last_error(e);
            0
        }
    }
}
unsafe extern "win64" fn GetFinalPathNameByHandleA(h: usize, buf: *mut u8, size: u32, flags: u32) -> u32 {
    match final_path(h, flags) {
        Ok(s) => {
            if buf.is_null() || s.len() + 1 > size as usize {
                return s.len() as u32 + 1;
            }
            std::ptr::copy_nonoverlapping(s.as_ptr(), buf, s.len());
            *buf.add(s.len()) = 0;
            s.len() as u32
        }
        Err(e) => {
            teb::set_last_error(e);
            0
        }
    }
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        GetFinalPathNameByHandleW,
        GetFinalPathNameByHandleA,
        CreateFileA,
        CreateFileW,
        GetFileSize,
        GetFileSizeEx,
        GetFileType,
        SetFilePointer,
        SetFilePointerEx,
        SetEndOfFile,
        FlushFileBuffers,
        DeleteFileA,
        DeleteFileW,
        CreateDirectoryA,
        CreateDirectoryW,
        RemoveDirectoryA,
        RemoveDirectoryW,
        MoveFileA,
        MoveFileW,
        GetFileAttributesA,
        GetFileAttributesW,
        GetCompressedFileSizeW,
        GetCompressedFileSizeA,
        GetCurrentDirectoryA,
        GetCurrentDirectoryW,
        SetCurrentDirectoryA,
        SetCurrentDirectoryW,
        GetEnvironmentVariableA,
        GetEnvironmentVariableW,
        GetEnvironmentStringsW,
        GetEnvironmentStringsA,
        GetEnvironmentStrings,
        FreeEnvironmentStringsW,
        FreeEnvironmentStringsA,
        SetEnvironmentVariableA,
        SetEnvironmentVariableW,
        GetModuleFileNameA,
        GetModuleFileNameW,
        FindFirstFileA,
        FindFirstFileW,
        FindNextFileA,
        FindNextFileW,
        FindClose,
        FindFirstFileNameW,
        FindNextFileNameW,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_data_layout_matches_windows() {
        // WIN32_FIND_DATAA: 320 Bytes, WIN32_FIND_DATAW: 592 Bytes (x64, ohne Mac-Felder)
        assert_eq!(std::mem::size_of::<FindDataA>(), 320);
        assert_eq!(std::mem::size_of::<FindDataW>(), 592);
    }
}
