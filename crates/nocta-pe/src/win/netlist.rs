//! NetworkListManager: Womit ist der Rechner verbunden, und kommt er ins Internet?
//!
//! Quellen: Microsoft-Dokumentation „Network List Manager“ (`INetworkListManager`, `INetwork`,
//! `INetworkConnection`, `INetworkCostManager`, `NLM_CONNECTIVITY`), „IConnectionPointContainer“ und
//! „IConnectionPoint“; Reihenfolge der Methoden aus den Windows-Metadaten von Microsoft; Linux
//! `rtnetlink(7)` und `/proc/net/route`.
//!
//! Jeder verbundene Adapter gilt als eigenes Netzwerk mit einer Verbindung. „Internet“ heißt, dass es
//! eine Standardroute gibt; Nocta schickt dafür keine Anfrage an einen fremden Server (KI-PE-079).

use super::gfx::com::*;
use super::{comrest, iphlpapi, netchange, oleaut32, sync};
use crate::wow;
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, Weak};

pub const CLASS: Iid = guid(0xdcb0_0c01, 0x570f, 0x4a9b, 0x8d69_199f_dba5_723b);
const fn nlm(a: u32) -> Iid {
    guid(0xdcb0_0000 + a, 0x570f, 0x4a9b, 0x8d69_199f_dba5_723b)
}
const IMANAGER: Iid = nlm(0);
const IEVENTS: Iid = nlm(1);
const INETWORK: Iid = nlm(2);
const IENUM_NETWORKS: Iid = nlm(3);
const ICONNECTION: Iid = nlm(5);
const IENUM_CONNECTIONS: Iid = nlm(6);
const ICOST: Iid = nlm(8);
const IDISPATCH: Iid = guid(0x2_0400, 0, 0, 0xc000_0000_0000_0046);
const IPOINTS: Iid = guid(0xb196_b284, 0xbab4, 0x101a, 0xb69c_00aa_0034_1d07);
const IPOINT: Iid = guid(0xb196_b286, 0xbab4, 0x101a, 0xb69c_00aa_0034_1d07);

const E_ACCESSDENIED: HResult = 0x8007_0005_u32 as i32;
const NOT_FOUND: HResult = 0x8007_0490_u32 as i32; // HRESULT_FROM_WIN32(ERROR_NOT_FOUND)
const DISP_E_MEMBERNOTFOUND: HResult = 0x8002_0003_u32 as i32;
const DISP_E_UNKNOWNNAME: HResult = 0x8002_0006_u32 as i32;
const DISP_E_BADINDEX: HResult = 0x8002_000B_u32 as i32;
const CONNECT_E_NOCONNECTION: HResult = 0x8004_0200_u32 as i32;
const CONNECT_E_CANNOTCONNECT: HResult = 0x8004_0202_u32 as i32;

/// NLM_CONNECTIVITY
const V4_SUBNET: u32 = 0x10;
const V4_LOCAL: u32 = 0x20;
const V4_INTERNET: u32 = 0x40;
const V6_SUBNET: u32 = 0x100;
const V6_LOCAL: u32 = 0x200;
const V6_INTERNET: u32 = 0x400;
const INTERNET: u32 = V4_INTERNET | V6_INTERNET;

// ---- Zustand des Rechners ------------------------------------------------------------------------------

#[derive(Clone)]
struct Net {
    index: u32,
    name: String,
    connectivity: u32,
}

/// Adapter mit Standardroute: (Name, IPv6). Eine abweisende Route zählt nicht.
fn default_routes() -> Vec<(String, bool)> {
    let read = |f| std::fs::read_to_string(f).unwrap_or_default();
    parse_routes(&read("/proc/net/route"), &read("/proc/net/ipv6_route"))
}
fn parse_routes(v4: &str, v6: &str) -> Vec<(String, bool)> {
    const RTF_UP: u32 = 1;
    const RTF_REJECT: u32 = 0x200;
    let usable = |flags: &str| u32::from_str_radix(flags, 16).is_ok_and(|f| f & (RTF_UP | RTF_REJECT) == RTF_UP);
    let v4 = v4.lines().skip(1).filter_map(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        (f.len() > 7 && f[1] == "00000000" && f[7] == "00000000" && usable(f[3])).then(|| (f[0].to_string(), false))
    });
    let v6 = v6.lines().filter_map(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        (f.len() > 9 && f[0].bytes().all(|b| b == b'0') && f[1] == "00" && f[9] != "lo" && usable(f[8])).then(|| (f[9].to_string(), true))
    });
    v4.chain(v6).collect()
}
/// NLM_CONNECTIVITY eines Adapters aus seinen Adressen (Windows-sockaddr) und den Standardrouten
fn connectivity<'a>(addrs: impl Iterator<Item = &'a [u8]>, v4_out: bool, v6_out: bool) -> u32 {
    let mut c = 0;
    for a in addrs {
        c |= match (a.first(), a.len()) {
            // Selbst vergebene Adressen (169.254/16, fe80::/10) reichen nur bis ins eigene Netz
            (Some(2), 8..) if a[4..6] == [169, 254] => V4_SUBNET,
            (Some(2), 8..) if v4_out => V4_INTERNET,
            (Some(2), 8..) => V4_LOCAL,
            (Some(23), 24..) if a[8] == 0xfe && a[9] & 0xc0 == 0x80 => V6_SUBNET,
            (Some(23), 24..) if v6_out => V6_INTERNET,
            (Some(23), 24..) => V6_LOCAL,
            _ => 0,
        };
    }
    c
}
fn nets() -> Vec<Net> {
    let routes = default_routes();
    let out = |name: &str, v6: bool| routes.iter().any(|(n, six)| n == name && *six == v6);
    iphlpapi::adapters(0)
        .into_iter()
        .filter(|a| a.flags & libc::IFF_LOOPBACK as u32 == 0 && a.flags & libc::IFF_RUNNING as u32 != 0)
        .map(|a| {
            let c = connectivity(a.addrs.iter().map(|(sa, _)| sa.as_slice()), out(&a.name, false), out(&a.name, true));
            Net { index: a.index, name: a.name, connectivity: c }
        })
        .filter(|n| n.connectivity != 0)
        .collect()
}
fn overall() -> u32 {
    nets().iter().fold(0, |c, n| c | n.connectivity)
}

/// Kennungen: Der Adapter heißt wie in iphlpapi, Netzwerk und Verbindung tragen eine andere erste Zahl.
fn network_id(index: u32) -> Iid {
    let mut g = iphlpapi::guid(index);
    g[0] = b'N';
    g
}
fn connection_id(index: u32) -> Iid {
    let mut g = iphlpapi::guid(index);
    g[0] = b'V';
    g
}

unsafe fn put_bool(out: *mut i16, v: bool) -> HResult {
    put(out, -(v as i16)) // VARIANT_TRUE ist -1
}
unsafe fn put<T>(out: *mut T, v: T) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write_unaligned(v);
    S_OK
}

// ---- IDispatch: Aufrufe über Namen (Skripte) gibt es nicht -----------------------------------------------

unsafe extern "win64" fn type_info_count(_: usize, out: *mut u32) -> HResult {
    put(out, 0)
}
unsafe extern "win64" fn type_info(_: usize, _index: u32, _lcid: u32, out: *mut u8) -> HResult {
    fail(out, DISP_E_BADINDEX)
}
unsafe extern "win64" fn ids_of_names(_: usize, _iid: usize, _names: usize, n: u32, _lcid: u32, out: *mut i32) -> HResult {
    if !out.is_null() {
        (0..n as usize).for_each(|i| out.add(i).write_unaligned(-1)); // DISPID_UNKNOWN
    }
    DISP_E_UNKNOWNNAME
}
#[allow(clippy::too_many_arguments)]
extern "win64" fn invoke(_: usize, _id: i32, _iid: usize, _l: u32, _f: u32, _p: usize, _r: usize, _e: usize, _a: usize) -> HResult {
    DISP_E_MEMBERNOTFOUND
}
/// Schnittstelle, die auf IDispatch aufbaut
macro_rules! dual {
    ($name:ident, [$($iid:expr),*], { $($f:expr => $a:literal),* $(,)? }) => {
        interface!($name, [$($iid,)* IDISPATCH], {
            type_info_count => b"ww", type_info => b"wwww", ids_of_names => b"wwwwww", invoke => b"wwwwwwwww",
            $($f => $a,)*
        });
    };
}

// ---- INetworkListManager ---------------------------------------------------------------------------------

struct Manager {
    sinks: Arc<Sinks>,
}
impl Class for Manager {
    fn interfaces(&self) -> &'static [&'static Interface] {
        if wow::active() {
            const { &[&MANAGER32, &COST, &POINTS] }
        } else {
            const { &[&MANAGER, &COST, &POINTS] }
        }
    }
}
// Eine GUID als Argument übergibt x64 als Zeiger, x86 als vier Zahlen auf dem Stapel
dual!(MANAGER, [IMANAGER], {
    networks => b"www", network_by_id => b"www", connections => b"ww", connection_by_id => b"www",
    online => b"ww", connected => b"ww", all_connectivity => b"ww", simulate => b"ww", end_simulation => b"w",
});
dual!(MANAGER32, [IMANAGER], {
    networks => b"www", network_by_id32 => b"wwwwww", connections => b"ww", connection_by_id32 => b"wwwwww",
    online => b"ww", connected => b"ww", all_connectivity => b"ww", simulate => b"ww", end_simulation => b"w",
});

pub unsafe fn create(iid: *const Iid, out: *mut u8) -> HResult {
    if iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    give_as(iid, out, Manager { sinks: Arc::default() })
}
unsafe extern "win64" fn networks(_: usize, which: u32, out: *mut u8) -> HResult {
    const DISCONNECTED: u32 = 2; // NLM_ENUM_NETWORK; getrennte Netze merkt sich Nocta nicht
    let list = if which == DISCONNECTED { Vec::new() } else { nets() };
    give(out, List { of: Kind::Networks, list: list.into_iter().map(|n| Ref::adopt(new(Network(n)))).collect(), at: Mutex::new(0) })
}
unsafe fn connection_list(out: *mut u8, only: Option<u32>) -> HResult {
    let nets = nets().into_iter().filter(|n| only.is_none_or(|i| i == n.index));
    give(out, List { of: Kind::Connections, list: nets.map(|n| Ref::adopt(new(Connection(n)))).collect(), at: Mutex::new(0) })
}
unsafe extern "win64" fn connections(_: usize, out: *mut u8) -> HResult {
    connection_list(out, None)
}
unsafe fn network_with(id: Iid, out: *mut u8) -> HResult {
    match nets().into_iter().find(|n| network_id(n.index) == id) {
        Some(n) => give(out, Network(n)),
        None => fail(out, NOT_FOUND),
    }
}
unsafe fn connection_with(id: Iid, out: *mut u8) -> HResult {
    match nets().into_iter().find(|n| connection_id(n.index) == id) {
        Some(n) => give(out, Connection(n)),
        None => fail(out, NOT_FOUND),
    }
}
unsafe extern "win64" fn network_by_id(_: usize, id: *const Iid, out: *mut u8) -> HResult {
    if id.is_null() {
        return E_POINTER;
    }
    network_with(id.read_unaligned(), out)
}
unsafe extern "win64" fn connection_by_id(_: usize, id: *const Iid, out: *mut u8) -> HResult {
    if id.is_null() {
        return E_POINTER;
    }
    connection_with(id.read_unaligned(), out)
}
fn from_words(w: [u32; 4]) -> Iid {
    let mut id = [0; 16];
    w.iter().zip(id.chunks_exact_mut(4)).for_each(|(w, b)| b.copy_from_slice(&w.to_le_bytes()));
    id
}
unsafe extern "win64" fn network_by_id32(_: usize, a: u32, b: u32, c: u32, d: u32, out: *mut u8) -> HResult {
    network_with(from_words([a, b, c, d]), out)
}
unsafe extern "win64" fn connection_by_id32(_: usize, a: u32, b: u32, c: u32, d: u32, out: *mut u8) -> HResult {
    connection_with(from_words([a, b, c, d]), out)
}
unsafe extern "win64" fn online(_: usize, out: *mut i16) -> HResult {
    put_bool(out, overall() & INTERNET != 0)
}
unsafe extern "win64" fn connected(_: usize, out: *mut i16) -> HResult {
    put_bool(out, overall() != 0)
}
unsafe extern "win64" fn all_connectivity(_: usize, out: *mut u32) -> HResult {
    put(out, overall())
}
/// Vorgetäuschte Netze zum Testen von Programmen
extern "win64" fn simulate(_: usize, _profile: usize) -> HResult {
    E_NOTIMPL
}
extern "win64" fn end_simulation(_: usize) -> HResult {
    E_NOTIMPL
}

// ---- INetworkCostManager: Volumentarife kennt Nocta nicht --------------------------------------------------

interface!(COST, [ICOST], { cost => b"www", data_plan => b"www", destinations => b"wwww" });

unsafe extern "win64" fn cost(_: usize, out: *mut u32, _to: usize) -> HResult {
    put(out, 0) // NLM_CONNECTION_COST_UNKNOWN
}
/// NLM_DATAPLAN_STATUS: Unbekannte Zahlen stehen als 0xFFFFFFFF darin, unbekannte Zeiten als 0
unsafe extern "win64" fn data_plan(_: usize, out: *mut u8, _to: usize) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    std::ptr::write_bytes(out, 0, 56);
    // Verbrauch, Grenze, Tempo empfangen und senden, größte Übertragung
    for at in [16, 28, 32, 36, 48] {
        (out.add(at) as *mut u32).write_unaligned(u32::MAX);
    }
    S_OK
}
extern "win64" fn destinations(_: usize, _n: u32, _addresses: usize, _append: i32) -> HResult {
    E_NOTIMPL
}

// ---- Netzwerke und Verbindungen --------------------------------------------------------------------------

struct Network(Net);
impl Class for Network {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&NETWORK] }
    }
}
dual!(NETWORK, [INETWORK], {
    network_name => b"ww", rename => b"ww", network_name => b"ww", rename => b"ww", network_guid => b"ww",
    domain_type => b"ww", network_connections => b"ww", network_times => b"wwwww", network_online => b"ww",
    is_connected => b"ww", network_connectivity => b"ww", category => b"ww", set_category => b"ww",
});
unsafe fn network<'a>(this: usize) -> &'a Net {
    &data::<Network>(this).0
}
/// Name und Beschreibung: der Name des Adapters
unsafe extern "win64" fn network_name(this: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    wow::put_ptr(out, oleaut32::bstr(&network(this).name));
    S_OK
}
/// Netze benennt und ordnet der Nutzer in Nocta, nicht ein Windows-Programm
extern "win64" fn rename(_: usize, _name: usize) -> HResult {
    E_ACCESSDENIED
}
extern "win64" fn set_category(_: usize, _category: u32) -> HResult {
    E_ACCESSDENIED
}
unsafe extern "win64" fn network_guid(this: usize, out: *mut Iid) -> HResult {
    put(out, network_id(network(this).index))
}
unsafe extern "win64" fn domain_type(_: usize, out: *mut u32) -> HResult {
    put(out, 0) // NLM_DOMAIN_TYPE_NON_DOMAIN_NETWORK
}
unsafe extern "win64" fn network_connections(this: usize, out: *mut u8) -> HResult {
    connection_list(out, Some(network(this).index))
}
extern "win64" fn network_times(_: usize, _a: usize, _b: usize, _c: usize, _d: usize) -> HResult {
    E_NOTIMPL
}
unsafe extern "win64" fn network_online(this: usize, out: *mut i16) -> HResult {
    put_bool(out, network(this).connectivity & INTERNET != 0)
}
/// Es gibt nur Objekte für verbundene Netze
unsafe extern "win64" fn is_connected(_: usize, out: *mut i16) -> HResult {
    put_bool(out, true)
}
unsafe extern "win64" fn network_connectivity(this: usize, out: *mut u32) -> HResult {
    put(out, network(this).connectivity)
}
unsafe extern "win64" fn category(_: usize, out: *mut u32) -> HResult {
    put(out, 0) // NLM_NETWORK_CATEGORY_PUBLIC: die vorsichtige Annahme
}

struct Connection(Net);
impl Class for Connection {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&CONNECTION] }
    }
}
dual!(CONNECTION, [ICONNECTION], {
    connection_network => b"ww", connection_online => b"ww", is_connected => b"ww", connection_connectivity => b"ww",
    connection_guid => b"ww", adapter_guid => b"ww", domain_type => b"ww",
});
unsafe fn connection<'a>(this: usize) -> &'a Net {
    &data::<Connection>(this).0
}
unsafe extern "win64" fn connection_network(this: usize, out: *mut u8) -> HResult {
    give(out, Network(connection(this).clone()))
}
unsafe extern "win64" fn connection_online(this: usize, out: *mut i16) -> HResult {
    put_bool(out, connection(this).connectivity & INTERNET != 0)
}
unsafe extern "win64" fn connection_connectivity(this: usize, out: *mut u32) -> HResult {
    put(out, connection(this).connectivity)
}
unsafe extern "win64" fn connection_guid(this: usize, out: *mut Iid) -> HResult {
    put(out, connection_id(connection(this).index))
}
unsafe extern "win64" fn adapter_guid(this: usize, out: *mut Iid) -> HResult {
    put(out, iphlpapi::guid(connection(this).index))
}

#[derive(Clone, Copy)]
enum Kind {
    Networks,
    Connections,
}
struct List {
    of: Kind,
    list: Vec<Ref>,
    at: Mutex<usize>,
}
impl Class for List {
    fn interfaces(&self) -> &'static [&'static Interface] {
        match self.of {
            Kind::Networks => const { &[&NETWORKS] },
            Kind::Connections => const { &[&CONNECTIONS] },
        }
    }
}
dual!(NETWORKS, [IENUM_NETWORKS], {
    new_enum => b"ww", next => b"wwww", skip => b"ww", reset => b"w", copy => b"ww",
});
dual!(CONNECTIONS, [IENUM_CONNECTIONS], {
    new_enum => b"ww", next => b"wwww", skip => b"ww", reset => b"w", copy => b"ww",
});
/// Aufzählung für Skripte (IEnumVARIANT)
unsafe extern "win64" fn new_enum(_: usize, out: *mut u8) -> HResult {
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn next(this: usize, n: u32, out: *mut u8, got: *mut u32) -> HResult {
    let l = data::<List>(this);
    next_of(&l.list, &l.at, n, out, got)
}
unsafe extern "win64" fn skip(this: usize, n: u32) -> HResult {
    let l = data::<List>(this);
    skip_of(l.list.len(), &l.at, n)
}
unsafe extern "win64" fn reset(this: usize) -> HResult {
    *data::<List>(this).at.lock().unwrap() = 0;
    S_OK
}
unsafe extern "win64" fn copy(this: usize, out: *mut u8) -> HResult {
    let l = data::<List>(this);
    let at = Mutex::new(*l.at.lock().unwrap());
    give(out, List { of: l.of, list: l.list.clone(), at })
}

// ---- Meldungen (IConnectionPoint für INetworkListManagerEvents) ----------------------------------------------

/// Angemeldete Empfänger eines Verwalters
#[derive(Default)]
struct Sinks(Mutex<Vec<(u32, Ref)>>);
struct Watch {
    running: bool,
    sinks: Vec<Weak<Sinks>>,
}
static WATCH: Mutex<Watch> = Mutex::new(Watch { running: false, sinks: Vec::new() });

interface!(POINTS, [IPOINTS], { points => b"ww", find_point => b"www" });
interface!(POINT, [IPOINT], {
    point_interface => b"ww", point_container => b"ww", advise => b"www", unadvise => b"ww", point_connections => b"ww",
});
struct Point {
    manager: Ref,
    sinks: Arc<Sinks>,
}
impl Class for Point {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&POINT] }
    }
}
unsafe extern "win64" fn points(_: usize, out: *mut u8) -> HResult {
    fail(out, E_NOTIMPL)
}
/// Gemeldet wird nur, wenn sich die Verbindung insgesamt ändert
unsafe extern "win64" fn find_point(this: usize, iid: *const Iid, out: *mut u8) -> HResult {
    if iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    if iid.read_unaligned() != IEVENTS {
        return fail(out, CONNECT_E_NOCONNECTION);
    }
    give(out, Point { manager: Ref::new(this), sinks: data::<Manager>(this).sinks.clone() })
}
unsafe extern "win64" fn point_interface(_: usize, out: *mut Iid) -> HResult {
    put(out, IEVENTS)
}
unsafe extern "win64" fn point_container(this: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    data::<Point>(this).manager.put(out);
    S_OK
}
unsafe extern "win64" fn advise(this: usize, sink: usize, cookie: *mut u32) -> HResult {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    if sink == 0 || cookie.is_null() {
        return E_POINTER;
    }
    cookie.write_unaligned(0);
    let Some(sink) = Ref::new(sink).query(&IEVENTS) else { return CONNECT_E_CANNOTCONNECT };
    let sinks = &data::<Point>(this).sinks;
    let mut w = WATCH.lock().unwrap();
    if !w.running {
        // Verbindung, Adressen und Routen beider IP-Fassungen (RTMGRP_LINK, _IPV4_*, _IPV6_*)
        let Ok(fd) = netchange::open_netlink(0x1 | 0x10 | 0x40 | 0x100 | 0x400) else { return CONNECT_E_CANNOTCONNECT };
        w.running = true;
        let before = overall();
        sync::spawn_app_thread(move || watch(fd, before));
    }
    w.sinks.retain(|s| s.strong_count() > 0);
    if !w.sinks.iter().any(|s| std::ptr::eq(s.as_ptr(), Arc::as_ptr(sinks))) {
        w.sinks.push(Arc::downgrade(sinks));
    }
    drop(w);
    let c = NEXT.fetch_add(1, Ordering::SeqCst);
    sinks.0.lock().unwrap().push((c, sink));
    cookie.write_unaligned(c);
    S_OK
}
unsafe extern "win64" fn unadvise(this: usize, cookie: u32) -> HResult {
    let gone = {
        let mut v = data::<Point>(this).sinks.0.lock().unwrap();
        v.iter().position(|(c, _)| *c == cookie).map(|i| v.remove(i))
    };
    // Release des Programms erst ohne die Sperre
    gone.map_or(CONNECT_E_NOCONNECTION, |_| S_OK)
}
unsafe extern "win64" fn point_connections(_: usize, out: *mut u8) -> HResult {
    fail(out, E_NOTIMPL)
}

/// Lauscht auf Änderungen und ruft die Empfänger, wenn sich die Verbindung wirklich geändert hat
fn watch(fd: OwnedFd, mut before: u32) {
    let mut buf = [0u8; 8192];
    loop {
        // SAFETY: Puffer mit seiner Länge; der Inhalt wird nicht ausgewertet
        let n = unsafe { libc::recv(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
        if n < 0 && !matches!(std::io::Error::last_os_error().raw_os_error(), Some(libc::EINTR | libc::ENOBUFS)) {
            break;
        }
        // Beim Verbinden kommen Adresse und Route kurz nacheinander: nur den Endstand melden
        std::thread::sleep(std::time::Duration::from_millis(200));
        // SAFETY: wie oben; wartet nicht
        while unsafe { libc::recv(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), libc::MSG_DONTWAIT) } > 0 {}
        let now = overall();
        if now == std::mem::replace(&mut before, now) {
            continue;
        }
        let all: Vec<Arc<Sinks>> = WATCH.lock().unwrap().sinks.iter().filter_map(Weak::upgrade).collect();
        let sinks: Vec<Ref> = all.iter().flat_map(|s| s.0.lock().unwrap().iter().map(|(_, r)| r.clone()).collect::<Vec<_>>()).collect();
        for s in sinks {
            // SAFETY: gehaltener INetworkListManagerEvents-Zeiger; Platz 3 ist ConnectivityChanged
            unsafe { comrest::method(s.ptr(), 3, &[now as usize]) };
        }
    }
    WATCH.lock().unwrap().running = false;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_routes_of_both_families() {
        let v4 = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT\n\
                  eth0\t00000000\t010200C0\t0003\t0\t0\t0\t00000000\t0\t0\t0\n\
                  eth0\t000200C0\t00000000\t0001\t0\t0\t0\t00FFFFFF\t0\t0\t0\n\
                  tun0\t00000000\t00000000\t0001\t0\t0\t0\t00000080\t0\t0\t0\n";
        let zero = "00000000000000000000000000000000";
        let v6 = format!(
            "{zero} 00 {zero} 00 fe800000000000000000000000000001 00000400 00000001 00000000 00000003 wlan0\n\
             {zero} 00 {zero} 00 {zero} ffffffff 00000001 00000000 00200200 lo\n"
        );
        assert_eq!(parse_routes(v4, &v6), [("eth0".to_string(), false), ("wlan0".to_string(), true)]);
    }

    #[test]
    fn connectivity_follows_addresses_and_routes() {
        let v4 = |a: [u8; 4]| [&[2, 0, 0, 0][..], &a, &[0; 8]].concat();
        let v6 = |first: [u8; 2]| [&[23, 0, 0, 0, 0, 0, 0, 0][..], &first, &[0; 18]].concat();
        let of = |list: &[Vec<u8>], a, b| connectivity(list.iter().map(|v| v.as_slice()), a, b);
        assert_eq!(of(&[v4([192, 168, 1, 5])], true, false), V4_INTERNET);
        assert_eq!(of(&[v4([192, 168, 1, 5])], false, false), V4_LOCAL);
        assert_eq!(of(&[v4([169, 254, 1, 5])], false, false), V4_SUBNET);
        assert_eq!(of(&[v6([0xfe, 0x80])], true, true), V6_SUBNET);
        assert_eq!(of(&[v6([0x20, 1]), v6([0xfe, 0x80])], false, true), V6_INTERNET | V6_SUBNET);
        assert_eq!(of(&[], true, true), 0);
    }
}
