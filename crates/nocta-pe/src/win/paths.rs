//! Windows-Pfade ↔ Linux-Pfade.
//!
//! Eigene Zuordnung (D-016):
//! - `C:\…` → `$NOCTA_PE_DRIVE_C` oder `~/.local/share/nocta/c/…` (wird bei Bedarf angelegt)
//! - `Z:\…` → `/…` (ganzes Linux-Dateisystem)
//! - weitere Laufwerke X → `$NOCTA_PE_DRIVE_X`, sonst Fehler
//! - `\…` ohne Laufwerk → aktuelles Laufwerk (Präfix des Arbeitsverzeichnisses)
//! - relative Pfade → relativ zum Arbeitsverzeichnis
//!
//! Windows-Dateinamen sind nicht von Groß-/Kleinschreibung abhängig: Existiert ein Bestandteil
//! nicht exakt, wird im Verzeichnis ohne Beachtung der Schreibweise gesucht.

use std::path::{Path, PathBuf};

pub(super) fn drive_root(letter: char) -> Option<PathBuf> {
    let l = letter.to_ascii_uppercase();
    if let Some(v) = std::env::var_os(format!("NOCTA_PE_DRIVE_{l}")) {
        return Some(PathBuf::from(v));
    }
    match l {
        'C' => {
            let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
            let root = home.join(".local/share/nocta/c");
            let _ = std::fs::create_dir_all(&root);
            Some(root)
        }
        'Z' => Some(PathBuf::from("/")),
        _ => None,
    }
}

/// Vorhandene Laufwerksbuchstaben: C, Z und jedes X mit gesetztem `NOCTA_PE_DRIVE_X`
pub fn drive_letters() -> Vec<char> {
    ('A'..='Z').filter(|l| matches!(l, 'C' | 'Z') || std::env::var_os(format!("NOCTA_PE_DRIVE_{l}")).is_some()).collect()
}

/// Fehler bei der Übersetzung: unbekanntes Laufwerk.
#[derive(Debug, PartialEq, Eq)]
pub struct UnknownDrive(pub char);

/// Übersetzt einen Windows-Pfad in einen Linux-Pfad (ohne Schreibweisen-Auflösung).
pub fn to_unix_raw(win: &str) -> Result<PathBuf, UnknownDrive> {
    let mut s = super::chromium::from_volume(win).as_deref().unwrap_or(win).replace('\\', "/");
    if let Some(rest) = s.strip_prefix("//?/") {
        s = rest.to_string();
    }
    let b = s.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        let letter = b[0] as char;
        let root = drive_root(letter).ok_or(UnknownDrive(letter))?;
        let rest = s[2..].trim_start_matches('/');
        return Ok(if rest.is_empty() { root } else { root.join(rest) });
    }
    if s.starts_with('/') {
        // Laufwerksrelativ: Laufwerk des Arbeitsverzeichnisses
        let cwd = current_dir_windows();
        let letter = cwd.chars().next().unwrap_or('Z');
        let root = drive_root(letter).ok_or(UnknownDrive(letter))?;
        return Ok(root.join(s.trim_start_matches('/')));
    }
    Ok(PathBuf::from(s))
}

/// Löst Bestandteile ohne Beachtung der Groß-/Kleinschreibung auf. Nicht vorhandene Reste
/// werden unverändert angehängt (für das Anlegen neuer Dateien). Programme aus einem Paket sehen
/// dessen Dateien über den Systemordnern ([`super::pkgvfs`]).
pub fn resolve_case(p: &Path) -> PathBuf {
    super::pkgvfs::overlay(p).unwrap_or_else(|| resolve_real(p))
}
/// Dasselbe ohne Paket: nur, was wirklich an dieser Stelle liegt
pub(super) fn resolve_real(p: &Path) -> PathBuf {
    if p.exists() {
        return p.to_path_buf();
    }
    let mut out = PathBuf::new();
    let mut comps = p.components().peekable();
    while let Some(c) = comps.next() {
        let candidate = out.join(c.as_os_str());
        if candidate.exists() || !matches!(c, std::path::Component::Normal(_)) {
            out = candidate;
            continue;
        }
        let want = c.as_os_str().to_string_lossy().to_lowercase();
        let dir = if out.as_os_str().is_empty() { PathBuf::from(".") } else { out.clone() };
        let found = std::fs::read_dir(&dir).ok().and_then(|rd| {
            rd.filter_map(|e| e.ok()).find(|e| e.file_name().to_string_lossy().to_lowercase() == want).map(|e| e.file_name())
        });
        match found {
            Some(name) => out.push(name),
            None => {
                out.push(c.as_os_str());
                for rest in comps.by_ref() {
                    out.push(rest.as_os_str());
                }
                break;
            }
        }
    }
    out
}

pub fn to_unix(win: &str) -> Result<PathBuf, UnknownDrive> {
    Ok(resolve_case(&to_unix_raw(win)?))
}

/// Wie [`to_unix`], aber ohne die Dateien des Pakets, aus dem das Programm stammt. So sieht es ein Dienst wie der
/// Windows Installer: Für ihn gelten die echten Systemordner, auch wenn ihn ein Programm aus einem Paket ruft.
pub fn to_unix_real(win: &str) -> Result<PathBuf, UnknownDrive> {
    Ok(resolve_real(&to_unix_raw(win)?))
}

/// Linux-Pfad → Windows-Pfad: unter dem C-Wurzelverzeichnis als `C:\…`, sonst `Z:\…`.
pub fn to_windows(p: &Path) -> String {
    let abs = if p.is_absolute() { p.to_path_buf() } else { std::env::current_dir().unwrap_or_default().join(p) };
    if let Some(c) = drive_root('C') {
        let c = c.canonicalize().unwrap_or(c);
        if let Ok(rest) = abs.strip_prefix(&c) {
            return format!("C:\\{}", rest.to_string_lossy().replace('/', "\\"));
        }
    }
    format!("Z:{}", abs.to_string_lossy().replace('/', "\\"))
}

pub fn current_dir_windows() -> String {
    to_windows(&std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/")))
}

/// Windows-Platzhalter (`*`, `?`) ohne Beachtung der Schreibweise. `*.*` passt auf alles.
pub fn wildcard_match(pattern: &str, name: &str) -> bool {
    if pattern == "*.*" || pattern == "*" {
        return true;
    }
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    fn rec(p: &[char], n: &[char]) -> bool {
        match (p.first(), n.first()) {
            (None, None) => true,
            (Some('*'), _) => rec(&p[1..], n) || (!n.is_empty() && rec(p, &n[1..])),
            (Some('?'), Some(_)) => rec(&p[1..], &n[1..]),
            (Some(a), Some(b)) if a == b => rec(&p[1..], &n[1..]),
            _ => false,
        }
    }
    rec(&p, &n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_mapping() {
        std::env::set_var("NOCTA_PE_DRIVE_Q", "/srv/q"); // Test läuft single-threaded genug: eigener Variablenname
        assert_eq!(to_unix_raw(r"Q:\Spiele\x.exe").unwrap(), PathBuf::from("/srv/q/Spiele/x.exe"));
        assert_eq!(to_unix_raw(r"Z:\etc\hostname").unwrap(), PathBuf::from("/etc/hostname"));
        assert_eq!(to_unix_raw(r"daten\a.txt").unwrap(), PathBuf::from("daten/a.txt"));
        assert_eq!(to_unix_raw(r"\\?\Z:\tmp").unwrap(), PathBuf::from("/tmp"));
        assert_eq!(to_unix_raw(r"K:\x"), Err(UnknownDrive('K')));
        assert_eq!(to_windows(Path::new("/etc/hostname")), r"Z:\etc\hostname");
    }

    #[test]
    fn case_insensitive_resolution() {
        let dir = std::env::temp_dir().join(format!("nocta-pe-case-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Ordner")).unwrap();
        std::fs::write(dir.join("Ordner/Datei.TXT"), b"x").unwrap();
        assert_eq!(resolve_case(&dir.join("ordner/datei.txt")), dir.join("Ordner/Datei.TXT"));
        assert_eq!(resolve_case(&dir.join("ORDNER/neu.txt")), dir.join("Ordner/neu.txt"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn wildcards() {
        assert!(wildcard_match("*.txt", "Brief.TXT"));
        assert!(wildcard_match("a?c", "abc"));
        assert!(!wildcard_match("*.txt", "bild.png"));
        assert!(wildcard_match("*.*", "ohnepunkt"));
    }
}
