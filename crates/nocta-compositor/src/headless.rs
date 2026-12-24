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

/// Ein Ausgang mit eigenem Speicherpuffer
struct Screen {
    buffer: Image<'static, 'static>,
    damage: OutputDamageTracker,
    output: Output,
    age: usize,
    size: (i32, i32),
    /// wl_output-Global (beim Abstecken entfernen)
    global: smithay::reexports::wayland_server::backend::GlobalId,
    /// Angebotene Modi: Startgröße bei 60 und 120 Hz und gängige kleinere Größen. Ein Wechsel
    /// legt den Speicherpuffer wirklich in der neuen Größe an (Tests der Bildschirmeinstellungen).
    modes: Vec<Mode>,
}

pub struct HeadlessBackend {
    pub renderer: PixmanRenderer,
    screens: Vec<Screen>,
    pub frames: u64,
}

/// Mehrere Ausgänge (z. B. `--size 1600x1000,1280x800`) liegen nebeneinander, von links nach rechts.
pub fn init(event_loop: &mut EventLoop<Nocta>, state: &mut Nocta, sizes: &[(i32, i32)]) -> Result<(), Box<dyn std::error::Error>> {
    let mut renderer = PixmanRenderer::new()?;
    let mut screens = Vec::new();
    let mut x = 0;
    for (i, &size) in sizes.iter().enumerate() {
        let sc = new_screen(&mut renderer, state, format!("HEADLESS-{}", i + 1), size, x)?;
        x += (size.0 as f64 / sc.output.current_scale().fractional_scale()).round() as i32;
        screens.push(sc);
    }
    state.backend = Backend::Headless(Box::new(HeadlessBackend { renderer, screens, frames: 0 }));

    event_loop.handle().insert_source(Timer::from_duration(Duration::from_millis(16)), |_, _, state| {
        if state.needs_redraw {
            if let Err(e) = render_headless(state) {
                tracing::error!("Rendern fehlgeschlagen: {e}");
            }
        }
        state.space.refresh();
        state.popups.cleanup();
        let _ = state.display_handle.flush_clients();
        TimeoutAction::ToDuration(Duration::from_millis(16))
    })?;
    Ok(())
}

pub fn render_headless(state: &mut Nocta) -> Result<(), Box<dyn std::error::Error>> {
    let Backend::Headless(mut hb) = std::mem::replace(&mut state.backend, Backend::None) else {
        return Ok(());
    };
    let mut result = Ok(());
    for sc in hb.screens.iter_mut() {
        let r = (|| -> Result<(), Box<dyn std::error::Error>> {
            let scene: Vec<NoctaElement<PixmanRenderer>> = render::output_elements(&mut hb.renderer, state, &sc.output);
            let shot = crate::pointer_fx::backdrop_for(&mut hb.renderer, state, &sc.output, &scene);
            let bd = shot.as_ref().map(|(px, w, h)| crate::pointer_fx::Backdrop { pixels: px, width: *w, height: *h });
            let mut elements =
                crate::pointer_fx::elements(&mut hb.renderer, state, &sc.output, crate::pointer_fx::headless_cursor(), bd.as_ref());
            elements.extend(scene);
            let mut fb = hb.renderer.bind(&mut sc.buffer)?;
            sc.damage.render_output(&mut hb.renderer, &mut fb, sc.age, &elements, render::clear_color())?;
            Ok(())
        })();
        sc.age = 1;
        if r.is_err() {
            result = r;
        }
    }
    hb.frames += 1;
    let outputs: Vec<Output> = hb.screens.iter().map(|s| s.output.clone()).collect();
    state.backend = Backend::Headless(hb);
    result?;
    state.needs_redraw = false;
    state.tick_animations();
    for output in &outputs {
        state.lock_frame_rendered(output);
        render::send_frames(state, output);
    }
    Ok(())
}

fn new_screen(
    renderer: &mut PixmanRenderer,
    state: &mut Nocta,
    name: String,
    size: (i32, i32),
    x: i32,
) -> Result<Screen, Box<dyn std::error::Error>> {
    let buffer: Image<'static, 'static> = renderer.create_buffer(Fourcc::Argb8888, size.into())?;
    let output = Output::new(
        name,
        PhysicalProperties { size: (0, 0).into(), subpixel: Subpixel::Unknown, make: "Nocta".into(), model: "Headless".into() },
    );
    let mode = Mode { size: size.into(), refresh: 60_000 };
    let global = output.create_global::<Nocta>(&state.display_handle);
    output.change_current_state(Some(mode), Some(Transform::Normal), crate::display::initial(), Some((x, 0).into()));
    output.set_preferred(mode);
    state.space.map_output(&output, (x, 0));
    let mut modes = vec![mode, Mode { size: size.into(), refresh: 120_000 }];
    for (w, h) in [(1920, 1080), (1600, 900), (1280, 720), (1024, 768)] {
        if w < size.0 && h < size.1 {
            modes.push(Mode { size: (w, h).into(), refresh: 60_000 });
        }
    }
    for m in &modes {
        output.add_mode(*m);
    }
    let damage = OutputDamageTracker::from_output(&output);
    Ok(Screen { buffer, damage, output, age: 0, size, global, modes })
}

/// Bildschirm anstecken (Test von hotplug.rs): neuer Ausgang `name` rechts von allen
pub fn plug(state: &mut Nocta, name: &str, size: (i32, i32)) -> Result<(), String> {
    let Backend::Headless(mut hb) = std::mem::replace(&mut state.backend, Backend::None) else {
        return Err("nur im headless-Backend".into());
    };
    let x = state.right_edge();
    let r = if hb.screens.iter().any(|s| s.output.name() == name) {
        Err("Bildschirm gibt es schon".to_string())
    } else {
        new_screen(&mut hb.renderer, state, name.into(), size, x).map_err(|e| e.to_string())
    };
    let out = r.map(|sc| {
        let o = sc.output.clone();
        hb.screens.push(sc);
        o
    });
    state.backend = Backend::Headless(hb);
    let o = out?;
    state.output_added(&o);
    Ok(())
}

/// Bildschirm abstecken (Test von hotplug.rs)
pub fn unplug(state: &mut Nocta, name: &str) -> Result<(), String> {
    let Backend::Headless(hb) = &mut state.backend else {
        return Err("nur im headless-Backend".into());
    };
    if hb.screens.len() <= 1 {
        return Err("letzter Bildschirm bleibt".into());
    }
    let i = hb.screens.iter().position(|s| s.output.name() == name).ok_or("Bildschirm unbekannt")?;
    let sc = hb.screens.remove(i);
    state.output_removed(&sc.output);
    state.display_handle.remove_global::<Nocta>(sc.global);
    Ok(())
}

pub fn modes(b: &HeadlessBackend, output: &Output) -> Vec<Mode> {
    b.screens.iter().find(|s| &s.output == output).map(|s| s.modes.clone()).unwrap_or_default()
}

/// Modus wechseln: Puffer in neuer Größe anlegen
pub fn set_mode(b: &mut HeadlessBackend, output: &Output, mode: Mode) -> Result<(), String> {
    let sc = b.screens.iter_mut().find(|s| &s.output == output).ok_or("Bildschirm unbekannt")?;
    if !sc.modes.contains(&mode) {
        return Err("Modus wird nicht angeboten".into());
    }
    sc.buffer = b.renderer.create_buffer(Fourcc::Argb8888, (mode.size.w, mode.size.h).into()).map_err(|e| e.to_string())?;
    sc.size = (mode.size.w, mode.size.h);
    sc.age = 0;
    Ok(())
}

/// Ein Bildschirm als B, G, R, A (Gerätepixel), für screencopy.rs.
pub fn capture_output(state: &mut Nocta, output: &Output) -> Result<(u32, u32, Vec<u8>), String> {
    render_headless(state).map_err(|e| e.to_string())?;
    let Backend::Headless(hb) = &mut state.backend else {
        return Err("kein headless-Backend".into());
    };
    let sc = hb.screens.iter_mut().find(|s| &s.output == output).ok_or("Bildschirm unbekannt")?;
    let (w, h) = sc.size;
    let fb = hb.renderer.bind(&mut sc.buffer).map_err(|e| e.to_string())?;
    let mapping = hb.renderer.copy_framebuffer(&fb, Rectangle::from_size((w, h).into()), Fourcc::Argb8888).map_err(|e| e.to_string())?;
    drop(fb);
    let bytes = hb.renderer.map_texture(&mapping).map_err(|e| e.to_string())?;
    Ok((w as u32, h as u32, bytes.to_vec()))
}

/// Aktuellen Bildinhalt als RGBA8 auslesen (Breite, Höhe, Pixel). Mehrere Ausgänge werden in
/// Gerätepixeln nebeneinandergesetzt, oben bündig.
pub fn capture(state: &mut Nocta) -> Result<(u32, u32, Vec<u8>), String> {
    render_headless(state).map_err(|e| e.to_string())?;
    let Backend::Headless(hb) = &mut state.backend else {
        return Err("Screenshot ist derzeit nur im headless-Backend verfügbar".into());
    };
    let total_w: i32 = hb.screens.iter().map(|s| s.size.0).sum();
    let total_h: i32 = hb.screens.iter().map(|s| s.size.1).max().unwrap_or(0);
    let mut rgba = vec![0u8; (total_w * total_h * 4) as usize];
    let mut x0 = 0;
    for sc in hb.screens.iter_mut() {
        let (w, h) = sc.size;
        let fb = hb.renderer.bind(&mut sc.buffer).map_err(|e| e.to_string())?;
        let mapping =
            hb.renderer.copy_framebuffer(&fb, Rectangle::from_size((w, h).into()), Fourcc::Argb8888).map_err(|e| e.to_string())?;
        drop(fb);
        let bytes = hb.renderer.map_texture(&mapping).map_err(|e| e.to_string())?;
        // ARGB8888 liegt im Speicher (Little Endian) als B, G, R, A.
        for y in 0..h {
            for x in 0..w {
                let s = ((y * w + x) * 4) as usize;
                let d = ((y * total_w + x0 + x) * 4) as usize;
                rgba[d..d + 4].copy_from_slice(&[bytes[s + 2], bytes[s + 1], bytes[s], bytes[s + 3]]);
            }
        }
        x0 += w;
    }
    Ok((total_w as u32, total_h as u32, rgba))
}
