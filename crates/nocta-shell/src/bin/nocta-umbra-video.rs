//! nocta-umbra-video: Brücke zwischen der Erweiterung Umbra-Video und dem Compositor (D-198).
//!
//! Umbra startet das Programm, solange ein Video schwebt, dessen Seite Qualitätsstufen kennt (Native Messaging:
//! je Nachricht vier Byte Länge, dann JSON). Die Stufen gehen an den Compositor, der das Zahnrad zeichnet; was man
//! dort wählt, kommt als Datagramm zurück und geht als `{"id": …}` an die Erweiterung.
//!
//! Auf demselben Weg meldet Umbra, wie stark eine Seite vergrößert ist: `{"zoom": 125}` (D-201).

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::os::unix::net::UnixDatagram;

/// So lang darf eine Nachricht der Erweiterung höchstens sein
const MAX: usize = 64 * 1024;

fn read_message(input: &mut impl Read) -> Option<Value> {
    let mut len = [0; 4];
    input.read_exact(&mut len).ok()?;
    let len = u32::from_ne_bytes(len) as usize;
    if len > MAX {
        return None;
    }
    let mut data = vec![0; len];
    input.read_exact(&mut data).ok()?;
    serde_json::from_slice(&data).ok()
}

fn write_message(out: &mut impl Write, message: &Value) -> std::io::Result<()> {
    let data = message.to_string();
    out.write_all(&(data.len() as u32).to_ne_bytes())?;
    out.write_all(data.as_bytes())?;
    out.flush()
}

fn main() {
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") else { return };
    let path = std::path::Path::new(&dir).join(format!("nocta-umbra-video-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let Ok(choices) = UnixDatagram::bind(&path) else { return };
    std::thread::spawn(move || {
        let mut buf = [0; 128];
        while let Ok(n) = choices.recv(&mut buf) {
            let id = String::from_utf8_lossy(&buf[..n]);
            if write_message(&mut std::io::stdout(), &json!({ "id": id })).is_err() {
                break;
            }
        }
    });
    let mut quality = false;
    let mut input = std::io::stdin().lock();
    while let Some(m) = read_message(&mut input) {
        if m["zoom"].is_number() {
            nocta_shell::ipc(&json!({"cmd": "zoom", "app": "umbra", "percent": m["zoom"]}));
        } else {
            quality = true;
            nocta_shell::ipc(&json!({"cmd": "video_quality", "levels": m["levels"], "current": m["current"], "reply": path}));
        }
    }
    // Umbra hat das Video zurückgeholt oder ist zu
    if quality {
        nocta_shell::ipc(&json!({"cmd": "video_quality", "levels": []}));
    }
    let _ = std::fs::remove_file(&path);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_the_round_trip_and_bad_lengths_end_it() {
        let mut wire = Vec::new();
        let m = json!({"levels": [{"id": "hd1080", "label": "1080p"}], "current": "hd1080"});
        write_message(&mut wire, &m).unwrap();
        assert_eq!(read_message(&mut wire.as_slice()), Some(m));
        assert_eq!(read_message(&mut u32::MAX.to_ne_bytes().as_slice()), None);
        assert_eq!(read_message(&mut [9, 0].as_slice()), None);
    }
}
