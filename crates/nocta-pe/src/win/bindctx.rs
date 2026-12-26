#![allow(non_snake_case)]
//! ole32: Bindungskontext für Moniker und die Shell (IBindCtx).
//!
//! Quellen: Microsoft-Dokumentation „CreateBindCtx“, „IBindCtx“, „BIND_OPTS“; Reihenfolge der Methoden aus
//! den Windows-Metadaten von Microsoft.

use super::fs::str_w;
use super::gfx::com::{data, fail, give, guid, interface, Class, HResult, Iid, Interface, Ref, E_INVALIDARG, S_FALSE, S_OK};
use std::sync::Mutex;

const IBINDCTX: Iid = guid(0xE, 0, 0, 0xc000_0000_0000_0046);
const E_NOTIMPL: HResult = 0x8000_4001_u32 as i32;
const E_FAIL: HResult = 0x8000_4005_u32 as i32;
const MK_E_NOTBOUND: HResult = 0x8004_01E9_u32 as i32;
const STGM_READWRITE: u32 = 2;
/// BIND_OPTS; die größeren Fassungen hängen Felder an
const SMALLEST: usize = 16;

struct Context {
    bound: Mutex<Vec<Ref>>,
    params: Mutex<Vec<(String, Ref)>>,
    /// Die Struktur des Programms samt Größe in den ersten vier Bytes
    options: Mutex<Vec<u8>>,
}
impl Class for Context {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&CONTEXT] }
    }
}
interface!(CONTEXT, [IBINDCTX], {
    register_bound => b"ww", revoke_bound => b"ww", release_bound => b"w", set_options => b"ww", get_options => b"ww",
    running_table => b"ww", register_param => b"www", get_param => b"www", enum_params => b"ww", revoke_param => b"ww",
});

unsafe extern "win64" fn register_bound(this: usize, object: usize) -> HResult {
    if object == 0 {
        return E_INVALIDARG;
    }
    let object = Ref::new(object);
    data::<Context>(this).bound.lock().unwrap().push(object);
    S_OK
}
unsafe extern "win64" fn revoke_bound(this: usize, object: usize) -> HResult {
    let gone = {
        let mut v = data::<Context>(this).bound.lock().unwrap();
        v.iter().position(|r| r.ptr() == object).map(|i| v.remove(i))
    };
    // Release des Programms erst ohne die Sperre
    gone.map_or(MK_E_NOTBOUND, |_| S_OK)
}
unsafe extern "win64" fn release_bound(this: usize) -> HResult {
    let gone = std::mem::take(&mut *data::<Context>(this).bound.lock().unwrap());
    drop(gone);
    S_OK
}
unsafe extern "win64" fn set_options(this: usize, options: *const u8) -> HResult {
    if options.is_null() {
        return E_INVALIDARG;
    }
    let size = (options as *const u32).read_unaligned() as usize;
    if !(SMALLEST..=256).contains(&size) {
        return E_INVALIDARG;
    }
    *data::<Context>(this).options.lock().unwrap() = std::slice::from_raw_parts(options, size).to_vec();
    S_OK
}
/// Füllt so viel, wie das Programm Platz angibt; was nie gesetzt wurde, ist 0
unsafe extern "win64" fn get_options(this: usize, options: *mut u8) -> HResult {
    if options.is_null() {
        return E_INVALIDARG;
    }
    let size = (options as *const u32).read_unaligned() as usize;
    if !(SMALLEST..=256).contains(&size) {
        return E_INVALIDARG;
    }
    let own = data::<Context>(this).options.lock().unwrap();
    std::ptr::write_bytes(options.add(4), 0, size - 4);
    std::ptr::copy_nonoverlapping(own.as_ptr().add(4), options.add(4), own.len().min(size) - 4);
    S_OK
}
unsafe extern "win64" fn running_table(_: usize, out: *mut u8) -> HResult {
    super::rot::GetRunningObjectTable(0, out)
}
unsafe extern "win64" fn register_param(this: usize, key: *const u16, object: usize) -> HResult {
    let (Some(key), true) = (str_w(key), object != 0) else { return E_INVALIDARG };
    let object = Ref::new(object);
    let old = {
        let mut v = data::<Context>(this).params.lock().unwrap();
        match v.iter_mut().find(|(k, _)| *k == key) {
            Some(e) => Some(std::mem::replace(&mut e.1, object)),
            None => {
                v.push((key, object));
                None
            }
        }
    };
    drop(old);
    S_OK
}
unsafe extern "win64" fn get_param(this: usize, key: *const u16, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let key = str_w(key).unwrap_or_default();
    let found = data::<Context>(this).params.lock().unwrap().iter().find(|(k, _)| *k == key).map(|(_, r)| r.clone());
    match found {
        Some(r) => {
            r.put(out);
            S_OK
        }
        None => fail(out, E_FAIL),
    }
}
/// Auch unter Windows laut Dokumentation nicht umgesetzt
unsafe extern "win64" fn enum_params(_: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn revoke_param(this: usize, key: *const u16) -> HResult {
    let key = str_w(key).unwrap_or_default();
    let gone = {
        let mut v = data::<Context>(this).params.lock().unwrap();
        v.iter().position(|(k, _)| *k == key).map(|i| v.remove(i))
    };
    gone.map_or(S_FALSE, |_| S_OK)
}

unsafe extern "win64" fn CreateBindCtx(reserved: u32, out: *mut u8) -> HResult {
    if reserved != 0 || out.is_null() {
        return E_INVALIDARG;
    }
    let options = [SMALLEST as u32, 0, STGM_READWRITE, 0].iter().flat_map(|v| v.to_ne_bytes()).collect();
    give(out, Context { bound: Mutex::default(), params: Mutex::default(), options: Mutex::new(options) })
}

pub(super) fn exports() -> super::ExportTable {
    vec![("CreateBindCtx", CreateBindCtx as *const () as usize)]
}
