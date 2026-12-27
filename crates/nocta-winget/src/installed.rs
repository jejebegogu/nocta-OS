//! Was nocta-winget installiert hat: welcher Eintrag unter „Programme und Features“ und welcher
//! Starter zu einem Paket gehören. Beides verrät kein Manifest, deshalb vergleicht nocta-winget
//! den Stand vor und nach dem Installer und merkt sich das Ergebnis je Paket als JSON-Datei.

use crate::{Manifest, Result};
use nocta_i18n::tf;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Seek};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// Erfolg laut Windows Installer: fertig, Neustart eingeleitet, Neustart nötig
pub fn is_success(code: i32) -> bool {
    matches!(code, 0 | 1641 | 3010)
}

/// Windows-Programm über nocta-run ausführen und den vollen Exitcode liefern. Linux reicht nur
/// 8 Bit weiter (aus 3010 würde 194), nocta-run legt den ganzen Wert deshalb in der Datei ab,
/// deren Deskriptor in NOCTA_PE_EXIT_FD steht. Ausgaben gehen auf stderr, damit stdout (JSON
/// fürs App-Center) sauber bleibt.
pub fn run_windows(c: &mut Command) -> Result<i32> {
    let to_err = std::io::stderr().as_fd().try_clone_to_owned().map_err(|e| e.to_string())?;
    let path = std::env::temp_dir().join(format!("nocta-winget-{}.code", std::process::id()));
    let mut file =
        std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let _ = std::fs::remove_file(&path);
    let fd = file.as_raw_fd();
    c.stdout(std::process::Stdio::from(to_err)).env("NOCTA_PE_EXIT_FD", fd.to_string());
    // SAFETY: fcntl ist async-signal-sicher; `file` lebt länger als das Kind startet
    unsafe {
        c.pre_exec(move || {
            libc::fcntl(fd, libc::F_SETFD, 0);
            Ok(())
        });
    }
    let st = c.status().map_err(|e| format!("{}: {e}", c.get_program().to_string_lossy()))?;
    let mut full = [0u8; 4];
    let told = file.rewind().and_then(|_| file.read_exact(&mut full)).is_ok();
    Ok(if told { i32::from_le_bytes(full) } else { st.code().unwrap_or(-1) })
}

fn data_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
        home.join(".local/share")
    })
}

/// Eintrag unter „Programme und Features“ (`nocta-run --programs`)
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub key: String,
    code: String,
    pub name: String,
    version: String,
    uninstall: Option<String>,
    quiet: Option<String>,
    msi: bool,
    hidden: bool,
}

fn programs(nocta_run: &Path) -> Result<Vec<Program>> {
    let out = Command::new(nocta_run).arg("--programs").output().map_err(|e| format!("{}: {e}", nocta_run.display()))?;
    let v: Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| tf!("Liste der Windows-Programme unlesbar: {e}", "List of Windows programs not readable: {e}"))?;
    let text = |p: &Value, k: &str| p[k].as_str().map(String::from);
    let one = |p: &Value| Program {
        key: text(p, "key").unwrap_or_default(),
        code: text(p, "code").unwrap_or_default(),
        name: text(p, "name").unwrap_or_default(),
        version: text(p, "version").unwrap_or_default(),
        uninstall: text(p, "uninstall"),
        quiet: text(p, "quiet"),
        msi: p["msi"] == true,
        hidden: p["hidden"] == true,
    };
    Ok(v.as_array().map(|a| a.iter().map(one).collect()).unwrap_or_default())
}

/// Stand der Windows-Programme und ihrer Starter-Einträge
pub struct Snapshot {
    pub programs: Vec<Program>,
    /// Desktop-Datei und ihr Inhalt
    pub launchers: BTreeMap<PathBuf, String>,
}

impl Snapshot {
    pub fn take(nocta_run: &Path) -> Result<Snapshot> {
        let mut launchers = BTreeMap::new();
        for e in std::fs::read_dir(data_home().join("applications")).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("nocta-win-") && name.ends_with(".desktop") {
                launchers.insert(e.path(), std::fs::read_to_string(e.path()).unwrap_or_default());
            }
        }
        Ok(Snapshot { programs: programs(nocta_run)?, launchers })
    }
}

/// Installiertes Paket
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub id: String,
    pub name: String,
    pub version: String,
    /// Installer-Art laut Manifest
    pub kind: String,
    /// Eintrag unter „Programme und Features“, falls der Installer einen angelegt hat
    pub key: Option<String>,
    pub desktop: Option<String>,
}

impl Record {
    /// Startbefehl aus dem Starter-Eintrag
    pub fn exec(&self) -> Option<String> {
        let text = std::fs::read_to_string(self.desktop.as_ref()?).ok()?;
        let line = text.lines().find_map(|l| l.strip_prefix("Exec="))?;
        // Der Schlüsselwert maskiert den Rückstrich noch einmal
        Some(line.replace("\\\\", "\\"))
    }
}

/// Wie gut passt ein Name aus Windows zum Namen im Manifest? Kleiner ist besser.
fn distance(have: &str, want: &str) -> u32 {
    let (have, want) = (have.to_lowercase(), want.to_lowercase());
    if have == want {
        0
    } else if have.starts_with(&want) || want.starts_with(&have) {
        1
    } else if have.contains(&want) || want.contains(&have) {
        2
    } else {
        3
    }
}

/// Starter, die nicht das Programm selbst öffnen
fn is_side_entry(name: &str) -> bool {
    let n = name.to_lowercase();
    ["uninstall", "deinstall", "entfernen", "remove ", "readme", "liesmich", "help", "hilfe", "manual", "website", "release notes"]
        .iter()
        .any(|w| n.contains(w))
}

/// Verknüpfung auf Hilfe, Ordner oder Internetseite (Inno Setup: `isfaq.url`) statt auf ein Programm
fn is_document(line: &str) -> bool {
    line.starts_with("Exec=xdg-open ")
}

/// Aus dem Vergleich vorher/nachher bestimmen, was zu dem Paket gehört
pub fn record(m: &Manifest, kind: &str, before: &Snapshot, after: &Snapshot) -> Record {
    let name = m.name.clone().unwrap_or_else(|| m.id.clone());
    let fresh = |p: &&Program| !before.programs.contains(p);
    // Erneute Installation derselben Version ändert nichts: dann zählt nur der genaue Name
    let program = after
        .programs
        .iter()
        .filter(|p| !p.hidden && !p.name.is_empty())
        .filter(|p| fresh(p) || distance(&p.name, &name) == 0)
        .min_by_key(|p| (!fresh(p), distance(&p.name, &name)));
    let label = |text: &str| text.lines().find_map(|l| l.strip_prefix("Name=")).unwrap_or("").to_string();
    let launcher = after
        .launchers
        .iter()
        .map(|(path, text)| (path, label(text), before.launchers.get(path) != Some(text)))
        .filter(|(path, _, _)| !after.launchers[*path].lines().any(is_document))
        .filter(|(_, n, fresh)| !is_side_entry(n) && (*fresh || distance(n, &name) == 0))
        .min_by_key(|(_, n, fresh)| (!fresh, distance(n, &name), n.len()));
    Record {
        id: m.id.clone(),
        name,
        version: m.version.clone(),
        kind: kind.to_string(),
        key: program.map(|p| p.key.clone()),
        desktop: launcher.map(|(p, _, _)| p.to_string_lossy().into_owned()),
    }
}

impl Record {
    /// Bei einer Reparatur ändert der Installer womöglich nichts, dann ist kein Eintrag neu. Was beim
    /// ersten Mal gefunden wurde und noch da ist, gilt weiter.
    pub fn or_known(mut self, old: Option<Record>, after: &Snapshot) -> Record {
        let Some(old) = old else { return self };
        self.key = self.key.or(old.key.filter(|k| after.programs.iter().any(|p| p.key.eq_ignore_ascii_case(k))));
        self.desktop = self.desktop.or(old.desktop.filter(|d| after.launchers.contains_key(Path::new(d))));
        self
    }
}

/// Ablage der installierten Pakete, eine Datei je Kennung
pub struct Store {
    pub dir: PathBuf,
}
impl Default for Store {
    fn default() -> Store {
        Store { dir: data_home().join("nocta/winget") }
    }
}
impl Store {
    fn file(&self, id: &str) -> PathBuf {
        let safe: String = id.to_lowercase().chars().map(|c| if c.is_alphanumeric() || ".-_+".contains(c) { c } else { '_' }).collect();
        self.dir.join(format!("{safe}.json"))
    }
    pub fn save(&self, r: &Record) -> Result<()> {
        let v = json!({"id": r.id, "name": r.name, "version": r.version, "kind": r.kind, "key": r.key, "desktop": r.desktop});
        let file = self.file(&r.id);
        std::fs::create_dir_all(&self.dir)
            .and_then(|_| std::fs::write(&file, format!("{v:#}\n")))
            .map_err(|e| format!("{}: {e}", file.display()))
    }
    fn load(path: &Path) -> Option<Record> {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
        let text = |k: &str| v[k].as_str().map(String::from);
        Some(Record {
            id: text("id")?,
            name: text("name")?,
            version: text("version").unwrap_or_default(),
            kind: text("kind").unwrap_or_default(),
            key: text("key"),
            // Der Starter kann inzwischen von Hand gelöscht sein
            desktop: text("desktop").filter(|d| Path::new(d).exists()),
        })
    }
    pub fn all(&self) -> Vec<Record> {
        let mut v: Vec<Record> =
            std::fs::read_dir(&self.dir).into_iter().flatten().flatten().filter_map(|e| Store::load(&e.path())).collect();
        v.sort_by(|a, b| a.id.cmp(&b.id));
        v
    }
    pub fn find(&self, id: &str) -> Result<Record> {
        Store::load(&self.file(id))
            .ok_or_else(|| tf!("{id} wurde nicht über nocta-winget installiert", "{id} was not installed through nocta-winget"))
    }
    pub fn remove(&self, r: &Record) -> Result<()> {
        std::fs::remove_file(self.file(&r.id)).map_err(|e| e.to_string())
    }
}

/// Windows-Befehl für die stille Deinstallation
pub fn uninstall_command(p: &Program, kind: &str) -> Result<String> {
    if p.msi {
        return Ok(format!("msiexec.exe /x {} /qn /norestart", p.code));
    }
    if let Some(q) = &p.quiet {
        return Ok(q.clone());
    }
    let base =
        p.uninstall.as_ref().ok_or_else(|| tf!("{} hat keinen Befehl zum Entfernen hinterlegt", "{} has no uninstall command", p.name))?;
    match kind {
        "inno" => Ok(format!("{base} /VERYSILENT /SUPPRESSMSGBOXES /NORESTART")),
        "nullsoft" => Ok(format!("{base} /S")),
        _ => Err(tf!(
            "{} lässt sich nicht still entfernen, bitte über das Startmenü des Programms deinstallieren",
            "{} can't be removed silently, please uninstall it through the program's start menu",
            p.name
        )),
    }
}

/// Paket still entfernen und warten, bis sein Eintrag verschwunden ist
pub fn uninstall(nocta_run: &Path, r: &Record, mut progress: impl FnMut(f64)) -> Result<()> {
    let key = r.key.as_ref().ok_or_else(|| {
        tf!(
            "{} hat bei der Installation keinen Eintrag zum Entfernen angelegt",
            "{} didn't create an uninstall entry when it was installed",
            r.name
        )
    })?;
    let entry = || -> Result<Option<Program>> { Ok(programs(nocta_run)?.into_iter().find(|p| p.key.eq_ignore_ascii_case(key))) };
    // Schon auf anderem Weg entfernt: nichts mehr zu tun
    let Some(p) = entry()? else { return Ok(()) };
    let line = uninstall_command(&p, &r.kind)?;
    let code = run_windows(Command::new(nocta_run).arg("--command").arg(&line))?;
    if !is_success(code) {
        return Err(tf!("Entfernen endete mit Code {code} (Aufruf: {line})", "Removing ended with code {code} (command: {line})"));
    }
    // NSIS kopiert sein Entfernungsprogramm nach Temp und arbeitet dort weiter, während der
    // gestartete Prozess schon beendet ist
    let start = Instant::now();
    while entry()?.is_some() {
        let waited = start.elapsed().as_secs_f64();
        if waited > 120.0 {
            return Err(tf!(
                "{} ist nach zwei Minuten immer noch eingetragen (Aufruf: {line})",
                "{} is still registered after two minutes (command: {line})",
                r.name
            ));
        }
        progress(0.3 + 0.6 * waited / 120.0);
        std::thread::sleep(Duration::from_millis(500));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(key: &str, name: &str) -> Program {
        let s = String::from;
        let uninstall = Some(s("\"C:\\X\\unins000.exe\""));
        Program { key: s(key), code: s("{C}"), name: s(name), version: s("1"), uninstall, quiet: None, msi: false, hidden: false }
    }
    fn state(programs: &[Program], launchers: &[(&str, &str)]) -> Snapshot {
        let launchers = launchers.iter().map(|(p, n)| (PathBuf::from(p), format!("[Desktop Entry]\nName={n}\nExec=x\n"))).collect();
        Snapshot { programs: programs.to_vec(), launchers }
    }

    #[test]
    fn finds_entry_and_launcher() {
        let m = Manifest { id: "A.Editor".into(), version: "2".into(), name: Some("Editor".into()), ..Default::default() };
        let before = state(&[program("HKCU\\alt", "Altes")], &[("/a/alt.desktop", "Altes")]);
        let after = state(
            &[program("HKCU\\alt", "Altes"), program("HKLM\\lauf", "Laufzeit"), program("HKLM\\ed", "Editor 2.0 (x64)")],
            &[
                ("/a/alt.desktop", "Altes"),
                ("/a/1.desktop", "Uninstall Editor"),
                ("/a/2.desktop", "Editor 2.0"),
                ("/a/3.desktop", "Zubehör"),
            ],
        );
        let r = record(&m, "inno", &before, &after);
        assert_eq!(r.key.as_deref(), Some("HKLM\\ed"));
        assert_eq!(r.desktop.as_deref(), Some("/a/2.desktop"));
        // Näher am Namen, öffnet aber nur eine Seite
        let mut linked = Snapshot { programs: after.programs.clone(), launchers: after.launchers.clone() };
        linked.launchers.insert("/a/4.desktop".into(), "[Desktop Entry]\nName=Editor\nExec=xdg-open \"/x/faq.url\"\n".into());
        assert_eq!(record(&m, "inno", &before, &linked).desktop.as_deref(), Some("/a/2.desktop"));
        // Reparatur: nichts ist neu, die Einträge der ersten Installation bleiben
        let first = record(&m, "inno", &before, &after);
        assert_eq!(record(&m, "inno", &after, &after).or_known(Some(first.clone()), &after), first);
        assert_eq!(record(&m, "inno", &before, &before).or_known(Some(first), &before).key, None);
        // Nichts Neues und kein genau passender Name: lieber nichts als ein fremdes Programm
        let r = record(&m, "inno", &after, &after);
        assert_eq!((r.key, r.desktop), (None, None));
    }

    #[test]
    fn silent_uninstall() {
        let mut p = program("k", "X");
        assert!(uninstall_command(&p, "inno").unwrap().starts_with("\"C:\\X\\unins000.exe\" /VERYSILENT"));
        assert!(uninstall_command(&p, "nullsoft").unwrap().ends_with(" /S"));
        assert!(uninstall_command(&p, "exe").is_err());
        p.quiet = Some("weg.exe /q".into());
        assert_eq!(uninstall_command(&p, "exe").unwrap(), "weg.exe /q");
        p.msi = true;
        assert_eq!(uninstall_command(&p, "exe").unwrap(), "msiexec.exe /x {C} /qn /norestart");
    }

    #[test]
    fn full_exit_code_or_the_short_one() {
        let sh = |script: &str| run_windows(Command::new("sh").args(["-c", script])).unwrap();
        assert_eq!(sh("printf '\\302\\013\\0\\0' >/proc/self/fd/$NOCTA_PE_EXIT_FD; exit 194"), 3010);
        assert_eq!(sh("exit 5"), 5);
    }
}
