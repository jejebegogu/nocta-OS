//! IDispatch für eingebaute COM-Objekte: Die Schnittstelle ist da, Aufrufe über Namen gibt es nicht.
//!
//! Quelle: Microsoft-Dokumentation „IDispatch“ (GetTypeInfoCount, GetTypeInfo, GetIDsOfNames, Invoke).
//! Skripte brauchen dafür Typbibliotheken, die Nocta nicht mitbringt (KI-PE-031). Programme rufen die
//! Methoden der Schnittstelle unmittelbar auf.

use super::gfx::com::*;

pub const IDISPATCH: Iid = guid(0x2_0400, 0, 0, 0xc000_0000_0000_0046);
const DISP_E_MEMBERNOTFOUND: HResult = 0x8002_0003_u32 as i32;
const DISP_E_UNKNOWNNAME: HResult = 0x8002_0006_u32 as i32;
const DISP_E_BADINDEX: HResult = 0x8002_000B_u32 as i32;

pub unsafe extern "win64" fn type_info_count(_: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write_unaligned(0);
    S_OK
}
pub unsafe extern "win64" fn type_info(_: usize, _index: u32, _lcid: u32, out: *mut u8) -> HResult {
    fail(out, DISP_E_BADINDEX)
}
pub unsafe extern "win64" fn ids_of_names(_: usize, _iid: usize, _names: usize, n: u32, _lcid: u32, out: *mut i32) -> HResult {
    if !out.is_null() {
        (0..n as usize).for_each(|i| out.add(i).write_unaligned(-1)); // DISPID_UNKNOWN
    }
    DISP_E_UNKNOWNNAME
}
#[allow(clippy::too_many_arguments)]
pub extern "win64" fn invoke(_: usize, _id: i32, _iid: usize, _l: u32, _f: u32, _p: usize, _r: usize, _e: usize, _a: usize) -> HResult {
    DISP_E_MEMBERNOTFOUND
}

/// Schnittstelle, die auf IDispatch aufbaut
macro_rules! dual {
    ($name:ident, [$($iid:expr),*], { $($f:expr => $a:literal),* $(,)? }) => {
        $crate::win::gfx::com::interface!($name, [$($iid,)* $crate::win::dispatch::IDISPATCH], {
            $crate::win::dispatch::type_info_count => b"ww", $crate::win::dispatch::type_info => b"wwww",
            $crate::win::dispatch::ids_of_names => b"wwwwww", $crate::win::dispatch::invoke => b"wwwwwwwww",
            $($f => $a,)*
        });
    };
}
pub(crate) use dual;
