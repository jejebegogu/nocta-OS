//! Fensterwechsel mit Alt+Tab (D-047).
//!
//! Alt halten und Tab drücken öffnet eine Liste aller Fenster, zuletzt benutzte zuerst, dann die
//! minimierten. Jedes weitere Tab (Umschalt+Tab rückwärts) wählt das nächste und holt es zur
//! Vorschau nach vorn. Alt loslassen fokussiert die Auswahl (minimierte kommen zurück), Escape
//! bricht ab und lässt das ursprüngliche Fenster vorn.

use crate::outputs::empty_buffer;
use crate::render::NoctaElement;
use crate::state::Nocta;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::ImportMem;
use smithay::desktop::Window;
use smithay::output::Output;
use smithay::utils::{IsAlive, Transform};

/// Ein Listeneintrag: Titel, App, minimiert
pub type Entry = (String, String, bool);

pub struct Switcher {
    /// Fenster in Wechselreihenfolge und ob es beim Start minimiert war
    pub list: Vec<(Window, bool)>,
    pub sel: usize,
    /// Zwischengespeichertes Bild: (Schlüssel, Skalierung, Puffer, Schattenrand)
    cache: std::cell::RefCell<(String, i32, MemoryRenderBuffer, (i32, i32))>,
}

/// Neue Auswahl nach einem Schritt `dir` (±1) in einer Liste der Länge `n`, im Kreis.
fn step(sel: usize, dir: i32, n: usize) -> usize {
    if n == 0 {
        return 0;
    }
    (sel as i64 + dir as i64).rem_euclid(n as i64) as usize
}

fn entry(w: &Window, minimized: bool) -> Entry {
    (crate::decorations::window_title(w), Nocta::app_id_of(w), minimized)
}

impl Nocta {
    /// Wechselbare Fenster: sichtbare von oben nach unten, dann minimierte (zuletzt minimiert zuerst).
    fn switch_candidates(&self) -> Vec<(Window, bool)> {
        let usable = |w: &Window| w.x11_surface().is_none_or(|x| !x.is_override_redirect());
        let shown = self
            .space
            .elements()
            .rev()
            .filter(|w| crate::decorations::WindowData::get(w).placed.get() && usable(w))
            .map(|w| (w.clone(), false));
        let hidden = self.minimized.iter().rev().filter(|(w, _)| usable(w)).map(|(w, _)| (w.clone(), true));
        shown.chain(hidden).collect()
    }

    /// Alt+Tab (dir = 1) bzw. Alt+Umschalt+Tab (dir = -1).
    pub fn switch_step(&mut self, dir: i32) {
        if self.switcher.is_none() {
            let list = self.switch_candidates();
            if list.is_empty() {
                return;
            }
            self.switcher = Some(Switcher { list, sel: 0, cache: std::cell::RefCell::new((String::new(), 0, empty_buffer(), (0, 0))) });
        }
        self.switch_prune();
        let Some(sw) = self.switcher.as_mut() else { return };
        sw.sel = step(sw.sel, dir, sw.list.len());
        let (w, minimized) = sw.list[sw.sel].clone();
        // Vorschau: sichtbares Fenster nach vorn holen, ohne den Tastaturfokus zu wechseln
        if !minimized && self.space.elements().any(|e| e == &w) {
            self.space.raise_element(&w, false);
            self.restack_pinned();
        }
        self.needs_redraw = true;
    }

    /// Alt losgelassen: Auswahl fokussieren (minimierte zurückholen).
    pub fn switch_commit(&mut self) {
        self.switch_prune();
        let Some(sw) = self.switcher.take() else { return };
        let (w, _) = sw.list[sw.sel].clone();
        if let Some(idx) = self.minimized.iter().position(|(m, _)| m == &w) {
            let (window, loc) = self.minimized.remove(idx);
            self.space.map_element(window.clone(), loc, true);
            self.start_restore_anim(&window);
        }
        if self.space.elements().any(|e| e == &w) {
            self.focus_window(&w, smithay::utils::SERIAL_COUNTER.next_serial());
        }
        self.needs_redraw = true;
    }

    /// Escape: abbrechen, das Fenster vom Anfang wieder nach vorn.
    pub fn switch_cancel(&mut self) {
        let Some(sw) = self.switcher.take() else { return };
        if let Some((w, false)) = sw.list.first().cloned() {
            if self.space.elements().any(|e| e == &w) {
                self.focus_window(&w, smithay::utils::SERIAL_COUNTER.next_serial());
            }
        }
        self.needs_redraw = true;
    }

    /// Geschlossene Fenster aus einer laufenden Liste nehmen.
    fn switch_prune(&mut self) {
        let Some(sw) = self.switcher.as_mut() else { return };
        let before = sw.list[sw.sel].0.clone();
        sw.list.retain(|(w, _)| w.alive());
        if sw.list.is_empty() {
            self.switcher = None;
            return;
        }
        sw.sel = sw.list.iter().position(|(w, _)| w == &before).unwrap_or(sw.sel.min(sw.list.len() - 1));
    }

    /// Für IPC und Tests: Titel der Liste und Auswahl.
    pub fn switch_state(&self) -> Option<(Vec<Entry>, usize)> {
        let sw = self.switcher.as_ref()?;
        Some((sw.list.iter().map(|(w, m)| entry(w, *m)).collect(), sw.sel))
    }
}

/// Die Liste mittig auf dem Bildschirm mit dem Zeiger (sonst dem Hauptbildschirm).
pub fn elements<R>(renderer: &mut R, state: &Nocta, output: &Output) -> Vec<NoctaElement<R>>
where
    R: ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    let Some(sw) = &state.switcher else { return Vec::new() };
    let target = state.space.output_under(state.pointer_location).next().cloned().or_else(|| state.primary_output());
    if target.as_ref() != Some(output) {
        return Vec::new();
    }
    let (Some(geo), Some(area)) = (state.space.output_geometry(output), state.usable_area(output)) else { return Vec::new() };
    let scale = output.current_scale().fractional_scale();
    let k = scale.ceil() as i32;
    let entries: Vec<_> = sw.list.iter().filter(|(w, _)| w.alive()).map(|(w, m)| entry(w, *m)).collect();
    if entries.is_empty() {
        return Vec::new();
    }
    let key = format!("{}|{entries:?}", sw.sel);
    let mut cache = sw.cache.borrow_mut();
    if cache.0 != key || cache.1 != k {
        let px = (crate::chrome::SWITCHER_ICON * k) as u32;
        let icons: Vec<_> = entries.iter().map(|(_, app, _)| crate::app_icon::for_app_id(app, px)).collect();
        // Unter dem Titel der Anzeigename aus dem Desktop-Eintrag („Dateien“ statt „nocta-files“)
        let shown: Vec<Entry> = entries
            .iter()
            .map(|(title, app, m)| (title.clone(), crate::app_icon::name_for_app_id(app).unwrap_or_else(|| app.clone()), *m))
            .collect();
        let f = crate::chrome::switcher(&shown, &icons, sw.sel, k);
        cache.2 = MemoryRenderBuffer::from_slice(&f.pixels, Fourcc::Argb8888, f.size, k, Transform::Normal, None);
        cache.0 = key;
        cache.1 = k;
        cache.3 = f.offset;
    }
    let (w, h) = crate::chrome::switcher_size(entries.len());
    let (ox, oy) = cache.3;
    let x = area.loc.x - geo.loc.x + (area.size.w - w) / 2 + ox;
    let y = area.loc.y - geo.loc.y + (area.size.h - h) / 2 + oy;
    MemoryRenderBufferRenderElement::from_buffer(
        renderer,
        (x as f64 * scale, y as f64 * scale),
        &cache.2,
        None,
        None,
        None,
        Kind::Unspecified,
    )
    .ok()
    .map(NoctaElement::Memory)
    .into_iter()
    .collect()
}

#[cfg(test)]
mod tests {
    use super::step;

    #[test]
    fn steps_wrap_around_both_ways() {
        assert_eq!(step(0, 1, 3), 1);
        assert_eq!(step(2, 1, 3), 0);
        assert_eq!(step(0, -1, 3), 2);
        assert_eq!(step(0, 1, 1), 0);
        assert_eq!(step(0, 1, 0), 0);
    }
}
