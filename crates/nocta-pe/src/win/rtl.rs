#![allow(non_snake_case)]
//! Hilfen aus ntdll: einmalige Initialisierung, schlanke Sperren, Speicher und Bitfelder unter ihren Rtl-Namen.
//!
//! Quellen: Microsoft-Dokumentation „RtlRunOnceBeginInitialize“, „RtlRunOnceComplete“, „RtlRunOnceExecuteOnce“,
//! „RtlFindNextForwardRunClear“, „RtlNumberOfSetBits“, „RTL_BITMAP“, „RtlAllocateHeap“ und „RtlUpcaseUnicodeChar“.

use super::{crtmath, heap, kernelx, sync};
use crate::wow;

unsafe extern "win64" fn RtlRunOnceInitialize(once: *mut u8) {
    kernelx::InitOnceInitialize(once);
}
unsafe extern "win64" fn RtlRunOnceBeginInitialize(once: *mut u8, flags: u32, ctx: *mut u8) -> u32 {
    kernelx::once_begin(once, flags, ctx)
}
unsafe extern "win64" fn RtlRunOnceComplete(once: *mut u8, flags: u32, ctx: usize) -> u32 {
    kernelx::once_complete(once, flags, ctx)
}
unsafe extern "win64" fn RtlRunOnceExecuteOnce(once: *mut u8, f: usize, param: usize, ctx: *mut u8) -> u32 {
    match kernelx::InitOnceExecuteOnce(once, f, param, ctx) {
        0 => 0xC000_0001, // STATUS_UNSUCCESSFUL
        _ => 0,
    }
}

unsafe extern "win64" fn RtlInitializeSRWLock(l: *mut usize) {
    sync::InitializeSRWLock(l);
}
unsafe extern "win64" fn RtlAcquireSRWLockExclusive(l: *mut usize) {
    sync::AcquireSRWLockExclusive(l);
}
unsafe extern "win64" fn RtlAcquireSRWLockShared(l: *mut usize) {
    sync::AcquireSRWLockShared(l);
}
unsafe extern "win64" fn RtlReleaseSRWLockExclusive(l: *mut usize) {
    sync::ReleaseSRWLockExclusive(l);
}
unsafe extern "win64" fn RtlReleaseSRWLockShared(l: *mut usize) {
    sync::ReleaseSRWLockShared(l);
}

/// Alle Heaps eines Programms sind ein und derselbe, wie bei HeapAlloc
unsafe extern "win64" fn RtlAllocateHeap(_heap: usize, flags: u32, size: usize) -> *mut u8 {
    if flags & 8 != 0 {
        heap::calloc(1, size.max(1))
    } else {
        heap::malloc(size.max(1))
    }
}
unsafe extern "win64" fn RtlFreeHeap(_heap: usize, _flags: u32, p: *mut u8) -> u8 {
    heap::free(p);
    1
}
extern "win64" fn RtlUpcaseUnicodeChar(c: u16) -> u16 {
    crtmath::towupper(c)
}

// ---- Bitfelder (RTL_BITMAP: SizeOfBitMap, dann der Zeiger auf die Bits) ---------------------------

unsafe extern "win64" fn RtlInitializeBitMap(map: *mut u8, bits: usize, size: u32) {
    (map as *mut u32).write_unaligned(size);
    wow::put_ptr(map.add(wow::ptr_size()), bits);
}
unsafe fn bits<'a>(map: *const u8) -> (&'a [u8], usize) {
    let n = (map as *const u32).read_unaligned() as usize;
    match wow::get_ptr(map.add(wow::ptr_size())) {
        0 => (&[], 0),
        p => (std::slice::from_raw_parts(p as *const u8, n.div_ceil(32) * 4), n),
    }
}
fn is_set(b: &[u8], i: usize) -> bool {
    b[i / 8] >> (i % 8) & 1 != 0
}
fn next_clear_run(b: &[u8], n: usize, from: usize) -> Option<(usize, usize)> {
    let start = (from..n).find(|&i| !is_set(b, i))?;
    let end = (start..n).find(|&i| is_set(b, i)).unwrap_or(n);
    Some((start, end - start))
}
unsafe extern "win64" fn RtlFindNextForwardRunClear(map: *const u8, from: u32, start: *mut u32) -> u32 {
    let (b, n) = bits(map);
    match next_clear_run(b, n, from as usize) {
        Some((at, len)) => {
            start.write_unaligned(at as u32);
            len as u32
        }
        None => 0,
    }
}
fn count_set(b: &[u8], n: usize) -> u32 {
    let whole: u32 = b[..n / 8].iter().map(|x| x.count_ones()).sum();
    whole + (n / 8 * 8..n).filter(|&i| is_set(b, i)).count() as u32
}
unsafe extern "win64" fn RtlNumberOfSetBits(map: *const u8) -> u32 {
    let (b, n) = bits(map);
    count_set(b, n)
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        RtlAcquireSRWLockExclusive,
        RtlAcquireSRWLockShared,
        RtlAllocateHeap,
        RtlFindNextForwardRunClear,
        RtlFreeHeap,
        RtlInitializeBitMap,
        RtlInitializeSRWLock,
        RtlNumberOfSetBits,
        RtlReleaseSRWLockExclusive,
        RtlReleaseSRWLockShared,
        RtlRunOnceBeginInitialize,
        RtlRunOnceComplete,
        RtlRunOnceExecuteOnce,
        RtlRunOnceInitialize,
        RtlUpcaseUnicodeChar,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_of_clear_bits() {
        // Bits 0–3 und 10 gesetzt, 20 Bits insgesamt; dahinter Müll, der nicht zählt
        let b = [0x0F, 0x04, 0xF0, 0xFF];
        assert_eq!(next_clear_run(&b, 20, 0), Some((4, 6)));
        assert_eq!(next_clear_run(&b, 20, 6), Some((6, 4)));
        assert_eq!(next_clear_run(&b, 20, 10), Some((11, 9)));
        assert_eq!(next_clear_run(&b, 20, 20), None);
        assert_eq!(count_set(&b, 20), 5);
    }
}
