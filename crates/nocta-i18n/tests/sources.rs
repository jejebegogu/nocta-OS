//! Jeder übersetzbare Text im Quelltext hat eine englische Fassung (D-160).
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// Dateien mit Endung `ext` unter `dir`, ohne Tests
fn files(dir: &Path, ext: &[&str], out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
        let name = e.file_name().unwrap().to_string_lossy().to_string();
        if e.is_dir() && !["tests", "target", "build"].contains(&name.as_str()) {
            files(&e, ext, out);
        } else if ext.iter().any(|x| name.ends_with(x)) {
            out.push(e);
        }
    }
}

/// Literal ab dem Anführungszeichen lesen; zurück kommen Inhalt und Rest dahinter
fn literal(s: &str) -> Option<(String, &str)> {
    let mut out = String::new();
    let mut it = s.strip_prefix('"')?.char_indices();
    while let Some((i, c)) = it.next() {
        match c {
            '"' => return Some((out, &s[i + 2..])),
            '\\' => match it.next()?.1 {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'u' => {
                    let hex: String = it.by_ref().map(|(_, c)| c).skip(1).take_while(|c| *c != '}').collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                // Zeilenumbruch im Quelltext: er und die Einrückung danach zählen nicht
                '\n' => {
                    let rest = it.as_str();
                    let skip = rest.chars().take_while(|c| c.is_whitespace()).count();
                    for _ in 0..skip {
                        it.next();
                    }
                }
                c => out.push(c),
            },
            c => out.push(c),
        }
    }
    None
}

/// Literale in allen Aufrufen `call("…")`; C++ setzt aufeinanderfolgende Literale zusammen
fn calls(text: &str, call: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (i, _) in text.match_indices(call) {
        if text[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let mut rest = text[i + call.len()..].trim_start();
        let mut all = String::new();
        while let Some((t, r)) = literal(rest) {
            all.push_str(&t);
            rest = r.trim_start();
        }
        if !all.is_empty() {
            out.push(all);
        }
    }
    out
}

fn catalogs() -> BTreeMap<String, BTreeMap<String, String>> {
    ["apps", "shell", "system"]
        .iter()
        .map(|n| {
            let text = std::fs::read_to_string(root().join(format!("i18n/{n}.json"))).unwrap();
            (n.to_string(), serde_json::from_str(&text).unwrap_or_else(|e| panic!("i18n/{n}.json: {e}")))
        })
        .collect()
}

#[test]
fn every_text_has_an_english_version() {
    let known: BTreeSet<String> = catalogs().into_values().flat_map(BTreeMap::into_keys).collect();
    let mut list = Vec::new();
    for dir in ["apps", "shell", "crates"] {
        files(&root().join(dir), &[".qml", ".cpp", ".h", ".rs"], &mut list);
    }
    let mut missing = Vec::new();
    let mut found = 0;
    for f in list.iter().filter(|f| !f.starts_with(root().join("crates/nocta-i18n")) && !f.ends_with("shared/i18n.h")) {
        let text = std::fs::read_to_string(f).unwrap();
        for t in calls(&text, "qsTr(").into_iter().chain(calls(&text, "tr(")) {
            found += 1;
            if !known.contains(&t) {
                missing.push(format!("{}: {t:?}", f.strip_prefix(root()).unwrap().display()));
            }
        }
    }
    assert!(found > 1500, "nur {found} Texte gefunden, sucht der Test noch richtig?");
    assert!(missing.is_empty(), "ohne Eintrag in i18n/*.json:\n{}", missing.join("\n"));
}

/// Ein deutscher Text heißt überall gleich, und Platzhalter gehen nicht verloren
#[test]
fn catalogs_are_consistent() {
    let all = catalogs();
    let mut seen: BTreeMap<&str, (&str, &str)> = BTreeMap::new();
    let places = |t: &str| (1..=9).filter(|n| t.contains(&format!("%{n}"))).collect::<Vec<_>>();
    for (file, texts) in &all {
        for (de, en) in texts {
            assert!(!en.trim().is_empty(), "{file}.json: {de:?} ist leer");
            assert_eq!(places(de), places(en), "{file}.json: Platzhalter in {de:?}");
            if let Some((other, was)) = seen.insert(de, (file, en)) {
                assert_eq!(was, en, "{de:?} heißt in {other}.json anders als in {file}.json; dafür gibt es pick()");
            }
        }
    }
}

/// Sichtbare Texte in QML stehen nie ohne `qsTr()` da
#[test]
fn qml_texts_are_wrapped() {
    // Eigennamen, Vorgaben und Symbolnamen, in beiden Sprachen gleich
    const SAME: &[&str] =
        &["Nocta", "Umbra", "Deutsch", "English", "Bluetooth", "Touchpad", "Logitech", "Terminal", "Firefox", "Steam", "nocta", "keyboard"];
    let mut list = Vec::new();
    files(&root().join("apps"), &[".qml"], &mut list);
    files(&root().join("shell"), &[".qml"], &mut list);
    // Die Charakterbögen sind wie der Bogen selbst nur englisch (Ausnahme von D-160, D-234 und D-235)
    let english = root().join("apps/sheets");
    let mut bad = Vec::new();
    for f in list.iter().filter(|f| !f.starts_with(&english)) {
        let text = std::fs::read_to_string(f).unwrap();
        for (n, line) in text.lines().enumerate() {
            for p in ["text: \"", "title: \"", "subtitle: \"", "placeholderText: \"", "Accessible.name: \"", "label: \"", "help: \""] {
                let Some((t, _)) = line.find(p).and_then(|i| literal(&line[i + p.len() - 1..])) else { continue };
                let words = t.split(|c: char| !c.is_alphabetic()).any(|w| w.chars().count() > 2);
                if words && !t.starts_with('#') && !SAME.contains(&t.as_str()) {
                    bad.push(format!("{}:{}: {t:?}", f.strip_prefix(root()).unwrap().display(), n + 1));
                }
            }
        }
    }
    assert!(bad.is_empty(), "ohne qsTr():\n{}", bad.join("\n"));
}

/// Namen aus Tabellen, die QML und Shell erst beim Anzeigen übersetzen
#[test]
fn settings_pages_and_search_titles() {
    let json = std::fs::read_to_string(root().join("system/overlay/usr/share/nocta/settings-search.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    for e in v["entries"].as_array().unwrap() {
        for t in [e["page"].as_str(), e["title"].as_str()].into_iter().flatten() {
            assert!(nocta_i18n::english(t).is_some(), "{t:?} fehlt in i18n/*.json");
        }
    }
}
