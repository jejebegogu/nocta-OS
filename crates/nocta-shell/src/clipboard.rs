//! Zwischenablage-Verlauf (Super+V, D-136): sammeln, ablegen, wieder einlegen. Gezeichnet wird er in
//! clipview.rs.
//!
//! `nocta-ctl clipboard watch` läuft in der Sitzung und ruft bei jeder Änderung über
//! `wl-paste --watch` einmal `nocta-ctl clipboard store` auf. Jeder Eintrag ist eine Datei im
//! Cache-Ordner, Bilder unverändert in voller Größe, daneben eine kleine Vorschau für die Liste:
//! `NUMMER-PRÜFSUMME[-BREITExHÖHE].ENDUNG` (höchste Nummer = neuester Eintrag).

use crate::wallpaper;
use nocta_design::picture;
use nocta_i18n::{tf, tr};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

/// So viele Einträge bleiben höchstens
const MAX_ENTRIES: usize = 200;
/// Größter einzelner Eintrag
const MAX_BYTES: usize = 100_000_000;
/// Größe aller Einträge zusammen
const MAX_TOTAL: u64 = 500_000_000;
/// So viel Text wird für Anzeige und Suche gelesen
const TEXT_HEAD: u64 = 4096;
/// Platz für ein Bild in der Liste (logische Pixel)
pub const PICTURE: (f32, f32) = (144.0, 64.0);
const PREVIEW: &str = "preview";
const URI_LIST: &str = "text/uri-list";

/// Bildtypen mit ihrer Endung; vorne steht, was Nocta selbst anzeigen kann
const IMAGES: [(&str, &str); 7] = [
    ("image/png", "png"),
    ("image/jpeg", "jpg"),
    ("image/webp", "webp"),
    ("image/gif", "gif"),
    ("image/bmp", "bmp"),
    ("image/tiff", "tiff"),
    ("image/svg+xml", "svg"),
];

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// Anfang des Textes
    Text(String),
    /// Breite und Höhe, falls bekannt
    Image(Option<(u32, u32)>),
    /// Kopierte Dateien
    Files(Vec<PathBuf>),
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub path: PathBuf,
    /// Prüfsumme des Inhalts; bleibt gleich, wenn der Eintrag wieder nach vorn kommt
    pub id: String,
    pub kind: Kind,
    pub time: SystemTime,
}

impl Entry {
    pub fn mime(&self) -> &'static str {
        match self.path.extension().and_then(|e| e.to_str()) {
            Some("uris") => URI_LIST,
            Some(e) => IMAGES.iter().find(|i| i.1 == e).map_or("text/plain", |i| i.0),
            None => "text/plain",
        }
    }

    pub fn preview(&self) -> PathBuf {
        self.path.with_extension(PREVIEW)
    }

    pub fn matches(&self, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        let any = |words: &[&str]| words.iter().any(|w| w.starts_with(&q));
        q.is_empty()
            || match &self.kind {
                Kind::Text(t) => t.to_lowercase().contains(&q),
                Kind::Image(_) => any(&["bild", "foto", "screenshot", "bildschirmfoto", "picture", "photo", "image"]),
                Kind::Files(f) => any(&["datei", "file"]) || f.iter().any(|p| p.to_string_lossy().to_lowercase().contains(&q)),
            }
    }
}

pub fn dir() -> Option<PathBuf> {
    let base =
        std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".cache")))?;
    Some(base.join("nocta/clipboard"))
}

/// `file://`-Adressen einer text/uri-list als Pfade; `None`, wenn etwas anderes darin steht
pub fn file_list(text: &str) -> Option<Vec<PathBuf>> {
    let lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    let files: Option<Vec<PathBuf>> = lines
        .map(|l| {
            let rest = l.strip_prefix("file://")?;
            Some(crate::player::percent_decode(&rest[rest.find('/')?..]))
        })
        .collect();
    files.filter(|f| !f.is_empty())
}

/// Dateiname → (Nummer, Prüfsumme, Maße)
fn parse_name(path: &Path) -> Option<(u64, String, Option<(u32, u32)>)> {
    let mut parts = path.file_stem()?.to_str()?.split('-');
    let (seq, id) = (parts.next()?.parse().ok()?, parts.next()?.to_string());
    let size = parts.next().and_then(|s| s.split_once('x')).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
    Some((seq, id, size))
}

/// Dateien der Einträge, neueste zuerst
fn files(dir: &Path) -> Vec<(u64, PathBuf)> {
    let known = |p: &Path| {
        let e = p.extension().and_then(|e| e.to_str()).unwrap_or("");
        e == "txt" || e == "uris" || IMAGES.iter().any(|i| i.1 == e)
    };
    let mut v: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| known(p))
        .filter_map(|p| Some((parse_name(&p)?.0, p)))
        .collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.0));
    v
}

/// Verlauf lesen, neueste zuerst
pub fn load(dir: &Path) -> Vec<Entry> {
    let read = |path: PathBuf| {
        let (_, id, size) = parse_name(&path)?;
        let text = |limit: u64| {
            let mut raw = Vec::new();
            std::fs::File::open(&path).ok()?.take(limit).read_to_end(&mut raw).ok()?;
            Some(String::from_utf8_lossy(&raw).into_owned())
        };
        let kind = match path.extension()?.to_str()? {
            "txt" => Kind::Text(text(TEXT_HEAD)?),
            "uris" => Kind::Files(file_list(&text(MAX_BYTES as u64)?)?),
            _ => Kind::Image(size),
        };
        let time = path.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        Some(Entry { path, id, kind, time })
    };
    files(dir).into_iter().filter_map(|(_, p)| read(p)).collect()
}

/// Endung zum Inhalt, wenn der Typ nicht bekannt ist (Übernahme); `None` für andere Binärdaten
fn sniff(data: &[u8]) -> Option<&'static str> {
    let text = std::str::from_utf8(data).ok();
    Some(match data {
        [0x89, b'P', b'N', b'G', ..] => "png",
        [0xFF, 0xD8, ..] => "jpg",
        [b'G', b'I', b'F', b'8', ..] => "gif",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "webp",
        [b'B', b'M', ..] if text.is_none() => "bmp",
        _ if file_list(text?).is_some() => "uris",
        _ => "txt",
    })
}

/// Nur für den Benutzer lesbar schreiben und erst fertig benennen
fn write_private(to: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let tmp = to.with_extension(format!("tmp{}", std::process::id()));
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
    let done = f.write_all(data).and_then(|_| std::fs::rename(&tmp, to));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

fn private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)
}

fn remove(path: &Path) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(path.with_extension(PREVIEW));
}

/// Inhalt vorn in den Verlauf legen. Gibt es ihn schon, rückt der alte Eintrag nach vorn.
pub fn add(dir: &Path, ext: &str, data: &[u8]) -> std::io::Result<()> {
    if data.len() > MAX_BYTES || data.iter().all(u8::is_ascii_whitespace) {
        return Ok(());
    }
    private_dir(dir)?;
    let old = files(dir);
    let seq = old.first().map_or(1, |e| e.0 + 1);
    let sum = data.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3));
    let id = format!("{sum:016x}");
    if let Some((_, from)) = old.iter().find(|(_, p)| parse_name(p).is_some_and(|n| n.1 == id)) {
        let name = from.file_name().and_then(|n| n.to_str()).and_then(|n| n.split_once('-')).map_or("", |n| n.1);
        let to = dir.join(format!("{seq:08}-{name}"));
        let _ = std::fs::rename(from.with_extension(PREVIEW), to.with_extension(PREVIEW));
        std::fs::rename(from, &to)?;
        return std::fs::File::options().append(true).open(&to)?.set_modified(SystemTime::now());
    }
    // Vorschau: das Bild selbst oder die eine kopierte Bilddatei
    // Reicht bis 300 % Zoom
    let limits = ((PICTURE.0 * 3.0) as i32, (PICTURE.1 * 3.0) as i32);
    let small = match ext {
        "txt" => None,
        "uris" => std::str::from_utf8(data)
            .ok()
            .and_then(file_list)
            .filter(|f| f.len() == 1 && f[0].metadata().is_ok_and(|m| m.is_file() && m.len() <= MAX_BYTES as u64))
            .and_then(|f| std::fs::read(&f[0]).ok())
            .and_then(|d| wallpaper::preview(&d, limits).ok()),
        _ => wallpaper::preview(data, limits).ok(),
    };
    let size = small.as_ref().map(|(_, (w, h))| format!("-{w}x{h}")).unwrap_or_default();
    let path = dir.join(format!("{seq:08}-{id}{size}.{ext}"));
    if let Some((pic, _)) = small {
        // Der Ordner ist schon privat (0700)
        if let Err(e) = picture::write_png(&path.with_extension(PREVIEW), &pic) {
            eprintln!("Zwischenablage: Vorschau nicht gespeichert: {e}");
        }
    }
    write_private(&path, data)?;
    trim(dir, MAX_ENTRIES, MAX_TOTAL);
    Ok(())
}

/// Älteste Einträge löschen, bis Anzahl und Gesamtgröße passen; der neueste bleibt immer
fn trim(dir: &Path, entries: usize, total: u64) {
    let mut sum = 0;
    for (i, (_, p)) in files(dir).iter().enumerate() {
        sum += p.metadata().map_or(0, |m| m.len());
        if i > 0 && (i >= entries || sum > total) {
            remove(p);
        }
    }
}

/// Angebotene Typen in der Reihenfolge, in der sie versucht werden: (Typ, Endung). Dateien vor
/// Text (Dateimanager bieten die Pfade auch als Text an), Text vor Bild (Tabellen bieten zusätzlich
/// ein Bild an). Browser liefern zu einem Bild nur HTML, das deshalb nicht zählt.
fn candidates(types: &[String]) -> Vec<(String, &'static str)> {
    let has = |t: &str| types.iter().any(|x| x.eq_ignore_ascii_case(t));
    let mut out = Vec::new();
    if has(URI_LIST) {
        out.push((URI_LIST.to_string(), "uris"));
    }
    if let Some(t) = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING"].into_iter().find(|t| has(t)) {
        out.push((types.iter().find(|x| x.eq_ignore_ascii_case(t)).cloned().unwrap_or_default(), "txt"));
    }
    if let Some((mime, ext)) = IMAGES.iter().find(|i| has(i.0)) {
        out.push((mime.to_string(), ext));
    }
    out
}

/// Ein Programm, das seine Zwischenablage nicht herausgibt, darf den Verlauf nicht anhalten
fn paste(args: &[&str]) -> Option<Vec<u8>> {
    let out = Command::new("timeout").args(["20", "wl-paste", "--no-newline"]).args(args).stderr(Stdio::null()).output().ok()?;
    out.status.success().then_some(out.stdout)
}

/// Von `wl-paste --watch` aufgerufen: aktuellen Inhalt in den Verlauf legen
pub fn store() -> Result<(), String> {
    // wl-paste reicht einen selbst gewählten Typ herein; ungelesen bräche dem Absender die Leitung
    let (tx, drained) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        let _ = tx.send(());
    });
    // „sensitive“: Passwortmanager bitten darum, nichts aufzuheben
    let done = match std::env::var("CLIPBOARD_STATE").as_deref() {
        Ok("nil" | "clear" | "sensitive") => Ok(()),
        _ => store_current(),
    };
    let _ = drained.recv_timeout(Duration::from_secs(5));
    done
}

fn store_current() -> Result<(), String> {
    let dir = dir().ok_or(tr("kein HOME"))?;
    let types = paste(&["--list-types"]).unwrap_or_default();
    let types: Vec<String> = String::from_utf8_lossy(&types).lines().map(str::to_string).collect();
    for (mime, ext) in candidates(&types) {
        let Some(data) = paste(&["--type", &mime]) else { continue };
        let usable = match ext {
            // Auch Links kommen als uri-list; die stehen daneben als Text
            "uris" => std::str::from_utf8(&data).is_ok_and(|t| file_list(t).is_some()),
            _ => !data.iter().all(u8::is_ascii_whitespace),
        };
        if usable {
            return add(&dir, ext, &data).map_err(|e| tf!("Verlauf nicht gespeichert: {e}", "History not saved: {e}"));
        }
    }
    Ok(())
}

/// Verlauf sammeln, bis die Sitzung endet. Läuft schon einer, passiert nichts.
pub fn watch() -> Result<(), String> {
    let dir = dir().ok_or(tr("kein HOME"))?;
    let fresh = !dir.exists();
    private_dir(&dir).map_err(|e| e.to_string())?;
    let lock = std::fs::File::create(dir.join(".lock")).map_err(|e| e.to_string())?;
    if lock.try_lock().is_err() {
        return Ok(());
    }
    if fresh {
        import_cliphist(&dir);
    }
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let status = Command::new("wl-paste").arg("--watch").arg(me).args(["clipboard", "store"]).status();
    status.map(|_| ()).map_err(|e| format!("wl-paste: {e}"))
}

/// Einmalig: die letzten Einträge des früheren Verlaufs (D-053) übernehmen
fn import_cliphist(dir: &Path) {
    let Ok(list) = Command::new("cliphist").arg("list").stderr(Stdio::null()).output() else { return };
    let list = String::from_utf8_lossy(&list.stdout).into_owned();
    let recent: Vec<&str> = list.lines().take(50).collect();
    for line in recent.into_iter().rev() {
        // cliphist decode erwartet die ganze Zeile „id<Tab>Vorschau“ auf stdin (alle Versionen)
        let run = || -> std::io::Result<Vec<u8>> {
            let mut c = Command::new("cliphist").arg("decode").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
            if let Some(mut s) = c.stdin.take() {
                writeln!(s, "{line}")?;
            }
            Ok(c.wait_with_output()?.stdout)
        };
        if let Err(e) = run().and_then(|data| sniff(&data).map_or(Ok(()), |ext| add(dir, ext, &data))) {
            eprintln!("Zwischenablage: alter Eintrag nicht übernommen: {e}");
        }
    }
}

/// Eintrag unverändert zurück in die Zwischenablage legen
pub fn copy(e: &Entry) -> std::io::Result<()> {
    let file = std::fs::File::open(&e.path)?;
    let done = Command::new("wl-copy").args(["--type", e.mime()]).stdin(file).stdout(Stdio::null()).stderr(Stdio::null()).status()?;
    if !done.success() {
        return Err(std::io::Error::other(tr("wl-copy fehlgeschlagen")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new(name: &str) -> Tmp {
            let d = std::env::temp_dir().join(format!("nocta-clip-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            Tmp(d)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
        pm.fill(tiny_skia::Color::from_rgba8(200, 40, 40, 255));
        pm.encode_png().unwrap()
    }

    #[test]
    fn pictures_stay_complete_and_get_a_small_preview() {
        let t = Tmp::new("bild");
        let raw = png(3440, 1440);
        add(&t.0, "png", &raw).unwrap();
        let l = load(&t.0);
        assert_eq!(l[0].kind, Kind::Image(Some((3440, 1440))));
        assert_eq!(l[0].mime(), "image/png");
        assert_eq!(std::fs::read(&l[0].path).unwrap(), raw);
        let p = picture::read_png(&l[0].preview()).unwrap();
        assert!(p.width <= 432 && p.height <= 192 && p.width > 425, "{}x{}", p.width, p.height);
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(t.0.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(l[0].path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn copying_again_moves_the_entry_to_the_front() {
        let t = Tmp::new("doppelt");
        for (ext, d) in [("png", png(8, 4)), ("txt", b"hallo".to_vec()), ("txt", b"  \n".to_vec()), ("png", png(8, 4))] {
            add(&t.0, ext, &d).unwrap();
        }
        let l = load(&t.0);
        assert_eq!(l.iter().map(|e| e.kind.clone()).collect::<Vec<_>>(), [Kind::Image(Some((8, 4))), Kind::Text("hallo".into())]);
        assert!(l[0].preview().exists());
    }

    #[test]
    fn old_entries_leave_with_their_preview() {
        let t = Tmp::new("alt");
        add(&t.0, "png", &png(8, 4)).unwrap();
        let first = load(&t.0).remove(0);
        add(&t.0, "txt", b"eins").unwrap();
        add(&t.0, "txt", b"zwei").unwrap();
        trim(&t.0, 2, u64::MAX);
        assert_eq!(load(&t.0).len(), 2);
        assert!(!first.preview().exists());
        trim(&t.0, 200, 1);
        assert_eq!(load(&t.0)[0].kind, Kind::Text("zwei".into()));
    }

    #[test]
    fn file_lists_become_names() {
        let f = file_list("file:///home/a/Mein%20Bild%C3%A4.png\r\nfile://rechner/tmp/100%.txt\r\n").unwrap();
        assert_eq!(f, [PathBuf::from("/home/a/Mein Bildä.png"), PathBuf::from("/tmp/100%.txt")]);
        assert_eq!(file_list("https://nocta.example/"), None);
        assert_eq!(file_list(""), None);
    }

    #[test]
    fn the_best_offered_type_wins() {
        let pick =
            |t: &[&str]| candidates(&t.iter().map(|s| s.to_string()).collect::<Vec<_>>()).into_iter().map(|c| c.1).collect::<Vec<_>>();
        assert_eq!(pick(&["text/html", "image/bmp", "image/png"]), ["png"], "Bild aus dem Browser");
        assert_eq!(pick(&["image/png", "text/plain"]), ["txt", "png"], "Zellen einer Tabelle");
        assert_eq!(pick(&["text/plain", "text/uri-list"]), ["uris", "txt"], "Dateimanager");
    }

    #[test]
    fn takes_over_old_content_by_its_bytes() {
        assert_eq!(sniff(&png(2, 2)), Some("png"));
        assert_eq!(sniff(b"file:///tmp/a.txt"), Some("uris"));
        assert_eq!(sniff("BMW fährt".as_bytes()), Some("txt"));
        assert_eq!(sniff(b"\0\0\0 ftypisom\xff"), None, "Video");
    }
}
