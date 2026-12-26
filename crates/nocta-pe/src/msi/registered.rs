//! Produkte, die nicht Nocta installiert hat, sondern ein Programm selbst in der Registry anmeldet, wie Windows
//! Installer es ablegt. Office macht das: Es richtet seine Dateien selbst ein und schreibt Produkt, Features und
//! Komponenten dazu, damit seine Programme sie über `msi.dll` finden.
//!
//! Aufbau, abgelesen an den Einträgen selbst (GUIDs „gepackt“, siehe [`packed`]):
//! - `Software\Classes\Installer\Products\<Produkt>`: Name, Version, Sprache, Paket
//! - `Software\Classes\Installer\Features\<Produkt>`: Feature → übergeordnetes Feature; ein Zeichen 6 davor heißt,
//!   dass es nicht installiert ist
//! - `Software\Classes\Installer\Components\<Gruppe>`: Name → Verweise auf veröffentlichte Komponenten
//! - `…\Installer\UserData\S-1-5-18\Components\<Komponente>`: Produkt → Schlüsselpfad
//!
//! Ein Verweis ist das Produkt in 20 Zeichen, der Name des Features, `>` und die Komponente in 20 Zeichen (oder `<`
//! ohne Komponente), danach freier Text. Je fünf Zeichen sind 32 Bit der GUID zur Basis 85, die kleinste Stelle zuerst.

use super::state::{normal_code, packed, Product, Published};
use crate::win::advapi32::{self, Edit};

const CLASSES: &str = "Software\\Classes\\Installer";
const COMPONENTS: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Installer\\UserData\\S-1-5-18\\Components";
const LOCAL: i32 = 3; // INSTALLSTATE_LOCAL
const ABSENT: i32 = 2;

/// Die Ziffern: alle druckbaren ASCII-Zeichen außer `"`, `#`, `/`, `:`, `;`, `<`, `>`, `\` und `|`
fn digit(c: u8) -> Option<u32> {
    let printable = |c: u8| (b'!'..=b'~').contains(&c) && !b"\"#/:;<>\\|".contains(&c);
    printable(c).then(|| (b'!'..c).filter(|&c| printable(c)).count() as u32)
}
/// GUID aus ihrer kurzen Form mit 20 Zeichen
fn long_guid(s: &str) -> Option<String> {
    let mut b = [0u8; 16]; // wie eine GUID im Speicher
    if s.len() != 20 {
        return None;
    }
    for (part, out) in s.as_bytes().chunks(5).zip(b.chunks_mut(4)) {
        let mut v = 0u64;
        for &c in part.iter().rev() {
            v = v * 85 + digit(c)? as u64;
        }
        out.copy_from_slice(&u32::try_from(v).ok()?.to_le_bytes());
    }
    let (a, c) = (u32::from_le_bytes([b[0], b[1], b[2], b[3]]), |i: usize| u16::from_le_bytes([b[i], b[i + 1]]));
    let tail: String = b[10..].iter().map(|x| format!("{x:02X}")).collect();
    Some(format!("{{{a:08X}-{:04X}-{:04X}-{:02X}{:02X}-{tail}}}", c(4), c(6), b[8], b[9]))
}
/// `{GUID}` aus der gepackten Form
fn unpacked(p: &str) -> Option<String> {
    // Packen und Entpacken sind dieselbe Vertauschung
    let h = packed(p);
    (h.len() == 32 && p.len() == 32).then(|| format!("{{{}-{}-{}-{}-{}}}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]))
}

/// Verweis auf eine veröffentlichte Komponente: Produkt, Komponente, freier Text
fn reference(s: &str) -> Option<(String, String, String)> {
    let code = long_guid(s.get(..20)?)?;
    let rest = &s[20..];
    let end = rest.find(['>', '<'])?;
    let tail = &rest[end + 1..];
    if rest.as_bytes()[end] == b'<' {
        return Some((code, String::new(), tail.to_string()));
    }
    Some((code, long_guid(tail.get(..20)?)?, tail[20..].to_string()))
}

fn wide(d: &[u8]) -> String {
    let w: Vec<u16> = d.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&w)
}
fn text(d: &[u8]) -> String {
    wide(d).split('\0').next().unwrap_or("").to_string()
}

fn read(e: &Edit, code: &str) -> Option<Product> {
    let id = packed(code);
    let key = format!("{CLASSES}\\Products\\{id}");
    if !e.has_key(true, &key) {
        return None;
    }
    let number = |n: &str| e.get(true, &key, n).and_then(|(_, d)| Some(u32::from_le_bytes(d.get(..4)?.try_into().ok()?)));
    let version = number("Version").map(|v| format!("{}.{}.{}", v >> 24, v >> 16 & 0xFF, v & 0xFFFF));
    let mut p = Product {
        code: code.to_string(),
        machine: true,
        name: e.get_str(true, &key, "ProductName").unwrap_or_default(),
        package_code: e.get_str(true, &key, "PackageCode").and_then(|c| unpacked(&c)).unwrap_or_default(),
        version: version.unwrap_or_default(),
        language: number("Language").map(|l| l.to_string()).unwrap_or_default(),
        ..Default::default()
    };
    for (feature, _, parent) in e.values(true, &format!("{CLASSES}\\Features\\{id}")) {
        p.features.insert(feature, if text(&parent).starts_with('\u{6}') { ABSENT } else { LOCAL });
    }
    for component in e.subkeys(true, COMPONENTS) {
        if let (Some(guid), Some(path)) = (unpacked(&component), e.get_str(true, &format!("{COMPONENTS}\\{component}"), &id)) {
            p.components.insert(guid, path);
        }
    }
    for group in e.subkeys(true, &format!("{CLASSES}\\Components")) {
        let Some(category) = unpacked(&group) else { continue };
        for (qualifier, _, d) in e.values(true, &format!("{CLASSES}\\Components\\{group}")) {
            for (_, component, data) in wide(&d).split('\0').filter_map(reference).filter(|r| r.0 == code) {
                p.published.push(Published { category: category.clone(), qualifier: qualifier.clone(), data, component });
            }
        }
    }
    Some(p)
}

/// Ein Produkt, egal wer es installiert hat
pub fn load(code: &str) -> Option<Product> {
    let code = normal_code(code)?;
    Product::load(&code).or_else(|| advapi32::edit(|e| read(e, &code)).ok().flatten())
}
/// Alle Produkte: erst die von Nocta installierten, dann die nur angemeldeten
pub fn all() -> Vec<Product> {
    let mut list = Product::all();
    let more = advapi32::edit(|e| {
        let codes = e.subkeys(true, &format!("{CLASSES}\\Products")).into_iter().filter_map(|c| unpacked(&c));
        codes.filter(|c| list.iter().all(|p| p.code != *c)).filter_map(|c| read(e, &c)).collect::<Vec<_>>()
    });
    list.extend(more.unwrap_or_default());
    list
}
/// Übergeordnetes Feature laut Registry
pub fn parent(code: &str, feature: &str) -> Option<String> {
    let key = format!("{CLASSES}\\Features\\{}", packed(code));
    let up = advapi32::edit(|e| e.get(true, &key, feature)).ok().flatten()?.1;
    Some(text(&up).trim_start_matches('\u{6}').to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_and_packed_guids() {
        let office = "{9AC08E99-230B-47E8-9721-4577B7F124EA}";
        assert_eq!(long_guid("Vz`gY,3K,?HcCDN2wW9t").as_deref(), Some(office));
        assert_eq!(long_guid("PmAvQu]'p@Lp1cK=K,Wj").as_deref(), Some("{8265A5EF-46C7-4D46-812C-076F2A28F7CB}"));
        assert_eq!(long_guid("Vz`gY,3K,?HcCDN2wW9"), None);
        assert_eq!(long_guid("~~~~~~~~~~~~~~~~~~~~"), None); // mehr als 32 Bit
        assert_eq!(unpacked("99E80CA9B0328E74791254777B1F42AE").as_deref(), Some(office));
        assert_eq!(unpacked("99E8"), None);
    }
    #[test]
    fn references() {
        let r = reference("Vz`gY,3K,?HcCDN2wW9tOneNoteFiles>PmAvQu]'p@Lp1cK=K,WjText").unwrap();
        assert_eq!((r.1.as_str(), r.2.as_str()), ("{8265A5EF-46C7-4D46-812C-076F2A28F7CB}", "Text"));
        assert_eq!(reference("Vz`gY,3K,?HcCDN2wW9tOneNoteFiles<").unwrap().1, "");
        assert_eq!(reference("zu kurz>"), None);
    }
}
