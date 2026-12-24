//! Anwendungsverzeichnis aus `.desktop`-Dateien (freedesktop Desktop Entry Specification).
//! Grundlage für Dock und Launcher.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    /// Desktop-ID, z. B. `org.codeberg.dnkl.foot` (Dateiname ohne `.desktop`).
    pub id: String,
    pub name: String,
    pub icon: String,
    pub exec: String,
    pub wm_class: Option<String>,
    pub no_display: bool,
    pub keywords: Vec<String>,
}

impl App {
    /// Gehört ein Fenster mit dieser Wayland-`app_id` zu dieser App?
    pub fn matches(&self, app_id: &str) -> bool {
        self.match_rank(app_id).is_some()
    }

    /// Wie genau passt die `app_id`? 0 Desktop-ID, 1 StartupWMClass, 2 Icon, 3 Programmname aus
    /// `Exec`. Kleiner ist genauer: Starter wie „foot --title … nocta-steam-install“ passen über
    /// den Programmnamen auf jedes Terminalfenster, die eigene Starterdatei des Terminals gewinnt.
    pub fn match_rank(&self, app_id: &str) -> Option<u8> {
        if app_id.is_empty() {
            return None;
        }
        let bin = self.exec.split_whitespace().next().unwrap_or("").rsplit('/').next().unwrap_or("");
        [self.id.as_str(), self.wm_class.as_deref().unwrap_or(""), self.icon.as_str(), bin]
            .iter()
            .position(|c| !c.is_empty() && c.eq_ignore_ascii_case(app_id))
            .map(|i| i as u8)
    }

    /// Befehlszeile ohne Feldcodes (%f, %U, …), bereit für `sh -c`.
    pub fn command(&self) -> String {
        let mut out = String::new();
        let mut chars = self.exec.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '%' {
                match chars.next() {
                    Some('%') => out.push('%'),
                    _ => {} // Feldcode entfernen
                }
            } else {
                out.push(c);
            }
        }
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

/// Liest einen Desktop-Eintrag. Lokalisierter Name (`Name[de]`) hat Vorrang. `None` für
/// ungültige Einträge, `Type` ≠ Application oder versteckte (`Hidden=true`).
pub fn parse(id: &str, content: &str, lang: &str) -> Option<App> {
    let mut in_entry = false;
    let (mut name, mut name_loc, mut icon, mut exec, mut wm, mut nd, mut kw) = (None, None, String::new(), None, None, false, Vec::new());
    let mut is_app = false;
    for line in content.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let (k, v) = (k.trim(), v.trim());
        match k {
            "Type" => is_app = v == "Application",
            "Name" => name = Some(v.to_string()),
            "Icon" => icon = v.to_string(),
            "Exec" => exec = Some(v.to_string()),
            "StartupWMClass" => wm = Some(v.to_string()),
            "NoDisplay" => nd = v == "true",
            "Hidden" if v == "true" => return None,
            "Keywords" => kw = v.split(';').filter(|s| !s.is_empty()).map(str::to_string).collect(),
            _ if k == format!("Name[{lang}]") => name_loc = Some(v.to_string()),
            _ => {}
        }
    }
    if !is_app {
        return None;
    }
    Some(App { id: id.to_string(), name: name_loc.or(name)?, icon, exec: exec?, wm_class: wm, no_display: nd, keywords: kw })
}

/// Verzeichnisse mit Anwendungen: `$XDG_DATA_HOME/applications` vor `$XDG_DATA_DIRS`.
pub fn dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/share")));
    let data = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    home.into_iter().chain(data.split(':').filter(|s| !s.is_empty()).map(PathBuf::from)).map(|d| d.join("applications")).collect()
}

/// Sprache für lokalisierte Namen wie bei gettext: `LC_ALL`, `LC_MESSAGES`, dann `LANG`
/// (z. B. `de_DE.UTF-8` → `de`); „C“ und „POSIX“ zählen nicht.
pub fn lang() -> String {
    lang_from(|k| std::env::var(k).ok())
}

fn lang_from(get: impl Fn(&str) -> Option<String>) -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| get(k))
        .map(|v| v.split(['_', '.', '@']).next().unwrap_or("").to_string())
        .find(|l| !l.is_empty() && l != "C" && l != "POSIX")
        .unwrap_or_default()
}

/// Alle Anwendungen; frühere Verzeichnisse überschreiben spätere (gleiche ID).
pub fn load_all() -> Vec<App> {
    let lang = lang();
    let mut seen = std::collections::HashSet::new();
    let mut apps = Vec::new();
    for dir in dirs() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "desktop")).collect();
        entries.sort();
        for p in entries {
            let id = p.file_stem().unwrap_or_default().to_string_lossy().to_string();
            if !seen.insert(id.clone()) {
                continue;
            }
            if let Some(app) = std::fs::read_to_string(&p).ok().and_then(|c| parse(&id, &c, &lang)) {
                apps.push(app);
            }
        }
    }
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

/// App starten, losgelöst vom Aufrufer (eigene Prozessgruppe), damit sie das Dock überlebt.
pub fn launch(app: &App) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    std::process::Command::new("sh")
        .arg("-c")
        .arg(format!("exec {}", app.command()))
        .stdin(std::process::Stdio::null())
        .process_group(0)
        .spawn()
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    const WRITER: &str = "[Desktop Entry]\nType=Application\nName=LibreOffice Writer\nName[de]=LibreOffice Writer (de)\nIcon=libreoffice-writer\nExec=libreoffice --writer %U\nStartupWMClass=libreoffice-writer\n\n[Desktop Action NewDocument]\nName=New Document\nExec=libreoffice --writer\nIcon=document-new\n";

    #[test]
    fn parses_main_entry_only_with_localized_name() {
        let a = parse("libreoffice-writer", WRITER, "de").unwrap();
        assert_eq!(a.name, "LibreOffice Writer (de)");
        assert_eq!(a.icon, "libreoffice-writer", "Aktionen dürfen Icon nicht überschreiben");
        assert_eq!(a.command(), "libreoffice --writer");
        assert_eq!(parse("x", WRITER, "fr").unwrap().name, "LibreOffice Writer");
    }

    #[test]
    fn rejects_non_apps_and_hidden() {
        assert!(parse("l", "[Desktop Entry]\nType=Link\nName=x\nExec=y\n", "de").is_none());
        assert!(parse("h", "[Desktop Entry]\nType=Application\nName=x\nExec=y\nHidden=true\n", "de").is_none());
    }

    #[test]
    fn language_like_gettext() {
        let env =
            |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        assert_eq!(lang_from(env(&[("LANG", "de_DE.UTF-8")])), "de");
        assert_eq!(lang_from(env(&[("LANG", "en_US.UTF-8"), ("LC_MESSAGES", "de_DE.UTF-8")])), "de");
        assert_eq!(lang_from(env(&[("LC_ALL", "C.UTF-8"), ("LANG", "de_AT.UTF-8")])), "de");
        assert_eq!(lang_from(env(&[])), "");
    }

    #[test]
    fn matches_wayland_app_ids() {
        let foot = parse("org.codeberg.dnkl.foot", "[Desktop Entry]\nType=Application\nName=Foot\nIcon=foot\nExec=foot\n", "de").unwrap();
        assert!(foot.matches("foot"));
        assert!(foot.matches("org.codeberg.dnkl.foot"));
        assert!(!foot.matches("footclient2"));
        assert!(!foot.matches(""));
        let a = parse("a", "[Desktop Entry]\nType=Application\nName=A\nExec=/usr/bin/app-x --flag %% %f\n", "de").unwrap();
        assert!(a.matches("app-x"));
        assert_eq!(a.command(), "/usr/bin/app-x --flag %");
        // Ein Installer, der im Terminal läuft, passt nur über den Programmnamen
        let inst = parse(
            "nocta-steam-install",
            "[Desktop Entry]\nType=Application\nName=Steam installieren\nIcon=steam\nExec=foot --title x /usr/bin/nocta-steam-install\n",
            "de",
        )
        .unwrap();
        assert_eq!((inst.match_rank("foot"), foot.match_rank("foot")), (Some(3), Some(2)));
    }
}
