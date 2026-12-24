//! KUSER_SHARED_DATA: die Seite bei 0x7FFE0000, aus der Programme Uhrzeit, Windows-Version und
//! Prozessorfähigkeiten ohne Funktionsaufruf lesen. Programme in der Sprache Go tun das immer.
//!
//! Quelle: Microsoft-Dokumentation „KUSER_SHARED_DATA“ (ntddk.h) mit der Reihenfolge der Felder.
//!
//! Die Seite ist anfangs nur reserviert. Der erste Zugriff löst einen Seitenfehler aus, erst dann
//! wird sie gefüllt und ein Thread stellt die Uhren nach. Wer sie nicht braucht, zahlt also nichts.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

const ADDRESS: usize = 0x7FFE_0000;
const SIZE: usize = 0x1000;

const TICK_COUNT_MULTIPLIER: usize = 0x04;
const INTERRUPT_TIME: usize = 0x08;
const SYSTEM_TIME: usize = 0x14;
const NT_SYSTEM_ROOT: usize = 0x30;
const NT_BUILD_NUMBER: usize = 0x260;
const NT_PRODUCT_TYPE: usize = 0x264;
const PRODUCT_TYPE_IS_VALID: usize = 0x268;
const NATIVE_ARCHITECTURE: usize = 0x26A;
const NT_MAJOR_VERSION: usize = 0x26C;
const NT_MINOR_VERSION: usize = 0x270;
const PROCESSOR_FEATURES: usize = 0x274;
const QPC_FREQUENCY: usize = 0x300;
const TICK_COUNT: usize = 0x320;

/// Takt der Uhr wie unter Windows: 64-mal je Sekunde, nach timeBeginPeriod jede Millisekunde
const SLOW: Duration = Duration::from_micros(15_625);
const FAST: Duration = Duration::from_millis(1);

/// Beschreibbare zweite Abbildung derselben Seite (0: noch nicht angelegt)
static WRITABLE: AtomicUsize = AtomicUsize::new(0);
/// Offene Aufrufe von timeBeginPeriod
static PERIODS: AtomicU32 = AtomicU32::new(0);
static WAKE: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

/// Hält die Adresse frei, damit dort weder Programm noch Bibliothek landet
pub fn reserve() {
    // SAFETY: MAP_FIXED_NOREPLACE überschreibt nichts, was dort schon liegt.
    let p = unsafe {
        libc::mmap(
            ADDRESS as *mut _,
            SIZE,
            libc::PROT_NONE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE | libc::MAP_FIXED_NOREPLACE,
            -1,
            0,
        )
    };
    RESERVED.store((p as usize == ADDRESS) as u32, Ordering::Relaxed);
}
static RESERVED: AtomicU32 = AtomicU32::new(0);

/// Aus dem Signalhandler: legt die Seite beim ersten Zugriff an. false, wenn der Fehler nicht
/// von ihr kommt (oder ein Programm hineinschreiben wollte, denn sie ist nur lesbar).
pub(super) fn on_fault(address: u64) -> bool {
    if !(ADDRESS..ADDRESS + SIZE).contains(&(address as usize)) || RESERVED.load(Ordering::Relaxed) == 0 {
        return false;
    }
    static START: Mutex<()> = Mutex::new(());
    let _guard = START.lock().unwrap();
    if WRITABLE.load(Ordering::Acquire) != 0 {
        // Ein anderer Thread war schneller: nochmal lesen. Steht die Seite schon länger, war es
        // ein Schreibzugriff, und der gehört als Zugriffsverletzung zum Programm.
        thread_local!(static RETRIED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
        return !RETRIED.replace(true);
    }
    create()
}

fn create() -> bool {
    // SAFETY: eigene Speicherdatei; die feste Adresse hat `reserve` für uns belegt.
    unsafe {
        let fd = libc::memfd_create(c"nocta-shared-data".as_ptr(), libc::MFD_CLOEXEC);
        if fd < 0 || libc::ftruncate(fd, SIZE as i64) != 0 {
            return false;
        }
        let w = libc::mmap(std::ptr::null_mut(), SIZE, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd, 0);
        if w == libc::MAP_FAILED {
            libc::close(fd);
            return false;
        }
        fill(w as *mut u8);
        tick(w as *mut u8);
        let r = libc::mmap(ADDRESS as *mut _, SIZE, libc::PROT_READ, libc::MAP_SHARED | libc::MAP_FIXED, fd, 0);
        libc::close(fd);
        if r == libc::MAP_FAILED {
            return false;
        }
        WRITABLE.store(w as usize, Ordering::Release);
    }
    std::thread::Builder::new().name("nocta-uhr".into()).stack_size(64 * 1024).spawn(run).is_ok()
}

/// Felder, die sich nie ändern
unsafe fn fill(p: *mut u8) {
    let (major, minor, build) = super::sysinfo::VERSION;
    let put = |o: usize, v: u32| (p.add(o) as *mut u32).write_unaligned(v);
    // Millisekunden = TickCount × Faktor / 2^24; der Zähler läuft hier schon in Millisekunden
    put(TICK_COUNT_MULTIPLIER, 1 << 24);
    for (i, c) in "C:\\Windows".encode_utf16().enumerate() {
        (p.add(NT_SYSTEM_ROOT + 2 * i) as *mut u16).write_unaligned(c);
    }
    put(NT_BUILD_NUMBER, build);
    put(NT_PRODUCT_TYPE, 1); // NtProductWinNt: Arbeitsplatzrechner
    *p.add(PRODUCT_TYPE_IS_VALID) = 1;
    (p.add(NATIVE_ARCHITECTURE) as *mut u16).write_unaligned(9); // PROCESSOR_ARCHITECTURE_AMD64
    put(NT_MAJOR_VERSION, major);
    put(NT_MINOR_VERSION, minor);
    for i in 0..64 {
        *p.add(PROCESSOR_FEATURES + i as usize) = super::kernel32::IsProcessorFeaturePresent(i) as u8;
    }
    let mut hz = 0i64;
    super::kernel32::QueryPerformanceFrequency(&mut hz);
    (p.add(QPC_FREQUENCY) as *mut i64).write_unaligned(hz);
}

/// Stellt die Uhren nach. Dieselben Quellen wie GetTickCount64 und GetSystemTimeAsFileTime.
unsafe fn tick(p: *mut u8) {
    let mut t: libc::timespec = std::mem::zeroed();
    libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t);
    let interrupt = t.tv_sec as u64 * 10_000_000 + t.tv_nsec as u64 / 100;
    put_time(p.add(INTERRUPT_TIME), interrupt);
    put_time(p.add(TICK_COUNT), interrupt / 10_000);
    put_time(p.add(SYSTEM_TIME), super::fs::now_filetime());
}

/// KSYSTEM_TIME {LowPart, High1Time, High2Time}: Leser vergleichen High1 mit High2, um eine halb
/// geschriebene Zeit zu erkennen. High2 kommt deshalb zuerst, Low und High1 in einem Zug.
unsafe fn put_time(p: *mut u8, v: u64) {
    // SAFETY: p liegt in unserer Seite; ein 8-Byte-Schreibzugriff innerhalb einer Cachezeile ist
    // auf x86-64 unteilbar, auch wenn er nur auf 4 Byte ausgerichtet ist (Intel SDM 3A, 9.1.1).
    std::arch::asm!(
        "mov dword ptr [{p} + 8], {high:e}",
        "mov qword ptr [{p}], {v}",
        p = in(reg) p,
        high = in(reg) v >> 32,
        v = in(reg) v,
        options(nostack, preserves_flags)
    );
}

fn run() {
    // SAFETY: Signale des Programms gehören nicht in diesen Thread.
    unsafe {
        let mut all: libc::sigset_t = std::mem::zeroed();
        libc::sigfillset(&mut all);
        libc::pthread_sigmask(libc::SIG_BLOCK, &all, std::ptr::null_mut());
    }
    let p = WRITABLE.load(Ordering::Acquire) as *mut u8;
    let mut guard = WAKE.0.lock().unwrap();
    loop {
        // SAFETY: Die Abbildung bleibt bis zum Prozessende; geschrieben wird nur unter der Sperre.
        unsafe { tick(p) };
        let pause = if PERIODS.load(Ordering::Relaxed) > 0 { FAST } else { SLOW };
        guard = WAKE.1.wait_timeout(guard, pause).unwrap().0;
    }
}

/// timeBeginPeriod/timeEndPeriod: Solange jemand einen feinen Takt will, läuft die Uhr schneller
pub(super) fn set_period(begin: bool) {
    let change = |n: u32| if begin { n.checked_add(1) } else { n.checked_sub(1) };
    let before = PERIODS.fetch_update(Ordering::Relaxed, Ordering::Relaxed, change);
    if begin && before == Ok(0) && WRITABLE.load(Ordering::Relaxed) != 0 {
        let _guard = WAKE.0.lock().unwrap();
        WAKE.1.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_shows_running_clocks() {
        reserve();
        assert!(!on_fault(0x7FFD_FFFF) && !on_fault(0x7FFE_1000));
        assert!(on_fault(ADDRESS as u64 + 8));
        // SAFETY: Seite ist jetzt lesbar
        let time = |o: usize| unsafe { ((ADDRESS + o) as *const u64).read_volatile() };
        let word = |o: usize| unsafe { ((ADDRESS + o) as *const u32).read_volatile() };
        let (a, wall) = (time(INTERRUPT_TIME), unsafe { ((ADDRESS + SYSTEM_TIME) as *const u64).read_unaligned() });
        assert!(crate::win::fs::now_filetime().abs_diff(wall) < 10_000_000);
        set_period(true);
        std::thread::sleep(Duration::from_millis(60));
        set_period(false);
        assert!(time(INTERRUPT_TIME) - a >= 300_000, "Uhr steht");
        assert_eq!(word(INTERRUPT_TIME + 4), word(INTERRUPT_TIME + 8));
        assert_eq!((word(NT_MAJOR_VERSION), word(NT_BUILD_NUMBER)), (10, 19045));
    }
}
