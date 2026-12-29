//! Bildschirm-Konfiguration: Auflösung und Bildwiederholrate, Anordnung mehrerer Bildschirme,
//! Hauptbildschirm, Drehung – und „Bildschirme identifizieren“.
//!
//! Änderungen aus den Einstellungen laufen als **Probe** (`apply_outputs` mit `trial`): Der
//! Compositor merkt sich die vorige Konfiguration und stellt sie nach [`TRIAL_SECS`] Sekunden
//! selbst wieder her, wenn niemand `confirm_outputs` schickt. Das hängt bewusst nicht an der
//! Einstellungen-App: Bleibt der Bildschirm schwarz oder stürzt die App ab, kommt das alte Bild
//! trotzdem zurück. Erst die Bestätigung speichert nach `~/.config/nocta/display`.
//!
//! Hauptbildschirm = erster Ausgang im Space (`Nocta::primary_output`): dort landen neue
//! Fenster ohne Zeigerbezug und der Zeiger beim Start.
//!
//! Gespeichert wird je Anschluss eine Zeile (neben `scale=`):
//! `output HDMI-A-1 mode=2560x1440@143912 pos=0,0 transform=90 primary`
//! (Bildwiederholrate in mHz, Position logisch, Drehung gegen den Uhrzeigersinn wie wl_output).

use crate::render::NoctaElement;
use crate::state::{Backend, Nocta};
use nocta_i18n::{tf, tr};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::ImportMem;
use smithay::output::{Mode, Output};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::EventLoop;
use smithay::utils::{Logical, Rectangle, Size, Transform};
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Sekunden, nach denen eine unbestätigte Änderung zurückgesetzt wird
pub const TRIAL_SECS: u64 = 15;

/// Probezeit; `NOCTA_OUTPUT_TRIAL_SECS` verkürzt sie für Tests
pub fn trial_secs() -> u64 {
    std::env::var("NOCTA_OUTPUT_TRIAL_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(TRIAL_SECS)
}

/// Gewünschter Zustand eines Bildschirms
#[derive(Debug, Clone, PartialEq)]
pub struct OutputConf {
    pub name: String,
    /// Breite, Höhe (Pixel), Bildwiederholrate (mHz); None = bevorzugter Modus
    pub mode: Option<(i32, i32, i32)>,
    /// Linke obere Ecke, logisch
    pub pos: (i32, i32),
    pub transform: Transform,
    /// Zoom (display.rs); None = unverändert lassen
    pub scale: Option<f64>,
    pub primary: bool,
    /// Variable Bildwiederholrate (nur DRM mit fähigem Bildschirm)
    pub vrr: bool,
}

pub struct Trial {
    pub previous: Vec<OutputConf>,
    pub deadline: Instant,
}

pub struct Identify {
    since: Instant,
    /// Aus: Zeitpunkt des Ausschaltens (Ausblenden läuft noch)
    off_at: Option<Instant>,
    /// Kennzeichnung endet automatisch, wenn kein Fenster dieser App mehr offen ist
    app_id: Option<String>,
}

type BadgeCache = HashMap<String, (String, i32, MemoryRenderBuffer, (i32, i32))>;

#[derive(Default)]
pub struct OutputsUi {
    pub trial: Option<Trial>,
    /// Wie der Zeiger zwischen den Bildschirmen wechselt
    pub span: crate::crossing::Span,
    /// Größe von Leiste und Dock je Bildschirm (`*`: alle übrigen)
    pub ui: Vec<(String, f64)>,
    identify: Option<Identify>,
    badges: RefCell<BadgeCache>,
}

// ---- Drehung ----------------------------------------------------------------------------------

pub fn transform_name(t: Transform) -> &'static str {
    match t {
        Transform::Normal => "normal",
        Transform::_90 => "90",
        Transform::_180 => "180",
        Transform::_270 => "270",
        Transform::Flipped => "flipped",
        Transform::Flipped90 => "flipped-90",
        Transform::Flipped180 => "flipped-180",
        Transform::Flipped270 => "flipped-270",
    }
}

pub fn parse_transform(s: &str) -> Option<Transform> {
    Some(match s {
        "normal" | "0" => Transform::Normal,
        "90" => Transform::_90,
        "180" => Transform::_180,
        "270" => Transform::_270,
        "flipped" => Transform::Flipped,
        "flipped-90" => Transform::Flipped90,
        "flipped-180" => Transform::Flipped180,
        "flipped-270" => Transform::Flipped270,
        _ => return None,
    })
}

// ---- Konfigurationsdatei ----------------------------------------------------------------------

/// `output …`-Zeilen lesen (ungültige Zeilen werden übergangen)
pub fn parse(text: &str) -> Vec<OutputConf> {
    text.lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            if it.next()? != "output" {
                return None;
            }
            let mut c = OutputConf {
                name: it.next()?.to_string(),
                mode: None,
                pos: (0, 0),
                transform: Transform::Normal,
                scale: None,
                primary: false,
                vrr: false,
            };
            for tok in it {
                if tok == "primary" {
                    c.primary = true;
                } else if tok == "vrr" {
                    c.vrr = true;
                } else if let Some(v) = tok.strip_prefix("mode=") {
                    let (size, hz) = v.split_once('@')?;
                    let (w, h) = size.split_once('x')?;
                    c.mode = Some((w.parse().ok()?, h.parse().ok()?, hz.parse().ok()?));
                } else if let Some(v) = tok.strip_prefix("pos=") {
                    let (x, y) = v.split_once(',')?;
                    c.pos = (x.parse().ok()?, y.parse().ok()?);
                } else if let Some(v) = tok.strip_prefix("transform=") {
                    c.transform = parse_transform(v)?;
                } else if let Some(v) = tok.strip_prefix("scale=") {
                    c.scale = crate::display::parse_scale(v);
                }
            }
            Some(c)
        })
        .collect()
}

pub fn format(confs: &[OutputConf]) -> String {
    confs
        .iter()
        .map(|c| {
            let mut l = format!("output {}", c.name);
            if let Some((w, h, r)) = c.mode {
                l += &format!(" mode={w}x{h}@{r}");
            }
            l += &format!(" pos={},{} transform={}", c.pos.0, c.pos.1, transform_name(c.transform));
            if let Some(s) = c.scale {
                l += &format!(" scale={s}");
            }
            if c.primary {
                l += " primary";
            }
            if c.vrr {
                l += " vrr";
            }
            l + "\n"
        })
        .collect()
}

fn saved() -> Vec<OutputConf> {
    let mut confs = crate::display::read_config().map(|t| parse(&t)).unwrap_or_default();
    if crate::display::env_scale().is_some() {
        confs.iter_mut().for_each(|c| c.scale = None);
    }
    confs
}

/// Gespeicherte Zeilen für die aktuellen Bildschirme ersetzen; Zeilen anderer (gerade nicht
/// angeschlossener) Bildschirme bleiben erhalten.
pub fn save(confs: &[OutputConf]) -> std::io::Result<()> {
    let text = crate::display::read_config().unwrap_or_default();
    let mut keep: Vec<String> = text
        .lines()
        .filter(|l| {
            let mut it = l.split_whitespace();
            !(it.next() == Some("output") && it.next().is_some_and(|n| confs.iter().any(|c| c.name == n)))
        })
        .map(str::to_string)
        .collect();
    keep.retain(|l| !l.trim().is_empty());
    let mut out = keep.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    out += &format(confs);
    crate::display::write_config(&out)
}

// ---- Zustand lesen ----------------------------------------------------------------------------

/// Logische Größe eines Bildschirms bei Modus, Drehung und Skalierung
pub fn logical_size(mode: (i32, i32), transform: Transform, scale: f64) -> Size<i32, Logical> {
    let s = transform.transform_size(Size::<i32, Logical>::from(mode));
    ((s.w as f64 / scale).round() as i32, (s.h as f64 / scale).round() as i32).into()
}

/// Aktuelle Konfiguration, Hauptbildschirm zuerst (Reihenfolge des Space)
pub fn current(state: &Nocta) -> Vec<OutputConf> {
    state
        .space
        .outputs()
        .enumerate()
        .map(|(i, o)| {
            let loc = state.space.output_geometry(o).map(|g| (g.loc.x, g.loc.y)).unwrap_or((0, 0));
            OutputConf {
                name: o.name(),
                mode: o.current_mode().map(|m| (m.size.w, m.size.h, m.refresh)),
                pos: loc,
                transform: o.current_transform(),
                scale: Some(o.current_scale().fractional_scale()),
                primary: i == 0,
                vrr: vrr_enabled(state, o),
            }
        })
        .collect()
}

/// VRR-Fähigkeit eines Bildschirms ("supported", "modeset", "unsupported")
pub fn vrr_support(state: &Nocta, output: &Output) -> &'static str {
    match &state.backend {
        Backend::Drm(b) => crate::drm::vrr_support(b, output),
        _ => "unsupported",
    }
}

pub fn vrr_enabled(state: &Nocta, output: &Output) -> bool {
    match &state.backend {
        Backend::Drm(b) => crate::drm::vrr_enabled(b, output),
        _ => false,
    }
}

/// Modi, die der Bildschirm kann (größte zuerst, je Größe höchste Rate zuerst)
pub fn modes(state: &Nocta, output: &Output) -> Vec<Mode> {
    let mut m = match &state.backend {
        Backend::Drm(b) => crate::drm::modes(b, output),
        Backend::Headless(b) => crate::headless::modes(b, output),
        _ => output.current_mode().into_iter().collect(),
    };
    m.sort_by_key(|x| std::cmp::Reverse((x.size.w as i64 * x.size.h as i64, x.size.w, x.refresh)));
    m.dedup();
    m
}

/// Nummer für „Identifizieren“ und die Einstellungen: Hauptbildschirm 1, dann von links nach
/// rechts, oben vor unten.
pub fn numbers(state: &Nocta) -> Vec<(Output, usize)> {
    let mut outs: Vec<(Output, (i32, i32))> =
        state.space.outputs().map(|o| (o.clone(), state.space.output_geometry(o).map(|g| (g.loc.x, g.loc.y)).unwrap_or((0, 0)))).collect();
    let primary = outs.first().map(|(o, _)| o.clone());
    outs.sort_by_key(|(o, (x, y))| (Some(o) != primary.as_ref(), *x, *y));
    outs.into_iter().enumerate().map(|(i, (o, _))| (o, i + 1)).collect()
}

/// Logische Größe, die ein Bildschirm mit dieser Konfiguration hat
pub fn conf_size(state: &Nocta, c: &OutputConf) -> Size<i32, Logical> {
    let now = || state.space.outputs().find(|o| o.name() == c.name).and_then(|o| o.current_mode()).map(|m| (m.size.w, m.size.h));
    let mode = c.mode.map(|(w, h, _)| (w, h)).or_else(now).unwrap_or((0, 0));
    logical_size(mode, c.transform, c.scale.unwrap_or_else(|| crate::display::scale_of(state, &c.name)))
}

/// Bildschirme mit neuen Größen so hinlegen, dass Nachbarn Nachbarn bleiben: Der erste bleibt
/// liegen, die anderen rücken an dieselbe Kante wie vorher. Bündige und mittige Ausrichtung
/// bleibt, sonst wandert die Lage entlang der Kante anteilig mit. Wo das nicht geht, zählt die
/// nächste freie Kante. Ergebnis ohne Überlappung und zusammenhängend, Ursprung (0, 0).
pub fn rearrange(old: &[Rectangle<i32, Logical>], sizes: &[Size<i32, Logical>]) -> Vec<(i32, i32)> {
    // Lage entlang der gemeinsamen Kante: (Start, Länge) von Nachbar p und Bildschirm n
    fn along(p: (i32, i32), n: (i32, i32), p2: (i32, i32), len: i32) -> i32 {
        let at = if n.0 == p.0 {
            p2.0
        } else if n.0 + n.1 == p.0 + p.1 {
            p2.0 + p2.1 - len
        } else if (2 * (n.0 - p.0) - (p.1 - n.1)).abs() <= 2 {
            p2.0 + (p2.1 - len) / 2
        } else {
            p2.0 + ((n.0 - p.0) as f64 * p2.1 as f64 / p.1.max(1) as f64).round() as i32
        };
        at.clamp(p2.0 - len + 1, p2.0 + p2.1 - 1)
    }
    let mut new: Vec<Option<Rectangle<i32, Logical>>> = vec![None; old.len()];
    let free = |new: &[Option<Rectangle<i32, Logical>>], r: &Rectangle<i32, Logical>| !new.iter().flatten().any(|o| o.overlaps(*r));
    let (Some(first), Some(size)) = (old.first(), sizes.first()) else { return Vec::new() };
    new[0] = Some(Rectangle::new(first.loc, *size));
    // Von den schon liegenden zu ihren Nachbarn
    let mut queue = vec![0];
    let mut i = 0;
    while i < queue.len() {
        let (a, Some(p)) = (old[queue[i]], new[queue[i]]) else { break };
        i += 1;
        for n in 0..old.len() {
            let (b, s) = (old[n], sizes[n]);
            if new[n].is_some() {
                continue;
            }
            let beside = a.loc.y < b.loc.y + b.size.h && b.loc.y < a.loc.y + a.size.h;
            let stacked = a.loc.x < b.loc.x + b.size.w && b.loc.x < a.loc.x + a.size.w;
            let y = along((a.loc.y, a.size.h), (b.loc.y, b.size.h), (p.loc.y, p.size.h), s.h);
            let x = along((a.loc.x, a.size.w), (b.loc.x, b.size.w), (p.loc.x, p.size.w), s.w);
            let loc = if beside && b.loc.x == a.loc.x + a.size.w {
                (p.loc.x + p.size.w, y)
            } else if beside && b.loc.x + b.size.w == a.loc.x {
                (p.loc.x - s.w, y)
            } else if stacked && b.loc.y == a.loc.y + a.size.h {
                (x, p.loc.y + p.size.h)
            } else if stacked && b.loc.y + b.size.h == a.loc.y {
                (x, p.loc.y - s.h)
            } else {
                continue;
            };
            let r = Rectangle::new(loc.into(), s);
            if free(&new, &r) {
                new[n] = Some(r);
                queue.push(n);
            }
        }
    }
    // Übrige an die nächste freie Kante
    for n in 0..old.len() {
        if new[n].is_some() {
            continue;
        }
        let (want, s) = (old[n].loc, sizes[n]);
        let placed: Vec<_> = new.iter().flatten().copied().collect();
        let best = placed
            .iter()
            .flat_map(|p| {
                let y = want.y.clamp(p.loc.y - s.h + 1, p.loc.y + p.size.h - 1);
                let x = want.x.clamp(p.loc.x - s.w + 1, p.loc.x + p.size.w - 1);
                let (right, below) = (p.loc.x + p.size.w, p.loc.y + p.size.h);
                // Oben bündig rechts daneben: für den am weitesten rechts liegenden immer frei
                [(right, y), (p.loc.x - s.w, y), (x, below), (x, p.loc.y - s.h), (right, p.loc.y)]
            })
            .map(|l| Rectangle::new(l.into(), s))
            .filter(|r| free(&new, r))
            .min_by_key(|r| (r.loc.x - want.x).pow(2) as i64 + (r.loc.y - want.y).pow(2) as i64);
        new[n] = best;
    }
    let locs: Vec<_> = new.iter().zip(old).map(|(r, o)| r.map_or(o.loc, |r| r.loc)).collect();
    let (x0, y0) = (locs.iter().map(|l| l.x).min().unwrap_or(0), locs.iter().map(|l| l.y).min().unwrap_or(0));
    locs.into_iter().map(|l| (l.x - x0, l.y - y0)).collect()
}

// ---- Prüfen und anwenden ----------------------------------------------------------------------

/// Bildschirme dürfen sich nicht überlappen und müssen zusammenhängen (sonst bliebe der Zeiger
/// an einer Lücke hängen).
pub fn validate_layout(rects: &[(String, Rectangle<i32, Logical>)]) -> Result<(), String> {
    for (i, (na, a)) in rects.iter().enumerate() {
        for (nb, b) in &rects[i + 1..] {
            if a.overlaps(*b) {
                return Err(tf!("{na} und {nb} überlappen sich", "{na} and {nb} overlap"));
            }
        }
    }
    if rects.len() > 1 {
        let touches = |a: &Rectangle<i32, Logical>, b: &Rectangle<i32, Logical>| {
            let (ax1, ay1, bx1, by1) = (a.loc.x + a.size.w, a.loc.y + a.size.h, b.loc.x + b.size.w, b.loc.y + b.size.h);
            let x_overlap = a.loc.x.max(b.loc.x) < ax1.min(bx1);
            let y_overlap = a.loc.y.max(b.loc.y) < ay1.min(by1);
            (x_overlap && (ay1 == b.loc.y || by1 == a.loc.y)) || (y_overlap && (ax1 == b.loc.x || bx1 == a.loc.x))
        };
        let mut seen = vec![false; rects.len()];
        let mut stack = vec![0];
        seen[0] = true;
        while let Some(i) = stack.pop() {
            for j in 0..rects.len() {
                if !seen[j] && touches(&rects[i].1, &rects[j].1) {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        if let Some(j) = seen.iter().position(|s| !s) {
            return Err(tf!("{} berührt keinen anderen Bildschirm", "{} doesn't touch any other display", rects[j].0));
        }
    }
    Ok(())
}

/// Konfiguration prüfen und vervollständigen: unbekannte Bildschirme weglassen, fehlende
/// unverändert übernehmen, Modus gegen die Modusliste prüfen, Ursprung auf (0, 0) schieben,
/// Hauptbildschirm zuerst.
fn resolve(state: &Nocta, wanted: &[OutputConf]) -> Result<Vec<(Output, OutputConf)>, String> {
    let cur = current(state);
    let mut out = Vec::new();
    for o in state.space.outputs() {
        let name = o.name();
        let mut c = wanted.iter().find(|c| c.name == name).or_else(|| cur.iter().find(|c| c.name == name)).cloned().unwrap();
        if let Some((w, h, r)) = c.mode {
            let ms = modes(state, o);
            if !ms.iter().any(|m| (m.size.w, m.size.h, m.refresh) == (w, h, r)) {
                // Rate leicht abweichend (z. B. gespeichert 59951, jetzt 59950): nächstliegende nehmen
                let near = ms.iter().filter(|m| (m.size.w, m.size.h) == (w, h)).min_by_key(|m| (m.refresh - r).abs());
                match near {
                    Some(m) if (m.refresh - r).abs() <= 500 => c.mode = Some((w, h, m.refresh)),
                    _ => {
                        return Err(tf!("{name} kann {w}×{h} bei {:.2} Hz nicht", "{name} can't do {w}×{h} at {:.2} Hz", r as f64 / 1000.0))
                    }
                }
            }
        }
        c.scale = c.scale.or(Some(o.current_scale().fractional_scale()));
        out.push((o.clone(), c));
    }
    if out.is_empty() {
        return Err(tr("kein Bildschirm").into());
    }
    // Genau ein Hauptbildschirm: der gewünschte, sonst der bisherige
    let want_primary = wanted.iter().find(|c| c.primary).map(|c| c.name.clone());
    let primary = want_primary.filter(|n| out.iter().any(|(_, c)| &c.name == n)).unwrap_or_else(|| cur[0].name.clone());
    for (_, c) in out.iter_mut() {
        c.primary = c.name == primary;
    }
    out.sort_by_key(|(_, c)| !c.primary);
    // Rechtecke prüfen, Ursprung nach (0, 0)
    let rects: Vec<(String, Rectangle<i32, Logical>)> = out
        .iter()
        .map(|(o, c)| {
            let m = c.mode.map(|(w, h, _)| (w, h)).or_else(|| o.current_mode().map(|m| (m.size.w, m.size.h))).unwrap_or((0, 0));
            (c.name.clone(), Rectangle::new(c.pos.into(), logical_size(m, c.transform, c.scale.unwrap_or(1.0))))
        })
        .collect();
    validate_layout(&rects)?;
    let min_x = rects.iter().map(|(_, r)| r.loc.x).min().unwrap_or(0);
    let min_y = rects.iter().map(|(_, r)| r.loc.y).min().unwrap_or(0);
    for (_, c) in out.iter_mut() {
        c.pos = (c.pos.0 - min_x, c.pos.1 - min_y);
    }
    Ok(out)
}

/// Konfiguration sofort anwenden (ohne Speichern, ohne Probezeit).
pub fn apply(state: &mut Nocta, wanted: &[OutputConf]) -> Result<(), String> {
    let resolved = resolve(state, wanted)?;
    for (o, c) in &resolved {
        if let Some((w, h, r)) = c.mode {
            let m = Mode { size: (w, h).into(), refresh: r };
            if o.current_mode() != Some(m) {
                set_mode(state, o, m)?;
            }
        }
        if o.current_transform() != c.transform {
            o.change_current_state(None, Some(c.transform), None, None);
        }
        if let Some(s) = c.scale.filter(|s| *s != o.current_scale().fractional_scale()) {
            o.change_current_state(None, None, Some(crate::display::to_scale(s)), None);
        }
        if vrr_enabled(state, o) != c.vrr {
            match &mut state.backend {
                Backend::Drm(b) => crate::drm::set_vrr(b, o, c.vrr)?,
                _ if c.vrr => return Err(tr("Variable Bildwiederholrate gibt es nur direkt auf der Grafikkarte (DRM)").into()),
                _ => {}
            }
        }
    }
    // Moduswechsel kann die Gamma-Tabelle zurücksetzen
    crate::night::reapply(state);
    // Neu einordnen: Reihenfolge im Space = Hauptbildschirm zuerst
    for (o, _) in &resolved {
        state.space.unmap_output(o);
    }
    for (o, c) in &resolved {
        o.change_current_state(None, None, None, Some(c.pos.into()));
        state.space.map_output(o, c.pos);
    }
    state.relayout_outputs();
    Ok(())
}

fn set_mode(state: &mut Nocta, output: &Output, mode: Mode) -> Result<(), String> {
    match &mut state.backend {
        Backend::Drm(b) => crate::drm::set_mode(b, output, mode)?,
        Backend::Headless(b) => crate::headless::set_mode(b, output, mode)?,
        _ => return Err(tr("Dieses Backend kann den Bildschirmmodus nicht ändern").into()),
    }
    output.change_current_state(Some(mode), None, None, None);
    Ok(())
}

/// Ausprobieren: anwenden und nach [`TRIAL_SECS`] ohne Bestätigung zurücksetzen.
pub fn apply_trial(state: &mut Nocta, wanted: &[OutputConf]) -> Result<u64, String> {
    let previous = match state.outputs_ui.trial.take() {
        Some(t) => t.previous,
        None => current(state),
    };
    match apply(state, wanted) {
        Ok(()) => {
            let secs = trial_secs();
            state.outputs_ui.trial = Some(Trial { previous, deadline: Instant::now() + Duration::from_secs(secs) });
            Ok(secs)
        }
        Err(e) => {
            // Halb angewendet? Vorigen Zustand wiederherstellen
            if current(state) != previous {
                let _ = apply(state, &previous);
            }
            Err(e)
        }
    }
}

/// Probe bestätigen und speichern (ohne Probe: aktuellen Zustand speichern).
pub fn confirm(state: &mut Nocta) -> Result<(), String> {
    state.outputs_ui.trial = None;
    let confs = current(state);
    let confs = crate::projection::layout_to_save(state, confs);
    save(&state.without_auto_rotation(confs))
        .map_err(|e| tf!("Bildschirme eingestellt, aber nicht gespeichert: {e}", "Displays set but not saved: {e}"))
}

/// Probe verwerfen: vorigen Zustand wiederherstellen.
pub fn revert(state: &mut Nocta) -> Result<(), String> {
    match state.outputs_ui.trial.take() {
        Some(t) => apply(state, &t.previous),
        None => Ok(()),
    }
}

/// Abstand der Prüfungen in `tick`
pub const TICK: Duration = Duration::from_millis(250);

/// Sekunden bis zum automatischen Zurücksetzen
pub fn trial_left(state: &Nocta) -> Option<f64> {
    state.outputs_ui.trial.as_ref().map(|t| t.deadline.saturating_duration_since(Instant::now()).as_secs_f64())
}

// ---- Start und Taktgeber ----------------------------------------------------------------------

/// Gespeicherte Konfiguration anwenden und den Taktgeber für Probezeit und Kennzeichnung
/// starten. Nach dem Backend aufrufen.
pub fn init(event_loop: &mut EventLoop<Nocta>, state: &mut Nocta) -> Result<(), Box<dyn std::error::Error>> {
    crate::display::load(state);
    apply_saved(state);
    crate::projection::init(state);
    event_loop.handle().insert_source(Timer::from_duration(TICK), |_, _, state: &mut Nocta| {
        tick(state);
        TimeoutAction::ToDuration(TICK)
    })?;
    Ok(())
}

/// Gespeicherte Anordnung auf die vorhandenen Bildschirme anwenden (Start und Anstecken).
pub fn apply_saved(state: &mut Nocta) {
    let mut conf = saved();
    // Bildschirme ohne Eintrag (neu angeschlossen) rechts an die gespeicherten anhängen
    let names: Vec<String> = state.space.outputs().map(|o| o.name()).collect();
    conf.retain(|c| names.contains(&c.name));
    if !conf.is_empty() {
        let mut right = conf
            .iter()
            .filter_map(|c| {
                let (w, h, _) = c.mode?;
                Some(c.pos.0 + logical_size((w, h), c.transform, c.scale.unwrap_or_else(|| crate::display::scale_of(state, &c.name))).w)
            })
            .max()
            .unwrap_or(0);
        for o in state.space.outputs() {
            if !conf.iter().any(|c| c.name == o.name()) {
                let w = state.space.output_geometry(o).map(|g| g.size.w).unwrap_or(0);
                conf.push(OutputConf {
                    name: o.name(),
                    mode: None,
                    pos: (right, 0),
                    transform: Transform::Normal,
                    scale: None,
                    primary: false,
                    vrr: false,
                });
                right += w;
            }
        }
        // Passt die Anordnung nicht (ein Bildschirm fehlt oder hat inzwischen einen anderen Zoom):
        // zusammenrücken, statt alles zu verwerfen
        let done = apply(state, &conf).or_else(|_| {
            let sizes: Vec<_> = conf.iter().map(|c| conf_size(state, c)).collect();
            let rects: Vec<_> = conf.iter().zip(&sizes).map(|(c, s)| Rectangle::new(c.pos.into(), *s)).collect();
            for (c, p) in conf.iter_mut().zip(rearrange(&rects, &sizes)) {
                c.pos = p;
            }
            apply(state, &conf)
        });
        if let Err(e) = done {
            tracing::warn!("Gespeicherte Bildschirm-Konfiguration nicht anwendbar: {e}");
        }
    }
    // Umgeklappt: die automatische Drehung gilt weiter
    state.apply_rotation();
}

fn tick(state: &mut Nocta) {
    crate::projection::tick(state);
    // Wie dort: ein Bildschirmfoto hält auch die Probezeit an
    if state.is_frozen() {
        if let Some(t) = state.outputs_ui.trial.as_mut() {
            t.deadline += TICK;
        }
    }
    if state.outputs_ui.trial.as_ref().is_some_and(|t| Instant::now() >= t.deadline) {
        tracing::info!("Bildschirm-Änderung nicht bestätigt – wird zurückgesetzt");
        if let Err(e) = revert(state) {
            tracing::error!("Zurücksetzen fehlgeschlagen: {e}");
        }
    }
    // Kennzeichnung endet mit dem letzten Fenster der App, die sie eingeschaltet hat
    let app_gone = state.outputs_ui.identify.as_ref().is_some_and(|i| {
        i.off_at.is_none()
            && i.app_id
                .as_ref()
                .is_some_and(|id| !state.space.elements().chain(state.minimized.iter().map(|(w, _)| w)).any(|w| &Nocta::app_id_of(w) == id))
    });
    if app_gone {
        set_identify(state, false, None);
    }
}

// ---- Identifizieren ---------------------------------------------------------------------------

pub fn set_identify(state: &mut Nocta, on: bool, app_id: Option<String>) {
    let ui = &mut state.outputs_ui;
    match (on, ui.identify.as_mut()) {
        (true, Some(i)) if i.off_at.is_none() => i.app_id = app_id,
        (true, _) => ui.identify = Some(Identify { since: Instant::now(), off_at: None, app_id }),
        (false, Some(i)) if i.off_at.is_none() => i.off_at = Some(Instant::now()),
        (false, _) => {}
    }
    state.needs_redraw = true;
}

pub fn identifying(state: &Nocta) -> bool {
    state.outputs_ui.identify.as_ref().is_some_and(|i| i.off_at.is_none())
}

/// Läuft eine Ein- oder Ausblendung? (für tick_animations)
pub fn animating(state: &mut Nocta) -> bool {
    let t = &nocta_design::tokens().motion;
    let slow = nocta_design::motion::slowdown();
    let Some(i) = &state.outputs_ui.identify else { return false };
    let now = Instant::now();
    if let Some(off) = i.off_at {
        if now.duration_since(off).as_secs_f32() > t.close as f32 / 1000.0 * slow {
            state.outputs_ui.identify = None;
            state.outputs_ui.badges.borrow_mut().clear();
            return true; // ein letztes Bild ohne Kennzeichnung
        }
        return true;
    }
    now.duration_since(i.since).as_secs_f32() < t.open as f32 / 1000.0 * slow
}

/// Kennzeichnung eines Ausgangs (vorderstes zuerst einfügen)
pub fn identify_elements<R>(renderer: &mut R, state: &Nocta, output: &Output) -> Vec<NoctaElement<R>>
where
    R: ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    let Some(i) = &state.outputs_ui.identify else { return Vec::new() };
    let Some(number) = numbers(state).into_iter().find(|(o, _)| o == output).map(|(_, n)| n) else { return Vec::new() };
    let (Some(geo), Some(area)) = (state.space.output_geometry(output), state.usable_area(output)) else { return Vec::new() };
    let t = &nocta_design::tokens().motion;
    let slow = nocta_design::motion::slowdown();
    let now = Instant::now();
    // Ankommen: federnd größer werden und schnell einblenden; gehen: weich schrumpfen und ausblenden
    let (zoom, alpha) = match i.off_at {
        None => {
            let p = (now.duration_since(i.since).as_secs_f32() / (t.open as f32 / 1000.0 * slow)).min(1.0);
            let pa = (now.duration_since(i.since).as_secs_f32() / (t.fast as f32 / 1000.0 * slow)).min(1.0);
            (0.82 + 0.18 * nocta_design::motion::ease(t.ease_spring, p), nocta_design::motion::ease(t.ease_out, pa))
        }
        Some(off) => {
            let p = (now.duration_since(off).as_secs_f32() / (t.close as f32 / 1000.0 * slow)).min(1.0);
            let e = nocta_design::motion::ease(t.ease_accelerate, p);
            (1.0 - 0.08 * e, 1.0 - e)
        }
    };
    if alpha <= 0.0 {
        return Vec::new();
    }
    let scale = output.current_scale().fractional_scale();
    let k = scale.ceil() as i32;
    let primary = state.primary_output().as_ref() == Some(output);
    let mode = match output.current_mode() {
        Some(m) => format!("{} × {} · {} Hz", m.size.w, m.size.h, (m.refresh as f64 / 1000.0).round()),
        None => String::new(),
    };
    let name = output.name();
    let key = format!("{number}|{mode}|{name}|{primary}");
    let mut cache = state.outputs_ui.badges.borrow_mut();
    let entry = cache.entry(output.name()).or_insert_with(|| (String::new(), 0, empty_buffer(), (0, 0)));
    if entry.0 != key || entry.1 != k {
        let f = crate::chrome::identify_badge(number, &name, &mode, primary, k);
        entry.2 = MemoryRenderBuffer::from_slice(&f.pixels, Fourcc::Argb8888, f.size, k, Transform::Normal, None);
        entry.0 = key;
        entry.1 = k;
        entry.3 = f.offset;
    }
    let (bw, bh) = crate::chrome::IDENTIFY_SIZE;
    let (fw, fh) = (bw - 2 * entry.3 .0, bh - 2 * entry.3 .1); // mit Schattenrand
                                                               // Oben links im nutzbaren Bereich, mit Abstand zu Leiste und Rand
    let margin = 32.0;
    let (cx, cy) = (area.loc.x as f64 + margin + bw as f64 / 2.0, area.loc.y as f64 + margin + bh as f64 / 2.0);
    let (zw, zh) = ((fw as f64 * zoom as f64).round() as i32, (fh as f64 * zoom as f64).round() as i32);
    let lx = cx - zw as f64 / 2.0 - geo.loc.x as f64;
    let ly = cy - zh as f64 / 2.0 - geo.loc.y as f64;
    MemoryRenderBufferRenderElement::from_buffer(
        renderer,
        (lx * scale, ly * scale),
        &entry.2,
        Some(alpha),
        None,
        Some((zw, zh).into()),
        Kind::Unspecified,
    )
    .ok()
    .map(NoctaElement::Memory)
    .into_iter()
    .collect()
}

pub fn empty_buffer() -> MemoryRenderBuffer {
    MemoryRenderBuffer::new(Fourcc::Argb8888, (1, 1), 1, Transform::Normal, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn config_lines_roundtrip() {
        let c = vec![
            OutputConf {
                name: "DP-1".into(),
                mode: Some((2560, 1440, 143912)),
                pos: (0, 0),
                transform: Transform::Normal,
                scale: Some(1.25),
                primary: true,
                vrr: true,
            },
            OutputConf {
                name: "HDMI-A-1".into(),
                mode: None,
                pos: (2560, -200),
                transform: Transform::_90,
                scale: None,
                primary: false,
                vrr: false,
            },
        ];
        let text = format!("scale=1.5\n{}# Kommentar\noutput kaputt mode=abc\n", format(&c));
        let back = parse(&text);
        assert_eq!(back, c);
    }

    #[test]
    fn layout_must_not_overlap_and_must_touch() {
        let ok = [("A".to_string(), r(0, 0, 1920, 1080)), ("B".to_string(), r(1920, 300, 1080, 1920))];
        assert!(validate_layout(&ok).is_ok());
        let below = [("A".to_string(), r(0, 0, 1920, 1080)), ("B".to_string(), r(500, 1080, 1280, 800))];
        assert!(validate_layout(&below).is_ok());
        let overlap = [("A".to_string(), r(0, 0, 1920, 1080)), ("B".to_string(), r(1900, 0, 1280, 800))];
        assert!(validate_layout(&overlap).unwrap_err().contains("überlappen"));
        let gap = [("A".to_string(), r(0, 0, 1920, 1080)), ("B".to_string(), r(1940, 0, 1280, 800))];
        assert!(validate_layout(&gap).unwrap_err().contains("berührt"));
        // nur über Eck reicht nicht
        let corner = [("A".to_string(), r(0, 0, 1920, 1080)), ("B".to_string(), r(1920, 1080, 1280, 800))];
        assert!(validate_layout(&corner).is_err());
    }

    fn check(old: &[Rectangle<i32, Logical>], sizes: &[(i32, i32)]) -> Vec<(i32, i32)> {
        let sizes: Vec<Size<i32, Logical>> = sizes.iter().map(|s| (*s).into()).collect();
        let pos = rearrange(old, &sizes);
        let rects: Vec<_> =
            pos.iter().zip(&sizes).enumerate().map(|(i, (p, s))| (i.to_string(), Rectangle::new((*p).into(), *s))).collect();
        validate_layout(&rects).unwrap();
        pos
    }

    #[test]
    fn neighbours_stay_neighbours_when_one_changes_size() {
        // Oben bündig, mittig, unten bündig: bleibt so
        let top = [r(0, 0, 3440, 1440), r(3440, 0, 1920, 1080)];
        assert_eq!(check(&top, &[(3440, 1440), (2400, 1350)]), [(0, 0), (3440, 0)]);
        assert_eq!(check(&top, &[(2293, 960), (1920, 1080)]), [(0, 0), (2293, 0)]);
        let middle = [r(0, 0, 3440, 1440), r(3440, 180, 1920, 1080)];
        assert_eq!(check(&middle, &[(3440, 1440), (2400, 1350)]), [(0, 0), (3440, 45)]);
        let bottom = [r(0, 0, 3440, 1440), r(3440, 360, 1920, 1080)];
        assert_eq!(check(&bottom, &[(3440, 1440), (2400, 1350)]), [(0, 0), (3440, 90)]);
        // Zweiter links: wird er größer, rückt der erste nach rechts
        let left = [r(1920, 0, 3440, 1440), r(0, 0, 1920, 1080)];
        assert_eq!(check(&left, &[(3440, 1440), (2400, 1350)]), [(2400, 0), (0, 0)]);
        // Drei in einer Reihe, der mittlere wird kleiner: keine Lücke
        let row = [r(1920, 0, 1920, 1080), r(0, 0, 1920, 1080), r(3840, 0, 1920, 1080)];
        assert_eq!(check(&row, &[(960, 540), (1920, 1080), (1920, 1080)]), [(1920, 0), (0, 0), (2880, 0)]);
    }

    #[test]
    fn crowded_or_torn_layouts_are_put_together() {
        // Zwei nebeneinander unter einem breiten: Der linke wird größer als sein Platz
        let under = [r(0, 0, 3840, 1080), r(0, 1080, 1920, 1080), r(1920, 1080, 1920, 1080)];
        check(&under, &[(3840, 1080), (3840, 2160), (1920, 1080)]);
        check(&under, &[(1920, 540), (1920, 1080), (1920, 1080)]);
        // Der Bildschirm in der Mitte fehlt; zwei überlappen sich
        check(&[r(0, 0, 1920, 1080), r(3840, 0, 1920, 1080)], &[(1920, 1080), (1920, 1080)]);
        assert!(rearrange(&[], &[]).is_empty());
        check(&[r(0, 0, 2400, 1350), r(1920, 0, 1920, 1080)], &[(2400, 1350), (1920, 1080)]);
    }

    #[test]
    fn rotated_output_swaps_logical_size() {
        assert_eq!(logical_size((2560, 1440), Transform::_90, 1.0), (1440, 2560).into());
        assert_eq!(logical_size((2560, 1440), Transform::_180, 2.0), (1280, 720).into());
    }
}
