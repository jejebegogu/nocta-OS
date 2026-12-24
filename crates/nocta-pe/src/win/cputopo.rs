#![allow(non_snake_case)]
//! kernel32: Aufbau des Prozessors (Kerne, Pakete, Caches) aus /sys/devices/system/cpu.
//!
//! Quellen: Microsoft-Dokumentation „GetLogicalProcessorInformation“,
//! „GetLogicalProcessorInformationEx“, „PROCESSOR_RELATIONSHIP“, „CACHE_RELATIONSHIP“.
//! Es gibt eine Prozessorgruppe mit höchstens 64 logischen Prozessoren und einen NUMA-Knoten.

use super::kernel32::{Bool, FALSE, TRUE};
use crate::{teb, wow};

const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

const CORE: u32 = 0;
const NUMA: u32 = 1;
const CACHE: u32 = 2;
const PACKAGE: u32 = 3;
const GROUP: u32 = 4;
const ALL: u32 = 0xFFFF;

#[derive(Clone, PartialEq, Debug)]
struct Item {
    kind: u32,
    mask: u64,
    /// Nur Caches: Stufe, Wege, Zeilengröße, Größe, Art (0 gemeinsam, 1 Befehle, 2 Daten)
    cache: (u8, u8, u16, u32, u32),
}

/// „0-3,8“ → Bitmaske (nur die ersten 64 Prozessoren)
fn mask(list: &str) -> u64 {
    let mut m = 0;
    for part in list.trim().split(',') {
        let mut ends = part.split('-').filter_map(|x| x.parse::<u32>().ok());
        let Some(a) = ends.next() else { continue };
        for i in a..=ends.next().unwrap_or(a).min(63) {
            m |= 1u64.checked_shl(i).unwrap_or(0);
        }
    }
    m
}

fn topology() -> Vec<Item> {
    let read = |p: &str| std::fs::read_to_string(format!("/sys/devices/system/cpu/{p}")).unwrap_or_default();
    let online = match mask(&read("online")) {
        // SAFETY: sysconf ohne Vorbedingungen
        0 => (1u64 << unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) }.clamp(1, 63)) - 1,
        m => m,
    };
    let mut v: Vec<Item> = Vec::new();
    let mut add = |kind, mask: u64, cache| {
        let i = Item { kind, mask: mask & online, cache };
        if i.mask != 0 && !v.contains(&i) {
            v.push(i);
        }
    };
    let none = (0, 0, 0, 0, 0);
    let mut packages: std::collections::BTreeMap<String, u64> = Default::default();
    for n in (0..64).filter(|n| online >> n & 1 != 0) {
        let own = 1u64 << n;
        add(CORE, mask(&read(&format!("cpu{n}/topology/thread_siblings_list"))) | own, none);
        *packages.entry(read(&format!("cpu{n}/topology/physical_package_id"))).or_default() |= own;
        for i in 0..8 {
            let get = |f: &str| read(&format!("cpu{n}/cache/index{i}/{f}")).trim().to_string();
            let Ok(level) = get("level").parse::<u8>() else { break };
            let kind = match get("type").as_str() {
                "Instruction" => 1,
                "Data" => 2,
                _ => 0,
            };
            let size = get("size").trim_end_matches('K').parse::<u32>().unwrap_or(0) * 1024;
            let ways = get("ways_of_associativity").parse::<u32>().unwrap_or(0).min(255) as u8;
            let line = get("coherency_line_size").parse().unwrap_or(64);
            add(CACHE, mask(&get("shared_cpu_list")) | own, (level, ways, line, size, kind));
        }
    }
    for m in packages.values() {
        add(PACKAGE, *m, none);
    }
    add(NUMA, online, none);
    add(GROUP, online, none);
    v
}

unsafe fn give(b: &[u8], out: *mut u8, len: *mut u32) -> Bool {
    if len.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let have = *len as usize;
    *len = b.len() as u32;
    if out.is_null() || have < b.len() {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return FALSE;
    }
    std::ptr::copy_nonoverlapping(b.as_ptr(), out, b.len());
    TRUE
}

/// SYSTEM_LOGICAL_PROCESSOR_INFORMATION: Maske, Art, 16 Bytes je nach Art
unsafe extern "win64" fn GetLogicalProcessorInformation(out: *mut u8, len: *mut u32) -> Bool {
    let ps = wow::ptr_size();
    let mut b = Vec::new();
    for i in topology().iter().filter(|i| i.kind != GROUP) {
        let start = b.len();
        b.extend_from_slice(&i.mask.to_le_bytes()[..ps]);
        b.extend(i.kind.to_le_bytes());
        b.resize(start + 2 * ps, 0);
        match i.kind {
            CORE => b.push((i.mask.count_ones() > 1) as u8),
            CACHE => b.extend(cache_bytes(i)),
            _ => {}
        }
        b.resize(start + 2 * ps + 16, 0);
    }
    give(&b, out, len)
}

fn cache_bytes(i: &Item) -> Vec<u8> {
    let (level, ways, line, size, kind) = i.cache;
    let mut b = vec![level, ways];
    b.extend(line.to_le_bytes());
    b.extend(size.to_le_bytes());
    b.extend(kind.to_le_bytes());
    b
}

fn records(want: u32, ps: usize) -> Vec<u8> {
    let mut b: Vec<u8> = Vec::new();
    for i in topology().iter().filter(|i| want == ALL || i.kind == want) {
        let start = b.len();
        b.extend(i.kind.to_le_bytes());
        b.extend([0; 4]);
        // Reservierte Felder reichen jeweils bis zur Zahl der Gruppen
        match i.kind {
            CORE | PACKAGE => {
                b.push((i.kind == CORE && i.mask.count_ones() > 1) as u8);
                b.resize(start + 30, 0);
                b.extend(1u16.to_le_bytes());
            }
            NUMA => {
                b.resize(start + 30, 0);
                b.extend(1u16.to_le_bytes());
            }
            CACHE => {
                b.extend(cache_bytes(i));
                b.resize(start + 38, 0);
                b.extend(1u16.to_le_bytes());
            }
            _ => {
                b.extend([1, 0, 1, 0]); // höchstens und derzeit eine Gruppe
                b.resize(start + 32, 0);
                let n = i.mask.count_ones() as u8;
                b.extend([n, n]);
                b.resize(start + 72, 0);
            }
        }
        b.extend_from_slice(&i.mask.to_le_bytes()[..ps]);
        if i.kind != GROUP {
            b.extend([0; 8]); // GROUP_AFFINITY: Gruppe 0 und drei reservierte Wörter
        }
        b.resize(b.len().next_multiple_of(ps), 0);
        let size = (b.len() - start) as u32;
        b[start + 4..start + 8].copy_from_slice(&size.to_le_bytes());
    }
    b
}
unsafe extern "win64" fn GetLogicalProcessorInformationEx(relation: u32, out: *mut u8, len: *mut u32) -> Bool {
    if relation > GROUP && relation != ALL {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    give(&records(relation, wow::ptr_size()), out, len)
}

pub fn exports() -> super::ExportTable {
    vec![
        ("GetLogicalProcessorInformation", GetLogicalProcessorInformation as *const () as usize),
        ("GetLogicalProcessorInformationEx", GetLogicalProcessorInformationEx as *const () as usize),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listen_und_saetze() {
        assert_eq!(mask("0-2,5\n"), 0b100111);
        assert_eq!(mask(""), 0);
        for (kind, size) in [(CORE, 48), (NUMA, 48), (PACKAGE, 48), (GROUP, 80)] {
            let b = records(kind, 8);
            assert!(!b.is_empty() && b.len() % size == 0, "{kind}: {}", b.len());
            assert_eq!(b[4] as usize, size);
        }
        assert_eq!(records(CACHE, 8).len() % 56, 0);
    }
}
