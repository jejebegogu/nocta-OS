#![allow(non_snake_case)]
//! Strukturierte Ausnahmebehandlung (SEH) für x64, Stufe W5 – nach der öffentlichen
//! Microsoft-Doku („x64 exception handling“, RtlUnwindEx, __C_specific_handler, CONTEXT).
//!
//! Ablauf:
//! - Hardware-Ausnahmen kommen als Linux-Signal (SIGSEGV, SIGFPE, SIGILL, SIGBUS). Der
//!   Signalhandler baut EXCEPTION_RECORD und CONTEXT auf dem Stack des fehlerhaften Threads und
//!   lässt den Thread nach dem Signal in [`signal_dispatch`] weiterlaufen – die Behandlung läuft
//!   also wie unter Windows auf dem normalen Thread-Stack, nicht im Signalkontext.
//! - `RaiseException` erfasst den Kontext des Aufrufers und verteilt genauso.
//! - Verteilung: vektorisierte Handler, dann Frame für Frame über `.pdata`/UNWIND_INFO die
//!   Sprachhandler (EHANDLER), zuletzt der Top-Level-Filter (SetUnhandledExceptionFilter).
//! - `RtlUnwindEx` wickelt bis zum Ziel-Frame ab (UHANDLER mit EXCEPTION_UNWINDING) und setzt
//!   den Thread mit RtlRestoreContext am Ziel fort. Darauf bauen `__C_specific_handler`
//!   (__try/__except/__finally) und mingw-g++-Ausnahmen (libgcc nutzt RaiseException/RtlUnwindEx).
//!
//! Frames unseres eigenen Rust-Codes haben kein `.pdata`. Läuft die Abwicklung aus PE-Code
//! hinaus (Handler → RtlUnwindEx), geht sie beim Frame weiter, dessen Handler gerade läuft
//! (DISPATCH-Stapel) – genau die Frames, die unter Windows in ntdll lägen.

use crate::unwind::{self, Context, RuntimeFunction, CONTEXT_FULL_FLAGS, UNW_FLAG_EHANDLER, UNW_FLAG_UHANDLER};
use std::cell::RefCell;
use std::sync::Mutex;

pub const EXCEPTION_NONCONTINUABLE: u32 = 0x1;
pub const EXCEPTION_UNWINDING: u32 = 0x2;
pub const EXCEPTION_EXIT_UNWIND: u32 = 0x4;
pub const EXCEPTION_TARGET_UNWIND: u32 = 0x20;
const STATUS_UNWIND_CONSOLIDATE: u32 = 0x8000_0029;
const EXCEPTION_COLLIDED_UNWIND: u32 = 0x40;

const STATUS_ACCESS_VIOLATION: u32 = 0xC000_0005;
const STATUS_ILLEGAL_INSTRUCTION: u32 = 0xC000_001D;
const STATUS_NONCONTINUABLE_EXCEPTION: u32 = 0xC000_0025;
const STATUS_UNWIND: u32 = 0xC000_0027;
const STATUS_INTEGER_DIVIDE_BY_ZERO: u32 = 0xC000_0094;
const STATUS_INTEGER_OVERFLOW: u32 = 0xC000_0095;
const STATUS_FLOAT_DIVIDE_BY_ZERO: u32 = 0xC000_008E;
const STATUS_FLOAT_INVALID_OPERATION: u32 = 0xC000_0090;
const STATUS_DATATYPE_MISALIGNMENT: u32 = 0x8000_0002;

const DISPOSITION_CONTINUE_EXECUTION: u32 = 0;
const DISPOSITION_CONTINUE_SEARCH: u32 = 1;

/// EXCEPTION_RECORD (x64, 152 Bytes)
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ExceptionRecord {
    pub code: u32,
    pub flags: u32,
    pub record: u64,
    pub address: u64,
    pub nparams: u32,
    pub _pad: u32,
    pub info: [u64; 15],
}
impl ExceptionRecord {
    pub(crate) fn new(code: u32, flags: u32, address: u64, params: &[u64]) -> Self {
        let mut info = [0u64; 15];
        let n = params.len().min(15);
        info[..n].copy_from_slice(&params[..n]);
        ExceptionRecord { code, flags, record: 0, address, nparams: n as u32, _pad: 0, info }
    }
}

/// DISPATCHER_CONTEXT (x64, 80 Bytes)
#[repr(C)]
pub struct DispatcherContext {
    pub control_pc: u64,
    pub image_base: u64,
    pub function_entry: u64,
    pub establisher_frame: u64,
    pub target_ip: u64,
    pub context_record: *mut Context,
    pub language_handler: u64,
    pub handler_data: u64,
    pub history_table: u64,
    pub scope_index: u32,
    pub fill0: u32,
}

#[repr(C)]
struct ExceptionPointers {
    record: *mut ExceptionRecord,
    context: *mut Context,
}

type LanguageHandler = extern "win64" fn(*mut ExceptionRecord, u64, *mut Context, *mut DispatcherContext) -> u32;

thread_local! {
    /// Sprachhandler, die gerade laufen (innerster zuletzt) – das, was unter Windows die
    /// ntdll-Frames zwischen Handler und Programm-Frames festhalten.
    static DISPATCH: RefCell<Vec<Active>> = const { RefCell::new(Vec::new()) };
    /// Zwischenspeicher für RtlRestoreContext (damit Ziel-Stack und Quelle sich nicht überlappen).
    static RESTORE_BUF: RefCell<Box<Context>> = RefCell::new(Box::default());
}

/// Ein laufender Sprachhandler.
#[derive(Clone)]
pub(crate) struct Active {
    /// true: Handler wurde beim Abwickeln (UHANDLER) gerufen, sonst beim Verteilen
    pub(crate) unwinding: bool,
    /// Kontext am Ausnahmepunkt
    pub(crate) fault: Context,
    /// Kontext des Frames, dessen Handler läuft (vor dem Abwickeln dieses Frames)
    pub(crate) frame: Context,
    /// Kontext des nächsthöheren Frames
    pub(crate) after: Context,
    /// Stackadresse unseres Rust-Frames (Eintrag stirbt, wenn darüber fortgesetzt wird)
    pub(crate) marker: usize,
}

pub(crate) fn push_active(a: Active) {
    DISPATCH.with(|d| d.borrow_mut().push(a));
}
pub(crate) fn pop_active() {
    DISPATCH.with(|d| d.borrow_mut().pop());
}
/// Innerster laufender Handler, dessen Programm-Frames oberhalb von `rsp` liegen.
fn active_above(rsp: u64) -> Option<Active> {
    DISPATCH.with(|d| d.borrow().iter().rev().find(|a| a.marker as u64 > rsp && a.frame.rsp() > rsp).cloned())
}

// ---- Kontext erfassen und wiederherstellen -------------------------------------------------

/// Lädt alle Register aus `ctx` und springt nach `ctx.Rip` (SysV-Aufruf, kehrt nie zurück).
#[unsafe(naked)]
unsafe extern "sysv64" fn restore_raw(_ctx: *const u8) -> ! {
    std::arch::naked_asm!(
        "mov rax, rdi",
        "ldmxcsr [rax+0x34]",
        "movdqu xmm0, [rax+0x1A0]",
        "movdqu xmm1, [rax+0x1B0]",
        "movdqu xmm2, [rax+0x1C0]",
        "movdqu xmm3, [rax+0x1D0]",
        "movdqu xmm4, [rax+0x1E0]",
        "movdqu xmm5, [rax+0x1F0]",
        "movdqu xmm6, [rax+0x200]",
        "movdqu xmm7, [rax+0x210]",
        "movdqu xmm8, [rax+0x220]",
        "movdqu xmm9, [rax+0x230]",
        "movdqu xmm10, [rax+0x240]",
        "movdqu xmm11, [rax+0x250]",
        "movdqu xmm12, [rax+0x260]",
        "movdqu xmm13, [rax+0x270]",
        "movdqu xmm14, [rax+0x280]",
        "movdqu xmm15, [rax+0x290]",
        // Ziel-Stack vorbereiten: [rsp-24]=r11, [rsp-16]=rax, [rsp-8]=rip
        "mov r11, [rax+0x98]",
        "sub r11, 24",
        "mov rcx, [rax+0xF8]",
        "mov [r11+16], rcx",
        "mov rcx, [rax+0x78]",
        "mov [r11+8], rcx",
        "mov rcx, [rax+0xD0]",
        "mov [r11], rcx",
        "mov rcx, [rax+0x80]",
        "mov rdx, [rax+0x88]",
        "mov rbx, [rax+0x90]",
        "mov rbp, [rax+0xA0]",
        "mov rsi, [rax+0xA8]",
        "mov rdi, [rax+0xB0]",
        "mov r8, [rax+0xB8]",
        "mov r9, [rax+0xC0]",
        "mov r10, [rax+0xC8]",
        "mov r12, [rax+0xD8]",
        "mov r13, [rax+0xE0]",
        "mov r14, [rax+0xE8]",
        "mov r15, [rax+0xF0]",
        "mov rsp, r11",
        "pop r11",
        "pop rax",
        "ret",
    )
}

/// RtlRestoreContext für unseren Code: setzt den Thread mit `ctx` fort.
pub fn restore(ctx: &Context) -> ! {
    let target = ctx.rsp();
    // Verlassene Verteil-Frames vergessen (sie liegen unterhalb des Ziel-Stacks)
    DISPATCH.with(|d| d.borrow_mut().retain(|a| a.marker as u64 > target));
    super::cxxeh::prune(target);
    let p = RESTORE_BUF.with(|b| {
        let mut b = b.borrow_mut();
        b.0.copy_from_slice(&ctx.0);
        b.0.as_ptr()
    });
    // SAFETY: Puffer lebt pro Thread dauerhaft; ctx beschreibt einen gültigen Fortsetzungspunkt.
    unsafe { restore_raw(p) }
}

/// Speichert die Register in den CONTEXT bei `rcx` (Windows-ABI, wie RtlCaptureContext).
/// Rip/Rsp = Zustand des Aufrufers nach der Rückkehr.
macro_rules! capture_asm {
    () => {
        concat!(
            "mov [rcx+0x78], rax\n",
            "mov [rcx+0x80], rcx\n",
            "mov [rcx+0x88], rdx\n",
            "mov [rcx+0x90], rbx\n",
            "mov [rcx+0xA0], rbp\n",
            "mov [rcx+0xA8], rsi\n",
            "mov [rcx+0xB0], rdi\n",
            "mov [rcx+0xB8], r8\n",
            "mov [rcx+0xC0], r9\n",
            "mov [rcx+0xC8], r10\n",
            "mov [rcx+0xD0], r11\n",
            "mov [rcx+0xD8], r12\n",
            "mov [rcx+0xE0], r13\n",
            "mov [rcx+0xE8], r14\n",
            "mov [rcx+0xF0], r15\n",
            "stmxcsr [rcx+0x34]\n",
            "movdqu [rcx+0x1A0], xmm0\n",
            "movdqu [rcx+0x1B0], xmm1\n",
            "movdqu [rcx+0x1C0], xmm2\n",
            "movdqu [rcx+0x1D0], xmm3\n",
            "movdqu [rcx+0x1E0], xmm4\n",
            "movdqu [rcx+0x1F0], xmm5\n",
            "movdqu [rcx+0x200], xmm6\n",
            "movdqu [rcx+0x210], xmm7\n",
            "movdqu [rcx+0x220], xmm8\n",
            "movdqu [rcx+0x230], xmm9\n",
            "movdqu [rcx+0x240], xmm10\n",
            "movdqu [rcx+0x250], xmm11\n",
            "movdqu [rcx+0x260], xmm12\n",
            "movdqu [rcx+0x270], xmm13\n",
            "movdqu [rcx+0x280], xmm14\n",
            "movdqu [rcx+0x290], xmm15\n",
            "pushfq\n",
            "pop rax\n",
            "mov [rcx+0x44], eax\n",
            "mov dword ptr [rcx+0x30], 0x10001F\n",
        )
    };
}

/// RtlCaptureContext(PCONTEXT): Zustand des Aufrufers.
#[unsafe(naked)]
extern "win64" fn RtlCaptureContext(_ctx: *mut u8) {
    std::arch::naked_asm!(
        capture_asm!(),
        "lea rax, [rsp+8]",
        "mov [rcx+0x98], rax",
        "mov rax, [rsp]",
        "mov [rcx+0xF8], rax",
        "mov rax, [rcx+0x78]",
        "ret",
    )
}

// RaiseException(code, flags, n, args): Kontext des Aufrufers auf dem Stack erfassen, dann
// raise_impl(ctx, code, flags, n, args) (SysV). Rahmen: 0x518 Bytes, CONTEXT bei rsp+0x40.
#[unsafe(naked)]
pub(crate) extern "win64" fn RaiseException(_code: u32, _flags: u32, _n: u32, _args: *const u64) {
    std::arch::naked_asm!(
        "sub rsp, 0x518",
        "mov [rsp+0x20], rcx",
        "mov [rsp+0x28], rdx",
        "mov [rsp+0x30], r8",
        "mov [rsp+0x38], r9",
        "lea rcx, [rsp+0x40]",
        capture_asm!(),
        "mov rax, [rsp+0x20]",
        "mov [rcx+0x80], rax", // echtes rcx des Aufrufers
        "lea rax, [rsp+0x520]",
        "mov [rcx+0x98], rax",
        "mov rax, [rsp+0x518]",
        "mov [rcx+0xF8], rax",
        "mov rdi, rcx",
        "mov esi, [rsp+0x20]",
        "mov edx, [rsp+0x28]",
        "mov ecx, [rsp+0x30]",
        "mov r8, [rsp+0x38]",
        "call {f}",
        "add rsp, 0x518",
        "ret",
        f = sym raise_impl,
    )
}

// RtlUnwindEx(TargetFrame, TargetIp, ExceptionRecord, ReturnValue, OriginalContext, HistoryTable)
#[unsafe(naked)]
extern "win64" fn RtlUnwindEx(_frame: u64, _ip: u64, _rec: *mut ExceptionRecord, _ret: u64, _orig: *mut Context, _hist: u64) {
    std::arch::naked_asm!(
        "sub rsp, 0x518",
        "mov [rsp+0x20], rcx",
        "mov [rsp+0x28], rdx",
        "mov [rsp+0x30], r8",
        "mov [rsp+0x38], r9",
        "lea rcx, [rsp+0x40]",
        capture_asm!(),
        "mov rax, [rsp+0x20]",
        "mov [rcx+0x80], rax",
        "lea rax, [rsp+0x520]",
        "mov [rcx+0x98], rax",
        "mov rax, [rsp+0x518]",
        "mov [rcx+0xF8], rax",
        "mov rdi, rcx",
        "mov rsi, [rsp+0x20]",
        "mov rdx, [rsp+0x28]",
        "mov rcx, [rsp+0x30]",
        "mov r8, [rsp+0x38]",
        "mov r9, [rsp+0x518+0x28]", // OriginalContext (5. Argument, Stack des Aufrufers)
        "call {f}",
        "add rsp, 0x518",
        "ret",
        f = sym unwind_entry,
    )
}

// RtlCaptureStackBackTrace(FramesToSkip, FramesToCapture, BackTrace, BackTraceHash)
// Anders als RaiseException kehrt sie immer zurück: rsi, rdi und xmm6–15 (in win64 zu erhalten)
// werden danach aus dem erfassten Kontext zurückgeholt.
#[unsafe(naked)]
extern "win64" fn RtlCaptureStackBackTrace(_skip: u32, _count: u32, _out: *mut u8, _hash: *mut u32) -> u16 {
    std::arch::naked_asm!(
        "sub rsp, 0x518",
        "mov [rsp+0x20], rcx",
        "mov [rsp+0x28], rdx",
        "mov [rsp+0x30], r8",
        "mov [rsp+0x38], r9",
        "lea rcx, [rsp+0x40]",
        capture_asm!(),
        "lea rax, [rsp+0x520]",
        "mov [rcx+0x98], rax",
        "mov rax, [rsp+0x518]",
        "mov [rcx+0xF8], rax",
        "mov rdi, rcx",
        "mov esi, [rsp+0x20]",
        "mov edx, [rsp+0x28]",
        "mov rcx, [rsp+0x30]",
        "mov r8, [rsp+0x38]",
        "call {f}",
        "mov rsi, [rsp+0x40+0xA8]",
        "mov rdi, [rsp+0x40+0xB0]",
        "movdqu xmm6, [rsp+0x240]",
        "movdqu xmm7, [rsp+0x250]",
        "movdqu xmm8, [rsp+0x260]",
        "movdqu xmm9, [rsp+0x270]",
        "movdqu xmm10, [rsp+0x280]",
        "movdqu xmm11, [rsp+0x290]",
        "movdqu xmm12, [rsp+0x2A0]",
        "movdqu xmm13, [rsp+0x2B0]",
        "movdqu xmm14, [rsp+0x2C0]",
        "movdqu xmm15, [rsp+0x2D0]",
        "add rsp, 0x518",
        "ret",
        f = sym backtrace_impl,
    )
}

/// Rücksprungadressen ab dem Aufrufer; `skip` = 0 beginnt beim Aufrufer von
/// RtlCaptureStackBackTrace selbst
extern "sysv64" fn backtrace_impl(ctx: *const Context, skip: u32, count: u32, out: *mut u64, hash: *mut u32) -> u32 {
    // SAFETY: gerade erfasster Kontext (nur gelesen, abgewickelt wird eine Kopie); Ausgabefeld
    // laut Aufrufer `count` Einträge groß
    unsafe {
        let mut ctx = std::ptr::read(ctx);
        let mut n = 0;
        let mut sum = 0u32;
        for i in 0..skip.saturating_add(count) {
            if ctx.rip() == 0 {
                break;
            }
            if i >= skip {
                out.add(n as usize).write_unaligned(ctx.rip());
                sum = sum.wrapping_add(ctx.rip() as u32);
                n += 1;
            }
            if unwind::step(0, &mut ctx).is_none() {
                break;
            }
        }
        if !hash.is_null() {
            hash.write_unaligned(sum);
        }
        n
    }
}

/// RtlUnwind (ältere Form ohne Kontextpuffer).
// usize statt u64: die 32-Bit-Fassung (seh32::RtlUnwind32) erbt diese Signatur über den Namen
extern "win64" fn RtlUnwind(frame: usize, ip: usize, rec: *mut ExceptionRecord, ret: usize) {
    RtlUnwindEx(frame as u64, ip as u64, rec, ret as u64, std::ptr::null_mut(), 0)
}

// ---- Verteilung ---------------------------------------------------------------------------

pub(crate) static VECTORED: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new()); // (id, handler)
/// AddVectoredContinueHandler: laufen, sobald entschieden ist, dass es weitergeht, oder wenn niemand
/// die Ausnahme behandelt hat. Go-Programme beenden sich im zweiten Fall über den letzten davon.
pub(crate) static CONTINUE: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

/// Ruft die Handler einer Liste der Reihe nach auf, bis einer EXCEPTION_CONTINUE_EXECUTION meldet
fn call_vectored(list: &Mutex<Vec<(usize, usize)>>, rec: &mut ExceptionRecord, ctx: &mut Context) -> bool {
    let handlers: Vec<usize> = list.lock().unwrap().iter().map(|v| v.1).collect();
    handlers.into_iter().any(|h| {
        let mut ptrs = ExceptionPointers { record: rec, context: ctx };
        // SAFETY: vom Programm registrierte Funktion PVECTORED_EXCEPTION_HANDLER.
        let f: extern "win64" fn(*mut ExceptionPointers) -> i32 = unsafe { std::mem::transmute(h) };
        f(&mut ptrs) == -1
    })
}

/// Ausnahme behandelt: Fortsetzungs-Handler, dann weiter am (womöglich geänderten) Kontext
fn resume(rec: &mut ExceptionRecord, ctx: &mut Context) -> ! {
    call_vectored(&CONTINUE, rec, ctx);
    restore(ctx)
}

/// Nachgeladene Importe (/DELAYLOAD) melden Fehlendes als Ausnahme mit DelayLoadInfo. Meist fängt sie
/// niemand, und das Programm endet stumm; der Name gehört deshalb auf stderr.
pub(super) fn report_delay_load(code: u32, info: usize) {
    const MODULE_NOT_FOUND: u32 = 0xC06D_007E;
    const PROC_NOT_FOUND: u32 = 0xC06D_007F;
    if info == 0 || !matches!(code, MODULE_NOT_FOUND | PROC_NOT_FOUND) {
        return;
    }
    let ps = crate::wow::ptr_size();
    // SAFETY: Der Lader des Programms übergibt eine DelayLoadInfo: cb, pidd, ppfn, szDll,
    // fImportByName, Name oder Ordinalzahl, je auf Zeigergröße ausgerichtet
    let (dll, name) = unsafe {
        let field = |i: usize| (info + i * ps) as *const u8;
        let text = |p: *const u8| super::fs::str_a(crate::wow::get_ptr(p) as *const u8).unwrap_or_default();
        let by_name = (field(4) as *const u32).read_unaligned() != 0;
        (text(field(3)), if by_name { text(field(5)) } else { format!("#{}", (field(5) as *const u32).read_unaligned()) })
    };
    let what = if code == MODULE_NOT_FOUND { "DLL fehlt" } else { "Funktion fehlt" };
    eprintln!("nocta-pe: Programm wollte {dll}!{name} nachladen, {what}. Bitte in COMPATIBILITY.md eintragen.");
}

extern "sysv64" fn raise_impl(ctx: *mut Context, code: u32, flags: u32, n: u32, args: *const u64) {
    // SAFETY: ctx zeigt auf den im Assembler-Rahmen erfassten Kontext.
    let ctx = unsafe { &mut *ctx };
    let params: Vec<u64> =
        if args.is_null() { Vec::new() } else { unsafe { std::slice::from_raw_parts(args, n.min(15) as usize).to_vec() } };
    report_delay_load(code, params.first().map_or(0, |p| *p as usize));
    let mut rec = ExceptionRecord::new(code, flags & EXCEPTION_NONCONTINUABLE, ctx.rip(), &params);
    dispatch(&mut rec, ctx);
}

/// Ausnahme samt Aufrufkette ins Protokoll (NOCTA_PE_CALLTRACE=ring); eigene Funktion, damit [`dispatch`] mit wenig Stapel auskommt
#[inline(never)]
fn report_raise(rec: &ExceptionRecord, ctx: &Context) {
    let mut frames = [0u64; 40];
    let n = backtrace_impl(ctx, 0, 40, frames.as_mut_ptr(), std::ptr::null_mut());
    crate::calltrace64::raised(rec.code, &rec.info[..(rec.nparams as usize).min(15)], &frames[..n as usize]);
}

/// Verteilt eine Ausnahme. Kehrt nur zurück, wenn niemand sie behandelt hat und der
/// Top-Level-Filter „weitersuchen“ sagt – dann endet der Prozess.
///
/// Die vektorisierten Handler kommen zuerst und mit wenig eigenem Stapel: Go-Routinen haben nur
/// ein paar KiB, und unter Windows reicht das für die Zustellung.
fn dispatch(rec: &mut ExceptionRecord, ctx: &mut Context) -> ! {
    if crate::calltrace64::ring_mode() {
        report_raise(rec, ctx);
    }
    if call_vectored(&VECTORED, rec, ctx) {
        resume(rec, ctx);
    }
    walk_frames(rec, ctx)
}

#[inline(never)]
fn walk_frames(rec: &mut ExceptionRecord, ctx: &mut Context) -> ! {
    let mut cur = ctx.clone();
    let mut last_rsp = 0u64;
    loop {
        let pc = cur.rip();
        let pre = cur.clone();
        // SAFETY: cur beschreibt einen Zustand innerhalb von PE-Code.
        let Some((res, entry)) = (unsafe { unwind::step(UNW_FLAG_EHANDLER, &mut cur) }) else {
            // Aus dem Programmcode in unseren Code gelaufen (Ausnahme in einem Handler):
            // läuft gerade eine Abwicklung („collided unwind“), geht es beim abgewickelten Frame
            // samt Handler weiter, sonst oberhalb des Frames, dessen Filter die Ausnahme auslöste.
            match active_above(pre.rsp()) {
                Some(a) => {
                    cur = if a.unwinding { a.frame } else { a.after };
                    last_rsp = 0;
                    continue;
                }
                None => break,
            }
        };
        if debug() {
            eprintln!("seh: frame pc=0x{pc:x} rsp=0x{:x} handler=0x{:x} frame=0x{:x}", pre.rsp(), res.handler, res.establisher_frame);
        }
        if res.handler != 0 {
            let (fe, base) = entry.map_or((0, 0), |(e, b)| (e as u64, b as u64));
            let mut frame_ctx = pre.clone();
            let mut dc = DispatcherContext {
                control_pc: pc,
                image_base: base,
                function_entry: fe,
                establisher_frame: res.establisher_frame,
                target_ip: 0,
                context_record: &mut frame_ctx,
                language_handler: res.handler,
                handler_data: res.handler_data,
                history_table: 0,
                scope_index: 0,
                fill0: 0,
            };
            // Merken, wo die Ausnahme entstand: läuft eine Abwicklung aus dem Handler heraus
            // in unseren Code, geht sie dort weiter (wie über den Dispatcher-Frame unter Windows)
            let marker = 0u8;
            push_active(Active {
                unwinding: false,
                fault: ctx.clone(),
                frame: pre.clone(),
                after: cur.clone(),
                marker: &marker as *const u8 as usize,
            });
            rec.flags &= EXCEPTION_NONCONTINUABLE;
            // SAFETY: Handleradresse stammt aus UNWIND_INFO des Images.
            let h: LanguageHandler = unsafe { std::mem::transmute(res.handler) };
            let disp = h(rec, res.establisher_frame, ctx, &mut dc);
            pop_active();
            if disp == DISPOSITION_CONTINUE_EXECUTION {
                if rec.flags & EXCEPTION_NONCONTINUABLE != 0 {
                    let mut r2 = ExceptionRecord::new(STATUS_NONCONTINUABLE_EXCEPTION, EXCEPTION_NONCONTINUABLE, ctx.rip(), &[]);
                    unhandled(&mut r2, ctx);
                }
                resume(rec, ctx);
            }
        }
        let rsp = cur.rsp();
        if cur.rip() == 0 || rsp <= last_rsp {
            break;
        }
        last_rsp = rsp;
    }
    unhandled(rec, ctx)
}

/// Kein Handler: Top-Level-Filter, sonst Meldung und Prozessende mit dem Ausnahmecode.
fn unhandled(rec: &mut ExceptionRecord, ctx: &mut Context) -> ! {
    record_crash(rec, Some(ctx));
    let filter = *super::kernel32::UNHANDLED_FILTER.lock().unwrap();
    if filter != 0 {
        let mut ptrs = ExceptionPointers { record: rec, context: ctx };
        // SAFETY: vom Programm gesetzter LPTOP_LEVEL_EXCEPTION_FILTER.
        let f: extern "win64" fn(*mut ExceptionPointers) -> i32 = unsafe { std::mem::transmute(filter) };
        match f(&mut ptrs) {
            -1 => resume(rec, ctx),     // EXCEPTION_CONTINUE_EXECUTION
            1 => exit_with(rec, false), // EXCEPTION_EXECUTE_HANDLER: still beenden
            _ => {}
        }
    }
    if call_vectored(&CONTINUE, rec, ctx) {
        restore(ctx);
    }
    exit_with(rec, true)
}

/// Absturzbericht, solange der Zustand noch der vom Absturz ist: Der Filter des Programms räumt oft schon auf
pub(super) fn record_crash(rec: &ExceptionRecord, ctx: Option<&Context>) {
    let target = (rec.code == STATUS_ACCESS_VIOLATION && rec.nparams >= 2).then(|| rec.info[1] as usize);
    crate::crash::record(&describe(rec), target, ctx);
}

/// Was für eine Ausnahme es ist und wo sie herkommt, für das Protokoll
pub(super) fn describe(rec: &ExceptionRecord) -> String {
    let what = match rec.code {
        STATUS_ACCESS_VIOLATION => {
            let kind = match rec.info[0] {
                0 => "Lesen von",
                1 => "Schreiben nach",
                8 => "Ausführen bei",
                _ => "Zugriff auf",
            };
            format!("Zugriffsverletzung ({kind} 0x{:x})", rec.info[1])
        }
        STATUS_INTEGER_DIVIDE_BY_ZERO => "Ganzzahldivision durch null".into(),
        STATUS_ILLEGAL_INSTRUCTION => "ungültiger Befehl".into(),
        0xE06D_7363 if rec.nparams >= 4 && rec.info[2] != 0 => {
            // C++-Ausnahme (MSVC, x64): ThrowInfo-RVAs relativ zu info[3]; erster fangbarer
            // Typ = genauester Typ, TypeDescriptor-Name ab +16
            let base = rec.info[3] as usize;
            // SAFETY: Strukturen des werfenden Moduls (MSVC-ABI), nur gelesen
            let name = unsafe {
                let ti = rec.info[2] as usize;
                let cta = base + std::ptr::read_unaligned((ti + 12) as *const u32) as usize;
                let ct = base + std::ptr::read_unaligned((cta + 4) as *const u32) as usize;
                let td = base + std::ptr::read_unaligned((ct + 4) as *const u32) as usize;
                String::from_utf8_lossy(super::cstr_bytes((td + 16) as *const u8)).into_owned()
            };
            format!("C++-Ausnahme {name}")
        }
        0x0EED_FADE if rec.nparams >= 2 => match delphi_exception(rec.info[1] as usize) {
            Some((cls, msg)) => format!("Delphi-Ausnahme {cls}: „{msg}“"),
            None => "Delphi-Ausnahme (Objekt unlesbar)".into(),
        },
        c => format!("Ausnahme 0x{c:08X}"),
    };
    // Modul und Versatz nennen (hilft bei mitgelieferten DLLs)
    let at = match crate::modules::containing(rec.address as usize) {
        Some(m) => format!(" ({}+0x{:x})", m.name, rec.address as usize - m.base),
        None => String::new(),
    };
    format!("{what} bei 0x{:x}{at}", rec.address)
}
pub(crate) fn exit_with(rec: &ExceptionRecord, report: bool) -> ! {
    if report {
        eprintln!("nocta-pe: unbehandelte Ausnahme im Windows-Programm: {}", describe(rec));
    }
    super::stdio::flush_all();
    // Windows: Exitcode des Prozesses = Ausnahmecode
    unsafe { libc::_exit(rec.code as i32) }
}

/// Liest Speicher des eigenen Prozesses ohne Absturzgefahr (ungültige Adressen → None)
pub(crate) fn read_safe(addr: usize, buf: &mut [u8]) -> Option<()> {
    let local = libc::iovec { iov_base: buf.as_mut_ptr() as *mut _, iov_len: buf.len() };
    let remote = libc::iovec { iov_base: addr as *mut _, iov_len: buf.len() };
    // SAFETY: process_vm_readv auf den eigenen Prozess prüft die Quelladressen selbst.
    let n = unsafe { libc::process_vm_readv(libc::getpid(), &local, 1, &remote, 1, 0) };
    (n == buf.len() as isize).then_some(())
}

fn read_u32_safe(addr: usize) -> Option<u32> {
    let mut b = [0u8; 4];
    read_safe(addr, &mut b)?;
    Some(u32::from_le_bytes(b))
}

/// Delphi/C++Builder (32 Bit): Objekt → VMT; Klassenname als ShortString bei VMT-0x38,
/// Exception.FMessage (UnicodeString, Länge bei -4) bei Objekt+4. Nur zur Diagnose.
fn delphi_exception(obj: usize) -> Option<(String, String)> {
    let vmt = read_u32_safe(obj)? as usize;
    let name_p = read_u32_safe(vmt.checked_sub(0x38)?)? as usize;
    let mut len = [0u8; 1];
    read_safe(name_p, &mut len)?;
    let mut name = vec![0u8; len[0] as usize];
    read_safe(name_p + 1, &mut name)?;
    let msg_p = read_u32_safe(obj + 4)? as usize;
    let msg = if msg_p == 0 {
        String::new()
    } else {
        let n = (read_u32_safe(msg_p - 4)? as usize).min(1024);
        let mut b = vec![0u8; n * 2];
        read_safe(msg_p, &mut b)?;
        let w: Vec<u16> = b.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&w)
    };
    Some((String::from_utf8_lossy(&name).into_owned(), msg))
}

fn debug() -> bool {
    static D: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *D.get_or_init(|| std::env::var_os("NOCTA_PE_SEHDEBUG").is_some())
}

// ---- Abwicklung ---------------------------------------------------------------------------

extern "sysv64" fn unwind_entry(ctx: *mut Context, frame: u64, ip: u64, rec: *mut ExceptionRecord, ret: u64, orig: *mut Context) {
    // SAFETY: ctx zeigt auf den im Assembler-Rahmen erfassten Kontext des Aufrufers.
    let start = unsafe { (*ctx).clone() };
    // SAFETY: Zeiger stammen aus dem RtlUnwindEx-Aufruf des Programms.
    unsafe { unwind_to(start, frame, ip, rec, ret, orig) }
}

/// Kern von RtlUnwindEx: von `start` aus Frames abwickeln (UHANDLER aufrufen) bis zum
/// Ziel-Frame `frame`, dann dort bei `ip` mit Rax = `ret` fortsetzen.
pub(crate) unsafe fn unwind_to(start: Context, frame: u64, ip: u64, rec: *mut ExceptionRecord, ret: u64, orig: *mut Context) -> ! {
    unwind_core(start, frame, ip, rec, ret, orig, false);
    unreachable!("unwind_core kehrt ohne nested nicht zurück")
}

/// Wickelt alle Frames unterhalb von `frame` ab (deren UHANDLER laufen) und liefert den Kontext
/// des Ziel-Frames, ohne dessen Handler zu rufen und ohne dort fortzusetzen – für Sprach-
/// handler, die danach selbst lokal abwickeln (C++-catch, „_UnwindNestedFrames“).
pub(crate) unsafe fn unwind_nested(start: Context, frame: u64, rec: *mut ExceptionRecord) -> Context {
    unwind_core(start, frame, 0, rec, 0, std::ptr::null_mut(), true)
}

#[allow(clippy::too_many_arguments)]
unsafe fn unwind_core(
    start: Context,
    frame: u64,
    ip: u64,
    rec: *mut ExceptionRecord,
    ret: u64,
    orig: *mut Context,
    nested: bool,
) -> Context {
    let mut local_rec = ExceptionRecord::new(STATUS_UNWIND, 0, start.rip(), &[]);
    let rec: &mut ExceptionRecord = if rec.is_null() { &mut local_rec } else { unsafe { &mut *rec } };
    let mut local_ctx = Box::<Context>::default();
    let ctxbuf: *mut Context = if orig.is_null() { &mut *local_ctx } else { orig };
    let mut cur = start;
    let mut steps = 0;
    loop {
        steps += 1;
        if steps > 100_000 {
            fatal("Abwicklung findet den Ziel-Frame nicht");
        }
        let pc = cur.rip();
        let pre = cur.clone();
        // SAFETY: cur beschreibt einen Zustand innerhalb von PE-Code.
        let Some((res, entry)) = (unsafe { unwind::step(UNW_FLAG_UHANDLER, &mut cur) }) else {
            // Aus PE-Code hinausgelaufen: weiter beim Frame, dessen Handler gerade läuft
            // Aus einem Handler heraus abgewickelt: beim Verteilen weiter am Ausnahmepunkt (damit
            // auch innere Frames abgewickelt werden), bei einer kollidierten Abwicklung beim
            // gerade abgewickelten Frame.
            match active_above(pre.rsp()) {
                Some(a) => {
                    cur = if a.unwinding { a.frame } else { a.fault };
                    continue;
                }
                None => fatal("Abwicklung verlässt den Programmcode ohne Ziel"),
            }
        };
        let is_target = frame != 0 && res.establisher_frame == frame;
        if is_target && nested {
            return pre;
        }
        if debug() {
            eprintln!(
                "seh: unwind pc=0x{pc:x} rsp=0x{:x} handler=0x{:x} frame=0x{:x} ziel=0x{frame:x} weiter=0x{:x}",
                pre.rsp(),
                res.handler,
                res.establisher_frame,
                cur.rip()
            );
        }
        if res.handler != 0 {
            let (fe, base) = entry.map_or((0, 0), |(e, b)| (e as u64, b as u64));
            // SAFETY: ctxbuf zeigt auf einen gültigen CONTEXT-Puffer (Aufrufer oder lokal).
            unsafe { (*ctxbuf).0.copy_from_slice(&pre.0) };
            let mut dc = DispatcherContext {
                control_pc: pc,
                image_base: base,
                function_entry: fe,
                establisher_frame: res.establisher_frame,
                target_ip: ip,
                context_record: ctxbuf,
                language_handler: res.handler,
                handler_data: res.handler_data,
                history_table: 0,
                scope_index: 0,
                fill0: 0,
            };
            rec.flags = (rec.flags & EXCEPTION_NONCONTINUABLE)
                | EXCEPTION_UNWINDING
                | if frame == 0 { EXCEPTION_EXIT_UNWIND } else { 0 }
                | if is_target { EXCEPTION_TARGET_UNWIND } else { 0 };
            let marker = 0u8;
            push_active(Active {
                unwinding: true,
                fault: pre.clone(),
                frame: pre.clone(),
                after: cur.clone(),
                marker: &marker as *const u8 as usize,
            });
            // SAFETY: Handleradresse stammt aus UNWIND_INFO des Images.
            let h: LanguageHandler = unsafe { std::mem::transmute(res.handler) };
            let _ = h(rec, res.establisher_frame, ctxbuf, &mut dc);
            pop_active();
            if is_target {
                // SAFETY: wie oben
                let mut fin = unsafe { (*ctxbuf).clone() };
                fin.set_reg(0, ret);
                fin.set_rip(dc.target_ip);
                finish_unwind(fin, rec);
            }
        } else if is_target {
            let mut fin = pre;
            fin.set_reg(0, ret);
            fin.set_rip(ip);
            finish_unwind(fin, rec);
        }
        if frame != 0 && res.establisher_frame > frame {
            fatal("Ziel-Frame beim Abwickeln übersprungen");
        }
        if cur.rip() == 0 {
            fatal("Abwicklung erreicht das Stack-Ende");
        }
        let _ = EXCEPTION_COLLIDED_UNWIND;
    }
}

/// Ende einer Abwicklung im Ziel-Frame. Bei STATUS_UNWIND_CONSOLIDATE nennt der erste Parameter
/// eine Funktion, die vorher läuft und die Fortsetzungsadresse liefert (Doku RtlRestoreContext).
/// So ruft die statisch gelinkte C++-Laufzeit von MSVC ihre catch-Blöcke auf.
fn finish_unwind(mut fin: Context, rec: &mut ExceptionRecord) -> ! {
    if rec.code == STATUS_UNWIND_CONSOLIDATE && rec.nparams >= 1 {
        let marker = 0u8;
        // Ausnahmen aus dem Rückruf laufen beim Ziel-Frame weiter
        push_active(Active {
            unwinding: false,
            fault: fin.clone(),
            frame: fin.clone(),
            after: fin.clone(),
            marker: &marker as *const u8 as usize,
        });
        // SAFETY: Rückruf der C-Laufzeit des Programms: PVOID (*)(EXCEPTION_RECORD*)
        let f: extern "win64" fn(*mut ExceptionRecord) -> u64 = unsafe { std::mem::transmute(rec.info[0]) };
        let ip = f(rec);
        pop_active();
        fin.set_rip(ip);
    }
    restore(&fin)
}

fn fatal(msg: &str) -> ! {
    eprintln!("nocta-pe: SEH-Fehler: {msg}");
    super::stdio::flush_all();
    unsafe { libc::_exit(0xC000_0028u32 as i32) } // STATUS_BAD_STACK
}

// ---- __C_specific_handler (__try / __except / __finally) ------------------------------------

#[repr(C)]
#[derive(Clone, Copy)]
struct ScopeEntry {
    begin: u32,
    end: u32,
    handler: u32,
    jump: u32,
}

pub unsafe extern "win64" fn __C_specific_handler(
    rec: *mut ExceptionRecord,
    frame: u64,
    ctx: *mut Context,
    dc: *mut DispatcherContext,
) -> u32 {
    // SAFETY: Aufruf durch unseren Verteiler mit gültigen Zeigern; HandlerData zeigt auf die
    // Scope-Tabelle des Compilers (Count, dann Einträge mit RVAs).
    unsafe {
        let dcr = &mut *dc;
        let base = dcr.image_base;
        let table = dcr.handler_data as *const u32;
        let count = *table;
        let entries = table.add(1) as *const ScopeEntry;
        let rva = dcr.control_pc.wrapping_sub(base) as u32;
        let r = &mut *rec;
        if r.flags & (EXCEPTION_UNWINDING | EXCEPTION_EXIT_UNWIND) == 0 {
            for i in dcr.scope_index..count {
                let e = *entries.add(i as usize);
                if rva < e.begin || rva >= e.end || e.jump == 0 {
                    continue;
                }
                let verdict = if e.handler == 1 {
                    1 // EXCEPTION_EXECUTE_HANDLER als Konstante
                } else {
                    let mut ptrs = ExceptionPointers { record: rec, context: ctx };
                    let f: extern "win64" fn(*mut ExceptionPointers, u64) -> i32 = std::mem::transmute(base + e.handler as u64);
                    f(&mut ptrs, frame)
                };
                if verdict < 0 {
                    return DISPOSITION_CONTINUE_EXECUTION;
                }
                if verdict > 0 {
                    // __except-Block ausführen: bis zu diesem Frame abwickeln, dann Sprung dorthin
                    // Ab dem Ausnahmepunkt abwickeln, damit __finally innerer Frames laufen
                    let start = (*ctx).clone();
                    let code = r.code as u64;
                    unwind_to(start, frame, base + e.jump as u64, rec, code, std::ptr::null_mut());
                }
            }
        } else {
            for i in dcr.scope_index..count {
                let e = *entries.add(i as usize);
                if rva < e.begin || rva >= e.end {
                    continue;
                }
                if r.flags & EXCEPTION_TARGET_UNWIND != 0 && e.jump != 0 && base + e.jump as u64 == dcr.target_ip {
                    break; // Ziel-__except erreicht: innere __finally sind erledigt
                }
                if e.jump == 0 {
                    // __finally: als „abnormal beendet“ aufrufen
                    dcr.scope_index = i + 1;
                    let f: extern "win64" fn(u8, u64) = std::mem::transmute(base + e.handler as u64);
                    f(1, frame);
                }
            }
        }
    }
    DISPOSITION_CONTINUE_SEARCH
}

// ---- Weitere Exporte -----------------------------------------------------------------------

static NEXT_VEH_ID: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);

fn add_vectored(list: &Mutex<Vec<(usize, usize)>>, first: u32, h: usize) -> usize {
    let id = NEXT_VEH_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut v = list.lock().unwrap();
    if first != 0 {
        v.insert(0, (id, h));
    } else {
        v.push((id, h));
    }
    id
}
fn remove_vectored(list: &Mutex<Vec<(usize, usize)>>, id: usize) -> u32 {
    let mut v = list.lock().unwrap();
    let n = v.len();
    v.retain(|e| e.0 != id);
    (v.len() != n) as u32
}
extern "win64" fn AddVectoredExceptionHandler(first: u32, h: usize) -> usize {
    add_vectored(&VECTORED, first, h)
}
extern "win64" fn RemoveVectoredExceptionHandler(id: usize) -> u32 {
    remove_vectored(&VECTORED, id)
}
extern "win64" fn AddVectoredContinueHandler(first: u32, h: usize) -> usize {
    add_vectored(&CONTINUE, first, h)
}
extern "win64" fn RemoveVectoredContinueHandler(id: usize) -> u32 {
    remove_vectored(&CONTINUE, id)
}

unsafe extern "win64" fn RtlLookupFunctionEntry(pc: u64, base: *mut u64, _hist: usize) -> *const RuntimeFunction {
    match unwind::lookup(pc) {
        Some((e, b)) => {
            if !base.is_null() {
                *base = b as u64;
            }
            e
        }
        None => std::ptr::null(),
    }
}

/// RtlVirtualUnwind(HandlerType, ImageBase, ControlPc, FunctionEntry, Context, HandlerData*,
/// EstablisherFrame*, ContextPointers) → Sprachhandler oder NULL.
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn RtlVirtualUnwind(
    ty: u32,
    base: u64,
    pc: u64,
    entry: *const RuntimeFunction,
    ctx: *mut Context,
    data: *mut u64,
    frame: *mut u64,
    _ptrs: usize,
) -> u64 {
    let r = unwind::virtual_unwind(ty as u8, base as usize, pc, entry, &mut *ctx);
    if !data.is_null() {
        *data = r.handler_data;
    }
    if !frame.is_null() {
        *frame = r.establisher_frame;
    }
    r.handler
}

unsafe extern "win64" fn RtlRestoreContext(ctx: *const Context, _rec: usize) {
    restore(&*ctx)
}

unsafe extern "win64" fn UnhandledExceptionFilter(ptrs: *mut ExceptionPointers) -> i32 {
    let rec = &*(*ptrs).record;
    exit_with(rec, true)
}

/// Programm sofort beenden, ohne Behandler zu fragen. Ohne eigenen Record gilt
/// STATUS_FAIL_FAST_EXCEPTION mit der Adresse des Aufrufs aus dem Kontext.
unsafe extern "win64" fn RaiseFailFastException(rec: usize, _ctx: usize, _flags: u32) {
    if rec == 0 {
        exit_with(&ExceptionRecord::new(0xC000_0602, 1, 0, &[]), true);
    }
    if crate::wow::active() {
        super::seh32::exit_with(rec, true);
    }
    exit_with(&*(rec as *const ExceptionRecord), true)
}

/// RtlPcToFileHeader: Image-Basis zu einer Adresse.
unsafe extern "win64" fn RtlPcToFileHeader(pc: u64, base: *mut u64) -> u64 {
    let b = unwind::image_for(pc).map_or(0, |i| i.base as u64);
    if !base.is_null() {
        *base = b;
    }
    b
}

pub fn kernel32_exports() -> super::ExportTable {
    vec![
        ("RaiseException", RaiseException as *const () as usize),
        ("RtlCaptureContext", RtlCaptureContext as *const () as usize),
        ("RtlCaptureStackBackTrace", RtlCaptureStackBackTrace as *const () as usize),
        ("CaptureStackBackTrace", RtlCaptureStackBackTrace as *const () as usize),
        ("RtlUnwindEx", RtlUnwindEx as *const () as usize),
        ("RtlUnwind", RtlUnwind as *const () as usize),
        ("RtlLookupFunctionEntry", RtlLookupFunctionEntry as *const () as usize),
        ("RtlVirtualUnwind", RtlVirtualUnwind as *const () as usize),
        ("RtlRestoreContext", RtlRestoreContext as *const () as usize),
        ("RtlPcToFileHeader", RtlPcToFileHeader as *const () as usize),
        ("AddVectoredExceptionHandler", AddVectoredExceptionHandler as *const () as usize),
        ("RemoveVectoredExceptionHandler", RemoveVectoredExceptionHandler as *const () as usize),
        ("AddVectoredContinueHandler", AddVectoredContinueHandler as *const () as usize),
        ("RemoveVectoredContinueHandler", RemoveVectoredContinueHandler as *const () as usize),
        ("UnhandledExceptionFilter", UnhandledExceptionFilter as *const () as usize),
        ("RaiseFailFastException", RaiseFailFastException as *const () as usize),
    ]
}

// ---- Signale --------------------------------------------------------------------------------

const ALT_STACK: usize = 64 * 1024;

/// Pro Thread: Alternativstack für den Signalhandler.
pub fn init_thread_signals() {
    let mem = Box::leak(vec![0u8; ALT_STACK].into_boxed_slice());
    let ss = libc::stack_t { ss_sp: mem.as_mut_ptr() as *mut _, ss_flags: 0, ss_size: ALT_STACK };
    unsafe { libc::sigaltstack(&ss, std::ptr::null_mut()) };
}

/// Einmal pro Prozess: Signalhandler für Hardware-Ausnahmen setzen.
pub fn install() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        for sig in [libc::SIGSEGV, libc::SIGBUS, libc::SIGFPE, libc::SIGILL] {
            let mut sa: libc::sigaction = std::mem::zeroed();
            // 32-Bit-Programme: Einstieg über den Übergangscode, der zuerst die FS-Basis
            // des Rust-Codes herstellt (D-030)
            sa.sa_sigaction = if crate::wow::active() { crate::wow::signal_entry() } else { on_signal as *const () as usize };
            sa.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK | libc::SA_NODEFER;
            libc::sigemptyset(&mut sa.sa_mask);
            libc::sigaction(sig, &sa, std::ptr::null_mut());
        }
    });
    init_thread_signals();
}

/// Rohe Rücksprungadressen auf stderr (ohne Speicheranforderung, für Abstürze in nocta-pe
/// selbst); mit „Bezug“ aus der Absturzmeldung per addr2line auflösbar.
unsafe fn raw_backtrace() {
    #[repr(C)]
    struct UnwindContext {
        _p: [u8; 0],
    }
    extern "C" {
        fn _Unwind_Backtrace(cb: extern "C" fn(*mut UnwindContext, *mut libc::c_void) -> i32, arg: *mut libc::c_void) -> i32;
        fn _Unwind_GetIP(ctx: *mut UnwindContext) -> usize;
    }
    extern "C" fn frame(ctx: *mut UnwindContext, arg: *mut libc::c_void) -> i32 {
        // SAFETY: arg zeigt auf den Zähler unten; ctx stammt vom Unwinder
        unsafe {
            let n = &mut *(arg as *mut u32);
            *n += 1;
            if *n > 40 {
                return 5; // _URC_END_OF_STACK
            }
            let ip = _Unwind_GetIP(ctx) as u64;
            let mut line = *b"  bei 0000000000000000\n";
            for i in 0..16 {
                line[6 + i] = b"0123456789abcdef"[(ip >> (4 * (15 - i)) & 0xF) as usize];
            }
            libc::write(2, line.as_ptr() as *const _, line.len());
        }
        0
    }
    let mut n = 0u32;
    _Unwind_Backtrace(frame, &mut n as *mut u32 as *mut libc::c_void);
}

/// Register im ucontext nach Windows-Nummerierung (siehe `Context::reg`)
const GREGS: [i32; 16] = [
    libc::REG_RAX,
    libc::REG_RCX,
    libc::REG_RDX,
    libc::REG_RBX,
    libc::REG_RSP,
    libc::REG_RBP,
    libc::REG_RSI,
    libc::REG_RDI,
    libc::REG_R8,
    libc::REG_R9,
    libc::REG_R10,
    libc::REG_R11,
    libc::REG_R12,
    libc::REG_R13,
    libc::REG_R14,
    libc::REG_R15,
];

/// CONTEXT aus einem Signalrahmen
///
/// # Safety
/// `uc` stammt vom Kernel, der zugehörige Signalhandler läuft noch.
pub(super) unsafe fn context_of(uc: &libc::ucontext_t) -> Context {
    let g = &uc.uc_mcontext.gregs;
    let mut ctx = Context::default();
    ctx.set_u64_at(unwind::CTX_FLAGS, CONTEXT_FULL_FLAGS as u64);
    for (n, r) in GREGS.into_iter().enumerate() {
        ctx.set_reg(n as u8, g[r as usize] as u64);
    }
    ctx.set_rip(g[libc::REG_RIP as usize] as u64);
    let efl = g[libc::REG_EFL as usize] as u32;
    ctx.0[unwind::CTX_EFLAGS..unwind::CTX_EFLAGS + 4].copy_from_slice(&efl.to_le_bytes());
    ctx.0[unwind::CTX_SEGCS..unwind::CTX_SEGCS + 2].copy_from_slice(&0x33u16.to_le_bytes());
    ctx.0[unwind::CTX_SEGSS..unwind::CTX_SEGSS + 2].copy_from_slice(&0x2Bu16.to_le_bytes());
    let fp = uc.uc_mcontext.fpregs;
    if !fp.is_null() {
        // FXSAVE-Bild samt XMM-Registern, im CONTEXT gleich aufgebaut
        let fpb = std::slice::from_raw_parts(fp as *const u8, 512);
        ctx.0[unwind::CTX_FLTSAVE..unwind::CTX_FLTSAVE + 512].copy_from_slice(fpb);
        ctx.0[unwind::CTX_MXCSR..unwind::CTX_MXCSR + 4].copy_from_slice(&(*fp).mxcsr.to_le_bytes());
    }
    ctx
}

/// Umkehrung: Der Thread läuft nach dem Signal mit den Teilen weiter, die ContextFlags nennt.
///
/// # Safety
/// Wie [`context_of`]; der Kontext muss einen Punkt beschreiben, an dem der Thread weiterlaufen kann.
pub(super) unsafe fn apply_context(uc: &mut libc::ucontext_t, new: &Context) {
    let mut ctx = context_of(uc);
    new.copy_parts(new.u64_at(unwind::CTX_FLAGS) as u32, &mut ctx);
    let g = &mut uc.uc_mcontext.gregs;
    for (n, r) in GREGS.into_iter().enumerate() {
        g[r as usize] = ctx.reg(n as u8) as i64;
    }
    g[libc::REG_RIP as usize] = ctx.rip() as i64;
    g[libc::REG_EFL as usize] = u32::from_le_bytes(ctx.0[unwind::CTX_EFLAGS..unwind::CTX_EFLAGS + 4].try_into().unwrap()) as i64;
    let fp = uc.uc_mcontext.fpregs;
    if !fp.is_null() {
        // Bytes 464 bis 511 gehören dem Kernel (Angaben zum erweiterten Zustand)
        std::ptr::copy_nonoverlapping(ctx.0.as_ptr().add(unwind::CTX_FLTSAVE), fp as *mut u8, 464);
        (*fp).mxcsr = u32::from_le_bytes(ctx.0[unwind::CTX_MXCSR..unwind::CTX_MXCSR + 4].try_into().unwrap()) & 0xFFFF;
    }
}

pub(crate) extern "C" fn on_signal(sig: i32, info: *mut libc::siginfo_t, uctx: *mut libc::c_void) {
    // SAFETY: Kernel liefert gültige siginfo/ucontext für diesen Thread.
    unsafe {
        let uc = &mut *(uctx as *mut libc::ucontext_t);
        let g = &mut uc.uc_mcontext.gregs;
        let rip = g[libc::REG_RIP as usize] as u64;
        // Erster Zugriff auf KUSER_SHARED_DATA: Seite anlegen, Befehl wiederholen
        if sig == libc::SIGSEGV && super::userdata::on_fault((*info).si_addr() as u64) {
            return;
        }
        // Codesegment 0x23: Fehler im 32-Bit-Code eines Programms (D-030)
        let is32 = g[libc::REG_CSGSFS as usize] as u16 == 0x23;
        // __fastfail (int 0x29): Das Programm hat einen Schaden an sich bemerkt und will sofort weg, ohne jeden Handler.
        // Der Kernel meldet den Befehl als Schutzverletzung mit der Nummer des Vektors.
        if sig == libc::SIGSEGV && g[libc::REG_TRAPNO as usize] == 13 && g[libc::REG_ERR as usize] == (0x29 << 3 | 2) {
            let reason = g[libc::REG_RCX as usize] as u32;
            eprintln!("nocta-pe: Das Windows-Programm hat sich selbst abgebrochen (__fastfail, Grund {reason}) bei {rip:#x}");
            super::process::note_exit_code(0xC000_0409_u32 as i32);
            libc::_exit(0xC000_0409_u32 as i32);
        }
        if !is32 && unwind::image_for(rip).is_none() {
            // Fehler außerhalb des Windows-Programms (z. B. in nocta-pe selbst): Standardverhalten
            let mut sa: libc::sigaction = std::mem::zeroed();
            sa.sa_sigaction = libc::SIG_DFL;
            libc::sigaction(sig, &sa, std::ptr::null_mut());
            // Ohne Speicheranforderung: Signal und Befehlszeiger als Hex für die Fehlersuche
            let mut msg =
                *b"nocta-pe: Absturz ausserhalb des Windows-Programms (Signal 00, RIP 0000000000000000, Bezug 0000000000000000)\n";
            let hex = |v: u64, out: &mut [u8]| {
                let n = out.len();
                for (i, o) in out.iter_mut().enumerate() {
                    *o = b"0123456789abcdef"[(v >> (4 * (n - 1 - i)) & 0xF) as usize];
                }
            };
            hex(sig as u64, &mut msg[59..61]);
            hex(rip, &mut msg[67..83]);
            // Bezugsadresse (diese Funktion) zum Umrechnen in Offsets der Programmdatei
            hex(on_signal as *const () as u64, &mut msg[91..107]);
            libc::write(2, msg.as_ptr() as *const _, msg.len());
            raw_backtrace();
            // Stapelinhalt, der wie Code-Adressen von nocta-pe aussieht (mögliche Rücksprünge)
            let rsp = g[libc::REG_RSP as usize] as u64;
            let base = on_signal as *const () as u64;
            let mut hits = 0;
            for k in 0..4096u64 {
                let v = std::ptr::read_volatile((rsp + 8 * k) as *const u64);
                if v > base.saturating_sub(0x0200_0000) && v < base + 0x0200_0000 {
                    let mut line = *b"  Stapel 0000000000000000\n";
                    for i in 0..16 {
                        line[9 + i] = b"0123456789abcdef"[(v >> (4 * (15 - i)) & 0xF) as usize];
                    }
                    libc::write(2, line.as_ptr() as *const _, line.len());
                    hits += 1;
                    if hits >= 48 {
                        break;
                    }
                }
            }
            return; // Befehl wird wiederholt und trifft nun den Standardhandler
        }
        let si = &*info;
        let addr = si.si_addr() as u64;
        let (code, params): (u32, Vec<u64>) = match sig {
            libc::SIGSEGV | libc::SIGBUS => {
                let err = g[libc::REG_ERR as usize] as u64;
                let trapno = g[libc::REG_TRAPNO as usize];
                if sig == libc::SIGBUS && si.si_code == 1 {
                    (STATUS_DATATYPE_MISALIGNMENT, vec![])
                } else {
                    // Seitenfehler (trap 14): Bit 1 = Schreiben, Bit 4 = Befehlsabruf
                    let kind = if trapno == 14 && err & 0x10 != 0 {
                        8
                    } else if trapno == 14 && err & 2 != 0 {
                        1
                    } else {
                        0
                    };
                    // GP-Fehler (trap 13, z. B. nicht-kanonische Adresse): Windows meldet 0xFFFF…
                    let a = if trapno == 13 { u64::MAX } else { addr };
                    (STATUS_ACCESS_VIOLATION, vec![kind, a])
                }
            }
            libc::SIGFPE => (
                match si.si_code {
                    1 => STATUS_INTEGER_DIVIDE_BY_ZERO, // FPE_INTDIV
                    2 => STATUS_INTEGER_OVERFLOW,       // FPE_INTOVF
                    3 => STATUS_FLOAT_DIVIDE_BY_ZERO,   // FPE_FLTDIV
                    _ => STATUS_FLOAT_INVALID_OPERATION,
                },
                vec![],
            ),
            _ => (STATUS_ILLEGAL_INSTRUCTION, vec![]),
        };
        if is32 {
            super::seh32::redirect(uc, code, &params);
            return;
        }
        let ctx = context_of(uc);
        let g = &mut uc.uc_mcontext.gregs;
        let rec = ExceptionRecord::new(code, 0, rip, &params);
        // Auf den Thread-Stack legen (Abstand > 128 Byte; Windows kennt keine Red Zone)
        let rsp = g[libc::REG_RSP as usize] as u64;
        let ctx_addr = (rsp - 128 - unwind::CONTEXT_SIZE as u64) & !15;
        let rec_addr = (ctx_addr - std::mem::size_of::<ExceptionRecord>() as u64) & !15;
        let new_rsp = (rec_addr - 64) & !15;
        std::ptr::write(ctx_addr as *mut Context, ctx);
        std::ptr::write(rec_addr as *mut ExceptionRecord, rec);
        // Thread nach dem Signal in signal_dispatch(rec, ctx) fortsetzen (wie nach einem call)
        std::ptr::write((new_rsp - 8) as *mut u64, 0);
        g[libc::REG_RSP as usize] = (new_rsp - 8) as i64;
        g[libc::REG_RIP as usize] = signal_dispatch as *const () as usize as i64;
        g[libc::REG_RDI as usize] = rec_addr as i64;
        g[libc::REG_RSI as usize] = ctx_addr as i64;
    }
}

extern "sysv64" fn signal_dispatch(rec: *mut ExceptionRecord, ctx: *mut Context) -> ! {
    // SAFETY: vom Signalhandler auf dem Thread-Stack angelegt.
    unsafe { dispatch(&mut *rec, &mut *ctx) }
}
