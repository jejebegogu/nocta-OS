#![allow(non_snake_case)]
//! Windows-Bestandteile, die es in Nocta nicht gibt, mit den dafür vorgesehenen Fehlercodes.
//!
//! Viele Programme binden diese DLLs fest ein und weichen aus, wenn ihr erster Aufruf scheitert.
//! Jede Funktion hier sagt die Wahrheit: Direct3D „nicht unterstützt“, keine Bedienungshilfe hört zu (KI-PE-053).
//!
//! Quellen: Microsoft-Dokumentation „CreateDXGIFactory2“, „D3D11CreateDevice“, „DXGI_ERROR“,
//! „RoOriginateErrorW“, „UiaClientsAreListening“, „UiaLookupId“,
//! „UiaRaiseAutomationEvent“, „UiaReturnRawElementProvider“, „WcsGetDefaultColorProfile“, „GetICMProfileW“.

use crate::{teb, wow};

const DXGI_ERROR_UNSUPPORTED: i32 = 0x887A_0004_u32 as i32;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;

unsafe fn null_out(out: *mut u8) -> bool {
    if !out.is_null() {
        wow::put_ptr(out, 0);
    }
    !out.is_null()
}

// ---- Direct3D: nur Vulkan ist da (D-062) ----------------------------------------------------------

unsafe extern "win64" fn CreateDXGIFactory(_iid: usize, out: *mut u8) -> i32 {
    null_out(out);
    DXGI_ERROR_UNSUPPORTED
}
unsafe extern "win64" fn CreateDXGIFactory1(_iid: usize, out: *mut u8) -> i32 {
    null_out(out);
    DXGI_ERROR_UNSUPPORTED
}
unsafe extern "win64" fn CreateDXGIFactory2(_flags: u32, _iid: usize, out: *mut u8) -> i32 {
    null_out(out);
    DXGI_ERROR_UNSUPPORTED
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn D3D11CreateDevice(
    _adapter: usize,
    _driver: u32,
    _software: usize,
    _flags: u32,
    _levels: usize,
    _nlevels: u32,
    _sdk: u32,
    device: *mut u8,
    _level: usize,
    context: *mut u8,
) -> i32 {
    null_out(device);
    null_out(context);
    DXGI_ERROR_UNSUPPORTED
}

// ---- Windows-Laufzeit (WinRT) ---------------------------------------------------------------------

/// Fehlertexte für einen Debugger; ohne einen bleibt der Aufruf wirkungslos und meldet FALSE
pub(super) extern "win64" fn RoOriginateErrorW(_error: i32, _len: u32, _text: usize) -> i32 {
    0
}
pub(super) extern "win64" fn RoOriginateError(_error: i32, _text: usize) -> i32 {
    0
}
pub(super) extern "win64" fn RoOriginateLanguageException(_error: i32, _text: usize, _exception: usize) -> i32 {
    0
}
/// RO_INIT_SINGLETHREADED 0, _MULTITHREADED 1: dieselbe Zählung wie CoInitializeEx
pub(super) extern "win64" fn RoInitialize(kind: u32) -> i32 {
    super::ole32::init(if kind == 0 { 2 } else { 0 })
}
pub(super) extern "win64" fn RoUninitialize() {
    super::ole32::uninit();
}

// ---- Bedienungshilfen (UI Automation) ---------------------------------------------------------------

extern "win64" fn UiaClientsAreListening() -> i32 {
    0
}
/// 0: unbekannte Eigenschaft
extern "win64" fn UiaLookupId(_kind: i32, _guid: usize) -> i32 {
    0
}
/// Ohne Zuhörer ist ein gemeldetes Ereignis laut Dokumentation erledigt (S_OK)
extern "win64" fn UiaRaiseAutomationEvent(_provider: usize, _event: i32) -> i32 {
    0
}
extern "win64" fn UiaRaiseAutomationPropertyChangedEvent(_provider: usize, _id: i32, _old: usize, _new: usize) -> i32 {
    0
}
/// Antwort auf WM_GETOBJECT; Nocta fragt nie danach
extern "win64" fn UiaReturnRawElementProvider(_hwnd: usize, _wp: usize, _lp: usize, _provider: usize) -> isize {
    0
}
unsafe extern "win64" fn UiaHostProviderFromHwnd(_hwnd: usize, out: *mut u8) -> i32 {
    null_out(out);
    E_NOTIMPL
}
unsafe extern "win64" fn UiaGetReservedNotSupportedValue(out: *mut u8) -> i32 {
    null_out(out);
    E_NOTIMPL
}
unsafe extern "win64" fn UiaGetReservedMixedAttributeValue(out: *mut u8) -> i32 {
    null_out(out);
    E_NOTIMPL
}

extern "win64" fn UiaRaiseStructureChangedEvent(_provider: usize, _kind: u32, _runtime_id: usize, _n: i32) -> i32 {
    0
}
extern "win64" fn UiaDisconnectAllProviders() -> i32 {
    0
}

// ---- Bedienungshilfen (oleacc): niemand fragt ab, was in einem Fenster steht ----------------------------

unsafe extern "win64" fn CreateStdAccessibleObject(_hwnd: usize, _id: i32, _iid: usize, out: *mut u8) -> i32 {
    null_out(out);
    E_NOTIMPL
}
unsafe extern "win64" fn AccessibleObjectFromWindow(_hwnd: usize, _id: u32, _iid: usize, out: *mut u8) -> i32 {
    null_out(out);
    E_NOTIMPL
}
unsafe extern "win64" fn AccessibleChildren(_parent: usize, _start: i32, _n: i32, _out: usize, got: *mut i32) -> i32 {
    if !got.is_null() {
        got.write_unaligned(0);
    }
    E_NOTIMPL
}
unsafe extern "win64" fn WindowFromAccessibleObject(_object: usize, out: *mut u8) -> i32 {
    null_out(out);
    E_NOTIMPL
}
/// Antwort auf WM_GETOBJECT; ein Fehlercode heißt „kein Objekt“
extern "win64" fn LresultFromObject(_iid: usize, _wp: usize, _object: usize) -> isize {
    E_NOTIMPL as isize
}

// ---- Sicherheitszonen des Internet Explorers -----------------------------------------------------------

/// Schalter der eingebetteten Browser-Komponente für dieses Programm (INTERNETFEATURELIST). Nocta merkt sie nur; Chromium
/// hat seine eigenen Schutzregeln.
static FEATURES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
const FEATURE_COUNT: u32 = 28;
const E_FAIL: i32 = 0x8000_4005_u32 as i32;
extern "win64" fn CoInternetSetFeatureEnabled(feature: u32, _flags: u32, on: i32) -> i32 {
    use std::sync::atomic::Ordering::SeqCst;
    if feature >= FEATURE_COUNT {
        return E_FAIL;
    }
    let bit = 1 << feature;
    if on != 0 {
        FEATURES.fetch_or(bit, SeqCst);
    } else {
        FEATURES.fetch_and(!bit, SeqCst);
    }
    0
}
/// S_OK: an, S_FALSE: aus
extern "win64" fn CoInternetIsFeatureEnabled(feature: u32, _flags: u32) -> i32 {
    if feature >= FEATURE_COUNT {
        return E_FAIL;
    }
    (FEATURES.load(std::sync::atomic::Ordering::SeqCst) >> feature & 1 ^ 1) as i32
}

unsafe extern "win64" fn CoInternetCreateSecurityManager(_provider: usize, out: *mut u8, _reserved: u32) -> i32 {
    null_out(out);
    E_NOTIMPL
}

// ---- Verbunddokumente und Monikernamen (KI-PE-073) ---------------------------------------------------------

unsafe extern "win64" fn OleLoad(_storage: usize, _iid: usize, _site: usize, out: *mut u8) -> i32 {
    null_out(out);
    E_NOTIMPL
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn OleCreateLinkEx(
    _source: usize,
    _iid: usize,
    _flags: u32,
    _render: u32,
    _n: u32,
    _advise: usize,
    _formats: usize,
    _sink: usize,
    _connection: usize,
    _site: usize,
    _storage: usize,
    out: *mut u8,
) -> i32 {
    null_out(out);
    E_NOTIMPL
}
unsafe extern "win64" fn MkParseDisplayName(_context: usize, _name: *const u16, eaten: *mut u32, out: *mut u8) -> i32 {
    if !eaten.is_null() {
        eaten.write_unaligned(0);
    }
    null_out(out);
    E_NOTIMPL
}
unsafe extern "win64" fn MkParseDisplayNameEx(context: usize, name: *const u16, eaten: *mut u32, out: *mut u8) -> i32 {
    MkParseDisplayName(context, name, eaten, out)
}

// ---- Leistungszähler -----------------------------------------------------------------------------------

unsafe extern "win64" fn PdhOpenQueryW(_source: usize, _user: usize, out: *mut u8) -> u32 {
    const PDH_CSTATUS_NO_MACHINE: u32 = 0x8000_07D0;
    null_out(out);
    PDH_CSTATUS_NO_MACHINE
}
/// Es gibt keine offenen Abfragen: jedes Handle ist ungültig
const PDH_INVALID_HANDLE: u32 = 0xC000_0BBC;
extern "win64" fn PdhAddEnglishCounterW(_query: usize, _path: usize, _user: usize, _counter: usize) -> u32 {
    PDH_INVALID_HANDLE
}
extern "win64" fn PdhCollectQueryData(_query: usize) -> u32 {
    PDH_INVALID_HANDLE
}
extern "win64" fn PdhGetFormattedCounterValue(_counter: usize, _format: u32, _kind: usize, _value: usize) -> u32 {
    PDH_INVALID_HANDLE
}
extern "win64" fn PdhRemoveCounter(_counter: usize) -> u32 {
    PDH_INVALID_HANDLE
}
unsafe extern "win64" fn PdhOpenQueryA(source: usize, user: usize, out: *mut u8) -> u32 {
    PdhOpenQueryW(source, user, out)
}
extern "win64" fn PdhEnumObjectsW(_source: usize, _machine: usize, _list: usize, _size: usize, _detail: u32, _refresh: i32) -> u32 {
    0x8000_07D0 // PDH_CSTATUS_NO_MACHINE
}
extern "win64" fn PdhCloseQuery(_query: usize) -> u32 {
    PDH_INVALID_HANDLE
}

// ---- Farbprofile: Nocta verwaltet keine ----------------------------------------------------------------

const ERROR_FILE_NOT_FOUND: u32 = 2; // so meldet Windows „kein Profil zugeordnet“
const ERROR_PROFILE_NOT_ASSOCIATED: u32 = 2015;
const COLOR_DIR: &str = "C:\\Windows\\System32\\spool\\drivers\\color";

unsafe extern "win64" fn WcsGetUsePerUserProfiles(_device: usize, _class: u32, out: *mut i32) -> i32 {
    if !out.is_null() {
        out.write_unaligned(0);
    }
    !out.is_null() as i32
}
extern "win64" fn WcsGetDefaultColorProfileSize(_scope: u32, _device: usize, _kind: u32, _sub: u32, _id: u32, _out: usize) -> i32 {
    teb::set_last_error(ERROR_FILE_NOT_FOUND);
    0
}
extern "win64" fn WcsGetDefaultColorProfile(_scope: u32, _device: usize, _kind: u32, _sub: u32, _id: u32, _size: u32, _out: usize) -> i32 {
    teb::set_last_error(ERROR_FILE_NOT_FOUND);
    0
}
/// Größe in Byte, mit Nullzeichen
unsafe extern "win64" fn GetColorDirectoryW(_machine: usize, buf: *mut u16, size: *mut u32) -> i32 {
    if size.is_null() {
        teb::set_last_error(87);
        return 0;
    }
    let need = 2 * (COLOR_DIR.len() as u32 + 1);
    let have = size.read_unaligned();
    size.write_unaligned(need);
    if buf.is_null() || have < need {
        teb::set_last_error(122); // ERROR_INSUFFICIENT_BUFFER
        return 0;
    }
    super::fs::put_w(COLOR_DIR, buf, have / 2);
    1
}
unsafe extern "win64" fn GetICMProfileW(_hdc: usize, size: *mut u32, _buf: usize) -> i32 {
    if !size.is_null() {
        size.write_unaligned(0);
    }
    teb::set_last_error(ERROR_PROFILE_NOT_ASSOCIATED);
    0
}

/// Farbverwaltung ist für jeden Gerätekontext aus (ICM_OFF) und bleibt es
extern "win64" fn SetICMMode(_hdc: usize, mode: i32) -> i32 {
    const ICM_OFF: i32 = 1;
    const ICM_QUERY: i32 = 3;
    (mode == ICM_OFF || mode == ICM_QUERY) as i32
}

// ---- Drucken: Ohne Drucker gibt es keinen Gerätekontext dafür (KI-PE-067) ---------------------------------

const SP_ERROR: i32 = -1;
extern "win64" fn StartDocW(_hdc: usize, _info: usize) -> i32 {
    teb::set_last_error(6); // ERROR_INVALID_HANDLE
    SP_ERROR
}
extern "win64" fn EndDoc(_hdc: usize) -> i32 {
    SP_ERROR
}
extern "win64" fn StartPage(_hdc: usize) -> i32 {
    SP_ERROR
}
extern "win64" fn EndPage(_hdc: usize) -> i32 {
    SP_ERROR
}
extern "win64" fn AbortDoc(_hdc: usize) -> i32 {
    SP_ERROR
}

// ---- COM ----------------------------------------------------------------------------------------------

/// Übergaben zwischen Threads macht Nocta nicht über Marshaler
unsafe extern "win64" fn CoCreateFreeThreadedMarshaler(_outer: usize, out: *mut u8) -> i32 {
    null_out(out);
    E_NOTIMPL
}

macro_rules! t {
    ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
}
pub fn dxgi_exports() -> super::ExportTable {
    t![CreateDXGIFactory, CreateDXGIFactory1, CreateDXGIFactory2]
}
pub fn d3d11_exports() -> super::ExportTable {
    t![D3D11CreateDevice]
}
pub fn winrt_exports() -> super::ExportTable {
    t![RoOriginateError, RoOriginateLanguageException, RoOriginateErrorW, RoInitialize, RoUninitialize, CoCreateFreeThreadedMarshaler]
}
pub fn oleacc_exports() -> super::ExportTable {
    t![CreateStdAccessibleObject, AccessibleObjectFromWindow, AccessibleChildren, WindowFromAccessibleObject, LresultFromObject]
}
pub fn urlmon_exports() -> super::ExportTable {
    t![CoInternetCreateSecurityManager, CoInternetSetFeatureEnabled, CoInternetIsFeatureEnabled, MkParseDisplayNameEx]
}
pub fn ole_exports() -> super::ExportTable {
    t![OleLoad, OleCreateLinkEx, MkParseDisplayName]
}
pub fn pdh_exports() -> super::ExportTable {
    t![
        PdhOpenQueryW,
        PdhOpenQueryA,
        PdhRemoveCounter,
        PdhEnumObjectsW,
        PdhAddEnglishCounterW,
        PdhCollectQueryData,
        PdhGetFormattedCounterValue,
        PdhCloseQuery
    ]
}
pub fn uia_exports() -> super::ExportTable {
    t![
        UiaRaiseStructureChangedEvent,
        UiaDisconnectAllProviders,
        UiaClientsAreListening,
        UiaLookupId,
        UiaRaiseAutomationEvent,
        UiaRaiseAutomationPropertyChangedEvent,
        UiaReturnRawElementProvider,
        UiaHostProviderFromHwnd,
        UiaGetReservedNotSupportedValue,
        UiaGetReservedMixedAttributeValue,
    ]
}
pub fn mscms_exports() -> super::ExportTable {
    t![WcsGetUsePerUserProfiles, WcsGetDefaultColorProfileSize, WcsGetDefaultColorProfile, GetColorDirectoryW]
}
pub fn gdi32_exports() -> super::ExportTable {
    t![GetICMProfileW, SetICMMode, StartDocW, EndDoc, StartPage, EndPage, AbortDoc]
}
