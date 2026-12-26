#![allow(non_snake_case)]
//! Datenstrom (IStream) über einer Datei: SHCreateStreamOnFileEx und seine älteren Geschwister.
//!
//! Quellen: Microsoft-Dokumentation „SHCreateStreamOnFileEx function (shlwapi.h)“ (Tabelle zu grfMode und fCreate),
//! „SHCreateStreamOnFileW“, „STGM Constants“, „IStream interface“ und „STATSTG“.
//!
//! Gelesen und geschrieben wird immer direkt in der Datei, auch mehrere Gigabyte große Dateien brauchen also keinen
//! Speicher. Bereiche sperren und Clone gibt es wie bei Windows für Dateiströme nicht.

use super::fs;
use super::kernel32::{CloseHandle, ReadFile, WriteFile};
use super::memstream::{
    put_u64, Vtbl, E_NOINTERFACE, E_POINTER, IID_ISEQUENTIALSTREAM, IID_ISTREAM, IID_IUNKNOWN, STG_E_INVALIDFUNCTION, S_FALSE, S_OK,
};
use super::{heap, sysinfo, wstr_len};
use crate::{teb, wow};
use std::sync::atomic::{AtomicU32, Ordering};

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;

const STGM_WRITE: u32 = 1;
const STGM_READWRITE: u32 = 2;
const STGM_CREATE: u32 = 0x1000;
const STGM_DELETEONRELEASE: u32 = 0x0400_0000;

#[repr(C)]
struct FileStream {
    vtbl: *const usize,
    refs: AtomicU32,
    handle: usize,
    mode: u32,
    /// Vollständiger Name mit Nullzeichen
    name: Vec<u16>,
}

// QueryInterface, AddRef, Release, Read, Write, Seek, SetSize, CopyTo, Commit, Revert, LockRegion, UnlockRegion, Stat, Clone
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
/// 32 Bit: 64-Bit-Werte kommen als zwei Wörter auf dem Stapel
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

unsafe fn obj<'a>(this: usize) -> &'a FileStream {
    &*(this as *const FileStream)
}
fn last_error() -> i32 {
    match teb::last_error() {
        0 => E_INVALIDARG,
        e => (0x8007_0000 | e & 0xFFFF) as i32,
    }
}

unsafe extern "win64" fn qi(this: usize, iid: *const [u8; 16], out: *mut u8) -> i32 {
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    if [IID_IUNKNOWN, IID_ISTREAM, IID_ISEQUENTIALSTREAM].contains(&iid.read_unaligned()) {
        add(this);
        wow::put_ptr(out, this);
        return S_OK;
    }
    wow::put_ptr(out, 0);
    E_NOINTERFACE
}
unsafe extern "win64" fn add(this: usize) -> u32 {
    obj(this).refs.fetch_add(1, Ordering::SeqCst) + 1
}
unsafe extern "win64" fn rel(this: usize) -> u32 {
    let n = obj(this).refs.fetch_sub(1, Ordering::SeqCst) - 1;
    if n == 0 {
        let s = Box::from_raw(this as *mut FileStream);
        CloseHandle(s.handle);
        if s.mode & STGM_DELETEONRELEASE != 0 {
            fs::DeleteFileW(s.name.as_ptr());
        }
    }
    n
}
unsafe extern "win64" fn read(this: usize, p: *mut u8, n: u32, done: *mut u32) -> i32 {
    let mut got = 0u32;
    let ok = n == 0 || ReadFile(obj(this).handle, p, n, &mut got, 0) != 0;
    if !done.is_null() {
        done.write_unaligned(got);
    }
    match (ok, got < n) {
        (false, _) => last_error(),
        (true, true) => S_FALSE,
        (true, false) => S_OK,
    }
}
unsafe extern "win64" fn write(this: usize, p: *const u8, n: u32, done: *mut u32) -> i32 {
    let mut put = 0u32;
    let ok = n == 0 || WriteFile(obj(this).handle, p, n, &mut put, 0) != 0;
    if !done.is_null() {
        done.write_unaligned(put);
    }
    if ok {
        S_OK
    } else {
        last_error()
    }
}
unsafe extern "win64" fn seek(this: usize, by: i64, origin: u32, new: usize) -> i32 {
    if origin > 2 {
        return STG_E_INVALIDFUNCTION;
    }
    let mut at = 0i64;
    if fs::SetFilePointerEx(obj(this).handle, by, &mut at, origin) == 0 {
        return last_error();
    }
    put_u64(new, at as u64);
    S_OK
}
unsafe extern "win64" fn seek32(this: usize, lo: u32, hi: u32, origin: u32, new: usize) -> i32 {
    seek(this, ((hi as u64) << 32 | lo as u64) as i64, origin, new)
}
/// Ändert nur die Länge, die Position bleibt
unsafe extern "win64" fn set_size(this: usize, size: u64) -> i32 {
    let (h, mut at) = (obj(this).handle, 0i64);
    let ok = fs::SetFilePointerEx(h, 0, &mut at, 1) != 0
        && fs::SetFilePointerEx(h, size as i64, std::ptr::null_mut(), 0) != 0
        && fs::SetEndOfFile(h) != 0;
    let error = if ok { S_OK } else { last_error() };
    fs::SetFilePointerEx(h, at, std::ptr::null_mut(), 0);
    error
}
unsafe extern "win64" fn set_size32(this: usize, lo: u32, hi: u32) -> i32 {
    set_size(this, (hi as u64) << 32 | lo as u64)
}
unsafe extern "win64" fn copy_to(this: usize, dst: usize, n: u64, read_out: usize, written_out: usize) -> i32 {
    if dst == 0 {
        return E_POINTER;
    }
    // Write des Ziels (Methode 4), auch bei fremden Strömen des Programms
    let vt = wow::get_ptr(dst as *const u8);
    let target = wow::get_ptr((vt + 4 * wow::ptr_size()) as *const u8);
    const PIECE: usize = 1 << 16;
    // Zwei Wörter hinter dem Puffer für die Rückmeldung; das Programm muss beides mit 32-Bit-Zeigern erreichen
    let buf = heap::malloc(PIECE + 8);
    if buf.is_null() {
        return E_INVALIDARG;
    }
    let (mut total, mut written, mut hr) = (0u64, 0u64, S_OK);
    while total < n && hr == S_OK {
        let want = (n - total).min(PIECE as u64) as u32;
        let mut got = 0u32;
        hr = read(this, buf, want, &mut got);
        if hr < 0 || got == 0 {
            break;
        }
        total += got as u64;
        let done = buf.add(PIECE) as *mut u32;
        done.write_unaligned(0);
        let w = wow::call_app(target, &[dst, buf as usize, got as usize, done as usize]) as i32;
        written += done.read_unaligned() as u64;
        if w < 0 {
            hr = w;
        }
    }
    heap::free(buf);
    put_u64(read_out, total);
    put_u64(written_out, written);
    hr.min(S_OK) // Dateiende ist beim Kopieren kein Fehler
}
unsafe extern "win64" fn copy_to32(this: usize, dst: usize, lo: u32, hi: u32, r: usize, w: usize) -> i32 {
    copy_to(this, dst, (hi as u64) << 32 | lo as u64, r, w)
}
unsafe extern "win64" fn commit(_this: usize, _flags: u32) -> i32 {
    S_OK // Geschrieben wird sofort
}
unsafe extern "win64" fn revert(_this: usize) -> i32 {
    E_NOTIMPL
}
unsafe extern "win64" fn lock(_this: usize, _at: u64, _n: u64, _kind: u32) -> i32 {
    E_NOTIMPL
}
unsafe extern "win64" fn lock32(_this: usize, _a: usize, _b: usize, _c: usize, _d: usize, _kind: u32) -> i32 {
    E_NOTIMPL
}
unsafe extern "win64" fn clone(_this: usize, out: *mut u8) -> i32 {
    if !out.is_null() {
        wow::put_ptr(out, 0);
    }
    E_NOTIMPL
}
/// STATSTG: Name, Art, Größe, drei Zeiten, Modus, Sperren, Klasse, Zustand
unsafe extern "win64" fn stat(this: usize, out: *mut u8, flags: u32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    let (s, p) = (obj(this), wow::ptr_size());
    let size_at = if p == 8 { 16 } else { 8 };
    std::ptr::write_bytes(out, 0, if p == 8 { 80 } else { 72 });
    (out.add(p) as *mut u32).write_unaligned(2); // STGTY_STREAM
    let mut size = 0i64;
    if fs::GetFileSizeEx(s.handle, &mut size) == 0 {
        return last_error();
    }
    put_u64(out as usize + size_at, size as u64);
    // Zuletzt geändert, angelegt, zuletzt gelesen
    let t = out as usize + size_at + 8;
    sysinfo::GetFileTime(s.handle, (t + 8) as *mut u64, (t + 16) as *mut u64, t as *mut u64);
    ((t + 24) as *mut u32).write_unaligned(s.mode);
    if flags & 1 == 0 {
        let name = heap::malloc(s.name.len() * 2) as *mut u16;
        std::ptr::copy_nonoverlapping(s.name.as_ptr(), name, s.name.len());
        wow::put_ptr(out, name as usize);
    }
    S_OK
}

unsafe fn open(name: *const u16, mode: u32, attributes: u32, create: bool, out: *mut u8) -> i32 {
    if out.is_null() || name.is_null() {
        return E_INVALIDARG;
    }
    wow::put_ptr(out, 0);
    let access = match mode & 3 {
        0 => 0x8000_0000,
        STGM_WRITE => 0x4000_0000,
        STGM_READWRITE => 0xC000_0000,
        _ => return E_INVALIDARG,
    };
    // Teilen: SHARE_EXCLUSIVE 0x10, DENY_WRITE 0x20, DENY_READ 0x30, sonst alles erlaubt
    let share = match mode & 0x70 {
        0x10 => 0,
        0x20 => 1,
        0x30 => 2,
        _ => 3,
    };
    let how = match (mode & STGM_CREATE != 0, create) {
        (true, _) => 2,      // CREATE_ALWAYS
        (false, true) => 1,  // CREATE_NEW
        (false, false) => 3, // OPEN_EXISTING
    };
    let handle = fs::CreateFileW(name, access, share, 0, how, attributes, 0);
    if handle == usize::MAX {
        return last_error();
    }
    let name = std::slice::from_raw_parts(name, wstr_len(name) + 1).to_vec();
    let vtbl = if wow::active() { wow::com_vtable(&VT32.0, &ARGC32) as *const usize } else { VT64.0.as_ptr() as *const usize };
    wow::put_ptr(out, Box::into_raw(Box::new(FileStream { vtbl, refs: AtomicU32::new(1), handle, mode, name })) as usize);
    S_OK
}
unsafe extern "win64" fn SHCreateStreamOnFileEx(
    name: *const u16,
    mode: u32,
    attributes: u32,
    create: i32,
    template: usize,
    out: *mut u8,
) -> i32 {
    if template != 0 {
        return E_INVALIDARG;
    }
    open(name, mode, attributes, create != 0, out)
}
unsafe extern "win64" fn SHCreateStreamOnFileW(name: *const u16, mode: u32, out: *mut u8) -> i32 {
    open(name, mode, 0, false, out)
}
unsafe extern "win64" fn SHCreateStreamOnFileA(name: *const u8, mode: u32, out: *mut u8) -> i32 {
    let Some(name) = fs::str_a(name) else { return E_INVALIDARG };
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    open(name.as_ptr(), mode, 0, false, out)
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![SHCreateStreamOnFileEx, SHCreateStreamOnFileW, SHCreateStreamOnFileA]
}
