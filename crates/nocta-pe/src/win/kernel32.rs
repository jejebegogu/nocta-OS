#![allow(non_snake_case, non_upper_case_globals)]
//! kernel32.dll – eigene Implementierung.
//! Referenz: öffentliche Win32-Dokumentation (learn.microsoft.com/windows/win32/api).

use super::handles::{self, Object, INVALID_HANDLE_VALUE};
use super::ExportTable;
use crate::mem;
use crate::teb;
use std::cell::RefCell;
use std::sync::Mutex;

pub type Bool = i32;
pub const TRUE: Bool = 1;
pub const FALSE: Bool = 0;

pub const ERROR_SUCCESS: u32 = 0;
pub const ERROR_INVALID_HANDLE: u32 = 6;
pub const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
pub const ERROR_NO_UNICODE_TRANSLATION: u32 = 1113;

/// Pseudo-Handle des Prozess-Heaps (siehe teb::init_peb).
pub const PROCESS_HEAP: usize = 0x5000_0000;

/// Bildbasis des Hauptprogramms (für GetModuleHandle(NULL)).
pub static MAIN_IMAGE: Mutex<usize> = Mutex::new(0);
/// Kommandozeile (wird vom Loader gesetzt).
pub static COMMAND_LINE: Mutex<Option<(Box<[u8]>, Box<[u16]>)>> = Mutex::new(None);

pub fn set_command_line(cmd: &str) {
    let mut a = cmd.as_bytes().to_vec();
    a.push(0);
    let mut w: Vec<u16> = cmd.encode_utf16().collect();
    w.push(0);
    let (a, w) = (a.into_boxed_slice(), w.into_boxed_slice());
    super::msvcrt::set_cmdln(a.as_ptr(), w.as_ptr());
    *COMMAND_LINE.lock().unwrap() = Some((a, w));
}

fn errno_to_win(e: i32) -> u32 {
    match e {
        libc::ENOENT => 2,
        libc::EACCES | libc::EPERM => 5,
        libc::EBADF => ERROR_INVALID_HANDLE,
        libc::ENOMEM => ERROR_NOT_ENOUGH_MEMORY,
        libc::EEXIST => 183,
        libc::EPIPE => 109,
        libc::ENOSPC => 112,
        _ => 31, // ERROR_GEN_FAILURE
    }
}

fn last_errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

// ---- Prozess ---------------------------------------------------------------------------

pub extern "win64" fn ExitProcess(code: u32) -> ! {
    super::msvcrt::run_atexit();
    crate::modules::process_detach();
    std::process::exit(code as i32)
}

/// Ehrliche CPU-Abfrage (cpuid über std); unbekannte Merkmale → FALSE.
pub(super) extern "win64" fn IsProcessorFeaturePresent(f: u32) -> Bool {
    let yes = match f {
        0 => false,                                              // PF_FLOATING_POINT_PRECISION_ERRATA
        1 => false,                                              // PF_FLOATING_POINT_EMULATED
        2 | 8 | 9 | 12 => true,                                  // CMPXCHG8B, RDTSC, PAE, NX (x86-64)
        3 => true,                                               // MMX (jede x86-64-CPU)
        6 | 10 => true,                                          // SSE, SSE2 (Pflicht auf x86-64)
        13 => std::arch::is_x86_feature_detected!("sse3"),       // PF_SSE3_INSTRUCTIONS_AVAILABLE
        14 => std::arch::is_x86_feature_detected!("cmpxchg16b"), // PF_COMPARE_EXCHANGE128
        17 => std::arch::is_x86_feature_detected!("xsave"),      // PF_XSAVE_ENABLED
        23 => true,                                              // PF_FASTFAIL_AVAILABLE: __fastfail (int 0x29), siehe seh::on_signal
        28 => std::arch::is_x86_feature_detected!("rdrand"),
        36 => std::arch::is_x86_feature_detected!("ssse3"),
        37 => std::arch::is_x86_feature_detected!("sse4.1"),
        38 => std::arch::is_x86_feature_detected!("sse4.2"),
        39 => std::arch::is_x86_feature_detected!("avx"),
        40 => std::arch::is_x86_feature_detected!("avx2"),
        41 => std::arch::is_x86_feature_detected!("avx512f"),
        _ => false,
    };
    yes as Bool
}
/// Wir starten Programme nie unter einem Windows-Debugger.
extern "win64" fn IsDebuggerPresent() -> Bool {
    FALSE
}
// ---- Einfach verkettete Listen (SList) ---------------------------------------------------------
// SLIST_HEADER ist 8 (32 Bit) bzw. 16 Byte (64 Bit) groß und für Programme undurchsichtig.
// Eigene Belegung: Zeiger auf den ersten Eintrag, dann Tiefe (u16) und Folgenummer (u16).
// Atomarität über eine gemeinsame Sperre (einfach und korrekt; SList ist selten heiß).
static SLIST: Mutex<()> = Mutex::new(());

unsafe fn sl_depth(h: *mut u8) -> *mut u16 {
    h.add(crate::wow::ptr_size()) as *mut u16
}
unsafe extern "win64" fn InitializeSListHead(h: *mut u8) {
    std::ptr::write_bytes(h, 0, 2 * crate::wow::ptr_size());
}
// ---- IsBad*Ptr: prüfen den Speicherzustand (Windows rät davon ab, alte Programme nutzen sie) ----

/// Ist [p, p+len) vollständig belegt und mit `ok` (Schutzbits) zugänglich? Ohne PAGE_GUARD.
fn range_ok(p: usize, len: usize, ok: &[u32]) -> bool {
    if len == 0 {
        return true;
    }
    if p == 0 {
        return false;
    }
    let Some(end) = p.checked_add(len) else { return false };
    let mut at = p;
    while at < end {
        let r = mem::query(at);
        if r.state != mem::MEM_COMMIT || r.protect & 0x100 != 0 || !ok.contains(&(r.protect & 0xFF)) || r.size == 0 {
            return false;
        }
        at = r.base + r.size;
    }
    true
}
const READABLE: &[u32] = &[0x02, 0x04, 0x08, 0x20, 0x40, 0x80];
const WRITABLE: &[u32] = &[0x04, 0x08, 0x40, 0x80];
const EXECUTABLE: &[u32] = &[0x10, 0x20, 0x40, 0x80];

extern "win64" fn IsBadReadPtr(p: usize, len: usize) -> Bool {
    (!range_ok(p, len, READABLE)) as Bool
}
extern "win64" fn IsBadWritePtr(p: usize, len: usize) -> Bool {
    (!range_ok(p, len, WRITABLE)) as Bool
}
extern "win64" fn IsBadCodePtr(p: usize) -> Bool {
    (!range_ok(p, 1, EXECUTABLE)) as Bool
}
/// Prüft bis zum Nullzeichen bzw. höchstens `max` Zeichen
unsafe extern "win64" fn IsBadStringPtrA(p: *const u8, max: usize) -> Bool {
    let mut k = 0;
    while k < max {
        if !range_ok(p as usize + k, 1, READABLE) {
            return TRUE;
        }
        if *p.add(k) == 0 {
            break;
        }
        k += 1;
    }
    FALSE
}
unsafe extern "win64" fn IsBadStringPtrW(p: *const u16, max: usize) -> Bool {
    let mut k = 0;
    while k < max {
        if !range_ok(p as usize + 2 * k, 2, READABLE) {
            return TRUE;
        }
        if *p.add(k) == 0 {
            break;
        }
        k += 1;
    }
    FALSE
}

// Die x86-kernel32 exportiert die Interlocked-Grundfunktionen (x64: nur Compiler-Intrinsics).
// LONG-Werte, sequentiell konsistent wie die lock-Befehle unter Windows.
fn atomic<'a>(p: *mut i32) -> &'a std::sync::atomic::AtomicI32 {
    // SAFETY: Aufrufer übergibt laut API eine gültige, 4-Byte-ausgerichtete LONG-Adresse
    unsafe { std::sync::atomic::AtomicI32::from_ptr(p) }
}
extern "win64" fn InterlockedIncrement(p: *mut i32) -> i32 {
    atomic(p).fetch_add(1, std::sync::atomic::Ordering::SeqCst).wrapping_add(1)
}
extern "win64" fn InterlockedDecrement(p: *mut i32) -> i32 {
    atomic(p).fetch_sub(1, std::sync::atomic::Ordering::SeqCst).wrapping_sub(1)
}
extern "win64" fn InterlockedExchange(p: *mut i32, v: i32) -> i32 {
    atomic(p).swap(v, std::sync::atomic::Ordering::SeqCst)
}
extern "win64" fn InterlockedExchangeAdd(p: *mut i32, v: i32) -> i32 {
    atomic(p).fetch_add(v, std::sync::atomic::Ordering::SeqCst)
}
extern "win64" fn InterlockedCompareExchange(p: *mut i32, v: i32, cmp: i32) -> i32 {
    match atomic(p).compare_exchange(cmp, v, std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst) {
        Ok(o) | Err(o) => o,
    }
}

unsafe extern "win64" fn InterlockedPushEntrySList(h: *mut u8, e: *mut u8) -> usize {
    let _g = SLIST.lock().unwrap();
    let old = crate::wow::get_ptr(h);
    crate::wow::put_ptr(e, old);
    crate::wow::put_ptr(h, e as usize);
    *sl_depth(h) = (*sl_depth(h)).wrapping_add(1);
    *sl_depth(h).add(1) = (*sl_depth(h).add(1)).wrapping_add(1);
    old
}
unsafe extern "win64" fn InterlockedPopEntrySList(h: *mut u8) -> usize {
    let _g = SLIST.lock().unwrap();
    let first = crate::wow::get_ptr(h);
    if first != 0 {
        crate::wow::put_ptr(h, crate::wow::get_ptr(first as *const u8));
        *sl_depth(h) = (*sl_depth(h)).wrapping_sub(1);
        *sl_depth(h).add(1) = (*sl_depth(h).add(1)).wrapping_add(1);
    }
    first
}
unsafe extern "win64" fn InterlockedFlushSList(h: *mut u8) -> usize {
    let _g = SLIST.lock().unwrap();
    let first = crate::wow::get_ptr(h);
    crate::wow::put_ptr(h, 0);
    *sl_depth(h) = 0;
    first
}
unsafe extern "win64" fn QueryDepthSList(h: *mut u8) -> u16 {
    let _g = SLIST.lock().unwrap();
    *sl_depth(h)
}
/// Hängt eine fertige Kette (first … last, count Einträge) vorn an
unsafe extern "win64" fn InterlockedPushListSListEx(h: *mut u8, first: *mut u8, last: *mut u8, count: u32) -> usize {
    let _g = SLIST.lock().unwrap();
    let old = crate::wow::get_ptr(h);
    crate::wow::put_ptr(last, old);
    crate::wow::put_ptr(h, first as usize);
    *sl_depth(h) = (*sl_depth(h)).wrapping_add(count as u16);
    old
}

extern "win64" fn GetCurrentProcessId() -> u32 {
    unsafe { libc::getpid() as u32 }
}
pub(super) extern "win64" fn GetCurrentThreadId() -> u32 {
    unsafe { libc::gettid() as u32 }
}
extern "win64" fn GetCurrentProcess() -> usize {
    usize::MAX // dokumentierter Pseudo-Handle (HANDLE)-1
}
extern "win64" fn GetCurrentThread() -> usize {
    usize::MAX - 1 // (HANDLE)-2
}

extern "win64" fn GetCommandLineA() -> *const u8 {
    COMMAND_LINE.lock().unwrap().as_ref().map_or(b"\0".as_ptr(), |c| c.0.as_ptr())
}
extern "win64" fn GetCommandLineW() -> *const u16 {
    static EMPTY: [u16; 1] = [0];
    COMMAND_LINE.lock().unwrap().as_ref().map_or(EMPTY.as_ptr(), |c| c.1.as_ptr())
}

extern "win64" fn GetModuleHandleA(name: *const u8) -> usize {
    if name.is_null() {
        return *MAIN_IMAGE.lock().unwrap();
    }
    module_by_name(unsafe { super::fs::str_a(name) })
}
extern "win64" fn GetModuleHandleW(name: *const u16) -> usize {
    if name.is_null() {
        return *MAIN_IMAGE.lock().unwrap();
    }
    module_by_name(unsafe { super::fs::str_w(name) })
}
/// Eingebaute DLLs haben Pseudo-Handles (siehe crtmisc); mitgelieferte DLLs und die EXE selbst
/// werden über ihren Dateinamen gefunden.
fn module_by_name(name: Option<String>) -> usize {
    let n = name.unwrap_or_default();
    let file = n.rsplit(['\\', '/']).next().unwrap_or(&n).to_string();
    // Geladene Dateien zuerst: Von wenigen eingebauten DLLs darf ein Programm seine eigene Fassung laden
    let mut h = crate::modules::find_loaded(&file).unwrap_or_else(|| super::crtmisc::builtin_module(&file));
    if h == 0 {
        let exe = super::fs::EXE_PATH.lock().unwrap().clone();
        let exe_name = exe.as_ref().and_then(|p| p.file_name()).map(|f| f.to_string_lossy().to_lowercase());
        let want = file.to_lowercase();
        if exe_name.is_some_and(|e| e == want || e.strip_suffix(".exe") == Some(want.as_str())) {
            h = *MAIN_IMAGE.lock().unwrap();
        }
    }
    if h == 0 {
        teb::set_last_error(126); // ERROR_MOD_NOT_FOUND
    }
    h
}

const GET_MODULE_HANDLE_EX_FLAG_PIN: u32 = 0x1;
const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: u32 = 0x2;
const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x4;

/// GetModuleHandleEx: Name oder (FROM_ADDRESS) Adresse im Modul. Mitgelieferte DLLs bekommen
/// wie unter Windows einen Verweis mehr (außer UNCHANGED_REFCOUNT; PIN: nie entladen); eingebaute
/// DLLs und die EXE bleiben ohnehin geladen.
unsafe fn module_handle_ex(flags: u32, name: Option<String>, addr: usize, out: *mut u8) -> Bool {
    if out.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let h = if flags & GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS != 0 {
        let main = *MAIN_IMAGE.lock().unwrap();
        let main_size = if main == 0 { 0 } else { crate::mem::tracked_extent(main) };
        if let Some(m) = crate::modules::containing(addr) {
            m.base
        } else if addr >= main && addr < main + main_size {
            main
        } else {
            teb::set_last_error(126);
            0
        }
    } else if name.is_none() {
        *MAIN_IMAGE.lock().unwrap()
    } else {
        module_by_name(name)
    };
    crate::wow::put_ptr(out, h);
    if h != 0 && flags & GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT == 0 {
        crate::modules::add_ref(h, flags & GET_MODULE_HANDLE_EX_FLAG_PIN != 0);
    }
    if h == 0 {
        FALSE
    } else {
        TRUE
    }
}
unsafe extern "win64" fn GetModuleHandleExW(flags: u32, name: *const u16, out: *mut u8) -> Bool {
    let n = if flags & GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS != 0 || name.is_null() { None } else { super::fs::str_w(name) };
    module_handle_ex(flags, n, name as usize, out)
}
unsafe extern "win64" fn GetModuleHandleExA(flags: u32, name: *const u8, out: *mut u8) -> Bool {
    let n = if flags & GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS != 0 || name.is_null() { None } else { super::fs::str_a(name) };
    module_handle_ex(flags, n, name as usize, out)
}

// ---- Fehler ----------------------------------------------------------------------------

extern "win64" fn GetLastError() -> u32 {
    teb::last_error()
}
extern "win64" fn SetLastError(v: u32) {
    teb::set_last_error(v)
}

// ---- Konsole / Dateien -----------------------------------------------------------------

/// SetStdHandle: ersetzte Standard-Handles (0 = ursprüngliches)
static STD_OVERRIDE: [std::sync::atomic::AtomicUsize; 3] =
    [std::sync::atomic::AtomicUsize::new(0), std::sync::atomic::AtomicUsize::new(0), std::sync::atomic::AtomicUsize::new(0)];

extern "win64" fn SetStdHandle(which: u32, h: usize) -> Bool {
    let i = match which as i32 {
        -10 => 0,
        -11 => 1,
        -12 => 2,
        _ => {
            teb::set_last_error(ERROR_INVALID_PARAMETER);
            return FALSE;
        }
    };
    STD_OVERRIDE[i].store(h, std::sync::atomic::Ordering::Relaxed);
    TRUE
}

extern "win64" fn GetStdHandle(which: u32) -> usize {
    let std = |i: usize| match STD_OVERRIDE[i].load(std::sync::atomic::Ordering::Relaxed) {
        0 => handles::std_handle(i),
        h => h,
    };
    match which as i32 {
        -10 => std(0),
        -11 => std(1),
        -12 => std(2),
        _ => {
            teb::set_last_error(ERROR_INVALID_PARAMETER);
            INVALID_HANDLE_VALUE
        }
    }
}

pub(super) unsafe extern "win64" fn WriteFile(h: usize, buf: *const u8, len: u32, written: *mut u32, overlapped: usize) -> Bool {
    if overlapped != 0 || super::aio::is_pipe(h) {
        return super::aio::read_write(h, true, buf as usize, len as usize, written, overlapped);
    }
    let Some(Object::Fd { fd, .. }) = handles::get(h) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    };
    let mut done = 0usize;
    while done < len as usize {
        let n = libc::write(fd, buf.add(done) as *const _, len as usize - done);
        if n < 0 {
            if last_errno() == libc::EINTR {
                continue;
            }
            teb::set_last_error(errno_to_win(last_errno()));
            if !written.is_null() {
                *written = done as u32;
            }
            return FALSE;
        }
        done += n as usize;
    }
    if !written.is_null() {
        *written = done as u32;
    }
    TRUE
}

pub(super) unsafe extern "win64" fn ReadFile(h: usize, buf: *mut u8, len: u32, read: *mut u32, overlapped: usize) -> Bool {
    if overlapped != 0 || super::aio::is_pipe(h) {
        return super::aio::read_write(h, false, buf as usize, len as usize, read, overlapped);
    }
    let Some(Object::Fd { fd, .. }) = handles::get(h) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    };
    let guard = super::procmore::Blocking::new();
    // Lesen von 0 Bytes aus einer Pipe wartet unter Windows auf Daten (libuv nutzt das als Warteruf)
    let wait_only = len == 0 && is_fifo(fd);
    loop {
        let n = if wait_only {
            let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
            let n = libc::poll(&mut p, 1, -1);
            if n > 0 && p.revents & libc::POLLIN == 0 {
                teb::set_last_error(ERROR_BROKEN_PIPE);
                return FALSE;
            }
            n.min(0) as isize
        } else {
            libc::read(fd, buf as *mut _, len as usize)
        };
        if n < 0 && last_errno() == libc::EINTR {
            if guard.cancelled() {
                teb::set_last_error(995); // ERROR_OPERATION_ABORTED
                return FALSE;
            }
            continue;
        }
        if n < 0 {
            teb::set_last_error(errno_to_win(last_errno()));
            return FALSE;
        }
        if !read.is_null() {
            *read = n as u32;
        }
        if n == 0 && len > 0 && (is_fifo(fd) || super::aio::is_unix_socket(fd)) {
            // Windows: Lesen aus einer Pipe ohne Schreiber meldet ERROR_BROKEN_PIPE
            teb::set_last_error(ERROR_BROKEN_PIPE);
            return FALSE;
        }
        return TRUE;
    }
}

fn is_fifo(fd: i32) -> bool {
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    unsafe { libc::fstat(fd, &mut st) == 0 && st.st_mode & libc::S_IFMT == libc::S_IFIFO }
}
const ERROR_BROKEN_PIPE: u32 = 109;
const ERROR_INVALID_ADDRESS: u32 = 487;

pub(super) extern "win64" fn CloseHandle(h: usize) -> Bool {
    if handles::close(h) {
        TRUE
    } else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        FALSE
    }
}

// ---- Speicher --------------------------------------------------------------------------

/// MEMORY_BASIC_INFORMATION (x64, 48 Bytes)
#[repr(C)]
pub struct MemoryBasicInformation {
    base_address: usize,
    allocation_base: usize,
    allocation_protect: u32,
    partition_id: u16,
    region_size: usize,
    state: u32,
    protect: u32,
    mem_type: u32,
}

pub(crate) unsafe extern "win64" fn VirtualQuery(addr: usize, info: *mut MemoryBasicInformation, len: usize) -> usize {
    if info.is_null() || len < std::mem::size_of::<MemoryBasicInformation>() {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    // Oberhalb des Bereichs für Programme (dort liegt unter Linux z. B. vsyscall) gibt es nichts
    // abzufragen; daran erkennen Programme beim Durchlaufen des Speichers das Ende
    const END: usize = 1 << 47;
    if addr >= END {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let r = mem::query(addr);
    info.write(MemoryBasicInformation {
        base_address: r.base,
        allocation_base: r.allocation_base,
        allocation_protect: r.allocation_protect,
        partition_id: 0,
        region_size: r.size.min(END - r.base),
        state: r.state,
        protect: r.protect,
        mem_type: r.mem_type,
    });
    std::mem::size_of::<MemoryBasicInformation>()
}

pub(super) unsafe extern "win64" fn VirtualProtect(addr: usize, len: usize, new: u32, old: *mut u32) -> Bool {
    if old.is_null() {
        teb::set_last_error(998); // ERROR_NOACCESS, wie Windows bei NULL
        return FALSE;
    }
    match mem::protect(addr, len, new) {
        Ok(o) => {
            *old = o;
            TRUE
        }
        Err(e) => {
            teb::set_last_error(mem_error(e));
            FALSE
        }
    }
}

fn mem_error(e: i32) -> u32 {
    match e {
        libc::EFAULT => ERROR_INVALID_ADDRESS,
        libc::EINVAL => ERROR_INVALID_PARAMETER,
        libc::ENOMEM => ERROR_NOT_ENOUGH_MEMORY,
        e => errno_to_win(e),
    }
}

pub(super) unsafe extern "win64" fn VirtualAlloc(addr: usize, size: usize, alloc_type: u32, protect: u32) -> usize {
    const MEM_RESET: u32 = 0x80000;
    const MEM_RESET_UNDO: u32 = 0x1000000;
    if alloc_type & (MEM_RESET | MEM_RESET_UNDO) != 0 {
        // Reiner Hinweis, der Inhalt darf erhalten bleiben. Nichts tun ist erlaubt; der Schutz
        // darf sich dabei nicht ändern.
        return mem::align_down(addr, mem::PAGE_SIZE);
    }
    let (Some(prot), true) = (mem::win_to_prot(protect), size != 0 && size < 1 << 47) else {
        teb::set_last_error(if size >= 1 << 47 { ERROR_NOT_ENOUGH_MEMORY } else { ERROR_INVALID_PARAMETER });
        return 0;
    };
    let committed = alloc_type & mem::MEM_COMMIT != 0;
    if addr != 0 && alloc_type & mem::MEM_RESERVE == 0 {
        // Commit innerhalb eines bereits reservierten Bereichs
        return match mem::commit(addr, size, protect) {
            Ok(()) => mem::align_down(addr, mem::PAGE_SIZE),
            Err(e) => {
                teb::set_last_error(mem_error(e));
                0
            }
        };
    }
    let init_prot = if committed { prot } else { libc::PROT_NONE };
    let (p, len) = if addr == 0 {
        let len = mem::align_up(size, mem::PAGE_SIZE);
        // 32-Bit-Programme: nur unter 2 GiB (D-030)
        let p = if crate::wow::active() { crate::wow::low_map(len, init_prot) } else { mem::map_aligned(len, init_prot) };
        let Some(p) = p else {
            teb::set_last_error(ERROR_NOT_ENOUGH_MEMORY);
            return 0;
        };
        (p, len)
    } else {
        // Windows rundet die Basis auf 64 KiB ab
        let at = mem::align_down(addr, mem::GRANULARITY);
        let len = mem::align_up(addr + size, mem::PAGE_SIZE) - at;
        let flags = libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_FIXED_NOREPLACE;
        let p = libc::mmap(at as *mut _, len, init_prot, flags, -1, 0);
        // Windows liefert bei belegter Adresse NULL – Speicherverwalter (z. B. FastMM) verlassen
        // sich darauf. Ältere Kernel nehmen die Adresse nur als Hinweis.
        if p == libc::MAP_FAILED || p as usize != at {
            if p != libc::MAP_FAILED {
                // SAFETY: gerade eben selbst abgebildet
                libc::munmap(p, len);
            }
            teb::set_last_error(ERROR_INVALID_ADDRESS);
            return 0;
        }
        (at, len)
    };
    if committed {
        mem::track(p, len, protect, mem::MEM_PRIVATE, p);
    } else {
        mem::track_reserved(p, len, protect);
    }
    p
}

pub(super) unsafe extern "win64" fn VirtualFree(addr: usize, size: usize, free_type: u32) -> Bool {
    const MEM_RELEASE: u32 = 0x8000;
    const MEM_DECOMMIT: u32 = 0x4000;
    if free_type & MEM_RELEASE != 0 {
        // Gesamte Allokation freigeben – nur unsere eigenen Seiten (siehe mem::tracked_extent)
        let len = if size == 0 { mem::tracked_extent(addr) } else { 0 };
        if len == 0 {
            teb::set_last_error(if size != 0 { ERROR_INVALID_PARAMETER } else { ERROR_INVALID_ADDRESS });
            return FALSE;
        }
        // Erst austragen: nach munmap kann ein anderer Thread die Adresse sofort neu bekommen
        crate::crash::freed(addr, len, "VirtualFree");
        mem::untrack(addr, len);
        // low_map vergibt ganze 64-KiB-Blöcke
        let mapped = if crate::wow::active() { mem::align_up(len, mem::GRANULARITY) } else { len };
        libc::munmap(addr as *mut _, mapped);
        TRUE
    } else if free_type & MEM_DECOMMIT != 0 {
        match mem::decommit(addr, size) {
            Ok(()) => TRUE,
            Err(e) => {
                teb::set_last_error(mem_error(e));
                FALSE
            }
        }
    } else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        FALSE
    }
}

// ---- Heap (Prozess-Heap über malloc) -----------------------------------------------------

const HEAP_ZERO_MEMORY: u32 = 0x8;

unsafe extern "win64" fn GetProcessHeap() -> usize {
    PROCESS_HEAP
}
unsafe extern "win64" fn HeapAlloc(_heap: usize, flags: u32, size: usize) -> *mut u8 {
    let p = if flags & HEAP_ZERO_MEMORY != 0 { super::heap::calloc(1, size.max(1)) } else { super::heap::malloc(size.max(1)) };
    p as *mut u8
}
unsafe extern "win64" fn HeapFree(_heap: usize, _flags: u32, p: *mut u8) -> Bool {
    super::heap::free(p);
    TRUE
}
unsafe extern "win64" fn HeapReAlloc(_heap: usize, flags: u32, p: *mut u8, size: usize) -> *mut u8 {
    let old = super::heap::size(p);
    let n = super::heap::realloc(p, size.max(1));
    if !n.is_null() && flags & HEAP_ZERO_MEMORY != 0 && size > old {
        std::ptr::write_bytes(n.add(old), 0, size - old);
    }
    n
}
unsafe extern "win64" fn HeapSize(_heap: usize, _flags: u32, p: *const u8) -> usize {
    super::heap::size(p)
}

// ---- Synchronisation -------------------------------------------------------------------
// CRITICAL_SECTION (40 Bytes): Wir legen im ersten Feld einen Zeiger auf einen rekursiven
// pthread-Mutex ab. Das Programm behandelt die Struktur als undurchsichtig.

pub(crate) unsafe fn new_recursive_mutex() -> *mut libc::pthread_mutex_t {
    let m = Box::into_raw(Box::new(std::mem::zeroed::<libc::pthread_mutex_t>()));
    let mut attr: libc::pthread_mutexattr_t = std::mem::zeroed();
    libc::pthread_mutexattr_init(&mut attr);
    libc::pthread_mutexattr_settype(&mut attr, libc::PTHREAD_MUTEX_RECURSIVE);
    libc::pthread_mutex_init(m, &attr);
    libc::pthread_mutexattr_destroy(&mut attr);
    m
}

unsafe extern "win64" fn InitializeCriticalSection(cs: *mut usize) {
    // CRITICAL_SECTION: 40 Byte (x64) bzw. 24 Byte (32 Bit); im ersten Feld unser Mutex
    std::ptr::write_bytes(cs as *mut u8, 0, if crate::wow::active() { 24 } else { 40 });
    crate::wow::put_ptr(cs as *mut u8, new_recursive_mutex() as usize);
}
unsafe extern "win64" fn InitializeCriticalSectionAndSpinCount(cs: *mut usize, _spin: u32) -> Bool {
    InitializeCriticalSection(cs);
    TRUE
}
unsafe extern "win64" fn InitializeCriticalSectionEx(cs: *mut usize, _spin: u32, _flags: u32) -> Bool {
    InitializeCriticalSection(cs);
    TRUE
}
/// Mutex einer CRITICAL_SECTION; eine nur genullte (nie initialisierte) bekommt ihn beim
/// ersten Gebrauch – Programme verlassen sich darauf öfter, als sie sollten.
unsafe fn cs_mutex(cs: *mut usize) -> *mut libc::pthread_mutex_t {
    use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
    let m = crate::wow::get_ptr(cs as *const u8);
    if m != 0 {
        return m as *mut libc::pthread_mutex_t;
    }
    let new = new_recursive_mutex();
    // SAFETY: erstes Feld der Struktur, ausgerichtet; atomar, falls zwei Threads gleichzeitig kommen
    let won = if crate::wow::active() {
        (*(cs as *const AtomicU32)).compare_exchange(0, new as u32, Ordering::AcqRel, Ordering::Acquire).is_ok()
    } else {
        (*(cs as *const AtomicUsize)).compare_exchange(0, new as usize, Ordering::AcqRel, Ordering::Acquire).is_ok()
    };
    if won {
        return new;
    }
    libc::pthread_mutex_destroy(new);
    drop(Box::from_raw(new));
    crate::wow::get_ptr(cs as *const u8) as *mut libc::pthread_mutex_t
}
unsafe extern "win64" fn EnterCriticalSection(cs: *mut usize) {
    libc::pthread_mutex_lock(cs_mutex(cs));
}
unsafe extern "win64" fn TryEnterCriticalSection(cs: *mut usize) -> Bool {
    (libc::pthread_mutex_trylock(cs_mutex(cs)) == 0) as Bool
}
pub(super) unsafe extern "win64" fn LeaveCriticalSection(cs: *mut usize) {
    libc::pthread_mutex_unlock(cs_mutex(cs));
}
unsafe extern "win64" fn DeleteCriticalSection(cs: *mut usize) {
    let m = cs_mutex(cs);
    if !m.is_null() {
        libc::pthread_mutex_destroy(m);
        drop(Box::from_raw(m));
        crate::wow::put_ptr(cs as *mut u8, 0);
    }
}

extern "win64" fn Sleep(ms: u32) {
    if ms == 0 {
        // Windows: Rest der Zeitscheibe abgeben
        unsafe { libc::sched_yield() };
        return;
    }
    std::thread::sleep(std::time::Duration::from_millis(ms as u64));
}

// ---- Thread-lokaler Speicher (TlsAlloc & Co.) --------------------------------------------

const TLS_OUT_OF_INDEXES: u32 = 0xFFFF_FFFF;
const TLS_SLOTS: usize = 1088; // wie Windows: 64 + 1024 Erweiterungsslots
static TLS_USED: Mutex<Vec<bool>> = Mutex::new(Vec::new());
thread_local! {
    static TLS_VALUES: RefCell<Vec<usize>> = RefCell::new(vec![0; TLS_SLOTS]);
}

// ---- Fiber-lokaler Speicher (FLS) -----------------------------------------------------------------
// Ohne Fibers (ConvertThreadToFiber fehlt) ist FLS pro Thread – wie unter Windows für Threads, die
// keine Fibers benutzen. Rückruffunktionen laufen beim Thread-Ende und bei FlsFree für Werte ≠ 0.

const FLS_OUT_OF_INDEXES: u32 = u32::MAX;
const FLS_SLOTS: usize = 4080; // FLS_MAXIMUM_AVAILABLE ab Windows 10
/// Belegte Slots mit Rückruf (0 = keiner)
static FLS: Mutex<Vec<Option<usize>>> = Mutex::new(Vec::new());
/// Werte je (Thread, Slot)
static FLS_VALUES: Mutex<Vec<(u32, u32, usize)>> = Mutex::new(Vec::new());

fn fls_cb(slot: u32) -> Option<usize> {
    FLS.lock().unwrap().get(slot as usize).copied().flatten()
}
fn call_fls(cb: usize, v: usize) {
    if cb != 0 && v != 0 {
        // SAFETY: Rückruf des Programms (PFLS_CALLBACK_FUNCTION(PVOID))
        unsafe { crate::wow::call_app(cb, &[v]) };
    }
}
extern "win64" fn FlsAlloc(cb: usize) -> u32 {
    let mut t = FLS.lock().unwrap();
    let i = match t.iter().position(|x| x.is_none()) {
        Some(i) => i,
        None if t.len() < FLS_SLOTS => {
            t.push(None);
            t.len() - 1
        }
        None => {
            teb::set_last_error(ERROR_NOT_ENOUGH_MEMORY);
            return FLS_OUT_OF_INDEXES;
        }
    };
    t[i] = Some(cb);
    i as u32
}
extern "win64" fn FlsFree(i: u32) -> Bool {
    let cb = {
        let mut t = FLS.lock().unwrap();
        match t.get_mut(i as usize) {
            Some(x @ Some(_)) => x.take().unwrap(),
            _ => {
                teb::set_last_error(87);
                return FALSE;
            }
        }
    };
    let vals: Vec<usize> = {
        let mut v = FLS_VALUES.lock().unwrap();
        let out = v.iter().filter(|e| e.1 == i).map(|e| e.2).collect();
        v.retain(|e| e.1 != i);
        out
    };
    for v in vals {
        call_fls(cb, v);
    }
    TRUE
}
extern "win64" fn FlsSetValue(i: u32, val: usize) -> Bool {
    if fls_cb(i).is_none() {
        teb::set_last_error(87);
        return FALSE;
    }
    let me = GetCurrentThreadId();
    let mut v = FLS_VALUES.lock().unwrap();
    v.retain(|e| !(e.0 == me && e.1 == i));
    if val != 0 {
        v.push((me, i, val));
    }
    TRUE
}
extern "win64" fn FlsGetValue(i: u32) -> usize {
    if fls_cb(i).is_none() {
        teb::set_last_error(87);
        return 0;
    }
    teb::set_last_error(0);
    let me = GetCurrentThreadId();
    FLS_VALUES.lock().unwrap().iter().find(|e| e.0 == me && e.1 == i).map_or(0, |e| e.2)
}
/// FlsGetValue2: wie FlsGetValue, ohne den letzten Fehler zu ändern
extern "win64" fn FlsGetValue2(i: u32) -> usize {
    let me = GetCurrentThreadId();
    FLS_VALUES.lock().unwrap().iter().find(|e| e.0 == me && e.1 == i).map_or(0, |e| e.2)
}
extern "win64" fn IsThreadAFiber() -> Bool {
    FALSE
}
/// Beim Thread-Ende: Rückrufe für die Werte dieses Threads
pub(crate) fn fls_thread_exit() {
    let me = GetCurrentThreadId();
    let vals: Vec<(u32, usize)> = {
        let mut v = FLS_VALUES.lock().unwrap();
        let out = v.iter().filter(|e| e.0 == me).map(|e| (e.1, e.2)).collect();
        v.retain(|e| e.0 != me);
        out
    };
    for (slot, val) in vals {
        if let Some(cb) = fls_cb(slot) {
            call_fls(cb, val);
        }
    }
}

extern "win64" fn TlsAlloc() -> u32 {
    let mut used = TLS_USED.lock().unwrap();
    if used.is_empty() {
        used.resize(TLS_SLOTS, false);
    }
    match used.iter().position(|u| !u) {
        Some(i) => {
            used[i] = true;
            TLS_VALUES.with(|v| v.borrow_mut()[i] = 0);
            i as u32
        }
        None => {
            teb::set_last_error(ERROR_NOT_ENOUGH_MEMORY);
            TLS_OUT_OF_INDEXES
        }
    }
}
extern "win64" fn TlsFree(i: u32) -> Bool {
    let mut used = TLS_USED.lock().unwrap();
    match used.get_mut(i as usize) {
        Some(u) if *u => {
            *u = false;
            TRUE
        }
        _ => {
            teb::set_last_error(ERROR_INVALID_PARAMETER);
            FALSE
        }
    }
}
extern "win64" fn TlsGetValue(i: u32) -> usize {
    match TLS_VALUES.with(|v| v.borrow().get(i as usize).copied()) {
        Some(v) => {
            teb::set_last_error(ERROR_SUCCESS);
            v
        }
        None => {
            teb::set_last_error(ERROR_INVALID_PARAMETER);
            0
        }
    }
}
extern "win64" fn TlsSetValue(i: u32, val: usize) -> Bool {
    TLS_VALUES.with(|v| match v.borrow_mut().get_mut(i as usize) {
        Some(slot) => {
            *slot = val;
            TRUE
        }
        None => {
            teb::set_last_error(ERROR_INVALID_PARAMETER);
            FALSE
        }
    })
}

// ---- Ausnahmen -------------------------------------------------------------------------

pub(crate) static UNHANDLED_FILTER: Mutex<usize> = Mutex::new(0);

/// Speichert den Filter. Hinweis: Hardware-Ausnahmen (SEH) werden noch nicht an Programme
/// zugestellt – siehe KNOWN_ISSUES.md (KI-PE-001). Der Filter wird daher derzeit nie aufgerufen.
extern "win64" fn SetUnhandledExceptionFilter(f: usize) -> usize {
    std::mem::replace(&mut *UNHANDLED_FILTER.lock().unwrap(), f)
}

// ---- Zeichensätze ------------------------------------------------------------------------
// Nocta verwendet UTF-8 als ANSI-Codepage (CP_ACP = 65001), wie Windows mit der Option
// „Beta: UTF-8 für weltweite Sprachunterstützung“. Andere Codepages: siehe KNOWN_ISSUES.

const CP_ACP: u32 = 0;
const CP_MACCP: u32 = 2;
/// ANSI-Codepage des Threads: Jeder Thread hat dieselbe
const CP_THREAD_ACP: u32 = 3;
const CP_OEMCP: u32 = 1;
const CP_UTF8: u32 = 65001;
const MB_ERR_INVALID_CHARS: u32 = 0x8;

fn codepage_supported(cp: u32) -> bool {
    matches!(cp, CP_ACP | CP_OEMCP | CP_MACCP | CP_THREAD_ACP | CP_UTF8 | 20127 /* US-ASCII */) || sbcs_decode(cp).is_some()
}

/// Windows-1252 0x80…0x9F (übrige Bytes = Latin-1). Nicht belegte Stellen (81, 8D, 8F, 90, 9D)
/// bildet Windows auf das gleichnamige Steuerzeichen ab.
const CP1252_HIGH: [u16; 32] = [
    0x20AC, 0x0081, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x008D, 0x017D, 0x008F, //
    0x0090, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x009D, 0x017E, 0x0178,
];

/// Einbyte-Codepages: Byte → UTF-16 (Programme mit Zeichenketten in Windows-1252, z. B. Delphi-
/// AnsiString-Konstanten, die ihre Codepage mitbringen)
/// Ein Byte der Codepage 1252 als UTF-16-Einheit
pub(crate) fn cp1252_char(b: u8) -> u16 {
    if (0x80..0xA0).contains(&b) {
        CP1252_HIGH[(b - 0x80) as usize]
    } else {
        b as u16
    }
}
pub(super) fn sbcs_decode(cp: u32) -> Option<fn(u8) -> u16> {
    match cp {
        1252 => Some(|b| if (0x80..0xA0).contains(&b) { CP1252_HIGH[(b - 0x80) as usize] } else { b as u16 }),
        28591 => Some(|b| b as u16),
        _ => None,
    }
}

pub(super) fn sbcs_encode(cp: u32, u: u16) -> Option<u8> {
    let dec = sbcs_decode(cp)?;
    if u < 0x80 || (u < 0x100 && dec(u as u8) == u) {
        return Some(u as u8);
    }
    (0x80..=0xFFu8).find(|&b| dec(b) == u)
}

extern "win64" fn GetACP() -> u32 {
    CP_UTF8
}
extern "win64" fn GetOEMCP() -> u32 {
    CP_UTF8
}
/// ANSI- und OEM-Codepage sind beide UTF-8 (GetACP/GetOEMCP): Umschalten ändert nichts an der
/// Umsetzung, der Zustand wird nur für AreFileApisANSI gemerkt
static FILE_APIS_OEM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
extern "win64" fn SetFileApisToOEM() {
    FILE_APIS_OEM.store(true, std::sync::atomic::Ordering::Relaxed);
}
extern "win64" fn SetFileApisToANSI() {
    FILE_APIS_OEM.store(false, std::sync::atomic::Ordering::Relaxed);
}
extern "win64" fn AreFileApisANSI() -> Bool {
    (!FILE_APIS_OEM.load(std::sync::atomic::Ordering::Relaxed)) as Bool
}
extern "win64" fn IsDBCSLeadByte(_b: u8) -> Bool {
    FALSE
}
extern "win64" fn IsDBCSLeadByteEx(_cp: u32, _b: u8) -> Bool {
    // UTF-8 ist keine DBCS-Codepage.
    FALSE
}

unsafe extern "win64" fn MultiByteToWideChar(cp: u32, flags: u32, src: *const u8, len: i32, dst: *mut u16, cap: i32) -> i32 {
    if !codepage_supported(cp) || src.is_null() || cap < 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let bytes: &[u8] = if len < 0 {
        std::slice::from_raw_parts(src, super::cstr_bytes(src).len() + 1)
    } else {
        std::slice::from_raw_parts(src, len as usize)
    };
    if let Some(dec) = sbcs_decode(cp) {
        if cap == 0 {
            return bytes.len() as i32;
        }
        if bytes.len() > cap as usize {
            teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
            return 0;
        }
        for (k, &b) in bytes.iter().enumerate() {
            *dst.add(k) = dec(b);
        }
        return bytes.len() as i32;
    }
    let text = match std::str::from_utf8(bytes) {
        Ok(s) => std::borrow::Cow::Borrowed(s),
        Err(_) if flags & MB_ERR_INVALID_CHARS != 0 => {
            teb::set_last_error(ERROR_NO_UNICODE_TRANSLATION);
            return 0;
        }
        Err(_) => String::from_utf8_lossy(bytes),
    };
    let units: Vec<u16> = text.encode_utf16().collect();
    if cap == 0 {
        return units.len() as i32;
    }
    if units.len() > cap as usize {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    std::ptr::copy_nonoverlapping(units.as_ptr(), dst, units.len());
    units.len() as i32
}

unsafe extern "win64" fn WideCharToMultiByte(
    cp: u32,
    _flags: u32,
    src: *const u16,
    len: i32,
    dst: *mut u8,
    cap: i32,
    default_char: *const u8,
    used_default: *mut Bool,
) -> i32 {
    if !codepage_supported(cp) || src.is_null() || cap < 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let n = if len < 0 { super::wstr_len(src) + 1 } else { len as usize };
    let units = std::slice::from_raw_parts(src, n);
    if sbcs_decode(cp).is_some() {
        // Nicht darstellbare Zeichen → Ersatzzeichen (lpDefaultChar bzw. '?')
        let fallback = if default_char.is_null() { b'?' } else { *default_char };
        let mut used = false;
        let out: Vec<u8> = units
            .iter()
            .map(|&u| {
                sbcs_encode(cp, u).unwrap_or_else(|| {
                    used = true;
                    fallback
                })
            })
            .collect();
        if !used_default.is_null() {
            *used_default = used as Bool;
        }
        if cap == 0 {
            return out.len() as i32;
        }
        if out.len() > cap as usize {
            teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
            return 0;
        }
        std::ptr::copy_nonoverlapping(out.as_ptr(), dst, out.len());
        return out.len() as i32;
    }
    let s = String::from_utf16_lossy(units);
    if !used_default.is_null() {
        *used_default = FALSE;
    }
    let b = s.as_bytes();
    if cap == 0 {
        return b.len() as i32;
    }
    if b.len() > cap as usize {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    std::ptr::copy_nonoverlapping(b.as_ptr(), dst, b.len());
    b.len() as i32
}

// ---- Zeit ------------------------------------------------------------------------------

unsafe extern "win64" fn QueryPerformanceCounter(out: *mut i64) -> Bool {
    let mut ts: libc::timespec = std::mem::zeroed();
    libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts);
    out.write_unaligned(ts.tv_sec * 1_000_000_000 + ts.tv_nsec);
    TRUE
}
pub(super) unsafe extern "win64" fn QueryPerformanceFrequency(out: *mut i64) -> Bool {
    out.write_unaligned(1_000_000_000);
    TRUE
}
pub(super) extern "win64" fn GetTickCount() -> u32 {
    GetTickCount64() as u32
}
extern "win64" fn GetTickCount64() -> u64 {
    let mut ts: libc::timespec = unsafe { std::mem::zeroed() };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as u64 * 1000 + ts.tv_nsec as u64 / 1_000_000
}
/// FILETIME: 100-ns-Intervalle seit 1601-01-01.
unsafe extern "win64" fn GetSystemTimeAsFileTime(out: *mut u64) {
    let mut ts: libc::timespec = std::mem::zeroed();
    libc::clock_gettime(libc::CLOCK_REALTIME, &mut ts);
    const EPOCH_DIFF: u64 = 116_444_736_000_000_000;
    out.write_unaligned(EPOCH_DIFF + ts.tv_sec as u64 * 10_000_000 + ts.tv_nsec as u64 / 100);
}
/// Gleiche Uhr; CLOCK_REALTIME ist ohnehin auf 100 ns genau
unsafe extern "win64" fn GetSystemTimePreciseAsFileTime(out: *mut u64) {
    GetSystemTimeAsFileTime(out)
}

pub fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        ExitProcess,
        GetCurrentProcessId,
        GetCurrentThreadId,
        SetFileApisToOEM,
        SetFileApisToANSI,
        AreFileApisANSI,
        GetCurrentProcess,
        GetCurrentThread,
        GetCommandLineA,
        GetCommandLineW,
        GetModuleHandleA,
        GetModuleHandleW,
        GetModuleHandleExA,
        GetModuleHandleExW,
        GetLastError,
        SetLastError,
        GetStdHandle,
        SetStdHandle,
        WriteFile,
        ReadFile,
        CloseHandle,
        VirtualQuery,
        VirtualProtect,
        VirtualAlloc,
        VirtualFree,
        GetProcessHeap,
        HeapAlloc,
        HeapFree,
        HeapReAlloc,
        HeapSize,
        InitializeCriticalSection,
        InitializeCriticalSectionAndSpinCount,
        InitializeCriticalSectionEx,
        EnterCriticalSection,
        TryEnterCriticalSection,
        LeaveCriticalSection,
        DeleteCriticalSection,
        Sleep,
        IsProcessorFeaturePresent,
        IsDebuggerPresent,
        InitializeSListHead,
        InterlockedPushEntrySList,
        InterlockedPopEntrySList,
        InterlockedFlushSList,
        InterlockedIncrement,
        IsBadReadPtr,
        IsBadWritePtr,
        IsBadCodePtr,
        IsBadStringPtrA,
        IsBadStringPtrW,
        InterlockedDecrement,
        InterlockedExchange,
        InterlockedExchangeAdd,
        InterlockedCompareExchange,
        QueryDepthSList,
        InterlockedPushListSListEx,
        TlsAlloc,
        FlsAlloc,
        FlsFree,
        FlsSetValue,
        FlsGetValue,
        FlsGetValue2,
        IsThreadAFiber,
        TlsFree,
        TlsGetValue,
        TlsSetValue,
        SetUnhandledExceptionFilter,
        GetACP,
        GetOEMCP,
        IsDBCSLeadByte,
        IsDBCSLeadByteEx,
        MultiByteToWideChar,
        WideCharToMultiByte,
        QueryPerformanceCounter,
        QueryPerformanceFrequency,
        GetTickCount,
        GetTickCount64,
        GetSystemTimeAsFileTime,
        GetSystemTimePreciseAsFileTime,
    ]
}

pub(crate) unsafe fn init_critical_section(cs: *mut usize) {
    InitializeCriticalSection(cs)
}
