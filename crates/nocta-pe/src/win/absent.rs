#![allow(non_snake_case)]
//! Windows-Bestandteile, die es in Nocta nicht gibt, mit den dafür vorgesehenen Fehlercodes.
//!
//! Viele Programme binden diese DLLs fest ein und weichen aus, wenn ihr erster Aufruf scheitert.
//! Jede Funktion hier sagt die Wahrheit: Direct3D „nicht unterstützt“, keine Klasse der
//! Windows-Laufzeit vorhanden, keine Bedienungshilfe hört zu (KI-PE-053).
//!
//! Quellen: Microsoft-Dokumentation „CreateDXGIFactory2“, „D3D11CreateDevice“, „DXGI_ERROR“,
//! „RoGetActivationFactory“, „RoOriginateErrorW“, „UiaClientsAreListening“, „UiaLookupId“,
//! „UiaRaiseAutomationEvent“, „UiaReturnRawElementProvider“, „WcsGetDefaultColorProfile“, „GetICMProfileW“.

use crate::{teb, wow};

const DXGI_ERROR_UNSUPPORTED: i32 = 0x887A_0004_u32 as i32;
const REGDB_E_CLASSNOTREG: i32 = 0x8004_0154_u32 as i32;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_POINTER: i32 = 0x8000_4003_u32 as i32;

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

/// Keine Klasse ist angemeldet. Programme fragen hier nach Benachrichtigungen, Teilen-Menü usw.
pub(super) unsafe extern "win64" fn RoGetActivationFactory(_class: usize, _iid: usize, out: *mut u8) -> i32 {
    if null_out(out) {
        REGDB_E_CLASSNOTREG
    } else {
        E_POINTER
    }
}
/// Fehlertexte für einen Debugger; ohne einen bleibt der Aufruf wirkungslos und meldet FALSE
pub(super) extern "win64" fn RoOriginateErrorW(_error: i32, _len: u32, _text: usize) -> i32 {
    0
}
/// RO_INIT_SINGLETHREADED bzw. _MULTITHREADED: dieselbe Zählung wie CoInitializeEx
pub(super) extern "win64" fn RoInitialize(_kind: u32) -> i32 {
    super::ole32::init()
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
    t![RoGetActivationFactory, RoOriginateErrorW, RoInitialize, RoUninitialize]
}
pub fn uia_exports() -> super::ExportTable {
    t![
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
    t![GetICMProfileW]
}
