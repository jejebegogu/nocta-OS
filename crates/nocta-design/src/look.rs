//! Optik-Einstellungen des Benutzers aus `~/.config/nocta/look` (Einstellungen → Anzeige):
//! `grain=0…100` – Körnung des Mattglases in Prozent von [`MAX_GRAIN`] (ohne Datei gilt die
//! Vorgabe `window.grain` aus den Tokens, „fast keine“). Der Hintergrund
//! behält eine kaum sichtbare Restkörnung (Dithering), sonst entstehen Farbringe in den
//! Verläufen (Vergleich 2026-12-24).

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

/// Stärkste Körnung des Reglers (8-Bit-Stufen; so war Nocta bis 2026-12-24 eingestellt)
pub const MAX_GRAIN: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// 0…1 des Reglers (Anteil von MAX_GRAIN)
    pub grain: f32,
}

impl Default for Look {
    fn default() -> Self {
        Look { grain: (crate::tokens().window.grain / MAX_GRAIN).clamp(0.0, 1.0) }
    }
}

impl Look {
    pub fn parse(src: &str) -> Look {
        let mut l = Look::default();
        for line in src.lines() {
            if let Some(v) = line.trim().strip_prefix("grain=") {
                if let Ok(p) = v.trim().parse::<f32>() {
                    l.grain = (p / 100.0).clamp(0.0, 1.0);
                }
            }
        }
        l
    }
    pub fn to_file(&self) -> String {
        format!("# Optik in Nocta (Einstellungen → Anzeige)\ngrain={}\n", (self.grain * 100.0).round() as i32)
    }
    /// Körnung des Glases in 8-Bit-Stufen
    pub fn window_grain(&self) -> f32 {
        MAX_GRAIN * self.grain
    }
    /// Dithering des Hintergrunds: nie ganz aus (Farbringe)
    pub fn dither(&self) -> f32 {
        (0.6 + 0.9 * self.grain).min(1.5)
    }
}

pub fn path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("nocta/look"))
}

/// Aktuelle Einstellungen; Datei höchstens einmal pro Sekunde geprüft (Änderungsdatum)
pub fn look() -> Look {
    type Cache = Option<(Instant, Option<SystemTime>, Look)>;
    static C: Mutex<Cache> = Mutex::new(None);
    let mut c = C.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    if let Some((t, _, l)) = c.as_ref() {
        if now.duration_since(*t) < Duration::from_secs(1) {
            return *l;
        }
    }
    let p = path();
    let mtime = p.as_ref().and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok());
    let l = match c.as_ref() {
        Some((_, old, l)) if *old == mtime => *l,
        _ => p.and_then(|p| std::fs::read_to_string(p).ok()).map(|s| Look::parse(&s)).unwrap_or_default(),
    };
    *c = Some((now, mtime, l));
    l
}

pub fn save(l: &Look) -> std::io::Result<()> {
    let p = path().ok_or_else(|| std::io::Error::other("kein HOME"))?;
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(p, l.to_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_percent_and_keeps_some_dither() {
        assert_eq!(Look::parse("grain=40").grain, 0.4);
        assert_eq!(Look::parse("grain=250").grain, 1.0);
        assert!((Look::parse("").window_grain() - crate::tokens().window.grain).abs() < 1e-4);
        let off = Look::parse("grain=0");
        assert_eq!(off.window_grain(), 0.0);
        assert!(off.dither() >= 0.5, "Hintergrund braucht Restkörnung gegen Farbringe");
        assert_eq!(Look::parse(&Look { grain: 0.25 }.to_file()).grain, 0.25);
    }
}
