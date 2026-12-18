//! C-Speicher für Windows-Programme (malloc/HeapAlloc/GlobalAlloc/CoTaskMemAlloc …).
//!
//! Über den Rust-Allokator statt glibc-malloc, damit 32-Bit-Programme (D-030) Speicher unter
//! 2 GiB bekommen. Vor jedem Block stehen 16 Byte mit seiner Größe (für realloc/_msize/HeapSize).

use std::alloc::{alloc, alloc_zeroed, dealloc, Layout};

const HDR: usize = 16;

fn layout(n: usize) -> Option<Layout> {
    Layout::from_size_align(n.checked_add(HDR)?, 16).ok()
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
