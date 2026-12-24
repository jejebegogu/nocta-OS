//! Fensterwechsel mit Alt+Tab (D-047).
//!
//! Alt halten und Tab drücken öffnet ein Raster aller Fenster mit Live-Miniaturen (die Inhalte
//! laufen weiter, auch Videos; minimierte zeigen ihr letztes Bild), zuletzt benutzte zuerst, dann
//! die minimierten. Jedes weitere Tab (Umschalt+Tab rückwärts) wählt das nächste und holt es zur
//! Vorschau nach vorn; mit der Maus wählt Zeigen, ein Klick übernimmt sofort. Alt loslassen
//! fokussiert die Auswahl (minimierte kommen zurück), Escape bricht ab und lässt das
//! ursprüngliche Fenster vorn.

use crate::outputs::empty_buffer;
use crate::render::{NoctaElement, WinElement};
use crate::state::Nocta;
use nocta_design::motion::Anim;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::backend::renderer::element::utils::{Relocate, RelocateRenderElement, RescaleRenderElement};
use smithay::backend::renderer::element::AsRenderElements;
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::{ImportAll, ImportMem};
use smithay::desktop::Window;
use smithay::output::Output;
use smithay::utils::{IsAlive, Logical, Point, Scale, Transform};

/// Ein Listeneintrag: Titel, App, minimiert
pub type Entry = (String, String, bool);

pub struct Switcher {
    /// Fenster in Wechselreihenfolge und ob es beim Start minimiert war
    pub list: Vec<(Window, bool)>,
    pub sel: usize,
    /// Zelle unter der Maus (nur Hervorhebung, wählt nicht)
    pub hover: Option<usize>,
    /// Gleitende Auswahlmarke: x, y relativ zur Kachel (logisch), Puffer und Skalierung
    mark: std::cell::RefCell<Option<(Anim, Anim, MemoryRenderBuffer, i32)>>,
    /// Bildschirm, auf dem das Raster beim Öffnen erschien (bleibt dort, auch wenn die Maus wandert)
    pub output: Option<Output>,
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
            let output = self.space.output_under(self.pointer_location).next().cloned().or_else(|| self.primary_output());
            self.switcher = Some(Switcher {
                list,
                sel: 0,
                hover: None,
                mark: Default::default(),
                output,
                cache: std::cell::RefCell::new((String::new(), 0, empty_buffer(), (0, 0))),
            });
        }
        self.switch_prune();
        let Some(sw) = self.switcher.as_ref() else { return };
        let next = step(sw.sel, dir, sw.list.len());
        self.switch_select(next);
    }

    /// Eintrag `i` wählen und (wenn sichtbar) zur Vorschau nach vorn holen.
    fn switch_select(&mut self, i: usize) {
        let Some(sw) = self.switcher.as_mut() else { return };
        if i >= sw.list.len() {
            return;
        }
        sw.sel = i;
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

    /// Bildschirm, Ursprung der Kachel (global, logisch) und Raster des laufenden Umschalters.
    pub fn switch_layout(&self) -> Option<(Output, Point<i32, Logical>, crate::chrome::SwitcherGrid)> {
        let sw = self.switcher.as_ref()?;
        let output = sw.output.clone().filter(|o| self.space.outputs().any(|x| x == o)).or_else(|| self.primary_output())?;
        let area = self.usable_area(&output)?;
        let grid = crate::chrome::SwitcherGrid::new(sw.list.len(), (area.size.w, area.size.h), sw.sel);
        let (w, h) = grid.size;
        let origin = Point::from((area.loc.x + (area.size.w - w) / 2, area.loc.y + (area.size.h - h) / 2));
        Some((output, origin, grid))
    }

    /// Eintrag unter einem globalen Punkt.
    fn switch_hit(&self, pos: Point<f64, Logical>) -> Option<usize> {
        let (_, origin, grid) = self.switch_layout()?;
        grid.hit(pos.x - origin.x as f64, pos.y - origin.y as f64)
    }

    /// Mausbewegung bei offenem Umschalter: Zelle unter der Maus hervorheben (wählt nicht, erst
    /// der Klick). Gibt zurück, ob der Umschalter offen ist.
    pub fn switch_pointer_motion(&mut self, pos: Point<f64, Logical>) -> bool {
        if self.switcher.is_none() {
            return false;
        }
        let hit = self.switch_hit(pos);
        if let Some(sw) = self.switcher.as_mut() {
            if sw.hover != hit {
                sw.hover = hit;
                self.needs_redraw = true;
            }
        }
        true
    }

    /// Klick bei offenem Umschalter: auf eine Zelle übernimmt sie sofort, daneben bricht ab.
    /// Gibt zurück, ob der Klick verbraucht wurde.
    pub fn switch_pointer_click(&mut self, pos: Point<f64, Logical>) -> bool {
        if self.switcher.is_none() {
            return false;
        }
        match self.switch_hit(pos) {
            Some(i) => {
                self.switch_select(i);
                self.switch_commit();
            }
            None => self.switch_cancel(),
        }
        true
    }

    /// Minimierte Fenster im offenen Umschalter bekommen Frame-Callbacks, damit ihre Miniatur
    /// weiterläuft (sichtbare und verdeckte Fenster bekommen sie ohnehin).
    pub fn switch_send_frames(&self, output: &Output, time: std::time::Duration) {
        let Some(sw) = &self.switcher else { return };
        for (w, _) in sw.list.iter().filter(|(w, _)| !self.space.elements().any(|e| e == w)) {
            w.send_frame(output, time, Some(std::time::Duration::ZERO), |_, _| Some(output.clone()));
        }
    }
}

/// Das Raster mittig auf seinem Bildschirm: Live-Miniaturen über der Glaskachel.
pub fn elements<R>(renderer: &mut R, state: &Nocta, output: &Output) -> Vec<NoctaElement<R>>
where
    R: ImportAll + ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    let Some(sw) = &state.switcher else { return Vec::new() };
    let Some((target, origin, grid)) = state.switch_layout() else { return Vec::new() };
    if &target != output {
        return Vec::new();
    }
    let Some(geo) = state.space.output_geometry(output) else { return Vec::new() };
    let scale = output.current_scale().fractional_scale();
    let k = scale.ceil() as i32;
    let entries: Vec<_> = sw.list.iter().map(|(w, m)| entry(w, *m)).collect();
    if entries.is_empty() {
        return Vec::new();
    }
    let key = format!("{:?}|{grid:?}|{entries:?}", sw.hover);
    let mut cache = sw.cache.borrow_mut();
    if cache.0 != key || cache.1 != k {
        let px = (crate::chrome::SWITCHER_ICON * k) as u32;
        let icons: Vec<_> = entries.iter().map(|(_, app, _)| crate::app_icon::for_app_id(app, px)).collect();
        // Ohne Fenstertitel der Anzeigename aus dem Desktop-Eintrag („Dateien“ statt „nocta-files“)
        let shown: Vec<Entry> = entries
            .iter()
            .map(|(title, app, m)| (title.clone(), crate::app_icon::name_for_app_id(app).unwrap_or_else(|| app.clone()), *m))
            .collect();
        let f = crate::chrome::switcher(&shown, &icons, &grid, sw.sel, sw.hover, k);
        cache.2 = MemoryRenderBuffer::from_slice(&f.pixels, Fourcc::Argb8888, f.size, k, Transform::Normal, None);
        cache.0 = key;
        cache.1 = k;
        cache.3 = f.offset;
    }
    let (bx, by) = (origin.x - geo.loc.x, origin.y - geo.loc.y);
    let mut out: Vec<NoctaElement<R>> = Vec::new();
    // Miniaturen (oberstes Element zuerst, also vor der Kachel)
    for i in grid.visible() {
        let (Some((w, _)), Some((tx, ty, _, _))) = (sw.list.get(i), grid.thumb(i)) else { continue };
        if !w.alive() {
            continue;
        }
        let wg = w.geometry();
        let (f, (dx, dy)) = crate::chrome::switcher_fit((wg.size.w, wg.size.h));
        // Puffer-Ursprung: Fenstergeometrie beginnt bei wg.loc innerhalb des Puffers
        let lx = (bx + tx) as f64 + dx - wg.loc.x as f64 * f;
        let ly = (by + ty) as f64 + dy - wg.loc.y as f64 * f;
        let loc: Point<i32, smithay::utils::Physical> = Point::from(((lx * scale).round() as i32, (ly * scale).round() as i32));
        let alpha = if sw.list[i].1 { 0.45 } else { 1.0 };
        // In voller Größe am Ziel-Ursprung erzeugen, dann um diesen Ursprung verkleinern
        let elems: Vec<WaylandSurfaceRenderElement<R>> = w.render_elements(renderer, loc, Scale::from(scale), alpha);
        out.extend(elems.into_iter().map(|e| {
            let r = RescaleRenderElement::from_element(WinElement::Surface(e), loc, Scale::from(f));
            NoctaElement::Anim(RelocateRenderElement::from_element(r, (0, 0), Relocate::Relative))
        }));
    }
    // Auswahlmarke: gleitet schnell mit weicher Landung zur neuen Zelle (duration.fast, easeSpring)
    if let Some((cx, cy, _, _)) = grid.cell(sw.sel) {
        let m = &nocta_design::tokens().motion;
        let mut mark = sw.mark.borrow_mut();
        if mark.as_ref().is_none_or(|(_, _, _, mk)| *mk != k) {
            let f = crate::chrome::switcher_mark(k);
            let buf = MemoryRenderBuffer::from_slice(&f.pixels, Fourcc::Argb8888, f.size, k, Transform::Normal, None);
            let (ax, ay) = mark
                .as_ref()
                .map(|(x, y, _, _)| (*x, *y))
                .unwrap_or((Anim { area: "switcher", ..Anim::still(cx as f32) }, Anim { area: "switcher", ..Anim::still(cy as f32) }));
            *mark = Some((ax, ay, buf, k));
        }
        if let Some((ax, ay, buf, _)) = mark.as_mut() {
            ax.retarget(cx as f32, m.fast, m.ease_spring);
            ay.retarget(cy as f32, m.fast, m.ease_spring);
            let (mx, my) = (bx as f64 + ax.value() as f64, by as f64 + ay.value() as f64);
            if let Ok(e) =
                MemoryRenderBufferRenderElement::from_buffer(renderer, (mx * scale, my * scale), buf, None, None, None, Kind::Unspecified)
            {
                out.push(NoctaElement::Memory(e));
            }
        }
    }
    let (ox, oy) = cache.3;
    if let Ok(card) = MemoryRenderBufferRenderElement::from_buffer(
        renderer,
        (((bx + ox) as f64) * scale, ((by + oy) as f64) * scale),
        &cache.2,
        None,
        None,
        None,
        Kind::Unspecified,
    ) {
        out.push(NoctaElement::Memory(card));
    }
    out
}

/// Gleitet die Auswahlmarke noch?
pub fn animating(state: &Nocta) -> bool {
    state.switcher.as_ref().is_some_and(|sw| sw.mark.borrow().as_ref().is_some_and(|(x, y, _, _)| !x.done() || !y.done()))
}

#[cfg(test)]
mod tests {
    use super::step;
    use crate::chrome::{switcher_fit, SwitcherGrid};

    #[test]
    fn grid_wraps_rows_keeps_selection_visible_and_hits_cells() {
        // 3 Fenster auf 1280×760: eine Zeile mit drei Zellen
        let g = SwitcherGrid::new(3, (1280, 760), 0);
        assert_eq!((g.cols, g.rows, g.first_row), (3, 1, 0));
        let (x, y, w, h) = g.cell(1).unwrap();
        assert_eq!(g.hit((x + w / 2) as f64, (y + h / 2) as f64), Some(1));
        assert_eq!(g.hit(1.0, 1.0), None, "Rand der Kachel ist keine Zelle");
        // 30 Fenster auf kleinem Bildschirm: begrenzte Zeilen, Auswahl am Ende bleibt sichtbar
        let g = SwitcherGrid::new(30, (1280, 760), 29);
        assert!(g.rows < 30usize.div_ceil(g.cols));
        assert!(g.visible().contains(&29));
        assert!(g.cell(0).is_none());
        // Breitbild bekommt mehr Spalten, höchstens sechs
        assert_eq!(SwitcherGrid::new(12, (3440, 1400), 0).cols, 6);
    }

    #[test]
    fn thumbnail_keeps_aspect_ratio_and_never_upscales() {
        let (f, (dx, dy)) = switcher_fit((1920, 1080));
        assert!((f - 232.0 / 1920.0).abs() < 1e-9);
        assert_eq!(dx, 0.0);
        assert!(dy > 0.0, "16:9 in 232×144 bekommt oben und unten Rand");
        let (f, _) = switcher_fit((100, 80));
        assert_eq!(f, 1.0, "kleine Fenster nicht vergrößern");
    }

    #[test]
    fn steps_wrap_around_both_ways() {
        assert_eq!(step(0, 1, 3), 1);
        assert_eq!(step(2, 1, 3), 0);
        assert_eq!(step(0, -1, 3), 2);
        assert_eq!(step(0, 1, 1), 0);
        assert_eq!(step(0, 1, 0), 0);
    }
}
