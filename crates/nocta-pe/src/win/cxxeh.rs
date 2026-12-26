#![allow(non_snake_case)]
//! C++-Ausnahmen nach MSVC-ABI (x64, vcruntime140): `_CxxThrowException` und
//! `__CxxFrameHandler3`. Grundlage sind die öffentlich dokumentierten Datenstrukturen der
//! MSVC-Ausnahmetabellen (FuncInfo, UnwindMap, TryBlockMap, HandlerType, ThrowInfo,
//! CatchableType), wie sie auch LLVM für das Ziel x86_64-pc-windows-msvc erzeugt.
//!
//! Ablauf eines `throw`:
//! 1. `_CxxThrowException(obj, ThrowInfo)` löst SEH-Ausnahme 0xE06D7363 mit vier Parametern
//!    aus (Magic, Objekt, ThrowInfo, Image-Basis).
//! 2. Beim Verteilen sucht `__CxxFrameHandler3` je Frame anhand des aktuellen Zustands
//!    (IP→Zustand-Tabelle bzw. UnwindHelp) passende try-Blöcke und catch-Typen.
//! 3. Treffer: innere Frames abwickeln (deren Destruktoren laufen), im Ziel-Frame lokal bis zum
//!    try-Block abwickeln, Ausnahmeobjekt in das catch-Objekt kopieren, catch-Funclet rufen,
//!    Ausnahmeobjekt zerstören und an der vom Funclet gelieferten Adresse fortsetzen.
//!
//! Das kompakte Format neuerer MSVC-Versionen (`__CxxFrameHandler4`) steht in cxxeh4.rs.
//! Offen (KI-PE-001): Ausnahmespezifikationen, WinRT-Ausnahmen, `std::current_exception`.

use super::seh::{self, Active, DispatcherContext, ExceptionRecord, EXCEPTION_UNWINDING};
use crate::unwind::Context;
use std::cell::RefCell;

const CXX_EXCEPTION: u32 = 0xE06D_7363; // 'msc' | 0xE0000000
const MAGIC1: u64 = 0x1993_0520;
#[allow(dead_code)]
const MAGIC2: u64 = 0x1993_0521; // mit Ausnahmespezifikationen
const MAGIC3: u64 = 0x1993_0522;

const DISPOSITION_CONTINUE_SEARCH: u32 = 1;

// HandlerType.adjectives
const HT_CONST: u32 = 1;
const HT_VOLATILE: u32 = 2;
const HT_REFERENCE: u32 = 8;
// ThrowInfo.attributes
const TI_CONST: u32 = 1;
const TI_VOLATILE: u32 = 2;
// CatchableType.properties
const CT_SIMPLE_TYPE: u32 = 1;
const CT_BY_REFERENCE_ONLY: u32 = 2;
const CT_HAS_VIRTUAL_BASE: u32 = 4;

#[repr(C)]
#[derive(Clone, Copy)]
struct FuncInfo {
    magic: u32,
    max_state: i32,
    unwind_map: u32,
    n_try_blocks: u32,
    try_block_map: u32,
    n_ip_map: u32,
    ip_to_state: u32,
    disp_unwind_help: i32,
    es_type_list: u32,
    eh_flags: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct UnwindMapEntry {
    to_state: i32,
    action: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TryBlock {
    try_low: i32,
    try_high: i32,
    catch_high: i32,
    n_catches: i32,
    handlers: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct HandlerType {
    pub(super) adjectives: u32,
    pub(super) type_desc: u32,
    pub(super) disp_catch_obj: i32,
    pub(super) handler: u32,
    pub(super) disp_frame: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct ThrowInfo {
    attributes: u32,
    unwind: u32,
    forward_compat: u32,
    catchable_types: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Pmd {
    mdisp: i32,
    pdisp: i32,
    vdisp: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct CatchableType {
    properties: u32,
    type_desc: u32,
    this_disp: Pmd,
    size: i32,
    copy_fn: u32,
}

/// Gerade behandelte Ausnahme (für `throw;` und das Zerstören nach dem catch).
#[derive(Clone, Copy)]
pub(super) struct Current {
    pub(super) obj: u64,
    pub(super) info: u64,
    pub(super) base: u64,
    /// EXCEPTION_RECORD; liegt auf dem Stapel unterhalb des laufenden catch-Blocks
    pub(super) record: usize,
    /// Stackadresse des Rust-Frames, in dem das catch-Funclet läuft
    pub(super) marker: usize,
    /// Objekt wird von einem äußeren catch weiterbehandelt (rethrow) – nicht hier zerstören
    pub(super) transferred: bool,
    /// Rahmen des try-Blocks und dessen Zustand außerhalb davon, solange der catch-Block läuft
    pub(super) parent: Option<(u64, i32)>,
}

thread_local! {
    static CURRENT: RefCell<Vec<Current>> = const { RefCell::new(Vec::new()) };
    /// Geworfene, noch nicht gefangene Ausnahmen (std::uncaught_exceptions)
    static UNCAUGHT: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    static PARAMS: RefCell<[u64; 4]> = const { RefCell::new([0; 4]) };
}

unsafe fn rd<T: Copy>(addr: u64) -> T {
    std::ptr::read_unaligned(addr as *const T)
}

// ---- throw ----------------------------------------------------------------------------------

/// Bereitet die Parameter von 0xE06D7363 vor; `info == 0` heißt `throw;` (aktuelle Ausnahme).
extern "win64" fn prepare_throw(obj: u64, info: u64) -> *const u64 {
    let (obj, info, base) = if info == 0 {
        match CURRENT.with(|c| c.borrow().last().copied()) {
            Some(cur) => (cur.obj, cur.info, cur.base),
            None => terminate("throw; ohne aktive Ausnahme"),
        }
    } else {
        let mut base = 0u64;
        let b = crate::unwind::image_for(info).map_or(0, |i| i.base as u64);
        if b != 0 {
            base = b;
        }
        (obj, info, base)
    };
    UNCAUGHT.set(UNCAUGHT.get() + 1);
    PARAMS.with(|p| {
        let mut p = p.borrow_mut();
        *p = [MAGIC1, obj, info, base];
        p.as_ptr()
    })
}

/// `_CxxThrowException(pExceptionObject, pThrowInfo)`: springt mit unverändertem Stack in
/// RaiseException, damit der erfasste Kontext der des werfenden Programmcodes ist.
#[unsafe(naked)]
pub extern "win64" fn _CxxThrowException(_obj: usize, _info: usize) -> ! {
    std::arch::naked_asm!(
        "sub rsp, 0x28",
        "call {prep}",
        "add rsp, 0x28",
        "mov ecx, 0xE06D7363",
        "mov edx, 1",
        "mov r8d, 4",
        "mov r9, rax",
        "jmp {raise}",
        prep = sym prepare_throw,
        raise = sym seh::RaiseException,
    )
}

pub extern "win64" fn __std_terminate() -> ! {
    terminate("std::terminate aufgerufen")
}

pub(super) fn terminate(why: &str) -> ! {
    eprintln!("nocta-pe: {why} – Programm wird beendet (abort).");
    crate::calltrace64::dump_ring();
    super::stdio::flush_all();
    unsafe { libc::_exit(3) }
}

// ---- Rahmenhandler --------------------------------------------------------------------------

struct Frame {
    base: u64,
    fi: FuncInfo,
    /// Establisher-Frame der Elternfunktion (bei Funclets über HandlerType.dispFrame)
    parent: u64,
    /// Rahmen dieses Aufrufs selbst (Ziel beim Abwickeln); nur bei catch-Funclets ungleich `parent`
    frame: u64,
    /// Bei catch-Funclets: Index des try-Blocks, zu dem der catch gehört
    funclet_try: Option<usize>,
}

unsafe fn try_block(f: &Frame, i: usize) -> TryBlock {
    rd(f.base + f.fi.try_block_map as u64 + (i * 20) as u64)
}
unsafe fn handler_type(f: &Frame, tb: &TryBlock, j: usize) -> HandlerType {
    rd(f.base + tb.handlers as u64 + (j * 20) as u64)
}
unsafe fn unwind_entry(f: &Frame, state: i32) -> UnwindMapEntry {
    rd(f.base + f.fi.unwind_map as u64 + (state as u64) * 8)
}

unsafe fn analyze(establisher: u64, dc: &DispatcherContext) -> Option<Frame> {
    let base = dc.image_base;
    let fi: FuncInfo = rd(base + rd::<u32>(dc.handler_data) as u64);
    let magic = fi.magic as u64;
    if !(MAGIC1..=MAGIC3).contains(&magic) {
        return None;
    }
    let mut f = Frame { base, fi, parent: establisher, frame: establisher, funclet_try: None };
    // catch-Funclet? Dann liegt der Rahmen der Elternfunktion bei [establisher + dispFrame].
    let begin = rd::<u32>(dc.function_entry);
    for i in 0..fi.n_try_blocks as usize {
        let tb = try_block(&f, i);
        for j in 0..tb.n_catches.max(0) as usize {
            let ht = handler_type(&f, &tb, j);
            if ht.handler == begin {
                f.parent = rd::<u64>(establisher + ht.disp_frame as u64);
                f.funclet_try = Some(i);
                return Some(f);
            }
        }
    }
    Some(f)
}

/// Prüft dieser Rahmen den try-Block selbst? Ein catch-Funclet nur die in seinem Block
/// geschachtelten; alle äußeren kommen danach beim Rahmen der Elternfunktion an die Reihe.
unsafe fn own_try(f: &Frame, tb: &TryBlock) -> bool {
    f.funclet_try.is_none_or(|i| {
        let outer = try_block(f, i);
        tb.try_low > outer.try_high && tb.try_high <= outer.catch_high
    })
}

unsafe fn current_state(f: &Frame, control_pc: u64) -> i32 {
    // Läuft gerade ein catch-Block dieses Aufrufs, gilt der Zustand außerhalb des try
    if let Some(s) = parent_state(f.frame) {
        return s;
    }
    // Nach einem catch steht der Zustand der Elternfunktion in UnwindHelp (-2 = ungültig)
    if f.funclet_try.is_none() && f.fi.disp_unwind_help != 0 {
        let s: i32 = rd(f.parent.wrapping_add(f.fi.disp_unwind_help as i64 as u64));
        if s != -2 {
            return s;
        }
    }
    let rva = control_pc.wrapping_sub(f.base) as u32;
    let mut state = -1;
    for i in 0..f.fi.n_ip_map as usize {
        let ip: u32 = rd(f.base + f.fi.ip_to_state as u64 + (i * 8) as u64);
        if ip > rva {
            break;
        }
        state = rd(f.base + f.fi.ip_to_state as u64 + (i * 8 + 4) as u64);
    }
    state
}

unsafe fn set_unwind_help(f: &Frame, state: i32) {
    // Das Feld gehört der Elternfunktion; Zustände eines Funclets stehen dort nicht
    if f.fi.disp_unwind_help != 0 && f.funclet_try.is_none() {
        std::ptr::write_unaligned(f.parent.wrapping_add(f.fi.disp_unwind_help as i64 as u64) as *mut i32, state);
    }
}

/// Lokales Abwickeln: Aktionen (Destruktor-Funclets) von `from` bis `to` (ausschließlich).
unsafe fn unwind_to_state(f: &Frame, from: i32, to: i32) {
    let mut state = from;
    let mut guard = 0;
    while state > to && state < f.fi.max_state {
        let e = unwind_entry(f, state);
        set_unwind_help(f, e.to_state);
        if e.action != 0 {
            let funclet: extern "win64" fn(u64, u64) = std::mem::transmute(f.base + e.action as u64);
            funclet(f.base + e.action as u64, f.parent);
        }
        state = e.to_state;
        guard += 1;
        if guard > 100_000 {
            break;
        }
    }
}

unsafe fn c_name(desc: u64) -> &'static [u8] {
    std::ffi::CStr::from_ptr((desc + 16) as *const std::ffi::c_char).to_bytes()
}

/// Passt der geworfene CatchableType `ct` zum Handler `ht`?
unsafe fn type_match(base: u64, ht: &HandlerType, ct: &CatchableType, ti: &ThrowInfo, exc_base: u64) -> bool {
    let hdesc = base + ht.type_desc as u64;
    let tdesc = exc_base + ct.type_desc as u64;
    if hdesc != tdesc && c_name(hdesc) != c_name(tdesc) {
        return false;
    }
    if ct.properties & CT_BY_REFERENCE_ONLY != 0 && ht.adjectives & HT_REFERENCE == 0 {
        return false;
    }
    if ti.attributes & TI_CONST != 0 && ht.adjectives & HT_CONST == 0 {
        return false;
    }
    if ti.attributes & TI_VOLATILE != 0 && ht.adjectives & HT_VOLATILE == 0 {
        return false;
    }
    true
}

/// Fängt der Handler die Ausnahme? `Some(None)` = catch(...), sonst der passende Typ.
pub(super) unsafe fn find_match(base: u64, ht: &HandlerType, ti: Option<&ThrowInfo>, exc_base: u64) -> Option<Option<CatchableType>> {
    if ht.type_desc == 0 || c_name(base + ht.type_desc as u64).is_empty() {
        return Some(None);
    }
    let ti = ti?;
    let cta = exc_base + ti.catchable_types as u64;
    let n: i32 = rd(cta);
    (0..n.max(0) as u64)
        .map(|k| rd::<CatchableType>(exc_base + rd::<u32>(cta + 4 + 4 * k) as u64))
        .find(|ct| type_match(base, ht, ct, ti, exc_base))
        .map(Some)
}

pub(super) fn is_cxx(r: &ExceptionRecord) -> bool {
    r.code == CXX_EXCEPTION && r.nparams >= 3 && (MAGIC1..=MAGIC3).contains(&r.info[0])
}

pub(super) fn uncaught() -> i32 {
    UNCAUGHT.get()
}
pub(super) fn uncaught_cell() -> *mut i32 {
    UNCAUGHT.with(|u| u.as_ptr())
}
/// EXCEPTION_RECORD der gerade behandelten Ausnahme (`__current_exception`, für
/// `std::current_exception`); 0 außerhalb von catch-Blöcken
pub(super) fn current_record() -> usize {
    CURRENT.with(|c| c.borrow().last().map_or(0, |e| e.record))
}

/// Zustand eines Rahmens, dessen catch-Block gerade läuft.
pub(super) fn parent_state(frame: u64) -> Option<i32> {
    CURRENT.with(|c| c.borrow().iter().rev().filter_map(|e| e.parent).find(|p| p.0 == frame).map(|p| p.1))
}

/// Beginn eines catch-Blocks; dieselbe weitergeworfene Ausnahme gehört nun dem neuen Block.
pub(super) fn enter_catch(cur: Current) {
    if cur.obj != 0 {
        UNCAUGHT.set((UNCAUGHT.get() - 1).max(0));
    }
    CURRENT.with(|c| {
        let mut c = c.borrow_mut();
        for e in c.iter_mut().filter(|e| e.obj == cur.obj) {
            e.transferred = true;
        }
        c.push(cur);
    });
}

/// Ende eines catch-Blocks: Ausnahmeobjekt zerstören, außer es lebt nach `throw;` weiter.
pub(super) unsafe fn leave_catch() {
    let cur = CURRENT.with(|c| c.borrow_mut().pop());
    if let Some(cur) = cur.filter(|c| !c.transferred) {
        destroy(&cur);
    }
}

/// vcruntime: Zeiger auf ein Objekt an die Lage einer Basisklasse anpassen (PMD)
unsafe extern "win64" fn __AdjustPointer(p: u64, d: *const Pmd) -> u64 {
    if p == 0 {
        return 0;
    }
    adjust(p, d.read_unaligned())
}
/// vcruntime: __C_specific_handler in `noexcept`-Funktionen; fängt dort niemand, endet das Programm
unsafe extern "win64" fn __C_specific_handler_noexcept(
    rec: *mut ExceptionRecord,
    frame: u64,
    ctx: *mut Context,
    dc: *mut DispatcherContext,
) -> u32 {
    let r = seh::__C_specific_handler(rec, frame, ctx, dc);
    if r == DISPOSITION_CONTINUE_SEARCH && (*rec).flags & (EXCEPTION_UNWINDING | seh::EXCEPTION_EXIT_UNWIND) == 0 {
        terminate(&format!("Ausnahme in einer noexcept-Funktion ({})", seh::describe(&*rec)));
    }
    r
}

unsafe fn adjust(p: u64, d: Pmd) -> u64 {
    let mut r = p.wrapping_add(d.mdisp as i64 as u64);
    if d.pdisp >= 0 {
        let vbtable: u64 = rd(p.wrapping_add(d.pdisp as i64 as u64));
        let off: i32 = rd(vbtable.wrapping_add(d.vdisp as i64 as u64));
        r = r.wrapping_add((off as i64 + d.pdisp as i64) as u64);
    }
    r
}

/// Ausnahmeobjekt in das catch-Objekt der Elternfunktion übernehmen.
pub(super) unsafe fn copy_catch_object(base: u64, parent: u64, ht: &HandlerType, ct: &CatchableType, exc_base: u64, obj: u64) {
    if ht.type_desc == 0 || ht.disp_catch_obj == 0 {
        return;
    }
    let dest = parent.wrapping_add(ht.disp_catch_obj as i64 as u64);
    if ht.adjectives & HT_REFERENCE != 0 {
        std::ptr::write_unaligned(dest as *mut u64, adjust(obj, ct.this_disp));
    } else if ct.properties & CT_SIMPLE_TYPE != 0 {
        std::ptr::copy_nonoverlapping(obj as *const u8, dest as *mut u8, ct.size.max(0) as usize);
        // Zeiger auf Klassen: Zielzeiger auf die Basisklasse verschieben
        let name = c_name(base + ht.type_desc as u64);
        if ct.size == 8 && (name.starts_with(b".PE") || name.starts_with(b".QE") || name.starts_with(b".P")) {
            let p: u64 = rd(dest);
            if p != 0 {
                std::ptr::write_unaligned(dest as *mut u64, adjust(p, ct.this_disp));
            }
        }
    } else if ct.copy_fn == 0 {
        std::ptr::copy_nonoverlapping(adjust(obj, ct.this_disp) as *const u8, dest as *mut u8, ct.size.max(0) as usize);
    } else if ct.properties & CT_HAS_VIRTUAL_BASE != 0 {
        let cp: extern "win64" fn(u64, u64, i32) -> u64 = std::mem::transmute(exc_base + ct.copy_fn as u64);
        cp(dest, adjust(obj, ct.this_disp), 1);
    } else {
        let cp: extern "win64" fn(u64, u64) -> u64 = std::mem::transmute(exc_base + ct.copy_fn as u64);
        cp(dest, adjust(obj, ct.this_disp));
    }
}

unsafe fn destroy(cur: &Current) {
    if cur.obj == 0 || cur.info == 0 {
        return;
    }
    let ti: ThrowInfo = rd(cur.info);
    if ti.unwind != 0 {
        let d: extern "win64" fn(u64) = std::mem::transmute(cur.base + ti.unwind as u64);
        d(cur.obj);
    }
}

/// Von `seh::restore`: catch-Einträge, deren Rust-Frame verlassen wird, beenden.
pub(crate) fn prune(target_rsp: u64) {
    let dead: Vec<Current> = CURRENT.with(|c| {
        let mut c = c.borrow_mut();
        let (keep, dead): (Vec<Current>, Vec<Current>) = c.drain(..).partition(|e| e.marker as u64 > target_rsp);
        *c = keep;
        dead
    });
    for d in dead.iter().filter(|d| !d.transferred) {
        // SAFETY: Objekt und ThrowInfo stammen aus der geworfenen Ausnahme.
        unsafe { destroy(d) };
    }
}

pub unsafe extern "win64" fn __CxxFrameHandler3(
    rec: *mut ExceptionRecord,
    // usize statt u64: die 32-Bit-Fassung (cxxeh32) erbt diese Signatur über den Namen
    establisher: usize,
    ctx: *mut Context,
    dc: *mut DispatcherContext,
) -> u32 {
    let r = &mut *rec;
    let d = &*dc;
    let Some(f) = analyze(establisher as u64, d) else {
        return DISPOSITION_CONTINUE_SEARCH;
    };
    let state = current_state(&f, d.control_pc);

    if r.flags & EXCEPTION_UNWINDING != 0 {
        // Abwickeln: Destruktoren dieses Frames (bei Funclets nur den catch-Bereich verlassen)
        let to = match f.funclet_try {
            Some(i) => {
                let tb = try_block(&f, i);
                unwind_entry(&f, tb.try_low).to_state
            }
            None => -1,
        };
        unwind_to_state(&f, state, to);
        return DISPOSITION_CONTINUE_SEARCH;
    }

    let is_cxx = is_cxx(r);
    if !is_cxx && f.fi.eh_flags & 1 != 0 {
        // /EHs: SEH-Ausnahmen werden von catch(...) nicht gefangen
        return DISPOSITION_CONTINUE_SEARCH;
    }
    let (obj, info, exc_base) = if is_cxx { (r.info[1], r.info[2], if r.nparams >= 4 { r.info[3] } else { 0 }) } else { (0, 0, 0) };
    let ti: Option<ThrowInfo> = (info != 0).then(|| rd(info));

    for i in 0..f.fi.n_try_blocks as usize {
        let tb = try_block(&f, i);
        if state < tb.try_low || state > tb.try_high || !own_try(&f, &tb) {
            continue;
        }
        for j in 0..tb.n_catches.max(0) as usize {
            let ht = handler_type(&f, &tb, j);
            if let Some(ct) = find_match(f.base, &ht, ti.as_ref(), exc_base) {
                catch_it(&f, &tb, &ht, ct, r, &*ctx, obj, info, exc_base);
            }
        }
    }
    DISPOSITION_CONTINUE_SEARCH
}

/// Fängt die Ausnahme im Frame `f` mit Handler `ht` (kehrt nie zurück).
#[allow(clippy::too_many_arguments)]
unsafe fn catch_it(
    f: &Frame,
    tb: &TryBlock,
    ht: &HandlerType,
    ct: Option<CatchableType>,
    rec: &mut ExceptionRecord,
    fault: &Context,
    obj: u64,
    info: u64,
    exc_base: u64,
) -> ! {
    // 1. Innere Frames abwickeln (bis zum Rahmen, in dem der try-Block steht)
    let target = seh::unwind_nested(fault.clone(), f.frame, rec);
    // 2. Lokal bis zum try-Block abwickeln
    let outside = unwind_entry(f, tb.try_low).to_state;
    unwind_to_state(f, current_state(f, target.rip()), outside);
    // Während des catch gilt der Zustand außerhalb des try-Blocks
    set_unwind_help(f, outside);
    // 3. catch-Objekt anlegen
    if let Some(ct) = ct {
        copy_catch_object(f.base, f.parent, ht, &ct, exc_base, obj);
    }
    // 4. catch-Funclet aufrufen; Ausnahmen daraus besuchen als Nächstes wieder diesen Rahmen, nun
    // im Zustand `outside`
    let marker = 0u8;
    let marker_addr = &marker as *const u8 as usize;
    enter_catch(Current {
        obj,
        info,
        base: exc_base,
        record: rec as *const _ as usize,
        marker: marker_addr,
        transferred: false,
        parent: Some((f.frame, outside)),
    });
    seh::push_active(Active { unwinding: false, fault: target.clone(), frame: target.clone(), after: target.clone(), marker: marker_addr });
    let funclet: extern "win64" fn(u64, u64) -> u64 = std::mem::transmute(f.base + ht.handler as u64);
    let cont = funclet(f.base + ht.handler as u64, f.parent);
    seh::pop_active();
    // 5. Ausnahmeobjekt zerstören (außer es wurde weitergeworfen und lebt weiter)
    leave_catch();
    // 6. In der Elternfunktion hinter dem try/catch fortsetzen
    set_unwind_help(f, -2);
    let mut fin = target;
    fin.set_rip(cont);
    seh::restore(&fin)
}

pub fn vcruntime_exports() -> super::ExportTable {
    vec![
        ("_CxxThrowException", _CxxThrowException as *const () as usize),
        ("__CxxFrameHandler3", __CxxFrameHandler3 as *const () as usize),
        ("__CxxFrameHandler4", super::cxxeh4::__CxxFrameHandler4 as *const () as usize),
        ("__AdjustPointer", __AdjustPointer as *const () as usize),
        ("__C_specific_handler_noexcept", __C_specific_handler_noexcept as *const () as usize),
        ("__std_terminate", __std_terminate as *const () as usize),
    ]
}
