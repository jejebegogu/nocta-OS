//! Hänger-Suche: Die Ereignisschleife meldet, in welchem Abschnitt sie gerade steckt. Ein eigener
//! Thread schreibt den Abschnitt ins Log, wenn er länger als 3 s nicht verlassen wurde (einmal je
//! Hänger). Kostet je Abschnitt zwei atomare Schreibzugriffe.
//!
//! Dazu die Ruckler-Zählung für den Fehlerbericht (`nocta-ctl report`): Abschnitte über 50 ms,
//! Eingaben, die verspätet ankommen, Bilder, die lange auf den Bildschirm warten, verschwundene
//! Eingabegeräte. Damit lässt sich unterscheiden, ob Nocta, die Grafikkarte oder die Maus hakt.

use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::time::{Duration, Instant};

static STAGE: AtomicU8 = AtomicU8::new(0);
static SINCE_MS: AtomicU64 = AtomicU64::new(0);
static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Stage {
    Idle = 0,
    Elements = 1,
    RenderFrame = 2,
    QueueFrame = 3,
    Vblank = 4,
    Ipc = 5,
    Clients = 6,
    Capture = 7,
    Snapshot = 8,
    Glass = 9,
    Input = 10,
    ScaleOutputs = 11,
    ScaleLayers = 12,
    ScaleWindows = 13,
    ScaleSave = 14,
}

fn name(s: u8) -> &'static str {
    match s {
        1 => "Elemente aufbauen (output_elements)",
        2 => "render_frame",
        3 => "queue_frame",
        4 => "VBlank-Verarbeitung (frame_submitted)",
        5 => "IPC-Befehl",
        6 => "Wayland-Clients bedienen",
        7 => "Bildschirmfoto (capture)",
        8 => "Standbild (take_snapshot)",
        9 => "Glas (capture_scene)",
        10 => "Eingabe (libinput)",
        11 => "set_scale: Ausgänge umstellen",
        12 => "set_scale: Shell-Flächen anordnen",
        13 => "set_scale: Fenster anpassen",
        14 => "set_scale: speichern",
        _ => "Leerlauf",
    }
}

fn now_ms() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Abschnitt betreten (Idle = verlassen)
pub fn stage(s: Stage) {
    SINCE_MS.store(now_ms(), Ordering::Relaxed);
    STAGE.store(s as u8, Ordering::Relaxed);
}

/// Abschnitt für die Dauer eines Gültigkeitsbereichs; stellt danach den vorherigen wieder her
pub struct Guard {
    prev: u8,
    stage: u8,
    since: Instant,
    /// Schon von inneren Abschnitten gemeldete Zeit außerhalb dieses Abschnitts (ms)
    outer_reported: u64,
}
pub fn enter(s: Stage) -> Guard {
    let prev = STAGE.load(Ordering::Relaxed);
    stage(s);
    Guard { prev, stage: s as u8, since: Instant::now(), outer_reported: REPORTED.with(|r| r.replace(0)) }
}
impl Drop for Guard {
    fn drop(&mut self) {
        // Nur die eigene Zeit zählt; was ein innerer Abschnitt gemeldet hat, nicht doppelt melden
        let inner = REPORTED.with(|r| r.get());
        let own = (self.since.elapsed().as_millis() as u64).saturating_sub(inner);
        let mut reported = inner;
        if own > SLOW_MS {
            note(name(self.stage), own, "");
            reported += own;
        }
        REPORTED.with(|r| r.set(self.outer_reported + reported));
        SINCE_MS.store(now_ms(), Ordering::Relaxed);
        STAGE.store(self.prev, Ordering::Relaxed);
    }
}

/// Ab dieser Dauer fällt ein Aussetzer beim Bewegen der Maus auf.
const SLOW_MS: u64 = 50;

thread_local! {
    static REPORTED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static STATS: std::cell::RefCell<std::collections::BTreeMap<String, Stat>> = const { std::cell::RefCell::new(std::collections::BTreeMap::new()) };
}

#[derive(Default, Clone)]
struct Stat {
    count: u64,
    worst_ms: u64,
    logged: Option<Instant>,
}

/// Aussetzer zählen und ins Sitzungsprotokoll schreiben (je Art höchstens einmal pro Sekunde).
pub fn note(what: &str, ms: u64, detail: &str) {
    STATS.with(|s| {
        let mut s = s.borrow_mut();
        let e = s.entry(what.to_string()).or_default();
        e.count += 1;
        e.worst_ms = e.worst_ms.max(ms);
        if e.logged.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            e.logged = Some(Instant::now());
            tracing::warn!("RUCKLER {what}: {ms} ms {detail}(bisher {}×)", e.count);
        }
    });
}

/// Bild war `d` lang an die Grafikkarte übergeben, bis es angezeigt wurde.
pub fn flip(d: Duration) {
    let ms = d.as_millis() as u64;
    if ms > SLOW_MS {
        note("Grafikkarte zeigt Bild verspätet", ms, "");
    }
}

/// Eingabeereignis vor der Verarbeitung: Verspätung gegenüber dem Kernel-Zeitstempel und
/// an-/abgemeldete Geräte (Funkabriss, USB).
pub fn input(event: &smithay::backend::input::InputEvent<smithay::backend::libinput::LibinputInputBackend>) {
    use smithay::backend::input::{Event, InputEvent};
    match event {
        InputEvent::PointerMotion { event } => {
            // libinput-Zeitstempel: Mikrosekunden der monotonen Uhr
            let now: Duration = smithay::utils::Clock::<smithay::utils::Monotonic>::new().now().into();
            let late = (now.as_micros() as u64).saturating_sub(event.time()) / 1000;
            if late > SLOW_MS {
                note("Mausbewegung verspätet verarbeitet", late, "");
            }
        }
        InputEvent::DeviceAdded { device } => tracing::info!("Eingabegerät da: {}", device.name()),
        InputEvent::DeviceRemoved { device } => note("Eingabegerät weg", 0, &format!("{} ", device.name())),
        _ => {}
    }
}

/// Für IPC `stats` und den Fehlerbericht
pub fn stats() -> serde_json::Value {
    STATS.with(|s| s.borrow().iter().map(|(k, v)| (k.clone(), serde_json::json!({"count": v.count, "worst_ms": v.worst_ms}))).collect())
}

pub fn spawn() {
    now_ms();
    std::thread::spawn(|| {
        let mut reported: Option<(u8, u64)> = None;
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let s = STAGE.load(Ordering::Relaxed);
            let since = SINCE_MS.load(Ordering::Relaxed);
            let stuck = now_ms().saturating_sub(since);
            if s != Stage::Idle as u8 && stuck > 3000 && reported != Some((s, since)) {
                eprintln!("nocta-compositor: HÄNGER seit {} ms in: {}", stuck, name(s));
                reported = Some((s, since));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_inner_stage_is_reported_once() {
        {
            let _outer = enter(Stage::Elements);
            let _inner = enter(Stage::Glass);
            std::thread::sleep(Duration::from_millis(SLOW_MS + 20));
        }
        {
            let _quick = enter(Stage::Input);
        }
        let s = stats();
        assert_eq!(s[name(Stage::Glass as u8)]["count"], 1);
        assert!(s[name(Stage::Glass as u8)]["worst_ms"].as_u64().unwrap() >= SLOW_MS);
        assert!(s.get(name(Stage::Elements as u8)).is_none(), "äußerer Abschnitt doppelt gemeldet: {s}");
        assert!(s.get(name(Stage::Input as u8)).is_none());
    }
}
