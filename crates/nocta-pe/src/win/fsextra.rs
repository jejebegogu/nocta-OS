//! kernel32: weitere Datei-, Prozess- und Systemfunktionen (Bedarf von 7-Zip und Ähnlichem):
//! Dateikennung (GetFileInformationByHandle), harte Links, Verschieben mit Fortschritt,
//! Datenströme, Laufwerksliste, DeviceIoControl, Prozesszeiten, Speicherstatus und Affinität.
//!
//! Quellen: Microsoft-Dokumentation der jeweiligen Funktionen (learn.microsoft.com).
//! Was Linux nicht kennt (benannte NTFS-Datenströme, große Seiten), wird so gemeldet, wie
//! Windows es auf einem Dateisystem bzw. Prozessor ohne diese Fähigkeit tut.

#![allow(non_snake_case)]

use super::fs::{cpath, errno, errno_to_win, fd_of, filetime, str_a, str_w, unix};
use super::handles::INVALID_HANDLE_VALUE;
use super::kernel32::{Bool, FALSE, TRUE};
use super::paths;
use crate::teb;

const ERROR_INVALID_FUNCTION: u32 = 1;
const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_HANDLE_EOF: u32 = 38;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;

fn is_current_process(h: usize) -> bool {
    h == usize::MAX || h as u32 == u32::MAX || super::sync::process_state(h).is_some_and(|s| s.0 == std::process::id())
}

/// Linux-Thread-ID zu einem Thread-Handle (Pseudo-Handle = aufrufender Thread)
fn thread_of(h: usize) -> Option<i32> {
    if h == usize::MAX - 1 || h as u32 == u32::MAX - 1 {
        return Some(0);
    }
    super::sync::thread_tid(h).filter(|t| *t != 0).map(|t| t as i32)
}

// ---- Affinität und große Seiten --------------------------------------------------------------

fn mask_to_set(mask: usize) -> libc::cpu_set_t {
    // SAFETY: cpu_set_t ist ein Bitfeld, Nullen sind gültig
    let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    for i in 0..usize::BITS as usize {
        if mask & (1 << i) != 0 {
            // SAFETY: i < 64 liegt innerhalb des 1024-Bit-Felds
            unsafe { libc::CPU_SET(i, &mut set) };
        }
    }
    set
}
fn set_to_mask(set: &libc::cpu_set_t) -> usize {
    (0..usize::BITS as usize)
        .filter(|i| {
            // SAFETY: i < 64 liegt innerhalb des Felds
            unsafe { libc::CPU_ISSET(*i, set) }
        })
        .fold(0, |m, i| m | 1 << i)
}
fn get_affinity(tid: i32) -> Option<usize> {
    // SAFETY: Puffer passender Größe
    let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    (unsafe { libc::sched_getaffinity(tid, std::mem::size_of::<libc::cpu_set_t>(), &mut set) } == 0).then(|| set_to_mask(&set))
}
fn set_affinity(tid: i32, mask: usize) -> bool {
    let set = mask_to_set(mask);
    // SAFETY: gültiges cpu_set_t
    unsafe { libc::sched_setaffinity(tid, std::mem::size_of::<libc::cpu_set_t>(), &set) == 0 }
}

/// Liefert die bisherige Maske des Threads, 0 bei Fehler
extern "win64" fn SetThreadAffinityMask(h: usize, mask: usize) -> usize {
    let Some(tid) = thread_of(h) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return 0;
    };
    let Some(old) = get_affinity(tid) else {
        teb::set_last_error(errno_to_win(errno(), None));
        return 0;
    };
    if mask == 0 || !set_affinity(tid, mask) {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    old
}

/// Linux setzt Affinität je Thread: wir setzen sie für alle laufenden Threads des Prozesses.
/// Threads, die danach entstehen, erben sie vom erzeugenden Thread.
extern "win64" fn SetProcessAffinityMask(h: usize, mask: usize) -> Bool {
    if !is_current_process(h) {
        teb::set_last_error(ERROR_NOT_SUPPORTED);
        return FALSE;
    }
    if mask == 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let Ok(dir) = std::fs::read_dir("/proc/self/task") else {
        teb::set_last_error(ERROR_NOT_SUPPORTED);
        return FALSE;
    };
    for t in dir.flatten() {
        if let Some(tid) = t.file_name().to_str().and_then(|s| s.parse::<i32>().ok()) {
            // SAFETY: einfacher Systemaufruf
            if !set_affinity(tid, mask) && tid == unsafe { libc::gettid() } {
                teb::set_last_error(ERROR_INVALID_PARAMETER);
                return FALSE;
            }
        }
    }
    TRUE
}

// ---- Prioritätsklassen ---------------------------------------------------------------------

const IDLE_PRIORITY_CLASS: u32 = 0x40;
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x4000;
const NORMAL_PRIORITY_CLASS: u32 = 0x20;
const ABOVE_NORMAL_PRIORITY_CLASS: u32 = 0x8000;
const HIGH_PRIORITY_CLASS: u32 = 0x80;
const REALTIME_PRIORITY_CLASS: u32 = 0x100;

/// Prioritätsklasse → nice-Wert (kleiner = wichtiger)
fn class_to_nice(c: u32) -> Option<i32> {
    match c {
        IDLE_PRIORITY_CLASS => Some(19),
        BELOW_NORMAL_PRIORITY_CLASS => Some(10),
        NORMAL_PRIORITY_CLASS => Some(0),
        ABOVE_NORMAL_PRIORITY_CLASS => Some(-5),
        HIGH_PRIORITY_CLASS => Some(-10),
        REALTIME_PRIORITY_CLASS => Some(-20),
        _ => None,
    }
}

/// Linux setzt nice je Thread: alle laufenden Threads des Prozesses bekommen den Wert.
/// Höhere Priorität als normal braucht unter Linux CAP_SYS_NICE; ohne meldet die Funktion
/// ERROR_PRIVILEGE_NOT_HELD statt still nichts zu tun.
extern "win64" fn SetPriorityClass(h: usize, class: u32) -> Bool {
    if !is_current_process(h) {
        teb::set_last_error(ERROR_NOT_SUPPORTED);
        return FALSE;
    }
    // PROCESS_MODE_BACKGROUND_BEGIN/END (E/A-Priorität) wird nicht nachgebildet
    let Some(nice) = class_to_nice(class) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    };
    let Ok(dir) = std::fs::read_dir("/proc/self/task") else {
        teb::set_last_error(ERROR_NOT_SUPPORTED);
        return FALSE;
    };
    for t in dir.flatten() {
        if let Some(tid) = t.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) {
            // SAFETY: einfacher Systemaufruf
            if unsafe { libc::setpriority(libc::PRIO_PROCESS, tid, nice) } != 0 {
                let e = errno();
                teb::set_last_error(if e == libc::EACCES || e == libc::EPERM { 1314 } else { errno_to_win(e, None) });
                return FALSE;
            }
        }
    }
    TRUE
}
extern "win64" fn GetPriorityClass(h: usize) -> u32 {
    if !is_current_process(h) {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return 0;
    }
    // SAFETY: einfacher Systemaufruf; -1 ist ein gültiger nice-Wert, daher errno nicht nötig
    let n = unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) };
    match n {
        i32::MIN..=-15 => REALTIME_PRIORITY_CLASS,
        -14..=-8 => HIGH_PRIORITY_CLASS,
        -7..=-1 => ABOVE_NORMAL_PRIORITY_CLASS,
        0..=4 => NORMAL_PRIORITY_CLASS,
        5..=14 => BELOW_NORMAL_PRIORITY_CLASS,
        _ => IDLE_PRIORITY_CLASS,
    }
}

/// Große Seiten (MEM_LARGE_PAGES) unterstützt VirtualAlloc nicht; laut Doku bedeutet 0 genau das.
extern "win64" fn GetLargePageMinimum() -> usize {
    0
}

// ---- Prozesszeiten und Speicherstatus --------------------------------------------------------

fn timeval_100ns(t: libc::timeval) -> u64 {
    t.tv_sec as u64 * 10_000_000 + t.tv_usec as u64 * 10
}

/// Startzeit (Sekunden, Nanosekunden seit 1970), Benutzer- und Systemzeit (Takte) aus einer
/// /proc-stat-Datei (Prozess oder einzelner Thread)
fn proc_stat_times(path: &str) -> Option<((i64, i64), u64, u64)> {
    let stat = std::fs::read_to_string(path).ok()?;
    // Felder nach dem schließenden ')' des Programmnamens: utime = 14, stime = 15, starttime = 22
    let f: Vec<&str> = stat[stat.rfind(')')? + 2..].split_whitespace().collect();
    let num = |i: usize| -> Option<u64> { f.get(i)?.parse().ok() };
    let (utime, stime, ticks) = (num(11)?, num(12)?, num(19)?);
    let btime: i64 = std::fs::read_to_string("/proc/stat").ok()?.lines().find_map(|l| l.strip_prefix("btime ")?.trim().parse().ok())?;
    // SAFETY: einfacher Systemaufruf
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as u64;
    let start = (btime + (ticks / hz) as i64, ((ticks % hz) * 1_000_000_000 / hz) as i64);
    Some((start, utime * 10_000_000 / hz, stime * 10_000_000 / hz))
}
/// Startzeit des eigenen Prozesses (Sekunden seit 1970) aus /proc
fn process_start_unix() -> Option<(i64, i64)> {
    proc_stat_times("/proc/self/stat").map(|t| t.0)
}

/// GetThreadTimes: Start-, End-, System- und Benutzerzeit eines Threads (aus /proc/self/task)
unsafe extern "win64" fn GetThreadTimes(h: usize, create: *mut u64, exit: *mut u64, kernel: *mut u64, user: *mut u64) -> Bool {
    let tid = if h == usize::MAX - 1 { Some(libc::gettid() as u32) } else { super::sync::thread_tid(h) };
    let Some(tid) = tid else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    };
    // Beendete Threads haben keinen /proc-Eintrag mehr: Zeiten 0 (KI-PE-034)
    let ((s, ns), ut, st) =
        if tid == 0 { ((0, 0), 0, 0) } else { proc_stat_times(&format!("/proc/self/task/{tid}/stat")).unwrap_or(((0, 0), 0, 0)) };
    let created = if s == 0 { 0 } else { filetime(s, ns) };
    for (p, v) in [(create, created), (exit, 0), (kernel, st), (user, ut)] {
        if !p.is_null() {
            p.write_unaligned(v);
        }
    }
    TRUE
}

/// Start, Ende, System- und Benutzerzeit (100 ns)
type Times = [u64; 4];
/// Zeiten beendeter Prozesse: Windows gibt sie heraus, solange es ein Handle gibt, /proc nur bis zum Abholen
static FINISHED: std::sync::Mutex<std::collections::BTreeMap<u32, Times>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

pub(super) fn process_times(pid: u32) -> Option<Times> {
    let ((s, ns), user, kernel) = proc_stat_times(&format!("/proc/{pid}/stat"))?;
    Some([filetime(s, ns), 0, kernel, user])
}
/// Rechenzeit (100 ns) eines beendeten Prozesses, 0 wenn unbekannt
pub(super) fn kept_cpu_time(pid: u32) -> u64 {
    FINISHED.lock().unwrap().get(&pid).map_or(0, |t| t[2] + t[3])
}
/// Hält die Zeiten eines eben beendeten, noch nicht abgeholten Prozesses fest
pub(super) fn remember_times(pid: u32) {
    if let Some(mut t) = process_times(pid) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        t[1] = filetime(now.as_secs() as i64, now.subsec_nanos() as i64);
        FINISHED.lock().unwrap().insert(pid, t);
    }
}

unsafe extern "win64" fn GetProcessTimes(h: usize, create: *mut u64, exit: *mut u64, kernel: *mut u64, user: *mut u64) -> Bool {
    let times = if is_current_process(h) {
        let mut ru: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut ru);
        let (s, ns) = process_start_unix().unwrap_or((0, 0));
        Some([filetime(s, ns), 0, timeval_100ns(ru.ru_stime), timeval_100ns(ru.ru_utime)])
    } else {
        super::sync::process_state(h).map(|(pid, done, _)| {
            let kept = || FINISHED.lock().unwrap().get(&pid).copied();
            // Fremde Prozesse kann schon ihr Elternprozess abgeholt haben: dann Zeiten 0 (KI-PE-034)
            if done { kept() } else { process_times(pid).or_else(kept) }.unwrap_or_default()
        })
    };
    let Some(times) = times else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    };
    for (p, v) in [create, exit, kernel, user].into_iter().zip(times) {
        if !p.is_null() {
            p.write_unaligned(v);
        }
    }
    TRUE
}

/// Obergrenze des Benutzer-Adressraums, wie Windows sie meldet
fn user_space() -> u64 {
    if crate::wow::active() {
        crate::wow::LIMIT as u64 - 0x2_0000
    } else {
        0x7FFF_FFFE_0000
    }
}

#[repr(C)]
struct MemoryStatusEx {
    length: u32,
    load: u32,
    total_phys: u64,
    avail_phys: u64,
    total_page_file: u64,
    avail_page_file: u64,
    total_virtual: u64,
    avail_virtual: u64,
    avail_extended: u64,
}

fn mem_status() -> MemoryStatusEx {
    // SAFETY: sysinfo füllt die Struktur
    let mut si: libc::sysinfo = unsafe { std::mem::zeroed() };
    unsafe { libc::sysinfo(&mut si) };
    let u = si.mem_unit.max(1) as u64;
    let total = si.totalram as u64 * u;
    // „verfügbar“ wie free(1): MemAvailable, sonst frei + Puffer
    let avail = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|m| m.lines().find_map(|l| l.strip_prefix("MemAvailable:")?.trim().trim_end_matches("kB").trim().parse::<u64>().ok()))
        .map(|kb| kb * 1024)
        .unwrap_or((si.freeram as u64 + si.bufferram as u64) * u);
    let swap_total = si.totalswap as u64 * u;
    let swap_free = si.freeswap as u64 * u;
    let load = if total == 0 { 0 } else { (100 - avail.min(total) * 100 / total) as u32 };
    MemoryStatusEx {
        length: 64,
        load,
        total_phys: total,
        avail_phys: avail,
        total_page_file: total + swap_total,
        avail_page_file: avail + swap_free,
        total_virtual: user_space(),
        avail_virtual: user_space(), // ungenau: belegter Adressraum wird nicht abgezogen
        avail_extended: 0,
    }
}

unsafe extern "win64" fn GlobalMemoryStatusEx(out: *mut MemoryStatusEx) -> Bool {
    if out.is_null() || (*out).length != 64 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    out.write_unaligned(mem_status());
    TRUE
}

/// Speicher, den der Kernel von der Firmware gemeldet bekam, in Byte. Die SMBIOS-Tabelle selbst liest unter
/// Linux nur root; die Speicherblöcke in /sys (wie `lsmem`) sind für alle da.
fn installed_memory() -> Option<u64> {
    let dir = std::path::Path::new("/sys/devices/system/memory");
    let block = u64::from_str_radix(std::fs::read_to_string(dir.join("block_size_bytes")).ok()?.trim(), 16).ok()?;
    let is_block = |n: &str| n.strip_prefix("memory").is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()));
    let count = std::fs::read_dir(dir).ok()?.flatten().filter(|e| is_block(&e.file_name().to_string_lossy())).count();
    block.checked_mul(count as u64)
}
unsafe extern "win64" fn GetPhysicallyInstalledSystemMemory(kilobytes: *mut u64) -> Bool {
    if kilobytes.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    match installed_memory() {
        // Weniger als nutzbar kann nicht stimmen, auch Windows meldet dann einen Fehler
        Some(n) if n > 0 && n >= mem_status().total_phys => {
            kilobytes.write_unaligned(n / 1024);
            TRUE
        }
        _ => {
            teb::set_last_error(13); // ERROR_INVALID_DATA
            FALSE
        }
    }
}

/// MEMORYSTATUS (alte Fassung): Werte in SIZE_T, bei 32 Bit auf 4 GiB begrenzt (Doku)
unsafe extern "win64" fn GlobalMemoryStatus(out: *mut u8) {
    if out.is_null() {
        return;
    }
    let m = mem_status();
    let w = crate::wow::ptr_size();
    let cap = if w == 4 { u32::MAX as u64 } else { u64::MAX };
    (out as *mut u32).write_unaligned(if w == 4 { 32 } else { 56 });
    (out.add(4) as *mut u32).write_unaligned(m.load);
    for (i, v) in [m.total_phys, m.avail_phys, m.total_page_file, m.avail_page_file, m.total_virtual, m.avail_virtual].iter().enumerate() {
        crate::wow::put_ptr(out.add(8 + i * w), (*v).min(cap) as usize);
    }
}

// ---- Dateien ---------------------------------------------------------------------------------

/// BY_HANDLE_FILE_INFORMATION (52 Bytes, gleich in 32 und 64 Bit)
unsafe extern "win64" fn GetFileInformationByHandle(h: usize, out: *mut u8) -> Bool {
    let Some(fd) = fd_of(h) else { return FALSE };
    if out.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let mut st: libc::stat = std::mem::zeroed();
    if libc::fstat(fd, &mut st) != 0 {
        teb::set_last_error(errno_to_win(errno(), None));
        return FALSE;
    }
    let dir = st.st_mode & libc::S_IFMT == libc::S_IFDIR;
    let mut attrs = if dir { 0x10 } else { 0x20 }; // DIRECTORY bzw. ARCHIVE
    if st.st_mode & 0o222 == 0 {
        attrs |= 0x01; // READONLY
    }
    if let Some(a) = super::fs::open_link(fd, &st) {
        (attrs, st.st_size) = (a, 0);
    }
    let put32 = |o: usize, v: u32| (out.add(o) as *mut u32).write_unaligned(v);
    let put64 = |o: usize, v: u64| (out.add(o) as *mut u64).write_unaligned(v);
    put32(0, attrs);
    put64(4, filetime(st.st_ctime, st.st_ctime_nsec)); // Erstellung: ctime (KI-PE-012)
    put64(12, filetime(st.st_atime, st.st_atime_nsec));
    put64(20, filetime(st.st_mtime, st.st_mtime_nsec));
    put32(28, st.st_dev as u32); // Datenträgerkennung
    put32(32, (st.st_size as u64 >> 32) as u32);
    put32(36, st.st_size as u32);
    put32(40, st.st_nlink as u32);
    put32(44, (st.st_ino >> 32) as u32);
    put32(48, st.st_ino as u32);
    TRUE
}

fn hard_link(new: Option<String>, existing: Option<String>) -> Bool {
    let (Some(n), Some(e)) = (new.and_then(|n| unix(&n)), existing.and_then(|e| unix(&e))) else {
        teb::set_last_error(ERROR_FILE_NOT_FOUND);
        return FALSE;
    };
    // SAFETY: zwei gültige C-Strings
    if unsafe { libc::link(cpath(&e).as_ptr(), cpath(&n).as_ptr()) } == 0 {
        TRUE
    } else {
        teb::set_last_error(errno_to_win(errno(), Some(&e)));
        FALSE
    }
}
unsafe extern "win64" fn CreateHardLinkW(new: *const u16, existing: *const u16, _sa: usize) -> Bool {
    hard_link(str_w(new), str_w(existing))
}
unsafe extern "win64" fn CreateHardLinkA(new: *const u8, existing: *const u8, _sa: usize) -> Bool {
    hard_link(str_a(new), str_a(existing))
}

/// Wie MoveFileEx. Der Fortschritts-Rückruf wird nicht aufgerufen: Umbenennen geschieht
/// atomar, und beim Kopieren über Dateisystemgrenzen meldet nocta-pe keinen Zwischenstand
/// (KI-PE-020). Der Rückruf ist laut Doku optional.
unsafe extern "win64" fn MoveFileWithProgressW(a: *const u16, b: *const u16, _cb: usize, _data: usize, flags: u32) -> Bool {
    super::sysinfo::move_file_ex(str_w(a), str_w(b), flags)
}
unsafe extern "win64" fn MoveFileWithProgressA(a: *const u8, b: *const u8, _cb: usize, _data: usize, flags: u32) -> Bool {
    super::sysinfo::move_file_ex(str_a(a), str_a(b), flags)
}

/// Linux-Dateisysteme haben keine benannten NTFS-Datenströme. Windows meldet für Dateisysteme
/// ohne Ströme ERROR_HANDLE_EOF; fehlt die Datei, ERROR_FILE_NOT_FOUND.
unsafe extern "win64" fn FindFirstStreamW(name: *const u16, level: u32, _data: *mut u8, _flags: u32) -> usize {
    if level != 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return INVALID_HANDLE_VALUE;
    }
    match str_w(name).and_then(|n| unix(&n)) {
        Some(p) if p.exists() => teb::set_last_error(ERROR_HANDLE_EOF),
        _ => teb::set_last_error(ERROR_FILE_NOT_FOUND),
    }
    INVALID_HANDLE_VALUE
}
/// FindFirstStreamW liefert nie ein Handle, also ist jedes übergebene ungültig.
extern "win64" fn FindNextStreamW(_h: usize, _data: *mut u8) -> Bool {
    teb::set_last_error(ERROR_INVALID_HANDLE);
    FALSE
}

// ---- Laufwerke ---------------------------------------------------------------------------------

extern "win64" fn GetLogicalDrives() -> u32 {
    paths::drive_letters().iter().fold(0, |m, l| m | 1 << (*l as u8 - b'A'))
}

fn drive_strings() -> Vec<u16> {
    let mut v = Vec::new();
    for l in paths::drive_letters() {
        v.extend([l as u16, ':' as u16, '\\' as u16, 0]);
    }
    v
}
/// Rückgabe: Länge ohne letzte NUL; reicht der Puffer nicht, die nötige Größe (Doku)
unsafe extern "win64" fn GetLogicalDriveStringsW(size: u32, buf: *mut u16) -> u32 {
    let s = drive_strings();
    if (size as usize) < s.len() + 1 || buf.is_null() {
        return s.len() as u32 + 1;
    }
    std::ptr::copy_nonoverlapping(s.as_ptr(), buf, s.len());
    *buf.add(s.len()) = 0;
    s.len() as u32
}
unsafe extern "win64" fn GetLogicalDriveStringsA(size: u32, buf: *mut u8) -> u32 {
    let s = drive_strings();
    if (size as usize) < s.len() + 1 || buf.is_null() {
        return s.len() as u32 + 1;
    }
    for (i, c) in s.iter().enumerate() {
        *buf.add(i) = *c as u8;
    }
    *buf.add(s.len()) = 0;
    s.len() as u32
}

// ---- DeviceIoControl -------------------------------------------------------------------------

const FSCTL_SET_SPARSE: u32 = 0x0009_00C4;
const FSCTL_GET_REPARSE_POINT: u32 = 0x0009_00A8;
const IOCTL_DISK_GET_LENGTH_INFO: u32 = 0x0007_405C;

/// REPARSE_DATA_BUFFER einer Verknüpfung, die selbst geöffnet ist
fn reparse_data(fd: i32) -> Option<Vec<u8>> {
    let link = std::fs::read_link(format!("/proc/self/fd/{fd}")).ok()?;
    let to = std::fs::read_link(link).ok()?;
    let relative = to.is_relative();
    let shown = if relative { to.to_string_lossy().replace('/', "\\") } else { super::paths::to_windows(&to) };
    let real = if relative { shown.clone() } else { format!("\\??\\{shown}") };
    let bytes = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    let (real, shown) = (bytes(&real), bytes(&shown));
    let mut d = super::fs::IO_REPARSE_TAG_SYMLINK.to_le_bytes().to_vec();
    // Länge der Daten, frei, dann Lage und Länge beider Namen
    for v in [12 + real.len() + shown.len(), 0, 0, real.len(), real.len(), shown.len()] {
        d.extend_from_slice(&u16::try_from(v).ok()?.to_le_bytes());
    }
    d.extend_from_slice(&u32::from(relative).to_le_bytes()); // SYMLINK_FLAG_RELATIVE
    d.extend_from_slice(&real);
    d.extend_from_slice(&shown);
    Some(d)
}

/// Unterstützt: FSCTL_SET_SPARSE (Linux-Dateien dürfen immer Lücken haben) und
/// IOCTL_DISK_GET_LENGTH_INFO (Größe eines Blockgeräts oder einer Datei).
/// Andere Steuercodes: ERROR_INVALID_FUNCTION, wie bei Treibern ohne diesen Code.
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn DeviceIoControl(
    h: usize,
    code: u32,
    _inb: *const u8,
    _insz: u32,
    outb: *mut u8,
    outsz: u32,
    returned: *mut u32,
    overlapped: usize,
) -> Bool {
    let Some(fd) = fd_of(h) else { return FALSE };
    if overlapped != 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let ret = |n: u32| {
        if !returned.is_null() {
            returned.write_unaligned(n)
        }
    };
    match code {
        FSCTL_GET_REPARSE_POINT => {
            let Some(d) = reparse_data(fd) else {
                teb::set_last_error(4390); // ERROR_NOT_A_REPARSE_POINT
                return FALSE;
            };
            if outb.is_null() || (outsz as usize) < d.len() {
                teb::set_last_error(122); // ERROR_INSUFFICIENT_BUFFER
                return FALSE;
            }
            // SAFETY: Länge des Puffers eben geprüft
            std::ptr::copy_nonoverlapping(d.as_ptr(), outb, d.len());
            ret(d.len() as u32);
            TRUE
        }
        FSCTL_SET_SPARSE => {
            ret(0);
            TRUE
        }
        IOCTL_DISK_GET_LENGTH_INFO => {
            if outb.is_null() || outsz < 8 {
                teb::set_last_error(122); // ERROR_INSUFFICIENT_BUFFER
                return FALSE;
            }
            let mut st: libc::stat = std::mem::zeroed();
            libc::fstat(fd, &mut st);
            let len = if st.st_mode & libc::S_IFMT == libc::S_IFBLK {
                let mut n: u64 = 0;
                // BLKGETSIZE64 = _IOR(0x12, 114, size_t)
                // SAFETY: n ist 8 Byte groß, wie der Aufruf es erwartet
                if libc::ioctl(fd, 0x8008_1272, &mut n) != 0 {
                    teb::set_last_error(errno_to_win(errno(), None));
                    return FALSE;
                }
                n
            } else {
                st.st_size as u64
            };
            (outb as *mut u64).write_unaligned(len);
            ret(8);
            TRUE
        }
        _ => {
            teb::set_last_error(ERROR_INVALID_FUNCTION);
            FALSE
        }
    }
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        SetThreadAffinityMask,
        SetProcessAffinityMask,
        GetLargePageMinimum,
        SetPriorityClass,
        GetPriorityClass,
        GetProcessTimes,
        GetThreadTimes,
        GlobalMemoryStatusEx,
        GetPhysicallyInstalledSystemMemory,
        GlobalMemoryStatus,
        GetFileInformationByHandle,
        CreateHardLinkW,
        CreateHardLinkA,
        MoveFileWithProgressW,
        MoveFileWithProgressA,
        FindFirstStreamW,
        FindNextStreamW,
        GetLogicalDrives,
        GetLogicalDriveStringsW,
        GetLogicalDriveStringsA,
        DeviceIoControl,
    ]
}
