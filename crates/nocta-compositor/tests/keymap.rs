//! Tastaturbelegung aus /etc/default/keyboard: beim Start gelesen, Änderungen gelten im Betrieb.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn ipc(sock: &std::path::Path, req: &str) -> serde_json::Value {
    let mut s = UnixStream::connect(sock).unwrap();
    writeln!(s, "{req}").unwrap();
    let mut line = String::new();
    BufReader::new(&s).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}

#[test]
fn keyboard_layout_follows_file() {
    let runtime = std::env::temp_dir().join(format!("nocta-test-keymap-{}", std::process::id()));
    std::fs::create_dir_all(&runtime).unwrap();
    let kb = runtime.join("keyboard");
    std::fs::write(&kb, "XKBMODEL=\"pc105\"\nXKBLAYOUT=\"de\"\nXKBVARIANT=\"\"\n").unwrap();
    let sock = runtime.join("ipc.sock");
    let mut child = Command::new(env!("CARGO_BIN_EXE_nocta-compositor"))
        .args(["--backend", "headless", "--size", "640x480", "--socket", "nocta-keymap", "--ipc"])
        .arg(&sock)
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("NOCTA_KEYBOARD_FILE", &kb)
        .env_remove("XKB_DEFAULT_LAYOUT")
        .env("RUST_LOG", "warn")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();

    let layout = || ipc(&sock, r#"{"cmd":"keymap"}"#)["layout"].clone();
    assert_eq!(layout(), "de");

    // Feststelltaste (evdev 58) und Num (69) schalten ihr Lämpchen an und wieder aus
    let leds = |code: u32| {
        assert_eq!(ipc(&sock, &format!(r#"{{"cmd":"key","code":{code}}}"#))["ok"], true);
        let l = ipc(&sock, r#"{"cmd":"leds"}"#);
        (l["caps"].as_bool().unwrap(), l["num"].as_bool().unwrap())
    };
    assert_eq!(leds(58), (true, false));
    assert_eq!(leds(69), (true, true));
    assert_eq!(leds(58), (false, true));
    assert_eq!(leds(69), (false, false));

    // Änderung im Betrieb (wie nocta-sysconf set input.keyboard_layout fr)
    std::thread::sleep(Duration::from_millis(1100)); // andere Änderungszeit erzwingen
    std::fs::write(&kb, "XKBMODEL=\"pc105\"\nXKBLAYOUT=\"fr\"\nXKBVARIANT=\"\"\n").unwrap();
    let deadline = Instant::now() + Duration::from_secs(8);
    while layout() != "fr" {
        assert!(Instant::now() < deadline, "Belegung wurde nicht neu geladen");
        std::thread::sleep(Duration::from_millis(200));
    }
    // Ungültige Belegung: alte bleibt aktiv
    std::thread::sleep(Duration::from_millis(1100));
    std::fs::write(&kb, "XKBLAYOUT=\"gibtsnicht\"\n").unwrap();
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(layout(), "fr");

    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&runtime);
}
