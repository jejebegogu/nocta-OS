//! Zusammenstellen der Render-Elemente eines Ausgangs (unabhängig vom Renderer).

use crate::anim::Xform;
use crate::decorations;
use crate::glass::Scene;
use crate::state::Nocta;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::element::surface::{render_elements_from_surface_tree, WaylandSurfaceRenderElement};
use smithay::backend::renderer::element::utils::{Relocate, RelocateRenderElement, RescaleRenderElement};
use smithay::backend::renderer::element::{AsRenderElements, Kind};
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::backend::renderer::TextureMapping;
use smithay::backend::renderer::{Bind, ExportMem, ImportAll, ImportMem, Offscreen, Renderer};
use smithay::desktop::PopupManager;
use smithay::output::Output;
use smithay::reexports::pixman::Image;
use smithay::utils::{Rectangle, Scale, Transform};

smithay::backend::renderer::element::render_elements! {
    pub WinElement<R> where R: ImportAll + ImportMem;
    Surface = WaylandSurfaceRenderElement<R>,
    Memory = MemoryRenderBufferRenderElement<R>,
}

smithay::backend::renderer::element::render_elements! {
    pub NoctaElement<R> where R: ImportAll + ImportMem;
    Surface = WaylandSurfaceRenderElement<R>,
    Memory = MemoryRenderBufferRenderElement<R>,
    Solid = smithay::backend::renderer::element::solid::SolidColorRenderElement,
    /// Animiertes Fenster/Panel: skaliert um einen Ursprung, dann verschoben (anim.rs)
    Anim = RelocateRenderElement<RescaleRenderElement<WinElement<R>>>,
}

/// Elemente eines Fensters/Panels mit einer Animations-Transformation versehen.
fn apply_xform<R>(group: Vec<NoctaElement<R>>, x: &Xform, scale: f64) -> Vec<NoctaElement<R>>
where
    R: ImportAll + ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    if x.is_identity() {
        return group;
    }
    let origin = x.origin.to_physical_precise_round(scale);
    let offset = x.offset.to_physical_precise_round(scale);
    group
        .into_iter()
        .map(|e| {
            let inner = match e {
                NoctaElement::Surface(s) => WinElement::Surface(s),
                NoctaElement::Memory(m) => WinElement::Memory(m),
                other => return other,
            };
            let r = RescaleRenderElement::from_element(inner, origin, Scale { x: x.scale.0, y: x.scale.1 });
            NoctaElement::Anim(RelocateRenderElement::from_element(r, offset, Relocate::Relative))
        })
        .collect()
}

/// Gesperrt: nur die Lock-Surface dieses Ausgangs über Schwarz – sonst nichts (lock.rs).
fn locked_elements<R>(
    renderer: &mut R,
    state: &Nocta,
    output: &Output,
    phys: smithay::utils::Size<i32, smithay::utils::Physical>,
) -> Vec<NoctaElement<R>>
where
    R: ImportAll + ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    use smithay::backend::renderer::element::solid::SolidColorRenderElement;
    use smithay::backend::renderer::element::Id;
    use smithay::backend::renderer::utils::CommitCounter;
    let scale = output.current_scale().fractional_scale();
    let mut v: Vec<NoctaElement<R>> = Vec::new();
    if let Some(s) = state.lock.surface_for(output) {
        v.extend(
            render_elements_from_surface_tree(renderer, s.wl_surface(), (0, 0), Scale::from(scale), 1.0, Kind::Unspecified)
                .into_iter()
                .map(NoctaElement::Surface),
        );
    }
    thread_local! {
        static BLACK_ID: Id = Id::new();
    }
    let id = BLACK_ID.with(|i| i.clone());
    v.push(NoctaElement::Solid(SolidColorRenderElement::new(
        id,
        Rectangle::from_size(phys),
        CommitCounter::default(),
        [0.0, 0.0, 0.0, 1.0],
        Kind::Unspecified,
    )));
    v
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

/// GLES: Szene in eine Offscreen-Textur zeichnen und per glReadPixels auslesen.
/// GL liefert Zeilen von unten nach oben und RGBA; beides wird hier nach ARGB8888 (B, G, R, A,
/// oberste Zeile zuerst) umgesetzt. Getestet mit Mesa-Software-Rendering (Test unten).
impl SceneCapture for GlesRenderer {
    fn capture_scene(&mut self, elements: &[NoctaElement<Self>], size: (i32, i32), scale: f64) -> Option<Vec<u8>> {
        let mut tex: GlesTexture = self.create_buffer(Fourcc::Abgr8888, size.into()).ok()?;
        let mut dt = OutputDamageTracker::new(size, scale, Transform::Normal);
        {
            let mut fb = self.bind(&mut tex).ok()?;
            dt.render_output(self, &mut fb, 0, elements, clear_color()).ok()?;
        }
        let fb = self.bind(&mut tex).ok()?;
        let mapping = self.copy_framebuffer(&fb, Rectangle::from_size(size.into()), Fourcc::Abgr8888).ok()?;
        drop(fb);
        let flipped = mapping.flipped();
        let rgba = self.map_texture(&mapping).ok()?;
        let (w, h) = (size.0 as usize, size.1 as usize);
        let mut out = vec![0u8; w * h * 4];
        for y in 0..h {
            // Empirisch (Test unten, Mesa): ohne `flipped` liegen die Zeilen von unten nach oben vor.
            let src_row = if flipped { y } else { h - 1 - y };
            let src = &rgba[src_row * w * 4..(src_row + 1) * w * 4];
            let dst = &mut out[y * w * 4..(y + 1) * w * 4];
            for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                d.copy_from_slice(&[s[2], s[1], s[0], 255]);
            }
        }
        Some(out)
    }
}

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
    if state.is_locked() {
        return locked_elements(renderer, state, output, phys);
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
    let now = std::time::Instant::now();
    // Sichtbare Fenster (von unten nach oben), danach „Geister“ beim Minimieren (schon aus dem Space)
    let mut windows: Vec<(smithay::desktop::Window, smithay::utils::Point<i32, smithay::utils::Logical>, Xform)> = Vec::new();
    for window in state.space.elements() {
        let Some(loc) = state.space.element_location(window) else { continue };
        if !decorations::WindowData::get(window).placed.get() {
            continue; // noch nicht platziert (kein erster Buffer)
        }
        let x = decorations::WindowData::get(window)
            .anim
            .get()
            .map(|a| a.xform(decorations::visual_rect(window, loc), now))
            .unwrap_or(Xform::identity());
        windows.push((window.clone(), loc, x));
    }
    for (window, loc, a) in &state.leaving {
        windows.push((window.clone(), *loc, a.xform(decorations::visual_rect(window, *loc), now)));
    }
    for (window, loc, xf) in &windows {
        let (window, loc) = (window, *loc);
        let Some(toplevel) = window.toplevel() else {
            continue;
        };
        let surface = toplevel.wl_surface();
        let active = focused.as_ref() == Some(surface);
        let geo = window.geometry();
        let alpha = xf.alpha;
        decorations::ELEMENT_ALPHA.with(|a| a.set(alpha));

        let mut shadow = decorations::shadow_element(renderer, window, loc, out_geo.loc, scale, active);
        if xf.is_identity() {
            if let Some(sh) = shadow.take() {
                acc.insert(0, NoctaElement::Memory(sh));
            }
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
                render_elements_from_surface_tree(renderer, popup.wl_surface(), offset, Scale::from(scale), alpha, Kind::Unspecified)
                    .into_iter()
                    .map(NoctaElement::Surface),
            );
        }
        group.extend(above.into_iter().map(NoctaElement::Memory));
        let render_loc = (loc - geo.loc - out_geo.loc).to_physical_precise_round(scale);
        let elems: Vec<WaylandSurfaceRenderElement<R>> = window.render_elements(renderer, render_loc, Scale::from(scale), alpha);
        group.extend(elems.into_iter().map(NoctaElement::Surface));
        group.extend(below.into_iter().map(NoctaElement::Memory));
        if let Some(sh) = shadow {
            group.push(NoctaElement::Memory(sh)); // nur bei Animation: Schatten wandert mit
        }
        decorations::ELEMENT_ALPHA.with(|a| a.set(1.0));
        let rel = Xform { origin: xf.origin - out_geo.loc.to_f64(), ..*xf };
        acc.splice(0..0, apply_xform(group, &rel, scale));
    }
    // Shell-Flächen (Top, dann Overlay) von unten nach oben; `nocta-*` bekommen echtes Glas.
    let map = layer_map_for_output(output);
    for layer in [Layer::Top, Layer::Overlay] {
        let ls: Vec<_> = map.layers_on(layer).cloned().collect();
        for l in ls.iter().rev() {
            let Some(geo) = map.layer_geometry(l) else { continue };
            let loc = geo.loc.to_physical_precise_round(scale);
            let slot = l.user_data().get_or_insert(|| {
                let s = crate::anim::AnimSlot::default();
                if decorations::wants_glass(l.namespace()) {
                    s.start(crate::anim::Kind::Open);
                }
                s
            });
            let lx = slot
                .get()
                .filter(|a| !a.done(now))
                .map(|a| {
                    let r = smithay::utils::Rectangle::new(geo.loc.to_f64(), geo.size.to_f64());
                    let mut x = a.xform(r, now);
                    x.offset.y *= 0.5; // Panels rücken nur wenig
                    x
                })
                .unwrap_or(Xform::identity());
            decorations::ELEMENT_ALPHA.with(|a| a.set(lx.alpha));
            let mut group: Vec<NoctaElement<R>> = l
                .render_elements::<WaylandSurfaceRenderElement<R>>(renderer, loc, Scale::from(scale), lx.alpha)
                .into_iter()
                .map(NoctaElement::Surface)
                .collect();
            if decorations::wants_glass(l.namespace()) {
                let captured = renderer.capture_scene(&acc, (phys.w, phys.h), scale);
                let pixels: &[u8] = match (&captured, wp_guard.as_ref()) {
                    (Some(p), _) => p,
                    (None, Some((w, _))) => &w.pixels,
                    (None, None) => &[],
                };
                if pixels.len() == (phys.w * phys.h * 4) as usize {
                    let scene = Scene { width: phys.w, height: phys.h, pixels };
                    group.extend(
                        decorations::layer_glass_elements(renderer, l, geo.loc, geo.size, scale, &scene)
                            .into_iter()
                            .map(NoctaElement::Memory),
                    );
                }
            }
            decorations::ELEMENT_ALPHA.with(|a| a.set(1.0));
            acc.splice(0..0, apply_xform(group, &lx, scale));
        }
    }
    acc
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

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::backend::egl::{EGLContext, EGLDevice, EGLDisplay};

    /// Prüft Farbreihenfolge und Zeilenrichtung des GLES-Auslesens mit einem Software-EGL-Gerät
    /// (Mesa llvmpipe). Ohne EGL-Gerät wird der Test übersprungen.
    #[test]
    fn gles_capture_keeps_orientation_and_colors() {
        let Some(dev) = EGLDevice::enumerate().ok().and_then(|mut it| it.find(|d| d.is_software())) else {
            eprintln!("ÜBERSPRUNGEN: kein Software-EGL-Gerät");
            return;
        };
        // SAFETY: Display, Kontext und Renderer leben nur in diesem Test und Thread.
        let Ok(display) = (unsafe { EGLDisplay::new(dev) }) else {
            eprintln!("ÜBERSPRUNGEN: EGL-Display nicht erzeugbar");
            return;
        };
        let ctx = EGLContext::new(&display).expect("EGL-Kontext");
        let mut r = unsafe { GlesRenderer::new(ctx) }.expect("GLES");
        // 8×8: obere Hälfte rot, untere blau (ARGB8888 = B, G, R, A)
        let px: Vec<u8> = (0..64).flat_map(|i| if i < 32 { [0u8, 0, 255, 255] } else { [255u8, 0, 0, 255] }).collect();
        let buf = MemoryRenderBuffer::from_slice(&px, Fourcc::Argb8888, (8, 8), 1, Transform::Normal, None);
        let e = MemoryRenderBufferRenderElement::from_buffer(&mut r, (0.0, 0.0), &buf, None, None, None, Kind::Unspecified).unwrap();
        let out = r.capture_scene(&[NoctaElement::Memory(e)], (8, 8), 1.0).expect("Auslesen");
        assert_eq!(&out[0..4], &[0, 0, 255, 255], "oben links muss rot sein");
        assert_eq!(&out[63 * 4..64 * 4], &[255, 0, 0, 255], "unten rechts muss blau sein");
    }
}
