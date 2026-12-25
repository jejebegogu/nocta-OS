//! Auswahllisten im Starter (D-053): Zwischenablage-Verlauf (Super+V) und Emoji (Super+.).
//!
//! Beide nutzen die Launcher-Fläche. Emoji werden als [`App`]-Zeilen dargestellt, der Verlauf hat
//! eine eigene Liste (clipboard.rs, clipview.rs, D-136). Einfügen muss man selbst mit Strg+V, weil
//! Nocta (noch) keine Tasten in fremde Fenster tippt.

use crate::desktop::App;
use nocta_i18n::tr;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    Apps,
    Clipboard,
    Emoji,
}

impl Mode {
    pub fn from_args(args: &[String]) -> Mode {
        if args.iter().any(|a| a == "--zwischenablage") {
            Mode::Clipboard
        } else if args.iter().any(|a| a == "--emoji") {
            Mode::Emoji
        } else {
            Mode::Apps
        }
    }

    pub fn placeholder(self) -> &'static str {
        match self {
            Mode::Apps => tr("Apps durchsuchen"),
            Mode::Clipboard => tr("Zwischenablage durchsuchen"),
            Mode::Emoji => tr("Emoji suchen"),
        }
    }
}

fn entry(id: String, name: String, keywords: Vec<String>) -> App {
    App { id, name, icon: String::new(), exec: String::new(), wm_class: None, no_display: false, keywords }
}

/// Häufige Emoji mit deutschen Suchwörtern (Name zuerst).
const EMOJI: &[(&str, &str)] = &[
    ("😀", "grinsen lachen freude"),
    ("😂", "tränen lachen lol"),
    ("🤣", "kringeln lachen boden"),
    ("😊", "lächeln froh"),
    ("😍", "verliebt herzaugen"),
    ("🥰", "verliebt herzen lieb"),
    ("😘", "kuss"),
    ("😎", "cool sonnenbrille"),
    ("🤔", "nachdenken hmm"),
    ("😅", "schwitzen erleichtert"),
    ("😉", "zwinkern"),
    ("🙃", "kopfüber ironie"),
    ("😇", "engel unschuldig"),
    ("🥲", "lächeln träne"),
    ("😭", "weinen heulen"),
    ("😢", "traurig träne"),
    ("😡", "wütend sauer"),
    ("🤬", "fluchen wut"),
    ("😱", "schreien schock"),
    ("😳", "rot verlegen"),
    ("🥺", "bitte flehen"),
    ("😴", "schlafen müde"),
    ("🤒", "krank fieber"),
    ("🤧", "niesen erkältet krank"),
    ("🤮", "kotzen übel"),
    ("🤯", "kopf explodiert"),
    ("🥳", "party feiern"),
    ("😏", "grinsen frech"),
    ("🙄", "augenrollen genervt"),
    ("😬", "grimasse peinlich"),
    ("🤗", "umarmen"),
    ("🤫", "psst leise"),
    ("🤡", "clown"),
    ("💀", "totenkopf tot lachen"),
    ("👻", "geist"),
    ("💩", "kacke"),
    ("👍", "daumen hoch gut ok"),
    ("👎", "daumen runter schlecht"),
    ("👏", "klatschen applaus"),
    ("🙏", "bitte danke beten"),
    ("👋", "winken hallo tschüss"),
    ("🤝", "handschlag deal"),
    ("✌️", "frieden victory"),
    ("🤞", "daumen drücken glück"),
    ("💪", "stark muskel"),
    ("👀", "augen gucken"),
    ("💅", "nagellack gurl slay"),
    ("🫶", "herzhände liebe"),
    ("❤️", "herz rot liebe"),
    ("🧡", "herz orange"),
    ("💛", "herz gelb"),
    ("💚", "herz grün"),
    ("💙", "herz blau"),
    ("💜", "herz lila"),
    ("🖤", "herz schwarz"),
    ("🤍", "herz weiß"),
    ("💔", "gebrochenes herz"),
    ("💕", "zwei herzen"),
    ("✨", "glitzer funkeln"),
    ("🔥", "feuer heiß"),
    ("⭐", "stern"),
    ("🌈", "regenbogen"),
    ("☀️", "sonne"),
    ("🌙", "mond nacht"),
    ("⚡", "blitz"),
    ("❄️", "schnee kalt"),
    ("🎉", "konfetti party feiern"),
    ("🎂", "kuchen geburtstag"),
    ("🎁", "geschenk"),
    ("🎄", "weihnachtsbaum weihnachten"),
    ("🎅", "weihnachtsmann"),
    ("🍵", "tee"),
    ("☕", "kaffee"),
    ("🍕", "pizza"),
    ("🍔", "burger"),
    ("🍟", "pommes"),
    ("🍣", "sushi"),
    ("🍺", "bier"),
    ("🍷", "wein"),
    ("🥂", "anstoßen sekt"),
    ("🍫", "schokolade"),
    ("🍪", "keks"),
    ("🍎", "apfel"),
    ("🐱", "katze"),
    ("🐶", "hund"),
    ("🦊", "fuchs"),
    ("🐸", "frosch"),
    ("🦄", "einhorn"),
    ("🐧", "pinguin linux"),
    ("🎮", "spielen gaming controller"),
    ("💻", "laptop computer"),
    ("🖥️", "bildschirm computer"),
    ("⌨️", "tastatur"),
    ("📱", "handy"),
    ("🎧", "kopfhörer musik"),
    ("🎵", "musik note"),
    ("📷", "kamera foto"),
    ("📁", "ordner"),
    ("📄", "dokument"),
    ("✅", "erledigt haken ja"),
    ("❌", "kreuz nein falsch"),
    ("⚠️", "warnung achtung"),
    ("❓", "frage"),
    ("❗", "ausrufezeichen"),
    ("💯", "hundert perfekt"),
    ("🆗", "ok"),
    ("➡️", "pfeil rechts"),
    ("⬅️", "pfeil links"),
    ("⬆️", "pfeil hoch"),
    ("⬇️", "pfeil runter"),
    ("🚀", "rakete start"),
    ("🏠", "haus zuhause"),
    ("🚗", "auto"),
    ("✈️", "flugzeug reise"),
    ("⏰", "wecker zeit"),
    ("💰", "geld"),
    ("🔒", "schloss sicher"),
    ("🔑", "schlüssel"),
    ("💡", "idee glühbirne"),
    ("📌", "pin anheften"),
    ("🗑️", "papierkorb müll"),
];

/// Emoji-Liste; ohne zeichenbare Schrift für ein Emoji fällt es weg (sonst stünde ein leerer Kasten da).
pub fn emoji_entries() -> Vec<App> {
    emoji_entries_where(|e| e.chars().next().is_some_and(crate::text::renders))
}

/// Emoji-Einträge, die `keep` besteht (Tests ohne Schriftfilter: CI hat keine Symbola).
fn emoji_entries_where(keep: impl Fn(&str) -> bool) -> Vec<App> {
    EMOJI
        .iter()
        .filter(|(e, _)| keep(e))
        .map(|(e, k)| {
            // Gefunden wird jedes Emoji auf Deutsch und auf Englisch
            let words = k.split(' ').chain(nocta_i18n::english(k).unwrap_or("").split(' ')).filter(|w| !w.is_empty());
            entry(e.to_string(), tr(k).to_string(), words.map(str::to_string).collect())
        })
        .collect()
}

/// Kachel mit dem Emoji groß in der Mitte (statt eines App-Symbols).
pub fn emoji_icon(e: &str, size: u32) -> tiny_skia::Pixmap {
    let t = nocta_design::tokens();
    let mut pm = tiny_skia::Pixmap::new(size, size).unwrap();
    let f = size as f32;
    if let Some(r) = crate::icons::rounded(1.0, 1.0, f - 2.0, f - 2.0, f * 0.22) {
        let mut p = tiny_skia::Paint::default();
        p.anti_alias = true;
        let c = t.color("state-hover");
        p.set_color(tiny_skia::Color::from_rgba8(c.r, c.g, c.b, c.a));
        pm.fill_path(&r, &p, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), None);
    }
    let px = f * 0.62;
    let w = crate::text::measure(e, px, crate::text::Weight::Medium);
    crate::text::draw(&mut pm, e, px, crate::text::Weight::Medium, (f - w) / 2.0, f / 2.0, t.color("text-primary"));
    pm
}

/// Suche, die die Reihenfolge behält (Verlauf: neueste zuerst; Emoji: wie in der Liste).
/// Treffer mit passendem Wortanfang kommen vor Treffern mitten im Wort.
pub fn search_ordered<'a>(items: &'a [App], query: &str) -> Vec<&'a App> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return items.iter().collect();
    }
    let prefix =
        |a: &App| a.keywords.iter().any(|k| k.starts_with(&q)) || a.name.to_lowercase().split_whitespace().any(|w| w.starts_with(&q));
    let mut hits: Vec<&App> = items.iter().filter(|a| prefix(a)).collect();
    hits.extend(items.iter().filter(|a| !prefix(a) && a.name.to_lowercase().contains(&q)));
    hits
}

/// Gewählten Eintrag in die Zwischenablage legen.
pub fn choose(mode: Mode, item: &App) -> std::io::Result<()> {
    use std::process::Command;
    match mode {
        Mode::Emoji => {
            Command::new("wl-copy").arg(&item.id).status()?;
        }
        // Der Verlauf legt selbst ab (clipboard::copy), Apps startet das Startmenü
        Mode::Clipboard | Mode::Apps => {}
    }
    copied();
    Ok(())
}

/// Mitteilung nach dem Ablegen
pub fn copied() {
    use std::process::{Command, Stdio};
    let _ = Command::new("notify-send")
        .args(["-a", "Nocta", "-t", "2500", tr("In die Zwischenablage kopiert"), tr("Mit Strg+V einfügen")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

pub fn load(mode: Mode) -> Vec<App> {
    match mode {
        Mode::Clipboard => Vec::new(), // clipboard.rs
        Mode::Emoji => emoji_entries(),
        Mode::Apps => {
            // Apps plus einzelne Einstellungen (D-097): „lautstärke“ findet auch Ton → Lautstärke
            let mut apps = crate::desktop::load_all();
            if let Ok(json) = std::fs::read_to_string(crate::launcher::SETTINGS_SEARCH) {
                apps.extend(crate::launcher::settings_entries(&json));
            }
            apps
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_search_by_german_word_keeps_order() {
        let e = emoji_entries_where(|_| true);
        let hits = search_ordered(&e, "herz");
        assert!(hits.len() > 5);
        assert!(hits[0].keywords.iter().any(|k| k.starts_with("herz")), "Wortanfang zuerst");
        assert_eq!(search_ordered(&e, "tee")[0].id, "🍵");
        assert_eq!(search_ordered(&e, "").len(), e.len());
    }

    #[test]
    fn modes_from_args() {
        assert_eq!(Mode::from_args(&["--emoji".into()]), Mode::Emoji);
        assert_eq!(Mode::from_args(&["--zwischenablage".into()]), Mode::Clipboard);
        assert_eq!(Mode::from_args(&[]), Mode::Apps);
    }
}
