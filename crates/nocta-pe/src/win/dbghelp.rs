//! dbghelp/imagehlp: Hilfen rund um PE-Abbilder (nach Bedarf echter Programme).
//!
//! Quelle: Microsoft-Dokumentation (ImageNtHeader) und PE/COFF-Spezifikation.
//! ImageNtHeader prüft die Signaturen „MZ“ und „PE\0\0“ eines geladenen Abbilds und liefert den
//! Zeiger auf IMAGE_NT_HEADERS; sonst NULL.

#![allow(non_snake_case)]

/// IMAGE_NT_HEADERS eines Abbilds im Speicher
unsafe extern "win64" fn ImageNtHeader(base: usize) -> usize {
    if base == 0 {
        crate::teb::set_last_error(87);
        return 0;
    }
    let b = base as *const u8;
    if (b as *const u16).read_unaligned() != 0x5A4D {
        crate::teb::set_last_error(193); // ERROR_BAD_EXE_FORMAT
        return 0;
    }
    let lfanew = (b.add(0x3C) as *const i32).read_unaligned();
    if !(0..0x1000_0000).contains(&lfanew) {
        crate::teb::set_last_error(193);
        return 0;
    }
    let nt = b.add(lfanew as usize);
    if (nt as *const u32).read_unaligned() != 0x0000_4550 {
        crate::teb::set_last_error(193);
        return 0;
    }
    nt as usize
}

/// SymInitialize und Verwandte: Es gibt nie Symboldateien (PDB). Die Anmeldung gelingt trotzdem,
/// weil Programme sie beim Ausgeben eines Stapels voraussetzen; jede Suche meldet dann „kein
/// Symbol gefunden“, wie Windows ohne PDB.
extern "win64" fn SymInitialize(_process: usize, _path: usize, _invade: i32) -> i32 {
    1
}
extern "win64" fn SymInitializeW(_process: usize, _path: usize, _invade: i32) -> i32 {
    1
}
extern "win64" fn SymCleanup(_process: usize) -> i32 {
    1
}
static OPTIONS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x2); // SYMOPT_UNDNAME
extern "win64" fn SymSetOptions(o: u32) -> u32 {
    OPTIONS.store(o, std::sync::atomic::Ordering::Relaxed);
    o
}
extern "win64" fn SymGetOptions() -> u32 {
    OPTIONS.load(std::sync::atomic::Ordering::Relaxed)
}
fn no_symbol() -> i32 {
    crate::teb::set_last_error(487); // ERROR_INVALID_ADDRESS
    0
}
extern "win64" fn SymFromAddr(_process: usize, _addr: u64, _displacement: usize, _symbol: usize) -> i32 {
    no_symbol()
}
extern "win64" fn SymFromAddrW(_process: usize, _addr: u64, _displacement: usize, _symbol: usize) -> i32 {
    no_symbol()
}
extern "win64" fn SymGetLineFromAddr64(_process: usize, _addr: u64, _displacement: usize, _line: usize) -> i32 {
    no_symbol()
}
extern "win64" fn SymGetLineFromAddrW64(_process: usize, _addr: u64, _displacement: usize, _line: usize) -> i32 {
    no_symbol()
}
extern "win64" fn SymGetModuleBase64(_process: usize, addr: u64) -> u64 {
    let r = crate::mem::query(addr as usize);
    if r.mem_type == crate::mem::MEM_IMAGE {
        r.allocation_base as u64
    } else {
        no_symbol() as u64
    }
}
extern "win64" fn SymRefreshModuleList(_process: usize) -> i32 {
    1
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        ImageNtHeader,
        SymInitialize,
        SymInitializeW,
        SymCleanup,
        SymSetOptions,
        SymGetOptions,
        SymFromAddr,
        SymFromAddrW,
        SymGetLineFromAddr64,
        SymGetLineFromAddrW64,
        SymGetModuleBase64,
        SymRefreshModuleList,
    ]
}
