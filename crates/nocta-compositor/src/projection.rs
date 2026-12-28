//! Bildschirme umschalten mit Super+P (D-112): nur Hauptbildschirm, duplizieren, erweitern, nur
//! zweiter Bildschirm.
//!
//! Der Modus legt je angeschlossenem Bildschirm eine Rolle fest ([`Role`]); das Backend
//! (drm.rs, headless.rs) schaltet in `sync` genau das ein, was die Rollen sagen. Ein
//! ausgeschalteter Bildschirm ist für alles andere wie abgesteckt (hotplug.rs), ein
//! duplizierter zeigt das Bild des Hauptbildschirms und ist für Apps unsichtbar.
//!
//! Rückwege, damit nie alles dunkel bleibt:
//! - Rollen gelten nur, solange Haupt- und mindestens ein weiterer Bildschirm angeschlossen
//!   sind. Wird einer abgezogen, sind die übrigen sofort wieder an.
//! - „Nur zweiter Bildschirm“: liefert der Bildschirm nach [`CHECK_SECS`] kein Bild oder lässt er
//!   sich nicht einschalten, geht es von selbst zurück. Bei einem Bildschirm, der dafür noch
//!   nie benutzt wurde, fragt eine Karte nach; ohne Antwort geht es ebenfalls zurück.
//! - „Nur zweiter Bildschirm“ wird nicht über die Sitzung hinaus gespeichert.
//! - Nach „nur zweiter“ kommt beim Blättern „nur Hauptbildschirm“: Super halten, zweimal P,
//!   loslassen holt das Bild auch blind zurück.

use crate::decorations;
use crate::outputs::{self, empty_buffer, OutputConf};
use crate::render::NoctaElement;
use crate::state::{Backend, Nocta};
use nocta_design::motion::Anim;
use nocta_i18n::{tf, tr};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::ImportMem;
use smithay::desktop::Window;
use smithay::output::Output;
use smithay::utils::{IsAlive, Logical, Point, Rectangle, Transform};
use std::cell::RefCell;
use std::time::{Duration, Instant};

/// So lange darf der zweite Bildschirm bis zum ersten Bild brauchen
const CHECK_SECS: u64 = 5;
/// So lange steht ein Hinweis
const NOTICE: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    Internal,
    Mirror,
    #[default]
    Extend,
    External,
}

/// Reihenfolge der Karte und beim Blättern
pub const MODES: [Mode; 4] = [Mode::Internal, Mode::Mirror, Mode::Extend, Mode::External];

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Internal => "internal",
            Mode::Mirror => "mirror",
            Mode::Extend => "extend",
            Mode::External => "external",
        }
    }
    pub fn parse(s: &str) -> Option<Mode> {
        MODES.into_iter().find(|m| m.name() == s)
    }
    fn index(self) -> usize {
        MODES.iter().position(|m| *m == self).unwrap_or(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Eigener Teil der Arbeitsfläche
    On,
    /// Zeigt das Bild des Hauptbildschirms
    Mirror,
    Off,
}

/// Platz eines Fensters vor dem Umschalten
pub struct Home {
    pub window: Window,
    pub output: String,
    offset: Point<i32, Logical>,
}

struct Picker {
    sel: usize,
    hover: Option<usize>,
    /// Mit gehaltener Super-Taste geblättert: Loslassen übernimmt
    cycled: bool,
    output: Output,
    /// Beim Öffnen gelesen: Anzahl Bildschirme und geltender Modus (beim Zeichnen ist das
    /// Backend nicht greifbar)
    screens: usize,
    current: Mode,
    /// 0 = weg, 1 = da
    shown: Anim,
    closing: bool,
    /// Gleitende Auswahlmarke
    mark: RefCell<Option<(Anim, MemoryRenderBuffer, i32)>>,
}

impl Picker {
    fn enabled(&self) -> [bool; 4] {
        MODES.map(|m| self.screens > 1 || m == self.current)
    }
}

/// Nach „nur zweiter Bildschirm“: Kommt dort ein Bild an, und sieht es jemand?
struct Probation {
    since: Instant,
    before: Mode,
    /// Bild ist nachweislich angekommen
    alive: bool,
    /// Ende der Nachfrage; None = Bildschirm ist schon bekannt
    ask_until: Option<Instant>,
}

/// Zuletzt gezeichnete Karte: (Schlüssel, Skalierung, Puffer, Schattenrand)
struct CardCache(RefCell<(String, i32, MemoryRenderBuffer, (i32, i32))>);

impl Default for CardCache {
    fn default() -> Self {
        CardCache(RefCell::new((String::new(), 0, empty_buffer(), (0, 0))))
    }
}

#[derive(Default)]
pub struct Projection {
    mode: Mode,
    /// Zuletzt wirklich hergestellter Zustand
    applied: Mode,
    main: String,
    /// Bildschirme beim Wählen des Modus. Kommt ein fremder dazu, gilt wieder „erweitern“.
    known: Vec<String>,
    /// Anordnung vor dem Umschalten, für die Rückkehr zu „erweitern“
    layout: Vec<OutputConf>,
    homes: Vec<Home>,
    picker: Option<Picker>,
    probation: Option<Probation>,
    notice: Option<(String, String, Instant)>,
    cache: CardCache,
    /// Super wurde nach dem Blättern losgelassen: nach der Taste übernehmen
    pub release: bool,
    /// Laptopdeckel ist zu (lid.rs): der eingebaute Bildschirm bleibt aus, solange ein anderer da ist
    pub lid_closed: bool,
}

impl Projection {
    /// Was mit diesen angeschlossenen Bildschirmen tatsächlich gilt
    fn effective(&self, connected: &[String]) -> Mode {
        if self.lid_replaces_builtin(connected) {
            return Mode::External;
        }
        // Viele Monitore melden sich ab, sobald sie kein Bild mehr bekommen, und kurz darauf wieder an.
        // Bei „nur zweiter Bildschirm“ darf der abgeschaltete Hauptbildschirm deshalb fehlen.
        let main = connected.contains(&self.main);
        let others = connected.iter().any(|c| *c != self.main);
        let usable = others && (main || self.mode == Mode::External) && connected.iter().all(|c| self.known.contains(c));
        if usable {
            self.mode
        } else {
            Mode::Extend
        }
    }

    /// Deckel zu, und mindestens ein weiterer Bildschirm kann übernehmen
    fn lid_replaces_builtin(&self, connected: &[String]) -> bool {
        self.lid_closed && connected.iter().any(|n| crate::lid::is_builtin(n)) && connected.iter().any(|n| !crate::lid::is_builtin(n))
    }

    pub fn role(&self, name: &str, connected: &[String]) -> Role {
        let main = if self.lid_replaces_builtin(connected) { crate::lid::is_builtin(name) } else { name == self.main };
        match self.effective(connected) {
            Mode::Extend => Role::On,
            Mode::Internal if main => Role::On,
            Mode::Internal => Role::Off,
            Mode::Mirror if main => Role::On,
            Mode::Mirror => Role::Mirror,
            Mode::External if main => Role::Off,
            Mode::External => Role::On,
        }
    }
}

// ---- Gespeicherter Modus ----------------------------------------------------------------------

/// Zeile in `~/.config/nocta/display`: `projection mirror main=DP-1 known=DP-1,HDMI-A-1`
fn parse(text: &str) -> Option<(Mode, String, Vec<String>)> {
    let l = text.lines().find_map(|l| l.trim().strip_prefix("projection "))?;
    let mut it = l.split_whitespace();
    // „nur zweiter Bildschirm“ gilt nie über die Sitzung hinaus
    let mode = Mode::parse(it.next()?).filter(|m| *m != Mode::External)?;
    let (mut main, mut known) = (String::new(), Vec::new());
    for t in it {
        if let Some(v) = t.strip_prefix("main=") {
            main = v.to_string();
        } else if let Some(v) = t.strip_prefix("known=") {
            known = v.split(',').map(str::to_string).collect();
        }
    }
    (!main.is_empty()).then_some((mode, main, known))
}

/// Bildschirme, auf denen „nur zweiter Bildschirm“ schon einmal bestätigt wurde
fn parse_seen(text: &str) -> Vec<String> {
    text.lines().filter_map(|l| l.trim().strip_prefix("projection-seen ")).map(|n| n.trim().to_string()).collect()
}

fn write_lines(drop_line: impl Fn(&str) -> bool, add: Option<String>) {
    let old = crate::display::read_config().unwrap_or_default();
    let mut text: String = old.lines().filter(|l| !l.trim().is_empty() && !drop_line(l.trim())).map(|l| format!("{l}\n")).collect();
    if let Some(a) = add {
        text += &a;
        text.push('\n');
    }
    if text != old {
        if let Err(e) = crate::display::write_config(&text) {
            tracing::warn!("Bildschirm-Modus nicht gespeichert: {e}");
        }
    }
}

fn save(p: &Projection) {
    let line = matches!(p.mode, Mode::Internal | Mode::Mirror)
        .then(|| format!("projection {} main={} known={}", p.mode.name(), p.main, p.known.join(",")));
    write_lines(|l| l.starts_with("projection "), line);
}

/// Beim Start, nach der gespeicherten Anordnung
pub fn init(state: &mut Nocta) {
    let Some((mode, main, known)) = crate::display::read_config().and_then(|t| parse(&t)) else { return };
    let p = &mut state.projection;
    (p.mode, p.main, p.known) = (mode, main, known);
    sync(state);
}

// ---- Umschalten -------------------------------------------------------------------------------

/// Namen aller angeschlossenen Bildschirme, auch der ausgeschalteten
pub fn connected(state: &Nocta) -> Vec<String> {
    match &state.backend {
        Backend::Drm(b) => crate::drm::connected(b),
        Backend::Headless(b) => crate::headless::connected(b),
        _ => state.space.outputs().map(|o| o.name()).collect(),
    }
}

/// Der eingebaute Bildschirm eines Laptops, sonst der eingestellte Hauptbildschirm
fn main_of(state: &Nocta, connected: &[String]) -> String {
    connected.iter().find(|n| crate::lid::is_builtin(n)).cloned().or_else(|| state.primary_output().map(|o| o.name())).unwrap_or_default()
}

pub fn sync(state: &mut Nocta) {
    match &state.backend {
        Backend::Drm(_) => crate::drm::rescan_connectors(state),
        Backend::Headless(_) => crate::headless::sync(state),
        _ => {}
    }
}

/// Modus wählen (Karte, IPC, Einstellungen).
pub fn set(state: &mut Nocta, mode: Mode) -> Result<(), String> {
    let connected = connected(state);
    let before = state.projection.effective(&connected);
    if before == mode {
        return Ok(());
    }
    if connected.len() < 2 {
        return Err(tr("Es ist nur ein Bildschirm angeschlossen").into());
    }
    // Eine laufende Probe der Einstellungen gehört zum alten Zustand
    outputs::revert(state)?;
    if before == Mode::Extend {
        state.projection.main = main_of(state, &connected);
    }
    let p = &mut state.projection;
    p.mode = mode;
    p.known = connected.clone();
    p.probation = None;
    p.notice = None;
    sync(state);
    if let Err(e) = verify(state) {
        tracing::warn!("Bildschirm-Modus {}: {e}", mode.name());
        state.projection.mode = if before == Mode::External { Mode::Extend } else { before };
        sync(state);
        save(&state.projection);
        return Err(e);
    }
    tracing::info!(mode = mode.name(), "Bildschirm-Modus gewechselt");
    if mode == Mode::External {
        let seen = crate::display::read_config().map(|t| parse_seen(&t)).unwrap_or_default();
        let now = Instant::now();
        let new = state.space.outputs().any(|o| !seen.contains(&o.name()));
        state.projection.probation =
            Some(Probation { since: now, before, alive: false, ask_until: new.then(|| now + Duration::from_secs(outputs::trial_secs())) });
    }
    save(&state.projection);
    state.needs_redraw = true;
    Ok(())
}

/// Hat das Backend den gewünschten Zustand hergestellt?
fn verify(state: &Nocta) -> Result<(), String> {
    let on: Vec<String> = state.space.outputs().map(|o| o.name()).collect();
    match state.projection.mode {
        Mode::External if on.contains(&state.projection.main) => Err(tr("Der zweite Bildschirm lässt sich nicht einschalten").into()),
        Mode::Mirror if mirrors(state) == 0 => Err(tr("Der zweite Bildschirm lässt sich nicht einschalten").into()),
        _ => Ok(()),
    }
}

/// Wie viele Bildschirme zeigen gerade das Bild des Hauptbildschirms?
pub fn mirrors(state: &Nocta) -> usize {
    match &state.backend {
        Backend::Drm(b) => b.surfaces.iter().filter(|s| s.mirror()).count(),
        Backend::Headless(b) => b.mirrors(),
        _ => 0,
    }
}

/// Vom Backend, bevor es Bildschirme an- oder abschaltet: Anordnung und Fensterplätze merken.
pub fn before_sync(state: &mut Nocta, connected: &[String]) {
    match (state.projection.applied == Mode::Extend, state.projection.effective(connected) == Mode::Extend) {
        (true, false) => {
            state.projection.layout = outputs::current(state);
            state.projection.homes = homes(state);
        }
        // Rückkehr: Fenster, die das Umschalten verschoben hat, wollen an ihren alten Platz. Alle
        // anderen bleiben, wo sie sind, und ziehen mit ihrem Bildschirm mit.
        (false, true) => {
            let mut now = homes(state);
            for old in std::mem::take(&mut state.projection.homes) {
                if let Some(h) = now.iter_mut().find(|h| h.window == old.window && h.output != old.output) {
                    *h = old;
                }
            }
            state.projection.homes = now;
        }
        _ => {}
    }
}

/// Vom Backend, nachdem es Bildschirme an- oder abgeschaltet hat.
pub fn after_sync(state: &mut Nocta, connected: &[String]) {
    let now = state.projection.effective(connected);
    let before = std::mem::replace(&mut state.projection.applied, now);
    if now == Mode::Extend {
        if state.projection.mode == Mode::External {
            // Abgezogen: nicht beim nächsten Anstecken wieder alles umwerfen
            state.projection.mode = Mode::Extend;
        }
        state.projection.probation = None;
        if before != Mode::Extend {
            let layout = std::mem::take(&mut state.projection.layout);
            if state.space.outputs().all(|o| layout.iter().any(|c| c.name == o.name())) {
                if let Err(e) = outputs::apply(state, &layout) {
                    tracing::warn!("Vorige Anordnung nicht wiederhergestellt: {e}");
                }
            }
            let homes = std::mem::take(&mut state.projection.homes);
            go_home(state, homes);
        }
    } else if before != now {
        close_gaps(state);
    }
    // Eine offene Karte passt nicht mehr zu den angeschlossenen Bildschirmen
    if state.projection.picker.as_ref().is_some_and(|p| p.screens != connected.len() || !state.space.outputs().any(|o| o == &p.output)) {
        state.projection.picker = None;
    }
    state.lid_update(connected);
    state.needs_redraw = true;
}

/// Fehlt ein Bildschirm in der Mitte, die übrigen zusammenschieben (samt Fenstern), damit der
/// Zeiger nicht in ein Loch läuft.
fn close_gaps(state: &mut Nocta) {
    let mut rects: Vec<(String, Rectangle<i32, Logical>)> =
        state.space.outputs().filter_map(|o| Some((o.name(), state.space.output_geometry(o)?))).collect();
    let at_origin = rects.iter().map(|r| r.1.loc.x).min() == Some(0) && rects.iter().map(|r| r.1.loc.y).min() == Some(0);
    let connected = outputs::validate_layout(&rects).is_ok();
    if at_origin && connected {
        return;
    }
    let mut confs = outputs::current(state);
    if !connected {
        rects.sort_by_key(|(_, r)| (r.loc.x, r.loc.y));
        let mut x = 0;
        for (name, r) in &rects {
            if let Some(c) = confs.iter_mut().find(|c| &c.name == name) {
                c.pos = (x, 0);
            }
            x += r.size.w;
        }
    }
    let homes = homes(state);
    let pointer = state.output_at(state.pointer_location).and_then(|o| {
        let loc = state.space.output_geometry(&o)?.loc.to_f64();
        Some((o, state.pointer_location - loc))
    });
    match outputs::apply(state, &confs) {
        Ok(()) => {
            go_home(state, homes);
            // Der Zeiger zieht mit, sonst läge er neben dem Bild
            if let Some((o, offset)) = pointer {
                if let Some(g) = state.space.output_geometry(&o) {
                    state.pointer_location = g.loc.to_f64() + offset;
                }
            }
        }
        Err(e) => tracing::warn!("Bildschirme nicht zusammengeschoben: {e}"),
    }
}

pub fn homes(state: &Nocta) -> Vec<Home> {
    let shown = state.space.elements().filter_map(|w| Some((w, state.space.element_location(w)?, state.output_of_window(w)?)));
    let hidden = state.minimized.iter().filter_map(|(w, loc)| Some((w, *loc, state.output_at(loc.to_f64())?)));
    shown
        .chain(hidden)
        .filter_map(|(w, loc, o)| Some(Home { window: w.clone(), output: o.name(), offset: loc - state.space.output_geometry(&o)?.loc }))
        .collect()
}

/// Fenster an ihren gemerkten Platz setzen
pub fn go_home(state: &mut Nocta, homes: Vec<Home>) {
    for h in homes.into_iter().filter(|h| h.window.alive()) {
        let Some(o) = state.space.outputs().find(|o| o.name() == h.output).cloned() else { continue };
        let Some(geo) = state.space.output_geometry(&o) else { continue };
        let to = geo.loc + h.offset;
        if let Some(m) = state.minimized.iter_mut().find(|(w, _)| *w == h.window) {
            m.1 = to;
            continue;
        }
        let w = &h.window;
        if !state.space.elements().any(|e| e == w) || state.space.element_location(w) == Some(to) {
            continue;
        }
        let (full, max) = (decorations::is_fullscreen(w), decorations::is_maximized(w));
        if full {
            state.set_fullscreen(w, false, None);
        }
        if max {
            state.set_maximized(w, false);
        }
        state.relocate(w, to);
        if let Some(x) = w.x11_surface() {
            let _ = x.configure(Rectangle::new(to, x.geometry().size));
        }
        if max {
            state.set_maximized(w, true);
        }
        if full {
            state.set_fullscreen(w, true, Some(o));
        }
    }
}

/// Zum Speichern: Solange nicht erweitert ist, stimmen Lage und Hauptbildschirm der sichtbaren
/// Bildschirme nicht. Dann zählt die gemerkte Anordnung, nur Modus, Drehung und VRR sind neu.
pub fn layout_to_save(state: &mut Nocta, current: Vec<OutputConf>) -> Vec<OutputConf> {
    if state.projection.applied == Mode::Extend || state.projection.layout.is_empty() {
        return current;
    }
    for c in state.projection.layout.iter_mut() {
        if let Some(n) = current.iter().find(|n| n.name == c.name) {
            (c.mode, c.transform, c.vrr, c.scale) = (n.mode, n.transform, n.vrr, n.scale);
        }
    }
    state.projection.layout.clone()
}

/// Skalierung geändert: gemerkte logische Lagen mitziehen (display.rs)
pub fn remembered_layout(state: &mut Nocta) -> &mut Vec<OutputConf> {
    &mut state.projection.layout
}

/// Alle 250 ms (outputs.rs)
pub fn tick(state: &mut Nocta) {
    if state.projection.notice.as_ref().is_some_and(|(_, _, t)| t.elapsed() > NOTICE) {
        state.projection.notice = None;
        state.needs_redraw = true;
    }
    if state.idle.screen_off {
        return;
    }
    // Während eines Bildschirmfotos kommt keine Antwort durch: so lange steht der Countdown
    if state.is_frozen() {
        if let Some(p) = state.projection.probation.as_mut() {
            p.since += outputs::TICK;
            p.ask_until = p.ask_until.map(|t| t + outputs::TICK);
        }
        return;
    }
    let alive = state.projection.probation.is_some() && state.space.outputs().any(|o| presented(state, o));
    let Some(p) = state.projection.probation.as_mut() else { return };
    p.alive |= alive;
    let before = p.before;
    let limit = Duration::from_secs(CHECK_SECS.min(outputs::trial_secs()));
    if !p.alive && p.since.elapsed() > limit {
        give_up(state, before, tr("Auf dem zweiten Bildschirm kam kein Bild an."));
    } else if p.ask_until.is_some_and(|t| Instant::now() >= t) {
        give_up(state, before, tr("Auf dem zweiten Bildschirm hat niemand geantwortet."));
    } else if p.ask_until.is_some() {
        state.needs_redraw = true; // Countdown
    } else if p.alive {
        state.projection.probation = None;
    }
}

/// Hat dieser Bildschirm schon ein Bild gezeigt?
fn presented(state: &Nocta, output: &Output) -> bool {
    match &state.backend {
        Backend::Drm(b) => b.surfaces.iter().any(|s| &s.output == output && s.presented > 0),
        Backend::Headless(b) => b.presented(output),
        _ => true,
    }
}

fn give_up(state: &mut Nocta, before: Mode, why: &str) {
    tracing::warn!("{why} Zurück zu {}", before.name());
    if let Err(e) = set(state, before) {
        tracing::error!("Zurückschalten fehlgeschlagen: {e}");
    }
    notice(state, tr("Wieder wie vorher"), why);
}

pub fn notice(state: &mut Nocta, title: &str, text: &str) {
    state.projection.notice = Some((title.into(), text.into(), Instant::now()));
    state.needs_redraw = true;
}

// ---- Karte und Tasten -------------------------------------------------------------------------

/// Tasten bei offener Karte
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Key {
    Step(i32),
    Pick(usize),
    Commit,
    Cancel,
}

/// Nächster wählbarer Eintrag, im Kreis
fn step(sel: usize, dir: i32, enabled: [bool; 4]) -> usize {
    let mut i = sel as i32;
    for _ in 0..4 {
        i = (i + dir).rem_euclid(4);
        if enabled[i as usize] {
            return i as usize;
        }
    }
    sel
}

/// Größe der Karte bzw. der Nachfrage auf einem Bildschirm, mittig
pub fn centered(state: &Nocta, output: &Output, size: (i32, i32)) -> Option<Rectangle<i32, Logical>> {
    let a = state.usable_area(output)?;
    Some(Rectangle::new((a.loc.x + (a.size.w - size.0) / 2, a.loc.y + (a.size.h - size.1) / 2).into(), size.into()))
}

impl Nocta {
    pub fn projection_picking(&self) -> bool {
        self.projection.picker.as_ref().is_some_and(|p| !p.closing)
    }

    /// Fragt gerade eine Karte, ob das Bild zu sehen ist?
    pub fn projection_asking(&self) -> bool {
        self.projection.probation.as_ref().is_some_and(|p| p.ask_until.is_some())
    }

    /// Super losgelassen und vorher geblättert
    pub fn projection_cycled(&self) -> bool {
        self.projection_picking() && self.projection.picker.as_ref().is_some_and(|p| p.cycled)
    }

    /// Super+P: Karte öffnen, bei offener Karte blättern (dir = -1 rückwärts).
    pub fn projection_press(&mut self, dir: i32) {
        if self.projection_picking() {
            let logo = self.seat.get_keyboard().is_some_and(|k| k.modifier_state().logo);
            if let Some(p) = self.projection.picker.as_mut() {
                p.cycled |= logo;
            }
            return self.projection_key(Key::Step(dir));
        }
        let Some(output) = self.active_output() else { return };
        let mut shown = Anim { area: "switcher", ..Anim::still(0.0) };
        let m = &nocta_design::tokens().motion;
        shown.retarget(1.0, m.open, m.ease_out);
        self.projection.notice = None;
        let connected = connected(self);
        let current = self.projection.effective(&connected);
        self.projection.picker = Some(Picker {
            sel: current.index(),
            screens: connected.len(),
            current,
            hover: None,
            cycled: false,
            output,
            shown,
            closing: false,
            mark: Default::default(),
        });
        self.needs_redraw = true;
    }

    pub fn projection_key(&mut self, key: Key) {
        self.needs_redraw = true;
        if !self.projection_picking() {
            // Nachfrage „Siehst du dieses Bild?“
            match key {
                Key::Commit => self.projection_seen(),
                Key::Cancel => {
                    if let Some(p) = self.projection.probation.take() {
                        if let Err(e) = set(self, p.before) {
                            tracing::error!("Zurückschalten fehlgeschlagen: {e}");
                        }
                    }
                }
                _ => {}
            }
            return;
        }
        let Some(p) = self.projection.picker.as_mut() else { return };
        let enabled = p.enabled();
        match key {
            Key::Step(dir) => p.sel = step(p.sel, dir, enabled),
            Key::Pick(i) if enabled.get(i) == Some(&true) => {
                p.sel = i;
                self.projection_commit();
            }
            Key::Pick(_) => {}
            Key::Commit => self.projection_commit(),
            Key::Cancel => self.projection_close(),
        }
    }

    fn projection_close(&mut self) {
        if let Some(p) = self.projection.picker.as_mut().filter(|p| !p.closing) {
            let m = &nocta_design::tokens().motion;
            p.closing = true;
            p.shown.retarget(0.0, m.close, m.ease_accelerate);
            self.needs_redraw = true;
        }
    }

    pub fn projection_commit(&mut self) {
        let Some(sel) = self.projection.picker.as_ref().filter(|p| !p.closing).map(|p| p.sel) else { return };
        self.projection_close();
        if let Err(e) = set(self, MODES[sel]) {
            notice(self, tr("Umschalten ging nicht"), &e);
        }
    }

    /// „Ja, ich sehe das Bild“: für diese Bildschirme nie wieder fragen
    fn projection_seen(&mut self) {
        // Eine blinde Bestätigung zählt nicht: Ohne Bild geht es gleich von selbst zurück
        if !self.space.outputs().any(|o| presented(self, o)) {
            return;
        }
        let Some(p) = self.projection.probation.as_mut() else { return };
        p.ask_until = None;
        for o in self.space.outputs() {
            let line = format!("projection-seen {}", o.name());
            write_lines(|l| l == line, Some(line.clone()));
        }
        self.needs_redraw = true;
    }

    /// Andere Aktion ausgelöst oder weitergetippt: Karte weg, nichts ändern.
    pub fn projection_dismiss(&mut self) {
        if self.projection_picking() {
            self.projection_close();
        }
    }

    fn projection_tile_at(&self, pos: Point<f64, Logical>) -> Option<usize> {
        let p = self.projection.picker.as_ref()?;
        let r = centered(self, &p.output, crate::chrome::PROJECTION_SIZE)?;
        crate::chrome::projection_hit(pos.x - r.loc.x as f64, pos.y - r.loc.y as f64)
    }

    pub fn projection_motion(&mut self, pos: Point<f64, Logical>) {
        if !self.projection_picking() {
            return;
        }
        let hit = self.projection_tile_at(pos);
        if let Some(p) = self.projection.picker.as_mut().filter(|p| p.hover != hit) {
            p.hover = hit;
            self.needs_redraw = true;
        }
    }

    /// Mausklick. `true`: verbraucht.
    pub fn projection_click(&mut self, pos: Point<f64, Logical>) -> bool {
        if self.projection_picking() {
            match self.projection_tile_at(pos) {
                Some(i) => self.projection_key(Key::Pick(i)),
                None => self.projection_close(),
            }
            return true;
        }
        // „Klick behält es“: Wer irgendwohin klickt, sieht das Bild
        if self.projection_asking() {
            self.projection_seen();
            return true;
        }
        false
    }

    /// Für IPC, Einstellungen und Tests
    pub fn projection_state(&self) -> serde_json::Value {
        let c = connected(self);
        serde_json::json!({
            "ok": true, "mode": self.projection.effective(&c).name(), "connected": c, "mirrors": mirrors(self),
            "picker": self.projection.picker.as_ref().filter(|p| !p.closing).map(|p| MODES[p.sel].name()),
            "asking": self.projection_asking(),
            "notice": self.projection.notice.as_ref().map(|(_, t, _)| t.clone()),
        })
    }
}

/// Läuft eine Animation der Karte? Räumt eine ausgeblendete weg.
pub fn animating(state: &mut Nocta) -> bool {
    let Some(p) = state.projection.picker.as_ref() else { return false };
    if p.closing && p.shown.done() {
        state.projection.picker = None;
        return true; // ein letztes Bild ohne Karte
    }
    !p.shown.done() || p.mark.borrow().as_ref().is_some_and(|(x, _, _)| !x.done())
}

pub fn elements<R>(renderer: &mut R, state: &Nocta, output: &Output) -> Vec<NoctaElement<R>>
where
    R: ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    let p = &state.projection;
    let Some(geo) = state.space.output_geometry(output) else { return Vec::new() };
    let scale = output.current_scale().fractional_scale();
    let k = scale.ceil() as i32;
    let mut out = Vec::new();
    let mut push = |buf: &MemoryRenderBuffer, x: f64, y: f64, alpha: f32| {
        let at = ((x - geo.loc.x as f64) * scale, (y - geo.loc.y as f64) * scale);
        if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(renderer, at, buf, Some(alpha), None, None, Kind::Unspecified) {
            out.push(NoctaElement::Memory(e));
        }
    };
    let card = |key: String, draw: &dyn Fn() -> crate::chrome::Frame| {
        let mut c = p.cache.0.borrow_mut();
        if c.0 != key || c.1 != k {
            let f = draw();
            *c = (key, k, MemoryRenderBuffer::from_slice(&f.pixels, Fourcc::Argb8888, f.size, k, Transform::Normal, None), f.offset);
        }
        (c.2.clone(), c.3)
    };
    if let Some(pk) = p.picker.as_ref().filter(|pk| &pk.output == output) {
        let Some(r) = centered(state, output, crate::chrome::PROJECTION_SIZE) else { return Vec::new() };
        let alpha = pk.shown.value().clamp(0.0, 1.0);
        let y = r.loc.y as f64 + (1.0 - alpha as f64) * 12.0;
        let (n, current, enabled) = (pk.screens, pk.current.index(), pk.enabled());
        let hint =
            if n < 2 { tr("Kein zweiter Bildschirm angeschlossen") } else { tr("P blättert · Eingabe übernimmt · Esc bricht ab") };
        let external = if n > 2 { tr("Ohne Hauptbildschirm") } else { tr("Nur zweiter Bildschirm") };
        let labels = [tr("Nur Hauptbildschirm"), tr("Duplizieren"), tr("Erweitern"), external];
        let key = format!("p{:?}{current}{enabled:?}{n}", pk.hover);
        let (buf, off) = card(key, &|| crate::chrome::projection_card(labels, current, pk.hover, enabled, hint, k));
        // Auswahlmarke liegt über der Karte und gleitet zum gewählten Feld
        let (tx, ty, _, _) = crate::chrome::projection_tile(pk.sel);
        let m = &nocta_design::tokens().motion;
        let mut mark = pk.mark.borrow_mut();
        if mark.as_ref().is_none_or(|(_, _, mk)| *mk != k) {
            let f = crate::chrome::projection_mark(k);
            let b = MemoryRenderBuffer::from_slice(&f.pixels, Fourcc::Argb8888, f.size, k, Transform::Normal, None);
            let x = mark.as_ref().map(|(x, _, _)| *x).unwrap_or(Anim { area: "switcher", ..Anim::still(tx as f32) });
            *mark = Some((x, b, k));
        }
        if let Some((x, b, _)) = mark.as_mut() {
            x.retarget(tx as f32, m.fast, m.ease_spring);
            push(b, r.loc.x as f64 + x.value() as f64, y + ty as f64, alpha);
        }
        push(&buf, (r.loc.x + off.0) as f64, y + off.1 as f64, alpha);
        return out;
    }
    let ask = p.probation.as_ref().and_then(|x| x.ask_until);
    let (title, text) = match (ask, &p.notice) {
        (Some(t), _) => {
            let left = t.saturating_duration_since(Instant::now()).as_secs_f32().ceil() as i32;
            (
                tr("Siehst du dieses Bild?").to_string(),
                tf!(
                    "Eingabe oder Klick behält es, sonst geht es in {left} s zurück.",
                    "Enter or a click keeps it, otherwise it reverts in {left} s."
                ),
            )
        }
        (None, Some((a, b, _))) => (a.clone(), b.clone()),
        _ => return Vec::new(),
    };
    let Some(r) = centered(state, output, crate::chrome::MESSAGE_SIZE) else { return Vec::new() };
    let (buf, off) = card(format!("m{title}|{text}"), &|| crate::chrome::message_card(&title, &text, k));
    push(&buf, (r.loc.x + off.0) as f64, (r.loc.y + off.1) as f64, 1.0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(mode: Mode) -> Projection {
        Projection { mode, main: "DP-1".into(), known: vec!["DP-1".into(), "HDMI-A-1".into()], ..Default::default() }
    }

    #[test]
    fn something_is_always_on() {
        let names = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        for m in MODES {
            for c in [&["DP-1"][..], &["HDMI-A-1"], &["DP-1", "HDMI-A-1"], &["DP-1", "HDMI-A-1", "DP-9"], &["DP-9", "HDMI-A-1"]] {
                let c = names(c);
                assert!(c.iter().any(|n| p(m).role(n, &c) == Role::On), "{m:?} mit {c:?}: alles aus");
            }
        }
        let both = names(&["DP-1", "HDMI-A-1"]);
        assert_eq!(p(Mode::External).role("DP-1", &both), Role::Off);
        assert_eq!(p(Mode::Mirror).role("HDMI-A-1", &both), Role::Mirror);
        // Ein fremder Bildschirm kommt dazu: wieder erweitern
        assert_eq!(p(Mode::Internal).effective(&names(&["DP-1", "HDMI-A-1", "DP-9"])), Mode::Extend);
    }

    #[test]
    fn external_is_never_restored_from_disk() {
        assert_eq!(
            parse("scale=1\nprojection mirror main=DP-1 known=DP-1,HDMI-A-1\n"),
            Some((Mode::Mirror, "DP-1".into(), vec!["DP-1".into(), "HDMI-A-1".into()]))
        );
        assert_eq!(parse("projection external main=DP-1 known=DP-1,HDMI-A-1"), None);
        assert_eq!(parse_seen("projection-seen DP-2\nprojection mirror main=A known=A"), vec!["DP-2".to_string()]);
    }

    #[test]
    fn stepping_wraps_and_skips_disabled() {
        assert_eq!(step(3, 1, [true; 4]), 0, "von „nur zweiter“ blind zum Hauptbildschirm");
        assert_eq!(step(0, -1, [true; 4]), 3);
        assert_eq!(step(2, 1, [false, false, true, false]), 2);
    }
}
