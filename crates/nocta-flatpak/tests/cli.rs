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

/// Azahar bekommt nach der Installation Vulkan, aber nur mit NVIDIA-Treiber und ohne eigene Einstellungen (D-167)
#[test]
fn azahar_gets_vulkan_on_nvidia_once() {
    let home = std::env::temp_dir().join(format!("nocta-azahar-{}", std::process::id()));
    let ini = home.join(".var/app/org.azahar_emu.Azahar/config/azahar-emu/qt-config.ini");
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let nvidia = home.join("version");
    let install = || {
        let o = Command::new(env!("CARGO_BIN_EXE_nocta-flatpak"))
            .args(["--json", "install", "org.azahar_emu.Azahar"])
            .env("HOME", &home)
            .env("NOCTA_FLATPAK_BIN", concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fake-flatpak"))
            .env("NOCTA_APP_DEFAULTS", concat!(env!("CARGO_MANIFEST_DIR"), "/../../system/overlay/usr/lib/nocta/app-defaults"))
            .env("NOCTA_NVIDIA_PROC", &nvidia)
            .output()
            .unwrap();
        assert!(o.status.success());
    };
    install();
    assert!(!ini.exists(), "ohne NVIDIA bleibt Azahar, wie es ist");
    std::fs::write(&nvidia, "").unwrap();
    install();
    assert_eq!(std::fs::read_to_string(&ini).unwrap(), "[Renderer]\ngraphics_api\\default=false\ngraphics_api=2\n");
    std::fs::write(&ini, "eigene").unwrap();
    install();
    assert_eq!(std::fs::read_to_string(&ini).unwrap(), "eigene", "vorhandene Einstellungen bleiben");
    let _ = std::fs::remove_dir_all(&home);
}
