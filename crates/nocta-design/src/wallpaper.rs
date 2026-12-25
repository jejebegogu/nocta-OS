//! Hintergrundbilder: der Standard „Nocta Glasshaus“, weitere gerechnete Motive, eigene Bilder
//! und die Einstellung, welches davon auf welchem Bildschirm liegt (D-104).
//!
//! Glasshaus: farbige Leuchtflecken (Lagune, Koralle, Sonne) auf canvas plus leichte Vignette.
//! Das Glas der Fenster braucht Farbe dahinter, die es brechen kann.
//!
//! Einstellung `~/.config/nocta/wallpaper`, eine Zeile je Ziel:
//! ```text
//! default=builtin:glasshaus fill 50
//! output.DP-1=own:strand-1a2b3c4d fit 50
//! ```
//! Eigene Bilder liegen aufbereitet in `~/.local/share/nocta/wallpapers/<kennung>.png`, dazu
//! `<kennung>.small.png` für Vorschau und Sperrbildschirm (geschrieben von `nocta-ctl wallpaper`).

use crate::picture::{self, Picture};
use crate::{tokens, Art, ArtKind, Color};
use nocta_i18n::{tf, tr};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Hintergrundbild als ARGB8888 (B, G, R, A), deckend.
#[derive(Clone)]
pub struct Wallpaper {
    pub width: i32,
    pub height: i32,
    pub pixels: Arc<Vec<u8>>,
}

/// Kennung des Standard-Hintergrunds
pub const GLASSHAUS: &str = "glasshaus";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Builtin(String),
    /// Eigenes Bild (Kennung im Bilderordner)
    Own(String),
}

impl Source {
    pub fn parse(s: &str) -> Option<Source> {
        let (kind, id) = s.split_once(':')?;
        // Kennungen werden zu Dateinamen: nichts zulassen, was den Ordner verlässt
        if id.is_empty() || !id.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') {
            return None;
        }
        match kind {
            "builtin" => Some(Source::Builtin(id.into())),
            "own" => Some(Source::Own(id.into())),
            _ => None,
        }
    }
}

impl std::fmt::Display for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Source::Builtin(id) => write!(f, "builtin:{id}"),
            Source::Own(id) => write!(f, "own:{id}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fit {
    /// Bildschirm füllen, Überstehendes abschneiden
    Fill,
    /// Ganzes Bild zeigen, Ränder mit einer weichen Fassung des Bilds füllen
    Whole,
}

impl Fit {
    pub fn name(self) -> &'static str {
        match self {
            Fit::Fill => "fill",
            Fit::Whole => "fit",
        }
    }
    pub fn parse(s: &str) -> Option<Fit> {
        match s {
            "fill" => Some(Fit::Fill),
            "fit" => Some(Fit::Whole),
            _ => None,
        }
    }
}

/// Was auf einem Bildschirm liegt
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Choice {
    pub source: Source,
    pub fit: Fit,
    /// Sichtbarer Ausschnitt beim Füllen: 0 = oben bzw. links, 50 = Mitte, 100 = unten bzw. rechts
    pub pos: u8,
}

impl Default for Choice {
    fn default() -> Self {
        Choice { source: Source::Builtin(GLASSHAUS.into()), fit: Fit::Fill, pos: 50 }
    }
}

impl Choice {
    fn parse(s: &str) -> Option<Choice> {
        let mut it = s.split_whitespace();
        let source = Source::parse(it.next()?)?;
        let fit = it.next().and_then(Fit::parse).unwrap_or(Fit::Fill);
        let pos = it.next().and_then(|p| p.parse::<u8>().ok()).unwrap_or(50).min(100);
        Some(Choice { source, fit, pos })
    }
}

impl std::fmt::Display for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {} {}", self.source, self.fit.name(), self.pos)
    }
}

/// Einstellung des Benutzers: ein Hintergrund für alle, dazu Ausnahmen je Bildschirm
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Setting {
    pub all: Choice,
    pub outputs: BTreeMap<String, Choice>,
}

impl Setting {
    pub fn parse(src: &str) -> Setting {
        let mut s = Setting::default();
        for line in src.lines() {
            let Some((k, v)) = line.trim().split_once('=') else { continue };
            let Some(c) = Choice::parse(v) else { continue };
            match k.strip_prefix("output.") {
                Some(name) => drop(s.outputs.insert(name.into(), c)),
                None if k == "default" => s.all = c,
                None => {}
            }
        }
        s
    }
    pub fn to_file(&self) -> String {
        let mut out = format!("# Hintergrundbild (Einstellungen → Hintergrund)\ndefault={}\n", self.all);
        for (name, c) in &self.outputs {
            out += &format!("output.{name}={c}\n");
        }
        out
    }
    pub fn load() -> Setting {
        path().and_then(|p| std::fs::read_to_string(p).ok()).map(|s| Setting::parse(&s)).unwrap_or_default()
    }
    pub fn for_output(&self, name: &str) -> &Choice {
        self.outputs.get(name).unwrap_or(&self.all)
    }
}

pub fn path() -> Option<PathBuf> {
    crate::look::path().map(|p| p.with_file_name("wallpaper"))
}

/// Ordner der eigenen, aufbereiteten Bilder
pub fn own_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .map(|d| d.join("nocta/wallpapers"))
}

/// Datei eines eigenen Bilds; `small` = kleine Fassung
pub fn own_file(id: &str, small: bool) -> Option<PathBuf> {
    own_dir().map(|d| d.join(format!("{id}{}.png", if small { ".small" } else { "" })))
}

/// Mitgelieferte Hintergründe (Kennung, Name), Standard zuerst
pub fn builtins() -> Vec<(&'static str, &'static str)> {
    let more = tokens().wallpapers.iter().map(|a| (a.id.as_str(), a.name.as_str()));
    std::iter::once((GLASSHAUS, tr("Glasshaus"))).chain(more).collect()
}

/// Hintergrund in Zielgröße. `small`: bei eigenen Bildern reicht die kleine Fassung (Vorschau,
/// Sperrbildschirm). Fehler, wenn es das Bild nicht gibt oder es nicht lesbar ist.
pub fn render(c: &Choice, width: i32, height: i32, small: bool) -> Result<Wallpaper, String> {
    let (w, h) = (width.max(1), height.max(1));
    match &c.source {
        Source::Builtin(id) if id == GLASSHAUS => Ok(generate(w, h)),
        Source::Builtin(id) => {
            let art = tokens().wallpapers.iter().find(|a| a.id == *id);
            art.map(|a| paint_art(a, w, h)).ok_or_else(|| tf!("Hintergrund „{id}“ gibt es nicht", "Wallpaper “{id}” does not exist"))
        }
        Source::Own(id) => {
            let file = own_file(id, small).ok_or("kein HOME")?;
            let pic = picture::read_png(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            Ok(Wallpaper { width: w, height: h, pixels: Arc::new(place(&pic, c, w, h)) })
        }
    }
}

/// Bild auf die Fläche legen, nie verzerrt
fn place(pic: &Picture, c: &Choice, w: i32, h: i32) -> Vec<u8> {
    let (iw, ih) = (pic.width as f32, pic.height as f32);
    let cover = |w: i32, h: i32| {
        let s = (w as f32 / iw).max(h as f32 / ih);
        let (cw, ch) = (w as f32 / s, h as f32 / s);
        let p = c.pos as f32 / 100.0;
        picture::resample(pic, ((iw - cw) * p, (ih - ch) * p, cw, ch), w, h)
    };
    if c.fit == Fit::Fill {
        return cover(w, h);
    }
    let s = (w as f32 / iw).min(h as f32 / ih);
    let (dw, dh) = (((iw * s).round() as i32).clamp(1, w), ((ih * s).round() as i32).clamp(1, h));
    let whole = picture::resample(pic, (0.0, 0.0, iw, ih), dw, dh);
    if (dw, dh) == (w, h) {
        return whole;
    }
    // Rand: dasselbe Bild winzig verkleinert und weich hochgezogen (starke Unschärfe), abgedunkelt
    let (tw, th) = ((w / 48).max(4), (h / 48).max(4));
    let mut tiny = cover(tw, th);
    tiny.chunks_exact_mut(4).for_each(|p| p[..3].iter_mut().for_each(|v| *v = (*v as f32 * 0.55) as u8));
    let tiny = Picture { width: tw, height: th, pixels: tiny };
    let mut out = picture::resample(&tiny, (0.0, 0.0, tw as f32, th as f32), w, h);
    let (x0, y0) = ((w - dw) / 2, (h - dh) / 2);
    for y in 0..dh {
        let (d, s) = ((((y + y0) * w + x0) * 4) as usize, (y * dw * 4) as usize);
        out[d..d + (dw * 4) as usize].copy_from_slice(&whole[s..s + (dw * 4) as usize]);
    }
    out
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn hash(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xff) as f32 / 255.0
}

/// Deterministisches Rauschen gegen Farbstufen in Verläufen (Dithering).
fn noise(x: i32, y: i32) -> f32 {
    hash(x, y) - 0.5
}

/// Weiches Werterauschen 0…1
fn smooth_noise(x: f32, y: f32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (smoothstep(0.0, 1.0, x - ix), smoothstep(0.0, 1.0, y - iy));
    let (i, j) = (ix as i32, iy as i32);
    let a = hash(i, j) * (1.0 - fx) + hash(i + 1, j) * fx;
    let b = hash(i, j + 1) * (1.0 - fx) + hash(i + 1, j + 1) * fx;
    a * (1.0 - fy) + b * fy
}

/// Mehrere Lagen Werterauschen, 0…1
fn fbm(x: f32, y: f32, octaves: i32) -> f32 {
    let (mut sum, mut amp, mut f, mut total) = (0.0, 0.5, 1.0, 0.0);
    for o in 0..octaves {
        sum += amp * smooth_noise(x * f + o as f32 * 17.3, y * f + o as f32 * 9.1);
        total += amp;
        amp *= 0.5;
        f *= 2.03;
    }
    sum / total
}

type Rgb = [f32; 3];

fn rgb(c: Color) -> Rgb {
    [c.r as f32, c.g as f32, c.b as f32]
}
fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}
fn add(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + b[i] * t)
}

/// Fläche Pixel für Pixel füllen, Zeilen auf die Prozessorkerne verteilt
fn paint(w: i32, h: i32, f: impl Fn(i32, i32) -> Rgb + Sync) -> Wallpaper {
    // Restkörnung gegen Farbringe; mit der Körnungs-Einstellung (look.rs) etwas schwächer
    let dither = crate::look::look().dither();
    let mut px = vec![0u8; w as usize * h as usize * 4];
    picture::rows(&mut px, w as usize * 4, |y, row| {
        for (x, p) in row.chunks_exact_mut(4).enumerate() {
            let c = f(x as i32, y as i32);
            let n = noise(x as i32, y as i32) * dither;
            let v = |c: f32| (c + n).clamp(0.0, 255.0) as u8;
            p.copy_from_slice(&[v(c[2]), v(c[1]), v(c[0]), 255]);
        }
    });
    Wallpaper { width: w, height: h, pixels: Arc::new(px) }
}

/// Mitgelieferte Motive. Gerechnet wird in Bildhöhen (u nach rechts ab Mitte, v nach unten),
/// deshalb sieht ein Motiv auf 21:9 breiter aus, aber nie gestreckt.
fn paint_art(a: &Art, w: i32, h: i32) -> Wallpaper {
    let c: Vec<Rgb> = a.colors.iter().map(|c| rgb(*c)).collect();
    let hf = h as f32;
    let half = w as f32 / hf / 2.0;
    let kind = a.kind;
    let at = move |x: i32| (x as f32 + 0.5) / hf - half;
    let tops: Vec<_> = if kind == ArtKind::Ridges { (0..w).map(|x| ridge_tops(at(x))).collect() } else { Vec::new() };
    paint(w, h, move |x, y| {
        let (u, v) = (at(x), (y as f32 + 0.5) / hf);
        match kind {
            ArtKind::Aurora => aurora(&c, u, v),
            ArtKind::Silk => silk(&c, u, v),
            ArtKind::Dunes => dunes(&c, u, v),
            ArtKind::Ridges => ridges(&c, u, v, &tops[x as usize]),
            ArtKind::Deep => deep(&c, u, v),
        }
    })
}

/// Sterne: je Zelle höchstens einer, Helligkeit und Lage aus der Zellnummer
fn stars(u: f32, v: f32) -> f32 {
    let mut sum = 0.0;
    for (cell, size, share) in [(0.022f32, 0.0011f32, 0.35), (0.06, 0.0019, 0.25)] {
        let (cx, cy) = ((u / cell).floor(), (v / cell).floor());
        let (i, j) = (cx as i32 + 4096, cy as i32);
        if hash(i, j) < share {
            let at = |s: i32| 0.2 + 0.6 * hash(i + s, j + 3 * s);
            let d = ((u / cell - cx - at(911)).powi(2) + (v / cell - cy - at(577)).powi(2)).sqrt() * cell;
            sum += (1.0 - smoothstep(0.2, 1.0, d / size)) * (0.25 + 0.75 * hash(i + 77, j + 13));
        }
    }
    sum
}

/// Farben: Himmel oben, Himmel am Horizont, Schleier unten, Schleier oben, Vordergrund
fn aurora(c: &[Rgb], u: f32, v: f32) -> Rgb {
    let mut p = mix(c[0], c[1], smoothstep(0.1, 0.95, v));
    p = add(p, [235.0, 242.0, 255.0], stars(u, v) * (1.0 - smoothstep(0.45, 0.85, v)) * 0.8);
    for (k, (base, height, strength)) in [(0.60f32, 0.46f32, 0.75f32), (0.44, 0.34, 0.42), (0.71, 0.24, 0.45)].into_iter().enumerate() {
        let k = k as f32;
        // Unterkante des Vorhangs: weite Wellen; Strahlen: feines Rauschen nur entlang u
        let edge = base + 0.10 * (u * 1.9 + k * 2.1).sin() + 0.05 * (u * 4.3 + k * 5.0).sin() - 0.10 * u * (1.0 - k * 0.6);
        let above = (edge - v) / height;
        if above < -0.08 {
            continue;
        }
        let rays = 0.45 + 0.55 * fbm(u * 9.0 + k * 31.0 + (v * 3.0).sin() * 0.25, k * 7.0, 3);
        let patch = smoothstep(0.25, 0.7, fbm(u * 1.4 + k * 11.0, 3.0 + k, 2));
        let glow = smoothstep(-0.08, 0.06, above) * (-above.max(0.0) * 2.3).exp() * rays * patch;
        p = add(p, mix(c[2], c[3], smoothstep(0.1, 0.95, above)), glow * strength);
    }
    let hill = |s: f32, f: f32| fbm(u * f + s, s, 4);
    let far = 0.84 - 0.13 * hill(5.0, 2.2);
    p = mix(p, mix(c[4], c[1], 0.38), smoothstep(-0.0012, 0.0012, v - far));
    let near = 0.955 - 0.13 * hill(23.0, 3.1);
    mix(p, c[4], smoothstep(-0.0012, 0.0012, v - near))
}

/// Farben: Schatten, Stoff, Licht, zweites Licht
fn silk(c: &[Rgb], u: f32, v: f32) -> Rgb {
    // Falten als verzerrte Wellen; Licht aus der Steigung quer zur Falte
    let f = |u: f32, v: f32| {
        let q = u * 0.75 + v * 1.1;
        let warp = 0.62 * (u * 1.7 - v * 1.3).sin() + 0.30 * (u * 3.1 + v * 2.2 + 1.3).sin() + 0.12 * (u * 5.2 - v * 4.1 + 0.4).sin();
        (q * 5.2 + warp * 3.1).sin() * 0.115 + (q * 11.0 + warp * 5.2 + 0.8).sin() * 0.030
    };
    let e = 0.002;
    let (z, dx, dy) = (f(u, v), f(u + e, v), f(u, v + e));
    let (nx, ny) = ((z - dx) / e, (z - dy) / e);
    let len = (nx * nx + ny * ny + 1.0).sqrt();
    // Licht von links oben: matter Grundton plus Seidenglanz
    let facing = ((-0.50 * nx - 0.62 * ny + 0.60) / len).max(0.0);
    let shine = ((-0.34 * nx - 0.40 * ny + 0.85) / len).max(0.0).powi(26);
    let warm = smoothstep(-0.2, 1.5, u * 0.7 + v * 0.8);
    let p = mix(c[0], c[1], (facing * 1.05).min(1.0));
    let p = add(p, mix(c[2], c[3], warm), shine * 0.55);
    let edge = 1.0 - 0.45 * smoothstep(0.35, 1.25, (u * u * 0.45 + (v - 0.5) * (v - 0.5) * 1.6).sqrt());
    p.map(|x| x * edge)
}

/// Farben: Himmel oben, Himmel am Horizont, Sonne, Sand im Licht, Sand im Schatten
fn dunes(c: &[Rgb], u: f32, v: f32) -> Rgb {
    let mut p = mix(c[0], c[1], smoothstep(0.0, 0.56, v).powf(1.25));
    let d = ((u - 0.38).powi(2) + (v - 0.36).powi(2)).sqrt();
    p = mix(p, c[2], (1.0 - smoothstep(0.0, 0.55, d)).powi(2) * 0.55);
    p = mix(p, mix(c[2], [255.0; 3], 0.35), 1.0 - smoothstep(0.0655, 0.0680, d));
    for k in 0..5 {
        let t = k as f32 / 4.0;
        // Vordere Dünen sind größer, tiefer im Bild und kräftiger
        let freq = 1.55 - 0.95 * t;
        let phase = k as f32 * 0.37 + 0.12;
        let wave = |u: f32| u * freq + phase + 0.10 * (u * 1.7 + k as f32).sin();
        // Kamm: spitz an der Kuppe (0,5), rund im Tal (0 und 1)
        let f = wave(u) - wave(u).floor();
        let peak = 1.0 - (2.0 * f - 1.0).abs();
        let high = 0.55 + 0.45 * hash(wave(u).floor() as i32 + 64, k * 7 + 3);
        let top = 0.555 + 0.40 * t - (0.045 + 0.13 * t) * high * peak * peak * (1.6 - 0.6 * peak);
        let depth = v - top;
        if depth < -0.002 {
            continue;
        }
        // Die Kammlinie schlängelt sich von der Kuppe nach unten; rechts davon liegt die Sonnenseite
        let bend = depth.max(0.0) * freq * (1.1 + 0.5 * t) + 0.035 * (depth * 22.0 / (0.5 + t)).sin() * smoothstep(0.0, 0.10, depth);
        let g = wave(u) + bend - (wave(u) + bend).floor();
        let sharp = 0.004 + depth.max(0.0) * 0.16;
        let lit =
            smoothstep(0.5 - sharp, 0.5 + sharp, g) * (1.0 - smoothstep(0.72, 1.0, g) * 0.75) + (1.0 - smoothstep(0.0, 0.3, g)) * 0.25;
        let ripple = (depth * (190.0 - 90.0 * t) + (u * 7.0 + phase * 9.0).sin() * 2.4 + (u * 17.0).sin() * 0.7).sin();
        let shade = (0.10 + lit * (0.90 - depth * 0.8).max(0.25) + ripple * 0.030 * t * lit).clamp(0.0, 1.0);
        let mut sand = mix(c[4], c[3], shade);
        sand = mix(sand, c[2], lit * (1.0 - smoothstep(0.0, 0.10 + 0.10 * t, depth)) * 0.42);
        sand = mix(sand, c[1], (1.0 - t) * 0.60); // Dunst in der Ferne
        p = mix(p, sand, smoothstep(-0.0012, 0.0012, depth));
    }
    p
}

const RIDGES: usize = 7;

/// Oberkanten der Bergketten an einer Stelle (hängen nur von u ab: je Spalte einmal rechnen)
fn ridge_tops(u: f32) -> [f32; RIDGES] {
    std::array::from_fn(|k| {
        let t = k as f32 / (RIDGES - 1) as f32;
        let s = k as f32 * 13.7 + 2.0;
        let peak = 1.0 - (2.0 * fbm(u * (1.1 + 0.5 * t) + s, s, 5) - 1.0).abs() * 1.6;
        0.49 + 0.50 * t - (0.21 - 0.05 * t) * peak
    })
}

/// Farben: Himmel oben, Himmel am Horizont, Sonne, Dunst, vorderster Grat
fn ridges(c: &[Rgb], u: f32, v: f32, tops: &[f32; RIDGES]) -> Rgb {
    let mut p = mix(c[0], c[1], smoothstep(0.0, 0.62, v));
    let d = ((u - 0.10).powi(2) + (v - 0.27).powi(2)).sqrt();
    p = mix(p, c[2], (1.0 - smoothstep(0.0, 0.6, d)).powi(2) * 0.6);
    p = mix(p, c[2], 1.0 - smoothstep(0.0475, 0.0495, d));
    // Alles hinter dem vordersten Grat, der hier deckt, ist unsichtbar
    let front = (0..RIDGES).rev().find(|&k| v - tops[k] > 0.0012).unwrap_or(0);
    for (k, top) in tops.iter().enumerate().skip(front) {
        let depth = v - top;
        if depth < -0.0012 {
            continue;
        }
        let t = k as f32 / (RIDGES - 1) as f32;
        let s = k as f32 * 13.7 + 2.0;
        let rock = mix(mix(c[3], c[1], 0.25 * (1.0 - t)), c[4], t.powf(0.85));
        // Nebel sammelt sich am Fuß jedes Grats
        let mist = smoothstep(0.0, 0.24, depth) * (1.0 - t).powf(0.6) * (0.55 + 0.35 * fbm(u * 1.1 + s, v * 5.0, 3));
        p = mix(p, mix(rock, mix(c[3], c[1], 0.45), mist), smoothstep(-0.0012, 0.0012, depth));
    }
    p
}

/// Farben: Wasser oben, Mitte, Tiefe, Licht
fn deep(c: &[Rgb], u: f32, v: f32) -> Rgb {
    let mut p = mix(c[0], c[1], smoothstep(-0.12, 0.42, v));
    p = mix(p, c[2], smoothstep(0.25, 1.05, v + 0.10 * u * u));
    // Lichtstrahlen aus einem Punkt über der Oberfläche
    let (sx, sy) = (u + 0.25, v + 0.55);
    let ang = sx.atan2(sy);
    let rays = fbm(ang * 9.0 + 40.0, 1.0, 3) * 0.6 + fbm(ang * 26.0 + 90.0, 4.0, 2) * 0.4;
    let reach = (-((v + 0.05) * 2.3)).exp() * (1.0 - smoothstep(0.25, 1.15, ang.abs()));
    p = add(p, c[3], smoothstep(0.42, 0.85, rays) * reach * 0.62);
    // Schwebeteilchen, nach unten seltener
    let motes = stars(u * 0.55 + 7.0, v * 0.55 + 3.0) * (0.30 - 0.22 * v);
    add(p, c[3], motes.max(0.0))
}

pub fn generate(width: i32, height: i32) -> Wallpaper {
    let t = tokens();
    let bg = t.color("background");
    let (w, h) = (width.max(1), height.max(1));
    // Größe der Leuchtflecken relativ zu einem Bezugsrahmen zwischen 16:9 und der echten Breite
    // (geometrisches Mittel): Auf 21:9 und 32:9 blähen sie nicht mit der langen Diagonale auf
    // und färben alles ein, lassen aber auch keine leeren dunklen Lücken (hochkant entsprechend).
    let ref16 = h as f32 * 16.0 / 9.0;
    let ref_w = if (w as f32) > ref16 { (w as f32 * ref16).sqrt() } else { w as f32 };
    let diag = ref_w * (1.0f32 + (9.0f32 / 16.0).powi(2)).sqrt();
    paint(w, h, |x, y| {
        let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
        let mut c = rgb(bg);
        // Grundverlauf: oben minimal heller (Licht von oben)
        let lift = (1.0 - fy) * 6.0;
        c.iter_mut().for_each(|v| *v += lift);
        for (g, col) in &t.wallpaper {
            let d = ((x as f32 - g.x * w as f32).powi(2) + (y as f32 - g.y * h as f32).powi(2)).sqrt() / (g.radius * diag);
            let a = g.alpha * (1.0 - smoothstep(0.0, 1.0, d)).powf(1.6);
            // Normale Deckung wie ein weichgezeichneter Leuchtfleck (CSS-Orb mit blur + opacity)
            c = mix(c, rgb(*col), a);
        }
        // Vignette: Ränder dunkler → Mitte wirkt räumlich nach vorn. Ebenfalls im Bezugsrahmen
        // gemessen: auf Breitbild bleibt sie ein flaches Oval über die ganze Breite, ohne die
        // Ränder links und rechts absaufen zu lassen.
        let vx = (fx - 0.5) * (w as f32 / ref_w).sqrt().recip();
        let vy = fy - 0.45;
        let v = 1.0 - 0.30 * smoothstep(0.25, 0.85, (vx * vx + vy * vy).sqrt() * 1.4);
        c.map(|x| x * v)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wallpaper_has_glow_and_vignette() {
        let wp = generate(400, 250);
        let lum = |x: i32, y: i32| {
            let i = ((y * 400 + x) * 4) as usize;
            wp.pixels[i] as u32 + wp.pixels[i + 1] as u32 + wp.pixels[i + 2] as u32
        };
        // Lichtfeld oben links heller als die dunkle Mitte unten links
        assert!(lum(64, 50) > lum(40, 200) + 30, "{} vs {}", lum(64, 50), lum(40, 200));
        assert!(wp.pixels.chunks(4).all(|p| p[3] == 255));
    }

    #[test]
    fn setting_survives_round_trip_and_rejects_paths() {
        let src = "default=builtin:seide fill 50\noutput.DP-1=own:strand-1a2b fit 20\noutput.DP-2=own:../../etc fill\n";
        let s = Setting::parse(src);
        assert_eq!(s.for_output("DP-9").source, Source::Builtin("seide".into()));
        assert_eq!(s.for_output("DP-1"), &Choice { source: Source::Own("strand-1a2b".into()), fit: Fit::Whole, pos: 20 });
        assert!(!s.outputs.contains_key("DP-2"), "Kennung darf den Ordner nicht verlassen");
        assert_eq!(Setting::parse(&s.to_file()), s);
        assert_eq!(Setting::parse("kaputt\ndefault=foo"), Setting::default());
    }

    #[test]
    fn every_builtin_fills_the_screen_and_differs() {
        let mut seen = Vec::new();
        for (id, _) in builtins() {
            let c = Choice { source: Source::Builtin(id.into()), ..Choice::default() };
            let wp = render(&c, 344, 144, false).unwrap();
            assert_eq!(wp.pixels.len(), 344 * 144 * 4);
            assert!(wp.pixels.chunks(4).all(|p| p[3] == 255), "{id}");
            assert!(!seen.contains(&wp.pixels), "{id} gleicht einem anderen");
            seen.push(wp.pixels);
        }
        assert_eq!(seen.len(), 6);
        let c = Choice { source: Source::Builtin("gibtsnicht".into()), ..Choice::default() };
        assert!(render(&c, 10, 10, false).is_err());
    }

    /// Ein Kreis im Bild muss auf 21:9 ein Kreis bleiben, bei Füllen wie bei Einpassen.
    #[test]
    fn pictures_are_never_stretched() {
        let (iw, ih) = (300, 200);
        let mut pixels = vec![0u8; iw * ih * 4];
        for (i, p) in pixels.chunks_exact_mut(4).enumerate() {
            let (x, y) = ((i % iw) as f32 - 149.5, (i / iw) as f32 - 99.5);
            let v = if (x * x + y * y).sqrt() < 40.0 { 255 } else { 0 };
            p.copy_from_slice(&[v, v, v, 255]);
        }
        let pic = Picture { width: iw as i32, height: ih as i32, pixels };
        for (fit, r) in [(Fit::Fill, 40.0 * 344.0 / 300.0), (Fit::Whole, 40.0 * 144.0 / 200.0)] {
            let out = place(&pic, &Choice { fit, ..Choice::default() }, 344, 144);
            let on = |x: usize, y: usize| out[(y * 344 + x) * 4] > 127;
            let wide = (0..344).filter(|&x| on(x, 72)).count() as f32;
            let tall = (0..144).filter(|&y| on(172, y)).count() as f32;
            assert!((wide - 2.0 * r).abs() < 3.0 && (tall - 2.0 * r).abs() < 3.0, "{fit:?}: {wide}×{tall}, erwartet {}", 2.0 * r);
        }
        // Ausschnitt: oben weiß, unten schwarz
        let half = Picture { width: 10, height: 20, pixels: (0..200).flat_map(|i| [if i < 100 { 255 } else { 0 }; 4]).collect() };
        let top = place(&half, &Choice { pos: 0, ..Choice::default() }, 40, 20);
        let bottom = place(&half, &Choice { pos: 100, ..Choice::default() }, 40, 20);
        assert!(top[0] > 200 && bottom[0] < 50);
    }

    #[test]
    fn ultrawide_keeps_glow_size_of_same_height() {
        // Gleiche Höhe, 16:9 gegen 32:9: Der Fleck oben links (glow-1) wächst nur mäßig mit,
        // bei gleichem Abstand zu seinem Zentrum also fast gleich hell.
        let lum = |wp: &Wallpaper, x: i32, y: i32| {
            let i = ((y * wp.width + x) * 4) as usize;
            wp.pixels[i + 2] as i32
        };
        let normal = generate(320, 90);
        let wide = generate(640, 90);
        // glow-1 sitzt bei x = 0.20 · Breite, y = 0.12 · Höhe; 40 px rechts davon vergleichen
        let a = lum(&normal, 64 + 40, 11);
        let b = lum(&wide, 128 + 40, 11);
        assert!((a - b).abs() < 30, "16:9 {a} gegen 32:9 {b}");
    }
}
