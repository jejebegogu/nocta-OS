//! winit-Backend: der Compositor läuft als Fenster in einer bestehenden Sitzung (Entwicklung).

use crate::render::{self, NoctaElement};
use crate::state::{Backend, Nocta};
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::winit::{self, WinitEvent};
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::calloop::EventLoop;
use smithay::utils::{Rectangle, Transform};

pub fn init(
    event_loop: &mut EventLoop<Nocta>,
    state: &mut Nocta,
) -> Result<(), Box<dyn std::error::Error>> {
    let (mut backend, winit) = winit::init::<GlesRenderer>()?;
    let mode = Mode {
        size: backend.window_size(),
        refresh: 60_000,
    };
    let output = Output::new(
        "winit".into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Nocta".into(),
            model: "Winit".into(),
        },
    );
    output.create_global::<Nocta>(&state.display_handle);
    output.change_current_state(
        Some(mode),
        Some(Transform::Flipped180),
        None,
        Some((0, 0).into()),
    );
    output.set_preferred(mode);
    state.space.map_output(&output, (0, 0));
    state.backend = Backend::Winit;
    let mut damage = OutputDamageTracker::from_output(&output);

    event_loop
        .handle()
        .insert_source(winit, move |event, _, state| match event {
            WinitEvent::Resized { size, .. } => {
                output.change_current_state(
                    Some(Mode {
                        size,
                        refresh: 60_000,
                    }),
                    None,
                    None,
                    None,
                );
                state.needs_redraw = true;
            }
            WinitEvent::Input(event) => state.process_input_event(event),
            WinitEvent::Redraw => {
                let size = backend.window_size();
                let result = {
                    match backend.bind() {
                        Ok((renderer, mut fb)) => {
                            let elements: Vec<NoctaElement<GlesRenderer>> =
                                render::output_elements(renderer, state, &output);
                            damage
                                .render_output(
                                    renderer,
                                    &mut fb,
                                    0,
                                    &elements,
                                    render::clear_color(),
                                )
                                .map(|_| ())
                                .map_err(|e| format!("{e:?}"))
                        }
                        Err(e) => Err(e.to_string()),
                    }
                };
                match result {
                    Ok(()) => {
                        if let Err(e) = backend.submit(Some(&[Rectangle::from_size(size)])) {
                            tracing::warn!("submit: {e}");
                        }
                    }
                    Err(e) => tracing::error!("Rendern fehlgeschlagen: {e}"),
                }
                render::send_frames(state, &output);
                state.space.refresh();
                state.popups.cleanup();
                let _ = state.display_handle.flush_clients();
                backend.window().request_redraw();
            }
            WinitEvent::CloseRequested => state.loop_signal.stop(),
            _ => {}
        })?;
    Ok(())
}
