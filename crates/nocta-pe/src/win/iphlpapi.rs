#![allow(non_snake_case)]
//! iphlpapi.dll: Netzwerkkarten und Schnittstellennummern.
//!
//! Quellen: Microsoft-Dokumentation „GetAdaptersAddresses“, „IP_ADAPTER_ADDRESSES_LH“,
//! „IP_ADAPTER_UNICAST_ADDRESS_LH“, „if_nametoindex“, „ConvertInterfaceIndexToLuid“, „NET_LUID“.
//! Daten kommen aus getifaddrs, /sys/class/net und /etc/resolv.conf. Meldungen über Änderungen
//! (NotifyIpInterfaceChange) gibt es nicht (KI-PE-038);
//! GetAdaptersAddresses kennt nur den Aufbau für 64-Bit-Programme.

use super::fs::put_w;
use crate::{teb, wow};
use std::ffi::{CStr, CString};

const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_BUFFER_OVERFLOW: u32 = 111;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_NO_DATA: u32 = 232;
const ERROR_FILE_NOT_FOUND: u32 = 2;

const GAA_FLAG_SKIP_UNICAST: u32 = 1;
const GAA_FLAG_SKIP_DNS_SERVER: u32 = 8;

pub(super) struct Adapter {
    pub index: u32,
    pub name: String,
    pub flags: u32,
    /// Windows-sockaddr und Präfixlänge
    pub addrs: Vec<(Vec<u8>, u8)>,
}

pub(super) fn sys(name: &str, what: &str) -> String {
    std::fs::read_to_string(format!("/sys/class/net/{name}/{what}")).unwrap_or_default().trim().to_string()
}

/// sockaddr aus Linux in der Windows-Fassung (AF_INET6 = 23) und Anzahl gesetzter Maskenbits
unsafe fn convert(sa: *const libc::sockaddr) -> Option<Vec<u8>> {
    let (len, family) = match (*sa).sa_family as i32 {
        libc::AF_INET => (16, 2u16),
        libc::AF_INET6 => (28, 23),
        _ => return None,
    };
    let mut v = std::slice::from_raw_parts(sa as *const u8, len).to_vec();
    v[..2].copy_from_slice(&family.to_le_bytes());
    Some(v)
}

pub(super) fn adapters(family: u32) -> Vec<Adapter> {
    let mut list: Vec<Adapter> = Vec::new();
    // SAFETY: getifaddrs liefert eine verkettete Liste, die bis freeifaddrs gültig ist
    unsafe {
        let mut head = std::ptr::null_mut();
        if libc::getifaddrs(&mut head) != 0 {
            return list;
        }
        let mut cur = head;
        while !cur.is_null() {
            let e = &*cur;
            cur = e.ifa_next;
            let name = CStr::from_ptr(e.ifa_name).to_string_lossy().into_owned();
            let i = match list.iter().position(|a| a.name == name) {
                Some(i) => i,
                None => {
                    list.push(Adapter { index: libc::if_nametoindex(e.ifa_name), name, flags: e.ifa_flags, addrs: Vec::new() });
                    list.len() - 1
                }
            };
            if e.ifa_addr.is_null() {
                continue;
            }
            let Some(a) = convert(e.ifa_addr) else { continue };
            // AF_UNSPEC 0 = beide
            if family != 0 && family != u16::from_le_bytes([a[0], a[1]]) as u32 {
                continue;
            }
            let prefix = if e.ifa_netmask.is_null() {
                0
            } else {
                let (at, n) = if a.len() == 16 { (4, 4) } else { (8, 16) };
                let m = std::slice::from_raw_parts((e.ifa_netmask as *const u8).add(at), n);
                m.iter().map(|b| b.count_ones() as u8).sum()
            };
            list[i].addrs.push((a, prefix));
        }
        libc::freeifaddrs(head);
    }
    list
}

/// Nameserver aus /etc/resolv.conf als Windows-sockaddr
fn dns_servers(family: u32) -> Vec<Vec<u8>> {
    let text = std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
    let mut v = Vec::new();
    for l in text.lines() {
        let Some(ip) = l.trim().strip_prefix("nameserver").and_then(|r| r.trim().split('%').next()?.parse::<std::net::IpAddr>().ok())
        else {
            continue;
        };
        let mut s = vec![0u8; if ip.is_ipv4() { 16 } else { 28 }];
        let fam: u16 = if ip.is_ipv4() { 2 } else { 23 };
        if family != 0 && family != fam as u32 {
            continue;
        }
        s[..2].copy_from_slice(&fam.to_le_bytes());
        match ip {
            std::net::IpAddr::V4(a) => s[4..8].copy_from_slice(&a.octets()),
            std::net::IpAddr::V6(a) => s[8..24].copy_from_slice(&a.octets()),
        }
        v.push(s);
    }
    v
}

/// Baut die Liste in einem Puffer auf, der später an `base` liegt
struct Arena {
    base: usize,
    b: Vec<u8>,
}
impl Arena {
    fn alloc(&mut self, n: usize) -> usize {
        let at = self.b.len().next_multiple_of(8);
        self.b.resize(at + n, 0);
        at
    }
    fn bytes(&mut self, d: &[u8]) -> usize {
        let at = self.alloc(d.len());
        self.b[at..at + d.len()].copy_from_slice(d);
        at
    }
    fn wide(&mut self, s: &str) -> usize {
        let v: Vec<u8> = s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        self.bytes(&v)
    }
    fn u32(&mut self, at: usize, v: u32) {
        self.b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, at: usize, v: u64) {
        self.b[at..at + 8].copy_from_slice(&v.to_le_bytes());
    }
    /// Zeiger auf eine Stelle dieses Puffers
    fn link(&mut self, at: usize, target: usize) {
        self.u64(at, (self.base + target) as u64);
    }
}

pub(super) fn luid(index: u32, ty: u32) -> u64 {
    // NET_LUID: 24 Bit reserviert, 24 Bit NetLuidIndex, 16 Bit IfType
    (index as u64) << 24 | (ty as u64) << 48
}
pub(super) fn if_type(flags: u32, name: &str) -> u32 {
    if flags & libc::IFF_LOOPBACK as u32 != 0 {
        24 // IF_TYPE_SOFTWARE_LOOPBACK
    } else if std::path::Path::new(&format!("/sys/class/net/{name}/wireless")).exists() {
        71 // IF_TYPE_IEEE80211
    } else {
        6 // IF_TYPE_ETHERNET_CSMACD
    }
}

/// Unter Windows heißt jeder Adapter nach einer GUID; hier steckt der Index darin
pub(super) fn guid_text(index: u32) -> String {
    format!("{{4E4F4354-4100-4000-8000-{index:012X}}}")
}
pub(super) fn guid(index: u32) -> [u8; 16] {
    let mut g = [0x54, 0x43, 0x4F, 0x4E, 0x00, 0x41, 0x00, 0x40, 0x80, 0, 0, 0, 0, 0, 0, 0];
    g[12..].copy_from_slice(&index.to_be_bytes());
    g
}

/// Eigene Adresse, von der aus der Kernel dieses Ziel erreicht (es geht nichts hinaus)
pub(super) fn route_source(ip: std::net::IpAddr) -> Option<std::net::IpAddr> {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, UdpSocket};
    let any: IpAddr = if ip.is_ipv4() { Ipv4Addr::UNSPECIFIED.into() } else { Ipv6Addr::UNSPECIFIED.into() };
    let s = UdpSocket::bind((any, 0)).ok()?;
    s.connect((ip, 53)).ok()?;
    Some(s.local_addr().ok()?.ip())
}
/// Schnittstelle mit dieser Adresse
pub(super) fn index_of(own: std::net::IpAddr) -> Option<u32> {
    let has = |sa: &[u8]| match own {
        std::net::IpAddr::V4(a) => sa.len() == 16 && sa[4..8] == a.octets(),
        std::net::IpAddr::V6(a) => sa.len() == 28 && sa[8..24] == a.octets(),
    };
    adapters(0).into_iter().find(|a| a.addrs.iter().any(|(sa, _)| has(sa))).map(|a| a.index)
}

fn build(base: usize, family: u32, skip: u32) -> Vec<u8> {
    let mut a = Arena { base, b: Vec::new() };
    let mut prev = None;
    let dns = if skip & GAA_FLAG_SKIP_DNS_SERVER != 0 { Vec::new() } else { dns_servers(family) };
    for ad in adapters(family) {
        let at = a.alloc(448);
        if let Some(p) = prev {
            a.link(p + 8, at);
        }
        prev = Some(at);
        a.u32(at, 448);
        a.u32(at + 4, ad.index);
        let ty = if_type(ad.flags, &ad.name);
        // AdapterName ist unter Windows eine GUID in Textform
        let guid = a.bytes(format!("{}\0", guid_text(ad.index)).as_bytes());
        a.link(at + 16, guid);
        let empty = a.wide("");
        a.link(at + 56, empty);
        let name = a.wide(&ad.name);
        a.link(at + 64, name);
        a.link(at + 72, name);
        let mac: Vec<u8> = sys(&ad.name, "address").split(':').filter_map(|x| u8::from_str_radix(x, 16).ok()).take(8).collect();
        if ty != 24 && mac.len() == 6 {
            a.b[at + 80..at + 86].copy_from_slice(&mac);
            a.u32(at + 88, 6);
        }
        a.u32(at + 92, 0x180); // IP_ADAPTER_IPV4_ENABLED | IP_ADAPTER_IPV6_ENABLED
        a.u32(at + 96, sys(&ad.name, "mtu").parse().unwrap_or(1500));
        a.u32(at + 100, ty);
        // IfOperStatusUp 1, Down 2
        a.u32(at + 104, if ad.flags & libc::IFF_RUNNING as u32 != 0 { 1 } else { 2 });
        a.u32(at + 108, ad.index);
        // ZoneIndices: für die Reichweiten 1 bis 3 (Schnittstelle, Link, Subnetz) die Schnittstelle
        for scope in 1..=3 {
            a.u32(at + 112 + 4 * scope, ad.index);
        }
        let speed = sys(&ad.name, "speed").parse::<i64>().ok().filter(|s| *s > 0).map_or(u64::MAX, |s| s as u64 * 1_000_000);
        a.u64(at + 184, speed);
        a.u64(at + 192, speed);
        a.u64(at + 224, luid(ad.index, ty));
        a.u32(at + 248, 1);
        let mut link = at + 24;
        if skip & GAA_FLAG_SKIP_UNICAST == 0 {
            for (sa, prefix) in &ad.addrs {
                let u = a.alloc(64);
                a.link(link, u);
                link = u + 8;
                a.u32(u, 64);
                let s = a.bytes(sa);
                a.link(u + 16, s);
                a.u32(u + 24, sa.len() as u32);
                a.u32(u + 32, 1); // IpPrefixOriginManual
                a.u32(u + 36, 1);
                a.u32(u + 40, 4); // IpDadStatePreferred
                a.u32(u + 44, u32::MAX);
                a.u32(u + 48, u32::MAX);
                a.u32(u + 52, u32::MAX);
                a.b[u + 56] = *prefix;
            }
        }
        if ty != 24 && !ad.addrs.is_empty() {
            let mut link = at + 48;
            for sa in &dns {
                let d = a.alloc(32);
                a.link(link, d);
                link = d + 8;
                a.u32(d, 32);
                let s = a.bytes(sa);
                a.link(d + 16, s);
                a.u32(d + 24, sa.len() as u32);
            }
        }
    }
    a.b
}

unsafe extern "win64" fn GetAdaptersAddresses(family: u32, flags: u32, _res: usize, out: *mut u8, size: *mut u32) -> u32 {
    if wow::active() {
        eprintln!("nocta-pe: GetAdaptersAddresses gibt es nur für 64-Bit-Programme (KI-PE-038)");
        return ERROR_NOT_SUPPORTED;
    }
    if size.is_null() || !matches!(family, 0 | 2 | 23) {
        return ERROR_INVALID_PARAMETER;
    }
    let b = build(out as usize, family, flags);
    if b.is_empty() {
        return ERROR_NO_DATA;
    }
    let cap = size.read_unaligned() as usize;
    size.write_unaligned(b.len() as u32);
    if out.is_null() || cap < b.len() {
        return ERROR_BUFFER_OVERFLOW;
    }
    std::ptr::copy_nonoverlapping(b.as_ptr(), out, b.len());
    0
}

unsafe extern "win64" fn if_nametoindex(name: *const u8) -> u32 {
    if name.is_null() {
        return 0;
    }
    libc::if_nametoindex(name as *const _)
}
fn index_name(index: u32) -> Option<String> {
    let mut b = [0u8; libc::IF_NAMESIZE];
    // SAFETY: Puffer der vorgeschriebenen Größe
    unsafe {
        let p = libc::if_indextoname(index, b.as_mut_ptr() as *mut _);
        (!p.is_null()).then(|| CStr::from_ptr(p).to_string_lossy().into_owned())
    }
}
/// Puffer laut Doku mindestens NDIS_IF_MAX_STRING_SIZE (256) Zeichen
unsafe extern "win64" fn if_indextoname(index: u32, out: *mut u8) -> usize {
    let Some(n) = index_name(index) else { return 0 };
    let c = CString::new(n).unwrap_or_default();
    std::ptr::copy_nonoverlapping(c.as_ptr() as *const u8, out, c.as_bytes_with_nul().len());
    out as usize
}

unsafe extern "win64" fn ConvertInterfaceIndexToLuid(index: u32, out: *mut u64) -> u32 {
    let Some(ad) = adapters(0).into_iter().find(|a| a.index == index) else { return ERROR_FILE_NOT_FOUND };
    out.write_unaligned(luid(index, if_type(ad.flags, &ad.name)));
    0
}
unsafe extern "win64" fn ConvertInterfaceLuidToIndex(l: *const u64, out: *mut u32) -> u32 {
    let i = (l.read_unaligned() >> 24) as u32 & 0xFF_FFFF;
    if index_name(i).is_none() {
        return ERROR_FILE_NOT_FOUND;
    }
    out.write_unaligned(i);
    0
}
unsafe extern "win64" fn ConvertInterfaceLuidToNameW(l: *const u64, out: *mut u16, n: usize) -> u32 {
    let Some(name) = index_name((l.read_unaligned() >> 24) as u32 & 0xFF_FFFF) else { return ERROR_FILE_NOT_FOUND };
    if put_w(&name, out, n as u32) > name.len() as u32 {
        return ERROR_INSUFFICIENT_BUFFER;
    }
    0
}

/// Route zu einer Adresse: Der Kernel wählt sie, wenn man einen Datagramm-Socket verbindet (dabei
/// geht nichts hinaus). MIB_IPFORWARD_ROW2 (104 Bytes): LUID @0, Index @8, Ziel @12 (Präfixlänge
/// @40), nächster Sprung @44; dazu die beste Quelladresse (SOCKADDR_INET, 28 Bytes).
unsafe extern "win64" fn GetBestRoute2(
    _luid: usize,
    _index: u32,
    _source: usize,
    dest: *const u8,
    _options: u32,
    route: *mut u8,
    best_source: *mut u8,
) -> u32 {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    if dest.is_null() || route.is_null() || best_source.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    let ip: IpAddr = match (dest as *const u16).read_unaligned() {
        2 => Ipv4Addr::from((dest.add(4) as *const [u8; 4]).read_unaligned()).into(),
        23 => Ipv6Addr::from((dest.add(8) as *const [u8; 16]).read_unaligned()).into(),
        _ => return ERROR_INVALID_PARAMETER,
    };
    let any: IpAddr = if ip.is_ipv4() { Ipv4Addr::UNSPECIFIED.into() } else { Ipv6Addr::UNSPECIFIED.into() };
    let Some(own) = route_source(ip) else { return 1231 }; // ERROR_NETWORK_UNREACHABLE
    let sockaddr = |ip: IpAddr| {
        let mut b = [0u8; 28];
        match ip {
            IpAddr::V4(a) => {
                b[0] = 2;
                b[4..8].copy_from_slice(&a.octets());
            }
            IpAddr::V6(a) => {
                b[0] = 23;
                b[8..24].copy_from_slice(&a.octets());
            }
        }
        b
    };
    let source = sockaddr(own);
    std::ptr::copy_nonoverlapping(source.as_ptr(), best_source, 28);
    let index = index_of(own).unwrap_or(0);
    let mut row = [0u8; 104];
    row[8..12].copy_from_slice(&index.to_le_bytes());
    row[12..40].copy_from_slice(&sockaddr(ip));
    row[40] = if ip.is_ipv4() { 32 } else { 128 };
    row[44..72].copy_from_slice(&sockaddr(any));
    std::ptr::copy_nonoverlapping(row.as_ptr(), route, row.len());
    0
}

fn unsupported(what: &str) -> u32 {
    eprintln!("nocta-pe: {what} wird nicht unterstützt (KI-PE-038)");
    teb::set_last_error(ERROR_NOT_SUPPORTED);
    ERROR_NOT_SUPPORTED
}
extern "win64" fn NotifyIpInterfaceChange(_family: u32, _cb: usize, _ctx: usize, _initial: u32, _out: usize) -> u32 {
    unsupported("NotifyIpInterfaceChange")
}
extern "win64" fn CancelMibChangeNotify2(_h: usize) -> u32 {
    ERROR_INVALID_PARAMETER // es gibt keine gültigen Handles
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut v = super::netinfo::exports();
    v.extend(t![
        GetAdaptersAddresses,
        GetBestRoute2,
        if_nametoindex,
        if_indextoname,
        ConvertInterfaceIndexToLuid,
        ConvertInterfaceLuidToIndex,
        ConvertInterfaceLuidToNameW,
        NotifyIpInterfaceChange,
        CancelMibChangeNotify2,
    ]);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_ist_dabei() {
        let b = build(0x1000, 0, 0);
        let q = |at: usize| u64::from_le_bytes(b[at..at + 8].try_into().unwrap()) as usize;
        let d = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        let mut at = 0;
        let mut found = false;
        loop {
            if d(at + 100) == 24 {
                let u = q(at + 24) - 0x1000;
                let sa = q(u + 16) - 0x1000;
                found = b[sa] == 2 && b[sa + 4..sa + 8] == [127, 0, 0, 1] && b[u + 56] == 8;
            }
            match q(at + 8) {
                0 => break,
                n => at = n - 0x1000,
            }
        }
        assert!(found);
    }
}
