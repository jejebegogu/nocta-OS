//! Systemleiste: schwebende Glasleiste oben, frei belegbar mit Bausteinen in drei Bereichen
//! (links, Mitte, rechts). Belegung in `~/.config/nocta/panel`, änderbar über Rechtsklick auf
//! die Leiste und in den Einstellungen. Ein Baustein ohne Backend (kein Akku, kein `nmcli`)
//! nimmt keinen Platz ein, statt etwas vorzutäuschen.

use crate::control::{Battery, Volume, Wifi};
use crate::text::{self, Weight};
use nocta_design::{tokens, Color};
use tiny_skia::{Pixmap, Transform};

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
    Media,
    Power,
    Tray,
}

impl Widget {
    pub const ALL: [Widget; 10] = [
        Widget::Title,
        Widget::Clock,
        Widget::Date,
        Widget::Tray,
        Widget::Wifi,
        Widget::Volume,
        Widget::Battery,
        Widget::Cpu,
        Widget::Media,
        Widget::Power,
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
            Widget::Media => "media",
            Widget::Power => "power",
            Widget::Tray => "tray",
        }
    }

    /// Anzeigename (Menü, Einstellungen)
    pub fn name(self) -> &'static str {
        match self {
            Widget::Title => "Aktives Fenster",
            Widget::Clock => "Uhrzeit",
            Widget::Date => "Datum",
            Widget::Wifi => "WLAN",
            Widget::Volume => "Lautstärke",
            Widget::Battery => "Akku",
            Widget::Cpu => "CPU und RAM",
            Widget::Media => "Medien",
            Widget::Power => "Ein/Aus",
            Widget::Tray => "Statussymbole",
        }
    }

    pub fn from_id(s: &str) -> Option<Widget> {
        Widget::ALL.into_iter().find(|w| w.id() == s)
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
            Section::Left => "links",
            Section::Center => "in die Mitte",
            Section::Right => "rechts",
        }
    }
}

/// Belegung der drei Bereiche (Reihenfolge von links nach rechts)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub left: Vec<Widget>,
    pub center: Vec<Widget>,
    pub right: Vec<Widget>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            left: vec![Widget::Title],
            center: vec![Widget::Clock],
            right: vec![Widget::Tray, Widget::Wifi, Widget::Volume, Widget::Battery, Widget::Date],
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
    fn section_mut(&mut self, s: Section) -> &mut Vec<Widget> {
        match s {
            Section::Left => &mut self.left,
            Section::Center => &mut self.center,
            Section::Right => &mut self.right,
        }
    }
    pub fn find(&self, w: Widget) -> Option<(Section, usize)> {
        Section::ALL.into_iter().find_map(|s| self.section(s).iter().position(|x| *x == w).map(|i| (s, i)))
    }
    pub fn remove(&mut self, w: Widget) {
        for s in Section::ALL {
            self.section_mut(s).retain(|x| *x != w);
        }
    }
    /// Baustein an Stelle `index` (begrenzt) in `section` setzen; vorher von überall entfernen
    pub fn place(&mut self, w: Widget, section: Section, index: usize) {
        self.remove(w);
        let v = self.section_mut(section);
        v.insert(index.min(v.len()), w);
    }
    /// Nicht belegte Bausteine
    pub fn hidden(&self) -> Vec<Widget> {
        Widget::ALL.into_iter().filter(|w| self.find(*w).is_none()).collect()
    }

    /// `left=title` / `center=clock` / `right=wifi,volume,battery,date`; Unbekanntes wird übergangen.
    /// Fehlt eine Zeile ganz, gilt dort der Standard (ältere Dateien bleiben gültig).
    pub fn parse(s: &str) -> Config {
        let mut c = Config::default();
        for line in s.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let Some(sec) = Section::ALL.into_iter().find(|x| x.id() == k.trim()) else { continue };
            let list: Vec<Widget> = v.split(',').filter_map(|x| Widget::from_id(x.trim())).collect();
            *c.section_mut(sec) = Vec::new();
            for w in list {
                if c.find(w).is_none() {
                    c.section_mut(sec).push(w);
                }
            }
        }
        c
    }

    pub fn format(&self) -> String {
        Section::ALL
            .into_iter()
            .map(|s| format!("{}={}\n", s.id(), self.section(s).iter().map(|w| w.id()).collect::<Vec<_>>().join(",")))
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
    pub media: Option<Media>,
    /// Statussymbole fremder Apps: RGBA (vormultipliziert) in TRAY_PX×TRAY_PX
    pub tray: Vec<Vec<u8>>,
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
    (
        format!("{:02}:{:02}", now.hour(), now.minute()),
        format!("{} {}. {}", WEEKDAYS[now.weekday().num_days_from_monday() as usize], now.day(), MONTHS[now.month0() as usize]),
    )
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
    pub x0: f32,
    pub x1: f32,
}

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
            m.battery.as_ref().map_or(0.0, |b| 24.0 + gap / 2.0 + text::measure(&format!("{} %", b.percent), size, Weight::Medium))
        }
        Widget::Cpu => m.load.as_ref().map_or(0.0, |l| text::measure(&load_text(l), size, Weight::Medium)),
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
    }
}

fn load_text(l: &Load) -> String {
    let pct = if l.mem_total_kb > 0 { l.mem_used_kb as f64 / l.mem_total_kb as f64 * 100.0 } else { 0.0 };
    format!("CPU {} %  RAM {} %", l.cpu, pct.round() as u32)
}

/// Bausteine anordnen. Mitte bleibt mittig; links und rechts wachsen vom Rand nach innen.
/// Der Fenstertitel wird gekürzt, bevor er in einen anderen Bereich ragt.
pub fn layout(w: i32, cfg: &Config, m: &Model) -> Vec<Slot> {
    let t = tokens();
    let pad = t.spacing("lg") as f32;
    let gap = t.spacing("md") as f32 + 4.0;
    let wf = w as f32;
    let widths = |list: &[Widget]| -> Vec<(Widget, f32)> { list.iter().map(|x| (*x, natural(*x, m))).filter(|(_, n)| *n > 0.0).collect() };
    let row = |v: &[(Widget, f32)]| v.iter().map(|(_, n)| n).sum::<f32>() + gap * (v.len().saturating_sub(1)) as f32;
    let (l, c, r) = (widths(&cfg.left), widths(&cfg.center), widths(&cfg.right));
    let cw = row(&c);
    let cx0 = (wf - cw) / 2.0;
    let mut out = Vec::new();
    let put = |v: &[(Widget, f32)], sec: Section, mut x: f32, out: &mut Vec<Slot>| {
        for (wd, n) in v {
            out.push(Slot { widget: *wd, section: sec, x0: x, x1: x + n });
            x += n + gap;
        }
    };
    put(&c, Section::Center, cx0, &mut out);
    put(&r, Section::Right, wf - pad - row(&r), &mut out);
    // Links: Titel schrumpft, damit er vor der Mitte (bzw. vor rechts, wenn die Mitte leer ist) endet
    let limit = if c.is_empty() { wf - pad - row(&r) - gap } else { cx0 - gap * 2.0 };
    let fixed: f32 = l.iter().filter(|(x, _)| *x != Widget::Title).map(|(_, n)| n).sum::<f32>() + gap * l.len().saturating_sub(1) as f32;
    let room = (limit - pad - fixed).max(0.0);
    let l: Vec<(Widget, f32)> = l.into_iter().map(|(x, n)| if x == Widget::Title { (x, n.min(room)) } else { (x, n) }).collect();
    put(&l, Section::Left, pad, &mut out);
    out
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

fn paint(c: Color, a: f32) -> tiny_skia::Paint<'static> {
    let mut p = tiny_skia::Paint::default();
    p.anti_alias = true;
    p.set_color(tiny_skia::Color::from_rgba8(c.r, c.g, c.b, (c.a as f32 * a).round() as u8));
    p
}

fn stroke(w: f32) -> tiny_skia::Stroke {
    tiny_skia::Stroke { width: w, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Default::default() }
}

fn glyph_battery(pm: &mut Pixmap, x: f32, cy: f32, b: &Battery, c: Color) {
    let t = tokens();
    let (w, h) = (20.0, 10.0);
    if let Some(p) = crate::icons::rounded(x + 0.5, cy - h / 2.0, w, h, 3.0) {
        pm.stroke_path(&p, &paint(c, 0.9), &stroke(1.2), Transform::identity(), None);
    }
    if let Some(p) = crate::icons::rounded(x + w + 1.5, cy - 2.0, 1.8, 4.0, 0.9) {
        pm.fill_path(&p, &paint(c, 0.9), tiny_skia::FillRule::Winding, Transform::identity(), None);
    }
    let low = b.percent <= 15 && !b.charging;
    let fill = if low {
        t.color("danger")
    } else if b.charging {
        t.color("success")
    } else {
        c
    };
    let fw = ((w - 4.0) * b.percent as f32 / 100.0).max(1.5);
    if let Some(p) = crate::icons::rounded(x + 2.5, cy - h / 2.0 + 2.0, fw, h - 4.0, 1.5) {
        pm.fill_path(&p, &paint(fill, 1.0), tiny_skia::FillRule::Winding, Transform::identity(), None);
    }
}

fn glyph_power(pm: &mut Pixmap, cx: f32, cy: f32, c: Color) {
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
        pm.stroke_path(&p, &paint(c, 1.0), &stroke(1.7), Transform::identity(), None);
    }
}

fn glyph_play(pm: &mut Pixmap, x: f32, cy: f32, playing: bool, c: Color) {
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
        pm.fill_path(&p, &paint(c, 1.0), tiny_skia::FillRule::Winding, Transform::identity(), None);
    }
}

/// Inhalt der Leiste (ARGB8888, vormultipliziert) in der Größe w×h; der Grund bleibt
/// transparent, damit das Compositor-Glas sichtbar ist. `hover`: (Baustein, 0..1) für die
/// Hover-Pille (wächst aus der Mitte, DESIGN.md „kleine Bedienelemente zoomen“).
pub fn render(w: i32, h: i32, cfg: &Config, m: &Model, hover: &[(Widget, f32)]) -> Vec<u8> {
    let t = tokens();
    let mut pm = Pixmap::new(w.max(1) as u32, h.max(1) as u32).unwrap();
    let cy = h as f32 / 2.0;
    let size = body();
    let slots = layout(w, cfg, m);
    for s in &slots {
        let k = hover.iter().find(|(x, _)| *x == s.widget).map_or(0.0, |(_, k)| *k);
        if k > 0.001 && s.widget != Widget::Title {
            let px = t.spacing("sm") as f32;
            let (pw, ph) = ((s.x1 - s.x0 + 2.0 * px) * (0.8 + 0.2 * k), (h as f32 - 6.0) * (0.8 + 0.2 * k));
            let mx = (s.x0 + s.x1) / 2.0;
            if let Some(p) = crate::icons::rounded(mx - pw / 2.0, cy - ph / 2.0, pw, ph, ph / 2.0) {
                pm.fill_path(&p, &paint(t.color("state-hover"), k), tiny_skia::FillRule::Winding, Transform::identity(), None);
            }
        }
        let x = s.x0;
        let primary = t.color("text-primary");
        let secondary = t.color("text-secondary");
        match s.widget {
            Widget::Title => {
                let lx = x + 14.0;
                paint_dot(&mut pm, x + 3.0, cy, 3.0);
                let (label, color) = if m.title.is_empty() { ("Nocta".to_string(), secondary) } else { (m.title.clone(), primary) };
                let label = text::ellipsize(&label, size, Weight::SemiBold, (s.x1 - lx).max(0.0));
                text::draw(&mut pm, &label, size, Weight::SemiBold, lx, cy, color);
            }
            Widget::Clock => text::draw(&mut pm, &m.time, size, Weight::SemiBold, x, cy, primary),
            Widget::Date => text::draw(&mut pm, &m.date, size, Weight::Medium, x, cy, secondary),
            Widget::Wifi => {
                let wf = m.wifi.as_ref().unwrap();
                let on = wf.enabled && wf.ssid.is_some();
                let c = if on { primary } else { t.color("text-tertiary") };
                crate::control::glyph_wifi(&mut pm, x + 10.0, cy - 1.0, c);
                if !wf.enabled {
                    let mut pb = tiny_skia::PathBuilder::new();
                    pb.move_to(x + 3.0, cy - 7.0);
                    pb.line_to(x + 17.0, cy + 7.0);
                    if let Some(p) = pb.finish() {
                        pm.stroke_path(&p, &paint(c, 1.0), &stroke(1.75), Transform::identity(), None);
                    }
                }
            }
            Widget::Volume => {
                let v = m.volume.as_ref().unwrap();
                crate::control::glyph_speaker(&mut pm, x, cy, if v.muted { t.color("text-tertiary") } else { primary }, v.muted);
            }
            Widget::Battery => {
                let b = m.battery.as_ref().unwrap();
                glyph_battery(&mut pm, x, cy, b, primary);
                let gap = t.spacing("sm") as f32;
                text::draw(&mut pm, &format!("{} %", b.percent), size, Weight::Medium, x + 24.0 + gap / 2.0, cy, secondary);
            }
            Widget::Cpu => {
                let l = m.load.as_ref().unwrap();
                text::draw(&mut pm, &load_text(l), size, Weight::Medium, x, cy, secondary);
            }
            Widget::Media => {
                let md = m.media.as_ref().unwrap();
                glyph_play(&mut pm, x, cy, md.playing, primary);
                let lx = x + 16.0 + t.spacing("sm") as f32;
                let label = text::ellipsize(&media_label(md), size, Weight::Medium, (s.x1 - lx).max(0.0));
                text::draw(&mut pm, &label, size, Weight::Medium, lx, cy, if md.playing { primary } else { secondary });
            }
            Widget::Power => glyph_power(&mut pm, x + 8.0, cy, primary),
            Widget::Tray => {
                let mut ix = x;
                for icon in &m.tray {
                    if let Some(src) = tiny_skia::Pixmap::from_vec(icon.clone(), tiny_skia::IntSize::from_wh(TRAY_PX, TRAY_PX).unwrap()) {
                        let y = (cy - TRAY_PX as f32 / 2.0).round() as i32;
                        pm.draw_pixmap(ix.round() as i32, y, src.as_ref(), &tiny_skia::PixmapPaint::default(), Transform::identity(), None);
                    }
                    ix += TRAY_PX as f32 + TRAY_GAP;
                }
            }
        }
    }
    let mut out = pm.data().to_vec();
    for p in out.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    out
}

fn paint_dot(pm: &mut Pixmap, x: f32, y: f32, r: f32) {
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
        pm.fill_path(&p, &glow, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), None);
    }
    let mut dot = tiny_skia::Paint::default();
    dot.anti_alias = true;
    dot.set_color(sk(a, 1.0));
    let mut pb = tiny_skia::PathBuilder::new();
    pb.push_circle(x, y, r);
    if let Some(p) = pb.finish() {
        pm.fill_path(&p, &dot, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), None);
    }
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
        let img = render(w, h, &Config::default(), &m, &[]);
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
        let (a, b) = (render(w, h, &cfg, &base, &[]), render(w, h, &cfg, &long, &[]));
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
        let c = Config::parse("left=title,cpu\nright=power,unbekannt,power\n");
        assert_eq!(c.left, vec![Widget::Title, Widget::Cpu]);
        assert_eq!(c.center, vec![Widget::Clock], "fehlende Zeile: Standard");
        assert_eq!(c.right, vec![Widget::Power], "Unbekanntes und Doppeltes fallen weg");
        let mut c = Config::default();
        c.place(Widget::Wifi, Section::Left, 0);
        assert_eq!(c.left[0], Widget::Wifi);
        assert!(!c.right.contains(&Widget::Wifi));
        c.remove(Widget::Date);
        assert!(c.hidden().contains(&Widget::Date));
        assert_eq!(Config::parse("left=\n").left, Vec::<Widget>::new(), "leerer Bereich bleibt leer");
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
            wifi: Some(Wifi { enabled: true, ssid: Some("Zuhause".into()) }),
            battery: Some(Battery { percent: 80, charging: false }),
            volume: Some(Volume { level: 0.5, muted: false }),
            ..m
        };
        let slots = layout(900, &Config::default(), &m);
        assert_eq!(slots.iter().filter(|s| s.section == Section::Right).count(), 4);
        let title = slots.iter().find(|s| s.widget == Widget::Title).unwrap();
        let clock = slots.iter().find(|s| s.widget == Widget::Clock).unwrap();
        assert!(title.x1 < clock.x0, "Titel endet vor der Uhr");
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
            wifi: Some(Wifi { enabled: true, ssid: Some("Zuhause".into()) }),
            volume: Some(Volume { level: 0.5, muted: false }),
            battery: Some(Battery { percent: 64, charging: false }),
            load: Some(Load { cpu: 12, mem_used_kb: 4_000_000, mem_total_kb: 16_000_000 }),
            media: Some(Media { title: "Nachtlied".into(), artist: "Lagune".into(), playing: true }),
            tray: vec![[200u8, 40, 40, 255].repeat((TRAY_PX * TRAY_PX) as usize); 2],
        };
        let cfg = Config {
            left: vec![Widget::Title, Widget::Media],
            center: vec![Widget::Clock],
            right: vec![Widget::Tray, Widget::Cpu, Widget::Wifi, Widget::Volume, Widget::Battery, Widget::Date, Widget::Power],
        };
        let (w, h) = (1400, 30);
        let img = render(w, h, &cfg, &m, &[(Widget::Volume, 1.0)]);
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
        assert_eq!(slots.len(), 10);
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
