//! Läuft der Wachhalter auf einem echten Vulkan-Treiber? In der CI ist das Mesas llvmpipe.

use std::process::{Command, Output, Stdio};
use std::time::Duration;

fn wach(name: &str, mode: &str) -> Output {
    let dir = std::env::temp_dir().join(format!("nocta-gpu-wach-{name}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("nocta")).unwrap();
    std::fs::write(dir.join("nocta/gpu-wach"), mode).unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_nocta-gpu-wach")).env("XDG_CONFIG_HOME", &dir).stderr(Stdio::piped()).spawn().unwrap();
    std::thread::sleep(Duration::from_secs(3));
    Command::new("kill").args(["-TERM", &child.id().to_string()]).stderr(Stdio::null()).status().unwrap();
    let out = child.wait_with_output().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    out
}

#[test]
fn keeps_submitting_until_stopped() {
    let have = std::fs::read_dir("/usr/share/vulkan/icd.d").is_ok_and(|d| d.count() > 0);
    if std::env::var_os("CI").is_none() && !have {
        eprintln!("übersprungen: kein Vulkan-Treiber");
        return;
    }
    let out = wach("an", "an");
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{text}");
    let jobs: u32 = text.split(" Aufgaben").next().and_then(|t| t.rsplit(' ').next()).and_then(|n| n.parse().ok()).expect(&text);
    assert!(jobs > 50, "{text}");
}

#[test]
fn does_nothing_without_rtx50_or_when_switched_off() {
    for mode in ["", "aus"] {
        let out = wach(if mode.is_empty() { "auto" } else { "aus" }, mode);
        let text = String::from_utf8_lossy(&out.stderr);
        assert!(!text.contains("läuft auf"), "{text}");
    }
}
