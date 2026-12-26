//! Fenstervorschau am Dock (D-184): Das Dock zeichnet Kachel, Titel und Knöpfe in seine Fläche
//! `nocta-dock-preview` und meldet per IPC `dock_preview`, welches Fenster in welches Feld gehört.
//! Der Compositor legt die Live-Miniaturen darüber. So bleiben Fensterinhalte im Compositor, und
//! die Eingabe läuft wie bei jeder anderen Fläche der Shell.

use crate::anim::Xform;
use crate::decorations::WindowData;
use crate::render::{NoctaElement, WinElement};
use crate::state::Nocta;
use serde_json::Value;
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::backend::renderer::element::utils::{CropRenderElement, RescaleRenderElement};
use smithay::backend::renderer::element::AsRenderElements;
use smithay::backend::renderer::{ImportAll, ImportMem};
use smithay::desktop::Window;
use smithay::output::Output;
use smithay::utils::{IsAlive, Logical, Physical, Point, Rectangle, Scale, Size};

pub const NAMESPACE: &str = "nocta-dock-preview";

pub struct DockPreview {
    pub output: String,
    /// Größe der Fläche, für die die Felder gelten (bis sie so groß ist, bleiben sie leer)
    size: Size<i32, Logical>,
    /// Fenster (WindowData::id) und Feld, relativ zur Fläche
    pub thumbs: Vec<(u64, Rectangle<i32, Logical>)>,
}

fn numbers<const N: usize>(v: &Value) -> Option<[i32; N]> {
    let list: Vec<i32> = v.as_array()?.iter().filter_map(|n| n.as_i64().map(|n| n as i32)).collect();
    list.try_into().ok()
}

impl DockPreview {
    /// Anfrage lesen; ohne Felder ist die Vorschau zu
    pub fn parse(req: &Value) -> Result<Option<DockPreview>, String> {
        let thumbs = req["thumbs"].as_array().ok_or("thumbs fehlt")?;
        if thumbs.is_empty() {
            return Ok(None);
        }
        let output = req["output"].as_str().ok_or("output fehlt")?.to_string();
        let [w, h] = numbers(&req["size"]).ok_or("size: [Breite, Höhe] erwartet")?;
        let thumbs = thumbs
            .iter()
            .map(|t| {
                let [x, y, w, h] = numbers(&t["rect"]).filter(|r: &[i32; 4]| r[2] > 0 && r[3] > 0)?;
                Some((t["id"].as_u64()?, Rectangle::new((x, y).into(), (w, h).into())))
            })
            .collect::<Option<Vec<_>>>()
            .ok_or("thumbs: id und rect [x, y, b, h] erwartet")?;
        Ok(Some(DockPreview { output, size: (w, h).into(), thumbs }))
    }
}

impl Nocta {
    /// Fenster (auch minimiertes) zu seiner Kennung
    pub fn window_by_id(&self, id: u64) -> Option<Window> {
        self.space.elements().chain(self.minimized.iter().map(|(w, _)| w)).find(|w| WindowData::get(w).id == id && w.alive()).cloned()
    }

    /// Minimierte Fenster in der Vorschau weiterlaufen lassen (die anderen bekommen ihren Takt ohnehin)
    pub fn dock_preview_send_frames(&self, output: &Output, time: std::time::Duration) {
        let Some(p) = self.dock_preview.as_ref().filter(|p| p.output == output.name()) else { return };
        for (w, _) in self.minimized.iter().filter(|(w, _)| p.thumbs.iter().any(|(id, _)| *id == WindowData::get(w).id)) {
            w.send_frame(output, time, Some(std::time::Duration::ZERO), |_, _| Some(output.clone()));
        }
    }
}

/// Miniaturen über der Vorschaufläche `area` (logisch, relativ zum Ausgang). `x`: laufende
/// Animation der Fläche, sie nimmt die Miniaturen mit.
pub fn thumbnails<R>(
    renderer: &mut R,
    state: &Nocta,
    output: &Output,
    area: Rectangle<i32, Logical>,
    x: &Xform,
    scale: f64,
) -> Vec<NoctaElement<R>>
where
    R: ImportAll + ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    let Some(p) = state.dock_preview.as_ref().filter(|p| p.output == output.name() && p.size == area.size) else { return Vec::new() };
    let mut out = Vec::new();
    for (id, field) in &p.thumbs {
        let Some(w) = state.window_by_id(*id) else { continue };
        let geo = w.geometry();
        let (f, (dx, dy)) = crate::chrome::thumb_fit((geo.size.w, geo.size.h), (field.size.w, field.size.h));
        // Lage im Ausgang, dann mit der Fläche um deren Ursprung skaliert und verschoben
        let place = |px: f64, py: f64| -> Point<f64, Logical> {
            let at = (area.loc.x as f64 + px, area.loc.y as f64 + py);
            Point::from((
                x.origin.x + (at.0 - x.origin.x) * x.scale.0 + x.offset.x,
                x.origin.y + (at.1 - x.origin.y) * x.scale.1 + x.offset.y,
            ))
        };
        let (left, top) = (field.loc.x as f64 + dx, field.loc.y as f64 + dy);
        let from: Point<i32, Physical> = place(left, top).to_physical(scale).to_i32_round();
        let to: Point<i32, Physical> = place(left + geo.size.w as f64 * f, top + geo.size.h as f64 * f).to_physical(scale).to_i32_round();
        // Schatten und Ränder, die ein Fenster selbst mitbringt, bleiben draußen
        let frame = Rectangle::new(from, (to.x - from.x, to.y - from.y).into());
        let buffer: Point<i32, Physical> = place(left - geo.loc.x as f64 * f, top - geo.loc.y as f64 * f).to_physical(scale).to_i32_round();
        let zoom = Scale { x: f * x.scale.0, y: f * x.scale.1 };
        let elems: Vec<WaylandSurfaceRenderElement<R>> = w.render_elements(renderer, buffer, Scale::from(scale), x.alpha);
        out.extend(elems.into_iter().filter_map(|e| {
            let e = RescaleRenderElement::from_element(WinElement::Surface(e), buffer, zoom);
            CropRenderElement::from_element(e, Scale::from(scale), frame).map(NoctaElement::Cropped)
        }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn request_is_checked_and_empty_means_closed() {
        let ok = json!({"output": "A", "size": [260, 200], "thumbs": [{"id": 3, "rect": [10, 40, 232, 144]}]});
        let p = DockPreview::parse(&ok).unwrap().unwrap();
        assert_eq!((p.size.w, p.thumbs[0].0, p.thumbs[0].1.size.h), (260, 3, 144));
        assert!(DockPreview::parse(&json!({"thumbs": []})).unwrap().is_none());
        for bad in [
            json!({}),
            json!({"output": "A", "size": [1], "thumbs": [{"id": 3, "rect": [0, 0, 1, 1]}]}),
            json!({"output": "A", "size": [9, 9], "thumbs": [{"id": 3, "rect": [0, 0, 0, 1]}]}),
        ] {
            assert!(DockPreview::parse(&bad).is_err(), "{bad}");
        }
    }
}
