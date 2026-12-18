//! C++-Ausnahmen nach MSVC-x86-ABI für 32-Bit-Programme (W9, D-030).
//!
//! `_CxxThrowException` löst die SEH-Ausnahme 0xE06D7363 mit drei Parametern aus
//! (Magie 0x19930520, Objekt, ThrowInfo). Jede Funktion mit try/catch hängt einen Eintrag in die
//! FS:[0]-Kette, dessen Handler mit FuncInfo in eax nach `__CxxFrameHandler3` springt.
//! Rahmen: Eintrag bei ebp-0x0C (Next, Handler, State bei ebp-4), gesicherter esp bei ebp-0x10.
//! Alle Zeiger in den Tabellen sind in x86 absolut (anders als die bildrelativen in x64).
//! Quellen: öffentliche Beschreibungen der MSVC-Datenstrukturen (FuncInfo, UnwindMap,
//! TryBlockMap, HandlerType, ThrowInfo, CatchableType); kein Wine-Code.

#![allow(non_snake_case)]

use super::seh32::{caller_context, debug, exception32, global_unwind, rd, record, segments, wr, CONTEXT_SIZE, C_EBP, C_EIP, C_ESP};
use super::seh32::{EXCEPTION_EXIT_UNWIND, EXCEPTION_UNWINDING};
use crate::wow;
use std::cell::Cell;

const CXX_CODE: u32 = 0xE06D_7363;
const CXX_MAGIC: u32 = 0x1993_0520;
const CONTINUE_SEARCH: u32 = 1;
const HT_REFERENCE: u32 = 8;
const CT_SIMPLE: u32 = 1;

thread_local! {
    /// Gerade behandelte Ausnahme (Objekt, ThrowInfo) für `throw;`
    static CURRENT: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
}

pub(crate) fn override32(name: &str) -> Option<usize> {
    let f: usize = match name {
        "_CxxThrowException" => _CxxThrowException32 as *const () as usize,
        "__CxxFrameHandler3" | "__CxxFrameHandler" => __CxxFrameHandler3_32 as *const () as usize,
        _ => return None,
    };
    Some(f)
}

/// _CxxThrowException(obj, throwinfo); `throw;` übergibt (NULL, NULL)
unsafe extern "win64" fn _CxxThrowException32(obj: usize, ti: usize) {
    let (obj, ti) = if obj == 0 && ti == 0 { CURRENT.with(|c| c.get()) } else { (obj as u32, ti as u32) };
    if ti == 0 {
        eprintln!("nocta-pe: throw; ohne laufende C++-Ausnahme");
        std::process::exit(3);
    }
    let mut ctx = vec![0u64; CONTEXT_SIZE.div_ceil(8)];
    let c = ctx.as_mut_ptr() as usize;
    caller_context(c, 2);
    let mut r = record(CXX_CODE, 1, rd(c, C_EIP), &[CXX_MAGIC, obj, ti]);
    let rec = r.as_mut_ptr() as usize;
    std::mem::forget(ctx);
    exception32(rec, c)
}

/// Zustände des Rahmens bis (ausschließlich) `stop` abwickeln: Aufräumaktionen der UnwindMap
unsafe fn local_unwind(func: usize, ebp: u32, stop: i32) {
    let map = rd(func, 8) as usize;
    loop {
        let state = rd(ebp as usize - 4, 0) as i32;
        if state <= stop || state < 0 || state >= rd(func, 4) as i32 {
            break;
        }
        let e = map + 8 * state as usize;
        wr(ebp as usize - 4, 0, rd(e, 0)); // toState
        let action = rd(e, 4);
        if action != 0 {
            wow::call_with_ebp(action, ebp);
        }
    }
}

/// Name des TypeDescriptor (ab Versatz 8)
unsafe fn type_name(td: u32) -> &'static [u8] {
    std::ffi::CStr::from_ptr((td as usize + 8) as *const std::ffi::c_char).to_bytes()
}

/// Passt der Catch-Typ zur Ausnahme? Liefert den passenden CatchableType.
unsafe fn matches(handler: usize, ti: u32) -> Option<u32> {
    let htype = rd(handler, 4);
    let cta = rd(ti as usize, 12) as usize;
    let n = rd(cta, 0);
    for i in 0..n {
        let ct = rd(cta, 4 + 4 * i as usize);
        let ctype = rd(ct as usize, 4);
        if htype == 0 || htype == ctype || type_name(htype) == type_name(ctype) {
            return Some(ct);
        }
    }
    None
}

/// Objektzeiger an die Basisklasse des CatchableType anpassen (PMD: mdisp, pdisp, vdisp)
unsafe fn adjust(obj: u32, ct: usize) -> u32 {
    let (mdisp, pdisp, vdisp) = (rd(ct, 8) as i32, rd(ct, 12) as i32, rd(ct, 16) as i32);
    let mut p = obj as i32;
    if pdisp >= 0 {
        let vbtable = rd((p + pdisp) as usize, 0) as i32;
        p += pdisp + rd((vbtable + vdisp) as usize, 0) as i32;
    }
    (p + mdisp) as u32
}

unsafe fn copy_object(handler: usize, ct: usize, obj: u32, ebp: u32) {
    let disp = rd(handler, 8) as i32;
    if rd(handler, 4) == 0 || disp == 0 {
        return; // catch(...) oder ohne Namen
    }
    let dest = (ebp as i32 + disp) as usize;
    let adjusted = adjust(obj, ct);
    if rd(handler, 0) & HT_REFERENCE != 0 {
        wr(dest, 0, adjusted);
    } else if rd(ct, 0) & CT_SIMPLE != 0 || rd(ct, 24) == 0 {
        std::ptr::copy_nonoverlapping(adjusted as usize as *const u8, dest as *mut u8, rd(ct, 20) as usize);
    } else {
        wow::thiscall(rd(ct, 24), dest as u32, Some(adjusted));
    }
}

/// __CxxFrameHandler3 (x86), cdecl; FuncInfo kommt in eax (von der Sprungstelle im TEB32 abgelegt)
unsafe extern "win64" fn __CxxFrameHandler3_32(rec: usize, frame: usize, ctx: usize, _disp: usize) -> u32 {
    let func = rd(wow::thread().teb, wow::TEB_EAX) as usize;
    let ebp = frame as u32 + 0x0C;
    if rd(func, 0) & 0xFFFF_FFF0 != 0x1993_0520 {
        return CONTINUE_SEARCH;
    }
    if rd(rec, 4) & (EXCEPTION_UNWINDING | EXCEPTION_EXIT_UNWIND) != 0 {
        local_unwind(func, ebp, -1);
        return CONTINUE_SEARCH;
    }
    if rd(rec, 0) != CXX_CODE || rd(rec, 16) < 3 || rd(rec, 20) != CXX_MAGIC {
        return CONTINUE_SEARCH; // SEH-Ausnahmen fängt catch(...) nur mit /EHa – hier nicht
    }
    let (obj, ti) = (rd(rec, 24), rd(rec, 28));
    let state = rd(ebp as usize - 4, 0) as i32;
    let (ntry, tmap) = (rd(func, 12), rd(func, 16) as usize);
    for t in 0..ntry as usize {
        let tb = tmap + 20 * t;
        let (low, high) = (rd(tb, 0) as i32, rd(tb, 4) as i32);
        if state < low || state > high {
            continue;
        }
        let (ncatch, handlers) = (rd(tb, 12), rd(tb, 16) as usize);
        for h in 0..ncatch as usize {
            let handler = handlers + 16 * h;
            let Some(ct) = matches(handler, ti) else { continue };
            if debug() {
                eprintln!("nocta-pe/cxxeh32: Rahmen {frame:08X} fängt in Zustand {state} (try {low}..{high})");
            }
            copy_object(handler, ct as usize, obj, ebp);
            // Tiefere Rahmen abwickeln, eigene Zustände bis zum try, dann den Catch-Block aufrufen
            global_unwind(frame as u32, rec, ctx);
            local_unwind(func, ebp, low - 1);
            wr(ebp as usize - 4, 0, (high + 1) as u32);
            let outer = CURRENT.with(|c| c.replace((obj, ti)));
            let cont = wow::call_with_ebp(rd(handler, 12), ebp);
            CURRENT.with(|c| c.set(outer));
            // Ausnahmeobjekt zerstören (ThrowInfo.pmfnUnwind)
            let dtor = rd(ti as usize, 4);
            if dtor != 0 {
                wow::thiscall(dtor, obj, None);
            }
            // Fortsetzung hinter dem try/catch: esp aus dem Rahmen, ebp des Rahmens
            let mut c = vec![0u64; CONTEXT_SIZE.div_ceil(8)];
            let cp = c.as_mut_ptr() as usize;
            std::ptr::copy_nonoverlapping(ctx as *const u8, cp as *mut u8, CONTEXT_SIZE);
            wr(cp, C_EIP, cont);
            wr(cp, C_EBP, ebp);
            wr(cp, C_ESP, rd(ebp as usize - 0x10, 0));
            segments(cp);
            wow::restore32(cp as *const u8);
        }
    }
    CONTINUE_SEARCH
}
