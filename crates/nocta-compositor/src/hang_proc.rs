//! Prozesse hinter einem hängenden Programm (hang.rs): Auslastung messen, beenden, neu starten.
//!
//! Steam-Spiele bestehen aus vielen Prozessen (Starthilfe, Wine, Spiel). Sie hängen alle unter
//! Steams `reaper SteamLaunch AppId=…`; beendet wird deshalb dieser ganze Zweig, wie bei „Stopp“ in
//! Steam. Bei allen anderen Programmen endet nur der Prozess, dem das Fenster gehört: Unter ihm
//! können fremde Programme laufen, die jemand von dort aus geöffnet hat.

use nocta_i18n::{tf, tr};
use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// So lange darf ein Programm nach der Bitte zu gehen noch aufräumen
const ASK: Duration = Duration::from_secs(3);
const KILL: Duration = Duration::from_secs(5);
/// Steam braucht einen Moment, bis es das Ende des Spiels bemerkt; vorher lehnt es den Start ab
const STEAM_NOTICES: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stat {
    parent: u32,
    /// Verbrauchte Rechenzeit in Ticks (100 je Sekunde)
    cpu: u64,
    /// Startzeit; mit der Nummer zusammen eindeutig, auch wenn Nummern neu vergeben werden
    start: u64,
    zombie: bool,
}

fn parse_stat(text: &str) -> Option<Stat> {
    // Der Name in Klammern kann selbst Leerzeichen und Klammern enthalten
    let f: Vec<&str> = text.rsplit_once(") ")?.1.split_whitespace().collect();
    let n = |i: usize| f.get(i)?.parse::<u64>().ok();
    Some(Stat { parent: n(1)? as u32, cpu: n(11)? + n(12)?, start: n(19)?, zombie: matches!(*f.first()?, "Z" | "X") })
}

fn stat(pid: u32) -> Option<Stat> {
    parse_stat(&String::from_utf8_lossy(&std::fs::read(format!("/proc/{pid}/stat")).ok()?))
}

/// Verbrauchte Rechenzeit (Ticks) und gelesene Bytes: Wer lädt oder rechnet, hängt nicht.
pub fn usage(pid: u32) -> Option<(u64, u64)> {
    let io = std::fs::read_to_string(format!("/proc/{pid}/io")).unwrap_or_default();
    let read = io.lines().find_map(|l| l.strip_prefix("rchar: ")?.trim().parse().ok()).unwrap_or(0);
    Some((stat(pid)?.cpu, read))
}

fn nul_list(pid: u32, file: &str) -> Vec<OsString> {
    let raw = std::fs::read(format!("/proc/{pid}/{file}")).unwrap_or_default();
    let raw = raw.strip_suffix(b"\0").unwrap_or(&raw);
    if raw.is_empty() {
        return Vec::new();
    }
    raw.split(|b| *b == 0).map(|s| OsString::from_vec(s.to_vec())).collect()
}

fn environ(pid: u32) -> Vec<(OsString, OsString)> {
    let split = |e: OsString| {
        let b = e.as_bytes();
        let i = b.iter().position(|c| *c == b'=')?;
        Some((OsString::from_vec(b[..i].to_vec()), OsString::from_vec(b[i + 1..].to_vec())))
    };
    nul_list(pid, "environ").into_iter().filter_map(split).collect()
}

fn ancestors(pid: u32) -> impl Iterator<Item = u32> {
    std::iter::successors(Some(pid), |p| stat(*p).map(|s| s.parent).filter(|p| *p > 1)).take(64)
}

fn is_reaper(args: &[OsString]) -> bool {
    args.first().is_some_and(|a| Path::new(a).file_name().is_some_and(|n| n == "reaper")) && args.iter().any(|a| a == "SteamLaunch")
}

/// Spielnummer für `steam://rungameid/`. `SteamGameId` stimmt auch bei selbst hinzugefügten Spielen,
/// dort weicht sie von der AppId ab.
fn steam_game(env: &[(OsString, OsString)]) -> Option<String> {
    ["SteamGameId", "SteamAppId"].iter().find_map(|k| {
        let v = env.iter().find(|(n, _)| n == k)?.1.to_str()?;
        (v != "0" && !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit())).then(|| v.to_string())
    })
}

fn flatpak_name(info: &str) -> Option<String> {
    info.lines().skip_while(|l| l.trim() != "[Application]").find_map(|l| l.strip_prefix("name=")).map(|n| n.trim().to_string())
}

fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    // Debian legt Steam nach /usr/games, das nicht in jedem PATH steht
    std::env::split_paths(&path).chain(["/usr/bin".into(), "/usr/games".into()]).map(|d| d.join(name)).find(|p| p.is_file())
}

#[derive(Debug, Clone)]
enum Restart {
    /// Über Steam, sonst fehlen dem Spiel Proton, Startoptionen und Cloud-Abgleich
    Steam {
        prog: Vec<OsString>,
    },
    Program {
        prog: Vec<OsString>,
        arg0: Option<OsString>,
        env: Vec<(OsString, OsString)>,
        dir: Option<PathBuf>,
    },
}

/// Was zu beenden und wie es wieder zu starten ist
#[derive(Debug, Clone)]
pub struct Plan {
    root: (u32, u64),
    /// Ganzer Zweig ab `root` (Steam-Spiel) statt nur dieses Prozesses
    tree: bool,
    restart: Option<Restart>,
}

impl Plan {
    /// `None`: Der Prozess gehört uns nicht oder ist schon weg.
    pub fn new(pid: u32) -> Option<Plan> {
        // SAFETY: geteuid hat keine Vorbedingungen und kann nicht fehlschlagen.
        let me = unsafe { libc::geteuid() };
        if pid <= 1 || pid == std::process::id() || std::fs::metadata(format!("/proc/{pid}")).ok()?.uid() != me {
            return None;
        }
        let env = environ(pid);
        let flatpak = std::fs::read_to_string(format!("/proc/{pid}/root/.flatpak-info")).ok().and_then(|i| flatpak_name(&i));
        let reaper = ancestors(pid).filter(|p| is_reaper(&nul_list(*p, "cmdline"))).last();
        if let Some(r) = reaper {
            let mut prog: Option<Vec<OsString>> = match &flatpak {
                Some(app) => Some(vec!["flatpak".into(), "run".into(), app.into()]),
                None => on_path("steam").map(|p| vec![p.into()]),
            };
            let game = steam_game(&env).or_else(|| steam_game(&environ(r)));
            let prog = prog.take().zip(game).map(|(mut p, id)| {
                p.push(format!("steam://rungameid/{id}").into());
                p
            });
            return Some(Plan { root: (r, stat(r)?.start), tree: true, restart: prog.map(|prog| Restart::Steam { prog }) });
        }
        Some(Plan { root: (pid, stat(pid)?.start), tree: false, restart: program(pid, env, flatpak) })
    }

    pub fn can_restart(&self) -> bool {
        self.restart.is_some()
    }

    /// Alle Prozesse, die jetzt dazugehören
    fn members(&self) -> Vec<(u32, u64)> {
        if stat(self.root.0).is_none_or(|s| s.start != self.root.1) {
            return Vec::new();
        }
        let mut found = vec![self.root];
        if !self.tree {
            return found;
        }
        let all: Vec<(u32, Stat)> = std::fs::read_dir("/proc")
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok()?.file_name().to_str()?.parse::<u32>().ok())
            .filter_map(|p| Some((p, stat(p)?)))
            .collect();
        let mut i = 0;
        while i < found.len() {
            let parent = found[i].0;
            found.extend(all.iter().filter(|(p, s)| s.parent == parent && *p != std::process::id()).map(|(p, s)| (*p, s.start)));
            i += 1;
        }
        found
    }

    /// Beenden und, wenn gewünscht, neu starten. Wartet, gehört also in einen eigenen Thread.
    pub fn run(&self, restart: bool) -> Result<(), String> {
        let mut known = self.members();
        for (sig, wait) in [(libc::SIGTERM, ASK), (libc::SIGKILL, KILL)] {
            // Inzwischen dazugekommene Prozesse des Spiels auch
            for m in self.members() {
                if !known.contains(&m) {
                    known.push(m);
                }
            }
            for (pid, _) in known.iter().filter(|m| alive(m)) {
                // SAFETY: kill greift auf keinen Speicher zu; Nummer und Startzeit sind gerade geprüft.
                unsafe { libc::kill(*pid as i32, sig) };
            }
            let until = Instant::now() + wait;
            while known.iter().any(alive) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        if known.iter().any(alive) {
            return Err(tr("Das Programm lässt sich nicht beenden. Es wartet auf ein Gerät oder den Grafiktreiber.").into());
        }
        match &self.restart {
            Some(r) if restart => start(r),
            _ => Ok(()),
        }
    }
}

fn alive(m: &(u32, u64)) -> bool {
    stat(m.0).is_some_and(|s| s.start == m.1 && !s.zombie)
}

/// Mit denselben Argumenten noch einmal, im selben Ordner und mit derselben Umgebung
fn program(pid: u32, mut env: Vec<(OsString, OsString)>, flatpak: Option<String>) -> Option<Restart> {
    if let Some(app) = flatpak {
        return Some(Restart::Program { prog: vec!["flatpak".into(), "run".into(), app.into()], arg0: None, env: Vec::new(), dir: None });
    }
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let name = exe.file_name()?.to_string_lossy().to_lowercase();
    // Wine verrät seine Startzeile nicht; Steams Oberfläche startet Steam selbst wieder
    if name.contains("wine") || name.starts_with("steam") || !exe.is_file() {
        return None;
    }
    let mut args = nul_list(pid, "cmdline").into_iter();
    let arg0 = args.next()?;
    // Gelten nur für den ersten Start
    env.retain(|(k, _)| k != "XDG_ACTIVATION_TOKEN" && k != "DESKTOP_STARTUP_ID");
    let dir = std::fs::read_link(format!("/proc/{pid}/cwd")).ok().filter(|d| d.is_dir());
    Some(Restart::Program { prog: std::iter::once(exe.into()).chain(args).collect(), arg0: Some(arg0), env, dir })
}

fn start(r: &Restart) -> Result<(), String> {
    let mut cmd;
    match r {
        Restart::Steam { prog } => {
            std::thread::sleep(STEAM_NOTICES);
            cmd = Command::new(&prog[0]);
            cmd.args(&prog[1..]);
        }
        Restart::Program { prog, arg0, env, dir } => {
            cmd = Command::new(&prog[0]);
            cmd.args(&prog[1..]);
            if let Some(a) = arg0 {
                cmd.arg0(a);
            }
            if !env.is_empty() {
                cmd.env_clear().envs(env.iter().cloned());
            }
            if let Some(d) = dir {
                cmd.current_dir(d);
            }
        }
    }
    match cmd.stdin(Stdio::null()).process_group(0).spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
            Ok(())
        }
        Err(e) => Err(tf!("Der Neustart ging nicht: {e}", "Restarting failed: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_survives_odd_names() {
        let s = parse_stat("42 (Spiel (x) ) T 7 42 42 0 -1 4 1 0 0 0 30 12 0 0 20 0 9 0 777 1 2").unwrap();
        assert_eq!(s, Stat { parent: 7, cpu: 42, start: 777, zombie: false });
    }

    #[test]
    fn steam_ids_and_flatpak_names() {
        let env = |l: &[(&str, &str)]| l.iter().map(|(a, b)| (OsString::from(a), OsString::from(b))).collect::<Vec<_>>();
        assert_eq!(steam_game(&env(&[("SteamAppId", "1783560")])).as_deref(), Some("1783560"));
        // Selbst hinzugefügtes Spiel: AppId 0, lange GameId
        let own = env(&[("SteamAppId", "0"), ("SteamGameId", "15209315239826751488")]);
        assert_eq!(steam_game(&own).as_deref(), Some("15209315239826751488"));
        assert_eq!(steam_game(&env(&[("SteamGameId", "1;rm")])), None);
        assert_eq!(flatpak_name("[Application]\nname=org.x.Y\n[Instance]\nname=z\n").as_deref(), Some("org.x.Y"));
        let args = |l: &[&str]| l.iter().map(OsString::from).collect::<Vec<_>>();
        assert!(is_reaper(&args(&["/h/ubuntu12_32/reaper", "SteamLaunch", "AppId=1", "--", "x"])));
        assert!(!is_reaper(&args(&["vim", "SteamLaunch"])));
    }

    /// Ein ganzer Steam-Zweig endet, auch angehaltene Prozesse; der Rest läuft weiter.
    #[test]
    fn steam_tree_ends_as_a_whole() {
        let dir = std::env::temp_dir().join(format!("nocta-reaper-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let reaper = dir.join("reaper");
        std::os::unix::fs::symlink("/bin/sh", &reaper).unwrap();
        let mut root = Command::new(&reaper)
            .args(["-c", "sh -c 'sleep 300 & echo $!; wait' & wait", "SteamLaunch", "AppId=5"])
            .env("SteamGameId", "5")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(root.stdout.take().unwrap()), &mut line).unwrap();
        let game: u32 = line.trim().parse().unwrap();
        // SAFETY: eigener Kindprozess, kein Speicherzugriff.
        unsafe { libc::kill(game as i32, libc::SIGSTOP) };
        let plan = Plan::new(game).unwrap();
        assert!(plan.tree && plan.root.0 == root.id());
        assert_eq!(plan.members().len(), 3);
        plan.run(false).unwrap();
        assert!(stat(game).is_none_or(|s| s.zombie));
        root.wait().unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn never_touches_foreign_or_own_processes() {
        assert!(Plan::new(std::process::id()).is_none());
        assert!(Plan::new(1).is_none());
        assert!(Plan::new(0).is_none());
    }
}
