//! App-Icons und Anzeigenamen für Compositor-Oberflächen (Alt+Tab): Wayland-`app_id` →
//! Desktop-Eintrag → Name (lokalisiert) und Icon aus dem Theme (Nocta, hicolor, Pixmaps),
//! geladen als PNG oder SVG. Gleiche Zuordnung wie
//! im Dock (`nocta-shell`: desktop.rs, icons.rs): Desktop-ID, `StartupWMClass`, Icon-Name
//! oder Programmname aus `Exec` passen ohne Groß-/Kleinschreibung zur `app_id`.
//! Ergebnisse (auch „kein Icon“) werden je `app_id` und Größe zwischengespeichert, damit
//! Alt+Tab nach dem ersten Öffnen nichts mehr von der Platte liest.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tiny_skia::{Pixmap, Transform};

const THEMES: &[&str] = &["Nocta", "hicolor"];
const SIZES: &[u32] = &[48, 64, 96, 128, 256, 512, 32];

thread_local! {
    static CACHE: RefCell<HashMap<(String, u32), Option<Pixmap>>> = RefCell::new(HashMap::new());
    static NAMES: RefCell<HashMap<String, Option<String>>> = RefCell::new(HashMap::new());
}

/// Anzeigename der App (`Name[de]` vor `Name`) aus ihrem Desktop-Eintrag.
pub fn name_for_app_id(app_id: &str) -> Option<String> {
    if app_id.is_empty() {
        return None;
    }
    if let Some(hit) = NAMES.with(|c| c.borrow().get(app_id).cloned()) {
        return hit;
    }
    let found = find_entry(&data_dirs(), app_id).map(|e| e.name).filter(|n| !n.is_empty());
    NAMES.with(|c| c.borrow_mut().insert(app_id.to_string(), found.clone()));
    found
}

struct Entry {
    icon: String,
    name: String,
    categories: String,
}

/// `Categories` aus dem Desktop-Eintrag der App (z. B. `Audio;Music;Player;`), leer ohne Eintrag.
pub fn categories_for_app_id(app_id: &str) -> String {
    if app_id.is_empty() {
        return String::new();
    }
    find_entry(&data_dirs(), app_id).map(|e| e.categories).unwrap_or_default()
}

fn lang() -> String {
    std::env::var("LANG").unwrap_or_default().split(['_', '.']).next().unwrap_or("").to_string()
}

/// Icon der App mit dieser `app_id` als Pixmap `size`×`size`, `None` ohne passendes Icon.
pub fn for_app_id(app_id: &str, size: u32) -> Option<Pixmap> {
    if app_id.is_empty() || size == 0 {
        return None;
    }
    let key = (app_id.to_string(), size);
    if let Some(hit) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return hit;
    }
    let found = resolve(&data_dirs(), app_id, size);
    CACHE.with(|c| c.borrow_mut().insert(key, found.clone()));
    found
}

fn resolve(dirs: &[PathBuf], app_id: &str, size: u32) -> Option<Pixmap> {
    find_entry(dirs, app_id)
        .map(|e| e.icon)
        .filter(|i| !i.is_empty())
        .and_then(|n| lookup(dirs, &n))
        .or_else(|| lookup(dirs, app_id))
        .and_then(|p| load(&p, size))
}

fn data_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/share")));
    let data = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    home.into_iter().chain(data.split(':').filter(|s| !s.is_empty()).map(PathBuf::from)).collect()
}

/// Desktop-Eintrag, der zu `app_id` gehört.
/// Genaueste passende Starterdatei: Desktop-ID vor StartupWMClass, Icon und zuletzt Programmname
/// (sonst bekäme jedes foot-Fenster das Symbol eines Installers, der über foot startet).
fn find_entry(dirs: &[PathBuf], app_id: &str) -> Option<Entry> {
    let lang = lang();
    let mut best: Option<(usize, Entry)> = None;
    for dir in dirs {
        let Ok(rd) = std::fs::read_dir(dir.join("applications")) else { continue };
        for e in rd.flatten() {
            let path = e.path();
            if path.extension().is_none_or(|x| x != "desktop") {
                continue;
            }
            let id = path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            if let Some((rank, e)) = match_entry(&id, &text, app_id, &lang) {
                if rank == 0 {
                    return Some(e);
                }
                if best.as_ref().is_none_or(|(r, _)| rank < *r) {
                    best = Some((rank, e));
                }
            }
        }
    }
    best.map(|(_, e)| e)
}

/// Icon und Name des Eintrags, wenn er zur `app_id` passt (nur Abschnitt `[Desktop Entry]`).
fn match_entry(id: &str, text: &str, app_id: &str, lang: &str) -> Option<(usize, Entry)> {
    let (mut icon, mut wm, mut bin) = (String::new(), String::new(), String::new());
    let (mut name, mut name_loc) = (String::new(), None);
    let mut categories = String::new();
    let loc_key = format!("Name[{lang}]");
    let mut in_main = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_main = line == "[Desktop Entry]";
            continue;
        }
        if !in_main {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            match k.trim() {
                "Icon" => icon = v.trim().to_string(),
                "Name" => name = v.trim().to_string(),
                k if !lang.is_empty() && k == loc_key => name_loc = Some(v.trim().to_string()),
                "StartupWMClass" => wm = v.trim().to_string(),
                "Categories" => categories = v.trim().to_string(),
                "Exec" => bin = v.split_whitespace().next().unwrap_or("").rsplit('/').next().unwrap_or("").to_string(),
                _ => {}
            }
        }
    }
    let rank = [id, wm.as_str(), icon.as_str(), bin.as_str()].iter().position(|c| !c.is_empty() && c.eq_ignore_ascii_case(app_id))?;
    Some((rank, Entry { icon, name: name_loc.unwrap_or(name), categories }))
}

fn lookup(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    let p = Path::new(name);
    if p.is_absolute() {
        return p.exists().then(|| p.to_path_buf());
    }
    for dir in dirs {
        for theme in THEMES {
            let t = dir.join("icons").join(theme);
            let svg = t.join("scalable/apps").join(format!("{name}.svg"));
            if svg.exists() {
                return Some(svg);
            }
            for s in SIZES {
                let png = t.join(format!("{s}x{s}/apps/{name}.png"));
                if png.exists() {
                    return Some(png);
                }
            }
        }
    }
    ["png", "svg"].iter().map(|e| PathBuf::from(format!("/usr/share/pixmaps/{name}.{e}"))).find(|p| p.exists())
}

fn load(path: &Path, size: u32) -> Option<Pixmap> {
    let mut out = Pixmap::new(size, size)?;
    if path.extension().is_some_and(|e| e == "svg") {
        let data = std::fs::read(path).ok()?;
        let tree = resvg::usvg::Tree::from_data(&data, &resvg::usvg::Options::default()).ok()?;
        let s = tree.size();
        let k = size as f32 / s.width().max(s.height());
        let (dx, dy) = ((size as f32 - s.width() * k) / 2.0, (size as f32 - s.height() * k) / 2.0);
        resvg::render(&tree, Transform::from_row(k, 0.0, 0.0, k, dx, dy), &mut out.as_mut());
        return Some(out);
    }
    let src = Pixmap::decode_png(&std::fs::read(path).ok()?).ok()?;
    let k = size as f32 / src.width().max(src.height()) as f32;
    let (dx, dy) = ((size as f32 - src.width() as f32 * k) / 2.0, (size as f32 - src.height() as f32 * k) / 2.0);
    let paint = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() };
    out.draw_pixmap(0, 0, src.as_ref(), &paint, Transform::from_row(k, 0.0, 0.0, k, dx, dy), None);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_entry_by_id_wm_class_and_exec() {
        let e = "[Desktop Entry]\nName=Files\nName[de]=Dateien\nIcon=nocta-files\nExec=/usr/bin/nocta-files %U\n[Desktop Action x]\nIcon=falsch\n";
        let (_, m) = match_entry("org.nocta.Files", e, "nocta-files", "de").unwrap();
        assert_eq!((m.icon.as_str(), m.name.as_str()), ("nocta-files", "Dateien"));
        assert_eq!(match_entry("org.nocta.Files", e, "ORG.NOCTA.FILES", "en").unwrap().1.name, "Files");
        assert!(match_entry("x", e, "fremd", "de").is_none());
        let wm = "[Desktop Entry]\nIcon=firefox-esr\nExec=firefox-esr\nStartupWMClass=firefox\n";
        assert_eq!(match_entry("firefox-esr", wm, "firefox", "de").unwrap().1.icon, "firefox-esr");
    }

    #[test]
    fn terminal_window_gets_terminal_entry_not_installer() {
        let dir = std::env::temp_dir().join(format!("nocta-appicon-rank-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("applications")).unwrap();
        // Installer startet über foot; alphabetisch vor der foot-Starterdatei
        std::fs::write(
            dir.join("applications/a-nocta-steam-install.desktop"),
            "[Desktop Entry]\nType=Application\nName=Steam installieren\nIcon=steam\nExec=foot --title x /usr/bin/nocta-steam-install\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("applications/org.codeberg.dnkl.foot.desktop"),
            "[Desktop Entry]\nType=Application\nName=Foot\nIcon=foot\nExec=foot\n",
        )
        .unwrap();
        assert_eq!(find_entry(std::slice::from_ref(&dir), "foot").unwrap().icon, "foot");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn loads_icon_from_theme_via_desktop_entry() {
        let dir = std::env::temp_dir().join(format!("nocta-appicon-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("applications")).unwrap();
        std::fs::create_dir_all(dir.join("icons/hicolor/scalable/apps")).unwrap();
        std::fs::write(
            dir.join("applications/demo.desktop"),
            "[Desktop Entry]\nType=Application\nName=Demo\nIcon=demo-icon\nExec=demo-bin\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("icons/hicolor/scalable/apps/demo-icon.svg"),
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="#00ff00"/></svg>"##,
        )
        .unwrap();
        let dirs = [dir.clone()];
        let pm = resolve(&dirs, "demo-bin", 28).expect("Icon gefunden");
        assert_eq!((pm.width(), pm.height()), (28, 28));
        assert_eq!(pm.pixel(14, 14).unwrap().green(), 255);
        assert!(resolve(&dirs, "gibt-es-nicht-xyz", 28).is_none());
        std::fs::remove_dir_all(&dir).ok();
    }
}
