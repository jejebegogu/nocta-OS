//! Liste der geprüften Programme (D-189): vollständig, eindeutig, still installierbar.

use nocta_winget::{choose, installed, verified};
use std::collections::HashSet;

#[test]
fn liste_ist_vollstaendig() {
    let apps = verified::apps().unwrap();
    assert!(!apps.is_empty());
    let mut ids = HashSet::new();
    for a in &apps {
        let m = &a.manifest;
        assert!(ids.insert(m.id.to_lowercase()), "{} steht doppelt in der Liste", m.id);
        let i = choose(m).unwrap_or_else(|e| panic!("{}: {e}", m.id));
        assert!(i.url.starts_with("https://"), "{}: {}", m.id, i.url);
        // Feste Version statt „latest“: Die Prüfsumme passt nur zu genau dieser Datei
        assert!(i.url.contains(&m.version) || i.url.contains(&m.version.replace('.', "")), "{}: Version fehlt in {}", m.id, i.url);
        assert!(i.sha256.len() == 64 && i.sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)), "{}", m.id);
        assert!(a.size > 0 && m.homepage.as_ref().unwrap().starts_with("https://"), "{}", m.id);
        let d: Vec<_> = a.date.split('-').collect();
        assert!(d.len() == 3 && a.date.len() == 10, "{}: {}", m.id, a.date);
    }
}

#[test]
fn unvollstaendiger_eintrag_wird_benannt() {
    let e = verified::parse("- id: a.b\n  kind: inno\n  url: https://x/y.exe\n").unwrap_err();
    assert!(e.contains("a.b") && e.contains("sha256"), "{e}");
}

#[test]
fn suche_und_installationsstand() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("verified-{}", std::process::id()));
    let store = installed::Store { dir: dir.clone() };
    let hits = verified::list(Some("7-zip"), &store).unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].1.is_none());
    let m = &hits[0].0.manifest;
    let r = installed::Record {
        id: m.id.clone(),
        name: "7-Zip".into(),
        version: "1.0".into(),
        kind: "nullsoft".into(),
        key: None,
        desktop: None,
    };
    store.save(&r).unwrap();
    let hits = verified::list(Some("7-zip"), &store).unwrap();
    let v = verified::to_json(&hits[0].0, hits[0].1.as_ref());
    assert_eq!((v["installed"].as_bool(), v["installed_version"].as_str()), (Some(true), Some("1.0")));
    assert!(verified::list(Some("gibt es nicht"), &store).unwrap().is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}
