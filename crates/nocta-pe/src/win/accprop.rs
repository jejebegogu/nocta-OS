//! CAccPropServices: Ein Programm hängt an ein Fenster oder Menü Angaben für Bedienungshilfen
//! (Name, Rolle, Live-Bereich), statt dafür ein eigenes IAccessible zu bauen.
//!
//! Quellen: Microsoft-Dokumentation „Dynamic Annotation API“ und „IAccPropServices“; Reihenfolge der
//! Methoden, IID und CLSID aus den Windows-Metadaten von Microsoft.
//!
//! Nocta hat keine Bedienungshilfe, die in Windows-Fenster hineinsieht (oleacc liefert darum nie ein
//! IAccessible). Angaben werden geprüft und dann nicht aufbewahrt: Niemand könnte sie abfragen, und
//! die Schnittstelle selbst hat keine Methode zum Lesen (KI-PE-092).

use super::gfx::com::*;
use super::{heap, user32};
use crate::wow;

pub const CLASS: Iid = guid(0xb5f8_350b, 0x0548, 0x48b1, 0xa6ee_88bd_00b4_a5e7);
const ISERVICES: Iid = guid(0x6e26_e776, 0x04f0, 0x495d, 0x80e4_3330_352e_3169);

const E_INVALID_HWND: HResult = 0x8007_0578_u32 as i32; // HRESULT_FROM_WIN32(ERROR_INVALID_WINDOW_HANDLE)

/// Kennung eines Fensters oder Menüs: Magie, Handle, idObject, idChild
const ID_LEN: usize = 16;
const OF_WINDOW: [u8; 4] = *b"NwnO";
const OF_MENU: [u8; 4] = *b"NmnO";

interface!(SERVICES, [ISERVICES], {
    set_value => b"wwwww", set_server => b"wwwwwww", clear => b"wwwww",
    set_hwnd => b"wwwwww", set_hwnd_str => b"wwwwww", set_hwnd_server => b"wwwwwwww", clear_hwnd => b"wwwwww",
    compose_hwnd => b"wwwwww", decompose_hwnd => b"wwwwww",
    set_menu => b"wwwww", set_menu_str => b"wwwww", set_menu_server => b"wwwwwww", clear_menu => b"wwwww",
    compose_menu => b"wwwww", decompose_menu => b"wwwww",
});
// 32 Bit: GUID (vier Worte) und VARIANT (vier Worte) liegen als Wert auf dem Stapel, nicht als Zeiger
interface!(SERVICES32, [ISERVICES], {
    set_value32 => b"wwwwwwwwwww", set_server => b"wwwwwww", clear => b"wwwww",
    set_hwnd32 => b"wwwwwwwwwwww", set_hwnd_str32 => b"wwwwwwwww", set_hwnd_server => b"wwwwwwww", clear_hwnd => b"wwwwww",
    compose_hwnd => b"wwwwww", decompose_hwnd => b"wwwwww",
    set_menu32 => b"wwwwwwwwwww", set_menu_str32 => b"wwwwwwww", set_menu_server => b"wwwwwww", clear_menu => b"wwwww",
    compose_menu => b"wwwww", decompose_menu => b"wwwww",
});

struct Services;
impl Class for Services {
    fn interfaces(&self) -> &'static [&'static Interface] {
        if wow::active() {
            const { &[&SERVICES32] }
        } else {
            const { &[&SERVICES] }
        }
    }
}
/// # Safety
/// `iid` und `out` wie bei CoCreateInstance.
pub unsafe fn create(iid: *const Iid, out: *mut u8) -> HResult {
    if iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    give_as(iid, out, Services)
}

// ---- Prüfungen -------------------------------------------------------------------------------------------

unsafe fn window(hwnd: usize) -> HResult {
    if user32::IsWindow(hwnd) != 0 {
        S_OK
    } else {
        E_INVALID_HWND
    }
}
unsafe fn identity(id: *const u8, len: u32) -> Option<([u8; 4], [u32; 3])> {
    if id.is_null() || len as usize != ID_LEN {
        return None;
    }
    let b = (id as *const [u8; ID_LEN]).read_unaligned();
    let word = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let kind = [b[0], b[1], b[2], b[3]];
    [OF_WINDOW, OF_MENU].contains(&kind).then(|| (kind, [word(4), word(8), word(12)]))
}
unsafe fn known(id: *const u8, len: u32) -> HResult {
    if identity(id, len).is_some() {
        S_OK
    } else {
        E_INVALIDARG
    }
}
fn listed(props: usize, n: i32) -> bool {
    props != 0 && n > 0
}
unsafe fn compose(kind: [u8; 4], words: [u32; 3], out: *mut u8, len: *mut u32) -> HResult {
    if out.is_null() || len.is_null() {
        return E_POINTER;
    }
    // Der Aufrufer gibt die Kennung mit CoTaskMemFree frei
    let p = heap::malloc(ID_LEN);
    let mut b = kind.to_vec();
    words.iter().for_each(|w| b.extend(w.to_le_bytes()));
    std::ptr::copy_nonoverlapping(b.as_ptr(), p, ID_LEN);
    wow::put_ptr(out, p as usize);
    len.write_unaligned(ID_LEN as u32);
    S_OK
}

// ---- Angaben über eine Kennung ---------------------------------------------------------------------------

unsafe extern "win64" fn set_value(_: usize, id: *const u8, len: u32, _prop: usize, _var: usize) -> HResult {
    known(id, len)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn set_value32(
    _: usize,
    id: *const u8,
    len: u32,
    _p0: u32,
    _p1: u32,
    _p2: u32,
    _p3: u32,
    _v0: u32,
    _v1: u32,
    _v2: u32,
    _v3: u32,
) -> HResult {
    known(id, len)
}
/// Ein Server würde bei jeder Abfrage gerufen; ohne Abfrage wird er weder gehalten noch gerufen.
unsafe extern "win64" fn set_server(_: usize, id: *const u8, len: u32, props: usize, n: i32, server: usize, _scope: u32) -> HResult {
    if !listed(props, n) || server == 0 {
        return E_INVALIDARG;
    }
    known(id, len)
}
unsafe extern "win64" fn clear(_: usize, id: *const u8, len: u32, props: usize, n: i32) -> HResult {
    if !listed(props, n) {
        return E_INVALIDARG;
    }
    known(id, len)
}

// ---- Angaben über ein Fenster ----------------------------------------------------------------------------

unsafe extern "win64" fn set_hwnd(_: usize, hwnd: usize, _object: u32, _child: u32, _prop: usize, _var: usize) -> HResult {
    window(hwnd)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn set_hwnd32(
    _: usize,
    hwnd: usize,
    _object: u32,
    _child: u32,
    _p0: u32,
    _p1: u32,
    _p2: u32,
    _p3: u32,
    _v0: u32,
    _v1: u32,
    _v2: u32,
    _v3: u32,
) -> HResult {
    window(hwnd)
}
unsafe extern "win64" fn set_hwnd_str(_: usize, hwnd: usize, _object: u32, _child: u32, _prop: usize, text: usize) -> HResult {
    if text == 0 {
        return E_INVALIDARG;
    }
    window(hwnd)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn set_hwnd_str32(
    this: usize,
    hwnd: usize,
    object: u32,
    child: u32,
    _p0: u32,
    _p1: u32,
    _p2: u32,
    _p3: u32,
    text: usize,
) -> HResult {
    set_hwnd_str(this, hwnd, object, child, 0, text)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn set_hwnd_server(
    _: usize,
    hwnd: usize,
    _object: u32,
    _child: u32,
    props: usize,
    n: i32,
    server: usize,
    _scope: u32,
) -> HResult {
    if !listed(props, n) || server == 0 {
        return E_INVALIDARG;
    }
    window(hwnd)
}
unsafe extern "win64" fn clear_hwnd(_: usize, hwnd: usize, _object: u32, _child: u32, props: usize, n: i32) -> HResult {
    if !listed(props, n) {
        return E_INVALIDARG;
    }
    window(hwnd)
}
unsafe extern "win64" fn compose_hwnd(_: usize, hwnd: usize, object: u32, child: u32, out: *mut u8, len: *mut u32) -> HResult {
    compose(OF_WINDOW, [hwnd as u32, object, child], out, len)
}
unsafe extern "win64" fn decompose_hwnd(_: usize, id: *const u8, len: u32, hwnd: *mut u8, object: *mut u32, child: *mut u32) -> HResult {
    if hwnd.is_null() || object.is_null() || child.is_null() {
        return E_POINTER;
    }
    let Some((OF_WINDOW, [h, o, c])) = identity(id, len) else { return E_INVALIDARG };
    wow::put_ptr(hwnd, h as usize);
    object.write_unaligned(o);
    child.write_unaligned(c);
    S_OK
}

// ---- Angaben über ein Menü -------------------------------------------------------------------------------

fn menu(h: usize) -> HResult {
    if h != 0 {
        S_OK
    } else {
        E_INVALIDARG
    }
}
unsafe extern "win64" fn set_menu(_: usize, h: usize, _child: u32, _prop: usize, _var: usize) -> HResult {
    menu(h)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn set_menu32(
    _: usize,
    h: usize,
    _child: u32,
    _p0: u32,
    _p1: u32,
    _p2: u32,
    _p3: u32,
    _v0: u32,
    _v1: u32,
    _v2: u32,
    _v3: u32,
) -> HResult {
    menu(h)
}
unsafe extern "win64" fn set_menu_str(_: usize, h: usize, _child: u32, _prop: usize, text: usize) -> HResult {
    if text == 0 {
        return E_INVALIDARG;
    }
    menu(h)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn set_menu_str32(this: usize, h: usize, child: u32, _p0: u32, _p1: u32, _p2: u32, _p3: u32, text: usize) -> HResult {
    set_menu_str(this, h, child, 0, text)
}
unsafe extern "win64" fn set_menu_server(_: usize, h: usize, _child: u32, props: usize, n: i32, server: usize, _scope: u32) -> HResult {
    if !listed(props, n) || server == 0 {
        return E_INVALIDARG;
    }
    menu(h)
}
unsafe extern "win64" fn clear_menu(_: usize, h: usize, _child: u32, props: usize, n: i32) -> HResult {
    if !listed(props, n) {
        return E_INVALIDARG;
    }
    menu(h)
}
unsafe extern "win64" fn compose_menu(_: usize, h: usize, child: u32, out: *mut u8, len: *mut u32) -> HResult {
    compose(OF_MENU, [h as u32, child, 0], out, len)
}
unsafe extern "win64" fn decompose_menu(_: usize, id: *const u8, len: u32, h: *mut u8, child: *mut u32) -> HResult {
    if h.is_null() || child.is_null() {
        return E_POINTER;
    }
    let Some((OF_MENU, [m, c, _])) = identity(id, len) else { return E_INVALIDARG };
    wow::put_ptr(h, m as usize);
    child.write_unaligned(c);
    S_OK
}
