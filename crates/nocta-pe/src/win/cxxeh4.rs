#![allow(non_snake_case)]
//! C++-Ausnahmen nach MSVC-ABI, kompaktes Tabellenformat: `__CxxFrameHandler4` (vcruntime140_1).
//! Visual Studio 2019 und später erzeugt es für x64 standardmäßig.
//!
//! Grundlage: Microsofts Beschreibung „Making C++ Exception Handling Smaller On x64“ (C++ Team
//! Blog) und die dort genannten Tabellenstrukturen (FuncInfo4, UWMap4, TryBlockMap4, HandlerMap4,
//! IPtoStateMap4). Unterschiede zum älteren Format (cxxeh.rs):
//! - Zahlen stehen als vorzeichenlose Werte veränderlicher Länge (1–5 Byte) hintereinander.
//! - Jedes catch-Funclet hat eigene Tabellen, die Elternfunktion steht nicht mit darin. Eine
//!   Ausnahme aus einem catch-Block besucht deshalb danach den Rahmen der Elternfunktion; deren
//!   Zustand steht nicht im Rahmen (kein UnwindHelp), sondern wird hier je Thread gemerkt.
//! - Das Abwickeln kann Destruktoren direkt nennen (Objekt im Rahmen oder Zeiger darauf).

use super::cxxeh::{self, CatchableType, Current, HandlerType, ThrowInfo};
use super::seh::{self, Active, DispatcherContext, ExceptionRecord, EXCEPTION_UNWINDING};
use crate::unwind::{self, Context};

const CONTINUE_SEARCH: u32 = 1;
/// So viele Fortsetzungsadressen kann ein Handler nennen; kleinere Rückgabewerte des Funclets
/// sind deren Nummer, größere die Adresse selbst.
const MAX_CONTINUATIONS: u64 = 2;

/// Liest eine Zahl veränderlicher Länge: Die unteren Bits des ersten Bytes nennen die Länge
/// (xxx0 = 1, xx01 = 2, x011 = 3, 0111 = 4, 1111 = 5 Byte), der Rest ist der Wert.
unsafe fn uint(p: &mut u64) -> u32 {
    let b = |i: u64| *((*p + i) as *const u8) as u32;
    let (len, v) = match b(0) & 15 {
        x if x & 1 == 0 => (1, b(0) >> 1),
        x if x & 3 == 1 => (2, (b(0) | b(1) << 8) >> 2),
        x if x & 7 == 3 => (3, (b(0) | b(1) << 8 | b(2) << 16) >> 3),
        7 => (4, (b(0) | b(1) << 8 | b(2) << 16 | b(3) << 24) >> 4),
        _ => (5, b(1) | b(2) << 8 | b(3) << 16 | b(4) << 24),
    };
    *p += len;
    v
}

unsafe fn rva(p: &mut u64) -> u32 {
    let v = (*p as *const u32).read_unaligned();
    *p += 4;
    v
}

unsafe fn byte(p: &mut u64) -> u8 {
    let v = *(*p as *const u8);
    *p += 1;
    v
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Action {
    None,
    /// Destruktor mit dem Objekt bei Rahmen + Versatz
    Object(u32, u32),
    /// Destruktor; bei Rahmen + Versatz steht ein Zeiger auf das Objekt
    Pointer(u32, u32),
    /// Funclet (wie im älteren Format)
    Funclet(u32),
}

#[derive(Debug)]
struct TryBlock {
    low: i32,
    high: i32,
    handlers: u32,
}

struct Handler {
    ht: HandlerType,
    /// Fortsetzungsadressen (RVA)
    cont: Vec<u32>,
}

struct Func {
    base: u64,
    /// RVA der Funktion; Bezugspunkt der Zustandstabelle und der Fortsetzungsadressen
    start: u32,
    /// Rahmen, auf den sich die Versätze beziehen (bei catch-Funclets der der Elternfunktion)
    parent: u64,
    /// Rahmen dieses Aufrufs selbst (Ziel beim Abwickeln)
    frame: u64,
    /// Zustand → (nächster Zustand, Aktion)
    unwind: Vec<(i32, Action)>,
    tries: Vec<TryBlock>,
    /// (Beginn relativ zu `start`, Zustand)
    ip_map: Vec<(u32, i32)>,
    ehs: bool,
    noexcept: bool,
}

unsafe fn read_unwind_map(addr: u64) -> Vec<(i32, Action)> {
    let mut p = addr;
    let n = uint(&mut p);
    let mut starts: Vec<u64> = Vec::with_capacity(n as usize);
    let mut map = Vec::with_capacity(n as usize);
    for _ in 0..n {
        let at = p;
        let v = uint(&mut p);
        let action = match v & 3 {
            0 => Action::None,
            1 => {
                let f = rva(&mut p);
                Action::Object(f, uint(&mut p))
            }
            2 => {
                let f = rva(&mut p);
                Action::Pointer(f, uint(&mut p))
            }
            _ => Action::Funclet(rva(&mut p)),
        };
        // Der nächste Zustand ist als Abstand (in Byte) zurück zu dessen Eintrag angegeben;
        // zeigt er vor die Tabelle, ist es der Zustand -1.
        let next = at.wrapping_sub((v >> 2) as u64);
        let to = starts.binary_search(&next).map_or(-1, |i| i as i32);
        starts.push(at);
        map.push((to, action));
    }
    map
}

unsafe fn read_tries(addr: u64) -> Vec<TryBlock> {
    let mut p = addr;
    let n = uint(&mut p);
    (0..n)
        .map(|_| {
            let (low, high, _catch_high) = (uint(&mut p) as i32, uint(&mut p) as i32, uint(&mut p));
            TryBlock { low, high, handlers: rva(&mut p) }
        })
        .collect()
}

unsafe fn read_handlers(addr: u64, func_start: u32) -> Vec<Handler> {
    let mut p = addr;
    let n = uint(&mut p);
    (0..n)
        .map(|_| {
            let h = byte(&mut p);
            let adjectives = if h & 1 != 0 { uint(&mut p) } else { 0 };
            let type_desc = if h & 2 != 0 { rva(&mut p) } else { 0 };
            let obj = if h & 4 != 0 { uint(&mut p) } else { 0 };
            let handler = rva(&mut p);
            let n_cont = h >> 4 & 3;
            let is_rva = h & 8 != 0;
            let cont = (0..n_cont).map(|_| if is_rva { rva(&mut p) } else { func_start.wrapping_add(uint(&mut p)) }).collect();
            Handler { ht: HandlerType { adjectives, type_desc, disp_catch_obj: obj as i32, handler, disp_frame: 0 }, cont }
        })
        .collect()
}

unsafe fn read_ip_map(addr: u64) -> Vec<(u32, i32)> {
    let mut p = addr;
    let n = uint(&mut p);
    let mut ip = 0u32;
    (0..n)
        .map(|_| {
            ip = ip.wrapping_add(uint(&mut p));
            (ip, uint(&mut p) as i32 - 1)
        })
        .collect()
}

unsafe fn read_func(establisher: u64, dc: &DispatcherContext) -> Func {
    let base = dc.image_base;
    let mut data = dc.handler_data;
    let mut p = base + rva(&mut data) as u64;
    let h = byte(&mut p);
    let (is_catch, separated, bbt, has_unwind, has_try) = (h & 1 != 0, h & 2 != 0, h & 4 != 0, h & 8 != 0, h & 16 != 0);
    if bbt {
        uint(&mut p);
    }
    let unwind = if has_unwind { read_unwind_map(base + rva(&mut p) as u64) } else { Vec::new() };
    let tries = if has_try { read_tries(base + rva(&mut p) as u64) } else { Vec::new() };
    let ip = rva(&mut p);
    let (chunk, primary) = unwind::function_starts(base as usize, dc.function_entry as *const _);
    let (mut start, mut ip_map) = (primary, Vec::new());
    if separated {
        // Auf mehrere Stücke verteilte Funktion: je Stück eine eigene Zustandstabelle
        let mut s = base + ip as u64;
        for _ in 0..uint(&mut s) {
            let (seg, map) = (rva(&mut s), rva(&mut s));
            if seg == chunk || (seg == primary && ip_map.is_empty()) {
                start = seg;
                ip_map = read_ip_map(base + map as u64);
            }
        }
    } else if ip != 0 {
        ip_map = read_ip_map(base + ip as u64);
    }
    let parent = if is_catch {
        let disp = uint(&mut p);
        ((establisher + disp as u64) as *const u64).read_unaligned()
    } else {
        establisher
    };
    Func { base, start, parent, frame: establisher, unwind, tries, ip_map, ehs: h & 32 != 0, noexcept: h & 64 != 0 }
}

impl Func {
    fn state(&self, control_pc: u64) -> i32 {
        // Läuft gerade ein catch-Block dieses Aufrufs, gilt der Zustand außerhalb des try
        if let Some(s) = cxxeh::parent_state(self.frame) {
            return s;
        }
        let off = (control_pc.wrapping_sub(self.base) as u32).wrapping_sub(self.start);
        self.ip_map.iter().take_while(|e| e.0 <= off).last().map_or(-1, |e| e.1)
    }

    fn outside(&self, state: i32) -> i32 {
        usize::try_from(state).ok().and_then(|s| self.unwind.get(s)).map_or(-1, |e| e.0)
    }

    unsafe fn unwind_to_state(&self, from: i32, to: i32) {
        let mut s = from;
        while s > to {
            let Some(&(next, action)) = self.unwind.get(s as usize) else { break };
            match action {
                Action::None => {}
                Action::Object(f, disp) => {
                    let f: extern "win64" fn(u64) = std::mem::transmute(self.base + f as u64);
                    f(self.parent + disp as u64);
                }
                Action::Pointer(f, disp) => {
                    let f: extern "win64" fn(u64) = std::mem::transmute(self.base + f as u64);
                    f(((self.parent + disp as u64) as *const u64).read_unaligned());
                }
                Action::Funclet(f) => {
                    let a = self.base + f as u64;
                    let f: extern "win64" fn(u64, u64) = std::mem::transmute(a);
                    f(a, self.parent);
                }
            }
            s = next;
        }
    }
}

pub unsafe extern "win64" fn __CxxFrameHandler4(
    rec: *mut ExceptionRecord,
    establisher: usize,
    ctx: *mut Context,
    dc: *mut DispatcherContext,
) -> u32 {
    let (r, d) = (&mut *rec, &*dc);
    let f = read_func(establisher as u64, d);
    let state = f.state(d.control_pc);
    if r.flags & EXCEPTION_UNWINDING != 0 {
        f.unwind_to_state(state, -1);
        return CONTINUE_SEARCH;
    }
    let is_cxx = cxxeh::is_cxx(r);
    if !is_cxx && f.ehs {
        return CONTINUE_SEARCH;
    }
    let (obj, info, exc_base) = if is_cxx { (r.info[1], r.info[2], if r.nparams >= 4 { r.info[3] } else { 0 }) } else { (0, 0, 0) };
    let ti: Option<ThrowInfo> = (info != 0).then(|| (info as *const ThrowInfo).read_unaligned());
    for tb in f.tries.iter().filter(|t| (t.low..=t.high).contains(&state)) {
        for h in read_handlers(f.base + tb.handlers as u64, f.start) {
            if let Some(ct) = cxxeh::find_match(f.base, &h.ht, ti.as_ref(), exc_base) {
                catch(&f, tb, &h, ct, r, &*ctx, (obj, info, exc_base));
            }
        }
    }
    if f.noexcept {
        cxxeh::terminate(&format!("Ausnahme verlässt eine noexcept-Funktion ({})", seh::describe(r)));
    }
    CONTINUE_SEARCH
}

/// Fängt die Ausnahme (kehrt nie zurück); Ablauf wie `cxxeh::catch_it`.
unsafe fn catch(
    f: &Func,
    tb: &TryBlock,
    h: &Handler,
    ct: Option<CatchableType>,
    rec: &mut ExceptionRecord,
    fault: &Context,
    (obj, info, exc_base): (u64, u64, u64),
) -> ! {
    let target = seh::unwind_nested(fault.clone(), f.frame, rec);
    let outside = f.outside(tb.low);
    f.unwind_to_state(f.state(target.rip()), outside);
    if let Some(ct) = ct {
        cxxeh::copy_catch_object(f.base, f.parent, &h.ht, &ct, exc_base, obj);
    }
    let marker = 0u8;
    let marker = &marker as *const u8 as usize;
    cxxeh::enter_catch(Current {
        obj,
        info,
        base: exc_base,
        record: rec as *const _ as usize,
        marker,
        transferred: false,
        parent: Some((f.frame, outside)),
    });
    // Ausnahmen aus dem Funclet besuchen als Nächstes wieder diesen Rahmen, nun im Zustand `outside`
    seh::push_active(Active { unwinding: false, fault: target.clone(), frame: target.clone(), after: target.clone(), marker });
    let addr = f.base + h.ht.handler as u64;
    let funclet: extern "win64" fn(u64, u64) -> u64 = std::mem::transmute(addr);
    let ret = funclet(addr, f.parent);
    seh::pop_active();
    cxxeh::leave_catch();
    let cont = match h.cont.get(ret as usize) {
        Some(&c) if ret < MAX_CONTINUATIONS => f.base + c as u64,
        _ => ret,
    };
    let mut fin = target;
    fin.set_rip(cont);
    seh::restore(&fin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variable_length_numbers() {
        for (bytes, len, value) in [
            (&[0x0Au8, 0, 0, 0, 0][..], 1, 5u32),
            (&[0xFE, 0, 0, 0, 0], 1, 127),
            (&[0x01, 0x02, 0, 0, 0], 2, 128),
            (&[0x03, 0x00, 0x02, 0, 0], 3, 0x4000),
            (&[0x07, 0x00, 0x00, 0x02, 0], 4, 0x20_0000),
            (&[0x0F, 0x78, 0x56, 0x34, 0x12], 5, 0x1234_5678),
        ] {
            let mut p = bytes.as_ptr() as u64;
            // SAFETY: Puffer ist 5 Byte lang.
            assert_eq!(unsafe { uint(&mut p) }, value);
            assert_eq!(p - bytes.as_ptr() as u64, len);
        }
    }

    #[test]
    fn unwind_map_links_states_by_byte_distance() {
        // Zustand 0 → -1 (Abstand 1 vor die Tabelle), 1 → 0 (Objekt), 2 → 0 (Funclet)
        let e0 = [(1u8 << 2) << 1];
        let e1 = [(1 << 2 | 1) << 1, 0x10, 0, 0, 0, 0x20 << 1]; // Abstand 1 Byte
        let e2 = [(7 << 2 | 3) << 1, 0x30, 0, 0, 0]; // Abstand 1 + 6 Byte
        let t: Vec<u8> = [&[3 << 1][..], &e0, &e1, &e2, &[0; 4]].concat();
        // SAFETY: vollständige Tabelle im Puffer.
        let m = unsafe { read_unwind_map(t.as_ptr() as u64) };
        assert_eq!(m, [(-1, Action::None), (0, Action::Object(0x10, 0x20)), (0, Action::Funclet(0x30))]);
    }
}
