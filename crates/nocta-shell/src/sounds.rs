//! Systemklänge (D-062): welche Aktion welchen Ton wie laut spielt, eigene Töne einlesen, abspielen.
//!
//! Die mitgelieferten Klänge liegen als WAV je Stil und Tonlage unter `/usr/share/nocta/sounds/STIL/LAGE`
//! (erzeugt von `design/sounds/generate.py`), eigene in `~/.local/share/nocta/sounds`. Eigene Dateien wandelt
//! ffmpeg beim Hinzufügen einmal in WAV um: So geht jedes Format, das ffmpeg kennt, das Abspielen
//! startet ohne Verzögerung, und das Original darf danach verschwinden. Abgespielt wird mit
//! `pw-play` (PipeWire). Einstellungen: `~/.config/nocta/sounds.json`, nur Abweichungen.

pub mod mix;

use mix::Mix;
use nocta_i18n::{tf, tr};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// Eine Aktion mit Klang. `id` ist zugleich der Dateiname des mitgelieferten Klangs.
pub struct Event {
    pub id: &'static str,
    pub name: &'static str,
    pub group: &'static str,
    /// Ab Werk eingeschaltet?
    pub on: bool,
}

const fn ev(id: &'static str, name: &'static str, group: &'static str, on: bool) -> Event {
    Event { id, name, group, on }
}

pub const EVENTS: [Event; 25] = [
    ev("shutdown", "Herunterfahren", "Sitzung", true),
    ev("reboot", "Neu starten", "Sitzung", true),
    ev("suspend", "Standby", "Sitzung", true),
    ev("wake", "Aufwachen", "Sitzung", true),
    ev("login", "Anmelden", "Sitzung", false),
    ev("lock", "Sperren", "Sitzung", true),
    ev("unlock", "Entsperren", "Sitzung", true),
    ev("window-open", "Fenster öffnen", "Fenster", false),
    ev("window-close", "Fenster schließen", "Fenster", true),
    ev("minimize", "Minimieren", "Fenster", true),
    ev("restore", "Zurückholen", "Fenster", true),
    ev("maximize", "Maximieren", "Fenster", true),
    ev("unmaximize", "Verkleinern", "Fenster", true),
    ev("snap", "Einrasten am Rand", "Fenster", true),
    ev("notification", "Benachrichtigung", "Meldungen", true),
    ev("warning", "Warnung", "Meldungen", true),
    ev("error", "Fehler", "Meldungen", true),
    ev("success", "Erfolg", "Meldungen", true),
    ev("device-in", "Gerät angesteckt", "Geräte und Bedienung", true),
    ev("device-out", "Gerät abgezogen", "Geräte und Bedienung", true),
    ev("power-in", "Netzteil angesteckt", "Geräte und Bedienung", true),
    ev("power-out", "Netzteil abgezogen", "Geräte und Bedienung", true),
    ev("battery-low", "Akku fast leer", "Geräte und Bedienung", true),
    ev("volume", "Lautstärke ändern", "Geräte und Bedienung", true),
    ev("screenshot", "Bildschirmfoto", "Geräte und Bedienung", true),
];

/// Endungen, die die Dateiauswahl anbietet. Entscheidend ist aber der Inhalt, nicht die Endung.
pub const FORMATS: [&str; 20] = [
    "mp3", "wav", "m4a", "mp4", "aac", "ogg", "oga", "opus", "flac", "wma", "aiff", "aif", "alac", "webm", "mka", "mkv", "mov", "ac3",
    "amr", "caf",
];

/// Stile der mitgelieferten Klänge: Kennung (= Ordner) und Name; der erste ist die Vorgabe
pub const STYLES: [(&str, &str); 3] = [("stadion", "Stadion"), ("flach", "Flach"), (MIX, "Selbst gemischt")];
/// Dieser Stil wird aus Spuren gemischt ([`mix`]); Tonlagen gibt es dort nicht, dafür einen Regler.
const MIX: &str = "mix";
/// Tonlagen der mitgelieferten Klänge: Kennung (= Ordner) und Name; die erste ist die Vorgabe
pub const PITCHES: [(&str, &str); 3] = [("tief", "Tief"), ("tiefer", "Noch tiefer"), ("hoch", "Hoch")];

/// Eigene Klänge werden auf diese Länge gekürzt.
pub const MAX_SECONDS: usize = 15;
/// So lange hält ein Klang Herunterfahren, Neustart und Ruhemodus höchstens auf
/// (logind selbst wartet ab Werk ebenfalls höchstens 5 s).
pub const MAX_HOLD: Duration = Duration::from_millis(4500);
/// Name im PipeWire-Graphen; der Mixer pro App blendet diese Ströme aus.
pub const STREAM_NAME: &str = "Nocta Systemklänge";
const RATE: usize = 48000;

pub fn event(id: &str) -> Option<&'static Event> {
    EVENTS.iter().find(|e| e.id == id)
}

/// Woher der Ton kommt
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// Mitgelieferter Klang (Kennung einer Aktion)
    Builtin(String),
    /// Eigener Klang (Name ohne Endung)
    Own(String),
}

impl Source {
    /// `builtin:ID` oder `own:NAME`; Namen mit Pfadanteilen gelten nicht.
    pub fn parse(s: &str) -> Option<Source> {
        match s.split_once(':')? {
            ("builtin", id) if event(id).is_some() => Some(Source::Builtin(id.into())),
            ("own", n) if valid_name(n) => Some(Source::Own(n.into())),
            _ => None,
        }
    }
    fn text(&self) -> String {
        match self {
            Source::Builtin(i) => format!("builtin:{i}"),
            Source::Own(n) => format!("own:{n}"),
        }
    }
    fn path(&self, c: &Config) -> Option<PathBuf> {
        match self {
            Source::Builtin(i) => Some(c.builtin(i)),
            Source::Own(n) => own_dir().map(|d| d.join(format!("{n}.wav"))),
        }
    }
}

fn valid_name(n: &str) -> bool {
    !n.is_empty() && !n.starts_with('.') && !n.contains('/') && !n.chars().any(char::is_control)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
    pub on: bool,
    /// 0 … 1,5; 1 = wie vorgesehen. Dieselbe kubische Skala wie alle Lautstärkeregler.
    pub volume: f32,
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub on: bool,
    pub volume: f32,
    /// Stil der mitgelieferten Klänge ([`STYLES`])
    pub style: &'static str,
    /// Tonlage der mitgelieferten Klänge ([`PITCHES`])
    pub pitch: &'static str,
    /// Regler des Stils „Selbst gemischt“
    pub mix: Mix,
    events: BTreeMap<String, Setting>,
}

impl Default for Config {
    fn default() -> Self {
        Config { on: true, volume: 1.0, style: STYLES[0].0, pitch: PITCHES[0].0, mix: Mix::default(), events: BTreeMap::new() }
    }
}

/// Kennung in [`STYLES`] oder [`PITCHES`] nachschlagen
fn known(list: &[(&'static str, &str)], id: &str) -> Option<&'static str> {
    list.iter().map(|p| p.0).find(|p| *p == id)
}

fn level(v: &Value) -> Option<f32> {
    v.as_f64().filter(|x| x.is_finite()).map(|x| (x as f32).clamp(0.0, crate::audio::MAX_VOLUME))
}

impl Config {
    pub fn parse(text: &str) -> Config {
        let v: Value = serde_json::from_str(text).unwrap_or(Value::Null);
        let mut c = Config { on: v["on"].as_bool().unwrap_or(true), volume: level(&v["volume"]).unwrap_or(1.0), ..Config::default() };
        c.style = v["style"].as_str().and_then(|s| known(&STYLES, s)).unwrap_or(c.style);
        c.pitch = v["pitch"].as_str().and_then(|p| known(&PITCHES, p)).unwrap_or(c.pitch);
        c.mix = Mix::parse(&v["mix"]);
        for e in &EVENTS {
            let s = &v["events"][e.id];
            if s.is_object() {
                let d = default_setting(e);
                c.events.insert(
                    e.id.into(),
                    Setting {
                        on: s["on"].as_bool().unwrap_or(d.on),
                        volume: level(&s["volume"]).unwrap_or(d.volume),
                        source: s["source"].as_str().and_then(Source::parse).unwrap_or(d.source),
                    },
                );
            }
        }
        c
    }

    pub fn load() -> Config {
        config_path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| Config::parse(&t)).unwrap_or_default()
    }

    pub fn to_json(&self) -> Value {
        let events: serde_json::Map<_, _> = self
            .events
            .iter()
            .filter(|(id, s)| event(id).is_some_and(|e| **s != default_setting(e)))
            .map(|(id, s)| (id.clone(), json!({"on": s.on, "volume": s.volume, "source": s.source.text()})))
            .collect();
        json!({"on": self.on, "volume": self.volume, "style": self.style, "pitch": self.pitch, "mix": self.mix.to_json(), "events": events})
    }

    /// Erst daneben schreiben, dann umbenennen: Ein Leser sieht nie eine halbe Datei.
    pub fn save(&self) -> std::io::Result<()> {
        let p = config_path().ok_or_else(|| std::io::Error::other(tr("kein Benutzerordner")))?;
        std::fs::create_dir_all(p.parent().unwrap_or(Path::new("/")))?;
        let tmp = p.with_extension(format!("tmp{}", std::process::id()));
        std::fs::write(&tmp, format!("{:#}\n", self.to_json()))?;
        std::fs::rename(tmp, p)
    }

    pub fn get(&self, e: &Event) -> Setting {
        self.events.get(e.id).cloned().unwrap_or_else(|| default_setting(e))
    }

    pub fn set(&mut self, e: &Event, s: Setting) {
        self.events.insert(e.id.into(), s);
    }

    /// Datei und Regler (kubische Skala) für eine Aktion; None = still.
    fn resolve(&self, e: &Event) -> Option<(PathBuf, f32)> {
        let s = self.get(e);
        let v = self.volume * s.volume;
        (self.on && s.on && v > 0.0).then(|| (self.file(e), v))
    }

    /// Eingestellte Datei; ist ein eigener Klang verschwunden, der mitgelieferte.
    fn file(&self, e: &Event) -> PathBuf {
        let own = self.get(e).source.path(self).filter(|p| p.is_file());
        own.unwrap_or_else(|| self.builtin(e.id))
    }

    /// Mitgelieferter Klang einer Aktion im eingestellten Stil und in der eingestellten Tonlage
    fn builtin(&self, id: &str) -> PathBuf {
        let shipped = |style: &str| builtin_dir().join(style).join(self.pitch).join(format!("{id}.wav"));
        if self.style == MIX {
            return self.mixed(id).unwrap_or_else(|| shipped(STYLES[0].0));
        }
        shipped(self.style)
    }

    /// Selbst gemischter Klang als fertige Datei im Laufzeitordner; er entsteht beim ersten Abspielen.
    fn mixed(&self, id: &str) -> Option<PathBuf> {
        let dir = base("XDG_RUNTIME_DIR", ".cache")?.join("nocta/klangmix");
        let file = dir.join(format!("{id}.{}.wav", self.mix.code()));
        if file.is_file() {
            return Some(file);
        }
        let (pcm, rate) = mix::load(&builtin_dir().join(MIX), id, self.mix)?;
        std::fs::create_dir_all(&dir).ok()?;
        // Frühere Einstellungen dieses Klangs aufräumen (wer gerade spielt, hat die Datei schon offen)
        for old in std::fs::read_dir(&dir).ok()?.flatten() {
            if old.file_name().to_string_lossy().starts_with(&format!("{id}.")) {
                let _ = std::fs::remove_file(old.path());
            }
        }
        let tmp = dir.join(format!(".neu-{}-{id}", std::process::id()));
        std::fs::write(&tmp, write_wav(&pcm, rate)).and_then(|_| std::fs::rename(&tmp, &file)).ok()?;
        Some(file)
    }
}

fn default_setting(e: &Event) -> Setting {
    Setting { on: e.on, volume: 1.0, source: Source::Builtin(e.id.into()) }
}

fn base(var: &str, fallback: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(fallback)))
}

fn config_path() -> Option<PathBuf> {
    Some(base("XDG_CONFIG_HOME", ".config")?.join("nocta/sounds.json"))
}

fn own_dir() -> Option<PathBuf> {
    Some(base("XDG_DATA_HOME", ".local/share")?.join("nocta/sounds"))
}

fn builtin_dir() -> PathBuf {
    std::env::var_os("NOCTA_SOUND_DIR").map(PathBuf::from).unwrap_or_else(|| "/usr/share/nocta/sounds".into())
}

/// Eigene Klänge (Namen), alphabetisch
pub fn own_sounds() -> Vec<String> {
    let mut v: Vec<String> = own_dir()
        .and_then(|d| std::fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".wav")).map(str::to_string))
        .filter(|n| valid_name(n))
        .collect();
    v.sort_by_key(|n| n.to_lowercase());
    v
}

// ---- WAV -------------------------------------------------------------------------------------

/// Samples (Stereo, verschränkt; Mono wird verdoppelt) und Abtastrate einer 16-Bit-WAV-Datei; None bei anderem Aufbau.
fn read_wav(data: &[u8]) -> Option<(Vec<i16>, usize)> {
    if data.get(..4)? != b"RIFF" || data.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut i, mut rate, mut mono) = (12, None, false);
    while let Some(head) = data.get(i..i + 8) {
        let len = u32::from_le_bytes(head[4..8].try_into().ok()?) as usize;
        let body = &data[i + 8..data.len().min(i + 8 + len)];
        match &head[..4] {
            b"fmt " => {
                let u16at = |o: usize| body.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
                let hz = body.get(4..8).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
                mono = u16at(2) == Some(1);
                rate = hz.filter(|hz| *hz > 0 && (mono || u16at(2) == Some(2)) && u16at(14) == Some(16));
            }
            b"data" => {
                let s = body.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]));
                return Some((if mono { s.flat_map(|s| [s, s]).collect() } else { s.collect() }, rate?));
            }
            _ => {}
        }
        i += 8 + len + (len & 1);
    }
    None
}

fn write_wav(pcm: &[i16], rate: usize) -> Vec<u8> {
    let len = (pcm.len() * 2) as u32;
    let mut o = Vec::with_capacity(44 + pcm.len() * 2);
    o.extend(b"RIFF");
    o.extend((36 + len).to_le_bytes());
    o.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    o.extend((rate as u32).to_le_bytes());
    o.extend((rate as u32 * 4).to_le_bytes());
    o.extend(b"\x04\0\x10\0data");
    o.extend(len.to_le_bytes());
    pcm.iter().for_each(|s| o.extend(s.to_le_bytes()));
    o
}

fn peak(pcm: &[i16]) -> f32 {
    pcm.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0) as f32 / 32768.0
}

/// Regler (kubisch) → Verstärkung, höchstens so viel, dass die Spitze nicht übersteuert.
fn gain(volume: f32, peak: f32) -> f32 {
    volume.powi(3).min(0.98 / peak.max(0.001))
}

/// Eigenen Klang herrichten: Stille am Anfang weg (sonst käme der Ton zu spät), auf
/// [`MAX_SECONDS`] kürzen, auf die Lautheit der mitgelieferten Klänge bringen, Ende ausblenden.
/// Liefert die Samples und ob gekürzt wurde.
fn prepare(pcm: &[i16]) -> Result<(Vec<i16>, bool), String> {
    let quiet = 130; // −48 dB
    let start = pcm.iter().position(|s| s.unsigned_abs() > quiet).ok_or(tr("Die Datei enthält nur Stille"))? / 2 * 2;
    let end = (pcm.iter().rposition(|s| s.unsigned_abs() > 16).unwrap_or(pcm.len() - 1) / 2 + 1) * 2;
    let max = MAX_SECONDS * RATE * 2;
    let cut = end - start > max;
    let p = &pcm[start..end.min(start + max)];
    // lauteste 50 ms auf −17 dB, dabei Spitze unter −3 dB
    let rms = p
        .chunks(RATE / 20 * 2)
        .map(|w| (w.iter().map(|&s| (s as f64 / 32768.0).powi(2)).sum::<f64>() / w.len() as f64).sqrt())
        .fold(1e-4, f64::max) as f32;
    let g = (0.14 / rms).min(0.7 / peak(p).max(0.001));
    let frames = p.len() / 2;
    let fade = (if cut { RATE / 2 } else { RATE / 50 }).min(frames);
    let out = p
        .iter()
        .enumerate()
        .map(|(i, &s)| {
            let left = (frames - i / 2) as f32 / fade as f32;
            let attack = ((i / 2) as f32 / 96.0).min(1.0); // 2 ms, gegen Knacksen am Schnitt
            (s as f32 * g * left.min(1.0) * attack) as i16
        })
        .collect();
    Ok((out, cut))
}

/// Beliebige Ton- oder Videodatei lesen (ffmpeg) und herrichten
fn decode(file: &Path) -> Result<(Vec<i16>, bool), String> {
    let file = file.canonicalize().map_err(|_| tr("Datei nicht gefunden").to_string())?;
    if !file.is_file() {
        return Err(tr("Das ist keine Datei").into());
    }
    // Nur das Protokoll „file“: Wiedergabelisten dürfen nichts aus dem Netz nachladen
    let mut url = std::ffi::OsString::from("file:");
    url.push(&file);
    let out = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-protocol_whitelist", "file", "-t", "30", "-i"])
        .arg(url)
        .args(["-map", "0:a:0", "-ac", "2", "-ar", "48000", "-f", "s16le", "-c:a", "pcm_s16le", "pipe:1"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => tr("ffmpeg ist nicht installiert (Paket „ffmpeg“)").to_string(),
            _ => format!("ffmpeg: {e}"),
        })?;
    if out.stdout.len() < 4 {
        return Err(tr("In dieser Datei ist kein lesbarer Ton").into());
    }
    prepare(&out.stdout.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect::<Vec<_>>())
}

/// Eigenen Klang aufnehmen; liefert den Namen und ob er gekürzt wurde.
pub fn import(file: &Path) -> Result<(String, bool), String> {
    let (pcm, cut) = decode(file)?;
    let dir = own_dir().ok_or(tr("kein Benutzerordner"))?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let stem: String = file.file_stem().unwrap_or_default().to_string_lossy().chars().filter(|c| !c.is_control()).take(60).collect();
    let stem = stem.trim().trim_start_matches('.');
    let stem = if stem.is_empty() { tr("Klang") } else { stem };
    let data = write_wav(&pcm, RATE);
    // Gleicher Name: gleicher Inhalt wird wiederverwendet, anderer bekommt eine Nummer
    let name = std::iter::once(stem.to_string())
        .chain((2..).map(|n| format!("{stem} ({n})")))
        .find(|n| std::fs::read(dir.join(format!("{n}.wav"))).map_or(true, |old| old == data))
        .unwrap_or_default();
    let tmp = dir.join(format!(".neu-{}", std::process::id()));
    std::fs::write(&tmp, &data).and_then(|_| std::fs::rename(&tmp, dir.join(format!("{name}.wav")))).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        tf!("Nicht gespeichert: {e}", "Not saved: {e}")
    })?;
    Ok((name, cut))
}

/// Eigenen Klang löschen; Aktionen, die ihn nutzen, bekommen wieder ihren mitgelieferten.
pub fn remove(name: &str) -> Result<(), String> {
    if !valid_name(name) {
        return Err(tr("ungültiger Name").into());
    }
    let p = own_dir().ok_or(tr("kein Benutzerordner"))?.join(format!("{name}.wav"));
    std::fs::remove_file(p).map_err(|e| tf!("Nicht gelöscht: {e}", "Not deleted: {e}"))?;
    let mut c = Config::load();
    for e in &EVENTS {
        let s = c.get(e);
        if s.source == Source::Own(name.into()) {
            c.set(e, Setting { source: Source::Builtin(e.id.into()), ..s });
        }
    }
    c.save().map_err(|e| tf!("Nicht gespeichert: {e}", "Not saved: {e}"))
}

// ---- Abspielen -------------------------------------------------------------------------------

/// Fertiger Abspielbefehl und Länge des Klangs. NOCTA_SOUND_PLAYER ersetzt pw-play (Tests).
pub struct Player {
    pub cmd: Command,
    pub length: Duration,
}

fn player(file: &Path, volume: f32) -> Option<Player> {
    let (pcm, rate) = read_wav(&std::fs::read(file).ok()?)?;
    let length = Duration::from_millis((pcm.len() / 2 * 1000 / rate) as u64);
    // Ohne Ausgabegerät wartet pw-play endlos: `timeout` räumt es weg und reicht SIGTERM durch
    let mut cmd = Command::new("timeout");
    cmd.arg((length.as_secs() + 4).to_string());
    cmd.arg(std::env::var_os("NOCTA_SOUND_PLAYER").unwrap_or_else(|| "pw-play".into()));
    cmd.args(["--media-role", "Notification", "--latency", "20ms", "--volume", &format!("{:.4}", gain(volume, peak(&pcm)))])
        // Eigener Name; WirePlumber soll sich für diese Ströme keine Lautstärke merken
        .args(["-P", &json!({"application.name": STREAM_NAME, "node.name": "nocta-sounds", "state.restore-props": false}).to_string()])
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Some(Player { cmd, length })
}

/// Was für eine Aktion zu spielen ist; None, wenn sie still ist oder unbekannt.
pub fn player_for(id: &str) -> Option<Player> {
    let (file, volume) = Config::load().resolve(event(id)?)?;
    player(&file, volume)
}

/// Probehören: spielt auch, wenn die Aktion ausgeschaltet ist.
pub fn preview(id: &str) -> Option<Player> {
    let (e, c) = (event(id)?, Config::load());
    player(&c.file(e), c.volume * c.get(e).volume)
}

/// Datei vor dem Übernehmen anhören, schon so hergerichtet, wie sie später klingt.
pub fn preview_file(file: &Path) -> Result<Player, String> {
    let (pcm, _) = decode(file)?;
    let dir = base("XDG_RUNTIME_DIR", ".cache").ok_or(tr("kein Benutzerordner"))?.join("nocta");
    let tmp = dir.join("vorhoeren.wav");
    std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&tmp, write_wav(&pcm, RATE))).map_err(|e| e.to_string())?;
    player(&tmp, Config::load().volume).ok_or_else(|| tr("nicht abspielbar").into())
}

/// Im Hintergrund abspielen
pub fn play(id: &str) {
    if let Some(mut p) = player_for(id) {
        match p.cmd.spawn() {
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
            }
            Err(e) => eprintln!("Klang „{id}“ nicht abspielbar: {e}"),
        }
    }
}

/// Abspielen und warten, bis der Klang verklungen ist, höchstens [`MAX_HOLD`]. Kehrt sofort
/// zurück, wenn die Aktion still ist oder das Abspielen nicht geht.
pub fn play_and_wait(id: &str) {
    let Some(mut p) = player_for(id) else { return };
    let Ok(mut child) = p.cmd.spawn() else { return };
    // Der Nachhall am Ende ist unhörbar leise, darauf muss niemand warten
    let until = std::time::Instant::now() + p.length.mul_f32(0.85).min(MAX_HOLD);
    while std::time::Instant::now() < until {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    std::thread::spawn(move || child.wait());
}

/// Klang für eine Mitteilung nach freedesktop-Hinweisen; None = still.
pub fn for_notification(urgency: u8, sound_name: Option<&str>, suppress: bool) -> Option<&'static str> {
    if suppress {
        return None;
    }
    let n = sound_name.unwrap_or_default();
    Some(match n {
        _ if n.contains("error") => "error",
        _ if n.contains("warning") => "warning",
        _ if n.starts_with("complete") => "success",
        "battery-low" | "battery-caution" => "battery-low",
        _ if urgency >= 2 => "warning",
        _ => "notification",
    })
}

/// Alles für die Einstellungsseite (`nocta-ctl sound`)
pub fn state_json() -> Value {
    let c = Config::load();
    let events: Vec<_> = EVENTS
        .iter()
        .map(|e| {
            let s = c.get(e);
            json!({"id": e.id, "name": tr(e.name), "group": tr(e.group), "on": s.on, "volume": s.volume, "source": s.source.text(),
                   "default": s == default_setting(e)})
        })
        .collect();
    json!({"ok": true, "on": c.on, "volume": c.volume, "style": c.style, "pitch": c.pitch,
           "mix": mix::KNOBS.iter().zip(c.mix.0).map(|(k, v)| json!({"id": k.id, "name": tr(k.name), "min": k.min, "max": k.max,
               "step": k.step, "unit": k.unit, "value": v})).collect::<Vec<_>>(),
           "presets": mix::PRESETS.map(|(id, name, m)| json!({"id": id, "label": tr(name), "active": m == c.mix})),
           "styles": STYLES.map(|(id, name)| json!({"value": id, "label": tr(name)})),
           "pitches": PITCHES.map(|(id, name)| json!({"value": id, "label": tr(name)})), "events": events, "own": own_sounds(), "formats": FORMATS,
           "max_seconds": MAX_SECONDS})
}

/// `nocta-ctl sound set …`: `on on|off`, `volume N` oder `AKTION on|off | volume N | source QUELLE | reset`
pub fn change(args: &[&str]) -> Result<(), String> {
    let num =
        |v: &str| v.parse::<f32>().ok().filter(|x| x.is_finite()).map(|x| x.clamp(0.0, crate::audio::MAX_VOLUME)).ok_or(tr("keine Zahl"));
    let mut c = Config::load();
    match args {
        ["all", "on"] => c.on = true,
        ["all", "off"] => c.on = false,
        ["all", "volume", v] => c.volume = num(v)?,
        ["all", "pitch", p] => c.pitch = known(&PITCHES, p).ok_or(tr("unbekannte Tonlage"))?,
        ["all", "style", s] => c.style = known(&STYLES, s).ok_or(tr("unbekannter Stil"))?,
        // Wer am Mischer dreht, will ihn auch hören: schaltet gleich auf diesen Stil um
        ["all", "mix", "preset", p] => {
            c.mix = mix::PRESETS.iter().find(|x| x.0 == *p).ok_or(tr("unbekannte Vorlage"))?.2;
            c.style = MIX;
        }
        ["all", "mix", knob, v] => {
            if !c.mix.set(knob, v) {
                return Err(tr("unbekannter Regler oder keine Zahl").into());
            }
            c.style = MIX;
        }
        ["all", "reset"] => c = Config::default(),
        [id, rest @ ..] => {
            let e = event(id).ok_or(tr("unbekannte Aktion"))?;
            let mut s = c.get(e);
            match rest {
                ["on"] => s.on = true,
                ["off"] => s.on = false,
                ["volume", v] => s.volume = num(v)?,
                ["source", v] => {
                    s.source = Source::parse(v).filter(|x| x.path(&c).is_some_and(|p| p.is_file())).ok_or(tr("Klang nicht gefunden"))?;
                }
                ["reset"] => s = default_setting(e),
                _ => return Err(tr("unbekannte Einstellung").into()),
            }
            c.set(e, s);
        }
        [] => return Err(tr("Aktion fehlt").into()),
    }
    c.save().map_err(|e| tf!("Nicht gespeichert: {e}", "Not saved: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_event_has_a_shipped_sound() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../system/overlay/usr/share/nocta/sounds");
        let all = STYLES.iter().filter(|s| s.0 != MIX).flat_map(|s| PITCHES.map(|p| format!("{}/{}", s.0, p.0)));
        for pitch in all {
            let dir = dir.join(&pitch);
            for e in &EVENTS {
                let (pcm, rate) = read_wav(&std::fs::read(dir.join(format!("{}.wav", e.id))).expect(e.id)).expect(e.id);
                assert!(peak(&pcm) > 0.05 && peak(&pcm) < 0.55, "{pitch}/{}: Spitze {}", e.id, peak(&pcm));
                assert!(pcm.len() / 2 < rate * 2, "{pitch}/{}: zu lang", e.id);
            }
            assert_eq!(std::fs::read_dir(dir).unwrap().count(), EVENTS.len(), "{pitch}: Datei ohne Aktion");
        }
    }

    #[test]
    fn config_roundtrip_keeps_only_changes_and_survives_garbage() {
        let mut c = Config::default();
        assert_eq!(c.to_json()["events"], json!({}));
        c.pitch = "hoch";
        c.style = "flach";
        c.mix.0[0] = 300;
        let e = event("minimize").unwrap();
        c.set(e, Setting { on: false, volume: 0.5, source: Source::Own("Plopp".into()) });
        assert_eq!(Config::parse(&c.to_json().to_string()), c);
        assert_eq!(Config::parse("kaputt"), Config::default());
        assert_eq!(Config::parse(r#"{"style":"../..","pitch":"tiefer"}"#).style, STYLES[0].0);
        assert!(c.file(event("error").unwrap()).ends_with("flach/hoch/error.wav"));
        let bad = Config::parse(r#"{"volume":99,"events":{"minimize":{"source":"own:../../etc/passwd","volume":"laut"}}}"#);
        assert_eq!(bad.volume, 1.5);
        assert_eq!(bad.get(e), default_setting(e));
    }

    #[test]
    fn silent_when_off_or_zero() {
        let e = event("error").unwrap();
        let mut c = Config::default();
        assert!(c.resolve(e).is_some());
        c.set(e, Setting { volume: 0.0, ..default_setting(e) });
        assert!(c.resolve(e).is_none());
        c = Config { on: false, ..Config::default() };
        assert!(c.resolve(e).is_none());
        assert!(Config::default().resolve(event("login").unwrap()).is_none(), "Anmelden ist ab Werk still");
    }

    #[test]
    fn gain_is_cubic_and_never_clips() {
        assert!((gain(0.5, 0.2) - 0.125).abs() < 1e-6);
        assert!(gain(1.5, 0.9) * 0.9 < 1.0);
    }

    #[test]
    fn own_sound_is_trimmed_levelled_and_shortened() {
        let mut pcm = vec![0i16; RATE * 2]; // 1 s Stille
        pcm.extend((0..RATE * 20).flat_map(|i| {
            let s = ((i as f32 * 0.05).sin() * 32000.0) as i16;
            [s, s]
        }));
        let (out, cut) = prepare(&pcm).unwrap();
        assert!(cut);
        assert_eq!(out.len(), MAX_SECONDS * RATE * 2);
        assert!(peak(&out) < 0.25, "laute Datei wird leiser: {}", peak(&out));
        assert!(out[..RATE / 10].iter().any(|s| s.abs() > 1000), "Stille am Anfang ist weg");
        assert!(prepare(&[0; 1000]).is_err());
        assert_eq!(read_wav(&write_wav(&out, RATE)).unwrap(), (out, RATE));
    }

    #[test]
    fn notification_hints() {
        assert_eq!(for_notification(1, None, false), Some("notification"));
        assert_eq!(for_notification(2, None, false), Some("warning"));
        assert_eq!(for_notification(1, Some("dialog-error"), false), Some("error"));
        assert_eq!(for_notification(2, None, true), None);
    }
}
