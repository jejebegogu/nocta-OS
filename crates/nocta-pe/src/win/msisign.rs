//! Signaturen in Installationspaketen (.msi): Prüfsumme über den Inhalt des Pakets (D-078).
//!
//! Ein Paket ist eine Verbunddatei mit Speichern und Strömen. Die Signatur steht im Strom
//! `\x05DigitalSignature` und unterschreibt eine Prüfsumme über alle übrigen Ströme, nach Namen
//! sortiert, gefolgt von der Klassenkennung des Speichers. Gibt es dazu den Strom
//! `\x05MsiDigitalSignatureEx`, steht darin eine zweite Prüfsumme über Namen, Größen und Zeiten; sie
//! geht der ersten voran.
//!
//! Quellen: Microsoft [MS-CFB] (Verzeichniseinträge), „Digital Signatures and Windows Installer“.
//! Reihenfolge und Felder der Prüfsummen sind an signierten Paketen nachgerechnet.

use cfb::{CompoundFile, Entry};
use std::io::{Cursor, Read};
use std::path::Path;
use std::time::{Duration, SystemTime};

const SIGNATURE: &str = "/\u{5}DigitalSignature";
const SIGNATURE_EX: &str = "/\u{5}MsiDigitalSignatureEx";
/// Verschachtelte Speicher (Transformationen) gehen nur wenige Stufen tief
const MAX_DEPTH: usize = 32;

/// Dateikopf einer Verbunddatei
pub(super) fn is_compound(file: &[u8]) -> bool {
    file.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1])
}

pub(super) struct Package<'a>(CompoundFile<Cursor<&'a [u8]>>);
impl<'a> Package<'a> {
    pub fn parse(file: &'a [u8]) -> Option<Package<'a>> {
        CompoundFile::open(Cursor::new(file)).ok().map(Package)
    }
    fn stream(&mut self, path: &Path) -> Option<Vec<u8>> {
        let mut data = Vec::new();
        self.0.open_stream(path).ok()?.read_to_end(&mut data).ok()?;
        Some(data)
    }
    /// PKCS-#7-Daten der Signatur
    pub fn signature(&mut self) -> Option<Vec<u8>> {
        self.0.exists(SIGNATURE).then(|| self.stream(Path::new(SIGNATURE)))?
    }
    /// Prüfsumme des Pakets. `hash` rechnet über aneinandergehängte Teile.
    pub fn digest(&mut self, hash: impl Fn(&[&[u8]]) -> Vec<u8>) -> Option<Vec<u8>> {
        let mut content = Vec::new();
        if self.0.exists(SIGNATURE_EX) {
            let mut facts = Vec::new();
            self.facts(&self.0.root_entry(), 0, &mut facts)?;
            let sum = hash(&[&facts]);
            if self.stream(Path::new(SIGNATURE_EX))? != sum {
                return None;
            }
            content.push(sum);
        }
        self.content(&self.0.root_entry(), 0, &mut content)?;
        Some(hash(&content.iter().map(Vec::as_slice).collect::<Vec<_>>()))
    }

    /// Einträge eines Speichers ohne die Signaturen, sortiert nach den Bytes ihrer Namen
    fn children(&self, storage: &Entry) -> Option<Vec<Entry>> {
        let mut v: Vec<Entry> = self.0.read_storage(storage.path()).ok()?.collect();
        v.retain(|e| ![SIGNATURE, SIGNATURE_EX].iter().any(|s| e.path() == Path::new(s)));
        v.sort_by_key(|e| utf16(e.name()));
        Some(v)
    }
    fn content(&mut self, storage: &Entry, depth: usize, out: &mut Vec<Vec<u8>>) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        for e in self.children(storage)? {
            if e.is_stream() {
                out.push(self.stream(e.path())?);
            } else {
                self.content(&e, depth + 1, out)?;
            }
        }
        out.push(storage.clsid().to_bytes_le().to_vec());
        Some(())
    }
    fn facts(&self, e: &Entry, depth: usize, out: &mut Vec<u8>) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        if !e.is_root() {
            out.extend(utf16(e.name()));
        }
        if e.is_stream() {
            out.extend(u32::try_from(e.len()).ok()?.to_le_bytes());
        } else {
            out.extend(e.clsid().to_bytes_le());
        }
        out.extend(e.state_bits().to_le_bytes());
        if !e.is_root() {
            out.extend(filetime(e.created()).to_le_bytes());
            out.extend(filetime(e.modified()).to_le_bytes());
        }
        if !e.is_stream() {
            for c in self.children(e)? {
                self.facts(&c, depth + 1, out)?;
            }
        }
        Some(())
    }
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}
/// 100-ns-Schritte seit 1601
fn filetime(t: SystemTime) -> u64 {
    let start = SystemTime::UNIX_EPOCH - Duration::from_secs(11_644_473_600);
    t.duration_since(start).map_or(0, |d| (d.as_nanos() / 100) as u64)
}
