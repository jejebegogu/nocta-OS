//! Mauszeiger finden (KI-COMP-012): Schütteln vergrößert den Zeiger kurz, ein kurzes Tippen
//! auf Strg lässt an seiner Stelle einen Wassertropfen fallen, von dem Wellen ausgehen.
//!
//! Beides ist pro Benutzer abschaltbar: `~/.config/nocta/pointer` (Zeilen `shake=on|off`,
//! `shake_wiggles=2…6` (ab dem wievielten Hin und Her der Zeiger groß wird), `ripple=on|off`), zur Laufzeit über die IPC `pointer_fx` (Einstellungen → Aussehen → Mauszeiger
//! über nocta-ctl). Maße und Zeiten stehen in `[pointer]` der Design-Tokens.
//!
//! Gezeichnet wird alles hier: im DRM-Backend der Zeiger selbst (eingebauter Pfeil, skaliert),
//! in allen Backends die Wellen. Headless zeichnet den Zeiger nur mit `NOCTA_HEADLESS_CURSOR=1`
//! (Aufnahmen), damit Pixeltests nicht davon abhängen, wo der Zeiger gerade steht.

use crate::cursor_source::Look;
use crate::render::NoctaElement;
use crate::state::Nocta;
use nocta_design::motion::{ease, slowdown, Anim};
use nocta_design::tokens;
use nocta_i18n::tf;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::{ImportAll, ImportMem};
use smithay::output::Output;
use smithay::utils::{Logical, Point, Transform};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Stroke};

/// Zeit je Hin und Her, in der die Wackler gezählt werden (Fenster = Wackler × dieser Wert)
const WINDOW_PER_WIGGLE: Duration = Duration::from_millis(350);
/// Weg (logische Pixel) je Wackler, der mindestens zurückgelegt sein muss
const PATH_PER_WIGGLE: f64 = 230.0;
/// Kürzere Hin- oder Herbewegungen zählen nicht als Richtungswechsel (Zittern)
const MIN_SEGMENT: f64 = 40.0;
/// Vorgabe: ab dem dritten Hin und Her (Nutzerwunsch 2026-12-24, vorher reichten zwei)
pub const DEFAULT_WIGGLES: u8 = 3;
/// Bereich des Reglers in den Einstellungen
pub const WIGGLES: std::ops::RangeInclusive<u8> = 2..=6;
/// Strg länger gehalten (oder mit anderer Taste/Klick kombiniert) ist kein Tippen
const MAX_TAP: Duration = Duration::from_millis(450);

/// xkb-Keycodes (evdev + 8) von Strg links/rechts
const CTRL_KEYS: [u32; 2] = [37, 105];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub shake: bool,
    /// Ab dem wievielten Hin und Her (auf einer Achse) der Zeiger groß wird
    pub shake_wiggles: u8,
    pub ripple: bool,
    /// Zeiger-Theme (XCursor-Ordnername); None = Nocta-Formen
    pub theme: Option<String>,
    /// Einzeln gewählte Zeiger: Rolle → Quelle (cursor_source); fehlt eine, gilt `theme`
    pub roles: std::collections::BTreeMap<String, String>,
    /// Farbe der Nocta-Formen
    pub color: crate::cursor::Style,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            shake: true,
            shake_wiggles: DEFAULT_WIGGLES,
            ripple: true,
            theme: None,
            roles: Default::default(),
            color: crate::cursor::Style::Nocta,
        }
    }
}

fn config_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("nocta").join("pointer"))
}

pub fn parse(text: &str) -> Config {
    let mut c = Config::default();
    for line in text.lines() {
        match line.split_once('=').map(|(k, v)| (k.trim(), v)) {
            Some(("shake", v)) => c.shake = v.trim() != "off",
            Some(("ripple", v)) => c.ripple = v.trim() != "off",
            Some(("shake_wiggles", v)) => {
                if let Ok(n) = v.trim().parse::<u8>() {
                    c.shake_wiggles = n.clamp(*WIGGLES.start(), *WIGGLES.end());
                }
            }
            Some(("color", v)) => c.color = crate::cursor::Style::parse(v),
            Some(("theme", v)) => c.theme = Some(v.trim().to_string()).filter(|t| !t.is_empty() && t != "nocta-zeiger"),
            // Bis D-230: ein Theme für alle drei Hände
            Some(("hands", v)) if !v.trim().is_empty() => {
                for r in ["pointer", "grab", "grabbing"] {
                    c.roles.entry(r.into()).or_insert_with(|| format!("{}/{r}", v.trim()));
                }
            }
            Some((k, v)) if k.strip_prefix("role.").is_some_and(|r| crate::cursor::Shape::from_name(r).is_some()) => {
                c.roles.insert(k["role.".len()..].into(), v.trim().into());
            }
            _ => {}
        }
    }
    c
}

pub fn load() -> Config {
    config_path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse(&t)).unwrap_or_default()
}

fn save(c: &Config) -> std::io::Result<()> {
    let Some(p) = config_path() else { return Ok(()) };
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    let on = |b: bool| if b { "on" } else { "off" };
    let mut text = format!(
        "shake={}\nshake_wiggles={}\nripple={}\ntheme={}\ncolor={}\n",
        on(c.shake),
        c.shake_wiggles,
        on(c.ripple),
        c.theme.as_deref().unwrap_or("nocta-zeiger"),
        c.color.name()
    );
    for (role, source) in &c.roles {
        text += &format!("role.{role}={source}\n");
    }
    std::fs::write(p, text)
}

/// XCursor-Theme „nocta-zeiger“ mit Farbe und einzeln gewählten Zeigern für diesen Benutzer
/// schreiben (~/.local/share/icons hat Vorrang vor /usr/share/icons). Apps mit eigenen Zeigerbildern
/// übernehmen es beim nächsten Start; im Hintergrund, weil alle Formen und Größen gerastert werden.
fn write_user_theme(c: Config) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEWEST: AtomicU64 = AtomicU64::new(0);
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let Some(dir) = crate::cursor_import::icons_dir() else { return };
    let n = NEWEST.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        // Nacheinander, und von mehreren schnellen Änderungen zählt die letzte
        let _w = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        if NEWEST.load(Ordering::SeqCst) != n {
            return;
        }
        if let Err(e) = crate::cursor_source::write_theme(&c, &dir.join(crate::cursor_source::NOCTA)) {
            tracing::warn!("Zeiger-Theme nicht geschrieben: {e}");
        }
    });
}

/// Erkennt Schütteln aus der Folge von Zeigerpositionen. Gezählt wird je Achse: ein Wackler ist
/// ein volles Hin und Her, n Wackler sind 2n−1 Richtungswechsel auf derselben Achse. Früher
/// zählten Wechsel beider Achsen zusammen, dadurch löste schon ein schneller Bogen aus.
#[derive(Default)]
struct ShakeDetector {
    /// 0 = DEFAULT_WIGGLES
    wiggles: u8,
    last: Option<(Instant, Point<f64, Logical>)>,
    dir: [i8; 2],
    seg: [f64; 2],
    reversals: [VecDeque<Instant>; 2],
    path: VecDeque<(Instant, f64)>,
}

impl ShakeDetector {
    fn with_wiggles(n: u8) -> Self {
        ShakeDetector { wiggles: n, ..Default::default() }
    }

    /// Neue Position; true, solange geschüttelt wird.
    fn feed(&mut self, now: Instant, pos: Point<f64, Logical>) -> bool {
        let Some((t0, p0)) = self.last.replace((now, pos)) else {
            return false;
        };
        if now.duration_since(t0) > Duration::from_millis(250) {
            // Pause: neu anfangen
            *self = ShakeDetector { wiggles: self.wiggles, last: Some((now, pos)), ..Default::default() };
            return false;
        }
        let d = [pos.x - p0.x, pos.y - p0.y];
        for a in 0..2 {
            if d[a].abs() < 0.5 {
                continue;
            }
            let s = d[a].signum() as i8;
            if s != self.dir[a] {
                if self.dir[a] != 0 && self.seg[a] >= MIN_SEGMENT {
                    self.reversals[a].push_back(now);
                }
                self.dir[a] = s;
                self.seg[a] = 0.0;
            }
            self.seg[a] += d[a].abs();
        }
        self.path.push_back((now, d[0].hypot(d[1])));
        let n = if self.wiggles == 0 { DEFAULT_WIGGLES } else { self.wiggles };
        let window = WINDOW_PER_WIGGLE * n as u32;
        for r in &mut self.reversals {
            while r.front().is_some_and(|t| now.duration_since(*t) > window) {
                r.pop_front();
            }
        }
        while self.path.front().is_some_and(|(t, _)| now.duration_since(*t) > window) {
            self.path.pop_front();
        }
        let need = 2 * n as usize - 1;
        self.reversals.iter().any(|r| r.len() >= need) && self.path.iter().map(|(_, l)| l).sum::<f64>() >= PATH_PER_WIGGLE * n as f64
    }
}

pub struct PointerFx {
    pub config: Config,
    shake: ShakeDetector,
    shake_until: Option<Instant>,
    /// Vergrößerung des Zeigers (1 = normal)
    size: Anim,
    /// Zeitstempel (ms, aus dem Eingabeereignis) des Strg-Drückens
    ctrl_down: Option<u32>,
    other_keys: u32,
    /// Laufende Tropfen: Startzeit und Ort (global, logisch)
    ripples: Vec<(Instant, Point<f64, Logical>)>,
    /// Ausgelöste Tropfen seit dem Start (für Tests; laufende können schon abgelaufen sein)
    drops: u64,
    cursor_buf: RefCell<Option<((crate::cursor::Shape, i32, i32), MemoryRenderBuffer, (f64, f64))>>,
    /// Gelesene Zeigerbilder je Form
    looks: RefCell<HashMap<crate::cursor::Shape, Rc<Look>>>,
    /// Zeigt der Zeiger gerade eine drehende Form (Warten)? Dann weiterzeichnen.
    cursor_animating: std::cell::Cell<bool>,
    born: Instant,
    /// Puffer der Wellen dieses Bildes (müssen leben, bis gezeichnet ist)
    ripple_bufs: RefCell<Vec<MemoryRenderBuffer>>,
}

impl Default for PointerFx {
    fn default() -> Self {
        let config = load();
        crate::cursor::set_style(config.color);
        PointerFx {
            shake: ShakeDetector::with_wiggles(config.shake_wiggles),
            config,
            shake_until: None,
            size: Anim::still(1.0),
            ctrl_down: None,
            other_keys: 0,
            ripples: Vec::new(),
            drops: 0,
            cursor_buf: RefCell::new(None),
            looks: RefCell::new(HashMap::new()),
            cursor_animating: std::cell::Cell::new(false),
            born: Instant::now(),
            ripple_bufs: RefCell::new(Vec::new()),
        }
    }
}

impl PointerFx {
    pub fn set_config(&mut self, c: Config) -> Result<(), String> {
        if c.color != self.config.color || c.roles != self.config.roles || c.theme != self.config.theme {
            crate::cursor::set_style(c.color);
            write_user_theme(c.clone());
        }
        self.config = c.clone();
        self.reload();
        if c.shake_wiggles != self.shake.wiggles {
            self.shake = ShakeDetector::with_wiggles(c.shake_wiggles);
        }
        if !c.shake {
            self.shake_until = None;
            self.size = Anim::still(1.0);
        }
        if !c.ripple {
            self.ripples.clear();
        }
        save(&c).map_err(|e| tf!("Zeiger-Einstellungen nicht gespeichert: {e}", "Pointer settings not saved: {e}"))
    }

    /// Zeigerbilder neu lesen (Paket eingefügt oder gelöscht)
    pub fn reload(&self) {
        self.cursor_buf.borrow_mut().take();
        self.looks.borrow_mut().clear();
    }

    /// Dateien in einem Paket haben sich geändert: neu lesen, auch für die Apps
    pub fn files_changed(&self) {
        self.reload();
        if !self.config.roles.is_empty() {
            write_user_theme(self.config.clone());
        }
    }

    /// Bild einer Form; gelesen wird nur beim ersten Mal
    fn look(&self, shape: crate::cursor::Shape) -> Rc<Look> {
        if let Some(l) = self.looks.borrow().get(&shape) {
            return l.clone();
        }
        let l = Rc::new(crate::cursor_source::look(&self.config, shape));
        self.looks.borrow_mut().insert(shape, l.clone());
        l
    }

    pub fn motion(&mut self, pos: Point<f64, Logical>) {
        if !self.config.shake {
            return;
        }
        let now = Instant::now();
        if self.shake.feed(now, pos) {
            let t = &tokens().pointer;
            self.shake_until = Some(now + Duration::from_secs_f32(t.shake_hold as f32 / 1000.0 * slowdown()));
            self.size.retarget(t.shake_scale, t.shake_grow, tokens().motion.ease_spring);
        }
    }

    /// Jede Taste (xkb-Keycode, `time` = Zeitstempel des Ereignisses in ms); true, wenn ein
    /// Tropfen ausgelöst wurde. Die Tipp-Dauer kommt aus den Ereigniszeiten, nicht aus der
    /// Uhr beim Verarbeiten – ein beschäftigter Compositor macht aus einem Tippen kein Halten.
    pub fn key(&mut self, code: u32, pressed: bool, pointer: Point<f64, Logical>, time: u32) -> bool {
        if CTRL_KEYS.contains(&code) {
            if pressed {
                self.ctrl_down = (self.other_keys == 0).then_some(time);
            } else if let Some(t) = self.ctrl_down.take() {
                if self.config.ripple && time.wrapping_sub(t) as u128 <= MAX_TAP.as_millis() {
                    self.ripples.push((Instant::now(), pointer));
                    self.drops += 1;
                    return true;
                }
            }
        } else if pressed {
            self.other_keys += 1;
            self.ctrl_down = None;
        } else {
            self.other_keys = self.other_keys.saturating_sub(1);
        }
        false
    }

    /// Klick oder Scrollen: Strg gehört dann zu einer Kombination
    pub fn cancel_tap(&mut self) {
        self.ctrl_down = None;
    }

    fn ripple_dur() -> Duration {
        Duration::from_secs_f32(tokens().pointer.ripple_duration as f32 / 1000.0 * slowdown())
    }

    /// Nach jedem Bild: abgelaufene Wirkungen abräumen; true, solange etwas läuft.
    pub fn tick(&mut self) -> bool {
        let now = Instant::now();
        if self.shake_until.is_some_and(|t| now >= t) {
            self.shake_until = None;
            let t = &tokens().pointer;
            self.size.retarget(1.0, t.shake_shrink, tokens().motion.ease_standard);
        }
        let dur = Self::ripple_dur();
        self.ripples.retain(|(t, _)| now.duration_since(*t) < dur);
        !self.size.done() || self.shake_until.is_some() || !self.ripples.is_empty() || self.cursor_animating.get()
    }

    pub fn cursor_scale(&self) -> f32 {
        self.size.value().max(1.0)
    }

    /// Brauchen die Wellen dieses Bild den Bildschirminhalt dahinter?
    pub fn wants_backdrop(&self) -> bool {
        !self.ripples.is_empty()
    }

    pub fn drops(&self) -> u64 {
        self.drops
    }

    pub fn ripple_count(&self) -> usize {
        self.ripples.len()
    }
}

/// Zeiger zeichnen? (DRM immer; headless nur für Aufnahmen)
pub fn headless_cursor() -> bool {
    static F: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *F.get_or_init(|| std::env::var_os("NOCTA_HEADLESS_CURSOR").is_some_and(|v| v == "1"))
}

/// Bildschirminhalt (ohne Zeiger und Wellen) für die Brechung der Wellen – nur, solange ein
/// Tropfen läuft. Liefert Pixel, Breite, Höhe in Gerätepixeln.
pub fn backdrop_for<R>(renderer: &mut R, state: &Nocta, output: &Output, scene: &[NoctaElement<R>]) -> Option<(Vec<u8>, i32, i32)>
where
    R: crate::render::SceneCapture,
    R::TextureId: Clone + Send + 'static,
{
    if !state.pointer_fx.wants_backdrop() || state.is_locked() {
        return None;
    }
    let mode = output.current_mode()?;
    // Gedrehte Bildschirme: die Szene liegt in logischer (gedrehter) Ausrichtung vor
    let size = output.current_transform().transform_size(mode.size);
    let (w, h) = (size.w, size.h);
    let px = renderer.capture_scene(scene, (w, h), output.current_scale().fractional_scale())?;
    Some((px, w, h))
}

/// Zeiger und Wellen für einen Ausgang, vorderstes zuerst (vor die Szene setzen).
pub fn elements<R>(renderer: &mut R, state: &Nocta, output: &Output, with_cursor: bool, backdrop: Option<&Backdrop>) -> Vec<NoctaElement<R>>
where
    R: ImportAll + ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    let mut out = Vec::new();
    let Some(geo) = state.space.output_geometry(output) else {
        return out;
    };
    let fx = &state.pointer_fx;
    let scale = output.current_scale().fractional_scale();
    let origin = geo.loc.to_f64();

    fx.cursor_animating.set(false);
    if with_cursor && !state.touch.active && geo.to_f64().contains(state.pointer_location) {
        use smithay::input::pointer::CursorImageStatus;
        let p = state.pointer_location - origin;
        let shaking = fx.cursor_scale() > 1.02;
        // Welche Form? Compositor-Vorgabe (Kanten) > Client-Wunsch > Pfeil über dem Desktop
        let shape = if let Some(s) = state.cursor_override {
            Some(s)
        } else if state.pen.near {
            (!state.pen.hidden).then_some(crate::cursor::Shape::Pen)
        } else if !state.pointer_over_client || state.hang_wants_arrow() || state.freed_wants_arrow() {
            Some(crate::cursor::Shape::Arrow)
        } else {
            match &state.cursor_status {
                CursorImageStatus::Hidden => None,
                CursorImageStatus::Named(icon) => Some(crate::cursor::Shape::from_icon(*icon)),
                // Eigenes Bild der App; beim Schütteln der Nocta-Pfeil (lässt sich vergrößern)
                CursorImageStatus::Surface(surface) if !shaking => {
                    let hot = smithay::wayland::compositor::with_states(surface, |s| {
                        s.data_map
                            .get::<smithay::input::pointer::CursorImageSurfaceData>()
                            .map(|d| d.lock().unwrap().hotspot)
                            .unwrap_or_default()
                    });
                    let loc = smithay::utils::Point::<f64, smithay::utils::Logical>::from((p.x - hot.x as f64, p.y - hot.y as f64))
                        .to_physical(scale)
                        .to_i32_round();
                    let elems: Vec<smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement<R>> =
                        smithay::backend::renderer::element::surface::render_elements_from_surface_tree(
                            renderer,
                            surface,
                            loc,
                            scale,
                            1.0,
                            Kind::Cursor,
                        );
                    out.extend(elems.into_iter().map(NoctaElement::Surface));
                    None
                }
                CursorImageStatus::Surface(_) => Some(crate::cursor::Shape::Arrow),
            }
        };
        if let Some(shape) = shape {
            let press = if state.pen.near && state.pen.is_down() { 0.8 } else { 1.0 };
            let k = scale as f32 * fx.cursor_scale() * press;
            // Auf Sechzehntel gerundet: während des Wachsens neu rastern, sonst Puffer behalten
            let key = (k * 16.0).round() as i32;
            let look = fx.look(shape);
            // Bewegte Zeiger: welches Einzelbild jetzt dran ist
            let frame = match &*look {
                Look::Drawn(s) if s.animated() => ((fx.born.elapsed().as_secs_f32() / slowdown() % 1.0) * 30.0) as usize,
                Look::Frames(f) if f.0.len() > 1 => f.at(fx.born.elapsed().as_millis() as u64),
                _ => 0,
            };
            let moving = match &*look {
                Look::Drawn(s) => s.animated(),
                Look::Frames(f) => f.0.len() > 1,
            };
            if moving {
                fx.cursor_animating.set(true);
            }
            let ck = (shape, key, frame as i32);
            let mut cache = fx.cursor_buf.borrow_mut();
            if cache.as_ref().is_none_or(|(c, _, _)| *c != ck) {
                let kk = key as f32 / 16.0;
                let drawn = |s: crate::cursor::Shape| {
                    let (img, h) = (crate::cursor::draw(s, kk, frame as f32 / 30.0), s.hotspot());
                    (img.pixels, img.size, (h.0 as f64 * kk as f64, h.1 as f64 * kk as f64))
                };
                let (pixels, size, hot) = match &*look {
                    Look::Drawn(s) => drawn(*s),
                    // Genau in der Größe, die Zoom und Vergrößerung verlangen, aus dem größten Bild
                    Look::Frames(f) => match f.render(frame, 24.0 * kk) {
                        Some(i) => (i.pixels, i.size, (i.hot.0 as f64, i.hot.1 as f64)),
                        None => drawn(shape),
                    },
                };
                *cache = Some((ck, MemoryRenderBuffer::from_slice(&pixels, Fourcc::Argb8888, size, 1, Transform::Normal, None), hot));
            }
            let hot = cache.as_ref().map(|c| c.2).unwrap_or_default();
            let loc = (p.x * scale - hot.0, p.y * scale - hot.1);
            if let Some((_, buf, _)) = cache.as_ref() {
                if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(renderer, loc, buf, None, None, None, Kind::Cursor) {
                    out.push(NoctaElement::Memory(e));
                }
            }
        }
    }

    // Zugbild unter dem Zeiger (Ziehen und Ablegen)
    if with_cursor && !state.is_locked() {
        if let Some((icon, off)) = state.dnd.icon() {
            let p = (state.pointer_location - origin + off.to_f64()).to_physical(scale).to_i32_round();
            let elems: Vec<smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement<R>> =
                smithay::backend::renderer::element::surface::render_elements_from_surface_tree(
                    renderer,
                    icon,
                    p,
                    scale,
                    1.0,
                    Kind::Unspecified,
                );
            out.extend(elems.into_iter().map(NoctaElement::Surface));
        }
    }

    out.extend(crate::touch_fx::elements(renderer, state, output));

    let mut bufs = fx.ripple_bufs.borrow_mut();
    bufs.clear();
    if fx.ripples.is_empty() || state.is_locked() {
        return out;
    }
    let now = Instant::now();
    let dur = PointerFx::ripple_dur().as_secs_f32();
    let t = &tokens().pointer;
    let reach = t.ripple_radius as f64 + 70.0; // Spritzer und Tropfen ragen etwas weiter
    for (start, pos) in &fx.ripples {
        if !geo.to_f64().contains(*pos) && (pos.x < origin.x - reach || pos.y < origin.y - reach) {
            continue;
        }
        let progress = now.duration_since(*start).as_secs_f32() / dur;
        let p = *pos - origin;
        if let Some(bd) = backdrop {
            // Mit Bildschirminhalt: echte Brechung
            let Some((px, side, (ox, oy))) =
                draw_ripple_refracted(progress, scale as f32, bd, ((p.x * scale) as f32, (p.y * scale) as f32))
            else {
                continue;
            };
            let buf = MemoryRenderBuffer::from_slice(&px, Fourcc::Argb8888, (side, side), 1, Transform::Normal, None);
            if let Ok(e) =
                MemoryRenderBufferRenderElement::from_buffer(renderer, (ox as f64, oy as f64), &buf, None, None, None, Kind::Unspecified)
            {
                out.push(NoctaElement::Memory(e));
            }
            bufs.push(buf);
            continue;
        }
        let Some((pm, half)) = draw_ripple(progress, scale as f32) else { continue };
        let buf = MemoryRenderBuffer::from_slice(
            &crate::chrome::to_argb8888(&pm),
            Fourcc::Argb8888,
            (pm.width() as i32, pm.height() as i32),
            1,
            Transform::Normal,
            None,
        );
        let loc = (p.x * scale - half as f64, p.y * scale - half as f64);
        if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(renderer, loc, &buf, None, None, None, Kind::Unspecified) {
            out.push(NoctaElement::Memory(e));
        }
        bufs.push(buf);
    }
    out
}

/// Ein Bild des Tropfens bei Fortschritt `t` ∈ [0,1] in Gerätepixeln (`s` = Skalierung).
/// Liefert das Bild und den Abstand seiner Mitte vom Rand (die Mitte liegt am Zeiger).
///
/// Ablauf: Tropfen fällt (0–16 %), schlägt mit kleinen Spritzern auf (16–30 %), danach
/// laufen `ripple-rings` Wellen versetzt nach außen und verblassen. Jede Welle hat einen hellen
/// Kamm, eine Akzentfarbe und ein dunkles Tal außen – dadurch wirkt sie räumlich.
pub fn draw_ripple(t: f32, s: f32) -> Option<(Pixmap, u32)> {
    if !(0.0..1.0).contains(&t) {
        return None;
    }
    let tk = tokens();
    let r_max = tk.pointer.ripple_radius as f32 * s;
    let rings = tk.pointer.ripple_rings.max(1) as f32;
    let half = (r_max + 60.0 * s).ceil() as u32;
    let mut pm = Pixmap::new(half * 2, half * 2)?;
    let c = half as f32;
    let accent = tk.colors.get("accent").copied().unwrap_or(nocta_design::Color { r: 94, g: 232, b: 210, a: 255 });
    let rgba = |r: u8, g: u8, b: u8, a: f32| {
        let mut p = Paint::default();
        p.anti_alias = true;
        p.set_color(Color::from_rgba8(r, g, b, (a.clamp(0.0, 1.0) * 255.0) as u8));
        p
    };
    let circle = |r: f32| PathBuilder::from_circle(c, c, r.max(0.1));
    let decel = tk.motion.ease_decelerate;

    const FALL: f32 = 0.16;
    const SPLASH: f32 = 0.14;
    const STAGGER: f32 = 0.13;

    // Wellen (zuerst, Tropfen und Spritzer liegen darüber)
    let life = 1.0 - FALL - STAGGER * (rings - 1.0);
    for i in 0..rings as usize {
        let p = (t - FALL - STAGGER * i as f32) / life;
        if !(0.0..1.0).contains(&p) {
            continue;
        }
        let r = (6.0 * s + (r_max - 6.0 * s) * ease(decel, p)) * (1.0 - 0.16 * i as f32);
        let a = (1.0 - p).powf(1.1) * (1.0 - 0.18 * i as f32);
        let w = (3.8 - 2.0 * p) * s;
        if i == 0 {
            // Wasseroberfläche innerhalb der ersten Welle leicht aufgehellt
            if let Some(path) = circle(r) {
                pm.fill_path(&path, &rgba(accent.r, accent.g, accent.b, 0.10 * a), FillRule::Winding, Default::default(), None);
            }
        }
        let mut stroke = Stroke { width: w * 1.4, ..Default::default() };
        // Tal (außen, dunkel)
        if let Some(path) = circle(r + w * 1.3) {
            pm.stroke_path(&path, &rgba(4, 12, 16, 0.34 * a), &stroke, Default::default(), None);
        }
        // Akzentfarbe (Wellenflanke)
        stroke.width = w * 1.2;
        if let Some(path) = circle(r - w * 0.9) {
            pm.stroke_path(&path, &rgba(accent.r, accent.g, accent.b, 0.62 * a), &stroke, Default::default(), None);
        }
        // Kamm (hell)
        stroke.width = w * 0.8;
        if let Some(path) = circle(r) {
            pm.stroke_path(&path, &rgba(255, 255, 255, 0.95 * a), &stroke, Default::default(), None);
        }
    }

    if t < FALL {
        // Fallender Tropfen: von oben beschleunigt auf den Punkt, rund mit Spitze oben
        let u = t / FALL;
        let y = c - (1.0 - u * u) * 64.0 * s;
        let rr = 7.0 * s;
        let mut pb = PathBuilder::new();
        pb.move_to(c, y - rr * 2.6);
        pb.quad_to(c + rr * 0.35, y - rr * 1.2, c + rr, y);
        pb.cubic_to(c + rr, y + rr * 1.35, c - rr, y + rr * 1.35, c - rr, y);
        pb.quad_to(c - rr * 0.35, y - rr * 1.2, c, y - rr * 2.6);
        pb.close();
        if let Some(path) = pb.finish() {
            let a = (u * 3.0).min(1.0);
            pm.fill_path(&path, &rgba(accent.r, accent.g, accent.b, 0.9 * a), FillRule::Winding, Default::default(), None);
            let stroke = Stroke { width: 1.2 * s, ..Default::default() };
            pm.stroke_path(&path, &rgba(255, 255, 255, 0.9 * a), &stroke, Default::default(), None);
        }
        // Glanzpunkt
        if let Some(path) = PathBuilder::from_circle(c - rr * 0.35, y - rr * 0.2, rr * 0.3) {
            pm.fill_path(&path, &rgba(255, 255, 255, 0.95), FillRule::Winding, Default::default(), None);
        }
    } else if t < FALL + SPLASH {
        // Aufprall: heller Fleck und Spritzer im Bogen nach außen
        let u = (t - FALL) / SPLASH;
        if let Some(path) = circle((4.0 + 12.0 * u) * s) {
            pm.fill_path(&path, &rgba(255, 255, 255, 0.8 * (1.0 - u)), FillRule::Winding, Default::default(), None);
        }
        for k in 0..7 {
            let ang = k as f32 / 7.0 * std::f32::consts::TAU + 0.4;
            let d = (8.0 + 34.0 * u) * s;
            let lift = 18.0 * s * 4.0 * u * (1.0 - u);
            let (x, y) = (c + ang.cos() * d, c + ang.sin() * d * 0.6 - lift);
            if let Some(path) = PathBuilder::from_circle(x, y, 2.6 * s * (1.0 - 0.5 * u)) {
                pm.fill_path(&path, &rgba(accent.r.saturating_add(60), 255, 255, 1.0 - u), FillRule::Winding, Default::default(), None);
            }
        }
    }
    Some((pm, half))
}

/// Bildschirminhalt unter den Wellen (ARGB8888 wie im Speicher: B, G, R, A; Gerätepixel).
pub struct Backdrop<'a> {
    pub pixels: &'a [u8],
    pub width: i32,
    pub height: i32,
}

impl Backdrop<'_> {
    /// Bilinear abgetastete Farbe (B, G, R) an (x, y), am Rand festgehalten
    fn sample(&self, x: f32, y: f32) -> [f32; 3] {
        let x = x.clamp(0.0, (self.width - 1) as f32);
        let y = y.clamp(0.0, (self.height - 1) as f32);
        let (x0, y0) = (x.floor() as i32, y.floor() as i32);
        let (x1, y1) = ((x0 + 1).min(self.width - 1), (y0 + 1).min(self.height - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let px = |x: i32, y: i32| {
            let i = ((y * self.width + x) * 4) as usize;
            [self.pixels[i] as f32, self.pixels[i + 1] as f32, self.pixels[i + 2] as f32]
        };
        let (a, b, c, d) = (px(x0, y0), px(x1, y0), px(x0, y1), px(x1, y1));
        let mut out = [0.0; 3];
        for k in 0..3 {
            let top = a[k] + (b[k] - a[k]) * fx;
            let bot = c[k] + (d[k] - c[k]) * fx;
            out[k] = top + (bot - top) * fy;
        }
        out
    }
}

/// Tropfen mit echter Lichtbrechung (DESIGN.md, Bewegungsprinzip 7): Der fallende Tropfen ist
/// eine Linse, die den Bildschirm dahinter verkleinert und kopfüber zeigt (mit Glanzpunkt,
/// Lichtbündel und dunklerem Rand), sein Schatten wird beim Fallen schärfer; beim Aufprall
/// spritzen kleine Tröpfchen, danach laufen Wellen, die den Hintergrund wirklich verzerren
/// und oben links Licht fangen.
///
/// `t` ∈ [0,1], `s` = Skalierung, `c` = Aufprallpunkt in Gerätepixeln des Ausgangs.
/// Liefert vormultiplizierte ARGB8888-Pixel, Kantenlänge und linke obere Ecke (Gerätepixel).
pub fn draw_ripple_refracted(t: f32, s: f32, bd: &Backdrop, c: (f32, f32)) -> Option<(Vec<u8>, i32, (i32, i32))> {
    if !(0.0..1.0).contains(&t) {
        return None;
    }
    let tk = tokens();
    let r_max = tk.pointer.ripple_radius as f32 * s;
    let rings = tk.pointer.ripple_rings.max(1) as usize;
    const FALL: f32 = 0.16;
    const SPLASH: f32 = 0.14;
    const STAGGER: f32 = 0.13;
    let height = 90.0 * s; // Fallhöhe
    let half = (r_max + height + 24.0 * s).ceil() as i32;
    let side = half * 2;
    let (ox, oy) = (c.0.round() as i32 - half, c.1.round() as i32 - half);
    let accent = tk.colors.get("accent").copied().unwrap_or(nocta_design::Color { r: 94, g: 232, b: 210, a: 255 });
    let light = tk.colors.get("text-primary").copied().unwrap_or(nocta_design::Color { r: 244, g: 251, b: 250, a: 255 });
    let acc = [accent.b as f32, accent.g as f32, accent.r as f32];
    let lit = [light.b as f32, light.g as f32, light.r as f32];

    // Wellen: (Radius, Amplitude, Breite) je Ring
    let life = 1.0 - FALL - STAGGER * (rings as f32 - 1.0);
    let decel = tk.motion.ease_decelerate;
    let waves: Vec<(f32, f32, f32)> = (0..rings)
        .filter_map(|i| {
            let p = (t - FALL - STAGGER * i as f32) / life;
            (0.0..1.0).contains(&p).then(|| {
                let r = 4.0 * s + (r_max - 4.0 * s) * ease(decel, p) * (1.0 - 0.14 * i as f32);
                let amp = 1.0 * (1.0 - p).powf(1.3) * (1.0 - 0.2 * i as f32);
                let w = (5.0 + 9.0 * p) * s;
                (r, amp, w)
            })
        })
        .collect();
    let field = |d: f32| -> f32 {
        waves
            .iter()
            .map(|(r, a, w)| {
                let u = (d - r) / w;
                if u.abs() > 3.5 {
                    0.0
                } else {
                    a * (-u * u).exp() * (2.2 * u).cos()
                }
            })
            .sum()
    };
    let reach = waves.iter().map(|(r, _, w)| r + 3.5 * w).fold(0.0f32, f32::max);

    // Tropfen (im Fall) und Spritzer (nach dem Aufprall) als kleine Linsen: (Mitte, rx, ry)
    let mut lenses: Vec<((f32, f32), f32, f32)> = Vec::new();
    let mut shadow: Option<(f32, f32)> = None; // (Radius, Deckkraft) des Schattens am Aufprallpunkt
    let (cx, cy) = (half as f32, half as f32);
    if t < FALL {
        let u = t / FALL;
        let h = (1.0 - u * u) * height;
        let r = 15.0 * s;
        lenses.push(((cx, cy - h), r * (1.0 - 0.08 * u), r * (1.0 + 0.22 * u)));
        shadow = Some((13.0 * s * (1.0 + 0.7 * h / height), 0.5 * (1.0 - 0.6 * h / height)));
    } else if t < FALL + SPLASH {
        let u = (t - FALL) / SPLASH;
        for k in 0..7 {
            let ang = k as f32 / 7.0 * std::f32::consts::TAU + 0.4;
            let d = (10.0 + 36.0 * u) * s;
            let lift = 22.0 * s * 4.0 * u * (1.0 - u);
            let r = 3.2 * s * (1.0 - 0.45 * u);
            lenses.push(((cx + ang.cos() * d, cy + ang.sin() * d * 0.6 - lift), r, r));
        }
    }

    let mut out = vec![0u8; (side * side * 4) as usize];
    let (lx, ly) = (-0.6f32, -0.8f32); // Licht von oben links
    for y in 0..side {
        for x in 0..side {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let (gx, gy) = ((ox + x) as f32 + 0.5, (oy + y) as f32 + 0.5);
            let mut col: Option<[f32; 3]> = None;
            let mut alpha = 0.0f32;

            // Wasseroberfläche
            let (dx, dy) = (fx - cx, fy - cy);
            let d = dx.hypot(dy);
            if !waves.is_empty() && d < reach + 1.0 {
                let slope = field(d + 0.5) - field(d - 0.5); // Steigung je Pixel
                let (nx, ny) = if d > 0.01 { (dx / d, dy / d) } else { (0.0, 0.0) };
                let push = slope * 9.0 * s; // Brechung: Bild rückt mit der Neigung
                let mut c3 = bd.sample(gx - nx * push, gy - ny * push);
                let shade = (nx * lx + ny * ly) * slope * 2.2;
                for k in 0..3 {
                    c3[k] = if shade > 0.0 { c3[k] + (lit[k] - c3[k]) * shade.min(0.85) } else { c3[k] * (1.0 + shade.max(-0.45)) };
                }
                col = Some(c3);
                alpha = (reach + 1.0 - d).clamp(0.0, 1.0);
            }
            // Schatten des fallenden Tropfens
            if let Some((sr, sa)) = shadow {
                let q = d / sr;
                if q < 1.6 {
                    let base = col.unwrap_or_else(|| bd.sample(gx, gy));
                    let k = sa * (1.0 - (q / 1.6).powi(2)).max(0.0).powf(1.5);
                    col = Some(base.map(|v| v * (1.0 - k)));
                    alpha = 1.0;
                }
            }
            // Linsen (Tropfen, Spritzer)
            for ((lcx, lcy), rx, ry) in &lenses {
                let (ux, uy) = ((fx - lcx) / rx, (fy - lcy) / ry);
                let q2 = ux * ux + uy * uy;
                if q2 >= 1.0 {
                    continue;
                }
                let z = (1.0 - q2).sqrt();
                // kopfüber und verkleinert: Strahlen kreuzen sich in der Linse
                let mag = 2.4;
                let sx = (ox as f32 + lcx) - ux * rx * mag;
                let sy = (oy as f32 + lcy) - uy * ry * mag;
                let mut c3 = bd.sample(sx, sy);
                let rim = (1.0 - z).powi(3);
                for k in 0..3 {
                    c3[k] = c3[k] * (0.82 + 0.18 * z) * (1.0 - 0.55 * rim) + acc[k] * 0.08;
                }
                let spec = (-((ux + 0.38).powi(2) + (uy + 0.42).powi(2)) / 0.025).exp();
                let caustic = (-((ux - 0.2).powi(2) + (uy - 0.55).powi(2)) / 0.06).exp() * 0.4;
                let glow = (spec * 0.95 + caustic).min(1.0);
                for k in 0..3 {
                    c3[k] += (lit[k] - c3[k]) * glow;
                }
                let edge = ((1.0 - q2.sqrt()) * rx.min(*ry)).clamp(0.0, 1.0);
                let base = col.unwrap_or_else(|| bd.sample(gx, gy));
                col = Some([0, 1, 2].map(|k| base[k] + (c3[k] - base[k]) * edge));
                alpha = alpha.max(edge);
            }
            if let Some(c3) = col {
                let i = ((y * side + x) * 4) as usize;
                let a = alpha.clamp(0.0, 1.0);
                out[i] = (c3[0].clamp(0.0, 255.0) * a) as u8;
                out[i + 1] = (c3[1].clamp(0.0, 255.0) * a) as u8;
                out[i + 2] = (c3[2].clamp(0.0, 255.0) * a) as u8;
                out[i + 3] = (a * 255.0) as u8;
            }
        }
    }
    Some((out, side, (ox, oy)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(x: f64, y: f64) -> Point<f64, Logical> {
        (x, y).into()
    }

    #[test]
    fn config_parse_defaults_and_off() {
        assert_eq!(
            parse(""),
            Config {
                shake: true,
                shake_wiggles: DEFAULT_WIGGLES,
                ripple: true,
                theme: None,
                roles: Default::default(),
                color: crate::cursor::Style::Nocta
            }
        );
        assert_eq!(
            parse("shake=off\nripple=on\n"),
            Config {
                shake: false,
                shake_wiggles: DEFAULT_WIGGLES,
                ripple: true,
                theme: None,
                roles: Default::default(),
                color: crate::cursor::Style::Nocta
            }
        );
        assert_eq!(
            parse("ripple = off"),
            Config {
                shake: true,
                shake_wiggles: DEFAULT_WIGGLES,
                ripple: false,
                theme: None,
                roles: Default::default(),
                color: crate::cursor::Style::Nocta
            }
        );
        assert_eq!(parse("theme=Bibata\n").theme.as_deref(), Some("Bibata"));
        assert_eq!(parse("theme=nocta-zeiger\n").theme, None);
        // Einzelne Rollen, auch mit Dateien für andere Rollen; die alte Einstellung für Hände gilt weiter
        let c = parse("hands=Handschuh\ncolor=#39ff14\nrole.text=Paket/nocta/1. Groß/Link.cur\nrole.quatsch=x/y\n");
        assert_eq!(
            c.roles.iter().map(|(r, s)| (r.as_str(), s.as_str())).collect::<Vec<_>>(),
            [
                ("grab", "Handschuh/grab"),
                ("grabbing", "Handschuh/grabbing"),
                ("pointer", "Handschuh/pointer"),
                ("text", "Paket/nocta/1. Groß/Link.cur")
            ]
        );
        assert_eq!(parse("hands=\n").roles.len(), 0);
    }

    #[test]
    fn shaking_is_detected_but_normal_moves_are_not() {
        let t0 = Instant::now();
        // Gerade über den Bildschirm: kein Schütteln
        let mut d = ShakeDetector::default();
        let mut any = false;
        for i in 0..60 {
            any |= d.feed(t0 + Duration::from_millis(i * 8), pt(i as f64 * 20.0, 300.0));
        }
        assert!(!any, "gerade Bewegung ist kein Schütteln");
        // Langsames Hin und Her mit kleinem Weg (Feinarbeit): kein Schütteln
        let mut d = ShakeDetector::default();
        let mut any = false;
        for i in 0..80 {
            let x = 400.0 + ((i % 8) as f64 - 4.0).abs() * 5.0;
            any |= d.feed(t0 + Duration::from_millis(i * 16), pt(x, 300.0));
        }
        assert!(!any, "kleines Zittern ist kein Schütteln");
        // Schnelles Hin und Her über ±120 px: Schütteln
        let mut d = ShakeDetector::default();
        let mut hit = false;
        for i in 0..60u64 {
            let phase = (i % 12) as f64 / 12.0 * std::f64::consts::TAU;
            hit |= d.feed(t0 + Duration::from_millis(i * 8), pt(500.0 + 120.0 * phase.sin(), 300.0));
        }
        assert!(hit, "Schütteln erkannt");
    }

    /// Ein schnelles Hin und Her an der Kante x = 500…740 mit `strokes` Strichen à 60 ms
    fn strokes(d: &mut ShakeDetector, strokes: u64) -> bool {
        let t0 = Instant::now();
        let mut hit = false;
        for i in 0..strokes * 6 {
            let k = i / 6;
            let f = (i % 6) as f64 / 6.0;
            let x = if k % 2 == 0 { 500.0 + 240.0 * f } else { 740.0 - 240.0 * f };
            hit |= d.feed(t0 + Duration::from_millis(i * 10), pt(x, 300.0));
        }
        hit
    }

    #[test]
    fn shake_needs_the_third_wiggle_by_default() {
        // Zwei volle Wackler (vier Striche) reichen nicht mehr
        assert!(!strokes(&mut ShakeDetector::default(), 4), "zwei Wackler lösen nicht aus");
        // Beim dritten (sechster Strich beginnt nach dem fünften Wechsel) wird der Zeiger groß
        assert!(strokes(&mut ShakeDetector::default(), 6), "drei Wackler lösen aus");
        // Einstellbar: mit 2 schon nach zwei, mit 5 erst nach fünf
        assert!(strokes(&mut ShakeDetector::with_wiggles(2), 4));
        assert!(!strokes(&mut ShakeDetector::with_wiggles(5), 6));
        assert!(strokes(&mut ShakeDetector::with_wiggles(5), 10));
        // Ein schneller Kreis (je Achse nur ein Wechsel pro Runde) ist kein Schütteln mehr
        let t0 = Instant::now();
        let mut d = ShakeDetector::default();
        let mut any = false;
        for i in 0..40u64 {
            let a = i as f64 / 40.0 * std::f64::consts::TAU;
            any |= d.feed(t0 + Duration::from_millis(i * 10), pt(600.0 + 150.0 * a.cos(), 400.0 + 150.0 * a.sin()));
        }
        assert!(!any, "ein Kreis ist kein Schütteln");
        assert_eq!(parse("shake_wiggles=9\n").shake_wiggles, 6);
        assert_eq!(parse("").shake_wiggles, DEFAULT_WIGGLES);
    }

    #[test]
    fn ctrl_tap_drops_only_alone_and_short() {
        let mut fx = PointerFx { config: Config::default(), ..Default::default() };
        fx.config.theme = None;
        assert!(!fx.key(37, true, pt(10.0, 10.0), 0));
        assert!(fx.key(37, false, pt(10.0, 10.0), 0), "Strg tippen löst aus");
        assert_eq!(fx.ripple_count(), 1);
        // Strg+C: kein Tropfen
        fx.key(37, true, pt(0.0, 0.0), 0);
        fx.key(54, true, pt(0.0, 0.0), 0);
        fx.key(54, false, pt(0.0, 0.0), 0);
        assert!(!fx.key(37, false, pt(0.0, 0.0), 0));
        // Strg + Klick: kein Tropfen
        fx.key(105, true, pt(0.0, 0.0), 0);
        fx.cancel_tap();
        assert!(!fx.key(105, false, pt(0.0, 0.0), 0));
        // Zu lange gehalten (Ereigniszeiten): kein Tropfen
        fx.key(37, true, pt(0.0, 0.0), 1000);
        assert!(!fx.key(37, false, pt(0.0, 0.0), 1600));
        // Abgeschaltet: kein Tropfen
        fx.config.ripple = false;
        fx.key(37, true, pt(0.0, 0.0), 0);
        assert!(!fx.key(37, false, pt(0.0, 0.0), 0));
        assert_eq!(fx.ripple_count(), 1);
    }

    #[test]
    fn ripple_frames_have_rings_and_end() {
        // Mitte der Welle: deckende Pixel in Ringabstand, Mitte nicht voll deckend
        let (pm, half) = draw_ripple(0.45, 1.0).unwrap();
        let a = |x: u32, y: u32| pm.pixel(x, y).unwrap().alpha();
        let row: Vec<u8> = (half..half * 2).map(|x| a(x, half)).collect();
        assert!(row.iter().filter(|v| **v > 120).count() >= 3, "Wellenkämme sichtbar");
        assert!(a(half, half) < 120, "Mitte bleibt durchsichtig");
        assert!(draw_ripple(1.0, 1.0).is_none(), "nach dem Ende kein Bild");
        assert!(draw_ripple(0.05, 2.0).is_some(), "Tropfen fällt");
    }

    #[test]
    fn refracted_ripple_bends_the_backdrop() {
        // Senkrechte Streifen: Brechung verschiebt sie, an Stellen ohne Welle bleibt alles gleich
        let (w, h) = (600, 600);
        let mut px = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let v = if (x / 6) % 2 == 0 { 230 } else { 20 };
                px[(y * w + x) * 4..][..4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        let bd = Backdrop { pixels: &px, width: w as i32, height: h as i32 };
        let (out, side, (ox, oy)) = draw_ripple_refracted(0.45, 1.0, &bd, (300.0, 300.0)).unwrap();
        let mut changed = 0;
        let mut same = 0;
        for y in 0..side {
            for x in 0..side {
                let i = ((y * side + x) * 4) as usize;
                if out[i + 3] < 255 {
                    continue;
                }
                let (gx, gy) = ((ox + x) as usize, (oy + y) as usize);
                if out[i] as i32 - px[(gy * w + gx) * 4] as i32 == 0 {
                    same += 1;
                } else {
                    changed += 1;
                }
            }
        }
        assert!(changed > 2000, "Wellen verzerren das Bild ({changed} geändert)");
        assert!(same > 2000, "zwischen den Wellen bleibt das Bild ({same} gleich)");
        // Fallender Tropfen: Linse sichtbar
        assert!(draw_ripple_refracted(0.08, 1.0, &bd, (300.0, 300.0)).unwrap().0.chunks_exact(4).any(|p| p[3] == 255));
        assert!(draw_ripple_refracted(1.0, 1.0, &bd, (300.0, 300.0)).is_none());
    }

    /// Nur für Sichtprüfungen: `NOCTA_RIPPLE_PNG=/pfad/praefix cargo test ripple_png`
    #[test]
    fn ripple_png() {
        let Some(prefix) = std::env::var_os("NOCTA_RIPPLE_PNG") else { return };
        for (i, t) in [0.08, 0.2, 0.32, 0.5, 0.7, 0.9].iter().enumerate() {
            let (pm, _) = draw_ripple(*t, 1.0).unwrap();
            pm.save_png(format!("{}-{i}.png", prefix.to_string_lossy())).unwrap();
        }
    }
}
