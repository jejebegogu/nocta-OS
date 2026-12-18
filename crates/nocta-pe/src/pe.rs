//! PE32+-Parser (Portable Executable, 64 Bit).
//!
//! Grundlage: Microsoft „PE Format“-Spezifikation (learn.microsoft.com/windows/win32/debug/pe-format).
//! Der Parser arbeitet ausschließlich auf einem Byte-Slice und prüft alle Offsets, damit
//! beschädigte oder bösartige Dateien nur Fehler und keine Abstürze auslösen.

use std::fmt;

pub const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;
pub const IMAGE_FILE_DLL: u16 = 0x2000;
pub const PE32PLUS_MAGIC: u16 = 0x20b;
pub const PE32_MAGIC: u16 = 0x10b;
pub const IMAGE_FILE_MACHINE_I386: u16 = 0x14c;

pub const DIR_EXPORT: usize = 0;
pub const DIR_IMPORT: usize = 1;
pub const DIR_RESOURCE: usize = 2;
pub const DIR_EXCEPTION: usize = 3;
pub const DIR_BASERELOC: usize = 5;
pub const DIR_TLS: usize = 9;
pub const DIR_IAT: usize = 12;

pub const SCN_MEM_EXECUTE: u32 = 0x2000_0000;
pub const SCN_MEM_READ: u32 = 0x4000_0000;
pub const SCN_MEM_WRITE: u32 = 0x8000_0000;
pub const SCN_CNT_UNINITIALIZED_DATA: u32 = 0x0000_0080;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeError {
    Truncated(&'static str),
    BadMagic(&'static str),
    Unsupported(String),
    BadRva(u32),
}

impl fmt::Display for PeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PeError::Truncated(w) => write!(f, "Datei zu kurz ({w})"),
            PeError::BadMagic(w) => write!(f, "keine gültige PE-Datei ({w})"),
            PeError::Unsupported(w) => write!(f, "nicht unterstützt: {w}"),
            PeError::BadRva(r) => write!(f, "ungültige RVA 0x{r:x}"),
        }
    }
}
impl std::error::Error for PeError {}

/// Kleiner, grenzgeprüfter Leser.
#[derive(Clone, Copy)]
pub struct Bytes<'a>(pub &'a [u8]);

impl<'a> Bytes<'a> {
    pub fn u8(&self, off: usize) -> Option<u8> {
        self.0.get(off).copied()
    }
    pub fn u16(&self, off: usize) -> Option<u16> {
        Some(u16::from_le_bytes(self.0.get(off..off.checked_add(2)?)?.try_into().ok()?))
    }
    pub fn u32(&self, off: usize) -> Option<u32> {
        Some(u32::from_le_bytes(self.0.get(off..off.checked_add(4)?)?.try_into().ok()?))
    }
    pub fn u64(&self, off: usize) -> Option<u64> {
        Some(u64::from_le_bytes(self.0.get(off..off.checked_add(8)?)?.try_into().ok()?))
    }
    /// Nullterminierter ASCII-String ab `off`.
    pub fn cstr(&self, off: usize) -> Option<&'a str> {
        let rest = self.0.get(off..)?;
        let end = rest.iter().position(|&b| b == 0)?;
        std::str::from_utf8(&rest[..end]).ok()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DataDirectory {
    pub rva: u32,
    pub size: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub virtual_size: u32,
    pub virtual_address: u32,
    pub raw_size: u32,
    pub raw_offset: u32,
    pub characteristics: u32,
}

impl Section {
    /// Größe im Speicher (VirtualSize 0 bedeutet bei manchen Linkern: Rohgröße).
    pub fn mem_size(&self) -> u32 {
        if self.virtual_size == 0 {
            self.raw_size
        } else {
            self.virtual_size
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportName {
    Name { hint: u16, name: String },
    Ordinal(u16),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportEntry {
    pub name: ImportName,
    /// RVA des IAT-Eintrags, in den die aufgelöste Adresse geschrieben wird.
    pub iat_rva: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportDll {
    pub dll: String,
    pub entries: Vec<ImportEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relocation {
    pub rva: u32,
    pub kind: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlsDirectory {
    /// Absolute VAs (bezogen auf die bevorzugte ImageBase).
    pub raw_data_start: u64,
    pub raw_data_end: u64,
    pub address_of_index: u64,
    pub address_of_callbacks: u64,
    pub size_of_zero_fill: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportTarget {
    Rva(u32),
    Forwarder(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Export {
    pub name: Option<String>,
    pub ordinal: u16,
    pub target: ExportTarget,
}

/// Geparste PE32+-Datei.
#[derive(Debug, Clone)]
pub struct PeFile<'a> {
    pub data: &'a [u8],
    pub machine: u16,
    pub characteristics: u16,
    pub image_base: u64,
    pub entry_rva: u32,
    pub section_alignment: u32,
    pub file_alignment: u32,
    pub size_of_image: u32,
    pub size_of_headers: u32,
    pub subsystem: u16,
    pub dll_characteristics: u16,
    pub stack_reserve: u64,
    pub stack_commit: u64,
    pub dirs: Vec<DataDirectory>,
    pub sections: Vec<Section>,
    /// PE32 (i386, 32 Bit, D-030) statt PE32+
    pub is32: bool,
}

impl<'a> PeFile<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, PeError> {
        let b = Bytes(data);
        if b.u16(0) != Some(0x5a4d) {
            return Err(PeError::BadMagic("MZ-Signatur fehlt"));
        }
        let pe_off = b.u32(0x3c).ok_or(PeError::Truncated("e_lfanew"))? as usize;
        if b.u32(pe_off) != Some(0x0000_4550) {
            return Err(PeError::BadMagic("PE-Signatur fehlt"));
        }
        let coff = pe_off + 4;
        let machine = b.u16(coff).ok_or(PeError::Truncated("COFF-Header"))?;
        let nsections = b.u16(coff + 2).ok_or(PeError::Truncated("COFF-Header"))? as usize;
        let opt_size = b.u16(coff + 16).ok_or(PeError::Truncated("COFF-Header"))? as usize;
        let characteristics = b.u16(coff + 18).ok_or(PeError::Truncated("COFF-Header"))?;
        let opt = coff + 20;
        let magic = b.u16(opt).ok_or(PeError::Truncated("Optional Header"))?;
        let is32 = match (magic, machine) {
            (PE32PLUS_MAGIC, IMAGE_FILE_MACHINE_AMD64) => false,
            (PE32_MAGIC, IMAGE_FILE_MACHINE_I386) => true,
            (PE32PLUS_MAGIC | PE32_MAGIC, m) => return Err(PeError::Unsupported(format!("Maschinentyp 0x{m:x} (nur x86-64 und i386)"))),
            (m, _) => return Err(PeError::Unsupported(format!("Optional-Header-Magic 0x{m:x}"))),
        };
        let t = PeError::Truncated("Optional Header");
        // PE32 und PE32+ unterscheiden sich ab ImageBase (4 statt 8 Byte, BaseOfData davor)
        let entry_rva = b.u32(opt + 16).ok_or(t.clone())?;
        let image_base = if is32 { b.u32(opt + 28).ok_or(t.clone())? as u64 } else { b.u64(opt + 24).ok_or(t.clone())? };
        let section_alignment = b.u32(opt + 32).ok_or(t.clone())?;
        let file_alignment = b.u32(opt + 36).ok_or(t.clone())?;
        let size_of_image = b.u32(opt + 56).ok_or(t.clone())?;
        let size_of_headers = b.u32(opt + 60).ok_or(t.clone())?;
        let subsystem = b.u16(opt + 68).ok_or(t.clone())?;
        let dll_characteristics = b.u16(opt + 70).ok_or(t.clone())?;
        let (stack_reserve, stack_commit, dirs_at) = if is32 {
            (b.u32(opt + 72).ok_or(t.clone())? as u64, b.u32(opt + 76).ok_or(t.clone())? as u64, 96)
        } else {
            (b.u64(opt + 72).ok_or(t.clone())?, b.u64(opt + 80).ok_or(t.clone())?, 112)
        };
        let ndirs = (b.u32(opt + dirs_at - 4).ok_or(t.clone())? as usize).min(16);
        if dirs_at + ndirs * 8 > opt_size {
            return Err(PeError::Truncated("Data Directories"));
        }
        let dirs = (0..ndirs)
            .map(|i| {
                let o = opt + dirs_at + i * 8;
                Ok(DataDirectory { rva: b.u32(o).ok_or(t.clone())?, size: b.u32(o + 4).ok_or(t.clone())? })
            })
            .collect::<Result<Vec<_>, PeError>>()?;
        if section_alignment == 0 || !section_alignment.is_power_of_two() {
            return Err(PeError::Unsupported(format!("SectionAlignment {section_alignment}")));
        }
        let sec_off = opt + opt_size;
        let mut sections = Vec::with_capacity(nsections);
        for i in 0..nsections {
            let o = sec_off + i * 40;
            let ts = PeError::Truncated("Sektionstabelle");
            let raw_name = data.get(o..o + 8).ok_or(ts.clone())?;
            let name_end = raw_name.iter().position(|&c| c == 0).unwrap_or(8);
            sections.push(Section {
                name: String::from_utf8_lossy(&raw_name[..name_end]).into_owned(),
                virtual_size: b.u32(o + 8).ok_or(ts.clone())?,
                virtual_address: b.u32(o + 12).ok_or(ts.clone())?,
                raw_size: b.u32(o + 16).ok_or(ts.clone())?,
                raw_offset: b.u32(o + 20).ok_or(ts.clone())?,
                characteristics: b.u32(o + 36).ok_or(ts)?,
            });
        }
        Ok(PeFile {
            data,
            machine,
            characteristics,
            image_base,
            entry_rva,
            section_alignment,
            file_alignment,
            size_of_image,
            size_of_headers,
            subsystem,
            dll_characteristics,
            is32,
            stack_reserve,
            stack_commit,
            dirs,
            sections,
        })
    }

    pub fn is_dll(&self) -> bool {
        self.characteristics & IMAGE_FILE_DLL != 0
    }

    pub fn dir(&self, idx: usize) -> DataDirectory {
        self.dirs.get(idx).copied().unwrap_or_default()
    }

    /// Wandelt eine RVA in einen Datei-Offset um.
    pub fn rva_to_offset(&self, rva: u32) -> Option<usize> {
        if rva < self.size_of_headers {
            return Some(rva as usize);
        }
        for s in &self.sections {
            let start = s.virtual_address;
            let len = s.mem_size().max(s.raw_size);
            if rva >= start && rva < start.checked_add(len)? {
                let delta = rva - start;
                if delta >= s.raw_size {
                    return None; // liegt im nicht initialisierten Teil
                }
                return Some(s.raw_offset as usize + delta as usize);
            }
        }
        None
    }

    fn at(&self, rva: u32) -> Result<usize, PeError> {
        self.rva_to_offset(rva).ok_or(PeError::BadRva(rva))
    }

    /// Importtabelle (normale, nicht verzögert geladene Importe).
    pub fn imports(&self) -> Result<Vec<ImportDll>, PeError> {
        let dir = self.dir(DIR_IMPORT);
        if dir.rva == 0 {
            return Ok(Vec::new());
        }
        let b = Bytes(self.data);
        let mut out = Vec::new();
        let mut desc = self.at(dir.rva)?;
        loop {
            let tr = PeError::Truncated("Import-Deskriptor");
            let ilt = b.u32(desc).ok_or(tr.clone())?;
            let name_rva = b.u32(desc + 12).ok_or(tr.clone())?;
            let iat = b.u32(desc + 16).ok_or(tr)?;
            if ilt == 0 && name_rva == 0 && iat == 0 {
                break;
            }
            let dll = b.cstr(self.at(name_rva)?).ok_or(PeError::BadRva(name_rva))?.to_string();
            // Manche Linker lassen die ILT weg; dann steht die Information in der IAT.
            let lookup = if ilt != 0 { ilt } else { iat };
            let mut entries = Vec::new();
            let mut i = 0u32;
            loop {
                let step = if self.is32 { 4 } else { 8 };
                let thunk = if self.is32 {
                    // 32 Bit: Ordinal-Flag ist Bit 31; auf Bit 63 abbilden
                    let t = b.u32(self.at(lookup + i * 4)?).ok_or(PeError::Truncated("Thunk"))? as u64;
                    (t & 0x7FFF_FFFF) | ((t & 0x8000_0000) << 32)
                } else {
                    b.u64(self.at(lookup + i * 8)?).ok_or(PeError::Truncated("Thunk"))?
                };
                if thunk == 0 {
                    break;
                }
                let name = if thunk & (1 << 63) != 0 {
                    ImportName::Ordinal(thunk as u16)
                } else {
                    let hn = self.at(thunk as u32)?;
                    ImportName::Name {
                        hint: b.u16(hn).ok_or(PeError::Truncated("Hint"))?,
                        name: b.cstr(hn + 2).ok_or(PeError::BadRva(thunk as u32))?.to_string(),
                    }
                };
                entries.push(ImportEntry { name, iat_rva: iat + i * step });
                i += 1;
            }
            out.push(ImportDll { dll, entries });
            desc += 20;
        }
        Ok(out)
    }

    /// Basis-Relokationen.
    pub fn relocations(&self) -> Result<Vec<Relocation>, PeError> {
        let dir = self.dir(DIR_BASERELOC);
        if dir.rva == 0 || dir.size == 0 {
            return Ok(Vec::new());
        }
        let b = Bytes(self.data);
        let start = self.at(dir.rva)?;
        let end = start + dir.size as usize;
        let mut off = start;
        let mut out = Vec::new();
        while off + 8 <= end {
            let page = b.u32(off).ok_or(PeError::Truncated("Reloc-Block"))?;
            let size = b.u32(off + 4).ok_or(PeError::Truncated("Reloc-Block"))? as usize;
            if size < 8 {
                break;
            }
            for e in (off + 8..off + size).step_by(2) {
                let v = b.u16(e).ok_or(PeError::Truncated("Reloc-Eintrag"))?;
                out.push(Relocation { rva: page + (v & 0xfff) as u32, kind: (v >> 12) as u8 });
            }
            off += size;
        }
        Ok(out)
    }

    pub fn tls(&self) -> Result<Option<TlsDirectory>, PeError> {
        let dir = self.dir(DIR_TLS);
        if dir.rva == 0 {
            return Ok(None);
        }
        let b = Bytes(self.data);
        let o = self.at(dir.rva)?;
        let t = PeError::Truncated("TLS-Verzeichnis");
        if self.is32 {
            return Ok(Some(TlsDirectory {
                raw_data_start: b.u32(o).ok_or(t.clone())? as u64,
                raw_data_end: b.u32(o + 4).ok_or(t.clone())? as u64,
                address_of_index: b.u32(o + 8).ok_or(t.clone())? as u64,
                address_of_callbacks: b.u32(o + 12).ok_or(t.clone())? as u64,
                size_of_zero_fill: b.u32(o + 16).ok_or(t)?,
            }));
        }
        Ok(Some(TlsDirectory {
            raw_data_start: b.u64(o).ok_or(t.clone())?,
            raw_data_end: b.u64(o + 8).ok_or(t.clone())?,
            address_of_index: b.u64(o + 16).ok_or(t.clone())?,
            address_of_callbacks: b.u64(o + 24).ok_or(t.clone())?,
            size_of_zero_fill: b.u32(o + 32).ok_or(t)?,
        }))
    }

    /// Exporttabelle (für DLLs).
    pub fn exports(&self) -> Result<Vec<Export>, PeError> {
        let dir = self.dir(DIR_EXPORT);
        if dir.rva == 0 {
            return Ok(Vec::new());
        }
        let b = Bytes(self.data);
        let o = self.at(dir.rva)?;
        let t = PeError::Truncated("Export-Verzeichnis");
        let base = b.u32(o + 16).ok_or(t.clone())?;
        let nfuncs = b.u32(o + 20).ok_or(t.clone())?;
        let nnames = b.u32(o + 24).ok_or(t.clone())?;
        let funcs = b.u32(o + 28).ok_or(t.clone())?;
        let names = b.u32(o + 32).ok_or(t.clone())?;
        let ords = b.u32(o + 36).ok_or(t)?;
        let mut out: Vec<Export> = Vec::with_capacity(nfuncs as usize);
        for i in 0..nfuncs {
            let rva = b.u32(self.at(funcs + i * 4)?).ok_or(PeError::Truncated("Exportadresse"))?;
            if rva == 0 {
                continue;
            }
            let target = if rva >= dir.rva && rva < dir.rva + dir.size {
                ExportTarget::Forwarder(b.cstr(self.at(rva)?).unwrap_or_default().to_string())
            } else {
                ExportTarget::Rva(rva)
            };
            out.push(Export { name: None, ordinal: (base + i) as u16, target });
        }
        for i in 0..nnames {
            let name_rva = b.u32(self.at(names + i * 4)?).ok_or(PeError::Truncated("Exportname"))?;
            let idx = b.u16(self.at(ords + i * 2)?).ok_or(PeError::Truncated("Exportordinal"))?;
            let name = b.cstr(self.at(name_rva)?).ok_or(PeError::BadRva(name_rva))?.to_string();
            let ord = (base + idx as u32) as u16;
            if let Some(e) = out.iter_mut().find(|e| e.ordinal == ord) {
                e.name = Some(name);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_pe() {
        assert_eq!(PeFile::parse(b"hello").unwrap_err(), PeError::BadMagic("MZ-Signatur fehlt"));
        let mut mz = vec![0u8; 0x100];
        mz[0] = b'M';
        mz[1] = b'Z';
        mz[0x3c] = 0x80;
        assert_eq!(PeFile::parse(&mz).unwrap_err(), PeError::BadMagic("PE-Signatur fehlt"));
    }

    #[test]
    fn truncated_files_do_not_panic() {
        let mut v = vec![0u8; 0x200];
        v[0] = b'M';
        v[1] = b'Z';
        v[0x3c] = 0x40;
        v[0x40..0x44].copy_from_slice(b"PE\0\0");
        for len in 0..v.len() {
            let _ = PeFile::parse(&v[..len]);
        }
    }

    #[test]
    fn bytes_reader_is_bounds_checked() {
        let b = Bytes(&[1, 2, 3]);
        assert_eq!(b.u16(1), Some(0x0302));
        assert_eq!(b.u32(0), None);
        assert_eq!(b.u64(usize::MAX), None);
        assert_eq!(b.cstr(0), None);
    }
}
