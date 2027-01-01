//! Systemleiste: schwebende Glasleiste oben, frei belegbar mit Bausteinen in drei Bereichen
//! (links, Mitte, rechts). Belegung in `~/.config/nocta/panel`, änderbar über Rechtsklick auf
//! die Leiste und in den Einstellungen. Ein Baustein ohne Backend (kein Akku, kein `nmcli`)
//! nimmt keinen Platz ein, statt etwas vorzutäuschen.

use crate::canvas::{Canvas, Rect};
use crate::control::{Battery, Volume, Wifi};
use crate::devices::{Device, Kind};
use crate::text::{self, Weight};
use nocta_design::{tokens, Color};
use nocta_i18n::{tf, tr};
use tiny_skia::Transform;

/// Abstand der schwebenden Leiste zum Bildschirmrand (oben, links, rechts).
pub fn margin() -> i32 {
    tokens().spacing("sm") as i32
}

/// Höhe der Glasleiste selbst.
pub fn height() -> i32 {
    tokens().panel.height as i32
}

// ---- Bausteine und Belegung ---------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Widget {
    Title,
    Clock,
    Date,
    Wifi,
    Volume,
    Battery,
    Cpu,
    /// Auslastung der Grafikkarte (`gpu.rs`)
    Gpu,
    /// Temperatur des Prozessors (`heat.rs`)
    CpuTemp,
    Media,
    Power,
    Tray,
    /// Lebendige Insel mit Medien, Timer, Rechner … (`island.rs`)
    Island,
    /// Akkus verbundener Geräte
    Devices,
    /// Lauftext mit den Terminen von heute
    Agenda,
    /// Bildschirmfoto mit Finger oder Stift, nur im umgeklappten Laptop (D-177)
    Shot,
    Separator,
}

impl Widget {
    pub const ALL: [Widget; 17] = [
        Widget::Title,
        Widget::Island,
        Widget::Clock,
        Widget::Date,
        Widget::Tray,
        Widget::Wifi,
        Widget::Volume,
        Widget::Battery,
        Widget::Devices,
        Widget::Agenda,
        Widget::Shot,
        Widget::Cpu,
        Widget::CpuTemp,
        Widget::Gpu,
        Widget::Media,
        Widget::Power,
        Widget::Separator,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Widget::Title => "title",
            Widget::Clock => "clock",
            Widget::Date => "date",
            Widget::Wifi => "wifi",
            Widget::Volume => "volume",
            Widget::Battery => "battery",
            Widget::Cpu => "cpu",
            Widget::Gpu => "gpu",
            Widget::CpuTemp => "cputemp",
            Widget::Media => "media",
            Widget::Power => "power",
            Widget::Tray => "tray",
            Widget::Island => "island",
            Widget::Devices => "devices",
            Widget::Agenda => "agenda",
            Widget::Shot => "shot",
            Widget::Separator => "sep",
        }
    }

    /// Anzeigename (Menü, Einstellungen)
    pub fn name(self) -> &'static str {
        match self {
            Widget::Title => tr("Aktives Fenster"),
            Widget::Clock => tr("Uhrzeit"),
            Widget::Date => tr("Datum"),
            Widget::Wifi => tr("WLAN"),
            Widget::Volume => tr("Lautstärke"),
            Widget::Battery => tr("Eingebauter Akku"),
            Widget::Cpu => tr("CPU und RAM"),
            Widget::Gpu => tr("GPU"),
            Widget::CpuTemp => tr("CPU-Temperatur"),
            Widget::Media => tr("Medien"),
            Widget::Power => tr("Ein/Aus"),
            Widget::Tray => tr("Statussymbole"),
            Widget::Island => tr("Insel"),
            Widget::Devices => tr("Akkus verbundener Geräte"),
            Widget::Agenda => tr("Kalender-Lauftext"),
            Widget::Shot => tr("Bildschirmfoto"),
            Widget::Separator => tr("Trennstrich"),
        }
    }

    pub fn from_id(s: &str) -> Option<Widget> {
        // Früher trugen Trennstriche eine Nummer („sep1“ bis „sep8“)
        let s = if s.starts_with("sep") { "sep" } else { s };
        Widget::ALL.into_iter().find(|w| w.id() == s)
    }
}

impl Widget {
    /// Bekommt beim Überfahren die Hover-Pille
    pub fn clickable(self) -> bool {
        !matches!(self, Widget::Title | Widget::Island | Widget::Separator)
    }

    /// Nur einmal je Leiste möglich: Die Insel lebt auf einer eigenen Fläche. Alle anderen gibt es beliebig oft.
    pub fn unique(self) -> bool {
        self == Widget::Island
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Left,
    Center,
    Right,
}

impl Section {
    pub const ALL: [Section; 3] = [Section::Left, Section::Center, Section::Right];
    pub fn id(self) -> &'static str {
        match self {
            Section::Left => "left",
            Section::Center => "center",
            Section::Right => "right",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Section::Left => tr("links"),
            Section::Center => tr("in die Mitte"),
            Section::Right => tr("rechts"),
        }
    }
}

/// Bereich und Nummer darin
pub type Place = (Section, usize);

/// Belegung der drei Bereiche (Reihenfolge von links nach rechts)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub left: Vec<Widget>,
    pub center: Vec<Widget>,
    pub right: Vec<Widget>,
    /// Leiste versteckt sich und klappt am oberen Bildschirmrand aus
    pub autohide: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            left: vec![Widget::Title],
            center: vec![Widget::Clock, Widget::Island],
            right: vec![
                Widget::Shot,
                Widget::Tray,
                Widget::Wifi,
                Widget::Volume,
                Widget::Devices,
                Widget::Battery,
                Widget::Separator,
                Widget::Date,
            ],
            autohide: false,
        }
    }
}

impl Config {
    pub fn section(&self, s: Section) -> &Vec<Widget> {
        match s {
            Section::Left => &self.left,
            Section::Center => &self.center,
            Section::Right => &self.right,
        }
    }
    pub fn section_mut(&mut self, s: Section) -> &mut Vec<Widget> {
        match s {
            Section::Left => &mut self.left,
            Section::Center => &mut self.center,
            Section::Right => &mut self.right,
        }
    }
    pub fn find(&self, w: Widget) -> Option<(Section, usize)> {
        Section::ALL.into_iter().find_map(|s| self.section(s).iter().position(|x| *x == w).map(|i| (s, i)))
    }
    /// Alle Vorkommen entfernen
    pub fn remove(&mut self, w: Widget) {
        for s in Section::ALL {
            self.section_mut(s).retain(|x| *x != w);
        }
    }
    /// Baustein an Stelle `index` (begrenzt) in `section` dazusetzen; einen einmaligen vorher wegnehmen
    pub fn place(&mut self, w: Widget, section: Section, index: usize) {
        if w.unique() {
            self.remove(w);
        }
        let v = self.section_mut(section);
        v.insert(index.min(v.len()), w);
    }
    /// Baustein an einer Stelle herausnehmen
    pub fn take(&mut self, (s, i): Place) -> Option<Widget> {
        (i < self.section(s).len()).then(|| self.section_mut(s).remove(i))
    }
    /// Baustein von `from` an die Stelle `index` in `to`, gezählt ohne ihn selbst
    pub fn shift(&mut self, from: Place, to: Section, index: usize) {
        if let Some(w) = self.take(from) {
            self.place(w, to, index);
        }
    }
    /// Was sich dazulegen lässt: alles, nur Einmaliges nicht doppelt
    pub fn offers(&self) -> Vec<Widget> {
        Widget::ALL.into_iter().filter(|w| !w.unique() || self.find(*w).is_none()).collect()
    }

    /// `left=title` / `center=clock` / `right=wifi,volume,battery,date`; Unbekanntes wird übergangen.
    /// Fehlt eine Zeile ganz, gilt dort der Standard (ältere Dateien bleiben gültig). Dateien ohne
    /// `v=2` stammen aus der Zeit vor Insel und Geräte-Akkus, solche mit `v=2` aus der vor dem
    /// Bildschirmfoto, solche mit `v=3` aus der vor der GPU,
    /// solche mit `v=4` aus der vor der CPU-Temperatur: Sie bekommen das Fehlende einmal dazu.
    pub fn parse(s: &str) -> Config {
        let mut c = Config::default();
        let version = s.lines().find_map(|l| l.trim().strip_prefix("v=")?.parse::<u32>().ok()).unwrap_or(1);
        // Erst leeren, sonst gilt ein nach links gezogener Baustein als rechts (Standard) schon vergeben
        for sec in Section::ALL {
            if s.lines().any(|l| l.split_once('=').is_some_and(|(k, _)| k.trim() == sec.id())) {
                c.section_mut(sec).clear();
            }
        }
        for line in s.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            if k.trim() == "autohide" {
                c.autohide = v.trim() == "on";
            }
            let Some(sec) = Section::ALL.into_iter().find(|x| x.id() == k.trim()) else { continue };
            let list: Vec<Widget> = v.split(',').filter_map(|x| Widget::from_id(x.trim())).collect();
            for w in list {
                if !w.unique() || c.find(w).is_none() {
                    c.section_mut(sec).push(w);
                }
            }
        }
        if version < 2 && c.find(Widget::Island).is_none() {
            c.center.push(Widget::Island);
        }
        if version < 2 && c.find(Widget::Devices).is_none() {
            let (s, i) = c.find(Widget::Battery).unwrap_or((Section::Right, 0));
            c.place(Widget::Devices, s, i);
        }
        if version < 3 && c.find(Widget::Shot).is_none() {
            c.place(Widget::Shot, Section::Right, 0);
        }
        // Wer CPU und RAM zeigt, will die GPU daneben
        if let Some((s, i)) = c.find(Widget::Cpu).filter(|_| version < 4 && c.find(Widget::Gpu).is_none()) {
            c.place(Widget::Gpu, s, i + 1);
        }
        // … und die Temperatur direkt dahinter
        if let Some((s, i)) = c.find(Widget::Cpu).filter(|_| version < 5 && c.find(Widget::CpuTemp).is_none()) {
            c.place(Widget::CpuTemp, s, i + 1);
        }
        c
    }

    pub fn format(&self) -> String {
        let head = std::iter::once(format!("v=5\nautohide={}\n", if self.autohide { "on" } else { "off" }));
        head.chain(
            Section::ALL
                .into_iter()
                .map(|s| format!("{}={}\n", s.id(), self.section(s).iter().map(|w| w.id()).collect::<Vec<_>>().join(","))),
        )
        .collect()
    }

    pub fn path() -> Option<std::path::PathBuf> {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".config")))
            .map(|d| d.join("nocta/panel"))
    }

    pub fn load() -> Config {
        Config::path().and_then(|p| std::fs::read_to_string(p).ok()).map(|s| Config::parse(&s)).unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(p) = Config::path() else { return Ok(()) };
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(p, self.format())
    }
}

// ---- Inhalt -------------------------------------------------------------------------------------

/// Auslastung: CPU in Prozent (seit der letzten Messung), Arbeitsspeicher belegt/gesamt in kB
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Load {
    pub cpu: u32,
    pub mem_used_kb: u64,
    pub mem_total_kb: u64,
}

/// Wiedergabe eines MPRIS-Players
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Media {
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Model {
    /// Titel des fokussierten Fensters (leer: keines).
    pub title: String,
    pub time: String,
    pub date: String,
    pub wifi: Option<Wifi>,
    pub volume: Option<Volume>,
    pub battery: Option<Battery>,
    pub load: Option<Load>,
    /// Auslastung der Grafikkarte in Prozent
    pub gpu: Option<u32>,
    /// Temperatur des Prozessors in °C
    pub cpu_temp: Option<i32>,
    pub media: Option<Media>,
    /// Statussymbole fremder Apps: RGBA (vormultipliziert) in TRAY_PX×TRAY_PX
    pub tray: Vec<Vec<u8>>,
    /// Platz, den die Insel gerade braucht (0: keine)
    pub island: f32,
    pub devices: Vec<Device>,
    pub agenda: Option<Ticker>,
    /// Laptop ist umgeklappt: Bildschirmfoto anbieten
    pub folded: bool,
}

/// Lauftext: Termine laufen, eine Meldung („Heute keine Termine“) steht still
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Ticker {
    pub text: String,
    pub scroll: bool,
}

/// Breite des Lauftexts, Lücke bis zur Wiederholung und Tempo in px je Sekunde
const TICKER_W: f32 = 230.0;
/// Schmaler wird er nicht, auch wenn links kaum Platz ist
const TICKER_MIN: f32 = 70.0;
const TICKER_GAP: f32 = 56.0;
pub const TICKER_SPEED: f32 = 30.0;

/// Farbe eines Akkustands: rot ab 10 %, gelb ab 25 % abwärts, grün beim Laden, sonst `normal`
pub fn battery_color(percent: u32, charging: bool, normal: Color) -> Color {
    let t = tokens();
    match percent {
        _ if charging => t.color("success"),
        0..=crate::power::CRITICAL => t.color("danger"),
        ..=crate::power::LOW => t.color("warning"),
        _ => normal,
    }
}

/// Farbe der Prozessortemperatur: gelb ab 85 °C, rot ab 95 °C (dort bremsen sich viele Prozessoren), sonst `normal`
pub fn heat_color(celsius: i32, normal: Color) -> Color {
    match celsius {
        95.. => tokens().color("danger"),
        85.. => tokens().color("warning"),
        _ => normal,
    }
}

/// Kantenlänge eines Statussymbols
pub const TRAY_PX: u32 = 18;
const TRAY_GAP: f32 = 8.0;

/// Welches Statussymbol liegt unter x (innerhalb des Tray-Bausteins)?
pub fn tray_index(slot: &Slot, n: usize, x: f64) -> Option<usize> {
    let rel = x - slot.x0 as f64 + TRAY_GAP as f64 / 2.0;
    let i = (rel / (TRAY_PX as f64 + TRAY_GAP as f64)).floor();
    (i >= 0.0 && (i as usize) < n).then_some(i as usize)
}

const WEEKDAYS: [&str; 7] = ["Mo.", "Di.", "Mi.", "Do.", "Fr.", "Sa.", "So."];
const MONTHS: [&str; 12] = ["Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sept.", "Okt.", "Nov.", "Dez."];

/// Uhrzeit und Datum auf Deutsch, z. B. („15:04“, „Do. 17. Dez.“).
pub fn clock<T: chrono::Datelike + chrono::Timelike>(now: &T) -> (String, String) {
    (format!("{:02}:{:02}", now.hour(), now.minute()), {
        let (day, month) = (tr(WEEKDAYS[now.weekday().num_days_from_monday() as usize]), tr(MONTHS[now.month0() as usize]));
        tf!("{day} {}. {month}", "{day} {} {month}", now.day())
    })
}

/// `/proc/stat`-Zeile „cpu …“ → (aktiv, gesamt) in Ticks
pub fn parse_stat(s: &str) -> Option<(u64, u64)> {
    let v: Vec<u64> = s.lines().next()?.strip_prefix("cpu ")?.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    if v.len() < 4 {
        return None;
    }
    let total: u64 = v.iter().take(8).sum();
    let idle = v[3] + v.get(4).copied().unwrap_or(0);
    Some((total - idle, total))
}

/// `/proc/meminfo` → (belegt, gesamt) in kB (belegt = gesamt − verfügbar)
pub fn parse_mem(s: &str) -> Option<(u64, u64)> {
    let get = |k: &str| s.lines().find_map(|l| l.strip_prefix(k))?.split_whitespace().next()?.parse::<u64>().ok();
    let (total, avail) = (get("MemTotal:")?, get("MemAvailable:")?);
    Some((total.saturating_sub(avail), total))
}

// ---- Anordnung ----------------------------------------------------------------------------------

/// Ein Baustein auf der Leiste: Bereich in x (logisch) für Zeichnen und Treffer
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub widget: Widget,
    pub section: Section,
    /// Nummer im Bereich (`Config::section`)
    pub index: usize,
    pub x0: f32,
    pub x1: f32,
    /// Beim Bearbeiten: hat gerade nichts zu zeigen, nur sein Name steht da
    pub ghost: bool,
}

impl Slot {
    pub fn place(&self) -> Place {
        (self.section, self.index)
    }
    /// Mitte des × beim Bearbeiten
    pub fn badge(&self) -> (f32, f32) {
        (self.x1 + BADGE - 1.0, BADGE + 1.0)
    }
    pub fn on_badge(&self, x: f64, y: f64) -> bool {
        let (bx, by) = self.badge();
        (x as f32 - bx).hypot(y as f32 - by) <= BADGE + 2.0
    }
}

/// Halbmesser des ×
const BADGE: f32 = 6.0;

const TITLE_MAX: f32 = 420.0;
const MEDIA_MAX: f32 = 240.0;

fn body() -> f32 {
    tokens().typography.size_body as f32
}

fn title_label(m: &Model) -> String {
    if m.title.is_empty() {
        "Nocta".into()
    } else {
        m.title.clone()
    }
}

fn media_label(md: &Media) -> String {
    if md.artist.is_empty() {
        md.title.clone()
    } else {
        format!("{} – {}", md.title, md.artist)
    }
}

/// Natürliche Breite; 0 = nichts anzuzeigen (kein Backend)
fn natural(w: Widget, m: &Model) -> f32 {
    let size = body();
    let gap = tokens().spacing("sm") as f32;
    match w {
        Widget::Title => (14.0 + text::measure(&title_label(m), size, Weight::SemiBold)).min(TITLE_MAX),
        Widget::Clock => text::measure(&m.time, size, Weight::SemiBold),
        Widget::Date => text::measure(&m.date, size, Weight::Medium),
        Widget::Wifi => m.wifi.as_ref().map_or(0.0, |_| 20.0),
        Widget::Volume => m.volume.as_ref().map_or(0.0, |_| 22.0),
        Widget::Battery => {
            m.battery.as_ref().map_or(0.0, |b| 24.0 + gap / 2.0 + text::measure(&tf!("{} %", "{}%", b.percent), size, Weight::Medium))
        }
        Widget::Cpu => m.load.as_ref().map_or(0.0, |l| text::measure(&load_text(l), size, Weight::Medium)),
        Widget::Gpu => m.gpu.map_or(0.0, |g| text::measure(&gpu_text(g), size, Weight::Medium)),
        Widget::CpuTemp => m.cpu_temp.map_or(0.0, |c| text::measure(&temp_text(c), size, Weight::Medium)),
        Widget::Media => {
            m.media.as_ref().map_or(0.0, |md| (16.0 + gap + text::measure(&media_label(md), size, Weight::Medium)).min(MEDIA_MAX))
        }
        Widget::Power => 16.0,
        Widget::Tray => {
            let n = m.tray.len() as f32;
            if n == 0.0 {
                0.0
            } else {
                n * TRAY_PX as f32 + (n - 1.0) * TRAY_GAP
            }
        }
        Widget::Island => m.island,
        Widget::Devices => {
            m.devices.iter().map(|d| device_width(d) + DEVICE_GAP).sum::<f32>() - if m.devices.is_empty() { 0.0 } else { DEVICE_GAP }
        }
        Widget::Agenda => m.agenda.as_ref().map_or(0.0, |a| 22.0 + text::measure(&a.text, size, Weight::Medium).min(TICKER_W)),
        Widget::Shot if m.folded => 20.0,
        Widget::Shot => 0.0,
        Widget::Separator => 2.0,
    }
}

const DEVICE_GAP: f32 = 12.0;

/// Gerätesymbol, Batterie, Prozent
fn device_width(d: &Device) -> f32 {
    18.0 + 24.0 + 4.0 + text::measure(&tf!("{} %", "{}%", d.percent), body(), Weight::Medium)
}

fn load_text(l: &Load) -> String {
    let pct = if l.mem_total_kb > 0 { l.mem_used_kb as f64 / l.mem_total_kb as f64 * 100.0 } else { 0.0 };
    tf!("CPU {} %  RAM {} %", "CPU {}%  RAM {}%", l.cpu, pct.round() as u32)
}

fn gpu_text(percent: u32) -> String {
    tf!("GPU {} %", "GPU {}%", percent)
}

fn temp_text(celsius: i32) -> String {
    // Mit „CPU“ davor: Hinter „RAM 3 %“ wäre eine nackte Gradzahl mehrdeutig
    format!("CPU {celsius} °C")
}

/// Ein Baustein vor dem Anordnen: was, Nummer im Bereich, Breite, nur Name
type Part = (Widget, usize, f32, bool);

/// Trennstriche ohne Nachbarn fallen weg (am Rand oder doppelt, weil ein Baustein gerade leer ist)
fn tidy(v: Vec<Part>) -> Vec<Part> {
    let sep = |w: &Part| w.0 == Widget::Separator;
    let mut out: Vec<Part> = Vec::new();
    for x in v {
        if !(sep(&x) && out.last().is_none_or(sep)) {
            out.push(x);
        }
    }
    if out.last().is_some_and(sep) {
        out.pop();
    }
    out
}

/// Bausteine anordnen. Die Mitte bleibt mittig, solange Platz ist; links und rechts wachsen vom Rand nach innen.
/// Wird es eng, geben Fenstertitel und Lauftext nach, dann fallen die innersten Bausteine des vollsten Bereichs weg.
pub fn layout(w: i32, cfg: &Config, m: &Model) -> Vec<Slot> {
    arrange(w, cfg, m, false)
}

/// Anordnung beim Bearbeiten: Auch was gerade nichts zu zeigen hat, ist mit seinem Namen da
pub fn edit_layout(w: i32, cfg: &Config, m: &Model) -> Vec<Slot> {
    arrange(w, cfg, m, true)
}

fn arrange(w: i32, cfg: &Config, m: &Model, edit: bool) -> Vec<Slot> {
    let t = tokens();
    let pad = t.spacing("lg") as f32;
    let gap = t.spacing("md") as f32 + if edit { 14.0 } else { 4.0 };
    let wf = w as f32;
    let parts = |s: Section| -> Vec<Part> {
        let all = cfg.section(s).iter().enumerate().map(|(i, x)| match natural(*x, m) {
            n if n <= 0.0 && edit => (*x, i, text::measure(x.name(), body(), Weight::Medium), true),
            n => (*x, i, n, false),
        });
        let v: Vec<Part> = all.filter(|p| p.2 > 0.0).collect();
        if edit {
            v
        } else {
            tidy(v)
        }
    };
    // So schmal darf ein Baustein links werden
    let least = |p: &Part| match p.0 {
        // Beim Bearbeiten bleibt genug zum Greifen
        Widget::Title if edit => p.2.min(30.0),
        Widget::Title => 0.0,
        Widget::Agenda if !p.3 => p.2.min(TICKER_MIN),
        _ => p.2,
    };
    let gaps = |v: &[Part]| gap * v.len().saturating_sub(1) as f32;
    let row = |v: &[Part]| v.iter().map(|p| p.2).sum::<f32>() + gaps(v);
    let (mut l, mut c, mut r) = (parts(Section::Left), parts(Section::Center), parts(Section::Right));
    loop {
        let (lw, cw, rw) = (l.iter().map(least).sum::<f32>() + gaps(&l), row(&c), row(&r));
        let between = |v: &[Part], g: f32| if v.is_empty() { 0.0 } else { g };
        if lw + between(&l, 2.0 * gap) + cw + between(&c, gap) + rw <= wf - 2.0 * pad {
            break;
        }
        // Die Insel bleibt: Sie hat ihre eigene Fläche und soll nicht springen
        let spare = c.iter().rposition(|p| p.0 != Widget::Island);
        if lw >= cw.max(rw) && !l.is_empty() {
            l.pop();
        } else if let Some(k) = spare.filter(|_| cw >= rw) {
            c.remove(k);
        } else if !r.is_empty() {
            r.remove(0);
        } else if l.pop().is_none() {
            break;
        }
    }
    let lmin = l.iter().map(least).sum::<f32>() + gaps(&l);
    let cw = row(&c);
    // Mittig, bis es eng wird: Dann weicht die Mitte nach links aus (mehrere Pillen der Insel) oder nach rechts
    let right = wf - pad - row(&r);
    let cx0 = if r.is_empty() { (wf - cw) / 2.0 } else { ((wf - cw) / 2.0).min(right - gap - cw) };
    let cx0 = cx0.max(pad + if l.is_empty() { 0.0 } else { lmin + 2.0 * gap });
    let mut out = Vec::new();
    let put = |v: &[Part], section: Section, mut x: f32, out: &mut Vec<Slot>| {
        for (widget, index, n, ghost) in v {
            out.push(Slot { widget: *widget, section, index: *index, x0: x, x1: x + n, ghost: *ghost });
            x += n + gap;
        }
    };
    put(&c, Section::Center, cx0, &mut out);
    put(&r, Section::Right, right, &mut out);
    // Links: Titel schrumpft, damit er vor der Mitte (bzw. vor rechts, wenn die Mitte leer ist) endet
    let limit = if c.is_empty() { right - gap } else { cx0 - gap * 2.0 };
    let fixed: f32 = l.iter().filter(|p| p.0 != Widget::Title).map(|p| p.2).sum::<f32>() + gaps(&l);
    // Mehrere Titel teilen sich den Platz
    let titles = l.iter().filter(|p| p.0 == Widget::Title).count().max(1) as f32;
    let room = ((limit - pad - fixed) / titles).max(0.0);
    // Reicht das nicht, gibt der Lauftext nach; er läuft auch durch ein schmales Fenster
    let tickers = l.iter().filter(|p| p.0 == Widget::Agenda && !p.3).count().max(1) as f32;
    let over = ((fixed - (limit - pad)) / tickers).max(0.0);
    for p in &mut l {
        p.2 = match p.0 {
            Widget::Title => p.2.min(room.max(least(p))),
            Widget::Agenda if !p.3 => (p.2 - over).max(least(p)),
            _ => p.2,
        };
    }
    put(&l, Section::Left, pad, &mut out);
    out
}

/// Wohin ein Baustein kommt, den der Zeiger bei `x` loslässt. `cfg` ist die Belegung ohne ihn.
pub fn drop_at(w: i32, cfg: &Config, m: &Model, x: f32) -> Place {
    let slots = edit_layout(w, cfg, m);
    let pad = tokens().spacing("lg") as f32;
    let mut spots: Vec<(f32, Place)> = Vec::new();
    for sec in Section::ALL {
        let own: Vec<&Slot> = slots.iter().filter(|s| s.section == sec).collect();
        match (own.first(), own.last()) {
            (Some(first), Some(last)) => {
                spots.push((first.x0, first.place()));
                spots.extend(own.windows(2).map(|p| ((p[0].x1 + p[1].x0) / 2.0, p[1].place())));
                spots.push((last.x1, (sec, last.index + 1)));
            }
            _ => {
                let at = [pad, w as f32 / 2.0, w as f32 - pad][sec as usize];
                spots.push((at, (sec, 0)));
            }
        }
    }
    spots.into_iter().min_by(|a, b| (a.0 - x).abs().total_cmp(&(b.0 - x).abs())).map_or((Section::Right, 0), |s| s.1)
}

/// Baustein unter x
pub fn hit(slots: &[Slot], x: f64) -> Option<Slot> {
    let half = tokens().spacing("sm") as f64;
    slots.iter().copied().find(|s| x >= s.x0 as f64 - half && x < s.x1 as f64 + half)
}

/// Bereich unter x (für „hier hinzufügen“ per Rechtsklick auf freie Fläche)
pub fn section_at(w: i32, x: f64) -> Section {
    let third = w as f64 / 3.0;
    if x < third {
        Section::Left
    } else if x < 2.0 * third {
        Section::Center
    } else {
        Section::Right
    }
}

// ---- Zeichnen -----------------------------------------------------------------------------------

/// Batterie mit echtem Füllstand: Farbe nach Stand, beim Laden mit Blitz
fn glyph_battery(cv: &mut Canvas, x: f32, cy: f32, percent: u32, charging: bool, c: Color) {
    let t = tokens();
    let (w, h) = (20.0, 10.0);
    let fill = battery_color(percent, charging, c);
    // Bei wenig Akku warnt auch der Rahmen, sonst übersieht man den kleinen Rest
    let frame = if percent < 25 && !charging { fill } else { c };
    cv.outline(Rect::new(x + 0.5, cy - h / 2.0, w, h), 3.0, 1.2, crate::canvas::fade(frame, 0.9));
    cv.rrect(Rect::new(x + w + 1.5, cy - 2.0, 1.8, 4.0), 0.9, crate::canvas::fade(frame, 0.9));
    let fw = ((w - 4.0) * percent as f32 / 100.0).max(1.5);
    cv.rrect(Rect::new(x + 2.5, cy - h / 2.0 + 2.0, fw, h - 4.0), 1.5, fill);
    if charging {
        let mx = x + 10.5;
        let bolt = [
            (mx + 1.6, cy - 6.5),
            (mx - 3.4, cy + 0.9),
            (mx - 0.3, cy + 0.9),
            (mx - 1.6, cy + 6.5),
            (mx + 3.4, cy - 0.9),
            (mx + 0.3, cy - 0.9),
        ];
        cv.solid(&bolt, 2.2, t.color("surface-sunken"));
        cv.solid(&bolt, 0.4, t.color("text-primary"));
    }
}

/// Symbol eines Geräts um (x, cy), 14 px groß
fn glyph_device(cv: &mut Canvas, k: Kind, x: f32, cy: f32, c: Color) {
    let w = 1.4;
    match k {
        Kind::Mouse => {
            cv.outline(Rect::new(x - 4.0, cy - 6.0, 8.0, 12.0), 4.0, w, c);
            cv.line(&[(x, cy - 3.4), (x, cy - 1.4)], w, c);
        }
        Kind::Keyboard => {
            cv.outline(Rect::new(x - 7.0, cy - 4.5, 14.0, 9.0), 2.2, w, c);
            for dx in [-3.6, 0.0, 3.6] {
                cv.circle(x + dx, cy - 1.4, 0.8, c);
            }
            cv.line(&[(x - 2.6, cy + 1.8), (x + 2.6, cy + 1.8)], w, c);
        }
        Kind::Headphones => {
            cv.arc(x, cy + 1.0, 5.6, 0.75, 1.0, w, c);
            cv.arc(x, cy + 1.0, 5.6, 0.0, 0.25, w, c);
            for dx in [-5.2, 5.2] {
                cv.rrect(Rect::new(x + dx - 1.6, cy + 0.6, 3.2, 5.4), 1.5, c);
            }
        }
        Kind::Gamepad => {
            cv.outline(Rect::new(x - 7.0, cy - 4.0, 14.0, 8.6), 4.2, w, c);
            cv.line(&[(x - 4.6, cy + 0.2), (x - 1.8, cy + 0.2)], 1.2, c);
            cv.line(&[(x - 3.2, cy - 1.2), (x - 3.2, cy + 1.6)], 1.2, c);
            cv.circle(x + 3.4, cy + 0.2, 1.1, c);
        }
        Kind::Phone => {
            cv.outline(Rect::new(x - 3.8, cy - 6.2, 7.6, 12.4), 2.0, w, c);
            cv.line(&[(x - 0.8, cy + 3.8), (x + 0.8, cy + 3.8)], 1.2, c);
        }
        Kind::Other => {
            // Stecker
            cv.line(&[(x - 2.2, cy - 6.0), (x - 2.2, cy - 2.6)], w, c);
            cv.line(&[(x + 2.2, cy - 6.0), (x + 2.2, cy - 2.6)], w, c);
            cv.outline(Rect::new(x - 4.4, cy - 2.6, 8.8, 5.4), 2.4, w, c);
            cv.line(&[(x, cy + 2.8), (x, cy + 6.0)], w, c);
        }
    }
}

/// Bildschirmfoto: Kamera in den Ecken eines Auswahlrahmens, um (x, cy)
fn glyph_shot(cv: &mut Canvas, x: f32, cy: f32, c: Color) {
    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let (ex, ey) = (x + 8.5 * sx, cy + 7.5 * sy);
        cv.line(&[(ex - 3.6 * sx, ey), (ex, ey), (ex, ey - 3.6 * sy)], 1.6, c);
    }
    cv.arc(x, cy, 3.3, 0.0, 1.0, 1.6, c);
}

/// Trennstrich: feine Linie, die nach oben und unten ausläuft, mit einem Lichtpunkt in der Mitte
fn glyph_separator(cv: &mut Canvas, x: f32, cy: f32, h: f32) {
    let (ink, accent) = (tokens().color("text-primary"), tokens().color("accent"));
    let n = h as i32;
    for i in 0..n {
        let y = i as f32 + 0.5 - h / 2.0;
        let a = 1.0 - (2.0 * y / h).powi(4);
        let c = crate::canvas::mix(ink, accent, 1.0 - (y.abs() / (h * 0.3)).min(1.0));
        cv.rrect(Rect::new(x - 0.75, cy + y - 0.5, 1.5, 1.0), 0.0, crate::canvas::fade(c, 0.75 * a));
    }
}

/// Lauftext: nahtlose Schleife, an beiden Seiten weich ausgeblendet
fn draw_ticker(cv: &mut Canvas, a: &Ticker, r: Rect, seconds: f32, c: Color) {
    let size = body();
    let w = text::measure(&a.text, size, Weight::Medium);
    let k = cv.k;
    let mut strip = Canvas::new(r.w, r.h, k);
    if a.scroll {
        let period = w + TICKER_GAP;
        let mut x = 14.0 - (seconds * TICKER_SPEED) % period;
        while x < r.w {
            if x + w > 0.0 {
                strip.text(&a.text, size, Weight::Medium, (x * k).round() / k, r.h / 2.0, c);
            }
            strip.circle((x + w + TICKER_GAP / 2.0).round(), r.h / 2.0, 1.6, tokens().color("accent"));
            x += period;
        }
        strip.fade_sides(Rect::new(0.0, 0.0, r.w, r.h), 14.0);
    } else {
        let s = cv.ellipsize(&a.text, size, Weight::Medium, r.w + 1.0);
        strip.text(&s, size, Weight::Medium, 0.0, r.h / 2.0, c);
    }
    let paint = tiny_skia::PixmapPaint::default();
    cv.pm.draw_pixmap((r.x * k).round() as i32, (r.y * k).round() as i32, strip.pm.as_ref(), &paint, Transform::identity(), None);
}

fn glyph_power(cv: &mut Canvas, cx: f32, cy: f32, c: Color) {
    let r = 6.5;
    let mut pb = tiny_skia::PathBuilder::new();
    // Bogen offen nach oben (Kreis ohne die oberen 70°)
    let n = 24;
    let (a0, a1) = (-90.0f32 + 38.0, 270.0f32 - 38.0);
    for i in 0..=n {
        let a = (a0 + (a1 - a0) * i as f32 / n as f32).to_radians();
        let (px, py) = (cx + a.cos() * r, cy + 1.0 + a.sin() * r);
        if i == 0 {
            pb.move_to(px, py);
        } else {
            pb.line_to(px, py);
        }
    }
    pb.move_to(cx, cy - 7.5);
    pb.line_to(cx, cy - 0.5);
    if let Some(p) = pb.finish() {
        cv.stroke(&p, 1.7, c);
    }
}

fn glyph_play(cv: &mut Canvas, x: f32, cy: f32, playing: bool, c: Color) {
    let mut pb = tiny_skia::PathBuilder::new();
    if playing {
        // Pause: zwei Balken (Klick pausiert)
        pb.push_rect(tiny_skia::Rect::from_xywh(x + 3.0, cy - 5.5, 3.2, 11.0).unwrap());
        pb.push_rect(tiny_skia::Rect::from_xywh(x + 9.0, cy - 5.5, 3.2, 11.0).unwrap());
    } else {
        pb.move_to(x + 3.5, cy - 6.0);
        pb.line_to(x + 13.0, cy);
        pb.line_to(x + 3.5, cy + 6.0);
        pb.close();
    }
    if let Some(p) = pb.finish() {
        cv.fill(&p, c);
    }
}

/// Inhalt der Leiste (ARGB8888, vormultipliziert) in der Größe w×h; der Grund bleibt
/// transparent, damit das Compositor-Glas sichtbar ist. `hover`: (Baustein, 0..1) für die
/// Hover-Pille (wächst aus der Mitte, DESIGN.md „kleine Bedienelemente zoomen“). `seconds`: Zeit
/// für den Lauftext. `zoom`: Gerätepixel je Punkt.
pub fn render((w, h): (i32, i32), zoom: f32, cfg: &Config, m: &Model, hover: &[(Place, f32)], seconds: f32) -> Canvas {
    draw((w, h), zoom, &layout(w, cfg, m), m, hover, seconds, None)
}

/// Zustand beim Bearbeiten
#[derive(Clone, Copy, Debug, Default)]
pub struct Marks {
    /// × unter dem Zeiger
    pub badge: Option<Place>,
    /// Baustein, der am Zeiger hängt
    pub lifted: Option<Place>,
    /// Wie weit der Bearbeitungsmodus schon da ist (0…1)
    pub k: f32,
}

/// Wie [`render`], mit fertiger Anordnung (`slots`, beim Bearbeiten gleiten sie)
pub fn draw(
    (w, h): (i32, i32),
    zoom: f32,
    slots: &[Slot],
    m: &Model,
    hover: &[(Place, f32)],
    seconds: f32,
    marks: Option<Marks>,
) -> Canvas {
    let t = tokens();
    let mut cv = Canvas::new(w.max(1) as f32, h.max(1) as f32, zoom);
    let cy = h as f32 / 2.0;
    let size = body();
    // Der gezogene Baustein liegt über den anderen
    let lifted = marks.and_then(|k| k.lifted);
    let (over, under): (Vec<&Slot>, Vec<&Slot>) = slots.iter().partition(|s| Some(s.place()) == lifted);
    for s in under.into_iter().chain(over) {
        let k = hover.iter().find(|(x, _)| *x == s.place()).map_or(0.0, |(_, k)| *k);
        if let Some(e) = marks {
            let up = Some(s.place()) == lifted;
            let r = Rect::new(s.x0 - 7.0, 3.0, s.x1 - s.x0 + 14.0, h as f32 - 6.0);
            let fill = if up { t.color("surface-sunken") } else { crate::canvas::fade(t.color("text-primary"), (0.07 + 0.07 * k) * e.k) };
            cv.rrect(r, r.h / 2.0, fill);
            if up {
                cv.outline(r, r.h / 2.0, 1.0, t.color("accent"));
            }
        } else if k > 0.001 && s.widget.clickable() {
            let px = t.spacing("sm") as f32;
            let (pw, ph) = ((s.x1 - s.x0 + 2.0 * px) * (0.8 + 0.2 * k), (h as f32 - 6.0) * (0.8 + 0.2 * k));
            let mx = (s.x0 + s.x1) / 2.0;
            if let Some(p) = crate::icons::rounded(mx - pw / 2.0, cy - ph / 2.0, pw, ph, ph / 2.0) {
                cv.fill(&p, crate::canvas::fade(t.color("state-hover"), k));
            }
        }
        let x = s.x0;
        let primary = t.color("text-primary");
        let secondary = t.color("text-secondary");
        if s.ghost {
            cv.text(s.widget.name(), size, Weight::Medium, x, cy, t.color("text-tertiary"));
            continue;
        }
        match s.widget {
            Widget::Title => {
                let lx = x + 14.0;
                paint_dot(&mut cv, x + 3.0, cy, 3.0);
                let (label, color) = if m.title.is_empty() { ("Nocta".to_string(), secondary) } else { (m.title.clone(), primary) };
                let label = cv.ellipsize(&label, size, Weight::SemiBold, (s.x1 - lx).max(0.0) + 0.5);
                cv.text(&label, size, Weight::SemiBold, lx, cy, color);
            }
            Widget::Clock => cv.text(&m.time, size, Weight::SemiBold, x, cy, primary),
            Widget::Date => cv.text(&m.date, size, Weight::Medium, x, cy, secondary),
            Widget::Wifi => {
                let wf = m.wifi.as_ref().unwrap();
                // Kabel verbunden und kein WLAN: Kabelsymbol statt durchgestrichenem WLAN
                let wired = wf.wired && wf.ssid.is_none();
                let on = wf.enabled && wf.ssid.is_some();
                let c = if on { primary } else { t.color("text-tertiary") };
                if wired {
                    crate::control::glyph_ethernet(&mut cv.pm, zoom, x + 10.0, cy, primary);
                } else {
                    crate::control::glyph_wifi(&mut cv.pm, zoom, x + 10.0, cy - 1.0, c);
                }
                if !wf.enabled && !wired {
                    let mut pb = tiny_skia::PathBuilder::new();
                    pb.move_to(x + 3.0, cy - 7.0);
                    pb.line_to(x + 17.0, cy + 7.0);
                    if let Some(p) = pb.finish() {
                        cv.stroke(&p, 1.75, c);
                    }
                }
            }
            Widget::Volume => {
                let v = m.volume.as_ref().unwrap();
                crate::control::glyph_speaker(&mut cv.pm, zoom, x, cy, if v.muted { t.color("text-tertiary") } else { primary }, v.muted);
            }
            Widget::Battery => {
                let b = m.battery.as_ref().unwrap();
                glyph_battery(&mut cv, x, cy, b.percent, b.charging, primary);
                let gap = t.spacing("sm") as f32;
                cv.text(&tf!("{} %", "{}%", b.percent), size, Weight::Medium, x + 24.0 + gap / 2.0, cy, secondary);
            }
            Widget::Cpu => {
                let l = m.load.as_ref().unwrap();
                cv.text(&load_text(l), size, Weight::Medium, x, cy, secondary);
            }
            Widget::Gpu => {
                cv.text(&gpu_text(m.gpu.unwrap()), size, Weight::Medium, x, cy, secondary);
            }
            Widget::CpuTemp => {
                let c = m.cpu_temp.unwrap();
                cv.text(&temp_text(c), size, Weight::Medium, x, cy, heat_color(c, secondary));
            }
            Widget::Media => {
                let md = m.media.as_ref().unwrap();
                glyph_play(&mut cv, x, cy, md.playing, primary);
                let lx = x + 16.0 + t.spacing("sm") as f32;
                let label = cv.ellipsize(&media_label(md), size, Weight::Medium, (s.x1 - lx).max(0.0) + 0.5);
                cv.text(&label, size, Weight::Medium, lx, cy, if md.playing { primary } else { secondary });
            }
            // Die Insel zeichnet sich auf ihrer eigenen Fläche, die Leiste hält nur den Platz frei
            Widget::Island => {}
            Widget::Devices => {
                let mut dx = x;
                for d in &m.devices {
                    glyph_device(&mut cv, d.kind, dx + 7.0, cy, secondary);
                    glyph_battery(&mut cv, dx + 18.0, cy, d.percent, d.charging, primary);
                    let c = battery_color(d.percent, false, secondary);
                    cv.text(&tf!("{} %", "{}%", d.percent), size, Weight::Medium, dx + 46.0, cy, c);
                    dx += device_width(d) + DEVICE_GAP;
                }
            }
            Widget::Agenda => {
                if let Some(a) = &m.agenda {
                    crate::pages::glyph(&mut cv, crate::pages::Glyph::Calendar, x + 7.0, cy, 0.85, t.color("accent"));
                    draw_ticker(&mut cv, a, Rect::new(x + 22.0, 0.0, s.x1 - x - 22.0, h as f32), seconds, primary);
                }
            }
            Widget::Shot => glyph_shot(&mut cv, x + 10.0, cy, primary),
            Widget::Separator => glyph_separator(&mut cv, x + 1.0, cy, 18.0),
            Widget::Power => glyph_power(&mut cv, x + 8.0, cy, primary),
            Widget::Tray => {
                let mut ix = x;
                for icon in &m.tray {
                    if let Some(src) = tiny_skia::Pixmap::from_vec(icon.clone(), tiny_skia::IntSize::from_wh(TRAY_PX, TRAY_PX).unwrap()) {
                        let r = Rect::new(ix, cy - TRAY_PX as f32 / 2.0, TRAY_PX as f32, TRAY_PX as f32);
                        // Bei 100 % Punkt für Punkt, sonst weich verkleinert
                        let r = Rect::new((r.x * zoom).round() / zoom, (r.y * zoom).round() / zoom, r.w, r.h);
                        cv.image(&src, r, 0.0, 1.0);
                    }
                    ix += TRAY_PX as f32 + TRAY_GAP;
                }
            }
        }
    }
    // Die × liegen über allem, am gezogenen Baustein stört eines nur
    if let Some(e) = marks {
        for s in slots.iter().filter(|s| Some(s.place()) != lifted) {
            let (x, y) = s.badge();
            let on = e.badge == Some(s.place());
            let (bg, ink) = if on { ("danger", "text-on-danger") } else { ("surface-sunken", "text-primary") };
            let (rad, a) = (if on { BADGE + 1.0 } else { BADGE } * e.k, 2.2 * e.k);
            cv.circle(x, y, rad, t.color(bg));
            cv.line(&[(x - a, y - a), (x + a, y + a)], 1.3, t.color(ink));
            cv.line(&[(x - a, y + a), (x + a, y - a)], 1.3, t.color(ink));
        }
    }
    cv
}

/// Beispiel eines Bausteins für den Vorrat beim Bearbeiten, in Gerätepixeln
pub fn preview(w: Widget, zoom: f32) -> tiny_skia::Pixmap {
    let (time, date) = clock(&chrono::Local::now());
    let icon = |s: &str| crate::icons::fallback(s, TRAY_PX).data().to_vec();
    let m = Model {
        title: tr("Fenstertitel").into(),
        time,
        date,
        wifi: Some(Wifi { enabled: true, ssid: Some("Nocta".into()), wired: false, wifi_device: true, portal: false }),
        volume: Some(Volume { level: 0.6, muted: false }),
        battery: Some(Battery { percent: 80, charging: false }),
        load: Some(Load { cpu: 12, mem_used_kb: 4, mem_total_kb: 10 }),
        gpu: Some(30),
        cpu_temp: Some(52),
        media: Some(Media { title: tr("Musik").into(), artist: String::new(), playing: true }),
        tray: vec![icon("A"), icon("B")],
        island: 64.0,
        devices: vec![Device { name: String::new(), kind: crate::devices::Kind::Mouse, percent: 65, charging: false }],
        agenda: Some(Ticker { text: tr("Termine").into(), scroll: false }),
        folded: true,
    };
    let n = natural(w, &m).ceil();
    let slot = Slot { widget: w, section: Section::Left, index: 0, x0: 1.0, x1: 1.0 + n, ghost: false };
    let h = height();
    let mut cv = draw((n as i32 + 2, h), zoom, &[slot], &m, &[], 0.0, None);
    if w == Widget::Island {
        // Die echte Insel hat eine eigene Fläche, hier steht ihr Umriss
        let r = Rect::new(1.0, 4.0, n, h as f32 - 8.0);
        cv.rrect(r, r.h / 2.0, tokens().color("surface-sunken"));
        for (i, l) in [5.0f32, 9.0, 6.0, 11.0, 7.0].into_iter().enumerate() {
            cv.rrect(Rect::new(r.cx() - 9.0 + i as f32 * 4.0, r.cy() - l / 2.0, 2.0, l), 1.0, tokens().color("accent"));
        }
    }
    cv.pm
}

/// Passt die Belegung beim Bearbeiten ganz in die Leiste, oder fiele etwas weg?
pub fn missing(w: i32, cfg: &Config, m: &Model) -> usize {
    Section::ALL.iter().map(|s| cfg.section(*s).len()).sum::<usize>() - edit_layout(w, cfg, m).len()
}

fn paint_dot(cv: &mut Canvas, x: f32, y: f32, r: f32) {
    let t = tokens();
    let a = t.color("accent");
    let sk = |c: nocta_design::Color, alpha: f32| tiny_skia::Color::from_rgba8(c.r, c.g, c.b, (c.a as f32 * alpha) as u8);
    let mut glow = tiny_skia::Paint::default();
    glow.anti_alias = true;
    glow.shader = tiny_skia::RadialGradient::new(
        (x, y).into(),
        (x, y).into(),
        r + 4.0,
        vec![tiny_skia::GradientStop::new(0.0, sk(a, 0.55)), tiny_skia::GradientStop::new(1.0, sk(a, 0.0))],
        tiny_skia::SpreadMode::Pad,
        tiny_skia::Transform::identity(),
    )
    .unwrap_or(tiny_skia::Shader::SolidColor(sk(a, 0.0)));
    let mut pb = tiny_skia::PathBuilder::new();
    pb.push_circle(x, y, r + 4.0);
    if let Some(p) = pb.finish() {
        cv.pm.fill_path(&p, &glow, tiny_skia::FillRule::Winding, Transform::from_scale(cv.k, cv.k), None);
    }
    cv.circle(x, y, r, a);
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{NaiveDate, NaiveTime};

    #[test]
    fn german_clock() {
        let dt = NaiveDate::from_ymd_opt(2026, 12, 17).unwrap().and_time(NaiveTime::from_hms_opt(9, 5, 0).unwrap());
        assert_eq!(clock(&dt), ("09:05".to_string(), "Do. 17. Dez.".to_string()));
        let dt = NaiveDate::from_ymd_opt(2027, 3, 1).unwrap().and_time(NaiveTime::from_hms_opt(23, 59, 0).unwrap());
        assert_eq!(clock(&dt).1, "Mo. 1. März");
    }

    #[test]
    fn background_stays_transparent_and_text_is_drawn() {
        let (w, h) = (800, 30);
        let m = Model { title: "nocta@nocta: ~".into(), time: "15:04".into(), date: "Do. 17. Dez.".into(), ..Model::default() };
        let img = render((w, h), 1.0, &Config::default(), &m, &[], 0.0).into_argb();
        assert_eq!(img[3], 0, "Ecke transparent – das Glas kommt vom Compositor");
        if text::font(Weight::Medium).is_none() {
            eprintln!("ÜBERSPRUNGEN: keine Schrift installiert");
            return;
        }
        let ink = |x0: i32, x1: i32| {
            (x0..x1).flat_map(|x| (0..h).map(move |y| (x, y))).filter(|(x, y)| img[((y * w + x) * 4 + 3) as usize] > 0).count()
        };
        assert!(ink(370, 430) > 30, "Uhrzeit in der Mitte");
        assert!(ink(700, 800) > 30, "Datum rechts");
        assert!(ink(20, 200) > 30, "Fenstertitel links");
    }

    #[test]
    fn long_title_never_reaches_the_clock() {
        if text::font(Weight::Medium).is_none() {
            return;
        }
        let (w, h) = (500, 30);
        let base = Model { title: String::new(), time: "15:04".into(), date: "Do. 17. Dez.".into(), ..Model::default() };
        let long = Model { title: "Ein unglaublich langer Fenstertitel ".repeat(10), ..base.clone() };
        let cfg = Config::default();
        let (a, b) = (render((w, h), 1.0, &cfg, &base, &[], 0.0).into_argb(), render((w, h), 1.0, &cfg, &long, &[], 0.0).into_argb());
        let tx = ((w as f32 - text::measure("15:04", 13.0, Weight::SemiBold)) / 2.0) as i32;
        for y in 0..h {
            for x in (tx - 8)..(w - 10) {
                let i = ((y * w + x) * 4) as usize;
                assert_eq!(a[i..i + 4], b[i..i + 4], "Titel ragt in die Uhr bei ({x},{y})");
            }
        }
    }

    #[test]
    fn config_roundtrip_place_and_defaults() {
        let d = Config::default();
        assert_eq!(Config::parse(&d.format()), d);
        assert!(d.find(Widget::Wifi).is_some() && d.find(Widget::Battery).is_some() && d.find(Widget::Volume).is_some());
        let c = Config::parse("v=2\nleft=title,cpu,wifi\nright=power,unbekannt,power\n");
        assert_eq!(c.left, vec![Widget::Title, Widget::Cpu, Widget::CpuTemp, Widget::Gpu, Widget::Wifi]);
        let mut g = Config::parse(&c.format());
        g.remove(Widget::Gpu);
        assert_eq!(Config::parse(&g.format()), g, "einmal entfernt bleibt entfernt");
        assert!(Config::parse("v=3\nleft=title\n").find(Widget::Gpu).is_none(), "ohne CPU auch keine GPU");
        let mut t = Config::parse("v=4\nleft=cpu,gpu\nright=date\n");
        assert_eq!(t.left, vec![Widget::Cpu, Widget::CpuTemp, Widget::Gpu], "Temperatur kommt einmal neben die CPU");
        t.remove(Widget::CpuTemp);
        assert_eq!(Config::parse(&t.format()), t, "einmal entfernt bleibt entfernt");
        assert_eq!(c.center, vec![Widget::Clock, Widget::Island], "fehlende Zeile: Standard");
        assert_eq!(c.right, vec![Widget::Shot, Widget::Power, Widget::Power], "Unbekanntes fällt weg, Doppeltes bleibt");
        let mut c = Config::default();
        let wifi = c.find(Widget::Wifi).unwrap();
        c.shift(wifi, Section::Left, 0);
        assert_eq!(c.left[0], Widget::Wifi);
        assert!(!c.right.contains(&Widget::Wifi));
        assert_eq!(Config::parse(&c.format()), c, "umgezogene Bausteine bleiben, wo sie sind");
        c.remove(Widget::Date);
        assert!(c.find(Widget::Date).is_none());
        assert_eq!(Config::parse("left=\n").left, Vec::<Widget>::new(), "leerer Bereich bleibt leer");
    }

    #[test]
    fn old_files_get_island_and_devices_once() {
        let c = Config::parse("left=title\ncenter=clock\nright=wifi,battery,date\n");
        assert_eq!(c.center, [Widget::Clock, Widget::Island]);
        assert_eq!(c.right, [Widget::Shot, Widget::Wifi, Widget::Devices, Widget::Battery, Widget::Date]);
        let mut c = Config::parse(&c.format());
        c.remove(Widget::Island);
        c.remove(Widget::Devices);
        c.remove(Widget::Shot);
        assert_eq!(Config::parse(&c.format()), c, "einmal entfernt bleibt entfernt");
    }

    #[test]
    fn screenshot_button_only_when_folded() {
        let shown =
            |folded| layout(900, &Config::default(), &Model { folded, ..Model::default() }).iter().any(|s| s.widget == Widget::Shot);
        assert!(shown(true) && !shown(false));
    }

    #[test]
    fn hot_processor_changes_color() {
        let n = tokens().color("text-secondary");
        let t = tokens();
        assert_eq!([84, 85, 94, 95].map(|c| heat_color(c, n)), [n, t.color("warning"), t.color("warning"), t.color("danger")]);
    }

    #[test]
    fn ticker_gives_way_before_it_reaches_the_clock() {
        let cfg = Config { left: vec![Widget::Title, Widget::Cpu, Widget::Gpu, Widget::Agenda], ..Config::default() };
        let m = Model {
            time: "15:04".into(),
            load: Some(Load { cpu: 100, mem_used_kb: 1, mem_total_kb: 1 }),
            gpu: Some(100),
            agenda: Some(Ticker { text: "18:30 Weihnachtsessen bei Oma".into(), scroll: true }),
            ..Model::default()
        };
        let at = |w: i32, x: Widget| layout(w, &cfg, &m).into_iter().find(|s| s.widget == x).unwrap();
        assert!(at(960, Widget::Agenda).x1 < at(960, Widget::Clock).x0);
        assert!(at(960, Widget::Agenda).x1 - at(960, Widget::Agenda).x0 >= TICKER_MIN);
        assert!(at(1900, Widget::Agenda).x1 - at(1900, Widget::Agenda).x0 > 200.0, "mit Platz in voller Breite");
    }

    #[test]
    fn separators_can_repeat_and_never_dangle() {
        let mut c = Config { left: vec![], center: vec![], right: vec![Widget::Date], autohide: false };
        for _ in 0..3 {
            c.place(Widget::Separator, Section::Right, usize::MAX);
        }
        assert_eq!(c.right[1..], [Widget::Separator; 3]);
        assert_eq!(Config::parse("v=4\nright=sep1,date,sep8\n").right, [Widget::Separator, Widget::Date, Widget::Separator], "alte Namen");
        assert_eq!(Config::parse(&c.format()), c);
        let m = Model { time: "15:04".into(), date: "Do. 17. Dez.".into(), ..Model::default() };
        assert_eq!(layout(900, &c, &m).len(), 1, "am Rand und doppelt: unsichtbar");
        c.place(Widget::Clock, Section::Right, 2);
        let v: Vec<Widget> = layout(900, &c, &m).iter().map(|s| s.widget).collect();
        assert_eq!(v, [Widget::Date, Widget::Separator, Widget::Clock]);
    }

    fn small() -> Model {
        Model { title: "Dateien".into(), time: "15:04".into(), date: "Do. 17. Dez.".into(), island: 40.0, ..Model::default() }
    }

    #[test]
    fn date_moves_from_the_right_to_the_center() {
        let mut c = Config::default();
        let date = c.find(Widget::Date).unwrap();
        assert_eq!(date.0, Section::Right);
        c.shift(date, Section::Center, 1);
        assert_eq!(c.center, [Widget::Clock, Widget::Date, Widget::Island]);
        let back = Config::parse(&c.format());
        assert_eq!(back, c, "auch nach dem Neuladen");
        let shown: Vec<Widget> = layout(1900, &back, &small()).iter().filter(|s| s.section == Section::Center).map(|s| s.widget).collect();
        assert_eq!(shown, [Widget::Clock, Widget::Date, Widget::Island]);
    }

    #[test]
    fn blocks_can_repeat_and_never_overlap() {
        let mut c = Config { left: vec![Widget::Title], center: vec![Widget::Island], right: vec![], autohide: false };
        for n in 0..60 {
            c.place(Widget::Date, Section::ALL[n % 3], 1);
            c.place(Widget::Island, Section::Center, 0);
            assert_eq!(Config::parse(&c.format()), c);
            for v in [layout(1200, &c, &small()), edit_layout(1200, &c, &small())] {
                let mut v: Vec<Slot> = v;
                v.sort_by(|a, b| a.x0.total_cmp(&b.x0));
                assert!(v.iter().all(|s| s.x0 >= 0.0 && s.x1 <= 1200.0), "{n}: {v:?}");
                assert!(v.windows(2).all(|p| p[0].x1 <= p[1].x0), "{n}: {v:?}");
                assert!(v.iter().any(|s| s.widget == Widget::Island), "die Insel bleibt");
            }
        }
        assert_eq!(c.center.iter().filter(|w| **w == Widget::Island).count(), 1);
        assert!(c.offers().contains(&Widget::Date) && !c.offers().contains(&Widget::Island));
        assert!(missing(1200, &c, &small()) > 0 && missing(1200, &Config::default(), &small()) == 0);
    }

    #[test]
    fn drops_land_where_the_pointer_is() {
        let c = Config { left: vec![Widget::Title], center: vec![], right: vec![Widget::Date, Widget::Battery], autohide: false };
        let m = small();
        assert_eq!(drop_at(1200, &c, &m, 0.0), (Section::Left, 0));
        assert_eq!(drop_at(1200, &c, &m, 600.0), (Section::Center, 0));
        assert_eq!(drop_at(1200, &c, &m, 1199.0), (Section::Right, 2));
        let s = edit_layout(1200, &c, &m);
        let [date, battery] = [Widget::Date, Widget::Battery].map(|w| *s.iter().find(|s| s.widget == w).unwrap());
        assert!(battery.ghost && !date.ghost, "ohne Akku steht nur der Name da");
        assert_eq!(drop_at(1200, &c, &m, (date.x1 + battery.x0) / 2.0), (Section::Right, 1));
        assert!(layout(1200, &c, &m).iter().all(|s| s.widget != Widget::Battery));
    }

    #[test]
    fn battery_colors_follow_the_limits() {
        let t = tokens();
        let n = t.color("text-primary");
        for (p, want) in
            [(100, n), (26, n), (25, t.color("warning")), (11, t.color("warning")), (10, t.color("danger")), (0, t.color("danger"))]
        {
            assert_eq!(battery_color(p, false, n), want, "{p} %");
        }
        assert_eq!(battery_color(5, true, n), t.color("success"), "beim Laden grün");
    }

    #[test]
    fn parses_proc_stat_and_meminfo() {
        assert_eq!(parse_stat("cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1 2 3 4\n"), Some((150, 1000)));
        assert_eq!(parse_mem("MemTotal: 16000000 kB\nMemFree: 1 kB\nMemAvailable: 12000000 kB\n"), Some((4000000, 16000000)));
        assert_eq!(parse_mem("MemTotal: 1 kB\n"), None);
    }

    #[test]
    fn widgets_without_backend_take_no_space_and_sections_do_not_overlap() {
        let m = Model { time: "15:04".into(), date: "Do. 17. Dez.".into(), title: "x".repeat(300), ..Model::default() };
        let slots = layout(900, &Config::default(), &m);
        assert!(slots.iter().all(|s| !matches!(s.widget, Widget::Wifi | Widget::Battery | Widget::Volume)), "kein Backend, kein Platz");
        let m = Model {
            wifi: Some(Wifi { enabled: true, ssid: Some("Zuhause".into()), wired: false, wifi_device: true, portal: false }),
            battery: Some(Battery { percent: 80, charging: false }),
            volume: Some(Volume { level: 0.5, muted: false }),
            ..m
        };
        let slots = layout(900, &Config::default(), &m);
        assert_eq!(slots.iter().filter(|s| s.section == Section::Right).count(), 5, "samt Trennstrich vor dem Datum");
        let title = slots.iter().find(|s| s.widget == Widget::Title).unwrap();
        let clock = slots.iter().find(|s| s.widget == Widget::Clock).unwrap();
        assert!(title.x1 < clock.x0, "Titel endet vor der Uhr");
        let wide = layout(900, &Config::default(), &Model { island: 420.0, ..m.clone() });
        for p in wide.windows(2).filter(|p| p[0].section == Section::Center) {
            assert!(p[0].x1 < p[1].x0, "eine breite Insel schiebt sich nicht über die Symbole: {p:?}");
        }
        assert_eq!(hit(&slots, ((clock.x0 + clock.x1) / 2.0) as f64).map(|s| s.widget), Some(Widget::Clock));
    }

    #[test]
    fn every_widget_draws_in_its_slot() {
        if text::font(Weight::Medium).is_none() {
            return;
        }
        let m = Model {
            title: "Dateien".into(),
            time: "15:04".into(),
            date: "Do. 17. Dez.".into(),
            wifi: Some(Wifi { enabled: true, ssid: Some("Zuhause".into()), wired: false, wifi_device: true, portal: false }),
            volume: Some(Volume { level: 0.5, muted: false }),
            battery: Some(Battery { percent: 64, charging: false }),
            load: Some(Load { cpu: 12, mem_used_kb: 4_000_000, mem_total_kb: 16_000_000 }),
            gpu: Some(37),
            cpu_temp: Some(88),
            media: Some(Media { title: "Nachtlied".into(), artist: "Lagune".into(), playing: true }),
            tray: vec![[200u8, 40, 40, 255].repeat((TRAY_PX * TRAY_PX) as usize); 2],
            island: 0.0,
            devices: vec![
                Device { name: "MX Master 3S".into(), kind: Kind::Mouse, percent: 72, charging: false },
                Device { name: "MX Keys".into(), kind: Kind::Keyboard, percent: 18, charging: false },
                Device { name: "Kopfhörer".into(), kind: Kind::Headphones, percent: 7, charging: false },
                Device { name: "Controller".into(), kind: Kind::Gamepad, percent: 45, charging: true },
            ],
            folded: true,
            agenda: Some(Ticker { text: "in 20 Min. Teamrunde   ·   18:30 Weihnachtsessen bei Oma".into(), scroll: true }),
        };
        let cfg = Config {
            autohide: false,
            left: vec![Widget::Title, Widget::Media, Widget::Separator, Widget::Agenda],
            center: vec![Widget::Clock],
            right: vec![
                Widget::Devices,
                Widget::Shot,
                Widget::Tray,
                Widget::Cpu,
                Widget::CpuTemp,
                Widget::Gpu,
                Widget::Wifi,
                Widget::Volume,
                Widget::Battery,
                Widget::Date,
                Widget::Power,
            ],
        };
        let (w, h) = (1900, 30);
        let img = render((w, h), 1.0, &cfg, &m, &[((Section::Right, 7), 1.0)], 3.0).into_argb();
        if let Some(p) = std::env::var_os("NOCTA_DUMP_BAR") {
            let f = std::fs::File::create(p).unwrap();
            let mut e = png::Encoder::new(f, w as u32, h as u32);
            e.set_color(png::ColorType::Rgba);
            let mut rgba = img.clone();
            for px in rgba.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
            e.write_header().unwrap().write_image_data(&rgba).unwrap();
        }
        let slots = layout(w, &cfg, &m);
        assert_eq!(slots.len(), 16);
        let tray = slots.iter().find(|s| s.widget == Widget::Tray).unwrap();
        assert_eq!(tray_index(tray, 2, tray.x0 as f64 + 3.0), Some(0));
        assert_eq!(tray_index(tray, 2, tray.x1 as f64 - 3.0), Some(1));
        for s in slots {
            let ink = (s.x0 as i32..s.x1 as i32)
                .flat_map(|x| (0..h).map(move |y| (x, y)))
                .filter(|(x, y)| img[((y * w + x) * 4 + 3) as usize] > 100)
                .count();
            assert!(ink > 10, "{:?} zeichnet nichts", s.widget);
        }
    }
}
