//! Zusammenstellen der Render-Elemente eines Ausgangs (unabhängig vom Renderer).

use crate::decorations;
use crate::glass::Scene;
use crate::state::Nocta;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::element::surface::{render_elements_from_surface_tree, WaylandSurfaceRenderElement};
use smithay::backend::renderer::element::{AsRenderElements, Kind};
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::backend::renderer::{Bind, ExportMem, ImportAll, ImportMem, Offscreen, Renderer};
use smithay::desktop::PopupManager;
use smithay::output::Output;
use smithay::reexports::pixman::Image;
use smithay::utils::{Rectangle, Scale, Transform};

smithay::backend::renderer::element::render_elements! {
    pub NoctaElement<R> where R: ImportAll + ImportMem;
    Surface = WaylandSurfaceRenderElement<R>,
    Memory = MemoryRenderBufferRenderElement<R>,
}

/// Löschfarbe unter dem Hintergrundbild.
pub fn clear_color() -> [f32; 4] {
    decorations::opaque("background")
}

/// Renderer, die eine Teilszene offscreen zeichnen und auslesen können – Grundlage für echtes
/// Glas (Blur dessen, was hinter einem Fenster liegt). Ohne diese Fähigkeit (Standard: `None`)
/// zeigt das Glas nur das Hintergrundbild (KI-COMP-003).
pub trait SceneCapture: Renderer + ImportAll + ImportMem + Sized
where
    <Self as smithay::backend::renderer::RendererSuper>::TextureId: Clone + Send + 'static,
{
    /// Zeichnet `elements` (oberstes zuerst) in einen Puffer der Größe `size` und liefert
    /// ARGB8888-Pixel zurück.
    fn capture_scene(&mut self, _elements: &[NoctaElement<Self>], _size: (i32, i32), _scale: f64) -> Option<Vec<u8>> {
        None
    }
}

impl SceneCapture for PixmanRenderer {
    fn capture_scene(&mut self, elements: &[NoctaElement<Self>], size: (i32, i32), scale: f64) -> Option<Vec<u8>> {
        let mut buf: Image<'static, 'static> = self.create_buffer(Fourcc::Argb8888, size.into()).ok()?;
        let mut dt = OutputDamageTracker::new(size, scale, Transform::Normal);
        {
            let mut fb = self.bind(&mut buf).ok()?;
            dt.render_output(self, &mut fb, 0, elements, clear_color()).ok()?;
        }
        let fb = self.bind(&mut buf).ok()?;
        let mapping = self.copy_framebuffer(&fb, Rectangle::from_size(size.into()), Fourcc::Argb8888).ok()?;
        drop(fb);
        self.map_texture(&mapping).ok().map(|b| b.to_vec())
    }
}

/// GLES: Offscreen-Auslesen ist noch nicht umgesetzt/getestet → Glas zeigt das Hintergrundbild.
impl SceneCapture for smithay::backend::renderer::gles::GlesRenderer {}

/// Alle Elemente eines Ausgangs, oberstes zuerst.
///
/// Aufbau von unten nach oben: Hintergrund → je Fenster (Schatten, Glaskörper, Inhalt,
/// Titelleiste, Ecken, Lichtkante, Popups) → obere Layer. Vor jedem Fenster wird die bis dahin
/// aufgebaute Szene einmal offscreen gezeichnet; daraus entsteht sein Glas.
pub fn output_elements<R>(renderer: &mut R, state: &Nocta, output: &Output) -> Vec<NoctaElement<R>>
where
    R: SceneCapture,
    R::TextureId: Clone + Send + 'static,
{
    let Some(out_geo) = state.space.output_geometry(output) else {
        return Vec::new();
    };
    let scale = output.current_scale().fractional_scale();
    let phys = out_geo.size.to_f64().to_physical(scale).to_i32_round::<i32>();
    {
        let mut wp = state.wallpaper.borrow_mut();
        if wp.as_ref().is_none_or(|(w, _)| (w.width, w.height) != (phys.w, phys.h)) {
            let w = crate::wallpaper::generate(phys.w, phys.h);
            let buf = MemoryRenderBuffer::from_slice(&w.pixels, Fourcc::Argb8888, (w.width, w.height), 1, Transform::Normal, None);
            *wp = Some((w, buf));
        }
    }
    let wp_guard = state.wallpaper.borrow();
    let focused = state.seat.get_keyboard().and_then(|k| k.current_focus());
    use smithay::desktop::layer_map_for_output;
    use smithay::wayland::shell::wlr_layer::Layer;
    let layer_elems = |renderer: &mut R, layers: &[Layer]| -> Vec<NoctaElement<R>> {
        let map = layer_map_for_output(output);
        let mut v = Vec::new();
        for &layer in layers {
            for l in map.layers_on(layer).rev() {
                let Some(geo) = map.layer_geometry(l) else { continue };
                let loc = geo.loc.to_physical_precise_round(scale);
                let es: Vec<WaylandSurfaceRenderElement<R>> = l.render_elements(renderer, loc, Scale::from(scale), 1.0);
                v.extend(es.into_iter().map(NoctaElement::Surface));
            }
        }
        v
    };

    // Szene von unten nach oben aufbauen; `acc` ist immer „oberstes zuerst“.
    let mut acc: Vec<NoctaElement<R>> = layer_elems(renderer, &[Layer::Bottom, Layer::Background]);
    if let Some((_, buf)) = wp_guard.as_ref() {
        match MemoryRenderBufferRenderElement::from_buffer(renderer, (0.0, 0.0), buf, None, None, None, Kind::Unspecified) {
            Ok(e) => acc.push(NoctaElement::Memory(e)),
            Err(e) => tracing::warn!("Hintergrund nicht importierbar: {e:?}"),
        }
    }
    for window in state.space.elements() {
        let Some(loc) = state.space.element_location(window) else {
            continue;
        };
        if !decorations::WindowData::get(window).placed.get() {
            continue; // noch nicht platziert (kein erster Buffer)
        }
        let Some(toplevel) = window.toplevel() else {
            continue;
        };
        let surface = toplevel.wl_surface();
        let active = focused.as_ref() == Some(surface);
        let geo = window.geometry();

        if let Some(sh) = decorations::shadow_element(renderer, window, loc, out_geo.loc, scale, active) {
            acc.insert(0, NoctaElement::Memory(sh));
        }
        // Was liegt hinter diesem Fenster? (echte Szene oder – ohne Offscreen – nur Hintergrund)
        let captured = renderer.capture_scene(&acc, (phys.w, phys.h), scale);
        let (above, below) = {
            let pixels: &[u8] = match (&captured, wp_guard.as_ref()) {
                (Some(p), _) => p,
                (None, Some((w, _))) => &w.pixels,
                (None, None) => &[],
            };
            if pixels.len() == (phys.w * phys.h * 4) as usize {
                let scene = Scene { width: phys.w, height: phys.h, pixels };
                decorations::glass_elements(renderer, window, loc, out_geo.loc, scale, active, &scene)
            } else {
                (Vec::new(), Vec::new())
            }
        };

        let mut group: Vec<NoctaElement<R>> = Vec::new();
        // Popups liegen über ihrem Fenster.
        for (popup, popup_offset) in PopupManager::popups_for_surface(surface) {
            let offset = (loc + popup_offset - popup.geometry().loc - out_geo.loc).to_physical_precise_round(scale);
            group.extend(
                render_elements_from_surface_tree(renderer, popup.wl_surface(), offset, Scale::from(scale), 1.0, Kind::Unspecified)
                    .into_iter()
                    .map(NoctaElement::Surface),
            );
        }
        group.extend(above.into_iter().map(NoctaElement::Memory));
        let render_loc = (loc - geo.loc - out_geo.loc).to_physical_precise_round(scale);
        let elems: Vec<WaylandSurfaceRenderElement<R>> = window.render_elements(renderer, render_loc, Scale::from(scale), 1.0);
        group.extend(elems.into_iter().map(NoctaElement::Surface));
        group.extend(below.into_iter().map(NoctaElement::Memory));
        acc.splice(0..0, group);
    }
    let mut out = layer_elems(renderer, &[Layer::Overlay, Layer::Top]);
    out.extend(acc);
    out
}

/// Frame-Callbacks an alle sichtbaren Fenster senden.
pub fn send_frames(state: &Nocta, output: &Output) {
    let time = state.start_time.elapsed();
    for window in state.space.elements() {
        window.send_frame(output, time, Some(std::time::Duration::ZERO), |_, _| Some(output.clone()));
    }
    for layer in smithay::desktop::layer_map_for_output(output).layers() {
        layer.send_frame(output, time, Some(std::time::Duration::ZERO), |_, _| Some(output.clone()));
    }
}
