//! Pakete der Bauart MSIX und AppX installieren und entfernen (ChatGPT, Programme aus dem Microsoft Store; D-120).
//!
//! Ein Paket ist ein signiertes ZIP mit `AppxManifest.xml` und einer Liste von Prüfsummen
//! (`AppxBlockMap.xml`). Windows entpackt es nach `C:\Program Files\WindowsApps\<voller Name>` und
//! legt Einträge im Startmenü an. Nocta macht es genauso, prüft vorher die Signatur und beim Entpacken
//! jede Datei. Installiert wird nur, was gültig signiert ist, wie unter Windows ohne Entwicklermodus.
//!
//! Grenzen (KI-PE-074): Nur klassische Programme („full trust“), keine UWP-Apps. Programme laufen ohne
//! Paketidentität; Dienste, Dateizuordnungen, Befehlsnamen und Autostart aus dem Manifest fallen weg.
//!
//! Quellen: Microsoft-Dokumentation „App package architecture“, „Package identity“, „Bundle packages“ und die
//! Schemas von Manifest und Block Map.

use crate::win::{advapi32, authenticode, paths, shell32, shelllink, user32};
use crate::zip::{Entry, Zip};
use serde_json::{json, Value};
use sha2::Digest;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Merkzettel im Paketordner: Er zeigt, dass Nocta den Ordner angelegt hat
const NOTE: &str = "nocta-msix.json";
const REMOVER: &str = "nocta-msix.exe";
const HOME: &str = "C:\\Program Files\\WindowsApps";
const BLOCK: usize = 65536;
/// Diese Einträge beschreiben das Paket und stehen nicht in der Liste der Prüfsummen
const FRAME: [&str; 4] = ["AppxBlockMap.xml", "[Content_Types].xml", "AppxSignature.p7x", "AppxMetadata/CodeIntegrity.cat"];

/// ZIP mit dem Namen eines Pakets
pub fn is_package(path: &Path) -> bool {
    let named = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["msix", "appx", "msixbundle", "appxbundle"].iter().any(|k| e.eq_ignore_ascii_case(k)));
    let mut head = [0; 4];
    named && std::fs::File::open(path).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head)).is_ok() && head == *b"PK\x03\x04"
}

fn silent(args: &[String]) -> bool {
    args.iter().any(|a| ["--silent", "/quiet", "/passive", "/s", "-s"].iter().any(|k| a.eq_ignore_ascii_case(k)))
}

/// Datei nur lesend eingeblendet
struct Map(&'static [u8]);
impl Map {
    fn open(path: &Path) -> std::io::Result<Map> {
        use std::os::fd::AsRawFd;
        let f = std::fs::File::open(path)?;
        let len = f.metadata()?.len() as usize;
        // SAFETY: private, nur lesbare Einblendung einer offenen Datei; `Drop` hebt sie auf
        unsafe {
            let p = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_PRIVATE, f.as_raw_fd(), 0);
            if p == libc::MAP_FAILED {
                return Err(std::io::Error::last_os_error());
            }
            Ok(Map(std::slice::from_raw_parts(p as *const u8, len)))
        }
    }
    fn data(&self) -> &[u8] {
        self.0
    }
}
impl Drop for Map {
    fn drop(&mut self) {
        // SAFETY: Bereich aus `open`; `data` leiht nur so lange, wie es `self` gibt
        unsafe { libc::munmap(self.0.as_ptr() as *mut _, self.0.len()) };
    }
}

/// Doppelklick oder `nocta-run paket.msix [--silent]`
pub fn open(path: &Path, args: &[String]) -> i32 {
    let quiet = silent(args);
    let result = Map::open(path).map_err(|e| format!("{}: {e}", path.display())).and_then(|m| install(m.data(), quiet));
    match result {
        Ok(Some(name)) => {
            if !quiet {
                user32::message(
                    &nocta_i18n::tf!(
                        "„{name}“ ist installiert. Du findest es im Starter.",
                        "“{name}” is installed. You can find it in the launcher."
                    ),
                    &name,
                    0x40,
                );
            }
            0
        }
        Ok(None) => 1602, // ERROR_INSTALL_USEREXIT
        Err(e) => {
            eprintln!("nocta-pe: Installation fehlgeschlagen: {e}");
            if !quiet {
                user32::message(&e, nocta_i18n::pick("Installation fehlgeschlagen", "Installation failed"), 0x10);
            }
            1603 // ERROR_INSTALL_FAILURE
        }
    }
}

// ---- XML --------------------------------------------------------------------------------------------

/// Ein Element beim Lesen von vorn: Name ohne Namensraum, Attribute, Tiefe
pub(crate) struct Tag<'a> {
    pub name: &'a str,
    attrs: &'a str,
    /// Beginnt ein Element (auch ein leeres `<x/>`), statt eines zu beenden
    pub opens: bool,
    /// Text bis zum nächsten Element
    text: &'a str,
}
impl Tag<'_> {
    /// Wert eines Attributs; Namensräume zählen nicht
    pub fn get(&self, name: &str) -> Option<String> {
        let mut rest = self.attrs;
        while let Some((key, r)) = rest.split_once('=') {
            let r = r.trim_start();
            let quote = r.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let (value, next) = r[1..].split_once(quote)?;
            if key.trim().rsplit(':').next() == Some(name) {
                return Some(unescape(value));
            }
            rest = next;
        }
        None
    }
}
fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}
pub(crate) fn tags(xml: &str) -> impl Iterator<Item = Tag<'_>> {
    let mut rest = xml;
    std::iter::from_fn(move || loop {
        rest = &rest[rest.find('<')?..];
        if let Some(r) = rest.strip_prefix("<!--") {
            rest = &r[r.find("-->")? + 3..];
            continue;
        }
        // Attributwerte dürfen „>“ enthalten
        let mut quote = None;
        let end = rest.char_indices().find_map(|(i, c)| {
            match (quote, c) {
                (None, '>') => return Some(i),
                (None, '"' | '\'') => quote = Some(c),
                (Some(q), _) if q == c => quote = None,
                _ => {}
            }
            None
        })?;
        let body = &rest[1..end];
        rest = &rest[end + 1..];
        if body.starts_with(['?', '!']) {
            continue;
        }
        let opens = !body.starts_with('/');
        let body = body.trim_matches('/');
        let (name, attrs) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
        let name = name.rsplit(':').next().unwrap_or(name);
        let text = rest[..rest.find('<').unwrap_or(rest.len())].trim();
        return Some(Tag { name, attrs, opens, text });
    })
}

// ---- Manifest -----------------------------------------------------------------------------------------

#[derive(Debug, Default, PartialEq)]
struct App {
    /// Pfad der EXE im Paket, mit „\“
    exe: String,
    title: String,
    args: String,
}
#[derive(Debug, Default, PartialEq)]
struct Manifest {
    name: String,
    version: String,
    arch: String,
    resource: String,
    publisher: String,
    title: String,
    company: String,
    apps: Vec<App>,
    /// Gemeinsame Pakete, ohne die das Programm unter Windows nicht startet
    needs: Vec<String>,
}

/// Wird Teil von Pfaden und Registry-Schlüsseln
fn plain(s: &str) -> bool {
    !s.is_empty() && !s.starts_with('.') && s.chars().all(|c| c.is_ascii_alphanumeric() || ".-".contains(c))
}
/// Pfad aus dem Paket unterhalb des Paketordners, mit „/“
fn inside(path: &str) -> Result<String, String> {
    let p = path.replace('\\', "/");
    if p.split('/').any(|p| matches!(p, "" | "." | "..") || p.contains([':', '\0'])) {
        return Err(nocta_i18n::tf!("Das Paket enthält einen unerlaubten Pfad: {path}", "The package contains a forbidden path: {path}"));
    }
    Ok(p)
}

fn manifest(xml: &str) -> Result<Manifest, String> {
    let mut m = Manifest::default();
    let (mut in_props, mut in_app, mut modern) = (false, false, false);
    for t in tags(xml) {
        match (t.name, t.opens) {
            ("Identity", true) => {
                let get = |n| t.get(n).unwrap_or_default();
                m.name = get("Name");
                m.version = get("Version");
                m.publisher = get("Publisher");
                m.resource = get("ResourceId");
                m.arch = t.get("ProcessorArchitecture").unwrap_or_else(|| "neutral".into()).to_lowercase();
            }
            ("Properties", o) => in_props = o,
            ("DisplayName", true) if in_props => m.title = unescape(t.text),
            ("PublisherDisplayName", true) if in_props => m.company = unescape(t.text),
            ("PackageDependency", true) => m.needs.extend(t.get("Name")),
            ("Application", true) => {
                in_app = true;
                // Klassische Programme: Einsprung „full trust“ oder ausdrücklich ohne App-Container
                let classic = t.get("EntryPoint").is_some_and(|e| e.eq_ignore_ascii_case("Windows.FullTrustApplication"))
                    || t.get("RuntimeBehavior").is_some_and(|b| !b.eq_ignore_ascii_case("windowsApp"))
                    || t.get("TrustLevel").is_some_and(|l| l.eq_ignore_ascii_case("mediumIL"));
                match t.get("Executable") {
                    Some(exe) if classic => {
                        let exe = inside(&exe)?.replace('/', "\\");
                        m.apps.push(App { exe, title: String::new(), args: t.get("Parameters").unwrap_or_default() });
                    }
                    _ => {
                        modern = true;
                        in_app = false;
                    }
                }
            }
            ("Application", false) => in_app = false,
            ("VisualElements", true) if in_app => {
                let hidden = t.get("AppListEntry").is_some_and(|v| v == "none");
                if let Some(a) = m.apps.last_mut() {
                    a.title = t.get("DisplayName").unwrap_or_default();
                }
                if hidden {
                    m.apps.pop();
                }
            }
            _ => {}
        }
    }
    if !plain(&m.name) || !plain(&m.version) || !plain(&m.arch) || !(m.resource.is_empty() || plain(&m.resource)) || m.publisher.is_empty()
    {
        return Err(nocta_i18n::pick(
            "Die Beschreibung des Pakets (AppxManifest.xml) ist unvollständig.",
            "The package description (AppxManifest.xml) is incomplete.",
        )
        .into());
    }
    if m.apps.is_empty() {
        return Err(if modern {
            nocta_i18n::pick(
                "Das ist eine UWP-App. Nocta kann nur klassische Windows-Programme ausführen.",
                "This is a UWP app. Nocta can only run classic Windows programs.",
            )
            .into()
        } else {
            nocta_i18n::pick(
                "Das Paket enthält kein Programm, das sich starten lässt (vielleicht nur ein Zusatz für andere Pakete).",
                "The package contains no program that can be started (it may only be an add-on for other packages).",
            )
            .into()
        });
    }
    // „ms-resource:“ verweist in resources.pri, das liest Nocta nicht
    let real = |s: &str| !s.is_empty() && !s.starts_with("ms-resource:");
    if !real(&m.title) {
        m.title = m.name.rsplit('.').next().unwrap_or(&m.name).to_string();
    }
    if !real(&m.company) {
        m.company = names(&m.publisher).into_iter().next().unwrap_or_default();
    }
    let only = m.apps.len() == 1;
    for a in &mut m.apps {
        if !real(&a.title) {
            let stem = a.exe.rsplit('\\').next().unwrap_or(&a.exe);
            a.title = if only { m.title.clone() } else { stem.trim_end_matches(".exe").to_string() };
        }
    }
    Ok(m)
}

/// Werte in „CN=…, O=\"A, B\", C=…“
fn names(dn: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = dn;
    while let Some((_, r)) = rest.split_once('=') {
        let r = r.trim_start();
        let (value, next) = if let Some(q) = r.strip_prefix('"') {
            // Verdoppelte Anführungszeichen stehen für eines
            let mut end = 0;
            loop {
                match q[end..].find('"') {
                    Some(i) if q[end + i + 1..].starts_with('"') => end += i + 2,
                    Some(i) => break (q[..end + i].replace("\"\"", "\""), &q[end + i + 1..]),
                    None => break (q.to_string(), ""),
                }
            }
        } else {
            let (v, n) = r.split_once([',', '+', ';']).unwrap_or((r, ""));
            (v.trim().to_string(), n)
        };
        out.push(value);
        rest = next;
    }
    out
}

/// Kennung des Herausgebers im Paketnamen: die ersten 64 Bit von SHA-256 über den Namen in UTF-16,
/// in Gruppen zu 5 Bit mit den Zeichen von Crockfords Base32
fn publisher_id(publisher: &str) -> String {
    let bytes: Vec<u8> = publisher.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let sum = sha2::Sha256::digest(bytes);
    let v = u64::from_be_bytes(sum[..8].try_into().unwrap());
    // 13 Gruppen sind 65 Bit, das letzte ist 0
    let digit = |i: u32| (((v as u128) << 1) >> (60 - 5 * i)) as usize & 31;
    (0..13).map(|i| b"0123456789abcdefghjkmnpqrstvwxyz"[digit(i)] as char).collect()
}
impl Manifest {
    fn family(&self) -> String {
        format!("{}_{}", self.name, publisher_id(&self.publisher))
    }
    fn full_name(&self) -> String {
        format!("{}_{}_{}_{}_{}", self.name, self.version, self.arch, self.resource, publisher_id(&self.publisher))
    }
}

// ---- Block Map -----------------------------------------------------------------------------------------

struct Listed {
    size: usize,
    blocks: Vec<[u8; 32]>,
}
fn base64(s: &str) -> Option<Vec<u8>> {
    let (mut out, mut acc, mut bits) = (Vec::new(), 0u32, 0);
    for c in s.trim_end_matches('=').bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}
/// Prüfsummen je Datei; Schlüssel ist der Pfad mit „/“
fn block_map(xml: &str) -> Result<HashMap<String, Listed>, String> {
    let bad = || {
        nocta_i18n::pick(
            "Die Liste der Prüfsummen (AppxBlockMap.xml) ist beschädigt.",
            "The list of checksums (AppxBlockMap.xml) is damaged.",
        )
        .to_string()
    };
    let mut out: HashMap<String, Listed> = HashMap::new();
    let mut now: Option<(String, Listed)> = None;
    for t in tags(xml) {
        match (t.name, t.opens) {
            ("BlockMap", true) if t.get("HashMethod").as_deref() != Some("http://www.w3.org/2001/04/xmlenc#sha256") => {
                return Err(nocta_i18n::pick(
                    "Das Paket benutzt ein Prüfverfahren, das Nocta nicht kennt.",
                    "The package uses a verification method that Nocta does not know.",
                )
                .into());
            }
            ("File", true) => {
                out.extend(now.take());
                let size = t.get("Size").and_then(|s| s.parse().ok()).ok_or_else(bad)?;
                now = Some((inside(&t.get("Name").ok_or_else(bad)?)?, Listed { size, blocks: Vec::new() }));
            }
            ("Block", true) => {
                let sum = t.get("Hash").and_then(|h| base64(&h)).and_then(|h| h.try_into().ok()).ok_or_else(bad)?;
                now.as_mut().ok_or_else(bad)?.1.blocks.push(sum);
            }
            _ => {}
        }
    }
    out.extend(now);
    Ok(out)
}
impl Listed {
    fn matches(&self, data: &[u8]) -> bool {
        data.len() == self.size
            && data.len().div_ceil(BLOCK) == self.blocks.len()
            && data.chunks(BLOCK).zip(&self.blocks).all(|(d, h)| sha2::Sha256::digest(d).as_slice() == h)
    }
}

/// Namen im ZIP sind als URI geschrieben
fn entry_name(e: &Entry) -> String {
    let b = e.name.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| e.name.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}
fn read_text(zip: &Zip, name: &str) -> Result<String, String> {
    let e = zip
        .entries
        .iter()
        .find(|e| e.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| nocta_i18n::tf!("{name} fehlt im Paket.", "{name} is missing from the package."))?;
    Ok(String::from_utf8_lossy(&zip.unpack(e)?).trim_start_matches('\u{feff}').to_string())
}

/// Alle Dateien nach `to` schreiben. Jede muss in der Liste stehen und zu ihren Prüfsummen passen.
fn unpack(zip: &Zip, to: &Path) -> Result<u64, String> {
    let list = block_map(&read_text(zip, "AppxBlockMap.xml")?)?;
    let mut work = Vec::new();
    for e in &zip.entries {
        if e.name.ends_with('/') || FRAME.contains(&e.name.as_str()) {
            continue;
        }
        let rel = inside(&entry_name(e))?;
        let listed = list
            .get(&rel)
            .ok_or_else(|| nocta_i18n::tf!("{rel} steht nicht in der Liste der Prüfsummen.", "{rel} is not in the list of checksums."))?;
        work.push((e, to.join(&rel), listed));
    }
    if work.len() != list.len() {
        return Err(nocta_i18n::pick(
            "Im Paket fehlen Dateien. Bitte neu herunterladen.",
            "Files are missing from the package. Please download it again.",
        )
        .into());
    }
    let io = |p: &Path, e: std::io::Error| format!("{}: {e}", paths::to_windows(p));
    for (_, p, _) in &work {
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| io(d, e))?;
        }
    }
    let one = |(e, path, listed): &(&Entry, PathBuf, &Listed)| -> Result<(), String> {
        let data = zip.unpack(e)?;
        if !listed.matches(&data) {
            return Err(nocta_i18n::tf!(
                "{}: Prüfsumme stimmt nicht. Bitte neu herunterladen.",
                "{}: the checksum is wrong. Please download it again.",
                e.name
            ));
        }
        std::fs::write(path, data).map_err(|x| io(path, x))
    };
    let (next, error) = (AtomicUsize::new(0), Mutex::new(None));
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(2, |n| n.get().min(8)) {
            s.spawn(|| {
                while let Some(w) = work.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Err(e) = one(w) {
                        next.store(work.len(), Ordering::Relaxed);
                        *error.lock().unwrap() = Some(e);
                    }
                }
            });
        }
    });
    match error.into_inner().unwrap() {
        Some(e) => Err(e),
        None => Ok(work.iter().map(|w| w.2.size as u64).sum()),
    }
}

// ---- Installieren ----------------------------------------------------------------------------------------

fn check_signature(data: &[u8]) -> Result<Vec<String>, String> {
    authenticode::signed_by(data).map_err(|e| match e {
        0x800B_0100 => nocta_i18n::pick(
            "Das Paket ist nicht signiert. Installiert werden nur signierte Pakete.",
            "The package is not signed. Only signed packages are installed.",
        )
        .into(),
        0x8009_6010 => nocta_i18n::pick(
            "Das Paket ist beschädigt oder wurde verändert (Signatur passt nicht). Bitte neu herunterladen.",
            "The package is damaged or was changed (the signature does not match). Please download it again.",
        )
        .into(),
        0x800B_0109 | 0x800B_010A => nocta_i18n::pick(
            "Dem Unterzeichner des Pakets vertraut dieses System nicht.",
            "This system does not trust the signer of the package.",
        )
        .into(),
        e => nocta_i18n::tf!(
            "Die Signatur des Pakets ist ungültig (Fehler {e:#010x}).",
            "The signature of the package is invalid (error {e:#010x})."
        ),
    })
}

/// Bündel enthalten je Bauart ein Paket; unseres ist x64, sonst x86 oder „neutral“
fn from_bundle(xml: &str) -> Option<String> {
    let rank = |a: &str| ["x64", "x86", "neutral"].iter().position(|k| a.eq_ignore_ascii_case(k));
    tags(xml)
        .filter(|t| t.name == "Package" && t.opens && t.get("Type").is_some_and(|t| t.eq_ignore_ascii_case("application")))
        .filter_map(|t| Some((rank(&t.get("Architecture").unwrap_or_else(|| "neutral".into()))?, t.get("FileName")?)))
        .min()
        .map(|p| p.1)
}

/// `None`: Der Nutzer hat abgelehnt. Sonst der Name des Programms.
fn install(data: &[u8], quiet: bool) -> Result<Option<String>, String> {
    let zip = Zip::open(data)?;
    if zip.entries.iter().any(|e| e.name.eq_ignore_ascii_case("AppxMetadata/AppxBundleManifest.xml")) {
        check_signature(data)?;
        let name = from_bundle(&read_text(&zip, "AppxMetadata/AppxBundleManifest.xml")?).ok_or(nocta_i18n::pick(
            "Das Bündel enthält kein Paket für diesen Rechner (x64 oder x86).",
            "The bundle contains no package for this computer (x64 or x86).",
        ))?;
        let e = zip
            .entries
            .iter()
            .find(|e| entry_name(e) == name)
            .ok_or_else(|| nocta_i18n::tf!("{name} fehlt im Bündel.", "{name} is missing from the bundle."))?;
        // Das innere Paket trägt eine eigene Signatur, die gleich geprüft wird
        return match zip.stored(e) {
            Some(inner) => install_package(inner, quiet),
            None => install_package(&zip.unpack(e)?, quiet),
        };
    }
    install_package(data, quiet)
}

fn install_package(data: &[u8], quiet: bool) -> Result<Option<String>, String> {
    let zip = Zip::open(data)?;
    let signer = check_signature(data)?;
    let m = manifest(&read_text(&zip, "AppxManifest.xml")?)?;
    let sorted = |mut v: Vec<String>| {
        v.sort();
        v
    };
    if sorted(signer) != sorted(names(&m.publisher)) {
        return Err(nocta_i18n::pick(
            "Das Paket nennt einen anderen Herausgeber als seine Signatur.",
            "The package names a different publisher than its signature.",
        )
        .into());
    }
    if !matches!(m.arch.as_str(), "x64" | "x86" | "neutral") {
        return Err(nocta_i18n::tf!(
            "Das Paket ist für Rechner der Bauart {} gemacht und läuft hier nicht.",
            "The package is made for {} computers and does not run here.",
            m.arch
        ));
    }
    // Die Laufzeit von Visual C++ steckt in Nocta
    let needs: Vec<&str> = m.needs.iter().map(String::as_str).filter(|n| !n.starts_with("Microsoft.VCLibs.")).collect();
    if !quiet {
        let mut text = nocta_i18n::tf!(
            "„{}“ {} installieren?\nHerausgeber laut Paket: {}",
            "Install “{}” {}?\nPublisher according to the package: {}",
            m.title,
            m.version,
            m.company
        );
        if !needs.is_empty() {
            text += &nocta_i18n::tf!(
                "\n\nEs braucht unter Windows außerdem: {}. Das hat Nocta nicht, vielleicht startet es deshalb nicht.",
                "\n\nOn Windows it also needs: {}. Nocta does not have this, so it may not start.",
                needs.join(", ")
            );
        }
        text += nocta_i18n::pick(
            "\n\nDas Entpacken kann eine Minute dauern. Am Ende kommt eine Meldung.",
            "\n\nUnpacking can take a minute. You will get a message at the end.",
        );
        // MB_OKCANCEL | MB_ICONQUESTION; ohne Anzeige (Antwort 0) gilt der Aufruf als Zustimmung
        if user32::message(&text, &m.title, 0x21) == 2 {
            return Ok(None);
        }
    }
    let home = paths::to_unix(HOME).map_err(|_| nocta_i18n::tf!("{HOME}: Laufwerk fehlt", "{HOME}: drive is missing"))?;
    let new = home.join(format!("{}.neu", m.full_name()));
    let _ = std::fs::remove_dir_all(&new);
    let done = unpack(&zip, &new).and_then(|size| {
        for a in &m.apps {
            if !new.join(a.exe.replace('\\', "/")).is_file() {
                return Err(nocta_i18n::tf!("{} fehlt im Paket.", "{} is missing from the package.", a.exe));
            }
        }
        finish(&m, &new, size)
    });
    if done.is_err() {
        let _ = std::fs::remove_dir_all(&new);
    }
    done.map(|()| Some(m.title))
}

/// Ordner, in denen eine Fassung dieses Programms liegt, samt Merkzettel
fn installed(family: &str) -> Vec<(PathBuf, Value)> {
    let Some(rd) = paths::to_unix(HOME).ok().and_then(|h| std::fs::read_dir(h).ok()) else { return Vec::new() };
    rd.flatten().filter_map(|e| Some((e.path(), note(&e.path())?))).filter(|(_, n)| n["family"] == family).collect()
}
fn note(dir: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(dir.join(NOTE)).ok()?).ok()
}

/// Fertig entpackten Ordner an seinen Platz schieben, alte Fassungen ablösen, eintragen
fn finish(m: &Manifest, new: &Path, size: u64) -> Result<(), String> {
    let io = |e: std::io::Error| format!("{HOME}: {e}");
    let (full, family) = (m.full_name(), m.family());
    let links: Vec<String> =
        m.apps.iter().filter_map(|a| Some(format!("{}\\{}.lnk", shell32::csidl_path(0x02)?, file_name(&a.title)))).collect();
    std::fs::write(new.join(REMOVER), crate::builtin::stub("msix")).map_err(io)?;
    std::fs::write(new.join(NOTE), json!({ "family": family, "name": m.title, "links": links }).to_string()).map_err(io)?;
    for (old, n) in installed(&family).into_iter().filter(|(p, _)| p != new) {
        for l in n["links"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|l| !links.iter().any(|x| x == l)) {
            drop_link(l);
        }
        std::fs::remove_dir_all(&old).map_err(io)?;
    }
    let dir = new.with_file_name(&full);
    if dir.exists() {
        return Err(nocta_i18n::tf!(
            "{HOME}\\{full} gibt es schon und gehört nicht zu diesem Programm.",
            "{HOME}\\{full} already exists and does not belong to this program."
        ));
    }
    std::fs::rename(new, &dir).map_err(io)?;
    let win = format!("{HOME}\\{full}");
    for (a, lnk) in m.apps.iter().zip(&links) {
        let exe = format!("{win}\\{}", a.exe);
        let workdir = exe.rsplit_once('\\').map_or(win.clone(), |p| p.0.to_string());
        let link = shelllink::Link { path: exe.clone(), args: a.args.clone(), workdir, icon: exe, show: 1, ..Default::default() };
        let file = paths::to_unix(lnk).map_err(|_| nocta_i18n::tf!("{lnk}: Laufwerk fehlt", "{lnk}: drive is missing"))?;
        if let Some(d) = file.parent() {
            std::fs::create_dir_all(d).map_err(io)?;
        }
        std::fs::write(&file, shelllink::encode(&link, 0x20, 0)).map_err(|e| format!("{lnk}: {e}"))?;
        shelllink::sync_desktop_entry(lnk, &link);
    }
    let remover = format!("\"{win}\\{REMOVER}\"");
    let icon = m.apps.first().map_or(String::new(), |a| format!("{win}\\{}", a.exe));
    advapi32::edit(|reg| {
        let key = uninstall_key(&family);
        for (n, v) in [
            ("DisplayName", &m.title),
            ("DisplayVersion", &m.version),
            ("Publisher", &m.company),
            ("DisplayIcon", &icon),
            ("InstallLocation", &win),
            ("UninstallString", &remover),
            ("QuietUninstallString", &format!("{remover} --silent")),
        ] {
            reg.set(false, &key, n, 1, advapi32::sz(v));
        }
        for (n, v) in [("EstimatedSize", (size / 1024) as u32), ("NoModify", 1), ("NoRepair", 1)] {
            reg.set(false, &key, n, 4, v.to_le_bytes().to_vec());
        }
    })
    .map_err(|e| nocta_i18n::tf!("Registry: Fehler {e}", "Registry: error {e}"))
}
fn uninstall_key(family: &str) -> String {
    format!("{}\\{family}", crate::programs::UNINSTALL)
}
fn file_name(s: &str) -> String {
    s.replace(['\\', '/', ':', '*', '?', '"', '<', '>', '|'], "_")
}
/// Die Einträge im Starter räumt nocta-run beim Beenden auf
fn drop_link(lnk: &str) {
    if let Ok(p) = paths::to_unix(lnk) {
        let _ = std::fs::remove_file(p);
    }
}

// ---- Entfernen --------------------------------------------------------------------------------------------

/// Das eingebaute Programm im Paketordner; `exe` ist seine Datei
pub fn remove(exe: &Path, args: &[String]) -> i32 {
    let quiet = silent(args);
    match uninstall(exe, quiet) {
        Ok(true) => 0,
        Ok(false) => 1602,
        Err(e) => {
            eprintln!("nocta-pe: Entfernen fehlgeschlagen: {e}");
            if !quiet {
                user32::message(&e, nocta_i18n::pick("Entfernen fehlgeschlagen", "Removal failed"), 0x10);
            }
            1603
        }
    }
}
fn uninstall(exe: &Path, quiet: bool) -> Result<bool, String> {
    let dir = exe
        .canonicalize()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .ok_or(nocta_i18n::pick("Der Ordner fehlt.", "The folder is missing."))?;
    let n = note(&dir).ok_or(nocta_i18n::pick("Diesen Ordner hat Nocta nicht eingerichtet.", "This folder was not set up by Nocta."))?;
    let (name, family) = (n["name"].as_str().unwrap_or(nocta_i18n::pick("Programm", "Program")), n["family"].as_str().unwrap_or(""));
    if !quiet && user32::message(&nocta_i18n::tf!("„{name}“ entfernen?", "Remove “{name}”?"), name, 0x21) == 2 {
        return Ok(false);
    }
    n["links"].as_array().into_iter().flatten().filter_map(Value::as_str).for_each(drop_link);
    std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", paths::to_windows(&dir)))?;
    let key = uninstall_key(family);
    advapi32::edit(|reg| {
        for (v, ..) in reg.values(false, &key) {
            reg.remove_value(false, &key, &v);
        }
        reg.remove_if_empty(false, &key);
    })
    .map_err(|e| nocta_i18n::tf!("Registry: Fehler {e}", "Registry: error {e}"))?;
    if !quiet {
        user32::message(nocta_i18n::pick("Entfernt.", "Removed."), name, 0x40);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publisher_ids_match_windows() {
        // Herausgeber und Kennung der Pakete, die Windows selbst mitbringt
        let ms = "CN=Microsoft Corporation, O=Microsoft Corporation, L=Redmond, S=Washington, C=US";
        assert_eq!(publisher_id(ms), "8wekyb3d8bbwe");
        assert_eq!(names(ms), ["Microsoft Corporation", "Microsoft Corporation", "Redmond", "Washington", "US"]);
        assert_eq!(names("CN=\"A \"\"B\"\", C\", O=D+OU=E"), ["A \"B\", C", "D", "E"]);
    }

    const XML: &str = r#"<?xml version="1.0"?><Package xmlns:uap="x"><!-- <Identity/> -->
        <Identity Name="Firma.Probe" Version="1.2.3.0" ProcessorArchitecture="x64" Publisher="CN=Firma"/>
        <Properties><DisplayName>A &amp; B</DisplayName><PublisherDisplayName>ms-resource:x</PublisherDisplayName></Properties>
        <Applications><Application Id="App" Executable="app/Probe.exe" EntryPoint="Windows.FullTrustApplication">
        <uap:VisualElements DisplayName="Probe &gt; 1" /></Application></Applications></Package>"#;

    #[test]
    fn reads_the_manifest() {
        let m = manifest(XML).unwrap();
        assert_eq!((m.title.as_str(), m.company.as_str()), ("A & B", "Firma"));
        assert_eq!(m.apps, [App { exe: "app\\Probe.exe".into(), title: "Probe > 1".into(), args: String::new() }]);
        assert_eq!(m.full_name(), format!("Firma.Probe_1.2.3.0_x64__{}", publisher_id("CN=Firma")));
        assert!(manifest(&XML.replace("Windows.FullTrustApplication", "Probe.App")).unwrap_err().contains("UWP"));
        assert!(manifest(&XML.replace("app/Probe.exe", "../Probe.exe")).is_err());
        assert!(manifest(&XML.replace("Firma.Probe", "..\\x")).is_err());
    }

    #[test]
    fn unpacks_only_listed_and_intact_files() {
        let d = std::env::temp_dir().join(format!("nocta-msix-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let sums = |data: &[u8]| -> String {
            const C: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            data.chunks(BLOCK)
                .map(|b| {
                    let mut h = sha2::Sha256::digest(b).to_vec();
                    h.push(0);
                    let text: String = h
                        .chunks(3)
                        .flat_map(|t| {
                            let v = (t[0] as u32) << 16 | (t[1] as u32) << 8 | t[2] as u32;
                            [18, 12, 6, 0].map(|s| C[(v >> s) as usize & 63] as char)
                        })
                        .collect();
                    format!("<Block Hash=\"{}=\"/>", &text[..43])
                })
                .collect()
        };
        let big = vec![7u8; BLOCK + 5];
        let map = format!(
            "<BlockMap HashMethod=\"http://www.w3.org/2001/04/xmlenc#sha256\"><File Name=\"a b\\gross.bin\" Size=\"{}\">{}</File><File Name=\"leer\" Size=\"0\"/></BlockMap>",
            big.len(),
            sums(&big)
        );
        let build = |files: &[(&str, &[u8], bool)]| crate::zip::build(&[files, &[("AppxBlockMap.xml", map.as_bytes(), true)]].concat());
        let good = build(&[("a%20b/gross.bin", &big, true), ("leer", b"", false)]);
        assert_eq!(unpack(&Zip::open(&good).unwrap(), &d), Ok(big.len() as u64));
        assert_eq!(std::fs::read(d.join("a b/gross.bin")).unwrap(), big);
        let mut other = big.clone();
        other[BLOCK] ^= 1;
        for bad in [
            build(&[("a%20b/gross.bin", &other, true), ("leer", b"", false)]),
            build(&[("a%20b/gross.bin", &big, true)]),
            build(&[("a%20b/gross.bin", &big, true), ("leer", b"", false), ("fremd", b"x", false)]),
            build(&[("a%20b/gross.bin", &big, true), ("%2e%2e/leer", b"", false)]),
        ] {
            assert!(unpack(&Zip::open(&bad).unwrap(), &d).is_err());
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn picks_our_architecture_from_a_bundle() {
        let x = r#"<Bundle><Packages><b4:Package Type="application" Architecture="arm64" FileName="a.msix"/>
            <Package Type="application" Architecture="x86" FileName="b.msix"/><Package Type="application" Architecture="x64" FileName="c.msix"/>
            <Package Type="resource" ResourceId="de" FileName="d.msix"/></Packages></Bundle>"#;
        assert_eq!(from_bundle(x).as_deref(), Some("c.msix"));
        assert_eq!(from_bundle(&x.replace("x64", "arm").replace("x86", "arm")), None);
    }
}
