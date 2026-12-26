//! Cabinet-Dateien (.cab) lesen, nach [MS-CAB] „Cabinet File Format“ und [MS-MCI] (MSZIP).
//!
//! Gelesen wird der Reihe nach: ein Ordner im Cabinet ist ein einziger gepackter Datenstrom, und
//! ein MSI-Paket legt gern tausende Dateien in denselben Ordner. Jede Datei einzeln zu suchen hieße,
//! den Strom jedes Mal von vorn auszupacken. LZX übernimmt die Bibliothek `lzxd`, MSZIP
//! `miniz_oxide`; Quantum gibt es nicht (klare Fehlermeldung).

use std::io::{self, Read, Write};

fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("Cabinet: {what}"))
}

/// Verweis in CFFILE.iFolder: Datei beginnt im vorigen bzw. geht im nächsten Cabinet weiter
const FROM_PREV: u16 = 0xFFFD;
const TO_NEXT: u16 = 0xFFFE;
const PREV_AND_NEXT: u16 = 0xFFFF;

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub size: u32,
    /// Lage im ausgepackten Ordner
    offset: u32,
    folder: usize,
    /// Änderungszeit als Unix-Zeit (die DOS-Zeit im Cabinet hat keine Zeitzone; UTC angenommen)
    pub mtime: i64,
    /// Datum und Uhrzeit, wie sie im Cabinet stehen
    pub dos: (u16, u16),
    pub attributes: u16,
}

struct Folder {
    data: usize,
    blocks: u16,
    method: u16,
}

pub struct Cabinet {
    bytes: Vec<u8>,
    folders: Vec<Folder>,
    pub files: Vec<Entry>,
    block_reserve: usize,
}

fn u16_at(b: &[u8], at: usize) -> io::Result<u16> {
    b.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).ok_or_else(|| bad("zu kurz"))
}
fn u32_at(b: &[u8], at: usize) -> io::Result<u32> {
    b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).ok_or_else(|| bad("zu kurz"))
}
fn cstr_at(b: &[u8], at: &mut usize) -> io::Result<Vec<u8>> {
    let rest = b.get(*at..).ok_or_else(|| bad("zu kurz"))?;
    let n = rest.iter().position(|c| *c == 0).ok_or_else(|| bad(nocta_i18n::pick("Name ohne Ende", "name without an end")))?;
    *at += n + 1;
    Ok(rest[..n].to_vec())
}

/// Tage seit 1970-01-01 (gregorianisch)
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}
fn dos_time(date: u16, time: u16) -> i64 {
    let (date, time) = (date as i64, time as i64);
    let d = days(1980 + (date >> 9), ((date >> 5) & 15).clamp(1, 12), (date & 31).max(1));
    d * 86_400 + (time >> 11) * 3600 + ((time >> 5) & 63) * 60 + (time & 31) * 2
}

impl Cabinet {
    pub fn open(bytes: Vec<u8>) -> io::Result<Cabinet> {
        if bytes.get(..4) != Some(b"MSCF") {
            return Err(bad(nocta_i18n::pick("Kennung MSCF fehlt", "MSCF signature is missing")));
        }
        let files_at = u32_at(&bytes, 16)? as usize;
        let n_folders = u16_at(&bytes, 26)?;
        let n_files = u16_at(&bytes, 28)?;
        let flags = u16_at(&bytes, 30)?;
        let mut at = 36;
        let (mut folder_reserve, mut block_reserve) = (0, 0);
        if flags & 4 != 0 {
            let header = u16_at(&bytes, at)? as usize;
            folder_reserve = *bytes.get(at + 2).ok_or_else(|| bad("zu kurz"))? as usize;
            block_reserve = *bytes.get(at + 3).ok_or_else(|| bad("zu kurz"))? as usize;
            at += 4 + header;
        }
        // Namen des vorigen und nächsten Cabinets samt Datenträger
        for bit in [1, 2] {
            if flags & bit != 0 {
                cstr_at(&bytes, &mut at)?;
                cstr_at(&bytes, &mut at)?;
            }
        }
        let mut folders = Vec::new();
        for _ in 0..n_folders {
            folders.push(Folder { data: u32_at(&bytes, at)? as usize, blocks: u16_at(&bytes, at + 4)?, method: u16_at(&bytes, at + 6)? });
            at += 8 + folder_reserve;
        }
        let mut files = Vec::new();
        at = files_at;
        for _ in 0..n_files {
            let size = u32_at(&bytes, at)?;
            let offset = u32_at(&bytes, at + 4)?;
            let folder = u16_at(&bytes, at + 8)?;
            let dos = (u16_at(&bytes, at + 10)?, u16_at(&bytes, at + 12)?);
            let mtime = dos_time(dos.0, dos.1);
            let attributes = u16_at(&bytes, at + 14)?;
            at += 16;
            // Namen mit gesetztem Merkmal 0x80 sind UTF-8, sonst ANSI; in MSI-Paketen sind es
            // Schlüssel der Tabelle File, also reines ASCII
            let name = String::from_utf8_lossy(&cstr_at(&bytes, &mut at)?).into_owned();
            if matches!(folder, FROM_PREV | TO_NEXT | PREV_AND_NEXT) {
                return Err(bad(&nocta_i18n::tf!(
                    "„{name}“ ist über mehrere Cabinets verteilt, das wird nicht unterstützt",
                    "“{name}” is spread over several cabinets, which is not supported"
                )));
            }
            if folder as usize >= folders.len() {
                return Err(bad(nocta_i18n::pick("Datei in unbekanntem Ordner", "file in an unknown folder")));
            }
            files.push(Entry { name, size, offset, folder: folder as usize, mtime, dos, attributes });
        }
        Ok(Cabinet { bytes, folders, files, block_reserve })
    }

    /// Alle Dateien auspacken, für die `sink` ein Ziel liefert.
    pub fn extract<W: Write>(&self, mut sink: impl FnMut(&Entry) -> io::Result<Option<W>>) -> io::Result<()> {
        for (i, folder) in self.folders.iter().enumerate() {
            let mut files: Vec<&Entry> = self.files.iter().filter(|f| f.folder == i).collect();
            files.sort_by_key(|f| (f.offset, f.size));
            let mut r = self.reader(folder)?;
            // Gleiche Dateien speichert WiX nur einmal: mehrere Einträge zeigen auf dieselbe Stelle
            for same in files.chunk_by(|a, b| (a.offset, a.size) == (b.offset, b.size)) {
                let mut targets = Vec::new();
                for f in same {
                    targets.extend(sink(f)?);
                }
                let (Some(f), false) = (same.first(), targets.is_empty()) else { continue };
                r.skip_to(f.offset as u64)?;
                let n = io::copy(&mut (&mut r).take(f.size as u64), &mut All(&mut targets))?;
                if n != f.size as u64 {
                    return Err(bad(&nocta_i18n::tf!("„{}“ endet zu früh", "“{}” ends too early", f.name)));
                }
                for mut w in targets {
                    w.flush()?;
                }
            }
        }
        Ok(())
    }

    fn reader(&self, f: &Folder) -> io::Result<FolderReader<'_>> {
        let codec = match f.method & 0xF {
            0 => Codec::Stored,
            1 => Codec::MsZip,
            3 => {
                use lzxd::WindowSize::*;
                let w = match f.method >> 8 & 0x1F {
                    15 => KB32,
                    16 => KB64,
                    17 => KB128,
                    18 => KB256,
                    19 => KB512,
                    20 => MB1,
                    21 => MB2,
                    n => return Err(bad(&format!("LZX-Fenster 2^{n}"))),
                };
                Codec::Lzx(Box::new(lzxd::Lzxd::new(w)))
            }
            2 => return Err(bad(nocta_i18n::pick("Quantum-Verfahren wird nicht unterstützt", "the Quantum method is not supported"))),
            n => return Err(bad(&nocta_i18n::tf!("unbekanntes Verfahren {n}", "unknown method {n}"))),
        };
        Ok(FolderReader {
            bytes: &self.bytes,
            at: f.data,
            left: f.blocks,
            reserve: self.block_reserve,
            codec,
            out: Vec::new(),
            from: 0,
            pos: 0,
        })
    }
}

/// Schreibt dasselbe in mehrere Ziele
struct All<'a, W>(&'a mut [W]);
impl<W: Write> Write for All<'_, W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        for w in self.0.iter_mut() {
            w.write_all(b)?;
        }
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.iter_mut().try_for_each(|w| w.flush())
    }
}

enum Codec {
    Stored,
    MsZip,
    Lzx(Box<lzxd::Lzxd>),
}

/// Ausgepackter Datenstrom eines Ordners
struct FolderReader<'a> {
    bytes: &'a [u8],
    at: usize,
    left: u16,
    reserve: usize,
    codec: Codec,
    /// Aktueller Block; bei MSZIP steht davor der vorige als Wörterbuch
    out: Vec<u8>,
    from: usize,
    /// Lage im Datenstrom
    pos: u64,
}

impl FolderReader<'_> {
    fn skip_to(&mut self, offset: u64) -> io::Result<()> {
        let n = offset.checked_sub(self.pos).ok_or_else(|| bad(nocta_i18n::pick("Dateien überlappen sich", "files overlap")))?;
        if io::copy(&mut self.take(n), &mut io::sink())? != n {
            return Err(bad(nocta_i18n::pick("Ordner endet zu früh", "folder ends too early")));
        }
        Ok(())
    }

    fn next_block(&mut self) -> io::Result<bool> {
        if self.left == 0 {
            return Ok(false);
        }
        self.left -= 1;
        let packed = u16_at(self.bytes, self.at + 4)? as usize;
        let size = u16_at(self.bytes, self.at + 6)? as usize;
        let start = self.at + 8 + self.reserve;
        let data =
            self.bytes.get(start..start + packed).ok_or_else(|| bad(nocta_i18n::pick("Datenblock zu kurz", "data block too short")))?;
        self.at = start + packed;
        match &mut self.codec {
            Codec::Stored => {
                self.out = data.to_vec();
                self.from = 0;
            }
            Codec::MsZip => {
                use miniz_oxide::inflate::core::{decompress, inflate_flags, DecompressorOxide};
                let deflated =
                    data.strip_prefix(b"CK").ok_or_else(|| bad(nocta_i18n::pick("MSZIP-Kennung fehlt", "MSZIP signature is missing")))?;
                // Ein Block darf auf die letzten 32 KiB des vorigen zurückgreifen
                let keep = self.out.len().min(0x8000);
                self.out.drain(..self.out.len() - keep);
                self.out.resize(keep + size, 0);
                let mut d = DecompressorOxide::new();
                let flags = inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF;
                let (status, _, n) = decompress(&mut d, deflated, &mut self.out, keep, flags);
                if status as i32 != 0 || n != size {
                    return Err(bad(nocta_i18n::pick("MSZIP-Block beschädigt", "MSZIP block is damaged")));
                }
                self.from = keep;
            }
            Codec::Lzx(l) => {
                let b = l
                    .decompress_next(data, size)
                    .map_err(|e| bad(&nocta_i18n::tf!("LZX-Block beschädigt ({e})", "LZX block is damaged ({e})")))?;
                self.out = b.to_vec();
                self.from = 0;
            }
        }
        Ok(true)
    }
}

impl Read for FolderReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.from == self.out.len() {
            if !self.next_block()? {
                return Ok(0);
            }
        }
        let n = buf.len().min(self.out.len() - self.from);
        buf[..n].copy_from_slice(&self.out[self.from..self.from + n]);
        self.from += n;
        self.pos += n as u64;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cabinet mit einem ungepackten Ordner aus zwei Datenblöcken
    fn stored(files: &[(&str, &[u8])]) -> Vec<u8> {
        let data: Vec<u8> = files.iter().flat_map(|f| f.1.to_vec()).collect();
        let mut list = Vec::new();
        let mut off = 0u32;
        for (n, d) in files {
            list.extend((d.len() as u32).to_le_bytes());
            list.extend(off.to_le_bytes());
            list.extend(0u16.to_le_bytes());
            list.extend(((40u16 << 9) | (2 << 5) | 3).to_le_bytes()); // 2020-02-03
            list.extend(((4u16 << 11) | (5 << 5) | 3).to_le_bytes()); // 04:05:06
            list.extend(0u16.to_le_bytes());
            list.extend(n.as_bytes());
            list.push(0);
            off += d.len() as u32;
        }
        let mut b = b"MSCF".to_vec();
        b.resize(36, 0);
        b[16..20].copy_from_slice(&44u32.to_le_bytes());
        b[26..28].copy_from_slice(&1u16.to_le_bytes());
        b[28..30].copy_from_slice(&(files.len() as u16).to_le_bytes());
        b.extend((44 + list.len() as u32).to_le_bytes());
        b.extend(2u16.to_le_bytes());
        b.extend(0u16.to_le_bytes());
        b.extend(list);
        for part in [&data[..3], &data[3..]] {
            b.extend(0u32.to_le_bytes());
            b.extend((part.len() as u16).to_le_bytes());
            b.extend((part.len() as u16).to_le_bytes());
            b.extend(part);
        }
        b
    }

    #[test]
    fn stored_files_across_blocks() {
        let cab = Cabinet::open(stored(&[("a", b"Hallo "), ("b", b"Welt"), ("c", b"!")])).unwrap();
        assert_eq!(cab.files[0].mtime, 1_580_702_706);
        let dir = std::env::temp_dir().join(format!("nocta-cab-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // „b“ wird übersprungen
        cab.extract(|e| if e.name == "b" { Ok(None) } else { std::fs::File::create(dir.join(&e.name)).map(Some) }).unwrap();
        assert_eq!(std::fs::read(dir.join("a")).unwrap(), b"Hallo ");
        assert_eq!(std::fs::read(dir.join("c")).unwrap(), b"!");
        assert!(!dir.join("b").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn identical_files_share_their_data() {
        let mut b = stored(&[("a", b"Hallo"), ("b", b""), ("c", b"Welt")]);
        // „b“ zeigt auf dieselben fünf Zeichen wie „a“
        b[44 + 18..44 + 22].copy_from_slice(&5u32.to_le_bytes());
        b[44 + 22..44 + 26].copy_from_slice(&0u32.to_le_bytes());
        let cab = Cabinet::open(b).unwrap();
        let dir = std::env::temp_dir().join(format!("nocta-cab2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        cab.extract(|e| std::fs::File::create(dir.join(&e.name)).map(Some)).unwrap();
        for (name, want) in [("a", "Hallo"), ("b", "Hallo"), ("c", "Welt")] {
            assert_eq!(std::fs::read_to_string(dir.join(name)).unwrap(), want);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn damaged_input_is_an_error() {
        assert!(Cabinet::open(b"MSCF".to_vec()).is_err());
        assert!(Cabinet::open(b"nix".to_vec()).is_err());
        let mut b = stored(&[("a", b"Hallo Welt")]);
        b.truncate(b.len() - 4);
        assert!(Cabinet::open(b).unwrap().extract(|_| Ok(Some(io::sink()))).is_err());
    }
}
