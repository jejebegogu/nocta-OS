//! ole32: COM-Grundgerüst (W7).
//!
//! Apartment-Initialisierung und Aufgabenspeicher sind echt. COM-Klassen: ShellLink
//! (Verknüpfungen, `shelllink.rs`); für alle anderen meldet CoCreateInstance ehrlich
//! REGDB_E_CLASSNOTREG (KI-PE-013).

#![allow(non_snake_case)]

use std::cell::Cell;

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_INVALIDARG: i32 = 0x8007_0057u32 as i32;
const RPC_S_SERVER_UNAVAILABLE: i32 = 0x8007_06BAu32 as i32;
const CO_S_NOTALLINTERFACES: i32 = 0x0008_0012;
const RPC_E_CHANGED_MODE: i32 = 0x8001_0106u32 as i32;
const E_POINTER: i32 = 0x8000_4003u32 as i32;
const REGDB_E_CLASSNOTREG: i32 = 0x8004_0154u32 as i32;

thread_local! {
    /// Wie oft dieser Thread COM initialisiert hat.
    static INIT: Cell<u32> = const { Cell::new(0) };
    /// Apartment dieses Threads laut erster Initialisierung: true = Singlethreaded
    static STA: Cell<bool> = const { Cell::new(false) };
}

/// APTTYPE dieses Threads: 0 STA, 1 MTA, 3 STA des Hauptthreads; None ohne Initialisierung
pub(super) fn apartment() -> Option<i32> {
    // SAFETY: getpid und gettid haben keine Vorbedingungen
    let main = unsafe { libc::getpid() == libc::gettid() };
    (INIT.with(Cell::get) > 0).then(|| match (STA.with(Cell::get), main) {
        (true, true) => 3,
        (true, false) => 0,
        (false, _) => 1,
    })
}

/// COINIT-Werte: 0x2 = COINIT_APARTMENTTHREADED. Ein Thread kann sein Apartment nicht wechseln.
pub(super) fn init(model: u32) -> i32 {
    super::comrest::spy(3, &[model as usize, INIT.with(Cell::get) as usize]);
    let sta = model & 2 != 0;
    let hr = match INIT.with(Cell::get) {
        0 => {
            STA.with(|s| s.set(sta));
            S_OK
        }
        _ if STA.with(Cell::get) != sta => RPC_E_CHANGED_MODE,
        _ => S_FALSE,
    };
    if hr >= 0 {
        INIT.with(|c| c.set(c.get() + 1));
    }
    super::comrest::spy(4, &[hr as usize, model as usize, INIT.with(Cell::get) as usize]).unwrap_or(hr)
}
pub(super) fn uninit() {
    super::comrest::spy(5, &[INIT.with(Cell::get) as usize]);
    INIT.with(|c| c.set(c.get().saturating_sub(1)));
    super::comrest::spy(6, &[INIT.with(Cell::get) as usize]);
}

extern "win64" fn CoInitialize(_reserved: usize) -> i32 {
    init(2)
}
extern "win64" fn CoInitializeEx(_reserved: usize, model: u32) -> i32 {
    init(model)
}
/// Sicherheitsvorgaben gelten für Aufrufe über Prozessgrenzen; die gibt es nicht
#[allow(clippy::too_many_arguments)]
extern "win64" fn CoInitializeSecurity(
    _sd: usize,
    _count: i32,
    _services: usize,
    _res: usize,
    _authn: u32,
    _imp: u32,
    _list: usize,
    _caps: u32,
    _res3: usize,
) -> i32 {
    0
}
extern "win64" fn CoUninitialize() {
    uninit()
}
extern "win64" fn OleInitialize(_reserved: usize) -> i32 {
    init(2)
}
extern "win64" fn OleUninitialize() {
    uninit()
}

// ---- Ziel für Ziehen & Ablegen (RegisterDragDrop) ----------------------------------------------
// Die Registrierung ist echt: das IDropTarget wird je Fenster gehalten (AddRef/Release laut Doku).
// Ablegen aus anderen Wayland-Programmen wird noch nicht an diese Ziele zugestellt (KI-PE-023);
// DoDragDrop (Ziehen aus dem Programm heraus) fehlt und bricht beim Aufruf ehrlich ab.

const DRAGDROP_E_NOTREGISTERED: i32 = 0x8004_0100u32 as i32;
const DRAGDROP_E_ALREADYREGISTERED: i32 = 0x8004_0101u32 as i32;
const DRAGDROP_E_INVALIDHWND: i32 = 0x8004_0102u32 as i32;
const E_OUTOFMEMORY: i32 = 0x8007_000Eu32 as i32;

static DROP_TARGETS: std::sync::Mutex<Vec<(usize, usize)>> = std::sync::Mutex::new(Vec::new());

/// Ruft IUnknown::AddRef (Platz 1) bzw. Release (Platz 2) eines Programmobjekts auf.
fn unknown_call(obj: usize, slot: usize) {
    // SAFETY: obj ist ein COM-Objekt des Programms; Vtable-Zeiger am Anfang, Platz `slot`
    // ist laut IUnknown AddRef/Release mit nur dem this-Zeiger als Argument
    unsafe {
        let ps = crate::wow::ptr_size();
        let vt = crate::wow::get_ptr(obj as *const u8);
        let f = crate::wow::get_ptr((vt + slot * ps) as *const u8);
        crate::wow::call_app(f, &[obj]);
    }
}

extern "win64" fn RegisterDragDrop(hwnd: usize, target: usize) -> i32 {
    if target == 0 {
        return E_INVALIDARG;
    }
    if !super::user32::is_window(hwnd) {
        return DRAGDROP_E_INVALIDHWND;
    }
    if INIT.with(|c| c.get()) == 0 {
        return E_OUTOFMEMORY; // Doku: ohne OleInitialize
    }
    let mut t = DROP_TARGETS.lock().unwrap();
    if t.iter().any(|&(h, _)| h == hwnd) {
        return DRAGDROP_E_ALREADYREGISTERED;
    }
    t.push((hwnd, target));
    drop(t);
    unknown_call(target, 1);
    S_OK
}

extern "win64" fn RevokeDragDrop(hwnd: usize) -> i32 {
    let mut t = DROP_TARGETS.lock().unwrap();
    let Some(i) = t.iter().position(|&(h, _)| h == hwnd) else { return DRAGDROP_E_NOTREGISTERED };
    let (_, target) = t.remove(i);
    drop(t);
    unknown_call(target, 2);
    S_OK
}

pub(super) fn guid_string(g: *const u8) -> String {
    if g.is_null() {
        return "(null)".into();
    }
    // SAFETY: GUID ist 16 Bytes groß; Zeiger stammt vom Programm.
    let b = unsafe { std::slice::from_raw_parts(g, 16) };
    let d1 = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let d2 = u16::from_le_bytes([b[4], b[5]]);
    let d3 = u16::from_le_bytes([b[6], b[7]]);
    format!(
        "{{{d1:08X}-{d2:04X}-{d3:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

/// IsEqualGUID (auch IsEqualIID, IsEqualCLSID): in den Kopfdateien ein Makro, Delphi ruft den Export
unsafe extern "win64" fn IsEqualGUID(a: *const [u8; 16], b: *const [u8; 16]) -> i32 {
    (a == b || !a.is_null() && !b.is_null() && *a == *b) as i32
}

/// StringFromGUID2: schreibt "{XXXXXXXX-...}" (39 Zeichen inkl. NUL); liefert die Länge inkl. NUL oder 0
unsafe extern "win64" fn StringFromGUID2(g: *const u8, out: *mut u16, cch: i32) -> i32 {
    if g.is_null() || out.is_null() {
        return 0;
    }
    let s: Vec<u16> = guid_string(g).encode_utf16().chain([0]).collect();
    if (cch as usize) < s.len() {
        return 0;
    }
    // SAFETY: Puffer laut Aufrufer cch Zeichen groß, oben geprüft.
    std::ptr::copy_nonoverlapping(s.as_ptr(), out, s.len());
    s.len() as i32
}

/// StringFromCLSID/StringFromIID: Zeichenkette über CoTaskMemAlloc
unsafe extern "win64" fn StringFromCLSID(g: *const u8, out: *mut usize) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    let s: Vec<u16> = guid_string(g).encode_utf16().chain([0]).collect();
    let p = CoTaskMemAlloc(s.len() * 2) as *mut u16;
    if p.is_null() {
        return E_OUTOFMEMORY;
    }
    // SAFETY: p wurde eben mit passender Größe angelegt.
    std::ptr::copy_nonoverlapping(s.as_ptr(), p, s.len());
    crate::wow::put_ptr(out as *mut u8, p as usize);
    S_OK
}

unsafe extern "win64" fn StringFromIID(g: *const u8, out: *mut usize) -> i32 {
    StringFromCLSID(g, out)
}

pub(super) unsafe extern "win64" fn CoCreateInstance(clsid: *const u8, outer: usize, _ctx: u32, iid: *const u8, out: *mut usize) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    crate::wow::put_ptr(out as *mut u8, 0);
    let class;
    let mut clsid = clsid;
    if !clsid.is_null() {
        class = match super::comrest::filtered((clsid as *const [u8; 16]).read_unaligned()) {
            Ok(c) => c,
            Err(e) => return e,
        };
        clsid = class.as_ptr();
    }
    if !clsid.is_null() && std::slice::from_raw_parts(clsid, 16) == super::shelllink::CLSID_SHELLLINK {
        return super::shelllink::create(iid, out);
    }
    if !clsid.is_null() {
        if let Some(r) = super::user32::file_dialog_create(std::slice::from_raw_parts(clsid, 16), iid, out) {
            return r;
        }
    }
    if !clsid.is_null() && (clsid as *const [u8; 16]).read_unaligned() == super::mmdevapi::CLSID_ENUMERATOR {
        return super::mmdevapi::create(iid, out);
    }
    if !clsid.is_null() {
        let class = (clsid as *const [u8; 16]).read_unaligned();
        if class == super::netlist::CLASS {
            return super::netlist::create(iid as *const [u8; 16], out as *mut u8);
        }
        if class == super::mlang::CLASS {
            return super::mlang::create(iid as *const [u8; 16], out as *mut u8);
        }
        if class == super::accprop::CLASS {
            return super::accprop::create(iid as *const [u8; 16], out as *mut u8);
        }
        if class == super::knownfolders::CLASS {
            return super::knownfolders::create(iid as *const [u8; 16], out as *mut u8);
        }
        if super::ink::CLASSES.iter().any(|(c, _)| *c == class) {
            return super::ink::create(&class, iid as *const [u8; 16], out as *mut u8);
        }
        if super::webbrowser::CLASSES.iter().any(|(c, _)| *c == class) {
            return super::webbrowser::create(iid as *const [u8; 16], out as *mut u8);
        }
        if super::msxml::CLASSES.iter().any(|(c, _)| *c == class) {
            return super::msxml::create(&class, iid as *const [u8; 16], out as *mut u8);
        }
        if super::wic::CLSIDS.contains(&class) {
            return super::wic::create(iid, out as *mut u8);
        }
        if super::wic::is_decoder(&class) {
            return super::wic::create_any_decoder(iid, out as *mut u8);
        }
    }
    // Vom Programm selbst angemeldete Klasse: IClassFactory (Platz 3: CreateInstance)
    if !clsid.is_null() {
        if let Some(r) = super::comrest::create(clsid, outer, iid, out as *mut u8) {
            return r;
        }
    }
    // Manche Programme fragen im Sekundentakt nach: jede Klasse nur einmal melden
    static TOLD: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let name = guid_string(clsid);
    let mut told = TOLD.lock().unwrap();
    if !told.contains(&name) {
        eprintln!(
            "nocta-pe: COM-Klasse {name} ist nicht verfügbar (bisher ShellLink, FileOpenDialog, FileSaveDialog, MMDeviceEnumerator, WICImagingFactory, NetworkListManager, InkDisp, WebBrowser)."
        );
        told.push(name);
    }
    REGDB_E_CLASSNOTREG
}

/// Ein Objekt anlegen und gleich nach mehreren Schnittstellen fragen. MULTI_QI: {IID*, Zeiger, HRESULT}
unsafe extern "win64" fn CoCreateInstanceEx(clsid: *const u8, outer: usize, ctx: u32, server: usize, n: u32, qi: *mut u8) -> i32 {
    const IID_IUNKNOWN: [u8; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46];
    if qi.is_null() || n == 0 {
        return E_INVALIDARG;
    }
    if server != 0 {
        return RPC_S_SERVER_UNAVAILABLE; // Objekte auf anderen Rechnern gibt es nicht
    }
    let ps = crate::wow::ptr_size();
    let entry = |i: u32| qi.add(i as usize * if ps == 8 { 24 } else { 12 });
    // Mit einem äußeren Objekt darf nur IUnknown verlangt werden; der erste Zeiger zählt für alle
    let mut unk = [0u8; 8];
    let r = CoCreateInstance(clsid, outer, ctx, crate::wow::low_static(&IID_IUNKNOWN), unk.as_mut_ptr() as *mut usize);
    let obj = crate::wow::get_ptr(unk.as_ptr());
    let mut ok = 0;
    for i in 0..n {
        let e = entry(i);
        crate::wow::put_ptr(e.add(ps), 0);
        let hr = if r < 0 { r } else { super::comrest::method(obj, 0, &[crate::wow::get_ptr(e), e.add(ps) as usize]) as i32 };
        (e.add(2 * ps) as *mut i32).write_unaligned(hr);
        ok += (hr >= 0) as u32;
    }
    if r < 0 {
        return r;
    }
    super::comrest::method(obj, 2, &[]);
    match ok {
        0 => E_NOINTERFACE as i32,
        k if k == n => S_OK,
        _ => CO_S_NOTALLINTERFACES,
    }
}

pub(super) unsafe extern "win64" fn CoTaskMemAlloc(n: usize) -> *mut u8 {
    super::heap::malloc(n.max(1))
}
unsafe extern "win64" fn CoTaskMemRealloc(p: *mut u8, n: usize) -> *mut u8 {
    super::heap::realloc(p, n.max(1))
}
pub(super) unsafe extern "win64" fn CoTaskMemFree(p: *mut u8) {
    super::heap::free(p)
}

// ---- IMalloc (CoGetMalloc, SHGetMalloc) -------------------------------------------------------
// Ein einziges Objekt für den Prozess, wie der Task-Allokator unter Windows; die Methoden sind
// CoTaskMem*. Methodenreihenfolge laut objidl.h: IUnknown, Alloc, Realloc, Free, GetSize,
// DidAlloc, HeapMinimize.

const IID_IUNKNOWN: [u8; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
const IID_IMALLOC: [u8; 16] = [2, 0, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
const E_NOINTERFACE: u32 = 0x8000_4002;

unsafe extern "win64" fn malloc_qi(this: usize, iid: *const u8, out: *mut u8) -> u32 {
    if out.is_null() {
        return 0x8000_4003; // E_POINTER
    }
    let id = std::slice::from_raw_parts(iid, 16);
    if id == IID_IUNKNOWN || id == IID_IMALLOC {
        crate::wow::put_ptr(out, this);
        0
    } else {
        crate::wow::put_ptr(out, 0);
        E_NOINTERFACE
    }
}
/// Das Objekt lebt so lange wie der Prozess: Zähler sind ohne Wirkung (Rückgabe ≥ 1)
extern "win64" fn malloc_addref(_this: usize) -> u32 {
    1
}
extern "win64" fn malloc_release(_this: usize) -> u32 {
    1
}
unsafe extern "win64" fn malloc_alloc(_this: usize, n: usize) -> *mut u8 {
    CoTaskMemAlloc(n)
}
unsafe extern "win64" fn malloc_realloc(_this: usize, p: *mut u8, n: usize) -> *mut u8 {
    CoTaskMemRealloc(p, n)
}
unsafe extern "win64" fn malloc_free(_this: usize, p: *mut u8) {
    CoTaskMemFree(p)
}
unsafe extern "win64" fn malloc_getsize(_this: usize, p: *const u8) -> usize {
    if p.is_null() {
        usize::MAX
    } else {
        super::heap::size(p)
    }
}
/// −1: „nicht feststellbar“ (laut Doku zulässig)
extern "win64" fn malloc_didalloc(_this: usize, _p: usize) -> i32 {
    -1
}
extern "win64" fn malloc_heapminimize(_this: usize) {}

struct MallocVtbl([*const (); 9]);
// SAFETY: unveränderliche Tabelle von Funktionsadressen
unsafe impl Sync for MallocVtbl {}
static MALLOC_VTBL: MallocVtbl = MallocVtbl([
    malloc_qi as *const (),
    malloc_addref as *const (),
    malloc_release as *const (),
    malloc_alloc as *const (),
    malloc_realloc as *const (),
    malloc_free as *const (),
    malloc_getsize as *const (),
    malloc_didalloc as *const (),
    malloc_heapminimize as *const (),
]);
static MALLOC_OBJ: std::sync::OnceLock<usize> = std::sync::OnceLock::new();

/// Das IMalloc-Objekt des Prozesses (in 32-Bit-Programmen mit 32-Bit-Tabelle unter 2 GiB)
pub fn task_malloc() -> usize {
    *MALLOC_OBJ.get_or_init(|| {
        let vt = if crate::wow::active() {
            crate::wow::com_vtable(&MALLOC_VTBL.0, &[3, 1, 1, 2, 3, 2, 2, 2, 1])
        } else {
            MALLOC_VTBL.0.as_ptr() as usize
        };
        // SAFETY: neuer Block in Zeigergröße; heap::malloc liegt bei 32 Bit unter 2 GiB
        unsafe {
            let obj = super::heap::malloc(8);
            crate::wow::put_ptr(obj, vt);
            obj as usize
        }
    })
}

unsafe extern "win64" fn CoGetMalloc(ctx: u32, out: *mut u8) -> u32 {
    if ctx != 1 {
        return 0x8007_0057; // E_INVALIDARG: nur MEMCTX_TASK
    }
    if out.is_null() {
        return 0x8000_4003;
    }
    crate::wow::put_ptr(out, task_malloc());
    0
}

/// `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}` → 16 Bytes.
pub fn parse_guid(s: &str) -> Option<[u8; 16]> {
    let s = s.trim().strip_prefix('{')?.strip_suffix('}')?;
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 5 || parts.iter().map(|p| p.len()).collect::<Vec<_>>() != [8, 4, 4, 4, 12] {
        return None;
    }
    let mut g = [0u8; 16];
    g[..4].copy_from_slice(&u32::from_str_radix(parts[0], 16).ok()?.to_le_bytes());
    g[4..6].copy_from_slice(&u16::from_str_radix(parts[1], 16).ok()?.to_le_bytes());
    g[6..8].copy_from_slice(&u16::from_str_radix(parts[2], 16).ok()?.to_le_bytes());
    let tail = format!("{}{}", parts[3], parts[4]);
    for i in 0..8 {
        g[8 + i] = u8::from_str_radix(&tail[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(g)
}

unsafe extern "win64" fn CLSIDFromString(s: *const u16, out: *mut u8) -> i32 {
    match super::fs::str_w(s).as_deref().and_then(parse_guid) {
        Some(g) if !out.is_null() => {
            std::ptr::copy_nonoverlapping(g.as_ptr(), out, 16);
            S_OK
        }
        _ => 0x8004_01F3u32 as i32, // CO_E_CLASSSTRING
    }
}
/// CLSIDFromProgID: HKEY_CLASSES_ROOT\<ProgID>\CLSID aus der Registry (wie Windows); ohne
/// Eintrag CO_E_CLASSSTRING. Eine ProgID in Klammerform „{…}“ wird direkt gelesen.
unsafe extern "win64" fn CLSIDFromProgID(s: *const u16, out: *mut u8) -> i32 {
    if s.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    let prog = super::fs::str_w(s).unwrap_or_default();
    let found = parse_guid(&prog).or_else(|| {
        let v = super::advapi32::default_string(0x8000_0000, &format!("{prog}\\CLSID"))?;
        parse_guid(&v)
    });
    match found {
        Some(g) => {
            std::ptr::copy_nonoverlapping(g.as_ptr(), out, 16);
            S_OK
        }
        None => 0x8004_01F3u32 as i32, // CO_E_CLASSSTRING
    }
}
unsafe extern "win64" fn CLSIDFromProgIDEx(s: *const u16, out: *mut u8) -> i32 {
    CLSIDFromProgID(s, out)
}
unsafe extern "win64" fn IIDFromString(s: *const u16, out: *mut u8) -> i32 {
    match super::fs::str_w(s).as_deref().and_then(parse_guid) {
        Some(g) if !out.is_null() => {
            std::ptr::copy_nonoverlapping(g.as_ptr(), out, 16);
            S_OK
        }
        _ => E_INVALIDARG,
    }
}

/// IMessageFilter des Threads. COM-Aufrufe zwischen Apartments/Prozessen gibt es in nocta-pe
/// nicht, der Filter wird daher nie gerufen – nur gespeichert und beim Ersetzen zurückgegeben
/// (die Referenz geht wie unter Windows an den Aufrufer über).
unsafe extern "win64" fn CoRegisterMessageFilter(new: usize, old: *mut u8) -> u32 {
    thread_local! {
        static FILTER: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }
    if new != 0 {
        // IUnknown::AddRef (Platz 1)
        let vt = crate::wow::get_ptr(new as *const u8);
        crate::wow::call_app(crate::wow::get_ptr((vt + crate::wow::ptr_size()) as *const u8), &[new]);
    }
    let prev = FILTER.with(|f| f.replace(new));
    if old.is_null() {
        if prev != 0 {
            let vt = crate::wow::get_ptr(prev as *const u8);
            crate::wow::call_app(crate::wow::get_ptr((vt + 2 * crate::wow::ptr_size()) as *const u8), &[prev]);
        }
    } else {
        crate::wow::put_ptr(old, prev);
    }
    0
}

/// CoLockObjectExternal: hält (fLock) bzw. gibt eine starke Referenz frei. Ohne Prozessgrenzen
/// (kein DCOM) ist das genau ein AddRef/Release; fLastUnlockReleases ist damit ohne Wirkung
unsafe extern "win64" fn CoLockObjectExternal(unk: usize, lock: Bool32, _last_unlock_releases: Bool32) -> u32 {
    if unk == 0 {
        return 0x8007_0057; // E_INVALIDARG
    }
    let vt = crate::wow::get_ptr(unk as *const u8);
    let k = if lock != 0 { 1 } else { 2 };
    crate::wow::call_app(crate::wow::get_ptr((vt + k * crate::wow::ptr_size()) as *const u8), &[unk]);
    0
}
type Bool32 = i32;

/// Die aktuelle Zeit als FILETIME
unsafe extern "win64" fn CoFileTimeNow(out: *mut u64) -> i32 {
    if out.is_null() {
        return 0x8007_0057u32 as i32; // E_INVALIDARG
    }
    out.write_unaligned(super::fs::now_filetime());
    0
}
unsafe extern "win64" fn CoCreateGuid(out: *mut u8) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    super::rpcrt4::UuidCreate(out)
}
/// Hält COM für den Prozess am Leben; das Kennzeichen braucht nur CoDecrementMTAUsage
unsafe extern "win64" fn CoIncrementMTAUsage(cookie: *mut u8) -> i32 {
    if cookie.is_null() {
        return E_INVALIDARG;
    }
    crate::wow::put_ptr(cookie, 1);
    S_OK
}
extern "win64" fn CoDecrementMTAUsage(_cookie: usize) -> i32 {
    S_OK
}
/// Wert freigeben und auf VT_EMPTY setzen
unsafe extern "win64" fn PropVariantClear(v: *mut u8) -> i32 {
    if v.is_null() {
        return S_OK;
    }
    let ps = crate::wow::ptr_size();
    match (v as *const u16).read_unaligned() {
        // VT_LPSTR, VT_LPWSTR, VT_CLSID: Speicher von CoTaskMemAlloc
        30 | 31 | 72 => CoTaskMemFree(crate::wow::get_ptr(v.add(8)) as *mut u8),
        // VT_BLOB { Größe, Zeiger }
        65 => CoTaskMemFree(crate::wow::get_ptr(v.add(8 + ps)) as *mut u8),
        // VT_VECTOR | VT_UI1 und VT_VECTOR | VT_LPWSTR: { Anzahl, Feld }
        0x1011 => CoTaskMemFree(crate::wow::get_ptr(v.add(8 + ps)) as *mut u8),
        0x101F => {
            let list = crate::wow::get_ptr(v.add(8 + ps)) as *mut u8;
            if !list.is_null() {
                for i in 0..(v.add(8) as *const u32).read_unaligned() as usize {
                    CoTaskMemFree(crate::wow::get_ptr(list.add(i * ps)) as *mut u8);
                }
            }
            CoTaskMemFree(list);
        }
        // Übrige Typen teilt PROPVARIANT mit VARIANT; Ströme gibt es hier nicht
        0..=28 => {
            super::oleaut32::VariantClear(v);
        }
        t => {
            eprintln!("nocta-pe: PropVariantClear: Typ {t} wird nicht freigegeben");
            return 0x8003_0057u32 as i32; // STG_E_INVALIDPARAMETER
        }
    }
    std::ptr::write_bytes(v, 0, 8 + 2 * ps);
    S_OK
}

pub fn exports() -> super::ExportTable {
    use super::user32::CoWaitForMultipleHandles;
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        CoRegisterMessageFilter,
        CoCreateGuid,
        CoFileTimeNow,
        CoWaitForMultipleHandles,
        CoIncrementMTAUsage,
        CoDecrementMTAUsage,
        PropVariantClear,
        CoLockObjectExternal,
        CoInitialize,
        CoInitializeEx,
        CoInitializeSecurity,
        CoUninitialize,
        OleInitialize,
        OleUninitialize,
        CoCreateInstance,
        CoCreateInstanceEx,
        CoTaskMemAlloc,
        CoTaskMemRealloc,
        CoTaskMemFree,
        IsEqualGUID,
        CoGetMalloc,
        CLSIDFromString,
        CLSIDFromProgID,
        CLSIDFromProgIDEx,
        StringFromGUID2,
        StringFromCLSID,
        StringFromIID,
        IIDFromString,
        RegisterDragDrop,
        RevokeDragDrop,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_roundtrip() {
        let s = "{00021401-0000-0000-C000-000000000046}";
        let g = parse_guid(s).unwrap();
        assert_eq!(guid_string(g.as_ptr()), s);
        assert!(parse_guid("{0002140-0000-0000-C000-000000000046}").is_none());
    }
}
