//! WinGet-Anbindung (D-008, D-032): Manifeste aus dem öffentlichen Repository
//! `microsoft/winget-pkgs` lesen und den passenden Windows-Installer über `nocta-run` (nocta-pe)
//! still ausführen. Kein WinGet-Client, kein Wine.
//!
//! Der Index ist ein flacher Git-Klon ohne Dateiinhalte (`--depth 1 --filter=blob:none`): Die
//! Dateiliste liefert Paketkennungen und Versionen, Manifeste werden bei Bedarf einzeln geholt.

pub mod installed;
pub mod verified;

use nocta_i18n::{tf, tr};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const REPO_URL: &str = "https://github.com/microsoft/winget-pkgs";
/// Eigener Verweis auf den zuletzt geholten Stand
const INDEX_REF: &str = "refs/nocta/index";

pub type Result<T> = std::result::Result<T, String>;

// ---- Index ----------------------------------------------------------------------------------------

/// Lokaler Index (Git-Klon ohne Inhalte)
pub struct Index {
    pub dir: PathBuf,
}

/// Paket im Index: Kennung, Verzeichnis unter `manifests/`, Versionen (aufsteigend)
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: String,
    pub path: String,
    pub versions: Vec<String>,
}

fn git(dir: Option<&Path>, args: &[&str]) -> Result<String> {
    let mut c = Command::new("git");
    if let Some(d) = dir {
        c.arg("-C").arg(d);
    }
    let out =
        c.args(args).env("GIT_LFS_SKIP_SMUDGE", "1").output().map_err(|e| tf!("git nicht ausführbar: {e}", "git could not be run: {e}"))?;
    if !out.status.success() {
        return Err(tf!("git {} fehlgeschlagen: {}", "git {} failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

impl Index {
    /// Standardort: `$XDG_CACHE_HOME/nocta-winget/winget-pkgs` (sonst `~/.cache/…`)
    pub fn default_dir() -> PathBuf {
        let base = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache"));
        base.join("nocta-winget").join("winget-pkgs")
    }

    pub fn exists(&self) -> bool {
        git(Some(&self.dir), &["rev-parse", "--verify", "-q", INDEX_REF]).is_ok()
    }

    /// Erstmals holen bzw. auf den neuesten Stand bringen
    pub fn update(&self, url: &str) -> Result<()> {
        if !self.dir.join(".git").exists() && !self.dir.join("HEAD").exists() {
            std::fs::create_dir_all(self.dir.parent().unwrap_or(Path::new("/"))).map_err(|e| e.to_string())?;
            let d = self.dir.to_string_lossy();
            git(None, &["clone", "-q", "--bare", "--depth", "1", "--filter=blob:none", url, &d])?;
            git(Some(&self.dir), &["update-ref", INDEX_REF, "HEAD"])?;
        } else {
            git(Some(&self.dir), &["fetch", "-q", "--depth", "1", "--filter=blob:none", "origin", "HEAD"])?;
            git(Some(&self.dir), &["update-ref", INDEX_REF, "FETCH_HEAD"])?;
        }
        Ok(())
    }

    /// Alle Pakete aus der Dateiliste
    pub fn entries(&self) -> Result<Vec<Entry>> {
        let list = git(Some(&self.dir), &["ls-tree", "-r", "--name-only", INDEX_REF, "manifests"])?;
        Ok(entries_from_paths(list.lines()))
    }

    pub fn find(&self, id: &str) -> Result<Entry> {
        self.entries()?.into_iter().find(|e| e.id.eq_ignore_ascii_case(id)).ok_or_else(|| {
            tf!(
                "Paket „{id}“ gibt es im WinGet-Index nicht (Suche: nocta-winget search …)",
                "Package “{id}” is not in the WinGet index (search: nocta-winget search …)"
            )
        })
    }

    /// Datei eines Manifests (holt den Inhalt bei Bedarf nach)
    pub fn read(&self, path: &str) -> Result<Option<String>> {
        let spec = format!("{INDEX_REF}:{path}");
        if git(Some(&self.dir), &["cat-file", "-e", &spec]).is_err() {
            return Ok(None);
        }
        git(Some(&self.dir), &["cat-file", "-p", &spec]).map(Some)
    }

    /// Manifest einer Version (None = neueste) zusammensetzen
    pub fn manifest(&self, e: &Entry, version: Option<&str>) -> Result<Manifest> {
        let v = match version {
            Some(v) => e.versions.iter().find(|x| x.as_str() == v).ok_or_else(|| {
                tf!(
                    "Version {v} von {} gibt es nicht (vorhanden: {})",
                    "Version {v} of {} does not exist (available: {})",
                    e.id,
                    e.versions.join(", ")
                )
            })?,
            None => e.versions.last().ok_or(tr("keine Version"))?,
        };
        let base = format!("{}/{v}/{}", e.path, e.id);
        let main = self.read(&format!("{base}.yaml"))?.ok_or_else(|| tf!("{base}.yaml fehlt", "{base}.yaml is missing"))?;
        let installer = self.read(&format!("{base}.installer.yaml"))?;
        let locale_name = serde_yaml::from_str::<serde_yaml::Value>(&main)
            .ok()
            .and_then(|m| m.get("DefaultLocale").and_then(|x| x.as_str()).map(str::to_string));
        let locale = match locale_name {
            Some(l) => self.read(&format!("{base}.locale.{l}.yaml"))?,
            None => None,
        };
        Manifest::parse(&main, installer.as_deref(), locale.as_deref())
    }
}

/// Name, Herausgeber, Kurzbeschreibung und Adressen je Paket (aus der Sprachdatei der neuesten Version)
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Names {
    pub name: String,
    pub publisher: String,
    /// ShortDescription, auf eine Zeile gebracht
    pub summary: String,
    /// PackageUrl, leer, wenn keine Webadresse
    pub homepage: String,
    /// Erstes Symbol unter Icons (haben nur wenige Manifeste)
    pub icon_url: String,
}

const NAMES_FILE: &str = "nocta-names.tsv";

impl Index {
    /// Namen aller Pakete holen (bei `update`): Sprachdateien der neuesten Versionen in einem Rutsch
    /// nachladen (`fetch --stdin`) und lesen. Ergebnis in `nocta-names.tsv` neben dem Index.
    pub fn build_names(&self, mut progress: impl FnMut(f64)) -> Result<usize> {
        let list = git(Some(&self.dir), &["ls-tree", "-r", INDEX_REF, "manifests"])?;
        // Pfad → Objekt
        let mut oid: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
        for l in list.lines() {
            if let Some((meta, path)) = l.split_once('\t') {
                if let Some(o) = meta.split_whitespace().nth(2) {
                    oid.insert(path, o);
                }
            }
        }
        let entries = entries_from_paths(oid.keys().copied());
        // Erste Sprachdatei je Versionsordner (für Pakete ohne en-US)
        let mut any_locale: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
        for (p, o) in &oid {
            if let Some(i) = p.find(".locale.") {
                any_locale.entry(&p[..i]).or_insert(o);
            }
        }
        // Je Paket: en-US-Sprachdatei, sonst irgendeine, sonst die Einzeldatei
        let mut want: Vec<(String, String, String)> = Vec::new(); // (Kennung, Version, Objekt)
        for e in &entries {
            let Some(v) = e.versions.last() else { continue };
            let dir = format!("{}/{v}/{}", e.path, e.id);
            let pick = oid
                .get(format!("{dir}.locale.en-US.yaml").as_str())
                .or_else(|| any_locale.get(dir.as_str()))
                .or_else(|| oid.get(format!("{dir}.yaml").as_str()));
            if let Some(o) = pick {
                want.push((e.id.clone(), v.clone(), o.to_string()));
            }
        }
        // Fehlende Objekte gesammelt holen (ohne Verhandlung, nur diese Objekte)
        let have: std::collections::HashSet<String> = Command::new("git")
            .arg("-C")
            .arg(&self.dir)
            .args(["cat-file", "--batch-all-objects", "--batch-check=%(objectname)"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).lines().map(str::to_string).collect())
            .unwrap_or_default();
        let missing: Vec<&str> = want.iter().map(|w| w.2.as_str()).filter(|o| !have.contains(*o)).collect();
        let chunks: Vec<&[&str]> = missing.chunks(4000).collect();
        for (i, c) in chunks.iter().enumerate() {
            pipe_git(
                &self.dir,
                &["-c", "fetch.negotiationAlgorithm=noop", "fetch", "-q", "--no-tags", "--filter=blob:none", "origin", "--stdin"],
                &c.join("\n"),
            )?;
            progress(0.8 * (i + 1) as f64 / chunks.len() as f64);
        }
        // Inhalte lesen
        let objs: Vec<&str> = want.iter().map(|w| w.2.as_str()).collect();
        let raw = pipe_git_bytes(&self.dir, &["cat-file", "--batch"], &objs.join("\n"))?;
        let mut texts: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        let mut pos = 0;
        while pos < raw.len() {
            let Some(nl) = raw[pos..].iter().position(|&b| b == b'\n') else { break };
            let head = String::from_utf8_lossy(&raw[pos..pos + nl]).into_owned();
            pos += nl + 1;
            let f: Vec<&str> = head.split(' ').collect();
            if f.len() == 3 && f[1] == "blob" {
                let n: usize = f[2].parse().unwrap_or(0);
                let body = String::from_utf8_lossy(&raw[pos..(pos + n).min(raw.len())]).into_owned();
                texts.insert(f[0].to_string(), body);
                pos += n + 1;
            }
        }
        let mut out = String::new();
        for (id, v, o) in &want {
            let n = texts.get(o).map(|t| names_from_yaml(t)).unwrap_or_default();
            out.push_str(&format!("{id}\t{v}\t{}\t{}\t{}\t{}\t{}\n", n.name, n.publisher, n.summary, n.homepage, n.icon_url));
        }
        std::fs::write(self.dir.join(NAMES_FILE), out).map_err(|e| e.to_string())?;
        progress(1.0);
        Ok(want.len())
    }

    /// Namen aus `nocta-names.tsv` (leer, wenn noch nicht erzeugt)
    pub fn names(&self) -> std::collections::HashMap<String, Names> {
        let mut m = std::collections::HashMap::new();
        if let Ok(t) = std::fs::read_to_string(self.dir.join(NAMES_FILE)) {
            for l in t.lines() {
                let f: Vec<&str> = l.split('\t').collect();
                // Ältere Listen haben weniger Spalten: erst nur Namen, dann auch die Kurzbeschreibung
                if f.len() >= 4 {
                    let col = |i: usize| f.get(i).unwrap_or(&"").to_string();
                    let n = Names { name: col(2), publisher: col(3), summary: col(4), homepage: col(5), icon_url: col(6) };
                    m.insert(f[0].to_lowercase(), n);
                }
            }
        }
        m
    }
}

/// PackageName, Publisher, ShortDescription, PackageUrl und Symbol aus einer Manifestdatei, je in
/// einer Zeile
pub fn names_from_yaml(t: &str) -> Names {
    let Ok(v) = serde_yaml::from_str::<serde_yaml::Value>(t) else { return Names::default() };
    let line = |k: &str| s(&v, k).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    let web = |u: String| if u.starts_with("https://") || u.starts_with("http://") { u } else { String::new() };
    let icon = v.get("Icons").and_then(|i| i.get(0)).and_then(|i| s(i, "IconUrl")).unwrap_or_default();
    Names {
        name: line("PackageName"),
        publisher: line("Publisher"),
        summary: line("ShortDescription"),
        homepage: web(line("PackageUrl")),
        icon_url: web(icon.split_whitespace().collect()),
    }
}

fn pipe_git_bytes(dir: &Path, args: &[&str], input: &str) -> Result<Vec<u8>> {
    use std::io::Write;
    let mut child = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| tf!("git nicht ausführbar: {e}", "git could not be run: {e}"))?;
    let mut stdin = child.stdin.take().unwrap();
    let data = format!("{input}\n");
    // Schreiben in eigenem Thread, damit große Ausgaben nicht blockieren
    let w = std::thread::spawn(move || {
        let _ = stdin.write_all(data.as_bytes());
    });
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let _ = w.join();
    if !out.status.success() {
        return Err(tf!("git {} fehlgeschlagen: {}", "git {} failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(out.stdout)
}
fn pipe_git(dir: &Path, args: &[&str], input: &str) -> Result<()> {
    pipe_git_bytes(dir, args, input).map(|_| ())
}

/// Suche in Kennungen und (falls vorhanden) Namen; Treffer am Anfang eines Teils zuerst
pub fn search_with_names<'a>(entries: &'a [Entry], names: &std::collections::HashMap<String, Names>, q: &str) -> Vec<&'a Entry> {
    let q = q.to_lowercase();
    let mut hits: Vec<(u8, &Entry)> = entries
        .iter()
        .filter_map(|e| {
            let id = e.id.to_lowercase();
            let name = names.get(&id).map(|n| n.name.to_lowercase()).unwrap_or_default();
            if id == q || name == q {
                Some((0, e))
            } else if id.split('.').any(|p| p.starts_with(&q)) || name.split_whitespace().any(|w| w.starts_with(&q)) {
                Some((1, e))
            } else if id.contains(&q) || name.contains(&q) {
                Some((2, e))
            } else {
                None
            }
        })
        .collect();
    hits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.to_lowercase().cmp(&b.1.id.to_lowercase())));
    hits.into_iter().map(|h| h.1).collect()
}

/// Pakete aus Pfaden wie `manifests/j/JRSoftware/InnoSetup/6.7.3/JRSoftware.InnoSetup.yaml`:
/// Die Versions- bzw. Einzeldatei heißt `<Kennung>.yaml`, ihr Ordner ist die Version.
pub fn entries_from_paths<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<Entry> {
    let mut map: BTreeMap<String, Entry> = BTreeMap::new();
    for l in lines {
        let parts: Vec<&str> = l.split('/').collect();
        if parts.len() < 5 {
            continue;
        }
        let file = parts[parts.len() - 1];
        let Some(id) = file.strip_suffix(".yaml") else { continue };
        if id.contains(".installer") || id.contains(".locale.") {
            continue;
        }
        let version = parts[parts.len() - 2];
        let path = parts[..parts.len() - 2].join("/");
        // Kennung muss zum Pfad passen (Publisher/Name …), sonst ist es keine Versionsdatei
        let expect = parts[2..parts.len() - 2].join(".");
        if !expect.eq_ignore_ascii_case(id) {
            continue;
        }
        let e = map.entry(id.to_lowercase()).or_insert_with(|| Entry { id: id.to_string(), path, versions: Vec::new() });
        e.versions.push(version.to_string());
    }
    let mut v: Vec<Entry> = map.into_values().collect();
    for e in &mut v {
        e.versions.sort_by(|a, b| version_cmp(a, b));
    }
    v
}

/// Versionsvergleich wie WinGet: Teile an „.“, Zahlen numerisch, sonst als Text
pub fn version_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let pa: Vec<&str> = a.split(['.', '-', '+']).collect();
    let pb: Vec<&str> = b.split(['.', '-', '+']).collect();
    for i in 0..pa.len().max(pb.len()) {
        let (x, y) = (pa.get(i).copied().unwrap_or("0"), pb.get(i).copied().unwrap_or("0"));
        // Zahlen vor Text, damit die Ordnung vollständig ist (sort verlangt das)
        let o = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(m), Ok(n)) => m.cmp(&n),
            (Ok(_), Err(_)) => std::cmp::Ordering::Less,
            (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
            _ => x.to_lowercase().cmp(&y.to_lowercase()),
        };
        if o != std::cmp::Ordering::Equal {
            return o;
        }
    }
    std::cmp::Ordering::Equal
}

/// Suche nur in Kennungen
pub fn search<'a>(entries: &'a [Entry], q: &str) -> Vec<&'a Entry> {
    search_with_names(entries, &std::collections::HashMap::new(), q)
}

// ---- Manifest -------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Installer {
    pub arch: String,
    pub kind: String,
    pub scope: Option<String>,
    pub url: String,
    pub sha256: String,
    pub silent: Option<String>,
    pub custom: Option<String>,
    pub success_codes: Vec<i64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Manifest {
    pub id: String,
    pub version: String,
    pub name: Option<String>,
    pub publisher: Option<String>,
    pub description: Option<String>,
    pub license: Option<String>,
    pub homepage: Option<String>,
    pub installers: Vec<Installer>,
}

fn s(v: &serde_yaml::Value, k: &str) -> Option<String> {
    match v.get(k)? {
        serde_yaml::Value::String(x) => Some(x.trim().to_string()),
        serde_yaml::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}
fn switch(v: &serde_yaml::Value, k: &str) -> Option<String> {
    v.get("InstallerSwitches").and_then(|sw| s(sw, k))
}

impl Manifest {
    /// Aus Versions- bzw. Einzeldatei, Installer- und Sprachdatei (die beiden letzten optional)
    pub fn parse(main: &str, installer: Option<&str>, locale: Option<&str>) -> Result<Manifest> {
        let y =
            |t: &str| serde_yaml::from_str::<serde_yaml::Value>(t).map_err(|e| tf!("Manifest unlesbar: {e}", "Manifest not readable: {e}"));
        let m = y(main)?;
        let inst = match installer {
            Some(t) => y(t)?,
            None => m.clone(), // Einzeldatei (ManifestType: singleton)
        };
        let loc = match locale {
            Some(t) => y(t)?,
            None => m.clone(),
        };
        let id = s(&m, "PackageIdentifier").ok_or(tr("PackageIdentifier fehlt"))?;
        let version = s(&m, "PackageVersion").ok_or(tr("PackageVersion fehlt"))?;
        let mut installers = Vec::new();
        if let Some(list) = inst.get("Installers").and_then(|x| x.as_sequence()) {
            for i in list {
                // Felder der Installerebene überschreiben die der Wurzel
                let get = |k: &str| s(i, k).or_else(|| s(&inst, k));
                let sw = |k: &str| switch(i, k).or_else(|| switch(&inst, k));
                let codes = i
                    .get("InstallerSuccessCodes")
                    .or_else(|| inst.get("InstallerSuccessCodes"))
                    .and_then(|x| x.as_sequence())
                    .map(|v| v.iter().filter_map(|c| c.as_i64()).collect())
                    .unwrap_or_default();
                let Some(url) = get("InstallerUrl") else { continue };
                installers.push(Installer {
                    arch: get("Architecture").unwrap_or_else(|| "neutral".into()),
                    kind: get("InstallerType").unwrap_or_default().to_lowercase(),
                    scope: get("Scope"),
                    url,
                    sha256: get("InstallerSha256").unwrap_or_default().to_lowercase(),
                    silent: sw("Silent"),
                    custom: sw("Custom"),
                    success_codes: codes,
                });
            }
        }
        Ok(Manifest {
            id,
            version,
            name: s(&loc, "PackageName"),
            publisher: s(&loc, "Publisher"),
            description: s(&loc, "ShortDescription"),
            license: s(&loc, "License"),
            homepage: s(&loc, "PackageUrl"),
            installers,
        })
    }
}

/// Installer-Arten, die nocta-pe still ausführen kann
pub fn supported_kind(i: &Installer) -> bool {
    match i.kind.as_str() {
        "inno" | "nullsoft" | "msi" | "wix" | "msix" | "appx" => true,
        // „exe“ nur mit bekanntem Schalter für die stille Installation
        "exe" => i.silent.is_some(),
        _ => false,
    }
}

/// MSIX-Pakete laufen ohne Paketidentität (KI-PE-074), deshalb haben andere Installer Vorrang
fn is_msix(i: &Installer) -> bool {
    matches!(i.kind.as_str(), "msix" | "appx")
}

/// Passenden Installer wählen: unterstützte Art, x64 vor x86 vor neutral, MSIX zuletzt, Benutzer vor Maschine
pub fn choose(m: &Manifest) -> Result<&Installer> {
    let arch_rank = |a: &str| match a {
        "x64" => 0,
        "x86" => 1,
        "neutral" => 2,
        _ => 9,
    };
    let scope_rank = |s: &Option<String>| match s.as_deref() {
        Some("user") => 0,
        None => 1,
        _ => 2,
    };
    m.installers
        .iter()
        .filter(|i| supported_kind(i) && arch_rank(&i.arch) < 9)
        .min_by_key(|i| (arch_rank(&i.arch), is_msix(i), scope_rank(&i.scope)))
        .ok_or_else(|| {
            let kinds: Vec<String> = m.installers.iter().map(|i| format!("{} {}", i.arch, i.kind)).collect();
            tf!("{} {}: kein Installer, den nocta-pe still ausführen kann (vorhanden: {}; unterstützt: msi, wix, msix, appx, inno, nullsoft, exe mit Silent-Schalter)", "{} {}: no installer that nocta-pe can run silently (available: {}; supported: msi, wix, msix, appx, inno, nullsoft, exe with a silent switch)",
                m.id,
                m.version,
                kinds.join(", ")
            )
        })
}

/// Befehlszeile für die stille Installation
pub fn silent_args(i: &Installer) -> Vec<String> {
    let base = i.silent.clone().unwrap_or_else(|| match i.kind.as_str() {
        "inno" => "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP-".into(),
        "nullsoft" => "/S".into(),
        "msi" | "wix" => "/qn /norestart".into(),
        "msix" | "appx" => "--silent".into(),
        _ => String::new(),
    });
    let mut v = split_args(&base);
    if let Some(c) = &i.custom {
        v.extend(split_args(c));
    }
    v
}

/// Windows-artige Aufteilung an Leerzeichen, Anführungszeichen fassen zusammen
pub fn split_args(s: &str) -> Vec<String> {
    let mut v = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    for ch in s.chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    v.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        v.push(cur);
    }
    v
}

// ---- Herunterladen und Ausführen --------------------------------------------------------------------

pub fn sha256_file(p: &Path) -> Result<String> {
    let data = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
    Ok(Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect())
}

/// Lädt nach `dir` (curl) und prüft die SHA256 aus dem Manifest
pub fn download(i: &Installer, dir: &Path) -> Result<PathBuf> {
    download_with(i, dir, |_| {})
}

/// Gesamtgröße laut Server (Kopfzeilen der letzten Weiterleitung), falls bekannt
pub fn remote_size(url: &str) -> Option<u64> {
    let out = Command::new("curl").args(["-sIL", "--proto", "=https", url]).output().ok()?;
    size_from_headers(&String::from_utf8_lossy(&out.stdout))
}

/// Liest Content-Length aus der letzten Antwort einer (umgeleiteten) HEAD-Kette.
/// Nur eine 2xx-Antwort zählt; ein 403 vom Proxy liefert sonst die Länge seiner Fehlerseite.
pub fn size_from_headers(headers: &str) -> Option<u64> {
    let mut status_ok = false;
    let mut size = None;
    for l in headers.lines() {
        let l = l.trim().to_ascii_lowercase();
        if l.starts_with("http/") {
            status_ok = l.split_whitespace().nth(1).is_some_and(|c| c.starts_with('2'));
            size = None;
        } else if let Some(v) = l.strip_prefix("content-length:") {
            size = v.trim().parse().ok();
        }
    }
    if status_ok {
        size
    } else {
        None
    }
}

/// Wie [`download`], meldet den Fortschritt (0..1) etwa alle 200 ms, wenn die Größe bekannt ist
pub fn download_with(i: &Installer, dir: &Path, mut progress: impl FnMut(f64)) -> Result<PathBuf> {
    if !i.url.starts_with("https://") {
        return Err(tf!("nur https-Adressen werden geladen: {}", "only https addresses are downloaded: {}", i.url));
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let name = i.url.rsplit('/').next().filter(|n| !n.is_empty() && !n.contains('?')).unwrap_or("installer.exe");
    let exts: &[&str] = match i.kind.as_str() {
        "msi" | "wix" => &[".msi"],
        "msix" | "appx" => &[".msix", ".appx", ".msixbundle", ".appxbundle"],
        _ => &[".exe"],
    };
    let known = exts.iter().any(|x| name.to_lowercase().ends_with(x));
    let name = if known { name.to_string() } else { format!("{name}{}", exts[0]) };
    let target = dir.join(name);
    if target.exists() && sha256_file(&target).ok().as_deref() == Some(i.sha256.as_str()) {
        return Ok(target);
    }
    let part = target.with_extension("part");
    let total = remote_size(&i.url);
    let mut child = Command::new("curl")
        .args(["-fsSL", "--retry", "3", "--proto", "=https", "-o"])
        .arg(&part)
        .arg(&i.url)
        .spawn()
        .map_err(|e| tf!("curl nicht ausführbar: {e}", "curl could not be run: {e}"))?;
    let st = loop {
        if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
            break st;
        }
        if let (Some(t), Ok(m)) = (total, std::fs::metadata(&part)) {
            progress((m.len() as f64 / t.max(1) as f64).min(1.0));
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    };
    if !st.success() {
        let _ = std::fs::remove_file(&part);
        return Err(tf!("Herunterladen fehlgeschlagen: {}", "Download failed: {}", i.url));
    }
    let got = sha256_file(&part)?;
    if got != i.sha256 {
        let _ = std::fs::remove_file(&part);
        return Err(tf!(
            "Prüfsumme falsch – Datei verworfen (erwartet {}, erhalten {got})",
            "Wrong checksum – file discarded (expected {}, got {got})",
            i.sha256
        ));
    }
    std::fs::rename(&part, &target).map_err(|e| e.to_string())?;
    Ok(target)
}

/// Installer still über nocta-run ausführen; Ok(Exitcode), wenn er als Erfolg gilt
pub fn run_installer(nocta_run: &Path, exe: &Path, i: &Installer) -> Result<i32> {
    let args = silent_args(i);
    let code = installed::run_windows(Command::new(nocta_run).arg(exe).args(&args))?;
    let ok = installed::is_success(code) || i.success_codes.contains(&(code as i64));
    if ok {
        Ok(code)
    } else {
        Err(tf!(
            "Installer endete mit Code {code} (Aufruf: {} {})",
            "The installer ended with code {code} (command: {} {})",
            exe.display(),
            args.join(" ")
        ))
    }
}
