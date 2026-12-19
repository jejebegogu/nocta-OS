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

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![ImageNtHeader]
}
