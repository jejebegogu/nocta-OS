//! Einstellungen → Tastenkürzel (D-085): Datei `~/.config/nocta/shortcuts.json` lesen,
//! prüfen und schreiben. Der Compositor (nocta-compositor/src/shortcuts.rs) liest dieselbe
//! Datei und erkennt die Kürzel; hier stehen Prüfung und Hinweise auf Überschneidungen.

use nocta_i18n::{tf, tr};
use serde_json::{json, Value};
use std::path::PathBuf;

/// Nocta-Kürzel mit Vorgabe und deutschem Namen (Reihenfolge wie in den Einstellungen)
pub const BUILTINS: &[(&str, &str, &str)] = &[
    ("launcher", "super+space", "Startmenü öffnen"),
    ("terminal", "super+return", "Terminal öffnen"),
    ("files", "super+e", "Dateien öffnen"),
    ("close", "super+q", "Fenster schließen"),
    ("minimize", "super+m", "Fenster minimieren"),
    ("restore", "super+shift+m", "Minimierte Fenster zurückholen"),
    ("desktop", "super+d", "Schreibtisch zeigen"),
    ("clipboard", "super+v", "Zwischenablage-Verlauf"),
    ("emoji", "super+period", "Emoji"),
    ("calculator", "super+c", "Taschenrechner in der Insel"),
    ("screenshot-area", "super+shift+s", "Bildschirmfoto eines Bereichs"),
    ("project", "super+p", "Bildschirme umschalten"),
    ("lock", "super+l", "Sperren"),
    ("tasks", "ctrl+shift+escape", "Aufgabenverwaltung öffnen"),
];

/// Kürzel, die viele Programme selbst nutzen: Belegen geht, aber mit Hinweis
const APP_KEYS: &[(&str, &str)] = &[
    ("ctrl+a", "Alles auswählen"),
    ("ctrl+c", "Kopieren"),
    ("ctrl+v", "Einfügen"),
    ("ctrl+x", "Ausschneiden"),
    ("ctrl+z", "Rückgängig"),
    ("ctrl+y", "Wiederholen"),
    ("ctrl+shift+z", "Wiederholen"),
    ("ctrl+s", "Speichern"),
    ("ctrl+o", "Öffnen"),
    ("ctrl+n", "Neu"),
    ("ctrl+p", "Drucken"),
    ("ctrl+f", "Suchen"),
    ("ctrl+t", "Neuer Tab"),
    ("ctrl+w", "Tab schließen"),
    ("ctrl+r", "Neu laden"),
    ("ctrl+l", "Adressleiste"),
    ("ctrl+q", "Programm beenden"),
    ("alt+f4", "Fenster schließen"),
    ("ctrl+tab", "Nächster Tab"),
];

fn path() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .map(|d| d.join("nocta/shortcuts.json"))
}

/// Normalform wie im Compositor: `super+ctrl+alt+shift+taste`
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
        "enter" | "eingabe" => "return",
        "leertaste" => "space",
        "." => "period",
        "," => "comma",
        k => k,
    };
    if key.is_empty() || key.contains(char::is_whitespace) {
        return None;
    }
    let mut out = String::new();
    for (on, name) in m.iter().zip(["super", "ctrl", "alt", "shift"]) {
        if *on {
            out.push_str(name);
            out.push('+');
        }
    }
    out.push_str(key);
    Some(out)
}

fn steps(v: &Value) -> Result<Vec<String>, String> {
    let arr = v.as_array().ok_or(tr("Tasten fehlen"))?;
    arr.iter().map(|x| x.as_str().and_then(normalize_step).ok_or_else(|| tf!("Unbekannte Taste: {x}", "Unknown key: {x}"))).collect()
}

/// Hinweis zu einer Tastenfolge: Überschneidung mit Programmen oder anderen Kürzeln
fn hint(keys: &[String], others: &[(String, Vec<String>)]) -> Option<String> {
    for (label, o) in others {
        if o == keys {
            return Some(tf!("Schon belegt: {label}", "Already assigned: {label}"));
        }
    }
    if let Some((_, what)) = APP_KEYS.iter().find(|(k, _)| keys.first().is_some_and(|f| f == k)) {
        let what = tr(what);
        return Some(if keys.len() == 1 {
            tf!(
                "Viele Programme nutzen das für „{what}“; dort geht es dann nicht mehr.",
                "Many programs use this for “{what}”; it will stop working there."
            )
        } else {
            tf!(
                "Der erste Schritt ist in vielen Programmen „{what}“ und wird dort auch ausgelöst.",
                "In many programs the first step is “{what}” and will also trigger there."
            )
        });
    }
    None
}

/// Liest die Datei: `{"ok":true,"custom":[…],"builtin":[{id,name,default,keys,changed,hint}]}`
pub fn state_json() -> String {
    let v: Value = path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(json!({}));
    // Alle aktiven Folgen mit Namen, für Doppelbelegungen
    let mut active: Vec<(String, Vec<String>)> = Vec::new();
    let mut builtins = Vec::new();
    for (id, def, name) in BUILTINS {
        let name = tr(name);
        let over = v["builtin"].get(*id);
        let keys: Vec<String> = match over {
            Some(k) => steps(k).unwrap_or_default(),
            None => vec![def.to_string()],
        };
        if !keys.is_empty() {
            active.push((name.to_string(), keys.clone()));
        }
        builtins.push((id, def, name, keys, over.is_some()));
    }
    let custom: Vec<Value> = v["custom"].as_array().cloned().unwrap_or_default();
    for c in &custom {
        if let Ok(k) = steps(&c["keys"]) {
            active.push((describe(c), k));
        }
    }
    let others_of = |keys: &[String], me: &str| -> Option<String> {
        let rest: Vec<(String, Vec<String>)> = active.iter().filter(|(l, _)| l != me).cloned().collect();
        hint(keys, &rest)
    };
    let b: Vec<Value> = builtins
        .into_iter()
        .map(|(id, def, name, keys, changed)| {
            json!({"id": id, "name": name, "default": def, "keys": keys, "changed": changed, "hint": others_of(&keys, name)})
        })
        .collect();
    let c: Vec<Value> = custom
        .iter()
        .map(|e| {
            let keys = steps(&e["keys"]).unwrap_or_default();
            json!({"keys": keys, "action": e["action"], "arg": e["arg"], "hint": others_of(&keys, &describe(e))})
        })
        .collect();
    json!({"ok": true, "custom": c, "builtin": b}).to_string()
}

fn describe(e: &Value) -> String {
    let arg = e["arg"].as_str().unwrap_or("");
    match e["action"].as_str().unwrap_or("") {
        "app" => tf!("App {arg}", "App {arg}"),
        "command" => tf!("Befehl {arg}", "Command {arg}"),
        "screenshot" => tr("Bildschirmfoto").into(),
        "screenshot-area" => tr("Bildschirmfoto eines Bereichs").into(),
        "setting" => tf!("Einstellung {arg}", "Setting {arg}"),
        "builtin" => BUILTINS.iter().find(|(id, _, _)| *id == arg).map(|b| tr(b.2).to_string()).unwrap_or_default(),
        _ => String::new(),
    }
}

/// Prüft und schreibt die ganze Datei (`{"custom":[…],"builtin":{id:[…]}}`).
pub fn save(text: &str) -> Result<(), String> {
    let v: Value = serde_json::from_str(text).map_err(|e| tf!("Kein gültiges JSON: {e}", "Not valid JSON: {e}"))?;
    let mut custom = Vec::new();
    for e in v["custom"].as_array().into_iter().flatten() {
        let keys = steps(&e["keys"])?;
        if keys.is_empty() {
            return Err(tr("Ein Kürzel hat keine Tasten.").into());
        }
        let action = e["action"].as_str().unwrap_or("");
        let arg = e["arg"].as_str().unwrap_or("").trim().to_string();
        match action {
            "screenshot" | "screenshot-area" => {}
            "app" | "command" if !arg.is_empty() => {}
            "setting" if arg.split_whitespace().count() >= 2 => {}
            "builtin" if BUILTINS.iter().any(|(id, _, _)| *id == arg) => {}
            "app" => return Err(tr("Bitte eine App wählen.").into()),
            "command" => return Err(tr("Bitte einen Befehl eingeben.").into()),
            "setting" => return Err(tr("Einstellung als „Schlüssel Wert“ angeben, z. B. „dnd on“.").into()),
            _ => return Err(tf!("Unbekannte Aktion: {action}", "Unknown action: {action}")),
        }
        custom.push(json!({"keys": keys, "action": action, "arg": arg}));
    }
    let mut builtin = serde_json::Map::new();
    if let Some(m) = v["builtin"].as_object() {
        for (id, keys) in m {
            if !BUILTINS.iter().any(|(b, _, _)| b == id) {
                return Err(tf!("Unbekanntes Nocta-Kürzel: {id}", "Unknown Nocta shortcut: {id}"));
            }
            builtin.insert(id.clone(), json!(steps(keys)?));
        }
    }
    let p = path().ok_or(tr("Kein Konfigurationsordner"))?;
    std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&json!({"custom": custom, "builtin": builtin})).unwrap())
        .map_err(|e| e.to_string())?;
    std::fs::rename(tmp, p).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_for_app_keys_and_double_use() {
        assert!(hint(&["ctrl+y".into()], &[]).unwrap().contains("Wiederholen"));
        assert!(hint(&["ctrl+g".into(), "ctrl+h".into()], &[]).is_none());
        let others = vec![("Dateien öffnen".to_string(), vec!["super+e".to_string()])];
        assert_eq!(hint(&["super+e".into()], &others).unwrap(), "Schon belegt: Dateien öffnen");
    }

    #[test]
    fn normalizes_like_the_compositor() {
        assert_eq!(normalize_step("Strg+Y").as_deref(), Some("ctrl+y"));
        assert_eq!(normalize_step("Umschalt+Super+Enter").as_deref(), Some("super+shift+return"));
        assert_eq!(normalize_step("Strg+zwei worte"), None);
    }
}
