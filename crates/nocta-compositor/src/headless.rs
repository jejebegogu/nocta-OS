//! Headless-Backend: Software-Rendering (Pixman) in einen Speicherpuffer.
//! Dient automatisierten Tests, CI und Screenshots ohne GPU/Bildschirm.

use crate::render::{self, NoctaElement};
use crate::state::{Backend, Nocta};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::backend::renderer::{Bind, ExportMem, Offscreen};
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::pixman::Image;
use smithay::utils::{Rectangle, Transform};
use std::time::Duration;

pub struct HeadlessBackend {
    renderer: PixmanRenderer,
    buffer: Image<'static, 'static>,
    damage: OutputDamageTracker,
    output: Output,
    age: usize,
    size: (i32, i32),
    pub frames: u64,
}

pub fn init(
    event_loop: &mut EventLoop<Nocta>,
    state: &mut Nocta,
    size: (i32, i32),
) -> Result<(), Box<dyn std::error::Error>> {
    let mut renderer = PixmanRenderer::new()?;
    let buffer: Image<'static, 'static> = renderer.create_buffer(Fourcc::Argb8888, size.into())?;
    let output = Output::new(
        "HEADLESS-1".into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Nocta".into(),
            model: "Headless".into(),
        },
    );
    let mode = Mode {
        size: size.into(),
        refresh: 60_000,
    };
    output.create_global::<Nocta>(&state.display_handle);
    output.change_current_state(
        Some(mode),
        Some(Transform::Normal),
        None,
        Some((0, 0).into()),
    );
    output.set_preferred(mode);
    state.space.map_output(&output, (0, 0));
    let damage = OutputDamageTracker::from_output(&output);
    state.backend = Backend::Headless(Box::new(HeadlessBackend {
        renderer,
        buffer,
        damage,
        output,
        age: 0,
        size,
        frames: 0,
    }));

    event_loop.handle().insert_source(
        Timer::from_duration(Duration::from_millis(16)),
        |_, _, state| {
            if state.needs_redraw {
                if let Err(e) = render_headless(state) {
                    tracing::error!("Rendern fehlgeschlagen: {e}");
                }
            }
            state.space.refresh();
            state.popups.cleanup();
            let _ = state.display_handle.flush_clients();
            TimeoutAction::ToDuration(Duration::from_millis(16))
        },
    )?;
    Ok(())
}

pub fn render_headless(state: &mut Nocta) -> Result<(), Box<dyn std::error::Error>> {
    let Backend::Headless(mut hb) = std::mem::replace(&mut state.backend, Backend::None) else {
        return Ok(());
    };
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let elements: Vec<NoctaElement<PixmanRenderer>> =
            render::output_elements(&mut hb.renderer, state, &hb.output);
        let mut fb = hb.renderer.bind(&mut hb.buffer)?;
        hb.damage.render_output(
            &mut hb.renderer,
            &mut fb,
            hb.age,
            &elements,
            render::clear_color(),
        )?;
        Ok(())
    })();
    hb.age = 1;
    hb.frames += 1;
    let output = hb.output.clone();
    state.backend = Backend::Headless(hb);
    result?;
    state.needs_redraw = false;
    render::send_frames(state, &output);
    Ok(())
}

/// Aktuellen Bildinhalt als RGBA8 auslesen (Breite, Höhe, Pixel).
pub fn capture(state: &mut Nocta) -> Result<(u32, u32, Vec<u8>), String> {
    render_headless(state).map_err(|e| e.to_string())?;
    let Backend::Headless(hb) = &mut state.backend else {
        return Err("Screenshot ist derzeit nur im headless-Backend verfügbar".into());
    };
    let (w, h) = hb.size;
    let fb = hb
        .renderer
        .bind(&mut hb.buffer)
        .map_err(|e| e.to_string())?;
    let mapping = hb
        .renderer
        .copy_framebuffer(&fb, Rectangle::from_size((w, h).into()), Fourcc::Argb8888)
        .map_err(|e| e.to_string())?;
    drop(fb);
    let bytes = hb
        .renderer
        .map_texture(&mapping)
        .map_err(|e| e.to_string())?;
    // ARGB8888 liegt im Speicher (Little Endian) als B, G, R, A.
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for px in bytes.chunks_exact(4).take((w * h) as usize) {
        rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }
    Ok((w as u32, h as u32, rgba))
}
