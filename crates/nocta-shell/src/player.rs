//! Medienwiedergabe für Insel und Medien-Widget: Titel, Cover, Stelle im Lied, Steuerung und
//! Lautstärke des Players. Ein eigener Faden spricht mit D-Bus (MPRIS) und PipeWire, damit ein
//! hängender Player die Oberfläche nie anhält.

use crate::mpris::{self, PATH, PLAYER};
use std::collections::HashMap;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;
use zbus::zvariant::{ObjectPath, OwnedValue};

/// Cover oder Vorschaubild, auf höchstens [`COVER_PX`] verkleinert, mit zwei Farben daraus
pub struct Cover {
    pub url: String,
    pub image: Pixmap,
    /// Leuchtfarbe (kräftigster Farbton) und zweite, davon verschiedene Farbe
    pub colors: [[u8; 3]; 2],
}

pub const COVER_PX: u32 = 320;

/// Lautstärke des Players
#[derive(Clone, Debug, PartialEq)]
pub struct Volume {
    pub level: f32,
    pub muted: bool,
    /// Größter einstellbarer Wert (über MPRIS 1,0; über PipeWire 1,5)
    pub max: f32,
    target: Target,
}

#[derive(Clone, Debug, PartialEq)]
enum Target {
    /// PipeWire-Ströme der App
    Streams(Vec<u32>),
    /// Eigene Lautstärke des Players (Property `Volume`)
    Mpris,
}

/// Wiederholen wie in Spotify (MPRIS `LoopStatus`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repeat {
    Off,
    /// Album oder Playlist von vorn
    All,
    /// Nur dieser Titel
    One,
}

impl Repeat {
    /// Reihenfolge der Taste: aus, alles, nur dieser Titel
    pub fn next(self) -> Repeat {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        }
    }
    fn mpris(self) -> &'static str {
        match self {
            Repeat::Off => "None",
            Repeat::All => "Playlist",
            Repeat::One => "Track",
        }
    }
    fn from_mpris(s: &str) -> Option<Repeat> {
        [Repeat::Off, Repeat::All, Repeat::One].into_iter().find(|r| r.mpris() == s)
    }
}

#[derive(Clone)]
pub struct Track {
    /// Busname des Players
    pub bus: String,
    /// Anzeigename („Spotify“, „Firefox“)
    pub app: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// Länge in ms, 0 = unbekannt (Livestream)
    pub length: i64,
    position: i64,
    read_at: Instant,
    rate: f64,
    pub can_seek: bool,
    pub can_next: bool,
    pub can_prev: bool,
    /// Zufallswiedergabe; `None`: Der Player kennt sie nicht (etwa Browser)
    pub shuffle: Option<bool>,
    pub repeat: Option<Repeat>,
    track_id: Option<String>,
    art: String,
    pub cover: Option<Arc<Cover>>,
    pub volume: Option<Volume>,
}

impl Track {
    /// Stelle im Lied in ms, zwischen zwei Abfragen weitergerechnet
    pub fn position(&self) -> i64 {
        let run = if self.playing { (self.read_at.elapsed().as_millis() as f64 * self.rate) as i64 } else { 0 };
        let p = (self.position + run).max(0);
        if self.length > 0 {
            p.min(self.length)
        } else {
            p
        }
    }
    /// Kennung des Lieds (wechselt sie, blättert das Cover um)
    pub fn key(&self) -> String {
        format!("{}\u{1f}{}\u{1f}{}", self.bus, self.title, self.artist)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    PlayPause,
    Next,
    Previous,
    /// Stelle in ms
    SeekTo(i64),
    /// Vor (+) oder zurück (−) in ms
    SeekBy(i64),
    Volume(f32),
    Mute,
    Shuffle(bool),
    Repeat(Repeat),
}

/// Zugriff auf den Faden
#[derive(Clone)]
pub struct Handle {
    state: Arc<Mutex<Option<Track>>>,
    tx: Sender<Cmd>,
}

impl Handle {
    pub fn get(&self) -> Option<Track> {
        self.state.lock().unwrap().clone()
    }

    /// Befehl abschicken; die Anzeige springt sofort um, der Faden bestätigt danach
    pub fn send(&self, cmd: Cmd) {
        if let Some(t) = self.state.lock().unwrap().as_mut() {
            let pos = t.position();
            match &cmd {
                Cmd::PlayPause => {
                    (t.position, t.read_at) = (pos, Instant::now());
                    t.playing = !t.playing;
                }
                Cmd::SeekTo(ms) => (t.position, t.read_at) = (*ms, Instant::now()),
                Cmd::SeekBy(ms) => (t.position, t.read_at) = ((pos + ms).max(0), Instant::now()),
                Cmd::Volume(l) => {
                    if let Some(v) = &mut t.volume {
                        v.level = l.clamp(0.0, v.max);
                    }
                }
                Cmd::Mute => {
                    if let Some(v) = &mut t.volume {
                        v.muted = !v.muted;
                    }
                }
                Cmd::Shuffle(on) => t.shuffle = t.shuffle.map(|_| *on),
                Cmd::Repeat(r) => t.repeat = t.repeat.map(|_| *r),
                Cmd::Next | Cmd::Previous => {}
            }
        }
        let _ = self.tx.send(cmd);
    }

    /// Fester Zustand ohne Faden (Tests)
    pub fn fixed(t: Option<Track>) -> Handle {
        Handle { state: Arc::new(Mutex::new(t)), tx: channel().0 }
    }
}

/// Faden starten. `wake` wird nach jeder sichtbaren Änderung aufgerufen.
pub fn spawn(wake: impl Fn() + Send + 'static) -> Handle {
    let state = Arc::new(Mutex::new(None));
    let (tx, rx) = channel::<Cmd>();
    let shared = state.clone();
    std::thread::spawn(move || {
        let mut bus = None;
        let mut covers = Covers::default();
        let mut last: Option<String> = None;
        let mut volume: Option<(String, Option<Volume>, Instant)> = None;
        let mut wish: Option<Wish> = None;
        loop {
            if bus.is_none() {
                bus = mpris::connect();
            }
            let track = bus.as_ref().and_then(|c| read(c, last.as_deref())).map(|mut t| {
                t.cover = covers.get(&t.art);
                // Ströme nur alle paar Sekunden neu suchen (pw-dump ist teuer)
                let stale = volume.as_ref().is_none_or(|(b, _, at)| *b != t.bus || at.elapsed() > Duration::from_secs(3));
                if stale {
                    let v = read_volume(bus.as_ref().unwrap(), &t);
                    volume = Some((t.bus.clone(), v, Instant::now()));
                }
                t.volume = volume.as_ref().and_then(|(_, v, _)| v.clone());
                if wish.as_ref().is_some_and(|w| !w.hold(&mut t)) {
                    wish = None;
                }
                t
            });
            last = track.as_ref().map(|t| t.bus.clone());
            let changed = {
                let mut s = shared.lock().unwrap();
                let sig = |t: &Option<Track>| {
                    t.as_ref().map(|t| (t.key(), t.playing, t.length, t.cover.is_some(), t.volume.clone(), t.shuffle, t.repeat))
                };
                let changed = sig(&s) != sig(&track);
                *s = track;
                changed
            };
            if changed {
                wake();
            }
            let idle = if last.is_some() { 1000 } else { 2000 };
            match rx.recv_timeout(Duration::from_millis(idle)) {
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
                Ok(first) => {
                    // Beim Ziehen eines Reglers zählt nur der letzte Wert
                    let mut cmds = vec![first];
                    while let Ok(c) = rx.try_recv() {
                        if cmds.last().is_some_and(|l| std::mem::discriminant(l) == std::mem::discriminant(&c))
                            && matches!(c, Cmd::Volume(_) | Cmd::SeekTo(_))
                        {
                            cmds.pop();
                        }
                        cmds.push(c);
                    }
                    let t = shared.lock().unwrap().clone();
                    if let (Some(c), Some(t)) = (bus.as_ref(), t) {
                        for cmd in &cmds {
                            run(c, &t, cmd);
                        }
                        if cmds.iter().any(|c| matches!(c, Cmd::Shuffle(_) | Cmd::Repeat(_))) {
                            wish = Some(Wish { bus: t.bus.clone(), shuffle: t.shuffle, repeat: t.repeat, until: Instant::now() + WISH });
                        }
                        if let Some((_, v, at)) = volume.as_mut() {
                            *v = t.volume.clone();
                            *at = Instant::now();
                        }
                    }
                    // Player melden den neuen Zustand oft erst einen Augenblick später
                    std::thread::sleep(Duration::from_millis(60));
                }
            }
        }
    });
    Handle { state, tx }
}

/// So lange darf ein Player brauchen, bis er Zufall oder Wiederholen übernommen meldet
const WISH: Duration = Duration::from_millis(1500);

/// Gerade gewünschter Modus: Bis der Player ihn meldet, bleibt die Anzeige dabei, statt zurückzuspringen.
/// Lehnt er ab, zeigt sie danach wieder, was wirklich gilt.
struct Wish {
    bus: String,
    shuffle: Option<bool>,
    repeat: Option<Repeat>,
    until: Instant,
}

impl Wish {
    /// Wunsch auf `t` anwenden; `false`, wenn er erfüllt oder abgelaufen ist
    fn hold(&self, t: &mut Track) -> bool {
        if t.bus != self.bus || Instant::now() > self.until || (t.shuffle, t.repeat) == (self.shuffle, self.repeat) {
            return false;
        }
        (t.shuffle, t.repeat) = (self.shuffle, self.repeat);
        true
    }
}

fn text(m: &HashMap<String, OwnedValue>, k: &str) -> Option<String> {
    m.get(k).and_then(|v| v.try_clone().ok()).and_then(|v| String::try_from(v).ok())
}
fn flag(m: &HashMap<String, OwnedValue>, k: &str) -> bool {
    m.get(k).and_then(|v| bool::try_from(v).ok()).unwrap_or(false)
}
/// Ganzzahl egal welchen Typs (Player liefern Längen als i64, u64 oder sogar als f64)
fn int(m: &HashMap<String, OwnedValue>, k: &str) -> i64 {
    let Some(v) = m.get(k) else { return 0 };
    i64::try_from(v)
        .or_else(|_| u64::try_from(v).map(|x| x.min(i64::MAX as u64) as i64))
        .or_else(|_| f64::try_from(v).map(|x| x as i64))
        .or_else(|_| i32::try_from(v).map(|x| x as i64))
        .unwrap_or(0)
}

fn get_all(c: &zbus::blocking::Connection, bus: &str, iface: &str) -> Option<HashMap<String, OwnedValue>> {
    let m = c.call_method(Some(bus), PATH, Some("org.freedesktop.DBus.Properties"), "GetAll", &(iface,)).ok()?;
    m.body().deserialize().ok()
}

/// Player auswählen: der spielende (der bisherige zuerst), sonst der bisherige pausierte
fn read(c: &zbus::blocking::Connection, last: Option<&str>) -> Option<Track> {
    let mut names = mpris::players(c);
    names.sort_by_key(|n| Some(n.as_str()) != last);
    let mut paused = None;
    for bus in names {
        let Some(p) = get_all(c, &bus, PLAYER) else { continue };
        let status = text(&p, "PlaybackStatus").unwrap_or_default();
        if status != "Playing" && status != "Paused" {
            continue;
        }
        let playing = status == "Playing";
        if !playing && paused.is_some() {
            continue;
        }
        let meta: HashMap<String, OwnedValue> =
            p.get("Metadata").and_then(|v| v.try_clone().ok()).and_then(|v| v.try_into().ok()).unwrap_or_default();
        let (title, artist) = mpris::from_metadata(&meta);
        let root = get_all(c, &bus, "org.mpris.MediaPlayer2").unwrap_or_default();
        let app = text(&root, "Identity").filter(|s| !s.is_empty()).unwrap_or_else(|| mpris::short_name(&bus));
        let track_id = meta
            .get("mpris:trackid")
            .and_then(|v| v.try_clone().ok())
            .and_then(|v| ObjectPath::try_from(v).map(|p| p.to_string()).ok())
            .or_else(|| text(&meta, "mpris:trackid"));
        let art = text(&meta, "mpris:artUrl")
            .filter(|s| !s.is_empty())
            .or_else(|| text(&meta, "xesam:url").and_then(|u| youtube_thumb(&u)))
            .unwrap_or_default();
        let t = Track {
            title: if title.is_empty() { app.clone() } else { title },
            artist,
            app,
            playing,
            length: int(&meta, "mpris:length") / 1000,
            position: int(&p, "Position") / 1000,
            read_at: Instant::now(),
            rate: p.get("Rate").and_then(|v| f64::try_from(v).ok()).filter(|r| *r > 0.0).unwrap_or(1.0),
            can_seek: flag(&p, "CanSeek"),
            can_next: flag(&p, "CanGoNext"),
            can_prev: flag(&p, "CanGoPrevious"),
            shuffle: p.get("Shuffle").and_then(|v| bool::try_from(v).ok()),
            repeat: text(&p, "LoopStatus").and_then(|s| Repeat::from_mpris(&s)),
            track_id,
            art,
            cover: None,
            volume: None,
            bus,
        };
        if playing {
            return Some(t);
        }
        paused = Some(t);
    }
    paused
}

fn run(c: &zbus::blocking::Connection, t: &Track, cmd: &Cmd) {
    let call = |m: &str| {
        let _ = c.call_method(Some(t.bus.as_str()), PATH, Some(PLAYER), m, &());
    };
    match cmd {
        Cmd::PlayPause => call("PlayPause"),
        Cmd::Next => call("Next"),
        Cmd::Previous => call("Previous"),
        Cmd::SeekBy(ms) => {
            let _ = c.call_method(Some(t.bus.as_str()), PATH, Some(PLAYER), "Seek", &(ms * 1000,));
        }
        Cmd::SeekTo(ms) => {
            if let Some(id) = t.track_id.as_deref().and_then(|p| ObjectPath::try_from(p).ok()) {
                let _ = c.call_method(Some(t.bus.as_str()), PATH, Some(PLAYER), "SetPosition", &(id, ms * 1000));
            }
        }
        Cmd::Shuffle(on) => set_property(c, &t.bus, "Shuffle", (*on).into()),
        Cmd::Repeat(r) => set_property(c, &t.bus, "LoopStatus", r.mpris().into()),
        Cmd::Volume(l) => match t.volume.as_ref().map(|v| (&v.target, v.max)) {
            Some((Target::Streams(ids), max)) => {
                for id in ids {
                    crate::audio::set_volume(&id.to_string(), l.clamp(0.0, max));
                }
            }
            Some((Target::Mpris, max)) => set_property(c, &t.bus, "Volume", (l.clamp(0.0, max) as f64).into()),
            None => {}
        },
        Cmd::Mute => match t.volume.as_ref() {
            Some(Volume { target: Target::Streams(ids), muted, .. }) => {
                for id in ids {
                    crate::audio::set_mute(&id.to_string(), Some(*muted)); // Anzeige ist schon umgesprungen
                }
            }
            Some(v) => set_property(c, &t.bus, "Volume", (if v.muted { 0.0 } else { v.level.max(0.3) as f64 }).into()),
            None => {}
        },
    }
}

/// Eigenschaft des Players setzen
fn set_property(c: &zbus::blocking::Connection, bus: &str, name: &str, value: zbus::zvariant::Value<'_>) {
    let _ = c.call_method(Some(bus), PATH, Some("org.freedesktop.DBus.Properties"), "Set", &(PLAYER, name, value));
}

/// Gehört der Strom `label`/`icon` zum Player `app`/`bus`?
fn same_app(app: &str, bus: &str, label: &str, icon: &str) -> bool {
    let n = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let players = [n(app), n(&mpris::short_name(bus))];
    [n(label), n(icon)].iter().filter(|s| s.len() >= 3).any(|s| players.iter().any(|p| p.len() >= 3 && (s.contains(p) || p.contains(s))))
}

/// Lautstärke: am liebsten der Ton der App in PipeWire (bis 150 %), sonst der Regler des Players
fn read_volume(c: &zbus::blocking::Connection, t: &Track) -> Option<Volume> {
    let ids: Vec<u32> =
        crate::audio::graph().streams.iter().filter(|s| same_app(&t.app, &t.bus, &s.label, &s.icon)).map(|s| s.id).collect();
    if let Some(v) = ids.first().and_then(|id| crate::audio::volume(&id.to_string())) {
        return Some(Volume { level: v.level, muted: v.muted, max: crate::audio::MAX_VOLUME, target: Target::Streams(ids) });
    }
    let p = get_all(c, &t.bus, PLAYER)?;
    let level = p.get("Volume").and_then(|v| f64::try_from(v).ok())?;
    Some(Volume { level: level.clamp(0.0, 1.0) as f32, muted: level <= 0.0, max: 1.0, target: Target::Mpris })
}

/// Vorschaubild zu einer YouTube-Adresse, falls der Player keines liefert
fn youtube_thumb(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/')?;
    let id = match host.trim_start_matches("www.").trim_start_matches("m.").trim_start_matches("music.") {
        "youtu.be" => path.split(['?', '&', '/']).next()?,
        "youtube.com" => path.split_once("v=")?.1.split(['&', '#']).next()?,
        _ => return None,
    };
    let ok = id.len() == 11 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ok.then(|| format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"))
}

// ---- Cover --------------------------------------------------------------------------------------

/// Die letzten Cover; ein nicht ladbares wird nach einer Minute noch einmal versucht
#[derive(Default)]
struct Covers {
    seen: Vec<(String, Option<Arc<Cover>>, Instant)>,
}

impl Covers {
    fn get(&mut self, url: &str) -> Option<Arc<Cover>> {
        if url.is_empty() {
            return None;
        }
        if let Some((_, c, at)) = self.seen.iter().find(|(u, _, _)| u == url) {
            if c.is_some() || at.elapsed() < Duration::from_secs(60) {
                return c.clone();
            }
        }
        self.seen.retain(|(u, _, _)| u != url);
        let c = fetch(url).and_then(|d| decode(&d)).map(|image| {
            let colors = palette(&image);
            Arc::new(Cover { url: url.to_string(), image, colors })
        });
        self.seen.push((url.to_string(), c.clone(), Instant::now()));
        if self.seen.len() > 8 {
            self.seen.remove(0);
        }
        c
    }
}

const MAX_BYTES: u64 = 8 * 1024 * 1024;

fn fetch(url: &str) -> Option<Vec<u8>> {
    if let Some(p) = url.strip_prefix("file://") {
        let p = percent_decode(p);
        let meta = std::fs::metadata(&p).ok()?;
        return (meta.is_file() && meta.len() <= MAX_BYTES).then(|| std::fs::read(&p).ok())?;
    }
    if !url.starts_with("https://") {
        return None;
    }
    let out = std::process::Command::new("curl")
        .args(["-sfL", "--proto", "=https", "--proto-redir", "=https", "--max-time", "8", "--max-filesize", &MAX_BYTES.to_string(), "--"])
        .arg(url)
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

pub(crate) fn percent_decode(s: &str) -> std::path::PathBuf {
    use std::os::unix::ffi::OsStringExt;
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| b.get(i + 1..i + 3)).flatten().and_then(|h| std::str::from_utf8(h).ok());
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(v) => {
                out.push(v);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    std::ffi::OsString::from_vec(out).into()
}

/// PNG, JPEG oder WebP lesen und auf [`COVER_PX`] verkleinern
pub fn decode(data: &[u8]) -> Option<Pixmap> {
    let full = crate::wallpaper::decode(data, 8192).ok()?;
    Some(shrink(full))
}

/// Verkleinern durch Mitteln (kein Flimmern wie beim Auslassen von Pixeln)
fn shrink(src: Pixmap) -> Pixmap {
    let (w, h) = (src.width(), src.height());
    let k = COVER_PX as f32 / w.max(h) as f32;
    if k >= 1.0 {
        return src;
    }
    let (nw, nh) = (((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1));
    let Some(mut out) = Pixmap::new(nw, nh) else { return src };
    let d = src.data();
    for (i, o) in out.data_mut().chunks_exact_mut(4).enumerate() {
        let (x, y) = (i as u32 % nw, i as u32 / nw);
        let (x0, x1) = (x * w / nw, ((x + 1) * w / nw).max(x * w / nw + 1));
        let (y0, y1) = (y * h / nh, ((y + 1) * h / nh).max(y * h / nh + 1));
        let mut sum = [0u32; 4];
        for sy in y0..y1 {
            for sx in x0..x1 {
                let p = ((sy * w + sx) * 4) as usize;
                for c in 0..4 {
                    sum[c] += d[p + c] as u32;
                }
            }
        }
        let n = (x1 - x0) * (y1 - y0);
        for c in 0..4 {
            o[c] = (sum[c] / n) as u8;
        }
    }
    out
}

/// Zwei Leuchtfarben: die Farbtöne mit dem meisten kräftigen Anteil. Graue Cover leuchten im Akzent.
pub fn palette(img: &Pixmap) -> [[u8; 3]; 2] {
    let mut bins = [[0f32; 4]; 24];
    for p in img.data().chunks_exact(4).step_by(7) {
        let (r, g, b) = (p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0);
        let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
        let d = hi - lo;
        if d < 0.12 || hi < 0.15 {
            continue;
        }
        let h = if hi == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if hi == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        let w = d * d * hi;
        let bin = &mut bins[(h * 4.0) as usize % 24];
        bin[0] += r * w;
        bin[1] += g * w;
        bin[2] += b * w;
        bin[3] += w;
    }
    let accent = nocta_design::tokens().color("accent");
    let fallback = [accent.r, accent.g, accent.b];
    // Hell genug, um auf dem dunklen Körper zu leuchten
    let vivid = |b: &[f32; 4]| {
        let c = [b[0] / b[3], b[1] / b[3], b[2] / b[3]];
        let hi = c[0].max(c[1]).max(c[2]).max(0.01);
        let lum = 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
        let mix = (0.55 - lum / hi).clamp(0.0, 0.45);
        c.map(|v| ((v / hi * (1.0 - mix) + mix) * 255.0).round() as u8)
    };
    let mut order: Vec<usize> = (0..24).filter(|i| bins[*i][3] > 0.0).collect();
    order.sort_by(|a, b| bins[*b][3].total_cmp(&bins[*a][3]));
    let Some(&first) = order.first() else { return [fallback; 2] };
    let far = order.iter().find(|i| {
        let d = (**i as i32 - first as i32).rem_euclid(24);
        d.min(24 - d) >= 3 && bins[**i][3] > bins[first][3] * 0.06
    });
    [vivid(&bins[first]), vivid(&bins[*far.unwrap_or(&first)])]
}

/// Beispiel-Lied für Tests und Vorschaubilder
pub fn sample(title: &str, artist: &str, playing: bool, cover: Option<Pixmap>) -> Track {
    let cover = cover.map(|image| Arc::new(Cover { url: title.into(), colors: palette(&image), image }));
    Track {
        bus: "org.mpris.MediaPlayer2.test".into(),
        app: "Test".into(),
        title: title.into(),
        artist: artist.into(),
        playing,
        length: 214_000,
        position: 83_000,
        read_at: Instant::now(),
        rate: 1.0,
        can_seek: true,
        can_next: true,
        can_prev: true,
        shuffle: Some(false),
        repeat: Some(Repeat::Off),
        track_id: None,
        art: String::new(),
        cover,
        volume: Some(Volume { level: 0.64, muted: false, max: 1.5, target: Target::Mpris }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeat_cycles_and_a_wish_holds_until_the_player_agrees() {
        assert_eq!(Repeat::Off.next().next().next(), Repeat::Off);
        for r in [Repeat::Off, Repeat::All, Repeat::One] {
            assert_eq!(Repeat::from_mpris(r.mpris()), Some(r));
        }
        assert_eq!(Repeat::from_mpris("Unsinn"), None);
        let mut t = sample("a", "b", true, None);
        let mut w = Wish { bus: t.bus.clone(), shuffle: Some(true), repeat: Some(Repeat::Off), until: Instant::now() + WISH };
        assert!(w.hold(&mut t));
        assert_eq!(t.shuffle, Some(true));
        assert!(!w.hold(&mut t), "gemeldet, also erledigt");
        t.shuffle = Some(false);
        w.until = Instant::now() - WISH;
        assert!(!w.hold(&mut t));
        assert_eq!(t.shuffle, Some(false), "abgelehnt: Es gilt, was der Player sagt");
    }

    fn solid(c: [u8; 4], w: u32, h: u32) -> Pixmap {
        let mut p = Pixmap::new(w, h).unwrap();
        p.fill(tiny_skia::Color::from_rgba8(c[0], c[1], c[2], c[3]));
        p
    }

    #[test]
    fn palette_finds_colors_and_falls_back_on_grey() {
        let red = palette(&solid([160, 20, 20, 255], 40, 40));
        assert!(red[0][0] > 200 && red[0][0] > red[0][1] + 60, "{red:?}");
        let grey = palette(&solid([90, 90, 90, 255], 40, 40));
        let a = nocta_design::tokens().color("accent");
        assert_eq!(grey[0], [a.r, a.g, a.b]);
        let mut two = solid([200, 30, 30, 255], 40, 40);
        two.fill_rect(
            tiny_skia::Rect::from_xywh(0.0, 0.0, 40.0, 15.0).unwrap(),
            &tiny_skia::Paint {
                shader: tiny_skia::Shader::SolidColor(tiny_skia::Color::from_rgba8(30, 60, 220, 255)),
                ..Default::default()
            },
            tiny_skia::Transform::identity(),
            None,
        );
        let c = palette(&two);
        assert!(c[0][0] > c[0][2] && c[1][2] > c[1][0], "rot, dann blau: {c:?}");
    }

    #[test]
    fn decodes_png_and_shrinks_but_rejects_rubbish() {
        let png = solid([10, 200, 90, 255], 1280, 720).encode_png().unwrap();
        let p = decode(&png).unwrap();
        assert_eq!((p.width(), p.height()), (COVER_PX, 180), "16:9 bleibt 16:9");
        assert_eq!(&p.data()[..4], &[10, 200, 90, 255]);
        assert!(decode(b"\xFF\xD8kaputt").is_none());
        assert!(decode(b"<html>").is_none());
        assert!(decode(b"").is_none());
    }

    #[test]
    fn only_https_and_files_are_fetched() {
        assert!(fetch("http://example.org/a.jpg").is_none());
        assert!(fetch("file:///etc").is_none(), "Ordner");
        assert_eq!(percent_decode("/tmp/a%20b%C3%A4.png"), std::path::PathBuf::from("/tmp/a bä.png"));
        assert_eq!(percent_decode("/tmp/100%"), std::path::PathBuf::from("/tmp/100%"));
    }

    #[test]
    fn youtube_addresses() {
        let want = Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg".to_string());
        for u in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=3",
            "https://youtu.be/dQw4w9WgXcQ?si=x",
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ",
        ] {
            assert_eq!(youtube_thumb(u), want, "{u}");
        }
        assert_eq!(youtube_thumb("https://example.org/watch?v=dQw4w9WgXcQ"), None);
        assert_eq!(youtube_thumb("https://youtu.be/../../etc"), None);
    }

    #[test]
    fn stream_belongs_to_player() {
        let p = "org.mpris.MediaPlayer2.";
        assert!(same_app("Mozilla Firefox", &format!("{p}firefox.instance_1_42"), "Firefox", "firefox-esr"));
        assert!(same_app("Spotify", &format!("{p}spotify"), "spotify", ""));
        assert!(!same_app("Spotify", &format!("{p}spotify"), "Firefox", "firefox"));
        assert!(!same_app("Spotify", &format!("{p}spotify"), "", ""));
    }

    #[test]
    fn position_runs_only_while_playing() {
        let mut t = sample("a", "b", true, None);
        t.read_at = Instant::now() - Duration::from_secs(2);
        assert!((84_900..85_500).contains(&t.position()));
        t.playing = false;
        assert_eq!(t.position(), 83_000);
        t.playing = true;
        t.read_at = Instant::now() - Duration::from_secs(500);
        assert_eq!(t.position(), t.length, "nie über das Ende");
    }
}
