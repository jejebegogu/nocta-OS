//! Wohin Nocta selbst Dateien legt (D-192): Bildschirmfotos und Fehlerberichte. Ohne eigene Wahl in
//! die üblichen Ordner; gewählt wird in den Einstellungen oder mit `nocta-ctl folders`.
//! `~/.config/nocta/save-folders`, je Zeile `schluessel=/pfad`.

use nocta_i18n::{tf, tr};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Schlüssel, wie sie in der Datei und bei `nocta-ctl folders` heißen
pub const KEYS: [&str; 2] = ["screenshots", "reports"];

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

fn file() -> Option<PathBuf> {
    crate::config_dir().map(|d| d.join("save-folders"))
}

fn xdg(name: &str) -> Option<PathBuf> {
    let o = std::process::Command::new("xdg-user-dir").arg(name).stdin(std::process::Stdio::null()).output().ok()?;
    // Pfade dürfen beliebig enden, nur der Zeilenumbruch der Ausgabe gehört nicht dazu
    let p = PathBuf::from(String::from_utf8_lossy(&o.stdout).trim_end_matches('\n'));
    p.is_absolute().then_some(p)
}

fn standard(key: &str) -> PathBuf {
    match key {
        "screenshots" => {
            xdg("PICTURES").unwrap_or_else(|| home().join(tr("Bilder"))).join(nocta_i18n::pick("Bildschirmfotos", "Screenshots"))
        }
        _ => xdg("DOCUMENTS").filter(|p| p.is_dir()).unwrap_or_else(home),
    }
}

fn parse(text: &str, key: &str) -> Option<PathBuf> {
    let v = text.lines().rev().find_map(|l| l.strip_prefix(key)?.strip_prefix('='))?;
    let p = PathBuf::from(v);
    p.is_absolute().then_some(p)
}

fn chosen(key: &str) -> Option<PathBuf> {
    parse(&std::fs::read_to_string(file()?).ok()?, key)
}

/// Ordner zum Speichern, angelegt. Fehlt der gewählte gerade (Stick abgezogen), gilt der übliche:
/// Lieber dort speichern als gar nicht.
pub fn dir(key: &str) -> Result<PathBuf, String> {
    if let Some(p) = chosen(key).filter(|p| writable(p)) {
        return Ok(p);
    }
    let p = standard(key);
    std::fs::create_dir_all(&p).map_err(|e| tf!("{} nicht anlegbar: {e}", "Could not create {}: {e}", p.display()))?;
    Ok(p)
}

/// Wirklich probieren: Rechte allein sagen bei schreibgeschützten Laufwerken nichts
fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".nocta-{}", std::process::id()));
    let ok = std::fs::OpenOptions::new().write(true).create_new(true).open(&probe).is_ok();
    if ok {
        let _ = std::fs::remove_file(&probe);
    }
    ok
}

/// `None`: wieder der übliche Ordner
pub fn set(key: &str, to: Option<&str>) -> Result<(), String> {
    if !KEYS.contains(&key) {
        return Err(tf!("„{key}“ gibt es nicht", "There is no “{key}”"));
    }
    if let Some(t) = to {
        let p = Path::new(t);
        if !p.is_absolute() || !p.is_dir() || t.contains('\n') {
            return Err(tf!("{t} ist kein Ordner", "{t} is not a folder"));
        }
        if !writable(p) {
            return Err(tf!("In {t} darf nicht gespeichert werden", "Files can't be saved in {t}"));
        }
    }
    let f = file().ok_or_else(|| tr("Kein persönlicher Ordner").to_string())?;
    let old = std::fs::read_to_string(&f).unwrap_or_default();
    let mut new: String = old.lines().filter(|l| l.split('=').next() != Some(key)).map(|l| format!("{l}\n")).collect();
    if let Some(t) = to {
        new += &format!("{key}={t}\n");
    }
    crate::write_atomic(&f, &new).map_err(|e| tf!("nicht gespeichert: {e}", "not saved: {e}"))
}

/// Für die Einstellungen: {"ok", "folders": [{"key", "path", "custom", "missing"}]}
pub fn state() -> Value {
    let list: Vec<Value> = KEYS
        .iter()
        .map(|k| {
            let own = chosen(k);
            json!({"key": k, "custom": own.is_some(), "missing": own.as_deref().is_some_and(|p| !writable(p)),
                   "path": own.unwrap_or_else(|| standard(k))})
        })
        .collect();
    json!({"ok": true, "folders": list})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chosen_folder_is_read_and_must_be_absolute() {
        let t = "screenshots=/daten/Meine Fotos=neu\nreports=relativ\n";
        assert_eq!(parse(t, "screenshots"), Some("/daten/Meine Fotos=neu".into()));
        assert_eq!(parse(t, "reports"), None);
        assert_eq!(parse("screenshots-alt=/x\n", "screenshots"), None);
    }

    #[test]
    fn probing_leaves_nothing_behind() {
        let d = std::env::temp_dir().join(format!("nocta-ordner-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert!(writable(&d) && !writable(&d.join("fehlt")));
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
        std::fs::remove_dir_all(d).unwrap();
    }
}
