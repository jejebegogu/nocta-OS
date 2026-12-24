#![allow(non_snake_case)]
//! setupapi.dll, cfgmgr32.dll, hid.dll, winusb.dll, bthprops.cpl: Geräteverwaltung.
//!
//! Windows-Programme bekommen keine Geräte zu sehen: Listen sind leer, einzelne Geräte gibt es
//! nicht. Gamepads, USB und Bluetooth direkt aus Windows-Programmen fehlen damit (KI-PE-057).
//!
//! Quellen: Microsoft-Dokumentation zu SetupDiGetClassDevsW, SetupDiEnumDeviceInfo,
//! CM_Locate_DevNodeW, BluetoothFindFirstRadio, WinUsb_Initialize und den übrigen Funktionen.

use crate::teb;

const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_NO_MORE_ITEMS: u32 = 259;
const ERROR_NO_SUCH_DEVINST: u32 = 0xE000_020B;
const INVALID_HANDLE_VALUE: usize = usize::MAX;
/// Leere Geräteliste; es gibt nur diese eine
const EMPTY_LIST: usize = 0x5344_4900;
const CR_NO_SUCH_DEVNODE: u32 = 0x0D;

fn fail(e: u32) -> i32 {
    teb::set_last_error(e);
    0
}

// ---- setupapi ----------------------------------------------------------------------------------

extern "win64" fn SetupDiGetClassDevsW(_class: usize, _enumerator: usize, _hwnd: usize, _flags: u32) -> usize {
    EMPTY_LIST
}
extern "win64" fn SetupDiCreateDeviceInfoList(_class: usize, _hwnd: usize) -> usize {
    EMPTY_LIST
}
extern "win64" fn SetupDiDestroyDeviceInfoList(h: usize) -> i32 {
    if h == EMPTY_LIST {
        1
    } else {
        fail(ERROR_INVALID_HANDLE)
    }
}
extern "win64" fn SetupDiEnumDeviceInfo(_list: usize, _i: u32, _out: usize) -> i32 {
    fail(ERROR_NO_MORE_ITEMS)
}
extern "win64" fn SetupDiEnumDeviceInterfaces(_list: usize, _dev: usize, _class: usize, _i: u32, _out: usize) -> i32 {
    fail(ERROR_NO_MORE_ITEMS)
}
extern "win64" fn SetupDiGetDeviceInterfaceDetailW(
    _list: usize,
    _interface: usize,
    _out: usize,
    _size: u32,
    _needed: usize,
    _dev: usize,
) -> i32 {
    fail(ERROR_NO_SUCH_DEVINST)
}
extern "win64" fn SetupDiGetDeviceRegistryPropertyW(
    _list: usize,
    _dev: usize,
    _property: u32,
    _kind: usize,
    _out: usize,
    _size: u32,
    _needed: usize,
) -> i32 {
    fail(ERROR_NO_SUCH_DEVINST)
}
extern "win64" fn SetupDiGetDevicePropertyW(
    _list: usize,
    _dev: usize,
    _key: usize,
    _kind: usize,
    _out: usize,
    _size: u32,
    _needed: usize,
    _flags: u32,
) -> i32 {
    fail(ERROR_NO_SUCH_DEVINST)
}
extern "win64" fn SetupDiOpenDevRegKey(_list: usize, _dev: usize, _scope: u32, _profile: u32, _kind: u32, _access: u32) -> usize {
    fail(ERROR_NO_SUCH_DEVINST);
    INVALID_HANDLE_VALUE
}
extern "win64" fn SetupDiOpenDeviceInfoW(_list: usize, _id: usize, _hwnd: usize, _flags: u32, _out: usize) -> i32 {
    fail(ERROR_NO_SUCH_DEVINST)
}
extern "win64" fn SetupDiOpenDeviceInterfaceW(_list: usize, _path: usize, _flags: u32, _out: usize) -> i32 {
    fail(ERROR_NO_SUCH_DEVINST)
}

// ---- cfgmgr32 ----------------------------------------------------------------------------------

extern "win64" fn CM_Locate_DevNodeW(_out: usize, _id: usize, _flags: u32) -> u32 {
    CR_NO_SUCH_DEVNODE
}
extern "win64" fn CM_Get_Parent(_out: usize, _node: u32, _flags: u32) -> u32 {
    CR_NO_SUCH_DEVNODE
}
extern "win64" fn CM_Get_Child(_out: usize, _node: u32, _flags: u32) -> u32 {
    CR_NO_SUCH_DEVNODE
}
extern "win64" fn CM_Get_Sibling(_out: usize, _node: u32, _flags: u32) -> u32 {
    CR_NO_SUCH_DEVNODE
}
extern "win64" fn CM_Get_DevNode_PropertyW(_node: u32, _key: usize, _kind: usize, _out: usize, _size: usize, _flags: u32) -> u32 {
    CR_NO_SUCH_DEVNODE
}
extern "win64" fn CM_Get_DevNode_Registry_PropertyW(
    _node: u32,
    _property: u32,
    _kind: usize,
    _out: usize,
    _size: usize,
    _flags: u32,
) -> u32 {
    CR_NO_SUCH_DEVNODE
}
extern "win64" fn CM_Get_DevNode_Status(_status: usize, _problem: usize, _node: u32, _flags: u32) -> u32 {
    CR_NO_SUCH_DEVNODE
}
extern "win64" fn CM_Get_Device_IDW(_node: u32, _out: usize, _len: u32, _flags: u32) -> u32 {
    CR_NO_SUCH_DEVNODE
}
extern "win64" fn CM_Open_DevNode_Key(_node: u32, _access: u32, _profile: u32, _mode: u32, _out: usize, _flags: u32) -> u32 {
    CR_NO_SUCH_DEVNODE
}
/// Leere Liste: nur das Nullzeichen am Ende
unsafe extern "win64" fn CM_Get_Device_ID_List_SizeW(len: *mut u32, _filter: usize, _flags: u32) -> u32 {
    if len.is_null() {
        return 3; // CR_INVALID_POINTER
    }
    len.write_unaligned(1);
    0
}
unsafe extern "win64" fn CM_Get_Device_ID_ListW(_filter: usize, out: *mut u16, len: u32, _flags: u32) -> u32 {
    if out.is_null() || len == 0 {
        return 3;
    }
    out.write_unaligned(0);
    0
}

// ---- Bluetooth ---------------------------------------------------------------------------------

extern "win64" fn BluetoothFindFirstRadio(_params: usize, _radio: usize) -> usize {
    fail(ERROR_NO_MORE_ITEMS) as usize
}
extern "win64" fn BluetoothFindRadioClose(_h: usize) -> i32 {
    fail(ERROR_INVALID_HANDLE)
}
extern "win64" fn BluetoothFindFirstDevice(_params: usize, _info: usize) -> usize {
    fail(ERROR_NO_MORE_ITEMS) as usize
}
extern "win64" fn BluetoothFindNextDevice(_h: usize, _info: usize) -> i32 {
    fail(ERROR_NO_MORE_ITEMS)
}
extern "win64" fn BluetoothFindDeviceClose(_h: usize) -> i32 {
    fail(ERROR_INVALID_HANDLE)
}

// ---- hid, winusb -------------------------------------------------------------------------------

extern "win64" fn HidD_GetAttributes(_h: usize, _out: usize) -> u8 {
    fail(ERROR_INVALID_HANDLE) as u8
}
extern "win64" fn HidD_GetPreparsedData(_h: usize, _out: usize) -> u8 {
    fail(ERROR_INVALID_HANDLE) as u8
}
extern "win64" fn WinUsb_Initialize(_device: usize, _out: usize) -> i32 {
    fail(ERROR_INVALID_HANDLE)
}

macro_rules! t {
    ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
}
pub fn setupapi_exports() -> super::ExportTable {
    t![
        SetupDiGetClassDevsW,
        SetupDiCreateDeviceInfoList,
        SetupDiDestroyDeviceInfoList,
        SetupDiEnumDeviceInfo,
        SetupDiEnumDeviceInterfaces,
        SetupDiGetDeviceInterfaceDetailW,
        SetupDiGetDeviceRegistryPropertyW,
        SetupDiGetDevicePropertyW,
        SetupDiOpenDevRegKey,
        SetupDiOpenDeviceInfoW,
        SetupDiOpenDeviceInterfaceW,
    ]
}
pub fn cfgmgr32_exports() -> super::ExportTable {
    t![
        CM_Locate_DevNodeW,
        CM_Get_Parent,
        CM_Get_Child,
        CM_Get_Sibling,
        CM_Get_DevNode_PropertyW,
        CM_Get_DevNode_Registry_PropertyW,
        CM_Get_DevNode_Status,
        CM_Get_Device_IDW,
        CM_Open_DevNode_Key,
        CM_Get_Device_ID_List_SizeW,
        CM_Get_Device_ID_ListW,
    ]
}
pub fn bluetooth_exports() -> super::ExportTable {
    t![BluetoothFindFirstRadio, BluetoothFindRadioClose, BluetoothFindFirstDevice, BluetoothFindNextDevice, BluetoothFindDeviceClose]
}
pub fn hid_exports() -> super::ExportTable {
    t![HidD_GetAttributes, HidD_GetPreparsedData]
}
pub fn winusb_exports() -> super::ExportTable {
    t![WinUsb_Initialize]
}
