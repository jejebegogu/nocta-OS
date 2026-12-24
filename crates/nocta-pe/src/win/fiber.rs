#![allow(non_snake_case)]
//! kernel32: Fasern (Fibers), also vom Programm selbst umgeschaltete Stapel. Nur 64 Bit.
//!
//! Quellen: Microsoft-Dokumentation „ConvertThreadToFiber“, „CreateFiberEx“, „SwitchToFiber“,
//! „DeleteFiber“, „GetCurrentFiber“ (liest NT_TIB.FiberData, gs:[0x20]; das erste Feld dort ist
//! der Parameter, den GetFiberData liefert) und „x64 calling convention“ (zu erhaltende Register).
//!
//! Beim Umschalten werden die nach der Windows-Aufrufkonvention zu erhaltenden Register auf dem
//! alten Stapel gesichert und die Stapelgrenzen im TEB ausgetauscht.

use super::kernel32::{Bool, FALSE, TRUE};
use crate::{mem, teb};

const TEB_FIBER_DATA: usize = 0x20;
const ERROR_ALREADY_FIBER: u32 = 1280;
const ERROR_ALREADY_THREAD: u32 = 1281;

#[repr(C)]
struct Fiber {
    /// Muss vorn stehen: GetFiberData liest das erste Feld
    param: usize,
    rsp: usize,
    stack_base: usize,
    stack_limit: usize,
    start: usize,
    /// Eigene Abbildung (Anfang, Länge); 0 bei umgewandelten Threads
    map: (usize, usize),
}

std::arch::global_asm!(
    ".globl nocta_fiber_switch",
    // rdi = Ablage für den alten Stapelzeiger, rsi = neuer Stapelzeiger (SysV-Aufruf). rdi/rsi
    // gehören dem Aufrufer in Rust; xmm6-15 sichert die win64-Funktion SwitchToFiber.
    "nocta_fiber_switch:",
    "push rbp",
    "push rbx",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "sub rsp, 8",
    "stmxcsr [rsp]",
    "fnstcw [rsp+4]",
    "mov [rdi], rsp",
    "mov rsp, rsi",
    "ldmxcsr [rsp]",
    "fldcw [rsp+4]",
    "add rsp, 8",
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop rbx",
    "pop rbp",
    "ret",
    ".globl nocta_fiber_entry",
    // Erster Lauf einer Faser: Zeiger auf Fiber liegt in rbx
    "nocta_fiber_entry:",
    "mov rdi, rbx",
    "call {run}",
    "ud2",
    run = sym run,
);
extern "C" {
    fn nocta_fiber_switch(save: *mut usize, to: usize);
    fn nocta_fiber_entry();
}

unsafe extern "C" fn run(f: *const Fiber) -> ! {
    // SAFETY: Startadresse vom Programm: void WINAPI fn(void*)
    let start: unsafe extern "win64" fn(usize) = std::mem::transmute((*f).start);
    start((*f).param);
    // Kehrt die Faserfunktion zurück, endet laut Dokumentation der Thread
    super::sync::ExitThread(0)
}

unsafe fn tib(off: usize) -> *mut usize {
    (teb::current_teb() + off) as *mut usize
}

unsafe extern "win64" fn ConvertThreadToFiber(param: usize) -> usize {
    if *tib(TEB_FIBER_DATA) != 0 {
        teb::set_last_error(ERROR_ALREADY_FIBER);
        return 0;
    }
    let f = Box::into_raw(Box::new(Fiber { param, rsp: 0, stack_base: 0, stack_limit: 0, start: 0, map: (0, 0) })) as usize;
    *tib(TEB_FIBER_DATA) = f;
    f
}
unsafe extern "win64" fn ConvertThreadToFiberEx(param: usize, _flags: u32) -> usize {
    ConvertThreadToFiber(param)
}
unsafe extern "win64" fn ConvertFiberToThread() -> Bool {
    let f = *tib(TEB_FIBER_DATA);
    if f == 0 {
        teb::set_last_error(ERROR_ALREADY_THREAD);
        return FALSE;
    }
    *tib(TEB_FIBER_DATA) = 0;
    // Nur umgewandelte Threads freigeben: auf dem Stapel einer erzeugten Faser laufen wir noch
    if (*(f as *const Fiber)).map.1 == 0 {
        drop(Box::from_raw(f as *mut Fiber));
    }
    TRUE
}
unsafe extern "win64" fn IsThreadAFiber() -> Bool {
    (*tib(TEB_FIBER_DATA) != 0) as Bool
}

unsafe extern "win64" fn CreateFiber(size: usize, start: usize, param: usize) -> usize {
    CreateFiberEx(0, size, 0, start, param)
}
unsafe extern "win64" fn CreateFiberEx(commit: usize, reserve: usize, _flags: u32, start: usize, param: usize) -> usize {
    // Linux belegt Stapelseiten erst bei Gebrauch: immer gleich alles beschreibbar abbilden.
    // Mindestens 1 MiB (Windows-Vorgabe), denn auch die API-Funktionen laufen auf diesem Stapel.
    let len = mem::align_up(commit.max(reserve).max(1 << 20), mem::GRANULARITY);
    let Some(base) = mem::map_aligned(len, libc::PROT_READ | libc::PROT_WRITE) else {
        teb::set_last_error(8); // ERROR_NOT_ENOUGH_MEMORY
        return 0;
    };
    libc::mprotect(base as *mut _, mem::PAGE_SIZE, libc::PROT_NONE);
    let top = base + len;
    let f = Box::into_raw(Box::new(Fiber {
        param,
        rsp: 0,
        stack_base: top,
        stack_limit: base + mem::PAGE_SIZE,
        start,
        map: (base, len),
    }));
    // Von oben: Rücksprung, rbp, rbx, r12–r15, MXCSR und FPU-Steuerwort des erzeugenden Threads.
    // Nach „ret“ steht rsp auf top-32 und damit 16-Byte-ausgerichtet, wie nocta_fiber_entry es
    // vor seinem „call“ braucht.
    let sp = (top - 32 - 8 * 8) as *mut usize;
    let mut fp = 0usize;
    std::arch::asm!("stmxcsr [{0}]", "fnstcw [{0}+4]", in(reg) &mut fp);
    sp.write(fp);
    sp.add(5).write(f as usize); // rbx
    sp.add(7).write(nocta_fiber_entry as *const () as usize);
    (*f).rsp = sp as usize;
    f as usize
}

unsafe extern "win64" fn SwitchToFiber(to: usize) {
    let teb = teb::current_teb();
    let field = |o: usize| (teb + o) as *mut usize;
    let from = *field(TEB_FIBER_DATA) as *mut Fiber;
    if from as usize == to || from.is_null() {
        return;
    }
    let to = to as *mut Fiber;
    (*from).stack_base = *field(teb::TEB_STACK_BASE);
    (*from).stack_limit = *field(teb::TEB_STACK_LIMIT);
    if (*to).stack_base != 0 {
        *field(teb::TEB_STACK_BASE) = (*to).stack_base;
        *field(teb::TEB_STACK_LIMIT) = (*to).stack_limit;
    }
    *field(TEB_FIBER_DATA) = to as usize;
    // SAFETY: rsp der Zielfaser stammt von CreateFiberEx oder einem früheren Umschalten
    nocta_fiber_switch(&mut (*from).rsp, (*to).rsp);
}

unsafe extern "win64" fn DeleteFiber(f: usize) {
    if f == 0 {
        return;
    }
    if f == *tib(TEB_FIBER_DATA) {
        // Laufende Faser: laut Dokumentation endet der Thread
        super::sync::ExitThread(1);
    }
    let f = Box::from_raw(f as *mut Fiber);
    if f.map.1 != 0 {
        libc::munmap(f.map.0 as *mut _, f.map.1);
    }
}

pub fn exports() -> super::ExportTable {
    if crate::wow::active() {
        return Vec::new();
    }
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        ConvertThreadToFiber,
        ConvertThreadToFiberEx,
        ConvertFiberToThread,
        IsThreadAFiber,
        CreateFiber,
        CreateFiberEx,
        SwitchToFiber,
        DeleteFiber,
    ]
}
