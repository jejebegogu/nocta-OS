//! Fenster nach vorne holen (xdg-activation-v1): Ein Link aus Discord öffnet Firefox, der dann
//! nach vorne kommt; Benachrichtigungen holen ihre App. Gültig nur mit einem Token einer App, die
//! gerade Tastaturfokus hatte oder vom Compositor/der Shell (Starter) kommt.
//! Außerdem: Tastenkürzel an Spiele und VMs durchreichen (keyboard-shortcuts-inhibit-v1).

use crate::state::Nocta;
use smithay::input::Seat;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::keyboard_shortcuts_inhibit::{
    KeyboardShortcutsInhibitHandler, KeyboardShortcutsInhibitState, KeyboardShortcutsInhibitor,
};
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::xdg_activation::{XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData};

/// Fenster von nocta-polkit-agent
pub const PASSWORD_APP: &str = "nocta-polkit-agent";

impl XdgActivationHandler for Nocta {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.xdg_activation_state
    }

    fn token_created(&mut self, _token: XdgActivationToken, data: XdgActivationTokenData) -> bool {
        // Ohne Seriennummer (z. B. aus einem Hintergrunddienst): erlaubt, nach vorne geholt wird
        // aber nur, wenn der Anfragende gerade fokussiert ist (siehe request_activation).
        let Some((serial, seat)) = data.serial else { return true };
        let Some(seat) = Seat::<Nocta>::from_resource(&seat) else { return false };
        let kb = seat.get_keyboard().unwrap();
        kb.last_enter().is_some_and(|s| serial.is_no_older_than(&s))
    }

    fn request_activation(&mut self, _token: XdgActivationToken, data: XdgActivationTokenData, surface: WlSurface) {
        // Fremde Fenster dürfen sich nicht ungefragt vordrängen: nur wenn das Token frisch ist
        // (höchstens 10 s) und von einer Eingabe stammt. Ausnahme ist die Passwortabfrage: Sie kommt
        // aus dem Hintergrund, und ohne sie geht es nirgends weiter.
        let asks = self
            .window_for_surface(&surface)
            .or_else(|| self.minimized.iter().map(|(w, _)| w).find(|w| w.wl_surface().is_some_and(|s| *s == surface)).cloned());
        if let Some(w) = asks.filter(|w| Self::app_id_of(w) == PASSWORD_APP && crate::decorations::WindowData::get(w).placed.get()) {
            self.raise_group(&w);
            return;
        }
        if data.timestamp.elapsed().as_secs() > 10 || data.serial.is_none() {
            tracing::info!("Aktivierung ohne Eingabe abgelehnt");
            return;
        }
        // Ein Fenster, das sich selbst nach vorne holt (Qt nach jedem Klick), darf eines nicht
        // verdrängen, in das der Nutzer inzwischen gewechselt ist: Die Bitte war nur langsam.
        let newer = self.seat.get_keyboard().and_then(|k| k.last_enter());
        if data.surface.as_ref() == Some(&surface)
            && data.serial.as_ref().zip(newer).is_some_and(|((serial, _), enter)| !serial.is_no_older_than(&enter))
        {
            tracing::debug!("Verspätete Aktivierung abgelehnt");
            return;
        }
        let window = self.space.elements().find(|w| w.wl_surface().is_some_and(|s| *s == surface)).cloned();
        if let Some(w) = window {
            self.focus_window(&w, smithay::utils::SERIAL_COUNTER.next_serial());
        } else if let Some(i) = self.minimized.iter().position(|(w, _)| w.wl_surface().is_some_and(|s| *s == surface)) {
            let (w, loc) = self.minimized.remove(i);
            self.space.map_element(w.clone(), loc, true);
            self.focus_window(&w, smithay::utils::SERIAL_COUNTER.next_serial());
        }
    }
}
smithay::delegate_xdg_activation!(Nocta);

impl KeyboardShortcutsInhibitHandler for Nocta {
    fn keyboard_shortcuts_inhibit_state(&mut self) -> &mut KeyboardShortcutsInhibitState {
        &mut self.keyboard_shortcuts_inhibit_state
    }

    fn new_inhibitor(&mut self, inhibitor: KeyboardShortcutsInhibitor) {
        // Erlaubt, solange das Fenster den Fokus hat; Strg+Alt+Fn (Konsole) bleibt immer beim System.
        inhibitor.activate();
    }
}
smithay::delegate_keyboard_shortcuts_inhibit!(Nocta);
