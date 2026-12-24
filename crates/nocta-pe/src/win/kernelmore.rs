#![allow(non_snake_case)]
//! Weitere kernel32/ntdll-Funktionen, die gängige Programme aus Visual Studio brauchen.
//!
//! Quellen: jeweilige Microsoft-Dokumentation (LockFileEx, SetFileInformationByHandle,
//! CreateSymbolicLinkW, GetVolumePathNameW, RegisterWaitForSingleObject, WaitOnAddress,
//! Console Functions, RtlAddFunctionTable, NtReadFile …).

use super::aio::{status_of, win32_of};
use super::fs::{cpath, errno, errno_to_win, fd_of, put_a, put_w, str_a, str_w, unix};
use super::handles::{self, Object};
use super::kernel32::{Bool, FALSE, TRUE};
use super::sync;
use crate::{teb, unwind, wow};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_PATH_NOT_FOUND: u32 = 3;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_BAD_LENGTH: u32 = 24;
const ERROR_LOCK_VIOLATION: u32 = 33;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_NOT_LOCKED: u32 = 158;
const ERROR_BAD_EXE_FORMAT: u32 = 193;

fn err(code: u32) -> Bool {
    teb::set_last_error(code);
    FALSE
}
fn os_err() -> Bool {
    err(errno_to_win(errno(), None))
}

/// Grenzen des Stapels (aus dem TEB; bei Fasern also die der laufenden Faser)
unsafe extern "win64" fn GetCurrentThreadStackLimits(low: *mut u8, high: *mut u8) {
    let t = teb::current_teb();
    // 32-Bit-Programme laufen auf einem eigenen Stapel; dessen Grenzen stehen in ihrem TEB
    let (base, limit) = if wow::active() {
        wow::stack_limits()
    } else {
        (*((t + teb::TEB_STACK_BASE) as *const usize), *((t + teb::TEB_STACK_LIMIT) as *const usize))
    };
    wow::put_ptr(low, limit);
    wow::put_ptr(high, base);
}

/// CREATEFILE2_EXTENDED_PARAMETERS: dwSize, dwFileAttributes, dwFileFlags, dwSecurityQosFlags …
unsafe extern "win64" fn CreateFile2(name: *const u16, access: u32, share: u32, disp: u32, ext: *const u32) -> usize {
    let flags = if ext.is_null() { 0 } else { ext.add(1).read_unaligned() | ext.add(2).read_unaligned() };
    super::fs::CreateFileW(name, access, share, 0, disp, flags, 0)
}

// ---- Handles ----------------------------------------------------------------------------------

/// Vermerkte Eigenschaften (HANDLE_FLAG_INHERIT 1, HANDLE_FLAG_PROTECT_FROM_CLOSE 2). Vererbt
/// wird nur, was HANDLE_FLAG_INHERIT trägt (xproc.rs).
static FLAGS: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());
const HANDLE_FLAG_INHERIT: u32 = 1;

/// Handles, die ein Kind mit bInheritHandles bekommt
pub(super) fn inheritable() -> Vec<usize> {
    FLAGS.lock().unwrap().iter().filter(|e| e.1 & HANDLE_FLAG_INHERIT != 0 && handles::get(e.0).is_some()).map(|e| e.0).collect()
}

/// Neues Handle nach den SECURITY_ATTRIBUTES { nLength, lpSecurityDescriptor, bInheritHandle }
/// seines Erzeugers als vererbbar vermerken; liefert `h` unverändert zurück.
///
/// # Safety
/// `sa` ist 0 oder zeigt auf SECURITY_ATTRIBUTES des Programms.
pub(super) unsafe fn created(h: usize, sa: usize) -> usize {
    if sa != 0 && handles::get(h).is_some() && ((sa + 2 * wow::ptr_size()) as *const i32).read_unaligned() != 0 {
        SetHandleInformation(h, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
    }
    h
}

pub(super) extern "win64" fn SetHandleInformation(h: usize, mask: u32, flags: u32) -> Bool {
    if handles::get(h).is_none() {
        return err(ERROR_INVALID_HANDLE);
    }
    let mut f = FLAGS.lock().unwrap();
    let old = f.iter().find(|e| e.0 == h).map_or(0, |e| e.1);
    f.retain(|e| e.0 != h && handles::get(e.0).is_some());
    f.push((h, old & !mask | flags & mask & 3));
    TRUE
}
unsafe extern "win64" fn GetHandleInformation(h: usize, out: *mut u32) -> Bool {
    if handles::get(h).is_none() || out.is_null() {
        return err(ERROR_INVALID_HANDLE);
    }
    out.write_unaligned(FLAGS.lock().unwrap().iter().find(|e| e.0 == h).map_or(0, |e| e.1));
    TRUE
}

// ---- Dateien ----------------------------------------------------------------------------------

/// Bytebereiche sperren: OFD-Sperren gehören wie unter Windows zum geöffneten Handle, nicht zum
/// Prozess. Anders als dort halten sie nur Programme ab, die selbst sperren (KI-PE-007).
fn lock_range(fd: i32, ty: i32, off: u64, len: u64, wait: bool) -> Bool {
    // SAFETY: flock-Struktur auf dem Stapel
    let r = unsafe {
        let mut l: libc::flock = std::mem::zeroed();
        l.l_type = ty as i16;
        l.l_whence = libc::SEEK_SET as i16;
        l.l_start = off.min(i64::MAX as u64) as i64;
        // Reicht der Bereich über das größte Linux-Ende hinaus, gilt er „bis zum Ende“ (0)
        l.l_len = if len >= (i64::MAX as u64) - off.min(i64::MAX as u64) { 0 } else { len as i64 };
        loop {
            let r = libc::fcntl(fd, if wait { libc::F_OFD_SETLKW } else { libc::F_OFD_SETLK }, &l);
            if r != 0 && errno() == libc::EINTR {
                continue;
            }
            break r;
        }
    };
    if r == 0 {
        return TRUE;
    }
    match errno() {
        libc::EAGAIN | libc::EACCES => err(ERROR_LOCK_VIOLATION),
        _ => os_err(),
    }
}

/// OVERLAPPED: Offset/OffsetHigh nach zwei zeigergroßen Feldern
unsafe fn ov_offset(ov: usize) -> u64 {
    ((ov + 2 * wow::ptr_size()) as *const u64).read_unaligned()
}
fn join(lo: u32, hi: u32) -> u64 {
    (hi as u64) << 32 | lo as u64
}

const LOCKFILE_FAIL_IMMEDIATELY: u32 = 1;
const LOCKFILE_EXCLUSIVE_LOCK: u32 = 2;

unsafe extern "win64" fn LockFileEx(h: usize, flags: u32, _res: u32, lo: u32, hi: u32, ov: usize) -> Bool {
    let Some(fd) = fd_of(h) else { return FALSE };
    if ov == 0 {
        return err(ERROR_INVALID_PARAMETER);
    }
    let ty = if flags & LOCKFILE_EXCLUSIVE_LOCK != 0 { libc::F_WRLCK } else { libc::F_RDLCK };
    lock_range(fd, ty, ov_offset(ov), join(lo, hi), flags & LOCKFILE_FAIL_IMMEDIATELY == 0)
}
unsafe extern "win64" fn UnlockFileEx(h: usize, _res: u32, lo: u32, hi: u32, ov: usize) -> Bool {
    if ov == 0 {
        return err(ERROR_INVALID_PARAMETER);
    }
    unlock(h, ov_offset(ov), join(lo, hi))
}
fn unlock(h: usize, off: u64, len: u64) -> Bool {
    let Some(fd) = fd_of(h) else { return FALSE };
    if lock_range(fd, libc::F_UNLCK, off, len, false) == FALSE {
        return err(ERROR_NOT_LOCKED);
    }
    TRUE
}
extern "win64" fn LockFile(h: usize, lo: u32, hi: u32, nlo: u32, nhi: u32) -> Bool {
    let Some(fd) = fd_of(h) else { return FALSE };
    lock_range(fd, libc::F_WRLCK, join(lo, hi), join(nlo, nhi), false)
}
extern "win64" fn UnlockFile(h: usize, lo: u32, hi: u32, nlo: u32, nhi: u32) -> Bool {
    unlock(h, join(lo, hi), join(nlo, nhi))
}

fn path_of_fd(fd: i32) -> Option<std::path::PathBuf> {
    std::fs::read_link(format!("/proc/self/fd/{fd}")).ok()
}

/// Klassen: Basic 0, Rename 3, Disposition 4, Allocation 5, EndOfFile 6, DispositionEx 21,
/// RenameEx 22. Löschen wirkt sofort (wie mit FILE_DISPOSITION_POSIX_SEMANTICS), nicht erst
/// beim Schließen des Handles.
pub(super) unsafe extern "win64" fn SetFileInformationByHandle(h: usize, class: u32, info: *const u8, size: u32) -> Bool {
    let Some(fd) = fd_of(h) else { return FALSE };
    let min = match class {
        0 => 40,
        3 | 22 => 8 + 2 * wow::ptr_size(),
        4 => 1,
        5 | 6 => 8,
        21 => 4,
        _ => return err(ERROR_INVALID_PARAMETER),
    };
    if info.is_null() || (size as usize) < min {
        return err(ERROR_BAD_LENGTH);
    }
    match class {
        0 => {
            // CreationTime, LastAccessTime, LastWriteTime, ChangeTime, FileAttributes; 0/−1 = lassen
            let ts = |o: usize| {
                let v = (info.add(o) as *const i64).read_unaligned();
                if v <= 0 {
                    return libc::timespec { tv_sec: 0, tv_nsec: libc::UTIME_OMIT };
                }
                let u = v - 116_444_736_000_000_000;
                libc::timespec { tv_sec: u.div_euclid(10_000_000), tv_nsec: u.rem_euclid(10_000_000) * 100 }
            };
            let t = [ts(8), ts(16)];
            if libc::futimens(fd, t.as_ptr()) != 0 {
                return os_err();
            }
            let attrs = (info.add(32) as *const u32).read_unaligned();
            if attrs != 0 {
                if let Ok(m) = path_of_fd(fd).ok_or(()).and_then(|p| std::fs::metadata(p).map_err(|_| ())) {
                    use std::os::unix::fs::PermissionsExt;
                    let mode = m.permissions().mode();
                    // FILE_ATTRIBUTE_READONLY
                    let new = if attrs & 1 != 0 { mode & !0o222 } else { mode | 0o200 };
                    if new != mode && !m.is_dir() && libc::fchmod(fd, new) != 0 {
                        return os_err();
                    }
                }
            }
            TRUE
        }
        3 | 22 => {
            let ps = wow::ptr_size();
            // ReplaceIfExists/Flags (4, aufgefüllt), RootDirectory, FileNameLength (Bytes), FileName
            let replace = (info as *const u32).read_unaligned() & 1 != 0;
            let root = wow::get_ptr(info.add(ps));
            let len = (info.add(2 * ps) as *const u32).read_unaligned() as usize;
            if root != 0 || 2 * ps + 4 + len > size as usize {
                return err(ERROR_INVALID_PARAMETER);
            }
            let w: Vec<u16> = (0..len / 2).map(|i| (info.add(2 * ps + 4 + i * 2) as *const u16).read_unaligned()).collect();
            let name = String::from_utf16_lossy(&w);
            let Some(to) = unix(name.trim_end_matches('\0')) else { return FALSE };
            let Some(from) = path_of_fd(fd) else { return err(ERROR_FILE_NOT_FOUND) };
            let flags = if replace { 0 } else { libc::RENAME_NOREPLACE };
            if libc::renameat2(libc::AT_FDCWD, cpath(&from).as_ptr(), libc::AT_FDCWD, cpath(&to).as_ptr(), flags) != 0 {
                return err(if errno() == libc::EEXIST { 183 } else { errno_to_win(errno(), Some(&to)) });
            }
            TRUE
        }
        4 | 21 => {
            if *info & 1 == 0 {
                return TRUE; // nicht (mehr) löschen: es war auch nichts vorgemerkt
            }
            let Some(p) = path_of_fd(fd) else { return err(ERROR_FILE_NOT_FOUND) };
            let c = cpath(&p);
            let r = if p.is_dir() { libc::rmdir(c.as_ptr()) } else { libc::unlink(c.as_ptr()) };
            if r != 0 {
                return os_err();
            }
            TRUE
        }
        5 => {
            let n = (info as *const i64).read_unaligned();
            // Belegung verkleinern kürzt die Datei; vergrößern reserviert Platz ohne Größenänderung
            let mut st: libc::stat = std::mem::zeroed();
            if n < 0 || libc::fstat(fd, &mut st) != 0 {
                return err(ERROR_INVALID_PARAMETER);
            }
            let r = if n < st.st_size {
                libc::ftruncate(fd, n)
            } else if n > 0 {
                libc::fallocate(fd, libc::FALLOC_FL_KEEP_SIZE, 0, n)
            } else {
                0
            };
            if r != 0 && errno() != libc::EOPNOTSUPP {
                return os_err();
            }
            TRUE
        }
        _ => {
            if libc::ftruncate(fd, (info as *const i64).read_unaligned()) != 0 {
                return os_err();
            }
            TRUE
        }
    }
}

/// CreateSymbolicLink; der Dateityp des Ziels (SYMBOLIC_LINK_FLAG_DIRECTORY) spielt unter Linux
/// keine Rolle. Rückgabe BOOLEAN.
fn symlink(link: Option<String>, target: Option<String>) -> u8 {
    let (Some(link), Some(target)) = (link, target) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let absolute = target.starts_with(['\\', '/']) || target.as_bytes().get(1) == Some(&b':');
    let Some(l) = unix(&link) else { return 0 };
    let t = if absolute {
        match unix(&target) {
            Some(t) => t,
            None => return 0,
        }
    } else {
        target.replace('\\', "/").into()
    };
    match std::os::unix::fs::symlink(t, &l) {
        Ok(()) => 1,
        Err(e) => {
            teb::set_last_error(match e.raw_os_error() {
                Some(libc::EEXIST) => 183,
                c => errno_to_win(c.unwrap_or(0), Some(&l)),
            });
            0
        }
    }
}
unsafe extern "win64" fn CreateSymbolicLinkW(link: *const u16, target: *const u16, _flags: u32) -> u8 {
    symlink(str_w(link), str_w(target))
}
unsafe extern "win64" fn CreateSymbolicLinkA(link: *const u8, target: *const u8, _flags: u32) -> u8 {
    symlink(str_a(link), str_a(target))
}

/// Wurzel des Laufwerks, auf dem ein Pfad liegt („C:\“)
fn volume_root(p: &str) -> Option<String> {
    let b = p.as_bytes();
    let strip = p.strip_prefix("\\\\?\\").unwrap_or(p);
    let full = if strip.as_bytes().get(1) == Some(&b':') {
        strip.to_string()
    } else if b.is_empty() {
        return None;
    } else {
        super::paths::current_dir_windows()
    };
    let c = full.chars().next().filter(char::is_ascii_alphabetic)?;
    Some(format!("{}:\\", c.to_ascii_uppercase()))
}
unsafe extern "win64" fn GetVolumePathNameW(p: *const u16, buf: *mut u16, n: u32) -> Bool {
    let Some(r) = str_w(p).and_then(|p| volume_root(&p)) else { return err(ERROR_INVALID_PARAMETER) };
    if put_w(&r, buf, n) > r.len() as u32 {
        return err(206); // ERROR_FILENAME_EXCED_RANGE
    }
    TRUE
}
unsafe extern "win64" fn GetVolumePathNameA(p: *const u8, buf: *mut u8, n: u32) -> Bool {
    let Some(r) = str_a(p).and_then(|p| volume_root(&p)) else { return err(ERROR_INVALID_PARAMETER) };
    if put_a(&r, buf, n) > r.len() as u32 {
        return err(206);
    }
    TRUE
}

/// QueryDosDevice: Gerätename eines Laufwerks; ohne Namen die Liste aller Geräte
unsafe extern "win64" fn QueryDosDeviceW(name: *const u16, buf: *mut u16, n: u32) -> u32 {
    let list: Vec<String> = match str_w(name) {
        Some(d) => {
            let c = d.chars().next().unwrap_or(' ').to_ascii_uppercase();
            let known = d.len() == 2 && super::paths::to_unix_raw(&format!("{c}:\\")).is_ok_and(|p| p.is_dir());
            if !known {
                teb::set_last_error(ERROR_FILE_NOT_FOUND);
                return 0;
            }
            vec![format!("\\Device\\HarddiskVolume{}", c as u32 - 'A' as u32 + 1)]
        }
        None => ('A'..='Z')
            .filter(|c| super::paths::to_unix_raw(&format!("{c}:\\")).is_ok_and(|p| p.is_dir()))
            .map(|c| format!("{c}:"))
            .collect(),
    };
    let mut w: Vec<u16> = list.iter().flat_map(|s| s.encode_utf16().chain([0])).collect();
    w.push(0);
    if buf.is_null() || (n as usize) < w.len() {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    std::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
    w.len() as u32
}

/// SCS_32BIT_BINARY 0, SCS_64BIT_BINARY 6
unsafe extern "win64" fn GetBinaryTypeW(name: *const u16, out: *mut u32) -> Bool {
    let Some(p) = str_w(name).and_then(|n| unix(&n)) else { return err(ERROR_PATH_NOT_FOUND) };
    use std::io::{Read, Seek, SeekFrom};
    let machine = std::fs::File::open(&p).and_then(|mut f| {
        let mut b = [0u8; 64];
        f.read_exact(&mut b)?;
        f.seek(SeekFrom::Start(u32::from_le_bytes(b[60..64].try_into().unwrap()) as u64))?;
        let mut pe = [0u8; 6];
        f.read_exact(&mut pe)?;
        Ok(if &b[..2] == b"MZ" && &pe[..4] == b"PE\0\0" { u16::from_le_bytes([pe[4], pe[5]]) } else { 0 })
    });
    match machine {
        Ok(0x14C) => out.write_unaligned(0),
        Ok(0x8664) => out.write_unaligned(6),
        Ok(_) => return err(ERROR_BAD_EXE_FORMAT),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return err(ERROR_FILE_NOT_FOUND),
        Err(_) => return err(ERROR_BAD_EXE_FORMAT),
    }
    TRUE
}

/// CreateDirectoryEx: Attribute der Vorlage gibt es unter Linux nicht zu übernehmen
unsafe extern "win64" fn CreateDirectoryExW(_template: *const u16, new: *const u16, sa: usize) -> Bool {
    super::fs::CreateDirectoryW(new, sa)
}

/// Darf ein Programm im aktuellen Verzeichnis gesucht werden? (Umgebungsvariable laut Doku)
unsafe extern "win64" fn NeedCurrentDirectoryForExePathW(name: *const u16) -> Bool {
    let slash = str_w(name).is_some_and(|n| n.contains('\\'));
    (slash || std::env::var_os("NoDefaultCurrentDirectoryInExePath").is_none()) as Bool
}

// ---- Prozessor, Speicher, Prozess -------------------------------------------------------------

fn cpus() -> u32 {
    std::thread::available_parallelism().map_or(1, |n| n.get() as u32)
}
/// Prozessorgruppen: genau eine (0); 0xFFFF = alle
extern "win64" fn GetActiveProcessorCount(group: u16) -> u32 {
    if group == 0 || group == 0xFFFF {
        cpus()
    } else {
        err(ERROR_INVALID_PARAMETER) as u32
    }
}
extern "win64" fn GetActiveProcessorGroupCount() -> u16 {
    1
}
extern "win64" fn GetCurrentProcessorNumber() -> u32 {
    // SAFETY: ohne Vorbedingungen
    unsafe { libc::sched_getcpu() }.max(0) as u32
}
/// PROCESSOR_NUMBER { WORD Group; BYTE Number; BYTE Reserved }
unsafe extern "win64" fn GetCurrentProcessorNumberEx(out: *mut u32) {
    out.write_unaligned(GetCurrentProcessorNumber() << 16);
}

/// Der Stapelüberlauf-Handler läuft hier auf einem eigenen Signalstapel (seh.rs); mehr als die
/// verlangte Reserve ist also immer da. Rückgabewert im Zeiger: bisherige Reserve.
unsafe extern "win64" fn SetThreadStackGuarantee(size: *mut u32) -> Bool {
    if size.is_null() {
        return err(ERROR_INVALID_PARAMETER);
    }
    thread_local!(static G: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
    let want = size.read_unaligned();
    size.write_unaligned(G.get());
    if want != 0 {
        G.set(want);
    }
    TRUE
}

extern "win64" fn VirtualLock(addr: usize, len: usize) -> Bool {
    // SAFETY: mlock prüft den Bereich selbst
    if unsafe { libc::mlock(addr as *const _, len) } != 0 {
        return os_err();
    }
    TRUE
}
extern "win64" fn VirtualUnlock(addr: usize, len: usize) -> Bool {
    // SAFETY: wie VirtualLock
    if unsafe { libc::munlock(addr as *const _, len) } != 0 {
        return os_err();
    }
    TRUE
}

/// Der Heap gibt freien Speicher selbst zurück; größter freier Block ist nicht bekannt
extern "win64" fn HeapCompact(_heap: usize, _flags: u32) -> usize {
    // SAFETY: ohne Vorbedingungen
    unsafe { libc::malloc_trim(0) };
    teb::set_last_error(0);
    1 << 20
}
/// HeapValidate: Block prüfen (Größe im Kopf lesbar) bzw. ohne Block den ganzen Heap; Schäden an
/// fremden Blöcken findet nur der Prüfmodus NOCTA_PE_HEAPCHECK
unsafe extern "win64" fn HeapValidate(_heap: usize, _flags: u32, p: *const u8) -> Bool {
    (p.is_null() || super::seh::read_safe(p as usize - 16, &mut [0u8; 16]).is_some()) as Bool
}
/// Terminierung bei Heap-Fehlern (Klasse 1) ist immer an, der Low-Fragmentation-Heap (Klasse 0,
/// Wert 2) ist der einzige Betrieb
unsafe extern "win64" fn HeapSetInformation(_heap: usize, class: u32, info: *const u32, len: usize) -> Bool {
    match class {
        1 => TRUE,
        0 if !info.is_null() && len >= 4 && *info == 2 => TRUE,
        _ => err(ERROR_INVALID_PARAMETER),
    }
}
/// HeapInformationClass 0: HeapCompatibilityInformation (2 = Low-Fragmentation-Heap)
unsafe extern "win64" fn HeapQueryInformation(_heap: usize, class: u32, out: *mut u32, len: usize, ret: *mut usize) -> Bool {
    if class != 0 {
        return err(ERROR_INVALID_PARAMETER);
    }
    if !ret.is_null() {
        wow::put_ptr(ret as *mut u8, 4);
    }
    if out.is_null() || len < 4 {
        return err(ERROR_INSUFFICIENT_BUFFER);
    }
    out.write_unaligned(2);
    TRUE
}

/// IO_COUNTERS: Lese-/Schreib-/andere Vorgänge, dann die Bytes dazu
unsafe extern "win64" fn GetProcessIoCounters(h: usize, out: *mut u64) -> Bool {
    let pid = if h == usize::MAX || h as u32 == u32::MAX { std::process::id() } else { sync::process_state(h).map_or(0, |s| s.0) };
    let Ok(t) = std::fs::read_to_string(format!("/proc/{pid}/io")) else { return err(ERROR_INVALID_HANDLE) };
    let get = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)?.trim().parse::<u64>().ok()).unwrap_or(0);
    for (i, v) in [get("syscr:"), get("syscw:"), 0, get("rchar:"), get("wchar:"), 0].into_iter().enumerate() {
        out.add(i).write_unaligned(v);
    }
    TRUE
}

/// Prozessorzyklen eines Threads: hier Nanosekunden Rechenzeit (nur Verhältnisse sind sinnvoll)
unsafe extern "win64" fn QueryThreadCycleTime(_h: usize, out: *mut u64) -> Bool {
    let mut t: libc::timespec = std::mem::zeroed();
    libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t);
    out.write_unaligned(t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64);
    TRUE
}

unsafe extern "win64" fn GetUserProfileDirectoryW(_token: usize, buf: *mut u16, size: *mut u32) -> Bool {
    put_directory(&super::sysinfo::windows_env("USERPROFILE").unwrap_or_default(), buf, size)
}
/// Ordner, in dem die Benutzerordner liegen (C:\Users)
unsafe extern "win64" fn GetProfilesDirectoryW(buf: *mut u16, size: *mut u32) -> Bool {
    let own = super::sysinfo::windows_env("USERPROFILE").unwrap_or_default();
    put_directory(own.rsplit_once('\\').map_or("", |p| p.0), buf, size)
}
/// `size` in Zeichen samt NUL, zurück kommt immer der Bedarf
unsafe fn put_directory(p: &str, buf: *mut u16, size: *mut u32) -> Bool {
    let need = p.encode_utf16().count() as u32 + 1;
    if size.is_null() {
        return err(ERROR_INVALID_PARAMETER);
    }
    let cap = size.read_unaligned();
    size.write_unaligned(need);
    if buf.is_null() || cap < need {
        return err(ERROR_INSUFFICIENT_BUFFER);
    }
    put_w(p, buf, cap);
    TRUE
}
/// Umgebungsblock in UTF-16: NAME=WERT, je mit NUL, am Ende ein weiteres. Alle Token sind derselbe
/// Benutzer, also ist es immer die eigene Umgebung.
unsafe extern "win64" fn CreateEnvironmentBlock(out: *mut u8, _token: usize, _inherit: Bool) -> Bool {
    if out.is_null() {
        return err(ERROR_INVALID_PARAMETER);
    }
    let mut w: Vec<u16> = Vec::new();
    for (k, v) in super::fs::env_block() {
        w.extend(format!("{k}={v}\0").encode_utf16());
    }
    w.push(0);
    let p = super::heap::malloc(w.len() * 2);
    if p.is_null() {
        return err(8); // ERROR_NOT_ENOUGH_MEMORY
    }
    std::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, p, w.len() * 2);
    wow::put_ptr(out, p as usize);
    TRUE
}
unsafe extern "win64" fn DestroyEnvironmentBlock(p: *mut u8) -> Bool {
    super::heap::free(p);
    TRUE
}
/// Gruppenrichtlinien gibt es nicht: Die Sperre ist immer frei, Änderungen kommen nie
extern "win64" fn EnterCriticalPolicySection(_machine: Bool) -> usize {
    sync::create_event(true, false)
}
extern "win64" fn LeaveCriticalPolicySection(h: usize) -> Bool {
    handles::close(h) as Bool
}
extern "win64" fn RegisterGPNotification(_event: usize, _machine: Bool) -> Bool {
    TRUE
}
extern "win64" fn UnregisterGPNotification(_event: usize) -> Bool {
    TRUE
}
pub fn userenv_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        GetUserProfileDirectoryW,
        GetProfilesDirectoryW,
        CreateEnvironmentBlock,
        DestroyEnvironmentBlock,
        EnterCriticalPolicySection,
        LeaveCriticalPolicySection,
        RegisterGPNotification,
        UnregisterGPNotification
    ]
}

unsafe extern "win64" fn ProcessPrng(buf: *mut u8, len: usize) -> Bool {
    super::capi::random(std::slice::from_raw_parts_mut(buf, len)) as Bool
}
pub fn bcryptprimitives_exports() -> super::ExportTable {
    vec![("ProcessPrng", ProcessPrng as *const () as usize)]
}

// ---- Rückrufe in eigenen Threads --------------------------------------------------------------

struct Registered {
    /// Event, das den Wartethread beendet
    stop: usize,
    /// fertig?
    ended: Arc<(Mutex<bool>, Condvar)>,
}
static WAITS: Mutex<Vec<(usize, Registered)>> = Mutex::new(Vec::new());
const WT_EXECUTEONLYONCE: u32 = 8;

/// WaitOrTimerCallback(ctx, TimerOrWaitFired) bei jedem Signal oder Zeitablauf
unsafe extern "win64" fn RegisterWaitForSingleObject(out: *mut u8, obj: usize, f: usize, ctx: usize, ms: u32, flags: u32) -> Bool {
    if out.is_null() || f == 0 {
        return err(ERROR_INVALID_PARAMETER);
    }
    let Some(obj) = sync::duplicate(obj) else { return err(ERROR_INVALID_HANDLE) };
    let stop = sync::create_event(true, false);
    let ended = Arc::new((Mutex::new(false), Condvar::new()));
    let e2 = ended.clone();
    WAITS.lock().unwrap().push((stop, Registered { stop, ended }));
    wow::put_ptr(out, stop);
    sync::spawn_app_thread(move || {
        loop {
            let r = sync::wait(&[stop, obj], false, ms);
            if r != 1 && r != 0x102 {
                break; // Ende verlangt (oder Objekt ungültig)
            }
            // SAFETY: Rückruf des Programms, TRUE = Zeit abgelaufen
            unsafe { wow::call_app(f, &[ctx, (r == 0x102) as usize]) };
            if flags & WT_EXECUTEONLYONCE != 0 {
                break;
            }
        }
        handles::close(obj);
        *e2.0.lock().unwrap() = true;
        e2.1.notify_all();
    });
    TRUE
}

/// UnregisterWaitEx: INVALID_HANDLE_VALUE wartet auf laufende Rückrufe, ein Event wird danach
/// gesetzt, NULL kehrt sofort zurück
extern "win64" fn UnregisterWaitEx(h: usize, event: usize) -> Bool {
    let mut w = WAITS.lock().unwrap();
    let Some(i) = w.iter().position(|e| e.0 == h) else { return err(ERROR_INVALID_HANDLE) };
    let r = w.remove(i).1;
    drop(w);
    sync::set_event(r.stop, true);
    let finish = move || {
        let mut g = r.ended.0.lock().unwrap();
        while !*g {
            g = r.ended.1.wait(g).unwrap();
        }
        handles::close(r.stop);
    };
    if event == usize::MAX || wow::active() && event as u32 == u32::MAX {
        finish();
    } else {
        std::thread::spawn(move || {
            finish();
            if event != 0 {
                sync::set_event(event, true);
            }
        });
    }
    TRUE
}
extern "win64" fn UnregisterWait(h: usize) -> Bool {
    UnregisterWaitEx(h, 0)
}

// ---- WaitOnAddress ----------------------------------------------------------------------------

static ADDR: Mutex<()> = Mutex::new(());
static ADDR_CV: Condvar = Condvar::new();

/// Wartet, solange der Wert an `addr` gleich `*cmp` ist. Die Sperre schließt die Lücke zwischen
/// Vergleich und Warten; wer den Wert ändert, ruft danach WakeByAddress*.
unsafe extern "win64" fn WaitOnAddress(addr: *const u8, cmp: *const u8, size: usize, ms: u32) -> Bool {
    if !matches!(size, 1 | 2 | 4 | 8) {
        return err(ERROR_INVALID_PARAMETER);
    }
    let same = || {
        use std::sync::atomic::*;
        let o = Ordering::SeqCst;
        // SAFETY: natürlich ausgerichtete Adresse laut Vertrag, Vergleichswert gleicher Größe
        match size {
            1 => (*(addr as *const AtomicU8)).load(o) == *cmp,
            2 => (*(addr as *const AtomicU16)).load(o) == (cmp as *const u16).read_unaligned(),
            4 => (*(addr as *const AtomicU32)).load(o) == (cmp as *const u32).read_unaligned(),
            _ => (*(addr as *const AtomicU64)).load(o) == (cmp as *const u64).read_unaligned(),
        }
    };
    let end = (ms != u32::MAX).then(|| Instant::now() + Duration::from_millis(ms as u64));
    let mut g = ADDR.lock().unwrap();
    while same() {
        let left = end.map_or(Duration::from_secs(3600), |e| e.saturating_duration_since(Instant::now()));
        if left.is_zero() {
            return err(1460); // ERROR_TIMEOUT
        }
        g = ADDR_CV.wait_timeout(g, left).unwrap().0;
    }
    TRUE
}
extern "win64" fn WakeByAddressAll(_addr: usize) {
    drop(ADDR.lock().unwrap());
    ADDR_CV.notify_all();
}
/// Alle Wartenden prüfen selbst, ob sie gemeint sind; zusätzliches Aufwachen ist erlaubt
extern "win64" fn WakeByAddressSingle(addr: usize) {
    WakeByAddressAll(addr)
}

// ---- Dynamische Funktionstabellen (JIT-Code) --------------------------------------------------

unsafe fn add_table(table: usize, count: u32, base: usize, end: Option<usize>) {
    let last = (table as *const unwind::RuntimeFunction).add((count as usize).max(1) - 1);
    let size = end.map_or_else(|| (*last).end as usize, |e| e - base);
    unwind::register_dynamic(unwind::ImageTable { base, size, pdata: table, count: count as usize });
}
unsafe extern "win64" fn RtlAddFunctionTable(table: usize, count: u32, base: u64) -> u8 {
    if table == 0 || count == 0 {
        return 0;
    }
    add_table(table, count, base as usize, None);
    1
}
extern "win64" fn RtlDeleteFunctionTable(table: usize) -> u8 {
    unwind::remove_dynamic(table) as u8
}
/// Wachsende Tabelle: das Handle ist hier die Adresse der Tabelle selbst
unsafe extern "win64" fn RtlAddGrowableFunctionTable(out: *mut usize, table: usize, count: u32, _max: u32, base: usize, end: usize) -> u32 {
    if out.is_null() || table == 0 {
        return status_of(ERROR_INVALID_PARAMETER);
    }
    add_table(table, count, base, Some(end));
    out.write_unaligned(table);
    0
}
extern "win64" fn RtlGrowFunctionTable(table: usize, count: u32) {
    unwind::grow_dynamic(table, count as usize);
}
extern "win64" fn RtlDeleteGrowableFunctionTable(table: usize) {
    unwind::remove_dynamic(table);
}

// ---- Konsole ----------------------------------------------------------------------------------

fn console(h: usize, seq: &str) -> Bool {
    match super::console::tty(h) {
        Some(fd) if super::console::write_all(fd, seq.as_bytes()) => TRUE,
        Some(_) => os_err(),
        None => err(ERROR_INVALID_HANDLE),
    }
}
/// COORD wird als 32-Bit-Wert übergeben: X unten, Y oben
fn coord(c: u32) -> (i32, i32) {
    (c as i16 as i32, (c >> 16) as i16 as i32)
}
extern "win64" fn SetConsoleCursorPosition(h: usize, pos: u32) -> Bool {
    let (x, y) = coord(pos);
    if x < 0 || y < 0 {
        return err(ERROR_INVALID_PARAMETER);
    }
    console(h, &format!("\x1b[{};{}H", y + 1, x + 1))
}
static CURSOR: Mutex<(u32, u32)> = Mutex::new((25, 1));
unsafe extern "win64" fn GetConsoleCursorInfo(h: usize, out: *mut u32) -> Bool {
    if super::console::tty(h).is_none() {
        return err(ERROR_INVALID_HANDLE);
    }
    let c = *CURSOR.lock().unwrap();
    out.write_unaligned(c.0);
    out.add(1).write_unaligned(c.1);
    TRUE
}
/// Die Größe des Cursors (Prozent der Zeichenhöhe) wird vermerkt, das Terminal kennt nur an/aus
unsafe extern "win64" fn SetConsoleCursorInfo(h: usize, info: *const u32) -> Bool {
    let (size, visible) = (info.read_unaligned(), info.add(1).read_unaligned());
    if !(1..=100).contains(&size) {
        return err(ERROR_INVALID_PARAMETER);
    }
    *CURSOR.lock().unwrap() = (size, (visible != 0) as u32);
    console(h, if visible != 0 { "\x1b[?25h" } else { "\x1b[?25l" })
}
unsafe extern "win64" fn FillConsoleOutputCharacterW(h: usize, ch: u16, n: u32, pos: u32, written: *mut u32) -> Bool {
    let Some(fd) = super::console::tty(h) else { return err(ERROR_INVALID_HANDLE) };
    let (x, y) = coord(pos);
    let (w, rows) = super::console::winsize(fd);
    let room = (w as i64 * rows as i64 - (y as i64 * w as i64 + x as i64)).max(0) as u32;
    let n = n.min(room);
    let s = char::from_u32(ch as u32).unwrap_or(' ').to_string().repeat(n as usize);
    let ok = console(h, &format!("\x1b7\x1b[{};{}H{s}\x1b8", y + 1, x + 1));
    if ok != FALSE && !written.is_null() {
        written.write_unaligned(n);
    }
    ok
}
/// Vorhandene Zeichen umfärben kann ein Terminal nicht. Steht dort schon die aktuelle Farbe
/// (Bildschirm löschen: erst Leerzeichen, dann Attribute), ist nichts zu tun.
unsafe extern "win64" fn FillConsoleOutputAttribute(h: usize, attr: u16, n: u32, _pos: u32, written: *mut u32) -> Bool {
    if super::console::tty(h).is_none() {
        return err(ERROR_INVALID_HANDLE);
    }
    if attr != super::console::current_attribute() {
        return err(ERROR_NOT_SUPPORTED);
    }
    if !written.is_null() {
        written.write_unaligned(n);
    }
    TRUE
}
extern "win64" fn GetLargestConsoleWindowSize(h: usize) -> u32 {
    let Some(fd) = super::console::tty(h) else { return err(ERROR_INVALID_HANDLE) as u32 };
    let (w, r) = super::console::winsize(fd);
    w as u16 as u32 | (r as u16 as u32) << 16
}
/// Die Größe bestimmt das Terminalfenster; nur die vorhandene lässt sich „setzen“
extern "win64" fn SetConsoleScreenBufferSize(h: usize, size: u32) -> Bool {
    let Some(fd) = super::console::tty(h) else { return err(ERROR_INVALID_HANDLE) };
    let (w, r) = super::console::winsize(fd);
    if coord(size) == (w as i32, r as i32) {
        TRUE
    } else {
        err(ERROR_NOT_SUPPORTED)
    }
}

/// GenerateConsoleCtrlEvent: Gruppe 0 = alle Prozesse der Konsole, hier dieser und seine Kinder
/// aus nocta-run. Strg+Untbr kommt dort als Strg+C an (KI-PE-003).
extern "win64" fn GenerateConsoleCtrlEvent(event: u32, group: u32) -> Bool {
    if event > 1 {
        return err(ERROR_INVALID_PARAMETER);
    }
    let own = std::process::id();
    let targets = if group == 0 { super::jobs::descendants(&[own]) } else { vec![group] };
    for p in targets {
        // SAFETY: kill ohne Speicherzugriff
        if unsafe { libc::kill(p as i32, libc::SIGINT) } != 0 && group != 0 {
            return err(ERROR_INVALID_PARAMETER);
        }
    }
    TRUE
}

/// DebugBreak: Haltepunkt-Ausnahme; ohne Debugger und Handler endet das Programm
extern "win64" fn DebugBreak() {
    super::seh::RaiseException(0x8000_0003, 0, 0, std::ptr::null());
}

/// DYNAMIC_TIME_ZONE_INFORMATION: TIME_ZONE_INFORMATION (172), Schlüsselname (128 WCHAR), BOOLEAN
unsafe extern "win64" fn GetDynamicTimeZoneInformation(out: *mut u8) -> u32 {
    if out.is_null() {
        err(ERROR_INVALID_PARAMETER);
        return u32::MAX;
    }
    std::ptr::write_bytes(out, 0, 432);
    super::nls::fill_tz(out)
}

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn GetVolumeInformationA(
    root: *const u8,
    name: *mut u8,
    name_len: u32,
    serial: *mut u32,
    max_comp: *mut u32,
    flags: *mut u32,
    fs_name: *mut u8,
    fs_len: u32,
) -> Bool {
    let r: Option<Vec<u16>> = str_a(root).map(|s| s.encode_utf16().chain([0]).collect());
    let rp = r.as_ref().map_or(std::ptr::null(), |v| v.as_ptr());
    let (mut n, mut f) = ([0u16; 64], [0u16; 64]);
    if super::sysmisc::GetVolumeInformationW(rp, n.as_mut_ptr(), 64, serial, max_comp, flags, f.as_mut_ptr(), 64) == FALSE {
        return FALSE;
    }
    for (w, b, l) in [(&n, name, name_len), (&f, fs_name, fs_len)] {
        let s = str_w(w.as_ptr()).unwrap_or_default();
        if !b.is_null() && put_a(&s, b, l) > s.len() as u32 {
            return err(ERROR_INSUFFICIENT_BUFFER);
        }
    }
    TRUE
}

// ---- ntdll: Dateien ---------------------------------------------------------------------------

const STATUS_PENDING: u32 = 0x103;

/// Gemeinsamer Teil von NtReadFile/NtWriteFile für synchron geöffnete Handles
unsafe fn nt_io(write: bool, h: usize, iosb: *mut u8, buf: *mut u8, len: u32, offset: *const i64) -> u32 {
    let ps = wow::ptr_size();
    let set = |status: u32, n: usize| {
        if !iosb.is_null() {
            wow::put_ptr(iosb, status as usize);
            wow::put_ptr(iosb.add(ps), n);
        }
        status
    };
    let Some(Object::Fd { fd, .. }) = handles::get(h) else { return set(status_of(ERROR_INVALID_HANDLE), 0) };
    let off = if offset.is_null() { -1 } else { offset.read_unaligned() };
    let e = teb::last_error();
    let mut n = 0u32;
    // Negative Werte: aktuelle Position (−2) bzw. Dateiende (−1, nur Schreiben)
    let ok = if off >= 0 {
        let r =
            if write { libc::pwrite(fd, buf as *const _, len as usize, off) } else { libc::pread(fd, buf as *mut _, len as usize, off) };
        n = r.max(0) as u32;
        if r >= 0 {
            TRUE
        } else {
            os_err()
        }
    } else if write {
        super::kernel32::WriteFile(h, buf, len, &mut n, 0)
    } else {
        super::kernel32::ReadFile(h, buf, len, &mut n, 0)
    };
    if ok == FALSE {
        let s = status_of(teb::last_error());
        teb::set_last_error(e);
        return set(s, 0);
    }
    if !write && n == 0 && len > 0 && super::fs::GetFileType(h) == 1 {
        return set(status_of(38), 0); // STATUS_END_OF_FILE
    }
    set(0, n as usize)
}

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn NtReadFile(
    h: usize,
    event: usize,
    apc: usize,
    _apc_ctx: usize,
    iosb: *mut u8,
    buf: *mut u8,
    len: u32,
    off: *const i64,
    _key: usize,
) -> u32 {
    if event != 0 || apc != 0 {
        return status_of(ERROR_NOT_SUPPORTED);
    }
    nt_io(false, h, iosb, buf, len, off)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn NtWriteFile(
    h: usize,
    event: usize,
    apc: usize,
    _apc_ctx: usize,
    iosb: *mut u8,
    buf: *mut u8,
    len: u32,
    off: *const i64,
    _key: usize,
) -> u32 {
    if event != 0 || apc != 0 {
        return status_of(ERROR_NOT_SUPPORTED);
    }
    nt_io(true, h, iosb, buf, len, off)
}

/// RtlGetLastNtStatus: aus dem letzten Win32-Fehler zurückgerechnet
extern "win64" fn RtlGetLastNtStatus() -> u32 {
    let s = status_of(teb::last_error());
    debug_assert!(s == STATUS_PENDING || win32_of(s) == teb::last_error() & 0xFFFF || s == 0);
    s
}

/// Liste entladener DLLs für Absturzberichte: Zeiger auf Eintragsgröße (RTL_UNLOAD_EVENT_TRACE),
/// Anzahl und Feld. Nocta führt sie nicht, das Feld hat also null Einträge.
unsafe extern "win64" fn RtlGetUnloadEventTraceEx(size: *mut u8, count: *mut u8, trace: *mut u8) {
    static CELLS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let at = *CELLS.get_or_init(|| {
        let b: &'static mut [u32] = Box::leak(vec![0u32; 4].into_boxed_slice());
        b[0] = if wow::active() { 0x54 } else { 0x68 };
        b.as_ptr() as usize
    });
    wow::put_ptr(size, at);
    wow::put_ptr(count, at + 4);
    wow::put_ptr(trace, at + 8); // Zeiger auf das Feld: NULL
}

pub fn ntdll_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        NtReadFile,
        NtWriteFile,
        RtlGetLastNtStatus,
        RtlGetUnloadEventTraceEx,
        RtlAddFunctionTable,
        RtlDeleteFunctionTable,
        RtlAddGrowableFunctionTable,
        RtlGrowFunctionTable,
        RtlDeleteGrowableFunctionTable,
        WaitOnAddress,
        WakeByAddressAll,
        WakeByAddressSingle,
    ]
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        SetHandleInformation,
        GetHandleInformation,
        LockFileEx,
        UnlockFileEx,
        LockFile,
        UnlockFile,
        SetFileInformationByHandle,
        CreateSymbolicLinkW,
        CreateSymbolicLinkA,
        GetVolumePathNameW,
        GetVolumePathNameA,
        QueryDosDeviceW,
        GetBinaryTypeW,
        CreateDirectoryExW,
        NeedCurrentDirectoryForExePathW,
        GetActiveProcessorCount,
        GetActiveProcessorGroupCount,
        GetCurrentProcessorNumber,
        GetCurrentProcessorNumberEx,
        SetThreadStackGuarantee,
        VirtualLock,
        VirtualUnlock,
        HeapCompact,
        HeapQueryInformation,
        HeapValidate,
        HeapSetInformation,
        GetProcessIoCounters,
        QueryThreadCycleTime,
        RegisterWaitForSingleObject,
        UnregisterWait,
        UnregisterWaitEx,
        WaitOnAddress,
        WakeByAddressAll,
        WakeByAddressSingle,
        RtlAddFunctionTable,
        RtlDeleteFunctionTable,
        SetConsoleCursorPosition,
        GetConsoleCursorInfo,
        SetConsoleCursorInfo,
        FillConsoleOutputCharacterW,
        FillConsoleOutputAttribute,
        GetLargestConsoleWindowSize,
        SetConsoleScreenBufferSize,
        GenerateConsoleCtrlEvent,
        DebugBreak,
        GetCurrentThreadStackLimits,
        CreateFile2,
        GetDynamicTimeZoneInformation,
        GetVolumeInformationA,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn laufwerkswurzel() {
        assert_eq!(volume_root("c:\\a\\b").as_deref(), Some("C:\\"));
        assert_eq!(volume_root("\\\\?\\D:\\x").as_deref(), Some("D:\\"));
        assert_eq!(volume_root(""), None);
    }

    #[test]
    fn adresse_warten() {
        let v = std::sync::atomic::AtomicU32::new(1);
        let one = 1u32;
        // SAFETY: gültige, ausgerichtete Adressen auf dem Stapel
        unsafe {
            let (a, c) = (&v as *const _ as *const u8, &one as *const u32 as *const u8);
            assert_eq!(WaitOnAddress(a, c, 4, 20), FALSE);
            std::thread::scope(|s| {
                s.spawn(|| {
                    std::thread::sleep(Duration::from_millis(30));
                    v.store(2, std::sync::atomic::Ordering::SeqCst);
                    WakeByAddressSingle(0);
                });
                assert_eq!(WaitOnAddress(a, c, 4, 5000), TRUE);
            });
        }
    }
}
