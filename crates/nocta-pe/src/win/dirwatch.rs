#![allow(non_snake_case)]
//! kernel32: Ordner beobachten (FindFirstChangeNotification) über inotify, und
//! user32: Geräte-Benachrichtigungen (RegisterDeviceNotification).
//!
//! Quellen: Microsoft-Dokumentation „FindFirstChangeNotificationW“, „FindNextChangeNotification“,
//! „FindCloseChangeNotification“ (Filter FILE_NOTIFY_CHANGE_*), „RegisterDeviceNotificationW“,
//! „UnregisterDeviceNotification“.
//!
//! Das Handle ist ein Ereignis mit manueller Rückstellung: Ein Lesethread je Beobachtung setzt
//! es, sobald inotify eine passende Änderung meldet; FindNextChangeNotification stellt es
//! zurück. Mit bWatchSubtree werden Unterordner mitbeobachtet (bis 4096, neu angelegte Ordner
//! werden nachgetragen). Geräte-Benachrichtigungen (WM_DEVICECHANGE) werden angenommen, aber nie
//! ausgelöst – es gibt keine Geräteereignisse (KI-PE-046).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

type Bool = i32;
const INVALID_HANDLE_VALUE: usize = usize::MAX;
const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_PATH_NOT_FOUND: u32 = 3;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INVALID_PARAMETER: u32 = 87;

const FILE_NOTIFY_CHANGE_FILE_NAME: u32 = 0x1;
const FILE_NOTIFY_CHANGE_DIR_NAME: u32 = 0x2;
const FILE_NOTIFY_CHANGE_ATTRIBUTES: u32 = 0x4;
const FILE_NOTIFY_CHANGE_SIZE: u32 = 0x8;
const FILE_NOTIFY_CHANGE_LAST_WRITE: u32 = 0x10;
const FILE_NOTIFY_CHANGE_LAST_ACCESS: u32 = 0x20;
const FILE_NOTIFY_CHANGE_CREATION: u32 = 0x40;
const FILE_NOTIFY_CHANGE_SECURITY: u32 = 0x100;
const FILE_NOTIFY_ALL: u32 = 0x17F;

const MAX_DIRS: usize = 4096;

/// Ereignis-Handle → Stopp-Signal des Lesethreads
static WATCHES: Mutex<Option<HashMap<usize, Arc<AtomicBool>>>> = Mutex::new(None);

fn set_error(e: u32) {
    crate::teb::set_last_error(e);
}

/// FILE_NOTIFY_CHANGE_* → inotify-Maske
fn inotify_mask(filter: u32) -> u32 {
    let mut m = 0;
    if filter & (FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_CREATION) != 0 {
        m |= libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVED_FROM | libc::IN_MOVED_TO;
    }
    if filter & (FILE_NOTIFY_CHANGE_ATTRIBUTES | FILE_NOTIFY_CHANGE_SECURITY) != 0 {
        m |= libc::IN_ATTRIB;
    }
    if filter & (FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE) != 0 {
        m |= libc::IN_MODIFY | libc::IN_CLOSE_WRITE;
    }
    if filter & FILE_NOTIFY_CHANGE_LAST_ACCESS != 0 {
        m |= libc::IN_ACCESS;
    }
    m
}

/// Passt das Ereignis zum Filter? (Datei- und Ordnernamen werden getrennt gefiltert)
fn matches(filter: u32, mask: u32) -> bool {
    let naming = libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVED_FROM | libc::IN_MOVED_TO;
    if mask & naming != 0 {
        let dir = mask & libc::IN_ISDIR != 0;
        let want = if dir { FILE_NOTIFY_CHANGE_DIR_NAME } else { FILE_NOTIFY_CHANGE_FILE_NAME };
        if filter & (want | FILE_NOTIFY_CHANGE_CREATION) != 0 {
            return true;
        }
    }
    mask & !naming & inotify_mask(filter) != 0
}

fn add_tree(fd: i32, dir: &std::path::Path, mask: u32, recursive: bool, budget: &mut usize, wds: &mut HashMap<i32, std::path::PathBuf>) {
    if *budget == 0 {
        return;
    }
    let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_encoded_bytes()) else { return };
    // SAFETY: gültiger Pfad, eigener Deskriptor
    let wd = unsafe { libc::inotify_add_watch(fd, c.as_ptr(), mask | libc::IN_CREATE | libc::IN_MOVED_TO) };
    if wd < 0 {
        return;
    }
    *budget -= 1;
    wds.insert(wd, dir.to_path_buf());
    if !recursive {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            add_tree(fd, &e.path(), mask, true, budget, wds);
        }
    }
}

fn reader(
    fd: i32,
    ev: usize,
    filter: u32,
    mask: u32,
    recursive: bool,
    stop: Arc<AtomicBool>,
    mut wds: HashMap<i32, std::path::PathBuf>,
    mut budget: usize,
) {
    let mut buf = vec![0u8; 16 * 1024];
    while !stop.load(Ordering::Relaxed) {
        let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        // SAFETY: eine pollfd-Struktur
        let n = unsafe { libc::poll(&mut p, 1, 250) };
        if n <= 0 {
            continue;
        }
        // SAFETY: eigener Puffer
        let len = unsafe { libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
        if len <= 0 {
            continue;
        }
        let mut off = 0usize;
        let mut hit = false;
        let hdr = std::mem::size_of::<libc::inotify_event>();
        while off + hdr <= len as usize {
            // SAFETY: inotify liefert vollständige Einträge; ungeausgerichtet gelesen
            let e: libc::inotify_event = unsafe { std::ptr::read_unaligned(buf.as_ptr().add(off) as *const libc::inotify_event) };
            let name = &buf[off + hdr..off + hdr + e.len as usize];
            let name = &name[..name.iter().position(|&b| b == 0).unwrap_or(name.len())];
            if recursive && e.mask & libc::IN_ISDIR != 0 && e.mask & (libc::IN_CREATE | libc::IN_MOVED_TO) != 0 {
                if let Some(parent) = wds.get(&e.wd).cloned() {
                    let child = parent.join(std::ffi::OsStr::from_encoded_bytes_checked(name));
                    add_tree(fd, &child, mask, true, &mut budget, &mut wds);
                }
            }
            if matches(filter, e.mask) {
                hit = true;
            }
            off += hdr + e.len as usize;
        }
        if hit {
            super::sync::set_event(ev, true);
        }
    }
    // SAFETY: eigener Deskriptor, nur hier geschlossen
    unsafe { libc::close(fd) };
}

trait FromBytes {
    fn from_encoded_bytes_checked(b: &[u8]) -> &std::ffi::OsStr;
}
impl FromBytes for std::ffi::OsStr {
    fn from_encoded_bytes_checked(b: &[u8]) -> &std::ffi::OsStr {
        use std::os::unix::ffi::OsStrExt;
        std::ffi::OsStr::from_bytes(b)
    }
}

fn first(path: String, subtree: Bool, filter: u32) -> usize {
    if filter & FILE_NOTIFY_ALL == 0 || filter & !FILE_NOTIFY_ALL != 0 {
        set_error(ERROR_INVALID_PARAMETER);
        return INVALID_HANDLE_VALUE;
    }
    let Some(up) = super::fs::unix(&path) else {
        set_error(ERROR_PATH_NOT_FOUND);
        return INVALID_HANDLE_VALUE;
    };
    if !up.is_dir() {
        set_error(if up.exists() { ERROR_INVALID_PARAMETER } else { ERROR_FILE_NOT_FOUND });
        return INVALID_HANDLE_VALUE;
    }
    // SAFETY: neuer inotify-Deskriptor, gehört dem Lesethread
    let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
    if fd < 0 {
        set_error(ERROR_INVALID_PARAMETER);
        return INVALID_HANDLE_VALUE;
    }
    let mask = inotify_mask(filter);
    let recursive = subtree != 0;
    let mut wds = HashMap::new();
    let mut budget = MAX_DIRS;
    add_tree(fd, &up, mask, recursive, &mut budget, &mut wds);
    if wds.is_empty() {
        // SAFETY: eigener Deskriptor
        unsafe { libc::close(fd) };
        set_error(ERROR_PATH_NOT_FOUND);
        return INVALID_HANDLE_VALUE;
    }
    let ev = super::sync::create_event(true, false);
    let stop = Arc::new(AtomicBool::new(false));
    WATCHES.lock().unwrap().get_or_insert_with(HashMap::new).insert(ev, stop.clone());
    let spawned =
        std::thread::Builder::new().name("nocta-dirwatch".into()).spawn(move || reader(fd, ev, filter, mask, recursive, stop, wds, budget));
    if spawned.is_err() {
        // SAFETY: Thread nicht gestartet, Deskriptor gehört noch uns
        unsafe { libc::close(fd) };
    }
    ev
}

unsafe extern "win64" fn FindFirstChangeNotificationW(path: *const u16, subtree: Bool, filter: u32) -> usize {
    if path.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return INVALID_HANDLE_VALUE;
    }
    let s = String::from_utf16_lossy(std::slice::from_raw_parts(path, super::wstr_len(path)));
    first(s, subtree, filter)
}
unsafe extern "win64" fn FindFirstChangeNotificationA(path: *const u8, subtree: Bool, filter: u32) -> usize {
    if path.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return INVALID_HANDLE_VALUE;
    }
    let s = String::from_utf8_lossy(super::cstr_bytes(path)).into_owned();
    first(s, subtree, filter)
}
extern "win64" fn FindNextChangeNotification(h: usize) -> Bool {
    let known = WATCHES.lock().unwrap().as_ref().is_some_and(|m| m.contains_key(&h));
    if !known {
        set_error(ERROR_INVALID_HANDLE);
        return 0;
    }
    // Nächste Änderung abwarten: zurückstellen, der Lesethread setzt es wieder
    super::sync::set_event(h, false)
}
extern "win64" fn FindCloseChangeNotification(h: usize) -> Bool {
    let stop = WATCHES.lock().unwrap().as_mut().and_then(|m| m.remove(&h));
    let Some(stop) = stop else {
        set_error(ERROR_INVALID_HANDLE);
        return 0;
    };
    stop.store(true, Ordering::Relaxed);
    super::kernel32::CloseHandle(h)
}

// ---- Geräte-Benachrichtigungen -------------------------------------------------------------

static NEXT_DEV: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x5D00_0000);

/// Angenommen, aber ohne Geräteereignisse (keine WM_DEVICECHANGE-Meldungen, KI-PE-046)
extern "win64" fn RegisterDeviceNotificationW(recipient: usize, filter: usize, _flags: u32) -> usize {
    if recipient == 0 || filter == 0 {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    NEXT_DEV.fetch_add(4, Ordering::Relaxed)
}
extern "win64" fn RegisterDeviceNotificationA(recipient: usize, filter: usize, flags: u32) -> usize {
    RegisterDeviceNotificationW(recipient, filter, flags)
}
extern "win64" fn UnregisterDeviceNotification(h: usize) -> Bool {
    (h != 0) as Bool
}

pub fn kernel32_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![FindFirstChangeNotificationW, FindFirstChangeNotificationA, FindNextChangeNotification, FindCloseChangeNotification]
}
pub fn user32_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![RegisterDeviceNotificationW, RegisterDeviceNotificationA, UnregisterDeviceNotification]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_auf_inotify() {
        assert!(matches(FILE_NOTIFY_CHANGE_FILE_NAME, libc::IN_CREATE));
        assert!(!matches(FILE_NOTIFY_CHANGE_FILE_NAME, libc::IN_CREATE | libc::IN_ISDIR));
        assert!(matches(FILE_NOTIFY_CHANGE_DIR_NAME, libc::IN_DELETE | libc::IN_ISDIR));
        assert!(matches(FILE_NOTIFY_CHANGE_LAST_WRITE, libc::IN_CLOSE_WRITE));
        assert!(!matches(FILE_NOTIFY_CHANGE_DIR_NAME, libc::IN_MODIFY));
    }
}
