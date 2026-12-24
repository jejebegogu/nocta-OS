//! Startmenü auf der Super-Taste (D-130): echter `nocta-launcher` gegen den headless-Compositor.
//! Geprüft werden Antippen, sofort Lostippen, der eingestellte Ort und dass Super als Teil von
//! Kürzeln, Ziehen nichts öffnet.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

const SUPER: u64 = 125;
const CTRL: u64 = 29;
const ENTER: u64 = 28;

struct Setup {
    compositor: Child,
    runtime: PathBuf,
}
impl Drop for Setup {
    fn drop(&mut self) {
        let _ = self.compositor.kill();
        let _ = self.compositor.wait();
        let _ = std::fs::remove_dir_all(&self.runtime);
    }
}

impl Setup {
    /// `None`, wenn `nocta-launcher` nicht gebaut ist (nur `-p nocta-compositor` getestet).
    fn new(name: &str) -> Option<Setup> {
        let server = PathBuf::from(env!("CARGO_BIN_EXE_nocta-compositor"));
        let dir = server.parent().unwrap().to_path_buf();
        if !dir.join("nocta-launcher").exists() {
            assert!(std::env::var_os("CI").is_none(), "nocta-launcher fehlt neben {}", server.display());
            eprintln!("übersprungen: erst `cargo build -p nocta-shell` ausführen");
            return None;
        }
        let runtime = std::env::temp_dir().join(format!("nocta-start-{name}-{}", std::process::id()));
        std::fs::create_dir_all(runtime.join("nocta")).unwrap();
        std::fs::create_dir_all(runtime.join("applications")).unwrap();
        // Eigene App: „fir“ findet nur sie, ihr Start hinterlässt eine Datei
        let app = format!("[Desktop Entry]\nType=Application\nName=Firlefanz\nExec=touch {}\n", runtime.join("gestartet").display());
        std::fs::write(runtime.join("applications/firlefanz.desktop"), app).unwrap();
        let path =
            std::env::join_paths(std::iter::once(dir).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()))).unwrap();
        let mut compositor = Command::new(&server)
            .args(["--backend", "headless", "--size", "1280x800", "--socket", "wl", "--ipc"])
            .arg(runtime.join("ipc.sock"))
            .env("PATH", path)
            .env("XDG_RUNTIME_DIR", &runtime)
            .env("XDG_CONFIG_HOME", &runtime)
            .env("XDG_DATA_HOME", &runtime)
            .env("XDG_DATA_DIRS", &runtime)
            .env("HOME", &runtime)
            .env("RUST_LOG", "warn")
            .env("NOCTA_XWAYLAND", "0")
            .stdout(Stdio::piped())
            .spawn()
            .expect("Compositor startet");
        let mut line = String::new();
        BufReader::new(compositor.stdout.take().unwrap()).read_line(&mut line).unwrap();
        assert!(line.starts_with("WAYLAND_DISPLAY="), "unerwartete Ausgabe: {line}");
        Some(Setup { compositor, runtime })
    }

    fn ipc(&self, req: Value) -> Value {
        let mut s = UnixStream::connect(self.runtime.join("ipc.sock")).expect("IPC-Verbindung");
        writeln!(s, "{req}").unwrap();
        let mut line = String::new();
        BufReader::new(&s).read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn tap(&self, code: u64) {
        assert_eq!(self.ipc(json!({"cmd": "key", "code": code}))["ok"], true);
    }
    fn hold(&self, code: u64, state: &str) {
        assert_eq!(self.ipc(json!({"cmd": "key", "code": code, "state": state}))["ok"], true);
    }

    /// Fläche des Startmenüs (x, y, Breite, Höhe), solange es offen ist
    fn menu(&self) -> Option<(i64, i64, i64, i64)> {
        let r = self.ipc(json!({"cmd": "layers"}));
        let l = r["layers"].as_array().unwrap().iter().find(|l| l["namespace"] == "nocta-launcher")?;
        let n = |k: &str| l[k].as_i64().unwrap();
        Some((n("x"), n("y"), n("width"), n("height"))).filter(|m| m.2 > 0)
    }

    fn wait(&self, what: &str, ok: impl Fn(&Setup) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !ok(self) {
            assert!(Instant::now() < end, "{what}: Menü {:?}", self.menu());
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[test]
fn super_tap_toggles_the_menu_and_typing_at_once_searches() {
    let Some(s) = Setup::new("tippen") else { return };
    s.tap(SUPER);
    s.wait("Super öffnet", |s| s.menu().is_some());
    s.tap(SUPER);
    s.wait("Super schließt", |s| s.menu().is_none());

    // Ohne Pause lostippen: Kein Buchstabe geht verloren, Enter startet den Treffer
    s.tap(SUPER);
    for code in [33, 23, 19, ENTER] {
        s.tap(code);
    }
    s.wait("Treffer gestartet", |s| s.runtime.join("gestartet").exists());
    s.wait("Menü nach dem Start zu", |s| s.menu().is_none());
}

#[test]
fn the_menu_opens_where_the_settings_say() {
    let Some(s) = Setup::new("ort") else { return };
    let open = |at: &str| {
        std::fs::write(s.runtime.join("nocta/start.json"), json!({ "position": at }).to_string()).unwrap();
        s.tap(SUPER);
        s.wait("offen", |s| s.menu().is_some());
        // Das Aufsteigen beim Öffnen abwarten: zweimal nacheinander dieselbe Fläche
        let mut m = s.menu();
        loop {
            std::thread::sleep(Duration::from_millis(200));
            let now = s.menu();
            if std::mem::replace(&mut m, now) == now {
                break;
            }
        }
        s.tap(SUPER);
        s.wait("zu", |s| s.menu().is_none());
        m.unwrap()
    };
    let (left, right, dock, center) = (open("left"), open("right"), open("dock"), open("center"));
    let bottom = |m: (i64, i64, i64, i64)| 800 - m.1 - m.3;
    assert!(left.0 < 40 && bottom(left) < 40, "links unten: {left:?}");
    assert!(1280 - right.0 - right.2 < 40 && bottom(right) < 40, "rechts unten: {right:?}");
    assert!((dock.0 + dock.2 / 2 - 640).abs() <= 1 && bottom(dock) < 40, "unten in der Mitte: {dock:?}");
    assert!((center.0 + center.2 / 2 - 640).abs() <= 1 && (center.1 - bottom(center)).abs() <= 2, "Mitte: {center:?}");
}

#[test]
fn super_as_part_of_something_else_opens_nothing() {
    let Some(s) = Setup::new("kuerzel") else { return };
    // Super+D
    s.hold(SUPER, "press");
    s.tap(32);
    s.hold(SUPER, "release");
    // Fenster mit Super ziehen
    s.hold(SUPER, "press");
    s.ipc(json!({"cmd": "pointer", "x": 300, "y": 300, "button": "press"}));
    s.ipc(json!({"cmd": "pointer", "x": 340, "y": 320, "button": "release"}));
    s.hold(SUPER, "release");
    // Strg+Super
    s.hold(CTRL, "press");
    s.tap(SUPER);
    s.hold(CTRL, "release");
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(s.menu(), None);
    // Gegenprobe: allein angetippt geht es auf
    s.tap(SUPER);
    s.wait("Super allein öffnet", |s| s.menu().is_some());
}
