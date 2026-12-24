//! nocta-flatpak gegen ein Ersatz-flatpak: JSON-Ausgabe wie nocta-winget.

use std::process::Command;

fn run(args: &[&str]) -> (bool, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_nocta-flatpak"))
        .args(args)
        .env("NOCTA_FLATPAK_BIN", concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fake-flatpak"))
        .output()
        .unwrap();
    (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned())
}

#[test]
fn search_show_install() {
    let (ok, out) = run(&["--json", "search", "spotify"]);
    assert!(ok);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v[0]["id"], "com.spotify.Client");

    let (ok, out) = run(&["--json", "show", "com.spotify.Client"]);
    assert!(ok);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["size"], 190_500_000);
    assert_eq!(v["installed"], false);

    let (ok, out) = run(&["--json", "install", "com.spotify.Client"]);
    assert!(ok);
    let last: serde_json::Value = serde_json::from_str(out.lines().last().unwrap()).unwrap();
    assert_eq!(last["stage"], "done");
    assert_eq!(last["exec"], "flatpak run com.spotify.Client");
    assert!(last.get("desktop").is_some(), "Feld desktop (null, solange nichts exportiert ist)");
    assert!(out.lines().count() >= 4);

    let (ok, out) = run(&["--json", "uninstall", "com.spotify.Client"]);
    assert!(ok, "{out}");
    let last: serde_json::Value = serde_json::from_str(out.lines().last().unwrap()).unwrap();
    assert_eq!(last["stage"], "done");

    let (ok, out) = run(&["--json", "install", "kaputt"]);
    assert!(!ok);
    assert!(out.contains("Nothing matches"), "{out}");
}
