//! nocta-compositor – der Wayland-Compositor von Nocta (siehe ARCHITECTURE.md).
//!
//! Backends:
//! - `headless`: rendert per Pixman in den Speicher (automatisierte Tests, CI, Screenshots)
//! - `winit`: läuft als Fenster in einer bestehenden Sitzung (Entwicklung)
//! - `udev`: echte Hardware über DRM/KMS – folgt (ROADMAP M1)

mod chrome;
mod decorations;
mod grabs;
mod handlers;
mod headless;
mod input;
mod ipc;
mod render;
mod screenshot;
mod state;
mod winit;

use smithay::reexports::calloop::EventLoop;
use smithay::reexports::wayland_server::Display;
use state::Nocta;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Options {
    pub backend: String,
    pub socket: Option<String>,
    pub ipc: Option<PathBuf>,
    pub size: (i32, i32),
    pub command: Option<String>,
}

fn parse_args() -> Result<Options, String> {
    let mut o = Options {
        backend: "winit".into(),
        socket: None,
        ipc: None,
        size: (1280, 800),
        command: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        let mut val = |name: &str| {
            it.next()
                .ok_or_else(|| format!("{name} braucht einen Wert"))
        };
        match a.as_str() {
            "--backend" => o.backend = val("--backend")?,
            "--socket" => o.socket = Some(val("--socket")?),
            "--ipc" => o.ipc = Some(PathBuf::from(val("--ipc")?)),
            "--size" => {
                let v = val("--size")?;
                let (w, h) = v.split_once('x').ok_or("--size erwartet BREITExHÖHE")?;
                o.size = (
                    w.parse().map_err(|_| "ungültige Breite")?,
                    h.parse().map_err(|_| "ungültige Höhe")?,
                );
            }
            "-c" | "--command" => o.command = Some(val("--command")?),
            "-h" | "--help" => {
                println!("Benutzung: nocta-compositor [--backend headless|winit] [--socket NAME] [--ipc PFAD] [--size BxH] [-c BEFEHL]");
                std::process::exit(0);
            }
            other => return Err(format!("unbekannte Option: {other}")),
        }
    }
    Ok(o)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();

    let opts = match parse_args() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("nocta-compositor: {e}");
            std::process::exit(2);
        }
    };

    let mut event_loop: EventLoop<Nocta> = EventLoop::try_new()?;
    let display: Display<Nocta> = Display::new()?;
    let mut state = Nocta::new(&mut event_loop, display, &opts)?;

    match opts.backend.as_str() {
        "headless" => headless::init(&mut event_loop, &mut state, opts.size)?,
        "winit" => winit::init(&mut event_loop, &mut state)?,
        other => {
            eprintln!("nocta-compositor: Backend „{other}“ gibt es (noch) nicht");
            std::process::exit(2);
        }
    }
    if let Some(path) = &opts.ipc {
        ipc::init(&mut event_loop, path)?;
    }

    // SAFETY: Wir sind single-threaded; WAYLAND_DISPLAY gilt für gestartete Kindprozesse.
    unsafe { std::env::set_var("WAYLAND_DISPLAY", &state.socket_name) };
    tracing::info!(socket = ?state.socket_name, backend = %opts.backend, "Nocta-Compositor gestartet");
    // Für Skripte/Tests: Socketname auf stdout, sobald wir bereit sind.
    println!("WAYLAND_DISPLAY={}", state.socket_name.to_string_lossy());

    if let Some(cmd) = &opts.command {
        if let Err(e) = std::process::Command::new("sh").arg("-c").arg(cmd).spawn() {
            tracing::warn!("Befehl konnte nicht gestartet werden: {e}");
        }
    }

    event_loop.run(None, &mut state, |_| {})?;
    Ok(())
}
