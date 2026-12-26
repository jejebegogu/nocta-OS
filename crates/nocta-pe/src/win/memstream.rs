//! Speicher-Datenstrom (IStream) für SHCreateMemStream.
//!
//! Quellen: Microsoft-Dokumentation „IStream interface“, „ISequentialStream“, „STATSTG“,
//! „SHCreateMemStream function (shlwapi.h)“ (Ordinalzahl 12).
//! Umgesetzt: Read, Write (vergrößert), Seek (SET/CUR/END), SetSize, CopyTo (über Write des
//! Ziels), Commit/Revert (ohne Wirkung, Speicher ist sofort gültig), Stat (Typ und Größe), Clone.
//! Nicht umgesetzt (KI-PE-033): LockRegion/UnlockRegion (STG_E_INVALIDFUNCTION, wie bei den
//! Speicherströmen von Windows); Clone kopiert den Inhalt, statt ihn zu teilen.

use super::heap;
use crate::wow;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

pub(super) const S_OK: i32 = 0;
pub(super) const S_FALSE: i32 = 1;
pub(super) const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
pub(super) const E_POINTER: i32 = 0x8000_4003_u32 as i32;
pub(super) const STG_E_INVALIDFUNCTION: i32 = 0x8003_0001_u32 as i32;
const STG_E_INVALIDPOINTER: i32 = 0x8003_0009_u32 as i32;
const STG_E_MEDIUMFULL: i32 = 0x8003_0070_u32 as i32;

pub(super) const IID_IUNKNOWN: [u8; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
pub(super) const IID_ISTREAM: [u8; 16] = [0x0C, 0, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
/// {0C733A30-2A1C-11CE-ADE5-00AA0044773D}
pub(super) const IID_ISEQUENTIALSTREAM: [u8; 16] =
    [0x30, 0x3A, 0x73, 0x0C, 0x1C, 0x2A, 0xCE, 0x11, 0xAD, 0xE5, 0x00, 0xAA, 0x00, 0x44, 0x77, 0x3D];

/// Grenze für Write/SetSize (schützt vor unsinnigen Größen)
const MAX: u64 = 1 << 31;

#[repr(C)]
struct Stream {
    vtbl: *const usize,
    refs: AtomicU32,
    /// Inhalt und Position
    st: Mutex<(Vec<u8>, u64)>,
    /// HGLOBAL für GetHGlobalFromStream und ob der Strom ihn am Ende freigibt
    global: Mutex<Option<(usize, bool)>>,
    /// Es wurde geschrieben, seit der Strom besteht
    dirty: AtomicBool,
}

/// Funktionszeigertabelle (in 32-Bit-Programmen Sprungstellen, D-030)
pub(super) struct Vtbl<const N: usize>(pub(super) [*const (); N]);
// SAFETY: unveränderliche Tabelle von Funktionsadressen
unsafe impl<const N: usize> Sync for Vtbl<N> {}

// QueryInterface, AddRef, Release, Read, Write, Seek, SetSize, CopyTo, Commit, Revert,
// LockRegion, UnlockRegion, Stat, Clone
static VT64: Vtbl<14> = Vtbl([
    qi as *const (),
    add as *const (),
    rel as *const (),
    read as *const (),
    write as *const (),
    seek as *const (),
    set_size as *const (),
    copy_to as *const (),
    commit as *const (),
    revert as *const (),
    lock as *const (),
    lock as *const (),
    stat as *const (),
    clone as *const (),
]);
/// 32 Bit: 64-Bit-Werte (LARGE_INTEGER) kommen als zwei Wörter auf dem Stapel
static VT32: Vtbl<14> = Vtbl([
    qi as *const (),
    add as *const (),
    rel as *const (),
    read as *const (),
    write as *const (),
    seek32 as *const (),
    set_size32 as *const (),
    copy_to32 as *const (),
    commit as *const (),
    revert as *const (),
    lock32 as *const (),
    lock32 as *const (),
    stat as *const (),
    clone as *const (),
]);
const ARGC32: [u8; 14] = [3, 1, 1, 4, 4, 5, 3, 6, 2, 1, 6, 6, 3, 2];

fn vtbl() -> *const usize {
    if wow::active() {
        wow::com_vtable(&VT32.0, &ARGC32) as *const usize
    } else {
        VT64.0.as_ptr() as *const usize
    }
}

/// Neuer Strom mit Inhalt `data`, Position 0, Referenzzähler 1
pub fn new(data: Vec<u8>) -> usize {
    create(data, None)
}
fn create(data: Vec<u8>, global: Option<(usize, bool)>) -> usize {
    Box::into_raw(Box::new(Stream {
        vtbl: vtbl(),
        refs: AtomicU32::new(1),
        st: Mutex::new((data, 0)),
        global: Mutex::new(global),
        dirty: AtomicBool::new(false),
    })) as usize
}

/// Strom über einem HGLOBAL (0 = neu). Der Inhalt liegt im Strom; in den Speicherblock kommt er
/// mit GetHGlobalFromStream und beim letzten Release.
pub fn on_global(data: Vec<u8>, h: usize, delete: bool) -> usize {
    create(data, Some((h, delete)))
}

/// Inhalt in den HGLOBAL schreiben und diesen liefern; reicht der Block nicht, wird er vergrößert
/// (seine Adresse ändert sich dann, wie bei GlobalReAlloc)
///
/// # Safety
/// `this` stammt von [`new`] oder [`on_global`].
pub unsafe fn global(this: usize) -> Option<usize> {
    let vt = vtbl();
    if *(this as *const *const usize) != vt {
        return None;
    }
    let o = obj(this);
    let mut g = o.global.lock().unwrap();
    let (h, delete) = (*g)?;
    let st = o.st.lock().unwrap();
    let n = st.0.len();
    let p = if h != 0 && heap::size(h as *const u8) >= n { h as *mut u8 } else { heap::realloc(h as *mut u8, n.max(1)) };
    if p.is_null() {
        return None;
    }
    std::ptr::copy_nonoverlapping(st.0.as_ptr(), p, n);
    *g = Some((p as usize, delete));
    Some(p as usize)
}

unsafe fn obj<'a>(this: usize) -> &'a Stream {
    &*(this as *const Stream)
}

unsafe extern "win64" fn qi(this: usize, iid: usize, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    let mut id = [0u8; 16];
    if iid != 0 {
        std::ptr::copy_nonoverlapping(iid as *const u8, id.as_mut_ptr(), 16);
    }
    if id == IID_IUNKNOWN || id == IID_ISTREAM || id == IID_ISEQUENTIALSTREAM {
        add(this);
        wow::put_ptr(out as *mut u8, this);
        S_OK
    } else {
        wow::put_ptr(out as *mut u8, 0);
        E_NOINTERFACE
    }
}
unsafe extern "win64" fn add(this: usize) -> u32 {
    obj(this).refs.fetch_add(1, Ordering::SeqCst) + 1
}
unsafe extern "win64" fn rel(this: usize) -> u32 {
    let n = obj(this).refs.fetch_sub(1, Ordering::SeqCst) - 1;
    if n == 0 {
        let g = *obj(this).global.lock().unwrap();
        match g {
            Some((h, true)) if h != 0 => heap::free(h as *mut u8),
            // Ohne fDeleteOnRelease gehört der Block dem Programm: Geschriebenes hinterlassen
            Some((h, false)) if h != 0 && obj(this).dirty.load(Ordering::SeqCst) => {
                let st = obj(this).st.lock().unwrap();
                let n = st.0.len().min(heap::size(h as *const u8));
                std::ptr::copy_nonoverlapping(st.0.as_ptr(), h as *mut u8, n);
            }
            _ => {}
        }
        drop(Box::from_raw(this as *mut Stream));
    }
    n
}
unsafe extern "win64" fn read(this: usize, pv: *mut u8, cb: u32, done: *mut u32) -> i32 {
    if pv.is_null() && cb != 0 {
        return STG_E_INVALIDPOINTER;
    }
    let mut st = obj(this).st.lock().unwrap();
    let (data, pos) = &mut *st;
    let start = (*pos).min(data.len() as u64) as usize;
    let n = (cb as usize).min(data.len() - start);
    std::ptr::copy_nonoverlapping(data.as_ptr().add(start), pv, n);
    *pos = (start + n) as u64;
    if !done.is_null() {
        done.write_unaligned(n as u32);
    }
    if n < cb as usize {
        S_FALSE
    } else {
        S_OK
    }
}
unsafe extern "win64" fn write(this: usize, pv: *const u8, cb: u32, done: *mut u32) -> i32 {
    if pv.is_null() && cb != 0 {
        return STG_E_INVALIDPOINTER;
    }
    let mut st = obj(this).st.lock().unwrap();
    let (data, pos) = &mut *st;
    obj(this).dirty.store(true, Ordering::SeqCst);
    let end = *pos + cb as u64;
    if end > MAX {
        return STG_E_MEDIUMFULL;
    }
    if data.len() < end as usize {
        data.resize(end as usize, 0);
    }
    std::ptr::copy_nonoverlapping(pv, data.as_mut_ptr().add(*pos as usize), cb as usize);
    *pos = end;
    if !done.is_null() {
        done.write_unaligned(cb);
    }
    S_OK
}
pub(super) unsafe fn put_u64(p: usize, v: u64) {
    if p != 0 {
        std::ptr::write_unaligned(p as *mut u64, v);
    }
}
unsafe extern "win64" fn seek(this: usize, mv: i64, origin: u32, newpos: usize) -> i32 {
    let mut st = obj(this).st.lock().unwrap();
    let (data, pos) = &mut *st;
    let base = match origin {
        0 => 0i128,
        1 => *pos as i128,
        2 => data.len() as i128,
        _ => return STG_E_INVALIDFUNCTION,
    };
    let p = base + mv as i128;
    if p < 0 {
        return STG_E_INVALIDFUNCTION;
    }
    *pos = p.min(u64::MAX as i128) as u64;
    put_u64(newpos, *pos);
    S_OK
}
unsafe extern "win64" fn seek32(this: usize, lo: usize, hi: usize, origin: u32, newpos: usize) -> i32 {
    seek(this, ((hi as u64) << 32 | lo as u32 as u64) as i64, origin, newpos)
}
unsafe extern "win64" fn set_size(this: usize, size: u64) -> i32 {
    if size > MAX {
        return STG_E_MEDIUMFULL;
    }
    obj(this).dirty.store(true, Ordering::SeqCst);
    obj(this).st.lock().unwrap().0.resize(size as usize, 0);
    S_OK
}
unsafe extern "win64" fn set_size32(this: usize, lo: usize, hi: usize) -> i32 {
    set_size(this, (hi as u64) << 32 | lo as u32 as u64)
}
unsafe extern "win64" fn copy_to(this: usize, dst: usize, cb: u64, read_out: usize, written_out: usize) -> i32 {
    if dst == 0 {
        return STG_E_INVALIDPOINTER;
    }
    let chunk = {
        let mut st = obj(this).st.lock().unwrap();
        let (data, pos) = &mut *st;
        let start = (*pos).min(data.len() as u64) as usize;
        let n = (cb.min(u32::MAX as u64) as usize).min(data.len() - start);
        *pos = (start + n) as u64;
        data[start..start + n].to_vec()
    };
    put_u64(read_out, chunk.len() as u64);
    // Write des Ziels (Methode 4) – auch fremde Ströme des Programms
    let mut w = 0u32;
    let vt = wow::get_ptr(dst as *const u8);
    let f = wow::get_ptr((vt + 4 * wow::ptr_size()) as *const u8);
    let hr = wow::call_app(f, &[dst, chunk.as_ptr() as usize, chunk.len(), &mut w as *mut u32 as usize]) as i32;
    put_u64(written_out, w as u64);
    hr
}
unsafe extern "win64" fn copy_to32(this: usize, dst: usize, lo: usize, hi: usize, r: usize, w: usize) -> i32 {
    copy_to(this, dst, (hi as u64) << 32 | lo as u32 as u64, r, w)
}
unsafe extern "win64" fn commit(_this: usize, _flags: u32) -> i32 {
    S_OK
}
unsafe extern "win64" fn revert(_this: usize) -> i32 {
    S_OK
}
unsafe extern "win64" fn lock(_this: usize, _off: u64, _cb: u64, _typ: u32) -> i32 {
    STG_E_INVALIDFUNCTION
}
unsafe extern "win64" fn lock32(_this: usize, _a: usize, _b: usize, _c: usize, _d: usize, _typ: u32) -> i32 {
    STG_E_INVALIDFUNCTION
}
unsafe extern "win64" fn stat(this: usize, out: *mut u8, _flag: u32) -> i32 {
    if out.is_null() {
        return STG_E_INVALIDPOINTER;
    }
    let p = wow::ptr_size();
    let total = if p == 8 { 80 } else { 72 };
    std::ptr::write_bytes(out, 0, total);
    *(out.add(p) as *mut u32) = 2; // STGTY_STREAM
    let size = obj(this).st.lock().unwrap().0.len() as u64;
    put_u64(out.add(if p == 8 { 16 } else { 8 }) as usize, size);
    S_OK
}
unsafe extern "win64" fn clone(this: usize, out: usize) -> i32 {
    if out == 0 {
        return STG_E_INVALIDPOINTER;
    }
    let (data, pos) = obj(this).st.lock().unwrap().clone();
    let c = new(data);
    obj(c).st.lock().unwrap().1 = pos;
    wow::put_ptr(out as *mut u8, c);
    S_OK
}

/// SHCreateMemStream: Strom mit einer Kopie von `init` (cb Byte); NULL bei Fehler
#[allow(non_snake_case)]
pub unsafe extern "win64" fn SHCreateMemStream(init: *const u8, cb: u32) -> usize {
    let data = if init.is_null() { Vec::new() } else { std::slice::from_raw_parts(init, cb as usize).to_vec() };
    new(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lesen_schreiben_springen() {
        // SAFETY: eigene Objekte, lokale Puffer
        unsafe {
            let s = SHCreateMemStream(b"hallo".as_ptr(), 5);
            let mut buf = [0u8; 8];
            let mut n = 0u32;
            assert_eq!(read(s, buf.as_mut_ptr(), 8, &mut n), S_FALSE);
            assert_eq!(&buf[..n as usize], b"hallo");
            let mut np = 0u64;
            assert_eq!(seek(s, -2, 2, &mut np as *mut u64 as usize), S_OK);
            assert_eq!(np, 3);
            assert_eq!(write(s, b"p!!".as_ptr(), 3, &mut n), S_OK);
            assert_eq!(obj(s).st.lock().unwrap().0, b"halp!!");
            assert_eq!(seek32(s, 1, 0, 0, 0), S_OK);
            assert_eq!(obj(s).st.lock().unwrap().1, 1);
            let mut ss = [0u8; 80];
            assert_eq!(stat(s, ss.as_mut_ptr(), 1), S_OK);
            assert_eq!(u64::from_le_bytes(ss[16..24].try_into().unwrap()), 6);
            let mut c = 0usize;
            assert_eq!(clone(s, &mut c as *mut usize as usize), S_OK);
            assert_eq!(obj(c).st.lock().unwrap().1, 1);
            assert_eq!(rel(c), 0);
            assert_eq!(rel(s), 0);
        }
    }
}
