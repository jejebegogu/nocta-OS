//! Zusammenstellen der Render-Elemente eines Ausgangs (unabhängig vom Renderer).

use crate::decorations;
use crate::state::Nocta;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::element::surface::{render_elements_from_surface_tree, WaylandSurfaceRenderElement};
use smithay::backend::renderer::element::{AsRenderElements, Kind};
use smithay::backend::renderer::{ImportAll, ImportMem, Renderer};
use smithay::desktop::PopupManager;
use smithay::output::Output;
use smithay::utils::{Scale, Transform};

smithay::backend::renderer::element::render_elements! {
    pub NoctaElement<R> where R: ImportAll + ImportMem;
    Surface = WaylandSurfaceRenderElement<R>,
    Memory = MemoryRenderBufferRenderElement<R>,
}

/// Löschfarbe unter dem Hintergrundbild.
pub fn clear_color() -> [f32; 4] {
    decorations::opaque("background")
}

/// Alle Elemente eines Ausgangs, oberstes zuerst.
pub fn output_elements<R>(renderer: &mut R, state: &Nocta, output: &Output) -> Vec<NoctaElement<R>>
where
    R: Renderer + ImportAll + ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    let Some(out_geo) = state.space.output_geometry(output) else {
        return Vec::new();
    };
    let scale = output.current_scale().fractional_scale();
    // Hintergrundbild für die Ausgangsgröße bereitstellen (einmalig erzeugt, dann gecacht).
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
    let wallpaper = wp_guard.as_ref().map(|(w, _)| w);
    let focused = state.seat.get_keyboard().and_then(|k| k.current_focus());
    let mut out = Vec::new();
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
    out.extend(layer_elems(renderer, &[Layer::Overlay, Layer::Top]));
    // Space::elements() liefert von unten nach oben – wir brauchen oben zuerst.
    let windows: Vec<_> = state.space.elements().cloned().collect();
    for window in windows.iter().rev() {
        let Some(loc) = state.space.element_location(window) else {
            continue;
        };
        if !decorations::WindowData::get(window).placed.get() {
            continue; // noch nicht platziert (kein erster Buffer)
        }
        let geo = window.geometry();
        let render_loc = (loc - geo.loc - out_geo.loc).to_physical_precise_round(scale);
        let Some(toplevel) = window.toplevel() else {
            continue;
        };
        let surface = toplevel.wl_surface();

        // Popups liegen über ihrem Fenster.
        for (popup, popup_offset) in PopupManager::popups_for_surface(surface) {
            let offset = (loc + popup_offset - popup.geometry().loc - out_geo.loc).to_physical_precise_round(scale);
            out.extend(
                render_elements_from_surface_tree(renderer, popup.wl_surface(), offset, Scale::from(scale), 1.0, Kind::Unspecified)
                    .into_iter()
                    .map(NoctaElement::Surface),
            );
        }
        let elems: Vec<WaylandSurfaceRenderElement<R>> = window.render_elements(renderer, render_loc, Scale::from(scale), 1.0);
        out.extend(elems.into_iter().map(NoctaElement::Surface));
        let active = focused.as_ref() == Some(surface);
        let (above, below) = decorations::elements(renderer, window, loc, out_geo.loc, scale, active, wallpaper);
        // Reihenfolge: Popups, Inhalt, Titelleiste, Schatten (oberstes zuerst).
        out.extend(above.into_iter().map(NoctaElement::Memory));
        out.extend(below.into_iter().map(NoctaElement::Memory));
    }
    out.extend(layer_elems(renderer, &[Layer::Bottom, Layer::Background]));
    if let Some((_, buf)) = wp_guard.as_ref() {
        match MemoryRenderBufferRenderElement::from_buffer(renderer, (0.0, 0.0), buf, None, None, None, Kind::Unspecified) {
            Ok(e) => out.push(NoctaElement::Memory(e)),
            Err(e) => tracing::warn!("Hintergrund nicht importierbar: {e:?}"),
        }
    }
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
