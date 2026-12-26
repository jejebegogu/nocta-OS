//! Was Dienste und Installationsclients aufrufen: private Namensräume, Anmeldesitzungen, der Neustart-Manager
//! (rstrtmgr) und kleine Lücken in der C-Laufzeit, der Shell und COM.
//!
//! Quellen: Microsoft-Dokumentation der einzelnen Funktionen, dazu „Object Namespaces“, „Restart Manager“ und
//! „RM_PROCESS_INFO“.

#![allow(non_snake_case, clippy::too_many_arguments)]

use super::fs::{str_w, unix};
use super::{advapi32, crtmath, handles, heap, security, sync};
use crate::teb::set_last_error;
use crate::wow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_MORE_DATA: u32 = 234;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;

fn err(code: u32) -> i32 {
    set_last_error(code);
    0
}

fn new_id() -> [u8; 16] {
    let mut id = [0; 16];
    // SAFETY: Platz für eine GUID
    unsafe { super::rpcrt4::UuidCreate(id.as_mut_ptr()) };
    id
}

// ---- Private Namensräume ---------------------------------------------------------------------------------
//
// Ein Programm legt einen Namensraum mit einer Grenze an (Name und SIDs) und gibt ihm einen Kurznamen, der nur
// im eigenen Prozess gilt. `Kurzname\Objekt` meint danach das Objekt in diesem Namensraum. Hier wird aus der
// Grenze ein fester Teil des Objektnamens; ein benanntes Objekt zeigt den anderen Prozessen, dass es ihn gibt.

struct Boundary {
    name: String,
    sids: Vec<Vec<u8>>,
}
static BOUNDARIES: Mutex<Option<HashMap<usize, Boundary>>> = Mutex::new(None);
/// Kurzname (klein) → (Handle des Kennzeichens, fester Teil der Objektnamen)
static NAMESPACES: Mutex<Option<HashMap<String, (usize, String)>>> = Mutex::new(None);

impl Boundary {
    /// Gleich für alle, die dieselbe Grenze beschreiben; die Reihenfolge der SIDs zählt nicht
    fn key(&self) -> String {
        let mut sids: Vec<String> = self.sids.iter().map(|s| s.iter().map(|b| format!("{b:02x}")).collect()).collect();
        sids.sort();
        sids.dedup();
        format!("<{}:{}>{}", self.name.len(), self.name, sids.join(","))
    }
}
/// Objektname, wie er überall gilt: Ein Kurzname davor wird durch seinen Namensraum ersetzt
pub(super) fn in_namespace(name: &str) -> String {
    if let Some((alias, rest)) = name.split_once('\\') {
        if let Some((_, key)) = NAMESPACES.lock().unwrap().as_ref().and_then(|m| m.get(&alias.to_lowercase())) {
            return format!("{key}\\{rest}");
        }
    }
    name.to_string()
}

unsafe extern "win64" fn CreateBoundaryDescriptorW(name: *const u16, _flags: u32) -> usize {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x4E42_0000);
    let Some(name) = str_w(name).filter(|n| !n.is_empty()) else { return err(ERROR_INVALID_PARAMETER) as usize };
    let h = NEXT.fetch_add(4, std::sync::atomic::Ordering::Relaxed);
    BOUNDARIES.lock().unwrap().get_or_insert_default().insert(h, Boundary { name, sids: Vec::new() });
    h
}
extern "win64" fn DeleteBoundaryDescriptor(h: usize) {
    if let Some(m) = BOUNDARIES.lock().unwrap().as_mut() {
        m.remove(&h);
    }
}
unsafe extern "win64" fn AddSIDToBoundaryDescriptor(h: *const u8, sid: *const u8) -> i32 {
    if h.is_null() || !security::valid_sid(sid) {
        return err(ERROR_INVALID_PARAMETER);
    }
    let sid = std::slice::from_raw_parts(sid, 8 + 4 * *sid.add(1) as usize).to_vec();
    match BOUNDARIES.lock().unwrap().as_mut().and_then(|m| m.get_mut(&wow::get_ptr(h))) {
        Some(b) => {
            b.sids.push(sid);
            1
        }
        None => err(ERROR_INVALID_PARAMETER),
    }
}
unsafe fn namespace(boundary: usize, alias: *const u16, create: bool) -> usize {
    let key = BOUNDARIES.lock().unwrap().as_ref().and_then(|m| m.get(&boundary)).map(Boundary::key);
    let (Some(key), Some(alias)) = (key, str_w(alias).filter(|a| !a.is_empty() && !a.contains('\\'))) else {
        return err(ERROR_INVALID_PARAMETER) as usize;
    };
    let alias = alias.to_lowercase();
    if NAMESPACES.lock().unwrap().as_ref().is_some_and(|m| m.contains_key(&alias)) {
        return err(183) as usize; // ERROR_ALREADY_EXISTS
    }
    let h = sync::namespace_mark(&key, create);
    if h == 0 {
        return err(if create { 183 } else { 3 }) as usize; // ERROR_PATH_NOT_FOUND
    }
    NAMESPACES.lock().unwrap().get_or_insert_default().insert(alias, (h, key));
    set_last_error(0);
    h
}
unsafe extern "win64" fn CreatePrivateNamespaceW(_sa: usize, boundary: usize, alias: *const u16) -> usize {
    namespace(boundary, alias, true)
}
unsafe extern "win64" fn OpenPrivateNamespaceW(boundary: usize, alias: *const u16) -> usize {
    namespace(boundary, alias, false)
}
/// Danach gilt der Kurzname nicht mehr; Objekte darin leben weiter, solange jemand sie offen hat
extern "win64" fn ClosePrivateNamespace(h: usize, _flags: u32) -> u8 {
    let mut all = NAMESPACES.lock().unwrap();
    let Some(m) = all.as_mut().filter(|m| m.values().any(|v| v.0 == h)) else { return err(ERROR_INVALID_HANDLE) as u8 };
    m.retain(|_, v| v.0 != h);
    drop(all);
    handles::close(h) as u8
}

// ---- C-Laufzeit ------------------------------------------------------------------------------------------

unsafe extern "win64" fn __strncnt(s: *const u8, n: usize) -> usize {
    (0..n).find(|&i| *s.add(i) == 0).unwrap_or(n)
}
unsafe fn case_s(s: *mut u16, n: usize, f: fn(u16) -> u16) -> i32 {
    if s.is_null() {
        super::msvcrt::set_errno_pub(libc::EINVAL);
        return libc::EINVAL;
    }
    let Some(end) = (0..n).find(|&i| *s.add(i) == 0) else {
        if n > 0 {
            *s = 0;
        }
        super::msvcrt::set_errno_pub(libc::EINVAL);
        return libc::EINVAL;
    };
    for i in 0..end {
        *s.add(i) = f(*s.add(i));
    }
    0
}
unsafe extern "win64" fn _wcslwr_s(s: *mut u16, n: usize) -> i32 {
    case_s(s, n, |c| crtmath::towlower(c))
}
unsafe extern "win64" fn _wcsupr_s(s: *mut u16, n: usize) -> i32 {
    case_s(s, n, |c| crtmath::towupper(c))
}
unsafe extern "win64" fn wmemcpy_s(d: *mut u16, size: usize, s: *const u16, n: usize) -> i32 {
    super::crtextra::mem_s(d as *mut u8, size.saturating_mul(2), s as *const u8, n.saturating_mul(2))
}
extern "win64" fn nan(_tag: usize) -> f64 {
    f64::NAN
}
/// Dateien stehen als UTF-8 da, also gehen alle Bytes des Zeichens zurück
unsafe extern "win64" fn ungetwc(c: u16, f: usize) -> u16 {
    let Some(ch) = char::from_u32(c as u32).filter(|_| c != 0xFFFF) else { return 0xFFFF };
    for &b in ch.encode_utf8(&mut [0; 4]).as_bytes().iter().rev() {
        super::stdio::unread_char(f, b);
    }
    c
}

// ---- Ablaufverfolgung und Ereignisprotokoll ----------------------------------------------------------------

thread_local! {
    static ACTIVITY: RefCell<[u8; 16]> = const { RefCell::new([0; 16]) };
}
/// Kennung der laufenden Tätigkeit je Thread: 1 lesen, 2 setzen, 3 neu, 4 tauschen, 5 neu und setzen
unsafe extern "win64" fn EventActivityIdControl(code: u32, id: *mut u8) -> u32 {
    if id.is_null() || !(1..=5).contains(&code) {
        return ERROR_INVALID_PARAMETER;
    }
    let id = id as *mut [u8; 16];
    ACTIVITY.with_borrow_mut(|now| match code {
        1 => id.write_unaligned(*now),
        2 => *now = id.read_unaligned(),
        3 => id.write_unaligned(new_id()),
        4 => {
            let new = id.read_unaligned();
            id.write_unaligned(std::mem::replace(now, new));
        }
        _ => id.write_unaligned(std::mem::replace(now, new_id())),
    });
    0
}
/// Sitzungen für die Aufzeichnung gibt es nicht (eventlog.rs)
extern "win64" fn ControlTraceW(_session: u64, _name: usize, _properties: usize, _code: u32) -> u32 {
    4201 // ERROR_WMI_INSTANCE_NOT_FOUND
}
extern "win64" fn EnableTraceEx(
    _provider: usize,
    _source: usize,
    _session: u64,
    _on: u32,
    _level: u8,
    _any: u64,
    _all: u64,
    _property: u32,
    _filter: usize,
) -> u32 {
    ERROR_INVALID_PARAMETER
}
extern "win64" fn TdhGetProperty(_event: usize, _n: u32, _context: usize, _m: u32, _data: usize, _size: u32, _out: usize) -> u32 {
    50 // ERROR_NOT_SUPPORTED: Ereignisse kommen hier nie an
}
extern "win64" fn TdhGetPropertySize(_event: usize, _n: u32, _context: usize, _m: u32, _data: usize, _size: usize) -> u32 {
    50
}
/// OpenEventLog gelingt nie, also ist auch kein Handle gültig
extern "win64" fn ReadEventLogW(_h: usize, _flags: u32, _at: u32, _buf: usize, _size: u32, _read: usize, _need: usize) -> i32 {
    err(ERROR_INVALID_HANDLE)
}
extern "win64" fn CloseEventLog(_h: usize) -> i32 {
    err(ERROR_INVALID_HANDLE)
}

// ---- COM, Typbibliotheken, Shell --------------------------------------------------------------------------------

/// Kurzname einer Klasse: Standardwert von HKCR\CLSID\{…}\ProgID
unsafe extern "win64" fn ProgIDFromCLSID(id: *const [u8; 16], out: *mut u8) -> i32 {
    if id.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    wow::put_ptr(out, 0);
    let key = format!("CLSID\\{}\\ProgID", super::ole32::guid_string(id as *const u8));
    let Some(name) = advapi32::default_string(0x8000_0000, &key) else { return 0x8004_0154_u32 as i32 }; // REGDB_E_CLASSNOTREG
    let w: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let p = heap::malloc(w.len() * 2);
    std::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, p, w.len() * 2);
    wow::put_ptr(out, p as usize);
    0
}
const TYPE_E_LIBNOTREGISTERED: i32 = 0x8002_801D_u32 as i32;
/// Eine Typbibliothek kommt hier nie zustande (KI-PE-031), also kann auch keine angemeldet werden
extern "win64" fn RegisterTypeLib(_lib: usize, _path: usize, _help: usize) -> i32 {
    E_INVALIDARG
}
/// Pfad aus HKCR\TypeLib\{…}\Haupt.Neben\Sprache\win64 (oder win32)
unsafe extern "win64" fn QueryPathOfRegTypeLib(id: *const [u8; 16], major: u16, minor: u16, lcid: u32, out: *mut u8) -> i32 {
    if id.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    let base = format!("TypeLib\\{}\\{major:x}.{minor:x}", super::ole32::guid_string(id as *const u8));
    let kinds = if wow::active() { ["win32", "win64"] } else { ["win64", "win32"] };
    for lang in [lcid, lcid & 0x3FF, 0] {
        for kind in kinds {
            if let Some(p) = advapi32::default_string(0x8000_0000, &format!("{base}\\{lang:x}\\{kind}")) {
                wow::put_ptr(out, super::oleaut32::bstr(&p));
                return 0;
            }
        }
    }
    TYPE_E_LIBNOTREGISTERED
}
unsafe extern "win64" fn UnRegisterTypeLib(id: *const [u8; 16], major: u16, minor: u16, lcid: u32, kind: u32) -> i32 {
    if id.is_null() {
        return E_INVALIDARG;
    }
    let kind = if kind == 3 { "win64" } else { "win32" };
    let base = format!("Software\\Classes\\TypeLib\\{}\\{major:x}.{minor:x}", super::ole32::guid_string(id as *const u8));
    match advapi32::remove_tree(&format!("{base}\\{lcid:x}\\{kind}")) {
        Ok(()) => 0,
        Err(_) => TYPE_E_LIBNOTREGISTERED,
    }
}
/// Dienst eines Objekts über IServiceProvider::QueryService
unsafe extern "win64" fn IUnknown_QueryService(object: usize, service: usize, iid: usize, out: *mut u8) -> i32 {
    static SERVICE_PROVIDER: [u8; 16] = [0x40, 0x51, 0x6d, 0x6d, 0x36, 0x74, 0xce, 0x11, 0x80, 0x34, 0, 0xaa, 0, 0x60, 0x09, 0xfa];
    if out.is_null() {
        return E_INVALIDARG;
    }
    wow::put_ptr(out, 0);
    if object == 0 {
        return 0x8000_4005_u32 as i32; // E_FAIL
    }
    let method = |o: usize, n: usize| wow::get_ptr((wow::get_ptr(o as *const u8) + n * wow::ptr_size()) as *const u8);
    let (id, place) = (wow::low_static(&SERVICE_PROVIDER), heap::calloc(1, 8));
    let mut hr = wow::call_app(method(object, 0), &[object, id as usize, place as usize]) as i32;
    let provider = wow::get_ptr(place);
    heap::free(place);
    if hr >= 0 && provider != 0 {
        hr = wow::call_app(method(provider, 3), &[provider, service, iid, out as usize]) as i32;
        wow::call_app(method(provider, 2), &[provider]);
    }
    hr
}
/// `C:\` zu einer Laufwerksnummer; ungültige Nummern lassen den Puffer unverändert
unsafe extern "win64" fn PathBuildRootW(out: *mut u16, drive: i32) -> *mut u16 {
    if !out.is_null() && (0..26).contains(&drive) {
        for (i, c) in [b'A' as u16 + drive as u16, b':' as u16, b'\\' as u16, 0].into_iter().enumerate() {
            out.add(i).write_unaligned(c);
        }
    }
    out
}
/// Legt einen Ordner samt allen fehlenden davor an. Der Pfad muss vollständig sein.
unsafe extern "win64" fn SHCreateDirectoryExW(_owner: usize, path: *const u16, _sa: usize) -> i32 {
    let Some(p) = str_w(path) else { return ERROR_INVALID_PARAMETER as i32 };
    let full = p.as_bytes().get(1) == Some(&b':') || p.starts_with("\\\\");
    let Some(u) = unix(&p).filter(|_| full) else { return 161 }; // ERROR_BAD_PATHNAME
    if u.is_dir() {
        return 183; // ERROR_ALREADY_EXISTS
    }
    if u.exists() {
        return 80; // ERROR_FILE_EXISTS
    }
    match std::fs::create_dir_all(&u) {
        Ok(()) => 0,
        Err(e) => super::fs::errno_to_win(e.raw_os_error().unwrap_or(libc::EIO), Some(&u)) as i32,
    }
}
unsafe extern "win64" fn SHCreateDirectory(owner: usize, path: *const u16) -> i32 {
    SHCreateDirectoryExW(owner, path, 0)
}

// ---- Benutzer und Sitzungen ---------------------------------------------------------------------------------------

unsafe extern "win64" fn ExpandEnvironmentStringsForUserW(token: usize, src: *const u16, out: *mut u16, cch: u32) -> i32 {
    let Some(s) = str_w(src) else { return err(ERROR_INVALID_PARAMETER) };
    if token != 0 && !security::is_token(token) {
        return err(ERROR_INVALID_HANDLE);
    }
    let w: Vec<u16> = advapi32::expand(&s).encode_utf16().chain([0]).collect();
    if out.is_null() || w.len() > cch as usize {
        return err(122); // ERROR_INSUFFICIENT_BUFFER
    }
    std::ptr::copy_nonoverlapping(w.as_ptr(), out, w.len());
    1
}
/// Das Profil des einzigen Benutzers ist immer geladen: PROFILEINFO::hProfile wird HKEY_CURRENT_USER
unsafe extern "win64" fn LoadUserProfileW(token: usize, info: *mut u8) -> i32 {
    if info.is_null() {
        return err(ERROR_INVALID_PARAMETER);
    }
    if !security::is_token(token) {
        return err(ERROR_INVALID_HANDLE);
    }
    // dwSize, dwFlags, fünf Zeiger, hProfile
    wow::put_ptr(info.add(8 + 5 * wow::ptr_size()), advapi32::user_key());
    1
}
extern "win64" fn UnloadUserProfile(_token: usize, profile: usize) -> i32 {
    (advapi32::RegCloseKey(profile) == 0) as i32
}
/// Sitzung 1 ist die einzige (ProcessIdToSessionId). WTS_SESSION_INFOW: Nummer, Name, Zustand
unsafe extern "win64" fn WTSEnumerateSessionsW(_server: usize, reserved: u32, version: u32, out: *mut u8, count: *mut u32) -> i32 {
    if reserved != 0 || version != 1 || out.is_null() || count.is_null() {
        return err(ERROR_INVALID_PARAMETER);
    }
    let ps = wow::ptr_size();
    let p = heap::calloc(1, 3 * ps + 16);
    let name: Vec<u16> = "Console\0".encode_utf16().collect();
    (p as *mut u32).write_unaligned(1);
    wow::put_ptr(p.add(ps), p as usize + 3 * ps); // Zustand dahinter: 0 = WTSActive
    std::ptr::copy_nonoverlapping(name.as_ptr() as *const u8, p.add(3 * ps), 16);
    wow::put_ptr(out, p as usize);
    count.write_unaligned(1);
    1
}
unsafe extern "win64" fn WTSFreeMemory(p: *mut u8) {
    heap::free(p);
}
unsafe extern "win64" fn WTSQueryUserToken(session: u32, out: *mut u8) -> i32 {
    if out.is_null() {
        return err(ERROR_INVALID_PARAMETER);
    }
    if session != 1 {
        return err(1008); // ERROR_NO_TOKEN
    }
    wow::put_ptr(out, handles::insert(handles::Object::Token));
    1
}
/// Meldungsfenster in der Sitzung des Benutzers. Ein Zeitlimit wird nicht beachtet, Längen sind in Bytes.
unsafe extern "win64" fn WTSSendMessageW(
    _server: usize,
    session: u32,
    title: *const u16,
    title_len: u32,
    text: *const u16,
    text_len: u32,
    style: u32,
    _timeout: u32,
    answer: *mut u32,
    wait: i32,
) -> i32 {
    if session != 1 {
        return err(ERROR_INVALID_PARAMETER);
    }
    let copy = |p: *const u16, bytes: u32| -> Vec<u16> {
        let s = if p.is_null() { &[] } else { std::slice::from_raw_parts(p, bytes as usize / 2) };
        s.iter().copied().take_while(|&c| c != 0).chain([0]).collect()
    };
    let (title, text) = (copy(title, title_len), copy(text, text_len));
    let show = move || super::user32::MessageBoxW(0, text.as_ptr(), title.as_ptr(), style);
    if wait != 0 {
        let a = show();
        if !answer.is_null() {
            answer.write_unaligned(a as u32);
        }
    } else {
        sync::spawn_app_thread(move || {
            show();
        });
        if !answer.is_null() {
            answer.write_unaligned(32001); // IDASYNC
        }
    }
    1
}
/// Eine Windows-Domäne gibt es nie
unsafe extern "win64" fn DsGetDcNameW(_server: usize, _domain: usize, _guid: usize, _site: usize, _flags: u32, out: *mut u8) -> u32 {
    if out.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    wow::put_ptr(out, 0);
    1355 // ERROR_NO_SUCH_DOMAIN
}
/// Benannte Job-Objekte gelten nur im eigenen Prozess (KI-PE-049)
unsafe extern "win64" fn NtOpenJobObject(out: *mut u8, _access: u32, _attributes: usize) -> u32 {
    if out.is_null() {
        return 0xC000_000D;
    }
    wow::put_ptr(out, 0);
    0xC000_0034 // STATUS_OBJECT_NAME_NOT_FOUND
}

// ---- Neustart-Manager ------------------------------------------------------------------------------------------------

#[derive(Default)]
struct Restart {
    files: Vec<PathBuf>,
    pids: Vec<u32>,
}
static RESTARTS: Mutex<Vec<(u32, Restart)>> = Mutex::new(Vec::new());
const PROCESS_INFO: usize = 668;

unsafe extern "win64" fn RmStartSession(out: *mut u32, _flags: u32, key: *mut u16) -> u32 {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if out.is_null() || key.is_null() {
        return 160; // ERROR_BAD_ARGUMENTS
    }
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let text: Vec<u16> = new_id().iter().map(|b| format!("{b:02x}")).collect::<String>().encode_utf16().chain([0]).collect();
    std::ptr::copy_nonoverlapping(text.as_ptr(), key, text.len());
    RESTARTS.lock().unwrap().push((n, Restart::default()));
    out.write_unaligned(n);
    0
}
extern "win64" fn RmEndSession(session: u32) -> u32 {
    let mut all = RESTARTS.lock().unwrap();
    let before = all.len();
    all.retain(|s| s.0 != session);
    if all.len() < before {
        0
    } else {
        ERROR_INVALID_HANDLE
    }
}
/// Dienste laufen als gewöhnliche Prozesse; über ihre Dateien findet RmGetList sie auch
unsafe extern "win64" fn RmRegisterResources(
    session: u32,
    files: u32,
    names: *const u8,
    apps: u32,
    processes: *const u8,
    _services: u32,
    _service_names: usize,
) -> u32 {
    let mut all = RESTARTS.lock().unwrap();
    let Some((_, s)) = all.iter_mut().find(|s| s.0 == session) else { return ERROR_INVALID_HANDLE };
    for i in 0..files as usize {
        let p = wow::get_ptr(names.add(i * wow::ptr_size())) as *const u16;
        s.files.extend(str_w(p).and_then(|p| unix(&p)).and_then(|p| p.canonicalize().ok()));
    }
    // RM_UNIQUE_PROCESS: Prozessnummer und Startzeit
    s.pids.extend((0..apps as usize).map(|i| (processes.add(12 * i) as *const u32).read_unaligned()));
    0
}
/// Wer benutzt die Dateien? Offene und eingeblendete Dateien aller eigenen Prozesse
fn users_of(files: &[PathBuf], pids: &[u32]) -> Vec<u32> {
    let mut found: Vec<u32> = pids.iter().copied().filter(|p| PathBuf::from(format!("/proc/{p}")).exists()).collect();
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        if files.is_empty() || found.contains(&pid) {
            continue;
        }
        let opened = std::fs::read_dir(e.path().join("fd")).into_iter().flatten().flatten().filter_map(|f| f.path().read_link().ok());
        let maps = std::fs::read_to_string(e.path().join("maps")).unwrap_or_default();
        let mapped = maps.lines().filter_map(|l| Some(PathBuf::from(&l[l.find('/')?..])));
        if opened.chain(mapped).any(|p| files.contains(&p)) {
            found.push(pid);
        }
    }
    found
}
unsafe extern "win64" fn RmGetList(session: u32, need: *mut u32, count: *mut u32, out: *mut u8, reasons: *mut u32) -> u32 {
    if need.is_null() || count.is_null() || reasons.is_null() {
        return 160;
    }
    let all = RESTARTS.lock().unwrap();
    let Some((_, s)) = all.iter().find(|s| s.0 == session) else { return ERROR_INVALID_HANDLE };
    let found = users_of(&s.files, &s.pids);
    drop(all);
    let room = count.read_unaligned() as usize;
    need.write_unaligned(found.len() as u32);
    count.write_unaligned(found.len().min(room) as u32);
    reasons.write_unaligned(0); // RmRebootReasonNone
    if found.len() > room {
        return ERROR_MORE_DATA;
    }
    for (i, pid) in found.iter().enumerate() {
        let p = out.add(i * PROCESS_INFO);
        std::ptr::write_bytes(p, 0, PROCESS_INFO);
        (p as *mut u32).write_unaligned(*pid);
        (p.add(4) as *mut u64).write_unaligned(super::fsextra::process_times(*pid).map_or(0, |t| t[0]));
        // Das zweite Argument von nocta-run ist das Windows-Programm, sonst zählt der Name des Prozesses
        let line = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        let words: Vec<String> = line.split(|&b| b == 0).map(|w| String::from_utf8_lossy(w).into_owned()).collect();
        let name = words.iter().find(|w| w.to_lowercase().ends_with(".exe")).or(words.first()).cloned().unwrap_or_default();
        let name = name.rsplit(['/', '\\']).next().unwrap_or("").to_string();
        for (k, c) in name.encode_utf16().take(255).enumerate() {
            (p.add(12 + 2 * k) as *mut u16).write_unaligned(c);
        }
        (p.add(652) as *mut u32).write_unaligned(0); // RmUnknownApp
        (p.add(656) as *mut u32).write_unaligned(1); // RmStatusRunning
        (p.add(660) as *mut u32).write_unaligned(1);
    }
    0
}
/// Nocta beendet keine fremden Programme: Benutzt noch jemand die Dateien, bleibt es dabei (KI-PE-057)
extern "win64" fn RmShutdown(session: u32, _flags: u32, _status: usize) -> u32 {
    let all = RESTARTS.lock().unwrap();
    let Some((_, s)) = all.iter().find(|s| s.0 == session) else { return ERROR_INVALID_HANDLE };
    match users_of(&s.files, &s.pids).iter().all(|&p| p == std::process::id()) {
        true => 0,
        false => 351, // ERROR_FAIL_SHUTDOWN
    }
}
/// Beendet wurde nichts, also ist auch nichts neu zu starten
extern "win64" fn RmRestart(session: u32, _flags: u32, _status: usize) -> u32 {
    match RESTARTS.lock().unwrap().iter().any(|s| s.0 == session) {
        true => 0,
        false => ERROR_INVALID_HANDLE,
    }
}

pub fn exports(dll: &str) -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut v = advapi32::more_exports(dll);
    v.extend(match dll {
        "kernel32" => t![
            AddSIDToBoundaryDescriptor,
            ClosePrivateNamespace,
            CreateBoundaryDescriptorW,
            CreatePrivateNamespaceW,
            DeleteBoundaryDescriptor,
            OpenPrivateNamespaceW,
        ],
        "advapi32" => {
            let mut v = t![CloseEventLog, ControlTraceW, EnableTraceEx, EventActivityIdControl, ReadEventLogW];
            v.extend(security::more_exports());
            v.extend(security::private_exports());
            v.extend(security::sddl_exports());
            v
        }
        "tdh" => t![TdhGetProperty, TdhGetPropertySize],
        "ole32" | "combase" => t![ProgIDFromCLSID],
        "oleaut32" => t![QueryPathOfRegTypeLib, RegisterTypeLib, UnRegisterTypeLib],
        "shlwapi" => t![IUnknown_QueryService, PathBuildRootW],
        "shell32" => t![SHCreateDirectory, SHCreateDirectoryExW],
        "userenv" => t![ExpandEnvironmentStringsForUserW, LoadUserProfileW, UnloadUserProfile],
        "wtsapi32" => t![WTSEnumerateSessionsW, WTSFreeMemory, WTSQueryUserToken, WTSSendMessageW],
        "netapi32" => t![DsGetDcNameW],
        "ntdll" => t![NtOpenJobObject],
        "rstrtmgr" => t![RmEndSession, RmGetList, RmRegisterResources, RmRestart, RmShutdown, RmStartSession],
        n if super::ucrt::is_ucrt_name(n) || matches!(n, "msvcrt" | "ucrtbase") => {
            t![__strncnt, _wcslwr_s, _wcsupr_s, nan, ungetwc, wmemcpy_s]
        }
        _ => Vec::new(),
    });
    v
}
