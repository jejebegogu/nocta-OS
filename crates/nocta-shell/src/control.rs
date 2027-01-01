//! Kontrollzentrum: nur Regler mit echtem Backend (SPEC: keine vorgetäuschten Funktionen).
//! Fehlt ein Backend (kein `wpctl`, kein Backlight, kein `nmcli`, kein Akku), fehlt der Regler.
//!
//! - Lautstärke: PipeWire über `wpctl` (Standard-Ausgabe)
//! - Helligkeit: `/sys/class/backlight/*` (Schreiben über logind, sonst direkt; D-147)
//! - WLAN: NetworkManager über `nmcli`
//! - Bluetooth: BlueZ über D-Bus (bluetooth.rs); die Kachel gibt es nur mit Adapter
//! - Akku: `/sys/class/power_supply/*` (nur Anzeige)

use crate::icons;
use crate::text::{self, Weight};
use nocta_design::{tokens, Color};
use nocta_i18n::{tf, tr};
use std::path::{Path, PathBuf};
use tiny_skia::{Pixmap, Transform};

pub const WIDTH: i32 = 360;
const PAD: f32 = 16.0;
const TILE_H: f32 = 64.0;
const SLIDER_H: f32 = 56.0;
const LINE_H: f32 = 36.0;
/// Energieknöpfe: Zeichen oben, Wort darunter (passt auch „Ausschalten“ in die schmalen Knöpfe)
const POWER_H: f32 = 56.0;
const POWER_GAP: f32 = 8.0;

/// Breite eines Energieknopfs
fn power_w() -> f32 {
    (WIDTH as f32 - 2.0 * PAD - POWER_GAP * (POWER.len() as f32 - 1.0)) / POWER.len() as f32
}

/// Lautstärke einer App (PipeWire-Strom)
#[derive(Clone, Debug, PartialEq)]
pub struct AppVolume {
    pub id: u32,
    pub label: String,
    /// Symbol- oder Programmname für das App-Icon vor dem Namen
    pub icon: String,
    pub level: f32,
    pub muted: bool,
}

/// So viele App-Regler zeigt das Kontrollzentrum höchstens (mehr in Einstellungen → Ton).
pub const MAX_APPS: usize = 4;

#[derive(Clone, Debug, PartialEq)]
pub struct Volume {
    pub level: f32,
    pub muted: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Wifi {
    pub enabled: bool,
    pub ssid: Option<String>,
    /// Netzwerkkabel verbunden (Ethernet-Gerät im Zustand „connected“)
    pub wired: bool,
    /// Es gibt überhaupt ein WLAN-Gerät (sonst ist „WLAN aus“ kein Fehler)
    pub wifi_device: bool,
    /// Das Netz verlangt eine Anmeldung im Browser
    pub portal: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Battery {
    pub percent: u32,
    pub charging: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct State {
    pub volume: Option<Volume>,
    /// Apps, die gerade Ton ausgeben (Mixer, höchstens [`MAX_APPS`] sichtbar)
    pub apps: Vec<AppVolume>,
    pub brightness: Option<f32>,
    pub wifi: Option<Wifi>,
    pub bluetooth: Option<crate::bluetooth::Status>,
    pub battery: Option<Battery>,
}

/// Name des verbundenen Netzes. Ausdrücklich ohne Suche: Ohne `--rescan no` sucht nmcli neu, sobald die
/// letzte Suche 30 Sekunden her ist, und wartet darauf. Die Leiste fragt alle 2 Sekunden, die Karte
/// suchte also ständig, und alles, was [`read`] nutzt, stand so lange (D-182).
const WIFI_NAMES: [&str; 8] = ["-t", "-f", "ACTIVE,SSID", "dev", "wifi", "list", "--rescan", "no"];

/// `nmcli` über network.rs: englische Ausgabe, weil hier Zustände wie „enabled“ ausgewertet werden
fn nmcli(args: &[&str]) -> Option<String> {
    let out = crate::network::nmcli().args(args).stderr(std::process::Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn run(prog: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(prog).args(args).stderr(std::process::Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `wpctl get-volume` → „Volume: 0.40 [MUTED]“
pub fn parse_wpctl(s: &str) -> Option<Volume> {
    let rest = s.trim().strip_prefix("Volume:")?.trim();
    let level: f32 = rest.split_whitespace().next()?.parse().ok()?;
    Some(Volume { level: level.clamp(0.0, 1.5), muted: rest.contains("[MUTED]") })
}

/// `nmcli -t -f WIFI,CONNECTIVITY general` und [`WIFI_NAMES`]
pub fn parse_nmcli(radio: &str, list: &str) -> Wifi {
    let (radio, connectivity) = radio.trim().split_once(':').unwrap_or((radio.trim(), ""));
    let enabled = radio == "enabled";
    let ssid = list.lines().find_map(|l| l.strip_prefix("yes:").map(|s| s.replace("\\:", ":"))).filter(|s| !s.is_empty());
    Wifi { enabled, ssid: if enabled { ssid } else { None }, wired: false, wifi_device: true, portal: connectivity == "portal" }
}

/// `nmcli -t -f TYPE,STATE device`: (Kabel verbunden, WLAN-Gerät vorhanden)
pub fn parse_devices(text: &str) -> (bool, bool) {
    let mut wired = false;
    let mut wifi = false;
    for l in text.lines() {
        let mut f = l.splitn(2, ':');
        let (ty, st) = (f.next().unwrap_or(""), f.next().unwrap_or(""));
        if ty == "ethernet" && st.starts_with("connected") && !st.contains("externally") {
            wired = true;
        }
        if ty == "wifi" {
            wifi = true;
        }
    }
    (wired, wifi)
}

fn read_num(p: &Path) -> Option<f32> {
    std::fs::read_to_string(p).ok()?.trim().parse().ok()
}

pub fn backlight_dir(root: &Path) -> Option<PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(root.join("sys/class/backlight")).ok()?.flatten().map(|e| e.path()).collect();
    v.sort();
    v.into_iter().next()
}

pub fn read_backlight(root: &Path) -> Option<f32> {
    let d = backlight_dir(root)?;
    let (b, m) = (read_num(&d.join("brightness"))?, read_num(&d.join("max_brightness"))?);
    (m > 0.0).then(|| (b / m).clamp(0.0, 1.0))
}

pub fn read_battery(root: &Path) -> Option<Battery> {
    let mut v: Vec<_> = std::fs::read_dir(root.join("sys/class/power_supply")).ok()?.flatten().map(|e| e.path()).collect();
    v.sort();
    v.into_iter().find_map(|d| {
        let kind = std::fs::read_to_string(d.join("type")).ok()?;
        // Maus, Tastatur und Controller stehen hier auch; sie sind Geräte „Device“, kein eingebauter Akku
        let device = std::fs::read_to_string(d.join("scope")).is_ok_and(|s| s.trim() == "Device");
        if kind.trim() != "Battery" || device {
            return None;
        }
        let percent = read_num(&d.join("capacity"))? as u32;
        let status = std::fs::read_to_string(d.join("status")).unwrap_or_default();
        Some(Battery { percent: percent.min(100), charging: matches!(status.trim(), "Charging" | "Full") })
    })
}

/// Wurzel für sysfs; `NOCTA_SYS_ROOT` stellt Akku und Helligkeit zum Ausprobieren nach
pub fn sys_root() -> PathBuf {
    std::env::var_os("NOCTA_SYS_ROOT").map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

/// Aktuellen Zustand aller vorhandenen Backends lesen.
pub fn read() -> State {
    State {
        apps: crate::audio::graph()
            .streams
            .into_iter()
            .filter_map(|n| {
                let v = crate::audio::volume(&n.id.to_string())?;
                let shown = crate::stream_app::present(&n);
                Some(AppVolume { id: n.id, label: shown.label, icon: shown.icon, level: v.level, muted: v.muted })
            })
            .take(MAX_APPS)
            .collect(),
        bluetooth: crate::bluetooth::status(),
        ..read_basic()
    }
}

/// Wie [`read`], ohne die Lautstärke je App und ohne Bluetooth
pub fn read_basic() -> State {
    State {
        volume: run("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"]).as_deref().and_then(parse_wpctl),
        wifi: nmcli(&["-t", "-f", "WIFI,CONNECTIVITY", "general"]).map(|r| {
            let mut w = parse_nmcli(&r, &nmcli(&WIFI_NAMES).unwrap_or_default());
            (w.wired, w.wifi_device) = parse_devices(&nmcli(&["-t", "-f", "TYPE,STATE", "device"]).unwrap_or_default());
            w
        }),
        ..read_files()
    }
}

/// Nur was ohne fremde Programme zu lesen ist: Helligkeit und Akku
pub fn read_files() -> State {
    let root = &sys_root();
    State { brightness: read_backlight(root), battery: read_battery(root), ..State::default() }
}

/// Gesamtlautstärke, bis 150 % (crate::audio::MAX_VOLUME)
pub fn set_volume(level: f32) -> bool {
    crate::audio::set_volume("@DEFAULT_AUDIO_SINK@", level)
}

pub fn toggle_mute() -> bool {
    run("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]).is_some()
}

pub fn set_wifi(on: bool) -> bool {
    nmcli(&["radio", "wifi", if on { "on" } else { "off" }]).is_some()
}

/// Helligkeit setzen. Die Datei in /sys gehört root; logind schreibt sie für die aktive Sitzung (D-147).
pub fn set_brightness(level: f32) -> bool {
    use std::sync::OnceLock;
    static BUS: OnceLock<Option<zbus::blocking::Connection>> = OnceLock::new();
    set_backlight(Path::new("/"), BUS.get_or_init(|| zbus::blocking::Connection::system().ok()).as_ref(), level)
}

/// Wie [`set_brightness`]: erst über logind, sonst direkt (Gruppe `video`, 82-nocta-backlight.rules).
pub fn set_backlight(root: &Path, bus: Option<&zbus::blocking::Connection>, level: f32) -> bool {
    let Some(d) = backlight_dir(root) else { return false };
    let Some(max) = read_num(&d.join("max_brightness")).filter(|m| *m > 0.0) else { return false };
    // Nie ganz aus: sonst fände man den Regler nicht wieder
    let raw = ((level.clamp(0.02, 1.0) * max).round() as u32).max(1);
    let name = d.file_name().unwrap_or_default().to_string_lossy();
    let logind = bus.map(|c| {
        c.call_method(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1/session/auto",
            Some("org.freedesktop.login1.Session"),
            "SetBrightness",
            &("backlight", &*name, raw),
        )
    });
    if matches!(logind, Some(Ok(_))) {
        return true;
    }
    match std::fs::write(d.join("brightness"), raw.to_string()) {
        Ok(()) => true,
        Err(e) => {
            let why = logind.and_then(Result::err).map_or(tr("kein System-Bus").into(), |e| e.to_string());
            eprintln!("Helligkeit ({name}) nicht gesetzt: logind: {why}; direkt: {e}");
            false
        }
    }
}

/// Kacheln oben im Kontrollzentrum
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tile {
    Wifi,
    Bluetooth,
}

impl Tile {
    /// Seite in den Einstellungen
    pub fn page(self) -> &'static str {
        match self {
            // Kennung der Seite, sie bleibt in jeder Sprache deutsch
            Tile::Wifi => "Netzwerk",
            Tile::Bluetooth => "Bluetooth",
        }
    }
}

const TILE_GAP: f32 = 8.0;
const TILE_W: f32 = (WIDTH as f32 - 2.0 * PAD - TILE_GAP) / 2.0;
/// Trefferfläche des Zahnrads in der oberen rechten Ecke (groß genug für den Finger)
const GEAR: f32 = 36.0;

/// Vorhandene Kacheln mit ihrer linken Kante
pub fn tiles(s: &State) -> Vec<(Tile, f32)> {
    let have = [(Tile::Wifi, s.wifi.is_some()), (Tile::Bluetooth, s.bluetooth.is_some())];
    have.into_iter().filter(|t| t.1).enumerate().map(|(i, t)| (t.0, PAD + i as f32 * (TILE_W + TILE_GAP))).collect()
}

/// Was liegt an einer Stelle der Fläche?
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    /// Kachel (WLAN, Bluetooth): an/aus
    Tile(Tile),
    /// Zahnrad der Kachel: Seite in den Einstellungen
    TileSettings(Tile),
    Mute,
    Volume(f32),
    /// App-Regler (Index in State::apps, Lautstärke)
    AppVolume(usize, f32),
    /// Lautsprecher-Symbol einer App: stumm schalten
    AppMute(usize),
    Brightness(f32),
    /// Energieknopf (Index in POWER)
    Power(usize),
}

/// Energieknöpfe unten im Kontrollzentrum: (Beschriftung, Aktion). Dieselben Wörter und Zeichen
/// stehen im Energiemenü der Leiste, im Startmenü und auf dem Sperrbildschirm.
pub const POWER: [(&str, PowerAction); 4] = [
    (PowerAction::Lock.label(), PowerAction::Lock),
    (PowerAction::Suspend.label(), PowerAction::Suspend),
    (PowerAction::Reboot.label(), PowerAction::Reboot),
    (PowerAction::PowerOff.label(), PowerAction::PowerOff),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PowerAction {
    Lock,
    Suspend,
    Reboot,
    PowerOff,
}

impl PowerAction {
    /// Einheitliche Beschriftung (deutsch; `tr` übersetzt)
    pub const fn label(self) -> &'static str {
        match self {
            PowerAction::Lock => "Sperren",
            PowerAction::Suspend => "Standby",
            PowerAction::Reboot => "Neu starten",
            PowerAction::PowerOff => "Ausschalten",
        }
    }
    pub fn glyph(self) -> crate::pages::Glyph {
        use crate::pages::Glyph;
        match self {
            PowerAction::Lock => Glyph::Lock,
            PowerAction::Suspend => Glyph::Moon,
            PowerAction::Reboot => Glyph::Restart,
            PowerAction::PowerOff => Glyph::Power,
        }
    }
}

/// Energieaktion ausführen. Sperren geht über den Compositor (wie Super+L), der Rest über
/// logind (für die aktive lokale Sitzung ohne Passwort, polkit-Standard).
pub fn power(a: PowerAction) -> bool {
    let arg = match a {
        PowerAction::Lock => return crate::ipc(&serde_json::json!({"cmd": "lock"})).is_some(),
        PowerAction::Suspend => "suspend",
        PowerAction::Reboot => "reboot",
        PowerAction::PowerOff => "poweroff",
    };
    std::process::Command::new("systemctl").arg(arg).status().is_ok_and(|s| s.success())
}

/// Senkrechte Abschnitte (Art, y0, y1) in Zeichenreihenfolge.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Tiles,
    Volume,
    App(usize),
    Brightness,
    Battery,
    Empty,
    Power,
}

fn parts(s: &State) -> Vec<(Part, f32, f32)> {
    let mut want = Vec::new();
    if !tiles(s).is_empty() {
        want.push((Part::Tiles, TILE_H));
    }
    if s.volume.is_some() {
        want.push((Part::Volume, SLIDER_H));
        for i in 0..s.apps.len().min(MAX_APPS) {
            want.push((Part::App(i), SLIDER_H));
        }
    }
    if s.brightness.is_some() {
        want.push((Part::Brightness, SLIDER_H));
    }
    if s.battery.is_some() {
        want.push((Part::Battery, LINE_H));
    }
    if want.is_empty() {
        want.push((Part::Empty, 72.0));
    }
    want.push((Part::Power, POWER_H));
    let mut y = PAD;
    want.into_iter()
        .map(|(p, h)| {
            let r = (p, y, y + h);
            y += h + 8.0;
            r
        })
        .collect()
}

pub fn height(s: &State) -> i32 {
    parts(s).last().map_or(100.0, |p| p.2 + PAD).ceil() as i32
}

/// Raste bei 100 %: Werte zwischen 97 und 103 % werden zu genau 100 %.
pub fn snap_full(level: f32) -> f32 {
    if ((level * 100.0).round() - 100.0).abs() <= 3.0 {
        1.0
    } else {
        level
    }
}

const TRACK_X0: f32 = PAD + 34.0;
const TRACK_X1: f32 = WIDTH as f32 - PAD - 10.0;

fn track_y(y0: f32) -> f32 {
    y0 + 38.0
}

/// Treffer an (x, y). Regler liefern den Wert an der x-Position.
pub fn hit(s: &State, x: f32, y: f32) -> Option<Hit> {
    let level = ((x - TRACK_X0) / (TRACK_X1 - TRACK_X0)).clamp(0.0, 1.0);
    // Lautstärke bis 150 % mit Raste bei 100 % (±3 %)
    let loud = snap_full(level * crate::audio::MAX_VOLUME);
    for (p, y0, y1) in parts(s) {
        if y < y0 - 4.0 || y > y1 + 4.0 {
            continue;
        }
        return match p {
            Part::Tiles => tiles(s).into_iter().find(|(_, x0)| (*x0..=x0 + TILE_W).contains(&x)).map(|(t, x0)| {
                if x > x0 + TILE_W - GEAR && y < y0 + GEAR {
                    Hit::TileSettings(t)
                } else {
                    Hit::Tile(t)
                }
            }),
            Part::Volume if x < TRACK_X0 - 6.0 => Some(Hit::Mute),
            Part::Volume => Some(Hit::Volume(loud)),
            Part::App(i) if x < TRACK_X0 - 6.0 => Some(Hit::AppMute(i)),
            Part::App(i) => Some(Hit::AppVolume(i, loud)),
            Part::Brightness if x >= TRACK_X0 - 6.0 => Some(Hit::Brightness(level)),
            Part::Power if x >= PAD && x < WIDTH as f32 - PAD => {
                let i = ((x - PAD) / (power_w() + POWER_GAP)) as usize;
                let inside = x - PAD - i as f32 * (power_w() + POWER_GAP) <= power_w();
                (inside && i < POWER.len()).then_some(Hit::Power(i))
            }
            _ => None,
        };
    }
    None
}

fn paint(c: Color, a: f32) -> tiny_skia::Paint<'static> {
    let mut p = tiny_skia::Paint::default();
    p.anti_alias = true;
    p.set_color(tiny_skia::Color::from_rgba8(c.r, c.g, c.b, (c.a as f32 * a).round() as u8));
    p
}

fn stroke(w: f32) -> tiny_skia::Stroke {
    tiny_skia::Stroke { width: w, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Default::default() }
}

pub(crate) fn glyph_speaker(pm: &mut Pixmap, k: f32, x: f32, cy: f32, c: Color, muted: bool) {
    let mut pb = tiny_skia::PathBuilder::new();
    pb.move_to(x, cy - 3.5);
    pb.line_to(x + 4.0, cy - 3.5);
    pb.line_to(x + 9.0, cy - 8.0);
    pb.line_to(x + 9.0, cy + 8.0);
    pb.line_to(x + 4.0, cy + 3.5);
    pb.line_to(x, cy + 3.5);
    pb.close();
    if muted {
        pb.move_to(x + 13.0, cy - 4.0);
        pb.line_to(x + 20.0, cy + 4.0);
        pb.move_to(x + 20.0, cy - 4.0);
        pb.line_to(x + 13.0, cy + 4.0);
    } else {
        pb.move_to(x + 13.0, cy - 4.5);
        pb.quad_to(x + 16.5, cy, x + 13.0, cy + 4.5);
        pb.move_to(x + 16.0, cy - 8.0);
        pb.quad_to(x + 22.0, cy, x + 16.0, cy + 8.0);
    }
    if let Some(p) = pb.finish() {
        pm.stroke_path(&p, &paint(c, 1.0), &stroke(1.75), Transform::from_scale(k, k), None);
    }
}

fn glyph_sun(pm: &mut Pixmap, cx: f32, cy: f32, c: Color) {
    let mut pb = tiny_skia::PathBuilder::new();
    pb.push_circle(cx, cy, 4.0);
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::FRAC_PI_4;
        pb.move_to(cx + a.cos() * 7.0, cy + a.sin() * 7.0);
        pb.line_to(cx + a.cos() * 9.0, cy + a.sin() * 9.0);
    }
    if let Some(p) = pb.finish() {
        pm.stroke_path(&p, &paint(c, 1.0), &stroke(1.75), Transform::identity(), None);
    }
}

/// Netzwerkkabel: Stecker mit drei Kontakten, Kabel nach unten (gleiche Strichstärke wie WLAN)
pub(crate) fn glyph_ethernet(pm: &mut Pixmap, k: f32, cx: f32, cy: f32, c: Color) {
    let mut pb = tiny_skia::PathBuilder::new();
    if let Some(r) = tiny_skia::Rect::from_xywh(cx - 6.0, cy - 6.0, 12.0, 9.0) {
        pb.push_rect(r);
    }
    for dx in [-3.0f32, 0.0, 3.0] {
        pb.move_to(cx + dx, cy - 6.0);
        pb.line_to(cx + dx, cy - 3.5);
    }
    pb.move_to(cx, cy + 3.0);
    pb.line_to(cx, cy + 7.5);
    if let Some(p) = pb.finish() {
        pm.stroke_path(&p, &paint(c, 1.0), &stroke(1.75), Transform::from_scale(k, k), None);
    }
}

pub(crate) fn glyph_wifi(pm: &mut Pixmap, k: f32, cx: f32, cy: f32, c: Color) {
    let mut pb = tiny_skia::PathBuilder::new();
    for r in [4.5f32, 9.0, 13.5] {
        let a0 = -std::f32::consts::FRAC_PI_4 * 3.0;
        let a1 = -std::f32::consts::FRAC_PI_4;
        pb.move_to(cx + a0.cos() * r, cy + 5.0 + a0.sin() * r);
        pb.quad_to(cx, cy + 5.0 - r * 1.42, cx + a1.cos() * r, cy + 5.0 + a1.sin() * r);
    }
    if let Some(p) = pb.finish() {
        pm.stroke_path(&p, &paint(c, 1.0), &stroke(1.75), Transform::from_scale(k, k), None);
    }
    let mut dot = tiny_skia::PathBuilder::new();
    dot.push_circle(cx, cy + 5.0, 1.6);
    if let Some(p) = dot.finish() {
        pm.fill_path(&p, &paint(c, 1.0), tiny_skia::FillRule::Winding, Transform::from_scale(k, k), None);
    }
}

/// Bewegung eines Reglers (DESIGN.md, Bewegungsprinzipien): Dehnung des Knopfs je nach
/// Zieh-Tempo (Vorzeichen = Richtung) und rollende Prozentzahl.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SliderMotion {
    /// -1…1: wie stark der Knopf in Zugrichtung gedehnt ist
    pub stretch: f32,
    /// Zahlenschloss: vorheriger Wert (Prozent) und Fortschritt 0…1 zum aktuellen
    pub roll: Option<(u32, f32)>,
}

/// Prozentzahl rechtsbündig bei `x1`; mit `roll` rollen geänderte Ziffern wie bei einem
/// Zahlenschloss: die alte wandert hinaus, wird gestaucht und dunkler, die neue rollt nach.
fn rolling_pct(pm: &mut Pixmap, x1: f32, cy: f32, now: u32, roll: Option<(u32, f32)>, size: f32, color: Color) {
    let new = tf!("{now} %", "{now}%");
    let Some((old, p)) = roll.filter(|(o, p)| *o != now && *p < 1.0) else {
        let w = text::measure(&new, size, Weight::Medium);
        text::draw(pm, &new, size, Weight::Medium, x1 - w, cy, color);
        return;
    };
    let old_s = tf!("{old} %", "{old}%");
    // Ziffern rechtsbündig ausrichten (gleiche Spaltenbreite je Stelle)
    let n = new.chars().count().max(old_s.chars().count());
    let pad = |s: &str| format!("{}{}", " ".repeat(n - s.chars().count()), s);
    let (a, b) = (pad(&old_s), pad(&new));
    let up = now > old; // steigt der Wert, rollt es nach oben
    let digit_w = text::measure("0", size, Weight::Medium);
    let space_w = text::measure(" ", size, Weight::Medium).max(digit_w * 0.3);
    let widths: Vec<f32> = b
        .chars()
        .map(|c| {
            if c == ' ' {
                space_w
            } else if c == '%' {
                text::measure("%", size, Weight::Medium)
            } else {
                digit_w
            }
        })
        .collect();
    let total: f32 = widths.iter().sum();
    let mut x = x1 - total;
    let line = size * 1.25;
    for ((ca, cb), w) in a.chars().zip(b.chars()).zip(widths) {
        if ca == cb {
            text::draw(pm, &cb.to_string(), size, Weight::Medium, x, cy, color);
        } else {
            // Spalte mit Versatz: Stelle k rollt etwas später (Kette wie beim Schloss)
            let q = p.clamp(0.0, 1.0);
            let dir = if up { -1.0 } else { 1.0 };
            for (ch, from, to) in [(ca, 0.0, dir), (cb, -dir, 0.0)] {
                if ch == ' ' {
                    continue;
                }
                let pos = from + (to - from) * q; // -1…1, 0 = Mitte
                let squish = 1.0 - 0.55 * pos.abs().min(1.0);
                let fade = 1.0 - 0.85 * pos.abs().min(1.0);
                draw_glyph_scaled(pm, ch, size, x, cy + pos * line, squish, with(color, fade));
            }
        }
        x += w;
    }
}

/// Einzelnes Zeichen, senkrecht um seine Mitte gestaucht
fn draw_glyph_scaled(pm: &mut Pixmap, ch: char, size: f32, x: f32, cy: f32, sy: f32, color: Color) {
    let w = (text::measure(&ch.to_string(), size, Weight::Medium).ceil() as u32 + 4).max(4);
    let h = (size * 1.6).ceil() as u32;
    let Some(mut tmp) = Pixmap::new(w, h) else { return };
    text::draw(&mut tmp, &ch.to_string(), size, Weight::Medium, 2.0, h as f32 / 2.0, color);
    let tf = Transform::from_translate(x - 2.0, cy).pre_scale(1.0, sy.max(0.05)).pre_translate(0.0, -(h as f32) / 2.0);
    pm.draw_pixmap(0, 0, tmp.as_ref(), &tiny_skia::PixmapPaint::default(), tf, None);
}

/// Regler; `max` > 1 heißt Verstärkung: Marke bei 100 %, Überstand in Warnfarbe.
#[allow(clippy::too_many_arguments)]
/// Kantenlänge des App-Icons vor dem Namen eines App-Reglers.
const APP_ICON: u32 = 16;

thread_local! {
    static APP_ICONS: std::cell::RefCell<std::collections::HashMap<(String, String), Pixmap>> = Default::default();
}

/// App-Icon (oder Ersatz-Icon im Nocta-Stil), je Name einmal geladen.
fn app_icon(icon: &str, label: &str) -> Pixmap {
    let key = (icon.to_string(), label.to_string());
    APP_ICONS.with(|c| c.borrow_mut().entry(key).or_insert_with(|| icons::for_app(icon, label, APP_ICON)).clone())
}

/// Regler mit Beschriftung, rollender Prozentzahl und Spur. `icon`: App-Icon vor der Beschriftung.
#[allow(clippy::too_many_arguments)]
fn slider(pm: &mut Pixmap, y0: f32, label: &str, icon: Option<&Pixmap>, level: f32, max: f32, dim: bool, motion: SliderMotion) {
    let t = tokens();
    let body = t.typography.size_body as f32;
    let mut lx = TRACK_X0;
    if let Some(ic) = icon {
        let p = tiny_skia::PixmapPaint { opacity: if dim { 0.45 } else { 1.0 }, ..Default::default() };
        pm.draw_pixmap(TRACK_X0 as i32, (y0 + 12.0 - APP_ICON as f32 / 2.0).round() as i32, ic.as_ref(), &p, Transform::identity(), None);
        lx += APP_ICON as f32 + 6.0;
    }
    text::draw(pm, label, body, Weight::Medium, lx, y0 + 12.0, t.color("text-secondary"));
    let now = (level * 100.0).round() as u32;
    let mut clip = tiny_skia::Mask::new(pm.width(), pm.height()).unwrap();
    if let Some(r) = tiny_skia::Rect::from_xywh(TRACK_X0, y0 + 2.0, TRACK_X1 - TRACK_X0, 20.0) {
        clip.fill_path(&tiny_skia::PathBuilder::from_rect(r), tiny_skia::FillRule::Winding, true, Transform::identity());
    }
    // Rollende Zahl nur innerhalb der Zeile (rausrollende Ziffern verschwinden am Rand)
    let mut row = Pixmap::new(pm.width(), pm.height()).unwrap();
    rolling_pct(&mut row, TRACK_X1, y0 + 12.0, now, motion.roll, body, t.color("text-tertiary"));
    pm.draw_pixmap(0, 0, row.as_ref(), &tiny_skia::PixmapPaint::default(), Transform::identity(), Some(&clip));
    let ty = track_y(y0);
    if let Some(track) = icons::rounded(TRACK_X0, ty - 3.0, TRACK_X1 - TRACK_X0, 6.0, 3.0) {
        pm.fill_path(&track, &paint(t.color("surface-sunken"), 0.7), tiny_skia::FillRule::Winding, Transform::identity(), None);
    }
    let max = max.max(1.0);
    let span = TRACK_X1 - TRACK_X0;
    let kx = TRACK_X0 + span * (level / max).clamp(0.0, 1.0);
    let full_x = TRACK_X0 + span / max;
    let fill = if dim { t.color("text-tertiary") } else { t.color("accent") };
    if let Some(f) = icons::rounded(TRACK_X0, ty - 3.0, (kx.min(full_x) - TRACK_X0).max(6.0), 6.0, 3.0) {
        pm.fill_path(&f, &paint(fill, 1.0), tiny_skia::FillRule::Winding, Transform::identity(), None);
    }
    if kx > full_x && !dim {
        if let Some(f) = icons::rounded(full_x - 3.0, ty - 3.0, kx - full_x + 3.0, 6.0, 3.0) {
            pm.fill_path(&f, &paint(t.color("warning"), 1.0), tiny_skia::FillRule::Winding, Transform::identity(), None);
        }
    }
    if max > 1.0 {
        if let Some(r) = icons::rounded(full_x - 0.75, ty - 7.0, 1.5, 14.0, 0.75) {
            pm.fill_path(&r, &paint(t.color("text-tertiary"), 1.0), tiny_skia::FillRule::Winding, Transform::identity(), None);
        }
    }
    // Knopf: kleine Glasperle mit Lichtkante; beim schnellen Ziehen in Zugrichtung gedehnt
    // (vorne läuft er voraus, hinten zieht er nach)
    let st = motion.stretch.clamp(-1.0, 1.0);
    let (rx, ry) = (9.0 + 7.0 * st.abs(), 9.0 - 2.0 * st.abs());
    let mut pb = tiny_skia::PathBuilder::new();
    if let Some(r) = tiny_skia::Rect::from_xywh(kx - rx + st * 3.0, ty - ry, 2.0 * rx, 2.0 * ry) {
        pb.push_oval(r);
    }
    if let Some(k) = pb.finish() {
        pm.fill_path(
            &k,
            &paint(Color { r: 0, g: 0, b: 0, a: 255 }, 0.25),
            tiny_skia::FillRule::Winding,
            Transform::from_translate(0.0, 1.5),
            None,
        );
        pm.fill_path(&k, &paint(t.color("text-primary"), 1.0), tiny_skia::FillRule::Winding, Transform::identity(), None);
        pm.stroke_path(&k, &paint(t.color("border-strong"), 1.0), &stroke(1.0), Transform::identity(), None);
    }
}

/// Bewegung einer Kachel unter dem Zeiger (jeweils 0…1)
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TileHover {
    /// Schweben
    pub lift: f32,
    /// Füllung, die im Halbkreis von unten einfliegt
    pub fill: f32,
    /// Zahnrad
    pub gear: f32,
}

/// Titel, Unterzeile, an/aus und ob das Netzwerkkabel statt der Funkwellen gezeigt wird
fn tile_text(s: &State, tile: Tile) -> (&'static str, String, bool, bool) {
    match tile {
        Tile::Wifi => {
            let Some(wifi) = &s.wifi else { return (tr("WLAN"), String::new(), false, false) };
            // Mit Kabel und ohne WLAN-Verbindung zeigt die Kachel das Kabel; der Schalter
            // bleibt WLAN (ohne WLAN-Gerät kein Fehlertext)
            let wired_only = wifi.wired && wifi.ssid.is_none();
            let title = match (wired_only, wifi.wifi_device) {
                (true, false) => tr("Ethernet"),
                (true, true) => tr("Netzwerk"),
                _ => tr("WLAN"),
            };
            let sub = if wifi.portal {
                tr("Anmeldung nötig").to_string()
            } else if wired_only && !wifi.wifi_device {
                tr("Verbunden").to_string()
            } else if wired_only {
                if wifi.enabled {
                    tf!("Kabel · WLAN an", "Cable · Wi-Fi on")
                } else {
                    tf!("Kabel · WLAN aus", "Cable · Wi-Fi off")
                }
            } else if !wifi.enabled {
                tr("Aus").to_string()
            } else {
                wifi.ssid.clone().unwrap_or_else(|| tr("Nicht verbunden").into())
            };
            (title, sub, wifi.enabled, wired_only)
        }
        Tile::Bluetooth => {
            let Some(bt) = &s.bluetooth else { return (tr("Bluetooth"), String::new(), false, false) };
            let sub = match (bt.enabled, bt.connected.as_slice()) {
                (false, _) => tr("Aus").to_string(),
                (true, []) => tr("An").to_string(),
                (true, [one]) => one.clone(),
                (true, many) => tf!("{} Geräte", "{} devices", many.len()),
            };
            (tr("Bluetooth"), sub, bt.enabled, false)
        }
    }
}

pub(crate) fn glyph_bluetooth(pm: &mut Pixmap, cx: f32, cy: f32, c: Color) {
    let mut pb = tiny_skia::PathBuilder::new();
    pb.move_to(cx - 5.0, cy - 4.5);
    pb.line_to(cx + 5.0, cy + 4.5);
    pb.line_to(cx, cy + 9.0);
    pb.line_to(cx, cy - 9.0);
    pb.line_to(cx + 5.0, cy - 4.5);
    pb.line_to(cx - 5.0, cy + 4.5);
    if let Some(p) = pb.finish() {
        pm.stroke_path(&p, &paint(c, 1.0), &stroke(1.75), Transform::identity(), None);
    }
}

/// Zahnrad: Ring mit acht Zähnen und Nabe
fn glyph_gear(pm: &mut Pixmap, cx: f32, cy: f32, turn: f32, c: Color) {
    let mut pb = tiny_skia::PathBuilder::new();
    pb.push_circle(cx, cy, 4.6);
    pb.push_circle(cx, cy, 1.7);
    for i in 0..8 {
        let a = (i as f32 + turn) * std::f32::consts::FRAC_PI_4;
        pb.move_to(cx + a.cos() * 4.8, cy + a.sin() * 4.8);
        pb.line_to(cx + a.cos() * 6.6, cy + a.sin() * 6.6);
    }
    if let Some(p) = pb.finish() {
        pm.stroke_path(&p, &paint(c, 1.0), &stroke(1.5), Transform::identity(), None);
    }
}

fn draw_tile(pm: &mut Pixmap, s: &State, tile: Tile, x0: f32, y0: f32, y1: f32, hover: TileHover) {
    let t = tokens();
    let body = t.typography.size_body as f32;
    let small = t.typography.size_caption as f32 + 1.0;
    let (title, sub, on, wired) = tile_text(s, tile);
    // Hover: die Kachel schwebt (hoch und leicht nach rechts, Schatten wächst), die
    // Farbe fliegt als Halbkreis von unten ein (DESIGN.md, Bewegungsprinzipien)
    let lift = hover.lift.clamp(0.0, 1.2);
    let (dx, dy) = (1.5 * lift, -3.0 * lift);
    let (x0, y0, y1) = (x0 + dx, y0 + dy, y1 + dy);
    if let Some(shadow) = icons::rounded(x0 - 1.0, y0 + 4.0 * lift + 1.0, TILE_W + 2.0, y1 - y0, t.radius("lg") as f32) {
        pm.fill_path(&shadow, &paint(t.color("belly"), 0.9 * lift), tiny_skia::FillRule::Winding, Transform::identity(), None);
    }
    if let Some(tile) = icons::rounded(x0, y0, TILE_W, y1 - y0, t.radius("lg") as f32) {
        let bg = if on { t.color("accent-subtle") } else { t.color("state-hover") };
        pm.fill_path(&tile, &paint(bg, 1.0), tiny_skia::FillRule::Winding, Transform::identity(), None);
        let f = hover.fill.clamp(0.0, 1.0);
        if f > 0.0 {
            let mut mask = tiny_skia::Mask::new(pm.width(), pm.height()).unwrap();
            mask.fill_path(&tile, tiny_skia::FillRule::Winding, true, Transform::identity());
            let (cx, cy) = (x0 + TILE_W / 2.0, y1);
            let r = f * (TILE_W / 2.0).hypot(y1 - y0) * 1.05;
            let mut pb = tiny_skia::PathBuilder::new();
            pb.push_circle(cx, cy, r.max(0.5));
            if let Some(c) = pb.finish() {
                let col = if on { t.color("accent") } else { t.color("sheen") };
                pm.fill_path(
                    &c,
                    &paint(col, if on { 0.22 } else { 0.55 }),
                    tiny_skia::FillRule::Winding,
                    Transform::identity(),
                    Some(&mask),
                );
            }
        }
        let edge = if on { with(t.color("accent"), 0.5 + 0.3 * lift.min(1.0)) } else { t.color("border") };
        pm.stroke_path(&tile, &paint(edge, 1.0), &stroke(1.0), Transform::identity(), None);
    }
    let ic = if on || wired { t.color("accent") } else { t.color("text-secondary") };
    let cy = (y0 + y1) / 2.0;
    match tile {
        Tile::Wifi if wired => glyph_ethernet(pm, 1.0, x0 + 24.0, cy, ic),
        Tile::Wifi => glyph_wifi(pm, 1.0, x0 + 24.0, cy - 2.0, ic),
        Tile::Bluetooth => glyph_bluetooth(pm, x0 + 24.0, cy, ic),
    }
    text::draw(pm, title, body, Weight::SemiBold, x0 + 46.0, y0 + 24.0, t.color("text-primary"));
    let sub = text::ellipsize(&sub, small, Weight::Medium, TILE_W - 56.0);
    text::draw(pm, &sub, small, Weight::Medium, x0 + 46.0, y0 + 42.0, t.color("text-secondary"));
    // Zahnrad oben rechts: hellt unter dem Zeiger auf und dreht sich ein Stück
    let g = hover.gear.clamp(0.0, 1.0);
    let (gx, gy) = (x0 + TILE_W - 18.0, y0 + 18.0);
    if let Some(r) = icons::rounded(gx - 12.0, gy - 12.0, 24.0, 24.0, 12.0).filter(|_| g > 0.0) {
        pm.fill_path(&r, &paint(t.color("state-hover"), g), tiny_skia::FillRule::Winding, Transform::identity(), None);
    }
    glyph_gear(pm, gx, gy, g, mix(t.color("text-tertiary"), t.color("text-primary"), g));
}

/// Inhalt des Kontrollzentrums (ARGB8888, Grund transparent – Glas vom Compositor).
/// Hover-Anteile (0..1, animiert in nocta-control) für die Flächen, die auf den Zeiger reagieren.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HoverAmount {
    /// Kacheln, Reihenfolge wie [`Tile`]
    pub tiles: [TileHover; 2],
    pub mute: f32,
    pub volume: SliderMotion,
    pub brightness: SliderMotion,
    /// Energieknopf unter dem Zeiger
    pub power: Option<usize>,
    /// App-Lautsprecher unter dem Zeiger
    pub app_mute: Option<usize>,
}

pub fn render(s: &State, hover: HoverAmount) -> Vec<u8> {
    let t = tokens();
    let (w, h) = (WIDTH, height(s));
    let mut pm = Pixmap::new(w as u32, h as u32).unwrap();
    let body = t.typography.size_body as f32;
    for (p, y0, y1) in parts(s) {
        match p {
            Part::Tiles => {
                for (tile, x0) in tiles(s) {
                    draw_tile(&mut pm, s, tile, x0, y0, y1, hover.tiles[tile as usize]);
                }
            }
            Part::Volume => {
                let v = s.volume.as_ref().unwrap();
                let c = mix(t.color("text-secondary"), t.color("text-primary"), hover.mute);
                glyph_speaker(&mut pm, 1.0, PAD + 2.0, track_y(y0), c, v.muted);
                let max = crate::audio::MAX_VOLUME;
                slider(
                    &mut pm,
                    y0,
                    if v.muted { tr("Lautstärke (stumm)") } else { tr("Lautstärke") },
                    None,
                    v.level.min(max),
                    max,
                    v.muted,
                    hover.volume,
                );
            }
            Part::App(i) => {
                let a = &s.apps[i];
                let hot = hover.app_mute == Some(i);
                let c = if hot { t.color("text-primary") } else { t.color("text-tertiary") };
                glyph_speaker(&mut pm, 1.0, PAD + 2.0, track_y(y0), c, a.muted);
                let label = text::ellipsize(&a.label, body, Weight::Medium, TRACK_X1 - TRACK_X0 - 60.0 - APP_ICON as f32 - 6.0);
                let max = crate::audio::MAX_VOLUME;
                let ic = app_icon(&a.icon, &a.label);
                slider(&mut pm, y0, &label, Some(&ic), a.level.min(max), max, a.muted, SliderMotion::default());
            }
            Part::Brightness => {
                glyph_sun(&mut pm, PAD + 11.0, track_y(y0), t.color("text-secondary"));
                slider(&mut pm, y0, tr("Helligkeit"), None, s.brightness.unwrap(), 1.0, false, hover.brightness);
            }
            Part::Battery => {
                let b = s.battery.as_ref().unwrap();
                let cy = (y0 + y1) / 2.0;
                // Akku-Glyphe mit Füllstand
                if let Some(r) = icons::rounded(PAD, cy - 6.0, 22.0, 12.0, 3.0) {
                    pm.stroke_path(&r, &paint(t.color("text-secondary"), 1.0), &stroke(1.5), Transform::identity(), None);
                }
                let fill = crate::bar::battery_color(b.percent, b.charging, t.color("accent"));
                if let Some(r) = icons::rounded(PAD + 2.5, cy - 3.5, 17.0 * b.percent as f32 / 100.0, 7.0, 1.5) {
                    pm.fill_path(&r, &paint(fill, 1.0), tiny_skia::FillRule::Winding, Transform::identity(), None);
                }
                text::draw(&mut pm, tr("Akku"), body, Weight::Medium, TRACK_X0, cy, t.color("text-secondary"));
                let val = tf!("{} %{}", "{}%{}", b.percent, if b.charging { tr(" · lädt") } else { "" });
                let vw = text::measure(&val, body, Weight::Medium);
                text::draw(&mut pm, &val, body, Weight::Medium, TRACK_X1 - vw, cy, t.color("text-primary"));
            }
            Part::Power => {
                let small = t.typography.size_caption as f32 + 1.0;
                for (i, (label, a)) in POWER.iter().enumerate() {
                    let label = tr(label);
                    let x0 = PAD + i as f32 * (power_w() + POWER_GAP);
                    let hot = hover.power == Some(i);
                    if let Some(r) = icons::rounded(x0, y0, power_w(), y1 - y0, t.radius("md") as f32) {
                        let bg = match (hot, a) {
                            (true, PowerAction::PowerOff) => with(t.color("danger"), 0.28),
                            (true, _) => t.color("state-hover"),
                            _ => with(t.color("state-hover"), 0.5),
                        };
                        pm.fill_path(&r, &paint(bg, 1.0), tiny_skia::FillRule::Winding, Transform::identity(), None);
                        pm.stroke_path(&r, &paint(t.color("border"), 1.0), &stroke(1.0), Transform::identity(), None);
                    }
                    let col = if hot { t.color("text-primary") } else { t.color("text-secondary") };
                    let gc = if hot && *a == PowerAction::PowerOff { t.color("danger") } else { col };
                    crate::pages::glyph_on(&mut pm, a.glyph(), x0 + power_w() / 2.0, y0 + 19.0, 1.0, gc);
                    // Wort unter dem Zeichen; zu lange Wörter (englisch, andere Sprachen) eine Stufe kleiner
                    let fs = if text::measure(label, small, Weight::SemiBold) > power_w() - 6.0 { small - 1.0 } else { small };
                    let label = crate::text::ellipsize(label, fs, Weight::SemiBold, power_w() - 4.0);
                    let lw = text::measure(&label, fs, Weight::SemiBold);
                    text::draw(&mut pm, &label, fs, Weight::SemiBold, x0 + (power_w() - lw) / 2.0, y1 - 15.0, col);
                }
            }
            Part::Empty => {
                let msg = tr("Keine Regler verfügbar");
                let mw = text::measure(msg, body, Weight::Medium);
                text::draw(&mut pm, msg, body, Weight::Medium, (w as f32 - mw) / 2.0, (y0 + y1) / 2.0 - 9.0, t.color("text-secondary"));
                let sub = tr("Kein Audio-, Helligkeits- oder Netzwerkdienst gefunden");
                let sw = text::measure(sub, t.typography.size_caption as f32, Weight::Medium);
                text::draw(
                    &mut pm,
                    sub,
                    t.typography.size_caption as f32,
                    Weight::Medium,
                    (w as f32 - sw) / 2.0,
                    (y0 + y1) / 2.0 + 10.0,
                    t.color("text-tertiary"),
                );
            }
        }
    }
    let mut out = pm.data().to_vec();
    for px in out.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    out
}

fn mix(a: Color, b: Color, k: f32) -> Color {
    let k = k.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * k).round() as u8;
    Color { r: l(a.r, b.r), g: l(a.g, b.g), b: l(a.b, b.b), a: l(a.a, b.a) }
}

fn with(c: Color, a: f32) -> Color {
    Color { a: (c.a as f32 * a).round() as u8, ..c }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wpctl_and_nmcli() {
        assert_eq!(parse_wpctl("Volume: 0.40\n"), Some(Volume { level: 0.4, muted: false }));
        assert_eq!(parse_wpctl("Volume: 0.15 [MUTED]"), Some(Volume { level: 0.15, muted: true }));
        assert_eq!(parse_wpctl("Fehler"), None);
        let w = parse_nmcli("enabled\n", "no:Nachbar\nyes:Zuhause\\:5G\n");
        assert_eq!(w, Wifi { enabled: true, ssid: Some("Zuhause:5G".into()), wired: false, wifi_device: true, portal: false });
        assert_eq!(parse_devices("ethernet:connected\nwifi:disconnected\nloopback:connected (externally)\n"), (true, true));
        assert_eq!(parse_devices("ethernet:unavailable\nloopback:connected (externally)\n"), (false, false));
        assert_eq!(parse_nmcli("disabled", "yes:X").ssid, None);
    }

    #[test]
    fn tiles_tell_what_is_connected() {
        let wifi = parse_nmcli("enabled:portal\n", "yes:Schulnetz\n");
        assert!(wifi.portal);
        let bt = |enabled, names: &[&str]| crate::bluetooth::Status { enabled, connected: names.iter().map(|n| n.to_string()).collect() };
        let state = |b| State { wifi: Some(wifi.clone()), bluetooth: Some(b), ..Default::default() };
        assert_eq!(tile_text(&state(bt(true, &[])), Tile::Wifi).1, "Anmeldung nötig");
        assert_eq!(tile_text(&state(bt(false, &[])), Tile::Bluetooth).1, "Aus");
        assert_eq!(tile_text(&state(bt(true, &["Maus"])), Tile::Bluetooth).1, "Maus");
        assert_eq!(tile_text(&state(bt(true, &["Maus", "Ohren"])), Tile::Bluetooth).1, "2 Geräte");
    }

    #[test]
    fn reads_sysfs_backlight_and_battery() {
        let root = std::env::temp_dir().join(format!("nocta-ctl-{}", std::process::id()));
        let bl = root.join("sys/class/backlight/intel_backlight");
        let bat = root.join("sys/class/power_supply/BAT0");
        let ac = root.join("sys/class/power_supply/AC");
        for d in [&bl, &bat, &ac] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(bl.join("brightness"), "300\n").unwrap();
        std::fs::write(bl.join("max_brightness"), "1200\n").unwrap();
        std::fs::write(bat.join("type"), "Battery\n").unwrap();
        std::fs::write(bat.join("capacity"), "82\n").unwrap();
        std::fs::write(bat.join("status"), "Charging\n").unwrap();
        std::fs::write(ac.join("type"), "Mains\n").unwrap();
        // Akku einer Maus: kein eingebauter, obwohl er in der Liste davor steht
        let mouse = root.join("sys/class/power_supply/A_hidpp_battery_0");
        std::fs::create_dir_all(&mouse).unwrap();
        for (f, v) in [("type", "Battery"), ("scope", "Device"), ("capacity", "55")] {
            std::fs::write(mouse.join(f), v).unwrap();
        }
        assert_eq!(read_backlight(&root), Some(0.25));
        assert_eq!(read_battery(&root), Some(Battery { percent: 82, charging: true }));
        assert_eq!(read_backlight(Path::new("/gibts/nicht")), None);
        // Ohne logind direkt schreiben; nie ganz dunkel, ohne Gerät ein Fehler
        assert!(set_backlight(&root, None, 0.5));
        assert_eq!(read_backlight(&root), Some(0.5));
        assert!(set_backlight(&root, None, 0.0));
        assert_eq!(read_num(&bl.join("brightness")), Some(24.0));
        assert!(!set_backlight(Path::new("/gibts/nicht"), None, 0.5));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn missing_backends_mean_missing_controls() {
        let empty = State::default();
        assert_eq!(parts(&empty).len(), 2, "nur der Hinweis und die Energieknöpfe");
        assert!(hit(&empty, 100.0, 40.0).is_none());
        let full = State {
            volume: Some(Volume { level: 0.5, muted: false }),
            apps: vec![AppVolume { id: 52, label: "Firefox".into(), icon: "firefox".into(), level: 1.3, muted: false }],
            brightness: Some(0.3),
            bluetooth: Some(crate::bluetooth::Status { enabled: true, connected: vec!["MX Master 4".into()] }),
            wifi: Some(Wifi { enabled: true, ssid: Some("Zuhause".into()), wired: false, wifi_device: true, portal: false }),
            battery: Some(Battery { percent: 50, charging: false }),
        };
        assert!(height(&full) > height(&empty));
        let p = parts(&full);
        let vol = p.iter().find(|x| x.0 == Part::Volume).unwrap();
        assert_eq!(hit(&full, TRACK_X1, track_y(vol.1)), Some(Hit::Volume(crate::audio::MAX_VOLUME)));
        // Raste: zwei Drittel der Spur sind 100 %, knapp daneben rastet ebenfalls ein
        let two_thirds = TRACK_X0 + (TRACK_X1 - TRACK_X0) / crate::audio::MAX_VOLUME;
        assert_eq!(hit(&full, two_thirds + 4.0, track_y(vol.1)), Some(Hit::Volume(1.0)));
        // App-Regler unter der Gesamtlautstärke, Lautsprecher links schaltet stumm
        let app = p.iter().find(|x| x.0 == Part::App(0)).unwrap();
        assert!(app.1 > vol.1);
        assert_eq!(hit(&full, PAD + 5.0, track_y(app.1)), Some(Hit::AppMute(0)));
        assert!(matches!(hit(&full, TRACK_X0 + 10.0, track_y(app.1)), Some(Hit::AppVolume(0, l)) if l < 0.2));
        assert_eq!(hit(&full, PAD + 5.0, track_y(vol.1)), Some(Hit::Mute));
        assert_eq!(hit(&full, PAD + 10.0, PAD + 10.0), Some(Hit::Tile(Tile::Wifi)));
        assert_eq!(hit(&full, PAD + TILE_W - 18.0, PAD + 18.0), Some(Hit::TileSettings(Tile::Wifi)), "Zahnrad");
        assert_eq!(hit(&full, PAD + TILE_W - 18.0, PAD + 50.0), Some(Hit::Tile(Tile::Wifi)), "unter dem Zahnrad schaltet die Kachel");
        assert_eq!(hit(&full, PAD + TILE_W + TILE_GAP / 2.0, PAD + 10.0), None, "Lücke zwischen den Kacheln");
        let right = WIDTH as f32 - PAD;
        assert_eq!(hit(&full, right - 100.0, PAD + 10.0), Some(Hit::Tile(Tile::Bluetooth)));
        assert_eq!(hit(&full, right - 18.0, PAD + 18.0), Some(Hit::TileSettings(Tile::Bluetooth)));
        // Ohne WLAN rückt Bluetooth nach links, ohne Adapter gibt es keine Kachel
        let only_bt = State { wifi: None, ..full.clone() };
        assert_eq!(hit(&only_bt, PAD + 10.0, PAD + 10.0), Some(Hit::Tile(Tile::Bluetooth)));
        assert_eq!(tiles(&State { bluetooth: None, ..full.clone() }), [(Tile::Wifi, PAD)]);
        // Energieknöpfe ganz unten, auch ohne andere Regler
        let py = height(&full) as f32 - PAD - POWER_H / 2.0;
        assert_eq!(hit(&full, PAD + 2.0, py), Some(Hit::Power(0)));
        assert_eq!(hit(&full, WIDTH as f32 - PAD - 2.0, py), Some(Hit::Power(3)));
        assert_eq!(hit(&full, PAD + power_w() + POWER_GAP / 2.0, py), None, "Lücke zwischen Knöpfen");
        let empty = State::default();
        assert_eq!(hit(&empty, PAD + 2.0, height(&empty) as f32 - PAD - 4.0), Some(Hit::Power(0)));
        let img = render(&full, HoverAmount::default());
        assert_eq!(img.len(), (WIDTH * height(&full) * 4) as usize);
        assert_eq!(img[3], 0, "Grund transparent");
    }
}
