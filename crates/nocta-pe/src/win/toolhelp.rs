#![allow(non_snake_case)]
//! kernel32: Tool-Help-Momentaufnahmen (tlhelp32.h).
//!
//! Quellen: Microsoft-Dokumentation „CreateToolhelp32Snapshot“, „PROCESSENTRY32W“,
//! „MODULEENTRY32W“, „THREADENTRY32“, „Process32FirstW“, „Module32FirstW“, „Thread32First“.
//!
//! Prozesse und Threads kommen aus /proc (alle Linux-Prozesse, die wir sehen dürfen). Für
//! Prozesse unter nocta-pe steht als szExeFile der Name der Windows-EXE, sonst der
//! Linux-Programmname. Module gibt es nur für den eigenen Prozess (die von nocta-pe geladenen
//! PE-Images); fremde Prozesse liefern ERROR_ACCESS_DENIED. Heap-Listen (TH32CS_SNAPHEAPLIST)
//! werden nicht erfasst (KI-PE-040).

use super::handles;
use crate::teb;
use crate::wow;
use std::collections::HashMap;
use std::sync::Mutex;

const INVALID_HANDLE_VALUE: usize = usize::MAX;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_BAD_LENGTH: u32 = 24;
const ERROR_NO_MORE_FILES: u32 = 18;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_NOT_SUPPORTED: u32 = 50;

const TH32CS_SNAPPROCESS: u32 = 0x2;
const TH32CS_SNAPTHREAD: u32 = 0x4;
const TH32CS_SNAPMODULE: u32 = 0x8;
const TH32CS_SNAPMODULE32: u32 = 0x10;

#[derive(Clone)]
struct Proc {
    pid: u32,
    ppid: u32,
    threads: u32,
    exe: String,
}

#[derive(Clone)]
struct Mod {
    base: usize,
    size: u32,
    name: String,
    path: String,
}

#[derive(Default)]
struct Snap {
    procs: Vec<Proc>,
    threads: Vec<(u32, u32)>,
    mods: Vec<Mod>,
    pi: usize,
    ti: usize,
    mi: usize,
}

static SNAPS: Mutex<Option<HashMap<usize, Snap>>> = Mutex::new(None);

pub(super) fn forget(h: usize) {
    if let Some(m) = SNAPS.lock().unwrap().as_mut() {
        m.remove(&h);
    }
}

fn pids() -> Vec<u32> {
    let mut v: Vec<u32> = std::fs::read_dir("/proc")
        .map(|d| d.flatten().filter_map(|e| e.file_name().to_str().and_then(|s| s.parse().ok())).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// Windows-Name eines Prozesses: unter nocta-run die EXE aus der Befehlszeile
fn exe_name(pid: u32) -> Option<String> {
    let cmd = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let args: Vec<String> = cmd.split(|&b| b == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).into_owned()).collect();
    let base = |s: &str| s.rsplit(['/', '\\']).next().unwrap_or(s).to_string();
    if args.first().is_some_and(|a| base(a) == "nocta-run") {
        if let Some(e) = args.iter().skip(1).find(|a| !a.starts_with("--")) {
            return Some(base(e));
        }
    }
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    Some(comm.trim_end().to_string())
}

fn proc_info(pid: u32) -> Option<Proc> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // Feld 4 (ppid) und 20 (Threads) stehen hinter dem eingeklammerten Namen
    let rest = &stat[stat.rfind(')')? + 2..];
    let f: Vec<&str> = rest.split(' ').collect();
    let ppid = f.get(1)?.parse().ok()?;
    let threads = f.get(17)?.parse().ok()?;
    Some(Proc { pid, ppid, threads, exe: exe_name(pid)? })
}

extern "win64" fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> usize {
    let me = std::process::id();
    let mut s = Snap::default();
    if flags & TH32CS_SNAPPROCESS != 0 {
        s.procs = pids().into_iter().filter_map(proc_info).collect();
    }
    if flags & TH32CS_SNAPTHREAD != 0 {
        for p in pids() {
            if let Ok(d) = std::fs::read_dir(format!("/proc/{p}/task")) {
                let mut t: Vec<u32> = d.flatten().filter_map(|e| e.file_name().to_str().and_then(|x| x.parse().ok())).collect();
                t.sort();
                s.threads.extend(t.into_iter().map(|t| (t, p)));
            }
        }
    }
    if flags & (TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32) != 0 {
        if pid != 0 && pid != me {
            teb::set_last_error(ERROR_ACCESS_DENIED);
            return INVALID_HANDLE_VALUE;
        }
        let main = *super::kernel32::MAIN_IMAGE.lock().unwrap();
        // Hauptprogramm zuerst (wie unter Windows), dann die geladenen DLLs
        if let (Some(path), Some((size, _))) = (super::fs::module_path(0), main_image_info(main)) {
            let name = path.rsplit('\\').next().unwrap_or(&path).to_string();
            s.mods.push(Mod { base: main, size: size as u32, name, path });
        }
        s.mods.extend(crate::modules::snapshot().into_iter().filter(|m| m.base != main).map(|m| {
            let path = super::paths::to_windows(&m.path);
            let name = path.rsplit('\\').next().unwrap_or(&path).to_string();
            Mod { base: m.base, size: m.size as u32, name, path }
        }));
    }
    let h = handles::insert(handles::Object::Snapshot);
    SNAPS.lock().unwrap().get_or_insert_with(HashMap::new).insert(h, s);
    h
}

fn with_snap<R>(h: usize, f: impl FnOnce(&mut Snap) -> Option<R>) -> Option<R> {
    let mut g = SNAPS.lock().unwrap();
    let Some(s) = g.as_mut().and_then(|m| m.get_mut(&h)) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return None;
    };
    let r = f(s);
    if r.is_none() {
        teb::set_last_error(ERROR_NO_MORE_FILES);
    }
    r
}

/// Schreibt Text als UTF-16 oder ANSI (UTF-8) mit Nullzeichen, gekürzt auf cap Zeichen
unsafe fn put_text(dst: *mut u8, cap: usize, s: &str, wide: bool) {
    if wide {
        let w: Vec<u16> = s.encode_utf16().take(cap - 1).chain([0]).collect();
        // SAFETY: Feld des Programms mit cap Zeichen
        std::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, dst, w.len() * 2);
    } else {
        let mut b: Vec<u8> = s.bytes().take(cap - 1).collect();
        b.push(0);
        std::ptr::copy_nonoverlapping(b.as_ptr(), dst, b.len());
    }
}

/// PROCESSENTRY32(W): Felder nach dwSize; th32DefaultHeapID ist ULONG_PTR
unsafe fn proc_entry(out: *mut u8, h: usize, first: bool, wide: bool) -> i32 {
    if out.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let ps = wow::ptr_size();
    let name_off = 28 + 2 * ps;
    let size = name_off + if wide { 520 } else { 260 };
    if ((out as *const u32).read_unaligned() as usize) < size {
        teb::set_last_error(ERROR_BAD_LENGTH);
        return 0;
    }
    let Some(p) = with_snap(h, |s| {
        if first {
            s.pi = 0;
        }
        let p = s.procs.get(s.pi).cloned();
        s.pi += 1;
        p
    }) else {
        return 0;
    };
    // SAFETY: Struktur des Programms, Größe oben geprüft
    std::ptr::write_bytes(out.add(4), 0, size - 4);
    let w = |off: usize, v: u32| (out.add(off) as *mut u32).write_unaligned(v);
    w(4, 0);
    w(8, p.pid);
    let after_heap = 12 + if ps == 8 { 12 } else { 4 };
    // x64: th32DefaultHeapID bei 16 (ausgerichtet), danach th32ModuleID
    w(after_heap, 0);
    w(after_heap + 4, p.threads);
    w(after_heap + 8, p.ppid);
    w(after_heap + 12, 8); // NORMAL_PRIORITY_CLASS-Basispriorität
    w(after_heap + 16, 0);
    put_text(out.add(name_off), 260, &p.exe, wide);
    1
}

unsafe extern "win64" fn Process32FirstW(h: usize, out: *mut u8) -> i32 {
    proc_entry(out, h, true, true)
}
unsafe extern "win64" fn Process32NextW(h: usize, out: *mut u8) -> i32 {
    proc_entry(out, h, false, true)
}
unsafe extern "win64" fn Process32First(h: usize, out: *mut u8) -> i32 {
    proc_entry(out, h, true, false)
}
unsafe extern "win64" fn Process32Next(h: usize, out: *mut u8) -> i32 {
    proc_entry(out, h, false, false)
}

/// MODULEENTRY32(W): modBaseAddr und hModule sind zeigergroß
unsafe fn module_entry(out: *mut u8, h: usize, first: bool, wide: bool) -> i32 {
    if out.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let ps = wow::ptr_size();
    let base_off = if ps == 8 { 24 } else { 20 };
    let size_off = base_off + ps;
    let hmod_off = if ps == 8 { 40 } else { 28 };
    let name_off = hmod_off + ps;
    let cw = if wide { 2 } else { 1 };
    let path_off = name_off + 256 * cw;
    let size = path_off + 260 * cw;
    if ((out as *const u32).read_unaligned() as usize) < size {
        teb::set_last_error(ERROR_BAD_LENGTH);
        return 0;
    }
    let Some(m) = with_snap(h, |s| {
        if first {
            s.mi = 0;
        }
        let m = s.mods.get(s.mi).cloned();
        s.mi += 1;
        m
    }) else {
        return 0;
    };
    // SAFETY: Struktur des Programms, Größe oben geprüft
    std::ptr::write_bytes(out.add(4), 0, size - 4);
    (out.add(4) as *mut u32).write_unaligned(1); // th32ModuleID: laut Doku ohne Bedeutung
    (out.add(8) as *mut u32).write_unaligned(std::process::id());
    (out.add(12) as *mut u32).write_unaligned(0xFFFF);
    (out.add(16) as *mut u32).write_unaligned(0xFFFF);
    wow::put_ptr(out.add(base_off), m.base);
    (out.add(size_off) as *mut u32).write_unaligned(m.size);
    wow::put_ptr(out.add(hmod_off), m.base);
    put_text(out.add(name_off), 256, &m.name, wide);
    put_text(out.add(path_off), 260, &m.path, wide);
    1
}

unsafe extern "win64" fn Module32FirstW(h: usize, out: *mut u8) -> i32 {
    module_entry(out, h, true, true)
}
unsafe extern "win64" fn Module32NextW(h: usize, out: *mut u8) -> i32 {
    module_entry(out, h, false, true)
}
unsafe extern "win64" fn Module32First(h: usize, out: *mut u8) -> i32 {
    module_entry(out, h, true, false)
}
unsafe extern "win64" fn Module32Next(h: usize, out: *mut u8) -> i32 {
    module_entry(out, h, false, false)
}

/// THREADENTRY32: 7 DWORD-Felder, in beiden Architekturen 28 Bytes
unsafe fn thread_entry(out: *mut u8, h: usize, first: bool) -> i32 {
    if out.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    if ((out as *const u32).read_unaligned() as usize) < 28 {
        teb::set_last_error(ERROR_BAD_LENGTH);
        return 0;
    }
    let Some((tid, pid)) = with_snap(h, |s| {
        if first {
            s.ti = 0;
        }
        let t = s.threads.get(s.ti).copied();
        s.ti += 1;
        t
    }) else {
        return 0;
    };
    // SAFETY: Struktur des Programms, Größe oben geprüft
    let w = |off: usize, v: u32| (out.add(off) as *mut u32).write_unaligned(v);
    w(4, 0);
    w(8, tid);
    w(12, pid);
    w(16, 8);
    w(20, 0);
    w(24, 0);
    1
}

unsafe extern "win64" fn Thread32First(h: usize, out: *mut u8) -> i32 {
    thread_entry(out, h, true)
}
unsafe extern "win64" fn Thread32Next(h: usize, out: *mut u8) -> i32 {
    thread_entry(out, h, false)
}

// ---- psapi (auch als K32* in kernel32) ------------------------------------------------------

fn pid_of(h: usize) -> Option<u32> {
    if h == usize::MAX || h as u32 == u32::MAX {
        return Some(std::process::id());
    }
    super::sync::process_state(h).map(|s| s.0)
}

/// Windows-Pfad der EXE eines (fremden) Prozesses
fn exe_path(pid: u32) -> Option<String> {
    let cmd = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let args: Vec<String> = cmd.split(|&b| b == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).into_owned()).collect();
    if args.first().is_some_and(|a| a.rsplit('/').next() == Some("nocta-run")) {
        if let Some(e) = args.iter().skip(1).find(|a| !a.starts_with("--")) {
            return Some(if e.starts_with('/') { super::paths::to_windows(std::path::Path::new(e)) } else { e.clone() });
        }
    }
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    Some(super::paths::to_windows(&exe))
}

fn module_file(process: usize, module: usize) -> Option<String> {
    let Some(pid) = pid_of(process) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return None;
    };
    if pid == std::process::id() {
        let m = super::fs::module_path(module);
        if m.is_none() {
            teb::set_last_error(ERROR_INVALID_HANDLE);
        }
        return m;
    }
    if module != 0 {
        // Module fremder Prozesse kennen wir nicht
        teb::set_last_error(ERROR_ACCESS_DENIED);
        return None;
    }
    let r = exe_path(pid);
    if r.is_none() {
        teb::set_last_error(ERROR_ACCESS_DENIED);
    }
    r
}

/// Kopiert mit Kürzung; Rückgabe = geschriebene Zeichen ohne Nullzeichen (0 bei Fehler)
unsafe fn copy_out(s: &str, buf: *mut u8, size: u32, wide: bool) -> u32 {
    if buf.is_null() || size == 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    put_text(buf, size as usize, s, wide);
    if wide {
        (s.encode_utf16().count()).min(size as usize - 1) as u32
    } else {
        s.len().min(size as usize - 1) as u32
    }
}

unsafe extern "win64" fn K32GetModuleFileNameExW(p: usize, m: usize, buf: *mut u16, size: u32) -> u32 {
    module_file(p, m).map_or(0, |s| copy_out(&s, buf as *mut u8, size, true))
}
unsafe extern "win64" fn K32GetModuleFileNameExA(p: usize, m: usize, buf: *mut u8, size: u32) -> u32 {
    module_file(p, m).map_or(0, |s| copy_out(&s, buf, size, false))
}
unsafe extern "win64" fn K32GetModuleBaseNameW(p: usize, m: usize, buf: *mut u16, size: u32) -> u32 {
    module_file(p, m).map_or(0, |s| copy_out(s.rsplit('\\').next().unwrap_or(&s), buf as *mut u8, size, true))
}
unsafe extern "win64" fn K32GetModuleBaseNameA(p: usize, m: usize, buf: *mut u8, size: u32) -> u32 {
    module_file(p, m).map_or(0, |s| copy_out(s.rsplit('\\').next().unwrap_or(&s), buf, size, false))
}

/// Gerätepfad der EXE („\Device\HarddiskVolumeN\…“), dieselbe Zählung wie QueryDosDevice
fn image_device_path(p: usize) -> Option<String> {
    let s = module_file(p, 0)?;
    let drive = s.bytes().next().filter(u8::is_ascii_alphabetic)?.to_ascii_uppercase();
    Some(format!("\\Device\\HarddiskVolume{}{}", drive - b'A' + 1, &s[2..]))
}
unsafe extern "win64" fn K32GetProcessImageFileNameW(p: usize, buf: *mut u16, size: u32) -> u32 {
    image_device_path(p).map_or(0, |s| copy_out(&s, buf as *mut u8, size, true))
}
unsafe extern "win64" fn K32GetProcessImageFileNameA(p: usize, buf: *mut u8, size: u32) -> u32 {
    image_device_path(p).map_or(0, |s| copy_out(&s, buf, size, false))
}

unsafe extern "win64" fn K32EnumProcesses(out: *mut u32, cb: u32, needed: *mut u32) -> i32 {
    if out.is_null() || needed.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let p = pids();
    let n = p.len().min(cb as usize / 4);
    // SAFETY: Feld des Programms mit cb Bytes
    std::ptr::copy_nonoverlapping(p.as_ptr(), out, n);
    needed.write_unaligned((n * 4) as u32);
    1
}

/// EnumProcessModules: nur der eigene Prozess; erstes Modul = EXE
unsafe extern "win64" fn K32EnumProcessModules(p: usize, out: *mut u8, cb: u32, needed: *mut u32) -> i32 {
    if needed.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    if pid_of(p) != Some(std::process::id()) {
        teb::set_last_error(ERROR_ACCESS_DENIED);
        return 0;
    }
    let ps = wow::ptr_size();
    let main = *super::kernel32::MAIN_IMAGE.lock().unwrap();
    let mut mods: Vec<usize> = vec![main];
    mods.extend(crate::modules::snapshot().into_iter().map(|m| m.base).filter(|&b| b != main));
    needed.write_unaligned((mods.len() * ps) as u32);
    if !out.is_null() {
        for (i, m) in mods.iter().take(cb as usize / ps).enumerate() {
            wow::put_ptr(out.add(i * ps), *m);
        }
    }
    1
}

unsafe extern "win64" fn K32EnumProcessModulesEx(p: usize, out: *mut u8, cb: u32, needed: *mut u32, _filter: u32) -> i32 {
    K32EnumProcessModules(p, out, cb, needed)
}

/// (SizeOfImage, Einsprungadresse) des Hauptprogramms aus seinem PE-Kopf
fn main_image_info(base: usize) -> Option<(usize, usize)> {
    if base == 0 {
        return None;
    }
    // SAFETY: Hauptimage ist geladen; e_lfanew bei 0x3C, OptionalHeader ab +24
    unsafe {
        let opt = base + (base as *const u8).add(0x3C).cast::<u32>().read_unaligned() as usize + 24;
        let entry_rva = (opt as *const u8).add(16).cast::<u32>().read_unaligned() as usize;
        let size = (opt as *const u8).add(56).cast::<u32>().read_unaligned() as usize;
        Some((size, if entry_rva != 0 { base + entry_rva } else { 0 }))
    }
}

/// MODULEINFO { LPVOID lpBaseOfDll; DWORD SizeOfImage; LPVOID EntryPoint; }
unsafe extern "win64" fn K32GetModuleInformation(p: usize, m: usize, out: *mut u8, cb: u32) -> i32 {
    let ps = wow::ptr_size();
    if out.is_null() || (cb as usize) < 3 * ps {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    if pid_of(p) != Some(std::process::id()) {
        teb::set_last_error(ERROR_ACCESS_DENIED);
        return 0;
    }
    let main = *super::kernel32::MAIN_IMAGE.lock().unwrap();
    let base = if m == 0 { main } else { m };
    let (size, entry) = match crate::modules::by_base(base) {
        Some(md) => (md.size, md.entry),
        None if base == main => match main_image_info(main) {
            Some(x) => x,
            None => {
                teb::set_last_error(ERROR_INVALID_HANDLE);
                return 0;
            }
        },
        None => {
            teb::set_last_error(ERROR_INVALID_HANDLE);
            return 0;
        }
    };
    wow::put_ptr(out, base);
    (out.add(ps) as *mut u32).write_unaligned(size as u32);
    wow::put_ptr(out.add(2 * ps), entry);
    1
}

/// Wert aus /proc/<pid>/status in Bytes (Zeilen wie „VmRSS:  1234 kB“)
fn status_kb(pid: u32, key: &str) -> usize {
    std::fs::read_to_string(format!("/proc/{pid}/status"))
        .ok()
        .and_then(|s| {
            s.lines().find(|l| l.starts_with(key)).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<usize>().ok())
        })
        .unwrap_or(0)
        * 1024
}

/// PROCESS_MEMORY_COUNTERS: cb, PageFaultCount, dann 8 SIZE_T-Felder (Ex: + PrivateUsage).
/// Arbeitsmenge = VmRSS, Spitze = VmHWM, Auslagerungsdatei/privat = VmData+VmStk (Näherung).
unsafe extern "win64" fn K32GetProcessMemoryInfo(p: usize, out: *mut u8, cb: u32) -> i32 {
    let ps = wow::ptr_size();
    let need = 8 + 8 * ps;
    if out.is_null() || (cb as usize) < need {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let Some(pid) = pid_of(p) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return 0;
    };
    let faults = std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|s| s.rfind(')').and_then(|i| s[i + 2..].split(' ').nth(7).and_then(|v| v.parse::<u64>().ok())))
        .unwrap_or(0);
    let rss = status_kb(pid, "VmRSS:");
    let hwm = status_kb(pid, "VmHWM:");
    let private = status_kb(pid, "VmData:") + status_kb(pid, "VmStk:");
    let vals = [hwm, rss, 0, 0, 0, 0, private, private];
    (out.add(4) as *mut u32).write_unaligned(faults as u32);
    for (i, v) in vals.iter().enumerate() {
        wow::put_ptr(out.add(8 + i * ps), *v);
    }
    if cb as usize >= need + ps {
        wow::put_ptr(out.add(need), private);
    }
    1
}

/// EmptyWorkingSet: nur ein Hinweis an die Speicherverwaltung; ohne Wirkung erfolgreich
extern "win64" fn K32EmptyWorkingSet(_p: usize) -> i32 {
    1
}

/// Vorgabe von Windows für die Grenzen des Arbeitsspeichers: 50 und 345 Seiten
const WORKING_SET: (usize, usize) = (50 * 4096, 345 * 4096);

/// Gibt es „Als Administrator“ (UAC)? In Nocta ja (D-064). Nicht dokumentiert, aber fester Teil von
/// kernel32: Das UAC-Zusatzmodul von NSIS holt die Funktion über GetProcAddress und ruft sie ungeprüft.
unsafe extern "win64" fn CheckElevationEnabled(out: *mut i32) -> u32 {
    if out.is_null() {
        return 87; // ERROR_INVALID_PARAMETER
    }
    out.write_unaligned(1);
    0
}
/// Linux kennt solche Grenzen nicht: gemeldet werden die Vorgaben von Windows, als weiche Grenzen
/// (QUOTA_LIMITS_HARDWS_MIN_DISABLE | QUOTA_LIMITS_HARDWS_MAX_DISABLE).
unsafe extern "win64" fn GetProcessWorkingSetSizeEx(_p: usize, min: *mut u8, max: *mut u8, flags: *mut u32) -> i32 {
    if min.is_null() || max.is_null() {
        teb::set_last_error(87);
        return 0;
    }
    wow::put_ptr(min, WORKING_SET.0);
    wow::put_ptr(max, WORKING_SET.1);
    if !flags.is_null() {
        flags.write_unaligned(0x2 | 0x8);
    }
    1
}
unsafe extern "win64" fn GetProcessWorkingSetSize(p: usize, min: *mut u8, max: *mut u8) -> i32 {
    GetProcessWorkingSetSizeEx(p, min, max, std::ptr::null_mut())
}
/// Nur ein Hinweis an die Speicherverwaltung, wie EmptyWorkingSet. Harte Grenzen gibt es nicht,
/// deshalb werden sie abgelehnt.
extern "win64" fn SetProcessWorkingSetSizeEx(_p: usize, min: usize, max: usize, flags: u32) -> i32 {
    if flags & (0x1 | 0x4) != 0 || min > max {
        teb::set_last_error(87);
        return 0;
    }
    1
}
extern "win64" fn SetProcessWorkingSetSize(p: usize, min: usize, max: usize) -> i32 {
    SetProcessWorkingSetSizeEx(p, min, max, 0)
}

/// GetMappedFileName liefert unter Windows Gerätepfade (\Device\HarddiskVolumeN\…), die es
/// hier nicht gibt; ehrlich als nicht unterstützt melden (KI-PE-040)
extern "win64" fn K32GetMappedFileNameW(_p: usize, _addr: usize, _buf: *mut u16, _size: u32) -> u32 {
    teb::set_last_error(ERROR_NOT_SUPPORTED);
    0
}
extern "win64" fn K32GetMappedFileNameA(_p: usize, _addr: usize, _buf: *mut u8, _size: u32) -> u32 {
    teb::set_last_error(ERROR_NOT_SUPPORTED);
    0
}

/// Gerätetreiber gibt es für Windows-Programme nicht
extern "win64" fn K32EnumDeviceDrivers(_out: *mut usize, _cb: u32, _needed: *mut u32) -> i32 {
    teb::set_last_error(ERROR_NOT_SUPPORTED);
    0
}

/// psapi.dll: dieselben Funktionen ohne „K32“ (Paare auch für die 32-Bit-Signaturen in build.rs)
/// PERFORMANCE_INFORMATION: Speicherzahlen in Seiten, dann Anzahl Handles, Prozesse, Threads
unsafe extern "win64" fn K32GetPerformanceInfo(out: *mut u8, cb: u32) -> i32 {
    let ps = wow::ptr_size();
    let size = 11 * ps + 12;
    let size = size.next_multiple_of(ps);
    if out.is_null() || (cb as usize) < size {
        teb::set_last_error(24); // ERROR_BAD_LENGTH
        return 0;
    }
    let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    // Angaben in KiB → Seiten zu 4 KiB
    let pages = |name: &str| {
        let line = info.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(':'));
        line.and_then(|v| v.trim().trim_end_matches("kB").trim().parse::<usize>().ok()).unwrap_or(0) / 4
    };
    let commit = pages("Committed_AS");
    let kernel = [pages("Slab"), pages("SReclaimable"), pages("SUnreclaim")];
    let values = [
        commit,
        pages("CommitLimit"),
        commit, // Höchststand führt Linux nicht; der jetzige Stand ist die untere Schranke
        pages("MemTotal"),
        pages("MemAvailable"),
        pages("Cached") + pages("Buffers"),
        kernel[0],
        kernel[1],
        kernel[2],
        4096,
    ];
    std::ptr::write_bytes(out, 0, size);
    (out as *mut u32).write_unaligned(size as u32);
    for (i, v) in values.iter().enumerate() {
        wow::put_ptr(out.add((i + 1) * ps), *v);
    }
    // „laufend/gesamt“ im vierten Feld zählt alle Threads
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    let threads = load.split_whitespace().nth(3).and_then(|t| t.split('/').nth(1)?.parse::<u32>().ok()).unwrap_or(0);
    let is_pid = |e: &std::fs::DirEntry| e.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit());
    let processes = std::fs::read_dir("/proc").map_or(0, |d| d.flatten().filter(is_pid).count() as u32);
    let files = std::fs::read_to_string("/proc/sys/fs/file-nr").unwrap_or_default();
    let handles = files.split_whitespace().next().and_then(|n| n.parse::<u32>().ok()).unwrap_or(0);
    (out.add(11 * ps) as *mut [u32; 3]).write_unaligned([handles, processes, threads]);
    1
}

const PSAPI_ALIASES: &[(&str, &str)] = &[
    ("GetModuleFileNameExW", "K32GetModuleFileNameExW"),
    ("GetModuleFileNameExA", "K32GetModuleFileNameExA"),
    ("GetModuleBaseNameW", "K32GetModuleBaseNameW"),
    ("GetModuleBaseNameA", "K32GetModuleBaseNameA"),
    ("GetProcessImageFileNameW", "K32GetProcessImageFileNameW"),
    ("GetProcessImageFileNameA", "K32GetProcessImageFileNameA"),
    ("EnumProcesses", "K32EnumProcesses"),
    ("EnumProcessModules", "K32EnumProcessModules"),
    ("EnumProcessModulesEx", "K32EnumProcessModulesEx"),
    ("GetModuleInformation", "K32GetModuleInformation"),
    ("GetProcessMemoryInfo", "K32GetProcessMemoryInfo"),
    ("GetPerformanceInfo", "K32GetPerformanceInfo"),
    ("EmptyWorkingSet", "K32EmptyWorkingSet"),
    ("GetMappedFileNameW", "K32GetMappedFileNameW"),
    ("GetMappedFileNameA", "K32GetMappedFileNameA"),
    ("EnumDeviceDrivers", "K32EnumDeviceDrivers"),
];

pub fn psapi_exports() -> super::ExportTable {
    let k = exports();
    PSAPI_ALIASES.iter().filter_map(|(a, o)| k.iter().find(|(n, _)| n == o).map(|(_, f)| (*a, *f))).collect()
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        CreateToolhelp32Snapshot,
        Process32FirstW,
        Process32NextW,
        Process32First,
        Process32Next,
        Module32FirstW,
        Module32NextW,
        Module32First,
        Module32Next,
        Thread32First,
        Thread32Next,
        K32GetModuleFileNameExW,
        K32GetModuleFileNameExA,
        K32GetModuleBaseNameW,
        K32GetModuleBaseNameA,
        K32GetProcessImageFileNameW,
        K32GetProcessImageFileNameA,
        K32EnumProcesses,
        K32EnumProcessModules,
        K32EnumProcessModulesEx,
        K32GetModuleInformation,
        K32GetProcessMemoryInfo,
        K32GetPerformanceInfo,
        K32EmptyWorkingSet,
        GetProcessWorkingSetSize,
        GetProcessWorkingSetSizeEx,
        SetProcessWorkingSetSize,
        SetProcessWorkingSetSizeEx,
        CheckElevationEnabled,
        K32GetMappedFileNameW,
        K32GetMappedFileNameA,
        K32EnumDeviceDrivers,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eigener_prozess_in_der_liste() {
        let me = std::process::id();
        let p = proc_info(me).expect("eigener Prozess lesbar");
        assert_eq!(p.pid, me);
        assert!(p.threads >= 1);
        assert!(!p.exe.is_empty());
    }
}
