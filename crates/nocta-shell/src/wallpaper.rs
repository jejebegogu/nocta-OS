//! Hintergrundbilder verwalten (`nocta-ctl wallpaper`, Einstellungen → Hintergrund, D-130):
//! eigene Bilder einlesen, Vorschauen, Auswahl je Bildschirm speichern. Gezeichnet wird im
//! Compositor (background.rs), die Einstellung steht in nocta_design::wallpaper.

use nocta_design::picture::{self, Picture};
use nocta_design::wallpaper::{self, Choice, Fit, Setting, Source};
use nocta_i18n::{tf, tr};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tiny_skia::Pixmap;

/// Endungen für die Dateiauswahl
pub const FORMATS: [&str; 4] = ["jpg", "jpeg", "png", "webp"];
/// Längste Kante der gespeicherten Fassung: reicht für 5K-Breitbild
const MAX_EDGE: i32 = 5120;
/// Längste Kante der kleinen Fassung (Vorschau, Sperrbildschirm)
const SMALL_EDGE: i32 = 960;
/// Größte Kante, die eingelesen wird
const MAX_SOURCE: u32 = 16384;
/// Größte Bildfläche, die eingelesen wird (RGBA im Speicher: 4 Byte je Pixel)
const MAX_PIXELS: u64 = 210_000_000;

/// PNG, JPEG oder WebP lesen; Kanten bis `max_edge`
pub fn decode(data: &[u8], max_edge: u32) -> Result<Pixmap, String> {
    let big = |w: u64, h: u64| {
        if w.max(h) > max_edge as u64 || w * h > MAX_PIXELS {
            return Err(tf!("Das Bild ist zu groß ({w} × {h})", "The picture is too large ({w} × {h})"));
        }
        Ok(())
    };
    let size = |w: u32, h: u32| tiny_skia::IntSize::from_wh(w, h).ok_or(tr("Das Bild ist leer").to_string());
    if data.starts_with(b"\x89PNG") {
        // Breite und Höhe stehen fest an Byte 16 und 20: vor dem Auspacken prüfen
        let n = |i: usize| data.get(i..i + 4).map_or(0, |b| u32::from_be_bytes(b.try_into().unwrap()) as u64);
        big(n(16), n(20))?;
        Pixmap::decode_png(data).map_err(|e| tf!("PNG nicht lesbar: {e}", "PNG not readable: {e}"))
    } else if data.starts_with(&[0xFF, 0xD8]) {
        use zune_jpeg::zune_core::{colorspace::ColorSpace, options::DecoderOptions};
        let edge = max_edge as usize;
        let opt = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA).set_max_width(edge).set_max_height(edge);
        let mut d = zune_jpeg::JpegDecoder::new_with_options(data, opt);
        d.decode_headers().map_err(|e| tf!("JPEG nicht lesbar: {e:?}", "JPEG not readable: {e:?}"))?;
        let i = d.info().ok_or(tr("JPEG ohne Kopfdaten"))?;
        big(i.width as u64, i.height as u64)?;
        let px = d.decode().map_err(|e| tf!("JPEG nicht lesbar: {e:?}", "JPEG not readable: {e:?}"))?;
        Pixmap::from_vec(px, size(i.width as u32, i.height as u32)?).ok_or(tr("JPEG unvollständig").into())
    } else if data.get(8..12) == Some(b"WEBP") {
        let bad = |e: image_webp::DecodingError| tf!("WebP nicht lesbar: {e}", "WebP not readable: {e}");
        let mut d = image_webp::WebPDecoder::new(std::io::Cursor::new(data)).map_err(bad)?;
        let (w, h) = d.dimensions();
        big(w as u64, h as u64)?;
        let mut raw = vec![0; d.output_buffer_size().ok_or(tr("WebP zu groß"))?];
        d.read_image(&mut raw).map_err(bad)?;
        let step = if d.has_alpha() { 4 } else { 3 };
        let mut px = Vec::with_capacity(w as usize * h as usize * 4);
        for p in raw.chunks_exact(step) {
            let a = if step == 4 { p[3] } else { 255 };
            let c = tiny_skia::ColorU8::from_rgba(p[0], p[1], p[2], a).premultiply();
            px.extend([c.red(), c.green(), c.blue(), c.alpha()]);
        }
        Pixmap::from_vec(px, size(w, h)?).ok_or(tr("WebP unvollständig").into())
    } else {
        Err(tr("Dieses Format kann Nocta nicht lesen (möglich sind JPG, PNG und WebP)").into())
    }
}

/// Drehung aus den EXIF-Daten eines JPEG (1–8, 1 = keine); Handys speichern Hochformat so
fn orientation(jpeg: &[u8]) -> u16 {
    let find = || -> Option<u16> {
        let mut i = 2;
        while *jpeg.get(i)? == 0xFF {
            let (marker, len) = (*jpeg.get(i + 1)?, u16::from_be_bytes([*jpeg.get(i + 2)?, *jpeg.get(i + 3)?]) as usize);
            if marker == 0xDA {
                return None;
            }
            let seg = jpeg.get(i + 4..i + 2 + len)?;
            if let Some(t) = seg.strip_prefix(b"Exif\0\0").filter(|_| marker == 0xE1) {
                let le = t.starts_with(b"II");
                let u16_at = |o: usize| -> Option<u16> {
                    let b = t.get(o..o + 2)?.try_into().ok()?;
                    Some(if le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
                };
                let b: [u8; 4] = t.get(4..8)?.try_into().ok()?;
                let ifd = if le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) } as usize;
                let n = u16_at(ifd)? as usize;
                return (0..n).map(|k| ifd + 2 + k * 12).find(|&e| u16_at(e) == Some(0x0112)).and_then(|e| u16_at(e + 8));
            }
            i += 2 + len;
        }
        None
    };
    find().filter(|o| (1..=8).contains(o)).unwrap_or(1)
}

/// In B, G, R, A (deckend, Durchsichtiges auf der Hintergrundfarbe) und nach EXIF gedreht
fn upright(pm: &Pixmap, orientation: u16) -> Picture {
    let bg = nocta_design::tokens().color("background");
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    let (dw, dh) = if orientation >= 5 { (h, w) } else { (w, h) };
    let src = pm.data();
    let mut pixels = Vec::with_capacity(w * h * 4);
    for y in 0..dh {
        for x in 0..dw {
            let (sx, sy) = match orientation {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                8 => (w - 1 - y, x),
                _ => (x, y),
            };
            let p = &src[(sy * w + sx) * 4..][..4];
            let over = |c: u8, b: u8| c.saturating_add((b as u32 * (255 - p[3] as u32) / 255) as u8);
            pixels.extend([over(p[2], bg.b), over(p[1], bg.g), over(p[0], bg.r), 255]);
        }
    }
    Picture { width: dw as i32, height: dh as i32, pixels }
}

fn shrink(p: Picture, edge: i32) -> Picture {
    let k = edge as f32 / p.width.max(p.height) as f32;
    if k >= 1.0 {
        return p;
    }
    let (w, h) = (((p.width as f32 * k).round() as i32).max(1), ((p.height as f32 * k).round() as i32).max(1));
    let pixels = picture::resample(&p, (0.0, 0.0, p.width as f32, p.height as f32), w, h);
    Picture { width: w, height: h, pixels }
}

/// Kleine Fassung eines Bilds, die ganz in `max` passt, und die Maße des Originals (aufrecht)
pub fn preview(data: &[u8], max: (i32, i32)) -> Result<(Picture, (i32, i32)), String> {
    let turn = if data.starts_with(&[0xFF, 0xD8]) { orientation(data) } else { 1 };
    let pic = upright(&decode(data, MAX_SOURCE)?, turn);
    let (w, h) = (pic.width, pic.height);
    let k = (max.0 as f32 / w as f32).min(max.1 as f32 / h as f32);
    Ok((shrink(pic, (w.max(h) as f32 * k).floor().max(1.0) as i32), (w, h)))
}

/// Kennung: lesbarer Dateiname plus Prüfsumme des Inhalts (dasselbe Bild kommt nur einmal vor)
fn own_id(path: &Path, data: &[u8]) -> String {
    let sum = data.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3));
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let name: String = stem.chars().map(|c| if c.is_alphanumeric() || c == '_' { c } else { '-' }).take(40).collect();
    format!("{}-{sum:016x}", name.trim_matches('-'))
}

/// Anzeigename aus der Kennung
fn own_name(id: &str) -> String {
    let n = id.rsplit_once('-').map_or(id, |(n, _)| n).replace(['-', '_'], " ");
    if n.trim().is_empty() {
        tr("Eigenes Bild").into()
    } else {
        n
    }
}

/// Bild einlesen und aufbereitet ablegen; das Original wird danach nicht mehr gebraucht
pub fn import(path: &Path) -> Result<Source, String> {
    let data = std::fs::read(path).map_err(|e| tf!("Datei nicht lesbar: {e}", "File not readable: {e}"))?;
    let id = own_id(path, &data);
    let (Some(full), Some(small)) = (wallpaper::own_file(&id, false), wallpaper::own_file(&id, true)) else {
        return Err(tr("kein HOME").into());
    };
    if !(full.exists() && small.exists()) {
        let turn = if data.starts_with(&[0xFF, 0xD8]) { orientation(&data) } else { 1 };
        let pic = shrink(upright(&decode(&data, MAX_SOURCE)?, turn), MAX_EDGE);
        let dir = full.parent().ok_or(tr("kein Ordner"))?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        // Erst vollständig schreiben, dann benennen; die große Fassung zuletzt (list sucht nach ihr)
        let save = |p: &Picture, to: &Path| {
            let tmp = to.with_extension(format!("tmp{}", std::process::id()));
            let done = picture::write_png(&tmp, p).and_then(|_| std::fs::rename(&tmp, to).map_err(|e| e.to_string()));
            done.map_err(|e| {
                let _ = std::fs::remove_file(&tmp);
                tf!("Bild nicht speicherbar: {e}", "Picture could not be saved: {e}")
            })
        };
        let tiny = shrink(Picture { width: pic.width, height: pic.height, pixels: pic.pixels.clone() }, SMALL_EDGE);
        save(&tiny, &small)?;
        save(&pic, &full)?;
    }
    Ok(Source::Own(id))
}

fn save(s: &Setting) -> Result<(), String> {
    let p = wallpaper::path().ok_or(tr("kein HOME"))?;
    crate::write_atomic(&p, &s.to_file()).map_err(|e| tf!("Einstellung nicht speicherbar: {e}", "Setting could not be saved: {e}"))?;
    // Ohne Compositor gilt die Einstellung ab der nächsten Anmeldung
    crate::ipc_timeout(&json!({"cmd": "wallpaper"}), 2000);
    Ok(())
}

fn exists(s: &Source) -> bool {
    match s {
        Source::Builtin(id) => wallpaper::builtins().iter().any(|(b, _)| b == id),
        Source::Own(id) => wallpaper::own_file(id, false).is_some_and(|p| p.exists()),
    }
}

/// `output` = "all" (gilt überall, Ausnahmen entfallen) oder ein Bildschirmname
pub fn set(output: &str, c: Choice) -> Result<(), String> {
    if !exists(&c.source) {
        return Err(tr("Diesen Hintergrund gibt es nicht (mehr)").into());
    }
    // Zeilenweise Datei: Namen kommen vom Compositor (z. B. DP-1), alles andere ablehnen
    if output.is_empty() || output.contains(['=', '\n', '\r']) {
        return Err(tr("Ungültiger Bildschirmname").into());
    }
    let mut s = Setting::load();
    if output == "all" {
        s = Setting { all: c, ..Setting::default() };
    } else {
        s.outputs.insert(output.into(), c);
    }
    save(&s)
}

/// Eigenes Bild löschen; wo es liegt, kommt der Standard zurück
pub fn remove(source: &str) -> Result<(), String> {
    let Some(Source::Own(id)) = Source::parse(source) else { return Err(tr("Nur eigene Bilder lassen sich entfernen").into()) };
    let gone = Source::Own(id.clone());
    let mut s = Setting::load();
    if s.all.source == gone {
        s.all = Choice::default();
    }
    s.outputs.retain(|_, c| c.source != gone);
    save(&s)?;
    for small in [false, true] {
        if let Some(p) = wallpaper::own_file(&id, small) {
            match std::fs::remove_file(p) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(tf!("Nicht löschbar: {e}", "Could not be deleted: {e}")),
                _ => {}
            }
        }
    }
    Ok(())
}

/// Vorschau eines mitgelieferten Hintergrunds (einmal gerechnet, dann aus dem Cache)
fn thumb(id: &str) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let base =
        std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".cache")))?;
    // Neue Farben oder neue Zeichnung (Version) → neue Vorschau
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (nocta_design::TOKENS_TOML, env!("CARGO_PKG_VERSION"), 1).hash(&mut h);
    let file = base.join(format!("nocta/wallpapers/{id}-{:016x}.png", h.finish()));
    if !file.exists() {
        std::fs::create_dir_all(file.parent()?).ok()?;
        let c = Choice { source: Source::Builtin(id.into()), ..Choice::default() };
        let w = wallpaper::render(&c, 860, 360, true).ok()?;
        let tmp = file.with_extension(format!("tmp{}", std::process::id()));
        picture::write_png(&tmp, &Picture { width: w.width, height: w.height, pixels: w.pixels.to_vec() }).ok()?;
        std::fs::rename(&tmp, &file).ok()?;
    }
    Some(file)
}

fn choice_json(c: &Choice) -> Value {
    json!({"source": c.source.to_string(), "fit": c.fit.name(), "pos": c.pos})
}

/// Alles für die Einstellungsseite
pub fn state_json() -> Value {
    let s = Setting::load();
    let builtin: Vec<Value> = wallpaper::builtins()
        .into_iter()
        .map(|(id, name)| json!({"source": format!("builtin:{id}"), "name": name, "thumb": thumb(id)}))
        .collect();
    let mut own: Vec<(std::time::SystemTime, Value)> = wallpaper::own_dir()
        .and_then(|d| std::fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let file = e.file_name().into_string().ok()?;
            let id = file.strip_suffix(".png").filter(|i| !i.ends_with(".small"))?;
            Source::parse(&format!("own:{id}"))?;
            let time = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
            Some((time, json!({"source": format!("own:{id}"), "name": own_name(id), "thumb": wallpaper::own_file(id, true)})))
        })
        .collect();
    own.sort_by(|a, b| b.0.cmp(&a.0)); // neueste zuerst
    let own: Vec<Value> = own.into_iter().map(|(_, v)| v).collect();
    let outputs = crate::ipc_timeout(&json!({"cmd": "outputs"}), 2000);
    let outputs: Vec<Value> = outputs
        .as_ref()
        .and_then(|v| v["outputs"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|o| {
            let name = o["name"].as_str()?;
            Some(json!({"name": name, "number": o["number"], "primary": o["primary"], "width": o["width"], "height": o["height"],
                "own": s.outputs.contains_key(name), "choice": choice_json(s.for_output(name))}))
        })
        .collect();
    json!({"ok": true, "all": choice_json(&s.all), "outputs": outputs, "builtin": builtin, "images": own, "formats": FORMATS})
}

/// `nocta-ctl wallpaper …`; Antwort ist immer JSON
pub fn command(args: &[&str]) -> Result<Value, String> {
    let done = |r: Result<(), String>| r.map(|_| state_json());
    match args {
        [] | ["list"] => Ok(state_json()),
        ["set", output, source, rest @ ..] => {
            let fit = rest.first().map_or(Some(Fit::Fill), |f| Fit::parse(f)).ok_or(tr("Lage: fill oder fit"))?;
            let pos = rest.get(1).map_or(Ok(50), |p| p.parse::<u8>()).ok().filter(|p| *p <= 100).ok_or(tr("Ausschnitt: 0 bis 100"))?;
            done(set(output, Choice { source: Source::parse(source).ok_or(tr("Unbekannter Hintergrund"))?, fit, pos }))
        }
        ["import", file] => import(Path::new(file)).map(|s| json!({"ok": true, "source": s.to_string()})),
        ["use", output, file] => {
            let source = import(Path::new(file))?;
            done(set(output, Choice { source, ..Choice::default() }))
        }
        ["remove", source] => done(remove(source)),
        _ => Err(tr("Aufruf: nocta-ctl wallpaper [list | set all|BILDSCHIRM QUELLE [fill|fit] [0-100] | import DATEI | use all|BILDSCHIRM DATEI | remove QUELLE]").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// JPEG-Kopf mit EXIF-Drehung (nur so viel, wie `orientation` liest)
    fn jpeg_with_exif(le: bool, value: u16) -> Vec<u8> {
        let (b2, b4) =
            (|v: u16| if le { v.to_le_bytes() } else { v.to_be_bytes() }, |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() });
        let mut t: Vec<u8> = if le { b"II".to_vec() } else { b"MM".to_vec() };
        t.extend(b2(42));
        t.extend(b4(8));
        t.extend(b2(1));
        t.extend(b2(0x0112));
        t.extend(b2(3));
        t.extend(b4(1));
        t.extend(b2(value));
        t.extend([0, 0]);
        let mut j = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 1, 1, 0xFF, 0xE1];
        j.extend(((t.len() + 8) as u16).to_be_bytes());
        j.extend(b"Exif\0\0");
        j.extend(t);
        j
    }

    #[test]
    fn reads_phone_rotation_and_turns_the_picture() {
        assert_eq!(orientation(&jpeg_with_exif(true, 6)), 6);
        assert_eq!(orientation(&jpeg_with_exif(false, 8)), 8);
        assert_eq!(orientation(&jpeg_with_exif(true, 99)), 1);
        assert_eq!(orientation(&[0xFF, 0xD8, 0xFF]), 1);
        // 2×1: rot, blau. Drehung 6 = um 90° im Uhrzeigersinn: rot oben, blau unten
        let pm = Pixmap::from_vec(vec![255, 0, 0, 255, 0, 0, 255, 255], tiny_skia::IntSize::from_wh(2, 1).unwrap()).unwrap();
        let p = upright(&pm, 6);
        assert_eq!((p.width, p.height, p.pixels), (1, 2, vec![0, 0, 255, 255, 255, 0, 0, 255]));
        // Drehung 8 = gegen den Uhrzeigersinn: blau oben
        assert_eq!(upright(&pm, 8).pixels, vec![255, 0, 0, 255, 0, 0, 255, 255]);
    }

    #[test]
    fn names_stay_readable_and_safe() {
        let id = own_id(Path::new("/x/Mein Strand (2).jpg"), b"abc");
        assert!(Source::parse(&format!("own:{id}")).is_some(), "{id}");
        assert_eq!(own_name(&id).trim(), "Mein Strand  2");
        assert!(Source::parse(&format!("own:{}", own_id(Path::new("/x/...png"), b""))).is_some());
        assert_ne!(own_id(Path::new("a.png"), b"1"), own_id(Path::new("a.png"), b"2"));
    }

    #[test]
    fn refuses_unknown_and_oversized_files() {
        assert!(decode(b"GIF89a", 100).unwrap_err().contains("JPG, PNG und WebP"));
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(90_000u32.to_be_bytes());
        png.extend(90_000u32.to_be_bytes());
        assert!(decode(&png, MAX_SOURCE).err().unwrap().contains("zu groß"));
    }
}
