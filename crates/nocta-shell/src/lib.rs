//! Nocta-Shell: gemeinsame Bausteine der Shell-Flächen (Systemleiste, später Dock, Launcher).
//!
//! Die Shell zeichnet **nur Inhalt** (Text, Symbole) auf transparentem Grund. Das Glas darunter
//! (Blur, Brechung, Körnung, Lichtkante, Schatten) liefert der Compositor für jede
//! Layer-Surface mit Namensraum `nocta-…` – so sehen Fenster und Shell aus einem Guss aus
//! (D-015).

pub mod account;
pub mod agenda;
pub mod apps;
pub mod audio;
pub mod bar;
pub mod bar_edit;
pub mod bluetooth;
pub mod bolt;
pub mod brand;
pub mod browser_search;
pub mod build_vm;
pub mod calc;
pub mod canvas;
pub mod clipboard;
pub mod clipview;
pub mod control;
pub mod deskfiles;
pub mod desktop;
pub mod devices;
pub mod dock;
pub mod dock_edit;
pub mod dock_preview;
pub mod dock_widgets;
pub mod gpu;
pub mod greetd;
pub mod heat;
pub mod icons;
pub mod island;
pub mod launcher;
pub mod levels;
pub mod live;
pub mod lock;
pub mod logi;
pub mod menu;
pub mod mpris;
pub mod network;
pub mod notify;
pub mod pages;
pub mod pam;
pub mod picker;
pub mod player;
pub mod power;
pub mod report;
pub mod reveal;
pub mod savedirs;
pub mod sheet;
pub mod shortcuts;
pub mod shot;
pub mod shotfile;
pub mod sounds;
pub mod start;
pub mod stream_app;
pub mod sysinfo;
pub mod terminal;
pub mod text;
pub mod timers;
pub mod tool;
pub mod tray;
pub mod updates;
pub mod wallpaper;
pub mod weather;
pub mod widevine;
pub mod widgets;
pub mod wifi;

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

fn socket(of: &str) -> Option<std::path::PathBuf> {
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into());
    let name = display.rsplit('/').next().unwrap_or("wayland-0").to_string();
    std::env::var_os("XDG_RUNTIME_DIR").map(|d| std::path::Path::new(&d).join(format!("nocta-{of}-{name}.sock")))
}

/// Befehls-Socket der Leiste dieser Sitzung (`nocta-ctl island …`)
pub fn panel_socket() -> Option<std::path::PathBuf> {
    socket("panel")
}

/// Socket des Docks: Das Startmenü nennt darüber seinen Bildschirm und hält die Verbindung, solange
/// es offen ist. So lange klappt das Dock aus (auch wenn das Menü abstürzt, endet es von selbst).
pub fn dock_socket() -> Option<std::path::PathBuf> {
    socket("dock")
}

/// Dock zum Startmenü auf `screen` ausklappen, bis die Verbindung wegfällt
pub fn unfold_dock(screen: &str) -> Option<std::os::unix::net::UnixStream> {
    use std::io::Write;
    let mut s = std::os::unix::net::UnixStream::connect(dock_socket()?).ok()?;
    writeln!(s, "{screen}").ok()?;
    Some(s)
}

/// Befehl an die Leiste: Seite der Insel auf- oder zuklappen; `false`, wenn sie nicht läuft
pub fn island_command(page: &str) -> bool {
    use std::io::Write;
    panel_socket().and_then(|p| std::os::unix::net::UnixStream::connect(p).ok()).is_some_and(|mut s| writeln!(s, "{page}").is_ok())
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

/// Datei in einem Zug ersetzen, damit andere Nocta-Prozesse nie eine halbe Datei lesen.
pub fn write_atomic(path: &std::path::Path, data: &str) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, data)?;
    std::fs::rename(tmp, path)
}

/// Ordner für Einstellungen (`~/.config/nocta`)
pub fn config_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".config")))
        .map(|d| d.join("nocta"))
}
