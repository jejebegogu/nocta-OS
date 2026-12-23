#![allow(non_snake_case)]
//! advapi32.dll: Ereignisablaufverfolgung (ETW) und Ereignisprotokoll.
//!
//! Quellen: Microsoft-Dokumentation „EventRegister“, „EventWriteTransfer“, „RegisterEventSourceW“,
//! „ReportEventW“. Ein ETW-Anbieter meldet sich an und erfährt, ob jemand zuhört; auf Nocta hört
//! nie jemand zu, die Funktionen verhalten sich also wie Windows ohne laufende Aufzeichnung.
//! Einträge ins Ereignisprotokoll gehen an das Systemprotokoll (syslog/journald).

use super::fs::str_w;
use crate::{teb, wow};
use std::collections::HashMap;
use std::sync::Mutex;

const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INVALID_PARAMETER: u32 = 87;

unsafe extern "win64" fn EventRegister(_guid: usize, _callback: usize, _ctx: usize, out: *mut u64) -> u32 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    if out.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    out.write_unaligned(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    0
}
extern "win64" fn EventUnregister(_h: u64) -> u32 {
    0
}
extern "win64" fn EventSetInformation(_h: u64, _class: u32, _info: usize, _len: u32) -> u32 {
    0
}
extern "win64" fn EventWriteTransfer(_h: u64, _desc: usize, _a: usize, _r: usize, _n: u32, _data: usize) -> u32 {
    0 // keine Sitzung: wird verworfen
}

/// Handle → Name der Quelle
static SOURCES: Mutex<Option<HashMap<usize, String>>> = Mutex::new(None);

unsafe extern "win64" fn RegisterEventSourceW(_server: *const u16, source: *const u16) -> usize {
    let Some(s) = str_w(source) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let mut g = SOURCES.lock().unwrap();
    let m = g.get_or_insert_with(HashMap::new);
    let h = 0x4556_0000 + (m.len() + 1) * 4;
    m.insert(h, s);
    h
}
extern "win64" fn DeregisterEventSource(h: usize) -> i32 {
    if SOURCES.lock().unwrap().as_mut().and_then(|m| m.remove(&h)).is_none() {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return 0;
    }
    1
}
/// Typ: 1 Fehler, 2 Warnung, sonst Information
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn ReportEventW(
    h: usize,
    ty: u16,
    _category: u16,
    id: u32,
    _sid: usize,
    n: u16,
    _data_len: u32,
    strings: *const u8,
    _data: usize,
) -> i32 {
    let Some(src) = SOURCES.lock().unwrap().as_ref().and_then(|m| m.get(&h).cloned()) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return 0;
    };
    let ps = wow::ptr_size();
    let text: Vec<String> =
        (0..n as usize).filter(|_| !strings.is_null()).filter_map(|i| str_w(wow::get_ptr(strings.add(i * ps)) as *const u16)).collect();
    let line = std::ffi::CString::new(format!("{src}[{id}]: {}", text.join(" ")).replace('\0', " ")).unwrap_or_default();
    let prio = match ty {
        1 => libc::LOG_ERR,
        2 => libc::LOG_WARNING,
        _ => libc::LOG_INFO,
    };
    libc::syslog(prio | libc::LOG_USER, c"%s".as_ptr(), line.as_ptr());
    1
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![EventRegister, EventUnregister, EventSetInformation, EventWriteTransfer, RegisterEventSourceW, DeregisterEventSource, ReportEventW,]
}
