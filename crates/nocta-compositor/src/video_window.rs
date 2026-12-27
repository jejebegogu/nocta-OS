//! Schwebende Videos des Browsers (D-155, D-198).
//!
//! Umbra und andere Browser zeigen ein laufendes Video als eigenes kleines Fenster. Nocta legt es nach unten
//! rechts, hält es über allen anderen und lässt den Fokus, wo er ist. Verlässt man Umbra (minimiert oder größtenteils
//! verdeckt), drückt Nocta dort die Tastenfolge der Erweiterung Umbra-Video, und die holt das Video heraus.
//!
//! Dazu kommt ein Zahnrad für die Qualität, solange die Erweiterung Stufen meldet (IPC `video_quality`, über
//! `nocta-umbra-video`). Alle anderen Knöpfe im Fenster zeichnet der Browser selbst.

use crate::render::{NoctaElement, SceneCapture};
use crate::state::Nocta;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::element::Kind;
use smithay::desktop::Window;
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::wl_keyboard::KeyState;
use smithay::reexports::wayland_server::Resource;
use smithay::utils::{Logical, Point, Rectangle, Transform, SERIAL_COUNTER};
use smithay::wayland::seat::WaylandFocus;
use std::cell::RefCell;
use std::time::{Duration, Instant};

/// Umschalt+Alt+Einfg und Umschalt+Alt+Entf, wie im Manifest von Umbra-Video (evdev-Codes, xkb-Modifikatoren)
const LEAVE_KEY: u32 = 110;
const RETURN_KEY: u32 = 111;
const SHIFT_ALT: u32 = 1 | 8;
/// Ruht der Zeiger so lange, verschwindet das Zahnrad (wie die Knöpfe des Browsers)
const IDLE: Duration = Duration::from_secs(3);
/// Mitte des Zahnrads, von der Ecke unten rechts aus: links neben Chromiums Lautsprecher
const GEAR_AT: (i32, i32) = (94, 19);

/// Eine Stufe: Kennung der Seite und Beschriftung
pub type Level = (String, String);

/// Zahnrad und Liste der Qualitätsstufen am schwebenden Video
#[derive(Default)]
pub struct QualityMenu {
    levels: Vec<Level>,
    current: String,
    /// Socket von `nocta-umbra-video`, an den die Wahl geht
    reply: std::path::PathBuf,
    open: bool,
    hover: Option<Spot>,
    moved: Option<Instant>,
    cache: RefCell<Option<(String, MemoryRenderBuffer, (i32, i32))>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spot {
    Gear,
    Level(usize),
    Menu,
}

/// Schwebendes Video, das der Browser selbst als eigenes Fenster öffnet (Bild-in-Bild von Chromium und
/// Firefox, D-155)? Wayland kennt dafür keine eigene Art Fenster, deshalb zählen Titel und Kennung:
/// Chromium lässt die Kennung leer.
pub fn is_video_window(window: &Window) -> bool {
    let id = Nocta::app_id_of(window).to_lowercase();
    window.toplevel().is_some()
        && (id.is_empty() || id.contains("firefox") || crate::decorations::is_glass_browser(window))
        && is_video_title(&crate::decorations::window_title(window))
}

fn is_video_title(title: &str) -> bool {
    matches!(title.to_lowercase().replace('-', " ").as_str(), "bild im bild" | "bild in bild" | "picture in picture")
}

impl Nocta {
    /// Oberstes Fenster, das den Fokus erben kann: ein schwebendes Video liegt immer oben, soll ihn
    /// aber nicht bekommen, wenn ein anderes Fenster schließt
    pub fn top_window(&self) -> Option<Window> {
        self.space.elements().rev().find(|w| !is_video_window(w)).cloned()
    }

    /// Ein schwebendes Video öffnet unten rechts über allem und lässt den Fokus, wo er ist
    pub fn place_video_window(&mut self, window: &Window, area: Rectangle<i32, Logical>) {
        let data = crate::decorations::WindowData::get(window);
        let size = window.geometry().size;
        let loc = area.loc + Point::from(((area.size.w - size.w).max(0), (area.size.h - size.h).max(0)));
        data.placed.set(true);
        data.anim.start(crate::anim::Kind::Open);
        self.space.map_element(window.clone(), loc, false);
        if !data.pinned.get() {
            self.toggle_pin(window);
        }
    }

    /// Umbra-Fenster, die man seit eben nicht mehr sieht, lassen ihr laufendes Video herausspringen und holen
    /// es zurück, sobald sie wieder da sind
    pub fn notice_left_browsers(&mut self) {
        let windows: Vec<Window> = self.space.elements().cloned().collect();
        let screens: Vec<_> = self.space.outputs().filter_map(|o| self.space.output_geometry(o)).collect();
        let is_umbra = |w: &Window| Nocta::app_id_of(w) == "umbra" && !is_video_window(w);
        let mut seen = Vec::new();
        for (i, window) in windows.iter().enumerate().filter(|(_, w)| is_umbra(w)) {
            let Some(rect) = self.space.element_geometry(window) else { continue };
            let above = windows[i + 1..].iter().filter(|w| !is_video_window(w)).filter_map(|w| self.space.element_geometry(w));
            let on_screen: Vec<_> = screens.iter().filter_map(|s| s.intersection(rect)).collect();
            seen.push((window.clone(), mostly_covered(on_screen, above)));
        }
        seen.extend(self.minimized.iter().filter(|(w, _)| is_umbra(w)).map(|(w, _)| (w.clone(), true)));
        for (window, left) in seen {
            if left != crate::decorations::WindowData::get(&window).left.replace(left) {
                self.press_directly(&window, if left { LEAVE_KEY } else { RETURN_KEY }, SHIFT_ALT);
            }
        }
    }

    /// Tastenfolge direkt an ein Fenster, ohne dem Programm im Vordergrund den Fokus zu nehmen. Für Videos muss es
    /// ein Tastendruck sein: Ohne ihn erlaubt Chromium keiner Erweiterung, eines herauszuholen.
    pub fn press_directly(&mut self, window: &Window, key: u32, modifiers: u32) {
        let Some(surface) = window.wl_surface() else { return };
        let (Some(client), Some(keyboard)) = (surface.client(), self.seat.get_keyboard()) else { return };
        let focused = keyboard.current_focus().and_then(|f| f.wl_surface().map(|s| s.into_owned()));
        let elsewhere = !focused.is_some_and(|s| s.client().is_some_and(|c| c.id() == client.id()));
        let real = keyboard.modifier_state().serialized;
        let time = self.start_time.elapsed().as_millis() as u32;
        let serial = || SERIAL_COUNTER.next_serial().into();
        for kb in keyboard.client_keyboards(&client) {
            if elsewhere {
                kb.enter(serial(), &surface, Vec::new());
            }
            kb.modifiers(serial(), modifiers, 0, 0, real.layout_effective);
            kb.key(serial(), time, key, KeyState::Pressed);
            kb.key(serial(), time, key, KeyState::Released);
            if elsewhere {
                kb.modifiers(serial(), 0, 0, 0, real.layout_effective);
                kb.leave(serial(), &surface);
            } else {
                kb.modifiers(serial(), real.depressed, real.latched, real.locked, real.layout_effective);
            }
        }
    }

    /// Die Erweiterung meldet Stufen; ohne Stufen verschwindet das Zahnrad
    pub fn set_video_quality(&mut self, levels: Vec<Level>, current: String, reply: std::path::PathBuf) {
        let q = &mut self.video_quality;
        q.open &= q.levels == levels;
        (q.levels, q.current, q.reply) = (levels, current, reply);
        self.needs_redraw = true;
    }

    /// Lage des Zahnrads und der Liste (global, logisch), solange ein Video schwebt
    fn quality_rects(&self) -> Option<(Rectangle<i32, Logical>, Rectangle<i32, Logical>)> {
        if self.video_quality.levels.is_empty() {
            return None;
        }
        let window = self.space.elements().find(|w| is_video_window(w))?;
        let video = self.space.element_geometry(window)?;
        let output = self.space.outputs_for_element(window).into_iter().next()?;
        let area = self.space.output_geometry(&output)?;
        let d = crate::chrome::QUALITY_GEAR;
        let center = video.loc + video.size - Point::from(GEAR_AT);
        let gear = Rectangle::new(center - Point::from((d / 2, d / 2)), (d, d).into());
        let (w, h) = crate::chrome::quality_size(self.video_quality.levels.len());
        let x = (center.x - w / 2).clamp(area.loc.x + 8, (area.loc.x + area.size.w - w - 8).max(area.loc.x + 8));
        let y = (gear.loc.y - h - 8).max(area.loc.y + 8);
        Some((gear, Rectangle::new((x, y).into(), (w, h).into())))
    }

    fn quality_spot(&self, pos: Point<f64, Logical>) -> Option<Spot> {
        let (gear, menu) = self.quality_rects()?;
        let q = &self.video_quality;
        if q.open && menu.to_f64().contains(pos) {
            let row = crate::chrome::quality_row(pos.y - menu.loc.y as f64);
            return Some(row.filter(|i| *i < q.levels.len()).map_or(Spot::Menu, Spot::Level));
        }
        (gear.to_f64().contains(pos) && (q.open || self.gear_shown())).then_some(Spot::Gear)
    }

    fn gear_shown(&self) -> bool {
        self.video_quality.open || self.video_quality.moved.is_some_and(|t| t.elapsed() < IDLE)
    }

    /// Liegt hier gerade Zahnrad oder Liste?
    pub fn quality_at(&self, pos: Point<f64, Logical>) -> bool {
        self.quality_spot(pos).is_some()
    }

    /// Zeigerbewegung. Sie geht trotzdem an den Browser, sonst blendet er seine Knöpfe unter der Liste aus
    pub fn quality_motion(&mut self, pos: Point<f64, Logical>) {
        if self.video_quality.levels.is_empty() {
            return;
        }
        let over =
            self.space.elements().any(|w| is_video_window(w) && self.space.element_geometry(w).is_some_and(|r| r.to_f64().contains(pos)));
        let shown = self.gear_shown();
        self.video_quality.moved = over.then(Instant::now);
        let spot = self.quality_spot(pos);
        if shown != self.gear_shown() || spot != self.video_quality.hover {
            self.video_quality.hover = spot;
            self.needs_redraw = true;
        }
    }

    /// Klick auf Zahnrad oder Liste; ein Klick daneben schließt die Liste und geht weiter
    pub fn quality_click(&mut self, pos: Point<f64, Logical>) -> bool {
        let spot = self.quality_spot(pos);
        let q = &mut self.video_quality;
        let was = q.open;
        match spot {
            Some(Spot::Gear) => q.open = !q.open,
            Some(Spot::Level(i)) => {
                q.current = q.levels[i].0.clone();
                q.open = false;
                let sent = std::os::unix::net::UnixDatagram::unbound().and_then(|s| s.send_to(q.current.as_bytes(), &q.reply));
                if let Err(e) = sent {
                    tracing::warn!("Videoqualität nicht umgestellt: {e}");
                }
            }
            Some(Spot::Menu) => {}
            None => q.open = false,
        }
        self.needs_redraw |= spot.is_some() || was;
        spot.is_some()
    }
}

/// Weniger als die Hälfte von `rects` ist noch frei
fn mostly_covered(rects: Vec<Rectangle<i32, Logical>>, above: impl Iterator<Item = Rectangle<i32, Logical>>) -> bool {
    let area = |r: &[Rectangle<i32, Logical>]| r.iter().map(|r| r.size.w as i64 * r.size.h as i64).sum::<i64>();
    let all = area(&rects);
    area(&Rectangle::subtract_rects_many_in_place(rects, above)) * 2 < all
}

/// Zahnrad und Liste für `output`, liegen über allen Fenstern
pub fn quality_elements<R>(renderer: &mut R, state: &Nocta, output: &Output) -> Vec<NoctaElement<R>>
where
    R: SceneCapture,
    R::TextureId: Clone + Send + 'static,
{
    let q = &state.video_quality;
    let (Some((gear, menu)), Some(geo)) = (state.quality_rects(), state.space.output_geometry(output)) else { return Vec::new() };
    if !state.gear_shown() || !geo.overlaps(gear) {
        return Vec::new();
    }
    let scale = output.current_scale().fractional_scale();
    let k = scale.ceil() as i32;
    let all = gear.merge(menu);
    let key = format!("{:?}{:?}{}{:?}{}{k}", gear.loc - all.loc, menu.loc - all.loc, q.open, q.hover, q.current);
    let mut cache = q.cache.borrow_mut();
    if cache.as_ref().is_none_or(|(c, _, _)| *c != key) {
        let labels: Vec<(&str, bool)> = q.levels.iter().map(|(id, label)| (label.as_str(), *id == q.current)).collect();
        let row = match q.hover {
            Some(Spot::Level(i)) => Some(i),
            _ => None,
        };
        let at = |r: Rectangle<i32, Logical>| (r.loc.x - all.loc.x, r.loc.y - all.loc.y);
        let list = q.open.then_some((at(menu), labels.as_slice(), row));
        let f = crate::chrome::video_quality((all.size.w, all.size.h), at(gear), q.hover == Some(Spot::Gear), list, k);
        *cache = Some((key, MemoryRenderBuffer::from_slice(&f.pixels, Fourcc::Argb8888, f.size, k, Transform::Normal, None), f.offset));
    }
    let Some((_, buf, (ox, oy))) = cache.as_ref() else { return Vec::new() };
    let at = ((all.loc.x - geo.loc.x + ox) as f64 * scale, (all.loc.y - geo.loc.y + oy) as f64 * scale);
    let e = MemoryRenderBufferRenderElement::from_buffer(renderer, at, buf, None, None, None, Kind::Unspecified);
    e.into_iter().map(NoctaElement::Memory).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_counts_as_left_when_less_than_half_shows() {
        let r = |x, y, w, h| Rectangle::new((x, y).into(), (w, h).into());
        let page = || vec![r(0, 0, 1000, 800)];
        assert!(!mostly_covered(page(), [].into_iter()));
        assert!(!mostly_covered(page(), [r(500, 0, 900, 800)].into_iter()), "nebeneinander");
        assert!(mostly_covered(page(), [r(400, 0, 900, 800)].into_iter()));
        assert!(mostly_covered(page(), [r(0, 0, 400, 800), r(600, 0, 400, 800)].into_iter()));
    }
}
