//! Einstellungen des Startmenüs. Sie stehen als Text in der EFI-Variablen `NoctaBootConfig`
//! (geschrieben von nocta-sysconf), eine Zeile je Schlüssel. Unbekanntes oder Kaputtes wird
//! übergangen, damit eine beschädigte Variable nie den Start verhindert.
use alloc::{format, string::String, string::ToString, vec::Vec};

/// Hersteller-GUID der Nocta-Variablen
pub const VENDOR: &str = "6e6f6374-612d-4f53-8b6f-6f746d656e75";
/// Hersteller-GUID der Variablen von systemd-boot
pub const LOADER_VENDOR: &str = "4a67b082-0a4c-41cf-b6c7-440b29bb8c4f";
pub const VAR_CONFIG: &str = "NoctaBootConfig";
/// Liste der gefundenen Systeme für die Einstellungen (flüchtig, je Start neu): „id\ttitel“
pub const VAR_ENTRIES: &str = "NoctaBootEntries";
/// Kennung des zuletzt gestarteten Systems (nur bei Standard „zuletzt gestartet“)
pub const VAR_LAST: &str = "NoctaBootLast";
/// Startversuch läuft bzw. gescheitert (Notausgang zum einfachen Menü)
pub const VAR_TRY: &str = "NoctaBootTry";

pub const DEFAULT_ID: &str = "nocta.conf";
pub const WINDOWS_ID: &str = "auto-windows";
pub const LAST_ID: &str = "@last";
pub const TIMEOUT_MIN: u32 = 1;
pub const TIMEOUT_MAX: u32 = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Nach Ablauf der Zeit startet das Standardsystem
    Timer,
    /// Kein Timer: warten, bis jemand auswählt
    Wait,
    /// Menü überspringen, eine Taste beim Einschalten zeigt es
    Direct,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Timer => "timer",
            Mode::Wait => "wait",
            Mode::Direct => "direct",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub mode: Mode,
    pub timeout: u32,
    pub default: String,
    pub animations: bool,
    /// false: nur das einfache Textmenü von systemd-boot
    pub graphical: bool,
    /// Kennungen, die nicht als Kachel erscheinen (nur, was `hideable` erlaubt)
    pub hidden: Vec<String>,
    /// Texte auf Englisch statt Deutsch; nocta-sysconf hält das gleich mit der Systemsprache
    pub english: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            mode: Mode::Timer,
            timeout: 5,
            default: DEFAULT_ID.to_string(),
            animations: true,
            graphical: true,
            hidden: Vec::new(),
            english: false,
        }
    }
}

/// Kennungen kommen aus Dateinamen; erlaubt ist nur, was dort üblich ist
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 100 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.+@".contains(&b))
}

/// Ausblendbar sind nur andere Systeme. Nocta (samt sicherem Modus) und das Windows der eigenen
/// Platte bleiben immer erreichbar.
pub fn hideable(id: &str) -> bool {
    valid_id(id) && !id.starts_with("nocta") && id != WINDOWS_ID && id != LAST_ID
}

/// Kommagetrennte Kennungen, ohne Unerlaubtes und Doppeltes
pub fn parse_hidden(v: &str) -> Vec<String> {
    let mut out: Vec<String> = v.split(',').map(str::trim).filter(|i| hideable(i)).map(String::from).collect();
    out.sort();
    out.dedup();
    out
}

impl Config {
    pub fn parse(text: &str) -> Config {
        let mut c = Config::default();
        for (k, v) in text.lines().filter_map(|l| l.split_once('=')) {
            let v = v.trim();
            match k.trim() {
                "mode" => match v {
                    "timer" => c.mode = Mode::Timer,
                    "wait" => c.mode = Mode::Wait,
                    "direct" => c.mode = Mode::Direct,
                    _ => {}
                },
                "timeout" => {
                    if let Ok(n) = v.parse::<u32>() {
                        c.timeout = n.clamp(TIMEOUT_MIN, TIMEOUT_MAX);
                    }
                }
                "default" if valid_id(v) => c.default = v.to_string(),
                "animations" => c.animations = v != "0",
                "graphical" => c.graphical = v != "0",
                "lang" => c.english = v == "en",
                "hide" => c.hidden = parse_hidden(v),
                _ => {}
            }
        }
        c
    }

    pub fn format(&self) -> String {
        format!(
            "mode={}\ntimeout={}\ndefault={}\nanimations={}\ngraphical={}\nhide={}\nlang={}\n",
            self.mode.name(),
            self.timeout,
            self.default,
            self.animations as u8,
            self.graphical as u8,
            self.hidden.join(","),
            if self.english { "en" } else { "de" }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let hidden = alloc::vec!["efi-garuda".into()];
        let c = Config {
            mode: Mode::Wait,
            timeout: 12,
            default: WINDOWS_ID.into(),
            animations: false,
            graphical: false,
            hidden,
            english: true,
        };
        assert_eq!(Config::parse(&c.format()), c);
    }

    #[test]
    fn nocta_and_windows_stay() {
        let c = Config::parse("hide=efi-garuda,nocta.conf,auto-windows,nocta-safe.conf,../x,efi-garuda, auto-windows-2");
        assert_eq!(c.hidden, ["auto-windows-2", "efi-garuda"]);
    }

    #[test]
    fn garbage_falls_back() {
        assert_eq!(Config::parse(""), Config::default());
        assert_eq!(Config::parse("mode=quatsch\ntimeout=x\ndefault=../böse\n\0\0=\nfoo"), Config::default());
        assert_eq!(Config::parse("timeout=0").timeout, 1);
        assert_eq!(Config::parse("timeout=9999").timeout, 120);
    }
}
