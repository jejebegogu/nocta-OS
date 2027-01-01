//! nocta-compositor – der Wayland-Compositor von Nocta (siehe ARCHITECTURE.md).
//!
//! Backends:
//! - `headless`: rendert per Pixman in den Speicher (automatisierte Tests, CI, Screenshots)
//! - `winit`: läuft als Fenster in einer bestehenden Sitzung (Entwicklung)
//! - `drm`: läuft direkt auf der Grafikkarte (echte Hardware, VM mit virtio-gpu)
//! - `udev`: echte Hardware über DRM/KMS – folgt (ROADMAP M1)

mod activation;
mod anim;
mod app_icon;
mod background;
mod bau_pause;
mod capture;
mod carousel;
mod carousel_art;
mod carousel_scene;
mod chrome;
mod constraints;
mod crossing;
mod cursor;
mod cursor_import;
mod cursor_source;
mod decorations;
mod display;
mod dnd;
mod dock_preview;
mod drm;
mod freeze;
mod gestures;
mod glass;
mod gpu_glass;
mod gpu_wach;
mod grabs;
mod group;
mod handlers;
mod hang;
mod hang_proc;
mod headless;
mod headless_gles;
mod hole;
mod hotplug;
mod idle;
mod input;
mod ipc;
mod keymap;
mod layers;
mod leds;
mod lid;
mod lock;
mod mirror;
mod night;
mod osd;
mod osk;
mod outputs;
mod pacing;
mod pen;
mod pointer_fx;
mod priority;
mod projection;
mod render;
mod screencopy;
mod screenshot;
mod scroll;
mod shortcuts;
mod sleep;
mod snap;
mod sound;
mod state;
mod switcher;
mod tablet;
mod textinput;
mod touch;
mod touch_fx;
mod touchpad;
mod video_window;
mod watchdog;
mod winit;
mod winmem;
mod xdnd;
mod xwayland;
mod zoom_pill;

use smithay::reexports::calloop::EventLoop;
use smithay::reexports::wayland_server::Display;
use state::Nocta;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Options {
    pub backend: String,
    pub socket: Option<String>,
    pub ipc: Option<PathBuf>,
    pub size: Vec<(i32, i32)>,
    pub command: Option<String>,
    /// Compositor endet, wenn der mit -c gestartete Befehl endet (Greeter-Modus).
    pub exit_with_command: bool,
}

fn parse_args() -> Result<Options, String> {
    let mut o =
        Options { backend: "winit".into(), socket: None, ipc: None, size: vec![(1280, 800)], command: None, exit_with_command: false };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        let mut val = |name: &str| it.next().ok_or_else(|| format!("{name} braucht einen Wert"));
        match a.as_str() {
            "--backend" => o.backend = val("--backend")?,
            "--socket" => o.socket = Some(val("--socket")?),
            "--ipc" => o.ipc = Some(PathBuf::from(val("--ipc")?)),
            "--size" => {
                // Mehrere Ausgänge (nur headless): BxH,BxH,…
                let v = val("--size")?;
                o.size = v
                    .split(',')
                    .map(|p| {
                        let (w, h) = p.split_once('x').ok_or("--size erwartet BREITExHÖHE[,BREITExHÖHE …]")?;
                        Ok((w.parse().map_err(|_| "ungültige Breite")?, h.parse().map_err(|_| "ungültige Höhe")?))
                    })
                    .collect::<Result<_, &str>>()?;
            }
            "-c" | "--command" => o.command = Some(val("--command")?),
            "--exit-with-command" => o.exit_with_command = true,
            "-h" | "--help" => {
                println!(
                    "Benutzung: nocta-compositor [--backend headless|headless-gles|winit|drm] [--socket NAME] [--ipc PFAD] [--size BxH[,BxH …]] [-c BEFEHL [--exit-with-command]]\n           nocta-compositor ipc PFAD JSON"
                );
                std::process::exit(0);
            }
            other => return Err(format!("unbekannte Option: {other}")),
        }
    }
    Ok(o)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).with_writer(std::io::stderr).init();
    // Panic sofort beenden statt abzuwickeln: Das Aufräumen (DRM, Clients) dauerte im VM-Test rund
    // eine Minute, in der der Compositor stumm wirkte. logind/seatd nehmen das Gerät ohnehin zurück.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default_hook(info);
        eprintln!("nocta-compositor: Absturz, wird sofort beendet");
        std::process::abort();
    }));

    // Kleiner IPC-Client für Skripte ohne eigene Socket-Werkzeuge (z. B. der Boot-Test im Image):
    //   nocta-compositor ipc PFAD '{"cmd":"backend"}'
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("ipc") {
        let (Some(path), Some(req)) = (args.get(2), args.get(3)) else {
            eprintln!("Benutzung: nocta-compositor ipc PFAD JSON");
            std::process::exit(2);
        };
        use std::io::{BufRead, Write};
        let mut stream = std::os::unix::net::UnixStream::connect(path)?;
        stream.set_read_timeout(Some(std::time::Duration::from_secs(10)))?;
        writeln!(stream, "{req}")?;
        let mut line = String::new();
        std::io::BufReader::new(stream).read_line(&mut line)?;
        print!("{line}");
        return Ok(());
    }

    // Zeiger-Theme für Apps, die noch eigene Cursor-Bilder laden (XCursor), aus denselben
    // Vektorformen erzeugen:  nocta-compositor cursor-theme ZIELORDNER
    if args.get(1).map(String::as_str) == Some("cursor-theme") {
        let Some(dir) = args.get(2) else {
            eprintln!("Benutzung: nocta-compositor cursor-theme ZIELORDNER");
            std::process::exit(2);
        };
        cursor::write_xcursor_theme(std::path::Path::new(dir))?;
        return Ok(());
    }

    // Zeigerpakete, für die Einstellungen und immer mit JSON als Antwort:
    //   nocta-compositor cursor-import DATEI   Windows-Paket (.zip oder eine Datei daraus) einlesen
    //   nocta-compositor cursor-remove NAME    eingelesenes Paket löschen
    //   nocta-compositor cursor-list           Rollen und alle Zeiger mit Vorschaubildern
    if let Some(cmd @ ("cursor-import" | "cursor-remove" | "cursor-list")) = args.get(1).map(String::as_str) {
        let r = match (cmd, args.get(2)) {
            ("cursor-list", _) => {
                let c = pointer_fx::load();
                cursor::set_style(c.color);
                Ok(cursor_source::list(&c))
            }
            ("cursor-import", Some(p)) => {
                cursor_import::import(std::path::Path::new(p)).map(|t| serde_json::json!({"ok": true, "theme": t}))
            }
            (_, Some(name)) => cursor_import::remove(name).map(|_| serde_json::json!({"ok": true})),
            _ => Err(format!("Benutzung: nocta-compositor {cmd} DATEI|NAME")),
        };
        let ok = r.is_ok();
        println!("{}", r.unwrap_or_else(|e| serde_json::json!({"ok": false, "error": e})));
        std::process::exit(if ok { 0 } else { 1 });
    }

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
    keymap::init(&mut event_loop, &mut state);

    match opts.backend.as_str() {
        "headless" => headless::init(&mut event_loop, &mut state, &opts.size)?,
        "headless-gles" => headless_gles::init(&mut event_loop, &mut state, opts.size[0])?,
        "winit" => winit::init(&mut event_loop, &mut state)?,
        "drm" => drm::init(&mut event_loop, &mut state)?,
        other => {
            eprintln!("nocta-compositor: Backend „{other}“ gibt es (noch) nicht");
            std::process::exit(2);
        }
    }
    outputs::init(&mut event_loop, &mut state)?;
    // Xwayland vor dem Startbefehl, damit gestartete Programme DISPLAY erben
    xwayland::start(&mut event_loop, &mut state);
    idle::init(&mut event_loop);
    gpu_wach::init(&mut event_loop);
    hang::init(&mut event_loop);
    screencopy::init(&state.display_handle.clone(), &mut event_loop);
    night::init(&mut event_loop, &mut state)?;
    {
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        let every = std::time::Duration::from_secs(1);
        event_loop.handle().insert_source(Timer::from_duration(every), move |_, _, state: &mut Nocta| {
            render::send_hidden_frames(state);
            gpu_glass::trim_pool();
            state.winmem.flush();
            TimeoutAction::ToDuration(every)
        })?;
    }
    {
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        event_loop.handle().insert_source(Timer::from_duration(gpu_glass::HOLD_WINDOW), |_, _, state: &mut Nocta| {
            render::send_glass_frames(state);
            TimeoutAction::ToDuration(gpu_glass::HOLD_WINDOW)
        })?;
    }
    if let Some(path) = &opts.ipc {
        ipc::init(&mut event_loop, path)?;
        // SAFETY: single-threaded; Kindprozesse (Shell) finden den IPC-Socket über NOCTA_IPC.
        unsafe { std::env::set_var("NOCTA_IPC", path) };
    }

    // SAFETY: Wir sind single-threaded; WAYLAND_DISPLAY gilt für gestartete Kindprozesse.
    unsafe { std::env::set_var("WAYLAND_DISPLAY", &state.socket_name) };
    tracing::info!(socket = ?state.socket_name, backend = %opts.backend, "Nocta-Compositor gestartet");
    // Für Skripte/Tests: Socketname auf stdout, sobald wir bereit sind.
    println!("WAYLAND_DISPLAY={}", state.socket_name.to_string_lossy());

    if opts.exit_with_command && opts.command.is_none() {
        eprintln!("nocta-compositor: --exit-with-command braucht -c BEFEHL");
        std::process::exit(2);
    }
    let exit_code = std::rc::Rc::new(std::cell::Cell::new(0i32));
    if let Some(cmd) = &opts.command {
        match std::process::Command::new("sh").arg("-c").arg(cmd).spawn() {
            Ok(child) if opts.exit_with_command => watch_command(&event_loop, child, exit_code.clone())?,
            Ok(_) => {}
            Err(e) if opts.exit_with_command => {
                eprintln!("nocta-compositor: Befehl konnte nicht gestartet werden: {e}");
                std::process::exit(1);
            }
            Err(e) => tracing::warn!("Befehl konnte nicht gestartet werden: {e}"),
        }
    }

    // Nach jeder Runde ausliefern: Eingaben, Frame-Callbacks und freigegebene Puffer dürfen nicht bis
    // zum nächsten 16-ms-Takt liegen bleiben (D-137)
    event_loop.run(None, &mut state, |state| {
        let _ = state.display_handle.flush_clients();
    })?;
    state.winmem.flush();
    drop(state);
    if exit_code.get() != 0 {
        std::process::exit(exit_code.get());
    }
    Ok(())
}

/// Greeter-Modus: endet der Befehl, endet auch der Compositor (mit dessen Exitcode).
fn watch_command(
    event_loop: &smithay::reexports::calloop::EventLoop<'static, Nocta>,
    mut child: std::process::Child,
    code: std::rc::Rc<std::cell::Cell<i32>>,
) -> Result<(), Box<dyn std::error::Error>> {
    use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
    let tick = std::time::Duration::from_millis(200);
    event_loop
        .handle()
        .insert_source(Timer::from_duration(tick), move |_, _, state: &mut Nocta| match child.try_wait() {
            Ok(None) => TimeoutAction::ToDuration(tick),
            Ok(Some(st)) => {
                tracing::info!("Befehl beendet ({st}), Compositor endet");
                code.set(st.code().unwrap_or(1));
                state.loop_signal.stop();
                TimeoutAction::Drop
            }
            Err(e) => {
                tracing::warn!("Befehl nicht mehr beobachtbar: {e}");
                code.set(1);
                state.loop_signal.stop();
                TimeoutAction::Drop
            }
        })
        .map_err(|e| format!("Timer: {e}"))?;
    Ok(())
}
