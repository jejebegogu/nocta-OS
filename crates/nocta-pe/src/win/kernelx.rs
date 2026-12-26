//! kernel32: weitere Funktionen für Editoren und ähnliche Programme (Bedarf von Notepad++):
//! erweiterte Dateiabfragen, einmalige Initialisierung, Zeigerkodierung, Datei ersetzen,
//! Prozessname, Neustart-Registrierung, Produktart.
//!
//! Quellen: Microsoft-Dokumentation der jeweiligen Funktionen (learn.microsoft.com).

#![allow(non_snake_case)]

use super::fs::{attributes_of, errno, errno_to_win, fd_of, filetime, str_a, str_w, unix, FindDataA, FindDataW};
use super::handles::INVALID_HANDLE_VALUE;
use super::kernel32::{Bool, FALSE, TRUE};
use crate::{teb, wow};
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_UNABLE_TO_REMOVE_REPLACED: u32 = 1175;
const ERROR_UNABLE_TO_MOVE_REPLACEMENT: u32 = 1176;
const ERROR_REQUEST_ABORTED: u32 = 1235;
const E_NOTIMPL: u32 = 0x8000_4001;

// ---- Dateiattribute ------------------------------------------------------------------------

/// WIN32_FILE_ATTRIBUTE_DATA (36 Bytes): Attribute, drei FILETIMEs, Größe hoch/niedrig
unsafe fn attr_data(name: Option<String>, level: u32, out: *mut u8) -> Bool {
    if level != 0 || out.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let Some(p) = name.and_then(|n| unix(&n)) else {
        teb::set_last_error(ERROR_FILE_NOT_FOUND);
        return FALSE;
    };
    let (meta, attrs, size) = match super::fs::describe(&p) {
        Ok(m) => m,
        Err(e) => {
            teb::set_last_error(errno_to_win(e.raw_os_error().unwrap_or(0), Some(&p)));
            return FALSE;
        }
    };
    use std::os::unix::fs::MetadataExt;
    let put32 = |o: usize, v: u32| (out.add(o) as *mut u32).write_unaligned(v);
    let put64 = |o: usize, v: u64| (out.add(o) as *mut u64).write_unaligned(v);
    put32(0, attrs);
    put64(4, filetime(meta.ctime(), meta.ctime_nsec()));
    put64(12, filetime(meta.atime(), meta.atime_nsec()));
    put64(20, filetime(meta.mtime(), meta.mtime_nsec()));
    put32(28, (size >> 32) as u32);
    put32(32, size as u32);
    TRUE
}
unsafe extern "win64" fn GetFileAttributesExW(name: *const u16, level: u32, out: *mut u8) -> Bool {
    attr_data(str_w(name), level, out)
}
unsafe extern "win64" fn GetFileAttributesExA(name: *const u8, level: u32, out: *mut u8) -> Bool {
    attr_data(str_a(name), level, out)
}

/// Klassen: FileBasicInfo (0), FileStandardInfo (1), FileNameInfo (2),
/// FileAttributeTagInfo (9), FileIdInfo (0x12). Andere: ERROR_INVALID_PARAMETER.
unsafe extern "win64" fn GetFileInformationByHandleEx(h: usize, class: u32, out: *mut u8, size: u32) -> Bool {
    let Some(fd) = fd_of(h) else { return FALSE };
    // Ordnerinhalt: Klassen 10/11 (FileIdBothDirectoryInfo) und 14/15 (FileFullDirectoryInfo), die
    // ungerade fängt jeweils von vorn an. Aufbau wie bei NtQueryDirectoryFile.
    if let 10 | 11 | 14 | 15 = class {
        let nt = if class < 12 { 37 } else { 2 };
        return super::ntfile::read_directory(h, out, size, nt, class & 1 != 0);
    }
    let mut st: libc::stat = std::mem::zeroed();
    if libc::fstat(fd, &mut st) != 0 {
        teb::set_last_error(errno_to_win(errno(), None));
        return FALSE;
    }
    let link = std::fs::read_link(format!("/proc/self/fd/{fd}")).ok();
    let meta = link.as_ref().and_then(|p| std::fs::metadata(p).ok());
    let dir = st.st_mode & libc::S_IFMT == libc::S_IFDIR;
    let own = super::fs::open_link(fd, &st);
    let attrs = match (&link, &meta) {
        _ if own.is_some() => own.unwrap_or_default(),
        (Some(p), Some(m)) => attributes_of(p, m),
        _ => {
            if dir {
                0x10
            } else {
                0x20
            }
        }
    };
    let need = |n: u32| {
        if size < n || out.is_null() {
            teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
            false
        } else {
            true
        }
    };
    let put32 = |o: usize, v: u32| (out.add(o) as *mut u32).write_unaligned(v);
    let put64 = |o: usize, v: u64| (out.add(o) as *mut u64).write_unaligned(v);
    match class {
        0 => {
            if !need(40) {
                return FALSE;
            }
            put64(0, filetime(st.st_ctime, st.st_ctime_nsec));
            put64(8, filetime(st.st_atime, st.st_atime_nsec));
            put64(16, filetime(st.st_mtime, st.st_mtime_nsec));
            put64(24, filetime(st.st_ctime, st.st_ctime_nsec));
            put32(32, attrs);
            put32(36, 0);
        }
        1 => {
            if !need(24) {
                return FALSE;
            }
            put64(0, st.st_blocks as u64 * 512);
            put64(8, if dir || own.is_some() { 0 } else { st.st_size as u64 });
            put32(16, st.st_nlink as u32);
            *out.add(20) = 0; // DeletePending
            *out.add(21) = dir as u8;
            *out.add(22) = 0;
            *out.add(23) = 0;
        }
        2 => {
            // Pfad ohne Laufwerksbuchstaben, Länge in Bytes, ohne NUL
            let pipe = super::aio::pipe_file_name(h);
            let win = pipe.or_else(|| link.as_ref().map(|p| super::paths::to_windows(p))).unwrap_or_default();
            let rest = if win.len() >= 2 && win.as_bytes()[1] == b':' { &win[2..] } else { &win[..] };
            let w: Vec<u16> = rest.encode_utf16().collect();
            if !need(4) {
                return FALSE;
            }
            put32(0, (w.len() * 2) as u32);
            if (size as usize) < 4 + w.len() * 2 {
                teb::set_last_error(234); // ERROR_MORE_DATA
                return FALSE;
            }
            std::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, out.add(4), w.len() * 2);
        }
        9 => {
            if !need(8) {
                return FALSE;
            }
            put32(0, attrs);
            put32(4, if own.is_some() { super::fs::IO_REPARSE_TAG_SYMLINK } else { 0 });
        }
        0x12 => {
            if !need(24) {
                return FALSE;
            }
            put64(0, st.st_dev);
            put64(8, st.st_ino);
            put64(16, 0);
        }
        _ => {
            teb::set_last_error(ERROR_INVALID_PARAMETER);
            return FALSE;
        }
    }
    TRUE
}

/// FindExInfoStandard/Basic: wie FindFirstFile (der kurze 8.3-Name bleibt ohnehin leer).
/// FindExSearchLimitToDirectories ist laut Doku nur ein Hinweis.
unsafe extern "win64" fn FindFirstFileExW(
    name: *const u16,
    level: u32,
    data: *mut FindDataW,
    op: u32,
    filter: usize,
    _flags: u32,
) -> usize {
    if level > 1 || op > 1 || filter != 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return INVALID_HANDLE_VALUE;
    }
    super::fs::FindFirstFileW(name, data)
}
unsafe extern "win64" fn FindFirstFileExA(name: *const u8, level: u32, data: *mut FindDataA, op: u32, filter: usize, _flags: u32) -> usize {
    if level > 1 || op > 1 || filter != 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return INVALID_HANDLE_VALUE;
    }
    super::fs::FindFirstFileA(name, data)
}

// ---- Datei ersetzen und kopieren -------------------------------------------------------------

fn replace(replaced: Option<String>, replacement: Option<String>, backup: Option<String>) -> Bool {
    let (Some(a), Some(b)) = (replaced.and_then(|n| unix(&n)), replacement.and_then(|n| unix(&n))) else {
        teb::set_last_error(ERROR_FILE_NOT_FOUND);
        return FALSE;
    };
    if !a.exists() {
        teb::set_last_error(ERROR_FILE_NOT_FOUND);
        return FALSE;
    }
    if let Some(bk) = backup.filter(|s| !s.is_empty()).and_then(|n| unix(&n)) {
        if std::fs::rename(&a, &bk).is_err() {
            teb::set_last_error(ERROR_UNABLE_TO_REMOVE_REPLACED);
            return FALSE;
        }
    }
    // Rechte der ersetzten Datei übernehmen (Windows übernimmt ihre Attribute)
    if let Ok(m) = std::fs::metadata(&a) {
        let _ = std::fs::set_permissions(&b, m.permissions());
    }
    if std::fs::rename(&b, &a).is_err() {
        teb::set_last_error(ERROR_UNABLE_TO_MOVE_REPLACEMENT);
        return FALSE;
    }
    TRUE
}
unsafe extern "win64" fn ReplaceFileW(a: *const u16, b: *const u16, bk: *const u16, _flags: u32, _x: usize, _y: usize) -> Bool {
    replace(str_w(a), str_w(b), str_w(bk))
}
unsafe extern "win64" fn ReplaceFileA(a: *const u8, b: *const u8, bk: *const u8, _flags: u32, _x: usize, _y: usize) -> Bool {
    replace(str_a(a), str_a(b), str_a(bk))
}

/// Wie CopyFile; der Fortschritts-Rückruf wird nicht aufgerufen (KI-PE-020), ein schon
/// gesetztes Abbruchflag wird beachtet.
unsafe fn copy_ex(a: Option<String>, b: Option<String>, cancel: *const i32, flags: u32) -> Bool {
    if !cancel.is_null() && *cancel != 0 {
        teb::set_last_error(ERROR_REQUEST_ABORTED);
        return FALSE;
    }
    super::sysinfo::copy_file(a, b, flags & 1 != 0) // COPY_FILE_FAIL_IF_EXISTS
}
pub(super) unsafe extern "win64" fn CopyFileExW(
    a: *const u16,
    b: *const u16,
    _cb: usize,
    _data: usize,
    cancel: *const i32,
    flags: u32,
) -> Bool {
    copy_ex(str_w(a), str_w(b), cancel, flags)
}
unsafe extern "win64" fn CopyFileExA(a: *const u8, b: *const u8, _cb: usize, _data: usize, cancel: *const i32, flags: u32) -> Bool {
    copy_ex(str_a(a), str_a(b), cancel, flags)
}

// ---- Prozessname -----------------------------------------------------------------------------

unsafe fn own_image(h: usize) -> Option<String> {
    let own = h == usize::MAX || h as u32 == u32::MAX || super::sync::process_state(h).is_some_and(|s| s.0 == std::process::id());
    if !own {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return None;
    }
    let mut buf = vec![0u16; 1024];
    let n = super::fs::GetModuleFileNameW(0, buf.as_mut_ptr(), buf.len() as u32) as usize;
    Some(String::from_utf16_lossy(&buf[..n]))
}
unsafe extern "win64" fn QueryFullProcessImageNameW(h: usize, _flags: u32, buf: *mut u16, size: *mut u32) -> Bool {
    let Some(p) = own_image(h) else { return FALSE };
    let w: Vec<u16> = p.encode_utf16().collect();
    if size.is_null() || buf.is_null() || (*size as usize) < w.len() + 1 {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return FALSE;
    }
    std::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
    *buf.add(w.len()) = 0;
    *size = w.len() as u32;
    TRUE
}
unsafe extern "win64" fn QueryFullProcessImageNameA(h: usize, _flags: u32, buf: *mut u8, size: *mut u32) -> Bool {
    let Some(p) = own_image(h) else { return FALSE };
    if size.is_null() || buf.is_null() || (*size as usize) < p.len() + 1 {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return FALSE;
    }
    std::ptr::copy_nonoverlapping(p.as_ptr(), buf, p.len());
    *buf.add(p.len()) = 0;
    *size = p.len() as u32;
    TRUE
}

// ---- Einmalige Initialisierung (INIT_ONCE) ------------------------------------------------------

const INIT_ONCE_CHECK_ONLY: u32 = 1;
const INIT_ONCE_ASYNC: u32 = 2;
const INIT_ONCE_INIT_FAILED: u32 = 4;
/// Zustand in den unteren zwei Bits: 0 frei, 1 läuft, 2 fertig (Kontext in den oberen Bits),
/// 3 mehrere Versuche laufen nebeneinander
const RUNNING: usize = 1;
const DONE: usize = 2;
const PARALLEL: usize = 3;

/// INIT_ONCE ist zeigergroß; 32-Bit-Programme haben 4 Bytes
unsafe fn once_cas(p: *mut u8, old: usize, new: usize) -> Result<usize, usize> {
    if wow::ptr_size() == 4 {
        (*(p as *const AtomicU32))
            .compare_exchange(old as u32, new as u32, Ordering::AcqRel, Ordering::Acquire)
            .map(|v| v as usize)
            .map_err(|v| v as usize)
    } else {
        (*(p as *const AtomicU64))
            .compare_exchange(old as u64, new as u64, Ordering::AcqRel, Ordering::Acquire)
            .map(|v| v as usize)
            .map_err(|v| v as usize)
    }
}
unsafe fn once_load(p: *mut u8) -> usize {
    if wow::ptr_size() == 4 {
        (*(p as *const AtomicU32)).load(Ordering::Acquire) as usize
    } else {
        (*(p as *const AtomicU64)).load(Ordering::Acquire) as usize
    }
}
unsafe fn once_store(p: *mut u8, v: usize) {
    if wow::ptr_size() == 4 {
        (*(p as *const AtomicU32)).store(v as u32, Ordering::Release)
    } else {
        (*(p as *const AtomicU64)).store(v as u64, Ordering::Release)
    }
}

const STATUS_PENDING: u32 = 0x103;
const STATUS_UNSUCCESSFUL: u32 = 0xC000_0001;
const STATUS_INVALID_PARAMETER: u32 = 0xC000_000D;

/// Beginnt eine einmalige Initialisierung: 0 = schon fertig, STATUS_PENDING = der Aufrufer ist dran.
/// Gemeinsamer Kern von InitOnceBeginInitialize und RtlRunOnceBeginInitialize.
pub(super) unsafe fn once_begin(once: *mut u8, flags: u32, ctx: *mut u8) -> u32 {
    let parallel = flags & INIT_ONCE_ASYNC != 0;
    if once.is_null() || flags & !(INIT_ONCE_ASYNC | INIT_ONCE_CHECK_ONLY) != 0 {
        return STATUS_INVALID_PARAMETER;
    }
    loop {
        let v = once_load(once);
        match v & 3 {
            DONE => {
                if !ctx.is_null() {
                    wow::put_ptr(ctx, v & !3);
                }
                return 0;
            }
            _ if flags & INIT_ONCE_CHECK_ONLY != 0 => return STATUS_UNSUCCESSFUL,
            0 => {
                if once_cas(once, 0, if parallel { PARALLEL } else { RUNNING }).is_ok() {
                    return STATUS_PENDING;
                }
            }
            // Mehrere Versuche nebeneinander; wer zuerst fertig ist, gewinnt
            PARALLEL if parallel => return STATUS_PENDING,
            RUNNING if !parallel => std::thread::sleep(std::time::Duration::from_micros(200)), // ein anderer Thread initialisiert
            _ => return STATUS_INVALID_PARAMETER,                                              // beide Arten gemischt
        }
    }
}
/// Schließt eine einmalige Initialisierung ab (Kern von InitOnceComplete und RtlRunOnceComplete)
pub(super) unsafe fn once_complete(once: *mut u8, flags: u32, ctx: usize) -> u32 {
    let failed = flags & INIT_ONCE_INIT_FAILED != 0;
    let parallel = flags & INIT_ONCE_ASYNC != 0;
    if once.is_null() || flags & !(INIT_ONCE_ASYNC | INIT_ONCE_INIT_FAILED) != 0 || ctx & 3 != 0 || failed && (parallel || ctx != 0) {
        return STATUS_INVALID_PARAMETER;
    }
    let from = if parallel { PARALLEL } else { RUNNING };
    match once_cas(once, from, if failed { 0 } else { ctx | DONE }) {
        Ok(_) => 0,
        Err(_) => STATUS_UNSUCCESSFUL,
    }
}
unsafe fn once_error(status: u32) -> Bool {
    teb::set_last_error(super::aio::RtlNtStatusToDosError(status));
    FALSE
}
unsafe extern "win64" fn InitOnceBeginInitialize(once: *mut u8, flags: u32, pending: *mut Bool, ctx: *mut u8) -> Bool {
    if pending.is_null() {
        return once_error(STATUS_INVALID_PARAMETER);
    }
    match once_begin(once, flags, ctx) {
        0 => *pending = FALSE,
        STATUS_PENDING => *pending = TRUE,
        s => return once_error(s),
    }
    TRUE
}
unsafe extern "win64" fn InitOnceComplete(once: *mut u8, flags: u32, ctx: usize) -> Bool {
    match once_complete(once, flags, ctx) {
        0 => TRUE,
        s => once_error(s),
    }
}
/// Ruft `f(once, param, &ctx)` genau einmal erfolgreich auf
pub(super) unsafe extern "win64" fn InitOnceExecuteOnce(once: *mut u8, f: usize, param: usize, ctx: *mut u8) -> Bool {
    let mut pending: Bool = 0;
    if InitOnceBeginInitialize(once, 0, &mut pending, ctx) == FALSE {
        return FALSE;
    }
    if pending == FALSE {
        return TRUE;
    }
    // Ausgabe-Kontext des Rückrufs in programmbreitem Speicher
    let mut slot = [0u8; 8];
    let ok = wow::call_app(f, &[once as usize, param, slot.as_mut_ptr() as usize]) as u32 != 0;
    let c = wow::get_ptr(slot.as_ptr()) & !3;
    if ok {
        once_complete(once, 0, c);
    } else {
        once_complete(once, INIT_ONCE_INIT_FAILED, 0);
    }
    if ok && !ctx.is_null() {
        wow::put_ptr(ctx, c);
    }
    ok as Bool
}
pub(super) extern "win64" fn InitOnceInitialize(once: *mut u8) {
    // SAFETY: Zeiger des Programms auf ein INIT_ONCE
    unsafe { once_store(once, 0) };
}

// ---- Zeigerkodierung ---------------------------------------------------------------------------

/// Geheimer Wert je Prozess; Kodieren und Dekodieren sind zueinander invers (XOR + Drehung)
fn cookie() -> usize {
    static C: AtomicUsize = AtomicUsize::new(0);
    let c = C.load(Ordering::Relaxed);
    if c != 0 {
        return c;
    }
    let mut b = [0u8; 8];
    // SAFETY: Puffer passender Größe
    unsafe { libc::getrandom(b.as_mut_ptr() as *mut _, 8, 0) };
    let v = usize::from_ne_bytes(b) | 1;
    let v = if wow::ptr_size() == 4 { v & 0xFFFF_FFFF } else { v };
    let _ = C.compare_exchange(0, v, Ordering::Relaxed, Ordering::Relaxed);
    C.load(Ordering::Relaxed)
}
fn rot() -> u32 {
    (cookie() & 0x1F) as u32
}
extern "win64" fn EncodePointer(p: usize) -> usize {
    if wow::ptr_size() == 4 {
        ((p as u32 ^ cookie() as u32).rotate_right(rot())) as usize
    } else {
        (p ^ cookie()).rotate_right(rot())
    }
}
extern "win64" fn DecodePointer(p: usize) -> usize {
    if wow::ptr_size() == 4 {
        ((p as u32).rotate_left(rot()) ^ cookie() as u32) as usize
    } else {
        p.rotate_left(rot()) ^ cookie()
    }
}

/// Alter des Prozesses in Millisekunden (für `clock()`)
pub(crate) fn process_age_ms() -> u64 {
    // Feld 22 in /proc/self/stat: Startzeit in Ticks seit dem Systemstart
    let ticks = std::fs::read_to_string("/proc/self/stat")
        .ok()
        .and_then(|s| s.rsplit(')').next()?.split_whitespace().nth(19)?.parse::<u64>().ok())
        .unwrap_or(0);
    let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: gültiger Zeiger; sysconf hat keine Vorbedingungen
    let hz = unsafe {
        libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now);
        libc::sysconf(libc::_SC_CLK_TCK).max(1) as u64
    };
    (now.tv_sec as u64 * 1000 + now.tv_nsec as u64 / 1_000_000).saturating_sub(ticks * 1000 / hz)
}

// ---- Neustart, Produkt -------------------------------------------------------------------------

/// Neustart nach Absturz übernimmt unter Windows die Fehlerberichterstattung; die gibt es
/// hier nicht. Daher ehrlich: nicht umgesetzt.
extern "win64" fn RegisterApplicationRestart(_cmd: usize, _flags: u32) -> u32 {
    E_NOTIMPL
}
extern "win64" fn UnregisterApplicationRestart() -> u32 {
    E_NOTIMPL
}
/// Rückruf zum Retten offener Dokumente nach einem Absturz: gehört zum selben Dienst
extern "win64" fn RegisterApplicationRecoveryCallback(_callback: usize, _param: usize, _ping: u32, _flags: u32) -> u32 {
    E_NOTIMPL
}
/// Beide gelten nur innerhalb des Rückrufs, den hier niemand ruft
unsafe extern "win64" fn ApplicationRecoveryInProgress(_cancelled: *mut i32) -> u32 {
    0x8000_4005 // E_FAIL
}
extern "win64" fn ApplicationRecoveryFinished(_success: i32) {}
extern "win64" fn UnregisterApplicationRecoveryCallback() -> u32 {
    E_NOTIMPL
}
/// Es ist nie etwas registriert: HRESULT_FROM_WIN32(ERROR_NOT_FOUND)
extern "win64" fn GetApplicationRestartSettings(_p: usize, _cmd: usize, _size: usize, _flags: usize) -> u32 {
    0x8007_0490
}
/// Passend zur gemeldeten Version (Windows 10 Pro, 19045): PRODUCT_PROFESSIONAL
unsafe extern "win64" fn GetProductInfo(_major: u32, _minor: u32, _spmaj: u32, _spmin: u32, out: *mut u32) -> Bool {
    if out.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    *out = 0x30;
    TRUE
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        GetFileAttributesExW,
        GetFileAttributesExA,
        GetFileInformationByHandleEx,
        FindFirstFileExW,
        FindFirstFileExA,
        ReplaceFileW,
        ReplaceFileA,
        CopyFileExW,
        CopyFileExA,
        QueryFullProcessImageNameW,
        QueryFullProcessImageNameA,
        InitOnceBeginInitialize,
        InitOnceComplete,
        InitOnceExecuteOnce,
        InitOnceInitialize,
        EncodePointer,
        DecodePointer,
        RegisterApplicationRestart,
        RegisterApplicationRecoveryCallback,
        ApplicationRecoveryInProgress,
        ApplicationRecoveryFinished,
        UnregisterApplicationRecoveryCallback,
        UnregisterApplicationRestart,
        GetApplicationRestartSettings,
        GetProductInfo,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zeiger_kodieren() {
        for p in [0usize, 1, 0x1234_5678, usize::MAX - 7] {
            assert_eq!(DecodePointer(EncodePointer(p)), p);
        }
        assert_ne!(EncodePointer(0x1000), 0x1000);
    }
}
