//! Signaturen in MSIX- und AppX-Paketen (D-120).
//!
//! Ein Paket ist ein ZIP. `AppxSignature.p7x` ist sein letzter Eintrag: die Kennung „PKCX“, dahinter
//! PKCS #7. Unterschrieben ist eine Liste „APPX“ aus Kennung und Prüfsumme:
//! AXPC (alle Einträge vor der Signatur, so wie sie in der Datei stehen), AXCD (das Verzeichnis, wie es
//! ohne die Signatur aussähe), AXCT ([Content_Types].xml), AXBM (AppxBlockMap.xml) und, falls vorhanden,
//! AXCI (AppxMetadata/CodeIntegrity.cat); die letzten drei jeweils entpackt.
//!
//! Quellen: Microsoft-Dokumentation „App package architecture“ und „Package signing“; APPNOTE.TXT von PKWARE. Die
//! Bildung der einzelnen Prüfsummen ist an signierten Paketen nachgerechnet.

use crate::zip::{Entry, Zip};

const SIGNATURE: &str = "AppxSignature.p7x";

pub(super) struct Package<'a> {
    file: &'a [u8],
    zip: Zip<'a>,
}
impl<'a> Package<'a> {
    pub fn parse(file: &'a [u8]) -> Option<Package<'a>> {
        let zip = Zip::open(file).ok()?;
        zip.entries.iter().any(|e| e.name == "AppxBlockMap.xml").then_some(Package { file, zip })
    }
    fn entry(&self, name: &str) -> Option<&Entry> {
        self.zip.entries.iter().find(|e| e.name == name)
    }
    pub fn signature(&self) -> Option<Vec<u8>> {
        let d = self.zip.unpack(self.entry(SIGNATURE)?).ok()?;
        Some(d.strip_prefix(b"PKCX")?.to_vec())
    }
    pub fn digest(&self, hash: impl Fn(&[&[u8]]) -> Vec<u8>) -> Option<Vec<u8>> {
        let sig = self.zip.entries.last().filter(|e| e.name == SIGNATURE)?;
        // Nach der Signatur darf nur noch das Verzeichnis kommen
        if self.zip.entries.iter().any(|e| e.offset > sig.offset) || self.zip.directory.0 < sig.offset {
            return None;
        }
        let mut out = b"APPX".to_vec();
        let mut add = |id: &[u8], sum: Vec<u8>| {
            out.extend(id);
            out.extend(sum);
        };
        add(b"AXPC", hash(&[self.file.get(..sig.offset)?]));
        add(b"AXCD", hash(&[self.file.get(self.zip.directory.0..sig.row)?, &self.ending(sig)?]));
        for (id, name, needed) in [
            (b"AXCT", "[Content_Types].xml", true),
            (b"AXBM", "AppxBlockMap.xml", true),
            (b"AXCI", "AppxMetadata/CodeIntegrity.cat", false),
        ] {
            match self.entry(name) {
                Some(e) => add(id, hash(&[&self.zip.unpack(e).ok()?])),
                None if needed => return None,
                None => {}
            }
        }
        Some(out)
    }
    /// Ende des Verzeichnisses vor dem Signieren: ein Eintrag weniger, und es begann dort, wo jetzt die
    /// Signatur liegt
    fn ending(&self, sig: &Entry) -> Option<Vec<u8>> {
        let mut e = self.file.get(self.zip.directory.1..)?.to_vec();
        let (count, size, start) = (self.zip.entries.len() - 1, sig.row - self.zip.directory.0, sig.offset);
        let mut put = |at: usize, v: &[u8]| Some(e.get_mut(at..at + v.len())?.copy_from_slice(v));
        if self.file[self.zip.directory.1..].starts_with(b"PK\x06\x06") {
            // ZIP64: großes Ende (56 Byte), Wegweiser dorthin (20 Byte), kleines Ende mit lauter 0xFF
            for (at, v) in [(24, count), (32, count), (40, size), (48, start), (56 + 8, start + size)] {
                put(at, &(v as u64).to_le_bytes())?;
            }
        } else {
            for (at, v) in [(8, count), (10, count)] {
                put(at, &u16::try_from(v).ok()?.to_le_bytes())?;
            }
            for (at, v) in [(12, size), (16, start)] {
                put(at, &u32::try_from(v).ok()?.to_le_bytes())?;
            }
        }
        Some(e)
    }
}
