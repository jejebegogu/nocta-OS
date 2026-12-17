//! Greeter-Modus: `--exit-with-command` beendet den Compositor mit dem Exitcode des Befehls.

use std::process::Command;
use std::time::{Duration, Instant};

#[test]
fn compositor_exits_with_command() {
    let rt = tempfile_dir();
    let start = Instant::now();
    let st = Command::new(env!("CARGO_BIN_EXE_nocta-compositor"))
        .args(["--backend", "headless", "--exit-with-command", "-c", "test -n \"$WAYLAND_DISPLAY\" && exit 3"])
        .env("XDG_RUNTIME_DIR", &rt)
        .status()
        .unwrap();
    assert_eq!(st.code(), Some(3), "Befehl sah WAYLAND_DISPLAY nicht oder Exitcode fehlt");
    assert!(start.elapsed() < Duration::from_secs(10));
    let _ = std::fs::remove_dir_all(rt);
}

fn tempfile_dir() -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("nocta-exitcmd-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::set_permissions(&d, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    d
}
