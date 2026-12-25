//! Installationspakete der Bauart Squirrel (Claude, Discord, viele andere Electron-Programme).
//!
//! `Setup.exe` trägt ein ZIP mit einem NuGet-Paket und einem Einrichter, der .NET braucht. Nocta liest das
//! Paket selbst und richtet es genauso ein: `%LocalAppData%\<Id>\app-<Version>`, daneben ein kleiner
//! Starter, Verknüpfungen und der Eintrag unter „Programme und Features“. An die Stelle von
//! `Update.exe` tritt ein eingebautes Programm (`builtin`), denn die Programme rufen es selbst auf, um
//! Verknüpfungen anzulegen oder sich neu zu starten.
//!
//! Quellen: Dokumentation von Squirrel.Windows (docs/using: install-process, update-process,
//! custom-squirrel-events, squirrel-command-line) und die NuGet-Beschreibung von .nuspec.

use crate::pe::PeFile;
use crate::win::{advapi32, paths, process, shell32, shelllink, user32, version};
use crate::zip::Zip;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Merkzettel im Programmordner: Er zeigt auch, dass Nocta den Ordner angelegt hat
const NOTE: &str = "nocta-squirrel.json";
/// So lange dürfen Programme an einem Installationsereignis arbeiten
const EVENT_TIME: Duration = Duration::from_secs(30);

/// Paket aus einem Squirrel-Setup, sonst `None`
pub fn package<'a>(pe: &PeFile<'a>) -> Option<&'a [u8]> {
    let d = crate::icon::named_resource(pe, "DATA", 131)?;
    let names = Zip::open(d).ok()?.entries;
    let any = |f: &dyn Fn(&str) -> bool| names.iter().any(|e| f(&e.name.to_lowercase()));
    (any(&|n| n == "releases") && any(&|n| n.ends_with(".nupkg"))).then_some(d)
}

/// `Setup.exe [--silent]`
pub fn setup(data: &[u8], args: &[String]) -> i32 {
    let silent = args.iter().any(|a| matches!(a.as_str(), "--silent" | "-s" | "/s" | "/S"));
    match install(data, silent) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("nocta-pe: Installation fehlgeschlagen: {e}");
            if !silent {
                user32::message(&e, nocta_i18n::pick("Installation fehlgeschlagen", "Installation failed"), 0x10);
            }
            1
        }
    }
}

// ---- Angaben zum Paket -------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default)]
struct Meta {
    id: String,
    version: String,
    title: String,
    authors: String,
}

/// Wird Teil von Pfaden und Registry-Schlüsseln: nur Buchstaben, Ziffern, Punkt, Strich
fn plain(s: &str) -> bool {
    !s.is_empty() && !s.starts_with('.') && s.chars().all(|c| c.is_alphanumeric() || "._-+".contains(c))
}

fn meta(nuspec: &str) -> Result<Meta, String> {
    let get = |tag: &str| {
        let (_, rest) = nuspec.split_once(&format!("<{tag}>"))?;
        let t = rest.split_once(&format!("</{tag}>"))?.0.trim();
        Some(t.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&"))
    };
    let (id, version) = (get("id").unwrap_or_default(), get("version").unwrap_or_default());
    if !plain(&id) || !plain(&version) {
        return Err(nocta_i18n::pick(
            "Das Paket nennt keinen brauchbaren Namen oder keine Version.",
            "The package gives no usable name or no version.",
        )
        .into());
    }
    Ok(Meta { title: get("title").unwrap_or_else(|| id.clone()), authors: get("authors").unwrap_or_default(), id, version })
}

/// Vergleichbare Form einer Version: Zahlen, dann „fertig“ vor „Vorabversion“
fn order(v: &str) -> (Vec<u64>, bool, String) {
    let v = v.split('+').next().unwrap_or(v);
    let (num, pre) = v.split_once('-').unwrap_or((v, ""));
    (num.split('.').map(|n| n.parse().unwrap_or(0)).collect(), pre.is_empty(), pre.to_lowercase())
}

/// Zeilen der Datei RELEASES: SHA1, Dateiname, Größe
fn releases(text: &str) -> Vec<(String, String, u64)> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|l| {
            let mut p = l.split_whitespace();
            Some((p.next()?.to_lowercase(), p.next()?.to_string(), p.next()?.parse().ok()?))
        })
        .collect()
}

fn sha1(d: &[u8]) -> String {
    use sha1::Digest;
    sha1::Sha1::digest(d).iter().map(|b| format!("{b:02x}")).collect()
}

/// Pfad eines Eintrags unterhalb von `lib/<Framework>/`; `None` für alles andere
fn inner_path(name: &str) -> Result<Option<String>, String> {
    // NuGet schreibt Namen als URI
    let b = name.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| name.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    let name = String::from_utf8_lossy(&out).replace('\\', "/");
    let mut parts = name.split('/');
    if !parts.next().is_some_and(|p| p.eq_ignore_ascii_case("lib")) || parts.next().is_none() {
        return Ok(None);
    }
    let rest: Vec<&str> = parts.collect();
    if rest.last().is_none_or(|l| l.is_empty()) {
        return Ok(None); // Ordner
    }
    if rest.iter().any(|p| matches!(*p, "" | "." | "..") || p.contains([':', '\0'])) {
        return Err(nocta_i18n::tf!("Das Paket enthält einen unerlaubten Pfad: {name}", "The package contains a forbidden path: {name}"));
    }
    Ok(Some(rest.join("/")))
}

// ---- Einrichten --------------------------------------------------------------------------------

fn install(data: &[u8], silent: bool) -> Result<(), String> {
    let outer = Zip::open(data)?;
    let file = |name: &str| {
        outer
            .entries
            .iter()
            .find(|e| e.name.eq_ignore_ascii_case(name))
            .ok_or(nocta_i18n::tf!("{name} fehlt im Paket", "{name} is missing from the package"))
    };
    let list = releases(&String::from_utf8_lossy(&outer.unpack(file("RELEASES")?)?));
    // Setups enthalten genau ein volles Paket; Unterschiede (-delta) braucht nur die Aktualisierung
    let (sum, name, size) = list
        .iter()
        .filter(|r| r.1.to_lowercase().ends_with(".nupkg") && !r.1.to_lowercase().ends_with("-delta.nupkg"))
        .rfind(|r| file(&r.1).is_ok())
        .ok_or(nocta_i18n::pick("Das Setup enthält kein vollständiges Paket.", "The setup does not contain a complete package."))?;
    let pack = outer.unpack(file(name)?)?;
    if pack.len() as u64 != *size || sha1(&pack) != *sum {
        return Err(nocta_i18n::pick(
            "Das Paket ist beschädigt (Prüfsumme stimmt nicht). Bitte neu herunterladen.",
            "The package is damaged (wrong checksum). Please download it again.",
        )
        .into());
    }
    let zip = Zip::open(&pack)?;
    let spec = zip.entries.iter().find(|e| !e.name.contains('/') && e.name.to_lowercase().ends_with(".nuspec"));
    let m = meta(&String::from_utf8_lossy(&zip.unpack(spec.ok_or(nocta_i18n::pick(
        "Die Beschreibung (.nuspec) fehlt im Paket.",
        "The description (.nuspec) is missing from the package.",
    ))?)?))?;

    let local = shell32::csidl_path(0x1C).ok_or(nocta_i18n::pick("AppData\\Local fehlt", "AppData\\Local is missing"))?;
    let root = Root::at(format!("{local}\\{}", m.id))?;
    let before = root.versions();
    unpack(&zip, &root, &m).map_err(|e| {
        let _ = std::fs::remove_dir_all(root.unix.join("app.neu"));
        e
    })?;
    let io = |e: std::io::Error| format!("{}: {e}", root.win);
    std::fs::write(root.unix.join("Update.exe"), crate::builtin::stub("squirrel")).map_err(io)?;
    std::fs::create_dir_all(root.unix.join("packages")).map_err(io)?;
    std::fs::write(root.unix.join("packages/RELEASES"), format!("{} {name} {size}\n", sum.to_uppercase())).map_err(io)?;
    let note = json!({ "id": m.id, "version": m.version, "title": m.title, "authors": m.authors });
    std::fs::write(root.unix.join(NOTE), note.to_string()).map_err(io)?;
    register(&root, &m)?;

    let old = before.iter().rev().find(|v| **v != m.version);
    if let Some(v) = old {
        root.event("obsolete", v);
    }
    let updated = !before.is_empty();
    if !root.event(if updated { "updated" } else { "install" }, &m.version) {
        // Programme, die keine Ereignisse kennen, bekommen ihre Verknüpfungen von uns
        for exe in root.programs(&m.version) {
            root.shortcut(&exe, &LOCATIONS)?;
        }
    }
    // Wie Squirrel die vorige Version für laufende Programme behalten, ältere wegräumen
    for v in before.iter().filter(|v| **v != m.version && Some(*v) != old) {
        let _ = std::fs::remove_dir_all(root.app(v));
    }
    if !silent {
        for exe in root.aware(&m.version) {
            root.start(&m.version, &exe, if updated { "" } else { "--squirrel-firstrun" }, None);
        }
    }
    Ok(())
}

fn unpack(zip: &Zip, root: &Root, m: &Meta) -> Result<(), String> {
    let io = |p: &Path, e: std::io::Error| format!("{}: {e}", paths::to_windows(p));
    let new = root.unix.join("app.neu");
    if new.exists() {
        std::fs::remove_dir_all(&new).map_err(|e| io(&new, e))?;
    }
    let mut count = 0;
    for e in &zip.entries {
        let Some(rel) = inner_path(&e.name)? else { continue };
        // Der Starter gehört eine Ebene höher und heißt dort wie das Programm
        let to = match rel.strip_suffix("_ExecutionStub.exe").filter(|s| !s.contains('/')) {
            Some(base) => root.unix.join(format!("{base}.exe")),
            None => new.join(&rel),
        };
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d).map_err(|e| io(d, e))?;
        }
        std::fs::write(&to, zip.unpack(e)?).map_err(|e| io(&to, e))?;
        count += 1;
    }
    if count == 0 {
        return Err(nocta_i18n::pick("Das Paket enthält kein Programm.", "The package contains no program.").into());
    }
    let app = root.app(&m.version);
    if app.exists() {
        std::fs::remove_dir_all(&app).map_err(|e| io(&app, e))?;
    }
    std::fs::rename(&new, &app).map_err(|e| io(&app, e))
}

fn uninstall_key(id: &str) -> String {
    format!("{}\\{id}", crate::programs::UNINSTALL)
}

fn register(root: &Root, m: &Meta) -> Result<(), String> {
    let size: u64 = tree_size(&root.app(&m.version));
    let update = format!("\"{}\\Update.exe\" --uninstall", root.win);
    let icon = root.programs(&m.version).first().map_or(String::new(), |e| format!("{}\\app-{}\\{e}", root.win, m.version));
    let key = uninstall_key(&m.id);
    advapi32::edit(|reg| {
        for (n, v) in [
            ("DisplayName", &m.title),
            ("DisplayVersion", &m.version),
            ("Publisher", &m.authors),
            ("DisplayIcon", &icon),
            ("InstallLocation", &root.win),
            ("InstallDate", &today()),
            ("UninstallString", &update),
            ("QuietUninstallString", &format!("{update} -s")),
        ] {
            reg.set(false, &key, n, 1, advapi32::sz(v));
        }
        for (n, v) in [("EstimatedSize", (size / 1024) as u32), ("NoModify", 1), ("NoRepair", 1), ("Language", 0x409)] {
            reg.set(false, &key, n, 4, v.to_le_bytes().to_vec());
        }
    })
    .map_err(|e| nocta_i18n::tf!("Registry: Fehler {e}", "Registry: error {e}"))
}

fn today() -> String {
    // SAFETY: localtime_r schreibt in die eigene Struktur
    let t = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut t);
        t
    };
    format!("{:04}{:02}{:02}", t.tm_year + 1900, t.tm_mon + 1, t.tm_mday)
}

fn tree_size(d: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(d) else { return 0 };
    rd.flatten().map(|e| e.metadata().map_or(0, |m| if m.is_dir() { tree_size(&e.path()) } else { m.len() })).sum()
}

// ---- Eingerichtetes Programm -------------------------------------------------------------------

/// Orte für Verknüpfungen: Name bei Squirrel, CSIDL
const LOCATIONS: [(&str, u32); 2] = [("desktop", 0x10), ("startmenu", 0x02)];

struct Root {
    win: String,
    unix: PathBuf,
}

impl Root {
    fn at(win: String) -> Result<Root, String> {
        let unix = paths::to_unix(&win).map_err(|_| nocta_i18n::tf!("{win}: Laufwerk fehlt", "{win}: drive is missing"))?;
        std::fs::create_dir_all(&unix).map_err(|e| format!("{win}: {e}"))?;
        Ok(Root { win, unix })
    }
    fn app(&self, version: &str) -> PathBuf {
        self.unix.join(format!("app-{version}"))
    }
    /// Eingerichtete Versionen, die neueste zuletzt
    fn versions(&self) -> Vec<String> {
        let Ok(rd) = std::fs::read_dir(&self.unix) else { return Vec::new() };
        let mut v: Vec<String> = rd
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().to_string_lossy().strip_prefix("app-").map(String::from))
            .collect();
        v.sort_by_key(|v| order(v));
        v
    }
    fn note(&self) -> Option<Value> {
        serde_json::from_slice(&std::fs::read(self.unix.join(NOTE)).ok()?).ok()
    }
    /// EXE-Dateien direkt im Programmordner
    fn programs(&self, version: &str) -> Vec<String> {
        let Ok(rd) = std::fs::read_dir(self.app(version)) else { return Vec::new() };
        let mut v: Vec<String> = rd
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| {
                let l = n.to_lowercase();
                l.ends_with(".exe") && !matches!(l.as_str(), "squirrel.exe" | "update.exe" | "createdump.exe")
            })
            .collect();
        v.sort();
        v
    }
    /// Programme, die Installationsereignisse verstehen (Eintrag SquirrelAwareVersion)
    fn aware(&self, version: &str) -> Vec<String> {
        let known = |n: &String| {
            let Ok(d) = std::fs::read(self.app(version).join(n)) else { return false };
            let word: Vec<u8> = "SquirrelAwareVersion".encode_utf16().flat_map(u16::to_le_bytes).collect();
            version::version_resource(&d).is_ok_and(|v| v.windows(word.len()).any(|w| w == word))
                || crate::icon::manifest(&d).is_some_and(|m| m.to_lowercase().contains("squirrelawareversion"))
        };
        self.programs(version).into_iter().filter(known).collect()
    }
    /// Ereignis an die Programme schicken; `false`: keines versteht welche
    fn event(&self, what: &str, version: &str) -> bool {
        let list = self.aware(version);
        for exe in &list {
            self.start(version, exe, &format!("--squirrel-{what} {version}"), Some(EVENT_TIME));
        }
        !list.is_empty()
    }
    fn start(&self, version: &str, exe: &str, args: &str, wait: Option<Duration>) -> Option<u32> {
        let dir = format!("{}\\app-{version}", self.win);
        let r = process::run_for(format!("\"{dir}\\{exe}\" {args}").trim_end(), Some(&dir), wait);
        if r.is_none() {
            eprintln!("nocta-pe: {exe} {args} ließ sich nicht starten oder wurde nicht fertig");
        }
        r
    }

    /// Verknüpfungsdatei zu einem Programm an einem Ort
    fn lnk(&self, exe: &str, csidl: u32) -> Option<String> {
        let note = self.note()?;
        let text = |k: &str| note[k].as_str().unwrap_or("").replace(['\\', '/', ':', '*', '?', '"', '<', '>', '|'], "_");
        let stem = exe.trim_end_matches(".exe").trim_end_matches(".EXE");
        let only = self.versions().last().is_none_or(|v| self.programs(v).len() == 1);
        let title = if only || stem.eq_ignore_ascii_case(&text("title")) { text("title") } else { stem.to_string() };
        let dir = shell32::csidl_path(csidl)?;
        Some(match text("authors") {
            a if csidl == 0x02 && !a.is_empty() => format!("{dir}\\{a}\\{title}.lnk"),
            _ => format!("{dir}\\{title}.lnk"),
        })
    }
    fn shortcut(&self, exe: &str, places: &[(&str, u32)]) -> Result<(), String> {
        let version =
            self.versions().pop().ok_or(nocta_i18n::pick("Das Programm ist nicht eingerichtet.", "The program is not set up."))?;
        if !self.app(&version).join(exe).exists() {
            return Err(nocta_i18n::tf!("{exe} gibt es in Version {version} nicht.", "{exe} does not exist in version {version}."));
        }
        // Der Starter findet immer die neueste Version; ohne ihn übernimmt das Update.exe
        let (path, args) = match self.unix.join(exe).exists() {
            true => (format!("{}\\{exe}", self.win), String::new()),
            false => (format!("{}\\Update.exe", self.win), format!("--processStart \"{exe}\"")),
        };
        let link = shelllink::Link {
            path,
            args,
            workdir: format!("{}\\app-{version}", self.win),
            icon: format!("{}\\app-{version}\\{exe}", self.win),
            show: 1,
            ..Default::default()
        };
        for (_, csidl) in places {
            let Some(lnk) = self.lnk(exe, *csidl) else { continue };
            let Ok(file) = paths::to_unix(&lnk) else { continue };
            if let Some(d) = file.parent() {
                std::fs::create_dir_all(d).map_err(|e| format!("{lnk}: {e}"))?;
            }
            std::fs::write(&file, shelllink::encode(&link, 0x20, 0)).map_err(|e| format!("{lnk}: {e}"))?;
            shelllink::sync_desktop_entry(&lnk, &link);
        }
        Ok(())
    }
    fn remove_shortcut(&self, exe: &str, places: &[(&str, u32)]) {
        for file in places.iter().filter_map(|p| self.lnk(exe, p.1)).filter_map(|l| paths::to_unix(&l).ok()) {
            let _ = std::fs::remove_file(&file);
            // Ordner des Herstellers nur, wenn er leer ist
            if let Some(d) = file.parent() {
                let _ = std::fs::remove_dir(d);
            }
        }
        // Die Einträge im Starter räumt nocta-run beim Beenden auf
    }

    fn uninstall(&self) -> Result<(), String> {
        let note =
            self.note().ok_or(nocta_i18n::pick("Diesen Ordner hat Nocta nicht eingerichtet.", "This folder was not set up by Nocta."))?;
        if let Some(v) = self.versions().pop() {
            self.event("uninstall", &v);
            for exe in self.programs(&v) {
                self.remove_shortcut(&exe, &LOCATIONS);
            }
        }
        std::fs::remove_dir_all(&self.unix).map_err(|e| format!("{}: {e}", self.win))?;
        let key = uninstall_key(note["id"].as_str().unwrap_or(""));
        advapi32::edit(|reg| {
            for (n, ..) in reg.values(false, &key) {
                reg.remove_value(false, &key, &n);
            }
            reg.remove_if_empty(false, &key);
        })
        .map_err(|e| nocta_i18n::tf!("Registry: Fehler {e}", "Registry: error {e}"))
    }
}

// ---- Update.exe --------------------------------------------------------------------------------

/// Optionen zerlegen: `--name=wert`, `--name wert`, `-n wert`
fn option(args: &[String], names: &[&str]) -> Option<String> {
    args.iter().enumerate().find_map(|(i, a)| {
        let (n, v) = a.split_once('=').map_or((a.as_str(), None), |(n, v)| (n, Some(v)));
        names.iter().any(|x| n.eq_ignore_ascii_case(x)).then(|| v.map(String::from).or(args.get(i + 1).cloned()).unwrap_or_default())
    })
}

/// Das eingebaute `Update.exe`; `exe` ist seine Datei im Programmordner
pub fn update(exe: &Path, args: &[String]) -> i32 {
    match update_run(exe, args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Update.exe (nocta-pe): {e}");
            -1
        }
    }
}

fn update_run(exe: &Path, args: &[String]) -> Result<i32, String> {
    let exe = exe.canonicalize().map_err(|e| e.to_string())?;
    let unix = exe.parent().ok_or(nocta_i18n::pick("kein Ordner", "no folder"))?.to_path_buf();
    let root = Root { win: paths::to_windows(&unix), unix };
    let places: Vec<(&str, u32)> = match option(args, &["-l", "--shortcut-locations"]) {
        Some(l) => {
            let l = l.to_lowercase();
            LOCATIONS.into_iter().filter(|p| l.split(',').any(|x| x.trim() == p.0)).collect()
        }
        None => LOCATIONS.to_vec(),
    };
    // Nur ein Dateiname, kein Weg aus dem Programmordner heraus
    let name = |n: String| {
        if n.contains(['\\', '/', ':']) {
            Err(nocta_i18n::tf!("{n}: hier zählt nur der Dateiname", "{n}: only the file name counts here"))
        } else {
            Ok(n)
        }
    };
    if let Some(n) = option(args, &["--createShortcut"]) {
        root.shortcut(&name(n)?, &places)?;
    } else if let Some(n) = option(args, &["--removeShortcut"]) {
        root.remove_shortcut(&name(n)?, &places);
    } else if let Some((n, wait)) =
        option(args, &["--processStart"]).map(|n| (n, false)).or_else(|| option(args, &["--processStartAndWait"]).map(|n| (n, true)))
    {
        let v = root.versions().pop().ok_or(nocta_i18n::pick("Das Programm ist nicht eingerichtet.", "The program is not set up."))?;
        let a = option(args, &["-a", "--process-start-args"]).unwrap_or_default();
        let code = root
            .start(&v, &name(n)?, &a, wait.then_some(Duration::MAX))
            .ok_or(nocta_i18n::pick("Start fehlgeschlagen", "Could not start"))?;
        return Ok(code as i32);
    } else if args.iter().any(|a| a == "--uninstall") {
        root.uninstall()?;
    } else if args.iter().any(|a| a == "--updateSelf" || a.starts_with("--updateSelf=")) {
        // Nichts zu tun: Dieses Programm kommt mit Nocta
    } else {
        // --checkForUpdate, --download, --update
        return Err(nocta_i18n::pick(
            "Programme aktualisieren sich in Nocta noch nicht selbst; für eine neue Version bitte deren Installer starten.",
            "Programs cannot update themselves in Nocta yet; please run their installer to get a new version.",
        )
        .into());
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_sort_like_semver() {
        let mut v = vec!["1.10.0", "1.9.3", "1.10.0-beta2", "0.14.10", "2.0"];
        v.sort_by_key(|v| order(v));
        assert_eq!(v, ["0.14.10", "1.9.3", "1.10.0-beta2", "1.10.0", "2.0"]);
    }

    #[test]
    fn package_paths_stay_inside() {
        assert_eq!(inner_path("lib/net45/a%20b/c.dll").unwrap().as_deref(), Some("a b/c.dll"));
        assert_eq!(inner_path("lib/net45/locales/").unwrap(), None);
        assert_eq!(inner_path("package/x").unwrap(), None);
        assert!(inner_path("lib/net45/../../x").is_err());
        assert!(inner_path("lib/net45/%2e%2e/x").is_err());
        assert!(inner_path("lib\\net45\\C:\\x").is_err());
    }

    #[test]
    fn reads_nuspec_and_releases() {
        let m = meta("<package><metadata><id>Probe</id><version>1.2.3</version><title>A &amp; B</title></metadata></package>").unwrap();
        assert_eq!((m.id.as_str(), m.version.as_str(), m.title.as_str()), ("Probe", "1.2.3", "A & B"));
        assert!(meta("<id>..\\x</id><version>1</version>").is_err());
        assert_eq!(releases("\u{feff}AB Probe-1.2.3-full.nupkg 77\r\n"), [("ab".into(), "Probe-1.2.3-full.nupkg".into(), 77)]);
    }

    #[test]
    fn options_in_both_spellings() {
        let a: Vec<String> = ["--createShortcut=x.exe", "-l", "Desktop"].map(String::from).into();
        assert_eq!(option(&a, &["--createShortcut"]).as_deref(), Some("x.exe"));
        assert_eq!(option(&a, &["-l", "--shortcut-locations"]).as_deref(), Some("Desktop"));
        assert_eq!(option(&a, &["--update"]), None);
    }
}
