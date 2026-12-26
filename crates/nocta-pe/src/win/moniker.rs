#![allow(non_snake_case)]
//! ole32: Objektkennungen für Teile eines Dokuments (Item Moniker).
//!
//! Quellen: Microsoft-Dokumentation „CreateItemMoniker“ und die Abschnitte „Item moniker“ bei den
//! Methoden von „IMoniker“; Reihenfolge der Methoden und Fehlerzahlen aus den Windows-Metadaten von
//! Microsoft.
//! Programme melden sich damit in der Tabelle der laufenden Objekte an (rot.rs). Zusammengesetzte
//! Kennungen gibt es nicht, alles mit einem Moniker links davon meldet daher E_NOTIMPL (KI-PE-079).

use super::gfx::com::*;
use super::{ole32, rot, wstr_len};
use crate::wow;

const IPERSIST: Iid = guid(0x10c, 0, 0, 0xc000_0000_0000_0046);
const IPERSIST_STREAM: Iid = guid(0x109, 0, 0, 0xc000_0000_0000_0046);
const IMONIKER: Iid = guid(0xf, 0, 0, 0xc000_0000_0000_0046);
const CLSID_ITEM: Iid = guid(0x304, 0, 0, 0xc000_0000_0000_0046);
const MK_S_REDUCED_TO_SELF: HResult = 0x0004_01E2;
const MK_S_US: HResult = 0x0004_01E6;
const MK_E_NOTBINDABLE: HResult = 0x8004_01E8_u32 as i32;
const MK_E_NOPREFIX: HResult = 0x8004_01EE_u32 as i32;
const MKSYS_ITEMMONIKER: u32 = 4;

struct Item {
    delimiter: Vec<u16>,
    name: Vec<u16>,
}
impl Item {
    fn shown(&self) -> Vec<u16> {
        [&self.delimiter[..], &self.name].concat()
    }
    /// Zum Vergleichen: Groß- und Kleinschreibung zählt nicht
    fn folded(&self) -> String {
        String::from_utf16_lossy(&self.shown()).to_uppercase()
    }
}
impl Class for Item {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&ITEM] }
    }
}
interface!(ITEM, [IMONIKER, IPERSIST_STREAM, IPERSIST], {
    class_id => b"ww", is_dirty => b"w", from_stream => b"ww", to_stream => b"www", stream_size => b"ww",
    bind_part => b"wwwww", bind_part => b"wwwww", reduce => b"wwwww", compose => b"wwww", parts => b"www", is_equal => b"ww",
    hash_value => b"ww", is_running => b"wwww", last_change => b"wwww", inverse => b"ww", common_prefix => b"www",
    path_to => b"www", display_name => b"wwww", parse_name => b"wwwwww", system_kind => b"ww",
});

unsafe fn text(p: *const u16) -> Vec<u16> {
    if p.is_null() {
        return Vec::new();
    }
    std::slice::from_raw_parts(p, wstr_len(p)).to_vec()
}
unsafe extern "win64" fn CreateItemMoniker(delimiter: *const u16, item: *const u16, out: *mut u8) -> HResult {
    if item.is_null() {
        return fail(out, E_INVALIDARG);
    }
    give(out, Item { delimiter: text(delimiter), name: text(item) })
}

unsafe extern "win64" fn class_id(_: usize, out: *mut Iid) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write_unaligned(CLSID_ITEM);
    S_OK
}
/// Eine Objektkennung ändert sich nie
extern "win64" fn is_dirty(_: usize) -> HResult {
    S_FALSE
}
extern "win64" fn from_stream(_: usize, _stream: usize) -> HResult {
    E_NOTIMPL
}
extern "win64" fn to_stream(_: usize, _stream: usize, _clear: i32) -> HResult {
    E_NOTIMPL
}
extern "win64" fn stream_size(_: usize, _out: *mut u64) -> HResult {
    E_NOTIMPL
}
/// BindToObject und BindToStorage: Ein Teil lässt sich nur über sein Dokument finden
unsafe extern "win64" fn bind_part(_: usize, _context: usize, left: usize, _iid: *const Iid, out: *mut u8) -> HResult {
    fail(out, if left == 0 { E_INVALIDARG } else { E_NOTIMPL })
}
unsafe extern "win64" fn reduce(this: usize, _context: usize, _how_far: u32, _left: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    Ref::new(this).put(out);
    MK_S_REDUCED_TO_SELF
}
unsafe extern "win64" fn compose(_: usize, _right: usize, _only_simple: i32, out: *mut u8) -> HResult {
    fail(out, E_NOTIMPL)
}
/// Eine einfache Kennung hat keine Teile (NULL)
unsafe extern "win64" fn parts(_: usize, _forward: i32, out: *mut u8) -> HResult {
    fail(out, if out.is_null() { E_POINTER } else { S_OK })
}
unsafe fn same(this: usize, other: usize) -> bool {
    this == other || ours::<Item>(other).is_some_and(|o| o.folded() == data::<Item>(this).folded())
}
unsafe extern "win64" fn is_equal(this: usize, other: usize) -> HResult {
    if other == 0 {
        return E_INVALIDARG;
    }
    if same(this, other) {
        S_OK
    } else {
        S_FALSE
    }
}
/// FNV-1a über den Namen, wie ihn auch der Vergleich sieht
unsafe extern "win64" fn hash_value(this: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    let mix = |h: u32, b: u8| (h ^ b as u32).wrapping_mul(0x0100_0193);
    out.write_unaligned(data::<Item>(this).folded().bytes().fold(0x811c_9dc5, mix));
    S_OK
}
unsafe extern "win64" fn is_running(this: usize, _context: usize, left: usize, new: usize) -> HResult {
    if left != 0 {
        return E_NOTIMPL;
    }
    if (new != 0 && same(this, new)) || rot::contains(this) {
        S_OK
    } else {
        S_FALSE
    }
}
extern "win64" fn last_change(_: usize, _context: usize, left: usize, _out: *mut u64) -> HResult {
    if left == 0 {
        MK_E_NOTBINDABLE
    } else {
        E_NOTIMPL
    }
}
unsafe extern "win64" fn inverse(_: usize, out: *mut u8) -> HResult {
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn common_prefix(this: usize, other: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    if ours::<Item>(other).is_none() {
        return fail(out, E_NOTIMPL);
    }
    if !same(this, other) {
        return fail(out, MK_E_NOPREFIX);
    }
    Ref::new(this).put(out);
    MK_S_US
}
unsafe extern "win64" fn path_to(_: usize, _other: usize, out: *mut u8) -> HResult {
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn display_name(this: usize, _context: usize, _left: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    let mut s = data::<Item>(this).shown();
    s.push(0);
    let p = ole32::CoTaskMemAlloc(2 * s.len()) as *mut u16;
    if p.is_null() {
        return fail(out, 0x8007_000E_u32 as i32); // E_OUTOFMEMORY
    }
    std::ptr::copy_nonoverlapping(s.as_ptr(), p, s.len());
    wow::put_ptr(out, p as usize);
    S_OK
}
unsafe extern "win64" fn parse_name(_: usize, _c: usize, _left: usize, _name: *const u16, eaten: *mut u32, out: *mut u8) -> HResult {
    if !eaten.is_null() {
        eaten.write_unaligned(0);
    }
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn system_kind(_: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write_unaligned(MKSYS_ITEMMONIKER);
    S_OK
}

pub fn exports() -> super::ExportTable {
    vec![("CreateItemMoniker", CreateItemMoniker as *const () as usize)]
}
