//! Nachtlicht: wärmere Farben über die Gamma-Tabelle der Grafikkarte (DRM).
//!
//! Die Farbtemperatur (1900–6500 K) wird in Faktoren für Rot, Grün und Blau umgerechnet und als
//! Gamma-Rampe je CRTC gesetzt – das kostet beim Zeichnen nichts und gilt auch für Vollbild-Spiele.
//! Ein- und Ausschalten blendet über [`FADE_MS`] weich über. Optional mit Zeitplan (von–bis,
//! Ortszeit, auch über Mitternacht). Gespeichert in `~/.config/nocta/display`:
//! `night on temperature=3800 from=20:00 to=07:00` (`night off …` = aus).
//!
//! Ohne Gamma-Tabelle (headless, winit, manche virtuellen GPUs) meldet die IPC
//! `supported: false`; die Einstellungen zeigen das, statt so zu tun als ob.

use crate::state::{Backend, Nocta};
use nocta_i18n::tf;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::EventLoop;
use std::time::{Duration, Instant};

pub const NEUTRAL: u32 = 6500;
pub const MIN_K: u32 = 1900;
const FADE_MS: f32 = 1800.0;

#[derive(Debug, Clone, PartialEq)]
pub struct NightConf {
    pub on: bool,
    pub temperature: u32,
    /// Zeitplan in Minuten nach Mitternacht (von, bis); None = immer, solange eingeschaltet
    pub schedule: Option<(u16, u16)>,
}

impl Default for NightConf {
    fn default() -> Self {
        NightConf { on: false, temperature: 3800, schedule: None }
    }
}

pub struct NightLight {
    pub conf: NightConf,
    /// Gerade angezeigte Temperatur und laufende Überblendung (von, bis, Start)
    shown: f32,
    fade: Option<(f32, f32, Instant)>,
    /// Zuletzt an die Hardware gegebene Temperatur (None = noch nie)
    applied: Option<f32>,
}

impl Default for NightLight {
    fn default() -> Self {
        NightLight { conf: NightConf::default(), shown: NEUTRAL as f32, fade: None, applied: None }
    }
}

fn hhmm(s: &str) -> Option<u16> {
    let (h, m) = s.split_once(':')?;
    let (h, m): (u16, u16) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

pub fn fmt_hhmm(m: u16) -> String {
    format!("{:02}:{:02}", m / 60, m % 60)
}

pub fn parse(text: &str) -> NightConf {
    let mut c = NightConf::default();
    for l in text.lines() {
        let mut it = l.split_whitespace();
        if it.next() != Some("night") {
            continue;
        }
        let (mut from, mut to) = (None, None);
        for tok in it {
            match tok {
                "on" => c.on = true,
                "off" => c.on = false,
                _ => {
                    if let Some(v) = tok.strip_prefix("temperature=").and_then(|v| v.parse::<u32>().ok()) {
                        c.temperature = v.clamp(MIN_K, NEUTRAL);
                    } else if let Some(v) = tok.strip_prefix("from=") {
                        from = hhmm(v);
                    } else if let Some(v) = tok.strip_prefix("to=") {
                        to = hhmm(v);
                    }
                }
            }
        }
        c.schedule = from.zip(to);
    }
    c
}

pub fn format(c: &NightConf) -> String {
    let mut l = format!("night {} temperature={}", if c.on { "on" } else { "off" }, c.temperature);
    if let Some((f, t)) = c.schedule {
        l += &format!(" from={} to={}", fmt_hhmm(f), fmt_hhmm(t));
    }
    l + "\n"
}

fn save(c: &NightConf) -> std::io::Result<()> {
    let old = crate::display::read_config().unwrap_or_default();
    let mut text: String =
        old.lines().filter(|l| !l.trim_start().starts_with("night ") && !l.trim().is_empty()).map(|l| format!("{l}\n")).collect();
    text += &format(c);
    crate::display::write_config(&text)
}

/// Liegt `now` (Minuten nach Mitternacht) im Zeitplan? Auch über Mitternacht (20:00–07:00).
pub fn in_schedule(schedule: Option<(u16, u16)>, now: u16) -> bool {
    match schedule {
        None => true,
        Some((f, t)) if f == t => true,
        Some((f, t)) if f < t => now >= f && now < t,
        Some((f, t)) => now >= f || now < t,
    }
}

/// Farbtemperatur → Faktoren (r, g, b) in 0..1, Weißpunkt 6500 K = (1, 1, 1).
/// Näherung der Schwarzkörperfarbe nach Tanner Helland, auf 6500 K normiert.
pub fn rgb_for(kelvin: f32) -> (f32, f32, f32) {
    fn raw(k: f32) -> (f32, f32, f32) {
        let t = k / 100.0;
        let r = if t <= 66.0 { 255.0 } else { 329.698_73 * (t - 60.0).powf(-0.133_204_76) };
        let g = if t <= 66.0 { 99.470_8 * t.ln() - 161.119_57 } else { 288.122_16 * (t - 60.0).powf(-0.075_514_85) };
        let b = if t >= 66.0 {
            255.0
        } else if t <= 19.0 {
            0.0
        } else {
            138.517_73 * (t - 10.0).ln() - 305.044_8
        };
        (r.clamp(0.0, 255.0) / 255.0, g.clamp(0.0, 255.0) / 255.0, b.clamp(0.0, 255.0) / 255.0)
    }
    let (r, g, b) = raw(kelvin.clamp(MIN_K as f32, NEUTRAL as f32));
    let (nr, ng, nb) = raw(NEUTRAL as f32);
    ((r / nr).min(1.0), (g / ng).min(1.0), (b / nb).min(1.0))
}

/// Gamma-Rampe mit `len` Stufen je Kanal
pub fn ramp(kelvin: f32, len: usize) -> [Vec<u16>; 3] {
    let (r, g, b) = rgb_for(kelvin);
    let ch = |f: f32| -> Vec<u16> {
        (0..len).map(|i| ((i as f32 / (len.max(2) - 1) as f32) * f * 65535.0).round().clamp(0.0, 65535.0) as u16).collect()
    };
    [ch(r), ch(g), ch(b)]
}

fn local_minutes() -> u16 {
    use chrono::Timelike;
    let now = chrono::Local::now();
    (now.hour() * 60 + now.minute()) as u16
}

/// Soll gerade warm sein?
fn target(c: &NightConf) -> f32 {
    if c.on && in_schedule(c.schedule, local_minutes()) {
        c.temperature as f32
    } else {
        NEUTRAL as f32
    }
}

/// Kann das Backend Gamma setzen?
pub fn supported(state: &Nocta) -> bool {
    match &state.backend {
        Backend::Drm(b) => crate::drm::gamma_supported(b),
        _ => false,
    }
}

pub fn init(event_loop: &mut EventLoop<Nocta>, state: &mut Nocta) -> Result<(), Box<dyn std::error::Error>> {
    state.night.conf = crate::display::read_config().map(|t| parse(&t)).unwrap_or_default();
    // Beim Start ohne Überblendung
    let t = target(&state.night.conf);
    state.night.shown = t;
    apply_gamma(state, t);
    event_loop.handle().insert_source(Timer::from_duration(Duration::from_millis(50)), |_, _, state: &mut Nocta| {
        tick(state);
        // Während der Überblendung flüssig, sonst nur den Zeitplan prüfen
        TimeoutAction::ToDuration(Duration::from_millis(if state.night.fade.is_some() { 33 } else { 1000 }))
    })?;
    Ok(())
}

pub fn tick(state: &mut Nocta) {
    let want = target(&state.night.conf);
    let n = &mut state.night;
    let end = n.fade.map(|(_, to, _)| to).unwrap_or(n.shown);
    if (end - want).abs() > 0.5 {
        n.fade = Some((n.shown, want, Instant::now()));
    }
    if let Some((from, to, start)) = n.fade {
        let dur = FADE_MS * nocta_design::motion::slowdown();
        let p = (start.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0);
        n.shown = from + (to - from) * nocta_design::motion::ease(nocta_design::tokens().motion.ease_standard, p);
        if p >= 1.0 {
            n.fade = None;
        }
    }
    let shown = state.night.shown;
    if state.night.applied.is_none_or(|a| (a - shown).abs() > 0.5) {
        apply_gamma(state, shown);
    }
}

/// Nach Moduswechsel oder Sitzungswechsel: Rampe erneut setzen
pub fn reapply(state: &mut Nocta) {
    let shown = state.night.shown;
    apply_gamma(state, shown);
}

fn apply_gamma(state: &mut Nocta, kelvin: f32) {
    if let Backend::Drm(b) = &mut state.backend {
        if let Err(e) = crate::drm::set_gamma(b, kelvin) {
            tracing::warn!("Nachtlicht: Gamma nicht setzbar: {e}");
        }
    }
    state.night.applied = Some(kelvin);
}

/// Einstellung ändern und speichern
pub fn set(state: &mut Nocta, conf: NightConf) -> Result<(), String> {
    let mut conf = conf;
    conf.temperature = conf.temperature.clamp(MIN_K, NEUTRAL);
    state.night.conf = conf.clone();
    tick(state);
    save(&conf).map_err(|e| tf!("Nachtlicht gesetzt, aber nicht gespeichert: {e}", "Night light set but not saved: {e}"))
}

/// Für die IPC: gerade warm?
pub fn active(state: &Nocta) -> bool {
    target(&state.night.conf) < NEUTRAL as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip_and_schedule_over_midnight() {
        let c = NightConf { on: true, temperature: 3400, schedule: Some((20 * 60, 7 * 60)) };
        assert_eq!(parse(&format!("scale=2\n{}", format(&c))), c);
        assert_eq!(parse("night off temperature=99999"), NightConf { on: false, temperature: NEUTRAL, schedule: None });
        let s = Some((20 * 60, 7 * 60));
        assert!(in_schedule(s, 23 * 60) && in_schedule(s, 6 * 60 + 59) && !in_schedule(s, 12 * 60));
        let day = Some((8 * 60, 9 * 60));
        assert!(in_schedule(day, 8 * 60 + 30) && !in_schedule(day, 9 * 60));
    }

    #[test]
    fn neutral_is_identity_and_warm_cuts_blue() {
        let (r, g, b) = rgb_for(6500.0);
        assert!((r - 1.0).abs() < 1e-3 && (g - 1.0).abs() < 1e-3 && (b - 1.0).abs() < 1e-3);
        let (r, g, b) = rgb_for(3400.0);
        assert!(r > 0.99 && g < 0.9 && b < g, "{r} {g} {b}");
        let [rr, _, bb] = ramp(3400.0, 256);
        assert_eq!((rr[0], rr.len()), (0, 256));
        assert!(rr[255] > 65000 && bb[255] < rr[255] / 2 + 20000);
        // Monoton steigend
        assert!(bb.windows(2).all(|w| w[0] <= w[1]));
    }
}
