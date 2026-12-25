//! Standard-Apps und Autostart für die Einstellungsseite „Apps“.
//!
//! Standard-Apps stehen in `$XDG_CONFIG_HOME/mimeapps.list` (Abschnitt `[Default Applications]`),
//! wie es `xdg-mime`, Firefox und Qt lesen; die Systemvorgabe liegt in `/etc/xdg/mimeapps.list`
//! (D-050). Autostart folgt der freedesktop-Spezifikation: Einträge aus `/etc/xdg/autostart`
//! und `$XDG_CONFIG_HOME/autostart`, die Benutzerkopie gewinnt; abgeschaltet wird mit
//! `Hidden=true` in der Benutzerkopie. `run` startet beim Anmelden alle aktiven Einträge.

use crate::desktop;
use nocta_i18n::{tf, tr};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Eine Art von Standard-App: Anzeigename und die MIME-Typen, die zusammen umgestellt werden.
/// Der erste Typ entscheidet, welche Apps zur Wahl stehen und was als „aktuell“ gilt.
pub struct Category {
    pub id: &'static str,
    pub name: &'static str,
    pub mimes: &'static [&'static str],
}

pub const CATEGORIES: &[Category] = &[
    Category {
        id: "browser",
        name: "Webbrowser",
        mimes: &["x-scheme-handler/https", "x-scheme-handler/http", "text/html", "application/xhtml+xml"],
    },
    Category { id: "mail", name: "E-Mail", mimes: &["x-scheme-handler/mailto"] },
    Category {
        id: "video",
        name: "Videos",
        mimes: &["video/mp4", "video/x-matroska", "video/webm", "video/quicktime", "video/x-msvideo", "video/mpeg"],
    },
    Category { id: "music", name: "Musik", mimes: &["audio/mpeg", "audio/flac", "audio/ogg", "audio/x-wav", "audio/mp4", "audio/aac"] },
    Category { id: "image", name: "Bilder", mimes: &["image/png", "image/jpeg", "image/gif", "image/webp", "image/bmp", "image/svg+xml"] },
    Category { id: "pdf", name: "PDF-Dokumente", mimes: &["application/pdf"] },
    Category { id: "text", name: "Textdateien", mimes: &["text/plain", "text/markdown"] },
    Category {
        id: "archive",
        name: "Archive",
        mimes: &["application/zip", "application/x-7z-compressed", "application/x-tar", "application/gzip"],
    },
    Category { id: "files", name: "Dateimanager", mimes: &["inode/directory"] },
];

fn config_home() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(&std::env::var_os("HOME").unwrap_or_default()).join(".config"))
}

fn config_dirs() -> Vec<PathBuf> {
    std::env::var("XDG_CONFIG_DIRS").unwrap_or_else(|_| "/etc/xdg".into()).split(':').filter(|s| !s.is_empty()).map(PathBuf::from).collect()
}

/// Schlüssel/Werte aus dem Abschnitt `[Desktop Entry]`.
fn entry_keys(content: &str) -> BTreeMap<String, String> {
    let mut in_entry = false;
    let mut out = BTreeMap::new();
    for line in content.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
        } else if in_entry && !line.starts_with('#') {
            if let Some((k, v)) = line.split_once('=') {
                out.entry(k.trim().to_string()).or_insert_with(|| v.trim().to_string());
            }
        }
    }
    out
}

fn list(v: Option<&String>) -> Vec<String> {
    v.map(|s| s.split(';').filter(|x| !x.is_empty()).map(str::to_string).collect()).unwrap_or_default()
}

/// Liest `[Default Applications]` einer mimeapps.list.
fn read_defaults(path: &Path) -> BTreeMap<String, String> {
    let Ok(s) = std::fs::read_to_string(path) else { return BTreeMap::new() };
    let mut sec = false;
    let mut out = BTreeMap::new();
    for line in s.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            sec = line == "[Default Applications]";
        } else if sec && !line.starts_with('#') {
            if let Some((k, v)) = line.split_once('=') {
                // Mehrere Einträge möglich; der erste vorhandene gilt
                if let Some(first) = v.split(';').map(str::trim).find(|x| !x.is_empty()) {
                    out.insert(k.trim().to_string(), first.to_string());
                }
            }
        }
    }
    out
}

/// Schreibt `mime=app` für alle Typen in `[Default Applications]`, alles andere bleibt.
fn write_defaults(path: &Path, mimes: &[&str], app: &str) -> std::io::Result<()> {
    let old = std::fs::read_to_string(path).unwrap_or_default();
    let mut out = String::new();
    let mut sec = false;
    let mut found = false;
    let flush = |out: &mut String| {
        for m in mimes {
            out.push_str(&format!("{m}={app}\n"));
        }
    };
    for line in old.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            if sec && !found {
                flush(&mut out);
                found = true;
            }
            sec = t == "[Default Applications]";
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if sec && t.split_once('=').is_some_and(|(k, _)| mimes.contains(&k.trim())) {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if sec && !found {
        flush(&mut out);
        found = true;
    }
    if !found {
        if !out.is_empty() && !out.ends_with("\n\n") {
            out.push('\n');
        }
        out.push_str("[Default Applications]\n");
        flush(&mut out);
    }
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let tmp = path.with_extension("list.tmp");
    std::fs::write(&tmp, out)?;
    std::fs::rename(tmp, path)
}

struct Entry {
    id: String,
    name: String,
    icon: String,
    mimes: Vec<String>,
    no_display: bool,
}

/// Alle sichtbaren Apps mit ihren MIME-Typen (Benutzer vor System, gleiche ID nur einmal).
fn entries() -> Vec<Entry> {
    let lang = nocta_i18n::lang();
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for dir in desktop::dirs() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut files: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "desktop")).collect();
        files.sort();
        for p in files {
            let id = p.file_name().unwrap_or_default().to_string_lossy().to_string();
            if !seen.insert(id.clone()) {
                continue;
            }
            let Ok(c) = std::fs::read_to_string(&p) else { continue };
            let k = entry_keys(&c);
            if k.get("Type").map(String::as_str) != Some("Application") || k.get("Hidden").is_some_and(|v| v == "true") {
                continue;
            }
            let name = k.get(&format!("Name[{lang}]")).or(k.get("Name")).cloned().unwrap_or_else(|| id.clone());
            out.push(Entry {
                id,
                name,
                icon: k.get("Icon").cloned().unwrap_or_default(),
                mimes: list(k.get("MimeType")),
                no_display: k.get("NoDisplay").is_some_and(|v| v == "true"),
            });
        }
    }
    out
}

/// Aktuelle Standard-App je MIME-Typ: Benutzer vor `$XDG_CONFIG_DIRS`.
fn current_defaults() -> BTreeMap<String, String> {
    let mut all = BTreeMap::new();
    for d in config_dirs().iter().rev() {
        all.extend(read_defaults(&d.join("mimeapps.list")));
    }
    all.extend(read_defaults(&config_home().join("mimeapps.list")));
    all
}

/// `{"ok":true,"categories":[{id,name,current,apps:[{id,name,icon}]}]}`
pub fn defaults_json() -> String {
    let apps = entries();
    let cur = current_defaults();
    let cats: Vec<_> = CATEGORIES
        .iter()
        .map(|c| {
            let mut choices: Vec<_> = apps
                .iter()
                .filter(|a| a.mimes.iter().any(|m| c.mimes.contains(&m.as_str())))
                .map(|a| serde_json::json!({"id": a.id, "name": a.name, "icon": a.icon}))
                .collect();
            choices.sort_by_key(|v| v["name"].as_str().unwrap_or("").to_lowercase());
            let current = c.mimes.iter().find_map(|m| cur.get(*m)).cloned().unwrap_or_default();
            serde_json::json!({"id": c.id, "name": tr(c.name), "current": current, "apps": choices})
        })
        .collect();
    // Alle sichtbaren Apps (für „App zum Autostart hinzufügen“)
    let mut all: Vec<_> =
        apps.iter().filter(|a| !a.no_display).map(|a| serde_json::json!({"id": a.id, "name": a.name, "icon": a.icon})).collect();
    all.sort_by_key(|v| v["name"].as_str().unwrap_or("").to_lowercase());
    serde_json::json!({"ok": true, "categories": cats, "all": all}).to_string()
}

/// Setzt die Standard-App einer Art (alle ihre MIME-Typen) in der Benutzer-mimeapps.list.
pub fn set_default(category: &str, app: &str) -> Result<(), String> {
    let c = CATEGORIES.iter().find(|c| c.id == category).ok_or_else(|| tf!("Unbekannte Art: {category}", "Unknown type: {category}"))?;
    let app = if app.ends_with(".desktop") { app.to_string() } else { format!("{app}.desktop") };
    if !entries().iter().any(|e| e.id == app) {
        return Err(tf!("App nicht gefunden: {app}", "App not found: {app}"));
    }
    write_defaults(&config_home().join("mimeapps.list"), c.mimes, &app)
        .map_err(|e| tf!("mimeapps.list nicht schreibbar: {e}", "mimeapps.list not writable: {e}"))
}

// ---- Autostart -------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct AutostartEntry {
    /// Dateiname, z. B. `discord.desktop`
    pub id: String,
    pub name: String,
    pub icon: String,
    pub exec: String,
    pub enabled: bool,
    /// Kommt aus dem System (`/etc/xdg/autostart`); Entfernen schaltet nur ab
    pub system: bool,
    /// Gilt für Nocta (OnlyShowIn/NotShowIn, TryExec)
    pub applies: bool,
}

fn user_autostart() -> PathBuf {
    config_home().join("autostart")
}

fn shows_in_nocta(k: &BTreeMap<String, String>) -> bool {
    let only = list(k.get("OnlyShowIn"));
    let not = list(k.get("NotShowIn"));
    (only.is_empty() || only.iter().any(|d| d == "Nocta")) && !not.iter().any(|d| d == "Nocta")
}

fn try_exec_ok(k: &BTreeMap<String, String>) -> bool {
    let Some(t) = k.get("TryExec") else { return true };
    if t.contains('/') {
        return Path::new(t).exists();
    }
    std::env::var("PATH").unwrap_or_default().split(':').any(|d| Path::new(d).join(t).exists())
}

/// Alle Autostart-Einträge, Benutzerkopie gewinnt.
pub fn autostart_list() -> Vec<AutostartEntry> {
    let lang = nocta_i18n::lang();
    let mut by_id: BTreeMap<String, (PathBuf, bool)> = BTreeMap::new();
    for d in config_dirs().iter().rev() {
        for p in desktop_files(&d.join("autostart")) {
            by_id.insert(p.file_name().unwrap().to_string_lossy().into(), (p, true));
        }
    }
    for p in desktop_files(&user_autostart()) {
        let id: String = p.file_name().unwrap().to_string_lossy().into();
        let system = by_id.get(&id).is_some_and(|(_, s)| *s);
        by_id.insert(id, (p, system));
    }
    let mut out: Vec<_> = by_id
        .into_iter()
        .filter_map(|(id, (p, system))| {
            let k = entry_keys(&std::fs::read_to_string(&p).ok()?);
            let hidden = k.get("Hidden").is_some_and(|v| v == "true");
            let gnome_off = k.get("X-GNOME-Autostart-enabled").is_some_and(|v| v == "false");
            let name = k.get(&format!("Name[{lang}]")).or(k.get("Name")).cloned().unwrap_or_else(|| id.clone());
            Some(AutostartEntry {
                applies: shows_in_nocta(&k) && try_exec_ok(&k),
                id,
                name,
                icon: k.get("Icon").cloned().unwrap_or_default(),
                exec: k.get("Exec").cloned().unwrap_or_default(),
                enabled: !hidden && !gnome_off,
                system,
            })
        })
        .collect();
    out.sort_by_key(|e| e.name.to_lowercase());
    out
}

fn desktop_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "desktop")).collect();
    v.sort();
    v
}

/// `{"ok":true,"entries":[…]}`; nur Einträge, die für Nocta gelten (andere Desktops verbergen).
pub fn autostart_json() -> String {
    let e: Vec<_> = autostart_list()
        .into_iter()
        .filter(|e| e.applies)
        .map(|e| serde_json::json!({"id": e.id, "name": e.name, "icon": e.icon, "enabled": e.enabled, "system": e.system}))
        .collect();
    serde_json::json!({"ok": true, "entries": e}).to_string()
}

/// Inhalt ohne `Hidden`/`X-GNOME-Autostart-enabled` im Hauptabschnitt, dann `Hidden=…` angefügt.
fn with_hidden(content: &str, hidden: bool) -> String {
    let mut out = String::new();
    let mut in_entry = false;
    let mut done = false;
    for line in content.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            if in_entry && !done {
                out.push_str(&format!("Hidden={hidden}\n"));
                done = true;
            }
            in_entry = t == "[Desktop Entry]";
        } else if in_entry && t.split_once('=').is_some_and(|(k, _)| matches!(k.trim(), "Hidden" | "X-GNOME-Autostart-enabled")) {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if !done {
        out.push_str(&format!("Hidden={hidden}\n"));
    }
    out
}

fn source_of(id: &str) -> Option<PathBuf> {
    let user = user_autostart().join(id);
    if user.exists() {
        return Some(user);
    }
    config_dirs().into_iter().map(|d| d.join("autostart").join(id)).find(|p| p.exists())
}

/// Schaltet einen Eintrag an oder ab (Benutzerkopie mit `Hidden=`).
pub fn autostart_set(id: &str, enabled: bool) -> Result<(), String> {
    check_id(id)?;
    let src = source_of(id).ok_or_else(|| tf!("Kein Autostart-Eintrag: {id}", "No autostart entry: {id}"))?;
    let content = std::fs::read_to_string(&src).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(user_autostart()).map_err(|e| e.to_string())?;
    std::fs::write(user_autostart().join(id), with_hidden(&content, !enabled)).map_err(|e| e.to_string())
}

/// Nimmt eine installierte App (Desktop-ID) in den Autostart auf.
pub fn autostart_add(app: &str) -> Result<(), String> {
    let id = if app.ends_with(".desktop") { app.to_string() } else { format!("{app}.desktop") };
    check_id(&id)?;
    let src = desktop::dirs()
        .into_iter()
        .map(|d| d.join(&id))
        .find(|p| p.exists())
        .ok_or_else(|| tf!("App nicht gefunden: {id}", "App not found: {id}"))?;
    let content = std::fs::read_to_string(&src).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(user_autostart()).map_err(|e| e.to_string())?;
    std::fs::write(user_autostart().join(&id), with_hidden(&content, false)).map_err(|e| e.to_string())
}

/// Entfernt einen eigenen Eintrag; Systemeinträge werden nur abgeschaltet.
pub fn autostart_remove(id: &str) -> Result<(), String> {
    check_id(id)?;
    let sys = config_dirs().into_iter().any(|d| d.join("autostart").join(id).exists());
    if sys {
        return autostart_set(id, false);
    }
    std::fs::remove_file(user_autostart().join(id)).map_err(|e| e.to_string())
}

fn check_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.contains('/') || id.starts_with('.') || !id.ends_with(".desktop") {
        return Err(tf!("Ungültiger Eintrag: {id}", "Invalid entry: {id}"));
    }
    Ok(())
}

/// Startet beim Anmelden alle aktiven Einträge, losgelöst von der Sitzung. Gibt die gestarteten
/// IDs zurück. `Exec` ohne Feldcodes über `sh -c`, wie der Starter.
pub fn autostart_run() -> Vec<String> {
    let mut started = Vec::new();
    for e in autostart_list() {
        if !e.enabled || !e.applies || e.exec.is_empty() {
            continue;
        }
        let app = desktop::App {
            id: e.id.clone(),
            name: e.name.clone(),
            icon: e.icon.clone(),
            exec: e.exec.clone(),
            wm_class: None,
            no_display: false,
            keywords: Vec::new(),
        };
        if desktop::launch(&app).is_ok() {
            started.push(e.id);
        }
    }
    started
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_defaults_replaces_only_the_category_and_keeps_the_rest() {
        let dir = std::env::temp_dir().join(format!("nocta-apps-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("mimeapps.list");
        std::fs::write(
            &p,
            "[Added Associations]\ntext/plain=a.desktop;\n\n[Default Applications]\nvideo/mp4=mpv.desktop\ntext/plain=gedit.desktop\n",
        )
        .unwrap();
        write_defaults(&p, &["video/mp4", "video/webm"], "vlc.desktop").unwrap();
        let d = read_defaults(&p);
        assert_eq!(d["video/mp4"], "vlc.desktop");
        assert_eq!(d["video/webm"], "vlc.desktop");
        assert_eq!(d["text/plain"], "gedit.desktop");
        assert!(std::fs::read_to_string(&p).unwrap().contains("[Added Associations]\ntext/plain=a.desktop;"));
        // Ohne Abschnitt: wird angelegt
        std::fs::write(&p, "").unwrap();
        write_defaults(&p, &["application/pdf"], "evince.desktop").unwrap();
        assert_eq!(read_defaults(&p)["application/pdf"], "evince.desktop");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hidden_is_replaced_in_main_section_only() {
        let src = "[Desktop Entry]\nName=X\nX-GNOME-Autostart-enabled=false\nHidden=false\n[Desktop Action a]\nHidden=keep\n";
        let out = with_hidden(src, true);
        assert_eq!(out, "[Desktop Entry]\nName=X\nHidden=true\n[Desktop Action a]\nHidden=keep\n");
        assert_eq!(with_hidden("[Desktop Entry]\nName=X\n", false), "[Desktop Entry]\nName=X\nHidden=false\n");
    }

    #[test]
    fn only_show_in_other_desktops_does_not_apply() {
        let k = entry_keys("[Desktop Entry]\nOnlyShowIn=GNOME;KDE;\n");
        assert!(!shows_in_nocta(&k));
        assert!(shows_in_nocta(&entry_keys("[Desktop Entry]\nNotShowIn=KDE;\n")));
        assert!(!shows_in_nocta(&entry_keys("[Desktop Entry]\nNotShowIn=Nocta;\n")));
    }
}
