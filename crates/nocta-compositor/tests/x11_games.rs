//! Spiele über Xwayland: Vollbild so erkennen, wie Wine/Proton es verlangt (Eigenschaft schon vor dem
//! Abbilden, randloses Fenster in Bildschirmgröße), und behalten, wenn Einblendungen darüberliegen.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

struct Comp {
    child: Child,
    dir: std::path::PathBuf,
}

impl Drop for Comp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn ipc(c: &Comp, req: serde_json::Value) -> serde_json::Value {
    let mut s = std::os::unix::net::UnixStream::connect(c.dir.join("ipc.sock")).expect("IPC");
    writeln!(s, "{req}").unwrap();
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}

fn window(c: &Comp, title: &str, want: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
    let mut last = serde_json::Value::Null;
    for _ in 0..100 {
        let v = ipc(c, serde_json::json!({"cmd": "windows"}));
        if let Some(w) = v["windows"].as_array().and_then(|l| l.iter().find(|w| w["title"] == title)) {
            if want(w) {
                return w.clone();
            }
        }
        last = v;
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("„{title}“ nicht im erwarteten Zustand: {last}");
}

/// Verbindung, Bildschirm, Atome `_NET_WM_STATE` und `…_FULLSCREEN` (vorab, damit keine Rundreise bremst)
struct X(RustConnection, usize, u32, u32);

impl X {
    fn atom(&self, n: &str) -> u32 {
        self.0.intern_atom(false, n.as_bytes()).unwrap().reply().unwrap().atom
    }

    fn open(&self, title: &str, (x, y, w, h): (i16, i16, u16, u16), borderless: bool, fullscreen: bool, popup: bool) -> u32 {
        let screen = &self.0.setup().roots[self.1];
        let id = self.0.generate_id().unwrap();
        let aux = CreateWindowAux::new().background_pixel(0x00ff00).override_redirect(popup as u32);
        self.0.create_window(0, id, screen.root, x, y, w, h, 0, WindowClass::INPUT_OUTPUT, 0, &aux).unwrap();
        self.0.change_property8(PropMode::REPLACE, id, AtomEnum::WM_NAME, AtomEnum::STRING, title.as_bytes()).unwrap();
        if borderless {
            let m = self.atom("_MOTIF_WM_HINTS");
            self.0.change_property32(PropMode::REPLACE, id, m, m, &[2, 0, 0, 0, 0]).unwrap();
        }
        if fullscreen {
            let f = self.atom("_NET_WM_STATE_FULLSCREEN");
            self.0.change_property32(PropMode::REPLACE, id, self.atom("_NET_WM_STATE"), AtomEnum::ATOM, &[f]).unwrap();
        }
        self.0.map_window(id).unwrap();
        self.0.flush().unwrap();
        id
    }

    /// Vollbild nach dem Abbilden verlangen (EWMH-Nachricht an den Fenstermanager)
    fn request_fullscreen(&self, id: u32) {
        let root = self.0.setup().roots[self.1].root;
        let data = [1, self.3, 0, 1, 0];
        let ev = ClientMessageEvent::new(32, id, self.2, data);
        self.0.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, ev).unwrap();
        self.0.flush().unwrap();
    }

    /// Zustände an- oder abschalten, wie Wine es für abgebildete Fenster tut (höchstens zwei je Nachricht)
    fn state(&self, id: u32, on: bool, atoms: &[&str]) {
        let root = self.0.setup().roots[self.1].root;
        let a: Vec<u32> = atoms.iter().map(|n| self.atom(n)).collect();
        let data = [on as u32, a[0], a.get(1).copied().unwrap_or(0), 1, 0];
        let ev = ClientMessageEvent::new(32, id, self.2, data);
        self.0.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, ev).unwrap();
        self.0.flush().unwrap();
    }

    /// Titelleiste an- oder abwählen (Motif)
    fn frame(&self, id: u32, on: bool) {
        let m = self.atom("_MOTIF_WM_HINTS");
        self.0.change_property32(PropMode::REPLACE, id, m, m, &[2, 0, on as u32, 0, 0]).unwrap();
        self.0.flush().unwrap();
    }

    fn resize(&self, id: u32, w: u32, h: u32) {
        self.0.configure_window(id, &ConfigureWindowAux::new().x(0).y(0).width(w).height(h)).unwrap();
        self.0.flush().unwrap();
    }
}

fn rect(w: &serde_json::Value) -> [i64; 4] {
    ["x", "y", "width", "height"].map(|k| w[k].as_i64().unwrap())
}

#[test]
fn proton_style_fullscreen_is_recognized() {
    let have = Command::new("sh").args(["-c", "command -v Xwayland"]).output().is_ok_and(|o| o.status.success());
    if std::env::var_os("CI").is_none() && !have {
        eprintln!("übersprungen: Xwayland fehlt");
        return;
    }
    let dir = std::env::temp_dir().join(format!("nocta-x11spiele-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    // Ersatz für nocta-gpu-wach: legt eine Datei an, solange er läuft
    let wach = dir.join("wach.sh");
    let mark = dir.join("wach");
    let script = format!("#!/bin/sh\ntrap 'rm -f {0}; exit 0' TERM\ntouch {0}\nwhile :; do sleep 0.1; done\n", mark.display());
    std::fs::write(&wach, script).unwrap();
    std::fs::set_permissions(&wach, std::fs::Permissions::from_mode(0o755)).unwrap();
    let pause = dir.join("pause.sh");
    std::fs::write(&pause, format!("#!/bin/sh\necho $1 >> {}\n", dir.join("pausen").display())).unwrap();
    std::fs::set_permissions(&pause, std::fs::Permissions::from_mode(0o755)).unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_nocta-compositor"))
        .args(["--backend", "headless", "--size", "1280x540,800x600", "--ipc"])
        .arg(dir.join("ipc.sock"))
        .env("XDG_RUNTIME_DIR", &dir)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("NOCTA_XWAYLAND", "1")
        .env("NOCTA_GPU_WACH", &wach)
        .env("NOCTA_BAU_PAUSE", &pause)
        .env("NOCTA_BAU_PAUSE_FRIST", "2")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut c = Comp { child, dir };
    let mut line = String::new();
    BufReader::new(c.child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let mut display = None;
    for _ in 0..100 {
        let v = ipc(&c, serde_json::json!({"cmd": "version"}));
        if v["xwm"] == true {
            display = v["xdisplay"].as_u64();
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let (conn, screen) = RustConnection::connect(Some(&format!(":{}", display.expect("Xwayland startet")))).unwrap();
    let atom = |n: &str| conn.intern_atom(false, n.as_bytes()).unwrap().reply().unwrap().atom;
    let (state, full) = (atom("_NET_WM_STATE"), atom("_NET_WM_STATE_FULLSCREEN"));
    let x = X(conn, screen, state, full);

    // Der GPU-Wachhalter startet mit dem ersten Proton-Fenster, nicht mit anderen X11-Fenstern, und
    // endet nach dem letzten (D-143)
    let started = c.dir.join("wach");
    let wait = |on: bool, secs: u64| {
        (0..secs * 10).any(|_| {
            std::thread::sleep(Duration::from_millis(100));
            started.exists() == on
        })
    };
    let n = x.open("kein Spiel", (0, 0, 300, 200), false, false, false);
    assert!(!wait(true, 2));
    x.0.destroy_window(n).unwrap();
    let g = x.open("spiel", (0, 0, 300, 200), false, false, false);
    x.0.change_property8(PropMode::REPLACE, g, AtomEnum::WM_CLASS, AtomEnum::STRING, b"steam_app_1\0steam_app_1\0").unwrap();
    x.0.flush().unwrap();
    assert!(wait(true, 5), "Wachhalter startet mit dem Spiel");
    // Die Bau-VM pausiert mit dem Spiel, nicht mit anderen Fenstern, und kommt danach wieder (D-203)
    let pauses = || std::fs::read_to_string(c.dir.join("pausen")).unwrap_or_default();
    let paused = |want: &str| {
        (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(100));
            pauses() == want
        })
    };
    assert!(paused("an\n"), "{:?}", pauses());
    x.0.destroy_window(g).unwrap();
    x.0.flush().unwrap();
    assert!(wait(false, 20), "Wachhalter endet nach dem Spiel");
    assert!(paused("an\naus\n"), "{:?}", pauses());

    // Wine setzt _NET_WM_STATE vor dem Abbilden, statt danach zu fragen. Zeiger auf Bildschirm 2:
    // Das Spiel bleibt trotzdem auf dem, den es verlangt hat.
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": 1500.0, "y": 300.0}));
    let a = x.open("eigenschaft", (0, 0, 1280, 540), true, true, false);
    let w = window(&c, "eigenschaft", |w| w["fullscreen"] == true);
    assert_eq!(rect(&w), [0, 0, 1280, 540]);
    x.0.destroy_window(a).unwrap();

    // Randlos in Bildschirmgröße, ohne Vollbild zu verlangen
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": 100.0, "y": 100.0}));
    let b = x.open("randlos", (0, 0, 1280, 540), true, false, false);
    let w = window(&c, "randlos", |w| w["fullscreen"] == true);
    assert_eq!(rect(&w), [0, 0, 1280, 540]);
    // Eine Einblendung (Steam, Menü) über dem Spiel holt Leiste und Dock nicht zurück
    let covered = |n: usize| {
        for _ in 0..60 {
            if ipc(&c, serde_json::json!({"cmd": "stats"}))["fullscreen_on"].as_array().unwrap().len() == n {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    };
    assert!(covered(1));
    let p = x.open("einblendung", (900, 400, 200, 100), false, false, true);
    std::thread::sleep(Duration::from_millis(400));
    assert!(covered(1), "Einblendung beendet das Vollbild");
    x.0.destroy_window(p).unwrap();
    // Kleiner werden beendet das selbst erkannte Vollbild, wieder groß stellt es her
    x.resize(b, 640, 360);
    let w = window(&c, "randlos", |w| w["fullscreen"] == false && w["width"] == 640);
    assert_eq!(w["height"], 360);
    x.resize(b, 1280, 540);
    window(&c, "randlos", |w| w["fullscreen"] == true && w["width"] == 1280);

    // Mit Rahmen und in Bildschirmgröße bleibt es ein normales Fenster
    let d = x.open("gerahmt", (0, 0, 1280, 540), false, false, false);
    let w = window(&c, "gerahmt", |w| w["width"].as_i64().is_some_and(|v| v > 0));
    assert_eq!(w["fullscreen"], false);
    assert!(covered(0), "normales Fenster darüber: Leiste und Dock kommen zurück");
    x.0.destroy_window(d).unwrap();
    x.0.flush().unwrap();

    // Vollbild direkt nach dem Abbilden: Eine verspätete Meldung über die alte Lage darf das Fenster
    // nicht wieder verschieben
    for i in 0..25 {
        let title = format!("sofort {i}");
        let id = x.open(&title, (0, 0, 400, 300), false, false, false);
        x.request_fullscreen(id);
        // Ohne Pause abfragen: Der falsche Platz war nur kurz zu sehen
        let mut seen = 0;
        for _ in 0..4000 {
            let v = ipc(&c, serde_json::json!({"cmd": "windows"}));
            let list = v["windows"].as_array().unwrap();
            if let Some(w) = list.iter().find(|w| w["title"] == title.as_str() && w["fullscreen"] == true) {
                assert_eq!(rect(w), [0, 0, 1280, 540], "Durchlauf {i}");
                seen += 1;
                if seen == 40 {
                    break;
                }
            }
        }
        assert_eq!(seen, 40, "Durchlauf {i}: kein Vollbild");
        x.0.destroy_window(id).unwrap();
        x.0.flush().unwrap();
    }

    // Alle Reihenfolgen, in denen ein Spiel Rahmen, Maximieren, Größe und Vollbild ändert
    const MAX: [&str; 2] = ["_NET_WM_STATE_MAXIMIZED_VERT", "_NET_WM_STATE_MAXIMIZED_HORZ"];
    let act = |id: u32, k: char| match k {
        'm' => x.state(id, true, &MAX),
        'M' => x.state(id, false, &MAX),
        'f' => x.state(id, true, &["_NET_WM_STATE_FULLSCREEN"]),
        'd' => x.frame(id, false),
        'g' => x.resize(id, 1280, 540),
        _ => unreachable!(),
    };
    let mut bad = Vec::new();
    for order in [
        "mdf", "mfd", "dmf", "dfm", "fdm", "fmd", "mdg", "dmg", "dgm", "gdm", "mgd", "gmd", "fdmM", "mfdM", "mdfg", "dgmM", "mdgM", "dgmg",
        "fmg",
    ] {
        let title = format!("folge {order}");
        let id = x.open(&title, (0, 0, 400, 300), false, false, false);
        window(&c, &title, |w| w["width"] == 400);
        for k in order.chars() {
            act(id, k);
            std::thread::sleep(Duration::from_millis(60));
        }
        std::thread::sleep(Duration::from_millis(200));
        let w = window(&c, &title, |_| true);
        if w["fullscreen"] != true || rect(&w) != [0, 0, 1280, 540] {
            bad.push(format!("{order}: Vollbild {} {:?}", w["fullscreen"], rect(&w)));
        }
        x.0.destroy_window(id).unwrap();
        x.0.flush().unwrap();
    }
    // Maximiert mit Rahmen und größer verlangt: bleibt unter der Titelleiste und ragt unten nicht hinaus
    let id = x.open("maximiert", (0, 0, 400, 300), false, false, false);
    window(&c, "maximiert", |w| w["width"] == 400);
    act(id, 'm');
    window(&c, "maximiert", |w| w["width"] == 1280);
    act(id, 'g');
    std::thread::sleep(Duration::from_millis(200));
    let r = rect(&window(&c, "maximiert", |_| true));
    assert!(r[1] > 0 && r[1] + r[3] <= 540, "{r:?}");
    assert!(bad.is_empty(), "{bad:#?}");
    x.0.destroy_window(id).unwrap();
    x.0.flush().unwrap();

    // Ein X11-Spiel sperrt die Maus wie Wine mit ClipCursor ein (XGrabPointer mit confine_to). Alt+Tab
    // zum Fenster auf dem anderen Bildschirm gibt sie frei, Alt+Tab zurück fängt sie wieder.
    let mouse = |v: serde_json::Value| {
        let mut req = v;
        req["cmd"] = "pointer".into();
        let r = ipc(&c, req);
        (r["x"].as_f64().unwrap(), r["y"].as_f64().unwrap())
    };
    let alt_tab = || {
        for (code, state) in [(56, "press"), (15, "press"), (15, "release"), (56, "release")] {
            ipc(&c, serde_json::json!({"cmd": "key", "code": code, "state": state}));
        }
    };
    mouse(serde_json::json!({"x": 1600.0, "y": 300.0}));
    x.open("nebenan", (0, 0, 300, 200), false, false, false);
    window(&c, "nebenan", |w| w["focused"] == true && w["x"].as_i64().unwrap() >= 1280);
    mouse(serde_json::json!({"x": 600.0, "y": 300.0}));
    let g = x.open("fangspiel", (0, 0, 1280, 540), true, true, false);
    window(&c, "fangspiel", |w| w["focused"] == true && w["fullscreen"] == true);
    // Wine sperrt sie bei jedem Fokusgewinn neu ein
    let clip = || {
        (0..50).any(|_| {
            let (none, ev) = (x11rb::NONE, EventMask::POINTER_MOTION);
            let _ = x.0.grab_pointer(true, g, ev, GrabMode::ASYNC, GrabMode::ASYNC, g, none, x11rb::CURRENT_TIME).unwrap().reply();
            std::thread::sleep(Duration::from_millis(100));
            let caught = mouse(serde_json::json!({"dx": 900.0, "dy": 0.0})).0 < 1280.0;
            mouse(serde_json::json!({"x": 600.0, "y": 300.0}));
            caught
        })
    };
    assert!(clip(), "das Spiel sperrt die Maus ein");
    alt_tab();
    window(&c, "nebenan", |w| w["focused"] == true);
    std::thread::sleep(Duration::from_millis(300));
    mouse(serde_json::json!({"dx": 5.0, "dy": 0.0}));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(mouse(serde_json::json!({"dx": 900.0, "dy": 0.0})), (1505.0, 300.0), "Maus frei auf dem anderen Bildschirm");
    window(&c, "nebenan", |w| w["focused"] == true);
    alt_tab();
    window(&c, "fangspiel", |w| w["focused"] == true);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(mouse(serde_json::json!({"dx": 0.0, "dy": 0.0})), (600.0, 300.0), "Maus wieder im Spiel");
    assert!(clip(), "und wieder eingesperrt");
    x.0.ungrab_pointer(x11rb::CURRENT_TIME).unwrap();

    // Mausblick: Zeiger ausgeblendet und laufend in die Mitte zurückgesetzt, Xwayland hält die Maus
    // dafür fest. Das Spiel merkt den Wechsel zu einem Wayland-Fenster nicht und macht einfach weiter.
    if !Command::new("foot").arg("--version").output().is_ok_and(|o| o.status.success()) {
        assert!(std::env::var_os("CI").is_none(), "foot fehlt");
        eprintln!("übersprungen: foot fehlt");
        return;
    }
    let n = window(&c, "nebenan", |_| true);
    ipc(&c, serde_json::json!({"cmd": "close_window", "id": n["id"]}));
    mouse(serde_json::json!({"x": 1600.0, "y": 300.0}));
    let mut foot = Command::new("foot")
        .args(["-T", "waylandfenster", "-W", "20x5", "sleep", "60"])
        .env("XDG_RUNTIME_DIR", &c.dir)
        .env("XDG_CONFIG_HOME", &c.dir)
        .env("WAYLAND_DISPLAY", line.trim().trim_start_matches("WAYLAND_DISPLAY="))
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    window(&c, "waylandfenster", |w| w["focused"] == true && w["x"].as_i64().unwrap() >= 1280);
    alt_tab();
    window(&c, "fangspiel", |w| w["focused"] == true);
    mouse(serde_json::json!({"x": 640.0, "y": 270.0}));
    let (pix, cur) = (x.0.generate_id().unwrap(), x.0.generate_id().unwrap());
    x.0.create_pixmap(1, pix, g, 1, 1).unwrap();
    let gc = x.0.generate_id().unwrap();
    x.0.create_gc(gc, pix, &CreateGCAux::new().foreground(0)).unwrap();
    x.0.poly_fill_rectangle(pix, gc, &[Rectangle { x: 0, y: 0, width: 1, height: 1 }]).unwrap();
    x.0.create_cursor(cur, pix, pix, 0, 0, 0, 0, 0, 0, 0, 0).unwrap();
    x.0.change_window_attributes(g, &ChangeWindowAttributesAux::new().cursor(cur)).unwrap();
    let recenter = || {
        x.0.warp_pointer(x11rb::NONE, g, 0, 0, 0, 0, 640, 270).unwrap();
        x.0.flush().unwrap();
        std::thread::sleep(Duration::from_millis(30));
    };
    // Die Sperre selbst abfragen, nicht die Position vergleichen: Xwayland meldet nach jeder Bewegung
    // die gedachte Lage zurück, und Nocta übernimmt sie. Die Position wandert also auch festgehalten.
    let held = |what: &str| {
        let mut last = serde_json::Value::Null;
        for _ in 0..100 {
            recenter();
            last = ipc(&c, serde_json::json!({"cmd": "pointer", "dx": 40.0, "dy": 0.0}));
            if last["held"] == true {
                return;
            }
            // Solange Xwayland noch nicht festhält, nicht auf den anderen Bildschirm hinauslaufen
            mouse(serde_json::json!({"x": 640.0, "y": 270.0}));
        }
        let x11 = x.0.query_pointer(g).unwrap().reply();
        let windows = ipc(&c, serde_json::json!({"cmd": "windows"}));
        panic!("{what}: Zeiger {last}, in X11 {x11:?}, Fenster {windows}");
    };
    held("Mausblick hält die Maus fest");
    alt_tab();
    window(&c, "waylandfenster", |w| w["focused"] == true);
    let from = mouse(serde_json::json!({"dx": 0.0, "dy": 0.0}));
    for i in 1..=9 {
        recenter();
        let r = ipc(&c, serde_json::json!({"cmd": "pointer", "dx": 100.0, "dy": 0.0}));
        assert_eq!((&r["x"], &r["held"]), (&(from.0 + 100.0 * i as f64).into(), &false.into()), "frei, Schritt {i}");
    }
    window(&c, "waylandfenster", |w| w["focused"] == true);
    alt_tab();
    window(&c, "fangspiel", |w| w["focused"] == true);
    assert!(mouse(serde_json::json!({"dx": 0.0, "dy": 0.0})).0 < 1280.0, "Maus wieder im Spiel");
    held("und wieder festgehalten");
    let _ = foot.kill();
    let _ = foot.wait();
}
