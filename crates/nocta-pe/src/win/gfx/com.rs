//! Gemeinsamer Unterbau der eingebauten COM-Objekte von DXGI, Direct3D 10 und Direct2D.
//!
//! Ein Objekt kann mehrere voneinander unabhängige Schnittstellen anbieten (ein Direct3D-Gerät ist
//! auch ein IDXGIDevice, eine Textur auch eine IDXGISurface). Jede bekommt einen eigenen Zeiger mit
//! eigener Methodentabelle; alle teilen sich Verweiszähler, Inhalt und private Daten.
//!
//! Quellen: Microsoft-Dokumentation „The Component Object Model“, „IUnknown::QueryInterface“
//! (Regeln zur Identität), „IDXGIObject::SetPrivateData/GetPrivateData“; Reihenfolge der Methoden aus
//! den Windows-Metadaten von Microsoft (Win32 metadata).

use crate::win::comrest;
use crate::wow;
use std::any::Any;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

pub type HResult = i32;
pub type Iid = [u8; 16];

pub const S_OK: HResult = 0;
pub const S_FALSE: HResult = 1;
pub const E_NOTIMPL: HResult = 0x8000_4001_u32 as i32;
pub const E_NOINTERFACE: HResult = 0x8000_4002_u32 as i32;
pub const E_POINTER: HResult = 0x8000_4003_u32 as i32;
pub const E_FAIL: HResult = 0x8000_4005_u32 as i32;
pub const E_INVALIDARG: HResult = 0x8007_0057_u32 as i32;
pub const DXGI_ERROR_INVALID_CALL: HResult = 0x887A_0001_u32 as i32;
pub const DXGI_ERROR_NOT_FOUND: HResult = 0x887A_0002_u32 as i32;
pub const DXGI_ERROR_MORE_DATA: HResult = 0x887A_0003_u32 as i32;
pub const DXGI_ERROR_UNSUPPORTED: HResult = 0x887A_0004_u32 as i32;

/// GUID in der Speicherform von Windows; die letzten acht Byte als eine Zahl in Leserichtung
pub const fn guid(a: u32, b: u16, c: u16, d: u64) -> Iid {
    let (a, b, c, d) = (a.to_le_bytes(), b.to_le_bytes(), c.to_le_bytes(), d.to_be_bytes());
    [a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]
}
pub const IUNKNOWN: Iid = guid(0, 0, 0, 0xC000_0000_0000_0046);

/// Eine Schnittstelle: Methoden samt IUnknown, die Arten ihrer Argumente (siehe
/// [`wow::com_vtable_sig`]) und die IIDs, unter denen sie zu haben ist
pub struct Interface {
    pub methods: &'static [*const ()],
    pub sigs: &'static [&'static [u8]],
    pub iids: &'static [Iid],
}
// SAFETY: unveränderliche Tabellen von Funktionsadressen
unsafe impl Sync for Interface {}

/// Legt eine [`Interface`] an; IUnknown steht von selbst vorn.
macro_rules! interface {
    ($vis:vis $name:ident, [$($iid:expr),* $(,)?], { $($f:expr => $a:literal),* $(,)? }) => {
        $vis static $name: $crate::win::gfx::com::Interface = $crate::win::gfx::com::Interface {
            methods: &[
                $crate::win::gfx::com::qi as *const (),
                $crate::win::gfx::com::add as *const (),
                $crate::win::gfx::com::rel as *const (),
                $($f as *const (),)*
            ],
            sigs: &[b"www", b"w", b"w", $($a,)*],
            iids: &[$($iid),*],
        };
    };
}
pub(crate) use interface;

/// Inhalt eines Objekts
pub trait Class: Any {
    /// Schnittstellen; die erste steht auch für IUnknown
    fn interfaces(&self) -> &'static [&'static Interface];
}

/// Der Zeiger, den das Programm hält, zeigt auf eine `Face`.
#[repr(C)]
struct Face {
    vtbl: usize,
    owner: *const Object,
}
struct Object {
    faces: Box<[Face]>,
    refs: AtomicU32,
    data: Box<dyn Any>,
    interfaces: &'static [&'static Interface],
    private: Mutex<Vec<(Iid, Private)>>,
}
enum Private {
    Bytes(Vec<u8>),
    Interface(Ref),
}

fn tables() -> &'static Mutex<HashSet<usize>> {
    static TABLES: std::sync::OnceLock<Mutex<HashSet<usize>>> = std::sync::OnceLock::new();
    TABLES.get_or_init(Mutex::default)
}
/// Adresse der Methodentabelle, die das Programm sieht
fn table(i: &Interface) -> usize {
    debug_assert_eq!(i.methods.len(), i.sigs.len());
    let t = if wow::active() { wow::com_vtable_sig(i.methods, i.sigs) } else { i.methods.as_ptr() as usize };
    tables().lock().unwrap().insert(t);
    t
}

/// Neues Objekt mit einem Verweis; Ergebnis ist der Zeiger auf seine erste Schnittstelle
pub fn new<T: Class>(data: T) -> usize {
    let interfaces = data.interfaces();
    let faces: Box<[Face]> = interfaces.iter().map(|i| Face { vtbl: table(i), owner: std::ptr::null() }).collect();
    let o = Box::into_raw(Box::new(Object { faces, refs: AtomicU32::new(1), data: Box::new(data), interfaces, private: Mutex::default() }));
    // SAFETY: gerade angelegt, noch niemand anderem bekannt
    unsafe {
        for f in (*o).faces.iter_mut() {
            f.owner = o;
        }
        (*o).faces.as_ptr() as usize
    }
}
unsafe fn object<'a>(this: usize) -> &'a Object {
    &*(*(this as *const Face)).owner
}
/// Alle Kennungen, unter denen das Objekt zu haben ist
pub unsafe fn iids_of(this: usize) -> Vec<Iid> {
    object(this).interfaces.iter().flat_map(|i| i.iids).copied().collect()
}
/// Inhalt des Objekts, auf dessen Methode `this` gerufen wurde
pub unsafe fn data<'a, T: Class>(this: usize) -> &'a T {
    object(this).data.downcast_ref::<T>().expect("Methodentabelle und Inhalt passen zusammen")
}
/// Inhalt eines Objekts, das ein Programm als Argument übergibt; `None` für fremde und andersartige
pub unsafe fn ours<'a, T: Class>(p: usize) -> Option<&'a T> {
    if p == 0 {
        return None;
    }
    let known = tables().lock().unwrap().contains(&wow::get_ptr(p as *const u8));
    known.then(|| object(p).data.downcast_ref::<T>()).flatten()
}

pub unsafe extern "win64" fn qi(this: usize, iid: *const Iid, out: *mut u8) -> HResult {
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    let (id, o) = (iid.read_unaligned(), object(this));
    let at = if id == IUNKNOWN { Some(0) } else { o.interfaces.iter().position(|i| i.iids.contains(&id)) };
    match at {
        Some(i) => {
            add(this);
            wow::put_ptr(out, &o.faces[i] as *const Face as usize);
            S_OK
        }
        None => {
            wow::put_ptr(out, 0);
            note_missing(&id, o);
            E_NOINTERFACE
        }
    }
}
/// Bei Fehlersuche (`NOCTA_PE_TRACE`) sagen, welche Schnittstelle ein Programm vergeblich wollte, einmal je Klasse
fn note_missing(id: &Iid, o: &Object) {
    static SEEN: Mutex<Vec<(Iid, Iid)>> = Mutex::new(Vec::new());
    if std::env::var_os("NOCTA_PE_TRACE").is_none() {
        return;
    }
    let own = o.interfaces[0].iids[0];
    let mut seen = SEEN.lock().unwrap();
    if !seen.contains(&(own, *id)) {
        seen.push((own, *id));
        let text = |g: &Iid| crate::win::ole32::guid_string(g.as_ptr());
        eprintln!("nocta-pe: Objekt {} kennt die Schnittstelle {} nicht", text(&own), text(id));
    }
}
pub unsafe extern "win64" fn add(this: usize) -> u32 {
    object(this).refs.fetch_add(1, Ordering::SeqCst) + 1
}
pub unsafe extern "win64" fn rel(this: usize) -> u32 {
    let o = (*(this as *const Face)).owner;
    let n = (*o).refs.fetch_sub(1, Ordering::SeqCst) - 1;
    if n == 0 {
        drop(Box::from_raw(o as *mut Object));
    }
    n
}

/// Neues Objekt an den Aufrufer geben
pub unsafe fn give<T: Class>(out: *mut u8, data: T) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    wow::put_ptr(out, new(data));
    S_OK
}
/// Ein neues Objekt unter der verlangten Schnittstelle herausgeben
pub unsafe fn give_as<T: Class>(iid: *const Iid, out: *mut u8, data: T) -> HResult {
    let p = Ref::adopt(new(data));
    qi(p.ptr(), iid, out)
}
/// Den Ausgabezeiger leeren und den Fehler durchreichen
pub unsafe fn fail(out: *mut u8, e: HResult) -> HResult {
    if !out.is_null() {
        wow::put_ptr(out, 0);
    }
    e
}

/// Gehaltener Verweis auf ein COM-Objekt, eigenes oder fremdes (0: keins)
pub struct Ref(usize);
impl Ref {
    pub const NONE: Ref = Ref(0);
    /// Einen vorhandenen Verweis übernehmen
    pub fn adopt(p: usize) -> Ref {
        Ref(p)
    }
    /// Einen eigenen Verweis nehmen
    pub unsafe fn new(p: usize) -> Ref {
        if p != 0 {
            comrest::method(p, 1, &[]);
        }
        Ref(p)
    }
    pub fn ptr(&self) -> usize {
        self.0
    }
    /// Dem Aufrufer einen Verweis geben (Muster „GetX(X **out)“)
    pub unsafe fn put(&self, out: *mut u8) {
        if !out.is_null() {
            wow::put_ptr(out, self.clone().into_raw());
        }
    }
    pub fn into_raw(self) -> usize {
        let p = self.0;
        std::mem::forget(self);
        p
    }
    /// Schnittstelle des Objekts erfragen
    pub unsafe fn query(&self, iid: &Iid) -> Option<Ref> {
        if self.0 == 0 {
            return None;
        }
        // Halde statt Stapel, damit 32-Bit-Programme IID und Ausgabezeiger erreichen
        let b = crate::win::heap::malloc(24);
        (b as *mut Iid).write_unaligned(*iid);
        wow::put_ptr(b.add(16), 0);
        let r = comrest::method(self.0, 0, &[b as usize, b as usize + 16]) as i32;
        let p = wow::get_ptr(b.add(16));
        crate::win::heap::free(b);
        (r >= 0 && p != 0).then_some(Ref(p))
    }
}
impl Clone for Ref {
    fn clone(&self) -> Ref {
        // SAFETY: Solange `self` lebt, lebt das Objekt
        unsafe { Ref::new(self.0) }
    }
}
impl Drop for Ref {
    fn drop(&mut self) {
        if self.0 != 0 {
            // SAFETY: genau der Verweis, den dieser Wert hält
            unsafe {
                comrest::method(self.0, 2, &[]);
            }
        }
    }
}

// ---- Aufzählungen (IEnumXXXX) ------------------------------------------------------------------------

/// IEnumXXXX::Next: ab `at` bis zu `n` Objekte herausgeben; S_FALSE, wenn es weniger waren
pub unsafe fn next_of(list: &[Ref], at: &Mutex<usize>, n: u32, out: *mut u8, got: *mut u32) -> HResult {
    // Ohne Zähler darf nur ein einzelnes Objekt verlangt werden
    if out.is_null() || (got.is_null() && n != 1) {
        return E_POINTER;
    }
    let mut at = at.lock().unwrap();
    let some = &list[*at..list.len().min(*at + n as usize)];
    for i in 0..n as usize {
        let to = out.add(i * wow::ptr_size());
        some.get(i).map_or_else(|| wow::put_ptr(to, 0), |r| r.put(to));
    }
    *at += some.len();
    if !got.is_null() {
        got.write_unaligned(some.len() as u32);
    }
    if some.len() == n as usize {
        S_OK
    } else {
        S_FALSE
    }
}
/// IEnumXXXX::Skip
pub fn skip_of(len: usize, at: &Mutex<usize>, n: u32) -> HResult {
    let mut at = at.lock().unwrap();
    let to = *at + n as usize;
    *at = to.min(len);
    if to <= len {
        S_OK
    } else {
        S_FALSE
    }
}

// ---- Private Daten (IDXGIObject, ID3D10DeviceChild, ID3D10Device) ------------------------------------

unsafe fn set(this: usize, iid: *const Iid, value: Option<Private>) -> HResult {
    if iid.is_null() {
        return E_INVALIDARG;
    }
    let id = iid.read_unaligned();
    let old = {
        let mut p = object(this).private.lock().unwrap();
        let old = p.iter().position(|(i, _)| *i == id).map(|i| p.swap_remove(i));
        p.extend(value.map(|v| (id, v)));
        old
    };
    drop(old); // Release des Programms erst ohne die Sperre
    S_OK
}
/// Ohne Daten wird ein vorhandener Eintrag gelöscht.
pub unsafe extern "win64" fn set_private_data(this: usize, iid: *const Iid, n: u32, p: *const u8) -> HResult {
    let value = (!p.is_null() && n > 0).then(|| Private::Bytes(std::slice::from_raw_parts(p, n as usize).to_vec()));
    set(this, iid, value)
}
pub unsafe extern "win64" fn set_private_interface(this: usize, iid: *const Iid, p: usize) -> HResult {
    let value = (p != 0).then(|| Private::Interface(Ref::new(p)));
    set(this, iid, value)
}
pub unsafe extern "win64" fn get_private_data(this: usize, iid: *const Iid, size: *mut u32, out: *mut u8) -> HResult {
    if iid.is_null() || size.is_null() {
        return E_INVALIDARG;
    }
    let (id, room) = (iid.read_unaligned(), size.read_unaligned() as usize);
    let p = object(this).private.lock().unwrap();
    let Some((_, value)) = p.iter().find(|(i, _)| *i == id) else {
        size.write_unaligned(0);
        return DXGI_ERROR_NOT_FOUND;
    };
    let need = match value {
        Private::Bytes(b) => b.len(),
        Private::Interface(_) => wow::ptr_size(),
    };
    size.write_unaligned(need as u32);
    if out.is_null() {
        return S_OK;
    }
    if room < need {
        return DXGI_ERROR_MORE_DATA;
    }
    match value {
        Private::Bytes(b) => std::ptr::copy_nonoverlapping(b.as_ptr(), out, need),
        Private::Interface(r) => r.put(out),
    }
    S_OK
}

/// Einmalige Meldung zu einer Lücke; der Aufrufer liefert dem Programm danach einen echten Fehler
pub fn gap(what: &'static str) {
    if first_time(what) {
        eprintln!("nocta-pe: Grafik: {what} gibt es noch nicht (KI-PE-077)");
    }
}
/// Kommt diese Meldung zum ersten Mal?
pub fn first_time(what: &'static str) -> bool {
    static SEEN: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    SEEN.lock().unwrap().get_or_insert_with(HashSet::new).insert(what)
}
