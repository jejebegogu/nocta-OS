//! Zoom-Anzeige (D-201): Vergrößert oder verkleinert man in einer App den Inhalt, schweben oben mittig im Fenster
//! zwei Glas-Pillen: die Prozentzahl, deren Ziffern wie bei einem Zahlenschloss rollen, und „Zurücksetzen“.
//!
//! Die App meldet ihren Zoom per IPC `zoom` (Umbra über die Erweiterung Umbra-Video und `nocta-umbra-video`).
//! Zurückgesetzt wird mit Strg+0 an das Fenster. Nach einer Weile verschwinden die Pillen, aber nicht, solange der
//! Zeiger darauf liegt.

use crate::render::{NoctaElement, SceneCapture};
use crate::state::Nocta;
use nocta_i18n::tr;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::element::Kind;
use smithay::desktop::Window;
use smithay::output::Output;
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Logical, Point, Rectangle, Transform};
use std::cell::RefCell;
use std::time::{Duration, Instant};

/// So lange bleiben die Pillen nach dem letzten Zoomen stehen
const HOLD: Duration = Duration::from_millis(2200);
/// So lange darf eine App brauchen, ihren Zoom zu melden, bevor ihre eigene Anzeige zu sehen ist
const REPORT: Duration = Duration::from_millis(400);
const HEIGHT: i32 = 40;
const NUMBER_WIDTH: i32 = 96;
const GAP: i32 = 8;
/// Abstand unter den Leisten des Browsers bzw. von der Oberkante des Fensters
const TOP: i32 = 12;
/// Strg+0 (evdev-Code, xkb-Modifikator)
const RESET: (u32, u32) = (11, 4);

pub struct ZoomPill {
    window: Window,
    percent: u32,
    /// Zahl, von der aus gerollt wird
    before: u32,
    rolled: Instant,
    since: Instant,
    updated: Instant,
    hover: bool,
    over_reset: bool,
    /// Glas der beiden Pillen
    glass: [UserDataMap; 2],
    cache: RefCell<Option<(String, MemoryRenderBuffer)>>,
}

impl ZoomPill {
    /// Fortschritt der rollenden Ziffern, 1 = steht
    fn roll(&self, now: Instant) -> f32 {
        let m = &nocta_design::tokens().motion;
        let whole = m.slow as f32 / 1000.0 * nocta_design::motion::slowdown();
        nocta_design::motion::ease(m.ease_out, (now.duration_since(self.rolled).as_secs_f32() / whole).min(1.0))
    }

    /// (Deckkraft, Versatz nach oben); None = vorbei
    fn appearance(&self, now: Instant) -> Option<(f32, i32)> {
        let m = &nocta_design::tokens().motion;
        let slow = nocta_design::motion::slowdown();
        let part = |from: Duration, ms: u32| from.as_secs_f32() / (ms as f32 / 1000.0 * slow);
        let rest = now.duration_since(self.updated);
        if rest < HOLD {
            let e = nocta_design::motion::ease(m.ease_out, part(now.duration_since(self.since), m.normal as u32).min(1.0));
            return Some((e, ((1.0 - e) * 12.0).round() as i32));
        }
        let p = part(rest - HOLD, m.close as u32);
        let e = nocta_design::motion::ease(m.ease_accelerate, p.min(1.0));
        (p < 1.0).then_some((1.0 - e, (e * 8.0).round() as i32))
    }
}

fn reset_label() -> &'static str {
    tr("Zurücksetzen")
}

impl Nocta {
    /// IPC `zoom`: Die App `app` zeigt ihren Inhalt jetzt in `percent`
    pub fn show_zoom(&mut self, app: &str, percent: u32) {
        let is_app = |w: &Window| Nocta::app_id_of(w) == app && !crate::video_window::is_video_window(w);
        // Mit Strg+Mausrad zoomt man das Fenster unter dem Zeiger, auch wenn ein anderes den Fokus hat
        let under = self.space.element_under(self.pointer_location).map(|(w, _)| w.clone()).filter(&is_app);
        let Some(window) = under.or_else(|| self.space.elements().rev().find(|w| is_app(w)).cloned()) else { return };
        let now = Instant::now();
        match self.zoom_pill.as_mut().filter(|z| z.window == window && z.appearance(now).is_some()) {
            Some(z) => {
                if z.percent != percent {
                    (z.before, z.percent, z.rolled) = (z.percent, percent, now);
                }
                z.updated = now;
            }
            None => {
                self.zoom_pill = Some(ZoomPill {
                    window,
                    percent,
                    before: percent,
                    rolled: now,
                    since: now,
                    updated: now,
                    hover: false,
                    over_reset: false,
                    glass: Default::default(),
                    cache: RefCell::new(None),
                })
            }
        }
        self.needs_redraw = true;
    }

    /// Lage der beiden Pillen (global, logisch): Zahl und „Zurücksetzen“
    fn zoom_rects(&self) -> Option<[Rectangle<i32, Logical>; 2]> {
        let window = &self.zoom_pill.as_ref()?.window;
        let rect = self.space.element_geometry(window)?;
        let output = self.space.outputs_for_element(window).into_iter().next()?;
        let full = self.fullscreen_on(&output).as_ref() == Some(window);
        let bars = if !full && crate::decorations::is_glass_browser(window) { crate::decorations::BROWSER_BARS.1 } else { 0 };
        let reset = crate::chrome::zoom_reset_width(reset_label());
        let x = rect.loc.x + (rect.size.w - NUMBER_WIDTH - GAP - reset) / 2;
        let at = |x, w| Rectangle::new(Point::from((x, rect.loc.y + bars + TOP)), (w, HEIGHT).into());
        Some([at(x, NUMBER_WIDTH), at(x + NUMBER_WIDTH + GAP, reset)])
    }

    /// Liegt hier gerade eine der beiden Pillen?
    pub fn zoom_at(&self, pos: Point<f64, Logical>) -> bool {
        self.zoom_rects().is_some_and(|r| r.iter().any(|r| r.to_f64().contains(pos)))
    }

    pub fn zoom_motion(&mut self, pos: Point<f64, Logical>) {
        let Some(rects) = self.zoom_rects() else { return };
        let Some(z) = self.zoom_pill.as_mut() else { return };
        let over = rects.map(|r| r.to_f64().contains(pos));
        (z.hover, z.over_reset) = (over[0] || over[1], over[1]);
    }

    /// Klick auf „Zurücksetzen“; die Zahl selbst schluckt den Klick nur
    pub fn zoom_click(&mut self, pos: Point<f64, Logical>) -> bool {
        let Some(rects) = self.zoom_rects() else { return false };
        if rects[1].to_f64().contains(pos) {
            if let Some(window) = self.zoom_pill.as_ref().map(|z| z.window.clone()) {
                self.press_directly(&window, RESET.0, RESET.1);
            }
        }
        rects.iter().any(|r| r.to_f64().contains(pos))
    }

    /// Chromiums eigene Zoom-Blase soll nicht neben den Pillen stehen. Sie kommt oft einen Moment vor der Meldung
    /// der Erweiterung, deshalb wartet sie [`REPORT`] ab. War die Pille da, bleibt sie bis zum Ende weg.
    pub fn hides_zoom_bubble(&self, window: &Window, there: bool) -> bool {
        let cell = &crate::decorations::WindowData::get(window).zoom_bubble;
        if !there {
            cell.set(None);
            return false;
        }
        let (since, was) = cell.get().unwrap_or((Instant::now(), false));
        let ours = was || self.zoom_pill.as_ref().is_some_and(|z| &z.window == window);
        cell.set(Some((since, ours)));
        ours || since.elapsed() < REPORT
    }
}

/// Ist die Anzeige noch da? Räumt eine abgelaufene weg.
pub fn animating(state: &mut Nocta) -> bool {
    let gone = state.zoom_rects().is_none();
    let Some(z) = state.zoom_pill.as_mut() else { return false };
    let now = Instant::now();
    if z.hover {
        z.updated = now;
    }
    if gone || z.appearance(now).is_none() {
        state.zoom_pill = None;
    }
    true
}

/// Beide Pillen für `output`; `scene` ist alles, was darunter liegt
pub fn elements<R>(renderer: &mut R, state: &Nocta, output: &Output, scene: &[NoctaElement<R>], phys: (i32, i32)) -> Vec<NoctaElement<R>>
where
    R: SceneCapture,
    R::TextureId: Clone + Send + 'static,
{
    let now = Instant::now();
    let (Some(z), Some(rects), Some(geo)) = (&state.zoom_pill, state.zoom_rects(), state.space.output_geometry(output)) else {
        return Vec::new();
    };
    let Some((alpha, up)) = z.appearance(now) else { return Vec::new() };
    let all = rects[0].merge(rects[1]);
    if !geo.overlaps(all) {
        return Vec::new();
    }
    let scale = output.current_scale().fractional_scale();
    let k = scale.ceil() as i32;
    let local = |r: Rectangle<i32, Logical>| r.loc - geo.loc - Point::from((0, up));

    let roll = z.roll(now);
    let key = format!("{}|{}|{roll}|{}|{k}|{:?}", z.before, z.percent, z.over_reset, all.size);
    let mut cache = z.cache.borrow_mut();
    if cache.as_ref().is_none_or(|(c, _)| *c != key) {
        let number = crate::chrome::Rolling { before: z.before, now: z.percent, progress: roll };
        let f = crate::chrome::zoom_text((all.size.w, HEIGHT), NUMBER_WIDTH, GAP, &number, reset_label(), z.over_reset, k);
        *cache = Some((key, MemoryRenderBuffer::from_slice(&f.pixels, Fourcc::Argb8888, f.size, k, Transform::Normal, None)));
    }
    let mut out = Vec::new();
    if let Some((_, buf)) = cache.as_ref() {
        let at = local(all).to_f64();
        let e = MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            (at.x * scale, at.y * scale),
            buf,
            Some(alpha),
            None,
            None,
            Kind::Unspecified,
        );
        out.extend(e.map(NoctaElement::Memory));
    }
    crate::decorations::ELEMENT_ALPHA.with(|a| a.set(alpha));
    for (r, owner) in rects.iter().zip(&z.glass) {
        out.extend(crate::decorations::pill_elements(renderer, owner, local(*r), r.size, scale, scene, phys));
    }
    crate::decorations::ELEMENT_ALPHA.with(|a| a.set(1.0));
    out
}
