//! Windows-Installer-Pakete (.msi) installieren, reparieren und entfernen (D-063).
//!
//! Aufgerufen wird das über das eingebaute `msiexec.exe`, über `nocta-run paket.msi` (Doppelklick)
//! und über MsiInstallProduct & Co. in msi.dll. Grenzen stehen in KI-PE-039.

pub mod action;
pub mod cab;
pub mod db;
pub mod expr;
pub mod install;
pub mod journal;
pub mod registered;
pub mod state;

use crate::win::{paths, process, sysinfo, user32};
use install::{Engine, Log, Shared};
use state::{normal_code, Product};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Wie viel die Benutzeroberfläche zeigt (`/q…`)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ui {
    /// `/qn`: nichts
    None,
    /// `/qb`, `/passive`: nur Fehler
    Basic,
    /// Vorgabe: vorher fragen, Ergebnis melden
    Full,
}

impl Ui {
    /// INSTALLUILEVEL, wie die Eigenschaft UILevel sie führt
    pub fn level(self) -> i32 {
        match self {
            Ui::None => 2,
            Ui::Basic => 3,
            Ui::Full => 5,
        }
    }
    pub fn from_level(l: i32) -> Ui {
        match l & 7 {
            2 => Ui::None,
            3 => Ui::Basic,
            _ => Ui::Full,
        }
    }
}

/// Abbruch mit Windows-Fehlercode und verständlichem Text
#[derive(Debug, Clone)]
pub struct Fail {
    pub code: u32,
    pub text: String,
}
impl Fail {
    pub fn new(code: u32, text: String) -> Fail {
        Fail { code, text }
    }
}

const ERROR_INSTALL_USEREXIT: u32 = 1602;
const ERROR_UNKNOWN_PRODUCT: u32 = 1605;
const ERROR_INSTALL_ALREADY_RUNNING: u32 = 1618;
const ERROR_INVALID_COMMAND_LINE: u32 = 1639;
const ERROR_SUCCESS_REBOOT_REQUIRED: u32 = 3010;

#[derive(Debug, Clone, PartialEq)]
pub enum Job {
    /// Paket (Windows- oder Linux-Pfad) oder Produktcode
    Install(String),
    Repair(String),
    Remove(String),
}

#[derive(Debug, Clone)]
pub struct Request {
    pub job: Job,
    pub props: Vec<(String, String)>,
    pub ui: Ui,
    pub log: Option<(String, bool)>,
}

/// Programm starten und (mit `wait`) auf seinen Exitcode warten
pub(crate) fn start(line: &str, cwd: Option<&str>, wait: bool) -> Option<u32> {
    process::run(line, cwd, wait)
}

/// Befehlszeile von msiexec (ohne Programmnamen) lesen
pub fn parse(args: &[String]) -> Result<Request, Fail> {
    let bad = |s: String| Fail::new(ERROR_INVALID_COMMAND_LINE, s);
    let (mut job, mut props, mut ui, mut log) = (None, Vec::new(), Ui::Full, None);
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        let Some(o) = a.strip_prefix(['/', '-']) else {
            // EIGENSCHAFT=Wert
            match a.split_once('=') {
                Some((k, v)) if !k.is_empty() => props.push((k.to_uppercase(), v.trim_matches('"').to_string())),
                _ => return Err(bad(nocta_i18n::tf!("Unbekannte Angabe: {a}", "Unknown option: {a}"))),
            }
            continue;
        };
        let l = o.to_lowercase();
        // Der Pfad darf direkt an der Option kleben: /X{…}
        let mut value = |n: usize| -> Result<String, Fail> {
            if o.len() > n {
                return Ok(o[n..].trim_matches('"').to_string());
            }
            i += 1;
            args.get(i - 1).cloned().ok_or_else(|| bad(nocta_i18n::tf!("Zu {a} fehlt eine Angabe", "{a} needs a value")))
        };
        match l.as_str() {
            "quiet" => ui = Ui::None,
            "passive" => ui = Ui::Basic,
            "norestart" | "promptrestart" | "forcerestart" => {}
            "package" => job = Some(Job::Install(value(7)?)),
            "uninstall" => job = Some(Job::Remove(value(9)?)),
            "log" => log = Some((value(3)?, false)),
            _ if l.starts_with('q') => {
                ui = match l.as_bytes().get(1) {
                    None | Some(b'n') => Ui::None,
                    Some(b'b' | b'r') => Ui::Basic,
                    _ => Ui::Full,
                }
            }
            _ if l.starts_with('l') => {
                // Merkmale wie „*v“ nur zum Teil: „+“ hängt an
                let append = l.contains('+');
                log = Some((value(o.len())?, append));
            }
            _ if l.starts_with('i') => job = Some(Job::Install(value(1)?)),
            _ if l.starts_with('x') => job = Some(Job::Remove(value(1)?)),
            _ if l.starts_with('f') => {
                let end = l[1..].find(|c: char| !"pomsuecdav".contains(c)).map_or(o.len(), |n| n + 1);
                job = Some(Job::Repair(value(end)?));
            }
            _ => return Err(bad(nocta_i18n::tf!("{a} wird nicht unterstützt (KI-PE-039)", "{a} is not supported (KI-PE-039)"))),
        }
    }
    let job = job.ok_or_else(|| bad(nocta_i18n::pick("Benutzung: msiexec /i Paket.msi [/passive | /qn] [/l*v Protokoll] [EIGENSCHAFT=Wert …]\n           msiexec /x Paket.msi | {Produktcode}", "Usage: msiexec /i package.msi [/passive | /qn] [/l*v log] [PROPERTY=value …]\n       msiexec /x package.msi | {product code}").into()))?;
    Ok(Request { job, props, ui, log })
}

/// Linux-Pfad zu einer Paketangabe; Windows-Pfade und (vom Dateimanager) Linux-Pfade gelten
fn package_path(s: &str) -> PathBuf {
    let direct = Path::new(s);
    if direct.is_file() {
        return direct.to_path_buf();
    }
    paths::to_unix(s).unwrap_or_else(|_| direct.to_path_buf())
}

/// Nur eine Installation zur gleichen Zeit
struct Lock(#[allow(dead_code)] std::fs::File);
impl Lock {
    fn take() -> Result<Lock, Fail> {
        use std::os::fd::AsRawFd;
        let dir = crate::win::advapi32::dir();
        let _ = std::fs::create_dir_all(&dir);
        let f = std::fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("msiexec.lock"))
            .map_err(|e| Fail::new(1603, format!("{}: {e}", dir.display())))?;
        // SAFETY: gültiger eigener Deskriptor; die Sperre endet mit ihm
        if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err(Fail::new(
                ERROR_INSTALL_ALREADY_RUNNING,
                nocta_i18n::pick("Es läuft gerade eine andere Installation.", "Another installation is already running.").into(),
            ));
        }
        Ok(Lock(f))
    }
}

/// Auftrag ausführen; Rückgabe ist der Windows-Exitcode (0, 3010 oder ein Fehler)
pub fn run(req: &Request) -> Result<u32, Fail> {
    let _lock = Lock::take()?;
    let log = match &req.log {
        Some((p, append)) => Log::open(&paths::to_unix(p).unwrap_or_default(), *append)
            .map_err(|e| Fail::new(1622, nocta_i18n::tf!("Protokoll {p} nicht schreibbar: {e}", "Log {p} cannot be written: {e}")))?,
        None => Log::default(),
    };
    let shared = Rc::new(RefCell::new(Shared { log, ..Default::default() }));
    let given = |n: &str| req.props.iter().any(|(k, v)| k == n && !v.is_empty());
    let mut props = req.props.clone();
    let what = match &req.job {
        Job::Install(s) | Job::Repair(s) | Job::Remove(s) => s,
    };
    // Angabe als Produktcode: das Paket liegt in unserer Ablage
    let package = match normal_code(what) {
        Some(code) => {
            let p = Product::load(&code).ok_or_else(|| {
                Fail::new(
                    ERROR_UNKNOWN_PRODUCT,
                    nocta_i18n::tf!("Das Produkt {code} ist nicht installiert.", "The product {code} is not installed."),
                )
            })?;
            package_path(&p.package())
        }
        None => package_path(what),
    };
    match &req.job {
        Job::Install(_) => {}
        Job::Repair(_) if !given("REINSTALL") => props.push(("REINSTALL".into(), "ALL".into())),
        Job::Repair(_) => {}
        Job::Remove(_) => props.push(("REMOVE".into(), "ALL".into())),
    }
    let mut engine = Engine::new(&package, props, req.ui, shared.clone())?;
    let code = engine.property_text("ProductCode");
    let present = Product::load(&code);
    match (&req.job, &present) {
        (Job::Remove(_) | Job::Repair(_), None) => {
            return Err(Fail::new(
                ERROR_UNKNOWN_PRODUCT,
                nocta_i18n::tf!("„{}“ ist nicht installiert.", "“{}” is not installed.", engine.name()),
            ))
        }
        // Schon installiert und nichts zu ändern
        (Job::Install(_), Some(p)) if !["REMOVE", "ADDLOCAL", "REINSTALL"].iter().any(|n| given(n)) => {
            if p.package_code != engine.db.summary.package_code {
                let text = nocta_i18n::tf!(
                    "„{}“ ist bereits in einer anderen Fassung installiert. Bitte erst entfernen.",
                    "Another version of “{}” is already installed. Please remove it first.",
                    p.name
                );
                return Err(Fail::new(1638, text));
            }
            return Ok(0);
        }
        _ => {}
    }
    if req.ui == Ui::Full && !confirm(&engine, matches!(req.job, Job::Remove(_))) {
        return Err(Fail::new(ERROR_INSTALL_USEREXIT, nocta_i18n::pick("Abgebrochen.", "Canceled.").into()));
    }
    let done = engine.execute();
    let mut s = shared.borrow_mut();
    match done {
        Ok(()) => {
            s.journal.commit();
            let reboot = s.reboot;
            s.log.line("Fertig.");
            Ok(if reboot { ERROR_SUCCESS_REBOOT_REQUIRED } else { 0 })
        }
        Err(f) => {
            s.journal.rollback();
            s.log.line("Alle Änderungen wurden zurückgenommen.");
            Err(f)
        }
    }
}

fn ask(text: &str, title: &str, typ: u32) -> i32 {
    user32::message(text, title, typ)
}

/// Vorher fragen. Ohne Anzeige (Antwort 0) gilt der Aufruf selbst als Zustimmung.
fn confirm(e: &Engine, remove: bool) -> bool {
    let name = e.name();
    let text = if remove {
        nocta_i18n::tf!("„{name}“ entfernen?", "Remove “{name}”?")
    } else {
        let from = e.property_text("Manufacturer");
        let from = if from.is_empty() {
            String::new()
        } else {
            nocta_i18n::tf!("\nHerausgeber laut Paket: {from}", "\nPublisher according to the package: {from}")
        };
        nocta_i18n::tf!("„{name}“ {} installieren?{from}", "Install “{name}” {}?{from}", e.property_text("ProductVersion"))
    };
    // MB_OKCANCEL | MB_ICONQUESTION
    ask(&text, "Windows Installer", 0x21) != 2
}

/// Eingebautes msiexec.exe
pub fn msiexec(args: &[String]) -> i32 {
    let req = match parse(args) {
        Ok(r) => r,
        Err(f) => {
            eprintln!("msiexec (nocta-pe): {}", f.text);
            return f.code as i32;
        }
    };
    let name = |c: &str| normal_code(c).and_then(|c| Product::load(&c)).map(|p| p.name);
    let title = match &req.job {
        Job::Remove(s) | Job::Repair(s) | Job::Install(s) => name(s).unwrap_or_else(|| "Windows Installer".into()),
    };
    match run(&req) {
        Ok(c) => {
            if req.ui == Ui::Full {
                let text = if matches!(req.job, Job::Remove(_)) {
                    nocta_i18n::pick("Entfernt.", "Removed.")
                } else {
                    nocta_i18n::pick(
                        "Fertig installiert. Du findest es im Starter.",
                        "Installation finished. You can find it in the launcher.",
                    )
                };
                ask(text, &title, 0x40);
            }
            // Starter-Einträge gelöschter Verknüpfungen räumt nocta-run beim Beenden auf
            c as i32
        }
        Err(f) => {
            eprintln!("msiexec (nocta-pe): {}", f.text);
            if req.ui != Ui::None && f.code != ERROR_INSTALL_USEREXIT {
                ask(&f.text, &title, 0x10);
            }
            f.code as i32
        }
    }
}

impl Engine {
    pub fn property_text(&self, name: &str) -> String {
        self.props.get(name).cloned().unwrap_or_default()
    }
}

/// Umgebungsvariablen, die Installer in der Registry hinterlegt haben, in die eigene Umgebung
/// übernehmen. Nur beim Start aus Linux heraus; Kindprozesse erben sie.
pub fn apply_environment() {
    use crate::win::advapi32::edit;
    let read = |machine: bool, key: &str| {
        edit(|e| {
            e.values(machine, key).into_iter().map(|v| v.0).filter_map(|n| Some((e.get_str(machine, key, &n)?, n))).collect::<Vec<_>>()
        })
    };
    let mut path: Option<String> = None;
    for (machine, key) in [(true, install::ENV_MACHINE), (false, install::ENV_USER)] {
        for (value, name) in read(machine, key).unwrap_or_default() {
            let value = sysinfo::expand_env(&value);
            if name.eq_ignore_ascii_case("Path") {
                // Der Benutzerteil hängt am Systemteil
                let base = path.take().or_else(|| (!machine).then(|| sysinfo::expand_env(install::DEFAULT_PATH)));
                path = Some(base.map_or(value.clone(), |b| format!("{b};{value}")));
            } else if !name.contains(['=', '\0']) && !value.contains('\0') && std::env::var_os(&name).is_none() {
                std::env::set_var(name, value);
            }
        }
    }
    if let Some(p) = path.filter(|p| !p.contains('\0')) {
        // Ein Windows-PATH vom Aufrufer gewinnt; der von Linux nützt Windows-Programmen nichts
        if std::env::var("PATH").map_or(true, |old| old.is_empty() || old.starts_with('/')) {
            std::env::set_var("PATH", p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split('|').map(String::from).collect()
    }

    #[test]
    fn command_line() {
        let r = parse(&args("/i|C:\\a b.msi|/passive|/norestart|/l*v|C:\\log.txt|INSTALLFOLDER=D:\\x y|allusers=1")).unwrap();
        assert_eq!((r.job, r.ui, r.log), (Job::Install("C:\\a b.msi".into()), Ui::Basic, Some(("C:\\log.txt".into(), false))));
        assert_eq!(r.props, vec![("INSTALLFOLDER".into(), "D:\\x y".into()), ("ALLUSERS".into(), "1".into())]);
        let r = parse(&args("/X{ABC}|/qn")).unwrap();
        assert_eq!((r.job, r.ui), (Job::Remove("{ABC}".into()), Ui::None));
        assert_eq!(parse(&args("/famus|x.msi")).unwrap().job, Job::Repair("x.msi".into()));
        assert_eq!(parse(&args("/fa{ABC}")).unwrap().job, Job::Repair("{ABC}".into()));
        assert_eq!(parse(&args("/qn")).unwrap_err().code, 1639);
        assert_eq!(parse(&args("/i")).unwrap_err().code, 1639);
        assert_eq!(parse(&args("/a|x.msi")).unwrap_err().code, 1639);
    }
}
