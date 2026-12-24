#![allow(non_snake_case)]
//! iphlpapi.dll: Adapterliste nach alter Art, Zähler der Schnittstellen und Verbindungstabelle.
//!
//! Quellen: Microsoft-Dokumentation „GetAdaptersInfo“, „IP_ADAPTER_INFO“, „GetBestInterface“,
//! „GetIfEntry2“, „GetIfTable2“, „MIB_IF_ROW2“, „GetExtendedTcpTable“, „MIB_TCPROW_OWNER_PID“ und
//! „MIB_TCP6ROW_OWNER_PID“. Daten kommen aus getifaddrs, /sys/class/net, /proc/net und /proc/PID/fd.

use super::iphlpapi::{adapters, if_type, luid, sys, Adapter};
use super::{heap, iphlpapi};
use crate::wow;
use std::collections::HashMap;

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_BUFFER_OVERFLOW: u32 = 111;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_NO_DATA: u32 = 232;
const ERROR_NETWORK_UNREACHABLE: u32 = 1231;
const LOOPBACK: u32 = 24;

fn mac(name: &str) -> Vec<u8> {
    let m: Vec<u8> = sys(name, "address").split(':').filter_map(|x| u8::from_str_radix(x, 16).ok()).collect();
    if m.len() <= 8 {
        m
    } else {
        Vec::new()
    }
}
fn hex_v4(s: &str) -> Option<[u8; 4]> {
    // /proc/net schreibt die Adresse als Zahl in der Bytefolge des Rechners
    Some(u32::from_str_radix(s, 16).ok()?.to_ne_bytes())
}
/// Standardgateway je Schnittstelle
fn gateways() -> HashMap<String, [u8; 4]> {
    let text = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
    let row = |l: &str| {
        let f: Vec<&str> = l.split_whitespace().collect();
        (f.get(1) == Some(&"00000000")).then_some(())?;
        Some((f[0].to_string(), hex_v4(f.get(2)?)?))
    };
    text.lines().skip(1).filter_map(row).collect()
}

/// IP_ADAPTER_INFO: verkettete Liste aller Adapter außer Loopback, nur IPv4
fn info(base: usize) -> Vec<u8> {
    let ps = wow::ptr_size();
    let string_size = (ps + 36).next_multiple_of(ps); // IP_ADDR_STRING { Next, Adresse[16], Maske[16], Context }
    let list_at = (ps + 4 + 260 + 132 + 4 + 8 + 12).next_multiple_of(ps) + ps;
    let wins_at = list_at + 3 * string_size;
    // HaveWins, zwei WINS-Listen, zwei time_t (bei 32 Bit 4 Byte)
    let size = wins_at + 4usize.next_multiple_of(ps) + 2 * string_size + 2 * ps;
    let gateways = gateways();
    let mut b: Vec<u8> = Vec::new();
    let ptr = |b: &mut Vec<u8>, at: usize, v: usize| b[at..at + ps].copy_from_slice(&v.to_le_bytes()[..ps]);
    let text = |b: &mut Vec<u8>, at: usize, s: &str, max: usize| {
        let n = s.len().min(max - 1);
        b[at..at + n].copy_from_slice(&s.as_bytes()[..n]);
    };
    let dotted = |a: &[u8]| format!("{}.{}.{}.{}", a[0], a[1], a[2], a[3]);
    let mut prev = None;
    for ad in adapters(2).iter().filter(|a| if_type(a.flags, &a.name) != LOOPBACK) {
        let at = b.len();
        b.resize(at + size, 0);
        if let Some(p) = prev {
            ptr(&mut b, p, base + at);
        }
        prev = Some(at);
        let num = |b: &mut Vec<u8>, off: usize, v: u32| b[at + off..at + off + 4].copy_from_slice(&v.to_le_bytes());
        num(&mut b, ps, ad.index);
        text(&mut b, at + ps + 4, &iphlpapi::guid_text(ad.index), 260);
        text(&mut b, at + ps + 264, &ad.name, 132);
        let m = mac(&ad.name);
        num(&mut b, ps + 396, m.len() as u32);
        b[at + ps + 400..at + ps + 400 + m.len()].copy_from_slice(&m);
        num(&mut b, ps + 408, ad.index);
        num(&mut b, ps + 412, if_type(ad.flags, &ad.name));
        // Weitere Adressen hängen hinter dem Eintrag
        let mut slot = at + list_at;
        for (i, (sa, prefix)) in ad.addrs.iter().enumerate() {
            if i > 0 {
                let new = b.len();
                b.resize(new + string_size, 0);
                ptr(&mut b, slot, base + new);
                slot = new;
            }
            let mask = u32::MAX.checked_shl(32 - *prefix as u32).unwrap_or(0).to_be_bytes();
            text(&mut b, slot + ps, &dotted(&sa[4..8]), 16);
            text(&mut b, slot + ps + 16, &dotted(&mask), 16);
        }
        if ad.addrs.is_empty() {
            text(&mut b, slot + ps, "0.0.0.0", 16);
            text(&mut b, slot + ps + 16, "0.0.0.0", 16);
        }
        let gateway = gateways.get(&ad.name).copied().unwrap_or_default();
        text(&mut b, at + list_at + string_size + ps, &dotted(&gateway), 16);
        text(&mut b, at + list_at + string_size + ps + 16, if gateway == [0; 4] { "0.0.0.0" } else { "255.255.255.255" }, 16);
        let n = b.len().next_multiple_of(8);
        b.resize(n, 0);
    }
    b
}

/// `b` in den Puffer des Programms, sonst die nötige Größe und `short`
unsafe fn give(b: &[u8], out: *mut u8, size: *mut u32, short: u32) -> u32 {
    if size.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    let cap = size.read_unaligned() as usize;
    size.write_unaligned(b.len() as u32);
    if out.is_null() || cap < b.len() {
        return short;
    }
    std::ptr::copy_nonoverlapping(b.as_ptr(), out, b.len());
    0
}
unsafe extern "win64" fn GetAdaptersInfo(out: *mut u8, size: *mut u32) -> u32 {
    let b = info(out as usize);
    if b.is_empty() {
        return ERROR_NO_DATA;
    }
    give(&b, out, size, ERROR_BUFFER_OVERFLOW)
}
/// `dest`: IPv4-Adresse in Netzfolge
unsafe extern "win64" fn GetBestInterface(dest: u32, out: *mut u32) -> u32 {
    if out.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    match iphlpapi::route_source(std::net::Ipv4Addr::from(dest.to_ne_bytes()).into()).and_then(iphlpapi::index_of) {
        Some(i) => {
            out.write_unaligned(i);
            0
        }
        None => ERROR_NETWORK_UNREACHABLE,
    }
}

// ---- Zähler --------------------------------------------------------------------------------------

const ROW2: usize = 1352;

/// MIB_IF_ROW2, bei 32 und 64 Bit gleich aufgebaut
fn row2(ad: &Adapter) -> Vec<u8> {
    let ty = if_type(ad.flags, &ad.name);
    let mut b = vec![0u8; ROW2];
    let mut put = |at: usize, d: &[u8]| b[at..at + d.len()].copy_from_slice(d);
    put(0, &luid(ad.index, ty).to_le_bytes());
    put(8, &ad.index.to_le_bytes());
    put(12, &iphlpapi::guid(ad.index));
    let name: Vec<u8> = ad.name.encode_utf16().take(256).flat_map(u16::to_le_bytes).collect();
    put(28, &name); // Alias
    put(542, &name); // Description
    let m = mac(&ad.name);
    put(1056, &(m.len() as u32).to_le_bytes());
    put(1060, &m);
    put(1092, &m);
    put(1124, &sys(&ad.name, "mtu").parse().unwrap_or(1500u32).to_le_bytes());
    put(1128, &ty.to_le_bytes());
    let up = ad.flags & libc::IFF_RUNNING as u32 != 0;
    let admin = ad.flags & libc::IFF_UP as u32 != 0;
    put(1144, &(if ty == LOOPBACK { 1u32 } else { 2 }).to_le_bytes()); // NET_IF_ACCESS_LOOPBACK, _BROADCAST
    put(1156, &(if up { 1u32 } else { 2 }).to_le_bytes()); // IfOperStatusUp, Down
    put(1160, &(if admin { 1u32 } else { 2 }).to_le_bytes());
    put(1164, &(if up { 1u32 } else { 2 }).to_le_bytes()); // MediaConnectStateConnected, Disconnected
    put(1184, &1u32.to_le_bytes()); // NET_IF_CONNECTION_DEDICATED
    let speed = sys(&ad.name, "speed").parse::<i64>().ok().filter(|s| *s > 0).map_or(0, |s| s as u64 * 1_000_000);
    put(1192, &speed.to_le_bytes());
    put(1200, &speed.to_le_bytes());
    let counters = [
        (1208, "rx_bytes"),
        (1216, "rx_packets"),
        (1232, "rx_dropped"),
        (1240, "rx_errors"),
        (1256, "rx_bytes"),
        (1280, "tx_bytes"),
        (1288, "tx_packets"),
        (1304, "tx_dropped"),
        (1312, "tx_errors"),
        (1320, "tx_bytes"),
    ];
    for (at, name) in counters {
        put(at, &sys(&ad.name, &format!("statistics/{name}")).parse().unwrap_or(0u64).to_le_bytes());
    }
    b
}
/// Gesucht wird nach LUID, sonst nach Index
unsafe extern "win64" fn GetIfEntry2(row: *mut u8) -> u32 {
    if row.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    let l = (row as *const u64).read_unaligned();
    let index = if l != 0 { (l >> 24) as u32 & 0xFF_FFFF } else { (row.add(8) as *const u32).read_unaligned() };
    if index == 0 {
        return ERROR_INVALID_PARAMETER;
    }
    let Some(ad) = adapters(0).into_iter().find(|a| a.index == index) else { return ERROR_FILE_NOT_FOUND };
    std::ptr::copy_nonoverlapping(row2(&ad).as_ptr(), row, ROW2);
    0
}
/// MIB_IF_TABLE2 { Anzahl, Zeilen ab Byte 8 }; freigeben mit FreeMibTable
unsafe extern "win64" fn GetIfTable2(out: *mut u8) -> u32 {
    if out.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    let rows: Vec<Vec<u8>> = adapters(0).iter().map(row2).collect();
    let p = heap::calloc(1, 8 + rows.len() * ROW2);
    (p as *mut u32).write_unaligned(rows.len() as u32);
    for (i, r) in rows.iter().enumerate() {
        std::ptr::copy_nonoverlapping(r.as_ptr(), p.add(8 + i * ROW2), ROW2);
    }
    wow::put_ptr(out, p as usize);
    0
}
unsafe extern "win64" fn FreeMibTable(p: *mut u8) {
    heap::free(p);
}
unsafe extern "win64" fn ConvertInterfaceGuidToLuid(guid: *const [u8; 16], out: *mut u64) -> u32 {
    if guid.is_null() || out.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    let g = guid.read_unaligned();
    match adapters(0).into_iter().find(|a| iphlpapi::guid(a.index) == g) {
        Some(a) => {
            out.write_unaligned(luid(a.index, if_type(a.flags, &a.name)));
            0
        }
        None => ERROR_INVALID_PARAMETER,
    }
}

// ---- Verbindungen --------------------------------------------------------------------------------

struct Connection {
    local: Vec<u8>,
    local_port: u16,
    remote: Vec<u8>,
    remote_port: u16,
    state: u32,
    inode: u64,
}
fn connections(v6: bool) -> Vec<Connection> {
    let text = std::fs::read_to_string(if v6 { "/proc/net/tcp6" } else { "/proc/net/tcp" }).unwrap_or_default();
    let end = |s: &str| {
        let (addr, port) = s.split_once(':')?;
        let words = addr.as_bytes().chunks(8).map(|c| hex_v4(std::str::from_utf8(c).ok()?)).collect::<Option<Vec<_>>>()?;
        Some((words.concat(), u16::from_str_radix(port, 16).ok()?))
    };
    let row = |l: &str| {
        let f: Vec<&str> = l.split_whitespace().collect();
        let ((local, local_port), (remote, remote_port)) = (end(f.get(1)?)?, end(f.get(2)?)?);
        // Linux-Zustand 1…11 → MIB_TCP_STATE
        let state = [5, 3, 4, 6, 7, 11, 1, 8, 10, 2, 9][(usize::from_str_radix(f.get(3)?, 16).ok()?).checked_sub(1)?.min(10)];
        Some(Connection { local, local_port, remote, remote_port, state, inode: f.get(9)?.parse().ok()? })
    };
    text.lines().skip(1).filter_map(row).collect()
}
/// Socket-Inode → PID, soweit die Prozesse dem Benutzer gehören
fn owners() -> HashMap<u64, u32> {
    let mut m = HashMap::new();
    for p in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = p.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        for fd in std::fs::read_dir(p.path().join("fd")).into_iter().flatten().flatten() {
            let link = std::fs::read_link(fd.path()).unwrap_or_default();
            let inode = link.to_str().and_then(|l| l.strip_prefix("socket:[")?.strip_suffix(']')?.parse().ok());
            if let Some(i) = inode {
                m.entry(i).or_insert(pid);
            }
        }
    }
    m
}
/// TCP_TABLE_CLASS: je drei Werte (nur lauschend, nur verbunden, alle) für BASIC, OWNER_PID und
/// OWNER_MODULE. Verbindungen fremder Benutzer haben die PID 0.
unsafe extern "win64" fn GetExtendedTcpTable(out: *mut u8, size: *mut u32, order: i32, family: u32, class: u32, _res: u32) -> u32 {
    let v6 = match family {
        2 => false,
        23 => true,
        _ => return ERROR_INVALID_PARAMETER,
    };
    let with_pid = match class {
        0..=2 if !v6 => false,
        3..=5 => true,
        6..=8 => {
            eprintln!("nocta-pe: GetExtendedTcpTable: Tabellen mit Modulnamen werden nicht unterstützt");
            return ERROR_NOT_SUPPORTED;
        }
        _ => return ERROR_INVALID_PARAMETER,
    };
    let mut list = connections(v6);
    list.retain(|c| match class % 3 {
        0 => c.state == 2,
        1 => c.state != 2,
        _ => true,
    });
    if order != 0 {
        list.sort_by(|a, b| (&a.local, a.local_port, &a.remote, a.remote_port).cmp(&(&b.local, b.local_port, &b.remote, b.remote_port)));
    }
    let owners = if with_pid { owners() } else { HashMap::new() };
    let mut b = (list.len() as u32).to_le_bytes().to_vec();
    for c in &list {
        // Ports stehen in Netzfolge in den unteren 16 Bit
        let port = |p: u16| (p.to_be() as u32).to_le_bytes();
        let zone = [0u8; 4];
        let pid = owners.get(&c.inode).copied().unwrap_or(0).to_le_bytes();
        let state = c.state.to_le_bytes();
        if v6 {
            b.extend([&c.local[..], &zone, &port(c.local_port), &c.remote, &zone, &port(c.remote_port), &state, &pid].concat());
        } else {
            b.extend([&state[..], &c.local, &port(c.local_port), &c.remote, &port(c.remote_port)].concat());
            if with_pid {
                b.extend(pid);
            }
        }
    }
    give(&b, out, size, ERROR_INSUFFICIENT_BUFFER)
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![GetAdaptersInfo, GetBestInterface, GetIfEntry2, GetIfTable2, FreeMibTable, ConvertInterfaceGuidToLuid, GetExtendedTcpTable,]
}
