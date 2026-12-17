//! Hänger-Suche: Die Ereignisschleife meldet, in welchem Abschnitt sie gerade steckt. Ein eigener
//! Thread schreibt den Abschnitt ins Log, wenn er länger als 3 s nicht verlassen wurde (einmal je
//! Hänger). Kostet je Abschnitt zwei atomare Schreibzugriffe.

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
pub struct Guard(u8);
pub fn enter(s: Stage) -> Guard {
    let prev = STAGE.load(Ordering::Relaxed);
    stage(s);
    Guard(prev)
}
impl Drop for Guard {
    fn drop(&mut self) {
        SINCE_MS.store(now_ms(), Ordering::Relaxed);
        STAGE.store(self.0, Ordering::Relaxed);
    }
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
