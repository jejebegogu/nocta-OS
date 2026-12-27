//! Was installiert ist und wie man es rückgängig macht.
//!
//! Je Produkt liegt unter `C:\Windows\Installer\{Produktcode}\` eine Kopie des Pakets und
//! `nocta.json` mit allem, was die Installation angelegt hat. Die Deinstallation arbeitet diese
//! Liste ab. Gehört etwas auch zu einem anderen Produkt, bleibt es stehen.

use crate::win::{advapi32, paths};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Eintrag der Registry, den ein Produkt angelegt hat
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RegItem {
    pub machine: bool,
    pub key: String,
    pub name: String,
}

/// Änderung an einer Umgebungsvariablen
#[derive(Debug, Clone, PartialEq)]
pub struct EnvItem {
    pub machine: bool,
    pub name: String,
    /// Eingefügter Abschnitt; `None`: die ganze Variable gehört dem Produkt
    pub part: Option<String>,
}

/// Unter einem Namen veröffentlichte Komponente (Tabelle PublishComponent)
#[derive(Debug, Clone, PartialEq)]
pub struct Published {
    /// Kennung der Gruppe, nicht die der Komponente
    pub category: String,
    pub qualifier: String,
    /// Freier Text des Herstellers
    pub data: String,
    /// GUID der Komponente mit der Datei
    pub component: String,
}

#[derive(Debug, Clone, Default)]
pub struct Product {
    /// `{GUID}` in Großbuchstaben
    pub code: String,
    pub upgrade: String,
    pub package_code: String,
    pub name: String,
    pub version: String,
    pub language: String,
    pub publisher: String,
    /// Für alle Benutzer (HKLM, ProgramData) statt nur für diesen
    pub machine: bool,
    pub source: String,
    pub date: String,
    /// Feature → INSTALLSTATE
    pub features: BTreeMap<String, i32>,
    /// Komponenten-GUID → Schlüsselpfad
    pub components: BTreeMap<String, String>,
    pub published: Vec<Published>,
    /// Ordner aus der Tabelle Directory und öffentliche Eigenschaften für die Deinstallation
    pub props: BTreeMap<String, String>,
    pub files: Vec<String>,
    /// Neu angelegte Ordner in der Reihenfolge des Anlegens
    pub dirs: Vec<String>,
    pub registry: Vec<RegItem>,
    /// Neu angelegte Schlüssel in der Reihenfolge des Anlegens
    pub keys: Vec<(bool, String)>,
    pub env: Vec<EnvItem>,
}

pub const INSTALLER_DIR: &str = "C:\\Windows\\Installer";

fn map(v: &Value) -> BTreeMap<String, String> {
    let Some(o) = v.as_object() else { return BTreeMap::new() };
    o.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string())).collect()
}
fn list(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

impl Product {
    pub fn dir(code: &str) -> String {
        format!("{INSTALLER_DIR}\\{code}")
    }
    /// Kopie des Pakets
    pub fn package(&self) -> String {
        format!("{}\\paket.msi", Self::dir(&self.code))
    }

    pub fn to_json(&self) -> Value {
        let s = |v: &str| v.to_string();
        json!({
            "code": s(&self.code), "upgrade": s(&self.upgrade), "package_code": s(&self.package_code), "name": s(&self.name),
            "version": s(&self.version), "language": s(&self.language), "publisher": s(&self.publisher), "machine": self.machine,
            "source": s(&self.source), "date": s(&self.date), "features": self.features, "components": self.components,
            "props": self.props, "files": self.files, "dirs": self.dirs,
            "registry": self.registry.iter().map(|r| json!([r.machine, r.key, r.name])).collect::<Vec<_>>(),
            "keys": self.keys.iter().map(|k| json!([k.0, k.1])).collect::<Vec<_>>(),
            "published": self.published.iter().map(|p| json!([p.category, p.qualifier, p.data, p.component])).collect::<Vec<_>>(),
            "env": self.env.iter().map(|e| json!([e.machine, e.name, e.part])).collect::<Vec<_>>(),
        })
    }

    pub fn from_json(v: &Value) -> Option<Product> {
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let rows = |k: &str| v[k].as_array().cloned().unwrap_or_default();
        let text = |v: &Value| v.as_str().unwrap_or("").to_string();
        Some(Product {
            code: v["code"].as_str()?.to_string(),
            upgrade: s("upgrade"),
            package_code: s("package_code"),
            name: s("name"),
            version: s("version"),
            language: s("language"),
            publisher: s("publisher"),
            machine: v["machine"].as_bool()?,
            source: s("source"),
            date: s("date"),
            features: v["features"].as_object()?.iter().map(|(k, v)| (k.clone(), v.as_i64().unwrap_or(2) as i32)).collect(),
            components: map(&v["components"]),
            published: rows("published")
                .iter()
                .map(|r| Published { category: text(&r[0]), qualifier: text(&r[1]), data: text(&r[2]), component: text(&r[3]) })
                .collect(),
            props: map(&v["props"]),
            files: list(&v["files"]),
            dirs: list(&v["dirs"]),
            registry: rows("registry")
                .iter()
                .map(|r| RegItem { machine: r[0].as_bool().unwrap_or(false), key: text(&r[1]), name: text(&r[2]) })
                .collect(),
            keys: rows("keys").iter().map(|r| (r[0].as_bool().unwrap_or(false), text(&r[1]))).collect(),
            env: rows("env")
                .iter()
                .map(|r| EnvItem { machine: r[0].as_bool().unwrap_or(false), name: text(&r[1]), part: r[2].as_str().map(String::from) })
                .collect(),
        })
    }

    pub fn load(code: &str) -> Option<Product> {
        // Der Code wird Teil eines Pfads: nur echte GUIDs
        let code = normal_code(code)?;
        let p = paths::to_unix_real(&format!("{}\\nocta.json", Self::dir(&code))).ok()?;
        Self::from_json(&serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()?)
    }

    pub fn all() -> Vec<Product> {
        let Some(rd) = paths::to_unix_real(INSTALLER_DIR).ok().and_then(|d| std::fs::read_dir(d).ok()) else { return vec![] };
        let mut codes: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        codes.sort();
        codes.iter().filter_map(|c| Self::load(c)).collect()
    }

    /// Schlüssel unter „Uninstall“ (Systemsteuerung, „Apps & Features“)
    pub fn uninstall_key(code: &str) -> String {
        format!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{code}")
    }

    /// Wert, den die Registrierung unter „Uninstall“ führt (MsiGetProductInfo)
    pub fn arp(&self, name: &str) -> Option<String> {
        advapi32::edit(|e| e.get_str(self.machine, &Self::uninstall_key(&self.code), name)).ok().flatten()
    }
}

/// Alles, was zu anderen Produkten als `except` gehört (Kleinschreibung)
pub fn held_by_others(except: &str) -> std::collections::HashSet<String> {
    Product::all().iter().filter(|p| p.code != except).flat_map(holdings).collect()
}
pub fn holdings(p: &Product) -> Vec<String> {
    let files = p.files.iter().map(|f| f.to_lowercase());
    files.chain(p.registry.iter().map(reg_id)).collect()
}
pub fn reg_id(r: &RegItem) -> String {
    format!("{}:{}\u{0}{}", r.machine, r.key, r.name).to_lowercase()
}

/// Pfad im Linux-Dateisystem, immer der echte und nie der im Paket des rufenden Programms (D-181);
/// `None` bei unbekanntem Laufwerk
pub fn unix(win: &str) -> Option<PathBuf> {
    paths::to_unix_real(win).ok()
}

/// Produktcode in einheitlicher Schreibweise, wenn es eine GUID in Klammern ist
pub fn normal_code(code: &str) -> Option<String> {
    let b = code.as_bytes();
    let ok = b.len() == 38
        && b.iter().enumerate().all(|(i, c)| match i {
            0 => *c == b'{',
            37 => *c == b'}',
            9 | 14 | 19 | 24 => *c == b'-',
            _ => c.is_ascii_hexdigit(),
        });
    ok.then(|| code.to_uppercase())
}

/// „Gepackte“ GUID, wie Windows Installer sie in Registry-Schlüsseln schreibt: die ersten drei
/// Gruppen rückwärts, danach je zwei Ziffern vertauscht
pub fn packed(code: &str) -> String {
    let hex: Vec<char> = code.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() != 32 {
        return String::new();
    }
    let mut out: Vec<char> = Vec::with_capacity(32);
    for r in [0..8, 8..12, 12..16] {
        out.extend(hex[r].iter().rev());
    }
    for pair in hex[16..].chunks(2) {
        out.extend(pair.iter().rev());
    }
    out.into_iter().collect::<String>().to_uppercase()
}

/// Versionsnummer „1.2.3“ als vergleichbare Zahl (nur die ersten drei Teile zählen)
pub fn version_number(v: &str) -> u32 {
    let mut p = v.split('.').map(|x| x.trim().parse::<u32>().unwrap_or(0));
    let (a, b, c) = (p.next().unwrap_or(0), p.next().unwrap_or(0), p.next().unwrap_or(0));
    (a.min(255) << 24) | (b.min(255) << 16) | c.min(65535)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_and_versions() {
        let c = "{d9660f32-2d0a-4abe-b73d-17be25f1542c}";
        assert_eq!(normal_code(c).unwrap(), "{D9660F32-2D0A-4ABE-B73D-17BE25F1542C}");
        assert_eq!(normal_code("..\\..\\x"), None);
        assert_eq!(packed(c), "23F0669DA0D2EBA47BD371EB521F45C2");
        assert!(version_number("1.10.0") > version_number("1.9.9"));
        assert_eq!(version_number("1.2.3.4"), version_number("1.2.3"));
    }

    #[test]
    fn product_survives_json() {
        let p = Product {
            code: "{A}".into(),
            machine: true,
            features: [("Main".to_string(), 3)].into(),
            registry: vec![RegItem { machine: false, key: "K".into(), name: "".into() }],
            keys: vec![(true, "Software\\X".into())],
            env: vec![EnvItem { machine: true, name: "Path".into(), part: Some("C:\\P".into()) }],
            ..Default::default()
        };
        let q = Product::from_json(&p.to_json()).unwrap();
        assert_eq!((q.machine, q.features["Main"], q.registry, q.keys, q.env), (true, 3, p.registry, p.keys, p.env));
    }
}
