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

    fn windows(&self) -> Vec<Value> {
        self.ipc(json!({"cmd": "windows"}))["windows"].as_array().unwrap().clone()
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

/// Zoom je Bildschirm (D-132): Der zweite wird größer gestellt, nur dort ändern sich Platz und
/// Dock. Der Nachbar rückt mit, der Wert übersteht Speichern und Wiederanstecken.
#[test]
fn zoom_applies_to_one_screen_only() {
    let Some(mut s) = Setup::new("zoom") else { return };
    s.config(json!({"screens": "mirror"}));
    s.wait("Dock auf beiden", |s| s.on(&[A, B]) && s.usable(B)["height"].as_i64() < Some(480));
    let out = |s: &Setup, n: &str| {
        let r = s.ipc(json!({"cmd": "outputs"}));
        let o = r["outputs"].as_array().unwrap().iter().find(|o| o["name"] == n).unwrap().clone();
        ["x", "y", "width", "height"].map(|k| o[k].as_i64().unwrap())
    };
    let before = s.docks();
    let r = s.ipc(json!({"cmd": "set_scale", "scale": 1.25, "output": B}));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(out(&s, A), [0, 0, 800, 600], "der erste bleibt, wie er war");
    assert_eq!(out(&s, B), [800, 0, 512, 384], "640×480 bei 125 %");
    // Dock gleich groß in logischen Pixeln (also 25 % größer), wieder unten am Rand
    s.wait("Dock am neuen Rand", |s| {
        let d = s.docks();
        d.len() == 2 && d[0] == before[0] && d[1].3 == before[1].3 && d[1].2 == before[1].2 - 96
    });
    // Der erste größer: der zweite rückt lückenlos nach
    s.ipc(json!({"cmd": "set_scale", "scale": 2, "output": A}));
    assert_eq!((out(&s, A), out(&s, B)), ([0, 0, 400, 300], [400, 0, 512, 384]));
    // Falscher Name und falscher Wert ändern nichts
    for bad in [json!({"cmd": "set_scale", "scale": 1, "output": "X"}), json!({"cmd": "set_scale", "scale": 0.33, "output": A})] {
        assert_eq!(s.ipc(bad)["ok"], false);
    }
    let saved = std::fs::read_to_string(s.runtime.join("nocta/display")).unwrap();
    assert!(saved.contains("output HEADLESS-2 mode=640x480@60000 pos=400,0 transform=normal scale=1.25"), "{saved}");
    s.ipc(json!({"cmd": "hotplug", "action": "remove", "name": B}));
    s.ipc(json!({"cmd": "hotplug", "action": "add", "name": B, "width": 640, "height": 480}));
    assert_eq!(out(&s, B), [400, 0, 512, 384], "nach dem Wiederanstecken");
}

/// Größe von Leiste und Dock je Bildschirm (D-215): Nur das Dock dort wird kleiner, Zoom und Platz
/// der Fenster bleiben. Der Zeiger kommt auf dem Nachbarn auf derselben Höhe an.
#[test]
fn dock_can_be_smaller_on_one_screen() {
    let Some(mut s) = Setup::new("uisize") else { return };
    s.config(json!({"screens": "mirror"}));
    s.wait("Dock auf beiden", |s| s.on(&[A, B]) && s.usable(B)["height"].as_i64() < Some(480));
    let (before, free) = (s.docks(), s.usable(B)["height"].as_i64().unwrap());
    let r = s.ipc(json!({"cmd": "set_ui", "output": B, "size": 0.5}));
    assert_eq!(r["ok"], true, "{r}");
    s.wait("Dock halb so groß", |s| {
        let d = s.docks();
        d.len() == 2 && d[0] == before[0] && (2 * d[1].4 - before[1].4).abs() <= 1 && (2 * d[1].3 - before[1].3).abs() <= 1
    });
    s.wait("mehr Platz für Fenster", |s| s.usable(B)["height"].as_i64() > Some(free));
    let o = s.ipc(json!({"cmd": "outputs"}));
    assert_eq!((o["outputs"][1]["ui"].as_f64(), o["outputs"][1]["scale"].as_f64()), (Some(0.5), Some(1.0)), "{o}");
    assert!(std::fs::read_to_string(s.runtime.join("nocta/display")).unwrap().contains("ui HEADLESS-2 0.5\n"));
    assert_eq!(s.ipc(json!({"cmd": "set_ui", "output": B, "size": 0.33}))["ok"], false);

    // 800×600 neben 640×480, oben bündig
    let cross = |s: &Setup| {
        s.ipc(json!({"cmd": "pointer", "x": 795, "y": 300}));
        s.ipc(json!({"cmd": "pointer", "dx": 10, "dy": 0}))["y"].as_f64().unwrap()
    };
    assert_eq!(cross(&s), 300.0, "ohne Millimeter zählen Pixel");
    assert_eq!(s.ipc(json!({"cmd": "set_span", "span": "equal"}))["ok"], true);
    assert_eq!(cross(&s), 240.0, "Mitte bleibt Mitte");
    assert!(std::fs::read_to_string(s.runtime.join("nocta/display")).unwrap().contains("span=equal\n"));
}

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

#[test]
fn tiles_are_dragged_and_edited_right_in_the_dock() {
    let Some(mut s) = Setup::new("edit") else { return };
    s.wait("Dock da", |s| s.on(&[A]) && s.docks()[0].2 < 600);
    let items = |s: &Setup| std::fs::read_to_string(s.runtime.join("nocta/dock")).unwrap().replace('\n', " ");
    let layer = |s: &Setup, ns: &str| {
        let r = s.ipc(json!({"cmd": "layers"}));
        let l = r["layers"].as_array().unwrap().iter().find(|l| l["namespace"] == ns)?.clone();
        let n = |k: &str| l[k].as_i64().unwrap();
        (n("width") > 0).then(|| (n("x"), n("y"), n("width"), n("height")))
    };
    let go = |s: &Setup, x: i64, y: i64| s.ipc(json!({"cmd": "pointer", "x": x, "y": y}));
    let button = |s: &Setup, which: &str, how: &str| s.ipc(json!({"cmd": "pointer", "which": which, "button": how}));
    let drag = |s: &Setup, from: (i64, i64), to: (i64, i64)| {
        go(s, from.0, from.1);
        button(s, "left", "press");
        for i in 1..=10 {
            go(s, from.0 + (to.0 - from.0) * i / 10, from.1 + (to.1 - from.1) * i / 10);
            std::thread::sleep(Duration::from_millis(30));
        }
        button(s, "left", "release");
    };
    // Uhr hinter den Papierkorb ziehen, ganz ohne Bearbeitungsmodus
    let (x, y, w, h) = layer(&s, "nocta-dock").unwrap();
    drag(&s, (x + 30, y + h / 2), (x + w - 10, y + h / 2));
    s.wait("umsortiert", |s| items(s) == "widget:trash widget:clock ");

    // Rechtsklick auf den Papierkorb: Entfernen, Strich, „Dock bearbeiten“
    go(&s, x + 30, y + h / 2);
    button(&s, "right", "press");
    button(&s, "right", "release");
    s.wait("Menü", |s| layer(s, "nocta-dock-menu").is_some());
    let (mx, my, _, mh) = layer(&s, "nocta-dock-menu").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    go(&s, mx + 60, my + mh - 6 - 2 * 34 - 17);
    button(&s, "left", "press");
    button(&s, "left", "release");
    s.wait("Tafel", |s| layer(s, "nocta-dock-edit").is_some());
    std::thread::sleep(Duration::from_millis(500));

    // Letzte Zeile der Tafel: Titel-Pille der Fenstervorschau auf die Kante, dann Vorschau aus
    let look = |s: &Setup| {
        let text = std::fs::read_to_string(s.runtime.join("nocta/dock.json")).unwrap_or_default();
        serde_json::from_str::<serde_json::Value>(&text).unwrap_or_default()["look"].clone()
    };
    let (ex, ey, _, eh) = layer(&s, "nocta-dock-edit").unwrap();
    for (x, preview) in [(282, true), (390, false)] {
        go(&s, ex + x, ey + eh - 35);
        button(&s, "left", "press");
        button(&s, "left", "release");
        s.wait("Vorschau gewählt", |s| look(s)["pill"] == "edge" && look(s)["preview"] == preview);
    }

    // „Freier Platz“ (zweites Angebot) zwischen beide ziehen: Das Dock streckt sich
    let (ex, ey, ew, _) = layer(&s, "nocta-dock-edit").unwrap();
    let (x, y, w, h) = layer(&s, "nocta-dock").unwrap();
    drag(&s, (ex + 152, ey + 110), (x + w * 2 / 5, y + h / 2));
    s.wait("Platzhalter dazwischen", |s| items(s) == "widget:trash gap:flex widget:clock ");
    s.wait("gestreckt", |s| s.docks()[0].3 > 700);

    // × am Papierkorb (erste Kachel), dann „Fertig“
    std::thread::sleep(Duration::from_millis(500));
    let (x, y, ..) = layer(&s, "nocta-dock").unwrap();
    go(&s, x + 8 + 46, y + 10);
    button(&s, "left", "press");
    button(&s, "left", "release");
    s.wait("entfernt", |s| items(s) == "gap:flex widget:clock ");
    go(&s, ex + ew - 60, ey + 37);
    button(&s, "left", "press");
    button(&s, "left", "release");
    s.wait("Tafel zu", |s| layer(s, "nocta-dock-edit").is_none());
    assert!(s.on(&[A]));
}

#[test]
fn name_appears_under_the_pointer_and_leaves_with_it() {
    let Some(mut s) = Setup::new("tip") else { return };
    s.wait("Dock da", |s| s.on(&[A]) && s.docks()[0].2 < 600);
    let tip = |s: &Setup| {
        let r = s.ipc(json!({"cmd": "layers"}));
        let l = r["layers"].as_array().unwrap().iter().find(|l| l["namespace"] == "nocta-dock-tip")?.clone();
        let n = |k: &str| l[k].as_i64().unwrap();
        (n("width") > 0).then(|| (n("x"), n("y"), n("width"), n("height")))
    };
    let (_, x, y, w, h) = s.docks()[0].clone();
    assert!(tip(&s).is_none());
    // Uhr: Schild mittig darüber
    s.ipc(json!({"cmd": "pointer", "x": x + 30, "y": y + h / 2}));
    s.wait("Name der Uhr", |s| tip(s).is_some_and(|t| t.1 + t.3 <= y && t.0 < x + 60));
    // Papierkorb: Es wandert mit und wird breiter
    let clock = tip(&s).unwrap();
    s.ipc(json!({"cmd": "pointer", "x": x + w - 30, "y": y + h / 2}));
    s.wait("Name des Papierkorbs", |s| tip(s).is_some_and(|t| t.0 > clock.0 && t.2 > clock.2));
    s.ipc(json!({"cmd": "pointer", "x": 400, "y": 200}));
    s.wait("Schild weg", |s| tip(s).is_none());
}

/// Programme, die der Test gestartet hat
struct Apps(Vec<Child>);
impl Drop for Apps {
    fn drop(&mut self) {
        for c in &mut self.0 {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// Fenstervorschau (D-188): zwei echte Fenster, eines davon minimiert, mit ihren Bildern in der
/// Kachel; Klick holt das minimierte zurück, × schließt nur das andere.
#[test]
fn window_preview_shows_activates_and_closes_windows() {
    if !Command::new("foot").arg("--version").output().is_ok_and(|o| o.status.success()) {
        assert!(std::env::var_os("CI").is_none(), "foot fehlt");
        eprintln!("übersprungen: foot fehlt");
        return;
    }
    let Some(mut s) = Setup::new("preview") else { return };
    s.wait("Dock da", |s| s.on(&[A]) && s.docks()[0].2 < 600);
    let mut apps = Apps(Vec::new());
    let mut open = |s: &mut Setup, title: &str, color: &str, alpha: &str| {
        let app = Command::new("foot")
            .args([
                "-a",
                "probe",
                "-T",
                title,
                "-o",
                &format!("colors.background={color}"),
                "-o",
                &format!("colors.alpha={alpha}"),
                "-W",
                "40x12",
            ])
            .args(["sleep", "120"])
            .env("XDG_RUNTIME_DIR", &s.runtime)
            .env("XDG_CONFIG_HOME", &s.runtime)
            .env("WAYLAND_DISPLAY", "wl")
            .stderr(Stdio::null())
            .spawn()
            .expect("foot startet");
        apps.0.push(app);
        s.wait(title, |s| s.windows().iter().any(|w| w["title"] == title));
    };
    open(&mut s, "rot", "cc0000", "1.0");
    open(&mut s, "blau", "0000cc", "1.0");
    let id = |s: &Setup, title: &str| s.windows().iter().find(|w| w["title"] == title).map(|w| w["id"].as_u64().unwrap());
    let state = |s: &Setup, title: &str, key: &str| s.windows().iter().find(|w| w["title"] == title).is_some_and(|w| w[key] == true);
    let (red, blue) = (id(&s, "rot").unwrap(), id(&s, "blau").unwrap());
    assert!(red < blue);
    // Rot minimieren: nach vorn holen, dann Klick des Docks auf das aktive Fenster
    s.ipc(json!({"cmd": "activate_window", "id": red}));
    s.wait("rot vorn", |s| state(s, "rot", "focused"));
    s.ipc(json!({"cmd": "activate_app", "app_id": "probe"}));
    s.wait("rot minimiert", |s| state(s, "rot", "minimized"));

    let preview = |s: &Setup| {
        let r = s.ipc(json!({"cmd": "layers"}));
        let l = r["layers"].as_array().unwrap().iter().find(|l| l["namespace"] == "nocta-dock-preview")?.clone();
        let n = |k: &str| l[k].as_i64().unwrap();
        (n("width") > 0).then(|| (n("x"), n("y"), n("width"), n("height")))
    };
    let go = |s: &Setup, x: i64, y: i64| s.ipc(json!({"cmd": "pointer", "x": x, "y": y}));
    let click = |s: &Setup| {
        s.ipc(json!({"cmd": "pointer", "button": "press"}));
        s.ipc(json!({"cmd": "pointer", "button": "release"}));
    };
    // Laufende App steht ganz rechts im Dock
    s.wait("App im Dock", |s| s.docks()[0].3 > 150);
    let (_, x, y, w, h) = s.docks()[0].clone();
    let tile = (x + w - 30, y + h / 2);
    go(&s, tile.0, tile.1);
    s.wait("Vorschau über dem Dock", |s| preview(s).is_some_and(|p| p.1 + p.3 <= y));
    let (px, py, pw, ph) = preview(&s).unwrap();
    // Links Rot (minimiert), rechts Blau: die Mitte jeder Hälfte zeigt das Fenster selbst
    let shot = s.runtime.join("shot.png");
    let color = |s: &Setup, x: i64, y: i64| {
        s.ipc(json!({"cmd": "screenshot", "path": shot.to_str().unwrap()}));
        let p = tiny_skia::Pixmap::load_png(&shot).unwrap().pixel(x as u32, y as u32).unwrap();
        (p.red(), p.green(), p.blue())
    };
    let (left, right, mid) = (px + pw / 4, px + pw * 3 / 4, py + ph / 2 + 10);
    s.wait("Bild des minimierten Fensters", |s| matches!(color(s, left, mid), (190..=215, 0..=15, 0..=15)));
    s.wait("Bild des offenen Fensters", |s| matches!(color(s, right, mid), (0..=15, 0..=15, 190..=215)));

    // Hinüber zur Vorschau, dort stehen bleiben: Sie bleibt offen
    go(&s, tile.0, y - 4);
    go(&s, left, mid);
    std::thread::sleep(Duration::from_millis(900));
    assert!(preview(&s).is_some(), "bleibt unter dem Zeiger");
    click(&s);
    s.wait("rot zurück und vorn", |s| state(s, "rot", "focused") && !state(s, "rot", "minimized"));
    s.wait("Vorschau nach der Wahl zu", |s| preview(s).is_none());

    // Nur Blau schließen: × rechts in der Pille über seinem Bild
    go(&s, tile.0, tile.1);
    s.wait("Vorschau wieder da", |s| preview(s).is_some());
    let (px, py, pw, _) = preview(&s).unwrap();
    // Rechtes Fenster: Mitte seines Bildes, die Pille „blau“ ist rund 95 breit, das × 15 vor ihrem Ende
    go(&s, px + (pw + 14) / 2 + (pw - 14) / 4 + 33, py + 15);
    std::thread::sleep(Duration::from_millis(200));
    click(&s);
    s.wait("blau zu, rot noch da", |s| id(s, "blau").is_none() && id(s, "rot").is_some());
    s.wait("nur noch ein Fenster in der Vorschau", |s| preview(s).is_some_and(|p| p.2 < pw * 2 / 3));
    // Zeiger weg: Vorschau zu
    go(&s, 20, 200);
    s.wait("Vorschau zu", |s| preview(s).is_none());

    // Durchsichtiges Fenster: dunkler Grund (surface-sunken) statt dem, was dahinter liegt
    open(&mut s, "glas", "000000", "0.0");
    let glass = id(&s, "glas").unwrap();
    go(&s, tile.0, tile.1);
    s.wait("beide in der Vorschau", |s| preview(s).is_some_and(|p| p.2 > pw * 2 / 3));
    let (px, py, pw, ph) = preview(&s).unwrap();
    s.wait("dunkler Grund", |s| matches!(color(s, px + pw * 3 / 4, py + ph / 2 + 10), (20..=48, 28..=58, 36..=66)));
    s.wait("deckendes Fenster unverändert", |s| matches!(color(s, px + pw / 4, py + ph / 2 + 10), (190..=215, 0..=15, 0..=15)));
    go(&s, 20, 200);
    s.wait("Vorschau wieder zu", |s| preview(s).is_none());
    s.ipc(json!({"cmd": "close_window", "id": glass}));
    s.wait("glas zu", |s| id(s, "glas").is_none());

    // Ausgeschaltet: nur noch der Name
    s.config(json!({"look": {"preview": false}}));
    std::thread::sleep(Duration::from_millis(600));
    let (_, x, y, w, h) = s.docks()[0].clone();
    go(&s, x + w - 30, y + h / 2);
    s.wait("Name statt Vorschau", |s| {
        s.ipc(json!({"cmd": "layers"}))["layers"].as_array().unwrap().iter().any(|l| l["namespace"] == "nocta-dock-tip")
    });
    std::thread::sleep(Duration::from_millis(500));
    assert!(preview(&s).is_none());
    go(&s, 20, 200);

    // Auch ein minimiertes Fenster lässt sich schließen
    s.ipc(json!({"cmd": "activate_app", "app_id": "probe"}));
    s.wait("minimiert", |s| state(s, "rot", "minimized"));
    assert_eq!(s.ipc(json!({"cmd": "close_window", "id": red}))["ok"], true);
    s.wait("minimiertes geschlossen", |s| s.windows().is_empty());
}

/// Super klappt das Dock mit dem Startmenü aus: vom Rand her, wenn es versteckt ist, und über ein
/// Vollbild gelegt. Beim Schließen geht es wieder.
#[test]
fn super_unfolds_the_dock_even_over_a_fullscreen_window() {
    if !Command::new("foot").arg("--version").output().is_ok_and(|o| o.status.success()) {
        assert!(std::env::var_os("CI").is_none(), "foot fehlt");
        eprintln!("übersprungen: foot fehlt");
        return;
    }
    let Some(mut s) = Setup::new("super") else { return };
    s.wait("Dock da", |s| s.on(&[A]) && s.docks()[0].2 < 600);
    let layer = |s: &Setup, ns: &str| {
        let r = s.ipc(json!({"cmd": "layers"}));
        r["layers"].as_array().unwrap().iter().find(|l| l["namespace"] == ns).cloned()
    };
    let n = |l: &Value, k: &str| l[k].as_i64().unwrap();
    // Ausgeklappt, und das Menü endet darüber
    let open = |s: &Setup| {
        let (Some(d), Some(m)) = (layer(s, "nocta-dock"), layer(s, "nocta-launcher")) else { return false };
        n(&d, "y") + n(&d, "height") == 590 && n(&m, "height") > 0 && n(&m, "y") + n(&m, "height") <= n(&d, "y")
    };
    let on_top = |s: &Setup| layer(s, "nocta-dock").is_some_and(|d| d["layer"] == "Overlay");
    let tap = |s: &Setup| assert_eq!(s.ipc(json!({"cmd": "key", "code": 125}))["ok"], true);

    s.config(json!({"look": {"hide": "auto"}}));
    s.wait("versteckt", |s| s.docks().first().is_none_or(|d| d.2 >= 600));
    tap(&s);
    s.wait("Super klappt es aus", open);
    tap(&s);
    s.wait("mit dem Menü wieder weg", |s| layer(s, "nocta-launcher").is_none() && s.docks().first().is_none_or(|d| d.2 >= 600));

    s.config(json!({}));
    s.wait("steht wieder", |s| s.docks().first().is_some_and(|d| d.2 + d.4 == 590));
    let mut apps = Apps(Vec::new());
    let game = Command::new("foot")
        .args(["-F", "-T", "Spiel", "-o", "colors.background=cc0000", "-o", "colors.alpha=1.0", "sleep", "120"])
        .env("XDG_RUNTIME_DIR", &s.runtime)
        .env("XDG_CONFIG_HOME", &s.runtime)
        .env("WAYLAND_DISPLAY", "wl")
        .stderr(Stdio::null())
        .spawn()
        .expect("foot startet");
    apps.0.push(game);
    s.wait("Vollbild", |s| s.ipc(json!({"cmd": "windows"}))["fullscreen_on"] == json!([A]));
    let shot = s.runtime.join("shot.png");
    // Glas des Docks liegt über dem Rot des Spiels
    let covered = |s: &Setup| {
        s.ipc(json!({"cmd": "screenshot", "path": shot.to_str().unwrap()}));
        let (_, x, y, _, h) = s.docks()[0].clone();
        let p = tiny_skia::Pixmap::load_png(&shot).unwrap().pixel(x as u32 + 14, (y + h / 2) as u32).unwrap();
        (p.red(), p.green(), p.blue()) != (204, 0, 0)
    };
    s.wait("Spiel verdeckt das Dock", |s| !covered(s));
    tap(&s);
    s.wait("Dock über dem Spiel", |s| on_top(s) && open(s) && covered(s));
    tap(&s);
    s.wait("Spiel wieder allein", |s| !on_top(s) && !covered(s));
}
