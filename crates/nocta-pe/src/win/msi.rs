#![allow(non_snake_case)]
//! msi.dll: Abfragen der Windows-Installer-Datenbank.
//!
//! Quellen: Microsoft-Dokumentation „MsiEnumRelatedProductsW“, „MsiEnumProductsW“,
//! „MsiQueryProductStateW“.
//! Nocta hat keine Windows-Installer-Datenbank und kann MSI-Pakete nicht installieren
//! (KI-PE-039). Die Abfragen antworten deshalb wahrheitsgemäß „keine Produkte“:
//! ERROR_NO_MORE_ITEMS bzw. INSTALLSTATE_UNKNOWN. Installieren (MsiInstallProduct) gibt es nicht.

const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_NO_MORE_ITEMS: u32 = 259;
const INSTALLSTATE_INVALIDARG: i32 = -2;
const INSTALLSTATE_UNKNOWN: i32 = -1;

fn enum_related(code: usize, reserved: u32, buf: usize) -> u32 {
    if code == 0 || reserved != 0 || buf == 0 {
        return ERROR_INVALID_PARAMETER;
    }
    ERROR_NO_MORE_ITEMS
}

extern "win64" fn MsiEnumRelatedProductsW(code: *const u16, reserved: u32, _index: u32, buf: *mut u16) -> u32 {
    enum_related(code as usize, reserved, buf as usize)
}

extern "win64" fn MsiEnumRelatedProductsA(code: *const u8, reserved: u32, _index: u32, buf: *mut u8) -> u32 {
    enum_related(code as usize, reserved, buf as usize)
}

extern "win64" fn MsiEnumProductsW(_index: u32, buf: *mut u16) -> u32 {
    if buf.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    ERROR_NO_MORE_ITEMS
}

extern "win64" fn MsiEnumProductsA(_index: u32, buf: *mut u8) -> u32 {
    if buf.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    ERROR_NO_MORE_ITEMS
}

extern "win64" fn MsiQueryProductStateW(code: *const u16) -> i32 {
    if code.is_null() {
        return INSTALLSTATE_INVALIDARG;
    }
    INSTALLSTATE_UNKNOWN
}

extern "win64" fn MsiQueryProductStateA(code: *const u8) -> i32 {
    if code.is_null() {
        return INSTALLSTATE_INVALIDARG;
    }
    INSTALLSTATE_UNKNOWN
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![MsiEnumRelatedProductsW, MsiEnumRelatedProductsA, MsiEnumProductsW, MsiEnumProductsA, MsiQueryProductStateW, MsiQueryProductStateA]
}
