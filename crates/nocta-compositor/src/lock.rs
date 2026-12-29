//! Sperrbildschirm über `ext-session-lock-v1`.
//!
//! Regeln (sicherheitsrelevant, deshalb hier gebündelt):
//! - Sobald ein Client sperrt, zeigt jeder Ausgang nur noch seine Lock-Surface, sonst Schwarz.
//!   Fenster, Shell-Flächen und Cursor-Inhalte anderer Clients werden nicht mehr gezeichnet
//!   (auch nicht im Bildschirmfoto).
//! - `locked` wird dem Client erst bestätigt, nachdem ein gesperrtes Bild gezeichnet wurde.
//! - Eingaben gehen nur an Lock-Surfaces; Tastenkürzel sind aus, außer dem VT-Wechsel.
//! - Stirbt der Sperr-Client, bleibt alles gesperrt (Schwarz). Ein neuer Sperr-Client darf
//!   übernehmen und entsperren.

use crate::state::Nocta;
use smithay::delegate_session_lock;
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point};
use smithay::wayland::session_lock::{LockSurface, SessionLockHandler, SessionLockManagerState, SessionLocker};

#[derive(Default)]
pub enum LockStatus {
    #[default]
    Unlocked,
    /// Gesperrt, aber dem Client noch nicht bestätigt (wartet auf ein gesperrtes Bild).
    Pending(SessionLocker),
    Locked,
}

#[derive(Default)]
pub struct LockData {
    pub status: LockStatus,
    pub surfaces: Vec<(Output, LockSurface)>,
    /// Ausgänge, die seit dem Sperren ein gesperrtes Bild gezeichnet haben.
    pub rendered: Vec<Output>,
}

impl LockData {
    pub fn is_locked(&self) -> bool {
        !matches!(self.status, LockStatus::Unlocked)
    }
    /// Lock-Surface eines Ausgangs (nur lebende).
    pub fn surface_for(&self, output: &Output) -> Option<&LockSurface> {
        self.surfaces.iter().find(|(o, s)| o == output && s.alive()).map(|(_, s)| s)
    }
    /// Ausgang einer Lock-Surface
    pub fn output_of(&self, surface: &WlSurface) -> Option<Output> {
        self.surfaces.iter().find(|(_, s)| s.wl_surface() == surface).map(|(o, _)| o.clone())
    }
}

impl SessionLockHandler for Nocta {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.session_lock_state
    }

    fn lock(&mut self, confirmation: SessionLocker) {
        tracing::info!("Sitzung wird gesperrt");
        self.end_freeze();
        self.switcher = None;
        self.carousel = None;
        // Alte (tote) Lock-Surfaces verwerfen, falls ein neuer Client nach einem Absturz übernimmt.
        self.lock.surfaces.retain(|(_, s)| s.alive());
        self.lock.status = LockStatus::Pending(confirmation);
        self.lock.rendered.clear();
        // Fokus sofort von allen normalen Flächen nehmen.
        let kb = self.seat.get_keyboard().unwrap();
        kb.set_focus(self, None, smithay::utils::SERIAL_COUNTER.next_serial());
        self.needs_redraw = true;
    }

    fn unlock(&mut self) {
        tracing::info!("Sitzung entsperrt");
        self.lock.status = LockStatus::Unlocked;
        self.lock.surfaces.clear();
        let serial = smithay::utils::SERIAL_COUNTER.next_serial();
        match self.top_window() {
            Some(top) => self.focus_window(&top, serial),
            None => {
                let kb = self.seat.get_keyboard().unwrap();
                kb.set_focus(self, None, serial);
            }
        }
        self.needs_redraw = true;
    }

    fn new_surface(&mut self, surface: LockSurface, wl_output: WlOutput) {
        let Some(output) = Output::from_resource(&wl_output) else { return };
        if let Some(geo) = self.space.output_geometry(&output) {
            surface.with_pending_state(|s| {
                s.size = Some((geo.size.w as u32, geo.size.h as u32).into());
            });
            surface.send_configure();
        }
        let wl = surface.wl_surface().clone();
        self.lock.surfaces.retain(|(o, _)| o != &output);
        self.lock.surfaces.push((output, surface));
        // Tastatur an die Lock-Surface (erste genügt; Mehrschirm: die unter dem Zeiger folgt per Klick)
        let kb = self.seat.get_keyboard().unwrap();
        if kb.current_focus().is_none_or(|f| !self.is_lock_surface(&f)) {
            kb.set_focus(self, Some(wl), smithay::utils::SERIAL_COUNTER.next_serial());
        }
        self.needs_redraw = true;
    }
}
delegate_session_lock!(Nocta);

impl Nocta {
    pub fn is_locked(&self) -> bool {
        self.lock.is_locked()
    }

    pub fn is_lock_surface(&self, s: &WlSurface) -> bool {
        self.lock.surfaces.iter().any(|(_, l)| l.wl_surface() == s)
    }

    /// Nach einem gezeichneten Bild auf `output`: Sperre bestätigen, sobald alle Ausgänge ein
    /// gesperrtes Bild gezeigt haben.
    pub fn lock_frame_rendered(&mut self, output: &Output) {
        if !matches!(self.lock.status, LockStatus::Pending(_)) {
            return;
        }
        if !self.lock.rendered.contains(output) {
            self.lock.rendered.push(output.clone());
        }
        let all = self.space.outputs().all(|o| self.lock.rendered.contains(o));
        if all {
            if let LockStatus::Pending(locker) = std::mem::replace(&mut self.lock.status, LockStatus::Locked) {
                locker.lock();
                tracing::info!("Sperre bestätigt");
            }
        }
    }

    /// Lock-Surface unter dem Zeiger (gesperrt: einziges mögliches Ziel).
    pub fn lock_surface_under(&self, pos: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        let output = self.space.outputs().find(|o| self.space.output_geometry(o).is_some_and(|g| g.to_f64().contains(pos)))?;
        let geo = self.space.output_geometry(output)?;
        let s = self.lock.surface_for(output)?;
        Some((s.wl_surface().clone(), geo.loc.to_f64()))
    }

    /// Sperrbildschirm-Programm starten (Super+L, IPC `lock`).
    pub fn spawn_locker(&mut self) {
        if self.is_locked() {
            return;
        }
        let name = "nocta-lock";
        let sibling = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(name))).filter(|p| p.exists());
        let prog = sibling.map(|p| p.into_os_string()).unwrap_or_else(|| name.into());
        if let Err(e) = std::process::Command::new(&prog).spawn() {
            tracing::warn!("{name} konnte nicht gestartet werden: {e}");
        }
    }
}
