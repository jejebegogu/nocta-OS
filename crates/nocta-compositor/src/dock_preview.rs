//! Fenstervorschau am Dock (D-188): Das Dock zeichnet Kachel, Titel und Knöpfe in seine Fläche
//! `nocta-dock-preview` und meldet per IPC `dock_preview`, welches Fenster in welches Feld gehört.
//! Der Compositor legt Live-Miniaturen und das Glas der Titel-Pillen darunter. So bleiben Fensterinhalte im Compositor, und
//! die Eingabe läuft wie bei jeder anderen Fläche der Shell.

use crate::anim::Xform;
use crate::decorations::WindowData;
use crate::render::{apply_xform, glass_under, NoctaElement, SceneCapture, WinElement};
use crate::state::Nocta;
use serde_json::Value;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::backend::renderer::element::utils::{CropRenderElement, RescaleRenderElement};
use smithay::backend::renderer::element::{AsRenderElements, Id, Kind};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::desktop::Window;
use smithay::output::Output;
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{IsAlive, Logical, Physical, Point, Rectangle, Scale, Size};

pub const NAMESPACE: &str = "nocta-dock-preview";

/// Deckkraft des dunklen Grunds hinter einem Bild: Durchsichtige Fenster (Glas) bleiben lesbar
const GROUND: f32 = 0.9;

pub struct DockPreview {
    pub output: String,
    /// Größe der Fläche, für die die Felder gelten (bis sie so groß ist, bleiben sie leer)
    size: Size<i32, Logical>,
    /// Fenster (WindowData::id) und Feld, relativ zur Fläche
    pub thumbs: Vec<(u64, Rectangle<i32, Logical>)>,
    /// Eckenradius der Bilder (0 = eckig)
    radius: i32,
    /// Glas-Pille über jedem Feld, relativ zur Fläche
    pills: Vec<Option<Rectangle<i32, Logical>>>,
    /// Zwischenspeicher je Feld: Bild (Schatten, runde Ecken) und Pille (Glas)
    caches: Vec<(UserDataMap, UserDataMap)>,
    /// Kennung des Grunds je Feld, für die Schadensverfolgung gleichbleibend
    grounds: Vec<Id>,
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
        let rect = |v: &Value| {
            let [x, y, w, h] = numbers(v).filter(|r: &[i32; 4]| r[2] > 0 && r[3] > 0)?;
            Some(Rectangle::new((x, y).into(), (w, h).into()))
        };
        let pills = thumbs.iter().map(|t| rect(&t["pill"])).collect();
        let thumbs = thumbs
            .iter()
            .map(|t| Some((t["id"].as_u64()?, rect(&t["rect"])?)))
            .collect::<Option<Vec<_>>>()
            .ok_or("thumbs: id und rect [x, y, b, h] erwartet")?;
        let radius = req["radius"].as_i64().unwrap_or(0).clamp(0, 64) as i32;
        let caches = thumbs.iter().map(|_| Default::default()).collect();
        let grounds = thumbs.iter().map(|_| Id::new()).collect();
        Ok(Some(DockPreview { output, size: (w, h).into(), thumbs, radius, pills, caches, grounds }))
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

/// Was unter der Vorschaufläche `area` (logisch, relativ zum Ausgang) liegt, auf die Szene `acc`
/// legen: je Fenster Schatten, Miniatur mit runden Ecken und darüber die Glas-Pille. `x`: laufende
/// Animation der Fläche, sie nimmt alles mit. Runde Ecken gibt es nur auf der GPU.
#[allow(clippy::too_many_arguments)]
pub fn below<R>(
    renderer: &mut R,
    state: &Nocta,
    output: &Output,
    area: Rectangle<i32, Logical>,
    x: &Xform,
    scale: f64,
    acc: &mut Vec<NoctaElement<R>>,
    phys: (i32, i32),
    wallpaper: Option<&nocta_design::wallpaper::Wallpaper>,
) where
    R: SceneCapture,
    R::TextureId: Clone + Send + 'static,
{
    let Some(p) = state.dock_preview.as_ref().filter(|p| p.output == output.name() && p.size == area.size) else { return };
    for (((id, field), pill), ((corners, glass), ground)) in p.thumbs.iter().zip(&p.pills).zip(p.caches.iter().zip(&p.grounds)) {
        let Some(w) = state.window_by_id(*id) else { continue };
        let r = p.radius.min(field.size.w / 2).min(field.size.h / 2);
        let place_at = Rectangle::new(area.loc + field.loc, field.size);
        let shadow = crate::decorations::shadow_under(renderer, corners, place_at, r as f32, scale);
        acc.splice(0..0, apply_xform(shadow, x, scale));
        let mut out = Vec::new();
        let geo = w.geometry();
        // Das Bild füllt sein Feld; das Dock hat es schon im Seitenverhältnis des Fensters angelegt
        let (w1, h1) = (geo.size.w.max(1) as f64, geo.size.h.max(1) as f64);
        let f = (field.size.w as f64 / w1).max(field.size.h as f64 / h1);
        let (dx, dy) = ((field.size.w as f64 - w1 * f) / 2.0, (field.size.h as f64 - h1 * f) / 2.0);
        // Lage im Ausgang, dann mit der Fläche um deren Ursprung skaliert und verschoben
        let place = |px: f64, py: f64| -> Point<f64, Logical> {
            let at = (area.loc.x as f64 + px, area.loc.y as f64 + py);
            Point::from((
                x.origin.x + (at.0 - x.origin.x) * x.scale.0 + x.offset.x,
                x.origin.y + (at.1 - x.origin.y) * x.scale.1 + x.offset.y,
            ))
        };
        let (left, top) = (field.loc.x as f64 + dx, field.loc.y as f64 + dy);
        let (fx, fy) = (field.loc.x as f64, field.loc.y as f64);
        let from: Point<i32, Physical> = place(fx, fy).to_physical(scale).to_i32_round();
        let to: Point<i32, Physical> = place(fx + field.size.w as f64, fy + field.size.h as f64).to_physical(scale).to_i32_round();
        // Schatten und Ränder, die ein Fenster selbst mitbringt, bleiben draußen
        let frame = Rectangle::new(from, (to.x - from.x, to.y - from.y).into());
        if r > 0 {
            let ph = |v: i32| (v as f64 * scale).round() as i32;
            let pane = crate::gpu_glass::Pane {
                x: ph(place_at.loc.x),
                y: ph(place_at.loc.y),
                w: ph(field.size.w),
                h: ph(field.size.h),
                radii: [r as f32 * scale as f32; 4],
                bevel: 0.0,
                refraction: 0.0,
                light: 0.0,
                saturation: 1.0,
                tint: [0.0; 4],
                grain: 0.0,
                grain_scale: 1.0,
            };
            if let Some(four) = renderer.gpu_corners(acc, phys, scale, corners, &pane, (r as f64 * scale).round() as i32) {
                let (at, s) = (place_at.loc, field.size);
                let spots = [(0, 0), (s.w - r, 0), (0, s.h - r), (s.w - r, s.h - r)];
                let patches = spots.into_iter().zip(four.iter()).map(|((cx, cy), t)| {
                    let at = (at.x + cx, at.y + cy).into();
                    NoctaElement::Texture(crate::decorations::texture_element(renderer, t, at, (r, r).into(), scale))
                });
                out.extend(apply_xform(patches.collect(), x, scale));
            }
        }
        let buffer: Point<i32, Physical> = place(left - geo.loc.x as f64 * f, top - geo.loc.y as f64 * f).to_physical(scale).to_i32_round();
        let zoom = Scale { x: f * x.scale.0, y: f * x.scale.1 };
        let elems: Vec<WaylandSurfaceRenderElement<R>> = w.render_elements(renderer, buffer, Scale::from(scale), x.alpha);
        out.extend(elems.into_iter().filter_map(|e| {
            let e = RescaleRenderElement::from_element(WinElement::Surface(e), buffer, zoom);
            CropRenderElement::from_element(e, Scale::from(scale), frame).map(NoctaElement::Cropped)
        }));
        // Hinter dem Bild; undurchsichtige Fenster verdecken ihn ganz
        let c = nocta_design::tokens().color("surface-sunken");
        let a = GROUND * x.alpha;
        let color = [c.r, c.g, c.b].map(|v| v as f32 / 255.0 * a);
        out.push(NoctaElement::Solid(SolidColorRenderElement::new(
            ground.clone(),
            frame,
            CommitCounter::default(),
            [color[0], color[1], color[2], a],
            Kind::Unspecified,
        )));
        acc.splice(0..0, out);
        if let Some(pill) = pill {
            let at = Rectangle::new(area.loc + pill.loc, pill.size);
            let g = glass_under(renderer, glass, at, scale, acc, phys, wallpaper);
            acc.splice(0..0, apply_xform(g, x, scale));
        }
    }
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
