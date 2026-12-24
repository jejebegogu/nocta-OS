//! Nocta-Shell: gemeinsame Bausteine der Shell-Flächen (Systemleiste, später Dock, Launcher).
//!
//! Die Shell zeichnet **nur Inhalt** (Text, Symbole) auf transparentem Grund. Das Glas darunter
//! (Blur, Brechung, Körnung, Lichtkante, Schatten) liefert der Compositor für jede
//! Layer-Surface mit Namensraum `nocta-…` – so sehen Fenster und Shell aus einem Guss aus
//! (D-015).

pub mod account;
pub mod apps;
pub mod audio;
pub mod bar;
pub mod brand;
pub mod control;
pub mod desktop;
pub mod dock;
pub mod greetd;
pub mod icons;
pub mod launcher;
pub mod lock;
pub mod logi;
pub mod menu;
pub mod mpris;
pub mod network;
pub mod notify;
pub mod pam;
pub mod picker;
pub mod shortcuts;
pub mod sounds;
pub mod sysinfo;
pub mod text;
pub mod tray;
pub mod updates;

/// Eine IPC-Anfrage an den Compositor (`NOCTA_IPC`); `None`, wenn er nicht erreichbar ist.
pub fn ipc(req: &serde_json::Value) -> Option<serde_json::Value> {
    ipc_timeout(req, 500)
}

/// Wie [`ipc`], mit eigener Wartezeit (z. B. für Befehle, nach denen der Compositor alles neu
/// rastert, wie das Ändern der Skalierung).
pub fn ipc_timeout(req: &serde_json::Value, millis: u64) -> Option<serde_json::Value> {
    use std::io::{BufRead, BufReader, Write};
    let path = std::env::var_os("NOCTA_IPC")?;
    let mut s = std::os::unix::net::UnixStream::connect(path).ok()?;
    s.set_read_timeout(Some(std::time::Duration::from_millis(millis))).ok()?;
    writeln!(s, "{req}").ok()?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}

/// Alle Fenster (inkl. minimierter) laut Compositor.
pub fn windows() -> Vec<serde_json::Value> {
    ipc(&serde_json::json!({"cmd": "windows"})).and_then(|v| v["windows"].as_array().cloned()).unwrap_or_default()
}

/// Titel des fokussierten, sichtbaren Fensters.
pub fn focused_title() -> Option<String> {
    windows()
        .iter()
        .find(|w| w["focused"].as_bool() == Some(true) && w["minimized"].as_bool() != Some(true))
        .and_then(|w| w["title"].as_str().map(str::to_string))
}
