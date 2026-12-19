//! Puffer für Benachrichtigungen (WM_NOTIFY) und Hilfsstrukturen der Steuerelemente.
//!
//! Die Fensterverwaltung arbeitet immer mit den 64-Bit-Strukturen (D-030); für
//! 32-Bit-Programme setzt `wow32::call_proc` sie an der Grenze um. Die Puffer liegen trotzdem
//! auf dem Heap des Programms (unter 2 GiB), damit Zeiger darauf (z. B. Textpuffer in
//! LVN_GETDISPINFO) auch für 32-Bit-Code gültig sind.

use super::super::heap;

/// Größe von NMHDR (64 Bit)
pub(super) const HDR: usize = 24;

/// Nullinitialisierter Puffer im Heap des Programms
pub(super) struct Buf {
    p: *mut u8,
    len: usize,
}

impl Buf {
    pub(super) fn new(len: usize) -> Buf {
        let len = len.max(8);
        // SAFETY: frischer Block der Größe len
        let p = unsafe { heap::malloc(len) };
        assert!(!p.is_null(), "nocta-pe: kein Speicher für Steuerelement-Puffer");
        // SAFETY: p hat len Byte
        unsafe { std::ptr::write_bytes(p, 0, len) };
        Buf { p, len }
    }
    /// Puffer mit NMHDR vorne; `size` = Gesamtgröße der Struktur
    pub(super) fn notify(from: usize, id: usize, code: i32, size: usize) -> Buf {
        let b = Buf::new(size.max(HDR));
        b.put_u64(0, from as u64);
        b.put_u64(8, id as u64);
        b.put_i32(16, code);
        b
    }
    fn check(&self, off: usize, n: usize) {
        assert!(off + n <= self.len, "nocta-pe: Strukturzugriff außerhalb ({off}+{n} > {})", self.len);
    }
    pub(super) fn put_i32(&self, off: usize, v: i32) {
        self.check(off, 4);
        // SAFETY: innerhalb des Puffers (geprüft)
        unsafe { (self.p.add(off) as *mut i32).write_unaligned(v) };
    }
    pub(super) fn put_u64(&self, off: usize, v: u64) {
        self.check(off, 8);
        // SAFETY: innerhalb des Puffers (geprüft)
        unsafe { (self.p.add(off) as *mut u64).write_unaligned(v) };
    }
    pub(super) fn i32_at(&self, off: usize) -> i32 {
        self.check(off, 4);
        // SAFETY: innerhalb des Puffers (geprüft)
        unsafe { (self.p.add(off) as *const i32).read_unaligned() }
    }
    pub(super) fn u64_at(&self, off: usize) -> u64 {
        self.check(off, 8);
        // SAFETY: innerhalb des Puffers (geprüft)
        unsafe { (self.p.add(off) as *const u64).read_unaligned() }
    }
    pub(super) fn addr(&self) -> usize {
        self.p as usize
    }
}

impl Drop for Buf {
    fn drop(&mut self) {
        // SAFETY: stammt aus heap::malloc
        unsafe { heap::free(self.p) };
    }
}

/// Felder einer Struktur des Programms (64-Bit-Form) lesen und schreiben
pub(super) unsafe fn rd_i32(p: usize, off: usize) -> i32 {
    ((p + off) as *const i32).read_unaligned()
}
pub(super) unsafe fn wr_i32(p: usize, off: usize, v: i32) {
    ((p + off) as *mut i32).write_unaligned(v)
}
pub(super) unsafe fn rd_usize(p: usize, off: usize) -> usize {
    ((p + off) as *const usize).read_unaligned()
}
pub(super) unsafe fn wr_usize(p: usize, off: usize, v: usize) {
    ((p + off) as *mut usize).write_unaligned(v)
}

/// Text des Programms lesen (A oder W); None bei NULL
pub(super) unsafe fn str_in(p: usize, wide: bool) -> Option<String> {
    if p == 0 {
        return None;
    }
    if wide {
        super::super::fs::str_w(p as *const u16)
    } else {
        super::super::fs::str_a(p as *const u8)
    }
}

/// Text in einen Programm-Puffer (cch Zeichen inkl. NUL), gekürzt; Rückgabe: geschriebene Zeichen
pub(super) unsafe fn str_out(s: &str, buf: usize, cch: i32, wide: bool) -> usize {
    if buf == 0 || cch <= 0 {
        return 0;
    }
    if wide {
        let w: Vec<u16> = s.encode_utf16().take(cch as usize - 1).collect();
        std::ptr::copy_nonoverlapping(w.as_ptr(), buf as *mut u16, w.len());
        *(buf as *mut u16).add(w.len()) = 0;
        w.len()
    } else {
        let mut end = s.len().min(cch as usize - 1);
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        let b = &s.as_bytes()[..end];
        std::ptr::copy_nonoverlapping(b.as_ptr(), buf as *mut u8, b.len());
        *(buf as *mut u8).add(b.len()) = 0;
        b.len()
    }
}
