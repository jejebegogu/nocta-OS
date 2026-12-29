//! Stand der Bau-VM dieses PCs (`packaging/pc-bau`, D-151) fürs Widget „Nocta-Bau“ (D-162).
//! Ob sie läuft, sagt systemd. Woran sie baut, schreibt `melden.sh` während des Baus auf ihre serielle
//! Konsole, und die landet hier als Datei. So braucht der PC keine Zugangsdaten für GitHub.

use nocta_i18n::{tf, tr};
use serde_json::Value;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;

const SERVICE: &str = "nocta-bau.service";
const MARK: &str = "NOCTA-LAUF: ";
/// Mehr liest das Widget vom Ende der Konsole nicht; jede Meldung enthält alles
const TAIL: u64 = 256 * 1024;
/// `pc-bau.yml` bricht nach 90 Minuten ab. Ältere Läufe ohne Ende gibt es nicht mehr.
const LONGEST: i64 = 100 * 60;
/// Ab so viel belegter Platte gibt das Widget den Anfang der Konsole frei; Bilder fürs Zuschauerfenster
/// (D-218) lassen sie schnell wachsen
const CONSOLE_MAX: u64 = 64 << 20;
/// So viel vom Ende bleibt immer
const CONSOLE_KEEP: u64 = 8 << 20;
/// Schritte, wie `.github/actions/abbild-bauen` sie meldet
pub const STEPS: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Vm {
    /// Noch nicht nachgesehen
    #[default]
    Unread,
    /// Kein Dienst: auf diesem PC nicht eingerichtet
    Missing,
    /// systemd antwortet nicht
    Unknown,
    Off,
    Starting,
    On,
    Stopping,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    Good,
    Bad,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub title: String,
    pub sha: String,
    /// Test eines Zweigs statt eines Updates, hat keine Schritte
    pub test: bool,
    /// Laufender Schritt, 1 bis [`STEPS`]
    pub step: usize,
    pub start: i64,
    /// Zeit der letzten Meldung
    pub at: i64,
    pub run: u64,
    pub end: Option<End>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub vm: Vm,
    pub job: Option<Job>,
    /// Ein offenes Spiel hat sie angehalten (`/usr/lib/nocta/bau-pause`, D-203)
    pub game: bool,
}

fn game_mark() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(|d| Path::new(&d).join("nocta-bau-spiel"))
}

fn game_setting() -> Option<PathBuf> {
    let dir =
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| Some(Path::new(&std::env::var_os("HOME")?).join(".config")))?;
    Some(dir.join("nocta/bau-spielpause"))
}

/// Pausiert die VM von selbst, solange ein Spiel offen ist?
pub fn game_pause() -> bool {
    game_setting().and_then(|p| std::fs::read_to_string(p).ok()).is_none_or(|s| s.trim() != "aus")
}

pub fn set_game_pause(on: bool) {
    let Some(p) = game_setting() else { return };
    if let Err(e) = crate::write_atomic(&p, if on { "an\n" } else { "aus\n" }) {
        eprintln!("nocta: Spielpause der Bau-VM nicht gespeichert: {e}");
        return;
    }
    // Gerade wegen eines Spiels aus: gleich wieder starten
    if !on && game_mark().is_some_and(|m| m.exists()) {
        switch(true);
    }
}

/// Was das Widget zeigt
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show<'a> {
    Building(&'a Job),
    /// Läuft und wartet, dazu der letzte Bau seit dem Start der VM
    Idle(Option<&'a Job>),
    Vm(Vm),
}

fn unit() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|h| Path::new(&h).join(".config/systemd/user").join(SERVICE))
}

/// Ist die Bau-VM auf diesem PC eingerichtet?
pub fn installed() -> bool {
    unit().is_some_and(|p| p.exists())
}

impl State {
    pub fn read() -> State {
        let vm = Command::new("systemctl")
            .args(["--user", "show", "-p", "LoadState,ActiveState,SubState", SERVICE])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map_or(Vm::Unknown, |o| parse_unit(&String::from_utf8_lossy(&o.stdout)));
        let job = std::env::var_os("HOME")
            .filter(|_| vm == Vm::On)
            .and_then(|h| {
                let p = Path::new(&h).join(".local/share/nocta-bau/konsole.log");
                trim(&p);
                tail(&p)
            })
            .and_then(|s| last_job(&s));
        let game = matches!(vm, Vm::Off | Vm::Stopping) && game_mark().is_some_and(|m| m.exists());
        State { vm, job, game }
    }

    pub fn show(&self, now: i64) -> Show<'_> {
        match (self.vm, &self.job) {
            (Vm::On, Some(j)) if j.end.is_none() && now - j.start < LONGEST => Show::Building(j),
            (Vm::On, j) => Show::Idle(j.as_ref().filter(|j| j.end.is_some())),
            (v, _) => Show::Vm(v),
        }
    }
}

fn parse_unit(s: &str) -> Vm {
    let get = |k: &str| s.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).unwrap_or("");
    match (get("LoadState"), get("ActiveState"), get("SubState")) {
        ("not-found", ..) => Vm::Missing,
        // Abgestürzt, systemd versucht es gleich nochmal
        (_, "failed", _) | (_, _, "auto-restart") => Vm::Failed,
        (_, "active", _) => Vm::On,
        (_, "activating", _) => Vm::Starting,
        (_, "deactivating", _) => Vm::Stopping,
        (_, "inactive", _) => Vm::Off,
        _ => Vm::Unknown,
    }
}

fn tail(p: &Path) -> Option<String> {
    let mut f = std::fs::File::open(p).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(TAIL))).ok()?;
    let mut v = Vec::new();
    f.take(TAIL).read_to_end(&mut v).ok()?;
    Some(String::from_utf8_lossy(&v).into_owned())
}

/// Anfang der Datei freigeben. Kürzen geht nicht, QEMU schreibt an seiner Stelle weiter; ein Loch stört es nicht.
fn trim(p: &Path) {
    use std::os::unix::fs::MetadataExt;
    let Ok(m) = std::fs::metadata(p) else { return };
    if m.blocks() * 512 > CONSOLE_MAX && m.len() > CONSOLE_KEEP {
        let len = (m.len() - CONSOLE_KEEP).to_string();
        let done = Command::new("fallocate").args(["--punch-hole", "--offset", "0", "--length", &len]).arg(p).status();
        if !done.as_ref().is_ok_and(|s| s.success()) {
            eprintln!("nocta: Konsole der Bau-VM nicht verkleinert: {done:?}");
        }
    }
}

/// Letzte vollständige Meldung. Der Kernel der VM schreibt auf dieselbe Konsole und kann eine zerreißen.
fn last_job(s: &str) -> Option<Job> {
    s.lines().rev().filter_map(|l| l.split_once(MARK)).find_map(|(_, j)| parse_job(j.trim()))
}

fn parse_job(s: &str) -> Option<Job> {
    let v: Value = serde_json::from_str(s).ok()?;
    let text = |k: &str, max: usize| -> Option<String> { Some(v[k].as_str()?.chars().filter(|c| !c.is_control()).take(max).collect()) };
    Some(Job {
        title: text("titel", 200)?,
        sha: text("sha", 40)?,
        test: v["art"] == "test",
        step: (v["schritt"].as_u64()? as usize).clamp(1, STEPS),
        start: v["start"].as_i64()?,
        at: v["zeit"].as_i64()?,
        run: v["lauf"].as_u64()?,
        end: match v["ende"].as_str() {
            None => None,
            Some("success") => Some(End::Good),
            Some("cancelled") => Some(End::Cancelled),
            Some(_) => Some(End::Bad),
        },
    })
}

pub fn step_name(step: usize) -> &'static str {
    match step {
        1 => tr("Vorbereiten"),
        2 => tr("Programme kompilieren"),
        3 => tr("Apps und Paket bauen"),
        4 => tr("Systemabbild bauen"),
        _ => tr("Probestart in der VM"),
    }
}

/// Dauer in Worten, auf Minuten genau
pub fn span(secs: i64) -> String {
    let m = secs.max(0) / 60;
    match (m / 60, m % 60) {
        (0, 0) => tf!("unter 1 Min.", "under 1 min"),
        (0, m) => tf!("{m} Min.", "{m} min"),
        (h, 0) => tf!("{h} Std.", "{h} h"),
        (h, m) => tf!("{h} Std. {m} Min.", "{h} h {m} min"),
    }
}

/// Anhalten oder starten; kommt sofort zurück, die VM fährt danach bis zu 20 Sekunden herunter
pub fn switch(on: bool) -> bool {
    // Von Hand geschaltet: Das Ende des Spiels ändert dann nichts mehr
    if let Some(m) = game_mark() {
        let _ = std::fs::remove_file(m);
    }
    crate::live::spawn("systemctl", &["--user", "--no-block", if on { "start" } else { "stop" }, SERVICE])
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "Ubuntu 24.04 LTS nocta-bau ttyS0\r\n\r\nnocta-bau login: \r\n\
        NOCTA-LAUF: {\"titel\":\"Sch\\u00f6ner Dock\",\"sha\":\"872e36e\",\"schritt\":2,\"start\":1000,\"zeit\":1100,\"lauf\":77,\"ende\":null}\r\n\
        [  99.1] audit: NOCTA-LAUF: {\"titel\":\"kap[  99.2] eth0\r\n";

    #[test]
    fn reads_the_last_whole_report() {
        let j = last_job(LOG).unwrap();
        assert_eq!((j.title.as_str(), j.step, j.run, j.end.clone()), ("Schöner Dock", 2, 77, None));
        let done = format!("{LOG}{}", LOG.lines().nth(3).unwrap().replace("null", "\"failure\""));
        assert_eq!(last_job(&done).unwrap().end, Some(End::Bad));
        assert!(last_job("NOCTA-BAU: FERTIG\n").is_none());
    }

    #[test]
    fn a_long_console_loses_only_its_start() {
        use std::os::unix::fs::MetadataExt;
        let p = std::env::temp_dir().join(format!("nocta-konsole-{}", std::process::id()));
        let mut v = vec![b'x'; CONSOLE_MAX as usize + (1 << 20)];
        v.extend_from_slice(LOG.as_bytes());
        std::fs::write(&p, &v).unwrap();
        trim(&p);
        let m = std::fs::metadata(&p).unwrap();
        let job = tail(&p).and_then(|s| last_job(&s));
        std::fs::remove_file(&p).unwrap();
        assert_eq!(m.len(), v.len() as u64, "QEMU schreibt an derselben Stelle weiter");
        assert!(m.blocks() * 512 < 2 * CONSOLE_KEEP, "{}", m.blocks());
        assert_eq!(job.unwrap().run, 77);
    }

    #[test]
    fn knows_the_unit_states() {
        let u = |l: &str, a: &str, s: &str| parse_unit(&format!("LoadState={l}\nActiveState={a}\nSubState={s}\n"));
        assert_eq!(u("not-found", "inactive", "dead"), Vm::Missing);
        assert_eq!(u("loaded", "active", "running"), Vm::On);
        assert_eq!(u("loaded", "deactivating", "stop"), Vm::Stopping);
        assert_eq!(u("loaded", "inactive", "dead"), Vm::Off);
        assert_eq!(u("loaded", "activating", "auto-restart"), Vm::Failed);
        assert_eq!(parse_unit(""), Vm::Unknown);
    }

    #[test]
    fn a_build_counts_only_while_the_vm_runs() {
        let mut s = State { vm: Vm::On, job: last_job(LOG), game: false };
        assert!(matches!(s.show(1200), Show::Building(_)));
        assert_eq!(s.show(1000 + LONGEST), Show::Idle(None), "ein verlorener Lauf bleibt nicht ewig stehen");
        s.job.as_mut().unwrap().end = Some(End::Good);
        assert!(matches!(s.show(1200), Show::Idle(Some(_))));
        s.vm = Vm::Off;
        assert_eq!(s.show(1200), Show::Vm(Vm::Off));
    }
}
