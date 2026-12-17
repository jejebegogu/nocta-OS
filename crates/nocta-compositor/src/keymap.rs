//! Tastaturbelegung aus `/etc/default/keyboard` (Debian-Format, von nocta-sysconf geschrieben).
//!
//! Gelesen beim Start und danach alle 2 s auf Änderungen geprüft; eine neue Belegung gilt sofort
//! für alle Fenster. Gesetzte `XKB_DEFAULT_*`-Variablen haben Vorrang (Entwicklung/Tests).
//! `NOCTA_KEYBOARD_FILE` ersetzt den Pfad (Tests).

use crate::state::Nocta;
use smithay::input::keyboard::XkbConfig;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::EventLoop;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub model: String,
    pub layout: String,
    pub variant: String,
    pub options: String,
}

/// Zuletzt erfolgreich gesetzte Belegung (für IPC `keymap`)
static CURRENT: Mutex<Option<Layout>> = Mutex::new(None);

pub fn current() -> Option<Layout> {
    CURRENT.lock().unwrap().clone()
}

fn file() -> PathBuf {
    std::env::var_os("NOCTA_KEYBOARD_FILE").map(PathBuf::from).unwrap_or_else(|| "/etc/default/keyboard".into())
}

fn env_overrides() -> bool {
    std::env::var_os("XKB_DEFAULT_LAYOUT").is_some()
}

pub fn read() -> Option<Layout> {
    let text = std::fs::read_to_string(file()).ok()?;
    let mut l = Layout::default();
    for line in text.lines() {
        let Some((k, v)) = line.trim().split_once('=') else { continue };
        let v = v.trim().trim_matches('"').trim_matches('\'').to_string();
        match k.trim() {
            "XKBMODEL" => l.model = v,
            "XKBLAYOUT" => l.layout = v,
            "XKBVARIANT" => l.variant = v,
            "XKBOPTIONS" => l.options = v,
            _ => {}
        }
    }
    (!l.layout.is_empty()).then_some(l)
}

pub fn xkb(l: &Layout) -> XkbConfig<'_> {
    XkbConfig {
        rules: "",
        model: &l.model,
        layout: &l.layout,
        variant: &l.variant,
        options: (!l.options.is_empty()).then(|| l.options.clone()),
    }
}

/// Belegung anwenden; ungültige Namen lassen die bisherige Belegung stehen.
pub fn apply(state: &mut Nocta, l: &Layout) {
    let Some(kb) = state.seat.get_keyboard() else { return };
    match kb.set_xkb_config(state, xkb(l)) {
        Ok(()) => {
            tracing::info!("Tastaturbelegung: {}", l.layout);
            *CURRENT.lock().unwrap() = Some(l.clone());
        }
        Err(e) => tracing::warn!("Tastaturbelegung „{}“ ungültig: {e:?}", l.layout),
    }
}

fn mtime() -> Option<SystemTime> {
    std::fs::metadata(file()).and_then(|m| m.modified()).ok()
}

/// Beim Start anwenden und die Datei beobachten.
pub fn init(event_loop: &mut EventLoop<'static, Nocta>, state: &mut Nocta) {
    if env_overrides() {
        tracing::info!("XKB_DEFAULT_LAYOUT gesetzt – /etc/default/keyboard wird nicht beachtet");
        return;
    }
    if let Some(l) = read() {
        apply(state, &l);
    }
    let mut seen = mtime();
    let tick = Duration::from_secs(2);
    let r = event_loop.handle().insert_source(Timer::from_duration(tick), move |_, _, state: &mut Nocta| {
        let now = mtime();
        if now != seen {
            seen = now;
            if let Some(l) = read() {
                if current().as_ref() != Some(&l) {
                    apply(state, &l);
                }
            }
        }
        TimeoutAction::ToDuration(tick)
    });
    if let Err(e) = r {
        tracing::warn!("Tastaturbelegung wird nicht beobachtet: {e}");
    }
}
