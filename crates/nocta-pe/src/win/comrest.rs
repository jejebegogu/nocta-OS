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
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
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
// ---- Filter vor dem Anlegen von Objekten ------------------------------------------------------------------

/// Gehaltener IActivationFilter des Programms, einer je Prozess
static FILTER: AtomicUsize = AtomicUsize::new(0);
unsafe extern "win64" fn CoRegisterActivationFilter(filter: usize) -> i32 {
    const CO_E_ALREADYINITIALIZED: i32 = 0x8004_01F1_u32 as i32;
    if filter == 0 {
        return E_INVALIDARG;
    }
    add_ref(filter);
    if FILTER.compare_exchange(0, filter, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        release(filter);
        return CO_E_ALREADYINITIALIZED;
    }
    S_OK
}
/// Der Filter darf die Klasse austauschen oder das Anlegen mit einem Fehler verbieten
/// (IActivationFilter::HandleActivation, Platz 3).
pub(super) unsafe fn filtered(clsid: [u8; 16]) -> Result<[u8; 16], i32> {
    let filter = FILTER.load(Ordering::SeqCst);
    if filter == 0 {
        return Ok(clsid);
    }
    const ACTIVATIONTYPE_UNCATEGORIZED: usize = 0;
    let b = super::heap::malloc(32) as *mut [u8; 16];
    b.write_unaligned(clsid);
    b.add(1).write_unaligned([0; 16]);
    let r = method(filter, 3, &[ACTIVATIONTYPE_UNCATEGORIZED, b as usize, b.add(1) as usize]) as i32;
    let new = b.add(1).read_unaligned();
    super::heap::free(b as *mut u8);
    match r {
        // Leer heißt: kein Ersatz
        0.. => Ok(if new == [0; 16] { clsid } else { new }),
        _ => Err(r),
    }
}

// ---- Objekte in Datenströmen -------------------------------------------------------------------------------

const IID_IPERSISTSTREAM: [u8; 16] = [0x09, 1, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
const IID_IRUNNABLEOBJECT: [u8; 16] = [0x26, 1, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
const IID_IUNKNOWN: [u8; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
const STG_E_READFAULT: i32 = 0x8003_001E_u32 as i32;

/// QueryInterface des Programms mit einer eigenen IID; Speicher auf der Halde wegen 32-Bit-Programmen
unsafe fn query(obj: usize, iid: &[u8; 16]) -> Result<usize, i32> {
    let b = super::heap::malloc(24);
    (b as *mut [u8; 16]).write_unaligned(*iid);
    wow::put_ptr(b.add(16), 0);
    let r = method(obj, 0, &[b as usize, b as usize + 16]) as i32;
    let p = wow::get_ptr(b.add(16));
    super::heap::free(b);
    if r < 0 {
        Err(r)
    } else {
        Ok(p)
    }
}
/// Die Klasse steht als CLSID am Anfang des Stroms (ISequentialStream::Read 3, Write 4).
unsafe extern "win64" fn ReadClassStm(stream: usize, clsid: *mut [u8; 16]) -> i32 {
    if stream == 0 || clsid.is_null() {
        return E_INVALIDARG;
    }
    let b = super::heap::malloc(20);
    (b as *mut [u8; 20]).write_unaligned([0; 20]);
    let r = method(stream, 3, &[b as usize, 16, b as usize + 16]) as i32;
    let (id, n) = ((b as *const [u8; 16]).read_unaligned(), (b.add(16) as *const u32).read_unaligned());
    super::heap::free(b);
    if r < 0 {
        return r;
    }
    if n != 16 {
        return STG_E_READFAULT;
    }
    clsid.write_unaligned(id);
    S_OK
}
unsafe extern "win64" fn WriteClassStm(stream: usize, clsid: *const [u8; 16]) -> i32 {
    if stream == 0 || clsid.is_null() {
        return E_INVALIDARG;
    }
    let b = super::heap::malloc(16);
    (b as *mut [u8; 16]).write_unaligned(clsid.read_unaligned());
    let r = method(stream, 4, &[b as usize, 16, 0]) as i32;
    super::heap::free(b);
    r.min(S_OK)
}
/// Klasse lesen, Objekt anlegen, über IPersistStream::Load (Platz 5) füllen und wie verlangt herausgeben
unsafe extern "win64" fn OleLoadFromStream(stream: usize, iid: usize, out: *mut u8) -> i32 {
    if out.is_null() || iid == 0 {
        return E_INVALIDARG;
    }
    wow::put_ptr(out, 0);
    let mut clsid = [0u8; 16];
    let r = ReadClassStm(stream, &mut clsid);
    if r < 0 {
        return r;
    }
    let mut p = [0u8; 8];
    let iid_unknown = wow::low_static(&IID_IUNKNOWN);
    let r = super::ole32::CoCreateInstance(clsid.as_ptr(), 0, 1, iid_unknown, p.as_mut_ptr() as *mut usize);
    let obj = wow::get_ptr(p.as_ptr());
    if r < 0 || obj == 0 {
        return r;
    }
    let r = match query(obj, &IID_IPERSISTSTREAM) {
        Err(e) => e,
        Ok(persist) => {
            let r = method(persist, 5, &[stream]) as i32;
            release(persist);
            if r < 0 {
                r
            } else {
                method(obj, 0, &[iid, out as usize]) as i32
            }
        }
    };
    release(obj);
    r
}
/// Gegenstück: Klasse (IPersist::GetClassID, Platz 3) und Inhalt (IPersistStream::Save, Platz 6)
unsafe extern "win64" fn OleSaveToStream(persist: usize, stream: usize) -> i32 {
    if persist == 0 || stream == 0 {
        return E_INVALIDARG;
    }
    let b = super::heap::malloc(16);
    (b as *mut [u8; 16]).write_unaligned([0; 16]);
    let mut r = method(persist, 3, &[b as usize]) as i32;
    if r >= 0 {
        r = WriteClassStm(stream, b as *const [u8; 16]);
    }
    super::heap::free(b);
    if r < 0 {
        return r;
    }
    method(persist, 6, &[stream, 1]) as i32
}
/// Objekte, die sich nicht starten lassen, laufen schon (IRunnableObject::Run, Platz 4).
unsafe extern "win64" fn OleRun(obj: usize) -> i32 {
    runnable(obj, 4, &[0])
}
/// Ohne IRunnableObject gibt es nichts zu sperren (Doku: S_OK)
unsafe fn runnable(obj: usize, slot: usize, args: &[usize]) -> i32 {
    if obj == 0 {
        return E_INVALIDARG;
    }
    let Ok(run) = query(obj, &IID_IRUNNABLEOBJECT) else { return S_OK };
    let r = method(run, slot, args) as i32;
    release(run);
    r
}
unsafe extern "win64" fn OleLockRunning(obj: usize, lock: i32, last_closes: i32) -> i32 {
    runnable(obj, 6, &[lock as usize, last_closes as usize])
}
/// Sagt einem Objekt, dass es in einem anderen steckt, damit es ohne dieses nicht weiterläuft
unsafe extern "win64" fn OleSetContainedObject(obj: usize, contained: i32) -> i32 {
    runnable(obj, 7, &[contained as usize])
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
/// Nicht mehr gebrauchte DLLs dürfen, müssen aber nicht entladen werden: Sie bleiben im Speicher
extern "win64" fn CoFreeUnusedLibraries() {}
extern "win64" fn CoFreeUnusedLibrariesEx(_delay: u32, _reserved: u32) {}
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
        CoRegisterActivationFilter,
        ReadClassStm,
        WriteClassStm,
        OleLoadFromStream,
        OleSaveToStream,
        OleRun,
        OleLockRunning,
        OleSetContainedObject,
        CoGetApartmentType,
        CoRegisterInitializeSpy,
        CoRevokeInitializeSpy,
        CoRegisterClassObject,
        CoRevokeClassObject,
        CoResumeClassObjects,
        CoGetClassObject,
        CoSetProxyBlanket,
        CoAllowSetForegroundWindow,
        CoFreeUnusedLibraries,
        CoFreeUnusedLibrariesEx,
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
