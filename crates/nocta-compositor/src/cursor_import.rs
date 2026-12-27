//! Windows-Zeigerpakete einlesen (D-190): `.cur`-Dateien aus einem ZIP oder einem Ordner werden zu
//! einem XCursor-Theme unter ~/.local/share/icons, das Nocta und die Apps wie jedes andere benutzen.
//!
//! Welche Datei welche Form ist, sagt die `Install.inf` des Pakets, sonst der Dateiname. Enthält ein
//! ZIP mehrere Fassungen (Größen, mit und ohne Schatten), gewinnt die, deren Hand am besten zur Größe
//! des Nocta-Pfeils passt. Für eine andere packt man es aus und wählt darin eine `.cur`-Datei.
//! Animierte Zeiger (`.ani`) bleiben außen vor; für sie zeichnet Nocta weiter die eigene Form.

use crate::cursor::{write_shape, write_xcursor, Shape, XImage};
use nocta_i18n::{pick, tf};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

#[allow(dead_code)] // Nocta liest hier nur; Lage und Verzeichnis braucht die Windows-Schicht
#[path = "../../nocta-pe/src/zip.rs"]
mod zip;

const MAX_ZIP: u64 = 256 << 20;
const MAX_FILE: usize = 8 << 20;
/// Höhe der Hand in Pixeln einer 32er-Fläche, die zum 20 Pixel hohen Nocta-Pfeil passt
const HAND_HEIGHT: f32 = 22.0;
/// Steht in der index.theme eingelesener Pakete; nur solche Ordner darf ein neues Einlesen ersetzen
const MARK: &str = "Comment=Von Nocta aus einem Windows-Zeigerpaket eingelesen";

/// Dateien eines Ordners: Name in Kleinbuchstaben → Inhalt
type Files = HashMap<String, Vec<u8>>;

pub fn import(path: &Path) -> Result<String, String> {
    let icons = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .ok_or("HOME fehlt")?
        .join("icons");
    import_to(path, &icons)
}

fn wanted(name: &str) -> bool {
    let n = name.to_lowercase();
    (n.ends_with(".cur") || n.ends_with(".inf")) && !n.starts_with("._")
}

fn import_to(path: &Path, icons: &Path) -> Result<String, String> {
    let nothing = || pick("Darin sind keine Windows-Zeiger (.cur).", "There are no Windows pointers (.cur) in it.").to_string();
    let read_err = |e: std::io::Error| tf!("Datei nicht lesbar: {e}", "Cannot read the file: {e}");
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let meta = std::fs::metadata(path).map_err(read_err)?;
    let is_zip = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"));
    let (files, fallback) = if is_zip {
        if meta.len() > MAX_ZIP {
            return Err(pick("Das Paket ist zu groß.", "The package is too large.").into());
        }
        let data = std::fs::read(path).map_err(read_err)?;
        (best_folder(&zip::Zip::open(&data)?)?.ok_or_else(nothing)?, stem)
    } else {
        let dir = if meta.is_dir() { path } else { path.parent().unwrap_or(Path::new("/")) };
        let mut files = Files::new();
        for e in std::fs::read_dir(dir).map_err(read_err)?.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if wanted(&name) && e.metadata().is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE as u64) {
                files.insert(name.to_lowercase(), std::fs::read(e.path()).map_err(read_err)?);
            }
        }
        (files, dir.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or(stem))
    };
    let inf = files.iter().find(|(n, _)| n.ends_with(".inf")).map(|(_, d)| Inf::parse(d)).unwrap_or_default();
    let shapes: Vec<_> = shapes(&files, &inf).into_iter().map(|(s, imgs)| (s, resample(imgs))).collect();
    if shapes.is_empty() {
        return Err(nothing());
    }
    write_theme(icons, &theme_name(inf.name.as_deref().unwrap_or(&fallback)), &shapes)
}

/// Den passendsten Ordner eines ZIPs auspacken
fn best_folder(z: &zip::Zip) -> Result<Option<Files>, String> {
    let mut dirs: BTreeMap<&str, Vec<&zip::Entry>> = BTreeMap::new();
    for e in &z.entries {
        let (dir, name) = e.name.rsplit_once('/').unwrap_or(("", &e.name));
        if wanted(name) && e.size <= MAX_FILE && !dir.starts_with("__MACOSX") {
            dirs.entry(dir).or_default().push(e);
        }
    }
    let mut best: Option<(f32, Files)> = None;
    for entries in dirs.values() {
        let mut files = Files::new();
        for e in entries {
            let name = e.name.rsplit('/').next().unwrap_or_default().to_lowercase();
            files.insert(name, z.unpack(e)?);
        }
        let inf = files.iter().find(|(n, _)| n.ends_with(".inf")).map(|(_, d)| Inf::parse(d)).unwrap_or_default();
        let found = shapes(&files, &inf);
        if found.is_empty() {
            continue;
        }
        let miss = found
            .iter()
            .find(|(s, _)| *s == Shape::Hand)
            .and_then(|(_, imgs)| imgs.last())
            .and_then(|i| bbox(i).map(|b| ((b.3 - b.1) as f32 * 32.0 / i.height as f32 - HAND_HEIGHT).abs()))
            .unwrap_or(100.0);
        if best.as_ref().is_none_or(|(m, _)| miss < *m) {
            best = Some((miss, files));
        }
    }
    Ok(best.map(|(_, f)| f))
}

/// Was die Installationsdatei eines Pakets verrät
#[derive(Default)]
struct Inf {
    name: Option<String>,
    /// Windows-Name der Form (klein) → Dateiname (klein)
    roles: HashMap<String, String>,
}

impl Inf {
    fn parse(data: &[u8]) -> Inf {
        let text = match data {
            [0xFF, 0xFE, rest @ ..] => {
                String::from_utf16_lossy(&rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
            }
            _ => String::from_utf8_lossy(data).into_owned(),
        };
        // [Strings]: name = "Wert"
        let strings: HashMap<String, String> = text
            .lines()
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.trim().to_lowercase(), v.trim().trim_matches('"').to_string()))
            .collect();
        // Letzter Teil eines Pfads wie "%10%\%CUR_DIR%\%link%", Platzhalter aufgelöst
        let file = |p: &str| {
            let last = p.trim().trim_matches('"').rsplit('\\').next().unwrap_or_default().to_lowercase();
            match last.strip_prefix('%').and_then(|l| l.strip_suffix('%')) {
                Some(key) => strings.get(key).map(|s| s.to_lowercase()).unwrap_or_default(),
                None => last,
            }
        };
        let mut roles = HashMap::new();
        for l in text.lines().filter(|l| l.trim_start().to_lowercase().starts_with("hkcu")) {
            let low = l.to_lowercase();
            if low.contains("cursors\\schemes") {
                // Feste Reihenfolge der Formen in einem Windows-Schema
                const ORDER: [&str; 15] = [
                    "arrow",
                    "help",
                    "appstarting",
                    "wait",
                    "crosshair",
                    "ibeam",
                    "nwpen",
                    "no",
                    "sizens",
                    "sizewe",
                    "sizenwse",
                    "sizenesw",
                    "sizeall",
                    "uparrow",
                    "hand",
                ];
                let list = l.splitn(5, ',').nth(4).unwrap_or_default();
                for (role, p) in ORDER.iter().zip(list.trim().trim_matches('"').split(',')) {
                    roles.entry(role.to_string()).or_insert_with(|| file(p));
                }
            } else if low.contains("control panel\\cursors") {
                let f: Vec<&str> = l.splitn(5, ',').collect();
                if let [_, _, role, _, p] = f[..] {
                    roles.insert(role.trim().trim_matches('"').to_lowercase(), file(p));
                }
            }
        }
        Inf { name: strings.get("scheme_name").cloned().filter(|n| !n.is_empty()), roles }
    }
}

/// Windows-Name der Form und übliche Dateinamen (ohne Endung)
fn hints(shape: Shape) -> (&'static str, &'static [&'static str]) {
    match shape {
        Shape::Arrow => ("arrow", &["normal", "normal select", "arrow", "aero_arrow", "default", "left_ptr"]),
        Shape::Hand => ("hand", &["link", "link select", "aero_link", "hand", "pointer"]),
        Shape::Grab => ("", &["grab", "openhand", "open hand", "pan"]),
        Shape::Grabbing => ("", &["grabbing", "closehand", "closedhand", "closed hand"]),
        Shape::Text => ("ibeam", &["text", "text select", "ibeam", "beam"]),
        Shape::ResizeH => ("sizewe", &["horizontal resize", "horizontal", "aero_ew", "horz"]),
        Shape::ResizeV => ("sizens", &["vertical resize", "vertical", "aero_ns", "vert"]),
        Shape::ResizeNwse => ("sizenwse", &["diagonal resize 1", "diagonal1", "aero_nwse", "dgn1"]),
        Shape::ResizeNesw => ("sizenesw", &["diagonal resize 2", "diagonal2", "aero_nesw", "dgn2"]),
        Shape::Move => ("sizeall", &["move", "aero_move"]),
        Shape::NotAllowed => ("no", &["unavailable", "aero_unavail", "no"]),
        Shape::Crosshair => ("crosshair", &["precision", "precision select", "cross", "crosshair"]),
        Shape::Wait | Shape::Progress | Shape::Pen => ("", &[]),
    }
}

/// Alle Formen, die das Paket als stehendes Bild mitbringt; Bilder je Form nach Größe sortiert
fn shapes(files: &Files, inf: &Inf) -> Vec<(Shape, Vec<XImage>)> {
    crate::cursor::ALL
        .into_iter()
        .filter_map(|shape| {
            let (role, names) = hints(shape);
            let by_name = || names.iter().find_map(|n| files.get(&format!("{n}.cur")));
            let data = inf.roles.get(role).and_then(|f| files.get(f)).filter(|_| !role.is_empty()).or_else(by_name)?;
            let mut imgs = read_cur(data)?;
            fix_hotspot(shape, &mut imgs);
            Some((shape, imgs))
        })
        .collect()
}

/// `.cur` lesen: je Größe das farbtiefste Bild, vormultipliziert. Nenngröße 24 entspricht 32 Pixeln
/// (wie bei den Nocta-Formen).
fn read_cur(d: &[u8]) -> Option<Vec<XImage>> {
    let u16_at = |o: usize| d.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize);
    let u32_at = |o: usize| d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    if u16_at(0)? != 0 || u16_at(2)? != 2 {
        return None;
    }
    let mut out: BTreeMap<u32, (usize, XImage)> = BTreeMap::new();
    for i in 0..u16_at(4)?.min(64) {
        let e = 6 + i * 16;
        let (hot, len, at) = ((u16_at(e + 4)? as u32, u16_at(e + 6)? as u32), u32_at(e + 8)?, u32_at(e + 12)?);
        let Some(body) = at.checked_add(len).and_then(|end| d.get(at..end)) else { continue };
        let Some((bits, w, h, pixels)) = (if body.starts_with(b"\x89PNG") { read_png(body) } else { read_dib(body) }) else { continue };
        if out.get(&w).is_none_or(|(b, _)| bits > *b) {
            let hot = (hot.0.min(w - 1), hot.1.min(h - 1));
            out.insert(w, (bits, XImage { nominal: (w * 3 / 4).max(1), width: w, height: h, hot, pixels }));
        }
    }
    (!out.is_empty()).then(|| out.into_values().map(|(_, i)| i).collect())
}

fn premultiply([b, g, r, a]: [u8; 4]) -> [u8; 4] {
    let m = |c: u8| ((c as u32 * a as u32 + 127) / 255) as u8;
    [m(b), m(g), m(r), a]
}

/// (Farbtiefe, Breite, Höhe, BGRA vormultipliziert)
type Pixels = (usize, u32, u32, Vec<u8>);

fn read_png(d: &[u8]) -> Option<Pixels> {
    let mut dec = png::Decoder::new(d);
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA);
    let mut r = dec.read_info().ok()?;
    let (w, h) = (r.info().width, r.info().height);
    if w == 0 || h == 0 || w > 1024 || h > 1024 {
        return None;
    }
    let mut buf = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).ok()?;
    let px = match info.color_type {
        png::ColorType::Rgba => buf.chunks_exact(4).flat_map(|p| premultiply([p[2], p[1], p[0], p[3]])).collect(),
        png::ColorType::GrayscaleAlpha => buf.chunks_exact(2).flat_map(|p| premultiply([p[0], p[0], p[0], p[1]])).collect(),
        _ => return None,
    };
    Some((32, w, h, px))
}

/// Bild ohne Dateikopf: BITMAPINFOHEADER, Farbtafel, Farben und danach die 1-Bit-Maske, von unten
/// nach oben. Die Höhe im Kopf zählt Farben und Maske zusammen.
fn read_dib(d: &[u8]) -> Option<Pixels> {
    let u32_at = |o: usize| d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let head = u32_at(0)?;
    let (w, h) = (u32_at(4)?, u32_at(8)? / 2);
    let bits = u16::from_le_bytes([*d.get(14)?, *d.get(15)?]) as usize;
    if head < 40 || head > 200 || w == 0 || h == 0 || w > 1024 || h > 1024 || !matches!(bits, 1 | 4 | 8 | 24 | 32) || u32_at(16)? != 0 {
        return None;
    }
    let used = u32_at(32)?;
    let colors = if bits > 8 {
        0
    } else if used == 0 {
        1 << bits
    } else {
        used.min(256)
    };
    let base = head + colors * 4;
    let stride = (w * bits).div_ceil(32) * 4;
    let mask_stride = w.div_ceil(32) * 4;
    let rows = d.get(base..base + stride * h)?;
    let mask = d.get(base + stride * h..base + stride * h + mask_stride * h);
    // Alte 32-Bit-Zeiger lassen den Alphawert leer und verlassen sich auf die Maske
    let has_alpha = bits == 32 && rows.chunks_exact(4).any(|p| p[3] != 0);
    let mut out = Vec::with_capacity(w * h * 4);
    for y in (0..h).rev() {
        let row = &rows[y * stride..][..stride];
        for x in 0..w {
            let hidden = mask.is_some_and(|m| m[y * mask_stride + x / 8] >> (7 - x % 8) & 1 == 1);
            let a = if hidden { 0 } else { 255 };
            let px = match bits {
                32 => [row[x * 4], row[x * 4 + 1], row[x * 4 + 2], if has_alpha { row[x * 4 + 3] } else { a }],
                24 => [row[x * 3], row[x * 3 + 1], row[x * 3 + 2], a],
                _ => {
                    let i = row[x * bits / 8] as usize >> (8 - bits - x * bits % 8) & ((1 << bits) - 1);
                    let c = d.get(head + i * 4..head + i * 4 + 3).unwrap_or(&[0, 0, 0]);
                    [c[0], c[1], c[2], a]
                }
            };
            out.extend(premultiply(px));
        }
    }
    Some((bits, w as u32, h as u32, out))
}

fn solid(i: &XImage, x: u32, y: u32) -> bool {
    i.pixels[((y * i.width + x) * 4 + 3) as usize] > 128
}

/// Rechteck der deckenden Pixel: links, oben, rechts, unten (die beiden letzten ausschließlich)
fn bbox(i: &XImage) -> Option<(u32, u32, u32, u32)> {
    let mut b: Option<(u32, u32, u32, u32)> = None;
    for y in 0..i.height {
        for x in (0..i.width).filter(|x| solid(i, *x, y)) {
            let (l, t, r, u) = b.unwrap_or((x, y, x, y));
            b = Some((l.min(x), t, r.max(x + 1), u.max(y + 1)));
        }
    }
    b
}

/// Manche Pakete setzen den Klickpunkt stur in die Ecke, auch wenn dort nichts ist: Der Klick ginge
/// neben den Finger. Liegt um den Klickpunkt nichts Deckendes, gilt bei Pfeil und Link-Hand die
/// oberste Spitze, bei allen anderen Formen die Mitte. Gemessen am größten Bild, für alle Größen gleich.
fn fix_hotspot(shape: Shape, imgs: &mut [XImage]) {
    let Some(big) = imgs.last() else { return };
    let near = (big.width / 16) as i64;
    let (hx, hy) = (big.hot.0 as i64, big.hot.1 as i64);
    let touches =
        (0..big.height).any(|y| (0..big.width).any(|x| solid(big, x, y) && (x as i64 - hx).pow(2) + (y as i64 - hy).pow(2) <= near * near));
    // Fadenkreuze und Ringe sind in der Mitte oft leer: Nur die Ecke ist verdächtig
    let points = matches!(shape, Shape::Arrow | Shape::Hand);
    if touches && points || !points && big.hot != (0, 0) {
        return;
    }
    let Some((l, t, r, b)) = bbox(big) else { return };
    let (x, y) = if points {
        let tip: Vec<u32> = (0..big.width).filter(|x| solid(big, *x, t)).collect();
        ((tip[0] + tip[tip.len() - 1]) as f32 / 2.0, t as f32)
    } else {
        ((l + r) as f32 / 2.0, (t + b) as f32 / 2.0)
    };
    let (w, h) = (big.width as f32, big.height as f32);
    for i in imgs {
        i.hot = ((x / w * i.width as f32) as u32, (y / h * i.height as f32) as u32);
    }
}

/// Kleine Bilder in Zeigerpaketen haben oft harte Treppenkanten. Bringt das Paket ein großes Bild
/// mit, entstehen alle Größen daraus (Mittelwert der überdeckten Fläche), sonst bleiben sie, wie sie sind.
fn resample(mut imgs: Vec<XImage>) -> Vec<XImage> {
    let Some(big) = imgs.pop() else { return imgs };
    if big.width < 128 {
        imgs.push(big);
        return imgs;
    }
    let mut out: Vec<XImage> = crate::cursor::XCURSOR_SIZES.iter().filter(|n| **n < big.nominal).map(|n| shrink(&big, *n)).collect();
    out.push(big);
    out
}

fn shrink(i: &XImage, nominal: u32) -> XImage {
    let f = i.nominal as f32 / nominal as f32; // Quellpixel je Zielpixel
    let (width, height) = ((i.width as f32 / f).ceil() as u32, (i.height as f32 / f).ceil() as u32);
    // Überdeckte Quellpixel mit ihrem Anteil
    let span = |t: u32, len: u32| {
        let (a, b) = (t as f32 * f, (t + 1) as f32 * f);
        (a as u32..(b.ceil() as u32).min(len)).map(move |s| (s, (b.min(s as f32 + 1.0) - a.max(s as f32)).max(0.0)))
    };
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0f32; 4];
            for (sy, wy) in span(y, i.height) {
                for (sx, wx) in span(x, i.width) {
                    let at = ((sy * i.width + sx) * 4) as usize;
                    for (s, p) in sum.iter_mut().zip(&i.pixels[at..at + 4]) {
                        *s += *p as f32 * wx * wy;
                    }
                }
            }
            pixels.extend(sum.map(|s| (s / (f * f)).round().min(255.0) as u8));
        }
    }
    let hot = ((i.hot.0 as f32 / f) as u32, (i.hot.1 as f32 / f) as u32);
    XImage { nominal, width, height, hot, pixels }
}

/// Ordnername: ohne Pfadteile und ohne Zeichen, an denen XCursor Listen trennt
fn theme_name(s: &str) -> String {
    let clean: String = s.chars().map(|c| if c.is_control() || "/\\:,;=\"".contains(c) { ' ' } else { c }).collect();
    let words: Vec<&str> = clean.split_whitespace().collect();
    let name: String = words.join(" ").trim_start_matches(['.', ' ']).chars().take(60).collect();
    match name.trim() {
        "" | "nocta-zeiger" => pick("Eigene Zeiger", "Custom pointers").into(),
        n => n.into(),
    }
}

fn write_theme(icons: &Path, name: &str, shapes: &[(Shape, Vec<XImage>)]) -> Result<String, String> {
    let err = |e: std::io::Error| tf!("Zeiger nicht gespeichert: {e}", "Pointers not saved: {e}");
    let ours = |d: &Path| std::fs::read_to_string(d.join("index.theme")).is_ok_and(|t| t.contains(MARK));
    // Ein fremder Ordner gleichen Namens bleibt unberührt
    let name = (1..)
        .map(|n| if n == 1 { name.to_string() } else { format!("{name} {n}") })
        .find(|n| std::fs::symlink_metadata(icons.join(n)).is_err() || ours(&icons.join(n)))
        .unwrap_or_default();
    let tmp = icons.join(format!(".nocta-import-{}", std::process::id()));
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(tmp.join("cursors"))?;
        // Was fehlt, holen sich Apps aus den Nocta-Zeigern
        std::fs::write(tmp.join("index.theme"), format!("[Icon Theme]\nName={name}\n{MARK}\nInherits=nocta-zeiger\n"))?;
        for (shape, imgs) in shapes {
            write_shape(&tmp.join("cursors"), *shape, &write_xcursor(imgs, 0))?;
        }
        let to = icons.join(&name);
        if to.exists() {
            std::fs::remove_dir_all(&to)?;
        }
        std::fs::rename(&tmp, &to)
    };
    write().map_err(|e| {
        let _ = std::fs::remove_dir_all(&tmp);
        err(e)
    })?;
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 32-Bit-Zeiger mit deckendem Rechteck (links, oben, rechts, unten) und Klickpunkt
    fn cur(side: u32, rect: (u32, u32, u32, u32), hot: (u16, u16)) -> Vec<u8> {
        let mut dib = Vec::new();
        for v in [40, side, side * 2, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
            dib.extend(v.to_le_bytes());
        }
        for y in (0..side).rev() {
            for x in 0..side {
                let on = x >= rect.0 && x < rect.2 && y >= rect.1 && y < rect.3;
                dib.extend(if on { [10, 20, 200, 255] } else { [0; 4] });
            }
        }
        dib.extend(vec![0u8; (side.div_ceil(32) * 4 * side) as usize]);
        let mut d = vec![0, 0, 2, 0, 1, 0, side as u8, side as u8, 0, 0];
        d.extend(hot.0.to_le_bytes());
        d.extend(hot.1.to_le_bytes());
        d.extend((dib.len() as u32).to_le_bytes());
        d.extend(22u32.to_le_bytes());
        d.extend(dib);
        d
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nocta-zeigerpaket-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn package_becomes_a_theme_with_the_fitting_size() {
        let d = tmp("zip");
        let inf = b"[Wreg]\r\nHKCU,\"Control Panel\\Cursors\",Hand,0x00020000,\"%10%\\%DIR%\\%link%\"\r\n[Strings]\r\nSCHEME_NAME = \"Meine: Zeiger\"\r\nlink = \"Finger.cur\"\r\n";
        let (small, fits) = (cur(32, (4, 0, 8, 10), (0, 0)), cur(32, (10, 2, 14, 24), (0, 0)));
        let closed = cur(32, (8, 8, 24, 24), (0, 0));
        let z = zip::build(&[
            ("p/klein/Finger.cur", &small, true),
            ("p/klein/Install.inf", inf, true),
            ("p/passend/Finger.cur", &fits, true),
            ("p/passend/Closehand.cur", &closed, false),
            ("p/passend/Install.inf", inf, true),
            ("p/README.md", b"x", false),
        ]);
        std::fs::write(d.join("paket.zip"), z).unwrap();
        let icons = d.join("icons");
        // Ein fremdes Theme gleichen Namens wird nicht überschrieben, ein eigenes schon
        std::fs::create_dir_all(icons.join("Meine Zeiger")).unwrap();
        for _ in 0..2 {
            assert_eq!(import_to(&d.join("paket.zip"), &icons).unwrap(), "Meine Zeiger 2");
        }
        let read = |n: &str| crate::cursor::read_xcursor(&std::fs::read(icons.join("Meine Zeiger 2/cursors").join(n)).unwrap()).unwrap();
        let hand = &read("hand2")[0];
        assert_eq!((hand.nominal, hand.width), (24, 32));
        // Klickpunkt saß in der leeren Ecke: Fingerspitze, nicht (0, 0)
        assert_eq!(hand.hot, (11, 2), "passende Fassung mit berichtigtem Klickpunkt");
        assert_eq!(hand.pixels[((2 * 32 + 10) * 4) as usize..][..4], [10, 20, 200, 255]);
        assert_eq!(read("closedhand")[0].hot, (16, 16));
        assert!(!icons.join("Meine Zeiger 2/cursors/default").exists(), "Pfeil fehlt im Paket und wird nicht erfunden");
        assert!(import_to(&d.join("icons"), &icons).is_err(), "Ordner ohne Zeiger");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn hotspot_on_the_pointer_stays() {
        let mut i = read_cur(&cur(32, (3, 3, 12, 20), (4, 4))).unwrap();
        fix_hotspot(Shape::Hand, &mut i);
        assert_eq!(i[0].hot, (4, 4));
        // Fadenkreuz mit leerer Mitte
        let mut i = read_cur(&cur(32, (0, 0, 4, 4), (16, 16))).unwrap();
        fix_hotspot(Shape::Crosshair, &mut i);
        assert_eq!(i[0].hot, (16, 16));
    }

    #[test]
    fn small_sizes_come_smooth_from_the_large_image() {
        let imgs = resample(read_cur(&cur(128, (10, 8, 63, 100), (12, 8))).unwrap());
        assert_eq!(imgs.iter().map(|i| (i.nominal, i.width)).collect::<Vec<_>>(), [(24, 32), (32, 43), (48, 64), (64, 86), (96, 128)]);
        let alpha = |x: usize| imgs[0].pixels[(10 * 32 + x) * 4 + 3];
        // Die linke Kante liegt mitten in einem Pixel (10 / 4 = 2,5): halb gedeckt statt Treppe
        assert_eq!((alpha(1), alpha(2), alpha(3)), (0, 128, 255));
        assert_eq!(imgs[0].hot, (3, 2));
    }

    #[test]
    fn broken_files_are_refused() {
        let good = cur(32, (0, 0, 8, 8), (0, 0));
        for n in 0..good.len().min(200) {
            let _ = read_cur(&good[..n]);
        }
        assert!(read_cur(&good[..60]).is_none());
        assert!(read_cur(b"\0\0\x01\0\x01\0").is_none(), "Symbol statt Zeiger");
        assert_eq!(theme_name("../../etc"), "etc");
        assert_eq!(theme_name("nocta-zeiger"), theme_name(""));
    }

    /// Sichtprüfung mit einem echten Paket: `NOCTA_CURSOR_PACK=x.zip NOCTA_CURSOR_PNG=y.png`
    #[test]
    fn real_package_png() {
        let (Some(pack), Some(png)) = (std::env::var_os("NOCTA_CURSOR_PACK"), std::env::var_os("NOCTA_CURSOR_PACK_PNG")) else { return };
        let d = tmp("echt");
        let name = import_to(Path::new(&pack), &d).unwrap();
        println!("{name}");
        let k = 6;
        let list = [Shape::Hand, Shape::Grab, Shape::Grabbing];
        let mut sheet = tiny_skia::Pixmap::new(32 * k * 4, 32 * k).unwrap();
        sheet.fill(tiny_skia::Color::from_rgba8(70, 110, 120, 255));
        let mut put = |i: u32, px: &[u8], w: u32, h: u32, hot: (i32, i32)| {
            let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
            for (d, s) in pm.pixels_mut().iter_mut().zip(px.chunks_exact(4)) {
                *d = tiny_skia::PremultipliedColorU8::from_rgba(s[2], s[1], s[0], s[3]).unwrap();
            }
            let mut red = tiny_skia::Paint::default();
            red.set_color_rgba8(255, 0, 0, 255);
            if let Some(r) = tiny_skia::Rect::from_xywh(hot.0 as f32 - 2.0, hot.1 as f32 - 2.0, 4.0, 4.0) {
                pm.fill_rect(r, &red, tiny_skia::Transform::identity(), None);
            }
            let id = tiny_skia::Transform::identity();
            sheet.draw_pixmap((i * 32 * k) as i32, 0, pm.as_ref(), &tiny_skia::PixmapPaint::default(), id, None);
        };
        let a = crate::cursor::draw(Shape::Arrow, k as f32, 0.0);
        put(0, &a.pixels, a.size.0 as u32, a.size.1 as u32, (7 * k as i32, 4 * k as i32));
        for (n, s) in list.into_iter().enumerate() {
            let data = std::fs::read(d.join(&name).join("cursors").join(s.xcursor_names()[0])).unwrap();
            let img = crate::cursor::scaled(&crate::cursor::read_xcursor(&data).unwrap(), 24.0 * k as f32).unwrap();
            put(n as u32 + 1, &img.pixels, img.size.0 as u32, img.size.1 as u32, img.hot);
        }
        sheet.save_png(png).unwrap();
        std::fs::remove_dir_all(d).unwrap();
    }
}
