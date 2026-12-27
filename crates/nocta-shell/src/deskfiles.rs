//! Dateien auf dem Desktop (D-169): Ordner „Schreibtisch“ lesen, Symbole ins Raster setzen,
//! Dateien kopieren, verschieben, umbenennen und in den Papierkorb legen. Gezeichnet und bedient
//! wird das in `nocta-widgets`. Plätze in `~/.config/nocta/desktop-icons`.

use crate::desktop;
use nocta_i18n::tr;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use tiny_skia::{Pixmap, Transform};

/// Maße einer Rasterzelle und des Symbols darin
pub const CELL: (i32, i32) = (104, 112);
pub const ICON: i32 = 52;

pub type Cell = (i32, i32);

// ---- Ordner ------------------------------------------------------------------------------------

/// Der Ordner „Schreibtisch“ laut xdg-user-dirs; `None`, wenn es keinen gibt
pub fn dir() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let conf = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config"));
    let named = std::fs::read_to_string(conf.join("user-dirs.dirs")).ok().and_then(|t| user_dir(&t, &home));
    // Zeigt der Eintrag auf den persönlichen Ordner, ist der Schreibtisch abgeschaltet
    named.into_iter().filter(|d| *d != home).chain(["Schreibtisch", "Desktop"].map(|n| home.join(n))).find(|d| d.is_dir())
}

fn user_dir(conf: &str, home: &Path) -> Option<PathBuf> {
    let v = conf.lines().find_map(|l| l.trim().strip_prefix("XDG_DESKTOP_DIR="))?.trim().trim_matches('"');
    Some(match v.strip_prefix("$HOME") {
        Some(rest) => home.join(rest.trim_matches('/')),
        None => PathBuf::from(v.trim_end_matches('/')),
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Dateiname, zugleich der Schlüssel für Platz und Auswahl
    pub name: String,
    pub path: PathBuf,
    /// Angezeigter Name (bei Startern der Name der App)
    pub label: String,
    pub folder: bool,
    /// Starter: `.desktop`-Datei, die ausführbar ist. Ohne das Recht gilt sie als gewöhnliche Datei,
    /// damit ein Download nicht als App getarnt startet.
    pub app: Option<desktop::App>,
}

/// Sichtbarer Inhalt, Ordner zuerst, dann nach Namen
pub fn list(dir: &Path) -> Vec<Entry> {
    let lang = if nocta_i18n::german() { "de" } else { "en" };
    let mut v: Vec<Entry> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            // Namen, die kein gültiges UTF-8 sind, zeigt der Dateimanager
            let name = e.file_name().into_string().ok()?;
            if name.starts_with('.') || name.eq_ignore_ascii_case("desktop.ini") {
                return None;
            }
            let path = e.path();
            let meta = std::fs::metadata(&path).ok();
            let folder = meta.as_ref().is_some_and(|m| m.is_dir());
            let runs = meta.is_some_and(|m| m.is_file() && m.permissions().mode() & 0o100 != 0);
            let app = name
                .strip_suffix(".desktop")
                .filter(|_| runs)
                .and_then(|id| desktop::parse(id, &std::fs::read_to_string(&path).ok()?, lang));
            let label = app.as_ref().map_or(name.clone(), |a| a.name.clone());
            Some(Entry { name, path, label, folder, app })
        })
        .collect();
    v.sort_by_key(|e| (!e.folder, e.label.to_lowercase(), e.name.clone()));
    v
}

/// Art einer Datei für ihr Symbol, wie im Dateimanager (apps/files/fs.cpp), hier nach Endung
pub fn kind(e: &Entry) -> &'static str {
    if e.folder {
        return "folder";
    }
    match ext(&e.name).as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "tif" | "tiff" | "heic" | "avif" | "ico" => "image",
        "mp3" | "flac" | "ogg" | "opus" | "wav" | "m4a" | "aac" | "wma" => "audio",
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" | "wmv" => "video",
        "pdf" => "pdf",
        "zip" | "tar" | "gz" | "tgz" | "7z" | "xz" | "bz2" | "zst" | "rar" | "deb" => "archive",
        "c" | "h" | "cpp" | "hpp" | "py" | "rs" | "js" | "ts" | "json" | "sh" | "toml" | "html" | "css" | "qml" => "code",
        "txt" | "md" | "log" | "csv" | "ini" | "conf" | "xml" | "yml" | "yaml" => "text",
        "exe" | "com" | "msi" | "appimage" | "run" => "exec",
        _ => "other",
    }
}

pub fn ext(name: &str) -> String {
    name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty()).map_or(String::new(), |(_, e)| e.to_lowercase())
}

// ---- Symbol ------------------------------------------------------------------------------------

/// Symbol wie im Dateimanager (apps/files/qml/FileIcon.qml), gleiche Formen im 56er-Raster.
/// Das Etikett mit der Endung schreibt der Aufrufer darauf ([`TAG`]).
pub fn icon_svg(kind: &str) -> String {
    let tint = match kind {
        "folder" | "exec" => "#5EE8D2",
        "image" => "#C4644D",
        "audio" => "#B8963A",
        "video" => "#E07A93",
        "text" => "#BCCDD0",
        "code" => "#8CCBF2",
        "pdf" => "#FF9A80",
        "archive" => "#FFD866",
        _ => "#8FA4A9",
    };
    let body = if kind == "folder" {
        r##"<defs><linearGradient id="g" x1="0" y1="18" x2="0" y2="48" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#7AF0DC"/><stop offset="1" stop-color="#2FB5A3"/></linearGradient></defs>
<path d="M6 42V13a4 4 0 0 1 4-4h11l4 4h21a4 4 0 0 1 4 4v25z" fill="#2A9D8F"/>
<rect x="4" y="18" width="48" height="30" rx="5" fill="url(#g)"/>
<rect x="4.5" y="18.5" width="47" height="29" rx="4.5" fill="none" stroke="#fff" stroke-opacity=".55"/>
<rect x="8" y="43" width="40" height="1.5" fill-opacity=".12"/>"##
            .to_string()
    } else {
        let sign = match kind {
            "image" => r#"<path d="M16 28L22 21L26 25L30 20L38 28"/><circle cx="20" cy="15" r="2" class="f"/>"#,
            "audio" => {
                r#"<path d="M24 26V13L33 11V24"/><circle cx="22" cy="26" r="2.5" class="f"/><circle cx="31" cy="24" r="2.5" class="f"/>"#
            }
            "video" => r#"<path d="M23 13L33 19.5L23 26Z" class="f"/>"#,
            "code" => r#"<path d="M22 14L17 19.5L22 25M32 14L37 19.5L32 25"/>"#,
            "archive" => r#"<path d="M27 9H29M27 13H29M27 17H29M27 21H29M27 25H29M27 29H29"/>"#,
            "exec" => r#"<path d="M18 15L23 19.5L18 24M26 24H34"/>"#,
            _ => r#"<path d="M17 13H38M17 18H38M17 23H38M17 28H30"/>"#,
        }
        .replace("class=\"f\"", &format!("fill=\"{tint}\" stroke=\"none\""));
        format!(
            r##"<defs><linearGradient id="g" x1="0" y1="4" x2="0" y2="52" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#3A4E5C"/><stop offset="1" stop-color="#1E2B35"/></linearGradient></defs>
<path d="M14 4H35L45 14V49a3 3 0 0 1-3 3H14a3 3 0 0 1-3-3V7a3 3 0 0 1 3-3z" fill="url(#g)" stroke="#fff" stroke-opacity=".35"/>
<path d="M35 4V12a2 2 0 0 0 2 2H45z" fill="#fff" fill-opacity=".28"/>
<rect x="11" y="34" width="34" height="12" fill="{tint}" fill-opacity=".9"/>
<g fill="none" stroke="{tint}" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">{sign}</g>"##
        )
    };
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 56 56" width="56" height="56">{body}</svg>"#)
}

/// Mitte des Etiketts im 56er-Raster
pub const TAG: (f32, f32) = (28.0, 40.2);

/// Symbol in `px` Pixeln Kantenlänge
pub fn icon(e: &Entry, px: u32) -> Option<Pixmap> {
    if let Some(a) = &e.app {
        return Some(crate::icons::for_app(&a.icon, &a.name, px));
    }
    let kind = kind(e);
    let tree = resvg::usvg::Tree::from_str(&icon_svg(kind), &resvg::usvg::Options::default()).ok()?;
    let mut out = Pixmap::new(px, px)?;
    let k = px as f32 / 56.0;
    resvg::render(&tree, Transform::from_scale(k, k), &mut out.as_mut());
    let tag: String = ext(&e.name).to_uppercase().chars().take(4).collect();
    if !e.folder && !tag.is_empty() {
        let ink = nocta_design::tokens().color("text-on-accent");
        let w = crate::text::measure(&tag, 8.0 * k, crate::text::Weight::SemiBold);
        crate::text::draw(&mut out, &tag, 8.0 * k, crate::text::Weight::SemiBold, TAG.0 * k - w / 2.0, TAG.1 * k, ink);
    }
    Some(out)
}

// ---- Raster ------------------------------------------------------------------------------------

/// Bereich eines Bildschirms, in dem Symbole liegen
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Area {
    pub fn cols(&self) -> i32 {
        (self.w / CELL.0).max(1)
    }
    pub fn rows(&self) -> i32 {
        (self.h / CELL.1).max(1)
    }
    pub fn has(&self, c: Cell) -> bool {
        (0..self.cols()).contains(&c.0) && (0..self.rows()).contains(&c.1)
    }
    /// Linke obere Ecke einer Zelle auf dem Bildschirm
    pub fn origin(&self, c: Cell) -> (i32, i32) {
        (self.x + c.0 * CELL.0, self.y + c.1 * CELL.1)
    }
    /// Zelle unter einem Punkt, auf das Raster begrenzt
    pub fn cell_at(&self, x: f64, y: f64) -> Cell {
        let f = |v: f64, o: i32, s: i32, n: i32| (((v - o as f64) / s as f64).floor() as i32).clamp(0, n - 1);
        (f(x, self.x, CELL.0, self.cols()), f(y, self.y, CELL.1, self.rows()))
    }
    /// Alle Zellen spaltenweise von oben links, wie unter Windows
    fn cells(self) -> impl Iterator<Item = Cell> {
        (0..self.cols()).flat_map(move |c| (0..self.rows()).map(move |r| (c, r)))
    }
}

/// Gespeicherte Plätze und ob die Symbole zu sehen sind
#[derive(Clone, Debug, PartialEq)]
pub struct Places {
    pub show: bool,
    pub cells: BTreeMap<String, Cell>,
}

impl Default for Places {
    fn default() -> Self {
        Places { show: true, cells: BTreeMap::new() }
    }
}

impl Places {
    pub fn path() -> Option<PathBuf> {
        crate::config_dir().map(|d| d.join("desktop-icons"))
    }

    pub fn load() -> Places {
        Self::path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| Self::parse(&t)).unwrap_or_default()
    }

    fn parse(t: &str) -> Places {
        let v: Value = serde_json::from_str(t).unwrap_or_default();
        let cell = |c: &Value| Some((c[0].as_i64()? as i32, c[1].as_i64()? as i32));
        let cells = v["cells"].as_object().into_iter().flatten().filter_map(|(k, c)| Some((k.clone(), cell(c)?))).collect();
        Places { show: v["show"].as_bool().unwrap_or(true), cells }
    }

    fn text(&self) -> String {
        let cells: serde_json::Map<String, Value> = self.cells.iter().map(|(k, c)| (k.clone(), json!([c.0, c.1]))).collect();
        json!({"show": self.show, "cells": cells}).to_string()
    }

    pub fn save(&self) -> std::io::Result<()> {
        Self::path().map_or(Ok(()), |p| crate::write_atomic(&p, &self.text()))
    }

    /// Jeder Datei eine freie Zelle geben. Gespeicherte Plätze bleiben gespeichert, auch wenn sie
    /// gerade nicht gehen (kleinerer Bildschirm, Widget darüber); neue Dateien bekommen einen.
    pub fn arrange(&mut self, names: &[String], area: Area, covered: impl Fn(Cell) -> bool) -> HashMap<String, Cell> {
        let mut out = HashMap::new();
        let mut used = HashSet::new();
        for n in names {
            if let Some(c) = self.cells.get(n).copied().filter(|c| area.has(*c) && !covered(*c)) {
                if used.insert(c) {
                    out.insert(n.clone(), c);
                }
            }
        }
        let mut free = area.cells().filter(|c| !covered(*c) && !used.contains(c)).collect::<Vec<_>>().into_iter();
        // Voller Schirm: Der Rest liegt übereinander in der letzten Zelle, bis wieder Platz ist
        let last = (area.cols() - 1, area.rows() - 1);
        for n in names {
            if !out.contains_key(n) {
                let c = free.next();
                out.insert(n.clone(), c.unwrap_or(last));
                if let Some(c) = c {
                    self.cells.entry(n.clone()).or_insert(c);
                }
            }
        }
        out
    }

    /// Die Dateien `moved` um `by` Zellen verschieben; belegte Zellen weichen auf die nächste freie aus
    pub fn shift(&mut self, shown: &HashMap<String, Cell>, moved: &[String], by: Cell, area: Area, covered: impl Fn(Cell) -> bool) {
        let mut used: HashSet<Cell> = shown.iter().filter(|(n, _)| !moved.contains(n)).map(|(_, c)| *c).collect();
        for n in moved {
            let Some(c) = shown.get(n) else { continue };
            let want = ((c.0 + by.0).clamp(0, area.cols() - 1), (c.1 + by.1).clamp(0, area.rows() - 1));
            if let Some(c) = nearest(want, area, |c| used.contains(&c) || covered(c)) {
                used.insert(c);
                self.cells.insert(n.clone(), c);
            }
        }
    }
}

/// Nächste Zelle zu `want`, die nicht `taken` ist
pub fn nearest(want: Cell, area: Area, taken: impl Fn(Cell) -> bool) -> Option<Cell> {
    area.cells().filter(|c| !taken(*c)).min_by_key(|c| (c.0 - want.0).pow(2) + (c.1 - want.1).pow(2))
}

/// Zeilen eines Namens unter dem Symbol: höchstens zwei, bevorzugt an Leerzeichen getrennt
pub fn wrap(s: &str, max: f32, width: impl Fn(&str) -> f32, ellipsize: impl Fn(&str) -> String) -> Vec<String> {
    if width(s) <= max {
        return vec![s.to_string()];
    }
    let mut cut = 0;
    let mut space = None;
    for (i, c) in s.char_indices() {
        let end = i + c.len_utf8();
        if width(&s[..end]) > max {
            break;
        }
        cut = end;
        if matches!(c, ' ' | '-' | '_') {
            space = Some(end);
        }
    }
    let cut = space.unwrap_or(cut.max(s.chars().next().map_or(0, char::len_utf8)));
    vec![s[..cut].trim_end().to_string(), ellipsize(s[cut..].trim_start())]
}

/// Alle Zeilen eines Namens, für die ausgewählte Datei
pub fn wrap_full(s: &str, max: f32, width: impl Fn(&str) -> f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut rest = s.to_string();
    loop {
        let mut v = wrap(&rest, max, &width, |s| s.to_string());
        let tail = if v.len() > 1 { v.pop() } else { None };
        lines.append(&mut v);
        match tail {
            Some(t) if !t.is_empty() => rest = t,
            _ => return lines,
        }
    }
}

// ---- Dateien bewegen ---------------------------------------------------------------------------

/// Freier Name in `dir`: „Name“, „Name (Kopie)“, „Name (Kopie 2)“ …
fn free_name(dir: &Path, name: &str) -> PathBuf {
    let taken = |p: &Path| p.symlink_metadata().is_ok();
    let first = dir.join(name);
    if !taken(&first) {
        return first;
    }
    let (stem, end) = match name.rsplit_once('.').filter(|(s, _)| !s.is_empty() && !first.is_dir()) {
        Some((s, e)) => (s, format!(".{e}")),
        None => (name, String::new()),
    };
    let copy = tr("Kopie");
    (1..)
        .map(|i| dir.join(if i == 1 { format!("{stem} ({copy}){end}") } else { format!("{stem} ({copy} {i}){end}") }))
        .find(|p| !taken(p))
        .expect("endlose Folge")
}

/// Kopiert oder verschiebt nach `dir`; liefert die neuen Pfade und wie viele nicht gingen.
/// Überschreibt nie etwas.
pub fn paste(paths: &[PathBuf], dir: &Path, mv: bool) -> (Vec<PathBuf>, usize) {
    let (mut done, mut failed) = (Vec::new(), 0);
    for p in paths {
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
            failed += 1;
            continue;
        };
        if mv && p.parent() == Some(dir) {
            continue; // liegt schon dort
        }
        // Ein Ordner passt nicht in sich selbst
        let inside = p.is_dir() && dir.canonicalize().ok().zip(p.canonicalize().ok()).is_some_and(|(d, p)| d.starts_with(p));
        let to = free_name(dir, name);
        let copy = || std::process::Command::new("cp").args(["-a", "-T", "--"]).arg(p).arg(&to).status().is_ok_and(|s| s.success());
        let ok = !inside
            && if mv {
                // Auf ein anderes Laufwerk: erst ganz kopieren, dann das Original entfernen
                std::fs::rename(p, &to).is_ok() || (p.symlink_metadata().is_ok() && copy() && remove(p))
            } else {
                copy()
            };
        if ok {
            done.push(to);
        } else {
            failed += 1;
        }
    }
    (done, failed)
}

fn remove(p: &Path) -> bool {
    let dir = p.symlink_metadata().is_ok_and(|m| m.is_dir());
    if dir { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) }.is_ok()
}

/// Ziehen verschiebt auf demselben Laufwerk und kopiert auf ein anderes
pub fn same_disk(paths: &[PathBuf], dir: &Path) -> bool {
    let Ok(d) = std::fs::metadata(dir) else { return false };
    !paths.is_empty() && paths.iter().all(|p| p.symlink_metadata().is_ok_and(|m| m.dev() == d.dev()))
}

/// In den Papierkorb des Nutzers (freedesktop-Spezifikation); liefert, wie viele nicht gingen.
/// Nie endgültig löschen: Klappt das Verschieben nicht, bleibt die Datei liegen.
pub fn trash(paths: &[PathBuf]) -> usize {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/share")))
        .map(|d| d.join("Trash"));
    base.map_or(paths.len(), |b| paths.iter().filter(|p| trash_one(p, &b).is_err()).count())
}

fn trash_one(p: &Path, base: &Path) -> std::io::Result<()> {
    use std::io::Write;
    let (files, info) = (base.join("files"), base.join("info"));
    for d in [&files, &info] {
        std::fs::create_dir_all(d)?;
    }
    let name = p.file_name().and_then(|n| n.to_str()).ok_or(std::io::ErrorKind::InvalidInput)?;
    // Die Angabe wird zuerst und nur neu angelegt, sie reserviert den Namen
    for i in 1.. {
        let n = if i == 1 { name.to_string() } else { format!("{name}.{i}") };
        let note = info.join(format!("{n}.trashinfo"));
        let mut f = match std::fs::File::options().write(true).create_new(true).open(&note) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let to = files.join(&n);
        if to.symlink_metadata().is_ok() {
            let _ = std::fs::remove_file(&note);
            continue;
        }
        let when = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S");
        let r = write!(f, "[Trash Info]\nPath={}\nDeletionDate={when}\n", encode(p)).and_then(|_| std::fs::rename(p, &to));
        if r.is_err() {
            let _ = std::fs::remove_file(&note);
        }
        return r;
    }
    unreachable!()
}

/// Neuer Ordner mit freiem Namen
pub fn make_folder(dir: &Path) -> std::io::Result<PathBuf> {
    let base = tr("Neuer Ordner");
    for i in 1.. {
        let p = dir.join(if i == 1 { base.to_string() } else { format!("{base} {i}") });
        match std::fs::create_dir(&p) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            r => return r.map(|_| p),
        }
    }
    unreachable!()
}

/// Umbenennen im selben Ordner; `None`, wenn der Name vergeben oder ungültig ist
pub fn rename(p: &Path, name: &str) -> Option<PathBuf> {
    let name = name.trim();
    if name.is_empty() || name == "." || name == ".." || name.contains('/') {
        return None;
    }
    let to = p.with_file_name(name);
    if to == p {
        return Some(to);
    }
    (to.symlink_metadata().is_err() && std::fs::rename(p, &to).is_ok()).then_some(to)
}

// ---- Austausch mit anderen Programmen ----------------------------------------------------------

pub const URIS: &str = "text/uri-list";
pub const GNOME: &str = "x-special/gnome-copied-files";
pub const KDE_CUT: &str = "application/x-kde-cutselection";
pub const PORTAL: &str = "application/vnd.portal.filetransfer";
pub const PLAIN: [&str; 2] = ["text/plain;charset=utf-8", "text/plain"];

/// Pfad mit %-Kodierung, `/` bleibt
pub fn encode(p: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let keep = |b: u8| b.is_ascii_alphanumeric() || b"/-_.~".contains(&b);
    p.as_os_str().as_bytes().iter().map(|&b| if keep(b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Inhalt für eine der angebotenen Arten (das Dateiportal ausgenommen)
pub fn data_for(mime: &str, paths: &[PathBuf], cut: bool) -> String {
    let uris = paths.iter().map(|p| format!("file://{}", encode(p)));
    match mime {
        URIS => uris.map(|u| u + "\r\n").collect(),
        GNOME => std::iter::once(if cut { "cut" } else { "copy" }.to_string()).chain(uris).collect::<Vec<_>>().join("\n"),
        KDE_CUT => if cut { "1" } else { "0" }.into(),
        _ => paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n"),
    }
}

/// Dateien aus der GNOME-Art („cut“ oder „copy“, dann Adressen) oder einer uri-list
pub fn parse_data(text: &str) -> Option<(Vec<PathBuf>, bool)> {
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    let (list, cut) = match first.trim() {
        "cut" => (rest, true),
        "copy" => (rest, false),
        _ => (text, false),
    };
    Some((crate::clipboard::file_list(list)?, cut))
}

/// Schlüssel des Dateiportals: Flatpak-Apps sehen die Pfade des Systems nicht und holen sich die
/// Dateien damit ab.
pub fn portal_key(paths: &[PathBuf]) -> zbus::Result<String> {
    use zbus::zvariant::{Fd, Value as V};
    let bus = portal_bus()?;
    let proxy = zbus::blocking::Proxy::new(
        bus,
        "org.freedesktop.portal.Documents",
        "/org/freedesktop/portal/documents",
        "org.freedesktop.portal.FileTransfer",
    )?;
    let opts: HashMap<&str, V> = HashMap::from([("writable", V::from(false)), ("autostop", V::from(false))]);
    let key: String = proxy.call("StartTransfer", &(opts,))?;
    let files: Vec<std::fs::File> = paths.iter().map(std::fs::File::open).collect::<Result<_, _>>()?;
    // Das Portal nimmt höchstens 16 Dateien je Aufruf
    for part in files.chunks(16) {
        let fds: Vec<Fd> = part.iter().map(Fd::from).collect();
        proxy.call::<_, _, ()>("AddFiles", &(&key, fds, HashMap::<&str, V>::new()))?;
    }
    Ok(key)
}

/// Eine Verbindung für die ganze Laufzeit: Mit ihr endet auch die Freigabe
fn portal_bus() -> zbus::Result<&'static zbus::blocking::Connection> {
    static BUS: std::sync::OnceLock<zbus::blocking::Connection> = std::sync::OnceLock::new();
    if BUS.get().is_none() {
        let _ = BUS.set(zbus::blocking::Connection::session()?);
    }
    Ok(BUS.get().expect("eben gesetzt"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nocta-desk-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    const AREA: Area = Area { x: 10, y: 60, w: 3 * CELL.0 + 5, h: 2 * CELL.1 + 5 };

    fn names(n: &[&str]) -> Vec<String> {
        n.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn finds_the_desktop_folder() {
        let h = Path::new("/home/x");
        assert_eq!(user_dir("# c\nXDG_DESKTOP_DIR=\"$HOME/Schreibtisch\"\n", h), Some("/home/x/Schreibtisch".into()));
        assert_eq!(user_dir("XDG_DESKTOP_DIR=\"$HOME/\"", h), Some("/home/x".into()));
        assert_eq!(user_dir("XDG_DESKTOP_DIR=\"/mnt/d\"", h), Some("/mnt/d".into()));
        assert_eq!(user_dir("", h), None);
    }

    #[test]
    fn only_executable_desktop_files_are_launchers() {
        let d = tmp("list");
        let entry = "[Desktop Entry]\nType=Application\nName=Spiel\nExec=true\n";
        for (n, mode) in [("a.desktop", 0o755), ("b.desktop", 0o644)] {
            std::fs::write(d.join(n), entry).unwrap();
            std::fs::set_permissions(d.join(n), std::fs::Permissions::from_mode(mode)).unwrap();
        }
        std::fs::create_dir(d.join("Zeug")).unwrap();
        std::fs::write(d.join(".versteckt"), "").unwrap();
        let l = list(&d);
        assert_eq!(l.iter().map(|e| e.label.as_str()).collect::<Vec<_>>(), ["Zeug", "b.desktop", "Spiel"]);
        assert!(l[1].app.is_none() && l[2].app.is_some());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn every_kind_has_a_picture() {
        for k in ["folder", "image", "audio", "video", "text", "code", "pdf", "archive", "exec", "other"] {
            assert!(resvg::usvg::Tree::from_str(&icon_svg(k), &Default::default()).is_ok(), "{k}");
        }
    }

    #[test]
    fn places_stay_and_new_files_fill_gaps() {
        let mut p = Places::default();
        let shown = p.arrange(&names(&["a", "b", "c"]), AREA, |_| false);
        assert_eq!((shown["a"], shown["b"], shown["c"]), ((0, 0), (0, 1), (1, 0)));
        // b verschwindet, d kommt: a und c bleiben liegen
        let shown = p.arrange(&names(&["a", "c", "d"]), AREA, |_| false);
        assert_eq!((shown["a"], shown["c"], shown["d"]), ((0, 0), (1, 0), (0, 1)));
        // Ein Widget über a: a weicht aus und kehrt zurück, sobald es weg ist
        assert_ne!(p.arrange(&names(&["a", "c", "d"]), AREA, |c| c == (0, 0))["a"], (0, 0));
        assert_eq!(p.arrange(&names(&["a", "c", "d"]), AREA, |_| false)["a"], (0, 0));
        assert_eq!(Places::parse(&p.text()), p);
        assert!(Places::parse("kaputt").show);
        // Mehr Dateien als Zellen: alle bleiben erreichbar
        let many: Vec<String> = (0..9).map(|i| i.to_string()).collect();
        assert_eq!(Places::default().arrange(&many, AREA, |_| false).len(), 9);
    }

    #[test]
    fn moving_icons_never_stacks_them() {
        let mut p = Places::default();
        let all = names(&["a", "b", "c", "d"]);
        let shown = p.arrange(&all, AREA, |_| false);
        p.shift(&shown, &names(&["a", "b"]), (1, 0), AREA, |_| false);
        let after = p.arrange(&all, AREA, |_| false);
        assert_eq!((after["c"], after["d"]), (shown["c"], shown["d"]));
        assert_eq!(after.values().collect::<HashSet<_>>().len(), 4);
        p.shift(&after, &names(&["c"]), (9, 9), AREA, |_| false);
        assert!(AREA.has(p.cells["c"]));
    }

    #[test]
    fn names_wrap_to_two_lines() {
        let w = |s: &str| s.chars().count() as f32;
        let e = |s: &str| s.chars().take(10).collect::<String>();
        assert_eq!(wrap("kurz", 10.0, w, e), ["kurz"]);
        assert_eq!(wrap("Meine lange Datei.txt", 10.0, w, e), ["Meine", "lange Date"]);
        assert_eq!(wrap("ÄÄÄÄÄÄÄÄÄÄÄÄ", 10.0, w, e), ["ÄÄÄÄÄÄÄÄÄÄ", "ÄÄ"]);
        assert_eq!(wrap_full("bericht-2026-12-27-020002.txt", 10.0, w), ["bericht-", "2026-12-", "27-", "020002.txt"]);
        assert_eq!(wrap_full("kurz", 10.0, w), ["kurz"]);
    }

    #[test]
    fn copies_and_moves_without_overwriting() {
        let d = tmp("paste");
        let (a, b) = (d.join("a"), d.join("b"));
        std::fs::create_dir_all(a.join("Ordner")).unwrap();
        std::fs::create_dir(&b).unwrap();
        std::fs::write(a.join("x.txt"), "neu").unwrap();
        std::fs::write(b.join("x.txt"), "alt").unwrap();
        let (done, failed) = paste(&[a.join("x.txt"), a.join("fehlt")], &b, false);
        assert_eq!((done.len(), failed), (1, 1));
        assert_eq!(std::fs::read_to_string(b.join("x.txt")).unwrap(), "alt");
        assert_eq!(std::fs::read_to_string(&done[0]).unwrap(), "neu");
        assert!(a.join("x.txt").exists());
        // In sich selbst geht nicht, und nichts geht dabei verloren
        assert_eq!(paste(&[a.clone()], &a.join("Ordner"), true).1, 1);
        assert!(a.join("x.txt").exists());
        assert_eq!(paste(&[a.join("x.txt")], &a, true), (vec![], 0));
        assert_eq!(paste(&[a.join("Ordner")], &b, true), (vec![b.join("Ordner")], 0));
        assert!(!a.join("Ordner").exists());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn trash_keeps_everything() {
        let d = tmp("trash");
        for text in ["1", "2"] {
            std::fs::write(d.join("ä b.txt"), text).unwrap();
            trash_one(&d.join("ä b.txt"), &d.join("T")).unwrap();
        }
        assert_eq!(std::fs::read_to_string(d.join("T/files/ä b.txt")).unwrap(), "1");
        assert_eq!(std::fs::read_to_string(d.join("T/files/ä b.txt.2")).unwrap(), "2");
        assert!(std::fs::read_to_string(d.join("T/info/ä b.txt.trashinfo")).unwrap().contains("%C3%A4%20b.txt\nDeletionDate="));
        assert!(trash_one(&d.join("fehlt"), &d.join("T")).is_err());
        assert_eq!(std::fs::read_dir(d.join("T/info")).unwrap().count(), 2);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn renames_only_to_free_valid_names() {
        let d = tmp("rename");
        std::fs::write(d.join("a"), "").unwrap();
        std::fs::write(d.join("b"), "").unwrap();
        assert!(["", "b", "x/y", ".."].iter().all(|n| rename(&d.join("a"), n).is_none()));
        assert_eq!(rename(&d.join("a"), "c"), Some(d.join("c")));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn file_lists_survive_the_round_trip() {
        let p = vec![PathBuf::from("/t/ä b%.txt"), PathBuf::from("/t/c")];
        for (m, cut) in [(URIS, false), (GNOME, true), (GNOME, false)] {
            assert_eq!(parse_data(&data_for(m, &p, cut)), Some((p.clone(), cut)));
        }
        assert_eq!(parse_data("https://example.org"), None);
    }
}
