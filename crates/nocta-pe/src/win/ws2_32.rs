#![allow(non_snake_case)]
//! ws2_32.dll / wsock32.dll: Windows Sockets 2 auf Linux-Sockets.
//!
//! Quellen: Microsoft-Dokumentation zu Winsock (winsock2.h, ws2def.h, ws2tcpip.h): „socket“,
//! „connect“, „select“, „WSAAsyncSelect“, „WSAEventSelect“, „WSAEnumNetworkEvents“,
//! „getaddrinfo“, „ADDRINFOA“, „WSADATA“, „fd_set“, „Windows Sockets Error Codes“,
//! „SOL_SOCKET Socket Options“, „IPPROTO_TCP Socket Options“.
//!
//! Ein SOCKET ist ein gewöhnliches Handle auf den Linux-Deskriptor (ReadFile/WriteFile/
//! CloseHandle funktionieren damit wie unter Windows). Unterschiede zu Linux, die hier umgesetzt
//! werden: AF_INET6 = 23 (Linux 10), andere Werte für SOL_SOCKET und viele Optionen,
//! Zeitüberschreitungen als DWORD-Millisekunden, `fd_set` als Liste statt Bitfeld, ADDRINFO mit
//! `ai_canonname` vor `ai_addr`, Fehler als WSAE*-Codes über GetLastError, nicht blockierendes
//! connect meldet WSAEWOULDBLOCK.
//!
//! WSAAsyncSelect/WSAEventSelect: ein Überwachungsthread pollt die angemeldeten Sockets und
//! meldet FD_READ/WRITE/ACCEPT/CONNECT/CLOSE/OOB als Fensternachricht bzw. setzt das Event.
//! Wie unter Windows wird jedes Ereignis erst nach der „wieder aktivierenden“ Funktion erneut
//! gemeldet (recv → FD_READ, accept → FD_ACCEPT, send mit WSAEWOULDBLOCK → FD_WRITE).
//! Überlappte E/A (WSASend/WSARecv mit OVERLAPPED, AcceptEx, ConnectEx, DisconnectEx) führt
//! `aio.rs` aus. Nicht umgesetzt (KI-PE-038): TransmitFile, WSASendMsg/WSARecvMsg,
//! WSAPROTOCOL_INFO, QoS, Namensräume.

use super::{handles, heap};
use crate::teb;
use crate::wow;
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::Mutex;

type Socket = usize;
const INVALID_SOCKET: Socket = usize::MAX;
const SOCKET_ERROR: i32 = -1;

// Fehlercodes (Windows Sockets Error Codes)
const WSAEINTR: u32 = 10004;
const WSAEBADF: u32 = 10009;
const WSAEACCES: u32 = 10013;
const WSAEFAULT: u32 = 10014;
const WSAEINVAL: u32 = 10022;
const WSAEMFILE: u32 = 10024;
const WSAEWOULDBLOCK: u32 = 10035;
const WSAEALREADY: u32 = 10037;
const WSAENOTSOCK: u32 = 10038;
const WSAEDESTADDRREQ: u32 = 10039;
const WSAEMSGSIZE: u32 = 10040;
const WSAEPROTOTYPE: u32 = 10041;
const WSAENOPROTOOPT: u32 = 10042;
const WSAEPROTONOSUPPORT: u32 = 10043;
const WSAESOCKTNOSUPPORT: u32 = 10044;
const WSAEOPNOTSUPP: u32 = 10045;
const WSAEAFNOSUPPORT: u32 = 10047;
const WSAEADDRINUSE: u32 = 10048;
const WSAEADDRNOTAVAIL: u32 = 10049;
const WSAENETDOWN: u32 = 10050;
const WSAENETUNREACH: u32 = 10051;
const WSAENETRESET: u32 = 10052;
const WSAECONNABORTED: u32 = 10053;
const WSAECONNRESET: u32 = 10054;
const WSAENOBUFS: u32 = 10055;
const WSAEISCONN: u32 = 10056;
const WSAENOTCONN: u32 = 10057;
const WSAESHUTDOWN: u32 = 10058;
const WSAETIMEDOUT: u32 = 10060;
const WSAECONNREFUSED: u32 = 10061;
const WSAEHOSTDOWN: u32 = 10064;
const WSAEHOSTUNREACH: u32 = 10065;
const WSAVERNOTSUPPORTED: u32 = 10092;
const WSATYPE_NOT_FOUND: u32 = 10109;
const WSAHOST_NOT_FOUND: u32 = 11001;
const WSATRY_AGAIN: u32 = 11002;
const WSANO_RECOVERY: u32 = 11003;
const WSANO_DATA: u32 = 11004;
const WSA_NOT_ENOUGH_MEMORY: u32 = 8;

// Adressfamilien und Ebenen
const AF_UNSPEC: i32 = 0;
const AF_UNIX: i32 = 1;
const AF_INET: i32 = 2;
const AF_INET6_WIN: i32 = 23;
const SOL_SOCKET_WIN: i32 = 0xFFFF;
const IPPROTO_IP: i32 = 0;
const IPPROTO_TCP: i32 = 6;
const IPPROTO_IPV6: i32 = 41;

// Netzwerkereignisse (FD_*), Bitnummern = Index in iErrorCode
const FD_READ: u32 = 1;
const FD_WRITE: u32 = 2;
const FD_OOB: u32 = 4;
const FD_ACCEPT: u32 = 8;
const FD_CONNECT: u32 = 0x10;
const FD_CLOSE: u32 = 0x20;
const FD_ALL: u32 = 0x3F;

fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// Linux-errno → WSAE*
pub(super) fn wsa_code(e: i32) -> u32 {
    match e {
        libc::EINTR => WSAEINTR,
        libc::EBADF => WSAEBADF,
        libc::EACCES | libc::EPERM => WSAEACCES,
        libc::EFAULT => WSAEFAULT,
        libc::EINVAL => WSAEINVAL,
        libc::EMFILE | libc::ENFILE => WSAEMFILE,
        libc::EAGAIN | libc::EINPROGRESS => WSAEWOULDBLOCK,
        libc::EALREADY => WSAEALREADY,
        libc::ENOTSOCK => WSAENOTSOCK,
        libc::EDESTADDRREQ => WSAEDESTADDRREQ,
        libc::EMSGSIZE => WSAEMSGSIZE,
        libc::EPROTOTYPE => WSAEPROTOTYPE,
        libc::ENOPROTOOPT => WSAENOPROTOOPT,
        libc::EPROTONOSUPPORT => WSAEPROTONOSUPPORT,
        libc::ESOCKTNOSUPPORT => WSAESOCKTNOSUPPORT,
        libc::EOPNOTSUPP => WSAEOPNOTSUPP,
        libc::EAFNOSUPPORT => WSAEAFNOSUPPORT,
        libc::EADDRINUSE => WSAEADDRINUSE,
        libc::EADDRNOTAVAIL => WSAEADDRNOTAVAIL,
        libc::ENETDOWN => WSAENETDOWN,
        libc::ENETUNREACH => WSAENETUNREACH,
        libc::ENETRESET => WSAENETRESET,
        libc::ECONNABORTED => WSAECONNABORTED,
        libc::ECONNRESET => WSAECONNRESET,
        libc::EPIPE => WSAESHUTDOWN,
        libc::ENOBUFS | libc::ENOMEM => WSAENOBUFS,
        libc::EISCONN => WSAEISCONN,
        libc::ENOTCONN => WSAENOTCONN,
        libc::ESHUTDOWN => WSAESHUTDOWN,
        libc::ETIMEDOUT => WSAETIMEDOUT,
        libc::ECONNREFUSED => WSAECONNREFUSED,
        libc::EHOSTDOWN => WSAEHOSTDOWN,
        libc::EHOSTUNREACH => WSAEHOSTUNREACH,
        _ => WSAEINVAL,
    }
}

fn fail(code: u32) -> i32 {
    teb::set_last_error(code);
    SOCKET_ERROR
}

fn fail_errno() -> i32 {
    fail(wsa_code(errno()))
}

fn af_to_linux(af: i32) -> Option<i32> {
    match af {
        AF_UNSPEC => Some(libc::AF_UNSPEC),
        AF_UNIX => Some(libc::AF_UNIX),
        AF_INET => Some(libc::AF_INET),
        AF_INET6_WIN => Some(libc::AF_INET6),
        _ => None,
    }
}

fn af_from_linux(af: i32) -> i32 {
    match af {
        libc::AF_INET6 => AF_INET6_WIN,
        x => x,
    }
}

// ---- Verwaltungsdaten je Socket -----------------------------------------------------------

/// ConnectEx ist fertig: Ereignisse wie nach connect scharf schalten
pub(super) fn connected(s: Socket) {
    rearm(s, FD_CONNECT | FD_WRITE | FD_READ | FD_CLOSE | FD_OOB);
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Notify {
    /// WSAAsyncSelect: Fenster und Nachricht
    Window(usize, u32),
    /// WSAEventSelect: Event-Handle
    Event(usize),
}

#[derive(Clone, Debug)]
struct Sock {
    fd: i32,
    nonblocking: bool,
    listening: bool,
    /// nicht blockierendes connect läuft
    connecting: bool,
    notify: Option<Notify>,
    /// angemeldete Ereignisse (lNetworkEvents)
    mask: u32,
    /// derzeit „scharfe“ Ereignisse (werden nach Meldung bis zur Reaktivierung gesperrt)
    armed: u32,
    /// für WSAEnumNetworkEvents gesammelte Ereignisse und Fehler
    pending: u32,
    errors: [i32; 10],
    /// Fehler eines gescheiterten connect (Linux-Nummer), bis das Programm ihn mit SO_ERROR abholt.
    /// Linux vergisst ihn schon beim ersten Nachsehen, und das tut hier meist select.
    failed: i32,
    /// SO_REUSEADDR, wie das Programm es gesetzt hat (bind schaltet es unter Linux selbst ein)
    reuse: bool,
}

impl Sock {
    fn new(fd: i32) -> Sock {
        Sock {
            fd,
            nonblocking: false,
            listening: false,
            connecting: false,
            notify: None,
            mask: 0,
            armed: 0,
            pending: 0,
            errors: [0; 10],
            failed: 0,
            reuse: false,
        }
    }
}

static SOCKS: Mutex<Option<HashMap<Socket, Sock>>> = Mutex::new(None);

fn with_socks<R>(f: impl FnOnce(&mut HashMap<Socket, Sock>) -> R) -> R {
    let mut g = SOCKS.lock().unwrap();
    f(g.get_or_insert_with(HashMap::new))
}

/// Linux-Deskriptor eines SOCKET; setzt sonst WSAENOTSOCK
fn fd_of(s: Socket) -> Option<i32> {
    let r = with_socks(|m| m.get(&s).map(|x| x.fd));
    if r.is_none() {
        teb::set_last_error(WSAENOTSOCK);
    }
    r
}

/// Ereignis wieder scharf schalten (recv, accept, send mit WSAEWOULDBLOCK …)
fn rearm(s: Socket, ev: u32) {
    let changed = with_socks(|m| match m.get_mut(&s) {
        Some(x) if x.notify.is_some() && x.armed & ev != ev & x.mask => {
            x.armed |= ev & x.mask;
            true
        }
        _ => false,
    });
    if changed {
        monitor_wake();
    }
}

fn new_socket(fd: i32) -> Socket {
    let h = handles::insert(handles::Object::Fd { fd, owned: true });
    with_socks(|m| m.insert(h, Sock::new(fd)));
    super::aio::mark_overlapped(h);
    h
}

fn set_nonblocking(fd: i32, on: bool) -> bool {
    // SAFETY: fcntl auf einem eigenen Deskriptor
    unsafe {
        let fl = libc::fcntl(fd, libc::F_GETFL);
        fl >= 0 && libc::fcntl(fd, libc::F_SETFL, if on { fl | libc::O_NONBLOCK } else { fl & !libc::O_NONBLOCK }) == 0
    }
}

// ---- Überwachungsthread für WSAAsyncSelect/WSAEventSelect ----------------------------------

static WAKE_FD: std::sync::OnceLock<i32> = std::sync::OnceLock::new();

fn monitor_wake() {
    let fd = *WAKE_FD.get_or_init(|| {
        // SAFETY: neues eventfd; der Thread bekommt eine Kopie der Nummer
        let fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        std::thread::Builder::new().name("nocta-winsock".into()).spawn(move || monitor(fd)).expect("nocta-pe: Winsock-Thread");
        fd
    });
    let one = 1u64;
    // SAFETY: 8 Bytes in das eventfd
    unsafe { libc::write(fd, &one as *const u64 as *const _, 8) };
}

fn deliver(s: Socket, n: Notify, ev: u32, err: i32) {
    match n {
        Notify::Window(hwnd, msg) => {
            // WSAMAKESELECTREPLY(event, error)
            let lp = (ev & 0xFFFF) | ((err as u32 & 0xFFFF) << 16);
            super::user32::post(hwnd, msg, s, lp as isize);
        }
        Notify::Event(h) => {
            super::sync::set_event(h, true);
        }
    }
}

fn so_error(fd: i32) -> i32 {
    let mut e: i32 = 0;
    let mut l = 4 as libc::socklen_t;
    // SAFETY: int-Ausgabe auf dem Stapel
    unsafe { libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_ERROR, &mut e as *mut i32 as *mut _, &mut l) };
    e
}

/// Fehler eines Verbindungsaufbaus nachsehen, ohne ihn dem Programm wegzunehmen (0 = keiner)
fn connect_error(s: Socket, fd: i32) -> i32 {
    let e = so_error(fd);
    with_socks(|m| match m.get_mut(&s) {
        Some(x) => {
            if e != 0 {
                x.failed = e;
            }
            x.failed
        }
        None => e,
    })
}

fn monitor(wake: i32) {
    loop {
        // Momentaufnahme der zu überwachenden Sockets
        let list: Vec<(Socket, i32, u32, bool, bool)> = with_socks(|m| {
            m.iter()
                .filter(|(_, x)| x.notify.is_some() && x.armed != 0)
                .map(|(s, x)| (*s, x.fd, x.armed, x.listening, x.connecting))
                .collect()
        });
        let mut pfd = vec![libc::pollfd { fd: wake, events: libc::POLLIN, revents: 0 }];
        for &(_, fd, armed, _, connecting) in &list {
            let mut ev = 0;
            if armed & (FD_READ | FD_ACCEPT | FD_CLOSE) != 0 {
                ev |= libc::POLLIN;
            }
            if armed & FD_OOB != 0 {
                ev |= libc::POLLPRI;
            }
            if armed & FD_WRITE != 0 || (connecting && armed & FD_CONNECT != 0) {
                ev |= libc::POLLOUT;
            }
            pfd.push(libc::pollfd { fd, events: ev, revents: 0 });
        }
        // SAFETY: gültiges pollfd-Feld
        let n = unsafe { libc::poll(pfd.as_mut_ptr(), pfd.len() as libc::nfds_t, 1000) };
        if n <= 0 {
            continue;
        }
        if pfd[0].revents != 0 {
            let mut v = 0u64;
            // SAFETY: eventfd leeren
            unsafe { libc::read(wake, &mut v as *mut u64 as *mut _, 8) };
        }
        for (i, &(s, fd, armed, listening, connecting)) in list.iter().enumerate() {
            let r = pfd[i + 1].revents;
            if r == 0 {
                continue;
            }
            let mut fire: Vec<(u32, i32)> = Vec::new();
            let mut now_connected = false;
            if connecting && (r & (libc::POLLOUT | libc::POLLERR | libc::POLLHUP) != 0) {
                let e = connect_error(s, fd);
                if armed & FD_CONNECT != 0 {
                    fire.push((FD_CONNECT, if e == 0 { 0 } else { wsa_code(e) as i32 }));
                }
                now_connected = e == 0;
            } else {
                if r & libc::POLLIN != 0 || r & (libc::POLLHUP | libc::POLLERR) != 0 {
                    if listening {
                        if armed & FD_ACCEPT != 0 {
                            fire.push((FD_ACCEPT, 0));
                        }
                    } else {
                        let mut b = 0u8;
                        // SAFETY: 1 Byte vorausschauend lesen, blockiert nicht
                        let k = unsafe { libc::recv(fd, &mut b as *mut u8 as *mut _, 1, libc::MSG_PEEK | libc::MSG_DONTWAIT) };
                        if k > 0 {
                            if armed & FD_READ != 0 {
                                fire.push((FD_READ, 0));
                            }
                        } else if k == 0 || (k < 0 && errno() != libc::EAGAIN) {
                            if armed & FD_CLOSE != 0 {
                                let e = if k < 0 { wsa_code(errno()) as i32 } else { 0 };
                                fire.push((FD_CLOSE, e));
                            }
                        }
                    }
                }
                if r & libc::POLLPRI != 0 && armed & FD_OOB != 0 {
                    fire.push((FD_OOB, 0));
                }
                if r & libc::POLLOUT != 0 && armed & FD_WRITE != 0 {
                    fire.push((FD_WRITE, 0));
                }
            }
            if fire.is_empty() && !now_connected {
                continue;
            }
            // Zustand nachführen, dann außerhalb der Sperre melden
            let target = with_socks(|m| {
                let x = m.get_mut(&s)?;
                if now_connected || (connecting && !fire.is_empty()) {
                    x.connecting = false;
                }
                for &(ev, err) in &fire {
                    x.armed &= !ev;
                    // FD_CLOSE ist endgültig; danach nichts mehr lesen melden
                    if ev == FD_CLOSE {
                        x.armed &= !(FD_READ | FD_CLOSE);
                    }
                    x.pending |= ev;
                    x.errors[ev.trailing_zeros() as usize] = err;
                }
                x.notify
            });
            if let Some(n) = target {
                for &(ev, err) in &fire {
                    deliver(s, n, ev, err);
                }
            }
        }
    }
}

// ---- Start und Fehler ---------------------------------------------------------------------

/// WSAStartup: WSADATA füllen. x64: wVersion, wHighVersion, iMaxSockets, iMaxUdpDg,
/// lpVendorInfo, szDescription[257], szSystemStatus[129]; x86: die Zeichenketten vor iMaxSockets.
unsafe extern "win64" fn WSAStartup(version: u16, data: *mut u8) -> i32 {
    let (major, minor) = (version & 0xFF, version >> 8);
    if major < 1 || (major == 1 && minor < 1) {
        return WSAVERNOTSUPPORTED as i32;
    }
    if data.is_null() {
        return WSAEFAULT as i32;
    }
    let use_ver: u16 = if major >= 2 { 0x0202 } else { version };
    let desc = b"Nocta Winsock 2.2 (Linux-Sockets)";
    let status = b"Running";
    let wsadata_len = if wow::active() { 400 } else { 408 };
    // SAFETY: WSADATA-Puffer des Programms
    std::ptr::write_bytes(data, 0, wsadata_len);
    (data as *mut u16).write_unaligned(use_ver);
    (data.add(2) as *mut u16).write_unaligned(0x0202);
    let (desc_off, status_off, max_off) = if wow::active() { (4, 4 + 257, 4 + 257 + 129) } else { (16, 16 + 257, 4) };
    std::ptr::copy_nonoverlapping(desc.as_ptr(), data.add(desc_off), desc.len());
    std::ptr::copy_nonoverlapping(status.as_ptr(), data.add(status_off), status.len());
    // iMaxSockets/iMaxUdpDg nur für Version 1.x sinnvoll, laut Doku sonst zu ignorieren
    (data.add(max_off) as *mut u16).write_unaligned(0x7FFF);
    (data.add(max_off + 2) as *mut u16).write_unaligned(65467);
    0
}

extern "win64" fn WSACleanup() -> i32 {
    0
}

extern "win64" fn WSAGetLastError() -> i32 {
    teb::last_error() as i32
}

pub(super) extern "win64" fn WSASetLastError(e: i32) {
    teb::set_last_error(e as u32)
}

// ---- Socket-Grundfunktionen ---------------------------------------------------------------

extern "win64" fn socket(af: i32, ty: i32, proto: i32) -> Socket {
    let Some(laf) = af_to_linux(af) else {
        teb::set_last_error(WSAEAFNOSUPPORT);
        return INVALID_SOCKET;
    };
    // IPPROTO_IPV6 hat dieselbe Nummer; IPPROTO_ICMPV6 (58) ebenfalls
    // SAFETY: neuer Deskriptor
    let fd = unsafe { libc::socket(laf, ty | libc::SOCK_CLOEXEC, proto) };
    if fd < 0 {
        fail_errno();
        return INVALID_SOCKET;
    }
    new_socket(fd)
}

/// WSASocketW/A: ohne WSAPROTOCOL_INFO wie socket(). Mit einer solchen Beschreibung entweder der
/// von WSADuplicateSocket verdoppelte Socket oder ein neuer nach den Angaben darin (af, type und
/// protocol gelten dann nur, wenn sie nicht FROM_PROTOCOL_INFO sind). WSA_FLAG_OVERLAPPED wird
/// hingenommen, denn unter Linux kann jeder Socket überlappt benutzt werden.
/// `info` zeigt auf WSAPROTOCOL_INFOW oder -A; bis szProtocol sind beide gleich aufgebaut.
unsafe extern "win64" fn WSASocketW(af: i32, ty: i32, proto: i32, info: *const u8, _g: u32, _flags: u32) -> Socket {
    const FROM_PROTOCOL_INFO: i32 = -1;
    if info.is_null() {
        return socket(af, ty, proto);
    }
    // SAFETY: Beschreibung des Programms, beide Fassungen sind länger als 116 Bytes
    let field = |at: usize| (info.add(at) as *const i32).read_unaligned();
    let handle = field(super::wsacat::INFO_RESERVED) as u32 as usize;
    if handle != 0 {
        return adopt(handle);
    }
    let or = |v: i32, at: usize| if v == FROM_PROTOCOL_INFO { field(at) } else { v };
    socket(or(af, super::wsacat::INFO_FAMILY), or(ty, super::wsacat::INFO_TYPE), or(proto, super::wsacat::INFO_PROTOCOL))
}

/// Ganzzahlige Socket-Option (SOL_SOCKET); None, wenn `fd` kein Socket ist
fn socket_option(fd: i32, option: i32) -> Option<i32> {
    let mut v = 0i32;
    let mut len = std::mem::size_of::<i32>() as libc::socklen_t;
    // SAFETY: Ausgabe in lokale Variablen passender Größe
    let r = unsafe { libc::getsockopt(fd, libc::SOL_SOCKET, option, &mut v as *mut i32 as *mut _, &mut len) };
    (r == 0).then_some(v)
}

/// Ein von WSADuplicateSocket angelegtes Handle zum SOCKET dieses Prozesses machen. Das geht je
/// Beschreibung einmal. Blockierend oder nicht und „lauscht“ gehören zum gemeinsamen Socket.
fn adopt(h: Socket) -> Socket {
    let found = match handles::get(h) {
        Some(handles::Object::Fd { fd, .. }) => socket_option(fd, libc::SO_ACCEPTCONN).map(|l| (fd, l != 0)),
        _ => None,
    };
    let adopted = found.is_some_and(|(fd, listening)| {
        // SAFETY: Abfrage auf einem eigenen Deskriptor
        let nonblocking = unsafe { libc::fcntl(fd, libc::F_GETFL) } & libc::O_NONBLOCK != 0;
        with_socks(|m| match m.entry(h) {
            std::collections::hash_map::Entry::Occupied(_) => false,
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(Sock { nonblocking, listening, ..Sock::new(fd) });
                true
            }
        })
    });
    if !adopted {
        teb::set_last_error(WSAEINVAL);
        return INVALID_SOCKET;
    }
    super::aio::mark_overlapped(h);
    h
}

/// Socket `s` für Prozess `pid` verdoppeln (auch den eigenen). Ergebnis: das Handle dort samt
/// Familie, Art und Protokoll in Windows-Zählung; sonst der Winsock-Fehler.
pub(super) fn duplicate_for(s: Socket, pid: u32) -> Result<(usize, [u32; 3]), u32> {
    let fd = fd_of(s).ok_or(WSAENOTSOCK)?;
    let ask = |option| socket_option(fd, option).ok_or(WSAENOTSOCK);
    let family = match ask(libc::SO_DOMAIN)? {
        libc::AF_INET6 => 23,
        other => other as u32, // AF_INET und AF_UNIX zählen beide Systeme gleich
    };
    let kind = [family, ask(libc::SO_TYPE)? as u32, ask(libc::SO_PROTOCOL)? as u32];
    let h = super::xproc::duplicate(std::process::id(), s, pid, None, false, true).map_err(|_| WSAEINVAL)?;
    Ok((h, kind))
}

extern "win64" fn closesocket(s: Socket) -> i32 {
    let had = with_socks(|m| m.remove(&s)).is_some();
    if !had {
        return fail(WSAENOTSOCK);
    }
    handles::close(s);
    0
}

/// Windows-sockaddr → Linux-sockaddr (Familie umschreiben)
unsafe fn sa_in(sa: *const u8, len: i32) -> Option<(libc::sockaddr_storage, libc::socklen_t)> {
    if sa.is_null() || len < 2 || len as usize > std::mem::size_of::<libc::sockaddr_storage>() {
        teb::set_last_error(WSAEFAULT);
        return None;
    }
    let mut st: libc::sockaddr_storage = std::mem::zeroed();
    // SAFETY: len Bytes vom Programm, oben begrenzt
    std::ptr::copy_nonoverlapping(sa, &mut st as *mut _ as *mut u8, len as usize);
    let fam = (sa as *const u16).read_unaligned() as i32;
    let Some(l) = af_to_linux(fam) else {
        teb::set_last_error(WSAEAFNOSUPPORT);
        return None;
    };
    st.ss_family = l as libc::sa_family_t;
    Some((st, len as libc::socklen_t))
}

/// Linux-sockaddr → Puffer des Programms (namelen ein/aus wie bei Windows)
pub(super) unsafe fn sa_out(st: &libc::sockaddr_storage, len: libc::socklen_t, out: *mut u8, outlen: *mut i32) -> bool {
    if out.is_null() || outlen.is_null() {
        return true;
    }
    let cap = outlen.read_unaligned();
    if cap < len as i32 {
        teb::set_last_error(WSAEFAULT);
        return false;
    }
    // SAFETY: Puffer laut outlen groß genug
    std::ptr::copy_nonoverlapping(st as *const _ as *const u8, out, len as usize);
    (out as *mut u16).write_unaligned(af_from_linux(st.ss_family as i32) as u16);
    outlen.write_unaligned(len as i32);
    true
}

unsafe extern "win64" fn bind(s: Socket, sa: *const u8, len: i32) -> i32 {
    let Some(fd) = fd_of(s) else { return SOCKET_ERROR };
    let Some((st, l)) = sa_in(sa, len) else { return SOCKET_ERROR };
    // Unter Windows darf ein Server seine Adresse gleich nach dem Ende seines Vorgängers wieder
    // belegen; Linux verlangt dafür SO_REUSEADDR, sonst sperren alte Verbindungen (TIME_WAIT) den
    // Port eine Minute lang. Zwei lauschende TCP-Sockets auf einer Adresse verhindert Linux
    // trotzdem. Bei UDP hieße die Option etwas anderes, dort bleibt sie aus.
    if socket_option(fd, libc::SO_TYPE) == Some(libc::SOCK_STREAM) {
        let on = 1i32;
        libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_REUSEADDR, &on as *const i32 as *const _, 4);
    }
    if libc::bind(fd, &st as *const _ as *const libc::sockaddr, l) != 0 {
        return fail_errno();
    }
    0
}

extern "win64" fn listen(s: Socket, backlog: i32) -> i32 {
    let Some(fd) = fd_of(s) else { return SOCKET_ERROR };
    // SOMAXCONN = 0x7FFFFFFF unter Windows
    let b = if backlog <= 0 || backlog == 0x7FFF_FFFF { libc::SOMAXCONN } else { backlog };
    // SAFETY: eigener Deskriptor
    if unsafe { libc::listen(fd, b) } != 0 {
        return fail_errno();
    }
    with_socks(|m| {
        if let Some(x) = m.get_mut(&s) {
            x.listening = true;
        }
    });
    0
}

unsafe extern "win64" fn accept(s: Socket, sa: *mut u8, len: *mut i32) -> Socket {
    let Some(fd) = fd_of(s) else { return INVALID_SOCKET };
    let mut st: libc::sockaddr_storage = std::mem::zeroed();
    let mut l = std::mem::size_of::<libc::sockaddr_storage>() as libc::socklen_t;
    let nfd = libc::accept4(fd, &mut st as *mut _ as *mut libc::sockaddr, &mut l, libc::SOCK_CLOEXEC);
    rearm(s, FD_ACCEPT);
    if nfd < 0 {
        fail_errno();
        return INVALID_SOCKET;
    }
    if !sa_out(&st, l, sa, len) {
        libc::close(nfd);
        return INVALID_SOCKET;
    }
    let ns = new_socket(nfd);
    // Laut Doku übernimmt der neue Socket die WSAAsyncSelect/WSAEventSelect-Anmeldung
    let parent = with_socks(|m| m.get(&s).cloned());
    if let Some(p) = parent {
        if p.notify.is_some() || p.nonblocking {
            set_nonblocking(nfd, true);
            with_socks(|m| {
                if let Some(x) = m.get_mut(&ns) {
                    x.nonblocking = true;
                    x.notify = p.notify;
                    x.mask = p.mask;
                    x.armed = p.mask & !(FD_ACCEPT | FD_CONNECT);
                }
            });
            if p.notify.is_some() {
                monitor_wake();
            }
        }
    }
    ns
}

unsafe extern "win64" fn connect(s: Socket, sa: *const u8, len: i32) -> i32 {
    let Some(fd) = fd_of(s) else { return SOCKET_ERROR };
    let Some((st, l)) = sa_in(sa, len) else { return SOCKET_ERROR };
    if libc::connect(fd, &st as *const _ as *const libc::sockaddr, l) == 0 {
        rearm(s, FD_CONNECT | FD_WRITE | FD_READ | FD_CLOSE | FD_OOB);
        // erfolgreich sofort verbunden: FD_CONNECT trotzdem melden lassen
        with_socks(|m| {
            if let Some(x) = m.get_mut(&s) {
                x.connecting = x.notify.is_some();
            }
        });
        monitor_wake();
        return 0;
    }
    let e = errno();
    if e == libc::EINPROGRESS {
        with_socks(|m| {
            if let Some(x) = m.get_mut(&s) {
                x.connecting = true;
            }
        });
        rearm(s, FD_CONNECT | FD_WRITE | FD_READ | FD_CLOSE | FD_OOB);
        monitor_wake();
        return fail(WSAEWOULDBLOCK);
    }
    fail(wsa_code(e))
}

/// MSG_*-Flags: OOB/PEEK/DONTROUTE gleich, MSG_WAITALL 8 → 0x100
fn msg_flags(f: i32) -> i32 {
    let mut r = f & (libc::MSG_OOB | libc::MSG_PEEK | libc::MSG_DONTROUTE);
    if f & 8 != 0 {
        r |= libc::MSG_WAITALL;
    }
    r
}

unsafe extern "win64" fn send(s: Socket, buf: *const u8, len: i32, flags: i32) -> i32 {
    let Some(fd) = fd_of(s) else { return SOCKET_ERROR };
    let n = libc::send(fd, buf as *const _, len.max(0) as usize, msg_flags(flags) | libc::MSG_NOSIGNAL);
    if n < 0 {
        let e = errno();
        if e == libc::EAGAIN {
            rearm(s, FD_WRITE);
        }
        return fail(wsa_code(e));
    }
    n as i32
}

unsafe extern "win64" fn sendto(s: Socket, buf: *const u8, len: i32, flags: i32, sa: *const u8, salen: i32) -> i32 {
    if sa.is_null() {
        return send(s, buf, len, flags);
    }
    let Some(fd) = fd_of(s) else { return SOCKET_ERROR };
    let Some((st, l)) = sa_in(sa, salen) else { return SOCKET_ERROR };
    let n = libc::sendto(
        fd,
        buf as *const _,
        len.max(0) as usize,
        msg_flags(flags) | libc::MSG_NOSIGNAL,
        &st as *const _ as *const libc::sockaddr,
        l,
    );
    if n < 0 {
        let e = errno();
        if e == libc::EAGAIN {
            rearm(s, FD_WRITE);
        }
        return fail(wsa_code(e));
    }
    n as i32
}

unsafe extern "win64" fn recv(s: Socket, buf: *mut u8, len: i32, flags: i32) -> i32 {
    let Some(fd) = fd_of(s) else { return SOCKET_ERROR };
    let n = libc::recv(fd, buf as *mut _, len.max(0) as usize, msg_flags(flags));
    let e = errno();
    rearm(s, if flags & libc::MSG_OOB != 0 { FD_OOB } else { FD_READ });
    if n < 0 {
        return fail(wsa_code(e));
    }
    n as i32
}

unsafe extern "win64" fn recvfrom(s: Socket, buf: *mut u8, len: i32, flags: i32, sa: *mut u8, salen: *mut i32) -> i32 {
    let Some(fd) = fd_of(s) else { return SOCKET_ERROR };
    let mut st: libc::sockaddr_storage = std::mem::zeroed();
    let mut l = std::mem::size_of::<libc::sockaddr_storage>() as libc::socklen_t;
    let n = libc::recvfrom(fd, buf as *mut _, len.max(0) as usize, msg_flags(flags), &mut st as *mut _ as *mut libc::sockaddr, &mut l);
    let e = errno();
    rearm(s, FD_READ);
    if n < 0 {
        return fail(wsa_code(e));
    }
    if !sa.is_null() && l > 0 && !sa_out(&st, l, sa, salen) {
        return SOCKET_ERROR;
    }
    n as i32
}

extern "win64" fn shutdown(s: Socket, how: i32) -> i32 {
    let Some(fd) = fd_of(s) else { return SOCKET_ERROR };
    // SD_RECEIVE/SD_SEND/SD_BOTH = SHUT_RD/WR/RDWR
    // SAFETY: eigener Deskriptor
    if unsafe { libc::shutdown(fd, how) } != 0 {
        return fail_errno();
    }
    0
}

unsafe extern "win64" fn getsockname(s: Socket, sa: *mut u8, len: *mut i32) -> i32 {
    let Some(fd) = fd_of(s) else { return SOCKET_ERROR };
    let mut st: libc::sockaddr_storage = std::mem::zeroed();
    let mut l = std::mem::size_of::<libc::sockaddr_storage>() as libc::socklen_t;
    if libc::getsockname(fd, &mut st as *mut _ as *mut libc::sockaddr, &mut l) != 0 {
        return fail_errno();
    }
    if sa.is_null() || len.is_null() {
        return fail(WSAEFAULT);
    }
    if sa_out(&st, l, sa, len) {
        0
    } else {
        SOCKET_ERROR
    }
}

unsafe extern "win64" fn getpeername(s: Socket, sa: *mut u8, len: *mut i32) -> i32 {
    let Some(fd) = fd_of(s) else { return SOCKET_ERROR };
    let mut st: libc::sockaddr_storage = std::mem::zeroed();
    let mut l = std::mem::size_of::<libc::sockaddr_storage>() as libc::socklen_t;
    if libc::getpeername(fd, &mut st as *mut _ as *mut libc::sockaddr, &mut l) != 0 {
        return fail_errno();
    }
    if sa.is_null() || len.is_null() {
        return fail(WSAEFAULT);
    }
    if sa_out(&st, l, sa, len) {
        0
    } else {
        SOCKET_ERROR
    }
}

// ---- Optionen -----------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum OptKind {
    Int,
    /// DWORD-Millisekunden ↔ timeval
    Millis,
    /// struct linger {u_short, u_short} ↔ {int, int}
    Linger,
    /// ohne Wirkung annehmen (SO_EXCLUSIVEADDRUSE, SO_UPDATE_*_CONTEXT)
    Ignore,
}

/// (Ebene, Option) Windows → Linux
fn map_opt(level: i32, opt: i32) -> Option<(i32, i32, OptKind)> {
    use OptKind::*;
    Some(match (level, opt) {
        (SOL_SOCKET_WIN, 0x0002) => (libc::SOL_SOCKET, libc::SO_ACCEPTCONN, Int),
        (SOL_SOCKET_WIN, 0x0004) => (libc::SOL_SOCKET, libc::SO_REUSEADDR, Int),
        (SOL_SOCKET_WIN, 0x0008) => (libc::SOL_SOCKET, libc::SO_KEEPALIVE, Int),
        (SOL_SOCKET_WIN, 0x0010) => (libc::SOL_SOCKET, libc::SO_DONTROUTE, Int),
        (SOL_SOCKET_WIN, 0x0020) => (libc::SOL_SOCKET, libc::SO_BROADCAST, Int),
        (SOL_SOCKET_WIN, 0x0080) => (libc::SOL_SOCKET, libc::SO_LINGER, Linger),
        (SOL_SOCKET_WIN, 0x0100) => (libc::SOL_SOCKET, libc::SO_OOBINLINE, Int),
        (SOL_SOCKET_WIN, 0x1001) => (libc::SOL_SOCKET, libc::SO_SNDBUF, Int),
        (SOL_SOCKET_WIN, 0x1002) => (libc::SOL_SOCKET, libc::SO_RCVBUF, Int),
        (SOL_SOCKET_WIN, 0x1005) => (libc::SOL_SOCKET, libc::SO_SNDTIMEO, Millis),
        (SOL_SOCKET_WIN, 0x1006) => (libc::SOL_SOCKET, libc::SO_RCVTIMEO, Millis),
        (SOL_SOCKET_WIN, 0x1007) => (libc::SOL_SOCKET, libc::SO_ERROR, Int),
        (SOL_SOCKET_WIN, 0x1008) => (libc::SOL_SOCKET, libc::SO_TYPE, Int),
        // SO_EXCLUSIVEADDRUSE = ~SO_REUSEADDR: unter Linux ohne SO_REUSEADDR ohnehin exklusiv
        (SOL_SOCKET_WIN, -5) => (0, 0, Ignore),
        (SOL_SOCKET_WIN, 0x700B) | (SOL_SOCKET_WIN, 0x7010) => (0, 0, Ignore),
        (IPPROTO_TCP, 1) => (libc::IPPROTO_TCP, libc::TCP_NODELAY, Int),
        (IPPROTO_TCP, 3) => (libc::IPPROTO_TCP, libc::TCP_KEEPIDLE, Int),
        (IPPROTO_TCP, 16) => (libc::IPPROTO_TCP, libc::TCP_KEEPCNT, Int),
        (IPPROTO_TCP, 17) => (libc::IPPROTO_TCP, libc::TCP_KEEPINTVL, Int),
        (IPPROTO_IP, 3) => (libc::IPPROTO_IP, libc::IP_TOS, Int),
        (IPPROTO_IP, 4) => (libc::IPPROTO_IP, libc::IP_TTL, Int),
        (IPPROTO_IPV6, 4) => (libc::IPPROTO_IPV6, libc::IPV6_UNICAST_HOPS, Int),
        (IPPROTO_IPV6, 27) => (libc::IPPROTO_IPV6, libc::IPV6_V6ONLY, Int),
        _ => return None,
    })
}

unsafe extern "win64" fn setsockopt(s: Socket, level: i32, opt: i32, val: *const u8, len: i32) -> i32 {
    let Some(fd) = fd_of(s) else { return SOCKET_ERROR };
    let Some((l, o, kind)) = map_opt(level, opt) else { return fail(WSAENOPROTOOPT) };
    if val.is_null() && !matches!(kind, OptKind::Ignore) {
        return fail(WSAEFAULT);
    }
    // SAFETY: val zeigt auf len Bytes des Programms (Größen unten geprüft)
    let read_int = || -> Option<i32> {
        match len {
            1 => Some(*val as i32),
            2 => Some((val as *const u16).read_unaligned() as i32),
            n if n >= 4 => Some((val as *const i32).read_unaligned()),
            _ => None,
        }
    };
    let r = match kind {
        OptKind::Ignore => 0,
        OptKind::Int => {
            let Some(v) = read_int() else { return fail(WSAEFAULT) };
            libc::setsockopt(fd, l, o, &v as *const i32 as *const _, 4)
        }
        OptKind::Millis => {
            let Some(ms) = read_int() else { return fail(WSAEFAULT) };
            let ms = ms as u32;
            let tv = libc::timeval { tv_sec: (ms / 1000) as libc::time_t, tv_usec: ((ms % 1000) * 1000) as libc::suseconds_t };
            libc::setsockopt(fd, l, o, &tv as *const _ as *const _, std::mem::size_of::<libc::timeval>() as libc::socklen_t)
        }
        OptKind::Linger => {
            if len < 4 {
                return fail(WSAEFAULT);
            }
            let lg = libc::linger {
                l_onoff: (val as *const u16).read_unaligned() as i32,
                l_linger: (val.add(2) as *const u16).read_unaligned() as i32,
            };
            libc::setsockopt(fd, l, o, &lg as *const _ as *const _, std::mem::size_of::<libc::linger>() as libc::socklen_t)
        }
    };
    if r != 0 {
        return fail_errno();
    }
    if (l, o) == (libc::SOL_SOCKET, libc::SO_REUSEADDR) {
        let on = read_int().is_some_and(|v| v != 0);
        with_socks(|m| {
            if let Some(x) = m.get_mut(&s) {
                x.reuse = on;
            }
        });
    }
    0
}

unsafe extern "win64" fn getsockopt(s: Socket, level: i32, opt: i32, val: *mut u8, len: *mut i32) -> i32 {
    let Some(fd) = fd_of(s) else { return SOCKET_ERROR };
    let Some((l, o, kind)) = map_opt(level, opt) else { return fail(WSAENOPROTOOPT) };
    if val.is_null() || len.is_null() {
        return fail(WSAEFAULT);
    }
    let cap = len.read_unaligned();
    let v: i32 = match kind {
        OptKind::Ignore => 0,
        OptKind::Int => {
            let mut v = 0i32;
            let mut sl = 4 as libc::socklen_t;
            if libc::getsockopt(fd, l, o, &mut v as *mut i32 as *mut _, &mut sl) != 0 {
                return fail_errno();
            }
            match (l, o) {
                (libc::SOL_SOCKET, libc::SO_ERROR) => {
                    let kept = with_socks(|m| m.get_mut(&s).map_or(0, |x| std::mem::take(&mut x.failed)));
                    match if v != 0 { v } else { kept } {
                        0 => 0,
                        e => wsa_code(e) as i32,
                    }
                }
                (libc::SOL_SOCKET, libc::SO_REUSEADDR) => with_socks(|m| m.get(&s).is_some_and(|x| x.reuse)) as i32,
                _ => v,
            }
        }
        OptKind::Millis => {
            let mut tv: libc::timeval = std::mem::zeroed();
            let mut sl = std::mem::size_of::<libc::timeval>() as libc::socklen_t;
            if libc::getsockopt(fd, l, o, &mut tv as *mut _ as *mut _, &mut sl) != 0 {
                return fail_errno();
            }
            (tv.tv_sec as i64 * 1000 + tv.tv_usec as i64 / 1000) as i32
        }
        OptKind::Linger => {
            let mut lg: libc::linger = std::mem::zeroed();
            let mut sl = std::mem::size_of::<libc::linger>() as libc::socklen_t;
            if libc::getsockopt(fd, l, o, &mut lg as *mut _ as *mut _, &mut sl) != 0 {
                return fail_errno();
            }
            if cap < 4 {
                return fail(WSAEFAULT);
            }
            (val as *mut u16).write_unaligned(lg.l_onoff as u16);
            (val.add(2) as *mut u16).write_unaligned(lg.l_linger as u16);
            len.write_unaligned(4);
            return 0;
        }
    };
    // BOOL-Optionen dürfen laut Doku auch mit 1 Byte abgefragt werden
    let n = cap.clamp(0, 4) as usize;
    if n == 0 {
        return fail(WSAEFAULT);
    }
    // SAFETY: n ≤ cap Bytes in den Puffer des Programms
    std::ptr::copy_nonoverlapping(v.to_le_bytes().as_ptr(), val, n);
    len.write_unaligned(n as i32);
    0
}

const FIONBIO: i32 = 0x8004_667Eu32 as i32;
const FIONREAD: i32 = 0x4004_667F;
const SIOCATMARK: i32 = 0x4004_7307;

unsafe extern "win64" fn ioctlsocket(s: Socket, cmd: i32, arg: *mut u32) -> i32 {
    let Some(fd) = fd_of(s) else { return SOCKET_ERROR };
    if arg.is_null() {
        return fail(WSAEFAULT);
    }
    match cmd {
        FIONBIO => {
            let on = arg.read_unaligned() != 0;
            let has_notify = with_socks(|m| m.get(&s).map(|x| x.notify.is_some()).unwrap_or(false));
            // Doku: mit WSAAsyncSelect/WSAEventSelect lässt sich der Socket nicht blockierend zurückstellen
            if !on && has_notify {
                return fail(WSAEINVAL);
            }
            if !set_nonblocking(fd, on) {
                return fail_errno();
            }
            with_socks(|m| {
                if let Some(x) = m.get_mut(&s) {
                    x.nonblocking = on;
                }
            });
            0
        }
        FIONREAD => {
            let mut n: i32 = 0;
            if libc::ioctl(fd, libc::FIONREAD, &mut n) != 0 {
                return fail_errno();
            }
            arg.write_unaligned(n as u32);
            0
        }
        SIOCATMARK => {
            let mut n: i32 = 0;
            if libc::ioctl(fd, 0x8905 /* SIOCATMARK (Linux) */, &mut n) != 0 {
                return fail_errno();
            }
            arg.write_unaligned((n != 0) as u32);
            0
        }
        _ => fail(WSAEINVAL),
    }
}

const SIO_KEEPALIVE_VALS: u32 = 0x9800_0004;

/// WSAIoctl: FIONBIO/FIONREAD/SIOCATMARK wie ioctlsocket, SIO_KEEPALIVE_VALS; alles andere
/// außer den Erweiterungsfunktionen (AcceptEx/ConnectEx …) gibt es nicht (KI-PE-038)
unsafe extern "win64" fn WSAIoctl(
    s: Socket,
    code: u32,
    inb: *const u8,
    inlen: u32,
    outb: *mut u8,
    outlen: u32,
    ret: *mut u32,
    ov: usize,
    _cr: usize,
) -> i32 {
    if ov != 0 {
        return fail(WSAEOPNOTSUPP);
    }
    let Some(fd) = fd_of(s) else { return SOCKET_ERROR };
    match code {
        c if c as i32 == FIONBIO => {
            if inb.is_null() || inlen < 4 {
                return fail(WSAEFAULT);
            }
            let mut v = (inb as *const u32).read_unaligned();
            ioctlsocket(s, FIONBIO, &mut v)
        }
        c if c as i32 == FIONREAD || c as i32 == SIOCATMARK => {
            if outb.is_null() || outlen < 4 {
                return fail(WSAEFAULT);
            }
            let r = ioctlsocket(s, c as i32, outb as *mut u32);
            if r == 0 && !ret.is_null() {
                ret.write_unaligned(4);
            }
            r
        }
        SIO_KEEPALIVE_VALS => {
            // struct tcp_keepalive { u_long onoff, keepalivetime, keepaliveinterval } (ms)
            if inb.is_null() || inlen < 12 {
                return fail(WSAEFAULT);
            }
            let on = (inb as *const u32).read_unaligned() as i32;
            let time = ((inb.add(4) as *const u32).read_unaligned() / 1000).max(1) as i32;
            let intv = ((inb.add(8) as *const u32).read_unaligned() / 1000).max(1) as i32;
            for (lv, o, v) in [
                (libc::SOL_SOCKET, libc::SO_KEEPALIVE, on),
                (libc::IPPROTO_TCP, libc::TCP_KEEPIDLE, time),
                (libc::IPPROTO_TCP, libc::TCP_KEEPINTVL, intv),
            ] {
                if libc::setsockopt(fd, lv, o, &v as *const i32 as *const _, 4) != 0 {
                    return fail_errno();
                }
            }
            if !ret.is_null() {
                ret.write_unaligned(0);
            }
            0
        }
        // Zeiger auf eine Erweiterungsfunktion holen: Eingabe = GUID
        0xC800_0006 => {
            let ps = wow::ptr_size();
            if inb.is_null() || inlen < 16 || outb.is_null() || (outlen as usize) < ps {
                return fail(WSAEFAULT);
            }
            let guid: [u8; 16] = std::slice::from_raw_parts(inb, 16).try_into().unwrap();
            let Some((f, args)) = extension(&guid) else { return fail(WSAEINVAL) };
            wow::put_ptr(outb, wow::proc_for_app(f, args));
            if !ret.is_null() {
                ret.write_unaligned(ps as u32);
            }
            0
        }
        // SIO_BASE_HANDLE: ohne zwischengeschaltete Anbieter ist es der Socket selbst
        0x4800_0022 => {
            let ps = wow::ptr_size();
            if outb.is_null() || (outlen as usize) < ps {
                return fail(WSAEFAULT);
            }
            wow::put_ptr(outb, s);
            if !ret.is_null() {
                ret.write_unaligned(ps as u32);
            }
            0
        }
        // SIO_UDP_CONNRESET / SIO_UDP_NETRESET: nicht verbundene UDP-Sockets melden unter Linux
        // ohnehin keine ICMP-Fehler; FALSE ist also schon der Zustand
        0x9800_000C | 0x9800_000F if !inb.is_null() && inlen >= 1 && *inb == 0 => 0,
        _ => fail(WSAEOPNOTSUPP),
    }
}

// ---- WSASend/WSARecv ----------------------------------------------------

/// WSABUF { ULONG len; CHAR* buf } → iovec
unsafe fn wsabufs(b: *const u8, n: u32) -> Vec<libc::iovec> {
    let step = if wow::active() { 8 } else { 16 };
    let off = wow::ptr_size();
    (0..n as usize)
        .map(|i| {
            let e = b.add(i * step);
            libc::iovec { iov_base: wow::get_ptr(e.add(off)) as *mut _, iov_len: (e as *const u32).read_unaligned() as usize }
        })
        .collect()
}

/// Programmseitige Puffer als (Adresse, Länge) für überlappte Aufrufe
unsafe fn wsabuf_list(b: *const u8, n: u32) -> Vec<(usize, usize)> {
    wsabufs(b, n).iter().map(|v| (v.iov_base as usize, v.iov_len)).collect()
}

/// Ergebnis eines überlappten Aufrufs in Winsock-Form bringen
unsafe fn overlapped_done(r: (u32, usize), count: *mut u32) -> i32 {
    if !count.is_null() && r.0 != super::aio::ERROR_IO_PENDING {
        count.write_unaligned(r.1 as u32);
    }
    if r.0 != 0 {
        return fail(r.0); // WSA_IO_PENDING = ERROR_IO_PENDING
    }
    0
}

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn WSASendTo(
    s: Socket,
    bufs: *const u8,
    n: u32,
    sent: *mut u32,
    flags: u32,
    sa: *const u8,
    salen: i32,
    ov: usize,
    routine: usize,
) -> i32 {
    let Some(fd) = fd_of(s) else { return SOCKET_ERROR };
    let to = if sa.is_null() {
        None
    } else {
        match sa_in(sa, salen) {
            Some(a) => Some(a),
            None => return SOCKET_ERROR,
        }
    };
    if ov != 0 {
        let kind = super::aio::Kind::Send { to, flags: msg_flags(flags as i32) };
        return overlapped_done(super::aio::submit(s, fd, kind, wsabuf_list(bufs, n), ov, routine, true), sent);
    }
    let mut iov = wsabufs(bufs, n);
    let mut mh: libc::msghdr = std::mem::zeroed();
    mh.msg_iov = iov.as_mut_ptr();
    mh.msg_iovlen = iov.len() as _;
    if let Some((st, l)) = &to {
        mh.msg_name = st as *const _ as *mut _;
        mh.msg_namelen = *l;
    }
    let r = libc::sendmsg(fd, &mh, msg_flags(flags as i32) | libc::MSG_NOSIGNAL);
    if r < 0 {
        let e = errno();
        if e == libc::EAGAIN {
            rearm(s, FD_WRITE);
        }
        return fail(wsa_code(e));
    }
    if !sent.is_null() {
        sent.write_unaligned(r as u32);
    }
    0
}
/// WSASendMsg mit WSAMSG { name, namelen, lpBuffers, dwBufferCount, Control { len, buf }, dwFlags }.
/// Aus den Zusatzdaten wirkt UDP_SEND_MSG_SIZE (Paketgröße, in die der Inhalt zerlegt wird);
/// ECN-Markierung und Absenderadresse sind nur Wünsche und entfallen (KI-PE-073).
unsafe extern "win64" fn WSASendMsg(s: Socket, msg: *const u8, flags: u32, sent: *mut u32, ov: usize, routine: usize) -> i32 {
    if msg.is_null() {
        return fail(WSAEINVAL);
    }
    let ps = wow::ptr_size();
    let u = |o: usize| (msg.add(o) as *const u32).read_unaligned();
    let (name, name_len) = (wow::get_ptr(msg) as *const u8, u(ps) as i32);
    let (bufs, n) = (wow::get_ptr(msg.add(2 * ps)) as *const u8, u(3 * ps));
    let (ctl_len, ctl) = (u(4 * ps) as usize, wow::get_ptr(msg.add(5 * ps)) as *const u8);
    // WSACMSGHDR { SIZE_T len; INT level; INT type }, Daten dahinter ausgerichtet
    let head = (ps + 8).next_multiple_of(ps);
    let mut segment = 0usize;
    let mut at = 0;
    while !ctl.is_null() && at + head <= ctl_len {
        let len = wow::get_ptr(ctl.add(at));
        if len < head || at + len > ctl_len {
            break;
        }
        let i = |o: usize| (ctl.add(at + o) as *const u32).read_unaligned();
        if (i(ps), i(ps + 4)) == (17, 2) && len >= head + 4 {
            segment = i(head) as usize; // IPPROTO_UDP, UDP_SEND_MSG_SIZE
        }
        at += len.next_multiple_of(ps);
    }
    if segment == 0 {
        return WSASendTo(s, bufs, n, sent, flags, name, name_len, ov, routine);
    }
    if ov != 0 {
        return fail(WSAEOPNOTSUPP);
    }
    let all: Vec<u8> =
        wsabufs(bufs, n).iter().flat_map(|v| std::slice::from_raw_parts(v.iov_base as *const u8, v.iov_len).to_vec()).collect();
    for part in all.chunks(segment) {
        // WSABUF { ULONG len; CHAR* buf }
        let mut b = [0u8; 16];
        (b.as_mut_ptr() as *mut u32).write_unaligned(part.len() as u32);
        wow::put_ptr(b.as_mut_ptr().add(ps), part.as_ptr() as usize);
        let r = WSASendTo(s, b.as_ptr(), 1, std::ptr::null_mut(), flags, name, name_len, 0, 0);
        if r != 0 {
            return r;
        }
    }
    if !sent.is_null() {
        sent.write_unaligned(all.len() as u32);
    }
    0
}
unsafe extern "win64" fn WSASend(s: Socket, bufs: *const u8, n: u32, sent: *mut u32, flags: u32, ov: usize, routine: usize) -> i32 {
    WSASendTo(s, bufs, n, sent, flags, std::ptr::null(), 0, ov, routine)
}

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn WSARecvFrom(
    s: Socket,
    bufs: *const u8,
    n: u32,
    got: *mut u32,
    flags: *mut u32,
    sa: *mut u8,
    salen: *mut i32,
    ov: usize,
    routine: usize,
) -> i32 {
    let Some(fd) = fd_of(s) else { return SOCKET_ERROR };
    let f = if flags.is_null() { 0 } else { flags.read_unaligned() as i32 };
    if ov != 0 {
        let kind = super::aio::Kind::Recv { from: sa as usize, fromlen: salen as usize, flags_out: flags as usize, flags: msg_flags(f) };
        return overlapped_done(super::aio::submit(s, fd, kind, wsabuf_list(bufs, n), ov, routine, true), got);
    }
    let mut iov = wsabufs(bufs, n);
    let mut st: libc::sockaddr_storage = std::mem::zeroed();
    let mut mh: libc::msghdr = std::mem::zeroed();
    mh.msg_iov = iov.as_mut_ptr();
    mh.msg_iovlen = iov.len() as _;
    mh.msg_name = &mut st as *mut _ as *mut _;
    mh.msg_namelen = std::mem::size_of_val(&st) as u32;
    let r = libc::recvmsg(fd, &mut mh, msg_flags(f));
    let e = errno();
    rearm(s, FD_READ);
    if r < 0 {
        return fail(wsa_code(e));
    }
    if !sa_out(&st, mh.msg_namelen, sa, salen) {
        return SOCKET_ERROR;
    }
    if !got.is_null() {
        got.write_unaligned(r as u32);
    }
    if !flags.is_null() {
        flags.write_unaligned(0);
    }
    if mh.msg_flags & libc::MSG_TRUNC != 0 {
        return fail(WSAEMSGSIZE);
    }
    0
}
unsafe extern "win64" fn WSARecv(s: Socket, bufs: *const u8, n: u32, got: *mut u32, flags: *mut u32, ov: usize, routine: usize) -> i32 {
    WSARecvFrom(s, bufs, n, got, flags, std::ptr::null_mut(), std::ptr::null_mut(), ov, routine)
}

unsafe extern "win64" fn WSAGetOverlappedResult(s: Socket, ov: usize, bytes: *mut u32, wait: i32, flags: *mut u32) -> i32 {
    if fd_of(s).is_none() {
        return 0;
    }
    if ov == 0 {
        teb::set_last_error(WSAEFAULT);
        return 0;
    }
    let Some((code, n)) = super::aio::overlapped_result(ov, if wait != 0 { u32::MAX } else { 0 }, false) else {
        teb::set_last_error(996); // WSA_IO_INCOMPLETE
        return 0;
    };
    if !bytes.is_null() {
        bytes.write_unaligned(n as u32);
    }
    if !flags.is_null() {
        flags.write_unaligned(0);
    }
    if code != 0 {
        teb::set_last_error(super::aio::win32_to_wsa(code));
        return 0;
    }
    1
}

// ---- Erweiterungsfunktionen (mswsock.h), abrufbar über WSAIoctl ------------------------------

/// Länge einer Windows-Adresse steht am Ende ihres Bereichs (Microsoft gibt das Format nicht
/// vor; gelesen wird es nur mit GetAcceptExSockaddrs)
unsafe fn put_accept_address(fd: i32, peer: bool, at: usize, size: usize) {
    let mut st: libc::sockaddr_storage = std::mem::zeroed();
    let mut l = std::mem::size_of_val(&st) as libc::socklen_t;
    let p = &mut st as *mut _ as *mut libc::sockaddr;
    if (if peer { libc::getpeername(fd, p, &mut l) } else { libc::getsockname(fd, p, &mut l) }) != 0 {
        l = 0;
    }
    let mut n = size.saturating_sub(4) as i32;
    if size >= 4 {
        let ok = sa_out(&st, l, at as *mut u8, &mut n);
        ((at + size - 4) as *mut i32).write_unaligned(if ok && l > 0 { n } else { 0 });
    }
}
pub(super) unsafe fn put_accept_addresses(fd: i32, at: usize, local: usize, remote: usize) {
    put_accept_address(fd, false, at, local);
    put_accept_address(fd, true, at + local, remote);
}

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn AcceptEx(ls: Socket, s: Socket, out: usize, data: u32, local: u32, remote: u32, got: *mut u32, ov: usize) -> i32 {
    let (Some(lfd), Some(fd)) = (fd_of(ls), fd_of(s)) else { return 0 };
    // Platzbedarf laut Doku: größte Adresse des Protokolls + 16
    if out == 0 || ov == 0 || local < 32 || remote < 32 {
        teb::set_last_error(WSAEINVAL);
        return 0;
    }
    let nonblocking = with_socks(|m| m.get(&s).is_some_and(|x| x.nonblocking));
    let kind =
        super::aio::Kind::Accept { target: fd, nonblocking, out, data: data as usize, local: local as usize, remote: remote as usize };
    (overlapped_done(super::aio::submit(ls, lfd, kind, Vec::new(), ov, 0, true), got) == 0) as i32
}

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn GetAcceptExSockaddrs(
    out: usize,
    data: u32,
    local: u32,
    remote: u32,
    la: *mut u8,
    lal: *mut i32,
    ra: *mut u8,
    ral: *mut i32,
) {
    let at = out + data as usize;
    for (p, size, a, l) in [(at, local, la, lal), (at + local as usize, remote, ra, ral)] {
        if size >= 4 && !a.is_null() && !l.is_null() {
            wow::put_ptr(a, p);
            l.write_unaligned(((p + size as usize - 4) as *const i32).read_unaligned());
        }
    }
}

unsafe extern "win64" fn ConnectEx(s: Socket, sa: *const u8, len: i32, buf: usize, n: u32, sent: *mut u32, ov: usize) -> i32 {
    let Some(fd) = fd_of(s) else { return 0 };
    let Some((st, l)) = sa_in(sa, len) else { return 0 };
    if ov == 0 {
        teb::set_last_error(WSAEINVAL);
        return 0;
    }
    let nonblocking = with_socks(|m| m.get(&s).is_some_and(|x| x.nonblocking));
    set_nonblocking(fd, true);
    if libc::connect(fd, &st as *const _ as *const libc::sockaddr, l) != 0 && errno() != libc::EINPROGRESS {
        let e = errno();
        set_nonblocking(fd, nonblocking);
        fail(wsa_code(e));
        return 0;
    }
    let bufs = if buf != 0 && n > 0 { vec![(buf, n as usize)] } else { Vec::new() };
    (overlapped_done(super::aio::submit(s, fd, super::aio::Kind::Connect { nonblocking }, bufs, ov, 0, true), sent) == 0) as i32
}

const TF_REUSE_SOCKET: u32 = 2;

/// DisconnectEx; TF_REUSE_SOCKET: danach ist der Socket wieder für AcceptEx/ConnectEx brauchbar
unsafe extern "win64" fn DisconnectEx(s: Socket, ov: usize, flags: u32, _reserved: u32) -> i32 {
    let Some(fd) = fd_of(s) else { return 0 };
    if libc::shutdown(fd, libc::SHUT_RDWR) != 0 {
        fail_errno();
        return 0;
    }
    if flags & TF_REUSE_SOCKET != 0 {
        let get = |o: i32| {
            let mut v = 0i32;
            let mut l = 4 as libc::socklen_t;
            libc::getsockopt(fd, libc::SOL_SOCKET, o, &mut v as *mut i32 as *mut _, &mut l);
            v
        };
        let n = libc::socket(get(libc::SO_DOMAIN), get(libc::SO_TYPE) | libc::SOCK_CLOEXEC, get(libc::SO_PROTOCOL));
        if n < 0 {
            fail_errno();
            return 0;
        }
        libc::dup3(n, fd, libc::O_CLOEXEC);
        libc::close(n);
        let nb = with_socks(|m| m.get(&s).is_some_and(|x| x.nonblocking));
        set_nonblocking(fd, nb);
    }
    if ov != 0 {
        // Ohne Puffer ist das Senden sofort fertig: meldet nur den Abschluss
        super::aio::finished(s, ov);
    }
    1
}

/// TransmitFile: Datei samt Kopf und Schluss (TRANSMIT_FILE_BUFFERS) senden
unsafe extern "win64" fn TransmitFile(s: Socket, file: usize, n: u32, _per_send: u32, ov: usize, bufs: *const u8, flags: u32) -> i32 {
    use std::os::fd::FromRawFd;
    const TF_DISCONNECT: u32 = 1;
    let Some(fd) = fd_of(s) else { return 0 };
    let ps = wow::ptr_size();
    let part = |i: usize| {
        if bufs.is_null() {
            return (0, 0);
        }
        let p = bufs.add(2 * i * ps);
        (wow::get_ptr(p), (p.add(ps) as *const u32).read_unaligned() as usize)
    };
    let src = if file == 0 {
        libc::open(c"/dev/null".as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC)
    } else {
        let Some(f) = super::fs::fd_of(file) else { return 0 };
        libc::fcntl(f, libc::F_DUPFD_CLOEXEC, 3)
    };
    if src < 0 {
        fail_errno();
        return 0;
    }
    let f = std::fs::File::from_raw_fd(src);
    let at = if ov != 0 { super::aio::ov_offset(ov) } else { libc::lseek(src, 0, libc::SEEK_CUR).max(0) as u64 };
    let rest = f.metadata().map_or(0, |m| m.len()).saturating_sub(at) as usize;
    let len = if n == 0 { rest } else { n as usize };
    // Ohne OVERLAPPED ein eigenes; das niedrigste Bit in hEvent unterdrückt das Paket an den Port
    let mut own = [0u32; 8];
    own[2 * ps / 4 + 2] = 1;
    let block = if ov != 0 { ov } else { own.as_mut_ptr() as usize };
    let kind = super::aio::Kind::Transmit { file: f, at, len };
    let mut r = super::aio::submit(s, fd, kind, vec![part(0), part(1)], block, 0, true);
    if ov == 0 {
        if r.0 == super::aio::ERROR_IO_PENDING {
            r = super::aio::overlapped_result(block, u32::MAX, false).unwrap_or((0, 0));
            r.0 = super::aio::win32_to_wsa(r.0);
        }
        if r.0 == 0 && flags & TF_DISCONNECT != 0 {
            libc::shutdown(fd, libc::SHUT_RDWR);
        }
    }
    (overlapped_done(r, std::ptr::null_mut()) == 0) as i32
}

/// GUID einer Erweiterungsfunktion (mswsock.h) → Funktion und 32-Bit-Signatur
fn extension(guid: &[u8; 16]) -> Option<(usize, &'static [u8])> {
    // d1-d2-d3 als kleinere Bytefolge gespeichert, der Rest unverändert
    const ACCEPT_TAIL: [u8; 12] = [0xac, 0xcb, 0xcf, 0x11, 0x95, 0xca, 0x00, 0x80, 0x5f, 0x48, 0xa1, 0x92];
    const CONNECT_TAIL: [u8; 12] = [0xf3, 0xdd, 0x60, 0x46, 0x8e, 0xe9, 0x76, 0xe5, 0x8c, 0x74, 0x06, 0x3e];
    const DISCONNECT_TAIL: [u8; 12] = [0x30, 0x86, 0x6f, 0x43, 0xa0, 0x31, 0xf5, 0x36, 0xa6, 0xee, 0xc1, 0x57];
    let d1 = u32::from_le_bytes(guid[..4].try_into().unwrap());
    let tail: [u8; 12] = guid[4..].try_into().unwrap();
    Some(match (d1, tail) {
        (0xb536_7df0, ACCEPT_TAIL) => (TransmitFile as *const () as usize, b"wwwwwww"),
        (0xb536_7df1, ACCEPT_TAIL) => (AcceptEx as *const () as usize, b"wwwwwwww"),
        (0xb536_7df2, ACCEPT_TAIL) => (GetAcceptExSockaddrs as *const () as usize, b"wwwwwwww"),
        (0x25a2_07b9, CONNECT_TAIL) => (ConnectEx as *const () as usize, b"wwwwwww"),
        (0x7fda_2e11, DISCONNECT_TAIL) => (DisconnectEx as *const () as usize, b"wwww"),
        _ => return None,
    })
}

/// WSAPoll: struct { SOCKET fd; SHORT events; SHORT revents; }
unsafe extern "win64" fn WSAPoll(fds: *mut u8, n: u32, ms: i32) -> i32 {
    // POLLRDNORM 0x100, POLLRDBAND 0x200, POLLWRNORM 0x10, POLLERR 1, POLLHUP 2, POLLNVAL 4
    let ps = wow::ptr_size();
    let step = if ps == 8 { 16 } else { 8 };
    if fds.is_null() || n == 0 {
        return fail(WSAEINVAL);
    }
    let mut v: Vec<libc::pollfd> = Vec::with_capacity(n as usize);
    for i in 0..n as usize {
        let e = fds.add(i * step);
        let s = wow::get_ptr(e) as u32 as usize;
        let want = (e.add(ps) as *const i16).read_unaligned();
        let fd = with_socks(|m| m.get(&s).map(|x| x.fd)).unwrap_or(-1);
        let mut ev = 0;
        if want & 0x100 != 0 {
            ev |= libc::POLLIN;
        }
        if want & 0x200 != 0 {
            ev |= libc::POLLPRI;
        }
        if want & 0x10 != 0 {
            ev |= libc::POLLOUT;
        }
        v.push(libc::pollfd { fd, events: ev, revents: 0 });
    }
    if v.iter().all(|p| p.fd < 0) {
        return fail(WSAENOTSOCK);
    }
    if super::aio::poll(&mut v, ms) < 0 {
        return fail_errno();
    }
    let mut count = 0;
    for (i, p) in v.iter().enumerate() {
        let r = p.revents;
        let mut o = 0i16;
        for (l, w) in [(libc::POLLIN, 0x100), (libc::POLLPRI, 0x200), (libc::POLLOUT, 0x10), (libc::POLLERR, 1), (libc::POLLHUP, 2)] {
            if r & l != 0 {
                o |= w;
            }
        }
        // Negative Deskriptoren überspringt poll wie WSAPoll einen INVALID_SOCKET
        let e = fds.add(i * step);
        if p.fd < 0 && wow::get_ptr(e) as u32 != u32::MAX {
            o = 4;
        }
        (e.add(ps + 2) as *mut i16).write_unaligned(o);
        count += (o != 0) as i32;
    }
    count
}

pub fn mswsock_exports() -> super::ExportTable {
    vec![
        ("TransmitFile", TransmitFile as *const () as usize),
        ("AcceptEx", AcceptEx as *const () as usize),
        ("GetAcceptExSockaddrs", GetAcceptExSockaddrs as *const () as usize),
    ]
}

// ---- select -------------------------------------------------------------------------------

/// fd_set { u_int fd_count; SOCKET fd_array[64] } (x64: SOCKET ab Versatz 8)
unsafe fn fdset_read(set: *const u8) -> Vec<Socket> {
    if set.is_null() {
        return Vec::new();
    }
    let n = ((set as *const u32).read_unaligned() as usize).min(64);
    let ps = wow::ptr_size();
    (0..n).map(|i| wow::get_ptr(set.add(ps + i * ps)) as u32 as usize).collect()
}

unsafe fn fdset_write(set: *mut u8, socks: &[Socket]) {
    if set.is_null() {
        return;
    }
    let ps = wow::ptr_size();
    (set as *mut u32).write_unaligned(socks.len() as u32);
    for (i, &s) in socks.iter().enumerate() {
        wow::put_ptr(set.add(ps + i * ps), s);
    }
}

unsafe extern "win64" fn select(_nfds: i32, rd: *mut u8, wr: *mut u8, ex: *mut u8, tv: *const i32) -> i32 {
    let sets = [fdset_read(rd), fdset_read(wr), fdset_read(ex)];
    if sets.iter().all(|s| s.is_empty()) {
        // Doku: alle drei leer → WSAEINVAL
        return fail(WSAEINVAL);
    }
    let mut pfd: Vec<libc::pollfd> = Vec::new();
    let mut map: Vec<(usize, Socket, bool)> = Vec::new(); // (Satz, Socket, wartet auf connect)
    for (k, set) in sets.iter().enumerate() {
        for &s in set {
            let Some((fd, connecting)) = with_socks(|m| m.get(&s).map(|x| (x.fd, x.connecting))) else { return fail(WSAENOTSOCK) };
            let ev = match k {
                0 => libc::POLLIN,
                1 => libc::POLLOUT,
                _ => libc::POLLPRI | if connecting { libc::POLLOUT } else { 0 },
            };
            pfd.push(libc::pollfd { fd, events: ev, revents: 0 });
            map.push((k, s, connecting));
        }
    }
    let ms = if tv.is_null() {
        -1
    } else {
        (tv.read_unaligned() as i64 * 1000 + tv.add(1).read_unaligned() as i64 / 1000).clamp(0, i32::MAX as i64) as i32
    };
    let n = super::aio::poll(&mut pfd, ms);
    if n < 0 {
        return fail_errno();
    }
    let mut out: [Vec<Socket>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for (i, &(k, s, connecting)) in map.iter().enumerate() {
        let r = pfd[i].revents;
        let hit = match k {
            0 => r & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0,
            1 => r & libc::POLLOUT != 0 && !(connecting && connect_error(s, pfd[i].fd) != 0),
            // exceptfds: OOB-Daten oder fehlgeschlagenes nicht blockierendes connect
            _ => r & libc::POLLPRI != 0 || (connecting && r & (libc::POLLOUT | libc::POLLERR) != 0 && connect_error(s, pfd[i].fd) != 0),
        };
        if hit {
            out[k].push(s);
            if k == 1 && connecting {
                with_socks(|m| {
                    if let Some(x) = m.get_mut(&s) {
                        x.connecting = false;
                    }
                });
            }
        }
    }
    fdset_write(rd, &out[0]);
    fdset_write(wr, &out[1]);
    fdset_write(ex, &out[2]);
    (out[0].len() + out[1].len() + out[2].len()) as i32
}

/// FD_ISSET-Makro ruft diese Funktion
unsafe extern "win64" fn __WSAFDIsSet(s: Socket, set: *const u8) -> i32 {
    fdset_read(set).contains(&s) as i32
}

// ---- Ereignisse ---------------------------------------------------------------------------

fn register(s: Socket, notify: Option<Notify>, mask: u32) -> i32 {
    let Some(fd) = fd_of(s) else { return SOCKET_ERROR };
    let mask = mask & FD_ALL;
    if notify.is_some() && mask != 0 && !set_nonblocking(fd, true) {
        return fail_errno();
    }
    with_socks(|m| {
        if let Some(x) = m.get_mut(&s) {
            if mask == 0 {
                x.notify = None;
            } else {
                x.notify = notify;
                x.nonblocking = true;
            }
            x.mask = mask;
            // Doku: bereits zutreffende Ereignisse werden gleich nach der Anmeldung gemeldet
            x.armed = mask;
            x.pending = 0;
        }
    });
    monitor_wake();
    0
}

extern "win64" fn WSAAsyncSelect(s: Socket, hwnd: usize, msg: u32, events: i32) -> i32 {
    register(s, Some(Notify::Window(hwnd, msg)), events as u32)
}

extern "win64" fn WSAEventSelect(s: Socket, ev: usize, events: i32) -> i32 {
    if ev == 0 && events != 0 {
        return fail(WSAEINVAL);
    }
    register(s, Some(Notify::Event(ev)), events as u32)
}

/// WSANETWORKEVENTS { long lNetworkEvents; int iErrorCode[10]; }
unsafe extern "win64" fn WSAEnumNetworkEvents(s: Socket, ev: usize, out: *mut u8) -> i32 {
    if out.is_null() {
        return fail(WSAEFAULT);
    }
    let Some((pending, errors)) = with_socks(|m| {
        m.get_mut(&s).map(|x| {
            let r = (x.pending, x.errors);
            x.pending = 0;
            x.errors = [0; 10];
            r
        })
    }) else {
        return fail(WSAENOTSOCK);
    };
    if ev != 0 {
        super::sync::set_event(ev, false);
    }
    (out as *mut u32).write_unaligned(pending);
    for (i, e) in errors.iter().enumerate() {
        (out.add(4 + i * 4) as *mut i32).write_unaligned(*e);
    }
    0
}

extern "win64" fn WSACreateEvent() -> usize {
    super::sync::create_event(true, false)
}

extern "win64" fn WSACloseEvent(h: usize) -> i32 {
    super::kernel32::CloseHandle(h)
}

extern "win64" fn WSASetEvent(h: usize) -> i32 {
    super::sync::set_event(h, true)
}

extern "win64" fn WSAResetEvent(h: usize) -> i32 {
    super::sync::set_event(h, false)
}

/// WSAWaitForMultipleEvents: wie WaitForMultipleObjects (WSA_WAIT_EVENT_0 = WAIT_OBJECT_0);
/// fAlertable wird nicht ausgewertet, es gibt keine APCs aus Winsock
unsafe extern "win64" fn WSAWaitForMultipleEvents(n: u32, hs: *const usize, all: i32, ms: u32, _alertable: i32) -> u32 {
    if hs.is_null() || n == 0 || n > 64 {
        teb::set_last_error(WSAEINVAL);
        return 0xFFFF_FFFF;
    }
    let v: Vec<usize> = (0..n as usize).map(|i| wow::get_ptr((hs as *const u8).add(i * wow::ptr_size()))).collect();
    super::sync::wait(&v, all != 0, ms)
}

// ---- Namensauflösung ----------------------------------------------------------------------

fn eai_to_wsa(e: i32) -> u32 {
    match e {
        libc::EAI_AGAIN => WSATRY_AGAIN,
        libc::EAI_BADFLAGS => WSAEINVAL,
        libc::EAI_FAIL => WSANO_RECOVERY,
        libc::EAI_FAMILY => WSAEAFNOSUPPORT,
        libc::EAI_MEMORY => WSA_NOT_ENOUGH_MEMORY,
        libc::EAI_NONAME => WSAHOST_NOT_FOUND,
        libc::EAI_NODATA => WSANO_DATA,
        libc::EAI_SERVICE => WSATYPE_NOT_FOUND,
        libc::EAI_SOCKTYPE => WSAESOCKTNOSUPPORT,
        _ => WSANO_RECOVERY,
    }
}

/// AI_*-Flags Windows → Linux
fn ai_flags_in(f: i32) -> i32 {
    let mut r = f & 0x7; // PASSIVE, CANONNAME, NUMERICHOST
    if f & 0x8 != 0 {
        r |= libc::AI_NUMERICSERV;
    }
    if f & 0x100 != 0 {
        r |= libc::AI_ALL;
    }
    if f & 0x400 != 0 {
        r |= libc::AI_ADDRCONFIG;
    }
    if f & 0x800 != 0 {
        r |= libc::AI_V4MAPPED;
    }
    r
}

fn cstr_a(p: *const u8) -> Option<CString> {
    if p.is_null() {
        return None;
    }
    // SAFETY: nullterminierte Zeichenkette des Programms
    Some(unsafe { std::ffi::CStr::from_ptr(p as *const libc::c_char) }.to_owned())
}

fn cstr_w(p: *const u16) -> Option<CString> {
    if p.is_null() {
        return None;
    }
    let mut v = Vec::new();
    // SAFETY: nullterminierte UTF-16-Zeichenkette des Programms
    unsafe {
        let mut i = 0;
        while *p.add(i) != 0 {
            v.push(*p.add(i));
            i += 1;
        }
    }
    CString::new(String::from_utf16_lossy(&v)).ok()
}

/// Gemeinsamer Teil von getaddrinfo/GetAddrInfoW: Ergebnisliste als Windows-ADDRINFO(A/W).
/// Layout x64: flags, family, socktype, protocol (je int), size_t addrlen, canonname, addr, next
/// (48 Bytes); x86: 32 Bytes. Jeder Eintrag ist ein Block (Struktur + sockaddr + Name).
unsafe fn addrinfo(node: Option<CString>, service: Option<CString>, hints: *const u8, out: *mut usize, wide: bool) -> i32 {
    if out.is_null() {
        teb::set_last_error(WSAEINVAL);
        return WSAEINVAL as i32;
    }
    wow::put_ptr(out as *mut u8, 0);
    let mut h: libc::addrinfo = std::mem::zeroed();
    if !hints.is_null() {
        let p = hints as *const i32;
        h.ai_flags = ai_flags_in(p.read_unaligned());
        let fam = p.add(1).read_unaligned();
        let Some(f) = af_to_linux(fam) else {
            teb::set_last_error(WSAEAFNOSUPPORT);
            return WSAEAFNOSUPPORT as i32;
        };
        h.ai_family = f;
        h.ai_socktype = p.add(2).read_unaligned();
        h.ai_protocol = p.add(3).read_unaligned();
    }
    let mut res: *mut libc::addrinfo = std::ptr::null_mut();
    let r = libc::getaddrinfo(
        node.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
        service.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
        if hints.is_null() { std::ptr::null() } else { &h },
        &mut res,
    );
    if r != 0 {
        let code = if r == libc::EAI_SYSTEM { wsa_code(errno()) } else { eai_to_wsa(r) };
        teb::set_last_error(code);
        return code as i32;
    }
    let ps = wow::ptr_size();
    let head = if ps == 4 { 32 } else { 48 };
    let mut first = 0usize;
    let mut prev_next: *mut u8 = std::ptr::null_mut();
    let mut cur = res;
    while !cur.is_null() {
        let a = &*cur;
        let canon: Vec<u8> = if a.ai_canonname.is_null() {
            Vec::new()
        } else {
            let s = std::ffi::CStr::from_ptr(a.ai_canonname).to_string_lossy().into_owned();
            if wide {
                s.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()).collect()
            } else {
                s.into_bytes().into_iter().chain([0]).collect()
            }
        };
        let alen = a.ai_addrlen as usize;
        let blk = heap::malloc(head + alen + canon.len() + 8);
        if blk.is_null() {
            libc::freeaddrinfo(res);
            free_chain(first);
            teb::set_last_error(WSA_NOT_ENOUGH_MEMORY);
            return WSA_NOT_ENOUGH_MEMORY as i32;
        }
        std::ptr::write_bytes(blk, 0, head);
        let p = blk as *mut i32;
        // ai_flags der Antwort: Windows liefert die Eingabeflags nicht zurück; 0 ist üblich
        p.write_unaligned(0);
        p.add(1).write_unaligned(af_from_linux(a.ai_family));
        p.add(2).write_unaligned(a.ai_socktype);
        p.add(3).write_unaligned(a.ai_protocol);
        wow::put_ptr(blk.add(16), alen);
        let sa = blk.add(head);
        if !a.ai_addr.is_null() {
            std::ptr::copy_nonoverlapping(a.ai_addr as *const u8, sa, alen);
            (sa as *mut u16).write_unaligned(af_from_linux(a.ai_family) as u16);
            wow::put_ptr(blk.add(16 + 2 * ps), sa as usize);
        }
        if !canon.is_empty() {
            let c = blk.add(head + alen);
            std::ptr::copy_nonoverlapping(canon.as_ptr(), c, canon.len());
            wow::put_ptr(blk.add(16 + ps), c as usize);
        }
        if first == 0 {
            first = blk as usize;
        } else {
            wow::put_ptr(prev_next, blk as usize);
        }
        prev_next = blk.add(16 + 3 * ps);
        cur = a.ai_next;
    }
    libc::freeaddrinfo(res);
    wow::put_ptr(out as *mut u8, first);
    0
}

unsafe fn free_chain(mut p: usize) {
    let ps = wow::ptr_size();
    while p != 0 {
        let next = wow::get_ptr((p as *const u8).add(16 + 3 * ps));
        heap::free(p as *mut u8);
        p = next;
    }
}

unsafe extern "win64" fn getaddrinfo(node: *const u8, service: *const u8, hints: *const u8, out: *mut usize) -> i32 {
    addrinfo(cstr_a(node), cstr_a(service), hints, out, false)
}

unsafe extern "win64" fn GetAddrInfoW(node: *const u16, service: *const u16, hints: *const u8, out: *mut usize) -> i32 {
    addrinfo(cstr_w(node), cstr_w(service), hints, out, true)
}

unsafe extern "win64" fn freeaddrinfo(p: usize) {
    free_chain(p)
}

/// GetAddrInfoExW: löst sofort auf, auch wenn OVERLAPPED angegeben ist. Ein sofortiges Ergebnis
/// ist laut Dokumentation erlaubt; Ereignis und Rückruf bleiben dann aus. Nur NS_ALL (0) und
/// NS_DNS (12).
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn GetAddrInfoExW(
    node: *const u16,
    service: *const u16,
    namespace: u32,
    _provider: usize,
    hints: *const u8,
    out: *mut usize,
    _timeout: usize,
    _overlapped: usize,
    _callback: usize,
    handle: *mut u8,
) -> i32 {
    if !handle.is_null() {
        wow::put_ptr(handle, 0);
    }
    if out.is_null() || !matches!(namespace, 0 | 12) {
        teb::set_last_error(WSAEINVAL);
        return WSAEINVAL as i32;
    }
    // Die ersten vier Felder von ADDRINFOEXW sind die von ADDRINFOW
    let mut list = 0usize;
    let r = addrinfo(cstr_w(node), cstr_w(service), hints, &mut list, true);
    wow::put_ptr(out as *mut u8, 0);
    if r != 0 {
        return r;
    }
    // ADDRINFOEXW hat vor ai_next noch ai_blob, ai_bloblen und ai_provider. Die einfachen
    // Einträge bleiben für Name und Adresse stehen; ein letztes, verborgenes Feld merkt sie.
    let ps = wow::ptr_size();
    let (plain, ex) = (16 + 3 * ps, 16 + 7 * ps);
    let mut cur = wow::get_ptr(&list as *const usize as *const u8);
    let mut link = out as *mut u8;
    while cur != 0 {
        let blk = heap::calloc(1, ex + ps);
        if blk.is_null() {
            free_chain(cur);
            teb::set_last_error(WSA_NOT_ENOUGH_MEMORY);
            return WSA_NOT_ENOUGH_MEMORY as i32;
        }
        std::ptr::copy_nonoverlapping(cur as *const u8, blk, plain);
        wow::put_ptr(blk.add(ex), cur);
        wow::put_ptr(link, blk as usize);
        link = blk.add(16 + 6 * ps);
        let next = wow::get_ptr((cur as *const u8).add(plain));
        wow::put_ptr((cur as *mut u8).add(plain), 0);
        cur = next;
    }
    0
}
unsafe extern "win64" fn FreeAddrInfoExW(mut p: usize) {
    let ps = wow::ptr_size();
    while p != 0 {
        let next = wow::get_ptr((p as *const u8).add(16 + 6 * ps));
        free_chain(wow::get_ptr((p as *const u8).add(16 + 7 * ps)));
        heap::free(p as *mut u8);
        p = next;
    }
}
/// Es läuft nie eine Abfrage im Hintergrund
extern "win64" fn GetAddrInfoExCancel(_handle: usize) -> i32 {
    6 // WSA_INVALID_HANDLE
}
/// Verzeichnis der Namensdienste: leer, gefragt wird immer das System
unsafe extern "win64" fn WSAEnumNameSpaceProvidersW(len: *mut u32, _buf: usize) -> i32 {
    if len.is_null() {
        teb::set_last_error(10014); // WSAEFAULT
        return -1;
    }
    len.write_unaligned(0);
    0
}

/// NI_*-Flags Windows → Linux
fn ni_flags_in(f: i32) -> i32 {
    let mut r = 0;
    if f & 0x01 != 0 {
        r |= libc::NI_NOFQDN;
    }
    if f & 0x02 != 0 {
        r |= libc::NI_NUMERICHOST;
    }
    if f & 0x04 != 0 {
        r |= libc::NI_NAMEREQD;
    }
    if f & 0x08 != 0 {
        r |= libc::NI_NUMERICSERV;
    }
    if f & 0x10 != 0 {
        r |= libc::NI_DGRAM;
    }
    r
}

unsafe fn nameinfo(sa: *const u8, salen: i32, flags: i32) -> Result<(String, String), i32> {
    let Some((st, l)) = sa_in(sa, salen) else { return Err(WSAEFAULT as i32) };
    let mut host = [0 as libc::c_char; 1025];
    let mut serv = [0 as libc::c_char; 32];
    let r = libc::getnameinfo(
        &st as *const _ as *const libc::sockaddr,
        l,
        host.as_mut_ptr(),
        host.len() as _,
        serv.as_mut_ptr(),
        serv.len() as _,
        ni_flags_in(flags),
    );
    if r != 0 {
        let code = eai_to_wsa(r);
        teb::set_last_error(code);
        return Err(code as i32);
    }
    let h = std::ffi::CStr::from_ptr(host.as_ptr()).to_string_lossy().into_owned();
    let s = std::ffi::CStr::from_ptr(serv.as_ptr()).to_string_lossy().into_owned();
    Ok((h, s))
}

unsafe fn put_a(s: &str, buf: *mut u8, cap: u32) -> bool {
    if buf.is_null() || cap == 0 {
        return true;
    }
    if s.len() + 1 > cap as usize {
        return false;
    }
    std::ptr::copy_nonoverlapping(s.as_ptr(), buf, s.len());
    *buf.add(s.len()) = 0;
    true
}

unsafe fn put_w(s: &str, buf: *mut u16, cap: u32) -> bool {
    if buf.is_null() || cap == 0 {
        return true;
    }
    let w: Vec<u16> = s.encode_utf16().chain([0]).collect();
    if w.len() > cap as usize {
        return false;
    }
    std::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
    true
}

unsafe extern "win64" fn getnameinfo(
    sa: *const u8,
    salen: i32,
    host: *mut u8,
    hostlen: u32,
    serv: *mut u8,
    servlen: u32,
    flags: i32,
) -> i32 {
    match nameinfo(sa, salen, flags) {
        Ok((h, s)) => {
            if !put_a(&h, host, hostlen) || !put_a(&s, serv, servlen) {
                teb::set_last_error(WSAEFAULT);
                return WSAEFAULT as i32;
            }
            0
        }
        Err(e) => e,
    }
}

unsafe extern "win64" fn GetNameInfoW(
    sa: *const u8,
    salen: i32,
    host: *mut u16,
    hostlen: u32,
    serv: *mut u16,
    servlen: u32,
    flags: i32,
) -> i32 {
    match nameinfo(sa, salen, flags) {
        Ok((h, s)) => {
            if !put_w(&h, host, hostlen) || !put_w(&s, serv, servlen) {
                teb::set_last_error(WSAEFAULT);
                return WSAEFAULT as i32;
            }
            0
        }
        Err(e) => e,
    }
}

unsafe extern "win64" fn gethostname(name: *mut u8, len: i32) -> i32 {
    let mut u: libc::utsname = std::mem::zeroed();
    libc::uname(&mut u);
    let h = std::ffi::CStr::from_ptr(u.nodename.as_ptr()).to_string_lossy().into_owned();
    if name.is_null() || !put_a(&h, name, len.max(0) as u32) {
        return fail(WSAEFAULT);
    }
    0
}

unsafe extern "win64" fn GetHostNameW(name: *mut u16, len: i32) -> i32 {
    let mut u: libc::utsname = std::mem::zeroed();
    libc::uname(&mut u);
    let h = std::ffi::CStr::from_ptr(u.nodename.as_ptr()).to_string_lossy().into_owned();
    if name.is_null() || !put_w(&h, name, len.max(0) as u32) {
        return fail(WSAEFAULT);
    }
    0
}

thread_local! {
    /// Puffer für gethostbyname (laut Doku je Thread, gültig bis zum nächsten Aufruf)
    static HOSTENT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Puffer für inet_ntoa
    static NTOA: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// gethostbyname: nur IPv4 (wie Windows). hostent x64: h_name, h_aliases, short h_addrtype,
/// short h_length, h_addr_list (32 Bytes); x86: 16 Bytes.
unsafe extern "win64" fn gethostbyname(name: *const u8) -> usize {
    let Some(n) = cstr_a(name) else {
        teb::set_last_error(WSAEFAULT);
        return 0;
    };
    let mut h: libc::addrinfo = std::mem::zeroed();
    h.ai_family = libc::AF_INET;
    h.ai_socktype = libc::SOCK_STREAM;
    h.ai_flags = libc::AI_CANONNAME;
    let mut res: *mut libc::addrinfo = std::ptr::null_mut();
    let r = libc::getaddrinfo(n.as_ptr(), std::ptr::null(), &h, &mut res);
    if r != 0 {
        teb::set_last_error(eai_to_wsa(r));
        return 0;
    }
    let mut addrs: Vec<[u8; 4]> = Vec::new();
    let mut canon = n.to_string_lossy().into_owned();
    let mut cur = res;
    while !cur.is_null() {
        let a = &*cur;
        if !a.ai_canonname.is_null() {
            canon = std::ffi::CStr::from_ptr(a.ai_canonname).to_string_lossy().into_owned();
        }
        if !a.ai_addr.is_null() && a.ai_family == libc::AF_INET {
            let sin = &*(a.ai_addr as *const libc::sockaddr_in);
            let b = sin.sin_addr.s_addr.to_ne_bytes();
            if !addrs.contains(&b) {
                addrs.push(b);
            }
        }
        cur = a.ai_next;
    }
    libc::freeaddrinfo(res);
    let ps = wow::ptr_size();
    let head = if ps == 4 { 16 } else { 32 };
    let list_off = head;
    let alias_off = list_off + (addrs.len() + 1) * ps;
    let addr_off = alias_off + ps;
    let name_off = addr_off + addrs.len() * 4;
    let size = name_off + canon.len() + 1;
    let blk = heap::malloc(size);
    if blk.is_null() {
        teb::set_last_error(WSA_NOT_ENOUGH_MEMORY);
        return 0;
    }
    std::ptr::write_bytes(blk, 0, size);
    std::ptr::copy_nonoverlapping(canon.as_ptr(), blk.add(name_off), canon.len());
    wow::put_ptr(blk, blk.add(name_off) as usize);
    wow::put_ptr(blk.add(ps), blk.add(alias_off) as usize);
    (blk.add(2 * ps) as *mut i16).write_unaligned(AF_INET as i16);
    (blk.add(2 * ps + 2) as *mut i16).write_unaligned(4);
    wow::put_ptr(blk.add(if ps == 4 { 12 } else { 24 }), blk.add(list_off) as usize);
    for (i, a) in addrs.iter().enumerate() {
        let at = blk.add(addr_off + i * 4);
        std::ptr::copy_nonoverlapping(a.as_ptr(), at, 4);
        wow::put_ptr(blk.add(list_off + i * ps), at as usize);
    }
    let old = HOSTENT.with(|c| c.replace(blk as usize));
    if old != 0 {
        heap::free(old as *mut u8);
    }
    blk as usize
}

unsafe extern "win64" fn inet_addr(s: *const u8) -> u32 {
    if s.is_null() {
        return 0xFFFF_FFFF;
    }
    // libc::inet_addr nimmt wie Windows auch Kurzformen (a, a.b, a.b.c, Hex, Oktal)
    extern "C" {
        // glibc, arpa/inet.h (libc-Crate bietet es nicht an)
        fn inet_addr(cp: *const libc::c_char) -> u32;
    }
    inet_addr(s as *const libc::c_char)
}

/// inet_ntoa(struct in_addr) – Wert in Netzbyte-Reihenfolge, Puffer je Thread
extern "win64" fn inet_ntoa(a: u32) -> usize {
    let b = a.to_ne_bytes();
    let s = format!("{}.{}.{}.{}\0", b[0], b[1], b[2], b[3]);
    let buf = NTOA.with(|c| {
        if c.get() == 0 {
            // SAFETY: 16 Bytes reichen für „255.255.255.255\0“
            c.set(unsafe { heap::malloc(16) } as usize);
        }
        c.get()
    });
    if buf == 0 {
        return 0;
    }
    // SAFETY: s.len() ≤ 16
    unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), buf as *mut u8, s.len()) };
    buf
}

unsafe fn pton(af: i32, src: &str, dst: *mut u8) -> i32 {
    match af {
        AF_INET => match src.parse::<std::net::Ipv4Addr>() {
            Ok(a) => {
                std::ptr::copy_nonoverlapping(a.octets().as_ptr(), dst, 4);
                1
            }
            Err(_) => 0,
        },
        AF_INET6_WIN => match src.parse::<std::net::Ipv6Addr>() {
            Ok(a) => {
                std::ptr::copy_nonoverlapping(a.octets().as_ptr(), dst, 16);
                1
            }
            Err(_) => 0,
        },
        _ => {
            teb::set_last_error(WSAEAFNOSUPPORT);
            -1
        }
    }
}

unsafe extern "win64" fn inet_pton(af: i32, src: *const u8, dst: *mut u8) -> i32 {
    let Some(s) = cstr_a(src) else { return fail(WSAEFAULT) };
    if dst.is_null() {
        return fail(WSAEFAULT);
    }
    pton(af, &s.to_string_lossy(), dst)
}

/// Adresse mit optionalem Port („1.2.3.4:80“, „[::1]:80“) → sockaddr
unsafe extern "win64" fn WSAStringToAddressW(s: *const u16, af: i32, _info: usize, out: *mut u8, len: *mut i32) -> i32 {
    use std::net::{IpAddr, SocketAddr};
    let Some(s) = cstr_w(s) else { return fail(WSAEFAULT) };
    let s = s.to_string_lossy();
    let addr = s.parse::<SocketAddr>().ok().or_else(|| s.trim_matches(['[', ']']).parse::<IpAddr>().ok().map(|a| (a, 0).into()));
    let mut b = [0u8; 28];
    let n = match (addr, af) {
        (Some(SocketAddr::V4(a)), AF_INET) => {
            b[4..8].copy_from_slice(&a.ip().octets());
            16
        }
        (Some(SocketAddr::V6(a)), AF_INET6_WIN) => {
            b[8..24].copy_from_slice(&a.ip().octets());
            b[24..28].copy_from_slice(&a.scope_id().to_le_bytes());
            28
        }
        _ => return fail(WSAEINVAL),
    };
    b[0] = af as u8;
    b[2..4].copy_from_slice(&addr.map_or(0, |a| a.port()).to_be_bytes());
    if len.is_null() || out.is_null() || *len < n {
        return fail(WSAEFAULT);
    }
    *len = n;
    std::ptr::copy_nonoverlapping(b.as_ptr(), out, n as usize);
    0
}
/// WSAConnect: die Zusatzdaten (Aufrufer-/Gegenstellendaten, Dienstgüte) nutzt TCP/IP nicht
unsafe extern "win64" fn WSAConnect(s: Socket, sa: *const u8, len: i32, _caller: usize, _callee: usize, _q: usize, _g: usize) -> i32 {
    connect(s, sa, len)
}

unsafe extern "win64" fn InetPtonW(af: i32, src: *const u16, dst: *mut u8) -> i32 {
    let Some(s) = cstr_w(src) else { return fail(WSAEFAULT) };
    if dst.is_null() {
        return fail(WSAEFAULT);
    }
    pton(af, &s.to_string_lossy(), dst)
}

unsafe fn ntop(af: i32, src: *const u8) -> Option<String> {
    match af {
        AF_INET => {
            let mut b = [0u8; 4];
            std::ptr::copy_nonoverlapping(src, b.as_mut_ptr(), 4);
            Some(std::net::Ipv4Addr::from(b).to_string())
        }
        AF_INET6_WIN => {
            let mut b = [0u8; 16];
            std::ptr::copy_nonoverlapping(src, b.as_mut_ptr(), 16);
            Some(std::net::Ipv6Addr::from(b).to_string())
        }
        _ => {
            teb::set_last_error(WSAEAFNOSUPPORT);
            None
        }
    }
}

unsafe extern "win64" fn inet_ntop(af: i32, src: *const u8, buf: *mut u8, size: usize) -> usize {
    if src.is_null() || buf.is_null() {
        teb::set_last_error(WSAEFAULT);
        return 0;
    }
    let Some(s) = ntop(af, src) else { return 0 };
    if !put_a(&s, buf, size as u32) {
        teb::set_last_error(WSAEINVAL);
        return 0;
    }
    buf as usize
}

unsafe extern "win64" fn InetNtopW(af: i32, src: *const u8, buf: *mut u16, size: usize) -> usize {
    if src.is_null() || buf.is_null() {
        teb::set_last_error(WSAEFAULT);
        return 0;
    }
    let Some(s) = ntop(af, src) else { return 0 };
    if !put_w(&s, buf, size as u32) {
        teb::set_last_error(WSAEINVAL);
        return 0;
    }
    buf as usize
}

/// Text einer sockaddr: „a.b.c.d:port“ bzw. „[v6%scope]:port“, Port entfällt bei 0
unsafe fn addr_text(sa: *const u8, len: u32) -> Option<String> {
    if sa.is_null() || len < 2 {
        return None;
    }
    let fam = (sa as *const u16).read_unaligned() as i32;
    let port = u16::from_be((sa.add(2) as *const u16).read_unaligned());
    match fam {
        AF_INET if len >= 16 => {
            let a = ntop(AF_INET, sa.add(4))?;
            Some(if port != 0 { format!("{a}:{port}") } else { a })
        }
        AF_INET6_WIN if len >= 28 => {
            let a = ntop(AF_INET6_WIN, sa.add(8))?;
            let scope = (sa.add(24) as *const u32).read_unaligned();
            let a = if scope != 0 { format!("{a}%{scope}") } else { a };
            Some(if port != 0 { format!("[{a}]:{port}") } else { a })
        }
        _ => None,
    }
}

unsafe extern "win64" fn WSAAddressToStringA(sa: *const u8, len: u32, _info: usize, out: *mut u8, outlen: *mut u32) -> i32 {
    let Some(s) = addr_text(sa, len) else { return fail(WSAEINVAL) };
    if outlen.is_null() {
        return fail(WSAEFAULT);
    }
    let need = s.len() as u32 + 1;
    if out.is_null() || outlen.read_unaligned() < need {
        outlen.write_unaligned(need);
        return fail(WSAEFAULT);
    }
    put_a(&s, out, need);
    outlen.write_unaligned(need);
    0
}

unsafe extern "win64" fn WSAAddressToStringW(sa: *const u8, len: u32, _info: usize, out: *mut u16, outlen: *mut u32) -> i32 {
    let Some(s) = addr_text(sa, len) else { return fail(WSAEINVAL) };
    if outlen.is_null() {
        return fail(WSAEFAULT);
    }
    let need = s.encode_utf16().count() as u32 + 1;
    if out.is_null() || outlen.read_unaligned() < need {
        outlen.write_unaligned(need);
        return fail(WSAEFAULT);
    }
    put_w(&s, out, need);
    outlen.write_unaligned(need);
    0
}

extern "win64" fn htons(v: u16) -> u16 {
    v.to_be()
}
extern "win64" fn ntohs(v: u16) -> u16 {
    u16::from_be(v)
}
extern "win64" fn htonl(v: u32) -> u32 {
    v.to_be()
}
extern "win64" fn ntohl(v: u32) -> u32 {
    u32::from_be(v)
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut v = t![
        WSASendMsg,
        WSAStartup,
        WSACleanup,
        WSAGetLastError,
        WSASetLastError,
        socket,
        WSASocketW,
        closesocket,
        bind,
        listen,
        accept,
        connect,
        send,
        sendto,
        recv,
        recvfrom,
        shutdown,
        getsockname,
        getpeername,
        setsockopt,
        getsockopt,
        ioctlsocket,
        WSAIoctl,
        WSASend,
        WSASendTo,
        WSARecv,
        WSARecvFrom,
        WSAGetOverlappedResult,
        WSAPoll,
        select,
        __WSAFDIsSet,
        WSAAsyncSelect,
        WSAEventSelect,
        WSAEnumNetworkEvents,
        WSACreateEvent,
        WSACloseEvent,
        WSASetEvent,
        WSAResetEvent,
        WSAWaitForMultipleEvents,
        getaddrinfo,
        GetAddrInfoW,
        GetAddrInfoExW,
        FreeAddrInfoExW,
        GetAddrInfoExCancel,
        WSAEnumNameSpaceProvidersW,
        freeaddrinfo,
        getnameinfo,
        GetNameInfoW,
        gethostname,
        GetHostNameW,
        gethostbyname,
        inet_addr,
        inet_ntoa,
        inet_pton,
        InetPtonW,
        inet_ntop,
        InetNtopW,
        WSAAddressToStringA,
        WSAAddressToStringW,
        htons,
        ntohs,
        htonl,
        ntohl,
    ];
    v.push(("WSASocketA", WSASocketW as *const () as usize));
    v.push(("FreeAddrInfoW", freeaddrinfo as *const () as usize));
    v.push(("WSAStringToAddressW", WSAStringToAddressW as *const () as usize));
    v.push(("WSAConnect", WSAConnect as *const () as usize));
    v.push(("InetPtonA", inet_pton as *const () as usize));
    v.push(("InetNtopA", inet_ntop as *const () as usize));
    v
}

/// Ordinalzahlen der klassischen Winsock-1.1-Exporte (wsock32/ws2_32), für Importe per Ordinal
pub fn ordinal_name(n: u16) -> Option<&'static str> {
    Some(match n {
        1 => "accept",
        2 => "bind",
        3 => "closesocket",
        4 => "connect",
        5 => "getpeername",
        6 => "getsockname",
        7 => "getsockopt",
        8 => "htonl",
        9 => "htons",
        10 => "ioctlsocket",
        11 => "inet_addr",
        12 => "inet_ntoa",
        13 => "listen",
        14 => "ntohl",
        15 => "ntohs",
        16 => "recv",
        17 => "recvfrom",
        18 => "select",
        19 => "send",
        20 => "sendto",
        21 => "setsockopt",
        22 => "shutdown",
        23 => "socket",
        51 => "gethostbyaddr",
        52 => "gethostbyname",
        53 => "getprotobyname",
        54 => "getprotobynumber",
        55 => "getservbyname",
        56 => "getservbyport",
        57 => "gethostname",
        101 => "WSAAsyncSelect",
        111 => "WSAGetLastError",
        112 => "WSASetLastError",
        115 => "WSAStartup",
        116 => "WSACleanup",
        151 => "__WSAFDIsSet",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fehlercodes_und_familien() {
        assert_eq!(wsa_code(libc::EINPROGRESS), WSAEWOULDBLOCK);
        assert_eq!(wsa_code(libc::ECONNREFUSED), WSAECONNREFUSED);
        assert_eq!(af_to_linux(AF_INET6_WIN), Some(libc::AF_INET6));
        assert_eq!(af_from_linux(libc::AF_INET6), AF_INET6_WIN);
        assert_eq!(ai_flags_in(0x400 | 1), libc::AI_ADDRCONFIG | libc::AI_PASSIVE);
        assert_eq!(htons(0x1234), 0x1234u16.to_be());
        assert!(map_opt(SOL_SOCKET_WIN, 0x1006).is_some());
        assert!(map_opt(SOL_SOCKET_WIN, 0x4242).is_none());
    }
}
