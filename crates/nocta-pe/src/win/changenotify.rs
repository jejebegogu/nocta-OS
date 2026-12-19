#![allow(non_snake_case)]
//! shell32: Benachrichtigungen über Dateiänderungen (SHChangeNotifyRegister) über inotify.
//!
//! Quellen: Microsoft-Dokumentation „SHChangeNotifyRegister“ (Ordinalzahl 2),
//! „SHChangeNotifyDeregister“ (Ordinalzahl 4), „SHChangeNotification_Lock“ (644),
//! „SHChangeNotification_Unlock“ (645), „SHChangeNotifyEntry“, Ereignisse SHCNE_*.
//!
//! Für jeden angemeldeten Ordner beobachtet ein inotify-Deskriptor die Änderungen (rekursiv
//! auf Wunsch, bis zu 4096 Unterordner). Ereignisse kommen als Fensternachricht: mit
//! SHCNRF_NewDelivery als Sperr-Handle für SHChangeNotification_Lock, sonst als Zeiger auf zwei
//! PIDLs (gültig bis zu 64 spätere Meldungen). Unter Windows meldet die Shell auch Änderungen
//! anderer Quellen (Laufwerke, Netzwerk, Dateizuordnungen); hier nur das Dateisystem (KI-PE-045).

use crate::wow;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

const SHCNE_RENAMEITEM: u32 = 0x1;
const SHCNE_CREATE: u32 = 0x2;
const SHCNE_DELETE: u32 = 0x4;
const SHCNE_MKDIR: u32 = 0x8;
const SHCNE_RMDIR: u32 = 0x10;
const SHCNE_RENAMEFOLDER: u32 = 0x2_0000;
const SHCNE_UPDATEITEM: u32 = 0x2000;
const SHCNRF_NEWDELIVERY: i32 = 0x8000;

const MAX_DIRS: usize = 4096;

struct Reg {
    hwnd: usize,
    msg: u32,
    events: u32,
    new_delivery: bool,
}

#[derive(Default)]
struct State {
    fd: i32,
    regs: HashMap<u32, Reg>,
    /// inotify-Beobachtung → (Registrierung, Windows-Pfad des Ordners)
    watches: HashMap<i32, (u32, String)>,
    next_id: u32,
    /// Sperr-Handles für SHChangeNotification_Lock: Handle → (PIDL-Feld, Ereignis)
    locks: HashMap<usize, (usize, u32)>,
    next_lock: usize,
    /// alte Meldungen (ohne NewDelivery) – Speicher wird verzögert freigegeben
    old: VecDeque<usize>,
    /// IN_MOVED_FROM, das noch auf sein IN_MOVED_TO wartet: Cookie → Pfad
    moves: HashMap<u32, (String, bool)>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap();
    let s = g.get_or_insert_with(|| {
        // SAFETY: neuer inotify-Deskriptor; ein Lesethread pro Prozess
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
        if fd >= 0 {
            std::thread::Builder::new().name("nocta-shnotify".into()).spawn(move || reader(fd)).ok();
        }
        State { fd, next_id: 1, next_lock: 0x5E00_0000, ..Default::default() }
    });
    f(s)
}

fn add_watch(s: &mut State, id: u32, path: &str, recursive: bool, budget: &mut usize) {
    let Some(up) = super::fs::unix(path) else { return };
    if *budget == 0 || s.fd < 0 {
        return;
    }
    let Ok(c) = std::ffi::CString::new(up.as_os_str().as_encoded_bytes()) else { return };
    let mask = libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVED_FROM | libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE | libc::IN_ATTRIB;
    // SAFETY: gültiger Pfad, eigener Deskriptor
    let wd = unsafe { libc::inotify_add_watch(s.fd, c.as_ptr(), mask) };
    if wd < 0 {
        return;
    }
    *budget -= 1;
    s.watches.insert(wd, (id, path.trim_end_matches('\\').to_string()));
    if recursive {
        if let Ok(rd) = std::fs::read_dir(&up) {
            for e in rd.flatten() {
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    let child = format!("{}\\{}", path.trim_end_matches('\\'), e.file_name().to_string_lossy());
                    add_watch(s, id, &child, true, budget);
                }
            }
        }
    }
}

/// SHChangeNotifyEntry { PCIDLIST_ABSOLUTE pidl; BOOL fRecursive; }
unsafe extern "win64" fn SHChangeNotifyRegister(hwnd: usize, sources: i32, events: i32, msg: u32, n: i32, entries: *const u8) -> u32 {
    if entries.is_null() || n <= 0 {
        return 0;
    }
    let ps = wow::ptr_size();
    let list: Vec<(String, bool)> = (0..n as usize)
        .filter_map(|i| {
            let e = entries.add(i * 2 * ps); // x64: 16 Byte (ausgerichtet), x86: 8
            let pidl = wow::get_ptr(e) as *const u8;
            let rec = (e.add(ps) as *const i32).read_unaligned() != 0;
            super::shell32::pidl_path(pidl).map(|p| (p, rec))
        })
        .collect();
    with(|s| {
        let id = s.next_id;
        s.next_id += 1;
        s.regs.insert(id, Reg { hwnd, msg, events: events as u32, new_delivery: sources & SHCNRF_NEWDELIVERY != 0 });
        let mut budget = MAX_DIRS;
        for (p, rec) in list {
            add_watch(s, id, &p, rec, &mut budget);
        }
        id
    })
}

extern "win64" fn SHChangeNotifyDeregister(id: u32) -> i32 {
    with(|s| {
        if s.regs.remove(&id).is_none() {
            return 0;
        }
        let gone: Vec<i32> = s.watches.iter().filter(|(_, (r, _))| *r == id).map(|(w, _)| *w).collect();
        for w in gone {
            s.watches.remove(&w);
            // SAFETY: eigene Beobachtung
            unsafe { libc::inotify_rm_watch(s.fd, w) };
        }
        1
    })
}

/// Feld aus zwei PIDLs (zweite bei Umbenennen, sonst NULL) im Programmspeicher
fn pidl_pair(a: &str, b: Option<&str>) -> usize {
    let ps = wow::ptr_size();
    // SAFETY: frischer Block für zwei Zeiger
    unsafe {
        let arr = super::heap::malloc(2 * ps);
        if arr.is_null() {
            return 0;
        }
        wow::put_ptr(arr, super::shell32::make_pidl(a) as usize);
        wow::put_ptr(arr.add(ps), b.map_or(0, |b| super::shell32::make_pidl(b) as usize));
        arr as usize
    }
}

fn free_pair(arr: usize) {
    if arr == 0 {
        return;
    }
    let ps = wow::ptr_size();
    // SAFETY: Feld aus pidl_pair
    unsafe {
        for k in 0..2 {
            let p = wow::get_ptr((arr as *const u8).add(k * ps));
            if p != 0 {
                super::heap::free(p as *mut u8);
            }
        }
        super::heap::free(arr as *mut u8);
    }
}

fn deliver(id: u32, ev: u32, a: &str, b: Option<&str>) {
    let target = with(|s| s.regs.get(&id).filter(|r| r.events & ev != 0).map(|r| (r.hwnd, r.msg, r.new_delivery)));
    let Some((hwnd, msg, newd)) = target else { return };
    let arr = pidl_pair(a, b);
    if newd {
        let h = with(|s| {
            s.next_lock += 4;
            s.locks.insert(s.next_lock, (arr, ev));
            s.next_lock
        });
        super::user32::post(hwnd, msg, h, std::process::id() as isize);
    } else {
        with(|s| {
            s.old.push_back(arr);
            while s.old.len() > 64 {
                if let Some(o) = s.old.pop_front() {
                    free_pair(o);
                }
            }
        });
        super::user32::post(hwnd, msg, arr, ev as isize);
    }
}

fn reader(fd: i32) {
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        // SAFETY: Puffer gehört uns
        let n = unsafe { libc::read(fd, buf.as_mut_ptr() as *mut _, buf.len()) };
        if n <= 0 {
            if n < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            return;
        }
        let mut off = 0;
        while off + 16 <= n as usize {
            let wd = i32::from_ne_bytes(buf[off..off + 4].try_into().unwrap());
            let mask = u32::from_ne_bytes(buf[off + 4..off + 8].try_into().unwrap());
            let cookie = u32::from_ne_bytes(buf[off + 8..off + 12].try_into().unwrap());
            let len = u32::from_ne_bytes(buf[off + 12..off + 16].try_into().unwrap()) as usize;
            let name_b = &buf[off + 16..off + 16 + len];
            let name = String::from_utf8_lossy(&name_b[..name_b.iter().position(|&c| c == 0).unwrap_or(len)]).into_owned();
            off += 16 + len;
            let Some((id, dir)) = with(|s| s.watches.get(&wd).cloned()) else { continue };
            let path = format!("{dir}\\{name}");
            let is_dir = mask & libc::IN_ISDIR != 0;
            if mask & libc::IN_CREATE != 0 {
                if is_dir {
                    // neuen Unterordner rekursiver Anmeldungen mitbeobachten
                    with(|s| {
                        let rec = s.watches.values().filter(|(r, _)| *r == id).count() > 1;
                        if rec {
                            let mut budget = MAX_DIRS.saturating_sub(s.watches.len());
                            add_watch(s, id, &path, true, &mut budget);
                        }
                    });
                }
                deliver(id, if is_dir { SHCNE_MKDIR } else { SHCNE_CREATE }, &path, None);
            } else if mask & libc::IN_DELETE != 0 {
                deliver(id, if is_dir { SHCNE_RMDIR } else { SHCNE_DELETE }, &path, None);
            } else if mask & libc::IN_MOVED_FROM != 0 {
                with(|s| s.moves.insert(cookie, (path, is_dir)));
            } else if mask & libc::IN_MOVED_TO != 0 {
                match with(|s| s.moves.remove(&cookie)) {
                    Some((from, d)) => deliver(id, if d { SHCNE_RENAMEFOLDER } else { SHCNE_RENAMEITEM }, &from, Some(&path)),
                    None => deliver(id, if is_dir { SHCNE_MKDIR } else { SHCNE_CREATE }, &path, None),
                }
            } else if mask & (libc::IN_CLOSE_WRITE | libc::IN_ATTRIB) != 0 {
                deliver(id, SHCNE_UPDATEITEM, &path, None);
            }
        }
        // Verschiebungen aus beobachteten Ordnern hinaus: als Löschen melden
        let stale: Vec<(String, bool)> = with(|s| s.moves.drain().map(|(_, v)| v).collect());
        for (p, d) in stale {
            let id = with(|s| s.watches.values().find(|(_, dir)| p.starts_with(dir.as_str())).map(|(r, _)| *r));
            if let Some(id) = id {
                deliver(id, if d { SHCNE_RMDIR } else { SHCNE_DELETE }, &p, None);
            }
        }
    }
}

/// SHChangeNotification_Lock(hChange, dwProcId, PIDLIST_ABSOLUTE **pppidl, LONG *plEvent)
unsafe extern "win64" fn SHChangeNotification_Lock(h: usize, _pid: u32, pidls: *mut usize, event: *mut i32) -> usize {
    let Some((arr, ev)) = with(|s| s.locks.get(&h).copied()) else { return 0 };
    if !pidls.is_null() {
        wow::put_ptr(pidls as *mut u8, arr);
    }
    if !event.is_null() {
        event.write_unaligned(ev as i32);
    }
    h
}

extern "win64" fn SHChangeNotification_Unlock(h: usize) -> i32 {
    match with(|s| s.locks.remove(&h)) {
        Some((arr, _)) => {
            free_pair(arr);
            1
        }
        None => 0,
    }
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![SHChangeNotifyRegister, SHChangeNotifyDeregister, SHChangeNotification_Lock, SHChangeNotification_Unlock]
}
