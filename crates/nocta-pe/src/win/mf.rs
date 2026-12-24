#![allow(non_snake_case)]
//! mfplat.dll: Media Foundation gibt es nicht.
//!
//! Quellen: Microsoft-Dokumentation „MFStartup“, „MFShutdown“. MFStartup muss vor allem anderen
//! gelingen; mit E_NOTIMPL wissen Programme, dass sie ohne auskommen müssen, wie unter „Windows N“
//! (KI-PE-069).

extern "win64" fn MFStartup(_version: u32, _flags: u32) -> i32 {
    0x8000_4001_u32 as i32 // E_NOTIMPL
}
extern "win64" fn MFShutdown() -> i32 {
    0xC00D_36B0_u32 as i32 // MF_E_PLATFORM_NOT_INITIALIZED
}

pub fn exports() -> super::ExportTable {
    vec![("MFStartup", MFStartup as *const () as usize), ("MFShutdown", MFShutdown as *const () as usize)]
}
