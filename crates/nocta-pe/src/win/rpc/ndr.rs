//! Datenübertragung entfernter Aufrufe: Parameter nach den Formatketten von MIDL packen und auspacken (NDR, 32 Bit).
//!
//! Quellen: Microsoft-Dokumentation „RPC NDR Format Strings“ mit allen Unterseiten (Zeiger, Felder, Strukturen,
//! Zeichenketten, Unions, Abhängigkeiten zwischen Parametern), DCE 1.1 „Remote Procedure Call“ (C706), Kapitel 14
//! (Transfer Syntax NDR).
//!
//! Ein Typ besteht auf der Leitung aus drei Teilen: den Höchstzahlen seiner Felder mit offener Länge, dem flachen Inhalt
//! und danach dem, worauf eingebettete Zeiger zeigen. Genau so sind die Funktionen hier geschnitten.
//!
//! Alles von der Leitung wird geprüft, bevor es Speicher belegt oder beschreibt. Der Aufrufer ist zwar immer ein Programm
//! desselben Benutzers, soll aber trotzdem keins zum Absturz bringen.

use crate::win::{heap, wstr_len};
use crate::wow;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};

pub const RPC_X_BAD_STUB_DATA: u32 = 1783;
pub const RPC_X_NULL_REF_POINTER: u32 = 1780;
const RPC_X_ENUM_VALUE_OUT_OF_RANGE: u32 = 1781;
const RPC_S_INVALID_BOUND: u32 = 1734;
const RPC_S_INVALID_TAG: u32 = 1733;
const RPC_S_CANNOT_SUPPORT: u32 = 1764;

pub type Res<T> = Result<T, u32>;

const FC_BYTE: u8 = 0x01;
const FC_USMALL: u8 = 0x04;
const FC_SMALL: u8 = 0x03;
const FC_WCHAR: u8 = 0x05;
const FC_SHORT: u8 = 0x06;
const FC_USHORT: u8 = 0x07;
const FC_LONG: u8 = 0x08;
const FC_FLOAT: u8 = 0x0A;
const FC_HYPER: u8 = 0x0B;
const FC_DOUBLE: u8 = 0x0C;
const FC_ENUM16: u8 = 0x0D;
const FC_ENUM32: u8 = 0x0E;
const FC_IGNORE: u8 = 0x0F;
const FC_ERROR_STATUS_T: u8 = 0x10;
const FC_RP: u8 = 0x11;
const FC_OP: u8 = 0x13;
const FC_FP: u8 = 0x14;
const FC_STRUCT: u8 = 0x15;
const FC_PSTRUCT: u8 = 0x16;
const FC_CSTRUCT: u8 = 0x17;
const FC_CPSTRUCT: u8 = 0x18;
const FC_CVSTRUCT: u8 = 0x19;
const FC_BOGUS_STRUCT: u8 = 0x1A;
const FC_CARRAY: u8 = 0x1B;
const FC_CVARRAY: u8 = 0x1C;
const FC_SMFARRAY: u8 = 0x1D;
const FC_LGFARRAY: u8 = 0x1E;
const FC_SMVARRAY: u8 = 0x1F;
const FC_LGVARRAY: u8 = 0x20;
const FC_BOGUS_ARRAY: u8 = 0x21;
const FC_C_CSTRING: u8 = 0x22;
const FC_C_WSTRING: u8 = 0x25;
const FC_CSTRING: u8 = 0x26;
const FC_WSTRING: u8 = 0x29;
const FC_ENCAPSULATED_UNION: u8 = 0x2A;
const FC_NON_ENCAPSULATED_UNION: u8 = 0x2B;
const FC_POINTER: u8 = 0x36;
const FC_ALIGNM2: u8 = 0x37;
const FC_ALIGNM8: u8 = 0x39;
const FC_STRUCTPAD1: u8 = 0x3D;
const FC_STRUCTPAD7: u8 = 0x43;
const FC_STRING_SIZED: u8 = 0x44;
const FC_NO_REPEAT: u8 = 0x46;
const FC_FIXED_REPEAT: u8 = 0x47;
const FC_VARIABLE_REPEAT: u8 = 0x48;
const FC_PP: u8 = 0x4B;
const FC_EMBEDDED_COMPLEX: u8 = 0x4C;
const FC_DEREFERENCE: u8 = 0x54;
const FC_CALLBACK: u8 = 0x59;
const FC_END: u8 = 0x5B;
const FC_PAD: u8 = 0x5C;
const FC_RANGE: u8 = 0xB7;
const FC_INT3264: u8 = 0xB8;
const FC_UINT3264: u8 = 0xB9;

const FC_DONT_FREE: u8 = 0x02;
const FC_SIMPLE_POINTER: u8 = 0x08;
const FC_CONSTANT_CONFORMANCE: u8 = 0x40;

/// Mehr kommt nie an einem Stück an; größere Längenangaben sind Unsinn oder Absicht
const MAX_BYTES: usize = 256 << 20;
/// So tief dürfen Zeiger auf Zeiger führen (Ringe hätten sonst kein Ende)
const MAX_DEPTH: usize = 512;

type Fmt = *const u8;

unsafe fn u16_at(p: Fmt) -> usize {
    (p as *const u16).read_unaligned() as usize
}
unsafe fn i16_at(p: Fmt) -> isize {
    (p as *const i16).read_unaligned() as isize
}
unsafe fn u32_at(p: Fmt) -> u32 {
    (p as *const u32).read_unaligned()
}
fn unsupported(t: u8) -> u32 {
    static TOLD: AtomicBool = AtomicBool::new(false);
    if !TOLD.swap(true, Ordering::Relaxed) {
        eprintln!("nocta-pe: entfernter Aufruf mit einem Datentyp, den Nocta noch nicht überträgt (0x{t:02x}, KI-PE-085)");
    }
    RPC_S_CANNOT_SUPPORT
}

/// Größe eines einfachen Typs: (im Speicher, auf der Leitung)
fn simple(t: u8) -> Option<(usize, usize)> {
    Some(match t {
        FC_BYTE..=FC_USMALL => (1, 1),
        FC_WCHAR | FC_SHORT | FC_USHORT => (2, 2),
        FC_LONG..=FC_FLOAT | FC_ENUM32 | FC_ERROR_STATUS_T => (4, 4),
        FC_HYPER | FC_DOUBLE => (8, 8),
        FC_ENUM16 => (4, 2),
        FC_INT3264 | FC_UINT3264 => (wow::ptr_size(), 4),
        FC_IGNORE => (wow::ptr_size(), 4),
        _ => return None,
    })
}

/// Zeiger in den Formatketten: Art, Eigenschaften, wohin er führt
struct Pointer {
    kind: u8,
    attrs: u8,
    to: Fmt,
}
unsafe fn pointer(f: Fmt) -> Pointer {
    let attrs = *f.add(1);
    let to = if attrs & FC_SIMPLE_POINTER != 0 { f.add(2) } else { f.add(2).offset(i16_at(f.add(2))) };
    Pointer { kind: *f, attrs, to }
}
pub fn is_pointer(t: u8) -> bool {
    (FC_RP..=FC_FP).contains(&t)
}

/// Typ, auf den ein Zeiger führt
pub unsafe fn pointee(f: Fmt) -> Fmt {
    pointer(f).to
}
/// Größe einer Struktur fester Länge
pub unsafe fn simple_size(f: Fmt) -> usize {
    match *f {
        FC_STRUCT..=FC_BOGUS_STRUCT => u16_at(f.add(2)),
        t => simple(t).map_or(0, |s| s.0),
    }
}

/// Woran sich eine Abhängigkeit (size_is, switch_is) orientiert: die Struktur, in der sie steht
#[derive(Clone, Copy, Default)]
struct Place {
    start: usize,
}

/// Stelle, an der ein Zeiger auf seinen Inhalt wartet
struct Later {
    /// Speicherstelle des Zeigers; beim Packen steht dort schon das Ziel
    slot: usize,
    fmt: Fmt,
    place: Place,
}

/// Was sich beim Auspacken erst prüfen lässt, wenn alle Parameter da sind
struct Check {
    corr: Fmt,
    here: usize,
    place: Place,
    value: usize,
}

/// Freigabe und Anforderung von Speicher, wie das Programm sie vorgibt (MIDL_STUB_DESC)
#[derive(Clone, Copy)]
pub struct Memory {
    pub allocate: usize,
    pub free: usize,
}

pub struct Ndr {
    /// Adresse der MIDL_STUB_DESC
    pub desc: usize,
    pub stack: usize,
    /// Abhängigkeiten haben zwei zusätzliche Bytes (/robust)
    pub robust: bool,
    pub memory: Memory,
    /// Nur Speicher freigeben, nichts senden
    freeing: bool,
    /// Vorhandenen Speicher hinter Zeigern weiterbenutzen ([in,out] beim Aufrufer)
    pub reuse: bool,
    later: Vec<Later>,
    checks: Vec<Check>,
    depth: usize,
    next_id: u32,
    pub out: Vec<u8>,
    pub input: Vec<u8>,
    pub at: usize,
    counts: VecDeque<usize>,
    /// Speicher, der nur für die Dauer des Aufrufs lebt
    pub scratch: Vec<*mut u8>,
}

impl Drop for Ndr {
    fn drop(&mut self) {
        for p in self.scratch.drain(..) {
            // SAFETY: selbst angefordert
            unsafe { heap::free(p) };
        }
    }
}

impl Ndr {
    pub fn new(desc: usize, stack: usize, robust: bool, memory: Memory) -> Ndr {
        Ndr {
            desc,
            stack,
            robust,
            memory,
            freeing: false,
            reuse: false,
            later: Vec::new(),
            checks: Vec::new(),
            depth: 0,
            next_id: 0,
            out: Vec::new(),
            input: Vec::new(),
            at: 0,
            counts: VecDeque::new(),
            scratch: Vec::new(),
        }
    }

    // ---- Abhängigkeiten -------------------------------------------------------------------------------------------

    fn corr_len(&self) -> usize {
        if self.robust {
            6
        } else {
            4
        }
    }
    /// Wert eines Ausdrucks wie size_is(n); `here` ist die Stelle des beschriebenen Felds
    unsafe fn corr(&self, c: Fmt, here: usize, place: Place) -> Res<usize> {
        let (kind, op) = (*c, *c.add(1));
        if kind & FC_CONSTANT_CONFORMANCE != 0 {
            return Ok((op as usize) << 16 | u16_at(c.add(2)));
        }
        let base = match kind & 0xF0 {
            0x20 | 0x80 => self.stack,
            0x10 => place.start,
            _ => here,
        };
        // Geteilte Abhängigkeiten (asynchrone Aufrufe) rechnen genauso
        let op = if (0x74..=0x79).contains(&op) { op - 0x20 } else { op };
        if op == FC_CALLBACK {
            return self.evaluate(u16_at(c.add(2)), base, place);
        }
        let mut p = base.wrapping_add_signed(i16_at(c.add(2)));
        if op == FC_DEREFERENCE {
            p = wow::get_ptr(p as *const u8);
            if p == 0 {
                return Ok(0);
            }
        }
        let v: i64 = match kind & 0x0F {
            FC_BYTE | 2 | FC_USMALL => *(p as *const u8) as i64,
            FC_SMALL => *(p as *const i8) as i64,
            FC_WCHAR | FC_USHORT => (p as *const u16).read_unaligned() as i64,
            FC_SHORT => (p as *const i16).read_unaligned() as i64,
            FC_LONG | FC_ENUM16 | FC_ENUM32 => (p as *const i32).read_unaligned() as i64,
            9 => (p as *const u32).read_unaligned() as i64,
            FC_HYPER => (p as *const i64).read_unaligned(),
            _ => return Err(RPC_X_BAD_STUB_DATA),
        };
        let v = match op {
            0x55 => v / 2,
            0x56 => v.wrapping_mul(2),
            0x57 => v.wrapping_add(1),
            0x58 => v.wrapping_sub(1),
            _ => v,
        };
        Ok(v as usize)
    }
    /// Ausdruck, den MIDL als Funktion mitgibt: Sie liest den Stapel aus MIDL_STUB_MESSAGE und legt MaxCount ab
    unsafe fn evaluate(&self, index: usize, base: usize, place: Place) -> Res<usize> {
        let ps = wow::ptr_size();
        let table = wow::get_ptr((self.desc + 6 * ps) as *const u8);
        if table == 0 {
            return Err(RPC_X_BAD_STUB_DATA);
        }
        let f = wow::get_ptr((table + index * ps) as *const u8);
        let (memory, stack_top, max_count, stub_desc) = if ps == 8 { (48, 136, 104, 168) } else { (28, 80, 60, 96) };
        let m = heap::calloc(1, 512);
        wow::put_ptr(m.add(memory), place.start);
        wow::put_ptr(m.add(stack_top), base);
        wow::put_ptr(m.add(stub_desc), self.desc);
        wow::call_app(f, &[m as usize]);
        let v = wow::get_ptr(m.add(max_count));
        heap::free(m);
        Ok(v)
    }
    /// Stimmen die Längen von der Leitung mit den Parametern überein, die sie beschreiben?
    pub unsafe fn verify(&mut self) -> Res<()> {
        for c in std::mem::take(&mut self.checks) {
            if self.corr(c.corr, c.here, c.place)? as u32 != c.value as u32 {
                return Err(RPC_S_INVALID_BOUND);
            }
        }
        Ok(())
    }

    // ---- Größe und Ausrichtung ---------------------------------------------------------------------------------------

    /// Feld mit offener Länge am Ende einer Struktur
    unsafe fn tail(&self, f: Fmt) -> Option<Fmt> {
        match *f {
            FC_CSTRUCT | FC_CPSTRUCT | FC_CVSTRUCT => Some(f.add(4).offset(i16_at(f.add(4)))),
            FC_BOGUS_STRUCT if i16_at(f.add(4)) != 0 => Some(f.add(4).offset(i16_at(f.add(4)))),
            _ => None,
        }
    }
    unsafe fn union_arms(&self, f: Fmt) -> Fmt {
        if *f == FC_ENCAPSULATED_UNION {
            return f.add(2);
        }
        let p = f.add(2 + self.corr_len());
        p.offset(i16_at(p))
    }
    /// Größe im Speicher ohne Felder mit offener Länge
    unsafe fn size(&self, f: Fmt) -> Res<usize> {
        if let Some((m, _)) = simple(*f) {
            return Ok(m);
        }
        Ok(match *f {
            FC_RP..=FC_FP | FC_POINTER => wow::ptr_size(),
            FC_STRUCT..=FC_BOGUS_STRUCT | FC_SMFARRAY | FC_SMVARRAY => u16_at(f.add(2)),
            FC_LGFARRAY | FC_LGVARRAY => u32_at(f.add(2)) as usize,
            FC_CARRAY | FC_CVARRAY | FC_C_CSTRING | FC_C_WSTRING => 0,
            FC_BOGUS_ARRAY => u16_at(f.add(2)) * self.stride(self.element(f))?,
            FC_CSTRING => u16_at(f.add(2)),
            FC_WSTRING => 2 * u16_at(f.add(2)),
            FC_RANGE => simple(*f.add(1) & 0x0F).ok_or(RPC_X_BAD_STUB_DATA)?.0,
            FC_ENCAPSULATED_UNION => {
                let inc = (*f.add(1) >> 4) as usize;
                (u16_at(f.add(2)) + inc).next_multiple_of(inc.max(1))
            }
            FC_NON_ENCAPSULATED_UNION => u16_at(self.union_arms(f)),
            FC_EMBEDDED_COMPLEX => self.size(f.add(2).offset(i16_at(f.add(2))))?,
            t => return Err(unsupported(t)),
        })
    }
    /// Beschreibung der Elemente eines Felds, das Element für Element geht
    unsafe fn element(&self, f: Fmt) -> Fmt {
        let e = f.add(4 + 2 * self.corr_len());
        if *e == FC_EMBEDDED_COMPLEX {
            e.add(2).offset(i16_at(e.add(2)))
        } else {
            e
        }
    }
    unsafe fn stride(&self, e: Fmt) -> Res<usize> {
        let (size, align) = (self.size(e)?, self.memory_align(e));
        Ok(size.next_multiple_of(align))
    }
    unsafe fn memory_align(&self, f: Fmt) -> usize {
        match *f {
            FC_RP..=FC_FP | FC_POINTER => wow::ptr_size(),
            FC_STRUCT..=FC_BOGUS_ARRAY => *f.add(1) as usize + 1,
            t => simple(t).map_or(1, |s| s.0),
        }
    }
    /// Zeichen je Einheit einer Zeichenkette
    fn unit(t: u8) -> usize {
        if matches!(t, FC_C_WSTRING | FC_WSTRING) {
            2
        } else {
            1
        }
    }

    // ---- Packen --------------------------------------------------------------------------------------------------------

    fn align(&mut self, n: usize) {
        let to = self.out.len().next_multiple_of(n.max(1));
        self.out.resize(to, 0);
    }
    fn put32(&mut self, v: usize) {
        self.align(4);
        self.out.extend((v as u32).to_le_bytes());
    }
    unsafe fn put_simple(&mut self, t: u8, mem: usize) -> Res<()> {
        let (_, wire) = simple(t).ok_or(RPC_X_BAD_STUB_DATA)?;
        self.align(wire);
        if t == FC_IGNORE {
            self.put32(0);
            return Ok(());
        }
        if t == FC_ENUM16 && !self.freeing && (mem as *const u32).read_unaligned() > 0x7FFF {
            return Err(RPC_X_ENUM_VALUE_OUT_OF_RANGE);
        }
        self.out.extend_from_slice(std::slice::from_raw_parts(mem as *const u8, wire));
        Ok(())
    }
    unsafe fn put_block(&mut self, mem: usize, n: usize) -> Res<()> {
        if n > MAX_BYTES {
            return Err(RPC_S_INVALID_BOUND);
        }
        if n > 0 {
            self.out.extend_from_slice(std::slice::from_raw_parts(mem as *const u8, n));
        }
        Ok(())
    }
    /// Höchstzahlen eines Typs mit offener Länge
    unsafe fn put_counts(&mut self, mem: usize, f: Fmt, place: Place) -> Res<()> {
        match *f {
            FC_CARRAY | FC_CVARRAY => {
                let n = self.corr(f.add(4), mem, place)?;
                self.put32(n);
            }
            FC_BOGUS_ARRAY => {
                if u32_at(f.add(4)) != u32::MAX {
                    let n = self.corr(f.add(4), mem, place)?;
                    self.put32(n);
                }
                let e = self.element(f);
                if (FC_CARRAY..=FC_C_WSTRING).contains(&*e) {
                    self.put_counts(mem, e, place)?;
                }
            }
            FC_C_CSTRING | FC_C_WSTRING => {
                let n = if *f.add(1) == FC_STRING_SIZED { self.corr(f.add(2), mem, place)? } else { string_len(mem, *f) + 1 };
                self.put32(n);
            }
            t => {
                if let Some(a) = self.tail(f) {
                    let end = mem + u16_at(f.add(2));
                    self.put_counts(end, a, Place { start: mem })?;
                } else if t == 0 {
                    return Err(RPC_X_BAD_STUB_DATA);
                }
            }
        }
        Ok(())
    }
    /// Zeiger an seiner Stelle: Kennung schreiben, Inhalt vormerken
    unsafe fn put_pointer(&mut self, slot: usize, f: Fmt, place: Place, patch: Option<usize>) -> Res<()> {
        let to = wow::get_ptr(slot as *const u8);
        let id = if to == 0 {
            if *f == FC_RP && !self.freeing {
                return Err(RPC_X_NULL_REF_POINTER);
            }
            0
        } else {
            self.next_id += 4;
            0x0002_0000 + self.next_id - 4
        };
        match patch {
            Some(at) => self.out.get_mut(at..at + 4).ok_or(RPC_X_BAD_STUB_DATA)?.copy_from_slice(&id.to_le_bytes()),
            None => self.put32(id as usize),
        }
        if to != 0 {
            self.later.push(Later { slot, fmt: f, place });
        }
        Ok(())
    }
    unsafe fn put_flat(&mut self, mem: usize, f: Fmt, place: Place, top: bool) -> Res<()> {
        let t = *f;
        if simple(t).is_some() {
            return self.put_simple(t, mem);
        }
        match t {
            FC_RP..=FC_FP => self.put_pointer(mem, f, place, None),
            FC_RANGE => self.put_simple(*f.add(1) & 0x0F, mem),
            FC_STRUCT | FC_PSTRUCT | FC_CSTRUCT | FC_CPSTRUCT | FC_CVSTRUCT => {
                let size = u16_at(f.add(2));
                self.align(*f.add(1) as usize + 1);
                let at = self.out.len();
                self.put_block(mem, size)?;
                let tail = self.tail(f).filter(|_| top);
                let mut count = 0;
                if let Some(a) = tail {
                    count = self.put_elements(mem + size, a, Place { start: mem })?;
                }
                let pp = f.add(if tail.is_some() || matches!(t, FC_CSTRUCT | FC_CPSTRUCT | FC_CVSTRUCT) { 6 } else { 4 });
                self.each_pointer(pp, mem, at, size, count, |me, slot, at, f| me.put_pointer(slot, f, Place { start: mem }, Some(at)))
            }
            FC_CARRAY | FC_CVARRAY | FC_SMVARRAY | FC_LGVARRAY | FC_SMFARRAY | FC_LGFARRAY => {
                let head = self.array_head(f);
                let n = self.put_elements(mem, f, place)?;
                let at = self.out.len() - n * head.element;
                self.each_pointer(head.rest, mem, at, 0, n, |me, slot, at, f| me.put_pointer(slot, f, place, Some(at)))
            }
            FC_BOGUS_ARRAY => {
                let (from, n) = self.bogus_range(mem, f, place)?;
                if u32_at(f.add(4 + self.corr_len())) != u32::MAX {
                    self.put32(from);
                    self.put32(n);
                }
                let e = self.element(f);
                let step = self.stride(e)?;
                self.align(*f.add(1) as usize + 1);
                for i in 0..n {
                    self.put_flat(mem + (from + i) * step, e, place, false)?;
                }
                Ok(())
            }
            FC_BOGUS_STRUCT => self.put_members(mem, f, top),
            FC_C_CSTRING | FC_C_WSTRING | FC_CSTRING | FC_WSTRING => {
                let n = string_len(mem, t) + 1;
                self.put32(0);
                self.put32(n);
                self.put_block(mem, n * Self::unit(t))
            }
            FC_ENCAPSULATED_UNION => {
                let kind = *f.add(1) & 0x0F;
                self.put_simple(kind, mem)?;
                let tag = tag_at(mem, kind);
                self.put_arm(mem + (*f.add(1) >> 4) as usize, self.union_arms(f), tag, Place { start: mem })
            }
            FC_NON_ENCAPSULATED_UNION => {
                let kind = *f.add(1);
                let tag = self.corr(f.add(2), mem, place)? as u32;
                let wire = simple(kind).ok_or(RPC_X_BAD_STUB_DATA)?.1;
                self.align(wire);
                self.out.extend_from_slice(&tag.to_le_bytes()[..wire.min(4)]);
                self.put_arm(mem, self.union_arms(f), tag, place)
            }
            t => Err(unsupported(t)),
        }
    }
    unsafe fn put_arm(&mut self, mem: usize, arms: Fmt, tag: u32, place: Place) -> Res<()> {
        let (align, arm) = arm_of(arms, tag)?;
        self.align(align);
        match arm {
            Arm::Empty => Ok(()),
            Arm::Simple(t) => self.put_simple(t, mem),
            Arm::Type(f) => self.put_flat(mem, f, place, false),
        }
    }
    /// Inhalt eines Felds, das sich am Stück kopieren lässt; Ergebnis: Anzahl der Elemente
    unsafe fn put_elements(&mut self, mem: usize, f: Fmt, place: Place) -> Res<usize> {
        let t = *f;
        if matches!(t, FC_C_CSTRING | FC_C_WSTRING | FC_BOGUS_ARRAY) {
            self.put_flat(mem, f, place, false)?;
            return Ok(0);
        }
        let head = self.array_head(f);
        let max = match head.conformance {
            Some(c) => self.corr(c, mem, place)?,
            None => head.max,
        };
        let n = match head.variance {
            Some(c) => {
                let n = self.corr(c, mem, place)?;
                if n > max {
                    return Err(RPC_S_INVALID_BOUND);
                }
                self.put32(0);
                self.put32(n);
                n
            }
            None => max,
        };
        self.align(*f.add(1) as usize + 1);
        self.put_block(mem, n.checked_mul(head.element).ok_or(RPC_S_INVALID_BOUND)?)?;
        Ok(n)
    }
    unsafe fn put_members(&mut self, mem: usize, f: Fmt, top: bool) -> Res<()> {
        let place = Place { start: mem };
        self.align(*f.add(1) as usize + 1);
        let mut m = Members::new(f, mem);
        while let Some((at, member)) = m.next(self)? {
            match member {
                Member::Simple(t) => self.put_simple(t, at)?,
                Member::Pointer(p) => self.put_pointer(at, p, place, None)?,
                Member::Type(e) => self.put_flat(at, e, place, false)?,
            }
        }
        if let Some(a) = self.tail(f).filter(|_| top) {
            self.put_flat(mem + u16_at(f.add(2)), a, place, false)?;
        }
        Ok(())
    }
    /// Ein vollständiger Typ: Höchstzahlen, Inhalt, dann alles hinter seinen Zeigern
    pub unsafe fn put(&mut self, mem: usize, f: Fmt) -> Res<()> {
        self.put_in(mem, f, Place::default())
    }
    unsafe fn put_in(&mut self, mem: usize, f: Fmt, place: Place) -> Res<()> {
        self.deeper()?;
        let outer = std::mem::take(&mut self.later);
        self.put_counts(mem, f, place)?;
        self.put_flat(mem, f, place, true)?;
        for l in std::mem::replace(&mut self.later, outer) {
            let (p, to) = (pointer(l.fmt), wow::get_ptr(l.slot as *const u8));
            self.put_in(to, p.to, l.place)?;
            if self.freeing && p.attrs & FC_DONT_FREE == 0 {
                wow::call_app(self.memory.free, &[to]);
                wow::put_ptr(l.slot as *mut u8, 0);
            }
        }
        self.depth -= 1;
        Ok(())
    }
    fn deeper(&mut self) -> Res<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(RPC_X_BAD_STUB_DATA);
        }
        Ok(())
    }
    /// Gibt frei, was hinter den Zeigern in `mem` liegt. Der Weg dorthin ist derselbe wie beim Packen.
    pub unsafe fn release(&mut self, mem: usize, f: Fmt) {
        let sent = self.out.len();
        self.freeing = true;
        let _ = self.put(mem, f);
        self.freeing = false;
        self.later.clear();
        self.depth = 0;
        self.out.truncate(sent);
    }

    // ---- Auspacken ------------------------------------------------------------------------------------------------------

    fn skip_to(&mut self, n: usize) {
        self.at = self.at.next_multiple_of(n.max(1));
    }
    fn take(&mut self, n: usize) -> Res<usize> {
        let at = self.at;
        match at.checked_add(n) {
            Some(end) if end <= self.input.len() => {
                self.at = end;
                Ok(at)
            }
            _ => Err(RPC_X_BAD_STUB_DATA),
        }
    }
    fn get32(&mut self) -> Res<usize> {
        self.skip_to(4);
        let at = self.take(4)?;
        Ok(u32::from_le_bytes(self.input[at..at + 4].try_into().unwrap()) as usize)
    }
    unsafe fn get_simple(&mut self, t: u8, mem: usize) -> Res<()> {
        let (size, wire) = simple(t).ok_or(RPC_X_BAD_STUB_DATA)?;
        self.skip_to(wire);
        let at = self.take(wire)?;
        let mut b = [0u8; 8];
        b[..wire].copy_from_slice(&self.input[at..at + wire]);
        if t == FC_IGNORE {
            b = [0; 8];
        } else if t == FC_INT3264 {
            b = (i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as i64).to_le_bytes();
        }
        std::ptr::copy_nonoverlapping(b.as_ptr(), mem as *mut u8, size);
        Ok(())
    }
    unsafe fn get_block(&mut self, mem: usize, n: usize) -> Res<()> {
        let at = self.take(n)?;
        std::ptr::copy_nonoverlapping(self.input.as_ptr().add(at), mem as *mut u8, n);
        Ok(())
    }
    /// Liest die Höchstzahlen und sagt, wie viel Speicher der ganze Typ braucht
    unsafe fn get_counts(&mut self, f: Fmt) -> Res<usize> {
        let bytes = |n: usize, unit: usize| n.checked_mul(unit).filter(|b| *b <= MAX_BYTES).ok_or(RPC_S_INVALID_BOUND);
        match *f {
            FC_CARRAY | FC_CVARRAY => {
                let n = self.get32()?;
                self.counts.push_back(n);
                bytes(n, u16_at(f.add(2)))
            }
            FC_C_CSTRING | FC_C_WSTRING => {
                let n = self.get32()?;
                self.counts.push_back(n);
                bytes(n, Self::unit(*f))
            }
            FC_BOGUS_ARRAY => {
                let mut n = u16_at(f.add(2));
                if u32_at(f.add(4)) != u32::MAX {
                    n = self.get32()?;
                    self.counts.push_back(n);
                }
                let e = self.element(f);
                if (FC_CARRAY..=FC_C_WSTRING).contains(&*e) && self.size(e)? == 0 {
                    return Err(unsupported(*e)); // Felder, deren innere Größe auch offen ist
                }
                bytes(n, self.stride(e)?)
            }
            _ => {
                let own = self.size(f)?;
                match self.tail(f) {
                    Some(a) => Ok(own + self.get_counts(a)?),
                    None => Ok(own),
                }
            }
        }
    }
    unsafe fn get_pointer(&mut self, slot: usize, f: Fmt, place: Place, old: usize, id: usize) {
        // [unique] und [ptr] behalten beim Aufrufer ihren Speicher, COM-Zeiger (FC_OP) nie
        let keep = self.reuse && *f != FC_OP && id != 0;
        wow::put_ptr(slot as *mut u8, if keep { old } else { 0 });
        if id != 0 {
            self.later.push(Later { slot, fmt: f, place });
        }
    }
    unsafe fn get_flat(&mut self, mem: usize, f: Fmt, place: Place, top: bool) -> Res<()> {
        let t = *f;
        if simple(t).is_some() {
            return self.get_simple(t, mem);
        }
        match t {
            FC_RP..=FC_FP => {
                let old = wow::get_ptr(mem as *const u8);
                let id = self.get32()?;
                if id == 0 && t == FC_RP {
                    return Err(RPC_X_NULL_REF_POINTER);
                }
                self.get_pointer(mem, f, place, old, id);
                Ok(())
            }
            FC_RANGE => {
                let kind = *f.add(1) & 0x0F;
                self.get_simple(kind, mem)?;
                let (v, low, high) = (tag_at(mem, kind), u32_at(f.add(2)), u32_at(f.add(6)));
                let inside = match kind {
                    FC_SMALL | FC_SHORT | FC_LONG => (low as i32..=high as i32).contains(&(v as i32)),
                    _ => (low..=high).contains(&v),
                };
                if inside {
                    Ok(())
                } else {
                    Err(RPC_S_INVALID_BOUND)
                }
            }
            FC_STRUCT | FC_PSTRUCT | FC_CSTRUCT | FC_CPSTRUCT | FC_CVSTRUCT => {
                let size = u16_at(f.add(2));
                self.skip_to(*f.add(1) as usize + 1);
                let tail = self.tail(f).filter(|_| top);
                let pp = f.add(if self.tail(f).is_some() { 6 } else { 4 });
                let mut old = Vec::new();
                self.each_pointer(pp, mem, 0, size, 0, |_, slot, _, _| {
                    old.push((slot, wow::get_ptr(slot as *const u8)));
                    Ok(())
                })?;
                self.get_block(mem, size)?;
                let mut count = 0;
                if let Some(a) = tail {
                    count = self.get_elements(mem + size, a, Place { start: mem })?;
                }
                self.fix_pointers(pp, mem, size, count, Place { start: mem }, &old)
            }
            FC_CARRAY | FC_CVARRAY | FC_SMVARRAY | FC_LGVARRAY | FC_SMFARRAY | FC_LGFARRAY => {
                let head = self.array_head(f);
                let n = self.get_elements(mem, f, place)?;
                self.fix_pointers(head.rest, mem, 0, n, place, &[])
            }
            FC_BOGUS_ARRAY => {
                let mut max = u16_at(f.add(2));
                if u32_at(f.add(4)) != u32::MAX {
                    max = self.counts.pop_front().ok_or(RPC_X_BAD_STUB_DATA)?;
                    self.checks.push(Check { corr: f.add(4), here: mem, place, value: max });
                }
                let (mut from, mut n) = (0, max);
                let variance = f.add(4 + self.corr_len());
                if u32_at(variance) != u32::MAX {
                    from = self.get32()?;
                    n = self.get32()?;
                    self.checks.push(Check { corr: variance, here: mem, place, value: n });
                }
                if from.checked_add(n).is_none_or(|e| e > max) {
                    return Err(RPC_S_INVALID_BOUND);
                }
                let e = self.element(f);
                let step = self.stride(e)?;
                self.skip_to(*f.add(1) as usize + 1);
                for i in from..from + n {
                    self.get_flat(mem + i * step, e, place, false)?;
                }
                Ok(())
            }
            FC_BOGUS_STRUCT => {
                let place = Place { start: mem };
                self.skip_to(*f.add(1) as usize + 1);
                let mut m = Members::new(f, mem);
                while let Some((at, member)) = m.next(self)? {
                    match member {
                        Member::Simple(t) => self.get_simple(t, at)?,
                        Member::Pointer(p) => self.get_flat(at, p, place, false)?,
                        Member::Type(e) => self.get_flat(at, e, place, false)?,
                    }
                }
                if let Some(a) = self.tail(f).filter(|_| top) {
                    self.get_flat(mem + u16_at(f.add(2)), a, place, false)?;
                }
                Ok(())
            }
            FC_C_CSTRING | FC_C_WSTRING | FC_CSTRING | FC_WSTRING => {
                let unit = Self::unit(t);
                let max = if t == FC_C_CSTRING || t == FC_C_WSTRING {
                    let max = self.counts.pop_front().ok_or(RPC_X_BAD_STUB_DATA)?;
                    if *f.add(1) == FC_STRING_SIZED {
                        self.checks.push(Check { corr: f.add(2), here: mem, place, value: max });
                    }
                    max
                } else {
                    u16_at(f.add(2))
                };
                let (from, n) = (self.get32()?, self.get32()?);
                if from != 0 || n > max || n == 0 {
                    return Err(RPC_S_INVALID_BOUND);
                }
                self.get_block(mem, n * unit)?;
                // Ohne Nullzeichen am Ende läse das Programm über den Puffer hinaus
                let last = std::slice::from_raw_parts((mem + (n - 1) * unit) as *const u8, unit);
                if last.iter().any(|b| *b != 0) {
                    return Err(RPC_X_BAD_STUB_DATA);
                }
                Ok(())
            }
            FC_ENCAPSULATED_UNION => {
                let kind = *f.add(1) & 0x0F;
                self.get_simple(kind, mem)?;
                let tag = tag_at(mem, kind);
                self.get_arm(mem + (*f.add(1) >> 4) as usize, self.union_arms(f), tag, Place { start: mem })
            }
            FC_NON_ENCAPSULATED_UNION => {
                let mut tag = [0u8; 8];
                self.get_simple(*f.add(1), tag.as_mut_ptr() as usize)?;
                let tag = tag_at(tag.as_ptr() as usize, *f.add(1));
                self.checks.push(Check { corr: f.add(2), here: mem, place, value: tag as usize });
                self.get_arm(mem, self.union_arms(f), tag, place)
            }
            t => Err(unsupported(t)),
        }
    }
    unsafe fn get_arm(&mut self, mem: usize, arms: Fmt, tag: u32, place: Place) -> Res<()> {
        let (align, arm) = arm_of(arms, tag)?;
        self.skip_to(align);
        match arm {
            Arm::Empty => Ok(()),
            Arm::Simple(t) => self.get_simple(t, mem),
            Arm::Type(f) => self.get_flat(mem, f, place, false),
        }
    }
    unsafe fn get_elements(&mut self, mem: usize, f: Fmt, place: Place) -> Res<usize> {
        if matches!(*f, FC_C_CSTRING | FC_C_WSTRING | FC_BOGUS_ARRAY) {
            self.get_flat(mem, f, place, false)?;
            return Ok(0);
        }
        let head = self.array_head(f);
        let max = match head.conformance {
            Some(corr) => {
                let value = self.counts.pop_front().ok_or(RPC_X_BAD_STUB_DATA)?;
                self.checks.push(Check { corr, here: mem, place, value });
                value
            }
            None => head.max,
        };
        let (mut from, mut n) = (0, max);
        if let Some(corr) = head.variance {
            from = self.get32()?;
            n = self.get32()?;
            self.checks.push(Check { corr, here: mem, place, value: n });
        }
        if from.checked_add(n).is_none_or(|e| e > max) {
            return Err(RPC_S_INVALID_BOUND);
        }
        self.skip_to(*f.add(1) as usize + 1);
        self.get_block(mem + from * head.element, n.checked_mul(head.element).ok_or(RPC_S_INVALID_BOUND)?)?;
        Ok(n)
    }
    /// Nach dem Kopieren am Stück stehen an den Zeigerstellen noch die Kennungen von der Leitung
    unsafe fn fix_pointers(&mut self, pp: Fmt, mem: usize, size: usize, count: usize, place: Place, old: &[(usize, usize)]) -> Res<()> {
        self.each_pointer(pp, mem, 0, size, count, |me, slot, _, f| {
            let id = u32_at(slot as *const u8) as usize;
            if id == 0 && *f == FC_RP {
                return Err(RPC_X_NULL_REF_POINTER);
            }
            let before = old.iter().find(|o| o.0 == slot).map_or(0, |o| o.1);
            me.get_pointer(slot, f, place, before, id);
            Ok(())
        })
    }
    /// Holt einen Typ. Ohne vorhandenen Speicher wird welcher angefordert: für den Aufruf allein oder, wenn das
    /// Programm ihn später freigibt, über dessen eigene Funktion.
    pub unsafe fn get(&mut self, have: usize, f: Fmt, own: bool) -> Res<usize> {
        self.get_in(have, f, own, Place::default())
    }
    unsafe fn get_in(&mut self, have: usize, f: Fmt, own: bool, place: Place) -> Res<usize> {
        self.deeper()?;
        let outer = std::mem::take(&mut self.later);
        let need = self.get_counts(f)?;
        let mem = if have != 0 {
            self.fits(have, f, place)?;
            have
        } else {
            self.allocate(need, own)?
        };
        self.get_flat(mem, f, place, true)?;
        for l in std::mem::replace(&mut self.later, outer) {
            let old = wow::get_ptr(l.slot as *const u8);
            let p = pointer(l.fmt);
            debug_assert!(is_pointer(p.kind));
            wow::put_ptr(l.slot as *mut u8, 0); // falls es unterwegs scheitert
            let new = self.get_in(old, p.to, true, l.place)?;
            wow::put_ptr(l.slot as *mut u8, new);
        }
        self.depth -= 1;
        Ok(mem)
    }
    /// Passt, was kommt, in den Speicher, den der Aufrufer bereitstellt?
    unsafe fn fits(&self, mem: usize, f: Fmt, place: Place) -> Res<()> {
        let corr = match *f {
            FC_CARRAY | FC_CVARRAY => f.add(4),
            FC_BOGUS_ARRAY if u32_at(f.add(4)) != u32::MAX => f.add(4),
            FC_C_CSTRING | FC_C_WSTRING if *f.add(1) == FC_STRING_SIZED => f.add(2),
            _ => return Ok(()),
        };
        let room = self.corr(corr, mem, place)?;
        match self.counts.front() {
            Some(n) if *n as u32 > room as u32 => Err(RPC_S_INVALID_BOUND),
            _ => Ok(()),
        }
    }
    unsafe fn allocate(&mut self, n: usize, own: bool) -> Res<usize> {
        let n = n.max(8);
        let p = if own && self.memory.allocate != 0 {
            wow::call_app(self.memory.allocate, &[n]) as *mut u8
        } else {
            let p = heap::calloc(1, n);
            self.scratch.push(p);
            p
        };
        if p.is_null() {
            return Err(14); // RPC_S_OUT_OF_MEMORY
        }
        std::ptr::write_bytes(p, 0, n);
        Ok(p as usize)
    }
    /// Leerer Platz für einen Ausgabeparameter
    pub unsafe fn blank(&mut self, f: Fmt) -> Res<usize> {
        let n = match *f {
            FC_CARRAY | FC_CVARRAY => self.corr(f.add(4), 0, Place::default())?.checked_mul(u16_at(f.add(2))),
            FC_BOGUS_ARRAY if u32_at(f.add(4)) != u32::MAX => {
                self.corr(f.add(4), 0, Place::default())?.checked_mul(self.stride(self.element(f))?)
            }
            FC_C_CSTRING | FC_C_WSTRING if *f.add(1) == FC_STRING_SIZED => {
                self.corr(f.add(2), 0, Place::default())?.checked_mul(Self::unit(*f))
            }
            _ => Some(self.size(f)?),
        };
        let n = n.filter(|n| *n <= MAX_BYTES).ok_or(RPC_S_INVALID_BOUND)?;
        self.allocate(n, false)
    }
    /// Löscht die Zeiger in einem reinen Ausgabeparameter; dort steht vor dem Aufruf Zufälliges
    pub unsafe fn clear(&mut self, mem: usize, f: Fmt) {
        if is_pointer(*f) {
            wow::put_ptr(mem as *mut u8, 0);
        } else if matches!(*f, FC_STRUCT..=FC_BOGUS_STRUCT) {
            std::ptr::write_bytes(mem as *mut u8, 0, u16_at(f.add(2)));
        }
    }

    // ---- Aufbau der Felder ---------------------------------------------------------------------------------------------------

    unsafe fn array_head(&self, f: Fmt) -> Head {
        let c = self.corr_len();
        let head = |conformance, variance, max, element, rest| Head { conformance, variance, max, element, rest };
        match *f {
            FC_CARRAY => head(Some(f.add(4)), None, 0, u16_at(f.add(2)), f.add(4 + c)),
            FC_CVARRAY => head(Some(f.add(4)), Some(f.add(4 + c)), 0, u16_at(f.add(2)), f.add(4 + 2 * c)),
            FC_SMVARRAY => head(None, Some(f.add(8)), u16_at(f.add(4)), u16_at(f.add(6)), f.add(8 + c)),
            FC_LGVARRAY => head(None, Some(f.add(12)), u32_at(f.add(6)) as usize, u16_at(f.add(10)), f.add(12 + c)),
            // Feste Felder: die ganze Größe als ein Element
            FC_LGFARRAY => head(None, None, 1, u32_at(f.add(2)) as usize, f.add(6)),
            _ => head(None, None, 1, u16_at(f.add(2)), f.add(4)),
        }
    }
    unsafe fn bogus_range(&self, mem: usize, f: Fmt, place: Place) -> Res<(usize, usize)> {
        let mut max = u16_at(f.add(2));
        if u32_at(f.add(4)) != u32::MAX {
            max = self.corr(f.add(4), mem, place)?;
        }
        let variance = f.add(4 + self.corr_len());
        let n = if u32_at(variance) != u32::MAX { self.corr(variance, mem, place)? } else { max };
        if n > max || n > MAX_BYTES {
            return Err(RPC_S_INVALID_BOUND);
        }
        Ok((0, n))
    }
    /// Alle Zeiger eines am Stück kopierten Typs: `use_it(Speicherstelle, Stelle im Puffer, Beschreibung)`.
    /// Negative Abstände zählen vom Ende der Struktur, die anderen vom Anfang.
    unsafe fn each_pointer(
        &mut self,
        pp: Fmt,
        mem: usize,
        buf: usize,
        size: usize,
        count: usize,
        mut use_it: impl FnMut(&mut Ndr, usize, usize, Fmt) -> Res<()>,
    ) -> Res<()> {
        if *pp != FC_PP {
            return Ok(());
        }
        let place = |base: usize, off: isize| if off < 0 { (base + size).wrapping_add_signed(off) } else { base + off as usize };
        let mut p = pp.add(2);
        while *p != FC_END {
            let (times, step, from, pointers, first) = match *p {
                FC_NO_REPEAT => (1, 0, 0, 1, p.add(2)),
                FC_FIXED_REPEAT => (u16_at(p.add(2)), u16_at(p.add(4)), u16_at(p.add(6)), u16_at(p.add(8)), p.add(10)),
                FC_VARIABLE_REPEAT => (count, u16_at(p.add(2)), u16_at(p.add(4)), u16_at(p.add(6)), p.add(8)),
                _ => return Err(RPC_X_BAD_STUB_DATA),
            };
            // Bei Feldern in Strukturen zählen die Abstände ab dem Feld
            let from = if size > 0 && from == 0 && *p == FC_VARIABLE_REPEAT { size } else { from };
            for i in 0..times {
                for k in 0..pointers {
                    let q = first.add(8 * k);
                    let (m, b) = if *p == FC_NO_REPEAT {
                        (place(mem, i16_at(q)), place(buf, i16_at(q.add(2))))
                    } else {
                        (
                            (mem + from + i * step).wrapping_add_signed(i16_at(q)),
                            (buf + from + i * step).wrapping_add_signed(i16_at(q.add(2))),
                        )
                    };
                    use_it(self, m, b, q.add(4))?;
                }
            }
            p = first.add(8 * pointers);
        }
        Ok(())
    }
}

struct Head {
    conformance: Option<Fmt>,
    variance: Option<Fmt>,
    max: usize,
    element: usize,
    /// Was nach Größe und Abhängigkeiten folgt: Zeigerliste oder Element
    rest: Fmt,
}

unsafe fn string_len(mem: usize, t: u8) -> usize {
    if Ndr::unit(t) == 2 {
        wstr_len(mem as *const u16)
    } else {
        libc::strlen(mem as *const _)
    }
}
/// Wert eines Unterscheidungsfelds
unsafe fn tag_at(mem: usize, kind: u8) -> u32 {
    match simple(kind).map_or(4, |s| s.0) {
        1 if kind == FC_SMALL => *(mem as *const i8) as i32 as u32,
        1 => *(mem as *const u8) as u32,
        2 if kind == FC_SHORT => (mem as *const i16).read_unaligned() as i32 as u32,
        2 => (mem as *const u16).read_unaligned() as u32,
        _ => (mem as *const u32).read_unaligned(),
    }
}

enum Arm {
    Empty,
    Simple(u8),
    Type(Fmt),
}
/// Zweig einer Union und seine Ausrichtung
unsafe fn arm_of(arms: Fmt, tag: u32) -> Res<(usize, Arm)> {
    // Größe im Speicher, dann oben die Ausrichtung und unten die Zahl der Zweige
    let head = u16_at(arms.add(2));
    let (align, n) = (head >> 12, head & 0xFFF);
    let mut p = arms.add(4);
    let mut which = p.add(6 * n);
    for _ in 0..n {
        if u32_at(p) == tag {
            which = p.add(4);
            break;
        }
        p = p.add(6);
    }
    let off = u16_at(which);
    let arm = match off {
        0 => Arm::Empty,
        0xFFFF => return Err(RPC_S_INVALID_TAG),
        o if o & 0xFF00 == 0x8000 => Arm::Simple(o as u8),
        _ => Arm::Type(which.offset(i16_at(which))),
    };
    Ok((if align == 0 { 1 } else { align + 1 }, arm))
}

enum Member {
    Simple(u8),
    Pointer(Fmt),
    Type(Fmt),
}
/// Geht die Bestandteile einer Struktur durch, die sich nicht am Stück kopieren lässt
struct Members {
    p: Fmt,
    pointers: Fmt,
    start: usize,
    at: usize,
}
impl Members {
    unsafe fn new(f: Fmt, mem: usize) -> Members {
        let off = f.add(6);
        Members { p: f.add(8), pointers: off.offset(i16_at(off)), start: mem, at: mem }
    }
    unsafe fn next(&mut self, ndr: &Ndr) -> Res<Option<(usize, Member)>> {
        loop {
            let t = *self.p;
            self.p = self.p.add(1);
            match t {
                FC_END => return Ok(None),
                FC_PAD => {}
                FC_ALIGNM2..=FC_ALIGNM8 => self.at = self.start + (self.at - self.start).next_multiple_of(2 << (t - FC_ALIGNM2)),
                FC_STRUCTPAD1..=FC_STRUCTPAD7 => self.at += (t - FC_STRUCTPAD1) as usize + 1,
                FC_POINTER => {
                    let (at, f) = (self.at, self.pointers);
                    self.pointers = self.pointers.add(4);
                    self.at += wow::ptr_size();
                    return Ok(Some((at, Member::Pointer(f))));
                }
                FC_EMBEDDED_COMPLEX => {
                    self.at += *self.p as usize;
                    let off = self.p.add(1);
                    let f = off.offset(i16_at(off));
                    self.p = self.p.add(3);
                    let at = self.at;
                    self.at += ndr.size(f)?;
                    return Ok(Some((at, Member::Type(f))));
                }
                t => {
                    let Some((size, _)) = simple(t) else { return Err(unsupported(t)) };
                    let at = self.at;
                    self.at += size;
                    return Ok(Some((at, Member::Simple(t))));
                }
            }
        }
    }
}
