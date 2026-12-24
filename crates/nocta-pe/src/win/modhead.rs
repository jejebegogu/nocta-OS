//! Kopf einer PE-Datei im Speicher für eingebaute DLLs.
//!
//! Quelle: Microsoft „PE Format“. Ein HMODULE ist unter Windows die Adresse des geladenen Images,
//! und Programme lesen dort den Kopf (Chromium prüft so jede DLL, bevor es ihre Exporte sucht).
//! Unsere DLLs haben kein Image; an ihrem Handle liegt deshalb eine nur lesbare Seite mit gültigem
//! Kopf und einer leeren Exportliste, die nur den Namen der DLL nennt. Die Funktionen selbst gibt
//! es ausschließlich über GetProcAddress. Ausnahme ist die ntdll in 64 Bit: Chromes Schutz vor
//! fremden DLLs (chrome_elf) liest deren Exportliste selbst und bricht das Programm ab, wenn ein
//! Name darin fehlt. Sie bekommt eine echte Liste mit Sprungstellen zu unseren Funktionen.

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

/// Exportliste und Sprungstellen an den Kopf hängen. Sprungstelle: `jmp [rip+0]` und die Adresse.
fn with_exports(mut b: Vec<u8>, dll: &str, mut table: super::ExportTable) -> Vec<u8> {
    // Chromium sucht binär: Namen aufsteigend und jeder nur einmal; von gleichen zählt der erste
    table.sort_by_key(|e| e.0);
    table.dedup_by_key(|e| e.0);
    let n = table.len();
    let jumps = b.len();
    for (_, addr) in &table {
        b.extend([0xFF, 0x25, 0, 0, 0, 0]);
        b.extend((*addr as u64).to_le_bytes());
        b.extend([0xCC, 0xCC]);
    }
    // IMAGE_EXPORT_DIRECTORY, dann Adressen, Namenszeiger, Ordinalzahlen und die Namen
    let dir = b.len();
    let (funcs, names, ords) = (dir + 40, dir + 40 + 4 * n, dir + 40 + 8 * n);
    let mut text = dll.as_bytes().to_vec();
    text.extend(b".dll\0");
    let text_at = ords + 2 * n;
    let mut name_rvas = Vec::new();
    for (name, _) in &table {
        name_rvas.push((text_at + text.len()) as u32);
        text.extend(name.as_bytes());
        text.push(0);
    }
    let n32 = n as u32;
    for v in [0, 0, 0, text_at as u32, 1, n32, n32, funcs as u32, names as u32, ords as u32] {
        b.extend(v.to_le_bytes());
    }
    b.extend((0..n).flat_map(|i| ((jumps + 16 * i) as u32).to_le_bytes()));
    b.extend(name_rvas.iter().flat_map(|r| r.to_le_bytes()));
    b.extend((0..n as u16).flat_map(u16::to_le_bytes));
    b.extend(text);
    let size = b.len() - dir;
    let o = 0x98 + 112; // Verzeichnis 0 im optionalen Kopf (PE32+)
    b[o..o + 4].copy_from_slice(&(dir as u32).to_le_bytes());
    b[o + 4..o + 8].copy_from_slice(&(size as u32).to_le_bytes());
    b.resize(b.len().next_multiple_of(PAGE), 0);
    let total = (b.len() as u32).to_le_bytes();
    b[0x98 + 56..0x98 + 60].copy_from_slice(&total); // SizeOfImage
    b
}

/// Kopf an die Adresse `base` legen. Schlägt das fehl, bleibt das Handle ein bloßer Wert, mit dem
/// GetProcAddress weiter geht.
pub(super) fn map(dll: &str, base: usize) {
    // Der reservierte Bereich der 32-Bit-Welt gehört uns, bei 64 Bit könnte dort schon etwas liegen
    let fixed = if crate::wow::active() { libc::MAP_FIXED } else { libc::MAP_FIXED_NOREPLACE };
    let flags = libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | fixed;
    let mut head = image(dll, base, !crate::wow::active());
    if dll == "ntdll" && !crate::wow::active() {
        let full = with_exports(head.clone(), dll, super::builtin_exports(dll).unwrap_or_default());
        // Zwischen zwei Handles liegen 64 KB
        if full.len() <= 0x10000 {
            head = full;
        }
    }
    let size = head.len();
    // SAFETY: neue eigene Seiten; beschrieben werden sie nur, wenn sie an der gewünschten Stelle liegen
    unsafe {
        let p = libc::mmap(base as *mut _, size, libc::PROT_READ | libc::PROT_WRITE, flags, -1, 0);
        if p == libc::MAP_FAILED {
            return;
        }
        if p as usize != base {
            libc::munmap(p, size);
            return;
        }
        std::ptr::copy_nonoverlapping(head.as_ptr(), p as *mut u8, size);
        libc::mprotect(p, PAGE, libc::PROT_READ);
        if size > PAGE {
            libc::mprotect(p.add(PAGE), size - PAGE, libc::PROT_READ | libc::PROT_EXEC);
            crate::mem::track(base + PAGE, size - PAGE, PAGE_EXECUTE_READ, MEM_IMAGE, base);
        }
    }
    crate::mem::track(base, PAGE, PAGE_READONLY, MEM_IMAGE, base);
}
const PAGE_READONLY: u32 = 0x02;
const PAGE_EXECUTE_READ: u32 = 0x20;
const MEM_IMAGE: u32 = 0x100_0000;

#[cfg(test)]
mod tests {
    #[test]
    fn export_list_leads_to_the_functions() {
        extern "C" fn answer() -> u32 {
            42
        }
        let table = vec![("NtZ", 1usize), ("NtA", answer as *const () as usize), ("NtA", 2)];
        let b = super::with_exports(super::image("ntdll", 0x7E00_0000, true), "ntdll", table);
        assert_eq!(b.len() % super::PAGE, 0);
        let u = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
        let dir = u(0x98 + 112);
        assert_eq!((u(dir + 20), u(dir + 24)), (2, 2));
        let name = |i: usize| std::ffi::CStr::from_bytes_until_nul(&b[u(u(dir + 32) + 4 * i)..]).unwrap().to_str().unwrap();
        assert_eq!((name(0), name(1)), ("NtA", "NtZ"));
        let jump = u(u(dir + 28));
        assert_eq!(b[jump..jump + 6], [0xFF, 0x25, 0, 0, 0, 0]);
        assert_eq!(b[jump + 6..jump + 14], (answer as *const () as usize as u64).to_le_bytes());
    }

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
