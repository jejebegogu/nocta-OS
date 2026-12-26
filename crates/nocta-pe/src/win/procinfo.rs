#![allow(non_snake_case)]
//! kernel32.dll: Angaben und Wünsche zu Prozessen, Threads, Speicher und Strom, wie sie Chromium
//! und Node.js abfragen.
//!
//! Quellen: Microsoft-Dokumentation der einzelnen Funktionen, SYSTEM_POWER_STATUS,
//! PROCESS_MITIGATION_POLICY.
//!
//! Wünsche, die Nocta nicht erfüllt (Stromsparen je Thread, Schutzrichtlinien, Bildschirm wach
//! halten), schlagen mit ERROR_NOT_SUPPORTED fehl; so weiß das Programm Bescheid (KI-PE-057).

use super::kernel32::{VirtualAlloc, VirtualFree, VirtualProtect};
use super::{fs, handles, heap, nls, process, sync};
use crate::{mem, teb, wow};

type Bool = i32;
const TRUE: Bool = 1;
const FALSE: Bool = 0;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;

fn fail(e: u32) -> Bool {
    teb::set_last_error(e);
    FALSE
}
/// GetCurrentProcess() oder ein echtes Handle auf diesen Prozess
fn own(process: usize) -> bool {
    process == usize::MAX || process as u32 == u32::MAX || process::GetProcessId(process) == std::process::id()
}

// ---- Fremder und eigener Adressraum ------------------------------------------------------------

unsafe extern "win64" fn VirtualAllocEx(process: usize, addr: usize, size: usize, kind: u32, protect: u32) -> usize {
    if !own(process) {
        return fail(ERROR_NOT_SUPPORTED) as usize;
    }
    VirtualAlloc(addr, size, kind, protect)
}
unsafe extern "win64" fn VirtualFreeEx(process: usize, addr: usize, size: usize, kind: u32) -> Bool {
    if !own(process) {
        return fail(ERROR_NOT_SUPPORTED);
    }
    VirtualFree(addr, size, kind)
}
unsafe extern "win64" fn VirtualProtectEx(process: usize, addr: usize, size: usize, protect: u32, old: *mut u32) -> Bool {
    if !own(process) {
        return fail(ERROR_NOT_SUPPORTED);
    }
    VirtualProtect(addr, size, protect, old)
}
/// Threads in fremden Prozessen starten geht nicht
extern "win64" fn CreateRemoteThread(
    _process: usize,
    _sa: usize,
    _stack: usize,
    _start: usize,
    _param: usize,
    _flags: u32,
    _id: usize,
) -> usize {
    fail(ERROR_NOT_SUPPORTED) as usize
}
extern "win64" fn CreateRemoteThreadEx(
    _process: usize,
    _sa: usize,
    _stack: usize,
    _start: usize,
    _param: usize,
    _flags: u32,
    _attr: usize,
    _id: usize,
) -> usize {
    fail(ERROR_NOT_SUPPORTED) as usize
}

/// Der Inhalt darf verloren gehen; der Bereich bleibt belegt. Liefert einen Fehlercode, 0 = gut.
extern "win64" fn DiscardVirtualMemory(addr: usize, size: usize) -> u32 {
    if addr % mem::PAGE_SIZE != 0 || size == 0 || size % mem::PAGE_SIZE != 0 {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: Das Programm gibt den Inhalt dieser Seiten ausdrücklich auf
    let r = unsafe { libc::madvise(addr as *mut libc::c_void, size, libc::MADV_DONTNEED) };
    if r == 0 {
        0
    } else {
        ERROR_INVALID_PARAMETER
    }
}
/// WIN32_MEMORY_RANGE_ENTRY { Adresse, Länge }
unsafe extern "win64" fn PrefetchVirtualMemory(process: usize, n: usize, ranges: *const u8, _flags: u32) -> Bool {
    if !own(process) || ranges.is_null() || n == 0 {
        return fail(ERROR_INVALID_PARAMETER);
    }
    let ps = wow::ptr_size();
    for i in 0..n {
        let addr = wow::get_ptr(ranges.add(2 * i * ps));
        let len = wow::get_ptr(ranges.add((2 * i + 1) * ps));
        let start = mem::align_down(addr, mem::PAGE_SIZE);
        // Reiner Hinweis an den Kernel; ein Fehlschlag kostet nur Zeit
        libc::madvise(start as *mut libc::c_void, addr + len - start, libc::MADV_WILLNEED);
    }
    TRUE
}

// ---- Prozesse und Threads ----------------------------------------------------------------------

unsafe extern "win64" fn CheckRemoteDebuggerPresent(_process: usize, out: *mut Bool) -> Bool {
    if out.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    out.write_unaligned(FALSE);
    TRUE
}
unsafe extern "win64" fn GetProcessHandleCount(process: usize, out: *mut u32) -> Bool {
    if out.is_null() || !own(process) {
        return fail(ERROR_INVALID_HANDLE);
    }
    out.write_unaligned(handles::count() as u32);
    TRUE
}
extern "win64" fn GetMaximumProcessorGroupCount() -> u16 {
    1
}
extern "win64" fn GetMaximumProcessorCount(group: u16) -> u32 {
    if group != 0 && group != 0xFFFF {
        return fail(ERROR_INVALID_PARAMETER) as u32;
    }
    // SAFETY: einfache Abfrage
    unsafe { libc::sysconf(libc::_SC_NPROCESSORS_CONF).clamp(1, 64) as u32 }
}
extern "win64" fn GetProcessInformation(_process: usize, _class: u32, _info: usize, _size: u32) -> Bool {
    fail(ERROR_NOT_SUPPORTED)
}
extern "win64" fn SetProcessInformation(_process: usize, _class: u32, _info: usize, _size: u32) -> Bool {
    fail(ERROR_NOT_SUPPORTED)
}
extern "win64" fn GetThreadInformation(_thread: usize, _class: u32, _info: usize, _size: u32) -> Bool {
    fail(ERROR_NOT_SUPPORTED)
}
extern "win64" fn SetThreadInformation(_thread: usize, _class: u32, _info: usize, _size: u32) -> Bool {
    fail(ERROR_NOT_SUPPORTED)
}
/// Klasse 0 (DEP): dauerhaft an, Seiten ohne Ausführrecht führen nie aus. Die anderen Richtlinien
/// sind alle aus, also 0.
unsafe extern "win64" fn GetProcessMitigationPolicy(process: usize, class: u32, out: *mut u8, size: usize) -> Bool {
    if !own(process) || out.is_null() || size == 0 || size > 64 {
        return fail(ERROR_INVALID_PARAMETER);
    }
    std::ptr::write_bytes(out, 0, size);
    if class == 0 && size == 8 {
        *out = 1; // Enable
        *out.add(4) = 1; // Permanent
    }
    TRUE
}
extern "win64" fn SetProcessMitigationPolicy(_class: u32, _info: usize, _size: usize) -> Bool {
    fail(ERROR_NOT_SUPPORTED)
}
/// Vorübergehend mehr Vorrang nach dem Aufwachen regelt Linux selbst: TRUE heißt abgeschaltet
unsafe extern "win64" fn GetThreadPriorityBoost(_thread: usize, off: *mut Bool) -> Bool {
    if off.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    off.write_unaligned(TRUE);
    TRUE
}
extern "win64" fn SetThreadPriorityBoost(_thread: usize, off: Bool) -> Bool {
    if off != 0 {
        TRUE
    } else {
        fail(ERROR_NOT_SUPPORTED)
    }
}
/// Dasselbe für alle Threads eines Prozesses
unsafe extern "win64" fn GetProcessPriorityBoost(process: usize, off: *mut Bool) -> Bool {
    GetThreadPriorityBoost(process, off)
}
extern "win64" fn SetProcessPriorityBoost(process: usize, off: Bool) -> Bool {
    SetThreadPriorityBoost(process, off)
}
/// Reihenfolge beim Herunterfahren kennt Nocta nicht
extern "win64" fn SetProcessShutdownParameters(_level: u32, _flags: u32) -> Bool {
    fail(ERROR_NOT_SUPPORTED)
}
/// Rechenzeit in Nanosekunden, wie bei QueryThreadCycleTime
unsafe extern "win64" fn QueryProcessCycleTime(process: usize, out: *mut u64) -> Bool {
    if out.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    let pid = if own(process) { std::process::id() } else { super::sync::process_state(process).map_or(0, |s| s.0) };
    if pid == 0 {
        return fail(ERROR_INVALID_HANDLE);
    }
    let mut clock: libc::clockid_t = 0;
    let mut t: libc::timespec = std::mem::zeroed();
    let ns = if libc::clock_getcpuclockid(pid as i32, &mut clock) == 0 && libc::clock_gettime(clock, &mut t) == 0 {
        t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
    } else {
        super::fsextra::kept_cpu_time(pid) * 100 // schon beendet
    };
    out.write_unaligned(ns);
    TRUE
}
/// Eigene Absturzhelfer im Fehlerdienst von Windows: den Dienst gibt es nicht (E_NOTIMPL)
extern "win64" fn WerRegisterRuntimeExceptionModule(_dll: usize, _context: usize) -> u32 {
    0x8000_4001
}
extern "win64" fn WerUnregisterRuntimeExceptionModule(_dll: usize, _context: usize) -> u32 {
    0x8000_4001
}
/// Dateien für Fehlerberichte: ohne Fehlerdienst nimmt sie niemand entgegen (E_NOTIMPL)
extern "win64" fn WerRegisterFile(_file: usize, _kind: u32, _flags: u32) -> u32 {
    0x8000_4001
}
extern "win64" fn WerUnregisterFile(_file: usize) -> u32 {
    0x8000_4001
}
extern "win64" fn WerRegisterMemoryBlock(_address: usize, _size: u32) -> u32 {
    0x8000_4001
}
extern "win64" fn WerUnregisterMemoryBlock(_address: usize) -> u32 {
    0x8000_4001
}

// ---- Heap --------------------------------------------------------------------------------------

/// Anzahl aller Heaps; hier teilen sich alle den einen Heap des Prozesses
unsafe extern "win64" fn GetProcessHeaps(n: u32, out: *mut u8) -> u32 {
    if n > 0 && !out.is_null() {
        wow::put_ptr(out, super::kernel32::PROCESS_HEAP);
    }
    1
}
/// Anhalten lässt sich der gemeinsame Heap nicht, Durchlaufen auch nicht
extern "win64" fn HeapLock(_heap: usize) -> Bool {
    fail(ERROR_NOT_SUPPORTED)
}
extern "win64" fn HeapUnlock(_heap: usize) -> Bool {
    fail(ERROR_NOT_SUPPORTED)
}
extern "win64" fn HeapWalk(_heap: usize, _entry: usize) -> Bool {
    fail(ERROR_NOT_SUPPORTED)
}

// ---- Strom -------------------------------------------------------------------------------------

/// (Netzteil angeschlossen, Akkus: Ladung in Prozent und ob sie laden)
fn supplies(dir: &std::path::Path) -> (Option<bool>, Vec<(u32, bool)>) {
    let mut mains = None;
    let mut batteries = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let get = |f: &str| std::fs::read_to_string(e.path().join(f)).map(|s| s.trim().to_string()).unwrap_or_default();
        match get("type").as_str() {
            "Mains" => mains = Some(mains.unwrap_or(false) || get("online") == "1"),
            // „Device“ sind Akkus von Maus oder Kopfhörer
            "Battery" if get("scope") != "Device" => {
                if let Ok(p) = get("capacity").parse::<u32>() {
                    batteries.push((p.min(100), get("status") == "Charging"));
                }
            }
            _ => {}
        }
    }
    (mains, batteries)
}
/// SYSTEM_POWER_STATUS: Netz, Akkuzustand, Prozent, Sparmodus, Restzeit, volle Laufzeit (-1: unbekannt)
fn power_status(mains: Option<bool>, batteries: &[(u32, bool)]) -> [u8; 12] {
    let mut s = [0xFFu8; 12];
    s[3] = 0;
    s[0] = mains.unwrap_or(batteries.is_empty()) as u8;
    if batteries.is_empty() {
        s[1] = 128; // kein Akku
        return s;
    }
    let percent = batteries.iter().map(|b| b.0).sum::<u32>() / batteries.len() as u32;
    let level = match percent {
        0..=4 => 4,
        5..=32 => 2,
        33..=66 => 0,
        _ => 1,
    };
    s[1] = level | if batteries.iter().any(|b| b.1) { 8 } else { 0 };
    s[2] = percent as u8;
    s
}
unsafe extern "win64" fn GetSystemPowerStatus(out: *mut [u8; 12]) -> Bool {
    if out.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    let (mains, batteries) = supplies(std::path::Path::new("/sys/class/power_supply"));
    out.write_unaligned(power_status(mains, &batteries));
    TRUE
}
extern "win64" fn PowerCreateRequest(_context: usize) -> usize {
    teb::set_last_error(ERROR_NOT_SUPPORTED);
    handles::INVALID_HANDLE_VALUE
}
extern "win64" fn PowerSetRequest(_h: usize, _kind: u32) -> Bool {
    fail(ERROR_INVALID_HANDLE)
}
extern "win64" fn PowerClearRequest(_h: usize, _kind: u32) -> Bool {
    fail(ERROR_INVALID_HANDLE)
}

const STATUS_NOT_IMPLEMENTED: u32 = 0xC000_0002;
const STATUS_BUFFER_TOO_SMALL: u32 = 0xC000_0023;

/// powrprof.dll, nur ProcessorInformation (11): je Prozessor sechs Zahlen, Takte in MHz
unsafe extern "win64" fn CallNtPowerInformation(level: u32, _input: usize, _in_len: u32, out: *mut u32, len: u32) -> u32 {
    if level != 11 {
        return STATUS_NOT_IMPLEMENTED;
    }
    let n = GetMaximumProcessorCount(0);
    if out.is_null() || len < 24 * n {
        return STATUS_BUFFER_TOO_SMALL;
    }
    let info = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let mhz: Vec<u32> = info
        .lines()
        .filter(|l| l.starts_with("cpu MHz"))
        .filter_map(|l| l.rsplit(':').next()?.trim().parse::<f64>().ok())
        .map(|f| f as u32)
        .collect();
    for i in 0..n {
        let now = mhz.get(i as usize).or(mhz.first()).copied().unwrap_or(0);
        let path = format!("/sys/devices/system/cpu/cpu{i}/cpufreq/cpuinfo_max_freq");
        let max = std::fs::read_to_string(path).ok().and_then(|s| s.trim().parse::<u32>().ok()).map_or(now, |khz| khz / 1000);
        for (k, v) in [i, max, now, max, 0, 0].into_iter().enumerate() {
            out.add(6 * i as usize + k).write_unaligned(v);
        }
    }
    0
}
/// 1: Schreibtischrechner, 2: Gerät mit Akku
extern "win64" fn PowerDeterminePlatformRoleEx(_version: u32) -> u32 {
    1 + !supplies(std::path::Path::new("/sys/class/power_supply")).1.is_empty() as u32
}
extern "win64" fn PowerDeterminePlatformRole() -> u32 {
    PowerDeterminePlatformRoleEx(1)
}

// ---- Namen von Threads, Zeit, Handles ------------------------------------------------------------

/// Beschreibungen je Linux-Thread; der Kernel selbst behält nur 15 Byte
static NAMES: std::sync::Mutex<std::collections::BTreeMap<u32, String>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

unsafe extern "win64" fn SetThreadDescription(thread: usize, name: *const u16) -> i32 {
    let (Some(tid), Some(name)) = (sync::thread_tid(thread), fs::str_w(name)) else {
        return 0x8007_0006_u32 as i32; // HRESULT zu ERROR_INVALID_HANDLE
    };
    if tid != 0 {
        // Auch für top und gdb sichtbar machen
        let _ = std::fs::write(format!("/proc/self/task/{tid}/comm"), &name);
        NAMES.lock().unwrap().insert(tid, name);
    }
    0
}
/// Das Programm gibt den Text mit LocalFree frei
unsafe extern "win64" fn GetThreadDescription(thread: usize, out: *mut u8) -> i32 {
    let Some(tid) = sync::thread_tid(thread).filter(|_| !out.is_null()) else {
        return 0x8007_0006_u32 as i32;
    };
    let name = NAMES.lock().unwrap().get(&tid).cloned().unwrap_or_default();
    let w: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let p = heap::malloc(2 * w.len());
    std::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, p, 2 * w.len());
    wow::put_ptr(out, p as usize);
    0
}
/// Zeit seit dem Start ohne Ruhezustand, in 100 ns
unsafe extern "win64" fn QueryUnbiasedInterruptTimePrecise(out: *mut u64) {
    let mut t: libc::timespec = std::mem::zeroed();
    libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t);
    if !out.is_null() {
        out.write_unaligned(t.tv_sec as u64 * 10_000_000 + t.tv_nsec as u64 / 100);
    }
}
unsafe extern "win64" fn QueryUnbiasedInterruptTime(out: *mut u64) -> Bool {
    QueryUnbiasedInterruptTimePrecise(out);
    !out.is_null() as Bool
}
extern "win64" fn CompareObjectHandles(a: usize, b: usize) -> Bool {
    (a == b && handles::get(a).is_some() || sync::same_object(a, b)) as Bool
}

// ---- Sprache, Paket ----------------------------------------------------------------------------

/// Nur bekannte Sprachen; der Rückruf bekommt Namen wie „de-DE“
unsafe extern "win64" fn EnumSystemLocalesEx(proc_: usize, _flags: u32, param: usize, _reserved: usize) -> Bool {
    if proc_ == 0 {
        return fail(ERROR_INVALID_PARAMETER);
    }
    for name in nls::locale_names() {
        let w: Vec<u16> = name.encode_utf16().chain([0]).collect();
        if wow::call_app(proc_, &[w.as_ptr() as usize, 0x20, param]) as u32 == 0 {
            break; // 0x20: LOCALE_SPECIFICDATA
        }
    }
    TRUE
}
/// Programme aus dem Microsoft Store gibt es hier nicht: APPMODEL_ERROR_NO_PACKAGE
extern "win64" fn GetPackageFamilyName(_process: usize, _len: usize, _name: usize) -> u32 {
    15700
}
extern "win64" fn GetCurrentPackageFullName(_len: usize, _name: usize) -> u32 {
    15700
}
extern "win64" fn GetCurrentPackageId(_len: usize, _buf: usize) -> u32 {
    15700
}
extern "win64" fn GetCurrentPackageFamilyName(_len: usize, _name: usize) -> u32 {
    15700
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        VirtualAllocEx,
        VirtualFreeEx,
        VirtualProtectEx,
        CreateRemoteThread,
        CreateRemoteThreadEx,
        DiscardVirtualMemory,
        PrefetchVirtualMemory,
        CheckRemoteDebuggerPresent,
        GetProcessHandleCount,
        GetMaximumProcessorGroupCount,
        GetMaximumProcessorCount,
        GetProcessInformation,
        SetProcessInformation,
        GetThreadInformation,
        SetThreadInformation,
        GetProcessMitigationPolicy,
        SetProcessMitigationPolicy,
        GetThreadPriorityBoost,
        SetThreadPriorityBoost,
        GetProcessPriorityBoost,
        SetProcessPriorityBoost,
        SetProcessShutdownParameters,
        QueryProcessCycleTime,
        WerRegisterRuntimeExceptionModule,
        WerUnregisterRuntimeExceptionModule,
        WerRegisterFile,
        WerUnregisterFile,
        WerRegisterMemoryBlock,
        WerUnregisterMemoryBlock,
        GetProcessHeaps,
        HeapLock,
        HeapUnlock,
        HeapWalk,
        GetSystemPowerStatus,
        PowerCreateRequest,
        PowerSetRequest,
        PowerClearRequest,
        EnumSystemLocalesEx,
        GetPackageFamilyName,
        GetCurrentPackageId,
        GetCurrentPackageFamilyName,
        GetCurrentPackageFullName,
        SetThreadDescription,
        GetThreadDescription,
        QueryUnbiasedInterruptTime,
        QueryUnbiasedInterruptTimePrecise,
        CompareObjectHandles,
    ]
}

/// powrprof.dll und api-ms-win-power-base
pub fn power_exports() -> super::ExportTable {
    vec![
        ("PowerDeterminePlatformRole", PowerDeterminePlatformRole as *const () as usize),
        ("CallNtPowerInformation", CallNtPowerInformation as *const () as usize),
        ("PowerDeterminePlatformRoleEx", PowerDeterminePlatformRoleEx as *const () as usize),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stromversorgung() {
        assert_eq!(power_status(None, &[])[..4], [1, 128, 255, 0]);
        assert_eq!(power_status(Some(false), &[(80, false)])[..4], [0, 1, 80, 0]);
        assert_eq!(power_status(Some(true), &[(20, true), (10, false)])[..4], [1, 2 | 8, 15, 0]);
    }
}
