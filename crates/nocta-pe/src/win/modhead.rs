//! Kopf einer PE-Datei im Speicher für eingebaute DLLs.
//!
//! Quelle: Microsoft „PE Format“. Ein HMODULE ist unter Windows die Adresse des geladenen Images,
//! und Programme lesen dort den Kopf (Chromium prüft so jede DLL, bevor es ihre Exporte sucht).
//! Unsere DLLs haben kein Image; an ihrem Handle liegt deshalb eine nur lesbare Seite mit gültigem
//! Kopf und einer leeren Exportliste, die nur den Namen der DLL nennt. Die Funktionen selbst gibt
//! es ausschließlich über GetProcAddress.

const PAGE: usize = 0x1000;
const EXPORTS_AT: usize = 0x300;
const NAME_AT: usize = 0x340;

fn image(dll: &str, base: usize, wide: bool) -> Vec<u8> {
    let mut b = vec![0u8; PAGE];
    let mut put = |at: usize, v: &[u8]| b[at..at + v.len()].copy_from_slice(v);
    put(0, b"MZ");
    put(0x3C, &0x80u32.to_le_bytes()); // e_lfanew
    put(0x80, b"PE\0\0");
    put(0x84, &if wide { 0x8664u16 } else { 0x014C }.to_le_bytes());
    let optional = if wide { 240u16 } else { 224 };
    put(0x94, &optional.to_le_bytes()); // SizeOfOptionalHeader, davor: keine Sektionen
    put(0x96, &if wide { 0x2022u16 } else { 0x2102 }.to_le_bytes()); // DLL, ausführbar
    let o = 0x98;
    put(o, &if wide { 0x20Bu16 } else { 0x10B }.to_le_bytes());
    match wide {
        true => put(o + 24, &(base as u64).to_le_bytes()),
        false => put(o + 28, &(base as u32).to_le_bytes()),
    }
    put(o + 32, &(PAGE as u32).to_le_bytes()); // SectionAlignment
    put(o + 36, &0x200u32.to_le_bytes()); // FileAlignment
    put(o + 40, &10u16.to_le_bytes()); // Betriebssystem 10.0
    put(o + 48, &10u16.to_le_bytes()); // Subsystem 10.0
    put(o + 56, &(PAGE as u32).to_le_bytes()); // SizeOfImage
    put(o + 60, &(PAGE as u32).to_le_bytes()); // SizeOfHeaders
    put(o + 68, &3u16.to_le_bytes()); // IMAGE_SUBSYSTEM_WINDOWS_CUI
    let directories = o + if wide { 112 } else { 96 };
    put(directories - 4, &16u32.to_le_bytes()); // NumberOfRvaAndSizes
    put(directories, &(EXPORTS_AT as u32).to_le_bytes());
    put(directories + 4, &((NAME_AT - EXPORTS_AT + dll.len() + 5) as u32).to_le_bytes());
    // IMAGE_EXPORT_DIRECTORY: Name, erste Ordinalzahl, null Funktionen
    put(EXPORTS_AT + 12, &(NAME_AT as u32).to_le_bytes());
    put(EXPORTS_AT + 16, &1u32.to_le_bytes());
    put(NAME_AT, dll.as_bytes());
    put(NAME_AT + dll.len(), b".dll\0");
    b
}

/// Kopf an die Adresse `base` legen. Schlägt das fehl, bleibt das Handle ein bloßer Wert, mit dem
/// GetProcAddress weiter geht.
pub(super) fn map(dll: &str, base: usize) {
    // Der reservierte Bereich der 32-Bit-Welt gehört uns, bei 64 Bit könnte dort schon etwas liegen
    let fixed = if crate::wow::active() { libc::MAP_FIXED } else { libc::MAP_FIXED_NOREPLACE };
    let flags = libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | fixed;
    let head = image(dll, base, !crate::wow::active());
    // SAFETY: neue eigene Seite; beschrieben wird sie nur, wenn sie an der gewünschten Stelle liegt
    unsafe {
        let p = libc::mmap(base as *mut _, PAGE, libc::PROT_READ | libc::PROT_WRITE, flags, -1, 0);
        if p == libc::MAP_FAILED {
            return;
        }
        if p as usize != base {
            libc::munmap(p, PAGE);
            return;
        }
        std::ptr::copy_nonoverlapping(head.as_ptr(), p as *mut u8, PAGE);
        libc::mprotect(p, PAGE, libc::PROT_READ);
    }
    crate::mem::track(base, PAGE, PAGE_READONLY, MEM_IMAGE, base);
}
const PAGE_READONLY: u32 = 0x02;
const MEM_IMAGE: u32 = 0x100_0000;

#[cfg(test)]
mod tests {
    #[test]
    fn kopf_ist_gueltig() {
        for wide in [true, false] {
            let b = super::image("kernel32", 0x7E00_0000, wide);
            let pe = crate::pe::PeFile::parse(&b).expect("gültige PE-Datei");
            assert!(pe.is_dll());
            assert_eq!(&b[super::NAME_AT..super::NAME_AT + 13], b"kernel32.dll\0");
        }
    }
}
