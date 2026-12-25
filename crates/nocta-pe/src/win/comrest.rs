#![allow(non_snake_case)]
//! ole32: Klassenanmeldung im eigenen Prozess, Weitergabe zwischen Threads, Ströme über HGLOBAL.
//!
//! Quellen: Microsoft-Dokumentation „CoGetApartmentType“, „CoRegisterInitializeSpy“,
//! „IInitializeSpy“, „CoRegisterClassObject“, „CoGetClassObject“,
//! „CoMarshalInterThreadInterfaceInStream“, „CreateStreamOnHGlobal“, „ReleaseStgMedium“,
//! „PropVariantCopy“, „OleDuplicateData“, „DoDragDrop“.
//!
//! Grenzen (KI-PE-073): Klassen sind nur im eigenen Prozess zu finden, weil es keine
//! COM-Aufrufe über Prozessgrenzen gibt. Zwischen Threads wandert der Zeiger selbst; Aufrufe
//! werden nicht in den Thread des Besitzers umgeleitet. Verbunddokumente gibt es nicht.

use super::ole32::{apartment, CoTaskMemAlloc};
use crate::wow;
use std::cell::RefCell;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

const S_OK: i32 = 0;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
const E_POINTER: i32 = 0x8000_4003_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
const CO_E_NOTINITIALIZED: i32 = 0x8004_01F0_u32 as i32;
const REGDB_E_CLASSNOTREG: i32 = 0x8004_0154_u32 as i32;
const DRAGDROP_S_CANCEL: i32 = 0x0004_0101;
const STG_E_INVALIDPARAMETER: i32 = 0x8003_0057_u32 as i32;

/// Methode `slot` der COM-Schnittstelle `obj` des Programms aufrufen
pub(super) unsafe fn method(obj: usize, slot: usize, args: &[usize]) -> usize {
    let vt = wow::get_ptr(obj as *const u8);
    let f = wow::get_ptr((vt as *const u8).add(slot * wow::ptr_size()));
    let mut a = vec![obj];
    a.extend_from_slice(args);
    wow::call_app(f, &a)
}
unsafe fn add_ref(obj: usize) {
    method(obj, 1, &[]);
}
unsafe fn release(obj: usize) {
    method(obj, 2, &[]);
}

// ---- Apartments ----------------------------------------------------------------------------------

/// APTTYPE: STA 0, MTA 1, MAINSTA 3; Zusatz immer „keiner“
unsafe extern "win64" fn CoGetApartmentType(kind: *mut i32, qualifier: *mut i32) -> i32 {
    if kind.is_null() || qualifier.is_null() {
        return E_INVALIDARG;
    }
    let k = apartment();
    kind.write_unaligned(k.unwrap_or(-1)); // APTTYPE_CURRENT
    qualifier.write_unaligned(0);
    if k.is_some() {
        S_OK
    } else {
        CO_E_NOTINITIALIZED
    }
}

thread_local! {
    /// Beobachter dieses Threads: Kennzahl und IInitializeSpy
    static SPIES: RefCell<Vec<(u32, usize)>> = const { RefCell::new(Vec::new()) };
}
static NEXT: AtomicU32 = AtomicU32::new(1);

/// Beobachter benachrichtigen: `slot` 3 vor/4 nach CoInitializeEx, 5 vor/6 nach CoUninitialize.
/// Der Rückgabewert von PostInitialize ersetzt das Ergebnis von CoInitializeEx.
pub(super) fn spy(slot: usize, args: &[usize]) -> Option<i32> {
    let list = SPIES.with(|s| s.borrow().clone());
    let mut last = None;
    for (_, obj) in list {
        // SAFETY: angemeldete Schnittstelle; das Programm hält sie bis CoRevokeInitializeSpy gültig
        last = Some(unsafe { method(obj, slot, args) } as i32);
    }
    last
}
unsafe extern "win64" fn CoRegisterInitializeSpy(obj: usize, cookie: *mut u64) -> i32 {
    if obj == 0 || cookie.is_null() {
        return E_INVALIDARG;
    }
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    add_ref(obj);
    SPIES.with(|s| s.borrow_mut().push((id, obj)));
    cookie.write_unaligned(id as u64);
    S_OK
}
unsafe extern "win64" fn CoRevokeInitializeSpy(cookie: u64) -> i32 {
    let found = SPIES.with(|s| {
        let mut v = s.borrow_mut();
        v.iter().position(|(id, _)| *id as u64 == cookie).map(|i| v.remove(i).1)
    });
    match found {
        Some(obj) => {
            release(obj);
            S_OK
        }
        None => E_INVALIDARG,
    }
}

// ---- Klassen des eigenen Prozesses ---------------------------------------------------------------

struct Class {
    cookie: u32,
    clsid: [u8; 16],
    obj: usize,
}
static CLASSES: Mutex<Vec<Class>> = Mutex::new(Vec::new());

unsafe extern "win64" fn CoRegisterClassObject(clsid: *const u8, obj: usize, _ctx: u32, _flags: u32, cookie: *mut u32) -> i32 {
    if clsid.is_null() || obj == 0 || cookie.is_null() {
        return E_INVALIDARG;
    }
    let mut id = [0u8; 16];
    std::ptr::copy_nonoverlapping(clsid, id.as_mut_ptr(), 16);
    add_ref(obj);
    let c = NEXT.fetch_add(1, Ordering::SeqCst);
    CLASSES.lock().unwrap().push(Class { cookie: c, clsid: id, obj });
    cookie.write_unaligned(c);
    S_OK
}
unsafe extern "win64" fn CoRevokeClassObject(cookie: u32) -> i32 {
    let found = {
        let mut v = CLASSES.lock().unwrap();
        v.iter().position(|c| c.cookie == cookie).map(|i| v.remove(i).obj)
    };
    match found {
        Some(obj) => {
            release(obj);
            S_OK
        }
        None => E_INVALIDARG,
    }
}
fn class(clsid: &[u8]) -> Option<usize> {
    CLASSES.lock().unwrap().iter().find(|c| c.clsid == clsid).map(|c| c.obj)
}
/// CoCreateInstance für eine angemeldete Klasse
///
/// # Safety
/// `clsid` zeigt auf 16 Bytes, `out` auf einen beschreibbaren Zeiger.
pub(super) unsafe fn create(clsid: *const u8, outer: usize, iid: *const u8, out: *mut u8) -> Option<i32> {
    let factory = class(std::slice::from_raw_parts(clsid, 16))?;
    Some(method(factory, 3, &[outer, iid as usize, out as usize]) as i32)
}
/// Angemeldete Klassen sind sofort zu finden; es gibt nichts freizuschalten
extern "win64" fn CoResumeClassObjects() -> i32 {
    S_OK
}
pub(super) unsafe extern "win64" fn CoGetClassObject(clsid: *const u8, _ctx: u32, _server: usize, iid: usize, out: *mut u8) -> i32 {
    if out.is_null() || clsid.is_null() {
        return E_POINTER;
    }
    wow::put_ptr(out, 0);
    match class(std::slice::from_raw_parts(clsid, 16)) {
        Some(obj) => method(obj, 0, &[iid, out as usize]) as i32,
        None => REGDB_E_CLASSNOTREG,
    }
}
/// Nur für Stellvertreter fremder Objekte; davon gibt es keine
#[allow(clippy::too_many_arguments)]
extern "win64" fn CoSetProxyBlanket(
    _proxy: usize,
    _authn: u32,
    _authz: u32,
    _principal: usize,
    _level: u32,
    _imp: u32,
    _info: usize,
    _caps: u32,
) -> i32 {
    E_NOINTERFACE
}
/// Verbindungen aus anderen Prozessen gibt es nicht zu trennen
extern "win64" fn CoDisconnectObject(_obj: usize, _reserved: u32) -> i32 {
    S_OK
}
/// Andere Prozesse dürfen den Vordergrund nie nehmen; darüber entscheidet der Compositor
extern "win64" fn CoAllowSetForegroundWindow(_obj: usize, _reserved: usize) -> i32 {
    S_OK
}

// ---- Weitergabe zwischen Threads -----------------------------------------------------------------

unsafe extern "win64" fn CoMarshalInterThreadInterfaceInStream(iid: usize, obj: usize, out: *mut u8) -> i32 {
    if out.is_null() || obj == 0 {
        return E_INVALIDARG;
    }
    wow::put_ptr(out, 0);
    let mut own = [0u8; 8];
    let hr = method(obj, 0, &[iid, own.as_mut_ptr() as usize]) as i32;
    if hr < 0 {
        return hr;
    }
    let p = wow::get_ptr(own.as_ptr());
    wow::put_ptr(out, super::memstream::new(p.to_le_bytes().to_vec()));
    S_OK
}
unsafe extern "win64" fn CoGetInterfaceAndReleaseStream(stream: usize, iid: usize, out: *mut u8) -> i32 {
    if stream == 0 || out.is_null() {
        return E_INVALIDARG;
    }
    wow::put_ptr(out, 0);
    let mut b = [0u8; 8];
    let mut n = 0u32;
    method(stream, 3, &[b.as_mut_ptr() as usize, 8, &mut n as *mut u32 as usize]);
    release(stream);
    let obj = usize::from_le_bytes(b);
    if n != 8 || obj == 0 {
        return E_INVALIDARG;
    }
    let hr = method(obj, 0, &[iid, out as usize]) as i32;
    release(obj);
    hr
}
unsafe extern "win64" fn RoGetAgileReference(_options: u32, _iid: usize, _obj: usize, out: *mut u8) -> i32 {
    if !out.is_null() {
        wow::put_ptr(out, 0);
    }
    E_NOTIMPL
}

// ---- Ströme und Speicherblöcke -------------------------------------------------------------------

unsafe extern "win64" fn CreateStreamOnHGlobal(h: usize, delete: i32, out: *mut u8) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let data = if h == 0 { Vec::new() } else { std::slice::from_raw_parts(h as *const u8, super::heap::size(h as *const u8)).to_vec() };
    wow::put_ptr(out, super::memstream::on_global(data, h, delete != 0));
    S_OK
}
unsafe extern "win64" fn GetHGlobalFromStream(stream: usize, out: *mut u8) -> i32 {
    if stream == 0 || out.is_null() {
        return E_INVALIDARG;
    }
    match super::memstream::global(stream) {
        Some(h) => {
            wow::put_ptr(out, h);
            S_OK
        }
        None => E_INVALIDARG,
    }
}
/// Verbunddokumente (Structured Storage) gibt es nicht
unsafe extern "win64" fn CreateILockBytesOnHGlobal(_h: usize, _delete: i32, out: *mut u8) -> i32 {
    if !out.is_null() {
        wow::put_ptr(out, 0);
    }
    E_NOTIMPL
}
unsafe extern "win64" fn GetHGlobalFromILockBytes(_bytes: usize, out: *mut u8) -> i32 {
    if !out.is_null() {
        wow::put_ptr(out, 0);
    }
    E_INVALIDARG
}
unsafe extern "win64" fn StgCreateDocfileOnILockBytes(_bytes: usize, _mode: u32, _reserved: u32, out: *mut u8) -> i32 {
    if !out.is_null() {
        wow::put_ptr(out, 0);
    }
    E_NOTIMPL
}

/// Kopie eines Speicherblocks der Zwischenablage; GDI-Objekte (Bitmap, Palette) werden abgelehnt
unsafe extern "win64" fn OleDuplicateData(h: usize, format: u16, _flags: u32) -> usize {
    if h == 0 || matches!(format, 2 | 3 | 9 | 14) {
        return 0; // CF_BITMAP, CF_METAFILEPICT, CF_PALETTE, CF_ENHMETAFILE
    }
    let n = super::heap::size(h as *const u8);
    let p = super::heap::malloc(n.max(1));
    if !p.is_null() {
        std::ptr::copy_nonoverlapping(h as *const u8, p, n);
    }
    p as usize
}
/// STGMEDIUM { tymed, Inhalt, pUnkForRelease }
unsafe extern "win64" fn ReleaseStgMedium(m: *mut u8) {
    if m.is_null() {
        return;
    }
    let ps = wow::ptr_size();
    let (data, owner) = (wow::get_ptr(m.add(ps)), wow::get_ptr(m.add(2 * ps)));
    match (m as *const u32).read_unaligned() {
        // Mit Besitzer gibt dieser den Speicher frei
        1 if owner == 0 => super::heap::free(data as *mut u8), // TYMED_HGLOBAL
        2 => super::ole32::CoTaskMemFree(data as *mut u8),     // TYMED_FILE: Dateiname
        4 | 8 if data != 0 => release(data),                   // TYMED_ISTREAM, TYMED_ISTORAGE
        16 if owner == 0 => {
            super::gdi32::DeleteObject(data); // TYMED_GDI
        }
        _ => {}
    }
    if owner != 0 {
        release(owner);
    }
    std::ptr::write_bytes(m, 0, 3 * ps);
}
/// Dieselben Typen wie PropVariantClear
unsafe extern "win64" fn PropVariantCopy(dst: *mut u8, src: *const u8) -> i32 {
    if dst.is_null() || src.is_null() {
        return E_INVALIDARG;
    }
    let ps = wow::ptr_size();
    let copy = |p: usize, n: usize| -> Option<usize> {
        if p == 0 {
            return Some(0);
        }
        let q = CoTaskMemAlloc(n.max(1));
        if q.is_null() {
            return None;
        }
        std::ptr::copy_nonoverlapping(p as *const u8, q, n);
        Some(q as usize)
    };
    let p = wow::get_ptr(src.add(8));
    let (off, new) = match (src as *const u16).read_unaligned() {
        30 => (8, copy(p, if p == 0 { 0 } else { libc::strlen(p as *const libc::c_char) + 1 })),
        31 => (8, copy(p, if p == 0 { 0 } else { (0..).take_while(|&i| *(p as *const u16).add(i) != 0).count() * 2 + 2 })),
        72 => (8, copy(p, 16)),
        65 => (8 + ps, copy(wow::get_ptr(src.add(8 + ps)), (src.add(8) as *const u32).read_unaligned() as usize)),
        0..=28 => {
            std::ptr::write_bytes(dst, 0, 8 + 2 * ps);
            return super::oleaut32::VariantCopy(dst, src) as i32;
        }
        _ => return STG_E_INVALIDPARAMETER,
    };
    let Some(new) = new else { return E_OUTOFMEMORY };
    std::ptr::copy_nonoverlapping(src, dst, 8 + 2 * ps);
    wow::put_ptr(dst.add(off), new);
    S_OK
}
/// Ziehen aus Programmen heraus geht noch nicht: Der Vorgang gilt sofort als abgebrochen
unsafe extern "win64" fn DoDragDrop(_data: usize, _source: usize, _allowed: u32, effect: *mut u32) -> i32 {
    if !effect.is_null() {
        effect.write_unaligned(0); // DROPEFFECT_NONE
    }
    DRAGDROP_S_CANCEL
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        CoDisconnectObject,
        CoGetApartmentType,
        CoRegisterInitializeSpy,
        CoRevokeInitializeSpy,
        CoRegisterClassObject,
        CoRevokeClassObject,
        CoResumeClassObjects,
        CoGetClassObject,
        CoSetProxyBlanket,
        CoAllowSetForegroundWindow,
        CoMarshalInterThreadInterfaceInStream,
        CoGetInterfaceAndReleaseStream,
        RoGetAgileReference,
        CreateStreamOnHGlobal,
        GetHGlobalFromStream,
        CreateILockBytesOnHGlobal,
        GetHGlobalFromILockBytes,
        StgCreateDocfileOnILockBytes,
        OleDuplicateData,
        ReleaseStgMedium,
        PropVariantCopy,
        DoDragDrop,
    ]
}
