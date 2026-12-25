#![allow(non_snake_case)]
//! advapi32.dll: Ereignisablaufverfolgung (ETW) und Ereignisprotokoll.
//!
//! Quellen: Microsoft-Dokumentation „EventRegister“, „EventWriteTransfer“, „RegisterEventSourceW“,
//! „ReportEventW“. Ein ETW-Anbieter meldet sich an und erfährt, ob jemand zuhört; auf Nocta hört
//! nie jemand zu, die Funktionen verhalten sich also wie Windows ohne laufende Aufzeichnung.
//! Einträge ins Ereignisprotokoll gehen an das Systemprotokoll (syslog/journald).

use super::fs::{str_a, str_w};
use crate::{teb, wow};
use std::collections::HashMap;
use std::sync::Mutex;

const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_CALL_NOT_IMPLEMENTED: u32 = 120;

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
/// Niemand hört Ereignissen zu, also ist kein Anbieter eingeschaltet
extern "win64" fn EventProviderEnabled(_h: u64, _level: u8, _keyword: u64) -> u8 {
    0
}
extern "win64" fn EventWriteTransfer(_h: u64, _desc: usize, _a: usize, _r: usize, _n: u32, _data: usize) -> u32 {
    0 // keine Sitzung: wird verworfen
}

extern "win64" fn EventWrite(_h: u64, _desc: usize, _n: u32, _data: usize) -> u32 {
    0 // wie EventWriteTransfer
}

/// Handle → Name der Quelle
static SOURCES: Mutex<Option<HashMap<usize, String>>> = Mutex::new(None);

unsafe extern "win64" fn RegisterEventSourceW(_server: *const u16, source: *const u16) -> usize {
    register(str_w(source))
}
unsafe extern "win64" fn RegisterEventSourceA(_server: *const u8, source: *const u8) -> usize {
    register(str_a(source))
}
/// Lesen geht nicht: Einträge liegen im Protokoll des Systems, nicht im Format von Windows
extern "win64" fn OpenEventLogW(_server: usize, _source: usize) -> usize {
    teb::set_last_error(ERROR_CALL_NOT_IMPLEMENTED);
    0
}
extern "win64" fn OpenEventLogA(_server: usize, _source: usize) -> usize {
    teb::set_last_error(ERROR_CALL_NOT_IMPLEMENTED);
    0
}
fn register(source: Option<String>) -> usize {
    let Some(s) = source else {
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
    report(h, ty, id, texts(n, strings, |p| str_w(p as *const u16)))
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn ReportEventA(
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
    report(h, ty, id, texts(n, strings, |p| str_a(p as *const u8)))
}
/// Feld aus `n` Textzeigern des Programms
unsafe fn texts(n: u16, strings: *const u8, read: impl Fn(usize) -> Option<String>) -> Vec<String> {
    let ps = wow::ptr_size();
    (0..n as usize).filter(|_| !strings.is_null()).filter_map(|i| read(wow::get_ptr(strings.add(i * ps)))).collect()
}
/// Typ: 1 Fehler, 2 Warnung, sonst Information
fn report(h: usize, ty: u16, id: u32, text: Vec<String>) -> i32 {
    let Some(src) = SOURCES.lock().unwrap().as_ref().and_then(|m| m.get(&h).cloned()) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return 0;
    };
    let line = std::ffi::CString::new(format!("{src}[{id}]: {}", text.join(" ")).replace('\0', " ")).unwrap_or_default();
    let prio = match ty {
        1 => libc::LOG_ERR,
        2 => libc::LOG_WARNING,
        _ => libc::LOG_INFO,
    };
    // SAFETY: beide Texte sind nullterminiert, das Format erwartet genau einen
    unsafe { libc::syslog(prio | libc::LOG_USER, c"%s".as_ptr(), line.as_ptr()) };
    1
}

// ---- Ereignisablaufverfolgung (ETW) ---------------------------------------------------------------
//
// Sitzungen, die den Kernel oder andere Programme beobachten, gibt es in Nocta nicht.

extern "win64" fn StartTraceA(_out: usize, _name: usize, _properties: usize) -> u32 {
    5 // ERROR_ACCESS_DENIED
}
extern "win64" fn StartTraceW(_out: usize, _name: usize, _properties: usize) -> u32 {
    5
}
extern "win64" fn EnableTrace(_on: u32, _flags: u32, _level: u32, _guid: usize, _session: u64) -> u32 {
    87 // ERROR_INVALID_PARAMETER
}
extern "win64" fn OpenTraceA(_file: usize) -> u64 {
    teb::set_last_error(4201); // ERROR_WMI_INSTANCE_NOT_FOUND
    if crate::wow::active() {
        u32::MAX as u64
    } else {
        u64::MAX
    }
}
extern "win64" fn ProcessTrace(_handles: usize, _n: u32, _from: usize, _to: usize) -> u32 {
    6 // ERROR_INVALID_HANDLE
}
extern "win64" fn CloseTrace(_h: u64) -> u32 {
    6
}
/// Mit dieser Funktion räumen Programme Reste eines früheren Laufs weg
extern "win64" fn StopTraceA(_session: u64, _name: usize, _properties: usize) -> u32 {
    4201
}
extern "win64" fn StopTraceW(_session: u64, _name: usize, _properties: usize) -> u32 {
    4201
}

// Klassische Anbieter (vor Vista): Sie melden sich an und werden erst gerufen, wenn eine Sitzung sie
// einschaltet. Ohne Sitzungen bleibt es bei der Anmeldung, wie auf einem Windows ohne Aufzeichnung.

static CLASSIC: Mutex<Vec<u64>> = Mutex::new(Vec::new());

unsafe fn register_classic(callback: usize, guid: usize, out: *mut u64) -> u32 {
    if callback == 0 || guid == 0 || out.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x1_0000);
    let h = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    CLASSIC.lock().unwrap().push(h);
    out.write_unaligned(h);
    0
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn RegisterTraceGuidsW(
    callback: usize,
    _ctx: usize,
    guid: usize,
    _n: u32,
    _classes: usize,
    _mof_path: usize,
    _mof_name: usize,
    out: *mut u64,
) -> u32 {
    register_classic(callback, guid, out)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn RegisterTraceGuidsA(
    callback: usize,
    _ctx: usize,
    guid: usize,
    _n: u32,
    _classes: usize,
    _mof_path: usize,
    _mof_name: usize,
    out: *mut u64,
) -> u32 {
    register_classic(callback, guid, out)
}
extern "win64" fn UnregisterTraceGuids(h: u64) -> u32 {
    let mut g = CLASSIC.lock().unwrap();
    match g.iter().position(|x| *x == h) {
        Some(i) => {
            g.swap_remove(i);
            0
        }
        None => ERROR_INVALID_PARAMETER,
    }
}
/// Nur im Rückruf einer Sitzung gültig, und Sitzungen gibt es nicht
extern "win64" fn GetTraceLoggerHandle(_buffer: usize) -> u64 {
    teb::set_last_error(ERROR_INVALID_PARAMETER);
    if wow::active() {
        u32::MAX as u64
    } else {
        u64::MAX
    }
}
extern "win64" fn GetTraceEnableLevel(_session: u64) -> u8 {
    teb::set_last_error(ERROR_INVALID_HANDLE);
    0
}
extern "win64" fn GetTraceEnableFlags(_session: u64) -> u32 {
    teb::set_last_error(ERROR_INVALID_HANDLE);
    0
}
extern "win64" fn TraceEvent(_session: u64, _event: usize) -> u32 {
    ERROR_INVALID_HANDLE
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        EventRegister,
        EventUnregister,
        EventSetInformation,
        EventWrite,
        EventWriteTransfer,
        EventProviderEnabled,
        RegisterEventSourceA,
        OpenEventLogW,
        OpenEventLogA,
        ReportEventA,
        RegisterEventSourceW,
        DeregisterEventSource,
        ReportEventW,
        StartTraceA,
        StartTraceW,
        EnableTrace,
        OpenTraceA,
        ProcessTrace,
        CloseTrace,
        StopTraceA,
        StopTraceW,
        RegisterTraceGuidsA,
        RegisterTraceGuidsW,
        UnregisterTraceGuids,
        GetTraceLoggerHandle,
        GetTraceEnableLevel,
        GetTraceEnableFlags,
        TraceEvent
    ]
}
