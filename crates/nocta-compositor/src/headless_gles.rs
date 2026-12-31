//! Headless-Backend mit GLES (Mesa llvmpipe über ein Software-EGL-Gerät): derselbe
//! Renderpfad wie unter DRM, aber ohne Bildschirm. Dient dazu, GLES-spezifische Fehler
//! (Glas, Standbilder, Animationen) im Container nachzustellen.

use crate::render::{self, NoctaElement, SceneCapture};
use crate::state::{Backend, Nocta};
use smithay::backend::allocator::Fourcc;
use smithay::backend::egl::{EGLContext, EGLDevice, EGLDisplay};
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::backend::renderer::{Bind, Offscreen};
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::EventLoop;
use smithay::utils::Transform;
use std::time::Duration;

pub struct HeadlessGlesBackend {
    pub renderer: GlesRenderer,
    target: GlesTexture,
    damage: OutputDamageTracker,
    output: Output,
    size: (i32, i32),
}

pub fn init(event_loop: &mut EventLoop<Nocta>, state: &mut Nocta, size: (i32, i32)) -> Result<(), Box<dyn std::error::Error>> {
    let dev = EGLDevice::enumerate()?.find(|d| d.is_software()).ok_or("kein Software-EGL-Gerät (Mesa llvmpipe)")?;
    // SAFETY: Display, Kontext und Renderer leben im Hauptthread des Compositors.
    let display = unsafe { EGLDisplay::new(dev)? };
    let ctx = EGLContext::new(&display)?;
    // SAFETY: wie oben, der Kontext gehört nur diesem Renderer.
    let mut renderer = unsafe { GlesRenderer::new(ctx)? };
    let target: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, size.into())?;
    let output = Output::new(
        "HEADLESS-GLES-1".into(),
        PhysicalProperties { size: (0, 0).into(), subpixel: Subpixel::Unknown, make: "Nocta".into(), model: "Headless GLES".into() },
    );
    let mode = Mode { size: size.into(), refresh: 60_000 };
    output.create_global::<Nocta>(&state.display_handle);
    output.change_current_state(Some(mode), Some(Transform::Normal), crate::display::initial(&output.name()), Some((0, 0).into()));
    output.set_preferred(mode);
    state.space.map_output(&output, (0, 0));
    let damage = OutputDamageTracker::from_output(&output);
    state.backend = Backend::HeadlessGles(Box::new(HeadlessGlesBackend { renderer, target, damage, output, size }));

    event_loop.handle().insert_source(Timer::from_duration(Duration::from_millis(16)), |_, _, state| {
        if state.needs_redraw | crate::gpu_glass::due() {
            render_frame(state);
        }
        state.space.refresh();
        state.popups.cleanup();
        let _ = state.display_handle.flush_clients();
        TimeoutAction::ToDuration(Duration::from_millis(16))
    })?;
    Ok(())
}

fn render_frame(state: &mut Nocta) {
    let Backend::HeadlessGles(mut b) = std::mem::replace(&mut state.backend, Backend::None) else {
        return;
    };
    let scene: Vec<NoctaElement<GlesRenderer>> = render::output_elements(&mut b.renderer, state, &b.output);
    let shot = crate::pointer_fx::backdrop_for(&mut b.renderer, state, &b.output, &scene);
    let bd = shot.as_ref().map(|(px, w, h)| crate::pointer_fx::Backdrop { pixels: px, width: *w, height: *h });
    let mut elements = crate::pointer_fx::elements(&mut b.renderer, state, &b.output, crate::pointer_fx::headless_cursor(), bd.as_ref());
    elements.extend(scene);
    let HeadlessGlesBackend { renderer, target, damage, .. } = &mut *b;
    match renderer.bind(target) {
        Ok(mut fb) => {
            if let Err(e) = damage.render_output(renderer, &mut fb, 0, &elements, render::clear_color()) {
                tracing::warn!("render_output: {e}");
            }
        }
        Err(e) => tracing::warn!("bind: {e}"),
    }
    let output = b.output.clone();
    state.backend = Backend::HeadlessGles(b);
    state.needs_redraw = false;
    state.tick_animations();
    state.lock_frame_rendered(&output);
    render::send_frames(state, &output);
}

/// Bildinhalt als RGBA8 über dieselbe Offscreen-Auslesung wie unter DRM
pub fn capture(state: &mut Nocta) -> Result<(u32, u32, Vec<u8>), String> {
    let Backend::HeadlessGles(mut b) = std::mem::replace(&mut state.backend, Backend::None) else {
        return Err("kein GLES-Headless-Backend".into());
    };
    let (w, h) = b.size;
    let scene: Vec<NoctaElement<GlesRenderer>> = render::output_elements(&mut b.renderer, state, &b.output);
    let shot = crate::pointer_fx::backdrop_for(&mut b.renderer, state, &b.output, &scene);
    let bd = shot.as_ref().map(|(px, w, h)| crate::pointer_fx::Backdrop { pixels: px, width: *w, height: *h });
    let mut elements = crate::pointer_fx::elements(&mut b.renderer, state, &b.output, crate::pointer_fx::headless_cursor(), bd.as_ref());
    elements.extend(scene);
    let scale = b.output.current_scale().fractional_scale();
    let argb = b.renderer.capture_scene(&elements, (w, h), scale);
    state.backend = Backend::HeadlessGles(b);
    let argb = argb.ok_or("Auslesen fehlgeschlagen")?;
    Ok((w as u32, h as u32, argb.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect()))
}
