//! Hält die Bau-VM an, solange ein Proton-Spiel offen ist (D-203). Was dabei zu tun ist, weiß
//! `/usr/lib/nocta/bau-pause`; hier steht nur, wann.

use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// So lange bleibt die VM nach dem Spiel noch aus. Sie fährt sonst bei jedem Neustart eines Spiels hoch.
const GRACE: Duration = Duration::from_secs(120);

pub struct BauPause {
    prog: String,
    grace: Duration,
    last_game: Option<Instant>,
    child: Option<Child>,
}

impl BauPause {
    pub fn new() -> BauPause {
        // Nach einem Absturz des Compositors mitten im Spiel steht der Merker noch: dann nach der Frist wecken
        let left = std::env::var_os("XDG_RUNTIME_DIR").is_some_and(|d| std::path::Path::new(&d).join("nocta-bau-spiel").exists());
        BauPause {
            prog: std::env::var("NOCTA_BAU_PAUSE").unwrap_or_else(|_| "/usr/lib/nocta/bau-pause".into()),
            grace: std::env::var("NOCTA_BAU_PAUSE_FRIST").ok().and_then(|s| s.parse().ok()).map_or(GRACE, Duration::from_secs),
            last_game: left.then(Instant::now),
            child: None,
        }
    }

    pub fn tick(&mut self, game: bool, now: Instant) {
        // Erst abholen, dann neu starten: So überholen sich „an“ und „aus“ nie
        if self.child.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None))) {
            return;
        }
        self.child = None;
        if game {
            if self.last_game.is_none() {
                self.run("an");
            }
            self.last_game = Some(now);
        } else if self.last_game.is_some_and(|t| now.duration_since(t) >= self.grace) {
            self.last_game = None;
            self.run("aus");
        }
    }

    fn run(&mut self, arg: &str) {
        match Command::new(&self.prog).arg(arg).stdin(Stdio::null()).spawn() {
            Ok(c) => self.child = Some(c),
            Err(e) => tracing::warn!("{} startet nicht: {e}", self.prog),
        }
    }
}
