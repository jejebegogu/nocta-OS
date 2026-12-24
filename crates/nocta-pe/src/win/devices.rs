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

// Die A-Fassungen: Ohne Geräte gibt es auch nichts umzuwandeln
extern "win64" fn SetupDiGetClassDevsA(_class: usize, _enumerator: usize, _hwnd: usize, _flags: u32) -> usize {
    EMPTY_LIST
}
extern "win64" fn SetupDiGetDeviceInterfaceDetailA(
    _list: usize,
    _interface: usize,
    _out: usize,
    _size: u32,
    _needed: usize,
    _dev: usize,
) -> i32 {
    fail(ERROR_NO_SUCH_DEVINST)
}
extern "win64" fn SetupDiGetDeviceRegistryPropertyA(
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
/// Geräteklassen, die Windows laut Doku („System-Defined Device Setup Classes“) immer kennt
fn class_guid(name: &str) -> Option<[u8; 16]> {
    let (a, b, c, d): (u32, u16, u16, [u8; 8]) = match name.to_ascii_lowercase().as_str() {
        "hidclass" => (0x745A_17A0, 0x74D3, 0x11D0, [0xB6, 0xFE, 0x00, 0xA0, 0xC9, 0x0F, 0x57, 0xDA]),
        "bluetooth" => (0xE0CB_F06C, 0xCD8B, 0x4647, [0xBB, 0x8A, 0x26, 0x3B, 0x43, 0xF0, 0xF9, 0x74]),
        n => {
            let id = match n {
                "display" => 0xE968,
                "keyboard" => 0xE96B,
                "monitor" => 0xE96E,
                "mouse" => 0xE96F,
                "media" => 0xE96C,
                "net" => 0xE972,
                "ports" => 0xE978,
                "printer" => 0xE979,
                "system" => 0xE97D,
                "usb" => return Some([0x60, 0x99, 0xFC, 0x36, 0x67, 0xC4, 0xCF, 0x11, 0x80, 0x36, 0x44, 0x45, 0x53, 0x54, 0, 0]),
                _ => return None,
            };
            (0x4D36_0000 | id, 0xE325, 0x11CE, [0xBF, 0xC1, 0x08, 0x00, 0x2B, 0xE1, 0x03, 0x18])
        }
    };
    let mut g = [0u8; 16];
    g[..4].copy_from_slice(&a.to_le_bytes());
    g[4..6].copy_from_slice(&b.to_le_bytes());
    g[6..8].copy_from_slice(&c.to_le_bytes());
    g[8..].copy_from_slice(&d);
    Some(g)
}
unsafe fn class_guids(name: Option<String>, out: *mut [u8; 16], cap: u32, needed: *mut u32) -> i32 {
    let Some(name) = name.filter(|_| !needed.is_null()) else { return fail(87) }; // ERROR_INVALID_PARAMETER
    let guid = class_guid(&name);
    needed.write_unaligned(guid.is_some() as u32);
    match guid {
        Some(_) if out.is_null() || cap == 0 => fail(122), // ERROR_INSUFFICIENT_BUFFER
        Some(g) => {
            out.write_unaligned(g);
            1
        }
        None => 1,
    }
}
unsafe extern "win64" fn SetupDiClassGuidsFromNameA(name: *const u8, out: *mut [u8; 16], cap: u32, needed: *mut u32) -> i32 {
    class_guids(super::fs::str_a(name), out, cap, needed)
}
unsafe extern "win64" fn SetupDiClassGuidsFromNameW(name: *const u16, out: *mut [u8; 16], cap: u32, needed: *mut u32) -> i32 {
    class_guids(super::fs::str_w(name), out, cap, needed)
}
extern "win64" fn SetupDiGetDeviceInstanceIdA(_list: usize, _dev: usize, _out: usize, _size: u32, _needed: usize) -> i32 {
    fail(ERROR_NO_SUCH_DEVINST)
}
extern "win64" fn SetupDiGetDeviceInstanceIdW(_list: usize, _dev: usize, _out: usize, _size: u32, _needed: usize) -> i32 {
    fail(ERROR_NO_SUCH_DEVINST)
}
extern "win64" fn CM_Locate_DevNodeA(_out: usize, _id: usize, _flags: u32) -> u32 {
    CR_NO_SUCH_DEVNODE
}
extern "win64" fn CM_Get_Device_IDA(_node: u32, _out: usize, _size: u32, _flags: u32) -> u32 {
    CR_NO_SUCH_DEVNODE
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

unsafe extern "win64" fn CM_Get_Device_Interface_List_SizeW(len: *mut u32, _class: usize, _id: usize, flags: u32) -> u32 {
    CM_Get_Device_ID_List_SizeW(len, 0, flags)
}
unsafe extern "win64" fn CM_Get_Device_Interface_ListW(_class: usize, _id: usize, out: *mut u16, len: u32, flags: u32) -> u32 {
    CM_Get_Device_ID_ListW(0, out, len, flags)
}
extern "win64" fn CM_Get_Device_Interface_PropertyW(
    _interface: usize,
    _key: usize,
    _kind: usize,
    _out: usize,
    _size: usize,
    _flags: u32,
) -> u32 {
    0x37 // CR_NO_SUCH_DEVICE_INTERFACE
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
/// Schnittstellenklasse der HID-Geräte, laut Doku fest: 4D1E55B2-F16F-11CF-88CB-001111000030
unsafe extern "win64" fn HidD_GetHidGuid(out: *mut [u8; 16]) {
    *out = [0xB2, 0x55, 0x1E, 0x4D, 0x6F, 0xF1, 0xCF, 0x11, 0x88, 0xCB, 0x00, 0x11, 0x11, 0x00, 0x00, 0x30];
}
extern "win64" fn HidD_FreePreparsedData(_data: usize) -> u8 {
    fail(ERROR_INVALID_HANDLE) as u8
}
extern "win64" fn HidP_GetCaps(_data: usize, _out: usize) -> u32 {
    0xC011_0001 // HIDP_STATUS_INVALID_PREPARSED_DATA
}
extern "win64" fn HidD_GetIndexedString(_h: usize, _index: u32, _out: usize, _size: u32) -> u8 {
    fail(ERROR_INVALID_HANDLE) as u8
}
extern "win64" fn HidD_GetManufacturerString(_h: usize, _out: usize, _size: u32) -> u8 {
    fail(ERROR_INVALID_HANDLE) as u8
}
extern "win64" fn HidD_GetProductString(_h: usize, _out: usize, _size: u32) -> u8 {
    fail(ERROR_INVALID_HANDLE) as u8
}
extern "win64" fn HidD_GetSerialNumberString(_h: usize, _out: usize, _size: u32) -> u8 {
    fail(ERROR_INVALID_HANDLE) as u8
}
extern "win64" fn HidD_SetFeature(_h: usize, _data: usize, _size: u32) -> u8 {
    fail(ERROR_INVALID_HANDLE) as u8
}
extern "win64" fn HidD_SetOutputReport(_h: usize, _data: usize, _size: u32) -> u8 {
    fail(ERROR_INVALID_HANDLE) as u8
}
extern "win64" fn HidD_SetNumInputBuffers(_h: usize, _count: u32) -> u8 {
    fail(ERROR_INVALID_HANDLE) as u8
}
extern "win64" fn WinUsb_GetAssociatedInterface(_h: usize, _index: u8, _out: usize) -> i32 {
    fail(ERROR_INVALID_HANDLE)
}
extern "win64" fn WinUsb_ReadPipe(_h: usize, _pipe: u8, _out: usize, _size: u32, _done: usize, _async: usize) -> i32 {
    fail(ERROR_INVALID_HANDLE)
}
extern "win64" fn WinUsb_WritePipe(_h: usize, _pipe: u8, _data: usize, _size: u32, _done: usize, _async: usize) -> i32 {
    fail(ERROR_INVALID_HANDLE)
}
extern "win64" fn WinUsb_SetPipePolicy(_h: usize, _pipe: u8, _policy: u32, _size: u32, _value: usize) -> i32 {
    fail(ERROR_INVALID_HANDLE)
}
extern "win64" fn WinUsb_Free(_h: usize) -> i32 {
    fail(ERROR_INVALID_HANDLE)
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
        SetupDiGetClassDevsA,
        SetupDiClassGuidsFromNameA,
        SetupDiClassGuidsFromNameW,
        SetupDiGetDeviceInterfaceDetailA,
        SetupDiGetDeviceRegistryPropertyA,
        SetupDiGetDeviceInstanceIdA,
        SetupDiGetDeviceInstanceIdW,
        CM_Locate_DevNodeA,
        CM_Get_DevNode_Status,
    ]
}
pub fn cfgmgr32_exports() -> super::ExportTable {
    t![
        CM_Locate_DevNodeW,
        CM_Locate_DevNodeA,
        CM_Get_Device_IDA,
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
        CM_Get_Device_Interface_List_SizeW,
        CM_Get_Device_Interface_ListW,
        CM_Get_Device_Interface_PropertyW,
    ]
}
pub fn bluetooth_exports() -> super::ExportTable {
    t![BluetoothFindFirstRadio, BluetoothFindRadioClose, BluetoothFindFirstDevice, BluetoothFindNextDevice, BluetoothFindDeviceClose]
}
pub fn hid_exports() -> super::ExportTable {
    t![
        HidD_GetAttributes,
        HidD_GetPreparsedData,
        HidD_GetHidGuid,
        HidD_FreePreparsedData,
        HidP_GetCaps,
        HidD_GetIndexedString,
        HidD_GetManufacturerString,
        HidD_GetProductString,
        HidD_GetSerialNumberString,
        HidD_SetFeature,
        HidD_SetOutputReport,
        HidD_SetNumInputBuffers
    ]
}
pub fn winusb_exports() -> super::ExportTable {
    t![WinUsb_Initialize, WinUsb_Free, WinUsb_GetAssociatedInterface, WinUsb_ReadPipe, WinUsb_WritePipe, WinUsb_SetPipePolicy]
}
