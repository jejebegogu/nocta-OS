//! Thread Environment Block (TEB) und Process Environment Block (PEB).
//!
//! Von Windows-Compilern erzeugter Code liest den TEB über das GS-Segment
//! (`gs:[0x30]` = TEB-Selbstzeiger, `gs:[0x58]` = TLS-Array, `gs:[0x60]` = PEB).
//! Rust/glibc verwenden auf x86-64-Linux nur FS, daher kann GS pro Thread auf unseren TEB
//! zeigen (`arch_prctl(ARCH_SET_GS)`).
//! Offsets nach der öffentlich dokumentierten NT_TIB-Struktur (winnt.h) und den
//! dokumentierten Feldern von TEB/PEB (winternl.h).

pub const TEB_SIZE: usize = 0x2000;
pub const PEB_SIZE: usize = 0x1000;

pub const TEB_STACK_BASE: usize = 0x08;
pub const TEB_STACK_LIMIT: usize = 0x10;
pub const TEB_SELF: usize = 0x30;
pub const TEB_PROCESS_ID: usize = 0x40;
pub const TEB_THREAD_ID: usize = 0x48;
pub const TEB_TLS_POINTER: usize = 0x58;
pub const TEB_PEB: usize = 0x60;
pub const TEB_LAST_ERROR: usize = 0x68;

pub const PEB_BEING_DEBUGGED: usize = 0x02;
pub const PEB_IMAGE_BASE: usize = 0x10;
pub const PEB_PROCESS_HEAP: usize = 0x30;

const ARCH_SET_GS: i32 = 0x1001;
const ARCH_GET_GS: i32 = 0x1004;

static PEB: std::sync::OnceLock<usize> = std::sync::OnceLock::new();

/// Adresse des PEB (0, solange noch keiner angelegt ist)
pub fn peb() -> usize {
    PEB.get().copied().unwrap_or(0)
}

fn zeroed_block(size: usize) -> usize {
    // Bewusst nie freigegeben: lebt so lange wie der Prozess/Thread.
    let v = vec![0u8; size].into_boxed_slice();
    Box::leak(v).as_mut_ptr() as usize
}

/// Legt den (einen) PEB des Prozesses an.
pub fn init_peb(image_base: usize) -> usize {
    *PEB.get_or_init(|| {
        let peb = zeroed_block(PEB_SIZE);
        unsafe {
            *((peb + PEB_IMAGE_BASE) as *mut usize) = image_base;
            // Prozess-Heap: ein von 0 verschiedener Pseudo-Handle, den HeapAlloc erkennt.
            *((peb + PEB_PROCESS_HEAP) as *mut usize) = crate::win::kernel32::PROCESS_HEAP;
            // ProcessParameters @0x20 → RTL_USER_PROCESS_PARAMETERS in derselben Seite (@0x800):
            // MaximumLength/Length, Flags = PROCESS_PARAMS_FLAG_NORMALIZED (die MSVC-Laufzeit liest Flags)
            let pp = peb + 0x800;
            *((peb + 0x20) as *mut usize) = pp;
            *(pp as *mut u32) = 0x400;
            *((pp + 4) as *mut u32) = 0x400;
            *((pp + 8) as *mut u32) = 1;
            // LoaderLock @0x110 → RTL_CRITICAL_SECTION in derselben Seite
            *((peb + 0x110) as *mut usize) = peb + 0xE00;
            init_loader_lock(peb + 0xE00);
        }
        peb
    })
}

/// PEB.LoaderLock als RTL_CRITICAL_SECTION. Chromiums Absturzmelder liest daraus, ob der Thread
/// gerade in einer DllMain steckt. Die Sperre selbst nehmen nur wir; Programme lesen den Besitzer.
static LOADER_LOCK: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// # Safety
/// `at` zeigt auf genullten, beschreibbaren Speicher von mindestens 40 Byte.
pub unsafe fn init_loader_lock(at: usize) {
    // LockCount steht hinter dem Zeiger DebugInfo; -1 heißt frei
    ((at + crate::wow::ptr_size()) as *mut i32).write_unaligned(-1);
    LOADER_LOCK.store(at, std::sync::atomic::Ordering::SeqCst);
}

/// Trägt den Besitzer der Ladesperre ein (0 = niemand) und liefert den vorigen
pub fn set_loader_lock_owner(thread: usize) -> usize {
    let at = LOADER_LOCK.load(std::sync::atomic::Ordering::SeqCst);
    if at == 0 {
        return 0;
    }
    // OwningThread steht hinter DebugInfo, LockCount und RecursionCount
    let ps = crate::wow::ptr_size();
    let field = (at + ps + 8) as *mut u8;
    // SAFETY: eigene RTL_CRITICAL_SECTION in der Seite des PEB, Feld in Zeigergröße
    unsafe {
        let old = crate::wow::get_ptr(field);
        crate::wow::put_ptr(field, thread);
        ((at + ps) as *mut i32).write_unaligned(if thread == 0 { -1 } else { -2 });
        ((at + ps + 4) as *mut i32).write_unaligned((thread != 0) as i32);
        old
    }
}

/// Liefert den TEB des aktuellen Threads (0, falls keiner gesetzt ist).
pub fn current_teb() -> usize {
    let mut gs: usize = 0;
    unsafe {
        libc::syscall(libc::SYS_arch_prctl, ARCH_GET_GS, &mut gs as *mut usize);
    }
    gs
}

/// Legt einen TEB für den aktuellen Thread an und setzt GS darauf.
pub fn init_thread(tls_array: usize) -> std::io::Result<usize> {
    let peb = *PEB.get().expect("init_peb muss vor init_thread laufen");
    let teb = zeroed_block(TEB_SIZE);
    let (stack_lo, stack_hi) = current_stack();
    unsafe {
        let w = |off: usize, v: usize| *((teb + off) as *mut usize) = v;
        w(TEB_STACK_BASE, stack_hi);
        w(TEB_STACK_LIMIT, stack_lo);
        w(TEB_SELF, teb);
        w(TEB_PROCESS_ID, libc::getpid() as usize);
        w(TEB_THREAD_ID, libc::gettid() as usize);
        w(TEB_TLS_POINTER, tls_array);
        w(TEB_PEB, peb);
        let rc = libc::syscall(libc::SYS_arch_prctl, ARCH_SET_GS, teb);
        if rc != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(teb)
}

/// Threadende: das TLS-Array dieses Threads aus der Liste der lebenden nehmen
pub fn retire_tls() {
    let array = match crate::wow::thread_if_any() {
        // SAFETY: TEB32 des Threads, ThreadLocalStoragePointer @0x2C
        Some(t) => unsafe { ((t.teb + 0x2C) as *const u32).read_unaligned() as usize },
        None => match current_teb() {
            0 => 0,
            // SAFETY: eigener TEB
            teb => unsafe { *((teb + TEB_TLS_POINTER) as *const usize) },
        },
    };
    if array != 0 {
        crate::modules::retire_tls_array(array);
    }
}

/// Stack-Grenzen des aktuellen Threads (niedrig, hoch).
fn current_stack() -> (usize, usize) {
    unsafe {
        let mut attr: libc::pthread_attr_t = std::mem::zeroed();
        if libc::pthread_getattr_np(libc::pthread_self(), &mut attr) != 0 {
            return (0, 0);
        }
        let mut addr: *mut libc::c_void = std::ptr::null_mut();
        let mut size: usize = 0;
        libc::pthread_attr_getstack(&attr, &mut addr, &mut size);
        libc::pthread_attr_destroy(&mut attr);
        (addr as usize, addr as usize + size)
    }
}

/// Feld LastErrorValue: 32-Bit-Programme lesen und schreiben es über FS:[0x34] auch selbst (Go),
/// deshalb liegt es dort im TEB32
fn last_error_field() -> Option<*mut u32> {
    if let Some(t) = crate::wow::thread_if_any() {
        return Some((t.teb as usize + 0x34) as *mut u32);
    }
    let teb = current_teb();
    (teb != 0).then(|| (teb + TEB_LAST_ERROR) as *mut u32)
}

/// Letzter Fehlerwert im TEB (wie `GetLastError`), falls ein TEB existiert.
pub fn last_error() -> u32 {
    // SAFETY: Feld im TEB des laufenden Threads
    last_error_field().map_or(0, |p| unsafe { *p })
}

pub fn set_last_error(v: u32) {
    if let Some(p) = last_error_field() {
        // SAFETY: wie oben
        unsafe { *p = v }
    }
}
