//! Zeiger einzeln aussuchen (D-230): Jede Rolle (Pfeil, Link, Text …) kann ihr Bild aus einer
//! beliebigen Zeigerdatei bekommen, auch einer, die für etwas anderes gedacht war.
//!
//! Eine Quelle ist `THEME/DATEI`:
//! - `nocta-zeiger/text`: von Nocta gezeichnete Form, in der gewählten Zeigerfarbe
//! - `Adwaita/crosshair`: Datei aus einem installierten XCursor-Theme
//! - `Paket/nocta/Fassung/Link.cur`: Datei aus einem eingelesenen Windows-Paket (cursor_import)

use crate::cursor::{read_xcursor, shrink, theme_dirs, Frames, Shape, XImage, ALL};
use crate::cursor_import::{bbox, encode_png, is_ours, read_cursor, LIBRARY};
use crate::pointer_fx::Config;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const NOCTA: &str = "nocta-zeiger";
/// Kantenlänge der Vorschaubilder in Pixeln
const PREVIEW: u32 = 96;

/// Was eine Rolle zeigt
pub enum Look {
    /// Form, die Nocta selbst zeichnet
    Drawn(Shape),
    Frames(Frames),
}

/// Datei zu einer Quelle; None, wenn sie fehlt oder aus dem Theme-Ordner hinausführt
fn file(source: &str) -> Option<PathBuf> {
    let (theme, rest) = source.split_once('/')?;
    let bad = |p: &str| p.is_empty() || p == "." || p == "..";
    if source.contains(char::is_control) || source.split('/').any(bad) {
        return None;
    }
    let in_theme = |rest: &str| {
        let sub = if rest.starts_with("nocta/") { PathBuf::from(rest) } else { Path::new("cursors").join(rest) };
        theme_dirs().into_iter().map(|d| d.join(theme).join(&sub)).find(|p| p.is_file())
    };
    // Themes ohne eigene greifende Hand: deren Link-Hand
    in_theme(rest).or_else(|| Shape::from_name(rest).filter(|s| s.is_hand()).and_then(|_| in_theme("pointer")))
}

pub fn load(source: &str) -> Option<Look> {
    if let Some(shape) = source.strip_prefix(NOCTA).and_then(|r| r.strip_prefix('/')) {
        return Shape::from_name(shape).map(Look::Drawn);
    }
    let data = std::fs::read(file(source)?).ok()?;
    read_xcursor(&data).or_else(|| read_cursor(&data)).map(Look::Frames)
}

/// Bild einer Rolle: einzeln gewählte Datei, sonst das ganze Theme, sonst Nocta
pub fn look(c: &Config, role: Shape) -> Look {
    let theme = || {
        let data = crate::cursor::theme_file(c.theme.as_deref()?, role)?;
        read_xcursor(&data).map(Look::Frames)
    };
    c.roles.get(role.name()).and_then(|s| load(s)).or_else(theme).unwrap_or(Look::Drawn(role))
}

/// Zeiger dieses Benutzers als XCursor-Theme für Apps mit eigenen Zeigerbildern
pub fn write_theme(c: &Config, dir: &Path) -> std::io::Result<()> {
    crate::cursor::write_xcursor_theme(dir)?;
    for role in ALL {
        let data = match look(c, role) {
            Look::Drawn(s) if s == role => continue,
            Look::Drawn(s) => crate::cursor::xcursor_file(s),
            Look::Frames(f) => f.to_xcursor(),
        };
        crate::cursor::write_shape(&dir.join("cursors"), role, &data)?;
    }
    Ok(())
}

fn cache_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    Some(base.join("nocta").join("zeiger"))
}

fn preview_image(look: &Look) -> Option<XImage> {
    let img = match look {
        Look::Drawn(s) => {
            let i = crate::cursor::draw(*s, PREVIEW as f32 / crate::cursor::CANVAS, 0.1);
            XImage { nominal: PREVIEW, width: i.size.0 as u32, height: i.size.1 as u32, hot: (0, 0), delay: 0, pixels: i.pixels }
        }
        Look::Frames(f) => f.0.first()?.last()?.clone(),
    };
    // Leeren Rand weg, damit alle Zeiger in der Auswahl gleich groß wirken
    let (l, t, r, b) = bbox(&img).unwrap_or((0, 0, img.width, img.height));
    let row = |y: u32| ((y * img.width + l) * 4) as usize..((y * img.width + r) * 4) as usize;
    let pixels = (t..b).flat_map(|y| img.pixels[row(y)].iter().copied()).collect();
    let cut = XImage { nominal: (r - l).max(b - t), width: r - l, height: b - t, pixels, ..img };
    Some(if cut.nominal > PREVIEW { shrink(&cut, PREVIEW as f32) } else { cut })
}

/// Vorschaubild anlegen, falls es fehlt oder die Datei neuer ist: (Pfad, animiert)
fn preview(source: &str) -> Option<(PathBuf, bool)> {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    source.hash(&mut h);
    match file(source) {
        Some(f) => {
            let m = std::fs::metadata(&f).ok()?;
            (m.modified().ok(), m.len()).hash(&mut h);
        }
        None => crate::cursor::style().name().hash(&mut h),
    }
    let dir = cache_dir()?;
    // Ob sich der Zeiger bewegt, steht im Namen: Dann muss beim nächsten Mal nichts gelesen werden
    let path = |moving: bool| dir.join(format!("{:016x}{}.png", h.finish(), if moving { "-a" } else { "" }));
    if let Some(moving) = [false, true].into_iter().find(|m| path(*m).is_file()) {
        return Some((path(moving), moving));
    }
    let look = load(source)?;
    let moving = match &look {
        Look::Drawn(s) => s.animated(),
        Look::Frames(f) => f.0.len() > 1,
    };
    std::fs::create_dir_all(&dir).ok()?;
    std::fs::write(path(moving), encode_png(&preview_image(&look)?)?).ok()?;
    Some((path(moving), moving))
}

fn entry(source: String, name: &str) -> Option<Value> {
    let (path, moving) = preview(&source)?;
    Some(json!({"source": source, "name": name, "preview": path, "animated": moving}))
}

/// Dateien unterhalb von `dir`: Unterordner → Dateinamen
fn library(dir: &Path, prefix: &str, out: &mut BTreeMap<String, Vec<String>>) {
    let mut files = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(name) = e.file_name().into_string() else { continue };
        match e.file_type() {
            Ok(t) if t.is_dir() => library(&e.path(), &format!("{prefix}{name}/"), out),
            Ok(t) if t.is_file() => files.push(name),
            _ => {}
        }
    }
    if !files.is_empty() {
        files.sort_by_key(|f| f.to_lowercase());
        out.insert(prefix.to_string(), files);
    }
}

/// Alles, was die Auswahl in den Einstellungen braucht: Rollen mit ihrem Bild und alle Zeiger zum
/// Aussuchen, nach Paket und Fassung
pub fn list(c: &Config) -> Value {
    let roles: Vec<Value> = ALL
        .into_iter()
        .map(|r| {
            let chosen = c.roles.get(r.name()).filter(|s| load(s).is_some());
            let themed = || c.theme.as_ref().filter(|t| crate::cursor::theme_file(t, r).is_some()).map(|t| format!("{t}/{}", r.name()));
            let shown = chosen.cloned().or_else(themed).unwrap_or_else(|| format!("{NOCTA}/{}", r.name()));
            let img = preview(&shown).map(|p| p.0);
            json!({"role": r.name(), "source": chosen, "shown": shown, "preview": img})
        })
        .collect();
    let drawn: Vec<Value> = ALL.into_iter().filter_map(|r| entry(format!("{NOCTA}/{}", r.name()), r.name())).collect();
    let mut packs = vec![json!({"name": NOCTA, "label": "Nocta", "own": false, "variants": [{"name": "", "cursors": drawn}]})];
    let mut others = Vec::new();
    for theme in crate::cursor::installed_themes().into_iter().filter(|t| t != NOCTA) {
        let Some(dir) = theme_dirs().into_iter().map(|d| d.join(&theme)).find(|d| d.join("cursors").is_dir()) else { continue };
        let own = is_ours(&dir);
        let (mut found, mut base) = (BTreeMap::new(), format!("{theme}/{LIBRARY}/"));
        library(&dir.join(LIBRARY), "", &mut found);
        if found.is_empty() {
            base = format!("{theme}/");
            library(&dir.join("cursors"), "", &mut found);
        }
        let variants: Vec<Value> = found
            .into_iter()
            .map(|(sub, files)| {
                let stem = |f: &str| {
                    f.rsplit_once('.').filter(|(_, e)| matches!(*e, "cur" | "ani" | "CUR" | "ANI")).map_or(f, |(s, _)| s).to_string()
                };
                let cursors: Vec<Value> = files.iter().filter_map(|f| entry(format!("{base}{sub}{f}"), &stem(f))).collect();
                json!({"name": sub.trim_end_matches('/').replace('/', " · "), "cursors": cursors})
            })
            .collect();
        let pack = json!({"name": theme, "label": theme, "own": own, "variants": variants});
        if own {
            packs.push(pack)
        } else {
            others.push(pack)
        }
    }
    packs.extend(others);
    json!({"ok": true, "roles": roles, "packs": packs})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_stay_inside_the_theme() {
        for bad in ["../x/default", "Adwaita/../../passwd", "Adwaita//default", "Adwaita", "", "/etc/passwd", "a/b\nshake=off"] {
            assert!(file(bad).is_none() && load(bad).is_none(), "{bad:?}");
        }
        assert!(matches!(load("nocta-zeiger/text"), Some(Look::Drawn(Shape::Text))));
        assert!(load("nocta-zeiger/quatsch").is_none());
    }

    #[test]
    fn previews_are_cut_to_the_pointer() {
        let mut px = vec![0u8; 256 * 256 * 4];
        for y in 10..210 {
            for x in 20..120 {
                px[(y * 256 + x) * 4..][..4].copy_from_slice(&[1, 2, 3, 255]);
            }
        }
        let i = XImage { nominal: 192, width: 256, height: 256, hot: (0, 0), delay: 0, pixels: px };
        let p = preview_image(&Look::Frames(Frames(vec![vec![i]]))).unwrap();
        assert_eq!((p.width, p.height), (48, 96));
        assert!(p.pixels.chunks_exact(4).all(|c| c[3] == 255));
    }
}
