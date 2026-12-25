//! Auswahllisten und Menüs von X11-Programmen, wie Java sie benutzt: Klicks dürfen dem Programm den
//! Fokus nicht wegnehmen, und seine Fensterlage muss es sicher erfahren (D-165).

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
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

fn click(c: &Comp, x: i64, y: i64) {
    ipc(c, serde_json::json!({"cmd": "pointer", "x": x, "y": y}));
    ipc(c, serde_json::json!({"cmd": "pointer", "button": "press"}));
    ipc(c, serde_json::json!({"cmd": "pointer", "button": "release"}));
}

/// Ereignisse der nächsten `ms` Millisekunden
fn events(x: &RustConnection, ms: u64) -> Vec<Event> {
    let end = Instant::now() + Duration::from_millis(ms);
    let mut all = Vec::new();
    while Instant::now() < end {
        match x.poll_for_event().unwrap() {
            Some(e) => all.push(e),
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    all
}

#[test]
fn popup_clicks_keep_focus_and_position_is_repeated() {
    let have = Command::new("sh").args(["-c", "command -v Xwayland"]).output().is_ok_and(|o| o.status.success());
    if std::env::var_os("CI").is_none() && !have {
        eprintln!("übersprungen: Xwayland fehlt");
        return;
    }
    let dir = std::env::temp_dir().join(format!("nocta-x11menue-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_nocta-compositor"))
        .args(["--backend", "headless", "--size", "1280x800", "--ipc"])
        .arg(dir.join("ipc.sock"))
        .env("XDG_RUNTIME_DIR", &dir)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("NOCTA_XWAYLAND", "1")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut c = Comp { child, dir };
    let mut line = String::new();
    BufReader::new(c.child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let display = (0..100).find_map(|_| {
        std::thread::sleep(Duration::from_millis(100));
        let v = ipc(&c, serde_json::json!({"cmd": "version"}));
        (v["xwm"] == true).then(|| v["xdisplay"].as_u64()).flatten()
    });
    let (x, screen) = RustConnection::connect(Some(&format!(":{}", display.expect("Xwayland startet")))).unwrap();
    let root = x.setup().roots[screen].root;
    let open = |parent: u32, (px, py, w, h): (i16, i16, u16, u16), popup: bool, mask: EventMask| {
        let id = x.generate_id().unwrap();
        let aux = CreateWindowAux::new().background_pixel(0x00ff00).override_redirect(popup as u32).event_mask(mask);
        x.create_window(0, id, parent, px, py, w, h, 0, WindowClass::INPUT_OUTPUT, 0, &aux).unwrap();
        id
    };

    // Programmfenster mit unsichtbarem Kind, das den Eingabefokus hält (so macht es Java)
    let main = open(root, (0, 0, 400, 300), false, EventMask::STRUCTURE_NOTIFY | EventMask::BUTTON_PRESS);
    x.change_property8(PropMode::REPLACE, main, AtomEnum::WM_NAME, AtomEnum::STRING, b"programm").unwrap();
    let proxy = open(main, (-1, -1, 1, 1), false, EventMask::FOCUS_CHANGE);
    x.map_window(proxy).unwrap();
    x.map_window(main).unwrap();
    x.flush().unwrap();
    let start = events(&x, 1600);
    let list = ipc(&c, serde_json::json!({"cmd": "windows"}));
    let w = list["windows"].as_array().unwrap().iter().find(|w| w["title"] == "programm").expect("Fenster da").clone();
    let (wx, wy) = (w["x"].as_i64().unwrap(), w["y"].as_i64().unwrap());

    // Die Lage kommt nach der ersten Meldung noch einmal
    let told = |e: &&Event| matches!(e, Event::ConfigureNotify(n) if n.response_type & 0x80 != 0 && (n.x as i64, n.y as i64) == (wx, wy));
    assert!(start.iter().filter(told).count() >= 2, "Lage nur einmal gemeldet: {start:?}");

    x.set_input_focus(InputFocus::PARENT, proxy, x11rb::CURRENT_TIME).unwrap();
    x.flush().unwrap();
    events(&x, 200);
    let focus = || x.get_input_focus().unwrap().reply().unwrap().focus;
    assert_eq!(focus(), proxy);
    let check = |what: &str, target: Option<u32>| {
        let ev = events(&x, 300);
        assert!(!ev.iter().any(|e| matches!(e, Event::FocusOut(_))), "{what}: Fokus verloren");
        assert_eq!(focus(), proxy, "{what}");
        if let Some(t) = target {
            assert!(ev.iter().any(|e| matches!(e, Event::ButtonPress(b) if b.event == t)), "{what}: Klick kommt nicht an: {ev:?}");
        }
    };

    click(&c, wx + 50, wy + 50);
    check("Klick ins Fenster", Some(main));
    // Liste ragt unten aus dem Fenster, ist also ein eigenes Fenster
    let popup = open(root, (wx as i16 + 20, wy as i16 + 280, 150, 120), true, EventMask::BUTTON_PRESS);
    x.map_window(popup).unwrap();
    x.flush().unwrap();
    check("Liste öffnet", None);
    click(&c, wx + 60, wy + 350);
    check("Klick in die Liste", Some(popup));
    x.unmap_window(popup).unwrap();
    x.flush().unwrap();
    check("Liste schließt", None);
    let list = ipc(&c, serde_json::json!({"cmd": "windows"}));
    assert_eq!(list["windows"][0]["focused"], true, "{list}");

    // Hat ein Menü sich den Fokus selbst genommen, bekommt ihn das Programm danach zurück
    x.map_window(popup).unwrap();
    x.flush().unwrap();
    events(&x, 200);
    x.set_input_focus(InputFocus::POINTER_ROOT, popup, x11rb::CURRENT_TIME).unwrap();
    x.unmap_window(popup).unwrap();
    x.flush().unwrap();
    events(&x, 300);
    assert_eq!(focus(), main);
}
