//! Handle-Tabelle: bildet Windows-HANDLEs auf Linux-Objekte ab.

use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Object {
    /// Dateideskriptor (Konsole, Datei, Pipe). `owned`: beim Schließen auch `close()`.
    Fd { fd: i32, owned: bool },
    /// Verzeichnissuche (FindFirstFile); Daten liegen in `fs.rs`.
    Find,
    /// Synchronisationsobjekt (Thread, Event, Mutex, Semaphore); Zustand in `sync.rs`.
    Sync,
    /// Zugriffstoken (OpenProcessToken); Inhalt in `security.rs`.
    Token,
    /// Dateiabbildung (CreateFileMapping); Zustand in `filemap.rs`.
    Mapping,
    /// Momentaufnahme (CreateToolhelp32Snapshot); Inhalt in `toolhelp.rs`.
    Snapshot,
    /// Completion Port; Warteschlange in `aio.rs`.
    Port,
    /// Job-Objekt; Zustand in `jobs.rs`.
    Job,
}

pub const INVALID_HANDLE_VALUE: usize = usize::MAX;

struct Table {
    next: usize,
    map: HashMap<usize, Object>,
}

static TABLE: Mutex<Option<Table>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Table) -> R) -> R {
    let mut g = TABLE.lock().unwrap();
    let t = g.get_or_insert_with(|| {
        // Standard-Handles für stdin/stdout/stderr anlegen (Windows: Vielfache von 4).
        let mut map = HashMap::new();
        map.insert(0x10, Object::Fd { fd: 0, owned: false });
        map.insert(0x14, Object::Fd { fd: 1, owned: false });
        map.insert(0x18, Object::Fd { fd: 2, owned: false });
        Table { next: 0x20, map }
    });
    f(t)
}

/// Handle für `GetStdHandle(STD_*_HANDLE)`; `n` = 0, 1, 2.
pub fn std_handle(n: usize) -> usize {
    with(|_| 0x10 + n * 4)
}

pub fn insert(o: Object) -> usize {
    with(|t| {
        let h = t.next;
        t.next += 4;
        t.map.insert(h, o);
        h
    })
}

/// Geerbtes Handle unter seinem Wert aus dem Elternprozess eintragen
pub(super) fn insert_at(h: usize, o: Object) {
    with(|t| {
        t.next = t.next.max(h + 4);
        t.map.insert(h, o);
    });
}

/// Vorhandenes Handle auf einen Linux-Deskriptor (für `_get_osfhandle`)
pub fn find_fd(fd: i32) -> Option<usize> {
    with(|t| t.map.iter().filter(|(_, o)| matches!(o, Object::Fd { fd: f, .. } if *f == fd)).map(|(h, _)| *h).min())
}

pub fn get(h: usize) -> Option<Object> {
    with(|t| t.map.get(&h).copied())
}

/// Anzahl offener Handles
pub fn count() -> usize {
    with(|t| t.map.len())
}

/// Entfernt ein Handle. Liefert `false`, wenn es nicht existierte.
pub fn close(h: usize) -> bool {
    match with(|t| t.map.remove(&h)) {
        Some(Object::Fd { fd, owned }) => {
            super::aio::forget(h);
            super::ntfile::forget(h);
            if owned {
                unsafe { libc::close(fd) };
            }
            true
        }
        Some(Object::Find) | Some(Object::Token) => true,
        Some(Object::Mapping) => {
            super::filemap::forget(h);
            true
        }
        Some(Object::Sync) => {
            super::sync::forget(h);
            true
        }
        Some(Object::Snapshot) => {
            super::toolhelp::forget(h);
            true
        }
        Some(Object::Port) => {
            super::aio::forget_port(h);
            true
        }
        Some(Object::Job) => {
            super::jobs::forget(h);
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn std_handles_and_lifecycle() {
        assert_eq!(get(std_handle(1)), Some(Object::Fd { fd: 1, owned: false }));
        let h = insert(Object::Fd { fd: 99, owned: false });
        assert_eq!(h % 4, 0);
        assert!(close(h));
        assert!(!close(h));
        assert_eq!(get(h), None);
    }
}
