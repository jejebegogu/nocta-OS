//! Bildschirmskalierung (HiDPI, KI-COMP-006).
//!
//! Jeder Ausgang hat seinen eigenen Zoom ([`STEPS`], D-132). Unter 100 % zeichnen Programme (Qt,
//! Chromium) nicht kleiner. Sie bekommen deshalb das Doppelte gesagt ([`drawn_at`], D-233), und ihr
//! Bild wird genau auf die Hälfte verkleinert: je vier Bildpunkte werden einer, ohne zu verschmieren.
//! Leiste und Dock haben dazu eine eigene Größe ([`UI_STEPS`], D-215) und zeichnen sich immer selbst
//! passend. Gebrochene Werte bekommen Clients über wp_fractional_scale_v1, Fenster immer den ihres Bildschirms; Clients ohne das Protokoll rendern mit aufgerundeter Ganzzahl und werden
//! verkleinert. Quelle beim Start: `NOCTA_SCALE` (Tests, für alle), sonst in
//! `~/.config/nocta/display` das `scale=N` in der `output`-Zeile des Bildschirms (outputs.rs),
//! sonst die Zeile `scale=N` für alle, sonst 1. Zur Laufzeit setzt die IPC `set_scale`
//! (Einstellungen → Anzeige über nocta-ctl) den Wert sofort und speichert ihn.
//! Chrom und Glas werden in Gerätepixeln gerastert (decorations::raster_scale).

use crate::outputs::{conf_size, rearrange, OutputConf};
use crate::state::Nocta;
use nocta_i18n::{tf, tr};
use smithay::desktop::layer_map_for_output;
use smithay::output::{Output, Scale};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::Rectangle;
use smithay::wayland::compositor::{with_surface_tree_downward, TraversalAction};
use std::path::PathBuf;

/// Erlaubte Werte, alle in 1/120 darstellbar (wp_fractional_scale_v1)
pub const STEPS: [f64; 13] = [0.5, 0.6, 0.7, 0.75, 0.8, 0.9, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];

/// Größe von Leiste und Dock, zusätzlich zum Zoom
pub const UI_STEPS: [f64; 10] = [0.5, 0.6, 0.7, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5];

fn valid(s: f64) -> bool {
    STEPS.iter().any(|v| (v - s).abs() < 1e-6)
}

/// Smithay-Skalierung zu einem Wert
pub fn to_scale(s: f64) -> Scale {
    if s < 1.0 {
        Scale::Custom { advertised_integer: whole(s), fractional: s }
    } else if s.fract() == 0.0 {
        Scale::Integer(s as i32)
    } else {
        Scale::Fractional(s)
    }
}

/// In welcher Größe Programme bei einem Zoom zeichnen: unter 100 % doppelt so groß wie gezeigt
pub fn drawn_at(zoom: f64) -> f64 {
    if zoom < 1.0 {
        2.0 * zoom
    } else {
        zoom
    }
}

/// Dasselbe für alle, die nur ganze Faktoren können (ältere Programme, Fensterrahmen)
pub fn whole(zoom: f64) -> i32 {
    if zoom < 1.0 {
        (2.0 * zoom).round().max(1.0) as i32
    } else {
        zoom.ceil() as i32
    }
}

/// Skalierung eines Ausgangs; ist er nicht an, die eingestellte
pub fn scale_of(state: &Nocta, name: &str) -> f64 {
    let on = state.space.outputs().find(|o| o.name() == name);
    on.map(|o| o.current_scale().fractional_scale()).unwrap_or_else(|| configured_scale(name))
}

/// Einer Oberfläche (samt Unteroberflächen) mitteilen, wie groß sie zeichnen soll.
pub fn announce(surface: &WlSurface, zoom: f64) {
    announce_as(surface, whole(zoom), drawn_at(zoom));
}

/// Shell-Flächen: Leiste, Insel und Dock treffen jeden Zoom genau und bekommen ihn unverändert
pub fn announce_layer(surface: &WlSurface, namespace: &str, zoom: f64) {
    let exact = crate::decorations::follows_ui(namespace) || namespace == "nocta-island";
    announce_as(surface, whole(zoom), if exact { zoom } else { drawn_at(zoom) });
}

fn announce_as(surface: &WlSurface, int: i32, scale: f64) {
    with_surface_tree_downward(
        surface,
        (),
        |_, _, _| TraversalAction::DoChildren(()),
        |s, data, _| {
            smithay::wayland::compositor::send_surface_state(s, data, int, smithay::utils::Transform::Normal);
            smithay::wayland::fractional_scale::with_fractional_scale(data, |fs| fs.set_preferred_scale(scale));
        },
        |_, _, _| true,
    );
}

fn config_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("nocta").join("display"))
}

/// Wert aus der Konfigurationsdatei, wenn er erlaubt ist
pub fn parse_scale(v: &str) -> Option<f64> {
    v.trim().replace(',', ".").parse().ok().filter(|s| valid(*s))
}

/// Zeile `scale=N` (alle Bildschirme ohne eigenen Wert)
fn parse(text: &str) -> Option<f64> {
    text.lines().filter_map(|l| l.trim().strip_prefix("scale=")).find_map(parse_scale)
}

/// Vorgabe für Tests, gilt vor allem Gespeicherten
pub fn env_scale() -> Option<f64> {
    std::env::var("NOCTA_SCALE").ok().and_then(|v| parse_scale(&v))
}

/// Gespeicherte Skalierung eines Ausgangs
pub fn configured_scale(name: &str) -> f64 {
    let saved = || {
        let text = read_config()?;
        let own = crate::outputs::parse(&text).into_iter().find(|c| c.name == name).and_then(|c| c.scale);
        own.or_else(|| parse(&text))
    };
    env_scale().or_else(saved).unwrap_or(1.0)
}

/// Inhalt von `~/.config/nocta/display` (auch die `output`-Zeilen aus outputs.rs)
pub fn read_config() -> Option<String> {
    std::fs::read_to_string(config_path()?).ok()
}

pub fn write_config(text: &str) -> std::io::Result<()> {
    let Some(p) = config_path() else { return Ok(()) };
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(p, text)
}

// ---- Leiste, Dock und Übergang (D-215) --------------------------------------------------------

/// Zeilen `ui NAME FAKTOR`
fn parse_ui(text: &str) -> Vec<(String, f64)> {
    let line = |l: &str| {
        let mut it = l.split_whitespace();
        let name = it.next().filter(|w| *w == "ui").and_then(|_| it.next())?;
        let v = it.next()?.parse().ok()?;
        UI_STEPS.contains(&v).then(|| (name.to_string(), v))
    };
    text.lines().filter_map(line).collect()
}

/// Merker in der Datei: Werte unter 100 % sind schon wieder Zoom
const MARK: &str = "zoom=ab50";

/// Kurz (D-215) gab es unter 100 % nur Leiste und Dock, und ein kleiner Zoom wurde zu deren Größe.
/// Einmalig zurück: Die Größe wird wieder zum Zoom des ganzen Bildschirms, Leiste und Dock sehen
/// damit aus wie zuvor. `None`: nichts zu tun.
fn migrate(text: &str) -> Option<String> {
    if text.lines().any(|l| l.trim() == MARK) {
        return None;
    }
    let ui = parse_ui(text);
    let small = |n: &str| ui.iter().find(|u| u.0 == n).or_else(|| ui.iter().find(|u| u.0 == "*")).map(|u| u.1).filter(|v| *v < 1.0);
    let mut confs = crate::outputs::parse(text);
    let all = parse(text);
    let before = |c: &OutputConf| c.scale.or(all).unwrap_or(1.0);
    let after = |c: &OutputConf| small(&c.name).filter(|v| before(c) == 1.0 && valid(*v)).unwrap_or(before(c));
    let size = |c: &OutputConf, s: f64| c.mode.map(|(w, h, _)| crate::outputs::logical_size((w, h), c.transform, s));
    let old: Option<Vec<_>> = confs.iter().map(|c| Some(Rectangle::new(c.pos.into(), size(c, before(c))?))).collect();
    let new: Option<Vec<_>> = confs.iter().map(|c| size(c, after(c))).collect();
    let changed: Vec<String> = confs.iter().filter(|c| after(c) != before(c)).map(|c| c.name.clone()).collect();
    if !changed.is_empty() {
        let locs = old.zip(new).map(|(old, new)| rearrange(&old, &new));
        for (i, c) in confs.iter_mut().enumerate() {
            c.scale = Some(after(c));
            c.pos = locs.as_ref().map_or(c.pos, |l| l[i]);
        }
    }
    let gone = |l: &str| parse_ui(l).iter().any(|u| changed.contains(&u.0) || (u.0 == "*" && u.1 < 1.0 && !changed.is_empty()));
    let kept: String =
        text.lines().filter(|l| !l.trim().is_empty() && !l.trim().starts_with("output ") && !gone(l)).map(|l| format!("{l}\n")).collect();
    Some(format!("{MARK}\n{kept}{}", crate::outputs::format(&confs)))
}

/// Beim Start: alte Werte umschreiben, Größe von Leiste und Dock und den Übergang lesen
pub fn load(state: &mut Nocta) {
    let Some(mut text) = read_config() else { return };
    if let Some(new) = migrate(&text) {
        if let Err(e) = write_config(&new) {
            tracing::warn!("Zoom nicht umgeschrieben: {e}");
        }
        text = new;
    }
    state.outputs_ui.ui = parse_ui(&text);
    let span = text.lines().find_map(|l| crate::crossing::Span::from_id(l.trim().strip_prefix("span=")?));
    state.outputs_ui.span = span.unwrap_or_default();
}

/// Eine Zeile ersetzen (`old` erkennt die bisherige), übrige behalten
fn replace_line(old: impl Fn(&str) -> bool, new: &str) -> Result<(), String> {
    let mut text: String =
        read_config().unwrap_or_default().lines().filter(|l| !old(l) && !l.trim().is_empty()).map(|l| format!("{l}\n")).collect();
    text = format!("{new}\n{text}");
    write_config(&text).map_err(|e| tf!("Nicht gespeichert: {e}", "Not saved: {e}"))
}

/// Größe von Leiste und Dock auf einem Bildschirm
pub fn ui_of(state: &Nocta, name: &str) -> f64 {
    let find = |n: &str| state.outputs_ui.ui.iter().find(|u| u.0 == n).map(|u| u.1);
    find(name).or_else(|| find("*")).unwrap_or(1.0)
}

/// Größe von Leiste und Dock ändern; beide lesen die Datei und zeichnen sich neu
pub fn set_ui(state: &mut Nocta, name: &str, v: f64) -> Result<(), String> {
    let Some(v) = UI_STEPS.into_iter().find(|s| (s - v).abs() < 1e-6) else {
        return Err(tf!("Größe {v} nicht erlaubt (erlaubt: {UI_STEPS:?})", "Size {v} not allowed (allowed: {UI_STEPS:?})"));
    };
    if !state.space.outputs().any(|o| o.name() == name) {
        return Err(tf!("Bildschirm {name} ist nicht an", "Display {name} is not on"));
    }
    state.outputs_ui.ui.retain(|u| u.0 != name);
    state.outputs_ui.ui.push((name.into(), v));
    state.needs_redraw = true;
    replace_line(|l| parse_ui(l).iter().any(|u| u.0 == name), &format!("ui {name} {v}"))
}

/// Wie der Zeiger zwischen den Bildschirmen wechselt
pub fn set_span(state: &mut Nocta, id: &str) -> Result<(), String> {
    let span = crate::crossing::Span::from_id(id).ok_or_else(|| tf!("Unbekannter Übergang: {id}", "Unknown crossing: {id}"))?;
    state.outputs_ui.span = span;
    replace_line(|l| l.trim().starts_with("span="), &format!("span={id}"))
}

/// `scale=` ersetzen, übrige Zeilen (Bildschirme) behalten
fn save_all(scale: f64) -> std::io::Result<()> {
    let old = read_config().unwrap_or_default();
    let mut text = format!("scale={scale}\n");
    for l in old.lines().filter(|l| !l.trim().starts_with("scale=") && !l.trim().is_empty()) {
        text += l;
        text.push('\n');
    }
    write_config(&text)
}

/// Skalierung beim Anlegen eines Ausgangs (None = 1, unverändert)
pub fn initial(name: &str) -> Option<Scale> {
    let s = configured_scale(name);
    (s != 1.0).then(|| to_scale(s))
}

impl Nocta {
    /// Zoom eines Ausgangs ändern (`only`), ohne Namen aller: Ausgänge neu anordnen, Shell-Flächen
    /// und maximierte Fenster an die neue logische Größe anpassen, Wert speichern. Jedes Fenster
    /// bleibt auf seinem Bildschirm.
    pub fn set_scale(&mut self, scale: f64, only: Option<&str>) -> Result<(), String> {
        if !valid(scale) {
            return Err(tf!("Skalierung {scale} nicht erlaubt (erlaubt: {STEPS:?})", "Scale {scale} not allowed (allowed: {STEPS:?})"));
        }
        if self.outputs_ui.trial.is_some() {
            return Err(tr("Erst die laufende Änderung an den Bildschirmen beibehalten oder zurücksetzen").into());
        }
        if let Some(n) = only.filter(|n| !self.space.outputs().any(|o| o.name() == *n)) {
            return Err(tf!("Bildschirm {n} ist nicht an", "Display {n} is not on"));
        }
        let mut conf = crate::outputs::current(self);
        rescale(self, &mut conf, scale, only);
        let mut remembered = std::mem::take(crate::projection::remembered_layout(self));
        rescale(self, &mut remembered, scale, only);
        *crate::projection::remembered_layout(self) = remembered;
        let homes = crate::projection::homes(self);
        use crate::watchdog::{stage, Stage};
        stage(Stage::ScaleOutputs);
        let outputs: Vec<Output> = self.space.outputs().cloned().collect();
        for c in &conf {
            let (Some(o), Some(s)) = (outputs.iter().find(|o| o.name() == c.name), c.scale) else { continue };
            o.change_current_state(None, None, Some(to_scale(s)), Some(c.pos.into()));
            self.space.map_output(o, c.pos);
        }
        // Ein Fenster ist jetzt vielleicht breiter als sein Bildschirm und ragt überwiegend auf
        // den Nachbarn: Bis es angepasst ist, zählt der Bildschirm von vorher
        self.window_homes =
            homes.iter().filter_map(|h| Some((h.window.clone(), outputs.iter().find(|o| o.name() == h.output)?.clone()))).collect();
        crate::projection::go_home(self, homes);
        self.relayout_outputs();
        self.window_homes.clear();
        stage(Stage::ScaleSave);
        let saved = if only.is_none() { save_all(scale) } else { Ok(()) };
        saved
            .map_err(|e| e.to_string())
            .and_then(|_| crate::outputs::confirm(self))
            .map_err(|e| tf!("Skalierung gesetzt, aber nicht gespeichert: {e}", "Scale set but not saved: {e}"))
    }

    /// Skalierung für eine Oberfläche: die des Bildschirms, auf dem ihr Fenster, ihre
    /// Shell-Fläche oder ihr Sperrbild liegt. Noch nirgends: der Bildschirm mit dem Zeiger.
    pub fn scale_for_surface(&self, surface: &WlSurface) -> f64 {
        use smithay::desktop::{find_popup_root_surface, WindowSurfaceType};
        let mut root = surface.clone();
        while let Some(p) = smithay::wayland::compositor::get_parent(&root) {
            root = p;
        }
        if let Some(p) = self.popups.find_popup(&root) {
            root = find_popup_root_surface(&p).unwrap_or(root);
        }
        let layer = |o: &&Output| layer_map_for_output(o).layer_for_surface(&root, WindowSurfaceType::TOPLEVEL).is_some();
        // Neue Fenster liegen bis zu ihrem ersten Bild vorläufig am Ursprung
        let window = self.window_for_surface(&root).filter(|w| crate::decorations::WindowData::get(w).placed.get());
        window
            .and_then(|w| self.output_of_window(&w))
            .or_else(|| self.space.outputs().find(layer).cloned())
            .or_else(|| self.lock.output_of(&root))
            .or_else(|| self.active_output())
            .map_or(1.0, |o| o.current_scale().fractional_scale())
    }

    /// Fenstern, die auf einen Bildschirm mit anderem Zoom gewandert sind, den neuen mitteilen.
    pub fn announce_window_scales(&self) {
        for w in self.space.elements() {
            let data = crate::decorations::WindowData::get(w);
            let (Some(t), true) = (w.toplevel(), data.placed.get()) else { continue };
            let Some(scale) = self.output_of_window(w).map(|o| o.current_scale().fractional_scale()) else { continue };
            if data.scale.replace(scale) != scale {
                announce(t.wl_surface(), scale);
                for (p, _) in smithay::desktop::PopupManager::popups_for_surface(t.wl_surface()) {
                    announce(p.wl_surface(), scale);
                }
            }
        }
    }

    /// Nach jeder Änderung an Bildschirmen (Skalierung, Modus, Drehung, Anordnung): Shell-Flächen
    /// neu anordnen, maximierte Fenster an den neuen nutzbaren Bereich anpassen, andere Fenster in
    /// einen Bildschirm holen, Zeiger auf einen Bildschirm setzen.
    pub fn relayout_outputs(&mut self) {
        use crate::watchdog::{stage, Stage};
        let outputs: Vec<Output> = self.space.outputs().cloned().collect();
        for o in &outputs {
            stage(Stage::ScaleLayers);
            let scale = o.current_scale().fractional_scale();
            layer_map_for_output(o).arrange();
            for l in layer_map_for_output(o).layers() {
                announce_layer(l.wl_surface(), l.namespace(), scale);
                l.layer_surface().send_pending_configure();
            }
        }
        // Maximierte Fenster auf den neuen nutzbaren Bereich bringen, andere in den Bildschirm holen
        stage(Stage::ScaleWindows);
        let windows: Vec<_> = self.space.elements().cloned().collect();
        for w in windows {
            if crate::decorations::is_maximized(&w) {
                // Wiederherstellungsgröße bleibt erhalten: nur die maximierte Größe neu setzen
                self.set_maximized(&w, true);
            } else if let (Some(loc), Some(out)) = (self.space.element_location(&w), self.output_of_window(&w)) {
                if let Some(area) = self.usable_area(&out) {
                    let top = area.loc.y + crate::decorations::titlebar_height();
                    // Passt das Fenster nicht mehr in den Bereich, um den Überstand verkleinern
                    // (der Client zeichnet in der neuen Größe nach; Position gilt für die neue Größe)
                    let mut size = w.geometry().size;
                    let (max_w, max_h) = (area.size.w, area.loc.y + area.size.h - top);
                    if size.w > max_w || size.h > max_h {
                        size = (size.w.min(max_w), size.h.min(max_h)).into();
                        if let Some(t) = w.toplevel() {
                            t.with_pending_state(|s| s.size = Some(size));
                        }
                    }
                    let nx = loc.x.clamp(area.loc.x, (area.loc.x + area.size.w - size.w).max(area.loc.x));
                    // Obergrenze nie unter der Untergrenze: ein Fenster, das höher als der Bereich ist,
                    // ließ clamp sonst abstürzen (min > max, VM-Lauf zu 7202b7c, set_scale 2 unter DRM)
                    let ny = loc.y.clamp(top, (area.loc.y + area.size.h - size.h).max(top));
                    self.relocate(&w, (nx, ny));
                }
            }
            if let Some(t) = w.toplevel() {
                t.send_pending_configure();
            }
        }
        self.announce_window_scales();
        // Zeiger auf einem Bildschirm halten
        if self.output_at(self.pointer_location).is_none() {
            if let Some(g) = self.primary_output().and_then(|o| self.space.output_geometry(&o)) {
                self.pointer_location = (g.loc + smithay::utils::Point::from((g.size.w / 2, g.size.h / 2))).to_f64();
            }
        }
        self.space.refresh();
        self.needs_redraw = true;
    }
}

/// Zoom in einer Anordnung ändern und die Bildschirme wieder aneinanderlegen
fn rescale(state: &Nocta, conf: &mut [OutputConf], scale: f64, only: Option<&str>) {
    let old: Vec<_> = conf.iter().map(|c| Rectangle::new(c.pos.into(), conf_size(state, c))).collect();
    for c in conf.iter_mut().filter(|c| only.is_none_or(|n| n == c.name)) {
        c.scale = Some(scale);
    }
    let sizes: Vec<_> = conf.iter().map(|c| conf_size(state, c)).collect();
    for (c, p) in conf.iter_mut().zip(rearrange(&old, &sizes)) {
        c.pos = p;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_scale_line() {
        assert_eq!(super::parse("# Nocta\nscale=2\n"), Some(2.0));
        assert_eq!(super::parse("scale=1,5"), Some(1.5));
        assert_eq!(super::parse("scale=1.3"), None);
        assert_eq!(super::parse("scale=9"), None);
        assert_eq!(super::parse(""), None);
        assert_eq!(super::parse("scale=0.8"), Some(0.8));
    }

    /// Unter 100 % wird jedes Bild genau halbiert, und kein Programm soll unter 100 % zeichnen
    #[test]
    fn small_zoom_is_drawn_twice_as_large() {
        for z in super::STEPS {
            let d = super::drawn_at(z);
            assert!(d >= 1.0 && (d == z || d == 2.0 * z), "{z}: {d}");
            assert!((d * 120.0 - (d * 120.0).round()).abs() < 1e-9, "{z}: in 1/120 darstellbar");
            assert!(super::whole(z) >= 1 && super::to_scale(z).fractional_scale() == z);
        }
        assert_eq!([0.5, 0.75, 1.0, 1.25, 2.0].map(super::whole), [1, 2, 1, 2, 2]);
    }

    #[test]
    fn size_of_bar_and_dock_becomes_the_zoom_again() {
        let old = "ui HDMI-A-1 0.75\nspan=equal\noutput DP-3 mode=3440x1440@143923 pos=1920,0 transform=normal scale=1 primary\n\
                   output HDMI-A-1 mode=1920x1080@60000 pos=0,0 transform=normal scale=1\n";
        let new = super::migrate(old).unwrap();
        assert_eq!(super::parse_ui(&new), []);
        assert!(new.contains("span=equal\n"), "{new}");
        assert!(new.contains("output DP-3 mode=3440x1440@143923 pos=2560,0 transform=normal scale=1 primary"), "{new}");
        assert!(new.contains("output HDMI-A-1 mode=1920x1080@60000 pos=0,0 transform=normal scale=0.75"), "{new}");
        assert_eq!(super::migrate(&new), None, "einmal genügt");
        // Größer gestellte Leiste und ein schon gewählter Zoom bleiben
        let own = "ui A 1.25\nui B 0.8\noutput A pos=0,0 transform=normal scale=1\noutput B pos=1920,0 transform=normal scale=1.5\n";
        let new = super::migrate(own).unwrap();
        assert_eq!(super::parse_ui(&new).len(), 2, "{new}");
        assert!(new.contains("scale=1.5"), "{new}");
    }
}
