//! Apps öffnen so, wie ihr Fenster zuletzt war (D-239): Größe, Platz, maximiert, eingerastet.
//!
//! Je App gilt ein Fenster als ihr Hauptfenster: das erste, das gerade offen ist. Nur seine
//! Änderungen werden gemerkt, und nur ein Hauptfenster bekommt den gemerkten Stand zurück. Weitere
//! Fenster, Dialoge, Fenster fester Größe und Passwortabfragen öffnen wie bisher.
//! Datei: `$XDG_CONFIG_HOME/nocta/windows.json`, geschrieben höchstens einmal je Sekunde.

use crate::decorations::{self, WindowData};
use crate::snap::{zone_rect, Slot};
use crate::state::Nocta;
use serde_json::{json, Value};
use smithay::desktop::Window;
use smithay::output::Output;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State;
use smithay::utils::{Logical, Point, Rectangle, Size};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::SurfaceCachedState;
use smithay::xwayland::X11Surface;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Kleinere Fenster sind Ladebilder oder noch nicht fertig
const MIN: (i32, i32) = (200, 100);

/// Gemerkter Stand eines Hauptfensters
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Remembered {
    /// Lage (relativ zum Bildschirm) und Größe ohne Maximieren und Einrasten
    pub rect: Option<Rectangle<i32, Logical>>,
    pub output: String,
    pub maximized: bool,
    pub slot: Option<Slot>,
}

impl Remembered {
    fn to_json(&self) -> Value {
        let r = self.rect.map(|r| json!([r.loc.x, r.loc.y, r.size.w, r.size.h]));
        json!({"rect": r, "output": self.output, "maximized": self.maximized, "snapped": self.slot.map(Slot::name)})
    }

    fn from_json(v: &Value) -> Self {
        let n = |i: usize| v["rect"][i].as_i64().and_then(|n| i32::try_from(n).ok());
        let rect = (|| Some(Rectangle::new((n(0)?, n(1)?).into(), (n(2)?, n(3)?).into())))();
        Remembered {
            rect: rect.filter(|r| big_enough(r.size)),
            output: v["output"].as_str().unwrap_or_default().into(),
            maximized: v["maximized"] == true,
            slot: v["snapped"].as_str().and_then(Slot::parse),
        }
    }
}

fn big_enough(s: Size<i32, Logical>) -> bool {
    s.w >= MIN.0 && s.h >= MIN.1
}

#[derive(Default)]
pub struct Store {
    apps: BTreeMap<String, Remembered>,
    dirty: bool,
}

fn path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("nocta").join("windows.json"))
}

fn parse(text: &str) -> BTreeMap<String, Remembered> {
    match serde_json::from_str(text) {
        Ok(Value::Object(m)) => m.iter().map(|(k, v)| (k.clone(), Remembered::from_json(v))).collect(),
        _ => BTreeMap::new(),
    }
}

impl Store {
    pub fn load() -> Self {
        let text = path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        Store { apps: parse(&text), dirty: false }
    }

    /// Geänderten Stand schreiben (Takt in main.rs und beim Beenden)
    pub fn flush(&mut self) {
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        let Some(p) = path() else { return };
        let all: serde_json::Map<String, Value> = self.apps.iter().map(|(k, r)| (k.clone(), r.to_json())).collect();
        let write = || {
            std::fs::create_dir_all(p.parent().unwrap_or(&p))?;
            // Erst daneben, dann umbenennen: Ein Absturz mittendrin lässt die alte Datei ganz
            let tmp = p.with_extension("json.neu");
            std::fs::write(&tmp, Value::Object(all).to_string())?;
            std::fs::rename(&tmp, &p)
        };
        if let Err(e) = write() {
            tracing::warn!("Fenstergrößen nicht gespeichert: {e}");
        }
    }
}

/// Größe in die Fläche einpassen, dann an die gemerkte Stelle oder (anderer Bildschirm) in die Mitte
fn fit(area: Rectangle<i32, Logical>, size: Size<i32, Logical>, at: Option<Point<i32, Logical>>) -> Rectangle<i32, Logical> {
    let size: Size<i32, Logical> = (size.w.clamp(1, area.size.w.max(1)), size.h.clamp(1, area.size.h.max(1))).into();
    let mid = area.loc + Point::from(((area.size.w - size.w) / 2, (area.size.h - size.h) / 2));
    let p = at.unwrap_or(mid);
    let clamp = |v: i32, lo: i32, room: i32| v.clamp(lo, lo + room.max(0));
    let loc = (clamp(p.x, area.loc.x, area.size.w - size.w), clamp(p.y, area.loc.y, area.size.h - size.h));
    Rectangle::new(loc.into(), size)
}

/// Kann dieses Fenster das Hauptfenster seiner App sein?
fn eligible(w: &Window) -> bool {
    let app = Nocta::app_id_of(w);
    if app.is_empty() || app == crate::activation::PASSWORD_APP || app == "nocta-files-pick" || crate::video_window::is_video_window(w) {
        return false;
    }
    if let Some(x) = w.x11_surface() {
        return eligible_x11(x);
    }
    let Some(t) = w.toplevel() else { return false };
    if t.parent().is_some() {
        return false;
    }
    let (min, max) = with_states(t.wl_surface(), |s| {
        let mut g = s.cached_state.get::<SurfaceCachedState>();
        (g.current().min_size, g.current().max_size)
    });
    max.w == 0 || max.h == 0 || min != max
}

fn eligible_x11(x: &X11Surface) -> bool {
    use smithay::xwayland::xwm::WmWindowType as T;
    let class = x.class().to_lowercase();
    // Spiele richten sich selbst ein. Steam zeigt vor dem Hauptfenster erst Anmeldung und Ladebild
    // unter demselben Namen und merkt sich seine Größe selbst.
    if class.is_empty() || class.starts_with("steam") {
        return false;
    }
    let fixed = x.max_size().is_some_and(|m| m.w > 0 && m.h > 0 && x.min_size() == Some(m));
    matches!(x.window_type(), None | Some(T::Normal)) && !x.is_override_redirect() && x.is_transient_for().is_none() && !fixed
}

impl Nocta {
    /// `w` zum Hauptfenster seiner App machen, wenn sie noch keines hat
    fn claim_main(&self, w: &Window) -> bool {
        let d = WindowData::get(w);
        if d.main.get() {
            return true;
        }
        if !eligible(w) {
            return false;
        }
        let app = Self::app_id_of(w);
        let taken = self
            .space
            .elements()
            .chain(self.minimized.iter().map(|(m, _)| m))
            .any(|o| o != w && WindowData::get(o).main.get() && Self::app_id_of(o) == app);
        d.main.set(!taken);
        !taken
    }

    /// Gemerkter Stand für ein Fenster, das gerade öffnet
    pub fn recall(&self, w: &Window) -> Option<Remembered> {
        if !self.claim_main(w) {
            return None;
        }
        self.winmem.apps.get(&Self::app_id_of(w)).cloned()
    }

    /// Fläche für Fensterinhalte auf einem Bildschirm, unter einer Titelleiste der Höhe `top`
    fn content_area(&self, output: &Output, top: i32) -> Option<Rectangle<i32, Logical>> {
        let area = self.usable_area(output).or_else(|| self.space.output_geometry(output))?;
        let r = zone_rect(area, (0.0, 0.0, 1.0, 1.0));
        Some(Rectangle::new((r.loc.x, r.loc.y + top).into(), (r.size.w, (r.size.h - top).max(1)).into()))
    }

    /// Lage und Größe ohne Maximieren: an der alten Stelle, auf einem anderen Bildschirm mittig
    fn recalled_rect(&self, m: &Remembered, output: &Output, top: i32, now: Size<i32, Logical>) -> Option<Rectangle<i32, Logical>> {
        let area = self.content_area(output, top)?;
        let origin = self.space.output_geometry(output)?.loc;
        let at = m.rect.filter(|_| m.output == output.name()).map(|r| r.loc + origin);
        // Ohne gemerkte Größe füllte das Fenster maximiert schon die Fläche: dann zwei Drittel
        let two_thirds = || Size::from((area.size.w * 2 / 3, area.size.h * 2 / 3));
        let size = m.rect.map(|r| r.size).unwrap_or_else(|| if m.maximized { two_thirds() } else { now });
        Some(fit(area, size, at))
    }

    /// Vor dem ersten Bild: gemerkte Größe gleich mitteilen, damit die App nicht erst klein zeichnet
    pub fn hint_remembered(&mut self, w: &Window) {
        let Some(t) = w.toplevel() else { return };
        if WindowData::get(w).fullscreen.get().is_some() {
            return;
        }
        let Some(output) = self.active_output() else { return };
        let Some(m) = self.recall(w) else { return };
        let top = decorations::frame_top(w);
        let Some(area) = self.content_area(&output, top) else { return };
        let size = if m.maximized {
            Some(area.size)
        } else if let Some(s) = m.slot {
            self.usable_area(&output).map(|a| zone_rect(a, s.fraction()).size).map(|s| (s.w, s.h - top).into())
        } else {
            m.rect.map(|r| fit(area, r.size, None).size)
        };
        t.with_pending_state(|s| {
            if m.maximized {
                s.states.set(State::Maximized);
            } else {
                s.states.unset(State::Maximized);
            }
            s.size = size.or(s.size);
        });
    }

    /// Neues Fenster auf den gemerkten Stand setzen. `false`: nichts gemerkt, normal platzieren
    pub fn place_remembered(&mut self, w: &Window, output: &Output) -> bool {
        let Some(m) = self.recall(w) else { return false };
        let Some(t) = w.toplevel().cloned() else { return false };
        let now = w.geometry().size;
        let Some(r) = self.recalled_rect(&m, output, decorations::frame_top(w), now) else { return false };
        let data = WindowData::get(w);
        self.space.map_element(w.clone(), r.loc, true);
        let area = self.usable_area(output);
        if m.maximized {
            data.restore.set(Some(r));
            self.set_maximized(w, true);
        } else if let (Some(slot), Some(area)) = (m.slot, area) {
            data.restore.set(Some(r));
            self.snap_window(w, zone_rect(area, slot.fraction()), slot);
        } else {
            data.restore.set(None);
            t.with_pending_state(|s| {
                s.states.unset(State::Maximized);
                s.size = Some(r.size);
            });
            t.send_pending_configure();
        }
        true
    }

    /// Dasselbe für ein X11-Fenster vor dem Abbilden: Lage und Größe, und ob es maximiert war
    pub fn recall_x11(&self, x: &X11Surface, top: i32) -> Option<(Rectangle<i32, Logical>, bool)> {
        if x.is_fullscreen() || !eligible_x11(x) {
            return None;
        }
        let app = x.class();
        let windows = || self.space.elements().chain(self.minimized.iter().map(|(m, _)| m));
        if windows().any(|o| WindowData::get(o).main.get() && Self::app_id_of(o) == app) {
            return None;
        }
        let m = self.winmem.apps.get(&app)?;
        let output = self.active_output()?;
        Some((self.recalled_rect(m, &output, top, x.geometry().size)?, m.maximized))
    }

    /// Stand des Fensters merken, wenn er sich seit dem Öffnen geändert hat. Läuft bei jedem
    /// Commit, deshalb zuerst der billige Vergleich. Im Vollbild gilt weiter der Stand davor: Eine
    /// App, die von sich aus kein Vollbild kennt, käme aus einem gemerkten nicht mehr heraus.
    pub fn note_window(&mut self, w: &Window) {
        let d = WindowData::get(w);
        if !d.placed.get() || d.fullscreen.get().is_some() {
            return;
        }
        let Some(loc) = self.space.element_location(w) else { return };
        let (maximized, slot) = (decorations::is_maximized(w), d.snapped.get());
        let size = w.geometry().size;
        let free = if maximized || slot.is_some() { d.restore.get() } else { Some(Rectangle::new(loc, size)) };
        let free = free.filter(|r| big_enough(r.size));
        let now = (free, maximized, slot);
        let before = d.noted.replace(Some(now));
        if before == Some(now) || (free.is_none() && !maximized && slot.is_none()) {
            return;
        }
        // Der erste Stand ist der vom Öffnen. Ihn hat niemand gewählt
        if !self.claim_main(w) || before.is_none() {
            return;
        }
        let Some(output) = self.output_of_window(w) else { return };
        let origin = self.space.output_geometry(&output).unwrap_or_default().loc;
        let app = Self::app_id_of(w);
        let old = self.winmem.apps.get(&app);
        let rect = free.map(|r| Rectangle::new(r.loc - origin, r.size)).or_else(|| old.and_then(|o| o.rect));
        let new = Remembered { rect, output: output.name(), maximized, slot };
        if old != Some(&new) {
            self.winmem.apps.insert(app, new);
            self.winmem.dirty = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip_and_broken_files() {
        let m = Remembered {
            rect: Some(Rectangle::new((-5, 40).into(), (640, 480).into())),
            output: "DP-1".into(),
            maximized: false,
            slot: Some(Slot::LeftTwoThirds),
        };
        assert_eq!(Remembered::from_json(&m.to_json()), m);
        assert!(parse("kaputt").is_empty() && parse("[]").is_empty());
        let odd = parse(r#"{"a": {"rect": [0, 0, 3, 99999999999], "maximized": "ja"}, "b": 7}"#);
        assert_eq!(odd["a"], Remembered::default());
        assert_eq!(odd["b"], Remembered::default());
    }

    #[test]
    fn remembered_place_stays_on_a_smaller_screen() {
        let area = Rectangle::new((10, 50).into(), (800, 500).into());
        assert_eq!(fit(area, (400, 300).into(), Some((100, 90).into())), Rectangle::new((100, 90).into(), (400, 300).into()));
        assert_eq!(fit(area, (2000, 300).into(), Some((900, 900).into())), Rectangle::new((10, 250).into(), (800, 300).into()));
        assert_eq!(fit(area, (400, 300).into(), None).loc, (210, 150).into());
    }
}
