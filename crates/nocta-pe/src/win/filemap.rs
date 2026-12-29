//! kernel32: Dateiabbildungen (CreateFileMapping, OpenFileMapping, MapViewOfFile, …).
//!
//! Quelle: Microsoft-Dokumentation zu „File Mapping“ (learn.microsoft.com).
//! Umsetzung: Eine Abbildung hält einen eigenen Linux-Deskriptor – ein Duplikat der Datei oder
//! für Abbildungen der Auslagerungsdatei (`INVALID_HANDLE_VALUE`) ein `memfd`. Ansichten sind
//! `mmap` darauf: `MAP_SHARED` für Lesen/Schreiben, `MAP_PRIVATE` für FILE_MAP_COPY.
//! Namen gelten für alle Prozesse des Benutzers (D-074, `shared`). Grenzen: KI-PE-019.

#![allow(non_snake_case)]

use super::fs::{errno, errno_to_win, fd_of, str_a, str_w};
use super::handles::{self, Object, INVALID_HANDLE_VALUE};
use super::kernel32::{Bool, FALSE, TRUE};
use super::shared;
use crate::{mem, teb};
use std::collections::HashMap;
use std::io::ErrorKind;
use std::os::fd::{FromRawFd, IntoRawFd, OwnedFd};
use std::os::unix::fs::{FileExt, MetadataExt};
use std::sync::{Arc, Mutex};

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_ALREADY_EXISTS: u32 = 183;
const ERROR_INVALID_ADDRESS: u32 = 487;
const ERROR_FILE_INVALID: u32 = 1006;
const ERROR_MAPPED_ALIGNMENT: u32 = 1132;

const PAGE_READONLY: u32 = 0x02;
const PAGE_READWRITE: u32 = 0x04;
const PAGE_WRITECOPY: u32 = 0x08;
const PAGE_EXECUTE_READ: u32 = 0x20;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;
const PAGE_EXECUTE_WRITECOPY: u32 = 0x80;
const FILE_MAP_COPY: u32 = 0x01;
const FILE_MAP_WRITE: u32 = 0x02;
const FILE_MAP_READ: u32 = 0x04;
const FILE_MAP_EXECUTE: u32 = 0x20;
const FILE_MAP_ALL_ACCESS: u32 = 0x000F_001F;
const MEM_MAPPED: u32 = 0x40000;
const GRANULARITY: u64 = 0x10000;

struct Section {
    fd: i32,
    size: u64,
    protect: u32,
    /// Aus der Auslagerungsdatei statt aus einer Datei des Programms
    pagefile: bool,
    /// Hält den Namen, unter dem andere Prozesse die Abbildung finden
    _name: Option<shared::Name>,
}
impl Drop for Section {
    fn drop(&mut self) {
        // SAFETY: eigener Deskriptor, nur hier geschlossen
        unsafe { libc::close(self.fd) };
    }
}

#[derive(Default)]
struct State {
    /// Handle → (Abschnitt, Zugriffsrechte des Handles)
    handles: HashMap<usize, (Arc<Section>, u32)>,
    names: HashMap<String, std::sync::Weak<Section>>,
    /// Ansichten: Basis → (Länge, Abschnitt; hält den Deskriptor bis UnmapViewOfFile)
    views: HashMap<usize, (usize, Arc<Section>)>,
}
static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(STATE.lock().unwrap().get_or_insert_with(State::default))
}

/// Von handles::close aufgerufen
pub(crate) fn forget(h: usize) {
    with(|s| s.handles.remove(&h));
}

/// Abbildung mit den verlangten Rechten; `wanted` ist None bei DUPLICATE_SAME_ACCESS. Mehr Rechte als das Ausgangshandle bekommt das neue nie, auch wenn
/// Windows sie dem Besitzer ohne Zugriffsliste gewähren würde: Chromium verlässt sich darauf, dass
/// ein nur lesbar weitergegebener Speicher nur lesbar bleibt.
fn reduced(h: usize, wanted: Option<u32>) -> Result<(Arc<Section>, u32), u32> {
    const GENERIC: [(u32, u32); 4] =
        [(0x8000_0000, FILE_MAP_READ), (0x4000_0000, FILE_MAP_WRITE), (0x2000_0000, FILE_MAP_EXECUTE), (0x1000_0000, FILE_MAP_ALL_ACCESS)];
    const MAP_RIGHTS: u32 = FILE_MAP_WRITE | FILE_MAP_READ | FILE_MAP_EXECUTE;
    let (sec, access) = with(|s| s.handles.get(&h).cloned()).ok_or(ERROR_INVALID_HANDLE)?;
    let Some(wanted) = wanted else { return Ok((sec, access)) };
    let specific = GENERIC.iter().filter(|g| wanted & g.0 != 0).fold(wanted & 0x0FFF_FFFF, |a, g| a | g.1);
    if specific & MAP_RIGHTS & !access != 0 {
        return Err(ERROR_ACCESS_DENIED);
    }
    Ok((sec, specific))
}

/// Weiteres Handle auf dieselbe Abbildung (DuplicateHandle)
pub(crate) fn duplicate(h: usize, wanted: Option<u32>) -> Result<usize, u32> {
    reduced(h, wanted).map(|(sec, access)| new_handle(sec, access))
}

/// Beschreibung und Deskriptor für einen anderen Prozess (xproc.rs). Darf der nur lesen, bekommt er
/// auch von Linux nur einen lesbaren Deskriptor.
pub(super) fn export(h: usize, wanted: Option<u32>) -> Result<(serde_json::Value, OwnedFd), u32> {
    let (sec, access) = reduced(h, wanted)?;
    let info = serde_json::json!({"size": sec.size, "protect": sec.protect, "pagefile": sec.pagefile, "access": access});
    if access & FILE_MAP_WRITE == 0 {
        if let Ok(f) = std::fs::File::open(format!("/proc/self/fd/{}", sec.fd)) {
            return Ok((info, f.into()));
        }
    }
    // SAFETY: gültiger Deskriptor des Abschnitts; das Duplikat gehört uns
    match unsafe { libc::fcntl(sec.fd, libc::F_DUPFD_CLOEXEC, 3) } {
        -1 => Err(errno_to_win(errno(), None)),
        // SAFETY: eben dupliziert
        fd => Ok((info, unsafe { OwnedFd::from_raw_fd(fd) })),
    }
}

/// Gegenstück zu `export`: liefert den Schritt, der das fertige Handle mit der Abbildung verbindet
pub(super) fn import(v: &serde_json::Value, fd: OwnedFd) -> Option<impl FnOnce(usize)> {
    let number = |k: &str| v[k].as_u64();
    let (size, protect, access) = (number("size")?, number("protect")? as u32, number("access")? as u32);
    let sec = Arc::new(Section { fd: fd.into_raw_fd(), size, protect, pagefile: v["pagefile"] == true, _name: None });
    Some(move |h| {
        with(|s| s.handles.insert(h, (sec, access)));
    })
}

/// Rechte des Handles (NtQueryObject)
pub(super) fn access(h: usize) -> Option<u32> {
    with(|s| s.handles.get(&h).map(|(_, access)| *access))
}

/// Größe und Herkunft einer Abbildung (NtQuerySection)
pub(super) fn describe(h: usize) -> Option<(u64, bool)> {
    with(|s| s.handles.get(&h).map(|(sec, _)| (sec.size, sec.pagefile)))
}

fn key(name: &str) -> String {
    let n = name.strip_prefix("Local\\").or_else(|| name.strip_prefix("Global\\")).unwrap_or(name);
    super::clientparts::in_namespace(n).to_lowercase()
}

// ---- Namen über Prozesse hinweg ------------------------------------------------------------------
//
// Hinter dem Namen steht eine Datei im Laufzeitordner (`shared::name`). Bei Speicher aus der
// Auslagerungsdatei ist sie zugleich der Speicher, sonst nennt sie die abgebildete Datei. Die
// Beschreibung steht in ihrer letzten Seite.

/// Benannte Abbildung aus der Auslagerungsdatei bzw. über `file` anlegen oder die bestehende öffnen
/// (dann zweiter Wert `true`)
fn publish(name: &str, size: u64, protect: u32, file: Option<i32>) -> std::io::Result<(Arc<Section>, bool)> {
    let path = match file {
        Some(fd) => {
            let st = std::fs::metadata(format!("/proc/self/fd/{fd}"))?;
            let path = std::fs::read_link(format!("/proc/self/fd/{fd}"))?.to_string_lossy().into_owned();
            // Eine schon gelöschte Datei (FILE_FLAG_DELETE_ON_CLOSE) ist nur noch über den Anleger zu erreichen
            Some(serde_json::json!({"ways": [format!("/proc/{}/fd/{fd}", std::process::id()), path], "dev": st.dev(), "ino": st.ino()}))
        }
        None => None,
    };
    let data = if path.is_none() { size.next_multiple_of(mem::PAGE_SIZE as u64) } else { 0 };
    let text = serde_json::json!({"size": size, "protect": protect, "file": path}).to_string();
    if text.len() > mem::PAGE_SIZE {
        return Err(ErrorKind::InvalidInput.into());
    }
    let init = |fd: &OwnedFd| {
        let f = std::fs::File::from(fd.try_clone()?);
        f.set_len(data + mem::PAGE_SIZE as u64)?;
        f.write_all_at(text.as_bytes(), data)
    };
    let (n, existed) = shared::name(&format!("section:{name}"), Some(&init))?.ok_or(ErrorKind::NotFound)?;
    Ok((attach(n)?, existed))
}

/// Abbildung hinter einem Namen
fn attach(n: shared::Name) -> std::io::Result<Arc<Section>> {
    let f = std::fs::File::from(n.fd().try_clone()?);
    let mut text = vec![0u8; mem::PAGE_SIZE];
    let data = f.metadata()?.len().checked_sub(mem::PAGE_SIZE as u64).ok_or(ErrorKind::InvalidData)?;
    f.read_exact_at(&mut text, data)?;
    let end = text.iter().position(|b| *b == 0).unwrap_or(text.len());
    let v: serde_json::Value = serde_json::from_slice(&text[..end])?;
    let (Some(size), Some(protect)) = (v["size"].as_u64(), v["protect"].as_u64()) else { return Err(ErrorKind::InvalidData.into()) };
    let file = v["file"].as_object();
    let fd: OwnedFd = match file {
        Some(o) => {
            let ways = o["ways"].as_array().into_iter().flatten().filter_map(|w| w.as_str());
            ways.filter_map(|w| std::fs::File::options().read(true).write(true).open(w).or_else(|_| std::fs::File::open(w)).ok())
                .find(|f| f.metadata().is_ok_and(|m| o["dev"] == m.dev() && o["ino"] == m.ino()))
                .ok_or(ErrorKind::NotFound)?
                .into()
        }
        None if size > data => return Err(ErrorKind::InvalidData.into()),
        None => f.into(),
    };
    Ok(Arc::new(Section { fd: fd.into_raw_fd(), size, protect: protect as u32, pagefile: file.is_none(), _name: Some(n) }))
}

fn new_handle(sec: Arc<Section>, access: u32) -> usize {
    let h = handles::insert(Object::Mapping);
    with(|s| s.handles.insert(h, (sec, access)));
    h
}

fn create(file: usize, protect: u32, size: u64, name: Option<String>) -> usize {
    let page = protect & 0xFF;
    if ![PAGE_READONLY, PAGE_READWRITE, PAGE_WRITECOPY, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY].contains(&page) {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    if let Some(n) = name.as_deref().filter(|n| !n.is_empty()) {
        if let Some(sec) = with(|s| s.names.get(&key(n)).and_then(|w| w.upgrade())) {
            // Gleichnamige Abbildung besteht: Handle darauf, Fehlercode zeigt das an (Doku)
            let h = new_handle(sec, FILE_MAP_ALL_ACCESS);
            teb::set_last_error(ERROR_ALREADY_EXISTS);
            return h;
        }
    }
    let pagefile = file == INVALID_HANDLE_VALUE || file as u32 == u32::MAX;
    let (fd, size) = if pagefile {
        if size == 0 {
            teb::set_last_error(ERROR_INVALID_PARAMETER);
            return 0;
        }
        if let Some(Ok((sec, existed))) = name.as_deref().filter(|n| !n.is_empty()).map(|n| publish(&key(n), size, page, None)) {
            return named_handle(name.as_deref(), sec, existed);
        }
        // SAFETY: Name ist ein gültiger C-String; Rückgabe wird geprüft
        let fd = unsafe { libc::memfd_create(c"nocta-pe-section".as_ptr(), libc::MFD_CLOEXEC) };
        // SAFETY: eigener, frischer Deskriptor
        if fd < 0 || unsafe { libc::ftruncate(fd, size as i64) } != 0 {
            teb::set_last_error(ERROR_NOT_ENOUGH_MEMORY);
            if fd >= 0 {
                // SAFETY: eigener Deskriptor
                unsafe { libc::close(fd) };
            }
            return 0;
        }
        (fd, size)
    } else {
        let Some(src) = fd_of(file) else { return 0 };
        // SAFETY: gültiger Deskriptor aus der Handle-Tabelle
        let fd = unsafe { libc::fcntl(src, libc::F_DUPFD_CLOEXEC, 3) };
        if fd < 0 {
            teb::set_last_error(errno_to_win(errno(), None));
            return 0;
        }
        // SAFETY: eben dupliziert
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        unsafe { libc::fstat(fd, &mut st) };
        let cur = st.st_size as u64;
        let writable = matches!(page, PAGE_READWRITE | PAGE_EXECUTE_READWRITE);
        let size = if size == 0 { cur } else { size };
        let fail = |e: u32| {
            // SAFETY: eigener Deskriptor
            unsafe { libc::close(fd) };
            teb::set_last_error(e);
            0
        };
        if size == 0 {
            return fail(ERROR_FILE_INVALID); // leere Datei ohne Größenangabe (Doku)
        }
        if size > cur {
            if !writable {
                return fail(ERROR_ACCESS_DENIED);
            }
            // Windows vergrößert die Datei auf die Abbildungsgröße
            // SAFETY: eigener Deskriptor
            if unsafe { libc::ftruncate(fd, size as i64) } != 0 {
                return fail(errno_to_win(errno(), None));
            }
        }
        (fd, size)
    };
    let mut sec = Section { fd, size, protect: page, pagefile, _name: None };
    if let Some(Ok((other, existed))) =
        name.as_deref().filter(|n| !n.is_empty() && !pagefile).map(|n| publish(&key(n), size, page, Some(fd)))
    {
        if existed {
            return named_handle(name.as_deref(), other, true);
        }
        // Eigenen Deskriptor behalten: Er hat genau die Rechte, mit denen das Programm die Datei öffnete
        sec._name = Arc::into_inner(other).and_then(|mut o| o._name.take());
    }
    named_handle(name.as_deref(), Arc::new(sec), false)
}

fn named_handle(name: Option<&str>, sec: Arc<Section>, existed: bool) -> usize {
    if let Some(n) = name.filter(|n| !n.is_empty()) {
        with(|s| s.names.insert(key(n), Arc::downgrade(&sec)));
    }
    let h = new_handle(sec, FILE_MAP_ALL_ACCESS);
    teb::set_last_error(if existed { ERROR_ALREADY_EXISTS } else { 0 });
    h
}

unsafe extern "win64" fn CreateFileMappingW(file: usize, sa: usize, protect: u32, hi: u32, lo: u32, name: *const u16) -> usize {
    super::kernelmore::created(create(file, protect, (hi as u64) << 32 | lo as u64, str_w(name)), sa)
}
unsafe extern "win64" fn CreateFileMappingA(file: usize, sa: usize, protect: u32, hi: u32, lo: u32, name: *const u8) -> usize {
    super::kernelmore::created(create(file, protect, (hi as u64) << 32 | lo as u64, str_a(name)), sa)
}

fn open(access: u32, name: Option<String>) -> usize {
    let Some(n) = name.filter(|n| !n.is_empty()) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    match with(|s| s.names.get(&key(&n)).and_then(|w| w.upgrade())) {
        Some(sec) => return new_handle(sec, access),
        None => {
            if let Some(sec) = shared::name(&format!("section:{}", key(&n)), None).ok().flatten().and_then(|(f, _)| attach(f).ok()) {
                with(|s| s.names.insert(key(&n), Arc::downgrade(&sec)));
                return new_handle(sec, access);
            }
            teb::set_last_error(ERROR_FILE_NOT_FOUND);
            0
        }
    }
}
unsafe extern "win64" fn OpenFileMappingW(access: u32, _inherit: Bool, name: *const u16) -> usize {
    open(access, str_w(name))
}
unsafe extern "win64" fn OpenFileMappingA(access: u32, _inherit: Bool, name: *const u8) -> usize {
    open(access, str_a(name))
}

unsafe extern "win64" fn MapViewOfFileEx(h: usize, access: u32, hi: u32, lo: u32, bytes: usize, base: usize) -> usize {
    let Some((sec, granted)) = with(|s| s.handles.get(&h).cloned()) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return 0;
    };
    let off = (hi as u64) << 32 | lo as u64;
    if off % GRANULARITY != 0 || base % GRANULARITY as usize != 0 {
        teb::set_last_error(ERROR_MAPPED_ALIGNMENT);
        return 0;
    }
    if off >= sec.size || bytes as u64 > sec.size - off {
        teb::set_last_error(ERROR_ACCESS_DENIED);
        return 0;
    }
    let len = if bytes == 0 { (sec.size - off) as usize } else { bytes };
    let copy = access & FILE_MAP_COPY != 0 && access & FILE_MAP_WRITE == 0;
    let write = access & FILE_MAP_WRITE != 0 || copy;
    let exec = access & FILE_MAP_EXECUTE != 0;
    let sec_writes = matches!(sec.protect, PAGE_READWRITE | PAGE_EXECUTE_READWRITE);
    let sec_copies = matches!(sec.protect, PAGE_WRITECOPY | PAGE_EXECUTE_WRITECOPY);
    let sec_exec = sec.protect >= PAGE_EXECUTE_READ;
    if (write && !copy && !sec_writes) || (copy && !sec_writes && !sec_copies) || (exec && !sec_exec) {
        teb::set_last_error(ERROR_ACCESS_DENIED);
        return 0;
    }
    // Rechte des Handles (OpenFileMapping): Schreiben braucht FILE_MAP_WRITE, Kopie/Lesen FILE_MAP_READ
    let want = if write && !copy { FILE_MAP_WRITE } else { 0 } | if exec { FILE_MAP_EXECUTE } else { 0 };
    let read_ok = granted & (FILE_MAP_READ | FILE_MAP_WRITE) != 0;
    if granted & want != want || !read_ok {
        teb::set_last_error(ERROR_ACCESS_DENIED);
        return 0;
    }
    let private = copy || sec_copies;
    let mut prot = if access & (FILE_MAP_READ | FILE_MAP_WRITE | FILE_MAP_COPY) != 0 { libc::PROT_READ } else { libc::PROT_NONE };
    if write {
        prot |= libc::PROT_WRITE;
    }
    if exec {
        prot |= libc::PROT_EXEC | libc::PROT_READ;
    }
    let flags = if private { libc::MAP_PRIVATE } else { libc::MAP_SHARED };
    let at = if base != 0 {
        Some((base, libc::MAP_FIXED_NOREPLACE))
    } else if crate::wow::active() {
        // 32-Bit-Programme: Platz unter 2 GiB reservieren, dann darüber abbilden (D-030)
        match crate::wow::low_map(len, libc::PROT_NONE) {
            Some(p) => Some((p, libc::MAP_FIXED)),
            None => {
                teb::set_last_error(ERROR_NOT_ENOUGH_MEMORY);
                return 0;
            }
        }
    } else {
        // Windows legt Ansichten auf 64-KiB-Grenzen: Platz reservieren, dann darüber abbilden
        mem::map_aligned(len, libc::PROT_NONE).map(|p| (p, libc::MAP_FIXED))
    };
    let Some((addr, extra)) = at else {
        teb::set_last_error(ERROR_NOT_ENOUGH_MEMORY);
        return 0;
    };
    let p = libc::mmap(addr as *mut _, len, prot, flags | extra, sec.fd, off as i64);
    if p == libc::MAP_FAILED && base == 0 {
        libc::munmap(addr as *mut _, len); // Reservierung zurückgeben
    }
    if p == libc::MAP_FAILED || (base != 0 && p as usize != base) {
        teb::set_last_error(if base != 0 { ERROR_INVALID_ADDRESS } else { ERROR_NOT_ENOUGH_MEMORY });
        return 0;
    }
    let p = p as usize;
    let win = match (write, private, exec) {
        (true, true, false) => PAGE_WRITECOPY,
        (true, true, true) => PAGE_EXECUTE_WRITECOPY,
        (true, false, false) => PAGE_READWRITE,
        (true, false, true) => PAGE_EXECUTE_READWRITE,
        (false, _, true) => PAGE_EXECUTE_READ,
        (false, _, false) => PAGE_READONLY,
    };
    let rounded = mem::align_up(len, mem::PAGE_SIZE);
    mem::track(p, rounded, win, MEM_MAPPED, p);
    with(|s| s.views.insert(p, (rounded, sec)));
    p
}
unsafe extern "win64" fn MapViewOfFile(h: usize, access: u32, hi: u32, lo: u32, bytes: usize) -> usize {
    MapViewOfFileEx(h, access, hi, lo, bytes, 0)
}

unsafe extern "win64" fn UnmapViewOfFile(base: usize) -> Bool {
    let Some((len, _sec)) = with(|s| s.views.remove(&base)) else {
        teb::set_last_error(ERROR_INVALID_ADDRESS);
        return FALSE;
    };
    // Erst austragen: nach munmap kann ein anderer Thread die Adresse sofort neu bekommen
    crate::crash::freed(base, len, "UnmapViewOfFile");
    mem::untrack(base, len);
    libc::munmap(base as *mut _, len);
    TRUE
}

unsafe extern "win64" fn FlushViewOfFile(addr: usize, bytes: usize) -> Bool {
    let view = with(|s| s.views.iter().find(|(b, (l, _))| addr >= **b && addr < **b + *l).map(|(b, (l, _))| (*b, *l)));
    let Some((b, l)) = view else {
        teb::set_last_error(ERROR_INVALID_ADDRESS);
        return FALSE;
    };
    let start = mem::align_down(addr, mem::PAGE_SIZE);
    let end = if bytes == 0 { b + l } else { (addr + bytes).min(b + l) };
    if libc::msync(start as *mut _, end - start, libc::MS_SYNC) != 0 {
        teb::set_last_error(errno_to_win(errno(), None));
        return FALSE;
    }
    TRUE
}

/// ZwMapViewOfSection, nur für den eigenen Prozess. SECTION_MAP_* sind dieselben Werte wie FILE_MAP_*.
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn NtMapViewOfSection(
    section: usize,
    process: usize,
    base: *mut u8,
    _zero_bits: usize,
    _commit: usize,
    offset: *mut u64,
    size: *mut u8,
    _inherit: u32,
    _kind: u32,
    protect: u32,
) -> u32 {
    if base.is_null() || size.is_null() {
        return 0xC000_000D; // STATUS_INVALID_PARAMETER
    }
    if super::process::GetProcessId(process) != libc::getpid() as u32 {
        return 0xC000_00BB; // STATUS_NOT_SUPPORTED
    }
    let access = match protect {
        PAGE_READWRITE => FILE_MAP_WRITE | FILE_MAP_READ,
        PAGE_WRITECOPY => FILE_MAP_COPY,
        PAGE_EXECUTE_READWRITE => FILE_MAP_WRITE | FILE_MAP_READ | FILE_MAP_EXECUTE,
        PAGE_EXECUTE_WRITECOPY => FILE_MAP_COPY | FILE_MAP_EXECUTE,
        PAGE_EXECUTE_READ => FILE_MAP_READ | FILE_MAP_EXECUTE,
        _ => FILE_MAP_READ,
    };
    let off = if offset.is_null() { 0 } else { offset.read_unaligned() };
    let bytes = crate::wow::get_ptr(size);
    let p = MapViewOfFileEx(section, access, (off >> 32) as u32, off as u32, bytes, crate::wow::get_ptr(base));
    if p == 0 {
        return super::aio::status_of(teb::last_error());
    }
    crate::wow::put_ptr(base, p);
    crate::wow::put_ptr(size, crate::mem::tracked_extent(p));
    0
}
unsafe extern "win64" fn NtUnmapViewOfSection(process: usize, base: usize) -> u32 {
    if super::process::GetProcessId(process) != libc::getpid() as u32 {
        return 0xC000_00BB;
    }
    if UnmapViewOfFile(base) != 0 {
        0
    } else {
        0xC000_0019 // STATUS_NOT_MAPPED_VIEW
    }
}
pub fn ntdll_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![NtMapViewOfSection, NtUnmapViewOfSection]
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        CreateFileMappingW,
        CreateFileMappingA,
        OpenFileMappingW,
        OpenFileMappingA,
        MapViewOfFile,
        MapViewOfFileEx,
        UnmapViewOfFile,
        FlushViewOfFile
    ]
}
