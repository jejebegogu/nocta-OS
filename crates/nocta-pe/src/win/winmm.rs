#![allow(non_snake_case)]
//! winmm.dll: PlaySound/sndPlaySound über den Audio-Server des Systems.
//!
//! Quellen: Microsoft-Dokumentation „PlaySound function“, „sndPlaySound“ (Flags SND_*),
//! „RIFF/WAVE“-Aufbau aus der Multimedia-Doku (mmreg.h).
//!
//! WAV-Dateien und WAV-Daten im Speicher (SND_MEMORY) spielt ein Kindprozess ab: `pw-play`
//! (PipeWire, im Nocta-Image enthalten), ersatzweise `paplay` oder `aplay`. NULL beendet die
//! eigene Wiedergabe. Nicht umgesetzt (KI-PE-042): Systemklänge per Alias (SND_ALIAS/
//! SND_ALIAS_ID, es gibt kein Klangschema), Ressourcen (SND_RESOURCE); beides liefert FALSE.
//! Die waveOut-/MCI-Schnittstellen fehlen ganz.

use super::fs::{str_a, str_w, unix};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

const SND_ASYNC: u32 = 0x1;
const SND_MEMORY: u32 = 0x4;
const SND_LOOP: u32 = 0x8;
const SND_NOSTOP: u32 = 0x10;
const SND_PURGE: u32 = 0x40;
const SND_ALIAS: u32 = 0x1_0000;
const SND_FILENAME: u32 = 0x2_0000;
const SND_RESOURCE: u32 = 0x4_0004;

/// Laufende Wiedergabe: Kindprozess und Generation (eine neue Wiedergabe beendet Schleifen)
static CURRENT: Mutex<Option<Child>> = Mutex::new(None);
static GEN: AtomicU64 = AtomicU64::new(0);

fn player(file: &std::path::Path) -> Option<Child> {
    for p in ["pw-play", "paplay", "aplay"] {
        let mut c = super::host_command(p);
        if p == "aplay" {
            c.arg("-q");
        }
        if let Ok(ch) = c.arg(file).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
            return Some(ch);
        }
    }
    eprintln!("nocta-pe: PlaySound: kein Abspielprogramm gefunden (pw-play, paplay, aplay)");
    None
}

/// Beendet die eigene laufende Wiedergabe (nur Prozesse, die wir selbst gestartet haben)
fn stop() {
    GEN.fetch_add(1, Ordering::SeqCst);
    if let Some(mut c) = CURRENT.lock().unwrap().take() {
        let _ = c.kill();
        let _ = c.wait();
    }
}

fn busy() -> bool {
    let mut g = CURRENT.lock().unwrap();
    match g.as_mut() {
        Some(c) => matches!(c.try_wait(), Ok(None)),
        None => false,
    }
}

fn play_file(file: std::path::PathBuf, flags: u32, temp: bool) -> i32 {
    if flags & SND_NOSTOP != 0 && busy() {
        return 0;
    }
    stop();
    let Some(child) = player(&file) else { return 0 };
    let gen = GEN.load(Ordering::SeqCst);
    *CURRENT.lock().unwrap() = Some(child);
    let looping = flags & SND_LOOP != 0 && flags & SND_ASYNC != 0;
    let loop_file = file.clone();
    let wait_done = move || loop {
        let done = {
            let mut g = CURRENT.lock().unwrap();
            match g.as_mut() {
                Some(c) => !matches!(c.try_wait(), Ok(None)),
                None => true,
            }
        };
        if GEN.load(Ordering::SeqCst) != gen {
            break;
        }
        if done {
            if looping {
                if let Some(c) = player(&loop_file) {
                    *CURRENT.lock().unwrap() = Some(c);
                    continue;
                }
            }
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let cleanup = {
        let f2 = file.clone();
        move || {
            if temp {
                let _ = std::fs::remove_file(&f2);
            }
        }
    };
    if flags & SND_ASYNC != 0 {
        std::thread::spawn(move || {
            wait_done();
            cleanup();
        });
    } else {
        wait_done();
        cleanup();
    }
    1
}

/// SND_MEMORY: RIFF-Block (Länge aus dem Kopf) in eine temporäre Datei schreiben
unsafe fn memory_file(p: *const u8) -> Option<std::path::PathBuf> {
    if p.is_null() {
        return None;
    }
    // SAFETY: Kopf „RIFF“ + Länge (8 Bytes) des Programms
    let head = std::slice::from_raw_parts(p, 12);
    if &head[0..4] != b"RIFF" || &head[8..12] != b"WAVE" {
        return None;
    }
    let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize + 8;
    let data = std::slice::from_raw_parts(p, len);
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    static N: AtomicU64 = AtomicU64::new(0);
    let f = dir.join(format!("nocta-pe-sound-{}-{}.wav", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    std::fs::write(&f, data).ok()?;
    Some(f)
}

unsafe fn play(sound: Option<String>, raw: *const u8, flags: u32) -> i32 {
    if raw.is_null() || flags & SND_PURGE != 0 {
        stop();
        return 1;
    }
    if flags & SND_MEMORY != 0 && flags & SND_RESOURCE != SND_RESOURCE {
        return match memory_file(raw) {
            Some(f) => play_file(f, flags, true),
            None => 0,
        };
    }
    if flags & SND_RESOURCE == SND_RESOURCE {
        eprintln!("nocta-pe: PlaySound: Klänge aus Ressourcen werden noch nicht unterstützt (KI-PE-042)");
        return 0;
    }
    let Some(name) = sound else { return 0 };
    // Ohne Typ-Flag: laut Doku erst Alias, dann Dateiname; Aliasse gibt es hier nicht
    if flags & SND_ALIAS != 0 && flags & SND_FILENAME == 0 {
        return 0;
    }
    match unix(&name) {
        Some(f) if f.is_file() => play_file(f, flags, false),
        _ => 0,
    }
}

unsafe extern "win64" fn PlaySoundW(s: *const u16, _hmod: usize, flags: u32) -> i32 {
    let name = if flags & SND_MEMORY != 0 { None } else { str_w(s) };
    play(name, s as *const u8, flags)
}

unsafe extern "win64" fn PlaySoundA(s: *const u8, _hmod: usize, flags: u32) -> i32 {
    let name = if flags & SND_MEMORY != 0 { None } else { str_a(s) };
    play(name, s, flags)
}

/// sndPlaySound: Flags sind eine Teilmenge (ASYNC, NODEFAULT, MEMORY, LOOP, NOSTOP)
unsafe extern "win64" fn sndPlaySoundW(s: *const u16, flags: u32) -> i32 {
    PlaySoundW(s, 0, flags & 0x1F)
}

unsafe extern "win64" fn sndPlaySoundA(s: *const u8, flags: u32) -> i32 {
    PlaySoundA(s, 0, flags & 0x1F)
}

/// Millisekunden seit dem Start. Die Uhr ist ohnehin feiner als 1 ms; timeBeginPeriod wirkt nur
/// auf den Takt der Seite, aus der Programme die Zeit direkt lesen (userdata.rs).
extern "win64" fn timeGetTime() -> u32 {
    super::kernel32::GetTickCount()
}
extern "win64" fn timeBeginPeriod(ms: u32) -> u32 {
    if ms == 0 {
        97 // TIMERR_NOCANDO
    } else {
        super::userdata::set_period(true);
        0
    }
}
extern "win64" fn timeEndPeriod(ms: u32) -> u32 {
    if ms == 0 {
        return 97;
    }
    super::userdata::set_period(false);
    0
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![PlaySoundW, PlaySoundA, sndPlaySoundW, sndPlaySoundA, timeGetTime, timeBeginPeriod, timeEndPeriod]
}
