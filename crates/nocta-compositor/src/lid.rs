//! Laptopdeckel (D-158): Zuklappen schaltet den eingebauten Bildschirm sofort aus.
//!
//! Schlafen legt den Rechner logind (`HandleLidSwitch`, Einstellungen → Energie). Darauf verlässt
//! sich der Bildschirm nicht: logind kann die Bereitschaft auslassen (Sperrfrist nach Start und
//! Aufwachen, „Nichts tun“), und der Kernel kann sie abbrechen. Dunkel muss es trotzdem sein.
//!
//! - Kein anderer Bildschirm: alles aus wie im Leerlauf (idle.rs), bis der Deckel aufgeht. Maus und
//!   Touch schalten nicht ein, ein Tastendruck schon, falls der Schalter einmal hängt.
//! - Weiterer Bildschirm angeschlossen: nur der eingebaute geht aus, seine Fenster ziehen um und
//!   beim Öffnen zurück (projection.rs).
//! - Umgeklappt (Tablet-Modus) zählt ein gemeldeter Deckel nicht: Das Display liegt dann außen.

use crate::state::Nocta;

/// Name eines eingebauten Bildschirms?
pub fn is_builtin(name: &str) -> bool {
    ["eDP", "LVDS", "DSI"].iter().any(|p| name.starts_with(p))
}

impl Nocta {
    pub fn set_lid(&mut self, closed: bool) {
        if self.lid_closed != closed {
            tracing::info!("Deckel {}", if closed { "zu" } else { "auf" });
            self.lid_closed = closed;
            self.lid_changed();
        }
    }

    /// Schalter neu da (Start, Rückkehr von einem anderen VT): libinput meldet danach nur „zu“,
    /// ein inzwischen geöffneter Deckel bliebe sonst unbemerkt.
    pub fn lid_switch_added(&mut self) {
        self.set_lid(false);
    }

    /// Deckel oder Tablet-Modus haben sich geändert
    pub fn lid_changed(&mut self) {
        let closed = self.lid_closed && self.tablet.folded != Some(true);
        if self.projection.lid_closed != closed {
            self.projection.lid_closed = closed;
            // ruft über `after_sync` auch `lid_update`
            crate::projection::sync(self);
        }
    }

    /// Nach jeder Änderung an Deckel oder Anschlüssen: ganz dunkel oder nicht?
    pub fn lid_update(&mut self, connected: &[String]) {
        let dark = self.projection.lid_closed && !connected.is_empty() && connected.iter().all(|n| is_builtin(n));
        if dark == self.idle.lid_dark {
            return;
        }
        self.idle.lid_dark = dark;
        if !dark {
            self.note_activity();
        } else if !self.idle.screen_off {
            self.idle.screen_off = true;
            tracing::info!("Deckel zu: Bildschirm aus");
            crate::drm::screens_off(self);
        }
    }

    /// Tastendruck bei dunklem Bildschirm und angeblich geschlossenem Deckel: Schalter hängt wohl
    pub fn lid_key(&mut self) {
        if self.idle.lid_dark {
            tracing::info!("Taste gedrückt, obwohl der Deckel als zu gilt: Bildschirm an");
            self.set_lid(false);
        }
    }
}
