//! Optik-Einstellungen des Benutzers aus `~/.config/nocta/look` (Einstellungen → Aussehen):
//! `grain=0…100` – Körnung des Mattglases in Prozent von [`MAX_GRAIN`] (ohne Datei gilt die
//! Vorgabe `window.grain` aus den Tokens, „fast keine“). Der Hintergrund
//! behält eine kaum sichtbare Restkörnung (Dithering), sonst entstehen Farbringe in den
//! Verläufen (Vergleich 2026-12-24).
//!
//! Für den Browser (D-145) eigene Zeilen: `browser_glass=0…100` (wie klar Tabs und Adressleiste
//! sind, 0 = deckend), `browser_grain=on|off`, `browser_tint=none|lagoon|coral|sun`,
//! `browser_tabs=floating|attached`.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

/// Stärkste Körnung des Reglers (8-Bit-Stufen; so war Nocta bis 2026-12-24 eingestellt)
pub const MAX_GRAIN: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// 0…1 des Reglers (Anteil von MAX_GRAIN)
    pub grain: f32,
    /// Tabs und Adressleiste des Browsers: 0 = deckend, 1 = ganz klares Glas
    pub browser_glass: f32,
    /// Körnung im Fensterglas des Browsers
    pub browser_grain: bool,
    pub browser_tint: Tint,
    /// Aktiver Tab schwebt als Pille, statt an der Adressleiste zu hängen
    pub browser_floating: bool,
}

/// Farbstich im Glas des Browserfensters (Leuchtfarben aus den Tokens)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tint {
    None,
    Lagoon,
    Coral,
    Sun,
}

impl Tint {
    pub fn id(self) -> &'static str {
        match self {
            Tint::None => "none",
            Tint::Lagoon => "lagoon",
            Tint::Coral => "coral",
            Tint::Sun => "sun",
        }
    }
    pub fn from_id(s: &str) -> Option<Tint> {
        [Tint::None, Tint::Lagoon, Tint::Coral, Tint::Sun].into_iter().find(|t| t.id() == s)
    }
    /// Name der Leuchtfarbe in den Tokens
    pub fn token(self) -> Option<&'static str> {
        match self {
            Tint::None => None,
            Tint::Lagoon => Some("glow-lagoon"),
            Tint::Coral => Some("glow-coral"),
            Tint::Sun => Some("glow-sun"),
        }
    }
}

impl Default for Look {
    fn default() -> Self {
        Look {
            grain: (crate::tokens().window.grain / MAX_GRAIN).clamp(0.0, 1.0),
            browser_glass: 1.0,
            browser_grain: true,
            browser_tint: Tint::None,
            browser_floating: true,
        }
    }
}

impl Look {
    pub fn parse(src: &str) -> Look {
        let mut l = Look::default();
        for line in src.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            let percent = v.parse::<f32>().ok().filter(|p| p.is_finite()).map(|p| (p / 100.0).clamp(0.0, 1.0));
            match k.trim() {
                "grain" => l.grain = percent.unwrap_or(l.grain),
                "browser_glass" => l.browser_glass = percent.unwrap_or(l.browser_glass),
                "browser_grain" => l.browser_grain = v != "off",
                "browser_tabs" => l.browser_floating = v != "attached",
                "browser_tint" => l.browser_tint = Tint::from_id(v).unwrap_or(l.browser_tint),
                _ => {}
            }
        }
        l
    }
    pub fn to_file(&self) -> String {
        format!(
            "# Optik in Nocta (Einstellungen → Aussehen und Browser)\ngrain={}\nbrowser_glass={}\nbrowser_grain={}\nbrowser_tint={}\nbrowser_tabs={}\n",
            (self.grain * 100.0).round() as i32,
            (self.browser_glass * 100.0).round() as i32,
            if self.browser_grain { "on" } else { "off" },
            self.browser_tint.id(),
            if self.browser_floating { "floating" } else { "attached" }
        )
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
        let all = Look { grain: 0.25, browser_glass: 0.6, browser_grain: false, browser_tint: Tint::Coral, browser_floating: false };
        assert_eq!(Look::parse(&all.to_file()), all);
        assert!(Look::parse("grain=40").browser_grain, "alte Datei: Browser wie Vorgabe");
    }
}
