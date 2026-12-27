//! Format des Bildschirmfotos (D-203): Vorgabe aus `~/.config/nocta/screenshot`, JPEG, GIF und WebP schreiben.
//!
//! Das GIF entsteht während der Aufnahme: Je Bild kommt nur hinein, was sich geändert hat, mit
//! eigener Farbtafel. Unveränderte Punkte bleiben durchsichtig, so flackert nichts nach.
//! WebP (D-202) hat volle Farben: Vom geänderten Rechteck kommt ein eigenes Bild hinein, ohne Verlust,
//! wo das klein bleibt.

use nocta_i18n::{tf, tr};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::io::{Seek, SeekFrom, Write};
use tiny_skia::{Pixmap, PixmapPaint, Transform};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    Gif,
    WebP,
}

impl Format {
    pub const ALL: [Format; 4] = [Format::Png, Format::Jpeg, Format::Gif, Format::WebP];

    pub fn key(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg => "jpeg",
            Format::Gif => "gif",
            Format::WebP => "webp",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Png => "PNG",
            Format::Jpeg => "JPEG",
            Format::Gif => "GIF",
            Format::WebP => "WebP",
        }
    }

    /// Aufnahme mit Dauer statt eines Fotos
    pub fn moves(self) -> bool {
        matches!(self, Format::Gif | Format::WebP)
    }

    pub fn from_key(s: &str) -> Option<Format> {
        Format::ALL.into_iter().find(|f| f.key() == s)
    }
}

/// Wählbare Dauer einer Aufnahme in Sekunden
pub const SECONDS: [u32; 7] = [2, 3, 5, 8, 10, 15, 30];

/// Was in der Leiste vorgewählt ist
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prefs {
    pub format: Format,
    pub seconds: u32,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs { format: Format::Png, seconds: 5 }
    }
}

impl Prefs {
    fn parse(text: &str) -> Prefs {
        let mut p = Prefs::default();
        for (k, v) in text.lines().filter_map(|l| l.split_once('=')) {
            match k {
                "format" => p.format = Format::from_key(v).unwrap_or(p.format),
                "seconds" => p.seconds = v.parse().ok().filter(|s| SECONDS.contains(s)).unwrap_or(p.seconds),
                _ => {}
            }
        }
        p
    }

    pub fn load() -> Prefs {
        let text = crate::config_dir().and_then(|d| std::fs::read_to_string(d.join("screenshot")).ok());
        Prefs::parse(&text.unwrap_or_default())
    }

    pub fn set(key: &str, value: &str) -> Result<(), String> {
        let mut p = Prefs::load();
        let known = match key {
            "format" => Format::from_key(value).map(|f| p.format = f),
            "seconds" => value.parse().ok().filter(|s| SECONDS.contains(s)).map(|s| p.seconds = s),
            _ => None,
        };
        known.ok_or_else(|| tf!("„{key} {value}“ gibt es nicht", "There is no “{key} {value}”"))?;
        let dir = crate::config_dir().ok_or_else(|| tr("Kein persönlicher Ordner").to_string())?;
        crate::write_atomic(&dir.join("screenshot"), &format!("format={}\nseconds={}\n", p.format.key(), p.seconds))
            .map_err(|e| tf!("nicht gespeichert: {e}", "not saved: {e}"))
    }

    /// Für die Einstellungen
    pub fn state() -> Value {
        let p = Prefs::load();
        json!({"ok": true, "format": p.format.key(), "seconds": p.seconds, "choices": SECONDS})
    }
}

/// Als JPEG speichern. Durchsichtiges (freie Form) wird weiß, JPEG kennt keine Transparenz.
pub fn save_jpeg(img: &Pixmap, file: &str) -> Result<(), String> {
    let (w, h) = (u16::try_from(img.width()), u16::try_from(img.height()));
    let (Ok(w), Ok(h)) = (w, h) else { return Err("zu groß für JPEG".into()) };
    // Vormultipliziert: Was zur vollen Deckung fehlt, füllt Weiß
    let rgb: Vec<u8> = img.pixels().iter().flat_map(|p| [p.red(), p.green(), p.blue()].map(|c| c + (255 - p.alpha()))).collect();
    let mut enc = jpeg_encoder::Encoder::new_file(file, 92).map_err(|e| e.to_string())?;
    // Volle Farbauflösung: Farbige Schrift auf dunklem Grund franst sonst aus
    enc.set_sampling_factor(jpeg_encoder::SamplingFactor::F_1_1);
    enc.encode(&rgb, w, h, jpeg_encoder::ColorType::Rgb).map_err(|e| e.to_string())
}

// ---- Aufnahmen ----------------------------------------------------------------------------------------

/// Mehr Punkte bekommt keine Aufnahme: 3440×1440 über 10 s wären als GIF sonst schnell über 100 MB
const MAX_PIXELS: f32 = 1920.0 * 1080.0;

/// Auf höchstens [`MAX_PIXELS`] verkleinern
pub fn fit(img: Pixmap) -> Pixmap {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let k = (MAX_PIXELS / (w * h)).sqrt();
    if k >= 1.0 {
        return img;
    }
    let Some(mut out) = Pixmap::new((w * k).round().max(1.0) as u32, (h * k).round().max(1.0) as u32) else { return img };
    let paint = PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
    let to = Transform::from_scale(out.width() as f32 / w, out.height() as f32 / h);
    out.draw_pixmap(0, 0, img.as_ref(), &paint, to, None);
    out
}

/// Rechteck (x0, y0, x1, y1) um alles, worin sich zwei RGBA-Bilder unterscheiden
fn changed_rect(a: &[u8], b: &[u8], w: usize) -> Option<(usize, usize, usize, usize)> {
    let (mut x0, mut x1, mut y0, mut y1) = (w, 0, usize::MAX, 0);
    let rows = a.chunks_exact(w * 4).zip(b.chunks_exact(w * 4)).enumerate();
    for (y, (a, b)) in rows.filter(|(_, (a, b))| a != b) {
        let differs = |x: &usize| a[x * 4..x * 4 + 4] != b[x * 4..x * 4 + 4];
        x0 = (0..x0).find(differs).unwrap_or(x0);
        x1 = (x1..w).rev().find(differs).map_or(x1, |x| x + 1);
        (y0, y1) = (y0.min(y), y + 1);
    }
    (y1 > 0).then_some((x0, y0, x1, y1))
}

/// Schreibt Bilder mit ihrem Zeitpunkt (Sekunden seit Beginn) als endlos laufendes GIF
pub struct GifWriter<W: Write> {
    enc: gif::Encoder<W>,
    size: (usize, usize),
    /// Zuletzt gezeigtes Bild (R, G, B, A)
    last: Vec<u8>,
    /// Steht noch aus, bis klar ist, wie lange es zu sehen ist
    pending: Option<(gif::Frame<'static>, u32)>,
}

/// Durchsichtig in jeder Farbtafel
const CLEAR: u8 = 0;

impl<W: Write> GifWriter<W> {
    pub fn new(out: W, w: u32, h: u32) -> Result<Self, String> {
        let (gw, gh) = (u16::try_from(w).map_err(|e| e.to_string())?, u16::try_from(h).map_err(|e| e.to_string())?);
        let mut enc = gif::Encoder::new(out, gw, gh, &[]).map_err(|e| e.to_string())?;
        enc.set_repeat(gif::Repeat::Infinite).map_err(|e| e.to_string())?;
        Ok(GifWriter { enc, size: (w as usize, h as usize), last: vec![0; (w * h * 4) as usize], pending: None })
    }

    /// Bild `rgba` ab Sekunde `at`. Hat sich nichts geändert, bleibt das vorige länger stehen.
    pub fn frame(&mut self, rgba: &[u8], at: f32) -> Result<(), String> {
        let w = self.size.0;
        if rgba.len() != self.last.len() {
            return Err("Bildgröße hat sich geändert".into());
        }
        let changed = |x: usize, y: usize| {
            let i = (y * w + x) * 4;
            rgba[i + 3] >= 128 && rgba[i..i + 4] != self.last[i..i + 4]
        };
        let (x0, y0, x1, y1) = match changed_rect(rgba, &self.last, w) {
            Some(r) => r,
            None if self.pending.is_some() => return Ok(()),
            None => (0, 0, 1, 1), // erstes Bild ganz durchsichtig
        };
        let mut colors = Vec::new();
        for y in y0..y1 {
            let row =
                (x0..x1).filter(|x| changed(*x, y)).map(|x| [rgba[(y * w + x) * 4], rgba[(y * w + x) * 4 + 1], rgba[(y * w + x) * 4 + 2]]);
            colors.extend(row);
        }
        let mut map = Palette::new(&colors);
        let mut buffer = Vec::with_capacity((x1 - x0) * (y1 - y0));
        let mut next = colors.iter();
        for y in y0..y1 {
            buffer.extend((x0..x1).map(|x| if changed(x, y) { map.index(*next.next().unwrap(), x, y) } else { CLEAR }));
        }
        let frame = gif::Frame {
            left: x0 as u16,
            top: y0 as u16,
            width: (x1 - x0) as u16,
            height: (y1 - y0) as u16,
            palette: Some(map.table()),
            transparent: Some(CLEAR),
            dispose: gif::DisposalMethod::Keep,
            buffer: buffer.into(),
            ..Default::default()
        };
        // Hundertstel ab Beginn gerundet, nicht je Bild: Rundungsfehler summieren sich so nicht
        let cs = (at * 100.0).round() as u32;
        self.flush(cs)?;
        self.pending = Some((frame, cs));
        self.last.copy_from_slice(rgba);
        Ok(())
    }

    fn flush(&mut self, until: u32) -> Result<(), String> {
        let Some((mut f, from)) = self.pending.take() else { return Ok(()) };
        // Unter 2 Hundertsteln bremsen viele Programme das ganze GIF aus
        f.delay = until.saturating_sub(from).clamp(2, u16::MAX as u32) as u16;
        self.enc.write_frame(&f).map_err(|e| e.to_string())
    }

    pub fn finish(mut self, end: f32) -> Result<W, String> {
        if self.pending.is_none() {
            return Err("keine Bilder".into());
        }
        self.flush((end * 100.0).round() as u32)?;
        self.enc.into_inner().map_err(|e| e.to_string())
    }
}

/// Farbtafel aus höchstens 255 Farben (Platz 0 bleibt durchsichtig)
struct Palette {
    colors: Vec<[u8; 3]>,
    /// Genau eine Farbe je Eintrag, kein Suchen und kein Raster nötig
    exact: Option<HashMap<[u8; 3], u8>>,
    /// Nächster Eintrag je Farbe mit 6 Bit pro Kanal, wird beim ersten Treffer gefüllt
    near: Vec<u8>,
}

/// Raster gegen Streifen in Verläufen; fest am Ort, damit es zwischen den Bildern nicht flimmert
const BAYER: [[i32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

impl Palette {
    fn new(px: &[[u8; 3]]) -> Palette {
        let mut exact = HashMap::new();
        for c in px {
            let n = (exact.len() + 1) as u8;
            exact.entry(*c).or_insert(n);
            if exact.len() > 255 {
                return Palette::reduced(px);
            }
        }
        let mut colors = vec![[0; 3]; exact.len()];
        exact.iter().for_each(|(c, i)| colors[*i as usize - 1] = *c);
        Palette { colors, exact: Some(exact), near: Vec::new() }
    }

    fn reduced(px: &[[u8; 3]]) -> Palette {
        let sample: Vec<[u8; 3]> = px.iter().step_by((px.len() / 40_000).max(1)).copied().collect();
        let mut count: HashMap<[u8; 3], u32> = HashMap::new();
        sample.iter().for_each(|c| *count.entry(*c).or_default() += 1);
        // Große einfarbige Flächen (Fenster, Schrift) behalten ihre genaue Farbe
        let mut often: Vec<([u8; 3], u32)> = count.into_iter().filter(|(_, n)| *n as usize * 300 > sample.len()).collect();
        often.sort_by_key(|(c, n)| (std::cmp::Reverse(*n), *c));
        let mut colors: Vec<[u8; 3]> = often.into_iter().take(48).map(|(c, _)| c).collect();
        // NeuQuant will eine Mindestmenge
        let bytes: Vec<u8> = sample.iter().cycle().take(sample.len().max(2000)).flat_map(|c| [c[0], c[1], c[2], 255]).collect();
        let nq = color_quant::NeuQuant::new(1, 255 - colors.len(), &bytes);
        colors.extend(nq.color_map_rgb().chunks_exact(3).map(|c| [c[0], c[1], c[2]]));
        colors.truncate(255);
        let mut p = Palette { colors, exact: None, near: vec![CLEAR; 1 << 18] };
        for i in 0..p.colors.len() {
            let k = Palette::cell(p.colors[i]);
            if p.near[k] == CLEAR {
                p.near[k] = i as u8 + 1;
            }
        }
        p
    }

    fn cell(c: [u8; 3]) -> usize {
        (c[0] as usize >> 2) << 12 | (c[1] as usize >> 2) << 6 | c[2] as usize >> 2
    }

    fn dist(a: [u8; 3], b: [u8; 3]) -> i32 {
        (0..3).map(|i| (a[i] as i32 - b[i] as i32).pow(2)).sum()
    }

    fn nearest(&mut self, c: [u8; 3]) -> u8 {
        let k = Palette::cell(c);
        if self.near[k] == CLEAR {
            let best = (0..self.colors.len()).min_by_key(|i| Palette::dist(self.colors[*i], c)).unwrap_or(0);
            self.near[k] = best as u8 + 1;
        }
        self.near[k]
    }

    fn index(&mut self, c: [u8; 3], x: usize, y: usize) -> u8 {
        if let Some(m) = &self.exact {
            return m[&c];
        }
        let n = self.nearest(c);
        if Palette::dist(self.colors[n as usize - 1], c) <= 12 {
            return n;
        }
        let d = BAYER[y % 4][x % 4] - 7;
        self.nearest(c.map(|v| (v as i32 + d).clamp(0, 255) as u8))
    }

    fn table(&self) -> Vec<u8> {
        std::iter::once([0; 3]).chain(self.colors.iter().copied()).flatten().collect()
    }
}

/// Güte der verlustbehafteten Bilder
const QUALITY: f32 = 90.0;
/// Bis zu dieser Fläche wird auch ohne Verlust gepackt; darüber dauert beides zusammen zu lange
const SMALL: usize = 500 * 500;

type Packed = std::thread::JoinHandle<Result<Vec<u8>, String>>;

/// Schreibt Bilder mit ihrem Zeitpunkt als endlos laufendes WebP. Gepackt wird auf mehreren Kernen,
/// jedes Bild für sich; in die Datei kommen sie der Reihe nach.
pub struct WebpWriter<W: Write + Seek> {
    out: W,
    size: (usize, usize),
    last: Vec<u8>,
    /// Lage, Beginn in Millisekunden und das Bild in Arbeit; das letzte wartet auf sein Ende
    queue: VecDeque<([usize; 4], u32, Packed)>,
    workers: usize,
}

/// Bilddaten eines einzelnen WebP: alles nach dem Dateikopf, ohne den Kopf für Erweiterungen
fn webp_chunks(file: &[u8]) -> &[u8] {
    match file.get(12..16) {
        Some(b"VP8X") => &file[30..],
        _ => file.get(12..).unwrap_or_default(),
    }
}

/// Ein Bild packen: ohne Verlust, solange das höchstens ein Byte je Punkt braucht (Oberflächen, Text)
fn pack(rgba: &[u8], w: usize, h: usize, try_exact: bool) -> Result<Vec<u8>, String> {
    let encode = |exact: bool| {
        let mut c = webp::WebPConfig::new().map_err(|_| "WebP nicht verfügbar")?;
        (c.lossless, c.method, c.quality) = if exact { (1, 0, 20.0) } else { (0, 2, QUALITY) };
        let file = webp::Encoder::from_rgba(rgba, w as u32, h as u32).encode_advanced(&c).map_err(|e| format!("WebP: {e:?}"))?;
        Ok::<_, String>(webp_chunks(&file).to_vec())
    };
    if try_exact {
        let exact = encode(true)?;
        if exact.len() <= w * h {
            return Ok(exact);
        }
    }
    encode(false)
}

impl<W: Write + Seek> WebpWriter<W> {
    pub fn new(out: W, w: u32, h: u32) -> Result<Self, String> {
        if w.max(h) > 16383 || w.min(h) == 0 {
            return Err("Größe passt nicht in WebP".into());
        }
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let (size, last) = ((w as usize, h as usize), vec![0; (w * h * 4) as usize]);
        // Zwei Kerne bleiben für den Bildschirm und das, was gerade aufgenommen wird
        Ok(WebpWriter { out, size, last, queue: VecDeque::new(), workers: cores.saturating_sub(2).clamp(1, 6) })
    }

    pub fn frame(&mut self, rgba: &[u8], at: f32) -> Result<(), String> {
        let (w, h) = self.size;
        if rgba.len() != self.last.len() {
            return Err("Bildgröße hat sich geändert".into());
        }
        let ms = (at * 1000.0).round() as u32;
        let first = self.queue.is_empty();
        let (x0, y0, x1, y1) = match changed_rect(rgba, &self.last, w) {
            // Das erste Bild ist lange zu sehen: ganz und möglichst ohne Verlust
            _ if first => {
                self.header(rgba.chunks_exact(4).any(|p| p[3] < 255))?;
                (0, 0, w, h)
            }
            None => return Ok(()),
            // Lage gibt es nur in geraden Zahlen
            Some((x0, y0, x1, y1)) => (x0 & !1, y0 & !1, x1, y1),
        };
        let (rw, rh) = (x1 - x0, y1 - y0);
        let part: Vec<u8> = (y0..y1).flat_map(|y| &rgba[(y * w + x0) * 4..(y * w + x1) * 4]).copied().collect();
        let job = std::thread::spawn(move || pack(&part, rw, rh, first || rw * rh <= SMALL));
        self.queue.push_back(([x0, y0, rw, rh], ms, job));
        self.last.copy_from_slice(rgba);
        while self.queue.len() > self.workers {
            self.write_front(self.queue[1].1)?;
        }
        Ok(())
    }

    fn put(&mut self, data: &[u8]) -> Result<(), String> {
        self.out.write_all(data).map_err(|e| e.to_string())
    }

    /// Dateikopf; die Länge trägt [`Self::finish`] nach
    fn header(&mut self, alpha: bool) -> Result<(), String> {
        let mut h = b"RIFF\0\0\0\0WEBPVP8X".to_vec();
        h.extend(10u32.to_le_bytes());
        h.extend([if alpha { 0x12 } else { 0x02 }, 0, 0, 0]);
        h.extend(u24(self.size.0 - 1));
        h.extend(u24(self.size.1 - 1));
        // Hintergrund durchsichtig, 0 Wiederholungen heißt endlos
        h.extend(b"ANIM\x06\0\0\0\0\0\0\0\0\0");
        self.put(&h)
    }

    fn write_front(&mut self, until: u32) -> Result<(), String> {
        let Some(([x, y, w, h], from, job)) = self.queue.pop_front() else { return Ok(()) };
        let data = job.join().unwrap_or_else(|_| Err("WebP-Packer abgestürzt".into()))?;
        let mut f = b"ANMF".to_vec();
        f.extend((16 + data.len() as u32).to_le_bytes());
        for v in [x / 2, y / 2, w - 1, h - 1, until.saturating_sub(from).max(1) as usize] {
            f.extend(u24(v));
        }
        f.push(0x02); // ersetzt das Rechteck, statt sich darüberzulegen
        f.extend(data);
        self.put(&f)
    }

    pub fn finish(mut self, end: f32) -> Result<W, String> {
        if self.queue.is_empty() {
            return Err("keine Bilder".into());
        }
        while !self.queue.is_empty() {
            let until = self.queue.get(1).map_or((end * 1000.0).round() as u32, |n| n.1);
            self.write_front(until)?;
        }
        let e = |e: std::io::Error| e.to_string();
        let len = self.out.stream_position().map_err(e)?;
        self.out.seek(SeekFrom::Start(4)).map_err(e)?;
        self.put(&(len as u32 - 8).to_le_bytes())?;
        self.out.seek(SeekFrom::Start(len)).map_err(e)?;
        Ok(self.out)
    }
}

fn u24(v: usize) -> [u8; 3] {
    let b = (v as u32).to_le_bytes();
    [b[0], b[1], b[2]]
}

/// Aufnahme als GIF oder WebP
pub enum Movie<W: Write + Seek> {
    Gif(GifWriter<W>),
    WebP(WebpWriter<W>),
}

impl<W: Write + Seek> Movie<W> {
    pub fn new(format: Format, out: W, w: u32, h: u32) -> Result<Self, String> {
        match format {
            Format::WebP => WebpWriter::new(out, w, h).map(Movie::WebP),
            _ => GifWriter::new(out, w, h).map(Movie::Gif),
        }
    }

    /// Bild ab Sekunde `at`; hat sich nichts geändert, bleibt das vorige länger stehen
    pub fn frame(&mut self, rgba: &[u8], at: f32) -> Result<(), String> {
        match self {
            Movie::Gif(g) => g.frame(rgba, at),
            Movie::WebP(g) => g.frame(rgba, at),
        }
    }

    pub fn finish(self, end: f32) -> Result<W, String> {
        match self {
            Movie::Gif(g) => g.finish(end),
            Movie::WebP(g) => g.finish(end),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(data: &[u8]) -> (Vec<Vec<u8>>, Vec<u16>) {
        let mut o = gif::DecodeOptions::new();
        o.set_color_output(gif::ColorOutput::RGBA);
        let mut d = o.read_info(data).unwrap();
        let w = d.width() as usize;
        let mut canvas = vec![0u8; w * d.height() as usize * 4];
        let (mut shown, mut delays) = (Vec::new(), Vec::new());
        while let Some(f) = d.read_next_frame().unwrap() {
            for (i, p) in f.buffer.chunks_exact(4).enumerate().filter(|(_, p)| p[3] > 0) {
                let (x, y) = (f.left as usize + i % f.width as usize, f.top as usize + i / f.width as usize);
                canvas[(y * w + x) * 4..][..4].copy_from_slice(p);
            }
            shown.push(canvas.clone());
            delays.push(f.delay);
        }
        (shown, delays)
    }

    #[test]
    fn gif_keeps_flat_colours_timing_and_form() {
        let (w, h) = (20usize, 10usize);
        // Links einfarbig, rechts durchsichtig (freie Form)
        let mut a: Vec<u8> = (0..w * h).flat_map(|i| if i % w < 15 { [30, 40, 50, 255] } else { [0; 4] }).collect();
        let mut g = GifWriter::new(Vec::new(), w as u32, h as u32).unwrap();
        g.frame(&a, 0.0).unwrap();
        g.frame(&a, 0.08).unwrap(); // unverändert: kein eigenes Bild
        a[(3 * w + 4) * 4..][..4].copy_from_slice(&[255, 0, 9, 255]);
        let b = a.clone();
        g.frame(&b, 0.996).unwrap();
        let (shown, delays) = read(&g.finish(2.5).unwrap());
        assert_eq!(delays, [100, 150]);
        assert_eq!(shown.last().unwrap(), &b);
        assert_eq!(shown[0][(3 * w + 4) * 4..][..4], [30, 40, 50, 255]);
        assert!(GifWriter::new(Vec::new(), 4, 4).unwrap().finish(1.0).is_err());
    }

    #[test]
    fn gif_with_many_colours_stays_close() {
        let (w, h) = (160usize, 120usize);
        // Verlauf mit einer großen einfarbigen Fläche
        let img: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let (x, y) = (i % w, i / w);
                if x < 60 && y < 60 {
                    [38, 38, 41, 255]
                } else {
                    [x as u8, (y * 2) as u8, 120, 255]
                }
            })
            .collect();
        let mut g = GifWriter::new(Vec::new(), w as u32, h as u32).unwrap();
        g.frame(&img, 0.0).unwrap();
        let (shown, _) = read(&g.finish(1.0).unwrap());
        assert_eq!(shown[0][..4], [38, 38, 41, 255]);
        let off: u64 = shown[0].iter().zip(&img).map(|(a, b)| a.abs_diff(*b) as u64).sum();
        assert!(off < img.len() as u64 * 5, "im Mittel {}", off as f32 / img.len() as f32);
    }

    fn read_webp(data: Vec<u8>) -> (Vec<Vec<u8>>, Vec<u32>) {
        let mut d = image_webp::WebPDecoder::new(std::io::Cursor::new(data)).unwrap();
        assert!(d.is_animated() && d.loop_count() == image_webp::LoopCount::Forever);
        let (mut shown, mut times) = (Vec::new(), Vec::new());
        for _ in 0..d.num_frames() {
            let mut buf = vec![0; d.output_buffer_size().unwrap()];
            times.push(d.read_frame(&mut buf).unwrap());
            shown.push(if d.has_alpha() { buf } else { buf.chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect() });
        }
        (shown, times)
    }

    #[test]
    fn webp_keeps_colours_timing_and_form() {
        let (w, h) = (61usize, 40usize);
        // Mehr Farben, als ein GIF kann, rechts durchsichtig
        let img = |t: usize| -> Vec<u8> {
            let px = |i: usize| match (i % w, i / w) {
                (x, _) if x >= 50 => [0; 4],
                (x, y) if t > 0 && x > 20 && y > 9 => [200, (x * 4) as u8, (y * 6) as u8, 255],
                (x, y) => [(x * 5) as u8, (y * 6) as u8, 90, 255],
            };
            (0..w * h).flat_map(px).collect()
        };
        for alpha in [true, false] {
            let make = |t| img(t).chunks(4).flat_map(|p| [p[0], p[1], p[2], if alpha { p[3] } else { 255 }]).collect::<Vec<u8>>();
            let mut g = WebpWriter::new(std::io::Cursor::new(Vec::new()), w as u32, h as u32).unwrap();
            for (t, at) in [(0, 0.0), (0, 0.08), (1, 0.996), (0, 1.25)] {
                g.frame(&make(t), at).unwrap();
            }
            let (shown, times) = read_webp(g.finish(2.5).unwrap().into_inner());
            assert_eq!(times, [996, 254, 1250]);
            assert!(shown == [make(0), make(1), make(0)], "Oberflächen ohne Verlust");
        }
        assert!(WebpWriter::new(std::io::Cursor::new(Vec::new()), 4, 4).unwrap().finish(1.0).is_err());
    }

    #[test]
    fn noisy_webp_frames_are_lossy_but_close() {
        let (w, h) = (200usize, 100usize);
        let mut k = 1u32;
        let mut img = || -> Vec<u8> {
            let px = (0..w * h).flat_map(|i| {
                k = k.wrapping_mul(1103515245).wrapping_add(12345);
                let n = (k >> 16) as u8 & 15;
                [100 + (i % w / 2) as u8 + n, 90 + n, 120 + n, 255]
            });
            px.collect()
        };
        let all: Vec<_> = (0..8).map(|_| img()).collect();
        let mut g = WebpWriter::new(std::io::Cursor::new(Vec::new()), w as u32, h as u32).unwrap();
        all.iter().enumerate().for_each(|(i, f)| g.frame(f, i as f32 * 0.08).unwrap());
        let data = g.finish(0.64).unwrap().into_inner();
        assert!(data.len() < w * h * 8);
        let (shown, times) = read_webp(data);
        assert_eq!((shown.len(), times.iter().sum::<u32>()), (8, 640));
        for (a, b) in shown.iter().zip(&all) {
            let off: u64 = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b) as u64).sum();
            assert!(off < b.len() as u64 * 5, "im Mittel {}", off as f32 / b.len() as f32);
        }
    }

    #[test]
    fn huge_pictures_shrink_and_jpeg_fills_white() {
        let img = fit(Pixmap::new(3440, 1440).unwrap());
        assert!(img.width() as f32 * img.height() as f32 <= MAX_PIXELS * 1.01 && img.width() > 2000);
        assert_eq!(fit(Pixmap::new(300, 200).unwrap()).width(), 300);
        let f = std::env::temp_dir().join(format!("nocta-jpeg-{}.jpg", std::process::id()));
        save_jpeg(&Pixmap::new(16, 16).unwrap(), f.to_str().unwrap()).unwrap();
        let px = zune_jpeg::JpegDecoder::new(std::fs::read(&f).unwrap()).decode().unwrap();
        std::fs::remove_file(f).unwrap();
        assert!(px.iter().all(|v| *v > 250));
    }

    #[test]
    fn prefs_ignore_nonsense() {
        assert_eq!(Prefs::parse("format=gif\nseconds=10\n"), Prefs { format: Format::Gif, seconds: 10 });
        assert_eq!(Prefs::parse("format=bmp\nseconds=999\nx"), Prefs::default());
    }
}
