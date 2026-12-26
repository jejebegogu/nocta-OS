//! Mitgelieferte PE-DLLs eines Programms (KI-PE-018): Suchen, Laden, Initialisieren, Exporte.
//!
//! Ablauf wie in der PE/COFF-Spezifikation und der Microsoft-Doku („Dynamic-Link Library Search
//! Order“, „DllMain“): Die DLL wird wie eine EXE abgebildet und reloziert ([`crate::loader`]),
//! ihre Importe werden rekursiv aufgelöst (eingebaute DLLs zuerst, sonst weitere PE-DLLs), danach
//! laufen TLS-Callbacks und `DllMain(DLL_PROCESS_ATTACH)` – Abhängigkeiten vor den abhängigen
//! Modulen. Beim Start eines Programms werden die Initialisierungen gesammelt und erst nach dem
//! Anlegen von TEB/PEB ausgeführt ([`init_pending`]).
//!
//! Suchreihenfolge für Namen ohne Pfad: Ordner der EXE, Ordner des importierenden Moduls,
//! Arbeitsverzeichnis, `C:\Windows\System32`, `C:\Windows`.
//! Grenzen (KI-PE-018): `FreeLibrary` ruft `DLL_PROCESS_DETACH`, gibt den Speicher aber nicht
//! frei; statisches TLS einer nachgeladenen DLL bekommen nur der ladende und spätere Threads.

use crate::pe::PeFile;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const DLL_PROCESS_DETACH: u32 = 0;
pub const DLL_PROCESS_ATTACH: u32 = 1;

const ERROR_MOD_NOT_FOUND: u32 = 126;
const ERROR_BAD_EXE_FORMAT: u32 = 193;
const ERROR_DLL_INIT_FAILED: u32 = 1114;

#[derive(Clone)]
pub struct Module {
    /// Dateiname in Kleinbuchstaben, mit Endung (z. B. „iscmplr.dll“)
    pub name: String,
    pub path: PathBuf,
    pub base: usize,
    pub size: usize,
    /// DllMain (0 = keine)
    pub entry: usize,
    pub tls_callbacks: Vec<usize>,
    pub refs: u32,
    /// DisableThreadLibraryCalls: keine DLL_THREAD_ATTACH/DETACH
    pub no_thread_calls: bool,
    /// DLL_PROCESS_ATTACH ist gelaufen
    pub attached: bool,
    /// Reihenfolge der Initialisierung (für DLL_PROCESS_DETACH beim Prozessende rückwärts)
    pub attach_seq: u64,
}

static MODULES: Mutex<Vec<Module>> = Mutex::new(Vec::new());
/// Beim Programmstart geladene DLLs, deren Initialisierung noch aussteht (in Ladereihenfolge)
static PENDING: Mutex<Option<Vec<usize>>> = Mutex::new(None);
/// Statisches TLS
struct Tls {
    /// Vorlagen der DLLs; Index = Platz + 1 (0 gehört der EXE)
    templates: Vec<Vec<u8>>,
    /// Arrays der laufenden Threads: (Adresse, Breite eines Eintrags)
    arrays: Vec<(usize, usize)>,
}
static TLS: Mutex<Tls> = Mutex::new(Tls { templates: Vec::new(), arrays: Vec::new() });
/// Einträge je Array: so viele DLLs mit statischem TLS sind möglich
const TLS_SLOTS: usize = 256;

thread_local! {
    /// Module, deren Importe gerade aufgelöst werden (Zyklen erkennen)
    static LOADING: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn file_key(name: &str) -> String {
    let file = name.rsplit(['\\', '/']).next().unwrap_or(name).to_ascii_lowercase();
    if file.contains('.') {
        file
    } else {
        format!("{file}.dll")
    }
}

/// Programmstart: Initialisierungen sammeln statt sofort auszuführen
pub fn defer_init() {
    *PENDING.lock().unwrap() = Some(Vec::new());
}

/// Nach dem Anlegen von TEB/PEB: gesammelte DllMain-Aufrufe ausführen. Schlägt eine fehl,
/// liefert die Funktion den Namen der DLL (Windows bricht den Start dann ab).
pub fn init_pending() -> Result<(), String> {
    let list = PENDING.lock().unwrap().take().unwrap_or_default();
    for base in list {
        if !attach(base) {
            return Err(by_base(base).map(|m| m.name).unwrap_or_default());
        }
    }
    Ok(())
}

pub fn by_base(base: usize) -> Option<Module> {
    MODULES.lock().unwrap().iter().find(|m| m.base == base).cloned()
}

/// Alle geladenen Module (für CreateToolhelp32Snapshot)
pub fn snapshot() -> Vec<Module> {
    MODULES.lock().unwrap().clone()
}

/// Modul, in dessen Image die Adresse liegt
pub fn containing(addr: usize) -> Option<Module> {
    MODULES.lock().unwrap().iter().find(|m| addr >= m.base && addr < m.base + m.size).cloned()
}

/// Bereits geladene DLL nach Dateiname (ohne Pfad, Endung optional)
pub fn find_loaded(name: &str) -> Option<usize> {
    let key = file_key(name);
    MODULES.lock().unwrap().iter().find(|m| m.name == key).map(|m| m.base)
}

/// SetDllDirectory: None = Standard; Some(None) = aktueller Ordner entfernt; Some(Some(d)) = d
/// statt des aktuellen Ordners. AddDllDirectory: zusätzliche Ordner (Kennung, Pfad).
pub static DLL_DIR: Mutex<Option<Option<PathBuf>>> = Mutex::new(None);
pub static ADDED_DIRS: Mutex<Vec<(usize, PathBuf)>> = Mutex::new(Vec::new());

pub(crate) fn search(name: &str, from: Option<&Path>) -> Option<PathBuf> {
    let has_path = name.contains(['\\', '/']);
    let mut file = name.to_string();
    if !file.rsplit(['\\', '/']).next().unwrap_or("").contains('.') {
        file.push_str(".dll");
    }
    // Absolut (Laufwerk oder \\Server bzw. \ am Anfang): direkt. Relativ mit Ordner
    // („sub\\x.dll“): wie Windows an jeden Ordner der Suchreihenfolge anhängen.
    let absolute = file.as_bytes().get(1) == Some(&b':') || file.starts_with(['\\', '/']);
    if has_path && absolute {
        let p = crate::win::paths::to_unix(&file).ok()?;
        return p.is_file().then_some(p);
    }
    let file = file.replace('\\', "/");
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(exe) = crate::win::fs::EXE_PATH.lock().unwrap().clone() {
        if let Some(d) = exe.parent() {
            dirs.push(d.to_path_buf());
        }
    }
    if let Some(f) = from {
        dirs.push(f.to_path_buf());
    }
    dirs.extend(ADDED_DIRS.lock().unwrap().iter().map(|(_, d)| d.clone()));
    match DLL_DIR.lock().unwrap().clone() {
        None => {
            if let Ok(c) = std::env::current_dir() {
                dirs.push(c);
            }
        }
        Some(Some(d)) => dirs.push(d),
        Some(None) => {}
    }
    for sys in ["C:\\Windows\\System32", "C:\\Windows"] {
        if let Ok(p) = crate::win::paths::to_unix(sys) {
            dirs.push(p);
        }
    }
    dirs.into_iter().map(|d| crate::win::paths::resolve_case(&d.join(&file))).find(|p| p.is_file())
}

/// Lädt eine PE-DLL (oder erhöht den Zähler einer geladenen). `from` ist der Ordner des
/// importierenden Moduls. Fehler: Windows-Fehlercode.
pub fn load(name: &str, from: Option<&Path>) -> Result<usize, u32> {
    let key = file_key(name);
    {
        let mut m = MODULES.lock().unwrap();
        if let Some(x) = m.iter_mut().find(|x| x.name == key) {
            x.refs += 1;
            return Ok(x.base);
        }
    }
    if LOADING.with(|l| l.borrow().contains(&key)) {
        eprintln!("nocta-pe: zyklische DLL-Abhängigkeit über {key} wird nicht unterstützt (KI-PE-018)");
        return Err(ERROR_MOD_NOT_FOUND);
    }
    let Some(path) = search(name, from) else {
        return Err(ERROR_MOD_NOT_FOUND);
    };
    let bytes = std::fs::read(&path).map_err(|_| ERROR_MOD_NOT_FOUND)?;
    let pe = PeFile::parse(&bytes).map_err(|e| {
        eprintln!("nocta-pe: {}: keine gültige DLL ({e})", path.display());
        ERROR_BAD_EXE_FORMAT
    })?;
    if pe.is32 != crate::wow::active() {
        eprintln!("nocta-pe: {}: {}-Bit-DLL passt nicht zum Programm", path.display(), if pe.is32 { 32 } else { 64 });
        return Err(ERROR_BAD_EXE_FORMAT);
    }
    LOADING.with(|l| l.borrow_mut().push(key.clone()));
    let dir = path.parent().map(Path::to_path_buf);
    let img = crate::loader::load_dll(&pe, dir.as_deref());
    LOADING.with(|l| l.borrow_mut().retain(|k| *k != key));
    let img = img.map_err(|e| {
        eprintln!("nocta-pe: {}: {e}", path.display());
        ERROR_BAD_EXE_FORMAT
    })?;
    let entry = if pe.entry_rva != 0 { img.entry } else { 0 };
    let base = img.base;
    MODULES.lock().unwrap().push(Module {
        name: key,
        path,
        base,
        size: img.size,
        entry,
        tls_callbacks: img.tls_callbacks.clone(),
        refs: 1,
        no_thread_calls: false,
        attached: false,
        attach_seq: 0,
    });
    let deferred = {
        let mut p = PENDING.lock().unwrap();
        match p.as_mut() {
            Some(v) => {
                v.push(base);
                true
            }
            None => false,
        }
    };
    if !deferred && !attach(base) {
        MODULES.lock().unwrap().retain(|m| m.base != base);
        return Err(ERROR_DLL_INIT_FAILED);
    }
    Ok(base)
}

/// LoadLibraryEx mit LOAD_LIBRARY_AS_DATAFILE/AS_IMAGE_RESOURCE: nur Header und Sektionen
/// abbilden (für Ressourcen), ohne Relokationen, Importe und DllMain. Anders als Windows hat
/// das Handle keine markierten unteren Bits.
pub fn load_datafile(name: &str, from: Option<&Path>) -> Result<usize, u32> {
    let key = file_key(name);
    if let Some(b) = find_loaded(&key) {
        if let Some(x) = MODULES.lock().unwrap().iter_mut().find(|x| x.base == b) {
            x.refs += 1;
        }
        return Ok(b);
    }
    let path = search(name, from).ok_or(ERROR_MOD_NOT_FOUND)?;
    let bytes = std::fs::read(&path).map_err(|_| ERROR_MOD_NOT_FOUND)?;
    let pe = PeFile::parse(&bytes).map_err(|_| ERROR_BAD_EXE_FORMAT)?;
    let size = crate::mem::align_up(pe.size_of_image as usize, crate::mem::PAGE_SIZE);
    let base = crate::mem::map_anywhere_or_at(0, size).map_err(|_| 8u32)?;
    // SAFETY: frisch abgebildeter, beschreibbarer Bereich der Größe SizeOfImage; Grenzen geprüft
    unsafe {
        let hdr = (pe.size_of_headers as usize).min(bytes.len()).min(size);
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), base as *mut u8, hdr);
        for s in &pe.sections {
            let n = (s.raw_size as usize).min(s.mem_size() as usize).min(bytes.len().saturating_sub(s.raw_offset as usize));
            if n > 0 && s.virtual_address as usize + n <= size {
                std::ptr::copy_nonoverlapping(bytes.as_ptr().add(s.raw_offset as usize), (base + s.virtual_address as usize) as *mut u8, n);
            }
        }
    }
    MODULES.lock().unwrap().push(Module {
        name: key,
        path,
        base,
        size,
        entry: 0,
        tls_callbacks: Vec::new(),
        refs: 1,
        no_thread_calls: true,
        attached: false,
        attach_seq: 0,
    });
    Ok(base)
}

/// TLS-Callbacks und DllMain mit `reason` aufrufen; Rückgabe: Ergebnis von DllMain
fn call_init(m: &Module, reason: u32) -> bool {
    call_init_with(m, reason, 0)
}
/// `reserved`: lpReserved von DllMain (beim Prozessende ungleich 0, laut Doku)
fn call_init_with(m: &Module, reason: u32, reserved: usize) -> bool {
    // SAFETY: gettid hat keine Argumente
    let before = crate::teb::set_loader_lock_owner(unsafe { libc::gettid() } as usize);
    let ok = run_init(m, reason, reserved);
    crate::teb::set_loader_lock_owner(before);
    ok
}
fn run_init(m: &Module, reason: u32, reserved: usize) -> bool {
    for &cb in &m.tls_callbacks {
        // SAFETY: Callback-Adressen wurden beim Laden geprüft (liegen im Image)
        unsafe { crate::wow::call_app(cb, &[m.base, reason as usize, reserved]) };
    }
    if m.entry == 0 {
        return true;
    }
    // SAFETY: Einsprungpunkt der DLL (BOOL WINAPI DllMain(HINSTANCE, DWORD, LPVOID))
    let r = unsafe { crate::wow::call_app(m.entry, &[m.base, reason as usize, reserved]) };
    r as u32 != 0
}

static ATTACH_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static DETACHED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Prozessende (ExitProcess, exit, Rückkehr aus main): DLL_PROCESS_DETACH mit lpReserved ≠ 0
/// an alle initialisierten DLLs, in umgekehrter Reihenfolge der Initialisierung. Nur einmal,
/// auch wenn eine DllMain selbst ExitProcess aufruft.
pub fn process_detach() {
    if DETACHED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let mut list: Vec<Module> = MODULES.lock().unwrap().iter().filter(|m| m.attached).cloned().collect();
    list.sort_by_key(|m| std::cmp::Reverse(m.attach_seq));
    for m in list {
        call_init_with(&m, DLL_PROCESS_DETACH, 1);
    }
}

fn attach(base: usize) -> bool {
    let Some(m) = by_base(base) else { return false };
    let ok = call_init(&m, DLL_PROCESS_ATTACH);
    if ok {
        if let Some(x) = MODULES.lock().unwrap().iter_mut().find(|x| x.base == base) {
            x.attached = true;
            x.attach_seq = ATTACH_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    } else {
        eprintln!("nocta-pe: DllMain von {} meldet einen Fehler (DLL_PROCESS_ATTACH)", m.name);
    }
    ok
}

/// FreeLibrary: Zähler senken, bei 0 DLL_PROCESS_DETACH (der Speicher bleibt reserviert)
pub fn free(base: usize) -> bool {
    let m = {
        let mut v = MODULES.lock().unwrap();
        let Some(i) = v.iter().position(|m| m.base == base) else { return false };
        v[i].refs -= 1;
        if v[i].refs > 0 {
            return true;
        }
        v.remove(i)
    };
    if m.attached {
        call_init(&m, DLL_PROCESS_DETACH);
    }
    true
}

/// Zusätzliche Verweise (GetModuleHandleEx ohne UNCHANGED_REFCOUNT); `pin`: nie entladen
pub fn add_ref(base: usize, pin: bool) {
    if let Some(m) = MODULES.lock().unwrap().iter_mut().find(|m| m.base == base) {
        m.refs = if pin { u32::MAX / 2 } else { m.refs.saturating_add(1) };
    }
}

/// DisableThreadLibraryCalls
pub fn disable_thread_calls(base: usize) -> bool {
    match MODULES.lock().unwrap().iter_mut().find(|m| m.base == base) {
        Some(m) => {
            m.no_thread_calls = true;
            true
        }
        None => false,
    }
}

/// DLL_THREAD_ATTACH/DETACH an alle geladenen DLLs (im Thread, der startet bzw. endet)
pub fn thread_notify(reason: u32) {
    let list: Vec<Module> = MODULES.lock().unwrap().iter().filter(|m| m.attached).cloned().collect();
    for m in list {
        for &cb in &m.tls_callbacks {
            // SAFETY: wie in call_init
            unsafe { crate::wow::call_app(cb, &[m.base, reason as usize, 0]) };
        }
        if m.entry != 0 && !m.no_thread_calls {
            // SAFETY: wie in call_init
            unsafe { crate::wow::call_app(m.entry, &[m.base, reason as usize, 0]) };
        }
    }
}

// ---- Statisches TLS der DLLs -------------------------------------------------------------------

/// Legt eine Kopie der Vorlage an und trägt sie ein.
///
/// # Safety
/// `array` muss ein lebendes Array mit `TLS_SLOTS` Einträgen der Breite `width` sein, `slot` darin liegen.
unsafe fn fill_slot((array, width): (usize, usize), slot: usize, template: &[u8]) {
    let block = Box::leak(template.to_vec().into_boxed_slice()).as_mut_ptr() as usize;
    if width == 4 {
        (array as *mut u32).add(slot).write_volatile(block as u32);
    } else {
        (array as *mut usize).add(slot).write_volatile(block);
    }
}

/// Neuen TLS-Index für eine DLL vergeben. Wie bei Windows bekommen alle laufenden Threads ihren
/// Block sofort: Code der DLL greift ohne Prüfung darauf zu, auch in Threads, die vor ihr da waren.
pub fn add_tls(template: Vec<u8>) -> usize {
    let mut t = TLS.lock().unwrap();
    let slot = t.templates.len() + 1;
    if slot >= TLS_SLOTS {
        eprintln!("nocta-pe: zu viele DLLs mit statischem TLS (höchstens {})", TLS_SLOTS - 1);
        std::process::exit(1);
    }
    for &a in &t.arrays {
        // SAFETY: Arrays stehen nur in der Liste, solange sie leben (sie werden nie freigegeben)
        unsafe { fill_slot(a, slot, &template) };
    }
    t.templates.push(template);
    slot
}

/// Array (ThreadLocalStoragePointer) eines neuen Threads mit frischen Kopien aller Vorlagen; `width` ist
/// die Zeigerbreite des Programms. Es lebt so lange wie der Prozess (KI-PE-006).
pub fn new_tls_array(exe: Option<&[u8]>, width: usize) -> usize {
    let array = Box::leak(vec![0usize; TLS_SLOTS].into_boxed_slice()).as_ptr() as usize;
    let mut t = TLS.lock().unwrap();
    // SAFETY: eigenes Array, groß genug für beide Breiten; add_tls hält die Zahl der Vorlagen in Grenzen
    unsafe {
        if let Some(exe) = exe {
            fill_slot((array, width), 0, exe);
        }
        for (i, template) in t.templates.iter().enumerate() {
            fill_slot((array, width), i + 1, template);
        }
    }
    t.arrays.push((array, width));
    array
}

/// Threadende: später geladene DLLs legen für das Array keine Blöcke mehr an
pub fn retire_tls_array(array: usize) {
    TLS.lock().unwrap().arrays.retain(|a| a.0 != array);
}

// ---- Exporte abgebildeter Images ---------------------------------------------------------------

pub enum Sym<'a> {
    Name(&'a str),
    Ordinal(u16),
}

enum Hit {
    Addr(usize),
    Forward(String),
}

unsafe fn rd16(p: usize) -> u16 {
    std::ptr::read_unaligned(p as *const u16)
}
unsafe fn rd32(p: usize) -> u32 {
    std::ptr::read_unaligned(p as *const u32)
}

/// Export eines im Speicher abgebildeten Images (EXE oder DLL) suchen
unsafe fn export_in_image(base: usize, sym: &Sym) -> Option<Hit> {
    if rd16(base) != 0x5A4D {
        return None;
    }
    let nt = base + rd32(base + 0x3C) as usize;
    if rd32(nt) != 0x4550 {
        return None;
    }
    let opt = nt + 24;
    let dirs = match rd16(opt) {
        0x10B => opt + 96,
        0x20B => opt + 112,
        _ => return None,
    };
    let (rva, size) = (rd32(dirs), rd32(dirs + 4));
    if rva == 0 {
        return None;
    }
    let d = base + rva as usize;
    let ord_base = rd32(d + 16);
    let nfuncs = rd32(d + 20);
    let nnames = rd32(d + 24) as usize;
    let funcs = base + rd32(d + 28) as usize;
    let names = base + rd32(d + 32) as usize;
    let ords = base + rd32(d + 36) as usize;
    let index = match sym {
        Sym::Ordinal(o) => (*o as u32).checked_sub(ord_base)?,
        Sym::Name(n) => {
            let want = n.as_bytes();
            let i = (0..nnames).find(|&i| {
                let s = base + rd32(names + i * 4) as usize;
                std::ffi::CStr::from_ptr(s as *const libc::c_char).to_bytes() == want
            })?;
            rd16(ords + i * 2) as u32
        }
    };
    if index >= nfuncs {
        return None;
    }
    let f = rd32(funcs + index as usize * 4);
    if f == 0 {
        return None;
    }
    if f >= rva && f < rva + size {
        let s = std::ffi::CStr::from_ptr((base + f as usize) as *const libc::c_char);
        return Some(Hit::Forward(s.to_string_lossy().into_owned()));
    }
    Some(Hit::Addr(base + f as usize))
}

/// Adresse eines Exports (Weiterleitungen „DLL.Name“ bzw. „DLL.#Ordinal“ werden verfolgt;
/// Ziele in eingebauten DLLs bekommen in 32-Bit-Programmen ihre Sprungstelle)
pub fn export_address(base: usize, sym: &Sym) -> Option<usize> {
    let from = by_base(base).and_then(|m| m.path.parent().map(Path::to_path_buf));
    let mut hit = unsafe { export_in_image(base, sym)? };
    for _ in 0..8 {
        match hit {
            Hit::Addr(a) => return Some(a),
            Hit::Forward(f) => {
                let (dll, name) = f.split_once('.')?;
                let target = match name.strip_prefix('#') {
                    Some(n) => Sym::Ordinal(n.parse().ok()?),
                    None => Sym::Name(name),
                };
                if crate::win::is_builtin(dll) {
                    return builtin_address(dll, &target);
                }
                let b = load(dll, from.as_deref()).ok()?;
                hit = unsafe { export_in_image(b, &target)? };
            }
        }
    }
    None
}

/// Export einer eingebauten DLL (32 Bit: Datenzelle bzw. Sprungstelle unter 2 GiB)
pub fn builtin_address(dll: &str, sym: &Sym) -> Option<usize> {
    let Sym::Name(name) = sym else { return None };
    let t = crate::win::builtin_exports(dll)?;
    let a = t.iter().find(|(n, _)| n == name).map(|(_, a)| *a)?;
    if crate::wow::active() {
        if let Some(d) = crate::wow::data_import(dll, name) {
            return Some(d);
        }
        return Some(crate::wow::thunk_for(dll, name, a) as usize);
    }
    Some(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dateischluessel() {
        assert_eq!(file_key("C:\\Programme\\X\\ISCmplr.DLL"), "iscmplr.dll");
        assert_eq!(file_key("zlib1"), "zlib1.dll");
        assert_eq!(file_key("hhctrl.ocx"), "hhctrl.ocx");
    }
}
