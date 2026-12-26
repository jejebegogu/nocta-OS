#![allow(non_snake_case)]
//! iphlpapi.dll: Meldung, wenn sich die eigenen IPv4-Adressen ändern.
//!
//! Quellen: Microsoft-Dokumentation „NotifyAddrChange“, „CancelIPChangeNotify“; Linux
//! `rtnetlink(7)` (Gruppe RTMGRP_IPV4_IFADDR).
//! Ein Thread hört am Netlink-Socket mit und löst alle wartenden Aufrufe auf einmal aus.

use super::sync;
use crate::{teb, wow};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::{Condvar, Mutex};

const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_IO_PENDING: u32 = 997;
const STATUS_PENDING: usize = 0x103;
const STATUS_CANCELLED: usize = 0xC000_0120;
const RTMGRP_IPV4_IFADDR: u32 = 0x10;

struct State {
    /// Mithörender Thread läuft
    listening: bool,
    /// Zahl der bisherigen Änderungen (für Aufrufe ohne OVERLAPPED)
    changes: u64,
    /// Wartende OVERLAPPED-Strukturen des Programms mit ihrem Event
    waiting: Vec<(usize, usize)>,
}
static STATE: Mutex<State> = Mutex::new(State { listening: false, changes: 0, waiting: Vec::new() });
static CHANGED: Condvar = Condvar::new();

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn open_netlink(groups: u32) -> std::io::Result<OwnedFd> {
    // SAFETY: socket ohne Zeiger; der neue Deskriptor gehört danach allein uns. bind liest die
    // vollständig belegte sockaddr_nl.
    unsafe {
        let fd = libc::socket(libc::AF_NETLINK, libc::SOCK_RAW | libc::SOCK_CLOEXEC, libc::NETLINK_ROUTE);
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let fd = OwnedFd::from_raw_fd(fd);
        let mut addr: libc::sockaddr_nl = std::mem::zeroed();
        addr.nl_family = libc::AF_NETLINK as u16;
        addr.nl_groups = groups;
        let len = std::mem::size_of_val(&addr) as u32;
        match libc::bind(fd.as_raw_fd(), &addr as *const _ as *const libc::sockaddr, len) {
            0 => Ok(fd),
            _ => Err(std::io::Error::last_os_error()),
        }
    }
}

/// Status setzen und das Event des Aufrufs auslösen
///
/// # Safety
/// `overlapped` ist die noch gültige Struktur eines laufenden Aufrufs.
unsafe fn finish(overlapped: usize, event: usize, status: usize) {
    wow::put_ptr(overlapped as *mut u8, status);
    sync::set_event(event, true);
}

fn listen(fd: OwnedFd) {
    let mut buf = [0u8; 8192];
    loop {
        // SAFETY: Puffer mit seiner Länge; der Inhalt wird nicht ausgewertet, die Gruppe des
        // Sockets liefert nur Änderungen von IPv4-Adressen.
        let n = unsafe { libc::recv(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
        if n < 0 {
            match std::io::Error::last_os_error().raw_os_error() {
                Some(libc::EINTR) => continue,
                Some(libc::ENOBUFS) => {} // Meldungen verloren: auch das ist eine Änderung
                _ => break,
            }
        }
        let mut s = state();
        s.changes += 1;
        for (overlapped, event) in std::mem::take(&mut s.waiting) {
            // SAFETY: Das Programm hält die Struktur bis zum Auslösen oder Abbrechen gültig;
            // abgebrochene Aufrufe stehen nicht mehr in der Liste.
            unsafe { finish(overlapped, event, 0) };
        }
        CHANGED.notify_all();
    }
    state().listening = false;
}

fn event_of(overlapped: usize) -> usize {
    // SAFETY: OVERLAPPED des Programms: zwei Zeiger, 8 Bytes Dateiposition, dann hEvent.
    unsafe { wow::get_ptr((overlapped + 2 * wow::ptr_size() + 8) as *const u8) }
}

unsafe extern "win64" fn NotifyAddrChange(handle: *mut u8, overlapped: usize) -> u32 {
    let mut s = state();
    if !s.listening {
        let Ok(fd) = open_netlink(RTMGRP_IPV4_IFADDR) else { return ERROR_NOT_SUPPORTED };
        let thread = std::thread::Builder::new().name("nocta-netlink".into()).spawn(move || listen(fd));
        if thread.is_err() {
            return ERROR_NOT_SUPPORTED;
        }
        s.listening = true;
    }
    if overlapped == 0 {
        let before = s.changes;
        while s.changes == before && s.listening {
            s = CHANGED.wait(s).unwrap_or_else(|e| e.into_inner());
        }
        return if s.changes == before { ERROR_NOT_SUPPORTED } else { 0 };
    }
    let event = event_of(overlapped);
    wow::put_ptr(overlapped as *mut u8, STATUS_PENDING);
    s.waiting.push((overlapped, event));
    if !handle.is_null() {
        wow::put_ptr(handle, event);
    }
    ERROR_IO_PENDING
}

extern "win64" fn CancelIPChangeNotify(overlapped: usize) -> i32 {
    let mut s = state();
    let Some(i) = s.waiting.iter().position(|w| w.0 == overlapped) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let (overlapped, event) = s.waiting.remove(i);
    // SAFETY: Der Aufruf lief noch, also ist die Struktur gültig.
    unsafe { finish(overlapped, event, STATUS_CANCELLED) };
    1
}

/// DHCP-Adressen verwaltet das Linux-System (NetworkManager), nicht das Windows-Programm.
fn dhcp(name: &str) -> u32 {
    eprintln!("nocta-pe: {name} wird nicht unterstützt (KI-PE-038)");
    ERROR_NOT_SUPPORTED
}
extern "win64" fn IpReleaseAddress(_adapter: usize) -> u32 {
    dhcp("IpReleaseAddress")
}
extern "win64" fn IpRenewAddress(_adapter: usize) -> u32 {
    dhcp("IpRenewAddress")
}
extern "win64" fn GetInterfaceInfo(_table: usize, _size: usize) -> u32 {
    dhcp("GetInterfaceInfo")
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![NotifyAddrChange, CancelIPChangeNotify, IpReleaseAddress, IpRenewAddress, GetInterfaceInfo]
}
