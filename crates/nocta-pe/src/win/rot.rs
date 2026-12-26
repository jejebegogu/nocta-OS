#![allow(non_snake_case)]
//! ole32: Tabelle der laufenden Objekte (Running Object Table) und Zuordnung von Schnittstellen zu
//! ihren Proxy-Klassen.
//!
//! Quellen: Microsoft-Dokumentation „GetRunningObjectTable“, „IRunningObjectTable“, „IEnumMoniker“,
//! „ROTFLAGS“, „IMoniker::IsEqual“, „CoRegisterPSClsid“, „CoGetPSClsid“; Reihenfolge der Methoden aus
//! den Windows-Metadaten von Microsoft.
//! Unter Windows teilen sich alle Programme einer Anmeldung die Tabelle, hier hat jedes seine eigene
//! (KI-PE-079).

use super::gfx::com::{
    fail, give, guid, interface, new, next_of, skip_of, Class, HResult, Iid, Interface, Ref, E_INVALIDARG, S_FALSE, S_OK,
};
use super::{advapi32, comrest, fs};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

const IROT: Iid = guid(0x10, 0, 0, 0xc000_0000_0000_0046);
const IENUM: Iid = guid(0x102, 0, 0, 0xc000_0000_0000_0046);
const MK_E_UNAVAILABLE: HResult = 0x8004_01E3_u32 as i32;
const MK_S_MONIKERALREADYREGISTERED: HResult = 0x0004_01E7;
const REGDB_E_IIDNOTREG: HResult = 0x8004_0155_u32 as i32;
/// ROTFLAGS: Die Tabelle hält das Objekt selbst am Leben
const REGISTRATION_KEEPS_ALIVE: u32 = 1;
/// Platz von IsEqual in der Methodentabelle von IMoniker
const IS_EQUAL: usize = 13;

struct Entry {
    cookie: u32,
    moniker: Ref,
    object: usize,
    /// Verweis auf das Objekt, wenn das Programm einen starken Eintrag verlangt hat
    _alive: Option<Ref>,
    changed: u64,
}
static ENTRIES: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

struct Rot;
impl Class for Rot {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&ROT] }
    }
}
interface!(ROT, [IROT], {
    register => b"wwwww", revoke => b"ww", is_running => b"ww", object => b"www",
    note_change => b"www", last_change => b"www", enum_running => b"ww",
});

/// Eintrag zu einem gleichen Moniker. Das Vergleichen ruft das Programm, also ohne die Sperre.
unsafe fn find(moniker: usize) -> Option<u32> {
    let known: Vec<(u32, Ref)> = ENTRIES.lock().unwrap().iter().map(|e| (e.cookie, e.moniker.clone())).collect();
    known.into_iter().find(|(_, m)| comrest::method(m.ptr(), IS_EQUAL, &[moniker]) as i32 == S_OK).map(|(c, _)| c)
}
/// Ist ein gleicher Moniker angemeldet?
pub(super) unsafe fn contains(moniker: usize) -> bool {
    find(moniker).is_some()
}
fn entry<R>(cookie: u32, f: impl FnOnce(&mut Entry) -> R) -> Option<R> {
    ENTRIES.lock().unwrap().iter_mut().find(|e| e.cookie == cookie).map(f)
}

unsafe extern "win64" fn register(_: usize, flags: u32, object: usize, moniker: usize, cookie: *mut u32) -> HResult {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    if object == 0 || moniker == 0 || cookie.is_null() {
        return E_INVALIDARG;
    }
    let twice = find(moniker).is_some();
    let c = NEXT.fetch_add(1, Ordering::SeqCst);
    let alive = (flags & REGISTRATION_KEEPS_ALIVE != 0).then(|| Ref::new(object));
    let e = Entry { cookie: c, moniker: Ref::new(moniker), object, _alive: alive, changed: fs::now_filetime() };
    ENTRIES.lock().unwrap().push(e);
    cookie.write_unaligned(c);
    if twice {
        MK_S_MONIKERALREADYREGISTERED
    } else {
        S_OK
    }
}
unsafe extern "win64" fn revoke(_: usize, cookie: u32) -> HResult {
    let gone = {
        let mut v = ENTRIES.lock().unwrap();
        v.iter().position(|e| e.cookie == cookie).map(|i| v.remove(i))
    };
    // Release des Programms erst ohne die Sperre
    match gone {
        Some(_) => S_OK,
        None => E_INVALIDARG,
    }
}
unsafe extern "win64" fn is_running(_: usize, moniker: usize) -> HResult {
    if moniker == 0 {
        return E_INVALIDARG;
    }
    find(moniker).map_or(S_FALSE, |_| S_OK)
}
unsafe extern "win64" fn object(_: usize, moniker: usize, out: *mut u8) -> HResult {
    if moniker == 0 || out.is_null() {
        return E_INVALIDARG;
    }
    match find(moniker).and_then(|c| entry(c, |e| e.object)) {
        Some(o) => {
            Ref::new(o).put(out);
            S_OK
        }
        None => fail(out, MK_E_UNAVAILABLE),
    }
}
unsafe extern "win64" fn note_change(_: usize, cookie: u32, time: *const u64) -> HResult {
    if time.is_null() {
        return E_INVALIDARG;
    }
    let t = time.read_unaligned();
    entry(cookie, |e| e.changed = t).map_or(E_INVALIDARG, |_| S_OK)
}
unsafe extern "win64" fn last_change(_: usize, moniker: usize, out: *mut u64) -> HResult {
    if moniker == 0 || out.is_null() {
        return E_INVALIDARG;
    }
    match find(moniker).and_then(|c| entry(c, |e| e.changed)) {
        Some(t) => {
            out.write_unaligned(t);
            S_OK
        }
        None => MK_E_UNAVAILABLE,
    }
}
unsafe extern "win64" fn enum_running(_: usize, out: *mut u8) -> HResult {
    let list = ENTRIES.lock().unwrap().iter().map(|e| e.moniker.clone()).collect();
    give(out, Monikers { list, at: Mutex::new(0) })
}

/// Momentaufnahme der angemeldeten Moniker
struct Monikers {
    list: Vec<Ref>,
    at: Mutex<usize>,
}
impl Class for Monikers {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&MONIKERS] }
    }
}
interface!(MONIKERS, [IENUM], { next => b"wwww", skip => b"ww", reset => b"w", clone => b"ww" });

unsafe extern "win64" fn next(this: usize, n: u32, out: *mut u8, got: *mut u32) -> HResult {
    next_of(&data(this).list, &data(this).at, n, out, got)
}
unsafe extern "win64" fn skip(this: usize, n: u32) -> HResult {
    skip_of(data(this).list.len(), &data(this).at, n)
}
unsafe extern "win64" fn reset(this: usize) -> HResult {
    *data(this).at.lock().unwrap() = 0;
    S_OK
}
unsafe extern "win64" fn clone(this: usize, out: *mut u8) -> HResult {
    let at = *data(this).at.lock().unwrap();
    give(out, Monikers { list: data(this).list.clone(), at: Mutex::new(at) })
}
unsafe fn data<'a>(this: usize) -> &'a Monikers {
    super::gfx::com::data(this)
}

pub(super) unsafe extern "win64" fn GetRunningObjectTable(reserved: u32, out: *mut u8) -> HResult {
    static TABLE: OnceLock<usize> = OnceLock::new();
    if reserved != 0 || out.is_null() {
        return E_INVALIDARG;
    }
    let table = *TABLE.get_or_init(|| new(Rot));
    Ref::new(table).put(out);
    S_OK
}

// ---- Proxy-Klassen -----------------------------------------------------------------------------------

static PROXIES: Mutex<Vec<(Iid, Iid)>> = Mutex::new(Vec::new());

/// Gilt laut Dokumentation nur für den Prozess, der ruft
unsafe extern "win64" fn CoRegisterPSClsid(iid: *const Iid, class: *const Iid) -> HResult {
    if iid.is_null() || class.is_null() {
        return E_INVALIDARG;
    }
    let (iid, class) = (iid.read_unaligned(), class.read_unaligned());
    let mut v = PROXIES.lock().unwrap();
    v.retain(|(i, _)| *i != iid);
    v.push((iid, class));
    S_OK
}
unsafe extern "win64" fn CoGetPSClsid(iid: *const Iid, class: *mut Iid) -> HResult {
    const HKEY_CLASSES_ROOT: usize = 0x8000_0000;
    if iid.is_null() || class.is_null() {
        return E_INVALIDARG;
    }
    let iid = iid.read_unaligned();
    let own = PROXIES.lock().unwrap().iter().find(|(i, _)| *i == iid).map(|(_, c)| *c);
    let registered = || {
        let key = format!("Interface\\{}\\ProxyStubClsid32", super::ole32::guid_string(iid.as_ptr()));
        super::ole32::parse_guid(&advapi32::default_string(HKEY_CLASSES_ROOT, &key)?)
    };
    match own.or_else(registered) {
        Some(c) => {
            class.write_unaligned(c);
            S_OK
        }
        None => REGDB_E_IIDNOTREG,
    }
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![GetRunningObjectTable, CoRegisterPSClsid, CoGetPSClsid]
}
