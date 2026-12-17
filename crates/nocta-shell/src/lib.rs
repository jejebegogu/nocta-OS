//! Nocta-Shell: gemeinsame Bausteine der Shell-Flächen (Systemleiste, später Dock, Launcher).
//!
//! Die Shell zeichnet **nur Inhalt** (Text, Symbole) auf transparentem Grund. Das Glas darunter
//! (Blur, Brechung, Körnung, Lichtkante, Schatten) liefert der Compositor für jede
//! Layer-Surface mit Namensraum `nocta-…` – so sehen Fenster und Shell aus einem Guss aus
//! (D-015).

pub mod bar;
pub mod text;

/// Fokussiertes Fenster über die Compositor-IPC (`NOCTA_IPC`). `None`, wenn es keinen
/// Socket gibt oder kein Fenster fokussiert ist.
pub fn focused_title(ipc: &std::path::Path) -> Option<String> {
    use std::io::{BufRead, BufReader, Write};
    let mut s = std::os::unix::net::UnixStream::connect(ipc).ok()?;
    s.set_read_timeout(Some(std::time::Duration::from_millis(500))).ok()?;
    writeln!(s, r#"{{"cmd":"windows"}}"#).ok()?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).ok()?;
    let v: serde_json::Value = serde_json::from_str(&line).ok()?;
    v["windows"]
        .as_array()?
        .iter()
        .find(|w| w["focused"].as_bool() == Some(true) && w["minimized"].as_bool() != Some(true))
        .and_then(|w| w["title"].as_str().map(str::to_string))
}
