//! ZIP-Archive aus dem Speicher lesen (für Installationspakete).
//!
//! Quelle: APPNOTE.TXT von PKWARE. Gespeicherte und mit Deflate gepackte Einträge, auch ZIP64;
//! verschlüsselte Archive und andere Verfahren melden einen Fehler.

pub struct Entry {
    pub name: String,
    method: u16,
    packed: usize,
    pub size: usize,
    crc: u32,
    /// Lage des Eintrags in der Datei
    pub offset: usize,
    /// Lage seiner Zeile im Verzeichnis
    pub row: usize,
}

pub struct Zip<'a> {
    data: &'a [u8],
    pub entries: Vec<Entry>,
    /// Verzeichnis: Anfang und Ende seiner Zeilen
    pub directory: (usize, usize),
}

fn u16_at(d: &[u8], o: usize) -> Option<usize> {
    Some(u16::from_le_bytes(d.get(o..o.checked_add(2)?)?.try_into().ok()?) as usize)
}
fn u64_at(d: &[u8], o: usize) -> Option<usize> {
    usize::try_from(u64::from_le_bytes(d.get(o..o.checked_add(8)?)?.try_into().ok()?)).ok()
}
fn u32_at(d: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(o..o.checked_add(4)?)?.try_into().ok()?))
}

impl<'a> Zip<'a> {
    pub fn open(data: &'a [u8]) -> Result<Zip<'a>, String> {
        Self::read(data).ok_or_else(|| nocta_i18n::pick("beschädigtes ZIP-Archiv", "damaged ZIP archive").to_string())
    }
    fn read(data: &'a [u8]) -> Option<Zip<'a>> {
        // Ende des Verzeichnisses: höchstens 64 KiB Kommentar dahinter
        let from = data.len().checked_sub(22)?;
        let end = (from.saturating_sub(0xFFFF)..=from).rev().find(|&o| data[o..].starts_with(b"PK\x05\x06"))?;
        let mut count = u16_at(data, end + 10)?;
        let mut at = u32_at(data, end + 16)? as usize;
        // ZIP64: Vor dem Ende steht, wo die großen Zahlen liegen
        if let Some(l) = end.checked_sub(20).filter(|&l| data[l..].starts_with(b"PK\x06\x07")) {
            let big = u64_at(data, l + 8)?;
            if !data.get(big..)?.starts_with(b"PK\x06\x06") {
                return None;
            }
            (count, at) = (u64_at(data, big + 32)?, u64_at(data, big + 48)?);
        }
        // Jede Zeile belegt mindestens 46 Byte
        if count > data.len() / 46 {
            return None;
        }
        let start = at;
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            if !data.get(at..)?.starts_with(b"PK\x01\x02") {
                return None;
            }
            let flags = u16_at(data, at + 8)?;
            let (name, extra, comment) = (u16_at(data, at + 28)?, u16_at(data, at + 30)?, u16_at(data, at + 32)?);
            // Felder, die in 32 Bit nicht passen, stehen in dieser Reihenfolge im Zusatzfeld 1
            let mut large = zip64_field(data.get(at + 46 + name..at + 46 + name + extra)?);
            let mut wide = |o: usize| match u32_at(data, o)? {
                u32::MAX => {
                    let v = u64_at(large, 0)?;
                    large = &large[8..];
                    Some(v)
                }
                v => Some(v as usize),
            };
            let (size, packed, offset) = (wide(at + 24)?, wide(at + 20)?, wide(at + 42)?);
            entries.push(Entry {
                name: String::from_utf8_lossy(data.get(at + 46..at + 46 + name)?).into_owned(),
                // Verschlüsselt: ein Verfahren, das es nicht gibt
                method: if flags & 1 != 0 { u16::MAX } else { u16_at(data, at + 10)? as u16 },
                crc: u32_at(data, at + 16)?,
                packed,
                size,
                offset,
                row: at,
            });
            at += 46 + name + extra + comment;
        }
        Some(Zip { data, entries, directory: (start, at) })
    }

    /// Gespeicherte Bytes eines Eintrags
    fn raw(&self, e: &Entry) -> Option<&'a [u8]> {
        let head = self.data.get(e.offset..)?;
        if !head.starts_with(b"PK\x03\x04") {
            return None;
        }
        let start = 30 + u16_at(head, 26)? + u16_at(head, 28)?;
        head.get(start..start.checked_add(e.packed)?)
    }
    /// Ungepackter Eintrag als Ausschnitt der Datei (Pakete in Bündeln)
    pub fn stored(&self, e: &Entry) -> Option<&'a [u8]> {
        self.raw(e).filter(|_| e.method == 0)
    }

    pub fn unpack(&self, e: &Entry) -> Result<Vec<u8>, String> {
        let raw = self.raw(e).ok_or_else(|| nocta_i18n::tf!("{}: beschädigter Eintrag", "{}: damaged entry", e.name))?;
        let out = match e.method {
            0 => raw.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(raw, e.size).map_err(|x| format!("{}: {x}", e.name))?,
            _ => {
                return Err(nocta_i18n::tf!(
                    "{}: dieses Packverfahren kennt Nocta nicht",
                    "{}: Nocta does not know this compression method",
                    e.name
                ))
            }
        };
        if out.len() != e.size || crc32(&out) != e.crc {
            return Err(nocta_i18n::tf!("{}: Prüfsumme stimmt nicht", "{}: wrong checksum", e.name));
        }
        Ok(out)
    }
}

/// Inhalt des Zusatzfelds mit der Kennung 1, sonst leer
fn zip64_field(mut extra: &[u8]) -> &[u8] {
    while let (Some(id), Some(len)) = (u16_at(extra, 0), u16_at(extra, 2)) {
        let Some(body) = extra.get(4..4 + len) else { break };
        if id == 1 {
            return body;
        }
        extra = &extra[4 + len..];
    }
    &[]
}

/// CRC-32 (IEEE 802.3), acht Bytes je Schritt
fn crc32(d: &[u8]) -> u32 {
    static TABLES: std::sync::OnceLock<[[u32; 256]; 8]> = std::sync::OnceLock::new();
    let t = TABLES.get_or_init(|| {
        let mut t = [[0u32; 256]; 8];
        for i in 0..256 {
            t[0][i] = (0..8).fold(i as u32, |c, _| if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 });
        }
        for i in 0..256 {
            for k in 1..8 {
                t[k][i] = (t[k - 1][i] >> 8) ^ t[0][(t[k - 1][i] & 0xFF) as usize];
            }
        }
        t
    });
    let mut c = u32::MAX;
    let mut blocks = d.chunks_exact(8);
    for b in &mut blocks {
        let x = (c.to_le_bytes(), &b[4..]);
        c = (0..4).fold(0, |s, i| s ^ t[7 - i][(x.0[i] ^ b[i]) as usize] ^ t[3 - i][x.1[i] as usize]);
    }
    !blocks.remainder().iter().fold(c, |c, b| (c >> 8) ^ t[0][((c ^ *b as u32) & 0xFF) as usize])
}

/// Kleines Archiv für Tests: (Name, Inhalt, gepackt)
#[cfg(test)]
pub(crate) fn build(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
    let (mut out, mut dir) = (Vec::new(), Vec::new());
    for (name, data, deflate) in files {
        let body = if *deflate { miniz_oxide::deflate::compress_to_vec(data, 6) } else { data.to_vec() };
        let mut head = Vec::new();
        for v in [20u16, 0, if *deflate { 8 } else { 0 }, 0, 0] {
            head.extend(v.to_le_bytes());
        }
        for v in [crc32(data), body.len() as u32, data.len() as u32] {
            head.extend(v.to_le_bytes());
        }
        head.extend((name.len() as u16).to_le_bytes());
        head.extend(0u16.to_le_bytes());
        dir.extend(b"PK\x01\x02\x14\0");
        dir.extend(&head);
        dir.extend([0u8; 10]);
        dir.extend((out.len() as u32).to_le_bytes());
        dir.extend(name.as_bytes());
        out.extend(b"PK\x03\x04");
        out.extend(&head);
        out.extend(name.as_bytes());
        out.extend(body);
    }
    let at = out.len() as u32;
    out.extend(&dir);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((dir.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0u8; 2]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_stored_and_deflated_entries() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        let long = b"Nocta ".repeat(500);
        let z = build(&[("a/kurz.txt", b"hallo", false), ("lang", &long, true)]);
        let zip = Zip::open(&z).unwrap();
        let names: Vec<&str> = zip.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["a/kurz.txt", "lang"]);
        assert_eq!(zip.unpack(&zip.entries[0]).unwrap(), b"hallo");
        assert_eq!(zip.unpack(&zip.entries[1]).unwrap(), long);
        // Ein gekipptes Bit fällt auf
        let mut bad = z.clone();
        bad[42] ^= 1;
        let zip = Zip::open(&bad).unwrap();
        assert!(zip.unpack(&zip.entries[0]).is_err());
        assert!(Zip::open(&z[..z.len() - 30]).is_err());
    }
}
