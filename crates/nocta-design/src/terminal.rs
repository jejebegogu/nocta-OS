//! Einstellungen des Nocta-Terminals aus `~/.config/nocta/terminal` (Einstellungen → Terminal,
//! D-197): `tabs=open|folded` (Tab-Leiste beim Öffnen), `font=8…40`, und je geänderter Aktion
//! `key.copy=ctrl+shift+c,ctrl+c` (leer = aus); `aliases=added` merkt sich die mitgelieferten Aliase. Das Terminal liest die Datei, nocta-ctl schreibt sie.
//! Eine Taste heißt wie bei den Nocta-Kürzeln: `super+ctrl+alt+shift+name` mit xkb-Name.

use std::collections::BTreeMap;
use std::path::PathBuf;

pub const FONT: f32 = 15.0;
pub const FONT_MIN: f32 = 8.0;
pub const FONT_MAX: f32 = 40.0;

/// Aktionen: Kennung, Vorgabe-Tasten, deutscher Name (Reihenfolge wie in den Einstellungen)
pub const ACTIONS: &[(&str, &[&str], &str)] = &[
    ("copy", &["ctrl+c", "ctrl+shift+c"], "Kopieren"),
    ("paste", &["ctrl+v", "ctrl+shift+v"], "Einfügen"),
    ("new-tab", &["ctrl+shift+t"], "Neuer Tab"),
    ("close-tab", &["ctrl+shift+w"], "Tab schließen"),
    ("next-tab", &["ctrl+next"], "Nächster Tab"),
    ("prev-tab", &["ctrl+prior"], "Voriger Tab"),
    ("toggle-tabs", &["ctrl+shift+b"], "Tab-Leiste ein- und ausklappen"),
    ("bigger", &["ctrl+plus"], "Schrift größer"),
    ("smaller", &["ctrl+minus"], "Schrift kleiner"),
    ("reset-font", &["ctrl+0"], "Schrift zurücksetzen"),
    ("scroll-up", &["shift+prior"], "Verlauf nach oben"),
    ("scroll-down", &["shift+next"], "Verlauf nach unten"),
    ("settings", &["ctrl+comma"], "Terminal-Einstellungen öffnen"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    /// Tab-Leiste beim Öffnen eines Fensters ausgeklappt
    pub tabs_open: bool,
    /// Schriftgröße in logischen Pixeln
    pub font: f32,
    /// Nur vom Benutzer geänderte Aktionen
    pub keys: BTreeMap<String, Vec<String>>,
    /// Die mitgelieferten Aliase wurden schon einmal eingetragen; Gelöschtes bleibt dann gelöscht
    pub aliases_added: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { tabs_open: true, font: FONT, keys: BTreeMap::new(), aliases_added: false }
    }
}

impl Prefs {
    pub fn parse(src: &str) -> Prefs {
        let mut p = Prefs::default();
        for line in src.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "tabs" => p.tabs_open = v != "folded",
                "aliases" => p.aliases_added = v == "added",
                "font" => {
                    if let Some(f) = v.parse::<f32>().ok().filter(|f| f.is_finite()) {
                        p.font = f.clamp(FONT_MIN, FONT_MAX);
                    }
                }
                _ => {
                    let Some(id) = k.strip_prefix("key.").filter(|id| ACTIONS.iter().any(|a| a.0 == *id)) else { continue };
                    let keys = v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                    p.keys.insert(id.into(), keys);
                }
            }
        }
        p
    }

    pub fn to_file(&self) -> String {
        let mut s = format!(
            "# Nocta-Terminal (Einstellungen → Terminal)\ntabs={}\nfont={}\n",
            if self.tabs_open { "open" } else { "folded" },
            self.font
        );
        if self.aliases_added {
            s.push_str("aliases=added\n");
        }
        for (id, keys) in &self.keys {
            s.push_str(&format!("key.{id}={}\n", keys.join(",")));
        }
        s
    }

    pub fn keys_of(&self, id: &str) -> Vec<String> {
        match self.keys.get(id) {
            Some(k) => k.clone(),
            None => ACTIONS.iter().find(|a| a.0 == id).map(|a| a.1.iter().map(|k| k.to_string()).collect()).unwrap_or_default(),
        }
    }

    /// Aktion zu einer Taste. Selbst Belegtes gewinnt gegen Vorgaben anderer Aktionen.
    pub fn action(&self, step: &str) -> Option<&'static str> {
        let own = ACTIONS.iter().find(|a| self.keys.get(a.0).is_some_and(|k| k.iter().any(|k| k == step)));
        own.or_else(|| ACTIONS.iter().find(|a| !self.keys.contains_key(a.0) && a.1.contains(&step))).map(|a| a.0)
    }
}

pub fn path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("nocta/terminal"))
}

pub fn load() -> Prefs {
    path().and_then(|p| std::fs::read_to_string(p).ok()).map(|s| Prefs::parse(&s)).unwrap_or_default()
}

pub fn save(prefs: &Prefs) -> std::io::Result<()> {
    let p = path().ok_or_else(|| std::io::Error::other("kein HOME"))?;
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(p, prefs.to_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_round_trip_and_bad_values() {
        let p = Prefs::parse("tabs=folded\nfont=18\naliases=added\nkey.copy=ctrl+c\nkey.paste=\nkey.unsinn=ctrl+x\n");
        assert!(!p.tabs_open && p.aliases_added);
        assert_eq!(p.keys_of("copy"), ["ctrl+c"]);
        assert!(p.keys_of("paste").is_empty(), "leer heißt aus");
        assert_eq!(p.keys.len(), 2);
        assert_eq!(Prefs::parse(&p.to_file()), p);
        assert_eq!(Prefs::parse("font=NaN").font, FONT);
        assert_eq!(Prefs::parse("font=900").font, FONT_MAX);
        assert!(Prefs::parse("").tabs_open, "ab Werk ausgeklappt");
    }

    #[test]
    fn own_keys_win_over_defaults() {
        let d = Prefs::default();
        assert_eq!(d.action("ctrl+c"), Some("copy"));
        assert_eq!(d.action("ctrl+shift+c"), Some("copy"));
        assert_eq!(d.action("ctrl+d"), None);
        let p = Prefs::parse("key.new-tab=ctrl+c\nkey.paste=\n");
        assert_eq!(p.action("ctrl+c"), Some("new-tab"));
        assert_eq!(p.action("ctrl+shift+t"), None, "alte Taste ist frei");
        assert_eq!(p.action("ctrl+v"), None);
    }
}
