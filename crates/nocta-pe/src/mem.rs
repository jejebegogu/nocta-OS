//! Virtueller Speicher: Abbildung von Windows-Seitenschutz auf Linux (`mmap`/`mprotect`)
//! und Buchführung, damit `VirtualQuery`/`VirtualProtect` echte Werte liefern.

use std::collections::BTreeMap;
use std::sync::Mutex;

pub const PAGE_SIZE: usize = 4096;

pub const PAGE_NOACCESS: u32 = 0x01;
pub const PAGE_READONLY: u32 = 0x02;
pub const PAGE_READWRITE: u32 = 0x04;
pub const PAGE_WRITECOPY: u32 = 0x08;
pub const PAGE_EXECUTE: u32 = 0x10;
pub const PAGE_EXECUTE_READ: u32 = 0x20;
pub const PAGE_EXECUTE_READWRITE: u32 = 0x40;
pub const PAGE_EXECUTE_WRITECOPY: u32 = 0x80;

pub const MEM_COMMIT: u32 = 0x1000;
pub const MEM_RESERVE: u32 = 0x2000;
pub const MEM_FREE: u32 = 0x10000;
pub const MEM_PRIVATE: u32 = 0x20000;
pub const MEM_IMAGE: u32 = 0x1000000;

/// Windows-Schutzflags → `PROT_*`.
pub fn win_to_prot(p: u32) -> Option<i32> {
    use libc::{PROT_EXEC, PROT_NONE, PROT_READ, PROT_WRITE};
    Some(match p & 0xff {
        PAGE_NOACCESS => PROT_NONE,
        PAGE_READONLY => PROT_READ,
        PAGE_READWRITE | PAGE_WRITECOPY => PROT_READ | PROT_WRITE,
        PAGE_EXECUTE => PROT_EXEC,
        PAGE_EXECUTE_READ => PROT_READ | PROT_EXEC,
        PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY => PROT_READ | PROT_WRITE | PROT_EXEC,
        _ => return None,
    })
}

/// PE-Sektionsflags → Windows-Schutzflags.
pub fn section_to_win(ch: u32) -> u32 {
    use crate::pe::{SCN_MEM_EXECUTE as X, SCN_MEM_READ as R, SCN_MEM_WRITE as W};
    match (ch & X != 0, ch & R != 0, ch & W != 0) {
        (true, _, true) => PAGE_EXECUTE_READWRITE,
        (true, true, false) => PAGE_EXECUTE_READ,
        (true, false, false) => PAGE_EXECUTE,
        (false, _, true) => PAGE_READWRITE,
        (false, true, false) => PAGE_READONLY,
        (false, false, false) => PAGE_NOACCESS,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageInfo {
    pub allocation_base: usize,
    pub allocation_protect: u32,
    pub protect: u32,
    pub mem_type: u32,
}

/// Seitenweise Buchführung aller von uns verwalteten Speicherbereiche.
static PAGES: Mutex<BTreeMap<usize, PageInfo>> = Mutex::new(BTreeMap::new());

pub fn align_up(v: usize, a: usize) -> usize {
    (v + a - 1) & !(a - 1)
}
pub fn align_down(v: usize, a: usize) -> usize {
    v & !(a - 1)
}

/// Registriert einen Bereich (z. B. ein geladenes Image) in der Buchführung.
pub fn track(base: usize, len: usize, protect: u32, mem_type: u32, allocation_base: usize) {
    let mut pages = PAGES.lock().unwrap();
    let mut p = align_down(base, PAGE_SIZE);
    while p < base + len {
        pages.insert(p, PageInfo { allocation_base, allocation_protect: protect, protect, mem_type });
        p += PAGE_SIZE;
    }
}

/// Ändert den Schutz eines Bereichs. Gibt den alten Schutz der ersten Seite zurück.
pub fn protect(addr: usize, len: usize, new: u32) -> Result<u32, i32> {
    let prot = win_to_prot(new).ok_or(libc::EINVAL)?;
    let start = align_down(addr, PAGE_SIZE);
    let end = align_up(addr + len.max(1), PAGE_SIZE);
    let rc = unsafe { libc::mprotect(start as *mut _, end - start, prot) };
    if rc != 0 {
        return Err(std::io::Error::last_os_error().raw_os_error().unwrap_or(libc::EINVAL));
    }
    let mut pages = PAGES.lock().unwrap();
    let old = pages.get(&start).map(|i| i.protect).unwrap_or_else(|| query_os(start).protect);
    let mut p = start;
    while p < end {
        let entry =
            pages.entry(p).or_insert(PageInfo { allocation_base: start, allocation_protect: new, protect: new, mem_type: MEM_PRIVATE });
        entry.protect = new;
        p += PAGE_SIZE;
    }
    Ok(old)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub base: usize,
    pub allocation_base: usize,
    pub allocation_protect: u32,
    pub size: usize,
    pub state: u32,
    pub protect: u32,
    pub mem_type: u32,
}

/// Ermittelt die zusammenhängende Region gleicher Eigenschaften ab `addr` (wie `VirtualQuery`).
pub fn query(addr: usize) -> Region {
    let start = align_down(addr, PAGE_SIZE);
    let pages = PAGES.lock().unwrap();
    if let Some(first) = pages.get(&start).copied() {
        let mut end = start + PAGE_SIZE;
        while pages.get(&end) == Some(&first) {
            end += PAGE_SIZE;
        }
        return Region {
            base: start,
            allocation_base: first.allocation_base,
            allocation_protect: first.allocation_protect,
            size: end - start,
            state: MEM_COMMIT,
            protect: first.protect,
            mem_type: first.mem_type,
        };
    }
    drop(pages);
    query_os(start)
}

/// Fragt Bereiche, die nicht von uns stammen (Stack, Heap, Rust-Code), über /proc/self/maps ab.
fn query_os(addr: usize) -> Region {
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap_or_default();
    let mut prev_end = 0usize;
    for line in maps.lines() {
        let mut parts = line.split_whitespace();
        let (Some(range), Some(perms)) = (parts.next(), parts.next()) else {
            continue;
        };
        let Some((a, b)) = range.split_once('-') else {
            continue;
        };
        let (Ok(lo), Ok(hi)) = (usize::from_str_radix(a, 16), usize::from_str_radix(b, 16)) else {
            continue;
        };
        if addr < lo {
            return Region {
                base: addr,
                allocation_base: 0,
                allocation_protect: 0,
                size: lo - addr,
                state: MEM_FREE,
                protect: PAGE_NOACCESS,
                mem_type: 0,
            };
        }
        if addr < hi {
            let p = perms.as_bytes();
            let protect = match (p[0] == b'r', p[1] == b'w', p[2] == b'x') {
                (_, true, true) => PAGE_EXECUTE_READWRITE,
                (true, false, true) => PAGE_EXECUTE_READ,
                (false, false, true) => PAGE_EXECUTE,
                (_, true, false) => PAGE_READWRITE,
                (true, false, false) => PAGE_READONLY,
                _ => PAGE_NOACCESS,
            };
            return Region {
                base: addr,
                allocation_base: lo,
                allocation_protect: protect,
                size: hi - addr,
                state: MEM_COMMIT,
                protect,
                mem_type: MEM_PRIVATE,
            };
        }
        prev_end = hi;
    }
    let _ = prev_end;
    Region { base: addr, allocation_base: 0, allocation_protect: 0, size: PAGE_SIZE, state: MEM_FREE, protect: PAGE_NOACCESS, mem_type: 0 }
}

/// Reserviert anonymen Speicher, bevorzugt an `preferred` (ohne bestehende Abbildungen zu
/// überschreiben). Gibt die tatsächliche Adresse zurück.
pub fn map_anywhere_or_at(preferred: usize, len: usize) -> std::io::Result<usize> {
    unsafe {
        if preferred != 0 {
            let p = libc::mmap(
                preferred as *mut _,
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_FIXED_NOREPLACE,
                -1,
                0,
            );
            if p != libc::MAP_FAILED && p as usize == preferred {
                return Ok(p as usize);
            }
            if p != libc::MAP_FAILED {
                libc::munmap(p, len); // alter Kernel ohne FIXED_NOREPLACE: woanders gelandet
            }
        }
        if crate::wow::active() {
            return crate::wow::low_map(len, libc::PROT_READ | libc::PROT_WRITE)
                .ok_or_else(|| std::io::Error::from_raw_os_error(libc::ENOMEM));
        }
        let p = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0);
        if p == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error());
        }
        Ok(p as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protection_roundtrip_and_query() {
        let len = 3 * PAGE_SIZE;
        let base = map_anywhere_or_at(0, len).unwrap();
        track(base, len, PAGE_READWRITE, MEM_PRIVATE, base);
        let r = query(base + 10);
        assert_eq!((r.base, r.size, r.protect), (base, len, PAGE_READWRITE));
        let old = protect(base + PAGE_SIZE, 1, PAGE_READONLY).unwrap();
        assert_eq!(old, PAGE_READWRITE);
        assert_eq!(query(base).size, PAGE_SIZE);
        let mid = query(base + PAGE_SIZE);
        assert_eq!((mid.protect, mid.size), (PAGE_READONLY, PAGE_SIZE));
        assert_eq!(query(base + 2 * PAGE_SIZE).protect, PAGE_READWRITE);
    }

    #[test]
    fn os_regions_are_reported() {
        let x = 5u64;
        let r = query(&x as *const _ as usize);
        assert_eq!(r.state, MEM_COMMIT);
        assert_eq!(r.protect, PAGE_READWRITE);
    }

    #[test]
    fn section_flags() {
        use crate::pe::*;
        assert_eq!(section_to_win(SCN_MEM_READ | SCN_MEM_EXECUTE), PAGE_EXECUTE_READ);
        assert_eq!(section_to_win(SCN_MEM_READ | SCN_MEM_WRITE), PAGE_READWRITE);
        assert_eq!(section_to_win(SCN_MEM_READ), PAGE_READONLY);
    }
}

/// Entfernt einen Bereich aus der Buchführung (nach `munmap`).
/// Länge der von uns verwalteten Allokation ab `base` (zusammenhängende Seiten mit dieser
/// Allokationsbasis). Nur Seiten aus der eigenen Tabelle zählen: Linux fasst benachbarte anonyme
/// Abbildungen in /proc/self/maps zusammen, dort ließe sich das Ende nicht erkennen.
pub fn tracked_extent(base: usize) -> usize {
    let pages = PAGES.lock().unwrap();
    let mut end = align_down(base, PAGE_SIZE);
    while pages.get(&end).is_some_and(|i| i.allocation_base == base) {
        end += PAGE_SIZE;
    }
    end - align_down(base, PAGE_SIZE)
}

pub fn untrack(base: usize, len: usize) {
    let mut pages = PAGES.lock().unwrap();
    let mut p = align_down(base, PAGE_SIZE);
    while p < base + len {
        pages.remove(&p);
        p += PAGE_SIZE;
    }
}
