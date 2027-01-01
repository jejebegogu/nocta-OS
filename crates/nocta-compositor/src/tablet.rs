//! Umklappbare Laptops (D-101, Framework Laptop 12): Tablet-Modus und automatisches Drehen.
//!
//! - Der Kernel meldet das Umklappen als Schalter `SW_TABLET_MODE` (libinput `TabletMode`);
//!   Tastatur und Touchpad schaltet libinput dabei selbst ab.
//! - Die Lage liefert `iio-sensor-proxy` über `monitor-sensor --accel`. Gelesen wird nur im
//!   Tablet-Modus (oder auf Geräten ohne Umklapp-Schalter), damit der Sensor sonst schlafen kann.
//! - Zurück im Laptop-Modus gilt wieder die Drehung aus den Bildschirm-Einstellungen.
//!
//! Einstellungen in `~/.config/nocta/touch`: `rotate=on|off`, `osk=auto|always|off`,
//! `dots=on|off` (Kreis unter jedem Finger, touch_fx.rs), `button=x,y` (Platz des Tastaturknopfs), `lock=on|off`
//! (Bildschirmtastatur gesperrt), `osk_wide=w,h,x` und `osk_tall=w,h,x` (gezogene Größe der
//! Bildschirmtastatur quer und hochkant).

use crate::decorations;
use crate::outputs::{self, OutputConf};
use crate::state::Nocta;
use nocta_i18n::tf;
use smithay::desktop::Window;
use smithay::reexports::calloop::channel::{channel, Event};
use smithay::utils::{Logical, Point, Rectangle, Transform};
use std::io::BufRead;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

/// Wann die Bildschirmtastatur von selbst erscheint
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OskMode {
    /// Beim Antippen eines Textfelds, solange keine Tastatur erreichbar ist
    #[default]
    Auto,
    /// Auch im Laptop-Modus
    Always,
    /// Nie, auch kein Knopf
    Off,
}

impl OskMode {
    pub fn name(self) -> &'static str {
        match self {
            OskMode::Auto => "auto",
            OskMode::Always => "always",
            OskMode::Off => "off",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "auto" => OskMode::Auto,
            "always" => OskMode::Always,
            "off" => OskMode::Off,
            _ => return None,
        })
    }
}

/// Von Hand gezogene Größe der Bildschirmtastatur, als Anteile (0…1), damit sie auch nach einem
/// anderen Zoom passt
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OskSize {
    /// Breite und Höhe, gemessen am Bildschirm
    pub w: f32,
    pub h: f32,
    /// Platz im freien Raum daneben: 0 links, 1 rechts
    pub x: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Config {
    pub rotate: bool,
    pub osk: OskMode,
    /// Kreis zeigen, wo ein Finger den Bildschirm berührt
    pub dots: bool,
    /// Platz des Tastaturknopfs: Anteil quer und hoch, (1, 1) = unten rechts
    pub button: (f32, f32),
    /// Bildschirmtastatur gesperrt: klappt nicht auf, bis man das Schloss am Knopf aufhält
    pub lock: bool,
    /// Größe der Bildschirmtastatur quer und hochkant; None = Vorgabe
    pub osk_wide: Option<OskSize>,
    pub osk_tall: Option<OskSize>,
}

impl Default for Config {
    fn default() -> Self {
        Config { rotate: true, osk: OskMode::Auto, dots: true, button: (1.0, 1.0), lock: false, osk_wide: None, osk_tall: None }
    }
}

pub fn parse(text: &str) -> Config {
    let mut c = Config::default();
    let part = |s: &str| s.trim().parse::<f32>().ok().filter(|v| (0.0..=1.0).contains(v));
    let size = |v: &str| {
        let mut p = v.split(',').map(part);
        Some(OskSize { w: p.next()??, h: p.next()??, x: p.next()?? })
    };
    for (k, v) in text.lines().filter_map(|l| l.split_once('=')) {
        match k.trim() {
            "rotate" => c.rotate = v.trim() != "off",
            "lock" => c.lock = v.trim() == "on",
            "dots" => c.dots = v.trim() != "off",
            "button" => {
                c.button = v.split_once(',').and_then(|(x, y)| Some((part(x)?, part(y)?))).unwrap_or(c.button);
            }
            "osk_wide" => c.osk_wide = size(v),
            "osk_tall" => c.osk_tall = size(v),
            "osk" => c.osk = OskMode::parse(v.trim()).unwrap_or(c.osk),
            _ => {}
        }
    }
    c
}

fn config_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("nocta").join("touch"))
}

pub fn load() -> Config {
    config_path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse(&t)).unwrap_or_default()
}

pub fn save(c: &Config) -> std::io::Result<()> {
    let p = config_path().ok_or_else(|| std::io::Error::other("kein Konfigurationsordner"))?;
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    let on = |b: bool| if b { "on" } else { "off" };
    let size = |name: &str, s: Option<OskSize>| s.map_or(String::new(), |s| format!("{name}={:.4},{:.4},{:.4}\n", s.w, s.h, s.x));
    std::fs::write(
        p,
        format!(
            "rotate={}\nosk={}\ndots={}\nbutton={:.4},{:.4}\nlock={}\n{}{}",
            on(c.rotate),
            c.osk.name(),
            on(c.dots),
            c.button.0,
            c.button.1,
            on(c.lock),
            size("osk_wide", c.osk_wide),
            size("osk_tall", c.osk_tall)
        ),
    )
}

#[derive(Default)]
pub struct TabletState {
    pub config: Config,
    /// Umklapp-Schalter: None = Gerät hat keinen (oder noch nichts gemeldet)
    pub folded: Option<bool>,
    /// Letzte Lage laut Sensor
    pub orientation: Option<Transform>,
    /// Automatisch gedrehter Bildschirm und seine eingestellte Drehung
    pub rotated: Option<(String, Transform)>,
    /// Fenster vor dem Drehen: alte Lage und Größe, dazu wohin das Drehen sie geschoben hat
    windows: Vec<(Window, Rectangle<i32, Logical>, Point<i32, Logical>)>,
    sensor: Option<Child>,
}

impl TabletState {
    pub fn new() -> Self {
        let mut t = TabletState::default();
        t.config = load();
        t
    }
}

impl Drop for TabletState {
    fn drop(&mut self) {
        stop(&mut self.sensor);
    }
}

fn stop(sensor: &mut Option<Child>) {
    if let Some(mut c) = sensor.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
}

/// Lage aus einer Zeile von `monitor-sensor` bzw. aus der IPC. „left-up“: linke Gerätekante zeigt
/// nach oben, das Bild dreht sich gegen den Uhrzeigersinn.
pub fn parse_orientation(line: &str) -> Option<Transform> {
    let rest = line.split_once("orientation").map_or(line, |(_, r)| r);
    [("left-up", Transform::_90), ("right-up", Transform::_270), ("bottom-up", Transform::_180), ("normal", Transform::Normal)]
        .into_iter()
        .find(|(n, _)| rest.contains(n))
        .map(|(_, t)| t)
}

impl Nocta {
    /// Keine Tastatur erreichbar: umgeklappt, oder ein Touchgerät ganz ohne Umklapp-Schalter
    pub fn tablet_like(&self) -> bool {
        self.tablet.folded.unwrap_or(self.touch.present)
    }

    pub fn set_folded(&mut self, on: bool) {
        if self.tablet.folded == Some(on) {
            return;
        }
        tracing::info!("Tablet-Modus: {on}");
        self.tablet.folded = Some(on);
        self.osk_text_changed();
        self.sensor_update();
        self.apply_rotation();
    }

    pub fn set_orientation(&mut self, t: Transform) {
        if self.tablet.orientation != Some(t) {
            self.tablet.orientation = Some(t);
            self.apply_rotation();
        }
    }

    pub fn set_touch_config(&mut self, c: Config) -> Result<(), String> {
        self.tablet.config = c;
        if !c.dots {
            self.touch.dots.clear();
        }
        self.osk_text_changed();
        self.sensor_update();
        self.apply_rotation();
        self.needs_redraw = true;
        save(&c).map_err(|e| tf!("Speichern: {e}", "Saving: {e}"))
    }

    /// Lagesensor starten oder anhalten, je nachdem ob gerade gedreht werden darf
    pub fn sensor_update(&mut self) {
        let real = matches!(self.backend, crate::state::Backend::Drm(_)) || std::env::var_os("NOCTA_SENSOR_CMD").is_some();
        if !(real && self.tablet.config.rotate && self.tablet_like()) {
            stop(&mut self.tablet.sensor);
            self.tablet.orientation = None;
            return;
        }
        if self.tablet.sensor.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None))) {
            return;
        }
        stop(&mut self.tablet.sensor);
        let mut cmd = match std::env::var_os("NOCTA_SENSOR_CMD") {
            Some(c) => Command::new(c),
            None => {
                let mut c = Command::new("monitor-sensor");
                c.arg("--accel");
                c
            }
        };
        let mut child = match cmd.env("LC_ALL", "C").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!("Lagesensor nicht lesbar (monitor-sensor): {e}");
                return;
            }
        };
        let Some(out) = child.stdout.take() else { return };
        let (tx, rx) = channel::<Transform>();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(t) = line.contains("orientation").then(|| parse_orientation(&line)).flatten() {
                    if tx.send(t).is_err() {
                        break;
                    }
                }
            }
        });
        let r = self.loop_handle.insert_source(rx, |ev, _, state: &mut Nocta| {
            // Nachzügler nach dem Zurückklappen nicht mehr anwenden
            if let (Event::Msg(t), true) = (ev, state.tablet.sensor.is_some()) {
                state.set_orientation(t);
            }
        });
        if let Err(e) = r {
            tracing::warn!("Lagesensor: {e}");
        }
        self.tablet.sensor = Some(child);
    }

    /// Bildschirm an Lage und Modus anpassen
    pub fn apply_rotation(&mut self) {
        // Ein laufendes Bildschirmfoto passt nur zur alten Lage; end_freeze holt das Drehen nach
        if self.freeze.is_some() {
            return;
        }
        let Some(o) = self.builtin_output() else { return };
        let name = o.name();
        let auto = self.tablet.config.rotate && self.tablet_like();
        let base = self.tablet.rotated.as_ref().filter(|(n, _)| *n == name).map(|(_, t)| *t);
        let want = match (auto.then_some(self.tablet.orientation).flatten(), base) {
            (Some(t), _) => t,
            (None, Some(b)) if !auto => b,
            _ => return,
        };
        let have = o.current_transform();
        if auto {
            self.tablet.rotated = Some((name.clone(), base.unwrap_or(have)));
        } else {
            self.tablet.rotated = None;
        }
        if have == want {
            return;
        }
        self.touch_cancel(self.start_time.elapsed().as_millis() as u32);
        // Ohne Tastatur anordnen, sonst schrumpften die Fenster auf den Platz darüber
        let osk = self.osk.visible;
        self.osk_hide();
        let normal = base.unwrap_or(have);
        if have == normal {
            self.tablet.windows = self.free_windows();
        }
        let mut conf = outputs::current(self);
        for c in conf.iter_mut().filter(|c| c.name == name) {
            c.transform = want;
        }
        if outputs::apply(self, &conf).is_err() {
            // Mit weiteren Bildschirmen passt die Anordnung nach der Drehung nicht mehr: aufreihen
            line_up(self, &mut conf);
            if let Err(e) = outputs::apply(self, &conf) {
                tracing::warn!("Drehen fehlgeschlagen: {e}");
            }
        }
        if want == normal {
            self.restore_windows();
        } else if have == normal {
            let mut windows = std::mem::take(&mut self.tablet.windows);
            for (w, _, moved) in &mut windows {
                *moved = self.space.element_location(w).unwrap_or(*moved);
            }
            self.tablet.windows = windows;
        }
        if osk {
            self.osk_show(false);
        }
        self.osk_text_changed();
        self.needs_redraw = true;
    }

    fn free_windows(&self) -> Vec<(Window, Rectangle<i32, Logical>, Point<i32, Logical>)> {
        let free = |w: &&Window| w.toplevel().is_some() && !decorations::is_maximized(w) && !decorations::is_fullscreen(w);
        self.space
            .elements()
            .filter(free)
            .filter_map(|w| self.space.element_location(w).map(|l| (w.clone(), Rectangle::new(l, w.geometry().size), l)))
            .collect()
    }

    /// Zurück in der eingestellten Lage: Fenster, die das Drehen verschoben oder verkleinert hat
    /// und die seitdem niemand bewegt hat, kommen an ihren alten Platz.
    fn restore_windows(&mut self) {
        for (w, old, moved) in std::mem::take(&mut self.tablet.windows) {
            let Some(t) = w.toplevel() else { continue };
            if self.space.element_location(&w) != Some(moved) || decorations::is_maximized(&w) || decorations::is_fullscreen(&w) {
                continue;
            }
            t.with_pending_state(|s| s.size = Some(old.size));
            t.send_pending_configure();
            self.relocate(&w, old.loc);
        }
    }

    /// Für das Speichern: die eingestellte statt der gerade automatisch gewählten Drehung
    pub fn without_auto_rotation(&self, mut conf: Vec<OutputConf>) -> Vec<OutputConf> {
        if let Some((name, base)) = &self.tablet.rotated {
            for c in conf.iter_mut().filter(|c| &c.name == name) {
                c.transform = *base;
            }
        }
        conf
    }
}

fn line_up(state: &Nocta, conf: &mut [OutputConf]) {
    conf.sort_by_key(|c| c.pos.0);
    let mut x = 0;
    for c in conf {
        c.pos = (x, 0);
        if let Some((w, h, _)) = c.mode {
            x += outputs::logical_size((w, h), c.transform, crate::display::scale_of(state, &c.name)).w;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_sensor_lines() {
        assert_eq!(parse_orientation("    Accelerometer orientation changed: left-up"), Some(Transform::_90));
        assert_eq!(parse_orientation("=== Has accelerometer (orientation: normal, tilt: vertical)"), Some(Transform::Normal));
        assert_eq!(parse_orientation("    Accelerometer orientation changed: bottom-up"), Some(Transform::_180));
        assert_eq!(parse_orientation("=== Has accelerometer (orientation: undefined)"), None);
    }

    #[test]
    fn config_roundtrip() {
        assert_eq!(parse("button=0.25,2"), Config::default());
        assert_eq!(parse("button=0.25,0.5").button, (0.25, 0.5));
        assert_eq!(
            parse("rotate=off\nosk=always\ndots=off\n"),
            Config { rotate: false, osk: OskMode::Always, dots: false, ..Config::default() }
        );
        assert_eq!(parse("osk=quatsch"), Config::default());
        assert_eq!(parse("osk_tall=1,0.3,0.5").osk_tall, Some(OskSize { w: 1.0, h: 0.3, x: 0.5 }));
        assert_eq!(parse("osk_tall=1,0.3\nosk_wide=1,NaN,2"), Config::default());
    }
}
