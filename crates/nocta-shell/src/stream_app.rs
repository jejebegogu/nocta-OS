//! Name und Symbol der App hinter einem Tonstrom, für die Mixer (D-214).
//!
//! Was Programme PipeWire selbst melden, taugt oft nicht: Spotify nennt ein Symbol
//! `spotify-client`, das als Flatpak anders heißt, und Spiele unter Proton melden nur
//! `wine64-preloader`. Deshalb in dieser Reihenfolge:
//! 1. Flatpak-Kennung → Starterdatei
//! 2. Programmdatei → Starterdatei
//! 3. Steam-Spiel (AppID aus der Umgebung des Prozesses) → Name und Symbol aus Steam
//! 4. gemeldeter Symbolname, sofern es ihn gibt, sonst Starterdatei mit passendem Namen
//!
//! Ohne Treffer bleibt, was das Programm gemeldet hat; die Mixer zeigen dann die Buchstabenkachel.
//! Die Insel ordnet Ströme über die rohen Angaben zu (player.rs), sie läuft nicht hierüber.

use crate::audio::{Node, Origin};
use crate::desktop::{self, App};
use crate::icons;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub label: String,
    /// Symbolname oder absoluter Pfad
    pub icon: String,
}

/// So lange gilt ein Ergebnis; danach fallen neue Starterdateien und Steam-Symbole auf
const KEEP: Duration = Duration::from_secs(30);

type Key = (Origin, String, String);
static CACHE: Mutex<Option<HashMap<Key, (Instant, Shown)>>> = Mutex::new(None);

pub fn present(n: &Node) -> Shown {
    let key = (n.origin.clone(), n.label.clone(), n.icon.clone());
    let mut lock = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let cache = lock.get_or_insert_with(HashMap::new);
    cache.retain(|_, (at, _)| at.elapsed() < KEEP);
    if let Some((_, hit)) = cache.get(&key) {
        return hit.clone();
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let shown = resolve(n, &desktop::load_all(), &home, Path::new("/proc"), |i| icons::lookup(i).is_some());
    cache.insert(key, (Instant::now(), shown.clone()));
    shown
}

fn resolve(n: &Node, apps: &[App], home: &Path, proc: &Path, known: impl Fn(&str) -> bool) -> Shown {
    let of = |a: &App| Shown { label: a.name.clone(), icon: a.icon.clone() };
    let o = &n.origin;
    if !o.flatpak.is_empty() {
        if let Some(a) = apps.iter().find(|a| a.id.eq_ignore_ascii_case(&o.flatpak)) {
            return of(a);
        }
    } else if let Some(a) = by_binary(apps, &o.binary) {
        return of(a);
    } else if let Some(game) = o.pid.and_then(|p| steam_ids(proc, p).iter().find_map(|id| steam_game(home, id, &known))) {
        return Shown { icon: game.icon.unwrap_or_else(|| n.icon.clone()), label: game.name };
    }
    if !known(&n.icon) {
        // Nur das Symbol: Der Name stimmt ja schon
        if let Some(a) = apps.iter().find(|a| !a.icon.is_empty() && a.name.eq_ignore_ascii_case(&n.label)) {
            return Shown { label: n.label.clone(), icon: a.icon.clone() };
        }
    }
    Shown { label: n.label.clone(), icon: n.icon.clone() }
}

/// Starterdatei zur Programmdatei. Passt nur der Programmname aus `Exec`, dann bloß, wenn er
/// eindeutig ist: Hinter `python3` oder `libreoffice` stecken viele Starter.
fn by_binary<'a>(apps: &'a [App], binary: &str) -> Option<&'a App> {
    let runner = ["python", "java", "electron", "wine", "bash", "sh"].iter().any(|r| {
        binary.strip_prefix(r).is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_digit() || b == b'.') || rest.contains("preloader"))
    });
    if binary.is_empty() || runner {
        return None;
    }
    let ranked: Vec<(u8, &App)> = apps.iter().filter_map(|a| Some((a.match_rank(binary)?, a))).collect();
    let best = ranked.iter().map(|(r, _)| *r).min()?;
    let mut hits = ranked.into_iter().filter(|(r, _)| *r == best).map(|(_, a)| a);
    let first = hits.next().filter(|_| best < 3 || hits.next().is_none())?;
    // Versteckte Starter leiten nur weiter: chromium.desktop öffnet Umbra (D-145)
    let program = |a: &App| a.exec.split_whitespace().next().unwrap_or_default().to_string();
    let front = apps.iter().find(|a| first.no_display && !a.no_display && program(a) == program(first));
    Some(front.unwrap_or(first))
}

/// Mögliche Steam-Nummern aus der Umgebung des Prozesses und seiner Eltern, die nächste zuerst.
/// Manche Spiele leeren die Umgebung ihrer Kinder, Steams Starter darüber hat sie noch.
fn steam_ids(proc: &Path, pid: u32) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut pid = pid;
    for _ in 0..16 {
        if pid <= 1 {
            break;
        }
        let env = std::fs::read(proc.join(pid.to_string()).join("environ")).unwrap_or_default();
        for key in ["SteamAppId=", "SteamGameId="] {
            let found = env.split(|b| *b == 0).filter_map(|e| std::str::from_utf8(e).ok()?.strip_prefix(key)).next();
            if let Some(id) = found.filter(|v| *v != "0" && !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit())) {
                if !out.iter().any(|x| x == id) {
                    out.push(id.to_string());
                }
            }
        }
        // Der Name in Klammern kann selbst Leerzeichen und Klammern enthalten
        let stat = std::fs::read(proc.join(pid.to_string()).join("stat")).unwrap_or_default();
        let stat = String::from_utf8_lossy(&stat);
        let parent = stat.rsplit_once(") ").and_then(|(_, r)| r.split_whitespace().nth(1)?.parse().ok());
        pid = parent.unwrap_or(0);
    }
    out
}

struct Game {
    name: String,
    icon: Option<String>,
}

/// Installiertes Spiel: Name aus dem Manifest, Symbol aus Steam. `None`, wenn es kein Manifest gibt.
fn steam_game(home: &Path, id: &str, known: &impl Fn(&str) -> bool) -> Option<Game> {
    let libs = crate::report::steam_libraries(home);
    let manifest = libs.iter().find_map(|l| std::fs::read_to_string(l.join(format!("steamapps/appmanifest_{id}.acf"))).ok())?;
    let name = manifest.lines().find_map(|l| l.trim().strip_prefix("\"name\""))?.trim().trim_matches('"').to_string();
    // Das Symbol im Theme gibt es nur mit Verknüpfung, dafür in groß
    let theme = format!("steam_icon_{id}");
    let icon = if known(&theme) { Some(theme) } else { libs.iter().find_map(|l| cached_icon(&l.join("appcache/librarycache"), id)) };
    (!name.is_empty()).then_some(Game { name, icon })
}

/// Steams eigener Bildspeicher: heute `<id>/<SHA-1>.jpg` neben Titelbildern mit festen Namen,
/// früher `<id>_icon.jpg`.
fn cached_icon(cache: &Path, id: &str) -> Option<String> {
    let hashed = |p: &PathBuf| {
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        p.extension().is_some_and(|e| e == "jpg") && stem.len() == 40 && stem.bytes().all(|b| b.is_ascii_hexdigit())
    };
    let files = std::fs::read_dir(cache.join(id)).into_iter().flatten().flatten().map(|e| e.path()).filter(hashed);
    // Liegt ein größeres Bild ebenfalls unter einer Prüfsumme, ist das Symbol das kleinste
    let new = files.min_by_key(|p| p.metadata().map_or(u64::MAX, |m| m.len()));
    let old = cache.join(format!("{id}_icon.jpg"));
    new.or_else(|| old.is_file().then_some(old)).map(|p| p.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, body: &str) -> App {
        desktop::parse(id, &format!("[Desktop Entry]\nType=Application\n{body}"), "en").unwrap()
    }

    fn node(label: &str, icon: &str, pid: Option<u32>, binary: &str, flatpak: &str) -> Node {
        let origin = Origin { pid, binary: binary.into(), flatpak: flatpak.into() };
        Node { id: 1, name: String::new(), label: label.into(), icon: icon.into(), origin }
    }

    fn apps() -> Vec<App> {
        vec![
            app(
                "com.spotify.Client",
                "Name=Spotify\nIcon=com.spotify.Client\nExec=/usr/bin/flatpak run com.spotify.Client\nStartupWMClass=spotify\n",
            ),
            app("discord", "Name=Discord\nIcon=discord\nExec=/usr/share/discord/Discord\n"),
            app("firefox", "Name=Firefox\nIcon=firefox\nExec=firefox %u\n"),
            app("a", "Name=Werkzeug A\nIcon=a\nExec=office --a\n"),
            app("b", "Name=Werkzeug B\nIcon=b\nExec=office --b\n"),
            app("chromium", "Name=Chromium\nNoDisplay=true\nIcon=chromium\nExec=umbra %U\nStartupWMClass=chromium\n"),
            app("umbra", "Name=Umbra\nIcon=umbra\nExec=umbra %U\nStartupWMClass=umbra\n"),
            app("py", "Name=Skript\nIcon=py\nExec=python3 /x.py\n"),
        ]
    }

    fn show(n: &Node) -> (String, String) {
        let s = resolve(n, &apps(), Path::new("/gibts/nicht"), Path::new("/gibts/nicht"), |i| i == "da");
        (s.label, s.icon)
    }

    fn pair(a: &str, b: &str) -> (String, String) {
        (a.into(), b.into())
    }

    #[test]
    fn starter_files_give_name_and_icon() {
        let spotify = pair("Spotify", "com.spotify.Client");
        assert_eq!(show(&node("Spotify", "spotify-client", Some(7), "spotify", "com.spotify.Client")), spotify);
        assert_eq!(show(&node("Spotify", "spotify-client", Some(7), "spotify", "")), spotify, "ohne Kennung über StartupWMClass");
        assert_eq!(show(&node("Spotify", "spotify-client", None, "", "")), spotify, "nur der Name");
        // Electron meldet sich als Chromium
        assert_eq!(show(&node("WEBRTC VoiceEngine", "chromium-browser", None, "Discord", "")), pair("Discord", "discord"));
        assert_eq!(show(&node("Chromium", "chromium-browser", None, "chromium", "")), pair("Umbra", "umbra"), "Umbra läuft auf Chromium");
    }

    #[test]
    fn ambiguous_programs_keep_what_they_said() {
        assert_eq!(show(&node("Büro", "da", None, "office", "")), pair("Büro", "da"));
        assert_eq!(show(&node("Rechnen", "", None, "python3", "")), pair("Rechnen", ""));
        assert_eq!(show(&node("Fremd", "da", None, "fremd", "org.fremd.App")), pair("Fremd", "da"));
    }

    #[test]
    fn proton_game_gets_name_and_icon_from_steam() {
        let home = std::env::temp_dir().join(format!("nocta-stream-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let (steam, lib, proc) = (home.join(".local/share/Steam"), home.join("platte"), home.join("proc"));
        let cache = steam.join("appcache/librarycache");
        for d in [&steam.join("steamapps"), &lib.join("steamapps"), &cache.join("1783560"), &proc.join("50"), &proc.join("40")] {
            std::fs::create_dir_all(d).unwrap();
        }
        let write = |p: PathBuf, t: &[u8]| std::fs::write(p, t).unwrap();
        write(steam.join("steamapps/libraryfolders.vdf"), format!("\"path\"\t\t\"{}\"\n", lib.display()).as_bytes());
        write(
            lib.join("steamapps/appmanifest_1783560.acf"),
            b"\"AppState\"\n{\n\t\"appid\"\t\t\"1783560\"\n\t\"name\"\t\t\"The Last Caretaker\"\n}\n",
        );
        // Das Spiel selbst hat die Nummer nicht mehr, Steams Starter darüber schon
        write(proc.join("50/environ"), b"HOME=/x\0SteamAppId=0\0");
        write(proc.join("50/stat"), b"50 (Voyage) (x) S 40 1 1 0");
        write(proc.join("40/environ"), b"A=1\0SteamAppId=1783560\0SteamGameId=1783560\0");
        write(proc.join("40/stat"), b"40 (reaper) S 1 1 1 0");
        let n = node("Voyage", "wine64-preloader", Some(50), "wine64-preloader", "");
        let go = |n: &Node, known: &str| resolve(n, &apps(), &home, &proc, |i| i == known);

        let s = go(&n, "");
        assert_eq!((s.label.as_str(), s.icon.as_str()), ("The Last Caretaker", "wine64-preloader"), "noch kein Symbol geladen");
        write(cache.join("1783560_icon.jpg"), b"alt");
        assert!(go(&n, "").icon.ends_with("/1783560_icon.jpg"));
        let hash = "0123456789abcdef0123456789abcdef01234567.jpg";
        write(cache.join("1783560").join(hash), b"klein");
        write(cache.join("1783560/header.jpg"), b"x");
        assert!(go(&n, "").icon.ends_with(hash));
        assert_eq!(go(&n, "steam_icon_1783560").icon, "steam_icon_1783560");
        // Öffnet das Spiel einen Browser, erbt der die Nummer und bleibt trotzdem der Browser
        assert_eq!(go(&node("Firefox", "firefox", Some(50), "firefox", ""), "").label, "Firefox");
        // Nicht installiert (oder selbst hinzugefügt): Angaben des Programms
        std::fs::remove_file(lib.join("steamapps/appmanifest_1783560.acf")).unwrap();
        assert_eq!(go(&n, "").label, "Voyage");
        std::fs::remove_dir_all(&home).unwrap();
    }
}
