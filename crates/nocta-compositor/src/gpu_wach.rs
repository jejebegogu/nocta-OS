//! Startet `nocta-gpu-wach`, solange ein Proton-Spiel offen ist (D-143, NVIDIA-Fehler #880), und hält
//! so lange die Bau-VM an (D-203).
//!
//! Das Programm prüft selbst, ob die Karte betroffen ist, und endet sonst sofort. Es wird deshalb je
//! Spielrunde nur einmal gestartet.

use crate::state::Nocta;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::EventLoop;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_secs(1);
/// Spiele wechseln beim Start das Fenster (Starter, Logo, Spiel); so lange läuft es dazwischen weiter
const GRACE: Duration = Duration::from_secs(10);

/// Proton nennt jedes Fenster eines Spiels `steam_app_<Nummer>`
fn is_game(app_id: &str) -> bool {
    app_id.starts_with("steam_app_")
}

#[derive(Default)]
struct Wach {
    child: Option<Child>,
    last_game: Option<Instant>,
}

impl Wach {
    fn tick(&mut self, game: bool, now: Instant) {
        if game {
            if self.last_game.is_none() {
                let prog = std::env::var("NOCTA_GPU_WACH").unwrap_or_else(|_| "nocta-gpu-wach".into());
                match Command::new(&prog).stdin(Stdio::null()).spawn() {
                    Ok(c) => self.child = Some(c),
                    Err(e) => tracing::warn!("{prog} startet nicht: {e}"),
                }
            }
            self.last_game = Some(now);
        } else if self.last_game.is_some_and(|t| now.duration_since(t) >= GRACE) {
            self.last_game = None;
            if let Some(c) = &self.child {
                // SIGTERM, damit es seine Zusammenfassung schreibt; abgeholt wird es unten
                let _ = Command::new("kill").arg(c.id().to_string()).status();
            }
        }
        if self.child.as_mut().is_some_and(|c| !matches!(c.try_wait(), Ok(None))) {
            self.child = None;
        }
    }
}

pub fn init(event_loop: &mut EventLoop<'static, Nocta>) {
    let mut wach = Wach::default();
    let mut bau = crate::bau_pause::BauPause::new();
    let r = event_loop.handle().insert_source(Timer::from_duration(TICK), move |_, _, state: &mut Nocta| {
        let game = state.space.elements().chain(state.minimized.iter().map(|(w, _)| w)).any(|w| is_game(&Nocta::app_id_of(w)));
        wach.tick(game, Instant::now());
        bau.tick(game, Instant::now());
        TimeoutAction::ToDuration(TICK)
    });
    if let Err(e) = r {
        tracing::warn!("Uhr für den GPU-Wachhalter nicht gestartet: {e}");
    }
}
