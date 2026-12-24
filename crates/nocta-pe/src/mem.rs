//! Virtueller Speicher: Abbildung von Windows-Seitenschutz auf Linux (`mmap`/`mprotect`)
//! und Buchführung, damit `VirtualQuery`/`VirtualProtect` echte Werte liefern.

use std::collections::BTreeMap;
use std::sync::Mutex;

pub const PAGE_SIZE: usize = 4096;
/// Raster, in dem Windows Adressen vergibt
pub const GRANULARITY: usize = 0x10000;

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
struct Info {
    allocation_base: usize,
    allocation_protect: u32,
    protect: u32,
    mem_type: u32,
    /// Belegt (MEM_COMMIT) oder nur reserviert (MEM_RESERVE)
    committed: bool,
}

/// Buchführung aller von uns verwalteten Bereiche: Anfang → (Ende, Eigenschaften). Bereiche
/// überschneiden sich nie. Bereiche statt einzelner Seiten, weil Programme wie Node viele
/// Gigabyte am Stück reservieren.
static RANGES: Mutex<BTreeMap<usize, (usize, Info)>> = Mutex::new(BTreeMap::new());

type Ranges = BTreeMap<usize, (usize, Info)>;

/// Bereich, in dem `addr` liegt
fn find(r: &Ranges, addr: usize) -> Option<(usize, usize, Info)> {
    r.range(..=addr).next_back().filter(|(_, v)| addr < v.0).map(|(&s, &(e, i))| (s, e, i))
}

/// Sorgt dafür, dass an `at` eine Bereichsgrenze liegt
fn split(r: &mut Ranges, at: usize) {
    if let Some((s, e, i)) = find(r, at).filter(|f| f.0 < at) {
        r.insert(s, (at, i));
        r.insert(at, (e, i));
    }
}

/// Schneidet `start..end` heraus und liefert die Anfänge aller Bereiche darin
fn carve(r: &mut Ranges, start: usize, end: usize) -> Vec<usize> {
    split(r, start);
    split(r, end);
    r.range(start..end).map(|(&s, _)| s).collect()
}

/// Verschmilzt gleiche Nachbarn rund um `start..end`
fn merge(r: &mut Ranges, start: usize, end: usize) {
    let mut at = r.range(..start).next_back().map_or(start, |(&s, _)| s);
    while at <= end {
        let Some(&(e, i)) = r.get(&at) else {
            match r.range(at..=end).next() {
                Some((&s, _)) => at = s,
                None => return,
            }
            continue;
        };
        match r.get(&e).copied() {
            Some((e2, i2)) if i2 == i => {
                r.remove(&e);
                r.insert(at, (e2, i));
            }
            _ => at = e,
        }
    }
}

pub fn align_up(v: usize, a: usize) -> usize {
    (v + a - 1) & !(a - 1)
}
pub fn align_down(v: usize, a: usize) -> usize {
    v & !(a - 1)
}

/// Registriert einen belegten Bereich (z. B. ein geladenes Image) in der Buchführung.
pub fn track(base: usize, len: usize, protect: u32, mem_type: u32, allocation_base: usize) {
    insert(base, len, Info { allocation_base, allocation_protect: protect, protect, mem_type, committed: true });
}

/// Registriert einen nur reservierten Bereich.
pub fn track_reserved(base: usize, len: usize, protect: u32) {
    insert(base, len, Info { allocation_base: base, allocation_protect: protect, protect: 0, mem_type: MEM_PRIVATE, committed: false });
}

fn insert(base: usize, len: usize, info: Info) {
    let (start, end) = (align_down(base, PAGE_SIZE), align_up(base + len, PAGE_SIZE));
    if start >= end {
        return;
    }
    let mut r = RANGES.lock().unwrap();
    for s in carve(&mut r, start, end) {
        r.remove(&s);
    }
    r.insert(start, (end, info));
    // Nicht verschmelzen: Nachbarn mit gleicher Basis findet `query` selbst
}

/// Windows-Fehler für Zugriffe auf Speicher, der nicht (passend) reserviert oder belegt ist
const ERROR_INVALID_ADDRESS: i32 = libc::EFAULT;

fn mprotect(start: usize, end: usize, prot: i32) -> Result<(), i32> {
    // SAFETY: ändert nur Schutzrechte; die Aufrufer prüfen, wem der Bereich gehört
    if unsafe { libc::mprotect(start as *mut _, end - start, prot) } != 0 {
        return Err(std::io::Error::last_os_error().raw_os_error().unwrap_or(libc::EINVAL));
    }
    Ok(())
}

/// Ändert den Schutz eines belegten Bereichs. Gibt den alten Schutz der ersten Seite zurück.
pub fn protect(addr: usize, len: usize, new: u32) -> Result<u32, i32> {
    let prot = win_to_prot(new).ok_or(libc::EINVAL)?;
    let start = align_down(addr, PAGE_SIZE);
    let end = align_up(addr + len.max(1), PAGE_SIZE);
    let mut r = RANGES.lock().unwrap();
    let old = match find(&r, start) {
        Some((_, _, i)) => i.protect,
        None => query_os(start).protect,
    };
    if find(&r, start).is_some_and(|(_, _, i)| !i.committed) || r.range(start..end).any(|(_, v)| !v.1.committed) {
        return Err(ERROR_INVALID_ADDRESS);
    }
    mprotect(start, end, prot)?;
    // Fremde Seiten (Stack, Heap) bleiben außen vor; ihren Schutz liefert query_os
    for s in carve(&mut r, start, end) {
        if let Some(v) = r.get_mut(&s) {
            v.1.protect = new;
        }
    }
    merge(&mut r, start, end);
    Ok(old)
}

/// Prüft, dass `start..end` lückenlos zu einer einzigen eigenen Allokation gehört.
fn one_allocation(r: &Ranges, start: usize, end: usize) -> bool {
    let mut at = start;
    let mut base = None;
    while at < end {
        match find(r, at) {
            Some((_, e, i)) if *base.get_or_insert(i.allocation_base) == i.allocation_base => at = e,
            _ => return false,
        }
    }
    true
}

/// Belegt Seiten in einem reservierten Bereich (`MEM_COMMIT`).
pub fn commit(addr: usize, len: usize, new: u32) -> Result<(), i32> {
    let prot = win_to_prot(new).ok_or(libc::EINVAL)?;
    let (start, end) = (align_down(addr, PAGE_SIZE), align_up(addr + len.max(1), PAGE_SIZE));
    let mut r = RANGES.lock().unwrap();
    if !one_allocation(&r, start, end) {
        return Err(ERROR_INVALID_ADDRESS);
    }
    mprotect(start, end, prot)?;
    for s in carve(&mut r, start, end) {
        if let Some(v) = r.get_mut(&s) {
            (v.1.protect, v.1.committed) = (new, true);
        }
    }
    merge(&mut r, start, end);
    Ok(())
}

/// Gibt Seiten zurück, die Adressen bleiben reserviert (`MEM_DECOMMIT`). `len` 0 = ganze Allokation.
pub fn decommit(addr: usize, len: usize) -> Result<(), i32> {
    let len = if len == 0 { tracked_extent(addr) } else { len };
    let (start, end) = (align_down(addr, PAGE_SIZE), align_up(addr + len, PAGE_SIZE));
    let mut r = RANGES.lock().unwrap();
    if start >= end || !one_allocation(&r, start, end) {
        return Err(ERROR_INVALID_ADDRESS);
    }
    // SAFETY: der Bereich gehört vollständig zu einer eigenen Allokation. Neu abbilden statt
    // MADV_DONTNEED, damit der Kernel den Speicher auch nicht mehr als zugesagt mitzählt.
    let p = unsafe {
        libc::mmap(start as *mut _, end - start, libc::PROT_NONE, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_FIXED, -1, 0)
    };
    if p == libc::MAP_FAILED {
        return Err(std::io::Error::last_os_error().raw_os_error().unwrap_or(libc::EINVAL));
    }
    for s in carve(&mut r, start, end) {
        if let Some(v) = r.get_mut(&s) {
            (v.1.protect, v.1.committed) = (0, false);
        }
    }
    merge(&mut r, start, end);
    Ok(())
}

/// Bildet `len` Bytes an einer Adresse ab, die wie unter Windows auf 64 KiB ausgerichtet ist.
/// Speicherverwalter (V8, mimalloc) verlassen sich darauf.
pub fn map_aligned(len: usize, prot: i32) -> Option<usize> {
    let flags = libc::MAP_PRIVATE | libc::MAP_ANONYMOUS;
    let total = len.checked_add(GRANULARITY)?;
    // SAFETY: neue Abbildung; danach wird nur ihr eigener Überstand wieder freigegeben
    unsafe {
        let p = libc::mmap(std::ptr::null_mut(), total, prot, flags, -1, 0);
        if p == libc::MAP_FAILED {
            return None;
        }
        let p = p as usize;
        let at = align_up(p, GRANULARITY);
        let end = at + align_up(len, PAGE_SIZE);
        if at > p {
            libc::munmap(p as *mut _, at - p);
        }
        if p + total > end {
            libc::munmap(end as *mut _, p + total - end);
        }
        Some(at)
    }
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
    let r = RANGES.lock().unwrap();
    if let Some((_, mut end, first)) = find(&r, start) {
        while let Some(&(e, _)) = r.get(&end).filter(|v| v.1 == first) {
            end = e;
        }
        return Region {
            base: start,
            allocation_base: first.allocation_base,
            allocation_protect: first.allocation_protect,
            size: end - start,
            state: if first.committed { MEM_COMMIT } else { MEM_RESERVE },
            protect: first.protect,
            mem_type: first.mem_type,
        };
    }
    drop(r);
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

/// Länge der von uns verwalteten Allokation ab `base` (zusammenhängende Seiten mit dieser
/// Allokationsbasis). Nur die eigene Tabelle zählt: Linux fasst benachbarte anonyme
/// Abbildungen in /proc/self/maps zusammen, dort ließe sich das Ende nicht erkennen.
pub fn tracked_extent(base: usize) -> usize {
    let r = RANGES.lock().unwrap();
    let start = align_down(base, PAGE_SIZE);
    let mut end = start;
    while let Some((_, e, _)) = find(&r, end).filter(|f| f.2.allocation_base == base) {
        end = e;
    }
    end - start
}

/// Entfernt einen Bereich aus der Buchführung (nach `munmap`).
pub fn untrack(base: usize, len: usize) {
    let mut r = RANGES.lock().unwrap();
    for s in carve(&mut r, align_down(base, PAGE_SIZE), align_up(base + len, PAGE_SIZE)) {
        r.remove(&s);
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
    fn reserve_commit_decommit() {
        // 64 GiB: nur als Bereich verwaltbar, nicht Seite für Seite
        let len = 64 << 30;
        let base = map_aligned(len, libc::PROT_NONE).unwrap();
        assert_eq!(base % GRANULARITY, 0);
        track_reserved(base, len, PAGE_NOACCESS);
        assert_eq!((query(base).state, query(base).size), (MEM_RESERVE, len));
        assert!(protect(base, 1, PAGE_READWRITE).is_err());
        commit(base + PAGE_SIZE, PAGE_SIZE, PAGE_READWRITE).unwrap();
        // SAFETY: eben belegt
        unsafe { ((base + PAGE_SIZE) as *mut u8).write(7) };
        assert_eq!((query(base).size, query(base + PAGE_SIZE).state), (PAGE_SIZE, MEM_COMMIT));
        decommit(base + PAGE_SIZE, PAGE_SIZE).unwrap();
        assert_eq!((query(base).state, query(base).size), (MEM_RESERVE, len));
        commit(base + PAGE_SIZE, PAGE_SIZE, PAGE_READWRITE).unwrap();
        // SAFETY: wieder belegt, Inhalt muss genullt sein
        assert_eq!(unsafe { ((base + PAGE_SIZE) as *const u8).read() }, 0);
        assert_eq!(tracked_extent(base), len);
        untrack(base, len);
        // SAFETY: eigene Abbildung
        unsafe { libc::munmap(base as *mut _, len) };
        assert!(commit(base, 1, PAGE_READWRITE).is_err());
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
