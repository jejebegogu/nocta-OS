//! Lädt ein PE32+-Programm in den Speicher und startet es.

use crate::mem::{self, PAGE_SIZE};
use crate::pe::{ImportName, PeError, PeFile};
use crate::teb;
use crate::win;
use std::fmt;

#[derive(Debug)]
pub enum LoadError {
    Pe(PeError),
    Io(std::io::Error),
    MissingDll(String),
    Layout(String),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Pe(e) => write!(f, "{e}"),
            LoadError::Io(e) => write!(f, "E/A-Fehler: {e}"),
            LoadError::MissingDll(d) => write!(f, "benötigte DLL nicht verfügbar: {d}"),
            LoadError::Layout(m) => write!(f, "ungültiges Speicherlayout: {m}"),
        }
    }
}
impl std::error::Error for LoadError {}
impl From<PeError> for LoadError {
    fn from(e: PeError) -> Self {
        LoadError::Pe(e)
    }
}
impl From<std::io::Error> for LoadError {
    fn from(e: std::io::Error) -> Self {
        LoadError::Io(e)
    }
}

/// Bericht über ein geladenes Image (für Diagnose und Tests).
#[derive(Debug, Clone, Default)]
pub struct LoadReport {
    pub base: usize,
    pub relocated: bool,
    pub resolved: Vec<String>,
    pub missing: Vec<String>,
}

pub struct LoadedImage {
    pub base: usize,
    pub size: usize,
    pub entry: usize,
    pub tls_callbacks: Vec<usize>,
    pub tls_array: usize,
    /// Unveränderte TLS-Vorlage (inkl. Nullbereich) für weitere Threads.
    pub tls_template: Vec<u8>,
    pub report: LoadReport,
    /// 32-Bit-Programm (D-030)
    pub is32: bool,
}

/// Wie mit fehlenden Importen umgegangen wird.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissingPolicy {
    /// Stub einsetzen, der erst beim Aufruf abbricht (Standard – viele Importe werden nie benutzt).
    LazyFail,
    /// Laden sofort abbrechen.
    Strict,
}

pub fn load(pe: &PeFile, policy: MissingPolicy) -> Result<LoadedImage, LoadError> {
    map(pe, policy, false, None)
}

/// Bildet eine PE-DLL ab (Importe rekursiv, statisches TLS mit eigenem Index); DllMain ruft
/// [`crate::modules`] auf. `dir` ist ihr Ordner (für die Suche nach weiteren DLLs).
pub fn load_dll(pe: &PeFile, dir: Option<&std::path::Path>) -> Result<LoadedImage, LoadError> {
    if !pe.is_dll() {
        return Err(LoadError::Layout("Datei ist keine DLL".into()));
    }
    map(pe, MissingPolicy::LazyFail, true, dir)
}

fn map(pe: &PeFile, policy: MissingPolicy, dll: bool, dir: Option<&std::path::Path>) -> Result<LoadedImage, LoadError> {
    let size = mem::align_up(pe.size_of_image as usize, PAGE_SIZE);
    if size == 0 || pe.size_of_headers as usize > size {
        return Err(LoadError::Layout("SizeOfImage".into()));
    }
    for s in &pe.sections {
        let end = s.virtual_address as u64 + s.mem_size() as u64;
        if end > size as u64 {
            return Err(LoadError::Layout(format!("Sektion {} liegt außerhalb des Images", s.name)));
        }
        if s.raw_size > 0 && s.raw_offset as u64 + s.raw_size.min(s.mem_size().max(s.raw_size)) as u64 > pe.data.len() as u64 {
            return Err(LoadError::Layout(format!("Sektion {} ragt über das Dateiende", s.name)));
        }
    }
    if pe.is32 && !dll {
        // Ab hier liegt aller neue Speicher unter 2 GiB (D-030)
        crate::wow::activate();
    }
    let base = mem::map_anywhere_or_at(pe.image_base as usize, size)?;
    if pe.is32 && !dll {
        crate::wow::set_image_base(base);
    }
    let mut report = LoadReport { base, relocated: base as u64 != pe.image_base, ..Default::default() };

    unsafe {
        // Header und Sektionen kopieren
        let hdr = (pe.size_of_headers as usize).min(pe.data.len());
        std::ptr::copy_nonoverlapping(pe.data.as_ptr(), base as *mut u8, hdr);
        for s in &pe.sections {
            let n = s.raw_size.min(s.mem_size().max(s.raw_size)) as usize;
            let n = n.min(s.mem_size() as usize).max(if s.virtual_size == 0 { n } else { 0 });
            if n > 0 {
                std::ptr::copy_nonoverlapping(
                    pe.data.as_ptr().add(s.raw_offset as usize),
                    (base + s.virtual_address as usize) as *mut u8,
                    n,
                );
            }
        }
    }

    // Relokationen
    let delta = (base as u64).wrapping_sub(pe.image_base);
    if delta != 0 {
        // Ohne Tabelle, aber auch ohne RELOCS_STRIPPED: Es gibt nichts anzupassen (reine
        // Weiterleitungs-DLLs wie python3.dll)
        const RELOCS_STRIPPED: u16 = 1;
        if pe.dir(crate::pe::DIR_BASERELOC).rva == 0 && pe.characteristics & RELOCS_STRIPPED != 0 {
            return Err(LoadError::Layout("Image kann nicht an seiner Wunschadresse liegen und hat keine Relokationen".into()));
        }
        for r in pe.relocations()? {
            let at = base + r.rva as usize;
            if r.rva as usize + 8 > size && r.kind == 10 {
                return Err(LoadError::Layout(format!("Relokation außerhalb des Images: 0x{:x}", r.rva)));
            }
            unsafe {
                match r.kind {
                    0 => {}
                    3 => {
                        let p = at as *mut u32;
                        p.write_unaligned(p.read_unaligned().wrapping_add(delta as u32));
                    }
                    10 => {
                        let p = at as *mut u64;
                        p.write_unaligned(p.read_unaligned().wrapping_add(delta));
                    }
                    k => return Err(LoadError::Pe(PeError::Unsupported(format!("Relokationstyp {k}")))),
                }
            }
        }
    }

    // Importe auflösen
    for imp in pe.imports()? {
        let table = win::builtin_exports(&imp.dll);
        // Keine eingebaute DLL: mitgelieferte PE-DLL suchen und laden (KI-PE-018)
        let pe_dll = if table.is_none() {
            match crate::modules::load(&imp.dll, dir) {
                Ok(b) => Some(b),
                Err(_) => {
                    if policy == MissingPolicy::Strict {
                        return Err(LoadError::MissingDll(imp.dll.clone()));
                    }
                    if std::env::var_os("NOCTA_PE_TRACE").is_some() {
                        eprintln!("nocta-pe: importierte DLL {} nicht gefunden", imp.dll);
                    }
                    None
                }
            }
        } else {
            None
        };
        for e in &imp.entries {
            let (label, addr) = match &e.name {
                ImportName::Name { name, .. } => {
                    (name.clone(), table.as_ref().and_then(|t| t.iter().find(|(n, _)| n == name).map(|(_, a)| *a)))
                }
                ImportName::Ordinal(o) => match win::ordinal_name(&imp.dll, *o) {
                    // Bekannte Ordinalzahl: unter ihrem Namen auflösen (auch für 32-Bit-Signaturen)
                    Some(n) => (n.to_string(), table.as_ref().and_then(|t| t.iter().find(|(m, _)| *m == n).map(|(_, a)| *a))),
                    None => (format!("#{o}"), None),
                },
            };
            let full = format!("{}!{}", win::normalize_dll(&imp.dll), label);
            // 32 Bit: Datenexporte als eigene Kopien, Funktionen über Sprungstellen
            let addr = if let Some(b) = pe_dll {
                let sym = match &e.name {
                    ImportName::Name { name, .. } => crate::modules::Sym::Name(name),
                    ImportName::Ordinal(o) => crate::modules::Sym::Ordinal(*o),
                };
                crate::modules::export_address(b, &sym)
            } else if pe.is32 {
                match (crate::wow::data_import(&imp.dll, &label), addr) {
                    (Some(d), _) => Some(d),
                    (None, Some(a)) => Some(crate::wow::thunk_for(&imp.dll, &label, a) as usize),
                    (None, None) => None,
                }
            } else if crate::calltrace64::enabled() && !is_crt_dll(&imp.dll) {
                addr.map(|a| crate::calltrace64::wrap(full.clone(), a))
            } else {
                addr
            };
            let addr = match addr {
                Some(a) => {
                    report.resolved.push(full);
                    a
                }
                None => {
                    if policy == MissingPolicy::Strict {
                        return Err(LoadError::MissingDll(full));
                    }
                    report.missing.push(full);
                    if pe.is32 {
                        crate::wow::missing_thunk(&imp.dll, &label) as usize
                    } else {
                        win::make_missing_stub(&imp.dll, &label)
                    }
                }
            };
            if pe.is32 {
                unsafe { ((base + e.iat_rva as usize) as *mut u32).write_unaligned(addr as u32) };
            } else {
                unsafe { ((base + e.iat_rva as usize) as *mut usize).write_unaligned(addr) };
            }
        }
    }

    // Statisches TLS: Vorlage kopieren, Index 0 vergeben, Array für den TEB anlegen.
    let mut tls_callbacks = Vec::new();
    let mut tls_array = 0usize;
    let mut tls_template = Vec::new();
    if let Some(tls) = pe.tls()? {
        let to_rt = |va: u64| -> usize { va.wrapping_add(delta) as usize };
        let in_image = |va: u64, len: usize| -> bool {
            let a = to_rt(va);
            a >= base && a.checked_add(len).is_some_and(|e| e <= base + size)
        };
        let tmpl_len = tls.raw_data_end.saturating_sub(tls.raw_data_start) as usize;
        if tmpl_len > 0 && !in_image(tls.raw_data_start, tmpl_len) {
            return Err(LoadError::Layout("TLS-Vorlage außerhalb des Images".into()));
        }
        let block = vec![0u8; tmpl_len + tls.size_of_zero_fill as usize].into_boxed_slice();
        let block = Box::leak(block);
        unsafe {
            if tmpl_len > 0 {
                std::ptr::copy_nonoverlapping(to_rt(tls.raw_data_start) as *const u8, block.as_mut_ptr(), tmpl_len);
            }
            if tls.address_of_index != 0 {
                if !in_image(tls.address_of_index, 4) {
                    return Err(LoadError::Layout("TLS-Index außerhalb des Images".into()));
                }
                // EXE: Index 0; DLLs bekommen eigene Indizes (siehe unten)
                *(to_rt(tls.address_of_index) as *mut u32) = 0;
            }
            if tls.address_of_callbacks != 0 {
                // Das Callback-Array liegt im Image und wurde bereits reloziert: Einträge sind
                // Laufzeitadressen. Die Verzeichnisfelder selbst stammen aus der Datei.
                let mut va = tls.address_of_callbacks;
                let step = if pe.is32 { 4 } else { 8 };
                loop {
                    if !in_image(va, step as usize) {
                        return Err(LoadError::Layout("TLS-Callback-Liste außerhalb des Images".into()));
                    }
                    let cb = if pe.is32 {
                        (to_rt(va) as *const u32).read_unaligned() as usize
                    } else {
                        (to_rt(va) as *const u64).read_unaligned() as usize
                    };
                    if cb == 0 {
                        break;
                    }
                    if cb < base || cb >= base + size {
                        return Err(LoadError::Layout(format!("TLS-Callback 0x{cb:x} außerhalb des Images")));
                    }
                    tls_callbacks.push(cb);
                    va += step;
                }
            }
        }
        tls_template = block.to_vec();
        if dll {
            let slot = crate::modules::add_tls(tls_template.clone());
            if tls.address_of_index != 0 {
                unsafe { *(to_rt(tls.address_of_index) as *mut u32) = slot as u32 };
            }
        } else if pe.is32 {
            crate::wow::set_tls_template(tls_template.clone());
            tls_array = 0;
        } else {
            tls_array = new_tls_array(&tls_template);
        }
    } else if !dll && !pe.is32 && !crate::modules::tls_templates().is_empty() {
        // EXE ohne eigenes TLS, aber DLLs mit statischem TLS: Feld trotzdem anlegen
        tls_array = new_tls_array(&[]);
    }

    // Seitenschutz setzen und Buchführung
    mem::track(base, size, mem::PAGE_READONLY, mem::MEM_IMAGE, base);
    mem::protect(base, pe.size_of_headers as usize, mem::PAGE_READONLY).map_err(std::io::Error::from_raw_os_error)?;
    for s in &pe.sections {
        let len = mem::align_up(s.mem_size() as usize, PAGE_SIZE);
        if len == 0 {
            continue;
        }
        let prot = mem::section_to_win(s.characteristics);
        mem::protect(base + s.virtual_address as usize, len, prot).map_err(std::io::Error::from_raw_os_error)?;
    }
    // Buchführung so setzen, dass allocation_protect dem Windows-Verhalten entspricht.
    for s in &pe.sections {
        let len = mem::align_up(s.mem_size() as usize, PAGE_SIZE);
        mem::track(base + s.virtual_address as usize, len, mem::section_to_win(s.characteristics), mem::MEM_IMAGE, base);
    }

    // Ausnahmetabelle (.pdata) für SEH/Abwicklung registrieren (32 Bit: SEH über FS:[0], Stufe 3)
    let exc = pe.dir(crate::pe::DIR_EXCEPTION);
    if pe.is32 {
    } else if exc.rva != 0 && exc.size >= 12 {
        crate::unwind::register_image(crate::unwind::ImageTable {
            base,
            size,
            pdata: base + exc.rva as usize,
            count: exc.size as usize / 12,
        });
    } else {
        crate::unwind::register_image(crate::unwind::ImageTable { base, size, pdata: 0, count: 0 });
    }

    Ok(LoadedImage { base, size, entry: base + pe.entry_rva as usize, tls_callbacks, tls_array, tls_template, report, is32: pe.is32 })
}

/// Legt ein TLS-Array (ThreadLocalStoragePointer) an, dessen Eintrag [0] auf eine frische Kopie der
/// Vorlage zeigt. Lebt so lange wie der Prozess (Threads geben es nicht frei, KI-PE-006).
pub fn new_tls_array(template: &[u8]) -> usize {
    let block = Box::leak(template.to_vec().into_boxed_slice());
    let arr = Box::leak(vec![0usize; 64].into_boxed_slice());
    arr[0] = block.as_mut_ptr() as usize;
    // Statisches TLS mitgelieferter DLLs (eigene Indizes ab 1)
    for (slot, t) in crate::modules::tls_templates() {
        if slot < arr.len() {
            arr[slot] = Box::leak(t.into_boxed_slice()).as_mut_ptr() as usize;
        }
    }
    arr.as_ptr() as usize
}

/// Was neue Threads des Programms brauchen (gesetzt von [`run`]).
pub struct ThreadSetup {
    pub base: usize,
    pub tls_template: Option<Vec<u8>>,
    pub tls_callbacks: Vec<usize>,
}
pub static THREAD_SETUP: std::sync::OnceLock<ThreadSetup> = std::sync::OnceLock::new();

/// Startet ein geladenes Programm im aktuellen Thread. Kehrt nur zurück, wenn der
/// Einstiegspunkt zurückkehrt (dann mit dessen Rückgabewert als Exitcode).
///
/// # Safety
/// Führt fremden Maschinencode aus.
pub unsafe fn run(img: &LoadedImage, args: Vec<String>) -> Result<u32, LoadError> {
    init_main(img, args)?;
    const DLL_PROCESS_ATTACH: u32 = 1;
    if img.is32 {
        let t = crate::wow::thread();
        for &cb in &img.tls_callbacks {
            crate::wow::call32(cb as u32, &[img.base as u32, DLL_PROCESS_ATTACH, 0]);
        }
        let peb = (t.teb as *const u32).add(0x30 / 4).read();
        return Ok(crate::wow::call32(img.entry as u32, &[peb]) as u32);
    }
    for &cb in &img.tls_callbacks {
        let f: extern "win64" fn(usize, u32, usize) = std::mem::transmute(cb);
        f(img.base, DLL_PROCESS_ATTACH, 0);
    }
    let entry: extern "win64" fn() -> u32 = std::mem::transmute(img.entry);
    Ok(entry())
}

/// Für das eingebaute regsvr32: eine DLL als Hauptmodul laden lassen, DllMain(PROCESS_ATTACH)
/// rufen und dann `export` mit höchstens einem Argument (DllRegisterServer, Aktionen in
/// MSI-Paketen); Rückgabe ihr Ergebnis.
pub unsafe fn run_dll_export(img: &LoadedImage, path: &str, export: &str, args: &[usize]) -> Result<u32, LoadError> {
    init_main(img, vec![path.to_string()])?;
    const DLL_PROCESS_ATTACH: usize = 1;
    let call = |f: usize, a: &[usize]| -> usize {
        if img.is32 {
            let v: Vec<u32> = a.iter().map(|&x| x as u32).collect();
            crate::wow::call32(f as u32, &v) as u32 as usize
        } else {
            match a.len() {
                0 => std::mem::transmute::<usize, extern "win64" fn() -> usize>(f)(),
                1 => std::mem::transmute::<usize, extern "win64" fn(usize) -> usize>(f)(a[0]),
                _ => std::mem::transmute::<usize, extern "win64" fn(usize, usize, usize) -> usize>(f)(a[0], a[1], a[2]),
            }
        }
    };
    for &cb in &img.tls_callbacks {
        call(cb, &[img.base, DLL_PROCESS_ATTACH, 0]);
    }
    if img.entry != 0 && call(img.entry, &[img.base, DLL_PROCESS_ATTACH, 0]) as u32 == 0 {
        return Err(LoadError::MissingDll(format!("{path}: DllMain meldet einen Fehler")));
    }
    let Some(f) = crate::modules::export_address(img.base, &crate::modules::Sym::Name(export)) else {
        return Err(LoadError::MissingDll(format!("{path}: Einsprungpunkt {export} nicht gefunden")));
    };
    Ok(call(f, args) as u32)
}

/// Gemeinsame Vorbereitung des Hauptmoduls: Befehlszeile, TEB/PEB, SEH, DLL-Initialisierung
unsafe fn init_main(img: &LoadedImage, args: Vec<String>) -> Result<(), LoadError> {
    *win::kernel32::MAIN_IMAGE.lock().unwrap() = img.base;
    if let Some(exe) = args.first() {
        let p = std::path::Path::new(exe);
        *win::fs::EXE_PATH.lock().unwrap() = Some(p.canonicalize().unwrap_or_else(|_| p.to_path_buf()));
    }
    // Von CreateProcess gestartet: exakte Befehlszeile des Elternprozesses übernehmen
    let (cmdline, crt_args) = match std::env::var(win::process::CMDLINE_ENV) {
        Ok(c) => {
            std::env::remove_var(win::process::CMDLINE_ENV);
            let a = win::process::split_command_line(&c);
            (c, a)
        }
        Err(_) => {
            let c = args
                .iter()
                .map(|a| if a.is_empty() || a.contains(' ') || a.contains('\t') { format!("\"{a}\"") } else { a.clone() })
                .collect::<Vec<_>>()
                .join(" ");
            (c, args)
        }
    };
    win::kernel32::set_command_line(&cmdline);
    win::msvcrt::set_args(crt_args);
    let _ = THREAD_SETUP.set(ThreadSetup {
        base: img.base,
        tls_template: (img.tls_array != 0).then(|| img.tls_template.clone()),
        tls_callbacks: img.tls_callbacks.clone(),
    });
    teb::init_peb(img.base);
    teb::init_thread(img.tls_array)?;
    if img.is32 {
        // 32 Bit: TEB32/Stapel anlegen (vor der Initialisierung der DLLs)
        let _ = crate::wow::thread();
    }
    win::seh::install();
    if let Err(d) = crate::modules::init_pending() {
        return Err(LoadError::MissingDll(format!("{d} (Initialisierung fehlgeschlagen)")));
    }
    Ok(())
}

/// C-Laufzeit-DLLs exportieren auch Daten – deren Adressen dürfen nicht umgeleitet werden
fn is_crt_dll(dll: &str) -> bool {
    let d = win::normalize_dll(dll);
    d.starts_with("msvcr") || d == "ucrtbase" || d.starts_with("api-ms-win-crt-") || d.starts_with("vcruntime") || d.starts_with("msvcp")
}
