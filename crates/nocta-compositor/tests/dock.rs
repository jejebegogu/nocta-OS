//! Dock im Zusammenspiel mit dem Compositor (D-104): echtes `nocta-dock` gegen den headless-
//! Compositor mit zwei Bildschirmen. Geprüft werden Umzug mit dem Hauptbildschirm, Spiegeln,
//! eigenes Dock je Bildschirm, reservierter Platz und das Verstecken am Rand.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

struct Setup {
    compositor: Child,
    dock: Child,
    runtime: PathBuf,
}
impl Drop for Setup {
    fn drop(&mut self) {
        for c in [&mut self.dock, &mut self.compositor] {
            let _ = c.kill();
            let _ = c.wait();
        }
        let _ = std::fs::remove_dir_all(&self.runtime);
    }
}

impl Setup {
    /// `None`, wenn `nocta-dock` nicht gebaut ist (nur `-p nocta-compositor` getestet).
    fn new(name: &str) -> Option<Setup> {
        let server = PathBuf::from(env!("CARGO_BIN_EXE_nocta-compositor"));
        let dock = server.with_file_name("nocta-dock");
        if !dock.exists() {
            assert!(std::env::var_os("CI").is_none(), "nocta-dock fehlt neben {}", server.display());
            eprintln!("übersprungen: erst `cargo build -p nocta-shell` ausführen");
            return None;
        }
        let runtime = std::env::temp_dir().join(format!("nocta-dock-{name}-{}", std::process::id()));
        std::fs::create_dir_all(runtime.join("nocta")).unwrap();
        // Fester Inhalt, damit der Test nicht von installierten Programmen abhängt
        std::fs::write(runtime.join("nocta/dock"), "widget:clock\nwidget:trash\n").unwrap();
        let ipc = runtime.join("ipc.sock");
        let mut compositor = Command::new(&server)
            .args(["--backend", "headless", "--size", "800x600,640x480", "--socket", "wl", "--ipc"])
            .arg(&ipc)
            .env("XDG_RUNTIME_DIR", &runtime)
            .env("XDG_CONFIG_HOME", &runtime)
            .env("RUST_LOG", "warn")
            .env("NOCTA_XWAYLAND", "0")
            .stdout(Stdio::piped())
            .spawn()
            .expect("Compositor startet");
        let mut line = String::new();
        BufReader::new(compositor.stdout.take().unwrap()).read_line(&mut line).unwrap();
        assert!(line.starts_with("WAYLAND_DISPLAY="), "unerwartete Ausgabe: {line}");
        let dock = Command::new(dock)
            .env("XDG_RUNTIME_DIR", &runtime)
            .env("XDG_CONFIG_HOME", &runtime)
            .env("XDG_DATA_HOME", &runtime)
            .env("HOME", &runtime)
            .env("WAYLAND_DISPLAY", "wl")
            .env("NOCTA_IPC", &ipc)
            .spawn()
            .expect("Dock startet");
        Some(Setup { compositor, dock, runtime })
    }

    fn ipc(&self, req: Value) -> Value {
        let mut s = UnixStream::connect(self.runtime.join("ipc.sock")).expect("IPC-Verbindung");
        writeln!(s, "{req}").unwrap();
        let mut line = String::new();
        BufReader::new(&s).read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn config(&self, v: Value) {
        std::fs::write(self.runtime.join("nocta/dock.json"), v.to_string()).unwrap();
    }

    /// Dock-Flächen als (Bildschirm, x, y, Breite, Höhe), nach Bildschirm sortiert
    fn docks(&self) -> Vec<(String, i64, i64, i64, i64)> {
        let r = self.ipc(json!({"cmd": "layers"}));
        let n = |l: &Value, k: &str| l[k].as_i64().unwrap();
        let mut v: Vec<_> = r["layers"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|l| l["namespace"] == "nocta-dock" && n(l, "width") > 0)
            .map(|l| (l["output"].as_str().unwrap().to_string(), n(l, "x"), n(l, "y"), n(l, "width"), n(l, "height")))
            .collect();
        v.sort();
        v
    }

    fn usable(&self, output: &str) -> Value {
        let r = self.ipc(json!({"cmd": "outputs"}));
        r["outputs"].as_array().unwrap().iter().find(|o| o["name"] == output).unwrap()["usable"].clone()
    }

    fn wait(&mut self, what: &str, ok: impl Fn(&Setup) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !ok(self) {
            assert!(self.dock.try_wait().unwrap().is_none(), "Dock beendet beim Warten auf: {what}");
            assert!(Instant::now() < end, "{what}: Docks {:?}", self.docks());
            std::thread::sleep(Duration::from_millis(40));
        }
    }

    fn on(&self, outputs: &[&str]) -> bool {
        self.docks().iter().map(|d| d.0.as_str()).eq(outputs.iter().copied())
    }
}

const A: &str = "HEADLESS-1";
const B: &str = "HEADLESS-2";

#[test]
fn dock_follows_the_primary_screen_and_can_be_everywhere() {
    let Some(mut s) = Setup::new("screens") else { return };
    s.wait("Dock auf dem Hauptbildschirm", |s| s.on(&[A]) && s.usable(A)["height"].as_i64() < Some(600));
    assert_eq!(s.usable(B)["height"], 480, "der andere Bildschirm bleibt frei");

    let r = s.ipc(json!({"cmd": "apply_outputs", "trial": false, "outputs": [
        {"name": A, "x": 0, "y": 0}, {"name": B, "x": 800, "y": 0, "primary": true}]}));
    assert_eq!(r["ok"], true, "{r}");
    s.wait("Dock zieht auf den neuen Hauptbildschirm", |s| s.on(&[B]) && s.usable(A)["height"] == 600);
    assert!(s.usable(B)["height"].as_i64() < Some(480));

    s.config(json!({"screens": "mirror"}));
    s.wait("gespiegelt auf beiden", |s| s.on(&[A, B]));
    let d = s.docks();
    assert_eq!((d[0].3, d[0].4), (d[1].3, d[1].4), "gleiches Dock auf beiden");

    s.config(json!({"screens": "own", "own": {
        A: {"on": true, "look": {"edge": "left", "size": 40}, "items": ["widget:clock"]},
        B: {"on": false}}}));
    s.wait("eigenes Dock links, zweiter Bildschirm ohne", |s| {
        s.on(&[A]) && s.docks()[0].1 < 40 && s.docks()[0].4 < 300 && s.usable(A)["x"].as_i64() > Some(0)
    });
    assert_eq!(s.usable(B)["height"], 480);
}

#[test]
fn hidden_dock_unfolds_at_the_screen_edge() {
    let Some(mut s) = Setup::new("hide") else { return };
    s.wait("Dock da", |s| s.on(&[A]) && s.docks()[0].2 < 600);
    s.ipc(json!({"cmd": "pointer", "x": 400, "y": 200}));
    s.config(json!({"look": {"hide": "auto"}}));
    s.wait("versteckt und Platz frei", |s| s.docks().first().is_none_or(|d| d.2 >= 600) && s.usable(A)["height"] == 600);
    s.ipc(json!({"cmd": "pointer", "x": 400, "y": 599}));
    s.wait("klappt am Rand aus", |s| s.docks().first().is_some_and(|d| d.2 + d.4 <= 600));
    assert_eq!(s.usable(A)["height"], 600, "ausgeklappt schiebt es keine Fenster");
    s.ipc(json!({"cmd": "pointer", "x": 400, "y": 200}));
    s.wait("klappt wieder ein", |s| s.docks().first().is_none_or(|d| d.2 >= 600));
    // Mit dem Finger: vom Rand hochwischen holt es, es bleibt nach dem Loslassen, bis man woanders tippt
    s.ipc(json!({"cmd": "touch", "action": "down", "x": 400, "y": 595}));
    s.ipc(json!({"cmd": "touch", "action": "move", "x": 400, "y": 540}));
    s.ipc(json!({"cmd": "touch", "action": "up"}));
    s.wait("Finger holt das Dock", |s| s.docks().first().is_some_and(|d| d.2 + d.4 <= 600));
    std::thread::sleep(Duration::from_millis(1200));
    assert!(s.docks().first().is_some_and(|d| d.2 + d.4 <= 600), "bleibt stehen: {:?}", s.docks());
    s.ipc(json!({"cmd": "touch", "action": "down", "x": 400, "y": 200}));
    s.ipc(json!({"cmd": "touch", "action": "up"}));
    s.wait("Finger woanders: klappt ein", |s| s.docks().first().is_none_or(|d| d.2 >= 600));
}

/// Ein DisplayPort-Monitor meldet sich beim Aufwachen kurz ab und wieder an, manchmal mehrmals. Wer
/// den neuen `wl_output` gerade band, flog dabei aus der Sitzung („Invalid binding“).
#[test]
fn dock_survives_a_flapping_screen() {
    let Some(mut s) = Setup::new("flap") else { return };
    let r = s.ipc(json!({"cmd": "apply_outputs", "trial": false, "outputs": [
        {"name": B, "x": 0, "y": 0, "primary": true}, {"name": A, "x": 640, "y": 0}]}));
    assert_eq!(r["ok"], true, "{r}");
    s.wait("Dock auf dem Hauptbildschirm", |s| s.on(&[B]));
    for _ in 0..20 {
        assert_eq!(s.ipc(json!({"cmd": "hotplug", "action": "remove", "name": B}))["ok"], true);
        assert_eq!(s.ipc(json!({"cmd": "hotplug", "action": "add", "name": B, "width": 640, "height": 480}))["ok"], true);
        std::thread::sleep(Duration::from_millis(3));
        assert_eq!(s.ipc(json!({"cmd": "hotplug", "action": "remove", "name": B}))["ok"], true);
        s.ipc(json!({"cmd": "hotplug", "action": "add", "name": B, "width": 640, "height": 480}));
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(600));
    s.wait("Dock wieder auf dem Hauptbildschirm", |s| s.on(&[B]) && s.usable(B)["height"].as_i64() < Some(480));
}
