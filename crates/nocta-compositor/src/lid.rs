//! Laptopdeckel (D-159): Zuklappen schaltet den eingebauten Bildschirm sofort aus.
//!
//! Schlafen legt den Rechner logind (`HandleLidSwitch`, Einstellungen → Energie); bleibt das aus, holt
//! Nocta es nach einer Minute nach (`sleep.rs`, D-235). Darauf verlässt
//! sich der Bildschirm nicht: logind kann die Bereitschaft auslassen (Sperrfrist nach Start und
//! Aufwachen, „Nichts tun“), und der Kernel kann sie abbrechen. Dunkel muss es trotzdem sein.
//!
//! - Kein anderer Bildschirm: alles aus wie im Leerlauf (idle.rs), bis der Deckel aufgeht. Maus und
//!   Touch schalten nicht ein, ein Tastendruck schon, falls der Schalter einmal hängt.
//! - Weiterer Bildschirm angeschlossen: nur der eingebaute geht aus, seine Fenster ziehen um und
//!   beim Öffnen zurück (projection.rs).
//! - Umgeklappt (Tablet-Modus) holt eine Berührung das Bild zurück, falls der Deckel dabei fälschlich
//!   als zu gilt.
//!
//! Maßgeblich ist der wirkliche Stand laut ACPI (`/proc/acpi/button/lid/*/state`), nicht die Meldung:
//! Bei schnellem Auf und Zu lässt der Kernel Meldungen aus, und libinput erklärt den Deckel beim
//! ersten Tastendruck für offen, auch wenn nur der Deckel auf die Tasten drückt (D-185).

use crate::state::Nocta;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// So lange muss ACPI der letzten Meldung widersprechen, bis ACPI gilt
const SETTLE: Duration = Duration::from_millis(700);
/// So viele Tastendrücke in `KEYS_WITHIN` schalten auch gegen ACPI ein (Sensor hängt)
const KEYS: usize = 3;
const KEYS_WITHIN: Duration = Duration::from_secs(2);
/// Ist der Deckel so lange zu und der Rechner noch wach, hat logind ihn nicht schlafen gelegt
const AWAKE: Duration = Duration::from_secs(60);
/// So oft wird das nachgeholt; danach liegt es nicht an der Meldung
const TRIES: u32 = 5;

/// Name eines eingebauten Bildschirms?
pub fn is_builtin(name: &str) -> bool {
    ["eDP", "LVDS", "DSI"].iter().any(|p| name.starts_with(p))
}

/// Wirklicher Deckelstand laut ACPI
pub struct Sensor {
    file: Option<PathBuf>,
    /// Vom Lesefaden: 0 = unbekannt, 1 = offen, 2 = zu. Das Lesen fragt die Firmware und kann dauern.
    seen: Arc<AtomicU8>,
    differs_since: Option<Instant>,
    keys: Vec<Instant>,
    /// Per Hand eingeschaltet, obwohl ACPI „zu“ sagt: gilt, bis der Deckel einmal als offen galt
    overruled: bool,
    /// Seit wann zu bzw. seit dem letzten Versuch; None, sobald nichts mehr versucht wird
    closed_at: Option<Instant>,
    tries: u32,
    awake: Duration,
}

fn read(file: &Path) -> u8 {
    match std::fs::read_to_string(file) {
        Ok(t) if t.contains("closed") => 2,
        Ok(t) if t.contains("open") => 1,
        _ => 0,
    }
}

impl Sensor {
    /// `NOCTA_LID_STATE`: andere Datei (Tests)
    pub fn new() -> Self {
        let file = std::env::var_os("NOCTA_LID_STATE").map(PathBuf::from).or_else(|| {
            let dirs = std::fs::read_dir("/proc/acpi/button/lid").ok()?;
            dirs.flatten().map(|d| d.path().join("state")).find(|p| p.exists())
        });
        let seen = Arc::new(AtomicU8::new(0));
        if let Some(file) = file.clone() {
            let seen = Arc::downgrade(&seen);
            let r = std::thread::Builder::new().name("deckel".into()).spawn(move || {
                while let Some(s) = seen.upgrade() {
                    s.store(read(&file), Ordering::Relaxed);
                    drop(s);
                    std::thread::sleep(Duration::from_millis(500));
                }
            });
            if let Err(e) = r {
                tracing::warn!("Deckelstand wird nicht nachgelesen: {e}");
            }
        }
        // Kürzer nur für Tests
        let awake = std::env::var("NOCTA_LID_AWAKE_SECS").ok().and_then(|s| s.parse().ok()).map_or(AWAKE, Duration::from_secs);
        Sensor { file, seen, differs_since: None, keys: Vec::new(), overruled: false, closed_at: None, tries: 0, awake }
    }

    /// Jetzt nachsehen: zu? None = kein ACPI-Deckel
    fn closed_now(&self) -> Option<bool> {
        match read(self.file.as_ref()?) {
            0 => None,
            s => Some(s == 2),
        }
    }
}

impl Nocta {
    /// Meldung des Schalters. „Auf“ gilt nur, wenn ACPI nicht widerspricht.
    pub fn set_lid(&mut self, closed: bool) {
        if !closed && self.lid_closed && self.lid.closed_now() == Some(true) {
            tracing::info!("Deckel laut Meldung auf, laut ACPI noch zu: bleibt zu");
            return;
        }
        self.apply_lid(closed, "Meldung");
    }

    fn apply_lid(&mut self, closed: bool, source: &str) {
        self.lid.differs_since = None;
        if self.lid_closed != closed {
            let folded = self.tablet.folded;
            tracing::info!(?folded, "Deckel {} ({source})", if closed { "zu" } else { "auf" });
            self.lid_closed = closed;
            self.lid.overruled = false;
            self.lid.closed_at = closed.then(Instant::now);
            self.lid.tries = 0;
            self.lid_changed();
        }
    }

    /// Schalter neu da (Start, Rückkehr von einem anderen VT): libinput meldet danach nur „zu“,
    /// ein inzwischen geöffneter Deckel bliebe sonst unbemerkt.
    pub fn lid_switch_added(&mut self) {
        self.set_lid(false);
    }

    /// Aus `idle_tick`: verlorene oder falsche Meldungen anhand von ACPI berichtigen
    pub fn lid_tick(&mut self) {
        let closed = match self.lid.seen.load(Ordering::Relaxed) {
            0 => self.lid_closed,
            s => s == 2,
        };
        if !closed {
            self.lid.overruled = false;
        }
        if closed == self.lid_closed || self.lid.overruled {
            self.lid.differs_since = None;
        } else if self.lid.differs_since.get_or_insert_with(Instant::now).elapsed() >= SETTLE {
            self.apply_lid(closed, "ACPI");
        }
        if self.lid.closed_at.is_some_and(|t| t.elapsed() >= self.lid.awake) {
            // Mit weiterem Bildschirm oder umgeklappt ist wach sein richtig, in Prüfläufen auch
            let wanted = self.idle.lid_dark && self.tablet.folded != Some(true) && std::env::var_os("NOCTA_IDLE").is_none_or(|v| v != "0");
            tracing::info!(versuch = self.lid.tries, "Deckel zu, der Rechner schläft nicht");
            let again = wanted && self.lid.tries < TRIES;
            self.lid.closed_at = again.then(Instant::now);
            if again {
                self.lid.tries += 1;
                self.sleep.lid();
            }
        }
    }

    /// Aufgewacht und immer noch zu (von selbst, in der Tasche): wieder schlafen legen
    pub fn lid_woke(&mut self) {
        self.lid.closed_at = self.lid_closed.then(Instant::now);
        self.lid.tries = 0;
    }

    /// Deckel hat sich geändert
    fn lid_changed(&mut self) {
        if self.projection.lid_closed != self.lid_closed {
            self.projection.lid_closed = self.lid_closed;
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

    /// Tastendruck bei dunklem Bildschirm. Ohne ACPI oder bei offenem Deckel hängt der Schalter: Bild
    /// an. Sagt ACPI „zu“, drückt wohl nur der Deckel auf eine Taste; erst mehrere zählen.
    pub fn lid_key(&mut self) {
        if !self.idle.lid_dark {
            return;
        }
        let now = Instant::now();
        self.lid.keys.retain(|t| now.duration_since(*t) < KEYS_WITHIN);
        self.lid.keys.push(now);
        if self.lid.closed_now() != Some(true) || self.lid.keys.len() >= KEYS {
            self.lid_overrule("Taste");
        }
    }

    /// Berührung oder Stift bei dunklem Bildschirm: umgeklappt kann der Deckel nicht zu sein
    pub fn lid_touch(&mut self) {
        if self.idle.lid_dark && self.tablet.folded == Some(true) {
            self.lid_overrule("Berührung im Tablet-Modus");
        }
    }

    fn lid_overrule(&mut self, source: &str) {
        self.lid.keys.clear();
        self.apply_lid(false, source);
        self.lid.overruled = true;
    }
}
