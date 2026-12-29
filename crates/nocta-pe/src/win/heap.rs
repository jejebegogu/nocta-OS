//! C-Speicher für Windows-Programme (malloc/HeapAlloc/GlobalAlloc/CoTaskMemAlloc …).
//!
//! Über den Rust-Allokator statt glibc-malloc, damit 32-Bit-Programme (D-030) Speicher unter
//! 2 GiB bekommen. Vor jedem Block stehen 16 Byte mit seiner Größe (für realloc/_msize/HeapSize).

use std::alloc::{alloc, alloc_zeroed, dealloc, Layout};

const HDR: usize = 16;
/// Prüfmodus (NOCTA_PE_HEAPCHECK=1): Kennung im Kopf und Schutzbytes hinter jedem Block, beim
/// Freigeben geprüft – findet Überläufe und doppeltes Freigeben in Programmen und in nocta-pe.
const GUARD: usize = 32;
const MAGIC_LIVE: usize = 0x4E6F_6374_614C_6976;
const MAGIC_DEAD: usize = 0x4E6F_6374_6146_7265;

fn checking() -> bool {
    static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *C.get_or_init(|| std::env::var_os("NOCTA_PE_HEAPCHECK").is_some())
}

fn layout(n: usize) -> Option<Layout> {
    let extra = if checking() { GUARD } else { 0 };
    Layout::from_size_align(n.checked_add(HDR + extra)?, 16).ok()
}

/// # Safety
/// Rückgabe mit [`free`] freigeben.
pub unsafe fn malloc(n: usize) -> *mut u8 {
    raw(n, false)
}
/// # Safety
/// Rückgabe mit [`free`] freigeben.
pub unsafe fn calloc(count: usize, size: usize) -> *mut u8 {
    match count.checked_mul(size) {
        Some(n) => raw(n, true),
        None => std::ptr::null_mut(),
    }
}
unsafe fn raw(n: usize, zero: bool) -> *mut u8 {
    let Some(l) = layout(n) else { return std::ptr::null_mut() };
    let p = if zero { alloc_zeroed(l) } else { alloc(l) };
    if p.is_null() {
        return p;
    }
    (p as *mut usize).write(n);
    if checking() {
        (p as *mut usize).add(1).write(MAGIC_LIVE);
        std::ptr::write_bytes(p.add(HDR + n), 0xFD, GUARD);
    }
    p.add(HDR)
}
/// # Safety
/// `p` aus [`malloc`]/[`calloc`]/[`realloc`] oder null.
pub unsafe fn free(p: *mut u8) {
    if p.is_null() {
        return;
    }
    let base = p.sub(HDR);
    let n = (base as *const usize).read();
    // So große Blöcke gibt der Allokator sofort ans System zurück
    if n >= 128 << 10 {
        crate::crash::freed(base as usize, n + HDR, "HeapFree");
    }
    if checking() {
        let magic = (base as *const usize).add(1).read();
        if magic != MAGIC_LIVE {
            eprintln!("nocta-pe/heap: Block {p:p} ungültig oder doppelt freigegeben (Kennung {magic:#x})");
            eprintln!("{}", std::backtrace::Backtrace::force_capture());
            return;
        }
        let g = std::slice::from_raw_parts(p.add(n), GUARD);
        if let Some(i) = g.iter().position(|b| *b != 0xFD) {
            eprintln!("nocta-pe/heap: Überlauf hinter Block {p:p} (Größe {n}) ab Byte {i}: {:02x?}", &g[i..(i + 8).min(GUARD)]);
        }
        (base as *mut usize).add(1).write(MAGIC_DEAD);
    }
    dealloc(base, layout(n).unwrap());
}
/// # Safety
/// `p` aus [`malloc`] oder null.
pub unsafe fn size(p: *const u8) -> usize {
    if p.is_null() {
        0
    } else {
        (p.sub(HDR) as *const usize).read()
    }
}
/// # Safety
/// `p` aus [`malloc`] oder null.
pub unsafe fn realloc(p: *mut u8, n: usize) -> *mut u8 {
    if p.is_null() {
        return malloc(n);
    }
    let old = size(p);
    let q = malloc(n);
    if !q.is_null() {
        std::ptr::copy_nonoverlapping(p, q, old.min(n));
        free(p);
    }
    q
}
/// # Safety
/// `s` ist eine C-Zeichenkette.
pub unsafe fn strdup(s: *const u8) -> *mut u8 {
    let n = super::cstr_bytes(s).len();
    let p = malloc(n + 1);
    if !p.is_null() {
        std::ptr::copy_nonoverlapping(s, p, n + 1);
    }
    p
}
