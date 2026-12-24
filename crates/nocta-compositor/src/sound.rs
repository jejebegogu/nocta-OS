//! Fensterklänge (D-062): Der Compositor merkt sich nur, *was* passiert ist; welcher Ton wie laut
//! dazu gehört, weiß `nocta-ctl sound play` (nocta-shell::sounds).
//!
//! Innerhalb eines Bildes gewinnt die letzte Aktion: Super+D minimiert viele Fenster mit einem
//! Klang, und Einrasten aus dem Vollbild klingt nach Einrasten, nicht nach Verkleinern.

use crate::state::{Backend, Nocta};

impl Nocta {
    pub fn queue_sound(&mut self, id: &'static str) {
        self.pending_sound = Some(id);
        self.needs_redraw = true;
    }

    /// Nach jedem Bild (tick_animations). Headless bleibt es still, außer Tests setzen
    /// NOCTA_SOUND_CMD (Ersatz für nocta-ctl).
    pub fn flush_sound(&mut self) {
        let Some(id) = self.pending_sound.take() else { return };
        let cmd = match std::env::var_os("NOCTA_SOUND_CMD") {
            Some(c) => c,
            None if matches!(self.backend, Backend::Drm(_) | Backend::Winit) => "nocta-ctl".into(),
            None => return,
        };
        // Eigener Thread: Weder Start noch Ende des Abspielers darf ein Bild kosten
        std::thread::spawn(move || {
            if let Err(e) = std::process::Command::new(&cmd).args(["sound", "play", id]).stdin(std::process::Stdio::null()).status() {
                tracing::warn!("Klang {id}: {e}");
            }
        });
    }
}
