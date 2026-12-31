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
    /// wl_output-Global (beim Abstecken entfernen); None = duplizierter Bildschirm
    global: Option<smithay::reexports::wayland_server::backend::GlobalId>,
    /// Angebotene Modi: Startgröße bei 60 und 120 Hz und gängige kleinere Größen. Ein Wechsel
    /// legt den Speicherpuffer wirklich in der neuen Größe an (Tests der Bildschirmeinstellungen).
    modes: Vec<Mode>,
}

/// Angeschlossener Bildschirm, auch wenn er gerade ausgeschaltet ist
struct Plug {
    name: String,
    size: (i32, i32),
    /// Nimmt Bilder an, zeigt aber nie eins (Test des Rückwegs in projection.rs)
    dead: bool,
}

pub struct HeadlessBackend {
    pub renderer: PixmanRenderer,
    screens: Vec<Screen>,
    plugs: Vec<Plug>,
    pub frames: u64,
}

/// Mehrere Ausgänge (z. B. `--size 1600x1000,1280x800`) liegen nebeneinander, von links nach rechts.
pub fn init(event_loop: &mut EventLoop<Nocta>, state: &mut Nocta, sizes: &[(i32, i32)]) -> Result<(), Box<dyn std::error::Error>> {
    let mut renderer = PixmanRenderer::new()?;
    let mut screens = Vec::new();
    let mut plugs = Vec::new();
    let mut x = 0;
    // Tests: andere Anschlussnamen, z. B. `eDP-1` für ein Laptop-Display
    let names = std::env::var("NOCTA_HEADLESS_NAMES").unwrap_or_default();
    let names: Vec<&str> = names.split(',').filter(|n| !n.is_empty()).collect();
    for (i, &size) in sizes.iter().enumerate() {
        let name = names.get(i).map_or_else(|| format!("HEADLESS-{}", i + 1), |n| n.to_string());
        let sc = new_screen(&mut renderer, state, name, size, x)?;
        x += (size.0 as f64 / sc.output.current_scale().fractional_scale()).round() as i32;
        plugs.push(Plug { name: sc.output.name(), size, dead: false });
        screens.push(sc);
    }
    state.backend = Backend::Headless(Box::new(HeadlessBackend { renderer, screens, plugs, frames: 0 }));

    event_loop.handle().insert_source(Timer::from_duration(Duration::from_millis(16)), |_, _, state| {
        if state.needs_redraw | crate::gpu_glass::due() {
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
    let source = state.primary_output();
    for sc in hb.screens.iter_mut() {
        let r = (|| -> Result<(), Box<dyn std::error::Error>> {
            if sc.global.is_none() {
                // Dupliziert: Bild des Hauptbildschirms
                let Some(source) = &source else { return Ok(()) };
                let scene = crate::mirror::source_elements(&mut hb.renderer, state, source, crate::pointer_fx::headless_cursor());
                let (from, to) = (crate::mirror::upright(source).unwrap_or(sc.size), crate::mirror::upright(&sc.output).unwrap_or(sc.size));
                let scale = source.current_scale().fractional_scale();
                let element = crate::mirror::captured_element(&mut hb.renderer, &scene, from, scale, to);
                let mut fb = hb.renderer.bind(&mut sc.buffer)?;
                sc.damage.render_output(&mut hb.renderer, &mut fb, 0, element.as_slice(), [0.0, 0.0, 0.0, 1.0])?;
                return Ok(());
            }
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
    let outputs: Vec<Output> = hb.screens.iter().filter(|s| s.global.is_some()).map(|s| s.output.clone()).collect();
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

/// Tests: echte Größe, z. B. `NOCTA_HEADLESS_MM=HEADLESS-1:797x334,HEADLESS-2:598x336`
fn millimetres(name: &str) -> (i32, i32) {
    let all = std::env::var("NOCTA_HEADLESS_MM").unwrap_or_default();
    let own = all.split(',').find_map(|e| e.strip_prefix(name)?.strip_prefix(':')?.split_once('x'));
    own.and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))).unwrap_or((0, 0))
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
        name.clone(),
        PhysicalProperties { size: millimetres(&name).into(), subpixel: Subpixel::Unknown, make: "Nocta".into(), model: "Headless".into() },
    );
    let mode = Mode { size: size.into(), refresh: 60_000 };
    let global = crate::hotplug::show_global(&state.display_handle, &output);
    output.change_current_state(Some(mode), Some(Transform::Normal), crate::display::initial(&output.name()), Some((x, 0).into()));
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
    Ok(Screen { buffer, damage, output, age: 0, size, global: Some(global), modes })
}

/// Bildschirm anstecken (Test von hotplug.rs): neuer Ausgang `name` rechts von allen
pub fn plug(state: &mut Nocta, name: &str, size: (i32, i32), dead: bool) -> Result<(), String> {
    let Backend::Headless(hb) = &mut state.backend else {
        return Err("nur im headless-Backend".into());
    };
    if hb.plugs.iter().any(|p| p.name == name) {
        return Err("Bildschirm gibt es schon".into());
    }
    hb.plugs.push(Plug { name: name.into(), size, dead });
    sync(state);
    Ok(())
}

/// Bildschirm abstecken (Test von hotplug.rs)
pub fn unplug(state: &mut Nocta, name: &str) -> Result<(), String> {
    let Backend::Headless(hb) = &mut state.backend else {
        return Err("nur im headless-Backend".into());
    };
    if hb.plugs.len() <= 1 {
        return Err("letzter Bildschirm bleibt".into());
    }
    let i = hb.plugs.iter().position(|p| p.name == name).ok_or("Bildschirm unbekannt")?;
    hb.plugs.remove(i);
    sync(state);
    Ok(())
}

pub fn connected(b: &HeadlessBackend) -> Vec<String> {
    b.plugs.iter().map(|p| p.name.clone()).collect()
}

impl HeadlessBackend {
    pub fn mirrors(&self) -> usize {
        self.screens.iter().filter(|s| s.global.is_none()).count()
    }
    pub fn presented(&self, output: &Output) -> bool {
        self.plugs.iter().any(|p| p.name == output.name() && !p.dead)
    }
}

/// Bildschirme so ein- und ausschalten, wie es Anschlüsse und Modus (projection.rs) verlangen.
/// Gleiche Reihenfolge wie `drm::rescan_connectors`: erst einschalten, dann abmelden.
pub fn sync(state: &mut Nocta) {
    use crate::projection::Role;
    let Backend::Headless(hb) = &state.backend else { return };
    let names = connected(hb);
    crate::projection::before_sync(state, &names);
    let Backend::Headless(mut hb) = std::mem::replace(&mut state.backend, Backend::None) else { return };
    let mut added = Vec::new();
    for i in 0..hb.plugs.len() {
        let (name, size) = (hb.plugs[i].name.clone(), hb.plugs[i].size);
        let role = state.projection.role(&name, &names);
        let x = state.right_edge();
        match hb.screens.iter_mut().find(|s| s.output.name() == name) {
            Some(s) if role == Role::On && s.global.is_none() => {
                s.global = Some(state.unmirror_output(&s.output));
                added.push(s.output.clone());
            }
            Some(_) => {}
            None if role == Role::Off => {}
            None => match new_screen(&mut hb.renderer, state, name, size, x) {
                Ok(s) => {
                    added.push(s.output.clone());
                    hb.screens.push(s);
                }
                Err(e) => tracing::warn!("Bildschirm nicht eingerichtet: {e}"),
            },
        }
    }
    let mut removed = Vec::new();
    let mut screens = Vec::new();
    for mut s in hb.screens.drain(..) {
        let name = s.output.name();
        let role = if names.contains(&name) { state.projection.role(&name, &names) } else { Role::Off };
        if role != Role::On {
            if let Some(g) = s.global.take() {
                let own = crate::hotplug::unbound_copy(&s.output);
                s.damage = OutputDamageTracker::from_output(&own);
                s.age = 0;
                removed.push((std::mem::replace(&mut s.output, own), g));
            }
        }
        if role != Role::Off {
            screens.push(s);
        }
    }
    // Im Bildschirmfoto nebeneinander wie angesteckt, nicht wie zuletzt eingeschaltet
    screens.sort_by_key(|s| names.iter().position(|n| *n == s.output.name()));
    hb.screens = screens;
    state.backend = Backend::Headless(hb);
    for (o, g) in removed {
        state.output_removed(&o);
        state.retire_global(&o, g);
    }
    for o in added {
        if state.projection.role(&o.name(), &names) == Role::On {
            state.output_added(&o);
        }
    }
    crate::projection::after_sync(state, &names);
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
