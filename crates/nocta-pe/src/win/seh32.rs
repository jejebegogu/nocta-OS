//! Strukturierte Ausnahmen (SEH) für 32-Bit-Programme (W9 Stufe 3, D-030).
//!
//! x86-SEH ist eine verkettete Liste von EXCEPTION_REGISTRATION-Einträgen ab FS:[0] (TEB32),
//! jeder mit Zeiger auf den nächsten und auf eine Behandlungsfunktion (cdecl,
//! `EXCEPTION_DISPOSITION handler(record, frame, context, dispatcher_context)`).
//! Quellen: Microsoft-Dokumentation zu EXCEPTION_RECORD, CONTEXT (x86) und RtlUnwind sowie
//! die öffentliche Beschreibung des x86-Ausnahmeablaufs; kein Wine-Code.
//!
//! Ablauf bei einem Hardwarefehler: Der Signalhandler (über `wow::signal_entry`) legt
//! EXCEPTION_RECORD und CONTEXT wie Windows unter den Stapel des Programms und lässt den
//! Thread in [`exception32`] weiterlaufen (64 Bit, kein Signalkontext mehr). Dort laufen
//! Vektor-Handler, die Kette ab FS:[0] und zuletzt der Top-Level-Filter. „Weiter ausführen“
//! setzt den (ggf. geänderten) CONTEXT per iretq fort.

#![allow(non_snake_case)]

use super::seh::ExceptionRecord;
use crate::wow;

/// CONTEXT (x86): Gesamtgröße und Feldversätze laut winnt.h
pub const CONTEXT_SIZE: usize = 0x2CC;
const C_FLAGS: usize = 0;
const C_GS: usize = 140;
const C_FS: usize = 144;
const C_ES: usize = 148;
const C_DS: usize = 152;
const C_EDI: usize = 156;
const C_ESI: usize = 160;
const C_EBX: usize = 164;
const C_EDX: usize = 168;
const C_ECX: usize = 172;
const C_EAX: usize = 176;
pub(crate) const C_EBP: usize = 180;
pub(crate) const C_EIP: usize = 184;
const C_CS: usize = 188;
const C_EFLAGS: usize = 192;
pub(crate) const C_ESP: usize = 196;
const C_SS: usize = 200;
const CONTEXT_FULL_I386: u32 = 0x0001_0007;
/// FloatSave (FLOATING_SAVE_AREA, 112 Byte) und ExtendedRegisters (FXSAVE-Format, 512 Byte)
const C_FLOAT: usize = 0x1C;
pub(crate) const C_EXTENDED: usize = 0xCC;
const CONTEXT_FLOATING_POINT: u32 = 0x0001_0008;
pub(crate) const CONTEXT_EXTENDED_REGISTERS: u32 = 0x0001_0020;

/// EXCEPTION_RECORD (x86): Code, Flags, Record, Address, NumberParameters, Information[15]
pub const RECORD_SIZE: usize = 80;

const EXCEPTION_NONCONTINUABLE: u32 = 1;
pub(crate) const EXCEPTION_UNWINDING: u32 = 2;
pub(crate) const EXCEPTION_EXIT_UNWIND: u32 = 4;
const EXCEPTION_STACK_INVALID: u32 = 8;
const STATUS_UNWIND: u32 = 0xC000_0027;
const END_OF_CHAIN: u32 = 0xFFFF_FFFF;

pub(crate) fn override32(name: &str) -> Option<usize> {
    let f: usize = match name {
        "RaiseException" => RaiseException32 as *const () as usize,
        "RtlUnwind" => RtlUnwind32 as *const () as usize,
        "UnhandledExceptionFilter" => UnhandledExceptionFilter32 as *const () as usize,
        _ => return None,
    };
    Some(f)
}

pub(crate) unsafe fn rd(p: usize, off: usize) -> u32 {
    ((p + off) as *const u32).read_unaligned()
}
pub(crate) unsafe fn wr(p: usize, off: usize, v: u32) {
    ((p + off) as *mut u32).write_unaligned(v)
}

pub(crate) fn record(code: u32, flags: u32, address: u32, params: &[u32]) -> [u32; RECORD_SIZE / 4] {
    let mut r = [0u32; RECORD_SIZE / 4];
    r[0] = code;
    r[1] = flags;
    r[3] = address;
    let n = params.len().min(15);
    r[4] = n as u32;
    r[5..5 + n].copy_from_slice(&params[..n]);
    r
}

/// Vom Signalhandler gerufen: Record und Kontext unter den 32-Bit-Stapel legen und den Thread
/// in `exception32` fortsetzen lassen.
///
/// # Safety
/// `uc` ist der ucontext eines Signals aus dem 32-Bit-Code dieses Threads.
pub(crate) unsafe fn redirect(uc: &mut libc::ucontext_t, code: u32, params: &[u64]) {
    let esp = uc.uc_mcontext.gregs[libc::REG_RSP as usize] as u32;
    let eip = uc.uc_mcontext.gregs[libc::REG_RIP as usize] as u32;
    // Abstand zum Stapel des Programms (Windows legt die Strukturen ebenso darunter)
    let ctx = (esp as usize - 512 - CONTEXT_SIZE) & !15;
    let rec = (ctx - RECORD_SIZE) & !15;
    let new_sp = (rec - 64) & !15;
    context_of(uc, ctx);
    segments(ctx);
    let g = &mut uc.uc_mcontext.gregs;
    let p: Vec<u32> = params.iter().map(|&v| v as u32).collect();
    let r = record(code, 0, eip, &p);
    std::ptr::copy_nonoverlapping(r.as_ptr() as *const u8, rec as *mut u8, RECORD_SIZE);
    // In 64 Bit (CS 0x33) bei exc_entry weiter; FS zeigt dort noch auf den TEB32
    let csgsfs = g[libc::REG_CSGSFS as usize] as u64;
    g[libc::REG_CSGSFS as usize] = ((csgsfs & !0xFFFF) | 0x33) as i64;
    g[libc::REG_RIP as usize] = wow::exception_entry() as i64;
    g[libc::REG_RSP as usize] = new_sp as i64;
    g[libc::REG_RDI as usize] = rec as i64;
    g[libc::REG_RSI as usize] = ctx as i64;
}

/// Lage der Register im CONTEXT (x86) und im Signalrahmen
const REGISTERS: [(usize, i32); 10] = [
    (C_EDI, libc::REG_RDI),
    (C_ESI, libc::REG_RSI),
    (C_EBX, libc::REG_RBX),
    (C_EDX, libc::REG_RDX),
    (C_ECX, libc::REG_RCX),
    (C_EAX, libc::REG_RAX),
    (C_EBP, libc::REG_RBP),
    (C_EFLAGS, libc::REG_EFL),
    (C_EIP, libc::REG_RIP),
    (C_ESP, libc::REG_RSP),
];

/// CONTEXT (x86) aus einem Signalrahmen, ohne Segmente
unsafe fn context_of(uc: &libc::ucontext_t, ctx: usize) {
    std::ptr::write_bytes(ctx as *mut u8, 0, CONTEXT_SIZE);
    wr(ctx, C_FLAGS, CONTEXT_FULL_I386);
    for (off, r) in REGISTERS {
        wr(ctx, off, uc.uc_mcontext.gregs[r as usize] as u32);
    }
    if !uc.uc_mcontext.fpregs.is_null() {
        save_fpu(ctx, uc.uc_mcontext.fpregs as *const u8);
    }
}

/// Teile des CONTEXT (x86) je ContextFlags: (Bit, Lage, Länge)
const PARTS: [(u32, usize, usize); 6] = [
    (1, C_EBP, 24),          // CONTROL: Ebp, Eip, SegCs, EFlags, Esp, SegSs
    (2, C_EDI, 24),          // INTEGER: Edi bis Eax
    (4, C_GS, 16),           // SEGMENTS: Gs, Fs, Es, Ds
    (8, C_FLOAT, 112),       // FLOATING_POINT
    (0x20, C_EXTENDED, 512), // EXTENDED_REGISTERS
    (0x10, 4, 24),           // DEBUG_REGISTERS: Dr0 bis Dr7, immer 0
];

/// GetThreadContext eines angehaltenen Threads. `caller` ist der Stand beim Aufruf einer eingebauten
/// Funktion, falls er gerade in einer steht.
///
/// # Safety
/// `uc` ist der Signalrahmen des Threads, `out` ein CONTEXT mit gesetzten ContextFlags.
pub(super) unsafe fn read_context(uc: &libc::ucontext_t, caller: usize, out: usize) -> bool {
    let mut own = vec![0u32; CONTEXT_SIZE / 4];
    let from = if uc.uc_mcontext.gregs[libc::REG_CSGSFS as usize] as u16 == 0x23 {
        context_of(uc, own.as_mut_ptr() as usize);
        segments(own.as_ptr() as usize);
        own.as_ptr() as usize
    } else {
        caller
    };
    for (bit, at, len) in PARTS {
        if rd(out, C_FLAGS) & bit != 0 {
            std::ptr::copy_nonoverlapping((from + at) as *const u8, (out + at) as *mut u8, len);
        }
    }
    true
}

/// SetThreadContext: Register, die ContextFlags nennt, in den Signalrahmen schreiben
///
/// # Safety
/// Wie [`read_context`]; der Thread steht im 32-Bit-Code.
pub(super) unsafe fn write_context(uc: &mut libc::ucontext_t, ctx: usize) {
    let flags = rd(ctx, C_FLAGS);
    for (off, r) in REGISTERS {
        let bit = if off < C_EBP { 2 } else { 1 };
        if flags & bit != 0 {
            uc.uc_mcontext.gregs[r as usize] = rd(ctx, off) as i64;
        }
    }
    if flags & 0x20 != 0 && !uc.uc_mcontext.fpregs.is_null() {
        // Bytes 464 bis 511 gehören dem Kernel
        std::ptr::copy_nonoverlapping((ctx + C_EXTENDED) as *const u8, uc.uc_mcontext.fpregs as *mut u8, 464);
    }
}

/// Gleitkomma-/SSE-Zustand aus dem Signalrahmen (FXSAVE-Abbild) in den x86-CONTEXT übernehmen
unsafe fn save_fpu(ctx: usize, fx: *const u8) {
    std::ptr::copy_nonoverlapping(fx, (ctx + C_EXTENDED) as *mut u8, 512);
    let r16 = |o: usize| std::ptr::read_unaligned(fx.add(o) as *const u16) as u32;
    let r32 = |o: usize| std::ptr::read_unaligned(fx.add(o) as *const u32);
    // Abgekürztes Tag-Byte (1 = belegt) → volles Tag-Wort (00 gültig, 11 leer); Sonderwerte
    // (Null/unendlich) werden als gültig gemeldet
    let ftw = *fx.add(4);
    let mut tag = 0u32;
    for i in 0..8 {
        if ftw & (1 << i) == 0 {
            tag |= 3 << (2 * i);
        }
    }
    let f = ctx + C_FLOAT;
    wr(f, 0, r16(0)); // ControlWord
    wr(f, 4, r16(2)); // StatusWord
    wr(f, 8, tag);
    wr(f, 12, r32(8)); // ErrorOffset (FIP)
    wr(f, 16, r16(12) | (r16(6) & 0x7FF) << 16); // ErrorSelector (FCS) | Opcode
    wr(f, 20, r32(16)); // DataOffset (FDP)
    wr(f, 24, r16(20)); // DataSelector
    for i in 0..8 {
        std::ptr::copy_nonoverlapping(fx.add(32 + 16 * i), (f + 28 + 10 * i) as *mut u8, 10);
    }
    wr(ctx, C_FLAGS, rd(ctx, C_FLAGS) | CONTEXT_FLOATING_POINT | CONTEXT_EXTENDED_REGISTERS);
}

pub(crate) unsafe fn segments(ctx: usize) {
    let t = wow::thread();
    wr(ctx, C_CS, 0x23);
    wr(ctx, C_SS, 0x2B);
    wr(ctx, C_DS, 0x2B);
    wr(ctx, C_ES, 0x2B);
    wr(ctx, C_FS, t.fs_sel as u32);
    wr(ctx, C_GS, 0);
}

// EXCEPTION_DISPOSITION: Antwort eines Handlers
const CONTINUE_SEARCH: u32 = 1;
const NESTED_EXCEPTION: u32 = 2;
const COLLIDED_UNWIND: u32 = 3;
/// Merkmal im Record: ein Handler weiter innen läuft noch
const EXCEPTION_NESTED_CALL: u32 = 0x10;

/// Eintrag, den der Verteiler während eines Handlers selbst in die Kette hängt. Die C++-Laufzeit
/// von MSVC setzt ihn voraus: Sie merkt sich vor RtlUnwind den Anfang der Kette, hängt ihn danach
/// wieder vor den fangenden Rahmen und nimmt ihn nach dem Catch-Block heraus. Ohne eigenen Eintrag
/// zeigt der fangende Rahmen danach auf sich selbst.
#[repr(C)]
struct DispatchFrame {
    next: u32,
    handler: u32,
    /// Rahmen, dessen Handler gerade läuft
    running: u32,
    unwinding: u32,
}

/// Behandlungsfunktion von [`DispatchFrame`] (cdecl): eine Ausnahme im Handler meldet sich als
/// verschachtelt, ein zweites Abwickeln während des ersten als zusammengestoßen.
unsafe extern "win64" fn dispatch_frame_handler(rec: usize, frame: usize, _ctx: usize, disp: usize) -> u32 {
    let own = &*(frame as *const DispatchFrame);
    let unwinding = rd(rec, 4) & (EXCEPTION_UNWINDING | EXCEPTION_EXIT_UNWIND) != 0;
    if unwinding != (own.unwinding != 0) {
        return CONTINUE_SEARCH;
    }
    wr(disp, 0, own.running);
    if unwinding {
        COLLIDED_UNWIND
    } else {
        NESTED_EXCEPTION
    }
}

/// Handler der Kette mit Record/Kontext aufrufen (cdecl, vier Argumente). Liefert die Antwort und
/// den Rahmen aus dem DispatcherContext.
unsafe fn call_handler(handler: u32, rec: usize, frame: u32, ctx: usize, unwinding: bool) -> (u32, u32) {
    let teb = wow::thread().teb;
    let disp: u32 = 0;
    let own = DispatchFrame {
        next: rd(teb, 0),
        handler: wow::native_thunk_cdecl(dispatch_frame_handler as *const () as usize, b"wwww"),
        running: frame,
        unwinding: unwinding as u32,
    };
    let at = &own as *const DispatchFrame as usize;
    wr(teb, 0, at as u32);
    let r = wow::call32(handler, &[rec as u32, frame, ctx as u32, &disp as *const u32 as u32]) as u32;
    // Hat der Handler selbst abgewickelt, gilt seine Kette
    if rd(teb, 0) == at as u32 {
        wr(teb, 0, rd(at, 0));
    }
    (r, rd(&disp as *const u32 as usize, 0))
}

pub(crate) fn debug() -> bool {
    static D: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *D.get_or_init(|| std::env::var_os("NOCTA_PE_SEHDEBUG").is_some())
}

/// Verteilt eine Ausnahme im 32-Bit-Code (läuft auf dem Stapel des Programms, nicht im Signal).
pub extern "sysv64" fn exception32(rec: usize, ctx: usize) -> ! {
    // SAFETY: Record und Kontext liegen auf dem Stapel dieses Threads (redirect/RaiseException)
    unsafe {
        let code = rd(rec, 0);
        if debug() {
            crate::calltrace64::line(&format!("nocta-pe/seh32: Ausnahme {code:08X} bei {:08X}", rd(rec, 12)));
            if code & 0xFFFF_0000 == 0xC06D_0000 && rd(rec, 16) >= 1 {
                // Verzögertes Laden gescheitert: DelayLoadInfo {cb, pidd, ppfn, szDll, {byName, szProc}}
                let info = rd(rec, 20) as usize;
                let dll = super::cstr_bytes(rd(info, 12) as usize as *const u8);
                let by_name = rd(info, 16) != 0;
                let p = rd(info, 20);
                let what = if by_name {
                    String::from_utf8_lossy(super::cstr_bytes(p as usize as *const u8)).into_owned()
                } else {
                    format!("#{p}")
                };
                crate::calltrace64::line(&format!("nocta-pe/seh32: verzögertes Laden: {}!{what}", String::from_utf8_lossy(dll)));
            }
            if code == 0xE06D_7363 && rd(rec, 16) >= 3 {
                // C++-Ausnahme von MSVC: Objekt und ThrowInfo (Offset 12 = Liste der fangbaren Typen)
                let (obj, info) = (rd(rec, 24) as usize, rd(rec, 28) as usize);
                let text = if info == 0 {
                    "weitergeworfen".to_string()
                } else {
                    let list = rd(info, 12) as usize;
                    let kind = rd(rd(list, 4) as usize, 4) as usize;
                    let name = String::from_utf8_lossy(super::cstr_bytes((kind + 8) as *const u8)).into_owned();
                    let words: Vec<String> = (0..6).map(|i| format!("{:08X}", rd(obj, 4 * i))).collect();
                    format!("{name} {}", words.join(" "))
                };
                crate::calltrace64::line(&format!("nocta-pe/seh32: C++-Ausnahme {text}"));
            }
            if code == 0x0EED_FADE && rd(rec, 16) >= 2 {
                // Delphi-Ausnahme: Parameter 1 = Objekt; Klassenname über VMT-56 (ShortString),
                // Exception.FMessage (UnicodeString) bei Objekt+4
                let obj = rd(rec, 24) as usize;
                let vmt = rd(obj, 0) as usize;
                let name_p = rd(vmt.wrapping_sub(56), 0) as usize;
                let len = *(name_p as *const u8) as usize;
                let name = String::from_utf8_lossy(std::slice::from_raw_parts((name_p + 1) as *const u8, len.min(64))).into_owned();
                let m = rd(obj, 4) as usize;
                let msg = if m == 0 {
                    String::new()
                } else {
                    let n = rd(m - 4, 0) as usize;
                    String::from_utf16_lossy(std::slice::from_raw_parts(m as *const u16, n.min(400)))
                };
                crate::calltrace64::line(&format!("nocta-pe/seh32: Delphi-Ausnahme {name}: {msg}"));
            }
        }
        // 1. Vektor-Handler (EXCEPTION_POINTERS)
        let ptrs = [rec as u32, ctx as u32];
        if call_vectored(&super::seh::VECTORED, &ptrs) {
            continue_with(rec, ctx);
        }
        // 2. Kette ab FS:[0]
        let teb = wow::thread().teb;
        let (base, limit) = (rd(teb, 4), rd(teb, 8));
        let mut reg = rd(teb, 0);
        let mut nested = 0;
        while reg != END_OF_CHAIN {
            if reg < limit || reg.saturating_add(8) > base || reg & 3 != 0 {
                wr(rec, 4, rd(rec, 4) | EXCEPTION_STACK_INVALID);
                break;
            }
            let handler = rd(reg as usize, 4);
            let (r, inner) = call_handler(handler, rec, reg, ctx, false);
            if debug() {
                crate::calltrace64::line(&format!("nocta-pe/seh32: Rahmen {reg:08X} Handler {handler:08X} → {r}"));
            }
            if reg == nested {
                wr(rec, 4, rd(rec, 4) & !EXCEPTION_NESTED_CALL);
                nested = 0;
            }
            if r == 0 {
                continue_with(rec, ctx); // ExceptionContinueExecution
            }
            if r == NESTED_EXCEPTION {
                // Die Rahmen bis zu dem, dessen Handler noch läuft, sehen EXCEPTION_NESTED_CALL
                wr(rec, 4, rd(rec, 4) | EXCEPTION_NESTED_CALL);
                nested = nested.max(inner);
            }
            reg = rd(reg as usize, 0);
        }
        // 3. Top-Level-Filter, sonst Ende mit Meldung
        unhandled(rec, ctx)
    }
}

/// Ruft die Handler einer Liste auf, bis einer EXCEPTION_CONTINUE_EXECUTION meldet
unsafe fn call_vectored(list: &std::sync::Mutex<Vec<(usize, usize)>>, ptrs: &[u32; 2]) -> bool {
    let handlers: Vec<usize> = list.lock().unwrap().iter().map(|&(_, h)| h).collect();
    handlers.into_iter().any(|h| wow::call32(h as u32, &[ptrs.as_ptr() as u32]) as i32 == -1)
}

/// „Weiter ausführen“ – außer bei nicht fortsetzbaren Ausnahmen
unsafe fn continue_with(rec: usize, ctx: usize) -> ! {
    if rd(rec, 4) & EXCEPTION_NONCONTINUABLE != 0 {
        eprintln!("nocta-pe: Programm wollte eine nicht fortsetzbare Ausnahme fortsetzen");
        exit_with(rec, true)
    }
    call_vectored(&super::seh::CONTINUE, &[rec as u32, ctx as u32]);
    wow::restore32(ctx as *const u8)
}

unsafe fn unhandled(rec: usize, ctx: usize) -> ! {
    super::seh::record_crash(&record64(rec), None);
    let filter = *super::kernel32::UNHANDLED_FILTER.lock().unwrap();
    if filter != 0 {
        let ptrs = [rec as u32, ctx as u32];
        match wow::call32(filter as u32, &[ptrs.as_ptr() as u32]) as i32 {
            -1 => continue_with(rec, ctx), // EXCEPTION_CONTINUE_EXECUTION
            1 => exit_with(rec, false),    // EXCEPTION_EXECUTE_HANDLER: still beenden
            _ => {}
        }
    }
    if call_vectored(&super::seh::CONTINUE, &[rec as u32, ctx as u32]) {
        wow::restore32(ctx as *const u8);
    }
    exit_with(rec, true)
}

unsafe fn record64(rec: usize) -> ExceptionRecord {
    let n = rd(rec, 16).min(15) as usize;
    let params: Vec<u64> = (0..n).map(|i| rd(rec, 20 + 4 * i) as u64).collect();
    ExceptionRecord::new(rd(rec, 0), rd(rec, 4), rd(rec, 12) as u64, &params)
}

pub(super) unsafe fn exit_with(rec: usize, report: bool) -> ! {
    super::seh::exit_with(&record64(rec), report)
}

/// CONTEXT des 32-Bit-Aufrufers einer eingebauten Funktion aus dem Verteiler-Rahmen:
/// Stand direkt nach der Rückkehr (stdcall mit `nargs` Argumenten).
pub(crate) unsafe fn caller_context(ctx: usize, nargs: usize) {
    let f = wow::current_frame();
    std::ptr::write_bytes(ctx as *mut u8, 0, CONTEXT_SIZE);
    wr(ctx, C_FLAGS, CONTEXT_FULL_I386);
    if f != 0 {
        wr(ctx, C_EBP, rd(f, wow::FRAME_RBP));
        wr(ctx, C_EBX, rd(f, wow::FRAME_RBX));
        wr(ctx, C_EDI, rd(f, wow::FRAME_RDI));
        wr(ctx, C_ESI, rd(f, wow::FRAME_RSI));
        wr(ctx, C_EIP, rd(f, wow::FRAME_RET));
        wr(ctx, C_ESP, (f + wow::FRAME_ARGS + 4 * nargs) as u32);
    }
    wr(ctx, C_EFLAGS, 0x202);
    segments(ctx);
}

/// RaiseException (x86): Record mit 4-Byte-Parametern, Kontext = Rückkehr zum Aufrufer
unsafe extern "win64" fn RaiseException32(code: u32, flags: u32, n: u32, args: *const u32) {
    let params: Vec<u32> = if args.is_null() { Vec::new() } else { std::slice::from_raw_parts(args, n.min(15) as usize).to_vec() };
    super::seh::report_delay_load(code, params.first().map_or(0, |p| *p as usize));
    let mut ctx = vec![0u64; CONTEXT_SIZE.div_ceil(8)];
    let c = ctx.as_mut_ptr() as usize;
    caller_context(c, 4);
    let mut r = record(code, flags & EXCEPTION_NONCONTINUABLE, rd(c, C_EIP), &params);
    // Die Puffer leben weiter, solange exception32 läuft (sie kehrt nie zurück)
    let rec = r.as_mut_ptr() as usize;
    std::mem::forget(ctx);
    exception32(rec, c)
}

/// Ausnahme aus einer eingebauten Funktion heraus auslösen, als käme sie vom 32-Bit-Aufrufer. `nargs`: Argumente, die
/// die Funktion selbst abräumt (stdcall), 0 bei cdecl. Kehrt nur zurück, wenn ein Handler fortsetzen lässt.
pub(crate) unsafe fn raise(code: u32, nargs: usize) {
    let mut ctx = vec![0u64; CONTEXT_SIZE.div_ceil(8)];
    let c = ctx.as_mut_ptr() as usize;
    caller_context(c, nargs);
    let mut r = record(code, 0, rd(c, C_EIP), &[]);
    let rec = r.as_mut_ptr() as usize;
    // Die Puffer leben weiter, solange exception32 läuft
    std::mem::forget((ctx, r));
    exception32(rec, c)
}

/// RtlUnwind (x86): ruft die Handler bis `target` mit EXCEPTION_UNWINDING auf und hängt ihre
/// Einträge aus der Kette; kehrt danach normal zurück (eax = ReturnValue).
unsafe extern "win64" fn RtlUnwind32(target: usize, ip: usize, rec: usize, retval: usize) -> usize {
    let mut own = record(STATUS_UNWIND, 0, 0, &[]);
    let rec = if rec == 0 { own.as_mut_ptr() as usize } else { rec };
    let mut ctx = vec![0u64; CONTEXT_SIZE.div_ceil(8)];
    let c = ctx.as_mut_ptr() as usize;
    caller_context(c, 4);
    if ip != 0 && ip as u32 != rd(c, C_EIP) && debug() {
        crate::calltrace64::line(&format!("nocta-pe/seh32: RtlUnwind mit eigenem Ziel {ip:08X} – kehrt zum Aufrufer zurück"));
    }
    global_unwind(target as u32, rec, c);
    retval
}

/// Ruft die Handler ab FS:[0] bis ausschließlich `target` mit gesetztem Abwicklungs-Flag auf und
/// hängt sie aus (target 0 = alle).
pub(crate) unsafe fn global_unwind(target: u32, rec: usize, ctx: usize) {
    let flags = EXCEPTION_UNWINDING | if target == 0 { EXCEPTION_EXIT_UNWIND } else { 0 };
    wr(rec, 4, rd(rec, 4) | flags);
    let teb = wow::thread().teb;
    let mut reg = rd(teb, 0);
    while reg != END_OF_CHAIN && reg != target {
        let handler = rd(reg as usize, 4);
        let (r, inner) = call_handler(handler, rec, reg, ctx, true);
        if debug() {
            crate::calltrace64::line(&format!("nocta-pe/seh32: abwickeln Rahmen {reg:08X} → {r}"));
        }
        // Zusammengestoßen: hinter dem Rahmen weiter, den das erste Abwickeln schon bearbeitet
        reg = rd(if r == COLLIDED_UNWIND { inner } else { reg } as usize, 0);
        wr(teb, 0, reg);
    }
}

// ---- _except_handler3 (MSVC-/clang-__try in x86) -------------------------------------------
//
// Rahmen (öffentlich dokumentiertes Layout der MSVC-Laufzeit), relativ zum Registrierungseintrag:
// -8 gesicherter esp, -4 EXCEPTION_POINTERS*, 0 Next, 4 Handler, 8 ScopeTable, 12 TryLevel;
// ebp des Rahmens = Eintrag + 16. ScopeTable-Einträge: {EnclosingLevel, Filter, Handler},
// Filter = NULL kennzeichnet einen __finally-Block.

const TRYLEVEL_NONE: u32 = 0xFFFF_FFFF;

/// __finally-Blöcke vom aktuellen TryLevel bis (ausschließlich) `stop` ausführen
unsafe fn local_unwind3(frame: usize, stop: u32) {
    let table = rd(frame, 8) as usize;
    let ebp = frame as u32 + 16;
    loop {
        let level = rd(frame, 12);
        if level == TRYLEVEL_NONE || level == stop {
            break;
        }
        let e = table + 12 * level as usize;
        wr(frame, 12, rd(e, 0)); // vor dem Aufruf: Block gilt als verlassen
        if rd(e, 4) == 0 {
            wow::call_with_ebp(rd(e, 8), ebp);
        }
    }
}

pub(crate) unsafe extern "win64" fn _except_handler3(rec: usize, frame: usize, ctx: usize, _disp: usize) -> u32 {
    if rd(rec, 4) & (EXCEPTION_UNWINDING | EXCEPTION_EXIT_UNWIND) != 0 {
        local_unwind3(frame, TRYLEVEL_NONE);
        return CONTINUE_SEARCH;
    }
    let ptrs = [rec as u32, ctx as u32];
    wr(frame - 4, 0, ptrs.as_ptr() as u32);
    let table = rd(frame, 8) as usize;
    let ebp = frame as u32 + 16;
    let mut level = rd(frame, 12);
    while level != TRYLEVEL_NONE {
        let e = table + 12 * level as usize;
        let filter = rd(e, 4);
        if filter != 0 {
            let r = wow::call_with_ebp(filter, ebp) as i32;
            if debug() {
                crate::calltrace64::line(&format!("nocta-pe/seh32: Filter {filter:08X} (Ebene {level}) → {r}"));
            }
            if r < 0 {
                return 0; // EXCEPTION_CONTINUE_EXECUTION
            }
            if r > 0 {
                // EXCEPTION_EXECUTE_HANDLER: Rahmen darüber abwickeln, eigene __finally bis
                // zu dieser Ebene, dann in den __except-Block springen (kehrt nicht zurück)
                global_unwind(frame as u32, rec, ctx);
                local_unwind3(frame, level);
                wr(frame, 12, rd(e, 0));
                let mut c = vec![0u64; CONTEXT_SIZE.div_ceil(8)];
                let cp = c.as_mut_ptr() as usize;
                std::ptr::copy_nonoverlapping(ctx as *const u8, cp as *mut u8, CONTEXT_SIZE);
                wr(cp, C_EIP, rd(e, 8));
                wr(cp, C_EBP, ebp);
                wr(cp, C_ESP, rd(frame - 8, 0));
                segments(cp);
                wow::restore32(cp as *const u8);
            }
        }
        level = rd(e, 0);
    }
    CONTINUE_SEARCH
}

/// _local_unwind2(frame, stop) (EH3): __finally-Blöcke bis zur Ebene `stop`
pub(crate) unsafe extern "win64" fn _local_unwind2(frame: usize, stop: u32) {
    local_unwind3(frame, stop);
}

/// _global_unwind2(frame): alle Rahmen oberhalb von `frame` abwickeln
pub(crate) unsafe extern "win64" fn _global_unwind2(frame: usize) {
    let mut ctx = vec![0u64; CONTEXT_SIZE.div_ceil(8)];
    let c = ctx.as_mut_ptr() as usize;
    caller_context(c, 1);
    let mut r = record(0xC000_0027, 0, rd(c, C_EIP), &[]); // STATUS_UNWIND
    global_unwind(frame as u32, r.as_mut_ptr() as usize, c);
}

// ---- _except_handler4 (MSVC mit /GS) ----------------------------------------------------------
//
// Gleicher Rahmen wie EH3, aber der ScopeTable-Zeiger ist mit dem Sicherheitscookie des Programms
// verknüpft (XOR), TryLevel „keiner“ ist -2, und die Tabelle beginnt mit vier Cookie-Versätzen
// (GS, GS-XOR, EH, EH-XOR) vor den Einträgen {EnclosingLevel, Filter, Handler}.
// Die Cookie-Prüfung selbst (Schutz gegen Stapelüberläufe) führt nocta-pe nicht aus.

const TRYLEVEL_NONE4: u32 = 0xFFFF_FFFE;

unsafe fn scope_table4(cookie: usize, frame: usize) -> usize {
    (rd(frame, 8) ^ rd(cookie, 0)) as usize + 16
}

unsafe fn local_unwind4(cookie: usize, frame: usize, stop: u32) {
    let table = scope_table4(cookie, frame);
    let ebp = frame as u32 + 16;
    loop {
        let level = rd(frame, 12);
        if level == TRYLEVEL_NONE4 || level == stop {
            break;
        }
        let e = table + 12 * level as usize;
        wr(frame, 12, rd(e, 0));
        if rd(e, 4) == 0 {
            wow::call_with_ebp(rd(e, 8), ebp);
        }
    }
}

/// _local_unwind4(cookie, frame, stop) – vom Compiler für `return` aus einem __try gerufen
pub(crate) unsafe extern "win64" fn _local_unwind4(cookie: usize, frame: usize, stop: u32) {
    local_unwind4(cookie, frame, stop);
}

/// _except_handler4_common(cookie, check, rec, frame, ctx, disp) aus vcruntime140/msvcrt
pub(crate) unsafe extern "win64" fn _except_handler4_common(
    cookie: usize,
    _check: usize,
    rec: usize,
    frame: usize,
    ctx: usize,
    _disp: usize,
) -> u32 {
    if rd(rec, 4) & (EXCEPTION_UNWINDING | EXCEPTION_EXIT_UNWIND) != 0 {
        local_unwind4(cookie, frame, TRYLEVEL_NONE4);
        return CONTINUE_SEARCH;
    }
    let ptrs = [rec as u32, ctx as u32];
    wr(frame - 4, 0, ptrs.as_ptr() as u32);
    let table = scope_table4(cookie, frame);
    let ebp = frame as u32 + 16;
    let mut level = rd(frame, 12);
    while level != TRYLEVEL_NONE4 {
        let e = table + 12 * level as usize;
        let filter = rd(e, 4);
        if filter != 0 {
            let r = wow::call_with_ebp(filter, ebp) as i32;
            if debug() {
                crate::calltrace64::line(&format!("nocta-pe/seh32: EH4-Filter {filter:08X} (Ebene {level}) → {r}"));
            }
            if r < 0 {
                return 0;
            }
            if r > 0 {
                global_unwind(frame as u32, rec, ctx);
                local_unwind4(cookie, frame, level);
                wr(frame, 12, rd(e, 0));
                let mut c = vec![0u64; CONTEXT_SIZE.div_ceil(8)];
                let cp = c.as_mut_ptr() as usize;
                std::ptr::copy_nonoverlapping(ctx as *const u8, cp as *mut u8, CONTEXT_SIZE);
                wr(cp, C_EIP, rd(e, 8));
                wr(cp, C_EBP, ebp);
                wr(cp, C_ESP, rd(frame - 8, 0));
                segments(cp);
                wow::restore32(cp as *const u8);
            }
        }
        level = rd(e, 0);
    }
    CONTINUE_SEARCH
}

/// Hilfsfunktionen der x86-C-Laufzeit für __try (msvcrt und vcruntime140 exportieren sie)
pub(crate) fn x86_crt_exports() -> Vec<(&'static str, usize)> {
    vec![
        ("_except_handler3", _except_handler3 as *const () as usize),
        ("_except_handler4_common", _except_handler4_common as *const () as usize),
        ("_local_unwind2", _local_unwind2 as *const () as usize),
        ("_local_unwind4", _local_unwind4 as *const () as usize),
        ("_global_unwind2", _global_unwind2 as *const () as usize),
    ]
}

/// UnhandledExceptionFilter (x86): Meldung und Ende wie ohne Filter
unsafe extern "win64" fn UnhandledExceptionFilter32(ptrs: *const u32) -> i32 {
    exit_with(*ptrs as usize, true)
}
