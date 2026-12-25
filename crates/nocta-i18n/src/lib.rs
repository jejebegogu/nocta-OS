//! Übersetzung der Nocta-Oberfläche (D-160).
//!
//! Der Quelltext ist Deutsch. Fester Text steht als `tr("…")` im Code und mit seiner englischen
//! Fassung in `i18n/shell.json`; Text mit Werten steht mit beiden Fassungen direkt im Code:
//! `tf!("{n} Fenster", "{n} windows")`. So prüft der Compiler, dass die Werte in beiden passen.
//!
//! Sprachregel (gleich in `apps/shared/i18n.h`): Deutsch bei „de…“, sonst Englisch. Ohne
//! brauchbare Umgebung (Anmeldung, root-Dienste) zählt `/etc/default/locale`, zuletzt Deutsch.

use std::collections::HashMap;
use std::sync::OnceLock;

const CATALOGS: [&str; 3] =
    [include_str!("../../../i18n/apps.json"), include_str!("../../../i18n/shell.json"), include_str!("../../../i18n/system.json")];

/// Übersetzt Text mit Werten: `tf!(deutsch, englisch, argumente…)`, beide wie bei `format!`.
#[macro_export]
macro_rules! tf {
    ($de:literal, $en:literal $(, $($arg:tt)*)?) => {
        if $crate::german() { format!($de $(, $($arg)*)?) } else { format!($en $(, $($arg)*)?) }
    };
}

/// Locale-Name aus Umgebung und `/etc/default/locale` („C“ und „POSIX“ zählen nicht)
fn locale_from(env: impl Fn(&str) -> Option<String>, file: Option<&str>) -> String {
    let real = |v: &String| !v.is_empty() && v != "C" && v != "POSIX" && !v.starts_with("C.");
    ["NOCTA_LANG", "LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|k| env(k).filter(real))
        .or_else(|| {
            let line = file?.lines().find_map(|l| l.trim().strip_prefix("LANG="))?;
            Some(line.trim_matches(['"', '\'']).to_string()).filter(real)
        })
        .unwrap_or_else(|| "de_DE.UTF-8".into())
}

/// Locale der Oberfläche, z. B. `en_US.UTF-8`
pub fn locale() -> &'static str {
    static L: OnceLock<String> = OnceLock::new();
    L.get_or_init(|| locale_from(|k| std::env::var(k).ok(), std::fs::read_to_string("/etc/default/locale").ok().as_deref()))
}

/// Sprachkürzel für `Name[de]` in Desktop-Dateien, z. B. `de`
pub fn lang() -> &'static str {
    locale().split(['_', '.', '@']).next().unwrap_or("")
}

/// Oberfläche auf Deutsch? Sonst Englisch.
pub fn german() -> bool {
    is_german(locale())
}

/// Zeigt Nocta bei diesem Locale Deutsch?
pub fn is_german(locale: &str) -> bool {
    locale.starts_with("de")
}

fn catalog() -> &'static HashMap<String, String> {
    static C: OnceLock<HashMap<String, String>> = OnceLock::new();
    C.get_or_init(|| CATALOGS.iter().flat_map(|c| serde_json::from_str::<HashMap<String, String>>(c).unwrap_or_default()).collect())
}

/// Englische Fassung, falls vorhanden (unabhängig von der eingestellten Sprache)
pub fn english(de: &str) -> Option<&'static str> {
    catalog().get(de).map(String::as_str)
}

/// Text in der Sprache der Oberfläche; Unbekanntes bleibt, wie es ist.
pub fn tr(de: &str) -> &str {
    if german() {
        return de;
    }
    english(de).unwrap_or(de)
}

/// Für Wörter, die je nach Stelle anders heißen („Weiter“: „Next“ oder „Continue“)
pub fn pick<'a>(de: &'a str, en: &'a str) -> &'a str {
    if german() {
        de
    } else {
        en
    }
}

/// Dezimalzeichen der Oberfläche: aus „1.5“ wird auf Deutsch „1,5“
pub fn decimal(n: String) -> String {
    if german() {
        n.replace('.', ",")
    } else {
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_choice() {
        let env = |pairs: &'static [(&str, &str)]| move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        assert_eq!(locale_from(env(&[("LANG", "en_US.UTF-8")]), None), "en_US.UTF-8");
        assert_eq!(locale_from(env(&[("LC_ALL", "C.UTF-8"), ("LANG", "en_GB.UTF-8")]), None), "en_GB.UTF-8");
        // Anmeldung und root-Dienste laufen ohne LANG
        assert_eq!(locale_from(env(&[]), Some("LANG=\"en_US.UTF-8\"\n")), "en_US.UTF-8");
        assert_eq!(locale_from(env(&[("LANG", "C")]), None), "de_DE.UTF-8");
    }
}
