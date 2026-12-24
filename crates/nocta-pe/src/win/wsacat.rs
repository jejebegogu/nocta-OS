#![allow(non_snake_case)]
//! ws2_32.dll: Verzeichnis der Protokolle und Namensdienste.
//!
//! Quellen: Microsoft-Dokumentation „WSAEnumProtocolsW“, „WSAPROTOCOL_INFOW“,
//! „WSALookupServiceBeginW“, „WSASetServiceW“, „WSADuplicateSocketW“.
//! Umgesetzt: die vier Protokolle, die unsere Sockets können (TCP und UDP über IPv4 und IPv6).
//! Namensdienste (Netzwerkliste NLA, Bluetooth-Suche) und die Weitergabe eines Sockets an andere
//! Prozesse gibt es nicht; die Aufrufe melden das (KI-PE-057).

use super::ws2_32::WSASetLastError;

const SOCKET_ERROR: i32 = -1;
const WSAEFAULT: i32 = 10014;
const WSAEOPNOTSUPP: i32 = 10045;
const WSAENOBUFS: i32 = 10055;
const WSASERVICE_NOT_FOUND: i32 = 10108;
const WSA_INVALID_HANDLE: i32 = 6;

/// Größe von WSAPROTOCOL_INFOW (32 und 64 Bit gleich)
const INFO: usize = 628;
const XP1_CONNECTIONLESS: u32 = 0x1;
const XP1_GUARANTEED_DELIVERY: u32 = 0x2;
const XP1_GUARANTEED_ORDER: u32 = 0x4;
const XP1_MESSAGE_ORIENTED: u32 = 0x8;
const XP1_GRACEFUL_CLOSE: u32 = 0x20;
const XP1_SUPPORT_BROADCAST: u32 = 0x200;
const XP1_SUPPORT_MULTIPOINT: u32 = 0x400;
const XP1_IFS_HANDLES: u32 = 0x20000;
const PFL_MATCHES_PROTOCOL_ZERO: u32 = 0x8;

fn protocols() -> Vec<[u8; INFO]> {
    let kinds = [("TCP/IP", 2u32, 16u32, 1u32, 6u32), ("UDP/IP", 2, 16, 2, 17), ("TCP/IPv6", 23, 28, 1, 6), ("UDP/IPv6", 23, 28, 2, 17)];
    let entry = |(i, &(name, family, addr_len, kind, protocol)): (usize, &(&str, u32, u32, u32, u32))| {
        let mut b = [0u8; INFO];
        let mut put = |at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        let tcp = kind == 1;
        let services = if tcp {
            XP1_GUARANTEED_DELIVERY | XP1_GUARANTEED_ORDER | XP1_GRACEFUL_CLOSE
        } else {
            XP1_CONNECTIONLESS | XP1_MESSAGE_ORIENTED | XP1_SUPPORT_BROADCAST | XP1_SUPPORT_MULTIPOINT
        };
        put(0, services | XP1_IFS_HANDLES);
        put(16, PFL_MATCHES_PROTOCOL_ZERO);
        put(36, 1001 + i as u32); // dwCatalogEntryId
        put(40, 1); // ProtocolChain.ChainLen: Basisprotokoll
        put(72, 2); // iVersion
        put(76, family);
        put(80, addr_len); // iMaxSockAddr
        put(84, addr_len); // iMinSockAddr
        put(88, kind);
        put(92, protocol);
        put(108, if tcp { 0 } else { 65507 }); // dwMessageSize, 0 = Datenstrom
        for (at, c) in (116..).step_by(2).zip(name.encode_utf16()) {
            b[at..at + 2].copy_from_slice(&c.to_le_bytes());
        }
        b
    };
    kinds.iter().enumerate().map(entry).collect()
}

/// `wanted`: mit 0 beendete Liste der Protokollnummern oder NULL für alle
unsafe extern "win64" fn WSAEnumProtocolsW(wanted: *const i32, out: *mut u8, len: *mut u32) -> i32 {
    if len.is_null() {
        WSASetLastError(WSAEFAULT);
        return SOCKET_ERROR;
    }
    let mut list = protocols();
    if !wanted.is_null() {
        let ids: Vec<i32> = (0..).map(|i| wanted.add(i).read_unaligned()).take_while(|&p| p != 0).collect();
        list.retain(|b| ids.contains(&i32::from_le_bytes([b[92], b[93], b[94], b[95]])));
    }
    let need = (list.len() * INFO) as u32;
    let room = len.read_unaligned();
    len.write_unaligned(need);
    if room < need || out.is_null() {
        WSASetLastError(WSAENOBUFS);
        return SOCKET_ERROR;
    }
    for (i, b) in list.iter().enumerate() {
        std::ptr::copy_nonoverlapping(b.as_ptr(), out.add(i * INFO), INFO);
    }
    list.len() as i32
}

fn fail(code: i32) -> i32 {
    WSASetLastError(code);
    SOCKET_ERROR
}
extern "win64" fn WSALookupServiceBeginW(_query: usize, _flags: u32, _handle: usize) -> i32 {
    fail(WSASERVICE_NOT_FOUND)
}
extern "win64" fn WSALookupServiceNextW(_handle: usize, _flags: u32, _len: usize, _results: usize) -> i32 {
    fail(WSA_INVALID_HANDLE)
}
extern "win64" fn WSALookupServiceEnd(_handle: usize) -> i32 {
    fail(WSA_INVALID_HANDLE)
}
extern "win64" fn WSASetServiceW(_info: usize, _operation: u32, _flags: u32) -> i32 {
    fail(WSASERVICE_NOT_FOUND)
}
extern "win64" fn WSADuplicateSocketW(_socket: usize, _process: u32, _info: usize) -> i32 {
    fail(WSAEOPNOTSUPP)
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![WSAEnumProtocolsW, WSALookupServiceBeginW, WSALookupServiceNextW, WSALookupServiceEnd, WSASetServiceW, WSADuplicateSocketW,]
}
