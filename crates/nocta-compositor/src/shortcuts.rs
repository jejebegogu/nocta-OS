//! Eigene Tastenkürzel und umbelegte Nocta-Kürzel (D-085).
//!
//! Datei `$XDG_CONFIG_HOME/nocta/shortcuts.json` (schreibt Einstellungen → Tastenkürzel über
//! `nocta-ctl shortcuts save`):
//! ```json
//! {"custom": [{"keys": ["ctrl+g", "ctrl+h", "ctrl+g"], "action": "command", "arg": "foot"}],
//!  "builtin": {"terminal": ["ctrl+y"], "lock": []}}
//! ```
//! Ein Kürzel ist eine Folge von Schritten; ein Schritt ist Modifikatoren plus eine Taste
//! (Name des xkb-Keysyms ohne Umschalt-Ebene, klein). So geht auch Strg halten und g h g d …
//! tippen, eine Taste darf mehrfach vorkommen. Zwischen zwei Schritten höchstens [`STEP_GAP`].
//! Die letzte Taste eines erkannten Kürzels bekommt die App nicht; die Tasten davor gehen
//! weiter an die App (sonst könnte man in Apps nicht mehr tippen, sobald ein Kürzel mit
//! derselben Taste beginnt). Belegte Nocta-Kürzel unter `builtin` ersetzen die Vorgabe,
//! eine leere Liste schaltet sie ab.

use smithay::input::keyboard::{xkb, Keysym, ModifiersState};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

/// Längste Pause zwischen zwei Schritten einer Folge
pub const STEP_GAP: Duration = Duration::from_millis(2000);
/// So oft wird die Datei höchstens auf Änderungen geprüft
const RELOAD_EVERY: Duration = Duration::from_millis(500);

/// Nocta-Kürzel, die sich umbelegen lassen, mit ihrer Vorgabe
pub const BUILTINS: &[(&str, &str)] = &[
    ("launcher", "super+space"),
    ("close", "super+q"),
    ("files", "super+e"),
    ("desktop", "super+d"),
    ("clipboard", "super+v"),
    ("emoji", "super+period"),
    ("calculator", "super+c"),
    ("lock", "super+l"),
    ("screenshot-area", "super+shift+s"),
    ("project", "super+p"),
    ("minimize", "super+m"),
    ("restore", "super+shift+m"),
    ("terminal", "super+return"),
    ("tasks", "ctrl+shift+escape"),
];

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// Desktop-ID einer App
    App(String),
    /// Befehlszeile für `sh -c`
    Command(String),
    /// Bildschirmfoto (true = Bereich wählen)
    Screenshot(bool),
    /// `nocta-ctl set SCHLÜSSEL WERT`
    Setting(String),
    /// Nocta-Kürzel (ID aus [`BUILTINS`])
    Builtin(String),
}

#[derive(Debug, Clone)]
struct Entry {
    steps: Vec<String>,
    target: Target,
}

#[derive(Default)]
pub struct Shortcuts {
    entries: Vec<Entry>,
    /// Nocta-Kürzel, deren Vorgabe ersetzt oder abgeschaltet ist
    overridden: Vec<String>,
    progress: Vec<usize>,
    last_step: Option<Instant>,
    checked: Option<Instant>,
    mtime: Option<SystemTime>,
    path: Option<PathBuf>,
}

fn config_path() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .map(|d| d.join("nocta/shortcuts.json"))
}

/// Normalform eines Schritts: `super+ctrl+alt+shift+taste` (nur vorhandene Modifikatoren).
/// Versteht auch deutsche Namen (Strg, Umschalt, Win) und Großschreibung.
pub fn normalize_step(s: &str) -> Option<String> {
    let parts: Vec<String> = s.split('+').map(|p| p.trim().to_lowercase()).filter(|p| !p.is_empty()).collect();
    let (key, mods) = parts.split_last()?;
    let mut m = [false; 4];
    for p in mods {
        match p.as_str() {
            "super" | "win" | "logo" | "meta" => m[0] = true,
            "ctrl" | "strg" | "control" => m[1] = true,
            "alt" => m[2] = true,
            "shift" | "umschalt" => m[3] = true,
            _ => return None,
        }
    }
    let key = match key.as_str() {
        "enter" | "eingabe" => "return".to_string(),
        "leertaste" => "space".to_string(),
        "." => "period".to_string(),
        "," => "comma".to_string(),
        k => k.to_string(),
    };
    let mut out = String::new();
    for (on, name) in m.iter().zip(["super", "ctrl", "alt", "shift"]) {
        if *on {
            out.push_str(name);
            out.push('+');
        }
    }
    out.push_str(&key);
    Some(out)
}

/// Schritt aus dem aktuellen Tastendruck
pub fn step_of(mods: &ModifiersState, sym: Keysym) -> String {
    let name = xkb::keysym_get_name(sym).to_lowercase();
    let mut out = String::new();
    for (on, n) in [(mods.logo, "super"), (mods.ctrl, "ctrl"), (mods.alt, "alt"), (mods.shift, "shift")] {
        if on {
            out.push_str(n);
            out.push('+');
        }
    }
    out.push_str(&name);
    out
}

/// Reine Modifikatortaste (setzt keine Folge fort und bricht keine ab)
pub fn is_modifier(sym: Keysym) -> bool {
    use smithay::input::keyboard::keysyms as k;
    [
        k::KEY_Shift_L,
        k::KEY_Shift_R,
        k::KEY_Control_L,
        k::KEY_Control_R,
        k::KEY_Alt_L,
        k::KEY_Alt_R,
        k::KEY_Super_L,
        k::KEY_Super_R,
        k::KEY_Meta_L,
        k::KEY_Meta_R,
        k::KEY_ISO_Level3_Shift,
    ]
    .contains(&sym.raw())
}

fn parse(text: &str) -> (Vec<Entry>, Vec<String>) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else { return (Vec::new(), Vec::new()) };
    let steps = |k: &serde_json::Value| -> Option<Vec<String>> {
        let s: Option<Vec<String>> = k.as_array()?.iter().map(|x| x.as_str().and_then(normalize_step)).collect();
        s.filter(|s| !s.is_empty())
    };
    let mut entries = Vec::new();
    for e in v["custom"].as_array().into_iter().flatten() {
        let arg = e["arg"].as_str().unwrap_or("").to_string();
        let target = match e["action"].as_str().unwrap_or("") {
            "app" if !arg.is_empty() => Target::App(arg),
            "command" if !arg.trim().is_empty() => Target::Command(arg),
            "screenshot" => Target::Screenshot(false),
            "screenshot-area" => Target::Screenshot(true),
            "setting" if arg.split_whitespace().count() >= 2 => Target::Setting(arg),
            "builtin" if BUILTINS.iter().any(|(id, _)| *id == arg) => Target::Builtin(arg),
            _ => continue,
        };
        if let Some(s) = steps(&e["keys"]) {
            entries.push(Entry { steps: s, target });
        }
    }
    let mut overridden = Vec::new();
    if let Some(map) = v["builtin"].as_object() {
        for (id, keys) in map {
            if !BUILTINS.iter().any(|(b, _)| b == id) {
                continue;
            }
            overridden.push(id.clone());
            if let Some(s) = steps(keys) {
                entries.push(Entry { steps: s, target: Target::Builtin(id.clone()) });
            }
        }
    }
    (entries, overridden)
}

impl Shortcuts {
    /// Liest die Datei neu, wenn sie sich geändert hat (höchstens alle 500 ms geprüft).
    fn reload(&mut self, now: Instant) {
        if self.checked.is_some_and(|t| now.duration_since(t) < RELOAD_EVERY) {
            return;
        }
        self.checked = Some(now);
        if self.path.is_none() {
            self.path = config_path();
        }
        let Some(p) = &self.path else { return };
        let mtime = std::fs::metadata(p).and_then(|m| m.modified()).ok();
        if mtime == self.mtime {
            return;
        }
        self.mtime = mtime;
        let text = std::fs::read_to_string(p).unwrap_or_default();
        (self.entries, self.overridden) = parse(&text);
        self.progress = vec![0; self.entries.len()];
        self.last_step = None;
    }

    /// Ist die Vorgabe dieses Nocta-Kürzels ersetzt oder abgeschaltet?
    pub fn is_overridden(&mut self, id: &str) -> bool {
        self.reload(Instant::now());
        self.overridden.iter().any(|o| o == id)
    }

    /// Ein Tastendruck (keine reine Modifikatortaste). Gibt das Ziel zurück, wenn damit ein
    /// Kürzel vollständig ist; nur dann soll die Taste nicht an die App gehen.
    pub fn press(&mut self, step: &str) -> Option<Target> {
        let now = Instant::now();
        self.reload(now);
        self.feed(step, now)
    }

    fn feed(&mut self, step: &str, now: Instant) -> Option<Target> {
        if self.entries.is_empty() {
            return None;
        }
        if self.last_step.is_some_and(|t| now.duration_since(t) > STEP_GAP) {
            self.progress.iter_mut().for_each(|p| *p = 0);
        }
        self.last_step = Some(now);
        let mut hit = None;
        for (i, e) in self.entries.iter().enumerate() {
            let p = self.progress[i];
            self.progress[i] = if e.steps.get(p).is_some_and(|s| s == step) {
                p + 1
            } else if e.steps[0] == step {
                1
            } else {
                0
            };
            // Längstes fertiges Kürzel gewinnt (z. B. „ctrl+g ctrl+h“ vor „ctrl+h“)
            if self.progress[i] == e.steps.len() && hit.is_none_or(|(_, n)| e.steps.len() > n) {
                hit = Some((i, e.steps.len()));
            }
        }
        let (i, _) = hit?;
        self.progress.iter_mut().for_each(|p| *p = 0);
        Some(self.entries[i].target.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(json: &str) -> Shortcuts {
        let (entries, overridden) = parse(json);
        Shortcuts {
            progress: vec![0; entries.len()],
            entries,
            overridden,
            checked: Some(Instant::now() + Duration::from_secs(3600)),
            ..Default::default()
        }
    }

    #[test]
    fn normalizes_german_and_mixed_case() {
        assert_eq!(normalize_step("Strg+Umschalt+T").as_deref(), Some("ctrl+shift+t"));
        assert_eq!(normalize_step("shift+win+S").as_deref(), Some("super+shift+s"));
        assert_eq!(normalize_step("Strg+.").as_deref(), Some("ctrl+period"));
        assert_eq!(normalize_step("Hyper+x"), None);
    }

    #[test]
    fn long_sequence_with_repeated_key_fires_only_at_the_end() {
        let mut s = with(
            r#"{"custom":[{"keys":["ctrl+g","ctrl+h","ctrl+g","ctrl+d","ctrl+s","ctrl+e","ctrl+r"],"action":"command","arg":"foot"}]}"#,
        );
        let t = Instant::now();
        let seq = ["ctrl+g", "ctrl+h", "ctrl+g", "ctrl+d", "ctrl+s", "ctrl+e"];
        for k in seq {
            assert_eq!(s.feed(k, t), None);
        }
        assert_eq!(s.feed("ctrl+r", t), Some(Target::Command("foot".into())));
        // Neubeginn mitten drin: „g h g g h g d s e r“ – das zweite g startet neu
        for k in ["ctrl+g", "ctrl+h", "ctrl+g", "ctrl+g", "ctrl+h", "ctrl+g", "ctrl+d", "ctrl+s", "ctrl+e"] {
            assert_eq!(s.feed(k, t), None);
        }
        assert_eq!(s.feed("ctrl+r", t), Some(Target::Command("foot".into())));
    }

    #[test]
    fn pause_between_steps_resets() {
        let mut s = with(r#"{"custom":[{"keys":["ctrl+a","ctrl+b"],"action":"screenshot"}]}"#);
        let t = Instant::now();
        s.feed("ctrl+a", t);
        assert_eq!(s.feed("ctrl+b", t + STEP_GAP + Duration::from_millis(10)), None);
        s.feed("ctrl+a", t + Duration::from_secs(10));
        assert_eq!(s.feed("ctrl+b", t + Duration::from_secs(11)), Some(Target::Screenshot(false)));
    }

    #[test]
    fn builtins_can_be_rebound_or_disabled() {
        let mut s = with(r#"{"builtin":{"terminal":["Strg+Y"],"lock":[]}}"#);
        assert!(s.is_overridden("terminal") && s.is_overridden("lock") && !s.is_overridden("files"));
        assert_eq!(s.feed("ctrl+y", Instant::now()), Some(Target::Builtin("terminal".into())));
    }

    #[test]
    fn invalid_entries_are_skipped() {
        let s = with(
            r#"{"custom":[{"keys":[],"action":"command","arg":"x"},{"keys":["ctrl+x"],"action":"command","arg":"  "},{"keys":["ctrl+x"],"action":"setting","arg":"dnd"},{"keys":["ctrl+x"],"action":"app","arg":"firefox-esr"}]}"#,
        );
        assert_eq!(s.entries.len(), 1);
    }
}
